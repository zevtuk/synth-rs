//! Forward-only screening of local combinational remaps. The baseline stays
//! immutable. No trial state (including a failed lookup) survives a call.
use super::{finite, sort_endpoints, Endpoint, Times, TimingReport};
use crate::{
    graph::{logic_delay, Driver},
    CellModel, TechLibrary,
};
use ir::{BitId, Instance, InstanceId, IrError, MappedNetlist};
use std::collections::{BTreeMap, BTreeSet};

type Edges = [Option<f64>; 2];

#[derive(Clone, Copy, PartialEq)]
struct Signal {
    slew: Edges,
    arrivals: Edges,
}

/// Index for trials on the exact netlist and library used to build a report.
/// A fixed rising-edge launch can be treated like a primary source.
/// Mixed launch phases and incomplete constraints require full timing.
pub struct LocalTrials<'a> {
    base: &'a TimingReport,
    lib: &'a TechLibrary,
    gates: BTreeMap<InstanceId, (&'a Instance, &'a CellModel)>,
    order: BTreeMap<BitId, usize>,
    areas: Vec<(InstanceId, f64)>,
}

impl<'a> LocalTrials<'a> {
    pub fn new(
        base: &'a TimingReport,
        net: &'a MappedNetlist,
        lib: &'a TechLibrary,
    ) -> Option<Self> {
        let missing = base.graph.nodes.iter().any(|(&id, node)| {
            matches!(&node.driver, Driver::Input(port)
                if id != base.graph.clock_bit && port.delay_ns.is_none())
        });
        if !base.unconstrained.is_empty()
            || missing
            || base.falling.values().any(|t| t.arrival_ns.is_some())
        {
            return None;
        }
        let mut gates = BTreeMap::new();
        let mut areas = Vec::new();
        for inst in &net.module.instances {
            let cell = lib.cell(&inst.cell)?;
            cell.timing.as_ref()?;
            gates.insert(inst.id, (inst, cell));
            areas.push((inst.id, cell.area));
        }
        let order = base
            .graph
            .combinational_order
            .iter()
            .enumerate()
            .map(|(i, &id)| (id, i))
            .collect();
        Some(Self {
            base,
            lib,
            gates,
            order,
            areas,
        })
    }

    fn signal(&self, id: BitId) -> Signal {
        Signal {
            slew: self.base.graph.nodes[&id].slews_ns,
            arrivals: self.base.rising[&id].arrivals,
        }
    }

