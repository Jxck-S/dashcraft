// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! The XPress9 encoder: round trips through the decoder across parameter sets, sizes,
//! sessions and primed history, argument checks, a bounded fuzz smoke test and an ignored
//! throughput report.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod xpress9_common;

use std::time::{Duration, Instant};

use pbi_vertipaq::xpress9::{
    CompressionMode, DEFAULT_SESSION_SEED, EncoderParams, FramingPlan, Limits, Xpress9Decoder,
    Xpress9Encoder, Xpress9Error, compress, compress_datamodel, decompress_block,
    decompress_datamodel, fuzz_compress,
};
use xpress9_common::{SplitMix, blocks, generate};

fn round_trip(input: &[u8], params: &EncoderParams) -> Vec<u8> {
    let c = compress(input, params).unwrap_or_else(|e| panic!("{params:?}: {e}"));
    let d = decompress_block(&c, input.len(), &Limits::default())
        .unwrap_or_else(|e| panic!("{params:?}: {e}"));
    assert!(d == input, "{params:?}: {} bytes differ", input.len());
    c
}

fn window(log2: u32) -> EncoderParams {
    EncoderParams {
        window_size_log2: log2,
        ..EncoderParams::default()
    }
}

#[test]
fn round_trips_boundary_sizes() {
    for size in [
        0usize, 1, 2, 3, 4, 5, 7, 8, 255, 256, 4096, 65535, 65536, 65537, 131_071, 131_073,
    ] {
        for gen_name in ["mixed", "random", "zeros", "text"] {
            let input = generate(gen_name, size, size as u64);
            for params in [window(16), EncoderParams::power_bi_desktop()] {
                let c = round_trip(&input, &params);
                assert_eq!(c.is_empty(), input.is_empty());
            }
        }
    }
}

#[test]
fn round_trips_many_parameter_sets() {
    let inputs = [
        generate("mixed", 150_000, 101),
        generate("text", 50_000, 102),
        generate("random", 5_000, 103),
        generate("struct", 70_000, 104),
        Vec::new(),
        vec![7u8; 1],
    ];
    let mut n = 0;
    for mtf in [0u32, 2, 4] {
        for ptr_min in [3u32, 4] {
            for mtf_min in [2u32, 3] {
                for (depth, opt) in [(0u32, 0u32), (1, 0), (3, 1), (9, 0), (12, 1)] {
                    for (window, sse2) in [(16u32, false), (18, true)] {
                        let params = EncoderParams {
                            max_stream_length: 0,
                            mtf_entry_count: mtf,
                            lookup_depth: depth,
                            window_size_log2: window,
                            optimization_level: opt,
                            ptr_min_match_length: ptr_min,
                            mtf_min_match_length: mtf_min,
                            sse2_hash_insert: sse2,
                        };
                        round_trip(&inputs[n % inputs.len()], &params);
                        n += 1;
                    }
                }
            }
        }
    }
    assert_eq!(n, 120);
}

#[test]
fn mtf_matches_stop_at_the_end_of_the_data() {
    // a match that runs to the end of the loaded data leaves the next pass starting within
    // the last bytes, where the MTF minimum-length test must not read past the data
    for (size, log2) in [(65_537usize, 16u32), (131_073, 16), (131_073, 17)] {
        round_trip(&vec![0u8; size], &window(log2));
    }
    for mtf_min in [2u32, 3] {
        let params = EncoderParams {
            mtf_min_match_length: mtf_min,
            ..window(16)
        };
        let mut enc = Xpress9Encoder::new(16).unwrap();
        enc.start_session(&params, 1).unwrap();
        let mut packed = enc.compress(&[0u8; 1000], false).unwrap();
        for _ in 0..3 {
            packed.extend(enc.compress(&[0u8], false).unwrap());
        }
        packed.extend(enc.compress(&[], true).unwrap());
        let out = decompress_block(&packed, 1003, &Limits::default()).unwrap();
        assert_eq!(out, vec![0u8; 1003], "mtf_min {mtf_min}");
    }
}

#[test]
fn max_stream_length_shrinks_the_window() {
    for size in [1usize, 100, 511, 513, 3000, 70_000] {
        let input = generate("mixed", size, 40 + size as u64);
        let params = EncoderParams {
            max_stream_length: size as u32,
            ..EncoderParams::default()
        };
        round_trip(&input, &params);
    }
}

