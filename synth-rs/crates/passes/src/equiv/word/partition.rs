//! Compositional word proof. Cut only at matched sources and equalities
//! established by earlier UNSAT queries. Each cut is otherwise arbitrary.
use super::*;
use crate::equiv::{miter::remap, Miter, Partitions};
use std::collections::HashMap;

type Drivers = BTreeMap<BitId, BitCellKind>;
type Cuts = BTreeMap<BitId, BitId>;
type Roots = Vec<(BitId, BitId)>;

fn drivers(net: &BitNetlist) -> Drivers {
    net.module
        .cells
        .iter()
        .filter(|c| !matches!(c.kind, Dff { .. }))
        .map(|c| (c.kind.output(), c.kind))
        .collect()
}

struct Local<'a> {
    reference: &'a Drivers,
    builder: BitBuilder,
    // Reference bit IDs key the shared cut inputs. Slices and copies
    // may give several proven implementation bits the same reference.
    inputs: Cuts,
    shared: HashMap<(std::mem::Discriminant<BitCellKind>, Vec<BitId>), BitId>,
}

impl Local<'_> {
    // Identical Boolean terms have one Tseitin definition. Key by the
    // exact operator and ordered, already translated pins, never raw IDs.
    fn term(&mut self, gate: BitCellKind, ids: &Cuts) -> Result<BitId> {
        if let Buf { a, .. } = gate {
            return Ok(ids[&a]);
        }
        let key = (
            std::mem::discriminant(&gate),
            gate.inputs().map(|a| ids[&a]).collect(),
        );
        if let Some(&bit) = self.shared.get(&key) {
            return Ok(bit);
        }
        let y = self.builder.add_bit("gate", None)?;
        self.builder.add_cell(remap(gate, y, ids), None)?;
        self.shared.insert(key, y);
        Ok(y)
    }
    fn cone(
        &mut self,
        roots: impl Iterator<Item = BitId>,
        gates: &Drivers,
        cuts: &Cuts,
    ) -> Result<Cuts> {
        let mut ids = Cuts::new();
        let mut stack: Vec<_> = roots.map(|id| (id, false)).collect();
        while let Some((id, ready)) = stack.pop() {
            if ids.contains_key(&id) {
                continue;
            }
            if let Some(&key) = cuts.get(&id) {
                // Reference constants also seed carries and extension bits
                // inside operators. Retain their exact value on both sides.
                if let Some(gate @ (Const0 { .. } | Const1 { .. })) = self.reference.get(&key) {
                    let y = self.term(*gate, &ids)?;
                    ids.insert(id, y);
                    continue;
                }
                let wire = match self.inputs.get(&key) {
                    Some(&w) => w,
                    None => {
                        let w = self.builder.add_bit("cut", None)?;
                        self.inputs.insert(key, w);
                        w
                    }
                };
                ids.insert(id, wire);
                continue;
            }
            let gate = *gates
                .get(&id)
                .ok_or_else(|| error("unmatched partition source"))?;
            if !ready {
                stack.push((id, true));
                stack.extend(gate.inputs().map(|a| (a, false)));
            } else {
                let y = self.term(gate, &ids)?;
                ids.insert(id, y);
            }
        }
        Ok(ids)
    }
}

struct Proof {
    left: Drivers,
    right: Drivers,
    reference: Cuts,
    implementation: Cuts,
    queries: Partitions,
}

impl Proof {
    fn check(&mut self, roots: &Roots) -> Result<bool> {
        let mut local = Local {
            reference: &self.left,
            builder: BitBuilder::new("partition"),
            inputs: Cuts::new(),
            shared: HashMap::new(),
        };
        let a = local.cone(roots.iter().map(|p| p.0), &self.left, &self.reference)?;
        let b = local.cone(roots.iter().map(|p| p.1), &self.right, &self.implementation)?;
        if !local.inputs.is_empty() {
            local.builder.add_port(
                "inputs",
                Direction::Input,
                local.inputs.into_values().collect(),
            );
        }
        let miter = Miter::compare(local.builder, roots.iter().map(|(l, r)| (a[l], b[r])))?;
        self.queries.check(miter)
    }

    fn fallback(self, boundary: Boundary<'_>) -> Result<ProofStats> {
        // Independent cut values may not be jointly realizable. Only
        // report a counterexample after the original full-boundary replay.
        let full = stats::verify("bitblast", Ok(boundary), self.queries.stats.remaining())?;
        Ok(self.queries.stats.then(full))
    }
}

