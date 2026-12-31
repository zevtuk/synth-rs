//! Propose a canonical two-input function for reconvergent ANDs.
//! The partition checker verifies all proposals over independent leaves.
use ir::{AigBuilder, AigError, Literal, NodeId};

fn phase(l: Literal, b: bool) -> Literal {
    if b {
        !l
    } else {
        l
    }
}

// Bit i denotes row i, with x varying fastest. X and Y therefore have
// columns 0b1010 and 0b1100 respectively.
fn table(l: Literal, x: NodeId) -> u8 {
    (if l.node == x { 10 } else { 12 }) ^ if l.neg { 15 } else { 0 }
}

// Recover a pair of positive leaves and the exact four-row function.
// Complementary product terms identify either phase of parity.
fn binary(g: &AigBuilder, first: usize, l: Literal) -> Option<(NodeId, NodeId, u8)> {
    let node = |p: Literal| {
        (p.node.0 as usize)
            .checked_sub(first)
            .map(|i| g.and_nodes()[i])
    };
    let n = node(l)?;
    let mask = if l.neg { 15 } else { 0 };
    if let (Some(x), Some(y)) = (node(n.a), node(n.b)) {
        if n.a.neg && n.b.neg && x.a == !y.a && x.b == !y.b {
            return Some((
                x.a.node,
                x.b.node,
                mask ^ if x.a.neg == x.b.neg { 6 } else { 9 },
            ));
        }
    }
    Some((
        n.a.node,
        n.b.node,
        mask ^ (table(n.a, n.a.node) & table(n.b, n.a.node)),
    ))
}

pub(super) fn and(
    g: &mut AigBuilder,
    first: usize,
    a: Literal,
    b: Literal,
) -> Result<Literal, AigError> {
    for (inner, outer) in [(a, b), (b, a)] {
        let Some((x, y, t)) = binary(g, first, inner) else {
            continue;
        };
        let u = if outer.node == x || outer.node == y {
            table(outer, x)
        } else if let Some((i, j, u)) = binary(g, first, outer) {
            if (i, j) != (x, y) {
                continue;
            }
            u
        } else {
            continue;
        };
        let x = Literal::positive(x);
        let y = Literal::positive(y);
        // Both operands are functions of this same pair. Sixteen
        // possible tables cover constants, wires, parity and minterms.
        return Ok(match t & u {
            0 => Literal::ZERO,
            15 => Literal::ONE,
            10 => x,
            5 => !x,
            12 => y,
            3 => !y,
            v @ (6 | 9) => {
                let l = g.and(x, !y)?;
                let r = g.and(!x, y)?;
                phase(g.and(!l, !r)?, v == 6)
            }
            v => {
                let flip = v.count_ones() == 3;
                let i = (if flip { v ^ 15 } else { v }).trailing_zeros();
                phase(g.and(phase(x, i & 1 == 0), phase(y, i & 2 == 0))?, flip)
            }
        });
    }
    g.and(a, b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::equiv::{sat::Limits, Boundary, Verdict};
    use ir::{AigSource, BitBuilder, BitCellKind::*, BitId, Direction::*};

    #[test]
    fn every_pair_of_binary_functions_matches_all_four_rows() {
        let mut g = AigBuilder::new("tables");
        let x = g.add_input("x", AigSource::Port(BitId(0))).unwrap();
        let y = g.add_input("y", AigSource::Port(BitId(1))).unwrap();
        // Construct each function independently as a sum of minterms.
        let mut tables = Vec::new();
        for t in 0..16 {
            let mut z = Literal::ZERO;
            for row in 0..4 {
                if t & (1 << row) != 0 {
                    let term = g
                        .and(
                            if row & 1 == 0 { !x } else { x },
                            if row & 2 == 0 { !y } else { y },
                        )
                        .unwrap();
                    z = !g.and(!z, !term).unwrap();
                }
            }
            tables.push(z);
        }
        for (i, &a) in tables.iter().enumerate() {
            for (j, &b) in tables.iter().enumerate() {
                let z = and(&mut g, 3, a, b).unwrap();
                g.add_output(format!("p{i}_{j}"), z).unwrap();
            }
        }
        let graph = g.finish().unwrap();
        for row in 0..4 {
            let actual = crate::aig::simulate(&graph, &[row & 1 != 0, row & 2 != 0]).unwrap();
            for (index, v) in actual.into_iter().enumerate() {
                assert_eq!(v, (index / 16) & (index % 16) & (1 << row) != 0);
            }
        }
    }

    #[test]
    fn opposite_xor_decompositions_share_budget_and_replay_faults() {
        let make = |direct, fault| {
            let mut net = BitBuilder::new("parity");
            let [a, b, y] = ["a", "b", "y"].map(|s| net.add_bit(s, None).unwrap());
            net.add_port("ab", Input, vec![a, b]);
            net.add_port("y", Output, vec![y]);
            if direct {
                net.add_cell(Xor2 { a, b, y }, None).unwrap();
            } else {
                let [l, r] = ["l", "r"].map(|s| net.add_bit(s, None).unwrap());
                net.add_cell(And2 { a, b, y: l }, None).unwrap();
                net.add_cell(Nor2 { a, b, y: r }, None).unwrap();
                net.add_cell(
                    if fault {
                        Nor2 { a: r, b: r, y }
                    } else {
                        Nor2 { a: l, b: r, y }
                    },
                    None,
                )
                .unwrap();
            }
            net.finish().unwrap()
        };
        let reference = make(true, false);
        let implementation = make(false, false);
        let pair = Boundary::new(&reference, &implementation).unwrap();
        let (check, prior) = pair.check_reduced(Limits::default()).unwrap();
        assert_eq!(check.verdict, Verdict::Equivalent);
        assert!(prior.partitions > pair.miter().unwrap().netlist().module.cells.len());
        let limit = Limits {
            max_decisions: prior.search.decisions + check.stats.decisions - 1,
            ..Default::default()
        };
        assert_eq!(pair.check_reduced(limit).unwrap_err().code, "E_LIMIT");
        let bad = make(false, true);
        let pair = Boundary::new(&reference, &bad).unwrap();
        let (check, _) = pair.check_reduced(Limits::default()).unwrap();
        let Verdict::Different { assignment, .. } = check.verdict else {
            panic!("expected replayed witness")
        };
        assert_eq!(assignment, [true, true]);
    }
}
