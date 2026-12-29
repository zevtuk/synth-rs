use ir::*;

fn port(b: &mut AigBuilder, id: u32) -> Literal {
    b.add_input(format!("p{id}"), AigSource::Port(BitId(id)))
        .unwrap()
}

fn eval(g: &Aig, inputs: &[bool]) -> Vec<bool> {
    assert_eq!(inputs.len(), g.inputs.len());
    let mut v = vec![false];
    v.extend_from_slice(inputs);
    let read = |values: &[bool], l: Literal| values[l.node.0 as usize] ^ l.neg;
    for n in &g.and_nodes {
        v.push(read(&v, n.a) & read(&v, n.b));
    }
    g.roots().map(|l| read(&v, l)).collect()
}

#[test]
fn all_literal_pairs_share_canonical_nodes_and_match_truth_tables() {
    let mut b = AigBuilder::new("pairs");
    let a = port(&mut b, 7);
    let x = port(&mut b, 3);
    assert_eq!(!Literal::ZERO, Literal::ONE);
    assert_eq!(!!a, a);
    let lits = [Literal::ZERO, Literal::ONE, a, !a, x, !x];
    for l in lits {
        for r in lits {
            let y = b.and(l, r).unwrap();
            assert_eq!(b.and(r, l).unwrap(), y);
            b.add_output("result", y).unwrap();
        }
    }
    let g = b.finish().unwrap();
    assert_eq!(g.and_nodes.len(), 4);
    for n in &g.and_nodes {
        assert_eq!((n.a.node, n.b.node), (a.node, x.node));
    }
    for [a, x] in [[false, false], [true, false], [false, true], [true, true]] {
        let values = [false, true, a, !a, x, !x];
        let expected: Vec<_> = values.iter().flat_map(|l| values.map(|r| *l & r)).collect();
        assert_eq!(eval(&g, &[a, x]), expected);
    }
}

#[test]
fn empty_constant_and_unused_inputs() {
    Aig::default().validate().unwrap();
    let mut b = AigBuilder::new("const");
    let a = port(&mut b, 0);
    let x = port(&mut b, 1);
    let dead = b.and(a, x).unwrap();
    let y = b.and(dead, !dead).unwrap();
    b.add_output("one", !y).unwrap();
    let g = b.finish().unwrap();
    assert_eq!(g.node_count(), 3);
    assert!(g.and_nodes.is_empty());
    assert_eq!(g.outputs[0].literal, Literal::ONE);
}

fn sequential(reverse: bool) -> Aig {
    let mut b = AigBuilder::new("state");
    let a = port(&mut b, 12);
    let x = port(&mut b, 9);
    let id = CellId(42);
    let q = b.add_input("q", AigSource::Q(id)).unwrap();
    let mut and = |l, r| {
        if reverse {
            b.and(r, l).unwrap()
        } else {
            b.and(l, r).unwrap()
        }
    };
    let dead = and(!a, !x);
    let term = and(a, !x);
    let _dead_parent = and(dead, term);
    let d = and(!term, q);
    let en = and(a, x);
    let rst = and(!a, x);
    let y = and(a, q);
    b.add_output("y", !y).unwrap();
    b.add_dff(DffBoundary {
        id,
        q: q.node,
        d: !d,
        en: Some(!en),
        clk: BitId(80),
        clk_edge: Edge::Negedge,
        reset: Some(AigReset {
            kind: ResetKind::Sync,
            active: Polarity::Low,
            rst: !rst,
            value: true,
        }),
    })
    .unwrap();
    let (g, map) = b.finish_with_mapping().unwrap();
    assert_eq!(
        map,
        [
            Some(0),
            Some(1),
            Some(2),
            Some(3),
            None,
            Some(4),
            None,
            Some(5),
            Some(6),
            Some(7),
            Some(8)
        ]
        .map(|n| n.map(NodeId))
    );
    g
}

#[test]
fn compact_all_boundary_roots_preserving_phase_and_order() {
    let g = sequential(false);
    assert_eq!(g, sequential(false));
    assert_eq!(g, sequential(true));
    assert_eq!(g.and_nodes.len(), 5);
    let ff = g.dffs[0];
    assert_eq!(
        (ff.id, ff.q, ff.clk, ff.clk_edge),
        (CellId(42), NodeId(3), BitId(80), Edge::Negedge)
    );
    let reset = ff.reset.unwrap();
    assert_eq!(
        (reset.kind, reset.active, reset.value),
        (ResetKind::Sync, Polarity::Low, true)
    );
    for i in 0..8 {
        let [a, x, q] = [1, 2, 4].map(|mask| i & mask != 0);
        assert_eq!(
            eval(&g, &[a, x, q]),
            [!(a & q), !(!(a & !x) & q), !(a & x), !(!a & x)]
        );
    }
}

