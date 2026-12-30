// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
// Source: crates/vertipaq/src/encode/dictionary.rs.

//! `.dictionary` writer ([MS-XLDM] §2.3.2), the inverse of
//! [`parse_dictionary`](crate::vertipaq::parse_dictionary).

use super::huffman::{BitWriter, canonical_codes, encode_array, limited_code_lengths};
use super::{COMPRESS_PAGE_UNITS, EncodeOptions, StringCompression};
use crate::vertipaq::VertipaqError;
use crate::vertipaq::dictionary::{
    Dictionary, HUFFMAN_MULTI_CHARSET, HUFFMAN_SINGLE_CHARSET, MAX_PAGES,
};

/// `XM_TYPE_LONG`, `XM_TYPE_REAL`, `XM_TYPE_STRING`.
const TYPE_LONG: i32 = 0;
const TYPE_REAL: i32 = 1;
const TYPE_STRING: i32 = 2;
/// Hash bin count written in the file header (`-1` as a `u64`, the "invalid" marker).
const INVALID_BIN_COUNT: u64 = u64::MAX;
const PAGE_BEGIN: [u8; 4] = [0xDD, 0xCC, 0xBB, 0xAA];
const PAGE_END: [u8; 4] = [0xCD, 0xAB, 0xCD, 0xAB];

/// Hash headers Desktop writes: (algorithm, entry size, bin size, local entries).
const LONG_HASH: (i32, u32, u32, u32) = (-1, 8, 64, 6);
/// Long dictionaries with 8-byte elements (observed on engine-written columns of large values).
const WIDE_LONG_HASH: (i32, u32, u32, u32) = (-1, 16, 64, 3);
const REAL_HASH: (i32, u32, u32, u32) = (-1, 16, 64, 3);
const STRING_HASH: (i32, u32, u32, u32) = (0, 8, 64, 6);

/// A written dictionary and the facts the metadata needs.
#[derive(Debug)]
pub(super) struct Written {
    pub bytes: Vec<u8>,
    pub len: u64,
    /// 4 or 8 for long dictionaries, 8 for reals, `None` for strings.
    pub element_size: Option<u32>,
    /// Longest string in UTF-16 units.
    pub longest: u64,
    /// UTF-16 units stored, terminators included (uncompressed pages).
    pub used_chars: u64,
    /// Huffman-compressed pages and the sum of their buffer sizes in bytes.
    pub compressed_pages: u64,
    pub compressed_bytes: u64,
}

fn header(out: &mut Vec<u8>, type_tag: i32, h: (i32, u32, u32, u32)) {
    out.extend_from_slice(&type_tag.to_le_bytes());
    out.extend_from_slice(&h.0.to_le_bytes());
    out.extend_from_slice(&h.1.to_le_bytes());
    out.extend_from_slice(&h.2.to_le_bytes());
    out.extend_from_slice(&h.3.to_le_bytes());
    out.extend_from_slice(&INVALID_BIN_COUNT.to_le_bytes());
}

fn too_large(what: &'static str, value: u64, limit: u64) -> VertipaqError {
    VertipaqError::LimitExceeded { what, value, limit }
}

pub(super) fn write(
    values: &Dictionary,
    options: &EncodeOptions,
) -> Result<Written, VertipaqError> {
    let mut out = Vec::new();
    match values {
        Dictionary::Long(v) => {
            let narrow =
                !options.wide_long_dictionary && v.iter().all(|&n| i32::try_from(n).is_ok());
            header(
                &mut out,
                TYPE_LONG,
                if narrow { LONG_HASH } else { WIDE_LONG_HASH },
            );
            let size: u32 = if narrow { 4 } else { 8 };
            out.reserve(12 + v.len() * size as usize);
            out.extend_from_slice(&(v.len() as u64).to_le_bytes());
            out.extend_from_slice(&size.to_le_bytes());
            for &n in v {
                if narrow {
                    out.extend_from_slice(&i32::try_from(n).unwrap_or_default().to_le_bytes());
                } else {
                    out.extend_from_slice(&n.to_le_bytes());
                }
            }
            Ok(numeric(out, v.len(), size))
        }
        Dictionary::Real(v) => {
            header(&mut out, TYPE_REAL, REAL_HASH);
            out.reserve(12 + v.len() * 8);
            out.extend_from_slice(&(v.len() as u64).to_le_bytes());
            out.extend_from_slice(&8u32.to_le_bytes());
            for r in v {
                out.extend_from_slice(&r.to_le_bytes());
            }
            Ok(numeric(out, v.len(), 8))
        }
        Dictionary::String(v) => strings(out, v, options),
    }
}

fn numeric(bytes: Vec<u8>, len: usize, size: u32) -> Written {
    Written {
        bytes,
        len: len as u64,
        element_size: Some(size),
        longest: 0,
        used_chars: 0,
        compressed_pages: 0,
        compressed_bytes: 0,
    }
}

