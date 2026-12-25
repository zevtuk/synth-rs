use super::Gates;
use ir::{BitCellKind::*, BitError, BitId};

impl Gates<'_> {
    /// Ripple carry, dropping the final carry. Subtraction adds !b with carry-in 1.
    pub(super) fn add(
        &mut self,
        left: &[BitId],
        right: &[BitId],
        out: &[BitId],
        subtract: bool,
    ) -> Result<(), BitError> {
        let mut carry = if subtract {
            Some(self.temp(|y| Const1 { y })?)
        } else {
            None
        };
        for (i, &y) in out.iter().enumerate() {
            let a = left[i];
            let b = if subtract {
                self.temp(|y| Not { a: right[i], y })?
            } else {
                right[i]
            };
            let last = i + 1 == out.len();
            if let Some(cin) = carry {
                let p = self.temp(|y| Xor2 { a, b, y })?;
                self.emit(Xor2 { a: p, b: cin, y })?;
                if !last {
                    let g = self.temp(|y| And2 { a, b, y })?;
                    let pc = self.temp(|y| And2 { a: p, b: cin, y })?;
                    carry = Some(self.temp(|y| Or2 { a: g, b: pc, y })?);
                }
            } else {
                self.emit(Xor2 { a, b, y })?;
                if !last {
                    carry = Some(self.temp(|y| And2 { a, b, y })?);
                }
            }
        }
        Ok(())
    }

    /// Two's complement preserves bits through the lowest set bit and flips higher bits.
    pub(super) fn negate(&mut self, input: &[BitId], out: &[BitId]) -> Result<(), BitError> {
        self.emit(Buf {
            a: input[0],
            y: out[0],
        })?;
        let mut lower_nonzero = input[0];
        for i in 1..out.len() {
            self.emit(Xor2 {
                a: input[i],
                b: lower_nonzero,
                y: out[i],
            })?;
            if i + 1 < out.len() {
                lower_nonzero = self.temp(|y| Or2 {
                    a: lower_nonzero,
                    b: input[i],
                    y,
                })?;
            }
        }
        Ok(())
    }

    /// Accumulate the low W product bits. Row i cannot affect bits below i,
    /// so commit bit i and retain only the upper suffix for the next row.
    pub(super) fn multiply(
        &mut self,
        left: &[BitId],
        right: &[BitId],
        out: &[BitId],
    ) -> Result<(), BitError> {
        let mut acc = Vec::new();
        for (i, &b) in right.iter().enumerate() {
            let width = out.len() - i;
            let mut sum = Vec::with_capacity(width);
            sum.push(out[i]);
            for _ in 1..width {
                sum.push(self.wire()?);
            }
            if i == 0 {
                for (&a, &y) in left.iter().zip(&sum) {
                    self.emit(And2 { a, b, y })?;
                }
            } else {
                let mut row = Vec::with_capacity(width);
                for &a in &left[..width] {
                    row.push(self.temp(|y| And2 { a, b, y })?);
                }
                self.add(&acc[1..], &row, &sum, false)?;
            }
            acc = sum;
        }
        Ok(())
    }
}
