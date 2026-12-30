// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
// Source: crates/vertipaq/src/system/mod.rs.

//! Engine system tables that VertiPaq keeps next to user data ([MS-XLDM] §2.4), written as
//! the engine writes them (`FORMAT-NOTES.md` §7.9):
//!
//! - `H$<table>$<column>`: the attribute hierarchy of a column: `POS_TO_ID` (data ids in
//!   sort order) and, for hash-encoded columns, `ID_TO_POS` (sort position of each data id).
//!   Built by [`build_attribute_hierarchy`].
//! - `R$<table>$<relationship>`: the relationship index of the "from" table: for each data
//!   id of the from column, the row of the "to" table holding the same key. Built by
//!   [`build_relationship_index`].
//! - `U$<table>$<hierarchy>`: the node table of a user hierarchy: `MULTI_LEVEL_ID`,
//!   `PARENT_POS`, `FIRST_CHILD_POS`, `CHILD_COUNT`. Built by [`build_user_hierarchy`].
//!
//! Each builder returns a [`SystemTableData`]: the stored column vectors plus the segment
//! layout. [`SystemTableData::encode`] turns a column into its `.idf` / `.idfmeta` bytes
//! (system tables use plain `XMRENoSplit` bit packing, never hybrid RLE). The caller names
//! the files and writes the metadata rows.

mod attribute;
mod collation;
mod relationship;
mod user_hierarchy;
mod word_sort;

pub use attribute::{
    AttributeHierarchy, AttributeHierarchyOptions, build_attribute_hierarchy,
    build_attribute_hierarchy_with, compare_values,
};
pub use collation::{Collation, EquivalenceKey, TextEquivalence, TextStorage};
pub use relationship::{RelationshipIndex, build_relationship_index};
pub use user_hierarchy::{UserHierarchy, UserHierarchyLevel, build_user_hierarchy};

use super::encode::CellValue;
use super::encode::bitpack;
use super::encode::idfmeta::{Block, SegmentBlocks, write_idfmeta};
use super::idfmeta::{NO_SPLIT_CLASS_BASE, NULL_DATA_ID, SegmentMeta, SegmentStats};

/// Cap on the rows of one system table built here: at most the rows of a column the
/// reader accepts ([`DecodeLimits::DEFAULT`](crate::vertipaq::DecodeLimits::DEFAULT),
/// 2^28). The values come from columns already in memory.
pub const MAX_SYSTEM_ROWS: usize = 1 << 28;

/// Data id of the blank value.
pub const BLANK_DATA_ID: u32 = NULL_DATA_ID;

/// `sub_compression_class` of a plain bit-packed segment (observed 1).
const NO_SUB_COMPRESSION: u32 = 1;

/// Errors of the system-table builders.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum SystemTableError {
    /// A data id is listed twice.
    #[error("data id {0} appears twice")]
    DuplicateDataId(u32),
    /// Data ids 0 and 1 are never column values.
    #[error("data id {0} is reserved (ids 0 and 1 are never column values)")]
    ReservedDataId(u32),
    /// Too many rows for a system table.
    #[error("too many rows for a system table ({0})")]
    TooManyRows(usize),
    /// The levels of a user hierarchy have different row counts (or values and data ids of
    /// a column differ in length).
    #[error(
        "the levels of a user hierarchy (or the values and data ids of a column) have different row counts"
    )]
    LevelLengthMismatch,
    /// A user hierarchy without levels.
    #[error("a user hierarchy needs at least one level")]
    NoLevels,
    /// A level's data id has no position in its attribute hierarchy.
    #[error("data id {0} is not a member of the level's attribute hierarchy")]
    UnknownMember(u32),
    /// A value does not fit the stored column.
    #[error("value {0} does not fit the stored column")]
    ValueOverflow(i64),
    /// Blank values must use data id 2 and only blank values may.
    #[error("data id {0}: blank values must use data id 2 and only blank values may")]
    BlankMismatch(u32),
    /// No column at that index.
    #[error("no system column at index {0}")]
    NoSuchColumn(usize),
}

