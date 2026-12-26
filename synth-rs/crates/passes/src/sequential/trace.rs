//! Bounded synchronous trace comparison. Inputs are stable across each edge.
use crate::equiv::{copy_logic, error, evaluate::settle, sat::Limits, Boundary, Verdict};
use ir::{
    BitBuilder, BitCellKind::*, BitError, BitId, BitNetlist, CellId, Direction::*, Edge, Polarity,
    ResetKind,
};
use std::collections::BTreeMap;
pub const DEFAULT_DEPTH: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TraceStart {
    /// Match arbitrary initial bits by DFF identity.
    Arbitrary,
    /// Start just after a common synchronous reset edge.
    Reset,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceWitness {
    /// Ascending DFF ID order for Arbitrary. Empty for Reset.
    pub initial: Vec<bool>,
    /// Input port order, LSB first, omitting the clock.
    pub frames: Vec<Vec<bool>>,
    pub first_difference: usize,
    pub after_edge: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TraceResult {
    EquivalentThrough { depth: usize, start: TraceStart },
    Different(TraceWitness),
}

type State = BTreeMap<BitId, BitId>;

pub(super) fn gate(
    b: &mut BitBuilder,
    kind: impl FnOnce(BitId) -> ir::BitCellKind,
) -> Result<BitId, BitError> {
    let y = b.add_bit("step", None)?;
    b.add_cell(kind(y), None)?;
    Ok(y)
}

pub(super) fn constant(b: &mut BitBuilder, v: bool) -> Result<BitId, BitError> {
    gate(b, |y| if v { Const1 { y } } else { Const0 { y } })
}

pub(super) fn outputs(net: &BitNetlist) -> impl Iterator<Item = BitId> + '_ {
    net.module
        .ports
        .iter()
        .filter(|p| p.direction == Output)
        .flat_map(|p| p.bits.iter().copied())
}

pub(super) fn next(b: &mut BitBuilder, net: &BitNetlist, w: &State) -> Result<State, BitError> {
    let mut state = State::new();
    for c in &net.module.cells {
        let Dff {
            q, d, en, reset, ..
        } = c.kind
        else {
            continue;
        };
        let mut data = w[&d];
        if let Some(e) = en {
            data = gate(b, |y| Mux2 {
                sel: w[&e],
                t: data,
                f: w[&q],
                y,
            })?;
        }
        if let Some(r) = reset {
            let value = constant(b, r.value)?;
            let (t, f) = if r.active == Polarity::High {
                (value, data)
            } else {
                (data, value)
            };
            data = gate(b, |y| Mux2 {
                sel: w[&r.rst],
                t,
                f,
                y,
            })?;
        }
        state.insert(q, data);
    }
    Ok(state)
}

pub(super) struct Machine<'a> {
    pub net: &'a BitNetlist,
    pub regs: BTreeMap<CellId, (BitId, bool)>,
    pub inputs: Vec<BitId>,
    pub clock: BitId,
    pub edge: Edge,
    pub reset: Option<(usize, Polarity)>,
}

impl<'a> Machine<'a> {
    pub fn new(net: &'a BitNetlist, start: TraceStart) -> Result<Self, BitError> {
        net.validate()?;
        let mut regs = BTreeMap::new();
        let ports: Vec<_> = net
            .module
            .ports
            .iter()
            .filter(|p| p.direction == Input)
            .flat_map(|p| p.bits.iter().copied())
            .collect();
        let mut event = None;
        let mut common = None;
        for c in &net.module.cells {
            let Dff {
                q,
                clk,
                clk_edge,
                reset,
                ..
            } = c.kind
            else {
                continue;
            };
            if event
                .replace((clk, clk_edge))
                .is_some_and(|old| old != (clk, clk_edge))
            {
                return Err(error("trace requires one shared clock edge"));
            }
            if reset.is_some_and(|r| r.kind == ResetKind::Async) {
                return Err(error("asynchronous reset requires event-aware checking"));
            }
            if start == TraceStart::Reset {
                let r =
                    reset.ok_or_else(|| error("reset start requires reset on every register"))?;
                let index = ports
                    .iter()
                    .position(|id| *id == r.rst)
                    .ok_or_else(|| error("reset start requires a direct reset port"))?;
                let key = (index, r.active);
                if common.replace(key).is_some_and(|old| old != key) {
                    return Err(error("no common reset event"));
                }
            }
            regs.insert(c.id, (q, reset.is_some_and(|r| r.value)));
        }
        let (clock, edge) = event.ok_or_else(|| error("trace requires registers"))?;
        if !net.clock_only_inputs().contains(&clock) {
            return Err(error("trace requires a dedicated clock input"));
        }
        let inputs = ports.into_iter().filter(|&i| i != clock).collect();
        Ok(Self {
            net,
            regs,
            inputs,
            clock,
            edge,
            reset: common,
        })
    }

