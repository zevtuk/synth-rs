//! Reprice cuts against the live cover after beam pruning.
use super::cover::{Choices, Gate};
use ir::{Aig, Literal};
use std::collections::BTreeMap;

fn index(l: Literal) -> usize {
    2 * l.node.0 as usize + l.neg as usize
}

struct Cover<'s, 'a> {
    drivers: Vec<Option<&'s Gate<'a>>>,
    refs: Vec<usize>,
    stack: Vec<Literal>,
    visits: usize,
}

impl Cover<'_, '_> {
    // Charge a gate once on the first reference, refund it on the last.
    // Explicit stack keeps long chains independent of the host stack.
    fn update(&mut self, inputs: &[Literal], add: bool) -> f64 {
        let mut area = 0.;
        self.stack.extend_from_slice(inputs);
        while let Some(l) = self.stack.pop() {
            self.visits += 1;
            let i = index(l);
            let count = &mut self.refs[i];
            if add {
                *count += 1;
                if *count != 1 {
                    continue;
                }
            } else {
                *count -= 1;
                if *count != 0 {
                    continue;
                }
            }
            if let Some(gate) = self.drivers[i] {
                area += gate.cell.area;
                self.stack.extend_from_slice(&gate.inputs);
            }
        }
        area
    }
}

pub(super) fn recover<'s, 'a>(
    g: &Aig,
    choices: &'s Choices<'a>,
    cost: &BTreeMap<Literal, f64>,
    gates: &[&'s Gate<'a>],
) -> Option<Vec<&'s Gate<'a>>> {
    let mut cover = Cover {
        drivers: vec![None; 2 * g.node_count()],
        refs: vec![0; 2 * g.node_count()],
        stack: vec![],
        visits: 0,
    };
    // Give bypassed nodes a feasible implementation in case a new cut
    // exposes them. Prefer direct matches to avoid paired inverter cycles.
    for (&l, options) in choices {
        if !l.neg && (1..=g.inputs.len()).contains(&(l.node.0 as usize)) {
            continue;
        }
        let price = |gate: &Gate| gate.cell.area + gate.inputs.iter().map(|i| cost[i]).sum::<f64>();
        cover.drivers[index(l)] = options
            .iter()
            .filter(|gate| gate.inputs != [!l])
            .min_by(|a, b| price(a).total_cmp(&price(b)))
            .or_else(|| options.first());
    }
    for &gate in gates {
        cover.drivers[index(gate.target)] = Some(gate);
    }
    cover.update(&g.roots().collect::<Vec<_>>(), true);
    let mut changed = false;
    // Bound repeated walks of deep single-use cones. Finish the current
    // edit before stopping so the selected cover is always complete.
    let budget = g.node_count().saturating_mul(256);
    'sweeps: for reverse in [true, false] {
        for j in 0..cover.refs.len() {
            let i = if reverse { cover.refs.len() - 1 - j } else { j };
            if cover.refs[i] == 0 {
                continue;
            }
            let Some(old) = cover.drivers[i] else {
                continue;
            };
            let l = old.target;
            if choices[&l].len() < 2 {
                continue;
            }
            if cover.visits >= budget {
                break 'sweeps;
            }
            let mut best = old;
            let mut area = old.cell.area + cover.update(&old.inputs, false);
            for gate in &choices[&l] {
                if cover.visits >= budget {
                    break;
                }
                if std::ptr::eq(gate, old) || gate.cell.area >= area {
                    continue;
                }
                // Every dependency is strictly earlier except a phase inverter.
                if gate.inputs == [!l]
                    && cover.drivers[index(!l)].is_some_and(|other| other.inputs == [l])
                {
                    continue;
                }
                let value = gate.cell.area + cover.update(&gate.inputs, true);
                cover.update(&gate.inputs, false);
                if value < area {
                    best = gate;
                    area = value;
                }
            }
            changed |= !std::ptr::eq(old, best);
            cover.drivers[i] = Some(best);
            cover.update(&best.inputs, true);
        }
    }
    if !changed {
        return None;
    }
    let mut result = Vec::new();
    for id in 0..g.node_count() {
        for inv in [false, true] {
            for i in [2 * id, 2 * id + 1] {
                if let Some(gate) = cover.drivers[i] {
                    if cover.refs[i] > 0 && (gate.inputs == [!gate.target]) == inv {
                        result.push(gate);
                    }
                }
            }
        }
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ir::NodeId;

    #[test]
    fn refcounts_charge_shared_fanin_only_once_and_undo_trials() {
        let lib = techlib::parse_liberty(
            "edu",
            include_str!("../../../../examples/techlib/educational.lib"),
        )
        .unwrap();
        let input = Literal::positive(NodeId(1));
        let root = Literal::positive(NodeId(2));
        let gate = Gate {
            target: root,
            cell: lib.cell("AND2").unwrap(),
            output: "Y",
            inputs: vec![input, !input],
        };
        let inv = Gate {
            target: !input,
            cell: lib.cell("INV").unwrap(),
            output: "Y",
            inputs: vec![input],
        };
        let mut c = Cover {
            drivers: vec![None; 6],
            refs: vec![0; 6],
            stack: vec![],
            visits: 0,
        };
        c.drivers[index(root)] = Some(&gate);
        c.drivers[index(!input)] = Some(&inv);
        let cost = gate.cell.area + inv.cell.area;
        assert_eq!(c.update(&[root, root], true), cost);
        assert_eq!(c.update(&[root], false), 0.);
        let saved = c.refs.clone();
        assert_eq!(c.update(&[!input, root], true), 0.);
        assert_eq!(c.update(&[!input, root], false), 0.);
        assert_eq!(c.refs, saved);
        assert_eq!(c.update(&[root], false), cost);
        assert!(c.refs.iter().all(|&count| count == 0));
    }
}
