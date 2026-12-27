use crate::{Base, ErrorCode, Literal, ParseError, SourceSpan, Token, TokenKind};
use ErrorCode::{Syntax, Unsupported};

/// Tokenize one source, returning exactly one final EOF or the first error.
/// Only whitespace and comments are discarded.
pub fn lex<'a>(file: &str, source: &'a str) -> Result<Vec<Token<'a>>, ParseError> {
    let mut lexer = Lexer {
        rest: source,
        pos: SourceSpan::start(file),
    };
    let mut tokens: Vec<Token<'_>> = Vec::new();
    while !lexer.rest.is_empty() {
        let before = lexer.rest;
        let mut span = lexer.pos.clone();
        let result = lexer.scan(tokens.last().is_some_and(|t| t.text == "@"));
        let text = &before[..before.len() - lexer.rest.len()];
        span.end += text.len() as u64;
        let kind = result.map_err(|(code, message)| {
            ParseError::new(
                code,
                span.clone(),
                format!(
                    "{message}, found {:?}",
                    text.chars().take(48).collect::<String>()
                ),
            )
        })?;
        lexer.advance(text)?;
        if let Some(kind) = kind {
            tokens.push(Token { kind, text, span });
        }
    }
    tokens.push(Token {
        kind: TokenKind::Eof,
        text: "",
        span: lexer.pos,
    });
    Ok(tokens)
}

struct Lexer<'a> {
    rest: &'a str,
    pos: SourceSpan,
}

type Failure = (ErrorCode, &'static str);

fn ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$')
}

// Longest matches must precede their prefixes.
const SYMBOLS: &[&str] = &[
    ">>>", "<<<", "++", "--", "+=", "-=", "+:", "-:", "<<", ">>", "<=", ">=", "==", "!=", "&&",
    "||", "~&", "~|", "~^", "^~", "(", ")", "[", "]", "{", "}", ",", ";", ":", ".", "#", "@", "?",
    "=", "+", "-", "**", "*", "/", "&", "|", "^", "~", "!", "<", ">",
];

