//! Share structurally identical combinational drivers, including constants.
use crate::{equiv::sat::Limits, stats::run_pass, PassStats};
use ir::{BitCellKind::*, BitError, BitId, BitNetlist};
use std::collections::{hash_map::Entry, HashMap};

/// The first driver in validated dependency order wins. Changes count deleted
/// duplicates, excluding redirected loads. No implicit DCE or buffer insertion.
pub fn hashing(input: &BitNetlist) -> Result<(BitNetlist, PassStats), BitError> {
    hashing_with_limits(input, Limits::default())
}

pub fn hashing_with_limits(
    input: &BitNetlist,
    limits: Limits,
) -> Result<(BitNetlist, PassStats), BitError> {
    run_pass("hashing", input, limits, |net| {
        let m = &mut net.module;
        let mut shared = HashMap::new();
        let mut aliases = HashMap::new();
        m.cells.retain_mut(|cell| {
            let op = std::mem::discriminant(&cell.kind);
            let resolve = |id: &mut BitId| *id = *aliases.get(id).unwrap_or(id);
            let key = match &mut cell.kind {
                Const0 { .. } | Const1 { .. } => [None; 3],
                Buf { a, .. } | Not { a, .. } => {
                    resolve(a);
                    [Some(*a), None, None]
                }
                And2 { a, b, .. }
                | Or2 { a, b, .. }
                | Xor2 { a, b, .. }
                | Nand2 { a, b, .. }
                | Nor2 { a, b, .. }
                | Xnor2 { a, b, .. } => {
                    resolve(a);
                    resolve(b);
                    [Some((*a).min(*b)), Some((*a).max(*b)), None]
                }
                Mux2 { sel, t, f, .. } => {
                    resolve(sel);
                    resolve(t);
                    resolve(f);
                    [Some(*sel), Some(*t), Some(*f)]
                }
                Dff { .. } => return true,
            };
            let y = cell.kind.output();
            match shared.entry((op, key)) {
                Entry::Vacant(slot) => {
                    slot.insert(y);
                    true
                }
                Entry::Occupied(slot) => {
                    aliases.insert(y, *slot.get());
                    false
                }
            }
        });

        // DFFs can precede their input drivers. Resolve these loads only
        // after visiting the whole DAG. Direct input clocks never alias.
        let resolve = |id: &mut BitId| *id = *aliases.get(id).unwrap_or(id);
        for c in &mut m.cells {
            if let Dff { d, reset, en, .. } = &mut c.kind {
                resolve(d);
                if let Some(r) = reset {
                    resolve(&mut r.rst);
                }
                if let Some(e) = en {
                    resolve(e);
                }
            }
        }
        for port in &mut m.ports {
            port.bits.iter_mut().for_each(resolve);
        }
        m.bits.retain(|bit| !aliases.contains_key(&bit.id));
        aliases.len()
    })
}
