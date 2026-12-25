mod support;
use ir::{BitCellKind::*, Direction::*, *};
use passes::{const_prop, dce, hashing, ProofStatus};
use support::{simulate, step};

#[test]
fn folds_transitive_constants_then_removes_unused_cone() {
    let mut b = BitBuilder::new("fold");
    let [x, zero, alias, t, u, y] =
        ["x", "zero", "alias", "t", "u", "y"].map(|s| b.add_bit(s, None).unwrap());
    b.add_port("x", Input, vec![x]);
    b.add_port("out", Output, vec![x, y, y]);
    let span = SourceSpan {
        file: "test.sv".into(),
        start: 2,
        end: 5,
        line: 1,
        column: 3,
    };
    b.add_cell(Const0 { y: zero }, None).unwrap();
    b.add_cell(
        Or2 {
            a: x,
            b: zero,
            y: alias,
        },
        None,
    )
    .unwrap();
    b.add_cell(
        Xor2 {
            a: alias,
            b: x,
            y: t,
        },
        None,
    )
    .unwrap();
    b.add_cell(Not { a: t, y: u }, None).unwrap();
    b.add_cell_with_origin(Mux2 { sel: u, t, f: x, y }, None, Some(span.clone()))
        .unwrap();
    let original = b.finish().unwrap();
    let saved = original.clone();
    let (folded, cp) = const_prop(&original).unwrap();
    assert_eq!(original, saved);
    assert_eq!(
        (cp.pass, cp.changes, cp.before.depth, cp.after.depth),
        ("const_prop", 4, 4, 1)
    );
    assert_eq!(cp.proof, ProofStatus::Equivalent);
    assert_eq!(folded.module.cells[4].kind, Const0 { y });
    let (live, dead) = dce(&folded).unwrap();
    assert_eq!(cp.after, dead.before);
    assert_eq!((dead.pass, dead.changes, dead.after.depth), ("dce", 4, 0));
    assert_eq!((dead.after.cells, dead.after.bits), (1, 2));
    assert_eq!(live.module.cells[0].id, CellId(4));
    assert_eq!(live.module.cells[0].origin, Some(span));
    assert_eq!(live.module.ports, original.module.ports);
    assert_eq!(const_prop(&original).unwrap(), (folded.clone(), cp));
    assert_eq!(dce(&folded).unwrap(), (live.clone(), dead));
    for x in 0..2 {
        for net in [&original, &folded, &live] {
            assert_eq!(simulate(net, &[x]), [x]);
        }
    }
}

#[test]
fn all_gate_truth_tables_with_constants_and_aliases() {
    let mut b = BitBuilder::new("gates");
    let [x, z, s, zero, one, alias] =
        ["x", "z", "s", "zero", "one", "alias"].map(|n| b.add_bit(n, None).unwrap());
    b.add_port("in", Input, vec![x, z, s]);
    b.add_cell(Const0 { y: zero }, None).unwrap();
    b.add_cell(Const1 { y: one }, None).unwrap();
    b.add_cell(Buf { a: x, y: alias }, None).unwrap();
    let inputs = [x, z, s, zero, one, alias];
    let mut outputs = Vec::new();
    let mut add = |kind: &dyn Fn(BitId) -> BitCellKind| {
        let y = b.add_bit(format!("y{}", outputs.len()), None).unwrap();
        b.add_cell(kind(y), None).unwrap();
        outputs.push(y);
    };
    for a in inputs {
        add(&|y| Not { a, y });
        add(&|y| Buf { a, y });
        for b in inputs {
            add(&|y| And2 { a, b, y });
            add(&|y| Nand2 { a, b, y });
            add(&|y| Or2 { a, b, y });
            add(&|y| Nor2 { a, b, y });
            add(&|y| Xor2 { a, b, y });
            add(&|y| Xnor2 { a, b, y });
            for sel in inputs {
                add(&|y| Mux2 { sel, t: a, f: b, y });
            }
        }
    }
    for (i, bits) in outputs.chunks(128).enumerate() {
        b.add_port(format!("out{i}"), Output, bits.to_vec());
    }
    let net = b.finish().unwrap();
    let (folded, _) = const_prop(&net).unwrap();
    let (live, _) = dce(&folded).unwrap();
    let (shared, _) = hashing(&net).unwrap();
    for v in 0..8 {
        let reference = simulate(&net, &[v]);
        assert_eq!(simulate(&folded, &[v]), reference);
        assert_eq!(simulate(&live, &[v]), reference);
        assert_eq!(simulate(&shared, &[v]), reference);
    }
}

