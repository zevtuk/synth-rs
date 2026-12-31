use ir::{Aig, BitCellKind, BitNetlist, CellId, Direction, InstanceId, MappedNetlist, Polarity};
use passes::{
    aig, bitblast, equiv::sat::Limits, techmap, techmap::require_mapped_equivalent, ProofStatus,
};
use techlib::{parse_liberty, validate_mapped, TechLibrary};

fn library() -> TechLibrary {
    parse_liberty(
        "edu",
        include_str!("../../../examples/techlib/educational.lib"),
    )
    .unwrap()
}

fn build(text: &str) -> (BitNetlist, Aig) {
    let ast = sv_frontend::parse_file("design.sv", text).unwrap();
    let word = elaborate::elaborate(&ast).unwrap();
    let bits = bitblast(&word).unwrap().0;
    let g = aig(&bits).unwrap().0;
    (bits, g)
}

const CONTROLS: &str = include_str!("../../../examples/controls.sv");

#[test]
fn map_controls_and_restore_full_boundary() {
    let lib = library();
    let (bits, g) = build(CONTROLS);
    let (mut net, s) = techmap(&bits, &g, &lib).unwrap();
    println!("controls {s:?}");
    assert_eq!((net.clone(), s.clone()), techmap(&bits, &g, &lib).unwrap());
    assert_eq!(s.registers, 7);
    assert_eq!(s.proof, ProofStatus::Equivalent);
    assert_eq!(s.proof_stats.observables, 23);
    assert_eq!(s.proof_stats.sources, 12);
    assert_eq!(s.area, validate_mapped(&net, &lib).unwrap().area);
    assert_eq!(s.instances, net.module.instances.len());
    for (lhs, rhs) in bits.module.ports.iter().zip(&net.module.ports) {
        assert_eq!(
            (&lhs.name, lhs.direction, lhs.bits.len()),
            (&rhs.name, rhs.direction, rhs.bits.len())
        );
    }
    let pin = |name: &str| {
        net.module
            .ports
            .iter()
            .find(|p| p.name == name)
            .unwrap()
            .bits[0]
    };
    for inst in &net.module.instances {
        if let Some(ff) = &lib.cell(&inst.cell).unwrap().ff {
            assert_eq!(inst.pins[&ff.clock_pin], pin("clk"));
            if let Some(en) = &ff.enable {
                assert_eq!(en.active, Polarity::Low);
                assert_eq!(inst.pins[&en.pin], pin("hold"));
            }
        }
    }
    for (name, count) in [
        ("DFFN", 1),
        ("DFFEH_CLR", 1),
        ("DFFEH_SET", 2),
        ("SDFFRN", 1),
        ("SDFFSN", 2),
    ] {
        assert_eq!(
            net.module
                .instances
                .iter()
                .filter(|i| i.cell == name)
                .count(),
            count
        );
    }
    net.module.instances.reverse();
    net.module.bits.reverse();
    require_mapped_equivalent(&bits, &net, &lib, Limits::default()).unwrap();
}

#[test]
fn verified_after_aig_optimization_and_grouped_output_aliasing() {
    let lib = library();
    let (bits, g) = build(include_str!("../../../examples/aig_bench.sv"));
    let b = passes::aig::balance(&g).unwrap().0;
    let r = passes::aig::rewrite(&b).unwrap().0;
    let swept = passes::aig::sweep(&r).unwrap().0;
    let (net, s) = techmap(&bits, &swept, &lib).unwrap();
    println!("aig_bench {s:?}");
    assert_eq!(s.registers, 0);
    assert_eq!(s.proof_stats.observables, 10);
    let p = &net.module.ports;
    assert_eq!(p[p.len() - 2].bits, p.last().unwrap().bits);
    let e = require_mapped_equivalent(
        &bits,
        &net,
        &lib,
        Limits {
            max_decisions: 0,
            ..Limits::default()
        },
    )
    .unwrap_err();
    assert_eq!(e.code, "E_LIMIT");
}