pub(super) fn verify(
    word: &WordNetlist,
    order: &[CellId],
    boundary: Boundary<'_>,
    limits: Limits,
) -> Result<ProofStats> {
    let mut proof = Proof {
        left: drivers(boundary.reference),
        right: drivers(boundary.implementation),
        reference: Cuts::new(),
        implementation: Cuts::new(),
        queries: Partitions::new(
            boundary.sources().len(),
            boundary.observables().len(),
            limits,
        ),
    };
    for p in boundary.sources() {
        proof.reference.insert(p.reference, p.reference);
        proof.implementation.insert(p.implementation, p.reference);
    }
    let mut buses = BTreeMap::<SignalId, Roots>::new();
    for p in boundary.observables() {
        if let Observable::Signal(id, _) = p.label {
            buses
                .entry(id)
                .or_default()
                .push((p.reference, p.implementation));
        }
    }
    let cells: BTreeMap<_, _> = word.module.cells.iter().map(|c| (c.id, c)).collect();
    for id in order {
        let cell = cells[id];
        let roots = &buses[&cell.kind.output()];
        if !proof.check(roots).map_err(|mut e| {
            e.message = format!("bitblast verification: partition {}: {}", id.0, e.message);
            e.span = cell.span.clone();
            e
        })? {
            return proof.fallback(boundary);
        }
        for &(l, r) in roots {
            proof.reference.insert(l, l);
            proof.implementation.insert(r, l);
        }
    }
    // Check every original pair, including inputs, Qs, hidden signals,
    // outputs, D, enable and reset. Metadata was checked by matched().
    for p in boundary.observables() {
        if proof.implementation.get(&p.implementation) != Some(&p.reference) {
            return proof.fallback(boundary);
        }
    }
    Ok(proof.queries.stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ir::{Direction::*, WordBuilder};

    fn check(
        word: &WordNetlist,
        candidate: &BitNetlist,
        wires: &Values,
        limits: Limits,
    ) -> Result<ProofStats> {
        let order = word.validate()?;
        let (reference, values) = evaluate(word, &order)?;
        let pair = match_signals(word, &reference, values, candidate, wires)?;
        verify(word, &order, pair, limits)
    }

    #[test]
    fn cached_proofs_cover_hidden_bits_and_every_register_pin() {
        let mut b = WordBuilder::new("state");
        let [clk, en, rst, a, q, y, dead] = ["clk", "en", "rst", "a", "q", "y", "dead"]
            .map(|s| b.add_signal(s, 1, false, None).unwrap());
        for (name, id) in [("clk", clk), ("en", en), ("rst", rst), ("a", a)] {
            b.add_port(name, Input, id, None);
        }
        b.add_port("q", Output, q, None);
        for (src, dst) in [(a, y), (q, dead)] {
            b.add_cell(
                C::Unary {
                    op: U::Not,
                    a: src,
                    y: dst,
                },
                None,
            )
            .unwrap();
        }
        b.add_cell(
            C::Dff {
                clk,
                clk_edge: ir::Edge::Posedge,
                d: y,
                q,
                en: Some(en),
                reset: Some(ir::Reset {
                    kind: ir::ResetKind::Async,
                    rst,
                    active: ir::Polarity::Low,
                    value: "1".into(),
                }),
            },
            None,
        )
        .unwrap();
        let word = b.finish().unwrap();
        let (bits, wires) = crate::BitLowerPass::default().candidate_for_test(&word);
        let stats = check(&word, &bits, &wires, Limits::default()).unwrap();
        assert_eq!((stats.partitions, stats.reused), (2, 1));
        assert_eq!((stats.sources, stats.observables), (5, 11));
        for field in ["Signal(", "Data(", "Enable(", "Reset(", "Output("] {
            let mut bad = bits.clone();
            for c in &mut bad.module.cells {
                match &mut c.kind {
                    Not { a, y } if field == "Signal(" && *y == wires[&dead][0] => {
                        c.kind = Buf { a: *a, y: *y }
                    }
                    Dff { d, en, reset, .. } => match field {
                        "Data(" => *d = wires[&q][0],
                        "Enable(" => *en = Some(wires[&a][0]),
                        "Reset(" => reset.as_mut().unwrap().rst = wires[&a][0],
                        _ => {}
                    },
                    _ => {}
                }
            }
            if field == "Output(" {
                bad.module.ports.last_mut().unwrap().bits = wires[&dead].clone();
            }
            let e = check(&word, &bad, &wires, Limits::default()).unwrap_err();
            assert_eq!(e.code, "E_EQUIV");
            assert!(
                e.message.contains("SAT counterexample") && e.message.contains(field),
                "{e}"
            );
        }
    }

    #[test]
    fn spurious_local_witness_needs_complete_recheck() {
        let mut b = WordBuilder::new("correlated");
        let [a, n, y] = ["a", "n", "y"].map(|s| b.add_signal(s, 1, false, None).unwrap());
        b.add_port("a", Input, a, None);
        b.add_port("y", Output, y, None);
        b.add_cell(
            C::Unary {
                op: U::Not,
                a,
                y: n,
            },
            None,
        )
        .unwrap();
        b.add_cell(
            C::Binary {
                op: B::Or,
                a,
                b: n,
                y,
            },
            None,
        )
        .unwrap();
        let word = b.finish().unwrap();
        let (mut bits, wires) = crate::BitLowerPass::default().candidate_for_test(&word);
        // a | !a is always true, but the two cut bits are independent.
        let out = wires[&y][0];
        bits.module.cells.last_mut().unwrap().kind = Const1 { y: out };
        let stats = check(&word, &bits, &wires, Limits::default()).unwrap();
        assert_eq!(stats.partitions, 2);
        bits.module.cells.last_mut().unwrap().kind = Const0 { y: out };
        assert_eq!(
            check(&word, &bits, &wires, Limits::default())
                .unwrap_err()
                .code,
            "E_EQUIV"
        );
    }

    #[test]
    fn partitions_share_search_limits_and_match_whole_proof() {
        let src = "module m(input [7:0] a,b,output [7:0] y);
            wire [7:0] t; assign t=a+b; assign y=t-b; endmodule";
        let word = elaborate::elaborate(&sv_frontend::parse(src).unwrap()).unwrap();
        let (bits, wires) = crate::BitLowerPass::default().candidate_for_test(&word);
        let stats = check(&word, &bits, &wires, Limits::default()).unwrap();
        let full = super::super::verify(
            &word,
            &word.validate().unwrap(),
            &bits,
            &wires,
            Limits::default(),
        )
        .unwrap();
        assert_eq!(
            (stats.sources, stats.observables),
            (full.sources, full.observables)
        );
        let limits = Limits {
            max_decisions: stats.search.decisions - 1,
            ..Limits::default()
        };
        let err = check(&word, &bits, &wires, limits).unwrap_err();
        assert_eq!(err.code, "E_LIMIT");
        assert!(err.message.contains("partition"));
    }
}
