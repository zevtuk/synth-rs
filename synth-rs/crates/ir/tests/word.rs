use ir::{CellKind::*, *};

const A: SignalId = SignalId(0);
const B: SignalId = SignalId(1);
const S: SignalId = SignalId(2);
const Y: SignalId = SignalId(3);
type Ty = (u32, bool);
const BIT: Ty = (1, false);
const U: Ty = (8, false);
const I: Ty = (8, true);

fn single(kind: CellKind, a: Ty, b: Ty, y: Ty) -> Result<WordNetlist, WordError> {
    let mut builder = WordBuilder::new("single");
    for (id, name, (width, signed)) in [(A, "a", a), (B, "b", b), (S, "s", BIT), (Y, "y", y)] {
        assert_eq!(builder.add_signal(name, width, signed, None)?, id);
        let dir = if id == Y {
            Direction::Output
        } else {
            Direction::Input
        };
        builder.add_port(name, dir, id, None);
    }
    builder.add_cell(kind, None)?;
    builder.finish()
}
fn invalid(net: &WordNetlist, code: &str) {
    let err = validate(net).unwrap_err();
    assert_eq!(err.code, code, "{err}");
    assert_eq!(err.layer, "word");
}
fn copy(a: SignalId, y: SignalId) -> CellKind {
    Unary {
        op: UnaryOp::Copy,
        a,
        y,
    }
}
fn span() -> SourceSpan {
    SourceSpan {
        file: "design.sv".into(),
        start: 20,
        end: 23,
        line: 3,
        column: 7,
    }
}

#[test]
fn and_gate_matches_spec_and_preserves_order() {
    let mut builder = WordBuilder::new("and_gate");
    let a = builder.add_signal("a", 1, false, None).unwrap();
    let b = builder.add_signal("b", 1, false, None).unwrap();
    let y = builder.add_signal("y", 1, false, None).unwrap();
    builder.add_port("a", Direction::Input, a, None);
    builder.add_port("b", Direction::Input, b, None);
    builder.add_port("y", Direction::Output, y, None);
    let id = builder
        .add_cell(
            Binary {
                op: BinaryOp::And,
                a,
                b,
                y,
            },
            None,
        )
        .unwrap();
    let net = builder.finish().unwrap();
    assert_eq!(
        (&*net.ir_version, &*net.kind, &*net.module.name),
        ("0.3", "word_netlist", "and_gate")
    );
    assert_eq!(
        net.module
            .ports
            .iter()
            .map(|p| p.signal)
            .collect::<Vec<_>>(),
        [A, B, S]
    );
    assert_eq!(id, CellId(0));
    assert_eq!(net.validate().unwrap(), [id]);
}

#[test]
fn all_unary_and_binary_ops() {
    use UnaryOp::*;
    for op in [Copy, Not, Neg] {
        let kind = Unary { op, a: A, y: Y };
        single(kind.clone(), I, U, I).unwrap();
        assert_eq!(single(kind.clone(), I, U, U).unwrap_err().code, "E_SIGN");
        assert_eq!(single(kind, U, U, BIT).unwrap_err().code, "E_WIDTH");
    }
    for op in [RedAnd, RedOr, RedXor, RedNand, RedNor, RedXnor, LogicalNot] {
        let kind = Unary { op, a: A, y: Y };
        single(kind.clone(), I, U, BIT).unwrap();
        assert_eq!(single(kind.clone(), I, U, U).unwrap_err().code, "E_WIDTH");
        assert_eq!(single(kind, I, U, (1, true)).unwrap_err().code, "E_SIGN");
    }
    use BinaryOp::*;
    for op in [Add, Sub, Mul, And, Or, Xor, Xnor] {
        let kind = Binary {
            op,
            a: A,
            b: B,
            y: Y,
        };
        single(kind.clone(), U, I, I).unwrap();
        assert_eq!(single(kind, U, BIT, U).unwrap_err().code, "E_WIDTH");
    }
    for op in [Shl, ShrLogical, ShrArith] {
        let kind = Binary {
            op,
            a: A,
            b: B,
            y: Y,
        };
        single(kind.clone(), I, (3, false), I).unwrap();
        assert_eq!(single(kind.clone(), U, BIT, I).unwrap_err().code, "E_SIGN");
        if op == ShrArith {
            assert_eq!(single(kind, U, BIT, U).unwrap_err().code, "E_SIGN");
        } else {
            single(kind, U, BIT, U).unwrap();
        }
    }
}

