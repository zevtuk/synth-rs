//! Blocking assignment semantics: each branch starts with a snapshot of the
//! incoming values. Only the final values drive module signals.
use crate::{
    lower::{Env, Lower, Value},
    Constant, Conversion, ElaborateError as Error, Result, SymbolKind, Type,
};
use std::collections::BTreeSet;
use sv_frontend::{
    ast::{
        Always, BinaryOp as B, CaseItem, ContinuousAssign, Direction, Expr, ExprKind as E, Stmt,
        StmtKind as S,
    },
    SourceSpan,
};

impl Lower {
    pub(crate) fn targets(
        &mut self,
        lhs: &Expr<'_>,
        procedural: bool,
        out: &mut Vec<Value>,
    ) -> Result<()> {
        if self.lane_targets(lhs, procedural, out)? {
            return Ok(());
        }
        match &lhs.kind {
            E::Concat(parts) => {
                for p in parts {
                    self.targets(p, procedural, out)?;
                }
            }
            E::Ident(name) => {
                let symbol = self.scope.lookup(name).ok_or_else(|| {
                    Error::at("E_UNDRIVEN", &lhs.span, format!("undeclared target {name}"))
                })?;
                if symbol.kind == SymbolKind::Port(Direction::Input) {
                    return Err(Error::at(
                        "E_MULTIDRIVER",
                        &lhs.span,
                        format!("input {name} cannot be driven internally"),
                    ));
                }
                let target = self.signals.get(*name).ok_or_else(|| {
                    Error::at(
                        "E_STATE",
                        &lhs.span,
                        format!("{name} is not a writable signal"),
                    )
                })?;
                if procedural && self.wires.contains(&target.id) {
                    return Err(Error::at(
                        "E_STATE",
                        &lhs.span,
                        "procedural assignment cannot drive a wire",
                    ));
                }
                out.push(*target);
            }
            E::Select { value, .. } => {
                let selected = self.scope.analyze(lhs, None)?;
                if selected.ty.width != selected.operands[0].ty.width
                    || !matches!(
                        selected.selection,
                        Some(crate::Selection::Static { lsb: 0 })
                    )
                {
                    return Err(Error::at(
                        "E_UNSUPPORTED",
                        &lhs.span,
                        "partial signal writes require bit-level lowering",
                    ));
                }
                self.targets(value, procedural, out)?;
            }
            _ => {
                return Err(Error::at(
                    "E_UNSUPPORTED",
                    &lhs.span,
                    "invalid assignment target",
                ))
            }
        }
        Ok(())
    }

    pub(crate) fn assign(
        &mut self,
        lhs: &Expr<'_>,
        rhs: &Expr<'_>,
        env: &Env,
        procedural: bool,
    ) -> Result<Vec<(Value, Value)>> {
        let mut targets = vec![];
        self.targets(lhs, procedural, &mut targets)?;
        let (_, typed) = self.scope.analyze_assignment(lhs, rhs)?;
        let value = self.expression(&typed, env)?;
        self.split_target(lhs, targets, value)
    }

    pub(crate) fn split_target(
        &mut self,
        lhs: &Expr<'_>,
        targets: Vec<Value>,
        value: Value,
    ) -> Result<Vec<(Value, Value)>> {
        if matches!(lhs.kind, E::Ident(_)) && self.split_id(lhs).is_none() {
            return Ok(vec![(targets[0], value)]);
        }
        let mut offset = value.ty.width;
        let mut seen = BTreeSet::new();
        let mut updates = vec![];
        for target in targets {
            if !seen.insert(target.id) {
                return Err(Error::at(
                    "E_MULTIDRIVER",
                    &lhs.span,
                    "repeated target in concatenation",
                ));
            }
            offset -= target.ty.width;
            let mut part = self.slice(value, offset, target.ty.width, &lhs.span)?;
            if target.ty.signed {
                part = self.convert(part, Conversion::Reinterpret(true), &lhs.span)?;
            }
            updates.push((target, part));
        }
        Ok(updates)
    }

    pub fn continuous(&mut self, a: &ContinuousAssign<'_>) -> Result<()> {
        self.continuous_expr(&a.lhs, &a.rhs, &a.span)
    }

