//! Share repeated products at output banks using active-low predecodes.
use super::*;
use ir::{Bit, InstanceId};
use techlib::CellModel;

struct Term {
    index: usize,
    row: Vec<BitId>,
    column: BitId,
    invert_column: bool,
}

fn gate(cell: &CellModel, inputs: &[BitId], output: BitId, id: InstanceId) -> Instance {
    let mut pins: BTreeMap<_, _> = cell
        .input_pins
        .iter()
        .cloned()
        .zip(inputs.iter().copied())
        .collect();
    pins.insert(cell.output_pins[0].name.clone(), output);
    Instance {
        id,
        cell: cell.name.clone(),
        pins,
        span: None,
        origin: None,
    }
}

impl Search<'_> {
    // Collect AND(a,b,...,c) and NOR(!a,!b,...,!c) by the wires that
    // already exist in both phases. The remaining pin selects a column.
    fn banks(&self, net: &MappedNetlist, report: &TimingReport) -> BTreeMap<Vec<BitId>, Vec<Term>> {
        let mut opposite = BTreeMap::new();
        let mut inverted = BTreeMap::new();
        for inst in &net.module.instances {
            if let Some((a, b)) = self.inverter(inst) {
                inverted.insert(a, b);
                opposite.insert(a, b);
                opposite.insert(b, a);
            }
        }
        let mut banks = BTreeMap::<_, Vec<Term>>::new();
        for (index, inst) in net.module.instances.iter().enumerate() {
            let cell = self.lib.cell(&inst.cell).unwrap();
            let n = cell.input_pins.len();
            if !(3..=self.k).contains(&n) || cell.ff.is_some() || cell.output_pins.len() != 1 {
                continue;
            }
            let pin = &cell.output_pins[0];
            let node = &report.graph.nodes[&inst.pins[&pin.name]];
            if node.outputs.is_empty() || !node.sinks.is_empty() {
                continue;
            }
            let table = pin.function.as_ref().unwrap().as_bytes();
            let and = table.last() == Some(&b'1');
            if (!and && table[0] != b'1') || table.iter().filter(|&&x| x == b'1').count() != 1 {
                continue;
            }
            let inputs: Vec<_> = cell.input_pins.iter().map(|p| inst.pins[p]).collect();
            for &column in &inputs {
                let mut key = vec![];
                let mut row = vec![];
                for &x in &inputs {
                    if x == column {
                        continue;
                    }
                    if let Some(&y) = opposite.get(&x) {
                        key.push(x.min(y));
                        row.push(if and { x } else { y });
                    }
                }
                key.sort();
                key.dedup();
                if key.len() == n - 1 {
                    row.sort();
                    banks.entry(key).or_default().push(Term {
                        index,
                        row,
                        column: if and {
                            inverted.get(&column).copied().unwrap_or(column)
                        } else {
                            column
                        },
                        invert_column: and && !inverted.contains_key(&column),
                    });
                }
            }
        }
        banks
    }

    pub(super) fn predecode(
        &self,
        net: &mut MappedNetlist,
        report: &mut TimingReport,
        stats: &mut TimingSearch,
    ) -> Result<(), IrError> {
        // Bound this pass to one full timing trial. Break ties by the
        // ordered support key so repeated mappings are deterministic.
        let banks = self.banks(net, report);
        let Some((key, terms)) = banks.iter().max_by_key(|(_, terms)| terms.len()) else {
            return Ok(());
        };
        let rows: BTreeSet<_> = terms.iter().map(|t| &t.row).collect();
        if rows.len() >= terms.len() {
            return Ok(());
        }
        let cheapest = |truth: &str| {
            self.lib
                .cells
                .iter()
                .filter(|c| {
                    c.ff.is_none()
                        && c.timing.is_some()
                        && c.output_pins.len() == 1
                        && c.output_pins[0].function.as_deref() == Some(truth)
                })
                .min_by(|a, b| a.area.total_cmp(&b.area))
        };
        // R = NAND(row literals), C = !column, Y = NOR(R,C).
        // Liberty tables enumerate assignments from all zero to all one.
        let nand = "1".repeat((1 << key.len()) - 1) + "0";
        let (Some(row_gate), Some(join)) = (cheapest(&nand), cheapest("1000")) else {
            return Ok(());
        };

        let mut trial = net.clone();
        let m = &mut trial.module;
        let indices: BTreeMap<_, _> = m
            .instances
            .iter()
            .enumerate()
            .map(|(i, g)| (g.id, i))
            .collect();
        let mut changed = BTreeMap::<BitId, BTreeSet<InstanceId>>::new();
        for t in terms.iter().filter(|t| t.invert_column) {
            changed
                .entry(t.column)
                .or_default()
                .insert(m.instances[t.index].id);
        }
        // Invert only private column producers. Every consumer must be
        // one of the AND outputs being replaced, with no other observers.
        for (&bit, users) in &changed {
            let node = &report.graph.nodes[&bit];
            let Driver::Logic { instance, .. } = node.driver else {
                return Ok(());
            };
            if !node.outputs.is_empty()
                || !node.checks.is_empty()
                || node.sinks.len() != users.len()
                || !node.sinks.iter().all(|s| users.contains(&s.instance))
                || rows.iter().any(|r| r.contains(&bit))
            {
                return Ok(());
            }
            let producer = &mut m.instances[indices[&instance]];
            let Some(next) = self.rematch(producer, &BTreeMap::new(), Some(bit))? else {
                return Ok(());
            };
            *producer = next;
        }
        let mut bit = m.bits.iter().map(|b| b.id.0).max().unwrap();
        let InstanceId(mut id) = *indices.keys().next_back().unwrap();
        let mut shared = BTreeMap::new();
        for row in rows {
            let (Some(b), Some(i)) = (bit.checked_add(1), id.checked_add(1)) else {
                return Ok(());
            };
            bit = b;
            id = i;
            let wire = BitId(bit);
            m.bits.push(Bit {
                id: wire,
                name: format!("n{bit}"),
                span: None,
                origin: None,
            });
            m.instances.push(gate(row_gate, row, wire, InstanceId(id)));
            shared.insert(row, wire);
        }
        // Append terminal gates after their new drivers for cover replay.
        let mut remove = BTreeSet::new();
        let mut outputs = vec![];
        for t in terms {
            let old = &m.instances[t.index];
            if !remove.insert(old.id) {
                return Ok(());
            }
            let pin = &self.lib.cell(&old.cell).unwrap().output_pins[0];
            let mut next = gate(
                join,
                &[shared[&t.row], t.column],
                old.pins[&pin.name],
                old.id,
            );
            next.span = old.span.clone();
            next.origin = old.origin.clone();
            outputs.push(next);
        }
        m.instances.retain(|i| !remove.contains(&i.id));
        m.instances.extend(outputs);
        stats.trials += 1;
        match analyze_timing(&trial, self.lib, self.sdc) {
            Ok(next)
                if next.unconstrained.is_empty()
                    && RecoveryLimits::new(report).improves(
                        next.graph.area,
                        &next.endpoints,
                        report,
                    )
                    && self.within_limits(&trial, &next)? =>
            {
                *net = trial;
                *report = next;
                stats.changes += 1;
            }
            Err(e) if e.code == "E_LIB" => stats.unavailable += 1,
            Err(e) => return Err(e),
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ir::{Direction::*, MappedPort};

    fn library() -> TechLibrary {
        let text = include_str!("../../../../../examples/techlib/timed.lib");
        let gates = &text[text.find("cell (NAND2)").unwrap()..text.find("cell (DFF)").unwrap()];
        let duals = gates
            .replace("NAND2", "JOIN")
            .replace("!(A & B)", "!(A | B)")
            .replace("AND3", "NEG")
            .replace("A & B & C", "!(A | B | C)");
        techlib::parse_liberty(
            "bank.lib",
            &text.replace("cell (DFF)", &format!("{duals}cell (DFF)")),
        )
        .unwrap()
    }

    // Four products share a row. Two use its opposite input phases.
    fn bank(lib: &TechLibrary) -> MappedNetlist {
        let mut net = MappedNetlist {
            library: lib.name.clone(),
            ..Default::default()
        };
        let m = &mut net.module;
        m.name = "bank".into();
        m.bits = (0..=14)
            .map(|i| Bit {
                id: BitId(i),
                name: format!("w{i}"),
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
            port("data", Input, 1..=6),
            port("out", Output, 11..=14),
        ];
        let mut add = |cell: &str, inputs: &[u32], y| {
            m.instances.push(gate(
                lib.cell(cell).unwrap(),
                &inputs.iter().copied().map(BitId).collect::<Vec<_>>(),
                BitId(y),
                InstanceId(y),
            ))
        };
        add("INV", &[1], 7);
        add("INV", &[2], 8);
        add("BUF", &[3], 9);
        add("BUF", &[4], 10);
        add("AND3", &[1, 9, 2], 11);
        add("AND3", &[10, 2, 1], 12);
        add("NEG", &[7, 5, 8], 13);
        add("NEG", &[6, 8, 7], 14);
        net
    }

    fn run(net: &mut MappedNetlist, lib: &TechLibrary, goal: TimingGoal) -> TimingSearch {
        let sdc = techlib::parse_sdc(
            "bank.sdc",
            "create_clock -name v -period 0.5 clk
             set_input_delay -clock v 0 data
             set_output_delay -clock v 0 out",
            net,
        )
        .unwrap();
        let mut report = analyze_timing(net, lib, &sdc).unwrap();
        let search = Search {
            lib,
            sdc: &sdc,
            k: 3,
            goal,
            matcher: CutMatcher::new(lib).unwrap(),
        };
        let mut stats = TimingSearch::default();
        search.predecode(net, &mut report, &mut stats).unwrap();
        assert_eq!(report, analyze_timing(net, lib, &sdc).unwrap());
        stats
    }

    #[test]
    fn shares_mixed_phase_products_and_preserves_every_input_pattern() {
        let lib = library();
        let mut net = bank(&lib);
        let stats = run(&mut net, &lib, TimingGoal::default());
        assert_eq!((stats.trials, stats.changes), (1, 1));
        assert_eq!(
            net.module
                .instances
                .iter()
                .filter(|g| g.cell == "NAND2")
                .count(),
            1
        );
        for pattern in 0..64 {
            let mut values: BTreeMap<_, usize> = (1..=6)
                .map(|i| (BitId(i), (pattern >> (i - 1)) & 1))
                .collect();
            for inst in &net.module.instances {
                let cell = lib.cell(&inst.cell).unwrap();
                let row: usize = cell
                    .input_pins
                    .iter()
                    .enumerate()
                    .map(|(i, p)| values[&inst.pins[p]] << i)
                    .sum();
                let out = &cell.output_pins[0];
                let v = out.function.as_ref().unwrap().as_bytes()[row] - b'0';
                values.insert(inst.pins[&out.name], v as usize);
            }
            for i in 0..4 {
                let active = pattern & 3 == 3 && ((pattern >> (i + 2)) & 1 == 1) == (i < 2);
                assert_eq!(values[&BitId(i + 11)], usize::from(active));
            }
        }
    }

    #[test]
    fn skips_unsafe_or_unprofitable_banks() {
        for case in [
            "visible", "fanout", "missing", "cost", "timing", "depth", "area",
        ] {
            let mut lib = library();
            let mut net = bank(&lib);
            let mut goal = TimingGoal::default();
            match case {
                "visible" => net.module.ports[2].bits.push(BitId(9)),
                "fanout" => {
                    net.module
                        .instances
                        .last_mut()
                        .unwrap()
                        .pins
                        .insert("A".into(), BitId(9));
                }
                "missing" => lib.cells.retain(|c| c.name != "JOIN"),
                "cost" => {
                    lib.cells
                        .iter_mut()
                        .find(|c| c.name == "JOIN")
                        .unwrap()
                        .area = 4.
                }
                "timing" => {
                    for arc in &mut lib
                        .cells
                        .iter_mut()
                        .find(|c| c.name == "JOIN")
                        .unwrap()
                        .timing
                        .as_mut()
                        .unwrap()
                        .arcs
                    {
                        arc.rise = techlib::Delay::Scalar(1.);
                        arc.fall = techlib::Delay::Scalar(1.);
                    }
                }
                "depth" => goal.max_depth = Some(1),
                "area" => goal.max_area = Some(1.),
                _ => unreachable!(),
            }
            let old = net.clone();
            let stats = run(&mut net, &lib, goal);
            assert_eq!(stats.changes, 0, "{case}");
            assert_eq!(net, old, "{case}");
        }
    }
}
