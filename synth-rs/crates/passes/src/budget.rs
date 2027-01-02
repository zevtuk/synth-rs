//! One owner splits a stage into bounded waves. A child borrows one lane
//! and runs nested work inline, so it never blocks on a sibling's permit.
use crate::equiv::sat::profile;
use std::sync::atomic::{AtomicUsize, Ordering};

thread_local! {
    static PROOF: std::cell::Cell<(usize, Option<usize>)> = const {std::cell::Cell::new((1, None))};
}

/// Scope proof preparation to the calling thread. Worker threads start
/// serial and ordered stages suppress nested preparation on the caller too.
pub fn with_proof_jobs<T>(jobs: usize, memory_mib: Option<usize>, run: impl FnOnce() -> T) -> T {
    struct Reset((usize, Option<usize>));
    impl Drop for Reset {
        fn drop(&mut self) {
            PROOF.set(self.0);
        }
    }
    let _guard = Reset(PROOF.replace((jobs.max(1), memory_mib)));
    run()
}

pub(crate) fn proof_budget(trial_mib: usize) -> Option<Budget<'static>> {
    let (jobs, memory) = PROOF.get();
    if jobs < 2 {
        return None;
    }
    let budget = Budget::new(Some(jobs), memory);
    (budget.memory_mib / trial_mib >= 2).then_some(budget)
}

pub struct Budget<'a> {
    jobs: usize,
    memory_mib: usize,
    cancelled: &'a (dyn Fn() -> bool + Sync),
}

impl Budget<'static> {
    pub fn new(jobs: Option<usize>, memory_mib: Option<usize>) -> Self {
        Self {
            jobs: jobs
                .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, usize::from)),
            memory_mib: memory_mib.unwrap_or_else(available_mib),
            cancelled: &|| false,
        }
    }
}

impl Budget<'_> {
    pub fn stage(&mut self, serial: bool) -> Budget<'_> {
        Budget {
            jobs: if serial { 1 } else { self.jobs },
            memory_mib: self.memory_mib,
            cancelled: self.cancelled,
        }
    }

    pub fn checkpoint(&self) -> Result<(), String> {
        if (self.cancelled)() {
            return Err("E_CLI: work cancelled".into());
        }
        Ok(())
    }

    /// Each reservation covers a live trial through ordered consumption.
    /// A single trial always has the serial path, even below its estimate.
    pub fn ordered<I: Sync, T: Send>(
        &mut self,
        items: &[I],
        trial_mib: usize,
        run: impl Fn(&I, &mut Budget<'_>) -> Result<T, String> + Sync,
        mut consume: impl FnMut(&I, T) -> Result<(), String>,
    ) -> Result<(), String> {
        let slots = self.jobs.min(self.memory_mib / trial_mib.max(1)).max(1);
        let _limit = ir::trace::enter("budget.slots", slots.min(items.len()));
        drop(ir::trace::enter("budget.trial_mib", trial_mib));
        for wave in items.chunks(slots) {
            self.checkpoint()?;
            let _batch = ir::trace::enter("batch", wave.len());
            let parent = ir::trace::current();
            let mut lane = Budget {
                jobs: 1,
                memory_mib: trial_mib,
                cancelled: self.cancelled,
            };
            if let [item] = wave {
                let result = with_proof_jobs(1, None, || run(item, &mut lane));
                drop(_batch);
                with_proof_jobs(1, None, || consume(item, result?))?;
                continue;
            }

            // Failure at i cancels only later indices. Earlier work can still
            // produce the first serial diagnostic, regardless of finish order.
            let first = AtomicUsize::new(wave.len());
            let profiling = profile::enabled();
            let results = std::thread::scope(|scope| {
                let mut handles = Vec::new();
                let mut failure = None;
                let (run, first, outer) = (&run, &first, self.cancelled);
                for (i, item) in wave.iter().enumerate() {
                    let handle = std::thread::Builder::new()
                        .stack_size(8 << 20)
                        .spawn_scoped(scope, move || {
                            let _worker = ir::trace::child("worker", 0, parent);
                            let cancelled = || outer() || i > first.load(Ordering::Relaxed);
                            let mut lane = Budget {
                                jobs: 1,
                                memory_mib: trial_mib,
                                cancelled: &cancelled,
                            };
                            let mut task = || {
                                let result =
                                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                        lane.checkpoint()?;
                                        run(item, &mut lane)
                                    }))
                                    .unwrap_or_else(|_| Err("E_CLI: worker panicked".into()));
                                if result.is_err() {
                                    first.fetch_min(i, Ordering::Relaxed);
                                }
                                result
                            };
                            if profiling {
                                let (value, trace) = profile::collect(task);
                                (value, Some(trace))
                            } else {
                                (task(), None)
                            }
                        });
                    match handle {
                        Ok(h) => handles.push(h),
                        Err(e) => {
                            failure = Some(format!("E_CLI: worker creation failed: {e}"));
                            break;
                        }
                    }
                }
                // Never short circuit joining. A second unjoined panic would
                // otherwise escape thread::scope during cleanup.
                let mut values = Vec::new();
                for h in handles {
                    let _wait = ir::trace::enter("join", 0);
                    values.push(
                        h.join()
                            .unwrap_or_else(|_| (Err("E_CLI: worker panicked".into()), None)),
                    );
                }
                if let Some(e) = failure {
                    values.push((Err(e), None));
                }
                values
            });
            drop(_batch);
            for (item, (result, trace)) in wave.iter().zip(results) {
                if let Some(trace) = trace {
                    profile::append(trace);
                }
                with_proof_jobs(1, None, || consume(item, result?))?;
            }
        }
        Ok(())
    }
}

