//! Source selection and proof-gated publication for one synth command.
use super::Design;
use ir::{Polarity, WordNetlist};
use passes::BitLowerStats;

pub(super) struct ResultNet {
    pub net: WordNetlist,
    pub latches: Vec<rtl_lower::Latch>,
    pub srams: Vec<rtl_lower::Sram>,
    pub settled: bool,
    pub proof: Option<String>,
    pub case_reset: bool,
    pub memory_proof: Option<BitLowerStats>,
}

#[derive(Clone, Copy)]
enum Frontend {
    Direct,
    Native,
    #[cfg(feature = "slang")]
    Slang,
}

impl Frontend {
    fn parse(name: &str) -> Result<Self, String> {
        match name {
            "direct" => Ok(Self::Direct),
            "native" => Ok(Self::Native),
            #[cfg(feature = "slang")]
            "slang" => Ok(Self::Slang),
            #[cfg(not(feature = "slang"))]
            "slang" => Err("E_CLI: slang frontend unavailable. Set SLANG_PREFIX and build synth-rs-cli with --features slang (see crates/slang-sys/README.md)".into()),
            _ => Err(format!("E_CLI: unknown frontend '{name}', expected direct, native or slang")),
        }
    }
}

const USAGE: &str = "E_CLI: usage: synth [-reduction balanced|csa31|csa63] [-frontend direct|native|slang] [-top <name> [-assume-reset <port> high|low | -case-reset <port> high|low | -assume-domain <clock> <reset> high|low ...]] [-I DIR] [-D NAME[=VALUE]] [-P NAME=INTEGER] [-unit file|single] [-std 2017|2023] [-settled]";

struct Options<'a> {
    choice: Frontend,
    reduction: elaborate::Reduction,
    #[cfg(feature = "slang")]
    project: slang_frontend::Options<'a>,
    top: Option<&'a str>,
    reset: Option<(&'a str, Polarity)>,
    case_reset: bool,
    domains: Vec<(&'a str, &'a str, Polarity)>,
}

fn options<'a>(mut args: &[&'a str]) -> Result<Options<'a>, String> {
    let mut frontend = None;
    let mut reduction = None;
    #[cfg(feature = "slang")]
    let (mut project, mut unit, mut standard) = (slang_frontend::Options::default(), None, None);
    let mut top = None;
    let mut reset = None;
    let mut case_reset = false;
    let mut domains = Vec::new();
    while !args.is_empty() {
        args = match args {
            ["-reduction", mode, rest @ ..] if reduction.is_none() => {
                reduction = Some(match *mode {
                    "balanced" => elaborate::Reduction::Balanced,
                    "csa63" => elaborate::Reduction::Csa63,
                    "csa31" => elaborate::Reduction::Csa31,
                    _ => return Err(USAGE.into()),
                });
                rest
            }
            ["-frontend", name, rest @ ..] if frontend.is_none() => {
                frontend = Some(Frontend::parse(name)?);
                rest
            }
            ["-top", name, rest @ ..] if top.is_none() && !name.starts_with('-') => {
                top = Some(*name);
                rest
            }
            ["-assume-domain", clock, port, level @ ("high" | "low"), rest @ ..]
                if reset.is_none()
                    && top.is_some()
                    && !clock.starts_with('-')
                    && !port.starts_with('-') =>
            {
                domains.push((
                    *clock,
                    *port,
                    if *level == "high" {
                        Polarity::High
                    } else {
                        Polarity::Low
                    },
                ));
                rest
            }
            [flag @ ("-assume-reset" | "-case-reset"), port, level @ ("high" | "low"), rest @ ..]
                if domains.is_empty()
                    && reset.is_none()
                    && top.is_some()
                    && !port.starts_with('-') =>
            {
                case_reset = *flag == "-case-reset";
                reset = Some((
                    *port,
                    if *level == "high" {
                        Polarity::High
                    } else {
                        Polarity::Low
                    },
                ));
                rest
            }
            #[cfg(feature = "slang")]
            ["-I", path, rest @ ..] if !path.starts_with('-') => {
                project.includes.push(path);
                rest
            }
            #[cfg(feature = "slang")]
            ["-D", def, rest @ ..] if !def.starts_with('-') => {
                let name = def.split('=').next().unwrap_or_default();
                if !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                    || !name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '$'))
                {
                    return Err(format!("E_CLI: invalid macro name '{name}'"));
                }
                project.defines.push(def);
                rest
            }
            #[cfg(feature = "slang")]
            ["-P", arg, rest @ ..] => {
                let (name, value) = arg.split_once('=').ok_or(USAGE)?;
                let value = value.parse::<i32>().map_err(|_| {
                    format!("E_CLI: expected a signed 32-bit decimal parameter, got '{arg}'")
                })?;
                if name.is_empty() || project.parameters.iter().any(|&(n, _)| n == name) {
                    return Err(format!(
                        "E_CLI: missing or duplicate parameter name '{name}'"
                    ));
                }
                project.parameters.push((name, value));
                rest
            }
            #[cfg(feature = "slang")]
            ["-settled", rest @ ..] if !project.settled => {
                project.settled = true;
                rest
            }
            #[cfg(feature = "slang")]
            ["-unit", mode @ ("file" | "single"), rest @ ..] if unit.is_none() => {
                unit = Some(*mode);
                rest
            }
            #[cfg(feature = "slang")]
            ["-std", mode @ ("2017" | "2023"), rest @ ..] if standard.is_none() => {
                standard = Some(*mode);
                rest
            }
            _ => return Err(USAGE.into()),
        };
    }
    #[cfg(feature = "slang")]
    {
        if !matches!(frontend, Some(Frontend::Slang))
            && (project.settled
                || unit.is_some()
                || standard.is_some()
                || !project.parameters.is_empty()
                || !project.defines.is_empty()
                || !project.includes.is_empty())
        {
            return Err("E_CLI: project options require -frontend slang".into());
        }
        project.single_unit = unit == Some("single");
        project.sv2023 = standard == Some("2023");
    }
    if reduction.is_some()
        && (reset.is_some() || !matches!(frontend, None | Some(Frontend::Direct)))
    {
        return Err("E_CLI: -reduction requires direct synthesis without -assume-reset".into());
    }
    if case_reset && matches!(frontend, None | Some(Frontend::Direct)) {
        return Err("E_CLI: -case-reset requires native or slang".into());
    }
    Ok(Options {
        reduction: reduction.unwrap_or_default(),
        #[cfg(feature = "slang")]
        project,
        choice: frontend.unwrap_or(Frontend::Direct),
        top,
        reset,
        case_reset,
        domains,
    })
}

