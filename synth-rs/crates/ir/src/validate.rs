//! Independent checks for the word layer, IR_SPEC §§2.1–2.4 and 4.2–4.5.
use crate::word::*;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Word-layer diagnostic. In addition to the IR baseline codes, E_ID denotes
/// duplicate identities, E_REF a missing signal and E_SPAN a malformed location.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordError {
    pub code: &'static str,
    pub layer: &'static str,
    pub message: String,
    pub span: Option<SourceSpan>,
    pub notes: Vec<String>,
}

impl WordError {
    pub(crate) fn new(
        code: &'static str,
        message: impl Into<String>,
        span: Option<&SourceSpan>,
    ) -> Self {
        Self {
            code,
            layer: "word",
            message: message.into(),
            span: span.cloned(),
            notes: vec![],
        }
    }
}

impl fmt::Display for WordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(s) = &self.span {
            write!(f, "{}:{}:{}: ", s.file, s.line, s.column)?;
        }
        write!(f, "{}: {}", self.code, self.message)?;
        for note in &self.notes {
            write!(f, "\nnote: {note}")?;
        }
        Ok(())
    }
}
impl std::error::Error for WordError {}

fn check_span(span: Option<&SourceSpan>) -> Result<(), WordError> {
    if let Some(s) = span {
        if s.end < s.start || s.line == 0 || s.column == 0 {
            return Err(WordError::new(
                "E_SPAN",
                "invalid source range or one-based location",
                span,
            ));
        }
    }
    Ok(())
}

impl WordNetlist {
    /// Revalidate after edits. Returns combinational IDs in dependency order,
    /// breaking ties by lowest ready cell ID. Register outputs are sources.
    pub fn validate(&self) -> Result<Vec<CellId>, WordError> {
        validate(self)
    }
}

type Signals<'a> = BTreeMap<SignalId, &'a Signal>;

/// Validate a netlist independently of its construction history.
pub fn validate(net: &WordNetlist) -> Result<Vec<CellId>, WordError> {
    let m = &net.module;
    let span = m.span.as_ref();
    check_span(span)?;
    if net.ir_version != IR_VERSION || net.kind != WORD_KIND {
        return Err(WordError::new(
            "E_UNSUPPORTED",
            format!(
                "expected {WORD_KIND} v{IR_VERSION}, got {} v{}",
                net.kind, net.ir_version
            ),
            span,
        ));
    }
    let mut signals = Signals::new();
    for s in &m.signals {
        check_span(s.span.as_ref())?;
        let at = s.span.as_ref().or(span);
        if signals.insert(s.id, s).is_some() {
            return Err(WordError::new(
                "E_ID",
                format!("duplicate signal ID {}", s.id.0),
                at,
            ));
        }
        if s.width == 0 {
            return Err(WordError::new(
                "E_WIDTH",
                format!("signal {} has zero width", s.id.0),
                at,
            ));
        }
    }

    let mut ports = BTreeMap::new();
    let mut names = BTreeSet::new();
    let mut inputs = BTreeSet::new();
    for p in &m.ports {
        check_span(p.span.as_ref())?;
        let at = p.span.as_ref().or(span);
        if !signals.contains_key(&p.signal) {
            return Err(WordError::new(
                "E_REF",
                format!("port {} references missing signal {}", p.name, p.signal.0),
                at,
            ));
        }
        if !names.insert(&p.name) || ports.insert(p.signal, p).is_some() {
            return Err(WordError::new(
                "E_ID",
                format!(
                    "port {} repeats a port name or signal {}",
                    p.name, p.signal.0
                ),
                at,
            ));
        }
        if p.direction == Direction::Input {
            inputs.insert(p.signal);
        }
    }

    let mut cells = BTreeMap::new();
    let mut drivers = BTreeMap::new();
    for c in &m.cells {
        check_span(c.span.as_ref())?;
        check_span(c.origin.as_ref())?;
        let y = c.kind.output();
        let at = c
            .span
            .as_ref()
            .or(c.origin.as_ref())
            .or_else(|| signals.get(&y)?.span.as_ref())
            .or(span);
        if cells.insert(c.id, c).is_some() {
            return Err(WordError::new(
                "E_ID",
                format!("duplicate cell ID {}", c.id.0),
                at,
            ));
        }
        for id in std::iter::once(y).chain(c.kind.inputs()) {
            if !signals.contains_key(&id) {
                return Err(WordError::new(
                    "E_REF",
                    format!("cell {} references missing signal {}", c.id.0, id.0),
                    at,
                ));
            }
        }
        if inputs.contains(&y) {
            return Err(WordError::new(
                "E_MULTIDRIVER",
                format!("cell {} drives input signal {}", c.id.0, y.0),
                at,
            ));
        }
        if let Some(prev) = drivers.insert(y, c.id) {
            return Err(WordError::new(
                "E_MULTIDRIVER",
                format!("cells {} and {} both drive signal {}", prev.0, c.id.0, y.0),
                at,
            ));
        }
        // All operands have been resolved, so typing can index by ID safely.
        check_cell(c, &signals, &inputs, at)?;
    }
    for s in &m.signals {
        if !inputs.contains(&s.id) && !drivers.contains_key(&s.id) {
            let at = s
                .span
                .as_ref()
                .or_else(|| ports.get(&s.id)?.span.as_ref())
                .or(span);
            return Err(WordError::new(
                "E_UNDRIVEN",
                format!("signal {} ({}) has no driver", s.id.0, s.name),
                at,
            ));
        }
    }
    topological_order(&cells, &drivers, &signals, span)
}

