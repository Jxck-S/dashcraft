// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! Morsel-driven parallel scans over the rows of one table.
//!
//! The rows `0..n` are cut into morsels of [`MORSEL`] rows (always the same
//! cut, whatever the number of threads). Workers take morsels from a shared
//! counter, so a slow worker does not hold the others back:
//!
//! - [`per_worker`] gives each worker one state; the caller merges them in
//!   any order. For integer counts and sums, whose result does not depend on
//!   the order of the additions.
//! - [`ordered`] gives each morsel its own state and returns them in row
//!   order. A caller that merges them in that order (sums of doubles) gets the
//!   same bits on one thread or on many, run after run.
//!
//! Small scans (fewer than [`PARALLEL_MIN_ROWS`] rows) stay on the calling
//! thread. The workers are scoped threads started per scan; a worker that
//! panics makes the scan return `None` instead of propagating the panic.
//! `DASHCRAFT_SCAN_THREADS` caps the threads (default: the available
//! parallelism).

use std::cell::Cell;
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::rowset::RowSet;

/// Rows a worker takes at a time (a multiple of 64, so a morsel covers whole
/// bitset words of a [`RowSet`]).
pub const MORSEL: usize = 1 << 16;
/// Below this many rows a scan stays on the calling thread: starting a
/// scoped thread costs more than scanning a few morsels.
pub const PARALLEL_MIN_ROWS: usize = 1 << 18;
/// Fewest rows that make starting one more worker worth it.
const ROWS_PER_THREAD: usize = 1 << 17;
/// Most bytes of state all the workers of one [`per_worker`] scan may hold.
const STATE_BUDGET: usize = 1 << 30;
/// Most threads, whatever the machine or the environment says.
const MAX_THREADS: usize = 256;

thread_local! {
    /// Threads the scans started from this thread may use (tests, benchmarks).
    static THREADS: Cell<Option<usize>> = const { Cell::new(None) };
}

/// Sets (or clears) the threads the scans started from this thread may use,
/// overriding `DASHCRAFT_SCAN_THREADS` and the machine's parallelism.
pub fn set_threads(n: Option<usize>) {
    THREADS.with(|t| t.set(n.map(|n| n.clamp(1, MAX_THREADS))));
}

/// Threads a scan may use: [`set_threads`] for this thread, else
/// `DASHCRAFT_SCAN_THREADS`, else the available parallelism (at most 256).
pub fn configured_threads() -> usize {
    if let Some(n) = THREADS.with(Cell::get) {
        return n;
    }
    static N: OnceLock<usize> = OnceLock::new();
    *N.get_or_init(|| {
        std::env::var("DASHCRAFT_SCAN_THREADS")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .filter(|n| *n >= 1)
            .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()))
            .min(MAX_THREADS)
    })
}

/// Threads for a scan of `rows` rows whose workers each hold `state_bytes`
/// of state: one for small scans, else at most one per [`ROWS_PER_THREAD`]
/// rows, fewer when the states would not fit in the budget or would cost
/// more to merge than the rows they save (about two rows per byte of state).
pub fn threads_for(rows: usize, state_bytes: usize) -> usize {
    if rows < PARALLEL_MIN_ROWS {
        return 1;
    }
    let by_rows = (rows / ROWS_PER_THREAD).max(1);
    let by_memory = (STATE_BUDGET / state_bytes.max(1)).max(1);
    let by_merge = rows
        .checked_div(state_bytes / 2)
        .unwrap_or(usize::MAX)
        .max(1);
    configured_threads()
        .min(by_rows)
        .min(by_memory)
        .min(by_merge)
        .max(1)
}

/// Morsels of a scan of `rows` rows.
pub fn morsel_count(rows: usize) -> usize {
    rows.div_ceil(MORSEL)
}

fn morsel(m: usize, rows: usize) -> Range<usize> {
    let start = m.saturating_mul(MORSEL).min(rows);
    start..start.saturating_add(MORSEL).min(rows)
}

/// Runs `task(w)` for every worker `w` in `0..threads` (the calling thread
/// runs worker 0), each result in order of `w`; `None` when a task panicked.
fn run<T: Send>(threads: usize, task: impl Fn(usize) -> T + Sync) -> Option<Vec<T>> {
    let one = |w: usize| catch_unwind(AssertUnwindSafe(|| task(w))).ok();
    if threads <= 1 {
        return one(0).map(|t| vec![t]);
    }
    let one = &one;
    std::thread::scope(|sc| {
        let handles: Vec<_> = (1..threads)
            .map(|w| {
                std::thread::Builder::new()
                    .name(format!("dashcraft-scan-{w}"))
                    .spawn_scoped(sc, move || one(w))
                    .map_err(|_| w)
            })
            .collect();
        let mut out = Vec::with_capacity(threads);
        out.push(one(0));
        for h in handles {
            out.push(match h {
                Ok(h) => h.join().ok().flatten(),
                // The system refused a thread: run its share here.
                Err(w) => one(w),
            });
        }
        out.into_iter().collect()
    })
}

