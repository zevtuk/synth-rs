//! Source locations, diagnostics and parsing for the synthesis subset.

pub mod ast;
mod diagnostic;
mod lexer;
mod parser;
mod span;
mod token;

pub use ast::{Ast, Expr, ExprKind};
pub use diagnostic::{ErrorCode, ParseError};
pub use lexer::lex;
pub use parser::{parse, parse_expr, parse_file, parse_stmt};
pub use span::SourceSpan;
pub use token::{Base, Literal, Token, TokenKind};
