use super::Parser;
use crate::{ast::*, ErrorCode, ParseError, TokenKind};

impl<'a> Parser<'a> {
    pub(super) fn generate(&mut self, depth: usize) -> Result<Generate<'a>, ParseError> {
        let start = self.peek().span.clone();
        if depth >= 16 {
            return Err(ParseError::new(
                ErrorCode::Limit,
                start,
                "generate depth exceeds 16",
            ));
        }
        let kind = match self.peek().text {
            "generate" => {
                if depth != 0 {
                    return Err(self.unsupported("explicit generate regions cannot nest"));
                }
                self.bump();
                GenerateKind::Region(self.generate_items("endgenerate", depth + 1)?)
            }
            "if" => {
                self.bump();
                self.expect("(")?;
                let condition = self.expression()?;
                self.expect(")")?;
                let then_branch = self.generate_block(depth + 1)?;
                let else_branch = if self.eat("else") {
                    Some(self.generate_block(depth + 1)?)
                } else {
                    None
                };
                GenerateKind::If {
                    condition,
                    then_branch,
                    else_branch,
                }
            }
            _ => {
                self.expect("for")?;
                self.expect("(")?;
                let declares_genvar = self.eat("genvar");
                let index = self.name()?;
                self.expect("=")?;
                let initial = self.expression()?;
                self.expect(";")?;
                let condition = self.expression()?;
                self.expect(";")?;
                let step = Box::new(self.generate_step()?);
                self.expect(")")?;
                let body = self.generate_block(depth + 1)?;
                GenerateKind::For {
                    declares_genvar,
                    index,
                    initial,
                    condition,
                    step,
                    body,
                }
            }
        };
        Ok(Spanned {
            kind,
            span: self.through_previous(start),
        })
    }

    pub(super) fn generate_step(&mut self) -> Result<Spanned<GenerateStep<'a>>, ParseError> {
        let start = self.peek().span.clone();
        let kind = if self.eat("++") {
            GenerateStep::PrefixIncrement(self.name()?)
        } else if self.eat("--") {
            GenerateStep::PrefixDecrement(self.name()?)
        } else {
            let name = self.name()?;
            match self.peek().text {
                "++" => {
                    self.bump();
                    GenerateStep::Increment(name)
                }
                "--" => {
                    self.bump();
                    GenerateStep::Decrement(name)
                }
                "=" => {
                    self.bump();
                    GenerateStep::Assign(name, self.expression()?)
                }
                "+=" => {
                    self.bump();
                    GenerateStep::AddAssign(name, self.expression()?)
                }
                "-=" => {
                    self.bump();
                    GenerateStep::SubAssign(name, self.expression()?)
                }
                _ => return Err(self.expected("++, --, =, += or -= in generate step")),
            }
        };
        Ok(Spanned {
            kind,
            span: self.through_previous(start),
        })
    }

    fn generate_items(
        &mut self,
        end: &str,
        depth: usize,
    ) -> Result<Vec<ModuleItem<'a>>, ParseError> {
        let mut items = vec![];
        while !self.eat(end) {
            if self.peek().kind == TokenKind::Eof
                || matches!(self.peek().text, "end" | "endgenerate" | "endmodule")
            {
                return Err(self.expected(end));
            }
            self.module_item(&mut items, depth)?;
        }
        Ok(items)
    }

    fn generate_block(&mut self, depth: usize) -> Result<GenerateBlock<'a>, ParseError> {
        let start = self.peek().span.clone();
        let (label, items) = if self.eat("begin") {
            let label = if self.eat(":") {
                Some(self.name()?)
            } else {
                None
            };
            let items = self.generate_items("end", depth)?;
            if self.eat(":") {
                let closing = self.name()?;
                if label.as_ref().map(|n| n.kind) != Some(closing.kind) {
                    return Err(ParseError::new(
                        ErrorCode::Syntax,
                        closing.span,
                        "closing generate label must match the opening label",
                    ));
                }
            }
            (label, items)
        } else {
            let mut items = vec![];
            self.module_item(&mut items, depth)?;
            (None, items)
        };
        Ok(GenerateBlock {
            label,
            items,
            span: self.through_previous(start),
        })
    }
}
