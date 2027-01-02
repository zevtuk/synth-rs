//! Interpret the finished AIG as explicit AND/NOT gates for M4.
//! Only port layout and external identities come from the bit design.
use super::simulate;
use crate::{
    equiv::{error, evaluate::settle, sat::Limits, Boundary},
    stats, ProofStats,
};
use ir::{
    Aig, AigError, AigSource, BitBuilder, BitCellKind::*, BitId, BitNetlist, BitPort, BitReset,
    CellId, Direction::*, Literal,
};
use std::collections::{BTreeMap, BTreeSet};

/// Compare external outputs in flattened port order and state by DFF ID.
/// The bit design supplies the port widths and original clock identities.
pub fn require_aig_equivalent(
    net: &BitNetlist,
    g: &Aig,
    limits: Limits,
) -> Result<ProofStats, AigError> {
    net.validate()?;
    g.validate()?;
    let trace = if net.module.bits.len() >= super::partition::THRESHOLD {
        super::lift::build(net, true)?.1
    } else {
        None
    };
    check_lift(net, g, trace.as_ref(), limits)
}

// Both operands have already passed validation.
pub(super) fn check_lift(
    net: &BitNetlist,
    g: &Aig,
    trace: Option<&super::lift::Trace>,
    limits: Limits,
) -> Result<ProofStats, AigError> {
    let _span = ir::trace::enter("proof.lift", net.module.bits.len());
    // When checking against the original lowering, DCE may have removed
    // the last data use of a clock. Its port still appears in both miter
    // views and the DFF metadata must still match. SAT checks any data use.
    let actual: BTreeSet<_> = g.inputs.iter().map(|p| p.source).collect();
    let mut expected: BTreeSet<_> = net
        .module
        .ports
        .iter()
        .filter(|p| p.direction == Input)
        .flat_map(|p| p.bits.iter().copied().map(AigSource::Port))
        .collect();
    for c in &net.module.cells {
        if let Dff { clk, .. } = c.kind {
            expected.insert(AigSource::Q(c.id));
            if !actual.contains(&AigSource::Port(clk)) {
                expected.remove(&AigSource::Port(clk));
            }
        }
    }
    if expected != actual {
        return Err(error("AIG port or register sources differ"));
    }
    let view = View::new(&net.module.ports, g)?;
    if let Some(trace) = trace {
        let pair = Boundary::new(net, &view.net)?;
        let mut queries =
            crate::equiv::Partitions::new(pair.sources().len(), pair.observables().len(), limits);
        let clocks = net.clock_only_inputs();
        let matches = |p: BitId, q: BitId| {
            let Some(&lit) = trace.wires.get(&p) else {
                return false;
            };
            let Some(l) = trace.project(lit) else {
                return false;
            };
            let Some(&id) = view.nodes.get(l.node.0 as usize) else {
                return false;
            };
            if l.neg {
                view.inverted.get(&id) == Some(&q)
            } else {
                id == q
            }
        };
        if pair.sources().iter().all(|p| {
            if clocks.contains(&p.reference) {
                !trace.wires.contains_key(&p.reference)
            } else {
                matches(p.reference, p.implementation)
            }
        }) && pair
            .observables()
            .iter()
            .all(|p| matches(p.reference, p.implementation))
            && super::partition::check(net, g, trace, &mut queries)?
        {
            return Ok(queries.stats);
        }
        let full = verify("aig", net, None, g, &view, queries.stats.remaining())?;
        return Ok(queries.stats.then(full));
    }
    verify("aig", net, None, g, &view, limits)
}

/// Require two validated graphs to agree on every output position and
/// register sink. Inputs correspond by source identity, including clocks.
pub fn require_graph_equivalent(
    before: &Aig,
    after: &Aig,
    limits: Limits,
) -> Result<ProofStats, AigError> {
    check_graphs("aig equivalence", before, after, limits)
}

pub(super) fn check_graphs(
    pass: &str,
    before: &Aig,
    after: &Aig,
    limits: Limits,
) -> Result<ProofStats, AigError> {
    let _span = ir::trace::enter("proof.graphs", before.node_count());
    before.validate()?;
    after.validate()?;
    let sources = |g: &Aig| g.inputs.iter().map(|p| p.source).collect::<BTreeSet<_>>();
    if sources(before) != sources(after) {
        return Err(error("AIG port or register sources differ"));
    }
    // Both views use the same scalar port layout. Clock-only sources are
    // restored solely to check clock identities against the reference.
    let mut ids: BTreeSet<_> = before.dffs.iter().map(|ff| ff.clk).collect();
    for p in &before.inputs {
        if let AigSource::Port(id) = p.source {
            ids.insert(id);
        }
    }
    let mut layout: Vec<_> = ids
        .into_iter()
        .map(|id| BitPort {
            name: format!("input{}", id.0),
            direction: Input,
            bits: vec![id],
        })
        .collect();
    if !before.outputs.is_empty() {
        layout.push(BitPort {
            name: "outputs".into(),
            direction: Output,
            bits: vec![BitId(0); before.outputs.len()],
        });
    }
    let left = View::new(&layout, before)?;
    let right = View::new(&layout, after)?;
    verify(
        pass,
        &left.net,
        Some((before, &left)),
        after,
        &right,
        limits,
    )
}