#[test]
fn desktop_preset_round_trips_with_and_without_sse2_insertion() {
    let desktop = EncoderParams::power_bi_desktop();
    assert!(desktop.sse2_hash_insert);
    let plain = EncoderParams {
        sse2_hash_insert: false,
        ..desktop
    };
    for input in [
        generate("mixed", 400_000, 301),
        generate("struct", 300_000, 302),
        generate("text", 33, 303),
    ] {
        // the SSE2 hash changes the match search, never the format
        round_trip(&input, &desktop);
        round_trip(&input, &plain);
    }
}

#[test]
fn large_inputs_split_into_numbered_blocks() {
    // blocks end when the intermediate buffer fills, which incompressible data does first
    let input = generate("random", 300_000, 16);
    let c = round_trip(&input, &window(16));
    let blocks = blocks(&c, 0);
    assert!(blocks.len() > 1, "{} blocks", blocks.len());
    assert_eq!(
        blocks.iter().map(|b| b.block_index).collect::<Vec<_>>(),
        (0..blocks.len() as u32).collect::<Vec<_>>()
    );
    assert_eq!(
        blocks.iter().map(|b| u64::from(b.orig_size)).sum::<u64>(),
        input.len() as u64
    );
    assert!(
        blocks
            .iter()
            .all(|b| b.session_signature == blocks[0].session_signature)
    );
}

#[test]
fn streaming_sessions_carry_history_across_calls() {
    let input = generate("random", 300_000, 7);
    let params = window(17);
    let mut enc = Xpress9Encoder::new(17).unwrap();
    enc.start_session(&params, 42).unwrap();
    let mut all = Vec::new();
    // unflushed calls may leave data buffered; the final flush emits the rest
    for c in input.chunks(33_333) {
        all.extend(enc.compress(c, false).unwrap());
    }
    all.extend(enc.compress(&[], true).unwrap());
    assert_eq!(
        decompress_block(&all, input.len(), &Limits::default()).unwrap(),
        input
    );

    // a block out of order is rejected
    let first_len = blocks(&all, 0)[0].len;
    assert!(first_len < all.len());
    let err = decompress_block(&all[first_len..], input.len(), &Limits::default()).unwrap_err();
    assert!(
        matches!(err.innermost(), Xpress9Error::BlockSequence { .. }),
        "{err}"
    );
}

#[test]
fn flushed_calls_decode_chunk_by_chunk_in_one_decoder_session() {
    let input = generate("text", 200_000, 8);
    let mut enc = Xpress9Encoder::new(16).unwrap();
    enc.start_session(&window(16), 9).unwrap();
    let mut dec = Xpress9Decoder::new(Limits::default());
    let mut out = Vec::new();
    for c in input.chunks(40_000) {
        let packed = enc.compress(c, true).unwrap();
        out.extend_from_slice(dec.decompress_chunk(&packed, c.len()).unwrap());
    }
    assert_eq!(out, input);
}

#[test]
fn session_seed_sets_the_signature() {
    let input = generate("text", 1_000, 11);
    let mut enc = Xpress9Encoder::new(16).unwrap();
    enc.start_session(&window(16), DEFAULT_SESSION_SEED)
        .unwrap();
    let a = enc.compress(&input, true).unwrap();
    assert_eq!(a, compress(&input, &window(16)).unwrap());
    enc.start_session(&window(16), 99).unwrap();
    let b = enc.compress(&input, true).unwrap();
    assert_ne!(a[20..24], b[20..24]);
    assert_eq!(a[..20], b[..20]);
    assert_eq!(a[32..], b[32..]);
    assert_eq!(
        decompress_block(&b, input.len(), &Limits::default()).unwrap(),
        input
    );
}

#[test]
fn encoder_is_deterministic() {
    let input = generate("mixed", 200_000, 12);
    let params = EncoderParams::power_bi_desktop();
    assert_eq!(
        compress(&input, &params).unwrap(),
        compress(&input, &params).unwrap()
    );
    // a reused encoder gives the same bytes as a fresh one
    let mut enc = Xpress9Encoder::new(22).unwrap();
    for _ in 0..2 {
        enc.start_session(&params, DEFAULT_SESSION_SEED).unwrap();
        assert_eq!(
            enc.compress(&input, true).unwrap(),
            compress(&input, &params).unwrap()
        );
    }
}

