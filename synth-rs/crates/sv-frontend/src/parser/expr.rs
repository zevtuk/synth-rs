use super::Parser;
use crate::{ast::*, ErrorCode, ParseError, SourceSpan, TokenKind};

fn unary(text: &str) -> Option<UnaryOp> {
    use UnaryOp::*;
    Some(match text {
        "+" => Plus,
        "-" => Minus,
        "!" => LogicalNot,
        "~" => BitNot,
        "&" => ReduceAnd,
        "~&" => ReduceNand,
        "|" => ReduceOr,
        "~|" => ReduceNor,
        "^" => ReduceXor,
        "~^" | "^~" => ReduceXnor,
        _ => return None,
    })
}

// Ternary has binding power 1. Each binary operator associates left.
fn binary(text: &str) -> Option<(BinaryOp, u8)> {
    use BinaryOp::*;
    Some(match text {
        "||" => (LogicalOr, 2),
        "&&" => (LogicalAnd, 3),
        "|" => (BitOr, 4),
        "^" => (BitXor, 5),
        "^~" | "~^" => (BitXnor, 5),
        "&" => (BitAnd, 6),
        "==" => (Eq, 7),
        "!=" => (Ne, 7),
        "<" => (Lt, 8),
        "<=" => (Le, 8),
        ">" => (Gt, 8),
        ">=" => (Ge, 8),
        "<<" => (Shl, 9),
        ">>" => (Shr, 9),
        "<<<" => (ArithmeticShl, 9),
        ">>>" => (ArithmeticShr, 9),
        "+" => (Add, 10),
        "-" => (Sub, 10),
        "*" => (Mul, 11),
        "/" => (Div, 11),
        "**" => (Pow, 12),
        _ => return None,
    })
}

// Bound recursive descent before reaching a leaf and the resulting tree
// (including long, iteratively parsed left-associative chains) before drop.
const MAX_DEPTH: usize = 64;
struct Parsed<'a> {
    expr: Expr<'a>,
    height: usize,
}

fn limit(span: SourceSpan) -> ParseError {
    ParseError::new(
        ErrorCode::Limit,
        span,
        format!("expression depth exceeds {MAX_DEPTH}"),
    )
}

