//! One-step bit-netlist comparison (IR_SPEC §8.3). Only a completed
//! UNSAT query establishes equivalence under the matched boundary.
mod boundary;
mod check;
mod cnf;
mod encode;
pub(crate) mod evaluate;
mod migration;
mod miter;
mod partitions;
pub use migration::compare_lowerings;
pub(crate) use miter::{copy_logic, remap};
pub(crate) use partitions::Partitions;
mod probe;
pub mod sat;
pub(crate) mod word;

pub use boundary::{Boundary, Observable, Pair, Source};
pub use check::{Check, Verdict};
pub use cnf::{Cnf, Lit, Var};
pub use encode::Encoding;
pub use evaluate::{Difference, Sample};
pub use miter::{case_violation, CaseViolation, Miter};

use ir::BitError;

pub(crate) fn error(message: impl Into<String>) -> BitError {
    BitError {
        layer: "equiv",
        code: "E_EQUIV",
        message: message.into(),
        span: None,
        notes: vec![],
    }
}
