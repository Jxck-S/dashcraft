// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
// Source: crates/vertipaq/src/encode/huffman.rs, crates/vertipaq/src/huffman.rs (the writing half).

//! Length-limited canonical Huffman codes for compressed string pages ([MS-XLDM] §2.7.4),
//! the inverse of the reader's `HuffmanTable`.
//!
//! The alphabet is the 256 byte values; codes are canonical (symbols sorted by length, then
//! value, get consecutive codes); the page stores the lengths as 128 bytes of nibbles (symbol
//! `2i` in the low nibble of byte `i`). The bit stream is written most-significant bit first
//! within little-endian 16-bit words: bit `p` is bit `15 − p % 16` of word `p / 16`.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::vertipaq::huffman::MAX_CODE_LEN;

/// Codeword lengths (0 = unused, else `1..=15`) for byte frequencies `freqs`.
///
/// A plain Huffman code is built; while its longest codeword exceeds 15 bits the
/// frequencies are halved (keeping every used symbol at least 1) and the code rebuilt.
/// These are the lengths the engine writes (121 pages of engine-written dictionaries
/// compared, 1-bit codes included).
pub fn limited_code_lengths(freqs: &[u64; 256]) -> [u8; 256] {
    let mut weights = *freqs;
    loop {
        let lengths = huffman_lengths(&weights);
        if lengths.iter().all(|&l| l <= MAX_CODE_LEN) {
            return lengths;
        }
        for w in weights.iter_mut() {
            if *w != 0 {
                *w = (*w >> 1).max(1);
            }
        }
    }
}

/// Unlimited Huffman code lengths (a lone symbol gets length 1). Ties are broken by the
/// smaller weight, then the smaller node index, so the result is deterministic.
fn huffman_lengths(weights: &[u64; 256]) -> [u8; 256] {
    let mut lengths = [0u8; 256];
    let mut parent: Vec<usize> = vec![usize::MAX; 256];
    let mut heap = BinaryHeap::new();
    for (sym, &w) in weights.iter().enumerate() {
        if w != 0 {
            heap.push(Reverse((w, sym)));
        }
    }
    let used: Vec<usize> = (0..256)
        .filter(|&s| weights.get(s).is_some_and(|&w| w != 0))
        .collect();
    if let [only] = used.as_slice() {
        if let Some(l) = lengths.get_mut(*only) {
            *l = 1;
        }
        return lengths;
    }
    while heap.len() > 1 {
        let (Some(Reverse((wa, a))), Some(Reverse((wb, b)))) = (heap.pop(), heap.pop()) else {
            break;
        };
        let node = parent.len();
        parent.push(usize::MAX);
        if let Some(p) = parent.get_mut(a) {
            *p = node;
        }
        if let Some(p) = parent.get_mut(b) {
            *p = node;
        }
        heap.push(Reverse((wa.saturating_add(wb), node)));
    }
    for s in used {
        let mut depth = 0u32;
        let mut n = s;
        while let Some(&p) = parent.get(n) {
            if p == usize::MAX {
                break;
            }
            depth += 1;
            n = p;
        }
        if let Some(l) = lengths.get_mut(s) {
            *l = u8::try_from(depth).unwrap_or(u8::MAX);
        }
    }
    lengths
}

/// Canonical codewords `(code, length)` of every symbol (`(0, 0)` when unused). `None` when
/// the lengths are over-subscribed or longer than 15 bits.
pub(crate) fn canonical_codes(lengths: &[u8; 256]) -> Option<[(u32, u8); 256]> {
    let mut count = [0u32; MAX_CODE_LEN as usize + 1];
    for &len in lengths {
        if len > MAX_CODE_LEN {
            return None;
        }
        if len > 0 {
            *count.get_mut(usize::from(len))? += 1;
        }
    }
    let mut left: i64 = 1;
    for &n in count.iter().skip(1) {
        left = left * 2 - i64::from(n);
        if left < 0 {
            return None;
        }
    }
    let mut next = [0u32; MAX_CODE_LEN as usize + 1];
    let mut code = 0u32;
    for len in 1..=usize::from(MAX_CODE_LEN) {
        code = (code + count.get(len - 1).copied().unwrap_or(0)) << 1;
        *next.get_mut(len)? = code;
    }
    let mut out = [(0u32, 0u8); 256];
    for (slot, &len) in out.iter_mut().zip(lengths) {
        if len == 0 {
            continue;
        }
        let n = next.get_mut(usize::from(len))?;
        *slot = (*n, len);
        *n += 1;
    }
    Some(out)
}