fn verify(
    pass: &str,
    net: &BitNetlist,
    reference: Option<(&Aig, &View)>,
    g: &Aig,
    view: &View,
    limits: Limits,
) -> Result<ProofStats, AigError> {
    stats::verify_with_replay(
        reference.is_some(),
        pass,
        Boundary::new(net, &view.net).map(|mut pair| {
            pair.simulation_probes = true;
            pair
        }),
        limits,
        |pair, assignment| {
            if let Some((graph, left)) = reference {
                left.replay(
                    graph,
                    pair.sources().iter().map(|p| p.reference),
                    assignment,
                )?;
            }
            view.replay(
                g,
                pair.sources().iter().map(|p| p.implementation),
                assignment,
            )
        },
    )
}

/// Build the bit miter operand for a reconstructed graph. The caller has
/// already bound its port inputs to the supplied layout by position.
pub(crate) fn verification_view(layout: &[BitPort], g: &Aig) -> Result<BitNetlist, AigError> {
    Ok(View::new(layout, g)?.net)
}

struct View {
    net: BitNetlist,
    inputs: Vec<BitId>,
    roots: Vec<BitId>,
    nodes: Vec<BitId>,
    inverted: BTreeMap<BitId, BitId>,
}

impl View {
    fn replay(
        &self,
        g: &Aig,
        sources: impl ExactSizeIterator<Item = BitId>,
        assignment: &[bool],
    ) -> Result<(), AigError> {
        let values = settle(&self.net, sources, assignment)?;
        let inputs: Vec<_> = self.inputs.iter().map(|id| values[id]).collect();
        if simulate(g, &inputs)?
            .into_iter()
            .ne(self.roots.iter().map(|id| values[id]))
        {
            return Err(error("SAT witness failed direct AIG replay"));
        }
        Ok(())
    }

    fn new(layout: &[BitPort], g: &Aig) -> Result<Self, AigError> {
        let mut b = BitBuilder::new(&g.name);
        let mut ports = BTreeMap::new();
        for p in layout.iter().filter(|p| p.direction == Input) {
            for &id in &p.bits {
                ports.insert(id, b.add_bit(format!("port{}", id.0), None)?);
            }
        }
        let zero = b.add_bit("zero", None)?;
        b.add_cell(Const0 { y: zero }, None)?;
        let mut nodes = vec![zero];
        for p in &g.inputs {
            nodes.push(match p.source {
                AigSource::Port(id) => ports[&id],
                AigSource::Q(_) => b.add_bit(&p.name, None)?,
            });
        }
        let inputs = nodes[1..].to_vec();
        let mut inverted = BTreeMap::new();
        let mut wire =
            |b: &mut BitBuilder, nodes: &[BitId], l: Literal| -> Result<BitId, AigError> {
                let a = nodes[l.node.0 as usize];
                if !l.neg {
                    return Ok(a);
                }
                if let Some(&id) = inverted.get(&a) {
                    return Ok(id);
                }
                let y = b.add_bit(format!("neg{}", l.node.0), None)?;
                b.add_cell(Not { a, y }, None)?;
                inverted.insert(a, y);
                Ok(y)
            };
        for n in &g.and_nodes {
            let a = wire(&mut b, &nodes, n.a)?;
            let r = wire(&mut b, &nodes, n.b)?;
            let y = b.add_bit(format!("and{}", n.id.0), None)?;
            b.add_cell(And2 { a, b: r, y }, None)?;
            nodes.push(y);
        }
        let roots = g
            .roots()
            .map(|l| wire(&mut b, &nodes, l))
            .collect::<Result<Vec<_>, _>>()?;
        let mut outputs = roots[..g.outputs.len()].iter().copied();
        for p in layout {
            let bits = match p.direction {
                Input => p.bits.iter().map(|id| ports[id]).collect(),
                Output => outputs.by_ref().take(p.bits.len()).collect::<Vec<_>>(),
            };
            if bits.len() != p.bits.len() {
                return Err(error("missing AIG output"));
            }
            b.add_port(&p.name, p.direction, bits);
        }
        if outputs.next().is_some() {
            return Err(error("extra AIG output"));
        }
        let mut stable = BTreeMap::new();
        for ff in &g.dffs {
            let clk = *ports
                .get(&ff.clk)
                .ok_or_else(|| error(format!("DFF {} has unknown clock", ff.id.0)))?;
            let d = wire(&mut b, &nodes, ff.d)?;
            let en = ff.en.map(|l| wire(&mut b, &nodes, l)).transpose()?;
            let reset = if let Some(r) = ff.reset {
                Some(BitReset {
                    rst: wire(&mut b, &nodes, r.rst)?,
                    kind: r.kind,
                    active: r.active,
                    value: r.value,
                })
            } else {
                None
            };
            let id = b.add_cell(
                Dff {
                    q: nodes[ff.q.0 as usize],
                    d,
                    clk,
                    clk_edge: ff.clk_edge,
                    en,
                    reset,
                },
                None,
            )?;
            stable.insert(id, ff.id);
        }
        // Builder IDs are temporary. Restore sparse DFF identities without
        // colliding with the newly allocated combinational cells.
        let mut view = b.finish()?;
        let reserved: BTreeSet<_> = stable.values().copied().collect();
        let mut free = (0..=u32::MAX)
            .map(CellId)
            .filter(|id| !reserved.contains(id));
        for c in &mut view.module.cells {
            c.id = match stable.get(&c.id) {
                Some(id) => *id,
                None => free.next().ok_or_else(|| error("cell IDs exhausted"))?,
            };
        }
        Ok(Self {
            net: view,
            inputs,
            roots,
            nodes,
            inverted,
        })
    }
}

