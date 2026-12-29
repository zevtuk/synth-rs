use super::{print_proof, BitDesign, Design};
use ir::BitNetlist;
use passes::{
    equiv::sat::Limits,
    sequential::{
        check_trace, extract_enables, extract_fsm, prove_one_hot, prune_state, recode_one_hot,
        require_same_transition, require_state_projection, TraceResult, TraceStart, DEFAULT_DEPTH,
    },
    ProofStats,
};
use std::sync::Arc;

/// Keep the last proved state boundary for the downstream M4–M6 miters.
#[derive(Clone, Default)]
pub(super) struct History {
    pub base: Option<Arc<BitNetlist>>,
    projection: Option<Arc<BitNetlist>>,
    pub(super) hot: bool,
    proofs: Vec<(String, ProofStats)>,
}
impl History {
    pub fn report(&self) {
        for (label, proof) in &self.proofs {
            println!("{label} proof Equivalent (UNSAT)");
            print_proof(*proof);
        }
    }
}

fn projected(bits: &BitDesign, limits: Limits) -> Result<&BitNetlist, String> {
    let Some(net) = &bits.sequential.projection else {
        return Ok(&bits.original);
    };
    let proof = require_state_projection(&bits.original, net, limits).map_err(|e| e.to_string())?;
    println!("equiv: bitblast -> projected state (arbitrary start) proof Equivalent (UNSAT)");
    print_proof(proof);
    Ok(net)
}

pub(super) fn reference(bits: &BitDesign, limits: Limits) -> Result<&BitNetlist, String> {
    let Some(base) = &bits.sequential.base else {
        return Ok(&bits.original);
    };
    let start = projected(bits, limits)?;
    if std::ptr::eq(start, base.as_ref()) {
        return Ok(base);
    }
    let proof = if bits.sequential.hot {
        prove_one_hot(start, base, limits).map(|s| s.induction)
    } else {
        require_same_transition(start, base, limits)
    }
    .map_err(|e| e.to_string())?;
    let scope = if bits.sequential.hot {
        "one-hot induction from reset"
    } else {
        "identity state, arbitrary start"
    };
    let from = if bits.sequential.projection.is_some() {
        "projected state"
    } else {
        "bitblast"
    };
    println!("equiv: {from} -> proved sequential boundary ({scope}) proof Equivalent (UNSAT)");
    print_proof(proof);
    Ok(base)
}

fn trace(
    original: &BitNetlist,
    net: &BitNetlist,
    start: TraceStart,
    depth: usize,
    limits: Limits,
) -> Result<(), String> {
    match check_trace(original, net, start, depth, limits).map_err(|e| e.to_string())? {
        TraceResult::EquivalentThrough { .. } => {
            println!("seqcheck: start {start:?} depth {depth} bounded UNSAT");
            Ok(())
        }
        TraceResult::Different(w) => {
            Err(format!("E_EQUIV: seqcheck replayed counterexample {w:?}"))
        }
    }
}

