use rtl_ir::{Design, Range, SpanId, Type, MAX_WIDTH};

fn fixture() -> (Design, SpanId) {
    let mut d = Design::new().unwrap();
    let file = d.add_file("test.sv", b"x").unwrap();
    let span = d.add_span(file, 0, 1).unwrap();
    (d, span)
}

fn range(left: i64, right: i64) -> Range {
    Range { left, right }
}

#[test]
fn foreign_id() {
    let (mut a, sa) = fixture();
    let (mut b, sb) = fixture();
    let ta = a.add_packed(1, false, &[], sa).unwrap();
    let tb = b.add_packed(1, false, &[], sb).unwrap();
    let ca = a.add_constant(ta, "0", sa).unwrap();
    let cb = b.add_constant(tb, "1", sb).unwrap();
    let other = a.add_file("other", b"").unwrap();
    drop(a);
    b.add_file("other", b"").unwrap();
    assert_eq!(b.add_span(other, 0, 0).unwrap_err().code, "E_REF");
    assert_eq!(b.span(sa).unwrap_err().code, "E_REF");
    assert_eq!(b.ty(ta).unwrap_err().code, "E_REF");
    assert_eq!(b.constant(ca).unwrap_err().code, "E_REF");
    assert_eq!(b.add_packed(1, false, &[], sa).unwrap_err().code, "E_REF");
    assert_eq!(b.add_array(ta, range(0, 1), sb).unwrap_err().code, "E_REF");
    assert_eq!(b.add_constant(ta, "1", sb).unwrap_err().code, "E_REF");
    assert_eq!(b.add_constant(tb, "1", sa).unwrap_err().code, "E_REF");
    assert_eq!(b.constant(cb).unwrap().bits(), "1");
}

#[test]
fn byte_locations_survive_source_drop() {
    let mut d = Design::new().unwrap();
    let file = {
        let name = String::from("origin.sv");
        let source = String::from("a\r\néx\n");
        d.add_file(&name, source.as_bytes()).unwrap()
    };
    for (start, end, line, column) in [(0, 3, 1, 1), (3, 5, 2, 1), (5, 6, 2, 3), (7, 7, 3, 1)] {
        let id = d.add_span(file, start, end).unwrap();
        let s = d.span(id).unwrap();
        assert_eq!(&*s.file, "origin.sv");
        assert_eq!(
            (s.start, s.end, s.line, s.column),
            (start, end, line, column)
        );
    }
}

#[test]
fn bad_span() {
    let mut d = Design::new().unwrap();
    let file = d.add_file("test.sv", b"x").unwrap();
    for (start, end) in [(1, 0), (0, 2), (2, 2), (0, u64::MAX)] {
        assert_eq!(d.add_span(file, start, end).unwrap_err().code, "E_SPAN");
    }
    let empty = d.add_file("empty.sv", b"").unwrap();
    let id = d.add_span(empty, 0, 0).unwrap();
    assert_eq!(d.span(id).unwrap().line, 1);
}

#[test]
fn nested_ranges_are_outermost_first_and_right_bound_is_lsb() {
    let (mut d, s) = fixture();
    let dims = [range(-1, 1), range(5, 2)];
    let id = d.add_packed(12, true, &dims, s).unwrap();
    let Type::Packed(p) = d.ty(id).unwrap() else {
        panic!()
    };
    assert_eq!(p.dimensions(), &dims);
    for outer in -1..=1 {
        for inner in 2..=5 {
            assert_eq!(
                p.bit_offset(&[outer, inner]).unwrap(),
                ((1 - outer) * 4 + inner - 2) as u32
            );
        }
    }
    for indices in [&[0][..], &[0, 1], &[2, 3], &[1, 2, 3]] {
        assert_eq!(p.bit_offset(indices).unwrap_err().code, "E_WIDTH");
    }
}