pub(super) fn synthesize(args: &[&str], design: &mut Design) -> Result<ResultNet, String> {
    let Options {
        choice,
        reduction,
        top,
        reset,
        case_reset,
        domains,
        #[cfg(feature = "slang")]
        project,
    } = options(args)?;
    let Some(((path, source), others)) = design.sources.split_first() else {
        return Err("E_CLI: synth requires a loaded source (run read_verilog first)".into());
    };
    let sources = design
        .sources
        .iter()
        .map(|(p, s)| (p.as_str(), s.as_str()))
        .collect::<Vec<_>>();
    let frontend = ir::trace::enter("frontend", sources.len());
    let (producer, builder) = match choice {
        #[cfg(feature = "slang")]
        Frontend::Slang => (
            "slang",
            slang_frontend::project_with_files(
                &sources,
                top.unwrap_or_default(),
                &project,
                |path, bytes| {
                    if let Some(cache) = &mut design.cache {
                        cache.observe("resolved path", path.as_bytes());
                        cache.observe("resolved source", bytes);
                    }
                },
            ),
        ),
        Frontend::Direct | Frontend::Native => {
            // Never let incomplete modules or tokens cross file boundaries.
            let mut ast = sv_frontend::parse_file(path, source).map_err(|e| e.to_string())?;
            for (path, source) in others {
                ast.items.extend(
                    sv_frontend::parse_file(path, source)
                        .map_err(|e| e.to_string())?
                        .items,
                );
            }
            let name = match top {
                Some(name) => name,
                None => elaborate::single_top(&ast).map_err(|e| e.to_string())?,
            };
            if matches!(choice, Frontend::Direct) {
                if !domains.is_empty() {
                    return Err("E_CLI: -assume-domain requires native or slang".into());
                }
                return direct(&ast, name, reset, design.limits, reduction);
            }
            ("native", elaborate::typed_rtl(&ast, name, &sources))
        }
    };
    drop(frontend);
    let validation = ir::trace::enter("rtl.validate", 0);
    let rtl = builder
        .and_then(|builder| builder.finish())
        .map_err(|e| e.to_string())?;
    drop(validation);
    let _lower = ir::trace::enter("word.lower", 0);
    let (hw, proof) = match reset {
        None if !domains.is_empty() => rtl_lower::lower_with_domains(&rtl, &domains, design.limits)
            .map(|(hw, proofs)| (hw, Some(domain_summary(&proofs)))),
        Some((port, level)) if case_reset => {
            rtl_lower::lower_with_case_reset(&rtl, port, level, design.limits).map(|hw| {
                let level = if level == Polarity::Low { "low" } else { "high" };
                let count = hw.case_invariants.len();
                let summary = format!(
                    "assume asynchronous reset {port} {level} before execution. Case invariants proved by induction: {count}"
                );
                (hw, Some(summary))
            })
        }
        Some((port, level)) => rtl_lower::lower_with_reset(&rtl, port, level, design.limits)
            .map(|(hw, p)| (hw, Some(super::reset_summary(&p)))),
        None => rtl_lower::lower_with_limits(&rtl, design.limits).map(|hw| (hw, None)),
    }
    .map_err(|e| e.to_string())?;
    println!("frontend: {producer} (Typed RTL)");
    for inv in &hw.case_invariants {
        let name = |id| {
            hw.net
                .module
                .signals
                .iter()
                .find(|s| s.id == id)
                .unwrap()
                .name
                .as_str()
        };
        println!(
            "case invariant: {}:{}:{} {} => {} == {} (induction)",
            inv.span.file,
            inv.span.line,
            inv.span.column,
            name(inv.valid),
            name(inv.left),
            name(inv.right)
        );
    }
    Ok(ResultNet {
        net: hw.net,
        latches: hw.latches,
        srams: hw.srams,
        #[cfg(feature = "slang")]
        settled: project.settled,
        #[cfg(not(feature = "slang"))]
        settled: false,
        proof,
        case_reset,
        memory_proof: hw.memory_proof,
    })
}

