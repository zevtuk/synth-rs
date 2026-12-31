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

#[test]
fn inside_matches_explicit_comparisons() {
    for (set, expected) in [
        (
            "[4'd3:4'd6], 4'd9, 4'd11",
            "(a>=3 && a<=6) || a==9 || a==11",
        ),
        ("[4'd8:4'd3]", "1'b0"),
        ("[$:4'd3], [4'd12:$]", "a<=3 || a>=12"),
        (
            "4'b1x?0, 4'bz011",
            "(a & 4'b1001)==4'b1000 || (a & 4'b0111)==4'b0011",
        ),
        ("[32'd5:32'd1000000000]", "a>=5"),
        ("{3'b000,clk}", "a=={3'b000,clk}"),
        ("[4'd1:4'd4], 4'd4, 4'd4, 4'd1, 4'd0", "a<=4"),
    ] {
        equivalent(
            &format!("assign y = a inside {{{set}}};"),
            &format!("assign y = {expected};"),
        );
    }
    equivalent(
        "assign y = $signed(a) inside {[-4'sd3:4'sd1]};",
        "assign y = a>=13 || a<=1;",
    );
}

#[test]
fn inside_rejects_nonbinary_bounds_and_unpacked_members() {
    for set in ["[4'bx100:4'd7]", "[4'd2:4'bz001]", "members"] {
        let src = format!(
            "module m(input logic [3:0] a, input logic [3:0] members [0:1], output logic y);
            assign y = a inside {{{set}}}; endmodule"
        );
        let err = import(&src, "m").unwrap_err();
        assert_eq!(err.code, "E_UNSUPPORTED", "{set}: {err}");
        assert_eq!(err.span.unwrap().line, 2);
    }
}

#[test]
fn inside_limits_members_not_range_cardinality() {
    let set = vec!["4'd0"; 16_385].join(",");
    let src = format!("module m(input [3:0] a,output y); assign y = a inside {{{set}}}; endmodule");
    let err = import(&src, "m").unwrap_err();
    assert_eq!(err.code, "E_LIMIT");
    assert!(err.message.contains("operator expansion limit"));
}

#[test]
fn runtime_cases_prove_exclusion_and_coverage() {
    equivalent(
        "always_comb unique case(a[3:2]) a[1:0]:y=1; ~a[1:0]:y=clk; default:y=0; endcase",
        "assign y=(a[3:2]==a[1:0]) || (clk && (a[3:2]==~a[1:0]));",
    );
    equivalent(
        "always_comb unique case(1'b1) a[0], a[0]: y=a[2]; !a[0]: y=a[3]; endcase",
        "assign y=a[0]?a[2]:a[3];",
    );
    equivalent(
        "always_comb begin logic t; t=a[0]; t=t^a[1]; unique case(t) a[1]: y=0; ~a[1]: y=1; endcase end",
        "assign y=a[0];",
    );
    equivalent(
        "always_comb begin y=a[3]; unique0 case(1'b1) a[0]&a[1]:y=a[2]; a[0]&~a[1]:y=0; endcase end",
        "assign y=a[0]?(a[1]?a[2]:1'b0):a[3];",
    );
    equivalent(
        "always_comb priority case(1'b1) a[0]:y=a[2]; a[1]:y=a[3]; !a[0]:y=0; endcase",
        "assign y=a[0]?a[2]:a[1]?a[3]:1'b0;",
    );
    equivalent(
        "always_ff @(posedge clk) unique case(1'b1) y:y<=a[0]; !y:y<=a[1]; endcase",
        "always_ff @(posedge clk) y<=y?a[0]:a[1];",
    );
}

