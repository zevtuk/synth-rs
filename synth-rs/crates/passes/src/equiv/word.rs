//! Independent symbolic word semantics for the lowering obligation (§8.1).
//! Only the correspondence to candidate bits comes from bitblast. Evaluate
//! whole vectors in dependency order without using any production lowerer.
use super::{error, sat::Limits, Boundary, Observable, Pair};
use crate::{stats, ProofStats};
use ir::{
    BinaryOp as B, BitBuilder,
    BitCellKind::{self, *},
    BitError, BitId, BitNetlist, BitReset, CellId, CellKind as C, CompareOp as P, Direction,
    ExtendKind, SignalId, UnaryOp as U, WordNetlist,
};
use std::collections::{BTreeMap, BTreeSet};

mod partition;

type Bus = Vec<BitId>;
type Values = BTreeMap<SignalId, Bus>;
type Result<T> = std::result::Result<T, BitError>;

#[cfg(test)]
fn verify(
    word: &WordNetlist,
    order: &[CellId],
    candidate: &BitNetlist,
    wires: &Values,
    limits: Limits,
) -> Result<ProofStats> {
    verify_adder(
        word,
        order,
        candidate,
        wires,
        limits,
        crate::Adder::Ripple,
        None,
    )
}

pub(crate) fn verify_adder(
    word: &WordNetlist,
    order: &[CellId],
    candidate: &BitNetlist,
    wires: &Values,
    limits: Limits,
    adder: crate::Adder,
    split: Option<BitId>,
) -> Result<ProofStats> {
    let (reference, values) = evaluate_adder(word, order, adder)?;
    let mut boundary = match_signals(word, &reference, values, candidate, wires)?;
    if let Some(bit) = split {
        boundary.split_source = Some(
            boundary
                .sources()
                .iter()
                .position(|p| p.implementation == bit)
                .ok_or_else(|| error("shared arithmetic selector is not a source"))?,
        );
    }
    // Equality uses dual reductions in the two independent encodings.
    // Match opposite phases for branching without changing the query.
    boundary.match_complements = word.module.cells.iter().any(|c| {
        matches!(
            c.kind,
            C::Compare {
                op: P::Eq | P::Ne,
                ..
            }
        )
    });
    // Full-width reference rows and shrinking production rows can obscure
    // multiplier matches. Try signature-guided decisions after structural
    // ones. Both use the same complete miter and the same CDCL budget.
    // Decoded control feeding an adder can also obscure carry matches.
    boundary.simulation_probes = (boundary.match_complements
        && word
            .module
            .cells
            .iter()
            .any(|c| matches!(c.kind, C::Binary { op: B::Add, .. })))
        || word
            .module
            .cells
            .iter()
            .any(|c| matches!(c.kind, C::Binary { op: B::Mul, .. }));
    // Even small compare/select cones can exhaust the full miter: the
    // reference uses borrow logic while lowering uses priority muxes.
    // Prove the comparator before its result controls downstream data.
    const PARTITION_BITS: usize = 65_536;
    if split.is_none()
        && word.module.memory.is_none()
        && (candidate.module.bits.len() >= PARTITION_BITS || ordering_controls_mux(word))
    {
        return partition::verify(word, order, boundary, limits);
    }
    stats::verify("bitblast", Ok(boundary), limits)
}

/// Walk selector cones only, stopping at inputs and register outputs.
/// The graph is validated. Removing a driver visits shared logic once.
fn ordering_controls_mux(word: &WordNetlist) -> bool {
    let ordered = |kind: &C| {
        matches!(
            kind,
            C::Compare {
                op: P::Lt | P::Le | P::Gt | P::Ge,
                ..
            }
        )
    };
    let cells = &word.module.cells;
    if !cells.iter().any(|c| ordered(&c.kind)) {
        return false;
    }
    let mut drivers = BTreeMap::new();
    let mut pending = Vec::new();
    for cell in cells {
        match cell.kind {
            C::Dff { .. } => continue,
            C::Mux { sel, .. } => pending.push(sel),
            _ => (),
        }
        drivers.insert(cell.kind.output(), &cell.kind);
    }
    while let Some(id) = pending.pop() {
        if let Some(kind) = drivers.remove(&id) {
            if ordered(kind) {
                return true;
            }
            pending.extend(kind.inputs());
        }
    }
    false
}

