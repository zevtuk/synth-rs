use super::*;
use std::collections::BTreeSet;

impl WordBuilder {
    /// Discard floating data only if no dependency reaches a port, register
    /// pin or caller-supplied proof observation. Return removed signal IDs
    /// so callers can update source correspondence without renumbering.
    pub fn finish_pruning_dead_inputs(
        self,
        observations: impl IntoIterator<Item = SignalId>,
    ) -> Result<(WordNetlist, BTreeSet<SignalId>), WordError> {
        let mut net = self.into_netlist();
        let mut missing = Vec::new();
        let order = crate::validate::check(&net, Some(&mut missing))?;
        let m = &mut net.module;
        let unknown = || {
            WordError::new(
                "word",
                "E_REF",
                "missing observation signal",
                m.span.as_ref(),
            )
        };
        if missing.is_empty() {
            if observations
                .into_iter()
                .any(|id| id.0 as usize >= m.signals.len())
            {
                return Err(unknown());
            }
            return Ok((net, BTreeSet::new()));
        }
        // Builder IDs are dense until the final retain. Keep one original
        // missing driver per dependent wire for a source-level diagnostic.
        let mut source = vec![None; m.signals.len()];
        let mut known = vec![None; m.signals.len()];
        for id in missing {
            source[id.0 as usize] = Some(id);
        }
        for id in order {
            let kind = &mut m.cells[id.0 as usize].kind;
            let y = kind.output().0 as usize;
            if let CellKind::Mux { sel, t, f, y } = *kind {
                if let Some(select) = known[sel.0 as usize] {
                    let (a, dead) = if select { (t, f) } else { (f, t) };
                    if source[dead.0 as usize].is_some() {
                        // A mux may change signedness. OR with itself
                        // preserves every bit even for a reinterpretation.
                        *kind = CellKind::Binary {
                            op: BinaryOp::Or,
                            a,
                            b: a,
                            y,
                        };
                    }
                }
            }
            source[y] = kind.inputs().find_map(|i| source[i.0 as usize]);
            if source[y].is_none() {
                known[y] = constant_bit(kind, &known);
            }
        }
        let pins = m
            .cells
            .iter()
            .filter(|c| matches!(c.kind, CellKind::Dff { .. }))
            .flat_map(|c| c.kind.inputs());
        for root in m
            .ports
            .iter()
            .map(|p| p.signal)
            .chain(pins)
            .chain(observations)
        {
            let origin = source.get(root.0 as usize).ok_or_else(unknown)?;
            if let Some(id) = origin {
                let s = &m.signals[id.0 as usize];
                return Err(WordError::new(
                    "word",
                    "E_UNDRIVEN",
                    format!("signal {} ({}) has no driver", id.0, s.name),
                    s.span.as_ref().or(m.span.as_ref()),
                ));
            }
        }
        let removed: BTreeSet<_> = m
            .signals
            .iter()
            .map(|s| s.id)
            .filter(|id| source[id.0 as usize].is_some())
            .collect();
        m.cells.retain(|c| !removed.contains(&c.kind.output()));
        m.signals.retain(|s| !removed.contains(&s.id));
        net.validate()?;
        Ok((net, removed))
    }
}

// Only evaluate exact one-bit expressions. Unknown inputs, including
// register outputs, never supply evidence that a branch is unreachable.
fn constant_bit(kind: &CellKind, known: &[Option<bool>]) -> Option<bool> {
    let get = |i: SignalId| known[i.0 as usize];
    match *kind {
        CellKind::Const { ref bits, .. } if bits.len() == 1 => Some(bits == "1"),
        CellKind::Unary {
            op: UnaryOp::Copy | UnaryOp::RedOr,
            a,
            ..
        } => get(a),
        CellKind::Unary {
            op: UnaryOp::Not | UnaryOp::LogicalNot,
            a,
            ..
        } => Some(!get(a)?),
        CellKind::Compare {
            op: CompareOp::Eq,
            a,
            b,
            ..
        } => Some(get(a)? == get(b)?),
        CellKind::Binary {
            op: BinaryOp::Or,
            a,
            b,
            ..
        } => Some(get(a)? | get(b)?),
        CellKind::Binary {
            op: BinaryOp::And,
            a,
            b,
            ..
        } => Some(get(a)? & get(b)?),
        CellKind::Mux { sel, t, f, .. } => get(if get(sel)? { t } else { f }),
        _ => None,
    }
}
