use elaborate::{Conversion as C, Scope, Selection, SymbolKind, Type, MAX_WIDTH};
use sv_frontend::{
    ast::{FileItemKind, ModuleItemKind},
    parse_expr, parse_file,
};

fn scope(src: &str) -> Scope {
    Scope::for_module(&parse_file("design.sv", src).unwrap(), "m").unwrap()
}
fn bits(s: &Scope, src: &str) -> String {
    let expr = parse_expr("expr.sv", src).unwrap();
    s.eval(&expr).unwrap().bits()
}
fn ty(width: u32, signed: bool) -> Type {
    Type { width, signed }
}

#[test]
fn forward_dependencies_shadowing_and_packed_shapes() {
    let s = scope(
        "parameter W=3; parameter G=W+1;
      module m #(parameter W=N+1,parameter int N=7)
      (input logic signed [W-1:0] a,b,output [G-1:0] y);
      localparam [W-1:0] MASK='1;
      wire [0:1][3:0] bus; genvar i; endmodule",
    );
    assert_eq!(s.lookup("a").unwrap().ty, Some(ty(8, true)));
    assert_eq!(s.lookup("b").unwrap().ty, Some(ty(8, true)));
    assert_eq!(s.lookup("y").unwrap().ty, Some(ty(4, false)));
    assert_eq!(s.lookup("i").unwrap().kind, SymbolKind::Genvar);
    assert_eq!(s.lookup("bus").unwrap().dimensions.len(), 2);
    assert_eq!(bits(&s, "MASK"), "11111111");
    assert_eq!(s.lookup("MASK").unwrap().kind, SymbolKind::Localparam);
    assert_eq!(s.lookup("N").unwrap().ty, Some(Type::INT));
}

#[test]
fn parameter_overrides_use_parent_values_and_child_ranges() {
    let src = "module child #(parameter N=2, parameter [N-1:0] M='0)(output [N:0] q);
        localparam NEXT=N+1; endmodule
        module m; parameter N=4; child #(.M('1),.N(N+1)) a(); child #(N,3) b(); endmodule";
    let file = parse_file("unit.sv", src).unwrap();
    let parent = Scope::for_module(&file, "m").unwrap();
    let FileItemKind::Module(m) = &file.items[1].kind else {
        panic!()
    };
    for (item, width, mask) in [(&m.items[1], 6, "11111"), (&m.items[2], 5, "0011")] {
        let ModuleItemKind::Instance(i) = &item.kind else {
            panic!()
        };
        let child = Scope::for_instance(&file, i, &parent).unwrap();
        assert_eq!(child.lookup("q").unwrap().ty, Some(ty(width, false)));
        assert_eq!(bits(&child, "M"), mask);
        assert_eq!(
            child
                .lookup("NEXT")
                .unwrap()
                .value
                .as_ref()
                .unwrap()
                .integer(),
            width.into()
        );
    }
}

#[test]
fn rejected_overrides() {
    for args in [".W(1),.W(2)", ".K(1)", ".unknown(3)", "1,2", "a"] {
        let src = format!(
            "module child #(parameter W=2);localparam K=1;endmodule
            module m(input a);child #({args}) u();endmodule"
        );
        let file = parse_file("unit.sv", &src).unwrap();
        let parent = Scope::for_module(&file, "m").unwrap();
        let FileItemKind::Module(m) = &file.items[1].kind else {
            panic!()
        };
        let ModuleItemKind::Instance(i) = &m.items[0].kind else {
            panic!()
        };
        assert_eq!(
            Scope::for_instance(&file, i, &parent).unwrap_err().code,
            "E_PARAM",
            "{args}"
        );
    }
}

#[test]
fn declarations_fail_with_locations() {
    for (src, code) in [
        ("module m; parameter A=B, B=A; endmodule", "E_PARAM"),
        ("module m; parameter [A:0] A=1; endmodule", "E_PARAM"),
        ("module m; parameter A=B; endmodule", "E_PARAM"),
        ("module m(input a); localparam N=a; endmodule", "E_PARAM"),
        ("module m(input a); wire [a:0] x; endmodule", "E_PARAM"),
        ("module m(input a); wire a; endmodule", "E_HIER"),
        ("module m; parameter A=1,A=2; endmodule", "E_PARAM"),
        ("module m; endmodule module m; endmodule", "E_HIER"),
        ("module other; endmodule", "E_HIER"),
        ("module m; wire [65536:0] a; endmodule", "E_LIMIT"),
        ("module m; wire [256:0][256:0] a; endmodule", "E_LIMIT"),
        (
            "module m; parameter A=999999999999999999999'd1; endmodule",
            "E_LIMIT",
        ),
    ] {
        let file = parse_file("bad.sv", src).unwrap();
        let e = Scope::for_module(&file, "m").unwrap_err();
        assert_eq!(e.code, code, "{src}: {e}");
        assert!(e.to_string().starts_with("bad.sv:1:"));
    }
}

