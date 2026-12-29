#![cfg(feature = "slang")]
use passes::equiv::{compare_lowerings, sat::Limits};
use slang_frontend::{project, Options};

fn lower(src: &str, top: &str) -> Result<rtl_lower::Hardware, rtl_ir::IrError> {
    let options = Options {
        settled: true,
        ..Default::default()
    };
    rtl_lower::lower(&project(&[("settled.sv", src)], top, &options)?.finish()?)
}

#[test]
fn settled_matches_binary_reference() {
    let source = include_str!("../../../benchmarks/r29/settled.sv");
    let hw = lower(source, "settled").unwrap();
    let reference = "module settled(input [3:0] a,input b,output [3:0] y,output flag);
        assign y={2'b11,a[1:0]};assign flag=a[0]^b;endmodule";
    let ast = sv_frontend::parse_file("reference.sv", reference).unwrap();
    let flat = elaborate::elaborate_top(&ast, "settled").unwrap();
    assert_eq!(
        compare_lowerings(&flat, &hw.net, Limits::default()).unwrap(),
        0
    );
    for delay in [0, 32768, 65535] {
        lower(
            &source
                .replace("#2 ", &format!("#{delay} "))
                .replace("synopsys", "pragma"),
            "settled",
        )
        .unwrap();
    }
}

#[test]
fn settled_rejections() {
    for body in [
        "assign y=a & 1'bx;",
        "assign y=1'bz | a;",
        "assign y=1'bx & 1'bx;",
        "assign y=(a & 1'bx) ^ (a & 1'bx);",
        "assign y=1'bx === 1'bx;",
        "assign (highz0,strong1) y=a;",
        "buf (weak0,highz1) g(y,a);",
        "assign #65536 y=a;",
        "assign #(-1) y=a;",
        "assign #(1,2) y=a;",
        "wor w; assign w=a; assign y=w;",
        "reg q;always @(posedge a) q<=a;assign y=q;",
        "\n// pragma translate_off\nassign y=~a;\n// pragma translate_on\nassign y=a;",
        "\n// pragma translate_off\n// synopsys translate_on\nassign y=a;",
        "assign y=a; // synthesis full_case\n",
    ] {
        let src = format!("module m(input a,output y);{body} endmodule");
        let err = lower(&src, "m").unwrap_err();
        assert_eq!(err.code, "E_UNSUPPORTED", "{body}: {err}");
        assert!(err.span.is_some());
    }
    for (body, code) in [
        (
            "assign (weak0,weak1) y=a;assign (strong0,strong1) y=~a;",
            "E_MULTIDRIVER",
        ),
        ("wire w;assign #1 w=~w;assign y=w;", "E_LOOP"),
    ] {
        let src = format!("module m(input a,output y);{body} endmodule");
        assert_eq!(lower(&src, "m").unwrap_err().code, code);
    }
}

#[test]
fn independent_bit_masks() {
    // Every two-bit literal pair over the four-state alphabet. An unknown
    // survives AND unless its partner is zero, and OR unless it is one.
    let digits = ['0', '1', 'x', 'z'];
    for op in ['&', '|'] {
        for i in 0..256 {
            let [a, b, c, d] = std::array::from_fn(|j| digits[(i >> (2 * j)) & 3]);
            let literal = format!("2'b{a}{b} {op} 2'b{c}{d}");
            let src = format!("module m(output [1:0] y);assign y={literal};endmodule");
            let visible = |x: char, y: char| {
                let control = if op == '&' { '0' } else { '1' };
                x != control && y != control && (!x.is_ascii_digit() || !y.is_ascii_digit())
            };
            assert_eq!(
                lower(&src, "m").is_err(),
                visible(a, c) || visible(b, d),
                "{literal}"
            );
        }
    }
}
