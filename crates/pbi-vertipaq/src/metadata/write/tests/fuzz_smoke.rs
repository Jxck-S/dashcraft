// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
// Source: crates/metadata/tests/fuzz_smoke.rs
//! Fuzz smoke test: mutated `metadata.sqlitedb` images, and fixture rows edited at random, give
//! `Err` or a result, never a panic. A deterministic, in-process stand-in until a cargo-fuzz
//! target exists for the writer.

#![allow(clippy::indexing_slicing, clippy::panic)]

use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::metadata::write::*;

const FIXTURE: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/data/metadata_engine/synthetic.sqlitedb"
));

const NOW: i64 = 134_000_000_000_000_000;

/// xorshift64: tiny, deterministic, good enough to pick mutations.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }
}

/// 1–6 random mutations: bit flips, byte sets, truncation, insertion, deletion, chunk copies.
fn mutate(rng: &mut Rng, data: &mut Vec<u8>) {
    for _ in 0..1 + rng.below(6) {
        let len = data.len();
        match rng.below(6) {
            0 if len > 0 => {
                let i = rng.below(len);
                data[i] ^= 1 << rng.below(8);
            }
            1 if len > 0 => {
                let i = rng.below(len);
                data[i] = rng.next() as u8;
            }
            2 if rng.below(8) == 0 => data.truncate(rng.below(len + 1)),
            3 => {
                let at = rng.below(len + 1);
                let n = 1 + rng.below(16);
                let bytes: Vec<u8> = (0..n).map(|_| rng.next() as u8).collect();
                data.splice(at..at, bytes);
            }
            4 if len > 0 => {
                let a = rng.below(len);
                let b = (a + 1 + rng.below(64)).min(len);
                data.drain(a..b);
            }
            5 if len > 1 => {
                let a = rng.below(len);
                let n = (1 + rng.below(64)).min(len - a);
                let chunk = data[a..a + n].to_vec();
                let at = rng.below(len + 1);
                data.splice(at..at, chunk);
            }
            _ => {}
        }
    }
}

fn run(
    target: &str,
    iters: usize,
    mut input: impl FnMut(&mut Rng) -> Vec<u8>,
    exercise: impl Fn(&[u8]),
) {
    let mut rng = Rng::new(target.len() as u64 * 7919);
    for i in 0..iters {
        let data = input(&mut rng);
        if catch_unwind(AssertUnwindSafe(|| exercise(&data))).is_err() {
            panic!("{target}: input #{i} panicked");
        }
    }
}

#[test]
fn mutated_images_are_read_and_rewritten_without_panicking() {
    let model = read_tmsl(FIXTURE).unwrap();
    run(
        "metadata_sqlitedb",
        400,
        |rng| {
            let mut data = FIXTURE.to_vec();
            mutate(rng, &mut data);
            data
        },
        |data| {
            let _ = read_tmsl(data);
            let _ = read_tables(data);
            let _ = apply_at(data, &model, NOW);
            let _ = structural_at(data, &model, &EncodedData::default(), NOW);
        },
    );
}

const TEXTS: &[&str] = &[
    "",
    "Sales",
    "Calendar",
    "Date",
    "Amount",
    "x",
    "[",
    "'",
    "\u{0}",
    "Sales[Amount]",
];
const INTS: &[i64] = &[
    0,
    1,
    2,
    3,
    4,
    -1,
    6,
    8,
    9,
    10,
    17,
    19,
    1567,
    i64::MAX,
    i64::MIN,
    1 << 32,
];

/// Applies a byte script to the fixture rows: each 6-byte op picks a table, row and column, then
/// sets a value, nulls it, removes or duplicates the row.
fn apply_script(base: &MetadataTables, script: &[u8]) -> MetadataTables {
    let mut t = base.clone();
    let names: Vec<String> = base.table_names().map(str::to_string).collect();
    for op in script.chunks(6).take(256) {
        let at = |i: usize| op.get(i).copied().unwrap_or(0) as usize;
        let name = &names[at(1) % names.len()];
        let mut rows = t.rows(name).to_vec();
        if rows.is_empty() {
            continue;
        }
        let r = at(2) % rows.len();
        let col = rows[r].keys().nth(at(3) % rows[r].len().max(1)).cloned();
        let value = match at(0) % 7 {
            0 => Some(MetaValue::Integer(INTS[at(4) % INTS.len()])),
            1 => Some(MetaValue::Text(TEXTS[at(4) % TEXTS.len()].to_string())),
            2 => Some(MetaValue::Null),
            3 => Some(MetaValue::Real([f64::NAN, -0.0, 1e300, 0.5][at(4) % 4])),
            4 => Some(MetaValue::Blob(vec![at(4) as u8; at(5) % 9])),
            5 => {
                rows.remove(r);
                None
            }
            _ => {
                let copy = rows[r].clone();
                rows.push(copy);
                None
            }
        };
        if let (Some(v), Some(c)) = (value, col) {
            rows[r].insert(c, v);
        }
        t.insert_table(name.clone(), rows);
    }
    t
}

#[test]
fn rows_edited_at_random_build_and_apply_without_panicking() {
    let base = tables_from_sqlitedb(FIXTURE).unwrap();
    let all = tables_from_sqlitedb_all(FIXTURE).unwrap();
    run(
        "metadata_rows",
        2000,
        |rng| {
            (0..6 * (1 + rng.below(8)))
                .map(|_| rng.next() as u8)
                .collect()
        },
        |script| {
            let tables = apply_script(&base, script);
            if let Ok(model) = build_model(&tables) {
                let _ = apply_model_at(&tables, &model, NOW);
                let _ = apply_model_at(&base, &model, NOW);
                let _ = apply_structural_at(&all, &model, &EncodedData::default(), NOW);
            }
        },
    );
}

fn database(build: impl FnOnce(&rusqlite::Connection)) -> Vec<u8> {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    build(&conn);
    conn.serialize("main").unwrap().to_vec()
}

/// Regression (code review): loading is bounded in bytes across tables, not only in cells, so a
/// small database of long column names and empty rows is refused instead of exhausting memory.
#[test]
fn loads_are_bounded_in_bytes() {
    let long = database(|conn| {
        let name = "N".repeat(2000);
        conn.execute_batch(&format!(
            "CREATE TABLE \"Model\" (ID INTEGER PRIMARY KEY, {name} TEXT)"
        ))
        .unwrap();
    });
    let err = tables_from_sqlitedb(&long).unwrap_err();
    assert!(err.to_string().contains("column name longer"), "{err}");

    let wide = database(|conn| {
        let columns: Vec<String> = (0..1990)
            .map(|i| format!("{}{i:04}", "C".repeat(996)))
            .collect();
        conn.execute_batch(&format!(
            "CREATE TABLE \"Column\" (ID INTEGER PRIMARY KEY, {});",
            columns.join(" TEXT, ") + " TEXT"
        ))
        .unwrap();
        let mut insert = conn
            .prepare("INSERT INTO \"Column\" (ID) VALUES (?1)")
            .unwrap();
        for id in 1..=600 {
            insert.execute([id]).unwrap();
        }
    });
    assert!(wide.len() < 4 << 20, "{} bytes", wide.len());
    let err = tables_from_sqlitedb(&wide).unwrap_err();
    assert!(err.to_string().contains("too large to load"), "{err}");
}
