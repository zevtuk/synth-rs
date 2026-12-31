//! Large synchronous, single-port, read-or-write SRAM boundaries.
use super::*;
pub(super) mod proof;

/// A bank has registered read data and holds it on writes and idle cycles.
/// Pin names refer to the open word/bit/AIG/mapped logic partition.
#[derive(Clone, Debug)]
pub struct Sram {
    pub array: SignalId,
    pub span: SourceSpan,
    pub depth: u32,
    pub width: u32,
    pub clock: String,
    pub name: String,
    pub request: String,
    pub write: String,
    pub address: String,
    pub data: String,
    pub mask: String,
    pub read: String,
    /// Successful one-step UNSAT query for this bank.
    pub proof: passes::ProofStats,
    binding: proof::Binding,
}

impl Sram {
    pub fn pins(&self) -> [&String; 6] {
        [
            &self.request,
            &self.write,
            &self.address,
            &self.data,
            &self.mask,
            &self.read,
        ]
    }
}

impl Lower<'_> {
    fn sram_output(&mut self, name: &str, source: Value, s: &SourceSpan) -> Result<()> {
        let pin = self.boundary(name, ir::Direction::Output, source.ty, s)?;
        self.drive(pin.id, source, s)
    }

    // The optional continuous merge is absorbed into the memory. Its
    // temporary must be private; ordinary driver checks still apply to
    // every remaining connection in this leaf.
    pub(super) fn sram(
        &mut self,
        top: &Instance,
        inst: &Instance,
        array: SignalId,
        index: usize,
        limits: Limits,
    ) -> Result<(Sram, Option<usize>)> {
        let sig = self.d.signal(array)?;
        let s = self.d.span(sig.span)?;
        let fail = || {
            error(
                "E_MEMORY",
                s,
                "expected one synchronous if (request) if (write) store else registered read",
            )
        };
        let Type::Array {
            element, bounds, ..
        } = *self.d.ty(sig.ty)?
        else {
            return Err(fail());
        };
        let ty = self.ty(element)?;
        let depth = bounds.size()?;
        if !depth.is_power_of_two()
            || depth < 2
            || bounds.left.min(bounds.right) != 0
            || ty.signed
            || depth > u64::from(MAX_WIDTH / ty.width)
            || !inst.children.is_empty()
            || sig.initializer.is_some()
        {
            return Err(error(
                "E_MEMORY",
                s,
                "expected zero-based unsigned power-of-two SRAM leaf up to 65536 bits",
            ));
        }
        let [pid] = inst.processes[..] else {
            return Err(fail());
        };
        let p = self.d.process(pid)?;
        let [event] = p.events[..] else {
            return Err(fail());
        };
        if event.edge != Edge::Posedge {
            return Err(fail());
        }
        let clk = self.controls.get(&event.signal).ok_or_else(fail)?;
        let clock = top
            .ports
            .iter()
            .find(|port| self.signals[&port.signal].id == *clk)
            .ok_or_else(fail)?
            .name
            .clone();
        let stmt = |id| Ok::<_, IrError>(&self.d.stmt(self.single(id)?)?.kind);
        let S::If {
            test: req,
            then_stmt,
            otherwise: None,
        } = *stmt(p.body)?
        else {
            return Err(fail());
        };
        let S::If {
            test: we,
            then_stmt,
            otherwise: Some(other),
        } = *stmt(then_stmt)?
        else {
            return Err(fail());
        };
        let S::Assign {
            target, value: rhs, ..
        } = *stmt(then_stmt)?
        else {
            return Err(fail());
        };
        let Target::Element {
            array: a,
            index: addr,
        } = self.d.lvalue(target)?.kind
        else {
            return Err(fail());
        };
        let S::Assign { target, value, .. } = *stmt(other)? else {
            return Err(fail());
        };
        let Target::Signal(rd) = self.d.lvalue(target)?.kind else {
            return Err(fail());
        };
        let X::Element {
            array: b,
            index: read_addr,
        } = self.d.expr(value)?.kind
        else {
            return Err(fail());
        };
        let address = unsigned(depth.ilog2());
        let input = |id, t| self.input(inst, id, t);
        let addr = input(addr, address)?;
        if a != array
            || b != array
            || input(read_addr, address)? != addr
            || self.d.signal(rd)?.kind != SignalKind::Variable
            || !inst
                .ports
                .iter()
                .any(|p| p.signal == rd && p.direction == PortDirection::Output)
        {
            return Err(fail());
        }
        let request = input(req, BIT)?;
        let write = input(we, BIT)?;
        let (data, mask, skip) = self.sram_write(inst, array, addr, ty, rhs)?;
        let mut name = format!("__synth_sram{index}");
        while top.ports.iter().any(|p| p.name.starts_with(&name)) {
            name.push('_')
        }
        let binding = proof::Binding {
            clock: *clk,
            request: request.id,
            write: write.id,
            address: addr.id,
            data: data.id,
            mask: mask.map(|v| v.id),
            read: self.signals[&rd].id,
        };
        let proof = proof::prove(mask.is_some(), proof::MODEL, limits).map_err(|mut e| {
            e.span.get_or_insert_with(|| s.clone());
            e.message = format!("SRAM {name} step: {}", e.message);
            e
        })?;
        let bank = Sram {
            binding,
            proof,
            array,
            span: s.clone(),
            depth: depth as u32,
            width: ty.width,
            clock,
            request: format!("{name}_req"),
            write: format!("{name}_we"),
            address: format!("{name}_addr"),
            data: format!("{name}_d"),
            mask: format!("{name}_mask"),
            read: format!("{name}_q"),
            name,
        };
        let mask = match mask {
            Some(v) => v,
            None => self.emit(ty, s, |y| C::Const {
                bits: "1".repeat(ty.width as usize),
                y,
            })?,
        };
        for (pin, v) in [
            (&bank.request, request),
            (&bank.write, write),
            (&bank.address, addr),
            (&bank.data, data),
            (&bank.mask, mask),
        ] {
            self.sram_output(pin, v, s)?;
        }
        let q = self.boundary(&bank.read, ir::Direction::Input, ty, s)?;
        self.drive(self.signals[&rd].id, q, s)?;
        Ok((bank, skip))
    }

    fn sram_write(
        &self,
        inst: &Instance,
        array: SignalId,
        addr: Value,
        ty: Ty,
        rhs: ExprId,
    ) -> Result<(Value, Option<Value>, Option<usize>)> {
        let span = self.d.span(self.d.expr(rhs)?.span)?;
        let fail = || {
            error(
                "E_MEMORY",
                span,
                "expected direct SRAM data or same-address bit-mask merge",
            )
        };
        let input = |id, t| self.input(inst, id, t);
        let mut skip = None;
        let mut merge = rhs;
        if let X::Read(temp) = self.d.expr(rhs)?.kind {
            if !inst.ports.iter().any(|p| p.signal == temp) {
                for (i, c) in inst.continuous.iter().enumerate() {
                    if self
                        .d
                        .write_parts(c.target)?
                        .iter()
                        .any(|part| part.signal == temp)
                    {
                        if skip.is_some() || self.d.lvalue(c.target)?.kind != Target::Signal(temp) {
                            return Err(fail());
                        }
                        skip = Some(i);
                        merge = c.value;
                    }
                }
                if skip.is_none() {
                    return Err(fail());
                }
            }
        }
        let (data, mask) = match self.d.expr(merge)?.kind {
            X::Read(_) => (input(merge, ty)?, None),
            X::Binary(BinaryOp::Or, new, old) => {
                let X::Binary(BinaryOp::And, data, mask) = self.d.expr(new)?.kind else {
                    return Err(fail());
                };
                let X::Binary(BinaryOp::And, word, inverse) = self.d.expr(old)?.kind else {
                    return Err(fail());
                };
                let X::Element {
                    array: bank,
                    index: at,
                } = self.d.expr(word)?.kind
                else {
                    return Err(fail());
                };
                let X::Unary(UnaryOp::Not, m) = self.d.expr(inverse)?.kind else {
                    return Err(fail());
                };
                let mask = input(mask, ty)?;
                if bank != array || input(at, addr.ty)? != addr || input(m, ty)? != mask {
                    return Err(fail());
                }
                (input(data, ty)?, Some(mask))
            }
            _ => return Err(fail()),
        };
        Ok((data, mask, skip))
    }
}
