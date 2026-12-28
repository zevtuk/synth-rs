//! Corrupt private tables to exercise publication independently of public checks.
use crate::*;

fn fixture() -> (
    Design,
    InstanceId,
    SpanId,
    TypeId,
    SignalId,
    ExprId,
    LvalueId,
) {
    let mut d = Design::new().unwrap();
    let f = d.add_file("bad.sv", b"x").unwrap();
    let s = d.add_span(f, 0, 1).unwrap();
    let top = d.add_instance(None, "top", "top", s).unwrap();
    let bit = d.add_packed(1, false, &[], s).unwrap();
    let a = d
        .add_signal(top, "a", SignalKind::Variable, bit, None, s)
        .unwrap();
    let x = d.add_expr(bit, ExprKind::Read(a), s).unwrap();
    let y = d.add_lvalue(bit, Target::Signal(a), s).unwrap();
    (d, top, s, bit, a, x, y)
}

fn reject(d: Design, code: &str) {
    let first = d.validate().unwrap_err();
    assert_eq!(first.code, code, "{first}");
    assert!(first.span.is_some(), "{first}");
    assert_eq!(d.finish().err().unwrap(), first);
}

#[test]
fn expr_cycle() {
    let (mut d, _, _, _, _, x, _) = fixture();
    d.expressions[0].kind = ExprKind::Unary(UnaryOp::Not, x);
    reject(d, "E_REF");
}

#[test]
fn dangling_id() {
    let (mut d, _, _, _, mut a, _, _) = fixture();
    a.0.index = u32::MAX;
    d.expressions[0].kind = ExprKind::Read(a);
    reject(d, "E_REF");
}

#[test]
fn orphan_instance() {
    let (mut d, top, s, ..) = fixture();
    d.add_instance(Some(top), "child", "leaf", s).unwrap();
    d.instances[0].children.clear();
    reject(d, "E_HIER");
}

#[test]
fn nonlocal_read() {
    let (mut d, top, s, bit, _, x, y) = fixture();
    let child = d.add_instance(Some(top), "child", "leaf", s).unwrap();
    let pin = d
        .add_signal(child, "pin", SignalKind::Net, bit, None, s)
        .unwrap();
    let foreign = d.add_expr(bit, ExprKind::Read(pin), s).unwrap();
    d.add_continuous(
        top,
        Continuous {
            target: y,
            value: x,
            span: s,
        },
    )
    .unwrap();
    d.instances[0].continuous[0].value = foreign;
    reject(d, "E_HIER");
}

#[test]
fn duplicate_binding() {
    let (mut d, top, s, bit, _, x, _) = fixture();
    let child = d.add_instance(Some(top), "child", "leaf", s).unwrap();
    let pin = d
        .add_signal(child, "pin", SignalKind::Net, bit, None, s)
        .unwrap();
    d.add_port(
        child,
        Port {
            name: "pin".into(),
            signal: pin,
            direction: PortDirection::Input,
            span: s,
        },
    )
    .unwrap();
    let b = Binding {
        child_port: pin,
        connection: Connection::Input(x),
        span: s,
    };
    d.bind(top, b.clone()).unwrap();
    d.validate().unwrap();
    d.instances[0].bindings.push(b);
    reject(d, "E_HIER");
}

#[test]
fn mistyped_assignment() {
    let (mut d, top, s, _, _, x, y) = fixture();
    let wide = d.add_packed(2, false, &[], s).unwrap();
    let value = d.add_expr(wide, ExprKind::Concat(vec![x, x]), s).unwrap();
    d.add_continuous(
        top,
        Continuous {
            target: y,
            value: x,
            span: s,
        },
    )
    .unwrap();
    d.instances[0].continuous[0].value = value;
    reject(d, "E_WIDTH");
}

#[test]
fn invalid_step() {
    let (mut d, _, s, _, _, x, _) = fixture();
    let wide = d.add_packed(2, false, &[], s).unwrap();
    d.convert(
        x,
        &[Step {
            op: Conversion::ZeroExtend,
            result: wide,
        }],
        s,
    )
    .unwrap();
    let ExprKind::Convert(step, _) = &mut d.expressions[1].kind else {
        panic!()
    };
    step.op = Conversion::SignExtend;
    reject(d, "E_SIGN");
}

#[test]
fn shared_stmt() {
    let (mut d, owner, span, ..) = fixture();
    let leaf = d.add_stmt(owner, StmtKind::Empty, span).unwrap();
    let body = d
        .add_stmt(owner, StmtKind::Block(vec![leaf]), span)
        .unwrap();
    d.add_process(Process {
        owner,
        kind: ProcessKind::AlwaysComb,
        events: vec![],
        body,
        span,
    })
    .unwrap();
    d.validate().unwrap();
    d.statements[1].kind = StmtKind::Block(vec![leaf, leaf]);
    reject(d, "E_STATE");
}

#[test]
fn corrupted_location_precedes_bad_ownership() {
    let (mut d, ..) = fixture();
    d.spans[0].1.column = 2;
    d.instances[0].signals.clear();
    reject(d, "E_SPAN");
}

#[test]
fn stale_index_bounds() {
    let (mut d, ..) = fixture();
    d.expressions[0].bounds = Some((0, 0));
    reject(d, "E_INTERNAL");
}

#[test]
fn dangling_process_list() {
    let (mut d, owner, span, ..) = fixture();
    let body = d.add_stmt(owner, StmtKind::Empty, span).unwrap();
    d.add_process(Process {
        owner,
        kind: ProcessKind::AlwaysComb,
        events: vec![],
        body,
        span,
    })
    .unwrap();
    d.instances[0].processes.clear();
    reject(d, "E_HIER");
}

#[test]
fn dangling_initializer_reports_declaration_and_owner() {
    let (mut d, _, span, _, _, mut id, _) = fixture();
    id.0.index = u32::MAX;
    d.signals[0].initializer = Some(id);
    let err = d.validate().unwrap_err();
    assert_eq!(err.span.as_ref(), Some(d.span(span).unwrap()));
    assert_eq!(err.notes, ["in instance top of top"]);
    reject(d, "E_REF");
}

#[test]
fn stale_statement_attachment_reports_origin() {
    let (mut d, owner, span, ..) = fixture();
    let body = d.add_stmt(owner, StmtKind::Empty, span).unwrap();
    d.add_process(Process {
        owner,
        kind: ProcessKind::AlwaysComb,
        events: vec![],
        body,
        span,
    })
    .unwrap();
    d.statements[0].attached = false;
    assert_eq!(d.validate().unwrap_err().notes, ["in instance top of top"]);
    reject(d, "E_INTERNAL");
}
