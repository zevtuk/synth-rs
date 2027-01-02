//! Lower every validated word primitive to explicit one-bit gates and registers.
mod arithmetic;
mod compare;
mod logic;
mod sequential;
mod sharing;
mod shift;
use sharing::Shared;

use crate::{
    equiv::{sat::Limits, word},
    NetlistStats, ProofStats, ProofStatus,
};
use ir::{
    BitBuilder, BitCellKind, BitError, BitId, BitNetlist, Cell, SignalId, SourceSpan, WordNetlist,
};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BitLowerPass {
    /// Limit total bits, including intermediate results of quadratic multipliers.
    pub max_bits: usize,
}

impl Default for BitLowerPass {
    fn default() -> Self {
        Self {
            max_bits: 1_000_000,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BitLowerStats {
    pub options: BitLowerPass,
    pub word_cells: usize,
    pub word_bits: usize,
    pub bit_cells: usize,
    pub bits: usize,
    pub registers: usize,
    pub depth: usize,
    pub proof: ProofStatus,
    pub proof_stats: ProofStats,
}

/// Lower a complete word netlist using the default one-million-bit budget.
/// Success requires an UNSAT check of all signal bits and register boundaries.
pub fn bitblast(net: &WordNetlist) -> Result<(BitNetlist, BitLowerStats), BitError> {
    BitLowerPass::default().run(net)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Adder {
    Ripple,
    Prefix,
    Hybrid,
    /// Prefix carry with a shared datapath for a selected sum and difference.
    Shared,
}

pub(crate) type Wires = BTreeMap<SignalId, Vec<BitId>>;

impl BitLowerPass {
    pub fn run(&self, net: &WordNetlist) -> Result<(BitNetlist, BitLowerStats), BitError> {
        self.run_with_limits(net, Limits::default())
    }

    pub fn run_with_limits(
        &self,
        net: &WordNetlist,
        limits: Limits,
    ) -> Result<(BitNetlist, BitLowerStats), BitError> {
        self.run_with_adder(net, limits, Adder::Ripple)
    }

    pub fn run_with_adder(
        &self,
        net: &WordNetlist,
        limits: Limits,
        adder: Adder,
    ) -> Result<(BitNetlist, BitLowerStats), BitError> {
        let (result, stats, _) = self.lower(net, limits, adder)?;
        Ok((result, stats))
    }

    pub(crate) fn run_with_wires(
        &self,
        net: &WordNetlist,
        limits: Limits,
    ) -> Result<(BitNetlist, BitLowerStats, Wires), BitError> {
        self.lower(net, limits, Adder::Ripple)
    }

    fn lower(
        &self,
        net: &WordNetlist,
        limits: Limits,
        adder: Adder,
    ) -> Result<(BitNetlist, BitLowerStats, Wires), BitError> {
        let order = net.validate()?;
        let plan = if adder == Adder::Shared {
            Shared::find(net)
        } else {
            None
        };
        let (result, wires, word_bits) = self.candidate(net, adder, plan)?;
        let split = plan.map(|p| wires[&p.source.0][p.source.1]);
        let proof = ir::trace::enter("proof.word", result.module.bits.len());
        let proof_stats = word::verify_adder(net, &order, &result, &wires, limits, adder, split)?;
        drop(proof);
        let measured = NetlistStats::measure(&result);
        let stats = BitLowerStats {
            options: *self,
            word_cells: net.module.cells.len(),
            word_bits,
            bit_cells: measured.cells,
            bits: measured.bits,
            registers: measured.registers,
            depth: measured.depth,
            proof: ProofStatus::Equivalent,
            proof_stats,
        };
        Ok((result, stats, wires))
    }

    // Keep the unproved candidate private until the independent word check succeeds.
    fn candidate(
        &self,
        net: &WordNetlist,
        adder: Adder,
        plan: Option<Shared>,
    ) -> Result<(BitNetlist, Wires, usize), BitError> {
        let _span = ir::trace::enter("bit.build", net.module.cells.len());
        let m = &net.module;
        let mut builder = BitBuilder::new(&m.name);
        let mut wires = Wires::new();
        let mut remaining = self.max_bits;
        // Allocate word boundaries first so cell ordering never affects connectivity.
        let signals: BTreeMap<_, _> = m.signals.iter().map(|s| (s.id, s)).collect();
        for s in signals.values() {
            let at = s.span.as_ref().or(m.span.as_ref());
            remaining = remaining
                .checked_sub(s.width as usize)
                .ok_or_else(|| limit(at))?;
            let mut bits = Vec::with_capacity(s.width as usize);
            for i in 0..s.width {
                bits.push(builder.add_bit(format!("s{}[{i}]", s.id.0), at.cloned())?);
            }
            wires.insert(s.id, bits);
        }
        for p in &m.ports {
            builder.add_port(&p.name, p.direction, wires[&p.signal].clone());
        }
        let word_bits = self.max_bits - remaining;
        let mut cells: Vec<_> = m.cells.iter().collect();
        cells.sort_unstable_by_key(|c| c.id);
        for cell in cells {
            let origin = cell
                .origin
                .as_ref()
                .or(cell.span.as_ref())
                .or(signals[&cell.kind.output()].span.as_ref())
                .or(m.span.as_ref());
            let mut gates = Gates {
                adder,
                builder: &mut builder,
                cell,
                origin,
                remaining: &mut remaining,
                next: 0,
            };
            // Keep both arm signals for independent word-boundary proof.
            // DCE later removes their now-private, unobserved logic.
            if let Some(shared) = plan.filter(|p| p.matches(cell)) {
                shared.lower(&mut gates, &wires)?;
                continue;
            }
            gates.lower(&wires, &signals)?;
        }
        Ok((builder.finish()?, wires, word_bits))
    }

    #[cfg(test)]
    pub(crate) fn candidate_for_test(&self, net: &WordNetlist) -> (BitNetlist, Wires) {
        net.validate().unwrap();
        let (bits, wires, _) = self.candidate(net, Adder::Ripple, None).unwrap();
        (bits, wires)
    }
}

fn limit(at: Option<&SourceSpan>) -> BitError {
    BitError {
        code: "E_LIMIT",
        layer: "bit",
        message: "bit lowering exceeds max_bits".into(),
        span: at.cloned(),
        notes: vec![],
    }
}

/// Per-word-cell allocator. All generated gates and temporary bits retain provenance.
struct Gates<'a> {
    adder: Adder,
    builder: &'a mut BitBuilder,
    cell: &'a Cell,
    origin: Option<&'a SourceSpan>,
    remaining: &'a mut usize,
    next: usize,
}

impl Gates<'_> {
    fn emit(&mut self, kind: BitCellKind) -> Result<(), BitError> {
        self.builder
            .add_cell_with_origin(kind, self.cell.span.clone(), self.origin.cloned())?;
        Ok(())
    }

    fn wire(&mut self) -> Result<BitId, BitError> {
        *self.remaining = self
            .remaining
            .checked_sub(1)
            .ok_or_else(|| limit(self.origin))?;
        let name = format!("c{}.{}", self.cell.id.0, self.next);
        self.next += 1;
        self.builder
            .add_bit_with_origin(name, None, self.origin.cloned())
    }

    fn temp(&mut self, make: impl FnOnce(BitId) -> BitCellKind) -> Result<BitId, BitError> {
        let y = self.wire()?;
        self.emit(make(y))?;
        Ok(y)
    }
}