#[test]
fn preserves_unobserved_state_feedback_and_all_control_cones() {
    let mut b = BitBuilder::new("state");
    let [clk, a, x, unused, q, d, rst, en, dead, k] = [
        "clk", "a", "x", "unused", "q", "d", "rst", "en", "dead", "k",
    ]
    .map(|n| b.add_bit(n, None).unwrap());
    b.add_port("inputs", Input, vec![clk, a, x, unused]);
    b.add_cell(Not { a: q, y: d }, None).unwrap();
    b.add_cell(And2 { a, b: x, y: rst }, None).unwrap();
    b.add_cell(Xor2 { a, b: x, y: en }, None).unwrap();
    b.add_cell(Const1 { y: k }, None).unwrap();
    b.add_cell(
        Or2 {
            a: q,
            b: k,
            y: dead,
        },
        None,
    )
    .unwrap();
    let ff = Dff {
        d,
        q,
        clk,
        clk_edge: Edge::Negedge,
        reset: Some(BitReset {
            kind: ResetKind::Sync,
            rst,
            active: Polarity::High,
            value: true,
        }),
        en: Some(en),
    };
    b.add_cell(ff, None).unwrap();
    let mut net = b.finish().unwrap();
    // Registers need not follow combinational cells in a validated document.
    net.module.cells.rotate_right(1);
    let (folded, _) = const_prop(&net).unwrap();
    for input in [&net, &folded] {
        let (live, stats) = dce(input).unwrap();
        assert_eq!(
            (stats.changes, stats.after.registers, stats.after.bits),
            (2, 1, 8)
        );
        assert_eq!(live.module.cells[0].kind, ff);
        assert_eq!(live.module.ports, net.module.ports);
        for start in [true, false] {
            let mut state = vec![false; 10];
            state[q.0 as usize] = start;
            for v in [7, 6, 3, 2, 1, 0, 5, 4] {
                let prev = state[q.0 as usize];
                step(&live, &mut state, &[v]);
                let next = match v {
                    6 => true,
                    2 | 4 => !prev,
                    _ => prev,
                };
                assert_eq!(state[q.0 as usize], next);
            }
        }
    }
}

#[test]
fn even_constant_register_inputs_do_not_make_state_constant() {
    let mut b = BitBuilder::new("hold");
    let [clk, d, q, y] = ["clk", "d", "q", "y"].map(|n| b.add_bit(n, None).unwrap());
    b.add_port("clk", Input, vec![clk]);
    b.add_port("y", Output, vec![y]);
    b.add_cell(Const0 { y: d }, None).unwrap();
    b.add_cell(
        Dff {
            clk,
            clk_edge: Edge::Posedge,
            d,
            q,
            reset: None,
            en: Some(d),
        },
        None,
    )
    .unwrap();
    b.add_cell(Not { a: q, y }, None).unwrap();
    let net = b.finish().unwrap();
    let (folded, _) = const_prop(&net).unwrap();
    assert_eq!(folded, net);
    assert_eq!(dce(&folded).unwrap().0, net);
}

#[test]
fn reject_invalid_dead_logic_before_transforming() {
    let mut b = BitBuilder::new("invalid");
    let y = b.add_bit("y", None).unwrap();
    b.add_cell(Const0 { y }, None).unwrap();
    let mut net = b.finish().unwrap();
    net.module.cells[0].kind = Not { a: y, y };
    for pass in [const_prop, dce, hashing] {
        assert_eq!(pass(&net).unwrap_err().code, "E_LOOP");
    }
    net.module.cells.clear();
    for pass in [const_prop, dce, hashing] {
        assert_eq!(pass(&net).unwrap_err().code, "E_UNDRIVEN");
    }
}

#[test]
fn shares_multilevel_cones_and_redirects_all_loads() {
    let mut b = BitBuilder::new("share");
    let [clk, a, q, q2, x, z, d, d2, k, k2, zero, y] = [
        "clk", "a", "q", "q2", "x", "z", "d", "d2", "k", "k2", "zero", "y",
    ]
    .map(|s| b.add_bit(s, None).unwrap());
    b.add_port("in", Input, vec![clk, a]);
    b.add_port("out", Output, vec![a, x, z, d, d2, k, k2, zero, y]);
    b.add_port("alias", Output, vec![z, z]);
    let ff = |q, d, rst, en| Dff {
        d,
        q,
        clk,
        clk_edge: Edge::Negedge,
        reset: Some(BitReset {
            kind: ResetKind::Sync,
            rst,
            active: Polarity::Low,
            value: true,
        }),
        en: Some(en),
    };
    for kind in [
        And2 { a, b: q, y: x },
        And2 { a: q, b: a, y: z },
        Not { a: x, y: d },
        Not { a: z, y: d2 },
        Const1 { y: k },
        Const1 { y: k2 },
        Const0 { y: zero },
        And2 { a, b: q2, y },
        ff(q, d2, z, k2),
        ff(q2, d2, z, k2),
    ] {
        b.add_cell(kind, None).unwrap();
    }
    let mut net = b.finish().unwrap();
    net.module.cells.rotate_right(2);
    net.module.cells[2].id = CellId(u32::MAX);
    let (shared, stats) = hashing(&net).unwrap();
    assert_eq!(
        (
            stats.changes,
            stats.before.cells,
            stats.after.cells,
            stats.after.bits
        ),
        (3, 10, 7, 9)
    );
    assert_eq!(shared.module.cells[2].id, CellId(u32::MAX));
    assert_eq!(shared.module.ports[1].bits, [a, x, x, d, d, k, k, zero, y]);
    assert_eq!(shared.module.ports[2].bits, [x, x]);
    assert_eq!(shared.module.cells[0].kind, ff(q, d, x, k));
    assert_eq!(shared.module.cells[1].kind, ff(q2, d, x, k));
    assert_eq!(hashing(&net).unwrap(), (shared.clone(), stats));
    assert_eq!(hashing(&shared).unwrap().1.changes, 0);
    for v in 0..16 {
        let mut state = vec![false; 12];
        state[q.0 as usize] = v & 4 != 0;
        state[q2.0 as usize] = v & 8 != 0;
        let mut other = state.clone();
        let input = [v & 3];
        assert_eq!(
            step(&net, &mut state, &input),
            step(&shared, &mut other, &input)
        );
        for (old, new) in [(d2, d), (z, x), (k2, k)] {
            assert_eq!(state[old.0 as usize], other[new.0 as usize]);
        }
    }
}
