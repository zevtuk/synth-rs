//! Factor one private add/subtract pair selected by an input bit.
use super::*;
use ir::{BinaryOp, CellKind, Direction, UnaryOp};

#[derive(Clone, Copy)]
pub(super) struct Shared {
    output: SignalId,
    a: SignalId,
    b: SignalId,
    sel: SignalId,
    invert: bool,
    pub source: (SignalId, usize),
}

impl Adder {
    /// Whether the validated word design contains a shareable arithmetic mux.
    pub fn can_share(net: &WordNetlist) -> bool {
        Shared::find(net).is_some()
    }
}

impl Shared {
    pub(super) fn find(net: &WordNetlist) -> Option<Self> {
        let m = &net.module;
        let mut uses = BTreeMap::new();
        let mut drivers = BTreeMap::new();
        for cell in &m.cells {
            drivers.insert(cell.kind.output(), &cell.kind);
            for id in cell.kind.inputs() {
                *uses.entry(id).or_insert(0usize) += 1;
            }
        }
        for port in &m.ports {
            if port.direction == Direction::Output {
                *uses.entry(port.signal).or_default() += 1;
            }
        }
        // One source split bounds proof work. Prefer the widest private pair.
        m.signals
            .iter()
            .filter_map(|signal| {
                let output = signal.id;
                let CellKind::Mux { sel, t, f, .. } = **drivers.get(&output)? else {
                    return None;
                };
                if signal.width < 4 || uses.get(&t) != Some(&1) || uses.get(&f) != Some(&1) {
                    return None;
                }
                let binary = |id| match **drivers.get(&id)? {
                    CellKind::Binary { op, a, b, .. } => Some((op, a, b)),
                    _ => None,
                };
                let (sub, add, invert) = match (binary(t)?, binary(f)?) {
                    (s @ (BinaryOp::Sub, ..), a @ (BinaryOp::Add, ..)) => (s, a, false),
                    (a @ (BinaryOp::Add, ..), s @ (BinaryOp::Sub, ..)) => (s, a, true),
                    _ => return None,
                };
                let (_, a, b) = sub;
                if (add.1, add.2) != (a, b) && (add.1, add.2) != (b, a) {
                    return None;
                }
                let mut source = (sel, 0usize);
                // Follow only value-preserving aliases to a primary input.
                for _ in 0..=drivers.len() {
                    match drivers.get(&source.0) {
                        Some(CellKind::Slice { a, lsb, .. }) => {
                            source = (*a, source.1 + *lsb as usize)
                        }
                        Some(CellKind::Unary {
                            op: UnaryOp::Copy,
                            a,
                            ..
                        }) => source.0 = *a,
                        None => {
                            return Some((
                                signal.width,
                                output,
                                Self {
                                    output,
                                    a,
                                    b,
                                    sel,
                                    invert,
                                    source,
                                },
                            ))
                        }
                        _ => return None,
                    }
                }
                None
            })
            .max_by_key(|&(width, id, _)| (width, id))
            .map(|(_, _, plan)| plan)
    }

    pub(super) fn lower(self, gates: &mut Gates, wires: &Wires) -> Result<(), BitError> {
        let mut mode = wires[&self.sel][0];
        if self.invert {
            mode = gates.temp(|y| BitCellKind::Not { a: mode, y })?;
        }
        gates.prefix_add(
            &wires[&self.a],
            &wires[&self.b],
            &wires[&self.output],
            arithmetic::Operation::Selected(mode),
        )
    }

    pub(super) fn matches(self, cell: &Cell) -> bool {
        self.output == cell.kind.output()
    }
}
