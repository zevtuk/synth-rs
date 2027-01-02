use ir::{Bit, BitId, Direction::*, Edge, Instance, InstanceId, MappedNetlist, MappedPort};
use techlib::{build_timing_graph, graph::Driver, parse_liberty, parse_sdc, TechLibrary};

const LIB: &str = include_str!("../../../examples/techlib/timed.lib");
const SDC: &str = r#"# Whole ports, including aliases
create_clock -waveform {0.1 1.2} -period 2 -name core [get_ports {clk}]
set_input_delay 0 -clock [get_clocks core] [get_ports data]
set_output_delay -clock core 0.2 out; set_load 3e-2 out # per output bit
set_load 0.02 alias
"#;
fn lib() -> TechLibrary {
    parse_liberty("timed.lib", LIB).unwrap()
}

fn design() -> MappedNetlist {
    let mut n = MappedNetlist {
        library: "timed".into(),
        ..Default::default()
    };
    let m = &mut n.module;
    m.name = "m".into();
    m.bits = (0..7)
        .map(|i| Bit {
            id: BitId(i),
            name: format!("w{i}"),
            span: None,
            origin: None,
        })
        .collect();
    let port = |name: &str, direction, ids: &[u32]| MappedPort {
        name: name.into(),
        direction,
        bits: ids.iter().copied().map(BitId).collect(),
    };
    m.ports = vec![
        port("clk", Input, &[0]),
        port("data", Input, &[1, 2]),
        port("out", Output, &[3, 5]),
        port("alias", Output, &[3]),
        port("tap", Output, &[2]),
    ];
    let inst = |i, name: &str, pins: &[(&str, u32)]| Instance {
        id: InstanceId(i),
        cell: name.into(),
        pins: pins.iter().map(|&(p, id)| (p.into(), BitId(id))).collect(),
        span: None,
        origin: None,
    };
    // Q drives two pins on one NAND, then an inverter feeds D.
    m.instances = vec![
        inst(9, "DFF", &[("CK", 0), ("D", 5), ("Q", 3)]),
        inst(2, "INV", &[("A", 4), ("Y", 5)]),
        inst(4, "NAND2", &[("A", 3), ("B", 3), ("Y", 4)]),
        inst(1, "TIE0", &[("Y", 6)]),
    ];
    n
}
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-12, "{a} vs {b}");
}

#[test]
fn normalized_constraints_and_defaults() {
    let n = design();
    let c = parse_sdc("test", SDC, &n).unwrap();
    assert_eq!(c.clock.name, "core");
    assert_eq!(c.clock.waveform_ns, [0.1, 1.2]);
    assert_eq!(c.input_delays_ns["data"], 0.);
    assert_eq!(c.output_delays_ns["out"], 0.2);
    assert_eq!(c.loads_pf["out"], 0.03);
    let c = parse_sdc("test", "create_clock -period 5 clk", &n).unwrap();
    assert_eq!(c.clock.name, "clk");
    assert_eq!(c.clock.waveform_ns, [0., 2.5]);
    assert!(c.input_delays_ns.is_empty() && c.output_delays_ns.is_empty() && c.loads_pf.is_empty());
}