fn match_signals<'a>(
    word: &WordNetlist,
    reference: &'a BitNetlist,
    values: Values,
    candidate: &'a BitNetlist,
    wires: &Values,
) -> Result<Boundary<'a>> {
    if values.len() != word.module.signals.len() || wires.len() != values.len() {
        return Err(error("incomplete word signal correspondence"));
    }
    let mut unused: BTreeSet<_> = candidate.module.bits.iter().map(|bit| bit.id).collect();
    let mut q_map = BTreeMap::new();
    let mut registers = BTreeSet::new();
    for cell in &word.module.cells {
        if let C::Dff { q, .. } = cell.kind {
            registers.insert(q);
        }
    }
    let mut signals = Vec::new();
    for (id, bus) in values {
        let actual = wires
            .get(&id)
            .filter(|bits| bits.len() == bus.len())
            .ok_or_else(|| error(format!("missing or incomplete mapping for {id:?}")))?;
        for (i, (reference, &implementation)) in bus.into_iter().zip(actual).enumerate() {
            if !unused.remove(&implementation) {
                return Err(error(format!("missing or reused bit for {id:?}[{i}]")));
            }
            if registers.contains(&id) {
                q_map.insert(reference, implementation);
            }
            signals.push(Pair {
                label: Observable::Signal(id, i),
                reference,
                implementation,
            });
        }
    }
    let mut pair = Boundary::matched(reference, candidate, Some(&q_map)).map_err(|mut e| {
        e.message = format!("bitblast verification: {}", e.message);
        e
    })?;
    pair.observables.extend(signals);
    Ok(pair)
}

#[cfg(test)]
fn evaluate(word: &WordNetlist, order: &[CellId]) -> Result<(BitNetlist, Values)> {
    evaluate_adder(word, order, crate::Adder::Ripple)
}

