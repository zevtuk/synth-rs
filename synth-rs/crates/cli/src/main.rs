//! `synth-rs` command shell (M0).
//!
//! M0 provides a small standard-library-only command shell around an
//! in-memory design state. `synth` is a stub and `write_verilog` is a
//! byte-exact identity passthrough of the loaded source text.
//!
//! The normative M0 behavior is defined in
//! `docs/synth-rs/IR_SPEC.md` section 9.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;

const USAGE: &str = "\
synth-rs - Rust RTL synthesis tool (M0 skeleton)

USAGE:
    synth-rs -h | --help
    synth-rs --version
    synth-rs -p \"<script>\"

OPTIONS:
    -h, --help       Print this usage information
    --version        Print version information
    -p <script>      Execute semicolon-separated commands

COMMANDS:
    read_verilog <file>   Read a SystemVerilog file into the design state
    synth                 M0 stub: requires a loaded source; records synth ran
    stat                  Print M0 placeholder statistics (requires loaded source)
    write_verilog <file>  M0 byte-exact identity passthrough (requires synth)

Scripts are split on ';'. Empty statements are ignored. Quoting, escapes,
comments, and variable expansion are not supported at M0. Exit codes: 0
success, 1 E_CLI/E_IO command error, 2 usage error.";

/// In-memory design state held by the M0 command shell.
#[derive(Default)]
struct Design {
    source: Option<String>,
    filename: Option<String>,
    synthesized: bool,
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let code = run(&args);
    process::exit(code);
}

fn run(args: &[String]) -> i32 {
    if args.is_empty() {
        eprintln!("error: E_CLI: no arguments given");
        eprintln!("{}", USAGE);
        return 2;
    }

    match args[0].as_str() {
        "-h" | "--help" => {
            println!("{}", USAGE);
            0
        }
        "--version" => {
            println!("synth-rs {}", env!("CARGO_PKG_VERSION"));
            0
        }
        "-p" => {
            if args.len() != 2 {
                eprintln!("error: E_CLI: -p requires exactly one script argument");
                return 2;
            }
            execute_script(&args[1])
        }
        other => {
            if other.starts_with('-') {
                eprintln!("error: E_CLI: unknown option '{}'", other);
            } else {
                eprintln!("error: E_CLI: unexpected argument '{}'", other);
            }
            eprintln!("{}", USAGE);
            2
        }
    }
}

fn execute_script(script: &str) -> i32 {
    let mut design = Design::default();
    let mut saw_statement = false;
    for raw in script.split(';') {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        saw_statement = true;
        if let Err(err) = execute_command(line, &mut design) {
            eprintln!("error: {}", err);
            return 1;
        }
    }
    if !saw_statement {
        eprintln!("error: E_CLI: empty script");
        return 1;
    }
    0
}

fn execute_command(line: &str, design: &mut Design) -> Result<(), String> {
    let mut parts = line.split_whitespace();
    let verb = match parts.next() {
        Some(verb) => verb,
        None => return Ok(()),
    };
    let args: Vec<&str> = parts.collect();

    match verb {
        "read_verilog" => cmd_read_verilog(&args, design),
        "synth" => cmd_synth(&args, design),
        "stat" => cmd_stat(&args, design),
        "write_verilog" => cmd_write_verilog(&args, design),
        _ => Err(format!("E_CLI: unknown command '{}'", verb)),
    }
}

fn cmd_read_verilog(args: &[&str], design: &mut Design) -> Result<(), String> {
    if args.len() != 1 {
        return Err("E_CLI: usage: read_verilog <file>".to_string());
    }
    if design.source.is_some() {
        return Err("E_CLI: only one read_verilog is allowed per session".to_string());
    }
    let path = args[0];
    let source = fs::read_to_string(path)
        .map_err(|err| format!("E_IO: read_verilog: cannot read '{}': {}", path, err))?;
    let bytes = source.len();
    design.source = Some(source);
    design.filename = Some(path.to_string());
    println!("read_verilog: loaded '{}' ({} bytes)", path, bytes);
    Ok(())
}

fn cmd_synth(args: &[&str], design: &mut Design) -> Result<(), String> {
    if !args.is_empty() {
        return Err("E_CLI: usage: synth".to_string());
    }
    if design.source.is_none() {
        return Err("E_CLI: synth requires a loaded source (run read_verilog first)".to_string());
    }
    design.synthesized = true;
    println!("synth: synthesis is not implemented at M0 (stub); design unchanged");
    Ok(())
}

fn cmd_stat(args: &[&str], design: &Design) -> Result<(), String> {
    if !args.is_empty() {
        return Err("E_CLI: usage: stat".to_string());
    }
    let (Some(name), Some(source)) = (&design.filename, &design.source) else {
        return Err("E_CLI: stat requires a loaded source (run read_verilog first)".to_string());
    };
    println!("M0: no elaborated netlist");
    let stats = ir::source_stats(source);
    println!(
        "source: {} ({} bytes, {} lines)",
        name, stats.bytes, stats.lines
    );
    Ok(())
}

fn cmd_write_verilog(args: &[&str], design: &Design) -> Result<(), String> {
    if args.len() != 1 {
        return Err("E_CLI: usage: write_verilog <file>".to_string());
    }
    let source = match &design.source {
        Some(source) => source,
        None => {
            return Err(
                "E_CLI: write_verilog requires a loaded source (run read_verilog first)"
                    .to_string(),
            )
        }
    };
    if !design.synthesized {
        return Err("E_CLI: write_verilog requires synth to have succeeded first".to_string());
    }
    let path = args[0];
    let out_path = Path::new(path);
    let file_name = match out_path.file_name() {
        Some(name) => name,
        None => return Err(format!("E_IO: write_verilog: invalid output path '{}'", path)),
    };
    let parent: PathBuf = match out_path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };

    // M0 harness placeholder: identity passthrough of the stored source text.
    let output = emit::emit_verilog(source);

    // Write through a sibling temporary file and rename so a failure never
    // leaves a partial/new target file behind. Parent directories are not
    // created (IR_SPEC section 9.1).
    let tmp_path = parent.join(format!(
        ".{}.{}.tmp",
        file_name.to_string_lossy(),
        process::id()
    ));
    if let Err(err) = fs::write(&tmp_path, output.as_bytes()) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!(
            "E_IO: write_verilog: cannot write '{}': {}",
            path, err
        ));
    }
    if let Err(err) = fs::rename(&tmp_path, out_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!(
            "E_IO: write_verilog: cannot write '{}': {}",
            path, err
        ));
    }
    println!("write_verilog: wrote '{}' ({} bytes)", path, output.len());
    Ok(())
}