fn reject(bits: &BitNetlist, net: &MappedNetlist, lib: &TechLibrary, reason: &str) {
    validate_mapped(net, lib).unwrap();
    let e = require_mapped_equivalent(bits, net, lib, Limits::default()).unwrap_err();
    assert_eq!(e.code, "E_EQUIV", "{e}");
    assert!(e.message.contains(reason), "{e}");
}

#[test]
fn sat_replays_wrong_data_enable_reset_and_output_order() {
    let lib = library();
    let (bits, g) = build(CONTROLS);
    let (net, _) = techmap(&bits, &g, &lib).unwrap();
    for pin in ["D", "H", "R"] {
        let mut bad = net.clone();
        let other = bad
            .module
            .ports
            .iter()
            .find(|p| p.name == "d")
            .unwrap()
            .bits[0];
        let inst = bad
            .module
            .instances
            .iter_mut()
            .find(|i| i.cell == "DFFEH_CLR")
            .unwrap();
        inst.pins.insert(pin.into(), other);
        reject(&bits, &bad, &lib, "SAT counterexample");
    }
    let mut bad = net.clone();
    bad.module
        .ports
        .iter_mut()
        .find(|p| p.name == "count")
        .unwrap()
        .bits
        .reverse();
    reject(&bits, &bad, &lib, "SAT counterexample");
    let mut wrong = lib.clone();
    wrong
        .cells
        .iter_mut()
        .find(|c| c.name == "DFFEH_SET")
        .unwrap()
        .ff
        .as_mut()
        .unwrap()
        .enable
        .as_mut()
        .unwrap()
        .active = Polarity::High;
    reject(&bits, &net, &wrong, "SAT counterexample");
}

#[test]
fn reject_changed_clock_state_identity_and_reset_metadata() {
    let lib = library();
    let (bits, g) = build(CONTROLS);
    let (net, _) = techmap(&bits, &g, &lib).unwrap();
    for (idx, msg) in [
        (0, "clock source or edge"),
        (1, "clock source or edge"),
        (2, "reset kind"),
        (3, "missing DFF"),
    ] {
        let mut bad = net.clone();
        let other = bad
            .module
            .ports
            .iter()
            .find(|p| p.name == "d")
            .unwrap()
            .bits[0];
        let cell = if idx == 2 { "DFFEH_CLR" } else { "DFFN" };
        let inst = bad
            .module
            .instances
            .iter_mut()
            .find(|i| i.cell == cell)
            .unwrap();
        match idx {
            0 => {
                inst.pins.insert("CK".into(), other);
            }
            1 => inst.cell = "DFF".into(),
            2 => inst.cell = "DFFEH_SET".into(),
            _ => inst.id = InstanceId(9999),
        }
        reject(&bits, &bad, &lib, msg);
    }
    let mut renamed = net.clone();
    renamed.module.ports[0].name = "wrong".into();
    reject(&bits, &renamed, &lib, "port 0");
}

#[test]
fn reject_incompatible_library_and_mismatched_graph() {
    let (bits, g) = build(CONTROLS);
    let lib = library();
    for missing in ["DFFN", "SDFFRN", "DFFEH_CLR", "DFFEH_SET"] {
        let mut reduced = lib.clone();
        reduced.cells.retain(|c| c.name != missing);
        let e = techmap(&bits, &g, &reduced).unwrap_err();
        assert_eq!(e.code, "E_MAP");
        assert!(e.message.contains("DFF"));
    }
    let mut bad = g.clone();
    bad.outputs[0].literal.neg ^= true;
    let e = techmap(&bits, &bad, &lib).unwrap_err();
    assert_eq!(e.code, "E_EQUIV");
    assert!(e.message.contains("counterexample"));
    let mut bad = g.clone();
    bad.dffs[0].clk = ir::BitId(99999);
    assert_eq!(techmap(&bits, &bad, &lib).unwrap_err().code, "E_MAP");
}

