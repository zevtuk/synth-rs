use ir::{BitCellKind::Dff, BitNetlist};
use passes::{
    bitblast,
    equiv::sat::Limits,
    sequential::{check_trace, normalize_ff, require_same_transition, TraceResult, TraceStart},
};
fn build(text: &str) -> BitNetlist {
    let ast = sv_frontend::parse_file("machine.sv", text).unwrap();
    bitblast(&elaborate::elaborate(&ast).unwrap()).unwrap().0
}

#[test]
fn normalize_both_mux_arms_and_reset_priorities() {
    for edge in ["posedge", "negedge"] {
        for (sense, guard) in [
            ("", ""),
            ("", "if(r)q<=1;else "),
            ("", "if(!r)q<=0;else "),
            (" or posedge r", "if(r)q<=0;else "),
            (" or negedge r", "if(!r)q<=1;else "),
        ] {
            for data in ["en?d:q", "en?q:d"] {
                let text=format!("module m(input clk,r,d,en, output logic q);always_ff @({edge} clk{sense}) {guard} q<={data};endmodule");
                let n = build(&text);
                let (mut normalized, count, _) = normalize_ff(&n, Limits::default()).unwrap();
                assert_eq!(count, 1, "{text}");
                assert_eq!(normalize_ff(&normalized, Limits::default()).unwrap().1, 0);
                for c in &mut normalized.module.cells {
                    if let Dff { en, .. } = &mut c.kind {
                        assert!(en.take().is_some());
                    }
                }
                assert_eq!(
                    require_same_transition(&n, &normalized, Limits::default())
                        .unwrap_err()
                        .code,
                    "E_EQUIV"
                );
            }
        }
    }
}

#[test]
fn arbitrary_start_and_reset_traces() {
    let n=build("module m(input clk,r,d,en,output logic q);always_ff @(posedge clk) if(!r)q<=0;else q<=en?d:q;endmodule");
    let (other, _, _) = normalize_ff(&n, Limits::default()).unwrap();
    for start in [TraceStart::Arbitrary, TraceStart::Reset] {
        assert_eq!(
            check_trace(&n, &other, start, 4, Limits::default()).unwrap(),
            TraceResult::EquivalentThrough { depth: 4, start }
        );
    }
    assert_eq!(
        check_trace(&n, &n, TraceStart::Reset, 0, Limits::default())
            .unwrap_err()
            .code,
        "E_LIMIT"
    );
    let lim = Limits {
        max_decisions: 0,
        ..Limits::default()
    };
    assert_eq!(
        check_trace(&n, &other, TraceStart::Reset, 4, lim)
            .unwrap_err()
            .code,
        "E_LIMIT"
    );
}

#[test]
fn delayed_mismatch_replays_on_original_state() {
    let machine = |d: &str| {
        build(&format!("module m(input clk,r,x,output logic [1:0] q);always_ff @(posedge clk)if(r)q<=0;else q<={{q[0],{d}}};endmodule"))
    };
    let a = machine("x");
    let b = machine("x & !q[0]");
    assert!(matches!(
        check_trace(&a, &b, TraceStart::Reset, 1, Limits::default()).unwrap(),
        TraceResult::EquivalentThrough { .. }
    ));
    let TraceResult::Different(trace) =
        check_trace(&a, &b, TraceStart::Reset, 2, Limits::default()).unwrap()
    else {
        panic!()
    };
    assert_eq!(trace.first_difference, 1);
    assert!(trace.after_edge);
    assert_eq!(trace.frames, vec![vec![false, true]; 2]);
}

