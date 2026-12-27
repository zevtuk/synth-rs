//! Relational induction for removing source initializers. The two copies
//! receive the same inputs, but power up independently, even on reset bits.
use super::trace::{constant, gate, next, outputs, Machine, TraceStart};
use crate::{
    equiv::{copy_logic, error, sat::Limits, Boundary, Verdict},
    BitLowerPass,
};
use ir::{
    BitBuilder, BitCellKind::*, BitError, BitId, BitNetlist, CellKind, Direction, Edge, Polarity,
    ResetKind, WordNetlist,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
pub struct ResetProof {
    pub clock: String,
    pub reset: String,
    pub active: Polarity,
    /// When this reset-to-zero register is zero, unreset Qs may differ.
    /// None means the relation equates every state bit.
    pub guard: Option<String>,
    pub attempts: usize,
}

fn invalid(reason: &str) -> BitError {
    BitError {
        code: "E_RESET",
        ..error(reason)
    }
}

#[derive(Clone, Copy, Debug)]
enum Goal {
    Base,
    Step,
    Observe,
    AfterReset,
}

type State = BTreeMap<BitId, BitId>;

struct Pair<'a> {
    machine: Machine<'a>,
    reset: BitId,
    active: bool,
    unreset: BTreeSet<BitId>,
}

impl Pair<'_> {
    // Generate a combinational circuit for one side. Both circuits have
    // identical free input lists (including both sets of initial Qs).
    fn side(&self, right: bool, guard: &[BitId], goal: Goal) -> Result<BitNetlist, BitError> {
        let mut b = BitBuilder::new("reset");
        let m = &self.machine;
        let mut free = Vec::new();
        let mut pins = State::new();
        for &id in &m.inputs {
            let x = if id == self.reset && matches!(goal, Goal::Base | Goal::AfterReset) {
                constant(&mut b, self.active)?
            } else {
                let pin = b.add_bit("input", None)?;
                free.push(pin);
                pin
            };
            pins.insert(id, x);
        }
        let arbitrary = matches!(goal, Goal::Base | Goal::AfterReset);
        let mut other = State::new();
        for &(q, _) in m.regs.values() {
            let x = b.add_bit("left", None)?;
            free.push(x);
            pins.insert(q, x);
            if arbitrary || (!guard.is_empty() && self.unreset.contains(&q)) {
                let y = b.add_bit("right", None)?;
                free.push(y);
                other.insert(q, y);
            }
        }
        b.add_port("sources", Direction::Input, free);
        if right {
            if arbitrary {
                pins.extend(other);
            } else if !guard.is_empty() {
                // Related state pairs: a shared nonzero guard forces
                // equality, otherwise all payload pairs are possible.
                let sel = any(&mut b, guard, &pins)?;
                for (q, f) in other {
                    let t = pins[&q];
                    pins.insert(q, gate(&mut b, |y| Mux2 { sel, t, f, y })?);
                }
            }
        }
        copy_logic(&mut b, m.net, "logic", &mut pins)?;
        let result = match goal {
            Goal::Observe => outputs(m.net).map(|id| pins[&id]).collect(),
            Goal::AfterReset => {
                let state = next(&mut b, m.net, &pins)?;
                let settled = m.frame(&mut b, &state, 1)?;
                outputs(m.net).map(|id| settled[&id]).collect()
            }
            Goal::Base | Goal::Step => {
                let mut state = next(&mut b, m.net, &pins)?;
                // Equality of this canonical projection is exactly R.
                // The guard bits themselves are always compared.
                if !guard.is_empty() {
                    let a = any(&mut b, guard, &state)?;
                    for q in &self.unreset {
                        let payload = state[q];
                        state.insert(*q, gate(&mut b, |y| And2 { a, b: payload, y })?);
                    }
                }
                state.into_values().collect()
            }
        };
        b.add_port("compare", Direction::Output, result);
        b.finish()
    }

    fn check(
        &self,
        guard: &[BitId],
        goal: Goal,
        limits: Limits,
    ) -> Result<Option<String>, BitError> {
        let left = self.side(false, guard, goal)?;
        let right = self.side(true, guard, goal)?;
        let mut boundary = Boundary::new(&left, &right)?;
        boundary.simulation_probes = true;
        match boundary.check(limits)?.verdict {
            Verdict::Equivalent => Ok(None),
            Verdict::Different {
                assignment,
                differences,
            } => {
                let bits: String = assignment
                    .into_iter()
                    .map(|v| if v { '1' } else { '0' })
                    .collect();
                Ok(Some(format!(
                    "{goal:?} replayed counterexample {:?}, sources={bits}",
                    differences[0]
                )))
            }
        }
    }
}

