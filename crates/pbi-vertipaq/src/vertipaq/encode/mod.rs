// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
// Source: crates/vertipaq/src/encode/mod.rs, crates/vertipaq/src/column.rs (CellValue, StorageType).

//! VertiPaq column encoder: the inverse of [`decode_column`](crate::vertipaq::decode_column).
//!
//! [`encode_column`] turns one column's values (all rows of one partition, in storage order)
//! into the bytes of its `.idf`, `.idfmeta`, `.dictionary` (hash encoding) and `.hidx` (value
//! encoding with a materialized attribute hierarchy), plus the [`ColumnStats`] that the
//! `metadata.sqlitedb` storage rows (`ColumnStorage`, `DictionaryStorage`,
//! `SegmentMapStorage`, `AttributeHierarchyStorage`) need. [`encode_row_number`] writes a
//! table's RowNumber column. The caller names the files and writes the metadata rows.
//!
//! The choices follow what Power BI Desktop writes (`FORMAT-NOTES.md` §7.8): dictionary ids in
//! first-occurrence order, hybrid RLE segments whose RLE entries are the runs of at least 64
//! equal ids, bit-packed sub-segments relative to the segment minimum (the null id when the
//! segment holds blanks), string pages of fewer than 2^19 units, Huffman-coded from 8 192
//! units, and 1 048 576-row segments. Every choice can be overridden through
//! [`EncodeOptions`]. The input is trusted (in-memory values) but every size and id is
//! checked: overflow and limits yield a [`VertipaqError`], never a panic.

pub(super) mod bitpack;
mod dictionary;
mod hidx;
mod huffman;
pub(super) mod idfmeta;
mod ids;
mod segments;
#[cfg(test)]
mod tests;

use arrow::array::{Array, AsArray};
use arrow::datatypes::{
    DataType as ArrowType, Date32Type, Decimal128Type, Float64Type, Int64Type, TimeUnit,
    TimestampMicrosecondType,
};
use pbi_model::DataType;

use super::convert::DECIMAL_SCALE;
use super::idfmeta::NULL_DATA_ID;
use super::{DecodeLimits, VertipaqError};
use crate::metadata::DictionaryEncoding;

pub use huffman::limited_code_lengths;

/// Default rows per segment (`SegmentMapStorage.RecordsPerSegment`): 2^20, the Power BI
/// Desktop default (Analysis Services uses 2^23).
pub const DEFAULT_SEGMENT_ROWS: u64 = 1 << 20;
/// Shortest run of equal ids that becomes an RLE entry ([MS-XLDM] §2.7.3.1: at least 64).
pub const DEFAULT_RLE_MIN_RUN: u32 = 64;
/// Fewest UTF-16 units (terminators included) of a page the engine compresses: pages of
/// 8 190 units or fewer were stored plain, pages of 8 192 or more Huffman-coded (probed on
/// engine-written dictionaries; 8 191 was not observed).
pub const COMPRESS_PAGE_UNITS: u64 = 8192;
/// Most UTF-16 units (terminators included) of one string page: engine pages hold fewer than
/// 2^19 units, and the next string would have reached 2^19 (113 full pages observed).
pub const MAX_PAGE_UNITS: u64 = (1 << 19) - 1;
/// In-memory `DictionaryStorage.Size` of a dictionary-less column (observed constant).
pub const VALUE_DICTIONARY_SIZE: u64 = 144;

/// One cell of a column to encode.
#[derive(Debug, Clone, PartialEq)]
pub enum CellValue {
    /// BLANK.
    Null,
    /// Int64 (also accepted for Double, and 0/1 for Boolean).
    Int(i64),
    /// Double (also accepted for DateTime, as OLE automation days).
    Real(f64),
    /// String.
    Text(String),
    /// Boolean.
    Bool(bool),
    /// OLE automation date: days since 1899-12-30, fraction = time of day.
    DateTime(f64),
    /// Fixed decimal (TOM `decimal`): the value times 10 000.
    Decimal(i64),
    /// Binary; stored as base64 text in a string dictionary, as the reader expects.
    Binary(Vec<u8>),
}

