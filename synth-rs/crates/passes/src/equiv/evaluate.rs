use super::{error, Boundary, Observable};
use ir::{BitCellKind::*, BitError, BitId, BitNetlist};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Difference<'a> {
    pub at: Observable<'a>,
    pub reference: bool,
    pub implementation: bool,
}

/// Result for exactly one assignment. A mismatch includes every differing pin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sample<'a> {
    Agree,
    Different(Vec<Difference<'a>>),
}

impl<'a> Boundary<'a> {
    /// Replay directly on the two original circuits, independently of miter wiring.
    pub fn evaluate(&self, assignment: &[bool]) -> Result<Sample<'a>, BitError> {
        let left = settle(
            self.reference,
            self.sources().iter().map(|p| p.reference),
            assignment,
        )?;
        let right = settle(
            self.implementation,
            self.sources().iter().map(|p| p.implementation),
            assignment,
        )?;
        let mut differences = Vec::new();
        for p in self.observables() {
            let reference = left[&p.reference];
            let implementation = right[&p.implementation];
            if reference != implementation {
                differences.push(Difference {
                    at: p.label,
                    reference,
                    implementation,
                });
            }
        }
        Ok(if differences.is_empty() {
            Sample::Agree
        } else {
            Sample::Different(differences)
        })
    }
}

// Only called for validated DAGs with all primary inputs and Qs bound.
pub(crate) fn settle(
    net: &BitNetlist,
    sources: impl ExactSizeIterator<Item = BitId>,
    assignment: &[bool],
) -> Result<BTreeMap<BitId, bool>, BitError> {
    if sources.len() != assignment.len() {
        return Err(error(format!(
            "expected {} source bits, got {}",
            sources.len(),
            assignment.len()
        )));
    }
    let mut values: BTreeMap<_, _> = sources.zip(assignment.iter().copied()).collect();
    for cell in &net.module.cells {
        let v = |id| values[&id];
        let value = match cell.kind {
            Const0 { .. } => false,
            Const1 { .. } => true,
            Buf { a, .. } => v(a),
            Not { a, .. } => !v(a),
            And2 { a, b, .. } => v(a) & v(b),
            Or2 { a, b, .. } => v(a) | v(b),
            Xor2 { a, b, .. } => v(a) ^ v(b),
            Nand2 { a, b, .. } => !(v(a) & v(b)),
            Nor2 { a, b, .. } => !(v(a) | v(b)),
            Xnor2 { a, b, .. } => v(a) == v(b),
            Mux2 { sel, t, f, .. } => v(if v(sel) { t } else { f }),
            Dff { .. } => continue,
        };
        values.insert(cell.kind.output(), value);
    }
    Ok(values)
}
