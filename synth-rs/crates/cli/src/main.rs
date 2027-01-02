//! Script interface to the word, bit, AIG and mapped synthesis pipeline.
mod aig;
mod auto;
mod enables;
mod frontend;
mod mapped;
mod paths;
mod profile;
mod sequential;
mod storage;
mod timing;
use passes::equiv::sat::Limits;
use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::Arc;

const USAGE: &str = "\
synth-rs - Rust RTL synthesis tool (word, bit, AIG and standard-cell mapping)

USAGE:
    synth-rs -h | --help
    synth-rs --version
    synth-rs [--cover-cache DIR] [--proof-jobs N [--memory-mib N]] [--profile | --trace] -p \"<script>\"

OPTIONS:
    -h, --help       Print this usage information
    --version        Print version information
    --cover-cache DIR  Reuse explicit techmap selections, always rerun proofs
    --proof-jobs N   Prepare large AIG proof cuts concurrently (default 1)
    --memory-mib N   Estimated proof workspace allowance in MiB
    --trace          Report nested pass and worker spans to stderr
    --profile        Report command and SAT query timings to stderr
    -p <script>      Execute semicolon-separated commands

COMMANDS:
    read_verilog <file>   Append a SystemVerilog file before synthesis
    report_paths [N|all] [-depth]  Rank advisory setup and hold paths before mapping
    synth [-frontend direct|native|slang] [-top <name> [-assume-reset <port> high|low]]
                          direct (default) uses the original Rust lowering
                          direct only: [-reduction balanced|csa31|csa63] without reset
                          native uses Rust through Typed RTL
                          slang uses Typed RTL (requires feature slang)
                          slang only: [-I DIR]... [-D NAME[=VALUE]]...
                          [-P NAME=INTEGER]... [-unit file|single] [-std 2017|2023]
                          -settled (slang only) checks settled combinational values
                          -assume-domain <clock> <reset> high|low per domain (typed)
                          -assume-reset proves startup independence after reset
                          -case-reset <port> high|low enables Typed RTL case induction after asynchronous reset
    synth_auto [-jobs N] [-memory-mib N] [-top name] [-adder auto|ripple|prefix|hybrid|shared] [-objective area|depth|slack] [-sdc FILE] [-max-area A] [-max-depth N]
                          -sdc requires nonnegative setup slack for all timed paths
                          Select a proved direct reduction using the loaded library
                          and leave the best mapped design active (default area)
    bitblast [-adder ripple|prefix|hybrid|shared]  Lower word logic to gates
    prune_state           Prove and remove unobservable registers
    normalize_ff [-guarded]  Prove and extract enables from feedback muxes
    fsm                   Inspect a synchronous binary state machine
    onehot [depth]        Prove and recode after reset (default 16 trace steps)
    seqcheck [depth] [reset|arbitrary]
                          Compare bit traces against bitblast at a fixed depth
    const_prop            Simplify constants and aliases after bitblast
    dce                   Remove dead combinational logic after bitblast
    hashing               Share identical combinational gates after bitblast
    aig                   Start or restart an AIG from the retained bit design
    balance               Reassociate AND trees to reduce depth
    rewrite               Replace profitable four-leaf cuts
    sweep                 Merge SAT-proven equivalent nodes
    cuts [k]              Count AIG cuts by size (1 to 4, default 4)
    read_liberty [-comb] <file>   Load library or select combinational cells
    techmap [k] [-storage FILE | -infer-enables | -sdc FILE [-max-area A] [-recover-area] [-jobs N] [-memory-mib N]]
                          Map by area or optimize setup slack with optional area recovery
    read_sdc <file>       Bind single-clock constraints after techmap
    report_timing [n]     Pre-layout setup analysis, worst n paths (default 5)
    report_area           Report mapped cell counts and area by type
    optimize_timing       Rematch critical paths across verified k=2..4 covers
    equiv                 Check the active design against the original bitblast result
    sat_limits <decisions> <conflicts> <learned_literals>
                          Set per-query budgets for subsequent checks
    stat                  Report source, word, bit, AIG, mapped area and proof statistics
    write_verilog [-ram] <file>  Write structural mapped or unmapped simulation Verilog

