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
    pub(super) fn reduce(
        &self,
        limits: super::sat::Limits,
    ) -> Result<(Self, crate::ProofStats), BitError> {
        // Both verified lifts preserve port order and the single differ bit.
        let (net, proof) = crate::aig::reduce(&self.net, limits)?;
        let differ = net
            .module
            .ports
            .iter()
            .find(|p| p.direction == Direction::Output)
            .ok_or_else(|| super::error("missing reduced disagreement output"))?
            .bits[0];
        Ok((Self { net, differ }, proof))
    }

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

        Miter::compare(
            builder,
            self.observables()
                .iter()
                .map(|p| (left[&p.reference], right[&p.implementation])),
        )
    }
}

impl Miter {
    pub(crate) fn compare(
        mut builder: BitBuilder,
        pairs: impl Iterator<Item = (BitId, BitId)>,
    ) -> Result<Self, BitError> {
        let mut level = Vec::new();
        for (i, (a, b)) in pairs.enumerate() {
            let y = builder.add_bit(format!("xor[{i}]"), None)?;
            builder.add_cell(Xor2 { a, b, y }, None)?;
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
        let gate = remap(c.kind, y, ids);
        builder.add_cell_with_origin(gate, c.span.clone(), c.origin.clone())?;
        ids.insert(old, y);
    }
    Ok(())
}

pub(crate) fn remap(
    kind: ir::BitCellKind,
    y: BitId,
    ids: &BTreeMap<BitId, BitId>,
) -> ir::BitCellKind {
    let n = |id| ids[&id];
    match kind {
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
    }
}

/// A replayed violation. Arm indices are zero-based in source order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseViolation {
    Overlap(usize, usize),
    Missing,
}

/// Check overlap and coverage only on paths reaching the decision.
/// Every match and guard must be a scalar boundary wire of the cone.
pub fn case_violation(
    cone: &ir::WordNetlist,
    matches: &[ir::SignalId],
    path: &[(ir::SignalId, bool)],
    exclusive: bool,
    coverage: bool,
    limits: super::sat::Limits,
) -> Result<Option<CaseViolation>, BitError> {
    use super::{error, sat};
    let (bits, _, wires) = crate::BitLowerPass::default().run_with_wires(cone, limits)?;
    let net = &bits;
    let ports: std::collections::BTreeSet<_> = cone.module.ports.iter().map(|p| p.signal).collect();
    let scalar = |id: &ir::SignalId| match wires.get(id).map(Vec::as_slice) {
        Some(&[bit]) if ports.contains(id) => Ok(bit),
        _ => Err(error("expected scalar case predicate port")),
    };
    let outputs = matches.iter().map(scalar).collect::<Result<Vec<_>, _>>()?;
    let guards = path
        .iter()
        .map(|(id, level)| Ok((scalar(id)?, *level)))
        .collect::<Result<Vec<_>, BitError>>()?;
    if net
        .module
        .cells
        .iter()
        .any(|c| matches!(c.kind, Dff { .. }))
    {
        return Err(error("expected combinational case predicates"));
    }
    let mut b = BitBuilder::new("case_check");
    let mut ids = BTreeMap::new();
    let mut inputs = vec![];
    let mut sources = vec![];
    for port in &net.module.ports {
        if port.direction == Direction::Input {
            for &id in &port.bits {
                let wire = b.add_bit(format!("input{}", id.0), None)?;
                inputs.push(wire);
                sources.push(id);
                ids.insert(id, wire);
            }
        }
    }
    if !inputs.is_empty() {
        b.add_port("inputs", Direction::Input, inputs);
    }
    copy_logic(&mut b, net, "case", &mut ids)?;
    let zero = b.add_bit("zero", None)?;
    b.add_cell(Const0 { y: zero }, None)?;
    let mut seen = zero;
    let mut bad = zero;
    for (i, id) in outputs.iter().enumerate() {
        let hit = ids[id];
        if exclusive {
            let both = b.add_bit(format!("both{i}"), None)?;
            b.add_cell(
                And2 {
                    a: seen,
                    b: hit,
                    y: both,
                },
                None,
            )?;
            let y = b.add_bit(format!("overlap{i}"), None)?;
            b.add_cell(Or2 { a: bad, b: both, y }, None)?;
            bad = y;
        }
        let y = b.add_bit(format!("seen{i}"), None)?;
        b.add_cell(Or2 { a: seen, b: hit, y }, None)?;
        seen = y;
    }
    if coverage {
        let miss = b.add_bit("miss", None)?;
        b.add_cell(Not { a: seen, y: miss }, None)?;
        let y = b.add_bit("violation", None)?;
        b.add_cell(Or2 { a: bad, b: miss, y }, None)?;
        bad = y;
    }
    for (i, &(id, level)) in guards.iter().enumerate() {
        let mut active = ids[&id];
        if !level {
            let y = b.add_bit(format!("not_guard{i}"), None)?;
            b.add_cell(Not { a: active, y }, None)?;
            active = y;
        }
        let y = b.add_bit(format!("guarded{i}"), None)?;
        b.add_cell(
            And2 {
                a: bad,
                b: active,
                y,
            },
            None,
        )?;
        bad = y;
    }
    b.add_port("differ", Direction::Output, vec![bad]);
    let miter = Miter {
        net: b.finish()?,
        differ: bad,
    };
    let query = miter.disagreement_cnf()?;
    match sat::solve(query.cnf(), limits)?.outcome {
        sat::Outcome::Unsat => Ok(None),
        sat::Outcome::Sat(model) => {
            let assignment = query.source_assignment(&model)?;
            let values = settle(net, sources.into_iter(), &assignment)?;
            if guards.iter().any(|(id, level)| values[id] != *level) {
                return Err(error("case witness failed path replay"));
            }
            let mut hits = outputs
                .iter()
                .enumerate()
                .filter_map(|(i, id)| values[id].then_some(i));
            match (hits.next(), hits.next()) {
                (Some(a), Some(b)) if exclusive => Ok(Some(CaseViolation::Overlap(a, b))),
                (None, None) if coverage => Ok(Some(CaseViolation::Missing)),
                _ => Err(error("case witness failed replay")),
            }
        }
    }
}
