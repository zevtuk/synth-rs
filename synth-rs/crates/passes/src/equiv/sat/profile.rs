//! Opt-in, thread-local observation of complete SAT searches.
use super::{Limits, Stats};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    time::{Duration, Instant},
};

/// Watch outcomes grouped by clause length (2, 3, 4+).
#[derive(Debug, Default, Clone, Copy)]
pub struct Propagation {
    pub elapsed: Duration,
    pub calls: usize,
    pub widths: [Visits; 3],
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Visits {
    pub satisfied: usize,
    pub moved: usize,
    pub implied: usize,
    pub conflict: usize,
}

#[derive(Debug)]
pub struct Query {
    pub elapsed: Duration,
    pub variables: usize,
    pub clauses: usize,
    pub stats: Stats,
    pub propagation: Propagation,
    pub limits: Limits,
    /// SAT, UNSAT, or the error code returned by the search.
    pub outcome: &'static str,
}

#[derive(Default)]
pub struct Trace {
    pub queries: Vec<Query>,
    pub sweep: BTreeMap<&'static str, (usize, Duration)>,
}

/// Record disjoint intervals for local sweep checks only.
#[derive(Default)]
pub(crate) struct SweepTimer(Option<Instant>);

impl SweepTimer {
    pub(crate) fn start() -> Self {
        Self(start())
    }

    pub(crate) fn mark(&mut self, phase: &'static str) {
        if let Some(start) = &mut self.0 {
            let elapsed = start.elapsed();
            TRACE.with_borrow_mut(|trace| {
                let entry = trace.as_mut().unwrap().sweep.entry(phase).or_default();
                entry.0 += 1;
                entry.1 += elapsed;
            });
            *start = Instant::now();
        }
    }

    pub(crate) fn restart(&mut self) {
        if self.0.is_some() {
            self.0 = Some(Instant::now());
        }
    }
}

thread_local! {
    static TRACE: RefCell<Option<Trace>> = const { RefCell::new(None) };
}

struct Scope(Option<Trace>);

impl Drop for Scope {
    fn drop(&mut self) {
        TRACE.set(self.0.take());
    }
}

/// Collect this thread's searches in completion order. Nested calls
/// collect independently and restore the enclosing scope even on panic.
pub fn collect<T>(run: impl FnOnce() -> T) -> (T, Trace) {
    let _scope = Scope(TRACE.replace(Some(Trace::default())));
    let result = run();
    (result, TRACE.take().unwrap())
}

/// Workers collect only when the caller is profiling.
pub fn enabled() -> bool {
    TRACE.with_borrow(Option::is_some)
}

/// Replay a worker's measurements in deterministic candidate order.
/// Sweep durations sum worker time and may overlap in wall time.
pub fn append(worker: Trace) {
    TRACE.with_borrow_mut(|current| {
        let trace = current.as_mut().expect("active profiling scope");
        trace.queries.extend(worker.queries);
        for (phase, (count, elapsed)) in worker.sweep {
            let entry = trace.sweep.entry(phase).or_default();
            entry.0 += count;
            entry.1 += elapsed;
        }
    });
}

pub(super) fn start() -> Option<Instant> {
    TRACE.with_borrow(|queries| queries.is_some().then(Instant::now))
}

pub(super) fn record(query: Query) {
    TRACE.with_borrow_mut(|queries| queries.as_mut().unwrap().queries.push(query));
}

#[test]
fn scopes_are_isolated_and_restore_on_unwind() {
    assert!(start().is_none());
    let (_, outer) = collect(|| {
        let (_, inner) = collect(|| super::solve(&super::Cnf::new(0), Limits::default()).unwrap());
        assert_eq!(inner.queries[0].outcome, "SAT");
        assert!(std::panic::catch_unwind(|| collect(|| panic!())).is_err());
        assert!(start().is_some());
        super::solve(&super::Cnf::new(0), Limits::default()).unwrap();
    });
    assert_eq!(outer.queries.len(), 1);
    assert!(start().is_none());
}