#[test]
fn comparisons_and_mux() {
    use CompareOp::*;
    for op in [Eq, Ne, Lt, Le, Gt, Ge] {
        let kind = Compare {
            op,
            a: A,
            b: B,
            y: Y,
        };
        single(kind.clone(), I, I, BIT).unwrap();
        assert_eq!(single(kind.clone(), U, I, BIT).unwrap_err().code, "E_SIGN");
        assert_eq!(
            single(kind.clone(), U, BIT, BIT).unwrap_err().code,
            "E_WIDTH"
        );
        assert_eq!(single(kind, U, U, U).unwrap_err().code, "E_WIDTH");
    }
    let kind = Mux {
        sel: S,
        t: A,
        f: B,
        y: Y,
    };
    let mut net = single(kind.clone(), U, I, U).unwrap();
    net.module.signals[2].signed = true;
    invalid(&net, "E_SIGN");
    assert_eq!(single(kind, U, BIT, U).unwrap_err().code, "E_WIDTH");
}

#[test]
fn explicit_conversions_and_checked_widths() {
    single(
        Const {
            bits: "10001111".into(),
            y: Y,
        },
        U,
        U,
        I,
    )
    .unwrap();
    single(
        Slice {
            a: A,
            lsb: 4,
            width: 4,
            y: Y,
        },
        I,
        U,
        (4, false),
    )
    .unwrap();
    single(
        Concat {
            parts: vec![A, B],
            y: Y,
        },
        I,
        BIT,
        (9, false),
    )
    .unwrap();
    single(
        Extend {
            kind: ExtendKind::Zero,
            a: A,
            y: Y,
        },
        BIT,
        U,
        U,
    )
    .unwrap();
    single(
        Extend {
            kind: ExtendKind::Sign,
            a: A,
            y: Y,
        },
        (2, true),
        U,
        I,
    )
    .unwrap();
    for (kind, a, y, code) in [
        (
            Const {
                bits: "x".into(),
                y: Y,
            },
            U,
            BIT,
            "E_UNSUPPORTED",
        ),
        (
            Const {
                bits: "01".into(),
                y: Y,
            },
            U,
            BIT,
            "E_WIDTH",
        ),
        (
            Slice {
                a: A,
                lsb: u32::MAX,
                width: 1,
                y: Y,
            },
            U,
            BIT,
            "E_WIDTH",
        ),
        (
            Slice {
                a: A,
                lsb: 0,
                width: 8,
                y: Y,
            },
            U,
            I,
            "E_SIGN",
        ),
        (
            Slice {
                a: A,
                lsb: 0,
                width: 7,
                y: Y,
            },
            U,
            U,
            "E_WIDTH",
        ),
        (
            Concat {
                parts: vec![],
                y: Y,
            },
            U,
            U,
            "E_WIDTH",
        ),
        (
            Concat {
                parts: vec![A, B],
                y: Y,
            },
            (u32::MAX, false),
            BIT,
            "E_WIDTH",
        ),
        (
            Concat {
                parts: vec![A],
                y: Y,
            },
            U,
            I,
            "E_SIGN",
        ),
        (
            Extend {
                kind: ExtendKind::Zero,
                a: A,
                y: Y,
            },
            U,
            U,
            "E_WIDTH",
        ),
        (
            Extend {
                kind: ExtendKind::Zero,
                a: A,
                y: Y,
            },
            BIT,
            I,
            "E_SIGN",
        ),
        (
            Extend {
                kind: ExtendKind::Sign,
                a: A,
                y: Y,
            },
            BIT,
            I,
            "E_SIGN",
        ),
    ] {
        assert_eq!(single(kind, a, BIT, y).unwrap_err().code, code);
    }
}

#[test]
fn malformed_documents_fail_independent_validation() {
    let base = single(copy(A, Y), U, U, U).unwrap();
    let bad = |code: &str, edit: fn(&mut WordNetlist)| {
        let mut net = base.clone();
        edit(&mut net);
        invalid(&net, code);
    };
    bad("E_UNSUPPORTED", |n| n.ir_version = "0.1".into());
    bad("E_UNSUPPORTED", |n| n.ir_version = "0.2".into());
    bad("E_UNSUPPORTED", |n| n.kind = "aig".into());
    bad("E_ID", |n| n.module.signals[1].id = A);
    bad("E_ID", |n| n.module.cells.push(n.module.cells[0].clone()));
    bad("E_ID", |n| n.module.ports[1].signal = A);
    bad("E_ID", |n| n.module.ports[1].name = "a".into());
    bad("E_REF", |n| n.module.ports[1].signal = SignalId(99));
    bad("E_REF", |n| n.module.cells[0].kind = copy(SignalId(99), Y));
    bad("E_REF", |n| n.module.cells[0].kind = copy(A, SignalId(99)));
    bad("E_WIDTH", |n| n.module.signals[0].width = 0);
    bad("E_MULTIDRIVER", |n| n.module.cells[0].kind = copy(A, B));
    bad("E_MULTIDRIVER", |n| {
        let mut other = n.module.cells[0].clone();
        other.id = CellId(1);
        n.module.cells.push(other);
    });
    bad("E_UNDRIVEN", |n| n.module.cells.clear());
    bad("E_UNDRIVEN", |n| {
        n.module.ports.remove(1);
    });
    bad("E_SPAN", |n| {
        n.module.cells[0].origin = Some(SourceSpan { end: 0, ..span() })
    });
    bad("E_SPAN", |n| {
        n.module.span = Some(SourceSpan { line: 0, ..span() })
    });
}

