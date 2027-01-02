//! Induction over bit cells. Prove each new wire as a function of its
//! already matched pins, using the actual pre-compaction AND definitions.
use super::lift::Trace;
use crate::equiv::{remap, Miter, Partitions};
use ir::{
    Aig, AigError, BitBuilder,
    BitCellKind::{self, *},
    BitId, BitNetlist,
    Direction::Input,
    Literal, NodeId,
};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::hash::{Hash, Hasher};

pub(super) const THRESHOLD: usize = 65_536;

impl Trace {
    pub(super) fn project(&self, l: Literal) -> Option<Literal> {
        Some(Literal {
            node: (*self.mapping.get(l.node.0 as usize)?)?,
            neg: l.neg,
        })
    }

    // Every retained definition must agree with the supplied graph,
    // including fanin polarity. Even discarded definitions must be acyclic.
    fn projects_to(&self, g: &Aig) -> bool {
        let first = g.inputs.len() + 1;
        if self.mapping.len() != first + self.nodes.len()
            || self.mapping[..first]
                .iter()
                .enumerate()
                .any(|(i, &n)| n != Some(NodeId(i as u32)))
            || self
                .wires
                .values()
                .any(|l| l.node.0 as usize >= self.mapping.len())
        {
            return false;
        }
        let mut live = g.and_nodes.iter();
        for (i, n) in self.nodes.iter().enumerate() {
            if n.id.0 as usize != first + i || n.a.node >= n.id || n.b.node >= n.id {
                return false;
            }
            if let Some(id) = self.mapping[first + i] {
                let Some(m) = live.next() else { return false };
                if id != m.id || self.project(n.a) != Some(m.a) || self.project(n.b) != Some(m.b) {
                    return false;
                }
            }
        }
        live.next().is_none()
    }

    fn recipe(&self, gate: BitCellKind, first: usize) -> Option<Recipe> {
        let out = *self.wires.get(&gate.output())?;
        let mut args = [Literal::ZERO; 3];
        let mut pins = BTreeSet::new();
        let mut rename = BTreeMap::new();
        for (i, id) in gate.inputs().enumerate() {
            let lit = *self.wires.get(&id)?;
            args[i] = lit;
            pins.insert(lit.node);
            rename.entry(id).or_insert(BitId(i as u32));
        }
        // XOR and mux use at most two AND levels. If the entire result
        // folds to an operand, compare directly against that literal.
        let definition = |id: NodeId| (id.0 as usize).checked_sub(first).map(|i| &self.nodes[i]);
        let mut expand = BTreeSet::new();
        if let Some(n) = definition(out.node).filter(|_| !pins.contains(&out.node)) {
            expand.insert(n.id);
            for l in [n.a, n.b] {
                if let Some(child) = definition(l.node) {
                    // Hashing can reuse a mux data pin as the product
                    // of its selector and other arm. Keep that definition
                    // when both fanins already belong to this cut.
                    if !pins.contains(&l.node)
                        || (pins.contains(&child.a.node) && pins.contains(&child.b.node))
                    {
                        expand.insert(l.node);
                    }
                }
            }
        }
        // A normalized miter can absorb an AND or two-level XOR on either pin.
        if self.reduced && matches!(gate, And2 { .. }) {
            for &id in &pins {
                if let Some(n) = definition(id) {
                    expand.insert(id);
                    for l in [n.a, n.b] {
                        if definition(l.node).is_some() {
                            expand.insert(l.node);
                        }
                    }
                }
            }
        }
        let mut ids = pins;
        ids.insert(out.node);
        for &id in &expand {
            let n = definition(id).unwrap();
            ids.extend([n.a.node, n.b.node]);
        }
        // Preserve the old ascending allocation order, including which
        // input pins alias. Polarity and constant zero are part of the key.
        let ids: Vec<_> = ids.into_iter().collect();
        let local = |l: Literal| Literal {
            node: NodeId(ids.binary_search(&l.node).unwrap() as u32),
            neg: l.neg,
        };
        let nodes = ids
            .iter()
            .map(|&id| {
                if id.0 == 0 {
                    Definition::Zero
                } else if expand.contains(&id) {
                    let n = definition(id).unwrap();
                    Definition::And(local(n.a), local(n.b))
                } else {
                    Definition::Input
                }
            })
            .collect();
        for arg in args.iter_mut().take(gate.inputs().count()) {
            *arg = local(*arg);
        }
        Some(Recipe {
            nodes,
            gate: remap(gate, BitId(0), &rename),
            args,
            out: local(out),
        })
    }
}

