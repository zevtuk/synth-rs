//! Construction for one selected top module. Declare all source
//! signals before building any cells so source order cannot affect wiring.
use crate::{Constant, ElaborateError as Error, Result, Scope, Type};
use ir::{CellKind, SignalId, WordBuilder, WordNetlist};
use std::collections::{BTreeMap, BTreeSet};
use sv_frontend::{
    ast::{self, DataKind, FileItemKind, Name, NetKind},
    SourceSpan,
};

pub fn elaborate(ast: &ast::Ast<'_>) -> Result<WordNetlist> {
    elaborate_top(ast, single_top(ast)?)
}

/// Return the unambiguous native top when no explicit selection was given.
pub fn single_top<'a>(ast: &ast::Ast<'a>) -> Result<&'a str> {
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
    Ok(m.name.kind)
}

/// Specialize and flatten a named top, then validate the complete netlist.
pub fn elaborate_top(file: &ast::Ast<'_>, top: &str) -> Result<WordNetlist> {
    elaborate_with_reduction(file, top, crate::Reduction::Balanced)
}

/// Select the implementation for sums of independent unsigned bits.
pub fn elaborate_with_reduction(
    file: &ast::Ast<'_>,
    top: &str,
    reduction: crate::Reduction,
) -> Result<WordNetlist> {
    let candidate = lower_candidate(file, top, None, reduction)?;
    if let Some(init) = candidate.initializers.first() {
        let signal = candidate
            .net
            .module
            .signals
            .iter()
            .find(|s| s.id == init.q)
            .expect("validated DFF output");
        return Err(Error::at(
            "E_RESET",
            &init.span,
            format!(
                "{} has a {}-bit initializer requiring a proven reset contract",
                signal.name,
                init.value.ty().width
            ),
        ));
    }
    Ok(candidate.net)
}

/// Discharge startup obligations before releasing the transition netlist.
/// The caller must retain and enforce the returned first-edge assumption.
pub fn elaborate_with_reset(
    file: &ast::Ast<'_>,
    top: &str,
    port: &str,
    active: ir::Polarity,
    limits: passes::equiv::sat::Limits,
) -> Result<(WordNetlist, passes::sequential::ResetProof)> {
    let candidate = lower_candidate(file, top, Some((port, active)), crate::Reduction::Balanced)?;
    let first = candidate.initializers.first().ok_or_else(|| {
        Error::at(
            "E_RESET",
            &file.span,
            "reset qualification requires initialized state",
        )
    })?;
    let proof = passes::sequential::prove_reset(&candidate.net, port, active, limits)
        .map_err(|e| diagnostic(e, &first.span))?;
    Ok((candidate.net, proof))
}

// Only the public entry point may release a validated candidate. Initial
// values constrain the source's startup, never the hardware transition IR.
struct Candidate {
    net: WordNetlist,
    initializers: Vec<Initializer>,
}

pub(crate) struct Initializer {
    pub q: SignalId,
    pub value: Constant,
    pub span: SourceSpan,
}

fn lower_candidate(
    file: &ast::Ast<'_>,
    top: &str,
    contract: Option<(&str, ir::Polarity)>,
    reduction: crate::Reduction,
) -> Result<Candidate> {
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
        reduction,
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
        initializers: vec![],
        reads_external: false,
        reset_contract: None,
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
    if let Some((port, active)) = contract {
        let rst = l
            .signals
            .get(port)
            .filter(|v| v.ty == Type::BIT && l.inputs.contains(&v.id))
            .ok_or_else(|| {
                Error::at(
                    "E_RESET",
                    &m.span,
                    "expected a direct unsigned one-bit reset input",
                )
            })?;
        l.reset_contract = Some((rst.id, active));
    }
    l.items(file, &m.items)?;
    let net = l.builder.finish().map_err(|e| diagnostic(e, &m.span))?;
    if !l.initializers.is_empty() {
        // finish() has already checked unique drivers.
        let registers: BTreeSet<_> = net
            .module
            .cells
            .iter()
            .filter_map(|c| match c.kind {
                CellKind::Dff { q, .. } => Some(q),
                _ => None,
            })
            .collect();
        for init in &l.initializers {
            if !registers.contains(&init.q) {
                return Err(Error::at(
                    "E_STATE",
                    &init.span,
                    "initializer requires clocked state",
                ));
            }
        }
    }
    Ok(Candidate {
        net,
        initializers: l.initializers,
    })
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
    pub reduction: crate::Reduction,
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
    pub initializers: Vec<Initializer>,
    pub reads_external: bool,
    pub reset_contract: Option<(SignalId, ir::Polarity)>,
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

#[cfg(test)]
mod tests {
    use super::*;
    use sv_frontend::parse_file;

    #[test]
    fn initial_values_follow_instance_types_and_never_become_drivers() {
        let src = "module child #(parameter W=2)(input clk,d, output [W-1:0] y);
            reg signed [W-1:0] q=2'sb10, r='1;
            always @(posedge clk) begin q <= d; r <= q; end
            assign y=r;
            endmodule
            module top(input clk,d,output [3:0] wide,output narrow);
            child #(.W(4)) a(clk,d,wide);
            child #(.W(1)) b(clk,d,narrow);
            endmodule";
        let file = parse_file("init.sv", src).unwrap();
        let c = lower_candidate(&file, "top", None, crate::Reduction::Balanced).unwrap();
        assert_eq!(c.initializers.len(), 4);
        for (init, (name, bits)) in c.initializers.iter().zip([
            ("a.q", "1110"),
            ("a.r", "1111"),
            ("b.q", "0"),
            ("b.r", "1"),
        ]) {
            let sig = c
                .net
                .module
                .signals
                .iter()
                .find(|s| s.id == init.q)
                .unwrap();
            assert_eq!(sig.name, name);
            assert_eq!(init.value.bits(), bits);
            assert_eq!(
                init.value.ty(),
                Type {
                    width: sig.width,
                    signed: true
                }
            );
            assert_eq!(init.span.line, 2);
            assert!(c
                .net
                .module
                .cells
                .iter()
                .any(|cell| matches!(cell.kind, CellKind::Dff {q,reset:None,..} if q==init.q)));
        }
        let error = elaborate_top(&file, "top").unwrap_err();
        assert_eq!(error.code, "E_RESET");
        assert_eq!(error.span, c.initializers[0].span);
    }

    #[test]
    fn generated_initializers_use_the_selected_scope() {
        let src = "module m(input clk,d, output [1:0] y);
            if(0) begin logic unused=d; end
            for(genvar i=0;i<2;i++) begin:row
                logic q=i;
                always @(posedge clk) q<=d;
                assign y[i]=q;
            end endmodule";
        let file = parse_file("gen.sv", src).unwrap();
        let c = lower_candidate(&file, "m", None, crate::Reduction::Balanced).unwrap();
        assert_eq!(
            c.initializers
                .iter()
                .map(|i| i.value.bits())
                .collect::<Vec<_>>(),
            ["0", "1"]
        );
        assert_ne!(c.initializers[0].q, c.initializers[1].q);
    }
}
