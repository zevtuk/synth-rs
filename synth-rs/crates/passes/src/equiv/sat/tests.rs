use super::*;

fn lit(i: usize) -> Lit {
    Var(i).positive()
}

#[test]
fn root_units_and_empty_clauses() {
    let mut cnf = Cnf::new(0);
    assert_eq!(Solver::new(&cnf).state(), State::Complete);
    cnf.push([]);
    assert_eq!(Solver::new(&cnf).state(), State::Conflict(0));
    let a = lit(0);
    let mut cnf = Cnf::new(1);
    cnf.push([a]);
    cnf.push([a]);
    cnf.push([!a]);
    let mut s = Solver::new(&cnf);
    assert_eq!(s.trail(), [a]);
    assert_eq!(s.stats().implications, 1);
    s.backtrack(0).unwrap();
    assert_eq!(s.state(), State::Conflict(2));
    assert_eq!(s.stats().conflicts, 1);
}

#[test]
fn long_reverse_chain_propagates_once_per_binary_clause() {
    let n = 20_000;
    let mut cnf = Cnf::new(n);
    for i in (1..n).rev() {
        cnf.push([!lit(i - 1), lit(i)]);
    }
    cnf.push([lit(0)]);
    let s = Solver::new(&cnf);
    assert_eq!(s.state(), State::Complete);
    assert_eq!(s.level(), 0);
    assert_eq!(s.trail().len(), n);
    assert_eq!(s.stats().watch_visits, n - 1);
    assert_eq!(s.stats().implications, n);
    assert_eq!(
        s.assignment(Var(n - 1)),
        Some(Assignment {
            value: true,
            level: 0,
            reason: Some(0)
        })
    );
}

#[test]
fn levels_reasons_and_invalid_calls() {
    let [a, b, c, d, e] = [0, 1, 2, 3, 4].map(lit);
    let mut cnf = Cnf::new(5);
    cnf.push([!b]);
    cnf.push([!a, b, c]);
    cnf.push([!d, !e]);
    let mut s = Solver::new(&cnf);
    assert_eq!(s.state(), State::Branch(!a));
    s.decide(a).unwrap();
    assert_eq!(s.trail(), [!b, a, c]);
    assert_eq!(
        s.assignment(c.var),
        Some(Assignment {
            value: true,
            level: 1,
            reason: Some(1)
        })
    );
    assert_eq!(s.state(), State::Branch(!d));
    s.decide(d).unwrap();
    assert_eq!(
        s.assignment(e.var),
        Some(Assignment {
            value: false,
            level: 2,
            reason: Some(2)
        })
    );
    let stats = s.stats();
    for invalid in [!a, b, c, lit(5)] {
        assert!(s.decide(invalid).is_err());
    }
    assert!(s.backtrack(3).is_err());
    assert_eq!(s.stats(), stats);
    assert_eq!(s.trail(), [!b, a, c, d, !e]);
    s.backtrack(0).unwrap();
    assert_eq!(s.trail(), [!b]);
    assert_eq!(s.state(), State::Branch(!a));
    s.decide(!a).unwrap();
    assert_eq!(s.state(), State::Branch(!c));
    assert_eq!(s.assignment(c.var), None);
}

#[test]
fn conflict_in_watch_list_preserves_unvisited_clauses() {
    let [a, b, c, d] = [0, 1, 2, 3].map(lit);
    let mut f = Cnf::new(4);
    f.push([a, b, c]);
    f.push([a, b, !c]);
    f.push([a, d]);
    let mut s = Solver::new(&f);
    // Move both b watches onto c. With b false, !a now forces c and !c.
    s.decide(!b).unwrap();
    assert_eq!(s.stats().watch_moves, 2);
    s.decide(!a).unwrap();
    assert_eq!(s.state(), State::Conflict(1));
    assert_eq!(s.assignment(d.var), None);
    assert!(s.decide(d).is_err());
    s.backtrack(2).unwrap();
    assert_eq!(s.state(), State::Conflict(1));
    s.backtrack(0).unwrap();
    s.decide(b).unwrap();
    s.decide(!a).unwrap();
    assert_eq!(s.assignment(d.var).unwrap().reason, Some(2));
    assert_eq!(s.state(), State::Branch(!c));
}