#[test]
fn sparse_register_identity_and_clock_as_data() {
    let lib = library();
    let (mut bits,_)=build("module m(input clk,d,output logic q,output y); always_ff @(posedge clk) q<=d; assign y=clk ^ q; endmodule");
    let ff = bits
        .module
        .cells
        .iter_mut()
        .find(|c| matches!(c.kind, BitCellKind::Dff { .. }))
        .unwrap();
    ff.id = CellId(1001);
    let g = aig(&bits).unwrap().0;
    let (mapped, _) = techmap(&bits, &g, &lib).unwrap();
    let ff = mapped
        .module
        .instances
        .iter()
        .find(|i| i.id == InstanceId(1001))
        .unwrap();
    assert_eq!(ff.cell, "DFF");
    assert_eq!(ff.pins["CK"], mapped.module.ports[0].bits[0]);
    assert_eq!(mapped.module.ports[0].direction, Direction::Input);
}

#[test]
fn enable_selection_charges_inversion_and_ignores_undrivable_candidates() {
    let (bits, g) = build(
        "module m(input clk,d,en,output logic q); always_ff @(posedge clk) if(en) q<=d; endmodule",
    );
    let mut lib = library();
    let mut low = lib.cell("DFFE").unwrap().clone();
    low.name = "LOW".into();
    low.ff.as_mut().unwrap().enable.as_mut().unwrap().active = Polarity::Low;
    low.area -= 0.25;
    lib.cells.push(low);
    let (high, stats) = techmap(&bits, &g, &lib).unwrap();
    assert_eq!(stats.instances, 1);
    assert_eq!(high.module.instances[0].cell, "DFFE");
    lib.cells.last_mut().unwrap().area -= 1.;
    let (low, stats) = techmap(&bits, &g, &lib).unwrap();
    assert_eq!(stats.instances, 2);
    assert_eq!(low.module.instances[0].cell, "INV");
    assert_eq!(low.module.instances[1].cell, "LOW");
    assert_eq!(
        low.module.instances[0].pins["Y"],
        low.module.instances[1].pins["EN"]
    );
    lib.cells.retain(|c| c.name != "INV");
    let (high, _) = techmap(&bits, &g, &lib).unwrap();
    assert_eq!(high.module.instances[0].cell, "DFFE");
    lib.cells.retain(|c| c.name != "DFFE");
    assert_eq!(techmap(&bits, &g, &lib).unwrap_err().code, "E_MAP");
}

#[test]
fn reset_kind_polarity_and_enable_presence_are_exact() {
    let (bits, g) = build(CONTROLS);
    let (net, _) = techmap(&bits, &g, &library()).unwrap();
    for change in 0..2 {
        let mut lib = library();
        let rst = lib
            .cells
            .iter_mut()
            .find(|c| c.name == "DFFEH_CLR")
            .unwrap()
            .ff
            .as_mut()
            .unwrap()
            .reset
            .as_mut()
            .unwrap();
        if change == 0 {
            rst.kind = ir::ResetKind::Sync;
        } else {
            rst.active = Polarity::Low;
        }
        assert_eq!(techmap(&bits, &g, &lib).unwrap_err().code, "E_MAP");
        reject(&bits, &net, &lib, "reset kind");
    }
    let src = include_str!("../../elaborate/tests/fixtures/bank.sv");
    let ast = sv_frontend::parse_file("bank.sv", src).unwrap();
    let word = elaborate::elaborate_top(&ast, "bank").unwrap();
    let bank = bitblast(&word).unwrap().0;
    let graph = aig(&bank).unwrap().0;
    // The educational cells lack the enabled, active-low asynchronous reset family.
    let err = techmap(&bank, &graph, &library()).unwrap_err();
    assert_eq!(err.code, "E_MAP");
    assert!(err.message.contains("no compatible"), "{err}");
}

