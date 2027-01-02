use super::*;
use crate::{Conversion, Selection, TypedExpr};
use ast::{BinaryOp as B, ExprKind as E, UnaryOp as U};
use r::{BinaryOp as Bin, CompareOp as C, ExprKind as X, UnaryOp as Op};

impl Producer<'_> {
    // The native plan permits zero-extending a signed operand when the
    // operation is unsigned. Typed RTL makes both sign changes explicit.
    pub(super) fn resize(
        &mut self,
        mut src: Type,
        dst: Type,
        span: r::SpanId,
    ) -> Result<Vec<r::Step>> {
        let mut steps = vec![];
        if src.width != dst.width {
            let op = if src.width > dst.width {
                r::Conversion::Truncate
            } else if src.signed {
                r::Conversion::SignExtend
            } else {
                r::Conversion::ZeroExtend
            };
            src.width = dst.width;
            steps.push(r::Step {
                op,
                result: self.packed(src, &[], span)?,
            });
        }
        if src.signed != dst.signed {
            steps.push(r::Step {
                op: r::Conversion::Reinterpret,
                result: self.packed(dst, &[], span)?,
            });
        }
        Ok(steps)
    }

    pub(super) fn truth(&mut self, id: r::ExprId, span: r::SpanId) -> Result<r::ExprId> {
        if self.value_type(self.d.expr(id)?.ty)? == Type::BIT {
            return Ok(id);
        }
        let ty = self.packed(Type::BIT, &[], span)?;
        self.d.add_expr(ty, X::Unary(Op::RedOr, id), span)
    }

    fn array(&self, f: &Frame, node: &TypedExpr<'_>) -> Result<Option<(r::SignalId, r::TypeId)>> {
        if let E::Ident(name) = node.expr.kind {
            if let Some(&id) = f.signals.get(name) {
                if let r::Type::Array { element, .. } = self.d.ty(self.d.signal(id)?.ty)? {
                    return Ok(Some((id, *element)));
                }
            }
        }
        Ok(None)
    }

    // Only a single-element select can feed a later selection. A terminal
    // part-select spans multiple elements and uses a normalized vector.
    fn selected_type(&mut self, n: &TypedExpr<'_>, span: r::SpanId) -> Result<r::TypeId> {
        let dims = match &n.expr.kind {
            E::Select { select, .. } if matches!(select.kind, ast::SelectKind::Bit(_)) => {
                n.dimensions.as_slice()
            }
            _ => &[],
        };
        self.packed(n.operation, dims, span)
    }

    pub(super) fn expr(&mut self, f: &Frame, n: &TypedExpr<'_>) -> Result<r::ExprId> {
        // Emit in postorder without nesting the operation builder's stack
        // frame inside every enclosing expression. Selection bounds have
        // already been resolved. An array base is a declaration, not a read.
        let mut work = vec![(n, None)];
        let mut values = Vec::new();
        while let Some((node, mark)) = work.pop() {
            if let Some(start) = mark {
                let value = self.emit_node(f, node, &values[start..])?;
                values.truncate(start);
                values.push(value);
                continue;
            }
            work.push((node, Some(values.len())));
            if node.constant.is_some() {
                continue;
            }
            let operands = &node.operands;
            let inputs = match node.selection {
                Some(_) if self.array(f, &operands[0])?.is_some() => &operands[1..2],
                Some(Selection::Static { .. }) => &operands[..1],
                Some(Selection::Dynamic { .. }) => &operands[..2],
                None => &operands[..],
            };
            work.extend(inputs.iter().rev().map(|child| (child, None)));
        }
        Ok(values[0])
    }

    fn emit_node(&mut self, f: &Frame, n: &TypedExpr<'_>, args: &[r::ExprId]) -> Result<r::ExprId> {
        let span = self.span(&n.expr.span)?;
        if let Some(value) = &n.constant {
            let ty = self.packed(n.ty, &[], span)?;
            let c = self.d.add_constant(ty, &value.bits(), span)?;
            return self.d.add_expr(ty, X::Bits(c), span);
        }
        let a = &n.operands;
        let array = if matches!(n.expr.kind, E::Select { .. }) {
            self.array(f, &a[0])?
        } else {
            None
        };
        let raw = if let Some((array, element)) = array {
            self.d.add_expr(
                element,
                X::Element {
                    array,
                    index: args[0],
                },
                span,
            )?
        } else {
            match &n.expr.kind {
                E::Ident(name) => {
                    let sig = f.signal(name, &n.expr.span)?;
                    self.d
                        .add_expr(self.d.signal(sig)?.ty, X::Read(sig), span)?
                }
                E::SignCast { .. } => {
                    let result = self.packed(n.operation, &[], span)?;
                    self.d.convert(
                        args[0],
                        &[r::Step {
                            op: r::Conversion::Reinterpret,
                            result,
                        }],
                        span,
                    )?
                }
                E::Paren(_) => args[0],
                _ => {
                    let ty = self.selected_type(n, span)?;
                    let kind = self.operation(n, args, span)?;
                    self.d.add_expr(ty, kind, span)?
                }
            }
        };
        let mut src = self.value_type(self.d.expr(raw)?.ty)?;
        let mut steps = vec![];
        if src.signed && matches!(n.conversions.first(), Some(Conversion::ZeroExtend(_))) {
            src.signed = false;
            steps.push(r::Step {
                op: r::Conversion::Reinterpret,
                result: self.packed(src, &[], span)?,
            });
        }
        steps.extend(self.resize(src, n.ty, span)?);
        self.d.convert(raw, &steps, span)
    }

    fn operation(&mut self, n: &TypedExpr<'_>, args: &[r::ExprId], span: r::SpanId) -> Result<X> {
        Ok(match &n.expr.kind {
            E::Select { .. } => {
                let base = args[0];
                match n.selection {
                    Some(Selection::Static { lsb }) => X::Slice {
                        base,
                        offset: lsb,
                        width: n.operation.width,
                    },
                    Some(Selection::Dynamic {
                        range,
                        stride,
                        ascending,
                    }) => X::Select {
                        base,
                        index: args[1],
                        layout: r::Layout {
                            range: r::Range {
                                left: range.left,
                                right: range.right,
                            },
                            stride,
                            width: n.operation.width,
                            direction: if ascending {
                                r::Direction::Plus
                            } else {
                                r::Direction::Minus
                            },
                        },
                    },
                    None => return Err(error("E_INTERNAL", &n.expr.span, "missing selection")),
                }
            }
            E::Unary { op, .. } => X::Unary(
                match op.kind {
                    U::Plus => Op::Copy,
                    U::Minus => Op::Neg,
                    U::LogicalNot => Op::LogicalNot,
                    U::BitNot => Op::Not,
                    U::ReduceAnd => Op::RedAnd,
                    U::ReduceOr => Op::RedOr,
                    U::ReduceXor => Op::RedXor,
                    U::ReduceNand => Op::RedNand,
                    U::ReduceNor => Op::RedNor,
                    U::ReduceXnor => Op::RedXnor,
                },
                args[0],
            ),
            E::Binary { op, .. } => {
                let mut left = args[0];
                let mut right = args[1];
                if matches!(op.kind, B::LogicalAnd | B::LogicalOr) {
                    left = self.truth(left, span)?;
                    right = self.truth(right, span)?;
                }
                binary(op, left, right, n.operands[0].ty.signed)?
            }
            E::Ternary { .. } => {
                let test = args[0];
                X::Choose {
                    test: self.truth(test, span)?,
                    when_true: args[1],
                    when_false: args[2],
                }
            }
            E::Concat(_) => X::Concat(args.to_vec()),
            E::Replicate { .. } => X::Concat(vec![args[0]; n.repetitions() as usize]),
            _ => {
                return Err(error(
                    "E_INTERNAL",
                    &n.expr.span,
                    "unresolved native expression",
                ))
            }
        })
    }

    pub(super) fn destinations(
        &mut self,
        f: &Frame,
        n: &TypedExpr<'_>,
        out: &mut Vec<r::Destination>,
    ) -> Result<()> {
        let a = &n.operands;
        if matches!(n.expr.kind, E::Concat(_) | E::Paren(_)) {
            for child in a {
                self.destinations(f, child, out)?;
            }
            return Ok(());
        }
        if let Some(Selection::Dynamic {
            range,
            stride,
            ascending,
        }) = n.selection
        {
            if self.array(f, &a[0])?.is_none() {
                out.push(r::Destination::Indexed {
                    base: self.target(f, &a[0])?,
                    index: self.expr(f, &a[1])?,
                    layout: r::Layout {
                        range: r::Range {
                            left: range.left,
                            right: range.right,
                        },
                        stride,
                        width: n.operation.width,
                        direction: if ascending {
                            r::Direction::Plus
                        } else {
                            r::Direction::Minus
                        },
                    },
                });
                return Ok(());
            }
        }
        out.push(r::Destination::Fixed(self.target(f, n)?));
        Ok(())
    }

    pub(super) fn target(&mut self, f: &Frame, n: &TypedExpr<'_>) -> Result<r::LvalueId> {
        let span = self.span(&n.expr.span)?;
        let a = &n.operands;
        let (ty, kind) = match &n.expr.kind {
            E::Ident(name) => {
                let id = f.signal(name, &n.expr.span)?;
                (self.d.signal(id)?.ty, r::Target::Signal(id))
            }
            E::Paren(_) => return self.target(f, &a[0]),
            E::Concat(_) => (
                self.packed(n.ty, &[], span)?,
                r::Target::Concat(a.iter().map(|p| self.target(f, p)).collect::<Result<_>>()?),
            ),
            E::Select { .. } => {
                if let Some((array, element)) = self.array(f, &a[0])? {
                    (
                        element,
                        r::Target::Element {
                            array,
                            index: self.expr(f, &a[1])?,
                        },
                    )
                } else if let Some(Selection::Static { lsb }) = n.selection {
                    (
                        self.selected_type(n, span)?,
                        r::Target::Slice {
                            base: self.target(f, &a[0])?,
                            offset: lsb,
                            width: n.ty.width,
                        },
                    )
                } else {
                    return Err(error("E_UNSUPPORTED", &n.expr.span, "dynamic packed write"));
                }
            }
            _ => {
                return Err(error(
                    "E_UNSUPPORTED",
                    &n.expr.span,
                    "unsupported assignment target",
                ))
            }
        };
        self.d.add_lvalue(ty, kind, span)
    }
}