fn evaluate_adder(
    word: &WordNetlist,
    order: &[CellId],
    adder: crate::Adder,
) -> Result<(BitNetlist, Values)> {
    let m = &word.module;
    let mut b = Symbols::new(&m.name)?;
    let mut values = Values::new();
    let cells: BTreeMap<_, _> = m.cells.iter().map(|c| (c.id, &c.kind)).collect();
    let signals: BTreeMap<_, _> = m.signals.iter().map(|s| (s.id, s)).collect();
    // Seed only external inputs and state. All other vectors are expressions.
    let inputs = m
        .ports
        .iter()
        .filter(|p| p.direction == Direction::Input)
        .map(|p| p.signal);
    let registers = cells.values().filter_map(|c| {
        if let C::Dff { q, .. } = c {
            Some(*q)
        } else {
            None
        }
    });
    for id in inputs.chain(registers) {
        let bits = (0..signals[&id].width)
            .map(|i| b.net.add_bit(format!("{}[{i}]", id.0), None))
            .collect::<Result<Bus>>()?;
        values.insert(id, bits);
    }
    for id in order {
        let cell = cells[id];
        let y = cell.output();
        let width = signals[&y].width as usize;
        let get = |s: SignalId| values[&s].as_slice();
        let expr = match *cell {
            C::Const { ref bits, .. } => bits
                .bytes()
                .rev()
                .map(|bit| if bit == b'1' { b.one } else { b.zero })
                .collect(),
            C::Unary { op, a, .. } => b.unary(op, get(a))?,
            C::Binary {
                op: op @ (B::Add | B::Sub),
                a,
                b: r,
                ..
            } if adder != crate::Adder::Ripple && width >= 4 => b.interval_sum(
                get(a),
                get(r),
                op == B::Sub,
                if adder == crate::Adder::Hybrid { 4 } else { 2 },
            )?,
            C::Binary { op, a, b: r, .. } => b.binary(op, get(a), get(r))?,
            C::Compare { op, a, b: r, .. } => {
                vec![b.compare(op, get(a), get(r), signals[&a].signed)?]
            }
            C::Mux { sel, t, f, .. } => b.select(get(sel)[0], get(t), get(f))?,
            C::Slice { a, lsb, .. } => get(a)[lsb as usize..][..width].to_vec(),
            C::Concat { ref parts, .. } => parts
                .iter()
                .rev()
                .flat_map(|&s| get(s).iter().copied())
                .collect(),
            C::Extend { a, kind, .. } => {
                let mut bits = get(a).to_vec();
                let fill = if kind == ExtendKind::Sign {
                    *bits.last().unwrap()
                } else {
                    b.zero
                };
                bits.resize(width, fill);
                bits
            }
            C::Dff { .. } => unreachable!("validated combinational order"),
        };
        values.insert(y, expr);
    }
    for p in &m.ports {
        b.net
            .add_port(&p.name, p.direction, values[&p.signal].clone());
    }
    // For memories, derive D/enable from the contract, independently of
    // the word mux tree and write decoding being checked.
    let mut memory = BTreeMap::new();
    if let Some(mem) = &m.memory {
        let ra = &values[&mem.read_address];
        let wa = &values[&mem.write_address];
        let we = values[&mem.write_enable][0];
        let mut read = vec![b.zero; values[&mem.read_data].len()];
        for (index, q) in mem.entries.iter().enumerate() {
            let addr: Vec<_> = (0..ra.len())
                .map(|j| if index & (1 << j) != 0 { b.one } else { b.zero })
                .collect();
            let hit = b.compare(P::Eq, wa, &addr, false)?;
            let enable = b.gate(|y| And2 { a: we, b: hit, y })?;
            memory.insert(*q, (values[&mem.write_data].clone(), Some(enable)));
            let selected = b.compare(P::Eq, ra, &addr, false)?;
            read = b.select(selected, &values[q], &read)?;
        }
        memory.insert(mem.read_data, (read, None));
    }
    for cell in cells.values() {
        let C::Dff {
            q,
            d,
            clk,
            clk_edge,
            en,
            reset,
        } = *cell
        else {
            continue;
        };
        let pin = |s: SignalId| values[&s][0];
        let (data, enable) = match memory.get(q) {
            Some((bus, write)) => (bus, *write),
            None => (&values[d], en.map(pin)),
        };
        let mut digits = reset.as_ref().map(|r| r.value.bytes().rev());
        for (i, &bit) in values[q].iter().enumerate() {
            let reset = reset.as_ref().map(|r| BitReset {
                kind: r.kind,
                active: r.active,
                rst: pin(r.rst),
                value: digits.as_mut().unwrap().next() == Some(b'1'),
            });
            b.net.add_cell(
                Dff {
                    q: bit,
                    d: data[i],
                    clk: pin(*clk),
                    clk_edge: *clk_edge,
                    en: enable,
                    reset,
                },
                None,
            )?;
        }
    }
    Ok((b.net.finish()?, values))
}

struct Symbols {
    net: BitBuilder,
    zero: BitId,
    one: BitId,
}

impl Symbols {
    fn new(name: &str) -> Result<Self> {
        let mut net = BitBuilder::new(name);
        let zero = net.add_bit("zero", None)?;
        let one = net.add_bit("one", None)?;
        net.add_cell(Const0 { y: zero }, None)?;
        net.add_cell(Const1 { y: one }, None)?;
        Ok(Self { net, zero, one })
    }

    fn gate(&mut self, make: impl FnOnce(BitId) -> BitCellKind) -> Result<BitId> {
        let y = self.net.add_bit("expr", None)?;
        self.net.add_cell(make(y), None)?;
        Ok(y)
    }

    fn select(&mut self, sel: BitId, t: &[BitId], f: &[BitId]) -> Result<Bus> {
        t.iter()
            .zip(f)
            .map(|(&t, &f)| self.gate(|y| Mux2 { sel, t, f, y }))
            .collect()
    }

    fn unary(&mut self, op: U, x: &[BitId]) -> Result<Bus> {
        match op {
            U::Copy => Ok(x.to_vec()),
            U::Not => x.iter().map(|&a| self.gate(|y| Not { a, y })).collect(),
            U::Neg => self.sub(&vec![self.zero; x.len()], x),
            _ => {
                let a = self.reduce(op, x)?;
                let bit = if matches!(op, U::LogicalNot | U::RedNand | U::RedNor | U::RedXnor) {
                    self.gate(|y| Not { a, y })?
                } else {
                    a
                };
                Ok(vec![bit])
            }
        }
    }

