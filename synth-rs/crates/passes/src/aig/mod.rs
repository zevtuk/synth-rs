//! Verified AIG lifting and optimization, plus cut analysis (IR_SPEC §6).
mod balance;
mod cuts;
mod lift;
mod partition;
mod rebuild;
mod reduce;
mod rewrite;
mod sweep;
mod verify;
use crate::{equiv::sat::Limits, NetlistStats, ProofStats, ProofStatus};
pub use balance::{balance, balance_with_limits, BalanceStats};
pub use cuts::{enumerate_cuts, Cut, MAX_CUT_SIZE};
use ir::{Aig, AigError, BitNetlist, Literal};
pub use rewrite::{rewrite, rewrite_with_limits, Rewrite, RewriteStats};
pub use sweep::{sweep, sweep_with_limits, SweepCheck, SweepStats, SweepVerdict};
pub(crate) use verify::{reduce, verification_view};
pub use verify::{require_aig_equivalent, require_graph_equivalent};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AigPass;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AigPassStats {
    pub before: NetlistStats,
    pub after: AigStats,
    pub proof: ProofStatus,
    pub proof_stats: ProofStats,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AigStats {
    pub inputs: usize,
    pub outputs: usize,
    pub registers: usize,
    pub ands: usize,
    /// Literal occurrences at AND fanins and observable roots.
    pub literals: usize,
    pub complemented: usize,
    /// Maximum AND levels, with free inversion.
    pub depth: usize,
}

impl AigStats {
    fn measure(g: &Aig) -> Self {
        let mut levels = vec![0; g.node_count()];
        for n in &g.and_nodes {
            levels[n.id.0 as usize] =
                1 + levels[n.a.node.0 as usize].max(levels[n.b.node.0 as usize]);
        }
        let literals = g.and_nodes.iter().flat_map(|n| [n.a, n.b]).chain(g.roots());
        let count = g.and_nodes.len() * 2 + g.roots().count();
        Self {
            inputs: g.inputs.len(),
            outputs: g.outputs.len(),
            registers: g.dffs.len(),
            ands: g.and_nodes.len(),
            literals: count,
            complemented: literals.filter(|l| l.neg).count(),
            depth: levels.into_iter().max().unwrap_or(0),
        }
    }
}

pub fn aig(net: &BitNetlist) -> Result<(Aig, AigPassStats), AigError> {
    AigPass.run(net)
}

impl AigPass {
    pub fn run(&self, net: &BitNetlist) -> Result<(Aig, AigPassStats), AigError> {
        self.run_with_limits(net, Limits::default())
    }
    pub fn run_with_limits(
        &self,
        net: &BitNetlist,
        limits: Limits,
    ) -> Result<(Aig, AigPassStats), AigError> {
        net.validate()?;
        let (graph, trace) = lift::build(net, net.module.bits.len() >= partition::THRESHOLD)?;
        let proof_stats = verify::check_lift(net, &graph, trace.as_ref(), limits)?;
        let stats = AigPassStats {
            before: NetlistStats::measure(net),
            after: AigStats::measure(&graph),
            proof: ProofStatus::Equivalent,
            proof_stats,
        };
        Ok((graph, stats))
    }
}

/// Evaluate one assignment in graph input order, including arbitrary Qs.
/// Returns external outputs then D, optional enable and optional reset per
/// register, in Aig::roots order. No clock edge or state update is simulated.
pub fn simulate(g: &Aig, assignment: &[bool]) -> Result<Vec<bool>, AigError> {
    g.validate()?;
    if assignment.len() != g.inputs.len() {
        return Err(AigError {
            layer: "aig",
            code: "E_WIDTH",
            message: format!(
                "expected {} AIG inputs, got {}",
                g.inputs.len(),
                assignment.len()
            ),
            span: None,
            notes: vec![],
        });
    }
    let values = node_values(g, assignment);
    Ok(g.roots()
        .map(|l| values[l.node.0 as usize] ^ l.neg)
        .collect())
}

fn node_values(g: &Aig, assignment: &[bool]) -> Vec<bool> {
    let mut values = Vec::with_capacity(g.node_count());
    values.push(false);
    values.extend_from_slice(assignment);
    let read = |v: &[bool], l: Literal| v[l.node.0 as usize] ^ l.neg;
    for n in &g.and_nodes {
        values.push(read(&values, n.a) & read(&values, n.b));
    }
    values
}