/// Physical value type (`DictionaryStorage.DataType`, TOM data-type codes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum StorageType {
    /// 6: 64-bit integers (also booleans and decimals).
    Long,
    /// 8: doubles (also dates).
    Real,
    /// 2: strings (also binary as base64).
    String,
}

impl StorageType {
    /// The `DictionaryStorage.DataType` code.
    pub fn code(self) -> i64 {
        match self {
            StorageType::Long => 6,
            StorageType::Real => 8,
            StorageType::String => 2,
        }
    }
}

/// Which encoding to use.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub enum EncodingRequest {
    /// Desktop's observed choice: value encoding for decimals (when the ids fit) and for
    /// int64 columns of at most 20 rows per distinct value (when the ids fit), hash encoding
    /// for everything else.
    #[default]
    Auto,
    /// Hash encoding with a `.dictionary`.
    Hash,
    /// Value encoding (integers, decimals and doubles). `params` forces `BaseId`/`Magnitude`;
    /// `None` derives them from the data (the smallest value gets id 3; Magnitude is
    /// `10^-k` for the largest `k` that divides every integer or decimal value, and `10^k`
    /// for the smallest `k` that makes every double an integer, as the engine writes them).
    Value {
        /// Forced `BaseId` and `Magnitude`.
        params: Option<ValueParams>,
    },
}

/// `DictionaryStorage.BaseId` and `Magnitude` of a value-encoded column.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ValueParams {
    /// `BaseId`: value = (data id + BaseId) / Magnitude.
    pub base_id: i64,
    /// `Magnitude`.
    pub magnitude: f64,
}

/// When string pages are Huffman-compressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum StringCompression {
    /// The engine's rule: compress a page that holds at least [`COMPRESS_PAGE_UNITS`] units
    /// and two distinct symbols.
    #[default]
    LargePages,
    /// Never.
    Never,
    /// Compress a page when that makes it smaller.
    WhenSmaller,
    /// Compress every non-empty page.
    Always,
}

/// Encoder options. `Default` reproduces Power BI Desktop's observed choices.
#[derive(Debug, Clone, PartialEq)]
pub struct EncodeOptions {
    /// Hash, value or automatic encoding.
    pub encoding: EncodingRequest,
    /// Hash encoding: values given ids first, in this order (e.g. the existing dictionary of
    /// a column being edited, so unchanged values keep their ids). Nulls and repeats are
    /// skipped; values of the data not listed here follow in first-occurrence order.
    pub dictionary_seed: Vec<CellValue>,
    /// Rows per segment (1 to `u32::MAX`).
    pub segment_rows: u64,
    /// Shortest run that is written as an RLE entry (≥ 1); shorter runs are bit-packed.
    pub rle_min_run: u32,
    /// When string pages are Huffman-compressed.
    pub string_compression: StringCompression,
    /// Largest number of UTF-16 units (terminators included) in one string page (default
    /// [`MAX_PAGE_UNITS`], as the engine).
    pub max_page_chars: u64,
    /// Write a `.hidx` for a value-encoded column (Desktop does when its attribute
    /// hierarchy is materialized, `AttributeHierarchyStorage.MaterializationType` 1).
    pub build_hidx: bool,
    /// Long dictionaries: always use 8-byte elements (else 4 bytes when every value fits).
    pub wide_long_dictionary: bool,
    /// `CS.base_id` of hybrid segments: observed 1 on calculated-table columns and 0 on
    /// calculated columns; meaning unknown.
    pub segment_base_id: u64,
    /// Cap on the rows of one column.
    pub max_rows: u64,
}