/// Which kind of system table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemTableKind {
    /// `H$`: attribute hierarchy.
    AttributeHierarchy,
    /// `R$`: relationship index.
    RelationshipIndex,
    /// `U$`: user hierarchy.
    UserHierarchy,
}

impl SystemTableKind {
    /// Table-name prefix (`H$`, `R$`, `U$`).
    pub fn prefix(self) -> &'static str {
        match self {
            SystemTableKind::AttributeHierarchy => "H$",
            SystemTableKind::RelationshipIndex => "R$",
            SystemTableKind::UserHierarchy => "U$",
        }
    }

    /// Observed `TableStorage.Settings` of the system table.
    pub fn table_storage_settings(self) -> i64 {
        match self {
            SystemTableKind::AttributeHierarchy => 4,
            SystemTableKind::RelationshipIndex => 2,
            SystemTableKind::UserHierarchy => 5,
        }
    }

    /// Observed `TableStorage.Version`.
    pub fn table_storage_version(self) -> i64 {
        match self {
            SystemTableKind::AttributeHierarchy => 1,
            _ => 0,
        }
    }

    /// Observed `SegmentMapStorage.Type` of the system partition.
    pub fn segment_map_type(self) -> i64 {
        match self {
            SystemTableKind::AttributeHierarchy => 2,
            _ => 3,
        }
    }
}

/// One stored column of a system table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemColumn {
    /// Column name (`POS_TO_ID`, `ID_TO_POS`, `INDEX`, `MULTI_LEVEL_ID`, …).
    pub name: &'static str,
    /// Stored values, one per record. The logical value is `stored + base`.
    pub values: Vec<u32>,
    /// `−1` for columns whose logical value can be `−1` (stored with a +1 bias), else 0.
    pub base: i64,
    /// Bit width of the `XMRENoSplit` packing.
    pub width: u8,
    /// Observed `ColumnStorage.Settings` of this column.
    pub storage_settings: i64,
    /// Observed `ColumnStorage.BinaryCharacters` (10240 on user-hierarchy columns, else 0).
    pub binary_characters: i64,
}

impl SystemColumn {
    fn new(name: &'static str, values: Vec<u32>, base: i64, width: u8, settings: i64) -> Self {
        SystemColumn {
            name,
            values,
            base,
            width,
            storage_settings: settings,
            binary_characters: 0,
        }
    }

    /// Logical values (`stored + base`).
    pub fn logical_values(&self) -> Vec<i64> {
        self.values
            .iter()
            .map(|&v| i64::from(v) + self.base)
            .collect()
    }

    /// `first_run_value` written in every segment of the `.idfmeta` (the base as `u32`).
    pub fn first_run_value(&self) -> u32 {
        if self.base < 0 { u32::MAX } else { 0 }
    }
}

/// A system table ready to be encoded: its columns and segment layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemTableData {
    /// The kind of table.
    pub kind: SystemTableKind,
    /// The stored columns, in the engine's order.
    pub columns: Vec<SystemColumn>,
    /// `SegmentMapStorage.RecordsPerSegment` (≥ 1).
    pub records_per_segment: u64,
}

/// The encoded files of one system column.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct EncodedSystemColumn {
    /// `.idf` bytes.
    pub idf: Vec<u8>,
    /// `.idfmeta` bytes.
    pub idfmeta: Vec<u8>,
    /// Segments written (`SegmentStorage.SegmentCount`).
    pub segment_count: u64,
}

impl SystemTableData {
    /// `SegmentMapStorage.RecordCount`: records of the (single) partition.
    pub fn record_count(&self) -> u64 {
        self.columns.first().map_or(0, |c| c.values.len() as u64)
    }

    /// `SegmentMapStorage.SegmentCount`.
    pub fn segment_count(&self) -> u64 {
        self.record_count()
            .div_ceil(self.records_per_segment.max(1))
            .max(1)
    }

