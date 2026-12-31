use crate::equiv::{
    sat::{Limits, Stats},
    Boundary, Verdict,
};
use ir::{BitCellKind::*, BitError, BitNetlist};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProofStatus {
    /// No formal checker has run.
    #[default]
    NotProven,
    /// The disagreement query was UNSAT for the specified boundary.
    Equivalent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProofStats {
    /// Local proof obligations and exact UNSAT cache hits (zero for a single miter).
    pub partitions: usize,
    pub reused: usize,
    pub sources: usize,
    pub observables: usize,
    pub variables: usize,
    pub clauses: usize,
    pub search: Stats,
    pub limits: Limits,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NetlistStats {
    pub cells: usize,
    pub bits: usize,
    pub registers: usize,
    /// Longest combinational path in primitive stages, including buffers.
    /// Inputs, constants and register outputs have depth zero.
    pub depth: usize,
}

impl NetlistStats {
    pub(crate) fn measure(net: &BitNetlist) -> Self {
        let mut stats = Self {
            cells: net.module.cells.len(),
            bits: net.module.bits.len(),
            ..Self::default()
        };
        let mut levels = BTreeMap::new();
        for c in &net.module.cells {
            match c.kind {
                Dff { .. } => stats.registers += 1,
                Const0 { .. } | Const1 { .. } => {}
                gate => {
                    let depth = gate
                        .inputs()
                        .map(|a| levels.get(&a).copied().unwrap_or(0))
                        .max()
                        .unwrap_or(0)
                        + 1;
                    levels.insert(gate.output(), depth);
                    stats.depth = stats.depth.max(depth);
                }
            }
        }
        stats
    }
}

/// Statistics for one verified bit transformation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PassStats {
    pub passes_run: usize,
    pub pass: &'static str,
    pub before: NetlistStats,
    pub after: NetlistStats,
    /// Number of cells rewritten or removed by this pass.
    pub changes: usize,
    pub proof: ProofStatus,
    pub proof_stats: ProofStats,
}

pub(crate) fn run_pass(
    pass: &'static str,
    input: &BitNetlist,
    limits: Limits,
    transform: impl FnOnce(&mut BitNetlist) -> usize,
) -> Result<(BitNetlist, PassStats), BitError> {
    input.validate()?;
    let mut output = input.clone();
    let changes = transform(&mut output);
    let proof_stats = verify(pass, Boundary::new(input, &output), limits)?;
    let stats = PassStats {
        passes_run: 1,
        pass,
        before: NetlistStats::measure(input),
        after: NetlistStats::measure(&output),
        changes,
        proof: ProofStatus::Equivalent,
        proof_stats,
    };
    Ok((output, stats))
}

/// Require equivalence on outputs and the full matched register boundary.
pub fn require_equivalent(
    reference: &BitNetlist,
    implementation: &BitNetlist,
    limits: Limits,
) -> Result<ProofStats, BitError> {
    verify("equiv", Boundary::new(reference, implementation), limits)
}

/// Shared commit point for bit transforms and the independent word check.
pub(crate) fn verify(
    pass: &str,
    boundary: Result<Boundary<'_>, BitError>,
    limits: Limits,
) -> Result<ProofStats, BitError> {
    verify_with_replay(false, pass, boundary, limits, |_, _| Ok(()))
}

pub(crate) fn verify_with_replay(
    reduce: bool,
    pass: &str,
    boundary: Result<Boundary<'_>, BitError>,
    limits: Limits,
    replay: impl FnOnce(&Boundary<'_>, &[bool]) -> Result<(), BitError>,
) -> Result<ProofStats, BitError> {
    let context = |mut e: BitError| {
        e.message = format!("{pass} verification: {}", e.message);
        e
    };
    let pair = boundary.map_err(context)?;
    let (check, prior) = if reduce && pair.large() {
        let (check, proof) = pair.check_reduced(limits).map_err(context)?;
        (check, Some(proof))
    } else {
        (pair.check(limits).map_err(context)?, None)
    };
    match check.verdict {
        Verdict::Equivalent => {
            let stats = ProofStats {
                partitions: 0,
                reused: 0,
                sources: pair.sources().len(),
                observables: pair.observables().len(),
                variables: check.variables,
                clauses: check.clauses,
                search: check.stats,
                limits,
            };
            Ok(prior.map_or(stats, |p| p.then(stats)))
        }
        Verdict::Different {
            assignment,
            differences,
        } => {
            replay(&pair, &assignment).map_err(context)?;
            let witness: Vec<_> = pair
                .sources()
                .iter()
                .zip(assignment)
                .map(|(source, value)| (source.label, value))
                .collect();
            let message = format!(
                "{pass} verification: SAT counterexample {witness:?}, differences {differences:?}"
            );
            Err(BitError {
                layer: "equiv",
                code: "E_EQUIV",
                message,
                span: None,
                notes: vec![],
            })
        }
    }
}

impl std::fmt::Display for ProofStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Equivalent => "Equivalent (UNSAT)",
            Self::NotProven => "NotProven",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ir::{BitBuilder, Direction::*};

    #[test]
    fn faulty_transform_reports_replayed_witness_and_preserves_input() {
        let mut net = BitBuilder::new("fault");
        let [a, b, y] = ["a", "b", "y"].map(|s| net.add_bit(s, None).unwrap());
        net.add_port("i", Input, vec![a, b]);
        net.add_port("y", Output, vec![y]);
        net.add_cell(And2 { a, b, y }, None).unwrap();
        let input = net.finish().unwrap();
        let err = run_pass("fault", &input, Limits::default(), |n| {
            n.module.cells[0].kind = Or2 { a, b, y };
            1
        })
        .unwrap_err();
        assert_eq!(err.code, "E_EQUIV");
        for part in [
            "fault verification",
            "SAT counterexample",
            "Input(",
            "Output(",
        ] {
            assert!(err.message.contains(part), "{err}");
        }
        let err = run_pass("invalid", &input, Limits::default(), |n| {
            n.module.cells.clear();
            1
        })
        .unwrap_err();
        assert_eq!(err.code, "E_UNDRIVEN");
        assert_eq!(input.module.cells[0].kind, And2 { a, b, y });
    }
}
