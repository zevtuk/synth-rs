#![cfg(feature = "slang")]
use passes::equiv::{compare_lowerings, sat::Limits};
use rtl_ir::IrError;
use rtl_lower::Hardware;

fn import(src: &str, top: &str) -> Result<Hardware, IrError> {
    let design = slang_frontend::typed_rtl("control.sv", src, top)?.finish()?;
    rtl_lower::lower(&design)
}

fn compare(src: &str, flat: &str, top: &str) {
    let ast = sv_frontend::parse_file("expanded.sv", flat).unwrap();
    let reference = elaborate::elaborate_top(&ast, top).unwrap();
    let hw = import(src, top).unwrap();
    compare_lowerings(&reference, &hw.net, Limits::default()).unwrap();
}

#[test]
fn priority_encoder_matches_explicit_muxes() {
    compare(
        include_str!("../../../benchmarks/r18/control.sv"),
        include_str!("../../../benchmarks/r18/expanded.sv"),
        "control",
    );
}

fn equivalent(body: &str, expected: &str) {
    let module =
        |code: &str| format!("module m(input clk,input [3:0] a,output logic y); {code} endmodule");
    compare(&module(body), &module(expected), "m")
}

#[test]
fn nested_loop_exits_and_zero_trips() {
    equivalent(
        "always_comb begin
        y=0;
        for(int i=0;i<2;i++) begin
            for(int j=0;j<2;j++) begin
                if(a[2*i+j]) break;
                y=~y;
            end
        end
        repeat(0) y=0;
        for(int i=2;i<2;i++) y=0;
        repeat(2) y=~y;
        end",
        "assign y=(!a[0] & a[1]) ^ (!a[2] & a[3]);",
    );
    equivalent(
        "always_comb begin y=0;
        for(int i=0;i<4;i++) begin
            if(!a[i]) continue;
            y=~y;
        end end",
        "assign y=^a;",
    );
}

#[test]
fn local_shadowing_and_ascending_foreach() {
    equivalent(
        "always_comb begin automatic logic t=a[2]; y=t;end",
        "assign y=a[2];",
    );
    equivalent(
        "always_comb begin logic [1:0][0:1] v; v=a; y=0;
        foreach(v[i,j]) y=y^v[i][j]; end",
        "assign y=^a;",
    );
    equivalent(
        "always_comb begin logic t;
        t=a[0]; begin logic t; t=a[1]; y=t; end y=y^t;
        end",
        "assign y=a[0]^a[1];",
    );
    equivalent(
        "logic [0:3] v; assign v=a;
        always_comb begin y=0; foreach(v[i]) begin
            if(v[i]) begin y=i[0]; break; end
        end end",
        "assign y=!a[3] && (a[2] || (!a[1] && a[0]));",
    );
}

#[test]
fn clocked_break_keeps_old_q_and_last_pending_update() {
    equivalent(
        "always_ff @(posedge clk) begin
        logic tmp;
        tmp=a[2];
        y<=a[3];
        for(int i=0;i<2;i++) begin
            if(!a[i]) continue;
            tmp=tmp^i[0];
            y<=tmp^y;
            break;
        end end",
        "always_ff @(posedge clk) y<=a[0] ? (a[2]^y) : a[1] ? (~a[2]^y) : a[3];",
    );
}

#[test]
fn qualifiers_preserve_priority_and_fallback() {
    equivalent("always_comb priority case (a) inside [4'd1:4'd4]:y=1; [4'd3:4'd6]:y=0; default:y=0; endcase",
        "assign y=(a>=4'd1)&&(a<=4'd4);");
    equivalent(
        "always_comb priority case(a[0]) 0:y=a[1]; 0:y=a[2]; 1:y=a[3];endcase",
        "assign y=a[0]?a[3]:a[1];",
    );
    equivalent(
        "always_comb begin y=a[1]; unique0 casez(a[0]) 1'b1:y=a[2];endcase end",
        "assign y=a[0]?a[2]:a[1];",
    );
    equivalent(
        "always_comb unique case(a[0]) 0:y=a[1]; 1:y=a[2];endcase",
        "assign y=a[0]?a[2]:a[1];",
    );
    equivalent(
        "always_comb unique if(a==4'd1) y=1; else if(a==4'd2)y=1; else y=0;",
        "assign y=(a==4'd1)||(a==4'd2);",
    );
}

#[test]
fn unsafe_control_is_diagnosed() {
    for (body, code) in [
        (
            "unique case(a) 1:y=1; 1:y=0; default:y=0; endcase",
            "E_UNSUPPORTED",
        ),
        (
            "unique0 case(a) 1:y=1; 1:y=0; default:y=0; endcase",
            "E_UNSUPPORTED",
        ),
        ("y=0; priority case(a) 1:y=1;endcase", "E_UNSUPPORTED"),
        (
            "y=0; unique case(a[0]) 0:y=1; 2:y=0;endcase",
            "E_UNSUPPORTED",
        ),
        (
            "unique if(a[0])y=1;else if(a[1])y=0;else y=0;",
            "E_UNSUPPORTED",
        ),
        (
            "unique case (a) inside [4'd0:4'd3]:y=1; 4'd2:y=0; default:y=0; endcase",
            "E_UNSUPPORTED",
        ),
        ("y=0; priority if(a[0]) y=1;", "E_UNSUPPORTED"),
        ("unique0 case(a) 1:y=1;endcase", "E_LATCH"),
        ("logic t; if(a[0])t=1; y=t;", "E_LATCH"),
        ("y=0; while(a[0])y=1;", "E_UNSUPPORTED"),
        ("y=0; repeat(a)y=1;", "E_UNSUPPORTED"),
        ("y=0; for(int i=0;i<a;i++) y=1;", "E_UNSUPPORTED"),
        ("y=0; repeat(16385)y=1;", "E_LIMIT"),
        ("y=0; for(int i=0;i<2;i=i)y=a[i];", "E_LIMIT"),
        (
            "case(a) inside [0:16384]:y=1;default:y=0;endcase",
            "E_LIMIT",
        ),
    ] {
        let src = format!(
            "module m(input [3:0] a,output logic y); always_comb begin {body} end endmodule"
        );
        let err = import(&src, "m").unwrap_err();
        assert_eq!(err.code, code, "{body}: {err}");
        assert_eq!(err.span.unwrap().file.as_ref(), "control.sv");
    }
}
