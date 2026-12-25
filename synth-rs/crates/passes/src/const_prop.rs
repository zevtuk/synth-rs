use crate::{equiv::sat::Limits, stats::run_pass, PassStats};
use ir::{
    BitCellKind::{self, *},
    BitError, BitId, BitNetlist,
};
use std::collections::BTreeMap;

/// Fold combinational constants and identities in topological order. Preserve
/// each destination ID and its provenance. DCE can then remove unused drivers.
pub fn const_prop(input: &BitNetlist) -> Result<(BitNetlist, PassStats), BitError> {
    const_prop_with_limits(input, Limits::default())
}

pub fn const_prop_with_limits(
    input: &BitNetlist,
    limits: Limits,
) -> Result<(BitNetlist, PassStats), BitError> {
    run_pass("const_prop", input, limits, |net| {
        let mut facts = Facts::default();
        let mut changes = 0;
        for cell in &mut net.module.cells {
            let gate = facts.fold(cell.kind);
            match gate {
                Const0 { y } => {
                    facts.constants.insert(y, false);
                }
                Const1 { y } => {
                    facts.constants.insert(y, true);
                }
                Buf { a, y } => {
                    facts.aliases.insert(y, a);
                }
                _ => {}
            }
            if gate != cell.kind {
                cell.kind = gate;
                changes += 1;
            }
        }
        changes
    })
}

#[derive(Default)]
struct Facts {
    constants: BTreeMap<BitId, bool>,
    // Buffer sources are resolved on insertion, so one lookup is sufficient.
    aliases: BTreeMap<BitId, BitId>,
}

fn constant(value: bool, y: BitId) -> BitCellKind {
    if value {
        Const1 { y }
    } else {
        Const0 { y }
    }
}

impl Facts {
    fn source(&self, a: BitId) -> BitId {
        self.aliases.get(&a).copied().unwrap_or(a)
    }

    fn unary(&self, a: BitId, invert: bool, y: BitId) -> BitCellKind {
        let a = self.source(a);
        match self.constants.get(&a) {
            Some(&value) => constant(value ^ invert, y),
            None if invert => Not { a, y },
            None => Buf { a, y },
        }
    }

    fn fold(&self, mut gate: BitCellKind) -> BitCellKind {
        // Bypass buffers for combinational consumers. Keep the original DFF
        // connections so state and its control pins remain directly comparable.
        match &mut gate {
            And2 { a, b, .. }
            | Nand2 { a, b, .. }
            | Or2 { a, b, .. }
            | Nor2 { a, b, .. }
            | Xor2 { a, b, .. }
            | Xnor2 { a, b, .. } => {
                *a = self.source(*a);
                *b = self.source(*b);
            }
            Mux2 { sel, t, f, .. } => {
                *sel = self.source(*sel);
                *t = self.source(*t);
                *f = self.source(*f);
            }
            _ => {}
        }
        match gate {
            // State is unknown even if D, reset or enable is constant.
            Const0 { .. } | Const1 { .. } | Dff { .. } => gate,
            Buf { a, y } => self.unary(a, false, y),
            Not { a, y } => self.unary(a, true, y),
            And2 { a, b, y }
            | Nand2 { a, b, y }
            | Or2 { a, b, y }
            | Nor2 { a, b, y }
            | Xor2 { a, b, y }
            | Xnor2 { a, b, y } => {
                let invert = matches!(gate, Nand2 { .. } | Nor2 { .. } | Xnor2 { .. });
                let xor = matches!(gate, Xor2 { .. } | Xnor2 { .. });
                if a == b {
                    return if xor {
                        constant(invert, y)
                    } else {
                        self.unary(a, invert, y)
                    };
                }
                let known = self
                    .constants
                    .get(&a)
                    .map(|&v| (v, b))
                    .or_else(|| self.constants.get(&b).map(|&v| (v, a)));
                if let Some((v, other)) = known {
                    if xor {
                        return self.unary(other, v ^ invert, y);
                    }
                    // Zero controls AND, one controls OR.
                    if v == matches!(gate, Or2 { .. } | Nor2 { .. }) {
                        return constant(v ^ invert, y);
                    }
                    return self.unary(other, invert, y);
                }
                gate
            }
            Mux2 { sel, t, f, y } => {
                if let Some(&v) = self.constants.get(&sel) {
                    return self.unary(if v { t } else { f }, false, y);
                }
                if t == f {
                    return self.unary(t, false, y);
                }
                // When a data pin equals the selector its selected value is known.
                let on_true = if t == sel {
                    Some(true)
                } else {
                    self.constants.get(&t).copied()
                };
                let on_false = if f == sel {
                    Some(false)
                } else {
                    self.constants.get(&f).copied()
                };
                match (on_true, on_false) {
                    (Some(a), Some(b)) if a == b => constant(a, y),
                    (Some(_), Some(b)) => self.unary(sel, b, y),
                    (Some(true), None) => Or2 { a: sel, b: f, y },
                    (None, Some(false)) => And2 { a: sel, b: t, y },
                    _ => gate,
                }
            }
        }
    }
}
