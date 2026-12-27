use sv_frontend::{ast::*, parse, parse_file, parse_stmt, ErrorCode};

const RTL: &str = include_str!("positive/processes.sv");

#[test]
fn example_retains_directive_and_entire_file() {
    let src = include_str!("../../../examples/and_gate.sv");
    let file = parse_file("and_gate.sv", src).unwrap();
    assert_eq!(&*file.path, "and_gate.sv");
    assert_eq!((file.span.start, file.span.end), (0, src.len() as u64));
    let [directive, module] = file.items.as_slice() else {
        panic!()
    };
    assert_eq!(
        directive.kind,
        FileItemKind::Timescale("`timescale 1ns/1ps")
    );
    let FileItemKind::Module(m) = &module.kind else {
        panic!()
    };
    assert_eq!(m.name.kind, "and_gate");
    assert_eq!(m.span.line, 3);
    assert_eq!(m.ports.len(), 3);
    assert_eq!(m.ports[2].direction, Direction::Output);
    let ModuleItemKind::Assign(a) = &m.items[0].kind else {
        panic!()
    };
    assert_eq!(
        &src[a.span.start as usize..a.span.end as usize],
        "assign y_o = a_i & b_i;"
    );
    assert_eq!(a.lhs.kind, ExprKind::Ident("y_o"));
    assert!(matches!(&a.rhs.kind,ExprKind::Binary{op,..} if op.kind==BinaryOp::BitAnd));
}

#[test]
fn grouped_declarations_retain_types_and_distinct_names() {
    let file = parse(RTL).unwrap();
    assert_eq!(file.items.len(), 2);
    let FileItemKind::Module(m) = &file.items[0].kind else {
        panic!()
    };
    assert_eq!(m.params.len(), 3);
    assert_eq!(m.params[0].ty, m.params[1].ty);
    assert_eq!(m.params[1].ty.as_ref().unwrap().kind, Some(DataKind::Int));
    assert_eq!(m.params[2].ty.as_ref().unwrap().dimensions.len(), 1);
    assert_eq!(m.ports[2].ty, m.ports[3].ty);
    assert_eq!(m.ports[3].ty.as_ref().unwrap().signed, Some(true));
    assert_eq!(m.ports[4].ty.as_ref().unwrap().signed, None);
    assert!(matches!(&m.items[0].kind,ModuleItemKind::Parameter(p) if p.is_local));
    for (item, name) in m.items[1..3].iter().zip(["x", "y"]) {
        let ModuleItemKind::Net(n) = &item.kind else {
            panic!()
        };
        assert_eq!(n.name.kind, name);
        assert_eq!(n.signed, Some(true));
        assert_eq!(n.dimensions[0].left.kind, ExprKind::Ident("MSB"));
        assert_eq!(
            &RTL[n.name.span.start as usize..n.name.span.end as usize],
            name
        );
    }
}

#[test]
fn process_bodies_and_edge_spans() {
    let file = parse(RTL).unwrap();
    for (item, expected) in file.items.iter().zip([Edge::Posedge, Edge::Negedge]) {
        let FileItemKind::Module(m) = &item.kind else {
            panic!()
        };
        let ModuleItemKind::Always(p) = &m.items.last().unwrap().kind else {
            panic!()
        };
        let AlwaysKind::Ff {
            edge,
            sensitivity,
            async_reset: None,
        } = &p.kind
        else {
            panic!()
        };
        assert_eq!(edge.kind, expected);
        assert_eq!(sensitivity.kind, ExprKind::Ident("clk"));
        assert_eq!(
            &RTL[edge.span.start as usize..edge.span.end as usize],
            if expected == Edge::Posedge {
                "posedge"
            } else {
                "negedge"
            }
        );
    }
    let FileItemKind::Module(m) = &file.items[0].kind else {
        panic!()
    };
    let ModuleItemKind::Always(comb) = &m.items[8].kind else {
        panic!()
    };
    assert_eq!(comb.kind, AlwaysKind::Comb);
    let StmtKind::Block(body) = &comb.body.kind else {
        panic!()
    };
    let StmtKind::Case { items, .. } = &body[1].kind else {
        panic!()
    };
    assert_eq!(items.len(), 3);
    assert_eq!(items[0].patterns.as_ref().unwrap().len(), 2);
    assert!(
        matches!(&items[0].body.kind,StmtKind::Assign{lhs,nonblocking:false,..} if matches!(lhs.kind,ExprKind::Concat(_)))
    );
    assert!(items[2].patterns.is_none());
    assert!(matches!(items[2].body.kind, StmtKind::Block(_)));
}

