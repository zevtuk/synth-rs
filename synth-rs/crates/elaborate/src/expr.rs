use crate::{
    lower::{Env, Lower, Value},
    Conversion, ElaborateError as Error, Result, Selection, Type, TypedExpr,
};
use ir::{
    BinaryOp as Binary, CellKind as Cell, CompareOp as Compare, ExtendKind, UnaryOp as Unary,
};
use sv_frontend::{
    ast::{BinaryOp as B, ExprKind as E, UnaryOp as U},
    SourceSpan,
};

impl Lower {
    pub fn constant(&mut self, bits: String, ty: Type, s: &SourceSpan) -> Result<Value> {
        self.emit(ty, s, |y| Cell::Const { bits, y })
    }

    pub fn truth(&mut self, v: Value, s: &SourceSpan) -> Result<Value> {
        if v.ty == Type::BIT {
            return Ok(v);
        }
        self.emit(Type::BIT, s, |y| Cell::Unary {
            op: Unary::RedOr,
            a: v.id,
            y,
        })
    }

    pub fn mux(&mut self, sel: Value, t: Value, f: Value, s: &SourceSpan) -> Result<Value> {
        self.emit(t.ty, s, |y| Cell::Mux {
            sel: sel.id,
            t: t.id,
            f: f.id,
            y,
        })
    }

    pub fn slice(&mut self, v: Value, lsb: u32, width: u32, s: &SourceSpan) -> Result<Value> {
        self.emit(
            Type {
                width,
                signed: false,
            },
            s,
            |y| Cell::Slice {
                a: v.id,
                lsb,
                width,
                y,
            },
        )
    }

    pub fn convert(&mut self, v: Value, step: Conversion, s: &SourceSpan) -> Result<Value> {
        let a = v.id;
        match step {
            Conversion::Truncate(width) => self.slice(v, 0, width, s),
            Conversion::ZeroExtend(width) | Conversion::SignExtend(width) => {
                let signed = matches!(step, Conversion::SignExtend(_));
                let kind = if signed {
                    ExtendKind::Sign
                } else {
                    ExtendKind::Zero
                };
                self.emit(Type { width, signed }, s, |y| Cell::Extend { kind, a, y })
            }
            Conversion::Reinterpret(signed) => {
                // IR copy preserves signedness. Bitwise OR permits an explicit
                // result sign while retaining every bit of the input.
                self.emit(Type { signed, ..v.ty }, s, |y| Cell::Binary {
                    op: Binary::Or,
                    a,
                    b: a,
                    y,
                })
            }
            Conversion::FillOnes(width) => self.constant(
                "1".repeat(width as usize),
                Type {
                    width,
                    signed: false,
                },
                s,
            ),
        }
    }

