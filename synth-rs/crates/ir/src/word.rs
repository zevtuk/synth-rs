//! In-memory word IR (IR_SPEC §§2 and 4). IDs are local to a single design.
//! Vector positions and display names are never used for connectivity.

pub const IR_VERSION: &str = "0.3";
pub const WORD_KIND: &str = "word_netlist";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SignalId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CellId(pub u32);

/// Half-open byte range with one-based line and byte column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceSpan {
    pub file: std::sync::Arc<str>,
    pub start: u64,
    pub end: u64,
    pub line: u32,
    pub column: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordNetlist {
    pub ir_version: String,
    pub kind: String,
    pub module: Module,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Module {
    pub name: String,
    /// Preserves source declaration order.
    pub ports: Vec<Port>,
    pub signals: Vec<Signal>,
    pub cells: Vec<Cell>,
    pub memory: Option<SyncMemory>,
    pub span: Option<SourceSpan>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Input,
    Output,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Port {
    pub name: String,
    pub direction: Direction,
    pub signal: SignalId,
    pub span: Option<SourceSpan>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signal {
    pub id: SignalId,
    pub name: String,
    pub width: u32,
    pub signed: bool,
    pub span: Option<SourceSpan>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    pub id: CellId,
    pub kind: CellKind,
    pub span: Option<SourceSpan>,
    pub origin: Option<SourceSpan>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Copy,
    Not,
    Neg,
    RedAnd,
    RedOr,
    RedXor,
    RedNand,
    RedNor,
    RedXnor,
    LogicalNot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    And,
    Or,
    Xor,
    Xnor,
    Shl,
    ShrLogical,
    ShrArith,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompareOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtendKind {
    Zero,
    Sign,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Posedge,
    Negedge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetKind {
    Sync,
    Async,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Polarity {
    High,
    Low,
}

/// Absence of the entire reset record denotes an unreset register.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reset {
    pub kind: ResetKind,
    pub rst: SignalId,
    pub active: Polarity,
    /// Exact-width, MSB-first two-state bits.
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CellKind {
    /// Exact-width, MSB-first two-state bits.
    Const { bits: String, y: SignalId },
    Unary {
        op: UnaryOp,
        a: SignalId,
        y: SignalId,
    },
    Binary {
        op: BinaryOp,
        a: SignalId,
        b: SignalId,
        y: SignalId,
    },
    Compare {
        op: CompareOp,
        a: SignalId,
        b: SignalId,
        y: SignalId,
    },
    Mux {
        sel: SignalId,
        t: SignalId,
        f: SignalId,
        y: SignalId,
    },
    Slice {
        a: SignalId,
        lsb: u32,
        width: u32,
        y: SignalId,
    },
    /// Parts run from most to least significant.
    Concat { parts: Vec<SignalId>, y: SignalId },
    Extend {
        kind: ExtendKind,
        a: SignalId,
        y: SignalId,
    },
    /// Reset takes priority over the optional active-high enable.
    Dff {
        d: SignalId,
        q: SignalId,
        clk: SignalId,
        clk_edge: Edge,
        reset: Option<Reset>,
        en: Option<SignalId>,
    },
}

impl CellKind {
    pub fn output(&self) -> SignalId {
        match *self {
            Self::Const { y, .. }
            | Self::Unary { y, .. }
            | Self::Binary { y, .. }
            | Self::Compare { y, .. }
            | Self::Mux { y, .. }
            | Self::Slice { y, .. }
            | Self::Concat { y, .. }
            | Self::Extend { y, .. } => y,
            Self::Dff { q, .. } => q,
        }
    }

    /// Visit each input pin, including repeated operands and register controls.
    pub fn inputs(&self) -> impl Iterator<Item = SignalId> + '_ {
        let mut pins = [None; 4];
        let mut parts: &[SignalId] = &[];
        match *self {
            Self::Const { .. } => {}
            Self::Unary { a, .. } | Self::Slice { a, .. } | Self::Extend { a, .. } => {
                pins[0] = Some(a)
            }
            Self::Binary { a, b, .. } | Self::Compare { a, b, .. } => {
                pins = [Some(a), Some(b), None, None]
            }
            Self::Mux { sel, t, f, .. } => pins = [Some(sel), Some(t), Some(f), None],
            Self::Concat { parts: ref ids, .. } => parts = ids,
            Self::Dff {
                d,
                clk,
                ref reset,
                en,
                ..
            } => pins = [Some(d), Some(clk), reset.as_ref().map(|r| r.rst), en],
        }
        pins.into_iter().flatten().chain(parts.iter().copied())
    }
}

/// A 1R1W read-first array lowered to ordinary DFFs. Entries are in
/// numeric address order. The bitblast proof checks the lowering against
/// this contract for arbitrary prior contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncMemory {
    pub read_clock: SignalId,
    pub write_clock: SignalId,
    pub read_address: SignalId,
    pub read_data: SignalId,
    pub write_address: SignalId,
    pub write_data: SignalId,
    pub write_enable: SignalId,
    pub entries: Vec<SignalId>,
}
