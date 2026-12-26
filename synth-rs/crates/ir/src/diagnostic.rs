use crate::SourceSpan;
use std::fmt;

/// Shared IR diagnostic. In addition to the IR baseline codes, E_ID denotes
/// duplicate identities, E_REF a missing signal and E_SPAN a malformed location.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrError {
    pub code: &'static str,
    pub layer: &'static str,
    pub message: String,
    pub span: Option<SourceSpan>,
    pub notes: Vec<String>,
}

pub type WordError = IrError;
pub type BitError = IrError;
pub type AigError = IrError;

impl IrError {
    pub(crate) fn new(
        layer: &'static str,
        code: &'static str,
        message: impl Into<String>,
        span: Option<&SourceSpan>,
    ) -> Self {
        Self {
            code,
            layer,
            message: message.into(),
            span: span.cloned(),
            notes: vec![],
        }
    }
}

impl fmt::Display for IrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(s) = &self.span {
            write!(f, "{}:{}:{}: ", s.file, s.line, s.column)?;
        }
        write!(f, "{}: {}", self.code, self.message)?;
        for note in &self.notes {
            write!(f, "\nnote: {note}")?;
        }
        Ok(())
    }
}
impl std::error::Error for IrError {}

pub(crate) fn check_span(layer: &'static str, span: Option<&SourceSpan>) -> Result<(), IrError> {
    if let Some(s) = span {
        if s.end < s.start || s.line == 0 || s.column == 0 {
            return Err(IrError::new(
                layer,
                "E_SPAN",
                "invalid source range or one-based location",
                span,
            ));
        }
    }
    Ok(())
}
