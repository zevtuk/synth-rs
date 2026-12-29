use super::{Lit, Solver};

// XOR of two distinct literal indices. Given either watch, recover the
// other in one word without loading the clause or its watch positions.
// Zero denotes no pair. Variable indices fit because each has two lists.
#[derive(Clone, Copy, Default)]
pub(super) struct Pair(usize);

// Binary watches are permanent. Cache the partner in the list entry so
// the common case needs neither a clause lookup nor a watch-position load.
#[derive(Clone, Copy)]
pub(super) struct Watch {
    id: usize,
    binary: Pair,
}

impl Pair {
    fn index(l: Lit) -> usize {
        2 * l.var.index() + usize::from(l.negated)
    }

    pub(super) fn new(a: Lit, b: Lit) -> Self {
        debug_assert_ne!(a.var, b.var);
        Self(Self::index(a) ^ Self::index(b))
    }

    pub(super) fn other(self, l: Lit) -> Lit {
        let index = self.0 ^ Self::index(l);
        Lit {
            var: super::Var(index / 2),
            negated: index & 1 != 0,
        }
    }
}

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
                    self.watch(id, a, b, clause.len());
                }
            }
        }
        self.propagate();
    }

    pub(super) fn watch(&mut self, id: usize, a: Lit, b: Lit, len: usize) {
        let binary = if len == 2 {
            Pair::new(a, b)
        } else {
            Pair::default()
        };
        let entry = Watch { id, binary };
        self.list(a).push(entry);
        self.list(b).push(entry);
    }

    fn value(&self, lit: Lit) -> Option<bool> {
        self.assignments[lit.var.index()].map(|a| a.value != lit.negated)
    }

    fn list(&mut self, lit: Lit) -> &mut Vec<Watch> {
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
                let watch = self.list(false_lit)[i];
                let id = watch.id;
                self.stats.watch_visits += 1;
                let (remaining, value, visits) = if watch.binary.0 != 0 {
                    let partner = watch.binary.other(false_lit);
                    (
                        partner,
                        self.value(partner),
                        widths.as_deref_mut().map(|w| &mut w[0]),
                    )
                } else {
                    // Original clauses never use the learned watch cache.
                    let original = self.cnf.clauses();
                    let clause = if id < original.len() {
                        original[id].as_slice()
                    } else {
                        let learned = id - original.len();
                        if let Some(&pair) = self.partners.get(learned) {
                            if pair.0 != 0 && self.value(pair.other(false_lit)) == Some(true) {
                                if let Some(w) = widths.as_deref_mut() {
                                    w[2].satisfied += 1;
                                }
                                i += 1;
                                continue;
                            }
                        }
                        &self.learned[learned]
                    };
                    let visits = widths
                        .as_deref_mut()
                        .map(|w| &mut w[clause.len().min(4) - 2]);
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
                            if clause.len() > 3 && id >= original.len() {
                                if let Some(pair) = self.partners.get_mut(id - original.len()) {
                                    *pair = Pair::new(remaining, replacement);
                                }
                            }
                            self.watched[id][slot] = pos;
                            self.list(false_lit).swap_remove(i);
                            self.list(replacement).push(watch);
                            self.stats.watch_moves += 1;
                            if let Some(v) = visits {
                                v.moved += 1;
                            }
                            // Process the swapped-in clause at the same index.
                            continue;
                        }
                    }
                    (remaining, value, visits)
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
