//! Test-only measurements from the ordinary CDCL loop, including limit exits.
use super::{Cnf, Limits, Lit, Outcome, Probe, Solver, Stats};

#[derive(Default)]
pub(super) struct Observations {
    pub(super) spare: usize,
    required: usize,
    optional: usize,
    learned_conflicts: usize,
    fallback_conflicts: usize,
    max_level: usize,
}

impl Observations {
    pub(super) fn branch(&mut self, plan: &Probe, choice: Lit) {
        if plan.choices[..plan.required].contains(&choice) {
            self.required += 1;
        } else {
            self.optional += 1;
        }
    }

    pub(super) fn conflict(&mut self, level: usize, learned: bool, fallback: bool) {
        self.learned_conflicts += usize::from(learned);
        self.fallback_conflicts += usize::from(fallback);
        self.max_level = self.max_level.max(level);
    }
}

#[derive(Clone, Copy, Debug)]
pub(in crate::equiv) enum Engine {
    Uncached,
    Cached,
    Minimized,
}

pub(in crate::equiv) struct Measurement {
    pub outcome: &'static str,
    pub stats: Stats,
    pub model: Option<Vec<bool>>,
    pub required: usize,
    pub optional: usize,
    pub learned_conflicts: usize,
    pub fallback_conflicts: usize,
    pub max_level: usize,
    pub widths: [usize; 7],
    pub widest: usize,
    pub long_visits: usize,
    pub spare: usize,
    pub elapsed: std::time::Duration,
    pub satisfied_long: usize,
}

pub(in crate::equiv) fn measure_with(
    cnf: &Cnf,
    plans: impl Iterator<Item = Probe>,
    engine: Engine,
) -> Measurement {
    let mut solver = Solver::initialize_solver(cnf, true);
    solver.uncached = matches!(engine, Engine::Uncached);
    solver.minimize = matches!(engine, Engine::Minimized);
    let (outcome, model) = match solver.search(Limits::default(), plans) {
        Ok(Outcome::Unsat) => ("UNSAT", None),
        Ok(Outcome::Sat(model)) => ("SAT", Some(model)),
        Err(e) if e.code == "E_LIMIT" => {
            let limit = ["max_conflicts", "max_decisions", "max_learned_literals"]
                .into_iter()
                .find(|name| e.message.contains(&format!("{name} exhausted")))
                .unwrap();
            (limit, None)
        }
        Err(e) => panic!("{e}"),
    };
    // Only attached clauses count. A rejected last clause on a budget
    // exit and a root conflict both produce no new learned clause.
    let stats = solver.stats();
    let mut widths = [0; 7];
    for clause in &solver.learned {
        let bucket = match clause.len() {
            0 => unreachable!(),
            1 => 0,
            2 => 1,
            3 => 2,
            4..=8 => 3,
            9..=16 => 4,
            17..=32 => 5,
            _ => 6,
        };
        widths[bucket] += 1;
    }
    assert_eq!(widths.iter().sum::<usize>(), stats.learned_clauses);
    assert_eq!(
        solver.learned.iter().map(|c| c.len()).sum::<usize>(),
        stats.learned_literals
    );
    let long = solver.propagation.unwrap().widths[2];
    let o = solver.observations;
    Measurement {
        outcome,
        stats,
        model,
        required: o.required,
        optional: o.optional,
        learned_conflicts: o.learned_conflicts,
        max_level: o.max_level,
        fallback_conflicts: o.fallback_conflicts,
        widths,
        widest: solver.learned.iter().map(|c| c.len()).max().unwrap_or(0),
        spare: o.spare,
        elapsed: solver.propagation.unwrap().elapsed,
        satisfied_long: long.satisfied,
        long_visits: long.satisfied + long.moved + long.implied + long.conflict,
    }
}