    /// The column called `name`.
    pub fn column(&self, name: &str) -> Option<&SystemColumn> {
        self.columns.iter().find(|c| c.name == name)
    }

    /// Encodes column `index` as `.idf` + `.idfmeta` (one `XMRENoSplit` block per segment).
    pub fn encode(&self, index: usize) -> Result<EncodedSystemColumn, SystemTableError> {
        let column = self
            .columns
            .get(index)
            .ok_or(SystemTableError::NoSuchColumn(index))?;
        encode_system_column(column, self.records_per_segment)
    }
}

/// Encodes one system column split into segments of `records_per_segment` values.
pub fn encode_system_column(
    column: &SystemColumn,
    records_per_segment: u64,
) -> Result<EncodedSystemColumn, SystemTableError> {
    let per_segment = usize::try_from(records_per_segment.max(1))
        .map_err(|_| SystemTableError::TooManyRows(usize::MAX))?;
    check_rows(column.values.len())?;
    let per_word = bitpack::values_per_word(column.width);
    if per_word == 0 {
        return Err(SystemTableError::ValueOverflow(i64::from(column.width)));
    }
    let mut idf = Vec::new();
    let mut segments = Vec::new();
    let mut blocks = Vec::new();
    let chunks: Vec<&[u32]> = if column.values.is_empty() {
        vec![&[]]
    } else {
        column.values.chunks(per_segment).collect()
    };
    for chunk in chunks {
        let mut block = bitpack::pack(chunk, column.width).ok_or_else(|| {
            let max = chunk.iter().copied().max().unwrap_or(0);
            SystemTableError::ValueOverflow(i64::from(max))
        })?;
        // The engine allocates room for one more value than it stores.
        let words = (chunk.len() + 1).div_ceil(per_word);
        block.resize(words * 8, 0);
        let offset = idf.len() as u64;
        idf.extend_from_slice(&(words as u64).to_le_bytes());
        idf.extend_from_slice(&block);
        blocks.push(SegmentBlocks {
            primary: Block {
                offset,
                words: words as u64,
            },
            sub: None,
        });
        segments.push(SegmentMeta {
            records: chunk.len() as u64,
            base_id: 0,
            compression_class: NO_SPLIT_CLASS_BASE + u32::from(column.width),
            sub_compression_class: NO_SUB_COMPRESSION,
            rle: None,
            first_run_value: column.first_run_value(),
            stats: SegmentStats {
                distinct_states: 0,
                min_data_id: BLANK_DATA_ID,
                max_data_id: BLANK_DATA_ID,
                original_min_segment_data_id: BLANK_DATA_ID,
                rle_sort_order: -1,
                row_count: 0,
                has_nulls: false,
                rle_runs: 0,
                others_rle_runs: 0,
            },
            subsegment: None,
        });
    }
    Ok(EncodedSystemColumn {
        idfmeta: write_idfmeta(&segments, &blocks),
        idf,
        segment_count: segments.len() as u64,
    })
}

/// Stores logical values `v ≥ −1` as `v + 1` (`INDEX`, `PARENT_POS`, … columns).
fn biased(values: impl IntoIterator<Item = i64>) -> Result<Vec<u32>, SystemTableError> {
    values
        .into_iter()
        .map(|v| {
            v.checked_add(1)
                .and_then(|s| u32::try_from(s).ok())
                .ok_or(SystemTableError::ValueOverflow(v))
        })
        .collect()
}

fn check_rows(n: usize) -> Result<(), SystemTableError> {
    if n > MAX_SYSTEM_ROWS {
        Err(SystemTableError::TooManyRows(n))
    } else {
        Ok(())
    }
}

