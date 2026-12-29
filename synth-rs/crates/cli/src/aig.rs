//! AIG session and compact history. Per-node maps and witness vectors
//! remain available to library callers without accumulating in the CLI.
use super::{print_proof, Design};
use passes::{
    aig::{
        balance_with_limits, enumerate_cuts, rewrite_with_limits, sweep_with_limits, MAX_CUT_SIZE,
    },
    AigPass, AigStats, ProofStats, ProofStatus,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Active {
    pub graph: ir::Aig,
    history: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Step {
    name: &'static str,
    before: Option<AigStats>,
    after: AigStats,
    details: String,
    proof: ProofStatus,
    stats: ProofStats,
}

impl Active {
    pub(super) fn commands(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.history.iter().map(|step| step.name)
    }

    pub fn print_stats(&self) {
        for s in &self.history {
            let b = s.after;
            let metric = |f: fn(AigStats) -> usize| match s.before {
                Some(a) => format!("{} -> {}", f(a), f(b)),
                None => f(b).to_string(),
            };
            println!("{}: inputs {} outputs {} registers {} ANDs {} literals {} complemented {} depth {}{} proof {}",
                s.name,b.inputs,b.outputs,b.registers,metric(|m|m.ands),metric(|m|m.literals),
                metric(|m|m.complemented),metric(|m|m.depth),s.details,s.proof);
            print_proof(s.stats);
        }
    }
}

pub(super) fn command(verb: &str, args: &[&str], design: &mut Design) -> Result<(), String> {
    if verb != "cuts" && !args.is_empty() {
        return Err(format!("E_CLI: usage: {verb}"));
    }
    let limits = design.limits;
    let bits = design
        .bits
        .as_mut()
        .ok_or_else(|| format!("E_CLI: {verb} requires bitblast"))?;
    if verb == "aig" {
        let (graph, s) = AigPass
            .run_with_limits(&bits.net, limits)
            .map_err(|e| e.to_string())?;
        bits.mapped = None;
        bits.aig = Some(Active {
            graph,
            history: vec![Step {
                name: "aig",
                before: None,
                after: s.after,
                details: format!(" from {} bit cells", s.before.cells),
                proof: s.proof,
                stats: s.proof_stats,
            }],
        });
        return Ok(());
    }
    if bits.mapped.is_some() {
        return Err(format!(
            "E_CLI: {verb} requires AIG mode, use aig to restart"
        ));
    }
    let active = bits
        .aig
        .as_mut()
        .ok_or_else(|| format!("E_CLI: {verb} requires aig"))?;
    let g = &active.graph;
    let (graph, step) = match verb {
        "cuts" => {
            let k = match args {
                [] => MAX_CUT_SIZE,
                [n] => n.parse().map_err(|_| "E_CLI: usage: cuts [k]")?,
                _ => return Err("E_CLI: usage: cuts [k]".into()),
            };
            let cuts = enumerate_cuts(g, k).map_err(|e| e.to_string())?;
            let mut counts = vec![0usize; k + 1];
            for n in &g.and_nodes {
                for c in &cuts[n.id.0 as usize] {
                    counts[c.leaves.len()] += 1;
                }
            }
            print!("cuts: k {k} AND roots {}", g.and_nodes.len());
            for (size, count) in counts.iter().enumerate().skip(1) {
                print!(" size{size} {count}");
            }
            println!();
            return Ok(());
        }
        "balance" => {
            let (out, s) = balance_with_limits(g, limits).map_err(|e| e.to_string())?;
            (
                out,
                Step {
                    name: "balance",
                    before: Some(s.before),
                    after: s.after,
                    details: String::new(),
                    proof: s.proof,
                    stats: s.proof_stats,
                },
            )
        }
        "rewrite" => {
            let (out, s) = rewrite_with_limits(g, limits).map_err(|e| e.to_string())?;
            (
                out,
                Step {
                    name: "rewrite",
                    before: Some(s.before),
                    after: s.after,
                    details: format!(
                        " replacements {} local decisions {}",
                        s.replacements.len(),
                        s.replacements
                            .iter()
                            .map(|r| r.proof_stats.search.decisions as u128)
                            .sum::<u128>()
                    ),
                    proof: s.proof,
                    stats: s.proof_stats,
                },
            )
        }
        "sweep" => {
            let (out, s) = sweep_with_limits(g, limits).map_err(|e| e.to_string())?;
            (
                out,
                Step {
                    name: "sweep",
                    before: Some(s.before),
                    after: s.after,
                    details: format!(
                        " candidates {} merges {} rejected {} local decisions {}",
                        s.checks.len(),
                        s.merges,
                        s.checks.len() - s.merges,
                        s.checks
                            .iter()
                            .map(|c| c.proof_stats.search.decisions as u128)
                            .sum::<u128>()
                    ),
                    proof: s.proof,
                    stats: s.proof_stats,
                },
            )
        }
        _ => unreachable!(),
    };
    active.graph = graph;
    active.history.push(step);
    Ok(())
}
