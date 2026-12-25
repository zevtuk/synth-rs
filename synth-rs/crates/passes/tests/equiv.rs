mod support;
use ir::{BitCellKind::*, Direction::*, *};
use passes::equiv::sat::{Limits, Solver, State};
use passes::{
    bitblast, const_prop, dce,
    equiv::{Boundary, Difference, Encoding, Miter, Observable, Sample, Source, Verdict},
    hashing,
};

fn assignment(n: usize, width: usize) -> Vec<bool> {
    (0..width).map(|i| n >> i & 1 != 0).collect()
}

fn gates() -> BitNetlist {
    let mut b = BitBuilder::new("gates");
    let [a, z, s] = ["a", "z", "s"].map(|name| b.add_bit(name, None).unwrap());
    b.add_port("i", Input, vec![a, z, s]);
    let mut outputs = vec![a, a, z];
    let mut add = |make: &dyn Fn(BitId) -> BitCellKind| {
        let y = b.add_bit("gate", None).unwrap();
        b.add_cell(make(y), None).unwrap();
        outputs.push(y);
    };
    add(&|y| Const0 { y });
    add(&|y| Const1 { y });
    add(&|y| Buf { a, y });
    add(&|y| Not { a, y });
    add(&|y| And2 { a, b: z, y });
    add(&|y| Or2 { a, b: z, y });
    add(&|y| Xor2 { a, b: z, y });
    add(&|y| Nand2 { a, b: z, y });
    add(&|y| Nor2 { a, b: z, y });
    add(&|y| Xnor2 { a, b: z, y });
    add(&|y| Mux2 {
        sel: s,
        t: a,
        f: z,
        y,
    });
    b.add_port("o", Output, outputs);
    b.finish().unwrap()
}

#[test]
fn every_primitive_and_output_position_against_independent_simulator() {
    let net = gates();
    let mut other = net.clone();
    other.module.ports[1].bits.fill(BitId(1));
    let boundary = Boundary::new(&net, &other).unwrap();
    let m = boundary.miter().unwrap();
    assert_eq!(m, boundary.miter().unwrap());
    m.netlist().validate().unwrap();
    assert_eq!(boundary.observables().len(), 14);
    assert_eq!(m.netlist().module.cells.len(), 2 * 11 + 14 + 13);
    for i in 0..8 {
        let input = assignment(i, 3);
        let left = support::simulate(&net, &[i as u128])[0];
        let right = support::simulate(&other, &[i as u128])[0];
        let expected = (0..14)
            .filter(|j| (left ^ right) >> j & 1 != 0)
            .map(|j| Difference {
                at: Observable::Output("o", j),
                reference: left >> j & 1 != 0,
                implementation: right >> j & 1 != 0,
            })
            .collect();
        assert_eq!(
            boundary.evaluate(&input).unwrap(),
            Sample::Different(expected)
        );
        assert_eq!(m.evaluate(&input).unwrap(), left != right);
        assert_eq!(
            support::simulate(m.netlist(), &[i as u128]),
            [u128::from(left != right)]
        );
    }
    for len in [2, 4] {
        assert_eq!(m.evaluate(&vec![false; len]).unwrap_err().code, "E_EQUIV");
        assert_eq!(
            boundary.evaluate(&vec![false; len]).unwrap_err().code,
            "E_EQUIV"
        );
    }
}

fn lower(source: &str, top: &str) -> BitNetlist {
    let ast = sv_frontend::parse_file("test.sv", source).unwrap();
    bitblast(&elaborate::elaborate_top(&ast, top).unwrap())
        .unwrap()
        .0
}

#[test]
fn distinct_decompositions_and_single_bit_fault() {
    let circuit = |expr: &str| {
        lower(
            &format!("module m(input a,b,output y); assign y={expr}; endmodule"),
            "m",
        )
    };
    let net = circuit("a & b");
    for (expr, fault) in [
        ("b & a", false),
        ("~(~a | ~b)", false),
        ("a ? b : 1'b0", false),
        ("a | b", true),
    ] {
        let other = circuit(expr);
        let pair = Boundary::new(&net, &other).unwrap();
        let m = pair.miter().unwrap();
        let checked = pair.check(Limits::default()).unwrap();
        assert_eq!(checked, pair.check(Limits::default()).unwrap());
        match checked.verdict {
            Verdict::Equivalent => assert!(!fault),
            Verdict::Different {
                assignment,
                differences,
            } => {
                assert!(fault);
                assert_ne!(assignment[0], assignment[1]);
                assert_eq!(
                    differences,
                    [Difference {
                        at: Observable::Output("y", 0),
                        reference: false,
                        implementation: true
                    }]
                );
            }
        }
        for v in 0..4 {
            let input = assignment(v, 2);
            let expected = fault && input[0] != input[1];
            assert_eq!(m.evaluate(&input).unwrap(), expected);
            assert_eq!(pair.evaluate(&input).unwrap() != Sample::Agree, expected);
        }
    }
}