#[test]
fn final_proof_budget_failure_is_atomic() {
    let (bits, g) = build(CONTROLS);
    let lib = library();
    let (_, s) = techmap(&bits, &g, &lib).unwrap();
    let budget = s.cover_proof.search.decisions;
    assert!(s.proof_stats.search.decisions > budget);
    let limits = Limits {
        max_decisions: budget,
        ..Limits::default()
    };
    let e = passes::TechMapPass::default()
        .run_with_limits(&bits, &g, &lib, limits)
        .unwrap_err();
    assert_eq!(e.code, "E_LIMIT");
    assert!(e.message.contains("techmap verification"), "{e}");
}

#[test]
fn proof_uses_actual_library_tables_and_pin_order() {
    let (bits, g) = build("module m(input a,b,s,output y); assign y=s?b:a; endmodule");
    let mut lib = library();
    let (mut net, _) = techmap(&bits, &g, &lib).unwrap();
    assert_eq!(net.module.instances[0].cell, "MUX2");
    let pins = &mut net.module.instances[0].pins;
    let (a, b) = (pins["A"], pins["B"]);
    pins.insert("A".into(), b);
    pins.insert("B".into(), a);
    reject(&bits, &net, &lib, "SAT counterexample");
    let (net, _) = techmap(&bits, &g, &lib).unwrap();
    let mux = lib.cells.iter_mut().find(|c| c.name == "MUX2").unwrap();
    mux.output_pins[0].function = Some("00000000".into());
    reject(&bits, &net, &lib, "SAT counterexample");
}

#[test]
fn independent_clocks_and_extra_combinational_ff_output() {
    let (bits, g) = build(
        "module m(input a,b,d,output logic q,r);
        always_ff @(posedge a) q<=d;
        always_ff @(posedge b) r<=q;
        endmodule",
    );
    let mut lib = library();
    let ff = lib.cells.iter_mut().find(|c| c.name == "DFF").unwrap();
    ff.output_pins.push(techlib::OutputPinModel {
        name: "Y".into(),
        function: Some("0011".into()),
    });
    let (mut net, s) = techmap(&bits, &g, &lib).unwrap();
    assert_eq!(s.registers, 2);
    assert_eq!(s.instances, 2);
    assert!(net
        .module
        .instances
        .iter()
        .all(|i| i.pins.contains_key("Y")));
    let clk = net.module.instances[0].pins["CK"];
    net.module.instances[1].pins.insert("CK".into(), clk);
    reject(&bits, &net, &lib, "clock source or edge");
}

#[test]
fn timed_mapping_binds_sdc_without_changing_connectivity() {
    use techlib::{build_timing_graph, graph::Driver, parse_sdc};
    let (bits, g) = build(include_str!("../../../examples/timing.sv"));
    let lib = parse_liberty(
        "timed.lib",
        include_str!("../../../examples/techlib/timed.lib"),
    )
    .unwrap();
    let (net, stats) = techmap(&bits, &g, &lib).unwrap();
    let before = net.clone();
    let sdc = parse_sdc(
        "timing.sdc",
        include_str!("../../../examples/timing.sdc"),
        &net,
    )
    .unwrap();
    let graph = build_timing_graph(&net, &lib, &sdc).unwrap();
    assert_eq!(net, before);
    assert_eq!(stats.proof, ProofStatus::Equivalent);
    assert_eq!(stats.area, graph.area);
    assert_eq!(graph.area, 6.);
    let node = |name: &str| {
        &graph.nodes[&net
            .module
            .ports
            .iter()
            .find(|p| p.name == name)
            .unwrap()
            .bits[0]]
    };
    let q = node("q");
    assert!((q.load_pf - 0.05).abs() < 1e-12);
    let Driver::Launch { clock_to_q_ns, .. } = q.driver else {
        panic!()
    };
    assert!((clock_to_q_ns - 0.12).abs() < 1e-12);
    let Driver::Logic { fanin, .. } = &node("y").driver else {
        panic!()
    };
    assert_eq!(fanin.len(), 1);
    assert!((fanin[0].delay_ns - 0.07).abs() < 1e-12);
    assert_eq!(node("y").outputs[0].delay_ns, Some(0.20));
}

