use ir::*;
use passes::{
    aig::{balance, balance_with_limits, enumerate_cuts, require_graph_equivalent, simulate, Cut},
    equiv::sat::Limits,
    ProofStatus,
};

fn inputs<const N: usize>(b: &mut AigBuilder) -> [Literal; N] {
    std::array::from_fn(|i| {
        b.add_input(format!("i{i}"), AigSource::Port(BitId((10 + i) as u32)))
            .unwrap()
    })
}

fn chain<const N: usize>() -> Aig {
    let mut b = AigBuilder::new("chain");
    let xs = inputs::<N>(&mut b);
    let y = xs.into_iter().reduce(|a, x| b.and(a, x).unwrap()).unwrap();
    b.add_output("out", y).unwrap();
    b.finish().unwrap()
}

#[test]
fn balances_chain_deterministically_and_preserves_all_rows() {
    let g = chain::<8>();
    let (out, s) = balance(&g).unwrap();
    assert_eq!(s.proof, ProofStatus::Equivalent);
    assert_eq!(
        (s.before.ands, s.before.depth, s.after.ands, s.after.depth),
        (7, 7, 7, 3)
    );
    assert_eq!(s.mapping.len(), g.node_count());
    assert_eq!(s.mapping.last(), Some(&Some(out.outputs[0].literal)));
    for row in 0..256 {
        let bits: Vec<_> = (0..8).map(|i| row & (1 << i) != 0).collect();
        assert_eq!(simulate(&out, &bits).unwrap(), [row == 255]);
    }
    assert_eq!(balance(&g).unwrap(), (out, s));
    let (_, s) = balance(&chain::<17>()).unwrap();
    assert_eq!((s.before.depth, s.after.depth), (16, 5));
}

fn state_graph() -> Aig {
    let mut b = AigBuilder::new("feedback");
    let [a, x, c, d] = inputs(&mut b);
    let id = CellId(71);
    let q = b.add_input("q", AigSource::Q(id)).unwrap();
    let ax = b.and(a, x).unwrap();
    let axc = b.and(ax, c).unwrap();
    let axcd = b.and(axc, d).unwrap();
    let data = b.and(!axcd, q).unwrap();
    let en = b.and(data, a).unwrap();
    let rst = b.and(en, x).unwrap();
    b.add_output("out", !data).unwrap();
    b.add_dff(DffBoundary {
        id,
        q: q.node,
        clk: BitId(77),
        clk_edge: Edge::Negedge,
        d: data,
        en: Some(!en),
        reset: Some(AigReset {
            rst: !rst,
            kind: ResetKind::Sync,
            active: Polarity::Low,
            value: true,
        }),
    })
    .unwrap();
    b.finish().unwrap()
}

#[test]
fn shared_complemented_and_register_roots_are_preserved() {
    let g = state_graph();
    let (out, s) = balance(&g).unwrap();
    assert_eq!(s.proof_stats.observables, 4);
    assert_eq!(s.after.depth, s.before.depth - 1);
    assert_eq!(out.dffs[0].d, !out.outputs[0].literal);
    assert_eq!(out.dffs[0].clk, BitId(77));
    for row in 0..32 {
        let inputs: Vec<_> = (0..5).map(|i| row & (1 << i) != 0).collect();
        assert_eq!(
            simulate(&out, &inputs).unwrap(),
            simulate(&g, &inputs).unwrap()
        );
    }
    for change in [0, 1, 2, 3, 4, 5] {
        let mut bad = out.clone();
        match change {
            0 => bad.outputs[0].literal.neg ^= true,
            1 => bad.dffs[0].d.neg ^= true,
            2 => bad.dffs[0].en.as_mut().unwrap().neg ^= true,
            3 => bad.dffs[0].reset.as_mut().unwrap().rst.neg ^= true,
            4 => bad.dffs[0].clk = BitId(10),
            _ => bad.dffs[0].reset.as_mut().unwrap().active = Polarity::High,
        }
        let e = require_graph_equivalent(&g, &bad, Limits::default()).unwrap_err();
        assert_eq!(e.code, "E_EQUIV");
        if change < 4 {
            assert!(e.message.contains("SAT counterexample"), "{e}");
        }
    }
}

#[test]
fn combines_shallow_terms_first_and_prunes_simplified_roots() {
    let mut b = AigBuilder::new("arrival");
    let [a, x, c, d, e] = inputs(&mut b);
    let ax = b.and(a, x).unwrap();
    let slow = b.and(ax, c).unwrap();
    let left = b.and(!slow, d).unwrap();
    let y = b.and(left, e).unwrap();
    let ac = b.and(a, c).unwrap();
    let contradiction = b.and(ac, !a).unwrap();
    b.add_output("y", y).unwrap();
    b.add_output("zero", contradiction).unwrap();
    b.add_output("one", Literal::ONE).unwrap();
    let g = b.finish().unwrap();
    let (out, s) = balance(&g).unwrap();
    assert_eq!((s.before.depth, s.after.depth), (4, 3));
    assert_eq!(out.outputs[1].literal, Literal::ZERO);
    assert_eq!(
        s.mapping[contradiction.node.0 as usize],
        Some(Literal::ZERO)
    );
    assert_eq!(out.outputs[2].literal, Literal::ONE);
}

#[test]
fn invalid_graphs_limits_and_no_op() {
    let empty = Aig::default();
    let (result, s) = balance(&empty).unwrap();
    assert_eq!(empty, result);
    assert_eq!(s.proof, ProofStatus::Equivalent);
    let mut g = chain::<2>();
    let snapshot = g.clone();
    let e = balance_with_limits(
        &g,
        Limits {
            max_decisions: 0,
            ..Limits::default()
        },
    )
    .unwrap_err();
    assert_eq!(e.code, "E_LIMIT");
    assert!(e.message.contains("balance verification"));
    assert_eq!(g, snapshot);
    for k in [0, 5, usize::MAX] {
        assert_eq!(enumerate_cuts(&g, k).unwrap_err().code, "E_LIMIT");
    }
    g.and_nodes[0].a.node = NodeId(99);
    assert_eq!(balance(&g).unwrap_err().code, "E_AIG");
    assert_eq!(enumerate_cuts(&g, 4).unwrap_err().code, "E_AIG");
}

