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
