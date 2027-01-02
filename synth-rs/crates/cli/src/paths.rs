//! Advisory structural path ranking. No timing constraints or synthesis state are changed.
use super::Design;
use ir::{BitCellKind as B, CellKind as W, Direction, Edge, SourceSpan};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

const USAGE: &str = "E_CLI: usage: report_paths [N|all] [-depth]";
const SETUP: usize = 0;
const HOLD: usize = 1;

#[derive(Default, Clone, Copy)]
struct Step {
    score: u64,
    prev: Option<u32>,
}

#[derive(Default, Clone)]
struct Node {
    path: [Option<Step>; 2],
    loads: u32,
    op: &'static str,
    width: u32,
}

struct Boundary {
    id: String,
    clock: String,
    location: String,
    ff: Option<u32>,
}

struct Graph {
    nodes: Vec<Node>,
    sources: HashMap<u32, Boundary>,
    sinks: Vec<(Boundary, Vec<u32>)>,
    depth: bool,
}

fn location(span: Option<&SourceSpan>) -> String {
    span.map_or_else(
        || "?".into(),
        |s| format!("{}:{}:{}", s.file, s.line, s.column),
    )
}

fn clock(name: &str, edge: Edge) -> String {
    format!("{}:{edge:?}", name)
}

fn port(d: &Design, name: &str, bit: u32, at: Option<&SourceSpan>) -> Boundary {
    let mut b = Boundary {
        id: format!("io:{name}[{bit}]"),
        clock: "io".into(),
        location: location(at),
        ff: None,
    };
    for l in &d.latches {
        if name == l.q || name == l.data || l.gated_clock.as_deref() == Some(name) {
            b.id = format!("latch:{name}[{bit}]");
            b.clock = format!("{}:{:?}", l.control, l.active);
            b.location = location(Some(&l.span));
        }
    }
    for s in &d.srams {
        if s.pins().iter().any(|p| p.as_str() == name) {
            b.id = format!("sram:{name}[{bit}]");
            b.clock = clock(&s.clock, Edge::Posedge);
            b.location = location(Some(&s.span));
        }
    }
    b
}

impl Boundary {
    // Word propagation chooses an operand, not an individual launch bit.
    fn bus(mut self, width: u32) -> Self {
        if width > 1 {
            self.id.truncate(self.id.len() - 3);
            self.id.push_str("[*]");
        }
        self
    }
}

impl Graph {
    fn new(n: usize, depth: bool) -> Self {
        Self {
            nodes: vec![Node::default(); n],
            sources: HashMap::new(),
            sinks: vec![],
            depth,
        }
    }
    fn load(&mut self, id: u32) {
        self.nodes[id as usize].loads += 1;
    }
    fn source(&mut self, id: u32, b: Boundary) {
        self.sources.insert(id, b);
        self.nodes[id as usize].path = [Some(Step::default()); 2];
    }
    fn sink(&mut self, b: Boundary, inputs: Vec<u32>) {
        for &i in &inputs {
            self.load(i);
        }
        self.sinks.push((b, inputs));
    }
    fn gate(&mut self, id: u32, inputs: impl Iterator<Item = u32>, op: &'static str, width: u32) {
        let mut path = [None; 2];
        for i in inputs {
            let n = &self.nodes[i as usize];
            for mode in [SETUP, HOLD] {
                if let Some(step) = n.path[mode] {
                    let score = step.score + self.load_cost(i) + cost(op, width, self.depth);
                    if better(path[mode], score, mode) {
                        path[mode] = Some(Step {
                            score,
                            prev: Some(i),
                        });
                    }
                }
            }
        }
        let n = &mut self.nodes[id as usize];
        n.op = op;
        n.width = width;
        n.path = path;
    }
    fn load_cost(&self, i: u32) -> u64 {
        if self.depth {
            0
        } else {
            self.nodes[i as usize].loads.max(1).ilog2() as u64
        }
    }

