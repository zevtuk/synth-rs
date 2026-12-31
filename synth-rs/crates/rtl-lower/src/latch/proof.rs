//! Two settled samples, arbitrary matching initial Q, no delay model.
//! D is unconstrained at each sample. The whole-word copy checks and
//! scalar control let one arbitrary bit stand for every packed lane.
use super::*;
use ir::{BitBuilder, BitCellKind as Gate, BitId, BitNetlist, Direction};

/// Scalar expressions consumed by the SAT encoder and the Verilog exporter.
#[derive(Clone, Copy)]
pub enum LatchExpr {
    Control,
    Q,
    Not(&'static LatchExpr),
    And(&'static LatchExpr, &'static LatchExpr),
}

use LatchExpr::*;
pub const CLOCK_GATE: LatchExpr = And(&Control, &Q);

pub fn latch_enable(active: Polarity) -> LatchExpr {
    match active {
        Polarity::High => Control,
        Polarity::Low => Not(&Control),
    }
}

impl Lower<'_> {
    // Evaluate the original guard at both input levels independently of
    // the polarity normalization in process::guard. Accepted extensions
    // preserve 0 and 1; comparisons may have the constant on either side.
    pub(super) fn truth(&self, id: ExprId, ctrl: Wire) -> Result<[bool; 2]> {
        let s = self.d.span(self.d.expr(id)?.span)?;
        let fail = || error("E_EQUIV", s, "cannot establish latch guard truth table");
        let (mut input, table) = match self.d.expr(id)?.kind {
            X::Read(_) => (id, [false, true]),
            X::Unary(UnaryOp::LogicalNot | UnaryOp::Not, a) => (a, [true, false]),
            X::Compare(op @ (CompareOp::Eq | CompareOp::Ne), a, b) => {
                let (input, c) = match (&self.d.expr(a)?.kind, &self.d.expr(b)?.kind) {
                    (X::Bits(c), _) => (b, *c),
                    (_, X::Bits(c)) => (a, *c),
                    _ => return Err(fail()),
                };
                let bits = self.d.constant(c)?.bits().trim_start_matches('0');
                let table = ["", "1"].map(|value| (bits == value) == (op == CompareOp::Eq));
                (input, table)
            }
            _ => return Err(fail()),
        };
        while let X::Convert(
            Step {
                op: Conversion::ZeroExtend | Conversion::Reinterpret,
                ..
            },
            base,
        ) = self.d.expr(input)?.kind
        {
            input = base;
        }
        if self.control(input)? != Some(ctrl) {
            return Err(fail());
        }
        Ok(table)
    }
}

struct Circuit(BitBuilder);

impl Circuit {
    fn input(&mut self, name: &str) -> Result<BitId> {
        let id = self.0.add_bit(name, None)?;
        self.0.add_port(name, Direction::Input, vec![id]);
        Ok(id)
    }
    fn gate(&mut self, make: impl FnOnce(BitId) -> Gate) -> Result<BitId> {
        let y = self.0.add_bit("gate", None)?;
        self.0.add_cell(make(y), None)?;
        Ok(y)
    }
    fn not(&mut self, a: BitId) -> Result<BitId> {
        self.gate(|y| Gate::Not { a, y })
    }
    fn and(&mut self, a: BitId, b: BitId) -> Result<BitId> {
        self.gate(|y| Gate::And2 { a, b, y })
    }
    fn mux(&mut self, sel: BitId, t: BitId, f: BitId) -> Result<BitId> {
        self.gate(|y| Gate::Mux2 { sel, t, f, y })
    }
    fn expr(&mut self, e: LatchExpr, c: BitId, q: BitId) -> Result<BitId> {
        match e {
            Control => Ok(c),
            Q => Ok(q),
            Not(x) => {
                let a = self.expr(*x, c, q)?;
                self.not(a)
            }
            And(x, y) => {
                let a = self.expr(*x, c, q)?;
                let b = self.expr(*y, c, q)?;
                self.and(a, b)
            }
        }
    }
    fn update(&mut self, enable: LatchExpr, c: BitId, d: BitId, prior: BitId) -> Result<BitId> {
        let open = self.expr(enable, c, prior)?;
        let closed = self.not(open)?;
        let follow = self.and(open, d)?;
        let hold = self.and(closed, prior)?;
        self.gate(|y| Gate::Or2 {
            a: follow,
            b: hold,
            y,
        })
    }
    fn output(&mut self, name: &str, bit: BitId) {
        self.0.add_port(name, Direction::Output, vec![bit]);
    }
}

// The source uses its guard truth table and the edge contract. The
// implementation detects actual edges from adjacent gate output levels.
enum Side {
    Source([bool; 2]),
    Export(LatchExpr),
}

