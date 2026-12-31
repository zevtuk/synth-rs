//! Explicit transparent state at the boundary of the edge-triggered netlist.
use super::*;
pub(super) mod proof;

#[derive(Debug, Clone)]
struct Binding {
    control: Wire,
    data: Wire,
    q: Wire,
    gated: Option<Wire>,
    nonblocking: bool,
}

/// Port names on the logic partition. The shell feeds Q back to the logic
/// and, for a recognized low-phase clock gate, supplies control & Q.
#[derive(Debug, Clone)]
pub struct Latch {
    pub control: String,
    pub active: Polarity,
    pub nonblocking: bool,
    pub data: String,
    pub q: String,
    pub gated_clock: Option<String>,
    pub width: u32,
    pub span: SourceSpan,
    /// SAT statistics for the settled transition and any gated clock edges.
    pub proof: passes::ProofStats,
    binding: Binding,
}

impl Lower<'_> {
    pub(super) fn boundary(
        &mut self,
        name: &str,
        dir: ir::Direction,
        ty: Ty,
        s: &SourceSpan,
    ) -> Result<Value> {
        let pin = self.wire(name.into(), ty, s)?;
        self.builder.add_port(name, dir, pin.id, Some(s.clone()));
        Ok(pin)
    }

    pub(super) fn infer_latches(
        &mut self,
        instances: &[(&Instance, String)],
        limits: Limits,
    ) -> Result<Vec<Latch>> {
        let top = instances[0].0;
        let mut result = vec![];
        let mut aliases = Map::<SignalId, Vec<SignalId>>::new();
        // Parent-before-child order resolves direct control connections.
        // Record both directions of port flow for generated clocks, since
        // their producer can be a sibling of the clocked instance.
        for &(inst, _) in instances {
            for b in &inst.bindings {
                match &b.connection {
                    Connection::Input(e) => {
                        if let X::Read(id) = self.d.expr(*e)?.kind {
                            if let Some(&pin) = self.controls.get(&id) {
                                self.controls.insert(b.child_port, pin);
                            }
                            aliases.entry(id).or_default().push(b.child_port);
                        }
                    }
                    Connection::Output {
                        target,
                        conversions,
                    } if conversions.is_empty() => {
                        if let Target::Signal(id) = self.d.lvalue(*target)?.kind {
                            aliases.entry(b.child_port).or_default().push(id);
                        }
                    }
                    _ => {}
                }
            }
            for &pid in &inst.processes {
                let p = self.d.process(pid)?;
                if p.kind != ProcessKind::AlwaysLatch {
                    continue;
                }
                result.push(self.latch(top, inst, p, result.len(), limits)?);
            }
        }
        let mut todo: Vec<_> = self.gated.keys().copied().collect();
        while let Some(id) = todo.pop() {
            for &next in aliases.get(&id).into_iter().flatten() {
                if self.gated.insert(next, self.gated[&id]).is_none() {
                    todo.push(next)
                }
            }
        }
        Ok(result)
    }
    fn latch(
        &mut self,
        top: &Instance,
        inst: &Instance,
        p: &Process,
        index: usize,
        limits: Limits,
    ) -> Result<Latch> {
        let s = self.d.span(p.span)?;
        let fail = || {
            error(
                "E_LATCH",
                s,
                "expected one whole variable assignment guarded by a scalar input or its inverse",
            )
        };
        let S::If {
            test,
            then_stmt,
            otherwise: None,
        } = self.d.stmt(self.single(p.body)?)?.kind
        else {
            return Err(fail());
        };
        let S::Assign {
            target,
            value,
            kind,
        } = self.d.stmt(self.single(then_stmt)?)?.kind
        else {
            return Err(fail());
        };
        let Target::Signal(id) = self.d.lvalue(target)?.kind else {
            return Err(fail());
        };
        let (input, active) = self.guard(test)?;
        let ctrl = self.control(input)?.ok_or_else(fail)?;
        let control = top
            .ports
            .iter()
            .find(|p| self.signals[&p.signal].id == ctrl)
            .ok_or_else(fail)?
            .name
            .clone();
        let &v = self.signals.get(&id).ok_or_else(fail)?;
        if self.lanes.contains_key(&id) || self.d.signal(id)?.kind != SignalKind::Variable {
            return Err(fail());
        }
        let mut base = format!("__synth_latch{index}");
        while top.ports.iter().any(|p| p.name.starts_with(&base)) {
            base.push('_');
        }
        let q_name = format!("{base}_q");
        let data = format!("{base}_d");
        let q = self.boundary(&q_name, ir::Direction::Input, v.ty, s)?;
        self.drive(v.id, q, s)?;
        let d = self.boundary(&data, ir::Direction::Output, v.ty, s)?;
        let rhs = self.expr(value, &Map::new())?;
        self.drive(d.id, rhs, s)?;
        let gate = if active == Polarity::Low && v.ty == BIT {
            self.clock_gate(inst, id, ctrl, &base, s)?
        } else {
            None
        };
        let (gated_clock, gated) = gate.unzip();
        let proof = proof::prove(
            self.truth(test, ctrl)?,
            proof::latch_enable(active),
            gated.map(|_| proof::CLOCK_GATE),
            limits,
        )
        .map_err(|mut e| {
            e.span.get_or_insert_with(|| s.clone());
            e.message = format!("latch {q_name} step: {}", e.message);
            e
        })?;
        let nonblocking = kind == AssignmentKind::Nonblocking;
        let latch = Latch {
            control,
            active,
            nonblocking,
            data,
            q: q_name,
            gated_clock,
            width: v.ty.width,
            span: s.clone(),
            proof,
            binding: Binding {
                control: ctrl,
                data: rhs.id,
                q: v.id,
                gated,
                nonblocking,
            },
        };
        Ok(latch)
    }

    // Only a low-transparent latch ANDed with its own control qualifies.
    // Keep both elements together so logic optimization cannot move the gate.
    fn clock_gate(
        &mut self,
        inst: &Instance,
        id: SignalId,
        ctrl: Wire,
        base: &str,
        s: &SourceSpan,
    ) -> Result<Option<(String, Wire)>> {
        for a in &inst.continuous {
            let X::Binary(BinaryOp::And, x, y) = self.d.expr(a.value)?.kind else {
                continue;
            };
            let Target::Signal(dst) = self.d.lvalue(a.target)?.kind else {
                continue;
            };
            if !self.signals.get(&dst).is_some_and(|v| v.ty == BIT) || self.lanes.contains_key(&dst)
            {
                continue;
            }
            if !((self.d.expr(x)?.kind == X::Read(id) && self.control(y)? == Some(ctrl))
                || (self.d.expr(y)?.kind == X::Read(id) && self.control(x)? == Some(ctrl)))
            {
                continue;
            }
            let name = format!("{base}_clk");
            let clk = self.boundary(&name, ir::Direction::Input, BIT, s)?;

            self.drive(self.signals[&dst].id, clk, s)?;
            self.gate_targets.insert(a.target);
            self.gated.insert(dst, clk.id);
            return Ok(Some((name, self.signals[&dst].id)));
        }

        Ok(None)
    }
}

