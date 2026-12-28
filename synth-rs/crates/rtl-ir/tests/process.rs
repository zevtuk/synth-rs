use rtl_ir::*;

fn fixture() -> (Design, InstanceId, SpanId, LvalueId, ExprId, ExprId) {
    let mut d = Design::new().unwrap();
    let f = d.add_file("test.sv", b"q").unwrap();
    let s = d.add_span(f, 0, 1).unwrap();
    let top = d.add_instance(None, "m", "m", s).unwrap();
    let bit = d.add_packed(1, false, &[], s).unwrap();
    let q = d
        .add_signal(top, "q", SignalKind::Variable, bit, None, s)
        .unwrap();
    let lhs = d.add_lvalue(bit, Target::Signal(q), s).unwrap();
    let mut literal = |bits| {
        let c = d.add_constant(bit, bits, s).unwrap();
        d.add_expr(bit, ExprKind::Bits(c), s).unwrap()
    };
    let zero = literal("0");
    let one = literal("1");
    (d, top, s, lhs, zero, one)
}

#[test]
fn case_priority_and_missing_branches_are_preserved() {
    let (mut d, owner, span, target, zero, one) = fixture();
    let bit = d.expr(one).unwrap().ty;
    let sel = d
        .add_signal(owner, "sel", SignalKind::Net, bit, None, span)
        .unwrap();
    let selector = d.add_expr(bit, ExprKind::Read(sel), span).unwrap();
    let mut assign = |value| {
        d.add_stmt(
            owner,
            StmtKind::Assign {
                kind: AssignmentKind::Blocking,
                target,
                value,
            },
            span,
        )
        .unwrap()
    };
    let initial = assign(one);
    let first = assign(zero);
    let second = assign(one);
    let branch = d
        .add_stmt(
            owner,
            StmtKind::If {
                test: selector,
                then_stmt: first,
                otherwise: None,
            },
            span,
        )
        .unwrap();
    let arms = vec![
        Arm {
            patterns: vec![one, zero],
            body: branch,
            span,
        },
        Arm {
            patterns: vec![one],
            body: second,
            span,
        },
    ];
    let case = d
        .add_stmt(
            owner,
            StmtKind::Case {
                selector,
                arms,
                default: None,
            },
            span,
        )
        .unwrap();
    let body = d
        .add_stmt(owner, StmtKind::Block(vec![initial, case]), span)
        .unwrap();
    let id = d
        .add_process(Process {
            owner,
            kind: ProcessKind::AlwaysComb,
            events: vec![],
            body,
            span,
        })
        .unwrap();
    assert_eq!(d.instance(owner).unwrap().processes, [id]);
    assert_eq!(d.process(id).unwrap().body, body);
    let StmtKind::Block(items) = &d.stmt(body).unwrap().kind else {
        panic!()
    };
    assert_eq!(items, &[initial, case]);
    let StmtKind::Case { arms, default, .. } = &d.stmt(case).unwrap().kind else {
        panic!()
    };
    assert!(default.is_none());
    assert_eq!(arms[0].patterns, [one, zero]);
    assert_eq!(arms[1].body, second);
    assert!(
        matches!(d.stmt(arms[0].body).unwrap().kind,StmtKind::If{otherwise:None,then_stmt,..} if then_stmt==first)
    );
    let dump = d.finish().unwrap().dump();
    assert!(dump.contains("case %2 [%1, %0] -> b3 [%1] -> b2"));
    assert!(!dump.contains(" default ->"));
    assert!(!dump.contains(" else "));
}

#[test]
fn asynchronous_events_and_scheduled_writes_keep_source_order() {
    for reverse in [false, true] {
        let (mut d, owner, span, target, zero, one) = fixture();
        let bit = d.expr(one).unwrap().ty;
        let clk = d
            .add_signal(owner, "clk", SignalKind::Net, bit, None, span)
            .unwrap();
        let rst = d
            .add_signal(owner, "rst_n", SignalKind::Net, bit, None, span)
            .unwrap();
        let read = d.add_expr(bit, ExprKind::Read(rst), span).unwrap();
        let test = d
            .add_expr(bit, ExprKind::Unary(UnaryOp::LogicalNot, read), span)
            .unwrap();
        let mut assign = |value| {
            d.add_stmt(
                owner,
                StmtKind::Assign {
                    kind: AssignmentKind::Nonblocking,
                    target,
                    value,
                },
                span,
            )
            .unwrap()
        };
        let clear = assign(zero);
        let a = assign(zero);
        let b = assign(one);
        let updates = d
            .add_stmt(owner, StmtKind::Block(vec![a, b]), span)
            .unwrap();
        let body = d
            .add_stmt(
                owner,
                StmtKind::If {
                    test,
                    then_stmt: clear,
                    otherwise: Some(updates),
                },
                span,
            )
            .unwrap();
        let mut events = vec![
            Event {
                signal: clk,
                edge: Edge::Posedge,
                span,
            },
            Event {
                signal: rst,
                edge: Edge::Negedge,
                span,
            },
        ];
        if reverse {
            events.reverse();
        }
        let id = d
            .add_process(Process {
                owner,
                kind: ProcessKind::AlwaysFF,
                events: events.clone(),
                body,
                span,
            })
            .unwrap();
        assert_eq!(d.process(id).unwrap().events, events);
        assert!(matches!(&d.stmt(updates).unwrap().kind,StmtKind::Block(v) if v==&[a,b]));
        assert!(
            matches!(d.stmt(b).unwrap().kind,StmtKind::Assign{kind:AssignmentKind::Nonblocking,value,..} if value==one)
        );
    }
}