    // Recursion is logarithmic in vector width.
    fn reduce(&mut self, op: U, x: &[BitId]) -> Result<BitId> {
        if x.len() == 1 {
            return Ok(x[0]);
        }
        let (left, right) = x.split_at(x.len().next_power_of_two() / 2);
        let a = self.reduce(op, left)?;
        let b = self.reduce(op, right)?;
        self.gate(|y| match op {
            U::RedAnd | U::RedNand => And2 { a, b, y },
            U::RedOr | U::RedNor | U::LogicalNot => Or2 { a, b, y },
            U::RedXor | U::RedXnor => Xor2 { a, b, y },
            _ => unreachable!(),
        })
    }

    fn binary(&mut self, op: B, x: &[BitId], z: &[BitId]) -> Result<Bus> {
        match op {
            B::Add => self.add(x, z, self.zero),
            B::Sub => self.sub(x, z),
            B::Mul => {
                // Sum full-width shifted partial products modulo 2^W.
                // No early output commits or shrinking accumulator.
                let mut product = vec![self.zero; x.len()];
                for (i, &b) in z.iter().enumerate() {
                    let mut row = vec![self.zero; i];
                    for &a in &x[..x.len() - i] {
                        row.push(self.gate(|y| And2 { a, b, y })?);
                    }
                    product = self.add(&product, &row, self.zero)?;
                }
                Ok(product)
            }
            B::Shl | B::ShrLogical | B::ShrArith => self.shift(op, x, z),
            _ => x
                .iter()
                .zip(z)
                .map(|(&a, &b)| {
                    self.gate(|y| match op {
                        B::And => And2 { a, b, y },
                        B::Or => Or2 { a, b, y },
                        B::Xor => Xor2 { a, b, y },
                        B::Xnor => Xnor2 { a, b, y },
                        _ => unreachable!(),
                    })
                })
                .collect(),
        }
    }

    // Evaluate carries from aligned intervals ending at each bit. An interval
    // maps c to g | (p & c). The stack holds a partition of the low bits,
    // independent of the recursive distribution in the production lowerer.
    fn interval_sum(&mut self, x: &[BitId], z: &[BitId], sub: bool, block: usize) -> Result<Bus> {
        let mut stack = Vec::new();
        let mut carries = vec![if sub { self.one } else { self.zero }];
        let mut sum = Vec::new();
        for (i, (&a, &rhs)) in x.iter().zip(z).enumerate() {
            let b = if sub {
                self.gate(|y| Not { a: rhs, y })?
            } else {
                rhs
            };
            let mut p = self.gate(|y| Xor2 { a, b, y })?;
            sum.push(self.gate(|y| Xor2 {
                a: p,
                b: carries[i],
                y,
            })?);
            if i + 1 == x.len() {
                break;
            }
            let mut g = if sub && i == 0 {
                // Majority(a,b,1) fixes the first carry for all intervals starting at zero.
                self.gate(|y| Or2 { a, b, y })?
            } else {
                self.gate(|y| And2 { a, b, y })?
            };
            let single = (g, p);
            let mut size = 1;
            // Merge the previous adjacent interval on every completed block,
            // then on each completed power-of-two multiple of that block.
            while let Some(&(len, generate, propagate)) = stack.last() {
                if !(size < block && len < block || size >= block && size == len) {
                    break;
                }
                stack.pop();
                let pass = self.gate(|y| And2 {
                    a: p,
                    b: generate,
                    y,
                })?;
                g = self.gate(|y| Or2 { a: g, b: pass, y })?;
                p = self.gate(|y| And2 {
                    a: p,
                    b: propagate,
                    y,
                })?;
                size += len;
            }
            stack.push((size, g, p));
            if size < block {
                (g, p) = single;
                size = 1;
            }
            if size == i + 1 {
                carries.push(g);
                continue;
            }
            let pass = self.gate(|y| And2 {
                a: p,
                b: carries[i + 1 - size],
                y,
            })?;
            carries.push(self.gate(|y| Or2 { a: g, b: pass, y })?);
        }
        Ok(sum)
    }

