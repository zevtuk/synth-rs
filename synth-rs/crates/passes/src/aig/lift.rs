use ir::{
    Aig, AigBuilder, AigError, AigReset, AigSource, BitCellKind::*, BitNetlist, DffBoundary,
    Direction::*, Literal,
};
use std::collections::BTreeMap;

pub(super) struct Trace {
    pub reduced: bool,
    pub wires: BTreeMap<ir::BitId, Literal>,
    pub nodes: Vec<ir::AndNode>,
    pub mapping: Vec<Option<ir::NodeId>>,
}

pub(super) fn build(net: &BitNetlist, capture: bool) -> Result<(Aig, Option<Trace>), AigError> {
    construct(net, capture, false)
}

pub(super) fn construct(
    net: &BitNetlist,
    capture: bool,
    reduce: bool,
) -> Result<(Aig, Option<Trace>), AigError> {
    let _span = ir::trace::enter("aig.build", net.module.bits.len());
    let m = &net.module;
    let mut g = AigBuilder::new(&m.name);
    let clocks = net.clock_only_inputs();
    let mut wires = BTreeMap::new();
    for p in m.ports.iter().filter(|p| p.direction == Input) {
        for (i, &id) in p.bits.iter().enumerate() {
            if !clocks.contains(&id) {
                wires.insert(
                    id,
                    g.add_input(format!("{}[{i}]", p.name), AigSource::Port(id))?,
                );
            }
        }
    }
    // Qs are sources even when a feedback path uses them before the DFF.
    let mut regs = BTreeMap::new();
    for c in &m.cells {
        if let Dff { q, .. } = c.kind {
            regs.insert(c.id, (q, c.kind));
        }
    }
    for (&id, &(q, _)) in &regs {
        wires.insert(q, g.add_input(format!("q{}", id.0), AigSource::Q(id))?);
    }
    let first = wires.len() + 1;
    for c in &m.cells {
        let v = |i| wires[&i];
        let y = match c.kind {
            Const0 { .. } => Literal::ZERO,
            Const1 { .. } => Literal::ONE,
            Buf { a, .. } => v(a),
            Not { a, .. } => !v(a),
            And2 { a, b, .. } if reduce => super::reduce::and(&mut g, first, v(a), v(b))?,
            And2 { a, b, .. } => g.and(v(a), v(b))?,
            Nand2 { a, b, .. } => !g.and(v(a), v(b))?,
            Or2 { a, b, .. } => !g.and(!v(a), !v(b))?,
            Nor2 { a, b, .. } => g.and(!v(a), !v(b))?,
            Xor2 { a, b, .. } | Xnor2 { a, b, .. } => {
                let l = g.and(v(a), !v(b))?;
                let r = g.and(!v(a), v(b))?;
                let equal = g.and(!l, !r)?;
                if matches!(c.kind, Xor2 { .. }) {
                    !equal
                } else {
                    equal
                }
            }
            Mux2 { sel, t, f, .. } => {
                let yes = g.and(v(sel), v(t))?;
                let no = g.and(!v(sel), v(f))?;
                !g.and(!yes, !no)?
            }
            Dff { .. } => continue,
        };
        wires.insert(c.kind.output(), y);
    }
    for p in m.ports.iter().filter(|p| p.direction == Output) {
        for (i, id) in p.bits.iter().enumerate() {
            g.add_output(format!("{}[{i}]", p.name), wires[id])?;
        }
    }
    for (id, (_, gate)) in regs {
        let Dff {
            clk,
            clk_edge,
            d,
            q,
            en,
            reset,
        } = gate
        else {
            unreachable!()
        };
        g.add_dff(DffBoundary {
            id,
            q: wires[&q].node,
            d: wires[&d],
            clk,
            clk_edge,
            en: en.map(|e| wires[&e]),
            reset: reset.map(|r| AigReset {
                kind: r.kind,
                active: r.active,
                value: r.value,
                rst: wires[&r.rst],
            }),
        })?;
    }
    if !capture {
        return Ok((g.finish()?, None));
    }
    let nodes = g.and_nodes().to_vec();
    let (graph, mapping) = g.finish_with_mapping()?;
    Ok((
        graph,
        Some(Trace {
            reduced: reduce,
            wires,
            nodes,
            mapping,
        }),
    ))
}
