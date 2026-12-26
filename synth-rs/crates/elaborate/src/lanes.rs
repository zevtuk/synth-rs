//! Split only nets with static continuous part drivers. Each accessed bit
//! has one IR signal, shared by all generate iterations and validated for
//! missing/duplicate drivers and cycles by the ordinary word validator.
use crate::{
    lower::{Lower, Value},
    Conversion, ElaborateError as Error, Result, Selection, SymbolKind, Type, TypedExpr,
};
use std::collections::{BTreeMap, BTreeSet};
use sv_frontend::{
    ast::{
        Direction, Expr, ExprKind as E, GenerateKind as G, ModuleItem, ModuleItemKind as Item, Name,
    },
    SourceSpan,
};

pub(crate) struct Lanes {
    name: String,
    bits: BTreeMap<u32, Value>,
}

fn selected<'a>(e: &Expr<'a>, names: &mut BTreeSet<&'a str>) {
    match &e.kind {
        E::Concat(parts) => {
            for p in parts {
                selected(p, names)
            }
        }
        E::Select { .. } => {
            if let Some(n) = base_name(e) {
                names.insert(n);
            }
        }
        _ => {}
    }
}

pub(crate) fn collect<'a>(items: &[ModuleItem<'a>], names: &mut BTreeSet<&'a str>) {
    for item in items {
        match &item.kind {
            Item::Assign(a) => selected(&a.lhs, names),
            Item::Generate(g) => match &g.kind {
                G::Region(body) => collect(body, names),
                G::If {
                    then_branch,
                    else_branch,
                    ..
                } => {
                    collect(&then_branch.items, names);
                    if let Some(b) = else_branch {
                        collect(&b.items, names);
                    }
                }
                G::For { body, .. } => collect(&body.items, names),
            },
            _ => {}
        }
    }
}

fn base_name<'a>(mut e: &Expr<'a>) -> Option<&'a str> {
    while let E::Select { value, .. } = &e.kind {
        e = value;
    }
    if let E::Ident(n) = e.kind {
        Some(n)
    } else {
        None
    }
}

impl Lower {
    pub(crate) fn split_net(&mut self, name: &Name<'_>) {
        self.scope.mark_split(name.kind, self.lanes.len());
        self.lanes.push(Lanes {
            name: format!("{}{}", self.prefix, name.kind),
            bits: BTreeMap::new(),
        });
        self.signals.remove(name.kind);
    }

    pub(crate) fn split_id(&self, e: &Expr<'_>) -> Option<usize> {
        self.scope.lookup(base_name(e)?)?.split
    }

    fn bits(&mut self, id: usize, mut node: &TypedExpr<'_>, width: u32) -> Result<Vec<Value>> {
        let mut offset = 0;
        while let Some(sel) = node.selection {
            let Selection::Static { lsb } = sel else {
                return Err(Error::at(
                    "E_UNSUPPORTED",
                    &node.expr.span,
                    "split nets require static selects",
                ));
            };
            offset += lsb;
            node = &node.operands[0];
        }
        let lanes = &mut self.lanes[id];
        let mut result = Vec::new();
        for i in (offset..offset + width).rev() {
            let v = match lanes.bits.entry(i) {
                std::collections::btree_map::Entry::Occupied(e) => *e.get(),
                std::collections::btree_map::Entry::Vacant(e) => {
                    let bit = self
                        .builder
                        .add_signal(
                            format!("{}$lane[{i}]", lanes.name),
                            1,
                            false,
                            Some(crate::lower::location(&node.expr.span)),
                        )
                        .map_err(|err| crate::lower::diagnostic(err, &node.expr.span))?;
                    *e.insert(Value {
                        id: bit,
                        ty: Type::BIT,
                    })
                }
            };
            result.push(v);
        }
        Ok(result)
    }

    pub(crate) fn lane_targets(
        &mut self,
        lhs: &Expr<'_>,
        procedural: bool,
        out: &mut Vec<Value>,
    ) -> Result<bool> {
        let Some(id) = self.split_id(lhs) else {
            return Ok(false);
        };
        if procedural {
            return Err(Error::at(
                "E_UNSUPPORTED",
                &lhs.span,
                "cannot mix procedural and split net drivers",
            ));
        }
        let node = self.scope.analyze(lhs, None)?;
        out.extend(self.bits(id, &node, node.ty.width)?);
        Ok(true)
    }

    pub(crate) fn read_lanes(&mut self, id: usize, node: &TypedExpr<'_>) -> Result<Value> {
        // A narrowing assignment does not consume discarded high lanes.
        let width = node.ty.width.min(node.natural.width);
        let parts = self
            .bits(id, node, width)?
            .into_iter()
            .map(|v| v.id)
            .collect();
        let s = &node.expr.span;
        let mut value = self.emit(
            Type {
                width,
                signed: false,
            },
            s,
            |y| ir::CellKind::Concat { parts, y },
        )?;
        if node.natural.signed && width == node.natural.width {
            value = self.convert(value, Conversion::Reinterpret(true), s)?;
        }
        for &step in &node.conversions {
            if !matches!(step, Conversion::Truncate(_)) {
                value = self.convert(value, step, s)?;
            }
        }
        Ok(value)
    }

    pub(crate) fn split_ports(
        &mut self,
        names: &BTreeSet<&str>,
    ) -> Vec<(Value, String, SourceSpan)> {
        let mut outputs = vec![];
        for &name in names {
            let Some(symbol) = self.scope.lookup(name) else {
                continue;
            };
            if symbol.kind != SymbolKind::Port(Direction::Output) || symbol.split.is_some() {
                continue;
            }
            let span = symbol.span.clone();
            let port = self.signals[name];
            self.split_net(&sv_frontend::ast::Spanned {
                kind: name,
                span: span.clone(),
            });
            outputs.push((port, name.to_owned(), span));
        }
        outputs
    }
}
