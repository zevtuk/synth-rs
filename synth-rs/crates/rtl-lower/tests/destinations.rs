use passes::equiv::{compare_lowerings, sat::Limits};
use rtl_ir::{Design, IrError};
use rtl_lower::Hardware;

fn native(src: &str, top: &str) -> Result<Design, IrError> {
    let ast = sv_frontend::parse_file("update.sv", src).unwrap();
    elaborate::typed_rtl(&ast, top, &[("update.sv", src)])
}

fn lower(d: Design) -> Result<Hardware, IrError> {
    rtl_lower::lower(&d.finish()?)
}

fn check(src: &str, top: &str, test: impl Fn(Result<Hardware, IrError>)) {
    test(native(src, top).and_then(lower));
    #[cfg(feature = "slang")]
    test(slang_frontend::typed_rtl("update.sv", src, top).and_then(lower));
}

fn prove(src: &str, top: &str, flat: &str) {
    let reference = lower(native(flat, top).unwrap()).unwrap();
    check(src, top, |result| {
        compare_lowerings(&reference.net, &result.unwrap().net, Limits::default()).unwrap();
    });
}

#[test]
fn old_index_with_arithmetic() {
    prove(
        include_str!("../../../benchmarks/r77/update.sv"),
        "update",
        include_str!("../../../benchmarks/r77/expanded.sv"),
    );
}

#[test]
fn sample_rhs_and_ascending_destination_before_blocking_stores() {
    let src = "module m(input i,a,input [0:1] b,output logic idx,output logic [0:1] y);
        always_comb begin idx=i; y=b; {idx,{y[idx]}}={a,idx}; end endmodule";
    prove(
        src,
        "m",
        &src.replace(
            "{idx,{y[idx]}}={a,idx};",
            "if(i) y[1]=i; else y[0]=i; idx=a;",
        ),
    );
}

#[test]
fn sign_extend_once_before_splitting() {
    let src =
        "module m(input i,input signed [1:0] a,output logic signed [1:0] s,output logic [1:0] y);
        always_comb begin y=0; {s,y[i]}=a; end endmodule";
    prove(
        src,
        "m",
        &src.replace(
            "{s,y[i]}=a;",
            "s={a[1],a[1]}; if(i) y[1]=a[0]; else y[0]=a[0];",
        ),
    );
}

#[test]
fn arbitrary_startup_state_and_nonblocking_update() {
    let src = "module m(input clk,i,a,output logic idx,output logic [1:0] y);
        always_ff @(posedge clk) {idx,y[idx]}<={i,a}; endmodule";
    prove(
        src,
        "m",
        &src.replace(
            "{idx,y[idx]}<={i,a};",
            "begin idx<=i; if(idx) y[1]<=a; else y[0]<=a; end",
        ),
    );
}

#[test]
fn repeated_whole_scalar_uses_yosys_order() {
    let src = "module m(input [1:0] a,output logic y); always_comb {y,y}=a; endmodule";
    prove(src, "m", &src.replace("{y,y}=a", "y=a[0]"));
}

#[test]
fn reject_aliases_incomplete_writes_and_out_of_bounds() {
    for (body, code) in [
        ("y=0; {y[i],y[1]}=a;", "E_MULTIDRIVER"),
        ("y=0; {y[i],y[j]}=a;", "E_MULTIDRIVER"),
        ("y=0; {y[0],y[0]}=a;", "E_MULTIDRIVER"),
        ("y[i]=j;", "E_LATCH"),
        ("y=0; {y[i*2],y[1]}=a;", "E_WIDTH"),
    ] {
        let src = format!(
            "module m(input i,j,input [1:0] a,output logic [1:0] y);
            always_comb begin {body} end endmodule"
        );
        check(&src, "m", |r| {
            let e = r.unwrap_err();
            assert_eq!(e.code, code, "{body} {e:?}");
        });
    }
}

#[test]
fn expansion_is_bounded_before_building_cases() {
    let src = "module m(input [14:0] i,input [1:0] a,output logic [32767:0] y,output logic s);
        always_comb begin y=0; {y[i],s}=a; end endmodule";
    check(src, "m", |r| {
        let e = r.unwrap_err();
        assert_eq!(e.code, "E_LIMIT", "{e:?}");
    });
}

#[test]
fn narrow_product_wraps_before_selection() {
    let src = "module m(input [1:0] i, input [3:0] a, output logic [5:0] y, output logic flag);
        always_comb begin y=0; {y[i*2'd2+:2],flag}=a; end endmodule";
    prove(
        src,
        "m",
        &src.replace(
            "{y[i*2'd2+:2],flag}=a;",
            "if(i[0]) y[3:2]=a[2:1]; else y[1:0]=a[2:1]; flag=a[0];",
        ),
    );
}
