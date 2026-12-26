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

    // The allowed parent/child pairs bound group depth to three.
    fn group(&mut self, kind: &'a str, pos: usize) -> Result<Group<'a>, LibError> {
        self.expect('(')?;
        let name = self.name()?;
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
                ("library", "cell") | ("cell", "pg_pin" | "pin" | "ff") => {
                    g.children.push(self.group(key, at)?)
                }
                ("library", "revision")
                | ("cell", "area")
                | ("pg_pin", "pg_type")
                | ("pin", "direction" | "function" | "clock")
                | ("ff", "clocked_on" | "next_state" | "clear" | "preset") => {
                    self.expect(':')?;
                    let value = match key {
                        "revision" | "function" | "clocked_on" | "next_state" | "clear"
                        | "preset" => self.quoted()?,
                        _ => self.word()?,
                    };
                    if g.attrs.insert(key, (at, value)).is_some() {
                        self.pos = at;
                        return Err(error(format!("duplicate {key}")));
                    }
                    self.expect(';')?;
                }
                _ => {
                    self.pos = at;
                    return Err(error(format!("unsupported {key} in {kind}")));
                }
            }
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
        for g in &root.children {
            self.pos = g.pos;
            lib.cells.push(self.cell(g)?);
        }
        lib.validate()?;
        Ok(lib)
    }

    fn cell(&mut self, g: &Group) -> Result<CellModel, LibError> {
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
                "pin" => match p.required("direction")? {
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
                },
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