    pub fn expression(&mut self, node: &TypedExpr<'_>, env: &Env) -> Result<Value> {
        let s = &node.expr.span;
        if let Some(c) = &node.constant {
            return self.constant(c.bits(), node.ty, s);
        }
        if let Some(id) = self.split_id(node.expr) {
            self.reads_external = true;
            return self.read_lanes(id, node);
        }
        let args = &node.operands;
        let ty = node.operation;
        let mut value = match &node.expr.kind {
            E::Ident(name) => {
                let v = self
                    .signals
                    .get(*name)
                    .ok_or_else(|| Error::at("E_INTERNAL", s, "missing resolved signal"))?;
                match env.get(&v.id) {
                    Some(None) => {
                        return Err(Error::at(
                            "E_LATCH",
                            s,
                            format!("{name} read before assignment on every path"),
                        ))
                    }
                    Some(Some(current)) => *current,
                    None => {
                        self.reads_external = true;
                        *v
                    }
                }
            }
            E::Literal(_) | E::Clog2(_) => {
                return Err(Error::at("E_INTERNAL", s, "unresolved literal"))
            }
            E::SignCast { signed, .. } => {
                let arg = self.expression(&args[0], env)?;
                self.convert(arg, Conversion::Reinterpret(*signed), s)?
            }
            E::Paren(_) => self.expression(&args[0], env)?,
            E::Unary { op, .. } => {
                let a = self.expression(&args[0], env)?.id;
                let op = match op.kind {
                    U::Plus => Unary::Copy,
                    U::Minus => Unary::Neg,
                    U::BitNot => Unary::Not,
                    U::LogicalNot => Unary::LogicalNot,
                    U::ReduceAnd => Unary::RedAnd,
                    U::ReduceOr => Unary::RedOr,
                    U::ReduceXor => Unary::RedXor,
                    U::ReduceNand => Unary::RedNand,
                    U::ReduceNor => Unary::RedNor,
                    U::ReduceXnor => Unary::RedXnor,
                };
                self.emit(ty, s, |y| Cell::Unary { op, a, y })?
            }
            E::Binary { op, .. } => {
                let a = self.expression(&args[0], env)?;
                let b = self.expression(&args[1], env)?;
                self.binary(op.kind, a, b, ty, s)?
            }
            E::Ternary { .. } => {
                let cond = self.expression(&args[0], env)?;
                let sel = self.truth(cond, s)?;
                let t = self.expression(&args[1], env)?;
                let f = self.expression(&args[2], env)?;
                self.mux(sel, t, f, s)?
            }
            E::Replicate { .. } => {
                let part = self.expression(&args[0], env)?;
                let parts = vec![part.id; node.repetitions() as usize];
                self.emit(ty, s, |y| Cell::Concat { parts, y })?
            }
            E::Concat(_) => {
                let parts = args
                    .iter()
                    .map(|part| self.expression(part, env).map(|v| v.id))
                    .collect::<Result<_>>()?;
                self.emit(ty, s, |y| Cell::Concat { parts, y })?
            }
            E::Select { .. } => {
                let input = self.expression(&args[0], env)?;
                self.select_value(input, node, env)?
            }
        };
        for &step in &node.conversions {
            value = self.convert(value, step, s)?;
        }
        Ok(value)
    }

    fn select_value(&mut self, input: Value, node: &TypedExpr<'_>, env: &Env) -> Result<Value> {
        let args = &node.operands;
        let s = &node.expr.span;
        let ty = node.operation;
        match node
            .selection
            .ok_or_else(|| Error::at("E_INTERNAL", s, "unresolved select"))?
        {
            Selection::Static { lsb } => self.slice(input, lsb, ty.width, s),
            Selection::Dynamic {
                range,
                stride,
                ascending,
            } => {
                let index = self.expression(&args[1], env)?;
                let count = ty.width / stride;
                let low = range.left.min(range.right);
                let high = range.left.max(range.right);
                // Reject any possible out-of-range access: SV would
                // produce X, which the two-state IR cannot represent.
                let bad = || {
                    Error::at(
                        "E_WIDTH",
                        s,
                        "dynamic select may read outside the declared range",
                    )
                };
                let (min, max) = index_bounds(&args[1]).ok_or_else(bad)?;
                let delta = i128::from(count - 1);
                let (first, last) = if ascending {
                    (min, max + delta)
                } else {
                    (min - delta, max)
                };
                if first < i128::from(low) || last > i128::from(high) {
                    return Err(bad());
                }
                // Map the least significant selected element to a bit
                // offset from the declaration's right bound.
                let descending = range.left >= range.right;
                let adjust = if ascending == descending { 0 } else { delta };
                let origin = i128::from(range.right) + if descending { adjust } else { -adjust };
                let amount = self.offset(index, origin, descending, stride, s)?;
                let shifted = self.binary(B::Shr, input, amount, input.ty, s)?;
                self.slice(shifted, 0, ty.width, s)
            }
        }
    }

