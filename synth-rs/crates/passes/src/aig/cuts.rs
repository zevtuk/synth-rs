//! Structural cuts and their exact local Boolean functions.
use ir::{Aig, AigError, NodeId};

pub const MAX_CUT_SIZE: usize = 4;

/// A cut of a positive node. Bit i of `truth` is its value on assignment
/// i, with leaves[0] varying fastest. Unused high bits are zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cut {
    pub leaves: Vec<NodeId>,
    pub truth: u16,
}

impl Cut {
    fn unit(node: NodeId) -> Self {
        Self {
            leaves: vec![node],
            truth: 0b10,
        }
    }

    // Project assignments of the union onto this fanin's leaf positions.
    fn expand(&self, union: &[NodeId]) -> u16 {
        if self.leaves == union {
            return self.truth;
        }
        let mut positions = [0; MAX_CUT_SIZE];
        for (i, leaf) in self.leaves.iter().enumerate() {
            positions[i] = union.binary_search(leaf).expect("union contains both cuts");
        }
        let mut table = 0;
        for row in 0..(1usize << union.len()) {
            let mut index = 0;
            for (i, pos) in positions[..self.leaves.len()].iter().enumerate() {
                index |= ((row >> pos) & 1) << i;
            }
            table |= ((self.truth >> index) & 1) << row;
        }
        table
    }
}

/// Enumerate all inclusion-minimal cuts of size at most k, indexed by
/// node ID and ordered by size then leaf IDs. Node zero has the empty cut.
/// Each other node includes the unit cut {self}. Qs are primary inputs.
pub fn enumerate_cuts(g: &Aig, k: usize) -> Result<Vec<Vec<Cut>>, AigError> {
    if !(1..=MAX_CUT_SIZE).contains(&k) {
        return Err(AigError {
            layer: "aig",
            code: "E_LIMIT",
            message: format!("cut size must be 1..={MAX_CUT_SIZE}, got {k}"),
            span: None,
            notes: vec![],
        });
    }
    let _span = ir::trace::enter("aig.cuts", g.node_count());
    g.validate()?;
    let mut cuts = Vec::with_capacity(g.node_count());
    cuts.push(vec![Cut {
        leaves: vec![],
        truth: 0,
    }]);
    for p in &g.inputs {
        cuts.push(vec![Cut::unit(p.node)]);
    }
    for n in &g.and_nodes {
        let mut local = vec![Cut::unit(n.id)];
        for a in &cuts[n.a.node.0 as usize] {
            for b in &cuts[n.b.node.0 as usize] {
                let mut leaves = a.leaves.clone();
                leaves.extend_from_slice(&b.leaves);
                leaves.sort_unstable();
                leaves.dedup();
                if leaves.len() > k || local.iter().any(|old| subset(&old.leaves, &leaves)) {
                    continue;
                }
                // Reconvergence can produce a smaller separator later.
                local.retain(|old| !subset(&leaves, &old.leaves));
                let mask = u16::MAX >> (16 - (1 << leaves.len()));
                let left = a.expand(&leaves) ^ if n.a.neg { mask } else { 0 };
                let right = b.expand(&leaves) ^ if n.b.neg { mask } else { 0 };
                local.push(Cut {
                    leaves,
                    truth: left & right,
                });
            }
        }
        local.sort_unstable_by(|a, b| {
            a.leaves
                .len()
                .cmp(&b.leaves.len())
                .then_with(|| a.leaves.cmp(&b.leaves))
        });
        cuts.push(local);
    }
    Ok(cuts)
}

fn subset(a: &[NodeId], b: &[NodeId]) -> bool {
    a.len() <= b.len() && a.iter().all(|id| b.contains(id))
}
