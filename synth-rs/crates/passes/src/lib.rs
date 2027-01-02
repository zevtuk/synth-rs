//! Pure netlist transformations for the bit, AIG and mapped layers (IR_SPEC §§5–7).
pub mod aig;
pub mod budget;
pub mod sequential;
pub mod techmap;
pub use aig::{aig, AigPass, AigPassStats, AigStats};
mod bitblast;
pub use bitblast::{bitblast, Adder, BitLowerPass, BitLowerStats};

mod const_prop;
mod dce;
pub mod equiv;
mod hashing;
mod stats;

pub use const_prop::{const_prop, const_prop_with_limits};
pub use dce::{dce, dce_with_limits};
pub use hashing::{hashing, hashing_with_limits};
pub use stats::{require_equivalent, NetlistStats, PassStats, ProofStats, ProofStatus};
pub use techmap::{techmap, TechMapPass, TechMapStats};

/// Placeholder for word-level optimization passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OptPass;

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
