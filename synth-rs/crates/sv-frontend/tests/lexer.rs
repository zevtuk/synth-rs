use sv_frontend::{lex, Base, ErrorCode, Literal, TokenKind};

#[test]
fn example_preserves_directive_and_exact_source_ranges() {
    let src = include_str!("../../../examples/and_gate.sv");
    let tokens = lex("and_gate.sv", src).unwrap();
    assert_eq!(tokens[0].kind, TokenKind::Timescale);
    assert_eq!(tokens[0].text, "`timescale 1ns/1ps");
    assert_eq!(tokens[1].kind, TokenKind::Keyword);
    assert_eq!(tokens[1].span.line, 3);
    assert_eq!(tokens[2].kind, TokenKind::Ident);
    assert_eq!(tokens[2].text, "and_gate");
    for token in tokens {
        let s = token.span;
        assert_eq!(&*s.file, "and_gate.sv");
        assert_eq!(&src[s.start as usize..s.end as usize], token.text);
    }
}

#[test]
fn comments_crlf_and_utf8_count_bytes() {
    let src = "// λ\r\n/*\nπ*/\t_foo$1//end";
    let tokens = lex("m.sv", src).unwrap();
    assert_eq!(tokens.len(), 2);
    assert_eq!(tokens[0].text, "_foo$1");
    let s = &tokens[0].span;
    assert_eq!((s.line, s.column), (3, 6));
    let eof = &tokens[1];
    assert_eq!(eof.kind, TokenKind::Eof);
    assert_eq!((eof.span.line, eof.span.column), (3, 17));
    assert_eq!(eof.span.start, src.len() as u64);
    assert_eq!(eof.span.end, eof.span.start);
}

#[test]
fn eof_on_empty_input() {
    let tokens = lex("empty", "").unwrap();
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0].kind, TokenKind::Eof);
    assert_eq!(tokens[0].span, sv_frontend::SourceSpan::start("empty"));
}

#[test]
fn operator_boundaries_and_longest_match() {
    let tokens = lex("ops", "a>>>b<<c>=d&&e!=f||g~^h<=i++?j:k;").unwrap();
    assert_eq!(
        tokens.iter().map(|t| t.text).collect::<Vec<_>>(),
        [
            "a", ">>>", "b", "<<", "c", ">=", "d", "&&", "e", "!=", "f", "||", "g", "~^", "h",
            "<=", "i", "++", "?", "j", ":", "k", ";", ""
        ]
    );
    assert_eq!(tokens[1].kind, TokenKind::Symbol);
}

#[test]
fn rtl_tokens() {
    for src in [
        "module top #(parameter int W=8)(input logic signed [W-1:0] a); endmodule",
        "generate for(genvar i=0;i<W;i++) begin:g child u(.d(a[i])); end endgenerate",
        "always_ff @(posedge clk) if (en) q <= d; else q <= '0;",
        "always_comb begin case(sel) 1'b0: y={a,b}; default: y=c[3:0]; endcase end",
    ] {
        let tokens = lex("rtl", src).unwrap();
        assert_eq!(tokens[0].kind, TokenKind::Keyword);
    }
}

#[test]
fn literal_parts_are_lossless() {
    for (src, size, base, signed_marker, digits) in [
        ("1_024", None, Base::PlainDecimal, false, "1_024"),
        ("1_6'SHf_F", Some("1_6"), Base::Hex, true, "f_F"),
        ("8 'h FF", Some("8"), Base::Hex, false, "FF"),
        ("'sd42", None, Base::Decimal, true, "42"),
        ("'o77", None, Base::Octal, false, "77"),
        ("4'b0010", Some("4"), Base::Binary, false, "0010"),
        ("'0", None, Base::Unbased, false, "0"),
        ("'1", None, Base::Unbased, false, "1"),
        (
            "999999999999999999999999'hA",
            Some("999999999999999999999999"),
            Base::Hex,
            false,
            "A",
        ),
    ] {
        let tokens = lex("num", src).unwrap();
        assert_eq!(tokens[0].text, src);
        assert_eq!(
            tokens[0].kind,
            TokenKind::Number(Literal {
                size,
                base,
                signed_marker,
                digits
            })
        );
    }
}

#[test]
fn unsupported_lexemes() {
    for src in [
        "class",
        "interface",
        "inout",
        "casex",
        "casez",
        "initial",
        "real",
        "$display",
        "(* attr *)",
        "`define X",
        "'x",
        "'Z",
        "4'b10?0",
        "'h?",
        "'hAX",
        "3'oZ",
        "1.25",
        "===",
        "**",
        "%",
        "/",
        "λ",
    ] {
        let err = lex("bad.sv", src).unwrap_err();
        assert_eq!(err.code, ErrorCode::Unsupported, "{src}");
        assert_eq!(err.layer, "frontend");
        assert!(err.span.end > err.span.start);
        assert!(src.is_char_boundary(err.span.end as usize));
        assert!(err.to_string().starts_with("bad.sv:1:1: E_UNSUPPORTED:"));
    }
}

#[test]
fn malformed_literals_and_directives() {
    for src in [
        "'",
        "'s",
        "'h",
        "4'b2",
        "8'o8",
        "5'dA",
        "0'h1",
        "'h_ff",
        "'hG",
        "'11",
        "`timescale 1ns",
        "`timescale 2ns/1ps",
    ] {
        assert_eq!(
            lex("bad", src).unwrap_err().code,
            ErrorCode::Syntax,
            "{src}"
        );
    }
}

#[test]
fn unterminated_comment_points_to_opener() {
    let src = "module m;\n  /* missing\n";
    let err = lex("bad.sv", src).unwrap_err();
    assert_eq!((err.span.start, err.span.end), (12, src.len() as u64));
    assert!(err
        .to_string()
        .starts_with("bad.sv:2:3: E_SYNTAX: unterminated block comment"));
}