#[test]
fn shared_arithmetic_recovers_area_at_fixed_depth() {
    let (bits, g) = build(
        "module m(input clk,e,input [3:0] a,b,c,output logic [3:0] q);
        always_ff @(posedge clk) q<=(a+b)+(b&c); endmodule",
    );
    let lib = library();
    let (net, s) = techmap(&bits, &g, &lib).unwrap();
    assert!(s.pruned);
    assert_eq!(s.before_recovery, Some((61.25, 8)));
    let measured = validate_mapped(&net, &lib).unwrap();
    assert_eq!((measured.area, measured.depth), (60.25, 8));
    assert_eq!((s.area, s.depth), (measured.area, measured.depth));
    require_mapped_equivalent(&bits, &net, &lib, Limits::default()).unwrap();
    assert_eq!((net, s), techmap(&bits, &g, &lib).unwrap());
}

#[test]
fn optional_cut_proof_exhaustion_retains_verified_baseline() {
    let (bits, g) = build(
        "module m(input clk,e,input [3:0] a,b,c,output logic [3:0] q);
        always_ff @(posedge clk) q<=((q|q)|(c-q)); endmodule",
    );
    let lib = library();
    let (_, winner) = techmap(&bits, &g, &lib).unwrap();
    assert_eq!(winner.before_recovery, Some((40.25, 7)));
    assert_eq!(winner.area, 40.);
    // One fewer conflict than the recovered cover needs still permits
    // both proofs for the original implementation.
    let limits = Limits {
        max_conflicts: winner.cover_proof.search.conflicts - 1,
        ..Limits::default()
    };
    let (net, s) = passes::TechMapPass::default()
        .run_with_limits(&bits, &g, &lib, limits)
        .unwrap();
    assert_eq!(s.before_recovery, None);
    assert_eq!((s.area, s.depth), (40.25, 7));
    require_mapped_equivalent(&bits, &net, &lib, limits).unwrap();
}

#[test]
fn reduced_mapped_query_replays_a_wrong_register_pin() {
    let lib = library();
    let (mut bits, g) = build(CONTROLS);
    let (mut net, _) = techmap(&bits, &g, &lib).unwrap();
    // Reach the production reduction threshold without requiring a
    // large library fixture. The extra buffers leave every root intact.
    let input = bits
        .module
        .ports
        .iter()
        .find(|p| p.direction == Direction::Input)
        .unwrap()
        .bits[0];
    let mut next = bits.module.cells.iter().map(|c| c.id.0).max().unwrap() + 1;
    while bits.module.bits.len() < 65_536 {
        let y = ir::BitId(bits.module.bits.len() as u32);
        bits.module.bits.push(ir::Bit {
            id: y,
            name: "unused".into(),
            span: None,
            origin: None,
        });
        bits.module.cells.push(ir::BitCell {
            id: CellId(next),
            kind: BitCellKind::Buf { a: input, y },
            span: None,
            origin: None,
        });
        next += 1;
    }
    let proof = require_mapped_equivalent(&bits, &net, &lib, Limits::default()).unwrap();
    assert!(proof.partitions > 65_536 && proof.reused > 0);
    assert_eq!((proof.sources, proof.observables), (12, 23));
    let other = net
        .module
        .ports
        .iter()
        .find(|p| p.name == "d")
        .unwrap()
        .bits[0];
    let ff = net
        .module
        .instances
        .iter_mut()
        .find(|i| i.cell == "DFFEH_CLR")
        .unwrap();
    ff.pins.insert("H".into(), other);
    reject(&bits, &net, &lib, "SAT counterexample");
}
