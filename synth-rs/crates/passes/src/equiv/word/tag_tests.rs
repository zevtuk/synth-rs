//! Inspect the real tag comparison before search, including widths whose proof
//! exceeds the default limits. Nothing from this module is published as verified.
use super::*;
use crate::{
    equiv::{Sample, Verdict},
    BitLowerPass,
};

fn fixture(width: usize) -> WordNetlist {
    let rtl = include_str!("../../../../../benchmarks/tag_match.sv")
        .replace("parameter W = 8", &format!("parameter W = {width}"));
    let ast = sv_frontend::parse_file("input.sv", &rtl).unwrap();
    elaborate::elaborate(&ast).unwrap()
}

#[test]
fn tag_encoding_inventory() {
    for w in [4, 8, 16, 64] {
        let word = fixture(w);
        let (bits, wires) = BitLowerPass::default().candidate_for_test(&word);
        let (reference, values) = evaluate(&word, &word.validate().unwrap()).unwrap();
        let pair = match_signals(&word, &reference, values, &bits, &wires).unwrap();
        let miter = pair.miter().unwrap();
        let query = miter.disagreement_cnf().unwrap();
        let cnf = query.cnf();
        let mut widths = [0; 4];
        for c in cnf.clauses() {
            widths[c.len()] += 1;
        }
        let probes = miter.probes(&query, false).count();
        println!(
            "M11_ENCODING {w} {} {} {} {} {} {} {widths:?} {probes}",
            pair.sources().len(),
            pair.observables().len(),
            reference.module.cells.len(),
            bits.module.cells.len(),
            cnf.variable_count(),
            cnf.clauses().len()
        );
        assert_eq!(pair.sources().len(), 3 * w);
        assert_eq!(pair.observables().len(), 3 * w + 9);
        assert_eq!(cnf.variable_count(), 17 * w + 22);
        assert_eq!(cnf.clauses().len(), 43 * w + 67);
        assert_eq!(widths, [0, 3, 20 * w + 22, 23 * w + 42]);
        assert!(!pair.simulation_probes);
    }
}

// Test-only control for this fixture. Both XOR trees feed ORs and a final
// inversion. Applying De Morgan throughout keeps the signal map, number of
// cells, and clause widths unchanged. The separate multiple-hit AND stays put.
fn aligned(mut bits: BitNetlist, w: usize) -> BitNetlist {
    let mut counts = [0; 3];
    for c in &mut bits.module.cells {
        c.kind = match c.kind {
            Xor2 { a, b, y } => {
                counts[0] += 1;
                Xnor2 { a, b, y }
            }
            Or2 { a, b, y } => {
                counts[1] += 1;
                And2 { a, b, y }
            }
            Not { a, y } => {
                counts[2] += 1;
                Buf { a, y }
            }
            gate @ (And2 { .. } | Buf { .. }) => gate,
            other => panic!("unexpected tag logic {other:?}"),
        };
    }
    assert_eq!(counts, [2 * w, 2 * w - 2, 2]);
    bits
}

fn measure(w: usize, name: &str, pair: &Boundary<'_>) {
    let miter = pair.miter().unwrap();
    let query = miter.disagreement_cnf().unwrap();
    let plans = miter.probes(&query, false).count();
    let extra = if pair.simulation_probes {
        miter.simulation_probes(&query).count()
    } else {
        0
    };
    let check = pair.check(Limits::default()).unwrap();
    assert_eq!(check.verdict, Verdict::Equivalent);
    println!(
        "M11_CONTROL {w} {name} {} {} {plans} {extra} {} {}",
        check.variables, check.clauses, check.stats.decisions, check.stats.conflicts
    );
}

#[test]
fn tag_encoding_controls() {
    for w in [4, 8, 16, 64] {
        let word = fixture(w);
        let (bits, wires) = BitLowerPass::default().candidate_for_test(&word);
        let (reference, values) = evaluate(&word, &word.validate().unwrap()).unwrap();
        let mut full = match_signals(&word, &reference, values.clone(), &bits, &wires).unwrap();
        if w <= 8 {
            measure(w, "full", &full);
            // Diagnostic only. Excluding hidden signals cannot discharge §8.1.
            measure(w, "ports", &Boundary::new(&reference, &bits).unwrap());
        }
        let alternate = aligned(bits.clone(), w);
        let control = match_signals(&word, &reference, values, &alternate, &wires).unwrap();
        assert_eq!(full.observables(), control.observables());
        assert_eq!(full.sources(), control.sources());
        measure(w, "aligned", &control);
        // Existing optional AIG/mapping probe generator on the unchanged
        // word miter. This affects only decision hints in this test.
        let original = full.miter().unwrap().disagreement_cnf().unwrap();
        full.simulation_probes = true;
        assert_eq!(original, full.miter().unwrap().disagreement_cnf().unwrap());
        measure(w, "simulation", &full);
        if w == 4 {
            for vector in 0..4096 {
                let inputs: Vec<_> = (0..12).map(|i| vector & (1 << i) != 0).collect();
                assert_eq!(full.evaluate(&inputs).unwrap(), Sample::Agree);
                assert_eq!(control.evaluate(&inputs).unwrap(), Sample::Agree);
            }
        }
    }
}