    pub fn compatible(&self, other: &Self, start: TraceStart) -> Result<(), BitError> {
        let ports = |m: &Self| {
            m.net
                .module
                .ports
                .iter()
                .map(|p| {
                    (
                        p.name.clone(),
                        p.direction,
                        p.bits.len(),
                        p.bits.iter().position(|&id| id == m.clock),
                    )
                })
                .collect::<Vec<_>>()
        };
        if ports(self) != ports(other) || self.edge != other.edge || self.reset != other.reset {
            return Err(error("trace interface, clock or reset differs"));
        }
        if start == TraceStart::Arbitrary && self.regs.keys().ne(other.regs.keys()) {
            return Err(error("arbitrary start requires matched register IDs"));
        }
        Ok(())
    }

    pub fn frame(&self, b: &mut BitBuilder, state: &State, i: usize) -> Result<State, BitError> {
        let mut w = state.clone();
        let mut input = vec![];
        for &pin in &self.inputs {
            let v = b.add_bit("input", None)?;
            w.insert(pin, v);
            input.push(v);
        }
        if !input.is_empty() {
            b.add_port(format!("frame{i}"), Input, input);
        }
        copy_logic(b, self.net, "before", &mut w)?;
        Ok(w)
    }

    fn unroll(&self, depth: usize, start: TraceStart) -> Result<BitNetlist, BitError> {
        let mut b = BitBuilder::new("trace");
        let mut state = State::new();
        let mut initial = vec![];
        for &(q, value) in self.regs.values() {
            let id = if start == TraceStart::Reset {
                constant(&mut b, value)?
            } else {
                let id = b.add_bit("initial", None)?;
                initial.push(id);
                id
            };
            state.insert(q, id);
        }
        if !initial.is_empty() {
            b.add_port("initial", Input, initial);
        }
        for i in 0..depth {
            let mut w = self.frame(&mut b, &state, i)?;
            let mut sample: Vec<_> = outputs(self.net).map(|id| w[&id]).collect();
            state = next(&mut b, self.net, &w)?;
            w.extend(&state);
            copy_logic(&mut b, self.net, "after", &mut w)?;
            sample.extend(outputs(self.net).map(|id| w[&id]));
            b.add_port(format!("sample{i}"), Output, sample);
        }
        b.finish()
    }

    fn replay(&self, initial: &[bool], frames: &[Vec<bool>]) -> Result<Vec<Vec<bool>>, BitError> {
        let mut q: Vec<_> = if initial.is_empty() {
            self.regs.values().map(|r| r.1).collect()
        } else {
            initial.to_vec()
        };
        let pins: Vec<_> = self
            .inputs
            .iter()
            .copied()
            .chain(self.regs.values().map(|r| r.0))
            .chain([self.clock])
            .collect();
        let mut samples = vec![];
        for frame in frames {
            for after in [false, true] {
                let mut assignment = frame.clone();
                assignment.extend(&q);
                assignment.push(after == (self.edge == Edge::Posedge));
                let w = settle(self.net, pins.iter().copied(), &assignment)?;
                samples.push(outputs(self.net).map(|id| w[&id]).collect());
                if !after {
                    let mut update = BTreeMap::new();
                    for c in &self.net.module.cells {
                        if let Dff {
                            q, d, en, reset, ..
                        } = c.kind
                        {
                            let load = if en.is_some_and(|e| !w[&e]) {
                                w[&q]
                            } else {
                                w[&d]
                            };
                            update.insert(
                                c.id,
                                reset
                                    .filter(|r| w[&r.rst] == (r.active == Polarity::High))
                                    .map_or(load, |r| r.value),
                            );
                        }
                    }
                    q = update.into_values().collect();
                }
            }
        }
        Ok(samples)
    }
}

pub fn check_trace(
    a: &BitNetlist,
    b: &BitNetlist,
    start: TraceStart,
    depth: usize,
    limits: Limits,
) -> Result<TraceResult, BitError> {
    let left = Machine::new(a, start)?;
    let right = Machine::new(b, start)?;
    left.compatible(&right, start)?;
    if outputs(a).next().is_none() {
        return Err(error("trace requires an output"));
    }
    if depth == 0
        || depth > 256
        || (a.module.bits.len() + b.module.bits.len()).saturating_mul(depth) > 500_000
    {
        let mut e = error("trace depth must be 1..256 within the 500000 bit-frame budget");
        e.code = "E_LIMIT";
        return Err(e);
    }
    let x = left.unroll(depth, start)?;
    let y = right.unroll(depth, start)?;
    match Boundary::new(&x, &y)?.check(limits)?.verdict {
        Verdict::Equivalent => Ok(TraceResult::EquivalentThrough { depth, start }),
        Verdict::Different { assignment, .. } => {
            let n = if start == TraceStart::Arbitrary {
                left.regs.len()
            } else {
                0
            };
            let (initial, data) = assignment.split_at(n);
            let width = left.inputs.len();
            let frames: Vec<_> = (0..depth)
                .map(|i| data[i * width..(i + 1) * width].to_vec())
                .collect();
            let lhs = left.replay(initial, &frames)?;
            let rhs = right.replay(initial, &frames)?;
            let index = lhs
                .iter()
                .zip(rhs)
                .position(|(l, r)| *l != r)
                .ok_or_else(|| error("trace counterexample failed replay"))?;
            Ok(TraceResult::Different(TraceWitness {
                initial: initial.to_vec(),
                frames,
                first_difference: index / 2,
                after_edge: index % 2 == 1,
            }))
        }
    }
}