fn binary(op: &ast::Spanned<B>, a: r::ExprId, b: r::ExprId, signed: bool) -> Result<X> {
    let op = match op.kind {
        B::Add => Bin::Add,
        B::Sub => Bin::Sub,
        B::Mul => Bin::Mul,
        B::BitAnd | B::LogicalAnd => Bin::And,
        B::BitOr | B::LogicalOr => Bin::Or,
        B::BitXor => Bin::Xor,
        B::BitXnor => Bin::Xnor,
        B::Shl | B::ArithmeticShl => Bin::Shl,
        B::ArithmeticShr if signed => Bin::ShrArith,
        B::Shr | B::ArithmeticShr => Bin::ShrLogical,
        B::Eq => return Ok(X::Compare(C::Eq, a, b)),
        B::Ne => return Ok(X::Compare(C::Ne, a, b)),
        B::Lt => return Ok(X::Compare(C::Lt, a, b)),
        B::Gt => return Ok(X::Compare(C::Gt, a, b)),
        B::Le => return Ok(X::Compare(C::Le, a, b)),
        B::Ge => return Ok(X::Compare(C::Ge, a, b)),
        B::Div | B::Pow => {
            return Err(error("E_INTERNAL", &op.span, "unfolded constant operation"))
        }
    };
    Ok(X::Binary(op, a, b))
}