fn bits_valid(bits: &str, width: u32) -> bool {
    bits.len() == width as usize && bits.bytes().all(|b| matches!(b, b'0' | b'1'))
}

fn check_cell(
    c: &Cell,
    signals: &Signals<'_>,
    inputs: &BTreeSet<SignalId>,
    span: Option<&SourceSpan>,
) -> Result<(), WordError> {
    let y = signals[&c.kind.output()];
    let error = |code, msg: &str| {
        WordError::new(
            code,
            format!("cell {} driving {}: {msg}", c.id.0, y.name),
            span,
        )
    };
    let width = |ok: bool, msg: &str| {
        if ok {
            Ok(())
        } else {
            Err(error("E_WIDTH", msg))
        }
    };
    let sign = |ok: bool, msg: &str| {
        if ok {
            Ok(())
        } else {
            Err(error("E_SIGN", msg))
        }
    };
    let same_type = |a: SignalId| {
        width(
            signals[&a].width == y.width,
            "operand and output widths must match",
        )?;
        sign(
            signals[&a].signed == y.signed,
            "operand and output signedness must match",
        )
    };
    let unsigned_bit = |s: &Signal| s.width == 1 && !s.signed;
    let predicate = || {
        width(y.width == 1, "predicate result must be one bit")?;
        sign(!y.signed, "predicate result must be unsigned")
    };
    use CellKind::*;
    match &c.kind {
        Const { bits, .. } => {
            width(
                bits.len() == y.width as usize,
                "constant length must match output width",
            )?;
            if !bits_valid(bits, y.width) {
                return Err(error("E_UNSUPPORTED", "constant must contain only 0 and 1"));
            }
        }
        Unary { op, a, .. } => match op {
            UnaryOp::Copy | UnaryOp::Not | UnaryOp::Neg => same_type(*a)?,
            UnaryOp::RedAnd
            | UnaryOp::RedOr
            | UnaryOp::RedXor
            | UnaryOp::RedNand
            | UnaryOp::RedNor
            | UnaryOp::RedXnor
            | UnaryOp::LogicalNot => predicate()?,
        },
        Binary { op, a, b, .. } => match op {
            BinaryOp::Shl | BinaryOp::ShrLogical => same_type(*a)?,
            BinaryOp::ShrArith => {
                same_type(*a)?;
                sign(y.signed, "arithmetic right shift requires signed data")?;
            }
            BinaryOp::Add
            | BinaryOp::Sub
            | BinaryOp::Mul
            | BinaryOp::And
            | BinaryOp::Or
            | BinaryOp::Xor
            | BinaryOp::Xnor => width(
                signals[a].width == y.width && signals[b].width == y.width,
                "binary operands and output must have equal widths",
            )?,
        },
        Compare { a, b, .. } => {
            width(
                signals[a].width == signals[b].width,
                "comparison operand widths must match",
            )?;
            sign(
                signals[a].signed == signals[b].signed,
                "comparison operand signedness must match",
            )?;
            predicate()?;
        }
        Mux { sel, t, f, .. } => {
            width(signals[sel].width == 1, "mux selector must be one bit")?;
            sign(!signals[sel].signed, "mux selector must be unsigned")?;
            width(
                signals[t].width == y.width && signals[f].width == y.width,
                "mux arms and output must have equal widths",
            )?;
        }
        Slice {
            a, lsb, width: w, ..
        } => {
            width(
                *w == y.width
                    && lsb
                        .checked_add(*w)
                        .is_some_and(|end| end <= signals[a].width),
                "slice exceeds operand or mismatches output width",
            )?;
            sign(!y.signed, "slice result must be unsigned")?;
        }
        Concat { parts, .. } => {
            let sum = parts
                .iter()
                .try_fold(0u32, |sum, id| sum.checked_add(signals[id].width));
            width(
                !parts.is_empty() && sum == Some(y.width),
                "nonempty concatenation must exactly fill output",
            )?;
            sign(!y.signed, "concatenation must be unsigned")?;
        }
        Extend { a, kind, .. } => {
            width(y.width > signals[a].width, "extension must increase width")?;
            match kind {
                ExtendKind::Zero => sign(!y.signed, "zero extension requires unsigned output")?,
                ExtendKind::Sign => sign(
                    signals[a].signed && y.signed,
                    "sign extension requires signed input and output",
                )?,
            }
        }
        Dff {
            d, clk, reset, en, ..
        } => {
            same_type(*d)?;
            if !unsigned_bit(signals[clk]) || !inputs.contains(clk) {
                return Err(error(
                    "E_CLOCK",
                    "clock must be a direct unsigned one-bit input port",
                ));
            }
            if let Some(r) = reset {
                if !unsigned_bit(signals[&r.rst]) {
                    return Err(error("E_RESET", "reset must be unsigned one-bit"));
                }
                if r.kind == ResetKind::Async && !inputs.contains(&r.rst) {
                    return Err(error(
                        "E_RESET",
                        "asynchronous reset must be a direct input port",
                    ));
                }
                if !bits_valid(&r.value, y.width) {
                    return Err(error(
                        "E_RESET",
                        "reset must have one binary digit per register bit",
                    ));
                }
            }
            if en.is_some_and(|id| !unsigned_bit(signals[&id])) {
                return Err(error("E_STATE", "enable must be unsigned one-bit"));
            }
        }
    }
    Ok(())
}

