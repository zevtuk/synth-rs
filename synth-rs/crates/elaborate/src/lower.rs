//! Construction for one selected top module. Declare all source
//! signals before building any cells so source order cannot affect wiring.
use crate::{ElaborateError as Error, Result, Scope, Type};
use ir::{CellKind, SignalId, WordBuilder, WordNetlist};
use std::collections::{BTreeMap, BTreeSet};
use sv_frontend::{
    ast::{self, DataKind, FileItemKind, Name, NetKind},
    SourceSpan,
};

pub fn elaborate(ast: &ast::Ast<'_>) -> Result<WordNetlist> {
    let mut modules = ast.items.iter().filter_map(|item| match &item.kind {
        FileItemKind::Module(m) => Some(m),
        _ => None,
    });
    let Some(m) = modules.next() else {
        return Err(Error::at("E_HIER", &ast.span, "no module to elaborate"));
    };
    if modules.next().is_some() {
        return Err(Error::at(
            "E_HIER",
            &ast.span,
            "multiple modules, select one with elaborate_top",
        ));
    }
    elaborate_top(ast, m.name.kind)
}

/// Specialize and flatten a named top, then validate the complete netlist.
pub fn elaborate_top(file: &ast::Ast<'_>, top: &str) -> Result<WordNetlist> {
    let scope = Scope::for_module(file, top)?;
    let m = file
        .items
        .iter()
        .find_map(|item| match &item.kind {
            FileItemKind::Module(m) if m.name.kind == top => Some(m),
            _ => None,
        })
        .ok_or_else(|| Error::at("E_HIER", &file.span, "missing top module"))?;
    let mut l = Lower {
        scope,
        builder: WordBuilder::new(top),
        signals: BTreeMap::new(),
        wires: BTreeSet::new(),
        inputs: BTreeSet::new(),
        prefix: String::new(),
        active: vec![top.into()],
        expansions: 0,
        paths: BTreeSet::new(),
        next: 0,
        lanes: vec![],
    };
    l.builder.set_span(location(&m.span));
    for port in &m.ports {
        let value = l.declare_port(port)?;
        if port.direction == ast::Direction::Input {
            l.inputs.insert(value.id);
        }
        let dir = match port.direction {
            ast::Direction::Input => ir::Direction::Input,
            ast::Direction::Output => ir::Direction::Output,
        };
        l.builder
            .add_port(port.name.kind, dir, value.id, Some(location(&port.span)));
    }
    l.items(file, &m.items)?;
    l.builder.finish().map_err(|e| diagnostic(e, &m.span))
}

pub(crate) fn location(s: &SourceSpan) -> ir::SourceSpan {
    ir::SourceSpan {
        file: s.file.clone(),
        start: s.start,
        end: s.end,
        line: s.line,
        column: s.column,
    }
}

pub(crate) fn diagnostic(e: ir::WordError, fallback: &SourceSpan) -> Error {
    let span = e
        .span
        .map(|s| SourceSpan {
            file: s.file,
            start: s.start,
            end: s.end,
            line: s.line,
            column: s.column,
        })
        .unwrap_or_else(|| fallback.clone());
    Error {
        code: e.code,
        span,
        message: e.message,
        notes: e.notes,
        layer: "elaborate",
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) struct Value {
    pub id: SignalId,
    pub ty: Type,
}

/// Only local targets appear here. None denotes a path without a definition.
pub(crate) type Env = BTreeMap<SignalId, Option<Value>>;

pub(crate) struct Lower {
    pub scope: Scope,
    pub(crate) builder: WordBuilder,
    pub signals: BTreeMap<String, Value>,
    pub wires: BTreeSet<SignalId>,
    pub inputs: BTreeSet<SignalId>,
    pub prefix: String,
    pub active: Vec<String>,
    pub expansions: usize,
    pub paths: BTreeSet<String>,
    pub lanes: Vec<crate::lanes::Lanes>,
    next: u64,
}
impl Lower {
    pub fn cell(&mut self, kind: CellKind, span: &SourceSpan) -> Result<()> {
        self.builder
            .add_cell(kind, Some(location(span)))
            .map_err(|e| diagnostic(e, span))?;
        Ok(())
    }
    pub fn declare_port(&mut self, port: &ast::PortDecl<'_>) -> Result<Value> {
        let wire = matches!(
            port.ty.as_ref().and_then(|t| t.kind),
            None | Some(DataKind::Net(NetKind::Wire))
        );
        self.declare(&port.name, wire)
    }
    pub fn declare(&mut self, name: &Name<'_>, wire: bool) -> Result<Value> {
        let ty = self
            .scope
            .lookup(name.kind)
            .and_then(|s| s.ty)
            .ok_or_else(|| Error::at("E_INTERNAL", &name.span, "missing declaration type"))?;
        let id = self
            .builder
            .add_signal(
                format!("{}{}", self.prefix, name.kind),
                ty.width,
                ty.signed,
                Some(location(&name.span)),
            )
            .map_err(|e| diagnostic(e, &name.span))?;
        if wire {
            self.wires.insert(id);
        }
        let value = Value { id, ty };
        self.signals.insert(name.kind.into(), value);
        Ok(value)
    }

    pub fn emit(
        &mut self,
        ty: Type,
        span: &SourceSpan,
        make: impl FnOnce(SignalId) -> CellKind,
    ) -> Result<Value> {
        // Simple source identifiers cannot begin with '$'.
        let name = format!("$tmp{}", self.next);
        self.next += 1;
        let id = self
            .builder
            .add_signal(name, ty.width, ty.signed, Some(location(span)))
            .map_err(|e| diagnostic(e, span))?;
        self.builder
            .add_cell(make(id), Some(location(span)))
            .map_err(|e| diagnostic(e, span))?;
        Ok(Value { id, ty })
    }

    pub fn drive(&mut self, y: SignalId, value: Value, span: &SourceSpan) -> Result<()> {
        self.builder
            .add_cell(
                CellKind::Unary {
                    op: ir::UnaryOp::Copy,
                    a: value.id,
                    y,
                },
                Some(location(span)),
            )
            .map_err(|e| diagnostic(e, span))?;
        Ok(())
    }
}
