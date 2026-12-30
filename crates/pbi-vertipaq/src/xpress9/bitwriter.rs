// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
// Derived from Microsoft XPress9, dev/ese/src/_xpress9/Xpress9Misc.c and the bitstream and constant
// definitions of dev/ese/src/_xpress9/Xpress9Internal.h@7030fe7407615160e54d152e4ef704eede2fdd7e,
// Copyright (c) Microsoft Corporation. Licensed under the MIT License (LICENSE-MIT-microsoft-xpress9).

//! Encoder constants, `GET_MSB`, `HuffmanReverseMask` and the LSB-first bit writer that
//! replaces the reference library's `BIOWR_*` macros.

use super::error::Xpress9Error;

pub(crate) const HUFFMAN_CODEWORD_LENGTH_LIMIT: usize = 64;
pub(crate) const HUFFMAN_CODEWORD_LENGTH_BITS: u32 = 5;
pub(crate) const HUFFMAN_MAX_CODEWORD_LENGTH: usize = 27;

pub(crate) const HUFFMAN_ENCODED_TABLE_FILL: usize = HUFFMAN_MAX_CODEWORD_LENGTH + 1;
pub(crate) const HUFFMAN_ENCODED_TABLE_ZERO_REPT: usize = HUFFMAN_MAX_CODEWORD_LENGTH + 2;
pub(crate) const HUFFMAN_ENCODED_TABLE_PREV: usize = HUFFMAN_MAX_CODEWORD_LENGTH + 3;
pub(crate) const HUFFMAN_ENCODED_TABLE_ROW_0: usize = HUFFMAN_MAX_CODEWORD_LENGTH + 4;
pub(crate) const HUFFMAN_ENCODED_TABLE_ROW_1: usize = HUFFMAN_MAX_CODEWORD_LENGTH + 5;
pub(crate) const HUFFMAN_ENCODED_TABLE_SIZE: usize = HUFFMAN_MAX_CODEWORD_LENGTH + 6;
pub(crate) const HUFFMAN_ENCODED_TABLE_ZERO_REPT_MIN_COUNT: usize = 5;

pub(crate) const LZ77_MAX_MTF: usize = 4;
pub(crate) const LZ77_MAX_SHORT_LENGTH_LOG: u32 = 4;
pub(crate) const LZ77_MAX_SHORT_LENGTH: usize = 1 << LZ77_MAX_SHORT_LENGTH_LOG;
pub(crate) const LZ77_MAX_WINDOW_SIZE_LOG: usize = 24;
pub(crate) const LZ77_LONG_LENGTH_ALPHABET_SIZE: usize = 256;
pub(crate) const LZ77_MAX_LONG_LENGTH: usize =
    LZ77_LONG_LENGTH_ALPHABET_SIZE - LZ77_MAX_WINDOW_SIZE_LOG;
pub(crate) const LZ77_SHORT_SYMBOL_ALPHABET_SIZE: usize =
    256 + ((LZ77_MAX_WINDOW_SIZE_LOG + LZ77_MAX_MTF) << LZ77_MAX_SHORT_LENGTH_LOG);

/// `GET_MSB` on the value truncated to 32 bits; 0 (undefined upstream) is an error.
pub(crate) fn get_msb(value: u64) -> Result<u32, Xpress9Error> {
    let v = value as u32;
    if v == 0 {
        return Err(Xpress9Error::Internal("GET_MSB of zero"));
    }
    Ok(31 - v.leading_zeros())
}

const REVERSE_TABLE_LOG: u32 = 6;

/// The 6-bit reversal of each index (`s_uHuffmanBitReverseTable`).
const REVERSE_TABLE: [u8; 64] = {
    let mut t = [0u8; 64];
    let mut i = 0;
    while i < 64 {
        let mut r = 0u8;
        let mut b = 0;
        while b < 6 {
            if (i >> b) & 1 != 0 {
                r |= 1 << (5 - b);
            }
            b += 1;
        }
        t[i] = r;
        i += 1;
    }
    t
};

fn reverse6(index: u64) -> u64 {
    u64::from(REVERSE_TABLE[(index & ((1 << REVERSE_TABLE_LOG) - 1)) as usize])
}

/// `HuffmanReverseMask`: reverses the `bits` low bits of `mask`, six bits at a time.
pub(crate) fn huffman_reverse_mask(mut mask: u64, mut bits: u32) -> u64 {
    let mut reversed: u64 = 0;
    while bits >= REVERSE_TABLE_LOG {
        reversed = (reversed << REVERSE_TABLE_LOG).wrapping_add(reverse6(mask));
        mask >>= REVERSE_TABLE_LOG;
        bits -= REVERSE_TABLE_LOG;
    }
    if bits != 0 {
        reversed = (reversed << REVERSE_TABLE_LOG).wrapping_add(reverse6(mask));
        reversed >>= REVERSE_TABLE_LOG - bits;
    }
    reversed
}

