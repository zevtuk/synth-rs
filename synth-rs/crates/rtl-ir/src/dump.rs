//! Diagnostic text in arena order. Stable local indices replace process-local
//! design tokens. All ordered lists retain their source order.
use crate::*;
use std::fmt::{self, Display, Formatter, Write};

macro_rules! labels {
    ($($id:ty => $prefix:literal),+) => {$(
        impl Display for $id {
            fn fmt(&self,f:&mut Formatter<'_>)->fmt::Result {
                write!(f,concat!($prefix,"{}"),self.0.index)
            }
        }
    )+};
}
labels!(TypeId=>"t",ConstantId=>"c",InstanceId=>"i",SignalId=>"s",ExprId=>"%",LvalueId=>"l",StmtId=>"b",ProcessId=>"p");

fn list<T: Display>(items: &[T]) -> String {
    items
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

impl Display for ExprKind {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        use ExprKind::*;
        match self {
            Bits(c) => write!(f, "bits {c}"),
            Read(id) => write!(f, "read {id}"),
            Convert(step, x) => write!(f, "{:?} {x}", step.op),
            Unary(op, x) => write!(f, "{op:?} {x}"),
            Binary(op, x, y) => write!(f, "{op:?} {x}, {y}"),
            Compare(op, x, y) => write!(f, "{op:?} {x}, {y}"),
            Choose {
                test,
                when_true,
                when_false,
            } => write!(f, "choose {test} ? {when_true} : {when_false}"),
            Concat(parts) => write!(f, "concat [{}]", list(parts)),
            Slice {
                base,
                offset,
                width,
            } => write!(f, "slice {base} offset={offset} width={width}"),
            Select {
                base,
                index,
                layout,
            } => write!(
                f,
                "select {base}[{index}] range=[{}:{}] stride={} width={} {:?}",
                layout.range.left,
                layout.range.right,
                layout.stride,
                layout.width,
                layout.direction
            ),
            Element { array, index } => write!(f, "{array}[{index}]"),
        }
    }
}

impl Display for Target {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Signal(id) => write!(f, "{id}"),
            Self::Slice {
                base,
                offset,
                width,
            } => write!(f, "slice {base} offset={offset} width={width}"),
            Self::Concat(ids) => write!(f, "concat [{}]", list(ids)),
            Self::Element { array, index } => write!(f, "{array}[{index}]"),
        }
    }
}

impl Display for StmtKind {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "empty"),
            Self::Call(body) => write!(f, "call {body}"),
            Self::Return => write!(f, "return"),
            Self::Block(ids) => write!(f, "block [{}]", list(ids)),
            Self::Assign {
                kind,
                target,
                value,
            } => {
                let op = match kind {
                    AssignmentKind::Blocking => "=",
                    AssignmentKind::Nonblocking => "<=",
                };
                write!(f, "{target} {op} {value}")
            }
            Self::If {
                test,
                then_stmt,
                otherwise,
            } => {
                write!(f, "if {test} then {then_stmt}")?;
                if let Some(other) = otherwise {
                    write!(f, " else {other}")?;
                }
                Ok(())
            }
            Self::CheckedCase {
                selector,
                arms,
                default,
                ..
            }
            | Self::Case {
                selector,
                arms,
                default,
            } => {
                if let Self::CheckedCase { check, .. } = self {
                    write!(f, "{check:?} ")?;
                }
                write!(f, "case {selector}")?;
                for arm in arms {
                    write!(f, " [{}] -> {}", list(&arm.patterns), arm.body)?;
                }
                if let Some(other) = default {
                    write!(f, " default -> {other}")?;
                }
                Ok(())
            }
        }
    }
}

impl ValidatedDesign {
    /// A human-readable snapshot, not a serialized interchange format.
    pub fn dump(&self) -> String {
        self.to_string()
    }
}

impl Display for ValidatedDesign {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let d = self.design();
        writeln!(f, "typed-rtl top={}", self.top())?;
        for (i, ty) in d.types.iter().enumerate() {
            write!(f, "t{i} = ")?;
            match ty {
                Type::Packed(p) => {
                    write!(f, "{}{}", if p.signed { "i" } else { "u" }, p.width())?;
                    for r in p.dimensions() {
                        write!(f, " [{}:{}]", r.left, r.right)?;
                    }
                    f.write_char('\n')?;
                }
                Type::Array {
                    element, bounds, ..
                } => writeln!(f, "array [{}:{}] of {element}", bounds.left, bounds.right)?,
            }
        }
        for (i, c) in d.constants.iter().enumerate() {
            writeln!(f, "c{i}: {} = {}", c.ty, c.bits())?;
        }
        for (i, inst) in d.instances.iter().enumerate() {
            write!(
                f,
                "i{i} = instance {:?} of {:?}",
                inst.name, inst.module_name
            )?;
            if let Some(parent) = inst.parent {
                write!(f, " parent={parent}")?;
            }
            f.write_char('\n')?;
            for &id in &inst.signals {
                let sig = &d.signals[id.0.index as usize];
                write!(f, "  {id}: {} {:?} {:?}", sig.ty, sig.kind, sig.name)?;
                if let Some(init) = sig.initializer {
                    write!(f, " init={init}")?;
                }
                f.write_char('\n')?;
            }
            for port in &inst.ports {
                writeln!(
                    f,
                    "  port {:?} {:?} {}",
                    port.direction, port.name, port.signal
                )?;
            }
            for binding in &inst.bindings {
                write!(f, "  bind {}", binding.child_port)?;
                match &binding.connection {
                    Connection::Input(x) => writeln!(f, " <- {x}")?,
                    Connection::Output {
                        target,
                        conversions,
                    } => {
                        for step in conversions {
                            write!(f, " -> {:?} {}", step.op, step.result)?;
                        }
                        writeln!(f, " -> {target}")?;
                    }
                }
            }
            for driver in &inst.continuous {
                writeln!(f, "  assign {} = {}", driver.target, driver.value)?;
            }
        }
        for (i, e) in d.expressions.iter().enumerate() {
            writeln!(f, "%{i}: {} = {}", e.ty, e.kind)?;
        }
        for (i, l) in d.targets.iter().enumerate() {
            writeln!(f, "l{i}: {} = {}", l.ty, l.kind)?;
        }
        for (i, b) in d.statements.iter().enumerate() {
            writeln!(f, "b{i} = {}", b.kind)?;
        }
        for (i, p) in d.processes.iter().enumerate() {
            write!(f, "p{i} in {} = {:?}", p.owner, p.kind)?;
            for ev in &p.events {
                write!(f, " {:?} {}", ev.edge, ev.signal)?;
            }
            writeln!(f, " body={}", p.body)?;
        }
        Ok(())
    }
}
