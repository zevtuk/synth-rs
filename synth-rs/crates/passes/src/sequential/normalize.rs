use super::Edit;
use crate::{equiv::sat::Limits, ProofStats};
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
    let (left, right) = (transition(a)?, transition(b)?);
    let mut boundary = crate::equiv::Boundary::new(&left, &right)?;
    // Moving feedback across a forcing gate changes the mux structure.
    // Use signatures only to suggest decisions on the full transition CNF.
    let enables = |n: &BitNetlist| {
        n.module
            .cells
            .iter()
            .filter(|c| matches!(c.kind, Dff { en: Some(_), .. }))
            .count()
    };
    boundary.simulation_probes = enables(a) != enables(b);
    crate::stats::verify("equiv", Ok(boundary), limits)
}

/// Recognize both polarities of a D-input feedback mux. Keep existing
/// enables and do not disturb shared users of the original mux.
pub fn normalize_ff(
    net: &BitNetlist,
    limits: Limits,
) -> Result<(BitNetlist, usize, ProofStats), BitError> {
    extract_enables(net, limits, false)
}

/// Also extract feedback under a forcing AND or OR. A forced data value
/// must load even when the inner mux selects hold.
pub fn extract_enables(
    net: &BitNetlist,
    limits: Limits,
    guarded: bool,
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
        let feedback = |id| match drivers.get(&resolve(id)) {
            Some(&Mux2 { sel, t, f, .. }) if resolve(f) == q => Some((t, sel, false)),
            Some(&Mux2 { sel, t, f, .. }) if resolve(t) == q => Some((f, sel, true)),
            _ => None,
        };
        let (load, guard) = if let Some(load) = feedback(d) {
            (load, None)
        } else if guarded {
            let gate = drivers.get(&resolve(d));
            let Some(&(And2 { a, b, .. } | Or2 { a, b, .. })) = gate else {
                continue;
            };
            let Some((load, side)) = feedback(a)
                .map(|v| (v, b))
                .or_else(|| feedback(b).map(|v| (v, a)))
            else {
                continue;
            };
            (load, Some((side, matches!(gate, Some(And2 { .. })))))
        } else {
            continue;
        };
        let (mut data, sel, inverted) = load;
        let mut enable = if inverted {
            edit.gate(c, |y| Not { a: sel, y })?
        } else {
            sel
        };
        // G & (E ? X : Q) loads G & X when E | !G, otherwise holds.
        // G | (E ? X : Q) loads G | X when E |  G, otherwise holds.
        if let Some((side, and)) = guard {
            data = edit.gate(c, |y| {
                if and {
                    And2 {
                        a: data,
                        b: side,
                        y,
                    }
                } else {
                    Or2 {
                        a: data,
                        b: side,
                        y,
                    }
                }
            })?;
            let force = if and {
                edit.gate(c, |y| Not { a: side, y })?
            } else {
                side
            };
            enable = edit.gate(c, |y| Or2 {
                a: enable,
                b: force,
                y,
            })?;
        }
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
    net.validate()?;
    let clocks = net.clock_only_inputs();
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
        if !clocks.contains(&clk) || reset.is_some_and(|r| r.kind == ir::ResetKind::Async) {
            return Err(super::error(
                "expected dedicated clocks and synchronous controls",
            ));
        }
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
    // Equal effective loads imply equal updates for every subset of active
    // edges provided the same Qs have exactly the same clock and edge.
    let before = registers(net);
    if before.is_empty() || before != registers(&edit.net) {
        return Err(super::error("register identity or clock changed"));
    }
    let reference = effective_loads(net)?;
    let candidate = effective_loads(&edit.net)?;
    let mut boundary = crate::equiv::Boundary::new(&reference, &candidate)?;
    boundary.simulation_probes = true;
    let proof = crate::stats::verify("synchronous controls", Ok(boundary), limits)?;
    Ok((edit.net, proof))
}

fn registers(net: &BitNetlist) -> BTreeMap<ir::CellId, (ir::BitId, ir::BitId, ir::Edge)> {
    net.module
        .cells
        .iter()
        .filter_map(|c| match c.kind {
            Dff {
                q, clk, clk_edge, ..
            } => Some((c.id, (q, clk, clk_edge))),
            _ => None,
        })
        .collect()
}

// Compare outputs and every effective load with arbitrary shared Q and inputs.
fn effective_loads(net: &BitNetlist) -> Result<BitNetlist, BitError> {
    use super::trace::{next, outputs};
    use ir::{BitBuilder, Direction};
    net.validate()?;
    let regs = registers(net);
    let mut b = BitBuilder::new("transition");
    let mut frame = BTreeMap::new();
    let mut inputs = Vec::new();
    for id in regs.values().map(|t| t.0).chain(
        net.module
            .ports
            .iter()
            .filter(|p| p.direction == Direction::Input)
            .flat_map(|p| p.bits.iter().copied()),
    ) {
        let bit = b.add_bit("source", None)?;
        inputs.push(bit);
        frame.insert(id, bit);
    }
    b.add_port("sources", Direction::Input, inputs);
    crate::equiv::copy_logic(&mut b, net, "logic", &mut frame)?;
    let loads = next(&mut b, net, &frame)?;
    let mut values: Vec<_> = outputs(net).map(|id| frame[&id]).collect();
    values.extend(regs.values().map(|(q, _, _)| loads[q]));
    b.add_port("outputs_and_loads", Direction::Output, values);
    b.finish()
}
