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
use std::collections::{BTreeMap, BTreeSet};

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

    fn query(&self, gate: BitCellKind, first: usize) -> Result<Miter, AigError> {
        let out = self.wires[&gate.output()];
        let pins: BTreeSet<_> = gate.inputs().map(|id| self.wires[&id].node).collect();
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
        let mut b = BitBuilder::new("lift");
        let mut wires = BTreeMap::new();
        let mut inputs = Vec::new();
        let wire = |b: &mut BitBuilder,
                    w: &BTreeMap<NodeId, BitId>,
                    l: Literal|
         -> Result<BitId, AigError> {
            let a = w[&l.node];
            if !l.neg {
                return Ok(a);
            }
            let y = b.add_bit("not", None)?;
            b.add_cell(Not { a, y }, None)?;
            Ok(y)
        };
        for id in ids {
            let y = b.add_bit("node", None)?;
            if id.0 == 0 {
                b.add_cell(Const0 { y }, None)?;
            } else if expand.contains(&id) {
                let n = definition(id).unwrap();
                let a = wire(&mut b, &wires, n.a)?;
                let r = wire(&mut b, &wires, n.b)?;
                b.add_cell(And2 { a, b: r, y }, None)?;
            } else {
                inputs.push(y);
            }
            wires.insert(id, y);
        }
        if !inputs.is_empty() {
            b.add_port("cut", Input, inputs);
        }
        let actual = wire(&mut b, &wires, out)?;
        let mut args = BTreeMap::new();
        for pin in gate.inputs() {
            args.insert(pin, wire(&mut b, &wires, self.wires[&pin])?);
        }
        let y = b.add_bit("expected", None)?;
        b.add_cell(remap(gate, y, &args), None)?;
        Miter::compare(b, std::iter::once((y, actual)))
    }
}

pub(super) fn check(
    net: &BitNetlist,
    g: &Aig,
    trace: &Trace,
    queries: &mut Partitions,
) -> Result<bool, AigError> {
    if !trace.projects_to(g) {
        return Ok(false);
    }
    for c in &net.module.cells {
        if matches!(c.kind, Dff { .. }) {
            continue;
        }
        if !c
            .kind
            .inputs()
            .chain([c.kind.output()])
            .all(|id| trace.wires.contains_key(&id))
        {
            return Ok(false);
        }
        let miter = trace.query(c.kind, g.inputs.len() + 1)?;
        if !queries.check(miter).map_err(|mut e| {
            e.message = format!("aig partition for cell {}: {}", c.id.0, e.message);
            e
        })? {
            return Ok(false);
        }
    }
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
            .check(trace.query(swapped, g.inputs.len() + 1).unwrap())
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
}
