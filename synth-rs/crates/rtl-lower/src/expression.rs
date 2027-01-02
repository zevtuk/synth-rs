use super::*;
use process::Updates;

impl Lower<'_> {
    fn sign(&mut self, v: Value, signed: bool, s: &SourceSpan) -> Result<Value> {
        if v.ty.signed == signed {
            return Ok(v);
        }
        self.emit(Ty { signed, ..v.ty }, s, |y| C::Binary {
            op: BinaryOp::Or,
            a: v.id,
            b: v.id,
            y,
        })
    }
    pub(super) fn slice(
        &mut self,
        v: Value,
        lsb: u32,
        width: u32,
        s: &SourceSpan,
    ) -> Result<Value> {
        self.emit(unsigned(width), s, |y| C::Slice {
            a: v.id,
            lsb,
            width,
            y,
        })
    }
    pub(super) fn part(
        &mut self,
        mut v: Value,
        offset: u32,
        ty: Ty,
        s: &SourceSpan,
    ) -> Result<Value> {
        if ty.width != v.ty.width {
            v = self.slice(v, offset, ty.width, s)?;
        }
        self.sign(v, ty.signed, s)
    }
    fn extend(&mut self, v: Value, width: u32, s: &SourceSpan) -> Result<Value> {
        let kind = if v.ty.signed {
            ir::ExtendKind::Sign
        } else {
            ir::ExtendKind::Zero
        };
        self.emit(Ty { width, ..v.ty }, s, |y| C::Extend { kind, a: v.id, y })
    }
    pub(super) fn convert(&mut self, v: Value, step: Step, s: &SourceSpan) -> Result<Value> {
        let ty = self.ty(step.result)?;
        match step.op {
            Conversion::Reinterpret | Conversion::Truncate => self.part(v, 0, ty, s),
            _ => self.extend(v, ty.width, s),
        }
    }
    pub(super) fn mux(&mut self, sel: Value, t: Value, f: Value, s: &SourceSpan) -> Result<Value> {
        if t == f {
            return Ok(t);
        }
        self.emit(t.ty, s, |y| C::Mux {
            sel: sel.id,
            t: t.id,
            f: f.id,
            y,
        })
    }
    pub(super) fn binary(
        &mut self,
        op: BinaryOp,
        a: Value,
        b: Value,
        s: &SourceSpan,
    ) -> Result<Value> {
        self.emit(a.ty, s, |y| C::Binary {
            op,
            a: a.id,
            b: b.id,
            y,
        })
    }
    pub(super) fn lane(&mut self, id: SignalId, i: u32) -> Result<Wire> {
        let (name, bits) = &self.lanes[&id];
        if let Some(v) = bits.get(&i) {
            return Ok(v.id);
        }
        let s = self.d.span(self.d.signal(id)?.span)?;
        let v = self.wire(format!("{name}$lane[{i}]"), BIT, s)?;
        self.lanes.get_mut(&id).unwrap().1.insert(i, v);
        Ok(v.id)
    }
    pub(super) fn read_bits(
        &mut self,
        id: SignalId,
        offset: u32,
        ty: Ty,
        s: &SourceSpan,
    ) -> Result<Value> {
        self.external = true;
        let parts = (offset..offset + ty.width)
            .rev()
            .map(|i| self.lane(id, i))
            .collect::<Result<_>>()?;
        let v = self.emit(unsigned(ty.width), s, |y| C::Concat { parts, y })?;
        self.sign(v, ty.signed, s)
    }
    // Only static windows consume a subset of a split net's lanes.
    fn window(&self, mut id: ExprId, env: &Updates) -> Result<Option<(SignalId, u32)>> {
        let mut offset = 0;
        loop {
            match self.d.expr(id)?.kind {
                X::Element { array, index }
                    if self.lanes.contains_key(&array)
                        && matches!(self.d.expr(index)?.kind, X::Bits(_)) =>
                {
                    return Ok(Some((array, offset + self.element_offset(array, index)?)))
                }
                X::Read(sig)
                    if self.lanes.contains_key(&sig)
                        || matches!(env.get(&sig), Some(Some(u)) if u.defined.is_some()) =>
                {
                    return Ok(Some((sig, offset)))
                }
                X::Slice {
                    base, offset: n, ..
                } => {
                    offset += n;
                    id = base;
                }
                X::Convert(
                    Step {
                        op: Conversion::Truncate | Conversion::Reinterpret,
                        ..
                    },
                    base,
                ) => id = base,
                _ => return Ok(None),
            }
        }
    }
    fn read_window(
        &mut self,
        sig: SignalId,
        offset: u32,
        ty: Ty,
        env: &Updates,
        s: &SourceSpan,
    ) -> Result<Value> {
        let update = env.get(&sig).and_then(Option::as_ref);
        let range = offset..offset + ty.width;
        let local =
            |i: u32| update.is_some_and(|u| u.defined.as_ref().is_none_or(|mask| mask[i as usize]));
        if let Some(u) = update {
            if range.clone().all(local) {
                return self.part(u.data, offset, ty, s);
            }
        }
        // Reads may straddle earlier blocking writes and lanes driven
        // elsewhere. Never use an external wire for an unassigned local bit.
        if let Some(owned) = self.owned.get(&sig) {
            if range.clone().any(|i| owned.contains(&i) && !local(i)) {
                return Err(error("E_LATCH", s, "read of unassigned packed bits"));
            }
            if let Some(u) = update {
                let mut parts = Vec::new();
                for i in range.rev() {
                    parts.push(if local(i) {
                        self.slice(u.data, i, 1, s)?.id
                    } else {
                        self.external = true;
                        self.lane(sig, i)?
                    });
                }
                let data = self.emit(unsigned(ty.width), s, |y| C::Concat { parts, y })?;
                return self.sign(data, ty.signed, s);
            }
        } else if update.is_some() {
            return Err(error("E_LATCH", s, "read of unassigned packed bits"));
        }
        self.read_bits(sig, offset, ty, s)
    }
    // Cache within a single evaluation only. A blocking write can invalidate
    // every read in a shared expression DAG before the next evaluation.
    pub(super) fn expr(&mut self, root: ExprId, env: &Updates) -> Result<Value> {
        self.process_expr(root, env, false)
    }

    pub(super) fn process_expr(
        &mut self,
        root: ExprId,
        env: &Updates,
        edge: bool,
    ) -> Result<Value> {
        let mut cache = Map::<ExprId, Value>::new();
        let mut todo = vec![(root, false)];
        while let Some((id, ready)) = todo.pop() {
            if cache.contains_key(&id) {
                continue;
            }
            let e = self.d.expr(id)?;
            let s = self.d.span(e.span)?;
            let ty = self.ty(e.ty)?;
            if !ready {
                if let Some((sig, offset)) = self.window(id, env)? {
                    let value = self.read_window(sig, offset, ty, env, s)?;
                    cache.insert(id, value);
                    continue;
                }
                todo.push((id, true));
                let mut push = |id| todo.push((id, false));
                match &e.kind {
                    X::Element { array, index } if self.lanes.contains_key(array) => push(*index),
                    X::Convert(_, a) | X::Unary(_, a) | X::Slice { base: a, .. } => push(*a),
                    X::Compare(_, a, b)
                    | X::Binary(_, a, b)
                    | X::Select {
                        base: a, index: b, ..
                    } => {
                        push(*b);
                        push(*a);
                    }
                    X::Choose {
                        test,
                        when_true,
                        when_false,
                    } => {
                        push(*when_false);
                        push(*when_true);
                        push(*test);
                    }
                    X::Concat(parts) => parts.iter().rev().copied().for_each(push),
                    _ => {}
                }
                continue;
            }
            let v = match e.kind {
                X::Bits(c) => {
                    let bits = self.d.constant(c)?.bits().into();
                    self.emit(ty, s, |y| C::Const { bits, y })?
                }
                // Only blocking temporaries expose current values on an edge.
                // Pending register updates are never visible to later reads.
                X::Read(sig) if edge && self.d.signal(sig)?.kind != SignalKind::Temporary => {
                    self.signals[&sig]
                }
                X::Read(sig) => match env.get(&sig) {
                    Some(Some(u)) => u.data,
                    Some(None) => {
                        return Err(error("E_LATCH", s, "read before assignment on every path"))
                    }
                    None if self.d.signal(sig)?.kind == SignalKind::Temporary => {
                        return Err(error("E_LATCH", s, "temporary read before assignment"));
                    }
                    None => {
                        self.external = true;
                        self.signals[&sig]
                    }
                },
                X::Convert(step, a) => self.convert(cache[&a], step, s)?,
                X::Unary(op, a) => self.emit(ty, s, |y| C::Unary {
                    op,
                    a: cache[&a].id,
                    y,
                })?,
                X::Binary(op, a, b) => self.binary(op, cache[&a], cache[&b], s)?,
                X::Compare(op, a, b) => self.emit(ty, s, |y| C::Compare {
                    op,
                    a: cache[&a].id,
                    b: cache[&b].id,
                    y,
                })?,
                X::Choose {
                    test,
                    when_true,
                    when_false,
                } => self.mux(cache[&test], cache[&when_true], cache[&when_false], s)?,
                X::Concat(ref ids) => self.emit(ty, s, |y| C::Concat {
                    parts: ids.iter().map(|i| cache[i].id).collect(),
                    y,
                })?,
                X::Slice {
                    base,
                    offset,
                    width,
                } => self.slice(cache[&base], offset, width, s)?,
                X::Select {
                    base,
                    index,
                    layout,
                } => {
                    let addr = cache[&index];
                    let data = cache[&base];
                    // A frontend may pack an unpacked bank before import.
                    // Select whole rows from the evaluated value so blocking
                    // updates still apply. Other windows keep shift semantics.
                    if layout.stride > 1
                        && layout.width == layout.stride
                        && matches!(self.d.expr(base)?.kind, X::Read(sig) if self.lanes.contains_key(&sig))
                        && Self::bank_geometry(layout.range, addr.ty, layout.width)?
                    {
                        let rows = (0..layout.range.size()?)
                            .map(|i| self.slice(data, layout.offset(i as i64)?, layout.width, s))
                            .collect::<Result<Vec<_>>>()?;
                        self.select_row(rows, addr, s)?
                    } else {
                        self.select(data, addr, layout, s)?
                    }
                }
                X::Element { array, index } if self.lanes.contains_key(&array) => {
                    self.structural_read(array, cache[&index], ty, s)?
                }
                X::Element { .. } => {
                    return Err(error("E_MEMORY", s, "expected a registered memory read"))
                }
            };
            cache.insert(id, v);
        }
        Ok(cache[&root])
    }
    fn select(
        &mut self,
        base: Value,
        mut index: Value,
        l: Layout,
        s: &SourceSpan,
    ) -> Result<Value> {
        // Bounds were proved by the validator. Modular 32-bit offsets cover
        // every legal bit position, including negative declaration bounds.
        let desc = l.range.left >= l.range.right;
        let adjust = if desc == (l.direction == Direction::Plus) {
            0
        } else {
            l.width / l.stride - 1
        };
        let right = l.range.right as u32;
        let origin = if desc {
            right.wrapping_add(adjust)
        } else {
            right.wrapping_sub(adjust)
        };
        if !desc || origin != 0 || l.stride != 1 || index.ty.signed {
            if index.ty.width < 32 {
                index = self.extend(index, 32, s)?;
            }
            index = self.part(index, 0, unsigned(32), s)?;
            let start = self.emit(unsigned(32), s, |y| C::Const {
                bits: format!("{origin:032b}"),
                y,
            })?;
            let (a, b) = if desc { (index, start) } else { (start, index) };
            index = self.binary(BinaryOp::Sub, a, b, s)?;
            if l.stride != 1 {
                let factor = self.emit(unsigned(32), s, |y| C::Const {
                    bits: format!("{:032b}", l.stride),
                    y,
                })?;
                index = self.binary(BinaryOp::Mul, index, factor, s)?;
            }
        }
        let shifted = self.binary(BinaryOp::ShrLogical, base, index, s)?;
        self.slice(shifted, 0, l.width, s)
    }
}