impl Default for EncodeOptions {
    fn default() -> Self {
        EncodeOptions {
            encoding: EncodingRequest::Auto,
            dictionary_seed: Vec::new(),
            segment_rows: DEFAULT_SEGMENT_ROWS,
            rle_min_run: DEFAULT_RLE_MIN_RUN,
            string_compression: StringCompression::LargePages,
            max_page_chars: MAX_PAGE_UNITS,
            build_hidx: true,
            wide_long_dictionary: false,
            segment_base_id: 1,
            max_rows: DecodeLimits::DEFAULT.max_rows,
        }
    }
}

/// The files of one encoded column partition and its statistics.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct EncodedColumn {
    /// `.idf` bytes.
    pub idf: Vec<u8>,
    /// `.idfmeta` bytes.
    pub idfmeta: Vec<u8>,
    /// `.dictionary` bytes (hash encoding with at least one value).
    pub dictionary: Option<Vec<u8>>,
    /// `.hidx` bytes (value encoding with [`EncodeOptions::build_hidx`]).
    pub hidx: Option<Vec<u8>>,
    /// What the metadata rows need.
    pub stats: ColumnStats,
}

/// What the metadata rows (`ColumnStorage`, `DictionaryStorage`, `SegmentMapStorage`,
/// `AttributeHierarchyStorage`) need to describe an encoded column.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ColumnStats {
    /// `DictionaryStorage.Type`: hash (1) or value (2); see [`ColumnStats::kind_code`].
    pub kind: DictionaryEncoding,
    /// `DictionaryStorage.DataType`.
    pub storage_type: StorageType,
    /// `DictionaryStorage.BaseId` (2 for hash encoding).
    pub base_id: i64,
    /// `DictionaryStorage.Magnitude` (0 for hash encoding).
    pub magnitude: f64,
    /// `DictionaryStorage.LastId`: `2 + dictionary length` (hash), 2 (value).
    pub last_id: u32,
    /// `DictionaryStorage.IsNullable`: blanks present (hash), always true (value).
    pub is_nullable: bool,
    /// `DictionaryStorage.IsUnique`: observed true only for hash-encoded columns with a 4-byte
    /// long dictionary whose rows are all distinct and non-blank.
    pub is_unique: bool,
    /// `DictionaryStorage.IsOperatingOn32`: 4-byte long dictionary.
    pub is_operating_on_32: bool,
    /// `DictionaryStorage.DictionaryFlags`: 3 for strings, else 0.
    pub dictionary_flags: i64,
    /// `DictionaryStorage.Size` where the in-memory size formula is known.
    pub dictionary_size: Option<u64>,
    /// Entries of the `.dictionary` (hash encoding), 0 otherwise.
    pub dictionary_len: u64,
    /// Longest string of a string dictionary, in UTF-16 units.
    pub longest_string: u64,
    /// Rows.
    pub rows: u64,
    /// Distinct non-blank values.
    pub distinct_values: u64,
    /// `max_data_id − min_data_id + 1` over non-blank ids (0 when there are none).
    pub id_range: u64,
    /// `ColumnStorage.Statistics_DistinctStates` as Desktop writes it: the distinct count;
    /// for value encoding with a `.hidx` the blank counts as a value, without a `.hidx` it is
    /// [`ColumnStats::id_range`].
    pub distinct_states: u64,
    /// Smallest non-blank id over the whole column (2 when there are none).
    pub min_data_id: u32,
    /// Largest non-blank id over the whole column (2 when there are none).
    pub max_data_id: u32,
    /// The column holds blanks.
    pub has_nulls: bool,
    /// `ColumnStorage.Statistics_OriginalMinSegmentDataID`: observed 2 on every column
    /// (0x8000_0000 on hash columns of only blanks), although value-encoded segments carry 3
    /// in their `.idfmeta`.
    pub original_min_segment_data_id: u32,
    /// `ColumnStorage.Statistics_XMType`: 0 long, 1 real, 2 string.
    pub xm_type: i64,
    /// `ColumnStorage.Statistics_DBType` (OLE DB type): 20 I8, 5 R8, 130 WSTR, 7 DATE,
    /// 6 CY, 11 BOOL, 128 BYTES (binary; not observed).
    pub db_type: i64,
    /// Rows per segment (`SegmentMapStorage.RecordsPerSegment`).
    pub records_per_segment: u64,
    /// One entry per segment, in order.
    pub segments: Vec<SegmentStatsOut>,
}

