//! Rematch a gate and its neighbors under a change of signal polarity.
use super::{group::Edit, *};
use ir::InstanceId;

impl Search<'_> {
    // Match the old truth table with exactly the phases the edit supplies.
    // A negative binding is legal only if its wire is already complemented.
    // CutMatcher handles permutations, so use the matched pin names.
    pub(super) fn rematch(
        &self,
        inst: &Instance,
        flipped: &BTreeMap<BitId, BitId>,
        output: Option<BitId>,
    ) -> Result<Option<Instance>, IrError> {
        let model = self.lib.cell(&inst.cell).unwrap();
        let n = model.input_pins.len();
        if model.ff.is_some() || model.output_pins.len() != 1 || n == 0 || n > self.k {
            return Ok(None);
        }
        let pin = &model.output_pins[0];
        let truth = pin
            .function
            .as_ref()
            .unwrap()
            .bytes()
            .enumerate()
            .fold(0u16, |acc, (i, v)| acc | (((v - b'0') as u16) << i));
        let cut = Cut {
            truth,
            leaves: (1..=n as u32).map(NodeId).collect(),
        };
        let inputs: Vec<_> = model.input_pins.iter().map(|p| inst.pins[p]).collect();
        let matches = self.matcher.match_cut(&cut)?;
        let best = matches
            .iter()
            .filter(|m| {
                m.cell.output_pins.len() == 1
                    && m.output_inverted == output.is_some()
                    && m.inputs
                        .iter()
                        .all(|(_, l)| l.neg == flipped.contains_key(&inputs[l.node.0 as usize - 1]))
            })
            .min_by(|a, b| a.cell.area.total_cmp(&b.cell.area));
        Ok(best.map(|m| {
            let mut pins: BTreeMap<_, _> = m
                .inputs
                .iter()
                .map(|(name, l)| {
                    let wire = inputs[l.node.0 as usize - 1];
                    (
                        name.to_string(),
                        flipped.get(&wire).copied().unwrap_or(wire),
                    )
                })
                .collect();
            pins.insert(m.output.into(), output.unwrap_or(inst.pins[&pin.name]));
            Instance {
                cell: m.cell.name.clone(),
                pins,
                ..inst.clone()
            }
        }))
    }

    pub(super) fn inverter(&self, inst: &Instance) -> Option<(BitId, BitId)> {
        let m = self.lib.cell(&inst.cell).unwrap();
        if m.ff.is_none()
            && m.input_pins.len() == 1
            && m.output_pins.len() == 1
            && m.output_pins[0].function.as_deref() == Some("10")
        {
            Some((
                inst.pins[&m.input_pins[0]],
                inst.pins[&m.output_pins[0].name],
            ))
        } else {
            None
        }
    }

    pub(super) fn rewrite_phases(
        &self,
        net: &mut MappedNetlist,
        report: &mut TimingReport,
        stats: &mut TimingSearch,
    ) -> Result<(), IrError> {
        let nodes = &report.graph.nodes;
        let instances: BTreeMap<_, _> = net.module.instances.iter().map(|i| (i.id, i)).collect();
        let mut used = BTreeSet::<InstanceId>::new();
        let mut edits = vec![];
        // Start near outputs. A bypassed inverter remains reserved even
        // when it has other sinks, so grouped edits cannot alter its input.
        'outer: for inv in net.module.instances.iter().rev() {
            let Some((wire, out)) = self.inverter(inv) else {
                continue;
            };
            let node = &nodes[&wire];
            let Driver::Logic { instance, .. } = node.driver else {
                continue;
            };
            if node.sinks.len() != 1
                || !node.outputs.is_empty()
                || used.contains(&inv.id)
                || used.contains(&instance)
            {
                continue;
            }
            let root = instances[&instance];
            let cell = self.lib.cell(&root.cell).unwrap();
            // For every root input, obtain its complement by bypassing
            // an inverter or changing the producer and ALL its consumers.
            // In the latter case the wire keeps its ID but changes polarity.
            let mut flipped = BTreeMap::new();
            let mut affected = BTreeSet::from([instance]);
            let mut touched = BTreeSet::from([instance, inv.id]);
            let mut remove = vec![(inv.id, wire)];
            for p in &cell.input_pins {
                let bit = root.pins[p];
                if flipped.contains_key(&bit) {
                    continue;
                }
                let input = &nodes[&bit];
                let Driver::Logic { instance: id, .. } = input.driver else {
                    continue 'outer;
                };
                if used.contains(&id) {
                    continue 'outer;
                }
                touched.insert(id);
                if let Some((a, _)) = self.inverter(instances[&id]) {
                    flipped.insert(bit, a);
                    if input.sinks.len() == 1 && input.outputs.is_empty() {
                        remove.push((id, bit));
                    }
                } else {
                    if !input.outputs.is_empty() || input.sinks.len() > BATCH {
                        continue 'outer;
                    }
                    flipped.insert(bit, bit);
                    affected.insert(id);
                    for sink in &input.sinks {
                        if used.contains(&sink.instance) {
                            continue 'outer;
                        }
                        affected.insert(sink.instance);
                        touched.insert(sink.instance);
                    }
                }
            }
            // Reconvergence: do not bypass an inverter whose input
            // would itself change polarity or disappear in this edit.
            if flipped
                .iter()
                .any(|(a, b)| a != b && flipped.contains_key(b))
            {
                continue;
            }
            let mut replace = vec![];
            let mut saving: f64 = remove
                .iter()
                .map(|(i, _)| self.lib.cell(&instances[i].cell).unwrap().area)
                .sum();
            for id in affected {
                let old = instances[&id];
                let m = self.lib.cell(&old.cell).unwrap();
                if m.ff.is_some() || m.output_pins.len() != 1 {
                    continue 'outer;
                }
                let y = old.pins[&m.output_pins[0].name];
                let target = if id == instance {
                    Some(out)
                } else if flipped.get(&y) == Some(&y) {
                    Some(y)
                } else {
                    None
                };
                let Some(next) = self.rematch(old, &flipped, target)? else {
                    continue 'outer;
                };
                saving += m.area - self.lib.cell(&next.cell).unwrap().area;
                replace.push(next);
            }
            if saving > 0. {
                edits.push(Edit { replace, remove });
                used.extend(touched);
                if edits.len() == BATCH {
                    break;
                }
            }
        }
        if !edits.is_empty() {
            let (trials, changes) = (stats.trials, stats.changes);
            self.try_group(net, report, stats, &edits, group::MAX_SPLITS)?;
            stats.phase_trials = stats.trials - trials;
            stats.phase_changes = stats.changes - changes;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ir::{Bit, Direction::*, MappedPort};

    // x = NAND(a,b), y = x & !c, z = !x. To remove y's output
    // inverter, x must become AND and the other sink must become BUF.
    fn fixture() -> MappedNetlist {
        let mut net = MappedNetlist {
            library: "timed".into(),
            ..Default::default()
        };
        let m = &mut net.module;
        m.name = "phase".into();
        m.bits = (0..9)
            .map(|i| Bit {
                id: BitId(i),
                name: format!("w{i}"),
                span: None,
                origin: None,
            })
            .collect();
        let port = |name: &str, direction, ids: &[u32]| MappedPort {
            name: name.into(),
            direction,
            bits: ids.iter().copied().map(BitId).collect(),
        };
        m.ports = vec![
            port("clk", Input, &[0]),
            port("data", Input, &[1, 2, 3]),
            port("out", Output, &[7, 8]),
        ];
        let gate = |id, name: &str, pins: &[(&str, u32)]| Instance {
            id: InstanceId(id),
            cell: name.into(),
            pins: pins.iter().map(|&(p, b)| (p.into(), BitId(b))).collect(),
            origin: None,
            span: None,
        };
        m.instances = vec![
            gate(0, "NAND2", &[("A", 1), ("B", 2), ("Y", 4)]),
            gate(1, "INV", &[("A", 3), ("Y", 5)]),
            gate(2, "NAND2", &[("A", 4), ("B", 5), ("Y", 6)]),
            gate(3, "INV", &[("A", 6), ("Y", 7)]),
            gate(4, "INV", &[("A", 4), ("Y", 8)]),
        ];
        net
    }

    fn rewrite(net: &mut MappedNetlist, area: f64, delay: f64, allow_buffer: bool) -> TimingSearch {
        let base = include_str!("../../../../../examples/techlib/timed.lib");
        let dual = format!(
            r#"
        cell (DUAL) {{
            area : {area};
            pin (I) {{ direction : input; capacitance : 0.01; }}
            pin (J) {{ direction : input; capacitance : 0.01; }}
            pin (O) {{ direction : output; function : "!(I | J)";
                timing () {{ related_pin : "I"; cell_rise (scalar) {{ values ("{delay}"); }} cell_fall (scalar) {{ values ("{delay}"); }} }}
                timing () {{ related_pin : "J"; cell_rise (scalar) {{ values ("{delay}"); }} cell_fall (scalar) {{ values ("{delay}"); }} }}
            }}
        }}"#
        );
        let direct = dual.replace("DUAL", "DIRECT").replace("!(I | J)", "I & J");
        let text = base.replace("cell (AND3)", &format!("{dual}\n{direct}\ncell (AND3)"));
        let mut lib = techlib::parse_liberty("phase.lib", &text).unwrap();
        if !allow_buffer {
            lib.cells.retain(|c| c.name != "BUF");
        }
        let sdc = techlib::parse_sdc(
            "phase.sdc",
            "create_clock -name v -period 0.5 clk
        set_input_delay -clock v 0 data
        set_output_delay -clock v 0 out",
            net,
        )
        .unwrap();
        let mut report = analyze_timing(net, &lib, &sdc).unwrap();
        assert!(report.endpoints[0].slack_ns > 0.);
        let search = Search {
            lib: &lib,
            sdc: &sdc,
            k: 3,
            goal: TimingGoal::default(),
            matcher: CutMatcher::new(&lib).unwrap(),
        };
        let mut stats = TimingSearch::default();
        search.rewrite_phases(net, &mut report, &mut stats).unwrap();
        assert_eq!(report, analyze_timing(net, &lib, &sdc).unwrap());
        stats
    }

    #[test]
    fn rematches_side_fanout_and_counts_the_whole_cone() {
        let mut net = fixture();
        let stats = rewrite(&mut net, 1., 0.1, true);
        assert_eq!((stats.phase_trials, stats.phase_changes), (1, 1));
        let gates = &net.module.instances;
        assert_eq!(
            gates.iter().map(|g| g.cell.as_str()).collect::<Vec<_>>(),
            ["DIRECT", "DUAL", "BUF"]
        );
        assert_eq!(gates[0].pins["O"], BitId(4));
        assert_eq!(gates[1].pins["O"], BitId(7));
        assert_eq!(gates[2].pins["A"], BitId(4));
        assert_eq!(gates[2].pins["Y"], BitId(8));
        assert_eq!(net.module.bits.len(), 7);
    }

    #[test]
    fn rejects_expensive_slow_unmatched_and_observable_phase_changes() {
        for (area, delay, buffer, tap, trials) in [
            (1.4, 0.1, true, false, 0), // 2*1.4 + 0.75 exceeds 3.5
            (1., 0.3, true, false, 1),  // individual gates fit, combined path fails
            (1., 0.1, false, false, 0),
            (1., 0.1, true, true, 0),
        ] {
            let mut net = fixture();
            if tap {
                net.module.ports[2].bits.push(BitId(4));
            }
            let old = net.clone();
            let stats = rewrite(&mut net, area, delay, buffer);
            assert_eq!((stats.phase_trials, stats.phase_changes), (trials, 0));
            assert_eq!(net, old);
        }
    }
}
