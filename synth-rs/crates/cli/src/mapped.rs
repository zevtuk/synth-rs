//! Library loading and verified mapping for the script session.
use super::{print_proof, Design};
use passes::{TechMapPass, TechMapStats};

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Active {
    pub net: ir::MappedNetlist,
    pub stats: TechMapStats,
    pub constraints: Option<techlib::TimingConstraints>,
    pub storage: Option<super::storage::Binding>,
}

pub(super) fn load(args: &[&str], d: &mut Design) -> Result<(), String> {
    let (file, comb) = match args {
        [file] if *file != "-comb" => (*file, false),
        ["-comb", file] => (*file, true),
        _ => return Err("E_CLI: usage: read_liberty [-comb] <file>".into()),
    };
    if d.bits.as_ref().is_some_and(|b| b.mapped.is_some()) {
        return Err(
            "E_CLI: restart with aig or bitblast before replacing the mapped library".into(),
        );
    }
    let text = std::fs::read_to_string(file)
        .map_err(|e| format!("E_IO: read_liberty: cannot read '{file}': {e}"))?;
    if let Some(cache) = &mut d.cache {
        cache.observe("liberty", text.as_bytes());
    }
    let lib = if comb {
        let result = techlib::parse_liberty_comb(file, &text).map_err(|e| e.to_string())?;
        println!(
            "read_liberty: combinational only, zero wire load, excluded {} cells",
            result.excluded.len()
        );
        for (name, why) in result.excluded {
            println!("read_liberty: excluded {name} ({why})");
        }
        result.library
    } else {
        techlib::parse_liberty(file, &text).map_err(|e| e.to_string())?
    };
    println!("read_liberty: {} cells {}", lib.name, lib.cells.len());
    d.library = Some(lib);
    Ok(())
}

pub(super) fn map(args: &[&str], d: &mut Design) -> Result<(), String> {
    let usage =
        "E_CLI: usage: techmap [k] [-storage FILE | -infer-enables | -sdc FILE [-max-area A] [-recover-area] [-jobs N] [-memory-mib N]]";
    let (pass, mut rest) = match args {
        [k, rest @ ..] if !k.starts_with('-') => (
            TechMapPass {
                k: k.parse().map_err(|_| usage)?,
            },
            rest,
        ),
        _ => (TechMapPass::default(), args),
    };
    if let ["-storage", path] = rest {
        if path.starts_with('-') {
            return Err(usage.into());
        }
        let lib = d
            .library
            .as_ref()
            .ok_or("E_CLI: techmap requires read_liberty")?;
        let net = d.net.as_ref().ok_or("E_CLI: techmap requires synth")?;
        let text =
            std::fs::read_to_string(path).map_err(|e| format!("E_IO: techmap: {path}: {e}"))?;
        if let Some(cache) = &mut d.cache {
            cache.observe("storage", text.as_bytes());
        }
        let cells = techlib::storage::parse_storage(&text, lib, &net.module.name)
            .map_err(|e| format!("{path}: {e}"))?;
        let binding = super::storage::Binding::new(cells, &d.latches, &d.srams)?;
        execute(d, pass, None, false)?;
        let mapped = d.bits.as_mut().unwrap().mapped.as_mut().unwrap();
        mapped.storage = Some(binding);
        return Ok(());
    }
    if rest == ["-infer-enables"] {
        if d.bits
            .as_ref()
            .and_then(|b| b.mapped.as_ref())
            .is_some_and(|m| m.constraints.is_some())
        {
            return Err("E_CLI: -infer-enables requires an untimed mapping".into());
        }
        let previous = d.bits.as_mut().and_then(|bits| bits.mapped.take());
        let result = execute(d, pass, None, false)
            .and_then(|()| super::enables::select(d, None).map(|_| ()));
        if result.is_err() {
            if let Some(bits) = &mut d.bits {
                bits.mapped = previous;
            }
        }
        return result;
    }
    let mut goal = passes::techmap::TimingGoal::default();
    let mut file = None;
    while !rest.is_empty() {
        rest = match rest {
            ["-sdc", path, tail @ ..] if file.is_none() && !path.starts_with('-') => {
                file = Some(*path);
                tail
            }
            ["-max-area", value, tail @ ..] if goal.max_area.is_none() => {
                let area: f64 = value.parse().map_err(|_| usage)?;
                if !area.is_finite() || area < 0. {
                    return Err(usage.into());
                }
                goal.max_area = Some(area);
                tail
            }
            ["-jobs", n, tail @ ..] if goal.jobs.is_none() => {
                goal.jobs = Some(n.parse().map_err(|_| usage)?);
                tail
            }
            ["-memory-mib", n, tail @ ..] if goal.memory_mib.is_none() => {
                goal.memory_mib = Some(n.parse().map_err(|_| usage)?);
                tail
            }
            ["-recover-area", tail @ ..] if !goal.recover_area => {
                goal.recover_area = true;
                tail
            }
            _ => return Err(usage.into()),
        }
    }
    if let Some(file) = file {
        let text =
            std::fs::read_to_string(file).map_err(|e| format!("E_IO: techmap: {file}: {e}"))?;
        if let Some(cache) = &mut d.cache {
            cache.observe("constraints", text.as_bytes());
        }
        execute(d, pass, Some((file, &text, goal)), true)
    } else if goal.max_area.is_some()
        || goal.recover_area
        || goal.jobs.is_some()
        || goal.memory_mib.is_some()
    {
        Err(usage.into())
    } else {
        execute(d, pass, None, false)
    }
}

