//! Layered intermediate representations. Word, bit and AIG layers implement IR v0.3.
pub mod aig;
mod aig_builder;
mod aig_validate;
pub mod bit;
mod bit_builder;
mod bit_validate;
mod builder;
mod diagnostic;
pub mod mapped;
mod topology;
pub mod trace;
mod validate;
pub mod word;

pub use aig::*;
pub use aig_builder::AigBuilder;
pub use aig_validate::validate_aig;
pub use bit::*;
pub use bit_builder::BitBuilder;
pub use bit_validate::validate_bit;
pub use builder::WordBuilder;
pub use diagnostic::{check_span, AigError, BitError, IrError, WordError};
pub use validate::validate;
pub use word::*;

pub use mapped::*;
pub use topology::order as combinational_order;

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
    fn netlists_default_to_empty() {
        assert_eq!(Aig::default().and_nodes.len(), 0);
        assert_eq!(MappedNetlist::default().module.instances.len(), 0);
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
