use rtl_ir::*;

fn accumulator() -> Result<ValidatedDesign, IrError> {
    let mut d = Design::new()?;
    let source = include_bytes!("../../../benchmarks/r0/accumulator.sv");
    let file = d.add_file("accumulator.sv", source)?;
    let span = d.add_span(file, 0, source.len() as u64)?;
    let owner = d.add_instance(None, "accumulator", "accumulator", span)?;
    let bit = d.add_packed(1, false, &[], span)?;
    let byte = d.add_packed(8, false, &[Range { left: 7, right: 0 }], span)?;
    let wide = d.add_packed(9, false, &[Range { left: 8, right: 0 }], span)?;
    let mut port = |name: &str, ty, direction| {
        let kind = if direction == PortDirection::Input {
            SignalKind::Net
        } else {
            SignalKind::Variable
        };
        let signal = d.add_signal(owner, name, kind, ty, None, span)?;
        d.add_port(
            owner,
            Port {
                name: name.into(),
                direction,
                signal,
                span,
            },
        )?;
        Ok::<_, IrError>(signal)
    };
    use PortDirection::*;
    let clk = port("clk", bit, Input)?;
    let rst = port("rst_n", bit, Input)?;
    let en = port("en", bit, Input)?;
    let a = port("a", byte, Input)?;
    let b = port("b", byte, Input)?;
    let q = port("q", wide, Output)?;
    let mut extend = |id| {
        let read = d.add_expr(byte, ExprKind::Read(id), span)?;
        d.convert(
            read,
            &[Step {
                op: Conversion::ZeroExtend,
                result: wide,
            }],
            span,
        )
    };
    let left = extend(a)?;
    let right = extend(b)?;
    let sum = d.add_expr(wide, ExprKind::Binary(BinaryOp::Add, left, right), span)?;
    let reset = d.add_expr(bit, ExprKind::Read(rst), span)?;
    let clear = d.add_expr(bit, ExprKind::Unary(UnaryOp::LogicalNot, reset), span)?;
    let enable = d.add_expr(bit, ExprKind::Read(en), span)?;
    let c = d.add_constant(wide, "000000000", span)?;
    let zero = d.add_expr(wide, ExprKind::Bits(c), span)?;
    let target = d.add_lvalue(wide, Target::Signal(q), span)?;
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
    };
    let clear_q = assign(zero)?;
    let set_q = assign(sum)?;
    let load = d.add_stmt(
        owner,
        StmtKind::If {
            test: enable,
            then_stmt: set_q,
            otherwise: None,
        },
        span,
    )?;
    let body = d.add_stmt(
        owner,
        StmtKind::If {
            test: clear,
            then_stmt: clear_q,
            otherwise: Some(load),
        },
        span,
    )?;
    let events = vec![
        Event {
            edge: Edge::Posedge,
            signal: clk,
            span,
        },
        Event {
            edge: Edge::Negedge,
            signal: rst,
            span,
        },
    ];
    d.add_process(Process {
        owner,
        kind: ProcessKind::AlwaysFF,
        events,
        body,
        span,
    })?;
    d.finish()
}

#[test]
fn stable_dump() {
    let first = accumulator().unwrap();
    let second = accumulator().unwrap();
    assert_ne!(first.top(), second.top());
    assert_eq!(first.dump(), second.dump());
    assert_eq!(first.dump(), include_str!("golden/accumulator.rtl"));
}

#[test]
fn snapshot_does_not_authorize_later_changes() {
    let mut d = Design::new().unwrap();
    assert_eq!(d.validate().unwrap_err().code, "E_HIER");
    let file = d.add_file("m.sv", b"").unwrap();
    let s = d.add_span(file, 0, 0).unwrap();
    let m = d.add_instance(None, "m", "m", s).unwrap();
    d.validate().unwrap();
    d.add_stmt(m, StmtKind::Empty, s).unwrap();
    assert_eq!(d.finish().err().unwrap().code, "E_STATE");
}
