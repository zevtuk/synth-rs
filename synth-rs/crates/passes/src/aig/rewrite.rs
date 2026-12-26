//! Four-leaf cut rewriting using a bounded dictionary of small AND trees.
use super::{
    enumerate_cuts,
    rebuild::{cone, rebuild},
    verify::check_graphs,
    AigStats, Cut, MAX_CUT_SIZE,
};
use crate::{equiv::sat::Limits, ProofStats, ProofStatus};
use ir::{Aig, AigBuilder, AigError, Literal, NodeId};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rewrite {
    pub root: NodeId,
    pub cut: Cut,
    pub removed: usize,
    pub cost: usize,
    pub proof_stats: ProofStats,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewriteStats {
    pub before: AigStats,
    pub after: AigStats,
    pub mapping: Vec<Option<Literal>>,
    pub replacements: Vec<Rewrite>,
    pub proof: ProofStatus,
    pub proof_stats: ProofStats,
}

#[derive(Clone, Copy)]
enum Term {
    Zero,
    Leaf(usize),
    And(u16, u16),
}
#[derive(Clone, Copy)]
struct Recipe {
    term: Term,
    neg: bool,
    cost: usize,
}

type Dictionary = BTreeMap<u16, Recipe>;

// Generate in increasing tree cost. A truth-table key also names the
// smaller recipes used as operands. Each phase is available at equal cost.
fn dictionary(width: usize) -> Dictionary {
    let mask = u16::MAX >> (16 - (1 << width));
    let mut dict = Dictionary::new();
    const MAX_ANDS: usize = 4;
    let mut by_cost = vec![Vec::new(); MAX_ANDS + 1];
    for cost in 0..by_cost.len() {
        let mut keys = Vec::new();
        let mut add = |truth, term| {
            if dict.contains_key(&truth) {
                return;
            }
            for neg in [false, true] {
                let key = if neg { truth ^ mask } else { truth };
                dict.insert(key, Recipe { term, neg, cost });
                keys.push(key);
            }
        };
        if cost == 0 {
            add(0, Term::Zero);
            for (i, pattern) in [0xaaaa, 0xcccc, 0xf0f0, 0xff00]
                .into_iter()
                .take(width)
                .enumerate()
            {
                add(pattern & mask, Term::Leaf(i));
            }
        } else {
            for i in 0..=(cost - 1) / 2 {
                for &a in &by_cost[i] {
                    for &b in &by_cost[cost - 1 - i] {
                        add(a & b, Term::And(a, b));
                    }
                }
            }
        }
        by_cost[cost] = keys;
    }
    dict
}

// Recursion is bounded by the four-AND dictionary budget.
fn emit(
    b: &mut AigBuilder,
    dict: &Dictionary,
    key: u16,
    leaves: &[Literal],
) -> Result<Literal, AigError> {
    let recipe = dict[&key];
    let y = match recipe.term {
        Term::Zero => Literal::ZERO,
        Term::Leaf(i) => leaves[i],
        Term::And(l, r) => {
            let a = emit(b, dict, l, leaves)?;
            let x = emit(b, dict, r, leaves)?;
            b.and(a, x)?
        }
    };
    Ok(if recipe.neg { !y } else { y })
}

// Transfer fanouts to a replacement, conservatively retaining every leaf.
// Only fanins whose last use disappears contribute to the saving.
fn detach(g: &Aig, refs: &mut [usize], root: NodeId, cut: &Cut, commit: bool) -> usize {
    for id in &cut.leaves {
        refs[id.0 as usize] += 1;
    }
    let base = g.inputs.len() + 1;
    let mut pending = vec![root];
    let mut removed = Vec::new();
    while let Some(id) = pending.pop() {
        let n = g.and_nodes[id.0 as usize - base];
        removed.push(n);
        for l in [n.a, n.b] {
            let i = l.node.0 as usize;
            refs[i] -= 1;
            if refs[i] == 0 && i >= base {
                pending.push(l.node);
            }
        }
    }
    if !commit {
        for n in &removed {
            refs[n.a.node.0 as usize] += 1;
            refs[n.b.node.0 as usize] += 1;
        }
        for id in &cut.leaves {
            refs[id.0 as usize] -= 1;
        }
    }
    removed.len()
}

pub fn rewrite(g: &Aig) -> Result<(Aig, RewriteStats), AigError> {
    rewrite_with_limits(g, Limits::default())
}

/// Select positive-gain replacements from outputs toward inputs. Prove
/// each replacement on independent leaves, then prove the rebuilt graph.
pub fn rewrite_with_limits(g: &Aig, limits: Limits) -> Result<(Aig, RewriteStats), AigError> {
    let cuts = enumerate_cuts(g, MAX_CUT_SIZE)?;
    let mut dicts = BTreeMap::new();
    let mut refs = vec![0usize; g.node_count()];
    for l in g.roots().chain(g.and_nodes.iter().flat_map(|n| [n.a, n.b])) {
        refs[l.node.0 as usize] += 1;
    }
    let mut replacements = Vec::new();
    let mut selected = vec![None; g.node_count()];
    for n in g.and_nodes.iter().rev() {
        let i = n.id.0 as usize;
        if refs[i] == 0 {
            continue;
        }
        let mut best = None;
        let mut gain = 0;
        for cut in &cuts[i] {
            let width = cut.leaves.len();
            if cut.leaves == [n.id] {
                continue;
            }
            let dict = dicts.entry(width).or_insert_with(|| dictionary(width));
            let Some(recipe) = dict.get(&cut.truth) else {
                continue;
            };
            let removed = detach(g, &mut refs, n.id, cut, false);
            if removed > recipe.cost + gain {
                best = Some(cut);
                gain = removed - recipe.cost;
            }
        }
        let Some(cut) = best else { continue };
        let dict = &dicts[&cut.leaves.len()];
        let original = cone(g, Literal::positive(n.id), &cut.leaves)?;
        let mut b = AigBuilder::new("replacement");
        let leaves = original
            .inputs
            .iter()
            .map(|p| b.add_input(&p.name, p.source))
            .collect::<Result<Vec<_>, _>>()?;
        let result = emit(&mut b, dict, cut.truth, &leaves)?;
        b.add_output("y", result)?;
        let proof_stats = check_graphs("rewrite cut", &original, &b.finish()?, limits)?;
        let removed = detach(g, &mut refs, n.id, cut, true);
        selected[i] = Some(cut);
        replacements.push(Rewrite {
            root: n.id,
            cut: cut.clone(),
            removed,
            cost: dict[&cut.truth].cost,
            proof_stats,
        });
    }
    let (out, mapping, proof_stats) = rebuild("rewrite", g, limits, |b, n, map| {
        let Some(cut) = selected[n.id.0 as usize] else {
            return Ok(None);
        };
        let leaves = cut
            .leaves
            .iter()
            .map(|l| map[l.0 as usize])
            .collect::<Vec<_>>();
        emit(b, &dicts[&leaves.len()], cut.truth, &leaves).map(Some)
    })?;
    let stats = RewriteStats {
        before: AigStats::measure(g),
        after: AigStats::measure(&out),
        mapping,
        replacements,
        proof: ProofStatus::Equivalent,
        proof_stats,
    };
    Ok((out, stats))
}