impl ColumnStats {
    /// `SegmentMapStorage.SegmentCount`.
    pub fn segment_count(&self) -> u64 {
        self.segments.len() as u64
    }

    /// `DictionaryStorage.Type`: 1 hash, 2 value.
    pub fn kind_code(&self) -> i64 {
        match self.kind {
            DictionaryEncoding::Hash => 1,
            DictionaryEncoding::Value => 2,
            DictionaryEncoding::None => 0,
            DictionaryEncoding::Other(code) => code,
        }
    }

    /// RLE entries over all segments (`ColumnStorage.Statistics_RLERuns` of a one-partition
    /// column; add the partitions' counts for a multi-partition one: the engine sums every
    /// segment of every partition).
    pub fn rle_runs(&self) -> u64 {
        self.segments
            .iter()
            .fold(0u64, |a, s| a.saturating_add(s.rle_runs))
    }

    /// Bit-packed entries over all segments (`ColumnStorage.Statistics_OthersRLERuns`, summed
    /// like [`ColumnStats::rle_runs`]).
    pub fn others_rle_runs(&self) -> u64 {
        self.segments
            .iter()
            .fold(0u64, |a, s| a.saturating_add(s.others_rle_runs))
    }
}

/// Per-segment facts (mirrors the `.idfmeta` `CS`/`SS` elements).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct SegmentStatsOut {
    /// Rows.
    pub records: u64,
    /// Smallest non-blank id (2 when there are none).
    pub min_data_id: u32,
    /// Largest non-blank id (2 when there are none).
    pub max_data_id: u32,
    /// `original_min_segment_data_id` of the segment.
    pub original_min_segment_data_id: u32,
    /// The segment holds blanks.
    pub has_nulls: bool,
    /// RLE entries.
    pub rle_runs: u64,
    /// Bit-packed entries.
    pub others_rle_runs: u64,
    /// Rows stored in the bit-packed sub-segment.
    pub bit_packed_rows: u64,
    /// `XMRENoSplit` width of the sub-segment (0 for XM123).
    pub bit_width: u8,
    /// RLE entries allocated in the primary block.
    pub rle_entries_allocated: u64,
}

/// Encodes a column. `values` are the rows of one partition in storage order; `logical` is
/// the column's TOM data type (String, Int64, Double, Decimal, DateTime, Boolean or Binary).
pub fn encode_column(
    values: &[CellValue],
    logical: &DataType,
    options: &EncodeOptions,
) -> Result<EncodedColumn, VertipaqError> {
    encode_column_with_ids(values, logical, options).map(|(column, _)| column)
}

