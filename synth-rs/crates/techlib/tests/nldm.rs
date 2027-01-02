use ir::{Bit, BitId, Direction::*, Instance, InstanceId, MappedNetlist, MappedPort};
use techlib::{analyze_timing, parse_liberty, parse_sdc};

const LIB: &str = include_str!("../../../examples/techlib/nldm.lib");
const SDC: &str = "create_clock -name v -period 2 clk
set_input_delay -clock v 0 a
set_input_transition 0.05 a
set_output_delay -clock v 0 y
set_load 0.005 y";

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-12, "{a} vs {b}");
}

#[test]
fn axes_units_bounds_and_local_override() {
    let lib = parse_liberty("test", LIB).unwrap();
    let model = lib.cells[0].require_timing().unwrap();
    near(model.capacitance_pf["A"], 0.005);
    let arc = model.arc("A", "Y").unwrap();
    near(arc.rise.at_slew(0.025, 0.0075).unwrap(), 0.20);
    near(arc.rise.at_slew(0.1, 0.01).unwrap(), 0.30);
    near(arc.fall.at_slew(0., 0.).unwrap(), -0.01);
    near(arc.fall.at_slew(0.05, 0.002).unwrap(), 0.02);
    assert!(arc.rise.at(0.005).is_err());
    for (s, l) in [(0.101, 0.), (0., 0.011), (f64::NAN, 0.)] {
        assert!(arc.rise.at_slew(s, l).is_err());
    }
}

#[test]
fn invalid_tables_are_rejected() {
    for (old, new) in [
        ("0, 5, 10", "0, 5, 5"),
        ("0.15, 0.20", "0.15"),
        ("0.08, 0.08", "-0.08, 0.08"),
        ("negative_unate", "positive_unate"),
        ("fall_capacitance : 2;", ""),
        (
            "fall_transition (grid) { values (\"0.02, 0.02\", \"0.02, 0.02\"); }",
            "",
        ),
    ] {
        let bad = LIB.replace(old, new);
        assert_ne!(bad, LIB);
        assert!(parse_liberty("test", &bad).is_err(), "{old}");
    }
}

fn chain() -> MappedNetlist {
    let mut n = MappedNetlist {
        library: "nldm".into(),
        ..Default::default()
    };
    let m = &mut n.module;
    m.name = "m".into();
    m.bits = (0..4)
        .map(|i| Bit {
            id: BitId(i),
            name: format!("w{i}"),
            span: None,
            origin: None,
        })
        .collect();
    m.ports = [("clk", Input, 0), ("a", Input, 1), ("y", Output, 3)]
        .into_iter()
        .map(|(name, direction, i)| MappedPort {
            name: name.into(),
            direction,
            bits: vec![BitId(i)],
        })
        .collect();
    m.instances = [2, 1]
        .into_iter()
        .map(|i| Instance {
            id: InstanceId(i),
            cell: "INV".into(),
            pins: [("A".into(), BitId(i)), ("Y".into(), BitId(i + 1))].into(),
            span: None,
            origin: None,
        })
        .collect();
    n
}

#[test]
fn inverted_edges_choose_compatible_delays_and_slews() {
    let lib = parse_liberty("test", LIB).unwrap();
    let n = chain();
    let sdc = parse_sdc("test", SDC, &n).unwrap();
    let r = analyze_timing(&n, &lib, &sdc).unwrap();
    // Rise then fall takes 0.200 + 0.056 ns. Fall then rise takes 0.020 + 0.170.
    near(r.endpoints[0].arrival_ns, 0.256);
    near(r.rising[&BitId(2)].slack_ns.unwrap(), 1.744);
    let path = r.path(0).unwrap();
    near(path[1].slew_ns.unwrap(), 0.08);
    near(path[2].delay_ns, 0.056);
    near(r.graph.nodes[&BitId(2)].edge_load_pf[1], 0.002);
    let missing = parse_sdc("test", &SDC.replace("set_input_transition 0.05 a", ""), &n).unwrap();
    assert!(analyze_timing(&n, &lib, &missing).is_err());
    for command in [
        "set_input_transition -1 a",
        "set_input_transition 0 y",
        "set_input_transition 0 a",
    ] {
        assert!(parse_sdc("test", &format!("{SDC}\n{command}"), &n).is_err());
    }
}

#[test]
fn incremental_pin_load_retimes_siblings_and_survives_a_failed_trial() {
    let mut lib = parse_liberty("test", LIB).unwrap();
    for (name, cap) in [("SMALL", 0.002), ("TOO_BIG", 0.006)] {
        let mut cell = lib.cells[0].clone();
        cell.name = name.into();
        cell.area = 0.8;
        let timing = cell.timing.as_mut().unwrap();
        timing.capacitance_pf.insert("A".into(), cap);
        timing.edge_capacitance_pf.insert("A".into(), [cap, 0.001]);
        lib.cells.push(cell);
    }
    let mut net = chain();
    let mut sibling = net.module.instances[0].clone();
    sibling.id = InstanceId(3);
    sibling.pins.insert("Y".into(), BitId(4));
    net.module.instances.push(sibling);
    net.module.bits.push(Bit {
        id: BitId(4),
        name: "w4".into(),
        span: None,
        origin: None,
    });
    net.module.ports[2].bits.push(BitId(4));
    let sdc = parse_sdc("test", SDC, &net).unwrap();
    let base = analyze_timing(&net, &lib, &sdc).unwrap();
    let index = techlib::sta::LocalTrials::new(&base, &net, &lib).unwrap();
    let mut trial = net.clone();
    for name in ["SMALL", "TOO_BIG", "INV", "SMALL"] {
        trial.module.instances[0].cell = name.into();
        let score = index.score(&trial.module.instances[0], None);
        let full = analyze_timing(&trial, &lib, &sdc);
        if name == "TOO_BIG" {
            assert_eq!(score.unwrap_err().code, "E_LIB");
            assert_eq!(full.unwrap_err().code, "E_LIB");
        } else {
            let report = full.unwrap();
            if name == "SMALL" {
                let sibling = |r: &techlib::TimingReport| {
                    r.endpoints
                        .iter()
                        .find(|e| e.bit == BitId(4))
                        .unwrap()
                        .arrival_ns
                };
                assert_ne!(sibling(&report), sibling(&base));
            }
            assert_eq!(
                score.unwrap().unwrap(),
                (report.graph.area, report.endpoints)
            );
        }
    }

    // Two alternatives share the load on w2. A previously unavailable
    // sibling becomes legal once the first, smaller input is committed.
    trial.module.instances[0].cell = "SMALL".into();
    let accepted = analyze_timing(&trial, &lib, &sdc).unwrap();
    let refreshed = techlib::sta::LocalTrials::new(&accepted, &trial, &lib).unwrap();
    let mut both = trial.clone();
    both.module.instances[2].cell = "TOO_BIG".into();
    let next = &both.module.instances[2];
    assert_eq!(index.score(next, None).unwrap_err().code, "E_LIB");
    let actual = analyze_timing(&both, &lib, &sdc).unwrap();
    assert_eq!(
        refreshed.score(next, None).unwrap().unwrap(),
        (actual.graph.area, actual.endpoints)
    );
}
