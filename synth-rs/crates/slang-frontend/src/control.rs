//! Expanded loops use blocking temporaries, even in a clocked process.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Flags {
    running: SignalId,
    active: SignalId,
}

// A nested loop consumes its own jumps.
fn jumps(n: &Node) -> bool {
    match n.tag.as_str() {
        "loop" => false,
        "break" | "continue" => true,
        _ => n.children.iter().any(jumps),
    }
}

impl Import {
    pub(super) fn local(&mut self, owner: InstanceId, n: &Node, s: SpanId) -> Result<StmtId> {
        let ty = self.ty(n, s)?;
        let id = self
            .d
            .add_signal(owner, &n.text, SignalKind::Temporary, ty, None, s)?;
        self.signals.insert(n.text.clone(), id);
        let kind = if let Some(init) = n.children.first() {
            let target = self.d.add_lvalue(ty, Target::Signal(id), s)?;
            S::Assign {
                kind: AssignmentKind::Blocking,
                target,
                value: self.assignment_value(target, init)?,
            }
        } else {
            S::Empty
        };
        self.d.add_stmt(owner, kind, s)
    }

    fn set_flag(&mut self, id: SignalId, on: bool, s: SpanId) -> Result<StmtId> {
        let signal = self.d.signal(id)?;
        let (ty, owner) = (signal.ty, signal.owner);
        let target = self.d.add_lvalue(ty, Target::Signal(id), s)?;
        let c = self.d.add_constant(ty, if on { "1" } else { "0" }, s)?;
        let value = self.d.add_expr(ty, ExprKind::Bits(c), s)?;
        self.d.add_stmt(
            owner,
            S::Assign {
                kind: AssignmentKind::Blocking,
                target,
                value,
            },
            s,
        )
    }

    fn enabled(&mut self, id: SignalId, then_stmt: StmtId, s: SpanId) -> Result<StmtId> {
        let signal = self.d.signal(id)?;
        let (ty, owner) = (signal.ty, signal.owner);
        let test = self.d.add_expr(ty, ExprKind::Read(id), s)?;
        self.d.add_stmt(
            owner,
            S::If {
                test,
                then_stmt,
                otherwise: None,
            },
            s,
        )
    }

    pub(super) fn unroll(&mut self, owner: InstanceId, n: &Node, s: SpanId) -> Result<StmtId> {
        if !n.children.iter().any(jumps) {
            return self.sequence(owner, &n.children, s);
        }
        let bit = self.d.add_packed(1, false, &[], s)?;
        let mut flag = |name: &str| {
            let name = format!("$loop${}${name}", self.d.instance(owner)?.signals.len());
            self.d
                .add_signal(owner, &name, SignalKind::Temporary, bit, None, s)
        };
        let running = flag("running")?;
        let active = flag("active")?;
        self.loops.push(Flags { running, active });
        let mut body = vec![self.set_flag(running, true, s)?];
        for (index, item) in n.children.iter().enumerate() {
            let start = self.set_flag(active, true, s)?;
            let stmt = self.statement(owner, item)?;
            let iteration = self.d.add_stmt(owner, S::Block(vec![start, stmt]), s)?;
            body.push(if index == 0 {
                iteration
            } else {
                self.enabled(running, iteration, s)?
            });
        }
        self.loops.pop();
        self.d.add_stmt(owner, S::Block(body), s)
    }

    pub(super) fn jump(&mut self, owner: InstanceId, n: &Node, s: SpanId) -> Result<StmtId> {
        let Some(&Flags { active, running }) = self.loops.last() else {
            return Err(self.unsupported(n));
        };
        let stop = self.set_flag(active, false, s)?;
        if n.tag == "continue" {
            return Ok(stop);
        }
        let exit = self.set_flag(running, false, s)?;
        self.d.add_stmt(owner, S::Block(vec![stop, exit]), s)
    }

    pub(super) fn sequence(
        &mut self,
        owner: InstanceId,
        items: &[Node],
        s: SpanId,
    ) -> Result<StmtId> {
        // Group the remaining statements under one test after each possible
        // jump. This keeps definitions and uses on the same path.
        let mut groups = vec![vec![]];
        for (index, item) in items.iter().enumerate() {
            groups
                .last_mut()
                .unwrap()
                .push(self.statement(owner, item)?);
            if !self.loops.is_empty() && index + 1 < items.len() && jumps(item) {
                groups.push(vec![]);
            }
        }
        let mut tail = self.d.add_stmt(owner, S::Block(groups.pop().unwrap()), s)?;
        while let Some(mut group) = groups.pop() {
            group.push(self.enabled(self.loops.last().unwrap().active, tail, s)?);
            tail = self.d.add_stmt(owner, S::Block(group), s)?;
        }
        Ok(tail)
    }

