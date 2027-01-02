//! Optional process-wide CLI timing trace. Counters belong to the innermost
//! span. Worker threads inherit only the caller's span ID.
use std::cell::Cell;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    OnceLock,
};
use std::time::Instant;

static ZERO: OnceLock<Instant> = OnceLock::new();
static NEXT: AtomicUsize = AtomicUsize::new(1);

#[derive(Default, Clone, Copy)]
pub struct Work {
    pub partitions: usize,
    pub hits: usize,
    pub queries: usize,
    pub decisions: usize,
    pub conflicts: usize,
    pub sat_ns: u128,
}

thread_local! {
    static CURRENT: Cell<usize> = const { Cell::new(0) };
    static WORK: Cell<Work> = Cell::default();
}

pub fn enable() {
    ZERO.get_or_init(Instant::now);
}

pub fn enabled() -> bool {
    ZERO.get().is_some()
}

pub fn current() -> usize {
    CURRENT.get()
}

pub fn count(update: impl FnOnce(&mut Work)) {
    if enabled() {
        let mut work = WORK.get();
        update(&mut work);
        WORK.set(work);
    }
}

/// Kept on the creating thread so Drop restores the correct parent.
#[must_use]
pub struct Span<'a> {
    name: &'a str,
    size: usize,
    parent: usize,
    start: u128,
    previous: (usize, Work),
    local: std::marker::PhantomData<*mut ()>,
}

pub fn enter(name: &str, size: usize) -> Option<Span<'_>> {
    child(name, size, current())
}

pub fn child(name: &str, size: usize, parent: usize) -> Option<Span<'_>> {
    let clock = ZERO.get()?;
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let previous = (CURRENT.replace(id), WORK.take());
    Some(Span {
        name,
        size,
        parent,
        previous,
        start: clock.elapsed().as_nanos(),
        local: std::marker::PhantomData,
    })
}

impl Drop for Span<'_> {
    fn drop(&mut self) {
        let end = ZERO.get().unwrap().elapsed().as_nanos();
        let id = CURRENT.replace(self.previous.0);
        let w = WORK.replace(self.previous.1);
        eprintln!(
            "R66_V1 {id} {} {:?} {} {end} {} {} {} {} {} {} {} {}",
            self.parent,
            std::thread::current().id(),
            self.start,
            self.name,
            self.size,
            w.partitions,
            w.hits,
            w.queries,
            w.decisions,
            w.conflicts,
            w.sat_ns
        );
    }
}
