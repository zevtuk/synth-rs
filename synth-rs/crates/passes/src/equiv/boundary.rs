use super::error;
use ir::{
    BitCellKind::{self, Dff},
    BitError, BitId, BitNetlist, CellId, Direction,
};
use std::collections::BTreeMap;

/// One shared Boolean variable. State is arbitrary, including before reset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source<'a> {
    Input(&'a str, usize),
    Q(CellId),
}

/// Output positions remain distinct even when several load the same driver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Observable<'a> {
    Output(&'a str, usize),
    /// Additional internal signal comparison during word lowering.
    Signal(ir::SignalId, usize),
    Data(CellId),
    Enable(CellId),
    Reset(CellId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pair<T> {
    pub label: T,
    pub reference: BitId,
    pub implementation: BitId,
}

/// Keeps the correspondence tied to the two immutable validated designs.
#[derive(Debug)]
pub struct Boundary<'a> {
    pub(super) reference: &'a BitNetlist,
    pub(super) implementation: &'a BitNetlist,
    pub(super) match_complements: bool,
    pub(crate) simulation_probes: bool,
    pub(super) split_source: Option<usize>,
    sources: Vec<Pair<Source<'a>>>,
    pub(super) observables: Vec<Pair<Observable<'a>>>,
}

fn registers(net: &BitNetlist) -> BTreeMap<CellId, BitCellKind> {
    net.module
        .cells
        .iter()
        .filter(|c| matches!(c.kind, Dff { .. }))
        .map(|c| (c.id, c.kind))
        .collect()
}

impl<'a> Boundary<'a> {
    /// Match the M3 pass interface. No inference from bit IDs or display names.
    pub fn new(
        reference: &'a BitNetlist,
        implementation: &'a BitNetlist,
    ) -> Result<Self, BitError> {
        Self::matched(reference, implementation, None)
    }

    // Optimizations retain DFF cell IDs. The independent word evaluator
    // instead provides the corresponding implementation Q for each register.
    pub(super) fn matched(
        reference: &'a BitNetlist,
        implementation: &'a BitNetlist,
        q_map: Option<&BTreeMap<BitId, BitId>>,
    ) -> Result<Self, BitError> {
        reference.validate()?;
        implementation.validate()?;
        let left = &reference.module.ports;
        let right = &implementation.module.ports;
        if left.len() != right.len() {
            return Err(error(format!(
                "port count differs: {} vs {}",
                left.len(),
                right.len()
            )));
        }
        let mut sources = Vec::new();
        let mut observables = Vec::new();
        let mut inputs = BTreeMap::new();
        for (index, (a, b)) in left.iter().zip(right).enumerate() {
            if a.name != b.name || a.direction != b.direction || a.bits.len() != b.bits.len() {
                return Err(error(format!(
                    "port {index} differs: {:?} {}[{}] vs {:?} {}[{}]",
                    a.direction,
                    a.name,
                    a.bits.len(),
                    b.direction,
                    b.name,
                    b.bits.len()
                )));
            }
            for (i, (&reference, &implementation)) in a.bits.iter().zip(&b.bits).enumerate() {
                match a.direction {
                    Direction::Input => {
                        inputs.insert(reference, implementation);
                        sources.push(Pair {
                            label: Source::Input(&a.name, i),
                            reference,
                            implementation,
                        });
                    }
                    Direction::Output => observables.push(Pair {
                        label: Observable::Output(&a.name, i),
                        reference,
                        implementation,
                    }),
                }
            }
        }
        let rhs = registers(implementation);
        let lhs = if let Some(q_map) = q_map {
            let by_q: BTreeMap<_, _> = rhs.iter().map(|(&id, gate)| (gate.output(), id)).collect();
            let mut matched = BTreeMap::new();
            for gate in registers(reference).into_values() {
                let q = gate.output();
                let &id = q_map
                    .get(&q)
                    .and_then(|candidate| by_q.get(candidate))
                    .ok_or_else(|| error(format!("no corresponding DFF for reference Q {q:?}")))?;
                if matched.insert(id, gate).is_some() {
                    return Err(error("duplicate DFF correspondence"));
                }
            }
            matched
        } else {
            registers(reference)
        };
        if let Some(id) = lhs.keys().find(|id| !rhs.contains_key(id)) {
            return Err(error(format!("missing DFF {}", id.0)));
        }
        if let Some(id) = rhs.keys().find(|id| !lhs.contains_key(id)) {
            return Err(error(format!("extra DFF {}", id.0)));
        }
        for (id, cell) in lhs {
            let (
                Dff {
                    q,
                    d,
                    clk,
                    clk_edge,
                    reset,
                    en,
                },
                Dff {
                    q: q2,
                    d: d2,
                    clk: clk2,
                    clk_edge: edge2,
                    reset: reset2,
                    en: en2,
                },
            ) = (cell, rhs[&id])
            else {
                unreachable!()
            };
            let mismatch = |field: &str| error(format!("DFF {} {field} differs", id.0));
            if inputs[&clk] != clk2 || clk_edge != edge2 {
                return Err(mismatch("clock source or edge"));
            }
            sources.push(Pair {
                label: Source::Q(id),
                reference: q,
                implementation: q2,
            });
            observables.push(Pair {
                label: Observable::Data(id),
                reference: d,
                implementation: d2,
            });
            match (en, en2) {
                (Some(reference), Some(implementation)) => observables.push(Pair {
                    label: Observable::Enable(id),
                    reference,
                    implementation,
                }),
                (None, None) => {}
                _ => return Err(mismatch("enable presence")),
            }
            match (reset, reset2) {
                (Some(a), Some(b)) => {
                    if (a.kind, a.active, a.value) != (b.kind, b.active, b.value) {
                        return Err(mismatch("reset kind, polarity or value"));
                    }
                    observables.push(Pair {
                        label: Observable::Reset(id),
                        reference: a.rst,
                        implementation: b.rst,
                    });
                }
                (None, None) => {}
                _ => return Err(mismatch("reset presence")),
            }
        }
        Ok(Self {
            match_complements: false,
            simulation_probes: false,
            split_source: None,
            reference,
            implementation,
            sources,
            observables,
        })
    }

    pub(crate) fn large(&self) -> bool {
        self.reference.module.bits.len() + self.implementation.module.bits.len() >= 65_536
    }

    /// Input ports in declaration order, LSB first, then Qs by DFF cell ID.
    pub fn sources(&self) -> &[Pair<Source<'a>>] {
        &self.sources
    }
    /// Output ports in declaration order, LSB first, then D, enable and reset by DFF ID.
    pub fn observables(&self) -> &[Pair<Observable<'a>>] {
        &self.observables
    }
}
