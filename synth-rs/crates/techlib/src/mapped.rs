//! Structural checks against a specific, validated library (IR_SPEC §7.2).
use crate::{ResetKind, TechLibrary};
use ir::{
    check_span, combinational_order, BitId, Direction, IrError, MappedNetlist, SourceSpan,
    IR_VERSION, MAPPED_KIND,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq)]
pub struct MappedStats {
    pub area: f64,
    /// Longest combinational path in cell levels. Ports and FF state start at zero.
    pub depth: usize,
    /// Driven combinational bits in dependency order. FF state outputs are sources.
    pub combinational_order: Vec<BitId>,
}

fn invalid(message: impl Into<String>, at: Option<&SourceSpan>) -> IrError {
    IrError {
        layer: "mapped",
        code: "E_MAP",
        message: message.into(),
        span: at.cloned(),
        notes: vec![],
    }
}

/// Check structural legality. Matching the source interface and state semantics
/// requires a separate comparison with the pre-map design.
pub fn validate_mapped(net: &MappedNetlist, lib: &TechLibrary) -> Result<MappedStats, IrError> {
    lib.validate()?;
    let m = &net.module;
    if net.ir_version != IR_VERSION
        || net.kind != MAPPED_KIND
        || net.library != lib.name
        || m.name.is_empty()
    {
        return Err(invalid(
            format!(
                "expected named {MAPPED_KIND} v{IR_VERSION} using library {}",
                lib.name
            ),
            None,
        ));
    }
    let mut bits = BTreeMap::new();
    for b in &m.bits {
        check_span("mapped", b.span.as_ref())?;
        check_span("mapped", b.origin.as_ref())?;
        let at = b.span.as_ref().or(b.origin.as_ref());
        if bits.insert(b.id, at).is_some() {
            return Err(invalid(format!("duplicate bit {}", b.id.0), at));
        }
    }
    let mut inputs = BTreeSet::new();
    let mut ports = BTreeSet::new();
    for p in &m.ports {
        if p.name.is_empty() || !ports.insert(&p.name) || p.bits.is_empty() {
            return Err(invalid(
                format!("empty or duplicate port {:?}", p.name),
                None,
            ));
        }
        for &id in &p.bits {
            let Some(&at) = bits.get(&id) else {
                return Err(invalid(
                    format!("port {} references missing bit {}", p.name, id.0),
                    None,
                ));
            };
            if p.direction == Direction::Input && !inputs.insert(id) {
                return Err(invalid(
                    format!("multiple external drivers for bit {}", id.0),
                    at,
                ));
            }
        }
    }
    let mut area = 0.;
    let mut ids = BTreeSet::new();
    let mut driven = inputs.clone();
    let mut comb = BTreeMap::new();
    for inst in &m.instances {
        check_span("mapped", inst.span.as_ref())?;
        check_span("mapped", inst.origin.as_ref())?;
        let at = inst.span.as_ref().or(inst.origin.as_ref());
        let fail =
            |msg: &str| invalid(format!("instance {} ({}): {msg}", inst.id.0, inst.cell), at);
        if !ids.insert(inst.id) {
            return Err(fail("duplicate ID"));
        }
        let cell = lib.cell(&inst.cell).ok_or_else(|| fail("unknown cell"))?;
        area += cell.area;
        if !area.is_finite() {
            return Err(fail("area sum overflow"));
        }
        let pins = &inst.pins;
        for name in cell
            .input_pins
            .iter()
            .chain(cell.output_pins.iter().map(|o| &o.name))
        {
            let id = pins
                .get(name)
                .ok_or_else(|| fail(&format!("missing pin {name}")))?;
            if !bits.contains_key(id) {
                return Err(fail(&format!("pin {name} references missing bit {}", id.0)));
            }
        }
        if pins.len() != cell.input_pins.len() + cell.output_pins.len() {
            return Err(fail("unexpected pin or explicit supply"));
        }
        if let Some(ff) = &cell.ff {
            if !inputs.contains(&pins[&ff.clock_pin]) {
                return Err(fail("clock must be a top-level input"));
            }
            if let Some(r) = &ff.reset {
                if r.kind == ResetKind::Async && !inputs.contains(&pins[&r.pin]) {
                    return Err(fail("asynchronous reset must be a top-level input"));
                }
            }
        }
        for out in &cell.output_pins {
            let id = pins[&out.name];
            if !driven.insert(id) {
                return Err(fail(&format!("multiple drivers for bit {}", id.0)));
            }
            if let Some(table) = &out.function {
                // An FF can also have a combinational output. Track dependencies
                // per output, and only on inputs in its Boolean support.
                let table = table.as_bytes();
                let deps = cell
                    .input_pins
                    .iter()
                    .enumerate()
                    .filter_map(|(j, pin)| {
                        (0..table.len())
                            .any(|i| table[i] != table[i ^ (1 << j)])
                            .then_some(pins[pin])
                    })
                    .collect::<Vec<_>>();
                comb.insert(id, (deps, at));
            }
        }
    }
    for (&id, &at) in &bits {
        if !driven.contains(&id) {
            return Err(invalid(format!("undriven bit {}", id.0), at));
        }
    }
    let graph = comb
        .iter()
        .map(|(&id, (deps, _))| (id, deps.iter().copied().filter(|d| comb.contains_key(d))));
    let combinational_order = combinational_order(graph).map_err(|id| {
        invalid(
            format!("combinational loop through bit {}", id.0),
            comb[&id].1,
        )
    })?;
    let mut levels = BTreeMap::new();
    for id in &combinational_order {
        let upstream = comb[id]
            .0
            .iter()
            .filter_map(|dep| levels.get(dep))
            .max()
            .copied()
            .unwrap_or(0usize);
        levels.insert(*id, upstream + 1);
    }
    Ok(MappedStats {
        depth: levels.values().copied().max().unwrap_or(0),
        area,
        combinational_order,
    })
}
