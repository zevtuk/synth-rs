use super::Gates;
use ir::{BinaryOp as B, BitCellKind::*, BitError, BitId, UnaryOp};

impl Gates<'_> {
    pub(super) fn shift(
        &mut self,
        op: B,
        input: &[BitId],
        amount: &[BitId],
        out: &[BitId],
    ) -> Result<(), BitError> {
        let width = input.len();
        let fill = if op == B::ShrArith {
            input[width - 1]
        } else {
            self.temp(|y| Const0 { y })?
        };
        // A single upper amount bit suffices to shift out the entire input.
        // Reduce those bits together, even for amounts wider than usize.
        let stages = (usize::BITS - (width - 1).leading_zeros()) as usize;
        let (low, high) = amount.split_at(stages.min(amount.len()));
        let overflow = match high {
            [] => None,
            [bit] => Some(*bit),
            _ => {
                let any = self.wire()?;
                self.reduce(UnaryOp::RedOr, high, any)?;
                Some(any)
            }
        };
        let mut current = input.to_vec();
        for (k, &sel) in low.iter().enumerate() {
            let distance = 1usize << k;
            let last = k + 1 == low.len() && overflow.is_none();
            let mut next = Vec::with_capacity(width);
            for (i, &f) in current.iter().enumerate() {
                let src = if op == B::Shl {
                    i.checked_sub(distance)
                } else {
                    i.checked_add(distance)
                };
                let t = src.and_then(|j| current.get(j)).copied().unwrap_or(fill);
                let y = if last { out[i] } else { self.wire()? };
                self.emit(Mux2 { sel, t, f, y })?;
                next.push(y);
            }
            current = next;
        }
        if let Some(sel) = overflow {
            for (&f, &y) in current.iter().zip(out) {
                self.emit(Mux2 { sel, t: fill, f, y })?;
            }
        }
        Ok(())
    }
}
