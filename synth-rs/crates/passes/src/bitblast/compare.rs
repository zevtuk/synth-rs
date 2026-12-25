use super::Gates;
use ir::{BitCellKind::*, BitError, BitId, CompareOp as C, UnaryOp};

impl Gates<'_> {
    pub(super) fn compare(
        &mut self,
        op: C,
        left: &[BitId],
        right: &[BitId],
        signed: bool,
        y: BitId,
    ) -> Result<(), BitError> {
        if matches!(op, C::Eq | C::Ne) {
            let mut diff = Vec::with_capacity(left.len());
            for (&a, &b) in left.iter().zip(right) {
                diff.push(self.temp(|y| Xor2 { a, b, y })?);
            }
            let reduction = if op == C::Eq {
                UnaryOp::RedNor
            } else {
                UnaryOp::RedOr
            };
            return self.reduce(reduction, &diff, y);
        }

        // The highest differing bit decides. Each more significant difference
        // overrides the result below it. Equal operands retain the initial value.
        let greater = matches!(op, C::Gt | C::Ge);
        let inclusive = matches!(op, C::Le | C::Ge);
        let mut result = self.temp(|y| {
            if inclusive {
                Const1 { y }
            } else {
                Const0 { y }
            }
        })?;
        for (i, (&a, &b)) in left.iter().zip(right).enumerate() {
            let msb = i + 1 == left.len();
            let sel = self.temp(|y| Xor2 { a, b, y })?;
            // A set sign bit orders below a clear sign bit.
            let t = if greater ^ (signed && msb) { a } else { b };
            let dest = if msb { y } else { self.wire()? };
            self.emit(Mux2 {
                sel,
                t,
                f: result,
                y: dest,
            })?;
            result = dest;
        }
        Ok(())
    }
}
