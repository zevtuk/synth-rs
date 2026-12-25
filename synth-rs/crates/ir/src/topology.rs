use crate::CellId;
use std::collections::{BTreeMap, BTreeSet};

// Kahn's algorithm with ID-ordered ready cells. Keep only combinational edges.
// A repeated pin such as a & a creates one dependency, not two.
// Supply only combinational cells and combinational predecessors.
// On failure the returned ID belongs to a cycle.
pub(crate) fn order<I: Iterator<Item = CellId>>(
    graph: impl Iterator<Item = (CellId, I)>,
) -> Result<Vec<CellId>, CellId> {
    let mut pending = BTreeMap::new();
    let mut ready = BTreeSet::new();
    let mut loads: BTreeMap<CellId, Vec<CellId>> = BTreeMap::new();
    for (id, predecessors) in graph {
        let deps: BTreeSet<_> = predecessors.collect();
        for &d in &deps {
            loads.entry(d).or_default().push(id);
        }
        if deps.is_empty() {
            ready.insert(id);
        }
        pending.insert(id, deps);
    }
    let mut order = Vec::with_capacity(pending.len());
    while let Some(id) = ready.pop_first() {
        pending.remove(&id);
        order.push(id);
        if let Some(users) = loads.get(&id) {
            for user in users {
                let deps = pending
                    .get_mut(user)
                    .expect("dependent cell is still pending");
                deps.remove(&id);
                if deps.is_empty() {
                    ready.insert(*user);
                }
            }
        }
    }
    if let Some(&first) = pending.keys().next() {
        // A blocked load can be downstream of the cycle. Walk predecessors
        // until we repeat an actual loop member, without recursive DFS.
        let mut id = first;
        let mut seen = BTreeSet::new();
        while seen.insert(id) {
            id = *pending[&id]
                .first()
                .expect("blocked cells have a predecessor");
        }
        return Err(id);
    }
    Ok(order)
}
