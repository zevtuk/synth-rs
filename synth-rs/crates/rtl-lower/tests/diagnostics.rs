#![cfg(feature = "slang")]
use passes::equiv::{compare_lowerings, sat::Limits};

#[test]
fn no_assumption_or_control_flow_change() {
    let reference = "module m(input a,b,output logic y); assign y=b; endmodule";
    let ast = sv_frontend::parse_file("ref.sv", reference).unwrap();
    let flat = elaborate::elaborate_top(&ast, "m").unwrap();
    // If the diagnostic were deleted without a placeholder, the following
    // assignment would become conditional. No input combination is excluded.
    let src = r#"module m(input a,b,output logic y);
    always_comb begin
        y=a;
        if (a)
        // pragma translate_off
        assume (b == 1'b1) else $error("b");
        // pragma translate_on
        y=b;
    end
    endmodule"#;
    let rtl = slang_frontend::typed_rtl("guard.sv", src, "m")
        .unwrap()
        .finish()
        .unwrap();
    let hw = rtl_lower::lower(&rtl).unwrap();
    compare_lowerings(&flat, &hw.net, Limits::default()).unwrap();
}
