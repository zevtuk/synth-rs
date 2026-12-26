use techlib::*;

const LIB: &str = include_str!("../../../examples/techlib/educational.lib");

fn parse(src: &str) -> TechLibrary {
    parse_liberty("test.lib", src).unwrap()
}
fn reject(src: &str) -> LibError {
    let err = parse_liberty("bad.lib", src).unwrap_err();
    assert_eq!(err.code, "E_LIB");
    assert_eq!(err.layer, "techlib");
    let span = err.span.as_ref().unwrap();
    assert_eq!(&*span.file, "bad.lib");
    assert!(span.start <= span.end && span.end <= src.len() as u64);
    err
}

#[test]
fn known_tables_in_declaration_order() {
    let lib = parse(LIB);
    assert_eq!(lib.name, "educational");
    assert_eq!(lib.revision.as_deref(), Some("1"));
    assert_eq!(lib.cells.len(), 24);
    assert_eq!(lib.cell("INV").unwrap().pg_pins, ["VDD", "VSS"]);
    assert_eq!(lib.cell("MUX2").unwrap().input_pins, ["A", "B", "S"]);
    for (name, area, table) in [
        ("TIE0", 0.25, "0"),
        ("TIE1", 0.25, "1"),
        ("BUF", 0.75, "01"),
        ("INV", 0.5, "10"),
        ("AND2", 1.25, "0001"),
        ("NAND2", 1.0, "1110"),
        ("OR2", 1.25, "0111"),
        ("NOR2", 1.0, "1000"),
        ("XOR2", 2.0, "0110"),
        ("XNOR2", 2.0, "1001"),
        ("AND3", 1.5, "00000001"),
        ("AOI21", 1.5, "11100000"),
        ("OAI21", 1.5, "11111000"),
        ("MUX2", 2.25, "01010011"),
        ("HA", 2.75, "0110"),
    ] {
        let cell = lib.cell(name).unwrap();
        assert_eq!(cell.area, area);
        assert_eq!(
            cell.output_pins[0].function.as_deref(),
            Some(table),
            "{name}"
        );
    }
    assert_eq!(
        lib.cell("HA").unwrap().output_pins[1].function.as_deref(),
        Some("0001")
    );
}

#[test]
fn hand_built_models_are_checked_independently() {
    let mut lib = parse(LIB);
    let mut c = lib.cell("INV").unwrap().clone();
    for area in [-1., f64::NAN, f64::INFINITY] {
        c.area = area;
        assert!(c.validate().is_err());
    }
    c.area = 0.;
    c.validate().unwrap();
    for table in [None, Some(""), Some("0"), Some("010"), Some("0X")] {
        c.output_pins[0].function = table.map(String::from);
        assert!(c.validate().is_err());
    }
    let mut ff = lib.cell("DFFE").unwrap().clone();
    ff.ff.as_mut().unwrap().data_pin = "EN".into();
    assert!(ff.validate().is_err());
    ff.ff.as_mut().unwrap().data_pin = "D".into();
    ff.output_pins[0].function = Some("00000000".into());
    assert!(ff.validate().is_err());
    lib.cells.push(lib.cells[0].clone());
    assert!(lib.validate().is_err());
}

const SIMPLE: &str = r#"library ("demo") {
  // Order is significant even when an output comes first
  cell (X) { area: 1.2e-1;
    pin(Y){direction:output;function:"B | A & C";}
    pin(B){direction:input;}
    pin(A){direction:input;}
    pin(C){direction:input;}
  }
}"#;
#[test]
fn precedence_and_forward_pin_references() {
    let lib = parse(SIMPLE);
    assert_eq!(lib.cells[0].area, 0.12);
    assert_eq!(
        lib.cells[0].output_pins[0].function.as_deref(),
        Some("01010111")
    );
    let lib = parse(&SIMPLE.replace("B | A & C", "A & B ^ C"));
    assert_eq!(
        lib.cells[0].output_pins[0].function.as_deref(),
        Some("00010010")
    );
}

