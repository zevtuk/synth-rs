//! Pre-layout maximum delays in ns as a function of capacitive load in pF.
use crate::{error, CellModel, Edge, LibError, ResetKind};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub enum Delay {
    Scalar(f64),
    /// Row-major NLDM samples. Input transitions are in ns, output loads in pF.
    Surface {
        slew_ns: Vec<f64>,
        load_pf: Vec<f64>,
        rows: Vec<Vec<f64>>,
    },
    /// Strictly increasing (load in pF, delay in ns) samples.
    Load(Vec<(f64, f64)>),
}

fn nonnegative(v: f64) -> bool {
    v.is_finite() && v >= 0.0
}

pub(crate) fn axis_valid(axis: &[f64]) -> bool {
    axis.len() >= 2 && axis.iter().copied().all(nonnegative) && axis.windows(2).all(|p| p[0] < p[1])
}

fn bracket(axis: &[f64], x: f64, unit: &str) -> Result<(usize, f64), LibError> {
    if !nonnegative(x) || x < axis[0] || x > axis[axis.len() - 1] {
        return Err(error(format!("{x} {unit} outside characterized range")));
    }
    let i = axis.partition_point(|&v| v < x).max(1);
    Ok((i - 1, (x - axis[i - 1]) / (axis[i] - axis[i - 1])))
}

impl Delay {
    pub fn at_slew(&self, slew: f64, load: f64) -> Result<f64, LibError> {
        let Self::Surface {
            slew_ns,
            load_pf,
            rows,
        } = self
        else {
            return self.at(load);
        };
        self.validate()?;
        let (i, u) = bracket(slew_ns, slew, "ns")?;
        let (j, v) = bracket(load_pf, load, "pF")?;
        let mix = |a: f64, b: f64, w: f64| if w == 1.0 { b } else { (b - a).mul_add(w, a) };
        let row = |k: usize| mix(rows[k][j], rows[k][j + 1], v);
        let y = mix(row(i), row(i + 1), u);
        if !y.is_finite() {
            return Err(error("invalid interpolated table value"));
        }
        Ok(y)
    }

    pub(crate) fn validate(&self) -> Result<(), LibError> {
        match self {
            Self::Surface {
                slew_ns,
                load_pf,
                rows,
            } if axis_valid(slew_ns)
                && axis_valid(load_pf)
                && rows.len() == slew_ns.len()
                && rows
                    .iter()
                    .all(|r| r.len() == load_pf.len() && r.iter().copied().all(f64::is_finite)) =>
            {
                Ok(())
            }
            Self::Scalar(v) if nonnegative(*v) => Ok(()),
            Self::Load(points)
                if points.len() >= 2
                    && points
                        .iter()
                        .all(|&(x, y)| nonnegative(x) && nonnegative(y))
                    && points.windows(2).all(|p| p[0].0 < p[1].0) =>
            {
                Ok(())
            }
            _ => Err(error("invalid delay or load axis")),
        }
    }

