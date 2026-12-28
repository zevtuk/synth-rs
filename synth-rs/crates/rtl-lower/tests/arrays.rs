#![cfg(feature = "slang")]
use passes::equiv::{compare_lowerings, sat::Limits};
use rtl_ir::IrError;
use rtl_lower::Hardware;

fn import(src: &str, top: &str) -> Result<Hardware, IrError> {
    let design = slang_frontend::typed_rtl("arrays.sv", src, top)?.finish()?;
    rtl_lower::lower(&design)
}

fn compare(src: &str, flat: &str, top: &str) {
    let ast = sv_frontend::parse_file("expanded.sv", flat).unwrap();
    let reference = elaborate::elaborate_top(&ast, top).unwrap();
    let hw = import(src, top).unwrap();
    compare_lowerings(&reference, &hw.net, Limits::default()).unwrap();
}

#[test]
fn arrays_and_overlapping_writes_match_muxes() {
    let src = include_str!("../../../benchmarks/r16/arrays.sv");
    let flat = include_str!("../../../benchmarks/r16/expanded.sv");
    compare(src, flat, "arrays");
    compare(&src.replace("index_t'(pos)", "pos"), flat, "arrays");
}

#[test]
fn flattened_top_ports_and_positional_whole_array_copy() {
    compare("module m(input logic signed [1:0] a [0:1][1:0], output logic signed [1:0] y [1:0][0:1], output [3:0] z);
        always_comb y=a; assign z=y[1][0]; endmodule",
        "module m(input [7:0] a, output [7:0] y,output [3:0] z); assign y=a; assign z={{2{a[7]}},a[7:6]}; endmodule","m");
}

#[test]
fn guarded_ternary_and_descending_window() {
    compare(
        "module m(input [4:0] d,input [2:0] i,output [1:0] y);
        assign y=(i>=1 && i<5) ? d[i -: 2] : 2'b00; endmodule",
        "module m(input [4:0] d,input [2:0] i,output [1:0] y);
        assign y=i==1?d[1:0]:i==2?d[2:1]:i==3?d[3:2]:i==4?d[4:3]:2'b00; endmodule",
        "m",
    );
}

#[test]
fn nonblocking_priority_and_memory_contract() {
    compare(
        "module m(input clk,i,d,output logic [1:0] q);
        always_ff @(posedge clk) begin q[i]<=d; q[0]<=q[1]; end endmodule",
        "module m(input clk,i,d,output logic [1:0] q);
        always_ff @(posedge clk) q<={i?d:q[1],q[1]}; endmodule",
        "m",
    );
    let hw = import(include_str!("../../../examples/memory.sv"), "memory").unwrap();
    assert_eq!(hw.rows.len(), 8);
    assert!(hw.memory_proof.is_some());
}

#[test]
fn unsafe_indices_and_variable_width_fail_closed() {
    for (body, code) in [
        ("assign y=d[i];", "E_WIDTH"),
        ("wire bits[0:4]; assign y=bits[i];", "E_WIDTH"),
        ("assign y=i<5 ? d[i] : d[i];", "E_WIDTH"),
        ("assign y=i<5 ? d[$signed(i)] : 0;", "E_WIDTH"),
        ("assign y=i<6 ? d[i] : 0;", "E_WIDTH"),
        ("assign y=i<5 ? d[i +: 2] : 0;", "E_WIDTH"),
        ("assign y=i>=5 ? d[i] : 0;", "E_WIDTH"),
        ("assign y=i<5 ? d[j] : 0;", "E_WIDTH"),
        ("assign y=d[0 +: i];", "E_SLANG"),
        ("always_comb begin y=0; y[i]=d[0]; end", "E_WIDTH"),
        (
            "always_comb begin y=0; if (i<5) y[i +: 2]=d[1:0]; end",
            "E_WIDTH",
        ),
        (
            "logic [2:0] k; always_comb begin k=i; y=0; if(k<5) begin k=j; y[k]=d[0]; end end",
            "E_WIDTH",
        ),
        ("logic [7:0] big [0:255][0:255]; assign y=0;", "E_LIMIT"),
    ] {
        let src = format!(
            "module m(input [4:0] d,input [2:0] i,j,output logic [4:0] y); {body} endmodule"
        );
        let err = import(&src, "m").unwrap_err();
        assert_eq!(err.code, code, "{body}: {err}");
        assert_eq!(err.span.unwrap().file.as_ref(), "arrays.sv");
    }
}

#[test]
fn runtime_row_column_and_bit_writes() {
    compare(
        "module m(input [7:0] data,input a,b,c,d,output [7:0] y);
        logic [1:0] v[1:0][1:0];
        always_comb begin
            v[0][0]=data[1:0]; v[0][1]=data[3:2];
            v[1][0]=data[5:4]; v[1][1]=data[7:6];
            v[a][b][c]=d;
        end
        assign y={v[1][1],v[1][0],v[0][1],v[0][0]}; endmodule",
        "module m(input [7:0] data,input a,b,c,d,output [7:0] y);
         wire [7:0] mask=8'd1 << {a,b,c};
         assign y=(data & ~mask) | ({8{d}} & mask); endmodule",
        "m",
    );
}
