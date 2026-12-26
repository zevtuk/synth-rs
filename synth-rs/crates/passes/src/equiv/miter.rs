use super::{evaluate::settle, Boundary};
use ir::{BitBuilder, BitCellKind::*, BitError, BitId, BitNetlist, Direction};
use std::collections::BTreeMap;

/// A validated combinational circuit with a single output named "differ".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Miter {
    net: BitNetlist,
    differ: BitId,
}

impl Miter {
    pub fn netlist(&self) -> &BitNetlist {
        &self.net
    }

    /// The root to assert when searching for a separating assignment.
    pub fn differ(&self) -> BitId {
        self.differ
    }

    /// Input order is exactly Boundary::sources(). Constant circuits have no input port.
    pub fn evaluate(&self, assignment: &[bool]) -> Result<bool, BitError> {
        let inputs = self
            .net
            .module
            .ports
            .iter()
            .find(|p| p.direction == Direction::Input)
            .map_or(&[][..], |p| p.bits.as_slice());
        Ok(settle(&self.net, inputs.iter().copied(), assignment)?[&self.differ])
    }
}

impl Boundary<'_> {
    pub fn miter(&self) -> Result<Miter, BitError> {
        let mut builder = BitBuilder::new("miter");
        let mut inputs = Vec::new();
        let mut left = BTreeMap::new();
        let mut right = BTreeMap::new();
        for (i, p) in self.sources().iter().enumerate() {
            let bit = builder.add_bit(format!("source[{i}]"), None)?;
            inputs.push(bit);
            left.insert(p.reference, bit);
            right.insert(p.implementation, bit);
        }
        if !inputs.is_empty() {
            builder.add_port("sources", Direction::Input, inputs);
        }
        copy_logic(&mut builder, self.reference, "ref", &mut left)?;
        copy_logic(&mut builder, self.implementation, "impl", &mut right)?;

        let mut level = Vec::new();
        for (i, p) in self.observables().iter().enumerate() {
            let y = builder.add_bit(format!("xor[{i}]"), None)?;
            builder.add_cell(
                Xor2 {
                    a: left[&p.reference],
                    b: right[&p.implementation],
                    y,
                },
                None,
            )?;
            level.push(y);
        }
        // Empty OR is false. All ports and DFFs have already been matched.
        if level.is_empty() {
            let y = builder.add_bit("zero", None)?;
            builder.add_cell(Const0 { y }, None)?;
            level.push(y);
        }
        while level.len() > 1 {
            let mut next = Vec::with_capacity(level.len().div_ceil(2));
            for chunk in level.chunks(2) {
                if let &[a, b] = chunk {
                    let y = builder.add_bit(format!("or{}_{}", level.len(), next.len()), None)?;
                    builder.add_cell(Or2 { a, b, y }, None)?;
                    next.push(y);
                } else {
                    next.push(chunk[0]);
                }
            }
            level = next;
        }
        let differ = level[0];
        builder.add_port("differ", Direction::Output, vec![differ]);
        Ok(Miter {
            net: builder.finish()?,
            differ,
        })
    }
}

// Only explicitly paired sources share IDs. Even identical internal IDs
// belong to separate namespaces. DFF outputs were bound before this walk.
pub(crate) fn copy_logic(
    builder: &mut BitBuilder,
    net: &BitNetlist,
    side: &str,
    ids: &mut BTreeMap<BitId, BitId>,
) -> Result<(), BitError> {
    for c in &net.module.cells {
        if matches!(c.kind, Dff { .. }) {
            continue;
        }
        let old = c.kind.output();
        let y = builder.add_bit_with_origin(
            format!("{side}_{}", old.0),
            c.span.clone(),
            c.origin.clone(),
        )?;
        let n = |id| ids[&id];
        let gate = match c.kind {
            Const0 { .. } => Const0 { y },
            Const1 { .. } => Const1 { y },
            Buf { a, .. } => Buf { a: n(a), y },
            Not { a, .. } => Not { a: n(a), y },
            And2 { a, b, .. } => And2 {
                a: n(a),
                b: n(b),
                y,
            },
            Or2 { a, b, .. } => Or2 {
                a: n(a),
                b: n(b),
                y,
            },
            Xor2 { a, b, .. } => Xor2 {
                a: n(a),
                b: n(b),
                y,
            },
            Nand2 { a, b, .. } => Nand2 {
                a: n(a),
                b: n(b),
                y,
            },
            Nor2 { a, b, .. } => Nor2 {
                a: n(a),
                b: n(b),
                y,
            },
            Xnor2 { a, b, .. } => Xnor2 {
                a: n(a),
                b: n(b),
                y,
            },
            Mux2 { sel, t, f, .. } => Mux2 {
                sel: n(sel),
                t: n(t),
                f: n(f),
                y,
            },
            Dff { .. } => unreachable!(),
        };
        builder.add_cell_with_origin(gate, c.span.clone(), c.origin.clone())?;
        ids.insert(old, y);
    }
    Ok(())
}
