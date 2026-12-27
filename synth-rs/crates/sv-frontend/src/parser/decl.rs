use super::Parser;
use crate::{ast::*, ParseError, TokenKind};

impl<'a> Parser<'a> {
    fn net_kind(&mut self) -> Option<NetKind> {
        let kind = match self.peek().text {
            "wire" => NetKind::Wire,
            "reg" => NetKind::Reg,
            "logic" => NetKind::Logic,
            _ => return None,
        };
        self.bump();
        if kind == NetKind::Wire {
            self.eat("logic");
        }
        Some(kind)
    }

    fn signedness(&mut self) -> Option<bool> {
        if self.eat("signed") {
            Some(true)
        } else if self.eat("unsigned") {
            Some(false)
        } else {
            None
        }
    }

    fn dimensions(&mut self) -> Result<Vec<PackedRange<'a>>, ParseError> {
        let mut ranges = vec![];
        while self.peek().text == "[" {
            let start = self.bump().span;
            let left = self.expression()?;
            self.expect(":")?;
            let right = self.expression()?;
            self.expect("]")?;
            ranges.push(PackedRange {
                left,
                right,
                span: self.through_previous(start),
            });
        }
        Ok(ranges)
    }

    fn data_type(&mut self, port: bool) -> Result<Option<DataType<'a>>, ParseError> {
        let start = self.peek().span.clone();
        let kind = if port {
            self.net_kind().map(DataKind::Net)
        } else if self.eat("logic") {
            Some(DataKind::Net(NetKind::Logic))
        } else if self.eat("reg") {
            Some(DataKind::Net(NetKind::Reg))
        } else if self.eat("int") {
            Some(DataKind::Int)
        } else if self.eat("integer") {
            Some(DataKind::Integer)
        } else {
            None
        };
        let signed = self.signedness();
        if matches!(kind, Some(DataKind::Int | DataKind::Integer)) && self.peek().text == "[" {
            return Err(self.unsupported("packed dimensions on integer atom types are unsupported"));
        }
        let dimensions = self.dimensions()?;
        if kind.is_none() && signed.is_none() && dimensions.is_empty() {
            return Ok(None);
        }
        Ok(Some(DataType {
            kind,
            signed,
            dimensions: dimensions.into(),
            span: self.through_previous(start),
        }))
    }

    fn declarator(&mut self) -> Result<Name<'a>, ParseError> {
        let name = self.name()?;
        if self.peek().text == "[" {
            return Err(self.unsupported("unpacked dimensions are unsupported"));
        }
        Ok(name)
    }

    pub(super) fn ports(&mut self) -> Result<Vec<PortDecl<'a>>, ParseError> {
        let mut ports: Vec<PortDecl<'a>> = vec![];
        if !self.eat("(") || self.eat(")") {
            return Ok(ports);
        }
        loop {
            let start = self.peek().span.clone();
            let (direction, ty) = if self.eat("input") {
                (Direction::Input, self.data_type(true)?)
            } else if self.eat("output") {
                (Direction::Output, self.data_type(true)?)
            } else if let Some(prev) = ports.last() {
                (prev.direction, prev.ty.clone())
            } else if self.peek().kind == TokenKind::Ident {
                return Err(self.unsupported("non-ANSI ports are unsupported"));
            } else {
                return Err(self.expected("input or output"));
            };
            let name = self.declarator()?;
            ports.push(PortDecl {
                name,
                direction,
                ty,
                span: self.through_previous(start),
            });
            if !self.eat(",") {
                break;
            }
        }
        self.expect(")")?;
        Ok(ports)
    }

    // Header lists can start a new declaration after a comma. In the body
    // a comma always continues the same declaration up to the semicolon.
    pub(super) fn parameters(&mut self, header: bool) -> Result<Vec<ParamDecl<'a>>, ParseError> {
        let mut params: Vec<ParamDecl<'a>> = vec![];
        loop {
            let start = self.peek().span.clone();
            let (is_local, ty) = if params.is_empty()
                || header && matches!(self.peek().text, "parameter" | "localparam")
            {
                let local = self.eat("localparam");
                if !local && !self.eat("parameter") && !header {
                    return Err(self.expected("parameter or localparam"));
                }
                (local, self.data_type(false)?)
            } else {
                let prev = params.last().unwrap();
                (prev.is_local, prev.ty.clone())
            };
            let name = self.declarator()?;
            self.expect("=")?;
            let value_expr = self.expression()?;
            params.push(ParamDecl {
                name,
                is_local,
                ty,
                value_expr,
                span: self.through_previous(start),
            });
            if !self.eat(",") {
                break;
            }
        }
        if !header {
            self.expect(";")?;
        }
        Ok(params)
    }

    pub(super) fn nets(&mut self) -> Result<Vec<NetDecl<'a>>, ParseError> {
        let mut start = self.peek().span.clone();
        let net_kind = self
            .net_kind()
            .ok_or_else(|| self.expected("wire, reg or logic"))?;
        let signed = self.signedness();
        let dimensions: std::sync::Arc<[_]> = self.dimensions()?.into();
        let mut nets = vec![];
        loop {
            let name = self.name()?;
            let mut ranges = self.dimensions()?;
            if ranges.len() > 1 {
                return Err(self.unsupported("only one memory index dimension is supported"));
            }
            let unpacked = ranges.pop().map(Box::new);
            let assignment = if self.peek().text == "=" {
                if unpacked.is_some() {
                    return Err(
                        self.unsupported("unpacked declaration assignments are unsupported")
                    );
                }
                self.bump();
                let rhs = Box::new(self.assignment_rhs()?);
                Some(match net_kind {
                    NetKind::Wire => DeclAssignment::Continuous(rhs),
                    NetKind::Logic | NetKind::Reg => DeclAssignment::Initial(rhs),
                })
            } else {
                None
            };
            nets.push(NetDecl {
                assignment,
                unpacked,
                name,
                net_kind,
                signed,
                dimensions: dimensions.clone(),
                span: self.through_previous(start),
            });
            if !self.eat(",") {
                break;
            }
            start = self.peek().span.clone();
        }
        self.expect(";")?;
        Ok(nets)
    }
}
