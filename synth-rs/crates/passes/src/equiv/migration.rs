//! Compare two independent lowerings. Match by elaborated declaration
//! path and normalized bit, or logical memory address and bit.
use super::{error, sat::Limits, Boundary, Verdict};
use crate::{bitblast::Wires, BitLowerPass};
use ir::{BitError, BitId, CellKind, WordNetlist};
use std::collections::BTreeMap;

#[derive(Debug, Ord, PartialOrd, Eq, PartialEq)]
enum State<'a> {
    Signal(&'a str),
    Row(usize),
}

fn state<'a>(
    net: &'a WordNetlist,
    wires: &Wires,
) -> Result<BTreeMap<(State<'a>, usize), BitId>, BitError> {
    let m = &net.module;
    let names: BTreeMap<_, _> = m.signals.iter().map(|s| (s.id, s.name.as_str())).collect();
    let mut result = BTreeMap::new();
    for cell in &m.cells {
        if let CellKind::Dff { q, .. } = cell.kind {
            let row = m
                .memory
                .as_ref()
                .and_then(|mem| mem.entries.iter().position(|id| *id == q));
            for (i, &bit) in wires[&q].iter().enumerate() {
                let key = row.map_or(State::Signal(names[&q]), State::Row);
                if result.insert((key, i), bit).is_some() {
                    return Err(error("ambiguous state mapping"));
                }
            }
        }
    }
    Ok(result)
}
/// Only returns the matched state bit count after all three proofs succeed.
/// The caller must enforce any startup assumptions on both sides.
pub fn compare_lowerings(
    a: &WordNetlist,
    b: &WordNetlist,
    limits: Limits,
) -> Result<usize, BitError> {
    let pass = BitLowerPass::default();
    let (left, _, wa) = pass.run_with_wires(a, limits)?;
    let (right, _, wb) = pass.run_with_wires(b, limits)?;
    // Bit-level ports have no signedness. Check this word-level part
    // of the interface before comparing the positional Boolean boundary.
    let signs = |net: &WordNetlist| {
        let by_id: BTreeMap<_, _> = net
            .module
            .signals
            .iter()
            .map(|s| (s.id, s.signed))
            .collect();
        net.module
            .ports
            .iter()
            .map(|p| by_id[&p.signal])
            .collect::<Vec<_>>()
    };
    if a.module.name != b.module.name || signs(a) != signs(b) {
        return Err(error("top or port signedness differs"));
    }
    let lhs = state(a, &wa)?;
    let rhs = state(b, &wb)?;
    if lhs.keys().ne(rhs.keys()) {
        return Err(error(format!(
            "unmatched state: reference {:?}, implementation {:?}",
            lhs.keys(),
            rhs.keys()
        )));
    }
    let mapping = lhs.values().copied().zip(rhs.values().copied()).collect();
    let boundary = Boundary::matched(&left, &right, Some(&mapping))?;
    match boundary.check(limits)?.verdict {
        Verdict::Equivalent => Ok(lhs.len()),
        Verdict::Different {
            assignment,
            differences,
        } => {
            let values: Vec<_> = boundary
                .sources()
                .iter()
                .zip(assignment)
                .map(|(pair, v)| (pair.label, v))
                .collect();
            Err(error(format!(
                "replayed counterexample {values:?}: {differences:?}"
            )))
        }
    }
}
