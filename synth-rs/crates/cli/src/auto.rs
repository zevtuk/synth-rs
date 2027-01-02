//! Measure complete mapped candidates in isolation before publishing the winner.
use super::{cmd_synth, execute_command, Design};
use passes::budget::Budget;
use std::cmp::Ordering;

const USAGE: &str =
    "E_CLI: usage: synth_auto [-jobs N] [-memory-mib N] [-top name] [-adder auto|ripple|prefix|hybrid|shared] [-objective area|depth|slack] [-sdc FILE] [-max-area A] [-max-depth N]";
const FLOW: &[&str] = &[
    "const_prop",
    "dce",
    "prune_state",
    "hashing",
    "aig",
    "balance",
    "rewrite",
    "sweep",
];

#[derive(Default)]
struct Options<'a> {
    memory_mib: Option<std::num::NonZeroUsize>,
    jobs: Option<std::num::NonZeroUsize>,
    top: Option<&'a str>,
    adder: Option<&'a str>,
    objective: Option<&'a str>,
    sdc: Option<&'a str>,
    max_area: Option<f64>,
    max_depth: Option<usize>,
}

#[derive(Clone, Copy)]
struct Score {
    area: f64,
    depth: usize,
    slack: Option<f64>,
}

impl<'a> Options<'a> {
    fn parse(args: &[&'a str]) -> Result<Self, String> {
        let mut options = Self::default();

        for pair in args.chunks(2) {
            match pair {
                ["-memory-mib", n] if options.memory_mib.is_none() => {
                    options.memory_mib = Some(n.parse().map_err(|_| USAGE)?);
                }
                ["-jobs", n] if options.jobs.is_none() => {
                    options.jobs = Some(n.parse().map_err(|_| USAGE)?);
                }
                ["-top", name] if options.top.is_none() && !name.starts_with('-') => {
                    options.top = Some(name)
                }
                ["-adder", value @ ("auto" | "ripple" | "prefix" | "hybrid" | "shared")]
                    if options.adder.is_none() =>
                {
                    options.adder = Some(value)
                }
                ["-sdc", file] if options.sdc.is_none() && !file.starts_with('-') => {
                    options.sdc = Some(file)
                }
                ["-objective", value @ ("area" | "depth" | "slack")]
                    if options.objective.is_none() =>
                {
                    options.objective = Some(*value)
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
        if options.objective == Some("slack") && options.sdc.is_none() {
            return Err("E_CLI: -objective slack requires -sdc FILE".into());
        }
        Ok(options)
    }

    fn feasible(&self, s: Score) -> bool {
        self.max_area.is_none_or(|a| s.area <= a)
            && self.max_depth.is_none_or(|d| s.depth <= d)
            && (self.sdc.is_none() || s.slack.is_some_and(|ns| ns >= 0.0))
    }

    fn compare(&self, a: Score, b: Score) -> Ordering {
        let area = a.area.total_cmp(&b.area);
        let depth = a.depth.cmp(&b.depth);
        match self.objective {
            Some("depth") => depth.then(area),
            Some("slack") => b
                .slack
                .unwrap()
                .total_cmp(&a.slack.unwrap())
                .then(area)
                .then(depth),
            _ => area.then(depth),
        }
    }
}

fn prepare(d: &Design, mode: &str, options: &Options) -> Result<Design, String> {
    let mut trial = Design {
        sources: d.sources.clone(),
        library: d.library.clone(),
        limits: d.limits,
        ..Design::default()
    };
    let mut args = vec!["-reduction", mode];
    if let Some(name) = options.top {
        args.extend(["-top", name]);
    }
    cmd_synth(&args, &mut trial)?;
    Ok(trial)
}

fn evaluate(
    lane: &Budget,
    base: &Design,
    adder: &str,
    options: &Options,
    sdc: Option<(&str, &str)>,
) -> Result<(Score, Design), String> {
    let _candidate = ir::trace::enter(adder, 0);
    let mut trial = Design {
        sources: base.sources.clone(),
        net: base.net.clone(),
        latches: base.latches.clone(),
        srams: base.srams.clone(),
        reset: base.reset.clone(),
        case_reset: base.case_reset,
        settled: base.settled,
        library: base.library.clone(),
        limits: base.limits,
        bits: None,
        cache: None,
    };
    super::cmd_bit("bitblast", &["-adder", adder], &mut trial)?;
    for step in FLOW {
        if *step == "prune_state" && trial.bits.as_ref().unwrap().lowering.registers == 0 {
            continue;
        }
        lane.checkpoint()?;
        let _step = ir::trace::enter(step, 0);
        execute_command(step, &mut trial)?;
    }
    // Three-leaf cuts reduce the delay of the extra operand-selection stage.
    let pass = if adder == "shared" {
        passes::TechMapPass { k: 3 }
    } else {
        passes::TechMapPass::default()
    };
    lane.checkpoint()?;
    map_candidate(trial, options, sdc, pass)
}

fn map_candidate(
    mut trial: Design,
    options: &Options,
    sdc: Option<(&str, &str)>,
    pass: passes::TechMapPass,
) -> Result<(Score, Design), String> {
    let goal = passes::techmap::TimingGoal {
        max_area: options.max_area,
        max_depth: options.max_depth,
        meet_only: options.objective != Some("slack"),
        recover_area: matches!(options.objective, None | Some("area")),
        // The outer architecture scheduler already owns this lane.
        ..Default::default()
    };
    super::mapped::execute(
        &mut trial,
        pass,
        sdc.map(|(file, text)| (file, text, goal)),
        false,
    )?;

    let mapped = trial
        .bits
        .as_ref()
        .and_then(|b| b.mapped.as_ref())
        .ok_or("E_MAP: missing candidate")?;
    let lib = trial.library.as_ref().expect("loaded library");
    let slack = if sdc.is_some() {
        super::timing::analyze(mapped, lib)?.worst_slack_ns()
    } else {
        None
    };
    let stats = techlib::validate_mapped(&mapped.net, lib).map_err(|e| e.to_string())?;
    Ok((
        Score {
            area: stats.area,
            depth: stats.depth,
            slack,
        },
        trial,
    ))
}

type Candidate = Result<(Score, Design), String>;

// Round up to MiB. R66 P5 peaks inform the baseline and per-bit
// allowance, including worker stack and temporary proof/mapping storage.
fn trial_mib(base: &Design) -> usize {
    let bits = base
        .net
        .as_ref()
        .unwrap()
        .module
        .signals
        .iter()
        .fold(0usize, |n, s| n.saturating_add(s.width as usize));
    let source = base
        .sources
        .iter()
        .fold(0usize, |n, (_, s)| n.saturating_add(s.len()));
    32 + bits.div_ceil(16) + source.div_ceil(1 << 20)
}

// Keep proof reports and the final independent check in candidate order.
fn verify(candidate: Candidate, options: &Options) -> Candidate {
    let _span = ir::trace::enter("candidate.verify", 0);
    let (mut score, mut trial) = candidate?;
    if options.sdc.is_none() && matches!(options.objective, None | Some("area")) {
        if let Some((area, depth)) = super::enables::select(&mut trial, options.max_depth)? {
            score.area = area;
            score.depth = depth;
        }
    }
    trial
        .bits
        .as_ref()
        .unwrap()
        .mapped
        .as_ref()
        .unwrap()
        .print_search();
    execute_command("equiv", &mut trial)?;
    Ok((score, trial))
}

pub(super) fn select(args: &[&str], d: &mut Design) -> Result<(), String> {
    let options = Options::parse(args)?;
    if d.library.is_none() {
        return Err("E_CLI: synth_auto requires read_liberty".into());
    }
    // Snapshot the constraint text once, then bind it to each mapped interface.
    let text = options
        .sdc
        .map(std::fs::read_to_string)
        .transpose()
        .map_err(|e| format!("E_IO: synth_auto -sdc: {e}"))?;
    let sdc = options.sdc.zip(text.as_deref());
    let mut budget = Budget::new(
        options.jobs.map(usize::from),
        options.memory_mib.map(usize::from),
    );
    let mut best: Option<(Score, &str, &str, Design)> = None;
    let mut retry: Option<(f64, &str, &str, Design)> = None;
    let mut seen = Vec::new();
    let requested = options
        .adder
        .unwrap_or(if sdc.is_some() { "auto" } else { "ripple" });
    // Keep the first reduction on identical elaborations and exact ties.
    for mode in ["balanced", "csa31", "csa63"] {
        let base = prepare(d, mode, &options).map_err(|e| format!("synth_auto {mode}: {e}"))?;
        let word = base.net.as_ref().unwrap();
        if seen.contains(word) {
            continue;
        }
        let wide_outputs: std::collections::BTreeSet<_> = word
            .module
            .signals
            .iter()
            .filter(|s| s.width >= 4)
            .map(|s| s.id)
            .collect();
        let wide = word.module.cells.iter().any(|c| match c.kind {
            ir::CellKind::Binary {
                op: ir::BinaryOp::Add | ir::BinaryOp::Sub,
                y,
                ..
            } => wide_outputs.contains(&y),
            _ => false,
        });
        let adders: &[&str] = match requested {
            "auto" if wide && passes::Adder::can_share(word) => {
                &["ripple", "prefix", "hybrid", "shared"]
            }
            "auto" if wide => &["ripple", "prefix", "hybrid"],
            "auto" => &["ripple"],
            _ => std::slice::from_ref(&requested),
        };
        // Reset lowering emits its own progress report on the caller.
        budget.stage(base.reset.is_some()).ordered(
            adders,
            trial_mib(&base),
            |&adder, lane| evaluate(lane, &base, adder, &options, sdc)
                .map_err(|e| format!("synth_auto {mode} adder {adder}: {e}")),
            |&adder, result| {
                let (score, trial) = verify(Ok(result), &options)
                    .map_err(|e| format!("synth_auto {mode} adder {adder}: {e}"))?;
                if let Some(slack) = score.slack {
                    println!("synth_auto: {mode} adder {adder} worst setup slack {slack:.9} ns");
                }
                let feasible = options.feasible(score);
                println!(
                    "synth_auto: candidate {mode} area {} depth {} feasible {feasible} adder {adder}",
                    score.area, score.depth
                );
                if feasible
                    && best
                        .as_ref()
                        .is_none_or(|(old, _, _, _)| options.compare(score, *old).is_lt())
                {
                    best = Some((score, mode, adder, trial));
                    retry = None;
                } else if best.is_none() && wide && matches!(adder, "hybrid" | "prefix") {
                    // Save just the closest timing miss. A smaller cut can break
                    // chains of slow high-fanin gates. Reuse the proved AIG.
                    let mapped = trial.bits.as_ref().unwrap().mapped.as_ref().unwrap();
                    if let (Some(slack), Some(sdc)) = (score.slack, &mapped.constraints) {
                        if slack < 0.
                            && slack >= -0.2 * sdc.clock.period_ns
                            && retry.as_ref().is_none_or(|(old, ..)| slack > *old)
                        {
                            retry = Some((slack, mode, adder, trial));
                        }
                    }
                }
                Ok(())
            },
        )?;
        seen.push(base.net.unwrap());
    }
    if let Some((_, mode, adder, mut trial)) = retry {
        // No feasible four-input mapping exists. Drop the rejected cover
        // before remapping so it cannot influence the fresh timing report.
        trial.bits.as_mut().unwrap().mapped = None;
        let (score, trial) = verify(
            map_candidate(trial, &options, sdc, passes::TechMapPass { k: 3 }),
            &options,
        )?;
        let feasible = options.feasible(score);
        println!("synth_auto: retry {mode} adder {adder} k 3 area {} depth {} slack {:.9} feasible {feasible}",score.area,score.depth,score.slack.unwrap());
        if feasible {
            best = Some((score, mode, adder, trial));
        }
    }
    let (score, mode, adder, trial) =
        best.ok_or("E_MAP: no verified reduction satisfies the area, depth and setup limits")?;
    println!(
        "synth_auto: selected {mode} area {} depth {} adder {adder}",
        score.area, score.depth
    );
    // Architecture trials are uncached. Keep the session context for any
    // subsequent explicit techmap command on the winning graph.
    let mut trial = trial;
    trial.cache = d.cache.take();
    if let (Some(cache), Some(text)) = (&mut trial.cache, text) {
        cache.observe("constraints", text.as_bytes());
    }
    *d = trial;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use passes::equiv::sat::profile;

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
    fn worker_count_preserves_mapping_and_proof_order() {
        let run = |jobs, memory| {
            let mut d = design();
            d.sources[0].1 =
                "module m(input [7:0] a,b,output [7:0] y); assign y=a+b; endmodule".into();
            let (_, trace) = profile::collect(|| {
                select(
                    &["-adder", "auto", "-jobs", jobs, "-memory-mib", memory],
                    &mut d,
                )
                .unwrap()
            });
            let queries = trace
                .queries
                .into_iter()
                .map(|q| (q.variables, q.clauses, q.stats, q.outcome))
                .collect::<Vec<_>>();
            assert!(!queries.is_empty());
            let before = d.bits.as_ref().unwrap().mapped.clone();
            assert!(select(
                &["-adder", "auto", "-jobs", jobs, "-max-depth", "0"],
                &mut d
            )
            .is_err());
            assert_eq!(before, d.bits.unwrap().mapped);
            (before, queries)
        };
        let serial = run("1", "1024");
        for jobs in ["2", "3", "4", "12"] {
            assert_eq!(run(jobs, "1024"), serial);
        }
        assert_eq!(run("4", "1"), serial);
    }

    #[test]
    fn reject_invalid_options() {
        for opt in [
            "-memory-mib 0",
            "-memory-mib -1",
            "-memory-mib 1 -memory-mib 2",
            "-jobs 0",
            "-jobs -1",
            "-jobs 1 -jobs 2",
            "-max-area NaN",
            "-max-area inf",
            "-max-area -1",
            "-max-depth -1",
            "-max-depth 1.5",
            "-top",
            "-top m -top n",
            "-objective delay",
            "-adder carry",
            "-adder auto -adder prefix",
            "-objective slack",
            "-sdc one -sdc two",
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
            slack: None,
        };
        let fast = Score {
            area: 11.,
            depth: 2,
            slack: None,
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
            let (_, reference) = evaluate(
                &Budget::new(Some(1), None),
                &prepare(&d, expected, &Options::default()).unwrap(),
                "ripple",
                &Options::default(),
                None,
            )
            .unwrap();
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
        let (_, reference) = evaluate(
            &Budget::new(Some(1), None),
            &prepare(&d, "csa31", &Options::default()).unwrap(),
            "ripple",
            &Options::default(),
            None,
        )
        .unwrap();
        select(&[], &mut d).unwrap();
        assert_eq!(d.bits.unwrap().mapped, reference.bits.unwrap().mapped);
    }
}