// Automatic selection checks limits after scoring each architecture, so
// an over-budget candidate doesn't prevent evaluating the other covers.
pub(super) fn execute(
    d: &mut Design,
    pass: TechMapPass,
    goal: Option<(&str, &str, passes::techmap::TimingGoal)>,
    enforce_area: bool,
) -> Result<(), String> {
    let _span = ir::trace::enter("mapping", 0);
    let lib = d
        .library
        .as_ref()
        .ok_or("E_CLI: techmap requires read_liberty")?;
    let bits = d
        .bits
        .as_mut()
        .ok_or("E_CLI: techmap requires bitblast and aig")?;
    let aig = bits.aig.as_ref().ok_or("E_CLI: techmap requires aig")?;
    let old = bits.mapped.as_ref();
    let constraints = if let Some((file, text, _)) = goal {
        // SDC binds whole ports. Assembly restores this interface and
        // timing analysis validates the binding again on the final nets.
        let mut interface = ir::MappedNetlist::default();
        interface.module.ports = bits.net.module.ports.clone();
        Some(techlib::parse_sdc(file, text, &interface).map_err(|e| e.to_string())?)
    } else {
        old.and_then(|o| o.constraints.clone())
    };
    let (net, stats) = match (&constraints, goal, &d.cache) {
        (sdc, target, Some(cache)) => pass.run_cached(
            &bits.net,
            &aig.graph,
            lib,
            d.limits,
            sdc.as_ref().zip(target.map(|(_, _, g)| g)),
            cache,
        ),
        (Some(sdc), Some((_, _, target)), None) => {
            pass.run_timed(&bits.net, &aig.graph, lib, d.limits, sdc, target)
        }
        _ => pass.run_with_limits(&bits.net, &aig.graph, lib, d.limits),
    }
    .map_err(|e| format!("techmap: {e}"))?;
    if enforce_area
        && goal
            .and_then(|(_, _, g)| g.max_area)
            .is_some_and(|cap| stats.area > cap)
    {
        return Err("E_MAP: timing cover exceeds area limit".into());
    }
    let next = Active {
        net,
        stats,
        constraints,
        storage: None,
    };
    if let Some(sdc) = &next.constraints {
        let after = super::timing::analyze(&next, lib)?;
        if let Some(old) = old.filter(|o| o.constraints.as_ref() == Some(sdc)) {
            let before = super::timing::analyze(old, lib)?;
            super::timing::compare(old, &before, &next, &after);
        }
    }
    // Automatic selection reports candidates in declaration order.
    if enforce_area {
        next.print_search();
    }
    bits.mapped = Some(next);
    Ok(())
}