/// The distinct data ids of a column (one per row, as returned by
/// [`encode_column_with_ids`](crate::vertipaq::encode_column_with_ids)) with their values, in
/// first-seen order: the input of [`build_attribute_hierarchy`] and the `from` side of
/// [`build_relationship_index`]. Of rows sharing an id, the first one's value is kept.
pub fn distinct_members(
    values: &[CellValue],
    data_ids: &[u32],
) -> Result<Vec<(u32, CellValue)>, SystemTableError> {
    if values.len() != data_ids.len() {
        return Err(SystemTableError::LevelLengthMismatch);
    }
    check_rows(values.len())?;
    let mut seen = std::collections::HashSet::new();
    Ok(data_ids
        .iter()
        .zip(values)
        .filter(|(id, _)| seen.insert(**id))
        .map(|(id, v)| (*id, v.clone()))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vertipaq::idf::Unpacker;
    use crate::vertipaq::idfmeta::{SegmentEncoding, parse_idfmeta};

    /// The stored values of every segment, read back with the reader's `.idfmeta` parser and
    /// bit unpacker (plain bit-packed system segments hold the values themselves).
    fn read_back(files: &EncodedSystemColumn) -> Vec<u32> {
        let meta = parse_idfmeta(&files.idfmeta).unwrap();
        let objects = meta.data_objects.as_ref().unwrap();
        let mut out = Vec::new();
        for (segment, object) in meta.segments.iter().zip(objects) {
            let SegmentEncoding::BitPacked { bit_width } = segment.encoding() else {
                panic!("{:?}", segment.encoding());
            };
            // The reader names the offset field `size` (FORMAT-NOTES.md §7.8).
            let at = usize::try_from(object.size).unwrap();
            let words = u64::from_le_bytes(files.idf[at..at + 8].try_into().unwrap());
            assert_eq!(i64::try_from(words).unwrap(), object.offset);
            let block = &files.idf[at + 8..at + 8 + words as usize * 8];
            Unpacker::new(block, bit_width, 0)
                .unwrap()
                .extend(0, segment.records, &mut out)
                .unwrap();
        }
        out
    }

    #[test]
    fn segments_have_one_spare_value() {
        let column = SystemColumn::new("INDEX", vec![0, 1, 2, 3, 4, 5, 6], -1, 3, 3);
        // 21 values per word at 3 bits: 7 values + 1 spare fit one word.
        let files = encode_system_column(&column, 7).unwrap();
        assert_eq!(files.idf.len(), 16);
        assert_eq!(files.segment_count, 1);
        assert_eq!(read_back(&files), column.values);
        // 3 + 3 + 1 records in three segments.
        let files = encode_system_column(&column, 3).unwrap();
        assert_eq!(files.segment_count, 3);
        assert_eq!(files.idf.len(), 48);
        assert_eq!(read_back(&files), column.values);
        let meta = parse_idfmeta(&files.idfmeta).unwrap();
        assert!(meta.segments.iter().all(|s| s.first_run_value == u32::MAX
            && s.compression_class == NO_SPLIT_CLASS_BASE + 3
            && s.stats.min_data_id == 2
            && s.stats.rle_sort_order == -1));
    }

    #[test]
    fn empty_and_bad_columns() {
        let empty = SystemColumn::new("POS_TO_ID", Vec::new(), 0, 32, 7);
        let files = encode_system_column(&empty, 1).unwrap();
        assert_eq!(files.segment_count, 1);
        assert_eq!(files.idf, [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert!(read_back(&files).is_empty());
        let too_wide = SystemColumn::new("INDEX", vec![8], -1, 3, 3);
        assert_eq!(
            encode_system_column(&too_wide, 1),
            Err(SystemTableError::ValueOverflow(8))
        );
        let bad_width = SystemColumn::new("INDEX", vec![1], -1, 11, 3);
        assert_eq!(
            encode_system_column(&bad_width, 1),
            Err(SystemTableError::ValueOverflow(11))
        );
        let table = SystemTableData {
            kind: SystemTableKind::RelationshipIndex,
            columns: Vec::new(),
            records_per_segment: 1,
        };
        assert_eq!(table.encode(0), Err(SystemTableError::NoSuchColumn(0)));
        assert_eq!(biased([-2]), Err(SystemTableError::ValueOverflow(-2)));
        assert_eq!(biased([-1, 0, 4]), Ok(vec![0, 1, 5]));
    }
}
