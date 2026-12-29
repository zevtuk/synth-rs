use ir::*;
use passes::{
    aig::{rewrite, rewrite_with_limits, simulate, sweep, sweep_with_limits, SweepVerdict},
    equiv::sat::Limits,
    ProofStatus,
};

fn ports<const N: usize>(b: &mut AigBuilder) -> [Literal; N] {
    std::array::from_fn(|i| {
        b.add_input(format!("p{i}"), AigSource::Port(BitId(200 + i as u32)))
            .unwrap()
    })
}

fn equivalent(g: &Aig, out: &Aig) {
    assert_eq!(g.inputs, out.inputs);
    for row in 0..1 << g.inputs.len() {
        let inputs: Vec<_> = (0..g.inputs.len()).map(|i| row & (1 << i) != 0).collect();
        assert_eq!(
            simulate(g, &inputs).unwrap(),
            simulate(out, &inputs).unwrap(),
            "input {row}"
        );
    }
}

fn distributed(shared: bool, both: bool) -> Aig {
    let mut b = AigBuilder::new("factor");
    let [a, x, y] = ports(&mut b);
    let ax = b.and(a, x).unwrap();
    let ay = b.and(a, y).unwrap();
    let f = !b.and(!ax, !ay).unwrap();
    b.add_output("f", f).unwrap();
    if shared {
        b.add_output("ax", ax).unwrap();
        b.add_output("ay", ay).unwrap();
    }
    if both {
        let sum = !b.and(!x, !y).unwrap();
        let factored = b.and(a, sum).unwrap();
        b.add_output("factored", factored).unwrap();
    }
    b.finish().unwrap()
}

#[test]
fn factoring_requires_actual_savings_and_independent_cut_proof() {
    let g = distributed(false, false);
    let (out, s) = rewrite(&g).unwrap();
    assert_eq!(s.proof, ProofStatus::Equivalent);
    assert_eq!((s.before.ands, s.after.ands), (3, 2));
    assert_eq!(s.replacements.len(), 1);
    let r = &s.replacements[0];
    assert_eq!((r.removed, r.cost), (3, 2));
    assert_eq!((r.proof_stats.sources, r.proof_stats.observables), (3, 1));
    equivalent(&g, &out);
    assert_eq!(rewrite(&g).unwrap(), (out, s));
    let shared = distributed(true, false);
    let (out, s) = rewrite(&shared).unwrap();
    assert!(s.replacements.is_empty());
    assert_eq!(out, shared);
}

#[test]
fn sweep_proves_opposite_phase_and_removes_dead_logic() {
    let g = distributed(false, true);
    let (out, s) = sweep(&g).unwrap();
    assert_eq!(s.proof, ProofStatus::Equivalent);
    assert_eq!((s.before.ands, s.after.ands, s.merges), (5, 3, 1));
    let proof = s
        .checks
        .iter()
        .find(|c| c.verdict == SweepVerdict::Merged)
        .unwrap();
    assert!(proof.representative.neg);
    assert_eq!(proof.representative, g.outputs[0].literal);
    assert_eq!(proof.node, g.outputs[1].literal.node);
    assert_eq!(proof.proof_stats.sources, 3);
    assert_eq!(out.outputs[0].literal, out.outputs[1].literal);
    equivalent(&g, &out);
    assert_eq!(sweep(&g).unwrap(), (out, s));
}

#[test]
fn register_feedback_constants_and_controls_survive_both_passes() {
    let mut b = AigBuilder::new("feedback");
    let [a, x, rst] = ports(&mut b);
    let id = CellId(u32::MAX);
    let q = b.add_input("q", AigSource::Q(id)).unwrap();
    let qa = b.and(q, a).unwrap();
    let qna = b.and(q, !a).unwrap();
    let d = !b.and(!qa, !qna).unwrap();
    let qx = b.and(q, x).unwrap();
    let zero = b.and(qx, !x).unwrap();
    b.add_output("constant", !zero).unwrap();
    b.add_dff(DffBoundary {
        id,
        clk: BitId(12),
        clk_edge: Edge::Negedge,
        q: q.node,
        d,
        en: Some(!zero),
        reset: Some(AigReset {
            rst,
            kind: ResetKind::Async,
            active: Polarity::Low,
            value: true,
        }),
    })
    .unwrap();
    let g = b.finish().unwrap();
    let (rewritten, r) = rewrite(&g).unwrap();
    let (swept, s) = sweep(&g).unwrap();
    assert!(r.replacements.iter().all(|r| r.cost == 0));
    assert!(s
        .checks
        .iter()
        .any(|c| c.representative == Literal::ZERO && c.verdict == SweepVerdict::Merged));
    for out in [rewritten, swept] {
        equivalent(&g, &out);
        assert!(out.and_nodes.is_empty());
        let mut expected = g.dffs[0];
        expected.en = Some(Literal::ONE);
        expected.d = q;
        assert_eq!(out.dffs, [expected]);
        assert_eq!(out.outputs[0].literal, Literal::ONE);
    }
}

