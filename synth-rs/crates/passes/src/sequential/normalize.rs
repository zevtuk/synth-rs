use super::Edit;
use crate::{equiv::sat::Limits, require_equivalent, ProofStats};
use ir::{BitCellKind::*, BitError, BitNetlist};
use std::collections::BTreeMap;

/// Make holds explicit in the proof operand. Reset remains a separately
/// matched control, so this also preserves asynchronous assertion.
fn transition(net: &BitNetlist) -> Result<BitNetlist, BitError> {
    net.validate()?;
    let mut edit = Edit::new(net);
    for (i, c) in net.module.cells.iter().enumerate() {
        if let Dff {
            q,
            d,
            en: Some(sel),
            ..
        } = c.kind
        {
            let data = edit.gate(c, |y| Mux2 { sel, t: d, f: q, y })?;
            if let Dff { en, d, .. } = &mut edit.net.module.cells[i].kind {
                *en = None;
                *d = data;
            }
        }
    }
    Ok(edit.net)
}

/// Compare effective loads for arbitrary matched state and input values.
/// Clock identity, edge, reset metadata and reset functions are checked too.
pub fn require_same_transition(
    a: &BitNetlist,
    b: &BitNetlist,
    limits: Limits,
) -> Result<ProofStats, BitError> {
    require_equivalent(&transition(a)?, &transition(b)?, limits)
}

/// Recognize both polarities of a D-input feedback mux. Keep existing
/// enables and do not disturb shared users of the original mux.
pub fn normalize_ff(
    net: &BitNetlist,
    limits: Limits,
) -> Result<(BitNetlist, usize, ProofStats), BitError> {
    net.validate()?;
    let drivers: BTreeMap<_, _> = net
        .module
        .cells
        .iter()
        .map(|c| (c.kind.output(), c.kind))
        .collect();
    let resolve = |mut id| {
        while let Some(Buf { a, .. }) = drivers.get(&id) {
            id = *a;
        }
        id
    };
    let mut edit = Edit::new(net);
    let mut count = 0;
    for (i, c) in net.module.cells.iter().enumerate() {
        let Dff { d, q, en: None, .. } = c.kind else {
            continue;
        };
        let Some(&Mux2 { sel, t, f, .. }) = drivers.get(&resolve(d)) else {
            continue;
        };
        let (data, enable) = if resolve(f) == q {
            (t, sel)
        } else if resolve(t) == q {
            (f, edit.gate(c, |y| Not { a: sel, y })?)
        } else {
            continue;
        };
        if let Dff { d, en, .. } = &mut edit.net.module.cells[i].kind {
            *d = data;
            *en = Some(enable);
            count += 1;
        }
    }
    let proof = require_same_transition(net, &edit.net, limits)?;
    Ok((edit.net, count, proof))
}

/// Convert synchronous controls into a reset-over-enable D cone for
/// libraries with plain flip-flops. Never move asynchronous controls.
pub fn lower_sync_controls(
    net: &BitNetlist,
    limits: Limits,
) -> Result<(BitNetlist, ProofStats), BitError> {
    use super::trace::{Machine, TraceStart};
    let start = TraceStart::Arbitrary;
    let before = Machine::new(net, start)?;
    let mut edit = Edit::new(net);
    for (index, cell) in net.module.cells.iter().enumerate() {
        let Dff {
            d,
            q,
            clk,
            clk_edge,
            en,
            reset,
        } = cell.kind
        else {
            continue;
        };
        let mut data = d;
        if let Some(sel) = en {
            data = edit.gate(cell, |y| Mux2 {
                sel,
                t: data,
                f: q,
                y,
            })?;
        }
        if let Some(r) = reset {
            let asserted = if r.active == ir::Polarity::High {
                r.rst
            } else {
                edit.gate(cell, |y| Not { a: r.rst, y })?
            };
            data = if r.value {
                edit.gate(cell, |y| Or2 {
                    a: asserted,
                    b: data,
                    y,
                })?
            } else {
                let load = edit.gate(cell, |y| Not { a: asserted, y })?;
                edit.gate(cell, |y| And2 {
                    a: load,
                    b: data,
                    y,
                })?
            };
        }
        edit.net.module.cells[index].kind = Dff {
            d: data,
            q,
            clk,
            clk_edge,
            reset: None,
            en: None,
        };
    }
    let after = Machine::new(&edit.net, start)?;
    before.compatible(&after, start)?;
    let reference = effective_loads(&before)?;
    let candidate = effective_loads(&after)?;
    let mut boundary = crate::equiv::Boundary::new(&reference, &candidate)?;
    boundary.simulation_probes = true;
    let proof = crate::stats::verify("synchronous controls", Ok(boundary), limits)?;
    Ok((edit.net, proof))
}

// Compare outputs and every effective next bit under arbitrary shared Qs
// (ordered by original DFF ID) and shared input ports, including reset.
fn effective_loads(machine: &super::trace::Machine<'_>) -> Result<BitNetlist, BitError> {
    use super::trace::{next, outputs};
    use ir::{BitBuilder, Direction};
    let mut b = BitBuilder::new("transition");
    let mut state = BTreeMap::new();
    let mut inputs = Vec::new();
    for &(q, _) in machine.regs.values() {
        let bit = b.add_bit("state", None)?;
        inputs.push(bit);
        state.insert(q, bit);
    }
    b.add_port("state", Direction::Input, inputs);
    let frame = machine.frame(&mut b, &state, 0)?;
    let loads = next(&mut b, machine.net, &frame)?;
    let mut values: Vec<_> = outputs(machine.net).map(|id| frame[&id]).collect();
    values.extend(machine.regs.values().map(|(q, _)| loads[q]));
    b.add_port("outputs_and_loads", Direction::Output, values);
    b.finish()
}