fn any(b: &mut BitBuilder, guard: &[BitId], state: &State) -> Result<BitId, BitError> {
    let mut value = state[&guard[0]];
    for id in &guard[1..] {
        value = gate(b, |y| Or2 {
            a: value,
            b: state[id],
            y,
        })?;
    }
    Ok(value)
}

/// Sufficient relations only. Never infer equivalence from a bounded trace
/// or continue after a solver error. All guards are chosen by structure.
pub fn prove_reset(
    net: &WordNetlist,
    port: &str,
    active: Polarity,
    limits: Limits,
) -> Result<ResetProof, BitError> {
    net.validate()?;
    let module = &net.module;
    let signals: BTreeMap<_, _> = module.signals.iter().map(|s| (s.id, s)).collect();
    let reset = module
        .ports
        .iter()
        .find(|p| p.name == port && p.direction == Direction::Input)
        .map(|p| p.signal)
        .filter(|id| signals[id].width == 1 && !signals[id].signed)
        .ok_or_else(|| invalid("expected a direct unsigned one-bit reset input"))?;
    let mut controls = Vec::new();
    let mut clock = None;
    let mut matched = false;
    for c in &module.cells {
        if let CellKind::Dff {
            clk,
            clk_edge,
            reset: ref ctrl,
            q,
            ..
        } = c.kind
        {
            if clk_edge != Edge::Posedge || clock.replace(clk).is_some_and(|old| old != clk) {
                return Err(invalid("qualification requires one rising-edge clock"));
            }
            if let Some(r) = ctrl {
                if r.kind != ResetKind::Sync {
                    return Err(invalid("asynchronous state cannot be qualified"));
                }
                if r.rst == reset && r.active == active {
                    matched = true;
                    if r.value.bytes().all(|b| b == b'0') {
                        controls.push(q);
                    }
                }
            }
        }
    }
    let clk = clock.ok_or_else(|| invalid("missing clocked state"))?;
    if !matched || reset == clk {
        return Err(invalid(
            "reset port or polarity does not match a synchronous reset",
        ));
    }
    let clock = module
        .ports
        .iter()
        .find(|p| p.signal == clk && p.direction == Direction::Input)
        .ok_or_else(|| invalid("clock must be a direct input"))?;
    let (bits, _, wires) = BitLowerPass::default().run_with_wires(net, limits)?;
    let machine = Machine::new(&bits, TraceStart::Arbitrary).map_err(|e| invalid(&e.message))?;
    if outputs(&bits).next().is_none() {
        return Err(invalid("qualification requires observable outputs"));
    }
    let pin = wires[&reset][0];
    let unreset = bits
        .module
        .cells
        .iter()
        .filter_map(|c| match c.kind {
            Dff { q, reset, .. } if !reset.is_some_and(|r| r.rst == pin && r.active == active) => {
                Some(q)
            }
            _ => None,
        })
        .collect();
    let pair = Pair {
        machine,
        reset: pin,
        active: active == Polarity::High,
        unreset,
    };
    controls.sort_by_key(|id| (signals[id].width, *id));
    if pair.unreset.is_empty() {
        controls.clear();
    }
    let mut failure = String::new();
    for (i, control) in std::iter::once(None)
        .chain(controls.into_iter().map(Some))
        .enumerate()
    {
        let guard = control.map_or(&[][..], |id| wires[&id].as_slice());
        let mut proved = true;
        for goal in [Goal::Base, Goal::Observe, Goal::Step] {
            if let Some(witness) = pair.check(guard, goal, limits)? {
                failure = witness;
                proved = false;
                break;
            }
        }
        if proved {
            return Ok(ResetProof {
                clock: clock.name.clone(),
                reset: port.to_owned(),
                active,
                guard: control.map(|id| signals[&id].name.clone()),
                attempts: i + 1,
            });
        }
    }
    if let Some(witness) = pair.check(&[], Goal::AfterReset, limits)? {
        return Err(error(format!("post-reset output mismatch: {witness}")));
    }
    Err(error(format!(
        "no inductive reset relation proved; last candidate: {failure}"
    )))
}
