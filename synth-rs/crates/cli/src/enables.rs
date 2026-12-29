//! Compare verified enable implementations against an untimed mapped cover.
use super::{execute_command, mapped, BitDesign, Design};
use ir::BitCellKind::Dff;
use passes::TechMapPass;

fn enabled(bits: &BitDesign) -> usize {
    bits.net
        .module
        .cells
        .iter()
        .filter(|c| matches!(c.kind, Dff { en: Some(_), .. }))
        .count()
}

// Rebuild the same AIG flow from the retained bit design. No candidate
// edits the incumbent, including when an optional proof exhausts its budget.
fn candidate(
    d: &Design,
    bits: &BitDesign,
    pass: TechMapPass,
    mode: &str,
    previous: usize,
) -> Result<Option<(BitDesign, usize, usize)>, String> {
    let mut trial = Design {
        limits: d.limits,
        library: d.library.clone(),
        bits: Some(BitDesign {
            original: bits.original.clone(),
            net: bits.net.clone(),
            lowering: bits.lowering,
            controls: bits.controls,
            history: bits.history.clone(),
            sequential: bits.sequential.clone(),
            aig: None,
            mapped: None,
        }),
        ..Design::default()
    };
    execute_command(mode, &mut trial)?;
    let count = enabled(trial.bits.as_ref().unwrap());
    if count == previous {
        return Ok(None);
    }
    for cmd in ["const_prop", "dce", "hashing"]
        .into_iter()
        .chain(bits.aig.as_ref().unwrap().commands())
    {
        execute_command(cmd, &mut trial)?;
    }
    mapped::execute(&mut trial, pass, None, false)?;
    execute_command("equiv", &mut trial)?;
    let next = trial.bits.unwrap();
    let depth = techlib::validate_mapped(
        &next.mapped.as_ref().unwrap().net,
        d.library.as_ref().unwrap(),
    )
    .map_err(|e| e.to_string())?
    .depth;
    Ok(Some((next, count, depth)))
}

pub(super) fn select(
    d: &mut Design,
    max_depth: Option<usize>,
) -> Result<Option<(f64, usize)>, String> {
    let bits = d.bits.as_ref().unwrap();
    let baseline = &bits.mapped.as_ref().unwrap().stats;
    if baseline.registers == 0
        || bits.sequential.hot
        || !d
            .library
            .as_ref()
            .unwrap()
            .cells
            .iter()
            .any(|c| c.ff.as_ref().is_some_and(|f| f.enable.is_some()))
    {
        return Ok(None);
    }
    let pass = TechMapPass { k: baseline.k };
    let start = enabled(bits);
    let mut previous = start;
    let mut best = baseline.area;
    let mut winner = None;
    for (label, cmd) in [
        ("direct", "normalize_ff"),
        ("guarded", "normalize_ff -guarded"),
    ] {
        match candidate(d, bits, pass, cmd, previous) {
            Ok(Some((next, count, depth))) => {
                previous = count;
                let area = next.mapped.as_ref().unwrap().stats.area;
                println!(
                    "enable candidate: {label} extracted {} area {area} depth {depth}",
                    count - start
                );
                if area < best && max_depth.is_none_or(|limit| depth <= limit) {
                    best = area;
                    winner = Some((label, next, depth));
                }
            }
            Ok(None) => {}
            Err(e) if e.contains("E_MAP:") || e.contains("E_LIMIT:") => {
                println!("enable candidate: {label} unavailable {e}");
            }
            Err(e) => return Err(e),
        }
    }
    if let Some((label, next, depth)) = winner {
        println!("enable selection: {label} area {} -> {best}", baseline.area);
        d.bits = Some(next);
        return Ok(Some((best, depth)));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn design() -> Design {
        let lib = include_str!("../../../examples/techlib/educational.lib");
        Design {
            sources:vec![("m.sv".into(),"module m(input clk,e,d,output logic q);always_ff @(posedge clk) q<=e?d:q;endmodule".into())],
            library:Some(techlib::parse_liberty("educational.lib",lib).unwrap()),
            ..Design::default()
        }
    }

    fn baseline(d: &mut Design) -> mapped::Active {
        for cmd in [
            "synth",
            "bitblast",
            "const_prop",
            "dce",
            "hashing",
            "aig",
            "balance",
            "rewrite",
            "sweep",
            "techmap 4",
        ] {
            execute_command(cmd, d).unwrap();
        }
        d.bits.as_ref().unwrap().mapped.clone().unwrap()
    }

    #[test]
    fn auto_and_manual_choose_cheaper_enabled_register() {
        for auto in [false, true] {
            let mut d = design();
            if auto {
                execute_command("synth_auto -top m", &mut d).unwrap();
            } else {
                assert!(baseline(&mut d).stats.area > 4.5);
                execute_command("techmap 4 -infer-enables", &mut d).unwrap();
            }
            execute_command("equiv", &mut d).unwrap();
            let bits = d.bits.unwrap();
            assert_eq!(enabled(&bits), 1);
            assert_eq!(bits.mapped.unwrap().stats.area, 4.5);
        }
    }

    #[test]
    fn costly_or_failed_trials_leave_original_cover() {
        let mut d = design();
        for c in &mut d.library.as_mut().unwrap().cells {
            if c.ff.as_ref().is_some_and(|f| f.enable.is_some()) {
                c.area = 100.0;
            }
        }
        let old = baseline(&mut d);
        execute_command("techmap -infer-enables", &mut d).unwrap();
        assert!(execute_command("techmap -infer-enables -sdc missing", &mut d).is_err());
        assert!(execute_command("techmap 1 -infer-enables", &mut d).is_err());
        execute_command("equiv", &mut d).unwrap();
        let bits = d.bits.unwrap();
        assert_eq!(enabled(&bits), 0);
        assert_eq!(bits.mapped.unwrap(), old);
    }

    #[test]
    fn no_matching_enabled_edge_keeps_plain_ff() {
        let mut d = design();
        d.sources[0].1 = d.sources[0].1.replace("posedge", "negedge");
        let old = baseline(&mut d);
        execute_command("techmap 4 -infer-enables", &mut d).unwrap();
        execute_command("equiv", &mut d).unwrap();
        assert_eq!(d.bits.unwrap().mapped.unwrap(), old);
    }

    #[test]
    fn guarded_candidate_can_meet_an_automatic_area_cap() {
        let mut d = design();
        d.sources[0].1 = "module m(input clk,e,g,input [7:0] d,output logic [7:0] q);
            always_ff @(posedge clk) q<= {8{g}} & (e?d:q);endmodule"
            .into();
        let mut control = design();
        control.sources = d.sources.clone();
        let old = baseline(&mut control);
        let cap = old.stats.area - 0.01;
        execute_command(
            &format!("synth_auto -objective area -max-area {cap}"),
            &mut d,
        )
        .unwrap();
        execute_command("equiv", &mut d).unwrap();
        let bits = d.bits.unwrap();
        assert_eq!(enabled(&bits), 8);
        assert!(bits.mapped.unwrap().stats.area <= cap);
    }

    #[test]
    fn optional_proof_limit_and_depth_bound() {
        let mut d = design();
        d.sources[0].1 = d.sources[0].1.replace("e?d:q", "e?~d:q");
        let old = baseline(&mut d);
        assert!(select(&mut d, Some(0)).unwrap().is_none());
        execute_command("sat_limits 0 0 0", &mut d).unwrap();
        assert!(select(&mut d, None).unwrap().is_none());
        assert_eq!(d.bits.unwrap().mapped.unwrap(), old);
    }
}