#[test]
fn malformed_unsupported_and_conflicting_constraints() {
    let n = design();
    for bad in [
        "",
        "create_clock clk",
        "create_clock -period 0 clk",
        "create_clock -period inf clk",
        "create_clock -period 2 -period 1 clk",
        "create_clock -period 2 -waveform {0 0} clk",
        "create_clock -period 2 -waveform {0 3} clk",
        "create_clock -period 2 -waveform {-1 1} clk",
        "create_clock -period 2 -waveform {1} clk",
        "create_clock -period 2 data",
        "create_clock -period 2 out",
        "create_clock -period 2 missing",
        "set_input_delay -clock core 1 data",
    ] {
        assert_eq!(
            parse_sdc("test", bad, &n).unwrap_err().code,
            "E_SDC",
            "{bad}"
        );
    }
    for bad in [
        "create_clock -period 3 clk",
        "set_false_path -to out",
        "set_multicycle_path 2 out",
        "create_generated_clock -source clk out",
        "set_input_delay -clock core -min 1 data",
        "set_input_delay -clock x 0 data",
        "set_input_delay -clock core 1 clk",
        "set_input_delay -clock core 1 data",
        "set_output_delay -clock core 1 out",
        "set_output_delay -clock core 1 data",
        "set_output_delay -clock core NaN alias",
        "set_load 1 out",
        "set_load 0 clk",
        "set_load -1 tap",
        "set_load 1e999 tap",
        "set_load 1 [get_ports *]",
        "set_load 1 [get_ports out tap]",
        "set_load 1 [get_ports alias",
        "set_load 1 [get_ports tap]junk",
        "set_load 1 missing",
        "set_load 1 [get_clocks tap]",
        "set_load 1 $p",
        "set_load 1 out[0]",
    ] {
        let src = format!("{SDC}  {bad}");
        let err = parse_sdc("bad.sdc", &src, &n).unwrap_err();
        assert_eq!(err.code, "E_SDC");
        let span = err.span.unwrap();
        assert_eq!((span.line, span.column), (6, 3));
        assert_eq!(&src[span.start as usize..span.end as usize], bad);
    }
}

#[test]
fn feedback_load_aliases_and_separate_setup_endpoints() {
    let mut n = design();
    let c = parse_sdc("test", SDC, &n).unwrap();
    let g = build_timing_graph(&n, &lib(), &c).unwrap();
    let node = |i| &g.nodes[&BitId(i)];
    assert_eq!(g.nodes.len(), 7);
    assert_eq!(g.clock_bit, BitId(0));
    near(node(0).load_pf, 0.04);
    for i in [1, 2] {
        let Driver::Input(p) = &node(i).driver else {
            panic!()
        };
        assert_eq!(p.delay_ns, Some(0.));
        assert_eq!(p.index, i as usize - 1);
    }
    assert_eq!(node(2).outputs[0].delay_ns, None);
    assert_eq!(node(3).outputs.len(), 2);
    assert_eq!(node(3).sinks.len(), 2);
    near(node(3).load_pf, 0.10); // A + B + out[0] + alias
    let Driver::Launch {
        edge: Edge::Posedge,
        clock_to_q_ns,
        ..
    } = node(3).driver
    else {
        panic!()
    };
    near(clock_to_q_ns, 0.15);
    let Driver::Logic { fanin, .. } = &node(4).driver else {
        panic!()
    };
    assert_eq!(fanin.len(), 2);
    near(node(4).load_pf, 0.01);
    near(fanin[0].delay_ns, 0.066);
    near(fanin[1].delay_ns, 0.086);
    near(node(5).load_pf, 0.05);
    assert_eq!(node(5).checks.len(), 1);
    assert_eq!(node(5).checks[0].pin, "D");
    near(node(5).checks[0].setup_ns, 0.06);
    assert!(matches!(&node(6).driver,Driver::Logic{fanin,..} if fanin.is_empty()));
    assert!(
        g.combinational_order.iter().position(|b| b.0 == 4).unwrap()
            < g.combinational_order.iter().position(|b| b.0 == 5).unwrap()
    );
    n.module.instances.reverse();
    assert_eq!(build_timing_graph(&n, &lib(), &c).unwrap(), g);
}

