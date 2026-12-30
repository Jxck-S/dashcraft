// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! Writes a PBIX `DataModel` (or PBIP `cache.abf`) stream: an ABF backup compressed with
//! XPress9 in the single-threaded layout Power BI Desktop writes.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::crc32c::{crc32c, crc32c_update};
use super::datamodel::{SINGLE_THREADED_SIGNATURE, XPRESS9_SIGNATURE_LEN};
use super::decoder::{BLOCK_HEADER_LEN, BlockHeader};
use super::encoder::{EncoderParams, Xpress9Encoder};
use super::error::Xpress9Error;

/// Uncompressed bytes per chunk by default: Desktop's chunk size.
pub const DEFAULT_CHUNK_SIZE: usize = 2 << 20;
/// Largest chunk [`compress_datamodel`] writes (Power BI Desktop refuses larger chunks).
pub const MAX_CHUNK_SIZE: usize = 2 << 20;
/// [`CompressionMode::Balanced`] and [`CompressionMode::Fast`]: bytes of preceding input each
/// chunk's encoder is primed with (capped at half the window).
pub const PARALLEL_HISTORY: usize = 256 << 10;
/// [`FramingPlan::threads`] = 0 uses the machine's parallelism, capped at this many threads
/// (each worker holds an encoder of about `11 * 2^window` bytes).
pub const MAX_AUTO_THREADS: usize = 8;

const CHUNK_HEADER_LEN: usize = 8;

/// How [`compress_datamodel`] runs the encoder. Every mode writes the same single-threaded
/// layout (one XPress9 session: one session signature, block indices counting across chunks)
/// and every mode is deterministic: the same input and plan give the same bytes on every
/// platform and for every thread count.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum CompressionMode {
    /// One encoder runs over the whole input, so history and MTF state carry across chunks.
    /// With [`EncoderParams::power_bi_desktop`] this reproduces the stream Desktop writes,
    /// byte for byte apart from the session signature and the header checksum. Single-threaded
    /// and the slowest mode.
    Exact,
    /// Each chunk is compressed by its own encoder, primed with up to [`PARALLEL_HISTORY`]
    /// bytes of the input that precedes it (so matches still reach back into earlier chunks)
    /// and started with a fresh MTF state. The chunks run in parallel and their blocks are
    /// then renumbered into one session. Any XPress9 decoder reads the result as one session
    /// (each block header carries its own MTF state), but it is not Desktop's byte sequence.
    /// About as small as [`CompressionMode::Exact`].
    Balanced,
    /// [`CompressionMode::Balanced`] with a lookup depth of at most 1, which also selects the
    /// small 2^12-entry hash table: several times faster per thread, for an output a few
    /// percent larger. The default.
    #[default]
    Fast,
}

/// Settings of [`compress_datamodel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct FramingPlan {
    /// Encoder settings ([`EncoderParams::power_bi_desktop`] by default).
    pub params: EncoderParams,
    /// Uncompressed bytes per chunk, `1..=`[`MAX_CHUNK_SIZE`] ([`DEFAULT_CHUNK_SIZE`] by
    /// default).
    pub chunk_size: usize,
    /// How the encoder runs ([`CompressionMode::Fast`] by default).
    pub mode: CompressionMode,
    /// Worker threads of the parallel modes; 0 (the default) = automatic, see
    /// [`MAX_AUTO_THREADS`]. The output never depends on it.
    pub threads: usize,
}

impl Default for FramingPlan {
    fn default() -> Self {
        Self::new()
    }
}

impl FramingPlan {
    /// Desktop's encoder settings and chunk size, [`CompressionMode::Fast`], automatic
    /// thread count.
    #[must_use]
    pub fn new() -> Self {
        Self {
            params: EncoderParams::power_bi_desktop(),
            chunk_size: DEFAULT_CHUNK_SIZE,
            mode: CompressionMode::default(),
            threads: 0,
        }
    }

    /// The same plan with other encoder settings.
    #[must_use]
    pub fn with_params(mut self, params: EncoderParams) -> Self {
        self.params = params;
        self
    }