#[test]
fn rare_cones_split_on_a_replayable_counterexample() {
    let mut b = AigBuilder::new("rare");
    let xs = ports::<32>(&mut b);
    let mut y = xs[0];
    for x in &xs[1..] {
        y = b.and(y, *x).unwrap();
        b.add_output("prefix", y).unwrap();
    }
    let g = b.finish().unwrap();
    let (out, s) = sweep(&g).unwrap();
    assert_eq!(out, g);
    assert_eq!(s.merges, 0);
    assert!(!s.checks.is_empty());
    for c in &s.checks {
        let SweepVerdict::Rejected { assignment } = &c.verdict else {
            panic!("different prefixes merged")
        };
        let pins = simulate(&g, assignment).unwrap();
        let value = |node: NodeId| match node.0 {
            0 => false,
            1..=32 => assignment[node.0 as usize - 1],
            i => pins[i as usize - 33],
        };
        assert_ne!(
            value(c.node),
            value(c.representative.node) ^ c.representative.neg
        );
    }
}

#[test]
fn failure_at_candidate_or_whole_graph_cannot_publish_a_result() {
    let limits = Limits {
        max_decisions: 0,
        ..Limits::default()
    };
    let g = distributed(false, true);
    let prev = g.clone();
    let e = sweep_with_limits(&g, limits).unwrap_err();
    assert_eq!(e.code, "E_LIMIT");
    assert!(e.message.contains("sweep candidate"), "{e}");
    let e = rewrite_with_limits(&g, limits).unwrap_err();
    assert_eq!(e.code, "E_LIMIT");
    assert!(e.message.contains("rewrite cut"), "{e}");
    assert_eq!(prev, g);
    let mut b = AigBuilder::new("noop");
    let [a, x] = ports(&mut b);
    let y = b.and(a, x).unwrap();
    b.add_output("y", y).unwrap();
    let mut g = b.finish().unwrap();
    assert_eq!(sweep_with_limits(&g, limits).unwrap_err().code, "E_LIMIT");
    assert_eq!(rewrite_with_limits(&g, limits).unwrap_err().code, "E_LIMIT");
    g.and_nodes[0].b.node = NodeId(99);
    assert_eq!(rewrite(&g).unwrap_err().code, "E_AIG");
    assert_eq!(sweep(&g).unwrap_err().code, "E_AIG");
}

#[test]
fn overlapping_cones_and_signed_edges_match_exhaustive_simulation() {
    let mut seed = 0xace12345u32;
    let mut next = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed >> 8
    };
    for _ in 0..24 {
        let mut b = AigBuilder::new("dag");
        let mut wires = ports::<4>(&mut b).to_vec();
        for _ in 0..30 {
            let mut pick = || {
                let l = wires[next() as usize % wires.len()];
                if next() & 1 != 0 {
                    !l
                } else {
                    l
                }
            };
            wires.push(b.and(pick(), pick()).unwrap());
        }
        for &y in wires.iter().rev().take(6) {
            b.add_output("y", y).unwrap();
        }
        let g = b.finish().unwrap();
        let (r, stats) = rewrite(&g).unwrap();
        let (s, _) = sweep(&r).unwrap();
        let gain: usize = stats.replacements.iter().map(|r| r.removed - r.cost).sum();
        assert!(r.and_nodes.len() + gain <= g.and_nodes.len());
        assert!(s.and_nodes.len() <= r.and_nodes.len());
        equivalent(&g, &r);
        equivalent(&g, &s);
    }
}

