use ir::{BinaryOp as B, BitCellKind::*, CellKind as C, Direction::*, UnaryOp as U, *};
use passes::{bitblast, const_prop, dce, hashing, BitLowerPass};

fn stages(tag: &str, net: &BitNetlist) -> [BitNetlist; 3] {
    let (folded, cp) = const_prop(net).unwrap();
    let (live, dead) = dce(&folded).unwrap();
    assert_eq!(cp.after, dead.before);
    let (shared, merges) = hashing(&live).unwrap();
    assert_eq!(dead.after, merges.before);
    for pass in [cp, dead, merges] {
        assert_eq!(pass.proof, passes::ProofStatus::Equivalent);
    }
    if !tag.is_empty() {
        println!("{tag}: {merges:?}");
        println!(
            "{tag}: {} cells rewritten, {} removed, {} -> {} cells, depth {} -> {}",
            cp.changes,
            dead.changes,
            cp.before.cells,
            dead.after.cells,
            cp.before.depth,
            dead.after.depth
        );
    }
    [folded, live, shared]
}

mod support;
use support::*;

fn port(b: &mut WordBuilder, name: &str, dir: Direction, width: u32, signed: bool) -> SignalId {
    let id = b.add_signal(name, width, signed, None).unwrap();
    b.add_port(name, dir, id, None);
    id
}

fn operations(width: u32, signed: bool) -> WordNetlist {
    let mut net = WordBuilder::new("ops");
    let a = port(&mut net, "a", Input, width, signed);
    let b = port(&mut net, "b", Input, width, signed);
    let sel = port(&mut net, "sel", Input, 1, false);
    for op in [B::Add, B::Sub, B::Mul, B::And, B::Or, B::Xor, B::Xnor] {
        let y = port(&mut net, &format!("{op:?}"), Output, width, signed);
        net.add_cell(C::Binary { op, a, b, y }, None).unwrap();
    }
    for op in [
        U::Copy,
        U::Not,
        U::Neg,
        U::LogicalNot,
        U::RedAnd,
        U::RedNand,
        U::RedOr,
        U::RedNor,
        U::RedXor,
        U::RedXnor,
    ] {
        let vector = matches!(op, U::Copy | U::Not | U::Neg);
        let y = port(
            &mut net,
            &format!("{op:?}"),
            Output,
            if vector { width } else { 1 },
            vector && signed,
        );
        net.add_cell(C::Unary { op, a, y }, None).unwrap();
    }
    let y = port(&mut net, "mux", Output, width, signed);
    net.add_cell(C::Mux { sel, t: a, f: b, y }, None).unwrap();
    net.finish().unwrap()
}

fn check_ops(net: &BitNetlist, width: u32, a: u128, b: u128, sel: u128) {
    let mask = (1u128 << width) - 1;
    let parity = u128::from(a.count_ones() % 2);
    let want = [
        a.wrapping_add(b) & mask,
        a.wrapping_sub(b) & mask,
        a.wrapping_mul(b) & mask,
        a & b,
        a | b,
        a ^ b,
        !(a ^ b) & mask,
        a,
        !a & mask,
        a.wrapping_neg() & mask,
        (a == 0) as u128,
        (a == mask) as u128,
        (a != mask) as u128,
        (a != 0) as u128,
        (a == 0) as u128,
        parity,
        1 - parity,
        if sel == 1 { a } else { b },
    ];
    assert_eq!(
        simulate(net, &[a, b, sel]),
        want,
        "W={width} a={a} b={b} sel={sel}"
    );
}

#[test]
fn exhaustive_logic_and_arithmetic() {
    let mut count = 0;
    for width in 1..=5 {
        for signed in [false, true] {
            let word = operations(width, signed);
            let (net, stats) = bitblast(&word).unwrap();
            let [folded, live, shared] = stages("", &net);
            assert_eq!(stats.proof, passes::ProofStatus::Equivalent);
            assert_eq!(
                stats.proof_stats.observables,
                stats.word_bits
                    + net
                        .module
                        .ports
                        .iter()
                        .filter(|p| p.direction == Output)
                        .map(|p| p.bits.len())
                        .sum::<usize>()
            );
            assert_eq!(stats.word_cells, 18);
            assert_eq!(stats.bits, net.module.bits.len());
            assert_eq!(stats.bit_cells, net.validate().unwrap().len());
            for a in 0..1 << width {
                for b in 0..1 << width {
                    for sel in 0..2 {
                        for stage in [&net, &folded, &live, &shared] {
                            check_ops(stage, width, a, b, sel);
                        }
                        count += 1;
                    }
                }
            }
        }
    }
    println!("{count} signed/unsigned vectors checked across 18 operations");
}

