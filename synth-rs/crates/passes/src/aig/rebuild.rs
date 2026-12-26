//! Common AIG reconstruction and mandatory whole-design comparison.
use super::verify::check_graphs;
use crate::{
    equiv::{error, sat::Limits},
    ProofStats,
};
use ir::{Aig, AigBuilder, AigError, AigSource, AndNode, BitId, Literal, NodeId};

pub(super) fn translate(l: Literal, map: &[Literal]) -> Literal {
    let mapped = map[l.node.0 as usize];
    if l.neg {
        !mapped
    } else {
        mapped
    }
}

pub(super) fn rebuild(
    pass: &str,
    g: &Aig,
    limits: Limits,
    mut replace: impl FnMut(&mut AigBuilder, &AndNode, &[Literal]) -> Result<Option<Literal>, AigError>,
) -> Result<(Aig, Vec<Option<Literal>>, ProofStats), AigError> {
    let mut b = AigBuilder::new(&g.name);
    let mut mapped = vec![Literal::ZERO];
    for p in &g.inputs {
        mapped.push(b.add_input(&p.name, p.source)?);
    }
    for n in &g.and_nodes {
        let y = match replace(&mut b, n, &mapped)? {
            Some(y) => y,
            None => b.and(translate(n.a, &mapped), translate(n.b, &mapped))?,
        };
        mapped.push(y);
    }
    let mut map: Vec<_> = mapped.into_iter().map(Some).collect();
    let (graph, proof) = finish(pass, g, b, &mut map, limits)?;
    Ok((graph, map, proof))
}

pub(super) fn finish(
    pass: &str,
    g: &Aig,
    mut builder: AigBuilder,
    map: &mut [Option<Literal>],
    limits: Limits,
) -> Result<(Aig, ProofStats), AigError> {
    let remap = |l: Literal| {
        let y = map[l.node.0 as usize].expect("observable roots are retained");
        if l.neg {
            !y
        } else {
            y
        }
    };
    for p in &g.outputs {
        builder.add_output(&p.name, remap(p.literal))?;
    }
    for mut ff in g.dffs.iter().copied() {
        ff.d = remap(ff.d);
        ff.en = ff.en.map(remap);
        if let Some(r) = &mut ff.reset {
            r.rst = remap(r.rst);
        }
        builder.add_dff(ff)?;
    }
    let (result, ids) = builder.finish_with_mapping()?;
    let proof_stats = check_graphs(pass, g, &result, limits)?;
    for entry in map {
        *entry = entry.and_then(|l| ids[l.node.0 as usize].map(|node| Literal { node, ..l }));
    }

    Ok((result, proof_stats))
}

/// Isolate an original cone. Its cut leaves become independent variables,
/// including register outputs when checking a sweep candidate.
pub(super) fn cone(g: &Aig, root: Literal, leaves: &[NodeId]) -> Result<Aig, AigError> {
    let mut b = AigBuilder::new("cone");
    let mut map = vec![Literal::ZERO; g.node_count()];
    for &id in leaves {
        map[id.0 as usize] = b.add_input(format!("n{}", id.0), AigSource::Port(BitId(id.0)))?;
    }
    let mut needed = vec![false; g.node_count()];
    needed[root.node.0 as usize] = true;
    for n in g.and_nodes.iter().rev() {
        let i = n.id.0 as usize;
        if needed[i] && map[i] == Literal::ZERO {
            needed[n.a.node.0 as usize] = true;
            needed[n.b.node.0 as usize] = true;
        }
    }
    for p in &g.inputs {
        let i = p.node.0 as usize;
        if needed[i] && map[i] == Literal::ZERO {
            return Err(error(format!("cut misses input node {i}")));
        }
    }
    for n in &g.and_nodes {
        let i = n.id.0 as usize;
        if needed[i] && map[i] == Literal::ZERO {
            map[i] = b.and(translate(n.a, &map), translate(n.b, &map))?;
        }
    }
    b.add_output("y", translate(root, &map))?;
    b.finish()
}