#[test]
fn constant_empty_and_sparse_designs() {
    let empty = BitBuilder::new("empty").finish().unwrap();
    let m = Boundary::new(&empty, &empty).unwrap().miter().unwrap();
    assert!(!m.evaluate(&[]).unwrap());
    let constant = |one: bool| {
        let mut b = BitBuilder::new("constant");
        let y = b.add_bit("y", None).unwrap();
        b.add_port("y", Output, vec![y]);
        b.add_cell(if one { Const1 { y } } else { Const0 { y } }, None)
            .unwrap();
        b.finish().unwrap()
    };
    let zero = constant(false);
    let one = constant(true);
    assert!(Boundary::new(&zero, &one)
        .unwrap()
        .miter()
        .unwrap()
        .evaluate(&[])
        .unwrap());
    let mut b = BitBuilder::new("alias");
    let x = b.add_bit("x", None).unwrap();
    b.add_port("in", Input, vec![x]);
    b.add_port("out", Output, vec![x; 257]);
    let net = b.finish().unwrap();
    let mut other = net.clone();
    other.module.bits[0].id = BitId(u32::MAX);
    for p in &mut other.module.ports {
        p.bits.fill(BitId(u32::MAX));
    }
    let pair = Boundary::new(&net, &other).unwrap();
    let m = pair.miter().unwrap();
    for v in [false, true] {
        assert_eq!(pair.evaluate(&[v]).unwrap(), Sample::Agree);
        assert!(!m.evaluate(&[v]).unwrap());
    }
}

#[test]
fn invalid_ir_or_incomplete_port_matching_fails_before_build() {
    let mut b = BitBuilder::new("input");
    let x = b.add_bit("x", None).unwrap();
    b.add_port("p", Input, vec![x]);
    let input = b.finish().unwrap();
    let mut output = input.clone();
    output.module.ports[0].direction = Output;
    output.module.cells.push(BitCell {
        id: CellId(0),
        kind: Const0 { y: x },
        span: None,
        origin: None,
    });
    assert_eq!(Boundary::new(&input, &output).unwrap_err().code, "E_EQUIV");

    let net = gates();
    for change in 0..6 {
        let mut other = net.clone();
        let ports = &mut other.module.ports;
        match change {
            0 => {
                ports.pop();
            }
            1 => ports.swap(0, 1),
            2 => ports[1].name = "different".into(),
            3 => {
                ports[1].bits.pop();
            }
            4 => {
                ports[1].bits = vec![BitId(u32::MAX)];
            }
            _ => {
                other.module.cells.pop();
            }
        }
        for (a, b) in [(&net, &other), (&other, &net)] {
            assert_eq!(
                Boundary::new(a, b).unwrap_err().code,
                match change {
                    4 => "E_REF",
                    5 => "E_UNDRIVEN",
                    _ => "E_EQUIV",
                }
            );
        }
    }
}

fn state() -> BitNetlist {
    let mut b = BitBuilder::new("hidden");
    let [clk, a, r, q, d] = ["clk", "a", "r", "q", "d"].map(|n| b.add_bit(n, None).unwrap());
    b.add_port("i", Input, vec![clk, a, r]);
    b.add_cell(Xor2 { a: q, b: a, y: d }, None).unwrap();
    b.add_cell(
        Dff {
            q,
            d,
            clk,
            clk_edge: Edge::Negedge,
            en: Some(a),
            reset: Some(BitReset {
                kind: ResetKind::Sync,
                rst: r,
                active: Polarity::Low,
                value: true,
            }),
        },
        None,
    )
    .unwrap();
    let mut net = b.finish().unwrap();
    net.module.cells.reverse();
    net
}