#[test]
fn normalized_vector_and_unpacked_bounds() {
    let (mut d, s) = fixture();
    let elem = d.add_packed(8, false, &[], s).unwrap();
    let Type::Packed(p) = d.ty(elem).unwrap() else {
        panic!()
    };
    assert_eq!(p.bit_offset(&[7]).unwrap(), 7);
    assert_eq!(p.bit_offset(&[-1]).unwrap_err().code, "E_WIDTH");
    for bounds in [range(0, 7), range(7, 0)] {
        let id = d.add_array(elem, bounds, s).unwrap();
        let Type::Array {
            element,
            bounds: stored,
            span,
        } = d.ty(id).unwrap()
        else {
            panic!()
        };
        assert_eq!((*element, *stored, *span), (elem, bounds, s));
        assert_eq!(
            d.add_array(id, bounds, s).unwrap_err().code,
            "E_UNSUPPORTED"
        );
        assert_eq!(
            d.add_constant(id, "00000000", s).unwrap_err().code,
            "E_UNSUPPORTED"
        );
    }
}

#[test]
fn width_limit() {
    let (mut d, s) = fixture();
    let too_wide = d.add_packed(MAX_WIDTH + 1, false, &[], s).unwrap_err();
    assert_eq!(too_wide.code, "E_LIMIT");
    assert_eq!(too_wide.layer, "rtl");
    assert_eq!(too_wide.span.as_ref(), Some(d.span(s).unwrap()));
    let id = d
        .add_packed(MAX_WIDTH, true, &[range(65535, 0)], s)
        .unwrap();
    let bits = "10".repeat(32768);
    let c = d.add_constant(id, &bits, s).unwrap();
    assert_eq!(d.constant(c).unwrap().bits(), bits);
}

#[test]
fn malformed_shapes_and_arithmetic_overflow() {
    let (mut d, s) = fixture();
    let huge = range(i64::MIN, i64::MAX);
    let dim = range(0, 65535);
    assert_eq!(huge.size().unwrap_err().code, "E_WIDTH");
    assert_eq!(range(i64::MIN, i64::MIN).size().unwrap(), 1);
    for (width, dims) in [
        (0, vec![]),
        (7, vec![range(7, 0)]),
        (1, vec![huge]),
        (1, vec![dim, dim]),
    ] {
        assert_eq!(
            d.add_packed(width, false, &dims, s).unwrap_err().code,
            "E_WIDTH"
        );
    }
    let ty = d.add_packed(1, false, &[], s).unwrap();
    assert_eq!(d.add_array(ty, huge, s).unwrap_err().code, "E_WIDTH");
}

#[test]
fn wide_signed_constant_keeps_exact_bits_and_origin() {
    let (mut d, s) = fixture();
    let ty = d.add_packed(129, true, &[], s).unwrap();
    for bits in [
        format!("1{}1", "0".repeat(127)),
        format!("{}1", "0".repeat(128)),
    ] {
        let id = d.add_constant(ty, &bits, s).unwrap();
        let c = d.constant(id).unwrap();
        assert_eq!((c.bits(), c.ty, c.span), (bits.as_str(), ty, s));
        let Type::Packed(p) = d.ty(c.ty).unwrap() else {
            panic!()
        };
        assert!(p.signed);
        assert_eq!(p.width(), 129);
        assert_eq!(d.ty(c.ty).unwrap().span(), s);
    }
}

#[test]
fn constants_never_pad_truncate_or_coerce() {
    let (mut d, s) = fixture();
    let ty = d.add_packed(2, false, &[], s).unwrap();
    for bits in ["", "1", "000"] {
        assert_eq!(d.add_constant(ty, bits, s).unwrap_err().code, "E_WIDTH");
    }
    for bits in ["X0", "1x", "0Z", "z1", "?0", "_0", "12", "é"] {
        let err = d.add_constant(ty, bits, s).unwrap_err();
        assert_eq!(err.code, "E_UNSUPPORTED");
        assert_eq!(err.span.as_ref(), Some(d.span(s).unwrap()));
    }
}
