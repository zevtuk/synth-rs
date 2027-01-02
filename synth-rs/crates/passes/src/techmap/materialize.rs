use super::cover::Gate;
use crate::{aig::require_graph_equivalent, equiv::sat::Limits, ProofStats};
use ir::{
    Aig, AigBuilder, Bit, BitId, Direction, Instance, InstanceId, IrError, Literal, MappedNetlist,
    MappedPort,
};
use std::collections::BTreeMap;
use techlib::{validate_mapped, TechLibrary};

/// A combinational slice with packed "sources" and "roots" ports in AIG
/// order. Qs are sources. D, enable and reset are observable roots.
#[derive(Debug, Clone, PartialEq)]
pub struct CombinationalCover {
    pub slice: MappedNetlist,
    pub wires: BTreeMap<Literal, BitId>,
    pub area: f64,
    pub pruned: bool,
    pub proof_stats: ProofStats,
}

fn overflow(_: std::num::TryFromIntError) -> IrError {
    IrError {
        code: "E_LIMIT",
        layer: "mapped",
        message: "cover IDs exhausted".into(),
        span: None,
        notes: vec![],
    }
}

pub(super) fn allocate(net: &mut MappedNetlist) -> Result<BitId, IrError> {
    let id = BitId(net.module.bits.len().try_into().map_err(overflow)?);
    net.module.bits.push(Bit {
        id,
        name: format!("n{}", id.0),
        span: None,
        origin: None,
    });
    Ok(id)
}

pub(super) fn build(
    g: &Aig,
    lib: &TechLibrary,
    gates: Vec<&Gate>,
    pruned: bool,
    limits: Limits,
) -> Result<CombinationalCover, IrError> {
    let _span = ir::trace::enter("cover.build", gates.len());
    let mut slice = MappedNetlist {
        library: lib.name.clone(),
        ..Default::default()
    };
    slice.module.name = "combinational_slice".into();
    let mut wires = BTreeMap::new();
    for p in &g.inputs {
        wires.insert(Literal::positive(p.node), allocate(&mut slice)?);
    }
    // Reuse all outputs of an already wired cell, including a different
    // output pin selected for another root (e.g. half-adder sum and carry).
    let mut shared = BTreeMap::<_, usize>::new();
    for gate in gates {
        let cell = gate.cell;
        let mut pins: BTreeMap<_, _> = cell
            .input_pins
            .iter()
            .cloned()
            .zip(gate.inputs.iter().map(|l| wires[l]))
            .collect();
        let key = (&cell.name, pins.clone());
        if let Some(&index) = shared.get(&key) {
            wires.insert(gate.target, slice.module.instances[index].pins[gate.output]);
            continue;
        }
        shared.insert(key, slice.module.instances.len());
        for out in &cell.output_pins {
            let id = allocate(&mut slice)?;
            pins.insert(out.name.clone(), id);
        }
        wires.insert(gate.target, pins[gate.output]);
        let instances = &mut slice.module.instances;
        instances.push(Instance {
            id: InstanceId(instances.len().try_into().map_err(overflow)?),
            cell: cell.name.clone(),
            pins,
            span: None,
            origin: None,
        });
    }
    let inputs: Vec<_> = g
        .inputs
        .iter()
        .map(|p| wires[&Literal::positive(p.node)])
        .collect();
    let outputs: Vec<_> = g.roots().map(|l| wires[&l]).collect();
    for (name, direction, bits) in [
        ("sources", Direction::Input, inputs),
        ("roots", Direction::Output, outputs),
    ] {
        if !bits.is_empty() {
            slice.module.ports.push(MappedPort {
                name: name.into(),
                direction,
                bits,
            });
        }
    }
    let area = validate_mapped(&slice, lib)?.area;
    let proof_stats = prove(g, lib, &slice, limits)?;
    Ok(CombinationalCover {
        slice,
        wires,
        area,
        pruned,
        proof_stats,
    })
}