#[test]
fn unobserved_feedback_and_control_faults_are_visible_without_clocking() {
    let net = state();
    let id = CellId(1);
    for pin in [
        Observable::Data(id),
        Observable::Enable(id),
        Observable::Reset(id),
    ] {
        let mut other = net.clone();
        let Dff { d, en, reset, .. } = &mut other.module.cells[0].kind else {
            unreachable!()
        };
        match pin {
            Observable::Data(_) => *d = BitId(1),
            Observable::Enable(_) => *en = Some(BitId(2)),
            Observable::Reset(_) => reset.as_mut().unwrap().rst = BitId(1),
            _ => unreachable!(),
        }
        let pair = Boundary::new(&net, &other).unwrap();
        assert_eq!(pair.sources()[3].label, Source::Q(id));
        let Verdict::Different {
            assignment: witness,
            differences,
        } = pair.check(Limits::default()).unwrap().verdict
        else {
            panic!("missed {pin:?}")
        };
        assert_eq!(differences.len(), 1);
        assert_eq!(differences[0].at, pin);
        assert_eq!(
            pair.evaluate(&witness).unwrap(),
            Sample::Different(differences)
        );
        let m = pair.miter().unwrap();
        assert!(m
            .netlist()
            .module
            .cells
            .iter()
            .all(|c| !matches!(c.kind, Dff { .. })));
        for i in 0..16 {
            let input = assignment(i, 4);
            let (a, r, q) = (input[1], input[2], input[3]);
            let expected = if pin == Observable::Data(id) {
                q
            } else {
                a != r
            };
            assert_eq!(m.evaluate(&input).unwrap(), expected);
            let result = pair.evaluate(&input).unwrap();
            if expected {
                let Sample::Different(diff) = result else {
                    panic!("missed {pin:?}")
                };
                assert_eq!(diff.len(), 1);
                assert_eq!(diff[0].at, pin);
            } else {
                assert_eq!(result, Sample::Agree);
            }
        }
    }
}

#[test]
fn state_contract_mismatches_are_errors() {
    let net = state();
    for change in 0..9 {
        let mut other = net.clone();
        let cell = &mut other.module.cells[0];
        let Dff {
            clk,
            clk_edge,
            en,
            reset,
            q,
            ..
        } = &mut cell.kind
        else {
            unreachable!()
        };
        match change {
            0 => *clk = BitId(1),
            1 => *clk_edge = Edge::Posedge,
            2 => *en = None,
            3 => *reset = None,
            4 => reset.as_mut().unwrap().active = Polarity::High,
            5 => reset.as_mut().unwrap().kind = ResetKind::Async,
            6 => reset.as_mut().unwrap().value = false,
            7 => cell.id = CellId(u32::MAX),
            _ => cell.kind = Const0 { y: *q },
        }
        for (a, b) in [(&net, &other), (&other, &net)] {
            assert_eq!(Boundary::new(a, b).unwrap_err().code, "E_EQUIV");
        }
    }
}

// Miter builder IDs are dense. Use the independent simulator to supply
// every gate value, then check the unasserted and asserted formulas.
fn check_matching_models(m: &Miter, tag: &str, words: impl Iterator<Item = u128>) {
    let raw = Encoding::new(m.netlist()).unwrap();
    let query = m.disagreement_cnf().unwrap();
    let root = query.variable(m.differ()).unwrap().index();
    let order: Vec<_> = m
        .netlist()
        .module
        .bits
        .iter()
        .map(|b| (b.id.0 as usize, raw.variable(b.id).unwrap().index()))
        .collect();
    let mut values = vec![false; order.len()];
    let mut model = vec![false; raw.cnf().variable_count()];
    let mut solver = Solver::new(raw.cnf());
    for word in words {
        assert_eq!(support::step(m.netlist(), &mut values, &[word]), [0]);
        for &(bit, var) in &order {
            model[var] = values[bit];
        }
        // Only choose the inputs. Propagation must recover every gate value.
        solver.backtrack(0).unwrap();
        for (i, &var) in raw.sources().iter().enumerate() {
            let lit = var.positive();
            solver
                .decide(if word >> i & 1 == 1 { lit } else { !lit })
                .unwrap();
        }
        assert_eq!(solver.state(), State::Complete);
        assert_eq!(solver.trail().len(), model.len());
        for l in solver.trail() {
            assert_eq!(model[l.var.index()], !l.negated);
        }
        assert!(raw.cnf().is_satisfied_by(&model).unwrap());
        assert!(!query.cnf().is_satisfied_by(&model).unwrap());
        model[root] = true;
        assert!(!query.cnf().is_satisfied_by(&model).unwrap());
    }
    println!("{tag} unasserted: {:?}", solver.stats());
    println!(
        "{tag}: {} variables, {} clauses including root",
        query.cnf().variable_count(),
        query.cnf().clauses().len()
    );
}