    fn decision_error(&mut self, n: &Node, reason: &str) -> IrError {
        let mut err = self.unsupported(n);
        err.message = format!("{} {} {reason}", n.text, n.tag);
        err
    }

    pub(super) fn case_label(
        &mut self,
        selector: ExprId,
        label: &Node,
        out: &mut Vec<ExprId>,
    ) -> Result<()> {
        if label.tag == "mask" {
            return self.masked_labels(label, self.d.expr(selector)?.ty, out);
        }
        if label.tag != "case_range" {
            out.push(self.expr(label)?);
            return Ok(());
        }
        let ty = self.d.expr(selector)?.ty;
        let Type::Packed(p) = self.d.ty(ty)? else {
            return Err(self.unsupported(label));
        };
        let width = p.width();
        if width > 64
            || label
                .children
                .iter()
                .any(|n| n.width != width || n.signed != p.signed)
        {
            return Err(self.unsupported(label));
        }
        let bound = |n: &Node| {
            if n.tag != "bits" {
                return None;
            }
            let raw = i128::from_str_radix(&n.text, 2).ok()?;
            Some(if n.signed && n.text.starts_with('1') {
                raw - (1i128 << width)
            } else {
                raw
            })
        };
        let (Some(lo), Some(hi)) = (bound(&label.children[0]), bound(&label.children[1])) else {
            return Err(self.unsupported(label));
        };
        if hi < lo {
            return Err(self.unsupported(label));
        }
        if hi - lo >= (16384 - self.expansions) as i128 {
            let mut err = self.unsupported(label);
            err.code = "E_LIMIT";
            err.message = "case range expansion limit".into();
            return Err(err);
        }
        self.expansions += (hi - lo + 1) as usize;
        let span = self.span(label)?;
        for i in lo..=hi {
            let value = i & ((1i128 << width) - 1);
            let bits = format!("{value:0w$b}", w = width as usize);
            let c = self.d.add_constant(ty, &bits, span)?;
            out.push(self.d.add_expr(ty, ExprKind::Bits(c), span)?);
        }
        Ok(())
    }

    pub(super) fn check_case(
        &mut self,
        n: &Node,
        selector: ExprId,
        arms: &[Arm],
        default: bool,
    ) -> Result<Option<CaseCheck>> {
        if n.text == "None" {
            return Ok(None);
        }
        let mut needs_proof = false;
        let mut seen = HashMap::new();
        for (index, arm) in arms.iter().enumerate() {
            for &pattern in &arm.patterns {
                let ExprKind::Bits(c) = self.d.expr(pattern)?.kind else {
                    needs_proof = true;
                    continue;
                };
                if seen
                    .insert(self.d.constant(c)?.bits(), index)
                    .is_some_and(|i| i != index)
                    && n.text != "Priority"
                {
                    needs_proof = true;
                }
            }
        }
        // Constant labels can also need a path proof. A guard can rule
        // out duplicate values or restrict the reachable selector domain.
        if needs_proof
            || (n.text != "Unique0" && !default && !self.d.case_covers(selector, arms)?)
        {
            return Ok(Some(match n.text.as_str() {
                "Unique" => CaseCheck::Unique,
                "Unique0" => CaseCheck::Unique0,
                "Priority" => CaseCheck::Priority,
                _ => return Err(self.unsupported(n)),
            }));
        }
        Ok(None)
    }

    pub(super) fn check_if(&mut self, n: &Node) -> Result<()> {
        if n.text == "None" {
            return Ok(());
        }
        let mut branch = n;
        let mut values = HashSet::new();
        let mut key = None;
        let mut width = 0;
        let mut disjoint = true;
        let mut count = 0;
        let fallback = loop {
            count += 1;
            let cond = &branch.children[0];
            if cond.tag == "binary"
                && matches!(cond.text.as_str(), "Equality" | "CaseEquality")
                && cond.children[0].tag == "ref"
                && cond.children[1].tag == "bits"
            {
                let lhs = &cond.children[0];
                width = lhs.width;
                disjoint &= *key.get_or_insert(&lhs.text) == &lhs.text
                    && values.insert(&cond.children[1].text);
            } else {
                disjoint = false
            }
            match branch.children.get(2) {
                Some(other) if other.tag == "if" => branch = other,
                other => break other.is_some(),
            }
        };
        if n.text != "Priority" && count > 1 && !disjoint {
            return Err(self.decision_error(n, "cannot prove disjoint conditions"));
        }
        if n.text != "Unique0"
            && !fallback
            && !(disjoint && 1usize.checked_shl(width) == Some(values.len()))
        {
            return Err(self.decision_error(n, "requires full coverage or else"));
        }
        Ok(())
    }
}