#[test]
fn rejected_parents_leave_children_reusable() {
    let (mut d, owner, span, target, zero, _) = fixture();
    let leaf = d
        .add_stmt(
            owner,
            StmtKind::Assign {
                kind: AssignmentKind::Blocking,
                target,
                value: zero,
            },
            span,
        )
        .unwrap();
    assert!(d
        .add_stmt(owner, StmtKind::Block(vec![leaf, leaf]), span)
        .is_err());
    let body = d
        .add_stmt(owner, StmtKind::Block(vec![leaf]), span)
        .unwrap();
    assert!(d
        .add_stmt(owner, StmtKind::Block(vec![leaf]), span)
        .is_err());
    let clk = d
        .add_signal(
            owner,
            "clk",
            SignalKind::Net,
            d.expr(zero).unwrap().ty,
            None,
            span,
        )
        .unwrap();
    let event = Event {
        signal: clk,
        edge: Edge::Posedge,
        span,
    };
    let process = |kind, events| Process {
        owner,
        kind,
        events,
        body,
        span,
    };
    use ProcessKind::*;
    assert_eq!(
        d.add_process(process(EdgeAlways, vec![])).unwrap_err().code,
        "E_CLOCK"
    );
    assert_eq!(
        d.add_process(process(Wildcard, vec![event]))
            .unwrap_err()
            .code,
        "E_CLOCK"
    );
    assert_eq!(
        d.add_process(process(EdgeAlways, vec![event]))
            .unwrap_err()
            .code,
        "E_STATE"
    );
    d.add_process(process(AlwaysComb, vec![])).unwrap();
    assert!(d.add_process(process(AlwaysComb, vec![])).is_err());
    assert_eq!(d.instance(owner).unwrap().processes.len(), 1);
}

#[test]
fn guards_patterns_events_and_owners_are_checked() {
    let (mut d, owner, span, target, zero, _) = fixture();
    let bit = d.expr(zero).unwrap().ty;
    let wide = d.add_packed(2, false, &[], span).unwrap();
    let x = d
        .add_signal(owner, "x", SignalKind::Net, wide, None, span)
        .unwrap();
    let read = d.add_expr(wide, ExprKind::Read(x), span).unwrap();
    let z = d.add_constant(wide, "00", span).unwrap();
    let zz = d.add_expr(wide, ExprKind::Bits(z), span).unwrap();
    let leaf = d.add_stmt(owner, StmtKind::Empty, span).unwrap();
    assert!(d
        .add_stmt(
            owner,
            StmtKind::If {
                test: read,
                then_stmt: leaf,
                otherwise: None
            },
            span
        )
        .is_err());
    for patterns in [vec![], vec![zero], vec![read]] {
        let arms = vec![Arm {
            patterns,
            body: leaf,
            span,
        }];
        assert!(d
            .add_stmt(
                owner,
                StmtKind::Case {
                    selector: read,
                    arms,
                    default: None
                },
                span
            )
            .is_err());
    }
    let body = d
        .add_stmt(
            owner,
            StmtKind::Case {
                selector: read,
                arms: vec![Arm {
                    patterns: vec![zz],
                    body: leaf,
                    span,
                }],
                default: None,
            },
            span,
        )
        .unwrap();
    let child = d.add_instance(Some(owner), "u", "child", span).unwrap();
    assert!(d
        .add_stmt(child, StmtKind::Block(vec![body]), span)
        .is_err());
    let clk = d
        .add_signal(child, "clk", SignalKind::Net, bit, None, span)
        .unwrap();
    for signal in [x, clk] {
        let events = vec![Event {
            edge: Edge::Posedge,
            signal,
            span,
        }];
        assert!(d
            .add_process(Process {
                owner,
                kind: ProcessKind::AlwaysFF,
                events,
                body,
                span
            })
            .is_err());
    }
    let body = d
        .add_stmt(
            owner,
            StmtKind::Assign {
                kind: AssignmentKind::Nonblocking,
                target,
                value: zero,
            },
            span,
        )
        .unwrap();
    assert!(d
        .add_process(Process {
            owner,
            kind: ProcessKind::Wildcard,
            events: vec![],
            body,
            span
        })
        .is_err());
}

#[test]
fn return_requires_a_call_and_calls_cannot_mutate_state() {
    let (mut d, owner, span, target, value, _) = fixture();
    let process = |body| Process {
        owner,
        kind: ProcessKind::AlwaysComb,
        body,
        events: vec![],
        span,
    };
    let exit = d.add_stmt(owner, StmtKind::Return, span).unwrap();
    let block = d
        .add_stmt(owner, StmtKind::Block(vec![exit]), span)
        .unwrap();
    assert_eq!(d.add_process(process(block)).unwrap_err().code, "E_STATE");
    let call = d.add_stmt(owner, StmtKind::Call(block), span).unwrap();
    let write = d
        .add_stmt(
            owner,
            StmtKind::Assign {
                target,
                value,
                kind: AssignmentKind::Blocking,
            },
            span,
        )
        .unwrap();
    assert_eq!(
        d.add_stmt(owner, StmtKind::Call(write), span)
            .unwrap_err()
            .code,
        "E_UNSUPPORTED"
    );
    let root = d
        .add_stmt(owner, StmtKind::Block(vec![call, write]), span)
        .unwrap();
    d.add_process(process(root)).unwrap();
    d.finish().unwrap();
}