/// [`encode_column`], also returning the data id of every row (storage order): the input of
/// the system tables ([`crate::vertipaq::system::distinct_members`],
/// [`crate::vertipaq::system::UserHierarchyLevel`]).
pub fn encode_column_with_ids(
    values: &[CellValue],
    logical: &DataType,
    options: &EncodeOptions,
) -> Result<(EncodedColumn, Vec<u32>), VertipaqError> {
    check_common(values.len() as u64, options)?;
    let mut assigned = ids::assign(values, logical, options)?;
    let value_encoded = assigned.kind == DictionaryEncoding::Value;
    let enc = segments::encode_hybrid(
        &assigned.ids,
        value_encoded,
        options.segment_rows,
        options.rle_min_run,
        options.segment_base_id,
    )?;
    // A hash-encoded column holding only blanks has no `.dictionary` (engine-written:
    // `DictionaryStorage.StorageFileID` 0).
    let only_blanks = !value_encoded && assigned.distinct == 0 && !values.is_empty();
    let dictionary = match &assigned.dictionary {
        Some(_) if only_blanks => None,
        Some(d) => Some(dictionary::write(d, options)?),
        None => None,
    };
    let hidx = if value_encoded && options.build_hidx {
        Some(hidx::write(&assigned.ids)?)
    } else {
        None
    };
    let stats = column_stats(
        &assigned,
        logical,
        dictionary.as_ref(),
        hidx.is_some(),
        enc.segments,
        options,
    );
    let ids = std::mem::take(&mut assigned.ids);
    Ok((
        EncodedColumn {
            idf: enc.idf,
            idfmeta: enc.idfmeta,
            dictionary: dictionary.map(|d| d.bytes),
            hidx,
            stats,
        },
        ids,
    ))
}

/// Encodes the RowNumber column of a table with `rows` rows: value encoding with
/// `BaseId` −3 and `Magnitude` 1 (row `i` has id `i + 3`), XM123 segments.
pub fn encode_row_number(
    rows: u64,
    options: &EncodeOptions,
) -> Result<EncodedColumn, VertipaqError> {
    encode_row_number_from(0, rows, options)
}

/// Encodes the RowNumber column of one partition of a multi-partition table: its rows are the
/// table's rows `first_row .. first_row + rows` (partitions in storage order), so its ids start
/// at `first_row + 3` (observed on engine-written tables of 2 and 3 partitions).
pub fn encode_row_number_from(
    first_row: u64,
    rows: u64,
    options: &EncodeOptions,
) -> Result<EncodedColumn, VertipaqError> {
    check_common(rows, options)?;
    let enc = segments::encode_row_number(first_row, rows, options.segment_rows)?;
    let first = first_row
        .checked_add(3)
        .ok_or_else(|| too_many(rows, options))?;
    let min = u32::try_from(first).map_err(|_| too_many(rows, options))?;
    let max = u32::try_from(first.saturating_add(rows).saturating_sub(1))
        .map_err(|_| too_many(rows, options))?;
    let stats = ColumnStats {
        kind: DictionaryEncoding::Value,
        storage_type: StorageType::Long,
        base_id: -3,
        magnitude: 1.0,
        last_id: NULL_DATA_ID,
        is_nullable: true,
        is_unique: false,
        is_operating_on_32: false,
        dictionary_flags: 0,
        dictionary_size: Some(VALUE_DICTIONARY_SIZE),
        dictionary_len: 0,
        longest_string: 0,
        rows,
        distinct_values: rows,
        id_range: rows,
        distinct_states: rows,
        min_data_id: if rows == 0 { NULL_DATA_ID } else { min },
        max_data_id: if rows == 0 { NULL_DATA_ID } else { max },
        has_nulls: false,
        original_min_segment_data_id: NULL_DATA_ID,
        xm_type: 0,
        db_type: 20,
        records_per_segment: records_per_segment(rows, options),
        segments: enc.segments,
    };
    Ok(EncodedColumn {
        idf: enc.idf,
        idfmeta: enc.idfmeta,
        dictionary: None,
        hidx: None,
        stats,
    })
}

fn check_common(rows: u64, options: &EncodeOptions) -> Result<(), VertipaqError> {
    if rows > options.max_rows {
        return Err(too_many(rows, options));
    }
    if options.segment_rows == 0 || options.segment_rows > u64::from(u32::MAX) {
        return Err(VertipaqError::LimitExceeded {
            what: "rows per segment",
            value: options.segment_rows,
            limit: u64::from(u32::MAX),
        });
    }
    if options.rle_min_run == 0 {
        return Err(VertipaqError::unsupported(
            "encoder options",
            "RLE minimum run 0",
        ));
    }
    Ok(())
}

