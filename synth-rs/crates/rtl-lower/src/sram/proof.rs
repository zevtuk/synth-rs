//! One rising edge, one arbitrary watched row and one arbitrary bit lane.
//! The matcher requires the same whole address on every access, identical
//! packed widths and no cross-lane operations. Therefore "hit" is exactly
//! equality of the accessed and watched indices, with both cases possible.
use super::*;
use ir::{BitBuilder, BitCellKind as Gate, BitId, BitNetlist, Direction};
use passes::ProofStats;

/// Expressions shared by the bank model exporter and the SAT encoder.
/// Control expressions are scalar. Data expressions operate lane by lane.
#[derive(Clone, Copy)]
pub enum Expr {
    Req,
    We,
    Data,
    Mask,
    Word,
    Not(&'static Expr),
    And(&'static Expr, &'static Expr),
    Or(&'static Expr, &'static Expr),
}

#[derive(Clone, Copy)]
pub struct Model {
    pub store: Expr,
    pub load: Expr,
    pub value: Expr,
    pub read_value: Expr,
}

use self::Expr::*;
pub const MODEL: Model = Model {
    store: And(&Req, &We),
    load: And(&Req, &Not(&We)),
    value: Or(&And(&Data, &Mask), &And(&Word, &Not(&Mask))),
    read_value: Word,
};

struct Circuit {
    builder: BitBuilder,
    req: BitId,
    we: BitId,
    data: BitId,
    mask: BitId,
    hit: BitId,
    row: BitId,
    word: BitId,
    q: BitId,
}

fn gate(b: &mut BitBuilder, make: impl FnOnce(BitId) -> Gate) -> Result<BitId> {
    let y = b.add_bit("gate", None)?;
    b.add_cell(make(y), None)?;
    Ok(y)
}

impl Circuit {
    fn new(masked: bool) -> Result<Self> {
        let mut builder = BitBuilder::new("sram_step");
        let mut input = |name: &str| -> Result<BitId> {
            let id = builder.add_bit(name, None)?;
            builder.add_port(name, Direction::Input, vec![id]);
            Ok(id)
        };
        let req = input("request")?;
        let we = input("write")?;
        let data = input("data")?;
        let hit = input("hit")?;
        let row = input("watched_bit")?;
        let other = input("other_bit")?;
        let q = input("prior_q")?;
        let mask = if masked {
            input("mask")?
        } else {
            gate(&mut builder, |y| Gate::Const1 { y })?
        };
        let word = gate(&mut builder, |y| Gate::Mux2 {
            sel: hit,
            t: row,
            f: other,
            y,
        })?;
        Ok(Self {
            builder,
            req,
            we,
            data,
            mask,
            hit,
            row,
            word,
            q,
        })
    }

    fn mux(&mut self, sel: BitId, t: BitId, f: BitId) -> Result<BitId> {
        gate(&mut self.builder, |y| Gate::Mux2 { sel, t, f, y })
    }

    fn encode(&mut self, expr: Expr) -> Result<BitId> {
        match expr {
            Req => Ok(self.req),
            We => Ok(self.we),
            Data => Ok(self.data),
            Mask => Ok(self.mask),
            Word => Ok(self.word),
            Not(x) => {
                let a = self.encode(*x)?;
                gate(&mut self.builder, |y| Gate::Not { a, y })
            }
            And(x, z) | Or(x, z) => {
                let a = self.encode(*x)?;
                let b = self.encode(*z)?;
                gate(&mut self.builder, |y| match expr {
                    And(..) => Gate::And2 { a, b, y },
                    _ => Gate::Or2 { a, b, y },
                })
            }
        }
    }

    fn finish(mut self, row: BitId, q: BitId) -> Result<BitNetlist> {
        self.builder
            .add_port("next_watched_bit", Direction::Output, vec![row]);
        self.builder.add_port("next_q", Direction::Output, vec![q]);
        self.builder.finish()
    }

    // Independent source contract: nested request/write branches, with
    // conditional per-bit replacement rather than the RTL mask expression.
    fn reference(mut self, masked: bool) -> Result<BitNetlist> {
        let value = if masked {
            self.mux(self.mask, self.data, self.row)?
        } else {
            self.data
        };
        let addressed = self.mux(self.hit, value, self.row)?;
        let write = self.mux(self.we, addressed, self.row)?;
        let row = self.mux(self.req, write, self.row)?;
        let read = self.mux(self.we, self.q, self.word)?;
        let q = self.mux(self.req, read, self.q)?;
        self.finish(row, q)
    }

