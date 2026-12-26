use ir::{BitCellKind::*, Direction::*, *};
use passes::{
    aig,
    aig::{balance, enumerate_cuts, require_aig_equivalent, rewrite, simulate, sweep},
    bitblast, const_prop, dce,
    equiv::sat::Limits,
    hashing, AigPass, ProofStatus,
};

fn lower(source: &str, top: &str) -> BitNetlist {
    let ast = sv_frontend::parse_file("test.sv", source).unwrap();
    bitblast(&elaborate::elaborate_top(&ast, top).unwrap())
        .unwrap()
        .0
}

#[test]
fn raw_and_optimized_fixture_proofs() {
    for (tag, source) in [
        (
            "bank",
            include_str!("../../elaborate/tests/fixtures/bank.sv"),
        ),
        (
            "comb",
            include_str!("../../elaborate/tests/fixtures/comb.sv"),
        ),
        ("datapath", include_str!("../../../examples/datapath.sv")),
    ] {
        let net = lower(source, tag);
        let folded = const_prop(&net).unwrap().0;
        let live = dce(&folded).unwrap().0;
        let opt = hashing(&live).unwrap().0;
        for (stage, input) in [("raw", &net), ("optimized", &opt)] {
            let (g, s) = aig(input).unwrap();
            println!("{tag} {stage} {s:?}");
            if stage == "optimized" {
                let (balanced, report) = balance(&g).unwrap();
                assert_eq!(s.after, report.before);
                assert_eq!(report.proof, ProofStatus::Equivalent);
                assert_eq!(report.after.registers, s.after.registers);
                println!("balance {tag} {:?} {:?}", report.after, report.proof_stats);
                assert_eq!(balanced.inputs, g.inputs);
                let cuts = enumerate_cuts(&balanced, 4).unwrap();
                let mut counts = [0; 5];
                for n in &balanced.and_nodes {
                    for cut in &cuts[n.id.0 as usize] {
                        counts[cut.leaves.len()] += 1;
                    }
                }
                assert_eq!(counts[1], report.after.ands);
                println!("cuts {tag} by size {counts:?}");
                let (rewritten, r) = rewrite(&balanced).unwrap();
                println!(
                    "rewrite {tag} replacements={} {:?} {:?}",
                    r.replacements.len(),
                    r.after,
                    r.proof_stats
                );
                assert_eq!(r.before, report.after);
                assert_eq!(r.proof, ProofStatus::Equivalent);
                assert!(r.after.ands <= r.before.ands);
                let (swept, t) = sweep(&rewritten).unwrap();
                println!(
                    "sweep {tag} checks={} merges={} {:?} {:?}",
                    t.checks.len(),
                    t.merges,
                    t.after,
                    t.proof_stats
                );
                assert_eq!(t.before, r.after);
                assert_eq!(t.proof, ProofStatus::Equivalent);
                assert_eq!(swept.inputs, g.inputs);
                assert_eq!(t.after.registers, s.after.registers);
            }
            assert_eq!(s.proof, ProofStatus::Equivalent);
            assert_eq!(s.before.registers, s.after.registers);
            assert_eq!(g.roots().count(), s.proof_stats.observables);
            assert_eq!(s.after.literals, 2 * s.after.ands + g.roots().count());
        }
    }
}

fn gates() -> BitNetlist {
    let mut b = BitBuilder::new("primitives");
    let [a, x, s] = ["a", "x", "s"].map(|n| b.add_bit(n, None).unwrap());
    b.add_port("data", Input, vec![a, x]);
    b.add_port("sel", Input, vec![s]);
    let mut out = vec![];
    let mut add = |f: &dyn Fn(BitId) -> BitCellKind| {
        let y = b.add_bit("gate", None).unwrap();
        b.add_cell(f(y), None).unwrap();
        out.push(y);
    };
    add(&|y| Const0 { y });
    add(&|y| Const1 { y });
    add(&|y| Buf { a, y });
    add(&|y| Not { a, y });
    add(&|y| And2 { a, b: x, y });
    add(&|y| Nand2 { a, b: x, y });
    add(&|y| Or2 { a, b: x, y });
    add(&|y| Nor2 { a, b: x, y });
    add(&|y| Xor2 { a, b: x, y });
    add(&|y| Xnor2 { a, b: x, y });
    add(&|y| Mux2 {
        sel: s,
        t: a,
        f: x,
        y,
    });
    b.add_port("y", Output, out);
    b.add_port("repeat", Output, vec![x, a, x]);
    b.finish().unwrap()
}

