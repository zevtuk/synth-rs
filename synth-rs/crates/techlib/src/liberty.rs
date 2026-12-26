use crate::{boolean::Expr, *};
use ir::SourceSpan;
use std::collections::BTreeMap;

/// Parse one complete Liberty library. The file name is used only in diagnostics.
pub fn parse_liberty(file: &str, source: &str) -> Result<TechLibrary, LibError> {
    let mut p = Parser { source, pos: 0 };
    let result = p.library();
    result.map_err(|mut e| {
        let start = p.pos;
        let before = &source[..start];
        e.span = Some(SourceSpan {
            file: file.into(),
            start: start as u64,
            end: (start + source[start..].chars().next().map_or(0, char::len_utf8)) as u64,
            line: 1 + before.bytes().filter(|&b| b == b'\n').count() as u32,
            column: 1 + before.rsplit('\n').next().unwrap().len() as u32,
        });
        e
    })
}

struct Parser<'a> {
    source: &'a str,
    pos: usize,
}
struct Group<'a> {
    pos: usize,
    kind: &'a str,
    name: &'a str,
    inverse: Option<&'a str>,
    attrs: BTreeMap<&'a str, (usize, &'a str)>,
    children: Vec<Group<'a>>,
}

impl<'a> Group<'a> {
    fn attr(&self, key: &str) -> Option<&'a str> {
        self.attrs.get(key).map(|(_, v)| *v)
    }
    fn required(&self, key: &str) -> Result<&'a str, LibError> {
        self.attr(key)
            .ok_or_else(|| error(format!("{} {} requires {key}", self.kind, self.name)))
    }
    fn expr(&self, key: &str, pos: &mut usize) -> Result<Expr<'a>, LibError> {
        let value = self.required(key)?;
        *pos = self.attrs[key].0;
        Expr::parse(value)
    }
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.source[self.pos..]
    }
    fn skip(&mut self) -> Result<(), LibError> {
        loop {
            self.pos = self.source.len()
                - self
                    .rest()
                    .trim_start_matches(|c: char| c.is_ascii_whitespace())
                    .len();
            if let Some(body) = self.rest().strip_prefix("/*") {
                self.pos += 4 + body
                    .find("*/")
                    .ok_or_else(|| error("unterminated comment"))?;
            } else if self.rest().starts_with("//") {
                self.pos += self.rest().find('\n').unwrap_or(self.rest().len());
            } else {
                return Ok(());
            }
        }
    }
    fn take(&mut self, c: char) -> Result<bool, LibError> {
        self.skip()?;
        if self.rest().starts_with(c) {
            self.pos += 1;
            Ok(true)
        } else {
            Ok(false)
        }
    }
    fn expect(&mut self, c: char) -> Result<(), LibError> {
        if self.take(c)? {
            Ok(())
        } else {
            Err(error(format!("expected '{c}'")))
        }
    }
    fn word(&mut self) -> Result<&'a str, LibError> {
        self.skip()?;
        let n = self
            .rest()
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'+' | b'-'))
            .count();
        if n == 0 {
            return Err(error("expected name or value"));
        }
        let s = &self.rest()[..n];
        self.pos += n;
        Ok(s)
    }
    fn quoted(&mut self) -> Result<&'a str, LibError> {
        self.expect('"')?;
        let n = self
            .rest()
            .find('"')
            .ok_or_else(|| error("unterminated string"))?;
        let s = &self.rest()[..n];
        if s.contains(['\\', '\n', '\r']) {
            return Err(error("escapes and multiline strings unsupported"));
        }
        self.pos += n + 1;
        Ok(s)
    }
    fn name(&mut self) -> Result<&'a str, LibError> {
        self.skip()?;
        let s = if self.rest().starts_with('"') {
            self.quoted()?
        } else {
            self.word()?
        };
        if !identifier(s) {
            return Err(error(format!("invalid identifier {s:?}")));
        }
        Ok(s)
    }

    // The allowed parent/child pairs bound group depth to five.
    fn group(&mut self, kind: &'a str, pos: usize) -> Result<Group<'a>, LibError> {
        self.expect('(')?;
        let name = if kind == "timing" { "" } else { self.name()? };
        let inverse = if kind == "ff" && self.take(',')? {
            Some(self.name()?)
        } else {
            None
        };
        self.expect(')')?;
        self.expect('{')?;
        let mut g = Group {
            kind,
            name,
            pos,
            inverse,
            attrs: BTreeMap::new(),
            children: vec![],
        };
        while !self.take('}')? {
            let at = self.pos;
            let key = self.word()?;
            match (kind, key) {
                ("library", "cell" | "lu_table_template")
                | ("cell", "pg_pin" | "pin" | "ff")
                | ("pin", "timing")
                | ("timing", "cell_rise" | "cell_fall" | "rise_constraint" | "fall_constraint") => {
                    g.children.push(self.group(key, at)?);
                    continue;
                }
                _ => {}
            }
            let value = match (kind, key) {
                ("library", "capacitive_load_unit") => {
                    self.expect('(')?;
                    if self.word()? != "1" {
                        return Err(error("expected capacitance unit (1,pf)"));
                    }
                    self.expect(',')?;
                    let unit = self.word()?;
                    self.expect(')')?;
                    unit
                }
                ("lu_table_template", "index_1")
                | ("cell_rise" | "cell_fall" | "rise_constraint" | "fall_constraint", "values") => {
                    self.expect('(')?;
                    let list = self.quoted()?;
                    self.expect(')')?;
                    list
                }
                ("library", "revision" | "time_unit" | "delay_model")
                | ("lu_table_template", "variable_1")
                | ("timing", "related_pin" | "timing_type")
                | ("cell", "area")
                | ("pg_pin", "pg_type")
                | ("pin", "direction" | "function" | "clock" | "capacitance")
                | ("ff", "clocked_on" | "next_state" | "clear" | "preset") => {
                    self.expect(':')?;
                    match key {
                        "revision" | "function" | "clocked_on" | "next_state" | "clear"
                        | "preset" | "related_pin" | "time_unit" => self.quoted()?,
                        _ => self.word()?,
                    }
                }
                _ => {
                    self.pos = at;
                    return Err(error(format!("unsupported {key} in {kind}")));
                }
            };
            if g.attrs.insert(key, (at, value)).is_some() {
                self.pos = at;
                return Err(error(format!("duplicate {key}")));
            }
            self.expect(';')?;
        }
        Ok(g)
    }

    fn library(&mut self) -> Result<TechLibrary, LibError> {
        self.skip()?;
        let start = self.pos;
        if self.word()? != "library" {
            return Err(error("expected library"));
        }
        let root = self.group("library", start)?;
        self.skip()?;
        if !self.rest().is_empty() {
            return Err(error("trailing input"));
        }
        self.pos = start;
        let mut lib = TechLibrary::new(root.name);
        lib.revision = root.attr("revision").map(String::from);
        let timing = Tables::parse(&root, &mut self.pos)?;
        for g in root.children.iter().filter(|g| g.kind == "cell") {
            self.pos = g.pos;
            lib.cells.push(self.cell(g, timing.as_ref())?);
        }
        lib.validate()?;
        Ok(lib)
    }

    fn cell(&mut self, g: &Group, tables: Option<&Tables>) -> Result<CellModel, LibError> {
        let area = g
            .required("area")?
            .parse()
            .map_err(|_| error("invalid area"))?;
        let mut cell = CellModel {
            name: g.name.into(),
            area,
            pg_pins: vec![],
            input_pins: vec![],
            output_pins: vec![],
            ff: None,
            timing: tables.map(|_| TimingModel::default()),
        };
        let mut outputs = vec![];
        let mut ff = None;
        let mut clock = None;
        for p in &g.children {
            self.pos = p.pos;
            match p.kind {
                "pg_pin" => {
                    if !matches!(p.required("pg_type")?, "primary_power" | "primary_ground") {
                        return Err(error("unsupported pg_type"));
                    }
                    cell.pg_pins.push(p.name.into());
                }
                "ff" => {
                    if ff.replace(p).is_some() {
                        return Err(error("multiple FF groups"));
                    }
                }
                "pin" => {
                    if let (Some(t), Some(model)) = (tables, &mut cell.timing) {
                        if let Some(v) = p.attr("capacitance") {
                            model.capacitance_pf.insert(p.name.into(), number(v)?);
                        }
                        for group in &p.children {
                            self.pos = group.pos;
                            model.arcs.push(t.arc(group, p.name, &mut self.pos)?);
                        }
                    } else if p.attr("capacitance").is_some() || !p.children.is_empty() {
                        return Err(error("timing requires delay_model and explicit units"));
                    }
                    match p.required("direction")? {
                        "input" => {
                            if p.attr("function").is_some() {
                                return Err(error("function on input"));
                            }
                            if let Some(v) = p.attr("clock") {
                                if v != "true" || clock.replace(p.name).is_some() {
                                    return Err(error("expected one clock: true"));
                                }
                            }
                            cell.input_pins.push(p.name.into());
                        }
                        "output" if p.attr("clock").is_none() => outputs.push(p),
                        _ => return Err(error("unsupported pin direction or clock on output")),
                    }
                }
                _ => unreachable!(),
            }
        }
        let mut state = None;
        for p in outputs {
            self.pos = p.pos;
            let expr = p.expr("function", &mut self.pos)?;
            let function = if matches!(expr,Expr::Pin(s) if ff.is_some_and(|f|s==f.name)) {
                if state.replace(p.name).is_some() {
                    return Err(error("multiple state outputs"));
                }
                None
            } else {
                Some(expr.table(&cell.input_pins)?)
            };
            cell.output_pins.push(OutputPinModel {
                name: p.name.into(),
                function,
            });
        }
        if let Some(f) = ff {
            self.pos = f.pos;
            if f.inverse == Some(f.name)
                || g.children
                    .iter()
                    .any(|p| p.kind != "ff" && (p.name == f.name || Some(p.name) == f.inverse))
            {
                return Err(error(
                    "FF variables must be distinct from each other and pins",
                ));
            }
            let state = state.ok_or_else(|| error("missing FF state output"))?;
            cell.ff = Some(self.flip_flop(f, state)?);
        }
        self.pos = g.pos;
        if clock.is_some() && clock != cell.ff.as_ref().map(|f| f.clock_pin.as_str()) {
            return Err(error("clock marker disagrees with FF"));
        }
        cell.validate()?;
        Ok(cell)
    }

    fn flip_flop(&mut self, f: &Group, state: &str) -> Result<FfModel, LibError> {
        let (clk, level) = f.expr("clocked_on", &mut self.pos)?.literal()?;
        let (data, enable, mut reset) = f.expr("next_state", &mut self.pos)?.next_state(f.name)?;
        for key in ["clear", "preset"] {
            if f.attr(key).is_some() {
                if reset.is_some() {
                    return Err(error("multiple reset or preset controls"));
                }
                let (pin, active) = f.expr(key, &mut self.pos)?.literal()?;
                reset = Some(Reset {
                    pin: pin.into(),
                    active,
                    kind: ResetKind::Async,
                    value: key == "preset",
                });
            }
        }
        Ok(FfModel {
            state_pin: state.into(),
            clock_pin: clk.into(),
            clock_edge: if level == Polarity::High {
                Edge::Posedge
            } else {
                Edge::Negedge
            },
            data_pin: data.into(),
            enable,
            reset,
        })
    }
}

