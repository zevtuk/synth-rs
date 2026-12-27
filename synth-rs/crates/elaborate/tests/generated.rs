use elaborate::{elaborate, Scope, Type};
use sv_frontend::{parse_expr, parse_file};

fn fail(src: &str, code: &str) {
    let file = parse_file("bad.sv", src).unwrap();
    let err = elaborate(&file).unwrap_err();
    assert_eq!(err.code, code, "{src}: {err}");
    assert_eq!(&*err.span.file, "bad.sv");
}

#[test]
fn checked_constant_arithmetic_and_empty_padding() {
    let scope = Scope::default();
    for (src, bits) in [
        ("4'sh9/4'sd2", "1101"),
        ("4'd3**3", "1011"),
        ("4'd0**0", "0001"),
        ("{1'b1,{0{2'b00}},1'b0}", "10"),
    ] {
        assert_eq!(
            scope
                .eval(&parse_expr("test", src).unwrap())
                .unwrap()
                .bits(),
            bits
        );
    }
    for (src, code) in [
        ("1/0", "E_PARAM"),
        ("2**-1", "E_UNSUPPORTED"),
        ("2**64'h100000000", "E_LIMIT"),
        ("{0{1'b0}}", "E_WIDTH"),
        ("{{0{1'b1}}}", "E_WIDTH"),
        ("{{0{missing}},1'b1}", "E_UNDRIVEN"),
    ] {
        assert_eq!(
            scope
                .eval(&parse_expr("test", src).unwrap())
                .unwrap_err()
                .code,
            code
        );
    }
    for op in ["/", "**"] {
        fail(
            &format!("module m(input a,output y); assign y=a {op} 2; endmodule"),
            "E_UNSUPPORTED",
        );
    }
    let expr = parse_expr("wide", "4'd3**3").unwrap();
    assert_eq!(
        scope
            .analyze(&expr, Some(Type::INT))
            .unwrap()
            .constant
            .unwrap()
            .integer(),
        27.into()
    );
}

#[test]
fn split_nets_reject_invalid_drivers_and_reads() {
    for (body, code) in [
        (
            "assign y[0]=a; assign y[0]=b; assign y[1]=a;",
            "E_MULTIDRIVER",
        ),
        ("assign y[0]=a;", "E_UNDRIVEN"),
        ("assign y[a]=b;", "E_UNSUPPORTED"),
        ("assign y[2]=a;", "E_WIDTH"),
        ("assign y[0]=y[1]; assign y[1]=y[0];", "E_LOOP"),
        (
            "wire [1:0] w=a; assign w[1]=b; assign y=w;",
            "E_MULTIDRIVER",
        ),
        ("wire w[1:0]; assign y=w;", "E_UNSUPPORTED"),
        (
            "wire w[1:0]; assign w[0]=a; assign y=w[b];",
            "E_UNSUPPORTED",
        ),
        (
            "wire [1:0] w[1:0]; assign w[1][1]=a; assign y=w[1];",
            "E_UNDRIVEN",
        ),
        ("wire [65535:0] w[1:0]; assign y=0;", "E_LIMIT"),
    ] {
        fail(
            &format!("module m(input a,b,output [1:0] y);{body} endmodule"),
            code,
        );
    }
}

#[test]
fn loop_limits_and_selected_diagnostics() {
    let src = r#"module m; if (0) $error("inactive"); endmodule : m"#;
    assert!(elaborate(&parse_file("m", src).unwrap()).is_ok());
    fail(&src.replace("(0)", "(1)"), "E_PARAM");
    assert!(parse_file("m", &src.replace(": m", ": n")).is_err());
    for (stmt, code) in [
        ("for(int i=0;i<3;i+=0) y+=a;", "E_LIMIT"),
        ("for(int i=0;i<3;j++) y+=a;", "E_PARAM"),
        ("for(int i=0;i<a;i++) y+=a;", "E_PARAM"),
        ("for(int i=0;i<3;i++) i+=1;", "E_UNDRIVEN"),
    ] {
        fail(&format!("module m(input a,output logic [2:0] y);always_comb begin y=0; {stmt} end endmodule"),code);
    }
}

#[test]
fn initializer_requires_constant_clocked_state_and_proof() {
    for (body, code) in [
        ("reg q=d; always @(posedge clk) q<=d;", "E_PARAM"),
        ("logic q=0; assign q=d;", "E_STATE"),
        ("reg q=0; always_comb q=d;", "E_STATE"),
        (
            "reg q=0; always @(posedge clk) q<=d; always @(posedge clk) q<=0;",
            "E_MULTIDRIVER",
        ),
        (
            "reg q=0; always @(posedge clk) if(rst) q<=0; else q<=d;",
            "E_RESET",
        ),
        (
            "logic q=1; always_ff @(posedge clk) if(rst) q<=0; else q<=d;",
            "E_RESET",
        ),
    ] {
        fail(
            &format!("module m(input clk,rst,d,output y); {body} assign y=q; endmodule"),
            code,
        );
    }
}

#[test]
fn wildcard_blocks_need_a_trigger_and_complete_blocking_writes() {
    for (body, code) in [
        ("always @* q=1;", "E_UNSUPPORTED"),
        ("always @(*) begin q=0; q=~q; end", "E_UNSUPPORTED"),
        ("always @* if(d) q=1;", "E_LATCH"),
        ("always @(*) q=q|d;", "E_LATCH"),
        ("always @* q<=d;", "E_UNSUPPORTED"),
        ("always @* q=d; always @(*) q=~d;", "E_MULTIDRIVER"),
    ] {
        fail(
            &format!("module m(input d,output logic q); {body} endmodule"),
            code,
        );
    }
    let src = "module m(output logic q); always_comb q=1; endmodule";
    elaborate(&parse_file("comb.sv", src).unwrap()).unwrap();
}
