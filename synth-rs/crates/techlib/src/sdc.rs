//! Single-clock SDC subset. No Tcl execution, expansion or glob matching.
use crate::identifier;
use ir::{BitId, Direction, IrError, MappedNetlist, SourceSpan};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub struct Clock {
    pub name: String,
    pub port: String,
    pub period_ns: f64,
    pub waveform_ns: [f64; 2],
}

/// Maps use whole port names. All delays refer to the sole declared clock.
#[derive(Clone, Debug, PartialEq)]
pub struct TimingConstraints {
    pub clock: Clock,
    pub input_transitions_ns: BTreeMap<String, f64>,
    pub input_delays_ns: BTreeMap<String, f64>,
    pub output_delays_ns: BTreeMap<String, f64>,
    pub loads_pf: BTreeMap<String, f64>,
}

pub(crate) fn invalid(msg: impl Into<String>) -> IrError {
    IrError {
        layer: "sdc",
        code: "E_SDC",
        message: msg.into(),
        span: None,
        notes: vec![],
    }
}

fn port<'a>(net: &'a MappedNetlist, name: &str, dir: Direction) -> Result<&'a [BitId], IrError> {
    let p = net
        .module
        .ports
        .iter()
        .find(|p| p.name == name)
        .ok_or_else(|| invalid(format!("unknown port {name}")))?;
    if p.direction != dir || p.bits.is_empty() {
        return Err(invalid(format!("expected {dir:?} port {name}")));
    }
    Ok(&p.bits)
}

impl Clock {
    fn validate(&self, net: &MappedNetlist) -> Result<BitId, IrError> {
        let bits = port(net, &self.port, Direction::Input)?;
        if bits.len() != 1 || !identifier(&self.name) {
            return Err(invalid("expected named clock on one scalar input"));
        }
        let [rise, fall] = self.waveform_ns;
        if !(self.period_ns.is_finite() && 0. <= rise && rise < fall && fall <= self.period_ns) {
            return Err(invalid(
                "clock requires finite period and 0 <= rise < fall <= period",
            ));
        }
        Ok(bits[0])
    }
}

impl TimingConstraints {
    /// Recheck even hand-built constraints and resolve the clock against this mapping.
    pub fn validate(&self, net: &MappedNetlist) -> Result<BitId, IrError> {
        let clock = self.clock.validate(net)?;
        for (name, &v) in &self.input_transitions_ns {
            port(net, name, Direction::Input)?;
            if !v.is_finite() || v < 0. {
                return Err(invalid("invalid input transition"));
            }
        }
        for (dir, values) in [
            (Direction::Input, &self.input_delays_ns),
            (Direction::Output, &self.output_delays_ns),
            (Direction::Output, &self.loads_pf),
        ] {
            for (name, &v) in values {
                port(net, name, dir)?;
                if name == &self.clock.port || !v.is_finite() || v < 0. {
                    return Err(invalid(format!("invalid data constraint on {name}")));
                }
            }
        }
        Ok(clock)
    }
}

fn value(s: &str) -> Result<f64, IrError> {
    s.parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v >= 0.)
        .ok_or_else(|| invalid(format!("expected finite nonnegative number, got {s:?}")))
}

// Keep a bracket selector or braced waveform together as a single argument.
fn words(mut s: &str) -> Result<Vec<&str>, IrError> {
    let mut args = vec![];
    while !s.is_empty() {
        let end = match s.as_bytes()[0] {
            b'[' => s.find(']'),
            b'{' => s.find('}'),
            _ => {
                let i = s.find(char::is_whitespace).unwrap_or(s.len());
                args.push(&s[..i]);
                s = s[i..].trim_start();
                continue;
            }
        }
        .ok_or_else(|| invalid("unterminated selector or waveform"))?
            + 1;
        if end < s.len() && !s[end..].starts_with(char::is_whitespace) {
            return Err(invalid("missing argument separator"));
        }
        args.push(&s[..end]);
        s = s[end..].trim_start();
    }
    Ok(args)
}

fn object<'a>(arg: &'a str, selector: &str) -> Result<&'a str, IrError> {
    let name = if let Some(inner) = arg.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let mut parts = inner.split_whitespace();
        let (Some(kind), Some(name), None) = (parts.next(), parts.next(), parts.next()) else {
            return Err(invalid(format!("expected one {selector} target")));
        };
        if kind != selector {
            return Err(invalid(format!("expected {selector}")));
        }
        name.strip_prefix('{')
            .and_then(|s| s.strip_suffix('}'))
            .unwrap_or(name)
    } else {
        arg
    };
    if !identifier(name) {
        return Err(invalid(format!("invalid {selector} target {name:?}")));
    }
    Ok(name)
}