/// One page's strings as UTF-16 units.
struct Page {
    start: usize,
    strings: Vec<Vec<u16>>,
}

fn strings(
    mut out: Vec<u8>,
    values: &[String],
    options: &EncodeOptions,
) -> Result<Written, VertipaqError> {
    header(&mut out, TYPE_STRING, STRING_HASH);
    let limit = options.max_page_chars.clamp(1, u64::from(u32::MAX));
    // Split into pages by character count (terminators included).
    let mut pages: Vec<Page> = Vec::new();
    let mut chars_on_page = 0u64;
    let mut longest = 0u64;
    for (i, s) in values.iter().enumerate() {
        let units: Vec<u16> = s.encode_utf16().collect();
        longest = longest.max(units.len() as u64);
        let need = units.len() as u64 + 1;
        if pages.is_empty() || chars_on_page.saturating_add(need) > limit {
            pages.push(Page {
                start: i,
                strings: Vec::new(),
            });
            chars_on_page = 0;
        }
        chars_on_page = chars_on_page.saturating_add(need);
        if let Some(p) = pages.last_mut() {
            p.strings.push(units);
        }
    }
    if pages.len() as u64 > MAX_PAGES {
        return Err(too_large("dictionary pages", pages.len() as u64, MAX_PAGES));
    }
    out.extend_from_slice(&(values.len() as u64).to_le_bytes());
    out.push(1); // store_compressed: Desktop writes 1 even without compressed pages
    out.extend_from_slice(&longest.to_le_bytes());
    out.extend_from_slice(&(pages.len() as u64).to_le_bytes());
    let mut handles: Vec<(u32, u32)> = Vec::with_capacity(values.len());
    let mut used_total = 0u64;
    let mut compressed_pages = 0u64;
    let mut compressed_bytes = 0u64;
    for (page_no, page) in pages.iter().enumerate() {
        // `pages.len()` ≤ MAX_PAGES, so the page number fits in u32.
        let page_no = page_no as u32;
        let store = page_store(page, options.string_compression)?;
        // mask: 1 on compressed pages, 0 on plain ones (engine-written dictionaries)
        out.extend_from_slice(&u64::from(store.compressed).to_le_bytes());
        out.push(u8::from(page.strings.iter().any(Vec::is_empty)));
        out.extend_from_slice(&(page.start as u64).to_le_bytes());
        out.extend_from_slice(&(page.strings.len() as u64).to_le_bytes());
        out.push(u8::from(store.compressed));
        out.extend_from_slice(&PAGE_BEGIN);
        out.extend_from_slice(&store.bytes);
        out.extend_from_slice(&PAGE_END);
        if store.compressed {
            compressed_pages += 1;
            compressed_bytes = compressed_bytes.saturating_add(store.buffer_len);
        } else {
            used_total = used_total.saturating_add(page_units(page));
        }
        handles.extend(store.offsets.into_iter().map(|o| (o, page_no)));
    }
    out.extend_from_slice(&(handles.len() as u64).to_le_bytes());
    out.extend_from_slice(&8u32.to_le_bytes());
    for (offset, page) in handles {
        out.extend_from_slice(&offset.to_le_bytes());
        out.extend_from_slice(&page.to_le_bytes());
    }
    Ok(Written {
        bytes: out,
        len: values.len() as u64,
        element_size: None,
        longest,
        used_chars: used_total,
        compressed_pages,
        compressed_bytes,
    })
}

/// UTF-16 units of a page, terminators included.
fn page_units(page: &Page) -> u64 {
    page.strings
        .iter()
        .fold(0u64, |a, s| a.saturating_add(s.len() as u64 + 1))
}

/// The store of one page (between the marks).
struct Store {
    bytes: Vec<u8>,
    /// Record-handle offsets: unit offsets (plain) or bit offsets (compressed).
    offsets: Vec<u32>,
    compressed: bool,
    /// Size of the Huffman buffer in bytes (compressed pages).
    buffer_len: u64,
}

fn page_store(page: &Page, mode: StringCompression) -> Result<Store, VertipaqError> {
    let large = page_units(page) >= COMPRESS_PAGE_UNITS;
    let try_compress = match mode {
        StringCompression::Never => false,
        // a page of one distinct symbol stays plain (engine: 8 645 units of 'a' were not coded)
        StringCompression::LargePages => large && symbol_count(page) >= 2,
        StringCompression::WhenSmaller | StringCompression::Always => true,
    };
    let packed = if try_compress { compressed(page) } else { None };
    match (mode, packed) {
        (StringCompression::Always | StringCompression::LargePages, Some(c)) => Ok(c),
        (StringCompression::WhenSmaller, Some(c)) => {
            let plain = uncompressed(page)?;
            Ok(if c.bytes.len() < plain.bytes.len() {
                c
            } else {
                plain
            })
        }
        _ => uncompressed(page),
    }
}

