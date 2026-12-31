use crate::{word::*, WordError};
mod prune;

/// Append-only construction. Declare signals first, then attach ports and cells
/// in any order. Only a complete, validated design can leave the builder.
///
/// ```
/// use ir::{WordBuilder, Direction, CellKind, UnaryOp};
/// let mut b = WordBuilder::new("pass");
/// let a = b.add_signal("a", 8, false, None)?;
/// let y = b.add_signal("y", 8, false, None)?;
/// b.add_port("a", Direction::Input, a, None);
/// b.add_port("y", Direction::Output, y, None);
/// b.add_cell(CellKind::Unary { op: UnaryOp::Copy, a, y }, None)?;
/// let netlist = b.finish()?;
/// # Ok::<(),ir::WordError>(())
/// ```
pub struct WordBuilder {
    module: Module,
}

impl WordBuilder {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            module: Module {
                name: name.into(),
                ports: vec![],
                signals: vec![],
                cells: vec![],
                memory: None,
                span: None,
            },
        }
    }

    pub fn set_memory(&mut self, memory: SyncMemory) {
        self.module.memory = Some(memory);
    }

    pub fn set_span(&mut self, span: SourceSpan) {
        self.module.span = Some(span);
    }

    pub fn add_signal(
        &mut self,
        name: impl Into<String>,
        width: u32,
        signed: bool,
        span: Option<SourceSpan>,
    ) -> Result<SignalId, WordError> {
        let id = SignalId(u32::try_from(self.module.signals.len()).map_err(|_| {
            WordError::new("word", "E_LIMIT", "signal IDs exhausted", span.as_ref())
        })?);
        if width == 0 {
            return Err(WordError::new(
                "word",
                "E_WIDTH",
                "signal width must be positive",
                span.as_ref(),
            ));
        }
        self.module.signals.push(Signal {
            id,
            name: name.into(),
            width,
            signed,
            span,
        });
        Ok(id)
    }

    pub fn add_port(
        &mut self,
        name: impl Into<String>,
        direction: Direction,
        signal: SignalId,
        span: Option<SourceSpan>,
    ) {
        self.module.ports.push(Port {
            name: name.into(),
            direction,
            signal,
            span,
        });
    }

    pub fn add_cell(
        &mut self,
        kind: CellKind,
        span: Option<SourceSpan>,
    ) -> Result<CellId, WordError> {
        self.add_cell_with_origin(kind, span, None)
    }

    pub fn add_cell_with_origin(
        &mut self,
        kind: CellKind,
        span: Option<SourceSpan>,
        origin: Option<SourceSpan>,
    ) -> Result<CellId, WordError> {
        let id = CellId(u32::try_from(self.module.cells.len()).map_err(|_| {
            WordError::new(
                "word",
                "E_LIMIT",
                "cell IDs exhausted",
                span.as_ref().or(origin.as_ref()),
            )
        })?);
        self.module.cells.push(Cell {
            id,
            kind,
            span,
            origin,
        });
        Ok(id)
    }

    pub fn finish(self) -> Result<WordNetlist, WordError> {
        let netlist = self.into_netlist();
        netlist.validate()?;
        Ok(netlist)
    }

    fn into_netlist(self) -> WordNetlist {
        WordNetlist {
            ir_version: IR_VERSION.into(),
            kind: WORD_KIND.into(),
            module: self.module,
        }
    }
}