#[test]
fn invalid_arguments_are_errors() {
    for log2 in [0, 15, 23, 64] {
        assert!(matches!(
            Xpress9Encoder::new(log2),
            Err(Xpress9Error::InvalidArgument(_))
        ));
    }
    let mut enc = Xpress9Encoder::new(16).unwrap();
    assert!(enc.compress(b"x", true).is_err(), "no session");
    assert!(enc.prime(b"x").is_err(), "no session");
    assert!(
        enc.start_session(&EncoderParams::default(), 0).is_err(),
        "window above the encoder maximum"
    );
    let base = window(16);
    for bad in [
        EncoderParams {
            mtf_entry_count: 3,
            ..base
        },
        EncoderParams {
            lookup_depth: 10,
            ..base
        },
        EncoderParams {
            window_size_log2: 15,
            ..base
        },
        EncoderParams {
            optimization_level: 2,
            ..base
        },
        EncoderParams {
            ptr_min_match_length: 2,
            ..base
        },
        EncoderParams {
            ptr_min_match_length: 5,
            mtf_min_match_length: 2,
            ..base
        },
        EncoderParams {
            mtf_min_match_length: 1,
            ..base
        },
        EncoderParams {
            ptr_min_match_length: 3,
            mtf_min_match_length: 4,
            ..base
        },
    ] {
        assert!(
            matches!(
                enc.start_session(&bad, 0),
                Err(Xpress9Error::InvalidArgument(_))
            ),
            "{bad:?}"
        );
        assert!(compress(b"abc", &bad).is_err(), "{bad:?}");
    }
    enc.start_session(&base, 0).unwrap();
    assert!(
        enc.compress(&[], false).is_err(),
        "empty input needs a flush"
    );
    // lazy evaluation lifts the depth cap
    let deep = EncoderParams {
        lookup_depth: 20,
        optimization_level: 1,
        ..base
    };
    round_trip(&generate("text", 30_000, 13), &deep);
}

#[test]
fn prime_must_follow_start_session() {
    let params = EncoderParams::power_bi_desktop();
    let mut enc = Xpress9Encoder::new(22).unwrap();
    assert!(enc.prime(b"history").is_err(), "no session yet");
    enc.start_session(&params, 1).unwrap();
    enc.compress(b"some input", false).unwrap();
    assert!(enc.prime(b"history").is_err(), "data already attached");
    enc.start_session(&params, 1).unwrap();
    enc.prime(b"history").unwrap();
    assert!(enc.prime(b"history").is_err(), "primed twice");
}

/// A primed session's blocks refer back into the history, so they decode after a decoder
/// session that produced the history (what `compress_datamodel` relies on).
#[test]
fn primed_sessions_reach_back_into_the_history() {
    let history = generate("random", 50_000, 14);
    let next = history[10_000..40_000].to_vec();
    let params = window(17);
    let mut enc = Xpress9Encoder::new(17).unwrap();
    enc.start_session(&params, 5).unwrap();
    let first = enc.compress(&history, true).unwrap();

    enc.start_session(&params, 5).unwrap();
    enc.prime(&history).unwrap();
    let mut second = enc.compress(&next, true).unwrap();
    assert!(
        second.len() < 1_000,
        "one long match: {} bytes",
        second.len()
    );
    // continue the first session's block numbering (and re-checksum the header)
    let first_blocks = blocks(&first, 0).len() as u32;
    for (i, b) in blocks(&second, 0).into_iter().enumerate() {
        let index = first_blocks + i as u32;
        second[b.offset + 24..b.offset + 28].copy_from_slice(&index.to_le_bytes());
        let crc = crc32c(&second[b.offset..b.offset + 28]);
        second[b.offset + 28..b.offset + 32].copy_from_slice(&crc.to_le_bytes());
    }
    let mut dec = Xpress9Decoder::new(Limits::default());
    assert_eq!(
        dec.decompress_chunk(&first, history.len()).unwrap(),
        &history[..]
    );
    assert_eq!(
        dec.decompress_chunk(&second, next.len()).unwrap(),
        &next[..]
    );

    // without the history the primed blocks are useless (and never decode silently wrong)
    let mut primed_only = Xpress9Encoder::new(17).unwrap();
    primed_only.start_session(&params, 5).unwrap();
    primed_only.prime(&history).unwrap();
    let alone = primed_only.compress(&next, true).unwrap();
    if let Ok(out) = decompress_block(&alone, next.len(), &Limits::default()) {
        assert_ne!(out, next);
    }
}

