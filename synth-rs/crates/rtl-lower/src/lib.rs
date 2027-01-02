//! Hardware inference from an immutable, validated Typed RTL design.
#![forbid(unsafe_code)]
mod cases;
pub use cases::CaseInvariant;
mod domains;
pub use domains::{lower_with_domains, DomainProof};
mod expression;
mod latch;
mod memory;
mod sram;
pub use latch::{
    proof::{latch_enable, LatchExpr, CLOCK_GATE},
    Latch,
};
pub use sram::{
    proof::{Expr as SramExpr, MODEL as SRAM_MODEL},
    Sram,
};
mod process;
use ir::{CellKind as C, Polarity, SignalId as Wire, WordBuilder, WordNetlist};
use passes::{equiv::sat::Limits, sequential::ResetProof};
use rtl_ir::{ExprKind as X, StmtKind as S, *};
use std::collections::{BTreeMap as Map, BTreeSet as Set};

type Result<T> = std::result::Result<T, IrError>;
/// Correspondence for each normalized source bit. For static structural arrays
/// use the element offset from the right bound times the element width,
/// plus the packed bit offset. Memory rows are keyed by logical address.
#[derive(Debug)]
pub struct Hardware {
    /// Logic partition. Reconnect latches and srams before simulation.
    pub net: WordNetlist,
    pub latches: Vec<Latch>,
    pub srams: Vec<Sram>,
    /// Case obligations discharged under an explicit startup reset.
    pub case_invariants: Vec<CaseInvariant>,
    /// Completed read-first miter, present only for a memory wrapper.
    pub memory_proof: Option<passes::BitLowerStats>,
    pub bits: Map<SignalId, Map<u32, (Wire, u32)>>,
    pub rows: Map<(SignalId, u32), Wire>,
}
/// Infer and validate hardware. A design with a variable initializer
/// requires [lower_with_reset]. M7 publication includes its miter. Large SRAMs ship separately in [Hardware::srams].
pub fn lower(design: &ValidatedDesign) -> Result<Hardware> {
    lower_with_limits(design, Limits::default())
}
/// Apply the caller's per-query budget to the memory publication check.
pub fn lower_with_limits(design: &ValidatedDesign, limits: Limits) -> Result<Hardware> {
    build(design, &[], None, limits).map(|(net, _)| net)
}
/// Check qualified cases after an explicit asynchronous reset assertion.
/// The caller must assert this reset before execution and observe only
/// after it settles. This does not establish whole-design startup independence.
pub fn lower_with_case_reset(
    design: &ValidatedDesign,
    port: &str,
    active: Polarity,
    limits: Limits,
) -> Result<Hardware> {
    build(design, &[], Some((port, active)), limits).map(|(hw, _)| hw)
}