fn number(s: &str) -> Result<f64, LibError> {
    s.trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v >= 0.0)
        .ok_or_else(|| error(format!("invalid timing value {s:?}")))
}

fn numbers(s: &str) -> Result<Vec<f64>, LibError> {
    s.split(',').map(number).collect()
}

/// Collect named axes before resolving references, independent of source order.
#[derive(Default)]
struct Tables<'a> {
    loads: BTreeMap<&'a str, Vec<f64>>,
}

impl<'a> Tables<'a> {
    fn parse(root: &Group<'a>, pos: &mut usize) -> Result<Option<Self>, LibError> {
        let mut tables = Self::default();
        for g in root
            .children
            .iter()
            .filter(|g| g.kind == "lu_table_template")
        {
            *pos = g.pos;
            if g.name == "scalar" || g.required("variable_1")? != "total_output_net_capacitance" {
                return Err(error("expected named output load template"));
            }
            let axis = numbers(g.required("index_1")?)?;
            if axis.len() < 2 || axis.windows(2).any(|p| p[0] >= p[1]) {
                return Err(error(
                    "expected strictly increasing load axis with at least two points",
                ));
            }
            if tables.loads.insert(g.name, axis).is_some() {
                return Err(error("duplicate load template"));
            }
        }
        if tables.loads.is_empty() && root.attrs.keys().all(|&k| k == "revision") {
            return Ok(None);
        }
        for (key, expected) in [
            ("time_unit", "1ns"),
            ("capacitive_load_unit", "pf"),
            ("delay_model", "table_lookup"),
        ] {
            *pos = root.attrs.get(key).map_or(root.pos, |v| v.0);
            if root.required(key)? != expected {
                return Err(error(format!("expected {key} {expected}")));
            }
        }
        Ok(Some(tables))
    }

