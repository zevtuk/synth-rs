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
type Targets = Map<SignalId, Vec<std::ops::Range<u32>>>;
// Each entry pairs a normalized LSB offset with the lane Q wire.
type Registers = Map<SignalId, Vec<(u32, Value)>>;
type Resets = Map<SignalId, String>;

struct Plan<'a> {
    process: &'a Process,
    targets: Targets,
    regs: Registers,
}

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
    // Discover shared words before allocating wires. A lone combinational
    // writer still has to define the entire word.
    pub(super) fn split_combinational(
        &self,
        inst: &Instance,
        split: &mut Set<SignalId>,
    ) -> Result<()> {
        let mut seen = Set::new();
        for &id in &inst.processes {
            let p = self.d.process(id)?;
            if p.events.is_empty() {
                for sig in self.targets(p.body)?.into_keys() {
                    if !seen.insert(sig) {
                        split.insert(sig);
                    }
                }
            }
        }
        Ok(())
    }
    fn targets(&self, root: StmtId) -> Result<Targets> {
        let mut targets = Targets::new();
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
                        if sig.kind == SignalKind::Net || p.index.is_some() {
                            return Err(error(
                                "E_UNSUPPORTED",
                                s,
                                "expected a packed procedural variable",
                            ));
                        }
                        if sig.kind != SignalKind::Temporary {
                            targets
                                .entry(p.signal)
                                .or_default()
                                .push(p.target_offset..p.target_offset + p.width);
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
                S::CheckedCase { arms, default, .. } | S::Case { arms, default, .. } => {
                    todo.extend(arms.iter().map(|a| a.body));
                    todo.extend(default);
                }
            }
        }
        Ok(targets)
    }
    pub(super) fn processes(&mut self, inst: &Instance) -> Result<()> {
        let mut plans = Vec::new();
        let mut owners = Map::<SignalId, Vec<usize>>::new();
        for (i, &id) in inst.processes.iter().enumerate() {
            let p = self.d.process(id)?;
            let targets = self.targets(p.body)?;
            if !p.events.is_empty() {
                for &sig in targets.keys() {
                    if self.lanes.contains_key(&sig) {
                        return Err(error(
                            "E_MULTIDRIVER",
                            self.d.span(p.span)?,
                            "mixed continuous and clocked drivers",
                        ));
                    }
                    owners.entry(sig).or_default().push(i);
                }
            }
            plans.push(Plan {
                process: p,
                targets,
                regs: Registers::new(),
            });
        }
        for (sig, writers) in owners {
            let whole = self.signals[&sig];
            if let [i] = writers[..] {
                plans[i].regs.insert(sig, vec![(0, whole)]);
                continue;
            }
            // Merge repeated and adjacent writes within one process. Across
            // processes require a disjoint partition of the declared word.
            let mut ranges = vec![];
            for i in writers {
                for r in &plans[i].targets[&sig] {
                    ranges.push((r.start, r.end, i));
                }
            }
            ranges.sort_unstable();
            let mut merged = Vec::<(u32, u32, usize)>::new();
            let mut gap = false;
            for (lo, hi, i) in ranges {
                if let Some((_, end, owner)) = merged.last_mut() {
                    if *owner == i && lo <= *end {
                        *end = hi.max(*end);
                        continue;
                    }
                    if lo < *end {
                        return Err(error(
                            "E_MULTIDRIVER",
                            self.d.span(plans[i].process.span)?,
                            "overlapping clocked register lanes",
                        ));
                    }
                    gap |= lo != *end;
                } else {
                    gap = lo != 0;
                }
                merged.push((lo, hi, i));
            }
            let span = self.d.span(self.d.signal(sig)?.span)?;
            if gap || merged.last().unwrap().1 != whole.ty.width {
                return Err(error(
                    "E_UNDRIVEN",
                    span,
                    "incomplete clocked register lanes",
                ));
            }
            let mut parts = vec![];
            for (lo, hi, i) in merged.into_iter().rev() {
                let q = self.wire(format!("$reg{}", self.next), unsigned(hi - lo), span)?;
                self.next += 1;
                plans[i].regs.entry(sig).or_default().push((lo, q));
                parts.push(q.id);
            }
            if whole.ty.signed {
                let joined =
                    self.emit(unsigned(whole.ty.width), span, |y| C::Concat { parts, y })?;
                let signed = self.part(joined, 0, whole.ty, span)?;
                self.drive(whole.id, signed, span)?;
            } else {
                self.cell(C::Concat { parts, y: whole.id }, span)?;
            }
        }
        for Plan {
            process: p,
            targets,
            regs,
        } in plans
        {
            let s = self.d.span(p.span)?;
            if p.kind == ProcessKind::AlwaysLatch {
                continue;
            }
            if p.events.is_empty() {
                self.combinational(p, s, targets)?;
            } else {
                self.sequential(p, s, &regs)?;
            }
        }
        Ok(())
    }
    fn combinational(&mut self, p: &Process, s: &SourceSpan, targets: Targets) -> Result<()> {
        let mut env = Updates::new();
        for (id, ranges) in targets {
            env.insert(id, None);
            if self.lanes.contains_key(&id) {
                self.owned
                    .insert(id, ranges.into_iter().flatten().collect());
            }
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
            let latch = || error("E_LATCH", s, "incomplete combinational assignment");
            let value = u.ok_or_else(latch)?;
            if let Some(bits) = self.owned.remove(&id) {
                for i in bits {
                    if value.defined.as_ref().is_some_and(|mask| !mask[i as usize]) {
                        return Err(latch());
                    }
                    let bit = self.slice(value.data, i, 1, s)?;
                    let lane = self.lane(id, i)?;
                    self.drive(lane, bit, s)?;
                }
            } else {
                if value.defined.is_some() {
                    return Err(latch());
                }
                self.drive(self.signals[&id].id, value.data, s)?;
            }
        }
        Ok(())
    }
    // Attach a condition only to obligations created inside this branch.
    // Keep the actual wire selected before any blocking writes in its body.
    fn guard_cases(&mut self, start: usize, wire: Wire, taken: bool) {
        for case in &mut self.cases[start..] {
            case.path.push((wire, taken));
        }
    }

    fn execute(&mut self, id: StmtId, env: &mut Updates, edge: bool, depth: usize) -> Result<Flow> {
        let stmt = self.d.stmt(id)?;
        let s = self.d.span(stmt.span)?;
        if depth > 128 {
            return Err(error("E_LIMIT", s, "process nesting limit"));
        }
        let mut exits: Flow = None;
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
                    let start = self.cases.len();
                    let flow = self.execute(sub, env, edge, depth + 1)?;
                    if let Some(earlier) = exits.as_ref().and_then(|e| e.when) {
                        self.guard_cases(start, earlier.id, false);
                    }
                    if let Some(mut later) = flow {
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
                let start = self.cases.len();
                let taken = self.execute(*then_stmt, &mut yes, edge, depth + 1)?;
                self.guard_cases(start, sel.id, true);
                if let Some(no) = otherwise {
                    let start = self.cases.len();
                    exits = self.execute(*no, env, edge, depth + 1)?;
                    self.guard_cases(start, sel.id, false);
                }
                exits = self.join(sel, (yes, taken), (env, exits), edge, s)?;
            }
            S::CheckedCase {
                selector,
                arms,
                default,
                ..
            }
            | S::Case {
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
                // Matches use the incoming procedural environment, including
                // preceding blocking writes. Check distinct arms, not labels.
                let mut require_coverage = false;
                if let S::CheckedCase { check, .. } = stmt.kind {
                    require_coverage = check != CaseCheck::Unique0 && default.is_none();
                    let exclusive = check != CaseCheck::Priority && choices.len() > 1;
                    if exclusive || require_coverage {
                        self.cases.push(cases::Obligation {
                            span: s.clone(),
                            exclusive,
                            coverage: require_coverage,
                            path: vec![],
                            arms: arms
                                .iter()
                                .map(|a| self.d.span(a.span).cloned())
                                .collect::<Result<_>>()?,
                            matches: choices.iter().map(|(value, _)| value.id).collect(),
                        });
                    }
                }
                // Lower in reverse mux order. Each earlier match excludes
                // every later arm and the default, never the parent check.
                let nested = self.cases.len();
                let incoming = env.clone();
                if let Some(no) = default {
                    exits = self.execute(*no, env, edge, depth + 1)?;
                } else if require_coverage || self.d.case_covers(*selector, arms)? {
                    // With full coverage the final arm supplies the fallback.
                    // Otherwise keep the incoming environment for no match.
                    let (test, body) = choices.pop().unwrap();
                    exits = self.execute(body, env, edge, depth + 1)?;
                    self.guard_cases(nested, test.id, true);
                }
                for (test, body) in choices.into_iter().rev() {
                    let mut yes = incoming.clone();
                    self.guard_cases(nested, test.id, false);
                    let start = self.cases.len();
                    let taken = self.execute(body, &mut yes, edge, depth + 1)?;
                    self.guard_cases(start, test.id, true);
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
    pub(super) fn guard(&self, id: ExprId) -> Result<(ExprId, Polarity)> {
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
    pub(super) fn control(&self, id: ExprId) -> Result<Option<Wire>> {
        Ok(match self.d.expr(id)?.kind {
            X::Read(sig) => self.controls.get(&sig).copied(),
            _ => None,
        })
    }
    fn constants(&self, id: StmtId, regs: &Registers) -> Result<Option<Resets>> {
        let mut todo = vec![id];
        let mut out = Resets::new();
        while let Some(id) = todo.pop() {
            match &self.d.stmt(id)?.kind {
                S::Block(body) => todo.extend(body.iter().rev()),
                S::Assign { target, value, .. } => {
                    let X::Bits(c) = self.d.expr(*value)?.kind else {
                        return Ok(None);
                    };
                    let bits = self.d.constant(c)?.bits();
                    for p in self.d.write_parts(*target)? {
                        if !regs.contains_key(&p.signal) {
                            return Ok(None);
                        }
                        let width = self.signals[&p.signal].ty.width as usize;
                        let word = out.entry(p.signal).or_insert_with(|| "?".repeat(width));
                        let end = bits.len() - p.rhs_offset as usize;
                        let dst = width - p.target_offset as usize;
                        word.replace_range(
                            dst - p.width as usize..dst,
                            &bits[end - p.width as usize..end],
                        );
                    }
                }
                _ => return Ok(None),
            }
        }
        // A reset must define every bit owned by this process. Unowned
        // positions never reach a DFF. Partial sync resets use normal logic.
        for (sig, bits) in &out {
            for &(lo, q) in &regs[sig] {
                let end = bits.len() - lo as usize;
                if bits[end - q.ty.width as usize..end].contains('?') {
                    return Ok(None);
                }
            }
        }
        Ok((!out.is_empty()).then_some(out))
    }
    fn sequential(&mut self, p: &Process, s: &SourceSpan, regs: &Registers) -> Result<()> {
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
                .constants(then_stmt, regs)?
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
            .or_else(|| self.gated.get(&clock.signal))
            .ok_or_else(|| error("E_CLOCK", s, "expected direct unsigned one-bit top input"))?;
        let mut updates = Map::new();
        if !resets.is_empty() {
            for &stmt in prefix {
                self.execute(stmt, &mut updates, true, 0)?;
            }
        }
        if let Some(id) = normal {
            let start = self.cases.len();
            self.execute(id, &mut updates, true, 0)?;
            // Reset inference removes the outer if from the normal body.
            if let Some(r) = resets.values().next() {
                self.guard_cases(start, r.rst, r.active == Polarity::Low);
            }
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
            let reset = resets.get(&id);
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
            for &(lo, q) in &regs[&id] {
                let d = self.part(u.data, lo, q.ty, s)?;
                let reset = reset.map(|r| {
                    let end = r.value.len() - lo as usize;
                    Reset {
                        value: r.value[end - q.ty.width as usize..end].into(),
                        ..*r
                    }
                });
                if self.gated.contains_key(&clock.signal) {
                    self.gated_consumers
                        .insert(q.id, (self.signals[&clock.signal].id, clock.edge));
                }
                self.cell(
                    C::Dff {
                        q: q.id,
                        d: d.id,
                        en: u.enable.map(|e| e.id),
                        reset,
                        clk,
                        clk_edge: clock.edge,
                    },
                    s,
                )?;
            }
        }
        Ok(())
    }
}