#[test]
fn all_primitives_output_order_and_sharing() {
    let net = gates();
    let (g, stats) = aig(&net).unwrap();
    assert_eq!(aig(&net).unwrap(), (g.clone(), stats));
    assert_eq!(
        (stats.after.ands, stats.after.depth, stats.after.literals),
        (8, 2, 30)
    );
    for i in 0..8 {
        let [a, b, s] = [1, 2, 4].map(|mask| i & mask != 0);
        assert_eq!(
            simulate(&g, &[a, b, s]).unwrap(),
            [
                false,
                true,
                a,
                !a,
                a & b,
                !(a & b),
                a | b,
                !(a | b),
                a ^ b,
                a == b,
                if s { a } else { b },
                b,
                a,
                b
            ]
        );
    }
    assert_eq!(simulate(&g, &[]).unwrap_err().code, "E_WIDTH");
    assert_eq!(simulate(&g, &[false; 4]).unwrap_err().code, "E_WIDTH");
}

fn state() -> BitNetlist {
    let mut b = BitBuilder::new("state");
    let [clk, a, rst, q, r, d, en, sync] =
        ["clk", "a", "rst", "q", "r", "d", "en", "sync"].map(|n| b.add_bit(n, None).unwrap());
    b.add_port("pins", Input, vec![clk, a, rst]);
    b.add_port("state", Output, vec![q, r]);
    b.add_cell(Xor2 { a, b: q, y: d }, None).unwrap();
    b.add_cell(Nand2 { a, b: r, y: en }, None).unwrap();
    b.add_cell(
        Nor2 {
            a: q,
            b: r,
            y: sync,
        },
        None,
    )
    .unwrap();
    b.add_cell(
        Dff {
            clk,
            clk_edge: Edge::Negedge,
            q,
            d,
            en: Some(en),
            reset: Some(BitReset {
                rst,
                kind: ResetKind::Async,
                active: Polarity::Low,
                value: true,
            }),
        },
        None,
    )
    .unwrap();
    b.add_cell(
        Dff {
            clk,
            clk_edge: Edge::Posedge,
            q: r,
            d: q,
            en: None,
            reset: Some(BitReset {
                rst: sync,
                kind: ResetKind::Sync,
                active: Polarity::High,
                value: false,
            }),
        },
        None,
    )
    .unwrap();
    let mut net = b.finish().unwrap();
    net.module.cells.last_mut().unwrap().id = CellId(u32::MAX);
    net
}

#[test]
fn arbitrary_state_and_control_cones() {
    let net = state();
    let (g, s) = aig(&net).unwrap();
    assert_eq!(
        (s.after.inputs, s.after.registers, s.proof_stats.observables),
        (4, 2, 7)
    );
    assert_eq!(g.dffs[1].id, CellId(u32::MAX));
    assert_eq!(g.dffs[0].clk, BitId(0));
    assert_eq!(
        g.inputs.iter().map(|i| i.source).collect::<Vec<_>>(),
        [
            AigSource::Port(BitId(1)),
            AigSource::Port(BitId(2)),
            AigSource::Q(CellId(3)),
            AigSource::Q(CellId(u32::MAX))
        ]
    );
    for i in 0..16 {
        let [a, rst, q, r] = [1, 2, 4, 8].map(|mask| i & mask != 0);
        assert_eq!(
            simulate(&g, &[a, rst, q, r]).unwrap(),
            [q, r, a ^ q, !(a & r), rst, q, !(q | r)]
        );
    }
}

#[test]
fn faults_fail_closed_with_direct_replay() {
    let net = state();
    let (g, _) = aig(&net).unwrap();
    let reject = |change: fn(&mut Aig), label: &str| {
        let mut bad = g.clone();
        change(&mut bad);
        let e = require_aig_equivalent(&net, &bad, Limits::default()).unwrap_err();
        assert_eq!(e.code, "E_EQUIV", "{e}");
        assert!(e.message.contains(label), "{e}");
        if label.ends_with('(') {
            assert!(
                e.message.contains("SAT counterexample") && e.message.contains("Q("),
                "{e}"
            );
        }
    };
    reject(|g| g.outputs[0].literal.neg = true, "Output(");
    reject(|g| g.dffs[0].d.neg ^= true, "Data(");
    reject(|g| g.dffs[0].en.as_mut().unwrap().neg ^= true, "Enable(");
    reject(
        |g| g.dffs[1].reset.as_mut().unwrap().rst.neg ^= true,
        "Reset(",
    );
    reject(|g| g.dffs[0].clk = BitId(1), "clock source");
    reject(|g| g.dffs[0].clk = BitId(99), "unknown clock");
    reject(|g| g.dffs[0].clk_edge = Edge::Posedge, "edge");
    reject(
        |g| g.dffs[0].reset.as_mut().unwrap().value = false,
        "reset kind",
    );
    reject(
        |g| g.inputs[0].source = AigSource::Port(BitId(0)),
        "sources differ",
    );
    reject(
        |g| {
            g.outputs.pop();
        },
        "missing AIG output",
    );
    reject(|g| g.outputs.push(g.outputs[0].clone()), "extra AIG output");
}

