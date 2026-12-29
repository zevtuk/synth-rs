use techlib::{parse_liberty, parse_liberty_comb};

const MIXED: &str = r#"library (mixed) {
 date : "test";
 wire_load ("wire") { fanout_length (1,2); }
 default_wire_load : "wire";
 cell (FF) { ff (Q,QN) { clocked_on : "C"; } }
 cell (L) { latch (Q) {} }
 cell (G) { statetable ("A B","Q") { table : "}" ; } }
 cell (T) { pin (Z) { function : "A"; three_state : "!EN"; } }
 cell (DISABLED) { pin (A) { direction : input; } dont_use : true; }
 cell (PROTECTED) { dont_touch : true; }
 cell (BUF) {
   dont_use : false;
   area : 1;
   pg_pin (VDD) { voltage_name : VDD; pg_type : primary_power; }
   pin (A) { direction : input; }
   pin (Y) {
     direction : output;
     internal_power () { /* } */ rise_power (p) { values ("{"); } }
     function : "A";
   }
 }
}"#;

#[test]
fn only_explicit_mode_filters_cells_and_metadata() {
    assert!(parse_liberty("mixed", MIXED).is_err());
    let r = parse_liberty_comb("mixed", MIXED).unwrap();
    assert_eq!(r.library.cells.len(), 1);
    assert_eq!(r.library.cells[0].name, "BUF");
    assert_eq!(r.library.cells[0].pg_pins, ["VDD"]);
    assert_eq!(r.excluded.len(), 6);
    for (name, reason) in [
        ("FF", "ff"),
        ("L", "latch"),
        ("G", "statetable"),
        ("T", "three_state"),
        ("DISABLED", "dont_use"),
        ("PROTECTED", "dont_touch"),
    ] {
        assert_eq!(r.excluded[name], reason);
    }
}

#[test]
fn malformed_or_unsupported_retained_models_fail() {
    for (old, new) in [
        ("area : 1", "area : -1"),
        ("cell (FF)", "cell (BUF)"),
        ("dont_use : false", "dont_use : true"),
        ("dont_use : true", "dont_use : maybe"),
        ("date : \"test\"", "slew_derate_from_library : 0.7"),
        ("internal_power", "unknown"),
        ("values (\"{\"); }", "values (\"{\"); "),
        ("function : \"A\"", "function : \"Z\""),
    ] {
        let bad = MIXED.replace(old, new);
        assert_ne!(bad, MIXED);
        let e = parse_liberty_comb("bad", &bad).unwrap_err();
        assert_eq!(e.code, "E_LIB");
        assert!(e.span.is_some());
    }
}

fn xor() -> String {
    let mut s = String::from(
        r#"library (mixed) {
 delay_model : table_lookup;
 time_unit : "1ns";
 capacitive_load_unit (1,ff);
 cell (XOR) {
   area : 1;
   pin (A) { direction : input; capacitance : 1; }
   pin (B) { direction : input; capacitance : 1; }
   pin (Y) { direction : output; function : "A ^ B";
"#,
    );
    for (source, other) in [("A", "B"), ("B", "A")] {
        for (prefix, sense) in [("!", "positive"), ("", "negative")] {
            s.push_str(&format!(
                r#"
            timing () {{
                related_pin : "{source}";
                when : "{prefix}{other}";
                timing_sense : {sense}_unate;
                cell_rise (scalar) {{ values ("0.2"); }}
                cell_fall (scalar) {{ values ("0.1"); }}
                rise_transition (scalar) {{ values ("0.02"); }}
                fall_transition (scalar) {{ values ("0.03"); }}
            }}"#
            ));
        }
    }
    s + "}}}"
}

#[test]
fn conditions_partition_switching_states_and_verify_sense() {
    let source = xor();
    let r = parse_liberty_comb("xor", &source).unwrap();
    let timing = r.library.cells[0].require_timing().unwrap();
    assert_eq!(timing.arcs.len(), 4);
    assert!(timing.arc("A", "Y").is_err());
    let first = source.find("timing ()").unwrap();
    let second = source[first + 1..].find("timing ()").unwrap() + first + 1;
    let mut gap = source.clone();
    gap.replace_range(first..second, "");
    assert!(parse_liberty_comb("xor", &gap)
        .unwrap_err()
        .message
        .contains("incomplete"));
    for (old, new, why) in [
        ("!B", "B", "disagrees"),
        ("positive_unate", "negative_unate", "disagrees"),
        ("!B", "A", "depends"),
        ("when : \"B\"", "when : \"!B\"", "overlapping"),
        ("!B", "C", "unknown"),
    ] {
        let e = parse_liberty_comb("xor", &source.replacen(old, new, 1)).unwrap_err();
        assert!(e.message.contains(why), "{e}");
    }
}
