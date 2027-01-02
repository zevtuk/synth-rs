//! Screen local edits through affected fanout, including sibling paths.
//! Fully analyze every candidate that could replace the incumbent.
mod group;
mod phase;
mod predecode;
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
    /// Spend positive setup slack on lower-area realizations after rematching.
    pub recover_area: bool,
    /// CPU and incremental memory limits for independent local trials.
    /// Nested architecture trials and callers without an explicit limit run serially.
    pub jobs: Option<std::num::NonZeroUsize>,
    pub memory_mib: Option<std::num::NonZeroUsize>,
}

struct Change {
    root: Instance,
    // With a two-gate cut, None means the private producer is absorbed.
    producer: Option<Instance>,
}

struct Trial {
    index: usize,
    child: Option<(usize, BitId)>,
    change: Change,
}

impl Trial {
    fn apply(&self, base: &MappedNetlist) -> MappedNetlist {
        let mut trial = base.clone();
        trial.module.instances[self.index] = self.change.root.clone();
        if let Some((index, wire)) = self.child {
            if let Some(inner) = &self.change.producer {
                trial.module.instances[index] = inner.clone();
            } else {
                trial.module.instances.remove(index);
                trial.module.bits.retain(|b| b.id != wire);
            }
        }
        trial
    }
}

// Keep the original first pass and area recovery budgets. Grant one
// additional batch at a time only while a near miss is improving.
const BATCH: usize = 128;
const TIMING_LIMIT: usize = 8 * BATCH;

fn extend_budget(used: usize, previous: f64, slack: f64, period: f64) -> bool {
    used < TIMING_LIMIT && slack < 0. && slack >= -0.1 * period && slack > previous
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct TimingSearch {
    pub load_repairs: usize,
    pub trials: usize,
    pub screened: usize,
    pub avoided: usize,
    pub unavailable: usize,
    pub changes: usize,
    pub truncated: bool,
    pub area_before_recovery: Option<f64>,
    pub recovery_trials: usize,
    pub recovery_changes: usize,
    /// Full timing trials and accepted output-bank factorizations.
    pub predecode_trials: usize,
    pub predecode_changes: usize,
    /// Subset of area recovery devoted to multi-cell polarity changes.
    pub phase_trials: usize,
    pub phase_changes: usize,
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
fn better(
    area: f64,
    endpoints: &[techlib::sta::Endpoint],
    b: &TimingReport,
    meet_only: bool,
) -> bool {
    if meet_only
        && endpoints[0].slack_ns >= 0.
        && b.endpoints[0].slack_ns >= 0.
        && area != b.graph.area
    {
        return area < b.graph.area;
    }
    for (x, y) in endpoints.iter().zip(&b.endpoints) {
        if x.slack_ns != y.slack_ns {
            return x.slack_ns > y.slack_ns;
        }
    }
    area < b.graph.area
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
    let mut repairs = 0;
    let report = match analyze_timing(net, lib, sdc) {
        Ok(report) => report,
        Err(original) if original.code == "E_LIB" => {
            let mut trial = net.clone();
            repairs = super::load::repair(&mut trial, lib, sdc)?;
            if repairs == 0 {
                return Err(original);
            }
            let report = analyze_timing(&trial, lib, sdc)?;
            let stats = techlib::validate_mapped(&trial, lib)?;
            if goal.max_area.is_some_and(|max| stats.area > max)
                || goal.max_depth.is_some_and(|max| stats.depth > max)
            {
                return Err(error("load repair exceeds mapping limit"));
            }
            *net = trial;
            report
        }
        Err(e) => return Err(e),
    };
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
    if goal.meet_only && report.endpoints[0].slack_ns >= 0. && !goal.recover_area {
        return Ok(TimingSearch {
            load_repairs: repairs,
            changes: repairs,
            ..Default::default()
        });
    }
    let search = Search {
        lib,
        sdc,
        k,
        goal,
        matcher: CutMatcher::new(lib)?,
    };
    // Absorption can remove a cheaper implementation that downsizing
    // alone cannot reconstruct. Keep it if it met every requested limit.
    let fallback = if goal.recover_area
        && !goal.meet_only
        && report.endpoints[0].slack_ns >= 0.
        && search.within_limits(net, &report)?
    {
        Some((report.graph.area, net.clone()))
    } else {
        None
    };
    let mut stats = search.phase(net, report, false)?;
    stats.load_repairs = repairs;
    stats.changes += repairs;
    if goal.recover_area {
        // Timing may have explored tied paths past its published checkpoint.
        // Always recover from the committed cover, under the original SDC.
        let start = analyze_timing(net, lib, sdc)?;
        stats.area_before_recovery = Some(start.graph.area);
        let recovery = search.phase(net, start, true)?;
        stats.predecode_trials = recovery.predecode_trials;
        stats.predecode_changes = recovery.predecode_changes;
        stats.phase_trials = recovery.phase_trials;
        stats.phase_changes = recovery.phase_changes;
        stats.recovery_trials = recovery.trials;
        stats.recovery_changes = recovery.changes;
        stats.changes += recovery.changes;
        stats.trials += recovery.trials;
        stats.screened += recovery.screened;
        stats.avoided += recovery.avoided;
        stats.unavailable += recovery.unavailable;
        stats.truncated |= recovery.truncated;
        if let Some((area, baseline)) = fallback {
            if techlib::validate_mapped(net, lib)?.area > area {
                *net = baseline;
                stats.recovery_changes += 1;
                stats.changes += 1;
            }
        }
    }
    Ok(stats)
}

// A global worst-slack comparison alone can hide a new violation on a
// different endpoint. Match checks by identity even when slack order changes.
type Check<'a> = (&'a str, BitId, bool, bool);
fn check_key(e: &techlib::sta::Endpoint) -> Check<'_> {
    (
        &e.label,
        e.bit,
        e.launch == ir::Edge::Posedge,
        e.capture == ir::Edge::Posedge,
    )
}