#[test]
fn bank_m3_passes_match_on_arbitrary_q_samples() {
    let mut net = lower(
        include_str!("../../elaborate/tests/fixtures/bank.sv"),
        "bank",
    );
    for pass in [const_prop, dce, hashing] {
        let (mut next, stats) = pass(&net).unwrap();
        let start = next.module.cells.len() - 16;
        next.module.cells[start..].reverse();
        let pair = Boundary::new(&net, &next).unwrap();
        assert_eq!(pair.sources().len(), 24);
        let m = pair.miter().unwrap();
        let mut words = Vec::new();
        let mut seed = 0x12345678usize;
        for _ in 0..64 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let input = assignment(seed, 24);
            assert_eq!(
                pair.evaluate(&input).unwrap(),
                Sample::Agree,
                "{}",
                stats.pass
            );
            assert!(!m.evaluate(&input).unwrap());
            words.push(seed as u128);
        }
        check_matching_models(&m, stats.pass, words.into_iter());
        net = next;
    }
}

#[test]
fn each_output_can_independently_trigger_the_root() {
    let net = gates();
    for (j, &id) in net.module.ports[1].bits.iter().enumerate() {
        let mut other = net.clone();
        // Compare one position to a constant, leaving every other load unchanged.
        let constant = if id == BitId(3) { BitId(4) } else { BitId(3) };
        other.module.ports[1].bits[j] = constant;
        let pair = Boundary::new(&net, &other).unwrap();
        let m = pair.miter().unwrap();
        let mut seen = false;
        for i in 0..8 {
            let expected = support::simulate(&net, &[i]) != support::simulate(&other, &[i]);
            assert_eq!(
                m.evaluate(&assignment(i as usize, 3)).unwrap(),
                expected,
                "bit {j}, input {i}"
            );
            seen |= expected;
        }
        assert!(seen, "bit {j}");
    }
}

#[test]
fn clock_and_q_match_across_different_bit_namespaces() {
    let net = state();
    let mut other = net.clone();
    let clock = BitId(u32::MAX);
    let state = BitId(u32::MAX - 1);
    other.module.bits[0].id = clock;
    other.module.bits[3].id = state;
    other.module.ports[0].bits[0] = clock;
    let Dff { q, clk, .. } = &mut other.module.cells[0].kind else {
        unreachable!()
    };
    *q = state;
    *clk = clock;
    let Xor2 { a, .. } = &mut other.module.cells[1].kind else {
        unreachable!()
    };
    *a = state;
    let boundary = Boundary::new(&net, &other).unwrap();
    let m = boundary.miter().unwrap();
    for i in 0..16 {
        let input = assignment(i, 4);
        assert_eq!(boundary.evaluate(&input).unwrap(), Sample::Agree);
        assert!(!m.evaluate(&input).unwrap());
    }
}

#[test]
fn mixed_combinational_miter_matches_all_1024_inputs() {
    let net = lower(
        include_str!("../../elaborate/tests/fixtures/comb.sv"),
        "comb",
    );
    let (folded, _) = const_prop(&net).unwrap();
    let (live, _) = dce(&folded).unwrap();
    let (shared, _) = hashing(&live).unwrap();
    let pair = Boundary::new(&net, &shared).unwrap();
    let m = pair.miter().unwrap();
    assert_eq!(pair.sources().len(), 10);
    assert_eq!(pair.observables().len(), 32);
    assert_eq!(
        m.netlist().module.cells.len(),
        net.module.cells.len() + shared.module.cells.len() + 32 + 31
    );
    check_matching_models(&m, "comb", 0..1024);
    for i in 0..1024 {
        assert!(!m.evaluate(&assignment(i, 10)).unwrap(), "input {i}");
    }
}

