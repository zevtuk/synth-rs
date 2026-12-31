use elaborate::{elaborate_top, typed_rtl};
use rtl_ir as r;
use sv_frontend::parse_file;

fn produce(top: &str, source: &str) -> Result<r::ValidatedDesign, r::IrError> {
    let builder = {
        let text = String::from(source);
        let path = format!("{top}.sv");
        let ast = parse_file(&path, &text).unwrap();
        typed_rtl(&ast, top, &[(&path, &text)])?
    };
    builder.finish()
}

fn fixture(name: &str) -> String {
    let dir = match name {
        "comb" | "bank" => "tests/fixtures",
        "memory" => "../../examples",
        _ => "../../benchmarks/r0",
    };
    std::fs::read_to_string(format!("{dir}/{name}.sv")).unwrap()
}

#[test]
fn drop_frontend_and_compare_r0_boundaries() {
    for (top, children, continuous, processes, writes) in [
        ("accumulator", 0, 0, 1, 2),
        ("ports", 2, 4, 0, 0),
        ("lanes", 0, 3, 1, 5),
        ("ordering", 0, 0, 2, 8),
        ("comb", 0, 6, 1, 9),
        ("bank", 2, 1, 3, 10),
        ("memory", 0, 0, 1, 2),
        ("startup", 0, 1, 1, 2),
    ] {
        let src = fixture(top);
        let design = produce(top, &src).unwrap_or_else(|e| panic!("{top}: {e}"));
        let dump = design.dump();
        assert_eq!(dump, produce(top, &src).unwrap().dump());
        let d = design.design();
        let root = d.instance(design.top()).unwrap();
        assert_eq!(root.children.len(), children, "{top}");
        let instances = std::iter::once(design.top())
            .chain(root.children.iter().copied())
            .map(|id| d.instance(id).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(
            instances.iter().map(|m| m.continuous.len()).sum::<usize>(),
            continuous,
            "{top}"
        );
        assert_eq!(
            instances.iter().map(|m| m.processes.len()).sum::<usize>(),
            processes,
            "{top}"
        );
        let mut todo = instances
            .iter()
            .flat_map(|m| m.processes.iter())
            .map(|&id| d.process(id).unwrap().body)
            .collect::<Vec<_>>();
        let mut assignments = 0;
        while let Some(id) = todo.pop() {
            use r::StmtKind::*;
            match &d.stmt(id).unwrap().kind {
                Assign { .. } => assignments += 1,
                Empty | Return => (),
                Call(body) => todo.push(*body),
                Block(items) => todo.extend(items),
                If {
                    then_stmt,
                    otherwise,
                    ..
                } => {
                    todo.push(*then_stmt);
                    todo.extend(otherwise);
                }
                CheckedCase { arms, default, .. } | Case { arms, default, .. } => {
                    todo.extend(arms.iter().map(|a| a.body));
                    todo.extend(default);
                }
            }
        }
        assert_eq!(assignments, writes, "{top}");
        let ast = parse_file("direct.sv", &src).unwrap();
        let direct = if top == "startup" {
            elaborate::elaborate_with_reset(
                &ast,
                top,
                "rst",
                ir::Polarity::High,
                passes::equiv::sat::Limits::default(),
            )
            .unwrap()
            .0
        } else {
            elaborate_top(&ast, top).unwrap()
        };
        assert_eq!(root.ports.len(), direct.module.ports.len());
        for (p, q) in root.ports.iter().zip(&direct.module.ports) {
            assert_eq!(p.name, q.name);
            assert_eq!(
                p.direction == r::PortDirection::Input,
                q.direction == ir::Direction::Input
            );
            let sig = d.signal(p.signal).unwrap();
            let r::Type::Packed(ty) = d.ty(sig.ty).unwrap() else {
                panic!()
            };
            let word = direct
                .module
                .signals
                .iter()
                .find(|w| w.id == q.signal)
                .unwrap();
            assert_eq!(
                (ty.width(), ty.signed),
                (word.width, word.signed),
                "{top}.{}",
                p.name
            );
        }
    }
}

#[test]
fn accumulator_extends_before_add_and_keeps_events() {
    let v = produce("accumulator", &fixture("accumulator")).unwrap();
    let d = v.design();
    let root = d.instance(v.top()).unwrap();
    let p = d.process(root.processes[0]).unwrap();
    assert_eq!(p.kind, r::ProcessKind::AlwaysFF);
    assert_eq!(
        p.events
            .iter()
            .map(|e| (e.edge, e.signal))
            .collect::<Vec<_>>(),
        [
            (r::Edge::Posedge, root.ports[0].signal),
            (r::Edge::Negedge, root.ports[1].signal)
        ]
    );
    let r::StmtKind::If {
        otherwise: Some(load),
        ..
    } = d.stmt(p.body).unwrap().kind
    else {
        panic!()
    };
    let r::StmtKind::If {
        then_stmt,
        otherwise: None,
        ..
    } = d.stmt(load).unwrap().kind
    else {
        panic!()
    };
    let r::StmtKind::Assign { value, .. } = d.stmt(then_stmt).unwrap().kind else {
        panic!()
    };
    let sum = d.expr(value).unwrap();
    let r::Type::Packed(ty) = d.ty(sum.ty).unwrap() else {
        panic!()
    };
    assert_eq!(ty.width(), 9);
    let r::ExprKind::Binary(r::BinaryOp::Add, a, b) = sum.kind else {
        panic!()
    };
    for (id, port) in [(a, 3), (b, 4)] {
        let r::ExprKind::Convert(step, input) = d.expr(id).unwrap().kind else {
            panic!()
        };
        assert_eq!(step.op, r::Conversion::ZeroExtend);
        assert!(
            matches!(d.expr(input).unwrap().kind,r::ExprKind::Read(s) if s==root.ports[port].signal)
        );
    }
}

#[test]
fn parameter_shadowing_generated_instances_and_multiple_sources() {
    let builder = {
        let child = String::from(
            "module leaf #(parameter W=2)(input [W-1:0] a,output [W-1:0] y); assign y=a; endmodule",
        );
        let top = String::from(
            "parameter W=9; module top #(parameter W=4)(input [W-1:0] a,output [W-1:0] y);
          for(genvar i=0;i<2;i++) begin:lanes
            localparam W=i+1;
            wire [W-1:0] tmp;
            leaf #(.W(W)) u(.a(a),.y(tmp));
            if (0) missing skipped();
          end
          assign y=a;
        endmodule",
        );
        let mut ast = parse_file("top.sv", &top).unwrap();
        ast.items
            .extend(parse_file("leaf.sv", &child).unwrap().items);
        typed_rtl(&ast, "top", &[("leaf.sv", &child), ("top.sv", &top)]).unwrap()
    };
    let v = builder.finish().unwrap();
    let d = v.design();
    let root = d.instance(v.top()).unwrap();
    let width = |id| match d.ty(d.signal(id).unwrap().ty).unwrap() {
        r::Type::Packed(p) => p.width(),
        _ => panic!(),
    };
    assert_eq!(width(root.ports[0].signal), 4);
    assert_eq!(root.children.len(), 2);
    assert_eq!(root.bindings.len(), 4);
    assert_eq!(root.continuous.len(), 1);
    for (i, &id) in root.children.iter().enumerate() {
        let m = d.instance(id).unwrap();
        assert_eq!(m.name, format!("lanes[{i}].u"));
        assert_eq!(width(m.ports[0].signal), i as u32 + 1);
        assert_eq!(&*d.span(m.continuous[0].span).unwrap().file, "leaf.sv");
        assert_eq!(&*d.span(m.span).unwrap().file, "top.sv");
        assert_eq!(
            d.signal(root.signals[i + 2]).unwrap().name,
            format!("lanes[{i}].tmp")
        );
    }
}

#[test]
fn signed_port_conversions_and_mixed_operation_are_explicit() {
    let v = produce(
        "top",
        "module child #(parameter W=2)(input signed [W-1:0] a,output signed [W-1:0] y);
        assign y=a; endmodule
        module top(input signed [3:0] a,output [7:0] b,c,output [3:0] y);
        child #(.W(5)) x(.y(b),.a(a));child #(3) z(a,c);
        assign y=a+8'd1; endmodule",
    )
    .unwrap();
    let d = v.design();
    let root = d.instance(v.top()).unwrap();
    use r::Conversion::*;
    for binding in &root.bindings {
        if let r::Connection::Output { conversions, .. } = &binding.connection {
            assert_eq!(
                conversions.iter().map(|s| s.op).collect::<Vec<_>>(),
                [SignExtend, Reinterpret]
            );
        }
    }
    let r::ExprKind::Convert(step, add) = d.expr(root.continuous[0].value).unwrap().kind else {
        panic!()
    };
    assert_eq!(step.op, Truncate);
    let r::ExprKind::Binary(r::BinaryOp::Add, left, _) = d.expr(add).unwrap().kind else {
        panic!()
    };
    let r::ExprKind::Convert(ext, inner) = d.expr(left).unwrap().kind else {
        panic!()
    };
    assert_eq!(ext.op, ZeroExtend);
    assert!(matches!(
        d.expr(inner).unwrap().kind,
        r::ExprKind::Convert(
            r::Step {
                op: Reinterpret,
                ..
            },
            _
        )
    ));
}

#[test]
fn arrays_keep_unpacked_bounds_and_indexed_access() {
    for (top,source,range) in [
        ("memory",fixture("memory"),r::Range{left:0,right:7}),
        ("m","module m(input [3:0] d, output [3:0] y);
         wire [1:0] w[1:0]; assign w[0]=d[1:0]; assign w[1]=d[3:2]; assign y={w[1],w[0]}; endmodule".into(),r::Range{left:1,right:0})
    ]{
        let v=produce(top,&source).unwrap();
        let d=v.design();
        let root=d.instance(v.top()).unwrap();
        let sig=d.signal(*root.signals.last().unwrap()).unwrap();
        let r::Type::Array{bounds,..}=d.ty(sig.ty).unwrap() else{panic!()};
        assert_eq!(*bounds,range);
        let dump=v.dump();
        assert!(dump.lines().any(|x|x.starts_with('%') && x.contains("[%")));
        assert!(dump.lines().any(|x|x.starts_with('l') && x.contains("[%")));
    }
}

#[test]
fn selected_errors_and_expansion_limits_are_located() {
    for (src, code) in [
        ("module m; m a(); endmodule", "E_HIER"),
        (
            "module m; for(genvar i=0;i<2;i=i) begin end endmodule",
            "E_LIMIT",
        ),
        (
            "module m; for(genvar i=0;i<16385;i++) begin end endmodule",
            "E_LIMIT",
        ),
        (
            "module m(input a,output logic y); always_comb for(int i=0;i<2;i=i) y=a; endmodule",
            "E_LIMIT",
        ),
        (
            "module m; if(1) begin $error(\"bad\"); end endmodule",
            "E_PARAM",
        ),
    ] {
        let err = produce("m", src).err().unwrap();
        assert_eq!(err.code, code, "{err}");
        assert_eq!(&*err.span.unwrap().file, "m.sv");
    }
    let src = (0..34)
        .map(|i| format!("module m{i}; m{} u(); endmodule\n", i + 1))
        .collect::<String>();
    assert_eq!(produce("m0", &src).err().unwrap().code, "E_LIMIT");
}

#[test]
fn r0_negative_cases_stop_at_the_correct_stage() {
    for (body, code) in [
        ("assign y=1'bx;", "E_UNSUPPORTED"),
        ("wire [2:0] v; assign v=0; assign y=v[{a,b}];", "E_WIDTH"),
        ("always_comb if (a) y=b;", "E_LATCH"),
        ("assign y=a; assign y=b;", "E_MULTIDRIVER"),
        ("wire z; assign y=z;", "E_UNDRIVEN"),
        ("assign y=~y;", "E_LOOP"),
        ("missing u(a,y);", "E_HIER"),
        ("always_ff @(posedge a) y=b;", "E_STATE"),
        ("initial y=0;", "E_UNSUPPORTED"),
    ] {
        let src = format!("module bad(input a,b, output logic y);\n{body}\nendmodule\n");
        let ast = match parse_file("bad.sv", &src) {
            Ok(ast) => ast,
            Err(e) => {
                assert_eq!(code, "E_UNSUPPORTED");
                assert!(e.to_string().contains(code));
                continue;
            }
        };
        let direct = elaborate_top(&ast, "bad").unwrap_err();
        assert_eq!(direct.code, code);
        let result = produce("bad", &src);
        if matches!(code, "E_LATCH" | "E_MULTIDRIVER" | "E_UNDRIVEN" | "E_LOOP") {
            let v = result.unwrap();
            if code == "E_MULTIDRIVER" {
                assert_eq!(v.design().instance(v.top()).unwrap().continuous.len(), 2);
            }
        } else {
            let e = result.err().unwrap();
            assert_eq!(e.code, code, "{e}");
            assert_eq!(e.span.unwrap().line, 2);
        }
    }
    for src in [
        fixture("startup"),
        "module startup(input clk,rst,d,output y);
        reg q=1,r=1; always @(posedge clk) begin if(rst) q<=0;
        else begin q<=d;r<=d;end end assign y=q^r;endmodule"
            .into(),
    ] {
        let v = produce("startup", &src).unwrap();
        assert!(v.dump().contains("init="));
        assert!(v.dump().contains("EdgeAlways"));
    }
}

#[test]
fn combined_depth_matches_native_limits() {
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
    produce("m0", &src).unwrap();
}

#[test]
fn multidimensional_part_selects_cover_whole_elements() {
    let src = "module m(input [0:3][1:0] a,input i,output [3:0] y,z);
             assign y=a[1:2]; assign z=a[i+:2]; endmodule";
    let v = produce("m", src).unwrap();
    let d = v.design();
    let m = d.instance(v.top()).unwrap();
    assert!(matches!(
        d.expr(m.continuous[0].value).unwrap().kind,
        r::ExprKind::Slice {
            offset: 2,
            width: 4,
            ..
        }
    ));
    let r::ExprKind::Select { layout, .. } = d.expr(m.continuous[1].value).unwrap().kind else {
        panic!()
    };
    assert_eq!((layout.stride, layout.width), (2, 4));
    assert_eq!(layout.offset(0).unwrap(), 4);
    assert_eq!(layout.offset(1).unwrap(), 2);
}

#[test]
fn source_files_must_cover_the_selected_top() {
    let text = "module m(input a,output y);assign y=a;endmodule";
    let ast = parse_file("m.sv", text).unwrap();
    for files in [
        vec![],
        vec![("m.sv", "")],
        vec![("m.sv", text), ("m.sv", text)],
    ] {
        assert_eq!(typed_rtl(&ast, "m", &files).err().unwrap().code, "E_SPAN");
    }
}

#[test]
fn parenthesized_direct_events_match_native_clock_rules() {
    for keyword in ["always", "always_ff"] {
        let src = format!(
            "module m(input clk,d,output reg q);
            {keyword} @(posedge ((clk))) q<=d; endmodule"
        );
        let ast = parse_file("m.sv", &src).unwrap();
        elaborate_top(&ast, "m").unwrap();
        let design = produce("m", &src).unwrap();
        let d = design.design();
        let top = d.instance(design.top()).unwrap();
        let event = d.process(top.processes[0]).unwrap().events[0];
        assert_eq!(event.signal, top.ports[0].signal);
        let span = d.span(event.span).unwrap();
        assert_eq!(&src[span.start as usize..span.end as usize], "((clk))");
        let derived = src.replace("((clk))", "((clk & d))");
        assert_eq!(produce("m", &derived).err().unwrap().code, "E_CLOCK");
    }
}
