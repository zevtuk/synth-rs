//! Synthesis pass skeleton (M0).
//!
//! M0 defines only placeholder pass types and a statistics record. No
//! optimization or technology-mapping passes are implemented yet.

/// Statistics collected while running synthesis passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PassStats {
    /// Number of passes executed.
    pub passes_run: usize,
    /// Number of netlist changes made by passes.
    pub changes: usize,
}

/// Placeholder for word-level optimization passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OptPass;

/// Placeholder for bit-level lowering passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BitLowerPass;

/// Placeholder for AIG construction passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AigPass;

/// Placeholder for technology mapping passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TechMapPass;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pass_stats_defaults_to_zero() {
        let stats = PassStats::default();
        assert_eq!(stats.passes_run, 0);
        assert_eq!(stats.changes, 0);
    }
}