fn too_many(rows: u64, options: &EncodeOptions) -> VertipaqError {
    VertipaqError::LimitExceeded {
        what: "rows in a column",
        value: rows,
        limit: options.max_rows.min(u64::from(u32::MAX - 3)),
    }
}

fn records_per_segment(rows: u64, options: &EncodeOptions) -> u64 {
    rows.min(options.segment_rows)
}

/// `DictionaryStorage.Size` of a hash-encoded long or real dictionary of `n` values: the size
/// of the engine's in-memory dictionary (`FORMAT-NOTES.md` §7.8).
///
/// The sizes behave as if the engine held a hash table of 64-byte bins at load, in the
/// [MS-XLDM] §2.3.3.1.4 layout. Entries of 4-byte longs (key and data id, 8 bytes) fit 6 to a
/// bin; those of 8-byte longs and reals (12 bytes) fit 4. The table starts at 16 bins and
/// doubles while it holds more than 3/4 of its local entries. The size is a fixed part (272
/// bytes for longs, 232 for reals) + 64 per bin + the values (4 or 8 bytes each). Exact for
/// every 4-byte long dictionary seen; a lower bound for 8-byte keys (bin collisions are not
/// counted, as the engine's hash of 64-bit keys is not known).
fn numeric_dictionary_size(four_bytes: bool, real: bool, n: u64) -> Option<u64> {
    let (locals, element): (u64, u64) = if four_bytes { (6, 4) } else { (4, 8) };
    let mut bins: u64 = 16;
    while n.checked_mul(4)? > bins.checked_mul(3 * locals)? {
        bins = bins.checked_mul(2)?;
    }
    let fixed: u64 = if real { 232 } else { 272 };
    fixed
        .checked_add(bins.checked_mul(64)?)?
        .checked_add(n.checked_mul(element)?)
}

/// `DictionaryStorage.Size` of a string dictionary: 688 bytes + 64 per bin of the string hash
/// table (at least 256 bins, doubled while it holds more than 5.4 strings per bin) + 8 per
/// string + 2 per stored UTF-16 unit of the plain pages (terminators included) + the buffer
/// of each Huffman page and 1 409 bytes per such page. A lower bound (collisions are not
/// counted), exact without them.
fn string_dictionary_size(d: &dictionary::Written) -> Option<u64> {
    let n = d.len;
    let mut bins: u64 = 256;
    while n.checked_mul(10)? > bins.checked_mul(54)? {
        bins = bins.checked_mul(2)?;
    }
    688u64
        .checked_add(bins.checked_mul(64)?)?
        .checked_add(n.checked_mul(8)?)?
        .checked_add(d.used_chars.checked_mul(2)?)?
        .checked_add(d.compressed_bytes)?
        .checked_add(d.compressed_pages.checked_mul(1409)?)
}

