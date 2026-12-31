#![cfg(feature = "slang")]
use slang_frontend::typed_rtl;

#[test]
fn only_unreferenced_private_runtime_initializers_can_be_discarded() {
    let import = |body: &str| {
        let src = format!("module m(input logic a,b, output logic y); {body} endmodule");
        typed_rtl("m.sv", &src, "m").and_then(|d| d.finish())
    };
    import("logic sink = a & b; assign y = a;").unwrap();
    for body in [
        "logic x = a & b; assign y = x;",
        "logic x = a; always_comb y = x;",
    ] {
        assert_eq!(import(body).err().unwrap().code, "E_STATE");
    }
    let src = "module m(input logic a, output logic y = a); endmodule";
    assert!(typed_rtl("m.sv", src, "m")
        .and_then(|d| d.finish())
        .is_err());
}

#[test]
fn loader_is_skipped_only_when_provably_inactive() {
    let import = |body: &str| {
        let src = format!(
            r#"module m #(parameter FileName="")(input logic en,output logic y);
           assign y=en;
           initial begin {body} end
         endmodule"#
        );
        typed_rtl("m.sv", &src, "m").and_then(|d| d.finish())
    };
    import(r#"if (FileName != "") begin $display("loading"); end"#).unwrap();
    for body in [
        r#"if (FileName == "") $display("active");"#,
        r#"if (FileName != "") $display("inactive"); else $display("active");"#,
        r#"if (FileName != "") $display("inactive"); $display("active");"#,
        r#"if (en != 0) $display("runtime");"#,
    ] {
        assert_eq!(import(body).err().unwrap().code, "E_UNSUPPORTED", "{body}");
    }
}
