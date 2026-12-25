use std::sync::Arc;

/// Half-open byte range, with one-based line and byte column at the start.
/// All spans from a single lexer share the file name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceSpan {
    pub file: Arc<str>,
    pub start: u64,
    pub end: u64,
    pub line: u32,
    pub column: u32,
}

impl SourceSpan {
    pub fn start(file: &str) -> Self {
        Self {
            file: file.into(),
            start: 0,
            end: 0,
            line: 1,
            column: 1,
        }
    }
}