Bit, AIG and mapped transformations require UNSAT before updating the design.
Use bitblast to restart in bit mode after aig.
Scripts are split on ';'. Empty statements are ignored. Quoting, escapes,
comments, and variable expansion are unsupported. Exit codes: 0
success, 1 command error, 2 usage error.";

/// In-memory script session.
#[derive(Default)]
struct Design {
    cache: Option<passes::techmap::CoverCache>,
    sources: Vec<(String, String)>,
    net: Option<ir::WordNetlist>,
    latches: Vec<rtl_lower::Latch>,
    srams: Vec<rtl_lower::Sram>,
    reset: Option<String>,
    case_reset: bool,
    settled: bool,
    bits: Option<BitDesign>,
    library: Option<techlib::TechLibrary>,
    limits: Limits,
}

struct BitDesign {
    original: Arc<ir::BitNetlist>,
    net: Arc<ir::BitNetlist>,
    lowering: passes::BitLowerStats,
    controls: Option<passes::ProofStats>,
    history: Vec<passes::PassStats>,
    sequential: sequential::History,
    aig: Option<aig::Active>,
    mapped: Option<mapped::Active>,
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let code = match args.as_slice() {
        [option, path, tail @ ..]
            if option == "--cover-cache"
                && !path.is_empty()
                && !path.starts_with('-')
                && !tail.is_empty() =>
        {
            run(tail, Some(path))
        }
        [option, ..] if option == "--cover-cache" => {
            eprintln!("error: E_CLI: --cover-cache requires a directory and script");
            2
        }
        _ => run(&args, None),
    };
    process::exit(code);
}