#[test]
fn tag_polarity_fault_replays_on_both_encodings() {
    let word = fixture(8);
    let (bits, wires) = BitLowerPass::default().candidate_for_test(&word);
    let (reference, values) = evaluate(&word, &word.validate().unwrap()).unwrap();
    for mut net in [bits.clone(), aligned(bits, 8)] {
        let gate = net
            .module
            .cells
            .iter_mut()
            .find(|c| matches!(c.kind, Xor2 { .. } | Xnor2 { .. }))
            .unwrap();
        gate.kind = match gate.kind {
            Xor2 { a, b, y } => Xnor2 { a, b, y },
            Xnor2 { a, b, y } => Xor2 { a, b, y },
            _ => unreachable!(),
        };
        let mut pair = match_signals(&word, &reference, values.clone(), &net, &wires).unwrap();
        for (simulation, phase) in [(false, false), (true, false), (false, true)] {
            pair.match_complements = phase;
            pair.simulation_probes = simulation;
            let Verdict::Different {
                assignment,
                differences,
            } = pair.check(Limits::default()).unwrap().verdict
            else {
                panic!("tag fault passed")
            };
            assert!(differences
                .iter()
                .any(|d| matches!(d.at, Observable::Output("hit_a", 0))));
            assert_eq!(
                pair.evaluate(&assignment).unwrap(),
                Sample::Different(differences)
            );
        }
    }
}

mod branching;
mod learning;

#[test]
fn phase_and_decomposition() {
    for w in [4, 8, 16, 64] {
        let word = fixture(w);
        let (bits, wires) = BitLowerPass::default().candidate_for_test(&word);
        let (reference, values) = evaluate(&word, &word.validate().unwrap()).unwrap();
        let mut pair = match_signals(&word, &reference, values, &bits, &wires).unwrap();
        pair.match_complements = true;
        let all = pair.observables.clone();
        for split in [false, true] {
            let mut decisions = 0;
            let mut conflicts = 0;
            let mut clauses = 0;
            let mut queries = 0;
            for chunk in all.chunks(if split { 1 } else { all.len() }) {
                pair.observables = chunk.to_vec();
                let r = pair.check(Limits::default()).unwrap();
                assert_eq!(r.verdict, Verdict::Equivalent);
                decisions += r.stats.decisions;
                conflicts += r.stats.conflicts;
                clauses += r.clauses;
                queries += 1;
            }
            assert_eq!(queries, if split { 3 * w + 9 } else { 1 });
            println!("M11_PHASE {w} {split} {queries} {clauses} {decisions} {conflicts}");
        }
    }
}

#[test]
fn production_tag_proofs_and_limit() {
    let pass = BitLowerPass::default();
    for w in [4, 8, 16, 64] {
        let word = fixture(w);
        let (_, stats) = pass.run(&word).unwrap();
        let p = stats.proof_stats;
        assert_eq!((p.sources, p.observables), (3 * w, 3 * w + 9));
        assert_eq!((p.variables, p.clauses), (17 * w + 22, 43 * w + 67));
        assert_eq!(p.limits, Limits::default());
        assert_eq!(
            (p.search.decisions, p.search.conflicts),
            (21 * w + 24, 13 * w + 17)
        );
    }
    let err = pass
        .run_with_limits(
            &fixture(16),
            Limits {
                max_decisions: 1,
                ..Limits::default()
            },
        )
        .unwrap_err();
    assert_eq!(err.code, "E_LIMIT");
    assert!(err.message.contains("max_decisions exhausted"));
}

#[test]
fn inequality_and_internal_correspondence_fault() {
    let mut word = fixture(17);
    let mut comparisons = Vec::new();
    for cell in &mut word.module.cells {
        if let C::Compare { op, y, .. } = &mut cell.kind {
            *op = P::Ne;
            comparisons.push(*y);
        }
    }
    let pass = BitLowerPass::default();
    let (bits, _) = pass.run(&word).unwrap();
    let (_, mut wires) = pass.candidate_for_test(&word);
    // Swap only the correspondence of the two comparison results.
    // Neither the candidate circuit nor its public outputs change.
    let [a, b] = comparisons[..] else { panic!() };
    let old_a = wires[&a].clone();
    wires.insert(a, wires[&b].clone());
    wires.insert(b, old_a);
    let err = verify(
        &word,
        &word.validate().unwrap(),
        &bits,
        &wires,
        Limits::default(),
    )
    .unwrap_err();
    assert_eq!(err.code, "E_EQUIV");
    assert!(err.message.contains("SAT counterexample"));
    assert!(err.message.contains("Signal("));
    assert!(!err.message.contains("Output("));
}
