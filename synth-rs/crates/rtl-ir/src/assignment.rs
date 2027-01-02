//! Normalize simultaneous procedural destinations to ordinary checked statements.
use crate::{
    error, Arm, AssignmentKind, Conversion, Design, ExprId, ExprKind as X, InstanceId, Layout,
    LvalueId, Result, SignalKind, SpanId, Step, StmtId, StmtKind as S, Target,
};
use std::collections::BTreeMap;

/// Source-order member of a procedural assignment. The frozen IR retains
/// only static stores, so ownership and coverage checks still see every bit.
pub enum Destination {
    Fixed(LvalueId),
    Indexed {
        base: LvalueId,
        index: ExprId,
        layout: Layout,
    },
}

impl Design {
    fn sample(
        &mut self,
        owner: InstanceId,
        value: ExprId,
        span: SpanId,
        body: &mut Vec<StmtId>,
    ) -> Result<ExprId> {
        let ty = self.expr(value)?.ty;
        let name = format!("$sample:{}", self.signals.len());
        let id = self.add_signal(owner, &name, SignalKind::Temporary, ty, None, span)?;
        let target = self.add_lvalue(ty, Target::Signal(id), span)?;
        body.push(self.add_stmt(
            owner,
            S::Assign {
                kind: AssignmentKind::Blocking,
                target,
                value,
            },
            span,
        )?);
        self.add_expr(ty, X::Read(id), span)
    }

    /// Sample the sized RHS and all selectors before any destination changes.
    /// Independent cases keep the cost additive across destination members.
    pub fn packed_assignment(
        &mut self,
        owner: InstanceId,
        kind: AssignmentKind,
        dests: Vec<Destination>,
        value: ExprId,
        span: SpanId,
        expansions: &mut usize,
    ) -> Result<StmtId> {
        let origin = self.span(span)?.clone();
        let width = self.value_type(value)?.width();
        // Keep ordinary concatenations intact, including constant reset writes.
        let fixed: Option<Vec<_>> = dests
            .iter()
            .map(|d| match d {
                Destination::Fixed(t) => Some(*t),
                _ => None,
            })
            .collect();
        if let Some(targets) = fixed {
            let ty = self.add_packed(width, false, &[], span)?;
            let target = self.add_lvalue(ty, Target::Concat(targets), span)?;
            if self.check_overlap(target).is_ok() {
                return self.add_stmt(
                    owner,
                    S::Assign {
                        kind,
                        target,
                        value,
                    },
                    span,
                );
            }
        }
        let mut body = vec![];
        let rhs = self.sample(owner, value, span, &mut body)?;
        let mut stores = vec![];
        let mut ranges = BTreeMap::new();
        let mut pos = width;
        for dest in dests {
            let (base, size) = match dest {
                Destination::Fixed(id) => (id, self.target_type(id)?.width()),
                Destination::Indexed { base, layout, .. } => (base, layout.width),
            };
            pos = pos
                .checked_sub(size)
                .ok_or_else(|| error("E_WIDTH", "destination exceeds RHS", Some(&origin)))?;
            let ty = self.add_packed(size, false, &[], span)?;
            let slice = self.add_expr(
                ty,
                X::Slice {
                    base: rhs,
                    offset: pos,
                    width: size,
                },
                span,
            )?;
            let parts = self.write_parts(base)?;
            let [part] = parts.as_slice() else {
                return Err(error(
                    "E_UNSUPPORTED",
                    "expected one packed destination per member",
                    Some(&origin),
                ));
            };
            if part.index.is_some() {
                return Err(error(
                    "E_UNSUPPORTED",
                    "unpacked destination in indexed concatenation",
                    Some(&origin),
                ));
            }
            let (lo, hi, store) = match dest {
                Destination::Fixed(target) => {
                    let dst = self.lvalue(target)?.ty;
                    let value = self.convert(
                        slice,
                        &[Step {
                            op: Conversion::Reinterpret,
                            result: dst,
                        }],
                        span,
                    )?;
                    (
                        0,
                        size,
                        self.add_stmt(
                            owner,
                            S::Assign {
                                kind,
                                target,
                                value,
                            },
                            span,
                        )?,
                    )
                }
                Destination::Indexed {
                    base,
                    index,
                    layout,
                } => {
                    self.check_select(
                        self.target_type(base)?,
                        index,
                        layout,
                        self.ty(ty)?.packed(&origin)?,
                        &origin,
                    )?;
                    let (index, layout) = self.write_selector(index, layout)?;
                    let (first, last) = self.expr(index)?.index_interval().ok_or_else(|| {
                        error("E_WIDTH", "selector exceeds 64 bits", Some(&origin))
                    })?;
                    let count = (last - first + 1) as usize;
                    if count > 16384usize.saturating_sub(*expansions) {
                        return Err(error("E_LIMIT", "indexed expansion limit", Some(&origin)));
                    }
                    *expansions += count;
                    let selector = self.sample(owner, index, span, &mut body)?;
                    let index_ty = self.expr(index)?.ty;
                    let n = self.value_type(index)?.width() as usize;
                    let mut arms = Vec::with_capacity(count);
                    let mut lo = u32::MAX;
                    let mut hi = 0;
                    for i in first..=last {
                        let offset = layout.offset(i as i64)?;
                        lo = lo.min(offset);
                        hi = hi.max(offset + size);
                        let bits = format!("{:0n$b}", i & ((1i128 << n) - 1));
                        let c = self.add_constant(index_ty, &bits, span)?;
                        let label = self.add_expr(index_ty, X::Bits(c), span)?;
                        let target = self.add_lvalue(
                            ty,
                            Target::Slice {
                                base,
                                offset,
                                width: size,
                            },
                            span,
                        )?;
                        let body = self.add_stmt(
                            owner,
                            S::Assign {
                                kind,
                                target,
                                value: slice,
                            },
                            span,
                        )?;
                        arms.push(Arm {
                            patterns: vec![label],
                            body,
                            span,
                        });
                    }
                    // A complete two-state decoder needs no extra hold mux.
                    let default = if count > 1 {
                        arms.pop().map(|arm| arm.body)
                    } else {
                        Some(self.add_stmt(owner, S::Empty, span)?)
                    };
                    (
                        lo,
                        hi,
                        self.add_stmt(
                            owner,
                            S::Case {
                                selector,
                                arms,
                                default,
                            },
                            span,
                        )?,
                    )
                }
            };
            let scalar = size == 1
                && matches!(dest, Destination::Fixed(_))
                && matches!(self.lvalue(base)?.kind, Target::Signal(_));
            ranges.entry(part.signal).or_insert_with(Vec::new).push((
                part.target_offset + lo,
                part.target_offset + hi,
                scalar,
            ));
            stores.push(store);
        }
        if pos != 0 {
            return Err(error(
                "E_WIDTH",
                "destination narrower than RHS",
                Some(&origin),
            ));
        }
        for ranges in ranges.values_mut() {
            ranges.sort_unstable();
            // Repeated whole scalars use Yosys source order. Other overlaps,
            // including possible runtime aliases, fail closed.
            if ranges
                .windows(2)
                .any(|p| p[0].1 > p[1].0 && !(p[0].2 && p[1].2))
            {
                return Err(error(
                    "E_MULTIDRIVER",
                    "overlapping assignment targets",
                    Some(&origin),
                ));
            }
        }
        body.extend(stores);
        self.add_stmt(owner, S::Block(body), span)
    }
}