#[test]
fn invalid_runtime_qualifiers_fail_before_publication() {
    for (qualifier, labels, reason) in [
        ("unique", "a[0]:y=0; a[1]:y=1; default:y=0;", "overlapping"),
        ("unique0", "a[0]:y=0; a[1]:y=1;", "overlapping"),
        ("unique", "a[0]:y=1;", "coverage"),
        ("priority", "a[0]:y=0; a[1]:y=1;", "coverage"),
    ] {
        let src = format!(
            "module m(input [3:0] a, output logic y);
          always_comb begin y=0; {qualifier} case(1'b1) {labels} endcase end endmodule"
        );
        let err = import(&src, "m").unwrap_err();
        assert_eq!(err.code, "E_UNSUPPORTED");
        assert!(err.message.contains(reason), "{err}");
        assert_eq!(err.span.unwrap().line, 2);
    }
    let err = import(
        "module m(input a,output logic y); always_comb unique0 case(1'b1) a:y=1; endcase endmodule",
        "m",
    )
    .unwrap_err();
    assert_eq!(err.code, "E_LATCH");
}

#[test]
fn runtime_case_respects_proof_limits() {
    let src = include_str!("../../../benchmarks/r31/unique_select.sv");
    let d = slang_frontend::typed_rtl("case.sv", src, "unique_select")
        .unwrap()
        .finish()
        .unwrap();
    let limits = Limits {
        max_decisions: 0,
        ..Limits::default()
    };
    let err = rtl_lower::lower_with_limits(&d, limits).unwrap_err();
    assert_eq!(err.code, "E_LIMIT");
    assert_eq!(err.span.unwrap().line, 4);
    rtl_lower::lower(&d).unwrap();
}

#[test]
fn unrolled_guards_select_only_live_reads_and_writes() {
    compare(
        include_str!("../../../benchmarks/r31/guarded_index.sv"),
        "module guarded_index(input [7:0] data, output [31:0] y);
         assign y={27'b0,data[7:3]}; endmodule",
        "guarded_index",
    );
    equivalent(
        "always_comb begin
            y=0;
            for (int i=0; i<6; i++)
                if (i < 2) y=y^clk;
                else y=y^a[i-2];
        end",
        "assign y=^a;",
    );
    equivalent(
        "always_comb begin
            y=0;
            for (int i=0; i<4; i++) begin
                for (int j=0; j<2; j++)
                    if (i+j < 4) y=y^a[i+j];
                if (i) y=y^a[i-1];
            end
        end",
        "assign y=a[1]^a[2];",
    );
}

#[test]
fn live_or_runtime_guarded_invalid_indices_still_fail() {
    for guard in ["i == 0", "en"] {
        let src = format!(
            "module m(input en, output logic [3:0] y);
            always_comb begin
                y=0;
                for (int i=0; i<4; i++)
                    if ({guard}) y[i-1]=1;
            end endmodule"
        );
        let err = import(&src, "m").unwrap_err();
        assert_eq!(err.code, "E_WIDTH", "{err}");
        assert_eq!(err.span.unwrap().line, 5);
    }
}

#[test]
fn guarded_cases_check_only_the_executed_branch() {
    compare(
        include_str!("../../../benchmarks/r31/guarded_case.sv"),
        "module guarded_case(input [3:0] a, output y);
         assign y=(a[0]^a[1]) ? (a[0]?a[2]:~a[2]) : a[3]; endmodule",
        "guarded_case",
    );
    equivalent(
        "always_comb begin logic t; t=a[0]; y=0;
            if(t) y=clk; else begin
                t=a[1];
                unique case(1'b1) a[0]:y=0; t:y=1; default:y=0; endcase
            end end",
        "assign y=a[0]?clk:a[1];",
    );
    equivalent(
        "always_comb if(a<2) unique case(a) 0:y=clk; 1:y=1; endcase else y=0;",
        "assign y=a<2?(clk|a[0]):1'b0;",
    );
    equivalent(
        "always_comb if(a!=1) unique case(a) 1:y=clk; 1:y=1; default:y=0; endcase else y=1;",
        "assign y=a==1;",
    );
    equivalent(
        "always_comb priority case(1'b1)
           a[0]:y=clk;
           a[1]: unique case(1'b1) a[0]:y=0; a[1]:y=a[2]; endcase
           default: priority case(1'b1) !a[0]&&!a[1]:y=a[3]; endcase
         endcase",
        "assign y=a[0]?clk:(a[1]?a[2]:a[3]);",
    );
    equivalent(
        "always_comb case(a[0])
            0:y=a[2];
            1:unique case(1'b1) a[0]:y=clk; !a[0]&&a[1]:y=0; endcase
         endcase",
        "assign y=a[0]?clk:a[2];",
    );
}

#[test]
fn case_paths_include_early_returns_and_extracted_reset() {
    equivalent(
        "function automatic logic f(input logic [3:0] v);
             if (v[0]&v[1]) return v[3];
             unique case (1'b1) v[0]:return v[2]; v[1]:return 1; default:return 0; endcase
         endfunction
         assign y=f(a);",
        "assign y=a[0]?(a[1]?a[3]:a[2]):a[1];",
    );
    compare(
        "module m(input clk,rn,d,output logic y);
         always_ff @(posedge clk or negedge rn)
           if(!rn) y<=0; else unique case(1'b1) rn:y<=d; endcase endmodule",
        "module m(input clk,rn,d,output logic y);
         always_ff @(posedge clk or negedge rn) if(!rn) y<=0; else y<=d; endmodule",
        "m",
    );
}

#[test]
fn reachable_violations_keep_source_and_do_not_inherit_sibling_guards() {
    for prefix in ["if (en)", "if (!en) y=0; else", "if (!(a&b)) y=0;"] {
        let src = format!(
            "module m(input a,b,en,output logic y);
            always_comb begin y=0; {prefix}
              unique case (1'b1)
                a:y=1;
                b:y=0;
                default:y=en;
              endcase
            end endmodule"
        );
        let err = import(&src, "m").unwrap_err();
        assert_eq!(err.code, "E_UNSUPPORTED", "{err}");
        assert!(err.message.contains("overlapping"), "{err}");
        assert_eq!(err.span.unwrap().line, 3);
        assert!(err.notes[0].contains("control.sv:4:"));
        assert!(err.notes[1].contains("control.sv:5:"));
    }
    let err = import(
        "module m(input a,b,output logic y);
        always_comb if(a) priority case(1'b1) b:y=1; endcase else y=0; endmodule",
        "m",
    )
    .unwrap_err();
    assert!(err.message.contains("coverage"), "{err}");
}