/// Distinct Huffman symbols of a page (bytes of its UTF-16 units, as [`compressed`] codes
/// them), counted up to 2.
fn symbol_count(page: &Page) -> usize {
    let mut units = page.strings.iter().flatten();
    let Some(&first) = units.next() else {
        return 0;
    };
    let [lo, hi] = first.to_le_bytes();
    let all_same = page
        .strings
        .iter()
        .flatten()
        .all(|u| u.to_le_bytes() == [lo, hi]);
    // multiple character sets code both bytes of each unit, so one repeated unit with a
    // non-zero high byte still has two symbols unless both bytes are equal
    let single_charset = page.strings.iter().flatten().all(|u| (u >> 8) as u8 == hi);
    if all_same && (single_charset || lo == hi) {
        1
    } else {
        2
    }
}

fn uncompressed(page: &Page) -> Result<Store, VertipaqError> {
    let used = page_units(page);
    let mut bytes = Vec::with_capacity(24usize.saturating_add(used as usize * 2));
    bytes.extend_from_slice(&0u64.to_le_bytes()); // remaining characters
    bytes.extend_from_slice(&used.to_le_bytes());
    bytes.extend_from_slice(&used.saturating_mul(2).to_le_bytes());
    let mut offsets = Vec::with_capacity(page.strings.len());
    let mut at = 0u64;
    for s in &page.strings {
        offsets
            .push(u32::try_from(at).map_err(|_| {
                too_large("UTF-16 units in a string page", at, u64::from(u32::MAX))
            })?);
        for u in s {
            bytes.extend_from_slice(&u.to_le_bytes());
        }
        bytes.extend_from_slice(&[0, 0]);
        at += s.len() as u64 + 1;
    }
    Ok(Store {
        bytes,
        offsets,
        compressed: false,
        buffer_len: 0,
    })
}

/// Huffman-compressed store; `None` when the page cannot be compressed (no characters, or
/// more than 2^32 bits).
fn compressed(page: &Page) -> Option<Store> {
    // Single character set when every unit shares its high byte.
    let first_high = page
        .strings
        .iter()
        .flatten()
        .next()
        .map(|u| (u >> 8) as u8)?;
    let single = page
        .strings
        .iter()
        .flatten()
        .all(|u| (u >> 8) as u8 == first_high);
    let symbols = |s: &[u16]| -> Vec<u8> {
        if single {
            s.iter().map(|u| (u & 0xFF) as u8).collect()
        } else {
            s.iter().flat_map(|u| u.to_le_bytes()).collect()
        }
    };
    let mut freqs = [0u64; 256];
    for s in &page.strings {
        for b in symbols(s) {
            if let Some(f) = freqs.get_mut(usize::from(b)) {
                *f += 1;
            }
        }
    }
    let lengths = limited_code_lengths(&freqs);
    let table = canonical_codes(&lengths)?;
    let mut w = BitWriter::default();
    let mut offsets = Vec::with_capacity(page.strings.len());
    for s in &page.strings {
        offsets.push(u32::try_from(w.bit_len()).ok()?);
        for b in symbols(s) {
            let (c, l) = table.get(usize::from(b)).copied().unwrap_or((0, 0));
            w.push(c, l);
        }
    }
    let total_bits = u32::try_from(w.bit_len()).ok()?;
    let max_len = lengths.iter().copied().max().unwrap_or(0);
    let mut buffer = w.into_bytes();
    // The engine's buffer has room for one more 16-bit word than the bits need (121 pages).
    let words = usize::try_from(total_bits.div_ceil(16))
        .ok()?
        .checked_add(1)?;
    buffer.resize(words.checked_mul(2)?, 0);
    let mut out = Vec::with_capacity(buffer.len() + 160);
    out.extend_from_slice(&total_bits.to_le_bytes());
    out.extend_from_slice(
        &(if single {
            HUFFMAN_SINGLE_CHARSET
        } else {
            HUFFMAN_MULTI_CHARSET
        })
        .to_le_bytes(),
    );
    out.extend_from_slice(&(buffer.len() as u64).to_le_bytes());
    if single {
        out.push(first_high);
    }
    out.extend_from_slice(&u32::from(max_len.min(12)).to_le_bytes());
    out.extend_from_slice(&encode_array(&lengths));
    out.extend_from_slice(&(buffer.len() as u64).to_le_bytes());
    out.extend_from_slice(&buffer);
    Some(Store {
        bytes: out,
        offsets,
        compressed: true,
        buffer_len: buffer.len() as u64,
    })
}
