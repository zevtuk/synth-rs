use super::*;
use crate::hierarchy::{genvar, stepper};
use ast::{AlwaysKind, ExprKind as E, StmtKind as S};
use r::{ProcessKind as P, StmtKind as T};

impl Producer<'_> {
    fn assignment(
        &mut self,
        f: &Frame,
        lhs: &ast::Expr<'_>,
        rhs: &ast::Expr<'_>,
    ) -> Result<(r::LvalueId, r::ExprId)> {
        let (target, value) = f.scope.analyze_assignment(lhs, rhs)?;
        Ok((self.target(f, &target)?, self.expr(f, &value)?))
    }

    pub(super) fn continuous(
        &mut self,
        f: &Frame,
        lhs: &ast::Expr<'_>,
        rhs: &ast::Expr<'_>,
        s: &SourceSpan,
    ) -> Result<()> {
        let (target, value) = self.assignment(f, lhs, rhs)?;
        let span = self.span(s)?;
        self.d.add_continuous(
            f.owner,
            r::Continuous {
                target,
                value,
                span,
            },
        )
    }

    pub(super) fn process(&mut self, f: &mut Frame, p: &ast::Always<'_>) -> Result<()> {
        let span = self.span(&p.span)?;
        let mut events = vec![];
        let kind = match &p.kind {
            AlwaysKind::Latch => P::AlwaysLatch,
            AlwaysKind::Comb => P::AlwaysComb,
            AlwaysKind::Wildcard => P::Wildcard,
            AlwaysKind::Ff {
                edge,
                sensitivity,
                async_reset,
            } => {
                let mut event = |edge: ast::Edge, name: &str, s: &SourceSpan| -> Result<()> {
                    let edge = match edge {
                        ast::Edge::Posedge => r::Edge::Posedge,
                        ast::Edge::Negedge => r::Edge::Negedge,
                    };
                    events.push(r::Event {
                        edge,
                        signal: f.signal(name, s)?,
                        span: self.span(s)?,
                    });
                    Ok(())
                };
                let E::Ident(name) = crate::sequential::unparen(sensitivity).kind else {
                    return Err(error(
                        "E_CLOCK",
                        &sensitivity.span,
                        "expected direct clock or reset signal",
                    ));
                };
                event(edge.kind, name, &sensitivity.span)?;
                if let Some(other) = async_reset {
                    event(other.edge.kind, other.signal.kind, &other.span)?;
                }
                // Both edge forms share the native AST variant.
                let text = self.files[p.span.file.as_ref()].1;
                let source = text
                    .get(p.span.start as usize..p.span.end as usize)
                    .ok_or_else(|| error("E_SPAN", &p.span, "invalid process source"))?;
                if source.starts_with("always_ff") {
                    P::AlwaysFF
                } else if source.starts_with("always") {
                    P::EdgeAlways
                } else {
                    return Err(error("E_SPAN", &p.span, "missing process keyword"));
                }
            }
        };
        let body = self.statement(f, &p.body)?;
        self.d.add_process(r::Process {
            owner: f.owner,
            kind,
            events,
            body,
            span,
        })?;
        Ok(())
    }

    fn case_selector(
        &mut self,
        f: &Frame,
        selector: &ast::Expr<'_>,
        items: &[ast::CaseItem<'_>],
    ) -> Result<(r::ExprId, Type)> {
        let mut sel = f.scope.infer(selector)?;
        let mut common = sel.natural;
        for pattern in items
            .iter()
            .filter_map(|item| item.patterns.as_ref())
            .flatten()
        {
            common = common.common(f.scope.infer(pattern)?.natural);
        }
        sel.resolve(Some(common), false)?;
        let selector = self.expr(f, &sel)?;
        Ok((selector, common))
    }

    fn patterns(
        &mut self,
        f: &Frame,
        patterns: &[ast::Expr<'_>],
        common: Type,
    ) -> Result<Vec<r::ExprId>> {
        let mut values = vec![];
        for pattern in patterns {
            let mut node = f.scope.infer(pattern)?;
            node.resolve(Some(common), false)?;
            if node.constant.is_none() {
                return Err(error(
                    "E_PARAM",
                    &pattern.span,
                    "case label must be constant",
                ));
            }
            values.push(self.expr(f, &node)?);
        }
        Ok(values)
    }

    fn statement(&mut self, f: &mut Frame, stmt: &ast::Stmt<'_>) -> Result<r::StmtId> {
        let span = self.span(&stmt.span)?;
        let kind = match &stmt.kind {
            S::Block(items) => T::Block(
                items
                    .iter()
                    .map(|item| self.statement(f, item))
                    .collect::<Result<_>>()?,
            ),
            S::Assign {
                lhs,
                rhs,
                nonblocking,
            } => {
                let (lhs, rhs) = f.scope.analyze_assignment(lhs, rhs)?;
                let mut dests = Vec::new();
                self.destinations(f, &lhs, &mut dests)?;
                let value = self.expr(f, &rhs)?;
                let kind = if *nonblocking {
                    r::AssignmentKind::Nonblocking
                } else {
                    r::AssignmentKind::Blocking
                };
                if let [r::Destination::Fixed(target)] = dests.as_slice() {
                    let target = if matches!(lhs.expr.kind, E::Concat(_)) {
                        self.target(f, &lhs)?
                    } else {
                        *target
                    };
                    T::Assign {
                        target,
                        value,
                        kind,
                    }
                } else {
                    return self.d.packed_assignment(
                        f.owner,
                        kind,
                        dests,
                        value,
                        span,
                        &mut self.expansions,
                    );
                }
            }
            S::If {
                condition,
                then_branch,
                else_branch,
            } => {
                let test = self.expr(f, &f.scope.analyze(condition, None)?)?;
                T::If {
                    test: self.truth(test, span)?,
                    then_stmt: self.statement(f, then_branch)?,
                    otherwise: else_branch
                        .as_ref()
                        .map(|b| self.statement(f, b))
                        .transpose()?,
                }
            }
            S::Case { selector, items } => {
                let (selector, common) = self.case_selector(f, selector, items)?;
                let mut arms = vec![];
                let mut default = None;
                for item in items {
                    let body = self.statement(f, &item.body)?;
                    if let Some(patterns) = &item.patterns {
                        let values = self.patterns(f, patterns, common)?;
                        arms.push(r::Arm {
                            patterns: values,
                            body,
                            span: self.span(&item.span)?,
                        });
                    } else if default.replace(body).is_some() {
                        return Err(error("E_SYNTAX", &item.span, "duplicate case default"));
                    }
                }
                T::Case {
                    selector,
                    arms,
                    default,
                }
            }
            S::For(l) => {
                if f.scope.lookup(l.index.kind).is_some() {
                    return Err(error(
                        "E_UNSUPPORTED",
                        &l.index.span,
                        "procedural loop index shadowing",
                    ));
                }
                let advance = stepper(&l.index, &l.step)?;
                let mut i = genvar(&f.scope, &l.initial)?;
                let outer = f.scope.clone();
                let mut seen = BTreeSet::new();
                let mut items = vec![];
                loop {
                    f.scope.bind_index(&l.index, i);
                    if !f.scope.eval(&l.condition)?.truth() {
                        break;
                    }
                    if !seen.insert(i) {
                        return Err(error(
                            "E_LIMIT",
                            &l.step.span,
                            "procedural loop repeats an index",
                        ));
                    }
                    self.budget(&l.step.span)?;
                    items.push(self.statement(f, &l.body)?);
                    i = advance(&f.scope, i)?;
                }
                f.scope = outer;
                T::Block(items)
            }
        };
        self.d.add_stmt(f.owner, kind, span)
    }
}
