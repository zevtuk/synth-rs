use crate::{aig::*, AigError};
use std::collections::BTreeMap;

/// Declare all inputs before allocating ANDs. Builder literals are local
/// to this construction. Finishing can renumber ANDs when pruning dead nodes.
///
/// ```
/// use ir::{AigBuilder, AigSource, BitId};
/// let mut b = AigBuilder::new("nand");
/// let a = b.add_input("a", AigSource::Port(BitId(7)))?;
/// let x = b.add_input("x", AigSource::Port(BitId(9)))?;
/// let y = !b.and(a,x)?;
/// b.add_output("y", y)?;
/// let graph = b.finish()?;
/// assert_eq!(graph.and_nodes.len(), 1);
/// # Ok::<(), ir::AigError>(())
/// ```
pub struct AigBuilder {
    graph: Aig,
    unique: BTreeMap<(Literal, Literal), NodeId>,
}

impl AigBuilder {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            graph: Aig {
                name: name.into(),
                ..Aig::default()
            },
            unique: BTreeMap::new(),
        }
    }

    fn next_id(&self) -> Result<NodeId, AigError> {
        u32::try_from(self.graph.node_count())
            .map(NodeId)
            .map_err(|_| AigError::new("aig", "E_LIMIT", "node IDs exhausted", None))
    }

    pub fn add_input(
        &mut self,
        name: impl Into<String>,
        source: AigSource,
    ) -> Result<Literal, AigError> {
        if !self.graph.and_nodes.is_empty() {
            return Err(aig_error("inputs must precede AND nodes"));
        }
        let node = self.next_id()?;
        self.graph.inputs.push(AigInput {
            name: name.into(),
            node,
            source,
        });
        Ok(Literal::positive(node))
    }

    fn check(&self, lit: Literal) -> Result<(), AigError> {
        if lit.node.0 as usize >= self.graph.node_count() {
            return Err(aig_error(format!("unknown node {}", lit.node.0)));
        }
        Ok(())
    }

    /// Check both operands even when a simplifying identity will discard one.
    pub fn and(&mut self, mut a: Literal, mut b: Literal) -> Result<Literal, AigError> {
        self.check(a)?;
        self.check(b)?;
        if a == Literal::ZERO || b == Literal::ZERO || a == !b {
            return Ok(Literal::ZERO);
        }
        if a == Literal::ONE {
            return Ok(b);
        }
        if b == Literal::ONE || a == b {
            return Ok(a);
        }
        if b < a {
            std::mem::swap(&mut a, &mut b);
        }
        if let Some(&id) = self.unique.get(&(a, b)) {
            return Ok(Literal::positive(id));
        }
        let id = self.next_id()?;
        self.graph.and_nodes.push(AndNode { id, a, b });
        self.unique.insert((a, b), id);
        Ok(Literal::positive(id))
    }

    pub fn add_output(
        &mut self,
        name: impl Into<String>,
        literal: Literal,
    ) -> Result<(), AigError> {
        self.check(literal)?;
        self.graph.outputs.push(AigOutput {
            name: name.into(),
            literal,
        });
        Ok(())
    }

    pub fn add_dff(&mut self, ff: DffBoundary) -> Result<(), AigError> {
        for pin in ff.sinks() {
            self.check(pin)?;
        }
        self.graph.dffs.push(ff);
        Ok(())
    }

    /// Construction-order AND definitions, before dead-node removal.
    /// Use the map from `finish_with_mapping` to locate surviving nodes.
    pub fn and_nodes(&self) -> &[AndNode] {
        &self.graph.and_nodes
    }

    pub fn finish(self) -> Result<Aig, AigError> {
        self.finish_with_mapping().map(|(graph, _)| graph)
    }

    /// Return new IDs indexed by construction ID. Only discarded ANDs have no ID.
    pub fn finish_with_mapping(self) -> Result<(Aig, Vec<Option<NodeId>>), AigError> {
        let Self { mut graph, unique } = self;
        drop(unique);
        let live = graph.reachable();
        let mut ids = vec![None; graph.node_count()];
        ids[0] = Some(NodeId(0));
        for p in &graph.inputs {
            ids[p.node.0 as usize] = Some(p.node);
        }
        let mut next = graph.inputs.len() + 1;
        graph.and_nodes.retain_mut(|n| {
            if !live[n.id.0 as usize] {
                return false;
            }
            let new = NodeId(next as u32); // Compaction can only decrease an existing ID.
            next += 1;
            ids[n.id.0 as usize] = Some(new);
            n.id = new;
            true
        });
        let remap = |lit: &mut Literal| {
            lit.node = ids[lit.node.0 as usize].expect("fanins of live nodes are live");
        };
        for n in &mut graph.and_nodes {
            remap(&mut n.a);
            remap(&mut n.b);
        }
        for p in &mut graph.outputs {
            remap(&mut p.literal);
        }
        for ff in &mut graph.dffs {
            remap(&mut ff.d);
            if let Some(en) = &mut ff.en {
                remap(en);
            }
            if let Some(reset) = &mut ff.reset {
                remap(&mut reset.rst);
            }
        }
        graph.validate()?;
        Ok((graph, ids))
    }
}
