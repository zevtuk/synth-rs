use ir::{BitCellKind::*, Direction::*, *};
// Independent primitive simulator. DCE can leave holes in the original builder IDs.
pub fn simulate(net: &BitNetlist, inputs: &[u128]) -> Vec<u128> {
    let mut values = vec![
        false;
        net.module
            .bits
            .iter()
            .map(|b| b.id.0 as usize + 1)
            .max()
            .unwrap_or(0)
    ];
    drive(net, &mut values, inputs);
    settle(net, &mut values);
    outputs(net, &values)
}

fn drive(net: &BitNetlist, values: &mut [bool], inputs: &[u128]) {
    let mut inputs = inputs.iter();
    for p in &net.module.ports {
        if p.direction == Input {
            let x = inputs.next().unwrap();
            for (i, id) in p.bits.iter().enumerate() {
                values[id.0 as usize] = (x >> i) & 1 != 0;
            }
        }
    }
    assert!(inputs.next().is_none());
}

fn settle(net: &BitNetlist, values: &mut [bool]) {
    for c in &net.module.cells {
        let v = |a: BitId| values[a.0 as usize];
        let result = match c.kind {
            Const0 { .. } => false,
            Const1 { .. } => true,
            Buf { a, .. } => v(a),
            Not { a, .. } => !v(a),
            And2 { a, b, .. } => v(a) & v(b),
            Or2 { a, b, .. } => v(a) | v(b),
            Xor2 { a, b, .. } => v(a) ^ v(b),
            Nand2 { a, b, .. } => !(v(a) & v(b)),
            Nor2 { a, b, .. } => !(v(a) | v(b)),
            Xnor2 { a, b, .. } => v(a) == v(b),
            Mux2 { sel, t, f, .. } => {
                if v(sel) {
                    v(t)
                } else {
                    v(f)
                }
            }
            Dff { .. } => continue,
        };
        values[c.kind.output().0 as usize] = result;
    }
}

fn outputs(net: &BitNetlist, values: &[bool]) -> Vec<u128> {
    net.module
        .ports
        .iter()
        .filter(|p| p.direction == Output)
        .map(|p| {
            p.bits
                .iter()
                .rev()
                .fold(0, |n, id| (n << 1) | u128::from(values[id.0 as usize]))
        })
        .collect()
}

// Test-only edge simulator. Sample all DFF inputs before changing any Q.
// The trace initializes every register by reset before observing outputs.
pub fn step(net: &BitNetlist, values: &mut [bool], inputs: &[u128]) -> Vec<u128> {
    let old = values.to_vec();
    drive(net, values, inputs);
    settle(net, values);
    let v = |id: BitId| values[id.0 as usize];
    let mut updates = Vec::new();
    for c in &net.module.cells {
        let Dff {
            d,
            q,
            clk,
            clk_edge,
            reset,
            en,
        } = c.kind
        else {
            continue;
        };
        let edge = old[clk.0 as usize] != v(clk) && v(clk) == (clk_edge == Edge::Posedge);
        if let Some(r) = reset {
            if (edge || r.kind == ResetKind::Async) && v(r.rst) == (r.active == Polarity::High) {
                updates.push((q, r.value));
                continue;
            }
        }
        if edge && en.is_none_or(v) {
            updates.push((q, v(d)));
        }
    }
    for (q, bit) in updates {
        values[q.0 as usize] = bit;
    }
    settle(net, values);
    outputs(net, values)
}