fn direct(
    ast: &sv_frontend::ast::Ast<'_>,
    name: &str,
    reset: Option<(&str, Polarity)>,
    limits: super::Limits,
    reduction: elaborate::Reduction,
) -> Result<ResultNet, String> {
    let (net, proof) = match reset {
        Some((port, level)) => elaborate::elaborate_with_reset(ast, name, port, level, limits)
            .map(|(net, p)| (net, Some(super::reset_summary(&p)))),
        None => elaborate::elaborate_with_reduction(ast, name, reduction).map(|net| (net, None)),
    }
    .map_err(|e| e.to_string())?;
    let memory_proof = if net.module.memory.is_some() {
        Some(
            passes::BitLowerPass::default()
                .run_with_limits(&net, limits)
                .map_err(|e| e.to_string())?
                .1,
        )
    } else {
        None
    };
    Ok(ResultNet {
        latches: vec![],
        srams: vec![],
        net,
        settled: false,
        proof,
        case_reset: false,
        memory_proof,
    })
}

fn domain_summary(proofs: &[rtl_lower::DomainProof]) -> String {
    let conditions = proofs
        .iter()
        .map(|p| {
            let level = if p.active == Polarity::High {
                "high"
            } else {
                "low"
            };
            format!(
                "{} {level} for {} ({} registers)",
                p.reset, p.clock, p.registers
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("hold {conditions} through first posedge of every listed clock. All state structurally proven equal from that boundary.")
}

#[cfg(test)]
mod tests {
    use super::options;

    #[test]
    fn case_reset_is_explicit_and_exclusive() {
        let args = [
            "-frontend",
            "native",
            "-top",
            "m",
            "-case-reset",
            "rst_n",
            "low",
        ];
        assert!(options(&args).unwrap().case_reset);
        assert!(options(&args[2..]).is_err());
        for extra in [
            &["-assume-reset", "rst_n", "low"][..],
            &["-assume-domain", "clk", "rst_n", "low"],
            &["-case-reset", "rst_n", "low"],
        ] {
            assert!(options(&[&args[..], extra].concat()).is_err());
        }
    }

    #[test]
    fn reduction_options_are_direct_only() {
        assert!(options(&["-reduction", "csa31", "-reduction", "balanced"]).is_err());
        assert!(options(&["-reduction", "unknown"]).is_err());
        assert!(options(&["-reduction", "csa63", "-frontend", "native"]).is_err());
        assert!(options(&[
            "-top",
            "m",
            "-assume-reset",
            "rst",
            "high",
            "-reduction",
            "csa31"
        ])
        .is_err());
        assert!(options(&["-frontend", "direct", "-reduction", "csa63"]).is_ok());
    }
}
