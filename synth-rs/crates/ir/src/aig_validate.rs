//! Validate arbitrary AIG documents independently of builder simplifications.
use crate::{aig::*, AigError, ResetKind, IR_VERSION};
use std::collections::BTreeSet;

impl Aig {
    pub fn validate(&self) -> Result<(), AigError> {
        validate_aig(self)
    }
}

pub fn validate_aig(g: &Aig) -> Result<(), AigError> {
    if g.ir_version != IR_VERSION || g.kind != AIG_KIND {
        return Err(AigError::new(
            "aig",
            "E_UNSUPPORTED",
            format!(
                "expected {AIG_KIND} v{IR_VERSION}, got {} v{}",
                g.kind, g.ir_version
            ),
            None,
        ));
    }
    let mut sources = BTreeSet::new();
    for (i, p) in g.inputs.iter().enumerate() {
        if p.node.0 as usize != i + 1 {
            return Err(aig_error(format!(
                "expected input node {}, got {}",
                i + 1,
                p.node.0
            )));
        }
        if !sources.insert(p.source) {
            return Err(aig_error(format!("duplicate input source {:?}", p.source)));
        }
    }
    let mut pairs = BTreeSet::new();
    for (i, n) in g.and_nodes.iter().enumerate() {
        let expected = g.inputs.len() + 1 + i;
        if n.id.0 as usize != expected {
            return Err(aig_error(format!(
                "expected AND node {expected}, got {}",
                n.id.0
            )));
        }
        if n.a.node >= n.id || n.b.node >= n.id {
            return Err(aig_error(format!(
                "AND {expected} has a non-preceding fanin"
            )));
        }
        if n.a.node == NodeId(0) || n.a.node >= n.b.node {
            return Err(aig_error(format!("noncanonical fanins on AND {expected}")));
        }
        if !pairs.insert((n.a, n.b)) {
            return Err(aig_error(format!("duplicate AND at node {expected}")));
        }
    }
    for l in g.roots() {
        if l.node.0 as usize >= g.node_count() {
            return Err(aig_error(format!("unknown boundary node {}", l.node.0)));
        }
    }
    let source = |n: NodeId| {
        (n.0 as usize)
            .checked_sub(1)
            .and_then(|i| g.inputs.get(i))
            .map(|p| p.source)
    };
    for ff in &g.dffs {
        let q = AigSource::Q(ff.id);
        if source(ff.q) != Some(q) || !sources.remove(&q) {
            return Err(aig_error(format!(
                "DFF {} has mismatched or repeated Q {}",
                ff.id.0, ff.q.0
            )));
        }
        if let Some(AigReset {
            kind: ResetKind::Async,
            rst,
            ..
        }) = ff.reset
        {
            if rst.neg || !matches!(source(rst.node), Some(AigSource::Port(_))) {
                return Err(aig_error(format!(
                    "DFF {} async reset must be a positive module input",
                    ff.id.0
                )));
            }
        }
    }
    if let Some(AigSource::Q(id)) = sources.iter().find(|s| matches!(s, AigSource::Q(_))) {
        return Err(aig_error(format!("Q input without DFF {}", id.0)));
    }
    let live = g.reachable();
    if let Some(n) = g.and_nodes.iter().find(|n| !live[n.id.0 as usize]) {
        return Err(aig_error(format!("unreachable AND {}", n.id.0)));
    }
    Ok(())
}
