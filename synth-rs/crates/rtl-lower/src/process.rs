use super::*;
use ir::{Reset, ResetKind};

#[derive(Clone, Copy)]
pub(super) struct Update {
    pub data: Value,
    enable: Option<Value>,
}
// Missing key = external signal. None = local without a definite value.
pub(super) type Updates = Map<SignalId, Option<Update>>;
type Resets = Map<SignalId, String>;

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
                S::Empty => {}
                S::Assign { target, .. } => {
                    for p in self.d.write_parts(*target)? {
                        let sig = self.d.signal(p.signal)?;
                        if sig.kind != SignalKind::Variable
                            || p.index.is_some()
                            || self.ty(sig.ty)?.width != p.width
                        {
                            return Err(error(
                                "E_UNSUPPORTED",
                                s,
                                "procedural target must be a whole variable",
                            ));
                        }
                        targets.insert(p.signal, None);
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
            let value =
                u.ok_or_else(|| error("E_LATCH", s, "incomplete combinational assignment"))?;
            self.drive(self.signals[&id].id, value.data, s)?;
        }
        Ok(())
    }
    fn execute(&mut self, id: StmtId, env: &mut Updates, edge: bool, depth: usize) -> Result<()> {
        let stmt = self.d.stmt(id)?;
        let s = self.d.span(stmt.span)?;
        if depth > 128 {
            return Err(error("E_LIMIT", s, "process nesting limit"));
        }
        let empty = Map::new();
        let reads = if edge { &empty } else { &*env };
        match &stmt.kind {
            S::Empty => {}
            S::Block(body) => {
                for &sub in body {
                    self.execute(sub, env, edge, depth + 1)?;
                }
            }
            S::Assign { target, value, .. } => {
                let v = self.expr(*value, reads)?;
                for p in self.d.write_parts(*target)? {
                    let data = self.part(v, p.rhs_offset, self.signals[&p.signal].ty, s)?;
                    env.insert(p.signal, Some(Update { data, enable: None }));
                }
            }
            S::If {
                test,
                then_stmt,
                otherwise,
            } => {
                let sel = self.expr(*test, reads)?;
                let mut yes = env.clone();
                self.execute(*then_stmt, &mut yes, edge, depth + 1)?;
                if let Some(no) = otherwise {
                    self.execute(*no, env, edge, depth + 1)?;
                }
                self.merge(sel, yes, env, edge, s)?;
            }
            S::Case {
                selector,
                arms,
                default,
            } => {
                let input = self.expr(*selector, reads)?;
                let mut choices = vec![];
                let mut covered = Set::new();
                let mut domain = *selector;
                // Undo widening steps in reverse so unreachable labels cannot
                // fill a coverage gap, even across mixed extension chains.
                let mut extensions = vec![];
                while let X::Convert(step, a) = self.d.expr(domain)?.kind {
                    if step.op == Conversion::Truncate {
                        break;
                    }
                    if step.op != Conversion::Reinterpret {
                        extensions.push((
                            self.ty(self.d.expr(a)?.ty)?.width as usize,
                            step.op == Conversion::SignExtend,
                        ));
                    }
                    domain = a;
                }
                let width = self.ty(self.d.expr(domain)?.ty)?.width;
                for arm in arms {
                    let mut test = None;
                    for &pat in &arm.patterns {
                        if let X::Bits(c) = self.d.expr(pat)?.kind {
                            let mut bits = self.d.constant(c)?.bits();
                            if extensions.iter().all(|&(w, sign)| {
                                let (hi, lo) = bits.split_at(bits.len() - w);
                                bits = lo;
                                let pad = if sign && lo.starts_with('1') {
                                    b'1'
                                } else {
                                    b'0'
                                };
                                hi.bytes().all(|b| b == pad)
                            }) {
                                covered.insert(bits);
                            }
                        }
                        let b = self.expr(pat, reads)?.id;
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
                    self.execute(*no, env, edge, depth + 1)?;
                } else if !edge {
                    if 1usize.checked_shl(width) != Some(covered.len()) {
                        return Err(error("E_LATCH", s, "case does not cover selector domain"));
                    }
                    self.execute(choices.pop().unwrap().1, env, edge, depth + 1)?;
                }
                for (test, body) in choices.into_iter().rev() {
                    let mut yes = incoming.clone();
                    self.execute(body, &mut yes, edge, depth + 1)?;
                    self.merge(test, yes, env, edge, s)?;
                }
            }
        }
        Ok(())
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
            let t = yes.get(&id).copied().flatten();
            let f = no.get(&id).copied().flatten();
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
                    Some(Update { data, enable })
                }
                (Some(u), None) | (None, Some(u)) if edge => {
                    let permit = if t.is_some() {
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
        if let (false, Some(contract), S::Block(stmts)) =
            (asynchronous, self.contract, &self.d.stmt(body)?.kind)
        {
            if let Some((&last, prior)) = stmts.split_last() {
                if let S::If {
                    test,
                    otherwise: None,
                    ..
                } = self.d.stmt(last)?.kind
                {
                    let (guard, active) = self.guard(test)?;
                    if self.control(guard)?.map(|v| (v, active)) == Some(contract) {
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
            }));
        }
        for (id, u) in updates {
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
