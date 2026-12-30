//! XPress9 decompression and compression for Power BI `DataModel` streams.
//!
//! A PBIX `DataModel` ZIP entry (and the `xl/model/item.data` part of a Power Pivot
//! workbook) is an Analysis Services backup (ABF) compressed with Microsoft's XPress9
//! codec — LZ77 with a 2^16..2^23 byte window, move-to-front offset reuse and canonical
//! Huffman coding — inside a small chunked container. This module decodes:
//!
//! * the container: UTF-16LE signature, single-threaded (one session) and multi-threaded
//!   (independent per-thread sessions) chunk layouts, and uncompressed ABF passthrough
//!   ([`DataModelDecoder`], [`decompress_datamodel`], [`detect_format`]);
//! * XPress9 sessions and blocks ([`Xpress9Decoder`], [`decompress_block`]).
//!
//! The output of [`decompress_datamodel`] is the raw ABF backup, which starts with
//! `FF FE` + UTF-16LE `STREAM_STORAGE_SIGNATURE_)!@#$%^&*(`.
//!
//! It also encodes: XPress9 sessions ([`Xpress9Encoder`], [`compress`]) and whole
//! `DataModel` streams in Desktop's single-threaded layout ([`compress_datamodel`]). With
//! [`EncoderParams::power_bi_desktop`] the encoder emits the stream Power BI Desktop writes,
//! apart from the session signature. Its output is deterministic: the session signature
//! comes from a caller-supplied seed, never from a clock or randomness.
//!
//! All input is treated as untrusted: every structure is bounds-checked, output sizes
//! are capped by [`Limits`], memory grows only with data actually decoded, and malformed
//! input returns an [`Xpress9Error`] instead of panicking.
//!
//! Provenance: the decoder is original Rust code. Its bit-level decoding rules follow
//! Microsoft's MIT-licensed XPress9 reference implementation and the container framing
//! follows pbixray (MIT). The encoder (`encoder.rs`, `huffman_encoder.rs`, `bitwriter.rs`,
//! `zobrist.rs`) and the `DataModel` writer (`writer.rs`) are ported from BIcraft (MIT),
//! whose encoder is a structural port of Microsoft's MIT-licensed XPress9 C encoder; see
//! `crates/pbi-vertipaq/REFERENCES.md`, `FORMAT-NOTES.md` and `LICENSE-MIT-microsoft-xpress9`.

mod bitreader;
mod bitwriter;
mod crc32c;
mod datamodel;
mod decoder;
mod encoder;
mod error;
mod huffman;
mod huffman_encoder;
#[cfg(test)]
mod test_support;
mod writer;
mod zobrist;

pub use datamodel::{
    DataModelDecoder, DataModelFormat, MULTI_THREADED_SIGNATURE, MultiThreadedHeader,
    SINGLE_THREADED_SIGNATURE, STREAM_STORAGE_SIGNATURE, STREAM_STORAGE_SIGNATURE_LEN,
    XPRESS9_SIGNATURE_LEN, detect_format,
};
pub use decoder::{StreamParams, Xpress9Decoder};
pub use encoder::{EncoderParams, WINDOW_SIZE_LOG2_MAX, WINDOW_SIZE_LOG2_MIN, Xpress9Encoder};
pub use error::Xpress9Error;
pub use writer::{
    CompressionMode, DEFAULT_CHUNK_SIZE, FramingPlan, MAX_AUTO_THREADS, MAX_CHUNK_SIZE,
    PARALLEL_HISTORY, compress_datamodel,
};

/// The session seed [`compress`] uses (the session signature in every block header is the
/// CRC-32C of its eight little-endian bytes).
pub const DEFAULT_SESSION_SEED: u64 = 0x0123_4567_89ab_cdef;

/// Resource limits that protect against decompression bombs and lying size fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Maximum total decompressed size of a stream (default 4 GiB).
    pub max_output_bytes: u64,
    /// Maximum declared uncompressed size of one chunk (default 2 GiB − 1, the largest
    /// chunk the reference implementation can represent).
    pub max_chunk_uncompressed_bytes: u64,
    /// Maximum compressed size of one chunk (default 2 GiB − 1).
    pub max_chunk_compressed_bytes: u64,
}