fn column_stats(
    a: &ids::Assigned,
    logical: &DataType,
    dictionary: Option<&dictionary::Written>,
    has_hidx: bool,
    segments: Vec<SegmentStatsOut>,
    options: &EncodeOptions,
) -> ColumnStats {
    let rows = a.ids.len() as u64;
    let mut min = u32::MAX;
    let mut max = 0u32;
    let mut has_nulls = false;
    for &id in &a.ids {
        if id == NULL_DATA_ID {
            has_nulls = true;
        } else {
            min = min.min(id);
            max = max.max(id);
        }
    }
    let (min, max, id_range) = if min > max {
        (NULL_DATA_ID, NULL_DATA_ID, 0)
    } else {
        (min, max, u64::from(max - min) + 1)
    };
    let hash = a.kind == DictionaryEncoding::Hash;
    let value = !hash;
    let dict_len = dictionary.map_or(0, |d| d.len);
    let element_size = dictionary.and_then(|d| d.element_size);
    let only_blanks = hash && rows > 0 && a.distinct == 0;
    let dictionary_size = match (a.storage_type, dictionary) {
        _ if value => Some(VALUE_DICTIONARY_SIZE),
        // no `.dictionary` (only blanks): observed constants
        (StorageType::Long, None) if only_blanks => Some(1296),
        (StorageType::Real, None) if only_blanks => Some(2280),
        (StorageType::String, None) if only_blanks => Some(16904),
        (StorageType::Long, Some(_)) => {
            numeric_dictionary_size(element_size == Some(4), false, dict_len)
        }
        (StorageType::Real, Some(_)) => numeric_dictionary_size(false, true, dict_len),
        (StorageType::String, Some(d)) => string_dictionary_size(d),
        _ => None,
    };
    // Value encoding: with a `.hidx`, the distinct ids blank included (= the `.hidx` records);
    // without, the id range.
    let distinct_states = match (value, has_hidx) {
        (true, false) => id_range,
        (true, true) => a.distinct.saturating_add(u64::from(has_nulls)),
        // only blanks: the blank counts (observed)
        _ if only_blanks => 1,
        _ => a.distinct,
    };
    ColumnStats {
        kind: a.kind,
        storage_type: a.storage_type,
        base_id: if hash { 2 } else { a.base_id },
        magnitude: if hash { 0.0 } else { a.magnitude },
        last_id: if hash {
            NULL_DATA_ID.saturating_add(u32::try_from(dict_len).unwrap_or(u32::MAX))
        } else {
            NULL_DATA_ID
        },
        is_nullable: !hash || has_nulls,
        is_unique: hash && element_size == Some(4) && !has_nulls && rows > 0 && a.distinct == rows,
        // a long column of blanks (no dictionary): 1 (observed)
        is_operating_on_32: element_size == Some(4)
            || (only_blanks && a.storage_type == StorageType::Long),
        dictionary_flags: if a.storage_type == StorageType::String {
            3
        } else {
            0
        },
        dictionary_size,
        dictionary_len: dict_len,
        longest_string: dictionary.map_or(0, |d| d.longest),
        rows,
        distinct_values: a.distinct,
        id_range,
        distinct_states,
        min_data_id: min,
        max_data_id: max,
        has_nulls,
        original_min_segment_data_id: if only_blanks {
            segments::ONLY_BLANKS_ORIGINAL_MIN
        } else {
            NULL_DATA_ID
        },
        xm_type: match a.storage_type {
            StorageType::Long => 0,
            StorageType::Real => 1,
            StorageType::String => 2,
        },
        db_type: match logical {
            DataType::String => 130,
            DataType::Double => 5,
            DataType::DateTime => 7,
            DataType::Decimal => 6,
            DataType::Boolean => 11,
            DataType::Binary => 128,
            _ => 20,
        },
        records_per_segment: records_per_segment(rows, options),
        segments,
    }
}

/// Standard base64 (RFC 4648, `+/`, `=` padding): how the reader expects binary values.
pub(crate) fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let sym = |i: u32| char::from(ALPHABET.get((i & 63) as usize).copied().unwrap_or(b'A'));
    let mut out = String::with_capacity(bytes.len().div_ceil(3).saturating_mul(4));
    for chunk in bytes.chunks(3) {
        let b = |i: usize| u32::from(chunk.get(i).copied().unwrap_or(0));
        let n = (b(0) << 16) | (b(1) << 8) | b(2);
        out.push(sym(n >> 18));
        out.push(sym(n >> 12));
        out.push(if chunk.len() > 1 { sym(n >> 6) } else { '=' });
        out.push(if chunk.len() > 2 { sym(n) } else { '=' });
    }
    out
}

const MICROS_PER_DAY: i64 = 86_400_000_000;
/// Days from 1899-12-30 (OLE automation date 0) to 1970-01-01.
const OLE_EPOCH_OFFSET_DAYS: i64 = 25_569;

