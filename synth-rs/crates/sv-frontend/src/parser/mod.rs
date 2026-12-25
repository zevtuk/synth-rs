mod decl;
mod expr;
mod generate;
mod instance;
mod module;
mod stmt;

use crate::ast::{Ast, Name, Spanned, Stmt};
use crate::{lex, ErrorCode, Expr, ParseError, SourceSpan, Token, TokenKind};

/// Parse a complete source using the synthetic path "<input>".
pub fn parse(source: &str) -> Result<Ast<'_>, ParseError> {
    parse_file("<input>", source)
}

/// Parse a complete source, retaining the caller's path in diagnostics and spans.
pub fn parse_file<'a>(file: &str, source: &'a str) -> Result<Ast<'a>, ParseError> {
    Parser::new(file, source)?.source_file()
}

/// Parse exactly one procedural statement, including its delimiters.
pub fn parse_stmt<'a>(file: &str, source: &'a str) -> Result<Stmt<'a>, ParseError> {
    let mut parser = Parser::new(file, source)?;
    let stmt = parser.statement(1)?;
    if parser.peek().kind != TokenKind::Eof {
        return Err(parser.expected("end of statement"));
    }
    Ok(stmt)
}

/// Parse exactly one expression. The returned tree borrows only the source.
pub fn parse_expr<'a>(file: &str, source: &'a str) -> Result<Expr<'a>, ParseError> {
    let mut parser = Parser::new(file, source)?;
    let expr = parser.expression()?;
    if parser.peek().kind != TokenKind::Eof {
        return Err(parser.expected("end of expression"));
    }
    Ok(expr)
}

struct Parser<'a> {
    tokens: Vec<Token<'a>>,
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(file: &str, source: &'a str) -> Result<Self, ParseError> {
        Ok(Self {
            tokens: lex(file, source)?,
            pos: 0,
        })
    }

    fn name(&mut self) -> Result<Name<'a>, ParseError> {
        if self.peek().kind != TokenKind::Ident {
            return Err(self.expected("identifier"));
        }
        let token = self.bump();
        Ok(Spanned {
            kind: token.text,
            span: token.span,
        })
    }

    fn unsupported(&self, message: &str) -> ParseError {
        ParseError::new(ErrorCode::Unsupported, self.peek().span.clone(), message)
    }

    fn peek(&self) -> &Token<'a> {
        &self.tokens[self.pos]
    }

    // The lexer supplies a permanent EOF sentinel.
    fn bump(&mut self) -> Token<'a> {
        let token = self.peek().clone();
        if token.kind != TokenKind::Eof {
            self.pos += 1;
        }
        token
    }

    fn eat(&mut self, text: &str) -> bool {
        if self.peek().text != text {
            return false;
        }
        self.bump();
        true
    }

    fn expected(&self, expected: &str) -> ParseError {
        let token = self.peek();
        let found = if token.kind == TokenKind::Eof {
            "end of input".to_owned()
        } else {
            format!("{:?}", token.text)
        };
        ParseError::new(
            ErrorCode::Syntax,
            token.span.clone(),
            format!("expected {expected}, found {found}"),
        )
    }

    fn expect(&mut self, text: &str) -> Result<(), ParseError> {
        if self.eat(text) {
            Ok(())
        } else {
            Err(self.expected(text))
        }
    }

    fn through_previous(&self, mut start: SourceSpan) -> SourceSpan {
        start.end = self.tokens[self.pos - 1].span.end;
        start
    }
}
