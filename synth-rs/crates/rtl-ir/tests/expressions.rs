use rtl_ir::{BinaryOp::*, CompareOp, Conversion::*, ExprKind::*, *};

fn design() -> (Design, SpanId) {
    let mut d = Design::new().unwrap();
    let f = d.add_file("ops.sv", b"a+b").unwrap();
    let s = d.add_span(f, 0, 3).unwrap();
    d.add_instance(None, "top", "top", s).unwrap();
    (d, s)
}

fn signal(d: &mut Design, ty: TypeId, span: SpanId) -> SignalId {
    let top = d.top().unwrap();
    let name = format!("s{}", d.instance(top).unwrap().signals.len());
    d.add_signal(top, &name, SignalKind::Variable, ty, None, span)
        .unwrap()
}

fn read(d: &mut Design, ty: TypeId, s: SpanId) -> ExprId {
    let sig = signal(d, ty, s);
    d.add_expr(ty, Read(sig), s).unwrap()
}

fn bits(d: &mut Design, ty: TypeId, value: &str, s: SpanId) -> ExprId {
    let id = d.add_constant(ty, value, s).unwrap();
    d.add_expr(ty, Bits(id), s).unwrap()
}

fn step(op: Conversion, result: TypeId) -> Step {
    Step { op, result }
}

// Independent small-vector oracle for the sizing examples. Mask after each
// operation so a carry discarded inside the graph cannot be recovered later.
fn eval(d: &Design, id: ExprId) -> u64 {
    let node = d.expr(id).unwrap();
    let width = |ty| match d.ty(ty).unwrap() {
        Type::Packed(p) => p.width(),
        _ => panic!(),
    };
    let raw = match node.kind {
        Bits(c) => u64::from_str_radix(d.constant(c).unwrap().bits(), 2).unwrap(),
        Convert(step, x) => {
            let a = eval(d, x);
            let n = width(d.expr(x).unwrap().ty);
            if step.op == SignExtend && a & (1 << (n - 1)) != 0 {
                a | (u64::MAX << n)
            } else {
                a
            }
        }
        Binary(Add, a, b) => eval(d, a) + eval(d, b),
        _ => panic!("unexpected sizing example"),
    };
    raw & ((1 << width(node.ty)) - 1)
}

#[test]
fn carry_depends_on_extension_order() {
    let (mut d, s) = design();
    let byte = d.add_packed(8, false, &[], s).unwrap();
    let wide = d.add_packed(9, false, &[], s).unwrap();
    let a = bits(&mut d, byte, "11111111", s);
    let b = bits(&mut d, byte, "00000001", s);
    let ext = [step(ZeroExtend, wide)];
    let narrow = d.add_expr(byte, Binary(Add, a, b), s).unwrap();
    assert_eq!(eval(&d, narrow), 0);
    assert_eq!(
        d.add_expr(wide, Binary(Add, a, b), s).unwrap_err().code,
        "E_WIDTH"
    );
    let late = d.convert(narrow, &ext, s).unwrap();
    let x = d.convert(a, &ext, s).unwrap();
    let y = d.convert(b, &ext, s).unwrap();
    let sum = d.add_expr(wide, Binary(Add, x, y), s).unwrap();
    assert_eq!(eval(&d, sum), 256);
    assert_eq!(eval(&d, late), 0);
}

#[test]
fn signed_truncate() {
    let (mut d, s) = design();
    let i8 = d.add_packed(8, true, &[], s).unwrap();
    let i4 = d.add_packed(4, true, &[], s).unwrap();
    let u4 = d.add_packed(4, false, &[], s).unwrap();
    let x = bits(&mut d, i8, "00001101", s);
    let low = d.convert(x, &[step(Truncate, i4)], s).unwrap();
    let restored = d.convert(low, &[step(SignExtend, i8)], s).unwrap();
    assert_eq!(eval(&d, restored), 0xfd);
    let unsigned = d
        .convert(x, &[step(Truncate, i4), step(Reinterpret, u4)], s)
        .unwrap();
    assert_eq!(eval(&d, unsigned), 13);
    assert_eq!(d.convert(unsigned, &[], s).unwrap(), unsigned);
    for (steps, code) in [
        (vec![step(Truncate, u4)], "E_SIGN"),
        (vec![step(Reinterpret, i4)], "E_WIDTH"),
        (vec![step(Truncate, i4), step(ZeroExtend, i8)], "E_SIGN"),
        (vec![step(SignExtend, i8)], "E_WIDTH"),
        (vec![step(Truncate, i4), step(Truncate, i4)], "E_WIDTH"),
    ] {
        let err = d.convert(x, &steps, s).unwrap_err();
        assert_eq!(err.code, code);
        assert_eq!(err.span.as_ref(), Some(d.span(s).unwrap()));
    }
    assert!(d.add_expr(u4, Convert(step(Truncate, i4), x), s).is_err());
}

