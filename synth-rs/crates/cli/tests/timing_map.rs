//! Small timing tradeoffs with independently calculable delays in ns.
use std::{fs, path::PathBuf, process::Command};

struct Case(PathBuf);
impl Drop for Case {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Case {
    fn new(tag: &str, logic: &str, extra: &str, period: f64) -> Self {
        let dir = std::env::temp_dir().join(format!("timing-map-{}-{tag}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let lib = include_str!("../../../examples/techlib/timed.lib");
        let lib = format!("{}\n{extra}\n}}", lib.trim_end().strip_suffix('}').unwrap());
        fs::write(dir.join("cells.lib"), lib).unwrap();
        fs::write(
            dir.join("test.sv"),
            format!("module test(input clk,a,b,c,d,output y);assign y={logic};endmodule"),
        )
        .unwrap();
        fs::write(
            dir.join("test.sdc"),
            format!(
                "create_clock -name v -period {period} clk
set_input_delay -clock v 0 a
set_input_delay -clock v 0 b
set_input_delay -clock v 0 c
set_input_delay -clock v 0 d
set_output_delay -clock v 0 y
set_load 0.01 y"
            ),
        )
        .unwrap();
        Self(dir)
    }
    fn run(&self, cmd: &str, ok: bool) -> String {
        let result = Command::new(env!("CARGO_BIN_EXE_synth-rs"))
            .current_dir(&self.0)
            .args([
                "-p",
                &format!("read_liberty cells.lib;read_verilog test.sv;{cmd}"),
            ])
            .output()
            .unwrap();
        let stderr = String::from_utf8(result.stderr).unwrap();
        let log = String::from_utf8(result.stdout).unwrap();
        assert_eq!(result.status.success(), ok, "{log}\n{stderr}");
        if ok {
            assert!(
                log.contains("active mapped proof Equivalent (UNSAT)"),
                "{log}"
            );
            log
        } else {
            stderr
        }
    }
    fn timed(&self) -> String {
        self.run(
            "synth;bitblast;aig;techmap -sdc test.sdc;report_area;report_timing 1;equiv",
            true,
        )
    }
}

fn binary(name: &str, func: &str, area: f64, delay: f64) -> String {
    let arc = |pin: &str| {
        format!(
            r#"timing () {{ related_pin : "{pin}";
        cell_rise (scalar) {{ values ("{delay}"); }}
        cell_fall (scalar) {{ values ("{delay}"); }}
    }}"#
        )
    };
    format!(
        r#"cell ({name}) {{ area : {area};
       pin (I) {{ direction : input; capacitance : 0.01; }}
       pin (J) {{ direction : input; capacitance : 0.01; }}
       pin (Z) {{ direction : output; function : "{func}"; {} {} }}
    }}"#,
        arc("I"),
        arc("J")
    )
}

#[test]
fn deadline_area_limit_and_maximum_slack_choose_different_drives() {
    let cells = binary("MED", "!(I & J)", 2., 0.05) + &binary("FAST", "!(I & J)", 3., 0.03);
    let case = Case::new("size", "~(a & b)", &cells, 0.06);
    let area = case.run(
        "synth;bitblast;aig;techmap;read_sdc test.sdc;report_timing;equiv",
        true,
    );
    assert!(area.contains("VIOLATED worst slack -0.026000"), "{area}");
    for (args, gate) in [
        ("", "MED"),
        ("-objective slack", "FAST"),
        ("-objective slack -max-area 2", "MED"),
    ] {
        let log = case.run(
            &format!("synth_auto -sdc test.sdc {args};report_area;equiv"),
            true,
        );
        assert!(log.contains(&format!("cell {gate} count 1")), "{log}");
    }
    let err = case.run(
        "synth_auto -sdc test.sdc -max-area 1;write_verilog bad.v",
        false,
    );
    assert!(err.contains("no verified reduction"));
    assert!(!case.0.join("bad.v").exists());
}

