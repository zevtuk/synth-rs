//! Expand selected generate branches and module instances into one builder.
//! Only lexical bindings change when entering a child, never signal identity.
use crate::{
    lower::{Env, Initializer, Lower, Value},
    scope::region_items,
    Conversion, ElaborateError as Error, Result, Scope, SymbolKind, Type,
};
use num_traits::ToPrimitive;
use std::collections::{BTreeMap, BTreeSet};
use sv_frontend::{
    ast::{
        AlwaysKind, Ast, DeclAssignment, Direction, FileItemKind, Generate, GenerateBlock,
        GenerateKind as G, GenerateStep as Step, Instance, ModuleItem, ModuleItemKind as Item,
        NetKind,
    },
    SourceSpan,
};

pub(crate) const MAX_DEPTH: usize = 32;
pub(crate) const MAX_EXPANSIONS: usize = 16384;

impl Lower {
    pub fn items(&mut self, file: &Ast<'_>, items: &[ModuleItem<'_>]) -> Result<()> {
        if let Some(array) = items.iter().find_map(|item| match &item.kind {
            Item::Net(n) if n.net_kind != NetKind::Wire && n.unpacked.is_some() => Some(n),
            _ => None,
        }) {
            return self.memory(array, items);
        }
        let mut selected = BTreeSet::new();
        crate::lanes::collect(items, &mut selected);
        let outputs = self.split_ports(&selected);
        for item in region_items(items) {
            if let Item::Net(n) = &item.kind {
                if n.net_kind != NetKind::Wire && n.unpacked.is_some() {
                    return Err(Error::at(
                        "E_MEMORY",
                        &n.span,
                        "unsupported generated memory",
                    ));
                }
                if n.unpacked.is_some() || selected.contains(n.name.kind) {
                    self.split_net(&n.name);
                } else {
                    self.declare(&n.name, n.net_kind == NetKind::Wire)?;
                }
            }
        }
        for (ordinal, item) in region_items(items).enumerate() {
            match &item.kind {
                Item::Net(n) => match &n.assignment {
                    Some(DeclAssignment::Continuous(rhs)) => {
                        let lhs = sv_frontend::ast::Spanned {
                            kind: sv_frontend::ExprKind::Ident(n.name.kind),
                            span: n.name.span.clone(),
                        };
                        self.continuous_expr(&lhs, rhs, &n.span)?;
                    }
                    Some(DeclAssignment::Initial(rhs)) => {
                        let target = self.signals.get(n.name.kind).ok_or_else(|| {
                            Error::at(
                                "E_STATE",
                                &rhs.span,
                                "initializer requires whole clocked state",
                            )
                        })?;
                        let value = self
                            .scope
                            .analyze(rhs, Some(target.ty))?
                            .require_constant()?;
                        self.initializers.push(Initializer {
                            q: target.id,
                            value,
                            span: rhs.span.clone(),
                        });
                    }
                    None => {}
                },
                Item::Parameter(_) | Item::Genvar(_) => {}
                Item::Error(message) => {
                    return Err(Error::at(
                        "E_PARAM",
                        &item.span,
                        format!("$error: {message}"),
                    ))
                }
                Item::Assign(a) => self.continuous(a)?,
                Item::Always(p) if matches!(p.kind, AlwaysKind::Comb | AlwaysKind::Wildcard) => {
                    self.process(p)?
                }
                Item::Always(p) if matches!(p.kind, AlwaysKind::Latch) => {
                    return Err(Error::at(
                        "E_LATCH",
                        &p.span,
                        "always_latch requires a typed frontend",
                    ))
                }
                Item::Always(p) => self.sequential(p)?,
                Item::Instance(i) => self.instance(file, i)?,
                Item::Generate(g) => self.generate(file, g, ordinal)?,
            }
        }
        for (port, name, span) in outputs {
            let expr = sv_frontend::ast::Spanned {
                kind: sv_frontend::ExprKind::Ident(&name),
                span: span.clone(),
            };
            let typed = self.scope.analyze(&expr, None)?;
            let value = self.expression(&typed, &Env::new())?;
            self.drive(port.id, value, &span)?;
        }
        Ok(())
    }

    fn enter(&mut self, segment: &str, span: &SourceSpan) -> Result<String> {
        if self.expansions >= MAX_EXPANSIONS || self.prefix.matches('.').count() >= MAX_DEPTH {
            return Err(Error::at(
                "E_LIMIT",
                span,
                "hierarchy or generate expansion limit exceeded",
            ));
        }
        self.expansions += 1;
        let path = format!("{}{segment}.", self.prefix);
        if !self.paths.insert(path.clone()) {
            return Err(Error::at(
                "E_HIER",
                span,
                format!("duplicate hierarchy path {path}"),
            ));
        }
        Ok(std::mem::replace(&mut self.prefix, path))
    }

    fn instance(&mut self, file: &Ast<'_>, i: &Instance<'_>) -> Result<()> {
        let name = i.module_name.kind;
        if self.active.iter().any(|n| n == name) {
            return Err(Error::at(
                "E_HIER",
                &i.span,
                format!("recursive instantiation of {name}"),
            ));
        }
        let module = file
            .items
            .iter()
            .find_map(|item| match &item.kind {
                FileItemKind::Module(m) if m.name.kind == name => Some(m),
                _ => None,
            })
            .ok_or_else(|| {
                Error::at(
                    "E_HIER",
                    &i.module_name.span,
                    format!("unknown module {name}"),
                )
            })?;
        let child = Scope::for_instance(file, i, &self.scope)?;
        let mut ports = BTreeMap::new();
        for (index, c) in i.connections.iter().enumerate() {
            let port = match &c.name {
                Some(n) => module.ports.iter().find(|p| p.name.kind == n.kind),
                None => module.ports.get(index),
            }
            .ok_or_else(|| {
                Error::at(
                    "E_HIER",
                    &c.span,
                    format!("unknown or excess port on {name}"),
                )
            })?;
            if ports.insert(port.name.kind, c).is_some() {
                return Err(Error::at(
                    "E_HIER",
                    &c.span,
                    format!("duplicate connection to {}", port.name.kind),
                ));
            }
        }
        let mut inputs = BTreeMap::new();
        for p in &module.ports {
            let c = ports.get(p.name.kind).ok_or_else(|| {
                Error::at(
                    "E_HIER",
                    &i.span,
                    format!("unconnected port {}", p.name.kind),
                )
            })?;
            if p.direction == Direction::Input {
                let ty = child.lookup(p.name.kind).and_then(|s| s.ty);
                let expr = self.scope.analyze(&c.value, ty)?;
                // Identical types preserve direct top-port IDs for clocks and resets.
                inputs.insert(p.name.kind.to_owned(), self.expression(&expr, &Env::new())?);
            }
        }
        let prefix = self.enter(i.instance_name.kind, &i.span)?;
        let parent = std::mem::replace(&mut self.scope, child);
        let bindings = std::mem::replace(&mut self.signals, inputs);
        self.active.push(name.into());
        let mut outputs = vec![];
        for p in &module.ports {
            if p.direction == Direction::Output {
                outputs.push((self.declare_port(p)?, ports[p.name.kind]));
            }
        }
        self.items(file, &module.items)?;
        self.active.pop();
        self.signals = bindings;
        self.scope = parent;
        self.prefix = prefix;
        for (output, c) in outputs {
            let mut targets = vec![];
            self.targets(&c.value, false, &mut targets)?;
            let ty = self.scope.analyze(&c.value, None)?.ty;
            let value = self.resize_output(output, ty, &c.span)?;
            for (target, part) in self.split_target(&c.value, targets, value)? {
                self.drive(target.id, part, &c.span)?;
            }
        }
        Ok(())
    }

    fn resize_output(&mut self, mut value: Value, ty: Type, s: &SourceSpan) -> Result<Value> {
        if ty.width != value.ty.width {
            let step = if ty.width < value.ty.width {
                Conversion::Truncate(ty.width)
            } else if value.ty.signed {
                Conversion::SignExtend(ty.width)
            } else {
                Conversion::ZeroExtend(ty.width)
            };
            value = self.convert(value, step, s)?;
        }
        if value.ty.signed != ty.signed {
            value = self.convert(value, Conversion::Reinterpret(ty.signed), s)?;
        }
        Ok(value)
    }

    fn block(
        &mut self,
        file: &Ast<'_>,
        block: &GenerateBlock<'_>,
        ordinal: usize,
        index: Option<i32>,
    ) -> Result<()> {
        let mut label = block
            .label
            .as_ref()
            .map(|n| n.kind.to_owned())
            .unwrap_or_else(|| format!("$gen{ordinal}"));
        if let Some(i) = index {
            label.push_str(&format!("[{i}]"));
        }
        let prefix = self.enter(&label, &block.span)?;
        let local = self.scope.block(&block.items)?;
        let outer = std::mem::replace(&mut self.scope, local);
        let bindings = self.signals.clone();
        // A local parameter or loop index can shadow a hardware binding.
        // It must never remain visible as a driver target or a clock.
        self.signals.retain(|name, _| {
            matches!(
                self.scope.lookup(name).map(|s| s.kind),
                Some(SymbolKind::Port(_) | SymbolKind::Net(_))
            )
        });
        self.items(file, &block.items)?;
        self.signals = bindings;
        self.scope = outer;
        self.prefix = prefix;
        Ok(())
    }

    fn generate(&mut self, file: &Ast<'_>, g: &Generate<'_>, ordinal: usize) -> Result<()> {
        match &g.kind {
            G::Region(_) => {
                return Err(Error::at(
                    "E_UNSUPPORTED",
                    &g.span,
                    "nested explicit generate region",
                ))
            }
            G::If {
                condition,
                then_branch,
                else_branch,
            } => {
                if self.scope.eval(condition)?.truth() {
                    self.block(file, then_branch, ordinal, None)?;
                } else if let Some(other) = else_branch {
                    self.block(file, other, ordinal, None)?;
                }
            }
            G::For {
                declares_genvar,
                index,
                initial,
                condition,
                step,
                body,
            } => {
                if !declares_genvar
                    && !matches!(self.scope.lookup(index.kind),Some(s) if s.kind==SymbolKind::Genvar)
                {
                    return Err(Error::at(
                        "E_PARAM",
                        &index.span,
                        "generate index must be a declared genvar",
                    ));
                }
                let advance = stepper(index, step)?;
                let mut i = genvar(&self.scope, initial)?;
                let outer = self.scope.clone();
                let mut seen = BTreeSet::new();
                loop {
                    self.scope.bind_index(index, i);
                    if !self.scope.eval(condition)?.truth() {
                        break;
                    }
                    if !seen.insert(i) {
                        return Err(Error::at(
                            "E_LIMIT",
                            &step.span,
                            "generate loop repeats an index",
                        ));
                    }
                    self.block(file, body, ordinal, Some(i))?;
                    i = advance(&self.scope, i)?;
                }
                self.scope = outer;
            }
        }
        Ok(())
    }
}