    fn offset(
        &mut self,
        index: Value,
        origin: i128,
        descending: bool,
        stride: u32,
        s: &SourceSpan,
    ) -> Result<Value> {
        if origin == 0 && descending && stride == 1 && !index.ty.signed {
            return Ok(index);
        }
        // All valid offsets fit in 16 bits under MAX_WIDTH. Use 32-bit
        // modular arithmetic for negative bounds and signed indices.
        let ty = Type {
            width: 32,
            signed: false,
        };
        let index = match index.ty.width.cmp(&32) {
            std::cmp::Ordering::Greater => self.convert(index, Conversion::Truncate(32), s)?,
            std::cmp::Ordering::Equal => index,
            std::cmp::Ordering::Less => {
                let step = if index.ty.signed {
                    Conversion::SignExtend(32)
                } else {
                    Conversion::ZeroExtend(32)
                };
                self.convert(index, step, s)?
            }
        };
        let start = self.constant(format!("{:032b}", origin as u32), ty, s)?;
        let (a, b) = if descending {
            (index, start)
        } else {
            (start, index)
        };
        let offset = self.binary(B::Sub, a, b, ty, s)?;
        if stride == 1 {
            return Ok(offset);
        }
        let factor = self.constant(format!("{stride:032b}"), ty, s)?;
        self.binary(B::Mul, offset, factor, ty, s)
    }

    pub fn binary(
        &mut self,
        op: B,
        mut lhs: Value,
        mut rhs: Value,
        ty: Type,
        s: &SourceSpan,
    ) -> Result<Value> {
        if matches!(op, B::LogicalAnd | B::LogicalOr) {
            lhs = self.truth(lhs, s)?;
            rhs = self.truth(rhs, s)?;
        }
        let (a, b) = (lhs.id, rhs.id);
        let op = match op {
            B::Add => Binary::Add,
            B::Sub => Binary::Sub,
            B::Mul => Binary::Mul,
            B::BitAnd | B::LogicalAnd => Binary::And,
            B::BitOr | B::LogicalOr => Binary::Or,
            B::BitXor => Binary::Xor,
            B::BitXnor => Binary::Xnor,
            B::Shl | B::ArithmeticShl => Binary::Shl,
            B::ArithmeticShr if lhs.ty.signed => Binary::ShrArith,
            B::ArithmeticShr | B::Shr => Binary::ShrLogical,
            _ => {
                let op = match op {
                    B::Eq => Compare::Eq,
                    B::Ne => Compare::Ne,
                    B::Lt => Compare::Lt,
                    B::Le => Compare::Le,
                    B::Gt => Compare::Gt,
                    B::Ge => Compare::Ge,
                    _ => return Err(Error::at("E_INTERNAL", s, "unknown binary operator")),
                };
                return self.emit(Type::BIT, s, |y| Cell::Compare { op, a, b, y });
            }
        };
        self.emit(ty, s, |y| Cell::Binary { op, a, b, y })
    }
}

// Prove a conservative range for a dynamic index, including expressions
// such as i + 3 in a descending indexed part-select. If an operation can
// wrap or change sign, fall back to the full result domain.
fn index_bounds(node: &TypedExpr<'_>) -> Option<(i128, i128)> {
    use num_traits::ToPrimitive;
    if node.ty.width > 64 || node.operation.width > 64 {
        return None;
    }
    if let Some(c) = &node.constant {
        let n = c.integer().to_i128()?;
        return Some((n, n));
    }
    let domain = |ty: Type| {
        let size = 1i128 << ty.width;
        if ty.signed {
            (-size / 2, size / 2 - 1)
        } else {
            (0, size - 1)
        }
    };
    let full = domain(node.ty);
    let op = domain(node.operation);
    let narrower = match &node.expr.kind {
        E::Paren(_) => index_bounds(&node.operands[0])?,
        E::Binary { op, .. } if matches!(op.kind, B::Add | B::Sub) => {
            let (l, h) = index_bounds(&node.operands[0])?;
            let (a, b) = index_bounds(&node.operands[1])?;
            if op.kind == B::Add {
                (l + a, h + b)
            } else {
                (l - b, h - a)
            }
        }
        _ => op,
    };
    if narrower.0 >= op.0.max(full.0) && narrower.1 <= op.1.min(full.1) {
        Some(narrower)
    } else {
        Some(full)
    }
}
