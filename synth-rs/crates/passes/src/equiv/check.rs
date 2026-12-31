use super::{error, sat, Boundary, Difference, Sample};
use ir::BitError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict<'a> {
    Equivalent,
    Different {
        /// Primary input and Q values in Boundary::sources() order.
        assignment: Vec<bool>,
        differences: Vec<Difference<'a>>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check<'a> {
    pub verdict: Verdict<'a>,
    pub variables: usize,
    pub clauses: usize,
    pub stats: sat::Stats,
    pub limits: sat::Limits,
}

impl<'a> Boundary<'a> {
    /// Compare the matched output and register-pin functions. Errors,
    /// including budget exhaustion, produce no verdict.
    pub fn check(&self, limits: sat::Limits) -> Result<Check<'a>, BitError> {
        self.check_timed(limits, &mut sat::profile::SweepTimer::default())
    }

    pub(crate) fn check_timed(
        &self,
        limits: sat::Limits,
        timer: &mut sat::profile::SweepTimer,
    ) -> Result<Check<'a>, BitError> {
        let miter = self.miter()?;
        timer.mark("miter");
        self.check_miter(&miter, limits, timer)
    }

    // The reduced query must belong to this boundary. Retain the original
    // replay path even if a mismatch survives all simplifications.
    pub(crate) fn check_reduced(
        &self,
        limits: sat::Limits,
    ) -> Result<(Check<'a>, crate::ProofStats), BitError> {
        let (miter, proof) = self.miter()?.reduce(limits)?;
        let check = self.check_miter(&miter, proof.remaining(), &mut Default::default())?;
        Ok((check, proof))
    }

    fn check_miter(
        &self,
        miter: &super::Miter,
        limits: sat::Limits,
        timer: &mut sat::profile::SweepTimer,
    ) -> Result<Check<'a>, BitError> {
        let query = miter.disagreement_cnf()?;
        timer.mark("cnf");
        let cnf = query.cnf();
        let extra = self
            .simulation_probes
            .then(|| miter.simulation_probes(&query))
            .into_iter()
            .flatten();
        timer.mark("probe_setup");
        let result = if let Some(index) = self.split_source {
            solve_both(miter, &query, index, self.match_complements, limits)?
        } else {
            sat::solve_with_probes(
                cnf,
                limits,
                miter.probes(&query, self.match_complements).chain(extra),
            )?
        };
        timer.restart();
        let verdict = match result.outcome {
            sat::Outcome::Unsat => Verdict::Equivalent,
            sat::Outcome::Sat(model) => {
                let assignment = query.source_assignment(&model)?;
                if !miter.evaluate(&assignment)? {
                    return Err(error("SAT witness failed miter replay"));
                }
                let verdict = self.replay(assignment)?;
                timer.mark("bit_replay");
                verdict
            }
        };
        Ok(Check {
            verdict,
            variables: cnf.variable_count(),
            clauses: cnf.clauses().len(),
            stats: result.stats,
            limits,
        })
    }

    fn replay(&self, assignment: Vec<bool>) -> Result<Verdict<'a>, BitError> {
        match self.evaluate(&assignment)? {
            Sample::Agree => Err(error("SAT witness failed replay on original designs")),
            Sample::Different(differences) => Ok(Verdict::Different {
                assignment,
                differences,
            }),
        }
    }
}

// Fix one source in the complete disagreement formula. Both cofactors
// must be UNSAT. A witness from either branch goes through ordinary replay.
// Charge both searches to one budget, including learned literals.
fn solve_both(
    miter: &super::Miter,
    query: &super::Encoding,
    index: usize,
    complements: bool,
    limits: sat::Limits,
) -> Result<sat::Report, BitError> {
    let selector = query.sources()[index].positive();
    let solve = |value, budget| {
        let mut cnf = query.cnf().clone();
        cnf.push([if value { selector } else { !selector }]);
        let plans = miter
            .probes(query, complements)
            .chain(miter.simulation_under(query, Some((index, value))));
        sat::solve_with_probes(&cnf, budget, plans)
    };
    let first = solve(false, limits)?;
    if matches!(first.outcome, sat::Outcome::Sat(_)) {
        return Ok(first);
    }
    let a = first.stats;
    let mut second = solve(
        true,
        sat::Limits {
            max_decisions: limits.max_decisions - a.decisions,
            max_conflicts: limits.max_conflicts - a.conflicts,
            max_learned_literals: limits.max_learned_literals - a.learned_literals,
        },
    )?;
    second.limits = limits;
    second.stats.accumulate(a);
    Ok(second)
}

impl sat::Stats {
    pub(crate) fn accumulate(&mut self, a: Self) {
        let b = self;
        b.decisions += a.decisions;
        b.implications += a.implications;
        b.watch_visits += a.watch_visits;
        b.watch_moves += a.watch_moves;
        b.conflicts += a.conflicts;
        b.learned_clauses += a.learned_clauses;
        b.learned_literals += a.learned_literals;
        b.nonchronological_jumps += a.nonchronological_jumps;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use ir::BitBuilder;

    #[test]
    fn source_split_replays_either_witness_and_shares_the_limit() {
        use ir::{BitCellKind::*, Direction::*};
        let make = |constant| {
            let mut b = BitBuilder::new("split");
            let a = b.add_bit("a", None).unwrap();
            let y = b.add_bit("y", None).unwrap();
            b.add_port("a", Input, vec![a]);
            b.add_port("y", Output, vec![y]);
            b.add_cell(
                match constant {
                    Some(false) => Const0 { y },
                    Some(true) => Const1 { y },
                    None => Buf { a, y },
                },
                None,
            )
            .unwrap();
            b.finish().unwrap()
        };
        let reference = make(None);
        for value in [false, true] {
            let faulty = make(Some(value));
            let mut boundary = Boundary::new(&reference, &faulty).unwrap();
            boundary.split_source = Some(0);
            let Verdict::Different { assignment, .. } =
                boundary.check(Default::default()).unwrap().verdict
            else {
                panic!()
            };
            assert_eq!(assignment, [!value]);
        }
        let mut pair = Boundary::new(&reference, &reference).unwrap();
        pair.split_source = Some(0);
        let check = pair.check(Default::default()).unwrap();
        assert_eq!(check.verdict, Verdict::Equivalent);
        assert_eq!(check.stats.conflicts, 2);
        assert_eq!(
            pair.check(sat::Limits {
                max_conflicts: 1,
                ..Default::default()
            })
            .unwrap_err()
            .code,
            "E_LIMIT"
        );
    }

    #[test]
    fn failed_replay_cannot_report_a_difference() {
        let net = BitBuilder::new("empty").finish().unwrap();
        let pair = Boundary::new(&net, &net).unwrap();
        assert_eq!(pair.replay(vec![]).unwrap_err().code, "E_EQUIV");
    }
}