// Shannon expansion pairs adjacent rows, eliminating the LSB input first.
// Per-output topological order may leave an irrelevant pin unavailable.
// Only skip a selector if both cofactors are identical.
pub(super) fn expand(
    builder: &mut AigBuilder,
    table: &str,
    mut inputs: impl Iterator<Item = Option<Literal>>,
) -> Result<Literal, IrError> {
    // Preserve a single AND in the proof graph for two-input minterms
    // and their complements, including gates with inverted inputs.
    if table.len() == 4 {
        let ones = table.bytes().filter(|&b| b == b'1').count();
        if matches!(ones, 1 | 3) {
            let invert = ones == 3;
            let row = table
                .find(if invert { '0' } else { '1' })
                .ok_or_else(|| super::cover::error("invalid gate truth table"))?;
            let mut pin = |mask| {
                inputs
                    .next()
                    .flatten()
                    .map(|lit| if row & mask == 0 { !lit } else { lit })
                    .ok_or_else(|| super::cover::error("unresolved cell input during expansion"))
            };
            let y = builder.and(pin(1usize)?, pin(2usize)?)?;
            return Ok(if invert { !y } else { y });
        }
    }
    let mut rows: Vec<_> = table
        .bytes()
        .map(|b| {
            if b == b'1' {
                Literal::ONE
            } else {
                Literal::ZERO
            }
        })
        .collect();
    for input in inputs {
        for i in 0..rows.len() / 2 {
            let (a, b) = (rows[2 * i], rows[2 * i + 1]);
            rows[i] = if a == b {
                a
            } else {
                let sel = input
                    .ok_or_else(|| super::cover::error("unresolved cell input during expansion"))?;
                let lo = builder.and(!sel, a)?;
                let hi = builder.and(sel, b)?;
                !builder.and(!lo, !hi)?
            };
        }
        rows.truncate(rows.len() / 2);
    }
    Ok(rows[0])
}

// Expand the actual named pin connections, independently of cut bindings.
pub(super) fn prove(
    g: &Aig,
    lib: &TechLibrary,
    slice: &MappedNetlist,
    limits: Limits,
) -> Result<ProofStats, IrError> {
    let _span = ir::trace::enter("proof.cover", slice.module.instances.len());
    let mut builder = AigBuilder::new(&g.name);
    let mut values = BTreeMap::new();
    let port = |dir| {
        slice
            .module
            .ports
            .iter()
            .find(|p| p.direction == dir)
            .map_or(&[][..], |p| p.bits.as_slice())
    };
    for (p, &id) in g.inputs.iter().zip(port(Direction::Input)) {
        values.insert(id, builder.add_input(&p.name, p.source)?);
    }
    for inst in &slice.module.instances {
        let cell = lib.cell(&inst.cell).expect("validated cell");
        for out in &cell.output_pins {
            let table = out.function.as_ref().expect("combinational output");
            let result = expand(
                &mut builder,
                table,
                cell.input_pins
                    .iter()
                    .map(|pin| Some(values[&inst.pins[pin]])),
            )?;
            values.insert(inst.pins[&out.name], result);
        }
    }
    let mut roots = port(Direction::Output).iter().map(|id| values[id]);
    let mut read = || roots.next().expect("one wire per observable");
    for p in &g.outputs {
        builder.add_output(&p.name, read())?;
    }
    for mut ff in g.dffs.iter().copied() {
        ff.d = read();
        ff.en = ff.en.map(|_| read());
        if let Some(r) = &mut ff.reset {
            r.rst = read();
        }
        builder.add_dff(ff)?;
    }
    require_graph_equivalent(g, &builder.finish()?, limits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::techmap::cover_aig;
    use ir::AigSource;

    #[test]
    fn binary_expansion_respects_truth_table_order() {
        for mask in 0..16 {
            let table: String = (0..4)
                .map(|i| if mask & (1 << i) == 0 { '0' } else { '1' })
                .collect();
            let mut b = AigBuilder::new("binary");
            let a = b.add_input("a", AigSource::Port(BitId(0))).unwrap();
            let x = b.add_input("x", AigSource::Port(BitId(1))).unwrap();
            let y = expand(&mut b, &table, [Some(a), Some(x)].into_iter()).unwrap();
            b.add_output("y", y).unwrap();
            let g = b.finish().unwrap();
            for row in 0..4 {
                let inputs = [row & 1 != 0, row & 2 != 0];
                assert_eq!(
                    crate::aig::simulate(&g, &inputs).unwrap(),
                    [mask & (1 << row) != 0]
                );
            }
        }
    }

    #[test]
    fn sat_rejects_valid_connectivity_with_a_wrong_data_pin() {
        let lib = techlib::parse_liberty(
            "test.lib",
            include_str!("../../../../examples/techlib/educational.lib"),
        )
        .unwrap();
        let mut b = AigBuilder::new("bad_pin");
        let a = b.add_input("a", AigSource::Port(BitId(0))).unwrap();
        let x = b.add_input("x", AigSource::Port(BitId(1))).unwrap();
        let y = b.and(a, x).unwrap();
        b.add_output("y", y).unwrap();
        let g = b.finish().unwrap();
        let mut slice = cover_aig(&g, &lib, 2).unwrap().slice;
        let pins = &mut slice.module.instances[0].pins;
        pins.insert("B".into(), pins["A"]);
        validate_mapped(&slice, &lib).unwrap();
        let err = prove(&g, &lib, &slice, Limits::default()).unwrap_err();
        assert_eq!(err.code, "E_EQUIV");
        assert!(err.message.contains("counterexample"));
    }
}
