//! Snapshot-based analysis. No mutable graph cache across session restarts.
use super::{mapped::Active, Design};
use passes::TechMapPass;
use std::collections::BTreeMap;
use techlib::{analyze_timing, parse_sdc, TechLibrary, TimingReport};

/// Only parser-validated identifiers and finite numbers reach these comments.
pub(super) fn annotate(output: &mut String, sdc: &techlib::TimingConstraints) {
    use std::fmt::Write;
    let clock = &sdc.clock;
    let [rise, fall] = clock.waveform_ns;
    writeln!(
        output,
        "// SDC create_clock -name {} -period {} -waveform {{{rise} {fall}}} [get_ports {}]",
        clock.name, clock.period_ns, clock.port
    )
    .unwrap();
    for (command, delays) in [
        ("set_input_delay", &sdc.input_delays_ns),
        ("set_output_delay", &sdc.output_delays_ns),
    ] {
        for (port, delay) in delays {
            writeln!(
                output,
                "// SDC {command} -clock {} {delay} [get_ports {port}]",
                clock.name
            )
            .unwrap();
        }
    }
    for (port, slew) in &sdc.input_transitions_ns {
        writeln!(
            output,
            "// SDC set_input_transition {slew} [get_ports {port}]"
        )
        .unwrap();
    }
    for (port, load) in &sdc.loads_pf {
        writeln!(output, "// SDC set_load {load} [get_ports {port}]").unwrap();
    }
}

pub(super) fn analyze(active: &Active, lib: &TechLibrary) -> Result<TimingReport, String> {
    let sdc = active
        .constraints
        .as_ref()
        .ok_or("E_CLI: timing requires read_sdc")?;
    analyze_timing(&active.net, lib, sdc).map_err(|e| e.to_string())
}

fn slack(report: &TimingReport) -> String {
    report
        .worst_slack_ns()
        .map_or_else(|| "N/A".into(), |v| format!("{v:.6}"))
}

pub(super) fn compare(old: &Active, a: &TimingReport, new: &Active, b: &TimingReport) {
    println!("remap: pre-layout k {} -> {} area {} -> {} worst slack {} -> {} ns status {} -> {} proof Equivalent (UNSAT)",
        old.stats.k,new.stats.k,a.graph.area,b.graph.area,slack(a),slack(b),a.status(),b.status());
}

fn area(active: &Active, lib: &TechLibrary) {
    let mut counts = BTreeMap::new();
    for i in &active.net.module.instances {
        *counts.entry(&i.cell).or_insert(0usize) += 1;
    }
    for (cell, n) in counts {
        let unit = lib.cell(cell).unwrap().area;
        println!("cell {cell} count {n} unit {unit} area {}", unit * n as f64);
    }
    let s = &active.stats;
    println!(
        "report_area: library {} instances {} registers {} total {} library units",
        lib.name, s.instances, s.registers, s.area
    );
}

fn print(report: &TimingReport, n: usize) {
    let clock = &report.graph.clock;
    println!("report_timing: pre-layout setup only, ns and pF, zero wire delay and skew, no hold or signoff");
    println!(
        "clock {} port {} period {} waveform {:?} area {}",
        clock.name, clock.port, clock.period_ns, clock.waveform_ns, report.graph.area
    );
    for reason in &report.unconstrained {
        println!("unconstrained: {reason}");
    }
    for name in &report.constant_endpoints {
        println!("constant: {name}");
    }
    for (i, p) in report.endpoints.iter().take(n).enumerate() {
        println!(
            "path {} {:?} -> {:?} endpoint {} arrival {:.6} required {:.6} slack {:.6} ns",
            i + 1,
            p.launch,
            p.capture,
            p.label,
            p.arrival_ns,
            p.required_ns,
            p.slack_ns
        );
        for step in report.path(i).expect("analyzed path") {
            println!(
                "  {} bit {} load {:.6} delay {:.6} arrival {:.6}",
                step.label, step.bit.0, step.load_pf, step.delay_ns, step.arrival_ns
            );
            if let Some(slew) = step.slew_ns {
                println!("    transition {slew:.9} ns");
            }
        }
    }
    println!("setup: {} worst slack {} ns timed checks {} unconstrained diagnostics {} constant endpoints {}",
        report.status(),slack(report),report.endpoints.len(),report.unconstrained.len(),report.constant_endpoints.len());
}

fn score(report: &TimingReport) -> Result<f64, String> {
    if !report.unconstrained.is_empty() || report.endpoints.is_empty() {
        return Err(
            "E_SDC: optimize_timing requires fully constrained paths and at least one timed check"
                .into(),
        );
    }
    Ok(report.endpoints[0].slack_ns)
}