/// Prove startup independence under the named first-edge assumption.
/// Retain the returned proof and enforce its assumption when using the net.
pub fn lower_with_reset(
    design: &ValidatedDesign,
    port: &str,
    active: Polarity,
    limits: Limits,
) -> Result<(Hardware, ResetProof)> {
    let (hw, span) = build(design, &[(port, active)], None, limits)?;
    let proof =
        passes::sequential::prove_reset(&hw.net, port, active, limits).map_err(|mut e| {
            e.span.get_or_insert(span);
            e
        })?;
    Ok((hw, proof))
}
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
struct Ty {
    width: u32,
    signed: bool,
}
const fn unsigned(width: u32) -> Ty {
    Ty {
        width,
        signed: false,
    }
}
const BIT: Ty = unsigned(1);
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
struct Value {
    id: Wire,
    ty: Ty,
}
struct Lower<'a> {
    d: &'a Design,
    builder: WordBuilder,
    next: u64,
    signals: Map<SignalId, Value>,
    lanes: Map<SignalId, (String, Map<u32, Value>)>,
    // Static write set of the active combinational process on split signals.
    owned: Map<SignalId, Set<u32>>,
    rows: Map<(SignalId, u32), Wire>,
    controls: Map<SignalId, Wire>,
    gated: Map<SignalId, Wire>,
    gated_consumers: Map<Wire, (Wire, Edge)>,
    gate_targets: Set<LvalueId>,
    contract: Vec<(Wire, Polarity)>,
    external: bool,
    cases: Vec<cases::Obligation>,
}
fn error(code: &'static str, s: &SourceSpan, msg: &str) -> IrError {
    IrError {
        code,
        span: Some(s.clone()),
        message: msg.into(),
        notes: vec![],
        layer: "rtl-lower",
    }
}
fn build(
    valid: &ValidatedDesign,
    contract: &[(&str, Polarity)],
    case_reset: Option<(&str, Polarity)>,
    limits: Limits,
) -> Result<(Hardware, SourceSpan)> {
    let d = valid.design();
    let top = d.instance(valid.top())?;
    let span = d.span(top.span)?;
    let mut l = Lower {
        d,
        builder: WordBuilder::new(&top.module_name),
        next: 0,
        signals: Map::new(),
        lanes: Map::new(),
        owned: Map::new(),
        rows: Map::new(),
        controls: Map::new(),
        gated: Map::new(),
        gated_consumers: Map::new(),
        gate_targets: Set::new(),
        contract: Vec::new(),
        external: false,
        cases: vec![],
    };
    l.builder.set_span(span.clone());
    let mut instances = vec![(top, String::new())];
    let mut i = 0;
    let mut init = vec![];
    let mut arrays = vec![];
    let mut banks = Map::new();
    while i < instances.len() {
        let (inst, prefix) = instances[i].clone();
        for &child in &inst.children {
            let c = d.instance(child)?;
            instances.push((c, format!("{prefix}{}.", c.name)));
        }
        let mut split = Set::new();
        for target in
            inst.continuous
                .iter()
                .map(|a| a.target)
                .chain(inst.bindings.iter().filter_map(|b| match b.connection {
                    Connection::Output { target, .. } => Some(target),
                    _ => None,
                }))
        {
            for part in d.write_parts(target)? {
                let signal = d.signal(part.signal)?;
                // A continuous driver (including a child output) makes an
                // unpacked variable structural. Route its indexed parts through
                // the same checked lanes as a wire array. Procedural writes
                // to such arrays are rejected by process target validation.
                if part.index.is_some() || part.width != l.ty(signal.ty)?.width {
                    split.insert(part.signal);
                }
            }
        }
        l.split_combinational(inst, &mut split)?;
        for &id in &inst.signals {
            let sig = d.signal(id)?;
            if sig.kind == SignalKind::Temporary {
                continue;
            }
            let s = d.span(sig.span)?;
            if let Some(expr) = sig.initializer {
                init.push((id, d.span(d.expr(expr)?.span)?));
            }
            let name = format!("{prefix}{}", sig.name);
            if let Type::Array {
                element, bounds, ..
            } = *d.ty(sig.ty)?
            {
                if sig.kind == SignalKind::Net || split.contains(&id) {
                    let ty = l.ty(element)?;
                    if ty.signed {
                        return Err(error("E_UNSUPPORTED", s, "signed unpacked wire elements"));
                    }
                    if bounds.size()? > u64::from(MAX_WIDTH / ty.width) {
                        return Err(error("E_LIMIT", s, "wire array exceeds packed bit limit"));
                    }
                    l.lanes.insert(id, (name, Map::new()));
                } else if bounds.size()?
                    > u64::from(MAX_REGISTER_MEMORY_BITS / l.ty(element)?.width)
                {
                    if banks.insert(i, id).is_some() {
                        return Err(error("E_MEMORY", s, "expected one SRAM per leaf"));
                    }
                } else {
                    arrays.push(id);
                }
                continue;
            }
            let ty = l.ty(sig.ty)?;
            if split.contains(&id) {
                l.lanes.insert(id, (name.clone(), Map::new()));
                if !inst.ports.iter().any(|port| port.signal == id) {
                    continue;
                }
            }
            let v = l.wire(name, ty, s)?;
            l.signals.insert(id, v);
        }
        i += 1;
    }
    for p in &top.ports {
        let v = l.signals[&p.signal];
        let dir = match p.direction {
            PortDirection::Input => {
                if v.ty == BIT {
                    l.controls.insert(p.signal, v.id);
                }
                ir::Direction::Input
            }
            PortDirection::Output => ir::Direction::Output,
        };
        l.builder
            .add_port(&p.name, dir, v.id, Some(d.span(p.span)?.clone()));
    }
    for &(name, polarity) in contract {
        let wire = top
            .ports
            .iter()
            .find(|p| p.name == name)
            .and_then(|p| l.controls.get(&p.signal))
            .ok_or_else(|| error("E_RESET", span, "expected unsigned one-bit reset input"))?;
        l.contract.push((*wire, polarity));
    }
    let mut has_latches = false;
    for (inst, _) in &instances {
        for &pid in &inst.processes {
            has_latches |= d.process(pid)?.kind == ProcessKind::AlwaysLatch;
        }
    }
    let latches = if has_latches {
        if !arrays.is_empty() || !contract.is_empty() {
            return Err(error(
                "E_LATCH",
                span,
                "latches cannot use M7 or first-edge startup contracts",
            ));
        }
        l.infer_latches(&instances, limits)?
    } else {
        vec![]
    };
    let mut srams = vec![];
    if !banks.is_empty() && (!arrays.is_empty() || !contract.is_empty()) {
        return Err(error(
            "E_MEMORY",
            span,
            "SRAM cannot use M7 or first-edge startup contracts",
        ));
    }
    if let Some(&array) = arrays.first() {
        if arrays.len() != 1 || instances.len() != 1 {
            return Err(error("E_MEMORY", span, "expected one top-level array"));
        }
        l.memory(top, array)?;
    } else {
        for (i, (inst, path)) in instances.into_iter().enumerate() {
            // Parents supply direct clock identities before leaf inference.
            let result = if let Some(&array) = banks.get(&i) {
                l.sram(top, inst, array, srams.len(), limits)
                    .and_then(|(bank, merge)| {
                        srams.push(bank);
                        l.connections(inst, merge)
                    })
            } else {
                l.connections(inst, None).and_then(|()| l.processes(inst))
            };
            result.map_err(|mut e| {
                if !path.is_empty() {
                    e.notes
                        .push(format!("instance {}", path.trim_end_matches('.')))
                }
                e
            })?;
        }
    }
    let protected = l.cases.iter().flat_map(|case| {
        case.matches
            .iter()
            .copied()
            .chain(case.path.iter().map(|g| g.0))
    });
    let (net, removed) = l.builder.finish_pruning_dead_inputs(protected)?;
    sram::proof::check_bindings(&net, &srams)?;
    if !latches.is_empty() {
        latch::verify(&net, &latches, &l.gated_consumers)?;
    }
    let startup = if let Some((name, active)) = case_reset {
        let pin = top
            .ports
            .iter()
            .find(|p| p.name == name)
            .and_then(|p| l.controls.get(&p.signal))
            .copied()
            .ok_or_else(|| {
                error(
                    "E_RESET",
                    span,
                    "expected unsigned one-bit case reset input",
                )
            })?;
        if !net.module.cells.iter().any(|c| {
            matches!(&c.kind,C::Dff{reset:Some(r),..}
            if r.kind==ir::ResetKind::Async && r.rst==pin && r.active==active)
        }) {
            return Err(error(
                "E_RESET",
                span,
                "case reset must match an asynchronous reset and polarity",
            ));
        }
        Some((pin, active))
    } else {
        None
    };
    let case_invariants = cases::verify(&net, &l.cases, startup, limits)?;
    let memory_proof = if let Some(&array) = arrays.first() {
        let declaration = d.span(d.signal(array)?.span)?;
        Some(
            passes::BitLowerPass::default()
                .run_with_limits(&net, limits)
                .map_err(|mut e| {
                    e.span.get_or_insert_with(|| declaration.clone());
                    e
                })?
                .1,
        )
    } else {
        None
    };
    let mut proof_span = span;
    for (id, s) in init.iter().rev() {
        if !l.signals.get(id).is_some_and(|v| {
            net.module
                .cells
                .iter()
                .any(|c| matches!(c.kind,C::Dff{q,..} if q==v.id))
        }) {
            return Err(error("E_STATE", s, "initializer requires clocked state"));
        }
        proof_span = s;
    }
    if contract.is_empty() != init.is_empty() {
        return Err(error(
            "E_RESET",
            proof_span,
            "initialized state and first-edge qualification must be supplied together",
        ));
    }
    let mut bits = Map::<SignalId, Map<u32, (Wire, u32)>>::new();
    for (id, v) in l.signals {
        bits.insert(id, (0..v.ty.width).map(|i| (i, (v.id, i))).collect());
    }
    for (id, (_, vs)) in l.lanes {
        bits.insert(id, vs.into_iter().map(|(i, v)| (i, (v.id, 0))).collect());
    }
    if !removed.is_empty() {
        for lanes in bits.values_mut() {
            lanes.retain(|_, (wire, _)| !removed.contains(wire));
        }
        bits.retain(|_, lanes| !lanes.is_empty());
    }
    Ok((
        Hardware {
            net,
            latches,
            srams,
            case_invariants,
            bits,
            rows: l.rows,
            memory_proof,
        },
        proof_span.clone(),
    ))
}
impl Lower<'_> {
    fn ty(&self, id: TypeId) -> Result<Ty> {
        match self.d.ty(id)? {
            Type::Packed(p) => Ok(Ty {
                width: p.width(),
                signed: p.signed,
            }),
            Type::Array { span, .. } => Err(error(
                "E_MEMORY",
                self.d.span(*span)?,
                "expected packed value",
            )),
        }
    }
    fn wire(&mut self, name: String, ty: Ty, s: &SourceSpan) -> Result<Value> {
        Ok(Value {
            id: self
                .builder
                .add_signal(name, ty.width, ty.signed, Some(s.clone()))?,
            ty,
        })
    }
    fn cell(&mut self, kind: C, s: &SourceSpan) -> Result<()> {
        self.builder.add_cell(kind, Some(s.clone()))?;
        Ok(())
    }
    fn emit(&mut self, ty: Ty, s: &SourceSpan, make: impl FnOnce(Wire) -> C) -> Result<Value> {
        let v = self.wire(format!("$tmp{}", self.next), ty, s)?;
        self.next += 1;
        self.cell(make(v.id), s)?;
        Ok(v)
    }
    fn drive(&mut self, y: Wire, a: Value, s: &SourceSpan) -> Result<()> {
        self.cell(
            C::Unary {
                op: UnaryOp::Copy,
                a: a.id,
                y,
            },
            s,
        )
    }
    fn connections(&mut self, inst: &Instance, absorbed_merge: Option<usize>) -> Result<()> {
        for p in &inst.ports {
            if self.lanes.contains_key(&p.signal) {
                let s = self.d.span(p.span)?;
                let v = self.signals[&p.signal];
                let a = self.read_bits(p.signal, 0, v.ty, s)?;
                self.drive(v.id, a, s)?;
            }
        }
        for b in &inst.bindings {
            let s = self.d.span(b.span)?;
            let mut v = self.signals[&b.child_port];
            match &b.connection {
                Connection::Input(e) => {
                    if let X::Read(id) = self.d.expr(*e)?.kind {
                        if let Some(&ctrl) = self.controls.get(&id) {
                            self.controls.insert(b.child_port, ctrl);
                        }
                    }
                    let a = self.expr(*e, &Map::new())?;
                    self.drive(v.id, a, s)?;
                }
                Connection::Output {
                    target,
                    conversions,
                } => {
                    for step in conversions {
                        v = self.convert(v, *step, s)?;
                    }
                    self.assign(*target, v, s)?;
                }
            }
        }
        for (index, a) in inst.continuous.iter().enumerate() {
            if absorbed_merge == Some(index) {
                continue;
            }
            if self.gate_targets.remove(&a.target) {
                continue;
            }
            let v = self.expr(a.value, &Map::new())?;
            self.assign(a.target, v, self.d.span(a.span)?)?;
        }
        Ok(())
    }
    fn element_offset(&self, id: SignalId, index: ExprId) -> Result<u32> {
        let expr = self.d.expr(index)?;
        let span = self.d.span(expr.span)?;
        let X::Bits(c) = expr.kind else {
            return Err(error(
                "E_UNSUPPORTED",
                span,
                "structural array write requires a constant index",
            ));
        };
        let Type::Array {
            bounds, element, ..
        } = *self.d.ty(self.d.signal(id)?.ty)?
        else {
            unreachable!()
        };
        // Validation has proved that this constant fits the index domain.
        let bits = self.d.constant(c)?.bits();
        let mut value =
            i128::from_str_radix(bits, 2).map_err(|_| error("E_WIDTH", span, "invalid index"))?;
        if self.ty(expr.ty)?.signed && bits.starts_with('1') {
            value -= 1i128 << bits.len();
        }
        Ok(bounds.offset(value as i64)? as u32 * self.ty(element)?.width)
    }
    fn assign(&mut self, target: LvalueId, v: Value, s: &SourceSpan) -> Result<()> {
        for p in self.d.write_parts(target)? {
            if self.lanes.contains_key(&p.signal) {
                let start = p.target_offset
                    + match p.index {
                        Some(index) => self.element_offset(p.signal, index)?,
                        None => 0,
                    };
                for i in 0..p.width {
                    let bit = self.slice(v, p.rhs_offset + i, 1, s)?;
                    let lane = self.lane(p.signal, start + i)?;
                    self.drive(lane, bit, s)?;
                }
            } else {
                let dst = self.signals[&p.signal];
                let src = self.part(v, p.rhs_offset, dst.ty, s)?;
                self.drive(dst.id, src, s)?;
            }
        }
        Ok(())
    }
}
