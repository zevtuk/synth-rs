//! Import one elaborated slang top. All hardware inference is in rtl-lower.
#![forbid(unsafe_code)]
#![cfg(feature = "slang")]
mod expression;
use rtl_ir::{StmtKind as S, *};
use slang_sys::Node;
use std::collections::HashMap;
type Result<T> = std::result::Result<T, IrError>;

/// Compile one buffer. An empty top requests a unique inferred root.
/// Foreign storage is released before returning the builder.
/// Call Design::finish to validate.
pub fn typed_rtl(path: &str, source: &str, top: &str) -> Result<Design> {
    let mut d = Design::new()?;
    let file = d.add_file(path, source.as_bytes())?;
    let mut import = Import {
        d,
        file,
        signals: HashMap::new(),
    };
    let start = import.d.add_span(file, 0, 0)?;
    let root = slang_sys::compile(source, top).map_err(|msg| IrError {
        code: "E_UNSUPPORTED",
        layer: "slang",
        message: msg.into(),
        notes: vec![],
        span: import.d.span(start).ok().cloned(),
    })?;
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
    import.instance(&root, None, "")?;
    Ok(import.d)
}
struct Import {
    d: Design,
    file: FileId,
    // Only during import. All downstream reads use checked IDs.
    signals: HashMap<String, SignalId>,
}
impl Import {
    fn span(&mut self, n: &Node) -> Result<SpanId> {
        self.d.add_span(self.file, n.start, n.end)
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
            .add_packed(n.width, n.signed, &dims[usize::from(n.array)..], s)?;
        if n.array {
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
                    Connection::Input(self.expr(actual)?)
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
                    let value = self.expr(rhs)?;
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
        let body = self.statement(owner, body)?;
        self.d.add_process(Process {
            owner,
            kind,
            events,
            body,
            span,
        })?;
        Ok(())
    }
    fn statement(&mut self, owner: InstanceId, n: &Node) -> Result<StmtId> {
        let span = self.span(n)?;
        let a = &n.children;
        let kind = match n.tag.as_str() {
            "empty" => S::Empty,
            "block" => S::Block(
                a.iter()
                    .map(|b| self.statement(owner, b))
                    .collect::<Result<_>>()?,
            ),
            "assign" | "nba" => S::Assign {
                target: self.target(&a[0])?,
                value: self.expr(&a[1])?,
                kind: if n.tag == "nba" {
                    AssignmentKind::Nonblocking
                } else {
                    AssignmentKind::Blocking
                },
            },
            "if" => S::If {
                test: self.truth(&a[0])?,
                then_stmt: self.statement(owner, &a[1])?,
                otherwise: a.get(2).map(|b| self.statement(owner, b)).transpose()?,
            },
            "case" => {
                let selector = self.expr(&a[0])?;
                let mut default = None;
                let mut arms = vec![];
                for group in &a[1..] {
                    if group.tag == "arm" {
                        let patterns = group.children[1..]
                            .iter()
                            .map(|p| self.expr(p))
                            .collect::<Result<_>>()?;
                        arms.push(Arm {
                            patterns,
                            span: self.span(group)?,
                            body: self.statement(owner, &group.children[0])?,
                        });
                    } else {
                        default = Some(self.statement(owner, group)?);
                    }
                }
                S::Case {
                    selector,
                    default,
                    arms,
                }
            }
            _ => return Err(self.unsupported(n)),
        };
        self.d.add_stmt(owner, kind, span)
    }
}
