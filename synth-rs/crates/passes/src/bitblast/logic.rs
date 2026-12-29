use super::{Gates, Wires};
use ir::{BinaryOp as B, BitCellKind::*, BitError, BitId, CellKind as C, ExtendKind, UnaryOp as U};
use ir::{Signal, SignalId};
use std::collections::BTreeMap;

impl Gates<'_> {
    pub(super) fn lower(
        &mut self,
        w: &Wires,
        signals: &BTreeMap<SignalId, &Signal>,
    ) -> Result<(), BitError> {
        let cell = self.cell;
        let out = &w[&cell.kind.output()];
        match cell.kind {
            C::Const { ref bits, .. } => {
                for (&y, bit) in out.iter().zip(bits.bytes().rev()) {
                    self.emit(if bit == b'1' {
                        Const1 { y }
                    } else {
                        Const0 { y }
                    })?;
                }
            }
            C::Unary { op, a, .. } => match op {
                U::Copy | U::Not => {
                    for (&a, &y) in w[&a].iter().zip(out) {
                        self.emit(if op == U::Copy {
                            Buf { a, y }
                        } else {
                            Not { a, y }
                        })?;
                    }
                }
                U::Neg => self.negate(&w[&a], out)?,
                _ => self.reduce(op, &w[&a], out[0])?,
            },
            C::Compare { op, a, b, .. } => {
                self.compare(op, &w[&a], &w[&b], signals[&a].signed, out[0])?
            }
            C::Dff { .. } => self.register(w)?,
            C::Binary { op, a, b, .. } => {
                let (left, right) = (&w[&a], &w[&b]);
                match op {
                    B::Add | B::Sub if self.adder != super::Adder::Ripple && out.len() >= 4 => {
                        use super::arithmetic::Operation;
                        self.prefix_add(
                            left,
                            right,
                            out,
                            if op == B::Sub {
                                Operation::Subtract
                            } else {
                                Operation::Add
                            },
                        )?
                    }
                    B::Add | B::Sub => self.add(left, right, out, op == B::Sub)?,
                    B::Mul => self.multiply(left, right, out)?,
                    B::Shl | B::ShrLogical | B::ShrArith => self.shift(op, left, right, out)?,
                    _ => {
                        for ((&a, &b), &y) in left.iter().zip(right).zip(out) {
                            self.emit(match op {
                                B::And => And2 { a, b, y },
                                B::Or => Or2 { a, b, y },
                                B::Xor => Xor2 { a, b, y },
                                B::Xnor => Xnor2 { a, b, y },
                                _ => unreachable!("non-bitwise operation handled above"),
                            })?;
                        }
                    }
                }
            }
            C::Mux { sel, t, f, .. } => {
                for ((&t, &f), &y) in w[&t].iter().zip(&w[&f]).zip(out) {
                    self.emit(Mux2 {
                        sel: w[&sel][0],
                        t,
                        f,
                        y,
                    })?;
                }
            }
            C::Slice { a, lsb, .. } => {
                for (&a, &y) in w[&a][lsb as usize..].iter().zip(out) {
                    self.emit(Buf { a, y })?;
                }
            }
            C::Concat { ref parts, .. } => {
                let inputs = parts.iter().rev().flat_map(|part| &w[part]);
                for (&a, &y) in inputs.zip(out) {
                    self.emit(Buf { a, y })?;
                }
            }
            C::Extend { a, kind, .. } => {
                let input = &w[&a];
                for (i, &y) in out.iter().enumerate() {
                    self.emit(match input.get(i) {
                        Some(&a) => Buf { a, y },
                        None if kind == ExtendKind::Zero => Const0 { y },
                        None => Buf {
                            a: input[input.len() - 1],
                            y,
                        },
                    })?;
                }
            }
        }
        Ok(())
    }

    // Pair adjacent bits at each level. Invert once at the root, including width one.
    pub(super) fn reduce(&mut self, op: U, input: &[BitId], y: BitId) -> Result<(), BitError> {
        let invert = matches!(op, U::RedNand | U::RedNor | U::RedXnor | U::LogicalNot);
        let mut level = input.to_vec();
        while level.len() > 1 {
            let mut next = Vec::with_capacity(level.len().div_ceil(2));
            for pair in level.chunks(2) {
                let a = pair[0];
                let Some(&b) = pair.get(1) else {
                    next.push(a);
                    continue;
                };
                let dest = if level.len() == 2 && !invert {
                    y
                } else {
                    self.wire()?
                };
                self.emit(match op {
                    U::RedAnd | U::RedNand => And2 { a, b, y: dest },
                    U::RedOr | U::RedNor | U::LogicalNot => Or2 { a, b, y: dest },
                    U::RedXor | U::RedXnor => Xor2 { a, b, y: dest },
                    _ => unreachable!("only reductions reach this point"),
                })?;
                next.push(dest);
            }
            level = next;
        }
        let a = level[0];
        if invert {
            self.emit(Not { a, y })?;
        } else if a != y {
            self.emit(Buf { a, y })?;
        }
        Ok(())
    }
}
