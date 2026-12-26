use crate::{error, Enable, LibError, Polarity, Reset, ResetKind};

#[derive(Debug)]
pub(super) enum Expr<'a> {
    Pin(&'a str),
    Const(bool),
    Not(Box<Self>),
    Binary(u8, Box<Self>, Box<Self>),
}

struct Parser<'a> {
    rest: &'a str,
    budget: usize,
}

impl<'a> Parser<'a> {
    fn peek(&mut self) -> Option<u8> {
        self.rest = self
            .rest
            .trim_start_matches(|c: char| c.is_ascii_whitespace());
        self.rest.as_bytes().first().copied()
    }

    fn take(&mut self, c: u8) -> bool {
        if self.peek() != Some(c) {
            return false;
        }
        self.rest = &self.rest[1..];
        true
    }

    fn expression(&mut self, min: u8) -> Result<Expr<'a>, LibError> {
        // Bound both recursive parsing and the depth of the resulting tree.
        if self.budget == 0 {
            return Err(error("Boolean expression too complex"));
        }
        self.budget -= 1;
        let mut lhs = if self.take(b'(') {
            let e = self.expression(0)?;
            if !self.take(b')') {
                return Err(error("missing ')' in function"));
            }
            e
        } else if self.take(b'!') {
            Expr::Not(Box::new(self.expression(4)?))
        } else {
            let n = self
                .rest
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                .count();
            let (word, rest) = self.rest.split_at(n);
            self.rest = rest;
            match word {
                "0" => Expr::Const(false),
                "1" => Expr::Const(true),
                s if crate::identifier(s) => Expr::Pin(s),
                _ => return Err(error("expected Boolean operand")),
            }
        };
        if self.take(b'\'') {
            lhs = Expr::Not(Box::new(lhs));
        }
        loop {
            let (prec, op) = match self.peek() {
                Some(b'|' | b'+') => (1, b'|'),
                Some(b'&' | b'*') => (2, b'&'),
                Some(b'^') => (3, b'^'),
                _ => break,
            };
            if prec < min {
                break;
            }
            self.rest = &self.rest[1..];
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(self.expression(prec + 1)?));
        }
        Ok(lhs)
    }
}

impl<'a> Expr<'a> {
    pub(super) fn parse(s: &'a str) -> Result<Self, LibError> {
        let mut p = Parser {
            rest: s,
            budget: 128,
        };
        let expr = p.expression(0)?;
        if p.peek().is_some() {
            return Err(error("unexpected token in Boolean expression"));
        }
        Ok(expr)
    }

    pub(super) fn literal(&self) -> Result<(&'a str, Polarity), LibError> {
        match self {
            Self::Pin(s) => Ok((s, Polarity::High)),
            Self::Not(e) => {
                if let Self::Pin(s) = **e {
                    Ok((s, Polarity::Low))
                } else {
                    Err(error("expected inverted pin"))
                }
            }
            _ => Err(error("expected single control pin")),
        }
    }

    fn eval(&self, pins: &[String], row: usize) -> Result<bool, LibError> {
        Ok(match self {
            Self::Const(b) => *b,
            Self::Pin(s) => {
                let j = pins
                    .iter()
                    .position(|p| p == s)
                    .ok_or_else(|| error(format!("unknown logic input {s}")))?;
                row & (1 << j) != 0
            }
            Self::Not(e) => !e.eval(pins, row)?,
            Self::Binary(op, a, b) => {
                let (a, b) = (a.eval(pins, row)?, b.eval(pins, row)?);
                match op {
                    b'&' => a & b,
                    b'|' => a | b,
                    b'^' => a ^ b,
                    _ => unreachable!(),
                }
            }
        })
    }

    pub(super) fn table(&self, pins: &[String]) -> Result<String, LibError> {
        if pins.len() > crate::MAX_INPUTS {
            return Err(error("too many truth-table inputs"));
        }
        (0..1 << pins.len())
            .map(|i| Ok(if self.eval(pins, i)? { '1' } else { '0' }))
            .collect()
    }

    // Accept just (E & data) | (!E & state), with either enable polarity.
    fn load(&self, state: &str) -> Result<(&'a str, Option<Enable>), LibError> {
        if let Self::Pin(data) = self {
            return Ok((data, None));
        }
        if let Self::Binary(b'|', a, b) = self {
            if let (Self::Binary(b'&', e, d), Self::Binary(b'&', hold, q)) = (&**a, &**b) {
                let (pin, active) = e.literal()?;
                let (other, level) = hold.literal()?;
                if let (Self::Pin(data), Self::Pin(prev)) = (&**d, &**q) {
                    if pin == other && active != level && *prev == state {
                        return Ok((
                            data,
                            Some(Enable {
                                pin: pin.into(),
                                active,
                            }),
                        ));
                    }
                }
            }
        }
        Err(error("unsupported FF load or hold expression"))
    }

    pub(super) fn next_state(
        &self,
        state: &str,
    ) -> Result<(&'a str, Option<Enable>, Option<Reset>), LibError> {
        // The left literal is the reset condition for set, or run condition for clear.
        if let Self::Binary(op @ (b'&' | b'|'), control, load) = self {
            if let Ok((pin, level)) = control.literal() {
                let value = *op == b'|';
                let active = if value {
                    level
                } else if level == Polarity::High {
                    Polarity::Low
                } else {
                    Polarity::High
                };
                let (data, enable) = load.load(state)?;
                return Ok((
                    data,
                    enable,
                    Some(Reset {
                        pin: pin.into(),
                        active,
                        kind: ResetKind::Sync,
                        value,
                    }),
                ));
            }
        }
        let (data, enable) = self.load(state)?;
        Ok((data, enable, None))
    }
}
