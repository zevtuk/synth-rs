//! Reconstruct the checked tables in dependency order. Reuse the local
//! constructors, but never trust the original ownership lists or caches.
use crate::*;

/// The only input intended for shared lowering. No mutable view or public
/// constructor is exposed. All builder IDs remain valid after publication.
pub struct ValidatedDesign(Design);

impl ValidatedDesign {
    pub fn design(&self) -> &Design {
        &self.0
    }

    pub fn top(&self) -> InstanceId {
        self.0.top.expect("validated unique top")
    }
}

impl Design {
    /// Consume the builder. No partially validated result escapes on error.
    pub fn finish(self) -> Result<ValidatedDesign> {
        self.validate()?;
        Ok(ValidatedDesign(self))
    }

    /// Check a snapshot without freezing it. Only finish() publishes a design.
    pub fn validate(&self) -> Result<()> {
        let mut checked = Self::empty(self.owner);
        for file in &self.files {
            if file.starts.first() != Some(&0)
                || file
                    .starts
                    .windows(2)
                    .any(|p| p[0] >= p[1] || p[1] > file.len)
            {
                return Err(error("E_SPAN", "invalid file line index", None));
            }
            checked.files.push(File {
                name: file.name.clone(),
                len: file.len,
                starts: file.starts.clone(),
            });
        }
        for (file, span) in &self.spans {
            let id = checked.add_span(*file, span.start, span.end)?;
            if checked.span(id)? != span {
                return Err(error(
                    "E_SPAN",
                    "location disagrees with file offsets",
                    Some(span),
                ));
            }
        }
        for ty in &self.types {
            match ty {
                Type::Packed(p) => {
                    checked.add_packed(p.width(), p.signed, p.dimensions(), ty.span())?
                }
                Type::Array {
                    element,
                    bounds,
                    span,
                } => checked.add_array(*element, *bounds, *span)?,
            };
        }
        for c in &self.constants {
            checked.add_constant(c.ty, c.bits(), c.span)?;
        }
        let top = self
            .top
            .ok_or_else(|| error("E_HIER", "missing top instance", None))?;
        self.instance(top)?;
        for inst in &self.instances {
            checked.add_instance(inst.parent, &inst.name, &inst.module_name, inst.span)?;
        }
        if checked.top != Some(top) {
            return Err(error(
                "E_HIER",
                "selected top has a parent",
                Some(self.span(self.instance(top)?.span)?),
            ));
        }
        // Resolve declarations before reads, then attach initializers once
        // their folded expression records have been independently checked.
        for sig in &self.signals {
            checked
                .add_signal(sig.owner, &sig.name, sig.kind, sig.ty, None, sig.span)
                .map_err(|e| self.context(e, sig.span, Some(sig.owner)))?;
        }
        for (i, inst) in self.instances.iter().enumerate() {
            let owner = self.instance_id(i);
            let rebuilt = checked.instance(owner)?;
            if inst.children != rebuilt.children || inst.signals != rebuilt.signals {
                return Err(error(
                    "E_HIER",
                    format!("inconsistent ownership in {}", inst.name),
                    Some(self.span(inst.span)?),
                ));
            }
            for port in &inst.ports {
                checked
                    .add_port(owner, port.clone())
                    .map_err(|e| self.context(e, port.span, Some(owner)))?;
            }
        }
        // Since a builder may only refer to earlier records in the same
        // arena, the first forward edge of any cycle fails lookup here.
        for e in &self.expressions {
            let id = checked
                .add_expr(e.ty, e.kind.clone(), e.span)
                .map_err(|err| self.context(err, e.span, e.owner))?;
            if checked.expr(id)? != e {
                return Err(error(
                    "E_INTERNAL",
                    "inconsistent expression scope or index bounds",
                    Some(self.span(e.span)?),
                ));
            }
        }
        for (i, sig) in self.signals.iter().enumerate() {
            if let Some(id) = sig.initializer {
                checked
                    .check_initializer(sig.kind, sig.ty, id)
                    .map_err(|e| self.context(e, sig.span, Some(sig.owner)))?;
                checked.signals[i].initializer = Some(id);
            }
        }
        for target in &self.targets {
            let id = checked
                .add_lvalue(target.ty, target.kind.clone(), target.span)
                .map_err(|err| self.context(err, target.span, Some(target.owner)))?;
            if checked.lvalue(id)?.owner != target.owner {
                return Err(error(
                    "E_HIER",
                    "incorrect target owner",
                    Some(self.span(target.span)?),
                ));
            }
        }
        for (i, inst) in self.instances.iter().enumerate() {
            let owner = self.instance_id(i);
            for binding in &inst.bindings {
                checked
                    .bind(owner, binding.clone())
                    .map_err(|e| self.context(e, binding.span, Some(owner)))?;
            }
            for driver in &inst.continuous {
                checked
                    .add_continuous(owner, driver.clone())
                    .map_err(|e| self.context(e, driver.span, Some(owner)))?;
            }
        }
        checked.check_bindings()?;
        for stmt in &self.statements {
            checked
                .add_stmt(stmt.owner, stmt.kind.clone(), stmt.span)
                .map_err(|e| self.context(e, stmt.span, Some(stmt.owner)))?;
        }
        for process in &self.processes {
            checked
                .add_process(process.clone())
                .map_err(|e| self.context(e, process.span, Some(process.owner)))?;
        }
        for stmt in &checked.statements {
            if !stmt.attached {
                return Err(error(
                    "E_STATE",
                    "statement has no enclosing process",
                    Some(self.span(stmt.span)?),
                ));
            }
        }
        for (orig, rebuilt) in self.instances.iter().zip(&checked.instances) {
            if orig.processes != rebuilt.processes {
                return Err(error(
                    "E_HIER",
                    format!("incorrect process ownership in {}", orig.name),
                    Some(self.span(orig.span)?),
                ));
            }
        }
        // Both tables were replayed one for one. Locate the first stale
        // cache entry so the producer can identify its source and instance.
        for (signal, rebuilt) in self.signals.iter().zip(&checked.signals) {
            if signal != rebuilt {
                return Err(self.context(
                    error("E_INTERNAL", "inconsistent write metadata", None),
                    signal.span,
                    Some(signal.owner),
                ));
            }
        }
        for (stmt, rebuilt) in self.statements.iter().zip(&checked.statements) {
            if stmt != rebuilt {
                return Err(self.context(
                    error("E_INTERNAL", "inconsistent statement metadata", None),
                    stmt.span,
                    Some(stmt.owner),
                ));
            }
        }
        Ok(())
    }

    fn instance_id(&self, index: usize) -> InstanceId {
        InstanceId(Key {
            owner: self.owner,
            index: index as u32,
        })
    }

    fn context(&self, mut err: IrError, span: SpanId, owner: Option<InstanceId>) -> IrError {
        if err.span.is_none() {
            err.span = self.span(span).ok().cloned();
        }
        if let Some(inst) = owner.and_then(|id| self.instance(id).ok()) {
            err.notes
                .push(format!("in instance {} of {}", inst.name, inst.module_name));
        }
        err
    }
}
