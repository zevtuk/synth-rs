use super::{branching::Policy, *};
use crate::equiv::sat::study::Engine;

fn compare(w: usize, policy: Policy) {
    let word = fixture(w);
    let (bits, wires) = BitLowerPass::default().candidate_for_test(&word);
    let (reference, values) = evaluate(&word, &word.validate().unwrap()).unwrap();
    let pair = match_signals(&word, &reference, values, &bits, &wires).unwrap();
    let miter = pair.miter().unwrap();
    let query = miter.disagreement_cnf().unwrap();
    let mut baseline = None;
    for engine in [Engine::Uncached, Engine::Cached, Engine::Minimized] {
        let r = policy.run(&miter, &query, engine);
        let s = r.stats;
        println!(
            "M11_LEARN {w},{policy:?},{engine:?},{},{},{},{},{},{},{},{},{},{},{},{}",
            r.outcome,
            s.decisions,
            s.conflicts,
            s.learned_clauses,
            s.learned_literals,
            r.widest,
            s.watch_visits,
            s.watch_moves,
            r.long_visits,
            r.satisfied_long,
            r.spare,
            r.elapsed.as_micros()
        );
        let counters = (r.outcome, s, r.widths, r.long_visits, r.satisfied_long);
        match engine {
            Engine::Uncached => baseline = Some(counters),
            Engine::Cached => assert_eq!(baseline, Some(counters)),
            Engine::Minimized => (),
        }
        let expected = match (w, policy, engine) {
            (16, Policy::Structural, _) => "max_conflicts",
            (64, Policy::Structural, Engine::Minimized) => "max_decisions",
            (64, Policy::Structural, _) => "max_learned_literals",
            _ => "UNSAT",
        };
        assert_eq!(r.outcome, expected);
    }
}

#[test]
fn controls() {
    for w in [4, 8, 16, 64] {
        if w <= 8 {
            compare(w, Policy::Structural);
        }
        compare(w, Policy::Full);
        compare(w, Policy::OneSplit);
    }
}

#[test]
#[ignore = "default-budget structural searches, run in release mode"]
fn wide() {
    for w in [16, 64] {
        compare(w, Policy::Structural);
    }
}
