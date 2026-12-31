//! Validated, area and optional timing Liberty models. See the crate README for the subset.
mod boolean;
pub mod graph;
pub use graph::{build_timing_graph, TimingGraph};
mod liberty;
mod mapped;
mod sdc;
pub use sdc::{parse_sdc, Clock, TimingConstraints};
pub mod sta;
pub mod storage;
mod timing;
pub use mapped::{validate_mapped, MappedStats};
pub use sta::{analyze_timing, TimingReport};
pub use timing::{ArcKind, Delay, Sense, TimingArc, TimingModel};

pub use ir::{Edge, IrError as LibError, Polarity, ResetKind};
pub use liberty::{parse_liberty, parse_liberty_comb, CombinationalImport};
use std::collections::HashSet;

/// Explicit truth tables are exponential in the number of inputs.
pub const MAX_INPUTS: usize = 12;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TechLibrary {
    pub name: String,
    pub revision: Option<String>,
    pub cells: Vec<CellModel>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CellModel {
    pub name: String,
    pub area: f64,
    pub pg_pins: Vec<String>,
    /// Pin j receives bit j of the truth-table index.
    pub input_pins: Vec<String>,
    pub output_pins: Vec<OutputPinModel>,
    pub ff: Option<FfModel>,
    pub timing: Option<TimingModel>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputPinModel {
    pub name: String,
    /// ASCII binary truth table, absent only for the state output.
    pub function: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FfModel {
    pub state_pin: String,
    pub clock_pin: String,
    pub clock_edge: Edge,
    pub data_pin: String,
    pub enable: Option<Enable>,
    pub reset: Option<Reset>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Enable {
    pub pin: String,
    pub active: Polarity,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reset {
    pub pin: String,
    pub kind: ResetKind,
    pub active: Polarity,
    pub value: bool,
}

fn error(message: impl Into<String>) -> LibError {
    LibError {
        code: "E_LIB",
        layer: "techlib",
        message: message.into(),
        span: None,
        notes: vec![],
    }
}

fn identifier(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

impl TechLibrary {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    pub fn cell(&self, name: &str) -> Option<&CellModel> {
        self.cells.iter().find(|c| c.name == name)
    }

    pub fn validate(&self) -> Result<(), LibError> {
        if !identifier(&self.name) || self.cells.is_empty() {
            return Err(error("library needs a valid name and at least one cell"));
        }
        let mut names = HashSet::new();
        for cell in &self.cells {
            if !names.insert(&cell.name) {
                return Err(error(format!("duplicate cell {}", cell.name)));
            }
            if cell.timing.is_some() != self.cells[0].timing.is_some() {
                return Err(error("mixed timed and area-only cells"));
            }
            cell.validate()?;
        }
        Ok(())
    }
}

impl CellModel {
    pub fn validate(&self) -> Result<(), LibError> {
        let invalid = |reason: &str| error(format!("cell {}: {reason}", self.name));
        if !identifier(&self.name) || !self.area.is_finite() || self.area < 0.0 {
            return Err(invalid("invalid name or area"));
        }
        if self.input_pins.len() > MAX_INPUTS || self.output_pins.is_empty() {
            return Err(invalid("too many inputs or no outputs"));
        }
        let mut names = HashSet::new();
        for name in self
            .pg_pins
            .iter()
            .chain(&self.input_pins)
            .chain(self.output_pins.iter().map(|o| &o.name))
        {
            if !identifier(name) || !names.insert(name) {
                return Err(invalid(&format!("invalid or duplicate pin {name}")));
            }
        }
        if let Some(ff) = &self.ff {
            if !self.output_pins.iter().any(|o| o.name == ff.state_pin) {
                return Err(invalid("missing state output"));
            }
            let roles = [
                Some(&ff.clock_pin),
                Some(&ff.data_pin),
                ff.enable.as_ref().map(|e| &e.pin),
                ff.reset.as_ref().map(|r| &r.pin),
            ];
            let mut used = HashSet::new();
            for pin in roles.into_iter().flatten() {
                if !self.input_pins.contains(pin) || !used.insert(pin) {
                    return Err(invalid(&format!("unknown or reused FF input {pin}")));
                }
            }
            if used.len() != self.input_pins.len() {
                return Err(invalid("unsupported extra FF inputs"));
            }
        }
        for out in &self.output_pins {
            let state = self.ff.as_ref().is_some_and(|f| f.state_pin == out.name);
            match (&out.function, state) {
                (None, true) => (),
                (Some(t), false)
                    if t.len() == 1 << self.input_pins.len()
                        && t.bytes().all(|b| matches!(b, b'0' | b'1')) => {}
                _ => return Err(invalid(&format!("invalid function for {}", out.name))),
            }
        }
        if let Some(timing) = &self.timing {
            timing.validate(self)?;
        }
        Ok(())
    }
}
