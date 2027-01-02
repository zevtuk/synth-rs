//! Prove a selector's domain before expanding it into checked static windows.
use super::*;
use rtl_ir::{CompareOp as C, ExprKind as X};

impl Import {
    // Only immutable inputs can carry a fact past a blocking assignment.
    // Extensions preserve numeric value. Do not look through truncation or
    // sign changes, even if the same signal occurs underneath.
    pub(super) fn input(&self, mut id: ExprId) -> Result<Option<SignalId>> {
        loop {
            match self.d.expr(id)?.kind {
                X::Read(sig) if self.inputs.contains(&sig) => return Ok(Some(sig)),
                X::Convert(
                    Step {
                        op: Conversion::ZeroExtend | Conversion::SignExtend,
                        ..
                    },
                    x,
                ) => id = x,
                X::Convert(
                    Step {
                        op: Conversion::Reinterpret,
                        ..
                    },
                    x,
                ) => {
                    let signed = |id| -> Result<bool> {
                        Ok(matches!(self.d.ty(self.d.expr(id)?.ty)?, Type::Packed(p) if p.signed))
                    };
                    if signed(id)? != signed(x)? {
                        return Ok(None);
                    }
                    id = x;
                }
                _ => return Ok(None),
            }
        }
    }

    pub(super) fn branch<T>(
        &mut self,
        test: ExprId,
        taken: bool,
        build: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let depth = self.guards.len();
        let nz = self.nonzero.len();
        self.guard(test, taken)?;
        let result = build(self);
        self.guards.truncate(depth);
        self.nonzero.truncate(nz);
        result
    }

    fn guard(&mut self, test: ExprId, taken: bool) -> Result<()> {
        let (mut op, mut lhs, mut rhs) = match self.d.expr(test)?.kind {
            X::Compare(op, l, r) => (op, l, r),
            X::Unary(UnaryOp::LogicalNot, x) => return self.guard(x, !taken),
            X::Unary(UnaryOp::RedOr, x) if taken => {
                if let Some(sig) = self.input(x)? {
                    self.nonzero.push(sig);
                }
                return Ok(());
            }
            X::Read(sig) if taken && self.inputs.contains(&sig) => {
                self.nonzero.push(sig);
                return Ok(());
            }
            X::Binary(BinaryOp::And, l, r) if taken => {
                self.guard(l, true)?;
                return self.guard(r, true);
            }
            _ => return Ok(()),
        };
        if self.input(lhs)?.is_none() {
            std::mem::swap(&mut lhs, &mut rhs);
            op = match op {
                C::Lt => C::Gt,
                C::Le => C::Ge,
                C::Gt => C::Lt,
                C::Ge => C::Le,
                x => x,
            };
        }
        let Some(sig) = self.input(lhs)? else {
            return Ok(());
        };
        let Some((a, b)) = self.d.expr(rhs)?.index_interval() else {
            return Ok(());
        };
        if a != b {
            return Ok(());
        }
        let (lo, hi) = match (op, taken) {
            (C::Ne, true) | (C::Eq, false) if a == 0 => {
                self.nonzero.push(sig);
                return Ok(());
            }
            (C::Lt, true) | (C::Ge, false) => (i128::MIN, a - 1),
            (C::Le, true) | (C::Gt, false) => (i128::MIN, a),
            (C::Gt, true) | (C::Le, false) => (a + 1, i128::MAX),
            (C::Ge, true) | (C::Lt, false) => (a, i128::MAX),
            (C::Eq, true) | (C::Ne, false) => (a, a),
            _ => return Ok(()),
        };
        self.guards.push((sig, lo, hi));
        Ok(())
    }

