//! Encode the entire synchronous state vector. No reachable-state pruning.
use super::{
    trace::{gate, next, outputs, Machine},
    Edit, TraceStart,
};
use crate::{
    equiv::{error, sat::Limits},
    require_equivalent, ProofStats,
};
use ir::{BitBuilder, BitCell, BitCellKind::*, BitError, BitId, BitNetlist, CellId, Direction};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fsm {
    /// Least significant bit first in ascending DFF ID order.
    pub state: Vec<BitId>,
    pub reset_code: usize,
    pub next_cone: BTreeSet<CellId>,
    pub output_cone: BTreeSet<CellId>,
}

fn cone(net: &BitNetlist, mut live: BTreeSet<BitId>) -> (BTreeSet<CellId>, BTreeSet<BitId>) {
    let mut cells = BTreeSet::new();
    for c in net.module.cells.iter().rev() {
        if !matches!(c.kind, Dff { .. }) && live.contains(&c.kind.output()) {
            cells.insert(c.id);
            live.extend(c.kind.inputs());
        }
    }
    (cells, live)
}

pub fn extract_fsm(net: &BitNetlist) -> Result<Fsm, BitError> {
    let m = Machine::new(net, TraceStart::Reset)?;
    if m.regs.len() > 4 {
        return Err(error("FSM requires 1 to 4 binary state bits"));
    }
    let mut roots = BTreeSet::new();
    for c in &net.module.cells {
        if let Dff { d, en, .. } = c.kind {
            roots.insert(d);
            roots.extend(en);
        }
    }
    let (next_cone, live) = cone(net, roots);
    let (output_cone, visible) = cone(net, outputs(net).collect());
    let state: Vec<_> = m.regs.values().map(|r| r.0).collect();
    if !state.iter().any(|q| live.contains(q)) || !state.iter().any(|q| visible.contains(q)) {
        return Err(error(
            "FSM requires observable state and feedback into next-state logic",
        ));
    }
    Ok(Fsm {
        state,
        reset_code: code(&m),
        next_cone,
        output_cone,
    })
}