/// Microseconds since 1970-01-01 → OLE automation days.
fn micros_to_days(micros: i64) -> f64 {
    let whole = micros.div_euclid(MICROS_PER_DAY) + OLE_EPOCH_OFFSET_DAYS;
    let rem = micros.rem_euclid(MICROS_PER_DAY);
    whole as f64 + rem as f64 / MICROS_PER_DAY as f64
}

/// The cells of an Arrow array of the types the decoder produces: `Utf8` → `Text`,
/// `Int64` → `Int`, `Float64` → `Real`, `Decimal128` → `Decimal` (rescaled to 4 decimals),
/// `Timestamp(Microsecond)` and `Date32` → `DateTime`, `Boolean` → `Bool`, `Binary` →
/// `Binary`, `Null` → `Null`. Nulls become [`CellValue::Null`].
pub fn cells_from_arrow(array: &dyn Array) -> Result<Vec<CellValue>, VertipaqError> {
    type Cell<'f> = &'f dyn Fn(usize) -> Result<CellValue, VertipaqError>;
    let n = array.len();
    let cells = |f: Cell<'_>| -> Result<Vec<CellValue>, VertipaqError> {
        (0..n)
            .map(|i| {
                if array.is_null(i) {
                    Ok(CellValue::Null)
                } else {
                    f(i)
                }
            })
            .collect()
    };
    let unsupported = |detail: String| VertipaqError::unsupported("Arrow column", detail);
    match array.data_type() {
        ArrowType::Null => Ok(vec![CellValue::Null; n]),
        ArrowType::Utf8 => {
            let a = array.as_string::<i32>();
            cells(&|i| Ok(CellValue::Text(a.value(i).to_owned())))
        }
        ArrowType::LargeUtf8 => {
            let a = array.as_string::<i64>();
            cells(&|i| Ok(CellValue::Text(a.value(i).to_owned())))
        }
        ArrowType::Int64 => {
            let a = array.as_primitive::<Int64Type>();
            cells(&|i| Ok(CellValue::Int(a.value(i))))
        }
        ArrowType::Float64 => {
            let a = array.as_primitive::<Float64Type>();
            cells(&|i| Ok(CellValue::Real(a.value(i))))
        }
        ArrowType::Boolean => {
            let a = array.as_boolean();
            cells(&|i| Ok(CellValue::Bool(a.value(i))))
        }
        ArrowType::Binary => {
            let a = array.as_binary::<i32>();
            cells(&|i| Ok(CellValue::Binary(a.value(i).to_vec())))
        }
        ArrowType::Date32 => {
            let a = array.as_primitive::<Date32Type>();
            cells(&|i| {
                let days = i64::from(a.value(i)) + OLE_EPOCH_OFFSET_DAYS;
                Ok(CellValue::DateTime(days as f64))
            })
        }
        ArrowType::Timestamp(TimeUnit::Microsecond, _) => {
            let a = array.as_primitive::<TimestampMicrosecondType>();
            cells(&|i| Ok(CellValue::DateTime(micros_to_days(a.value(i)))))
        }
        ArrowType::Decimal128(_, scale) => {
            let a = array.as_primitive::<Decimal128Type>();
            let scale = i32::from(*scale);
            let target = i32::from(DECIMAL_SCALE);
            cells(&|i| {
                let raw = a.value(i);
                let out_of_range =
                    || unsupported(format!("decimal {raw}e-{scale} does not fit 4 decimals"));
                let factor = 10i128
                    .checked_pow((target - scale).unsigned_abs())
                    .ok_or_else(out_of_range)?;
                let v = if scale <= target {
                    raw.checked_mul(factor).ok_or_else(out_of_range)?
                } else if raw % factor == 0 {
                    raw / factor
                } else {
                    return Err(out_of_range());
                };
                i64::try_from(v)
                    .map(CellValue::Decimal)
                    .map_err(|_| out_of_range())
            })
        }
        other => Err(unsupported(format!("Arrow type {other}"))),
    }
}
