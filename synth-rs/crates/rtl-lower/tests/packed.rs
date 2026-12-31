#![cfg(feature = "slang")]
use ir::WordNetlist;
use passes::equiv::{compare_lowerings, sat::Limits};
use rtl_ir::IrError;

fn packed(src: &str, top: &str) -> Result<WordNetlist, IrError> {
    let design = slang_frontend::typed_rtl("packed.sv", src, top)?.finish()?;
    Ok(rtl_lower::lower(&design)?.net)
}

fn reference(src: &str, top: &str) -> WordNetlist {
    let ast = sv_frontend::parse_file("reference.sv", src).unwrap();
    elaborate::elaborate_top(&ast, top).unwrap()
}

#[test]
fn packet_matches_flat_slices_and_detects_reversal() {
    let net = packed(include_str!("../../../benchmarks/r15/packet.sv"), "packet").unwrap();
    let src = include_str!("../../../benchmarks/r15/expanded.sv");
    compare_lowerings(&reference(src, "packet"), &net, Limits::default()).unwrap();
    let reversed = src.replace("~data[5:3]", "~{data[3],data[4],data[5]}");
    let error =
        compare_lowerings(&reference(&reversed, "packet"), &net, Limits::default()).unwrap_err();
    eprintln!("{error}");
    assert!(error.message.contains("replayed counterexample") && error.message.contains("edited"));
}

fn compare(body: &str, expected: &str) {
    let module = |s: &str| format!("module m(input a,b,en,output [1:0] y); {s} endmodule");
    let net = packed(&module(body), "m").unwrap();
    compare_lowerings(&reference(&module(expected), "m"), &net, Limits::default()).unwrap();
}

#[test]
fn fields_aliases_arrays_and_blocking_order() {
    compare(
        "typedef struct packed {logic hi,lo;} pair_t; pair_t p;
        always_comb begin if(en) p.hi=a; else p.hi=b; p.lo=~p.hi; end assign y=p;",
        "assign y={en?a:b, ~(en?a:b)};",
    );
    compare(
        "typedef struct packed {logic hi,lo;} pair_t; pair_t [0:1] p;
        assign p[0]='{lo:a,hi:b}; assign p[1]='{a,b}; assign y={p[0].hi,p[1].hi};",
        "assign y={b,a};",
    );
    compare(
        "typedef union packed {logic [1:0] raw; logic [0:1] rev;} u_t;
        u_t u; assign u.rev[0]=a; assign u.raw[0]=b; assign y=u.raw;",
        "assign y={a,b};",
    );
    compare(
        "typedef struct packed signed {logic x,z;} pair_t; pair_t p;
        assign p='{x:a,default:b}; assign y=p;",
        "assign y={a,b};",
    );
}

#[test]
fn nonblocking_fields_preserve_q_and_pending_writes() {
    let module = |s: &str| format!("module m(input clk,a,en,output [1:0] y); {s} endmodule");
    let net = packed(
        &module(
            "typedef struct packed {logic hi,lo;} pair_t; pair_t q;
        always_ff @(posedge clk) begin if(en) q.hi<=a; q.lo<=q.hi; end assign y=q;",
        ),
        "m",
    )
    .unwrap();
    let expected = reference(
        &module(
            "logic [1:0] q;
        always_ff @(posedge clk) q<={en?a:q[1],q[1]}; assign y=q;",
        ),
        "m",
    );
    assert_eq!(
        compare_lowerings(&expected, &net, Limits::default()).unwrap(),
        2
    );
}

#[test]
fn packed_rejections() {
    for (body, code) in [
        ("typedef union packed {logic [1:0] x; logic z;} u_t; u_t v; assign y=v.z;", "E_SLANG"),
        ("typedef struct packed {logic h,l;} s; s v; assign v='{h:a,h:b,l:b}; assign y=v.h;", "E_SLANG"),
        ("typedef union packed {logic [1:0] x,z;} u; wire u v; assign v.x={a,b}; assign v.z[0]=a; assign y=v.x[0];", "E_MULTIDRIVER"),
        ("typedef struct packed {logic h,l;} s; s v; always_comb begin v.h=a; v.l=v.l; end assign y=v.l;", "E_LATCH"),
        ("typedef struct packed {logic h,l;} s; s v; always_comb begin if(a) v.h=b; v.l=b; end assign y=v.h;", "E_LATCH"),
    ] {
        let err = packed(&format!("module m(input a,b,output y); {body} endmodule"), "m").unwrap_err();
        assert_eq!(err.code, code, "{err}");
        assert_eq!(err.span.unwrap().file.as_ref(), "packed.sv");
    }
}

