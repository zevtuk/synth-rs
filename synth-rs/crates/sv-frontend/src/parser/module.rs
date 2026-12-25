use super::Parser;
use crate::{ast::*, ParseError, SourceSpan, TokenKind};

impl<'a> Parser<'a> {
    pub(super) fn source_file(&mut self) -> Result<SourceFile<'a>, ParseError> {
        let path = self.peek().span.file.clone();
        let mut items = vec![];
        while self.peek().kind != TokenKind::Eof {
            match self.peek().text {
                "module" => {
                    let module = self.module()?;
                    items.push(Spanned {
                        span: module.span.clone(),
                        kind: FileItemKind::Module(module),
                    });
                }
                "parameter" | "localparam" => {
                    for param in self.parameters(false)? {
                        items.push(Spanned {
                            span: param.span.clone(),
                            kind: FileItemKind::Parameter(param),
                        });
                    }
                }
                _ if self.peek().kind == TokenKind::Timescale => {
                    let token = self.bump();
                    items.push(Spanned {
                        span: token.span,
                        kind: FileItemKind::Timescale(token.text),
                    });
                }
                _ => {
                    return Err(
                        self.expected("module, parameter, localparam or timescale directive")
                    )
                }
            }
        }
        let span = SourceSpan {
            file: path.clone(),
            start: 0,
            end: self.peek().span.end,
            line: 1,
            column: 1,
        };
        Ok(SourceFile { path, items, span })
    }

    fn module(&mut self) -> Result<ModuleDecl<'a>, ParseError> {
        let start = self.bump().span;
        let name = self.name()?;
        let mut params = vec![];
        if self.eat("#") {
            self.expect("(")?;
            if !self.eat(")") {
                params = self.parameters(true)?;
                self.expect(")")?;
            }
        }
        let ports = self.ports()?;
        self.expect(";")?;
        let mut items = vec![];
        while !self.eat("endmodule") {
            self.module_item(&mut items, 0)?;
        }
        Ok(ModuleDecl {
            name,
            params,
            ports,
            items,
            span: self.through_previous(start),
        })
    }

    pub(super) fn module_item(
        &mut self,
        items: &mut Vec<ModuleItem<'a>>,
        depth: usize,
    ) -> Result<(), ParseError> {
        // Keep nonrecursive declarations out of the generate recursion stack.
        if matches!(self.peek().text, "generate" | "for" | "if") {
            let generate = self.generate(depth)?;
            items.push(Spanned {
                span: generate.span.clone(),
                kind: ModuleItemKind::Generate(Box::new(generate)),
            });
            Ok(())
        } else {
            self.leaf_item(items)
        }
    }

    fn leaf_item(&mut self, items: &mut Vec<ModuleItem<'a>>) -> Result<(), ParseError> {
        match self.peek().text {
            "wire" | "logic" | "reg" => {
                for net in self.nets()? {
                    items.push(Spanned {
                        span: net.span.clone(),
                        kind: ModuleItemKind::Net(net),
                    });
                }
            }
            "parameter" | "localparam" => {
                for param in self.parameters(false)? {
                    items.push(Spanned {
                        span: param.span.clone(),
                        kind: ModuleItemKind::Parameter(param),
                    });
                }
            }
            "assign" => {
                let start = self.bump().span;
                if self.peek().text == "#" {
                    return Err(self.unsupported("continuous assignment delays are unsupported"));
                }
                let lhs = self.lvalue()?;
                self.expect("=")?;
                let rhs = self.assignment_rhs()?;
                self.expect(";")?;
                let span = self.through_previous(start);
                let assign = ContinuousAssign {
                    lhs,
                    rhs,
                    span: span.clone(),
                };
                items.push(Spanned {
                    span,
                    kind: ModuleItemKind::Assign(assign),
                });
            }
            "always_ff" | "always_comb" => {
                let process = self.process()?;
                items.push(Spanned {
                    span: process.span.clone(),
                    kind: ModuleItemKind::Always(process),
                });
            }
            "genvar" => {
                let mut start = self.bump().span;
                loop {
                    let name = self.name()?;
                    items.push(Spanned {
                        span: self.through_previous(start),
                        kind: ModuleItemKind::Genvar(name),
                    });
                    if !self.eat(",") {
                        break;
                    }
                    start = self.peek().span.clone();
                }
                self.expect(";")?;
            }
            _ if self.peek().kind == TokenKind::Ident => {
                let instance = self.instance()?;
                items.push(Spanned {
                    span: instance.span.clone(),
                    kind: ModuleItemKind::Instance(instance),
                });
            }
            _ => return Err(self.expected("module item or endmodule")),
        }
        Ok(())
    }

    fn process(&mut self) -> Result<Always<'a>, ParseError> {
        let token = self.bump();
        let kind = if token.text == "always_comb" {
            AlwaysKind::Comb
        } else {
            self.expect("@")?;
            self.expect("(")?;
            let kind = match self.peek().text {
                "posedge" => Edge::Posedge,
                "negedge" => Edge::Negedge,
                _ => {
                    return Err(
                        self.unsupported("always_ff requires a single posedge or negedge event")
                    )
                }
            };
            let edge = Spanned {
                kind,
                span: self.bump().span,
            };
            let sensitivity = self.expression()?;
            if self.peek().text == "," {
                return Err(self.unsupported("multiple edge events are unsupported"));
            }
            self.expect(")")?;
            AlwaysKind::Ff { edge, sensitivity }
        };
        let body = Box::new(self.statement(1)?);
        Ok(Always {
            kind,
            body,
            span: self.through_previous(token.span),
        })
    }
}
