//! Explicit storage contracts for cells outside the Boolean Liberty subset.
use crate::TechLibrary;
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum StorageKind {
    LatchHigh,
    LatchLow,
    IcgLowAnd,
    SyncBitMask { depth: u32, width: u32 },
}

#[derive(Debug, Clone, PartialEq)]
pub struct StorageCell {
    pub name: String,
    pub area: f64,
    pub delay_ps: f64,
    pub setup_ps: f64,
    pub hold_ps: f64,
    pub pins: Vec<String>,
}

pub type StorageLibrary = BTreeMap<StorageKind, StorageCell>;

fn identifier(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_$".contains(&c))
}

pub fn parse_storage(text: &str, logic: &TechLibrary, top: &str) -> Result<StorageLibrary, String> {
    let mut cells = StorageLibrary::new();
    let inner = format!("{top}$logic");
    let mut names: HashSet<_> = logic.cells.iter().map(|c| c.name.as_str()).collect();
    names.extend([top, inner.as_str()]);
    for (i, line) in text.lines().enumerate() {
        let fields: Vec<_> = line.split('#').next().unwrap().split_whitespace().collect();
        if fields.is_empty() {
            continue;
        }
        let err = |why: &str| format!("E_STORAGE: line {}: {why}", i + 1);
        let [kind, name, area, delay, setup, hold, pins @ ..] = fields.as_slice() else {
            return Err(err(
                "expected kind, cell, area, delay, setup, hold and pins",
            ));
        };
        let (kind, n) = match *kind {
            "latch_high" => (StorageKind::LatchHigh, 3),
            "latch_low" => (StorageKind::LatchLow, 3),
            "icg_low_and" => (StorageKind::IcgLowAnd, 4),
            s => {
                let dims = s
                    .strip_prefix("sync_bitmask_")
                    .and_then(|s| s.split_once('x'))
                    .and_then(|(d, w)| Some((d.parse::<u32>().ok()?, w.parse::<u32>().ok()?)));
                let Some((depth, width)) =
                    dims.filter(|(d, w)| *d >= 2 && d.is_power_of_two() && *w > 0)
                else {
                    return Err(err("unsupported storage contract or dimensions"));
                };
                (StorageKind::SyncBitMask { depth, width }, 7)
            }
        };
        if !identifier(name) || !names.insert(name) {
            return Err(err("invalid or conflicting cell name"));
        }
        if pins.len() != n
            || !pins.iter().all(|p| identifier(p))
            || pins.iter().collect::<HashSet<_>>().len() != n
        {
            return Err(err("invalid, missing or duplicate pins"));
        }
        let number = |s: &str| {
            s.parse::<f64>()
                .ok()
                .filter(|x| x.is_finite() && *x >= 0.)
                .ok_or_else(|| err("expected finite nonnegative area and timing"))
        };
        let cell = StorageCell {
            name: name.to_string(),
            area: number(area)?,
            delay_ps: number(delay)?,
            setup_ps: number(setup)?,
            hold_ps: number(hold)?,
            pins: pins.iter().map(|p| p.to_string()).collect(),
        };
        if cell.area == 0. || cell.delay_ps == 0. {
            return Err(err("area and delay must be positive"));
        }
        if cells.insert(kind, cell).is_some() {
            return Err(err("ambiguous storage contract"));
        }
    }
    if cells.is_empty() {
        return Err("E_STORAGE: empty library".into());
    }
    Ok(cells)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_invalid_storage_models() {
        let logic = TechLibrary::default();
        let valid = "latch_low L 3 40 20 5 GN D Q";
        for bad in [
            "",
            "latch_low top 1 1 1 1 GN D Q",
            "latch_low top$logic 1 1 1 1 GN D Q",
            "latch_high L 1 1 1 1 G G Q",
            "icg_low_and C 1 1 1 1 CLK EN GCLK",
            "sync_bitmask_127x16 M 1 1 1 1 CK R W A D M Q",
            "latch_low L 1 NaN 1 1 GN D Q",
            "latch_low L 1 1 -1 1 GN D Q",
            "latch_low L 1 1 1 1 GN D Q);",
            &format!("{valid}\n{valid}"),
            &format!("{valid}\nlatch_low L2 1 1 1 1 GN D Q"),
        ] {
            assert!(parse_storage(bad, &logic, "top").is_err(), "{bad}");
        }
    }
}
