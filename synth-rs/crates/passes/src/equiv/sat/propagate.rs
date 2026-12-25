use super::{Lit, Solver};

impl Solver<'_> {
    pub(super) fn initialize(&mut self) {
        for (id, clause) in self.cnf.clauses().iter().enumerate() {
            match clause.as_slice() {
                [] => return self.fail(id),
                &[unit] => match self.value(unit) {
                    Some(false) => return self.fail(id),
                    Some(true) => continue,
                    None => self.assign(unit, Some(id)),
                },
                &[a, b, ..] => {
                    self.list(a).push(id);
                    self.list(b).push(id);
                }
            }
        }
        self.propagate();
    }

    fn value(&self, lit: Lit) -> Option<bool> {
        self.assignments[lit.var.index()].map(|a| a.value != lit.negated)
    }

    pub(super) fn list(&mut self, lit: Lit) -> &mut Vec<usize> {
        &mut self.lists[lit.var.index()][usize::from(lit.negated)]
    }

    fn fail(&mut self, id: usize) {
        self.conflict = Some(id);
        self.stats.conflicts += 1;
    }

    pub(super) fn propagate(&mut self) {
        while self.head < self.trail.len() {
            // Only clauses watching the newly false literal need attention.
            let false_lit = !self.trail[self.head];
            self.head += 1;
            let mut i = 0;
            while i < self.list(false_lit).len() {
                let id = self.list(false_lit)[i];
                self.stats.watch_visits += 1;
                let clause = self.clause(id);
                let positions = self.watched[id];
                let slot = usize::from(clause[positions[0]] != false_lit);
                debug_assert_eq!(clause[positions[slot]], false_lit);
                let other = positions[1 - slot];
                let remaining = clause[other];
                let value = self.value(remaining);
                if value == Some(true) {
                    i += 1;
                    continue;
                }
                // Moving to a non-false literal remains sound on undo:
                // undo can only make that literal unassigned.
                if let Some(pos) =
                    (0..clause.len()).find(|&j| j != other && self.value(clause[j]) != Some(false))
                {
                    let replacement = clause[pos];
                    self.watched[id][slot] = pos;
                    self.list(false_lit).swap_remove(i);
                    self.list(replacement).push(id);
                    self.stats.watch_moves += 1;
                    // Process the swapped-in clause at the same index.
                    continue;
                }
                // Keeping the list in place preserves unvisited entries if
                // a conflict interrupts this scan and the caller backtracks.
                if value == Some(false) {
                    return self.fail(id);
                }
                self.assign(remaining, Some(id));
                i += 1;
            }
        }
    }
}
