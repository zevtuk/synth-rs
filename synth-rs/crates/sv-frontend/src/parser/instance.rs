use super::Parser;
use crate::{ast::*, ParseError};

impl<'a> Parser<'a> {
    pub(super) fn instance(&mut self) -> Result<Instance<'a>, ParseError> {
        let module_name = self.name()?;
        let params = if self.eat("#") {
            self.connections()?
        } else {
            Vec::new()
        };
        let instance_name = self.name()?;
        if self.peek().text == "[" {
            return Err(self.unsupported("instance arrays are unsupported"));
        }
        let connections = self.connections()?;
        if self.peek().text == "," {
            return Err(self.unsupported("use one instance per declaration"));
        }
        self.expect(";")?;
        let span = self.through_previous(module_name.span.clone());
        Ok(Instance {
            module_name,
            instance_name,
            params,
            connections,
            span,
        })
    }

    // Overrides and ports choose their connection style independently.
    fn connections(&mut self) -> Result<Vec<Connection<'a>>, ParseError> {
        self.expect("(")?;
        let mut entries = Vec::new();
        if self.eat(")") {
            return Ok(entries);
        }
        let named = self.peek().text == ".";
        loop {
            let start = self.peek().span.clone();
            if matches!(self.peek().text, "," | ")") {
                return Err(self.unsupported("empty connection entries are unsupported"));
            }
            if (self.peek().text == ".") != named {
                return Err(self.expected(if named {
                    "named connection"
                } else {
                    "ordered connection"
                }));
            }
            let name = if named {
                self.bump();
                if self.peek().text == "*" {
                    return Err(self.unsupported("wildcard connections are unsupported"));
                }
                let name = self.name()?;
                if matches!(self.peek().text, "," | ")") {
                    return Err(self.unsupported("implicit connections are unsupported"));
                }
                self.expect("(")?;
                if self.peek().text == ")" {
                    return Err(self.unsupported("open connections are unsupported"));
                }
                Some(name)
            } else {
                None
            };
            let value = self.expression()?;
            if named {
                self.expect(")")?;
            }
            entries.push(Connection {
                name,
                value,
                span: self.through_previous(start),
            });
            if !self.eat(",") {
                break;
            }
        }
        self.expect(")")?;
        Ok(entries)
    }
}