impl<'a> Lexer<'a> {
    // All calls consume complete UTF-8 characters or ASCII runs.
    fn take(&mut self, n: usize) -> &'a str {
        let (prefix, rest) = self.rest.split_at(n);
        self.rest = rest;
        prefix
    }

    fn run(&mut self, test: impl Fn(u8) -> bool) -> &'a str {
        self.take(self.rest.bytes().take_while(|&b| test(b)).count())
    }

    fn advance(&mut self, text: &str) -> Result<(), ParseError> {
        for b in text.bytes() {
            let counter = if b == b'\n' {
                self.pos.column = 1;
                &mut self.pos.line
            } else {
                &mut self.pos.column
            };
            if *counter == u32::MAX {
                return Err(ParseError::new(
                    ErrorCode::Limit,
                    self.pos.clone(),
                    "source position exceeds u32",
                ));
            }
            *counter += 1;
            self.pos.start += 1;
            self.pos.end = self.pos.start;
        }
        Ok(())
    }

    fn scan(&mut self, after_at: bool) -> Result<Option<TokenKind<'a>>, Failure> {
        let s = self.rest;
        let first = s.as_bytes()[0];
        if first.is_ascii_whitespace() {
            self.run(|b| b.is_ascii_whitespace());
            return Ok(None);
        }
        if s.starts_with("//") {
            self.run(|b| b != b'\n');
            return Ok(None);
        }
        if let Some(body) = s.strip_prefix("/*") {
            if let Some(end) = body.find("*/") {
                self.take(end + 4);
                return Ok(None);
            }
            self.take(s.len());
            return Err((Syntax, "unterminated block comment, expected */"));
        }
        if first == b'`' {
            self.take(1);
            match self.run(ident_byte) {
                "timescale" => {}
                "resetall" => return Ok(Some(TokenKind::ResetAll)),
                "default_nettype" => {
                    self.run(|b| matches!(b, b' ' | b'\t'));
                    return match self.run(ident_byte) {
                        "none" => Ok(Some(TokenKind::DefaultNettypeNone)),
                        "wire" => Ok(Some(TokenKind::DefaultNettypeWire)),
                        "" => Err((Syntax, "expected default net type")),
                        _ => Err((Unsupported, "unsupported default net type")),
                    };
                }
                _ => return Err((Unsupported, "unsupported directive or macro")),
            }
            self.time_value()?;
            self.run(|b| matches!(b, b' ' | b'\t'));
            if !self.rest.starts_with('/') {
                return Err((Syntax, "expected / in timescale"));
            }
            self.take(1);
            self.time_value()?;
            return Ok(Some(TokenKind::Timescale));
        }
        if first == b'"' {
            self.take(1);
            let length = self
                .rest
                .bytes()
                .take_while(|b| !matches!(b, b'"' | b'\n' | b'\r' | b'\\'))
                .count();
            self.take(length);
            if !self.rest.starts_with('"') {
                return Err((
                    Unsupported,
                    "expected a simple single-line diagnostic string",
                ));
            }
            self.take(1);
            return Ok(Some(TokenKind::StringLiteral));
        }
        if first == b'$' {
            return match self.run(ident_byte) {
                "$signed" | "$unsigned" | "$clog2" | "$error" => Ok(Some(TokenKind::Keyword)),
                _ => Err((Unsupported, "unsupported system task or function")),
            };
        }
        if first.is_ascii_alphabetic() || first == b'_' {
            let word = self.run(ident_byte);
            let kind = classify_word(word)?;
            return Ok(Some(kind));
        }
        if first.is_ascii_digit() || first == b'\'' {
            return self
                .number()
                .map(|literal| Some(TokenKind::Number(literal)));
        }
        // In @(*) the opening parenthesis starts an event, not an attribute.
        if after_at && s.starts_with("(*") {
            self.take(1);
            return Ok(Some(TokenKind::Symbol));
        }
        for op in ["===", "!==", "==?", "!=?", "(*", "%"] {
            if s.starts_with(op) {
                self.take(op.len());
                return Err((Unsupported, "unsupported operator or attribute"));
            }
        }
        for sym in SYMBOLS {
            if s.starts_with(sym) {
                self.take(sym.len());
                return Ok(Some(TokenKind::Symbol));
            }
        }
        self.take(s.chars().next().unwrap().len_utf8());
        Err((Unsupported, "character outside the synthesis subset"))
    }

    fn time_value(&mut self) -> Result<(), Failure> {
        self.run(|b| matches!(b, b' ' | b'\t'));
        if !matches!(self.run(|b| b.is_ascii_digit()), "1" | "10" | "100") {
            return Err((Syntax, "expected 1, 10 or 100 in timescale"));
        }
        self.run(|b| matches!(b, b' ' | b'\t'));
        if !matches!(self.run(ident_byte), "s" | "ms" | "us" | "ns" | "ps" | "fs") {
            return Err((Syntax, "expected time unit in timescale"));
        }
        Ok(())
    }

    fn number(&mut self) -> Result<Literal<'a>, Failure> {
        let prefix = self.run(|b| b.is_ascii_digit() || b == b'_');
        let after_space = self
            .rest
            .trim_start_matches(|c: char| c.is_ascii_whitespace());
        if !after_space.starts_with("'") {
            if self.rest.starts_with(['e', 'E'])
                || self
                    .rest
                    .strip_prefix('.')
                    .is_some_and(|s| s.starts_with(|c: char| c.is_ascii_digit()))
            {
                return Err((Unsupported, "real literals are unsupported"));
            }
            if self.rest.bytes().next().is_some_and(ident_byte) {
                self.run(ident_byte);
                return Err((Syntax, "invalid decimal literal"));
            }
            return Ok(Literal {
                size: None,
                base: Base::PlainDecimal,
                signed_marker: false,
                digits: prefix,
            });
        }
        self.rest = &after_space[1..];
        let size = (!prefix.is_empty()).then_some(prefix);
        if prefix.starts_with('0') {
            return Err((Syntax, "literal size must start with a nonzero digit"));
        }
        if size.is_none() && self.rest.starts_with(['0', '1']) {
            let digits = self.take(1);
            if self.rest.bytes().next().is_some_and(ident_byte) {
                self.run(ident_byte);
                return Err((Syntax, "expected a single unbased digit"));
            }
            return Ok(Literal {
                size,
                base: Base::Unbased,
                signed_marker: false,
                digits,
            });
        }
        let signed_marker = self.rest.starts_with(['s', 'S']);
        if signed_marker {
            self.take(1);
        }
        let (base, radix) = match self.rest.bytes().next().map(|b| b.to_ascii_lowercase()) {
            Some(b'b') => (Base::Binary, 2),
            Some(b'o') => (Base::Octal, 8),
            Some(b'd') => (Base::Decimal, 10),
            Some(b'h') => (Base::Hex, 16),
            Some(b'x' | b'z' | b'?') => {
                self.take(1);
                return Err((Unsupported, "X/Z and don't-care literals are unsupported"));
            }
            _ => {
                self.run(ident_byte);
                return Err((Syntax, "expected literal base b, o, d or h"));
            }
        };
        self.take(1);
        self.run(|b| b.is_ascii_whitespace());
        // A contiguous '?' in a based literal is a don't-care digit.
        let digits = self.run(|b| ident_byte(b) || b == b'?');
        if digits.contains(['x', 'X', 'z', 'Z', '?']) {
            return Err((Unsupported, "X/Z and don't-care literals are unsupported"));
        }
        if digits.is_empty()
            || digits.starts_with('_')
            || !digits.chars().all(|c| c == '_' || c.is_digit(radix))
        {
            return Err((Syntax, "missing or invalid digits for literal base"));
        }
        Ok(Literal {
            size,
            base,
            signed_marker,
            digits,
        })
    }
}