fn circuit(side: Side, gate: Option<LatchExpr>) -> Result<BitNetlist> {
    let mut b = Circuit(BitBuilder::new("latch_step"));
    let prior = b.input("prior_q")?;
    let c0 = b.input("control_before")?;
    let d0 = b.input("data_before")?;
    let c1 = b.input("control_after")?;
    let d1 = b.input("data_after")?;
    let (q0, q1) = match side {
        Side::Source(table) => {
            let [low, high] = table.map(|v| {
                b.gate(|y| {
                    if v {
                        Gate::Const1 { y }
                    } else {
                        Gate::Const0 { y }
                    }
                })
            });
            let (low, high) = (low?, high?);
            let open0 = b.mux(c0, high, low)?;
            let open1 = b.mux(c1, high, low)?;
            let q0 = b.mux(open0, d0, prior)?;
            (q0, b.mux(open1, d1, q0)?)
        }
        Side::Export(enable) => {
            let q0 = b.update(enable, c0, d0, prior)?;
            (q0, b.update(enable, c1, d1, q0)?)
        }
    };
    b.output("q_before", q0);
    b.output("q_after", q1);
    if let Some(expr) = gate {
        let (g0, g1, rise, fall) = match side {
            Side::Source(_) => {
                // A rising pulse is qualified by the last transparent D.
                // A falling pulse requires a previously enabled high phase.
                let low0 = b.not(c0)?;
                let low1 = b.not(c1)?;
                let rising = b.and(low0, c1)?;
                let falling = b.and(c0, low1)?;
                (
                    b.and(c0, prior)?,
                    b.and(c1, q0)?,
                    b.and(rising, d0)?,
                    b.and(falling, prior)?,
                )
            }
            Side::Export(_) => {
                let g0 = b.expr(expr, c0, q0)?;
                let g1 = b.expr(expr, c1, q1)?;
                let off0 = b.not(g0)?;
                let off1 = b.not(g1)?;
                (g0, g1, b.and(off0, g1)?, b.and(g0, off1)?)
            }
        };
        b.output("gate_before", g0);
        b.output("gate_after", g1);
        b.output("rising_edge", rise);
        b.output("falling_edge", fall);
    }
    b.0.finish()
}

pub(super) fn prove(
    table: [bool; 2],
    enable: LatchExpr,
    gate: Option<LatchExpr>,
    limits: Limits,
) -> Result<passes::ProofStats> {
    let reference = circuit(Side::Source(table), gate)?;
    let implementation = circuit(Side::Export(enable), gate)?;
    passes::require_equivalent(&reference, &implementation, limits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faulty_phase_and_gate_models_replay_counterexamples() {
        for (enable, gate) in [
            (Control, None),
            (Not(&Control), Some(Control)),
            (Not(&Control), Some(Q)),
            (Not(&Control), Some(And(&Control, &Not(&Q)))),
            (Control, Some(CLOCK_GATE)),
        ] {
            let err = prove([true, false], enable, gate, Limits::default()).unwrap_err();
            assert_eq!(err.code, "E_EQUIV");
            assert!(err.message.contains("SAT counterexample"), "{err}");
        }
    }

    #[test]
    fn bypassing_the_latch_breaks_a_high_phase() {
        // Replace the held Q feeding both gate samples with live D.
        let source = circuit(Side::Source([true, false]), Some(CLOCK_GATE)).unwrap();
        let mut bypass = circuit(Side::Export(Not(&Control)), Some(CLOCK_GATE)).unwrap();
        let pin = |name: &str| {
            source
                .module
                .ports
                .iter()
                .find(|p| p.name == name)
                .unwrap()
                .bits[0]
        };
        // Source and implementation share input IDs, but internal IDs differ.
        for suffix in ["before", "after"] {
            let output = bypass
                .module
                .ports
                .iter()
                .find(|p| p.name == format!("gate_{suffix}"))
                .unwrap()
                .bits[0];
            let cell = bypass
                .module
                .cells
                .iter_mut()
                .find(|cell| cell.kind.output() == output)
                .unwrap();
            let Gate::And2 { b, .. } = &mut cell.kind else {
                panic!("expected gate AND")
            };
            *b = pin(&format!("data_{suffix}"));
        }
        let err = passes::require_equivalent(&source, &bypass, Limits::default()).unwrap_err();
        assert!(err.message.contains("SAT counterexample"), "{err}");
        let pair = passes::equiv::Boundary::new(&source, &bypass).unwrap();
        for prior in [false, true] {
            let result = pair.evaluate(&[prior, true, prior, true, !prior]).unwrap();
            assert!(matches!(result, passes::equiv::Sample::Different(_)));
        }
    }
}
