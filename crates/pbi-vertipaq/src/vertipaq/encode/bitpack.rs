// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
// Source: crates/vertipaq/src/bitpack.rs (the writing half).

//! `XMRENoSplit<N>` bit packing ([MS-XLDM] §2.7.1), the inverse of the reader's unpacker.
//!
//! Each little-endian `u64` word holds `64 / N` values of `N` bits, the first value in the
//! lowest bits. Values never straddle two words; the unused high bits of a word are zero.

/// The bit widths of the `XMRENoSplit<N>` classes.
pub(crate) const BIT_WIDTHS: [u8; 14] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 16, 21, 32];

/// Values held by one 64-bit word at bit width `width` (0 for a width not in [`BIT_WIDTHS`]).
pub(crate) fn values_per_word(width: u8) -> usize {
    if BIT_WIDTHS.contains(&width) {
        64 / usize::from(width)
    } else {
        0
    }
}

/// Number of `u64` words needed to pack `count` values at `width` bits.
pub(crate) fn words_needed(count: usize, width: u8) -> Option<usize> {
    let per = values_per_word(width);
    if per == 0 {
        return None;
    }
    Some(count.div_ceil(per))
}

/// Packs `values` at `width` bits; `None` if the width is not allowed or a value does not fit.
pub(crate) fn pack(values: &[u32], width: u8) -> Option<Vec<u8>> {
    let per = values_per_word(width);
    if per == 0 {
        return None;
    }
    let limit = if width >= 32 {
        u64::from(u32::MAX)
    } else {
        (1u64 << width) - 1
    };
    let mut out = Vec::with_capacity(values.len().div_ceil(per).saturating_mul(8));
    for chunk in values.chunks(per) {
        let mut word = 0u64;
        for (i, &v) in chunk.iter().enumerate() {
            if u64::from(v) > limit {
                return None;
            }
            word |= u64::from(v) << (i * usize::from(width));
        }
        out.extend_from_slice(&word.to_le_bytes());
    }
    Some(out)
}

/// Smallest allowed bit width that can hold `max_value`.
pub(crate) fn width_for(max_value: u32) -> u8 {
    let bits = (32 - max_value.leading_zeros()).max(1);
    BIT_WIDTHS
        .iter()
        .copied()
        .find(|&w| u32::from(w) >= bits)
        .unwrap_or(32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vertipaq::idf::Unpacker;

    fn unpack(bytes: &[u8], width: u8, count: u64) -> Vec<u32> {
        let mut out = Vec::new();
        Unpacker::new(bytes, width, 0)
            .unwrap()
            .extend(0, count, &mut out)
            .unwrap();
        out
    }

    #[test]
    fn per_word_counts() {
        let expected = [64, 32, 21, 16, 12, 10, 9, 8, 7, 6, 5, 4, 3, 2];
        for (w, e) in BIT_WIDTHS.iter().zip(expected) {
            assert_eq!(values_per_word(*w), e, "width {w}");
        }
        assert_eq!(values_per_word(11), 0);
        assert_eq!(values_per_word(0), 0);
    }

    #[test]
    fn known_layout_three_bits() {
        let bytes = pack(&[1, 2, 3, 4, 5], 3).unwrap();
        assert_eq!(bytes.len(), 8);
        let w = u64::from_le_bytes(bytes[..8].try_into().unwrap());
        assert_eq!(w, 0b101_100_011_010_001);
        assert_eq!(unpack(&bytes, 3, 5), vec![1, 2, 3, 4, 5]);
    }

    #[test]
    fn values_do_not_straddle_words() {
        let vals = [0x1F_FFFF, 7, 0x10_0000, 9];
        let bytes = pack(&vals, 21).unwrap();
        assert_eq!(bytes.len(), 16);
        let w1 = u64::from_le_bytes(bytes[8..16].try_into().unwrap());
        assert_eq!(w1, 9);
        let w0 = u64::from_le_bytes(bytes[..8].try_into().unwrap());
        assert_eq!(w0 >> 63, 0, "top bit unused");
        assert_eq!(unpack(&bytes, 21, 4), vals.to_vec());
    }

    #[test]
    fn every_width_round_trips_through_the_reader() {
        for w in BIT_WIDTHS {
            let max = if w == 32 { u32::MAX } else { (1u32 << w) - 1 };
            let vals: Vec<u32> = (0..200u32)
                .map(|i| i.wrapping_mul(2_654_435_761) & max)
                .collect();
            let bytes = pack(&vals, w).unwrap();
            assert_eq!(bytes.len() / 8, words_needed(vals.len(), w).unwrap());
            assert_eq!(unpack(&bytes, w, vals.len() as u64), vals, "width {w}");
        }
    }

    #[test]
    fn rejects_bad_input() {
        assert_eq!(pack(&[1], 11), None);
        assert_eq!(pack(&[8], 3), None);
        assert_eq!(words_needed(3, 0), None);
        assert_eq!(width_for(0), 1);
        assert_eq!(width_for(1023), 10);
        assert_eq!(width_for(1024), 12);
        assert_eq!(width_for(70_000), 21);
        assert_eq!(width_for(u32::MAX), 32);
    }
}