#[test]
fn rebuild_revalidates_clock_graph_and_load_domain() {
    let mut n = design();
    let c = parse_sdc("test", SDC, &n).unwrap();
    let mut bad = c.clone();
    bad.loads_pf.insert("alias".into(), f64::NAN);
    assert_eq!(
        build_timing_graph(&n, &lib(), &bad).unwrap_err().code,
        "E_SDC"
    );
    bad.loads_pf.insert("alias".into(), 0.4);
    let err = build_timing_graph(&n, &lib(), &bad).unwrap_err();
    assert_eq!(err.code, "E_LIB");
    assert!(err.message.contains("DFF CK to Q"));
    let mut area = lib();
    for cell in &mut area.cells {
        cell.timing = None;
    }
    assert_eq!(build_timing_graph(&n, &area, &c).unwrap_err().code, "E_LIB");
    n.module.instances[0].pins.insert("CK".into(), BitId(1));
    assert_eq!(
        build_timing_graph(&n, &lib(), &c).unwrap_err().code,
        "E_SDC"
    );
    n.module.instances[0].pins.insert("CK".into(), BitId(0));
    n.module.instances[1].pins.insert("A".into(), BitId(5));
    assert_eq!(
        build_timing_graph(&n, &lib(), &c).unwrap_err().code,
        "E_MAP"
    );
}

#[test]
fn falling_edge_and_direct_paths_preserve_missing_delays() {
    let mut n = design();
    let timed = LIB
        .replace("clocked_on : \"CK\"", "clocked_on : \"!CK\"")
        .replace("setup_rising", "setup_falling")
        .replace("rising_edge", "falling_edge");
    let library = parse_liberty("falling.lib", &timed).unwrap();
    // D comes directly from the same input bit exposed by tap.
    n.module.instances[0].pins.insert("D".into(), BitId(2));
    let c = parse_sdc(
        "test",
        "create_clock -period 2 clk; set_load 0.05 tap; set_output_delay -clock clk 0 tap",
        &n,
    )
    .unwrap();
    let g = build_timing_graph(&n, &library, &c).unwrap();
    let tap = &g.nodes[&BitId(2)];
    near(tap.load_pf, 0.07);
    assert!(matches!(&tap.driver,Driver::Input(p) if p.delay_ns.is_none()));
    assert_eq!(tap.outputs[0].delay_ns, Some(0.));
    assert_eq!(tap.checks[0].edge, Edge::Negedge);
    assert!(matches!(
        g.nodes[&BitId(3)].driver,
        Driver::Launch {
            edge: Edge::Negedge,
            ..
        }
    ));
}

#[test]
fn repeated_bits_each_load_the_net_and_overflow_is_rejected() {
    let mut n = design();
    n.module.ports[2].bits[1] = BitId(3);
    let mut c = parse_sdc("test", SDC, &n).unwrap();
    let g = build_timing_graph(&n, &lib(), &c).unwrap();
    near(g.nodes[&BitId(3)].load_pf, 0.13);
    assert_eq!(g.nodes[&BitId(3)].outputs.len(), 3);
    c.loads_pf.insert("out".into(), f64::MAX);
    let err = build_timing_graph(&n, &lib(), &c).unwrap_err();
    assert!(err.message.contains("overflow"));
}

use techlib::analyze_timing;

#[test]
fn register_feedback_and_tightest_fanout_deadline() {
    let n = design();
    let mut c = parse_sdc("test", SDC, &n).unwrap();
    c.output_delays_ns.insert("alias".into(), 0.);
    c.output_delays_ns.insert("tap".into(), 0.);
    let r = analyze_timing(&n, &lib(), &c).unwrap();
    assert_eq!(r.status(), "MET");
    // Clock-to-Q + slower NAND input B + INV into D and out[1].
    near(r.rising[&BitId(5)].arrival_ns.unwrap(), 0.15 + 0.086 + 0.05);
    near(r.rising[&BitId(5)].required_ns.unwrap(), 1.8);
    near(r.rising[&BitId(4)].required_ns.unwrap(), 1.75);
    near(r.rising[&BitId(3)].required_ns.unwrap(), 1.664);
    near(r.rising[&BitId(3)].slack_ns.unwrap(), 1.514);
    near(r.worst_slack_ns().unwrap(), 1.514);
    assert_eq!(r.endpoints[0].label, "out[1]");
    let path = r.path(0).unwrap();
    assert_eq!(path[0].label, "_u9.Q");
    assert_eq!(path[1].label, "_u4.B -> _u4.Y");
    assert_eq!(path[2].label, "_u2.A -> _u2.Y");
    assert!(r.path(r.endpoints.len()).is_none());
    let d = r.endpoints.iter().find(|p| p.label == "_u9.D").unwrap();
    near(d.required_ns, 1.94);
    near(d.slack_ns, 1.654);
    near(
        r.endpoints
            .iter()
            .find(|p| p.label == "tap[0]")
            .unwrap()
            .slack_ns,
        2.,
    );
    c.clock.period_ns = 0.3;
    c.clock.waveform_ns = [0., 0.15];
    let r = analyze_timing(&n, &lib(), &c).unwrap();
    assert_eq!(r.status(), "VIOLATED");
    near(r.worst_slack_ns().unwrap(), -0.186);
}

