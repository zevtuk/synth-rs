//! Circuit-guided branching. Local gate signatures only suggest decisions.
//! No equivalence is assumed and the original CNF is never rewritten.
use super::{sat::Probe, Encoding, Lit, Miter};
use ir::{BitCellKind::*, BitId};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
enum Input {
    Wire(BitId, bool),
    Constant(u64),
}

impl Miter {
    pub(super) fn probes<'a>(
        &'a self,
        encoding: &'a Encoding,
        match_complements: bool,
    ) -> impl Iterator<Item = Probe> + 'a {
        let net = self.netlist();
        let lit = move |id| encoding.variable(id).unwrap().positive();
        let mut aliases = BTreeMap::new();
        let mut first = BTreeMap::new();
        let mut drivers: BTreeMap<Lit, ir::BitCellKind> = BTreeMap::new();
        net.module.cells.iter().flat_map(move |c| {
            let id = c.kind.output();
            let y = lit(id);
            let source = |i| aliases.get(&i).copied().unwrap_or(Input::Wire(i, false));
            let mut args: Vec<_> = c
                .kind
                .inputs()
                .filter_map(|i| match source(i) {
                    Input::Wire(x, _) => Some(x),
                    Input::Constant(_) => None,
                })
                .collect();
            args.sort_unstable();
            args.dedup();
            // Columns of the truth table for up to three distinct pins.
            // Unused dimensions repeat rows. Key by both pin IDs and table.
            let patterns = [
                0xaaaa_aaaa_aaaa_aaaa_u64,
                0xcccc_cccc_cccc_cccc,
                0xf0f0_f0f0_f0f0_f0f0,
            ];
            let v = |i| match source(i) {
                Input::Wire(x, inverted) => {
                    let value = patterns[args.binary_search(&x).unwrap()];
                    if inverted {
                        !value
                    } else {
                        value
                    }
                }
                Input::Constant(value) => value,
            };
            let table = evaluate(c.kind, v);
            let mut plans = vec![];
            if table == 0 || table == u64::MAX {
                aliases.insert(id, Input::Constant(table));
                plans.push(Probe::all(vec![if table == 0 { y } else { !y }]));
            } else {
                // An inverted representative lets a De Morgan dual match
                // its counterpart at the next gate. These aliases are only
                // for planning decisions, never substitutions in the CNF.
                let projection = patterns[..args.len()]
                    .iter()
                    .position(|&p| p == table || (match_complements && p == !table));
                let (other, inverted) = if let Some(i) = projection {
                    (args[i], patterns[i] != table)
                } else {
                    let inverted = match_complements && table > !table;
                    let key = if inverted { !table } else { table };
                    let (prior, phase) = *first.entry((args, key)).or_insert((id, inverted));
                    (prior, phase != inverted)
                };
                aliases.insert(id, Input::Wire(other, inverted));
                if id != other {
                    let a = if inverted { !lit(other) } else { lit(other) };
                    plans.push(Probe::all(vec![a, !y]));
                    plans.push(Probe::all(vec![!a, y]));
                }
            }
            // Try the opposite of a constant or both directions of a
            // disagreement. Splitting on fanins can expose local conflicts.
            for probe in &mut plans {
                let plan = &mut probe.choices;
                if let Some(gate) = drivers.get(&plan[0].var.positive()) {
                    plan.extend(gate.inputs().map(|i| !lit(i)));
                }
                plan.extend(c.kind.inputs().map(|i| !lit(i)));
                // Keep the original strict branch order. The appended
                // fanins must not hide a parity disagreement pair from
                // the solver's level-one implication cache.
                probe.cache_prefix =
                    probe.required == 2 && matches!(c.kind, Xor2 { .. } | Xnor2 { .. });
                probe.required = plan.len();
            }
            drivers.insert(y, c.kind);
            plans
        })
    }
}

