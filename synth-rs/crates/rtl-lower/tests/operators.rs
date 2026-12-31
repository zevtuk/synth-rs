#![cfg(feature = "slang")]
use passes::equiv::{compare_lowerings, sat::Limits};
use rtl_ir::IrError;
use rtl_lower::Hardware;

fn import(src: &str, top: &str) -> Result<Hardware, IrError> {
    let design = slang_frontend::typed_rtl("operators.sv", src, top)?.finish()?;
    rtl_lower::lower(&design)
}

fn compare(src: &str, flat: &str, top: &str) {
    let ast = sv_frontend::parse_file("expanded.sv", flat).unwrap();
    let reference = elaborate::elaborate_top(&ast, top).unwrap();
    let hw = import(src, top).unwrap();
    compare_lowerings(&reference, &hw.net, Limits::default()).unwrap();
}

#[test]
fn signed_arithmetic_matches_exhaustive_table() {
    use std::fmt::Write;
    let header = "module m(input signed [3:0] a,input signed [2:0] b,output logic [11:0] y);";
    let src =
        format!("{header} assign y={{b!=0?a/b:4'sd0,b==0?4'sd0:a%b,a**$unsigned(b)}};endmodule");
    let mut table = format!("{header} always_comb begin case ({{a,b}})\n");
    for a in -8i32..8 {
        for b in -4i32..4 {
            let (q, r) = if b == 0 { (0, 0) } else { (a / b, a % b) };
            let p = a.pow((b & 7) as u32);
            let key = ((a & 15) << 3) | (b & 7);
            let value = ((q & 15) << 8) | ((r & 15) << 4) | (p & 15);
            writeln!(table, "7'd{key}: y=12'd{value};").unwrap();
        }
    }
    table.push_str("default: y=12'd0; endcase end endmodule");
    compare(&src, &table, "m");
}

#[test]
fn streaming_padding_and_constant_arithmetic() {
    let header = "module m(input [4:0] a,output [7:0] y,output [7:0] z);";
    compare(
        &format!(
            "{header} assign y={{<<2{{a}}}}; assign z={{4'sh8 / -4'sd1,4'd0 ** 4'd0}};endmodule"
        ),
        &format!("{header} assign y={{a[1:0],a[3:2],a[4],3'd0}}; assign z=8'h81;endmodule"),
        "m",
    );
}

#[test]
fn reject_unproven_or_excessive_operations() {
    for (op, code) in [
        ("a/b", "E_UNSUPPORTED"),
        ("1/0", "E_UNSUPPORTED"),
        ("a%0", "E_UNSUPPORTED"),
        ("a!=0?a/b:0", "E_UNSUPPORTED"),
        ("b==0?a%b:0", "E_UNSUPPORTED"),
        ("(b!=0?a/b:0)+(a%b)", "E_UNSUPPORTED"),
        ("a**(-1)", "E_UNSUPPORTED"),
        ("a**256", "E_LIMIT"),
        ("a/33'd3", "E_LIMIT"),
        ("(a**255)+(a**255)+(a**255)", "E_LIMIT"),
    ] {
        let src = format!(
            "module m(input signed [31:0] a,b,output signed [31:0] y); assign y={op};endmodule"
        );
        let err = import(&src, "m").unwrap_err();
        assert_eq!(err.code, code, "{op}: {err}");
        assert_eq!(err.span.unwrap().file.as_ref(), "operators.sv");
    }
}

#[test]
fn compound_updates_match_explicit_blocking_reads() {
    for op in [
        "+", "-", "*", "/", "%", "&", "|", "^", "<<", ">>", "<<<", ">>>",
    ] {
        let rhs = match op {
            "/" | "%" => "4'sd3",
            "<<" | ">>" | "<<<" | ">>>" => "b[1:0]",
            _ => "b",
        };
        let src = format!(
            "module m(input signed [3:0] a,input signed [2:0] b,output logic signed [3:0] y);
             always_comb begin y=a; y {op}= {rhs}; end endmodule"
        );
        let expanded = src.replace(&format!("{op}="), &format!("= y {op}"));
        let expected = import(&expanded, "m").unwrap();
        let actual = import(&src, "m").unwrap();
        compare_lowerings(&expected.net, &actual.net, Limits::default()).unwrap();
    }
}

#[test]
fn compound_updates_require_defined_operands() {
    for (body, code) in [
        ("y |= a;", "E_LATCH"),
        ("if (a[0]) y=a; y ^= b;", "E_LATCH"),
        ("y=a; y /= b;", "E_UNSUPPORTED"),
        ("y=a; y %= 4'd0;", "E_UNSUPPORTED"),
    ] {
        let src = format!(
            "module m(input [3:0] a,b,output logic [3:0] y);
             always_comb begin {body} end endmodule"
        );
        let err = import(&src, "m").unwrap_err();
        assert_eq!(err.code, code, "{body}: {err}");
        assert_eq!(err.span.unwrap().line, 2);
    }
}
