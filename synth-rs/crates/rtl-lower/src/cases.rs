//! Discharge runtime case qualifiers before publishing the word design.
use super::*;
use passes::equiv::CaseViolation;

pub(super) struct Obligation {
    pub span: SourceSpan,
    pub path: Vec<(Wire, bool)>,
    pub arms: Vec<SourceSpan>,
    pub matches: Vec<Wire>,
    pub exclusive: bool,
    pub coverage: bool,
}

/// A proved valid => left == right invariant used at one decision.
#[derive(Debug)]
pub struct CaseInvariant {
    pub span: SourceSpan,
    pub reset: Wire,
    pub active: Polarity,
    pub valid: Wire,
    pub left: Wire,
    pub right: Wire,
}

struct Index<'a> {
    drivers: Map<Wire, &'a ir::Cell>,
    signals: Map<Wire, &'a ir::Signal>,
}

impl Index<'_> {
    fn cone(&self, matches: &[Wire], path: &[(Wire, bool)], depth: usize) -> Result<WordNetlist> {
        let mut cone = WordBuilder::new("case_matches").finish()?;
        let m = &mut cone.module;
        let mut todo: std::collections::VecDeque<_> = matches
            .iter()
            .copied()
            .chain(path.iter().map(|g| g.0))
            .map(|id| (id, 0))
            .collect();
        let mut seen = Set::new();
        while let Some((id, level)) = todo.pop_front() {
            if !seen.insert(id) {
                continue;
            }
            m.signals.push(self.signals[&id].clone());
            if let Some(&cell) = self
                .drivers
                .get(&id)
                .filter(|c| level < depth && !matches!(c.kind, C::Dff { .. }))
            {
                todo.extend(cell.kind.inputs().map(|i| (i, level + 1)));
                m.cells.push(cell.clone());
            } else {
                m.ports.push(ir::Port {
                    name: format!("i{}", id.0),
                    direction: ir::Direction::Input,
                    signal: id,
                    span: None,
                });
            }
        }
        // A guard may already be a primary input or repeated by a nested
        // decision. Expose each boundary signal only once for bitblast.
        let mut ports: Set<_> = m.ports.iter().map(|p| p.signal).collect();
        for signal in matches.iter().copied().chain(path.iter().map(|g| g.0)) {
            if !ports.insert(signal) {
                continue;
            }

            m.ports.push(ir::Port {
                name: format!("predicate{}", signal.0),
                direction: ir::Direction::Output,
                signal,
                span: None,
            });
        }
        Ok(cone)
    }

    // A one-arm coverage query proves path => goal without assuming any
    // invariants or register relationships, even in the transition cone.
    fn implies(&self, path: &[(Wire, bool)], goal: Wire, limits: Limits) -> Result<bool> {
        // Cutting distant dependencies at arbitrary inputs can only make
        // an implication harder to prove. Keep shared wires correlated.
        let cone = self.cone(&[goal], path, 10)?;
        Ok(passes::equiv::case_violation(&cone, &[goal], path, false, true, limits)?.is_none())
    }

    fn prove(
        &self,
        case: &Obligation,
        cone: &WordNetlist,
        startup: (Wire, Polarity),
        limits: Limits,
    ) -> Result<Option<CaseInvariant>> {
        let (reset, active) = startup;
        let mut valid_bits = vec![];
        let mut copies = vec![];
        for p in &cone.module.ports {
            if p.direction != ir::Direction::Input {
                continue;
            }
            let Some(cell) = self.drivers.get(&p.signal) else {
                continue;
            };
            if let C::Dff {
                q,
                d,
                en,
                clk,
                clk_edge,
                reset: ref rst,
            } = cell.kind
            {
                if let Some(r) = rst {
                    if r.kind != ir::ResetKind::Async || r.rst != reset || r.active != active {
                        continue;
                    }
                    if r.value == "0" {
                        valid_bits.push((q, d, en, clk, clk_edge));
                    }
                }
                copies.push((q, d, en, clk, clk_edge, cell.id, rst.as_ref()));
            }
        }
        // Equal D, enable, clock and edge imply equal updates. On a hold
        // both Qs retain their old values. Either both lack resets or
        // the startup reset drives both to the same exact-width value.
        for (i, &(left, d, load, clock, edge, _, left_reset)) in copies.iter().enumerate() {
            for &(right, other, enable, clk, tick, id, right_reset) in &copies[i + 1..] {
                if (d, load, clock, edge, left_reset) != (other, enable, clk, tick, right_reset) {
                    continue;
                }
                for &(valid, next, permit, vclk, vedge) in &valid_bits {
                    if valid == left
                        || valid == right
                        || (clock, edge) != (vclk, vedge)
                        || !self.implies(&case.path, valid, limits)?
                    {
                        continue;
                    }
                    // Base: reset clears valid. Step: a false-to-true
                    // transition must load both copies on this same edge.
                    if let Some(load) = load {
                        let mut rise = vec![(valid, false), (next, true)];
                        if let Some(en) = permit {
                            rise.push((en, true));
                        }
                        if !self.implies(&rise, load, limits)? {
                            continue;
                        }
                    }
                    // Only the proof cone may use this equality. Preserve
                    // both physical registers in the emitted design.
                    let mut tied = cone.clone();
                    for p in &mut tied.module.ports {
                        if p.signal == right {
                            p.direction = ir::Direction::Output;
                        }
                    }
                    tied.module.cells.push(ir::Cell {
                        id,
                        kind: C::Unary {
                            op: ir::UnaryOp::Copy,
                            a: left,
                            y: right,
                        },
                        span: None,
                        origin: None,
                    });
                    if case.check(&tied, limits)?.is_none() {
                        return Ok(Some(CaseInvariant {
                            span: case.span.clone(),
                            reset,
                            active,
                            valid,
                            left,
                            right,
                        }));
                    }
                }
            }
        }
        Ok(None)
    }
}
impl Obligation {
    fn check(&self, cone: &WordNetlist, limits: Limits) -> Result<Option<CaseViolation>> {
        passes::equiv::case_violation(
            cone,
            &self.matches,
            &self.path,
            self.exclusive,
            self.coverage,
            limits,
        )
    }
}