/// LSB-first bit writer (`BIOWR_*`) appending to a byte vector.
#[derive(Debug, Default)]
pub(crate) struct BitWriter {
    out: Vec<u8>,
    acc: u64,
    nbits: u32,
}

/// A saved writer position, used to undo a trial encoding.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BitWriterMark {
    len: usize,
    acc: u64,
    nbits: u32,
}

impl BitWriter {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Reserves room for a total of `bits` written bits, so that writing them does not
    /// allocate.
    pub(crate) fn reserve_total_bits(&mut self, bits: u64) -> Result<(), Xpress9Error> {
        let bytes =
            usize::try_from(bits.div_ceil(8)).map_err(|_| Xpress9Error::OutOfMemory(bits))?;
        let additional = bytes.saturating_sub(self.out.len());
        self.out
            .try_reserve(additional)
            .map_err(|_| Xpress9Error::OutOfMemory(additional as u64))
    }

    /// `BIOWR (value, n)` for `n <= 32`. Like the reference library this adds (rather than
    /// ORs) the value into the shift register.
    #[inline]
    pub(crate) fn write(&mut self, value: u64, n: u32) {
        self.acc = self.acc.wrapping_add(value << self.nbits);
        self.nbits += n;
        while self.nbits >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.nbits -= 8;
        }
    }

    /// `HUFFMAN_WRITE_SYMBOL`: `packed` is `(codeword << 5) | length`.
    #[inline]
    pub(crate) fn write_symbol(&mut self, packed: u32) {
        let len = packed & ((1 << HUFFMAN_CODEWORD_LENGTH_BITS) - 1);
        self.write(u64::from(packed >> HUFFMAN_CODEWORD_LENGTH_BITS), len);
    }

    /// Total number of bits written so far.
    #[inline]
    pub(crate) fn bit_position(&self) -> u64 {
        (self.out.len() as u64) * 8 + u64::from(self.nbits)
    }

    pub(crate) fn mark(&self) -> BitWriterMark {
        BitWriterMark {
            len: self.out.len(),
            acc: self.acc,
            nbits: self.nbits,
        }
    }

    pub(crate) fn restore(&mut self, mark: BitWriterMark) {
        self.out.truncate(mark.len);
        self.acc = mark.acc;
        self.nbits = mark.nbits;
    }

    /// `BIOWR_FLUSH`: pads the last byte with zero bits and returns the bytes.
    pub(crate) fn finish(mut self) -> Vec<u8> {
        if self.nbits != 0 {
            self.out.push(self.acc as u8);
        }
        self.out
    }

    /// Overwrites the `word_index`-th little-endian `u32` of `bytes` (the block header).
    pub(crate) fn patch_u32(
        bytes: &mut [u8],
        word_index: usize,
        value: u32,
    ) -> Result<(), Xpress9Error> {
        let start = word_index
            .checked_mul(4)
            .ok_or(Xpress9Error::Internal("header word index"))?;
        bytes
            .get_mut(start..start.saturating_add(4))
            .ok_or(Xpress9Error::Internal("header word out of range"))?
            .copy_from_slice(&value.to_le_bytes());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xpress9::bitreader::BitReader;

    #[test]
    fn reverse_mask() {
        assert_eq!(huffman_reverse_mask(0b1, 1), 0b1);
        assert_eq!(huffman_reverse_mask(0b011, 3), 0b110);
        assert_eq!(
            huffman_reverse_mask(0b0_000000_000011, 13),
            0b1_100000_000000
        );
        for bits in 1..=27u32 {
            for v in [0u64, 1, 5, (1 << bits) - 1, (1 << bits) / 3] {
                let expected = (v.reverse_bits() >> (64 - bits)) & ((1 << bits) - 1);
                assert_eq!(huffman_reverse_mask(v, bits), expected, "v={v} bits={bits}");
            }
        }
    }

    #[test]
    fn msb() {
        assert!(get_msb(0).is_err());
        assert_eq!(get_msb(1).unwrap(), 0);
        assert_eq!(get_msb(0x8000_0000).unwrap(), 31);
        assert_eq!(get_msb(0x1_0000_0003).unwrap(), 1, "truncated to 32 bits");
    }

    #[test]
    fn writes_what_the_decoder_reads() {
        let mut w = BitWriter::new();
        w.write(0b101, 3);
        w.write(0x1234_5678, 32);
        w.write(1, 1);
        let mark = w.mark();
        w.write(0x55, 8);
        w.restore(mark);
        w.write(0x7F_FFFF, 23);
        assert_eq!(w.bit_position(), 59);
        let bytes = w.finish();
        let mut r = BitReader::new(&bytes);
        assert_eq!(r.read(3), 0b101);
        assert_eq!(r.read(32), 0x1234_5678);
        assert_eq!(r.read(1), 1);
        assert_eq!(r.read(23), 0x7F_FFFF);
        assert_eq!(r.read(5), 0);
    }
}