fn code(m: &Machine) -> usize {
    m.regs
        .values()
        .enumerate()
        .fold(0, |v, (i, &(_, b))| v | ((b as usize) << i))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FsmProof {
    pub binary: Fsm,
    /// Entry i represents binary code i.
    pub one_hot: Vec<BitId>,
    pub induction: ProofStats,
}

fn encode(b: &mut BitBuilder, bits: &[BitId]) -> Result<Vec<BitId>, BitError> {
    (0..1 << bits.len())
        .map(|i: usize| {
            let mut product = None;
            for (j, &bit) in bits.iter().enumerate() {
                let pin = if (i >> j) & 1 == 1 {
                    bit
                } else {
                    gate(b, |y| Not { a: bit, y })?
                };
                product = Some(if let Some(a) = product {
                    gate(b, |y| And2 { a, b: pin, y })?
                } else {
                    pin
                });
            }
            Ok(product.expect("nonempty state"))
        })
        .collect()
}

// Symbolic induction step. Both views take the same arbitrary binary code.
// Each exposes primary outputs and the complete next state in one-hot form.
fn step(m: &Machine, width: usize, hot: bool) -> Result<BitNetlist, BitError> {
    let mut b = BitBuilder::new("step");
    let bits = (0..width)
        .map(|_| b.add_bit("state", None))
        .collect::<Result<Vec<_>, _>>()?;
    b.add_port("state", Direction::Input, bits.clone());
    let start = if hot { encode(&mut b, &bits)? } else { bits };
    let current = m.regs.values().map(|r| r.0).zip(start).collect();
    let w = m.frame(&mut b, &current, 0)?;
    let updated = next(&mut b, m.net, &w)?;
    let values: Vec<_> = m.regs.values().map(|r| updated[&r.0]).collect();
    let mut pins: Vec<_> = outputs(m.net).map(|p| w[&p]).collect();
    pins.extend(if hot {
        values
    } else {
        encode(&mut b, &values)?
    });
    b.add_port("result", Direction::Output, pins);
    b.finish()
}

/// Base case is an exact reset-code comparison. The step checks all states,
/// including every unused binary encoding, and every input valuation.
pub fn prove_one_hot(a: &BitNetlist, b: &BitNetlist, limits: Limits) -> Result<FsmProof, BitError> {
    let binary = extract_fsm(a)?;
    let left = Machine::new(a, TraceStart::Reset)?;
    let right = Machine::new(b, TraceStart::Reset)?;
    left.compatible(&right, TraceStart::Reset)?;
    let width = binary.state.len();
    if right.regs.len() != 1 << width || code(&right) != 1 << binary.reset_code {
        return Err(error("one-hot reset correspondence failed"));
    }
    let induction = require_equivalent(
        &step(&left, width, false)?,
        &step(&right, width, true)?,
        limits,
    )?;
    Ok(FsmProof {
        binary,
        one_hot: right.regs.values().map(|r| r.0).collect(),
        induction,
    })
}

fn equal(edit: &mut Edit, c: &BitCell, bits: &[BitId], value: usize) -> Result<BitId, BitError> {
    let mut terms = vec![];
    for (i, &a) in bits.iter().enumerate() {
        terms.push(if value & (1 << i) == 0 {
            edit.gate(c, |y| Not { a, y })?
        } else {
            a
        });
    }
    reduce(edit, c, &terms, true)
}

fn reduce(edit: &mut Edit, c: &BitCell, pins: &[BitId], and: bool) -> Result<BitId, BitError> {
    pins[1..].iter().try_fold(pins[0], |a, &b| {
        edit.gate(c, |y| {
            if and {
                And2 { a, b, y }
            } else {
                Or2 { a, b, y }
            }
        })
    })
}

pub fn recode_one_hot(
    net: &BitNetlist,
    limits: Limits,
) -> Result<(BitNetlist, FsmProof), BitError> {
    let fsm = extract_fsm(net)?;
    let mut edit = Edit::new(net);
    edit.net
        .module
        .cells
        .retain(|c| !matches!(c.kind, Dff { .. }));
    let regs: BTreeMap<_, _> = net
        .module
        .cells
        .iter()
        .filter(|c| matches!(c.kind, Dff { .. }))
        .map(|c| (c.id, c))
        .collect();
    let first = regs.values().next().unwrap();
    let Dff {
        clk,
        clk_edge,
        reset,
        ..
    } = first.kind
    else {
        unreachable!()
    };
    let mut data = vec![];
    for c in regs.values() {
        let Dff { q, d, en, .. } = c.kind else {
            unreachable!()
        };
        data.push(if let Some(sel) = en {
            edit.gate(c, |y| Mux2 { sel, t: d, f: q, y })?
        } else {
            d
        });
    }
    let mut hot = vec![];
    for i in 0..1 << data.len() {
        let d = equal(&mut edit, first, &data, i)?;
        let mut r = reset.unwrap();
        r.value = i == fsm.reset_code;
        hot.push(edit.gate(first, |q| Dff {
            q,
            d,
            clk,
            clk_edge,
            reset: Some(r),
            en: None,
        })?);
    }
    // Exact comparisons make every invalid one-hot pattern decode to zero.
    let decoded = (0..hot.len())
        .map(|i| equal(&mut edit, first, &hot, 1 << i))
        .collect::<Result<Vec<_>, _>>()?;
    for (j, &q) in fsm.state.iter().enumerate() {
        let pins = decoded
            .iter()
            .enumerate()
            .filter_map(|(i, &p)| (i & (1 << j) != 0).then_some(p))
            .collect::<Vec<_>>();
        let a = reduce(&mut edit, first, &pins, false)?;
        edit.drive(first, Buf { a, y: q })?;
    }
    let ranks: BTreeMap<_, _> = edit
        .net
        .topological_order()?
        .into_iter()
        .enumerate()
        .map(|(i, c)| (c, i))
        .collect();
    edit.net
        .module
        .cells
        .sort_by_key(|c| ranks.get(&c.id).copied().unwrap_or(usize::MAX));
    let proof = prove_one_hot(net, &edit.net, limits)?;
    Ok((edit.net, proof))
}
