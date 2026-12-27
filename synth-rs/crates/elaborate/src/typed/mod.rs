//! Native AST to owned, hierarchical Typed RTL. No word cells are built here.
mod expression;
mod hierarchy;
mod process;

use crate::{lower::location, ElaborateError, Scope, Type};
use rtl_ir as r;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use sv_frontend::{ast, SourceSpan};

type Result<T> = std::result::Result<T, r::IrError>;

impl From<ElaborateError> for r::IrError {
    fn from(e: ElaborateError) -> Self {
        Self {
            code: e.code,
            layer: e.layer,
            message: e.message,
            span: Some(location(&e.span)),
            notes: e.notes,
        }
    }
}

fn error(code: &'static str, span: &SourceSpan, message: impl Into<String>) -> r::IrError {
    ElaborateError::at(code, span, message).into()
}

/// Elaborate one selected top into an owned R4 builder. Supply each source
/// under the path used by parse_file. Call Design::finish before lowering.
pub fn typed_rtl(ast: &ast::Ast<'_>, top: &str, sources: &[(&str, &str)]) -> Result<r::Design> {
    let mut d = r::Design::new()?;
    let mut files = BTreeMap::new();
    for &(name, text) in sources {
        let id = d.add_file(name, text.as_bytes())?;
        if files.insert(name, (id, text)).is_some() {
            return Err(error(
                "E_SPAN",
                &ast.span,
                format!("duplicate source {name}"),
            ));
        }
    }
    let mut p = Producer {
        d,
        files,
        active: vec![],
        paths: HashSet::new(),
        expansions: 0,
    };
    let scope = Scope::for_module(ast, top)?;
    let module = module(ast, top, &ast.span)?;
    let span = p.span(&module.span)?;
    let owner = p.d.add_instance(None, top, top, span)?;
    let frame = p.ports(owner, scope, module)?;
    p.active.push(top.into());
    p.items(ast, frame, &module.items)?;
    Ok(p.d)
}

fn module<'a>(
    file: &'a ast::Ast<'a>,
    name: &str,
    s: &SourceSpan,
) -> Result<&'a ast::ModuleDecl<'a>> {
    file.items
        .iter()
        .find_map(|item| match &item.kind {
            ast::FileItemKind::Module(m) if m.name.kind == name => Some(m),
            _ => None,
        })
        .ok_or_else(|| error("E_HIER", s, format!("unknown module {name}")))
}

struct Producer<'a> {
    d: r::Design,
    files: BTreeMap<&'a str, (r::FileId, &'a str)>,
    active: Vec<String>,
    paths: HashSet<(r::InstanceId, String)>,
    expansions: usize,
}

// A generate block inherits hardware names. A module starts a fresh map.
struct Frame {
    owner: r::InstanceId,
    scope: Scope,
    signals: BTreeMap<String, r::SignalId>,
    prefix: String,
    depth: usize,
}

impl Frame {
    fn signal(&self, name: &str, s: &SourceSpan) -> Result<r::SignalId> {
        self.signals.get(name).copied().ok_or_else(|| {
            error(
                "E_UNDRIVEN",
                s,
                format!("no hardware declaration for {name}"),
            )
        })
    }
}

impl Producer<'_> {
    fn span(&mut self, s: &SourceSpan) -> Result<r::SpanId> {
        let &(file, _) = self
            .files
            .get(s.file.as_ref())
            .ok_or_else(|| error("E_SPAN", s, format!("missing source {}", s.file)))?;
        let id = self.d.add_span(file, s.start, s.end)?;
        if self.d.span(id)? != &location(s) {
            return Err(error("E_SPAN", s, "source location disagrees with AST"));
        }
        Ok(id)
    }

    fn packed(&mut self, ty: Type, dims: &[crate::PackedRange], s: r::SpanId) -> Result<r::TypeId> {
        let ranges = dims
            .iter()
            .map(|x| r::Range {
                left: x.left,
                right: x.right,
            })
            .collect::<Vec<_>>();
        self.d.add_packed(ty.width, ty.signed, &ranges, s)
    }

    fn value_type(&self, id: r::TypeId) -> Result<Type> {
        match self.d.ty(id)? {
            r::Type::Packed(p) => Ok(Type {
                width: p.width(),
                signed: p.signed,
            }),
            r::Type::Array { span, .. } => Err(r::IrError {
                code: "E_WIDTH",
                layer: "rtl",
                message: "array requires an index".into(),
                span: Some(self.d.span(*span)?.clone()),
                notes: vec![],
            }),
        }
    }
}