    /// The same plan with another chunk size.
    #[must_use]
    pub fn with_chunk_size(mut self, chunk_size: usize) -> Self {
        self.chunk_size = chunk_size;
        self
    }

    /// The same plan with another [`CompressionMode`].
    #[must_use]
    pub fn with_mode(mut self, mode: CompressionMode) -> Self {
        self.mode = mode;
        self
    }

    /// The same plan with another worker thread count (0 = automatic).
    #[must_use]
    pub fn with_threads(mut self, threads: usize) -> Self {
        self.threads = threads;
        self
    }
}

/// The [`XPRESS9_SIGNATURE_LEN`]-byte banner of a single-threaded stream:
/// [`SINGLE_THREADED_SIGNATURE`] as UTF-16LE, NUL-padded.
fn single_threaded_banner() -> [u8; XPRESS9_SIGNATURE_LEN] {
    let mut banner = [0u8; XPRESS9_SIGNATURE_LEN];
    let units = SINGLE_THREADED_SIGNATURE
        .encode_utf16()
        .flat_map(u16::to_le_bytes);
    for (dst, src) in banner.iter_mut().zip(units) {
        *dst = src;
    }
    banner
}

/// A session seed derived from the content (FNV-1a over the length and the first and last
/// 64 KiB, mixed with their CRC), so the output is reproducible for a given input. Decoders
/// only check that the signature is constant within a session.
fn session_seed(abf: &[u8]) -> u64 {
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let head = abf.get(..abf.len().min(1 << 16)).unwrap_or_default();
    let tail = abf
        .get(abf.len().saturating_sub(1 << 16)..)
        .unwrap_or_default();
    for b in (abf.len() as u64)
        .to_le_bytes()
        .iter()
        .chain(head)
        .chain(tail)
    {
        h ^= u64::from(*b);
        h = h.wrapping_mul(PRIME);
    }
    h ^ u64::from(crc32c_update(crc32c(head), tail))
}

/// Compresses an ABF backup into a PBIX `DataModel` stream (or a PBIP `cache.abf`) in the
/// single-threaded layout Power BI Desktop writes: the
/// [`SINGLE_THREADED_SIGNATURE`] banner, then for every [`FramingPlan::chunk_size`] bytes of
/// input one chunk (u32 LE uncompressed size, u32 LE compressed size) holding the XPress9
/// blocks of that chunk. All chunks belong to one session (one session signature, block
/// indices counting across chunks); each chunk is flushed, so it decodes to exactly its
/// declared size. Empty input gives the banner alone.
///
/// The session signature is derived from the input, so the output is deterministic, and it
/// never depends on [`FramingPlan::threads`].
///
/// ```
/// use pbi_vertipaq::xpress9::{FramingPlan, compress_datamodel};
/// use pbi_vertipaq::{Limits, decompress_datamodel};
///
/// let abf = b"an ABF backup, an ABF backup, an ABF backup".repeat(100);
/// let stream = compress_datamodel(&abf, &FramingPlan::default())?;
/// assert_eq!(decompress_datamodel(&stream, &Limits::default())?, abf);
/// # Ok::<(), pbi_vertipaq::Xpress9Error>(())
/// ```
pub fn compress_datamodel(abf: &[u8], plan: &FramingPlan) -> Result<Vec<u8>, Xpress9Error> {
    if plan.chunk_size == 0 || plan.chunk_size > MAX_CHUNK_SIZE {
        return Err(Xpress9Error::InvalidArgument(
            "chunk size out of range (1 byte to 2 MiB)",
        ));
    }
    let mut out = Vec::new();
    let initial = XPRESS9_SIGNATURE_LEN.saturating_add(abf.len() / 4);
    out.try_reserve(initial)
        .map_err(|_| Xpress9Error::OutOfMemory(initial as u64))?;
    out.extend_from_slice(&single_threaded_banner());
    if abf.is_empty() {
        return Ok(out);
    }
    let seed = session_seed(abf);
    match plan.mode {
        CompressionMode::Exact => {
            let mut encoder = Xpress9Encoder::new(plan.params.window_size_log2)?;
            encoder.start_session(&plan.params, seed)?;
            for chunk in abf.chunks(plan.chunk_size) {
                let payload = encoder.compress(chunk, true)?;
                push_chunk(&mut out, chunk.len(), &payload)?;
            }
        }
        CompressionMode::Balanced | CompressionMode::Fast => {
            let mut plan = *plan;
            if plan.mode == CompressionMode::Fast {
                plan.params.lookup_depth = plan.params.lookup_depth.min(1);
            }
            let payloads = compress_chunks_parallel(abf, &plan, seed)?;
            let mut block_index: u32 = 0;
            for (chunk, mut payload) in abf.chunks(plan.chunk_size).zip(payloads) {
                renumber_blocks(&mut payload, &mut block_index)?;
                push_chunk(&mut out, chunk.len(), &payload)?;
            }
        }
    }
    Ok(out)
}

