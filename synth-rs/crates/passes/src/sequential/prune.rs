//! Project state onto the transitive fanin of observable outputs.
use super::require_same_transition;
use crate::{equiv::sat::Limits, ProofStats};
use ir::{Bit, BitCellKind::Dff, BitError, BitId, BitNetlist, BitPort, Direction};
use std::collections::{BTreeMap, BTreeSet};

/// Remove registers without an output path, including closed feedback
/// components. Return None when the register boundary is unchanged.
pub fn prune_state(
    input: &BitNetlist,
    limits: Limits,
) -> Result<Option<(BitNetlist, usize, ProofStats)>, BitError> {
    input.validate()?;
    let m = &input.module;
    if !m.cells.iter().any(|c| matches!(c.kind, Dff { .. })) {
        return Ok(None);
    }
    let drivers: BTreeMap<_, _> = m.cells.iter().map(|c| (c.kind.output(), &c.kind)).collect();
    // Unlike combinational DCE, cross DFFs in both feedback loops and
    // pipelines. Visiting each bit once handles cycles and arbitrary DFF order.
    let mut pending: Vec<_> = m
        .ports
        .iter()
        .flat_map(|p| p.bits.iter().copied())
        .collect();
    let mut live = BTreeSet::new();
    while let Some(bit) = pending.pop() {
        if live.insert(bit) {
            if let Some(driver) = drivers.get(&bit) {
                pending.extend(driver.inputs());
            }
        }
    }
    let removed = m
        .cells
        .iter()
        .filter(|c| matches!(c.kind, Dff { q, .. } if !live.contains(&q)))
        .count();
    if removed == 0 {
        return Ok(None);
    }
    let mut net = input.clone();
    net.module.cells.retain(|c| live.contains(&c.kind.output()));
    net.module.bits.retain(|b| live.contains(&b.id));
    let proof = require_state_projection(input, &net, limits)?;
    Ok(Some((net, removed, proof)))
}

/// Prove output equality and closure of the retained state relation for
/// every input and arbitrary initial state. Retained registers match by
/// cell ID. Omitted Qs are independent variables on the reference side.
/// The candidate receives unused pins, so it cannot depend on those Qs.
pub fn require_state_projection(
    reference: &BitNetlist,
    candidate: &BitNetlist,
    limits: Limits,
) -> Result<ProofStats, BitError> {
    reference.validate()?;
    candidate.validate()?;
    let retained: BTreeSet<_> = candidate
        .module
        .cells
        .iter()
        .filter(|c| matches!(c.kind, Dff { .. }))
        .map(|c| c.id)
        .collect();
    let mut left = reference.clone();
    let mut omitted = vec![];
    left.module.cells.retain(|c| {
        if let Dff { q, .. } = c.kind {
            if !retained.contains(&c.id) {
                omitted.push(q);
                return false;
            }
        }
        true
    });
    if omitted.is_empty() {
        return require_same_transition(reference, candidate, limits);
    }
    let mut right = candidate.clone();
    let mut name = "__omitted_state".to_owned();
    while left
        .module
        .ports
        .iter()
        .chain(&right.module.ports)
        .any(|p| p.name == name)
    {
        name.push('_');
    }
    let used: BTreeSet<_> = right.module.bits.iter().map(|b| b.id).collect();
    let fresh: Vec<_> = (0..=u32::MAX)
        .map(BitId)
        .filter(|id| !used.contains(id))
        .take(omitted.len())
        .collect();
    if fresh.len() != omitted.len() {
        return Err(super::error("no free bit IDs for state projection"));
    }
    right.module.bits.extend(fresh.iter().map(|&id| Bit {
        id,
        name: format!("unused{}", id.0),
        span: None,
        origin: None,
    }));
    for (net, bits) in [(&mut left, omitted), (&mut right, fresh)] {
        net.module.ports.push(BitPort {
            name: name.clone(),
            direction: Direction::Input,
            bits,
        });
    }
    require_same_transition(&left, &right, limits)
}
