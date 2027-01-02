#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

mod assignment;
pub use assignment::Destination;
mod dump;
mod expr;
mod hierarchy;
mod process;
mod select;
mod target;
mod types;
mod validate;

pub use validate::ValidatedDesign;

pub use expr::{Conversion, Expr, ExprKind, Step};
pub use hierarchy::{
    Binding, Connection, Continuous, Instance, Port, PortDirection, Signal, SignalKind,
};
pub use ir::trace;
pub use ir::{BinaryOp, CompareOp, Edge, UnaryOp};
pub use process::{Arm, AssignmentKind, CaseCheck, Event, Process, ProcessKind, Stmt, StmtKind};
pub use select::{Direction, Layout};
pub use target::{Lvalue, Target, WritePart};

pub use ir::{IrError, SourceSpan};
use std::sync::{
    atomic::{AtomicU32, Ordering},
    Arc,
};
pub use types::{Packed, Range, Type, MAX_REGISTER_MEMORY_BITS, MAX_WIDTH};

type Result<T> = std::result::Result<T, IrError>;

fn error(code: &'static str, message: impl Into<String>, span: Option<&SourceSpan>) -> IrError {
    IrError {
        code,
        layer: "rtl",
        message: message.into(),
        span: span.cloned(),
        notes: vec![],
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
struct Key {
    owner: u32,
    index: u32,
}

macro_rules! ids {
    ($($name:ident),+) => {$(
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
        pub struct $name(Key);
    )+};
}
ids!(FileId, SpanId, TypeId, ConstantId, SignalId, ExprId, LvalueId, InstanceId, StmtId, ProcessId);

struct File {
    name: Arc<str>,
    len: u64,
    starts: Vec<u64>,
}

#[derive(Debug)]
pub struct Constant {
    pub ty: TypeId,
    pub span: SpanId,
    bits: Box<str>,
}

impl Constant {
    /// Exact MSB-first representation, including all leading sign or zero bits.
    pub fn bits(&self) -> &str {
        &self.bits
    }
}

/// Append-only storage. A design cannot be cloned into a second mutable
/// owner with identical keys. Moving it preserves every key.
pub struct Design {
    owner: u32,
    files: Vec<File>,
    spans: Vec<(FileId, SourceSpan)>,
    types: Vec<Type>,
    constants: Vec<Constant>,
    top: Option<InstanceId>,
    instances: Vec<Instance>,
    statements: Vec<Stmt>,
    processes: Vec<Process>,
    signals: Vec<Signal>,
    expressions: Vec<Expr>,
    targets: Vec<Lvalue>,
}

fn insert<T>(owner: u32, table: &mut Vec<T>, value: T) -> Result<Key> {
    let index = u32::try_from(table.len())
        .map_err(|_| error("E_LIMIT", "Typed RTL table exhausted", None))?;
    table.push(value);
    Ok(Key { owner, index })
}

impl Design {
    pub fn new() -> Result<Self> {
        // Never recycle an owner, even after drop. This token is not part of
        // the semantic identity or the deterministic dump of a design.
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let owner = NEXT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .map_err(|_| error("E_LIMIT", "Typed RTL design IDs exhausted", None))?;
        Ok(Self::empty(owner))
    }

    fn empty(owner: u32) -> Self {
        Self {
            owner,
            files: vec![],
            spans: vec![],
            types: vec![],
            constants: vec![],
            top: None,
            instances: vec![],
            statements: vec![],
            processes: vec![],
            signals: vec![],
            expressions: vec![],
            targets: vec![],
        }
    }

    fn get<'a, T>(&self, table: &'a [T], key: Key, kind: &str) -> Result<&'a T> {
        table
            .get(key.index as usize)
            .filter(|_| key.owner == self.owner)
            .ok_or_else(|| error("E_REF", format!("invalid or foreign {kind} ID"), None))
    }

    /// Retain only the filename, byte length and offsets following LF bytes.
    pub fn add_file(&mut self, name: &str, bytes: &[u8]) -> Result<FileId> {
        let mut starts = vec![0];
        starts.extend(
            bytes
                .iter()
                .enumerate()
                .filter_map(|(i, &b)| (b == b'\n').then_some(i as u64 + 1)),
        );
        let file = File {
            name: name.into(),
            len: bytes.len() as u64,
            starts,
        };
        insert(self.owner, &mut self.files, file).map(FileId)
    }

    /// Convert a half-open byte range to a checked, one-based byte location.
    pub fn add_span(&mut self, file: FileId, start: u64, end: u64) -> Result<SpanId> {
        let id = file;
        let file = self.get(&self.files, file.0, "file")?;
        if start > end || end > file.len {
            return Err(error(
                "E_SPAN",
                format!("invalid range {start}..{end} in {}", file.name),
                None,
            ));
        }
        let line = file.starts.partition_point(|&pos| pos <= start);
        let column = start - file.starts[line - 1] + 1;
        let overflow = |_| error("E_LIMIT", "source location exceeds u32", None);
        let span = SourceSpan {
            file: file.name.clone(),
            start,
            end,
            line: u32::try_from(line).map_err(overflow)?,
            column: u32::try_from(column).map_err(overflow)?,
        };
        insert(self.owner, &mut self.spans, (id, span)).map(SpanId)
    }

    pub fn span(&self, id: SpanId) -> Result<&SourceSpan> {
        self.get(&self.spans, id.0, "span").map(|(_, span)| span)
    }

    pub fn ty(&self, id: TypeId) -> Result<&Type> {
        self.get(&self.types, id.0, "type")
    }

    pub fn add_constant(&mut self, ty: TypeId, bits: &str, span: SpanId) -> Result<ConstantId> {
        let origin = self.span(span)?;
        let packed = self.ty(ty)?.packed(origin)?;
        if bits.len() != packed.width() as usize {
            return Err(error(
                "E_WIDTH",
                format!("expected {} bits, got {} bytes", packed.width(), bits.len()),
                Some(origin),
            ));
        }
        if !bits.bytes().all(|b| matches!(b, b'0' | b'1')) {
            return Err(error(
                "E_UNSUPPORTED",
                "expected only two-state bits 0 or 1",
                Some(origin),
            ));
        }
        let value = Constant {
            ty,
            span,
            bits: bits.into(),
        };
        insert(self.owner, &mut self.constants, value).map(ConstantId)
    }

    pub fn constant(&self, id: ConstantId) -> Result<&Constant> {
        self.get(&self.constants, id.0, "constant")
    }
}

#[cfg(test)]
mod invalid;
