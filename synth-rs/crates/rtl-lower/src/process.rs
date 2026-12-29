use super::*;
use ir::{Reset, ResetKind};

#[derive(Clone)]
pub(super) struct Update {
    pub data: Value,
    enable: Option<Value>,
    // Only partially assigned combinational values need a per-bit mask.
    // None here means complete, unlike an absent update in the environment.
    pub defined: Option<Vec<bool>>,
}
// Missing key = external signal. None = local without a definite value.
pub(super) type Updates = Map<SignalId, Option<Update>>;
type Resets = Map<SignalId, String>;

/// Returned paths stop executing. The ordinary environment holds only
/// paths still inside the body. No predicate means every path returned.
struct Exit {
    when: Option<Value>,
    values: Updates,
}
type Flow = Option<Exit>;

fn finished(flow: &Flow) -> bool {
    matches!(flow, Some(Exit { when: None, .. }))
}

impl Lower<'_> {
    pub(super) fn single(&self, mut id: StmtId) -> Result<StmtId> {
        while let S::Block(body) = &self.d.stmt(id)?.kind {
            if body.len() != 1 {
                break;
            }
            id = body[0];
        }
        Ok(id)
    }
    fn targets(&self, root: StmtId) -> Result<Updates> {
        let mut targets = Map::new();
        let mut todo = vec![root];
        while let Some(id) = todo.pop() {
            let stmt = self.d.stmt(id)?;
            let s = self.d.span(stmt.span)?;
            match &stmt.kind {
                S::Empty | S::Return => {}
                S::Call(body) => todo.push(*body),
                S::Assign { target, .. } => {
                    for p in self.d.write_parts(*target)? {
                        let sig = self.d.signal(p.signal)?;
                        if self.lanes.contains_key(&p.signal) {
                            return Err(error(
                                "E_MULTIDRIVER",
                                s,
                                "mixed continuous and procedural drivers",
                            ));
                        }
                        if sig.kind == SignalKind::Net || p.index.is_some() {
                            return Err(error(
                                "E_UNSUPPORTED",
                                s,
                                "expected a packed procedural variable",
                            ));
                        }
                        if sig.kind != SignalKind::Temporary {
                            targets.insert(p.signal, None);
                        }
                    }
                }
                S::Block(body) => todo.extend(body),
                S::If {
                    then_stmt,
                    otherwise,
                    ..
                } => {
                    todo.push(*then_stmt);
                    todo.extend(otherwise);
                }
                S::Case { arms, default, .. } => {
                    todo.extend(arms.iter().map(|a| a.body));
                    todo.extend(default);
                }
            }
        }
        Ok(targets)
    }
    pub(super) fn process(&mut self, p: &Process) -> Result<()> {
        let s = self.d.span(p.span)?;
        let mut env = self.targets(p.body)?;
        if !p.events.is_empty() {
            return self.sequential(p, s);
        }
        self.external = false;
        self.execute(p.body, &mut env, false, 0)?;
        if p.kind == ProcessKind::Wildcard && !self.external {
            return Err(error(
                "E_UNSUPPORTED",
                s,
                "wildcard requires an external runtime read",
            ));
        }
        for (id, u) in env {
            if self.d.signal(id)?.kind == SignalKind::Temporary {
                continue;
            }
            let value = u
                .filter(|u| u.defined.is_none())
                .ok_or_else(|| error("E_LATCH", s, "incomplete combinational assignment"))?;
            self.drive(self.signals[&id].id, value.data, s)?;
        }
        Ok(())
    }
    fn execute(&mut self, id: StmtId, env: &mut Updates, edge: bool, depth: usize) -> Result<Flow> {
        let stmt = self.d.stmt(id)?;
        let s = self.d.span(stmt.span)?;
        if depth > 128 {
            return Err(error("E_LIMIT", s, "process nesting limit"));
        }
        let mut exits = None;
        match &stmt.kind {
            S::Return => {
                return Ok(Some(Exit {
                    when: None,
                    values: std::mem::take(env),
                }))
            }
            S::Call(body) => {
                let flow = self
                    .execute(*body, env, edge, depth + 1)
                    .map_err(|mut err| {
                        err.notes
                            .push(format!("called from {}:{}:{}", s.file, s.line, s.column));
                        err
                    })?;
                if let Some(exit) = flow {
                    if let Some(sel) = exit.when {
                        self.merge(sel, exit.values, env, edge, s)?;
                    } else {
                        *env = exit.values;
                    }
                }
            }
            S::Empty => {}
            S::Block(body) => {
                for &sub in body {
                    if let Some(mut later) = self.execute(sub, env, edge, depth + 1)? {
                        if let Some(Exit {
                            when: Some(earlier),
                            values,
                        }) = exits
                        {
                            self.merge(earlier, values, &mut later.values, edge, s)?;
                            if let Some(test) = later.when {
                                later.when = Some(self.binary(BinaryOp::Or, earlier, test, s)?);
                            }
                        }
                        exits = Some(later);
                        if finished(&exits) {
                            break;
                        }
                    }
                }
            }
            S::Assign { target, value, .. } => {
                let v = self.process_expr(*value, env, edge)?;
                for p in self.d.write_parts(*target)? {
                    let signal = p.signal;
                    let update = self.write_window(env, p, v, edge, s)?;
                    env.insert(signal, Some(update));
                }
            }
            S::If {
                test,
                then_stmt,
                otherwise,
            } => {
                let sel = self.process_expr(*test, env, edge)?;
                let mut yes = env.clone();
                let taken = self.execute(*then_stmt, &mut yes, edge, depth + 1)?;
                if let Some(no) = otherwise {
                    exits = self.execute(*no, env, edge, depth + 1)?;
                }
                exits = self.join(sel, (yes, taken), (env, exits), edge, s)?;
            }
            S::Case {
                selector,
                arms,
                default,
            } => {
                let input = self.process_expr(*selector, env, edge)?;
                let mut choices = vec![];
                for arm in arms {
                    let mut test = None;
                    for &pat in &arm.patterns {
                        let b = self.process_expr(pat, env, edge)?.id;
                        let eq = self.emit(BIT, s, |y| C::Compare {
                            op: CompareOp::Eq,
                            a: input.id,
                            b,
                            y,
                        })?;
                        test = Some(match test {
                            None => eq,
                            Some(prev) => self.binary(BinaryOp::Or, prev, eq, s)?,
                        });
                    }
                    choices.push((test.unwrap(), arm.body));
                }
                let incoming = env.clone();
                if let Some(no) = default {
                    exits = self.execute(*no, env, edge, depth + 1)?;
                } else if self.d.case_covers(*selector, arms)? {
                    // With full coverage the final arm supplies the fallback.
                    // Otherwise keep the incoming environment for no match.
                    exits = self.execute(choices.pop().unwrap().1, env, edge, depth + 1)?;
                }
                for (test, body) in choices.into_iter().rev() {
                    let mut yes = incoming.clone();
                    let taken = self.execute(body, &mut yes, edge, depth + 1)?;
                    exits = self.join(test, (yes, taken), (env, exits), edge, s)?;
                }
            }
        }
        Ok(exits)
    }

    fn join(
        &mut self,
        sel: Value,
        (yes, taken): (Updates, Flow),
        (no, other): (&mut Updates, Flow),
        edge: bool,
        s: &SourceSpan,
    ) -> Result<Flow> {
        // Only continuing arms contribute to a subsequent read. A return
        // path may have different definitely-assigned locals.
        if !finished(&taken) {
            if finished(&other) {
                *no = yes;
            } else {
                self.merge(sel, yes, no, edge, s)?;
            }
        }
        Ok(match (taken, other) {
            (None, None) => None,
            (Some(mut exit), None) => {
                exit.when = Some(self.gate(sel, exit.when, s)?);
                Some(exit)
            }
            (None, Some(mut exit)) => {
                let inv = self.invert(sel, s)?;
                exit.when = Some(self.gate(inv, exit.when, s)?);
                Some(exit)
            }
            (Some(a), Some(mut b)) => {
                self.merge(sel, a.values, &mut b.values, edge, s)?;
                if a.when.is_some() || b.when.is_some() {
                    let one = self.emit(BIT, s, |y| C::Const {
                        bits: "1".into(),
                        y,
                    })?;
                    b.when =
                        Some(self.mux(sel, a.when.unwrap_or(one), b.when.unwrap_or(one), s)?);
                }
                Some(b)
            }
        })
    }
    // Merge a static packed write with the last pending value. For an
    // enabled nonblocking update, the disabled path still contains old Q.
    fn write_window(
        &mut self,
        env: &mut Updates,
        p: WritePart,
        rhs: Value,
        edge: bool,
        s: &SourceSpan,
    ) -> Result<Update> {
        let signal = self.d.signal(p.signal)?;
        let edge = edge && signal.kind != SignalKind::Temporary;
        let ty = self.ty(signal.ty)?;
        if p.width == ty.width {
            return Ok(Update {
                data: self.part(rhs, p.rhs_offset, ty, s)?,
                enable: None,
                defined: None,
            });
        }
        let (old, mut defined) = match env.remove(&p.signal).flatten() {
            Some(u) => {
                let prior = match u.enable {
                    Some(en) => self.mux(en, u.data, self.signals[&p.signal], s)?,
                    None => u.data,
                };
                (prior, u.defined)
            }
            None if edge => (self.signals[&p.signal], None),
            None => {
                // Placeholder bits may never reach an observable read.
                let data = self.emit(ty, s, |y| C::Const {
                    bits: "0".repeat(ty.width as usize),
                    y,
                })?;
                (data, Some(vec![false; ty.width as usize]))
            }
        };
        let lo = p.target_offset;
        let hi = lo + p.width;
        if let Some(mask) = &mut defined {
            mask[lo as usize..hi as usize].fill(true);
            if mask.iter().all(|b| *b) {
                defined = None;
            }
        }
        let mut parts = Vec::with_capacity(3);
        if hi < ty.width {
            parts.push(self.slice(old, hi, ty.width - hi, s)?.id);
        }
        parts.push(self.part(rhs, p.rhs_offset, unsigned(p.width), s)?.id);
        if lo > 0 {
            parts.push(self.slice(old, 0, lo, s)?.id);
        }
        let data = self.emit(unsigned(ty.width), s, |y| C::Concat { parts, y })?;
        Ok(Update {
            data: self.part(data, 0, ty, s)?,
            enable: None,
            defined,
        })
    }
    fn invert(&mut self, v: Value, s: &SourceSpan) -> Result<Value> {
        self.emit(BIT, s, |y| C::Unary {
            op: UnaryOp::Not,
            a: v.id,
            y,
        })
    }
    fn gate(&mut self, v: Value, en: Option<Value>, s: &SourceSpan) -> Result<Value> {
        match en {
            None => Ok(v),
            Some(e) => self.binary(BinaryOp::And, v, e, s),
        }
    }
    fn merge(
        &mut self,
        sel: Value,
        yes: Updates,
        no: &mut Updates,
        edge: bool,
        s: &SourceSpan,
    ) -> Result<()> {
        let keys: Set<_> = yes.keys().chain(no.keys()).copied().collect();
        for id in keys {
            let t = yes.get(&id).cloned().flatten();
            let f = no.remove(&id).flatten();
            let update = match (t, f) {
                (Some(a), Some(b)) => {
                    let data = self.mux(sel, a.data, b.data, s)?;
                    let enable = if a.enable == b.enable {
                        a.enable
                    } else {
                        let one = self.emit(BIT, s, |y| C::Const {
                            bits: "1".into(),
                            y,
                        })?;
                        Some(self.mux(sel, a.enable.unwrap_or(one), b.enable.unwrap_or(one), s)?)
                    };
                    let defined = match (a.defined, b.defined) {
                        (Some(mut left), Some(right)) => {
                            for (x, y) in left.iter_mut().zip(right) {
                                *x &= y;
                            }
                            Some(left)
                        }
                        (left, right) => left.or(right),
                    };
                    Some(Update {
                        data,
                        enable,
                        defined,
                    })
                }
                (Some(u), None) | (None, Some(u))
                    if edge && self.d.signal(id)?.kind != SignalKind::Temporary =>
                {
                    let permit = if yes.get(&id).is_some_and(Option::is_some) {
                        sel
                    } else {
                        self.invert(sel, s)?
                    };
                    Some(Update {
                        enable: Some(self.gate(permit, u.enable, s)?),
                        ..u
                    })
                }
                _ => None,
            };
            no.insert(id, update);
        }
        Ok(())
    }
    fn guard(&self, id: ExprId) -> Result<(ExprId, Polarity)> {
        let high = Polarity::High;
        let low = Polarity::Low;
        match self.d.expr(id)?.kind {
            X::Unary(UnaryOp::LogicalNot | UnaryOp::Not, a)
                if self.ty(self.d.expr(a)?.ty)? == BIT =>
            {
                return Ok((a, low))
            }
            X::Compare(op @ (CompareOp::Eq | CompareOp::Ne), a, b) => {
                for (mut test, lit) in [(a, b), (b, a)] {
                    let X::Bits(c) = self.d.expr(lit)?.kind else {
                        continue;
                    };
                    let bits = self.d.constant(c)?.bits();
                    if bits.trim_start_matches('0').len() > 1 {
                        continue;
                    }
                    while let X::Convert(
                        Step {
                            op: Conversion::ZeroExtend | Conversion::Reinterpret,
                            ..
                        },
                        base,
                    ) = self.d.expr(test)?.kind
                    {
                        test = base
                    }
                    if self.ty(self.d.expr(test)?.ty)? == BIT {
                        return Ok((
                            test,
                            if bits.ends_with('1') == (op == CompareOp::Eq) {
                                high
                            } else {
                                low
                            },
                        ));
                    }
                }
            }
            _ => {}
        }
        Ok((id, high))
    }
    fn control(&self, id: ExprId) -> Result<Option<Wire>> {
        Ok(match self.d.expr(id)?.kind {
            X::Read(sig) => self.controls.get(&sig).copied(),
            _ => None,
        })
    }
    fn constants(&self, id: StmtId) -> Result<Option<Resets>> {
        let mut todo = vec![id];
        let mut out = Map::new();
        while let Some(id) = todo.pop() {
            match &self.d.stmt(id)?.kind {
                S::Block(body) => todo.extend(body.iter().rev()),
                S::Assign { target, value, .. } => {
                    let X::Bits(c) = self.d.expr(*value)?.kind else {
                        return Ok(None);
                    };
                    let bits = self.d.constant(c)?.bits();
                    for p in self.d.write_parts(*target)? {
                        if self.d.signal(p.signal)?.kind == SignalKind::Temporary
                            || p.width != self.signals[&p.signal].ty.width
                        {
                            return Ok(None);
                        }
                        let end = bits.len() - p.rhs_offset as usize;
                        out.insert(p.signal, bits[end - p.width as usize..end].into());
                    }
                }
                _ => return Ok(None),
            }
        }
        Ok((!out.is_empty()).then_some(out))
    }
    fn sequential(&mut self, p: &Process, s: &SourceSpan) -> Result<()> {
        let body = self.single(p.body)?;
        let asynchronous = p.events.len() == 2;
        let mut candidate = body;
        let mut prefix = &[][..];
        if let (false, false, S::Block(stmts)) = (
            asynchronous,
            self.contract.is_empty(),
            &self.d.stmt(body)?.kind,
        ) {
            if let Some((&last, prior)) = stmts.split_last() {
                if let S::If {
                    test,
                    otherwise: None,
                    ..
                } = self.d.stmt(last)?.kind
                {
                    let (guard, active) = self.guard(test)?;
                    if self
                        .control(guard)?
                        .is_some_and(|v| self.contract.contains(&(v, active)))
                    {
                        candidate = last;
                        prefix = prior;
                    }
                }
            }
        }
        let mut normal = Some(body);
        let mut resets = Map::new();
        let mut clock = &p.events[0];
        if let S::If {
            test,
            then_stmt,
            otherwise,
        } = self.d.stmt(candidate)?.kind
        {
            if let Some(values) = self
                .constants(then_stmt)?
                .filter(|_| asynchronous || otherwise.is_some() || !prefix.is_empty())
            {
                let (guard, active) = self.guard(test)?;
                let (kind, rst) = if asynchronous {
                    let ctrl = self.control(guard)?;
                    let mut event = &p.events[1];
                    if ctrl.is_some() && self.controls.get(&clock.signal).copied() == ctrl {
                        std::mem::swap(&mut clock, &mut event);
                    }
                    let reset = self
                        .controls
                        .get(&event.signal)
                        .copied()
                        .filter(|v| {
                            Some(*v) == ctrl
                                && Some(v) != self.controls.get(&clock.signal)
                                && (event.edge == Edge::Posedge) == (active == Polarity::High)
                        })
                        .ok_or_else(|| {
                            error(
                                "E_RESET",
                                s,
                                "reset guard must match a distinct asynchronous event",
                            )
                        })?;
                    (ResetKind::Async, reset)
                } else {
                    (
                        ResetKind::Sync,
                        self.control(guard)?
                            .map_or_else(|| self.expr(guard, &Map::new()).map(|x| x.id), Ok)?,
                    )
                };
                for (id, value) in values {
                    resets.insert(
                        id,
                        Reset {
                            kind,
                            rst,
                            active,
                            value,
                        },
                    );
                }
                normal = otherwise;
            }
        }
        if asynchronous && resets.is_empty() {
            return Err(error("E_RESET", s, "expected outer constant reset branch"));
        }
        let clk = *self
            .controls
            .get(&clock.signal)
            .ok_or_else(|| error("E_CLOCK", s, "expected direct unsigned one-bit top input"))?;
        let mut updates = Map::new();
        if !resets.is_empty() {
            for &stmt in prefix {
                self.execute(stmt, &mut updates, true, 0)?;
            }
        }
        if let Some(id) = normal {
            self.execute(id, &mut updates, true, 0)?;
        }
        for id in resets.keys() {
            updates.entry(*id).or_insert(Some(Update {
                data: self.signals[id],
                enable: None,
                defined: None,
            }));
        }
        for (id, u) in updates {
            if self.d.signal(id)?.kind == SignalKind::Temporary {
                continue;
            }
            let mut u = u.unwrap();
            let reset = resets.get(&id).cloned();
            if reset.is_none() && prefix.is_empty() {
                if asynchronous {
                    return Err(error("E_RESET", s, "missing asynchronous reset value"));
                }
                if let Some(r) = resets.values().next() {
                    let mut permit = Value { id: r.rst, ty: BIT };
                    if r.active == Polarity::High {
                        permit = self.invert(permit, s)?;
                    }
                    u.enable = Some(self.gate(permit, u.enable, s)?);
                }
            }
            self.cell(
                C::Dff {
                    q: self.signals[&id].id,
                    d: u.data.id,
                    en: u.enable.map(|e| e.id),
                    reset,
                    clk,
                    clk_edge: clock.edge,
                },
                s,
            )?;
        }
        Ok(())
    }
}
