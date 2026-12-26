//! Compare the normalized tables and FF metadata with independent RTL.
use std::{fmt::Write, fs, process::Command};
use techlib::*;

fn check(tb: &mut String, cell: &CellModel, pin: &str, row: usize, expected: bool) {
    let name = &cell.name;
    writeln!(tb,"    i_{name} = {row}; #1; if (o_{name}_{pin} !== 1'b{}) $fatal(1, \"{name}.{pin} row {row}\");",u8::from(expected)).unwrap();
}

fn transitions(tb: &mut String, c: &CellModel, ff: &FfModel) {
    let bit = |pin: &str| 1usize << c.input_pins.iter().position(|p| p == pin).unwrap();
    let clk = bit(&ff.clock_pin);
    let data = bit(&ff.data_pin);
    let idle = if ff.clock_edge == Edge::Posedge {
        0
    } else {
        clk
    };
    let mut load = idle;
    if let Some(e) = &ff.enable {
        if e.active == Polarity::High {
            load |= bit(&e.pin);
        }
    }
    if let Some(r) = &ff.reset {
        if r.active == Polarity::Low {
            load |= bit(&r.pin);
        }
    }
    let name = &c.name;
    for prev in [false, true] {
        let init = load | if prev { data } else { 0 };
        for row in 0..1 << c.input_pins.len() {
            if row & clk != idle {
                continue;
            }
            // Establish arbitrary previous state, then change controls away from the edge.
            writeln!(tb, "    i_{name} = {init}; #1;").unwrap();
            let mut sample = |inputs, value| check(tb, c, &ff.state_pin, inputs, value);
            sample(init ^ clk, prev);
            sample(init, prev);
            let active = |pin: &str, polarity: Polarity| {
                (row & bit(pin) != 0) == (polarity == Polarity::High)
            };
            let reset = ff.reset.as_ref().filter(|r| active(&r.pin, r.active));
            sample(
                row,
                reset
                    .filter(|r| r.kind == ResetKind::Async)
                    .map_or(prev, |r| r.value),
            );
            let hold = ff
                .enable
                .as_ref()
                .is_some_and(|e| !active(&e.pin, e.active));
            let next = reset.map_or(if hold { prev } else { row & data != 0 }, |r| r.value);
            sample(row ^ clk, next);
        }
    }
}

#[test]
#[ignore = "requires iverilog and vvp"]
fn educational_library_matches_verilog() {
    let lib = parse_liberty(
        "educational.lib",
        include_str!("../../../examples/techlib/educational.lib"),
    )
    .unwrap();
    let mut tb = String::from("module tb;\n");
    let mut body = String::from("  initial begin\n");
    for c in &lib.cells {
        let name = &c.name;
        let n = c.input_pins.len();
        let mut ports = vec![];
        if n > 0 {
            writeln!(tb, "  reg [{}:0] i_{name};", n - 1).unwrap();
            for (i, pin) in c.input_pins.iter().enumerate() {
                ports.push(format!(".{pin}(i_{name}[{i}])"));
            }
        }
        for o in &c.output_pins {
            let pin = &o.name;
            writeln!(tb, "  wire o_{name}_{pin};").unwrap();
            ports.push(format!(".{pin}(o_{name}_{pin})"));
            if let Some(table) = &o.function {
                for (row, b) in table.bytes().enumerate() {
                    if n == 0 {
                        writeln!(
                            body,
                            "    #1; if (o_{name}_{pin} !== 1'b{}) $fatal(1,\"{name}\");",
                            b as char
                        )
                        .unwrap();
                    } else {
                        check(&mut body, c, pin, row, b == b'1');
                    }
                }
            }
        }
        writeln!(tb, "  {name} u_{name}({});", ports.join(", ")).unwrap();
        if let Some(ff) = &c.ff {
            transitions(&mut body, c, ff);
        }
    }
    tb.push_str(&body);
    tb.push_str("    $display(\"PASS\"); $finish;\n  end\nendmodule\n");
    let dir = std::env::temp_dir().join(format!("techlib-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("tb.v"), tb).unwrap();
    let rtl = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/techlib/educational.v"
    );
    let compile = Command::new("iverilog")
        .current_dir(&dir)
        .args(["-g2012", "-s", "tb", "-o", "sim", rtl, "tb.v"])
        .output()
        .unwrap();
    assert!(
        compile.status.success(),
        "{}",
        String::from_utf8_lossy(&compile.stderr)
    );
    let sim = Command::new("vvp")
        .current_dir(&dir)
        .arg("sim")
        .output()
        .unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert!(
        sim.status.success() && sim.stdout.starts_with(b"PASS"),
        "{sim:?}"
    );
}