impl<'a> Parser<'a> {
    pub(super) fn expression(&mut self) -> Result<Expr<'a>, ParseError> {
        Ok(self.binding_power(1, 1)?.expr)
    }

    fn node(
        &self,
        start: SourceSpan,
        kind: ExprKind<'a>,
        height: usize,
    ) -> Result<Parsed<'a>, ParseError> {
        let span = self.through_previous(start);
        if height > MAX_DEPTH {
            return Err(limit(span));
        }
        Ok(Parsed {
            expr: Spanned { kind, span },
            height,
        })
    }

    fn binding_power(&mut self, min: u8, depth: usize) -> Result<Parsed<'a>, ParseError> {
        if depth > MAX_DEPTH {
            return Err(limit(self.peek().span.clone()));
        }
        let lhs = self.operand(depth)?;
        self.infix(lhs, min, depth)
    }

    fn operand(&mut self, depth: usize) -> Result<Parsed<'a>, ParseError> {
        if let Some(kind) = unary(self.peek().text) {
            let span = self.bump().span;
            let operand = self.primary(depth + 1)?;
            self.node(
                span.clone(),
                ExprKind::Unary {
                    op: Spanned { kind, span },
                    operand: Box::new(operand.expr),
                },
                operand.height + 1,
            )
        } else {
            self.primary(depth)
        }
    }

    fn infix(
        &mut self,
        mut lhs: Parsed<'a>,
        min: u8,
        depth: usize,
    ) -> Result<Parsed<'a>, ParseError> {
        loop {
            if min == 1 && self.eat("?") {
                let yes = self.binding_power(1, depth + 1)?;
                self.expect(":")?;
                let no = self.binding_power(1, depth + 1)?;
                let height = 1 + lhs.height.max(yes.height).max(no.height);
                return self.node(
                    lhs.expr.span.clone(),
                    ExprKind::Ternary {
                        condition: Box::new(lhs.expr),
                        then_expr: Box::new(yes.expr),
                        else_expr: Box::new(no.expr),
                    },
                    height,
                );
            }
            let Some((kind, power)) = binary(self.peek().text) else {
                break;
            };
            if power < min {
                break;
            }
            let op = Spanned {
                kind,
                span: self.bump().span,
            };
            let rhs = self.binding_power(power + 1, depth + 1)?;
            let height = 1 + lhs.height.max(rhs.height);
            lhs = self.node(
                lhs.expr.span.clone(),
                ExprKind::Binary {
                    op,
                    lhs: Box::new(lhs.expr),
                    rhs: Box::new(rhs.expr),
                },
                height,
            )?;
        }
        Ok(lhs)
    }

    // Parsing a full expression here would consume nonblocking <= as comparison.
    pub(super) fn lvalue(&mut self) -> Result<Expr<'a>, ParseError> {
        fn check(expr: &Expr<'_>) -> Result<(), ParseError> {
            match &expr.kind {
                ExprKind::Ident(_) | ExprKind::Select { .. } => Ok(()),
                ExprKind::Concat(parts) => parts.iter().try_for_each(check),
                _ => Err(ParseError::new(
                    ErrorCode::Syntax,
                    expr.span.clone(),
                    "expected assignment target",
                )),
            }
        }
        let target = self.primary(1)?.expr;
        check(&target)?;
        Ok(target)
    }

    fn primary(&mut self, depth: usize) -> Result<Parsed<'a>, ParseError> {
        let start = self.peek().span.clone();
        let kind = self.peek().kind;
        match kind {
            TokenKind::Number(literal) => {
                self.bump();
                self.node(start, ExprKind::Literal(literal), 1)
            }
            TokenKind::Ident => self.identifier(start, depth),
            _ if matches!(self.peek().text, "$signed" | "$unsigned") => {
                let signed = self.bump().text == "$signed";
                self.expect("(")?;
                let arg = self.binding_power(1, depth + 1)?;
                self.expect(")")?;
                self.node(
                    start,
                    ExprKind::SignCast {
                        signed,
                        operand: Box::new(arg.expr),
                    },
                    arg.height + 1,
                )
            }
            _ if self.eat("$clog2") => {
                self.expect("(")?;
                let arg = self.binding_power(1, depth + 1)?;
                self.expect(")")?;
                self.node(start, ExprKind::Clog2(Box::new(arg.expr)), arg.height + 1)
            }
            _ if self.eat("(") => {
                let inner = self.binding_power(1, depth + 1)?;
                self.expect(")")?;
                self.node(
                    start,
                    ExprKind::Paren(Box::new(inner.expr)),
                    inner.height + 1,
                )
            }
            _ if self.eat("{") => self.braces(start, depth),
            _ => Err(self.expected("a primary expression")),
        }
    }

    fn braces(&mut self, start: SourceSpan, depth: usize) -> Result<Parsed<'a>, ParseError> {
        let first = self.binding_power(1, depth + 1)?;
        if self.peek().text == "{" {
            let inner = self.bump().span;
            let member = self.binding_power(1, depth + 2)?;
            let body = self.concat(inner, member, depth + 1)?;
            self.expect("}")?;
            self.node(
                start,
                ExprKind::Replicate {
                    count: Box::new(first.expr),
                    body: Box::new(body.expr),
                },
                first.height.max(body.height) + 1,
            )
        } else {
            self.concat(start, first, depth)
        }
    }

    fn concat(
        &mut self,
        start: SourceSpan,
        first: Parsed<'a>,
        depth: usize,
    ) -> Result<Parsed<'a>, ParseError> {
        let mut items = vec![first.expr];
        let mut height = first.height;
        while self.eat(",") {
            let member = self.binding_power(1, depth + 1)?;
            height = height.max(member.height);
            items.push(member.expr);
        }
        self.expect("}")?;
        self.node(start, ExprKind::Concat(items), height + 1)
    }

    fn identifier(&mut self, start: SourceSpan, depth: usize) -> Result<Parsed<'a>, ParseError> {
        let name = self.bump().text;
        let mut value = self.node(start, ExprKind::Ident(name), 1)?;
        while self.peek().text == "[" {
            value = self.select(value, depth)?;
        }
        if matches!(self.peek().text, "(" | ".") {
            return Err(ParseError::new(
                ErrorCode::Unsupported,
                self.peek().span.clone(),
                "calls and hierarchical references are unsupported",
            ));
        }
        Ok(value)
    }

    fn select(&mut self, value: Parsed<'a>, depth: usize) -> Result<Parsed<'a>, ParseError> {
        let start = self.bump().span;
        let first = self.binding_power(1, depth + 1)?;
        let mut height = value.height.max(first.height);
        let left = Box::new(first.expr);
        let kind = match self.peek().text {
            ":" | "+:" | "-:" => {
                let op = self.bump().text;
                let second = self.binding_power(1, depth + 1)?;
                height = height.max(second.height);
                let right = Box::new(second.expr);
                if op == ":" {
                    SelectKind::Part { left, right }
                } else {
                    SelectKind::Indexed {
                        base: left,
                        ascending: op == "+:",
                        width: right,
                    }
                }
            }
            _ => SelectKind::Bit(left),
        };
        self.expect("]")?;
        let select = Spanned {
            kind,
            span: self.through_previous(start),
        };
        if !matches!(select.kind, SelectKind::Bit(_)) && self.peek().text == "[" {
            return Err(self.expected("end of part-select"));
        }
        self.node(
            value.expr.span.clone(),
            ExprKind::Select {
                value: Box::new(value.expr),
                select,
            },
            height + 1,
        )
    }
}
