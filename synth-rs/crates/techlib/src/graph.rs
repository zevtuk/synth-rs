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
    driver: Option<Driver>,
    sinks: Vec<Sink>,
    outputs: Vec<PortBit>,
    checks: Vec<SetupCheck>,
    load_pf: f64,
}

impl Net {
    fn add_load(&mut self, id: BitId, pf: f64) -> Result<(), IrError> {
        self.load_pf += pf;
        if !self.load_pf.is_finite() {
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
                w.driver = Some(Driver::Input(bit));
            } else {
                if id == clock_bit {
                    return Err(sdc::invalid("clock cannot drive a data output"));
                }
                w.add_load(id, bit.load_pf.unwrap_or(0.))?;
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
            w.add_load(id, capacitance_pf)?;
            w.sinks.push(Sink {
                instance: inst.id,
                pin: pin.clone(),
                capacitance_pf,
            });
        }
        timed.push((inst, cell, model));
    }

    // Every downstream load is now known, including feedback and aliased ports.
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
            let delay = arc.max_ns(w.load_pf).map_err(|mut e| {
                e.message = format!(
                    "instance {} {} {} to {}: {}",
                    instance.0, cell.name, arc.related_pin, pin, e.message
                );
                e
            })?;
            match arc.kind {
                ArcKind::Combinational => {
                    let Some(Driver::Logic { fanin, .. }) = &mut w.driver else {
                        unreachable!("validated logic output")
                    };
                    fanin.push(LogicArc {
                        from: inst.pins[&arc.related_pin],
                        input_pin: arc.related_pin.clone(),
                        delay_ns: delay,
                    });
                }
                ArcKind::ClockToQ(edge) => {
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
                    setup_ns: delay,
                }),
            }
        }
    }
    let nodes = wires
        .into_iter()
        .map(|(id, w)| {
            (
                id,
                TimingNode {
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