// Deliberately slow independent oracle. Start over from the decisions and
// rescan every clause until no unit remains. None means a false clause.
fn scan(f: &Cnf, learned: &[Box<[Lit]>], decisions: &[Lit]) -> Option<Vec<Option<bool>>> {
    let mut values = vec![None; f.variable_count()];
    for &l in decisions {
        values[l.var.index()] = Some(!l.negated);
    }
    loop {
        let mut changed = false;
        'clauses: for clause in f
            .clauses()
            .iter()
            .map(Vec::as_slice)
            .chain(learned.iter().map(AsRef::as_ref))
        {
            let mut unit = None;
            for &l in clause {
                match values[l.var.index()] {
                    Some(v) if v != l.negated => continue 'clauses,
                    Some(_) => {}
                    None if unit.is_some() => continue 'clauses,
                    None => unit = Some(l),
                }
            }
            let l = unit?;
            values[l.var.index()] = Some(!l.negated);
            changed = true;
        }
        if !changed {
            return Some(values);
        }
    }
}

fn compare_prefixes(s: &mut Solver<'_>, decisions: &mut Vec<Lit>) -> usize {
    let f = s.cnf;
    assert_eq!(s.level(), decisions.len());
    // Replay the trail in order. Each reason must already have been unit
    // when it fired. Later assignments cannot justify an earlier implication.
    let mut values = vec![None; f.variable_count()];
    let mut level = 0;
    for &l in s.trail() {
        let assignment = s.assignment(l.var).unwrap();
        assert_eq!(assignment.value, !l.negated);
        if let Some(id) = assignment.reason {
            let clause = &f.clauses()[id];
            assert!(clause.contains(&l));
            assert!(clause
                .iter()
                .all(|&p| p == l || values[p.var.index()] == Some(p.negated)));
        } else {
            assert_eq!(decisions[level], l);
            level += 1;
        }
        assert_eq!(assignment.level, level);
        assert_eq!(values[l.var.index()].replace(!l.negated), None);
    }
    assert_eq!(level, decisions.len());
    let oracle = scan(f, &[], decisions);
    if let State::Conflict(id) = s.state() {
        assert!(f.clauses()[id]
            .iter()
            .all(|p| values[p.var.index()] == Some(p.negated)));
        assert!(oracle.is_none());
        return 1;
    }
    assert_eq!(oracle.as_ref(), Some(&values));
    let Some(next) = values.iter().position(Option::is_none) else {
        assert_eq!(s.state(), State::Complete);
        return 1;
    };
    assert_eq!(s.state(), State::Branch(!lit(next)));
    let prefix = s.trail().to_vec();
    let mut count = 1;
    for decision in [!lit(next), lit(next)] {
        s.decide(decision).unwrap();
        decisions.push(decision);
        count += compare_prefixes(s, decisions);
        decisions.pop();
        s.backtrack(level).unwrap();
        assert_eq!(s.trail(), prefix);
        assert_eq!(s.state(), State::Branch(!lit(next)));
    }
    count
}

#[test]
fn all_binary_formulas_on_three_variables() {
    let mut prefixes = 0;
    // Three unordered variable pairs times four polarity choices.
    for mask in 0..4096 {
        let mut f = Cnf::new(3);
        let mut bit = 1;
        for (a, b) in [(0, 1), (0, 2), (1, 2)] {
            for x in [lit(a), !lit(a)] {
                for y in [lit(b), !lit(b)] {
                    if mask & bit != 0 {
                        f.push([x, y]);
                    }
                    bit <<= 1;
                }
            }
        }
        check_search(&f);
        prefixes += compare_prefixes(&mut Solver::new(&f), &mut vec![]);
    }
    println!("{prefixes} binary formula prefixes matched full scans");
}

#[test]
fn seeded_mixed_formulas_match_full_scans() {
    let mut seed = 0x4a65_842du32;
    let mut draw = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let l = lit((seed >> 16) as usize % 6);
        if seed >> 31 == 1 {
            !l
        } else {
            l
        }
    };
    let mut prefixes = 0;
    for _ in 0..1024 {
        let mut f = Cnf::new(6);
        for _ in 0..5 {
            f.push([draw(), draw()]);
            f.push([draw(), draw(), draw()]);
            f.push([draw(), draw(), draw(), draw()]);
        }
        let mut solver = Solver::new(&f);
        check_search(&f);
        prefixes += compare_prefixes(&mut solver, &mut vec![]);
    }
    println!("{prefixes} mixed formula prefixes matched full scans");
}

// Independently enumerate every model of the input and check that every
// learned clause follows from it, including clauses learned from other reasons.
fn check_search(f: &Cnf) {
    check_learning(f, false);
    check_learning(f, true);
}