fn clock(args: &[&str], target: &str) -> Result<Clock, IrError> {
    let (mut name, mut period, mut waveform) = (None, None, None);
    for pair in args.chunks(2) {
        match pair {
            ["-name", n] if name.is_none() && identifier(n) => name = Some(*n),
            ["-period", v] if period.is_none() => period = Some(value(v)?),
            ["-waveform", w] if waveform.is_none() => {
                let inner = w
                    .strip_prefix('{')
                    .and_then(|s| s.strip_suffix('}'))
                    .ok_or_else(|| invalid("expected -waveform {rise fall}"))?;
                let mut edges = inner.split_whitespace();
                let (Some(r), Some(f), None) = (edges.next(), edges.next(), edges.next()) else {
                    return Err(invalid("expected two waveform edges"));
                };
                waveform = Some([value(r)?, value(f)?]);
            }
            _ => {
                return Err(invalid(format!(
                    "invalid or duplicate create_clock option {}",
                    pair[0]
                )))
            }
        }
    }
    let period_ns = period.ok_or_else(|| invalid("missing clock -period"))?;
    Ok(Clock {
        name: name.unwrap_or(target).into(),
        port: target.into(),
        period_ns,
        waveform_ns: waveform.unwrap_or([0., period_ns / 2.]),
    })
}

#[derive(Default)]
struct Parser {
    clock: Option<Clock>,
    transitions: BTreeMap<String, f64>,
    inputs: BTreeMap<String, f64>,
    outputs: BTreeMap<String, f64>,
    loads: BTreeMap<String, f64>,
}

impl Parser {
    fn command(&mut self, net: &MappedNetlist, s: &str) -> Result<(), IrError> {
        let tokens = words(s)?;
        let [cmd, args @ .., last] = tokens.as_slice() else {
            return Err(invalid("expected command and port"));
        };
        let target = object(last, "get_ports")?;
        let (map, v) = match *cmd {
            "create_clock" => {
                if self.clock.is_some() {
                    return Err(invalid("only one clock is supported"));
                }
                let c = clock(args, target)?;
                c.validate(net)?;
                self.clock = Some(c);
                return Ok(());
            }
            "set_input_delay" | "set_output_delay" => {
                let (reference, delay) = match args {
                    ["-clock", r, v] | [v, "-clock", r] => (*r, *v),
                    _ => return Err(invalid(format!("expected {cmd} -clock name delay port"))),
                };
                let c = self
                    .clock
                    .as_ref()
                    .ok_or_else(|| invalid("declare clock before delays"))?;
                let name = object(reference, "get_clocks")?;
                if c.name != name {
                    return Err(invalid(format!("unknown clock {name}")));
                }
                let map = if *cmd == "set_input_delay" {
                    port(net, target, Direction::Input)?;
                    if c.port == target {
                        return Err(invalid("clock cannot have input delay"));
                    }
                    &mut self.inputs
                } else {
                    port(net, target, Direction::Output)?;
                    &mut self.outputs
                };
                (map, value(delay)?)
            }
            "set_input_transition" => {
                let [slew] = args else {
                    return Err(invalid("expected set_input_transition time port"));
                };
                port(net, target, Direction::Input)?;
                (&mut self.transitions, value(slew)?)
            }
            "set_load" => {
                let [load] = args else {
                    return Err(invalid("expected set_load capacitance port"));
                };
                port(net, target, Direction::Output)?;
                (&mut self.loads, value(load)?)
            }
            _ => return Err(invalid(format!("unsupported command {cmd}"))),
        };
        if map.insert(target.into(), v).is_some() {
            return Err(invalid(format!("duplicate {cmd} on {target}")));
        }
        Ok(())
    }
}

/// Parse and bind commands to top-level mapped ports. Diagnostics use byte offsets.
pub fn parse_sdc(
    file: &str,
    source: &str,
    net: &MappedNetlist,
) -> Result<TimingConstraints, IrError> {
    let mut p = Parser::default();
    let mut offset = 0;
    for (line_no, line) in source.split('\n').enumerate() {
        let mut column = 0;
        for raw in line.split('#').next().unwrap().split(';') {
            let s = raw.trim();
            if !s.is_empty() {
                let col = column + raw.len() - raw.trim_start().len();
                p.command(net, s).map_err(|mut e| {
                    e.span = Some(SourceSpan {
                        file: file.into(),
                        start: (offset + col) as u64,
                        end: (offset + col + s.len()) as u64,
                        line: line_no as u32 + 1,
                        column: col as u32 + 1,
                    });
                    e
                })?;
            }
            column += raw.len() + 1;
        }
        offset += line.len() + 1;
    }
    let result = TimingConstraints {
        clock: p.clock.ok_or_else(|| {
            let mut e = invalid("missing create_clock");
            e.span = Some(SourceSpan {
                file: file.into(),
                start: source.len() as u64,
                end: source.len() as u64,
                line: source.split('\n').count() as u32,
                column: source.rsplit('\n').next().unwrap().len() as u32 + 1,
            });
            e
        })?,
        input_transitions_ns: p.transitions,
        input_delays_ns: p.inputs,
        output_delays_ns: p.outputs,
        loads_pf: p.loads,
    };
    result.validate(net)?;
    Ok(result)
}
