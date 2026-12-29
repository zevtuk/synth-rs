//! Deterministic simulation and structural Verilog for validated IR (§8.4).
mod mapped;
pub use mapped::emit_mapped_verilog;
mod aig;
pub use aig::emit_aig_verilog;
mod bit;
pub use bit::emit_bit_verilog;

use ir::{
    BinaryOp as B, CellKind as Cell, CompareOp as C, Direction, Edge, ExtendKind, Polarity,
    ResetKind, Signal, SignalId, UnaryOp as U, WordError, WordNetlist,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

/// Validate before rendering. No output is returned for invalid IR.
pub fn emit_verilog(net: &WordNetlist) -> Result<String, WordError> {
    render_word(net, false)
}

/// Bind a proved M7 wrapper to the fixed educational 4x8 read-first macro.
/// The caller must have completed the memory miter before substitution.
pub fn emit_ram_verilog(net: &WordNetlist) -> Result<String, WordError> {
    render_word(net, true)
}

fn render_word(net: &WordNetlist, ram: bool) -> Result<String, WordError> {
    let order = net.validate()?;
    let m = &net.module;
    let signals: BTreeMap<_, _> = m.signals.iter().map(|s| (s.id, s)).collect();
    let cells: BTreeMap<_, _> = m.cells.iter().map(|c| (c.id, &c.kind)).collect();
    let registers: BTreeSet<_> = cells
        .values()
        .filter_map(|cell| match cell {
            Cell::Dff { q, .. } => Some(*q),
            _ => None,
        })
        .collect();

    // Public names are escaped even when they happen to be keywords.
    // Internal display strings can contain hierarchy separators or collide.
    let mut names = BTreeMap::new();
    let mut reserved = BTreeSet::new();
    for p in &m.ports {
        reserved.insert(p.name.as_str());
        names.insert(p.signal, identifier("word", &p.name, p.span.as_ref())?);
    }
    let mut out = String::from(if ram {
        "// synth-rs: educational read-first 4x8 RAM wrapper\n"
    } else {
        "// synth-rs: word-level simulation netlist (unmapped)\n"
    });
    writeln!(
        out,
        "module {}(",
        identifier("word", &m.name, m.span.as_ref())?
    )
    .unwrap();
    for (i, p) in m.ports.iter().enumerate() {
        let dir = match p.direction {
            Direction::Input => "input",
            Direction::Output => "output",
        };
        let comma = if i + 1 < m.ports.len() { "," } else { "" };
        writeln!(
            out,
            "  {dir} {} {}{comma}",
            declaration(signals[&p.signal], !ram && registers.contains(&p.signal)),
            names[&p.signal]
        )
        .unwrap();
    }
    out.push_str(");\n");
    if ram {
        let invalid = || WordError {
            code: "E_MEMORY",
            layer: "word",
            message: "expected a single 4x8 read-first RAM wrapper".into(),
            span: m.span.clone(),
            notes: vec![],
        };
        let mem = m.memory.as_ref().ok_or_else(invalid)?;
        if mem.entries.len() != 4
            || signals[&mem.read_data].width != 8
            || m.name == "SYNTH_RAM4X8_RF"
            || m.ports
                .iter()
                .any(|p| p.direction == Direction::Output && p.signal != mem.read_data)
        {
            return Err(invalid());
        }
        let mut instance = String::from("_ram");
        while reserved.contains(instance.as_str()) {
            instance.push('_');
        }
        writeln!(out,"  SYNTH_RAM4X8_RF {instance} (.RCLK({}), .WCLK({}), .WE({}), .RA({}), .WA({}), .WD({}), .RD({}));",
            names[&mem.read_clock],names[&mem.write_clock],names[&mem.write_enable],names[&mem.read_address],
            names[&mem.write_address],names[&mem.write_data],names[&mem.read_data]).unwrap();
        out.push_str("endmodule\n");
        return Ok(out);
    }
    for (&id, signal) in &signals {
        if names.contains_key(&id) {
            continue;
        }
        let mut name = format!("_s{}", id.0);
        while reserved.contains(name.as_str()) {
            name.push('_');
        }
        writeln!(
            out,
            "  {} {name};",
            declaration(signal, registers.contains(&id))
        )
        .unwrap();
        names.insert(id, name);
    }
    let n = |id: &SignalId| names[id].as_str();
    for id in order {
        let cell = cells[&id];
        let output = cell.output();
        let rhs = match cell {
            Cell::Const { bits, .. } => format!("{}'b{bits}", bits.len()),
            Cell::Unary { op, a, .. } => {
                let op = match op {
                    U::Copy => "",
                    U::Not => "~",
                    U::Neg => "-",
                    U::LogicalNot => "!",
                    U::RedAnd => "&",
                    U::RedOr => "|",
                    U::RedXor => "^",
                    U::RedNand => "~&",
                    U::RedNor => "~|",
                    U::RedXnor => "~^",
                };
                format!("{op}{}", n(a))
            }
            Cell::Binary { op, a, b, .. } => {
                let symbol = match op {
                    B::Add => "+",
                    B::Sub => "-",
                    B::Mul => "*",
                    B::And => "&",
                    B::Or => "|",
                    B::Xor => "^",
                    B::Xnor => "~^",
                    B::Shl => "<<",
                    B::ShrLogical => ">>",
                    B::ShrArith => ">>>",
                };
                format!("{} {symbol} {}", n(a), n(b))
            }
            Cell::Compare { op, a, b, .. } => {
                let symbol = match op {
                    C::Eq => "==",
                    C::Ne => "!=",
                    C::Lt => "<",
                    C::Le => "<=",
                    C::Gt => ">",
                    C::Ge => ">=",
                };
                format!("{} {symbol} {}", n(a), n(b))
            }
            Cell::Mux { sel, t, f, .. } => format!("{} ? {} : {}", n(sel), n(t), n(f)),
            Cell::Slice { a, lsb, width, .. } => {
                if signals[a].width == 1 {
                    n(a).to_owned()
                } else if *width == 1 {
                    format!("{}[{lsb}]", n(a))
                } else {
                    format!("{}[{}:{lsb}]", n(a), lsb + width - 1)
                }
            }
            Cell::Concat { parts, .. } => {
                format!("{{{}}}", parts.iter().map(n).collect::<Vec<_>>().join(", "))
            }
            Cell::Extend { kind, a, .. } => {
                let extra = signals[&output].width - signals[a].width;
                let fill = match kind {
                    ExtendKind::Zero => "1'b0".to_string(),
                    ExtendKind::Sign if signals[a].width == 1 => n(a).to_owned(),
                    ExtendKind::Sign => format!("{}[{}]", n(a), signals[a].width - 1),
                };
                format!("{{{{{extra}{{{fill}}}}}, {}}}", n(a))
            }
            Cell::Dff { .. } => unreachable!("validated combinational order excludes registers"),
        };
        writeln!(out, "  assign {} = {rhs};", n(&output)).unwrap();
    }
    for cell in cells.values() {
        let Cell::Dff {
            clk,
            clk_edge,
            d,
            q,
            reset,
            en,
        } = cell
        else {
            continue;
        };
        emit_dff(
            &mut out,
            *clk_edge,
            n(clk),
            n(q),
            n(d),
            en.as_ref().map(n),
            reset.as_ref().map(|r| Reset {
                kind: r.kind,
                active: r.active,
                rst: n(&r.rst),
                value: &r.value,
            }),
        );
    }
    out.push_str("endmodule\n");
    Ok(out)
}

struct Reset<'a> {
    kind: ResetKind,
    active: Polarity,
    rst: &'a str,
    value: &'a str,
}

