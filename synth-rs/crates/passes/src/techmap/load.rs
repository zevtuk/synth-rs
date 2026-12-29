//! Legalize overloaded outputs before the first timing search. Walk from
//! sinks to sources so a larger replacement's input load is visible upstream.
use super::{cover::error, materialize::allocate};
use ir::{BitId, Direction, Instance, InstanceId, IrError, MappedNetlist};
use std::collections::BTreeMap;
use techlib::{CellModel, Delay, TechLibrary, TimingConstraints};

fn capacity(cell: &CellModel) -> [f64; 2] {
    let mut limit = [f64::INFINITY; 2];
    for arc in &cell.timing.as_ref().unwrap().arcs {
        for (i, delay) in [&arc.rise, &arc.fall].into_iter().enumerate() {
            for table in [Some(delay), arc.transitions.as_ref().map(|t| &t[i])]
                .into_iter()
                .flatten()
            {
                let max = match table {
                    Delay::Surface { load_pf, .. } => *load_pf.last().unwrap(),
                    Delay::Load(points) => points.last().unwrap().0,
                    Delay::Scalar(_) => continue,
                };
                limit[i] = limit[i].min(max);
            }
        }
    }
    limit
}

fn add_inputs(inst: &Instance, cell: &CellModel, loads: &mut BTreeMap<BitId, [f64; 2]>) {
    let model = cell.timing.as_ref().unwrap();
    for pin in &cell.input_pins {
        let caps = model
            .edge_capacitance_pf
            .get(pin)
            .copied()
            .unwrap_or([model.capacitance_pf[pin]; 2]);
        let sum = loads.entry(inst.pins[pin]).or_default();
        for i in 0..2 {
            sum[i] += caps[i];
        }
    }
}

pub(super) fn repair(
    net: &mut MappedNetlist,
    lib: &TechLibrary,
    sdc: &TimingConstraints,
) -> Result<usize, IrError> {
    let order = techlib::validate_mapped(net, lib)?.combinational_order;
    let mut loads = BTreeMap::new();
    for port in &net.module.ports {
        if port.direction == Direction::Output {
            for &id in &port.bits {
                let sum = loads.entry(id).or_insert([0.; 2]);
                for v in sum {
                    *v += sdc.loads_pf.get(&port.name).copied().unwrap_or_default();
                }
            }
        }
    }
    let mut drivers = BTreeMap::new();
    for (index, inst) in net.module.instances.iter().enumerate() {
        let cell = lib.cell(&inst.cell).unwrap();
        if cell.timing.is_none() {
            return Ok(0);
        }
        if cell.ff.is_some() || cell.output_pins.len() != 1 {
            add_inputs(inst, cell, &mut loads);
        } else {
            drivers.insert(inst.pins[&cell.output_pins[0].name], index);
        }
    }
    let mut changes = 0;
    for id in order.into_iter().rev() {
        let Some(&index) = drivers.get(&id) else {
            continue;
        };
        let inst = &net.module.instances[index];
        let mut cell = lib.cell(&inst.cell).unwrap();
        let load = loads.get(&id).copied().unwrap_or_default();
        let fits = |model: &CellModel| {
            let max = capacity(model);
            load[0] <= max[0] && load[1] <= max[1]
        };
        if !fits(cell) {
            let choices = lib.cells.iter().filter(|c| {
                c.ff.is_none() && c.timing.is_some() && c.output_pins.len() == 1 && fits(c)
            });
            let cheapest = |a: &&CellModel, b: &&CellModel| {
                a.area.total_cmp(&b.area).then(a.name.cmp(&b.name))
            };
            if let Some(next) = choices
                .clone()
                .filter(|c| c.input_pins == cell.input_pins && c.output_pins == cell.output_pins)
                .min_by(cheapest)
            {
                net.module.instances[index].cell = next.name.clone();
                cell = next;
            } else if let Some(buf) = choices
                .filter(|c| {
                    c.input_pins.len() == 1 && c.output_pins[0].function.as_deref() == Some("01")
                })
                .min_by(cheapest)
            {
                // Preserve every original sink and port alias on the buffer output.
                let wire = allocate(net)?;
                net.module.instances[index]
                    .pins
                    .insert(cell.output_pins[0].name.clone(), wire);
                let number = net
                    .module
                    .instances
                    .iter()
                    .map(|i| i.id.0)
                    .max()
                    .unwrap()
                    .checked_add(1)
                    .ok_or_else(|| error("instance IDs exhausted"))?;
                net.module.instances.push(Instance {
                    id: InstanceId(number),
                    cell: buf.name.clone(),
                    pins: BTreeMap::from([
                        (buf.input_pins[0].clone(), wire),
                        (buf.output_pins[0].name.clone(), id),
                    ]),
                    span: None,
                    origin: None,
                });
            } else {
                return Ok(0);
            }
            changes += 1;
        }
        add_inputs(&net.module.instances[index], cell, &mut loads);
    }
    Ok(changes)
}