#[test]
fn combinational_input_to_output_and_constants() {
    let mut n = design();
    let buf = &mut n.module.instances[0];
    buf.cell = "BUF".into();
    buf.pins = [("A".into(), BitId(1)), ("Y".into(), BitId(3))].into();
    n.module.ports[4].bits[0] = BitId(6); // tie cell
    let mut c = parse_sdc("test", SDC, &n).unwrap();
    c.input_delays_ns.insert("data".into(), 0.25);
    c.output_delays_ns.insert("alias".into(), 0.);
    let r = analyze_timing(&n, &lib(), &c).unwrap();
    assert_eq!(r.status(), "MET");
    assert!(r.constant_endpoints.contains("tap[0]"));
    near(r.endpoints[0].arrival_ns, 0.25 + 0.08 + 0.086 + 0.042);
    near(
        r.rising[&BitId(1)].required_ns.unwrap(),
        1.8 - 0.042 - 0.086 - 0.08,
    );
    near(r.worst_slack_ns().unwrap(), 1.342);
    assert_eq!(r.path(0).unwrap()[0].label, "data[0]");
    c.output_delays_ns.clear();
    let empty = analyze_timing(&n, &lib(), &c).unwrap();
    assert_eq!(empty.status(), "INCOMPLETE");
    assert_eq!(empty.worst_slack_ns(), None);
}

#[test]
fn missing_input_survives_a_constrained_parallel_path() {
    let mut n = design();
    n.module.instances[2].pins.insert("B".into(), BitId(1));
    let mut c = parse_sdc("test", SDC, &n).unwrap();
    c.input_delays_ns.clear();
    let r = analyze_timing(&n, &lib(), &c).unwrap();
    assert!(r
        .unconstrained
        .contains("_u9.D missing input delay from data[0]"));
    assert!(r.unconstrained.contains("alias[0] missing output delay"));
    assert_eq!(r.status(), "INCOMPLETE");
    assert!(r.worst_slack_ns().is_some());
    c.output_delays_ns.insert("out".into(), f64::MAX);
    c.input_delays_ns.insert("data".into(), f64::MAX);
    assert_eq!(analyze_timing(&n, &lib(), &c).unwrap_err().code, "E_TIMING");
}

