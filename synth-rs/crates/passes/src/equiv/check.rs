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
        let query = miter.disagreement_cnf()?;
        timer.mark("cnf");
        let cnf = query.cnf();
        let extra = self
            .simulation_probes
            .then(|| miter.simulation_probes(&query))
            .into_iter()
            .flatten();
        timer.mark("probe_setup");
        let result = sat::solve_with_probes(
            cnf,
            limits,
            miter
                .probes(&query, self.match_complements)
                .map(sat::Probe::all)
                .chain(extra),
        )?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use ir::BitBuilder;

    #[test]
    fn failed_replay_cannot_report_a_difference() {
        let net = BitBuilder::new("empty").finish().unwrap();
        let pair = Boundary::new(&net, &net).unwrap();
        assert_eq!(pair.replay(vec![]).unwrap_err().code, "E_EQUIV");
    }
}
