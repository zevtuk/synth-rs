//! First determine intrinsic types bottom-up, then propagate operation
//! contexts top-down. Assignment signedness applies only after evaluation.
use crate::{Constant, ElaborateError as Error, Result, Scope, MAX_WIDTH};
use num_bigint::BigUint;
use num_traits::{ToPrimitive, Zero};
use sv_frontend::{
    ast::{BinaryOp as B, Expr, ExprKind as E, SelectKind, UnaryOp as U},
    Base, SourceSpan,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Type {
    pub width: u32,
    pub signed: bool,
}

impl Type {
    pub const BIT: Self = Self {
        width: 1,
        signed: false,
    };
    pub const INT: Self = Self {
        width: 32,
        signed: true,
    };
    pub(crate) fn checked(self, span: &SourceSpan) -> Result<Self> {
        if self.width == 0 {
            Err(Error::at("E_WIDTH", span, "width must be positive"))
        } else if self.width > MAX_WIDTH {
            Err(limit(span))
        } else {
            Ok(self)
        }
    }
    pub(crate) fn common(self, other: Self) -> Self {
        Self {
            width: self.width.max(other.width),
            signed: self.signed && other.signed,
        }
    }
}

pub(crate) fn limit(span: &SourceSpan) -> Error {
    Error::at(
        "E_LIMIT",
        span,
        format!("packed width exceeds {MAX_WIDTH} bits"),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PackedRange {
    pub left: i64,
    pub right: i64,
}
impl PackedRange {
    pub(crate) fn size(self, span: &SourceSpan) -> Result<u32> {
        let delta = self.left.abs_diff(self.right);
        if delta >= MAX_WIDTH.into() {
            return Err(limit(span));
        }
        Ok(delta as u32 + 1)
    }
    fn position(self, index: i64, span: &SourceSpan) -> Result<u32> {
        if !(self.left.min(self.right)..=self.left.max(self.right)).contains(&index) {
            return Err(Error::at(
                "E_WIDTH",
                span,
                format!("index {index} outside [{}:{}]", self.left, self.right),
            ));
        }
        Ok(index.abs_diff(self.right) as u32)
    }
}

/// Conversion steps are ordered. Truncation keeps the low bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conversion {
    ZeroExtend(u32),
    SignExtend(u32),
    Truncate(u32),
    Reinterpret(bool),
    FillOnes(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selection {
    Static {
        lsb: u32,
    },
    /// Operand 1 supplies the base index. Stride is measured in bits.
    Dynamic {
        range: PackedRange,
        stride: u32,
        ascending: bool,
    },
}

/// Operands are in syntax order. A selection stores value, index and
/// (for part selects) the right bound or width. Constants include conversions.
#[derive(Debug, Clone)]
pub struct TypedExpr<'a> {
    pub expr: &'a Expr<'a>,
    pub natural: Type,
    pub operation: Type,
    pub ty: Type,
    pub conversions: Vec<Conversion>,
    pub constant: Option<Constant>,
    pub operands: Vec<TypedExpr<'a>>,
    pub selection: Option<Selection>,
    pub(crate) dimensions: Vec<PackedRange>,
    indefinite: bool,
}

fn predicate(op: U) -> bool {
    !matches!(op, U::Plus | U::Minus | U::BitNot)
}
fn comparison(op: B) -> bool {
    matches!(op, B::Eq | B::Ne | B::Lt | B::Le | B::Gt | B::Ge)
}
fn logical(op: B) -> bool {
    matches!(op, B::LogicalAnd | B::LogicalOr)
}
fn self_determined_rhs(op: B) -> bool {
    matches!(
        op,
        B::Pow | B::Shl | B::Shr | B::ArithmeticShl | B::ArithmeticShr
    )
}

impl Scope {
    /// Supply a destination type for assignment context or None for a
    /// self-determined expression. No IR cells are emitted.
    pub fn analyze<'a>(
        &self,
        expr: &'a Expr<'a>,
        destination: Option<Type>,
    ) -> Result<TypedExpr<'a>> {
        if let Some(t) = destination {
            t.checked(&expr.span)?;
        }
        let mut tree = self.infer(expr)?;
        tree.resolve(destination, true)?;
        Ok(tree)
    }

    /// Type the two sides together so the destination width flows into the
    /// RHS before arithmetic is evaluated. Driver legality belongs to lowering.
    pub fn analyze_assignment<'a>(
        &self,
        lhs: &'a Expr<'a>,
        rhs: &'a Expr<'a>,
    ) -> Result<(TypedExpr<'a>, TypedExpr<'a>)> {
        let target = self.analyze(lhs, None)?;
        let value = self.analyze(rhs, Some(target.ty))?;
        Ok((target, value))
    }

    pub fn eval(&self, expr: &Expr<'_>) -> Result<Constant> {
        self.analyze(expr, None)?.require_constant()
    }

    fn replication_count(&self, count: &Expr<'_>) -> Result<u32> {
        let times = self.eval(count)?.integer();
        if times < 0.into() {
            return Err(Error::at(
                "E_WIDTH",
                &count.span,
                "replication count cannot be negative",
            ));
        }
        times.to_u32().ok_or_else(|| limit(&count.span))
    }

    fn infer_select<'a>(
        &self,
        input: TypedExpr<'a>,
        select: &'a sv_frontend::ast::Spanned<SelectKind<'a>>,
        dimensions: &mut Vec<PackedRange>,
        operands: &mut Vec<TypedExpr<'a>>,
        selection: &mut Option<Selection>,
    ) -> Result<Type> {
        let Some((&range, rest)) = input.dimensions.split_first() else {
            return Err(Error::at(
                "E_WIDTH",
                &select.span,
                "select requires a packed dimension",
            ));
        };
        let count = range.size(&select.span)?;
        let stride = input.ty.width / count;
        *dimensions = rest.to_vec();
        operands.push(input);
        let (first, second, ascending) = match &select.kind {
            SelectKind::Bit(index) => (index, None, Some(true)),
            SelectKind::Part { left, right } => (left, Some(right), None),
            SelectKind::Indexed {
                base,
                ascending,
                width,
            } => (base, Some(width), Some(*ascending)),
        };
        operands.push(self.analyze(first, None)?);
        let base = operands[1].index()?;
        let second = if let Some(arg) = second {
            let arg = self.analyze(arg, None)?;
            let n = arg.index()?.ok_or_else(|| {
                Error::at(
                    "E_WIDTH",
                    &arg.expr.span,
                    "select bound or width must be constant",
                )
            })?;
            operands.push(arg);
            Some(n)
        } else {
            None
        };
        let (len, offset) = select_range(range, base, second, ascending, &select.span)?;
        *selection = Some(match offset {
            Some(index) => Selection::Static {
                lsb: index * stride,
            },
            None => Selection::Dynamic {
                range,
                stride,
                ascending: ascending.unwrap_or(true),
            },
        });
        Ok(Type {
            width: len * stride,
            signed: false,
        })
    }

    pub(crate) fn infer<'a>(&self, expr: &'a Expr<'a>) -> Result<TypedExpr<'a>> {
        self.infer_node(expr, false)
    }

    fn concat_type<'a>(
        &self,
        items: &'a [Expr<'a>],
        operands: &mut Vec<TypedExpr<'a>>,
        span: &SourceSpan,
    ) -> Result<Type> {
        let mut width = 0u32;
        for item in items {
            if let E::Replicate { count, body } = &item.kind {
                if self.replication_count(count)? == 0 {
                    // Type-check even an empty contribution. Never create a zero-width IR value.
                    self.analyze(body, None)?;
                    continue;
                }
            }
            let part = self.infer(item)?;
            if part.indefinite {
                return Err(Error::at(
                    "E_WIDTH",
                    &item.span,
                    "concatenation operand needs a definite width",
                ));
            }
            width = width
                .checked_add(part.natural.width)
                .ok_or_else(|| limit(span))?;
            if width > MAX_WIDTH {
                return Err(limit(span));
            }
            operands.push(part);
        }
        Type {
            width,
            signed: false,
        }
        .checked(span)
    }

    fn infer_node<'a>(&self, expr: &'a Expr<'a>, array_base: bool) -> Result<TypedExpr<'a>> {
        let mut operands = vec![];
        let mut constant = None;
        let mut dimensions = Vec::new();
        let mut selection = None;
        let natural = match &expr.kind {
            E::SignCast { signed, operand } => {
                // A cast is a sizing boundary. The outer assignment cannot
                // supply a carry bit to the arithmetic inside the call.
                let arg = self.analyze(operand, None)?;
                let width = arg.ty.width;
                operands.push(arg);
                Type {
                    width,
                    signed: *signed,
                }
            }
            E::Clog2(arg) => {
                // SV interprets the self-determined argument as unsigned.
                let n = self.eval(arg)?.raw;
                let bits = if n.is_zero() { 0 } else { (n - 1u8).bits() };
                constant = Some(Constant::new(bits.into(), Type::INT));
                Type::INT
            }
            E::Literal(l) => {
                let value = Constant::literal(*l, &expr.span)?;
                let ty = value.ty();
                constant = Some(value);
                ty
            }
            E::Ident(name) => {
                let symbol = self.lookup(name).ok_or_else(|| {
                    Error::at(
                        "E_UNDRIVEN",
                        &expr.span,
                        format!("undeclared identifier {name}"),
                    )
                })?;
                if symbol.array && !array_base {
                    return Err(Error::at(
                        "E_UNSUPPORTED",
                        &expr.span,
                        "wire array requires an element index",
                    ));
                }
                dimensions = symbol.dimensions.clone();
                constant = symbol.value.clone();
                symbol.ty.ok_or_else(|| {
                    Error::at(
                        "E_PARAM",
                        &expr.span,
                        format!("{name} has no value in this scope"),
                    )
                })?
            }
            E::Paren(inner) | E::Unary { operand: inner, .. } => {
                operands.push(self.infer(inner)?);
                if matches!(&expr.kind,E::Unary{op,..} if predicate(op.kind)) {
                    Type::BIT
                } else {
                    operands[0].natural
                }
            }
            E::Binary { op, lhs, rhs } => {
                operands.push(self.infer(lhs)?);
                operands.push(self.infer(rhs)?);
                if comparison(op.kind) || logical(op.kind) {
                    Type::BIT
                } else if self_determined_rhs(op.kind) {
                    operands[0].natural
                } else {
                    operands[0].natural.common(operands[1].natural)
                }
            }
            E::Ternary {
                condition,
                then_expr,
                else_expr,
            } => {
                operands.push(self.infer(condition)?);
                operands.push(self.infer(then_expr)?);
                operands.push(self.infer(else_expr)?);
                operands[1].natural.common(operands[2].natural)
            }
            E::Replicate { count, body } => {
                let times = self.replication_count(count)?;
                operands.push(self.infer(body)?);
                repeated_type(times, operands[0].natural.width, &expr.span)?
            }
            E::Concat(items) => self.concat_type(items, &mut operands, &expr.span)?,
            E::Select { value, select } => {
                let input = if matches!(value.kind,E::Ident(n) if self.lookup(n).is_some_and(|s|s.array))
                {
                    if !matches!(&select.kind, SelectKind::Bit(_)) {
                        return Err(Error::at(
                            "E_UNSUPPORTED",
                            &select.span,
                            "wire array requires an element index",
                        ));
                    }
                    self.infer_node(value, true)?
                } else {
                    self.analyze(value, None)?
                };
                self.infer_select(
                    input,
                    select,
                    &mut dimensions,
                    &mut operands,
                    &mut selection,
                )?
            }
        };
        // Unsized integers cannot supply the width of a concatenation
        // operand. Predicates and self-determined shift counts are exceptions.
        let indefinite = match &expr.kind {
            E::Literal(l) => l.size.is_none() && l.base != Base::Unbased,
            E::Paren(_) => operands[0].indefinite,
            E::Unary { op, .. } => !predicate(op.kind) && operands[0].indefinite,
            E::Binary { op, .. } => {
                !comparison(op.kind)
                    && !logical(op.kind)
                    && (operands[0].indefinite
                        || (!self_determined_rhs(op.kind) && operands[1].indefinite))
            }
            E::Ternary { .. } => operands[1].indefinite || operands[2].indefinite,
            _ => false,
        };
        Ok(TypedExpr {
            indefinite,
            expr,
            natural,
            ty: natural,
            operation: natural,
            constant,
            operands,
            selection,
            dimensions,
            conversions: vec![],
        })
    }
}

