//! Circuit-guided branching. Local gate signatures only suggest decisions.
//! No equivalence is assumed and the original CNF is never rewritten.
use super::{Encoding, Lit, Miter};
use ir::{BitCellKind::*, BitId};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
enum Input {
    Wire(BitId),
    Constant(u8),
}

impl Miter {
    pub(super) fn probes<'a>(
        &'a self,
        encoding: &'a Encoding,
    ) -> impl Iterator<Item = Vec<Lit>> + 'a {
        let net = self.netlist();
        let lit = move |id| encoding.variable(id).unwrap().positive();
        let mut aliases = BTreeMap::new();
        let mut first = BTreeMap::new();
        let mut drivers: BTreeMap<Lit, ir::BitCellKind> = BTreeMap::new();
        net.module.cells.iter().flat_map(move |c| {
            let id = c.kind.output();
            let y = lit(id);
            let source = |i| aliases.get(&i).copied().unwrap_or(Input::Wire(i));
            let mut args: Vec<_> = c
                .kind
                .inputs()
                .filter_map(|i| match source(i) {
                    Input::Wire(x) => Some(x),
                    Input::Constant(_) => None,
                })
                .collect();
            args.sort_unstable();
            args.dedup();
            // Columns of the truth table for up to three distinct pins.
            // Unused dimensions repeat rows. Key by both pin IDs and table.
            let patterns = [0xaa_u8, 0xcc, 0xf0];
            let v = |i| match source(i) {
                Input::Wire(x) => patterns[args.binary_search(&x).unwrap()],
                Input::Constant(value) => value,
            };
            let table = match c.kind {
                Const0 { .. } => 0,
                Const1 { .. } => 255,
                Buf { a, .. } => v(a),
                Not { a, .. } => !v(a),
                And2 { a, b, .. } => v(a) & v(b),
                Or2 { a, b, .. } => v(a) | v(b),
                Xor2 { a, b, .. } => v(a) ^ v(b),
                Nand2 { a, b, .. } => !(v(a) & v(b)),
                Nor2 { a, b, .. } => !(v(a) | v(b)),
                Xnor2 { a, b, .. } => !(v(a) ^ v(b)),
                Mux2 { sel, t, f, .. } => (v(sel) & v(t)) | (!v(sel) & v(f)),
                Dff { .. } => unreachable!(),
            };
            let mut plans = vec![];
            if table == 0 || table == 255 {
                aliases.insert(id, Input::Constant(table));
                plans.push(vec![if table == 0 { y } else { !y }]);
            } else {
                let other = if let Some(i) = patterns[..args.len()].iter().position(|&p| p == table)
                {
                    args[i]
                } else {
                    *first.entry((args, table)).or_insert(id)
                };
                aliases.insert(id, Input::Wire(other));
                if id != other {
                    let a = lit(other);
                    plans.push(vec![a, !y]);
                    plans.push(vec![!a, y]);
                }
            }
            // Try the opposite of a constant or both directions of a
            // disagreement. Splitting on fanins can expose local conflicts.
            for plan in &mut plans {
                if let Some(gate) = drivers.get(&plan[0].var.positive()) {
                    plan.extend(gate.inputs().map(|i| !lit(i)));
                }
                plan.extend(c.kind.inputs().map(|i| !lit(i)));
            }
            drivers.insert(y, c.kind);
            plans
        })
    }
}