fn reject(g: &Aig, change: impl FnOnce(&mut Aig), message: &str) {
    let mut bad = g.clone();
    change(&mut bad);
    let e = validate_aig(&bad).unwrap_err();
    assert_eq!(e.layer, "aig");
    assert_eq!(e.code, "E_AIG");
    assert!(e.message.contains(message), "{e}");
}

#[test]
fn malformed_headers_ids_and_references() {
    let g = sequential(false);
    let mut bad = g.clone();
    bad.kind = BIT_KIND.into();
    assert_eq!(bad.validate().unwrap_err().code, "E_UNSUPPORTED");
    bad.kind = AIG_KIND.into();
    bad.ir_version = "0.2".into();
    assert_eq!(bad.validate().unwrap_err().code, "E_UNSUPPORTED");
    reject(&g, |m| m.inputs[0].node = NodeId(0), "input node");
    reject(
        &g,
        |m| m.inputs[1].source = m.inputs[0].source,
        "duplicate input",
    );
    reject(&g, |m| m.and_nodes[1].id = NodeId(4), "expected AND");
    reject(&g, |m| m.and_nodes[0].b.node = NodeId(4), "non-preceding");
    reject(&g, |m| m.and_nodes[0].a.node = NodeId(5), "non-preceding");
    let invalid = Literal::positive(NodeId(u32::MAX));
    reject(&g, |m| m.outputs[0].literal = invalid, "boundary");
    reject(&g, |m| m.dffs[0].d = invalid, "boundary");
    reject(&g, |m| m.dffs[0].en = Some(invalid), "boundary");
    reject(
        &g,
        |m| m.dffs[0].reset.as_mut().unwrap().rst = invalid,
        "boundary",
    );
}

#[test]
fn noncanonical_and_dead_nodes_are_rejected() {
    let g = sequential(false);
    let n = g.and_nodes[0];
    for (a, b) in [
        (Literal::ZERO, n.b),
        (Literal::ONE, n.b),
        (n.b, n.a),
        (n.a, n.a),
        (n.a, !n.a),
    ] {
        reject(
            &g,
            |m| m.and_nodes[0] = AndNode { id: n.id, a, b },
            "noncanonical",
        );
    }
    reject(
        &g,
        |m| m.and_nodes[1] = AndNode { id: NodeId(5), ..n },
        "duplicate AND",
    );
    reject(&g, |m| m.outputs.clear(), "unreachable");
}

#[test]
fn state_identity_and_async_reset_rules() {
    let g = sequential(false);
    reject(&g, |m| m.dffs.clear(), "without DFF");
    reject(&g, |m| m.dffs.push(m.dffs[0]), "repeated");
    reject(&g, |m| m.dffs[0].id = CellId(9), "mismatched");
    for q in [0, 1, 4, u32::MAX] {
        reject(&g, |m| m.dffs[0].q = NodeId(q), "mismatched");
    }
    let mut g = g;
    // Keep the old synchronous reset cone observable independently.
    g.outputs.push(AigOutput {
        name: "r".into(),
        literal: g.dffs[0].reset.unwrap().rst,
    });
    let p = Literal::positive(NodeId(1));
    let reset = g.dffs[0].reset.as_mut().unwrap();
    reset.kind = ResetKind::Async;
    reset.rst = p;
    g.validate().unwrap();
    for l in [
        !p,
        Literal::ZERO,
        Literal::ONE,
        Literal::positive(NodeId(3)),
        Literal::positive(NodeId(4)),
    ] {
        reject(
            &g,
            |m| m.dffs[0].reset.as_mut().unwrap().rst = l,
            "async reset",
        );
    }
    g.dffs[0].reset = None;
    g.validate().unwrap();
}

#[test]
fn reject_invalid_construction_even_when_simplified_or_dead() {
    let mut b = AigBuilder::new("reject");
    let missing = Literal::positive(NodeId(1));
    assert!(b.and(Literal::ZERO, missing).is_err());
    assert!(b.and(missing, missing).is_err());
    assert!(b.add_output("bad", missing).is_err());
    assert!(b.add_dff(sequential(false).dffs[0]).is_err());
    let a = port(&mut b, 1);
    let x = port(&mut b, 2);
    b.and(a, x).unwrap();
    assert!(b.add_input("late", AigSource::Port(BitId(3))).is_err());
    assert!(b.finish().unwrap().and_nodes.is_empty());
}

#[test]
fn deep_cones_use_iterative_reachability() {
    let mut b = AigBuilder::new("deep");
    let a = port(&mut b, 0);
    let mut term = port(&mut b, 1);
    for _ in 0..20_000 {
        term = b.and(!term, a).unwrap();
    }
    b.add_output("y", term).unwrap();
    let g = b.finish().unwrap();
    assert_eq!(g.and_nodes.len(), 20_000);
}