fn repeated_type(times: u32, part: u32, span: &SourceSpan) -> Result<Type> {
    let width = times.checked_mul(part).ok_or_else(|| limit(span))?;
    Type {
        width,
        signed: false,
    }
    .checked(span)
}

// Return a count of elements and an optional offset from the right bound.
fn select_range(
    range: PackedRange,
    base: Option<i64>,
    second: Option<i64>,
    ascending: Option<bool>,
    span: &SourceSpan,
) -> Result<(u32, Option<u32>)> {
    let bad = || Error::at("E_WIDTH", span, "invalid select width, direction or bound");
    let Some(up) = ascending else {
        let left = range.position(base.ok_or_else(bad)?, span)?;
        let right = range.position(second.ok_or_else(bad)?, span)?;
        return Ok((left.checked_sub(right).ok_or_else(bad)? + 1, Some(right)));
    };
    let len = u32::try_from(second.unwrap_or(1)).map_err(|_| bad())?;
    if len == 0 || len > range.size(span)? {
        return Err(bad());
    }
    let Some(start) = base else {
        return Ok((len, None));
    };
    let delta = i64::from(len - 1);
    let end = start
        .checked_add(if up { delta } else { -delta })
        .ok_or_else(bad)?;
    Ok((
        len,
        Some(range.position(start, span)?.min(range.position(end, span)?)),
    ))
}