fn emit_dff(
    out: &mut String,
    clk_edge: Edge,
    clk: &str,
    q: &str,
    d: &str,
    en: Option<&str>,
    reset: Option<Reset<'_>>,
) {
    let edge = match clk_edge {
        Edge::Posedge => "posedge",
        Edge::Negedge => "negedge",
    };
    write!(out, "  always @({edge} {}", clk).unwrap();
    if let Some(r) = reset.as_ref().filter(|r| r.kind == ResetKind::Async) {
        let edge = if r.active == Polarity::High {
            "posedge"
        } else {
            "negedge"
        };
        write!(out, " or {edge} {}", r.rst).unwrap();
    }
    out.push_str(") begin\n    ");
    if let Some(r) = reset {
        let inv = if r.active == Polarity::Low { "!" } else { "" };
        writeln!(
            out,
            "if ({inv}{}) {} <= {}'b{};",
            r.rst,
            q,
            r.value.len(),
            r.value
        )
        .unwrap();
        out.push_str("    else ");
    }
    if let Some(en) = en {
        write!(out, "if ({}) ", en).unwrap();
    }
    writeln!(out, "{} <= {};\n  end", q, d).unwrap();
}

fn declaration(s: &Signal, register: bool) -> String {
    let kind = if register { "reg" } else { "wire" };
    let sign = if s.signed { " signed" } else { "" };
    let range = if s.width > 1 {
        format!(" [{}:0]", s.width - 1)
    } else {
        String::new()
    };
    format!("{kind}{sign}{range}")
}

fn identifier(
    layer: &'static str,
    name: &str,
    span: Option<&ir::SourceSpan>,
) -> Result<String, WordError> {
    if name.is_empty() || !name.bytes().all(|c| c.is_ascii_graphic()) {
        return Err(WordError {
            code: "E_ID",
            layer,
            message: format!("unrepresentable Verilog identifier {name:?}"),
            span: span.cloned(),
            notes: vec![],
        });
    }
    Ok(format!("\\{name} "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ir::WordBuilder;

    #[test]
    fn stable_names_and_validation() {
        let mut builder = WordBuilder::new("module");
        let a = builder.add_signal("_s1", 1, false, None).unwrap();
        let t = builder.add_signal("child.t", 1, false, None).unwrap();
        let y = builder.add_signal("wire", 1, false, None).unwrap();
        builder.add_port("_s1", Direction::Input, a, None);
        builder.add_port("wire", Direction::Output, y, None);
        builder
            .add_cell(
                Cell::Unary {
                    op: U::Not,
                    a,
                    y: t,
                },
                None,
            )
            .unwrap();
        builder
            .add_cell(
                Cell::Unary {
                    op: U::Copy,
                    a: t,
                    y,
                },
                None,
            )
            .unwrap();
        let mut net = builder.finish().unwrap();
        let first = emit_verilog(&net).unwrap();
        assert!(first.contains(r"module \module ("));
        assert!(first.contains("wire _s1_;"));
        assert!(first.contains(r"assign \wire  = _s1_;"));
        net.module.signals.reverse();
        net.module.cells.reverse();
        assert_eq!(first, emit_verilog(&net).unwrap());
        net.module.name = "illegal name".into();
        assert_eq!(emit_verilog(&net).unwrap_err().code, "E_ID");
        net.module.name = "top".into();
        net.module.cells.clear();
        assert_eq!(emit_verilog(&net).unwrap_err().code, "E_UNDRIVEN");
    }
}