#[test]
fn absorbs_private_logic_and_preserves_a_shared_output() {
    let case = Case::new(
        "absorb",
        "a & b",
        &binary("AND_FAST", "I & J", 2., 0.02),
        1.,
    );
    let log = case.timed();
    assert!(
        log.contains("cell AND_FAST count 1") && log.contains("instances 1 registers 0"),
        "{log}"
    );
    fs::write(
        case.0.join("test.sv"),
        "module test(input clk,a,b,c,d,output y,z);assign z=~(a & b);assign y=~z;endmodule",
    )
    .unwrap();
    let path = case.0.join("test.sdc");
    fs::write(
        &path,
        fs::read_to_string(&path).unwrap() + "\nset_output_delay -clock v 0 z",
    )
    .unwrap();
    let log = case.timed();
    assert!(
        log.contains("cell NAND2 count 1") && log.contains("cell INV count 1"),
        "{log}"
    );
}

#[test]
fn balances_a_three_level_parity_tree() {
    let case = Case::new(
        "balance",
        "a ^ b ^ c ^ d",
        &binary("XOR", "I ^ J", 1., 0.1),
        0.25,
    );
    let log = case.timed();
    assert!(
        log.contains("arrival 0.200000") && log.contains("changes 1"),
        "{log}"
    );
    assert_eq!(log, case.timed());
}

#[test]
fn asymmetric_pin_delays_follow_the_late_input() {
    let case = Case::new("pins", "~(a & b)", "", 1.);
    let path = case.0.join("test.sdc");
    let base = fs::read_to_string(&path).unwrap();
    for port in ["a", "b"] {
        fs::write(
            &path,
            base.replace(&format!("0 {port}\n"), &format!("0.2 {port}\n")),
        )
        .unwrap();
        let log = case.timed();
        assert!(
            log.contains("arrival 0.266000") && log.contains("_u0.A ->"),
            "{log}"
        );
    }
}

#[test]
fn out_of_range_replacements_are_never_extrapolated() {
    let mut cells = String::from(
        r#"lu_table_template (tiny) {
        variable_1 : total_output_net_capacitance;
        index_1 ("0, 0.002");
    }"#,
    );
    cells += &binary("TINY", "!(I & J)", 2., 0.01)
        .replace("(scalar)", "(tiny)")
        .replace("\"0.01\"", "\"0.01, 0.01\"");
    let case = Case::new("range", "~(a & b)", &cells, 1.);
    let log = case.timed();
    assert!(
        log.contains("unavailable 2 changes 0") && log.contains("cell NAND2 count 1"),
        "{log}"
    );
    let err = case.run(
        "synth;bitblast;aig;techmap -sdc test.sdc -max-area 0.9;write_verilog bad.v",
        false,
    );
    assert!(err.contains("exceeds area limit"));
    assert!(!case.0.join("bad.v").exists());
}

#[test]
fn tied_endpoints_can_improve_together_but_partial_work_costs_no_area() {
    let case = Case::new(
        "ties",
        "~(a & b)",
        &binary("FAST", "!(I & J)", 2., 0.03),
        0.06,
    );
    fs::write(
        case.0.join("test.sv"),
        "module test(input clk,a,b,c,d,output y,z);assign y=~(a & b);assign z=~(c & d);endmodule",
    )
    .unwrap();
    let path = case.0.join("test.sdc");
    fs::write(
        &path,
        fs::read_to_string(&path).unwrap() + "\nset_output_delay -clock v 0 z\nset_load 0.01 z",
    )
    .unwrap();
    let log = case.timed();
    assert!(
        log.contains("cell FAST count 2") && log.contains("setup: MET"),
        "{log}"
    );
    let capped = case.run(
        "synth;bitblast;aig;techmap -sdc test.sdc -max-area 3;report_area;equiv",
        true,
    );
    assert!(capped.contains("cell NAND2 count 2"), "{capped}");
}

fn recover(case: &Case) -> String {
    case.run(
        "synth;bitblast;aig;techmap -sdc test.sdc -recover-area;report_area;report_timing 3;equiv",
        true,
    )
}