fn check_learning(f: &Cnf, minimize: bool) {
    let mut s = Solver::new(f);
    s.minimize = minimize;
    let outcome = s.search(Limits::default(), std::iter::empty()).unwrap();
    // Reverse unit propagation checks derivations even when the original
    // formula has no models. Use only earlier clauses to justify each step.
    for (i, clause) in s.learned.iter().enumerate() {
        let negated: Vec<_> = clause.iter().map(|&l| !l).collect();
        assert!(
            scan(f, &s.learned[..i], &negated).is_none(),
            "{f:?} {clause:?}"
        );
    }
    if outcome == Outcome::Unsat {
        assert!(scan(f, &s.learned, &[]).is_none());
    }
    let mut satisfiable = false;
    for bits in 0usize..1 << f.variable_count() {
        let holds = |clause: &[Lit]| {
            clause
                .iter()
                .any(|l| (bits >> l.var.index() & 1 != 0) != l.negated)
        };
        if f.clauses().iter().all(|c| holds(c)) {
            satisfiable = true;
            assert!(
                s.learned.iter().all(|c| holds(c)),
                "{f:?} {bits} {:?}",
                s.learned
            );
        }
    }
    assert_eq!(satisfiable, matches!(outcome, Outcome::Sat(_)), "{f:?}");
    if let Outcome::Sat(model) = &outcome {
        assert!(f.is_satisfied_by(model).unwrap());
    }
    if minimize {
        return;
    }
    let repeated = solve(f, Limits::default()).unwrap();
    assert_eq!(outcome, repeated.outcome);
    assert_eq!(s.stats(), repeated.stats);
}

#[test]
fn first_uip_is_implied_and_skips_an_irrelevant_decision() {
    let [a, b, c, u, v] = [0, 1, 2, 3, 4].map(lit);
    let mut f = Cnf::new(5);
    // c forces u. With a true, u forces both v and !v.
    f.push([!c, u]);
    f.push([!a, !u, v]);
    f.push([!a, !u, !v]);
    let mut s = Solver::new(&f);
    for decision in [a, b, c] {
        s.decide(decision).unwrap();
    }
    let State::Conflict(id) = s.state() else {
        panic!()
    };
    let (clause, jump) = s.analyze(id).unwrap();
    assert_eq!(clause, [!u, !a]);
    assert_eq!(jump, 1);
    s.learn(clause, jump).unwrap();
    assert_eq!(s.level(), 1);
    assert_eq!(s.trail(), [a, !u, !c]);
    assert_eq!(s.stats().nonchronological_jumps, 1);
    assert_eq!(s.assignment(u.var).unwrap().reason, Some(3));
    assert_eq!(s.assignment(c.var).unwrap().reason, Some(0));
    // Revisit the same prefix, now via the watches of the learned clause.
    s.backtrack(0).unwrap();
    s.decide(a).unwrap();
    assert_eq!(s.trail(), [a, !u, !c]);
}

#[test]
fn root_results_learning_and_budgets() {
    let [a, b] = [0, 1].map(lit);
    let mut f = Cnf::new(2);
    f.push([a, b]);
    f.push([a, !b]);
    let mut limits = Limits {
        max_decisions: 2,
        max_conflicts: 1,
        max_learned_literals: 1,
    };
    let result = solve(&f, limits).unwrap();
    assert_eq!(result.outcome, Outcome::Sat(vec![true, false]));
    assert_eq!(result.stats.learned_clauses, 1);
    assert_eq!(result.stats.learned_literals, 1);
    for (budget, name) in [
        (
            Limits {
                max_decisions: 1,
                ..limits
            },
            "max_decisions",
        ),
        (
            Limits {
                max_conflicts: 0,
                ..limits
            },
            "max_conflicts",
        ),
        (
            Limits {
                max_learned_literals: 0,
                ..limits
            },
            "max_learned_literals",
        ),
    ] {
        let e = solve(&f, budget).unwrap_err();
        assert_eq!(e.code, "E_LIMIT");
        assert!(e.message.contains(name));
    }
    f.push([!a, b]);
    f.push([!a, !b]);
    assert_eq!(solve(&f, limits).unwrap_err().code, "E_LIMIT");
    limits.max_conflicts = 2;
    assert_eq!(solve(&f, limits).unwrap().outcome, Outcome::Unsat);
    let mut empty = Cnf::new(0);
    assert_eq!(solve(&empty, limits).unwrap().outcome, Outcome::Sat(vec![]));
    empty.push([]);
    assert_eq!(solve(&empty, limits).unwrap().outcome, Outcome::Unsat);
}

