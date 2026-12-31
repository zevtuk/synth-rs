use crate::{error, insert, Design, Result, SourceSpan, SpanId, TypeId};

/// Match the current native producer's packed-value limit.
pub const MAX_WIDTH: u32 = 65_536;
/// Upper bound for packed-register expansion of an individual store.
pub const MAX_REGISTER_MEMORY_BITS: u32 = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub left: i64,
    pub right: i64,
}

impl Range {
    pub fn size(self) -> Result<u64> {
        self.left
            .abs_diff(self.right)
            .checked_add(1)
            .ok_or_else(|| error("E_WIDTH", "range size exceeds u64", None))
    }

    /// Distance from the right bound, in elements, for either declaration direction.
    pub fn offset(self, index: i64) -> Result<u64> {
        if !(self.left.min(self.right)..=self.left.max(self.right)).contains(&index) {
            return Err(error(
                "E_WIDTH",
                format!("index {index} outside [{}:{}]", self.left, self.right),
                None,
            ));
        }
        Ok(index.abs_diff(self.right))
    }
}

#[derive(Debug)]
pub enum Type {
    Packed(Packed),
    Array {
        element: TypeId,
        bounds: Range,
        span: SpanId,
    },
}

impl Type {
    pub fn span(&self) -> SpanId {
        match self {
            Self::Packed(p) => p.span,
            Self::Array { span, .. } => *span,
        }
    }

    pub(crate) fn packed(&self, origin: &SourceSpan) -> Result<&Packed> {
        match self {
            Self::Packed(p) => Ok(p),
            Self::Array { .. } => Err(error(
                "E_UNSUPPORTED",
                "expected a packed value, found an unpacked array",
                Some(origin),
            )),
        }
    }
}

#[derive(Debug)]
pub struct Packed {
    width: u32,
    pub signed: bool,
    dimensions: Box<[Range]>,
    span: SpanId,
}

impl Packed {
    pub fn width(&self) -> u32 {
        self.width
    }
    pub fn dimensions(&self) -> &[Range] {
        &self.dimensions
    }

    /// Full element selection in outermost-first order. An unshaped
    /// value uses one normalized [width-1:0] dimension.
    pub fn bit_offset(&self, indices: &[i64]) -> Result<u32> {
        let normalized = [Range {
            left: i64::from(self.width) - 1,
            right: 0,
        }];
        let dims = if self.dimensions.is_empty() {
            &normalized[..]
        } else {
            &self.dimensions
        };
        if indices.len() != dims.len() {
            return Err(error(
                "E_WIDTH",
                "one index required per packed dimension",
                None,
            ));
        }
        let mut offset = 0u64;
        for (&dim, &index) in dims.iter().zip(indices) {
            let position = dim.offset(index)?;
            let size = dim.size()?;
            offset = offset
                .checked_mul(size)
                .and_then(|v| v.checked_add(position))
                .ok_or_else(|| error("E_WIDTH", "packed offset overflow", None))?;
        }
        u32::try_from(offset).map_err(|_| error("E_WIDTH", "packed offset exceeds u32", None))
    }
}

impl Design {
    pub fn add_packed(
        &mut self,
        width: u32,
        signed: bool,
        dimensions: &[Range],
        span: SpanId,
    ) -> Result<TypeId> {
        let origin = self.span(span)?;
        let invalid = |msg| error("E_WIDTH", msg, Some(origin));
        if width == 0 {
            return Err(invalid("packed width must be positive"));
        }
        let mut product = 1u32;
        for dim in dimensions {
            let size = u32::try_from(
                dim.size()
                    .map_err(|_| invalid("packed range size overflow"))?,
            )
            .map_err(|_| invalid("packed range exceeds u32"))?;
            product = product
                .checked_mul(size)
                .ok_or_else(|| invalid("dimension product exceeds u32"))?;
        }
        if !dimensions.is_empty() && width != product {
            return Err(invalid("packed width differs from dimension product"));
        }
        if width > MAX_WIDTH {
            return Err(error(
                "E_LIMIT",
                format!("width {width} exceeds {MAX_WIDTH} bits"),
                Some(origin),
            ));
        }
        let ty = Type::Packed(Packed {
            width,
            signed,
            dimensions: dimensions.into(),
            span,
        });
        insert(self.owner, &mut self.types, ty).map(TypeId)
    }

    /// Unpacked bounds describe indices, not a multiplier on the value width.
    pub fn add_array(&mut self, element: TypeId, bounds: Range, span: SpanId) -> Result<TypeId> {
        let origin = self.span(span)?;
        self.ty(element)?.packed(origin)?;
        bounds
            .size()
            .map_err(|_| error("E_WIDTH", "unpacked range size overflow", Some(origin)))?;
        let ty = Type::Array {
            element,
            bounds,
            span,
        };
        insert(self.owner, &mut self.types, ty).map(TypeId)
    }
}