#[test]
fn reject_unmatched_clocks_and_invalid_reset_assumptions() {
    let a = build("module m(input clk,r,d,output logic q);always_ff @(posedge clk)q<=d;endmodule");
    let b = build("module m(input clk,r,d,output logic q);always_ff @(negedge clk)q<=d;endmodule");
    let c=build("module m(input clk,r,d,output logic q);always_ff @(posedge clk or posedge r)if(r)q<=0;else q<=d;endmodule");
    for (x, y, start) in [
        (&a, &a, TraceStart::Reset),
        (&a, &b, TraceStart::Arbitrary),
        (&c, &c, TraceStart::Reset),
    ] {
        assert!(check_trace(x, y, start, 4, Limits::default()).is_err());
    }
}

#[test]
fn one_hot_base_step_and_bounded_trace() {
    use passes::sequential::{prove_one_hot, recode_one_hot, DEFAULT_DEPTH};
    let n = build(include_str!("../../../examples/fsm.sv"));
    let (hot, proof) = recode_one_hot(&n, Limits::default()).unwrap();
    assert_eq!(proof.binary.reset_code, 1);
    assert_eq!(proof.one_hot.len(), 4);
    println!("induction {:?}", proof.induction);
    assert!(matches!(
        check_trace(
            &n,
            &hot,
            TraceStart::Reset,
            DEFAULT_DEPTH,
            Limits::default()
        )
        .unwrap(),
        TraceResult::EquivalentThrough { depth: 16, .. }
    ));
    let mut broken = hot.clone();
    let ff = broken
        .module
        .cells
        .iter_mut()
        .find(|c| matches!(c.kind, Dff { .. }))
        .unwrap();
    if let Dff { reset: Some(r), .. } = &mut ff.kind {
        r.value = !r.value;
    }
    assert!(prove_one_hot(&n, &broken, Limits::default())
        .unwrap_err()
        .message
        .contains("reset"));
    let mut wrong = hot;
    wrong.module.ports.last_mut().unwrap().bits[0] = proof.one_hot[0];
    assert!(prove_one_hot(&n, &wrong, Limits::default())
        .unwrap_err()
        .message
        .contains("counterexample"));
}

#[test]
fn all_codes_and_illegal_hot_words() {
    use ir::AigSource;
    use passes::{aig, sequential::recode_one_hot};
    let n = build(include_str!("../../../examples/fsm.sv"));
    let (hot, _) = recode_one_hot(&n, Limits::default()).unwrap();
    let graph = aig(&hot).unwrap().0;
    for state in 0u32..16 {
        let mut bits = state;
        let assignment = graph
            .inputs
            .iter()
            .map(|p| match p.source {
                AigSource::Port(_) => true,
                AigSource::Q(_) => {
                    let q = bits & 1 != 0;
                    bits >>= 1;
                    q
                }
            })
            .collect::<Vec<_>>();
        let result = passes::aig::simulate(&graph, &assignment).unwrap();
        let expected = if state.is_power_of_two() {
            state.trailing_zeros()
        } else {
            0
        };
        assert_eq!(u32::from(result[0]) + 2 * u32::from(result[1]), expected);
    }
}

#[test]
fn recode_up_to_sixteen_states_and_reject_wider_or_feed_forward() {
    use passes::sequential::recode_one_hot;
    for width in [1, 2, 3, 4, 5] {
        let text = format!(
            "module m(input clk,r,output logic [{}:0] q);
            always_ff @(negedge clk) if(r) q<=0; else q<=q+1'b1; endmodule",
            width - 1
        );
        let n = build(&text);
        let result = recode_one_hot(&n, Limits::default());
        if width == 5 {
            assert!(result.is_err());
        } else {
            let (_, proof) = result.unwrap();
            assert_eq!(proof.one_hot.len(), 1 << width);
        }
    }
    let n=build("module m(input clk,r,d, output logic q); always_ff @(posedge clk) if(r) q<=0;else q<=d; endmodule");
    assert!(recode_one_hot(&n, Limits::default()).is_err());
}