#[test]
fn signed_literals_and_wrap() {
    let s = Scope::default();
    for (src, expected) in [
        ("4'd15 + 4'd1", "0000"),
        ("4'd0-4'd1", "1111"),
        ("4'sh8 >>> 1", "1100"),
        ("4'sh8 >> 1", "0100"),
        ("4'sh8 >>> 128'hffffffffffffffff", "1111"),
        ("4'shf < 8'sd1", "1"),
        ("4'shf < 8'd1", "0"),
        ("4'shf == 8'hff", "0"),
        ("4'hf * 4'hf", "0001"),
        ("1'b1 ? 4'shf : 8'sd1", "11111111"),
        ("~&4'hf", "0"),
        ("^~4'b1010", "1"),
        ("!4'h0", "1"),
        ("4'ha && 8'd0", "0"),
        ("4'h1 <<< 2", "0100"),
        ("4'h3 ~^ 4'h9", "0101"),
        ("{4'ha,4'h5}", "10100101"),
    ] {
        assert_eq!(bits(&s, src), expected, "{src}");
    }
    for (src, t) in [
        ("42", Type::INT),
        ("'d42", ty(32, false)),
        ("'sd42", Type::INT),
        ("4'd3", ty(4, false)),
        ("'1", Type::BIT),
    ] {
        assert_eq!(s.eval(&parse_expr("num", src).unwrap()).unwrap().ty(), t);
    }
    assert_eq!(
        bits(&s, "(256'd1 << 255) + 256'd1"),
        format!("1{}1", "0".repeat(254))
    );
}

#[test]
fn context_propagation_and_explicit_conversions() {
    let s = scope("module m(input signed [3:0] a,b, input [7:0] u);endmodule");
    let expr = parse_expr("test", "a + b").unwrap();
    let t = s.analyze(&expr, Some(ty(8, false))).unwrap();
    assert_eq!(t.natural, ty(4, true));
    assert_eq!(t.operation, ty(8, true));
    assert_eq!(t.conversions, [C::Reinterpret(false)]);
    assert_eq!(t.operands[0].conversions, [C::SignExtend(8)]);
    assert!(t.constant.is_none());
    let expr = parse_expr("test", "a < u").unwrap();
    let t = s.analyze(&expr, Some(ty(16, true))).unwrap();
    assert_eq!(t.operation, Type::BIT);
    assert_eq!(t.operands[0].conversions, [C::ZeroExtend(8)]);
    assert_eq!(t.operands[1].ty, t.operands[0].ty);
    assert_eq!(t.conversions, [C::ZeroExtend(16), C::Reinterpret(true)]);
    let expr = parse_expr("test", "a >>> b").unwrap();
    let t = s.analyze(&expr, Some(ty(2, true))).unwrap();
    assert_eq!(t.operands[1].ty, ty(4, false));
    assert_eq!(t.conversions, [C::Truncate(2), C::Reinterpret(true)]);
    assert_eq!(s.eval(&expr).unwrap_err().code, "E_PARAM");
    assert_eq!(
        s.analyze(&expr, Some(ty(MAX_WIDTH + 1, false)))
            .unwrap_err()
            .code,
        "E_LIMIT"
    );
    assert_eq!(
        s.analyze(&expr, Some(ty(0, false))).unwrap_err().code,
        "E_WIDTH"
    );
}

#[test]
fn ascending_descending_and_indexed_selects() {
    let s = scope(
        "module m(input [2:0] i);localparam [0:7] X=8'hA5;
        localparam [7:0] Y=8'hA5;localparam [0:1][3:0] Z=8'hA5;
        localparam [1:-2] T=4'h9; endmodule",
    );
    for (src, expected) in [
        ("X[0:3]", "1010"),
        ("X[7 -: 4]", "0101"),
        ("Y[4 +: 4]", "1010"),
        ("Y[7 -: 4]", "1010"),
        ("Z[0]", "1010"),
        ("Z[1][2]", "1"),
        ("T[-2]", "1"),
    ] {
        assert_eq!(bits(&s, src), expected, "{src}");
    }
    let expr = parse_expr("test", "X[i +: 2]").unwrap();
    let t = s.analyze(&expr, None).unwrap();
    assert!(matches!(
        t.selection,
        Some(Selection::Dynamic {
            stride: 1,
            ascending: true,
            ..
        })
    ));
    assert_eq!(t.ty, ty(2, false));
    assert!(t.constant.is_none());
    for src in [
        "Y[8]",
        "Y[0:3]",
        "X[4:2]",
        "X[2 +: 0]",
        "Y[i +: i]",
        "Y[i:0]",
        "X[6 +: 4]",
        "Y[2][0]",
    ] {
        assert_eq!(
            s.analyze(&parse_expr("test", src).unwrap(), None)
                .unwrap_err()
                .code,
            "E_WIDTH",
            "{src}"
        );
    }
}

#[test]
fn truncation_is_recorded() {
    let s = scope("module m; parameter [2:0] P=8'hAF; endmodule");
    assert_eq!(bits(&s, "P"), "111");
    assert_eq!(s.truncations.len(), 1);
}

