use crate::{ElaborateError as Error, Result, Type};
use num_bigint::{BigInt, BigUint};
use num_traits::{One, ToPrimitive, Zero};
use sv_frontend::{
    ast::{BinaryOp as B, UnaryOp as U},
    Base, Literal, SourceSpan,
};

/// Bound allocation before any shift, extension or packed dimension product.
pub const MAX_WIDTH: u32 = 65536;

fn modulus(width: u32) -> BigUint {
    BigUint::one() << width
}
fn mask(width: u32) -> BigUint {
    modulus(width) - 1u8
}

/// A normalized two-state bit vector. Signed values use two's complement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Constant {
    pub(crate) raw: BigUint,
    pub(crate) ty: Type,
}

impl Constant {
    pub fn ty(&self) -> Type {
        self.ty
    }
    pub fn bits(&self) -> String {
        // MAX_WIDTH exceeds the formatter's u16 padding limit.
        let bits = self.raw.to_str_radix(2);
        "0".repeat(self.ty.width as usize - bits.len()) + &bits
    }
    pub fn integer(&self) -> BigInt {
        let n = BigInt::from(self.raw.clone());
        if self.negative() {
            n - BigInt::from(modulus(self.ty.width))
        } else {
            n
        }
    }
    pub fn truth(&self) -> bool {
        !self.raw.is_zero()
    }
    fn negative(&self) -> bool {
        self.ty.signed && self.raw.bit(u64::from(self.ty.width - 1))
    }
    pub(crate) fn new(raw: BigUint, ty: Type) -> Self {
        Self {
            raw: if raw.bits() > ty.width.into() {
                raw & mask(ty.width)
            } else {
                raw
            },
            ty,
        }
    }
    pub(crate) fn resized(&self, ty: Type, sign_extend: bool) -> Self {
        let raw = if ty.width > self.ty.width && sign_extend && self.negative() {
            &self.raw | (mask(ty.width) ^ mask(self.ty.width))
        } else {
            self.raw.clone()
        };
        Self::new(raw, ty)
    }
    pub(crate) fn literal(l: Literal<'_>, span: &SourceSpan) -> Result<Self> {
        let limit = || {
            Error::at(
                "E_LIMIT",
                span,
                format!("literal exceeds {MAX_WIDTH}-bit implementation limit"),
            )
        };
        let radix = match l.base {
            Base::PlainDecimal | Base::Decimal => 10,
            Base::Octal => 8,
            Base::Hex => 16,
            _ => 2,
        };
        let digits = l.digits.replace('_', "");
        let significant = digits.trim_start_matches('0');
        if significant.len() > MAX_WIDTH as usize {
            return Err(limit());
        }
        let raw = BigUint::parse_bytes(digits.as_bytes(), radix)
            .ok_or_else(|| Error::at("E_PARAM", span, "invalid integer digits"))?;
        let signed = l.signed_marker || l.base == Base::PlainDecimal;
        let width = if let Some(size) = l.size {
            size.replace('_', "").parse::<u32>().map_err(|_| limit())?
        } else if l.base == Base::Unbased {
            1
        } else {
            // Match the 32-bit integer context of Icarus strict sizing.
            // Require a size for larger spellings instead of discarding bits.
            if raw.bits() > 32 {
                return Err(Error::at(
                    "E_WIDTH",
                    span,
                    "integer wider than 32 bits requires an explicit size",
                ));
            }
            32
        };
        let ty = Type { width, signed }.checked(span)?;
        Ok(Self::new(raw, ty))
    }

    pub(crate) fn unary(&self, op: U, ty: Type) -> Self {
        let value = match op {
            U::Plus => self.raw.clone(),
            U::Minus => modulus(ty.width) - &self.raw,
            U::BitNot => mask(ty.width) ^ &self.raw,
            U::LogicalNot | U::ReduceNor => BigUint::from(!self.truth()),
            U::ReduceOr => BigUint::from(self.truth()),
            U::ReduceAnd | U::ReduceNand => {
                BigUint::from((self.raw == mask(self.ty.width)) ^ (op == U::ReduceNand))
            }
            U::ReduceXor | U::ReduceXnor => {
                BigUint::from((self.raw.count_ones() % 2 == 1) ^ (op == U::ReduceXnor))
            }
        };
        Self::new(value, ty)
    }
    pub(crate) fn arithmetic(
        &self,
        op: B,
        rhs: &Self,
        ty: Type,
        span: &SourceSpan,
    ) -> Result<Self> {
        let m = modulus(ty.width);
        let raw = if op == B::Div {
            if !rhs.truth() {
                return Err(Error::at("E_PARAM", span, "constant division by zero"));
            }
            // BigInt division truncates toward zero. Normalize to the operation width.
            let quotient = self.integer() / rhs.integer();
            (BigInt::from(m) + quotient).to_biguint().unwrap()
        } else {
            if rhs.negative() {
                return Err(Error::at(
                    "E_UNSUPPORTED",
                    span,
                    "negative integer exponent",
                ));
            }
            if rhs.raw.bits() > 32 {
                return Err(Error::at("E_LIMIT", span, "exponent exceeds 32 bits"));
            }
            self.raw.modpow(&rhs.raw, &m)
        };
        Ok(Self::new(raw, ty))
    }

    pub(crate) fn binary(&self, op: B, rhs: &Self, ty: Type) -> Self {
        let (a, b) = (&self.raw, &rhs.raw);
        let shift = || b.to_u32().unwrap_or(ty.width).min(ty.width);
        let value = match op {
            B::Add => a + b,
            B::Sub => modulus(ty.width) + a - b,
            B::Mul => a * b,
            B::Div | B::Pow => unreachable!("checked constant operation"),
            B::BitAnd => a & b,
            B::BitOr => a | b,
            B::BitXor => a ^ b,
            B::BitXnor => mask(ty.width) ^ (a ^ b),
            B::Shl | B::ArithmeticShl => a << shift(),
            B::Shr => a >> shift(),
            B::ArithmeticShr if self.negative() => {
                (a >> shift()) | (mask(ty.width) ^ mask(ty.width - shift()))
            }
            B::ArithmeticShr => a >> shift(),
            B::LogicalAnd => BigUint::from(self.truth() && rhs.truth()),
            B::LogicalOr => BigUint::from(self.truth() || rhs.truth()),
            B::Eq => BigUint::from(a == b),
            B::Ne => BigUint::from(a != b),
            B::Lt => BigUint::from(self.integer() < rhs.integer()),
            B::Le => BigUint::from(self.integer() <= rhs.integer()),
            B::Gt => BigUint::from(self.integer() > rhs.integer()),
            B::Ge => BigUint::from(self.integer() >= rhs.integer()),
        };
        Self::new(value, ty)
    }
}
