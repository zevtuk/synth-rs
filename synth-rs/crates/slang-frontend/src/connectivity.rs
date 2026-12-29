//! Normalize statically bound interface members into ordinary directional ports.
use super::*;
use std::collections::BTreeMap;
impl Import {
    pub(super) fn interfaces(&mut self, module: &mut Node) -> Result<()> {
        let mut views = BTreeMap::new();
        let prefix = format!("{}.", module.text);
        for m in &mut module.children {
            if m.tag == "instance" {
                self.interfaces(m)?;
                for port in &mut m.children {
                    if matches!(port.tag.as_str(), "in" | "out" | "inout") {
                        for actual in &mut port.children {
                            self.view(actual, &prefix, &mut views)?;
                        }
                    }
                }
            } else if !matches!(m.tag.as_str(), "in" | "out" | "inout") {
                self.view(m, &prefix, &mut views)?;
            }
        }
        for (_, (mut port, actual)) in views {
            let mut decl = port.clone();
            decl.tag = actual.tag.strip_prefix("view_io_").unwrap_or("var").into();
            port.children.push(actual);
            module.children.extend([decl, port]);
        }
        Ok(())
    }
    fn view(
        &mut self,
        n: &mut Node,
        prefix: &str,
        views: &mut BTreeMap<String, (Node, Node)>,
    ) -> Result<()> {
        if matches!(n.tag.as_str(), "view_expr" | "view_alias") {
            // Route the leaves through the same checked proxies as direct
            // views. Keep the expression's elaborated sizing and selects.
            fn inputs(n: &mut Node) {
                if n.tag == "ref" {
                    n.tag = "view_in".into();
                }
                for child in &mut n.children {
                    inputs(child);
                }
            }
            let mut expr = n.children.remove(0);
            if n.tag == "view_alias" {
                if expr.tag != "ref" {
                    return Err(self.unsupported(n));
                }
                expr.tag = "view_out".into();
            } else {
                inputs(&mut expr);
            }
            *n = expr;
        }
        if matches!(n.tag.as_str(), "view_in" | "view_out") || n.tag.starts_with("view_io_") {
            if !n.text.starts_with(prefix) {
                let dir = match n.tag.as_str() {
                    "view_in" => "in",
                    "view_out" => "out",
                    _ => "inout",
                };
                let mut port = n.clone();
                port.text = format!("{prefix}$interface${}", n.text);
                port.tag = dir.into();
                if let Some((previous, _)) = views.get(&n.text) {
                    if previous.tag != dir
                        || previous.width != n.width
                        || previous.signed != n.signed
                    {
                        return Err(self.unsupported(n));
                    }
                } else {
                    views.insert(n.text.clone(), (port.clone(), n.clone()));
                }
                n.text = port.text;
            }
            n.tag = "ref".into();
        }
        for c in &mut n.children {
            self.view(c, prefix, views)?;
        }
        Ok(())
    }
    pub(super) fn gate(&mut self, owner: InstanceId, n: &Node, span: SpanId) -> Result<()> {
        use BinaryOp as B;
        use ExprKind as X;
        let (op, invert) = match n.text.as_str() {
            "and" => (Some(B::And), false),
            "nand" => (Some(B::And), true),
            "or" => (Some(B::Or), false),
            "nor" => (Some(B::Or), true),
            "xor" => (Some(B::Xor), false),
            "xnor" => (Some(B::Xor), true),
            "buf" => (None, false),
            "not" => (None, true),
            _ => return Err(self.unsupported(n)),
        };
        let args = &n.children;
        if args.len() < 2 || (op.is_none() && args.len() != 2) || args.iter().any(|a| a.width != 1)
        {
            return Err(self.unsupported(n));
        }
        let target = self.target(&args[0])?;
        let bit = self.d.add_packed(1, false, &[], span)?;
        let mut value = self.expr(&args[1])?;
        if let Some(op) = op {
            for a in &args[2..] {
                let rhs = self.expr(a)?;
                value = self.d.add_expr(bit, X::Binary(op, value, rhs), span)?;
            }
        }
        if invert {
            value = self.d.add_expr(bit, X::Unary(UnaryOp::Not, value), span)?;
        }
        self.d.add_continuous(
            owner,
            Continuous {
                target,
                value,
                span,
            },
        )
    }
}