#[test]
#[ignore = "requires iverilog and vvp"]
fn icarus_replays_the_sat_trace() {
    use std::{fmt::Write, fs, process::Command};
    let rtl = |name: &str, d: &str| {
        format!(
            "module {name}(input clk,r,x,output logic [1:0] q);
        always_ff @(posedge clk) if(r) q<=0;else q<={{q[0],{d}}}; endmodule"
        )
    };
    let left = rtl("lhs", "x");
    let right = rtl("rhs", "x & !q[0]");
    let TraceResult::Different(trace) = check_trace(
        &build(&left),
        &build(&right),
        TraceStart::Reset,
        2,
        Limits::default(),
    )
    .unwrap() else {
        panic!()
    };
    let mut tb = format!(
        "{left}\n{right}\nmodule tb;
        reg clk,r,x; wire [1:0] a,b;
        lhs u(clk,r,x,a); rhs v(clk,r,x,b);
        initial begin clk=0;r=1;x=0;#1 clk=1;#1 clk=0;#1;"
    );
    for (i, frame) in trace.frames.iter().enumerate() {
        writeln!(tb, "r={};x={};#1;", u8::from(frame[0]), u8::from(frame[1])).unwrap();
        for after in [false, true] {
            if after {
                tb.push_str("clk=1; #1;");
            }
            if (i, after) == (trace.first_difference, trace.after_edge) {
                tb.push_str("if(a===b) $fatal(1); $display(\"PASS: SAT witness\"); $finish;");
            } else {
                tb.push_str("if(a!==b) $fatal(1);");
            }
        }
        tb.push_str("clk=0;#1;");
    }
    tb.push_str("end endmodule");
    let dir = std::env::temp_dir().join(format!("seq-replay-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("tb.sv"), tb).unwrap();
    assert!(Command::new("iverilog")
        .current_dir(&dir)
        .args(["-g2012", "-o", "sim", "tb.sv"])
        .status()
        .unwrap()
        .success());
    let run = Command::new("vvp")
        .current_dir(&dir)
        .args(["-N", "sim"])
        .output()
        .unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert!(
        run.status.success() && run.stdout.starts_with(b"PASS: SAT witness"),
        "{run:?}"
    );
}

#[test]
fn state_projection_crosses_data_enable_and_reset_but_drops_closed_cycles() {
    use ir::{BitBuilder, BitReset, Direction::*, Edge::*, Polarity, ResetKind};
    use passes::sequential::{prune_state, require_state_projection};
    let mut b = BitBuilder::new("bank");
    let [clk, d, q, stage, en, rst, a, z] = ["clk", "d", "q", "stage", "en", "rst", "a", "z"]
        .map(|name| b.add_bit(name, None).unwrap());
    b.add_port("clk", Input, vec![clk]);
    b.add_port("__omitted_state", Input, vec![d]);
    b.add_port("out", Output, vec![q, q]);
    let reset = BitReset {
        kind: ResetKind::Sync,
        active: Polarity::Low,
        rst,
        value: true,
    };
    b.add_cell(
        Dff {
            q,
            d: stage,
            clk,
            clk_edge: Posedge,
            en: Some(en),
            reset: Some(reset),
        },
        None,
    )
    .unwrap();
    for (q, d) in [(a, z), (stage, d), (z, a), (en, d), (rst, d)] {
        b.add_cell(
            Dff {
                q,
                d,
                clk,
                clk_edge: Negedge,
                en: None,
                reset: None,
            },
            None,
        )
        .unwrap();
    }
    let original = b.finish().unwrap();
    let limits = Limits::default();
    let (kept, removed, proof) = prune_state(&original, limits).unwrap().unwrap();
    assert_eq!(removed, 2);
    assert_eq!(proof.sources, 8);
    assert_eq!(kept.module.ports, original.module.ports);
    assert_eq!(kept.module.cells.len(), 4);
    assert!(prune_state(&kept, limits).unwrap().is_none());
    assert!(passes::require_equivalent(&original, &kept, limits).is_err());
    assert_eq!(
        prune_state(
            &original,
            Limits {
                max_decisions: 0,
                ..limits
            }
        )
        .unwrap_err()
        .code,
        "E_LIMIT"
    );
    // Keep the candidate fixed while reconnecting the omitted state to
    // each retained function in the reference. Output-only checks would
    // miss all three errors until a later clock edge.
    for pin in ["data", "enable", "reset", "edge", "output"] {
        let mut faulty = original.clone();
        let Dff {
            d,
            en,
            reset,
            clk_edge,
            ..
        } = &mut faulty.module.cells[0].kind
        else {
            unreachable!()
        };
        match pin {
            "data" => *d = a,
            "enable" => *en = Some(a),
            "reset" => reset.as_mut().unwrap().rst = a,
            "edge" => *clk_edge = Negedge,
            "output" => faulty.module.ports[2].bits[0] = a,
            _ => unreachable!(),
        }
        let err = require_state_projection(&faulty, &kept, limits).unwrap_err();
        assert_eq!(err.code, "E_EQUIV", "{pin}");
        if pin != "edge" {
            assert!(err.message.contains("counterexample"), "{pin}: {err}");
        }
    }
}

#[test]
fn state_projection_handles_an_empty_bank_and_live_async_state() {
    use passes::sequential::{prune_state, require_state_projection};
    for output in ["d", "live"] {
        let original = build(&format!(
            "module m(input clk,r,d,output y);
            logic live,unused;
            always_ff @(posedge clk or negedge r)
              if (!r) begin live<=0; unused<=1; end
              else begin live<=d; unused<=!unused; end
            assign y={output}; endmodule"
        ));
        let limits = Limits::default();
        let (mut net, count, _) = prune_state(&original, limits).unwrap().unwrap();
        assert_eq!(count, if output == "d" { 2 } else { 1 });
        require_state_projection(&original, &net, limits).unwrap();
        if output == "live" {
            for c in &mut net.module.cells {
                if let Dff { reset: Some(r), .. } = &mut c.kind {
                    r.value = !r.value;
                }
            }
            assert_eq!(
                require_state_projection(&original, &net, limits)
                    .unwrap_err()
                    .code,
                "E_EQUIV"
            );
        }
    }
}

#[test]
fn guarded_feedback_preserves_shared_mux_and_reset_priority() {
    use passes::sequential::extract_enables;
    for gate in ["g & h", "h & g", "g | h", "h | g"] {
        for data in ["s?d:q", "s?q:d"] {
            for (edge, reset) in [
                ("posedge clk", ""),
                ("negedge clk", "if(r) q<=1; else"),
                ("posedge clk or negedge r", "if(!r) q<=0; else"),
            ] {
                let n = build(&format!(
                    "module m(input clk,r,g,s,d,output logic q,output tap);
                    wire h; assign h={data}; assign tap=h;
                    always_ff @({edge}) {reset} q<={gate}; endmodule"
                ));
                let limits = Limits::default();
                assert_eq!(normalize_ff(&n, limits).unwrap().1, 0);
                let (mut next, count, _) = extract_enables(&n, limits, true).unwrap();
                assert_eq!(count, 1);
                assert_eq!(extract_enables(&next, limits, true).unwrap().1, 0);
                // Remove the forcing term from the enable. A hold on a
                // forced cycle must now produce a replayable counterexample.
                let en = next
                    .module
                    .cells
                    .iter()
                    .find_map(|c| match c.kind {
                        Dff { en, .. } => en,
                        _ => None,
                    })
                    .unwrap();
                for cell in &mut next.module.cells {
                    if let ir::BitCellKind::Or2 { a, y, .. } = cell.kind {
                        if y == en {
                            cell.kind = ir::BitCellKind::Buf { a, y };
                        }
                    }
                }
                assert_eq!(
                    require_same_transition(&n, &next, limits).unwrap_err().code,
                    "E_EQUIV"
                );
            }
        }
    }
}
