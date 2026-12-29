//! A loop whose only effect is adding independent unsigned bits can use
//! a balanced tree. Addition modulo the target width is associative.
use crate::{
    lower::{Env, Lower, Value},
    Conversion, Result, Type,
};
use sv_frontend::{
    ast::{BinaryOp, Expr, ExprKind as E, ForLoop, SelectKind, StmtKind as S},
    SourceSpan,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reduction {
    #[default]
    Balanced,
    /// Carry-save compression of up to 31 bits per group.
    Csa31,
    /// Carry-save compression of up to 63 bits per group.
    Csa63,
}

impl Lower {
    pub(crate) fn reduction<'a>(
        &self,
        l: &'a ForLoop<'a>,
        env: &Env,
    ) -> Option<(Value, &'a Expr<'a>)> {
        let mut body = &l.body.kind;
        while let S::Block(stmts) = body {
            let [only] = stmts.as_slice() else {
                return None;
            };
            body = &only.kind;
        }
        let S::Assign {
            lhs,
            rhs,
            nonblocking: false,
        } = body
        else {
            return None;
        };
        let E::Ident(target) = lhs.kind else {
            return None;
        };
        let E::Binary {
            op,
            lhs: old,
            rhs: term,
        } = &rhs.kind
        else {
            return None;
        };
        if op.kind != BinaryOp::Add || old.kind != lhs.kind {
            return None;
        }
        let E::Select { value, select } = &term.kind else {
            return None;
        };
        let E::Ident(source) = value.kind else {
            return None;
        };
        let SelectKind::Bit(index) = &select.kind else {
            return None;
        };
        if source == target
            || !matches!(index.kind,E::Ident(n) if n==l.index.kind)
            || self.scope.lookup(source)?.dimensions.len() != 1
        {
            return None;
        }
        let dest = *self.signals.get(target)?;
        if dest.ty.signed || env.get(&dest.id)?.is_none() {
            return None;
        }
        Some((dest, term))
    }

    pub(crate) fn sum_bits(
        &mut self,
        dest: Value,
        mut terms: Vec<Value>,
        env: &mut Env,
        span: &SourceSpan,
    ) -> Result<()> {
        if terms.is_empty() {
            return Ok(());
        }
        // Full groups fit exactly in five or six bits. Bounding the
        // group size limits carry dependencies and keeps proofs local.
        let block = match self.reduction {
            Reduction::Balanced => None,
            Reduction::Csa31 => Some(31),
            Reduction::Csa63 => Some(63),
        };
        if let Some(block) = block.filter(|_| terms.len() >= 3) {
            terms = terms
                .chunks(block)
                .map(|bits| self.compress(bits, dest.ty.width, span))
                .collect::<Result<_>>()?;
        }
        while terms.len() > 1 {
            let mut next = Vec::with_capacity(terms.len().div_ceil(2));
            for pair in terms.chunks(2) {
                let [a, b] = pair else {
                    next.push(pair[0]);
                    continue;
                };
                let width = (a.ty.width.max(b.ty.width) + 1).min(dest.ty.width);
                let a = self.widen(*a, width, span)?;
                let b = self.widen(*b, width, span)?;
                next.push(self.binary(BinaryOp::Add, a, b, a.ty, span)?);
            }
            terms = next;
        }
        let sum = self.widen(terms[0], dest.ty.width, span)?;
        let result = self.binary(BinaryOp::Add, env[&dest.id].unwrap(), sum, dest.ty, span)?;
        env.insert(dest.id, Some(result));
        Ok(())
    }

    fn compress(&mut self, bits: &[Value], limit: u32, s: &SourceSpan) -> Result<Value> {
        use BinaryOp::{BitAnd, BitOr, BitXor};
        // At each weight, combine triples in FIFO order. Appending the
        // sum behind unprocessed inputs avoids a serial parity chain.
        let width = limit.min(usize::BITS - bits.len().leading_zeros());
        let ty = Type {
            width,
            signed: false,
        };
        let zero = self.constant("0".into(), Type::BIT, s)?;
        let mut rows = [Vec::new(), Vec::new()];
        let mut column = bits.to_vec();
        for weight in 0..width {
            let mut carries = Vec::new();
            let mut head = 0;
            while column.len() - head >= 3 {
                let (a, b, c) = (column[head], column[head + 1], column[head + 2]);
                head += 3;
                let p = self.binary(BitXor, a, b, Type::BIT, s)?;
                column.push(self.binary(BitXor, p, c, Type::BIT, s)?);
                // a+b+c = (p XOR c) + 2*((a AND b) OR (p AND c)).
                // Carries beyond the destination vanish modulo 2^width.
                if weight + 1 < width {
                    let g = self.binary(BitAnd, a, b, Type::BIT, s)?;
                    let h = self.binary(BitAnd, p, c, Type::BIT, s)?;
                    carries.push(self.binary(BitOr, g, h, Type::BIT, s)?);
                }
            }
            for (i, row) in rows.iter_mut().enumerate() {
                row.push(column.get(head + i).unwrap_or(&zero).id);
            }
            column = carries;
        }
        let [a, b] = rows;
        let mut pack = |parts: Vec<_>| {
            self.emit(ty, s, |y| ir::CellKind::Concat {
                parts: parts.into_iter().rev().collect(),
                y,
            })
        };
        let a = pack(a)?;
        let b = pack(b)?;
        self.binary(BinaryOp::Add, a, b, ty, s)
    }

    fn widen(&mut self, v: Value, width: u32, span: &SourceSpan) -> Result<Value> {
        if v.ty.width == width {
            Ok(v)
        } else {
            self.convert(v, Conversion::ZeroExtend(width), span)
        }
    }
}
