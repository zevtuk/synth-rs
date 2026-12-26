use crate::SourceSpan;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Base {
    Binary,
    Octal,
    /// Unsized decimal without an apostrophe, implicitly signed.
    PlainDecimal,
    Decimal,
    Hex,
    /// Unbased unsized '0 or '1.
    Unbased,
}

/// Retain spelling, including underscores, without evaluating the value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Literal<'a> {
    pub size: Option<&'a str>,
    pub base: Base,
    pub signed_marker: bool,
    pub digits: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind<'a> {
    Ident,
    Keyword,
    StringLiteral,
    Number(Literal<'a>),
    Symbol,
    Timescale,
    DefaultNettypeNone,
    DefaultNettypeWire,
    ResetAll,
    Eof,
}

/// The lexeme distinguishes individual keywords and symbols.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token<'a> {
    pub kind: TokenKind<'a>,
    pub text: &'a str,
    pub span: SourceSpan,
}
