//! Source selection and proof-gated publication for one synth command.
use super::Design;
use ir::{Polarity, WordNetlist};
use passes::{sequential::ResetProof, BitLowerStats};

pub(super) struct ResultNet {
    pub net: WordNetlist,
    pub proof: Option<ResetProof>,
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

const USAGE: &str = "E_CLI: usage: synth [-frontend direct|native|slang] [-top <name> [-assume-reset <port> high|low]]";

struct Options<'a> {
    choice: Frontend,
    top: Option<&'a str>,
    reset: Option<(&'a str, Polarity)>,
}

fn options<'a>(mut args: &[&'a str]) -> Result<Options<'a>, String> {
    let mut frontend = None;
    let mut top = None;
    let mut reset = None;
    while !args.is_empty() {
        args = match args {
            ["-frontend", name, rest @ ..] if frontend.is_none() => {
                frontend = Some(Frontend::parse(name)?);
                rest
            }
            ["-top", name, rest @ ..] if top.is_none() && !name.starts_with('-') => {
                top = Some(*name);
                rest
            }
            ["-assume-reset", port, level @ ("high" | "low"), rest @ ..]
                if reset.is_none() && top.is_some() && !port.starts_with('-') =>
            {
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
            _ => return Err(USAGE.into()),
        };
    }
    Ok(Options {
        choice: frontend.unwrap_or(Frontend::Direct),
        top,
        reset,
    })
}

pub(super) fn synthesize(args: &[&str], design: &Design) -> Result<ResultNet, String> {
    let Options { choice, top, reset } = options(args)?;
    let Some(((path, source), others)) = design.sources.split_first() else {
        return Err("E_CLI: synth requires a loaded source (run read_verilog first)".into());
    };
    let (producer, builder) = match choice {
        #[cfg(feature = "slang")]
        Frontend::Slang => {
            if !others.is_empty() {
                return Err("E_CLI: slang requires exactly one read_verilog source file".into());
            }
            (
                "slang",
                slang_frontend::typed_rtl(path, source, top.unwrap_or_default()),
            )
        }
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
                return direct(&ast, name, reset, design.limits);
            }
            let sources = design
                .sources
                .iter()
                .map(|(p, s)| (p.as_str(), s.as_str()))
                .collect::<Vec<_>>();
            ("native", elaborate::typed_rtl(&ast, name, &sources))
        }
    };
    let rtl = builder
        .and_then(|builder| builder.finish())
        .map_err(|e| e.to_string())?;
    let (hw, proof) = match reset {
        Some((port, level)) => rtl_lower::lower_with_reset(&rtl, port, level, design.limits)
            .map(|(hw, p)| (hw, Some(p))),
        None => rtl_lower::lower_with_limits(&rtl, design.limits).map(|hw| (hw, None)),
    }
    .map_err(|e| e.to_string())?;
    println!("frontend: {producer} (Typed RTL)");
    Ok(ResultNet {
        net: hw.net,
        proof,
        memory_proof: hw.memory_proof,
    })
}

fn direct(
    ast: &sv_frontend::ast::Ast<'_>,
    name: &str,
    reset: Option<(&str, Polarity)>,
    limits: super::Limits,
) -> Result<ResultNet, String> {
    let (net, proof) = match reset {
        Some((port, level)) => elaborate::elaborate_with_reset(ast, name, port, level, limits)
            .map(|(net, p)| (net, Some(p))),
        None => elaborate::elaborate_top(ast, name).map(|net| (net, None)),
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
        net,
        proof,
        memory_proof,
    })
}