#[test]
fn arithmetic_beyond_machine_word() {
    let (net, stats) = bitblast(&operations(65, true)).unwrap();
    let high = 1u128 << 64;
    for a in [0, 1, high, high + 13, 2 * high - 1] {
        for b in [0, 1, 2, high - 1, high + 3, 2 * high - 1] {
            check_ops(&net, 65, a, b, 1);
        }
    }
    println!("65-bit ops: {stats:?}");
}

#[test]
fn structural_order_extension_and_determinism() {
    let mut n = WordBuilder::new("structure");
    let a = port(&mut n, "a", Input, 3, true);
    let b = port(&mut n, "b", Input, 1, true);
    let z = port(&mut n, "zero", Output, 6, false);
    let s = port(&mut n, "sign", Output, 6, true);
    let t = port(&mut n, "scalar_sign", Output, 6, true);
    let y = port(&mut n, "joined", Output, 8, false);
    let part = port(&mut n, "part", Output, 4, false);
    let k = n.add_signal("k", 4, false, None).unwrap();
    n.add_cell(
        C::Slice {
            a: y,
            lsb: 2,
            width: 4,
            y: part,
        },
        None,
    )
    .unwrap();
    n.add_cell(
        C::Concat {
            parts: vec![a, k, b],
            y,
        },
        None,
    )
    .unwrap();
    n.add_cell(
        C::Const {
            bits: "1011".into(),
            y: k,
        },
        None,
    )
    .unwrap();
    for (kind, a, y) in [
        (ExtendKind::Zero, a, z),
        (ExtendKind::Sign, a, s),
        (ExtendKind::Sign, b, t),
    ] {
        n.add_cell(C::Extend { kind, a, y }, None).unwrap();
    }
    let mut word = n.finish().unwrap();
    let (net, stats) = bitblast(&word).unwrap();
    assert_eq!(stats.word_bits, 38);
    assert_eq!(stats.bits, 38);
    assert_eq!(stats.bit_cells, 34);
    assert_eq!(
        net.module
            .ports
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["a", "b", "zero", "sign", "scalar_sign", "joined", "part"]
    );
    word.module.cells.reverse();
    word.module.signals.reverse();
    assert_eq!(bitblast(&word).unwrap(), (net.clone(), stats));
    for a in 0..8 {
        for b in 0..2 {
            let joined = (a << 5) | (11 << 1) | b;
            assert_eq!(
                simulate(&net, &[a, b]),
                [
                    a,
                    if a >= 4 { a + 56 } else { a },
                    63 * b,
                    joined,
                    (joined >> 2) & 15
                ]
            );
        }
    }
}

#[test]
fn validates_before_lowering_and_enforces_budget() {
    let mut word = operations(4, false);
    let span = SourceSpan {
        file: "ops.sv".into(),
        start: 1,
        end: 9,
        line: 1,
        column: 2,
    };
    word.module.cells[0].origin = Some(span.clone());
    let (net, stats) = bitblast(&word).unwrap();
    assert!(net
        .module
        .cells
        .iter()
        .any(|c| c.origin.as_ref() == Some(&span)));
    assert!(net
        .module
        .bits
        .iter()
        .any(|b| b.origin.as_ref() == Some(&span)));
    for max_bits in [0, stats.word_bits, stats.bits - 1] {
        let e = BitLowerPass { max_bits }.run(&word).unwrap_err();
        assert_eq!(e.code, "E_LIMIT");
        if max_bits == stats.word_bits {
            assert_eq!(e.span.as_ref(), Some(&span));
        }
    }
    assert_eq!(
        BitLowerPass {
            max_bits: stats.bits
        }
        .run(&word)
        .unwrap()
        .0,
        net
    );
    word.module.cells.pop();
    let e = BitLowerPass { max_bits: 0 }.run(&word).unwrap_err();
    assert_eq!((e.layer, e.code), ("word", "E_UNDRIVEN"));
}

