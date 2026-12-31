//! Expand resolved packed operations into checked Typed RTL primitives.
use super::*;
use rtl_ir::{BinaryOp as B, CompareOp as C, ExprKind as X, UnaryOp as U};

impl Import {
    fn operator_error(&mut self, n: &Node, code: &'static str, msg: &str) -> IrError {
        let mut err = self.unsupported(n);
        err.code = code;
        err.message = msg.into();
        err
    }

    fn charge(&mut self, n: &Node, cost: usize) -> Result<()> {
        self.expansions += cost;
        if self.expansions > 16384 {
            return Err(self.operator_error(n, "E_LIMIT", "operator expansion limit"));
        }
        Ok(())
    }

    pub(super) fn inside(&mut self, n: &Node, ty: TypeId, s: SpanId) -> Result<ExprId> {
        let (value, items) = n
            .children
            .split_first()
            .ok_or_else(|| self.unsupported(n))?;
        self.charge(n, items.len())?;
        let value = self.expr(value)?;
        let mut matches = Vec::with_capacity(items.len());
        for item in items {
            let span = self.span(item)?;
            let test = if item.tag == "inside_range" {
                let [low, high] = item.children.as_slice() else {
                    return Err(self.unsupported(item));
                };
                match (low.tag.as_str(), high.tag.as_str()) {
                    ("unbounded", "unbounded") => return Err(self.unsupported(item)),
                    ("unbounded", _) => X::Compare(C::Le, value, self.expr(high)?),
                    (_, "unbounded") => X::Compare(C::Ge, value, self.expr(low)?),
                    _ => {
                        let low = self.expr(low)?;
                        let high = self.expr(high)?;
                        let ge = self.d.add_expr(ty, X::Compare(C::Ge, value, low), span)?;
                        let le = self.d.add_expr(ty, X::Compare(C::Le, value, high), span)?;
                        X::Binary(B::And, ge, le)
                    }
                }
            } else {
                self.pattern_compare(value, item, C::Eq, span)?
            };
            matches.push(self.d.add_expr(ty, test, span)?);
        }
        // Balance long sets to keep downstream expression depth logarithmic.
        while matches.len() > 1 {
            for i in 0..matches.len() / 2 {
                matches[i] =
                    self.d
                        .add_expr(ty, X::Binary(B::Or, matches[2 * i], matches[2 * i + 1]), s)?;
            }
            let len = matches.len();
            if len % 2 == 1 {
                matches[len / 2] = matches[len - 1];
            }
            matches.truncate(matches.len().div_ceil(2));
        }
        matches.pop().ok_or_else(|| self.unsupported(n))
    }

    pub(super) fn stream(&mut self, n: &Node, ty: TypeId, s: SpanId) -> Result<ExprId> {
        let parts = n
            .children
            .iter()
            .map(|v| self.expr(v))
            .collect::<Result<Vec<_>>>()?;
        if n.tag == "stream_cast" {
            let width = n.children[0].width;
            if width > n.width {
                return Err(self.unsupported(n));
            }
            // Streaming assignment aligns at the MSB, padding on the right.
            let mut value = parts[0];
            if width < n.width {
                let pad = self.d.add_packed(n.width - width, false, &[], s)?;
                let zero = self
                    .d
                    .add_constant(pad, &"0".repeat((n.width - width) as usize), s)?;
                let zero = self.d.add_expr(pad, X::Bits(zero), s)?;
                let raw = self.d.add_packed(n.width, false, &[], s)?;
                value = self.d.add_expr(raw, X::Concat(vec![value, zero]), s)?;
            }
            return self.d.convert(
                value,
                &[Step {
                    op: Conversion::Reinterpret,
                    result: ty,
                }],
                s,
            );
        }
        let flat = self.d.add_expr(ty, X::Concat(parts), s)?;
        let size = n.text.parse::<u64>().map_err(|_| self.unsupported(n))?;
        if size == 0 || size >= u64::from(n.width) {
            return Ok(flat);
        }
        let size = size as u32;
        self.charge(n, n.width.div_ceil(size) as usize)?;
        let mut blocks = Vec::new();
        for offset in (0..n.width).step_by(size as usize) {
            let width = size.min(n.width - offset);
            let t = self.d.add_packed(width, false, &[], s)?;
            blocks.push(self.d.add_expr(
                t,
                X::Slice {
                    base: flat,
                    offset,
                    width,
                },
                s,
            )?);
        }
        self.d.add_expr(ty, X::Concat(blocks), s)
    }