#[test]
fn compare_choice_and_shift_have_distinct_typing_rules() {
    let (mut d, s) = design();
    let bit = d.add_packed(1, false, &[], s).unwrap();
    let i8 = d.add_packed(8, true, &[], s).unwrap();
    let u8 = d.add_packed(8, false, &[], s).unwrap();
    let u3 = d.add_packed(3, false, &[], s).unwrap();
    let a = read(&mut d, i8, s);
    let b = read(&mut d, u8, s);
    let n = read(&mut d, u3, s);
    assert_eq!(
        d.add_expr(i8, Binary(Add, a, b), s).unwrap_err().code,
        "E_SIGN"
    );
    assert_eq!(
        d.add_expr(bit, Compare(CompareOp::Lt, a, b), s)
            .unwrap_err()
            .code,
        "E_SIGN"
    );
    let u = d.convert(a, &[step(Reinterpret, u8)], s).unwrap();
    let test = d.add_expr(bit, Compare(CompareOp::Lt, u, b), s).unwrap();
    d.add_expr(i8, Binary(ShrArith, a, n), s).unwrap();
    d.add_expr(u8, Binary(Shl, b, n), s).unwrap();
    assert!(d.add_expr(i8, Binary(ShrLogical, a, a), s).is_err());
    assert!(d.add_expr(u8, Binary(ShrArith, b, n), s).is_err());
    let truth = d.add_expr(bit, Unary(UnaryOp::RedOr, n), s).unwrap();
    d.add_expr(bit, Binary(And, test, truth), s).unwrap();
    assert!(d.add_expr(u3, Unary(UnaryOp::LogicalNot, n), s).is_err());
    let mux = |test, when_true| Choose {
        test,
        when_true,
        when_false: b,
    };
    d.add_expr(u8, mux(test, u), s).unwrap();
    assert!(d.add_expr(u8, mux(n, u), s).is_err());
    assert!(d.add_expr(u8, mux(test, a), s).is_err());
}

#[test]
fn concatenated_writes_and_checked_slices() {
    let (mut d, s) = design();
    let bit = d.add_packed(1, false, &[], s).unwrap();
    let byte = d.add_packed(8, false, &[], s).unwrap();
    let wide = d.add_packed(9, false, &[], s).unwrap();
    let bus = signal(&mut d, wide, s);
    let dst = d.add_lvalue(wide, Target::Signal(bus), s).unwrap();
    let src = d.add_expr(wide, Read(bus), s).unwrap();
    let part = |offset, width| Target::Slice {
        base: dst,
        offset,
        width,
    };
    let carry = d.add_lvalue(bit, part(8, 1), s).unwrap();
    let sum = d.add_lvalue(byte, part(0, 8), s).unwrap();
    let lhs = d
        .add_lvalue(wide, Target::Concat(vec![carry, sum]), s)
        .unwrap();
    let Target::Concat(parts) = &d.lvalue(lhs).unwrap().kind else {
        panic!()
    };
    assert_eq!(parts, &[carry, sum]);
    let high = d
        .add_expr(
            bit,
            Slice {
                base: src,
                offset: 8,
                width: 1,
            },
            s,
        )
        .unwrap();
    let low = d
        .add_expr(
            byte,
            Slice {
                base: src,
                offset: 0,
                width: 8,
            },
            s,
        )
        .unwrap();
    let rhs = d.add_expr(wide, Concat(vec![high, low]), s).unwrap();
    d.check_assignment(lhs, rhs).unwrap();
    assert!(d.check_assignment(lhs, low).is_err());
    assert!(d.add_lvalue(byte, part(2, 8), s).is_err());
    assert!(d.add_lvalue(bit, Target::Concat(vec![]), s).is_err());
    assert!(d
        .add_expr(
            bit,
            Slice {
                base: src,
                offset: u32::MAX,
                width: 1
            },
            s
        )
        .is_err());
    assert!(d.add_expr(bit, Concat(vec![]), s).is_err());
}

