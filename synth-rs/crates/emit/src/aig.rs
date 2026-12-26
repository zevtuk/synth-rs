use super::{
    bit::{header, Header},
    emit_dff, Reset,
};
use ir::{Aig, AigError, AigSource, BitCellKind::Dff, BitNetlist, Literal, NodeId};
use std::{collections::BTreeMap, fmt::Write};

fn mismatch(message: &str) -> AigError {
    AigError {
        layer: "aig",
        code: "E_AIG",
        message: message.into(),
        span: None,
        notes: vec![],
    }
}

/// Render a validated AIG directly. The retained bit design supplies its
/// port grouping, clock sources and register identities. All functions,
/// including D, enable and reset, are read from graph literals.
pub fn emit_aig_verilog(layout: &BitNetlist, g: &Aig) -> Result<String, AigError> {
    layout.validate()?;
    g.validate()?;
    let Header {
        mut out,
        names,
        outputs,
        reserved,
    } = header(layout, "aig")?;
    let clocks = layout.clock_only_inputs();
    let registers: BTreeMap<_, _> = layout
        .module
        .cells
        .iter()
        .filter_map(|c| match c.kind {
            Dff {
                clk,
                clk_edge,
                en,
                reset,
                ..
            } => Some((
                c.id,
                (
                    clk,
                    clk_edge,
                    en.is_some(),
                    reset.map(|r| (r.kind, r.active, r.value)),
                ),
            )),
            _ => None,
        })
        .collect();
    if layout.module.name != g.name
        || outputs.len() != g.outputs.len()
        || registers.len() != g.dffs.len()
        || g.inputs.len() != names.len() - clocks.len() + registers.len()
    {
        return Err(mismatch("AIG interface differs from bit design"));
    }
    let local = |id: NodeId| {
        let mut name = format!("_a{}", id.0);
        while reserved.contains(name.as_str()) {
            name.push('_');
        }
        name
    };
    let mut nodes = Vec::with_capacity(g.node_count());
    nodes.push("1'b0".to_string());
    for p in &g.inputs {
        let name = match p.source {
            AigSource::Port(id) => names
                .get(&id)
                .filter(|_| !clocks.contains(&id))
                .ok_or_else(|| mismatch("invalid AIG data input"))?
                .clone(),
            AigSource::Q(_) => {
                let name = local(p.node);
                writeln!(out, "  reg {name};").unwrap();
                name
            }
        };
        nodes.push(name);
    }
    for n in &g.and_nodes {
        let name = local(n.id);
        writeln!(out, "  wire {name};").unwrap();
        nodes.push(name);
    }
    let read = |l: Literal| {
        let name = &nodes[l.node.0 as usize];
        if l.neg {
            format!("~{name}")
        } else {
            name.clone()
        }
    };
    for n in &g.and_nodes {
        writeln!(
            out,
            "  assign {} = {} & {};",
            nodes[n.id.0 as usize],
            read(n.a),
            read(n.b)
        )
        .unwrap();
    }
    for ff in &g.dffs {
        let meta = (
            ff.clk,
            ff.clk_edge,
            ff.en.is_some(),
            ff.reset.map(|r| (r.kind, r.active, r.value)),
        );
        if registers.get(&ff.id) != Some(&meta) {
            return Err(mismatch("AIG register metadata differs from bit design"));
        }
        let reset = ff.reset.map(|r| (r, read(r.rst)));
        emit_dff(
            &mut out,
            ff.clk_edge,
            &names[&ff.clk],
            &nodes[ff.q.0 as usize],
            &read(ff.d),
            ff.en.map(read).as_deref(),
            reset.as_ref().map(|(r, rst)| Reset {
                kind: r.kind,
                active: r.active,
                rst,
                value: if r.value { "1" } else { "0" },
            }),
        );
    }
    for ((pin, _), p) in outputs.iter().zip(&g.outputs) {
        writeln!(out, "  assign {pin} = {};", read(p.literal)).unwrap();
    }
    out.push_str("endmodule\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ir::{
        AigBuilder, BitBuilder, BitCellKind::*, BitId, CellId, DffBoundary, Direction::*, Edge,
        Literal,
    };

    #[test]
    fn direct_literals_aliases_escaped_names_and_rejected_interfaces() {
        let mut b = BitBuilder::new("module");
        let [a, x, y] = ["a", "x", "y"].map(|name| b.add_bit(name, None).unwrap());
        b.add_port("_a3", Input, vec![a, x]);
        b.add_port("wire", Output, vec![y, y, a]);
        b.add_cell(Nand2 { a, b: x, y }, None).unwrap();
        let layout = b.finish().unwrap();
        let mut builder = AigBuilder::new("module");
        let x = builder.add_input("x", AigSource::Port(x)).unwrap();
        let a = builder.add_input("a", AigSource::Port(a)).unwrap();
        let y = !builder.and(a, x).unwrap();
        for l in [y, y, a] {
            builder.add_output("display", l).unwrap();
        }
        let mut g = builder.finish().unwrap();
        let text = emit_aig_verilog(&layout, &g).unwrap();
        assert!(text.contains(r"assign _a3_ = \_a3 [1] & \_a3 [0];"));
        assert_eq!(text.matches("= ~_a3_;").count(), 2);
        assert!(text.contains(r"assign \wire [2] = \_a3 [0];"));
        g.inputs[0].source = AigSource::Port(BitId(99));
        assert_eq!(emit_aig_verilog(&layout, &g).unwrap_err().code, "E_AIG");
        g.outputs.pop();
        assert_eq!(emit_aig_verilog(&layout, &g).unwrap_err().code, "E_AIG");
    }

    #[test]
    fn clock_identity_and_constant_feedback() {
        let mut b = BitBuilder::new("reg");
        let [clk, q, one] = ["clk", "q", "one"].map(|name| b.add_bit(name, None).unwrap());
        b.add_port("clk", Input, vec![clk]);
        b.add_port("q", Output, vec![q]);
        b.add_cell(Const1 { y: one }, None).unwrap();
        let id = b
            .add_cell(
                Dff {
                    clk,
                    clk_edge: Edge::Negedge,
                    d: one,
                    q,
                    reset: None,
                    en: Some(q),
                },
                None,
            )
            .unwrap();
        let layout = b.finish().unwrap();
        let mut builder = AigBuilder::new("reg");
        let q = builder.add_input("q", AigSource::Q(id)).unwrap();
        builder.add_output("q", q).unwrap();
        builder
            .add_dff(DffBoundary {
                id,
                clk,
                clk_edge: Edge::Negedge,
                q: q.node,
                d: Literal::ONE,
                en: Some(q),
                reset: None,
            })
            .unwrap();
        let mut g = builder.finish().unwrap();
        let text = emit_aig_verilog(&layout, &g).unwrap();
        assert!(text.contains(r"always @(negedge \clk )"));
        assert!(text.contains("if (_a1) _a1 <= ~1'b0;"));
        g.dffs[0].clk = BitId(99);
        assert_eq!(emit_aig_verilog(&layout, &g).unwrap_err().code, "E_AIG");
        g.dffs[0].clk = clk;
        g.dffs[0].id = CellId(99);
        g.inputs[0].source = AigSource::Q(CellId(99));
        assert_eq!(emit_aig_verilog(&layout, &g).unwrap_err().code, "E_AIG");
    }
}
