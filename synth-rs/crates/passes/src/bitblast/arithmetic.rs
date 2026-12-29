use super::Gates;
use ir::{BitCellKind::*, BitError, BitId};

#[derive(Clone, Copy)]
pub(super) enum Operation {
    Add,
    Subtract,
    Selected(BitId),
}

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

// A group maps incoming carry c to generate | (propagate & c).
#[derive(Clone, Copy)]
struct Group {
    g: BitId,
    p: BitId,
}

impl Gates<'_> {
    fn combine(&mut self, lo: Group, hi: Group) -> Result<Group, BitError> {
        let through = self.temp(|y| And2 {
            a: hi.p,
            b: lo.g,
            y,
        })?;
        let g = self.temp(|y| Or2 {
            a: hi.g,
            b: through,
            y,
        })?;
        let p = self.temp(|y| And2 {
            a: hi.p,
            b: lo.p,
            y,
        })?;
        Ok(Group { g, p })
    }

    // Brent-Kung reduction and distribution. Hybrid uses four-bit
    // ripple blocks at the leaves, then pairs at every higher level.
    fn prefixes(&mut self, bits: &[Group], block: usize) -> Result<Vec<BitId>, BitError> {
        let mut groups = Vec::new();
        for chunk in bits.chunks_exact(block) {
            let mut group = chunk[0];
            for &hi in &chunk[1..] {
                group = self.combine(group, hi)?;
            }
            groups.push(group);
        }
        let boundaries = if groups.len() > 1 {
            self.prefixes(&groups, 2)?
        } else {
            groups.iter().map(|g| g.g).collect()
        };
        let mut result = Vec::with_capacity(bits.len());
        for (i, bit) in bits.iter().enumerate() {
            let carry = if (i + 1) % block == 0 {
                boundaries[i / block]
            } else if i == 0 {
                bit.g
            } else {
                let through = self.temp(|y| And2 {
                    a: bit.p,
                    b: result[i - 1],
                    y,
                })?;
                self.temp(|y| Or2 {
                    a: bit.g,
                    b: through,
                    y,
                })?
            };
            result.push(carry);
        }
        Ok(result)
    }

    pub(super) fn prefix_add(
        &mut self,
        left: &[BitId],
        right: &[BitId],
        out: &[BitId],
        op: Operation,
    ) -> Result<(), BitError> {
        let mut bits = Vec::new();
        let mut sums = Vec::new();
        for (i, (&a, &b)) in left.iter().zip(right).enumerate() {
            // a + (b XOR mode) + mode. At bit zero the two mode
            // terms cancel in the sum, and carry is b ? a : mode.
            let b = match op {
                Operation::Subtract => self.temp(|y| Not { a: b, y })?,
                Operation::Selected(mode) if i > 0 => self.temp(|y| Xor2 { a: b, b: mode, y })?,
                _ => b,
            };
            let p = self.temp(|y| Xor2 { a, b, y })?;
            sums.push(p);
            if i + 1 < out.len() {
                // Fold subtraction's initial carry into the low generate.
                let g = match (i, op) {
                    (0, Operation::Selected(mode)) => self.temp(|y| Mux2 {
                        sel: b,
                        t: a,
                        f: mode,
                        y,
                    })?,
                    (0, Operation::Subtract) => self.temp(|y| Or2 { a, b, y })?,
                    _ => self.temp(|y| And2 { a, b, y })?,
                };
                bits.push(Group { g, p });
            }
        }
        let block = if self.adder == super::Adder::Hybrid {
            4
        } else {
            2
        };
        let carries = self.prefixes(&bits, block)?;
        let a = sums[0];
        let y = out[0];
        self.emit(if matches!(op, Operation::Subtract) {
            Not { a, y }
        } else {
            Buf { a, y }
        })?;
        for i in 1..out.len() {
            self.emit(Xor2 {
                a: sums[i],
                b: carries[i - 1],
                y: out[i],
            })?;
        }
        Ok(())
    }
}