#[test]
fn select_stride() {
    let (mut d, s) = design();
    let range = Range { left: 0, right: 7 };
    let packed = d
        .add_packed(24, false, &[range, Range { left: 2, right: 0 }], s)
        .unwrap();
    let u2 = d.add_packed(2, false, &[], s).unwrap();
    let u3 = d.add_packed(3, false, &[], s).unwrap();
    let u6 = d.add_packed(6, false, &[], s).unwrap();
    let base = read(&mut d, packed, s);
    let index = read(&mut d, u2, s);
    let layout = Layout {
        range,
        stride: 3,
        width: 6,
        direction: Direction::Plus,
    };
    let select = |index, layout| Select {
        base,
        index,
        layout,
    };
    d.add_expr(u6, select(index, layout), s).unwrap();
    assert_eq!(layout.offset(0).unwrap(), 18);
    assert_eq!(layout.offset(3).unwrap(), 9);
    assert!(layout.offset(7).is_err());
    let minus = Layout {
        direction: Direction::Minus,
        ..layout
    };
    assert_eq!(minus.offset(4).unwrap(), 9);
    let unsafe_index = read(&mut d, u3, s);
    for bad in [
        minus,
        Layout {
            stride: 2,
            ..layout
        },
        Layout {
            range: Range { left: 7, right: 0 },
            ..layout
        },
    ] {
        assert_eq!(
            d.add_expr(u6, select(index, bad), s).unwrap_err().code,
            "E_WIDTH"
        );
    }
    assert!(d.add_expr(u6, select(unsafe_index, layout), s).is_err());
    let widened = d.convert(index, &[step(ZeroExtend, u3)], s).unwrap();
    let one = bits(&mut d, u3, "001", s);
    let safe = d.add_expr(u3, Binary(Add, widened, one), s).unwrap();
    d.add_expr(u6, select(safe, minus), s).unwrap();
    let wraps = d.add_expr(u3, Binary(Add, unsafe_index, one), s).unwrap();
    assert!(d.add_expr(u6, select(wraps, minus), s).is_err());
}

#[test]
fn array_reads_and_writes_require_proven_indices() {
    let (mut d, s) = design();
    let byte = d.add_packed(8, false, &[], s).unwrap();
    let signed = d.add_packed(2, true, &[], s).unwrap();
    let array_ty = d.add_array(byte, Range { left: -2, right: 1 }, s).unwrap();
    let array = signal(&mut d, array_ty, s);
    let idx = read(&mut d, signed, s);
    let x = d.add_expr(byte, Element { array, index: idx }, s).unwrap();
    let y = d
        .add_lvalue(byte, Target::Element { array, index: idx }, s)
        .unwrap();
    d.check_assignment(y, x).unwrap();
    let negative = bits(&mut d, signed, "10", s);
    d.add_expr(
        byte,
        Element {
            array,
            index: negative,
        },
        s,
    )
    .unwrap();
    let u2 = d.add_packed(2, false, &[], s).unwrap();
    let bad = d.convert(idx, &[step(Reinterpret, u2)], s).unwrap();
    assert!(d.add_expr(byte, Element { array, index: bad }, s).is_err());
    assert!(d
        .add_lvalue(byte, Target::Element { array, index: bad }, s)
        .is_err());
    assert!(d.add_expr(byte, Read(array), s).is_err());
    assert!(d.add_lvalue(byte, Target::Signal(array), s).is_err());
}

#[test]
fn foreign_operands_are_rejected_even_at_matching_slots() {
    let pair = || {
        let (mut d, s) = design();
        let ty = d.add_packed(1, false, &[], s).unwrap();
        let sig = signal(&mut d, ty, s);
        let expr = d.add_expr(ty, Read(sig), s).unwrap();
        let dst = d.add_lvalue(ty, Target::Signal(sig), s).unwrap();
        (d, s, ty, sig, expr, dst)
    };
    let (mut d, s, t, _, e, l) = pair();
    let (_, _, _, sig, foreign, other) = pair();
    assert_eq!(d.add_expr(t, Read(sig), s).unwrap_err().code, "E_REF");
    assert_eq!(
        d.add_expr(t, Binary(And, e, foreign), s).unwrap_err().code,
        "E_REF"
    );
    assert_eq!(d.check_assignment(other, e).unwrap_err().code, "E_REF");
    assert_eq!(d.check_assignment(l, foreign).unwrap_err().code, "E_REF");
}

#[test]
fn write_offsets_and_overlapping_destinations() {
    let (mut d, s) = design();
    let u2 = d.add_packed(2, false, &[], s).unwrap();
    let u4 = d.add_packed(4, false, &[], s).unwrap();
    let u8 = d.add_packed(8, false, &[], s).unwrap();
    let a = signal(&mut d, u4, s);
    let b = signal(&mut d, u4, s);
    let x = d.add_lvalue(u4, Target::Signal(a), s).unwrap();
    let y = d.add_lvalue(u4, Target::Signal(b), s).unwrap();
    let xy = d.add_lvalue(u8, Target::Concat(vec![x, y]), s).unwrap();
    let middle = d
        .add_lvalue(
            u2,
            Target::Slice {
                base: xy,
                offset: 3,
                width: 2,
            },
            s,
        )
        .unwrap();
    assert_eq!(
        d.write_parts(middle).unwrap(),
        vec![
            WritePart {
                signal: a,
                index: None,
                target_offset: 0,
                rhs_offset: 1,
                width: 1
            },
            WritePart {
                signal: b,
                index: None,
                target_offset: 3,
                rhs_offset: 0,
                width: 1
            }
        ]
    );
    let xx = d.add_lvalue(u8, Target::Concat(vec![x, x]), s).unwrap();
    let data = read(&mut d, u8, s);
    assert_eq!(
        d.check_assignment(xx, data).unwrap_err().code,
        "E_MULTIDRIVER"
    );
}
