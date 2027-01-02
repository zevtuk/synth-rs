//! Checked construction in dependency order. Every operand already exists,
//! so inserting a node cannot introduce a cycle.
use crate::{
    error, insert, BinaryOp, CompareOp, ConstantId, Design, ExprId, InstanceId, Layout, Packed,
    Result, SignalId, SourceSpan, SpanId, Type, TypeId, UnaryOp,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conversion {
    ZeroExtend,
    SignExtend,
    Truncate,
    Reinterpret,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub op: Conversion,
    pub result: TypeId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expr {
    pub ty: TypeId,
    pub kind: ExprKind,
    /// Constant-only graphs may be used by any instance.
    pub owner: Option<InstanceId>,
    pub span: SpanId,
    // A conservative, environment-independent index interval. Never a cached read.
    pub(crate) bounds: Option<(i128, i128)>,
}

impl Expr {
    /// Conservative inclusive bounds after sizing. No control-flow assumptions.
    pub fn index_interval(&self) -> Option<(i128, i128)> {
        self.bounds
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExprKind {
    Bits(ConstantId),
    Read(SignalId),
    Convert(Step, ExprId),
    Unary(UnaryOp, ExprId),
    Binary(BinaryOp, ExprId, ExprId),
    Compare(CompareOp, ExprId, ExprId),
    Choose {
        test: ExprId,
        when_true: ExprId,
        when_false: ExprId,
    },
    Concat(Vec<ExprId>),
    Slice {
        base: ExprId,
        offset: u32,
        width: u32,
    },
    Select {
        base: ExprId,
        index: ExprId,
        layout: Layout,
    },
    Element {
        array: SignalId,
        index: ExprId,
    },
}

impl Packed {
    pub(crate) fn expect_value(&self, width: u32, signed: bool, s: &SourceSpan) -> Result<()> {
        if self.width() != width {
            return Err(error(
                "E_WIDTH",
                format!("expected {width} bits, got {}", self.width()),
                Some(s),
            ));
        }
        if self.signed != signed {
            return Err(error(
                "E_SIGN",
                format!("expected signed={signed}, got signed={}", self.signed),
                Some(s),
            ));
        }
        Ok(())
    }

    pub(crate) fn matches_value(&self, other: &Self, s: &SourceSpan) -> Result<()> {
        self.expect_value(other.width(), other.signed, s)
    }

    pub(crate) fn check_slice(
        &self,
        base: &Self,
        offset: u32,
        width: u32,
        s: &SourceSpan,
    ) -> Result<()> {
        self.expect_value(width, false, s)?;
        if offset
            .checked_add(width)
            .is_none_or(|end| end > base.width())
        {
            return Err(error("E_WIDTH", "slice exceeds packed value", Some(s)));
        }
        Ok(())
    }

    pub(crate) fn check_concat(
        &self,
        widths: impl Iterator<Item = Result<u32>>,
        s: &SourceSpan,
    ) -> Result<()> {
        let mut total = 0u32;
        for width in widths {
            total = total
                .checked_add(width?)
                .ok_or_else(|| error("E_WIDTH", "concatenation width overflow", Some(s)))?;
        }
        // Every packed result has positive width, excluding empty lists.
        self.expect_value(total, false, s)
    }
}

impl Design {
    pub fn expr(&self, id: ExprId) -> Result<&Expr> {
        self.get(&self.expressions, id.0, "expression")
    }

    pub(crate) fn value_type(&self, id: ExprId) -> Result<&Packed> {
        let e = self.expr(id)?;
        self.ty(e.ty)?.packed(self.span(e.span)?)
    }

    pub(crate) fn check_element(
        &self,
        array: SignalId,
        index: ExprId,
        ty: TypeId,
        s: &SourceSpan,
    ) -> Result<()> {
        let Type::Array {
            element, bounds, ..
        } = self.ty(self.signal(array)?.ty)?
        else {
            return Err(error(
                "E_WIDTH",
                "element access requires an unpacked array",
                Some(s),
            ));
        };
        if *element != ty {
            return Err(error(
                "E_WIDTH",
                "element must retain its declared type",
                Some(s),
            ));
        }
        self.check_index(index, *bounds, 0, s)
    }

    pub(crate) fn check_step(&self, from: TypeId, step: Step, s: &SourceSpan) -> Result<()> {
        let a = self.ty(from)?.packed(s)?;
        let b = self.ty(step.result)?.packed(s)?;
        use Conversion::*;
        let valid_width = match step.op {
            ZeroExtend | SignExtend => b.width() > a.width(),
            Truncate => b.width() < a.width(),
            Reinterpret => b.width() == a.width(),
        };
        if !valid_width {
            return Err(error(
                "E_WIDTH",
                format!(
                    "invalid {:?} from {} to {} bits",
                    step.op,
                    a.width(),
                    b.width()
                ),
                Some(s),
            ));
        }
        let valid_sign = match step.op {
            ZeroExtend => !a.signed && !b.signed,
            SignExtend => a.signed && b.signed,
            Truncate => a.signed == b.signed,
            Reinterpret => true,
        };
        if !valid_sign {
            return Err(error(
                "E_SIGN",
                "use a separate reinterpretation to change signedness",
                Some(s),
            ));
        }
        Ok(())
    }

    /// Check the complete conversion plan before appending its first node.
    pub fn convert(&mut self, mut input: ExprId, steps: &[Step], span: SpanId) -> Result<ExprId> {
        let s = self.span(span)?;
        let mut ty = self.expr(input)?.ty;
        for &step in steps {
            self.check_step(ty, step, s)?;
            ty = step.result;
        }
        for &step in steps {
            input = self.add_expr(step.result, ExprKind::Convert(step, input), span)?;
        }
        Ok(input)
    }

    /// Check an explicit result type. No operation takes a sizing context from its users.
    pub fn add_expr(&mut self, ty: TypeId, kind: ExprKind, span: SpanId) -> Result<ExprId> {
        use ExprKind::*;
        let s = self.span(span)?;
        let out = self.ty(ty)?.packed(s)?;
        let exact = |expected| {
            if ty == expected {
                Ok(())
            } else {
                Err(error(
                    "E_WIDTH",
                    "expression must retain its declared type",
                    Some(s),
                ))
            }
        };
        match &kind {
            Bits(c) => exact(self.constant(*c)?.ty)?,
            Read(id) => exact(self.signal(*id)?.ty)?,
            Element { array, index } => self.check_element(*array, *index, ty, s)?,
            Convert(step, id) => {
                exact(step.result)?;
                self.check_step(self.expr(*id)?.ty, *step, s)?;
            }
            Unary(op, id) => {
                let a = self.value_type(*id)?;
                match op {
                    UnaryOp::Copy | UnaryOp::Not | UnaryOp::Neg => out.matches_value(a, s)?,
                    UnaryOp::RedAnd
                    | UnaryOp::RedOr
                    | UnaryOp::RedXor
                    | UnaryOp::RedNand
                    | UnaryOp::RedNor
                    | UnaryOp::RedXnor
                    | UnaryOp::LogicalNot => out.expect_value(1, false, s)?,
                }
            }
            Binary(op, l, r) => {
                let a = self.value_type(*l)?;
                let b = self.value_type(*r)?;
                out.matches_value(a, s)?;
                match op {
                    BinaryOp::Shl | BinaryOp::ShrLogical | BinaryOp::ShrArith => {
                        b.expect_value(b.width(), false, s)?;
                        if *op == BinaryOp::ShrArith {
                            a.expect_value(a.width(), true, s)?;
                        }
                    }
                    BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Mul
                    | BinaryOp::And
                    | BinaryOp::Or
                    | BinaryOp::Xor
                    | BinaryOp::Xnor => b.matches_value(a, s)?,
                }
            }
            Compare(_, l, r) => {
                self.value_type(*l)?
                    .matches_value(self.value_type(*r)?, s)?;
                out.expect_value(1, false, s)?;
            }
            Choose {
                test,
                when_true,
                when_false,
            } => {
                self.value_type(*test)?.expect_value(1, false, s)?;
                out.matches_value(self.value_type(*when_true)?, s)?;
                out.matches_value(self.value_type(*when_false)?, s)?;
            }
            Concat(ids) => out.check_concat(
                ids.iter().map(|&id| self.value_type(id).map(Packed::width)),
                s,
            )?,
            Slice {
                base,
                offset,
                width,
            } => out.check_slice(self.value_type(*base)?, *offset, *width, s)?,
            Select {
                base,
                index,
                layout,
            } => self.check_select(self.value_type(*base)?, *index, *layout, out, s)?,
        }
        let owner = self.expression_owner(&kind, s)?;
        let bounds = self.index_bounds(&kind, out)?;
        insert(
            self.owner,
            &mut self.expressions,
            Expr {
                ty,
                kind,
                span,
                bounds,
                owner,
            },
        )
        .map(ExprId)
    }
}
