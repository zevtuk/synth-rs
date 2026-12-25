use crate::{bit::*, BitError, CellId, Direction, SourceSpan, IR_VERSION};

/// Append-only construction. IDs survive dependency ordering at finish.
///
/// ```
/// use ir::{BitBuilder, BitCellKind, Direction};
/// let mut b = BitBuilder::new("invert");
/// let a = b.add_bit("a", None)?;
/// let y = b.add_bit("y", None)?;
/// b.add_port("a", Direction::Input, vec![a]);
/// b.add_port("y", Direction::Output, vec![y]);
/// let gate = b.add_cell(BitCellKind::Not { a, y }, None)?;
/// let net = b.finish()?;
/// assert_eq!(net.validate()?, [gate]);
/// # Ok::<(), ir::BitError>(())
/// ```
pub struct BitBuilder {
    module: BitModule,
}

impl BitBuilder {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            module: BitModule {
                name: name.into(),
                ports: vec![],
                bits: vec![],
                cells: vec![],
            },
        }
    }

    pub fn add_bit(
        &mut self,
        name: impl Into<String>,
        span: Option<SourceSpan>,
    ) -> Result<BitId, BitError> {
        self.add_bit_with_origin(name, span, None)
    }

    pub fn add_bit_with_origin(
        &mut self,
        name: impl Into<String>,
        span: Option<SourceSpan>,
        origin: Option<SourceSpan>,
    ) -> Result<BitId, BitError> {
        let id = BitId(u32::try_from(self.module.bits.len()).map_err(|_| {
            BitError::new(
                "bit",
                "E_LIMIT",
                "bit IDs exhausted",
                span.as_ref().or(origin.as_ref()),
            )
        })?);
        self.module.bits.push(Bit {
            id,
            name: name.into(),
            span,
            origin,
        });
        Ok(id)
    }

    /// Supply bits in LSB-first order, including a single bit for scalar ports.
    pub fn add_port(&mut self, name: impl Into<String>, direction: Direction, bits: Vec<BitId>) {
        self.module.ports.push(BitPort {
            name: name.into(),
            direction,
            bits,
        });
    }

    pub fn add_cell(
        &mut self,
        kind: BitCellKind,
        span: Option<SourceSpan>,
    ) -> Result<CellId, BitError> {
        self.add_cell_with_origin(kind, span, None)
    }

    pub fn add_cell_with_origin(
        &mut self,
        kind: BitCellKind,
        span: Option<SourceSpan>,
        origin: Option<SourceSpan>,
    ) -> Result<CellId, BitError> {
        let id = CellId(u32::try_from(self.module.cells.len()).map_err(|_| {
            BitError::new(
                "bit",
                "E_LIMIT",
                "cell IDs exhausted",
                span.as_ref().or(origin.as_ref()),
            )
        })?);
        self.module.cells.push(BitCell {
            id,
            kind,
            span,
            origin,
        });
        Ok(id)
    }

    /// Emit combinational cells in topological order, followed by DFFs in ID order.
    pub fn finish(self) -> Result<BitNetlist, BitError> {
        let mut net = BitNetlist {
            ir_version: IR_VERSION.into(),
            kind: BIT_KIND.into(),
            module: self.module,
        };
        let order = net.topological_order()?;
        // Construction IDs are dense only here, before the first reordering.
        let mut rank = vec![usize::MAX; net.module.cells.len()];
        for (position, id) in order.into_iter().enumerate() {
            rank[id.0 as usize] = position;
        }
        net.module.cells.sort_by_key(|c| rank[c.id.0 as usize]);
        Ok(net)
    }
}
