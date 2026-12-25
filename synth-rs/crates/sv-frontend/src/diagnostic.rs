use crate::SourceSpan;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    Syntax,
    Unsupported,
    Limit,
}

impl ErrorCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Syntax => "E_SYNTAX",
            Self::Unsupported => "E_UNSUPPORTED",
            Self::Limit => "E_LIMIT",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub code: ErrorCode,
    pub layer: &'static str,
    pub span: SourceSpan,
    pub message: String,
    pub notes: Vec<String>,
}

impl ParseError {
    pub fn new(code: ErrorCode, span: SourceSpan, message: impl Into<String>) -> Self {
        Self {
            code,
            layer: "frontend",
            span,
            message: message.into(),
            notes: vec![],
        }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = &self.span;
        write!(
            f,
            "{}:{}:{}: {}: {}",
            s.file,
            s.line,
            s.column,
            self.code.as_str(),
            self.message
        )?;
        for note in &self.notes {
            write!(f, "\nnote: {note}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ParseError {}
