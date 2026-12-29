//! Timing-driven local covering. Re-evaluate the whole design because a
//! different pin capacitance also changes upstream delays and sibling paths.
use super::{cover::error, CutMatcher};
use crate::aig::Cut;
use ir::{BitId, Instance, IrError, MappedNetlist, NodeId};
use std::collections::{BTreeMap, BTreeSet};
use techlib::{analyze_timing, graph::Driver, TechLibrary, TimingConstraints, TimingReport};

#[derive(Debug, Default, Clone, Copy)]
pub struct TimingGoal {
    pub max_area: Option<f64>,
    pub max_depth: Option<usize>,
    /// Stop at setup closure and prefer the cheapest closing move.
    pub meet_only: bool,
}

struct Change {
    root: Instance,
    // With a two-gate cut, None means the private producer is absorbed.
    producer: Option<Instance>,
}

/// Bound the expensive full STA rebuilds per cover independently of design size.
const MAX_TRIALS: usize = 128;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TimingSearch {
    pub trials: usize,
    pub unavailable: usize,
    pub changes: usize,
    pub truncated: bool,
}

// A local cut contains a gate and optionally one private producer. Its
// leaves are actual wires. Never assume a free inverter on either side.
fn alternatives(
    root: &Instance,
    child: Option<(&Instance, BitId)>,
    lib: &TechLibrary,
    matcher: &CutMatcher,
    rotation_safe: bool,
    k: usize,
) -> Result<Vec<Change>, IrError> {
    let cell = lib.cell(&root.cell).unwrap();
    if cell.ff.is_some() || cell.output_pins.len() != 1 {
        return Ok(vec![]);
    }
    let inputs = |inst: &Instance| {
        lib.cell(&inst.cell)
            .unwrap()
            .input_pins
            .iter()
            .map(|p| inst.pins[p])
            .collect::<Vec<_>>()
    };
    let mut leaves = inputs(root);
    if let Some((producer, wire)) = child {
        let model = lib.cell(&producer.cell).unwrap();
        if model.ff.is_some() || model.output_pins.len() != 1 {
            return Ok(vec![]);
        }
        leaves.retain(|&id| id != wire);
        leaves.extend(inputs(producer));
    }
    leaves.sort();
    leaves.dedup();
    if leaves.is_empty() || leaves.len() > k {
        return Ok(vec![]);
    }
    let mut truth = 0;
    for row in 0..1usize << leaves.len() {
        let eval = |inst: &Instance, intermediate: Option<(BitId, usize)>| {
            let model = lib.cell(&inst.cell).unwrap();
            let mut index = 0;
            for (i, pin) in model.input_pins.iter().enumerate() {
                let wire = inst.pins[pin];
                let bit = intermediate.filter(|(id, _)| *id == wire).map_or_else(
                    || (row >> leaves.binary_search(&wire).unwrap()) & 1,
                    |(_, v)| v,
                );
                index |= bit << i;
            }
            usize::from(model.output_pins[0].function.as_ref().unwrap().as_bytes()[index] == b'1')
        };
        let internal = child.map(|(inst, id)| (id, eval(inst, None)));
        truth |= (eval(root, internal) as u16) << row;
    }
    let cut = Cut {
        leaves: (1..=leaves.len() as u32).map(NodeId).collect(),
        truth,
    };
    let output = root.pins[&cell.output_pins[0].name];
    let mut choices = vec![];
    for m in matcher.match_cut(&cut)? {
        if m.output_inverted || m.cell.output_pins.len() != 1 || m.inputs.iter().any(|(_, l)| l.neg)
        {
            continue;
        }
        let mut pins: BTreeMap<_, _> = m
            .inputs
            .into_iter()
            .map(|(p, l)| (p.to_owned(), leaves[l.node.0 as usize - 1]))
            .collect();
        pins.insert(m.output.to_owned(), output);
        let next = Instance {
            cell: m.cell.name.clone(),
            pins,
            ..root.clone()
        };
        if next != *root {
            choices.push(Change {
                root: next,
                producer: None,
            });
        }
    }
    // For a two-level binary cone, try exchanging the root's side input
    // with either producer input. Test symmetry of the *composed* function,
    // which also handles mixed phases such as XOR followed by XNOR.
    if let Some((producer, wire)) =
        child.filter(|_| rotation_safe && leaves.len() == 3 && cell.input_pins.len() == 2)
    {
        let model = lib.cell(&producer.cell).unwrap();
        if model.input_pins.len() == 2 {
            let side = cell
                .input_pins
                .iter()
                .find(|p| root.pins[*p] != wire)
                .unwrap();
            let a = leaves.binary_search(&root.pins[side]).unwrap();
            for pin in &model.input_pins {
                let b = leaves.binary_search(&producer.pins[pin]).unwrap();
                if (0..8usize).all(|row| {
                    let swap = ((row >> a) ^ (row >> b)) & 1;
                    let other = row ^ (swap << a) ^ (swap << b);
                    (truth >> row) & 1 == (truth >> other) & 1
                }) {
                    let mut parent = root.clone();
                    let mut inner = producer.clone();
                    parent.pins.insert(side.clone(), producer.pins[pin]);
                    inner.pins.insert(pin.clone(), root.pins[side]);
                    choices.push(Change {
                        root: parent,
                        producer: Some(inner),
                    });
                }
            }
        }
    }
    Ok(choices)
}

