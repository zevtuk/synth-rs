use super::{error, profile, Cnf, Lit, Solver, State, Stats};
use ir::BitError;

/// Deterministic budgets for one search. Exhaustion returns E_LIMIT.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub max_decisions: usize,
    pub max_conflicts: usize,
    pub max_learned_literals: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_decisions: 1_000_000,
            max_conflicts: 100_000,
            max_learned_literals: 4_000_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Sat(Vec<bool>),
    Unsat,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub outcome: Outcome,
    pub stats: Stats,
    pub limits: Limits,
}

/// Always start at the root. A conflict under caller-chosen assumptions
/// must never be mistaken for a proof about the whole formula.
pub fn solve(cnf: &Cnf, limits: Limits) -> Result<Report, BitError> {
    solve_with_probes(cnf, limits, std::iter::empty())
}

/// Candidate literals followed by optional split variables. A forced
/// disagreement with the required prefix ends this probe alone.
pub(in crate::equiv) struct Probe {
    pub required: usize,
    /// Consider caching a propagated implication between the first two
    /// choices, independent of how many split decisions are required.
    pub cache_prefix: bool,
    pub choices: Vec<Lit>,
}

impl Probe {
    pub fn all(choices: Vec<Lit>) -> Self {
        Self {
            required: choices.len(),
            cache_prefix: false,
            choices,
        }
    }
}

// Probe plans only suggest decisions. Contradictory or inconclusive plans
// can be discarded. Only conflict analysis and propagation justify learning.
pub(in crate::equiv) fn solve_with_probes(
    cnf: &Cnf,
    limits: Limits,
    plans: impl Iterator<Item = Probe>,
) -> Result<Report, BitError> {
    let clock = ir::trace::enabled().then(std::time::Instant::now);
    let start = profile::start();
    let mut solver = Solver::initialize_solver(cnf, start.is_some());
    let result = solver.search(limits, plans);
    if let Some(clock) = clock {
        let stats = solver.stats();
        ir::trace::count(|w| {
            w.sat_ns += clock.elapsed().as_nanos();
            w.queries += 1;
            w.decisions += stats.decisions;
            w.conflicts += stats.conflicts;
        });
    }
    if let Some(start) = start {
        profile::record(profile::Query {
            elapsed: start.elapsed(),
            variables: cnf.variable_count(),
            clauses: cnf.clauses().len(),
            stats: solver.stats(),
            propagation: solver.propagation.unwrap(),
            limits,
            outcome: match &result {
                Ok(Outcome::Sat(_)) => "SAT",
                Ok(Outcome::Unsat) => "UNSAT",
                Err(error) => error.code,
            },
        });
    }
    let outcome = result?;
    Ok(Report {
        outcome,
        stats: solver.stats(),
        limits,
    })
}

impl Solver<'_> {
    pub(super) fn probe_choice(&self, plan: &Probe) -> Option<Lit> {
        for (i, &lit) in plan.choices.iter().enumerate() {
            match self.assignment(lit.var) {
                None => return Some(lit),
                Some(a) if i < plan.required && a.value == lit.negated => return None,
                Some(_) => {}
            }
        }
        None
    }

    pub(super) fn search(
        &mut self,
        limits: Limits,
        mut plans: impl Iterator<Item = Probe>,
    ) -> Result<Outcome, BitError> {
        let exhausted = |limit: &str, stats: Stats| BitError {
            code: "E_LIMIT",
            ..error(format!(
                "SAT unknown: {limit} exhausted; {limits:?}, {stats:?}"
            ))
        };
        let mut plan = plans.next();
        loop {
            match self.state() {
                State::Complete => {
                    let model = self
                        .assignments
                        .iter()
                        .map(|a| a.map(|a| a.value))
                        .collect::<Option<Vec<_>>>()
                        .ok_or_else(|| error("incomplete SAT model"))?;
                    if !self.cnf.is_satisfied_by(&model)? {
                        return Err(error("SAT model failed original CNF validation"));
                    }
                    return Ok(Outcome::Sat(model));
                }
                State::Branch(lit) => {
                    if self.stats.decisions >= limits.max_decisions {
                        return Err(exhausted("max_decisions", self.stats));
                    }
                    if let Some(choices) = &plan {
                        if let Some(choice) = self.probe_choice(choices) {
                            #[cfg(test)]
                            self.observations.branch(choices, choice);
                            self.decide(choice)?;
                            continue;
                        }
                        // At level one, propagation under a single decision
                        // proves the binary implication directly.
                        let implication = if self.level() == 1
                            && (choices.required == 2
                                || (choices.cache_prefix && choices.required > 2))
                            && limits.max_learned_literals - self.stats.learned_literals >= 2
                        {
                            let a = self.trail[self.starts[0]];
                            let b = choices.choices[1];
                            (a == choices.choices[0]
                                && a.var != b.var
                                && self
                                    .assignment(b.var)
                                    .is_some_and(|v| v.value == b.negated && v.level == 1))
                            .then_some([!a, !b])
                        } else {
                            None
                        };
                        self.backtrack(0)?;
                        if let Some(pair) = implication {
                            self.attach(pair.to_vec());
                        }
                        plan = plans.next();
                    } else {
                        self.decide(lit)?;
                    }
                }
                State::Conflict(id) => {
                    #[cfg(test)]
                    self.observations.conflict(
                        self.level(),
                        id >= self.cnf.clauses().len(),
                        plan.is_none(),
                    );
                    if self.stats.conflicts > limits.max_conflicts {
                        return Err(exhausted("max_conflicts", self.stats));
                    }
                    if self.level() == 0 {
                        return Ok(Outcome::Unsat);
                    }
                    let (clause, jump) = self.analyze(id)?;
                    if clause.len() > limits.max_learned_literals - self.stats.learned_literals {
                        return Err(exhausted("max_learned_literals", self.stats));
                    }
                    self.learn(clause, jump)?;
                }
            }
        }
    }
}