#[test]
fn datapath_cnf_accepts_simulated_models() {
    let net = lower(include_str!("../../../examples/datapath.sv"), "datapath");
    let (folded, _) = const_prop(&net).unwrap();
    let (live, _) = dce(&folded).unwrap();
    let (shared, _) = hashing(&live).unwrap();
    let m = Boundary::new(&net, &shared).unwrap().miter().unwrap();
    let mut seed = 0x51ab_2026u32;
    let words = (0..1024).map(|_| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        u128::from(seed >> 16)
    });
    check_matching_models(&m, "datapath", words);
}

#[test]
fn check_optimization_miters() {
    for (tag, source) in [
        (
            "comb",
            include_str!("../../elaborate/tests/fixtures/comb.sv"),
        ),
        (
            "bank",
            include_str!("../../elaborate/tests/fixtures/bank.sv"),
        ),
        ("datapath", include_str!("../../../examples/datapath.sv")),
    ] {
        let net = lower(source, tag);
        let (folded, _) = const_prop(&net).unwrap();
        let (live, _) = dce(&folded).unwrap();
        let (shared, _) = hashing(&live).unwrap();
        for (stage, a, b) in [
            ("all", &net, &shared),
            ("const_prop", &net, &folded),
            ("dce", &folded, &live),
            ("hashing", &live, &shared),
        ] {
            let pair = Boundary::new(a, b).unwrap();
            let result = pair.check(Limits::default());
            println!("{tag} {stage}: {result:?}");
            assert_eq!(result.unwrap().verdict, Verdict::Equivalent);
        }
    }
}

#[test]
fn budget_exhaustion_produces_no_verdict() {
    let net = gates();
    let pair = Boundary::new(&net, &net).unwrap();
    let err = pair
        .check(Limits {
            max_decisions: 0,
            ..Limits::default()
        })
        .unwrap_err();
    assert_eq!(err.code, "E_LIMIT");
    assert!(err.message.contains("max_decisions"));
    assert_eq!(
        pair.check(Limits::default()).unwrap().verdict,
        Verdict::Equivalent
    );
}

#[test]
fn seeded_circuit_pairs_match_exhaustive_simulation() {
    let mut seed = 0x518c_d312u32;
    let mut draw = |n: usize| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as usize % n
    };
    let mut different = 0;
    for i in 0..256 {
        let mut b = BitBuilder::new("random");
        let mut wires: Vec<_> = (0..4)
            .map(|j| b.add_bit(format!("in{j}"), None).unwrap())
            .collect();
        b.add_port("inputs", Input, wires.clone());
        for j in 0..16 {
            let [a, z, s] = [(); 3].map(|_| wires[draw(wires.len())]);
            let y = b.add_bit(format!("g{j}"), None).unwrap();
            let gate = match draw(9) {
                0 => Not { a, y },
                1 => And2 { a, b: z, y },
                2 => Xor2 { a, b: z, y },
                3 => Nand2 { a, b: z, y },
                4 => Nor2 { a, b: z, y },
                5 => Xnor2 { a, b: z, y },
                6 => Or2 { a, b: z, y },
                7 => Mux2 {
                    sel: s,
                    t: a,
                    f: z,
                    y,
                },
                _ => Buf { a, y },
            };
            b.add_cell(gate, None).unwrap();
            wires.push(y);
        }
        b.add_port("out", Output, wires[17..].to_vec());
        let net = b.finish().unwrap();
        let mut other = net.clone();
        if i % 2 == 0 {
            other.module.ports[1].bits[draw(3)] = wires[draw(wires.len())];
        }
        let other = hashing(&dce(&const_prop(&other).unwrap().0).unwrap().0)
            .unwrap()
            .0;
        let mismatches: Vec<_> = (0..16)
            .filter(|&v| support::simulate(&net, &[v]) != support::simulate(&other, &[v]))
            .collect();
        let pair = Boundary::new(&net, &other).unwrap();
        match pair.check(Limits::default()).unwrap().verdict {
            Verdict::Equivalent => assert!(mismatches.is_empty()),
            Verdict::Different {
                assignment,
                differences,
            } => {
                different += 1;
                let word = assignment
                    .iter()
                    .rev()
                    .fold(0u128, |v, &bit| 2 * v + u128::from(bit));
                assert!(mismatches.contains(&word));
                assert_eq!(
                    pair.evaluate(&assignment).unwrap(),
                    Sample::Different(differences)
                );
            }
        }
    }
    assert!((1..=128).contains(&different));
    println!("256 circuit pairs matched exhaustive simulation, {different} replayed witnesses");
}
