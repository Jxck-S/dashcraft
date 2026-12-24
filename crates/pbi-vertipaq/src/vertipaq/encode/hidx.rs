// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
// Source: crates/vertipaq/src/encode/hidx.rs.

//! `.hidx` writer ([MS-XLDM] §2.3.3): the hash index of a value-encoded column.
//!
//! Engine-written files hold one entry per distinct data id, the blank id 2 included when
//! the column has blanks: hash = the data id, key = its rank in ascending id order (so the
//! blank, when present, has key 0), bin = the [MS-XLDM] §2.3.3.1.3 multiplicative hash of
//! the id (the top `log2(bins)` bits of `id × 0x12B9B6A5` mod 2^32), entries in key order
//! within a bin, bins of 6 local entries, the statistics flag set with all statistics zero
//! and an empty 8-byte histogram.
//!
//! Bin count (observed on engine-written files of 3 to 1 000 000 entries): the smallest power
//! of two, at least 16, with `entries ≤ 4.5 × bins` (6 locals at a 0.75 load factor). A bin's
//! `count` is the number of entries that hash to it; when it exceeds 6, the extra entries go
//! to the overflow list, bin by bin in bin order (key order within a bin).

use crate::vertipaq::VertipaqError;

const LOCAL_ENTRIES: usize = 6;
const MIN_BINS: usize = 16;
const BIN_SIZE: u32 = 16 + 8 * LOCAL_ENTRIES as u32;
/// Multiplier of the [MS-XLDM] §2.3.3.1.3 hash.
const MAGIC: u32 = 0x12B9_B6A5;
const MAX_BINS: usize = 1 << 31;

/// Bin of `key` in a table of `bins` bins (a power of two, at least 16).
fn bin_of(key: u32, bins: usize) -> usize {
    let bits = bins.trailing_zeros().min(32);
    key.wrapping_mul(MAGIC).checked_shr(32 - bits).unwrap_or(0) as usize
}

fn too_large(records: usize) -> VertipaqError {
    VertipaqError::LimitExceeded {
        what: "hash index entries",
        value: records as u64,
        limit: (MAX_BINS as u64) * 9 / 2,
    }
}

/// Bins of a hash index of `records` entries: grow (from 16) while the load is above 4.5.
fn bins_for(records: usize) -> Result<usize, VertipaqError> {
    let mut bins = MIN_BINS;
    while records.saturating_mul(2) > bins.saturating_mul(9) {
        if bins >= MAX_BINS {
            return Err(too_large(records));
        }
        bins *= 2;
    }
    Ok(bins)
}