#[test]
fn nearest_if_and_nonblocking_vs_comparison() {
    let stmt = parse_stmt("s.sv", "if(a) if(b) q[i] <= x <= y; else q[i] = z;").unwrap();
    let StmtKind::If {
        then_branch,
        else_branch: None,
        ..
    } = stmt.kind
    else {
        panic!()
    };
    let StmtKind::If {
        then_branch,
        else_branch: Some(other),
        ..
    } = then_branch.kind
    else {
        panic!()
    };
    assert!(matches!(
        other.kind,
        StmtKind::Assign {
            nonblocking: false,
            ..
        }
    ));
    let StmtKind::Assign {
        lhs,
        nonblocking: true,
        rhs,
    } = then_branch.kind
    else {
        panic!()
    };
    assert!(matches!(lhs.kind, ExprKind::Select { .. }));
    assert!(matches!(rhs.kind,ExprKind::Binary{op,..} if op.kind==BinaryOp::Le));
}

#[test]
fn complete_file_and_unresolved_syntax() {
    let file=parse("parameter W=2; module m; parameter A=1,B=A; logic unsigned [W-1:0][3:0] t; assign t[0]=missing; endmodule module n(); endmodule").unwrap();
    assert_eq!(file.items.len(), 3);
    let FileItemKind::Module(m) = &file.items[1].kind else {
        panic!()
    };
    assert_eq!(m.items.len(), 4);
    let ModuleItemKind::Net(net) = &m.items[2].kind else {
        panic!()
    };
    assert_eq!(net.signed, Some(false));
    assert_eq!(net.dimensions.len(), 2);
    assert_eq!(parse("  // no items").unwrap().items.len(), 0);
}

#[test]
fn malformed_statements_are_never_partially_accepted() {
    for src in [
        "",
        "a = ;",
        "a <= b",
        "q = 1; q = 2;",
        "if (a) else b = 1;",
        "begin x = y;",
        "a + b = c;",
        "{a,b+c} = d;",
        "case(a) endcase",
        "case(a) 1 q=2; endcase",
        "case(a) default: q=1; default: q=2; endcase",
    ] {
        let err = parse_stmt("bad.sv", src).unwrap_err();
        assert_eq!(err.code, ErrorCode::Syntax, "{src}");
    }
}

#[test]
fn malformed_files_and_eof_locations() {
    for src in [
        "module ; endmodule",
        "module m(input a,); endmodule",
        "module m; reg [2] a; endmodule",
        "module m; assign a <= b; endmodule",
        "module m #(parameter W=)(); endmodule",
        "module m; endmodule trailing",
        "module m; always_ff @(posedge) q<=d; endmodule",
    ] {
        assert_eq!(parse(src).unwrap_err().code, ErrorCode::Syntax, "{src}");
    }
    let src = "module m;\n  always_comb begin\n    x = y;\n";
    let err = parse_file("bad.sv", src).unwrap_err();
    assert_eq!(err.span.start, src.len() as u64);
    assert!(err
        .to_string()
        .starts_with("bad.sv:4:1: E_SYNTAX: expected end"));
}

#[test]
fn excluded_constructs_have_spans() {
    for item in [
        "always_comb @(a) q = a;",
        "always_ff @(clk) q <= d;",
        "always_ff @(posedge clk, negedge rst) q <= d;",
        "always_ff @(posedge clk or negedge rst) q <= d;",
        "always_comb q = #1 a;",
        "assign #1 q = d;",
        "wire a[3:0][1:0];",
        "initial q = 0;",
        "generate generate endgenerate endgenerate",
        "child u(.*);",
    ] {
        let err = parse(&format!("module m; {item} endmodule")).unwrap_err();
        assert_eq!(err.code, ErrorCode::Unsupported, "{item}");
        assert!(err.span.end > err.span.start);
    }
}

#[test]
fn statement_nesting_limit() {
    for prefix in ["begin ", "if (a) ", "case(a) 1: "] {
        let src = prefix.repeat(1000) + "q=d;";
        assert_eq!(parse_stmt("deep", &src).unwrap_err().code, ErrorCode::Limit);
    }
    let src = format!(
        "{}q={}a{};",
        "if(a) ".repeat(63),
        "(".repeat(63),
        ")".repeat(63)
    );
    parse_stmt("deep", &src).unwrap();
}

