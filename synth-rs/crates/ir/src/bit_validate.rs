//! Independent bit-level validation (IR_SPEC §§2 and 5).
use crate::{
    bit::*, diagnostic::check_span, topology, BitError, CellId, Direction, ResetKind, SourceSpan,
    IR_VERSION,
};
use std::collections::{BTreeMap, BTreeSet};

impl BitNetlist {
    /// Validate a finished document, including stored combinational order.
    pub fn validate(&self) -> Result<Vec<CellId>, BitError> {
        validate_bit(self)
    }

    /// Check all invariants except storage order. Ties use lowest ready cell ID.
    pub fn topological_order(&self) -> Result<Vec<CellId>, BitError> {
        check(self, false)
    }
}

/// Return deterministic combinational IDs. Any valid stored topological order is accepted.
pub fn validate_bit(net: &BitNetlist) -> Result<Vec<CellId>, BitError> {
    check(net, true)
}

fn error(code: &'static str, message: impl Into<String>, at: Option<&SourceSpan>) -> BitError {
    BitError::new("bit", code, message, at)
}

fn check(net: &BitNetlist, require_order: bool) -> Result<Vec<CellId>, BitError> {
    if net.ir_version != IR_VERSION || net.kind != BIT_KIND {
        return Err(error(
            "E_UNSUPPORTED",
            format!(
                "expected {BIT_KIND} v{IR_VERSION}, got {} v{}",
                net.kind, net.ir_version
            ),
            None,
        ));
    }
    let m = &net.module;
    let mut bits = BTreeMap::new();
    for b in &m.bits {
        check_span("bit", b.span.as_ref())?;
        check_span("bit", b.origin.as_ref())?;
        let at = b.span.as_ref().or(b.origin.as_ref());
        if bits.insert(b.id, at).is_some() {
            return Err(error("E_ID", format!("duplicate bit ID {}", b.id.0), at));
        }
    }
    let mut names = BTreeSet::new();
    let mut inputs = BTreeSet::new();
    for p in &m.ports {
        if p.bits.is_empty() {
            return Err(error(
                "E_WIDTH",
                format!("port {} has zero width", p.name),
                None,
            ));
        }
        if !names.insert(&p.name) {
            return Err(error(
                "E_ID",
                format!("duplicate port {}", p.name),
                bits.get(&p.bits[0]).copied().flatten(),
            ));
        }
        for &id in &p.bits {
            let Some(&at) = bits.get(&id) else {
                return Err(error(
                    "E_REF",
                    format!("port {} references missing bit {}", p.name, id.0),
                    None,
                ));
            };
            // Output ports are loads. Several loads can share a driven bit.
            if p.direction == Direction::Input && !inputs.insert(id) {
                return Err(error(
                    "E_MULTIDRIVER",
                    format!("multiple input drivers for bit {}", id.0),
                    at,
                ));
            }
        }
    }
    let mut cells = BTreeMap::new();
    let mut drivers = BTreeMap::new();
    for (index, c) in m.cells.iter().enumerate() {
        check_span("bit", c.span.as_ref())?;
        check_span("bit", c.origin.as_ref())?;
        let y = c.kind.output();
        let at = c
            .span
            .as_ref()
            .or(c.origin.as_ref())
            .or_else(|| bits.get(&y).copied().flatten());
        if cells.insert(c.id, (c, at)).is_some() {
            return Err(error("E_ID", format!("duplicate cell ID {}", c.id.0), at));
        }
        for id in std::iter::once(y).chain(c.kind.inputs()) {
            if !bits.contains_key(&id) {
                return Err(error(
                    "E_REF",
                    format!("cell {} references missing bit {}", c.id.0, id.0),
                    at,
                ));
            }
        }
        if inputs.contains(&y) {
            return Err(error(
                "E_MULTIDRIVER",
                format!("cell {} drives input bit {}", c.id.0, y.0),
                at,
            ));
        }
        if let Some((prev, _)) = drivers.insert(y, (c.id, index)) {
            return Err(error(
                "E_MULTIDRIVER",
                format!("cells {} and {} drive bit {}", prev.0, c.id.0, y.0),
                at,
            ));
        }
        if let BitCellKind::Dff { clk, reset, .. } = c.kind {
            if !inputs.contains(&clk) {
                return Err(error(
                    "E_CLOCK",
                    format!("cell {} clock bit {} must be a direct input", c.id.0, clk.0),
                    at.or(bits[&clk]),
                ));
            }
            if let Some(r) = reset {
                if r.kind == ResetKind::Async && !inputs.contains(&r.rst) {
                    return Err(error(
                        "E_RESET",
                        format!(
                            "cell {} asynchronous reset bit {} must be a direct input",
                            c.id.0, r.rst.0
                        ),
                        at.or(bits[&r.rst]),
                    ));
                }
            }
        }
    }
    for b in &m.bits {
        if !inputs.contains(&b.id) && !drivers.contains_key(&b.id) {
            return Err(error(
                "E_UNDRIVEN",
                format!("bit {} ({}) has no driver", b.id.0, b.name),
                bits[&b.id],
            ));
        }
    }

    // DFF outputs are sources. Check cycles before reporting a storage order error.
    let mut comb = drivers;
    comb.retain(|_, (_, i)| !matches!(m.cells[*i].kind, BitCellKind::Dff { .. }));
    let graph = comb.values().map(|&(id, i)| {
        let deps = m.cells[i]
            .kind
            .inputs()
            .filter_map(|a| comb.get(&a).map(|&(driver, _)| driver));
        (id, deps)
    });
    let order = topology::order(graph).map_err(|id| {
        let (c, at) = cells[&id];
        error(
            "E_LOOP",
            format!(
                "combinational loop through cell {} driving bit {}",
                id.0,
                c.kind.output().0
            ),
            at,
        )
    })?;
    if require_order {
        for (index, c) in m.cells.iter().enumerate() {
            if matches!(c.kind, BitCellKind::Dff { .. }) {
                continue;
            }
            for a in c.kind.inputs() {
                if let Some(&(driver, i)) = comb.get(&a) {
                    if i >= index {
                        return Err(error(
                            "E_BIT",
                            format!(
                                "cell {} precedes driver {} of bit {}",
                                c.id.0, driver.0, a.0
                            ),
                            cells[&c.id].1,
                        ));
                    }
                }
            }
        }
    }
    Ok(order)
}