    pub(crate) fn continuous_expr(
        &mut self,
        lhs: &Expr<'_>,
        rhs: &Expr<'_>,
        span: &SourceSpan,
    ) -> Result<()> {
        for (target, value) in self.assign(lhs, rhs, &Env::new(), false)? {
            self.drive(target.id, value, span)?;
        }
        Ok(())
    }

    pub fn process(&mut self, p: &Always<'_>) -> Result<()> {
        // Discover *all* local writes before resolving reads, even if a write
        // appears only in a later statement or a different branch.
        let mut targets = Vec::new();
        let mut todo = vec![p.body.as_ref()];
        while let Some(stmt) = todo.pop() {
            match &stmt.kind {
                S::Assign {
                    lhs, nonblocking, ..
                } => {
                    if *nonblocking {
                        return Err(Error::at(
                            "E_UNSUPPORTED",
                            &stmt.span,
                            "combinational processes require blocking assignments",
                        ));
                    }
                    self.targets(lhs, true, &mut targets)?;
                }
                S::For(l) => todo.push(&l.body),
                S::Block(body) => todo.extend(body.iter().rev()),
                S::If {
                    then_branch,
                    else_branch,
                    ..
                } => {
                    todo.extend(else_branch.as_deref());
                    todo.push(then_branch);
                }
                S::Case { items, .. } => todo.extend(items.iter().rev().map(|i| &i.body)),
            }
        }
        let mut env = targets.into_iter().map(|v| (v.id, None)).collect();
        self.reads_external = false;
        self.statement(&p.body, &mut env)?;
        if matches!(p.kind, sv_frontend::ast::AlwaysKind::Wildcard) && !self.reads_external {
            return Err(Error::at(
                "E_UNSUPPORTED",
                &p.span,
                "always @* requires a nonlocal signal read to trigger the process",
            ));
        }
        for (id, value) in env {
            let value = value.ok_or_else(|| {
                let name = self
                    .signals
                    .iter()
                    .find(|(_, v)| v.id == id)
                    .map_or("signal", |(n, _)| n.as_str());
                Error::at(
                    "E_LATCH",
                    &p.span,
                    format!("{name} is not assigned on every path"),
                )
            })?;
            self.drive(id, value, &p.span)?;
        }
        Ok(())
    }

    fn unroll(&mut self, l: &sv_frontend::ast::ForLoop<'_>, env: &mut Env) -> Result<()> {
        use crate::hierarchy::{genvar, stepper, MAX_EXPANSIONS};
        if self.scope.lookup(l.index.kind).is_some() {
            return Err(Error::at(
                "E_UNSUPPORTED",
                &l.index.span,
                "procedural loop index shadowing",
            ));
        }
        let reduction = self.reduction(l, env);
        let mut terms = vec![];
        let advance = stepper(&l.index, &l.step)?;
        let mut i = genvar(&self.scope, &l.initial)?;
        let outer = self.scope.clone();
        let mut seen = BTreeSet::new();
        loop {
            self.scope.bind_index(&l.index, i);
            if !self.scope.eval(&l.condition)?.truth() {
                break;
            }
            if !seen.insert(i) || self.expansions >= MAX_EXPANSIONS {
                return Err(Error::at(
                    "E_LIMIT",
                    &l.step.span,
                    "nonterminating or excessive procedural loop",
                ));
            }
            self.expansions += 1;
            if let Some((_, term)) = reduction {
                let typed = self.scope.analyze(term, None)?;
                terms.push(self.expression(&typed, env)?);
            } else {
                self.statement(&l.body, env)?;
            }
            i = advance(&self.scope, i)?;
        }
        if let Some((dest, _)) = reduction {
            self.sum_bits(dest, terms, env, &l.body.span)?;
        }
        self.scope = outer;
        Ok(())
    }

    fn statement(&mut self, stmt: &Stmt<'_>, env: &mut Env) -> Result<()> {
        match &stmt.kind {
            S::For(l) => self.unroll(l, env)?,
            S::Block(body) => {
                for sub in body {
                    self.statement(sub, env)?;
                }
            }
            S::Assign { lhs, rhs, .. } => {
                for (target, value) in self.assign(lhs, rhs, env, true)? {
                    env.insert(target.id, Some(value));
                }
            }
            S::If {
                condition,
                then_branch,
                else_branch,
            } => {
                let cond = self.scope.analyze(condition, None)?;
                let value = self.expression(&cond, env)?;
                let sel = self.truth(value, &condition.span)?;
                let mut yes = env.clone();
                self.statement(then_branch, &mut yes)?;
                if let Some(no) = else_branch {
                    self.statement(no, env)?;
                }
                self.merge(sel, yes, env, &stmt.span)?;
            }
            S::Case { selector, items } => self.case(selector, items, env, &stmt.span)?,
        }
        Ok(())
    }