#[derive(PartialEq, Eq, Hash)]
enum Definition {
    Zero,
    Input,
    And(Literal, Literal),
}

/// Complete input to the deterministic miter builder. Equality (not just
/// the hash) implies identical allocation, clauses and asserted mismatch.
#[derive(PartialEq, Eq)]
struct Recipe {
    nodes: Vec<Definition>,
    gate: BitCellKind,
    args: [Literal; 3],
    out: Literal,
}

impl Hash for Recipe {
    fn hash<H: Hasher>(&self, h: &mut H) {
        std::mem::discriminant(&self.gate).hash(h);
        for pin in self.gate.inputs() {
            pin.hash(h);
        }
        self.nodes.hash(h);
        self.args.hash(h);
        self.out.hash(h);
    }
}

impl Recipe {
    fn query(&self) -> Result<Miter, AigError> {
        let mut b = BitBuilder::new("lift");
        let mut wires = Vec::with_capacity(self.nodes.len());
        let mut inputs = Vec::new();
        let wire = |b: &mut BitBuilder, w: &[BitId], l: Literal| -> Result<BitId, AigError> {
            let a = w[l.node.0 as usize];
            if !l.neg {
                return Ok(a);
            }
            let y = b.add_bit("not", None)?;
            b.add_cell(Not { a, y }, None)?;
            Ok(y)
        };
        for n in &self.nodes {
            let y = b.add_bit("node", None)?;
            match *n {
                Definition::Zero => {
                    b.add_cell(Const0 { y }, None)?;
                }
                Definition::And(left, right) => {
                    let a = wire(&mut b, &wires, left)?;
                    let r = wire(&mut b, &wires, right)?;
                    b.add_cell(And2 { a, b: r, y }, None)?;
                }
                Definition::Input => inputs.push(y),
            }
            wires.push(y);
        }
        if !inputs.is_empty() {
            b.add_port("cut", Input, inputs);
        }
        let actual = wire(&mut b, &wires, self.out)?;
        let mut args = BTreeMap::new();
        for (pin, lit) in self.gate.inputs().zip(self.args) {
            args.insert(pin, wire(&mut b, &wires, lit)?);
        }
        let y = b.add_bit("expected", None)?;
        b.add_cell(remap(self.gate, y, &args), None)?;
        Miter::compare(b, std::iter::once((y, actual)))
    }
}

const CHUNK: usize = 8192;
const WORKER_MIB: usize = 16;
const CACHE_LIMIT: usize = 16384;

