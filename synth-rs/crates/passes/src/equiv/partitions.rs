//! Shared cumulative SAT budget and exact formula cache for one lowering.
use super::{sat, Cnf, Miter};
use crate::ProofStats;
use ir::BitError;
use std::collections::HashSet;

#[derive(Default)]
pub(crate) struct Partitions {
    proved: HashSet<Cnf>,
    cached_clauses: usize,
    pub stats: ProofStats,
}

impl Partitions {
    pub fn new(sources: usize, observables: usize, limits: sat::Limits) -> Self {
        Self {
            stats: ProofStats {
                sources,
                observables,
                limits,
                ..Default::default()
            },
            ..Default::default()
        }
    }
    pub fn check(&mut self, miter: Miter) -> Result<bool, BitError> {
        let query = miter.disagreement_cnf()?;
        let cnf = query.cnf();
        self.stats.partitions += 1;
        if self.proved.contains(cnf) {
            self.stats.reused += 1;
            return Ok(true);
        }
        let hints = miter
            .probes(&query, true)
            .chain(miter.simulation_probes(&query));
        let report = sat::solve_with_probes(cnf, self.stats.remaining(), hints)?;
        self.stats.search.accumulate(report.stats);
        self.stats.variables += cnf.variable_count();
        self.stats.clauses += cnf.clauses().len();
        if matches!(report.outcome, sat::Outcome::Sat(_)) {
            return Ok(false);
        }
        // Exact formula equality, including the asserted disagreement.
        if cnf.variable_count() <= 4096 && self.cached_clauses + cnf.clauses().len() <= 1_500_000 {
            self.cached_clauses += cnf.clauses().len();
            self.proved.insert(cnf.clone());
        }
        Ok(true)
    }
}

impl ProofStats {
    pub(crate) fn remaining(&self) -> sat::Limits {
        let s = self.search;
        let l = self.limits;
        sat::Limits {
            max_decisions: l.max_decisions - s.decisions,
            max_conflicts: l.max_conflicts - s.conflicts,
            max_learned_literals: l.max_learned_literals - s.learned_literals,
        }
    }

    pub(crate) fn then(self, mut full: ProofStats) -> ProofStats {
        full.search.accumulate(self.search);
        full.variables += self.variables;
        full.clauses += self.clauses;
        full.limits = self.limits;
        full.partitions += self.partitions;
        full.reused += self.reused;
        full
    }
}