#[test]
fn builder_reports_source_and_refuses_partial_output() {
    let mut b = WordBuilder::new("bad");
    let err = b.add_signal("bad", 0, false, Some(span())).unwrap_err();
    assert_eq!(err.code, "E_WIDTH");
    assert_eq!(b.add_signal("a", 1, false, None).unwrap(), A);
    b.add_cell_with_origin(copy(B, A), None, Some(span()))
        .unwrap();
    let err = b.finish().unwrap_err();
    assert!(err.to_string().starts_with("design.sv:3:7: E_REF:"));
}

#[test]
fn sparse_ids_and_repeated_dependencies_are_ordered_by_id() {
    let mut b = WordBuilder::new("dag");
    for name in ["a", "b", "sum", "y"] {
        b.add_signal(name, 8, false, None).unwrap();
    }
    b.add_cell(copy(S, Y), None).unwrap();
    b.add_cell(
        Binary {
            op: BinaryOp::Add,
            a: A,
            b: A,
            y: S,
        },
        None,
    )
    .unwrap();
    for y in [A, B] {
        b.add_cell(
            Const {
                bits: "00000000".into(),
                y,
            },
            None,
        )
        .unwrap();
    }
    let mut net = b.finish().unwrap();
    assert_eq!(net.validate().unwrap(), [2, 1, 0, 3].map(CellId));
    net.module.cells[2].id = CellId(88);
    net.module.signals[3].id = SignalId(u32::MAX);
    net.module.cells[0].kind = copy(S, SignalId(u32::MAX));
    net.module.cells.reverse();
    net.module.signals.reverse();
    assert_eq!(net.validate().unwrap(), [3, 88, 1, 0].map(CellId));
}

#[test]
fn loops_report_a_cycle_member_instead_of_a_blocked_load() {
    assert_eq!(single(copy(Y, Y), U, U, U).unwrap_err().code, "E_LOOP");
    let mut b = WordBuilder::new("loop");
    for name in ["a", "b", "load"] {
        b.add_signal(name, 1, false, None).unwrap();
    }
    b.add_cell(copy(A, S), None).unwrap();
    b.add_cell(copy(A, B), Some(span())).unwrap();
    b.add_cell(copy(B, A), Some(span())).unwrap();
    let err = b.finish().unwrap_err();
    assert_eq!(err.code, "E_LOOP");
    assert_eq!(err.span, Some(span()));
}

fn register(reset: Option<Reset>) -> CellKind {
    Dff {
        d: A,
        q: Y,
        clk: S,
        clk_edge: Edge::Posedge,
        reset,
        en: Some(B),
    }
}

#[test]
fn dff_controls_and_reset_values_are_checked() {
    let reset = Reset {
        kind: ResetKind::Async,
        rst: B,
        active: Polarity::Low,
        value: "10000001".into(),
    };
    let base = single(register(Some(reset.clone())), I, BIT, I).unwrap();
    assert!(base.validate().unwrap().is_empty());
    assert_eq!(
        base.module.cells[0].kind.inputs().collect::<Vec<_>>(),
        [A, S, B, B]
    );
    let kind = register(None);
    assert_eq!(single(kind.clone(), U, BIT, I).unwrap_err().code, "E_SIGN");
    assert_eq!(
        single(kind.clone(), BIT, BIT, U).unwrap_err().code,
        "E_WIDTH"
    );
    assert_eq!(single(kind.clone(), U, U, U).unwrap_err().code, "E_STATE");
    let mut bad = single(kind, U, BIT, U).unwrap();
    bad.module.signals[2].signed = true;
    invalid(&bad, "E_CLOCK");
    bad.module.signals[2].signed = false;
    bad.module.signals[2].width = 2;
    invalid(&bad, "E_CLOCK");
    for (r, code) in [
        (
            Reset {
                value: "0".into(),
                ..reset.clone()
            },
            "E_RESET",
        ),
        (
            Reset {
                value: "0000000Z".into(),
                ..reset.clone()
            },
            "E_RESET",
        ),
        (
            Reset {
                rst: A,
                ..reset.clone()
            },
            "E_RESET",
        ),
        (
            Reset {
                rst: SignalId(90),
                ..reset
            },
            "E_REF",
        ),
    ] {
        assert_eq!(single(register(Some(r)), U, BIT, U).unwrap_err().code, code);
    }
}

