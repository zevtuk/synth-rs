//! Library loading and verified mapping for the script session.
use super::{print_proof, Design};
use passes::{TechMapPass, TechMapStats};

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Active {
    pub net: ir::MappedNetlist,
    pub stats: TechMapStats,
    pub constraints: Option<techlib::TimingConstraints>,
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
    let usage = "E_CLI: usage: techmap [k]";
    let pass = match args {
        [] => TechMapPass::default(),
        [k] => TechMapPass {
            k: k.parse().map_err(|_| usage)?,
        },
        _ => return Err(usage.into()),
    };
    let lib = d
        .library
        .as_ref()
        .ok_or("E_CLI: techmap requires read_liberty")?;
    let bits = d
        .bits
        .as_mut()
        .ok_or("E_CLI: techmap requires bitblast and aig")?;
    let aig = bits.aig.as_ref().ok_or("E_CLI: techmap requires aig")?;
    let (net, stats) = pass
        .run_with_limits(&bits.net, &aig.graph, lib, d.limits)
        .map_err(|e| format!("techmap: {e}"))?;
    let next = Active {
        net,
        stats,
        constraints: bits.mapped.as_ref().and_then(|old| old.constraints.clone()),
    };
    if next.constraints.is_some() {
        let old = bits.mapped.as_ref().unwrap();
        let before = super::timing::analyze(old, lib)?;
        let after = super::timing::analyze(&next, lib)?;
        super::timing::compare(old, &before, &next, &after);
    }
    bits.mapped = Some(next);
    Ok(())
}

impl Active {
    pub fn print_stats(&self) {
        let s = &self.stats;
        println!(
            "cover: AIG nodes {} k {} pruned {} proof Equivalent (UNSAT)",
            s.aig_nodes, s.k, s.pruned
        );
        print_proof(s.cover_proof);
        println!(
            "techmap: library {} instances {} bits {} registers {} area {} proof {}",
            self.net.library, s.instances, s.bits, s.registers, s.area, s.proof
        );
        print_proof(s.proof_stats);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execute_command;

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
