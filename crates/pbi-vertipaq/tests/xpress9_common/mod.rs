// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! Shared helpers of the XPress9 encoder tests: the deterministic input generators of the C
//! driver that produced `tests/data/xpress9_vectors/` (see the README there), the vector
//! manifest, and a walker over `DataModel` chunks and blocks.
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use std::path::PathBuf;

use pbi_vertipaq::xpress9::{
    DEFAULT_SESSION_SEED, DataModelFormat, EncoderParams, MULTI_THREADED_SIGNATURE,
    SINGLE_THREADED_SIGNATURE, XPRESS9_SIGNATURE_LEN, Xpress9Encoder, detect_format,
};

/// splitmix64, as in the C driver.
#[derive(Debug)]
pub struct SplitMix(pub u64);

impl SplitMix {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, n: u64) -> u64 {
        if n == 0 { 0 } else { self.next_u64() % n }
    }
}

const WORDS: [&str; 12] = [
    "alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta", "iota", "kappa",
    "lambda", "mu",
];

fn put(b: &mut Vec<u8>, cap: usize, v: u8) {
    if b.len() < cap {
        b.push(v);
    }
}

fn gen_text(rng: &mut SplitMix, b: &mut Vec<u8>, size: usize, cap: usize) {
    while b.len() < size {
        let w = WORDS[(rng.next_u64() % 12) as usize];
        for &c in w.as_bytes() {
            if b.len() >= size {
                break;
            }
            put(b, cap, c);
        }
        let sep = if rng.next_u64().is_multiple_of(8) {
            b'\n'
        } else {
            b' '
        };
        put(b, cap, sep);
    }
}

/// Regenerates a test input with the C driver's algorithm. Generators: `zeros`, `random`,
/// `text`, `struct`, `mixed`.
pub fn generate(gen_name: &str, size: usize, seed: u64) -> Vec<u8> {
    let mut rng = SplitMix(seed);
    let mut b: Vec<u8> = Vec::with_capacity(size);
    match gen_name {
        "zeros" => b.resize(size, 0),
        "random" => {
            while b.len() < size {
                let v = (rng.next_u64() >> 56) as u8;
                put(&mut b, size, v);
            }
        }
        "text" => gen_text(&mut rng, &mut b, size, size),
        "struct" => {
            let mut id: u32 = 0;
            while b.len() < size {
                let cat = (rng.next_u64() % 2) as u8;
                let amount = (rng.next_u64() % 16) as u32;
                let mut rec = [0u8; 16];
                rec[..4].copy_from_slice(&id.to_le_bytes());
                rec[4] = cat;
                rec[8..12].copy_from_slice(&amount.to_le_bytes());
                for v in rec {
                    put(&mut b, size, v);
                }
                id = (id + 1) & 255;
            }
        }
        "mixed" => {
            let mut last_off: u64 = 1;
            while b.len() < size {
                match rng.next_u64() % 4 {
                    0 => {
                        let n = 1 + rng.next_u64() % 64;
                        for _ in 0..n {
                            let v = (rng.next_u64() >> 56) as u8;
                            put(&mut b, size, v);
                        }
                    }
                    1 => {
                        let lim = (b.len() + 16 + (rng.next_u64() % 497) as usize).min(size);
                        gen_text(&mut rng, &mut b, lim, size);
                    }
                    2 => {
                        if b.is_empty() {
                            continue;
                        }
                        let mut off = if !rng.next_u64().is_multiple_of(2) {
                            last_off
                        } else {
                            1 + rng.next_u64() % (b.len().min(70000) as u64)
                        };
                        if off > b.len() as u64 {
                            off = b.len() as u64;
                        }
                        last_off = off;
                        let n = 3 + rng.next_u64() % 300;
                        for _ in 0..n {
                            let v = b[b.len() - off as usize];
                            put(&mut b, size, v);
                        }
                    }
                    _ => {
                        let v = (rng.next_u64() >> 56) as u8;
                        let n = 1 + rng.next_u64() % 2000;
                        for _ in 0..n {
                            put(&mut b, size, v);
                        }
                    }
                }
            }
        }
        other => panic!("unknown generator {other}"),
    }
    b
}