    fn merge(&mut self, sel: Value, yes: Env, no: &mut Env, s: &SourceSpan) -> Result<()> {
        for (id, t) in yes {
            let f = no[&id];
            if t != f {
                let value = match (t, f) {
                    (Some(a), Some(b)) => Some(self.mux(sel, a, b, s)?),
                    _ => None,
                };
                no.insert(id, value);
            }
        }
        Ok(())
    }

    fn case(
        &mut self,
        selector: &Expr<'_>,
        items: &[CaseItem<'_>],
        env: &mut Env,
        s: &SourceSpan,
    ) -> Result<()> {
        let (arms, fallback) = self.case_choices(selector, items, env, s, false)?;
        let fallback = fallback.ok_or_else(|| {
            Error::at(
                "E_LATCH",
                s,
                "case without default does not prove full selector coverage",
            )
        })?;
        let incoming = env.clone();
        self.statement(&fallback.body, env)?;
        for (test, item) in arms.into_iter().rev() {
            let mut branch = incoming.clone();
            self.statement(&item.body, &mut branch)?;
            self.merge(test, branch, env, &item.span)?;
        }
        Ok(())
    }

    pub(crate) fn case_choices<'a>(
        &mut self,
        selector: &Expr<'_>,
        items: &'a [CaseItem<'a>],
        env: &Env,
        s: &SourceSpan,
        allow_hold: bool,
    ) -> Result<CaseChoices<'a>> {
        let mut sel = self.scope.infer(selector)?;
        // All case expressions share one comparison context, including labels
        // in later arms. Compare the fully sized values for coverage.
        let mut common = sel.natural;
        let mut labels = Vec::new();
        let mut default = None;
        for item in items {
            if let Some(patterns) = &item.patterns {
                let mut group = Vec::new();
                for pattern in patterns {
                    let p = self.scope.infer(pattern)?;
                    common = common.common(p.natural);
                    group.push(p);
                }
                labels.push((item, group));
            } else {
                default = Some(item);
            }
        }
        sel.resolve(Some(common), false)?;
        let input = self.expression(&sel, env)?;
        // A narrow selector can be widened by an unsized case label. Count
        // only labels reachable under that extension, not all widened codes.
        let mut domain = &sel;
        while matches!(domain.expr.kind, E::Paren(_)) {
            domain = &domain.operands[0];
        }
        let width = domain.operation.width;
        let mut covered = BTreeSet::new();
        let mut arms = vec![];
        for (item, group) in labels {
            let mut matched = None;
            for mut p in group {
                p.resolve(Some(common), false)?;
                let value = p.require_constant()?;
                if default.is_none() {
                    let narrow = Constant::new(
                        value.raw.clone(),
                        Type {
                            width,
                            signed: common.signed,
                        },
                    );
                    if narrow.resized(common, common.signed) == value {
                        covered.insert(value.raw.clone());
                    }
                }
                let constant = self.constant(value.bits(), common, &item.span)?;
                let eq = self.binary(B::Eq, input, constant, Type::BIT, &item.span)?;
                matched = Some(match matched {
                    None => eq,
                    Some(prev) => self.binary(B::BitOr, prev, eq, Type::BIT, &item.span)?,
                });
            }
            let test = matched
                .ok_or_else(|| Error::at("E_SYNTAX", &item.span, "empty case pattern list"))?;
            arms.push((test, item));
        }
        // A default is the fallback regardless of its position in the source.
        let fallback = if let Some(item) = default {
            Some(item)
        } else if allow_hold {
            None
        } else {
            if 1usize.checked_shl(width) != Some(covered.len()) {
                return Err(Error::at(
                    "E_LATCH",
                    s,
                    "case without default does not prove full selector coverage",
                ));
            }
            Some(
                arms.pop()
                    .ok_or_else(|| Error::at("E_LATCH", s, "empty case"))?
                    .1,
            )
        };
        Ok((arms, fallback))
    }
}
type CaseChoices<'a> = (Vec<(Value, &'a CaseItem<'a>)>, Option<&'a CaseItem<'a>>);
