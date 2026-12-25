use crate::{stats::run_pass, PassStats};
use ir::{BitCellKind::Dff, BitError, BitNetlist};
use std::collections::BTreeSet;

/// Retain every port, every register and all logic driving an observable pin.
/// Surviving IDs, source locations and cell order are unchanged.
pub fn dce(input: &BitNetlist) -> Result<(BitNetlist, PassStats), BitError> {
    run_pass("dce", input, |net| {
        let m = &mut net.module;
        let mut live: BTreeSet<_> = m
            .ports
            .iter()
            .flat_map(|p| p.bits.iter().copied())
            .collect();
        // State is a boundary, even for registers with no fanout. DFFs may
        // appear anywhere in the list, so seed all pins before walking back.
        for c in &m.cells {
            if let Dff { q, .. } = c.kind {
                live.insert(q);
                live.extend(c.kind.inputs());
            }
        }
        for c in m.cells.iter().rev() {
            if live.contains(&c.kind.output()) {
                live.extend(c.kind.inputs());
            }
        }
        let before = m.cells.len();
        m.cells.retain(|c| live.contains(&c.kind.output()));
        m.bits.retain(|b| live.contains(&b.id));
        before - m.cells.len()
    })
}