struct RecoveryLimits<'a> {
    area: f64,
    floors: BTreeMap<Check<'a>, f64>,
}

impl<'a> RecoveryLimits<'a> {
    fn new(report: &'a TimingReport) -> Self {
        Self {
            area: report.graph.area,
            floors: report
                .endpoints
                .iter()
                .map(|e| (check_key(e), e.slack_ns.min(0.)))
                .collect(),
        }
    }

    fn improves(
        &self,
        area: f64,
        endpoints: &[techlib::sta::Endpoint],
        incumbent: &TimingReport,
    ) -> bool {
        area < self.area
            && (area < incumbent.graph.area
                || (area == incumbent.graph.area && better(area, endpoints, incumbent, false)))
            && endpoints.len() == self.floors.len()
            && endpoints.iter().all(|e| {
                self.floors
                    .get(&check_key(e))
                    .is_some_and(|&min| e.slack_ns >= min)
            })
    }
}

struct Search<'a> {
    lib: &'a TechLibrary,
    sdc: &'a TimingConstraints,
    matcher: CutMatcher<'a>,
    k: usize,
    goal: TimingGoal,
}

impl Search<'_> {
    fn cones<'a>(
        &self,
        root: &Instance,
        net: &'a MappedNetlist,
        report: &TimingReport,
        indices: &BTreeMap<ir::InstanceId, usize>,
    ) -> Vec<Option<(&'a Instance, BitId)>> {
        let mut cones = vec![None];
        for pin in &self.lib.cell(&root.cell).unwrap().input_pins {
            let id = root.pins[pin];
            let node = &report.graph.nodes[&id];
            if node.sinks.len() == 1 && node.outputs.is_empty() {
                if let Driver::Logic { instance, .. } = node.driver {
                    cones.push(Some((&net.module.instances[indices[&instance]], id)));
                }
            }
        }
        cones
    }

    fn within_limits(&self, net: &MappedNetlist, report: &TimingReport) -> Result<bool, IrError> {
        if self
            .goal
            .max_area
            .is_some_and(|cap| report.graph.area > cap)
        {
            return Ok(false);
        }
        if let Some(limit) = self.goal.max_depth {
            return Ok(techlib::validate_mapped(net, self.lib)?.depth <= limit);
        }
        Ok(true)
    }

    fn phase(
        &self,
        net: &mut MappedNetlist,
        mut report: TimingReport,
        recover: bool,
    ) -> Result<TimingSearch, IrError> {
        let (lib, sdc, k, goal) = (self.lib, self.sdc, self.k, self.goal);
        let mut stats = TimingSearch::default();
        // Share terms before sizing so reduced fanout can expose cheaper
        // drivers. RecoveryLimits also guards each failing endpoint.
        if recover {
            self.predecode(net, &mut report, &mut stats)?;
            stats.predecode_trials = stats.trials;
            stats.predecode_changes = stats.changes;
        }
        let mut current = net.clone();
        let mut checkpoint = (report.endpoints[0].slack_ns, report.graph.area);
        let mut steps = stats.changes;
        let mut budget = BATCH;
        let mut batch_start = checkpoint.0;
        let audit = std::env::var_os("SYNTH_RS_CHECK_INCREMENTAL").is_some();
        let jobs = goal.jobs.map_or(1, usize::from);
        let mut scheduler = crate::budget::Budget::new(
            Some(jobs),
            if jobs == 1 {
                Some(1)
            } else {
                goal.memory_mib.map(usize::from)
            },
        );
        while recover || !goal.meet_only || report.endpoints[0].slack_ns < 0. {
            let limits = recover.then(|| RecoveryLimits::new(&report));
            let mut best = None;
            let local = techlib::sta::LocalTrials::new(&report, &current, lib);
            let indices: BTreeMap<_, _> = current
                .module
                .instances
                .iter()
                .enumerate()
                .map(|(i, inst)| (inst.id, i))
                .collect();
            let mut visited = BTreeSet::new();
            // Gates outside the worst path can have the most spare slack.
            let roots: Vec<_> = if recover {
                report.graph.combinational_order.clone()
            } else {
                let mut path = report.path(0).unwrap();
                path.reverse();
                // A late pin permutation at the far end of the path can otherwise
                // consume the budget before a slow carry stage gets a trial.
                if budget > BATCH {
                    path.sort_by(|a, b| b.delay_ns.total_cmp(&a.delay_ns));
                }
                path.iter().map(|step| step.bit).collect()
            };
            let mut trials = Vec::new();
            'path: for bit in roots {
                let Driver::Logic { instance, .. } = report.graph.nodes[&bit].driver else {
                    continue;
                };
                let index = indices[&instance];
                let root = &current.module.instances[index];
                if !visited.insert(instance) {
                    continue;
                }
                let cones = self.cones(root, &current, &report, &indices);
                for child in cones {
                    // The cover proof expands gates in producer-first order.
                    // Move only leaves already available before the producer.
                    let rotation_safe = !recover
                        && child.is_some_and(|(producer, wire)| {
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
                    for replacement in
                        alternatives(root, child, lib, &self.matcher, rotation_safe, k)?
                    {
                        if recover {
                            // Rotations are disabled here. A two-gate match removes
                            // its private producer, so count both cells' areas.
                            let old = lib.cell(&root.cell).unwrap().area
                                + child.map_or(0., |(p, _)| lib.cell(&p.cell).unwrap().area);
                            if lib.cell(&replacement.root.cell).unwrap().area >= old {
                                continue;
                            }
                        }
                        if stats.trials == budget {
                            stats.truncated = true;
                            break 'path;
                        }
                        stats.trials += 1;
                        trials.push(Trial {
                            index,
                            child: child.map(|(p, wire)| (indices[&p.id], wire)),
                            change: replacement,
                        });
                    }
                }
            }
            // Only siblings of the same immutable snapshot may compete.
            // No ranking or fanout index survives the single winning edit.
            let rebuild = |edit: &Trial| {
                let trial = edit.apply(&current);
                let full = analyze_timing(&trial, lib, sdc);
                (trial, full)
            };
            // Reserve worker stack plus space for a cloned net and full graph.
            let mib =
                8 + (current.module.bits.len() + current.module.instances.len()).div_ceil(256);
            let mut diagnostic = None;
            let scheduled = scheduler.ordered(
                &trials,
                mib,
                |edit, _| {
                    let prediction = match &local {
                        Some(index) if edit.change.producer.is_none() => index.score(
                            &edit.change.root,
                            edit.child.map(|(i, _)| current.module.instances[i].id),
                        ),
                        _ => Ok(None),
                    };
                    let full = (audit || matches!(prediction, Ok(None))).then(|| rebuild(edit));
                    Ok((prediction, full))
                },
                |edit, (prediction, prepared)| {
                    let consider = || -> Result<(), IrError> {
                        let incumbent = best.as_ref().map_or(&report, |(_, r)| r);
                        let improves = |area, endpoints: &[techlib::sta::Endpoint]| match &limits {
                            Some(bounds) => bounds.improves(area, endpoints, incumbent),
                            None => better(area, endpoints, incumbent, goal.meet_only),
                        };
                        // Rotations may change topological order. Every potential
                        // winner still needs full STA and the original limit checks.
                        let reject = match &prediction {
                            Ok(Some((area, ends))) => !improves(*area, ends),
                            Err(e) if e.code == "E_LIB" => true,
                            _ => false,
                        };
                        if !matches!(prediction, Ok(None)) {
                            stats.screened += 1;
                        }
                        if reject && !audit {
                            stats.avoided += 1;
                            if prediction.is_err() {
                                stats.unavailable += 1;
                            }
                            return Ok(());
                        }
                        let (trial, full) = prepared.unwrap_or_else(|| rebuild(edit));
                        match (&prediction, &full) {
                            (Ok(None), _) => {}
                            (Ok(Some((area, ends))), Ok(r))
                                if *area == r.graph.area && *ends == r.endpoints => {}
                            (Err(a), Err(b)) if a.code == b.code => {}
                            _ => {
                                return Err(error(
                                    "incremental timing disagrees with full analysis",
                                ))
                            }
                        }
                        let next = match full {
                            Ok(r) => r,
                            // A legal alternative can move a load or slew outside
                            // characterization. Never extrapolate to score it.
                            Err(e) if e.code == "E_LIB" => {
                                stats.unavailable += 1;
                                return Ok(());
                            }
                            Err(e) => return Err(e),
                        };
                        if !next.unconstrained.is_empty()
                            || next.endpoints.len() != report.endpoints.len()
                            || !self.within_limits(&trial, &next)?
                        {
                            return Ok(());
                        }
                        if improves(next.graph.area, &next.endpoints) {
                            best = Some((trial, next));
                        }
                        Ok(())
                    };
                    consider().map_err(|err| {
                        diagnostic = Some(err);
                        "timing trial failed".to_string()
                    })
                },
            );
            if let Err(message) = scheduled {
                return Err(diagnostic.unwrap_or_else(|| error(message)));
            }
            let Some((trial, next)) = best else {
                break;
            };
            steps += 1;
            current = trial;
            report = next;
            let slack = report.endpoints[0].slack_ns;
            if recover
                || slack > checkpoint.0
                || (slack == checkpoint.0 && report.graph.area < checkpoint.1)
            {
                checkpoint = (slack, report.graph.area);
                net.clone_from(&current);
                stats.changes = steps;
            }
            if stats.truncated {
                if !recover && extend_budget(budget, batch_start, slack, sdc.clock.period_ns) {
                    budget += BATCH;
                    batch_start = slack;
                    stats.truncated = false;
                    continue;
                }
                break;
            }
        }
        if recover && stats.truncated && report.endpoints[0].slack_ns >= 0. {
            self.recover_groups(net, &mut report, &mut stats)?;
        }
        if recover && report.endpoints[0].slack_ns >= 0. {
            self.rewrite_phases(net, &mut report, &mut stats)?;
        }
        Ok(stats)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extra_batches_require_progress_near_the_deadline_and_have_a_hard_cap() {
        assert!(extend_budget(BATCH, -0.15, -0.1, 1.));
        assert!(extend_budget(TIMING_LIMIT - BATCH, -1., -0.2, 2.));
        assert!(!extend_budget(TIMING_LIMIT, -0.02, -0.01, 1.));
        assert!(!extend_budget(BATCH, -0.1, -0.1, 1.));
        assert!(!extend_budget(BATCH, -0.2, -0.101, 1.));
        assert!(!extend_budget(BATCH, -0.1, 0., 1.));
        assert!(!extend_budget(BATCH, -0.1, 0.01, 1.));
    }
}
