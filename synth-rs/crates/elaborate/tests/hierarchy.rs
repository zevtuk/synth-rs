use elaborate::{elaborate, elaborate_top};
use ir::{CellKind, ExtendKind};
use sv_frontend::parse_file;

#[test]
fn generated_scopes_are_local_and_deterministic() {
    let src = "module m(input [3:0] a,output [3:0] y);
        generate genvar i;
        for(i=3;i>=0;i--) begin:outer
            localparam W=i+1;
            for(genvar j=0;j<2;j+=1) begin:inner
                wire [W-1:0] tmp;
                assign tmp=a[W-1:0];
                if (i==3 && j==1) assign y=tmp;
                else if(0) unknown dead();
            end
        end endgenerate endmodule";
    let file = parse_file("gen.sv", src).unwrap();
    let net = elaborate(&file).unwrap();
    assert_eq!(net, elaborate(&file).unwrap());
    let names: std::collections::BTreeSet<_> = net.module.signals.iter().map(|s| &s.name).collect();
    assert_eq!(names.len(), net.module.signals.len());
    for i in 0..4 {
        for j in 0..2 {
            let name = format!("outer[{i}].inner[{j}].tmp");
            let s = net.module.signals.iter().find(|s| s.name == name).unwrap();
            assert_eq!(s.width, i + 1);
        }
    }
}

#[test]
fn parameter_overrides_port_conversions_and_scope_restoration() {
    let src = "module child #(parameter W=2)(input signed [W-1:0] a, output signed [W-1:0] y);
        assign y=a; endmodule
        module top(input signed [3:0] a,output [7:0] b,c,output [3:0] y);
        child #(.W(5)) x(.y(b),.a(a));child #(3) z(a,c);
        assign y=a;endmodule";
    let net = elaborate_top(&parse_file("tree.sv", src).unwrap(), "top").unwrap();
    assert_eq!(net.module.ports.len(), 4);
    assert!(net
        .module
        .signals
        .iter()
        .any(|s| s.name == "x.y" && s.width == 5));
    assert!(net
        .module
        .signals
        .iter()
        .any(|s| s.name == "z.y" && s.width == 3));
    assert_eq!(
        net.module
            .cells
            .iter()
            .filter(|c| matches!(
                c.kind,
                CellKind::Extend {
                    kind: ExtendKind::Sign,
                    ..
                }
            ))
            .count(),
        3
    );
    assert!(net
        .module
        .cells
        .iter()
        .any(|c| matches!(c.kind, CellKind::Slice { width: 3, .. })));
}

#[test]
fn hierarchy_and_generate_errors_are_located() {
    for (src,code) in [
        ("module m; m u(); endmodule","E_HIER"),
        ("module m; n u(); endmodule module n; m v(); endmodule","E_HIER"),
        ("module m; n u(); endmodule","E_HIER"),
        ("module m; n u(.b(0)); endmodule module n(input a);endmodule","E_HIER"),
        ("module m; n u(.a(0),.a(1)); endmodule module n(input a);endmodule","E_HIER"),
        ("module m; n u(); endmodule module n(input a);endmodule","E_HIER"),
        ("module m; n u(0,1); endmodule module n(input a);endmodule","E_HIER"),
        ("module m; n u(1); endmodule module n(output a);assign a=0;endmodule","E_UNSUPPORTED"),
        ("module m; for(genvar i=0;i<4;i=i) begin end endmodule","E_LIMIT"),
        ("module m; for(genvar i=0;i<4;j++) begin end endmodule","E_PARAM"),
        ("module m; for(i=0;i<4;i++) begin end endmodule","E_PARAM"),
        ("module m(input a); if(a) begin end endmodule","E_PARAM"),
        ("module m; if(1) begin:g end if(1) begin:g end endmodule","E_HIER"),
        ("module m(input clk, en, output q); n u(clk & en,q); endmodule module n(input clk,output reg q);always_ff @(posedge clk) q<=1;endmodule","E_CLOCK"),
    ]{
        let file=parse_file("bad.sv",src).unwrap();
        let e=elaborate_top(&file,"m").unwrap_err();
        assert_eq!(e.code,code,"{src}: {e}");
        assert_eq!(&*e.span.file,"bad.sv");
    }
}

#[test]
fn long_instance_chains_fail_with_a_limit() {
    let mut source = String::new();
    for i in 0..100 {
        source.push_str(&format!("module m{i}; m{} u(); endmodule\n", i + 1));
    }
    let ast = parse_file("deep", &source).unwrap();
    assert_eq!(elaborate_top(&ast, "m0").unwrap_err().code, "E_LIMIT");
}

#[test]
fn combined_hierarchy_and_expression_depth() {
    let mut src = String::new();
    for i in 0..32 {
        src.push_str(&format!("module m{i}(input a);m{} u(a);endmodule\n", i + 1));
    }
    src.push_str(&format!(
        "module m32(input a); logic y; always_ff @(posedge a) {} y<={}a{}; {} endmodule",
        "case(a) default: ".repeat(63),
        "(".repeat(63),
        ")".repeat(63),
        "endcase ".repeat(63)
    ));
    let file = parse_file("nested", &src).unwrap();
    elaborate_top(&file, "m0").unwrap();
}
