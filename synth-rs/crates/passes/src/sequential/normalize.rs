use super::Edit;
use crate::{equiv::sat::Limits, require_equivalent, ProofStats};
use ir::{BitCellKind::*, BitError, BitNetlist};
use std::collections::BTreeMap;

/// Make holds explicit in the proof operand. Reset remains a separately
/// matched control, so this also preserves asynchronous assertion.
fn transition(net: &BitNetlist) -> Result<BitNetlist, BitError> {
    net.validate()?;
    let mut edit = Edit::new(net);
    for (i, c) in net.module.cells.iter().enumerate() {
        if let Dff {
            q,
            d,
            en: Some(sel),
            ..
        } = c.kind
        {
            let data = edit.gate(c, |y| Mux2 { sel, t: d, f: q, y })?;
            if let Dff { en, d, .. } = &mut edit.net.module.cells[i].kind {
                *en = None;
                *d = data;
            }
        }
    }
    Ok(edit.net)
}

/// Compare effective loads for arbitrary matched state and input values.
/// Clock identity, edge, reset metadata and reset functions are checked too.
pub fn require_same_transition(
    a: &BitNetlist,
    b: &BitNetlist,
    limits: Limits,
) -> Result<ProofStats, BitError> {
    require_equivalent(&transition(a)?, &transition(b)?, limits)
}

/// Recognize both polarities of a D-input feedback mux. Keep existing
/// enables and do not disturb shared users of the original mux.
pub fn normalize_ff(
    net: &BitNetlist,
    limits: Limits,
) -> Result<(BitNetlist, usize, ProofStats), BitError> {
    net.validate()?;
    let drivers: BTreeMap<_, _> = net
        .module
        .cells
        .iter()
        .map(|c| (c.kind.output(), c.kind))
        .collect();
    let resolve = |mut id| {
        while let Some(Buf { a, .. }) = drivers.get(&id) {
            id = *a;
        }
        id
    };
    let mut edit = Edit::new(net);
    let mut count = 0;
    for (i, c) in net.module.cells.iter().enumerate() {
        let Dff { d, q, en: None, .. } = c.kind else {
            continue;
        };
        let Some(&Mux2 { sel, t, f, .. }) = drivers.get(&resolve(d)) else {
            continue;
        };
        let (data, enable) = if resolve(f) == q {
            (t, sel)
        } else if resolve(t) == q {
            (f, edit.gate(c, |y| Not { a: sel, y })?)
        } else {
            continue;
        };
        if let Dff { d, en, .. } = &mut edit.net.module.cells[i].kind {
            *d = data;
            *en = Some(enable);
            count += 1;
        }
    }
    let proof = require_same_transition(net, &edit.net, limits)?;
    Ok((edit.net, count, proof))
}
