//! Reconstruct the proof operand from the finished document and library alone.
use super::materialize::expand;
use crate::{
    aig::verification_view,
    equiv::{error, evaluate::settle, sat::Limits, Boundary},
    stats, ProofStats,
};
use ir::{
    AigBuilder, AigReset, AigSource, BitId, BitNetlist, CellId, DffBoundary, Direction, Instance,
    IrError, MappedNetlist, Polarity,
};
use std::collections::BTreeMap;
use techlib::{validate_mapped, CellModel, FfModel, TechLibrary};

/// FF instance IDs correspond to reference DFF cell IDs. All other signals
/// are bound through the mapped ports and the actual library pin connections.
pub fn require_mapped_equivalent(
    bits: &BitNetlist,
    net: &MappedNetlist,
    lib: &TechLibrary,
    limits: Limits,
) -> Result<ProofStats, IrError> {
    bits.validate()?;
    check(bits, net, lib, limits).map(|(_, proof)| proof)
}

struct Register<'a> {
    inst: &'a Instance,
    model: &'a FfModel,
}

struct Function<'a> {
    target: BitId,
    inst: &'a Instance,
    cell: &'a CellModel,
    table: &'a str,
}

impl Function<'_> {
    fn inputs(&self) -> impl Iterator<Item = BitId> + '_ {
        self.cell.input_pins.iter().map(|p| self.inst.pins[p])
    }
}

pub(super) fn check(
    bits: &BitNetlist,
    net: &MappedNetlist,
    lib: &TechLibrary,
    limits: Limits,
) -> Result<(techlib::MappedStats, ProofStats), IrError> {
    let _span = ir::trace::enter("proof.mapped", net.module.instances.len());
    let stats = validate_mapped(net, lib)?;
    let m = &net.module;
    if bits.module.name != m.name {
        return Err(error("mapped module name differs"));
    }
    let mut registers = BTreeMap::new();
    let mut functions = BTreeMap::new();
    for inst in &m.instances {
        let cell = lib.cell(&inst.cell).expect("validated instance");
        if let Some(model) = &cell.ff {
            registers.insert(CellId(inst.id.0), Register { inst, model });
        }
        for out in &cell.output_pins {
            if let Some(table) = &out.function {
                let target = inst.pins[&out.name];
                functions.insert(
                    target,
                    Function {
                        target,
                        inst,
                        cell,
                        table,
                    },
                );
            }
        }
    }
    let ordered: Vec<_> = stats
        .combinational_order
        .iter()
        .map(|id| &functions[id])
        .collect();
    let mut builder = AigBuilder::new(&m.name);
    let mut wires = BTreeMap::new();
    let mut sources = Vec::new();
    let mut observables = Vec::new();
    // Match the M4 source order: declaration/bit position, then Q by ID.
    for port in m.ports.iter().filter(|p| p.direction == Direction::Input) {
        for (i, &id) in port.bits.iter().enumerate() {
            sources.push(id);
            wires.insert(
                id,
                builder.add_input(format!("{}[{i}]", port.name), AigSource::Port(id))?,
            );
        }
    }
    for (&id, r) in &registers {
        let q = r.inst.pins[&r.model.state_pin];
        sources.push(q);
        wires.insert(
            q,
            builder.add_input(format!("q{}", id.0), AigSource::Q(id))?,
        );
    }
    for f in &ordered {
        let value = expand(
            &mut builder,
            f.table,
            f.inputs().map(|i| wires.get(&i).copied()),
        )?;
        wires.insert(f.target, value);
    }
    for port in m.ports.iter().filter(|p| p.direction == Direction::Output) {
        for (i, &id) in port.bits.iter().enumerate() {
            builder.add_output(format!("{}[{i}]", port.name), wires[&id])?;
            observables.push((id, false));
        }
    }
    for (&id, r) in &registers {
        let pins = &r.inst.pins;
        let model = r.model;
        let d = pins[&model.data_pin];
        observables.push((d, false));
        let en = model.enable.as_ref().map(|e| {
            let pin = pins[&e.pin];
            let low = e.active == Polarity::Low;
            observables.push((pin, low));
            if low {
                !wires[&pin]
            } else {
                wires[&pin]
            }
        });
        let reset = model.reset.as_ref().map(|rst| {
            let pin = pins[&rst.pin];
            observables.push((pin, false));
            AigReset {
                kind: rst.kind,
                rst: wires[&pin],
                active: rst.active,
                value: rst.value,
            }
        });
        builder.add_dff(DffBoundary {
            id,
            q: wires[&pins[&model.state_pin]].node,
            d: wires[&d],
            en,
            clk: pins[&model.clock_pin],
            clk_edge: model.clock_edge,
            reset,
        })?;
    }
    let view = verification_view(&m.ports, &builder.finish()?)?;
    let mut boundary = Boundary::new(bits, &view)?;
    boundary.simulation_probes = true;
    let proof =
        stats::verify_with_replay(true, "techmap", Ok(boundary), limits, |pair, assignment| {
            // Independently replay a SAT witness with direct table lookup, bypassing
            // the AIG expansion and all mapping-time bookkeeping.
            let expected = settle(
                &view,
                pair.sources().iter().map(|s| s.implementation),
                assignment,
            )?;
            let mut values: BTreeMap<_, _> = sources
                .into_iter()
                .zip(assignment.iter().copied())
                .collect();
            for f in ordered {
                let mut row = 0;
                for (j, pin) in f.inputs().enumerate() {
                    // A later pin is absent only when this output is independent
                    // of it, as checked by validation and cofactor expansion.
                    if values.get(&pin) == Some(&true) {
                        row |= 1 << j;
                    }
                }
                values.insert(f.target, f.table.as_bytes()[row] == b'1');
            }
            if observables.iter().map(|(id, neg)| values[id] ^ neg).ne(pair
                .observables()
                .iter()
                .map(|o| expected[&o.implementation]))
            {
                return Err(error("SAT witness failed direct mapped replay"));
            }
            Ok(())
        })?;
    Ok((stats, proof))
}