// Kahn's algorithm with ID-ordered ready cells. Keep only combinational edges.
// A repeated pin such as a & a creates one dependency, not two.
fn topological_order(
    cells: &BTreeMap<CellId, &Cell>,
    drivers: &BTreeMap<SignalId, CellId>,
    signals: &Signals<'_>,
    span: Option<&SourceSpan>,
) -> Result<Vec<CellId>, WordError> {
    let mut pending = BTreeMap::new();
    let mut ready = BTreeSet::new();
    let mut loads: BTreeMap<CellId, Vec<CellId>> = BTreeMap::new();
    for (&id, c) in cells {
        if matches!(c.kind, CellKind::Dff { .. }) {
            continue;
        }
        let deps: BTreeSet<_> = c
            .kind
            .inputs()
            .filter_map(|s| drivers.get(&s).copied())
            .filter(|d| !matches!(cells[d].kind, CellKind::Dff { .. }))
            .collect();
        for &d in &deps {
            loads.entry(d).or_default().push(id);
        }
        if deps.is_empty() {
            ready.insert(id);
        }
        pending.insert(id, deps);
    }
    let mut order = Vec::with_capacity(pending.len());
    while let Some(id) = ready.pop_first() {
        pending.remove(&id);
        order.push(id);
        if let Some(users) = loads.get(&id) {
            for user in users {
                let deps = pending
                    .get_mut(user)
                    .expect("dependent cell is still pending");
                deps.remove(&id);
                if deps.is_empty() {
                    ready.insert(*user);
                }
            }
        }
    }
    if let Some(&first) = pending.keys().next() {
        // A blocked load can be downstream of the cycle. Walk predecessors
        // until we repeat an actual loop member, without recursive DFS.
        let mut id = first;
        let mut seen = BTreeSet::new();
        while seen.insert(id) {
            id = *pending[&id]
                .first()
                .expect("blocked cells have a predecessor");
        }
        let c = cells[&id];
        return Err(WordError::new(
            "E_LOOP",
            format!(
                "combinational loop through cell {} driving signal {}",
                id.0,
                c.kind.output().0
            ),
            c.span
                .as_ref()
                .or(c.origin.as_ref())
                .or(signals[&c.kind.output()].span.as_ref())
                .or(span),
        ));
    }
    Ok(order)
}