    fn sub(&mut self, x: &[BitId], z: &[BitId]) -> Result<Bus> {
        let complement = self.unary(U::Not, z)?;
        self.add(x, &complement, self.one)
    }

    fn add(&mut self, x: &[BitId], z: &[BitId], mut carry: BitId) -> Result<Bus> {
        let mut sum = Vec::with_capacity(x.len());
        for (&a, &b) in x.iter().zip(z) {
            let parity = self.gate(|y| Xor2 { a, b, y })?;
            sum.push(self.gate(|y| Xor2 {
                a: carry,
                b: parity,
                y,
            })?);
            if sum.len() < x.len() {
                let both = self.gate(|y| And2 { a, b, y })?;
                let pass = self.gate(|y| And2 {
                    a: carry,
                    b: parity,
                    y,
                })?;
                carry = self.gate(|y| Or2 {
                    a: both,
                    b: pass,
                    y,
                })?;
            }
        }
        Ok(sum)
    }

    fn shift(&mut self, op: B, x: &[BitId], amount: &[BitId]) -> Result<Bus> {
        let w = x.len();
        let fill = if op == B::ShrArith {
            x[w - 1]
        } else {
            self.zero
        };
        let mut bits = x.to_vec();
        let mut distance = 1;
        for (k, &sel) in amount.iter().enumerate() {
            if distance >= w {
                let any = self.reduce(U::RedOr, &amount[k..])?;
                return self.select(any, &vec![fill; w], &bits);
            }
            let mut shifted = vec![fill; w];
            if op == B::Shl {
                shifted[distance..].copy_from_slice(&bits[..w - distance]);
            } else {
                shifted[..w - distance].copy_from_slice(&bits[distance..]);
            }
            bits = self.select(sel, &shifted, &bits)?;
            distance = distance.saturating_mul(2);
        }
        Ok(bits)
    }

    fn compare(&mut self, op: P, x: &[BitId], z: &[BitId], signed: bool) -> Result<BitId> {
        if matches!(op, P::Eq | P::Ne) {
            let equal = self.binary(B::Xnor, x, z)?;
            let a = self.reduce(U::RedAnd, &equal)?;
            return if op == P::Eq {
                Ok(a)
            } else {
                self.gate(|y| Not { a, y })
            };
        }
        // An unsigned borrow indicates strict less-than. Reverse the
        // operands for greater-than and reverse sign-bit ordering.
        let (left, right) = if matches!(op, P::Gt | P::Le) {
            (z, x)
        } else {
            (x, z)
        };
        let mut borrow = self.zero;
        for (i, (&a, &b)) in left.iter().zip(right).enumerate() {
            let (a, b) = if signed && i + 1 == x.len() {
                (b, a)
            } else {
                (a, b)
            };
            let same = self.gate(|y| Xnor2 { a, b, y })?;
            borrow = self.gate(|y| Mux2 {
                sel: same,
                t: borrow,
                f: b,
                y,
            })?;
        }
        if matches!(op, P::Ge | P::Le) {
            self.gate(|y| Not { a: borrow, y })
        } else {
            Ok(borrow)
        }
    }
}

