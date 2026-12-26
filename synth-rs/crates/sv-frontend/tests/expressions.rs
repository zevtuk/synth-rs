use sv_frontend::{ast::*, parse_expr, Base, ErrorCode, Literal};

fn parse(src: &str) -> Expr<'_> {
    parse_expr("expr.sv", src).unwrap_or_else(|e| panic!("{src}: {e}"))
}

#[test]
fn limits_bound_recursion_and_left_deep_trees() {
    for src in [
        "(".repeat(10000),
        "a+".repeat(10000),
        "a?".repeat(10000),
        "a".to_owned() + &"[0]".repeat(10000),
        "{".repeat(10000),
    ] {
        assert_eq!(parse_expr("deep", &src).unwrap_err().code, ErrorCode::Limit);
    }
    parse(&format!("{}a{}", "(".repeat(63), ")".repeat(63)));
}

#[test]
fn every_binary_operator_pair_obeys_precedence_and_left_associativity() {
    use BinaryOp::*;
    let operators = [
        ("||", LogicalOr, 1),
        ("&&", LogicalAnd, 2),
        ("|", BitOr, 3),
        ("^", BitXor, 4),
        ("~^", BitXnor, 4),
        ("^~", BitXnor, 4),
        ("&", BitAnd, 5),
        ("==", Eq, 6),
        ("!=", Ne, 6),
        ("<", Lt, 7),
        ("<=", Le, 7),
        (">", Gt, 7),
        (">=", Ge, 7),
        ("<<", Shl, 8),
        (">>", Shr, 8),
        ("<<<", ArithmeticShl, 8),
        (">>>", ArithmeticShr, 8),
        ("+", Add, 9),
        ("-", Sub, 9),
        ("*", Mul, 10),
        ("/", Div, 10),
        ("**", Pow, 11),
    ];
    for (a, first, p) in operators {
        for (b, second, q) in operators {
            let src = format!("a {a} b {b} c");
            let ExprKind::Binary { op, lhs, rhs } = parse(&src).kind else {
                panic!("{src}")
            };
            let (root, nested, child, leaf) = if p < q {
                (first, second, rhs, lhs)
            } else {
                (second, first, lhs, rhs)
            };
            assert_eq!(op.kind, root, "{src}");
            assert!(
                matches!(child.kind,ExprKind::Binary{op,..} if op.kind==nested),
                "{src}"
            );
            assert!(matches!(leaf.kind, ExprKind::Ident(_)), "{src}");
        }
    }
}

#[test]
fn unary_binds_after_select_before_product() {
    use UnaryOp::*;
    for (symbol, kind) in [
        ("+", Plus),
        ("-", Minus),
        ("!", LogicalNot),
        ("~", BitNot),
        ("&", ReduceAnd),
        ("~&", ReduceNand),
        ("|", ReduceOr),
        ("~|", ReduceNor),
        ("^", ReduceXor),
        ("~^", ReduceXnor),
        ("^~", ReduceXnor),
    ] {
        let src = format!("{symbol}a[2]*b");
        let ExprKind::Binary { lhs, .. } = parse(&src).kind else {
            panic!("{src}")
        };
        let ExprKind::Unary { op, operand } = lhs.kind else {
            panic!("{src}")
        };
        assert_eq!(op.kind, kind);
        assert!(matches!(
            operand.kind,
            ExprKind::Select {
                select: Spanned {
                    kind: SelectKind::Bit(_),
                    ..
                },
                ..
            }
        ));
    }
}

#[test]
fn conditional_is_right_associative_and_lowest() {
    let ExprKind::Ternary {
        condition,
        then_expr,
        else_expr,
    } = parse("a||b ? c ? d : e : f ? g : h").kind
    else {
        panic!()
    };
    assert!(matches!(condition.kind,ExprKind::Binary{op,..} if op.kind==BinaryOp::LogicalOr));
    assert!(matches!(then_expr.kind, ExprKind::Ternary { .. }));
    assert!(matches!(else_expr.kind, ExprKind::Ternary { .. }));
}