/// Appends one chunk header and its payload.
fn push_chunk(out: &mut Vec<u8>, uncompressed: usize, payload: &[u8]) -> Result<(), Xpress9Error> {
    let uncompressed =
        u32::try_from(uncompressed).map_err(|_| Xpress9Error::Internal("chunk size"))?;
    let compressed = u32::try_from(payload.len()).map_err(|_| Xpress9Error::LimitExceeded {
        what: "compressed chunk",
        value: payload.len() as u64,
        limit: u64::from(u32::MAX),
    })?;
    let additional = CHUNK_HEADER_LEN.saturating_add(payload.len());
    out.try_reserve(additional)
        .map_err(|_| Xpress9Error::OutOfMemory(additional as u64))?;
    out.extend_from_slice(&uncompressed.to_le_bytes());
    out.extend_from_slice(&compressed.to_le_bytes());
    out.extend_from_slice(payload);
    Ok(())
}

/// Rewrites the block index (header word 6) of every block in `payload` so they continue the
/// session's count from `*next`, and recomputes each header checksum (word 7).
fn renumber_blocks(payload: &mut [u8], next: &mut u32) -> Result<(), Xpress9Error> {
    let mut at = 0usize;
    while at < payload.len() {
        let header: &mut [u8; BLOCK_HEADER_LEN] = payload
            .get_mut(at..)
            .and_then(|rest| rest.first_chunk_mut::<BLOCK_HEADER_LEN>())
            .ok_or(Xpress9Error::Internal("block header"))?;
        let size = usize::try_from(BlockHeader::parse(header)?.block_len())
            .map_err(|_| Xpress9Error::Internal("block size"))?;
        header[24..28].copy_from_slice(&next.to_le_bytes());
        let crc = crc32c(&header[..28]);
        header[28..32].copy_from_slice(&crc.to_le_bytes());
        *next = next.checked_add(1).ok_or(Xpress9Error::LimitExceeded {
            what: "XPress9 block count",
            value: u64::from(u32::MAX) + 1,
            limit: u64::from(u32::MAX),
        })?;
        at = at
            .checked_add(size)
            .filter(|&a| a <= payload.len() && size > 0)
            .ok_or(Xpress9Error::Internal("block size"))?;
    }
    Ok(())
}

/// The worker count for `chunks` chunks.
fn worker_count(plan: &FramingPlan, chunks: usize) -> usize {
    let wanted = if plan.threads == 0 {
        std::thread::available_parallelism()
            .map_or(1, std::num::NonZero::get)
            .min(MAX_AUTO_THREADS)
    } else {
        plan.threads
    };
    wanted.clamp(1, chunks.max(1))
}

/// Compresses one chunk for the parallel modes: a fresh session (block indices from 0),
/// primed with the input that precedes the chunk.
fn compress_one_chunk(
    encoder: &mut Xpress9Encoder,
    abf: &[u8],
    index: usize,
    plan: &FramingPlan,
    seed: u64,
) -> Result<Vec<u8>, Xpress9Error> {
    let start = index
        .checked_mul(plan.chunk_size)
        .ok_or(Xpress9Error::Internal("chunk offset"))?;
    let end = start.saturating_add(plan.chunk_size).min(abf.len());
    let chunk = abf
        .get(start..end)
        .ok_or(Xpress9Error::Internal("chunk range"))?;
    let history = abf
        .get(start.saturating_sub(PARALLEL_HISTORY)..start)
        .ok_or(Xpress9Error::Internal("history range"))?;
    encoder.start_session(&plan.params, seed)?;
    if !history.is_empty() {
        encoder.prime(history)?;
    }
    encoder.compress(chunk, true)
}

