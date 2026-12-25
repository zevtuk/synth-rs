//! Script interface to the M2 word-level synthesis pipeline.
use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process;

const USAGE: &str = "\
synth-rs - Rust RTL synthesis tool (word-level simulation)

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
    synth [-top <name>]   Elaborate and validate one top (required for multiple modules)
    stat                  Report source and word-level statistics
    write_verilog <file>  Write unmapped simulation Verilog after synth

Scripts are split on ';'. Empty statements are ignored. Quoting, escapes,
comments, and variable expansion are unsupported. Exit codes: 0
success, 1 command error, 2 usage error.";

/// In-memory script session.
#[derive(Default)]
struct Design {
    source: Option<String>,
    filename: Option<String>,
    net: Option<ir::WordNetlist>,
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
    let top = match args {
        [] => None,
        ["-top", name] => Some(*name),
        _ => return Err("E_CLI: usage: synth [-top <name>]".into()),
    };
    let (Some(source), Some(path)) = (&design.source, &design.filename) else {
        return Err("E_CLI: synth requires a loaded source (run read_verilog first)".into());
    };
    let ast = sv_frontend::parse_file(path, source).map_err(|e| e.to_string())?;
    let net = match top {
        Some(name) => elaborate::elaborate_top(&ast, name),
        None => elaborate::elaborate(&ast),
    }
    .map_err(|e| e.to_string())?;
    println!("synth: validated word netlist for '{}'", net.module.name);
    design.net = Some(net);
    Ok(())
}

fn cmd_stat(args: &[&str], design: &Design) -> Result<(), String> {
    if !args.is_empty() {
        return Err("E_CLI: usage: stat".to_string());
    }
    let (Some(name), Some(source)) = (&design.filename, &design.source) else {
        return Err("E_CLI: stat requires a loaded source (run read_verilog first)".to_string());
    };
    if let Some(net) = &design.net {
        let m = &net.module;
        let registers = m
            .cells
            .iter()
            .filter(|c| matches!(c.kind, ir::CellKind::Dff { .. }))
            .count();
        println!(
            "top: {}  ports: {}  signals: {}  word cells: {}  dffs: {}",
            m.name,
            m.ports.len(),
            m.signals.len(),
            m.cells.len(),
            registers
        );
    }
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
    let net = design
        .net
        .as_ref()
        .ok_or("E_CLI: write_verilog requires a successful synth")?;
    let output = emit::emit_verilog(net).map_err(|e| e.to_string())?;
    let path = args[0];
    let out_path = Path::new(path);
    let file_name = match out_path.file_name() {
        Some(name) => name,
        None => {
            return Err(format!(
                "E_IO: write_verilog: invalid output path '{}'",
                path
            ))
        }
    };
    let parent: PathBuf = match out_path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };

    // Write through a sibling temporary file and rename so a failure never
    // leaves a partial/new target file behind. Parent directories are not
    // created (IR_SPEC section 9.1).
    let tmp_path = parent.join(format!(
        ".{}.{}.tmp",
        file_name.to_string_lossy(),
        process::id()
    ));
    let mut tmp = fs::File::create_new(&tmp_path).map_err(|e| {
        format!("E_IO: write_verilog: cannot create temporary file for '{path}': {e}")
    })?;
    if let Err(err) = tmp
        .write_all(output.as_bytes())
        .and_then(|()| tmp.sync_all())
    {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!(
            "E_IO: write_verilog: cannot write '{}': {}",
            path, err
        ));
    }
    drop(tmp);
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
