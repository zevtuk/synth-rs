#![cfg(feature = "slang")]
use passes::equiv::{compare_lowerings, sat::Limits};
use slang_frontend::{project, Options};

#[test]
fn project_matches_explicit_inverter() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../benchmarks/r13/inc");
    for width in [4, 8] {
        let define = format!("WIDTH={width}");
        let sources = [
            ("child.sv", include_str!("../../../benchmarks/r13/child.sv")),
            ("top.sv", include_str!("../../../benchmarks/r13/top.sv")),
        ];
        let reference = format!(
            "module top(input [{}:0] a, output [{}:0] y); assign y=~a; endmodule",
            width - 1,
            width - 1
        );
        let ast = sv_frontend::parse_file("reference.sv", &reference).unwrap();
        let net = elaborate::elaborate_top(&ast, "top").unwrap();
        for single_unit in [false, true] {
            let options = Options {
                includes: vec![dir],
                defines: vec![&define],
                single_unit,
                sv2023: single_unit,
                ..Options::default()
            };
            let design = project(&sources, "", &options).unwrap().finish().unwrap();
            let hw = rtl_lower::lower(&design).unwrap();
            compare_lowerings(&net, &hw.net, Limits::default()).unwrap();
        }
    }
}

#[test]
fn specialized_instances_match_expanded_reference() {
    use rtl_ir::{ExprKind, Type};
    let sources = [
        ("sizes.sv", include_str!("../../../benchmarks/r14/sizes.sv")),
        ("lanes.sv", include_str!("../../../benchmarks/r14/lanes.sv")),
    ];
    for (parameters, wide_aw, mask) in [(vec![], 3usize, "00111"), (vec![("D", 3)], 2, "00011")] {
        let options = Options {
            parameters,
            ..Options::default()
        };
        let design = project(&sources, "top", &options)
            .unwrap()
            .finish()
            .unwrap();
        let d = design.design();
        let root = d.instance(design.top()).unwrap();
        assert_eq!(root.children.len(), 2);
        for (&id, (name, width, aw)) in root
            .children
            .iter()
            .zip([("narrow", 3, 1), ("wide", 5, wide_aw)])
        {
            let inst = d.instance(id).unwrap();
            assert_eq!(inst.name, name);
            let input = d.signal(inst.ports[0].signal).unwrap();
            let Type::Packed(ty) = d.ty(input.ty).unwrap() else {
                panic!()
            };
            assert_eq!(ty.width(), width);
            assert_eq!(d.span(input.span).unwrap().file.as_ref(), "lanes.sv");
            let expr = d.expr(inst.continuous[0].value).unwrap();
            let ExprKind::Bits(c) = expr.kind else {
                panic!("AW was not folded")
            };
            let constant = d.constant(c).unwrap();
            assert_eq!(constant.bits(), format!("{aw:03b}"));
            assert_eq!(d.span(constant.span).unwrap().file.as_ref(), "lanes.sv");
            assert_eq!(inst.children.len(), aw);
            assert_eq!(inst.bindings.len(), 2 * aw);
            for (i, child) in inst.children.iter().enumerate() {
                assert_eq!(d.instance(*child).unwrap().name, format!("g[{i}].invert.u"));
            }
            for binding in &inst.bindings {
                assert_eq!(d.span(binding.span).unwrap().file.as_ref(), "lanes.sv");
            }
        }
        let reference = format!("module top(input [2:0] a, input [4:0] b, output [2:0] x, output [4:0] y, output [2:0] ax, by);
            assign x=a^3'b001; assign y=b^5'b{mask}; assign ax=3'd1; assign by=3'd{wide_aw}; endmodule");
        let ast = sv_frontend::parse_file("expanded.sv", &reference).unwrap();
        let net = elaborate::elaborate_top(&ast, "top").unwrap();
        let hw = rtl_lower::lower(&design).unwrap();
        compare_lowerings(&net, &hw.net, Limits::default()).unwrap();
    }
}

#[test]
fn specialization_errors_stop_import() {
    for (src, expected) in [
        ("package p; parameter int N=1; endpackage package q; parameter int N=2; endpackage
          module m(output y); import p::*; import q::*; assign y=N; endmodule", "multiple imports"),
        ("module m(output y); localparam int A=f(); function automatic int f(); return A; endfunction assign y=A; endmodule", "cyclic dependency"),
        ("module child #(parameter int N=2)(); endmodule module m; child #(.M(2)) u(); endmodule", "does not exist"),
        ("module m; for(genvar i=0;i<17000;i++) begin:g wire a; end endmodule", "maximum step limit"),
        ("module m(input a,output y); function static logic inv(input logic x); return ~x; endfunction assign y=inv(a); endmodule", "expected automatic"),
    ] {
        let err = slang_frontend::typed_rtl("invalid.sv", src, "m").err().expect("accepted invalid source");
        assert!(err.message.contains(expected), "{err}");
        assert_eq!(err.span.unwrap().file.as_ref(), "invalid.sv");
    }
}

#[test]
fn signed_package_alias_and_array_queries() {
    let source = "package p; typedef logic signed [0:4] word_t; endpackage
        module m(input p::word_t a, output [7:0] y, output [7:0] info);
            assign y=a;
            assign info={$size(a)==5,$low(a)==0,$high(a)==4,$left(a)==0,$right(a)==4,3'b000};
        endmodule";
    let reference = "module m(input signed [4:0] a, output [7:0] y, output [7:0] info);
        assign y={{3{a[4]}},a}; assign info=8'hf8; endmodule";
    let design = slang_frontend::typed_rtl("alias.sv", source, "m")
        .unwrap()
        .finish()
        .unwrap();
    let hw = rtl_lower::lower(&design).unwrap();
    let ast = sv_frontend::parse_file("expanded.sv", reference).unwrap();
    let net = elaborate::elaborate_top(&ast, "m").unwrap();
    compare_lowerings(&net, &hw.net, Limits::default()).unwrap();
}