/// The nibble-packed 128-byte form of the lengths.
pub(crate) fn encode_array(lengths: &[u8; 256]) -> [u8; 128] {
    let mut out = [0u8; 128];
    for ([lo, hi], b) in lengths.as_chunks::<2>().0.iter().zip(out.iter_mut()) {
        *b = (lo & 0x0F) | (hi << 4);
    }
    out
}

/// Writes codewords in the page bit-stream layout.
#[derive(Debug, Default, Clone)]
pub(crate) struct BitWriter {
    bytes: Vec<u8>,
    bits: u64,
}

impl BitWriter {
    /// Current length in bits (the next string's bit offset).
    pub(crate) fn bit_len(&self) -> u64 {
        self.bits
    }

    /// Appends the low `len` bits of `code`, most significant first.
    pub(crate) fn push(&mut self, code: u32, len: u8) {
        for i in (0..len).rev() {
            let bit = (code >> i) & 1 == 1;
            let word = (self.bits / 16) as usize;
            let in_word = (self.bits % 16) as u32;
            let byte_index = word * 2 + usize::from(in_word < 8);
            if self.bytes.len() < word * 2 + 2 {
                self.bytes.resize(word * 2 + 2, 0);
            }
            if bit && let Some(b) = self.bytes.get_mut(byte_index) {
                *b |= 1 << (7 - in_word % 8);
            }
            self.bits += 1;
        }
    }

    /// The written bytes, padded to whole 16-bit words.
    pub(crate) fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vertipaq::huffman::{BitStream, HuffmanTable};

    #[test]
    fn lengths_are_valid_and_limited() {
        // Fibonacci weights produce a maximally skewed tree (depth 25 unlimited).
        let mut freqs = [0u64; 256];
        let (mut a, mut b) = (1u64, 1u64);
        for f in freqs.iter_mut().take(26) {
            *f = a;
            (a, b) = (b, a + b);
        }
        let lengths = limited_code_lengths(&freqs);
        assert!(lengths.iter().take(26).all(|&l| (1..=15).contains(&l)));
        assert!(lengths.iter().skip(26).all(|&l| l == 0));
        assert!(canonical_codes(&lengths).is_some());

        let mut one = [0u64; 256];
        one[65] = 10;
        let l = limited_code_lengths(&one);
        assert_eq!(l[65], 1);
        assert!(canonical_codes(&l).is_some());

        let all = [1u64; 256];
        let l = limited_code_lengths(&all);
        assert!(l.iter().all(|&x| x == 8));
    }

    /// The [MS-XLDM] §2.7.4.2 example: "Female" and "Male" with lengths e=2, l=2, F=3, M=3,
    /// a=3, m=3 encode to the 25 bits below, and the reader decodes them back.
    #[test]
    fn the_specification_example_round_trips() {
        let mut lengths = [0u8; 256];
        for (sym, len) in [
            (b'F', 3),
            (b'M', 3),
            (b'a', 3),
            (b'e', 2),
            (b'l', 2),
            (b'm', 3),
        ] {
            lengths[usize::from(sym)] = len;
        }
        let codes = canonical_codes(&lengths).unwrap();
        let mut w = BitWriter::default();
        let mut bits = String::new();
        for s in b"FemaleMale" {
            let (code, len) = codes[usize::from(*s)];
            w.push(code, len);
            for i in (0..len).rev() {
                bits.push(if (code >> i) & 1 == 1 { '1' } else { '0' });
            }
        }
        assert_eq!(bits, "1000011111001001011100100");
        assert_eq!(w.bit_len(), 25);
        let bytes = w.into_bytes();
        let table = HuffmanTable::new(&encode_array(&lengths)).unwrap();
        let mut out = Vec::new();
        table
            .decode(&BitStream::new(&bytes), 0, 25, &mut out, 100)
            .unwrap();
        assert_eq!(out, b"FemaleMale");
    }

    #[test]
    fn over_subscribed_lengths_are_refused() {
        let mut lengths = [0u8; 256];
        lengths[..3].fill(1);
        assert!(canonical_codes(&lengths).is_none());
        lengths = [0u8; 256];
        lengths[0] = 16;
        assert!(canonical_codes(&lengths).is_none());
    }
}