    fn delay(&self, g: &Group) -> Result<Delay, LibError> {
        let values = numbers(g.required("values")?)?;
        if g.name == "scalar" {
            let [v] = values[..] else {
                return Err(error("expected one scalar timing value"));
            };
            return Ok(Delay::Scalar(v));
        }
        let axis = self
            .loads
            .get(g.name)
            .ok_or_else(|| error(format!("unknown load template {}", g.name)))?;
        if axis.len() != values.len() {
            return Err(error("timing table size differs from load axis"));
        }
        Ok(Delay::Load(axis.iter().copied().zip(values).collect()))
    }

    fn arc(&self, g: &Group, pin: &str, pos: &mut usize) -> Result<TimingArc, LibError> {
        let related_pin = g.required("related_pin")?;
        let kind = match g.required("timing_type")? {
            "combinational" => ArcKind::Combinational,
            "rising_edge" => ArcKind::ClockToQ(Edge::Posedge),
            "falling_edge" => ArcKind::ClockToQ(Edge::Negedge),
            "setup_rising" => ArcKind::Setup(Edge::Posedge),
            "setup_falling" => ArcKind::Setup(Edge::Negedge),
            k => return Err(error(format!("unsupported timing_type {k}"))),
        };
        let (rise, fall) = if matches!(kind, ArcKind::Setup(_)) {
            ("rise_constraint", "fall_constraint")
        } else {
            ("cell_rise", "cell_fall")
        };
        if g.children.len() != 2 {
            return Err(error("expected exactly two timing tables"));
        }
        let mut table = |key| {
            let t = g
                .children
                .iter()
                .find(|t| t.kind == key)
                .ok_or_else(|| error(format!("missing {key}")))?;
            *pos = t.pos;
            self.delay(t)
        };
        Ok(TimingArc {
            related_pin: related_pin.into(),
            pin: pin.into(),
            kind,
            rise: table(rise)?,
            fall: table(fall)?,
        })
    }
}
