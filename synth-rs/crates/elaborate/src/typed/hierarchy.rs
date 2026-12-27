use super::*;
use crate::{
    hierarchy::{genvar, stepper, MAX_DEPTH, MAX_EXPANSIONS},
    scope::region_items,
    SymbolKind,
};
use ast::{DeclAssignment, GenerateKind as G, ModuleItemKind as Item, NetKind};

impl Producer<'_> {
    pub(super) fn ports(
        &mut self,
        owner: r::InstanceId,
        scope: Scope,
        m: &ast::ModuleDecl<'_>,
    ) -> Result<Frame> {
        let mut f = Frame {
            owner,
            scope,
            signals: BTreeMap::new(),
            prefix: String::new(),
            depth: 0,
        };
        for port in &m.ports {
            let wire = matches!(
                port.ty.as_ref().and_then(|t| t.kind),
                None | Some(ast::DataKind::Net(NetKind::Wire))
            );
            let span = self.span(&port.span)?;
            let signal = self.declare(&mut f, &port.name, wire, None, span)?;
            let direction = match port.direction {
                ast::Direction::Input => r::PortDirection::Input,
                ast::Direction::Output => r::PortDirection::Output,
            };
            self.d.add_port(
                owner,
                r::Port {
                    name: port.name.kind.into(),
                    direction,
                    signal,
                    span,
                },
            )?;
        }
        Ok(f)
    }

    fn declare(
        &mut self,
        f: &mut Frame,
        name: &ast::Name<'_>,
        wire: bool,
        initial: Option<&ast::Expr<'_>>,
        span: r::SpanId,
    ) -> Result<r::SignalId> {
        let sym = f
            .scope
            .lookup(name.kind)
            .ok_or_else(|| error("E_INTERNAL", &name.span, "missing symbol"))?;
        let mut ty = sym
            .ty
            .ok_or_else(|| error("E_INTERNAL", &name.span, "missing type"))?;
        let id = if sym.array {
            let (outer, inner) = sym
                .dimensions
                .split_first()
                .ok_or_else(|| error("E_WIDTH", &name.span, "missing unpacked bounds"))?;
            let bounds = r::Range {
                left: outer.left,
                right: outer.right,
            };
            ty.width /= bounds.size()? as u32;
            let element = self.packed(ty, inner, span)?;
            self.d.add_array(element, bounds, span)?
        } else {
            self.packed(ty, &sym.dimensions, span)?
        };
        let init = if let Some(rhs) = initial {
            let value = f.scope.analyze(rhs, Some(ty))?.require_constant()?;
            let origin = self.span(&rhs.span)?;
            let c = self.d.add_constant(id, &value.bits(), origin)?;
            Some(self.d.add_expr(id, r::ExprKind::Bits(c), origin)?)
        } else {
            None
        };
        let kind = if wire {
            r::SignalKind::Net
        } else {
            r::SignalKind::Variable
        };
        let signal = self.d.add_signal(
            f.owner,
            &format!("{}{}", f.prefix, name.kind),
            kind,
            id,
            init,
            span,
        )?;
        f.signals.insert(name.kind.into(), signal);
        Ok(signal)
    }

    pub(super) fn items(
        &mut self,
        file: &ast::Ast<'_>,
        mut f: Frame,
        items: &[ast::ModuleItem<'_>],
    ) -> Result<()> {
        for item in region_items(items) {
            if let Item::Net(n) = &item.kind {
                if n.unpacked.is_some() && n.net_kind != NetKind::Wire {
                    f.scope.type_array(n)?;
                }
                let init = match &n.assignment {
                    Some(DeclAssignment::Initial(rhs)) => Some(rhs.as_ref()),
                    _ => None,
                };
                let span = self.span(&n.span)?;
                self.declare(&mut f, &n.name, n.net_kind == NetKind::Wire, init, span)?;
            }
        }
        for (ordinal, item) in region_items(items).enumerate() {
            match &item.kind {
                Item::Parameter(_) | Item::Genvar(_) => {}
                Item::Error(msg) => {
                    return Err(error("E_PARAM", &item.span, format!("$error: {msg}")))
                }
                Item::Net(n) => {
                    if let Some(DeclAssignment::Continuous(rhs)) = &n.assignment {
                        let lhs = ast::Spanned {
                            kind: ast::ExprKind::Ident(n.name.kind),
                            span: n.name.span.clone(),
                        };
                        self.continuous(&f, &lhs, rhs, &n.span)?;
                    }
                }
                Item::Assign(a) => self.continuous(&f, &a.lhs, &a.rhs, &a.span)?,
                Item::Always(p) => self.process(&mut f, p)?,
                Item::Instance(i) => self.instance(file, &f, i)?,
                Item::Generate(g) => self.generate(file, &mut f, g, ordinal)?,
            }
        }
        Ok(())
    }

    pub(super) fn budget(&mut self, s: &SourceSpan) -> Result<()> {
        if self.expansions >= MAX_EXPANSIONS {
            return Err(error("E_LIMIT", s, "expansion limit exceeded"));
        }
        self.expansions += 1;
        Ok(())
    }

    fn enter(&mut self, f: &Frame, name: &str, s: &SourceSpan) -> Result<String> {
        self.budget(s)?;
        if f.depth >= MAX_DEPTH {
            return Err(error("E_LIMIT", s, "hierarchy depth exceeded"));
        }
        let path = format!("{}{name}", f.prefix);
        if !self.paths.insert((f.owner, path.clone())) {
            return Err(error("E_HIER", s, "duplicate hierarchy path"));
        }
        Ok(path)
    }

    fn instance(&mut self, file: &ast::Ast<'_>, f: &Frame, i: &ast::Instance<'_>) -> Result<()> {
        let name = i.module_name.kind;
        if self.active.iter().any(|n| n == name) {
            return Err(error("E_HIER", &i.span, "recursive instantiation"));
        }
        let m = module(file, name, &i.module_name.span)?;
        let scope = Scope::for_instance(file, i, &f.scope)?;
        let path = self.enter(f, i.instance_name.kind, &i.span)?;
        let span = self.span(&i.span)?;
        let owner = self.d.add_instance(Some(f.owner), &path, name, span)?;
        let mut child = self.ports(owner, scope, m)?;
        child.depth = f.depth + 1;
        self.connect(f, &child, i, m)?;
        self.active.push(name.into());
        self.items(file, child, &m.items)?;
        self.active.pop();
        Ok(())
    }

    fn connect(
        &mut self,
        f: &Frame,
        child: &Frame,
        i: &ast::Instance<'_>,
        m: &ast::ModuleDecl<'_>,
    ) -> Result<()> {
        for (idx, c) in i.connections.iter().enumerate() {
            let p = match &c.name {
                Some(n) => m.ports.iter().find(|p| p.name.kind == n.kind),
                None => m.ports.get(idx),
            }
            .ok_or_else(|| error("E_HIER", &c.span, "unknown or excess port"))?;
            let child_port = child.signal(p.name.kind, &p.span)?;
            let ty = self.value_type(self.d.signal(child_port)?.ty)?;
            let span = self.span(&c.span)?;
            let connection = match p.direction {
                ast::Direction::Input => {
                    let node = f.scope.analyze(&c.value, Some(ty))?;
                    r::Connection::Input(self.expr(f, &node)?)
                }
                ast::Direction::Output => {
                    let node = f.scope.analyze(&c.value, None)?;
                    let target = self.target(f, &node)?;
                    let conversions = self.resize(ty, node.ty, span)?;
                    r::Connection::Output {
                        target,
                        conversions,
                    }
                }
            };
            self.d.bind(
                f.owner,
                r::Binding {
                    child_port,
                    connection,
                    span,
                },
            )?;
        }
        if i.connections.len() != m.ports.len() {
            return Err(error("E_HIER", &i.span, "missing port connection"));
        }
        Ok(())
    }

    fn block(
        &mut self,
        file: &ast::Ast<'_>,
        f: &Frame,
        b: &ast::GenerateBlock<'_>,
        ordinal: usize,
        index: Option<i32>,
    ) -> Result<()> {
        let mut label = b
            .label
            .as_ref()
            .map(|n| n.kind.into())
            .unwrap_or_else(|| format!("$gen{ordinal}"));
        if let Some(i) = index {
            label.push_str(&format!("[{i}]"));
        }
        let prefix = format!("{}.", self.enter(f, &label, &b.span)?);
        let scope = f.scope.block(&b.items)?;
        let mut signals = f.signals.clone();
        signals.retain(|name, _| {
            matches!(
                scope.lookup(name).map(|s| s.kind),
                Some(SymbolKind::Port(_) | SymbolKind::Net(_))
            )
        });
        self.items(
            file,
            Frame {
                owner: f.owner,
                scope,
                signals,
                prefix,
                depth: f.depth + 1,
            },
            &b.items,
        )
    }

    fn generate(
        &mut self,
        file: &ast::Ast<'_>,
        f: &mut Frame,
        g: &ast::Generate<'_>,
        ordinal: usize,
    ) -> Result<()> {
        match &g.kind {
            G::Region(_) => return Err(error("E_UNSUPPORTED", &g.span, "nested generate region")),
            G::If {
                condition,
                then_branch,
                else_branch,
            } => {
                if f.scope.eval(condition)?.truth() {
                    self.block(file, f, then_branch, ordinal, None)?;
                } else if let Some(other) = else_branch {
                    self.block(file, f, other, ordinal, None)?;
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
                    && !matches!(f.scope.lookup(index.kind),Some(s) if s.kind==SymbolKind::Genvar)
                {
                    return Err(error("E_PARAM", &index.span, "expected genvar"));
                }
                let advance = stepper(index, step)?;
                let mut i = genvar(&f.scope, initial)?;
                let outer = f.scope.clone();
                let mut seen = BTreeSet::new();
                loop {
                    f.scope.bind_index(index, i);
                    if !f.scope.eval(condition)?.truth() {
                        break;
                    }
                    if !seen.insert(i) {
                        return Err(error("E_LIMIT", &step.span, "generate repeats an index"));
                    }
                    self.block(file, f, body, ordinal, Some(i))?;
                    i = advance(&f.scope, i)?;
                }
                f.scope = outer;
            }
        }
        Ok(())
    }
}