    fn windows(
        &mut self,
        index: ExprId,
        layout: Layout,
        span: SpanId,
    ) -> Result<Vec<(ExprId, u32)>> {
        let origin = self.d.span(span)?.clone();
        let error = |code, msg: &str| IrError {
            code,
            message: msg.into(),
            layer: "slang",
            span: Some(origin.clone()),
            notes: vec![],
        };
        let expr = self.d.expr(index)?;
        let ty = expr.ty;
        let Some((mut lo, mut hi)) = expr.index_interval() else {
            return Err(error("E_WIDTH", "selector exceeds 64 bits"));
        };
        if let Some(sig) = self.input(index)? {
            for &(id, l, h) in &self.guards {
                if sig == id {
                    lo = lo.max(l);
                    hi = hi.min(h);
                }
            }
        }
        let offset = |i: i128| {
            i64::try_from(i)
                .ok()
                .and_then(|v| layout.offset(v).ok())
                .ok_or_else(|| error("E_WIDTH", "index may select outside declared range"))
        };
        if lo > hi {
            return Err(error("E_WIDTH", "empty selector interval"));
        }
        offset(lo)?;
        offset(hi)?;
        self.expansions += (hi - lo + 1) as usize;
        if self.expansions > 16384 {
            return Err(error("E_LIMIT", "indexed expansion limit"));
        }
        let Type::Packed(p) = self.d.ty(ty)? else {
            unreachable!()
        };
        let width = p.width() as usize;
        (lo..=hi)
            .map(|i| {
                let bits = format!("{:0width$b}", i & ((1i128 << width) - 1));
                let c = self.d.add_constant(ty, &bits, span)?;
                Ok((self.d.add_expr(ty, X::Bits(c), span)?, offset(i)?))
            })
            .collect()
    }

    pub(super) fn select(
        &mut self,
        base: ExprId,
        index: ExprId,
        layout: Layout,
        ty: TypeId,
        span: SpanId,
    ) -> Result<ExprId> {
        // Keep the shared barrel-shift path for unconditional bounds. Guarded
        // reads use only legal slices, with no unchecked index in the IR.
        let width = layout.width;
        let raw = if matches!(self.d.ty(ty)?, Type::Packed(p) if p.signed) {
            self.d.add_packed(width, false, &[], span)?
        } else {
            ty
        };
        let bits = match self.d.add_expr(
            raw,
            X::Select {
                base,
                index,
                layout,
            },
            span,
        ) {
            Ok(id) => id,
            Err(err) if err.code == "E_WIDTH" && !self.guards.is_empty() => {
                let bit = self.d.add_packed(1, false, &[], span)?;
                let mut value = None;
                for (label, offset) in self.windows(index, layout, span)? {
                    let slice = self.d.add_expr(
                        raw,
                        X::Slice {
                            base,
                            offset,
                            width,
                        },
                        span,
                    )?;
                    value = Some(if let Some(previous) = value {
                        let test = self
                            .d
                            .add_expr(bit, X::Compare(C::Eq, index, label), span)?;
                        self.d.add_expr(
                            raw,
                            X::Choose {
                                test,
                                when_true: slice,
                                when_false: previous,
                            },
                            span,
                        )?
                    } else {
                        slice
                    });
                }
                value.unwrap()
            }
            Err(err) => return Err(err),
        };
        if raw == ty {
            Ok(bits)
        } else {
            self.d.convert(
                bits,
                &[Step {
                    op: Conversion::Reinterpret,
                    result: ty,
                }],
                span,
            )
        }
    }

    pub(super) fn destinations(&mut self, n: &Node, out: &mut Vec<Destination>) -> Result<()> {
        let a = &n.children;
        if n.tag == "concat" {
            for child in a {
                self.destinations(child, out)?;
            }
            return Ok(());
        }
        if matches!(n.tag.as_str(), "index" | "range") && a[0].unpacked == 0 {
            let (layout, offset) = self.layout(n)?;
            if offset.is_none() {
                out.push(Destination::Indexed {
                    base: self.target(&a[0])?,
                    index: self.expr(&a[1])?,
                    layout,
                });
                return Ok(());
            }
        }
        out.push(Destination::Fixed(self.target(n)?));
        Ok(())
    }