pub(super) fn command(verb: &str, args: &[&str], d: &mut Design) -> Result<(), String> {
    let required = || format!("E_CLI: {verb} requires techmap");
    let lib = d.library.as_ref().ok_or_else(required)?;
    let bits = d.bits.as_mut().ok_or_else(required)?;
    let active = bits.mapped.as_mut().ok_or_else(required)?;
    match (verb, args) {
        ("read_sdc", [file]) => {
            let src = std::fs::read_to_string(file)
                .map_err(|e| format!("E_IO: read_sdc: {file}: {e}"))?;
            let constraints = parse_sdc(file, &src, &active.net).map_err(|e| e.to_string())?;
            analyze_timing(&active.net, lib, &constraints).map_err(|e| e.to_string())?;
            println!(
                "read_sdc: clock {} period {} ns",
                constraints.clock.name, constraints.clock.period_ns
            );
            if let Some(cache) = &mut d.cache {
                cache.observe("constraints", src.as_bytes());
            }
            active.constraints = Some(constraints);
        }
        ("report_area", []) => {
            area(active, lib);
            if let Some(binding) = &active.storage {
                binding.report(active.stats.area);
            }
        }
        ("report_timing", [] | [_]) => {
            let n = args
                .first()
                .map_or(Some(5), |s| s.parse::<usize>().ok())
                .filter(|&n| n > 0)
                .ok_or("E_CLI: expected positive path count")?;
            print(&analyze(active, lib)?, n);
        }
        ("optimize_timing", []) => {
            let before = analyze(active, lib)?;
            let mut best_slack = score(&before)?;
            let mut best_area = before.graph.area;
            let mut winner = None;
            let graph = &bits.aig.as_ref().unwrap().graph;
            for k in 2..=passes::aig::MAX_CUT_SIZE {
                let (net, stats) = TechMapPass { k }
                    .run_timed(
                        &bits.net,
                        graph,
                        lib,
                        d.limits,
                        active.constraints.as_ref().unwrap(),
                        Default::default(),
                    )
                    .map_err(|e| format!("optimize_timing k={k}: {e}"))?;
                let next = Active {
                    net,
                    stats,
                    constraints: active.constraints.clone(),
                    storage: active.storage.clone(),
                };
                next.print_search();
                let report = analyze(&next, lib)?;
                let candidate = score(&report)?;
                println!("candidate: k {k} area {} worst slack {} ns pre-layout proof Equivalent (UNSAT)",report.graph.area,slack(&report));
                if candidate > best_slack
                    || (candidate == best_slack && report.graph.area < best_area)
                {
                    best_slack = candidate;
                    best_area = report.graph.area;
                    winner = Some((next, report));
                }
            }
            if let Some((next, after)) = winner {
                compare(active, &before, &next, &after);
                *active = next;
            } else {
                println!(
                    "optimize_timing: retained k {} area {} worst slack {} ns pre-layout",
                    active.stats.k,
                    best_area,
                    slack(&before)
                );
            }
        }
        _ => return Err(format!("E_CLI: invalid arguments for {verb}")),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execute_command;
    #[test]
    fn constrained_mapping_changes_are_atomic() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples");
        let mut d = Design::default();
        for cmd in [
            &format!("read_liberty {dir}/techlib/timed.lib"),
            &format!("read_verilog {dir}/timing_remap.sv"),
            "synth",
            "bitblast",
            "aig",
            "techmap 2",
            &format!("read_sdc {dir}/timing_remap.sdc"),
        ] {
            execute_command(cmd, &mut d).unwrap();
        }
        let old = d.bits.as_ref().unwrap().mapped.clone();
        let limits = d.limits;
        execute_command("sat_limits 0 100 100", &mut d).unwrap();
        for cmd in [
            "optimize_timing",
            "techmap 3",
            &format!("read_sdc {dir}/timing.sv"),
        ] {
            assert!(execute_command(cmd, &mut d).is_err());
            assert_eq!(d.bits.as_ref().unwrap().mapped, old);
        }
        d.limits = limits;
        execute_command("techmap 3", &mut d).unwrap();
        let next = d.bits.as_ref().unwrap().mapped.as_ref().unwrap();
        assert_eq!(next.constraints, old.unwrap().constraints);
        assert_eq!(
            analyze(next, d.library.as_ref().unwrap()).unwrap().status(),
            "MET"
        );
        execute_command("aig", &mut d).unwrap();
        execute_command("techmap", &mut d).unwrap();
        assert!(execute_command("report_timing", &mut d).is_err());
    }
}