#[test]
fn derived_controls_and_sequential_feedback() {
    let mut b = WordBuilder::new("toggle");
    let clk = b.add_signal("clk", 1, false, None).unwrap();
    let rst = b.add_signal("rst", 1, false, None).unwrap();
    let derived = b.add_signal("derived", 1, false, None).unwrap();
    let d = b.add_signal("d", 1, false, None).unwrap();
    let q = b.add_signal("q", 1, false, None).unwrap();
    b.add_port("clk", Direction::Input, clk, None);
    b.add_port("rst", Direction::Input, rst, None);
    b.add_port("q", Direction::Output, q, None);
    let reset = Reset {
        kind: ResetKind::Sync,
        rst: derived,
        active: Polarity::High,
        value: "0".into(),
    };
    let ff = |clk, reset| Dff {
        d,
        q,
        clk,
        clk_edge: Edge::Negedge,
        reset,
        en: None,
    };
    b.add_cell(ff(clk, Some(reset.clone())), None).unwrap();
    let next = b
        .add_cell(
            Unary {
                op: UnaryOp::Not,
                a: q,
                y: d,
            },
            None,
        )
        .unwrap();
    let control = b.add_cell(copy(rst, derived), None).unwrap();
    let mut net = b.finish().unwrap();
    assert_eq!(net.validate().unwrap(), [next, control]);
    net.module.cells[0].kind = ff(
        clk,
        Some(Reset {
            kind: ResetKind::Async,
            ..reset
        }),
    );
    invalid(&net, "E_RESET");
    net.module.cells[0].kind = ff(derived, None);
    invalid(&net, "E_CLOCK");
    net.module.cells[0].kind = ff(q, None);
    invalid(&net, "E_CLOCK");
    net.module.cells[0].kind = ff(clk, None);
    net.module.cells[1].kind = copy(d, d);
    invalid(&net, "E_LOOP");
}

#[test]
fn deep_combinational_chains_are_iterative() {
    let mut b = WordBuilder::new("deep");
    let first = b.add_signal("input", 1, false, None).unwrap();
    b.add_port("input", Direction::Input, first, None);
    let mut prev = first;
    for i in 0..10000 {
        let y = b.add_signal(format!("s{i}"), 1, false, None).unwrap();
        b.add_cell(copy(prev, y), None).unwrap();
        prev = y;
    }
    let mut net = b.finish().unwrap();
    net.module.cells[0].kind = copy(prev, SignalId(1));
    invalid(&net, "E_LOOP");
}

#[test]
fn pruning_checks_observations_and_preserves_strict_public_validation() {
    let build = || {
        let mut b = WordBuilder::new("prune");
        for name in ["a", "floating", "sel", "y"] {
            b.add_signal(name, 1, false, None).unwrap();
        }
        b.add_port("a", Direction::Input, A, None);
        b.add_port("y", Direction::Output, Y, None);
        b.add_cell(
            Const {
                bits: "1".into(),
                y: S,
            },
            None,
        )
        .unwrap();
        b.add_cell(
            Mux {
                sel: S,
                t: A,
                f: B,
                y: Y,
            },
            None,
        )
        .unwrap();
        b
    };
    assert_eq!(build().finish().unwrap_err().code, "E_UNDRIVEN");
    assert_eq!(
        build().finish_pruning_dead_inputs([B]).unwrap_err().code,
        "E_UNDRIVEN"
    );
    let (mut net, removed) = build().finish_pruning_dead_inputs([Y]).unwrap();
    assert_eq!(removed.into_iter().collect::<Vec<_>>(), [B]);
    net.validate().unwrap();
    net.module.cells.pop();
    invalid(&net, "E_UNDRIVEN");
    let mut cycle = build();
    cycle.add_cell(copy(B, B), None).unwrap();
    assert_eq!(
        cycle.finish_pruning_dead_inputs([]).unwrap_err().code,
        "E_LOOP"
    );
    let mut conflict = build();
    conflict.add_cell(copy(A, S), None).unwrap();
    assert_eq!(
        conflict.finish_pruning_dead_inputs([]).unwrap_err().code,
        "E_MULTIDRIVER"
    );
    assert_eq!(
        WordBuilder::new("empty")
            .finish_pruning_dead_inputs([A])
            .unwrap_err()
            .code,
        "E_REF"
    );
}