#[test]
fn independent_lanes_sample_old_q_and_reset_without_a_clock() {
    use passes::{sequential::step_event, BitLowerPass};
    let net = packed(
        "module m(input ca,cb,rn,r,load,output logic signed [3:0] q);
          always_ff @(posedge ca or negedge rn)
            if (!rn) begin q[2]<=1; q[0]<=0; end
            else if(load) begin q[0]<=q[1]; q[2]<=q[3]; q[0]<=~q[1]; end
          always_ff @(negedge cb or posedge r)
            if (r) begin q[1]<=1; q[3]<=0; end
            else begin q[1]<=q[2]; q[3]<=q[0]; end
        endmodule",
        "m",
    )
    .unwrap();
    let (bits, stats) = BitLowerPass::default().run(&net).unwrap();
    assert_eq!(stats.registers, 4);
    let mut state = vec![false; 4];
    let mut before = [false, true, true, false, false];
    for (after, expected) in [
        ([false, true, false, false, false], 0b0100),
        ([false, true, true, true, false], 0b0110),
        ([true, true, true, false, false], 0b0110),
        ([false, true, true, false, true], 0b0110),
        ([true, false, true, false, true], 0b0010),
        ([false, true, true, false, true], 0b0010),
        ([false, false, true, false, true], 0b0000),
        ([true, false, true, false, true], 0b0001),
    ] {
        let sample = step_event(&bits, &state, &before, &after).unwrap();
        assert_eq!(
            sample.outputs,
            (0..4).map(|i| expected & (1 << i) != 0).collect::<Vec<_>>()
        );
        state = sample.state;
        before = after;
    }
}

#[test]
fn shared_register_rejects_conflicts_gaps_and_incomplete_async_reset() {
    for (first, second, code) in [
        ("q[2:0]<=d[2:0];", "q[3:2]<=d[3:2];", "E_MULTIDRIVER"),
        ("q[0]<=d[0];", "q[3:2]<=d[3:2];", "E_UNDRIVEN"),
        (
            "if(!rn) q[0]<=0; else q[1:0]<=d[1:0];",
            "q[3:2]<=d[3:2];",
            "E_RESET",
        ),
    ] {
        let event = if code == "E_RESET" {
            " or negedge rn"
        } else {
            ""
        };
        let src = format!(
            "module m(input clk,rn,input [3:0] d,output logic [3:0] q);
            always @(posedge clk{event}) {first}
            always @(posedge clk) {second}
            endmodule"
        );
        let err = packed(&src, "m").unwrap_err();
        assert_eq!(err.code, code, "{err}");
        assert!(err.span.is_some());
    }
}

#[test]
fn adjacent_lane_writes_merge_and_sync_reset_waits_for_edge() {
    use passes::{sequential::step_event, BitLowerPass};
    let net = packed(
        "module m(input clk,r,output logic [3:0] q);
          always_ff @(posedge clk)
            if (r) begin q[3]<=1; q[2]<=0; q[2]<=1; end
            else q[3:2]<=q[1:0];
          always_ff @(posedge clk)
            if (r) q[1:0]<=2'b01; else q[1:0]<=q[3:2];
        endmodule",
        "m",
    )
    .unwrap();
    assert_eq!(
        net.module
            .cells
            .iter()
            .filter(|c| matches!(c.kind, ir::CellKind::Dff { .. }))
            .count(),
        2
    );
    let (bits, _) = BitLowerPass::default().run(&net).unwrap();
    let idle = step_event(&bits, &[false; 4], &[false, false], &[false, true]).unwrap();
    assert_eq!(idle.outputs, [false; 4]);
    let reset = step_event(&bits, &idle.state, &[false, true], &[true, true]).unwrap();
    assert_eq!(reset.outputs, [true, false, true, true]);
    let swapped = step_event(&bits, &reset.state, &[false, false], &[true, false]).unwrap();
    assert_eq!(swapped.outputs, [true, true, true, false]);
}