#[test]
fn assignments_size_the_rhs_before_evaluation() {
    let file = parse_file(
        "carry.sv",
        "module m(output [4:0] y);assign y=4'hf+4'h1;endmodule",
    )
    .unwrap();
    let s = Scope::for_module(&file, "m").unwrap();
    let FileItemKind::Module(m) = &file.items[0].kind else {
        panic!()
    };
    let ModuleItemKind::Assign(assign) = &m.items[0].kind else {
        panic!()
    };
    let (lhs, rhs) = s.analyze_assignment(&assign.lhs, &assign.rhs).unwrap();
    assert_eq!(lhs.ty, ty(5, false));
    assert_eq!(rhs.constant.unwrap().bits(), "10000");
    assert_eq!(s.eval(&assign.rhs).unwrap().bits(), "0000");
}

#[test]
fn unsized_values_and_indefinite_concat() {
    let s = Scope::default();
    for src in ["{1,1'b0}", "{1+2,1'b1}", "{'hff,1'b0}", "4294967296"] {
        assert_eq!(
            s.eval(&parse_expr("test", src).unwrap()).unwrap_err().code,
            "E_WIDTH",
            "{src}"
        );
    }
    assert_eq!(bits(&s, "{1<2,'0,4'h1<<2}"), "100100");
    assert_eq!(
        s.eval(&parse_expr("test", "'sh80000000").unwrap())
            .unwrap()
            .integer(),
        i32::MIN.into()
    );
    assert_eq!(bits(&s, "64'd4294967296"), format!("{:064b}", 1u64 << 32));
}

#[test]
fn long_parameter_chain_and_nested_expression() {
    use std::fmt::Write;
    let mut src = String::from("module m; ");
    for i in 0..2000 {
        write!(src, "parameter P{i}=P{}+1;", i + 1).unwrap();
    }
    src.push_str("parameter P2000=1; endmodule");
    let s = scope(&src);
    assert_eq!(
        s.lookup("P0").unwrap().value.as_ref().unwrap().integer(),
        2001.into()
    );
    let expr = format!("{}1{}", "(".repeat(63), ")".repeat(63));
    assert_eq!(bits(&s, &expr), format!("{:032b}", 1));
    let expr = format!("{}0{}", "P0[".repeat(63), "]".repeat(63));
    assert_eq!(bits(&s, &expr).len(), 1);
}

#[test]
fn replication_has_checked_unsigned_width_and_constant_count() {
    let s = scope("module m(input signed [1:0] x); localparam V={N{2'b01,1'b1}}, N=3; endmodule");
    assert_eq!(bits(&s, "V"), "011011011");
    assert_eq!(bits(&s, "{2{{2{1'b1}},1'b0}}"), "110110");
    assert_eq!(bits(&s, "{65536{1'b1}}"), "1".repeat(MAX_WIDTH as usize));
    let expr = parse_expr("expr.sv", "{N+1{x}}").unwrap();
    let t = s.analyze(&expr, Some(ty(10, false))).unwrap();
    assert_eq!(t.natural, ty(8, false));
    assert_eq!(t.conversions, [C::ZeroExtend(10)]);
    for (expr, code) in [
        ("{x{1'b0}}", "E_PARAM"),
        ("{0{x}}", "E_WIDTH"),
        ("{-1{x}}", "E_WIDTH"),
        ("{2{1}}", "E_WIDTH"),
        ("{32769{x}}", "E_LIMIT"),
        ("{32'hffffffff{x}}", "E_LIMIT"),
        ("{64'h100000000{x}}", "E_LIMIT"),
    ] {
        let e = parse_expr("expr.sv", expr).unwrap();
        assert_eq!(s.analyze(&e, None).unwrap_err().code, code, "{expr}");
    }
}

#[test]
fn clog2_is_a_signed_int_with_self_determined_constant_argument() {
    let s = scope("module m(input a); localparam W=$clog2(N+1), N=8; endmodule");
    assert_eq!(s.lookup("W").unwrap().ty, Some(Type::INT));
    assert_eq!(bits(&s, "W"), format!("{:032b}", 4));
    assert_eq!(
        bits(&s, "$clog2(128'h10000000000000001)"),
        format!("{:032b}", 65)
    );
    let e = parse_expr("dynamic.sv", "$clog2(a)").unwrap();
    let err = s.analyze(&e, None).unwrap_err();
    assert_eq!((err.code, err.span.column), ("E_PARAM", 8));
    for bad in ["$clog2()", "$clog2(1,2)", "$clog2x(4)", "$log2(2)"] {
        assert!(parse_expr("bad", bad).is_err());
    }
}

#[test]
fn nested_clog2_respects_expression_depth() {
    let src = format!("{}8{}", "$clog2(".repeat(63), ")".repeat(63));
    assert_eq!(bits(&Scope::default(), &src), "0".repeat(32));
}
