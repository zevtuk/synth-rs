//! A loop whose only effect is adding independent unsigned bits can use
//! a balanced tree. Addition modulo the target width is associative.
use crate::{
    lower::{Env, Lower, Value},
    Conversion, Result,
};
use sv_frontend::{
    ast::{BinaryOp, Expr, ExprKind as E, ForLoop, SelectKind, StmtKind as S},
    SourceSpan,
};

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

    fn widen(&mut self, v: Value, width: u32, span: &SourceSpan) -> Result<Value> {
        if v.ty.width == width {
            Ok(v)
        } else {
            self.convert(v, Conversion::ZeroExtend(width), span)
        }
    }
}