fn run(args: &[String], cache: Option<&str>) -> i32 {
    if args.is_empty() {
        eprintln!("error: E_CLI: no arguments given");
        eprintln!("{}", USAGE);
        return 2;
    }

    if args[0] == "--proof-jobs" {
        let positive = |i| {
            args.get(i)
                .and_then(|s: &String| s.parse::<std::num::NonZeroUsize>().ok())
                .map(usize::from)
        };
        let Some(jobs) = positive(1) else {
            eprintln!("error: E_CLI: --proof-jobs requires a positive integer");
            return 2;
        };
        let (memory, skip) = if args.get(2).is_some_and(|s| s == "--memory-mib") {
            let Some(mib) = positive(3) else {
                eprintln!("error: E_CLI: --memory-mib requires a positive integer");
                return 2;
            };
            (Some(mib), 4)
        } else {
            (None, 2)
        };
        if !matches!(
            args.get(skip).map(String::as_str),
            Some("-p" | "--trace" | "--profile")
        ) {
            eprintln!("error: E_CLI: expected script after --proof-jobs");
            return 2;
        }
        return passes::budget::with_proof_jobs(jobs, memory, || run(&args[skip..], cache));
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
            execute_script(&args[1], false, cache)
        }
        "--trace" if args.len() == 3 && args[1] == "-p" => {
            ir::trace::enable();
            let _script = ir::trace::enter("script", args[2].len());
            execute_script(&args[2], false, cache)
        }
        "--profile" if args.len() == 3 && args[1] == "-p" => execute_script(&args[2], true, cache),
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

fn execute_script(script: &str, profile: bool, cache: Option<&str>) -> i32 {
    let mut design = Design::default();
    if let Some(dir) = cache {
        match passes::techmap::CoverCache::new(dir.into()) {
            Ok(c) => design.cache = Some(c),
            Err(e) => {
                eprintln!("error: E_IO: --cover-cache {dir}: {e}");
                return 1;
            }
        }
    }
    let mut index = 0;
    for raw in script.split(';') {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        index += 1;
        if let Some(cache) = &mut design.cache {
            cache.observe("command", line.as_bytes());
        }
        let _command = ir::trace::enter(line.split_whitespace().next().unwrap(), index);
        let result = if profile {
            profile::command(index, line, &mut design)
        } else {
            execute_command(line, &mut design)
        };
        if let Err(err) = result {
            eprintln!("error: {}", err);
            return 1;
        }
    }
    if index == 0 {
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

    if (!design.latches.is_empty() || !design.srams.is_empty())
        && matches!(
            verb,
            "read_sdc"
                | "report_timing"
                | "optimize_timing"
                | "seqcheck"
                | "onehot"
                | "fsm"
                | "prune_state"
                | "normalize_ff"
        )
    {
        let code = if design.srams.is_empty() {
            "E_LATCH"
        } else {
            "E_MEMORY"
        };
        return Err(format!("{code}: {verb} requires an edge-only design"));
    }
    match verb {
        "read_verilog" => cmd_read_verilog(&args, design),
        "report_paths" => paths::report(&args, design),
        "read_liberty" => mapped::load(&args, design),
        "techmap" => mapped::map(&args, design),
        "read_sdc" | "report_timing" | "report_area" | "optimize_timing" => {
            timing::command(verb, &args, design)
        }
        "synth_auto" => auto::select(&args, design),
        "synth" => cmd_synth(&args, design),
        "bitblast" | "const_prop" | "dce" | "hashing" => cmd_bit(verb, &args, design),
        "aig" | "balance" | "rewrite" | "sweep" | "cuts" => aig::command(verb, &args, design),
        "prune_state" | "normalize_ff" | "fsm" | "onehot" | "seqcheck" => {
            sequential::command(verb, &args, design)
        }
        "sat_limits" => cmd_sat_limits(&args, design),
        "equiv" => cmd_equiv(&args, design),
        "stat" => cmd_stat(&args, design),
        "write_verilog" => cmd_write_verilog(&args, design),
        _ => Err(format!("E_CLI: unknown command '{}'", verb)),
    }
}

fn cmd_read_verilog(args: &[&str], design: &mut Design) -> Result<(), String> {
    if args.len() != 1 {
        return Err("E_CLI: usage: read_verilog <file>".to_string());
    }
    if design.net.is_some() {
        return Err("E_CLI: read_verilog must precede synthesis".to_string());
    }
    let path = args[0];
    let source = fs::read_to_string(path)
        .map_err(|err| format!("E_IO: read_verilog: cannot read '{}': {}", path, err))?;
    let bytes = source.len();
    if let Some(cache) = &mut design.cache {
        cache.observe("source", source.as_bytes());
    }
    design.sources.push((path.to_string(), source));
    println!("read_verilog: loaded '{}' ({} bytes)", path, bytes);
    Ok(())
}

const SETTLED: &str =
    "Settled combinational values only. Binary inputs, no timing or strength equivalence.";

fn cmd_synth(args: &[&str], design: &mut Design) -> Result<(), String> {
    let _span = ir::trace::enter("synthesis", design.sources.len());
    let frontend::ResultNet {
        net,
        proof,
        case_reset,
        memory_proof,
        latches,
        srams,
        settled,
    } = frontend::synthesize(args, design)?;
    if let (Some(mem), Some(stats)) = (&net.module.memory, memory_proof) {
        println!(
            "memory: entries {} read-first registers {} proof {}",
            mem.entries.len(),
            stats.registers,
            stats.proof
        );
        print_proof(stats.proof_stats);
    }
    println!("synth: validated word netlist for '{}'", net.module.name);
    if let Some(p) = &proof {
        println!("reset: {}", p);
    }
    if settled {
        println!("{SETTLED}");
    }
    if !latches.is_empty() {
        let gates = latches.iter().filter(|l| l.gated_clock.is_some()).count();
        println!(
            "storage: {} transparent latches, {gates} integrated clock gates. Logic proofs and statistics exclude transparent storage.",
            latches.len()
        );
    }
    for l in &latches {
        let phase = if l.active == ir::Polarity::High {
            "high"
        } else {
            "low"
        };
        let gate = if l.gated_clock.is_some() {
            " integrated gate"
        } else {
            ""
        };
        println!(
            "latch: {} width {} control {} {phase}{gate}. Step proof Equivalent (UNSAT)",
            l.q, l.width, l.control
        );
        print_proof(l.proof);
    }
    for ram in &srams {
        println!(
            "sram: {} {}x{} clock {} registered read, bit mask. Step proof Equivalent (UNSAT)",
            ram.name, ram.depth, ram.width, ram.clock
        );
        print_proof(ram.proof);
    }
    design.srams = srams;
    design.latches = latches;
    design.settled = settled;
    design.reset = proof;
    design.case_reset = case_reset;
    design.net = Some(net);
    design.bits = None;
    Ok(())
}

fn cmd_bit(verb: &str, args: &[&str], design: &mut Design) -> Result<(), String> {
    let _span = ir::trace::enter("bit.command", 0);
    let adder = match (verb, args) {
        (_, []) | ("bitblast", ["-adder", "ripple"]) => passes::Adder::Ripple,
        ("bitblast", ["-adder", "prefix"]) => passes::Adder::Prefix,
        ("bitblast", ["-adder", "hybrid"]) => passes::Adder::Hybrid,
        ("bitblast", ["-adder", "shared"]) => passes::Adder::Shared,
        _ => return Err(format!("E_CLI: usage: {verb}")),
    };
    let pass = match verb {
        "bitblast" => {
            let word = design
                .net
                .as_ref()
                .ok_or("E_CLI: bitblast requires a successful synth")?;
            let (net, lowering) = passes::BitLowerPass::default()
                .run_with_adder(word, design.limits, adder)
                .map_err(|e| e.to_string())?;
            let (net, controls) = if design.reset.is_some() && !design.case_reset {
                let (plain, stats) = passes::sequential::lower_sync_controls(&net, design.limits)
                    .map_err(|e| e.to_string())?;
                println!("sync controls: arbitrary-state outputs and effective loads UNSAT");
                (plain, Some(stats))
            } else {
                (net, None)
            };
            let net = Arc::new(net);
            design.bits = Some(BitDesign {
                original: Arc::clone(&net),
                net,
                lowering,
                controls,
                history: Vec::new(),
                sequential: Default::default(),
                aig: None,
                mapped: None,
            });
            return Ok(());
        }
        "const_prop" => passes::const_prop_with_limits,
        "dce" => passes::dce_with_limits,
        "hashing" => passes::hashing_with_limits,
        _ => unreachable!(),
    };
    let bits = design
        .bits
        .as_mut()
        .ok_or_else(|| format!("E_CLI: {verb} requires bitblast"))?;
    if bits.aig.is_some() {
        return Err(format!(
            "E_CLI: {verb} requires bit mode, use bitblast to restart"
        ));
    }
    let (net, stats) = pass(&bits.net, design.limits).map_err(|e| e.to_string())?;
    bits.net = Arc::new(net);
    bits.history.push(stats);
    Ok(())
}

fn cmd_sat_limits(args: &[&str], design: &mut Design) -> Result<(), String> {
    let [decisions, conflicts, literals] = args else {
        return Err("E_CLI: usage: sat_limits <decisions> <conflicts> <learned_literals>".into());
    };
    let parse = |s: &str| {
        s.parse::<usize>()
            .map_err(|_| format!("E_CLI: invalid SAT budget '{s}'"))
    };
    design.limits = Limits {
        max_decisions: parse(decisions)?,
        max_conflicts: parse(conflicts)?,
        max_learned_literals: parse(literals)?,
    };
    Ok(())
}

fn cmd_equiv(args: &[&str], design: &Design) -> Result<(), String> {
    if !args.is_empty() {
        return Err("E_CLI: usage: equiv".into());
    }
    let bits = design
        .bits
        .as_ref()
        .ok_or("E_CLI: equiv requires bitblast")?;
    let reference = sequential::reference(bits, design.limits)?;
    let (target, result) = match (&bits.mapped, &bits.aig) {
        (Some(mapped), _) => (
            "active mapped",
            passes::techmap::require_mapped_equivalent(
                reference,
                &mapped.net,
                design.library.as_ref().expect("mapped library"),
                design.limits,
            ),
        ),
        (_, Some(active)) => (
            "active AIG",
            passes::aig::require_aig_equivalent(reference, &active.graph, design.limits),
        ),
        (_, None) => (
            "active",
            passes::require_equivalent(reference, &bits.net, design.limits),
        ),
    };
    let proof = result.map_err(|e| format!("equiv: {e}"))?;
    let from = if bits.sequential.base.is_some() {
        "proved sequential boundary"
    } else {
        "bitblast"
    };
    println!("equiv: {from} -> {target} proof Equivalent (UNSAT)");
    print_proof(proof);
    Ok(())
}

fn print_proof(proof: passes::ProofStats) {
    if proof.partitions > 0 {
        println!(
            "  partitions: {} reused {} shared SAT budget",
            proof.partitions, proof.reused
        );
    }
    let s = proof.search;
    let l = proof.limits;
    println!(
        "  SAT: sources {} observables {} variables {} clauses {}",
        proof.sources, proof.observables, proof.variables, proof.clauses
    );
    println!("  search: decisions {}/{} conflicts {}/{} learned_literals {}/{} learned_clauses {} nonchronological_jumps {}",
        s.decisions, l.max_decisions, s.conflicts, l.max_conflicts, s.learned_literals, l.max_learned_literals, s.learned_clauses, s.nonchronological_jumps);
    println!(
        "  propagation: implications {} watch_visits {} watch_moves {}",
        s.implications, s.watch_visits, s.watch_moves
    );
}

fn reset_summary(p: &passes::sequential::ResetProof) -> String {
    let level = if p.active == ir::Polarity::High {
        "high"
    } else {
        "low"
    };
    let relation = p
        .guard
        .as_ref()
        .map_or("all state equal".to_owned(), |name| {
            format!("unreset state equal when {name} != 0")
        });
    format!("assume {} {level} on first posedge {}. All outputs proven from that edge. {relation}. Attempts {}. Base, observation, step UNSAT",p.reset,p.clock,p.attempts)
}

fn cmd_stat(args: &[&str], design: &Design) -> Result<(), String> {
    if !args.is_empty() {
        return Err("E_CLI: usage: stat".to_string());
    }
    if design.sources.is_empty() {
        return Err("E_CLI: stat requires a loaded source (run read_verilog first)".to_string());
    };
    if let Some(p) = &design.reset {
        println!("reset contract: {}", p);
    }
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
    if let Some(bits) = &design.bits {
        let l = bits.lowering;
        println!(
            "bitblast: word cells {} bits {} -> bit cells {} bits {} registers {} depth {} max_bits {} proof {}",
            l.word_cells, l.word_bits, l.bit_cells, l.bits, l.registers, l.depth, l.options.max_bits, l.proof
        );
        print_proof(l.proof_stats);
        if let Some(p) = bits.controls {
            println!(
                "sync controls: {} observables, {} decisions, {} conflicts, effective loads UNSAT",
                p.observables, p.search.decisions, p.search.conflicts
            );
        }
        for stats in &bits.history {
            let (a, b) = (stats.before, stats.after);
            println!("{}: cells {} -> {} bits {} -> {} registers {} -> {} depth {} -> {} changes {} proof {}",
                stats.pass, a.cells, b.cells, a.bits, b.bits, a.registers, b.registers,
                a.depth, b.depth, stats.changes, stats.proof);
            print_proof(stats.proof_stats);
        }
        bits.sequential.report();
        if let Some(active) = &bits.aig {
            active.print_stats();
        }
        if let Some(mapped) = &bits.mapped {
            mapped.print_stats();
        }
    }
    for (name, source) in &design.sources {
        let stats = ir::source_stats(source);
        println!(
            "source: {} ({} bytes, {} lines)",
            name, stats.bytes, stats.lines
        );
    }
    Ok(())
}

fn cmd_write_verilog(args: &[&str], design: &Design) -> Result<(), String> {
    let (ram, path) = match args {
        ["-ram", path] if design.bits.is_none() => (true, *path),
        ["-ram", _] => return Err("E_CLI: -ram requires word stage".into()),
        [path] if *path != "-ram" => (false, *path),
        _ => return Err("E_CLI: usage: write_verilog [-ram] <file>".into()),
    };
    let net = design
        .net
        .as_ref()
        .ok_or("E_CLI: write_verilog requires a successful synth")?;
    let mut output = match &design.bits {
        Some(bits) => match (&bits.mapped, &bits.aig) {
            (Some(mapped), _) => emit::emit_mapped_verilog(
                &mapped.net,
                design.library.as_ref().expect("mapped library"),
            ),
            (_, Some(active)) => emit::emit_aig_verilog(&bits.net, &active.graph),
            (_, None) => emit::emit_bit_verilog(&bits.net),
        },
        None if ram => emit::emit_ram_verilog(net),
        None => emit::emit_verilog(net),
    }
    .map_err(|e| e.to_string())?;
    if !design.latches.is_empty() || !design.srams.is_empty() {
        let binding = design
            .bits
            .as_ref()
            .and_then(|b| b.mapped.as_ref())
            .and_then(|m| m.storage.as_ref());
        output = storage::wrap(net, &design.latches, &design.srams, output, binding)?;
    }
    if let Some(sdc) = design
        .bits
        .as_ref()
        .and_then(|b| b.mapped.as_ref())
        .and_then(|m| m.constraints.as_ref())
    {
        timing::annotate(&mut output, sdc);
    }
    if let Some(p) = &design.reset {
        output.insert_str(0, &format!("// {}\n", p));
    }
    if design.settled {
        output.insert_str(0, &format!("// {SETTLED}\n"));
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_checks_preserve_session() {
        let mut design = Design {
            sources: vec![(
                "test.sv".into(),
                "module m(input a,b,output y); assign y=a&b; endmodule".into(),
            )],
            ..Design::default()
        };
        for cmd in ["synth", "bitblast", "const_prop", "sat_limits 0 100 100"] {
            execute_command(cmd, &mut design).unwrap();
        }
        let previous = design.bits.as_ref().unwrap();
        let net = Arc::clone(&previous.net);
        let original = Arc::clone(&previous.original);
        let history = previous.history.clone();
        let limits = design.limits;
        assert!(execute_command("sat_limits 1 2 bad", &mut design).is_err());
        assert_eq!(design.limits, limits);
        for cmd in ["bitblast", "const_prop", "dce", "hashing", "equiv"] {
            let error = execute_command(cmd, &mut design).unwrap_err();
            assert!(error.contains("E_LIMIT") && error.contains(cmd), "{error}");
            let active = design.bits.as_ref().unwrap();
            assert!(Arc::ptr_eq(&active.net, &net));
            assert!(Arc::ptr_eq(&active.original, &original));
            assert_eq!(active.history, history);
        }
        execute_command("sat_limits 100 100 100", &mut design).unwrap();
        execute_command("equiv", &mut design).unwrap();
    }

    #[test]
    fn aig_queries_and_failures_preserve_graph_and_history() {
        let mut d = Design {
            sources: vec![(
                "m.sv".into(),
                "module m(input a,b,output y); assign y=a&b; endmodule".into(),
            )],
            ..Design::default()
        };
        for cmd in [
            "synth",
            "bitblast",
            "aig",
            "balance",
            "rewrite",
            "sweep",
            "sat_limits 0 100 100",
        ] {
            execute_command(cmd, &mut d).unwrap();
        }
        let old = d.bits.as_ref().unwrap().aig.clone();
        for cmd in ["aig", "balance", "rewrite", "sweep", "equiv"] {
            let err = execute_command(cmd, &mut d).unwrap_err();
            assert!(err.contains("E_LIMIT") && err.contains(cmd), "{err}");
            assert_eq!(d.bits.as_ref().unwrap().aig, old);
        }
        for cmd in ["cuts", "cuts 1", "stat", "sat_limits 100 100 100", "equiv"] {
            execute_command(cmd, &mut d).unwrap();
            assert_eq!(d.bits.as_ref().unwrap().aig, old);
        }
    }
}
