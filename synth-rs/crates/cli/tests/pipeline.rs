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
