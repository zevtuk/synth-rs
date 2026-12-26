use elaborate::{elaborate, elaborate_top};
use ir::{BinaryOp, CellKind as Cell, ExtendKind, UnaryOp, WordNetlist};
use sv_frontend::parse_file;

fn lower(src: &str) -> WordNetlist {
    let file = parse_file("design.sv", src).unwrap();
    let net = elaborate(&file).unwrap_or_else(|e| panic!("{e}: {src}"));
    assert_eq!(net.module.cells.len(), net.validate().unwrap().len());
    assert_eq!(net, elaborate(&file).unwrap());
    net
}

#[test]
fn and_gate_and_top_selection() {
    let net = lower(include_str!("../../../examples/and_gate.sv"));
    assert_eq!(net.module.name, "and_gate");
    assert_eq!(
        net.module
            .ports
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["a_i", "b_i", "y_o"]
    );
    assert!(net.module.cells.iter().any(|c| matches!(
        c.kind,
        Cell::Binary {
            op: BinaryOp::And,
            ..
        }
    )));
    for c in &net.module.cells {
        assert_eq!(c.span.as_ref().unwrap().line, 8);
    }
    let ast = parse_file(
        "multi",
        "module first;endmodule module second(input x,output y);assign y=x;endmodule",
    )
    .unwrap();
    assert_eq!(elaborate(&ast).unwrap_err().code, "E_HIER");
    assert_eq!(elaborate_top(&ast, "second").unwrap().module.name, "second");
    assert_eq!(elaborate_top(&ast, "unknown").unwrap_err().code, "E_HIER");
}

