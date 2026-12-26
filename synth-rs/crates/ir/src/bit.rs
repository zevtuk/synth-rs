//! Flat, two-state bit IR (IR_SPEC §5). Connectivity uses IDs, never positions.
use crate::{CellId, Direction, Edge, Polarity, ResetKind, SourceSpan};

use std::collections::BTreeSet;

pub const BIT_KIND: &str = "bit_netlist";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BitId(pub u32);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BitNetlist {
    pub ir_version: String,
    pub kind: String,
    pub module: BitModule,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BitModule {
    pub name: String,
    pub ports: Vec<BitPort>,
    pub bits: Vec<Bit>,
    pub cells: Vec<BitCell>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BitPort {
    pub name: String,
    pub direction: Direction,
    /// Nonempty, least significant bit first.
    pub bits: Vec<BitId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bit {
    pub id: BitId,
    pub name: String,
    pub span: Option<SourceSpan>,
    pub origin: Option<SourceSpan>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BitCell {
    pub id: CellId,
    pub kind: BitCellKind,
    pub span: Option<SourceSpan>,
    pub origin: Option<SourceSpan>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BitReset {
    pub kind: ResetKind,
    pub rst: BitId,
    pub active: Polarity,
    pub value: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BitCellKind {
    Const0 {
        y: BitId,
    },
    Const1 {
        y: BitId,
    },
    Buf {
        a: BitId,
        y: BitId,
    },
    Not {
        a: BitId,
        y: BitId,
    },
    And2 {
        a: BitId,
        b: BitId,
        y: BitId,
    },
    Or2 {
        a: BitId,
        b: BitId,
        y: BitId,
    },
    Xor2 {
        a: BitId,
        b: BitId,
        y: BitId,
    },
    Nand2 {
        a: BitId,
        b: BitId,
        y: BitId,
    },
    Nor2 {
        a: BitId,
        b: BitId,
        y: BitId,
    },
    Xnor2 {
        a: BitId,
        b: BitId,
        y: BitId,
    },
    Mux2 {
        sel: BitId,
        t: BitId,
        f: BitId,
        y: BitId,
    },
    /// Reset takes priority over the optional active-high enable.
    Dff {
        d: BitId,
        q: BitId,
        clk: BitId,
        clk_edge: Edge,
        reset: Option<BitReset>,
        en: Option<BitId>,
    },
}

impl BitCellKind {
    pub fn output(&self) -> BitId {
        use BitCellKind::*;
        match *self {
            Const0 { y }
            | Const1 { y }
            | Buf { y, .. }
            | Not { y, .. }
            | And2 { y, .. }
            | Or2 { y, .. }
            | Xor2 { y, .. }
            | Nand2 { y, .. }
            | Nor2 { y, .. }
            | Xnor2 { y, .. }
            | Mux2 { y, .. } => y,
            Dff { q, .. } => q,
        }
    }

    /// Visit every pin, including repeated operands and register controls.
    pub fn inputs(&self) -> impl Iterator<Item = BitId> {
        use BitCellKind::*;
        let pins = match *self {
            Const0 { .. } | Const1 { .. } => [None; 4],
            Buf { a, .. } | Not { a, .. } => [Some(a), None, None, None],
            And2 { a, b, .. }
            | Or2 { a, b, .. }
            | Xor2 { a, b, .. }
            | Nand2 { a, b, .. }
            | Nor2 { a, b, .. }
            | Xnor2 { a, b, .. } => [Some(a), Some(b), None, None],
            Mux2 { sel, t, f, .. } => [Some(sel), Some(t), Some(f), None],
            Dff {
                d, clk, reset, en, ..
            } => [Some(d), Some(clk), reset.map(|r| r.rst), en],
        };
        pins.into_iter().flatten()
    }
}

impl BitNetlist {
    /// A clock pin never consumes a literal. A separate data use of the
    /// same external signal must still see its ordinary port value.
    pub fn clock_only_inputs(&self) -> BTreeSet<BitId> {
        let mut clocks = BTreeSet::new();
        let mut data = BTreeSet::new();
        for c in &self.module.cells {
            match c.kind {
                BitCellKind::Dff {
                    clk, d, en, reset, ..
                } => {
                    clocks.insert(clk);
                    data.insert(d);
                    data.extend(en);
                    data.extend(reset.map(|r| r.rst));
                }
                gate => data.extend(gate.inputs()),
            }
        }
        for p in &self.module.ports {
            if p.direction == Direction::Output {
                data.extend(&p.bits);
            }
        }
        clocks.retain(|i| !data.contains(i));
        clocks
    }
}