#[test]
fn empty_and_constant_cones_and_dual_use_clock() {
    let empty = BitBuilder::new("empty").finish().unwrap();
    let (g, _) = aig(&empty).unwrap();
    assert!(simulate(&g, &[]).unwrap().is_empty());
    let mut b = BitBuilder::new("one");
    let y = b.add_bit("one", None).unwrap();
    b.add_cell(Const1 { y }, None).unwrap();
    b.add_port("o", Output, vec![y]);
    let (g, s) = aig(&b.finish().unwrap()).unwrap();
    assert_eq!(simulate(&g, &[]).unwrap(), [true]);
    assert_eq!((s.after.depth, s.after.ands), (0, 0));
    let mut net = state();
    net.module.ports[1].bits.push(BitId(0));
    let (g, _) = aig(&net).unwrap();
    assert_eq!(g.inputs[0].source, AigSource::Port(BitId(0)));
    assert!(simulate(&g, &[true, false, false, false, false]).unwrap()[2]);
}

#[test]
fn invalid_inputs_and_unknown_return_no_graph() {
    let mut net = gates();
    let old = net.clone();
    let limits = Limits {
        max_decisions: 0,
        ..Limits::default()
    };
    let err = AigPass.run_with_limits(&net, limits).unwrap_err();
    assert_eq!(err.code, "E_LIMIT");
    assert!(err.message.contains("aig verification"));
    assert_eq!(old, net);
    let (mut g, _) = aig(&net).unwrap();
    g.and_nodes[0].b.node = NodeId(u32::MAX);
    assert_eq!(simulate(&g, &[false; 3]).unwrap_err().code, "E_AIG");
    assert_eq!(
        require_aig_equivalent(&net, &g, Limits::default())
            .unwrap_err()
            .code,
        "E_AIG"
    );
    net.module.cells.clear();
    assert_eq!(aig(&net).unwrap_err().code, "E_UNDRIVEN");
}

#[test]
fn rare_difference_requires_sat_even_when_simulation_suggests_constant() {
    // The only separating vector has every input high. A signature that
    // misses that vector must never become a CNF assumption.
    let net = lower(
        "module rare(input [31:0] a,output y); assign y=&a; endmodule",
        "rare",
    );
    let (g, _) = aig(&net).unwrap();
    let mut bad = g.clone();
    bad.and_nodes.clear();
    bad.outputs[0].literal = Literal::ZERO;
    let e = require_aig_equivalent(&net, &bad, Limits::default()).unwrap_err();
    assert_eq!(e.code, "E_EQUIV");
    assert!(e.message.contains("SAT counterexample"), "{e}");
    let vector = [true; 32];
    assert_eq!(simulate(&g, &vector).unwrap(), [true]);
    assert_eq!(simulate(&bad, &vector).unwrap(), [false]);
}

#[test]
fn direct_proof_checks_data_uses_of_clocks_after_dce() {
    let raw=lower("module m(input clk,d, output logic q); wire dead; assign dead=clk&d; always_ff @(posedge clk) q<=d; endmodule","m");
    let live = dce(&raw).unwrap().0;
    let (g, _) = aig(&live).unwrap();
    assert_eq!(g.inputs.len(), 2);
    require_aig_equivalent(&raw, &g, Limits::default()).unwrap();
    let mut faulty = raw;
    let clk = faulty.module.ports[0].bits[0];
    for c in &mut faulty.module.cells {
        if let Dff { d, .. } = &mut c.kind {
            *d = clk;
        }
    }
    let err = require_aig_equivalent(&faulty, &g, Limits::default()).unwrap_err();
    assert!(
        err.message.contains("SAT counterexample") && err.message.contains("Data("),
        "{err}"
    );
}
