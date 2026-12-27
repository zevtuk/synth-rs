use rtl_ir::*;

fn fixture() -> (Design, InstanceId, SpanId, TypeId) {
    let mut d = Design::new().unwrap();
    let f = d.add_file("top.sv", b"reg q = 1;").unwrap();
    let s = d.add_span(f, 0, 10).unwrap();
    let top = d.add_instance(None, "top", "top", s).unwrap();
    let bit = d.add_packed(1, false, &[], s).unwrap();
    (d, top, s, bit)
}

fn port(
    d: &mut Design,
    owner: InstanceId,
    name: &str,
    ty: TypeId,
    direction: PortDirection,
    s: SpanId,
) -> SignalId {
    let signal = d
        .add_signal(owner, name, SignalKind::Net, ty, None, s)
        .unwrap();
    d.add_port(
        owner,
        Port {
            name: name.into(),
            direction,
            signal,
            span: s,
        },
    )
    .unwrap();
    signal
}

#[test]
fn specialized_children_preserve_order_bindings_and_drivers() {
    let (mut d, top, s, _) = fixture();
    let six = d.add_packed(6, false, &[], s).unwrap();
    let input = port(&mut d, top, "in", six, PortDirection::Input, s);
    let source = d.add_expr(six, ExprKind::Read(input), s).unwrap();
    use Conversion::*;
    for (name, width, into, out) in [
        ("small", 4, Truncate, ZeroExtend),
        ("wide", 8, ZeroExtend, Truncate),
    ] {
        let child = d.add_instance(Some(top), name, "echo", s).unwrap();
        let ty = d.add_packed(width, false, &[], s).unwrap();
        let a = port(&mut d, child, "a", ty, PortDirection::Input, s);
        let y = port(&mut d, child, "y", ty, PortDirection::Output, s);
        let value = d.add_expr(ty, ExprKind::Read(a), s).unwrap();
        let dst = d.add_lvalue(ty, Target::Signal(y), s).unwrap();
        d.add_continuous(
            child,
            Continuous {
                target: dst,
                value,
                span: s,
            },
        )
        .unwrap();
        let converted = d
            .convert(
                source,
                &[Step {
                    op: into,
                    result: ty,
                }],
                s,
            )
            .unwrap();
        let connect = |id, connection| Binding {
            child_port: id,
            connection,
            span: s,
        };
        assert_eq!(
            d.bind(top, connect(a, Connection::Input(source)))
                .unwrap_err()
                .code,
            "E_WIDTH"
        );
        d.bind(top, connect(a, Connection::Input(converted)))
            .unwrap();
        assert_eq!(
            d.bind(top, connect(a, Connection::Input(converted)))
                .unwrap_err()
                .code,
            "E_HIER"
        );
        assert_eq!(d.check_bindings().unwrap_err().code, "E_HIER");
        let output = port(&mut d, top, name, six, PortDirection::Output, s);
        let target = d.add_lvalue(six, Target::Signal(output), s).unwrap();
        let output_binding = |conversions| {
            connect(
                y,
                Connection::Output {
                    target,
                    conversions,
                },
            )
        };
        assert_eq!(
            d.bind(top, output_binding(vec![])).unwrap_err().code,
            "E_WIDTH"
        );
        let step = Step {
            op: out,
            result: six,
        };
        d.bind(top, output_binding(vec![step])).unwrap();
        let inst = d.instance(child).unwrap();
        assert_eq!(inst.parent, Some(top));
        assert_eq!(
            inst.ports.iter().map(|p| p.signal).collect::<Vec<_>>(),
            [a, y]
        );
        assert_eq!(inst.continuous[0].value, value);
        let bindings = &d.instance(top).unwrap().bindings;
        let Connection::Output { conversions, .. } = &bindings.last().unwrap().connection else {
            panic!()
        };
        assert_eq!(conversions, &[step]);
        d.check_bindings().unwrap();
    }
    let root = d.instance(d.top().unwrap()).unwrap();
    assert_eq!(root.children.len(), 2);
    assert_eq!(root.bindings.len(), 4);
    assert!(root.continuous.is_empty());
    let children = root
        .children
        .iter()
        .map(|&id| d.instance(id).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(children[0].module_name, children[1].module_name);
    assert_ne!(children[0].signals, children[1].signals);
    let published = d.finish().unwrap();
    assert_eq!(published.top(), top);
    let dump = published.dump();
    assert!(dump.contains("parent=i0"));
    assert!(dump.contains("-> ZeroExtend t1 ->"));
    assert!(dump.contains("-> Truncate t1 ->"));
    assert_eq!(dump.matches("  assign ").count(), 2);
}

#[test]
fn invalid_tree_edges_and_port_directions() {
    let (mut d, top, s, bit) = fixture();
    let child = d.add_instance(Some(top), "u", "leaf", s).unwrap();
    let grand = d.add_instance(Some(child), "u", "inner", s).unwrap();
    assert!(d.add_instance(None, "other", "other", s).is_err());
    assert!(d.add_instance(Some(top), "u", "dup", s).is_err());
    let pin = port(&mut d, grand, "in", bit, PortDirection::Input, s);
    let output = port(&mut d, grand, "out", bit, PortDirection::Output, s);
    let c = d.add_constant(bit, "0", s).unwrap();
    let zero = d.add_expr(bit, ExprKind::Bits(c), s).unwrap();
    let bind = |child_port| Binding {
        child_port,
        connection: Connection::Input(zero),
        span: s,
    };
    assert!(d.bind(top, bind(pin)).is_err());
    assert!(d.bind(child, bind(output)).is_err());
    let lhs = d.add_lvalue(bit, Target::Signal(pin), s).unwrap();
    assert_eq!(
        d.add_continuous(
            grand,
            Continuous {
                target: lhs,
                value: zero,
                span: s
            }
        )
        .unwrap_err()
        .code,
        "E_MULTIDRIVER"
    );
    let (other, foreign, _, _) = fixture();
    assert_eq!(d.instance(foreign).unwrap_err().code, "E_REF");
    assert_eq!(other.instance(top).unwrap_err().code, "E_REF");
}

#[test]
fn hidden_nonlocal_reads_writes_and_indices_fail() {
    let (mut d, top, s, bit) = fixture();
    let child = d.add_instance(Some(top), "u", "leaf", s).unwrap();
    let a = d
        .add_signal(child, "a", SignalKind::Variable, bit, None, s)
        .unwrap();
    let b = d
        .add_signal(top, "b", SignalKind::Variable, bit, None, s)
        .unwrap();
    let x = d.add_expr(bit, ExprKind::Read(a), s).unwrap();
    let y = d.add_expr(bit, ExprKind::Read(b), s).unwrap();
    let nested = d
        .add_expr(bit, ExprKind::Unary(UnaryOp::Not, x), s)
        .unwrap();
    assert_eq!(
        d.add_expr(bit, ExprKind::Binary(BinaryOp::And, nested, y), s)
            .unwrap_err()
            .code,
        "E_HIER"
    );
    let lhs = d.add_lvalue(bit, Target::Signal(b), s).unwrap();
    let rhs = d.add_lvalue(bit, Target::Signal(a), s).unwrap();
    assert_eq!(d.check_assignment(lhs, nested).unwrap_err().code, "E_HIER");
    let two = d.add_packed(2, false, &[], s).unwrap();
    assert_eq!(
        d.add_lvalue(two, Target::Concat(vec![lhs, rhs]), s)
            .unwrap_err()
            .code,
        "E_HIER"
    );
    let array_ty = d.add_array(bit, Range { left: 1, right: 0 }, s).unwrap();
    let array = d
        .add_signal(top, "mem", SignalKind::Variable, array_ty, None, s)
        .unwrap();
    assert_eq!(
        d.add_lvalue(bit, Target::Element { array, index: x }, s)
            .unwrap_err()
            .code,
        "E_HIER"
    );
    assert_eq!(
        d.add_expr(bit, ExprKind::Element { array, index: x }, s)
            .unwrap_err()
            .code,
        "E_HIER"
    );
}

#[test]
fn initializer_is_a_folded_constant_with_its_own_origin() {
    let (mut d, top, s, bit) = fixture();
    let f = d.add_file("init.sv", b"reg q = 1;").unwrap();
    let origin = d.add_span(f, 8, 9).unwrap();
    let c = d.add_constant(bit, "1", origin).unwrap();
    let one = d.add_expr(bit, ExprKind::Bits(c), origin).unwrap();
    let q = d
        .add_signal(top, "q", SignalKind::Variable, bit, Some(one), s)
        .unwrap();
    let init = d.signal(q).unwrap().initializer.unwrap();
    assert_eq!(d.expr(init).unwrap().span, origin);
    assert_eq!(d.signal(q).unwrap().span, s);
    assert!(d.instance(top).unwrap().continuous.is_empty());
    assert!(d.instance(top).unwrap().processes.is_empty());
    let read = d.add_expr(bit, ExprKind::Read(q), s).unwrap();
    assert!(d
        .add_signal(top, "r", SignalKind::Variable, bit, Some(read), s)
        .is_err());
    assert!(d
        .add_signal(top, "w", SignalKind::Net, bit, Some(one), s)
        .is_err());
    let wide = d.add_packed(2, false, &[], s).unwrap();
    let err = d
        .add_signal(top, "r", SignalKind::Variable, wide, Some(one), s)
        .unwrap_err();
    assert_eq!(err.span.as_ref(), Some(d.span(origin).unwrap()));
    let frozen = d.finish().unwrap();
    assert_eq!(frozen.design().expr(init).unwrap().span, origin);
    assert!(frozen.dump().contains("init=%0"));
}

#[test]
fn late_input_cannot_hide_an_existing_driver() {
    let (mut d, owner, span, ty) = fixture();
    let signal = d
        .add_signal(owner, "y", SignalKind::Net, ty, None, span)
        .unwrap();
    let target = d.add_lvalue(ty, Target::Signal(signal), span).unwrap();
    let c = d.add_constant(ty, "1", span).unwrap();
    let value = d.add_expr(ty, ExprKind::Bits(c), span).unwrap();
    d.add_continuous(
        owner,
        Continuous {
            target,
            value,
            span,
        },
    )
    .unwrap();
    let pin = |direction| Port {
        name: "y".into(),
        signal,
        direction,
        span,
    };
    assert_eq!(
        d.add_port(owner, pin(PortDirection::Input))
            .unwrap_err()
            .code,
        "E_MULTIDRIVER"
    );
    d.add_port(owner, pin(PortDirection::Output)).unwrap();
}
