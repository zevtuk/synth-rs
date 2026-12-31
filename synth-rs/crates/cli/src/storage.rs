//! Restore the same latch and SRAM boundaries around every proved logic export.
use ir::{Direction, WordNetlist};
use rtl_lower::{latch_enable, Latch, LatchExpr, Sram, SramExpr, CLOCK_GATE, SRAM_MODEL};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
};

use techlib::storage::{StorageKind, StorageLibrary};

fn latch_kind(l: &Latch) -> StorageKind {
    if l.gated_clock.is_some() {
        StorageKind::IcgLowAnd
    } else if l.active == ir::Polarity::High {
        StorageKind::LatchHigh
    } else {
        StorageKind::LatchLow
    }
}

fn ram_kind(r: &Sram) -> StorageKind {
    StorageKind::SyncBitMask {
        depth: r.depth,
        width: r.width,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Binding {
    cells: StorageLibrary,
    counts: BTreeMap<StorageKind, u64>,
    area: f64,
}

impl Binding {
    pub fn new(cells: StorageLibrary, latches: &[Latch], srams: &[Sram]) -> Result<Self, String> {
        let mut counts = BTreeMap::new();
        for l in latches {
            *counts.entry(latch_kind(l)).or_default() += u64::from(l.width);
        }
        for r in srams {
            *counts.entry(ram_kind(r)).or_default() += 1;
        }
        let mut area = 0.;
        for (kind, count) in &counts {
            let cell = cells
                .get(kind)
                .ok_or_else(|| format!("E_STORAGE: missing cell for {kind:?}"))?;
            area += cell.area * *count as f64;
        }
        if !area.is_finite() {
            return Err("E_STORAGE: storage area overflow".into());
        }
        Ok(Self {
            cells,
            counts,
            area,
        })
    }

    pub fn report(&self, logic: f64) {
        for (kind, count) in &self.counts {
            let c = &self.cells[kind];
            println!(
                "storage cell: {} count {count} area {} delay {} setup {} hold {} ps",
                c.name, c.area, c.delay_ps, c.setup_ps, c.hold_ps
            );
        }
        println!(
            "storage map: instances {} area {} total area {}",
            self.counts.values().sum::<u64>(),
            self.area,
            logic + self.area
        );
    }

    fn emit(&self, shell: &mut String, kind: StorageKind, inst: &str, nets: &[&str]) {
        let cell = &self.cells[&kind];
        assert_eq!(cell.pins.len(), nets.len());
        let ports = cell
            .pins
            .iter()
            .zip(nets)
            .map(|(pin, net)| format!(".\\{pin} ({net})"))
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(shell, "  \\{} {inst} ({ports});", cell.name).unwrap();
    }
}

fn latch_expr(expr: LatchExpr, l: &Latch) -> String {
    use LatchExpr::*;
    match expr {
        Control => format!("\\{} ", l.control),
        Q => l.q.clone(),
        Not(x) => format!("!{}", latch_expr(*x, l)),
        And(a, b) => format!("({}& {})", latch_expr(*a, l), latch_expr(*b, l)),
    }
}

fn sram_expr(expr: SramExpr) -> String {
    use SramExpr::*;
    match expr {
        Req => "req".into(),
        We => "we".into(),
        Data => "data".into(),
        Mask => "mask".into(),
        Word => "mem[addr]".into(),
        Not(a) => format!("~{}", sram_expr(*a)),
        And(a, b) => format!("({} & {})", sram_expr(*a), sram_expr(*b)),
        Or(a, b) => format!("({} | {})", sram_expr(*a), sram_expr(*b)),
    }
}

fn range(width: u32) -> String {
    if width == 1 {
        String::new()
    } else {
        format!("[{}:0] ", width - 1)
    }
}

pub(super) fn wrap(
    net: &WordNetlist,
    latches: &[Latch],
    srams: &[Sram],
    body: String,
    binding: Option<&Binding>,
) -> Result<String, String> {
    let m = &net.module;
    let signals: BTreeMap<_, _> = m.signals.iter().map(|s| (s.id, s)).collect();
    let hidden: BTreeSet<_> = latches
        .iter()
        .flat_map(|l| {
            [Some(&l.q), Some(&l.data), l.gated_clock.as_ref()]
                .into_iter()
                .flatten()
        })
        .chain(srams.iter().flat_map(Sram::pins))
        .collect();
    let ports: Vec<_> = m
        .ports
        .iter()
        .filter(|p| !hidden.contains(&p.name))
        .map(|p| {
            let sig = signals[&p.signal];
            let dir = if p.direction == Direction::Input {
                "input"
            } else {
                "output"
            };
            let sign = if sig.signed { "signed " } else { "" };
            format!("  {dir} wire {sign}{}\\{} ", range(sig.width), p.name)
        })
        .collect();
    let mut inst = String::from("__synth_logic");
    while m.ports.iter().any(|p| p.name == inst) {
        inst.push('_')
    }
    let name = &m.name;
    let mut shell = format!(
        "// synth-rs: storage models outside logic partition proofs\nmodule \\{name} (\n{}\n);\n",
        ports.join(",\n")
    );
    for l in latches {
        let width = range(l.width);
        if let Some(b) = binding {
            writeln!(shell, "  wire {width}{}, {};", l.data, l.q).unwrap();
            let control = format!("\\{} ", l.control);
            if let Some(g) = &l.gated_clock {
                writeln!(shell, "  wire {g};").unwrap();
            }
            for bit in 0..l.width {
                let index = if l.width == 1 {
                    String::new()
                } else {
                    format!("[{bit}]")
                };
                let d = format!("{}{index}", l.data);
                let q = format!("{}{index}", l.q);
                let mut nets = vec![control.as_str(), &d, &q];
                if let Some(g) = &l.gated_clock {
                    nets.push(g);
                }
                let mut instance = format!("{}_cell_{bit}", l.q);
                while m.ports.iter().any(|p| p.name == instance) {
                    instance.push('_');
                }
                b.emit(&mut shell, latch_kind(l), &instance, &nets);
            }
            continue;
        }
        let op = if l.nonblocking { "<=" } else { "=" };
        let enable = latch_expr(latch_enable(l.active), l);
        writeln!(shell, "  wire {width}{};\n  reg {width}{};", l.data, l.q).unwrap();
        writeln!(shell, "  always @* if ({enable}) {} {op} {};", l.q, l.data).unwrap();
        if let Some(g) = &l.gated_clock {
            writeln!(shell, "  wire {g} = {};", latch_expr(CLOCK_GATE, l)).unwrap();
        }
    }
    let mut models = BTreeSet::new();
    for ram in srams {
        let width = range(ram.width);
        let addr = range(ram.depth.ilog2());
        let [req, we, a, d, mask, q] = ram.pins();
        let cell = format!("{name}$sram{}x{}", ram.depth, ram.width);
        writeln!(
            shell,
            "  wire {req}, {we};\n  wire {addr}{a};\n  wire {width}{d}, {mask}, {q};"
        )
        .unwrap();
        if let Some(b) = binding {
            b.emit(
                &mut shell,
                ram_kind(ram),
                &ram.name,
                &[&format!("\\{} ", ram.clock), req, we, a, d, mask, q],
            );
            continue;
        }
        writeln!(shell,
            "  \\{cell} {} (.clk(\\{} ), .req({req}), .we({we}), .addr({a}), .data({d}), .mask({mask}), .q({q}));",
            ram.name,ram.clock
        ).unwrap();
        models.insert((cell, ram.depth, width, addr));
    }
    let pins = m
        .ports
        .iter()
        .map(|p| format!("    .\\{} (\\{} )", p.name, p.name))
        .collect::<Vec<_>>();
    writeln!(
        shell,
        "  \\{name}$logic {inst} (\n{}\n  );\nendmodule",
        pins.join(",\n")
    )
    .unwrap();
    let header = format!("module \\{name} (");
    let (comment, rest) = body
        .split_once(&header)
        .ok_or("E_INTERNAL: missing logic module")?;
    write!(shell, "{comment}module \\{name}$logic ({rest}").unwrap();
    for (cell, depth, width, addr) in models {
        let last = depth - 1;
        let store = sram_expr(SRAM_MODEL.store);
        let load = sram_expr(SRAM_MODEL.load);
        let value = sram_expr(SRAM_MODEL.value);
        let read_value = sram_expr(SRAM_MODEL.read_value);
        writeln!(
            shell,
            r#"
// Synchronous single-port SRAM. No reset or implicit initialization.
module \{cell} (input wire clk, req, we, input wire {addr}addr,
    input wire {width}data, mask, output reg {width}q);
  reg {width}mem [0:{last}];
  always @(posedge clk) begin
    if {store} mem[addr] <= {value};
    if {load} q <= {read_value};
  end
endmodule"#
        )
        .unwrap();
    }
    Ok(shell)
}