#[cfg(test)]
mod tag_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use ir::{Direction::*, Edge, WordBuilder};

    #[test]
    fn partition_ordering_only_in_combinational_selector_cones() {
        for (select, expected) in [
            ("a > b", true),
            ("v & (a >= b)", true),
            ("~(a < b)", true),
            ("a <= b", true),
            ("a == b", false),
            ("v", false),
        ] {
            // The unrelated comparison on z must not trigger partitioning.
            let src = format!(
                "module m(input [3:0] a,b, input v, output [3:0] y, output z);
                assign y = ({select}) ? a : b; assign z = a < b; endmodule"
            );
            let word = elaborate::elaborate(&sv_frontend::parse(&src).unwrap()).unwrap();
            let (_, stats) = crate::bitblast(&word).unwrap();
            assert_eq!(stats.proof_stats.partitions > 0, expected, "{select}");
        }
        let src = "module m(input clk, input [3:0] a,b, output [3:0] y);
            reg q; always @(posedge clk) q <= a < b; assign y = q ? a : b; endmodule";
        let word = elaborate::elaborate(&sv_frontend::parse(src).unwrap()).unwrap();
        assert!(!ordering_controls_mux(&word));
    }

    #[test]
    fn compare_select_preserves_limits_and_replays_a_mutation() {
        let src = "module m(input [3:0] a,b, input v, output [3:0] y);
            wire pick; assign pick = v & (a > b); assign y = pick ? a : b; endmodule";
        let word = elaborate::elaborate(&sv_frontend::parse(src).unwrap()).unwrap();
        let order = word.validate().unwrap();
        let (mut bits, wires) = crate::BitLowerPass::default().candidate_for_test(&word);
        let stats = verify(&word, &order, &bits, &wires, Limits::default()).unwrap();
        assert_eq!(stats.partitions, order.len());
        let limits = Limits {
            max_learned_literals: stats.search.learned_literals - 1,
            ..Limits::default()
        };
        let err = verify(&word, &order, &bits, &wires, limits).unwrap_err();
        assert_eq!(err.code, "E_LIMIT");
        assert!(err.message.contains("SAT unknown"));
        let last_mux = bits
            .module
            .cells
            .iter_mut()
            .rev()
            .find_map(|cell| match &mut cell.kind {
                Mux2 { t, f, .. } => Some((t, f)),
                _ => None,
            })
            .unwrap();
        std::mem::swap(last_mux.0, last_mux.1);
        let err = verify(&word, &order, &bits, &wires, Limits::default()).unwrap_err();
        assert_eq!(err.code, "E_EQUIV");
        assert!(err.message.contains("SAT counterexample") && err.message.contains("Output("));
    }

    #[test]
    fn overlapping_parity_reductions_prove_with_default_budget() {
        let src = "module m(input [63:0] a, output [63:0] y);
            for (genvar i = 0; i < 64; i++) assign y[i] = ^a[63:i];
            endmodule";
        let word = elaborate::elaborate(&sv_frontend::parse(src).unwrap()).unwrap();
        let (_, stats) = crate::bitblast(&word).unwrap();
        assert_eq!(stats.proof_stats.limits, Limits::default());
        assert_eq!(stats.proof_stats.sources, 64);
        assert_eq!(
            stats.proof_stats.observables,
            64 + word
                .module
                .signals
                .iter()
                .map(|s| s.width as usize)
                .sum::<usize>()
        );
    }

    #[test]
    fn parity_probes_respect_limits_and_replay_a_phase_fault() {
        let src = "module m(input [8:0] a, output [8:0] y);
            for (genvar i = 0; i < 9; i++) assign y[i] = ^~a[8:i];
            endmodule";
        let word = elaborate::elaborate(&sv_frontend::parse(src).unwrap()).unwrap();
        let order = word.validate().unwrap();
        let (mut bits, wires) = crate::BitLowerPass::default().candidate_for_test(&word);
        verify(&word, &order, &bits, &wires, Limits::default()).unwrap();
        let tiny = Limits {
            max_decisions: 1,
            ..Limits::default()
        };
        assert_eq!(
            verify(&word, &order, &bits, &wires, tiny).unwrap_err().code,
            "E_LIMIT"
        );
        let gate = bits
            .module
            .cells
            .iter_mut()
            .find(|c| matches!(c.kind, Xor2 { .. }))
            .unwrap();
        if let Xor2 { a, b, y } = gate.kind {
            gate.kind = Xnor2 { a, b, y };
        }
        let err = verify(&word, &order, &bits, &wires, Limits::default()).unwrap_err();
        assert_eq!(err.code, "E_EQUIV");
        assert!(err.message.contains("SAT counterexample") && err.message.contains("Output("));
    }

    #[test]
    fn multiplier_probes_preserve_hidden_obligations_and_limits() {
        let src = "module m(input signed [3:0] x,y, output z);
            wire [7:0] product; assign product=x*y; assign z=product[0]; endmodule";
        let word = elaborate::elaborate(&sv_frontend::parse(src).unwrap()).unwrap();
        let order = word.validate().unwrap();
        let pass = crate::BitLowerPass::default();
        let (bits, mut wires) = pass.candidate_for_test(&word);
        let stats = verify(&word, &order, &bits, &wires, Limits::default()).unwrap();
        assert_eq!(
            stats.observables,
            1 + wires.values().map(Vec::len).sum::<usize>()
        );
        let err = verify(
            &word,
            &order,
            &bits,
            &wires,
            Limits {
                max_decisions: 1,
                ..Limits::default()
            },
        )
        .unwrap_err();
        assert_eq!(err.code, "E_LIMIT");

        // Leave the circuit and its only observable port untouched.
        let product = word
            .module
            .signals
            .iter()
            .find(|s| s.name == "product")
            .unwrap();
        wires.get_mut(&product.id).unwrap().swap(5, 6);
        let err = verify(&word, &order, &bits, &wires, Limits::default()).unwrap_err();
        assert_eq!(err.code, "E_EQUIV");
        assert!(err.message.contains("SAT counterexample") && err.message.contains("Signal("));
        assert!(!err.message.contains("Output("));
    }

    #[test]
    #[ignore = "wide multiplier SAT regression"]
    fn signed_wide_product_proves_under_default_limits() {
        let src = "module m(input signed [15:0] x,y, output [23:0] z);
            assign z=x*y; endmodule";
        let word = elaborate::elaborate(&sv_frontend::parse(src).unwrap()).unwrap();
        let (_, stats) = crate::bitblast(&word).unwrap();
        assert_eq!(stats.proof_stats.limits, Limits::default());
        assert_eq!(stats.proof_stats.sources, 32);
        assert_eq!(
            stats.proof_stats.observables,
            24 + word
                .module
                .signals
                .iter()
                .map(|s| s.width as usize)
                .sum::<usize>()
        );
    }

    #[test]
    fn hidden_signal_and_state_faults_block_lowering() {
        let mut b = WordBuilder::new("test");
        let [clk, a, q, dead] =
            ["clk", "a", "q", "dead"].map(|s| b.add_signal(s, 1, false, None).unwrap());
        b.add_port("clk", Input, clk, None);
        b.add_port("a", Input, a, None);
        b.add_port("q", Output, q, None);
        b.add_cell(
            C::Unary {
                op: U::Not,
                a,
                y: dead,
            },
            None,
        )
        .unwrap();
        b.add_cell(
            C::Dff {
                clk,
                clk_edge: Edge::Posedge,
                d: a,
                q,
                reset: None,
                en: None,
            },
            None,
        )
        .unwrap();
        let word = b.finish().unwrap();
        let order = word.validate().unwrap();
        let (bits, _) = crate::bitblast(&word).unwrap();
        let wires: Values = [clk, a, q, dead]
            .into_iter()
            .zip(&bits.module.bits)
            .map(|(s, b)| (s, vec![b.id]))
            .collect();
        let check =
            |net: &BitNetlist, map: &Values| verify(&word, &order, net, map, Limits::default());
        assert_eq!(check(&bits, &wires).unwrap().observables, 6);
        let mut bad = wires.clone();
        bad.insert(dead, wires[&a].clone());
        assert!(check(&bits, &bad).is_err());
        let mut faulty = bits.clone();
        let mut tested = 0;
        for (index, cell) in bits.module.cells.iter().enumerate() {
            let (kind, label) = match cell.kind {
                Not { a, y } => (Buf { a, y }, "Signal("),
                Dff {
                    clk,
                    clk_edge,
                    q,
                    reset,
                    en,
                    ..
                } => (
                    Dff {
                        clk,
                        clk_edge,
                        d: q,
                        q,
                        reset,
                        en,
                    },
                    "Data(",
                ),
                _ => continue,
            };
            faulty.module.cells[index].kind = kind;
            let e = check(&faulty, &wires).unwrap_err();
            assert_eq!(e.code, "E_EQUIV");
            assert!(e.message.contains(label), "{e}");
            faulty.module.cells[index].kind = cell.kind;
            tested += 1;
        }
        assert_eq!(tested, 2);
    }
}