fn evaluate(gate: ir::BitCellKind, v: impl Fn(BitId) -> u64) -> u64 {
    match gate {
        Const0 { .. } => 0,
        Const1 { .. } => u64::MAX,
        Buf { a, .. } => v(a),
        Not { a, .. } => !v(a),
        And2 { a, b, .. } => v(a) & v(b),
        Or2 { a, b, .. } => v(a) | v(b),
        Xor2 { a, b, .. } => v(a) ^ v(b),
        Nand2 { a, b, .. } => !(v(a) & v(b)),
        Nor2 { a, b, .. } => !(v(a) | v(b)),
        Xnor2 { a, b, .. } => !(v(a) ^ v(b)),
        Mux2 { sel, t, f, .. } => (v(sel) & v(t)) | (!v(sel) & v(f)),
        Dff { .. } => unreachable!(),
    }
}

impl Miter {
    // Decomposition into ANDs can obscure local matches, especially XORs.
    // Simulate deterministic patterns in parallel, then try to separate
    // matching or opposite signatures. Collisions only cost decisions.
    pub(super) fn simulation_probes<'a>(
        &'a self,
        encoding: &'a Encoding,
    ) -> impl Iterator<Item = Probe> + 'a {
        self.simulation_under(encoding, None)
    }
    pub(super) fn simulation_under<'a>(
        &'a self,
        encoding: &'a Encoding,
        condition: Option<(usize, bool)>,
    ) -> impl Iterator<Item = Probe> + 'a {
        let net = self.netlist();
        let lit = move |id| encoding.variable(id).unwrap().positive();
        let mut values = BTreeMap::new();
        let mut first = BTreeMap::new();
        let mut drivers = BTreeMap::new();
        const WORDS: usize = 24;
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        for p in &net.module.ports {
            if p.direction == ir::Direction::Input {
                for (index, &bit) in p.bits.iter().enumerate() {
                    let signature: [u64; WORDS] = std::array::from_fn(|k| {
                        if let Some((_, v)) = condition.filter(|&(i, _)| i == index) {
                            return if v { u64::MAX } else { 0 };
                        }
                        // Supplement the random patterns with growing prefixes
                        // and their complements. Uniform random data rarely
                        // activates the highest bits of wide population counts.
                        if k >= 16 {
                            let threshold = index * 256 / p.bits.len() + 1;
                            let start = ((k - 16) % 4) * 64;
                            let prefix = u64::MAX
                                .checked_shl(threshold.saturating_sub(start) as u32)
                                .unwrap_or(0);
                            return if k < 20 { prefix } else { !prefix };
                        }
                        seed ^= seed << 13;
                        seed ^= seed >> 7;
                        seed ^= seed << 17;
                        seed
                    });
                    values.insert(bit, signature);
                    first.insert(signature, (lit(bit), Vec::new()));
                }
            }
        }
        net.module.cells.iter().flat_map(move |c| {
            let id = c.kind.output();
            let table = std::array::from_fn(|k| evaluate(c.kind, |i| values[&i][k]));
            values.insert(id, table);
            let y = lit(id);
            // Nearby gate inputs are optional split variables. Keep probing
            // when propagation forces one of them to the opposite phase.
            drivers.insert(id, c.kind);
            let mut nearby: Vec<_> = c.kind.inputs().collect();
            let mut cursor = 0;
            while cursor < nearby.len() && nearby.len() < 12 {
                if let Some(gate) = drivers.get(&nearby[cursor]) {
                    for bit in gate.inputs() {
                        if !nearby.contains(&bit) {
                            nearby.push(bit);
                        }
                    }
                }
                cursor += 1;
            }
            let pins: Vec<_> = nearby.into_iter().map(|i| !lit(i)).collect();
            if table == [0; WORDS] || table == [u64::MAX; WORDS] {
                let mut plan = vec![if table == [0; WORDS] { y } else { !y }];
                plan.extend(pins);
                return vec![Probe {
                    required: 1,
                    cache_prefix: false,
                    choices: plan,
                }];
            }
            let other = first
                .get(&table)
                .map(|(a, p)| (*a, p))
                .or_else(|| first.get(&table.map(|x| !x)).map(|(a, p)| (!*a, p)));
            if let Some((a, prior)) = other {
                let mut plans = vec![vec![a, !y], vec![!a, y]];
                for plan in &mut plans {
                    plan.extend(prior);
                    plan.extend(&pins);
                }
                plans
                    .into_iter()
                    .map(|choices| Probe {
                        required: 2,
                        cache_prefix: false,
                        choices,
                    })
                    .collect()
            } else {
                first.insert(table, (y, pins));
                vec![]
            }
        })
    }
}