#[test]
fn distinct_launch_phases_survive_reconvergence() {
    use techlib::ArcKind;
    let mut n = design();
    let mut library = lib();
    let mut ff = library.cell("DFF").unwrap().clone();
    ff.name = "DFFN".into();
    ff.ff.as_mut().unwrap().clock_edge = Edge::Negedge;
    for arc in &mut ff.timing.as_mut().unwrap().arcs {
        arc.kind = match arc.kind {
            ArcKind::ClockToQ(_) => ArcKind::ClockToQ(Edge::Negedge),
            ArcKind::Setup(_) => ArcKind::Setup(Edge::Negedge),
            _ => unreachable!(),
        };
    }
    library.cells.push(ff);
    let reg = &mut n.module.instances[3];
    reg.cell = "DFFN".into();
    reg.pins = [
        ("CK".into(), BitId(0)),
        ("D".into(), BitId(3)),
        ("Q".into(), BitId(6)),
    ]
    .into();
    n.module.instances[2].pins.insert("B".into(), BitId(6));
    let mut c = parse_sdc("test", SDC, &n).unwrap();
    c.output_delays_ns.insert("alias".into(), 0.);
    c.output_delays_ns.insert("tap".into(), 0.);
    let r = analyze_timing(&n, &library, &c).unwrap();
    let check = |name: &str, edge| {
        r.endpoints
            .iter()
            .find(|p| p.label == name && p.launch == edge)
            .unwrap()
    };
    near(check("_u1.D", Edge::Posedge).required_ns, 1.1 - 0.06);
    near(check("_u9.D", Edge::Posedge).required_ns, 2. - 0.06);
    near(check("_u9.D", Edge::Negedge).required_ns, 0.9 - 0.06);
    near(
        r.falling[&BitId(6)].required_ns.unwrap(),
        0.9 - 0.2 - 0.05 - 0.086,
    );
    assert_eq!(r.endpoints[0].launch, Edge::Negedge);
    near(r.worst_slack_ns().unwrap(), 0.7 - 0.108 - 0.086 - 0.05);
    // Coincident phases require the next strictly later edge.
    c.clock.waveform_ns = [0., 2.];
    let r = analyze_timing(&n, &library, &c).unwrap();
    near(r.falling[&BitId(5)].required_ns.unwrap(), 1.8);
}

#[test]
fn spare_output_has_no_path_but_a_zero_load_port_still_needs_timing() {
    let mut n = design();
    let mut library = lib();
    let inv = library.cells.iter_mut().find(|c| c.name == "INV").unwrap();
    let mut spare = inv.output_pins[0].clone();
    spare.name = "Z".into();
    inv.output_pins.push(spare);
    let arcs = &mut inv.timing.as_mut().unwrap().arcs;
    let mut arc = arcs[0].clone();
    arc.pin = "Z".into();
    arc.rise = techlib::Delay::Load(vec![(0.001, 0.01), (0.3, 0.1)]);
    arcs.push(arc);
    // Reuse the disconnected tie's wire for the second output.
    n.module.instances.pop();
    n.module.instances[1].pins.insert("Z".into(), BitId(6));
    let c = parse_sdc("test", SDC, &n).unwrap();
    let g = build_timing_graph(&n, &library, &c).unwrap();
    near(g.nodes[&BitId(4)].load_pf, 0.01);
    n.module.ports.push(MappedPort {
        name: "spare".into(),
        direction: Output,
        bits: vec![BitId(6)],
    });
    let err = build_timing_graph(&n, &library, &c).unwrap_err();
    assert!(
        err.message.contains("outside characterized range"),
        "{err:?}"
    );
}

#[test]
fn incremental_screening_requires_complete_constraints() {
    let n = design();
    let lib = lib();
    let c = parse_sdc("test", SDC, &n).unwrap();
    let report = analyze_timing(&n, &lib, &c).unwrap();
    assert!(techlib::sta::LocalTrials::new(&report, &n, &lib).is_none());
}