/// One line of `tests/data/xpress9_vectors/manifest.txt`.
#[derive(Debug, Clone)]
pub struct Vector {
    pub name: String,
    /// `stream`, `dm_single` or `dm_multi`.
    pub kind: String,
    pub gen_name: String,
    pub size: usize,
    pub seed: u64,
    /// The `max_window_size_log2` the encoder was created with.
    pub max_window: u32,
    pub params: EncoderParams,
    /// Uncompressed bytes per `compress` call (0: one call).
    pub chunk: usize,
    /// Multi-threaded layout: prefix threads, prefix chunks per thread, main threads, main
    /// chunks per thread.
    pub groups: [u64; 4],
}

pub fn vectors_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/xpress9_vectors")
}

pub fn manifest() -> Vec<Vector> {
    let text = std::fs::read_to_string(vectors_dir().join("manifest.txt")).expect("manifest");
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            assert_eq!(f.len(), 18, "manifest line {l:?}");
            let n = |i: usize| -> u64 { f[i].parse().expect("number") };
            Vector {
                name: f[0].to_string(),
                kind: f[1].to_string(),
                gen_name: f[2].to_string(),
                size: n(3) as usize,
                seed: n(4),
                max_window: n(5) as u32,
                params: EncoderParams {
                    window_size_log2: n(6) as u32,
                    mtf_entry_count: n(7) as u32,
                    lookup_depth: n(8) as u32,
                    optimization_level: n(9) as u32,
                    ptr_min_match_length: n(10) as u32,
                    mtf_min_match_length: n(11) as u32,
                    max_stream_length: n(12) as u32,
                    // the C driver ran without `Xpress9Flag_UseSSE2`
                    sse2_hash_insert: false,
                },
                chunk: n(13) as usize,
                groups: [n(14), n(15), n(16), n(17)],
            }
        })
        .collect()
}

pub fn read_vector(v: &Vector) -> Vec<u8> {
    std::fs::read(vectors_dir().join(format!("{}.x9", v.name))).expect("vector file")
}

pub fn input_of(v: &Vector) -> Vec<u8> {
    generate(&v.gen_name, v.size, v.seed)
}

/// A `DataModel` banner: `text` as UTF-16LE, NUL-padded to [`XPRESS9_SIGNATURE_LEN`] bytes.
pub fn banner(text: &str) -> Vec<u8> {
    let mut out: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert!(out.len() < XPRESS9_SIGNATURE_LEN);
    out.resize(XPRESS9_SIGNATURE_LEN, 0);
    out
}

/// Re-creates a vector's compressed bytes with the encoder, the way the C driver did.
pub fn encode_like_c_driver(v: &Vector, input: &[u8]) -> Vec<u8> {
    fn push_chunk(out: &mut Vec<u8>, enc: &mut Xpress9Encoder, c: &[u8]) {
        let body = enc.compress(c, true).expect("compress");
        out.extend((c.len() as u32).to_le_bytes());
        out.extend((body.len() as u32).to_le_bytes());
        out.extend(body);
    }
    let mut enc = Xpress9Encoder::new(v.max_window).expect("encoder");
    let split = |chunk: usize| -> Vec<&[u8]> { input.chunks(chunk.max(1)).collect() };
    match v.kind.as_str() {
        "stream" => {
            enc.start_session(&v.params, DEFAULT_SESSION_SEED)
                .expect("session");
            if v.chunk == 0 {
                enc.compress(input, true).expect("compress")
            } else {
                let mut out = Vec::new();
                for c in split(v.chunk) {
                    out.extend(enc.compress(c, true).expect("compress"));
                }
                out
            }
        }
        "dm_single" => {
            let mut out = banner(SINGLE_THREADED_SIGNATURE);
            enc.start_session(&v.params, DEFAULT_SESSION_SEED)
                .expect("session");
            for c in split(v.chunk) {
                push_chunk(&mut out, &mut enc, c);
            }
            out
        }
        "dm_multi" => {
            let mut out = banner(MULTI_THREADED_SIGNATURE);
            let [pt, pp, mt, mp] = v.groups;
            for x in [mp, pp, pt, mt, v.chunk as u64] {
                out.extend(x.to_le_bytes());
            }
            let mut it = split(v.chunk).into_iter();
            for (threads, per) in [(pt, pp), (mt, mp)] {
                for _ in 0..threads {
                    enc.start_session(&v.params, DEFAULT_SESSION_SEED)
                        .expect("session");
                    for _ in 0..per {
                        push_chunk(&mut out, &mut enc, it.next().expect("chunk"));
                    }
                }
            }
            out
        }
        other => panic!("unknown kind {other}"),
    }
}