#[test]
fn disjoint_combinational_writers_preserve_blocking_reads() {
    compare(
        "typedef struct packed {logic hi,lo;} pair_t; pair_t p, y_local;
         assign p.lo=b;
         always_comb begin p.hi=a; if(en) p.hi=~p.hi; y_local=p; end
         assign y=y_local;",
        "assign y={en?~a:a,b};",
    );
    compare(
        "logic [0:1] p;
         always_comb p[0]=p[1]^a;
         always_comb p[1]=en?b:a;
         assign y=p;",
        "assign y={(en?b:a)^a,en?b:a};",
    );
}

#[test]
fn split_combinational_drivers_reject_conflicts_and_missing_values() {
    for (body, code) in [
        ("assign p[0]=p[1]; always_comb p[2:1]={b,p[0]};", "E_LOOP"),
        (
            "assign p[0]=a; always_comb begin p[2]=b; if(en) p[1]=b; end",
            "E_LATCH",
        ),
        ("assign p[0]=a; always_comb if(en) p[1]=b;", "E_LATCH"),
        ("assign p[0]=a; always_comb p[1]=p[1]^b;", "E_LATCH"),
        ("assign p[0]=a; always_comb p[0]=b;", "E_MULTIDRIVER"),
        ("always_comb p[0]=a; always_comb p[0]=b;", "E_MULTIDRIVER"),
        (
            "assign p[0]=a; always_ff @(posedge en) p[1]<=b;",
            "E_MULTIDRIVER",
        ),
        ("always_comb p[0]=a; always_comb p[1]=b;", "E_UNDRIVEN"),
    ] {
        let src = format!(
            "module m(input a,b,en,output [2:0] y); logic [2:0] p; {body} assign y=p; endmodule"
        );
        let err = packed(&src, "m").unwrap_err();
        assert_eq!(err.code, code, "{body}: {err:?}");
    }
}

#[test]
fn constant_selection_crosses_hierarchy_and_case_comparisons() {
    let src = "module leaf(input en, input [1:0] data, fallback, output logic [1:0] q);
        always_comb unique case (1'b1)
          en: q=fallback;
          default: q=data;
        endcase
        endmodule
        module m(input a,b,en,output [1:0] y);
          wire [1:0] absent;
          wire off;
          leaf u(off,{b,a},absent,y);
          assign off=1'b0;
        endmodule";
    let net = packed(src, "m").unwrap();
    let expected = reference(
        "module m(input a,b,en,output [1:0] y); assign y={b,a}; endmodule",
        "m",
    );
    compare_lowerings(&expected, &net, Limits::default()).unwrap();
    assert_eq!(
        packed(&src.replace("off=1'b0", "off=en"), "m")
            .unwrap_err()
            .code,
        "E_UNDRIVEN"
    );
}

#[test]
fn floating_data_cannot_reach_state_or_case_obligations() {
    for body in [
        "always_ff @(posedge clk) q<=missing; assign y=a;",
        "always_ff @(posedge clk) if(missing) q<=a; assign y=a;",
        "always_comb unique case (1'b1) missing:y=a; a:y=a; default:y=a; endcase",
        "always_comb if(missing) unique case(1'b1) clk:y=a; a:y=a; default:y=a; endcase else y=a;",
        "assign y=missing ? a : ~a;",
        "assign y=1'b1 ? missing : a;",
        "assign y=1'b0 ? missing : (a ^ missing);",
    ] {
        let src =
            format!("module m(input clk,a,output logic y); logic missing,q; {body} endmodule");
        let error = packed(&src, "m").unwrap_err();
        assert_eq!(error.code, "E_UNDRIVEN", "{body}: {error}");
        assert!(error.message.contains("missing"), "{body}: {error}");
    }
}