#[test]
fn strict_syntax_and_source_locations() {
    let err = reject(&SIMPLE.replace("area", "delay"));
    let s = err.span.unwrap();
    assert_eq!((s.line, s.column), (3, 14));
    assert!(err.message.contains("delay"));
    for bad in [
        "",
        "library(x){}",
        "library(x){ /*",
        "library(x){cell(X){area:1;}}",
        "library(x){revision:\"x",
    ] {
        reject(bad);
    }
    for bad in ["/*", " library(z){}", " extra", "é"] {
        reject(&format!("{SIMPLE}{bad}"));
    }
    for bad in [
        "",
        "area: -1;",
        "area: NaN;",
        "area: 1e999;",
        "area: 1; area: 2;",
        "area:1",
        "area:1; timing(){}",
        "area:1; latch(I){}",
        "area:1; bus(B){}",
    ] {
        reject(&SIMPLE.replace("area: 1.2e-1;", bad));
    }
}

#[test]
fn invalid_pin_and_function_cases() {
    for bad in [
        "",
        "A B",
        "0 & MISSING",
        "Y",
        "(A",
        "A)",
        "2",
        "A ? B : C",
        "A &",
        "!!",
        "A / B",
        "A \\ B",
    ] {
        reject(&SIMPLE.replace("B | A & C", bad));
    }
    reject(&SIMPLE.replace("B | A & C", &"!".repeat(1024)));
    for (from, to) in [
        ("pin(C)", "pin(A)"),
        ("direction:input", "direction:inout"),
        ("pin(Y)", "pin(B)"),
        ("input;", "input; clock:true;"),
        ("input;", "input; function:\"1\";"),
    ] {
        reject(&SIMPLE.replace(from, to));
    }
    reject(&LIB.replace("pg_pin (VDD)", "pg_pin (A)"));
    reject(&LIB.replace("primary_power", "internal_power"));
    let pins = (0..=MAX_INPUTS)
        .map(|i| format!("pin(I{i}){{direction:input;}}"))
        .collect::<String>();
    reject(&SIMPLE.replace("pin(C){direction:input;}", &pins));
}

const SEQ: &str = r#"library(L){cell(F){area:2;
ff(I,IN){clocked_on:"CK'";next_state:"!R & ((E & D) | (!E & I))";}
pin(CK){direction:input;clock:true;}
pin(R){direction:input;}
pin(D){direction:input;}
pin(E){direction:input;}
pin(Q){direction:output;function:"I";}
pin(Y){direction:output;function:"D & E";}
}}"#;
#[test]
fn synchronous_reset_wraps_enable_and_extra_output_is_combinational() {
    let lib = parse(SEQ);
    let c = &lib.cells[0];
    assert_eq!(c.output_pins[0].function, None);
    assert_eq!(
        c.output_pins[1].function.as_deref(),
        Some("0000000000001111")
    );
    assert_eq!(
        c.ff.as_ref().unwrap(),
        &FfModel {
            clock_pin: "CK".into(),
            clock_edge: Edge::Negedge,
            data_pin: "D".into(),
            state_pin: "Q".into(),
            reset: Some(Reset {
                pin: "R".into(),
                active: Polarity::High,
                value: false,
                kind: ResetKind::Sync
            }),
            enable: Some(Enable {
                pin: "E".into(),
                active: Polarity::High
            }),
        }
    );
}

#[test]
fn reject_unsupported_or_inconsistent_state_models() {
    for (from, to) in [
        ("CK'", "CK & D"),
        ("CK'", "X"),
        ("I,IN", "I,I"),
        ("I,IN", "I,D"),
        ("ff(I", "ff(J){} ff(I"),
        ("!E & I", "E & I"),
        ("!E & I", "!E & D"),
        ("E & D", "E & E"),
        ("E & D", "E & X"),
        ("next_state", "clear:\"R\";next_state"),
        ("!R & ", "clear_bad & "),
        ("function:\"I\"", "function:\"IN\""),
        ("D & E", "!I"),
        ("D & E", "I"),
        ("pin(Y)", "pin(SCAN){direction:input;}pin(Y)"),
    ] {
        reject(&SEQ.replace(from, to));
    }
    reject(&LIB.replace("clear : \"!RN\";", "clear : \"!RN\"; preset : \"D\";"));
}