    fn print(&self, stage: &str, limit: usize) {
        let model = if self.depth { "depth" } else { "weighted" };
        println!("R67_INFO\t{stage}\t{model}\tadvisory structural units only, no Liberty, skew, IO clocks/delays, latch borrowing, SRAM arcs, reset recovery/removal or CDC checks. ? means unknown. D and enable combined.");
        for (mode, check) in [(SETUP, "setup"), (HOLD, "hold")] {
            let mut groups = BTreeMap::<_, Vec<_>>::new();
            for (b, inputs) in &self.sinks {
                let mut best = None;
                for &i in inputs {
                    if let Some(s) = self.nodes[i as usize].path[mode] {
                        let score = s.score + self.load_cost(i);
                        if better(best, score, mode) {
                            best = Some(Step {
                                score,
                                prev: Some(i),
                            });
                        }
                    }
                }
                if let Some(s) = best {
                    groups.entry(&b.clock).or_default().push((s, b));
                } else if mode == SETUP {
                    println!(
                        "R67_SKIP\t{stage}\t{model}\t{}\t{}\tconstant-or-unreachable",
                        b.clock, b.id
                    );
                }
            }
            for (capture, mut rows) in groups {
                rows.sort_unstable_by(|(a, x), (b, y)| {
                    let order = a.score.cmp(&b.score);
                    (if mode == HOLD { order } else { order.reverse() }).then(x.id.cmp(&y.id))
                });
                for (rank, (s, b)) in rows.into_iter().take(limit).enumerate() {
                    let mut i = s.prev.unwrap();
                    let mut ops = BTreeMap::new();
                    let mut peak = 0;
                    loop {
                        let n = &self.nodes[i as usize];
                        peak = peak.max(n.loads);
                        let Some(prev) = n.path[mode].unwrap().prev else {
                            break;
                        };
                        *ops.entry((n.op, n.width)).or_insert(0u32) += 1;
                        i = prev;
                    }
                    let mut detail = format!("peak_loads={peak}");
                    for ((op, width), count) in ops {
                        write!(detail, ",{op}x{width}={count}").unwrap();
                    }
                    let src = &self.sources[&i];
                    let ff = b.ff.map_or_else(|| "-".into(), |v| v.to_string());
                    println!("R67_V1\t{stage}\t{model}\t{check}\t{capture}\t{}\t{}\t{}\t{}\t{}\t{}\t{ff}\t{detail}",rank+1,b.id,s.score,src.id,src.clock,b.location);
                }
            }
        }
    }
}

fn better(old: Option<Step>, score: u64, mode: usize) -> bool {
    match old {
        None => true,
        Some(s) if mode == SETUP => score > s.score,
        Some(s) => score < s.score,
    }
}

fn cost(op: &str, width: u32, depth: bool) -> u64 {
    if op == "wire" {
        return 0;
    }
    if depth {
        return 1;
    }
    let log = u64::from(width.max(1).ilog2());
    match op {
        "add" | "sub" | "neg" => 4 + 4 * log,
        "mul" => 8 + 8 * log,
        "compare" | "reduce" => 2 + 2 * log,
        "shift" => 4 + 4 * log,
        "mux" | "xor" => 4,
        "not" => 1,
        _ => 2,
    }
}

fn word_op(k: &W) -> &'static str {
    use ir::{BinaryOp::*, UnaryOp::*};
    match k {
        W::Unary { op: Copy, .. } | W::Concat { .. } | W::Slice { .. } | W::Extend { .. } => "wire",
        W::Unary { op: Not, .. } => "not",
        W::Unary { op: Neg, .. } => "neg",
        W::Unary { .. } => "reduce",
        W::Binary { op: Add, .. } => "add",
        W::Binary { op: Sub, .. } => "sub",
        W::Binary { op: Mul, .. } => "mul",
        W::Binary { op: Xor | Xnor, .. } => "xor",
        W::Binary {
            op: Shl | ShrArith | ShrLogical,
            ..
        } => "shift",
        W::Binary { .. } => "logic",
        W::Mux { .. } => "mux",
        W::Compare { .. } => "compare",
        _ => "constant",
    }
}

fn word(d: &Design, net: &ir::WordNetlist, depth: bool) -> Result<Graph, String> {
    let m = &net.module;
    let signals: HashMap<_, _> = m.signals.iter().map(|s| (s.id, s)).collect();
    let cells: HashMap<_, _> = m.cells.iter().map(|c| (c.id, c)).collect();
    let mut g = Graph::new(
        m.signals
            .iter()
            .map(|s| s.id.0 as usize + 1)
            .max()
            .unwrap_or(0),
        depth,
    );
    for p in &m.ports {
        let s = signals[&p.signal];
        let boundary = |i| port(d, &p.name, i, p.span.as_ref().or(s.span.as_ref()));
        if p.direction == Direction::Input {
            g.source(p.signal.0, boundary(0).bus(s.width));
        } else {
            g.load(p.signal.0);
            for i in 0..s.width {
                g.sinks.push((boundary(i), vec![p.signal.0]));
            }
        }
    }
    for c in &m.cells {
        if let W::Dff {
            d: pin,
            q,
            clk,
            clk_edge,
            en,
            ..
        } = c.kind
        {
            let sig = signals[&q];
            let name = m
                .ports
                .iter()
                .find(|p| p.signal == clk)
                .map_or("?", |p| p.name.as_str());
            let boundary = |i| Boundary {
                id: format!("reg:s{}[{i}]", q.0),
                clock: clock(name, clk_edge),
                location: location(c.origin.as_ref().or(c.span.as_ref()).or(sig.span.as_ref())),
                ff: None,
            };
            g.source(q.0, boundary(0).bus(sig.width));
            g.load(pin.0);
            for i in 0..sig.width {
                if let Some(e) = en {
                    g.load(e.0);
                }
                g.sinks.push((
                    boundary(i),
                    std::iter::once(pin.0).chain(en.map(|e| e.0)).collect(),
                ));
            }
        } else {
            for a in c.kind.inputs() {
                g.load(a.0);
            }
        }
    }
    for id in net.validate().map_err(|e| e.to_string())? {
        let k = &cells[&id].kind;
        let width = k.inputs().map(|x| signals[&x].width).max().unwrap_or(1);
        g.gate(k.output().0, k.inputs().map(|i| i.0), word_op(k), width);
    }
    Ok(g)
}

