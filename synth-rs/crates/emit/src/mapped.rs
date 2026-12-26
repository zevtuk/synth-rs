//! Structural netlist rendering. Wire aliases are the only assignments.
use super::{
    bit::{ports, Header},
    identifier,
};
use ir::{IrError, MappedNetlist};
use std::{collections::btree_map::Entry, fmt::Write};
use techlib::{validate_mapped, TechLibrary};

/// Render the validated connections without inferring cells or logic.
pub fn emit_mapped_verilog(net: &MappedNetlist, lib: &TechLibrary) -> Result<String, IrError> {
    validate_mapped(net, lib)?;
    let m = &net.module;
    if lib.cell(&m.name).is_some() {
        return Err(IrError {
            layer: "mapped",
            code: "E_ID",
            message: format!("top {} collides with a library module", m.name),
            span: None,
            notes: vec![],
        });
    }
    let Header {
        mut out,
        mut names,
        outputs,
        reserved,
    } = ports(
        &m.name,
        &m.ports,
        "mapped",
        format!(
            "// synth-rs: mapped structural netlist (library {})\n",
            lib.name
        ),
    )?;
    let internal = |mut name: String| {
        while reserved.contains(name.as_str()) {
            name.push('_');
        }
        name
    };
    // A bit can drive several output positions, or be a primary input.
    // Choose its first port spelling as the net, then alias the other loads.
    let mut aliases = vec![];
    for (port, id) in outputs {
        match names.entry(id) {
            Entry::Vacant(e) => {
                e.insert(port);
            }
            Entry::Occupied(e) => aliases.push((port, e.get().clone())),
        }
    }
    let mut bits: Vec<_> = m.bits.iter().collect();
    bits.sort_by_key(|b| b.id);
    for bit in bits {
        if let Entry::Vacant(e) = names.entry(bit.id) {
            let name = internal(format!("_n{}", bit.id.0));
            writeln!(out, "  wire {name};").unwrap();
            e.insert(name);
        }
    }
    for (load, driver) in aliases {
        writeln!(out, "  assign {load} = {driver};").unwrap();
    }
    let mut instances: Vec<_> = m.instances.iter().collect();
    instances.sort_by_key(|i| i.id);
    for i in instances {
        let instance = internal(format!("_u{}", i.id.0));
        let cell = identifier("mapped", &i.cell, i.span.as_ref())?;
        write!(out, "  {cell}{instance} (").unwrap();
        for (idx, (pin, bit)) in i.pins.iter().enumerate() {
            if idx > 0 {
                out.push_str(", ");
            }
            write!(
                out,
                ".{}({})",
                identifier("mapped", pin, i.span.as_ref())?,
                names[bit]
            )
            .unwrap();
        }
        out.push_str(");\n");
    }
    out.push_str("endmodule\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ir::{Bit, BitId, Direction, Instance, InstanceId, MappedPort};
    use techlib::parse_liberty;

    #[test]
    fn structural_golden_and_rejection_before_rendering() {
        let lib = parse_liberty(
            "test.lib",
            include_str!("../../../examples/techlib/educational.lib"),
        )
        .unwrap();
        let mut net = MappedNetlist {
            library: lib.name.clone(),
            ..Default::default()
        };
        net.module.name = "module".into();
        net.module.bits = [9, 3, 5]
            .map(|id| Bit {
                id: BitId(id),
                name: "ignored".into(),
                span: None,
                origin: None,
            })
            .into();
        net.module.ports = vec![
            MappedPort {
                name: "_n5".into(),
                direction: Direction::Input,
                bits: vec![BitId(9)],
            },
            MappedPort {
                name: "_u7".into(),
                direction: Direction::Output,
                bits: vec![BitId(3), BitId(3), BitId(9)],
            },
        ];
        net.module.instances = vec![
            Instance {
                id: InstanceId(7),
                cell: "AND2".into(),
                pins: [
                    ("A".into(), BitId(9)),
                    ("B".into(), BitId(5)),
                    ("Y".into(), BitId(3)),
                ]
                .into(),
                span: None,
                origin: None,
            },
            Instance {
                id: InstanceId(2),
                cell: "TIE1".into(),
                pins: [("Y".into(), BitId(5))].into(),
                span: None,
                origin: None,
            },
        ];
        let expected = concat!(
            "// synth-rs: mapped structural netlist (library educational)\n",
            "module \\module (\n  input wire \\_n5 ,\n  output wire [2:0] \\_u7 \n);\n",
            "  wire _n5_;\n  assign \\_u7 [1] = \\_u7 [0];\n  assign \\_u7 [2] = \\_n5 ;\n",
            "  \\TIE1 _u2 (.\\Y (_n5_));\n",
            "  \\AND2 _u7_ (.\\A (\\_n5 ), .\\B (_n5_), .\\Y (\\_u7 [0]));\nendmodule\n"
        );
        assert_eq!(emit_mapped_verilog(&net, &lib).unwrap(), expected);
        net.module.bits.reverse();
        net.module.instances.reverse();
        assert_eq!(emit_mapped_verilog(&net, &lib).unwrap(), expected);
        for name in ["AND2", "bad name"] {
            net.module.name = name.into();
            assert_eq!(emit_mapped_verilog(&net, &lib).unwrap_err().code, "E_ID");
        }
        net.module.name = "ok".into();
        net.module.instances[0].pins.clear();
        assert_eq!(emit_mapped_verilog(&net, &lib).unwrap_err().code, "E_MAP");
    }
}
