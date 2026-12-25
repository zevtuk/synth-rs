use ir::{BitCellKind::*, Direction::*, *};
use passes::equiv::{
    sat::{Solver, State},
    Boundary, Encoding, Sample, Verdict,
};

fn bits(word: usize, width: usize) -> Vec<bool> {
    (0..width).map(|i| word & (1 << i) != 0).collect()
}

#[test]
fn primitive_clauses_allow_exactly_the_truth_table() {
    // Truth table bit i gives the required output for input word i.
    // a is the low bit, b the next, and s the high bit of a mux input.
    let [y, a, b, s] = [0, 1, 2, 3].map(BitId);
    let mut checked = 0;
    for (gate, width, truth, clauses) in [
        (Const0 { y }, 0, 0b0, 1),
        (Const1 { y }, 0, 0b1, 1),
        (Buf { a, y }, 1, 0b10, 2),
        (Not { a, y }, 1, 0b01, 2),
        (And2 { a, b, y }, 2, 0b1000, 3),
        (Nand2 { a, b, y }, 2, 0b0111, 3),
        (Or2 { a, b, y }, 2, 0b1110, 3),
        (Nor2 { a, b, y }, 2, 0b0001, 3),
        (Xor2 { a, b, y }, 2, 0b0110, 4),
        (Xnor2 { a, b, y }, 2, 0b1001, 4),
        (
            Mux2 {
                sel: s,
                t: a,
                f: b,
                y,
            },
            3,
            0b1010_1100,
            4,
        ),
        (Xor2 { a, b: a, y }, 1, 0, 2),
        (
            Mux2 {
                sel: a,
                t: a,
                f: b,
                y,
            },
            2,
            0b1110,
            3,
        ),
    ] {
        let mut builder = BitBuilder::new("truth");
        assert_eq!(builder.add_bit("y", None).unwrap(), y);
        let mut inputs = Vec::new();
        for i in 0..width {
            inputs.push(builder.add_bit(format!("i{i}"), None).unwrap());
        }
        if width > 0 {
            builder.add_port("i", Input, inputs);
        }
        builder.add_port("y", Output, vec![y]);
        builder.add_cell(gate, None).unwrap();
        let net = builder.finish().unwrap();
        let encoded = Encoding::new(&net).unwrap();
        assert_eq!(encoded.cnf().variable_count(), width + 1);
        assert_eq!(encoded.cnf().clauses().len(), clauses, "{gate:?}");
        for i in 0..1 << width {
            for output in [false, true] {
                let mut model = vec![output];
                model.extend(bits(i, width));
                let expected = truth & (1 << i) != 0;
                assert_eq!(
                    encoded.cnf().is_satisfied_by(&model).unwrap(),
                    output == expected,
                    "{gate:?} input {i} output {output}"
                );
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 88);
}

#[test]
fn sparse_ids_preserve_source_order_and_reject_invalid_models() {
    let mut b = BitBuilder::new("sparse");
    let [a, z, y] = ["a", "z", "y"].map(|n| b.add_bit(n, None).unwrap());
    b.add_port("z", Input, vec![z]);
    b.add_port("a", Input, vec![a]);
    b.add_port("out", Output, vec![a, y, y]);
    b.add_cell(And2 { a, b: z, y }, None).unwrap();
    let mut net = b.finish().unwrap();
    let high = BitId(u32::MAX);
    net.module.bits[2].id = high;
    net.module.ports[2].bits = vec![a, high, high];
    net.module.cells[0].kind = And2 { a, b: z, y: high };
    let encoding = Encoding::new(&net).unwrap();
    net.module.bits.reverse();
    assert_eq!(encoding, Encoding::new(&net).unwrap());
    assert_eq!(encoding.variable(y), None);
    assert_eq!(encoding.variable(high).unwrap().index(), 2);
    assert_eq!(
        encoding.sources(),
        [encoding.variable(z).unwrap(), encoding.variable(a).unwrap()]
    );
    assert_eq!(
        encoding.source_assignment(&[true, false, false]).unwrap(),
        [false, true]
    );
    for invalid in [
        &[true, false, true][..],
        &[true, false],
        &[true, false, false, false],
    ] {
        assert_eq!(
            encoding.source_assignment(invalid).unwrap_err().code,
            "E_EQUIV"
        );
    }
    net.module.cells.clear();
    assert_eq!(Encoding::new(&net).unwrap_err().code, "E_UNDRIVEN");
}

// Test-only traversal for tiny disagreement queries. Check the exact model
// set against exhaustive enumeration, including both sides of each branch.
fn visit(s: &mut Solver<'_>, models: &mut Vec<usize>) {
    match s.state() {
        State::Conflict(_) => {}
        State::Complete => {
            let word = s.trail().iter().fold(0, |word, l| {
                word | (usize::from(!l.negated) << l.var.index())
            });
            models.push(word);
        }
        State::Branch(lit) => {
            let level = s.level();
            for choice in [lit, !lit] {
                s.decide(choice).unwrap();
                visit(s, models);
                s.backtrack(level).unwrap();
            }
        }
    }
}

// Enumerate ALL variables, so spurious internal assignments and missing
// constraints are observable even when the projected input set is correct.
fn check_models(pair: &Boundary<'_>) -> usize {
    let m = pair.miter().unwrap();
    let raw = Encoding::new(m.netlist()).unwrap();
    let query = m.disagreement_cnf().unwrap();
    let root = query.variable(m.differ()).unwrap();
    let n = raw.cnf().clauses().len();
    assert_eq!(&query.cnf().clauses()[..n], raw.cnf().clauses());
    assert_eq!(&query.cnf().clauses()[n..], &[vec![root.positive()]]);
    assert_eq!(query.sources().len(), pair.sources().len());
    let mut counts = vec![0; 1 << pair.sources().len()];
    let mut hits = Vec::new();
    let size = query.cnf().variable_count();
    assert!(size <= 16);
    for word in 0..1 << size {
        let model = bits(word, size);
        let valid = raw.cnf().is_satisfied_by(&model).unwrap();
        let hit = query.cnf().is_satisfied_by(&model).unwrap();
        if valid {
            let inputs = raw.source_assignment(&model).unwrap();
            let index = inputs.iter().rev().fold(0, |n, &v| 2 * n + usize::from(v));
            counts[index] += 1;
            let differs = pair.evaluate(&inputs).unwrap() != Sample::Agree;
            assert_eq!(m.evaluate(&inputs).unwrap(), differs);
            assert_eq!(model[root.index()], differs);
            assert_eq!(hit, differs);
            if hit {
                hits.push(word);
                assert_eq!(query.source_assignment(&model).unwrap(), inputs);
            }
        } else {
            assert!(!hit);
        }
    }
    assert!(counts.iter().all(|&n| n == 1), "{counts:?}");
    let mut found = vec![];
    visit(&mut Solver::new(query.cnf()), &mut found);
    found.sort_unstable();
    assert_eq!(found, hits);
    match pair.check(Default::default()).unwrap().verdict {
        Verdict::Equivalent => assert!(hits.is_empty()),
        Verdict::Different {
            assignment,
            differences,
        } => {
            assert!(!hits.is_empty());
            assert_eq!(
                pair.evaluate(&assignment).unwrap(),
                Sample::Different(differences)
            );
        }
    }
    hits.len()
}

#[test]
fn equivalent_faulty_and_constant_queries() {
    let circuit = |kind| {
        let mut b = BitBuilder::new("example");
        let [a, z, y] = ["a", "z", "y"].map(|n| b.add_bit(n, None).unwrap());
        b.add_port("i", Input, vec![a, z]);
        b.add_port("y", Output, vec![y, a]);
        b.add_cell(
            match kind {
                0 => And2 { a, b: z, y },
                1 => And2 { a: z, b: a, y },
                _ => Or2 { a, b: z, y },
            },
            None,
        )
        .unwrap();
        b.finish().unwrap()
    };
    let net = circuit(0);
    assert_eq!(check_models(&Boundary::new(&net, &circuit(1)).unwrap()), 0);
    assert_eq!(check_models(&Boundary::new(&net, &circuit(2)).unwrap()), 2);
    let empty = BitBuilder::new("empty").finish().unwrap();
    assert_eq!(check_models(&Boundary::new(&empty, &empty).unwrap()), 0);
    let constant = |value| {
        let mut b = BitBuilder::new("constant");
        let y = b.add_bit("y", None).unwrap();
        b.add_port("out", Output, vec![y]);
        b.add_cell(if value { Const1 { y } } else { Const0 { y } }, None)
            .unwrap();
        b.finish().unwrap()
    };
    assert_eq!(
        check_models(&Boundary::new(&constant(true), &constant(false)).unwrap()),
        1
    );
}

#[test]
fn register_cut_exposes_feedback_as_a_free_source() {
    let mut b = BitBuilder::new("state");
    let [clk, d, q] = ["clk", "d", "q"].map(|s| b.add_bit(s, None).unwrap());
    b.add_port("in", Input, vec![clk, d]);
    b.add_cell(
        Dff {
            q,
            d,
            clk,
            clk_edge: Edge::Posedge,
            en: Some(d),
            reset: None,
        },
        None,
    )
    .unwrap();
    let net = b.finish().unwrap();
    assert_eq!(Encoding::new(&net).unwrap_err().code, "E_EQUIV");
    assert_eq!(check_models(&Boundary::new(&net, &net).unwrap()), 0);
    let mut faulty = net.clone();
    let Dff { en, .. } = &mut faulty.module.cells[0].kind else {
        unreachable!()
    };
    *en = Some(q);
    // Both clock values and both assignments where d != q.
    assert_eq!(check_models(&Boundary::new(&net, &faulty).unwrap()), 4);
}
