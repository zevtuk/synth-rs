use super::*;
use ir::SyncMemory;
impl Lower<'_> {
    pub(super) fn input(&self, top: &Instance, e: ExprId, ty: Ty) -> Result<Value> {
        if let X::Read(id) = self.d.expr(e)?.kind {
            if top
                .ports
                .iter()
                .any(|p| p.signal == id && p.direction == PortDirection::Input)
                && self.signals[&id].ty == ty
            {
                return Ok(self.signals[&id]);
            }
        }
        Err(error(
            "E_MEMORY",
            self.d.span(self.d.expr(e)?.span)?,
            "expected direct unsigned input of exact width",
        ))
    }
    pub(super) fn memory(&mut self, top: &Instance, array: SignalId) -> Result<()> {
        let sig = self.d.signal(array)?;
        let s = self.d.span(sig.span)?;
        let fail = |msg| error("E_MEMORY", s, msg);
        let Type::Array {
            element, bounds, ..
        } = *self.d.ty(sig.ty)?
        else {
            unreachable!()
        };
        let ty = self.ty(element)?;
        let depth = bounds.size()?;
        if sig.kind != SignalKind::Variable
            || bounds.left.min(bounds.right) != 0
            || !matches!(depth, 2 | 4 | 8 | 16 | 32)
            || ty.signed
            || ty.width > 32
            || matches!(self.d.ty(element)?,Type::Packed(t) if t.dimensions().len()>1)
            || top.signals.len() != top.ports.len() + 1
            || !top.continuous.is_empty()
        {
            return Err(fail(
                "expected one zero-based unsigned synchronous memory wrapper",
            ));
        }
        let addr = unsigned(depth.ilog2());
        let mut read = None;
        let mut write = None;
        for &id in &top.processes {
            let p = self.d.process(id)?;
            let [event] = p.events.as_slice() else {
                return Err(fail("expected a single clock"));
            };
            let clk = *self
                .controls
                .get(&event.signal)
                .ok_or_else(|| fail("expected direct clock"))?;
            if event.edge != Edge::Posedge {
                return Err(fail("expected a rising edge"));
            }
            let body = match &self.d.stmt(p.body)?.kind {
                S::Block(v) => v.as_slice(),
                _ => std::slice::from_ref(&p.body),
            };
            for &stmt in body {
                match self.d.stmt(self.single(stmt)?)?.kind {
                    S::Assign { target, value, .. } if read.is_none() => {
                        let (Target::Signal(rd), X::Element { array: a, index }) =
                            (&self.d.lvalue(target)?.kind, &self.d.expr(value)?.kind)
                        else {
                            return Err(fail("expected whole registered read"));
                        };
                        if *a != array
                            || self.d.signal(*rd)?.kind != SignalKind::Variable
                            || !top
                                .ports
                                .iter()
                                .any(|p| p.signal == *rd && p.direction == PortDirection::Output)
                        {
                            return Err(fail("expected variable output"));
                        }
                        read = Some((clk, self.input(top, *index, addr)?, self.signals[rd]));
                    }
                    S::If {
                        test,
                        then_stmt,
                        otherwise: None,
                    } if write.is_none() => {
                        let S::Assign { target, value, .. } =
                            self.d.stmt(self.single(then_stmt)?)?.kind
                        else {
                            return Err(fail("expected single write"));
                        };
                        let Target::Element { array: a, index } = self.d.lvalue(target)?.kind
                        else {
                            return Err(fail("expected whole memory write"));
                        };
                        if a != array {
                            return Err(fail("wrong array"));
                        }
                        write = Some((
                            clk,
                            self.input(top, index, addr)?,
                            self.input(top, value, ty)?,
                            self.input(top, test, BIT)?,
                        ));
                    }
                    _ => return Err(fail("unsupported memory operation")),
                }
            }
        }
        let (Some((read_clock, ra, rd)), Some((clk, wa, wd, we))) = (read, write) else {
            return Err(fail("expected one read and one guarded write"));
        };
        let depth = depth as u32;
        if [ra, wa, wd, we]
            .iter()
            .any(|v| v.id == clk || v.id == read_clock)
        {
            return Err(fail("memory clock must be dedicated"));
        }
        let mut rows = vec![];
        for index in 0..depth {
            let a = self.emit(addr, s, |y| C::Const {
                bits: format!("{index:0width$b}", width = addr.width as usize),
                y,
            })?;
            let hit = self.emit(BIT, s, |y| C::Compare {
                op: CompareOp::Eq,
                a: wa.id,
                b: a.id,
                y,
            })?;
            let en = self.emit(BIT, s, |y| C::Binary {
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
        for (i, row) in rows.iter().enumerate() {
            self.rows.insert((array, i as u32), row.id);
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