pub(super) fn check(
    net: &BitNetlist,
    g: &Aig,
    trace: &Trace,
    queries: &mut Partitions,
) -> Result<bool, AigError> {
    if !trace.projects_to(g) {
        return Ok(false);
    }
    let first = g.inputs.len() + 1;
    let cells = &net.module.cells;
    let mut known = HashSet::new();
    let mut hits = 0;
    let prepare = |c: &ir::BitCell| {
        if matches!(c.kind, Dff { .. }) {
            return None;
        }
        Some((c.id, trace.recipe(c.kind, first)))
    };
    let mut verify = |(id, recipe): (ir::CellId, Option<Recipe>)| -> Result<bool, AigError> {
        let Some(recipe) = recipe else {
            return Ok(false);
        };
        if known.contains(&recipe) {
            queries.reuse();
            hits += 1;
            return Ok(true);
        }
        let (proved, retained) = queries.check_retained(recipe.query()?).map_err(|mut e| {
            e.message = format!("aig partition for cell {}: {}", id.0, e.message);
            e
        })?;
        if retained && known.len() < CACHE_LIMIT {
            known.insert(recipe);
        }
        Ok(proved)
    };
    let budget = if cells.len() >= THRESHOLD {
        crate::budget::proof_budget(WORKER_MIB)
    } else {
        None
    };
    if let Some(mut budget) = budget {
        // Only pure cut extraction leaves this thread. The ordered consumer
        // owns both caches and the single cumulative SAT budget.
        let chunks: Vec<_> = cells.chunks(CHUNK).collect();
        let mut stopped = None;
        let result = budget.ordered(
            &chunks,
            WORKER_MIB,
            |chunk, _| Ok(chunk.iter().filter_map(prepare).collect::<Vec<_>>()),
            |_, batch| {
                for item in batch {
                    match verify(item) {
                        Ok(true) => (),
                        other => {
                            stopped = Some(other);
                            return Err("stop".into());
                        }
                    }
                }
                Ok(())
            },
        );
        if let Some(outcome) = stopped {
            return outcome;
        }
        if let Err(message) = result {
            return Err(ir::IrError {
                layer: "aig",
                code: "E_LIMIT",
                message,
                span: None,
                notes: vec![],
            });
        }
    } else {
        for item in cells.iter().filter_map(prepare) {
            if !verify(item)? {
                return Ok(false);
            }
        }
    }
    drop(ir::trace::enter("lift.recipe_hits", hits));
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        aig::{lift, verify::check_lift},
        equiv::sat::Limits,
    };
    use ir::{BitReset, Direction::Output, Edge, Polarity, ResetKind};

    fn fixture() -> (BitNetlist, Aig, Trace) {
        let mut net = BitBuilder::new("proof");
        let [clk, a, b, q, dead, d, en, rst, m, copy, zero, one, fold, inv, same, or, buf, and] = [
            "clk", "a", "b", "q", "dead", "d", "en", "rst", "mux", "copy", "zero", "one", "fold",
            "inv", "same", "or", "buf", "and",
        ]
        .map(|n| net.add_bit(n, None).unwrap());
        net.add_port("i", Input, vec![clk, a, b]);
        net.add_port("o", Output, vec![m, copy, q, fold, same, or, buf, and]);
        for gate in [
            And2 { a: q, b, y: dead },
            Xor2 { a, b: q, y: d },
            Nand2 { a, b, y: en },
            Nor2 { a, b, y: rst },
            Mux2 {
                sel: a,
                t: b,
                f: q,
                y: m,
            },
            Mux2 {
                sel: a,
                t: b,
                f: q,
                y: copy,
            },
            Const0 { y: zero },
            Const1 { y: one },
            And2 {
                a: m,
                b: zero,
                y: fold,
            },
            Not { a: m, y: inv },
            Xnor2 {
                a: m,
                b: inv,
                y: same,
            },
            Or2 { a: one, b, y: or },
            Buf { a: inv, y: buf },
            And2 { a, b, y: and },
            Dff {
                clk,
                clk_edge: Edge::Posedge,
                q,
                d,
                en: Some(en),
                reset: Some(BitReset {
                    rst,
                    kind: ResetKind::Sync,
                    active: Polarity::Low,
                    value: true,
                }),
            },
        ] {
            net.add_cell(gate, None).unwrap();
        }
        let net = net.finish().unwrap();
        let (g, t) = lift::build(&net, true).unwrap();
        (net, g, t.unwrap())
    }

    #[test]
    fn mux_product_shared_with_an_input_stays_local() {
        let mut b = BitBuilder::new("shared_mux");
        let [sel, t, f, y] = ["sel", "t", "f", "y"].map(|name| b.add_bit(name, None).unwrap());
        b.add_port("i", Input, vec![sel, t]);
        b.add_port("o", Output, vec![y]);
        b.add_cell(And2 { a: sel, b: t, y: f }, None).unwrap();
        let mux = Mux2 { sel, t, f, y };
        b.add_cell(mux, None).unwrap();
        let net = b.finish().unwrap();
        let (g, trace) = lift::build(&net, true).unwrap();
        let trace = trace.unwrap();
        // Check the partition directly so a full proof cannot hide a bad cut.
        let mut queries = Partitions::new(2, 1, Limits::default());
        assert!(check(&net, &g, &trace, &mut queries).unwrap());
        assert_eq!(queries.stats.partitions, 2);
        let swapped = Mux2 { sel, t: f, f: t, y };
        assert!(!queries
            .check(
                trace
                    .recipe(swapped, g.inputs.len() + 1)
                    .unwrap()
                    .query()
                    .unwrap()
            )
            .unwrap());
    }

    #[test]
    fn folds_sharing_compaction_and_shared_budget() {
        let (net, g, t) = fixture();
        assert!(t.mapping.contains(&None));
        let stats = check_lift(&net, &g, Some(&t), Limits::default()).unwrap();
        let full = check_lift(&net, &g, None, Limits::default()).unwrap();
        assert_eq!(
            (stats.sources, stats.observables),
            (full.sources, full.observables)
        );
        assert_eq!(stats.partitions, net.module.cells.len() - 1);
        assert!(stats.reused > 0);
        let limits = Limits {
            max_decisions: stats.search.decisions - 1,
            ..Default::default()
        };
        let err = check_lift(&net, &g, Some(&t), limits).unwrap_err();
        assert_eq!(err.code, "E_LIMIT");
        assert!(err.message.contains("aig partition"));
    }

    #[test]
    fn replay_faults_in_live_graph_and_register_pins() {
        let (net, g, t) = fixture();
        let reject = |mutate: fn(&mut Aig)| {
            let mut bad = g.clone();
            mutate(&mut bad);
            bad.validate().unwrap();
            let err = check_lift(&net, &bad, Some(&t), Limits::default()).unwrap_err();
            assert_eq!(err.code, "E_EQUIV");
            assert!(err.message.contains("SAT counterexample"));
        };
        reject(|g| g.and_nodes[0].a.neg ^= true);
        reject(|g| g.outputs[0].literal.neg ^= true);
        reject(|g| g.dffs[0].d.neg ^= true);
        reject(|g| g.dffs[0].en.as_mut().unwrap().neg ^= true);
        reject(|g| g.dffs[0].reset.as_mut().unwrap().rst.neg ^= true);
    }

    #[test]
    fn a_consistent_trace_cannot_hide_incorrect_lowering() {
        let (net, mut g, mut t) = fixture();
        // Simulate a builder bug before compaction. The live definition
        // and its construction record agree, but the XOR is wrong.
        let node = &mut g.and_nodes[0];
        let raw = t
            .mapping
            .iter()
            .position(|&id| id == Some(node.id))
            .unwrap();
        t.nodes[raw - g.inputs.len() - 1].a.neg ^= true;
        node.a.neg ^= true;
        g.validate().unwrap();
        assert!(t.projects_to(&g));
        let err = check_lift(&net, &g, Some(&t), Limits::default()).unwrap_err();
        assert_eq!(err.code, "E_EQUIV");
        assert!(err.message.contains("SAT counterexample"));
    }

    #[test]
    fn local_sat_requires_full_replay() {
        let (net, g, mut t) = fixture();
        // A corrupt internal correspondence cannot establish a real difference.
        let dead = net.module.cells[0].kind.output();
        t.wires.get_mut(&dead).unwrap().neg ^= true;
        let stats = check_lift(&net, &g, Some(&t), Limits::default()).unwrap();
        assert_eq!(stats.partitions, 1);
        assert!(
            stats.variables
                > check_lift(&net, &g, None, Limits::default())
                    .unwrap()
                    .variables
        );
    }

    #[test]
    fn parallel_waves_share_cache_and_first_exhaustion() {
        use crate::{budget::with_proof_jobs, equiv::sat::profile};
        let mut builder = BitBuilder::new("waves");
        let a = builder.add_bit("a", None).unwrap();
        let b = builder.add_bit("b", None).unwrap();
        builder.add_port("ab", Input, vec![a, b]);
        let mut last = a;
        for i in 0..THRESHOLD {
            let y = builder.add_bit("y", None).unwrap();
            let gate = if i + 1 == THRESHOLD {
                Xor2 { a, b, y }
            } else {
                And2 { a, b, y }
            };
            builder.add_cell(gate, None).unwrap();
            last = y;
        }
        builder.add_port("y", Output, vec![last]);
        let net = builder.finish().unwrap();
        let (g, trace) = lift::build(&net, true).unwrap();
        let mut trace = trace.unwrap();
        let run = |t: &Trace, jobs, memory, limits| {
            let (result, profile) = profile::collect(|| {
                with_proof_jobs(jobs, Some(memory), || check_lift(&net, &g, Some(t), limits))
            });
            (
                result,
                profile
                    .queries
                    .into_iter()
                    .map(|q| (q.variables, q.clauses, q.limits, q.stats, q.outcome))
                    .collect::<Vec<_>>(),
            )
        };
        let serial = run(&trace, 1, 64, Limits::default());
        let stats = serial.0.as_ref().unwrap();
        assert_eq!(stats.reused, THRESHOLD - 2);
        assert_eq!(serial.1.len(), 2);
        for (jobs, memory) in [(4, 64), (4, 1), (2, 32)] {
            assert_eq!(serial, run(&trace, jobs, memory, Limits::default()));
        }
        let limits = Limits {
            max_decisions: stats.search.decisions - 1,
            ..Default::default()
        };
        let exhausted = run(&trace, 1, 64, limits);
        let error = exhausted.0.as_ref().unwrap_err();
        assert_eq!(error.code, "E_LIMIT");
        assert!(error.message.contains("SAT unknown"));
        assert!(error.message.contains(&format!("cell {}:", THRESHOLD - 1)));
        assert_eq!(run(&trace, 4, 64, limits), exhausted);
        // A wrong correspondence following thousands of hits must miss the
        // shortcut. Replay against the actual graph still proves equivalence.
        let broken = net.module.cells[CHUNK + 1].kind.output();
        trace.wires.get_mut(&broken).unwrap().neg ^= true;
        let replay = run(&trace, 1, 64, Limits::default());
        assert_eq!(replay.0.as_ref().unwrap().partitions, CHUNK + 2);
        assert!(replay.1.iter().any(|q| q.4 == "SAT"));
        assert_eq!(run(&trace, 4, 64, Limits::default()), replay);
    }

    #[test]
    fn aliasing_and_pin_order_are_part_of_the_recipe() {
        let (_, g, mut trace) = fixture();
        let first = g.inputs.len() + 1;
        let [a, b, y] = [BitId(1), BitId(2), BitId(4)];
        let lit = !trace.wires[&a];
        trace.wires.insert(a, lit);
        trace.wires.insert(b, lit);
        let tied = trace.recipe(And2 { a, b: a, y }, first).unwrap();
        let distinct = trace.recipe(And2 { a, b, y }, first).unwrap();
        assert!(tied != distinct);
        assert_ne!(tied.query().unwrap(), distinct.query().unwrap());
        trace.wires.insert(b, !lit);
        assert!(
            trace.recipe(And2 { a, b, y }, first) != trace.recipe(And2 { a: b, b: a, y }, first)
        );
    }
}