/// Runs `work(state, rows)` over the morsels of `0..rows` on `threads`
/// workers, each with its own state made by `make`; returns the states, in no
/// particular order of rows (`None`: a worker panicked).
pub fn per_worker<S: Send>(
    rows: usize,
    threads: usize,
    make: impl Fn() -> S + Sync,
    work: impl Fn(&mut S, Range<usize>) + Sync,
) -> Option<Vec<S>> {
    let threads = threads.clamp(1, morsel_count(rows).max(1));
    let next = AtomicUsize::new(0);
    run(threads, |_| {
        let mut s = make();
        loop {
            let m = next.fetch_add(1, Ordering::Relaxed);
            let range = morsel(m, rows);
            if range.is_empty() {
                break;
            }
            work(&mut s, range);
        }
        s
    })
}

/// Runs `work(rows)` for every morsel of `0..rows` on `threads` workers and
/// returns the morsels' results in row order (`None`: a worker panicked).
///
/// When `stop` holds for the result of morsel `m` (an error that wins over
/// anything after it), the morsels after `m` may be skipped: the result then
/// ends with the first morsel whose result stops the scan, every morsel
/// before it included.
pub fn ordered<S: Send>(
    rows: usize,
    threads: usize,
    work: impl Fn(Range<usize>) -> S + Sync,
    stop: impl Fn(&S) -> bool + Sync,
) -> Option<Vec<S>> {
    let morsels = morsel_count(rows);
    let threads = threads.clamp(1, morsels.max(1));
    let next = AtomicUsize::new(0);
    // Lowest morsel whose result stops the scan.
    let stop_at = AtomicUsize::new(usize::MAX);
    let parts = run(threads, |_| {
        let mut done: Vec<(usize, S)> = Vec::new();
        loop {
            let m = next.fetch_add(1, Ordering::Relaxed);
            if m >= morsels || m > stop_at.load(Ordering::Relaxed) {
                break;
            }
            let s = work(morsel(m, rows));
            if stop(&s) {
                stop_at.fetch_min(m, Ordering::Relaxed);
            }
            done.push((m, s));
        }
        done
    })?;
    let mut all: Vec<(usize, S)> = parts.into_iter().flatten().collect();
    all.sort_unstable_by_key(|(m, _)| *m);
    let mut out = Vec::with_capacity(all.len());
    for (expected, (m, s)) in all.into_iter().enumerate() {
        // Morsels are taken in increasing order, so every morsel up to the
        // first stopping one ran; later ones may be missing.
        if m != expected {
            break;
        }
        let last = stop(&s);
        out.push(s);
        if last {
            break;
        }
    }
    Some(out)
}

/// Per dictionary id of `ids` (`cardinality` ids), the number of rows with
/// that id among `rows` (all rows of `ids` when `None`). Integer counts, so
/// the result is the same on any number of threads. `None`: a worker
/// panicked.
pub fn count_ids(ids: &[u32], cardinality: usize, rows: Option<&RowSet>) -> Option<Vec<u64>> {
    let n = ids.len();
    let state = cardinality.saturating_mul(std::mem::size_of::<u64>());
    let threads = threads_for(rows.map_or(n, RowSet::count), state);
    let parts = per_worker(
        n,
        threads,
        || vec![0u64; cardinality],
        |counts, range| {
            let mut bump = |row: usize| {
                if let Some(c) = ids.get(row).and_then(|id| counts.get_mut(*id as usize)) {
                    *c += 1;
                }
            };
            match rows {
                Some(rows) => rows.iter_range(range).for_each(&mut bump),
                None => range.for_each(&mut bump),
            }
        },
    )?;
    let mut parts = parts.into_iter();
    let mut out = parts.next().unwrap_or_else(|| vec![0u64; cardinality]);
    for part in parts {
        for (o, p) in out.iter_mut().zip(part) {
            *o += p;
        }
    }
    Some(out)
}

/// Rows (`universe` rows, at least `ids.len()`) whose dictionary id is
/// allowed (`allowed[id]`; ids past its end are not), built a 64-row word at
/// a time, morsels in parallel. `None`: a worker panicked.
pub fn mask_ids(ids: &[u32], allowed: &[bool], universe: usize) -> Option<RowSet> {
    let n = ids.len().min(universe);
    let ids = ids.get(..n).unwrap_or_default();
    let threads = threads_for(n, MORSEL / 8);
    let parts = ordered(
        n,
        threads,
        |range| {
            let ids = ids.get(range).unwrap_or_default();
            ids.chunks(64)
                .map(|chunk| {
                    chunk.iter().enumerate().fold(0u64, |word, (bit, id)| {
                        let ok = allowed.get(*id as usize).copied().unwrap_or(false);
                        word | (u64::from(ok) << bit)
                    })
                })
                .collect::<Vec<u64>>()
        },
        |_| false,
    )?;
    Some(RowSet::from_words(universe, parts.into_iter().flatten()))
}

#[cfg(test)]
#[path = "scan_tests.rs"]
mod tests;
