//! All variants share one immutable encoding and the same structural probes.
use super::*;
use crate::equiv::{
    sat::{study, Probe},
    Encoding, Miter,
};

#[derive(Clone, Copy, Debug)]
pub(super) enum Policy {
    Structural,
    Full,
    Prefix,
    Splits,
    Opposite,
    WithoutOpposite,
    OneSplit,
    Positive,
    Pairs,
    Constants,
    OppositeAndConstants,
    PairSplits,
    ConstantSplits,
    Compact,
}

impl Policy {
    fn modify(self, mut p: Probe) -> Option<Probe> {
        // For a complementary signature the generator negates the prior
        // literal. Both disagreement directions then have matching signs.
        let opposite = p.required == 2 && p.choices[0].negated == p.choices[1].negated;
        match self {
            Self::Structural => return None,
            Self::Full => (),
            Self::Prefix => p.choices.truncate(p.required),
            Self::Splits => {
                p.choices.drain(..p.required);
                p.required = 0;
            }
            Self::Opposite if !opposite => return None,
            Self::WithoutOpposite if opposite => return None,
            Self::Pairs if p.required == 1 => return None,
            Self::Constants if p.required == 2 => return None,
            Self::OppositeAndConstants | Self::Compact if p.required == 2 && !opposite => {
                return None
            }
            Self::PairSplits if p.required == 1 => p.choices.truncate(p.required),
            Self::ConstantSplits if p.required == 2 => p.choices.truncate(p.required),
            Self::Opposite
            | Self::WithoutOpposite
            | Self::Pairs
            | Self::Constants
            | Self::PairSplits
            | Self::ConstantSplits
            | Self::OppositeAndConstants => (),
            Self::OneSplit | Self::Compact => p.choices.truncate(p.required + 1),
            Self::Positive => {
                for choice in &mut p.choices[p.required..] {
                    *choice = !*choice;
                }
            }
        }
        Some(p)
    }

    pub(super) fn run(
        self,
        miter: &Miter,
        query: &Encoding,
        engine: study::Engine,
    ) -> study::Measurement {
        let structural = miter.probes(query, false).map(Probe::all);
        if matches!(self, Self::Structural) {
            return study::measure_with(query.cnf(), structural, engine);
        }
        let extra = miter
            .simulation_probes(query)
            .filter_map(|p| self.modify(p));
        study::measure_with(query.cnf(), structural.chain(extra), engine)
    }
}

const POLICIES: [Policy; 14] = [
    Policy::Structural,
    Policy::Full,
    Policy::Prefix,
    Policy::Splits,
    Policy::Opposite,
    Policy::WithoutOpposite,
    Policy::OneSplit,
    Policy::Positive,
    Policy::Pairs,
    Policy::Constants,
    Policy::OppositeAndConstants,
    Policy::PairSplits,
    Policy::ConstantSplits,
    Policy::Compact,
];

fn compare(w: usize, policies: &[Policy]) {
    let word = fixture(w);
    let (bits, wires) = BitLowerPass::default().candidate_for_test(&word);
    let (reference, values) = evaluate(&word, &word.validate().unwrap()).unwrap();
    let pair = match_signals(&word, &reference, values, &bits, &wires).unwrap();
    let miter = pair.miter().unwrap();
    let query = miter.disagreement_cnf().unwrap();
    for &policy in policies {
        let r = policy.run(&miter, &query, study::Engine::Cached);
        let s = r.stats;
        let fallback = s.decisions - r.required - r.optional;
        let bins = r.widths.map(|n| n.to_string()).join(",");
        println!(
            "M11_SEARCH {w},{policy:?},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{bins}",
            r.outcome,
            s.decisions,
            r.required,
            r.optional,
            fallback,
            s.conflicts,
            r.learned_conflicts,
            r.fallback_conflicts,
            r.max_level,
            s.nonchronological_jumps,
            s.learned_clauses,
            s.learned_literals,
            r.widest,
            s.watch_visits,
            r.long_visits
        );
        assert!(r.model.is_none());
        let expected = match (w, policy) {
            (16, Policy::Structural) => "max_conflicts",
            (64, Policy::Structural) => "max_learned_literals",
            _ => "UNSAT",
        };
        assert_eq!(r.outcome, expected);
    }
}

#[test]
fn narrow_tags() {
    for w in [4, 8] {
        compare(w, &POLICIES);
    }
}

#[test]
#[ignore = "full default-budget replay of the M11.1 limit exits, run in release mode"]
fn wide_baselines() {
    for w in [16, 64] {
        compare(w, &[Policy::Structural]);
    }
}

#[test]
fn wide_tags() {
    for w in [16, 64] {
        compare(
            w,
            &[
                Policy::Full,
                Policy::OneSplit,
                Policy::Positive,
                Policy::OppositeAndConstants,
                Policy::Compact,
            ],
        );
    }
}

#[test]
fn every_branch_policy_replays_a_fault() {
    let word = fixture(8);
    let (mut bits, wires) = BitLowerPass::default().candidate_for_test(&word);
    let (reference, values) = evaluate(&word, &word.validate().unwrap()).unwrap();
    // The double-hit output now accepts a hit on either tag.
    let gate = bits
        .module
        .cells
        .iter_mut()
        .find(|c| matches!(c.kind, And2 { .. }))
        .unwrap();
    if let And2 { a, b, y } = gate.kind {
        gate.kind = Or2 { a, b, y };
    }
    let pair = match_signals(&word, &reference, values, &bits, &wires).unwrap();
    let miter = pair.miter().unwrap();
    let query = miter.disagreement_cnf().unwrap();
    for policy in POLICIES {
        for engine in [
            study::Engine::Uncached,
            study::Engine::Cached,
            study::Engine::Minimized,
        ] {
            let r = policy.run(&miter, &query, engine);
            assert_eq!(r.outcome, "SAT");
            let inputs = query.source_assignment(&r.model.unwrap()).unwrap();
            assert!(miter.evaluate(&inputs).unwrap());
            let Sample::Different(differences) = pair.evaluate(&inputs).unwrap() else {
                panic!("{policy:?} failed replay");
            };
            assert!(differences
                .iter()
                .any(|d| matches!(d.at, Observable::Output("multiple", 0))));
        }
    }
}
