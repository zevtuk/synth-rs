//! Run explicitly with cargo test -p elaborate --test icarus -- --ignored
use elaborate::Scope;
use std::{
    fmt::Write as _,
    io::Write as _,
    process::{Command, Stdio},
};
use sv_frontend::parse_file;

#[test]
#[ignore = "requires iverilog and vvp"]
fn compare_typed_parameter_values() {
    let mut expressions = Vec::new();
    for op in [
        "+", "-", "*", "&", "|", "^", "~^", "<", "<=", ">", ">=", "==", "!=", "&&", "||", "<<",
        "<<<", ">>", ">>>",
    ] {
        for (a, b) in [
            ("4'sh9", "3'sd2"),
            ("4'sh9", "8'd2"),
            ("4'hf", "3'sd2"),
            ("4'sh9", "8'shff"),
        ] {
            expressions.push(format!("{a} {op} {b}"));
        }
    }
    for op in ["+", "-", "~", "!", "&", "~&", "|", "~|", "^", "~^"] {
        expressions.push(format!("{op}4'sh8"));
    }
    for e in [
        "4'sh9 / 4'sd2",
        "4'd3 ** 3",
        "2**3**2",
        "2**3/4",
        "4'sh8 / -1",
        "3 ** 0",
        "{{0{1'b1}},4'hb}",
        "'0",
        "'1",
        "('1)",
        "'1 + 4'd2",
        "4'shf",
        "-4'sh8",
        "(4'hf + 4'h1) * 2'd3",
        "4'shf >>> 2 | 8'b0",
        "4'shf >>> 2 | 8'sb0",
        "(4'sh8 >>> 2) < 8'd4",
        "1'b1 ? 4'shf : 8'sd1",
        "1'b0 ? 8'd0 : 4'shf",
        "{4'shf,4'd2}",
        "$clog2(0)",
        "$clog2(1)",
        "$clog2(8)",
        "$clog2(9)",
        "$clog2(-1)",
        "$clog2(4'shf)",
        "$clog2(4'hf+4'd1)",
        "$clog2(9)-5",
        "$clog2($clog2(33))",
        "{3{2'sb10,1'b1}}",
        "{2{{2{1'b1}},1'b0}}",
        "-1",
        "'sd42",
        "'d42",
        "8'h1 << 4'hf",
        "4'shf < 8'sd0",
        "4'shf < 8'd0",
        "4'hf + 4'hf",
        "(4'shf + 4'sh0)",
        "4'sh8 >>> 2",
        "~(4'sh8 + 4'sh2)",
        "1'b1 ? '1 : 4'h0",
        "2147483648",
        "'sh80000000",
        "4294967295",
        "4'd1 << 3",
        "{1<2,'0,4'h1<<2}",
    ] {
        expressions.push(e.to_owned());
    }
    let mut module = String::from("module check;\n");
    let mut display = String::new();
    let mut cases = vec![];
    for range in ["[1:0]", "signed [3:0]", "[7:0]", "signed [15:0]", "[63:0]"] {
        for expr in &expressions {
            let i = cases.len();
            let line = format!("localparam {range} P{i} = {expr};");
            writeln!(&mut module, "{line}").unwrap();
            writeln!(&mut display, "$display(\"%b\",P{i});").unwrap();
            cases.push(line);
        }
    }
    let source = format!("{module}endmodule");
    let file = parse_file("check.sv", &source).unwrap();
    let scope = Scope::for_module(&file, "check").unwrap();
    let output = simulate(
        "params",
        &format!("{module}initial begin\n{display}end\nendmodule"),
    );
    assert_eq!(output.lines().count(), cases.len());
    let mut failures = vec![];
    for (i, reference) in output.lines().enumerate() {
        let actual = scope
            .lookup(&format!("P{i}"))
            .unwrap()
            .value
            .as_ref()
            .unwrap()
            .bits();
        if actual != reference {
            failures.push(format!("{} expected {reference}, got {actual}", cases[i]));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    println!("{} parameter values matched Icarus", cases.len());
}

fn simulate(tag: &str, source: &str) -> String {
    let dir = std::env::temp_dir().join(format!("synth-rs-{tag}-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("check.vvp");
    let mut compiler = Command::new("iverilog")
        .args(["-g2012", "-gstrict-expr-width", "-o"])
        .arg(&path)
        .arg("/dev/stdin")
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    compiler
        .stdin
        .take()
        .unwrap()
        .write_all(source.as_bytes())
        .unwrap();
    assert!(compiler.wait().unwrap().success());
    let output = Command::new("vvp").arg(&path).output().unwrap();
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
    assert!(
        output.status.success(),
        "{tag}: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    String::from_utf8(output.stdout).unwrap()
}

// Run the same self-checking bench against both representations.
fn compare_simulations(tag: &str, source: &str, net: &ir::WordNetlist, tb: &str) {
    let emitted = emit::emit_verilog(net).unwrap();
    for design in [source, &emitted] {
        let output = simulate(tag, &format!("{design}\n{tb}"));
        assert_eq!(output.trim(), "PASS", "{tag}");
    }
}

// Independent test-only interpreter for small fixtures.
fn run(net: &ir::WordNetlist, order: &[ir::CellId], input: u64) -> u64 {
    let mut values = vec![0; net.module.signals.len()];
    values[net.module.ports[0].signal.0 as usize] = input;
    settle(net, order, &mut values);
    values[net.module.ports[1].signal.0 as usize]
}

fn settle(net: &ir::WordNetlist, order: &[ir::CellId], values: &mut [u64]) {
    use ir::{BinaryOp as B, CellKind::*, CompareOp as C, SignalId, UnaryOp as U};
    let m = &net.module;

    let index = |id: SignalId| id.0 as usize;
    let width = |id| m.signals[index(id)].width;
    let mask = |id| u64::MAX >> (64 - width(id));

    for id in order {
        let cell = &m.cells[id.0 as usize].kind;
        let y = cell.output();
        let v = |id| values[index(id)];
        let signed = |id| {
            let shift = 64 - width(id);
            ((v(id) << shift) as i64) >> shift
        };
        let raw = match *cell {
            Const { ref bits, .. } => u64::from_str_radix(bits, 2).unwrap(),
            Unary { op, a, .. } => match op {
                U::Copy => v(a),
                U::Not => !v(a),
                U::Neg => v(a).wrapping_neg(),
                U::LogicalNot | U::RedNor => u64::from(v(a) == 0),
                U::RedOr => u64::from(v(a) != 0),
                U::RedAnd => u64::from(v(a) == mask(a)),
                U::RedNand => u64::from(v(a) != mask(a)),
                U::RedXor => u64::from(v(a).count_ones() % 2),
                U::RedXnor => u64::from(1 - v(a).count_ones() % 2),
            },
            Binary { op, a, b, .. } => match op {
                B::Add => v(a).wrapping_add(v(b)),
                B::Sub => v(a).wrapping_sub(v(b)),
                B::Mul => v(a).wrapping_mul(v(b)),
                B::Or => v(a) | v(b),
                B::And => v(a) & v(b),
                B::Xor => v(a) ^ v(b),
                B::Xnor => !(v(a) ^ v(b)),
                B::ShrArith => (signed(a) >> v(b).min(63)) as u64,
                B::ShrLogical => v(a).checked_shr(v(b).min(64) as u32).unwrap_or(0),
                B::Shl => v(a).checked_shl(v(b).min(64) as u32).unwrap_or(0),
            },
            Compare { op, a, b, .. } => {
                let cmp = if m.signals[index(a)].signed {
                    signed(a).cmp(&signed(b))
                } else {
                    v(a).cmp(&v(b))
                };
                u64::from(match op {
                    C::Eq => cmp.is_eq(),
                    C::Ne => cmp.is_ne(),
                    C::Lt => cmp.is_lt(),
                    C::Le => cmp.is_le(),
                    C::Gt => cmp.is_gt(),
                    C::Ge => cmp.is_ge(),
                })
            }
            Mux { sel, t, f, .. } => {
                if v(sel) != 0 {
                    v(t)
                } else {
                    v(f)
                }
            }
            Slice { a, lsb, .. } => v(a) >> lsb,
            Concat { ref parts, .. } => parts
                .iter()
                .fold(0, |n, &part| (n << width(part)) | v(part)),
            Extend {
                kind: ir::ExtendKind::Sign,
                a,
                ..
            } => signed(a) as u64,
            Extend { a, .. } => v(a),
            Dff { .. } => panic!("unexpected register"),
        };
        values[index(y)] = raw & mask(y);
    }
}

#[test]
#[ignore = "requires iverilog and vvp"]
fn compare_combinational_netlist() {
    compare_vectors("comb", include_str!("fixtures/comb.sv"));
}

fn compare_vectors(name: &str, source: &str) {
    let ast = parse_file(name, source).unwrap();
    let net = elaborate::elaborate(&ast).unwrap();
    let order = net.validate().unwrap();
    let y = net.module.ports[1].signal;
    let width = net.module.signals[y.0 as usize].width as usize;
    let msb = width - 1;
    let mut tb =
        format!("module tb; reg [9:0] v; wire [{msb}:0] y; {name} dut(v,y); initial begin\n");
    for input in 0..1024 {
        let result = run(&net, &order, input);
        writeln!(tb, r#"v={input}; #1; if(y !== {width}'b{result:0width$b}) $fatal(1,"input {input}, got %b",y);"#).unwrap();
    }
    tb.push_str(r#"$display("PASS"); end endmodule"#);
    compare_simulations(name, source, &net, &tb);
    println!("1024 {name} vectors matched Icarus");
}

#[test]
#[ignore = "requires iverilog and vvp"]
fn compare_indexed_ranges() {
    let source = r#"module ranges(input [9:0] v, output [12:0] y);
        wire [7:0] a;
        wire [0:7] b;
        wire [1:0] i;
        wire signed [1:0] j;
        wire [1:-2] c;
        wire [3:0][1:0] d;
        assign {a,i}=v;
        assign b=a;
        assign j=i;
        assign c=a[3:0];
        assign d=a;
        assign y={a[i + 3 -: 4], b[i + 3 -: 4], c[j], d[i], b[2:3]};
    endmodule"#;
    compare_vectors("ranges", source);
}

#[test]
#[ignore = "requires iverilog and vvp"]
fn compare_operator_netlist() {
    compare_vectors(
        "operators",
        r#"module operators(input [9:0] v,output [60:0] y);
        wire signed [3:0] a,b;
        wire [1:0] i;
        assign {a,b,i}=v;
        assign y={a*b,a+b,a-b,a&b,a|b,a^b,a~^b,a<<i,a>>i,a>>>i,
                  a==b,a!=b,a<b,a<=b,a>b,a>=b, &a,~&a,|a,~|a,^a,~^a,!a,-a,~a};
    endmodule"#,
    );
}

#[test]
#[ignore = "requires iverilog and vvp"]
fn compare_flattened_register_bank() {
    use ir::{CellKind, Edge, Polarity, ResetKind, SignalId};
    let rtl = include_str!("fixtures/bank.sv");
    let ast = parse_file("bank.sv", rtl).unwrap();
    let net = elaborate::elaborate_top(&ast, "bank").unwrap();
    let order = net.validate().unwrap();
    // Reset each bank before comparing. Change data and controls apart
    // from clock edges to avoid races with the behavioral processes.
    let mut events = vec![
        (0, 1, 1, 0, 0),
        (0, 0, 1, 0, 0),
        (1, 0, 1, 0, 0),
        (0, 0, 1, 0, 0),
    ];
    for i in 0..128 {
        let rst = u64::from(i % 19 != 8);
        let sync = u64::from(i % 17 == 7);
        let en = u64::from(i % 3 != 1);
        let d = (i * 7 + 1) % 16;
        for clk in [0, 1, 0] {
            events.push((clk, rst, sync, en, d));
        }
    }
    let mut tb=String::from("module tb; reg clk,rst_n,sync,en;reg [3:0] d;wire [15:0] y;bank dut(clk,rst_n,sync,en,d,y);initial begin\n");
    let mut values = vec![0; net.module.signals.len()];
    for (step, (clk, rst, sync, en, d)) in events.iter().copied().enumerate() {
        writeln!(tb, "clk={clk};rst_n={rst};sync={sync};en={en};d={d};#1;").unwrap();
        let old = values.clone();
        for (port, input) in net.module.ports.iter().zip([clk, rst, sync, en, d]) {
            values[port.signal.0 as usize] = input;
        }
        settle(&net, &order, &mut values);
        let v = |id: SignalId| values[id.0 as usize];
        let mut updates = vec![];
        for cell in &net.module.cells {
            let CellKind::Dff {
                d,
                q,
                clk,
                clk_edge,
                reset,
                en,
            } = &cell.kind
            else {
                continue;
            };
            let edge =
                old[clk.0 as usize] != v(*clk) && (v(*clk) == 1) == (*clk_edge == Edge::Posedge);
            if let Some(r) = reset {
                if (v(r.rst) == 1) == (r.active == Polarity::High)
                    && (edge || r.kind == ResetKind::Async)
                {
                    updates.push((*q, u64::from_str_radix(&r.value, 2).unwrap()));
                    continue;
                }
            }
            if edge && en.is_none_or(|id| v(id) == 1) {
                updates.push((*q, v(*d)));
            }
        }
        for (id, next) in updates {
            values[id.0 as usize] = next;
        }
        settle(&net, &order, &mut values);
        if step >= 3 {
            let result = values[net.module.ports[5].signal.0 as usize];
            writeln!(
                tb,
                r#"if(y !== 16'b{result:016b}) $fatal(1,"step {step}, got %b",y);"#
            )
            .unwrap();
        }
    }
    tb.push_str(r#"$display("PASS"); end endmodule"#);
    compare_simulations("bank", rtl, &net, &tb);
    println!("{} sequential samples matched Icarus", events.len() - 3);
}

#[test]
#[ignore = "requires iverilog and vvp"]
fn compare_replication() {
    let src =
        "module m #(parameter N=2)(input wire logic signed [1:0] a,output wire logic [10:0] y);
        assign y={N+1{a,~a[0]}}; endmodule";
    let file = parse_file("rep.sv", src).unwrap();
    let net = elaborate::elaborate(&file).unwrap();
    compare_simulations(
        "rep",
        src,
        &net,
        r#"module tb;
        reg [1:0] a; wire [10:0] y; integer i;
        m dut(.a(a),.y(y));
        initial begin
            for(i=0;i<4;i=i+1) begin
                a=i; #1;
                if(y !== {2'b00,a,~a[0],a,~a[0],a,~a[0]}) $fatal;
            end
            $display("PASS");
        end
    endmodule"#,
    );
}

#[test]
#[ignore = "requires iverilog and vvp"]
fn reset_first_legacy_process() {
    let src = "module m(input clk,rst_n,d,output reg q);
        always @(negedge rst_n or posedge clk)
            if (!rst_n) q<=1'b0; else q<=d;
        endmodule";
    let net = elaborate::elaborate(&parse_file("legacy.sv", src).unwrap()).unwrap();
    compare_simulations(
        "legacy",
        src,
        &net,
        r#"module tb;
        reg clk=0,rst_n=1,d=1; wire q;
        m dut(.clk(clk),.rst_n(rst_n),.d(d),.q(q));
        initial begin
            #1 rst_n=0; #1 if(q!==0) $fatal;
            clk=1; #1 if(q!==0) $fatal;
            rst_n=1; #1 if(q!==0) $fatal;
            clk=0; #1 if(q!==0) $fatal;
            clk=1; #1 if(q!==1) $fatal;
            rst_n=0; #1 if(q!==0) $fatal;
            $display("PASS");
        end
    endmodule"#,
    );
}

#[test]
#[ignore = "requires iverilog and vvp"]
fn generated_lane_order_and_loop_dependencies() {
    let src="module m(input [5:0] a, output wire [5:0] y, output logic [1:0] n,output logic [3:0] serial);
    wire [0:2] w[2:3];
    wire [5:0] padded={{0{1'b0}},a};
    for(genvar i=0;i<2;i++) begin:rows
        for(genvar j=0;j<3;j+=1) begin:cols
            assign w[2+i][j]=padded[i*3+j];
        end
        assign y[i*3+:3]=w[2+i];
    end
    always_comb begin
        n=1;
        for(int k=0;k<6;k++) n+=a[k];
        serial=0;
        for(int j=5;j>=0;j--) begin
            serial=serial<<1;
            serial+=a[j];
        end
    end
    endmodule : m";
    let net = elaborate::elaborate(&parse_file("gen", src).unwrap()).unwrap();
    compare_simulations(
        "gen",
        src,
        &net,
        r#"module tb;
        reg [5:0] a; wire [5:0] y; wire [1:0] n; wire [3:0] serial;
        m dut(.*);
        initial begin
            for(integer i=0;i<64;i++) begin
                a=i; #1;
                if(y!=={a[3],a[4],a[5],a[0],a[1],a[2]} || n!==((1+$countones(a))%4) || serial!==a[3:0]) $fatal;
            end
            $display("PASS");
        end
    endmodule"#,
    );
}

#[test]
#[ignore = "requires iverilog and vvp"]
fn wildcard_processes_settle_after_input_changes() {
    let src = "module m(input [3:0] d, output reg [1:0] y);
        reg [1:0] tmp;
        always @* begin
            tmp=d[1:0];
            if(d[2]) tmp=~tmp;
        end
        always @(*) begin
            y=tmp;
            if(d[3]) y=y+1;
        end
        endmodule";
    let net = elaborate::elaborate(&parse_file("wild.sv", src).unwrap()).unwrap();
    compare_simulations(
        "wild",
        src,
        &net,
        r#"module tb;
        reg [3:0] d; wire [1:0] y; m dut(.*);
        initial begin
            for(integer i=0;i<16;i++) begin
                d=i; #1;
                if(y!==((d[1:0]^{2{d[2]}})+d[3])) $fatal;
            end
            $display("PASS");
        end
    endmodule"#,
    );
}
