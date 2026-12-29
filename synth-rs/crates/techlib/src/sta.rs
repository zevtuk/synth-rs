//! Single-clock pre-layout maximum-delay analysis. Times are relative to
//! the launch edge. Distinct launch phases never compete for a single arrival.
use crate::{
    build_timing_graph,
    graph::{Driver, PortBit},
    Clock, Edge, TechLibrary, TimingConstraints, TimingGraph,
};
use ir::{BitId, IrError, MappedNetlist};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Times {
    pub arrival_ns: Option<f64>,
    pub required_ns: Option<f64>,
    pub slack_ns: Option<f64>,
    /// Fanin index and input polarity for each output polarity.
    predecessor: [Option<(usize, usize)>; 2],
    arrivals: [Option<f64>; 2],
    deadlines: [Option<f64>; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Endpoint {
    pub label: String,
    pub bit: BitId,
    pub launch: Edge,
    pub capture: Edge,
    pub arrival_ns: f64,
    pub required_ns: f64,
    pub slack_ns: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PathStep {
    pub bit: BitId,
    pub label: String,
    pub delay_ns: f64,
    pub arrival_ns: f64,
    pub load_pf: f64,
    pub slew_ns: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TimingReport {
    pub graph: TimingGraph,
    pub rising: BTreeMap<BitId, Times>,
    pub falling: BTreeMap<BitId, Times>,
    /// One worst arrival per endpoint and launch phase, tightest slack first.
    pub endpoints: Vec<Endpoint>,
    pub unconstrained: BTreeSet<String>,
    pub constant_endpoints: BTreeSet<String>,
}

fn finite(v: f64) -> Result<f64, IrError> {
    if v.is_finite() {
        Ok(v)
    } else {
        Err(IrError {
            code: "E_TIMING",
            layer: "sta",
            message: "timing arithmetic overflow".into(),
            span: None,
            notes: vec![],
        })
    }
}

fn label(p: &PortBit) -> String {
    format!("{}[{}]", p.port, p.index)
}

fn window(c: &Clock, launch: Edge, capture: Edge) -> f64 {
    let [rise, fall] = c.waveform_ns;
    if launch == capture || (rise == 0. && fall == c.period_ns) {
        c.period_ns
    } else if launch == Edge::Posedge {
        fall - rise
    } else {
        (c.period_ns - fall) + rise
    }
}

mod incremental;
pub use incremental::LocalTrials;

impl Times {
    fn propagate(
        &mut self,
        index: usize,
        arrivals: [Option<f64>; 2],
        delays: &crate::graph::Delays,
    ) -> Result<(), IrError> {
        for (input, arrival) in arrivals.into_iter().enumerate() {
            let Some(a) = arrival else { continue };
            for (output, delays) in delays.iter().enumerate() {
                let Some(delay) = delays[input] else { continue };
                let candidate = finite(a + delay)?;
                if self.arrivals[output].is_none_or(|old| candidate > old) {
                    self.arrivals[output] = Some(candidate);
                    self.predecessor[output] = Some((index, input));
                }
            }
        }
        self.arrival_ns = self.arrivals[self.worst_edge()];
        Ok(())
    }

    fn worst_edge(&self) -> usize {
        usize::from(self.arrivals[1] > self.arrivals[0])
    }
    fn constrain_edge(&mut self, edge: usize, deadline: f64) {
        self.deadlines[edge] = Some(self.deadlines[edge].map_or(deadline, |old| old.min(deadline)));
    }
    fn constrain(&mut self, deadline: f64) {
        self.constrain_edge(0, deadline);
        self.constrain_edge(1, deadline);
        self.required_ns = Some(self.required_ns.map_or(deadline, |old| old.min(deadline)));
    }
}

impl TimingReport {
    pub fn worst_slack_ns(&self) -> Option<f64> {
        self.endpoints.first().map(|p| p.slack_ns)
    }

    pub fn status(&self) -> &'static str {
        if self.worst_slack_ns().is_some_and(|v| v < 0.) {
            "VIOLATED"
        } else if !self.unconstrained.is_empty() || self.endpoints.is_empty() {
            "INCOMPLETE"
        } else {
            "MET"
        }
    }

    /// Reconstruct on demand to avoid copying shared cones into every endpoint.
    pub fn path(&self, index: usize) -> Option<Vec<PathStep>> {
        let p = self.endpoints.get(index)?;
        let times = if p.launch == Edge::Posedge {
            &self.rising
        } else {
            &self.falling
        };
        let mut id = p.bit;
        let mut edge = times[&id].worst_edge();
        let mut path = vec![];
        loop {
            let node = &self.graph.nodes[&id];
            let t = &times[&id];
            let arrival_ns = t.arrivals[edge]?;
            let load_pf = if node.slews_ns[edge].is_some() {
                node.edge_load_pf[edge]
            } else {
                node.load_pf
            };
            let slew_ns = node.slews_ns[edge];
            let (name, delay_ns, previous) = match &node.driver {
                Driver::Input(port) => (label(port), arrival_ns, None),
                Driver::Launch { instance, pin, .. } => {
                    (format!("_u{}.{pin}", instance.0), arrival_ns, None)
                }
                Driver::Logic {
                    instance,
                    pin,
                    fanin,
                } => {
                    let (index, input) = t.predecessor[edge]?;
                    let arc = &fanin[index];
                    let delay = arc.delays[edge][input]?;
                    edge = input;
                    (
                        format!(
                            "_u{}.{} -> _u{}.{pin}",
                            instance.0, arc.input_pin, instance.0
                        ),
                        delay,
                        Some(arc.from),
                    )
                }
            };
            path.push(PathStep {
                bit: id,
                label: name,
                delay_ns,
                arrival_ns,
                load_pf,
                slew_ns,
            });
            let Some(prev) = previous else { break };
            id = prev;
        }
        path.reverse();
        Some(path)
    }
}

/// Rebuild the graph from a validated mapping on every analysis.
pub fn analyze_timing(
    net: &MappedNetlist,
    lib: &TechLibrary,
    sdc: &TimingConstraints,
) -> Result<TimingReport, IrError> {
    let graph = build_timing_graph(net, lib, sdc)?;
    let mut endpoints = vec![];
    let mut unconstrained = BTreeSet::new();
    let mut constant_endpoints = BTreeSet::new();
    let mut missing = BTreeMap::new();
    let mut rising = BTreeMap::new();
    let mut falling = BTreeMap::new();
    for (&id, node) in &graph.nodes {
        let mut r = Times::default();
        let mut f = Times::default();
        match &node.driver {
            Driver::Input(port) if id != graph.clock_bit => {
                r.arrival_ns = port.delay_ns;
                if port.delay_ns.is_none() {
                    missing.insert(id, label(port));
                }
            }
            Driver::Launch {
                edge,
                clock_to_q_ns,
                ..
            } => {
                let t = if *edge == Edge::Posedge {
                    &mut r
                } else {
                    &mut f
                };
                t.arrival_ns = Some(*clock_to_q_ns);
            }
            _ => {}
        }
        r.arrivals = [r.arrival_ns; 2];
        f.arrivals = [f.arrival_ns; 2];
        rising.insert(id, r);
        falling.insert(id, f);
    }
    for id in &graph.combinational_order {
        let Driver::Logic { fanin, .. } = &graph.nodes[id].driver else {
            unreachable!()
        };
        for (index, arc) in fanin.iter().enumerate() {
            // Retain one missing source even when another fanin has valid timing.
            if let Some(port) = missing.get(&arc.from).cloned() {
                missing.entry(*id).or_insert(port);
            }
            for times in [&mut rising, &mut falling] {
                let arrivals = times[&arc.from].arrivals;
                let t = times.get_mut(id).unwrap();
                t.propagate(index, arrivals, &arc.delays)?;
            }
        }
    }
    for (&id, node) in &graph.nodes {
        let checks = node.checks.iter().map(|c| {
            (
                format!("_u{}.{}", c.instance.0, c.pin),
                c.edge,
                Some(c.setup_ns),
            )
        });
        let outputs = node
            .outputs
            .iter()
            .map(|p| (label(p), Edge::Posedge, p.delay_ns));
        for (name, capture, margin) in checks.chain(outputs) {
            if let Some(input) = missing.get(&id) {
                unconstrained.insert(format!("{name} missing input delay from {input}"));
            } else if rising[&id].arrival_ns.is_none() && falling[&id].arrival_ns.is_none() {
                constant_endpoints.insert(name);
                continue;
            }
            let Some(margin) = margin else {
                unconstrained.insert(format!("{name} missing output delay"));
                continue;
            };
            for (launch, times) in [(Edge::Posedge, &mut rising), (Edge::Negedge, &mut falling)] {
                let t = times.get_mut(&id).unwrap();
                let required_ns = finite(window(&graph.clock, launch, capture) - margin)?;
                t.constrain(required_ns);
                if let Some(arrival_ns) = t.arrival_ns {
                    endpoints.push(Endpoint {
                        bit: id,
                        label: name.clone(),
                        launch,
                        capture,
                        arrival_ns,
                        required_ns,
                        slack_ns: finite(required_ns - arrival_ns)?,
                    });
                }
            }
        }
    }
    for times in [&mut rising, &mut falling] {
        for id in graph.combinational_order.iter().rev() {
            let deadlines = times[id].deadlines;
            let Driver::Logic { fanin, .. } = &graph.nodes[id].driver else {
                unreachable!()
            };
            for arc in fanin {
                for (output, deadline) in deadlines.into_iter().enumerate() {
                    let Some(deadline) = deadline else { continue };
                    for (input, delay) in arc.delays[output].iter().enumerate() {
                        if let Some(delay) = delay {
                            times
                                .get_mut(&arc.from)
                                .unwrap()
                                .constrain_edge(input, finite(deadline - delay)?);
                        }
                    }
                }
            }
        }
        for t in times.values_mut() {
            t.required_ns = t.deadlines.into_iter().flatten().reduce(f64::min);
            for (arrival, deadline) in t.arrivals.into_iter().zip(t.deadlines) {
                if let (Some(a), Some(r)) = (arrival, deadline) {
                    let slack = finite(r - a)?;
                    t.slack_ns = Some(t.slack_ns.map_or(slack, |old| old.min(slack)));
                }
            }
        }
    }
    sort_endpoints(&mut endpoints);
    Ok(TimingReport {
        graph,
        rising,
        falling,
        endpoints,
        unconstrained,
        constant_endpoints,
    })
}

fn sort_endpoints(endpoints: &mut [Endpoint]) {
    endpoints.sort_by(|a, b| {
        a.slack_ns
            .total_cmp(&b.slack_ns)
            .then(a.label.cmp(&b.label))
    });
}
