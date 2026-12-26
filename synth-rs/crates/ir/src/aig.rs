//! Combinational and-inverter graphs with explicit state boundaries (IR_SPEC §6).
use crate::{AigError, BitId, CellId, Edge, Polarity, ResetKind, IR_VERSION};

pub const AIG_KIND: &str = "aig";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(pub u32);

/// Order is lexicographic by node, then positive before complemented.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Literal {
    pub node: NodeId,
    pub neg: bool,
}

impl Literal {
    pub const ZERO: Self = Self::positive(NodeId(0));
    pub const ONE: Self = Self {
        node: NodeId(0),
        neg: true,
    };

    pub const fn positive(node: NodeId) -> Self {
        Self { node, neg: false }
    }
}

impl std::ops::Not for Literal {
    type Output = Self;
    fn not(self) -> Self {
        Self {
            neg: !self.neg,
            ..self
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Aig {
    pub ir_version: String,
    pub kind: String,
    pub name: String,
    pub inputs: Vec<AigInput>,
    pub outputs: Vec<AigOutput>,
    pub and_nodes: Vec<AndNode>,
    pub dffs: Vec<DffBoundary>,
}

impl Default for Aig {
    fn default() -> Self {
        Self {
            ir_version: IR_VERSION.into(),
            kind: AIG_KIND.into(),
            name: String::new(),
            inputs: vec![],
            outputs: vec![],
            and_nodes: vec![],
            dffs: vec![],
        }
    }
}

/// Stable identities from the bit design. Display names never bind wires.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AigSource {
    Port(BitId),
    Q(CellId),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AigInput {
    pub name: String,
    pub node: NodeId,
    pub source: AigSource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AigOutput {
    pub name: String,
    pub literal: Literal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AndNode {
    pub id: NodeId,
    pub a: Literal,
    pub b: Literal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AigReset {
    pub kind: ResetKind,
    pub rst: Literal,
    pub active: Polarity,
    pub value: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DffBoundary {
    pub id: CellId,
    pub q: NodeId,
    pub d: Literal,
    pub en: Option<Literal>,
    /// Clock source in the bit design, outside the combinational graph.
    pub clk: BitId,
    pub clk_edge: Edge,
    pub reset: Option<AigReset>,
}

impl DffBoundary {
    pub fn sinks(&self) -> impl Iterator<Item = Literal> {
        std::iter::once(self.d)
            .chain(self.en)
            .chain(self.reset.map(|r| r.rst))
    }
}

impl Aig {
    /// The constant and primary inputs are included.
    pub fn node_count(&self) -> usize {
        1 + self.inputs.len() + self.and_nodes.len()
    }

    pub fn roots(&self) -> impl Iterator<Item = Literal> + '_ {
        self.outputs
            .iter()
            .map(|p| p.literal)
            .chain(self.dffs.iter().flat_map(DffBoundary::sinks))
    }

    // Only called after checking references and topological order.
    pub(crate) fn reachable(&self) -> Vec<bool> {
        let mut live = vec![false; self.node_count()];
        for l in self.roots() {
            live[l.node.0 as usize] = true;
        }
        for n in self.and_nodes.iter().rev() {
            if live[n.id.0 as usize] {
                live[n.a.node.0 as usize] = true;
                live[n.b.node.0 as usize] = true;
            }
        }
        live
    }
}

pub(crate) fn aig_error(message: impl Into<String>) -> AigError {
    AigError::new("aig", "E_AIG", message, None)
}
