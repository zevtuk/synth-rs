//! Bounds for two-state indexed reads and writes. Unknown or wrapping
//! arithmetic must never narrow the set of possible indices.
use crate::{error, BinaryOp, Design, ExprId, ExprKind, Packed, Range, Result, SourceSpan};

/// Progression of source indices, independent of the declaration direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Plus,
    Minus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub range: Range,
    /// Bits per element of the outermost dimension.
    pub stride: u32,
    /// Total selected bits.
    pub width: u32,
    pub direction: Direction,
}

impl Layout {
    fn delta(self) -> Result<i64> {
        if self.width == 0 || self.stride == 0 || !self.width.is_multiple_of(self.stride) {
            return Err(error(
                "E_WIDTH",
                "select width must cover whole elements",
                None,
            ));
        }
        let n = i64::from(self.width / self.stride - 1);
        Ok(match self.direction {
            Direction::Plus => n,
            Direction::Minus => -n,
        })
    }

    /// Lowest bit offset of the selected part for a concrete source index.
    pub fn offset(self, index: i64) -> Result<u32> {
        let overflow = || error("E_WIDTH", "select offset overflow", None);
        let end = index.checked_add(self.delta()?).ok_or_else(overflow)?;
        let first = self.range.offset(index)?.min(self.range.offset(end)?);
        u32::try_from(first)
            .ok()
            .and_then(|n| n.checked_mul(self.stride))
            .ok_or_else(overflow)
    }
}

impl Design {
    /// Use the same conservative 64-bit index limit as native elaboration.
    /// Compute once per node so sharing a DAG never causes recursive expansion.
    pub(crate) fn index_bounds(
        &self,
        kind: &ExprKind,
        ty: &Packed,
    ) -> Result<Option<(i128, i128)>> {
        if ty.width() > 64 {
            return Ok(None);
        }
        let size = 1i128 << ty.width();
        let full = if ty.signed {
            (-size / 2, size / 2 - 1)
        } else {
            (0, size - 1)
        };
        let candidate = match *kind {
            ExprKind::Bits(id) => {
                let bits = self.constant(id)?.bits();
                let raw =
                    i128::from_str_radix(bits, 2).expect("validated at most 64 binary digits");
                let n = if ty.signed && bits.starts_with('1') {
                    raw - size
                } else {
                    raw
                };
                Some((n, n))
            }
            ExprKind::Convert(_, id) => self.expr(id)?.bounds,
            ExprKind::Binary(op @ (BinaryOp::Add | BinaryOp::Sub), l, r) => self
                .expr(l)?
                .bounds
                .zip(self.expr(r)?.bounds)
                .map(|((a, b), (c, d))| {
                    if op == BinaryOp::Add {
                        (a + c, b + d)
                    } else {
                        (a - d, b - c)
                    }
                }),
            // Drop the interval on host overflow or (below) operation-width wrap.
            ExprKind::Binary(BinaryOp::Mul, l, r) => self
                .expr(l)?
                .bounds
                .zip(self.expr(r)?.bounds)
                .and_then(|((a, b), (c, d))| {
                    let p = [
                        a.checked_mul(c)?,
                        a.checked_mul(d)?,
                        b.checked_mul(c)?,
                        b.checked_mul(d)?,
                    ];
                    Some((*p.iter().min()?, *p.iter().max()?))
                }),
            _ => None,
        };
        Ok(Some(
            candidate
                .filter(|&(a, b)| a >= full.0 && b <= full.1)
                .unwrap_or(full),
        ))
    }

    /// Fold aligned indexed writes into a choice of whole words. Keep the
    /// original selector if either arithmetic operation might truncate.
    pub fn write_selector(&self, index: ExprId, layout: Layout) -> Result<(ExprId, Layout)> {
        use ExprKind::Binary;
        let original = (index, layout);
        let width = layout.width;
        let range = layout.range;
        if layout.stride != 1
            || width <= 1
            || range.right != 0
            || range.left < 0
            || !range.size()?.is_multiple_of(u64::from(width))
        {
            return Ok(original);
        }
        let ty = self.value_type(index)?;
        if ty.signed || ty.width() > 64 {
            return Ok(original);
        }
        let scale = i128::from(width);
        let product = if layout.direction == Direction::Minus {
            let Binary(BinaryOp::Add, x, bias) = self.expr(index)?.kind else {
                return Ok(original);
            };
            if self.expr(bias)?.bounds != Some((scale - 1, scale - 1)) {
                return Ok(original);
            }
            x
        } else {
            index
        };
        let Binary(BinaryOp::Mul, mut word, factor) = self.expr(product)?.kind else {
            return Ok(original);
        };
        if self.expr(factor)?.bounds != Some((scale, scale)) {
            return Ok(original);
        }
        let Some((lo, hi)) = self.expr(word)?.bounds else {
            return Ok(original);
        };
        let last = hi * scale + scale - 1;
        if lo < 0 || last > i128::from(range.left) || last >= 1i128 << ty.width() {
            return Ok(original);
        }
        while let ExprKind::Convert(step, x) = self.expr(word)?.kind {
            if step.op != crate::Conversion::ZeroExtend {
                break;
            }
            word = x;
        }
        Ok((
            word,
            Layout {
                range: Range {
                    left: range.left / i64::from(width),
                    right: 0,
                },
                direction: Direction::Plus,
                width,
                stride: width,
            },
        ))
    }

    pub(crate) fn check_index(
        &self,
        index: ExprId,
        range: Range,
        delta: i64,
        s: &SourceSpan,
    ) -> Result<()> {
        let bad = || {
            error(
                "E_WIDTH",
                "index may select outside declared range",
                Some(s),
            )
        };
        let (lo, hi) = self.expr(index)?.bounds.ok_or_else(bad)?;
        if lo + i128::from(delta.min(0)) < i128::from(range.left.min(range.right))
            || hi + i128::from(delta.max(0)) > i128::from(range.left.max(range.right))
        {
            return Err(bad());
        }
        Ok(())
    }

    pub(crate) fn check_select(
        &self,
        p: &Packed,
        index: ExprId,
        layout: Layout,
        out: &Packed,
        s: &SourceSpan,
    ) -> Result<()> {
        let range = p.dimensions().first().copied().unwrap_or(Range {
            left: i64::from(p.width()) - 1,
            right: 0,
        });
        if range != layout.range || u64::from(p.width()) / range.size()? != u64::from(layout.stride)
        {
            return Err(error(
                "E_WIDTH",
                "select layout disagrees with packed base",
                Some(s),
            ));
        }
        out.expect_value(layout.width, false, s)?;
        let delta = layout
            .delta()
            .map_err(|e| error(e.code, e.message, Some(s)))?;
        self.check_index(index, range, delta, s)
    }
}
