// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! Test vectors written by Microsoft's MIT-licensed XPress9 C encoder (see
//! `tests/data/xpress9_vectors/README.md`): the decoder must reproduce every input and the
//! encoder must emit the very same bytes as the C encoder.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod xpress9_common;

use pbi_vertipaq::xpress9::{
    DataModelFormat, Limits, MULTI_THREADED_SIGNATURE, SINGLE_THREADED_SIGNATURE, decompress_block,
    decompress_datamodel, detect_format,
};
use xpress9_common::{
    SplitMix, banner, chunks, encode_like_c_driver, input_of, manifest, read_vector, vectors_dir,
};

fn decode(kind: &str, bytes: &[u8], size: usize, limits: &Limits) -> Result<Vec<u8>, String> {
    if kind == "stream" {
        decompress_block(bytes, size, limits)
    } else {
        decompress_datamodel(bytes, limits)
    }
    .map_err(|e| e.to_string())
}

#[test]
fn manifest_lists_every_vector() {
    let m = manifest();
    assert_eq!(m.len(), 30);
    for v in &m {
        assert!(
            vectors_dir().join(format!("{}.x9", v.name)).exists(),
            "{} missing",
            v.name
        );
    }
    let files = std::fs::read_dir(vectors_dir())
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .path()
                .extension()
                .is_some_and(|x| x == "x9")
        })
        .count();
    assert_eq!(files, m.len(), "every .x9 file is in the manifest");
}

#[test]
fn decoder_reproduces_every_vector() {
    for v in manifest() {
        let input = input_of(&v);
        let compressed = read_vector(&v);
        let out = decode(&v.kind, &compressed, v.size, &Limits::default())
            .unwrap_or_else(|e| panic!("{}: {e}", v.name));
        assert!(out == input, "{}: decoded bytes differ", v.name);
    }
}

#[test]
fn encoder_matches_the_c_encoder_byte_for_byte() {
    for v in manifest() {
        let input = input_of(&v);
        let expected = read_vector(&v);
        let actual = encode_like_c_driver(&v, &input);
        if actual != expected {
            let first = actual.iter().zip(&expected).position(|(a, b)| a != b);
            panic!(
                "{}: encoder output differs from the C encoder (len {} vs {}, first difference at {first:?})",
                v.name,
                actual.len(),
                expected.len(),
            );
        }
    }
}

#[test]
fn datamodel_vectors_have_desktop_framing() {
    for v in manifest().iter().filter(|v| v.kind.starts_with("dm_")) {
        let part = read_vector(v);
        let chunks = chunks(&part);
        assert_eq!(chunks.len(), v.size.div_ceil(v.chunk), "{}", v.name);
        assert_eq!(
            chunks
                .iter()
                .map(|c| u64::from(c.uncompressed_size))
                .sum::<u64>(),
            v.size as u64
        );
        assert!(chunks.iter().all(|c| !c.blocks.is_empty()));
        let blocks: Vec<_> = chunks.iter().flat_map(|c| c.blocks.iter()).collect();
        if v.kind == "dm_single" {
            assert_eq!(part[..102], banner(SINGLE_THREADED_SIGNATURE)[..]);
            assert_eq!(
                detect_format(&part),
                Some(DataModelFormat::Xpress9SingleThreaded)
            );
            // one session: block indices keep counting across chunks
            let indices: Vec<u32> = blocks.iter().map(|b| b.block_index).collect();
            assert_eq!(indices, (0..indices.len() as u32).collect::<Vec<_>>());
        } else {
            assert_eq!(part[..102], banner(MULTI_THREADED_SIGNATURE)[..]);
            assert_eq!(
                detect_format(&part),
                Some(DataModelFormat::Xpress9MultiThreaded)
            );
            let [pt, _, mt, _] = v.groups;
            let sessions = blocks.iter().filter(|b| b.block_index == 0).count();
            assert_eq!(sessions as u64, pt + mt);
        }
        // the output limit is enforced
        let limits = Limits::default().with_max_output_bytes(v.size as u64 - 1);
        assert!(decompress_datamodel(&part, &limits).is_err(), "{}", v.name);
    }
}

/// Truncated and corrupted vectors give `Err` (or, for a harmless flip, some output), never a
/// panic, a hang or an unbounded allocation.
#[test]
fn corrupted_and_truncated_vectors_never_panic() {
    let m = manifest();
    let pick = [
        "one_byte",
        "text_100",
        "mixed_w16_65537",
        "p_mtf0_ptr3_d0",
        "p_mtf2_ptr3_mtf3_d2",
        "p_lazy_ptr3_d4",
        "random_16k",
        "chunked_w16_session",
        "dm_single",
        "dm_multi",
    ];
    let mut rng = SplitMix(0xfeed);
    for name in pick {
        let v = m.iter().find(|v| v.name == name).expect("vector");
        let data = read_vector(v);
        let run = |bytes: &[u8]| {
            if let Ok(out) = decode(&v.kind, bytes, v.size, &Limits::SMALL) {
                assert!(out.len() <= Limits::SMALL.max_output_bytes as usize);
            }
            let _ = detect_format(bytes);
        };
        let step = (data.len() / 100).max(1);
        for len in (0..data.len()).step_by(step) {
            run(&data[..len]);
        }
        // single bit flips, biased towards the header and the Huffman tables
        for i in 0..100 {
            let mut d = data.clone();
            let span = if i % 2 == 0 {
                d.len().min(400)
            } else {
                d.len()
            };
            let pos = rng.below(span as u64) as usize;
            d[pos] ^= 1 << rng.below(8);
            run(&d);
        }
        // random byte overwrites
        for _ in 0..50 {
            let mut d = data.clone();
            for _ in 0..3 {
                let pos = rng.below(d.len() as u64) as usize;
                d[pos] = rng.next_u64() as u8;
            }
            run(&d);
        }
    }
}