// Independent small-graph oracle. Unknown primary inputs remain unknown
// until every path to them is blocked by a leaf, even for 0 AND unknown.
fn local(g: &Aig, root: usize, leaves: &[NodeId], row: usize) -> Option<bool> {
    let mut v = vec![None; g.node_count()];
    v[0] = Some(false);
    for (i, l) in leaves.iter().enumerate() {
        v[l.0 as usize] = Some(row & (1 << i) != 0);
    }
    for n in &g.and_nodes {
        if v[n.id.0 as usize].is_some() {
            continue;
        }
        let read = |l: Literal| v[l.node.0 as usize].map(|x| x ^ l.neg);
        v[n.id.0 as usize] = read(n.a).zip(read(n.b)).map(|(a, b)| a & b);
    }
    v[root]
}

fn brute_force(g: &Aig, root: usize, k: usize) -> Vec<Cut> {
    let mut cuts = vec![];
    for mask in 0usize..(1 << root) {
        if mask.count_ones() as usize > k {
            continue;
        }
        let leaves: Vec<_> = (1..=root)
            .filter(|n| mask & (1 << (n - 1)) != 0)
            .map(|n| NodeId(n as u32))
            .collect();
        if local(g, root, &leaves, 0).is_none() {
            continue;
        }
        if (0..leaves.len()).any(|i| {
            let mut smaller = leaves.clone();
            smaller.remove(i);
            local(g, root, &smaller, 0).is_some()
        }) {
            continue;
        }
        let mut truth = 0;
        for row in 0..1 << leaves.len() {
            if local(g, root, &leaves, row).unwrap() {
                truth |= 1 << row;
            }
        }
        cuts.push(Cut { leaves, truth });
    }
    cuts.sort_by_key(|c| (c.leaves.len(), c.leaves.clone()));
    cuts
}

#[test]
fn reconvergence_and_phase_match_every_minimal_separator() {
    let mut b = AigBuilder::new("reconverge");
    let [a, x, c, d] = inputs(&mut b);
    let l = b.and(a, !x).unwrap();
    let r = b.and(!a, c).unwrap();
    let mux_n = b.and(!l, !r).unwrap();
    let shared = b.and(mux_n, !l).unwrap();
    let y = b.and(!shared, d).unwrap();
    b.add_output("y", !y).unwrap();
    let g = b.finish().unwrap();
    for graph in [g, state_graph()] {
        for k in 1..=4 {
            let cuts = enumerate_cuts(&graph, k).unwrap();
            assert_eq!(cuts.len(), graph.node_count());
            for (root, actual) in cuts.iter().enumerate() {
                assert_eq!(actual, &brute_force(&graph, root, k), "root={root} k={k}");
            }
        }
    }
}

#[test]
fn truth_table_order_and_full_width() {
    let g = chain::<4>();
    let cuts = enumerate_cuts(&g, 4).unwrap();
    assert_eq!(
        cuts[0],
        [Cut {
            leaves: vec![],
            truth: 0
        }]
    );
    let root = cuts.last().unwrap();
    assert_eq!(root.len(), 4);
    let full = root.last().unwrap();
    assert_eq!(full.leaves, [NodeId(1), NodeId(2), NodeId(3), NodeId(4)]);
    assert_eq!(full.truth, 0x8000);
    for row in 0..16 {
        let inputs: Vec<_> = (0..4).map(|i| row & (1 << i) != 0).collect();
        assert_eq!(
            simulate(&g, &inputs).unwrap()[0],
            full.truth & (1 << row) != 0
        );
    }
}

#[test]
fn shared_subtree_is_kept_once_even_when_it_has_two_positive_consumers() {
    let mut b = AigBuilder::new("shared");
    let [a, x, c, d] = inputs(&mut b);
    let shared = b.and(c, d).unwrap();
    let left = b.and(a, shared).unwrap();
    let right = b.and(x, shared).unwrap();
    b.add_output("left", left).unwrap();
    b.add_output("right", right).unwrap();
    let (out, s) = balance(&b.finish().unwrap()).unwrap();
    let kept = s.mapping[shared.node.0 as usize].unwrap();
    assert_eq!(s.after.ands, 3);
    assert_eq!(
        out.and_nodes
            .iter()
            .filter(|n| n.a == kept || n.b == kept)
            .count(),
        2
    );
}

#[test]
fn graph_proofs_bind_input_identities_and_output_positions() {
    let mut b = AigBuilder::new("ports");
    let [a, x] = inputs(&mut b);
    b.add_output("a", a).unwrap();
    b.add_output("x", x).unwrap();
    let g = b.finish().unwrap();
    let mut other = g.clone();
    other.inputs[0].source = g.inputs[1].source;
    other.inputs[1].source = g.inputs[0].source;
    let check = |candidate: &Aig| require_graph_equivalent(&g, candidate, Limits::default());
    assert!(check(&other)
        .unwrap_err()
        .message
        .contains("SAT counterexample"));
    other.outputs.swap(0, 1);
    check(&other).unwrap();
    other.outputs.pop();
    assert_eq!(check(&other).unwrap_err().code, "E_EQUIV");
    other.inputs[0].source = AigSource::Port(BitId(88));
    assert!(check(&other)
        .unwrap_err()
        .message
        .contains("sources differ"));
}