    // Walk the selection chain from the leaf back to its storage. Each
    // dimension contributes an independent offset relative to its parent.
    pub(super) fn indexed_write(
        &mut self,
        owner: InstanceId,
        lhs: &Node,
        rhs: &Node,
        kind: AssignmentKind,
        span: SpanId,
    ) -> Result<Option<StmtId>> {
        let mut node = lhs;
        let mut fixed = 0;
        let mut dimensions = Vec::new();
        while matches!(node.tag.as_str(), "field" | "index" | "range") {
            let base = &node.children[0];
            if base.unpacked != 0 {
                return Ok(None);
            }
            if node.tag == "field" {
                fixed += node.field_offset;
            } else {
                let (layout, offset) = self.layout(node)?;
                if let Some(offset) = offset {
                    fixed += offset;
                } else {
                    let selector = self.expr(&node.children[1])?;
                    let (selector, layout) = self.d.write_selector(selector, layout)?;
                    let choices = self.windows(selector, layout, span)?;
                    dimensions.push(Dimension { selector, choices });
                }
            }
            node = base;
        }
        if dimensions.is_empty() {
            return Ok(None);
        }
        let mut write = Write {
            owner,
            kind,
            span,
            rhs,
            value: None,
            base: self.target(node)?,
            width: lhs.width,
            ty: self.d.add_packed(lhs.width, false, &[], span)?,
        };
        write.build(self, &dimensions, fixed).map(Some)
    }
}

struct Dimension {
    selector: ExprId,
    choices: Vec<(ExprId, u32)>,
}

struct Write<'a> {
    owner: InstanceId,
    kind: AssignmentKind,
    span: SpanId,
    rhs: &'a Node,
    value: Option<ExprId>,
    base: LvalueId,
    width: u32,
    ty: TypeId,
}

impl Write<'_> {
    // Each selector is sampled before any write. The selected leaf uses
    // the original RHS, preserving both blocking and nonblocking order.
    fn build(&mut self, import: &mut Import, path: &[Dimension], offset: u32) -> Result<StmtId> {
        let span = self.span;
        let Some((dim, rest)) = path.split_last() else {
            let target = import.d.add_lvalue(
                self.ty,
                Target::Slice {
                    base: self.base,
                    offset,
                    width: self.width,
                },
                span,
            )?;
            let value = match self.value {
                Some(v) => v,
                None => *self
                    .value
                    .insert(import.assignment_value(target, self.rhs)?),
            };
            return import.d.add_stmt(
                self.owner,
                S::Assign {
                    kind: self.kind,
                    target,
                    value,
                },
                span,
            );
        };
        // windows charged this dimension once. Also bound the cross product.
        if let Some(inner) = rest.last() {
            import.expansions += dim.choices.len() * inner.choices.len();
            if import.expansions > 16384 {
                let mut e = import.unsupported(self.rhs);
                e.code = "E_LIMIT";
                e.message = "indexed expansion limit".into();
                return Err(e);
            }
        }
        let mut arms = Vec::new();
        for &(label, local) in &dim.choices {
            let body = self.build(import, rest, offset + local)?;
            arms.push(Arm {
                patterns: vec![label],
                body,
                span,
            });
        }
        // Use the last arm only when the entire selector interval is covered.
        let interval = import.d.expr(dim.selector)?.index_interval();
        let default = if arms.len() > 1
            && interval.is_some_and(|(lo, hi)| hi - lo + 1 == arms.len() as i128)
        {
            arms.pop().map(|arm| arm.body)
        } else {
            Some(import.d.add_stmt(self.owner, S::Empty, span)?)
        };
        import.d.add_stmt(
            self.owner,
            S::Case {
                selector: dim.selector,
                arms,
                default,
            },
            span,
        )
    }
}
