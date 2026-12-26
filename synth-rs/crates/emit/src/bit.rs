use super::{emit_dff, identifier, Reset};
use ir::{BitCellKind::*, BitError, BitId, BitNetlist, Direction::*};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

pub(super) struct Header<'a> {
    pub out: String,
    pub names: BTreeMap<BitId, String>,
    pub outputs: Vec<(String, BitId)>,
    pub reserved: BTreeSet<&'a str>,
}

pub(super) fn header<'a>(net: &'a BitNetlist, layer: &'static str) -> Result<Header<'a>, BitError> {
    let m = &net.module;
    ports(
        &m.name,
        &m.ports,
        layer,
        format!("// synth-rs: {layer}-level simulation netlist (unmapped)\n"),
    )
}

pub(super) fn ports<'a>(
    module: &str,
    ports: &'a [ir::BitPort],
    layer: &'static str,
    mut out: String,
) -> Result<Header<'a>, BitError> {
    writeln!(out, "module {}(", identifier(layer, module, None)?).unwrap();
    let reserved: BTreeSet<_> = ports.iter().map(|p| p.name.as_str()).collect();
    let mut names = BTreeMap::new();
    let mut outputs = Vec::new();
    for (i, p) in ports.iter().enumerate() {
        let name = identifier(layer, &p.name, None)?;
        let width = p.bits.len();
        let dir = if p.direction == Input {
            "input"
        } else {
            "output"
        };
        let range = if width == 1 {
            String::new()
        } else {
            format!(" [{}:0]", width - 1)
        };
        let comma = if i + 1 == ports.len() { "" } else { "," };
        writeln!(out, "  {dir} wire{range} {name}{comma}").unwrap();
        for (index, &id) in p.bits.iter().enumerate() {
            let pin = if width == 1 {
                name.clone()
            } else {
                format!("{name}[{index}]")
            };
            match p.direction {
                Input => {
                    names.insert(id, pin);
                }
                Output => outputs.push((pin, id)),
            }
        }
    }
    out.push_str(");\n");
    Ok(Header {
        out,
        names,
        outputs,
        reserved,
    })
}

/// Render validated, unmapped one-bit logic. Outputs are loads, so several
/// port positions can refer to a single driver (even an input port bit).
pub fn emit_bit_verilog(net: &BitNetlist) -> Result<String, BitError> {
    net.validate()?;
    let Header {
        mut out,
        mut names,
        outputs,
        reserved,
    } = header(net, "bit")?;
    let m = &net.module;
    for c in &m.cells {
        let id = c.kind.output();
        let mut name = format!("_b{}", id.0);
        while reserved.contains(name.as_str()) {
            name.push('_');
        }
        let kind = if matches!(c.kind, Dff { .. }) {
            "reg"
        } else {
            "wire"
        };
        writeln!(out, "  {kind} {name};").unwrap();
        names.insert(id, name);
    }
    let n = |id: BitId| names[&id].as_str();
    for c in &m.cells {
        let rhs = match c.kind {
            Const0 { .. } => "1'b0".into(),
            Const1 { .. } => "1'b1".into(),
            Buf { a, .. } => n(a).to_owned(),
            Not { a, .. } => format!("~{}", n(a)),
            And2 { a, b, .. } => format!("{} & {}", n(a), n(b)),
            Or2 { a, b, .. } => format!("{} | {}", n(a), n(b)),
            Xor2 { a, b, .. } => format!("{} ^ {}", n(a), n(b)),
            Nand2 { a, b, .. } => format!("~({} & {})", n(a), n(b)),
            Nor2 { a, b, .. } => format!("~({} | {})", n(a), n(b)),
            Xnor2 { a, b, .. } => format!("{} ~^ {}", n(a), n(b)),
            Mux2 { sel, t, f, .. } => format!("{} ? {} : {}", n(sel), n(t), n(f)),
            Dff {
                clk,
                clk_edge,
                d,
                q,
                en,
                reset,
            } => {
                emit_dff(
                    &mut out,
                    clk_edge,
                    n(clk),
                    n(q),
                    n(d),
                    en.map(n),
                    reset.map(|r| Reset {
                        kind: r.kind,
                        active: r.active,
                        rst: n(r.rst),
                        value: if r.value { "1" } else { "0" },
                    }),
                );
                continue;
            }
        };
        writeln!(out, "  assign {} = {rhs};", n(c.kind.output())).unwrap();
    }
    for (pin, id) in outputs {
        writeln!(out, "  assign {pin} = {};", n(id)).unwrap();
    }
    out.push_str("endmodule\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ir::BitBuilder;

    #[test]
    fn sparse_ids_shared_loads_and_escaped_ports() {
        let mut b = BitBuilder::new("module");
        let a = b.add_bit("a", None).unwrap();
        let y = b.add_bit("y", None).unwrap();
        b.add_port("_b4294967295", Input, vec![a]);
        b.add_port("wire", Output, vec![a, y, y]);
        b.add_cell(Not { a, y }, None).unwrap();
        let mut net = b.finish().unwrap();
        let sparse = BitId(u32::MAX);
        net.module.bits[1].id = sparse;
        net.module.cells[0].kind = Not { a, y: sparse };
        net.module.ports[1].bits = vec![a, sparse, sparse];
        let out = emit_bit_verilog(&net).unwrap();
        assert!(out.contains(r"assign \wire [0] = \_b4294967295 ;"));
        for i in [1, 2] {
            assert!(out.contains(&format!(r"assign \wire [{i}] = _b4294967295_;")));
        }
        net.module.bits.reverse();
        assert_eq!(emit_bit_verilog(&net).unwrap(), out);
        net.module.name = "bad name".into();
        assert_eq!(emit_bit_verilog(&net).unwrap_err().code, "E_ID");
        net.module.name = "valid".into();
        net.module.cells.clear();
        assert_eq!(emit_bit_verilog(&net).unwrap_err().code, "E_UNDRIVEN");
    }
}
