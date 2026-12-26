//! Reassociate single-fanout AND trees, stopping at inversion and sharing.
use super::{rebuild::finish, AigStats};
use crate::{equiv::sat::Limits, ProofStats, ProofStatus};
use ir::{Aig, AigBuilder, AigError, Literal};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BalanceStats {
    pub before: AigStats,
    pub after: AigStats,
    /// Old positive nodes to final literals. Absorbed or pruned nodes have no entry.
    pub mapping: Vec<Option<Literal>>,
    pub proof: ProofStatus,
    pub proof_stats: ProofStats,
}

/// Balance independent AND trees and require an UNSAT comparison against
/// the original graph. Inputs and DFF IDs retain their original order.
pub fn balance(g: &Aig) -> Result<(Aig, BalanceStats), AigError> {
    balance_with_limits(g, Limits::default())
}

pub fn balance_with_limits(g: &Aig, limits: Limits) -> Result<(Aig, BalanceStats), AigError> {
    g.validate()?;
    let base = g.inputs.len() + 1;
    let mut builder = AigBuilder::new(&g.name);
    let mut map = vec![None; g.node_count()];
    map[0] = Some(Literal::ZERO);
    for p in &g.inputs {
        map[p.node.0 as usize] = Some(builder.add_input(&p.name, p.source)?);
    }
    // Only positive internal edges consumed exactly once can be absorbed.
    let mut seen = vec![false; g.node_count()];
    let mut boundary = vec![false; g.node_count()];
    for l in g.and_nodes.iter().flat_map(|n| [n.a, n.b]) {
        let i = l.node.0 as usize;
        boundary[i] |= l.neg || seen[i];
        seen[i] = true;
    }
    for l in g.roots() {
        boundary[l.node.0 as usize] = true;
    }
    let mut levels = vec![0usize; base];
    for root in &g.and_nodes {
        if !boundary[root.id.0 as usize] {
            continue;
        }
        let mut pending = vec![root.a, root.b];
        // The set deduplicates repeated leaves and breaks level ties by literal.
        let mut ready = BTreeSet::new();
        while let Some(l) = pending.pop() {
            let i = l.node.0 as usize;
            if let Some(mapped) = map[i] {
                ready.insert((
                    levels[mapped.node.0 as usize],
                    if l.neg { !mapped } else { mapped },
                ));
            } else {
                let n = g.and_nodes[i - base];
                pending.extend([n.a, n.b]);
            }
        }
        while ready.len() > 1 {
            let (_, a) = ready.pop_first().unwrap();
            let (level, b) = ready.pop_first().unwrap();
            let y = builder.and(a, b)?;
            let i = y.node.0 as usize;
            if i == levels.len() {
                levels.push(level + 1);
            }
            ready.insert((levels[i], y));
        }
        map[root.id.0 as usize] = Some(ready.pop_first().unwrap().1);
    }

    let (result, proof_stats) = finish("balance", g, builder, &mut map, limits)?;
    let stats = BalanceStats {
        before: AigStats::measure(g),
        after: AigStats::measure(&result),
        mapping: map,
        proof: ProofStatus::Equivalent,
        proof_stats,
    };
    Ok((result, stats))
}
