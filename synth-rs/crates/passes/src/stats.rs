use ir::{BitCellKind::*, BitError, BitNetlist};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProofStatus {
    /// No formal checker has run.
    #[default]
    NotProven,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NetlistStats {
    pub cells: usize,
    pub bits: usize,
    pub registers: usize,
    /// Longest combinational path in primitive stages, including buffers.
    /// Inputs, constants and register outputs have depth zero.
    pub depth: usize,
}

impl NetlistStats {
    pub(crate) fn measure(net: &BitNetlist) -> Self {
        let mut stats = Self {
            cells: net.module.cells.len(),
            bits: net.module.bits.len(),
            ..Self::default()
        };
        let mut levels = BTreeMap::new();
        for c in &net.module.cells {
            match c.kind {
                Dff { .. } => stats.registers += 1,
                Const0 { .. } | Const1 { .. } => {}
                gate => {
                    let depth = gate
                        .inputs()
                        .map(|a| levels.get(&a).copied().unwrap_or(0))
                        .max()
                        .unwrap_or(0)
                        + 1;
                    levels.insert(gate.output(), depth);
                    stats.depth = stats.depth.max(depth);
                }
            }
        }
        stats
    }
}

/// M3 bit passes have no tuning options or area model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PassStats {
    pub passes_run: usize,
    pub pass: &'static str,
    pub before: NetlistStats,
    pub after: NetlistStats,
    /// Number of cells rewritten or removed by this pass.
    pub changes: usize,
    pub proof: ProofStatus,
}

pub(crate) fn run_pass(
    pass: &'static str,
    input: &BitNetlist,
    transform: impl FnOnce(&mut BitNetlist) -> usize,
) -> Result<(BitNetlist, PassStats), BitError> {
    input.validate()?;
    let mut output = input.clone();
    let changes = transform(&mut output);
    output.validate()?;
    let stats = PassStats {
        passes_run: 1,
        pass,
        before: NetlistStats::measure(input),
        after: NetlistStats::measure(&output),
        changes,
        proof: ProofStatus::NotProven,
    };
    Ok((output, stats))
}
