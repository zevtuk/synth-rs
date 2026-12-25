//! SystemVerilog frontend (M0 skeleton).
//!
//! M0 provides only placeholder source-location, token, and AST types plus a
//! `parse` entry point that reports that the parser is not implemented yet.
//! No lexing or parsing logic is present at M0.

use std::fmt;

/// Byte range in a source file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Span {
    /// Inclusive start byte offset.
    pub start: usize,
    /// Exclusive end byte offset.
    pub end: usize,
}

impl Span {
    /// Construct a span from a start and end byte offset.
    pub fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }
}

/// Placeholder token kind for the M0 skeleton.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    /// Identifier or keyword.
    Ident,
    /// Numeric literal.
    Number,
    /// Punctuation or operator.
    Symbol,
    /// End of input.
    Eof,
}

/// Placeholder token with its source span.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    /// Token classification.
    pub kind: TokenKind,
    /// Location in the source text.
    pub span: Span,
}

/// Placeholder AST for a parsed SystemVerilog source file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ast {
    /// Length of the source text in bytes.
    pub source_len: usize,
}

/// Error returned by the frontend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    /// Human-readable error message.
    pub message: String,
    /// Optional source location.
    pub span: Option<Span>,
}

impl ParseError {
    /// Create an error with a message and no source location.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            span: None,
        }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.span {
            Some(span) => write!(f, "{} (bytes {}..{})", self.message, span.start, span.end),
            None => write!(f, "{}", self.message),
        }
    }
}

impl std::error::Error for ParseError {}

/// Parse SystemVerilog source text.
///
/// M0 stub: always returns an error stating that the parser is not
/// implemented at M0.
pub fn parse(_source: &str) -> Result<Ast, ParseError> {
    Err(ParseError::new("parser not implemented at M0"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_reports_not_implemented_at_m0() {
        let err = parse("module m; endmodule").expect_err("M0 parser must not succeed");
        assert!(err.message.contains("parser not implemented at M0"));
        assert_eq!(err.span, None);
    }

    #[test]
    fn span_and_ast_defaults_are_empty() {
        let span = Span::default();
        assert_eq!(span.start, 0);
        assert_eq!(span.end, 0);
        assert_eq!(Ast::default().source_len, 0);
    }

    #[test]
    fn token_holds_kind_and_span() {
        let token = Token {
            kind: TokenKind::Ident,
            span: Span::new(0, 6),
        };
        assert_eq!(token.kind, TokenKind::Ident);
        assert_eq!(token.span, Span::new(0, 6));
    }
}