#[test]
fn pigeonhole_requires_multiple_learned_clauses() {
    let mut f = Cnf::new(12);
    for i in 0..4 {
        f.push([lit(i * 3), lit(i * 3 + 1), lit(i * 3 + 2)]);
        for j in 0..i {
            for h in 0..3 {
                f.push([!lit(i * 3 + h), !lit(j * 3 + h)]);
            }
        }
    }
    let report = solve(&f, Limits::default()).unwrap();
    assert_eq!(report.outcome, Outcome::Unsat);
    assert!(report.stats.learned_clauses > 1);
    check_search(&f);
}

#[test]
fn misleading_probes_never_become_assumptions() {
    let [a, b, c] = [0, 1, 2].map(lit);
    let mut f = Cnf::new(3);
    f.push([a, b]);
    f.push([a, !b]);
    let plans = vec![vec![!a, c], vec![b, !b], vec![!a]];
    let report =
        solve_with_probes(&f, Limits::default(), plans.into_iter().map(Probe::all)).unwrap();
    let Outcome::Sat(model) = report.outcome else {
        panic!("false UNSAT")
    };
    assert!(model[0]);
    assert!(f.is_satisfied_by(&model).unwrap());
    assert!(report.stats.conflicts > 0);
}

#[test]
fn optional_split_can_be_forced_against_the_probe() {
    let [a, b, c] = [0, 1, 2].map(lit);
    let mut f = Cnf::new(3);
    f.push([!b]);
    let mut solver = Solver::new(&f);
    assert!(matches!(solver.state(), State::Branch(_)));
    solver.decide(a).unwrap();
    let mut plan = Probe {
        required: 1,
        cache_prefix: false,
        choices: vec![a, b, c],
    };
    assert_eq!(solver.probe_choice(&plan), Some(c));
    plan.required = 2;
    assert_eq!(solver.probe_choice(&plan), None);
}

#[test]
fn ternary_watches_can_rotate_through_all_positions_across_undo() {
    let [a, b, c] = [0, 1, 2].map(lit);
    let mut f = Cnf::new(3);
    f.push([a, !b, c]);
    let mut s = Solver::initialize_solver(&f, true);
    // Each first decision moves a watch onto the one unwatched literal.
    // Undo restores assignments but keeps those new watch positions.
    for (first, second, forced) in [(!a, b, c), (b, !c, a), (!c, !a, !b)] {
        s.decide(first).unwrap();
        s.decide(second).unwrap();
        assert_eq!(s.trail(), [first, second, forced]);
        assert_eq!(s.assignment(forced.var).unwrap().reason, Some(0));
        s.backtrack(0).unwrap();
    }
    let visits = s.propagation.unwrap().widths[1];
    assert_eq!((visits.moved, visits.implied), (3, 3));
    assert_eq!(s.stats().watch_visits, 6);
}

#[test]
fn propagation_profile_counts_root_work_and_interrupted_scans() {
    let [a, b, c, d] = [0, 1, 2, 3].map(lit);
    let mut f = Cnf::new(4);
    f.push([a]);
    f.push([!a, b, c, d]);
    f.push([!a, b]);
    f.push([!a, !b]);
    let plain = solve(&f, Limits::default()).unwrap();
    let (observed, trace) = profile::collect(|| solve(&f, Limits::default()).unwrap());
    assert_eq!(plain, observed);
    assert_eq!(observed.outcome, Outcome::Unsat);
    let p = trace.queries[0].propagation;
    assert_eq!(p.calls, 1);
    assert_eq!(p.widths[2].moved, 1);
    assert_eq!(p.widths[0].implied, 1);
    assert_eq!(p.widths[0].conflict, 1);
    assert_eq!(observed.stats.watch_visits, 3);
    assert_eq!(observed.stats.implications, 2);
}