    pub(super) fn arithmetic(&mut self, n: &Node, ty: TypeId, s: SpanId) -> Result<ExprId> {
        let width = n.width;
        if width > 32 {
            return Err(self.operator_error(n, "E_LIMIT", "arithmetic expansion exceeds 32 bits"));
        }
        let a = self.expr(&n.children[0])?;
        let b = self.expr(&n.children[1])?;
        let bit = self.d.add_packed(1, false, &[], s)?;
        let mut bounds = self.d.expr(b)?.index_interval();
        let input = self.input(b)?;
        if let (Some(id), Some((lo, hi))) = (input, &mut bounds) {
            for &(sig, l, h) in &self.guards {
                if id == sig {
                    *lo = (*lo).max(l);
                    *hi = (*hi).min(h);
                }
            }
        }
        if n.text == "Power" {
            let Some((lo, hi)) = bounds else {
                return Err(self.operator_error(n, "E_LIMIT", "exponent exceeds 64 bits"));
            };
            if lo < 0 || hi < lo {
                return Err(self.operator_error(
                    n,
                    "E_UNSUPPORTED",
                    "power requires a nonnegative exponent",
                ));
            }
            if hi > 255 {
                return Err(self.operator_error(n, "E_LIMIT", "exponent exceeds 255"));
            }
            let count = hi.checked_ilog2().map_or(0, |x| x + 1);
            self.charge(n, (width * width * count) as usize)?;
            let one = self
                .d
                .add_constant(ty, &format!("{:0w$b}", 1, w = width as usize), s)?;
            let mut product = self.d.add_expr(ty, X::Bits(one), s)?;
            let mut factor = a;
            for offset in 0..count {
                let take = self.d.add_expr(
                    bit,
                    X::Slice {
                        base: b,
                        offset,
                        width: 1,
                    },
                    s,
                )?;
                let mul = self.d.add_expr(ty, X::Binary(B::Mul, product, factor), s)?;
                product = self.d.add_expr(
                    ty,
                    X::Choose {
                        test: take,
                        when_true: mul,
                        when_false: product,
                    },
                    s,
                )?;
                if offset + 1 < count {
                    factor = self.d.add_expr(ty, X::Binary(B::Mul, factor, factor), s)?;
                }
            }
            return Ok(product);
        }
        let safe = bounds.is_some_and(|(lo, hi)| lo > 0 || hi < 0)
            || input.is_some_and(|id| self.nonzero.contains(&id));
        if !safe {
            return Err(self.operator_error(n, "E_UNSUPPORTED", "divisor may be zero"));
        }
        self.charge(n, (width * width) as usize)?;
        let raw = self.d.add_packed(width, false, &[], s)?;
        let mut div = Divider {
            d: &mut self.d,
            s,
            width,
            raw,
            bit,
        };
        let (a, sa) = div.magnitude(a, n.signed)?;
        let (b, sb) = div.magnitude(b, n.signed)?;
        let remainder = n.text == "Mod";
        let result = div.unsigned(a, b, remainder)?;
        if !n.signed {
            return Ok(result);
        }
        let sign = if remainder {
            sa.unwrap()
        } else {
            div.d
                .add_expr(bit, X::Binary(B::Xor, sa.unwrap(), sb.unwrap()), s)?
        };
        let signed = div.negate_if(result, sign)?;
        div.d.convert(
            signed,
            &[Step {
                op: Conversion::Reinterpret,
                result: ty,
            }],
            s,
        )
    }
}

struct Divider<'a> {
    d: &'a mut Design,
    s: SpanId,
    width: u32,
    raw: TypeId,
    bit: TypeId,
}

impl Divider<'_> {
    fn negate_if(&mut self, value: ExprId, test: ExprId) -> Result<ExprId> {
        let neg = self.d.add_expr(self.raw, X::Unary(U::Neg, value), self.s)?;
        self.d.add_expr(
            self.raw,
            X::Choose {
                test,
                when_true: neg,
                when_false: value,
            },
            self.s,
        )
    }
    fn magnitude(&mut self, base: ExprId, signed: bool) -> Result<(ExprId, Option<ExprId>)> {
        if !signed {
            return Ok((base, None));
        }
        let sign = self.d.add_expr(
            self.bit,
            X::Slice {
                base,
                offset: self.width - 1,
                width: 1,
            },
            self.s,
        )?;
        let bits = self.d.convert(
            base,
            &[Step {
                op: Conversion::Reinterpret,
                result: self.raw,
            }],
            self.s,
        )?;
        Ok((self.negate_if(bits, sign)?, Some(sign)))
    }
    // After k steps rem is the remainder of the k-bit prefix. The next
    // shifted prefix still fits in W bits, including at the last step.
    fn unsigned(&mut self, a: ExprId, b: ExprId, remainder: bool) -> Result<ExprId> {
        let s = self.s;
        let zero = self
            .d
            .add_constant(self.raw, &"0".repeat(self.width as usize), s)?;
        let mut rem = self.d.add_expr(self.raw, X::Bits(zero), s)?;
        let mut quotient = Vec::new();
        for offset in (0..self.width).rev() {
            let bit = self.d.add_expr(
                self.bit,
                X::Slice {
                    base: a,
                    offset,
                    width: 1,
                },
                s,
            )?;
            let shifted = if self.width == 1 {
                bit
            } else {
                let t = self.d.add_packed(self.width - 1, false, &[], s)?;
                let upper = self.d.add_expr(
                    t,
                    X::Slice {
                        base: rem,
                        offset: 0,
                        width: self.width - 1,
                    },
                    s,
                )?;
                self.d.add_expr(self.raw, X::Concat(vec![upper, bit]), s)?
            };
            let test = self
                .d
                .add_expr(self.bit, X::Compare(C::Ge, shifted, b), s)?;
            quotient.push(test);
            let diff = self
                .d
                .add_expr(self.raw, X::Binary(B::Sub, shifted, b), s)?;
            rem = self.d.add_expr(
                self.raw,
                X::Choose {
                    test,
                    when_true: diff,
                    when_false: shifted,
                },
                s,
            )?;
        }
        if remainder {
            Ok(rem)
        } else {
            self.d.add_expr(self.raw, X::Concat(quotient), s)
        }
    }
}
