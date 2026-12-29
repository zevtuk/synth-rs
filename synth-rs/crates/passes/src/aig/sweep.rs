//! Simulation proposes equal or complementary nodes. Only an UNSAT
//! comparison with an earlier representative permits a substitution.
use super::{
    node_values,
    rebuild::{cone, rebuild, translate},
    verify::compare_cones,
    AigStats,
};
use crate::{
    equiv::{
        error,
        sat::{profile::SweepTimer, Limits},
    },
    ProofStats, ProofStatus,
};
use ir::{Aig, AigError, Literal, NodeId};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SweepVerdict {
    Merged,
    /// Values in the original graph's input order, including arbitrary Qs.
    Rejected {
        assignment: Vec<bool>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SweepCheck {
    pub node: NodeId,
    pub representative: Literal,
    pub verdict: SweepVerdict,
    pub proof_stats: ProofStats,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SweepStats {
    pub before: AigStats,
    pub after: AigStats,
    pub mapping: Vec<Option<Literal>>,
    pub checks: Vec<SweepCheck>,
    pub merges: usize,
    pub proof: ProofStatus,
    pub proof_stats: ProofStats,
}

// A packed simulation word per node. Orient each signature by its low
// bit so a function and its complement belong to the same initial class.
fn signatures(g: &Aig) -> Vec<u64> {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut values = vec![0u64];
    for _ in &g.inputs {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        values.push(seed);
    }
    simulate_word(g, &mut values);
    values
}

fn simulate_word(g: &Aig, values: &mut Vec<u64>) {
    for n in &g.and_nodes {
        let read = |l: Literal| {
            let word = values[l.node.0 as usize];
            if l.neg {
                !word
            } else {
                word
            }
        };
        values.push(read(n.a) & read(n.b));
    }
}

// A long carry chain rarely propagates on random vectors. Toggle each
// input against uniform and opposite-half backgrounds in both polarities.
// Bound work on very large graphs by toggling inputs 1024 apart together.
fn directed(g: &Aig, words: &[u64]) -> Vec<u64> {
    let n = g.inputs.len();
    let mut keys = vec![0u64; words.len()];
    if n <= 64 {
        return keys;
    }
    let mut values = Vec::with_capacity(words.len());
    const LIMIT: usize = 1024;
    for split in [0, n / 2] {
        for offset in (0..n.min(LIMIT)).step_by(32) {
            values.clear();
            values.push(0);
            for i in 0..n {
                let base = if i < split {
                    0xaaaa_aaaa_aaaa_aaaa
                } else {
                    0x5555_5555_5555_5555
                };
                let lane = i % LIMIT;
                let flip = if lane / 32 == offset / 32 {
                    3u64 << (2 * (lane % 32))
                } else {
                    0
                };
                values.push(base ^ flip);
            }
            simulate_word(g, &mut values);
            for ((key, &v), &word) in keys.iter_mut().zip(&values).zip(words) {
                // Use the original phase so complementary nodes stay paired.
                let normalized = if word & 1 == 0 { v } else { !v };
                *key = key.rotate_left(13).wrapping_add(normalized);
            }
        }
    }
    keys
}

// Both cones must share one ordered boundary. A source outside their
// combined transitive fanin cannot affect either value. Qs are independent
// sources here, just like port bits. Walk the validated DAG backwards.
fn shared_leaves(g: &Aig, a: NodeId, b: NodeId) -> Vec<NodeId> {
    let mut needed = vec![false; g.node_count()];
    needed[a.0 as usize] = true;
    needed[b.0 as usize] = true;
    for n in g.and_nodes.iter().rev() {
        if needed[n.id.0 as usize] {
            needed[n.a.node.0 as usize] = true;
            needed[n.b.node.0 as usize] = true;
        }
    }
    g.inputs
        .iter()
        .map(|p| p.node)
        .filter(|id| needed[id.0 as usize])
        .collect()
}

pub fn sweep(g: &Aig) -> Result<(Aig, SweepStats), AigError> {
    sweep_with_limits(g, Limits::default())
}

/// Budgets apply independently to each candidate and the final miter.
/// A failed query aborts the entire pass, including earlier substitutions.
pub fn sweep_with_limits(g: &Aig, limits: Limits) -> Result<(Aig, SweepStats), AigError> {
    g.validate()?;
    let words = signatures(g);
    let extra = directed(g, &words);
    let phase = |i: usize| words[i] & 1 != 0;
    let mut initial = BTreeMap::new();
    let mut classes = Vec::with_capacity(words.len());
    let mut reps = Vec::new();
    for (i, &word) in words.iter().enumerate() {
        let key = if phase(i) { !word } else { word };
        let class = *initial.entry((key, extra[i])).or_insert_with(|| {
            reps.push(None);
            reps.len() - 1
        });
        classes.push(class);
        if i <= g.inputs.len() {
            reps[class].get_or_insert(NodeId(i as u32));
        }
    }

    let mut checks = Vec::new();
    let mut merges = 0;
    let mut replace = vec![None; g.node_count()];
    for n in &g.and_nodes {
        let i = n.id.0 as usize;
        let class = classes[i];
        let Some(id) = reps[class] else {
            reps[class] = Some(n.id);
            continue;
        };
        let j = id.0 as usize;
        let representative = Literal {
            node: id,
            neg: phase(i) ^ phase(j),
        };
        let mut timer = SweepTimer::start();
        let leaves = shared_leaves(g, n.id, id);
        let left = cone(g, Literal::positive(n.id), &leaves)?;
        let right = cone(g, representative, &leaves)?;
        timer.mark("cones");
        let (proof_stats, witness) = compare_cones(&left, &right, limits, &mut timer)?;
        let verdict = if let Some(local) = witness {
            // Validated input node IDs are 1..=inputs.len(). Complete unused
            // inputs deterministically before replay and class refinement.
            let mut assignment = vec![false; g.inputs.len()];
            for (id, value) in leaves.iter().zip(local) {
                assignment[id.0 as usize - 1] = value;
            }
            let v = node_values(g, &assignment);
            if v[i] == (v[j] ^ representative.neg) {
                return Err(error("sweep witness failed original graph replay"));
            }
            // Proven members agree with their representative. Split all
            // remaining members of this class using the new assignment.
            let new_class = reps.len();
            reps.push(Some(n.id));
            for k in i..classes.len() {
                if classes[k] == class && (v[k] ^ phase(k)) == (v[i] ^ phase(i)) {
                    classes[k] = new_class;
                }
            }
            timer.mark("refine");
            SweepVerdict::Rejected { assignment }
        } else {
            replace[i] = Some(representative);
            merges += 1;
            SweepVerdict::Merged
        };
        checks.push(SweepCheck {
            node: n.id,
            representative,
            verdict,
            proof_stats,
        });
    }
    let (out, mapping, proof_stats) = rebuild("sweep", g, limits, |_, n, map| {
        Ok(replace[n.id.0 as usize].map(|l| translate(l, map)))
    })?;
    let stats = SweepStats {
        before: AigStats::measure(g),
        after: AigStats::measure(&out),
        mapping,
        checks,
        merges,
        proof: ProofStatus::Equivalent,
        proof_stats,
    };
    Ok((out, stats))
}
