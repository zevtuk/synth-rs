//! Sequential transformations and checks with explicit state relations.
mod event;
pub use event::{step_event, EventSample};
mod fsm;
pub use fsm::{extract_fsm, prove_one_hot, recode_one_hot, Fsm, FsmProof};
mod normalize;
mod prune;
pub use prune::{prune_state, require_state_projection};
mod reset;
pub use reset::{prove_reset, ResetProof};
mod trace;
pub use normalize::{extract_enables, lower_sync_controls, normalize_ff, require_same_transition};
pub use trace::{check_trace, TraceResult, TraceStart, TraceWitness, DEFAULT_DEPTH};

use crate::equiv::error;
use ir::{Bit, BitCell, BitCellKind, BitError, BitId, BitNetlist, CellId};

/// Append fresh signals without changing existing port or state identities.
struct Edit {
    net: BitNetlist,
    bit: u64,
    cell: u64,
}
impl Edit {
    fn new(net: &BitNetlist) -> Self {
        let bit = net
            .module
            .bits
            .iter()
            .map(|b| u64::from(b.id.0) + 1)
            .max()
            .unwrap_or(0);
        let cell = net
            .module
            .cells
            .iter()
            .map(|c| u64::from(c.id.0) + 1)
            .max()
            .unwrap_or(0);
        Self {
            net: net.clone(),
            bit,
            cell,
        }
    }
    fn gate(
        &mut self,
        source: &BitCell,
        kind: impl FnOnce(BitId) -> BitCellKind,
    ) -> Result<BitId, BitError> {
        let id = BitId(
            self.bit
                .try_into()
                .map_err(|_| error("bit IDs exhausted"))?,
        );
        self.bit += 1;
        self.net.module.bits.push(Bit {
            id,
            name: format!("seq{}", id.0),
            span: source.span.clone(),
            origin: source.origin.clone(),
        });
        self.drive(source, kind(id))?;
        Ok(id)
    }
    fn drive(&mut self, source: &BitCell, kind: BitCellKind) -> Result<(), BitError> {
        let id = CellId(
            self.cell
                .try_into()
                .map_err(|_| error("cell IDs exhausted"))?,
        );
        self.cell += 1;
        self.net.module.cells.push(BitCell {
            id,
            kind,
            span: source.span.clone(),
            origin: source.origin.clone(),
        });
        Ok(())
    }
}