/// Compare two single-output cones with the same independent leaf order.
/// A separating assignment is a normal sweep outcome, subject to replay.
pub(super) fn compare_cones(
    left: &Aig,
    right: &Aig,
    limits: Limits,
    timer: &mut crate::equiv::sat::profile::SweepTimer,
) -> Result<(ProofStats, Option<Vec<bool>>), AigError> {
    use crate::equiv::Verdict;
    if left.inputs != right.inputs {
        return Err(error("sweep cone inputs differ"));
    }
    let mut layout = Vec::new();
    if !left.inputs.is_empty() {
        layout.push(BitPort {
            name: "leaves".into(),
            direction: Input,
            bits: left
                .inputs
                .iter()
                .map(|p| match p.source {
                    AigSource::Port(id) => Ok(id),
                    AigSource::Q(_) => Err(error("uncut sweep cone register")),
                })
                .collect::<Result<_, _>>()?,
        });
    }
    layout.push(BitPort {
        name: "y".into(),
        direction: Output,
        bits: vec![BitId(0)],
    });
    let a = View::new(&layout, left)?;
    let b = View::new(&layout, right)?;
    timer.mark("views");
    let mut pair = Boundary::new(&a.net, &b.net)?;
    pair.simulation_probes = true;
    timer.mark("boundary");
    let check = pair.check_timed(limits, timer).map_err(|mut e| {
        e.message = format!("sweep candidate: {}", e.message);
        e
    })?;
    let stats = ProofStats {
        partitions: 0,
        reused: 0,
        sources: pair.sources().len(),
        observables: pair.observables().len(),
        variables: check.variables,
        clauses: check.clauses,
        search: check.stats,
        limits,
    };
    let witness = match check.verdict {
        Verdict::Equivalent => None,
        Verdict::Different { assignment, .. } => {
            if simulate(left, &assignment)? == simulate(right, &assignment)? {
                return Err(error("sweep witness failed cone replay"));
            }
            timer.mark("cone_replay");
            Some(assignment)
        }
    };
    Ok((stats, witness))
}

/// Prove a shared AIG for the complete disagreement circuit, then
/// normalize two-input cones on both sides in the same node namespace.
/// Each lift checks its own trace and spends only the remaining budget.
pub(crate) fn reduce(
    miter: &BitNetlist,
    limits: Limits,
) -> Result<(BitNetlist, ProofStats), AigError> {
    let _span = ir::trace::enter("proof.reduce", miter.module.bits.len());
    let stage = |net: &BitNetlist, normalize, limits| {
        let (graph, trace) = super::lift::construct(net, true, normalize)?;
        let proof = check_lift(net, &graph, trace.as_ref(), limits)?;
        let view = verification_view(&net.module.ports, &graph)?;
        Ok::<_, AigError>((view, proof))
    };
    let (simple, first) = stage(miter, false, limits)?;
    let (net, second) = stage(&simple, true, first.remaining())?;
    Ok((net, first.then(second)))
}
