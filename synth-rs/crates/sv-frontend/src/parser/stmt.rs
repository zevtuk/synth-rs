use super::Parser;
use crate::{ast::*, ErrorCode, ParseError, TokenKind};

impl<'a> Parser<'a> {
    pub(super) fn statement(&mut self, depth: usize) -> Result<Stmt<'a>, ParseError> {
        let start = self.peek().span.clone();
        if depth > 64 {
            return Err(ParseError::new(
                ErrorCode::Limit,
                start,
                "statement depth exceeds 64",
            ));
        }
        let kind = match self.peek().text {
            "case" => self.case_statement(depth)?,
            "for" => self.for_loop(depth)?,
            _ => self.simple_statement(depth)?,
        };
        Ok(Spanned {
            kind,
            span: self.through_previous(start),
        })
    }

    fn for_loop(&mut self, depth: usize) -> Result<StmtKind<'a>, ParseError> {
        self.bump();
        self.expect("(")?;
        if !self.eat("int") {
            return Err(self.unsupported("loop requires a local int index"));
        }
        let index = self.name()?;
        self.expect("=")?;
        let initial = self.expression()?;
        self.expect(";")?;
        let condition = self.expression()?;
        self.expect(";")?;
        let step = self.generate_step()?;
        self.expect(")")?;
        let body = self.statement(depth + 1)?;
        Ok(StmtKind::For(Box::new(ForLoop {
            index,
            initial,
            condition,
            step,
            body,
        })))
    }

    fn simple_statement(&mut self, depth: usize) -> Result<StmtKind<'a>, ParseError> {
        Ok(match self.peek().text {
            "begin" => {
                self.bump();
                let mut body = vec![];
                while !self.eat("end") {
                    if self.peek().kind == TokenKind::Eof {
                        return Err(self.expected("end"));
                    }
                    body.push(self.statement(depth + 1)?);
                }
                StmtKind::Block(body)
            }
            "if" => {
                self.bump();
                self.expect("(")?;
                let condition = self.expression()?;
                self.expect(")")?;
                let then_branch = Box::new(self.statement(depth + 1)?);
                let else_branch = if self.eat("else") {
                    Some(Box::new(self.statement(depth + 1)?))
                } else {
                    None
                };
                StmtKind::If {
                    condition,
                    then_branch,
                    else_branch,
                }
            }
            "#" | "@" | ";" => {
                return Err(self.unsupported("timing controls and null statements are unsupported"))
            }
            _ if self.peek().kind == TokenKind::Ident || self.peek().text == "{" => {
                self.assignment_statement()?
            }
            _ => return Err(self.expected("procedural statement")),
        })
    }

    fn assignment_statement(&mut self) -> Result<StmtKind<'a>, ParseError> {
        let lhs = self.lvalue()?;
        let nonblocking = self.eat("<=");
        let compound = if !nonblocking && matches!(self.peek().text, "+=" | "-=") {
            if !matches!(lhs.kind, ExprKind::Ident(_)) {
                return Err(self.unsupported("compound assignment requires an identifier"));
            }
            let token = self.bump();
            Some(Spanned {
                kind: if token.text == "+=" {
                    BinaryOp::Add
                } else {
                    BinaryOp::Sub
                },
                span: token.span,
            })
        } else {
            if !nonblocking && !self.eat("=") {
                return Err(self.expected("=, +=, -= or <="));
            }
            None
        };
        let mut rhs = self.assignment_rhs()?;
        if let Some(op) = compound {
            rhs = Spanned {
                span: self.through_previous(lhs.span.clone()),
                kind: ExprKind::Binary {
                    lhs: Box::new(lhs.clone()),
                    op,
                    rhs: Box::new(rhs),
                },
            };
        }
        self.expect(";")?;
        Ok(StmtKind::Assign {
            lhs,
            nonblocking,
            rhs,
        })
    }

    pub(super) fn assignment_rhs(&mut self) -> Result<Expr<'a>, ParseError> {
        if matches!(self.peek().text, "#" | "@") {
            return Err(self.unsupported("assignment timing controls are unsupported"));
        }
        self.expression()
    }

    fn case_statement(&mut self, depth: usize) -> Result<StmtKind<'a>, ParseError> {
        self.expect("case")?;
        self.expect("(")?;
        let selector = self.expression()?;
        self.expect(")")?;
        let mut items = vec![];
        let mut has_default = false;
        loop {
            let start = self.peek().span.clone();
            let patterns = if self.peek().text == "default" {
                if has_default {
                    return Err(ParseError::new(
                        ErrorCode::Syntax,
                        start,
                        "duplicate default case item",
                    ));
                }
                has_default = true;
                self.bump();
                self.eat(":");
                None
            } else {
                let mut patterns = vec![self.expression()?];
                while self.eat(",") {
                    patterns.push(self.expression()?);
                }
                self.expect(":")?;
                Some(patterns)
            };
            let body = self.statement(depth + 1)?;
            items.push(CaseItem {
                patterns,
                body,
                span: self.through_previous(start),
            });
            if self.eat("endcase") {
                break;
            }
            if self.peek().kind == TokenKind::Eof {
                return Err(self.expected("endcase"));
            }
        }
        Ok(StmtKind::Case { selector, items })
    }
}
