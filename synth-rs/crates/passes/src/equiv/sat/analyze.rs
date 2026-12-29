use super::{error, Lit, Solver};
use ir::BitError;

impl Solver<'_> {
    /// Resolve the conflict against implication reasons in reverse trail
    /// order until just one current-level literal remains (first UIP).
    /// Return its asserting clause and the highest other decision level.
    pub(super) fn analyze(&self, conflict: usize) -> Result<(Vec<Lit>, usize), BitError> {
        let mut seen = vec![false; self.assignments.len()];
        let mut pending = 0;
        let mut lower = Vec::new();
        let mut jump = 0;
        let mut reason = conflict;
        let mut trail = self.trail.iter().rev();
        loop {
            // Every new literal is false on this branch. A resolved pivot
            // remains marked, so its occurrence in its reason is skipped.
            for &lit in self.clause(reason) {
                if std::mem::replace(&mut seen[lit.var.index()], true) {
                    continue;
                }
                let a = self
                    .assignment(lit.var)
                    .ok_or_else(|| error("unassigned conflict literal"))?;
                if a.value != lit.negated {
                    return Err(error("satisfied literal in conflict analysis"));
                }
                if a.level == self.level() {
                    pending += 1;
                } else if a.level != 0 {
                    // Root facts hold in every branch. Other levels stay in
                    // the clause, with the highest level watched after undo.
                    lower.push(lit);
                    if a.level > jump {
                        jump = a.level;
                        let last = lower.len() - 1;
                        lower.swap(0, last);
                    }
                }
            }
            if pending == 0 {
                return Err(error("conflict missing a current-level literal"));
            }
            let &pivot = trail
                .find(|p| seen[p.var.index()])
                .ok_or_else(|| error("missing trail pivot"))?;
            pending -= 1;
            if pending == 0 {
                #[cfg(test)]
                if self.minimize {
                    // Every non-root antecedent of a lower-level implication
                    // is also below the current level. At those levels seen
                    // marks exactly the clause and any visited root facts.
                    // Dependencies point strictly backwards on the trail.
                    lower.retain(|lit| {
                        let Some(id) = self.assignment(lit.var).unwrap().reason else {
                            return true;
                        };
                        self.clause(id).iter().any(|p| {
                            !seen[p.var.index()] && self.assignment(p.var).unwrap().level != 0
                        })
                    });
                    jump = 0;
                    for i in 0..lower.len() {
                        let level = self.assignment(lower[i].var).unwrap().level;
                        if level > jump {
                            jump = level;
                            lower.swap(0, i);
                        }
                    }
                }
                lower.insert(0, !pivot);
                return Ok((lower, jump));
            }
            reason = self
                .assignment(pivot.var)
                .and_then(|a| a.reason)
                .ok_or_else(|| error("decision reached before first UIP"))?;
        }
    }

    pub(super) fn learn(&mut self, clause: Vec<Lit>, jump: usize) -> Result<(), BitError> {
        let from = self.level();
        self.backtrack(jump)?;
        let asserting = clause[0];
        if self.assignment(asserting.var).is_some()
            || clause[1..].iter().any(|lit| {
                self.assignment(lit.var)
                    .is_none_or(|a| a.value != lit.negated)
            })
        {
            return Err(error("learned clause is not asserting after backjump"));
        }
        self.stats.nonchronological_jumps += usize::from(from - jump > 1);
        let id = self.attach(clause);
        self.assign(asserting, Some(id));
        self.propagate();
        Ok(())
    }

    pub(super) fn attach(&mut self, clause: Vec<Lit>) -> usize {
        let asserting = clause[0];
        let id = self.watched.len();
        self.watched.push([0, 1]);
        if clause.len() > 1 {
            self.list(asserting).push(id);
            self.list(clause[1]).push(id);
        }
        self.stats.learned_clauses += 1;
        self.stats.learned_literals += clause.len();
        if clause.len() >= 4 {
            #[cfg(test)]
            let cache = !self.uncached;
            #[cfg(not(test))]
            let cache = true;
            if cache {
                self.partners.resize(self.learned.len(), Default::default());
                self.partners
                    .push(super::propagate::Pair::new(asserting, clause[1]));
            }
        }
        #[cfg(test)]
        {
            self.observations.spare += clause.capacity() - clause.len();
        }
        self.learned.push(clause.into_boxed_slice());
        id
    }
}
