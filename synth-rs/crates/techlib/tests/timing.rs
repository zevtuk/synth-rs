use techlib::{parse_liberty, ArcKind, Delay, Edge, TechLibrary};

const TIMED: &str = include_str!("../../../examples/techlib/timed.lib");
const AREA: &str = include_str!("../../../examples/techlib/educational.lib");

fn parse(src: &str) -> TechLibrary {
    parse_liberty("timed.lib", src).unwrap()
}

fn reject(src: &str) {
    let e = parse_liberty("bad.lib", src).unwrap_err();
    assert_eq!(e.code, "E_LIB");
    let span = e.span.unwrap();
    assert_eq!(&*span.file, "bad.lib");
    assert!(span.end <= src.len() as u64);
}

fn near(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-12, "{actual} vs {expected}");
}

#[test]
fn area_only_and_timed_models_preserve_logic_and_area() {
    let area = parse(AREA);
    let timed = parse(TIMED);
    assert_eq!(timed.cells.len(), 7);
    for c in timed.cells {
        let original = area.cell(&c.name).unwrap();
        assert!(original.require_timing().is_err());
        c.require_timing().unwrap();
        assert_eq!(c.input_pins, original.input_pins);
        assert_eq!(c.output_pins, original.output_pins);
        assert_eq!(c.area, original.area);
        assert_eq!(c.ff, original.ff);
    }
    assert!(parse(TIMED)
        .cell("TIE0")
        .unwrap()
        .require_timing()
        .unwrap()
        .arcs
        .is_empty());
}

#[test]
fn load_interpolation_precedes_maximum_and_checks_domain() {
    let lib = parse(TIMED);
    let buf = lib.cell("BUF").unwrap().require_timing().unwrap();
    assert_eq!(buf.capacitance_pf["A"], 0.01);
    let a = buf.arc("A", "Y").unwrap();
    assert_eq!(a.kind, ArcKind::Combinational);
    // At 0.05 pF both transitions are 0.06 ns. Interpolating the
    // endpoint maxima would incorrectly give 0.065 ns.
    for (load, expected) in [
        (0., 0.05),
        (0.05, 0.06),
        (0.1, 0.08),
        (0.2, 0.13),
        (0.3, 0.18),
    ] {
        near(a.max_ns(load).unwrap(), expected);
    }
    for load in [-0.01, 0.31, f64::NAN, f64::INFINITY] {
        assert!(a.max_ns(load).is_err());
    }
    assert!(Delay::Load(vec![(0.1, 0.), (0.2, 1.)]).at(0.).is_err());
    assert!(buf.arc("B", "Y").is_err());
    let nand = lib.cell("NAND2").unwrap().require_timing().unwrap();
    near(nand.arc("A", "Y").unwrap().max_ns(0.1).unwrap(), 0.12);
    near(nand.arc("B", "Y").unwrap().max_ns(0.1).unwrap(), 0.14);
}

#[test]
fn both_edges_and_setup_on_synchronous_controls() {
    for (clock, setup, edge, expected) in [
        ("CK", "setup_rising", "rising_edge", Edge::Posedge),
        ("!CK", "setup_falling", "falling_edge", Edge::Negedge),
    ] {
        let mut src = TIMED
            .replace("setup_rising", setup)
            .replace("rising_edge", edge)
            .replace("clocked_on : \"CK\"", &format!("clocked_on : \"{clock}\""));
        let lib = parse(&src);
        let model = lib.cell("DFF").unwrap().require_timing().unwrap();
        let q = model.arc("CK", "Q").unwrap();
        assert_eq!(q.kind, ArcKind::ClockToQ(expected));
        near(q.max_ns(0.05).unwrap(), 0.12);
        let d = model.arc("CK", "D").unwrap();
        assert_eq!(d.kind, ArcKind::Setup(expected));
        near(d.max_ns(0.).unwrap(), 0.06);
        let d_pin = src[src.find("pin (D)").unwrap()..src.find("pin (Q)").unwrap()].to_string();
        src = src
            .replace(
                "next_state : \"D\"",
                "next_state : \"R & ((E & D) | (!E & IQ))\"",
            )
            .replace(
                &d_pin,
                &format!(
                    "{}{}{}",
                    d_pin,
                    d_pin.replace("(D)", "(R)"),
                    d_pin.replace("(D)", "(E)")
                ),
            );
        let lib = parse(&src);
        assert_eq!(
            lib.cell("DFF")
                .unwrap()
                .require_timing()
                .unwrap()
                .arcs
                .len(),
            4
        );
        reject(&src.replace(
            &d_pin.replace("(D)", "(E)"),
            "pin(E){direction:input;capacitance:0.02;}",
        ));
    }
}