/// CRC-32C (Castagnoli), the XPress9 header checksum.
fn crc32c(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0x82F6_3B78
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// Random inputs and random (also invalid) parameters and call sequences: the encoder either
/// reports an error or produces a stream the decoder expands back to the input; it never
/// panics. Also runs [`fuzz_compress`], the entry point of the `xpress9_encode` fuzz target.
#[test]
fn fuzz_smoke() {
    let start = Instant::now();
    let mut rng = SplitMix(0x005e_ed0f_c0de);
    let gens = ["mixed", "random", "zeros", "text", "struct"];
    for i in 0..400u64 {
        let size = match i % 8 {
            0 => rng.below(8) as usize,
            7 => 60_000 + rng.below(20_000) as usize,
            _ => rng.below(4_000) as usize,
        };
        let input = generate(gens[rng.below(5) as usize], size, i);
        let mut data = rng.next_u64().to_le_bytes()[..4].to_vec();
        data.extend_from_slice(&input);
        fuzz_compress(&data).unwrap_or_else(|e| panic!("input {i}: {e}"));
    }

    for i in 0..300u64 {
        let input = generate(gens[rng.below(5) as usize], rng.below(20_000) as usize, i);
        let max_window = 14 + rng.below(5) as u32;
        let Ok(mut enc) = Xpress9Encoder::new(max_window) else {
            assert!(!(16..=22).contains(&max_window));
            continue;
        };
        let params = EncoderParams {
            max_stream_length: [0, 1, 600, 100_000, u32::MAX][rng.below(5) as usize],
            mtf_entry_count: rng.below(6) as u32,
            lookup_depth: rng.below(14) as u32,
            window_size_log2: 15 + rng.below(5) as u32,
            optimization_level: rng.below(3) as u32,
            ptr_min_match_length: 2 + rng.below(4) as u32,
            mtf_min_match_length: 1 + rng.below(4) as u32,
            sse2_hash_insert: rng.below(2) == 1,
        };
        if enc.start_session(&params, rng.next_u64()).is_err() {
            continue;
        }
        let mut out = Vec::new();
        let mut ok = true;
        let mut rest = &input[..];
        while !rest.is_empty() {
            let take = (1 + rng.below(8_000) as usize).min(rest.len());
            let (piece, tail) = rest.split_at(take);
            rest = tail;
            match enc.compress(piece, rng.below(2) == 1) {
                Ok(bytes) => out.extend(bytes),
                Err(_) => {
                    ok = false;
                    break;
                }
            }
        }
        if ok && let Ok(bytes) = enc.compress(&[], true) {
            out.extend(bytes);
            let decoded = decompress_block(&out, input.len(), &Limits::SMALL)
                .unwrap_or_else(|e| panic!("case {i} {params:?}: {e}"));
            assert!(decoded == input, "case {i} {params:?}");
        }
    }
    let took = start.elapsed();
    eprintln!("fuzz smoke: {took:.2?}");
    assert!(
        took < Duration::from_secs(120),
        "fuzz smoke took {took:.2?}"
    );
}

/// Throughput report:
/// `cargo test --release -p pbi-vertipaq --test xpress9_encoder -- --ignored --nocapture`.
#[test]
#[ignore = "throughput report; run in release"]
fn throughput() {
    let mb = |bytes: usize, d: Duration| bytes as f64 / 1e6 / d.as_secs_f64();
    for (name, input) in [
        ("struct 8 MiB", generate("struct", 8 << 20, 1)),
        ("mixed 8 MiB", generate("mixed", 8 << 20, 2)),
        ("text 8 MiB", generate("text", 8 << 20, 3)),
    ] {
        for (label, params) in [
            ("default (depth 9)", EncoderParams::default()),
            ("Desktop preset", EncoderParams::power_bi_desktop()),
        ] {
            let t = Instant::now();
            let c = compress(&input, &params).unwrap();
            let enc = t.elapsed();
            let t = Instant::now();
            let d = decompress_block(&c, input.len(), &Limits::default()).unwrap();
            let dec = t.elapsed();
            assert!(d == input);
            eprintln!(
                "{name}, {label}: ratio {:.3}, encode {:.1} MB/s, decode {:.1} MB/s",
                c.len() as f64 / input.len() as f64,
                mb(input.len(), enc),
                mb(input.len(), dec)
            );
        }
        for (mode, threads) in [
            (CompressionMode::Exact, 1),
            (CompressionMode::Balanced, 1),
            (CompressionMode::Balanced, 0),
            (CompressionMode::Fast, 1),
            (CompressionMode::Fast, 0),
        ] {
            let plan = FramingPlan::new().with_mode(mode).with_threads(threads);
            let t = Instant::now();
            let part = compress_datamodel(&input, &plan).unwrap();
            let enc = t.elapsed();
            assert!(decompress_datamodel(&part, &Limits::default()).unwrap() == input);
            eprintln!(
                "{name}, compress_datamodel {mode:?} threads {threads}: ratio {:.3}, {:.1} MB/s",
                part.len() as f64 / input.len() as f64,
                mb(input.len(), enc)
            );
        }
    }
}
