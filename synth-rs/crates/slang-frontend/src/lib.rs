//! Import one elaborated slang top. All hardware inference is in rtl-lower.
#![forbid(unsafe_code)]
#![cfg(feature = "slang")]
mod arrays;
mod buses;
mod calls;
mod connectivity;
mod control;
mod expression;
mod index;
mod operators;
mod profile;
use rtl_ir::{StmtKind as S, *};
use slang_sys::Node;
pub use slang_sys::Options;
use std::collections::{HashMap, HashSet};
type Result<T> = std::result::Result<T, IrError>;

/// Compile one buffer. An empty top requests a unique inferred root.
/// Foreign storage is released before returning the builder.
/// Call Design::finish to validate.
pub fn typed_rtl(path: &str, source: &str, top: &str) -> Result<Design> {
    project(&[(path, source)], top, &Options::default())
}

/// Import ordered sources with per-command compilation options.
pub fn project(sources: &[(&str, &str)], top: &str, options: &Options<'_>) -> Result<Design> {
    project_with_files(sources, top, options, |_, _| {})
}

/// Observe the source manager's resolved buffers before import, including includes.
pub fn project_with_files(
    sources: &[(&str, &str)],
    top: &str,
    options: &Options<'_>,
    mut observe: impl FnMut(&str, &[u8]),
) -> Result<Design> {
    let mut d = Design::new()?;
    let clean = profile::guarded_sources(sources, options)?;
    let buffers = sources
        .iter()
        .zip(&clean)
        .map(|((path, _), src)| (*path, src.as_str()))
        .collect::<Vec<_>>();
    let frontend = trace::enter("slang.compile", sources.len());
    let compilation =
        slang_sys::compile_project(&buffers, top, options).map_err(|msg| IrError {
            code: "E_UNSUPPORTED",
            layer: "slang",
            message: msg.into(),
            notes: vec![],
            span: None,
        })?;
    drop(frontend);
    let _import = trace::enter("slang.import", compilation.files.len());
    let files = compilation
        .files
        .iter()
        .map(|(path, text)| {
            observe(path, text);
            d.add_file(path, text)
        })
        .collect::<Result<Vec<_>>>()?;
    let mut import = Import {
        d,
        files,
        signals: HashMap::new(),
        inputs: HashSet::new(),
        guards: Vec::new(),
        nonzero: Vec::new(),
        loops: vec![],
        unrolling: false,
        calls: calls::Context::default(),
        expansions: 0,
    };
    let start = import.d.add_span(import.files[0], 0, 0)?;
    let mut root = compilation.root;
    if root.tag != "instance" {
        let mut err = import.unsupported(&root);
        err.message = root.text;
        if err.span.is_none() {
            err.span = Some(import.d.span(start)?.clone())
        }
        if err.message.ends_with("limit") {
            err.code = "E_LIMIT";
        }
        if root.tag == "error" {
            err.code = "E_SLANG";
        }
        return Err(err);
    }
    import.interfaces(&mut root)?;
    if options.settled {
        import.observe(&mut root, &[])?;
    }
    import.buses(&mut root, &Default::default())?;
    import.images(&mut root, &compilation.files)?;
    import.normalize_arrays(&mut root)?;
    discard_dead_initializers(&mut root);
    import.instance(&root, None, "")?;
    Ok(import.d)
}
// Some designs initialize private lint sinks from runtime pins. Only discard
// a pure expression when no port, read or assignment refers to its symbol.
fn discard_dead_initializers(root: &mut Node) {
    fn pure(n: &Node) -> bool {
        matches!(
            n.tag.as_str(),
            "ref" | "bits" | "binary" | "unary" | "convert" | "cast"
        ) && n.children.iter().all(pure)
    }
    fn visit(n: &Node, used: &mut HashSet<String>) {
        if matches!(n.tag.as_str(), "ref" | "in" | "out") {
            used.insert(n.text.clone());
        }
        for child in &n.children {
            visit(child, used);
        }
    }
    fn strip(n: &mut Node, used: &HashSet<String>) {
        if n.tag == "var"
            && !used.contains(&n.text)
            && matches!(&n.children[..],[e] if e.tag!="bits" && pure(e))
        {
            n.children.clear();
        }
        for child in &mut n.children {
            strip(child, used);
        }
    }
    let mut used = HashSet::new();
    visit(root, &mut used);
    strip(root, &used);
}
struct Import {
    d: Design,
    files: Vec<FileId>,
    // Only during import. All downstream reads use checked IDs.
    signals: HashMap<String, SignalId>,
    inputs: HashSet<SignalId>,
    guards: Vec<(SignalId, i128, i128)>,
    nonzero: Vec<SignalId>,
    loops: Vec<control::Flags>,
    unrolling: bool,
    calls: calls::Context,
    expansions: usize,
}
impl Import {
    fn span(&mut self, n: &Node) -> Result<SpanId> {
        let file = self.files.get(n.file).copied().ok_or_else(|| IrError {
            code: "E_SPAN",
            layer: "slang",
            message: "invalid source file index".into(),
            notes: vec![],
            span: None,
        })?;
        self.d.add_span(file, n.start, n.end)
    }
    fn unsupported(&mut self, n: &Node) -> IrError {
        let span = self.span(n).and_then(|s| self.d.span(s).cloned()).ok();
        IrError {
            code: "E_UNSUPPORTED",
            layer: "slang",
            message: format!("{} {}", n.tag, n.text),
            notes: vec![],
            span,
        }
    }
    fn signal(&mut self, n: &Node) -> Result<SignalId> {
        self.signals
            .get(&n.text)
            .copied()
            .ok_or_else(|| self.unsupported(n))
    }
    fn ty(&mut self, n: &Node, s: SpanId) -> Result<TypeId> {
        let dims: Vec<_> = n
            .ranges
            .iter()
            .map(|&(l, r)| Range {
                left: l.into(),
                right: r.into(),
            })
            .collect();
        let el = self
            .d
            .add_packed(n.width, n.signed, &dims[n.unpacked..], s)?;
        if n.unpacked != 0 {
            self.d.add_array(el, dims[0], s)
        } else {
            Ok(el)
        }
    }
    fn instance(&mut self, n: &Node, parent: Option<InstanceId>, prefix: &str) -> Result<()> {
        let span = self.span(n)?;
        let name = n
            .text
            .strip_prefix(prefix)
            .ok_or_else(|| self.unsupported(n))?;
        let owner = self
            .d
            .add_instance(parent, name, &n.children[0].text, span)?;
        let path = format!("{}.", n.text);
        let members = &n.children[1..];
        for m in members
            .iter()
            .filter(|m| matches!(m.tag.as_str(), "var" | "net"))
        {
            let span = self.span(m)?;
            let ty = self.ty(m, span)?;
            let name = m
                .text
                .strip_prefix(&path)
                .ok_or_else(|| self.unsupported(m))?;
            let (kind, init) = if m.tag == "var" {
                (
                    SignalKind::Variable,
                    m.children.first().map(|e| self.expr(e)).transpose()?,
                )
            } else {
                (SignalKind::Net, None)
            };
            let id = self.d.add_signal(owner, name, kind, ty, init, span)?;
            if self.signals.insert(m.text.clone(), id).is_some() {
                return Err(self.unsupported(m));
            }
        }
        for p in members
            .iter()
            .filter(|m| matches!(m.tag.as_str(), "in" | "out"))
        {
            let span = self.span(p)?;
            let signal = self.signal(p)?;
            let direction = if p.tag == "in" {
                self.inputs.insert(signal);
                PortDirection::Input
            } else {
                PortDirection::Output
            };
            let name = self.d.signal(signal)?.name.clone();
            self.d.add_port(
                owner,
                Port {
                    name,
                    direction,
                    signal,
                    span,
                },
            )?;
            if let Some(parent) = parent {
                let actual = &p.children[0];
                let span = self.span(actual)?;
                let connection = if direction == PortDirection::Input {
                    Connection::Input(self.external_expr(parent, actual, None)?)
                } else {
                    let target = self.target(actual)?;
                    let conversions = self.steps(
                        self.d.signal(signal)?.ty,
                        self.d.lvalue(target)?.ty,
                        false,
                        span,
                    )?;
                    Connection::Output {
                        target,
                        conversions,
                    }
                };
                self.d.bind(
                    parent,
                    Binding {
                        child_port: signal,
                        connection,
                        span,
                    },
                )?;
            }
        }
        for m in members {
            let span = self.span(m)?;
            match m.tag.as_str() {
                "instance" => self.instance(m, Some(owner), &path)?,
                "gate" => self.gate(owner, m, span)?,
                "process" => self.process(owner, m, span)?,
                "assign" | "net" if !m.children.is_empty() => {
                    let (target, rhs) = if m.tag == "net" {
                        let id = self.signal(m)?;
                        (
                            self.d
                                .add_lvalue(self.d.signal(id)?.ty, Target::Signal(id), span)?,
                            &m.children[0],
                        )
                    } else {
                        (self.target(&m.children[0])?, &m.children[1])
                    };
                    let value = self.external_expr(owner, rhs, Some(target))?;
                    self.d.add_continuous(
                        owner,
                        Continuous {
                            target,
                            value,
                            span,
                        },
                    )?;
                }
                "var" | "net" | "in" | "out" => {}
                _ => return Err(self.unsupported(m)),
            }
        }
        Ok(())
    }
    fn process(&mut self, owner: InstanceId, n: &Node, span: SpanId) -> Result<()> {
        let kind = match n.text.as_str() {
            "AlwaysFF" => ProcessKind::AlwaysFF,
            "Always" => ProcessKind::EdgeAlways,
            "AlwaysLatch" => ProcessKind::AlwaysLatch,
            "AlwaysComb" => ProcessKind::AlwaysComb,
            "Wildcard" => ProcessKind::Wildcard,
            _ => return Err(self.unsupported(n)),
        };
        let (body, controls) = n.children.split_last().unwrap();
        let mut events = vec![];
        for ev in controls {
            let a = &ev.children[0];
            if a.tag != "ref" {
                return Err(self.unsupported(a));
            }
            let edge = if ev.text == "PosEdge" {
                Edge::Posedge
            } else {
                Edge::Negedge
            };
            events.push(Event {
                edge,
                span: self.span(ev)?,
                signal: self.signal(a)?,
            });
        }
        self.calls.owner = Some(owner);
        let body = self.statement(owner, body)?;
        self.calls.owner = None;
        self.d.add_process(Process {
            owner,
            kind,
            events,
            body,
            span,
        })?;
        Ok(())
    }
    fn statement_inner(&mut self, owner: InstanceId, n: &Node) -> Result<StmtId> {
        let span = self.span(n)?;
        let a = &n.children;
        let kind = match n.tag.as_str() {
            "empty" => S::Empty,
            "task" => return self.call(owner, n, None).map(|(body, _)| body),
            "return" => return self.return_stmt(owner, n, span),
            "block" => return self.sequence(owner, a, span),
            "loop" => {
                let outer = self.unrolling;
                self.unrolling = true;
                let result = self.unroll(owner, n, span);
                self.unrolling = outer;
                return result;
            }
            "break" | "continue" => return self.jump(owner, n, span),
            "local" => return self.local(owner, n, span),
            "assign" | "nba" => {
                let kind = if n.tag == "nba" {
                    AssignmentKind::Nonblocking
                } else {
                    AssignmentKind::Blocking
                };
                if kind == AssignmentKind::Blocking && a[1].tag == "function_out" {
                    let target = self.target(&a[0])?;
                    return self.call(owner, &a[1], Some(target)).map(|(body, _)| body);
                }
                if a[0].tag == "concat" {
                    let mut dests = Vec::new();
                    self.destinations(&a[0], &mut dests)?;
                    let value = self.expr(&a[1])?;
                    return self.d.packed_assignment(
                        owner,
                        kind,
                        dests,
                        value,
                        span,
                        &mut self.expansions,
                    );
                }
                if let Some(stmt) = self.indexed_write(owner, &a[0], &a[1], kind, span)? {
                    return Ok(stmt);
                }
                let target = self.target(&a[0])?;
                S::Assign {
                    target,
                    value: self.assignment_value(target, &a[1])?,
                    kind,
                }
            }
            "if" => {
                self.check_if(n)?;
                // Slang folds the guard separately for each iteration. Resolve
                // it before constructing any selects in the inactive branch.
                if self.unrolling && n.text == "None" && a[0].tag == "bits" {
                    return match a.get(if a[0].text.contains('1') { 1 } else { 2 }) {
                        Some(branch) => self.statement(owner, branch),
                        None => self.d.add_stmt(owner, S::Empty, span),
                    };
                }
                let test = self.truth(&a[0])?;
                S::If {
                    test,
                    then_stmt: self.branch(test, true, |i| i.statement(owner, &a[1]))?,
                    otherwise: a
                        .get(2)
                        .map(|b| self.branch(test, false, |i| i.statement(owner, b)))
                        .transpose()?,
                }
            }
            "case" => {
                let selector = self.expr(&a[0])?;
                let mut default = None;
                let mut arms = vec![];
                for group in &a[1..] {
                    if group.tag == "arm" {
                        let mut patterns = vec![];
                        for label in &group.children[1..] {
                            self.case_label(selector, label, &mut patterns)?;
                        }
                        arms.push(Arm {
                            patterns,
                            span: self.span(group)?,
                            body: self.statement(owner, &group.children[0])?,
                        });
                    } else {
                        default = Some(self.statement(owner, group)?);
                    }
                }
                if let Some(check) = self.check_case(n, selector, &arms, default.is_some())? {
                    S::CheckedCase {
                        check,
                        selector,
                        arms,
                        default,
                    }
                } else {
                    S::Case {
                        selector,
                        default,
                        arms,
                    }
                }
            }
            _ => return Err(self.unsupported(n)),
        };
        self.d.add_stmt(owner, kind, span)
    }
}