#[test]
fn minimization_resolves_chains_but_keeps_missing_antecedents() {
    let [a, b, c, d, e, t] = [0, 1, 2, 3, 4, 5].map(lit);
    for include_a in [true, false] {
        let mut f = Cnf::new(6);
        f.push([!a, b]);
        f.push([!b, c]);
        for sign in [t, !t] {
            if include_a {
                f.push([!a, !b, !c, !d, !e, sign]);
            } else {
                f.push([!b, !c, !d, !e, sign]);
            }
        }
        let mut s = Solver::new(&f);
        s.minimize = true;
        for decision in [a, d, e] {
            s.decide(decision).unwrap();
        }
        let State::Conflict(id) = s.state() else {
            panic!()
        };
        let (clause, jump) = s.analyze(id).unwrap();
        assert_eq!(jump, 2);
        assert_eq!(clause, [!e, !d, if include_a { !a } else { !b }]);
        assert!(scan(&f, &[], &clause.iter().map(|&p| !p).collect::<Vec<_>>()).is_none());
        s.learn(clause, jump).unwrap();
        assert_eq!(s.assignment(e.var).unwrap().reason, Some(4));
    }
}

#[test]
fn learned_pair_follows_both_watches_across_undo() {
    let [a, b, c, d, t] = [0, 1, 2, 3, 4].map(lit);
    let mut f = Cnf::new(5);
    for sign in [t, !t] {
        f.push([!a, b, !c, d, sign]);
    }
    let mut s = Solver::new(&f);
    for decision in [a, !b, c, !d] {
        s.decide(decision).unwrap();
    }
    let State::Conflict(id) = s.state() else {
        panic!()
    };
    let (clause, jump) = s.analyze(id).unwrap();
    s.learn(clause, jump).unwrap();
    s.backtrack(0).unwrap();
    let check = |s: &Solver<'_>| {
        let [x, y] = s.watched[2].map(|i| s.clause(2)[i]);
        assert_eq!(s.partners[0].other(x), y);
        assert_eq!(s.partners[0].other(y), x);
    };
    check(&s);
    let initial = s.watched[2];
    for decision in [!d, c] {
        s.decide(decision).unwrap();
        check(&s);
    }
    assert!(s.watched[2].iter().all(|p| !initial.contains(p)));
    s.backtrack(0).unwrap();
    s.decide(!a).unwrap();
    s.decide(!b).unwrap();
    check(&s);
    s.backtrack(0).unwrap();
    for decision in [a, !b, c] {
        s.decide(decision).unwrap();
        check(&s);
    }
    assert_eq!(s.assignment(d.var).unwrap().reason, Some(2));
}

#[test]
fn probe_caches_only_propagated_implications_within_budget() {
    let [a, b, c] = [0, 1, 2].map(lit);
    // The fourth variable keeps the search open after a implies b then c.
    let mut f = Cnf::new(4);
    f.push([!a, b]);
    f.push([!b, c]);
    for (budget, second, split, cache_prefix, expected) in [
        (2, !c, false, false, 1),
        (1, !c, false, false, 0),
        (2, c, false, false, 0),
        (2, !c, true, false, 0),
        (2, !c, true, true, 1),
        (1, !c, true, true, 0),
        (2, c, true, true, 0),
    ] {
        let mut solver = Solver::new(&f);
        let limits = Limits {
            max_learned_literals: budget,
            ..Limits::default()
        };
        let mut probe = Probe::all(if split {
            vec![a, second, b]
        } else {
            vec![a, second]
        });
        probe.cache_prefix = cache_prefix;
        let Outcome::Sat(model) = solver.search(limits, std::iter::once(probe)).unwrap() else {
            panic!("unexpected UNSAT");
        };
        assert!(f.is_satisfied_by(&model).unwrap());
        assert_eq!(solver.stats().learned_clauses, expected);
        assert_eq!(solver.stats().learned_literals, 2 * expected);
        if expected == 1 {
            assert_eq!(&*solver.learned[0], &[!a, c]);
        }
    }
}

#[test]
fn learned_binary_watch_keeps_both_reasons_across_undo() {
    let [a, b, t] = [0, 1, 2].map(lit);
    let mut f = Cnf::new(3);
    for sign in [t, !t] {
        f.push([!a, b, sign]);
    }
    let mut s = Solver::new(&f);
    s.decide(a).unwrap();
    s.decide(!b).unwrap();
    let State::Conflict(id) = s.state() else {
        panic!()
    };
    let (clause, jump) = s.analyze(id).unwrap();
    assert_eq!(clause.len(), 2);
    s.learn(clause, jump).unwrap();
    for (decision, implied) in [(a, b), (!b, !a)] {
        s.backtrack(0).unwrap();
        s.decide(decision).unwrap();
        assert_eq!(s.trail(), [decision, implied]);
        assert_eq!(s.assignment(implied.var).unwrap().reason, Some(2));
    }
}