fn bits(d: &Design, b: &super::BitDesign, depth: bool) -> Graph {
    let m = &b.net.module;
    let aig = b.aig.as_ref().map(|a| &a.graph);
    let mut g = Graph::new(
        aig.map_or_else(
            || {
                m.bits
                    .iter()
                    .map(|s| s.id.0 as usize + 1)
                    .max()
                    .unwrap_or(0)
            },
            |a| a.node_count(),
        ),
        depth,
    );
    let mut ports = HashMap::new();
    let mut registers = HashMap::new();
    let mut outputs = vec![];
    for p in &m.ports {
        for (i, &id) in p.bits.iter().enumerate() {
            if p.direction == Direction::Input {
                ports.insert(id, (&p.name, i));
            } else {
                outputs.push((&p.name, i, id));
            }
        }
    }
    for c in &m.cells {
        if let B::Dff {
            q, clk, clk_edge, ..
        } = c.kind
        {
            registers.insert(
                c.id,
                (
                    q,
                    clock(ports.get(&clk).map_or("?", |(n, _)| n.as_str()), clk_edge),
                    c,
                ),
            );
        }
    }
    // Avoid a second full bit index on the AIG path.
    let mut boundary = vec![
        false;
        m.bits
            .iter()
            .map(|s| s.id.0 as usize + 1)
            .max()
            .unwrap_or(0)
    ];
    for p in &m.ports {
        for bit in &p.bits {
            boundary[bit.0 as usize] = true;
        }
    }
    for (q, _, _) in registers.values() {
        boundary[q.0 as usize] = true;
    }
    let names: HashMap<_, _> = m
        .bits
        .iter()
        .filter(|s| boundary[s.id.0 as usize])
        .map(|s| (s.id, s))
        .collect();
    let register = |id: ir::CellId| {
        let (q, clk, c) = &registers[&id];
        let s = names[q];
        Boundary {
            id: format!("reg:{}", s.name),
            clock: clk.clone(),
            location: location(c.origin.as_ref().or(c.span.as_ref()).or(s.span.as_ref())),
            ff: Some(id.0),
        }
    };
    let input = |id: ir::BitId| {
        let (name, i) = ports[&id];
        port(d, name, i as u32, names[&id].span.as_ref())
    };
    for (index, (name, i, id)) in outputs.iter().enumerate() {
        let node = aig.map_or(id.0, |a| a.outputs[index].literal.node.0);
        g.sink(
            port(d, name, *i as u32, names[id].span.as_ref()),
            vec![node],
        );
    }
    if let Some(a) = aig {
        for p in &a.inputs {
            g.source(
                p.node.0,
                match p.source {
                    ir::AigSource::Port(id) => input(id),
                    ir::AigSource::Q(id) => register(id),
                },
            );
        }
        for ff in &a.dffs {
            g.sink(
                register(ff.id),
                std::iter::once(ff.d.node.0)
                    .chain(ff.en.map(|v| v.node.0))
                    .collect(),
            );
        }
        for n in &a.and_nodes {
            g.load(n.a.node.0);
            g.load(n.b.node.0);
        }
        for n in &a.and_nodes {
            g.gate(n.id.0, [n.a.node.0, n.b.node.0].into_iter(), "and", 1);
        }
    } else {
        for &id in ports.keys() {
            g.source(id.0, input(id));
        }
        for c in &m.cells {
            if let B::Dff { q, d, en, .. } = c.kind {
                g.source(q.0, register(c.id));
                g.sink(
                    register(c.id),
                    std::iter::once(d.0).chain(en.map(|v| v.0)).collect(),
                );
            } else {
                for i in c.kind.inputs() {
                    g.load(i.0);
                }
            }
        }
        for c in &m.cells {
            let op = match c.kind {
                B::Dff { .. } => continue,
                B::Buf { .. } => "wire",
                B::Not { .. } => "not",
                B::Mux2 { .. } => "mux",
                B::Xor2 { .. } | B::Xnor2 { .. } => "xor",
                _ => "logic",
            };
            g.gate(c.kind.output().0, c.kind.inputs().map(|i| i.0), op, 1);
        }
    }
    g
}

pub(super) fn report(args: &[&str], d: &Design) -> Result<(), String> {
    let (args, depth) = match args {
        [rest @ .., "-depth"] => (rest, true),
        _ => (args, false),
    };
    let limit = match args {
        [] => 20,
        ["all"] => usize::MAX,
        [n] => n.parse::<usize>().ok().filter(|&k| k > 0).ok_or(USAGE)?,
        _ => return Err(USAGE.into()),
    };
    match &d.bits {
        Some(b) if b.mapped.is_some() => {
            return Err("E_CLI: report_paths requires an unmapped design".into())
        }
        Some(b) => bits(d, b, depth).print(if b.aig.is_some() { "aig" } else { "bit" }, limit),
        None => word(
            d,
            d.net.as_ref().ok_or("E_CLI: report_paths requires synth")?,
            depth,
        )?
        .print("word", limit),
    }
    Ok(())
}