// Validate the storage cut before using it to exclude transparent feedback.
pub(super) fn verify(
    net: &WordNetlist,
    latches: &[Latch],
    consumers: &Map<Wire, (Wire, Edge)>,
) -> Result<()> {
    use ir::Direction::{Input, Output};
    let pins: Map<_, _> = net.module.ports.iter().map(|p| (&p.name, p)).collect();
    let widths: Map<_, _> = net.module.signals.iter().map(|s| (s.id, s.width)).collect();
    let drivers: Map<_, _> = net
        .module
        .cells
        .iter()
        .map(|c| (c.kind.output(), &c.kind))
        .collect();
    let copied = |id| match drivers.get(&id) {
        Some(C::Unary {
            op: UnaryOp::Copy,
            a,
            ..
        }) => Some(*a),
        _ => None,
    };
    let mut cuts = Set::new();
    let mut clocks = Set::new();
    let mut todo = vec![];
    for l in latches {
        let fail = || {
            error(
                "E_EQUIV",
                &l.span,
                "latch partition differs from source connections",
            )
        };
        let pin = |name: &String, dir, width| {
            pins.get(name)
                .filter(|p| p.direction == dir && widths[&p.signal] == width)
                .map(|p| p.signal)
                .ok_or_else(fail)
        };
        let q = pin(&l.q, Input, l.width)?;
        let data = pin(&l.data, Output, l.width)?;
        let b = &l.binding;
        if pin(&l.control, Input, 1)? != b.control
            || copied(data) != Some(b.data)
            || copied(b.q) != Some(q)
            || l.nonblocking != b.nonblocking
        {
            return Err(fail());
        }
        cuts.insert(q);
        match (&l.gated_clock, b.gated) {
            (Some(name), Some(dst)) if l.active == Polarity::Low && l.width == 1 => {
                let g = pin(name, Input, 1)?;
                if copied(dst) != Some(g) {
                    return Err(fail());
                }
                cuts.insert(g);
                clocks.insert(g);
            }
            (None, None) => {}
            _ => return Err(fail()),
        }
        todo.push((data, &l.span));
    }

    // Trace the original event signal through validated, acyclic whole-wire
    // copies. This is independent of the alias map used to choose a DFF pin.
    for (&q, &(mut source, edge)) in consumers {
        while let Some(a) = copied(source) {
            source = a;
        }
        let matches = matches!(
            drivers.get(&q),
            Some(C::Dff { clk, clk_edge, .. }) if *clk == source && *clk_edge == edge
        );
        if !clocks.contains(&source) || !matches {
            let span = net
                .module
                .cells
                .iter()
                .find(|cell| cell.kind.output() == q)
                .and_then(|cell| cell.span.as_ref())
                .unwrap_or(&latches[0].span);
            return Err(error(
                "E_EQUIV",
                span,
                "gated register clock or edge differs from source",
            ));
        }
    }
    // Reject even cascades until phase dependencies are modeled.
    let mut seen = Set::new();
    while let Some((id, s)) = todo.pop() {
        if cuts.contains(&id) {
            return Err(error(
                "E_LATCH",
                s,
                "latch data depends on transparent state or a gated clock",
            ));
        }
        if seen.insert(id) {
            if let Some(c) = drivers.get(&id) {
                if !matches!(c, C::Dff { .. }) {
                    todo.extend(c.inputs().map(|pin| (pin, s)))
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latch_bindings_detect_crossed_data_and_gated_consumers() {
        let src = "module m(input logic clk,en,d, output logic g,q);
          logic held;
          always_latch if(!clk) held=en;
          assign g = clk & held;
          always_ff @(negedge g) q<=d;
        endmodule";
        let ast = sv_frontend::parse_file("gate.sv", src).unwrap();
        let rtl = elaborate::typed_rtl(&ast, "m", &[("gate.sv", src)])
            .unwrap()
            .finish()
            .unwrap();
        let hw = lower(&rtl).unwrap();
        let pin = |name: &str| {
            hw.net
                .module
                .ports
                .iter()
                .find(|p| p.name == name)
                .unwrap()
                .signal
        };
        let q = hw
            .net
            .module
            .cells
            .iter()
            .find_map(|c| match c.kind {
                C::Dff { q, .. } => Some(q),
                _ => None,
            })
            .unwrap();
        let consumers = Map::from([(q, (pin("g"), Edge::Negedge))]);
        verify(&hw.net, &hw.latches, &consumers).unwrap();
        for change_edge in [true, false] {
            let mut net = hw.net.clone();
            for c in &mut net.module.cells {
                if let C::Dff { clk, clk_edge, .. } = &mut c.kind {
                    if change_edge {
                        *clk_edge = Edge::Posedge;
                    } else {
                        *clk = pin("clk");
                    }
                }
            }
            net.validate().unwrap();
            assert_eq!(
                verify(&net, &hw.latches, &consumers).unwrap_err().code,
                "E_EQUIV"
            );
        }
        let l = &hw.latches[0];
        for dest in [pin(&l.data), l.binding.q, pin("g")] {
            let mut net = hw.net.clone();
            let cell = net
                .module
                .cells
                .iter_mut()
                .find(|c| c.kind.output() == dest)
                .unwrap();
            let C::Unary { a, .. } = &mut cell.kind else {
                panic!("expected copy")
            };
            *a = pin("d");
            net.validate().unwrap();
            assert_eq!(
                verify(&net, &hw.latches, &consumers).unwrap_err().code,
                "E_EQUIV"
            );
        }
        let mut changed = hw.latches.clone();
        changed[0].control = "en".into();
        assert_eq!(
            verify(&hw.net, &changed, &consumers).unwrap_err().code,
            "E_EQUIV"
        );
    }
}