#[test]
fn async_reset_event_preserves_spans_and_rejects_extra_edges() {
    let src = include_str!("positive/async_reset.sv");
    let file = parse(src).unwrap();
    let FileItemKind::Module(m) = &file.items[0].kind else {
        panic!()
    };
    let ModuleItemKind::Always(a) = &m.items[0].kind else {
        panic!()
    };
    let AlwaysKind::Ff {
        async_reset: Some(event),
        edge,
        ..
    } = &a.kind
    else {
        panic!()
    };
    assert_eq!(edge.kind, Edge::Posedge);
    assert_eq!(event.edge.kind, Edge::Negedge);
    assert_eq!(event.signal.kind, "rst_n");
    assert_eq!(
        &src[event.span.start as usize..event.span.end as usize],
        "or negedge rst_n"
    );
    assert_eq!(
        parse(&src.replace("negedge rst_n", "negedge rst_n or posedge d"))
            .unwrap_err()
            .code,
        ErrorCode::Unsupported
    );
}

#[test]
fn net_directives_are_explicit_file_items() {
    let ast =
        parse("`default_nettype none // strict\r\n`resetall\n`default_nettype\twire").unwrap();
    assert_eq!(ast.items[0].kind, FileItemKind::DefaultNettypeNone);
    assert_eq!(ast.items[1].kind, FileItemKind::ResetAll);
    assert_eq!(ast.items[2].kind, FileItemKind::DefaultNettypeWire);
    assert_eq!(ast.items[2].span.line, 3);
    for bad in [
        "`default_nettype",
        "`default_nettype tri",
        "`default_nettype none extra",
        "`resetall 1",
        "`ifdef FEATURE",
        "module m();\n`resetall\nendmodule",
    ] {
        assert!(parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn legacy_always_rejects_explicit_level_and_excess_events() {
    for event in [
        "@(a)",
        "@(a or b)",
        "@(posedge a or posedge b or posedge c)",
    ] {
        assert!(parse(&format!("module m; always {event} q<=d; endmodule")).is_err());
    }
}

#[test]
fn declaration_rhs_keeps_driver_and_startup_semantics_distinct() {
    let src = "module m(input d); wire w=d; reg [2:0] a=1,b,c='1; logic v=0; endmodule";
    let file = parse(src).unwrap();
    let FileItemKind::Module(m) = &file.items[0].kind else {
        panic!()
    };
    let expected = [("w", "d"), ("a", "1"), ("b", ""), ("c", "'1"), ("v", "0")];
    assert_eq!(m.items.len(), expected.len());
    for (item, (name, text)) in m.items.iter().zip(expected) {
        let ModuleItemKind::Net(net) = &item.kind else {
            panic!()
        };
        assert_eq!(net.name.kind, name);
        let rhs = match &net.assignment {
            Some(DeclAssignment::Continuous(e)) if name == "w" => e,
            Some(DeclAssignment::Initial(e)) if name != "w" => e,
            None if text.is_empty() => continue,
            _ => panic!("wrong assignment kind for {name}"),
        };
        assert_eq!(&src[rhs.span.start as usize..rhs.span.end as usize], text);
    }
    for bad in [
        "reg a[1:0]=0;",
        "wire a[1:0]=0;",
        "logic a=;",
        "reg a=#1 0;",
    ] {
        assert!(parse(&format!("module m; {bad} endmodule")).is_err());
    }
}

#[test]
fn wildcard_event_is_distinct_from_always_comb_and_edges() {
    for event in ["@*", "@(*)", "@ ( * )", "@ /*comment*/ (* /*comment*/ )"] {
        let src = format!("module m; always {event} q=d; endmodule");
        let f = parse(&src).unwrap();
        let FileItemKind::Module(m) = &f.items[0].kind else {
            panic!()
        };
        let ModuleItemKind::Always(p) = &m.items[0].kind else {
            panic!()
        };
        assert_eq!(p.kind, AlwaysKind::Wildcard);
    }
    for bad in [
        "always_ff @*",
        "always_ff @(*)",
        "always @(* or d)",
        "always @(**)",
        "always @(*",
    ] {
        assert!(parse(&format!("module m; {bad} q=d; endmodule")).is_err());
    }
}