pub(super) fn verify(
    net: &WordNetlist,
    cases: &[Obligation],
    startup: Option<(Wire, Polarity)>,
    limits: Limits,
) -> Result<Vec<CaseInvariant>> {
    let mut proofs = vec![];
    if cases.is_empty() {
        return Ok(proofs);
    }
    let index = Index {
        drivers: net
            .module
            .cells
            .iter()
            .map(|c| (c.kind.output(), c))
            .collect(),
        signals: net.module.signals.iter().map(|s| (s.id, s)).collect(),
    };
    for case in cases {
        let cone = index.cone(&case.matches, &case.path, usize::MAX)?;
        let locate = |mut err: IrError| {
            err.span = Some(case.span.clone());
            err
        };
        let result = case.check(&cone, limits).map_err(locate)?;
        if let Some(reason) = result {
            if let Some(reset) = startup {
                if let Some(proof) = index.prove(case, &cone, reset, limits).map_err(locate)? {
                    proofs.push(proof);
                    continue;
                }
            }
            let message = match reason {
                CaseViolation::Overlap(..) => "qualified case has overlapping arms",
                CaseViolation::Missing => "qualified case requires full coverage or default",
            };
            let mut err = error("E_UNSUPPORTED", &case.span, message);
            if let CaseViolation::Overlap(a, b) = reason {
                for i in [a, b] {
                    let s = &case.arms[i];
                    err.notes.push(format!(
                        "matching arm at {}:{}:{}",
                        s.file, s.line, s.column
                    ));
                }
            }
            return Err(err);
        }
    }
    Ok(proofs)
}
