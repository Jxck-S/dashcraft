// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! `compress_datamodel`: the single-threaded `DataModel` framing writer, read back by the
//! decoder.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod xpress9_common;

use std::io::Read;

use pbi_vertipaq::xpress9::{
    CompressionMode, DEFAULT_CHUNK_SIZE, DataModelDecoder, DataModelFormat, EncoderParams,
    FramingPlan, Limits, MAX_CHUNK_SIZE, SINGLE_THREADED_SIGNATURE, XPRESS9_SIGNATURE_LEN,
    Xpress9Error, compress_datamodel, decompress_datamodel, detect_format,
};
use xpress9_common::{
    assert_one_session, banner, chunks, generate, manifest, mask_signatures, read_vector,
};

fn check_round_trip(part: &[u8], input: &[u8]) {
    assert!(decompress_datamodel(part, &Limits::default()).unwrap() == input);
}

/// The Desktop preset at a 256 KiB window, so the multi-threaded tests stay small.
fn small_window() -> EncoderParams {
    EncoderParams {
        window_size_log2: 18,
        ..EncoderParams::power_bi_desktop()
    }
}

#[test]
fn default_plan_is_the_desktop_preset() {
    let plan = FramingPlan::default();
    assert_eq!(plan, FramingPlan::new());
    assert_eq!(plan.params, EncoderParams::power_bi_desktop());
    assert_eq!(plan.chunk_size, DEFAULT_CHUNK_SIZE);
    assert_eq!(plan.mode, CompressionMode::Fast);
    assert_eq!(plan.threads, 0);
}

#[test]
fn small_inputs_round_trip() {
    for input in [
        Vec::new(),
        vec![42u8],
        generate("text", 1000, 7),
        generate("mixed", 150_000, 8),
    ] {
        let part = compress_datamodel(&input, &FramingPlan::new()).unwrap();
        assert_eq!(
            part[..XPRESS9_SIGNATURE_LEN],
            banner(SINGLE_THREADED_SIGNATURE)[..]
        );
        assert_eq!(
            detect_format(&part),
            Some(DataModelFormat::Xpress9SingleThreaded)
        );
        if input.is_empty() {
            assert_eq!(part.len(), XPRESS9_SIGNATURE_LEN);
            continue;
        }
        assert_eq!(
            chunks(&part).len(),
            input.len().div_ceil(DEFAULT_CHUNK_SIZE)
        );
        check_round_trip(&part, &input);
        let mut streamed = Vec::new();
        DataModelDecoder::new(part.as_slice(), Limits::default())
            .unwrap()
            .read_to_end(&mut streamed)
            .unwrap();
        assert!(streamed == input);
        // deterministic for a given input
        assert!(compress_datamodel(&input, &FramingPlan::new()).unwrap() == part);
    }
}

#[test]
fn exact_chunks_share_one_session() {
    let input = generate("mixed", 300_000, 11);
    let plan = FramingPlan::new()
        .with_chunk_size(64 << 10)
        .with_mode(CompressionMode::Exact);
    let part = compress_datamodel(&input, &plan).unwrap();
    let sizes: Vec<u32> = chunks(&part).iter().map(|c| c.uncompressed_size).collect();
    assert_eq!(sizes, [65536, 65536, 65536, 65536, 300_000 - 4 * 65536]);
    assert_one_session(&part);
    check_round_trip(&part, &input);
}

#[test]
fn bad_plans_are_errors() {
    let input = [1u8, 2, 3];
    for chunk_size in [0, MAX_CHUNK_SIZE + 1] {
        let plan = FramingPlan::new().with_chunk_size(chunk_size);
        assert!(matches!(
            compress_datamodel(&input, &plan),
            Err(Xpress9Error::InvalidArgument(_))
        ));
    }
    for mode in [
        CompressionMode::Exact,
        CompressionMode::Balanced,
        CompressionMode::Fast,
    ] {
        let plan = FramingPlan::new()
            .with_params(EncoderParams {
                window_size_log2: 30,
                ..EncoderParams::power_bi_desktop()
            })
            .with_mode(mode);
        assert!(matches!(
            compress_datamodel(&input, &plan),
            Err(Xpress9Error::InvalidArgument(_))
        ));
    }
}

/// The exact mode is the C encoder's stream: the `dm_single` vector (one session across
/// chunks) comes back byte for byte apart from the session signatures and header checksums.
#[test]
fn exact_mode_matches_the_c_encoder() {
    let v = manifest()
        .into_iter()
        .find(|v| v.kind == "dm_single")
        .unwrap();
    let input = generate(&v.gen_name, v.size, v.seed);
    let plan = FramingPlan::new()
        .with_params(v.params)
        .with_chunk_size(v.chunk)
        .with_mode(CompressionMode::Exact);
    let ours = compress_datamodel(&input, &plan).unwrap();
    let expected = read_vector(&v);
    assert_eq!(ours.len(), expected.len());
    assert!(mask_signatures(&ours) == mask_signatures(&expected));
}

