//! Lvalues describe storage locations without evaluating a signal read.
use crate::{
    error, insert, Design, ExprId, InstanceId, LvalueId, Packed, Result, SignalId, SpanId, TypeId,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lvalue {
    pub owner: InstanceId,
    pub ty: TypeId,
    pub kind: Target,
    pub span: SpanId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Signal(SignalId),
    Slice {
        base: LvalueId,
        offset: u32,
        width: u32,
    },
    /// Source order, with the first target consuming the most significant bits.
    Concat(Vec<LvalueId>),
    Element {
        array: SignalId,
        index: ExprId,
    },
}

/// One contiguous destination in an assignment. Offsets count from the LSB.
#[derive(Debug, PartialEq, Eq)]
pub struct WritePart {
    pub signal: SignalId,
    pub index: Option<ExprId>,
    pub target_offset: u32,
    pub rhs_offset: u32,
    pub width: u32,
}

impl Design {
    pub fn lvalue(&self, id: LvalueId) -> Result<&Lvalue> {
        self.get(&self.targets, id.0, "lvalue")
    }

    pub(crate) fn target_type(&self, id: LvalueId) -> Result<&Packed> {
        let target = self.lvalue(id)?;
        self.ty(target.ty)?.packed(self.span(target.span)?)
    }

    pub fn add_lvalue(&mut self, ty: TypeId, kind: Target, span: SpanId) -> Result<LvalueId> {
        let s = self.span(span)?;
        let out = self.ty(ty)?.packed(s)?;
        let owner = match &kind {
            Target::Signal(id) => {
                let sig = self.signal(*id)?;
                if sig.ty != ty {
                    return Err(error(
                        "E_WIDTH",
                        "target must retain its declared type",
                        Some(s),
                    ));
                }
                sig.owner
            }
            Target::Slice {
                base,
                offset,
                width,
            } => {
                out.check_slice(self.target_type(*base)?, *offset, *width, s)?;
                self.lvalue(*base)?.owner
            }
            Target::Concat(ids) => {
                out.check_concat(
                    ids.iter()
                        .map(|&id| self.target_type(id).map(Packed::width)),
                    s,
                )?;
                // A positive total width implies at least one member.
                let owner = self.lvalue(ids[0])?.owner;
                for &id in &ids[1..] {
                    if self.lvalue(id)?.owner != owner {
                        return Err(error("E_HIER", "target mixes instance scopes", Some(s)));
                    }
                }
                owner
            }
            Target::Element { array, index } => {
                self.check_element(*array, *index, ty, s)?;
                let owner = self.signal(*array)?.owner;
                self.local_expr(owner, *index, s)?;
                owner
            }
        };
        insert(
            self.owner,
            &mut self.targets,
            Lvalue {
                owner,
                ty,
                kind,
                span,
            },
        )
        .map(LvalueId)
    }

    /// Resolve nested slices and concatenations into MSB-first writes.
    /// Every pending window lies inside its already checked packed target.
    pub fn write_parts(&self, target: LvalueId) -> Result<Vec<WritePart>> {
        let mut pending = vec![(target, 0, self.target_type(target)?.width(), 0)];
        let mut parts = Vec::new();
        while let Some((id, start, width, rhs_offset)) = pending.pop() {
            let (signal, index) = match &self.lvalue(id)?.kind {
                Target::Signal(signal) => (*signal, None),
                Target::Element { array, index } => (*array, Some(*index)),
                Target::Slice { base, offset, .. } => {
                    pending.push((*base, offset + start, width, rhs_offset));
                    continue;
                }
                Target::Concat(children) => {
                    // Intersect the selected window with each member. Walk low
                    // bits first so the stack emits the high member first.
                    let mut pos = 0;
                    for &child in children.iter().rev() {
                        let end = pos + self.target_type(child)?.width();
                        let lo = pos.max(start);
                        let hi = end.min(start + width);
                        if lo < hi {
                            pending.push((child, lo - pos, hi - lo, rhs_offset + (lo - start)));
                        }
                        pos = end;
                    }
                    continue;
                }
            };
            parts.push(WritePart {
                signal,
                index,
                target_offset: start,
                rhs_offset,
                width,
            });
        }
        Ok(parts)
    }

    /// Check the already-converted RHS. Process ownership and driver legality
    /// require the enclosing statement and instance.
    pub fn check_assignment(&self, target: LvalueId, value: ExprId) -> Result<()> {
        let s = self.span(self.lvalue(target)?.span)?;
        self.local_expr(self.lvalue(target)?.owner, value, s)?;
        self.value_type(value)?
            .matches_value(self.target_type(target)?, s)?;
        self.check_overlap(target)
    }

    pub(crate) fn check_overlap(&self, target: LvalueId) -> Result<()> {
        let s = self.span(self.lvalue(target)?.span)?;
        // Detect repeated destinations within one assignment. Different index
        // expressions can still alias and need the later memory/driver checks.
        let mut destinations = std::collections::HashMap::new();
        for part in self.write_parts(target)? {
            destinations
                .entry((part.signal, part.index))
                .or_insert_with(Vec::new)
                .push((part.target_offset, part.target_offset + part.width));
        }
        for ranges in destinations.values_mut() {
            ranges.sort_unstable();
            if ranges.windows(2).any(|w| w[0].1 > w[1].0) {
                return Err(error(
                    "E_MULTIDRIVER",
                    "overlapping assignment targets",
                    Some(s),
                ));
            }
        }
        Ok(())
    }
}
