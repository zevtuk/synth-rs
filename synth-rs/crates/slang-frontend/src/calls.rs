//! Inline automatic calls at the statement that evaluates each expression.
use super::*;

#[derive(Default)]
pub(super) struct Context {
    pub(super) owner: Option<InstanceId>,
    prefix: Vec<StmtId>,
    result: Option<LvalueId>,
}

impl Import {
    // A nested statement consumes only its own calls. In particular the
    // calls in an if condition execute before either of its child blocks.
    pub(super) fn statement(&mut self, owner: InstanceId, n: &Node) -> Result<StmtId> {
        let start = self.calls.prefix.len();
        let stmt = self.statement_inner(owner, n)?;
        if start == self.calls.prefix.len() {
            return Ok(stmt);
        }
        let mut body = self.calls.prefix.split_off(start);
        body.push(stmt);
        let s = self.span(n)?;
        self.d.add_stmt(owner, S::Block(body), s)
    }

    // A continuous expression has no caller process. Materialize the
    // computed value once in a combinational process and retain its driver.
    pub(super) fn external_expr(
        &mut self,
        owner: InstanceId,
        n: &Node,
        target: Option<LvalueId>,
    ) -> Result<ExprId> {
        self.calls.owner = Some(owner);
        let value = match target {
            Some(id) => self.assignment_value(id, n)?,
            None => self.expr(n)?,
        };
        self.calls.owner = None;
        if self.calls.prefix.is_empty() {
            return Ok(value);
        }
        let span = self.span(n)?;
        let ty = self.d.expr(value)?.ty;
        let name = format!("$call${}", self.d.instance(owner)?.signals.len());
        let id = self
            .d
            .add_signal(owner, &name, SignalKind::Variable, ty, None, span)?;
        let dst = self.d.add_lvalue(ty, Target::Signal(id), span)?;
        let mut items = std::mem::take(&mut self.calls.prefix);
        items.push(self.copy(owner, dst, value, span)?);
        let body = self.d.add_stmt(owner, S::Block(items), span)?;
        self.d.add_process(Process {
            owner,
            kind: ProcessKind::AlwaysComb,
            events: vec![],
            body,
            span,
        })?;
        self.d.add_expr(ty, ExprKind::Read(id), span)
    }

    fn copy(
        &mut self,
        owner: InstanceId,
        target: LvalueId,
        value: ExprId,
        s: SpanId,
    ) -> Result<StmtId> {
        let steps = self.steps(self.d.expr(value)?.ty, self.d.lvalue(target)?.ty, false, s)?;
        let value = self.d.convert(value, &steps, s)?;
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

    pub(super) fn function(&mut self, n: &Node) -> Result<ExprId> {
        let owner = self.calls.owner.ok_or_else(|| self.unsupported(n))?;
        let (stmt, result) = self.call(owner, n, None)?;
        self.calls.prefix.push(stmt);
        result.ok_or_else(|| self.unsupported(n))
    }

    pub(super) fn return_stmt(&mut self, owner: InstanceId, n: &Node, s: SpanId) -> Result<StmtId> {
        let mut body = vec![];
        if let Some(rhs) = n.children.first() {
            let target = self.calls.result.ok_or_else(|| self.unsupported(n))?;
            let value = self.expr(rhs)?;
            body.push(self.copy(owner, target, value, s)?);
        }
        body.push(self.d.add_stmt(owner, S::Return, s)?);
        self.d.add_stmt(owner, S::Block(body), s)
    }

    pub(super) fn call(
        &mut self,
        owner: InstanceId,
        n: &Node,
        destination: Option<LvalueId>,
    ) -> Result<(StmtId, Option<ExprId>)> {
        let s = self.span(n)?;
        let (body, args) = n.children.split_last().ok_or_else(|| self.unsupported(n))?;
        let mut before = vec![];
        let mut after = vec![];
        let mut destinations = match destination {
            Some(id) => self.d.write_parts(id)?,
            None => vec![],
        };
        let mut result = None;
        for arg in args {
            let ty = self.ty(arg, s)?;
            let id = self
                .d
                .add_signal(owner, &arg.text, SignalKind::Temporary, ty, None, s)?;
            self.signals.insert(arg.text.clone(), id);
            let slot = self.d.add_lvalue(ty, Target::Signal(id), s)?;
            if arg.tag == "result" {
                result = Some((slot, self.d.add_expr(ty, ExprKind::Read(id), s)?));
                continue;
            }
            let actual = &arg.children[0];
            if matches!(arg.tag.as_str(), "In" | "InOut") {
                let value = self.expr(actual)?;
                before.push(self.copy(owner, slot, value, s)?);
            }
            if matches!(arg.tag.as_str(), "Out" | "InOut") {
                let target = self.target(actual)?;
                for part in self.d.write_parts(target)? {
                    if part.index.is_some()
                        || destinations.iter().any(|other| {
                            part.signal == other.signal
                                && part.target_offset < other.target_offset + other.width
                                && other.target_offset < part.target_offset + part.width
                        })
                    {
                        let mut err = self.unsupported(n);
                        err.message = format!(
                            "{} requires disjoint static output and inout arguments",
                            n.text
                        );
                        return Err(err);
                    }
                    destinations.push(part);
                }
                let read = self.d.add_expr(ty, ExprKind::Read(id), s)?;
                after.push(self.copy(owner, target, read, s)?);
            }
        }
        let saved = std::mem::replace(&mut self.calls.result, result.map(|r| r.0));
        let site = self.d.span(s)?.clone();
        let code = self.statement(owner, body).map_err(|mut err| {
            err.notes.push(format!(
                "{} called from {}:{}:{}",
                n.text, site.file, site.line, site.column
            ));
            err
        })?;
        self.calls.result = saved;
        before.push(self.d.add_stmt(owner, S::Call(code), s)?);
        before.extend(after);
        if let Some(dst) = destination {
            let (_, value) = result.ok_or_else(|| self.unsupported(n))?;
            before.push(self.copy(owner, dst, value, s)?);
        }
        let stmt = self.d.add_stmt(owner, S::Block(before), s)?;
        Ok((stmt, result.map(|r| r.1)))
    }
}
