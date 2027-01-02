//! Bind each AIG state boundary to one library FF and restore the bit interface.
use super::{
    cache,
    cover::{candidates, error},
    materialize::allocate,
    verify, CombinationalCover,
};
use crate::{aig::MAX_CUT_SIZE, equiv::sat::Limits, NetlistStats, ProofStats, ProofStatus};
use ir::{
    Aig, AigSource, BitCellKind, BitNetlist, CellId, DffBoundary, Direction, Instance, InstanceId,
    IrError, Literal, MappedNetlist, Polarity,
};
use std::collections::{BTreeMap, BTreeSet};
use techlib::{CellModel, TechLibrary};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TechMapPass {
    pub k: usize,
}

impl Default for TechMapPass {
    fn default() -> Self {
        Self { k: MAX_CUT_SIZE }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TechMapStats {
    pub k: usize,
    pub before: NetlistStats,
    pub aig_nodes: usize,
    pub bits: usize,
    pub instances: usize,
    pub registers: usize,
    pub area: f64,
    pub pruned: bool,
    pub depth: usize,
    /// Total area and depth before an accepted untimed cut replacement pass.
    pub before_recovery: Option<(f64, usize)>,
    pub timing: Option<super::TimingSearch>,
    pub cover_proof: ProofStats,
    pub proof: ProofStatus,
    pub proof_stats: ProofStats,
}

/// The bit design supplies the external interface and the independent SAT reference.
pub fn techmap(
    bits: &BitNetlist,
    g: &Aig,
    lib: &TechLibrary,
) -> Result<(MappedNetlist, TechMapStats), IrError> {
    TechMapPass::default().run(bits, g, lib)
}

impl TechMapPass {
    pub fn run(
        &self,
        bits: &BitNetlist,
        g: &Aig,
        lib: &TechLibrary,
    ) -> Result<(MappedNetlist, TechMapStats), IrError> {
        self.run_with_limits(bits, g, lib, Limits::default())
    }

    pub fn run_with_limits(
        &self,
        bits: &BitNetlist,
        g: &Aig,
        lib: &TechLibrary,
        limits: Limits,
    ) -> Result<(MappedNetlist, TechMapStats), IrError> {
        self.map(bits, g, lib, limits, None, None)
    }

    /// Start from the area cover and re-match critical cuts under fixed SDC.
    pub fn run_timed(
        &self,
        bits: &BitNetlist,
        g: &Aig,
        lib: &TechLibrary,
        limits: Limits,
        sdc: &techlib::TimingConstraints,
        goal: super::TimingGoal,
    ) -> Result<(MappedNetlist, TechMapStats), IrError> {
        self.map(bits, g, lib, limits, Some((sdc, goal)), None)
    }

    /// Reuse a verified selection hint, rebuilding and proving the cover afresh.
    pub fn run_cached(
        &self,
        bits: &BitNetlist,
        g: &Aig,
        lib: &TechLibrary,
        limits: Limits,
        goal: Option<(&techlib::TimingConstraints, super::TimingGoal)>,
        cache: &cache::CoverCache,
    ) -> Result<(MappedNetlist, TechMapStats), IrError> {
        self.map(bits, g, lib, limits, goal, Some(cache))
    }

    fn map(
        &self,
        bits: &BitNetlist,
        g: &Aig,
        lib: &TechLibrary,
        limits: Limits,
        goal: Option<(&techlib::TimingConstraints, super::TimingGoal)>,
        cache: Option<&cache::CoverCache>,
    ) -> Result<(MappedNetlist, TechMapStats), IrError> {
        bits.validate()?;
        let cuts = ir::trace::enter("cover.candidates", g.node_count());
        let (choices, cost) = candidates(g, lib, self.k)?;
        drop(cuts);
        check_interface(bits, g)?;
        // Only the requested enable phase changes. Cut functions are unchanged.
        let mut physical = g.clone();
        let mut models = BTreeMap::new();
        for ff in &mut physical.dffs {
            let (cell, pin) = choose(ff, lib, &cost)?;
            ff.en = pin;
            models.insert(ff.id, cell);
        }
        let select_span = ir::trace::enter("cover.select", physical.node_count());
        let entry = cache.map(|c| c.entry(&physical, lib, self.k, limits, goal));
        let ((gates, pruned), pending) =
            cache::select(entry.as_ref(), &physical, &choices, &cost, self.k)?;
        drop(select_span);
        let recovery = ir::trace::enter("cover.recover", gates.len());
        let alternative = if goal.is_none() && pruned && !models.is_empty() {
            super::recovery::recover(&physical, &choices, &cost, &gates)
        } else {
            None
        };
        drop(recovery);
        let cover = super::materialize::build(&physical, lib, gates, pruned, limits)?;
        let (pruned, mut cover_proof) = (cover.pruned, cover.proof_stats);
        let slice = goal.map(|_| cover.slice.clone());
        let mut net = assemble(bits, &physical, &models, cover)?;
        let mut timing = None;
        if let (Some((sdc, goal)), Some(mut slice)) = (goal, slice) {
            let _timing = ir::trace::enter("timing.refine", net.module.instances.len());
            let search = super::timing::refine(&mut net, lib, sdc, self.k, goal)?;
            if search.changes > 0 {
                // Assembly preserves combinational wire IDs and appends FFs.
                // Recheck the actual replacements on the original AIG boundary.
                slice.module.instances = net
                    .module
                    .instances
                    .iter()
                    .filter(|i| lib.cell(&i.cell).unwrap().ff.is_none())
                    .cloned()
                    .collect();
                let live: BTreeSet<_> = slice
                    .module
                    .instances
                    .iter()
                    .flat_map(|i| i.pins.values().copied())
                    .chain(
                        slice
                            .module
                            .ports
                            .iter()
                            .flat_map(|p| p.bits.iter().copied()),
                    )
                    .collect();
                slice.module.bits = net
                    .module
                    .bits
                    .iter()
                    .filter(|b| live.contains(&b.id))
                    .cloned()
                    .collect();
                techlib::validate_mapped(&slice, lib)?;
                cover_proof = super::materialize::prove(&physical, lib, &slice, limits)?;
            }
            timing = Some(search);
        }
        let (mut measured, mut proof_stats) = verify::check(bits, &net, lib, limits)?;
        let mut before_recovery = None;
        if let Some(better) = alternative {
            // Local costs count literal drivers. Assembly can coalesce
            // physical cells, so compare complete covers before committing.
            let trial = || -> Result<_, IrError> {
                let alt = super::materialize::build(&physical, lib, better, pruned, limits)?;
                let proof = alt.proof_stats;
                let candidate = assemble(bits, &physical, &models, alt)?;
                let (after, stats) = verify::check(bits, &candidate, lib, limits)?;
                Ok((candidate, after, stats, proof))
            };
            match trial() {
                Ok((candidate, after, stats, proof))
                    if after.area < measured.area && after.depth <= measured.depth =>
                {
                    before_recovery = Some((measured.area, measured.depth));
                    net = candidate;
                    measured = after;
                    proof_stats = stats;
                    cover_proof = proof;
                }
                Ok(_) => {}
                Err(e) if e.code == "E_LIMIT" => {}
                Err(e) => return Err(e),
            }
        }
        let stats = TechMapStats {
            k: self.k,
            before: NetlistStats::measure(bits),
            aig_nodes: g.node_count(),
            bits: net.module.bits.len(),
            instances: net.module.instances.len(),
            registers: models.len(),
            area: measured.area,
            depth: measured.depth,
            pruned,
            before_recovery,
            timing,
            cover_proof,
            proof: ProofStatus::Equivalent,
            proof_stats,
        };
        if let Some(pending) = pending.filter(|_| {
            goal.and_then(|(_, g)| g.max_area)
                .is_none_or(|cap| stats.area <= cap)
        }) {
            pending.publish();
        }
        Ok((net, stats))
    }
}

fn check_interface(bits: &BitNetlist, g: &Aig) -> Result<(), IrError> {
    let mut missing: BTreeSet<_> = bits
        .module
        .ports
        .iter()
        .filter(|p| p.direction == Direction::Input)
        .flat_map(|p| p.bits.iter().copied().map(AigSource::Port))
        .collect();
    for c in &bits.module.cells {
        if matches!(c.kind, BitCellKind::Dff { .. }) {
            missing.insert(AigSource::Q(c.id));
        }
    }
    let width: usize = bits
        .module
        .ports
        .iter()
        .filter(|p| p.direction == Direction::Output)
        .map(|p| p.bits.len())
        .sum();
    if bits.module.name != g.name
        || width != g.outputs.len()
        || g.inputs.iter().any(|p| !missing.remove(&p.source))
    {
        return Err(error("AIG interface differs from the bit design"));
    }
    for ff in &g.dffs {
        missing.remove(&AigSource::Port(ff.clk));
    }
    if !missing.is_empty() {
        return Err(error(format!("missing AIG sources: {missing:?}")));
    }
    Ok(())
}

// Use exact control metadata. Enable is an active-high *function* in the
// graph, so an active-low pin requests its complement from the cover.
fn choose<'a>(
    ff: &DffBoundary,
    lib: &'a TechLibrary,
    cost: &BTreeMap<Literal, f64>,
) -> Result<(&'a CellModel, Option<Literal>), IrError> {
    let reset = ff.reset.map(|r| (r.kind, r.active, r.value));
    let feasible = lib.cells.iter().filter_map(|cell| {
        let model = cell.ff.as_ref()?;
        let cell_reset = model.reset.as_ref().map(|r| (r.kind, r.active, r.value));
        if ff.clk_edge != model.clock_edge || reset != cell_reset {
            return None;
        }
        let (pin, drive) = match (ff.en, &model.enable) {
            (None, None) => (None, 0.),
            (Some(en), Some(e)) => {
                let pin = if e.active == Polarity::Low { !en } else { en };
                (Some(pin), *cost.get(&pin)?)
            }
            _ => return None,
        };
        Some((cell, pin, cell.area + drive))
    });
    let best = feasible.min_by(|a, b| {
        a.2.total_cmp(&b.2)
            .then_with(|| a.0.area.total_cmp(&b.0.area))
    });
    let Some((cell, pin, _)) = best else {
        return Err(error(format!(
            "DFF {} has no compatible, drivable cell in {} (edge {:?}, reset {:?}, enable {:?})",
            ff.id.0, lib.name, ff.clk_edge, reset, ff.en
        )));
    };
    Ok((cell, pin))
}

fn assemble(
    bits: &BitNetlist,
    g: &Aig,
    models: &BTreeMap<CellId, &CellModel>,
    cover: CombinationalCover,
) -> Result<MappedNetlist, IrError> {
    let CombinationalCover {
        slice: mut net,
        wires,
        ..
    } = cover;
    net.module.name = g.name.clone();
    let mut inputs = BTreeMap::new();
    for p in &g.inputs {
        if let AigSource::Port(bit) = p.source {
            inputs.insert(bit, wires[&Literal::positive(p.node)]);
        }
    }
    let mut outputs = g.outputs.iter().map(|p| wires[&p.literal]);
    let mut ports = bits.module.ports.clone();
    for p in &mut ports {
        for bit in &mut p.bits {
            *bit = match p.direction {
                Direction::Output => outputs.next().expect("checked output width"),
                Direction::Input => match inputs.get(bit) {
                    Some(&id) => id,
                    None => {
                        let id = allocate(&mut net)?;
                        inputs.insert(*bit, id);
                        id
                    }
                },
            };
        }
    }
    net.module.ports = ports;

    // Reserve the source DFF IDs. The proof recovers state correspondence
    // from these IDs alone, including after arbitrary instance reordering.
    let mut free = (0..=u32::MAX).filter(|&id| !models.contains_key(&CellId(id)));
    for inst in &mut net.module.instances {
        inst.id = InstanceId(free.next().ok_or_else(|| error("instance IDs exhausted"))?);
    }
    let source: BTreeMap<_, _> = bits.module.cells.iter().map(|c| (c.id, c)).collect();
    for ff in &g.dffs {
        let cell = models[&ff.id];
        let model = cell.ff.as_ref().expect("selected FF");
        let clk = *inputs
            .get(&ff.clk)
            .ok_or_else(|| error(format!("DFF {} has unknown clock", ff.id.0)))?;
        let mut pins = BTreeMap::from([
            (model.state_pin.clone(), wires[&Literal::positive(ff.q)]),
            (model.clock_pin.clone(), clk),
            (model.data_pin.clone(), wires[&ff.d]),
        ]);
        if let (Some(e), Some(l)) = (&model.enable, ff.en) {
            pins.insert(e.pin.clone(), wires[&l]);
        }
        if let (Some(r), Some(control)) = (&model.reset, ff.reset) {
            pins.insert(r.pin.clone(), wires[&control.rst]);
        }
        for out in &cell.output_pins {
            if out.name != model.state_pin {
                pins.insert(out.name.clone(), allocate(&mut net)?);
            }
        }
        let origin = source[&ff.id];
        net.module.instances.push(Instance {
            id: InstanceId(ff.id.0),
            cell: cell.name.clone(),
            pins,
            span: origin.span.clone(),
            origin: origin.origin.clone(),
        });
    }
    Ok(net)
}