    /// Score a single-output replacement, optionally absorbing a private
    /// producer. None requests a full rebuild. No required-time back pass is
    /// needed because output constraints and launch edges stay fixed.
    pub fn score(
        &self,
        next: &Instance,
        removed: Option<InstanceId>,
    ) -> Result<Option<(f64, Vec<Endpoint>)>, IrError> {
        let nodes = &self.base.graph.nodes;
        let Some(&(old, cell)) = self.gates.get(&next.id) else {
            return Ok(None);
        };
        let Some(model) = self.lib.cell(&next.cell) else {
            return Ok(None);
        };
        if cell.ff.is_some()
            || cell.output_pins.len() != 1
            || model.output_pins.len() != 1
            || model.ff.is_some()
            || model.timing.is_none()
        {
            return Ok(None);
        }
        let root = old.pins[&cell.output_pins[0].name];
        if next.pins.get(&model.output_pins[0].name) != Some(&root) {
            return Ok(None);
        }
        let mut leaves: BTreeSet<_> = cell.input_pins.iter().map(|p| old.pins[p]).collect();
        if let Some(id) = removed {
            let Some(&(child, c)) = self.gates.get(&id) else {
                return Ok(None);
            };
            if c.ff.is_some() || c.output_pins.len() != 1 {
                return Ok(None);
            }
            let bit = child.pins[&c.output_pins[0].name];
            if !leaves.remove(&bit)
                || nodes[&bit].sinks.len() != 1
                || !nodes[&bit].outputs.is_empty()
            {
                return Ok(None);
            }
            leaves.extend(c.input_pins.iter().map(|p| child.pins[p]));
        }
        let inputs: BTreeSet<_> = model
            .input_pins
            .iter()
            .filter_map(|p| next.pins.get(p).copied())
            .collect();
        if inputs != leaves || model.input_pins.iter().any(|p| !next.pins.contains_key(p)) {
            return Ok(None);
        }
        let rank = self.order[&root];
        if (nodes[&root].sinks.is_empty() && nodes[&root].outputs.is_empty())
            || leaves
                .iter()
                .any(|bit| self.order.get(bit).is_some_and(|&i| i >= rank))
        {
            return Ok(None);
        }
        let mut dirty = BTreeSet::from([(rank, root)]);
        let mut loads = BTreeMap::new();
        // Re-sum only changed nets in exactly the full graph's order. A delta
        // subtraction can round across a table boundary or a slack tie.
        for bit in leaves {
            let node = &nodes[&bit];

            let mut total = 0.;
            let mut edges = [0.; 2];
            for out in &node.outputs {
                let load = out.load_pf.unwrap_or_default();
                total += load;
                for e in &mut edges {
                    *e += load;
                }
            }
            let mut pins = Vec::new();
            for sink in &node.sinks {
                if sink.instance != next.id && Some(sink.instance) != removed {
                    pins.push((sink.instance, self.gates[&sink.instance].1, &sink.pin));
                }
            }
            for pin in &model.input_pins {
                if next.pins[pin] == bit {
                    pins.push((next.id, model, pin));
                }
            }
            pins.sort_by_key(|p| p.0);
            for (_, gate, pin) in pins {
                let timing = gate.timing.as_ref().unwrap();
                let cap = timing.capacitance_pf[pin];
                total += cap;
                let pair = timing
                    .edge_capacitance_pf
                    .get(pin)
                    .copied()
                    .unwrap_or([cap; 2]);
                for i in 0..2 {
                    edges[i] += pair[i];
                }
            }
            if !total.is_finite() || edges.iter().any(|x| !x.is_finite()) {
                return Ok(None);
            }
            if total != node.load_pf || edges != node.edge_load_pf {
                // Both setup margins and clock-to-Q can depend on physical load.
                // Never reuse the old launch or deadline across these changes.
                if !node.checks.is_empty() || matches!(node.driver, Driver::Launch { .. }) {
                    return Ok(None);
                }
                if matches!(node.driver, Driver::Input(_)) {
                    continue;
                }
                dirty.insert((self.order[&bit], bit));
                loads.insert(bit, (total, edges));
            }
        }
        // The root is always dirty. Its unchanged external fanout and the
        // private nature of the removed node allow reuse of the old sink lists.
        let mut changed = BTreeMap::new();
        while let Some((_, bit)) = dirty.pop_first() {
            let node = &nodes[&bit];
            let Driver::Logic { instance, .. } = node.driver else {
                return Ok(None);
            };
            let (inst, gate) = if bit == root {
                (next, model)
            } else {
                self.gates[&instance]
            };
            let pin = gate
                .output_pins
                .iter()
                .find(|p| inst.pins[&p.name] == bit)
                .unwrap();
            let (load, edges) = loads
                .get(&bit)
                .copied()
                .unwrap_or((node.load_pf, node.edge_load_pf));
            let mut slew = [None; 2];
            let mut times = Times::default();
            for arc in &gate.timing.as_ref().unwrap().arcs {
                if arc.pin != pin.name {
                    continue;
                }
                let from = inst.pins[&arc.related_pin];
                let input = changed
                    .get(&from)
                    .copied()
                    .unwrap_or_else(|| self.signal(from));
                let (delays, _) =
                    logic_delay(gate, arc, instance, input.slew, load, edges, &mut slew)?;
                times.propagate(0, input.arrivals, &delays)?;
            }
            let signal = Signal {
                slew,
                arrivals: times.arrivals,
            };
            if signal == self.signal(bit) {
                continue;
            }
            // Changes in reachability can alter the endpoint set.
            if times.arrival_ns.is_some() != self.base.rising[&bit].arrival_ns.is_some() {
                return Ok(None);
            }
            changed.insert(bit, signal);
            for sink in &node.sinks {
                if Some(sink.instance) == removed || sink.instance == next.id {
                    continue;
                }
                let (consumer, c) = self.gates[&sink.instance];
                // D is a capture endpoint. No combinational propagation through Q.
                if c.ff.is_some() {
                    continue;
                }
                for out in &c.output_pins {
                    let id = consumer.pins[&out.name];
                    if nodes[&id].sinks.is_empty() && nodes[&id].outputs.is_empty() {
                        continue;
                    }
                    // A multi-output gate may not depend on this particular input.
                    let Driver::Logic { fanin, .. } = &nodes[&id].driver else {
                        return Ok(None);
                    };
                    if fanin.iter().any(|a| a.from == bit) {
                        dirty.insert((self.order[&id], id));
                    }
                }
            }
        }
        let mut endpoints = self.base.endpoints.clone();
        for end in &mut endpoints {
            if let Some(value) = changed.get(&end.bit) {
                end.arrival_ns = value
                    .arrivals
                    .into_iter()
                    .flatten()
                    .reduce(f64::max)
                    .unwrap();
                end.slack_ns = finite(end.required_ns - end.arrival_ns)?;
            }
        }
        sort_endpoints(&mut endpoints);
        let mut area = 0.;
        for &(id, a) in &self.areas {
            if Some(id) != removed {
                area += if id == next.id { model.area } else { a };
            }
        }
        if !area.is_finite() {
            return Ok(None);
        }
        Ok(Some((area, endpoints)))
    }
}