#[test]
#[ignore = "requires iverilog and vvp"]
fn compare_lowered_datapath_with_icarus() {
    use std::fmt::Write;
    let rtl = include_str!("../../../examples/datapath.sv");
    let ast = sv_frontend::parse_file("datapath.sv", rtl).unwrap();
    let word = elaborate::elaborate(&ast).unwrap();
    let (net, stats) = bitblast(&word).unwrap();
    let optimized = stages("datapath", &net);
    let mut source = format!(
        "{rtl}\nmodule tb; reg [15:0] v; wire [47:0] y; datapath dut(v,y); initial begin\n"
    );
    let mut seed = 0x51ab_2026u32;
    for _ in 0..1024 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let v = u128::from(seed >> 16);
        let expected = simulate(&net, &[v])[0];
        for stage in &optimized {
            assert_eq!(simulate(stage, &[v]), [expected], "v={v}");
        }
        writeln!(source,r#"v={v}; #1; if(y!==48'h{expected:012x}) $fatal(1,"v={v} expected {expected:012x}, got %h",y);"#).unwrap();
    }
    source.push_str(r#"$display("PASS"); end endmodule"#);
    run_icarus("datapath", source);
    println!("1024 datapath vectors matched Icarus: {stats:?}");
}

fn run_icarus(tag: &str, source: String) {
    use std::{fs, process::Command};
    let dir = std::env::temp_dir().join(format!("synth-bitblast-{tag}-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("test.sv"), source).unwrap();
    let compile = Command::new("iverilog")
        .current_dir(&dir)
        .args(["-g2012", "-gstrict-expr-width", "-o", "test.vvp", "test.sv"])
        .status()
        .unwrap();
    assert!(compile.success());
    let sim = Command::new("vvp")
        .current_dir(&dir)
        .arg("test.vvp")
        .output()
        .unwrap();
    fs::remove_dir_all(dir).unwrap();
    let stdout = String::from_utf8_lossy(&sim.stdout);
    assert!(sim.status.success(), "{stdout}");
    assert_eq!(stdout.trim(), "PASS");
}

fn signed_value(x: u128, width: u32) -> i128 {
    ((x << (128 - width)) as i128) >> (128 - width)
}

#[test]
fn exhaustive_comparisons() {
    use CompareOp::*;
    let mut count = 0;
    for width in 1..=6 {
        for signed in [false, true] {
            let mut n = WordBuilder::new("cmp");
            let a = port(&mut n, "a", Input, width, signed);
            let b = port(&mut n, "b", Input, width, signed);
            for op in [Eq, Ne, Lt, Le, Gt, Ge] {
                let y = port(&mut n, &format!("{op:?}"), Output, 1, false);
                n.add_cell(C::Compare { op, a, b, y }, None).unwrap();
            }
            let (bits, _) = bitblast(&n.finish().unwrap()).unwrap();
            let [folded, live, shared] = stages("", &bits);
            let value = |x| {
                if signed {
                    signed_value(x, width)
                } else {
                    x as i128
                }
            };
            for a in 0..1 << width {
                for b in 0..1 << width {
                    let (l, r) = (value(a), value(b));
                    let expected = [l == r, l != r, l < r, l <= r, l > r, l >= r].map(u128::from);
                    for stage in [&bits, &folded, &live, &shared] {
                        assert_eq!(
                            simulate(stage, &[a, b]),
                            expected,
                            "width={width} signed={signed} {l} vs {r}"
                        );
                    }
                    count += 1;
                }
            }
        }
    }
    println!("{count} comparison vectors across six predicates");
}

#[test]
fn barrel_shifts_with_independent_amount_widths() {
    let mut count = 0;
    for width in 1..=7 {
        for amount_width in [1, 2, 3, 4, 5, 128] {
            let mut n = WordBuilder::new("shift");
            let a = port(&mut n, "a", Input, width, true);
            // Even signed amount operands are interpreted as unsigned bit patterns.
            let b = port(&mut n, "b", Input, amount_width, true);
            for op in [B::Shl, B::ShrLogical, B::ShrArith] {
                let y = port(&mut n, &format!("{op:?}"), Output, width, true);
                n.add_cell(C::Binary { op, a, b, y }, None).unwrap();
            }
            let (bits, _) = bitblast(&n.finish().unwrap()).unwrap();
            let [folded, live, shared] = stages("", &bits);
            let mask = (1u128 << width) - 1;
            let amounts = if amount_width == 128 {
                vec![0, 1, 7, 1u128 << 64, 1u128 << 127, u128::MAX]
            } else {
                (0..1u128 << amount_width).collect()
            };
            for a in 0..=mask {
                for &b in &amounts {
                    let k = b.min(width as u128) as u32;
                    let expected = [
                        (a << k) & mask,
                        a >> k,
                        ((signed_value(a, width) >> k) as u128) & mask,
                    ];
                    for stage in [&bits, &folded, &live, &shared] {
                        assert_eq!(
                            simulate(stage, &[a, b]),
                            expected,
                            "width={width} a={a} b={b}"
                        );
                    }
                    count += 1;
                }
            }
        }
    }
    println!("{count} shift vectors across three shift operators");
}

#[test]
fn dff_mapping_preserves_controls_reset_order_and_provenance() {
    for kind in [None, Some(ResetKind::Sync), Some(ResetKind::Async)] {
        for active in [Polarity::High, Polarity::Low] {
            for clk_edge in [Edge::Posedge, Edge::Negedge] {
                for enabled in [false, true] {
                    let mut n = WordBuilder::new("reg");
                    let clk = port(&mut n, "clk", Input, 1, false);
                    let rst = port(&mut n, "rst", Input, 1, false);
                    let en = port(&mut n, "en", Input, 1, false);
                    let d = port(&mut n, "d", Input, 5, true);
                    let q = port(&mut n, "q", Output, 5, true);
                    let reset = kind.map(|kind| Reset {
                        kind,
                        rst,
                        active,
                        value: "10110".into(),
                    });
                    let span = SourceSpan {
                        file: "reg.sv".into(),
                        start: 5,
                        end: 10,
                        line: 1,
                        column: 6,
                    };
                    n.add_cell(
                        C::Dff {
                            clk,
                            clk_edge,
                            d,
                            q,
                            reset,
                            en: enabled.then_some(en),
                        },
                        Some(span.clone()),
                    )
                    .unwrap();
                    let word = n.finish().unwrap();
                    let (bits, stats) = bitblast(&word).unwrap();
                    assert_eq!((stats.word_cells, stats.bit_cells, stats.bits), (1, 5, 13));
                    assert!(bits.validate().unwrap().is_empty());
                    let p = &bits.module.ports;
                    for (i, c) in bits.module.cells.iter().enumerate() {
                        assert_eq!(c.origin.as_ref(), Some(&span));
                        let reset = kind.map(|kind| BitReset {
                            kind,
                            active,
                            rst: p[1].bits[0],
                            value: 0b10110 & (1 << i) != 0,
                        });
                        assert_eq!(
                            c.kind,
                            Dff {
                                clk: p[0].bits[0],
                                clk_edge,
                                reset,
                                en: enabled.then_some(p[2].bits[0]),
                                d: p[3].bits[i],
                                q: p[4].bits[i]
                            }
                        );
                    }
                }
            }
        }
    }
}

#[test]
#[ignore = "requires iverilog and vvp"]
fn compare_mixed_combinational_rtl_with_icarus() {
    use std::fmt::Write;
    let rtl = include_str!("../../elaborate/tests/fixtures/comb.sv");
    let ast = sv_frontend::parse_file("comb.sv", rtl).unwrap();
    let word = elaborate::elaborate(&ast).unwrap();
    let (bits, stats) = bitblast(&word).unwrap();
    let optimized = stages("comb", &bits);
    let mut source =
        format!("{rtl}\nmodule tb; reg [9:0] v; wire [31:0] y; comb dut(v,y); initial begin\n");
    for v in 0..1024 {
        let expected = simulate(&bits, &[v])[0];
        for stage in &optimized {
            assert_eq!(simulate(stage, &[v]), [expected], "v={v}");
        }
        writeln!(source,r#"v={v}; #1; if(y!==32'h{expected:08x}) $fatal(1,"v={v} expected {expected:08x}, got %h",y);"#).unwrap();
    }
    source.push_str(r#"$display("PASS"); end endmodule"#);
    run_icarus("comb", source);
    println!("1024 mixed combinational vectors matched Icarus: {stats:?}");
}

#[test]
#[ignore = "requires iverilog and vvp"]
fn compare_flattened_register_bank_with_icarus() {
    use std::fmt::Write;
    let rtl = include_str!("../../elaborate/tests/fixtures/bank.sv");
    let ast = sv_frontend::parse_file("bank.sv", rtl).unwrap();
    let word = elaborate::elaborate_top(&ast, "bank").unwrap();
    let (bits, stats) = bitblast(&word).unwrap();
    assert_eq!(
        bits.module
            .cells
            .iter()
            .filter(|c| matches!(c.kind, Dff { .. }))
            .count(),
        16
    );
    let mut values = vec![false; stats.bits];
    let mut optimized = stages("bank", &bits).map(|stage| (stage, values.clone()));
    let mut source=format!("{rtl}\nmodule tb; reg clk,rst_n,sync,en; reg [3:0] d; wire [15:0] y; bank dut(clk,rst_n,sync,en,d,y); initial begin\n");
    let mut events = vec![
        [0, 1, 1, 0, 0],
        [0, 0, 1, 0, 0],
        [1, 0, 1, 0, 0],
        [0, 0, 1, 0, 0],
    ];
    for i in 0..128 {
        let rst = u128::from(i % 19 != 8);
        let sync = u128::from(i % 17 == 7);
        let en = u128::from(i % 3 != 1);
        for clk in [0, 1, 0] {
            events.push([clk, rst, sync, en, (i * 7 + 1) % 16]);
        }
    }
    for (i, &event) in events.iter().enumerate() {
        let [clk, rst, sync, en, d] = event;
        let expected = step(&bits, &mut values, &event)[0];
        for (stage, state) in &mut optimized {
            assert_eq!(step(stage, state, &event), [expected], "event {i}");
            for c in &bits.module.cells {
                if let Dff { q, .. } = c.kind {
                    assert_eq!(
                        state[q.0 as usize], values[q.0 as usize],
                        "event {i}, {q:?}"
                    );
                }
            }
        }
        writeln!(
            source,
            "clk={clk}; rst_n={rst}; sync={sync}; en={en}; d={d}; #1;"
        )
        .unwrap();
        if i >= 3 {
            writeln!(source,r#"if(y!==16'h{expected:04x}) $fatal(1,"step {i} expected {expected:04x}, got %h",y);"#).unwrap();
        }
    }
    source.push_str(r#"$display("PASS"); end endmodule"#);
    run_icarus("bank", source);
    println!(
        "{} register bank samples matched Icarus: {stats:?}",
        events.len() - 3
    );
}

#[test]
fn malformed_comparisons_shifts_and_registers_fail_word_validation() {
    let mut n = operations(1, false);
    let [a, b, y] = [SignalId(0), SignalId(1), SignalId(3)];
    n.module.cells[0].kind = C::Compare {
        op: CompareOp::Lt,
        a,
        b,
        y,
    };
    n.module.signals[0].signed = true;
    assert_eq!(bitblast(&n).unwrap_err().code, "E_SIGN");
    n.module.signals[0].signed = false;
    n.module.cells[0].kind = C::Binary {
        op: B::ShrArith,
        a,
        b,
        y,
    };
    assert_eq!(bitblast(&n).unwrap_err().code, "E_SIGN");
    let ff = |clk, reset| C::Dff {
        clk,
        clk_edge: Edge::Posedge,
        d: a,
        q: y,
        reset,
        en: None,
    };
    n.module.cells[0].kind = ff(y, None);
    assert_eq!(bitblast(&n).unwrap_err().code, "E_CLOCK");
    for (rst, value) in [(b, "10"), (b, "x"), (y, "1")] {
        n.module.cells[0].kind = ff(
            a,
            Some(Reset {
                kind: ResetKind::Async,
                rst,
                active: Polarity::Low,
                value: value.into(),
            }),
        );
        let e = bitblast(&n).unwrap_err();
        assert_eq!((e.layer, e.code), ("word", "E_RESET"));
    }
}

#[test]
fn carry_architectures_preserve_modular_arithmetic_and_limits() {
    use passes::{equiv::sat::Limits, Adder};
    for width in [1, 3, 4, 5, 6, 7, 8, 9, 13, 17, 33, 65, 97] {
        let mut builder = WordBuilder::new("carry");
        let signed = width % 2 == 1;
        let a = port(&mut builder, "a", Input, width, signed);
        let b = port(&mut builder, "b", Input, width, signed);
        for op in [B::Add, B::Sub] {
            let y = port(&mut builder, &format!("{op:?}"), Output, width, signed);
            builder.add_cell(C::Binary { a, b, op, y }, None).unwrap();
        }
        let word = builder.finish().unwrap();
        let (ripple, baseline) = bitblast(&word).unwrap();
        for adder in [Adder::Prefix, Adder::Hybrid] {
            let (net, stats) = BitLowerPass::default()
                .run_with_adder(&word, Limits::default(), adder)
                .unwrap();
            if width < 4 {
                assert_eq!(net, ripple);
            }
            if width >= 33 {
                assert!(stats.depth < baseline.depth);
            }
            let mask = (1u128 << width) - 1;
            let check = |x: u128, y: u128| {
                assert_eq!(
                    simulate(&net, &[x, y]),
                    [(x + y) & mask, x.wrapping_sub(y) & mask],
                    "{adder:?} w={width} x={x} y={y}"
                )
            };
            if width <= 6 {
                for x in 0..=mask {
                    for y in 0..=mask {
                        check(x, y);
                    }
                }
            } else {
                for i in 0..width {
                    let x = 1u128 << i;
                    check(x - 1, 1);
                    check(x, 1);
                    check(mask ^ x, x);
                    check(mask, x);
                }
            }
            assert_eq!(
                BitLowerPass {
                    max_bits: stats.bits - 1
                }
                .run_with_adder(&word, Limits::default(), adder)
                .unwrap_err()
                .code,
                "E_LIMIT"
            );
        }
    }
}

#[test]
fn shared_add_sub_handles_both_mux_orders_and_retains_public_arms() {
    use passes::{equiv::sat::Limits, Adder};
    for (width, reverse, expose) in [
        (4, false, false),
        (5, true, false),
        (3, false, false),
        (8, false, true),
    ] {
        let mut b = WordBuilder::new("selected");
        let a = port(&mut b, "a", Input, width, reverse);
        let z = port(&mut b, "b", Input, width, reverse);
        let sel = port(&mut b, "mode", Input, 1, false);
        let y = port(&mut b, "y", Output, width, reverse);
        let sum = b.add_signal("sum", width, reverse, None).unwrap();
        let diff = b.add_signal("diff", width, reverse, None).unwrap();
        b.add_cell(
            C::Binary {
                op: B::Add,
                a: z,
                b: a,
                y: sum,
            },
            None,
        )
        .unwrap();
        b.add_cell(
            C::Binary {
                op: B::Sub,
                a,
                b: z,
                y: diff,
            },
            None,
        )
        .unwrap();
        let (t, f) = if reverse { (sum, diff) } else { (diff, sum) };
        b.add_cell(C::Mux { sel, t, f, y }, None).unwrap();
        if expose {
            b.add_port("sum", Output, sum, None);
        }
        let word = b.finish().unwrap();
        let eligible = width >= 4 && !expose;
        assert_eq!(Adder::can_share(&word), eligible);
        let lower = |adder| {
            BitLowerPass::default()
                .run_with_adder(&word, Limits::default(), adder)
                .unwrap()
                .0
        };
        let net = lower(Adder::Shared);
        let prefix = lower(Adder::Prefix);
        if !eligible {
            assert_eq!(prefix, net);
            continue;
        }
        let live = dce(&net).unwrap().0;
        assert!(live.module.cells.len() < dce(&prefix).unwrap().0.module.cells.len());
        let mask = (1u128 << width) - 1;
        for x in 0..=mask {
            for z in 0..=mask {
                for mode in [0, 1] {
                    let expected = if (mode == 1) ^ reverse {
                        x.wrapping_sub(z)
                    } else {
                        x + z
                    };
                    assert_eq!(simulate(&live, &[x, z, mode]), [expected & mask]);
                }
            }
        }
    }
}
