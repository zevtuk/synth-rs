//! Pre-layout graph. Zero-delay wires collapse all pins on a net to one bit.
//! Combinational dependencies, clock launches and setup checks are separate.
use crate::{error, sdc, validate_mapped, ArcKind, Clock, TechLibrary, TimingConstraints};
use ir::{BitId, Direction, Edge, InstanceId, IrError, MappedNetlist};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub struct PortBit {
    pub port: String,
    pub index: usize,
    /// None means no input/output delay was supplied.
    pub delay_ns: Option<f64>,
    pub load_pf: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sink {
    pub instance: InstanceId,
    pub pin: String,
    pub capacitance_pf: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LogicArc {
    pub from: BitId,
    pub input_pin: String,
    pub delay_ns: f64,
    /// [output rise/fall][input rise/fall]. None denotes an impossible edge.
    pub delays: [[Option<f64>; 2]; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub enum Driver {
    Input(PortBit),
    /// Empty fanin denotes a constant output.
    Logic {
        instance: InstanceId,
        pin: String,
        fanin: Vec<LogicArc>,
    },
    Launch {
        instance: InstanceId,
        pin: String,
        edge: Edge,
        clock_to_q_ns: f64,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetupCheck {
    pub instance: InstanceId,
    pub pin: String,
    pub edge: Edge,
    pub setup_ns: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TimingNode {
    /// Total load for rising and falling transitions, respectively.
    pub edge_load_pf: [f64; 2],
    /// Worst output slew by polarity, independent of clock launch phase.
    pub slews_ns: [Option<f64>; 2],
    pub driver: Driver,
    pub sinks: Vec<Sink>,
    pub outputs: Vec<PortBit>,
    pub checks: Vec<SetupCheck>,
    pub load_pf: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TimingGraph {
    pub clock: Clock,
    pub clock_bit: BitId,
    pub nodes: BTreeMap<BitId, TimingNode>,
    /// Includes ties. Primary inputs and launch nodes are already sources.
    pub combinational_order: Vec<BitId>,
    pub area: f64,
}

#[derive(Default)]
struct Net {
    edge_load_pf: [f64; 2],
    slews_ns: [Option<f64>; 2],
    driver: Option<Driver>,
    sinks: Vec<Sink>,
    outputs: Vec<PortBit>,
    checks: Vec<SetupCheck>,
    load_pf: f64,
}

impl Net {
    fn add_load(&mut self, id: BitId, pf: f64, edges: [f64; 2]) -> Result<(), IrError> {
        self.load_pf += pf;
        for (load, cap) in self.edge_load_pf.iter_mut().zip(edges) {
            *load += cap;
        }
        if !self.load_pf.is_finite() || self.edge_load_pf.iter().any(|x| !x.is_finite()) {
            return Err(error(format!("load overflow at bit {}", id.0)));
        }
        Ok(())
    }
}

/// Validate and bind a fresh snapshot. No mapping or timing state is modified.
pub fn build_timing_graph(
    net: &MappedNetlist,
    lib: &TechLibrary,
    sdc: &TimingConstraints,
) -> Result<TimingGraph, IrError> {
    let stats = validate_mapped(net, lib)?;
    let clock_bit = sdc.validate(net)?;
    let mut wires = BTreeMap::<BitId, Net>::new();
    for port in &net.module.ports {
        let input = port.direction == Direction::Input;
        let delays = if input {
            &sdc.input_delays_ns
        } else {
            &sdc.output_delays_ns
        };
        for (index, &id) in port.bits.iter().enumerate() {
            let w = wires.entry(id).or_default();
            let bit = PortBit {
                port: port.name.clone(),
                index,
                delay_ns: delays.get(&port.name).copied(),
                load_pf: sdc.loads_pf.get(&port.name).copied(),
            };
            if input {
                w.slews_ns = [sdc.input_transitions_ns.get(&port.name).copied(); 2];
                w.driver = Some(Driver::Input(bit));
            } else {
                if id == clock_bit {
                    return Err(sdc::invalid("clock cannot drive a data output"));
                }
                let pf = bit.load_pf.unwrap_or(0.);
                w.add_load(id, pf, [pf; 2])?;
                w.outputs.push(bit);
            }
        }
    }

    // Accumulate each physical sink independently of logical support and arc count.
    let mut instances: Vec<_> = net.module.instances.iter().collect();
    instances.sort_by_key(|i| i.id);
    let mut timed = Vec::new();
    for inst in instances {
        let cell = lib.cell(&inst.cell).expect("validated instance");
        let model = cell
            .timing
            .as_ref()
            .ok_or_else(|| error(format!("cell {} has no timing model", cell.name)))?;
        let ck = cell.ff.as_ref().map(|f| &f.clock_pin);
        for pin in &cell.input_pins {
            let id = inst.pins[pin];
            if (Some(pin) == ck) != (id == clock_bit) {
                return Err(sdc::invalid(format!(
                    "instance {} pin {pin} conflicts with dedicated clock {}",
                    inst.id.0, sdc.clock.port
                )));
            }
            let w = wires.entry(id).or_default();
            let capacitance_pf = model.capacitance_pf[pin];
            w.add_load(
                id,
                capacitance_pf,
                model
                    .edge_capacitance_pf
                    .get(pin)
                    .copied()
                    .unwrap_or([capacitance_pf; 2]),
            )?;
            w.sinks.push(Sink {
                instance: inst.id,
                pin: pin.clone(),
                capacitance_pf,
            });
        }
        timed.push((inst, cell, model));
    }

    // Every downstream load is now known, including feedback and aliased ports.
    let mut pending = BTreeMap::new();
    for (inst, cell, model) in timed {
        let instance = inst.id;
        for out in &cell.output_pins {
            let pin = out.name.clone();
            let w = wires.entry(inst.pins[&pin]).or_default();
            w.driver = Some(Driver::Logic {
                instance,
                pin,
                fanin: vec![],
            });
        }
        for arc in &model.arcs {
            let pin = arc.pin.clone();
            let w = wires
                .get_mut(&inst.pins[&pin])
                .expect("validated arc target");
            match arc.kind {
                ArcKind::Combinational => {
                    pending
                        .entry(inst.pins[&pin])
                        .or_insert_with(Vec::new)
                        .push((inst.pins[&arc.related_pin], cell, arc));
                }
                ArcKind::ClockToQ(edge) => {
                    let delay = arc.max_ns(w.load_pf).map_err(|mut e| {
                        e.message = format!(
                            "instance {} {} {} to {}: {}",
                            instance.0, cell.name, arc.related_pin, pin, e.message
                        );
                        e
                    })?;
                    w.driver = Some(Driver::Launch {
                        instance,
                        pin,
                        edge,
                        clock_to_q_ns: delay,
                    })
                }
                ArcKind::Setup(edge) => w.checks.push(SetupCheck {
                    instance,
                    pin,
                    edge,
                    setup_ns: arc.max_ns(w.load_pf)?,
                }),
            }
        }
    }
    // Resolve cell delays only after all physical loads and upstream
    // transition times are known, independent of instance declaration order.
    for id in &stats.combinational_order {
        // A spare output on a multi-output gate has no path to time.
        // Keep all input pin loads and still time connected zero-load ports.
        if wires[id].sinks.is_empty() && wires[id].outputs.is_empty() {
            continue;
        }
        for (from, cell, arc) in pending.remove(id).unwrap_or_default() {
            let slews = wires[&from].slews_ns;
            let w = wires.get_mut(id).unwrap();
            let Some(Driver::Logic {
                instance, fanin, ..
            }) = &mut w.driver
            else {
                unreachable!()
            };
            let (delays, delay_ns) = logic_delay(
                cell,
                arc,
                *instance,
                slews,
                w.load_pf,
                w.edge_load_pf,
                &mut w.slews_ns,
            )?;
            fanin.push(LogicArc {
                from,
                input_pin: arc.related_pin.clone(),
                delay_ns,
                delays,
            });
        }
    }
    let nodes = wires
        .into_iter()
        .map(|(id, w)| {
            (
                id,
                TimingNode {
                    edge_load_pf: w.edge_load_pf,
                    slews_ns: w.slews_ns,
                    driver: w.driver.expect("validated driver"),
                    sinks: w.sinks,
                    outputs: w.outputs,
                    checks: w.checks,
                    load_pf: w.load_pf,
                },
            )
        })
        .collect();
    Ok(TimingGraph {
        clock: sdc.clock.clone(),
        clock_bit,
        nodes,
        combinational_order: stats.combinational_order,
        area: stats.area,
    })
}

pub(crate) type Delays = [[Option<f64>; 2]; 2];

pub(crate) fn logic_delay(
    cell: &crate::CellModel,
    arc: &crate::TimingArc,
    instance: InstanceId,
    slews: [Option<f64>; 2],
    load_pf: f64,
    edge_load_pf: [f64; 2],
    slews_ns: &mut [Option<f64>; 2],
) -> Result<(Delays, f64), IrError> {
    let mut delays = [[None; 2]; 2];
    let mut delay_ns = f64::NEG_INFINITY;
    if let Some(transitions) = &arc.transitions {
        let sense = cell.sense(arc);
        for (input, slew) in slews.into_iter().enumerate() {
            let slew = slew.ok_or_else(|| {
                error(format!(
                    "missing input transition at {}.{}",
                    cell.name, arc.related_pin
                ))
            })?;
            for output in 0..2 {
                if (sense == crate::Sense::Positive && input != output)
                    || (sense == crate::Sense::Negative && input == output)
                {
                    continue;
                }
                let delay = [&arc.rise, &arc.fall][output].at_slew(slew, edge_load_pf[output])?;
                delays[output][input] = Some(delay);
                delay_ns = delay_ns.max(delay);
                let next = transitions[output].at_slew(slew, edge_load_pf[output])?;
                slews_ns[output] = Some(slews_ns[output].unwrap_or(0.).max(next));
            }
        }
    } else {
        delay_ns = arc.max_ns(load_pf).map_err(|mut e| {
            e.message = format!(
                "instance {} {} {} to {}: {}",
                instance.0, cell.name, arc.related_pin, arc.pin, e.message
            );
            e
        })?;
        delays = [[Some(delay_ns); 2]; 2];
    }
    Ok((delays, delay_ns))
}