impl TypedExpr<'_> {
    // Only the body is a data operand. Its self-determined width divides
    // the checked natural width exactly, before any destination conversion.
    pub(crate) fn repetitions(&self) -> u32 {
        self.natural.width / self.operands[0].natural.width
    }

    pub(crate) fn require_constant(self) -> Result<Constant> {
        self.constant
            .ok_or_else(|| Error::at("E_PARAM", &self.expr.span, "expected a constant expression"))
    }
    fn index(&self) -> Result<Option<i64>> {
        self.constant
            .as_ref()
            .map(|v| {
                v.integer().to_i64().ok_or_else(|| {
                    Error::at(
                        "E_LIMIT",
                        &self.expr.span,
                        "index exceeds signed 64-bit range",
                    )
                })
            })
            .transpose()
    }

    pub(crate) fn resolve(&mut self, context: Option<Type>, assignment: bool) -> Result<()> {
        let target = context.unwrap_or(self.natural);
        let common = Type {
            width: self.natural.width.max(target.width),
            signed: self.natural.signed && (assignment || target.signed),
        };
        let children = &mut self.operands;
        match &self.expr.kind {
            E::Ident(_) | E::Literal(_) | E::Clog2(_) | E::SignCast { .. } | E::Select { .. } => {}
            E::Paren(_) | E::Unary { .. } => {
                if matches!(&self.expr.kind,E::Unary{op,..} if predicate(op.kind)) {
                    children[0].resolve(None, false)?;
                } else {
                    self.operation = common;
                    children[0].resolve(Some(common), false)?;
                }
            }
            E::Binary { op, .. } => {
                if logical(op.kind) {
                    children[0].resolve(None, false)?;
                    children[1].resolve(None, false)?;
                } else if comparison(op.kind) {
                    let ty = children[0].natural.common(children[1].natural);
                    for c in children.iter_mut() {
                        c.resolve(Some(ty), false)?;
                    }
                } else {
                    self.operation = common;
                    children[0].resolve(Some(common), false)?;
                    if op.kind == B::Pow {
                        children[1].resolve(None, false)?;
                    } else if self_determined_rhs(op.kind) {
                        children[1].resolve(None, false)?;
                        let amount = Type {
                            signed: false,
                            ..children[1].ty
                        };
                        children[1].convert(amount, false);
                    } else {
                        children[1].resolve(Some(common), false)?;
                    }
                }
            }
            E::Ternary { .. } => {
                self.operation = common;
                children[0].resolve(None, false)?;
                children[1].resolve(Some(common), false)?;
                children[2].resolve(Some(common), false)?;
            }
            E::Concat(_) | E::Replicate { .. } => {
                for c in children.iter_mut() {
                    c.resolve(None, false)?;
                }
            }
        }
        self.ty = self.operation;
        self.constant = match &self.expr.kind {
            E::Binary { op, .. } if matches!(op.kind, B::Div | B::Pow) => {
                let operand = |i: usize| {
                    children[i].constant.as_ref().ok_or_else(|| {
                        Error::at(
                            "E_UNSUPPORTED",
                            &op.span,
                            "division and power require constant operands",
                        )
                    })
                };
                Some(operand(0)?.arithmetic(op.kind, operand(1)?, self.operation, &op.span)?)
            }
            _ => self.fold(),
        };
        self.convert(target, assignment);
        Ok(())
    }

    fn convert(&mut self, target: Type, assignment: bool) {
        let mut ty = self.ty;
        let extend_signed = ty.signed && (assignment || target.signed);
        let fill = matches!(self.expr.kind,E::Literal(l) if l.base==Base::Unbased && l.digits=="1")
            && target.width > ty.width;
        if target.width != ty.width {
            self.conversions.push(if target.width < ty.width {
                Conversion::Truncate(target.width)
            } else if fill {
                Conversion::FillOnes(target.width)
            } else if extend_signed {
                Conversion::SignExtend(target.width)
            } else {
                Conversion::ZeroExtend(target.width)
            });
            ty.signed = target.width > ty.width && extend_signed;
        }
        if ty.signed != target.signed {
            self.conversions
                .push(Conversion::Reinterpret(target.signed));
        }
        if self.ty != target {
            self.constant = self.constant.as_ref().map(|v| {
                if fill {
                    Constant::new((BigUint::from(1u8) << target.width) - 1u8, target)
                } else {
                    v.resized(target, extend_signed)
                }
            });
        }
        self.ty = target;
    }

    fn fold(&mut self) -> Option<Constant> {
        let get = |i: usize| self.operands[i].constant.as_ref();
        let ty = self.operation;
        match &self.expr.kind {
            E::Ident(_) | E::Literal(_) | E::Clog2(_) => self.constant.take(),
            E::Paren(_) => get(0).cloned(),
            E::SignCast { .. } => Some(get(0)?.resized(ty, false)),
            E::Unary { op, .. } => Some(get(0)?.unary(op.kind, ty)),
            E::Binary { op, .. } => Some(get(0)?.binary(op.kind, get(1)?, ty)),
            E::Ternary { .. } => {
                let (cond, t, f) = (get(0)?, get(1)?, get(2)?);
                Some(if cond.truth() { t } else { f }.clone())
            }
            E::Replicate { .. } => {
                let part = get(0)?;
                // Double the block at each step to avoid quadratic shifts.
                let mut raw = BigUint::zero();
                let mut block = part.raw.clone();
                let mut width = part.ty.width;
                let mut n = self.repetitions();
                while n > 0 {
                    if n & 1 != 0 {
                        raw = (raw << width) | &block;
                    }
                    n >>= 1;
                    if n > 0 {
                        block |= &block << width;
                        width *= 2;
                    }
                }
                Some(Constant::new(raw, ty))
            }
            E::Concat(_) => {
                let mut raw = BigUint::zero();
                for operand in &self.operands {
                    let part = operand.constant.as_ref()?;
                    raw = (raw << part.ty.width) | &part.raw;
                }
                Some(Constant::new(raw, ty))
            }
            E::Select { .. } => {
                let Selection::Static { lsb } = self.selection? else {
                    return None;
                };
                Some(Constant::new(&get(0)?.raw >> lsb, ty))
            }
        }
    }
}
