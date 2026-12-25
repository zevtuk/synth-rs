//! Elaboration from the parsed AST to the word-level IR (M0 skeleton).
//!
//! M0 provides only the `elaborate` entry point; it always reports that
//! elaboration is not implemented yet.

use std::fmt;

/// Error returned by elaboration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElaborateError {
    /// Human-readable error message.
    pub message: String,
}

impl ElaborateError {
    /// Create an elaboration error with a message.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for ElaborateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for ElaborateError {}

/// Elaborate a parsed AST into a word-level netlist.
///
/// M0 stub: always returns an error stating that elaboration is not
/// implemented at M0.
pub fn elaborate(_ast: &sv_frontend::Ast) -> Result<ir::WordNetlist, ElaborateError> {
    Err(ElaborateError::new("elaboration not implemented at M0"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elaborate_reports_not_implemented_at_m0() {
        let ast = sv_frontend::Ast::default();
        let err = elaborate(&ast).expect_err("M0 elaboration must not succeed");
        assert!(err.message.contains("not implemented at M0"));
    }
}