#[test]
fn recovery_spends_slack_but_cannot_hide_a_new_violation() {
    let gates = binary("FAST", "!(I & J)", 4., 0.03)
        + &binary("MEETS", "!(I & J)", 3., 0.05)
        + &binary("MISS", "!(I & J)", 2., 0.065)
        + &binary("FIXED", "I ^ J", 1., 0.07);
    let case = Case::new("hidden", "~(a & b)", &gates, 0.06);
    fs::write(
        case.0.join("test.sv"),
        "module test(input clk,a,b,c,d,output y,z);assign y=~(a & b);assign z=c^d;endmodule",
    )
    .unwrap();
    let path = case.0.join("test.sdc");
    fs::write(
        &path,
        fs::read_to_string(&path).unwrap() + "\nset_output_delay -clock v 0 z",
    )
    .unwrap();
    let log = recover(&case);
    // MISS would preserve global worst slack while violating y.
    assert!(
        log.contains("cell MEETS count 1") && log.contains("area 5 -> 4"),
        "{log}"
    );
    assert!(
        log.contains("endpoint y[0] arrival 0.050000")
            && log.contains("VIOLATED worst slack -0.010000"),
        "{log}"
    );
    assert_eq!(log, recover(&case));
}

#[test]
fn recovery_respects_a_missed_deadline_and_explicit_limits() {
    let gates = binary("FAST", "!(I & J)", 3., 0.03) + &binary("MED", "!(I & J)", 2., 0.05);
    let case = Case::new("limits", "~(a & b)", &gates, 0.02);
    let log = recover(&case);
    assert!(
        log.contains("area 3 -> 3") && log.contains("cell FAST count 1"),
        "{log}"
    );
    let log = case.run(
        "synth;bitblast;aig;techmap -sdc test.sdc -max-area 2 -recover-area;report_area;equiv",
        true,
    );
    assert!(
        log.contains("area 2 -> 2") && log.contains("cell MED count 1"),
        "{log}"
    );
    assert!(case
        .run("synth;bitblast;aig;techmap -recover-area", false)
        .contains("E_CLI"));
}

#[test]
fn area_selection_revisits_earlier_sizing_after_closure() {
    let gates = binary("FAST", "!(I & J)", 3., 0.03) + &binary("MED", "!(I & J)", 2., 0.05);
    let case = Case::new("revisit", "~(~(a & b) & c)", &gates, 0.101);
    let log = case.run(
        "synth_auto -objective area -sdc test.sdc;report_area;report_timing 1;equiv",
        true,
    );
    assert!(
        log.contains("cell MED count 2")
            && log.contains("area 5 -> 4")
            && log.contains("setup: MET"),
        "{log}"
    );
    let slack = case.run(
        "synth_auto -objective slack -sdc test.sdc;report_area;equiv",
        true,
    );
    assert!(
        slack.contains("cell FAST count 2") && !slack.contains("area recovery:"),
        "{slack}"
    );
}

#[test]
fn feasible_initial_cover_survives_irreversible_gate_absorption() {
    let case = Case::new(
        "fallback",
        "a & b",
        &binary("AND_FAST", "I & J", 2., 0.02),
        1.,
    );
    let log = recover(&case);
    assert!(
        log.contains("area 2 -> 1.5") && log.contains("cell NAND2 count 1"),
        "{log}"
    );
}