    fn implementation(mut self, model: Model) -> Result<BitNetlist> {
        let store = self.encode(model.store)?;
        let load = self.encode(model.load)?;
        let value = self.encode(model.value)?;
        let hit = self.hit;
        let enabled = gate(&mut self.builder, |y| Gate::And2 {
            a: store,
            b: hit,
            y,
        })?;
        let row = self.mux(enabled, value, self.row)?;
        let read_value = self.encode(model.read_value)?;
        let q = self.mux(load, read_value, self.q)?;
        self.finish(row, q)
    }
}

pub(super) fn prove(masked: bool, model: Model, limits: Limits) -> Result<ProofStats> {
    let reference = Circuit::new(masked)?.reference(masked)?;
    let implementation = Circuit::new(masked)?.implementation(model)?;
    passes::require_equivalent(&reference, &implementation, limits)
}

/// Source identities recorded before boundary construction. Whole-wire
/// copies rule out bit permutations, partial aliases and address truncation.
#[derive(Clone, Debug)]
pub(super) struct Binding {
    pub clock: Wire,
    pub request: Wire,
    pub write: Wire,
    pub address: Wire,
    pub data: Wire,
    pub mask: Option<Wire>,
    pub read: Wire,
}

pub(crate) fn check_bindings(net: &WordNetlist, banks: &[Sram]) -> Result<()> {
    if banks.is_empty() {
        return Ok(());
    }
    let m = &net.module;
    let drivers: Map<_, _> = m.cells.iter().map(|c| (c.kind.output(), &c.kind)).collect();
    let widths: Map<_, _> = m.signals.iter().map(|s| (s.id, s.width)).collect();
    let ports: Map<_, _> = m.ports.iter().map(|p| (&p.name, p)).collect();
    let copied = |id| match drivers.get(&id) {
        Some(C::Unary {
            op: UnaryOp::Copy,
            a,
            ..
        }) => Some(*a),
        _ => None,
    };
    for bank in banks {
        let b = &bank.binding;
        let fail = || {
            error(
                "E_EQUIV",
                &bank.span,
                "SRAM partition pins differ from the inferred source",
            )
        };
        let pin = |name: &String, dir, width| {
            ports
                .get(name)
                .filter(|p| p.direction == dir && widths[&p.signal] == width)
                .map(|p| p.signal)
                .ok_or_else(fail)
        };
        // Check the same positional pin list consumed by the exporter.
        let [request, write, address, data, mask, read] = bank.pins();
        if !bank.depth.is_power_of_two()
            || pin(&bank.clock, Direction::Input, 1)? != b.clock
            || copied(b.read) != Some(pin(read, Direction::Input, bank.width)?)
        {
            return Err(fail());
        }
        for (name, expected, width) in [
            (request, b.request, 1),
            (write, b.write, 1),
            (address, b.address, bank.depth.ilog2()),
            (data, b.data, bank.width),
        ] {
            if copied(pin(name, Direction::Output, width)?) != Some(expected) {
                return Err(fail());
            }
        }
        let mask = copied(pin(mask, Direction::Output, bank.width)?).ok_or_else(fail)?;
        let correct_mask = match b.mask {
            Some(id) => mask == id,
            None => {
                matches!(drivers.get(&mask),Some(C::Const{bits,..}) if bits.bytes().all(|v|v==b'1'))
            }
        };
        if !correct_mask {
            return Err(fail());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn faults_have_replayed_counterexamples() {
        for model in [
            Model { store: We, ..MODEL },
            Model { load: Req, ..MODEL },
            Model {
                read_value: Data,
                ..MODEL
            },
            Model {
                value: Data,
                ..MODEL
            },
            Model {
                value: Word,
                ..MODEL
            },
            Model {
                load: And(&Req, &We),
                ..MODEL
            },
        ] {
            let err = prove(true, model, Limits::default()).unwrap_err();
            assert_eq!(err.code, "E_EQUIV");
            assert!(err.message.contains("SAT counterexample"), "{err}");
        }
    }

    fn lower_fixture(src: &str) -> Hardware {
        let ast = sv_frontend::parse_file("bank.sv", src).unwrap();
        let rtl = elaborate::typed_rtl(&ast, "bank", &[("bank.sv", src)])
            .unwrap()
            .finish()
            .unwrap();
        lower(&rtl).unwrap()
    }

    const BANK: &str = include_str!("../../../cli/tests/fixtures/sram.sv");

    #[test]
    fn whole_wire_binding_checks_reject_valid_but_wrong_connections() {
        let hw = lower_fixture(BANK);
        let bank = &hw.srams[0];
        assert_eq!((bank.proof.sources, bank.proof.observables), (8, 2));
        let pin = |name: &str| {
            hw.net
                .module
                .ports
                .iter()
                .find(|p| p.name == name)
                .unwrap()
                .signal
        };
        for (dest, wrong) in [
            (pin(&bank.address), pin("alt")),
            (pin(&bank.data), pin("mask")),
            (pin(&bank.mask), pin("data")),
            (pin(&bank.request), pin("we")),
            (pin(&bank.write), pin("req")),
            (pin("q"), pin("data")),
        ] {
            let mut net = hw.net.clone();
            let cell = net
                .module
                .cells
                .iter_mut()
                .find(|c| c.kind.output() == dest)
                .unwrap();
            let C::Unary { a, .. } = &mut cell.kind else {
                panic!("expected whole wire")
            };
            *a = wrong;
            net.validate().unwrap();
            assert_eq!(check_bindings(&net, &hw.srams).unwrap_err().code, "E_EQUIV");
        }
        let mut banks = hw.srams.clone();
        banks[0].clock = "req".into();
        assert_eq!(check_bindings(&hw.net, &banks).unwrap_err().code, "E_EQUIV");
    }

    #[test]
    fn full_width_writes_require_a_proven_all_ones_mask() {
        let src = BANK
            .lines()
            .filter(|s| !s.contains("merged") || s.contains("<="))
            .collect::<Vec<_>>()
            .join("\n")
            .replace("<= merged", "<= data");
        let mut hw = lower_fixture(&src);
        assert_eq!(
            (hw.srams[0].proof.sources, hw.srams[0].proof.observables),
            (7, 2)
        );
        let mask = hw
            .net
            .module
            .cells
            .iter_mut()
            .find_map(|c| match &mut c.kind {
                C::Const { bits, .. } if bits.len() == 16 => Some(bits),
                _ => None,
            })
            .unwrap();
        mask.replace_range(7..8, "0");
        hw.net.validate().unwrap();
        assert_eq!(
            check_bindings(&hw.net, &hw.srams).unwrap_err().code,
            "E_EQUIV"
        );
    }
}