    pub fn at(&self, load_pf: f64) -> Result<f64, LibError> {
        self.validate()?;
        if !nonnegative(load_pf) {
            return Err(error("invalid load in pF"));
        }
        let points = match self {
            Self::Scalar(value) => return Ok(*value),
            Self::Load(points) => points,
            Self::Surface { .. } => return Err(error("input transition required for 2D timing")),
        };
        let i = points.partition_point(|&(x, _)| x < load_pf);
        if i == points.len() || load_pf < points[0].0 {
            return Err(error(format!(
                "load {load_pf} pF outside characterized range"
            )));
        }
        let (x1, y1) = points[i];
        if load_pf == x1 {
            return Ok(y1);
        }
        let (x0, y0) = points[i - 1];
        let fraction = (load_pf - x0) / (x1 - x0);
        let value = (y1 - y0).mul_add(fraction, y0);
        if !nonnegative(value) {
            return Err(error("invalid interpolated delay"));
        }
        Ok(value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArcKind {
    Combinational,
    ClockToQ(Edge),
    Setup(Edge),
}

#[derive(Debug, Clone, PartialEq)]
pub struct TimingArc {
    /// Source input for logic, clock input for clock-to-Q and setup.
    pub related_pin: String,
    /// Output for delays, constrained input for setup.
    pub pin: String,
    pub kind: ArcKind,
    pub rise: Delay,
    pub fall: Delay,
    /// Output rise and fall slews, in that order.
    pub transitions: Option<[Delay; 2]>,
    pub sense: Option<Sense>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sense {
    Positive,
    Negative,
    NonUnate,
}

impl TimingArc {
    pub fn max_ns(&self, load_pf: f64) -> Result<f64, LibError> {
        Ok(self.rise.at(load_pf)?.max(self.fall.at(load_pf)?))
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TimingModel {
    pub capacitance_pf: BTreeMap<String, f64>,
    pub edge_capacitance_pf: BTreeMap<String, [f64; 2]>,
    pub arcs: Vec<TimingArc>,
}

impl CellModel {
    // Validation has established that this input influences the output.
    pub(crate) fn sense(&self, arc: &TimingArc) -> Sense {
        let mask = 1usize
            << self
                .input_pins
                .iter()
                .position(|p| p == &arc.related_pin)
                .unwrap();
        let table = self
            .output_pins
            .iter()
            .find(|o| o.name == arc.pin)
            .unwrap()
            .function
            .as_ref()
            .unwrap()
            .as_bytes();
        let mut positive = false;
        let mut negative = false;
        for i in 0..table.len() {
            if i & mask == 0 {
                positive |= table[i] < table[i | mask];
                negative |= table[i] > table[i | mask];
            }
        }
        match (positive, negative) {
            (true, false) => Sense::Positive,
            (false, true) => Sense::Negative,
            _ => Sense::NonUnate,
        }
    }

    pub fn require_timing(&self) -> Result<&TimingModel, LibError> {
        self.validate()?;
        self.timing
            .as_ref()
            .ok_or_else(|| error(format!("cell {} has no timing model", self.name)))
    }
}

impl TimingModel {
    pub fn arc(&self, related_pin: &str, pin: &str) -> Result<&TimingArc, LibError> {
        self.arcs
            .iter()
            .find(|a| a.related_pin == related_pin && a.pin == pin)
            .ok_or_else(|| error(format!("missing timing arc {related_pin} to {pin}")))
    }

    pub(crate) fn validate(&self, cell: &CellModel) -> Result<(), LibError> {
        let invalid = |msg: &str| error(format!("cell {}: {msg}", cell.name));
        for name in &cell.input_pins {
            if !self
                .capacitance_pf
                .get(name)
                .is_some_and(|&v| nonnegative(v))
            {
                return Err(invalid(&format!(
                    "missing or invalid capacitance on {name}"
                )));
            }
        }
        if self.capacitance_pf.len() != cell.input_pins.len() {
            return Err(invalid("capacitance on non-input pin"));
        }
        for (name, pair) in &self.edge_capacitance_pf {
            if !self.capacitance_pf.contains_key(name) || !pair.iter().copied().all(nonnegative) {
                return Err(invalid("invalid directional pin capacitance"));
            }
        }
        let mut has_transition = BTreeMap::new();
        let mut expected = BTreeMap::new();
        for out in &cell.output_pins {
            if let Some(table) = &out.function {
                let rows = table.as_bytes();
                for (bit, input) in cell.input_pins.iter().enumerate() {
                    if (0..rows.len()).any(|i| rows[i] != rows[i ^ (1 << bit)]) {
                        expected.insert((input, &out.name), ArcKind::Combinational);
                    }
                }
            }
        }
        if let Some(ff) = &cell.ff {
            expected.insert(
                (&ff.clock_pin, &ff.state_pin),
                ArcKind::ClockToQ(ff.clock_edge),
            );
            let reset = ff.reset.as_ref().filter(|r| r.kind == ResetKind::Sync);
            for pin in [
                Some(&ff.data_pin),
                ff.enable.as_ref().map(|e| &e.pin),
                reset.map(|r| &r.pin),
            ]
            .into_iter()
            .flatten()
            {
                expected.insert((&ff.clock_pin, pin), ArcKind::Setup(ff.clock_edge));
            }
        }
        for arc in &self.arcs {
            if expected.remove(&(&arc.related_pin, &arc.pin)) != Some(arc.kind) {
                return Err(invalid(&format!(
                    "unexpected or duplicate {:?} arc {} to {}",
                    arc.kind, arc.related_pin, arc.pin
                )));
            }
            if has_transition
                .insert(&arc.pin, arc.transitions.is_some())
                .is_some_and(|prior| prior != arc.transitions.is_some())
            {
                return Err(invalid("inconsistent transition coverage on output"));
            }
            let surface = matches!(arc.rise, Delay::Surface { .. })
                || matches!(arc.fall, Delay::Surface { .. });
            if surface && arc.transitions.is_none() {
                return Err(invalid("2D timing requires output transition tables"));
            }
            if let Some(tables) = &arc.transitions {
                if arc.kind != ArcKind::Combinational {
                    return Err(invalid("transition tables require combinational arc"));
                }
                for table in tables {
                    table.validate()?;
                    if matches!(table, Delay::Surface { rows, .. } if rows.iter().flatten().any(|v| *v < 0.))
                    {
                        return Err(invalid("negative transition time"));
                    }
                }
            }
            if let Some(sense) = arc.sense {
                if arc.kind != ArcKind::Combinational || sense != cell.sense(arc) {
                    return Err(invalid("timing_sense disagrees with function"));
                }
            }
            for d in [&arc.rise, &arc.fall] {
                d.validate()?;
                if matches!(arc.kind, ArcKind::Setup(_)) && !matches!(d, Delay::Scalar(_)) {
                    return Err(invalid("setup requires scalar constraints"));
                }
            }
        }
        if let Some(((a, b), _)) = expected.first_key_value() {
            return Err(invalid(&format!("missing timing arc {a} to {b}")));
        }
        Ok(())
    }
}