/// One XPress9 block header, as found in a stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Block {
    /// Offset of the header in the stream that was walked.
    pub offset: usize,
    /// Header plus payload bytes.
    pub len: usize,
    pub orig_size: u32,
    pub flags: u32,
    pub session_signature: u32,
    pub block_index: u32,
}

/// The blocks of one XPress9 buffer (one or more consecutive blocks).
pub fn blocks(stream: &[u8], base: usize) -> Vec<Block> {
    let word =
        |at: usize, i: usize| u32::from_le_bytes(stream[at + 4 * i..][..4].try_into().unwrap());
    let mut out = Vec::new();
    let mut at = 0;
    while at < stream.len() {
        assert_eq!(word(at, 0), 0x4E86_D72A, "block magic at {}", base + at);
        let len = (word(at, 2) as usize).div_ceil(8);
        assert!(
            len >= 32 && at + len <= stream.len(),
            "block size at {}",
            base + at
        );
        out.push(Block {
            offset: base + at,
            len,
            orig_size: word(at, 1),
            flags: word(at, 3),
            session_signature: word(at, 5),
            block_index: word(at, 6),
        });
        at += len;
    }
    out
}

/// One chunk of a `DataModel` stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    /// Offset of the chunk's 8-byte size header.
    pub offset: usize,
    pub uncompressed_size: u32,
    pub compressed_size: u32,
    pub blocks: Vec<Block>,
}

/// Every chunk of an XPress9 `DataModel` stream (single- or multi-threaded layout).
pub fn chunks(part: &[u8]) -> Vec<Chunk> {
    let mut at = match detect_format(part) {
        Some(DataModelFormat::Xpress9SingleThreaded) => XPRESS9_SIGNATURE_LEN,
        Some(DataModelFormat::Xpress9MultiThreaded) => XPRESS9_SIGNATURE_LEN + 40,
        other => panic!("not an XPress9 DataModel stream: {other:?}"),
    };
    let mut out = Vec::new();
    while at < part.len() {
        let size = |i: usize| u32::from_le_bytes(part[at + i..][..4].try_into().unwrap());
        let (uncompressed_size, compressed_size) = (size(0), size(4));
        let body = &part[at + 8..at + 8 + compressed_size as usize];
        out.push(Chunk {
            offset: at,
            uncompressed_size,
            compressed_size,
            blocks: blocks(body, at + 8),
        });
        at += 8 + compressed_size as usize;
    }
    out
}

/// `part` with the session signature (header word 5) and the header checksum (word 7) of
/// every block zeroed.
pub fn mask_signatures(part: &[u8]) -> Vec<u8> {
    let mut v = part.to_vec();
    for chunk in chunks(part) {
        for b in chunk.blocks {
            v[b.offset + 20..b.offset + 24].fill(0);
            v[b.offset + 28..b.offset + 32].fill(0);
        }
    }
    v
}

/// Asserts the single-session invariants of a single-threaded stream: one session signature
/// and block indices 0, 1, 2, … across chunks.
pub fn assert_one_session(part: &[u8]) {
    assert_eq!(
        detect_format(part),
        Some(DataModelFormat::Xpress9SingleThreaded)
    );
    let blocks: Vec<Block> = chunks(part).into_iter().flat_map(|c| c.blocks).collect();
    let indices: Vec<u32> = blocks.iter().map(|b| b.block_index).collect();
    assert_eq!(indices, (0..indices.len() as u32).collect::<Vec<_>>());
    assert!(
        blocks
            .iter()
            .all(|b| b.session_signature == blocks[0].session_signature)
    );
}