fn classify_word(word: &str) -> Result<TokenKind<'_>, Failure> {
    let reserved = Err((Unsupported, "keyword outside the synthesis subset"));
    match word {
        "or" | "module" | "endmodule" | "input" | "output" | "wire" | "reg" | "logic"
        | "signed" | "unsigned" | "parameter" | "localparam" | "integer" | "int" | "generate"
        | "endgenerate" | "genvar" | "for" | "assign" | "always" | "always_ff" | "always_comb"
        | "posedge" | "negedge" | "begin" | "end" | "if" | "else" | "case" | "endcase"
        | "default" => Ok(TokenKind::Keyword),
        "accept_on" | "alias" | "always_latch" | "and" | "assert" | "assume" | "automatic"
        | "before" | "bind" | "bins" | "binsof" | "bit" | "break" | "buf" | "bufif0" | "bufif1"
        | "byte" | "casex" | "casez" | "cell" | "chandle" | "checker" | "class" => reserved,
        "clocking" | "cmos" | "config" | "const" | "constraint" | "context" | "continue"
        | "cover" | "covergroup" | "coverpoint" | "cross" | "deassign" | "defparam" | "design"
        | "disable" | "dist" | "do" | "edge" | "endchecker" | "endclass" | "endclocking"
        | "endconfig" | "endfunction" | "endgroup" => reserved,
        "endinterface" | "endpackage" | "endprimitive" | "endprogram" | "endproperty"
        | "endsequence" | "endspecify" | "endtable" | "endtask" | "enum" | "event"
        | "eventually" | "expect" | "export" | "extends" | "extern" | "final" | "first_match"
        | "force" | "foreach" | "forever" | "fork" | "forkjoin" | "function" => reserved,
        "global" | "highz0" | "highz1" | "iff" | "ifnone" | "ignore_bins" | "illegal_bins"
        | "implements" | "implies" | "import" | "incdir" | "include" | "initial" | "inout"
        | "inside" | "instance" | "interconnect" | "interface" | "intersect" | "join"
        | "join_any" | "join_none" | "large" | "let" => reserved,
        "liblist" | "library" | "local" | "longint" | "macromodule" | "matches" | "medium"
        | "modport" | "nand" | "nettype" | "new" | "nexttime" | "nmos" | "nor"
        | "noshowcancelled" | "not" | "notif0" | "notif1" | "null" | "package" | "packed"
        | "pmos" | "primitive" => reserved,
        "priority"
        | "program"
        | "property"
        | "protected"
        | "pull0"
        | "pull1"
        | "pulldown"
        | "pullup"
        | "pulsestyle_ondetect"
        | "pulsestyle_onevent"
        | "pure"
        | "rand"
        | "randc"
        | "randcase"
        | "randsequence"
        | "rcmos"
        | "real"
        | "realtime"
        | "ref"
        | "reject_on"
        | "release"
        | "repeat"
        | "restrict"
        | "return" => reserved,
        "rnmos" | "rpmos" | "rtran" | "rtranif0" | "rtranif1" | "s_always" | "s_eventually"
        | "s_nexttime" | "s_until" | "s_until_with" | "scalared" | "sequence" | "shortint"
        | "shortreal" | "showcancelled" | "small" | "soft" | "solve" | "specify" | "specparam"
        | "static" | "string" | "strong" | "strong0" => reserved,
        "strong1" | "struct" | "super" | "supply0" | "supply1" | "sync_accept_on"
        | "sync_reject_on" | "table" | "tagged" | "task" | "this" | "throughout" | "time"
        | "timeprecision" | "timeunit" | "tran" | "tranif0" | "tranif1" | "tri" | "tri0"
        | "tri1" | "triand" | "trior" | "trireg" => reserved,
        "type" | "typedef" | "union" | "unique" | "unique0" | "until" | "until_with"
        | "untyped" | "use" | "uwire" | "var" | "vectored" | "virtual" | "void" | "wait"
        | "wait_order" | "wand" | "weak" | "weak0" | "weak1" | "while" | "wildcard" | "with"
        | "within" => reserved,
        "wor" | "xnor" | "xor" => reserved,
        _ => Ok(TokenKind::Ident),
    }
}
