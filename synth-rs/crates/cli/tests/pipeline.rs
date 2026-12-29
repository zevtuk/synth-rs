use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn script(dir: &Path, commands: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_synth-rs"))
        .current_dir(dir)
        .args(["-p", commands])
        .output()
        .unwrap()
}

fn reject(dir: &Path, commands: &str, code: &str) -> String {
    let result = script(dir, commands);
    let stderr = String::from_utf8(result.stderr).unwrap();
    assert_eq!(result.status.code(), Some(1), "{commands}");
    assert!(stderr.contains(code), "{commands}: {stderr}");
    stderr
}

#[test]
fn rejects_invalid_designs_before_writing() {
    let dir = std::env::temp_dir().join(format!("synth-negative-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let commands = "read_verilog in.sv; synth; write_verilog out.sv";
    for (body, code) in [
        ("always_comb if(clk) q=d;", "E_LATCH"),
        ("always @(*) if(clk) q=d;", "E_LATCH"),
        (
            "reg r=0; always @(posedge clk) if(rst) r<=0; else r<=d; assign q=r;",
            "E_RESET",
        ),
        ("assign q=d; assign q=clk;", "E_MULTIDRIVER"),
        ("", "E_UNDRIVEN"),
        ("assign q=~q;", "E_LOOP"),
        ("always_ff @(posedge (clk & d)) q<=d;", "E_CLOCK"),
        (
            "always_ff @(posedge clk or posedge rst) if(rst) q<=d; else q<=0;",
            "E_RESET",
        ),
        ("assign q=1'bx;", "E_UNSUPPORTED"),
        ("assign q=1'bz;", "E_UNSUPPORTED"),
        ("missing u(d,q);", "E_HIER"),
        ("assign q=d/clk;", "E_UNSUPPORTED"),
        ("assign q=;", "E_SYNTAX"),
    ] {
        fs::write(
            dir.join("in.sv"),
            format!("module m(input clk,rst,d,output logic q); {body} endmodule"),
        )
        .unwrap();
        let error = reject(&dir, commands, code);
        assert!(error.contains("in.sv:1:"), "{body}: {error}");
        assert!(!dir.join("out.sv").exists());
    }
    fs::write(dir.join("out.sv"), "previous").unwrap();
    reject(&dir, commands, "E_SYNTAX");
    assert_eq!(fs::read_to_string(dir.join("out.sv")).unwrap(), "previous");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn selects_top_and_writes_deterministically() {
    let dir = std::env::temp_dir().join(format!("synth-top-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::write(
        dir.join("in.sv"),
        include_str!("../../elaborate/tests/fixtures/bank.sv"),
    )
    .unwrap();
    for (commands, code) in [
        ("write_verilog out.sv", "E_CLI"),
        ("synth -top", "E_CLI"),
        ("synth", "E_HIER"),
        ("synth -top bad", "E_HIER"),
        ("synth -top bank; write_verilog missing/out.sv", "E_IO"),
        ("synth -top bank; write_verilog existing", "E_IO"),
    ] {
        if commands.ends_with(" existing") {
            fs::create_dir(dir.join("existing")).unwrap();
        }
        reject(&dir, &format!("read_verilog in.sv; {commands}"), code);
    }
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    let output = script(&dir, "read_verilog in.sv; synth -top bank; stat; write_verilog a.sv; synth -top bank; write_verilog b.sv");
    assert!(output.status.success(), "{:?}", output);
    let stats = String::from_utf8(output.stdout).unwrap();
    assert!(stats.contains("top: bank") && stats.contains("dffs: 4"));
    let a = fs::read_to_string(dir.join("a.sv")).unwrap();
    assert_eq!(a, fs::read_to_string(dir.join("b.sv")).unwrap());
    assert_eq!(a.matches("always @").count(), 4);
    assert!(!a.contains("generate"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "requires bash, iverilog and vvp"]
fn differential_smoke() {
    assert!(Command::new("bash")
        .arg("scripts/diff_test.sh")
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .env("SYNTH_RS", env!("CARGO_BIN_EXE_synth-rs"))
        .status()
        .unwrap()
        .success());
}

#[test]
fn bit_session_restarts_and_writes_atomically() {
    let dir = std::env::temp_dir().join(format!("synth-bits-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::write(
        dir.join("in.sv"),
        "module m(input a,b, output [1:0] y); assign y={a&b,b&a}; endmodule",
    )
    .unwrap();
    fs::write(dir.join("out.v"), "previous").unwrap();
    fs::create_dir(dir.join("existing")).unwrap();
    for verb in ["bitblast", "const_prop", "dce", "hashing"] {
        let prefix = if verb == "bitblast" {
            "read_verilog in.sv"
        } else {
            "read_verilog in.sv; synth"
        };
        reject(
            &dir,
            &format!("{prefix}; {verb}; write_verilog out.v"),
            "requires",
        );
        reject(
            &dir,
            &format!("read_verilog in.sv; synth; bitblast; {verb} extra; write_verilog out.v"),
            "usage",
        );
    }
    for path in ["existing", "missing/out.v"] {
        reject(
            &dir,
            &format!("read_verilog in.sv; synth; bitblast; hashing; write_verilog {path}"),
            "E_IO",
        );
    }
    assert_eq!(fs::read_to_string(dir.join("out.v")).unwrap(), "previous");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);
    let output = script(
        &dir,
        "read_verilog in.sv; synth; bitblast; write_verilog a.v;
        const_prop; dce; hashing; stat; write_verilog out.v;
        bitblast; stat; write_verilog b.v; const_prop; dce; hashing; write_verilog c.v;
        synth; stat; write_verilog word.v",
    );
    assert!(output.status.success(), "{output:?}");
    let stats = String::from_utf8(output.stdout).unwrap();
    assert_eq!(stats.matches("bitblast:").count(), 2);
    for verb in ["const_prop:", "dce:", "hashing:"] {
        assert_eq!(stats.matches(verb).count(), 1);
    }
    assert!(stats
        .lines()
        .any(|l| l.starts_with("hashing:") && l.contains("changes 2 proof Equivalent (UNSAT)")));
    let read = |name: &str| fs::read_to_string(dir.join(name)).unwrap();
    assert_eq!(read("a.v"), read("b.v"));
    assert_eq!(read("out.v"), read("c.v"));
    assert_ne!(read("a.v"), read("out.v"));
    assert!(read("out.v").starts_with("// synth-rs: bit-level"));
    assert!(read("word.v").starts_with("// synth-rs: word-level"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn proof_errors_stop_the_script_before_emission() {
    let dir = std::env::temp_dir().join(format!("synth-proof-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::write(
        dir.join("in.sv"),
        "module m(input a,b,output y); assign y=a&b; endmodule",
    )
    .unwrap();
    for cmd in [
        "equiv",
        "equiv extra",
        "sat_limits 1 2",
        "sat_limits 1 -2 3",
    ] {
        reject(&dir, cmd, "E_CLI");
    }
    let out = dir.join("out.sv");
    for stage in ["bitblast", "const_prop", "dce", "hashing", "equiv"] {
        let lower = if stage == "bitblast" { "" } else { "bitblast;" };
        let script=format!("read_verilog in.sv; synth; {lower} sat_limits 0 100 100; {stage}; write_verilog out.sv");
        let message = reject(&dir, &script, "E_LIMIT");
        assert!(
            message.contains(&format!("{stage} verification")),
            "{message}"
        );
        assert!(!out.exists());
        fs::write(&out, "previous").unwrap();
        reject(&dir, &script, "E_LIMIT");
        assert_eq!(fs::read_to_string(&out).unwrap(), "previous");
        fs::remove_file(&out).unwrap();
    }
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn aig_history_proofs_and_explicit_restarts() {
    let dir = std::env::temp_dir().join(format!("synth-aig-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("in.sv"),"module m(input [7:0] a, output y); assign y=a[0]&a[1]&a[2]&a[3]&a[4]&a[5]&a[6]&a[7]; endmodule").unwrap();
    let start = "read_verilog in.sv; synth; bitblast";
    let flow="aig; write_verilog lift.v; balance; cuts; cuts 2; rewrite; sweep; stat; equiv; write_verilog final.v";
    let result=script(&dir,&format!("{start}; {flow}; aig; stat; write_verilog again.v; bitblast; stat; write_verilog bits.v; aig; synth; write_verilog word.v"));
    assert!(result.status.success(), "{result:?}");
    let stats = String::from_utf8(result.stdout).unwrap();
    assert_eq!(stats.matches("aig: inputs").count(), 2);
    for name in ["balance", "rewrite", "sweep"] {
        assert_eq!(
            stats
                .lines()
                .filter(|l| l.starts_with(&format!("{name}:"))
                    && l.ends_with("proof Equivalent (UNSAT)"))
                .count(),
            1
        );
    }
    assert!(stats.contains("depth 7 -> 3"));
    assert!(stats.contains("cuts: k 4 AND roots 7 size1 7"));
    assert!(stats.contains("cuts: k 2 AND roots 7 size1 7 size2 7\n"));
    assert!(stats.contains("equiv: bitblast -> active AIG proof Equivalent (UNSAT)"));
    let read = |name: &str| fs::read_to_string(dir.join(name)).unwrap();
    assert_eq!(read("lift.v"), read("again.v"));
    assert_ne!(read("lift.v"), read("final.v"));
    assert!(read("final.v").starts_with("// synth-rs: aig-level"));
    assert!(read("bits.v").starts_with("// synth-rs: bit-level"));
    assert!(read("word.v").starts_with("// synth-rs: word-level"));
    let first = read("final.v");
    assert!(script(&dir, &format!("{start}; {flow}")).status.success());
    assert_eq!(first, read("final.v"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn aig_failures_stop_before_write() {
    let dir = std::env::temp_dir().join(format!("synth-aig-failure-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::write(
        dir.join("in.sv"),
        "module m(input a,b,output y); assign y=a&b; endmodule",
    )
    .unwrap();
    let start = "read_verilog in.sv; synth; bitblast";
    for cmd in ["balance", "rewrite", "sweep", "cuts"] {
        reject(&dir, &format!("{start}; {cmd}"), "requires aig");
    }
    reject(&dir, "read_verilog in.sv; synth; aig", "requires bitblast");
    for cmd in [
        "aig extra",
        "balance extra",
        "rewrite extra",
        "sweep extra",
        "cuts 1 2",
        "cuts bad",
        "const_prop",
        "dce",
        "hashing",
    ] {
        reject(&dir, &format!("{start}; aig; {cmd}"), "E_CLI");
    }
    for k in [0, 5] {
        reject(&dir, &format!("{start}; aig; cuts {k}"), "E_LIMIT");
    }
    for cmd in ["aig", "balance", "rewrite", "sweep", "equiv"] {
        let commands = format!("{start}; aig; sat_limits 0 100 100; {cmd}; write_verilog out.v");
        let out = dir.join("out.v");
        reject(&dir, &commands, "E_LIMIT");
        assert!(!out.exists());
        fs::write(&out, "saved").unwrap();
        reject(&dir, &commands, "E_LIMIT");
        assert_eq!(fs::read_to_string(&out).unwrap(), "saved");
        fs::remove_file(out).unwrap();
    }
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mapped_session_restarts_proves_and_preserves_targets_on_failure() {
    let dir = std::env::temp_dir().join(format!("synth-map-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::write(
        dir.join("design.sv"),
        include_str!("../../../examples/controls.sv"),
    )
    .unwrap();
    fs::write(
        dir.join("edu.lib"),
        include_str!("../../../examples/techlib/educational.lib"),
    )
    .unwrap();
    fs::write(
        dir.join("bad.lib"),
        "library(x){delay_model: table_lookup;}",
    )
    .unwrap();
    fs::write(
        dir.join("small.lib"),
        r#"library(x){cell(ONE){area:1;pin(Y){direction:output;function:"1";}}}"#,
    )
    .unwrap();
    let setup = "read_verilog design.sv; synth; bitblast";
    let load = "read_liberty edu.lib";
    let base = format!("{setup}; aig; {load}");
    fs::write(dir.join("previous.v"), "unchanged").unwrap();
    for (commands, code) in [
        ("read_liberty".into(), "E_CLI"),
        ("read_liberty missing".into(), "E_IO"),
        ("read_liberty bad.lib".into(), "E_LIB"),
        (format!("{setup}; aig; techmap"), "E_CLI"),
        (format!("{setup}; {load}; techmap"), "E_CLI"),
        (format!("{base}; techmap x"), "E_CLI"),
        (format!("{base}; techmap 5"), "E_LIMIT"),
        (format!("{base}; read_liberty small.lib; techmap"), "E_MAP"),
        (format!("{base}; sat_limits 0 100 100; techmap"), "E_LIMIT"),
        (format!("{base}; techmap; read_liberty small.lib"), "E_CLI"),
        (format!("{base}; techmap; sweep"), "E_CLI"),
        (format!("{base}; techmap; dce"), "E_CLI"),
    ] {
        reject(&dir, &format!("{commands}; write_verilog previous.v"), code);
        assert_eq!(
            fs::read_to_string(dir.join("previous.v")).unwrap(),
            "unchanged"
        );
    }
    let result=script(&dir,&format!("{load}; {setup}; aig; techmap; stat; equiv; write_verilog mapped.v;
          techmap 4; write_verilog second.v; aig; write_verilog graph.v; techmap; bitblast; write_verilog bit.v;
          aig; techmap; synth; write_verilog word.v"));
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let log = String::from_utf8(result.stdout).unwrap();
    assert!(log.contains("techmap: library educational instances 11 bits 16 registers 7 area 38.75 proof Equivalent (UNSAT)"));
    assert!(log.contains("equiv: bitblast -> active mapped proof Equivalent (UNSAT)"));
    let read = |file: &str| fs::read_to_string(dir.join(file)).unwrap();
    let mapped = read("mapped.v");
    assert_eq!(mapped, read("second.v"));
    assert!(mapped.starts_with("// synth-rs: mapped structural netlist"));
    for forbidden in ["always", "initial", "assign ", "#", "unmapped"] {
        assert!(!mapped.contains(forbidden));
    }
    for required in [
        r"\DFFEH_SET ",
        r".\CK (\clk )",
        r".\H (\hold )",
        r".\R (\arst )",
        r"\DFFN ",
        r".\SN (\srst_n )",
    ] {
        assert!(mapped.contains(required), "{required}");
    }
    for (file, stage) in [("graph.v", "aig"), ("bit.v", "bit"), ("word.v", "word")] {
        assert!(read(file).starts_with(&format!("// synth-rs: {stage}-level simulation")));
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "requires bash, iverilog and vvp"]
fn sequential_differential() {
    assert!(Command::new("bash")
        .arg("scripts/sequential_test.sh")
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .env("SYNTH_RS", env!("CARGO_BIN_EXE_synth-rs"))
        .status()
        .unwrap()
        .success());
}

#[test]
#[ignore = "requires bash, iverilog and vvp"]
fn timing_differential() {
    assert!(Command::new("bash")
        .arg("scripts/timing_test.sh")
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .env("SYNTH_RS", env!("CARGO_BIN_EXE_synth-rs"))
        .status()
        .unwrap()
        .success());
}

#[test]
fn timing_commands_require_valid_constraints_and_report_missing_paths() {
    let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let mapping="read_liberty examples/techlib/timed.lib;read_verilog examples/timing.sv;synth;bitblast;aig;techmap";
    reject(root, "report_area", "E_CLI");
    reject(root, &format!("{mapping};report_timing"), "E_CLI");
    reject(
        root,
        &format!("{mapping};read_sdc examples/timing_remap.sdc"),
        "E_SDC",
    );
    reject(
        root,
        &format!("{mapping};read_sdc examples/timing.sdc;report_timing 0"),
        "E_CLI",
    );
    reject(
        root,
        &format!(
            "{};read_sdc examples/timing.sdc",
            mapping.replace("timed.lib", "educational.lib")
        ),
        "E_LIB",
    );
    let file = std::env::temp_dir().join(format!("timing-{}.sdc", std::process::id()));
    fs::write(
        &file,
        "create_clock -period 2 clk; set_input_delay -clock clk 0 a",
    )
    .unwrap();
    let constrained = format!("{mapping};read_sdc {}", file.display());
    let out = script(root, &format!("{constrained};report_timing 1"));
    assert!(out.status.success());
    let log = String::from_utf8(out.stdout).unwrap();
    assert!(log.contains("missing input delay from b[0]"));
    assert!(log.contains("setup: INCOMPLETE"));
    assert!(!log.contains("path 2 "));
    reject(root, &format!("{constrained};optimize_timing"), "E_SDC");
    fs::write(&file, "create_clock -period 2 clk; set_load 0.5 q").unwrap();
    reject(root, &constrained, "E_LIB");
    fs::remove_file(file).unwrap();
}

#[test]
fn profiling_preserves_results_and_stops_on_limit() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let profiled = |commands: &str| {
        Command::new(env!("CARGO_BIN_EXE_synth-rs"))
            .current_dir(&dir)
            .args(["--profile", "-p", commands])
            .output()
            .unwrap()
    };
    let commands = "read_verilog and_gate.sv; ; synth; bitblast; bitblast";
    let plain = script(&dir, commands);
    let observed = profiled(commands);
    assert!(observed.status.success() && plain.status.success());
    assert_eq!(plain.stdout, observed.stdout);
    assert!(plain.stderr.is_empty());
    let records = String::from_utf8(observed.stderr).unwrap();
    assert_eq!(records.lines().count(), 8);
    for index in [3, 4] {
        assert!(records.contains(&format!("M10_PASS {index} bitblast ")));
        assert!(records.contains(&format!("M10_SAT {index} 1 UNSAT ")));
        assert!(records.contains(&format!("M10_PROP {index} 1 ")));
    }
    let failed = profiled("read_verilog and_gate.sv; synth; sat_limits 0 100 100; bitblast; stat");
    assert_eq!(failed.status.code(), Some(1));
    let records = String::from_utf8(failed.stderr).unwrap();
    assert!(records.contains(" error\nM10_SAT 4 1 E_LIMIT "));
    assert!(records.contains("error: ") && !records.contains("M10_PASS 5"));
}

#[test]
fn multiple_sources_share_declarations_but_keep_file_boundaries() {
    let dir = std::env::temp_dir().join(format!("synth-files-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let read = "read_verilog child.sv; read_verilog top.sv; synth -top top";
    fs::write(dir.join("child.sv"), "`default_nettype none\nmodule child(input a,output y); assign y=~a; endmodule // no newline").unwrap();
    fs::write(
        dir.join("top.sv"),
        "`resetall\nmodule top(input a,output y); child u(.a(a),.y(y)); endmodule",
    )
    .unwrap();
    let output = script(&dir, &format!("{read}; bitblast; equiv; stat"));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stats = String::from_utf8(output.stdout).unwrap();
    assert!(stats.find("source: child.sv").unwrap() < stats.find("source: top.sv").unwrap());
    reject(&dir, &format!("{read}; read_verilog top.sv"), "E_CLI");
    fs::write(dir.join("top.sv"), "\nmodule child(); endmodule").unwrap();
    reject(&dir, read, "top.sv:2:8: E_HIER");
    fs::write(
        dir.join("top.sv"),
        "`default_nettype wire\nmodule top(); assign missing=1'b0; endmodule",
    )
    .unwrap();
    reject(&dir, read, "E_UNDRIVEN");
    fs::write(dir.join("child.sv"), "module top();").unwrap();
    fs::write(dir.join("top.sv"), "endmodule").unwrap();
    reject(&dir, read, "child.sv:1:");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn qualified_startup_is_explicit_and_atomic() {
    let dir = std::env::temp_dir().join(format!("synth-startup-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("in.sv"),"module m(input clk,rst,d,output y); reg q=1; always @(posedge clk) if(rst) q<=0; else q<=d; assign y=q; endmodule").unwrap();
    let out = dir.join("out.v");
    fs::write(&out, "previous").unwrap();
    for (cmd, code) in [
        ("synth -top m", "E_RESET"),
        ("synth -top m -assume-reset rst low", "E_RESET"),
        ("synth -top m -assume-reset rst bad", "E_CLI"),
        (
            "sat_limits 0 0 0; synth -top m -assume-reset rst high",
            "E_LIMIT",
        ),
    ] {
        reject(
            &dir,
            &format!("read_verilog in.sv; {cmd}; write_verilog out.v"),
            code,
        );
        assert_eq!(fs::read_to_string(&out).unwrap(), "previous");
    }
    let result=script(&dir,"read_verilog in.sv; synth -top m -assume-reset rst high; write_verilog word.v; bitblast; stat; equiv; write_verilog out.v");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(String::from_utf8_lossy(&result.stdout).contains("reset contract: assume rst high"));
    for name in ["word.v", "out.v"] {
        assert!(fs::read_to_string(dir.join(name))
            .unwrap()
            .starts_with("// assume rst high on first posedge clk."));
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn frontend_selection_is_per_synth_and_checks_options() {
    let dir = std::env::temp_dir().join(format!("synth-frontends-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::write(
        dir.join("child.sv"),
        "module child(input a,output y); assign y=~a; endmodule",
    )
    .unwrap();
    fs::write(
        dir.join("top.sv"),
        "module top(input a,output y); child u(a,y); endmodule",
    )
    .unwrap();
    let read = "read_verilog child.sv; read_verilog top.sv";
    let result=script(&dir,&format!("{read}; synth -top top -frontend native; bitblast; aig; equiv; synth -frontend direct -top top; write_verilog direct.v; synth -top top; write_verilog default.v"));
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let log = String::from_utf8(result.stdout).unwrap();
    assert_eq!(log.matches("frontend: native (Typed RTL)").count(), 1);
    assert!(log.contains("Equivalent (UNSAT)"));
    assert_eq!(
        fs::read(dir.join("direct.v")).unwrap(),
        fs::read(dir.join("default.v")).unwrap()
    );
    reject(&dir, &format!("{read}; synth -frontend native"), "E_HIER");
    for options in [
        "-frontend",
        "-frontend nope",
        "-frontend native -frontend direct",
        "-top top -top top",
        "-frontend native -assume-reset rst high",
    ] {
        reject(&dir, &format!("{read}; synth {options}"), "E_CLI");
    }
    #[cfg(not(feature = "slang"))]
    reject(
        &dir,
        "read_verilog child.sv; synth -frontend slang",
        "--features slang",
    );
    #[cfg(feature = "slang")]
    {
        let result = script(
            &dir,
            &format!("{read}; synth -frontend slang -top top; bitblast; equiv"),
        );
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        fs::write(
            dir.join("bad.sv"),
            "module m(input a,output y); assign y=; endmodule",
        )
        .unwrap();
        reject(
            &dir,
            "read_verilog bad.sv; synth -frontend slang -top m",
            "E_SLANG",
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn typed_frontends_enforce_proofs_before_writing() {
    let dir = std::env::temp_dir().join(format!("synth-typed-proofs-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::write(
        dir.join("startup.sv"),
        include_str!("../../../benchmarks/r0/startup.sv"),
    )
    .unwrap();
    fs::write(
        dir.join("memory.sv"),
        include_str!("../../../examples/memory.sv"),
    )
    .unwrap();
    for frontend in [
        "native",
        #[cfg(feature = "slang")]
        "slang",
    ] {
        let mem = format!("read_verilog memory.sv; synth -frontend {frontend}");
        let init = format!("read_verilog startup.sv; synth -frontend {frontend} -top startup");
        let reset = format!("{init} -assume-reset rst high");
        for (command, code) in [
            (init, "E_RESET"),
            (format!("sat_limits 0 0 0; {reset}"), "E_LIMIT"),
            (format!("sat_limits 0 0 0; {mem}"), "E_LIMIT"),
        ] {
            reject(&dir, &format!("{command}; write_verilog bad.v"), code);
            assert!(!dir.join("bad.v").exists());
        }
        for (command, expected) in [(&mem, "memory: entries 8 read-first"), (&reset, "reset: ")] {
            let result = script(
                &dir,
                &format!("{command}; bitblast; equiv; write_verilog out.v"),
            );
            assert!(
                result.status.success(),
                "{command}: {}",
                String::from_utf8_lossy(&result.stderr)
            );
            let log = String::from_utf8(result.stdout).unwrap();
            assert!(log.contains(&format!("frontend: {frontend} (Typed RTL)")));
            assert!(log.contains(expected));
            if command == &reset {
                assert!(fs::read_to_string(dir.join("out.v"))
                    .unwrap()
                    .starts_with("// assume rst high on first posedge clk."));
            }
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(feature = "slang")]
#[test]
fn slang_project_units_and_diagnostics() {
    let dir = std::env::temp_dir().join(format!("synth-project-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let write = |name: &str, text: &str| fs::write(dir.join(name), text).unwrap();
    let read = "read_verilog first.sv; read_verilog second.sv";
    let synth = format!("{read}; synth -frontend slang");
    write("first.sv", "`define LOCAL 1\n");
    write(
        "second.sv",
        "module m(output y); assign y=`LOCAL; endmodule",
    );
    for mode in ["", " -unit file"] {
        let error = reject(&dir, &format!("{synth}{mode}"), "second.sv:1:");
        assert!(error.contains("unknown macro"), "{error}");
    }
    let shared = format!("{synth} -unit single -std 2023");
    let result = script(&dir, &shared);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    reject(
        &dir,
        "read_verilog second.sv; read_verilog first.sv; synth -frontend slang -unit single",
        "unknown macro",
    );
    reject(
        &dir,
        &format!("{shared}; synth -frontend slang"),
        "unknown macro",
    );
    reject(
        &dir,
        &format!("{synth} -D LOCAL=1; synth -frontend slang"),
        "unknown macro",
    );
    for flags in [
        "-unit file -unit single",
        "-std 2012",
        "-std 2017 -std 2023",
        "-D =1",
        "-I",
    ] {
        reject(&dir, &format!("{synth} {flags}"), "E_CLI");
    }
    reject(
        &dir,
        &format!("{read}; synth -frontend native -I inc"),
        "E_CLI",
    );
    write("first.sv", "module other(); endmodule");
    write("second.sv", "module m(); endmodule");
    reject(&dir, &synth, "expected one top");
    write("second.sv", "`include \"missing.svh\"\n");
    reject(&dir, &synth, "missing.svh");
    write(
        "second.sv",
        "`include \"outer.svh\"\nmodule m(output y);assign y=`BAD; endmodule",
    );
    write("outer.svh", "`include \"inner.svh\"\n");
    write("inner.svh", "`include \"outer.svh\"\n");
    reject(&dir, &synth, "exceeded max include depth");
    write("inner.svh", "`define BAD 1'bx\n");
    let error = reject(
        &dir,
        &format!("{synth} -top m; write_verilog bad.v"),
        "E_UNSUPPORTED",
    );
    for part in [
        "second.sv:2:",
        "expanded from BAD at inner.svh:1:",
        "included from outer.svh:1:",
        "included from second.sv:1:",
    ] {
        assert!(error.contains(part), "{error}");
    }
    assert!(!dir.join("bad.v").exists());
    write("second.sv", "`include \"outer.svh\"\n");
    write(
        "inner.svh",
        "module m(input a,output y);\n assign y=~y; endmodule",
    );
    reject(&dir, &format!("{synth} -top m"), "inner.svh:2:");
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(feature = "slang")]
#[test]
fn slang_parameter_overrides_are_checked_and_local() {
    let dir = std::env::temp_dir().join(format!("synth-parameters-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("top.sv"),
        "module m #(parameter int W=4, parameter bit B=0, parameter type T=logic)(input [W-1:0] a,output [W-1:0] y);
         localparam int L=1; assign y=B ? ~a : a; endmodule").unwrap();
    let base = "read_verilog top.sv; synth -frontend slang -top m";
    let result = script(&dir, &format!("{base} -P W=8 -P B=1; write_verilog wide.sv; synth -frontend slang; write_verilog default.sv"));
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    for (file, range) in [("wide.sv", "[7:0]"), ("default.sv", "[3:0]")] {
        assert!(fs::read_to_string(dir.join(file)).unwrap().contains(range));
    }
    for arg in ["M=1", "L=2", "T=1", "B=2"] {
        reject(
            &dir,
            &format!("{base} -P {arg}; write_verilog invalid.sv"),
            "invalid top value parameter",
        );
    }
    for arg in ["W", "W=xyz", "W=2147483648", "W=3 -P W=4"] {
        reject(&dir, &format!("{base} -P {arg}"), "E_CLI");
    }
    reject(
        &dir,
        "read_verilog top.sv; synth -frontend native -P W=3",
        "E_CLI",
    );
    assert!(!dir.join("invalid.sv").exists());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn auto_times_each_reduction_before_publication() {
    let dir = std::env::temp_dir().join(format!("synth-auto-timed-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::write(
        dir.join("timed.lib"),
        include_str!("../../../examples/techlib/timed.lib"),
    )
    .unwrap();
    fs::write(
        dir.join("count.sv"),
        "module count(input clk,input [31:0] data_i, output logic [5:0] popcount_o);
        always_comb begin popcount_o=0; for(int i=0;i<32;i++) popcount_o+=data_i[i]; end endmodule",
    )
    .unwrap();
    let sdc = |period: &str| {
        format!("create_clock -name c -period {period} [get_ports clk]\nset_input_delay -clock c 0.05 data_i\nset_output_delay -clock c 0.05 popcount_o\nset_load 0.02 popcount_o\n")
    };
    let path = dir.join("count.sdc");
    let cmd = "read_liberty timed.lib; read_verilog count.sv; synth_auto -sdc count.sdc";
    for (period, objective, expected) in [
        ("4", "area", "csa31"),
        ("4", "slack", "balanced"),
        // Extra timing batches take csa31/prefix from -72 ps to +4 ps,
        // making its smaller area eligible at this deadline.
        ("3", "area", "csa31"),
    ] {
        fs::write(&path, sdc(period)).unwrap();
        let output = script(
            &dir,
            &format!("{cmd} -objective {objective}; report_timing 1; equiv"),
        );
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let log = String::from_utf8(output.stdout).unwrap();
        assert!(
            log.contains(&format!("synth_auto: selected {expected} ")),
            "{log}"
        );
        assert!(log.contains("setup: MET"));
        if period == "3" {
            assert!(log.contains("selected csa31 area 332.5 depth 35 adder prefix"));
            assert!(log.contains("setup: MET worst slack 0.004000"));
        }
    }
    fs::write(&path, sdc("2")).unwrap();
    reject(
        &dir,
        &format!("{cmd}; write_verilog out.v"),
        "no verified reduction",
    );
    assert!(!dir.join("out.v").exists());
    fs::write(&path, "create_clock -name c -period 4 [get_ports clk]\n").unwrap();
    reject(&dir, cmd, "E_SDC");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn auto_uses_characterized_input_transition() {
    let dir = std::env::temp_dir().join(format!("synth-nldm-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::write(
        dir.join("inv.lib"),
        include_str!("../../../examples/techlib/nldm.lib"),
    )
    .unwrap();
    fs::write(
        dir.join("inv.sv"),
        "module inv(input clk,a,output y); assign y=~a; endmodule",
    )
    .unwrap();
    for (slew, arrival) in [("0.05", "0.200000"), ("0.09", "0.240000")] {
        fs::write(dir.join("inv.sdc"),format!("create_clock -name v -period 1 clk\nset_input_delay -clock v 0 a\nset_input_transition {slew} a\nset_output_delay -clock v 0 y\nset_load 0.005 y\n")).unwrap();
        let result=script(&dir,"read_liberty inv.lib; read_verilog inv.sv; synth_auto -sdc inv.sdc; report_timing 1; write_verilog gates.v");
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let log = String::from_utf8(result.stdout).unwrap();
        assert!(
            log.contains(&format!("endpoint y[0] arrival {arrival}")),
            "{log}"
        );
        assert!(log.contains("transition 0.080000000 ns"));
        let gates = fs::read_to_string(dir.join("gates.v")).unwrap();
        assert!(gates.contains(&format!("set_input_transition {slew} [get_ports a]")));
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mixed_library_import_is_explicit_and_reports_exclusions() {
    let dir = std::env::temp_dir().join(format!("synth-mixed-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let lib = include_str!("../../../examples/techlib/nldm.lib")
        .replace("cell (INV)", "cell (SKIP) { dont_use : true; } cell (INV)");
    fs::write(dir.join("mixed.lib"), lib).unwrap();
    reject(&dir, "read_liberty mixed.lib", "E_LIB");
    let result = script(&dir, "read_liberty -comb mixed.lib");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let log = String::from_utf8(result.stdout).unwrap();
    assert!(log.contains("excluded SKIP (dont_use)"));
    assert!(log.contains("read_liberty: nldm cells 1"));
    fs::remove_dir_all(dir).unwrap();
}
