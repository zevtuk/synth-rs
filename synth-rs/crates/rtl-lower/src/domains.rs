//! Structural induction for a fully reset set of explicit clock domains.
use super::*;

#[derive(Debug)]
pub struct DomainProof {
    pub clock: String,
    pub reset: String,
    pub active: Polarity,
    pub registers: usize,
}

/// All resets stay asserted through at least one rising edge of every
/// listed clock. Observation starts only after this common boundary.
pub fn lower_with_domains(
    design: &ValidatedDesign,
    domains: &[(&str, &str, Polarity)],
    limits: Limits,
) -> Result<(Hardware, Vec<DomainProof>)> {
    let resets: Vec<_> = domains.iter().map(|&(_, r, p)| (r, p)).collect();
    let (hw, span) = build(design, &resets, None, limits)?;
    let fail = |msg| error("E_RESET", &span, msg);
    let m = &hw.net.module;
    let pin = |name: &str| {
        m.ports
            .iter()
            .find(|p| p.name == name && p.direction == ir::Direction::Input)
            .map(|p| p.signal)
            .filter(|id| {
                m.signals
                    .iter()
                    .any(|s| s.id == *id && s.width == 1 && !s.signed)
            })
            .ok_or_else(|| fail("domain controls require direct scalar inputs"))
    };
    let mut clocks = Map::new();
    let mut levels = Map::new();
    let mut proofs = Vec::new();
    for &(clock, reset, active) in domains {
        let clk = pin(clock)?;
        let rst = pin(reset)?;
        if clocks.insert(clk, (rst, active, proofs.len())).is_some()
            || levels.insert(rst, active).is_some_and(|old| old != active)
        {
            return Err(fail("duplicate clock or conflicting reset polarity"));
        }
        proofs.push(DomainProof {
            clock: clock.into(),
            reset: reset.into(),
            active,
            registers: 0,
        });
    }
    if clocks.is_empty() || clocks.keys().any(|c| levels.contains_key(c)) {
        return Err(fail("expected disjoint clock and reset inputs"));
    }
    // Base: every Q is forced to a constant on every edge of its clock
    // during startup, regardless of D, enable, or other domains. Once
    // forced it holds or reloads that constant until the boundary.
    // Step: identical Q and inputs give identical next Q for any edge set.
    for cell in &m.cells {
        if let C::Dff {
            clk,
            clk_edge,
            reset,
            ..
        } = &cell.kind
        {
            let Some(&(rst, active, i)) = clocks.get(clk) else {
                return Err(fail("missing clock domain"));
            };
            if *clk_edge != ir::Edge::Posedge
                || !reset.as_ref().is_some_and(|r| {
                    r.kind == ir::ResetKind::Sync && r.rst == rst && r.active == active
                })
            {
                return Err(fail(
                    "every domain register needs its declared synchronous reset",
                ));
            }
            proofs[i].registers += 1;
        }
    }
    if proofs.iter().any(|p| p.registers == 0) {
        return Err(fail("unused clock domain"));
    }
    Ok((hw, proofs))
}