#[test]
fn incremental_feedback_stops_at_capture_and_defers_changed_launch_loads() {
    let mut n = design();
    let constraints =
        format!("{SDC}\nset_output_delay -clock core 0 tap\nset_output_delay -clock core 0 alias");
    let c = parse_sdc("test", &constraints, &n).unwrap();
    let lib = lib();
    let base = analyze_timing(&n, &lib, &c).unwrap();
    let index = techlib::sta::LocalTrials::new(&base, &n, &lib).unwrap();
    let mut trial = n.clone();
    let root = &mut trial.module.instances[1];
    root.cell = "BUF".into();
    root.pins.insert("A".into(), BitId(3));
    assert!(index.score(root, Some(InstanceId(4))).unwrap().is_none());
    assert!(index.score(&n.module.instances[0], None).unwrap().is_none());

    // A local change after the NAND leaves Q fixed but changes arrival
    // at D and its aliased output. Scoring is independent of logic matching.
    n.module.instances[2].pins.insert("B".into(), BitId(1));
    let base = analyze_timing(&n, &lib, &c).unwrap();
    let index = techlib::sta::LocalTrials::new(&base, &n, &lib).unwrap();
    let mut trial = n.clone();
    let inv = &mut trial.module.instances[1];
    inv.cell = "BUF".into();
    let score = index.score(inv, None).unwrap().unwrap();
    let full = analyze_timing(&trial, &lib, &c).unwrap();
    assert_ne!(base.endpoints, full.endpoints);
    assert_eq!(score, (full.graph.area, full.endpoints));

    let falling = LIB
        .replace("clocked_on : \"CK\"", "clocked_on : \"!CK\"")
        .replace("setup_rising", "setup_falling")
        .replace("rising_edge", "falling_edge");
    let lib = parse_liberty("falling", &falling).unwrap();
    let base = analyze_timing(&n, &lib, &c).unwrap();
    assert!(techlib::sta::LocalTrials::new(&base, &n, &lib).is_none());
}

#[test]
fn incremental_absorption_accounts_for_tied_pins_and_output_aliases() {
    let mut n = design();
    // Replace the FF with a buffer feeding both NAND inputs and two ports.
    // The private NAND followed by INV can then collapse to one buffer.
    n.module.instances[0].cell = "BUF".into();
    n.module.instances[0].pins = [("A".into(), BitId(1)), ("Y".into(), BitId(3))].into();
    let lib = lib();
    let c = parse_sdc(
        "test",
        &format!("{SDC}\nset_output_delay -clock core 0 tap\nset_output_delay -clock core 0 alias"),
        &n,
    )
    .unwrap();
    let report = analyze_timing(&n, &lib, &c).unwrap();
    let index = techlib::sta::LocalTrials::new(&report, &n, &lib).unwrap();
    let mut trial = n.clone();
    let root = &mut trial.module.instances[1];
    root.cell = "BUF".into();
    root.pins.insert("A".into(), BitId(3));
    assert!(index.score(root, Some(InstanceId(9))).unwrap().is_none());
    let predicted = index.score(root, Some(InstanceId(4))).unwrap().unwrap();
    trial.module.instances.remove(2);
    trial.module.bits.retain(|b| b.id != BitId(4));
    let full = analyze_timing(&trial, &lib, &c).unwrap();
    near(full.graph.nodes[&BitId(3)].load_pf, 0.06);
    assert_eq!(predicted, (full.graph.area, full.endpoints));
}

#[test]
fn incremental_screening_defers_changed_load_at_a_shared_setup_pin() {
    let mut net = design();
    // The NAND and the register's D pin share a primary input. Even
    // though input slew is fixed, a setup table can depend on load.
    net.module.instances[0].pins.insert("D".into(), BitId(1));
    let nand = &mut net.module.instances[2];
    nand.pins.insert("A".into(), BitId(1));
    nand.pins.insert("B".into(), BitId(2));
    let lib = lib();
    let sdc = parse_sdc(
        "test",
        &format!("{SDC}\nset_output_delay -clock core 0 tap\nset_output_delay -clock core 0 alias"),
        &net,
    )
    .unwrap();
    let base = analyze_timing(&net, &lib, &sdc).unwrap();
    let index = techlib::sta::LocalTrials::new(&base, &net, &lib).unwrap();
    let mut swap = net.module.instances[2].clone();
    assert!(index.score(&swap, None).unwrap().is_some());
    swap.pins.insert("A".into(), BitId(2));
    swap.pins.insert("B".into(), BitId(1));
    assert!(index.score(&swap, None).unwrap().is_none());
}