#[test]
fn overloaded_inverter_uses_compatible_drive_or_verified_buffer() {
    for (name, function) in [("STRONG", "!A"), ("REPEATER", "A")] {
        let extra = format!(
            r#"
        cell ({name}) {{
            area : 2;
            pin (A) {{ direction : input; capacitance : 0.02; }}
            pin (Y) {{ direction : output; function : "{function}";
                timing () {{ related_pin : "A";
                    cell_rise (load3) {{ index_1 ("0, 0.2, 0.5"); values ("0.04, 0.08, 0.18"); }}
                    cell_fall (load3) {{ index_1 ("0, 0.2, 0.5"); values ("0.04, 0.08, 0.18"); }}
                }}
            }}
        }}"#
        );
        let case = Case::new(name, "~a", &extra, 1.);
        let path = case.0.join("test.sdc");
        let sdc = fs::read_to_string(&path).unwrap();
        fs::write(&path, sdc.replace("0.01 y", "0.4 y")).unwrap();
        let log = case.timed();
        assert!(log.contains("load repairs: 1"), "{log}");
        assert!(log.contains(&format!("cell {name} count 1")), "{log}");
        let err = case.run(
            "synth;bitblast;aig;techmap -sdc test.sdc -max-area 1",
            false,
        );
        assert!(err.contains("limit"), "{err}");
        fs::write(&path, sdc.replace("0.01 y", "0.6 y")).unwrap();
        let err = case.run("synth;bitblast;aig;techmap -sdc test.sdc", false);
        assert!(err.contains("outside characterized range"), "{err}");
    }
}

#[test]
fn automatic_carry_selection_obeys_objective_and_constraints() {
    let case = Case::new("carry", "a + b", "", 20.);
    fs::write(
        case.0.join("test.sv"),
        "module test(input clk,c,d,input [15:0] a,b,output [15:0] y); assign y=a+b; endmodule",
    )
    .unwrap();
    let command = "synth_auto -sdc test.sdc -objective slack";
    let log = case.run(&format!("{command};equiv"), true);
    let slack = |name: &str| {
        log.lines()
            .find(|l| l.contains(&format!("balanced adder {name} worst setup slack")))
            .unwrap()
            .split_whitespace()
            .nth_back(1)
            .unwrap()
            .parse::<f64>()
            .unwrap()
    };
    let best = slack("prefix").max(slack("hybrid"));
    assert!(best > slack("ripple"), "{log}");
    let selected = log
        .lines()
        .find(|l| l.contains("synth_auto: selected"))
        .unwrap()
        .split_whitespace()
        .last()
        .unwrap();
    assert_eq!(slack(selected), best);
    let fixed = case.run(&format!("{command} -adder ripple;equiv"), true);
    assert!(fixed.contains("adder ripple") && !fixed.contains("adder prefix"));
    let err = case.run(
        &format!("{command} -max-depth 1;write_verilog rejected.v"),
        false,
    );
    assert!(err.contains("no verified reduction"), "{err}");
    assert!(!case.0.join("rejected.v").exists());
}

#[test]
fn near_miss_retries_smaller_cuts_without_relaxing_limits() {
    // The cheap four-input AND alone exceeds the deadline. A three-input
    // cover can decompose it into smaller, faster cells.
    let mut cell = String::from("cell (SLOW4) { area : 0.5;");
    for p in ["I", "J", "K", "L"] {
        cell.push_str(&format!(
            "pin ({p}) {{ direction : input; capacitance : 0.01; }}"
        ));
    }
    cell.push_str(r#"pin (Z) {direction : output; function : "I & J & K & L";"#);
    for p in ["I", "J", "K", "L"] {
        cell.push_str(&format!(
            r#"timing () {{ related_pin : "{p}";
        cell_rise (scalar) {{ values ("2.5"); }}
        cell_fall (scalar) {{ values ("2.5"); }} }}"#
        ));
    }
    cell.push_str("} }");
    let case = Case::new("retry", "a+b", &cell, 2.4);
    fs::write(
        case.0.join("test.sv"),
        "module test(input clk,c,d,input [3:0] a,b,output [4:0] y); assign y={&a,a+b}; endmodule",
    )
    .unwrap();
    let cmd = "synth_auto -sdc test.sdc -adder hybrid";
    let log = case.run(&format!("{cmd};equiv"), true);
    assert!(log.contains("retry balanced adder hybrid k 3"), "{log}");
    let err = case.run(&format!("{cmd} -max-depth 1;write_verilog bad.v"), false);
    assert!(err.contains("no verified reduction"), "{err}");
    assert!(!case.0.join("bad.v").exists());
}