pub(super) fn command(verb: &str, args: &[&str], design: &mut Design) -> Result<(), String> {
    let bits = design
        .bits
        .as_mut()
        .ok_or_else(|| format!("E_CLI: {verb} requires bitblast"))?;
    if bits.aig.is_some() {
        return Err(format!("E_CLI: {verb} requires bit mode"));
    }
    let limits = design.limits;
    let usage = || format!("E_CLI: invalid arguments for {verb}");
    let depth = || {
        args.first().map_or(Ok(DEFAULT_DEPTH), |n| {
            n.parse::<usize>().map_err(|_| usage())
        })
    };
    let (net, label, proof) = match verb {
        "fsm" if args.is_empty() => {
            let f = extract_fsm(&bits.net).map_err(|e| e.to_string())?;
            println!(
                "fsm: binary bits {} codes {} reset {} next cells {} output cells {}",
                f.state.len(),
                1 << f.state.len(),
                f.reset_code,
                f.next_cone.len(),
                f.output_cone.len()
            );
            return Ok(());
        }
        "seqcheck" if args.len() <= 2 => {
            let start = match args.get(1).copied() {
                None if bits.sequential.hot => TraceStart::Reset,
                None | Some("arbitrary") => TraceStart::Arbitrary,
                Some("reset") => TraceStart::Reset,
                _ => return Err(usage()),
            };
            return trace(projected(bits, limits)?, &bits.net, start, depth()?, limits);
        }
        "prune_state" if args.is_empty() && !bits.sequential.hot => {
            let Some((n, count, proof)) =
                prune_state(&bits.net, limits).map_err(|e| e.to_string())?
            else {
                return Ok(());
            };
            (
                n,
                format!("prune_state: removed {count} registers, arbitrary state"),
                proof,
            )
        }
        "normalize_ff" if matches!(args, [] | ["-guarded"]) && !bits.sequential.hot => {
            let (n, count, proof) =
                extract_enables(&bits.net, limits, !args.is_empty()).map_err(|e| e.to_string())?;
            (
                n,
                format!("normalize_ff: extracted {count} enables, arbitrary state"),
                proof,
            )
        }
        "onehot" if args.len() <= 1 && !bits.sequential.hot => {
            let depth = depth()?;
            let (n, s) = recode_one_hot(&bits.net, limits).map_err(|e| e.to_string())?;
            trace(
                projected(bits, limits)?,
                &n,
                TraceStart::Reset,
                depth,
                limits,
            )?;
            let label = format!(
                "onehot: {} -> {} registers, induction from reset code {}",
                s.binary.state.len(),
                s.one_hot.len(),
                s.binary.reset_code
            );
            (n, label, s.induction)
        }
        _ => return Err(usage()),
    };
    bits.net = Arc::new(net);
    bits.sequential.base = Some(Arc::clone(&bits.net));
    if verb == "prune_state" {
        bits.sequential.projection = Some(Arc::clone(&bits.net));
    }
    bits.sequential.hot = verb == "onehot";
    bits.sequential.proofs.push((label, proof));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execute_command;

    #[test]
    fn automatic_mapping_checks_the_projected_boundary() {
        let lib = include_str!("../../../examples/techlib/educational.lib");
        let mut design = Design {
            library: Some(techlib::parse_liberty("educational.lib", lib).unwrap()),
            sources: vec![(
                "tiny.sv".into(),
                "module tiny(input clk,d, output logic q);
                logic discarded;
                always_ff @(posedge clk) begin q<=d; discarded<=!discarded; end
                endmodule"
                    .into(),
            )],
            ..Design::default()
        };
        execute_command("synth_auto", &mut design).unwrap();
        execute_command("equiv", &mut design).unwrap();
        let bits = design.bits.as_ref().unwrap();
        assert_eq!(bits.lowering.registers, 2);
        assert!(bits.sequential.projection.is_some());
        assert_eq!(bits.mapped.as_ref().unwrap().net.module.instances.len(), 1);
    }

    #[test]
    fn pruning_replays_from_original_and_failure_is_atomic() {
        let mut design = Design {
            sources: vec![(
                "bank.sv".into(),
                "module m(input clk,d,e,output logic q);
                logic dead; always_ff @(posedge clk) begin
                q<=e?d:q; dead<=!dead; end endmodule"
                    .into(),
            )],
            ..Design::default()
        };
        let limits = design.limits;
        for cmd in ["synth", "bitblast", "const_prop", "dce", "sat_limits 0 0 0"] {
            execute_command(cmd, &mut design).unwrap();
        }
        let before = Arc::clone(&design.bits.as_ref().unwrap().net);
        assert!(execute_command("prune_state", &mut design)
            .unwrap_err()
            .contains("E_LIMIT"));
        let bits = design.bits.as_ref().unwrap();
        assert!(Arc::ptr_eq(&bits.net, &before) && bits.sequential.base.is_none());
        design.limits = limits;
        for cmd in [
            "prune_state",
            "prune_state",
            "equiv",
            "normalize_ff",
            "seqcheck 3 arbitrary",
            "equiv",
            "aig",
            "equiv",
        ] {
            execute_command(cmd, &mut design).unwrap();
        }
        assert_eq!(design.bits.as_ref().unwrap().sequential.proofs.len(), 2);
        execute_command("sat_limits 0 0 0", &mut design).unwrap();
        assert!(execute_command("equiv", &mut design)
            .unwrap_err()
            .contains("E_LIMIT"));
        design.limits = limits;
        execute_command("bitblast", &mut design).unwrap();
        assert!(design
            .bits
            .as_ref()
            .unwrap()
            .sequential
            .projection
            .is_none());
    }

    #[test]
    fn failed_recoding_preserves_state_boundary() {
        let mut design = Design {
            sources: vec![(
                "fsm.sv".into(),
                include_str!("../../../examples/fsm.sv").into(),
            )],
            ..Design::default()
        };
        let limits = design.limits;
        for cmd in ["synth", "bitblast", "sat_limits 0 100 100"] {
            execute_command(cmd, &mut design).unwrap();
        }
        let net = Arc::clone(&design.bits.as_ref().unwrap().net);
        for cmd in ["onehot", "onehot 0"] {
            assert!(execute_command(cmd, &mut design).is_err());
            let bits = design.bits.as_ref().unwrap();
            assert!(Arc::ptr_eq(&bits.net, &net));
            assert!(bits.sequential.base.is_none() && bits.sequential.proofs.is_empty());
            design.limits = limits;
        }
        execute_command("onehot", &mut design).unwrap();
        assert!(execute_command("onehot", &mut design).is_err());
        execute_command("equiv", &mut design).unwrap();
    }
}
