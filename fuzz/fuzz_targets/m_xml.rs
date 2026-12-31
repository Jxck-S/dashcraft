//! `Xml.Document` and `Xml.Tables` on arbitrary bytes, under tight limits (`pbi_m::Engine`).
//!
//! Input: the XML document's bytes, passed to both functions as a binary value (a base-64
//! `#binary` literal, so the encoding is sniffed from a byte order mark and invalid UTF-8 is
//! reported, not assumed away).
//!
//! Invariants: never panics (on the evaluator thread either — the fuzzer's panic hook aborts on
//! any thread); never reports an internal error; no file, network or blob access
//! (`NoBlobResolver`).
#![no_main]

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use chrono::DateTime;
use indexmap::IndexMap;
use libfuzzer_sys::fuzz_target;
use pbi_m::{Engine, EvalOptions, FixedClock, Limits, MError, NoBlobResolver};

const MAX_INPUT: usize = 16 * 1024;

fn engine() -> Engine {
    let now = DateTime::from_timestamp(1_792_540_800, 0).unwrap_or_default();
    Engine::new(EvalOptions {
        resolver: Arc::new(NoBlobResolver),
        clock: Arc::new(FixedClock::utc(now)),
        limits: Limits {
            max_rows: 256,
            max_table_rows: 256,
            max_table_bytes: 64 * 1024,
            max_steps: 20_000,
            max_depth: 64,
            max_binary_bytes: 64 * 1024,
        },
        cancel: Arc::new(AtomicBool::new(false)),
    })
}

fn base64(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk.first().copied().unwrap_or(0),
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = u32::from(b[0]) << 16 | u32::from(b[1]) << 8 | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[(n >> (18 - 6 * i) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

fuzz_target!(|data: &[u8]| {
    let data = &data[..data.len().min(MAX_INPUT)];
    let bytes = base64(data);
    let shared = IndexMap::new();
    for function in ["Xml.Document", "Xml.Tables"] {
        let src = format!("{function}(#binary(\"{bytes}\"))");
        // Evaluates and resolves the whole value (nested tables too), then converts to Arrow.
        if let Err(MError::Internal(message)) =
            engine().evaluate_partition_to_arrow(&src, &shared, &[])
        {
            panic!("internal error: {message}\ninput: {data:?}");
        }
    }
});
