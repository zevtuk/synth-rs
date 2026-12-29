//! Measure complete mapped candidates in isolation before publishing the winner.
use super::{cmd_synth, execute_command, Design};
use std::cmp::Ordering;

const USAGE: &str =
    "E_CLI: usage: synth_auto [-top name] [-objective area|depth] [-max-area A] [-max-depth N]";
const FLOW: &[&str] = &[
    "bitblast",
    "const_prop",
    "dce",
    "hashing",
    "aig",
    "balance",
    "rewrite",
    "sweep",
    "techmap 4",
    "equiv",
];

#[derive(Default)]
struct Options<'a> {
    top: Option<&'a str>,
    depth_first: bool,
    max_area: Option<f64>,
    max_depth: Option<usize>,
}

#[derive(Clone, Copy)]
struct Score {
    area: f64,
    depth: usize,
}

impl<'a> Options<'a> {
    fn parse(args: &[&'a str]) -> Result<Self, String> {
        let mut options = Self::default();
        let mut objective = None;
        for pair in args.chunks(2) {
            match pair {
                ["-top", name] if options.top.is_none() && !name.starts_with('-') => {
                    options.top = Some(name)
                }
                ["-objective", value @ ("area" | "depth")] if objective.is_none() => {
                    objective = Some(*value)
                }
                ["-max-area", value] if options.max_area.is_none() => {
                    let area: f64 = value.parse().map_err(|_| USAGE)?;
                    if !area.is_finite() || area < 0.0 {
                        return Err(USAGE.into());
                    }
                    options.max_area = Some(area);
                }
                ["-max-depth", value] if options.max_depth.is_none() => {
                    options.max_depth = Some(value.parse().map_err(|_| USAGE)?);
                }
                _ => return Err(USAGE.into()),
            }
        }
        options.depth_first = objective == Some("depth");
        Ok(options)
    }

    fn feasible(&self, s: Score) -> bool {
        !self.max_area.is_some_and(|a| s.area > a) && !self.max_depth.is_some_and(|d| s.depth > d)
    }

    fn compare(&self, a: Score, b: Score) -> Ordering {
        let area = a.area.total_cmp(&b.area);
        let depth = a.depth.cmp(&b.depth);
        if self.depth_first {
            depth.then(area)
        } else {
            area.then(depth)
        }
    }
}

fn evaluate(d: &Design, mode: &str, top: Option<&str>) -> Result<(Score, Design), String> {
    let mut trial = Design {
        sources: d.sources.clone(),
        library: d.library.clone(),
        limits: d.limits,
        ..Design::default()
    };
    let mut args = vec!["-reduction", mode];
    if let Some(name) = top {
        args.extend(["-top", name]);
    }
    cmd_synth(&args, &mut trial)?;
    for step in FLOW {
        execute_command(step, &mut trial)?;
    }
    let mapped = trial
        .bits
        .as_ref()
        .and_then(|b| b.mapped.as_ref())
        .ok_or("E_MAP: missing candidate")?;
    let stats =
        techlib::validate_mapped(&mapped.net, trial.library.as_ref().expect("loaded library"))
            .map_err(|e| e.to_string())?;
    Ok((
        Score {
            area: stats.area,
            depth: stats.depth,
        },
        trial,
    ))
}

pub(super) fn select(args: &[&str], d: &mut Design) -> Result<(), String> {
    let options = Options::parse(args)?;
    if d.library.is_none() {
        return Err("E_CLI: synth_auto requires read_liberty".into());
    }
    let mut best: Option<(Score, &str, Design)> = None;
    // A strict comparison preserves this order on exact ties.
    for mode in ["balanced", "csa31", "csa63"] {
        let (score, trial) =
            evaluate(d, mode, options.top).map_err(|e| format!("synth_auto {mode}: {e}"))?;
        let feasible = options.feasible(score);
        println!(
            "synth_auto: candidate {mode} area {} depth {} feasible {feasible}",
            score.area, score.depth
        );
        if feasible
            && best
                .as_ref()
                .is_none_or(|(old, _, _)| options.compare(score, *old).is_lt())
        {
            best = Some((score, mode, trial));
        }
    }
    let (score, mode, trial) =
        best.ok_or("E_MAP: no verified reduction satisfies the area and depth limits")?;
    println!(
        "synth_auto: selected {mode} area {} depth {}",
        score.area, score.depth
    );
    *d = trial;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn design() -> Design {
        let library = techlib::parse_liberty(
            "educational.lib",
            include_str!("../../../examples/techlib/educational.lib"),
        )
        .unwrap();
        Design {
            library: Some(library),
            sources: vec![(
                "test.sv".into(),
                "module m(input a,b,output y); assign y=a&b; endmodule".into(),
            )],
            ..Default::default()
        }
    }

    #[test]
    fn reject_invalid_options() {
        for opt in [
            "-max-area NaN",
            "-max-area inf",
            "-max-area -1",
            "-max-depth -1",
            "-max-depth 1.5",
            "-top",
            "-top m -top n",
            "-objective delay",
            "-objective depth -objective area",
            "-max-depth 1 -max-depth 2",
            "-max-area 2 -max-area 1",
        ] {
            assert!(
                Options::parse(&opt.split_whitespace().collect::<Vec<_>>()).is_err(),
                "{opt}"
            );
        }
        assert!(select(&[], &mut Design::default())
            .unwrap_err()
            .contains("read_liberty"));
    }

    #[test]
    fn inclusive_constraints_and_ties() {
        let opts = Options::parse(&["-max-area", "10.5", "-max-depth", "3"]).unwrap();
        let small = Score {
            area: 10.5,
            depth: 3,
        };
        let fast = Score {
            area: 11.,
            depth: 2,
        };
        assert!(opts.feasible(small));
        assert!(!opts.feasible(fast));
        assert!(!opts.feasible(Score { depth: 4, ..small }));
        assert_eq!(opts.compare(small, small), Ordering::Equal);
        assert!(opts.compare(small, fast).is_lt());
        assert!(opts.compare(Score { depth: 2, ..small }, small).is_lt());
        let depth = Options::parse(&["-objective", "depth"]).unwrap();
        assert!(depth.compare(fast, small).is_lt());
        assert!(depth.compare(Score { area: 10., ..fast }, fast).is_lt());
    }

    #[test]
    fn rejected_selection_keeps_active_mapping() {
        let mut d = design();
        select(&["-top", "m"], &mut d).unwrap();
        let before = d.bits.as_ref().unwrap().mapped.clone();
        assert!(select(&["-max-depth", "0"], &mut d)
            .unwrap_err()
            .contains("no verified reduction"));
        assert_eq!(d.bits.as_ref().unwrap().mapped, before);
        assert!(select(&["-top", "unknown"], &mut d).is_err());
        assert_eq!(d.bits.as_ref().unwrap().mapped, before);
        execute_command("equiv", &mut d).unwrap();
    }

    #[test]
    fn auto_selects_the_measured_mapping() {
        let mut d = design();
        d.sources[0].1 = "module m(input [31:0] a,output logic [5:0] y);
            always_comb begin y=0; for(int i=0;i<32;i++) y+=a[i]; end endmodule"
            .into();
        for (args, expected) in [
            (&[][..], "csa63"),
            (&["-objective", "depth"][..], "balanced"),
        ] {
            let (_, reference) = evaluate(&d, expected, None).unwrap();
            select(args, &mut d).unwrap();
            assert_eq!(
                d.bits.as_ref().unwrap().mapped,
                reference.bits.unwrap().mapped
            );
        }
        // A synthetic cost perturbation should change the choice at
        // the same width, ruling out a width-only selection table.
        for cell in &mut d.library.as_mut().unwrap().cells {
            if matches!(cell.name.as_str(), "XOR2" | "XNOR2") {
                cell.area = 0.01;
            }
        }
        let (_, reference) = evaluate(&d, "csa31", None).unwrap();
        select(&[], &mut d).unwrap();
        assert_eq!(d.bits.unwrap().mapped, reference.bits.unwrap().mapped);
    }
}