type ChunkResult = (usize, Result<Vec<u8>, Xpress9Error>);

/// The payload of every chunk, in order, compressed independently on up to
/// [`worker_count`] threads. Workers take chunk indices from a shared counter and each
/// result is stored at its index, so the output does not depend on scheduling.
fn compress_chunks_parallel(
    abf: &[u8],
    plan: &FramingPlan,
    seed: u64,
) -> Result<Vec<Vec<u8>>, Xpress9Error> {
    let chunks = abf.len().div_ceil(plan.chunk_size);
    let workers = worker_count(plan, chunks);
    let new_encoder = || Xpress9Encoder::new(plan.params.window_size_log2);
    if workers <= 1 {
        let mut encoder = new_encoder()?;
        return (0..chunks)
            .map(|i| compress_one_chunk(&mut encoder, abf, i, plan, seed))
            .collect();
    }

    let next = AtomicUsize::new(0);
    let failed = AtomicBool::new(false);
    let worker = || -> Vec<ChunkResult> {
        let mut done = Vec::new();
        let mut encoder = match new_encoder() {
            Ok(e) => e,
            Err(e) => {
                failed.store(true, Ordering::Relaxed);
                done.push((usize::MAX, Err(e)));
                return done;
            }
        };
        while !failed.load(Ordering::Relaxed) {
            let i = next.fetch_add(1, Ordering::Relaxed);
            if i >= chunks {
                break;
            }
            let r = compress_one_chunk(&mut encoder, abf, i, plan, seed);
            if r.is_err() {
                failed.store(true, Ordering::Relaxed);
            }
            done.push((i, r));
        }
        done
    };

    let mut slots: Vec<Option<Vec<u8>>> = Vec::new();
    slots
        .try_reserve_exact(chunks)
        .map_err(|_| Xpress9Error::OutOfMemory(chunks as u64))?;
    slots.resize_with(chunks, || None);
    let mut first_error: Option<(usize, Xpress9Error)> = None;
    std::thread::scope(|scope| {
        // the calling thread is one of the workers; a thread that cannot be spawned only
        // leaves more chunks to the others
        let handles: Vec<_> = (1..workers)
            .filter_map(|_| std::thread::Builder::new().spawn_scoped(scope, worker).ok())
            .collect();
        let mut all = vec![worker()];
        for handle in handles {
            all.push(handle.join().unwrap_or_else(|_| {
                vec![(
                    usize::MAX,
                    Err(Xpress9Error::Internal("encoder thread panicked")),
                )]
            }));
        }
        for results in all {
            for (i, r) in results {
                match r {
                    Ok(payload) => {
                        if let Some(slot) = slots.get_mut(i) {
                            *slot = Some(payload);
                        }
                    }
                    // report the error of the lowest chunk, independently of scheduling
                    Err(e) => {
                        if first_error.as_ref().is_none_or(|(j, _)| i < *j) {
                            first_error = Some((i, e));
                        }
                    }
                }
            }
        }
    });
    if let Some((_, e)) = first_error {
        return Err(e);
    }
    slots
        .into_iter()
        .map(|s| s.ok_or(Xpress9Error::Internal("a chunk was not compressed")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn banner_is_the_single_threaded_signature() {
        let banner = single_threaded_banner();
        assert_eq!(
            super::super::detect_format(&banner),
            Some(super::super::DataModelFormat::Xpress9SingleThreaded)
        );
        assert_eq!(banner[100..], [0, 0]);
    }

    #[test]
    fn session_seed_depends_on_content_and_length() {
        assert_ne!(session_seed(b"abc"), session_seed(b"abd"));
        assert_ne!(session_seed(&[0; 10]), session_seed(&[0; 11]));
        let big: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        let mut changed = big.clone();
        changed[299_999] ^= 1;
        assert_ne!(session_seed(&big), session_seed(&changed));
        assert_eq!(session_seed(&big), session_seed(&big.clone()));
    }
}
