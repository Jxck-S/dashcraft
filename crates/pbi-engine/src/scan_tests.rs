use super::*;

/// Restores the thread's scan threads when dropped.
struct Threads;

impl Threads {
    fn set(n: usize) -> Self {
        set_threads(Some(n));
        Threads
    }
}

impl Drop for Threads {
    fn drop(&mut self) {
        set_threads(None);
    }
}

fn sum_ordered(values: &[f64], threads: usize) -> f64 {
    let parts = ordered(
        values.len(),
        threads,
        |range| values[range].iter().fold(0.0, |a, v| a + v),
        |_| false,
    )
    .unwrap();
    parts.into_iter().fold(0.0, |a, v| a + v)
}

#[test]
fn ordered_returns_every_morsel_in_row_order() {
    for rows in [
        0,
        1,
        MORSEL - 1,
        MORSEL,
        MORSEL + 1,
        3 * MORSEL + 17,
        PARALLEL_MIN_ROWS + 5,
    ] {
        for threads in [1, 2, 3, 8] {
            let parts = ordered(rows, threads, |r| (r.start, r.end), |_| false).unwrap();
            assert_eq!(
                parts.len(),
                morsel_count(rows),
                "{rows} rows, {threads} threads"
            );
            let mut next = 0;
            for (start, end) in parts {
                assert_eq!(start, next);
                assert!(end > start && end - start <= MORSEL);
                next = end;
            }
            assert_eq!(next, rows);
        }
    }
}

#[test]
fn ordered_float_sums_are_identical_on_any_thread_count() {
    // Values whose sum depends on the order of the additions.
    let values: Vec<f64> = (0..(5 * MORSEL + 123))
        .map(|i| {
            let x = (i as f64 * 0.618_033_988_749).fract();
            if i % 7 == 0 { x * 1e12 } else { x * 1e-3 }
        })
        .collect();
    let one = sum_ordered(&values, 1);
    for threads in [2, 3, 4, 8, 16] {
        for _ in 0..3 {
            assert_eq!(sum_ordered(&values, threads).to_bits(), one.to_bits());
        }
    }
}

#[test]
fn ordered_stops_after_the_first_stopping_morsel() {
    let rows = 10 * MORSEL;
    for threads in [1, 2, 4, 8] {
        let parts = ordered(rows, threads, |r| r.start / MORSEL, |m| *m == 3 || *m == 6).unwrap();
        assert_eq!(parts, [0, 1, 2, 3], "{threads} threads");
    }
}

#[test]
fn a_panicking_worker_yields_none() {
    let rows = 4 * MORSEL;
    for threads in [1, 4] {
        let parts = ordered(
            rows,
            threads,
            |r| {
                assert_ne!(r.start, 2 * MORSEL, "boom");
                r.start
            },
            |_| false,
        );
        assert!(parts.is_none(), "{threads} threads");
        let states = per_worker(
            rows,
            threads,
            || 0usize,
            |_, r| assert_ne!(r.start, MORSEL, "boom"),
        );
        assert!(states.is_none(), "{threads} threads");
    }
}

#[test]
fn per_worker_covers_every_row_once() {
    let rows = 7 * MORSEL + 3;
    for threads in [1, 2, 5] {
        let states = per_worker(rows, threads, Vec::new, |s, r| s.push(r)).unwrap();
        assert!(states.len() <= threads);
        let mut ranges: Vec<_> = states.into_iter().flatten().collect();
        ranges.sort_by_key(|r| r.start);
        let covered: usize = ranges.iter().map(|r| r.len()).sum();
        assert_eq!(covered, rows);
        assert!(ranges.windows(2).all(|w| w[0].end == w[1].start));
    }
}

#[test]
fn threads_follow_the_override_and_the_size() {
    let _guard = Threads::set(8);
    assert_eq!(configured_threads(), 8);
    assert_eq!(threads_for(PARALLEL_MIN_ROWS - 1, 8), 1);
    assert_eq!(threads_for(10_000_000, 8), 8);
    assert_eq!(threads_for(PARALLEL_MIN_ROWS, 8), 2);
    // A large state per worker makes fewer workers worth it.
    assert_eq!(threads_for(10_000_000, 2_000_000), 8);
    assert_eq!(threads_for(10_000_000, 4_000_000), 5);
    set_threads(Some(0));
    assert_eq!(configured_threads(), 1);
}

#[test]
fn counts_ids_like_a_serial_count() {
    let rows = 3 * PARALLEL_MIN_ROWS + 11;
    let ids: Vec<u32> = (0..rows).map(|r| ((r * 7) % 13) as u32).collect();
    let visible = RowSet::from_rows(rows, (0..rows).filter(|r| r % 5 != 0));
    let mut all = vec![0u64; 13];
    let mut some = vec![0u64; 13];
    for (r, id) in ids.iter().enumerate() {
        all[*id as usize] += 1;
        if visible.contains(r) {
            some[*id as usize] += 1;
        }
    }
    for threads in [1, 3, 8] {
        let _guard = Threads::set(threads);
        assert_eq!(count_ids(&ids, 13, None).unwrap(), all);
        assert_eq!(count_ids(&ids, 13, Some(&visible)).unwrap(), some);
        assert_eq!(
            count_ids(&ids, 13, Some(&RowSet::empty(rows))).unwrap(),
            [0; 13]
        );
    }
    assert!(count_ids(&[], 0, None).unwrap().is_empty());
    // Ids past the cardinality are not counted.
    assert_eq!(count_ids(&[0, 5, 1], 2, None).unwrap(), [1, 1]);
}

#[test]
fn masks_ids_like_a_serial_mask() {
    for rows in [0, 1, 63, 64, 65, MORSEL + 1, PARALLEL_MIN_ROWS + 70] {
        let ids: Vec<u32> = (0..rows).map(|r| (r % 11) as u32).collect();
        let allowed: Vec<bool> = (0..10).map(|id| id % 3 == 0).collect();
        // A universe one row larger than the column (the blank row).
        let expected = RowSet::from_rows(
            rows + 1,
            (0..rows).filter(|r| allowed.get(r % 11).copied().unwrap_or(false)),
        );
        for threads in [1, 4] {
            let _guard = Threads::set(threads);
            let mask = mask_ids(&ids, &allowed, rows + 1).unwrap();
            assert_eq!(mask, expected, "{rows} rows, {threads} threads");
            assert!(!mask.contains(rows));
        }
    }
}
