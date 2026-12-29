//! A single synchronous array with whole-word nonblocking reads and writes.
use crate::{
    lower::{Lower, Value},
    ElaborateError as Error, Result, Type,
};
use ir::{BinaryOp, CellKind as C, CompareOp, SyncMemory};
use sv_frontend::ast::{
    AlwaysKind, Edge, Expr, ExprKind as E, ModuleItem, ModuleItemKind as Item, NetDecl, NetKind,
    SelectKind, Stmt, StmtKind as S,
};

fn single<'a>(mut stmt: &'a Stmt<'a>) -> &'a S<'a> {
    while let S::Block(body) = &stmt.kind {
        if body.len() != 1 {
            break;
        }
        stmt = &body[0];
    }
    &stmt.kind
}

fn address<'a>(e: &'a Expr<'a>, name: &str) -> Result<&'a Expr<'a>> {
    if let E::Select { value, select } = &e.kind {
        if matches!(value.kind,E::Ident(n) if n==name) {
            if let SelectKind::Bit(idx) = &select.kind {
                return Ok(idx);
            }
        }
    }
    Err(Error::at(
        "E_MEMORY",
        &e.span,
        "expected whole-word memory access",
    ))
}

impl Lower {
    fn memory_port(&self, e: &Expr, ty: Type, input: bool) -> Result<Value> {
        if let E::Ident(n) = e.kind {
            if let Some(&v) = self.signals.get(n) {
                if v.ty == ty
                    && self.inputs.contains(&v.id) == input
                    && (input || !self.wires.contains(&v.id))
                {
                    return Ok(v);
                }
            }
        }
        Err(Error::at(
            "E_MEMORY",
            &e.span,
            format!(
                "expected unsigned {}-bit {} port",
                ty.width,
                if input { "input" } else { "variable output" }
            ),
        ))
    }

    pub fn memory(&mut self, array: &NetDecl, items: &[ModuleItem]) -> Result<()> {
        let s = &array.span;
        let fail = |msg| Error::at("E_MEMORY", s, msg);
        if !self.prefix.is_empty() || array.net_kind == NetKind::Wire || array.dimensions.len() > 1
        {
            return Err(fail("expected one top-level logic or reg memory"));
        }
        let ty = self
            .scope
            .lookup(array.name.kind)
            .and_then(|sym| sym.ty)
            .ok_or_else(|| fail("missing memory type"))?;
        let range = array.unpacked.as_ref().unwrap();
        let left = self.scope.bound(&range.left)?;
        let right = self.scope.bound(&range.right)?;
        let depth = left
            .max(right)
            .checked_add(1)
            .ok_or_else(|| fail("memory depth overflow"))?;
        if left.min(right) != 0
            || !matches!(depth, 2 | 4 | 8 | 16 | 32)
            || ty.signed
            || ty.width > 32
        {
            return Err(fail(
                "unsigned 1..32-bit memory needs 2,4,8,16 or 32 zero-based entries",
            ));
        }
        let addr = Type {
            width: depth.ilog2(),
            signed: false,
        };
        let mut read = None;
        let mut write = None;
        for item in items {
            let p = match &item.kind {
                Item::Net(n) if n.name.kind == array.name.kind => continue,
                Item::Parameter(_) => continue,
                Item::Always(p) => p,
                _ => {
                    return Err(fail(
                        "memory wrapper accepts only its array and port processes",
                    ))
                }
            };
            let AlwaysKind::Ff {
                edge,
                sensitivity,
                async_reset: None,
            } = &p.kind
            else {
                return Err(fail("memory requires synchronous always_ff"));
            };
            let clk = self.memory_port(sensitivity, Type::BIT, true)?.id;
            if edge.kind != Edge::Posedge {
                return Err(fail("expected a rising edge"));
            }
            let statements = match &p.body.kind {
                S::Block(v) => v.as_slice(),
                _ => std::slice::from_ref(&*p.body),
            };
            for stmt in statements {
                match single(stmt) {
                    S::Assign {
                        lhs,
                        rhs,
                        nonblocking: true,
                    } if read.is_none() => {
                        let ra = self.memory_port(address(rhs, array.name.kind)?, addr, true)?;
                        read = Some((clk, ra, self.memory_port(lhs, ty, false)?));
                    }
                    S::If {
                        condition,
                        then_branch,
                        else_branch: None,
                    } if write.is_none() => {
                        let S::Assign {
                            lhs,
                            rhs,
                            nonblocking: true,
                        } = single(then_branch)
                        else {
                            return Err(fail("expected one nonblocking write"));
                        };
                        let wa = self.memory_port(address(lhs, array.name.kind)?, addr, true)?;
                        write = Some((
                            clk,
                            wa,
                            self.memory_port(rhs, ty, true)?,
                            self.memory_port(condition, Type::BIT, true)?,
                        ));
                    }
                    _ => {
                        return Err(Error::at(
                            "E_MEMORY",
                            &stmt.span,
                            "unsupported, duplicate or reset memory operation",
                        ))
                    }
                }
            }
        }
        let (Some((read_clock, ra, rd)), Some((clk, wa, wd, we))) = (read, write) else {
            return Err(fail("expected one registered read and one guarded write"));
        };
        if [ra, wa, wd, we]
            .iter()
            .any(|v| v.id == clk || v.id == read_clock)
        {
            return Err(fail("memory clock must be dedicated"));
        }
        let mut rows = vec![];
        for index in 0..depth {
            let a = self.constant(
                format!("{index:0width$b}", width = addr.width as usize),
                addr,
                s,
            )?;
            let hit = self.emit(Type::BIT, s, |y| C::Compare {
                op: CompareOp::Eq,
                a: wa.id,
                b: a.id,
                y,
            })?;
            let en = self.emit(Type::BIT, s, |y| C::Binary {
                op: BinaryOp::And,
                a: hit.id,
                b: we.id,
                y,
            })?;
            rows.push(self.emit(ty, s, |q| C::Dff {
                clk,
                clk_edge: ir::Edge::Posedge,
                q,
                d: wd.id,
                en: Some(en.id),
                reset: None,
            })?);
        }
        self.builder.set_memory(SyncMemory {
            write_clock: clk,
            read_clock,
            read_address: ra.id,
            read_data: rd.id,
            write_address: wa.id,
            write_data: wd.id,
            write_enable: we.id,
            entries: rows.iter().map(|v| v.id).collect(),
        });
        // Mux old Qs, never bypass the write data on a collision.
        for j in 0..addr.width {
            let bit = self.slice(ra, j, 1, s)?;
            rows = rows
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| self.mux(bit, p[1], p[0], s))
                .collect::<Result<_>>()?;
        }
        self.cell(
            C::Dff {
                clk: read_clock,
                clk_edge: ir::Edge::Posedge,
                q: rd.id,
                d: rows[0].id,
                en: None,
                reset: None,
            },
            s,
        )
    }
}
