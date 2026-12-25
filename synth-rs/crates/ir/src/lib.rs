//! Layered intermediate representations. Word and bit layers implement IR v0.1.
pub mod bit;
mod bit_builder;
mod bit_validate;
mod builder;
mod diagnostic;
mod topology;
mod validate;
pub mod word;

pub use bit::*;
pub use bit_builder::BitBuilder;
pub use bit_validate::validate_bit;
pub use builder::WordBuilder;
pub use diagnostic::{BitError, WordError};
pub use validate::validate;
pub use word::*;

/// And-inverter graph placeholder.
///
/// See `docs/synth-rs/IR_SPEC.md` for the AIG contract.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Aig {
    /// Design or module name.
    pub name: String,
    /// Number of AND nodes (placeholder count).
    pub and_count: usize,
}

/// Technology-mapped netlist placeholder.
///
/// See `docs/synth-rs/IR_SPEC.md` for the mapped netlist contract.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MappedNetlist {
    /// Design or module name.
    pub name: String,
    /// Number of mapped cells (placeholder count).
    pub cell_count: usize,
}

/// Basic source text statistics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SourceStats {
    /// Size of the source text in bytes.
    pub bytes: usize,
    /// Number of lines in the source text.
    pub lines: usize,
}

/// Compute basic byte and line counts for a source string.
pub fn source_stats(source: &str) -> SourceStats {
    SourceStats {
        bytes: source.len(),
        lines: source.lines().count(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholder_netlists_default_to_empty() {
        assert_eq!(Aig::default().and_count, 0);
        assert_eq!(MappedNetlist::default().cell_count, 0);
    }

    #[test]
    fn source_stats_counts_bytes_and_lines() {
        let stats = source_stats("abc\ndef\n");
        assert_eq!(stats.bytes, 8);
        assert_eq!(stats.lines, 2);
    }

    #[test]
    fn source_stats_handles_empty_text() {
        let stats = source_stats("");
        assert_eq!(stats.bytes, 0);
        assert_eq!(stats.lines, 0);
    }
}
