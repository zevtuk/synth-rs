//! Discrete events for explicit clock domains. No timing or CDC assumptions.
use super::trace::outputs;
use crate::equiv::{error, evaluate::settle};
use ir::{BitCellKind::Dff, BitError, BitNetlist, Direction, Edge, Polarity, ResetKind};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventSample {
    /// Ascending DFF identifier, matching the input state order.
    pub state: Vec<bool>,
    /// Output declaration order, low bits first, after all updates settle.
    pub outputs: Vec<bool>,
}

/// Advance one event from explicit old state. Both input slices include
/// clocks in declaration order, low bits first. New data is stable before
/// sampling. Submit asynchronous controls as separate events to model
/// assertion or release between edges. All active edges read the same Q.
pub fn step_event(
    net: &BitNetlist,
    state: &[bool],
    before: &[bool],
    after: &[bool],
) -> Result<EventSample, BitError> {
    net.validate()?;
    let mut pins: Vec<_> = net
        .module
        .ports
        .iter()
        .filter(|p| p.direction == Direction::Input)
        .flat_map(|p| p.bits.iter().copied())
        .collect();
    let regs: BTreeMap<_, _> = net
        .module
        .cells
        .iter()
        .filter_map(|c| {
            if let Dff {
                q,
                d,
                clk,
                clk_edge,
                en,
                reset,
            } = c.kind
            {
                Some((c.id, (q, d, clk, clk_edge, en, reset)))
            } else {
                None
            }
        })
        .collect();
    if before.len() != pins.len() || after.len() != pins.len() || state.len() != regs.len() {
        return Err(error("event input or state width mismatch"));
    }
    let old: BTreeMap<_, _> = pins.iter().copied().zip(before.iter().copied()).collect();
    // A hierarchical clock binding can leave an unused buffer. Only
    // live output and next-state cones can make a clock a data source.
    let mut todo: Vec<_> = outputs(net).collect();
    let mut gates = BTreeMap::new();
    for cell in &net.module.cells {
        match &cell.kind {
            Dff { d, en, reset, .. } => {
                todo.push(*d);
                todo.extend(en);
                todo.extend(reset.map(|r| r.rst));
            }
            gate => {
                gates.insert(gate.output(), gate);
            }
        }
    }
    let mut data = std::collections::BTreeSet::new();
    while let Some(id) = todo.pop() {
        if data.insert(id) {
            if let Some(gate) = gates.get(&id) {
                todo.extend(gate.inputs());
            }
        }
    }
    pins.extend(regs.values().map(|reg| reg.0));
    let evaluate = |values: &[bool]| settle(net, pins.iter().copied(), &[after, values].concat());
    let w = evaluate(state)?;
    let mut next = Vec::with_capacity(regs.len());
    for &(q, d, clk, edge, en, reset) in regs.values() {
        if data.contains(&clk) || !old.contains_key(&clk) {
            return Err(error("expected dedicated input clock"));
        }
        let tick = old[&clk] != w[&clk] && w[&clk] == (edge == Edge::Posedge);
        let mut bit = if tick && en.is_none_or(|id| w[&id]) {
            w[&d]
        } else {
            w[&q]
        };
        if let Some(r) = reset {
            if r.kind == ResetKind::Async && !old.contains_key(&r.rst) {
                return Err(error("expected direct asynchronous control"));
            }
            if (tick || r.kind == ResetKind::Async) && w[&r.rst] == (r.active == Polarity::High) {
                bit = r.value;
            }
        }
        next.push(bit);
    }
    let result = evaluate(&next)?;
    Ok(EventSample {
        state: next,
        outputs: outputs(net).map(|id| result[&id]).collect(),
    })
}