/// Builds the hash index of the distinct ids of `ids` (blank included).
pub(super) fn write(ids: &[u32]) -> Result<Vec<u8>, VertipaqError> {
    let mut keys: Vec<u32> = ids.to_vec();
    keys.sort_unstable();
    keys.dedup();
    let records = keys.len();
    let bins = bins_for(records)?;
    let mut table: Vec<Vec<(u32, u32)>> = vec![Vec::new(); bins];
    for (rank, &id) in keys.iter().enumerate() {
        let entry = (id, u32::try_from(rank).map_err(|_| too_large(records))?);
        if let Some(bin) = table.get_mut(bin_of(id, bins)) {
            bin.push(entry);
        }
    }
    let overflow: Vec<(u32, u32)> = table
        .iter()
        .flat_map(|bin| bin.iter().skip(LOCAL_ENTRIES).copied())
        .collect();
    let mut out = Vec::with_capacity(
        109usize
            .saturating_add(bins.saturating_mul(BIN_SIZE as usize))
            .saturating_add(overflow.len().saturating_mul(8)),
    );
    out.extend_from_slice(&(-1i32).to_le_bytes());
    out.extend_from_slice(&8u32.to_le_bytes());
    out.extend_from_slice(&BIN_SIZE.to_le_bytes());
    out.extend_from_slice(&(LOCAL_ENTRIES as u32).to_le_bytes());
    out.extend_from_slice(&(bins as u64).to_le_bytes());
    out.extend_from_slice(&(records as i64).to_le_bytes());
    out.extend_from_slice(&((bins - 1) as i64).to_le_bytes());
    out.push(1); // statistics present, all zero
    out.extend_from_slice(&[0u8; 7 * 8]);
    out.extend_from_slice(&8u32.to_le_bytes());
    for bin in &table {
        out.extend_from_slice(&0u64.to_le_bytes()); // chain
        let count = u32::try_from(bin.len()).map_err(|_| too_large(records))?;
        out.extend_from_slice(&count.to_le_bytes());
        for k in 0..LOCAL_ENTRIES {
            let (hash, key) = bin.get(k).copied().unwrap_or((0, 0));
            out.extend_from_slice(&hash.to_le_bytes());
            out.extend_from_slice(&key.to_le_bytes());
        }
        out.extend_from_slice(&0u32.to_le_bytes()); // padding
    }
    out.extend_from_slice(&(overflow.len() as u64).to_le_bytes());
    for (hash, key) in overflow {
        out.extend_from_slice(&hash.to_le_bytes());
        out.extend_from_slice(&key.to_le_bytes());
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A parsed hash index (test-only reader; the crate has no `.hidx` reader yet).
    #[derive(Debug)]
    pub(crate) struct Parsed {
        pub bins: u64,
        pub records: i64,
        /// `(count, local entries)` per bin.
        pub table: Vec<(u32, Vec<(u32, u32)>)>,
        pub overflow: Vec<(u32, u32)>,
    }

    impl Parsed {
        /// Every used `(hash, key)`: the locals of each bin, then the overflow list.
        pub(crate) fn entries(&self) -> Vec<(u32, u32)> {
            let mut out: Vec<(u32, u32)> = self
                .table
                .iter()
                .flat_map(|(count, locals)| locals.iter().take(*count as usize).copied())
                .collect();
            out.extend(&self.overflow);
            out
        }
    }

    pub(crate) fn parse(b: &[u8]) -> Parsed {
        let u32_at = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        let u64_at = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
        assert_eq!(i32::from_le_bytes(b[0..4].try_into().unwrap()), -1);
        assert_eq!((u32_at(4), u32_at(8), u32_at(12)), (8, 64, 6));
        let bins = u64_at(16);
        let records = u64_at(24) as i64;
        assert_eq!(u64_at(32), bins - 1);
        assert_eq!(b[40], 1);
        assert_eq!(u32_at(97), 8);
        let mut at = 101;
        let mut table = Vec::new();
        for _ in 0..bins {
            assert_eq!(u64_at(at), 0);
            let count = u32_at(at + 8);
            let locals = (0..6)
                .map(|k| (u32_at(at + 12 + 8 * k), u32_at(at + 16 + 8 * k)))
                .collect();
            table.push((count, locals));
            at += 64;
        }
        let n = u64_at(at) as usize;
        at += 8;
        let overflow = (0..n)
            .map(|i| (u32_at(at + 8 * i), u32_at(at + 8 * i + 4)))
            .collect();
        assert_eq!(at + 8 * n, b.len());
        Parsed {
            bins,
            records,
            table,
            overflow,
        }
    }

    #[test]
    fn bins_follow_the_spec_hash() {
        assert_eq!(bin_of(3, 16), 3);
        assert_eq!(bin_of(6, 16), 7);
        assert_eq!(bin_of(14, 16), 0);
        assert!(bin_of(u32::MAX, 1 << 20) < 1 << 20);
    }

    #[test]
    fn bins_grow_at_a_load_of_four_and_a_half() {
        // (entries, bins) pairs of engine-written files
        for (records, bins) in [
            (3, 16),
            (52, 16),
            (13_335, 4096),
            (17_144, 4096),
            (18_183, 4096),
            (18_668, 8192),
            (20_000, 8192),
            (99_991, 32_768),
            (500_001, 131_072),
            (1_000_000, 262_144),
        ] {
            assert_eq!(bins_for(records).unwrap(), bins, "{records} entries");
        }
    }

    #[test]
    fn full_bins_spill_to_the_overflow_list_in_bin_order() {
        let ids: Vec<u32> = (3..18_186).collect();
        let h = parse(&write(&ids).unwrap());
        assert_eq!(h.bins, 4096);
        assert!(!h.overflow.is_empty());
        let spilled: u64 = h
            .table
            .iter()
            .map(|(c, _)| u64::from(c.saturating_sub(6)))
            .sum();
        assert_eq!(spilled, h.overflow.len() as u64);
        let order: Vec<(usize, u32)> = h
            .overflow
            .iter()
            .map(|&(hash, key)| (bin_of(hash, 4096), key))
            .collect();
        let mut sorted = order.clone();
        sorted.sort_unstable();
        assert_eq!(order, sorted);
        assert_eq!(h.entries().len(), 18_183);
    }

    #[test]
    fn parses_back() {
        let ids: Vec<u32> = (3..2000).chain([2, 2, 7]).collect();
        let h = parse(&write(&ids).unwrap());
        assert_eq!(h.records, 1998, "1997 values and the blank");
        let entries = h.entries();
        let mut keys: Vec<u32> = entries.iter().map(|e| e.1).collect();
        keys.sort_unstable();
        assert_eq!(keys, (0..1998).collect::<Vec<_>>());
        assert!(entries.contains(&(2, 0)), "blank first");
        for &(hash, _) in &entries {
            let bin = bin_of(hash, h.bins as usize);
            let (count, locals) = &h.table[bin];
            assert!(
                locals.contains(&(hash, entries.iter().find(|e| e.0 == hash).unwrap().1))
                    || *count > 6
            );
        }
    }
}
