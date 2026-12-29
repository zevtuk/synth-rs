//! Reverse DAG covering. Equal outstanding literal sets have identical futures.
use super::{materialize, CellMatch, CombinationalCover, CutMatcher};
use crate::{aig::enumerate_cuts, equiv::sat::Limits};
use ir::{Aig, IrError, Literal, NodeId};
use std::collections::{BTreeMap, BTreeSet};
use techlib::{CellModel, TechLibrary};

pub(super) fn error(message: impl Into<String>) -> IrError {
    IrError {
        layer: "mapped",
        code: "E_MAP",
        message: message.into(),
        span: None,
        notes: vec![],
    }
}

#[derive(Clone)]
pub(super) struct Gate<'a> {
    pub target: Literal,
    pub cell: &'a CellModel,
    pub output: &'a str,
    pub inputs: Vec<Literal>,
}

impl Gate<'_> {
    fn deps(&self) -> BTreeSet<Literal> {
        self.inputs.iter().copied().collect()
    }
}

type Demand = BTreeSet<Literal>;
pub(super) type Choices<'a> = BTreeMap<Literal, Vec<Gate<'a>>>;

fn inverter(lib: &TechLibrary) -> Option<(&CellModel, &str)> {
    lib.cells
        .iter()
        .filter(|c| c.ff.is_none() && c.input_pins.len() == 1)
        .flat_map(|c| {
            c.output_pins
                .iter()
                .filter(|p| p.function.as_deref() == Some("10"))
                .map(move |p| (c, p.name.as_str()))
        })
        .min_by(|a, b| a.0.area.total_cmp(&b.0.area))
}

// Estimate the remaining area for pruning only. Missing entries are infeasible.
// A match's raw output already implements one of the two literal phases.
pub(super) fn candidates<'a>(
    g: &Aig,
    lib: &'a TechLibrary,
    k: usize,
) -> Result<(Choices<'a>, BTreeMap<Literal, f64>), IrError> {
    let matcher = CutMatcher::new(lib)?;
    let cuts = enumerate_cuts(g, k)?;
    let inv = inverter(lib);
    let mut cost = BTreeMap::new();
    let mut choices = Choices::new();
    for (id, local) in cuts.iter().enumerate() {
        let pos = Literal::positive(NodeId(id as u32));
        let source = id > 0 && id <= g.inputs.len();
        if source {
            cost.insert(pos, 0.);
        }
        let mut best: BTreeMap<(Literal, Demand), Gate> = BTreeMap::new();
        for cut in local {
            if cut.leaves == [pos.node] {
                continue;
            }
            for CellMatch {
                cell,
                output,
                output_inverted,
                inputs,
            } in matcher.match_cut(cut)?
            {
                let target = if output_inverted { !pos } else { pos };
                let gate = Gate {
                    target,
                    cell,
                    output,
                    inputs: inputs.into_iter().map(|(_, l)| l).collect(),
                };
                let deps = gate.deps();
                if !deps.iter().all(|l| cost.contains_key(l)) {
                    continue;
                }
                let entry = best.entry((target, deps)).or_insert_with(|| gate.clone());
                if cell.area < entry.cell.area {
                    *entry = gate;
                }
            }
        }
        for ((target, deps), gate) in best {
            let area = gate.cell.area + deps.iter().map(|l| cost[l]).sum::<f64>();
            cost.entry(target)
                .and_modify(|v| *v = v.min(area))
                .or_insert(area);
            choices.entry(target).or_default().push(gate);
        }
        // Never synthesize a missing tie from the opposite value. Inverters
        // may consume only a direct implementation (or positive source).
        if let Some((cell, output)) = inv.filter(|_| id != 0) {
            let direct = [cost.get(&pos).copied(), cost.get(&!pos).copied()];
            for (target, base) in [(pos, direct[1]), (!pos, direct[0])] {
                if let Some(area) = base {
                    let area = area + cell.area;
                    cost.entry(target)
                        .and_modify(|v| *v = v.min(area))
                        .or_insert(area);
                    choices.entry(target).or_default().push(Gate {
                        target,
                        cell,
                        output,
                        inputs: vec![!target],
                    });
                }
            }
        }
    }
    Ok((choices, cost))
}

#[derive(Default, Clone, Copy)]
struct State {
    area: f64,
    count: usize,
    trace: Option<usize>,
}

struct Step<'s, 'a> {
    previous: Option<usize>,
    gate: &'s Gate<'a>,
}

