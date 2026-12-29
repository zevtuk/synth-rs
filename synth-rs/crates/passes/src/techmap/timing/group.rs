//! Try disjoint substitutions together and split rejected groups.
use super::*;
use ir::InstanceId;

// At most 63 full timing analyses, even if every group fails.
pub(super) const MAX_SPLITS: usize = 5;

pub(super) struct Edit {
    pub(super) replace: Vec<Instance>,
    pub(super) remove: Vec<(InstanceId, BitId)>,
}

impl Search<'_> {
    // Pick the largest saving at each root, preserving match order on ties.
    // No rotations: an absorbed producer belongs exclusively to this root.
    fn edits(&self, net: &MappedNetlist, report: &TimingReport) -> Result<Vec<Edit>, IrError> {
        let indices: BTreeMap<_, _> = net
            .module
            .instances
            .iter()
            .enumerate()
            .map(|(i, inst)| (inst.id, i))
            .collect();
        let mut used = BTreeSet::new();
        let mut edits = Vec::new();
        for bit in &report.graph.combinational_order {
            let Driver::Logic { instance, .. } = report.graph.nodes[bit].driver else {
                continue;
            };
            if used.contains(&instance) {
                continue;
            }
            let root = &net.module.instances[indices[&instance]];
            let mut best = None;
            let mut saving = 0.;
            for child in self.cones(root, net, report, &indices) {
                if child.is_some_and(|(p, _)| used.contains(&p.id)) {
                    continue;
                }
                let old = self.lib.cell(&root.cell).unwrap().area
                    + child.map_or(0., |(p, _)| self.lib.cell(&p.cell).unwrap().area);
                for change in alternatives(root, child, self.lib, &self.matcher, false, self.k)? {
                    let delta = old - self.lib.cell(&change.root.cell).unwrap().area;
                    if delta > saving {
                        saving = delta;
                        best = Some(Edit {
                            replace: vec![change.root],
                            remove: child.map(|(p, b)| (p.id, b)).into_iter().collect(),
                        });
                    }
                }
            }
            if let Some(edit) = best {
                used.insert(instance);
                for &(id, _) in &edit.remove {
                    used.insert(id);
                }
                edits.push(edit);
                if edits.len() == BATCH {
                    break;
                }
            }
        }
        Ok(edits)
    }

    pub(super) fn recover_groups(
        &self,
        net: &mut MappedNetlist,
        report: &mut TimingReport,
        stats: &mut TimingSearch,
    ) -> Result<(), IrError> {
        let edits = self.edits(net, report)?;
        if !edits.is_empty() {
            self.try_group(net, report, stats, &edits, MAX_SPLITS)?;
        }
        Ok(())
    }

    // Each edit preserves its external functions. Loads and timing paths can
    // still interact, so score the entire group against the latest cover.
    pub(super) fn try_group(
        &self,
        net: &mut MappedNetlist,
        report: &mut TimingReport,
        stats: &mut TimingSearch,
        edits: &[Edit],
        splits: usize,
    ) -> Result<(), IrError> {
        let mut trial = net.clone();
        let roots: BTreeMap<_, _> = edits
            .iter()
            .flat_map(|e| &e.replace)
            .map(|r| (r.id, r))
            .collect();
        let (removed, wires): (BTreeSet<_>, BTreeSet<_>) =
            edits.iter().flat_map(|e| e.remove.iter().copied()).unzip();
        trial.module.instances.retain_mut(|i| {
            if let Some(root) = roots.get(&i.id) {
                i.clone_from(root);
            }
            !removed.contains(&i.id)
        });
        trial.module.bits.retain(|b| !wires.contains(&b.id));
        stats.trials += 1;
        match analyze_timing(&trial, self.lib, self.sdc) {
            Ok(next) => {
                if next.unconstrained.is_empty()
                    && RecoveryLimits::new(report).improves(
                        next.graph.area,
                        &next.endpoints,
                        report,
                    )
                    && self.within_limits(&trial, &next)?
                {
                    *net = trial;
                    *report = next;
                    stats.changes += edits.len();
                    return Ok(());
                }
            }
            Err(e) if e.code == "E_LIB" => stats.unavailable += 1,
            Err(e) => return Err(e),
        }
        drop(trial);
        if splits > 0 && edits.len() > 1 {
            let (a, b) = edits.split_at(edits.len() / 2);
            self.try_group(net, report, stats, a, splits - 1)?;
            self.try_group(net, report, stats, b, splits - 1)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ir::{Bit, Direction::*, MappedPort};

    // Parallel pairs of inverters. Each pair costs 1 and can collapse to
    // a buffer costing 0.75. Only the first output has a tight deadline.
    fn pairs(n: u32) -> MappedNetlist {
        let mut net = MappedNetlist {
            library: "timed".into(),
            ..Default::default()
        };
        let m = &mut net.module;
        m.name = "pairs".into();
        m.bits = (0..=3 * n)
            .map(|id| Bit {
                id: BitId(id),
                name: format!("w{id}"),
                span: None,
                origin: None,
            })
            .collect();
        let port = |name: &str, direction, range: std::ops::RangeInclusive<u32>| MappedPort {
            name: name.into(),
            direction,
            bits: range.map(BitId).collect(),
        };
        m.ports = vec![
            port("clk", Input, 0..=0),
            port("data", Input, 1..=n),
            port("tight", Output, 2 * n + 1..=2 * n + 1),
            port("out", Output, 2 * n + 2..=3 * n),
        ];
        for i in 1..=2 * n {
            m.instances.push(Instance {
                id: InstanceId(i),
                cell: "INV".into(),
                pins: [("A".into(), BitId(i)), ("Y".into(), BitId(i + n))].into(),
                span: None,
                origin: None,
            });
        }
        net
    }

    #[test]
    fn split_only_commits_safe_subgroups_and_preserves_the_tight_pair() {
        let text = include_str!("../../../../../examples/techlib/timed.lib")
            .replace("0.04, 0.08, 0.18", "0.10, 0.12, 0.18");
        let lib = techlib::parse_liberty("timed.lib", &text).unwrap();
        let original = pairs(130);
        let goal = TimingGoal {
            meet_only: true,
            recover_area: true,
            ..Default::default()
        };
        for (period, depth) in [(0.15, None), (0.08, None), (0.15, Some(1))] {
            let mut net = original.clone();
            let sdc = techlib::parse_sdc(
                "pairs.sdc",
                &format!(
                    "create_clock -period {period} -name v clk
                 set_input_delay -clock v 0 data
                 set_output_delay -clock v {} tight
                 set_output_delay -clock v 0 out",
                    period - 0.08
                ),
                &net,
            )
            .unwrap();
            let goal = TimingGoal {
                max_depth: depth,
                ..goal
            };
            let stats = super::super::refine(&mut net, &lib, &sdc, 4, goal).unwrap();
            assert!(stats.truncated);
            assert!((BATCH + 1..=BATCH + 63).contains(&stats.recovery_trials));
            if period == 0.08 || depth.is_some() {
                assert_eq!(net, original);
                assert_eq!(stats.recovery_changes, 0);
                assert_eq!(stats.recovery_trials, BATCH + 63);
            } else {
                assert!(stats.recovery_changes > 100);
                assert_eq!(
                    net.module.bits.len() + stats.recovery_changes,
                    original.module.bits.len()
                );
                assert_eq!(
                    net.module.instances.len() + stats.recovery_changes,
                    original.module.instances.len()
                );
                let report = analyze_timing(&net, &lib, &sdc).unwrap();
                assert!(report.endpoints[0].slack_ns >= 0.);
                assert_eq!(
                    report.graph.area,
                    130. - 0.25 * stats.recovery_changes as f64
                );
            }
        }
    }
}