pub(crate) fn stepper<'a>(
    index: &sv_frontend::ast::Name<'_>,
    step: &'a sv_frontend::ast::Spanned<Step<'a>>,
) -> Result<impl Fn(&Scope, i32) -> Result<i32> + 'a> {
    let (target, delta, assign) = match &step.kind {
        Step::Increment(n) | Step::PrefixIncrement(n) => (n, 1, None),
        Step::Decrement(n) | Step::PrefixDecrement(n) => (n, -1, None),
        Step::AddAssign(n, e) => (n, 1, Some(e)),
        Step::SubAssign(n, e) => (n, -1, Some(e)),
        Step::Assign(n, e) => (n, 0, Some(e)),
    };
    if target.kind != index.kind {
        return Err(Error::at(
            "E_PARAM",
            &step.span,
            "step must update the loop index",
        ));
    }
    Ok(move |scope: &Scope, i: i32| {
        let amount = if let Some(e) = assign {
            genvar(scope, e)?
        } else {
            1
        };
        match delta {
            0 => Some(amount),
            1 => i.checked_add(amount),
            _ => i.checked_sub(amount),
        }
        .ok_or_else(|| Error::at("E_LIMIT", &step.span, "loop index overflow"))
    })
}

pub(crate) fn genvar(scope: &Scope, expr: &sv_frontend::ast::Expr<'_>) -> Result<i32> {
    scope
        .analyze(expr, Some(Type::INT))?
        .require_constant()?
        .integer()
        .to_i32()
        .ok_or_else(|| Error::at("E_LIMIT", &expr.span, "genvar exceeds signed 32-bit range"))
}
