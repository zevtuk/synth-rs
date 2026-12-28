//! Specialized instance tree. Port bindings live in the parent, where
//! their source expressions and write destinations are evaluated.
use crate::{
    error, insert, Design, ExprId, ExprKind, InstanceId, LvalueId, ProcessId, Result, SignalId,
    SourceSpan, SpanId, Step, TypeId,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance {
    pub name: String,
    pub module_name: String,
    pub parent: Option<InstanceId>,
    pub children: Vec<InstanceId>,
    pub ports: Vec<Port>,
    pub signals: Vec<SignalId>,
    pub bindings: Vec<Binding>,
    pub continuous: Vec<Continuous>,
    pub processes: Vec<ProcessId>,
    pub span: SpanId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalKind {
    Net,
    Variable,
    /// A blocking process-local value with no wire or retained state.
    Temporary,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signal {
    pub owner: InstanceId,
    pub name: String,
    pub kind: SignalKind,
    pub ty: TypeId,
    pub initializer: Option<ExprId>,
    // A later port declaration must respect previously recorded writes.
    written: bool,
    pub span: SpanId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortDirection {
    Input,
    Output,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Port {
    pub name: String,
    pub direction: PortDirection,
    pub signal: SignalId,
    pub span: SpanId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    pub child_port: SignalId,
    pub connection: Connection,
    pub span: SpanId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Connection {
    Input(ExprId),
    Output {
        target: LvalueId,
        conversions: Vec<Step>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Continuous {
    pub target: LvalueId,
    pub value: ExprId,
    pub span: SpanId,
}

impl Design {
    pub fn top(&self) -> Option<InstanceId> {
        self.top
    }

    pub fn instance(&self, id: InstanceId) -> Result<&Instance> {
        self.get(&self.instances, id.0, "instance")
    }

    pub fn signal(&self, id: SignalId) -> Result<&Signal> {
        self.get(&self.signals, id.0, "signal")
    }

    pub fn add_instance(
        &mut self,
        parent: Option<InstanceId>,
        name: &str,
        module_name: &str,
        span: SpanId,
    ) -> Result<InstanceId> {
        let s = self.span(span)?;
        if name.is_empty() || module_name.is_empty() {
            return Err(error("E_HIER", "empty instance or module name", Some(s)));
        }
        if let Some(id) = parent {
            for &child in &self.instance(id)?.children {
                if self.instance(child)?.name == name {
                    return Err(error("E_HIER", "duplicate child instance", Some(s)));
                }
            }
        } else if self.top.is_some() {
            return Err(error("E_HIER", "design already has a top", Some(s)));
        }
        let instance = Instance {
            name: name.into(),
            module_name: module_name.into(),
            parent,
            span,
            children: vec![],
            ports: vec![],
            signals: vec![],
            bindings: vec![],
            continuous: vec![],
            processes: vec![],
        };
        let id = InstanceId(insert(self.owner, &mut self.instances, instance)?);
        if let Some(parent) = parent {
            self.instances[parent.0.index as usize].children.push(id);
        } else {
            self.top = Some(id);
        }
        Ok(id)
    }

    pub fn add_signal(
        &mut self,
        owner: InstanceId,
        name: &str,
        kind: SignalKind,
        ty: TypeId,
        initializer: Option<ExprId>,
        span: SpanId,
    ) -> Result<SignalId> {
        let s = self.span(span)?;
        let instance = self.instance(owner)?;
        self.ty(ty)?;
        if kind == SignalKind::Temporary {
            self.ty(ty)?.packed(s)?;
        }
        if name.is_empty()
            || instance
                .signals
                .iter()
                .any(|id| self.signals[id.0.index as usize].name == name)
        {
            return Err(error(
                "E_HIER",
                "empty or duplicate local signal name",
                Some(s),
            ));
        }
        if let Some(id) = initializer {
            self.check_initializer(kind, ty, id)?;
        }
        let signal = Signal {
            owner,
            name: name.into(),
            kind,
            ty,
            initializer,
            written: false,
            span,
        };
        let id = SignalId(insert(self.owner, &mut self.signals, signal)?);
        self.instances[owner.0.index as usize].signals.push(id);
        Ok(id)
    }

    pub(crate) fn check_initializer(&self, kind: SignalKind, ty: TypeId, id: ExprId) -> Result<()> {
        let declared = self.ty(ty)?;

        let expr = self.expr(id)?;
        let origin = self.span(expr.span)?;
        if kind != SignalKind::Variable || !matches!(expr.kind, ExprKind::Bits(_)) {
            return Err(error(
                "E_STATE",
                "initializer requires a folded variable constant",
                Some(origin),
            ));
        }
        declared
            .packed(origin)?
            .matches_value(self.value_type(id)?, origin)?;
        Ok(())
    }

    pub fn add_port(&mut self, owner: InstanceId, port: Port) -> Result<()> {
        let s = self.span(port.span)?;
        let instance = self.instance(owner)?;
        let sig = self.signal(port.signal)?;
        if sig.kind == SignalKind::Temporary
            || sig.owner != owner
            || port.name.is_empty()
            || instance
                .ports
                .iter()
                .any(|p| p.name == port.name || p.signal == port.signal)
        {
            return Err(error(
                "E_HIER",
                "invalid, duplicate or nonlocal port",
                Some(s),
            ));
        }
        if port.direction == PortDirection::Input && sig.written {
            return Err(error(
                "E_MULTIDRIVER",
                "input port already driven internally",
                Some(s),
            ));
        }
        self.ty(sig.ty)?.packed(s)?;
        self.instances[owner.0.index as usize].ports.push(port);
        Ok(())
    }

    pub fn bind(&mut self, parent: InstanceId, binding: Binding) -> Result<()> {
        let s = self.span(binding.span)?;
        let instance = self.instance(parent)?;
        let sig = self.signal(binding.child_port)?;
        let child = self.instance(sig.owner)?;
        let port = child
            .ports
            .iter()
            .find(|p| p.signal == binding.child_port)
            .ok_or_else(|| error("E_HIER", "binding requires a port", Some(s)))?;
        if child.parent != Some(parent)
            || instance
                .bindings
                .iter()
                .any(|b| b.child_port == binding.child_port)
        {
            return Err(error(
                "E_HIER",
                "expected an unbound direct child port",
                Some(s),
            ));
        }
        match (port.direction, &binding.connection) {
            (PortDirection::Input, Connection::Input(source)) => {
                self.local_expr(parent, *source, s)?;
                self.value_type(*source)?
                    .matches_value(self.ty(sig.ty)?.packed(s)?, s)?;
            }
            (
                PortDirection::Output,
                Connection::Output {
                    target,
                    conversions,
                },
            ) => {
                let parts = self.local_target(parent, *target, false, s)?;
                self.check_overlap(*target)?;
                let mut ty = sig.ty;
                for &step in conversions {
                    self.check_step(ty, step, s)?;
                    ty = step.result;
                }
                self.ty(ty)?
                    .packed(s)?
                    .matches_value(self.target_type(*target)?, s)?;
                self.record_writes(parts);
            }
            _ => {
                return Err(error(
                    "E_HIER",
                    "connection direction differs from port",
                    Some(s),
                ))
            }
        }
        self.instances[parent.0.index as usize]
            .bindings
            .push(binding);
        Ok(())
    }

    /// Call after all child ports and their connections have been supplied.
    pub fn check_bindings(&self) -> Result<()> {
        if self.top.is_none() {
            return Err(error("E_HIER", "missing top", None));
        }
        for instance in &self.instances {
            let bound: std::collections::HashSet<_> =
                instance.bindings.iter().map(|b| b.child_port).collect();
            for &child in &instance.children {
                for port in &self.instance(child)?.ports {
                    if !bound.contains(&port.signal) {
                        return Err(error(
                            "E_HIER",
                            format!("unbound port {}", port.name),
                            Some(self.span(port.span)?),
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    pub fn add_continuous(&mut self, owner: InstanceId, driver: Continuous) -> Result<()> {
        let s = self.span(driver.span)?;
        self.instance(owner)?;
        let parts = self.local_target(owner, driver.target, false, s)?;
        self.check_assignment(driver.target, driver.value)?;
        self.record_writes(parts);
        self.instances[owner.0.index as usize]
            .continuous
            .push(driver);
        Ok(())
    }

    pub(crate) fn local_expr(&self, owner: InstanceId, id: ExprId, s: &SourceSpan) -> Result<()> {
        if self.expr(id)?.owner.is_some_and(|scope| scope != owner) {
            return Err(error("E_HIER", "nonlocal expression", Some(s)));
        }
        Ok(())
    }

    pub(crate) fn local_target(
        &self,
        owner: InstanceId,
        target: LvalueId,
        procedural: bool,
        s: &SourceSpan,
    ) -> Result<Vec<crate::WritePart>> {
        if self.lvalue(target)?.owner != owner {
            return Err(error("E_HIER", "nonlocal target", Some(s)));
        }
        let ports = &self.instance(owner)?.ports;
        let parts = self.write_parts(target)?;
        for part in &parts {
            if ports
                .iter()
                .any(|p| p.signal == part.signal && p.direction == PortDirection::Input)
            {
                return Err(error(
                    "E_MULTIDRIVER",
                    "cannot drive an input port",
                    Some(s),
                ));
            }
            let kind = self.signal(part.signal)?.kind;
            if !procedural && kind == SignalKind::Temporary {
                return Err(error("E_STATE", "continuous temporary write", Some(s)));
            }
            if procedural && kind == SignalKind::Net {
                return Err(error(
                    "E_STATE",
                    "procedural assignment requires a variable",
                    Some(s),
                ));
            }
        }
        Ok(parts)
    }

    pub(crate) fn record_writes(&mut self, parts: Vec<crate::WritePart>) {
        for part in parts {
            self.signals[part.signal.0.index as usize].written = true;
        }
    }

    /// Propagate a single scope up the DAG once, including index operands.
    pub(crate) fn expression_owner(
        &self,
        kind: &ExprKind,
        s: &SourceSpan,
    ) -> Result<Option<InstanceId>> {
        use ExprKind::*;
        let mut scope = None;
        let mut merge = |id: ExprId| -> Result<()> {
            if let Some(owner) = self.expr(id)?.owner {
                if scope.is_some_and(|old| old != owner) {
                    return Err(error("E_HIER", "expression mixes instance scopes", Some(s)));
                }
                scope = Some(owner);
            }
            Ok(())
        };
        match kind {
            Bits(_) => {}
            Read(id) => return Ok(Some(self.signal(*id)?.owner)),
            Element { array, index } => {
                let owner = self.signal(*array)?.owner;
                self.local_expr(owner, *index, s)?;
                return Ok(Some(owner));
            }
            Convert(_, x) | Unary(_, x) | Slice { base: x, .. } => merge(*x)?,
            Binary(_, a, b)
            | Compare(_, a, b)
            | Select {
                base: a, index: b, ..
            } => {
                merge(*a)?;
                merge(*b)?;
            }
            Choose {
                test,
                when_true,
                when_false,
            } => {
                merge(*test)?;
                merge(*when_true)?;
                merge(*when_false)?;
            }
            Concat(parts) => {
                for &id in parts {
                    merge(id)?;
                }
            }
        }
        Ok(scope)
    }
}
