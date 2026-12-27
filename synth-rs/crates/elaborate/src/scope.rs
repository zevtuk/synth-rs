//! Compilation-unit and module scopes. Parameter dependencies are scheduled
//! iteratively so a long dependency chain does not consume the call stack.
use crate::{
    width::limit, Constant, ElaborateError as Error, PackedRange, Result, Type, MAX_WIDTH,
};
use num_traits::ToPrimitive;
use std::collections::{BTreeMap, BTreeSet};
use sv_frontend::{
    ast::{
        self, Connection, DataKind, DataType, Direction, Expr, ExprKind as E, FileItemKind,
        ModuleItemKind as Item, Name, NetKind, ParamDecl, SelectKind,
    },
    SourceSpan,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymbolKind {
    Parameter,
    Localparam,
    Port(Direction),
    Net(NetKind),
    Genvar,
    Instance,
}

#[derive(Debug, Clone)]
pub struct Symbol {
    pub(crate) split: Option<usize>,
    pub(crate) array: bool,
    pub kind: SymbolKind,
    pub span: SourceSpan,
    pub ty: Option<Type>,
    pub dimensions: Vec<PackedRange>,
    pub value: Option<Constant>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Truncation {
    pub parameter: String,
    pub span: SourceSpan,
    pub from: u32,
    pub to: u32,
}

#[derive(Default, Debug, Clone)]
pub struct Scope {
    symbols: BTreeMap<String, Symbol>,
    /// Non-fatal, explicit parameter assignment truncations.
    pub truncations: Vec<Truncation>,
}

impl Scope {
    pub fn lookup(&self, name: &str) -> Option<&Symbol> {
        self.symbols.get(name)
    }

    pub fn for_module(file: &ast::Ast<'_>, top: &str) -> Result<Self> {
        Self::resolve(file, top, None)
    }

    /// Evaluate override expressions in the caller's scope. Target parameter
    /// types and defaults are evaluated in the instantiated module's scope.
    pub fn for_instance(
        file: &ast::Ast<'_>,
        instance: &ast::Instance<'_>,
        parent: &Scope,
    ) -> Result<Self> {
        Self::resolve(file, instance.module_name.kind, Some((instance, parent)))
    }

    fn resolve(
        file: &ast::Ast<'_>,
        top: &str,
        caller: Option<(&ast::Instance<'_>, &Scope)>,
    ) -> Result<Self> {
        let mut modules = BTreeMap::new();
        let mut globals = vec![];
        for item in &file.items {
            match &item.kind {
                FileItemKind::Module(m) => {
                    if modules.insert(m.name.kind, m).is_some() {
                        return Err(Error::at(
                            "E_HIER",
                            &m.name.span,
                            format!("duplicate module {}", m.name.kind),
                        ));
                    }
                }
                FileItemKind::Parameter(p) => globals.push(p),
                // Timing is absent and the subset always requires declared nets.
                FileItemKind::Timescale(_)
                | FileItemKind::DefaultNettypeNone
                | FileItemKind::DefaultNettypeWire
                | FileItemKind::ResetAll => {}
            }
        }
        let m = modules.get(top).ok_or_else(|| {
            Error::at(
                "E_HIER",
                caller.map_or(&file.span, |(i, _)| &i.module_name.span),
                format!("unknown module {top}"),
            )
        })?;
        let mut scope = Self::default();
        for p in &globals {
            scope.declare(&p.name, param_kind(p))?;
        }
        scope.parameters(&globals, &BTreeMap::new())?;
        let mut params = m.params.iter().collect::<Vec<_>>();
        let mut signals = vec![];
        let mut locals = Self::default();
        for p in &m.params {
            locals.declare(&p.name, param_kind(p))?;
        }
        for p in &m.ports {
            locals.declare(&p.name, SymbolKind::Port(p.direction))?;
            let ty = p.ty.as_ref();
            signals.push((
                &p.name,
                ty.and_then(|t| t.signed),
                ty.map_or(&[][..], |t| &t.dimensions[..]),
                None,
            ));
        }
        locals.collect_items(&m.items, &mut params, &mut signals)?;
        // A module declaration shadows a compilation-unit parameter.
        scope.symbols.extend(locals.symbols);
        let mut overrides = BTreeMap::new();
        if let Some((instance, parent)) = caller {
            // A parameter port list makes body parameters local to this module.
            let header_len = if m.params.is_empty() {
                params.len()
            } else {
                m.params.len()
            };
            let eligible: Vec<_> = params[..header_len]
                .iter()
                .filter(|p| !p.is_local)
                .collect();
            for (idx, c) in instance.params.iter().enumerate() {
                let p = match &c.name {
                    Some(name) => eligible.iter().find(|p| p.name.kind == name.kind),
                    None => eligible.get(idx),
                }
                .ok_or_else(|| {
                    Error::at(
                        "E_PARAM",
                        &c.span,
                        "unknown, local or excess parameter override",
                    )
                })?;
                if overrides.insert(p.name.kind, (parent, c)).is_some() {
                    return Err(Error::at(
                        "E_PARAM",
                        &c.span,
                        format!("duplicate override for {}", p.name.kind),
                    ));
                }
            }
        }
        scope.parameters(&params, &overrides)?;
        scope.resolve_signals(signals)?;
        Ok(scope)
    }

    pub(crate) fn block(&self, items: &[ast::ModuleItem<'_>]) -> Result<Self> {
        let mut locals = Self::default();
        let mut params = vec![];
        let mut signals = vec![];
        locals.collect_items(items, &mut params, &mut signals)?;
        let mut scope = self.clone();
        scope.symbols.extend(locals.symbols);
        scope.parameters(&params, &BTreeMap::new())?;
        scope.resolve_signals(signals)?;
        Ok(scope)
    }

    pub(crate) fn mark_split(&mut self, name: &str, index: usize) {
        self.symbols.get_mut(name).unwrap().split = Some(index);
    }

    pub(crate) fn bind_index(&mut self, name: &Name<'_>, value: i32) {
        let constant = Constant::new((value as u32).into(), Type::INT);
        self.symbols.insert(
            name.kind.into(),
            Symbol {
                split: None,
                array: false,
                kind: SymbolKind::Localparam,
                span: name.span.clone(),
                ty: Some(Type::INT),
                dimensions: vec![PackedRange { left: 31, right: 0 }],
                value: Some(constant),
            },
        );
    }

    fn collect_items<'a>(
        &mut self,
        items: &'a [ast::ModuleItem<'a>],
        params: &mut Vec<&'a ParamDecl<'a>>,
        signals: &mut Vec<SignalDecl<'a>>,
    ) -> Result<()> {
        for item in region_items(items) {
            match &item.kind {
                Item::Parameter(p) => {
                    self.declare(&p.name, param_kind(p))?;
                    params.push(p);
                }
                Item::Net(n) => {
                    self.declare(&n.name, SymbolKind::Net(n.net_kind))?;
                    let array = if n.net_kind == NetKind::Wire {
                        n.unpacked.as_deref()
                    } else {
                        None
                    };
                    signals.push((&n.name, n.signed, &n.dimensions[..], array));
                }
                Item::Genvar(n) => self.declare(n, SymbolKind::Genvar)?,
                Item::Instance(i) => self.declare(&i.instance_name, SymbolKind::Instance)?,
                Item::Error(_) | Item::Assign(_) | Item::Always(_) | Item::Generate(_) => {}
            }
        }
        Ok(())
    }

    // Direct lowering recognizes synchronous memories before expression
    // analysis. Typed RTL needs indexed variable reads and writes to pass
    // through the same selection analysis as unpacked wires.
    pub(crate) fn type_array(&mut self, n: &ast::NetDecl<'_>) -> Result<()> {
        self.resolve_signals(vec![(
            &n.name,
            n.signed,
            &n.dimensions,
            n.unpacked.as_deref(),
        )])
    }

    fn resolve_signals(&mut self, signals: Vec<SignalDecl<'_>>) -> Result<()> {
        for (name, signed, dims, array) in signals {
            let (mut width, mut dimensions) = self.dimensions(dims)?;
            if let Some(range) = array {
                if signed == Some(true) {
                    return Err(Error::at(
                        "E_UNSUPPORTED",
                        &range.span,
                        "signed unpacked wire elements",
                    ));
                }
                let (count, mut outer) = self.dimensions(std::slice::from_ref(range))?;
                width = width
                    .checked_mul(count)
                    .filter(|&w| w <= MAX_WIDTH)
                    .ok_or_else(|| limit(&range.span))?;
                dimensions.insert(0, outer.pop().unwrap());
            }
            let symbol = self.symbols.get_mut(name.kind).expect("declared signal");
            symbol.ty = Some(Type {
                width,
                signed: signed.unwrap_or(false),
            });
            symbol.array = array.is_some();
            symbol.dimensions = dimensions;
        }
        Ok(())
    }

    fn declare(&mut self, name: &Name<'_>, kind: SymbolKind) -> Result<()> {
        if let Some(prev) = self.lookup(name.kind) {
            let code = if matches!(kind, SymbolKind::Parameter | SymbolKind::Localparam) {
                "E_PARAM"
            } else {
                "E_HIER"
            };
            let mut err = Error::at(
                code,
                &name.span,
                format!("duplicate declaration of {}", name.kind),
            );
            err.notes.push(format!(
                "first declared at {}:{}:{}",
                prev.span.file, prev.span.line, prev.span.column
            ));
            return Err(err);
        }
        self.symbols.insert(
            name.kind.to_owned(),
            Symbol {
                split: None,
                array: false,
                kind,
                span: name.span.clone(),
                ty: None,
                dimensions: vec![],
                value: None,
            },
        );
        Ok(())
    }

    pub(crate) fn bound(&self, e: &Expr<'_>) -> Result<i64> {
        let n = self.eval(e).map_err(parameter_error)?;
        n.integer().to_i64().ok_or_else(|| {
            Error::at(
                "E_LIMIT",
                &e.span,
                "packed bound exceeds signed 64-bit range",
            )
        })
    }

    fn dimensions(&self, ranges: &[ast::PackedRange<'_>]) -> Result<(u32, Vec<PackedRange>)> {
        let mut width = 1u32;
        let mut dims = vec![];
        for range in ranges {
            let dim = PackedRange {
                left: self.bound(&range.left)?,
                right: self.bound(&range.right)?,
            };
            width = width
                .checked_mul(dim.size(&range.span)?)
                .filter(|&w| w <= MAX_WIDTH)
                .ok_or_else(|| limit(&range.span))?;
            dims.push(dim);
        }
        Ok((width, dims))
    }

    fn parameter_type(&self, t: Option<&DataType<'_>>) -> Result<(Option<Type>, Vec<PackedRange>)> {
        let Some(t) = t else {
            return Ok((None, vec![]));
        };
        let (mut width, dims) = self.dimensions(&t.dimensions)?;
        let integer = matches!(t.kind, Some(DataKind::Int | DataKind::Integer));
        if integer {
            width = 32;
        }
        if t.kind.is_none() && dims.is_empty() {
            return Ok((None, dims));
        }
        Ok((
            Some(Type {
                width,
                signed: t.signed.unwrap_or(integer),
            }),
            dims,
        ))
    }

    fn parameters(
        &mut self,
        params: &[&ParamDecl<'_>],
        overrides: &BTreeMap<&str, (&Scope, &Connection<'_>)>,
    ) -> Result<()> {
        let indices: BTreeMap<_, _> = params
            .iter()
            .enumerate()
            .map(|(i, p)| (p.name.kind, i))
            .collect();
        let mut ready = BTreeSet::new();
        let mut pending = vec![];
        let mut users = vec![vec![]; params.len()];
        for (i, p) in params.iter().enumerate() {
            let mut deps = BTreeSet::new();
            let mut visit = |name: &str, span: &SourceSpan| {
                if let Some(&index) = indices.get(name) {
                    deps.insert(index);
                } else if self.lookup(name).and_then(|s| s.value.as_ref()).is_none() {
                    return Err(Error::at(
                        "E_PARAM",
                        span,
                        format!("{name} is not a constant parameter"),
                    ));
                }
                Ok(())
            };
            if !overrides.contains_key(p.name.kind) {
                references(&p.value_expr, &mut visit)?;
            }
            if let Some(t) = &p.ty {
                for r in t.dimensions.iter() {
                    references(&r.left, &mut visit)?;
                    references(&r.right, &mut visit)?;
                }
            }
            if deps.is_empty() {
                ready.insert(i);
            }
            for &dep in &deps {
                users[dep].push(i);
            }
            pending.push(deps);
        }
        while let Some(i) = ready.pop_first() {
            let p = params[i];
            let (target, mut dims) = self.parameter_type(p.ty.as_ref())?;
            let analysis = match overrides.get(p.name.kind) {
                Some((parent, c)) => parent.analyze(&c.value, target),
                None => self.analyze(&p.value_expr, target),
            }
            .map_err(parameter_error)?;
            if analysis.operation.width > analysis.ty.width {
                self.truncations.push(Truncation {
                    parameter: p.name.kind.into(),
                    span: analysis.expr.span.clone(),
                    from: analysis.operation.width,
                    to: analysis.ty.width,
                });
            }
            let mut value = analysis.require_constant()?;
            if target.is_none() {
                if let Some(signed) = p.ty.as_ref().and_then(|t| t.signed) {
                    value.ty.signed = signed;
                }
            }
            if dims.is_empty() && (target.is_none() || value.ty.width > 1) {
                dims.push(PackedRange {
                    left: i64::from(value.ty.width) - 1,
                    right: 0,
                });
            }
            let symbol = self
                .symbols
                .get_mut(p.name.kind)
                .expect("declared parameter");
            symbol.ty = Some(value.ty);
            symbol.value = Some(value);
            symbol.dimensions = dims;
            for &user in &users[i] {
                pending[user].remove(&i);
                if pending[user].is_empty() {
                    ready.insert(user);
                }
            }
        }
        if let Some(mut i) = pending.iter().position(|set| !set.is_empty()) {
            let mut seen = BTreeSet::new();
            while seen.insert(i) {
                i = *pending[i]
                    .first()
                    .expect("blocked parameter has a dependency");
            }
            let name = &params[i].name;
            return Err(Error::at(
                "E_PARAM",
                &name.span,
                format!("cyclic parameter dependency through {}", name.kind),
            ));
        }
        Ok(())
    }
}

fn param_kind(p: &ParamDecl<'_>) -> SymbolKind {
    if p.is_local {
        SymbolKind::Localparam
    } else {
        SymbolKind::Parameter
    }
}

fn parameter_error(mut error: Error) -> Error {
    if error.code == "E_UNDRIVEN" {
        error.code = "E_PARAM";
    }
    error
}

fn references(e: &Expr<'_>, visit: &mut impl FnMut(&str, &SourceSpan) -> Result<()>) -> Result<()> {
    match &e.kind {
        E::Ident(name) => visit(name, &e.span)?,
        E::Literal(_) => {}
        E::SignCast { operand, .. }
        | E::Unary { operand, .. }
        | E::Paren(operand)
        | E::Clog2(operand) => references(operand, visit)?,
        E::Binary { lhs, rhs, .. }
        | E::Replicate {
            count: lhs,
            body: rhs,
        } => {
            references(lhs, visit)?;
            references(rhs, visit)?;
        }
        E::Ternary {
            condition,
            then_expr,
            else_expr,
        } => {
            references(condition, visit)?;
            references(then_expr, visit)?;
            references(else_expr, visit)?;
        }
        E::Concat(parts) => {
            for part in parts {
                references(part, visit)?;
            }
        }
        E::Select { value, select } => {
            references(value, visit)?;
            match &select.kind {
                SelectKind::Bit(i) => references(i, visit)?,
                SelectKind::Part { left, right }
                | SelectKind::Indexed {
                    base: left,
                    width: right,
                    ..
                } => {
                    references(left, visit)?;
                    references(right, visit)?;
                }
            }
        }
    }
    Ok(())
}

type SignalDecl<'a> = (
    &'a Name<'a>,
    Option<bool>,
    &'a [ast::PackedRange<'a>],
    Option<&'a ast::PackedRange<'a>>,
);

// An explicit region does not introduce a lexical scope.
pub(crate) fn region_items<'a>(
    items: &'a [ast::ModuleItem<'a>],
) -> impl Iterator<Item = &'a ast::ModuleItem<'a>> {
    items.iter().flat_map(|item| {
        if let Item::Generate(g) = &item.kind {
            if let ast::GenerateKind::Region(body) = &g.kind {
                return body.as_slice();
            }
        }
        std::slice::from_ref(item)
    })
}