fn extend<'s, 'a>(
    next: &mut BTreeMap<Vec<Literal>, State>,
    trace: &mut Vec<Step<'s, 'a>>,
    mut demand: Vec<Literal>,
    mut state: State,
    gates: &[&'s Gate<'a>],
    input_count: usize,
) {
    for gate in gates {
        state.area += gate.cell.area;
        state.count += 1;
        // A same-node inverter consumes the direct gate in this step or a PI.
        for &l in &gate.inputs {
            if l.node != gate.target.node && (l.neg || l.node.0 as usize > input_count) {
                if let Err(i) = demand.binary_search(&l) {
                    demand.insert(i, l);
                }
            }
        }
    }
    if next
        .get(&demand)
        .is_some_and(|prev| (prev.area, prev.count) <= (state.area, state.count))
    {
        return;
    }
    // Record consumer first. Following the backpointers emits producers first.
    for gate in gates {
        trace.push(Step {
            previous: state.trace,
            gate,
        });
        state.trace = Some(trace.len() - 1);
    }
    next.insert(demand, state);
}

/// Cover all outputs and register sinks. The resulting combinational boundary
/// treats Qs as independent inputs and is checked against the source AIG.
pub fn cover_aig(g: &Aig, lib: &TechLibrary, k: usize) -> Result<CombinationalCover, IrError> {
    cover_aig_with_limits(g, lib, k, Limits::default())
}

pub fn cover_aig_with_limits(
    g: &Aig,
    lib: &TechLibrary,
    k: usize,
    limits: Limits,
) -> Result<CombinationalCover, IrError> {
    let (choices, cost) = candidates(g, lib, k)?;
    let (gates, pruned) = select(g, &choices, &cost, k)?;
    materialize::build(g, lib, gates, pruned, limits)
}

pub(super) fn select<'s, 'a>(
    g: &Aig,
    choices: &'s Choices<'a>,
    cost: &BTreeMap<Literal, f64>,
    k: usize,
) -> Result<(Vec<&'s Gate<'a>>, bool), IrError> {
    let roots: Demand = g.roots().collect();
    for l in &roots {
        if !cost.contains_key(l) {
            return Err(error(if l.node.0 == 0 {
                format!("missing tie cell for {}", u8::from(l.neg))
            } else {
                format!("no feasible cover for {l:?} with k={k}")
            }));
        }
    }
    // Branches copy the remaining demand many times. Keep the same sorted
    // set order in contiguous storage and index the fixed phase costs once.
    let mut prices = vec![[None; 2]; g.node_count()];
    for (l, price) in cost {
        prices[l.node.0 as usize][l.neg as usize] = Some(*price);
    }
    let sorted = roots.into_iter().collect::<Vec<_>>();
    let mut frontier = BTreeMap::from([(sorted, State::default())]);
    let mut trace = vec![];
    let mut pruned = false;
    let width = if g.node_count() <= 16 { 256 } else { 8 };
    for id in (0..g.node_count()).rev() {
        let p = Literal::positive(NodeId(id as u32));
        let source = id > 0 && id <= g.inputs.len();
        let direct = |l: Literal| {
            choices
                .get(&l)
                .into_iter()
                .flatten()
                .filter(move |gate| gate.inputs != [!l])
        };
        let mut next = BTreeMap::new();
        for (mut demand, state) in frontier {
            // Reverse topological order leaves this node's phases at the
            // end, with complemented literals last.
            let minus = demand.last() == Some(&!p);
            if minus {
                demand.pop();
            }
            let positive = demand.last() == Some(&p);
            if positive {
                demand.pop();
            }
            let plus = positive && !source;
            if !plus && !minus {
                extend(&mut next, &mut trace, demand, state, &[], g.inputs.len());
                continue;
            }
            let mut add = |gates: &[_]| {
                extend(
                    &mut next,
                    &mut trace,
                    demand.clone(),
                    state,
                    gates,
                    g.inputs.len(),
                )
            };
            if plus && minus {
                for a in direct(p) {
                    for b in direct(!p) {
                        add(&[a, b]);
                    }
                }
            }
            for (lit, needed, both) in [(p, plus, minus), (!p, minus, plus)] {
                if !needed {
                    continue;
                }
                for gate in choices.get(&lit).into_iter().flatten() {
                    if gate.inputs == [!lit] && !source {
                        for driver in direct(!lit) {
                            add(&[gate, driver]);
                        }
                    } else if !both {
                        add(&[gate]);
                    }
                }
            }
        }
        if next.len() > width {
            pruned = true;
            let mut ranked: Vec<_> = next
                .into_iter()
                .map(|(d, s)| {
                    let score = s.area
                        + d.iter()
                            .map(|l| {
                                prices[l.node.0 as usize][l.neg as usize].expect("feasible demand")
                            })
                            .sum::<f64>();
                    (score, d, s)
                })
                .collect();
            ranked.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.2.count.cmp(&b.2.count)));
            next = ranked
                .into_iter()
                .take(width)
                .map(|(_, d, s)| (d, s))
                .collect();
        }
        frontier = next;
    }
    let best = frontier
        .get(&Vec::new())
        .ok_or_else(|| error("incomplete cover"))?;
    let mut gates = vec![];
    let mut step = best.trace;
    while let Some(i) = step {
        gates.push(trace[i].gate);
        step = trace[i].previous;
    }
    Ok((gates, pruned))
}
