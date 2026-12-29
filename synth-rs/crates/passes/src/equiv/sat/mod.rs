//! Deterministic CDCL search and a separate low-level propagation interface.
mod analyze;
pub mod profile;
mod search;
pub use search::{solve, Limits, Outcome, Report};
pub(super) use search::{solve_with_probes, Probe};
mod propagate;

use super::{error, Cnf, Lit, Var};
use ir::BitError;

/// A variable's current value and the clause that forced it, if any.
/// Clause IDs start at zero. Learned clauses follow the original CNF.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Assignment {
    pub value: bool,
    pub level: usize,
    pub reason: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// All literals of this clause are false.
    Conflict(usize),
    /// Propagation reached a fixed point. Suggested decision, false first.
    Branch(Lit),
    /// Every variable has a value and there is no conflict.
    Complete,
}

/// Cumulative work across branches, including assignments later undone.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    pub decisions: usize,
    /// New assignments forced by clauses, including initial units.
    pub implications: usize,
    pub watch_visits: usize,
    pub watch_moves: usize,
    pub conflicts: usize,
    pub learned_clauses: usize,
    pub learned_literals: usize,
    /// Backtracks that skip at least one intervening decision level.
    pub nonchronological_jumps: usize,
}

pub struct Solver<'a> {
    cnf: &'a Cnf,
    // Original IDs never move. Learned clause IDs follow the original range.
    learned: Vec<Box<[Lit]>>,
    // Indexed by learned ID, allocated only once a long clause appears.
    partners: Vec<propagate::Pair>,
    #[cfg(test)]
    uncached: bool,
    #[cfg(test)]
    minimize: bool,
    assignments: Vec<Option<Assignment>>,
    // Each entry is the literal made true, in assignment order.
    trail: Vec<Lit>,
    // Entry i is the start of decision level i + 1. Root has no entry.
    starts: Vec<usize>,
    // First trail entry whose effects have not been processed.
    head: usize,
    // Lowest variable index that might still be free.
    next: usize,
    conflict: Option<usize>,
    // Positions within each non-unit clause, and inverse lists by literal.
    watched: Vec<[usize; 2]>,
    lists: Vec<[Vec<propagate::Watch>; 2]>,
    stats: Stats,
    propagation: Option<profile::Propagation>,
    #[cfg(test)]
    observations: study::Observations,
}

impl<'a> Solver<'a> {
    /// Attach clauses and propagate all root units before the first decision.
    pub fn new(cnf: &'a Cnf) -> Self {
        Self::initialize_solver(cnf, false)
    }

    fn initialize_solver(cnf: &'a Cnf, profile: bool) -> Self {
        let n = cnf.variable_count();
        let mut solver = Self {
            cnf,
            learned: Vec::new(),
            partners: Vec::new(),
            #[cfg(test)]
            uncached: false,
            #[cfg(test)]
            minimize: false,
            assignments: vec![None; n],
            trail: Vec::new(),
            starts: Vec::new(),
            head: 0,
            next: 0,
            conflict: None,
            watched: vec![[0, 1]; cnf.clauses().len()],
            lists: vec![Default::default(); n],
            stats: Stats::default(),
            propagation: profile.then(profile::Propagation::default),
            #[cfg(test)]
            observations: study::Observations::default(),
        };
        solver.initialize();
        solver
    }

    fn clause(&self, id: usize) -> &[Lit] {
        let original = self.cnf.clauses();
        if id < original.len() {
            &original[id]
        } else {
            &self.learned[id - original.len()]
        }
    }

    pub fn level(&self) -> usize {
        self.starts.len()
    }

    pub fn trail(&self) -> &[Lit] {
        &self.trail
    }

    pub fn assignment(&self, var: Var) -> Option<Assignment> {
        self.assignments.get(var.index()).copied().flatten()
    }

    pub fn stats(&self) -> Stats {
        self.stats
    }

    pub fn state(&self) -> State {
        if let Some(id) = self.conflict {
            State::Conflict(id)
        } else if self.next == self.assignments.len() {
            State::Complete
        } else {
            State::Branch(!Var(self.next).positive())
        }
    }

    /// Start one level with any free literal, then propagate. Inspect
    /// state() for a logical conflict. Invalid calls leave state intact.
    pub fn decide(&mut self, lit: Lit) -> Result<(), BitError> {
        if self.conflict.is_some() {
            return Err(error("backtrack before deciding after a conflict"));
        }
        if !matches!(self.assignments.get(lit.var.index()), Some(None)) {
            return Err(error(format!(
                "variable {} is outside the formula or already assigned",
                lit.var.index()
            )));
        }
        self.starts.push(self.trail.len());
        self.stats.decisions += 1;
        self.assign(lit, None);
        self.propagate();
        Ok(())
    }

    /// Retain levels 0..=level. A no-op preserves any current conflict.
    /// Each retained prefix was fully propagated before a decision began.
    pub fn backtrack(&mut self, level: usize) -> Result<(), BitError> {
        if level > self.level() {
            return Err(error(format!(
                "cannot backtrack from level {} to {level}",
                self.level()
            )));
        }
        if level == self.level() {
            return Ok(());
        }
        for lit in self.trail.drain(self.starts[level]..) {
            let i = lit.var.index();
            self.assignments[i] = None;
            self.next = self.next.min(i);
        }
        self.starts.truncate(level);
        self.head = self.trail.len();
        self.conflict = None;
        Ok(())
    }

    fn assign(&mut self, lit: Lit, reason: Option<usize>) {
        debug_assert!(self.assignments[lit.var.index()].is_none());
        self.assignments[lit.var.index()] = Some(Assignment {
            value: !lit.negated,
            level: self.level(),
            reason,
        });
        self.trail.push(lit);
        self.stats.implications += usize::from(reason.is_some());
        while matches!(self.assignments.get(self.next), Some(Some(_))) {
            self.next += 1;
        }
    }
}

#[cfg(test)]
pub(super) mod study;
#[cfg(test)]
mod tests;
