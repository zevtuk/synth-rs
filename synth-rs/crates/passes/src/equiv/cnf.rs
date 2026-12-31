//! Typed, zero-based SAT variables. No signed integer or sentinel literal.
use super::error;
use ir::BitError;
use std::ops::Not;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Var(pub(super) usize);

impl Var {
    pub fn index(self) -> usize {
        self.0
    }

    pub fn positive(self) -> Lit {
        Lit {
            var: self,
            negated: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Lit {
    pub var: Var,
    pub negated: bool,
}

impl Not for Lit {
    type Output = Self;
    fn not(self) -> Self {
        Self {
            negated: !self.negated,
            ..self
        }
    }
}

/// A conjunction of clauses. Each clause is a disjunction of literals.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Cnf {
    variables: usize,
    clauses: Vec<Vec<Lit>>,
}

impl Cnf {
    pub(super) fn new(variables: usize) -> Self {
        Self {
            variables,
            clauses: Vec::new(),
        }
    }

    pub fn variable_count(&self) -> usize {
        self.variables
    }

    pub fn clauses(&self) -> &[Vec<Lit>] {
        &self.clauses
    }

    // A repeated operand can introduce duplicate or complementary literals.
    // Normalize each short gate clause before the solver sees it.
    pub(super) fn push<const N: usize>(&mut self, mut clause: [Lit; N]) {
        debug_assert!(clause.iter().all(|l| l.var.index() < self.variables));
        clause.sort_unstable();
        let mut unique = Vec::with_capacity(N);
        for lit in clause {
            if unique.last() == Some(&!lit) {
                return; // tautology
            }
            if unique.last() != Some(&lit) {
                unique.push(lit);
            }
        }
        self.clauses.push(unique);
    }

    /// Check a complete assignment, including internal gate variables.
    pub fn is_satisfied_by(&self, model: &[bool]) -> Result<bool, BitError> {
        if model.len() != self.variables {
            return Err(error(format!(
                "expected {} CNF variables, got {}",
                self.variables,
                model.len()
            )));
        }
        Ok(self.clauses.iter().all(|clause| {
            clause
                .iter()
                .any(|lit| model[lit.var.index()] != lit.negated)
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_formula_empty_clause_and_normalization() {
        let mut f = Cnf::new(2);
        let a = Var(0).positive();
        let b = Var(1).positive();
        f.push([b, !a, a]);
        assert!(f.clauses().is_empty());
        assert!(f.is_satisfied_by(&[false, false]).unwrap());
        f.push([!b, !b]);
        assert_eq!(f.clauses(), &[vec![!b]]);
        assert!(!f.is_satisfied_by(&[false, true]).unwrap());
        f.push([]);
        assert!(!f.is_satisfied_by(&[false, false]).unwrap());
    }
}
