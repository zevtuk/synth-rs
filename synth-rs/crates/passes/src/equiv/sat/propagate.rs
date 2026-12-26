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
        if let Some(mut profile) = self.propagation.take() {
            let start = std::time::Instant::now();
            self.drain_trail(Some(&mut profile.widths));
            profile.elapsed += start.elapsed();
            profile.calls += 1;
            self.propagation = Some(profile);
        } else {
            self.drain_trail(None);
        }
    }

    #[inline(always)]
    fn drain_trail(&mut self, mut widths: Option<&mut [super::profile::Visits; 3]>) {
        while self.head < self.trail.len() {
            // Only clauses watching the newly false literal need attention.
            let false_lit = !self.trail[self.head];
            self.head += 1;
            let mut i = 0;
            while i < self.list(false_lit).len() {
                let id = self.list(false_lit)[i];
                self.stats.watch_visits += 1;
                let clause = self.clause(id);
                let visits = widths
                    .as_deref_mut()
                    .map(|w| &mut w[clause.len().min(4) - 2]);
                // Binary watches never move, including learned ones. Read the
                // partner directly, preserving list order and the reason ID.
                let (remaining, value) = if let &[a, b] = clause {
                    debug_assert!(a == false_lit || b == false_lit);
                    let partner = if a == false_lit { b } else { a };
                    (partner, self.value(partner))
                } else {
                    let positions = self.watched[id];
                    let slot = usize::from(clause[positions[0]] != false_lit);
                    debug_assert_eq!(clause[positions[slot]], false_lit);
                    let other = positions[1 - slot];
                    let remaining = clause[other];
                    let value = self.value(remaining);
                    if value != Some(true) {
                        // The only possible replacement in a ternary clause
                        // is the position outside the two distinct watches.
                        let replacement = if clause.len() == 3 {
                            let pos = 3 - positions[0] - positions[1];
                            (self.value(clause[pos]) != Some(false)).then_some(pos)
                        } else {
                            (0..clause.len())
                                .find(|&j| j != other && self.value(clause[j]) != Some(false))
                        };
                        if let Some(pos) = replacement {
                            // Undo can only make a non-false literal unassigned.
                            let replacement = clause[pos];
                            self.watched[id][slot] = pos;
                            self.list(false_lit).swap_remove(i);
                            self.list(replacement).push(id);
                            self.stats.watch_moves += 1;
                            if let Some(v) = visits {
                                v.moved += 1;
                            }
                            // Process the swapped-in clause at the same index.
                            continue;
                        }
                    }
                    (remaining, value)
                };
                if value == Some(true) {
                    if let Some(v) = visits {
                        v.satisfied += 1;
                    }
                    i += 1;
                    continue;
                }
                // Keeping the list in place preserves unvisited entries if
                // a conflict interrupts this scan and the caller backtracks.
                if value == Some(false) {
                    if let Some(v) = visits {
                        v.conflict += 1;
                    }
                    return self.fail(id);
                }
                if let Some(v) = visits {
                    v.implied += 1;
                }
                self.assign(remaining, Some(id));
                i += 1;
            }
        }
    }
}