impl Active {
    pub fn print_search(&self) {
        if let Some(search) = self.stats.timing {
            if let Some(area) = search.area_before_recovery {
                println!(
                    "area recovery: trials {} changes {} area {} -> {}",
                    search.recovery_trials, search.recovery_changes, area, self.stats.area
                );
            }
            if search.predecode_trials > 0 {
                println!(
                    "predecode: trials {} changes {}",
                    search.predecode_trials, search.predecode_changes
                );
            }
            if search.phase_trials > 0 {
                println!(
                    "phase rewriting: trials {} changes {}",
                    search.phase_trials, search.phase_changes
                );
            }
            if search.load_repairs > 0 {
                println!("load repairs: {}", search.load_repairs);
            }
            println!(
                "incremental timing: screened {} avoided {}",
                search.screened, search.avoided
            );
            println!("timing search: k {} trials {} unavailable {} changes {} truncated {} proof Equivalent (UNSAT)",self.stats.k,search.trials,search.unavailable,search.changes,search.truncated);
        }
    }

    pub fn print_stats(&self) {
        let s = &self.stats;
        println!(
            "cover: AIG nodes {} k {} pruned {} proof Equivalent (UNSAT)",
            s.aig_nodes, s.k, s.pruned
        );
        print_proof(s.cover_proof);
        if let Some((area, depth)) = s.before_recovery {
            println!(
                "sequential recovery: area {area} -> {} depth {depth} -> {}",
                s.area, s.depth
            );
        }
        println!(
            "techmap: library {} instances {} bits {} registers {} area {} proof {}",
            self.net.library, s.instances, s.bits, s.registers, s.area, s.proof
        );
        print_proof(s.proof_stats);
        if let Some(binding) = &self.storage {
            binding.report(s.area);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execute_command;

    #[test]
    fn storage_bindings_follow_the_verified_map() {
        let mut d = Design {
            sources: vec![(
                "m.sv".into(),
                "module m(input logic en,d,x,output logic q);always_latch if(en) q<=d&x;endmodule"
                    .into(),
            )],
            ..Design::default()
        };
        let lib = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/techlib");
        for cmd in [
            &format!("read_liberty {lib}/educational.lib"),
            "synth -frontend native",
            "bitblast",
            "aig",
            &format!("techmap 2 -storage {lib}/storage.cells"),
        ] {
            execute_command(cmd, &mut d).unwrap();
        }
        let active = |d: &Design| d.bits.as_ref().unwrap().mapped.clone().unwrap();
        let old = active(&d);
        assert!(old.storage.is_some());
        for cmd in [
            format!("techmap 2 -storage {lib}/educational.lib"),
            format!("techmap 1 -storage {lib}/storage.cells"),
        ] {
            assert!(execute_command(&cmd, &mut d).is_err());
            assert_eq!(active(&d), old);
        }
        execute_command("techmap 2", &mut d).unwrap();
        assert!(active(&d).storage.is_none());
    }

    #[test]
    fn failed_remap_and_restarts_retain_verified_state() {
        let mut d = Design {
            sources: vec![(
                "m.sv".into(),
                "module m(input a,b,output y);assign y=a&b;endmodule".into(),
            )],
            ..Design::default()
        };
        let load = concat!(
            "read_liberty ",
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/techlib/educational.lib"
        );
        for cmd in [
            load,
            "synth",
            "bitblast",
            "aig",
            "techmap",
            "sat_limits 0 100 100",
        ] {
            execute_command(cmd, &mut d).unwrap();
        }
        let old = d.bits.as_ref().unwrap().mapped.clone();
        assert!(old.is_some());
        for cmd in ["techmap", "techmap 1", "aig", "bitblast", "equiv", load] {
            assert!(execute_command(cmd, &mut d).is_err(), "{cmd}");
            assert_eq!(d.bits.as_ref().unwrap().mapped, old);
        }
    }
}