#[test]
fn parallel_modes_do_not_depend_on_the_thread_count() {
    let input = generate("mixed", 700_000, 22);
    for mode in [CompressionMode::Balanced, CompressionMode::Fast] {
        let plan = FramingPlan::new()
            .with_params(small_window())
            .with_chunk_size(64 << 10)
            .with_mode(mode);
        let reference = compress_datamodel(&input, &plan.with_threads(1)).unwrap();
        for threads in [0, 2, 3, 8, 64] {
            let part = compress_datamodel(&input, &plan.with_threads(threads)).unwrap();
            assert!(part == reference, "{mode:?} with {threads} threads");
        }
        assert_eq!(chunks(&reference).len(), 11);
        assert_one_session(&reference);
        check_round_trip(&reference, &input);
    }
}

#[test]
fn modes_agree_on_a_single_chunk() {
    // one chunk, no history: the balanced mode runs the very encoder of the exact mode
    let input = generate("struct", 300_000, 23);
    let exact = compress_datamodel(
        &input,
        &FramingPlan::new().with_mode(CompressionMode::Exact),
    )
    .unwrap();
    let balanced = compress_datamodel(
        &input,
        &FramingPlan::new().with_mode(CompressionMode::Balanced),
    )
    .unwrap();
    assert!(balanced == exact);
    // the fast mode searches less deeply: a different, valid stream
    let fast = compress_datamodel(&input, &FramingPlan::new()).unwrap();
    assert!(fast != exact);
    check_round_trip(&fast, &input);
}

#[test]
fn chunks_reach_back_into_earlier_chunks() {
    // four copies of 64 KiB of noise: every chunk after the first is one long match into the
    // chunk before it, reachable only through the session history (exact) or the primed
    // history (balanced)
    let noise = generate("random", 64 << 10, 24);
    let input = noise.repeat(4);
    for mode in [CompressionMode::Exact, CompressionMode::Balanced] {
        let plan = FramingPlan::new()
            .with_params(small_window())
            .with_chunk_size(64 << 10)
            .with_mode(mode);
        let part = compress_datamodel(&input, &plan).unwrap();
        assert!(
            part.len() < noise.len() + noise.len() / 8,
            "{mode:?}: {} bytes",
            part.len()
        );
        assert_one_session(&part);
        check_round_trip(&part, &input);
    }
}

#[test]
fn fast_mode_round_trips_odd_shapes() {
    let inputs = [
        vec![9u8],
        generate("text", 5, 31),
        generate("mixed", (64 << 10) + 1, 32),
        generate("zeros", 300_000, 33),
        generate("random", 200_000, 34),
    ];
    for input in &inputs {
        for (chunk, window) in [(64 << 10, 16), (100_000, 18), (DEFAULT_CHUNK_SIZE, 22)] {
            let plan = FramingPlan::new()
                .with_params(EncoderParams {
                    window_size_log2: window,
                    ..EncoderParams::power_bi_desktop()
                })
                .with_chunk_size(chunk);
            let part = compress_datamodel(input, &plan).unwrap();
            assert_eq!(chunks(&part).len(), input.len().div_ceil(chunk));
            assert_one_session(&part);
            check_round_trip(&part, input);
        }
    }
}

/// The decoder checks the sizes the chunk headers declare against its limit before decoding,
/// so a small stream claiming a huge backup fails at once.
#[test]
fn declared_sizes_are_checked_against_the_limit() {
    let input = vec![0u8; 1 << 20];
    let part = compress_datamodel(&input, &FramingPlan::new()).unwrap();
    assert!(part.len() < 4096, "zeros compress well: {}", part.len());
    let exact = Limits::default().with_max_output_bytes(1 << 20);
    assert!(decompress_datamodel(&part, &exact).unwrap() == input);
    let short = Limits::default().with_max_output_bytes((1 << 20) - 1);
    assert!(
        matches!(
            decompress_datamodel(&part, &short).unwrap_err().innermost(),
            Xpress9Error::LimitExceeded { .. }
        ),
        "one byte over the limit"
    );
    let mut lying = part.clone();
    let at = XPRESS9_SIGNATURE_LEN;
    lying[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(
        decompress_datamodel(&lying, &Limits::default())
            .unwrap_err()
            .innermost(),
        Xpress9Error::LimitExceeded { .. }
    ));
}

/// Desktop refuses a single-threaded stream whose chunks hold more than 2 MiB, so the writer
/// refuses such plans.
#[test]
fn chunks_never_exceed_two_mebibytes() {
    let input = generate("text", (MAX_CHUNK_SIZE * 2) + 10, 15);
    let part =
        compress_datamodel(&input, &FramingPlan::new().with_chunk_size(MAX_CHUNK_SIZE)).unwrap();
    assert!(
        chunks(&part)
            .iter()
            .all(|c| c.uncompressed_size as usize <= MAX_CHUNK_SIZE)
    );
    check_round_trip(&part, &input);
    assert!(matches!(
        compress_datamodel(
            &input,
            &FramingPlan::new().with_chunk_size(MAX_CHUNK_SIZE + 1)
        ),
        Err(Xpress9Error::InvalidArgument(_))
    ));
}
