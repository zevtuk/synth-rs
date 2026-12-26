use super::{execute_command, Design};
use passes::equiv::sat::profile;
use std::fmt::Write;
use std::time::Instant;

/// Emit whitespace-separated records after the command timer stops.
/// Indices refer to nonempty commands and searches within each command.
pub(super) fn command(index: usize, line: &str, design: &mut Design) -> Result<(), String> {
    let verb = line.split_whitespace().next().unwrap();
    let start = Instant::now();
    let (result, trace) = profile::collect(|| execute_command(line, design));
    let elapsed = start.elapsed().as_nanos();
    let status = if result.is_ok() { "ok" } else { "error" };
    let mut log = format!("M10_PASS {index} {verb} {elapsed} {status}\n");
    for (i, q) in trace.queries.iter().enumerate() {
        let s = q.stats;
        let l = q.limits;
        writeln!(
            log,
            "M10_SAT {index} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {}",
            i + 1,
            q.outcome,
            q.elapsed.as_nanos(),
            q.variables,
            q.clauses,
            s.decisions,
            s.conflicts,
            s.implications,
            s.watch_visits,
            s.watch_moves,
            s.learned_clauses,
            s.learned_literals,
            s.nonchronological_jumps,
            l.max_decisions,
            l.max_conflicts,
            l.max_learned_literals
        )
        .unwrap();
        let p = q.propagation;
        write!(
            log,
            "M10_PROP {index} {} {} {}",
            i + 1,
            p.elapsed.as_nanos(),
            p.calls
        )
        .unwrap();
        for w in p.widths {
            write!(
                log,
                " {} {} {} {}",
                w.satisfied, w.moved, w.implied, w.conflict
            )
            .unwrap();
        }
        log.push('\n');
    }
    for (phase, (count, elapsed)) in trace.sweep {
        writeln!(
            log,
            "M10_SWEEP {index} {phase} {count} {}",
            elapsed.as_nanos()
        )
        .unwrap();
    }
    eprint!("{log}");
    result
}
