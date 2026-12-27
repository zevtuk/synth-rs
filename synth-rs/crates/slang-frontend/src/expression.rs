use super::*;
use rtl_ir::{BinaryOp as B, CompareOp as C, ExprKind as X, UnaryOp as U};

fn integer(n: &Node) -> Option<i64> {
    if n.tag != "bits" || n.width > 64 {
        return None;
    }
    let raw = i128::from_str_radix(&n.text, 2).ok()?;
    let sign = n.signed && n.text.starts_with('1');
    i64::try_from(if sign { raw - (1i128 << n.width) } else { raw }).ok()
}

impl Import {
    pub(super) fn steps(
        &mut self,
        from: TypeId,
        to: TypeId,
        propagated: bool,
        s: SpanId,
    ) -> Result<Vec<Step>> {
        let (Type::Packed(src), Type::Packed(dst)) = (self.d.ty(from)?, self.d.ty(to)?) else {
            return Err(IrError {
                code: "E_WIDTH",
                message: "array conversion".into(),
                span: Some(self.d.span(s)?.clone()),
                notes: vec![],
                layer: "slang",
            });
        };
        let (width, signed) = (dst.width(), dst.signed);
        let (old, sign) = (src.width(), src.signed);
        let mut steps = vec![];
        // Propagated contexts choose the sign before resizing. Ordinary
        // assignment and output connections resize using the source sign.
        let extend_signed = if propagated { signed } else { sign };
        if extend_signed != sign {
            steps.push(Step {
                op: Conversion::Reinterpret,
                result: self.d.add_packed(old, extend_signed, &[], s)?,
            });
        }
        if old != width {
            let op = if old > width {
                Conversion::Truncate
            } else if extend_signed {
                Conversion::SignExtend
            } else {
                Conversion::ZeroExtend
            };
            steps.push(Step {
                op,
                result: self.d.add_packed(width, extend_signed, &[], s)?,
            });
        }
        if extend_signed != signed {
            steps.push(Step {
                op: Conversion::Reinterpret,
                result: to,
            });
        }
        Ok(steps)
    }
    pub(super) fn truth(&mut self, n: &Node) -> Result<ExprId> {
        let v = self.expr(n)?;
        if n.width == 1 && !n.signed {
            return Ok(v);
        }
        let s = self.span(n)?;
        let ty = self.d.add_packed(1, false, &[], s)?;
        self.d.add_expr(ty, X::Unary(U::RedOr, v), s)
    }
    fn layout(&mut self, n: &Node) -> Result<(Layout, Option<u32>)> {
        let a = &n.children;
        let base = &a[0];
        let (l, r) = base
            .ranges
            .first()
            .copied()
            .unwrap_or((base.width as i32 - 1, 0));
        let range = Range {
            left: l.into(),
            right: r.into(),
        };
        let stride = (u64::from(base.width) / range.size()?) as u32;
        let direction = match n.text.as_str() {
            "" | "IndexedUp" => Direction::Plus,
            "IndexedDown" => Direction::Minus,
            "Simple" if l >= r => Direction::Minus,
            "Simple" => Direction::Plus,
            _ => return Err(self.unsupported(n)),
        };
        let layout = Layout {
            range,
            stride,
            width: n.width,
            direction,
        };
        let offset = integer(&a[1])
            .map(|i| layout.offset(i))
            .transpose()
            .map_err(|mut e| {
                e.span = self.unsupported(n).span;
                e
            })?;
        Ok((layout, offset))
    }
    fn element(&mut self, n: &Node) -> Result<(TypeId, SignalId, ExprId)> {
        let a = &n.children;
        let id = self.signal(&a[0])?;
        let Type::Array { element, .. } = *self.d.ty(self.d.signal(id)?.ty)? else {
            return Err(self.unsupported(n));
        };
        Ok((element, id, self.expr(&a[1])?))
    }
    pub(super) fn target(&mut self, n: &Node) -> Result<LvalueId> {
        let s = self.span(n)?;
        let a = &n.children;
        let (ty, target) = match n.tag.as_str() {
            "ref" => {
                let sig = self.signal(n)?;
                (self.d.signal(sig)?.ty, Target::Signal(sig))
            }
            "index" if a[0].array => {
                let (ty, array, index) = self.element(n)?;
                (ty, Target::Element { array, index })
            }
            "index" | "range" => {
                let (_, Some(offset)) = self.layout(n)? else {
                    return Err(self.unsupported(n));
                };
                (
                    self.ty(n, s)?,
                    Target::Slice {
                        base: self.target(&a[0])?,
                        offset,
                        width: n.width,
                    },
                )
            }
            "concat" => (
                self.ty(n, s)?,
                Target::Concat(a.iter().map(|p| self.target(p)).collect::<Result<_>>()?),
            ),
            _ => return Err(self.unsupported(n)),
        };
        self.d.add_lvalue(ty, target, s)
    }
    pub(super) fn expr(&mut self, n: &Node) -> Result<ExprId> {
        let s = self.span(n)?;
        let a = &n.children;
        if n.tag == "ref" {
            let id = self.signal(n)?;
            return self.d.add_expr(self.d.signal(id)?.ty, X::Read(id), s);
        }
        if n.tag == "index" && a[0].array {
            let (ty, array, index) = self.element(n)?;
            return self.d.add_expr(ty, X::Element { array, index }, s);
        }
        let ty = self.ty(n, s)?;
        let kind = match n.tag.as_str() {
            "bits" => X::Bits(self.d.add_constant(ty, &n.text, s)?),
            "cast" => {
                let input = self.expr(&a[0])?;
                return self.d.convert(
                    input,
                    &[Step {
                        op: Conversion::Reinterpret,
                        result: ty,
                    }],
                    s,
                );
            }
            "convert" => {
                let base = self.expr(&a[0])?;
                let steps = self.steps(self.d.expr(base)?.ty, ty, n.text == "Propagated", s)?;
                return self.d.convert(base, &steps, s);
            }
            "concat" => X::Concat(a.iter().map(|p| self.expr(p)).collect::<Result<_>>()?),
            "repeat" if a[0].width > 0 => {
                X::Concat(vec![self.expr(&a[0])?; (n.width / a[0].width) as usize])
            }
            "choose" => X::Choose {
                test: self.truth(&a[0])?,
                when_true: self.expr(&a[1])?,
                when_false: self.expr(&a[2])?,
            },
            "unary" => {
                let op = match n.text.as_str() {
                    "Plus" => U::Copy,
                    "Minus" => U::Neg,
                    "BitwiseNot" => U::Not,
                    "LogicalNot" => U::LogicalNot,
                    "BitwiseAnd" => U::RedAnd,
                    "BitwiseOr" => U::RedOr,
                    "BitwiseXor" => U::RedXor,
                    "BitwiseNand" => U::RedNand,
                    "BitwiseNor" => U::RedNor,
                    "BitwiseXnor" => U::RedXnor,
                    _ => return Err(self.unsupported(n)),
                };
                X::Unary(op, self.expr(&a[0])?)
            }
            "binary" => self.binary(n, s)?,
            "index" | "range" => {
                let base = self.expr(&a[0])?;
                let (layout, offset) = self.layout(n)?;
                match offset {
                    Some(offset) => X::Slice {
                        base,
                        offset,
                        width: n.width,
                    },
                    None => X::Select {
                        base,
                        index: self.expr(&a[1])?,
                        layout,
                    },
                }
            }
            _ => return Err(self.unsupported(n)),
        };
        self.d.add_expr(ty, kind, s)
    }
    fn binary(&mut self, n: &Node, s: SpanId) -> Result<X> {
        let a = &n.children;
        let op = n.text.as_str();
        if matches!(op, "LogicalAnd" | "LogicalOr") {
            return Ok(X::Binary(
                if op == "LogicalAnd" { B::And } else { B::Or },
                self.truth(&a[0])?,
                self.truth(&a[1])?,
            ));
        }
        let l = self.expr(&a[0])?;
        let mut r = self.expr(&a[1])?;
        let op = match op {
            "Add" => B::Add,
            "Subtract" => B::Sub,
            "Multiply" => B::Mul,
            "BinaryAnd" => B::And,
            "BinaryOr" => B::Or,
            "BinaryXor" => B::Xor,
            "BinaryXnor" => B::Xnor,
            "LogicalShiftLeft" | "ArithmeticShiftLeft" => B::Shl,
            "ArithmeticShiftRight" if n.signed => B::ShrArith,
            "LogicalShiftRight" | "ArithmeticShiftRight" => B::ShrLogical,
            other => {
                return Ok(X::Compare(
                    match other {
                        "Equality" => C::Eq,
                        "Inequality" => C::Ne,
                        "GreaterThan" => C::Gt,
                        "GreaterThanEqual" => C::Ge,
                        "LessThan" => C::Lt,
                        "LessThanEqual" => C::Le,
                        _ => return Err(self.unsupported(n)),
                    },
                    l,
                    r,
                ))
            }
        };
        if matches!(op, B::Shl | B::ShrLogical | B::ShrArith) && a[1].signed {
            let ty = self.d.add_packed(a[1].width, false, &[], s)?;
            r = self.d.convert(
                r,
                &[Step {
                    op: Conversion::Reinterpret,
                    result: ty,
                }],
                s,
            )?;
        }
        Ok(X::Binary(op, l, r))
    }
}