#[test]
fn widths_and_explicit_conversions() {
    let n=lower("module m #(parameter W=4)(input signed [W-1:0] a,b,input [1:0] i,output signed [7:0] s,output [7:0] u,output [1:0] y,output z);
        assign s=a+b; assign u=i; assign y=b; assign z=a[i]; endmodule");
    let cells = &n.module.cells;
    assert_eq!(
        cells
            .iter()
            .filter(|c| matches!(
                c.kind,
                Cell::Extend {
                    kind: ExtendKind::Sign,
                    ..
                }
            ))
            .count(),
        2
    );
    assert!(cells.iter().any(|c| matches!(
        c.kind,
        Cell::Extend {
            kind: ExtendKind::Zero,
            ..
        }
    )));
    assert!(cells.iter().any(|c| matches!(
        c.kind,
        Cell::Slice {
            lsb: 0,
            width: 2,
            ..
        }
    )));
    assert!(cells.iter().any(|c| matches!(
        c.kind,
        Cell::Binary {
            op: BinaryOp::ShrLogical,
            ..
        }
    )));
    let n = lower("module m(output [4:0] y); assign y=4'hf+4'd1; endmodule");
    assert!(n
        .module
        .cells
        .iter()
        .any(|c| matches!(&c.kind,Cell::Const{bits,..} if bits=="10000")));
}

#[test]
fn blocking_values_and_branch_merges() {
    let n = lower(
        "module m(input [1:0] sel,input a,b, output logic x,y);
        always_comb begin x=a; if(sel) x=b; y=x; x=~x; end endmodule",
    );
    assert!(n.module.cells.iter().any(|c| matches!(
        c.kind,
        Cell::Unary {
            op: UnaryOp::RedOr,
            ..
        }
    )));
    let mux = n
        .module
        .cells
        .iter()
        .find(|c| matches!(c.kind, Cell::Mux { .. }))
        .unwrap()
        .kind
        .output();
    let y = n.module.ports[4].signal;
    assert!(n
        .module
        .cells
        .iter()
        .any(|c| matches!(c.kind,Cell::Unary{op:UnaryOp::Copy,a,y:out} if out==y && a==mux)));
    assert!(n
        .module
        .cells
        .iter()
        .any(|c| matches!(c.kind,Cell::Unary{op:UnaryOp::Not,a,..} if a==mux)));
}

#[test]
fn complete_cases_and_whole_signal_concatenations() {
    lower("module m(input a,b,s,output logic y);always_comb case(s) 0:y=a;1:y=b;endcase endmodule");
    lower("module m(input signed [1:0] s,output logic y);always_comb case(s) -1,-2:y=1;0,1:y=0;endcase endmodule");
    lower("module m(input [2:0] a,output signed [1:0] y,output z); assign {y,z}=a; endmodule");
    lower("module m(input [1:0] s,output logic y);always_comb case(s) 0,1:y=0;2,3:y=1;endcase endmodule");
}

#[test]
fn failures_are_atomic_and_located() {
    for (body, code) in [
        ("always_comb if(a) y=b;", "E_LATCH"),
        ("always_comb begin y=t; t=a; end", "E_LATCH"),
        ("always_comb begin if(a) t=a; y=t; t=b; end", "E_LATCH"),
        ("always_comb case(a) 1'b0:y=b; endcase", "E_LATCH"),
        ("always_comb case(a) 0,2:y=b; endcase", "E_LATCH"),
        ("always_comb case(a) 1:y=b; 1:y=a; endcase", "E_LATCH"),
        ("always_comb case(a) b:y=b; default:y=0; endcase", "E_PARAM"),
        ("always_comb y<=a;", "E_UNSUPPORTED"),
        ("always_comb y=a; always_comb y=b;", "E_MULTIDRIVER"),
        ("assign y=a; always_comb y=b;", "E_MULTIDRIVER"),
        ("assign {y,y}={a,b};", "E_MULTIDRIVER"),
        ("assign a=b;", "E_MULTIDRIVER"),
        ("assign y=t; assign t=y;", "E_LOOP"),
        ("assign t=a; assign y=~y;", "E_LOOP"),
        ("assign y=a;", "E_UNDRIVEN"),
        ("assign y=missing;", "E_UNDRIVEN"),
        ("always_ff @(posedge a) y=b;", "E_STATE"),
        ("child u();", "E_HIER"),
        ("generate if(a) assign y=a; endgenerate", "E_PARAM"),
        ("wire w; always_comb w=a;", "E_STATE"),
        (
            "wire [3:0] v; assign v[0]=a; assign t=v[1]; assign y=t;",
            "E_UNDRIVEN",
        ),
        ("wire [2:0] v; assign y=v[{a,b}];", "E_WIDTH"),
    ] {
        let src = format!("module m(input a,b, output logic y);logic t;\n{body}\nendmodule");
        let ast = parse_file("bad.sv", &src).unwrap();
        let err = elaborate(&ast).unwrap_err();
        assert_eq!(err.code, code, "{body}: {err}");
        assert_eq!(&*err.span.file, "bad.sv");
        assert!(err.span.end > err.span.start);
    }
}

#[test]
fn nested_combinational_process_at_frontend_limits() {
    let source = format!(
        "module m(input a,output logic y);always_comb {} y={}a{}; {} endmodule",
        "case(a) default: ".repeat(63),
        "(".repeat(63),
        ")".repeat(63),
        "endcase ".repeat(63)
    );
    lower(&source);
}

#[test]
fn implicit_nets_and_full_width_writes() {
    let bad = parse_file(
        "wire.sv",
        "module m(input a,output y);always_comb y=a; endmodule",
    )
    .unwrap();
    assert_eq!(elaborate(&bad).unwrap_err().code, "E_STATE");
    lower("module m(input [3:0] a, output logic signed [3:0] y);always_comb y[3:0]=a; endmodule");
}

#[test]
fn wire_logic_keeps_net_rules_and_replication_shares_the_body() {
    let net = lower(
        "module m(input wire logic signed [1:0] x, output wire logic [8:0] y);
        wire logic signed [1:0] a; assign a=x; assign y={3{a,~a[0]}}; endmodule",
    );
    assert!(net.module.cells.iter().any(|cell| matches!(&cell.kind,
        Cell::Concat { parts, .. } if parts.len()==3 && parts[0]==parts[1] && parts[1]==parts[2])));
    for source in [
        "module m(input a,output wire logic y); always_comb y=a; endmodule",
        "module m(input a,output y); wire logic b; always_comb b=a; assign y=b; endmodule",
    ] {
        let file = parse_file("wire.sv", source).unwrap();
        assert_eq!(elaborate(&file).unwrap_err().code, "E_STATE");
    }
}
