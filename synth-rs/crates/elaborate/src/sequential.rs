//! Nonblocking assignments schedule updates. All reads see the pre-edge state.
use crate::{
    lower::{Env, Lower, Value},
    ElaborateError as Error, Result, Type,
};
use ir::{CellKind, Polarity, Reset, ResetKind, SignalId};
use std::collections::BTreeMap;
use sv_frontend::{
    ast::{Always, AlwaysKind, BinaryOp, Edge, Expr, ExprKind as E, Stmt, StmtKind as S, UnaryOp},
    SourceSpan,
};

#[derive(Clone, Copy)]
struct Update {
    data: Value,
    enable: Option<Value>,
}
type Updates = BTreeMap<SignalId, Update>;

pub(crate) fn unparen<'a>(mut expr: &'a Expr<'a>) -> &'a Expr<'a> {
    while let E::Paren(inner) = &expr.kind {
        expr = inner;
    }
    expr
}
impl Lower {
    fn guard<'a>(&self, condition: &'a Expr<'a>) -> Result<(&'a Expr<'a>, Polarity)> {
        let expr = unparen(condition);
        if let E::Unary { op, operand } = &expr.kind {
            if matches!(op.kind, UnaryOp::LogicalNot | UnaryOp::BitNot) {
                return Ok((unparen(operand), Polarity::Low));
            }
        }
        if let E::Binary { op, lhs, rhs } = &expr.kind {
            if matches!(op.kind, BinaryOp::Eq | BinaryOp::Ne) {
                for (test, level) in [(lhs, rhs), (rhs, lhs)] {
                    let test = unparen(test);
                    if matches!(test.kind, E::Ident(_))
                        && self.scope.analyze(test, None)?.ty == Type::BIT
                    {
                        let value = self.scope.analyze(level, None)?;
                        if let Some(v) = value.constant {
                            // Only strip comparisons against an exact 0 or 1.
                            if v.ty().width == 1 || v.raw.bits() <= 1 {
                                let high = v.truth() == (op.kind == BinaryOp::Eq);
                                return Ok((
                                    test,
                                    if high { Polarity::High } else { Polarity::Low },
                                ));
                            }
                        }
                    }
                }
            }
        }
        Ok((expr, Polarity::High))
    }

    fn control(&self, name: &str, s: &SourceSpan, code: &'static str) -> Result<Value> {
        self.signals
            .get(name)
            .copied()
            .filter(|v| v.ty == Type::BIT && self.inputs.contains(&v.id))
            .ok_or_else(|| {
                Error::at(
                    code,
                    s,
                    format!("{name} must resolve directly to an unsigned one-bit top input"),
                )
            })
    }

    fn trailing_override<'a, 's>(
        &self,
        body: &'s Stmt<'a>,
    ) -> Result<(&'s Stmt<'a>, &'s [Stmt<'a>])> {
        let ordinary = (body, &[][..]);
        let (Some(contract), S::Block(stmts)) = (self.reset_contract, &body.kind) else {
            return Ok(ordinary);
        };
        let Some((last, earlier)) = stmts.split_last() else {
            return Ok(ordinary);
        };
        let S::If {
            condition,
            else_branch: None,
            ..
        } = &last.kind
        else {
            return Ok(ordinary);
        };
        let (test, active) = self.guard(condition)?;
        if let E::Ident(n) = test.kind {
            if self
                .signals
                .get(n)
                .is_some_and(|v| (v.id, active) == contract)
            {
                return Ok((last, earlier));
            }
        }
        Ok(ordinary)
    }

    pub fn sequential(&mut self, p: &Always<'_>) -> Result<()> {
        let AlwaysKind::Ff {
            edge,
            sensitivity,
            async_reset,
        } = &p.kind
        else {
            unreachable!()
        };
        let E::Ident(name) = unparen(sensitivity).kind else {
            return Err(Error::at(
                "E_CLOCK",
                &sensitivity.span,
                "derived clocks are unsupported",
            ));
        };
        // For a two-edge list the outer guard identifies the reset.
        // Keep each name, edge and source location together when reversed.
        let mut clock = (name, &sensitivity.span, edge.kind);
        let mut body = p.body.as_ref();
        while let S::Block(stmts) = &body.kind {
            if stmts.len() != 1 {
                break;
            }
            body = &stmts[0];
        }
        let mut resets = BTreeMap::new();
        let mut normal = Some(body);
        // A final independent constant override has priority over every
        // earlier update. Only a direct one-bit input qualifies here.
        let (candidate, mut prefix) = if async_reset.is_none() {
            self.trailing_override(body)?
        } else {
            (body, &[][..])
        };
        if let S::If {
            condition,
            then_branch,
            else_branch,
        } = &candidate.kind
        {
            let (test, active) = self.guard(condition)?;
            let mut constants = BTreeMap::new();
            let fixed = self.reset_values(then_branch, &mut constants)? && !constants.is_empty();
            let reset = if let Some(event) = async_reset {
                if !fixed {
                    return Err(Error::at(
                        "E_RESET",
                        &then_branch.span,
                        "asynchronous reset needs constant nonblocking assignments",
                    ));
                }
                let mut reset_event = (event.signal.kind, &event.signal.span, event.edge.kind);
                if matches!(test.kind, E::Ident(n) if n == clock.0) {
                    std::mem::swap(&mut clock, &mut reset_event);
                }
                let (reset_name, reset_span, reset_edge) = reset_event;
                let expected = if reset_edge == Edge::Posedge {
                    Polarity::High
                } else {
                    Polarity::Low
                };
                if !matches!(test.kind,E::Ident(n) if n==reset_name) || active != expected {
                    return Err(Error::at(
                        "E_RESET",
                        &condition.span,
                        "reset guard must match the asynchronous event and polarity",
                    ));
                }
                let rst = self.control(reset_name, reset_span, "E_RESET")?;
                if self
                    .signals
                    .get(clock.0)
                    .is_some_and(|clk| clk.id == rst.id)
                {
                    return Err(Error::at(
                        "E_RESET",
                        &event.span,
                        "clock and asynchronous reset must be distinct",
                    ));
                }
                Some((ResetKind::Async, rst, active))
            } else if fixed && (else_branch.is_some() || !prefix.is_empty()) {
                // An outer constant-load branch is a synchronous reset. Keep
                // multi-bit conditions intact before reducing to truth.
                let typed = self.scope.analyze(test, None)?;
                let (typed, active) = if typed.ty == Type::BIT {
                    (typed, active)
                } else {
                    (self.scope.analyze(condition, None)?, Polarity::High)
                };
                let v = self.expression(&typed, &Env::new())?;
                Some((ResetKind::Sync, self.truth(v, &condition.span)?, active))
            } else {
                None
            };
            if let Some((kind, rst, active)) = reset {
                normal = else_branch.as_deref();
                for (id, (target, value)) in constants {
                    resets.insert(
                        id,
                        (
                            target,
                            Reset {
                                kind,
                                rst: rst.id,
                                active,
                                value,
                            },
                        ),
                    );
                }
            }
        } else if async_reset.is_some() {
            return Err(Error::at(
                "E_RESET",
                &p.span,
                "missing asynchronous reset guard",
            ));
        }
        let (clock_name, clock_span, clock_edge) = clock;
        let clk = self.control(clock_name, clock_span, "E_CLOCK")?;
        let mut updates = Updates::new();
        // A nonconstant final branch falls back to ordinary scheduling.
        if resets.is_empty() {
            prefix = &[];
        }
        for stmt in prefix {
            self.schedule(stmt, &mut updates)?;
        }
        if let Some(stmt) = normal {
            self.schedule(stmt, &mut updates)?;
        }
        // Registers assigned only in the reset branch otherwise hold.
        for (&id, &(target, _)) in &resets {
            updates.entry(id).or_insert(Update {
                data: target,
                enable: None,
            });
        }
        for (q, mut update) in updates {
            let reset = resets.get(&q).map(|(_, reset)| reset.clone());
            if reset.is_none() && !resets.is_empty() && prefix.is_empty() {
                if async_reset.is_some() {
                    return Err(Error::at(
                        "E_RESET",
                        &p.span,
                        "every asynchronously controlled register needs a reset value",
                    ));
                }
                // The reset arm does not write this variable. Inhibit its update.
                let (_, r) = resets.values().next().unwrap();
                let mut permit = Value {
                    id: r.rst,
                    ty: Type::BIT,
                };
                if r.active == Polarity::High {
                    permit = self.invert(permit, &p.span)?;
                }
                update.enable = Some(self.gate(permit, update.enable, &p.span)?);
            }
            let kind = CellKind::Dff {
                d: update.data.id,
                q,
                clk: clk.id,
                clk_edge: match clock_edge {
                    Edge::Posedge => ir::Edge::Posedge,
                    Edge::Negedge => ir::Edge::Negedge,
                },
                reset,
                en: update.enable.map(|v| v.id),
            };
            self.cell(kind, &p.span)?;
        }
        Ok(())
    }

    fn reset_values(
        &mut self,
        stmt: &Stmt<'_>,
        out: &mut BTreeMap<SignalId, (Value, String)>,
    ) -> Result<bool> {
        match &stmt.kind {
            S::Block(stmts) => {
                for sub in stmts {
                    if !self.reset_values(sub, out)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            S::Assign {
                lhs,
                rhs,
                nonblocking: true,
            } => {
                let mut targets = vec![];
                self.targets(lhs, true, &mut targets)?;
                let (_, value) = self.scope.analyze_assignment(lhs, rhs)?;
                let Some(constant) = value.constant else {
                    return Ok(false);
                };
                let bits = constant.bits();
                let mut pos = 0;
                let mut seen = std::collections::BTreeSet::new();
                for target in targets {
                    if !seen.insert(target.id) {
                        return Err(Error::at(
                            "E_MULTIDRIVER",
                            &lhs.span,
                            "repeated reset target",
                        ));
                    }
                    let end = pos + target.ty.width as usize;
                    out.insert(target.id, (target, bits[pos..end].to_owned()));
                    pos = end;
                }
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    // Keep expression plans and assignment temporaries off the recursive
    // scheduling stack. The deepest process can also be in the last instance.
    fn schedule_write(
        &mut self,
        lhs: &Expr<'_>,
        rhs: &Expr<'_>,
        updates: &mut Updates,
    ) -> Result<()> {
        for (target, data) in self.assign(lhs, rhs, &Env::new(), true)? {
            updates.insert(target.id, Update { data, enable: None });
        }
        Ok(())
    }

    fn scheduled_condition(&mut self, condition: &Expr<'_>) -> Result<Value> {
        let test = self.scope.analyze(condition, None)?;
        let v = self.expression(&test, &Env::new())?;
        self.truth(v, &condition.span)
    }

    fn schedule(&mut self, stmt: &Stmt<'_>, updates: &mut Updates) -> Result<()> {
        match &stmt.kind {
            S::Block(body) => {
                for sub in body {
                    self.schedule(sub, updates)?;
                }
            }
            S::Assign {
                lhs,
                rhs,
                nonblocking: true,
            } => self.schedule_write(lhs, rhs, updates)?,
            S::Assign {
                nonblocking: false, ..
            } => {
                return Err(Error::at(
                    "E_STATE",
                    &stmt.span,
                    "clocked processes require nonblocking assignments",
                ))
            }
            S::If {
                condition,
                then_branch,
                else_branch,
            } => {
                let sel = self.scheduled_condition(condition)?;
                let mut yes = updates.clone();
                self.schedule(then_branch, &mut yes)?;
                if let Some(no) = else_branch {
                    self.schedule(no, updates)?;
                }
                self.merge_updates(sel, yes, updates, &stmt.span)?;
            }
            S::For(_) => {
                return Err(Error::at(
                    "E_UNSUPPORTED",
                    &stmt.span,
                    "loop requires a combinational process",
                ))
            }
            S::Case { selector, items } => {
                let (arms, fallback) =
                    self.case_choices(selector, items, &Env::new(), &stmt.span, true)?;
                let incoming = updates.clone();
                if let Some(item) = fallback {
                    self.schedule(&item.body, updates)?;
                }
                for (test, item) in arms.into_iter().rev() {
                    let mut branch = incoming.clone();
                    self.schedule(&item.body, &mut branch)?;
                    self.merge_updates(test, branch, updates, &item.span)?;
                }
            }
        }
        Ok(())
    }

    fn invert(&mut self, v: Value, s: &SourceSpan) -> Result<Value> {
        self.emit(Type::BIT, s, |y| CellKind::Unary {
            op: ir::UnaryOp::Not,
            a: v.id,
            y,
        })
    }
    fn gate(&mut self, test: Value, en: Option<Value>, s: &SourceSpan) -> Result<Value> {
        if let Some(en) = en {
            self.binary(BinaryOp::BitAnd, test, en, Type::BIT, s)
        } else {
            Ok(test)
        }
    }
    fn merge_updates(
        &mut self,
        sel: Value,
        mut yes: Updates,
        no: &mut Updates,
        s: &SourceSpan,
    ) -> Result<()> {
        for (id, f) in no.iter_mut() {
            if let Some(t) = yes.remove(id) {
                if t.data != f.data {
                    f.data = self.mux(sel, t.data, f.data, s)?;
                }
                if t.enable != f.enable {
                    let one = self.constant("1".into(), Type::BIT, s)?;
                    f.enable =
                        Some(self.mux(sel, t.enable.unwrap_or(one), f.enable.unwrap_or(one), s)?);
                }
            } else {
                let inv = self.invert(sel, s)?;
                f.enable = Some(self.gate(inv, f.enable, s)?);
            }
        }
        for (id, mut t) in yes {
            t.enable = Some(self.gate(sel, t.enable, s)?);
            no.insert(id, t);
        }
        Ok(())
    }
}