// Keep half the remaining memory for the base, winner, OS and estimation
// error. On Linux include finite cgroup v2 limits at each visible level.
fn available_mib() -> usize {
    let mut bytes = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|s| {
            s.lines().find_map(|line| {
                line.strip_prefix("MemAvailable:")?
                    .split_whitespace()
                    .next()?
                    .parse::<u64>()
                    .ok()
            })
        })
        .map(|kb| kb.saturating_mul(1024));
    if let Ok(groups) = std::fs::read_to_string("/proc/self/cgroup") {
        if let Some(path) = groups.lines().find_map(|s| s.strip_prefix("0::/")) {
            let root = std::path::Path::new("/sys/fs/cgroup");
            let group = root.join(path);
            for dir in group.ancestors().take_while(|p| p.starts_with(root)) {
                let read = |key: &str| {
                    std::fs::read_to_string(dir.join(key))
                        .ok()?
                        .trim()
                        .parse::<u64>()
                        .ok()
                };
                if let (Some(max), Some(used)) = (read("memory.max"), read("memory.current")) {
                    bytes = Some(bytes.unwrap_or(u64::MAX).min(max.saturating_sub(used)));
                }
            }
        }
    }
    bytes.map_or(usize::MAX, |n| {
        usize::try_from(n >> 21).unwrap_or(usize::MAX)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;
    use std::thread;

    #[test]
    fn nested_proofs_never_create_another_pool() {
        with_proof_jobs(4, Some(128), || {
            let mut budget = proof_budget(16).unwrap();
            for items in [&[0, 1][..], &[0][..]] {
                budget
                    .ordered(
                        items,
                        16,
                        |_, _| {
                            assert!(proof_budget(16).is_none());
                            Ok(())
                        },
                        |_, _| {
                            assert!(proof_budget(16).is_none());
                            Ok(())
                        },
                    )
                    .unwrap();
            }
            assert!(proof_budget(16).is_some());
        });
        assert!(proof_budget(16).is_none());
    }

    #[test]
    fn memory_limits_waves_and_nested_work_stays_inline() {
        let mut budget = Budget::new(Some(12), Some(100));
        let active = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        let pair = Barrier::new(2);
        let mut order = vec![];
        budget
            .ordered(
                &[0, 1, 2, 3],
                50,
                |&i, lane| {
                    let count = active.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(count, Ordering::SeqCst);
                    pair.wait();
                    let owner = thread::current().id();
                    let mut sum = 0;
                    lane.ordered(
                        &[1, 2],
                        1,
                        |&j, _| {
                            assert_eq!(thread::current().id(), owner);
                            Ok(i + j)
                        },
                        |_, value| {
                            sum += value;
                            Ok(())
                        },
                    )?;
                    active.fetch_sub(1, Ordering::SeqCst);
                    Ok(sum)
                },
                |_, v| {
                    order.push(v);
                    Ok(())
                },
            )
            .unwrap();
        assert_eq!(peak.load(Ordering::SeqCst), 2);
        assert_eq!(order, [3, 5, 7, 9]);
    }

    #[test]
    fn no_headroom_uses_caller_even_when_trial_exceeds_budget() {
        let owner = thread::current().id();
        let mut budget = Budget::new(Some(4), Some(1));
        budget
            .ordered(
                &[0, 1, 2],
                64,
                |_, _| Ok(thread::current().id()),
                |_, id| {
                    assert_eq!(id, owner);
                    Ok(())
                },
            )
            .unwrap();
    }

    #[test]
    fn earlier_error_wins_and_later_work_observes_cancellation() {
        let mut budget = Budget::new(Some(3), Some(100));
        let ready = Barrier::new(3);
        let cancelled = AtomicUsize::new(0);
        let err = budget
            .ordered(
                &[0, 1, 2, 3],
                1,
                |&i, lane| {
                    assert_ne!(i, 3);
                    ready.wait();
                    if i == 1 {
                        return Err("second".into());
                    }
                    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
                    if i == 2 {
                        while lane.checkpoint().is_ok() {
                            assert!(std::time::Instant::now() < until);
                            thread::yield_now();
                        }
                        cancelled.store(1, Ordering::Release);
                        return Ok(());
                    }
                    while cancelled.load(Ordering::Acquire) == 0 {
                        assert!(std::time::Instant::now() < until);
                        thread::yield_now();
                    }
                    lane.checkpoint()?;
                    Err("first".into())
                },
                |_, _| panic!("no results expected"),
            )
            .unwrap_err();
        assert_eq!(err, "first");
        assert_eq!(cancelled.load(Ordering::Acquire), 1);
    }

    #[test]
    fn worker_panics_are_joined_and_budget_can_be_reused() {
        let mut budget = Budget::new(Some(2), Some(100));
        let pair = Barrier::new(2);
        let err = budget
            .ordered(
                &[0, 1],
                1,
                |_, _| -> Result<(), String> {
                    pair.wait();
                    panic!("injected failure")
                },
                |_, _| Ok(()),
            )
            .unwrap_err();
        assert!(err.contains("worker panicked"));
        let mut order = vec![];
        budget
            .ordered(
                &[0, 1],
                1,
                |&i, _| Ok(i),
                |_, i| {
                    order.push(i);
                    Ok(())
                },
            )
            .unwrap();
        assert_eq!(order, [0, 1]);
    }
}