#[test]
fn parenthesis_operator_and_literal_spans() {
    let src = " /*λ*/\n  (a + 8'sHf_F) >>> b  ";
    let tree = parse(src);
    let text = |span: &sv_frontend::SourceSpan| &src[span.start as usize..span.end as usize];
    assert_eq!(&*tree.span.file, "expr.sv");
    assert_eq!((tree.span.line, tree.span.column), (2, 3));
    assert_eq!(text(&tree.span), "(a + 8'sHf_F) >>> b");
    let ExprKind::Binary { op, lhs, rhs } = tree.kind else {
        panic!()
    };
    assert_eq!(text(&op.span), ">>>");
    assert_eq!(text(&rhs.span), "b");
    assert_eq!(text(&lhs.span), "(a + 8'sHf_F)");
    let ExprKind::Paren(inner) = lhs.kind else {
        panic!()
    };
    assert_eq!(text(&inner.span), "a + 8'sHf_F");
    let ExprKind::Binary { rhs, .. } = inner.kind else {
        panic!()
    };
    assert_eq!(text(&rhs.span), "8'sHf_F");
    assert_eq!(
        rhs.kind,
        ExprKind::Literal(Literal {
            size: Some("8"),
            base: Base::Hex,
            signed_marker: true,
            digits: "f_F"
        })
    );
}

#[test]
fn concatenation_and_select_ranges() {
    let src = "{a[i][7:0], b[i+1 +: 4], c[7 -: 2], {d,e}}";
    let ExprKind::Concat(items) = parse(src).kind else {
        panic!()
    };
    assert_eq!(items.len(), 4);
    let ExprKind::Select { value, select } = &items[0].kind else {
        panic!()
    };
    assert!(matches!(value.kind, ExprKind::Select { .. }));
    assert!(matches!(select.kind, SelectKind::Part { .. }));
    assert_eq!(
        &src[select.span.start as usize..select.span.end as usize],
        "[7:0]"
    );
    for (item, up) in [(&items[1], true), (&items[2], false)] {
        let ExprKind::Select { select, .. } = &item.kind else {
            panic!()
        };
        assert!(matches!(select.kind,SelectKind::Indexed{ascending,..} if ascending==up));
    }
    assert!(matches!(&items[3].kind,ExprKind::Concat(v) if v.len()==2));
}

#[test]
fn syntax_errors_point_at_unexpected_token_or_eof() {
    for (src, offset) in [
        ("", 0),
        ("a +", 3),
        ("a b", 2),
        ("a;", 1),
        ("a ? b", 5),
        ("a ? : c", 4),
        ("()", 1),
        ("(a", 2),
        ("{}", 1),
        ("{a,}", 3),
        ("a[]", 2),
        ("a[3:]", 4),
        ("a[1", 3),
        ("a[1 +: ]", 7),
        ("a[3:0][0]", 6),
        ("!!a", 1),
        ("(a+b)[2]", 5),
        ("a = b", 2),
    ] {
        let err = parse_expr("bad.sv", src).unwrap_err();
        assert_eq!(err.code, ErrorCode::Syntax, "{src}");
        assert_eq!(err.span.start, offset, "{src}");
    }
    let err = parse_expr("bad.sv", "a +\n  )").unwrap_err();
    assert!(err.to_string().starts_with("bad.sv:2:3: E_SYNTAX:"));
}

#[test]
fn unsupported_expressions_report_diagnostics() {
    for src in ["a % b", "a === b", "4'b10xz", "f(a)", "top.a"] {
        assert_eq!(
            parse_expr("bad.sv", src).unwrap_err().code,
            ErrorCode::Unsupported,
            "{src}"
        );
    }
}

#[test]
fn valid_corpus() {
    for src in include_str!("expressions.txt").lines() {
        parse(src);
    }
}

#[test]
fn replication_requires_one_count_and_a_nonempty_body() {
    for src in ["{2{}}", "{a,2{b}}", "{2{b},a}", "{2{a,}}", "{2{3{a}}}"] {
        assert!(parse_expr("expr.sv", src).is_err(), "{src}");
    }
    assert!(sv_frontend::parse("module m(); assign {2{a}}=b; endmodule").is_err());
}
