#![cfg(feature = "slang")]
use passes::equiv::{compare_lowerings, sat::Limits};
use rtl_ir::IrError;
use rtl_lower::Hardware;

fn import(src: &str, top: &str) -> Result<Hardware, IrError> {
    let design = slang_frontend::typed_rtl("calls.sv", src, top)?.finish()?;
    rtl_lower::lower(&design)
}

fn compare(src: &str, flat: &str, top: &str) {
    let ast = sv_frontend::parse_file("expanded.sv", flat).unwrap();
    let reference = elaborate::elaborate_top(&ast, top).unwrap();
    let hw = import(src, top).unwrap();
    compare_lowerings(&reference, &hw.net, Limits::default()).unwrap();
}

#[test]
fn independent_calls_and_early_copy_back() {
    compare(
        include_str!("../../../benchmarks/r19/calls.sv"),
        include_str!("../../../benchmarks/r19/expanded.sv"),
        "calls",
    );
}

fn equivalent(body: &str, expanded: &str) {
    let module = |code: &str| {
        format!("module m(input clk,input [3:0] a,b,output logic [3:0] y); {code} endmodule")
    };
    compare(&module(body), &module(expanded), "m")
}

#[test]
fn nested_task_and_disjoint_slices() {
    equivalent(
        "task automatic pair(input logic [1:0] d,output logic [1:0] u,v);
        u=d; v=~d; endtask
        task automatic outer(input logic [3:0] d,output logic [3:0] r);
        pair(d[1:0],r[3:2],r[1:0]); endtask
        always_comb outer(a,y);",
        "assign y={a[1:0],~a[1:0]};",
    );
}

#[test]
fn value_arguments_snapshot_before_copy_back() {
    equivalent("function automatic logic [3:0] f(input logic [3:0] x, inout logic [3:0] z, output logic [3:0] t);
        t=z; z=x; return t^x; endfunction
        always_comb begin logic [3:0] t,u; t=b; y=f(a,t,u); y=y+t+u; end",
        "assign y=(b^a)+a+b;");
    equivalent(
        "task automatic swap(input logic [3:0] d,inout logic [3:0] z);
        z=~z; z=z^d; endtask
        always_comb begin y=a; swap(y,y); end",
        "assign y=(~a)^a;",
    );
    equivalent(
        "task automatic extend(input logic signed [1:0] d,output logic signed [2:0] z);
        z=d; endtask
        always_comb extend(a[1:0],y);",
        "assign y={{2{a[1]}},a[1:0]};",
    );
}

#[test]
fn calls_read_current_locals_and_pre_edge_registers() {
    equivalent(
        "function automatic logic [3:0] f(input logic [3:0] x);
        f=x+4'd1;endfunction
        always_ff @(posedge clk) begin
        logic [3:0] t; t=f(a); y<=b; y<=f(t)^f(y);end",
        "always_ff @(posedge clk) y<=(a+4'd2)^(y+4'd1);",
    );
}

#[test]
fn returns_inside_loop_case_and_nested_if() {
    equivalent(
        "function automatic logic [3:0] f(input logic [3:0] v);
        for(int i=0;i<4;i++) if(v[i])return 4'(i);
        return 4'd4;endfunction assign y=f(a);",
        "assign y=a[0]?4'd0:a[1]?4'd1:a[2]?4'd2:a[3]?4'd3:4'd4;",
    );
    equivalent(
        "function automatic logic [3:0] f(input logic [3:0] x);
        case(x[1:0])
        0: if(x[2])return 4'd6;
        1: return x;
        default: if(x[3])return ~x;
        endcase
        return 4'd0;endfunction assign y=f(a);",
        "assign y=a[1:0]==0?(a[2]?4'd6:4'd0):a[1:0]==1?a:a[3]?~a:4'd0;",
    );
}

#[test]
fn unsupported_calls_point_to_caller() {
    for (decl,site,code,reason) in [
        ("task automatic t(output logic [1:0] x,z); x=0;z=1; endtask","always_comb t(y[2:1],y[1:0]);","E_UNSUPPORTED","disjoint"),
        ("task automatic t(output logic [3:0] x); #1 x=0; endtask","always_comb t(y);","E_UNSUPPORTED","Timed"),
        ("task automatic t(ref logic [3:0] x); x=0; endtask","always_comb t(y);","E_UNSUPPORTED","formal"),
        ("function automatic logic [3:0] f(input logic [3:0] x); static logic t; t=x[0]; return {4{t}};endfunction","assign y=f(a);","E_UNSUPPORTED","static"),
        ("function automatic logic [3:0] f(input logic [3:0] x); return f(x);endfunction","assign y=f(a);","E_UNSUPPORTED","recursive"),
        ("function automatic logic [3:0] f(input logic [3:0] x); y=x;return x;endfunction","always_comb y=f(a);","E_UNSUPPORTED","local"),
        ("task automatic t(input logic v,output logic [3:0] x); if(v)return; x=0;endtask","always_comb t(a[0],y);","E_LATCH","assignment"),
        ("function automatic logic [3:0] f(input logic [3:0] x); if(x[0])return x;endfunction","assign y=f(a);","E_LATCH","assignment"),
    ] {
        let src=format!("module m(input [3:0] a,output logic [3:0] y);\n{decl}\n{site}\nendmodule");
        let err=import(&src,"m").unwrap_err();
        assert_eq!(err.code,code,"{site}: {err}");
        assert!(err.message.contains(reason),"{site}: {err}");
        assert_eq!(err.span.unwrap().line,3,"{site}");
    }
}

#[test]
fn excessive_call_depth_and_ambiguous_side_effects_fail() {
    use std::fmt::Write;
    let mut src="module m(input a,output y); function automatic logic f0(input logic x); return ~x;endfunction\n".to_owned();
    for i in 1..35 {
        writeln!(
            src,
            "function automatic logic f{i}(input logic x); return f{}(x);endfunction",
            i - 1
        )
        .unwrap();
    }
    src.push_str("assign y=f34(a);endmodule");
    let err = import(&src, "m").unwrap_err();
    assert_eq!(err.code, "E_LIMIT", "{err}");
    assert_eq!(err.span.unwrap().line, 36);
    for stmt in ["y=f(a,y);", "y=a ? f(a,t) : a;"] {
        let src = format!(
            "module m(input a,output logic y);
            function automatic logic f(input logic x,output logic z); z=x; return ~x;endfunction
            always_comb begin logic t; {stmt} end endmodule"
        );
        let err = import(&src, "m").unwrap_err();
        assert_eq!(err.code, "E_UNSUPPORTED", "{err}");
        assert_eq!(err.span.unwrap().line, 3);
    }
}

#[test]
fn nested_diagnostics_preserve_the_call_chain() {
    for (expr, code) in [("tmp", "E_LATCH"), ("x/x", "E_UNSUPPORTED")] {
        let src = format!(
            "module m(input a, output y);
            function automatic logic inner(input logic x); logic tmp; return {expr};endfunction
            function automatic logic outer(input logic x); return inner(x);endfunction
            assign y=outer(a); endmodule"
        );
        let err = import(&src, "m").unwrap_err();
        assert_eq!(err.code, code, "{err}");
        assert_eq!(err.span.as_ref().unwrap().line, 2);
        for line in [3, 4] {
            assert!(
                err.to_string()
                    .contains(&format!("called from calls.sv:{line}:")),
                "{err}"
            );
        }
    }
}