#[test]
fn invalid_units_tables_arcs_and_controls_fail_closed() {
    for (from, to) in [
        ("1ns", "1ps"),
        ("1, pf", "1, ff"),
        ("1, pf", "2, pf"),
        ("table_lookup", "generic_cmos"),
        ("time_unit : \"1ns\";", ""),
        ("time_unit", "unknown_unit"),
        ("total_output_net_capacitance", "input_net_transition"),
        ("0, 0.1, 0.3", "0, 0, 0.3"),
        ("0, 0.1, 0.3", "0, 0.2, 0.1"),
        ("0, 0.1, 0.3", "-1, 0.1, 0.3"),
        ("0, 0.1, 0.3", "0, inf, 0.3"),
        ("0.04, 0.08, 0.18", "0.04, 0.08"),
        ("0.04, 0.08, 0.18", "0.04, NaN, 0.18"),
        ("cell_rise (load3)", "cell_rise (unknown)"),
        ("cell_rise (load3)", "cell_rise (scalar)"),
        ("cell_rise (load3)", "cell_fall (load3)"),
        ("rise_constraint", "cell_rise"),
        ("capacitance : 0.01;", ""),
        ("capacitance : 0.01;", "capacitance : -1;"),
        (
            "direction : output;",
            "direction : output; capacitance : 0.1;",
        ),
        ("related_pin : \"B\"", "related_pin : \"A\""),
        ("related_pin : \"B\"", "related_pin : \"X\""),
        ("setup_rising", "hold_rising"),
        ("setup_rising", "setup_falling"),
        ("rising_edge", "falling_edge"),
        ("related_pin : \"CK\"", "related_pin : \"D\""),
        (
            "timing_type : combinational",
            "when : \"A\"; timing_type : combinational",
        ),
        ("timing ()", "timing (name)"),
        ("0.05\"", "-0.05\""),
        (
            "rise_constraint (scalar) { values (\"0.05\"); }",
            "rise_constraint (load3) { values (\"0,1,2\"); }",
        ),
    ] {
        let bad = TIMED.replacen(from, to, 1);
        assert_ne!(bad, TIMED, "{from}");
        reject(&bad);
    }
    reject(&AREA.replacen(
        "direction : input;",
        "direction : input; capacitance : 0;",
        1,
    ));
}

#[test]
fn modified_models_revalidate() {
    let lib = parse(TIMED);
    for change in 0..6 {
        let mut bad = lib.clone();
        let buf = bad.cells.iter_mut().find(|c| c.name == "BUF").unwrap();
        let t = buf.timing.as_mut().unwrap();
        match change {
            0 => t.arcs.clear(),
            1 => t.arcs.push(t.arcs[0].clone()),
            2 => t.arcs[0].rise = Delay::Scalar(f64::NAN),
            3 => t.arcs[0].fall = Delay::Load(vec![]),
            4 => *t.capacitance_pf.get_mut("A").unwrap() = f64::INFINITY,
            _ => buf.timing = None,
        }
        assert_eq!(bad.validate().unwrap_err().code, "E_LIB");
    }
}

#[test]
fn scalar_arc_and_late_template_ignore_unused_inputs() {
    let src = r#"library(L) {
        time_unit:"1ns"; capacitive_load_unit(1,pf); delay_model:table_lookup;
        cell(C) {
            area:1;
            pin(Y) { direction:output; function:"A | (B & !B)";
                timing() { related_pin:"A"; timing_type:combinational;
                    cell_rise(scalar){values("0.2");}
                    cell_fall(load){values("0,0.4");}
                }
            }
            pin(A){direction:input; capacitance:1e-2;}
            pin(B){direction:input; capacitance:0;}
        }
        lu_table_template(load){variable_1:total_output_net_capacitance;index_1("0,1");}
    }"#;
    let lib = parse(src);
    let model = lib.cells[0].require_timing().unwrap();
    near(model.arc("A", "Y").unwrap().max_ns(0.25).unwrap(), 0.2);
    near(model.arc("A", "Y").unwrap().max_ns(0.75).unwrap(), 0.3);
    reject(&src.replace("A | (B & !B)", "A | B"));
    reject(&src.replace("A | (B & !B)", "B"));
}