#[test]
fn four_leaf_factoring_and_empty_graphs() {
    // (a & b) | (a & c) | (a & d) saves two nodes in one cut.
    let mut b = AigBuilder::new("four");
    let [a, x, y, z] = ports(&mut b);
    let ax = b.and(a, x).unwrap();
    let ay = b.and(a, y).unwrap();
    let az = b.and(a, z).unwrap();
    let l = b.and(!ax, !ay).unwrap();
    let root = b.and(l, !az).unwrap();
    b.add_output("f", !root).unwrap();
    let g = b.finish().unwrap();
    let (out, s) = rewrite(&g).unwrap();
    assert_eq!((s.before.ands, s.after.ands), (5, 3));
    assert_eq!(s.replacements.len(), 1);
    assert_eq!(s.replacements[0].cut.leaves.len(), 4);
    equivalent(&g, &out);
    let empty = Aig::default();
    assert_eq!(rewrite(&empty).unwrap().0, empty);
    assert_eq!(sweep(&empty).unwrap().0, empty);
}

#[test]
fn sweep_includes_representative_only_sources_and_preserves_full_proof() {
    let mut b = AigBuilder::new("union");
    let [_, a, _, extra, _, x] = ports(&mut b);
    // The earlier cone uses an extra input. Both roots compute a & x.
    let p = b.and(a, extra).unwrap();
    let q = b.and(a, !extra).unwrap();
    let recovered = !b.and(!p, !q).unwrap();
    let earlier = b.and(recovered, x).unwrap();
    let later = b.and(a, x).unwrap();
    b.add_output("earlier", earlier).unwrap();
    b.add_output("later", later).unwrap();
    let g = b.finish().unwrap();
    let (out, stats) = sweep(&g).unwrap();
    let check = stats.checks.iter().find(|c| c.node == later.node).unwrap();
    assert_eq!(check.representative, earlier);
    assert_eq!(check.verdict, SweepVerdict::Merged);
    assert_eq!(check.proof_stats.sources, 3);
    assert_eq!(stats.proof_stats.sources, 6);
    equivalent(&g, &out);
}

#[test]
fn sweep_expands_sparse_witnesses_before_original_graph_replay() {
    let mut b = AigBuilder::new("sparse");
    let xs = ports::<64>(&mut b);
    let mut y = xs[1];
    for &x in xs.iter().skip(3).step_by(2) {
        y = b.and(y, x).unwrap();
    }
    b.add_output("rare", y).unwrap();
    let g = b.finish().unwrap();
    let (out, stats) = sweep(&g).unwrap();
    assert_eq!(g, out);
    let last = stats.checks.iter().find(|c| c.node == y.node).unwrap();
    assert_eq!(last.proof_stats.sources, 32);
    for check in stats.checks {
        let SweepVerdict::Rejected { assignment } = check.verdict else {
            panic!("different prefixes merged")
        };
        assert_eq!(assignment.len(), 64);
        assert!(assignment.iter().step_by(2).all(|v| !v));
        let value = |node: NodeId| match node.0 {
            0 => false,
            1..=64 => assignment[node.0 as usize - 1],
            i => assignment
                .iter()
                .skip(1)
                .step_by(2)
                .take(i as usize - 63)
                .all(|&x| x),
        };
        assert_ne!(
            value(check.node),
            value(check.representative.node) ^ check.representative.neg
        );
    }
}

#[test]
fn directed_vectors_separate_wide_prefixes_and_keep_complement_proofs() {
    let mut b = AigBuilder::new("wide");
    let xs = ports::<97>(&mut b);
    let mut y = xs[0];
    for &x in &xs[1..95] {
        y = b.and(y, x).unwrap();
        b.add_output("prefix", y).unwrap();
    }
    let left = b.and(y, xs[95]).unwrap();
    let right = b.and(y, xs[96]).unwrap();
    let distributed = !b.and(!left, !right).unwrap();
    let sum = !b.and(!xs[95], !xs[96]).unwrap();
    let factored = b.and(y, sum).unwrap();
    b.add_output("distributed", distributed).unwrap();
    b.add_output("factored", factored).unwrap();
    let g = b.finish().unwrap();
    let (out, s) = sweep(&g).unwrap();
    assert_eq!(s.proof, ProofStatus::Equivalent);
    assert_eq!(s.merges, 1);
    let proof = s.checks.iter().find(|c| c.node == factored.node).unwrap();
    assert_eq!(proof.verdict, SweepVerdict::Merged);
    assert_eq!(proof.representative, distributed);
    assert!(s.checks.iter().all(|c| c.node.0 >= left.node.0));
    assert_eq!(out.outputs[94].literal, out.outputs[95].literal);
}
