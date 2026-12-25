use sv_frontend::{ast::*, parse, parse_file, ErrorCode};

#[test]
fn nested_generate_preserves_branches_spans_and_connections() {
    let src = include_str!("positive/hierarchy.sv");
    let file = parse_file("hierarchy.sv", src).unwrap();
    let text = |s: &sv_frontend::SourceSpan| &src[s.start as usize..s.end as usize];
    let FileItemKind::Module(bank) = &file.items[1].kind else {
        panic!()
    };
    let ModuleItemKind::Generate(region) = &bank.items[0].kind else {
        panic!()
    };
    assert!(text(&region.span).ends_with("endgenerate"));
    let GenerateKind::Region(items) = &region.kind else {
        panic!()
    };
    let ModuleItemKind::Generate(lanes) = &items[0].kind else {
        panic!()
    };
    let GenerateKind::For {
        declares_genvar: true,
        index,
        condition,
        step,
        body,
        ..
    } = &lanes.kind
    else {
        panic!()
    };
    assert_eq!(index.kind, "i");
    assert_eq!(text(&condition.span), "i < W");
    assert_eq!(text(&step.span), "i++");
    assert!(matches!(&step.kind,GenerateStep::Increment(name) if name.kind=="i"));
    assert_eq!(body.label.as_ref().unwrap().kind, "lanes");
    let ModuleItemKind::Generate(branch) = &body.items[0].kind else {
        panic!()
    };
    let GenerateKind::If {
        then_branch,
        else_branch: Some(other),
        ..
    } = &branch.kind
    else {
        panic!()
    };
    let ModuleItemKind::Instance(named) = &then_branch.items[0].kind else {
        panic!()
    };
    assert_eq!(named.module_name.kind, "lane");
    assert_eq!(named.instance_name.kind, "u");
    assert_eq!(named.params[0].name.as_ref().unwrap().kind, "INVERT");
    assert_eq!(text(&named.params[0].span), ".INVERT(1)");
    assert_eq!(text(&named.connections[1].span), ".y(y[i])");
    assert_eq!(text(&named.connections[1].value.span), "y[i]");
    assert_eq!(&*named.connections[1].span.file, "hierarchy.sv");
    let ModuleItemKind::Instance(ordered) = &other.items[0].kind else {
        panic!()
    };
    assert!(ordered.params[0].name.is_none());
    assert!(ordered.connections.iter().all(|c| c.name.is_none()));
    assert_eq!(text(&ordered.span), "lane #(0) u (a[i], y[i]);");
}

#[test]
fn external_genvars_and_single_item_bodies() {
    let file = parse(include_str!("positive/loops.sv")).unwrap();
    let FileItemKind::Module(m) = &file.items[1].kind else {
        panic!()
    };
    for (item, name) in m.items.iter().zip(["i", "j"]) {
        assert!(matches!(&item.kind,ModuleItemKind::Genvar(n) if n.kind==name));
    }
    for (item, increment) in m.items[3..5].iter().zip([true, false]) {
        let ModuleItemKind::Generate(g) = &item.kind else {
            panic!()
        };
        let GenerateKind::For {
            declares_genvar: false,
            step,
            body,
            ..
        } = &g.kind
        else {
            panic!()
        };
        assert!(matches!(&body.items[0].kind, ModuleItemKind::Assign(_)));
        if increment {
            assert!(matches!(step.kind, GenerateStep::Assign(..)));
        } else {
            assert!(matches!(step.kind, GenerateStep::Decrement(_)));
        }
    }
    assert!(matches!(&m.items[5].kind,ModuleItemKind::Instance(i) if i.connections.is_empty()));
}

#[test]
fn connection_styles_can_differ_between_lists() {
    let file = parse("module m; unknown #(N+1, W) u (.a({a,b}), .y(y)); endmodule").unwrap();
    let FileItemKind::Module(m) = &file.items[0].kind else {
        panic!()
    };
    let ModuleItemKind::Instance(i) = &m.items[0].kind else {
        panic!()
    };
    assert_eq!(i.params.len(), 2);
    assert!(i.params[1].name.is_none());
    assert!(matches!(i.connections[0].value.kind, ExprKind::Concat(_)));
}

#[test]
fn invalid_hierarchy_never_returns_a_partial_tree() {
    for item in [
        "generate wire a;",
        "if (a) begin : x end : y",
        "if (a) begin wire x; end else",
        "for (genvar i=0; i<4; i+) begin end",
        "for (i=; i<4; i++) begin end",
        "child #(.P(1),2) u();",
        "child u(a,.b(b));",
        "child u(.a(a),b);",
        "child u(.a(a);",
        "child u(a)",
        "child u(.a());",
        "child u(a,,b);",
        "child u(.a);",
        "child u[3:0](a);",
        "child a(),b();",
    ] {
        let src = format!("module m; {item} endmodule");
        let err = parse(&src).unwrap_err();
        assert!(
            err.span.start >= 10 && err.span.end <= src.len() as u64,
            "{src}"
        );
    }
}

#[test]
fn generate_depth_is_bounded() {
    let src = format!("module m; {} wire x; endmodule", "if (1) ".repeat(1000));
    assert_eq!(parse(&src).unwrap_err().code, ErrorCode::Limit);
    let src = format!(
        "module m; {} always_comb {} q={}a{}; endmodule",
        "if (1) ".repeat(16),
        "if(a) ".repeat(63),
        "(".repeat(63),
        ")".repeat(63)
    );
    parse(&src).unwrap();
}

#[test]
fn combined_depth_limits() {
    for (stmt, end) in [("case(a) 1: ", "endcase "), ("if(a) ", "")] {
        let src = format!(
            "module m; {} always_comb {} q={}a{}; {} {} endmodule",
            "for(genvar i=0;i<1;i++) begin ".repeat(16),
            stmt.repeat(63),
            "a[".repeat(63),
            "]".repeat(63),
            end.repeat(63),
            "end ".repeat(16)
        );
        parse(&src).unwrap();
    }
}

#[test]
fn generate_step_spelling_is_preserved() {
    let src = include_str!("positive/loops.sv");
    let file = parse(src).unwrap();
    let FileItemKind::Module(m) = &file.items[2].kind else {
        panic!()
    };
    assert_eq!(m.items.len(), 4);
    for item in &m.items {
        let ModuleItemKind::Generate(g) = &item.kind else {
            panic!()
        };
        let GenerateKind::For { step, .. } = &g.kind else {
            panic!()
        };
        let expected = match step.kind {
            GenerateStep::PrefixIncrement(_) => "++i",
            GenerateStep::PrefixDecrement(_) => "--j",
            GenerateStep::AddAssign(..) => "k += 2",
            GenerateStep::SubAssign(..) => "n -= 2",
            _ => panic!(),
        };
        assert_eq!(
            &src[step.span.start as usize..step.span.end as usize],
            expected
        );
    }
}
