//! Source-ordered procedural trees. A statement has at most one parent.
//! Construction checks timing forms without classifying an edge as a reset.
use crate::{
    error, insert, Design, Edge, ExprId, ExprKind, InstanceId, LvalueId, ProcessId, Result,
    SignalId, SpanId, StmtId,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignmentKind {
    Blocking,
    Nonblocking,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessKind {
    AlwaysComb,
    AlwaysLatch,
    Wildcard,
    AlwaysFF,
    EdgeAlways,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Event {
    pub edge: Edge,
    pub signal: SignalId,
    pub span: SpanId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Process {
    pub owner: InstanceId,
    pub kind: ProcessKind,
    pub events: Vec<Event>,
    pub body: StmtId,
    pub span: SpanId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arm {
    pub patterns: Vec<ExprId>,
    pub body: StmtId,
    pub span: SpanId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseCheck {
    Unique,
    Unique0,
    Priority,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StmtKind {
    Empty,
    /// An expanded automatic body. A return exits only this frame.
    Call(StmtId),
    Return,
    Block(Vec<StmtId>),
    Assign {
        kind: AssignmentKind,
        target: LvalueId,
        value: ExprId,
    },
    If {
        test: ExprId,
        then_stmt: StmtId,
        otherwise: Option<StmtId>,
    },
    /// Runtime labels require a proof before publishing word hardware.
    CheckedCase {
        check: CaseCheck,
        selector: ExprId,
        arms: Vec<Arm>,
        default: Option<StmtId>,
    },
    Case {
        selector: ExprId,
        arms: Vec<Arm>,
        default: Option<StmtId>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stmt {
    pub owner: InstanceId,
    pub kind: StmtKind,
    pub span: SpanId,
    pub(crate) attached: bool,
    // First assignment of each kind, for diagnostics when attaching the root.
    returns: bool,
    blocking: Option<SpanId>,
    nonblocking: Option<SpanId>,
}

impl Design {
    /// Check the complete two-state domain before using an implicit fallback.
    pub fn case_covers(&self, selector: ExprId, arms: &[Arm]) -> Result<bool> {
        let mut covered = std::collections::HashSet::new();
        let mut domain = selector;
        // Undo widening steps in reverse so unreachable labels cannot
        // fill a coverage gap, even across mixed extension chains.
        let mut extensions = vec![];
        while let ExprKind::Convert(step, a) = self.expr(domain)?.kind {
            if step.op == crate::Conversion::Truncate {
                break;
            }
            if step.op != crate::Conversion::Reinterpret {
                extensions.push((
                    self.value_type(a)?.width() as usize,
                    step.op == crate::Conversion::SignExtend,
                ));
            }
            domain = a;
        }
        let width = self.value_type(domain)?.width();
        for arm in arms {
            for &pat in &arm.patterns {
                if let ExprKind::Bits(c) = self.expr(pat)?.kind {
                    let mut bits = self.constant(c)?.bits();
                    if bits.len() != self.value_type(selector)?.width() as usize {
                        return Ok(false);
                    }
                    if extensions.iter().all(|&(w, sign)| {
                        if w > bits.len() {
                            return false;
                        }
                        let (hi, lo) = bits.split_at(bits.len() - w);
                        bits = lo;
                        let pad = if sign && lo.starts_with('1') {
                            b'1'
                        } else {
                            b'0'
                        };
                        hi.bytes().all(|b| b == pad)
                    }) {
                        covered.insert(bits);
                    }
                }
            }
        }
        Ok(1usize.checked_shl(width) == Some(covered.len()))
    }

    pub fn stmt(&self, id: StmtId) -> Result<&Stmt> {
        self.get(&self.statements, id.0, "statement")
    }

    pub fn process(&self, id: ProcessId) -> Result<&Process> {
        self.get(&self.processes, id.0, "process")
    }

    pub fn add_stmt(&mut self, owner: InstanceId, kind: StmtKind, span: SpanId) -> Result<StmtId> {
        self.instance(owner)?;
        let s = self.span(span)?;
        let mut children = Vec::new();
        let mut writes = vec![];
        let (mut blocking, mut nonblocking) = (None, None);
        let mut returns = matches!(kind, StmtKind::Return);
        match &kind {
            StmtKind::Empty | StmtKind::Return => {}
            StmtKind::Call(body) => children.push(*body),
            StmtKind::Block(items) => children.extend_from_slice(items),
            StmtKind::Assign {
                kind,
                target,
                value,
            } => {
                writes = self.local_target(owner, *target, true, s)?;
                self.check_assignment(*target, *value)?;
                let mut storage = false;
                for part in &writes {
                    if self.signal(part.signal)?.kind == crate::SignalKind::Temporary {
                        if *kind != AssignmentKind::Blocking {
                            return Err(error(
                                "E_STATE",
                                "temporary requires blocking assignment",
                                Some(s),
                            ));
                        }
                    } else {
                        storage = true;
                    }
                }
                match kind {
                    AssignmentKind::Blocking if !storage => {}
                    AssignmentKind::Blocking => blocking = Some(span),
                    AssignmentKind::Nonblocking => nonblocking = Some(span),
                }
            }
            StmtKind::If {
                test,
                then_stmt,
                otherwise,
            } => {
                self.local_expr(owner, *test, s)?;
                self.value_type(*test)?.expect_value(1, false, s)?;
                children.push(*then_stmt);
                children.extend(otherwise);
            }
            StmtKind::CheckedCase {
                selector,
                arms,
                default,
                ..
            }
            | StmtKind::Case {
                selector,
                arms,
                default,
            } => {
                if matches!(kind, StmtKind::CheckedCase { .. }) && arms.is_empty() {
                    return Err(error("E_STATE", "checked case requires an arm", Some(s)));
                }
                self.local_expr(owner, *selector, s)?;
                let ty = self.value_type(*selector)?;
                for arm in arms {
                    let origin = self.span(arm.span)?;
                    if arm.patterns.is_empty() {
                        return Err(error("E_STATE", "empty case pattern list", Some(origin)));
                    }
                    for &pattern in &arm.patterns {
                        let p = self.expr(pattern)?;
                        if matches!(kind, StmtKind::CheckedCase { .. }) {
                            self.local_expr(owner, pattern, origin)?;
                        } else if !matches!(p.kind, ExprKind::Bits(_)) {
                            return Err(error(
                                "E_UNSUPPORTED",
                                "case pattern must be a folded constant",
                                Some(self.span(p.span)?),
                            ));
                        }
                        self.value_type(pattern)?.matches_value(ty, origin)?;
                    }
                    children.push(arm.body);
                }
                children.extend(default);
            }
        }
        // Validate every edge before claiming any child. A rejected parent
        // leaves its inputs available for a corrected construction.
        let mut seen = std::collections::HashSet::new();
        for &id in &children {
            let child = self.stmt(id)?;
            if child.owner != owner {
                return Err(error("E_HIER", "nonlocal statement", Some(s)));
            }
            if child.attached || !seen.insert(id) {
                return Err(error("E_STATE", "statement already has a parent", Some(s)));
            }
            returns |= child.returns;
            blocking = blocking.or(child.blocking);
            nonblocking = nonblocking.or(child.nonblocking);
        }
        if matches!(kind, StmtKind::Call(_)) {
            if blocking.is_some() || nonblocking.is_some() {
                return Err(error(
                    "E_UNSUPPORTED",
                    "call may only write its local values",
                    Some(s),
                ));
            }
            returns = false;
        }
        let stmt = Stmt {
            returns,
            owner,
            kind,
            span,
            attached: false,
            blocking,
            nonblocking,
        };
        let id = StmtId(insert(self.owner, &mut self.statements, stmt)?);
        self.record_writes(writes);
        for child in children {
            self.statements[child.0.index as usize].attached = true;
        }
        Ok(id)
    }

    pub fn add_process(&mut self, process: Process) -> Result<ProcessId> {
        let Process {
            owner,
            kind,
            body,
            span,
            ..
        } = process;
        self.instance(owner)?;
        let s = self.span(span)?;
        let root = self.stmt(body)?;
        if root.owner != owner {
            return Err(error("E_HIER", "nonlocal process body", Some(s)));
        }
        if root.returns {
            return Err(error("E_STATE", "return outside a call", Some(s)));
        }
        if root.attached {
            return Err(error("E_STATE", "process body already attached", Some(s)));
        }
        let clocked = matches!(kind, ProcessKind::AlwaysFF | ProcessKind::EdgeAlways);
        let events = &process.events;
        if clocked {
            if !(1..=2).contains(&events.len()) {
                return Err(error("E_CLOCK", "expected one or two edge events", Some(s)));
            }
            for event in events {
                let origin = self.span(event.span)?;
                let sig = self.signal(event.signal)?;
                if sig.owner != owner || sig.kind == crate::SignalKind::Temporary {
                    return Err(error("E_HIER", "nonlocal event signal", Some(origin)));
                }
                self.ty(sig.ty)?
                    .packed(origin)?
                    .expect_value(1, false, origin)?;
            }
            if events.len() == 2 && events[0].signal == events[1].signal {
                return Err(error("E_CLOCK", "event signals must be distinct", Some(s)));
            }
        } else if !events.is_empty() {
            return Err(error(
                "E_CLOCK",
                "combinational process has explicit events",
                Some(s),
            ));
        }
        let incompatible = if clocked {
            root.blocking
        } else if kind == ProcessKind::AlwaysLatch {
            // Single guarded updates preserve either scheduling form.
            None
        } else {
            root.nonblocking
        };
        if let Some(at) = incompatible {
            let msg = if clocked {
                "clocked processes require nonblocking assignments"
            } else {
                "combinational processes require blocking assignments"
            };
            return Err(error("E_STATE", msg, Some(self.span(at)?)));
        }
        let id = ProcessId(insert(self.owner, &mut self.processes, process)?);
        self.statements[body.0.index as usize].attached = true;
        self.instances[owner.0.index as usize].processes.push(id);
        Ok(id)
    }
}