// Ordered slack vectors allow progress across tied critical endpoints.
// Keep the best WNS/area checkpoint, so partial tie breaking cannot cost area.
fn better(a: &TimingReport, b: &TimingReport, meet_only: bool) -> bool {
    if meet_only
        && a.endpoints[0].slack_ns >= 0.
        && b.endpoints[0].slack_ns >= 0.
        && a.graph.area != b.graph.area
    {
        return a.graph.area < b.graph.area;
    }
    for (x, y) in a.endpoints.iter().zip(&b.endpoints) {
        if x.slack_ns != y.slack_ns {
            return x.slack_ns > y.slack_ns;
        }
    }
    a.graph.area < b.graph.area
}

pub(super) fn refine(
    net: &mut MappedNetlist,
    lib: &TechLibrary,
    sdc: &TimingConstraints,
    k: usize,
    goal: TimingGoal,
) -> Result<TimingSearch, IrError> {
    if goal
        .max_area
        .is_some_and(|cap| !cap.is_finite() || cap < 0.)
    {
        return Err(error("invalid timing area limit"));
    }
    let mut report = analyze_timing(net, lib, sdc)?;
    if !report.unconstrained.is_empty() || report.endpoints.is_empty() {
        return Err(IrError {
            code: "E_SDC",
            layer: "sta",
            message: "timing mapping requires fully constrained paths and at least one timed check"
                .into(),
            span: None,
            notes: vec![],
        });
    }
    if goal.meet_only && report.endpoints[0].slack_ns >= 0. {
        return Ok(TimingSearch::default());
    }
    let matcher = CutMatcher::new(lib)?;
    let mut current = net.clone();
    let mut checkpoint = (report.endpoints[0].slack_ns, report.graph.area);
    let mut stats = TimingSearch::default();
    let mut steps = 0;
    while !goal.meet_only || report.endpoints[0].slack_ns < 0. {
        let mut best = None;
        let indices: BTreeMap<_, _> = current
            .module
            .instances
            .iter()
            .enumerate()
            .map(|(i, inst)| (inst.id, i))
            .collect();
        let mut visited = BTreeSet::new();
        'path: for step in report.path(0).unwrap().iter().rev() {
            let Driver::Logic { instance, .. } = report.graph.nodes[&step.bit].driver else {
                continue;
            };
            let index = indices[&instance];
            let root = &current.module.instances[index];
            if !visited.insert(instance) {
                continue;
            }
            let mut cones = vec![None];
            for pin in &lib.cell(&root.cell).unwrap().input_pins {
                let id = root.pins[pin];
                let node = &report.graph.nodes[&id];
                if node.sinks.len() == 1 && node.outputs.is_empty() {
                    if let Driver::Logic { instance, .. } = node.driver {
                        cones.push(Some((&current.module.instances[indices[&instance]], id)));
                    }
                }
            }
            for child in cones {
                // The cover proof expands gates in producer-first order.
                // Move only leaves already available before the producer.
                let rotation_safe = child.is_some_and(|(producer, wire)| {
                    lib.cell(&root.cell).unwrap().input_pins.iter().all(|pin| {
                        let id = root.pins[pin];
                        id == wire
                            || match report.graph.nodes[&id].driver {
                                Driver::Logic { instance, .. } => {
                                    indices[&instance] < indices[&producer.id]
                                }
                                _ => true,
                            }
                    })
                });
                for replacement in alternatives(root, child, lib, &matcher, rotation_safe, k)? {
                    if stats.trials == MAX_TRIALS {
                        stats.truncated = true;
                        break 'path;
                    }
                    stats.trials += 1;
                    let mut trial = current.clone();
                    trial.module.instances[index] = replacement.root;
                    if let Some((producer, wire)) = child {
                        if let Some(inner) = replacement.producer {
                            trial.module.instances[indices[&producer.id]] = inner;
                        } else {
                            trial.module.instances.retain(|i| i.id != producer.id);
                            trial.module.bits.retain(|b| b.id != wire);
                        }
                    }
                    let next = match analyze_timing(&trial, lib, sdc) {
                        Ok(r) => r,
                        // A legal alternative can move a load or slew outside
                        // characterization. Never extrapolate to score it.
                        Err(e) if e.code == "E_LIB" => {
                            stats.unavailable += 1;
                            continue;
                        }
                        Err(e) => return Err(e),
                    };
                    if goal.max_area.is_some_and(|cap| next.graph.area > cap)
                        || !next.unconstrained.is_empty()
                        || next.endpoints.len() != report.endpoints.len()
                    {
                        continue;
                    }
                    if let Some(limit) = goal.max_depth {
                        if techlib::validate_mapped(&trial, lib)?.depth > limit {
                            continue;
                        }
                    }
                    let incumbent = best.as_ref().map_or(&report, |(_, r)| r);
                    if better(&next, incumbent, goal.meet_only) {
                        best = Some((trial, next));
                    }
                }
            }
        }
        let Some((trial, next)) = best else {
            break;
        };
        steps += 1;
        current = trial;
        report = next;
        let slack = report.endpoints[0].slack_ns;
        if slack > checkpoint.0 || (slack == checkpoint.0 && report.graph.area < checkpoint.1) {
            checkpoint = (slack, report.graph.area);
            net.clone_from(&current);
            stats.changes = steps;
        }
        if stats.truncated {
            break;
        }
    }
    Ok(stats)
}