impl Limits {
    /// The default limits.
    pub const DEFAULT: Limits = Limits {
        max_output_bytes: 4 << 30,
        max_chunk_uncompressed_bytes: i32::MAX as u64,
        max_chunk_compressed_bytes: i32::MAX as u64,
    };

    /// Small limits suitable for fuzzing and untrusted previews (64 MiB output,
    /// 16 MiB per chunk).
    pub const SMALL: Limits = Limits {
        max_output_bytes: 64 << 20,
        max_chunk_uncompressed_bytes: 16 << 20,
        max_chunk_compressed_bytes: 16 << 20,
    };

    /// Returns these limits with a different total output cap.
    #[must_use]
    pub const fn with_max_output_bytes(mut self, bytes: u64) -> Self {
        self.max_output_bytes = bytes;
        self
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Decompresses a whole PBIX `DataModel` stream into the raw ABF backup bytes.
///
/// Accepts single-threaded and multi-threaded XPress9 streams and uncompressed ABF
/// backups (returned unchanged).
pub fn decompress_datamodel(bytes: &[u8], limits: &Limits) -> Result<Vec<u8>, Xpress9Error> {
    let mut decoder = DataModelDecoder::new(bytes, *limits)?;
    let mut out = Vec::new();
    while let Some(piece) = decoder.next_chunk()? {
        out.try_reserve(piece.len())
            .map_err(|_| Xpress9Error::OutOfMemory(piece.len() as u64))?;
        out.extend_from_slice(piece);
    }
    Ok(out)
}

/// Decompresses one standalone XPress9 buffer — the payload of a single `DataModel`
/// chunk that starts a session (one or more consecutive blocks) — which must expand to
/// exactly `uncompressed_len` bytes.
///
/// For chunks that continue a session use [`Xpress9Decoder`].
pub fn decompress_block(
    compressed: &[u8],
    uncompressed_len: usize,
    limits: &Limits,
) -> Result<Vec<u8>, Xpress9Error> {
    let mut decoder = Xpress9Decoder::new(*limits);
    decoder
        .decompress_chunk(compressed, uncompressed_len)
        .map(<[u8]>::to_vec)
}

/// Compresses `input` as one XPress9 session (one or more blocks, seeded with
/// [`DEFAULT_SESSION_SEED`]) that [`decompress_block`] expands back to `input`. Empty input
/// gives empty output.
///
/// ```
/// use pbi_vertipaq::xpress9::{EncoderParams, compress, decompress_block};
/// use pbi_vertipaq::Limits;
///
/// let input = b"abcabcabcabcabcabc".repeat(50);
/// let packed = compress(&input, &EncoderParams::default())?;
/// assert!(packed.len() < input.len());
/// assert_eq!(decompress_block(&packed, input.len(), &Limits::default())?, input);
/// # Ok::<(), pbi_vertipaq::Xpress9Error>(())
/// ```
pub fn compress(input: &[u8], params: &EncoderParams) -> Result<Vec<u8>, Xpress9Error> {
    let mut encoder = Xpress9Encoder::new(params.window_size_log2.max(WINDOW_SIZE_LOG2_MIN))?;
    encoder.start_session(params, DEFAULT_SESSION_SEED)?;
    encoder.compress(input, true)
}

/// Fuzzing entry point: runs every decoder over `data` with [`Limits::SMALL`] and
/// discards the result. Never panics.
pub fn fuzz_decompress(data: &[u8]) {
    let limits = Limits::SMALL;
    let _ = decompress_datamodel(data, &limits);
    if let Some((len, rest)) = data.split_first_chunk::<4>() {
        let expected = (u32::from_le_bytes(*len) % (1 << 20)) as usize;
        let _ = decompress_block(rest, expected, &limits);
    }
    if let Ok(mut decoder) = DataModelDecoder::new(data, limits) {
        let mut sink = [0u8; 4096];
        while let Ok(n) = std::io::Read::read(&mut decoder, &mut sink) {
            if n == 0 {
                break;
            }
        }
    }
}

/// Fuzzing entry point for the encoder. Derives encoder parameters, a session seed and a
/// split of the input from the first four bytes of `data`, then compresses the rest as one
/// session in several calls, in one shot, and as a `DataModel` stream (Balanced or Fast
/// mode, which primes sessions), and decodes each result with the decoder under
/// [`Limits::SMALL`]. Returns a description of the first broken invariant (an encoder
/// error, a decoder error or a round-trip mismatch); the fuzz target turns it into a
/// failure. Never panics.
pub fn fuzz_compress(data: &[u8]) -> Result<(), String> {
    let Some((&[a, b, c, d], input)) = data.split_first_chunk::<4>() else {
        return Ok(());
    };
    let ptr_min_match_length = 3 + u32::from(c & 1);
    let params = EncoderParams {
        max_stream_length: if a & 0x80 != 0 {
            u32::try_from(input.len()).unwrap_or(u32::MAX)
        } else {
            0
        },
        mtf_entry_count: match a % 3 {
            0 => 0,
            1 => 2,
            _ => 4,
        },
        lookup_depth: u32::from(b % 10),
        window_size_log2: WINDOW_SIZE_LOG2_MIN + u32::from((a >> 2) % 3),
        optimization_level: u32::from((b >> 4) & 1),
        ptr_min_match_length,
        mtf_min_match_length: (2 + u32::from((c >> 1) & 1)).min(ptr_min_match_length),
        sse2_hash_insert: c & 4 != 0,
    };
    let seed = u64::from_le_bytes([a, b, c, d, a ^ 0x5A, b ^ 0xA5, c, d]);
    let limits = Limits::SMALL;

    // one session fed in up to four pieces; only the last call must flush
    let pieces = 1 + usize::from(d & 3);
    let step = input.len().div_ceil(pieces).max(1);
    let mut encoder =
        Xpress9Encoder::new(params.window_size_log2).map_err(|e| format!("encoder: {e}"))?;
    encoder
        .start_session(&params, seed)
        .map_err(|e| format!("start_session {params:?}: {e}"))?;
    let mut stream = Vec::new();
    let mut pieces = input.chunks(step).peekable();
    if pieces.peek().is_none() {
        stream = encoder
            .compress(&[], true)
            .map_err(|e| format!("compress(empty): {e}"))?;
    }
    while let Some(piece) = pieces.next() {
        let flush = pieces.peek().is_none() || c & 8 != 0;
        let out = encoder
            .compress(piece, flush)
            .map_err(|e| format!("compress {params:?}: {e}"))?;
        stream.extend_from_slice(&out);
    }
    let decoded = decompress_block(&stream, input.len(), &limits)
        .map_err(|e| format!("decode {params:?}: {e}"))?;
    if decoded != input {
        return Err(format!("session round trip differs ({params:?})"));
    }

    let one_shot = compress(input, &params).map_err(|e| format!("compress: {e}"))?;
    let decoded = decompress_block(&one_shot, input.len(), &limits)
        .map_err(|e| format!("decode one-shot {params:?}: {e}"))?;
    if decoded != input {
        return Err(format!("one-shot round trip differs ({params:?})"));
    }

    let mode = if d & 4 != 0 {
        CompressionMode::Balanced
    } else {
        CompressionMode::Fast
    };
    // at most 64 chunks, so every fuzz input stays cheap
    let chunk_size = (1 + usize::from(d >> 3) * 97).max(input.len().div_ceil(64));
    let plan = FramingPlan::new()
        .with_params(params)
        .with_mode(mode)
        .with_chunk_size(chunk_size.min(MAX_CHUNK_SIZE))
        .with_threads(1);
    let model = compress_datamodel(input, &plan).map_err(|e| format!("compress_datamodel: {e}"))?;
    let decoded = decompress_datamodel(&model, &limits)
        .map_err(|e| format!("decode DataModel {plan:?}: {e}"))?;
    if decoded != input {
        return Err(format!("DataModel round trip differs ({plan:?})"));
    }
    Ok(())
}
