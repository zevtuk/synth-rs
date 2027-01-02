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
        self.check_retained(miter).map(|(proved, _)| proved)
    }

    /// Only for an identical construction whose CNF is already in this
    /// proof's non-evicting cache.
    pub(crate) fn reuse(&mut self) {
        self.stats.partitions += 1;
        self.stats.reused += 1;
        ir::trace::count(|w| {
            w.partitions += 1;
            w.hits += 1;
        });
    }

    /// Return (UNSAT, retained). Oversize formulas must be solved again.
    pub(crate) fn check_retained(&mut self, miter: Miter) -> Result<(bool, bool), BitError> {
        let query = miter.disagreement_cnf()?;
        let cnf = query.cnf();
        if self.proved.contains(cnf) {
            self.reuse();
            return Ok((true, true));
        }
        self.stats.partitions += 1;
        ir::trace::count(|w| w.partitions += 1);
        let hints = miter
            .probes(&query, true)
            .chain(miter.simulation_probes(&query));
        let report = sat::solve_with_probes(cnf, self.stats.remaining(), hints)?;
        self.stats.search.accumulate(report.stats);
        self.stats.variables += cnf.variable_count();
        self.stats.clauses += cnf.clauses().len();
        if matches!(report.outcome, sat::Outcome::Sat(_)) {
            return Ok((false, false));
        }
        // Exact formula equality, including the asserted disagreement.
        if cnf.variable_count() <= 4096 && self.cached_clauses + cnf.clauses().len() <= 1_500_000 {
            self.cached_clauses += cnf.clauses().len();
            self.proved.insert(cnf.clone());
            return Ok((true, true));
        }
        Ok((true, false))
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

#[cfg(test)]
mod tests {
    use super::*;
    use ir::{BitBuilder, Direction};
    #[test]
    fn full_cache_does_not_authorize_reuse() {
        let mut b = BitBuilder::new("test");
        let x = b.add_bit("x", None).unwrap();
        b.add_port("x", Direction::Input, vec![x]);
        let query = Miter::compare(b, std::iter::once((x, x))).unwrap();
        let mut p = Partitions::new(1, 1, sat::Limits::default());
        p.cached_clauses = 1_500_000;
        for _ in 0..2 {
            assert_eq!(p.check_retained(query.clone()).unwrap(), (true, false));
        }
        assert_eq!(p.stats.partitions, 2);
        assert_eq!(p.stats.reused, 0);
        assert!(p.proved.is_empty());
    }
}
