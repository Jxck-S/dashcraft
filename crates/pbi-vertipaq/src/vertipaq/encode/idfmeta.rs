// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
// Source: crates/vertipaq/src/idfmeta.rs (`ColumnMeta::to_bytes`).

//! `.idfmeta` serializer, the inverse of [`parse_idfmeta`](crate::vertipaq::parse_idfmeta).
//!
//! The `CSDOs` entries are written as `offset` (byte offset of the block's `u64` size field in
//! the `.idf`) then `words` (the block's size in 8-byte words), the order observed in
//! engine-written files. The reader's [`SegmentDataObject`](crate::vertipaq::idfmeta::SegmentDataObject)
//! names the two fields the other way round (`size` holds the offset).

use crate::vertipaq::idfmeta::{HYBRID_RLE_CLASS, SegmentMeta};

const CP_OPEN: &[u8] = b"<1:CP\0";
const CP_CLOSE: &[u8] = b"CP:1>\0";
const CS_OPEN: &[u8] = b"<1:CS\0";
const CS_CLOSE: &[u8] = b"CS:1>\0";
const SS_OPEN: &[u8] = b"<1:SS\0";
const SS_CLOSE: &[u8] = b"SS:1>\0";
const SDOS_OPEN: &[u8] = b"<1:SDOs\0";
const SDOS_CLOSE: &[u8] = b"SDOs:1>\0";
const CSDOS_OPEN: &[u8] = b"<1:CSDOs\0";
const CSDOS_CLOSE: &[u8] = b"CSDOs:1>\0";

/// A block of the `.idf`: `{u64 words, words × 8 bytes}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Block {
    /// Byte offset of the block's `u64` size field.
    pub offset: u64,
    /// Size in 8-byte words.
    pub words: u64,
}

/// The blocks of one segment: the primary block and, for hybrid segments, the sub-segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SegmentBlocks {
    pub primary: Block,
    pub sub: Option<Block>,
}

/// Serializes `segments` and their `blocks` (one entry per segment) to `.idfmeta` bytes.
pub(crate) fn write_idfmeta(segments: &[SegmentMeta], blocks: &[SegmentBlocks]) -> Vec<u8> {
    let mut out = Vec::with_capacity(16 + segments.len() * 300);
    out.extend_from_slice(CP_OPEN);
    out.extend_from_slice(&(segments.len() as u64).to_le_bytes());
    for s in segments {
        out.extend_from_slice(CS_OPEN);
        out.extend_from_slice(&s.records.to_le_bytes());
        out.extend_from_slice(&s.base_id.to_le_bytes());
        out.extend_from_slice(&s.compression_class.to_le_bytes());
        out.extend_from_slice(&s.sub_compression_class.to_le_bytes());
        if s.compression_class == HYBRID_RLE_CLASS {
            let r = s.rle.unwrap_or_default();
            out.extend_from_slice(&r.bookmark_bits.to_le_bytes());
            out.extend_from_slice(&r.storage_alloc_size.to_le_bytes());
            out.extend_from_slice(&r.storage_used_size.to_le_bytes());
            out.push(u8::from(r.segment_needs_resizing));
        }
        out.extend_from_slice(&s.first_run_value.to_le_bytes());
        let st = &s.stats;
        out.extend_from_slice(SS_OPEN);
        out.extend_from_slice(&st.distinct_states.to_le_bytes());
        out.extend_from_slice(&st.min_data_id.to_le_bytes());
        out.extend_from_slice(&st.max_data_id.to_le_bytes());
        out.extend_from_slice(&st.original_min_segment_data_id.to_le_bytes());
        out.extend_from_slice(&st.rle_sort_order.to_le_bytes());
        out.extend_from_slice(&st.row_count.to_le_bytes());
        out.push(u8::from(st.has_nulls));
        out.extend_from_slice(&st.rle_runs.to_le_bytes());
        out.extend_from_slice(&st.others_rle_runs.to_le_bytes());
        out.extend_from_slice(SS_CLOSE);
        match &s.subsegment {
            Some(sub) => {
                out.push(1);
                out.extend_from_slice(CS_OPEN);
                out.extend_from_slice(&sub.records.to_le_bytes());
                out.extend_from_slice(&sub.base_id.to_le_bytes());
                out.push(0);
                out.extend_from_slice(CS_CLOSE);
            }
            None => out.push(0),
        }
        out.extend_from_slice(CS_CLOSE);
    }
    out.extend_from_slice(CP_CLOSE);
    out.extend_from_slice(SDOS_OPEN);
    for (s, b) in segments.iter().zip(blocks) {
        out.extend_from_slice(CSDOS_OPEN);
        out.extend_from_slice(&b.primary.offset.to_le_bytes());
        out.extend_from_slice(&b.primary.words.to_le_bytes());
        if s.subsegment.is_some() {
            let sub = b.sub.unwrap_or_default();
            out.extend_from_slice(CSDOS_OPEN);
            out.extend_from_slice(&sub.offset.to_le_bytes());
            out.extend_from_slice(&sub.words.to_le_bytes());
            out.extend_from_slice(CSDOS_CLOSE);
        }
        out.extend_from_slice(CSDOS_CLOSE);
    }
    out.extend_from_slice(SDOS_CLOSE);
    out
}
