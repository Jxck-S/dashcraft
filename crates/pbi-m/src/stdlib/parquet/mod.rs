//! `Parquet.Document` and hostile-Parquet pre-validation.
//!
//! Validates the Parquet footer envelope, Apache Thrift Compact `FileMetaData`,
//! schema tree balance, column-chunk byte ranges, and per-page `PageHeader`
//! bounds before invoking the `parquet` / `arrow` decoder, and wraps native
//! decode calls in `catch_unwind` so malformed inputs yield M `DataFormat.Error`
//! values rather than OOMs or panics.

pub mod thrift;

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use arrow::array::{
    Array, ArrayRef, BinaryArray, BooleanArray, Date32Array, Date64Array, Decimal128Array,
    Decimal256Array, DurationMicrosecondArray, DurationMillisecondArray, DurationNanosecondArray,
    DurationSecondArray, FixedSizeBinaryArray, Float32Array, Float64Array, Int8Array, Int16Array,
    Int32Array, Int64Array, LargeBinaryArray, LargeStringArray, StringArray, StringViewArray,
    Time32MillisecondArray, Time32SecondArray, Time64MicrosecondArray, Time64NanosecondArray,
    TimestampMicrosecondArray, TimestampMillisecondArray, TimestampNanosecondArray,
    TimestampSecondArray, UInt8Array, UInt16Array, UInt32Array, UInt64Array,
};
use arrow::compute::cast;
use arrow::datatypes::{DataType as ArrowType, TimeUnit};
use arrow::util::display::{ArrayFormatter, FormatOptions};
use bytes::Bytes;
use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, Utc};
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;

use self::thrift::{CompactReader, FieldType, ThriftError};
use crate::ast::PrimitiveType;
use crate::eval::interp::{Interp, convert_error};
use crate::merror::MError;
use crate::stdlib::Builder;
use crate::stdlib::args::arg;
use crate::value::{BinaryValue, Facet, Lazy, TableValue, TypeValue, Value};

const PARQUET_MAGIC: &[u8; 4] = b"PAR1";
/// Maximum serialized Thrift footer accepted (64 MiB).
pub const MAX_FOOTER_BYTES: usize = 64 * 1024 * 1024;
/// Maximum Parquet schema elements accepted.
pub const MAX_COLUMNS: usize = 16_384;
/// Maximum declared uncompressed bytes for a single page (256 MiB).
pub const MAX_PAGE_UNCOMPRESSED_BYTES: usize = 256 * 1024 * 1024;
/// Maximum cumulative uncompressed bytes across all pages in one file (1 GiB).
pub const MAX_TOTAL_UNCOMPRESSED_BYTES: u64 = 1024 * 1024 * 1024;
/// Maximum total pages walked in pre-validation.
pub const MAX_PAGES: usize = 1_000_000;

/// Error raised by [`validate_parquet`] before Arrow/Parquet decoding runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParquetError {
    pub message: String,
    pub row_limit_exceeded: bool,
}

impl ParquetError {
    fn invalid(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            row_limit_exceeded: false,
        }
    }

    fn row_limit(max_rows: usize) -> Self {
        Self {
            message: format!("Parquet file exceeds the {max_rows}-row limit."),
            row_limit_exceeded: true,
        }
    }
}

impl fmt::Display for ParquetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ParquetError {}

impl From<ThriftError> for ParquetError {
    fn from(err: ThriftError) -> Self {
        Self::invalid(format!("invalid Parquet metadata: {err}"))
    }
}

pub(crate) fn register(b: &mut Builder) {
    b.func(
        "Parquet.Document",
        &["binary", "?options"],
        parquet_document,
    );
}

fn parquet_document(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    let source = arg(args, 0);
    let options = arg(args, 1);
    if !options.is_null() && options.as_record().is_none() {
        return Err(convert_error(options, "Record"));
    }
    let bin = source
        .plain()
        .as_binary()
        .ok_or_else(|| convert_error(source, "Binary"))?;
    let bytes = bin.bytes(it.opts.limits.max_binary_bytes)?;
    it.tick()?;

    validate_parquet(&bytes, Some(it.opts.limits.max_rows)).map_err(|e| {
        if e.row_limit_exceeded {
            MError::limit(
                crate::merror::LimitKind::Rows,
                it.opts.limits.max_rows as u64,
            )
        } else {
            MError::data_format(e.message)
        }
    })?;

    decode_parquet_table(it, &bytes).map(Value::Table)
}

#[derive(Debug, Clone, Copy)]
struct ColumnSpan {
    codec: i32,
    start: usize,
    compressed_len: usize,
    has_dict_offset: bool,
}

/// Validates Parquet magic bytes, Thrift footer structure, schema tree balance,
/// column chunk bounds, and every page header before handing bytes to `parquet`.
pub fn validate_parquet(bytes: &[u8], max_rows: Option<usize>) -> Result<(), ParquetError> {
    if bytes.len() < 12 {
        return Err(ParquetError::invalid(
            "Parquet input is shorter than 12 bytes.",
        ));
    }
    if &bytes[..4] != PARQUET_MAGIC || &bytes[bytes.len() - 4..] != PARQUET_MAGIC {
        return Err(ParquetError::invalid("missing Parquet PAR1 magic bytes."));
    }
    let len_bytes: [u8; 4] = bytes[bytes.len() - 8..bytes.len() - 4]
        .try_into()
        .map_err(|_| ParquetError::invalid("corrupt Parquet footer length."))?;
    let footer_len = u32::from_le_bytes(len_bytes) as usize;
    if footer_len == 0 || footer_len > MAX_FOOTER_BYTES || footer_len > bytes.len() - 12 {
        return Err(ParquetError::invalid(format!(
            "invalid Parquet footer length ({footer_len})."
        )));
    }
    let footer_end = bytes.len() - 8;
    let footer_start = footer_end - footer_len;
    let footer = &bytes[footer_start..footer_end];

    let chunks = parse_file_metadata(footer, footer_start, max_rows)?;
    let mut total_uncompressed = 0u64;
    let mut page_count = 0usize;
    for chunk in chunks {
        validate_chunk_pages(bytes, chunk, &mut total_uncompressed, &mut page_count)?;
    }
    Ok(())
}

fn parse_file_metadata(
    footer: &[u8],
    footer_start: usize,
    max_rows: Option<usize>,
) -> Result<Vec<ColumnSpan>, ParquetError> {
    let mut r = CompactReader::new(footer);
    let mut last_id = 0i16;
    let mut seen_schema = false;
    let mut seen_rows = false;
    let mut chunks = Vec::new();

    while let Some((id, ty)) = r.read_field_header(&mut last_id)? {
        match (id, ty) {
            (1, FieldType::I32) => {
                r.read_zigzag32()?;
            }
            (2, FieldType::List) => {
                validate_schema_list(&mut r)?;
                seen_schema = true;
            }
            (3, FieldType::I64) => {
                let rows = r.read_zigzag64()?;
                if rows < 0 {
                    return Err(ParquetError::invalid(
                        "Parquet file declares negative row count.",
                    ));
                }
                if let Some(cap) = max_rows
                    && (rows as u64) > (cap as u64)
                {
                    return Err(ParquetError::row_limit(cap));
                }
                seen_rows = true;
            }
            (4, FieldType::List) => {
                parse_row_groups(&mut r, footer_start, &mut chunks)?;
            }
            (8, FieldType::Struct) => {
                return Err(ParquetError::invalid(
                    "encrypted Parquet files are not supported.",
                ));
            }
            (_, other) => r.skip_field(other, 1)?,
        }
    }
    if !seen_schema || !seen_rows {
        return Err(ParquetError::invalid(
            "Parquet footer is missing required schema or row count.",
        ));
    }
    Ok(chunks)
}

fn validate_schema_list(r: &mut CompactReader<'_>) -> Result<(), ParquetError> {
    let (elem, len) = r.read_list_header()?;
    if elem != FieldType::Struct || len == 0 || len > MAX_COLUMNS {
        return Err(ParquetError::invalid("invalid Parquet schema list header."));
    }
    let mut expected = 1i64;
    for idx in 0..len {
        expected -= 1;
        if expected < 0 {
            return Err(ParquetError::invalid(
                "Parquet schema has extra trailing elements.",
            ));
        }
        let mut last_id = 0i16;
        let mut num_children: Option<i32> = None;
        let mut has_type = false;
        let mut type_len: Option<i32> = None;
        let mut elem_type: Option<i32> = None;

        while let Some((id, ty)) = r.read_field_header(&mut last_id)? {
            match (id, ty) {
                (1, FieldType::I32) => {
                    let t = r.read_zigzag32()?;
                    if !(0..=7).contains(&t) {
                        return Err(ParquetError::invalid(format!("unknown Parquet type {t}.")));
                    }
                    has_type = true;
                    elem_type = Some(t);
                }
                (2, FieldType::I32) => {
                    let l = r.read_zigzag32()?;
                    if l < 0 {
                        return Err(ParquetError::invalid("negative Parquet type_length."));
                    }
                    type_len = Some(l);
                }
                (3, FieldType::I32) => {
                    let rep = r.read_zigzag32()?;
                    if !(0..=2).contains(&rep) {
                        return Err(ParquetError::invalid("unknown Parquet repetition_type."));
                    }
                }
                (4, FieldType::Binary) => {
                    r.read_str()?;
                }
                (5, FieldType::I32) => {
                    let n = r.read_zigzag32()?;
                    if n < 0 {
                        return Err(ParquetError::invalid(
                            "negative Parquet schema num_children.",
                        ));
                    }
                    num_children = Some(n);
                }
                (6, FieldType::I32) => {
                    let conv = r.read_zigzag32()?;
                    if !(0..=21).contains(&conv) {
                        return Err(ParquetError::invalid("unknown Parquet converted_type."));
                    }
                }
                (7, FieldType::I32) => {
                    r.read_zigzag32()?;
                }
                (8, FieldType::I32) => {
                    if r.read_zigzag32()? < 0 {
                        return Err(ParquetError::invalid("negative Parquet decimal precision."));
                    }
                }
                (_, other) => r.skip_field(other, 2)?,
            }
        }
        if elem_type == Some(7) && type_len.is_none_or(|l| l == 0) {
            return Err(ParquetError::invalid(
                "FIXED_LEN_BYTE_ARRAY column missing positive type_length.",
            ));
        }
        if idx == 0 && num_children.is_none() && has_type {
            return Err(ParquetError::invalid(
                "Parquet schema root must be a group.",
            ));
        }
        if let Some(children) = num_children {
            expected = expected
                .checked_add(i64::from(children))
                .ok_or_else(|| ParquetError::invalid("Parquet schema child count overflow."))?;
        } else if !has_type {
            return Err(ParquetError::invalid(
                "Parquet leaf SchemaElement missing physical type.",
            ));
        }
    }
    if expected != 0 {
        return Err(ParquetError::invalid("Parquet schema tree is truncated."));
    }
    Ok(())
}

fn parse_row_groups(
    r: &mut CompactReader<'_>,
    footer_start: usize,
    out: &mut Vec<ColumnSpan>,
) -> Result<(), ParquetError> {
    let (elem, len) = r.read_list_header()?;
    if elem != FieldType::Struct {
        return Err(ParquetError::invalid("invalid Parquet row_groups list."));
    }
    for _ in 0..len {
        let mut last_id = 0i16;
        while let Some((id, ty)) = r.read_field_header(&mut last_id)? {
            match (id, ty) {
                (1, FieldType::List) => parse_column_chunks(r, footer_start, out)?,
                (2 | 3, FieldType::I64) => {
                    if r.read_zigzag64()? < 0 {
                        return Err(ParquetError::invalid(
                            "negative RowGroup size or row count.",
                        ));
                    }
                }
                (_, other) => r.skip_field(other, 2)?,
            }
        }
    }
    Ok(())
}

fn parse_column_chunks(
    r: &mut CompactReader<'_>,
    footer_start: usize,
    out: &mut Vec<ColumnSpan>,
) -> Result<(), ParquetError> {
    let (elem, len) = r.read_list_header()?;
    if elem != FieldType::Struct {
        return Err(ParquetError::invalid("invalid Parquet columns list."));
    }
    for _ in 0..len {
        let mut last_id = 0i16;
        let mut span = None;
        while let Some((id, ty)) = r.read_field_header(&mut last_id)? {
            match (id, ty) {
                (1, FieldType::Binary) => {
                    if !r.read_str()?.is_empty() {
                        return Err(ParquetError::invalid(
                            "external Parquet column file_path references are not allowed.",
                        ));
                    }
                }
                (2, FieldType::I64) => {
                    if r.read_zigzag64()? < 0 {
                        return Err(ParquetError::invalid("negative ColumnChunk file_offset."));
                    }
                }
                (3, FieldType::Struct) => {
                    span = Some(parse_column_metadata(r, footer_start)?);
                }
                (_, other) => r.skip_field(other, 3)?,
            }
        }
        if let Some(s) = span {
            out.push(s);
        }
    }
    Ok(())
}

fn parse_column_metadata(
    r: &mut CompactReader<'_>,
    footer_start: usize,
) -> Result<ColumnSpan, ParquetError> {
    let mut last_id = 0i16;
    let mut codec = 0i32;
    let mut total_compressed: Option<i64> = None;
    let mut total_uncompressed: Option<i64> = None;
    let mut data_offset: Option<i64> = None;
    let mut dict_offset: Option<i64> = None;

    while let Some((id, ty)) = r.read_field_header(&mut last_id)? {
        match (id, ty) {
            (4, FieldType::I32) => {
                codec = r.read_zigzag32()?;
                if !(0..=7).contains(&codec) {
                    return Err(ParquetError::invalid(format!(
                        "unsupported Parquet compression codec {codec}."
                    )));
                }
            }
            (5, FieldType::I64) => {
                if r.read_zigzag64()? < 0 {
                    return Err(ParquetError::invalid("negative column num_values."));
                }
            }
            (6, FieldType::I64) => {
                let n = r.read_zigzag64()?;
                if n < 0 {
                    return Err(ParquetError::invalid("negative total_uncompressed_size."));
                }
                total_uncompressed = Some(n);
            }
            (7, FieldType::I64) => {
                let n = r.read_zigzag64()?;
                if n < 0 {
                    return Err(ParquetError::invalid("negative total_compressed_size."));
                }
                total_compressed = Some(n);
            }
            (9, FieldType::I64) => data_offset = Some(r.read_zigzag64()?),
            // Some writers store 0 for "no dictionary page"; offset 0 is the magic anyway.
            (11, FieldType::I64) => dict_offset = Some(r.read_zigzag64()?).filter(|&d| d != 0),
            (_, other) => r.skip_field(other, 4)?,
        }
    }

    if total_uncompressed.is_some_and(|n| (n as u64) > MAX_TOTAL_UNCOMPRESSED_BYTES) {
        return Err(ParquetError::invalid(
            "Parquet column uncompressed size exceeds limit.",
        ));
    }
    let comp_len = usize::try_from(
        total_compressed.ok_or_else(|| ParquetError::invalid("missing total_compressed_size."))?,
    )
    .map_err(|_| ParquetError::invalid("Parquet column compressed size out of range."))?;
    let data_off = usize::try_from(
        data_offset.ok_or_else(|| ParquetError::invalid("missing data_page_offset."))?,
    )
    .map_err(|_| ParquetError::invalid("Parquet data_page_offset out of range."))?;
    if data_off < 4 || data_off > footer_start {
        return Err(ParquetError::invalid(
            "Parquet data_page_offset extends outside data section.",
        ));
    }
    let start = match dict_offset {
        Some(d) => {
            let dict_off = usize::try_from(d).map_err(|_| {
                ParquetError::invalid("Parquet dictionary_page_offset out of range.")
            })?;
            if dict_off < 4 || dict_off > footer_start {
                return Err(ParquetError::invalid(
                    "Parquet dictionary_page_offset extends outside data section.",
                ));
            }
            dict_off.min(data_off)
        }
        None => data_off,
    };
    if start < 4
        || start
            .checked_add(comp_len)
            .is_none_or(|end| end > footer_start)
    {
        return Err(ParquetError::invalid(
            "Parquet column chunk byte range extends outside data section.",
        ));
    }
    Ok(ColumnSpan {
        codec,
        start,
        compressed_len: comp_len,
        has_dict_offset: dict_offset.is_some(),
    })
}

fn validate_chunk_pages(
    bytes: &[u8],
    chunk: ColumnSpan,
    total_uncompressed: &mut u64,
    page_count: &mut usize,
) -> Result<(), ParquetError> {
    if chunk.compressed_len == 0 {
        return Ok(());
    }
    let slice = bytes
        .get(chunk.start..chunk.start + chunk.compressed_len)
        .ok_or_else(|| ParquetError::invalid("Parquet column chunk out of bounds."))?;
    let mut r = CompactReader::new(slice);
    let mut saw_dict = false;

    while r.remaining() > 0 {
        *page_count += 1;
        if *page_count > MAX_PAGES {
            return Err(ParquetError::invalid(
                "Parquet file exceeds maximum page count.",
            ));
        }
        let header = parse_page_header(&mut r)?;
        if header.uncompressed_size > MAX_PAGE_UNCOMPRESSED_BYTES {
            return Err(ParquetError::invalid(format!(
                "Parquet page declares oversized uncompressed buffer ({} bytes).",
                header.uncompressed_size
            )));
        }
        *total_uncompressed = total_uncompressed
            .checked_add(header.uncompressed_size as u64)
            .filter(|&sum| sum <= MAX_TOTAL_UNCOMPRESSED_BYTES)
            .ok_or_else(|| {
                ParquetError::invalid("Parquet cumulative uncompressed size exceeds limit.")
            })?;
        if header.compressed_size > r.remaining() {
            return Err(ParquetError::invalid(
                "Parquet page payload truncated past column chunk.",
            ));
        }
        if chunk.codec == 0
            && header.page_type != 3
            && header.uncompressed_size != header.compressed_size
        {
            return Err(ParquetError::invalid(
                "uncompressed Parquet page size mismatch.",
            ));
        }
        if header.page_type == 2 {
            saw_dict = true;
        } else if header.uses_dictionary && !saw_dict && !chunk.has_dict_offset {
            return Err(ParquetError::invalid(
                "dictionary-encoded Parquet page has no dictionary page.",
            ));
        }
        r.skip_exact(header.compressed_size)?;
    }
    Ok(())
}

struct PageInfo {
    page_type: i32,
    uncompressed_size: usize,
    compressed_size: usize,
    uses_dictionary: bool,
}

fn parse_page_header(r: &mut CompactReader<'_>) -> Result<PageInfo, ParquetError> {
    let mut last_id = 0i16;
    let mut page_type: Option<i32> = None;
    let mut uncompressed: Option<i32> = None;
    let mut compressed: Option<i32> = None;
    let mut uses_dictionary = false;
    let mut level_bytes = 0usize;

    while let Some((id, ty)) = r.read_field_header(&mut last_id)? {
        match (id, ty) {
            (1, FieldType::I32) => {
                let pt = r.read_zigzag32()?;
                if !(0..=3).contains(&pt) {
                    return Err(ParquetError::invalid(format!(
                        "unknown Parquet PageType {pt}."
                    )));
                }
                page_type = Some(pt);
            }
            (2, FieldType::I32) => uncompressed = Some(r.read_zigzag32()?),
            (3, FieldType::I32) => compressed = Some(r.read_zigzag32()?),
            (5, FieldType::Struct) => {
                uses_dictionary |= validate_data_page_v1(r)?;
            }
            (7, FieldType::Struct) => validate_dict_page_header(r)?,
            (8, FieldType::Struct) => {
                let (dict, levels) = validate_data_page_v2(r)?;
                uses_dictionary |= dict;
                level_bytes = levels;
            }
            (_, other) => r.skip_field(other, 1)?,
        }
    }

    let page_type = page_type.ok_or_else(|| ParquetError::invalid("PageHeader missing type."))?;
    let uncomp_i32 = uncompressed
        .ok_or_else(|| ParquetError::invalid("PageHeader missing uncompressed size."))?;
    let comp_i32 =
        compressed.ok_or_else(|| ParquetError::invalid("PageHeader missing compressed size."))?;
    if uncomp_i32 < 0 || comp_i32 < 0 {
        return Err(ParquetError::invalid("PageHeader declares negative size."));
    }
    let uncompressed_size = uncomp_i32 as usize;
    let compressed_size = comp_i32 as usize;
    if page_type == 3 && (level_bytes > uncompressed_size || level_bytes > compressed_size) {
        return Err(ParquetError::invalid(
            "DataPageHeaderV2 level byte lengths exceed page size.",
        ));
    }
    Ok(PageInfo {
        page_type,
        uncompressed_size,
        compressed_size,
        uses_dictionary,
    })
}

fn validate_data_page_v1(r: &mut CompactReader<'_>) -> Result<bool, ParquetError> {
    let mut last_id = 0i16;
    let mut uses_dict = false;
    while let Some((id, ty)) = r.read_field_header(&mut last_id)? {
        match (id, ty) {
            (1, FieldType::I32) => {
                if r.read_zigzag32()? < 0 {
                    return Err(ParquetError::invalid("negative DataPageHeader num_values."));
                }
            }
            (2, FieldType::I32) => {
                let enc = r.read_zigzag32()?;
                if !(0..=9).contains(&enc) {
                    return Err(ParquetError::invalid(format!(
                        "unknown Parquet page encoding {enc}."
                    )));
                }
                if enc == 2 || enc == 8 {
                    uses_dict = true;
                }
            }
            (_, other) => r.skip_field(other, 2)?,
        }
    }
    Ok(uses_dict)
}

fn validate_dict_page_header(r: &mut CompactReader<'_>) -> Result<(), ParquetError> {
    let mut last_id = 0i16;
    while let Some((id, ty)) = r.read_field_header(&mut last_id)? {
        match (id, ty) {
            (1, FieldType::I32) => {
                if r.read_zigzag32()? < 0 {
                    return Err(ParquetError::invalid(
                        "negative DictionaryPageHeader num_values.",
                    ));
                }
            }
            (_, other) => r.skip_field(other, 2)?,
        }
    }
    Ok(())
}

fn validate_data_page_v2(r: &mut CompactReader<'_>) -> Result<(bool, usize), ParquetError> {
    let mut last_id = 0i16;
    let mut uses_dict = false;
    let mut def_len = 0usize;
    let mut rep_len = 0usize;
    while let Some((id, ty)) = r.read_field_header(&mut last_id)? {
        match (id, ty) {
            (1..=3, FieldType::I32) => {
                if r.read_zigzag32()? < 0 {
                    return Err(ParquetError::invalid("negative DataPageHeaderV2 count."));
                }
            }
            (4, FieldType::I32) => {
                let enc = r.read_zigzag32()?;
                if enc == 2 || enc == 8 {
                    uses_dict = true;
                }
            }
            (5, FieldType::I32) => {
                let n = r.read_zigzag32()?;
                def_len = usize::try_from(n)
                    .map_err(|_| ParquetError::invalid("negative V2 definition level length."))?;
            }
            (6, FieldType::I32) => {
                let n = r.read_zigzag32()?;
                rep_len = usize::try_from(n)
                    .map_err(|_| ParquetError::invalid("negative V2 repetition level length."))?;
            }
            (_, other) => r.skip_field(other, 2)?,
        }
    }
    let levels = def_len
        .checked_add(rep_len)
        .ok_or_else(|| ParquetError::invalid("V2 level byte lengths overflow."))?;
    Ok((uses_dict, levels))
}

fn decode_parquet_table(it: &Interp, bytes: &[u8]) -> Result<TableValue, MError> {
    let buf = Bytes::copy_from_slice(bytes);
    let builder = catch_unwind(AssertUnwindSafe(|| {
        ParquetRecordBatchReaderBuilder::try_new(buf)
    }))
    .map_err(|_| MError::data_format("Parquet metadata decoder panicked."))?
    .map_err(|e| MError::data_format(format!("Parquet error: {e}")))?;

    let schema = builder.schema().clone();
    let names: Vec<Arc<str>> = schema
        .fields()
        .iter()
        .map(|f| Arc::from(f.name().as_str()))
        .collect();
    let types: Vec<TypeValue> = schema
        .fields()
        .iter()
        .map(|f| m_type_for(f.data_type(), f.is_nullable()))
        .collect();

    let mut reader = catch_unwind(AssertUnwindSafe(|| builder.with_batch_size(8192).build()))
        .map_err(|_| MError::data_format("Parquet reader initialization panicked."))?
        .map_err(|e| MError::data_format(format!("Parquet error: {e}")))?;

    let mut columns: Vec<Vec<Lazy>> = (0..names.len()).map(|_| Vec::new()).collect();
    let mut total_rows = 0usize;

    loop {
        it.tick()?;
        let next = catch_unwind(AssertUnwindSafe(|| reader.next()))
            .map_err(|_| MError::data_format("Parquet batch decoding panicked."))?;
        let Some(batch_res) = next else {
            break;
        };
        let batch = batch_res.map_err(|e| MError::data_format(format!("Parquet error: {e}")))?;
        total_rows = total_rows.saturating_add(batch.num_rows());
        it.check_rows(total_rows)?;

        for (array, column) in batch.columns().iter().zip(columns.iter_mut()) {
            catch_unwind(AssertUnwindSafe(|| append_arrow_column(array, column)))
                .map_err(|_| MError::data_format("Parquet value conversion panicked."))??;
        }
    }

    TableValue::new(names, types, columns.into_iter().map(Arc::new).collect())
}

fn m_type_for(dt: &ArrowType, nullable: bool) -> TypeValue {
    let base = match dt {
        ArrowType::Boolean => TypeValue::primitive(PrimitiveType::Logical),
        ArrowType::Int8 => TypeValue::facet(Facet::Int8),
        ArrowType::Int16 => TypeValue::facet(Facet::Int16),
        ArrowType::Int32 => TypeValue::facet(Facet::Int32),
        ArrowType::Int64 => TypeValue::facet(Facet::Int64),
        ArrowType::UInt8 => TypeValue::facet(Facet::Byte),
        ArrowType::UInt16 | ArrowType::UInt32 | ArrowType::UInt64 => TypeValue::facet(Facet::Int64),
        ArrowType::Float16 | ArrowType::Float32 => TypeValue::facet(Facet::Single),
        ArrowType::Float64 => TypeValue::facet(Facet::Double),
        ArrowType::Decimal128(_, _) | ArrowType::Decimal256(_, _) => {
            TypeValue::facet(Facet::Decimal)
        }
        ArrowType::Utf8 | ArrowType::LargeUtf8 | ArrowType::Utf8View => TypeValue::text(),
        ArrowType::Binary
        | ArrowType::LargeBinary
        | ArrowType::BinaryView
        | ArrowType::FixedSizeBinary(_) => TypeValue::primitive(PrimitiveType::Binary),
        ArrowType::Date32 | ArrowType::Date64 => TypeValue::primitive(PrimitiveType::Date),
        ArrowType::Time32(_) | ArrowType::Time64(_) => TypeValue::primitive(PrimitiveType::Time),
        ArrowType::Timestamp(_, None) => TypeValue::primitive(PrimitiveType::DateTime),
        ArrowType::Timestamp(_, Some(_)) => TypeValue::primitive(PrimitiveType::DateTimeZone),
        ArrowType::Duration(_) => TypeValue::primitive(PrimitiveType::Duration),
        ArrowType::Dictionary(_, inner) => return m_type_for(inner, nullable),
        _ => TypeValue::any(),
    };
    if nullable { base.nullable() } else { base }
}

fn epoch() -> NaiveDate {
    NaiveDate::from_ymd_opt(1970, 1, 1).unwrap_or(NaiveDate::MIN)
}

fn timestamp_from_unit(raw: i64, unit: TimeUnit) -> Option<DateTime<Utc>> {
    match unit {
        TimeUnit::Second => DateTime::from_timestamp(raw, 0),
        TimeUnit::Millisecond => DateTime::from_timestamp_millis(raw),
        TimeUnit::Microsecond => DateTime::from_timestamp_micros(raw),
        TimeUnit::Nanosecond => Some(DateTime::from_timestamp_nanos(raw)),
    }
}

fn time_from_nanos(nanos: i64) -> Option<NaiveTime> {
    if nanos < 0 {
        return None;
    }
    let secs = u32::try_from(nanos / 1_000_000_000).ok()?;
    let rem_nanos = u32::try_from(nanos % 1_000_000_000).ok()?;
    NaiveTime::from_num_seconds_from_midnight_opt(secs, rem_nanos)
}

fn append_arrow_column(array: &ArrayRef, out: &mut Vec<Lazy>) -> Result<(), MError> {
    if let ArrowType::Dictionary(_, val_ty) = array.data_type() {
        let unpacked = cast(array, val_ty)
            .map_err(|e| MError::data_format(format!("Parquet dictionary decode: {e}")))?;
        return append_arrow_column(&unpacked, out);
    }

    out.reserve(array.len());
    macro_rules! push_prim {
        ($arr:ty, |$v:ident| $conv:expr) => {{
            if let Some(a) = array.as_any().downcast_ref::<$arr>() {
                for i in 0..a.len() {
                    let cell = if a.is_null(i) {
                        Value::Null
                    } else {
                        let $v = a.value(i);
                        $conv
                    };
                    out.push(Lazy::Value(cell));
                }
                return Ok(());
            }
        }};
    }

    push_prim!(BooleanArray, |v| Value::Logical(v));
    push_prim!(Int8Array, |v| Value::Number(f64::from(v)));
    push_prim!(Int16Array, |v| Value::Number(f64::from(v)));
    push_prim!(Int32Array, |v| Value::Number(f64::from(v)));
    push_prim!(Int64Array, |v| Value::Number(v as f64));
    push_prim!(UInt8Array, |v| Value::Number(f64::from(v)));
    push_prim!(UInt16Array, |v| Value::Number(f64::from(v)));
    push_prim!(UInt32Array, |v| Value::Number(f64::from(v)));
    push_prim!(UInt64Array, |v| Value::Number(v as f64));
    push_prim!(Float32Array, |v| Value::Number(f64::from(v)));
    push_prim!(Float64Array, |v| Value::Number(v));
    push_prim!(StringArray, |v| Value::Text(Arc::from(v)));
    push_prim!(LargeStringArray, |v| Value::Text(Arc::from(v)));
    push_prim!(StringViewArray, |v| Value::Text(Arc::from(v)));
    push_prim!(BinaryArray, |v| Value::Binary(BinaryValue::from_bytes(
        v.to_vec()
    )));
    push_prim!(LargeBinaryArray, |v| Value::Binary(
        BinaryValue::from_bytes(v.to_vec())
    ));
    push_prim!(FixedSizeBinaryArray, |v| {
        Value::Binary(BinaryValue::from_bytes(v.to_vec()))
    });
    push_prim!(Date32Array, |v| {
        epoch()
            .checked_add_signed(TimeDelta::days(i64::from(v)))
            .map_or(Value::Null, Value::Date)
    });
    push_prim!(Date64Array, |v| {
        DateTime::from_timestamp_millis(v).map_or(Value::Null, |dt| Value::Date(dt.date_naive()))
    });
    push_prim!(Time32SecondArray, |v| {
        time_from_nanos(i64::from(v) * 1_000_000_000).map_or(Value::Null, Value::Time)
    });
    push_prim!(Time32MillisecondArray, |v| {
        time_from_nanos(i64::from(v) * 1_000_000).map_or(Value::Null, Value::Time)
    });
    push_prim!(Time64MicrosecondArray, |v| {
        v.checked_mul(1_000)
            .and_then(time_from_nanos)
            .map_or(Value::Null, Value::Time)
    });
    push_prim!(Time64NanosecondArray, |v| {
        time_from_nanos(v).map_or(Value::Null, Value::Time)
    });
    push_prim!(DurationSecondArray, |v| TimeDelta::try_seconds(v)
        .map_or(Value::Null, Value::Duration));
    push_prim!(DurationMillisecondArray, |v| {
        TimeDelta::try_milliseconds(v).map_or(Value::Null, Value::Duration)
    });
    push_prim!(DurationMicrosecondArray, |v| {
        Value::Duration(TimeDelta::microseconds(v))
    });
    push_prim!(DurationNanosecondArray, |v| {
        Value::Duration(TimeDelta::nanoseconds(v))
    });

    match array.data_type() {
        ArrowType::Decimal128(_, scale) => {
            if let Some(a) = array.as_any().downcast_ref::<Decimal128Array>() {
                let factor = 10f64.powi(i32::from(*scale));
                for i in 0..a.len() {
                    let cell = if a.is_null(i) {
                        Value::Null
                    } else {
                        Value::Number((a.value(i) as f64) / factor)
                    };
                    out.push(Lazy::Value(cell));
                }
                return Ok(());
            }
        }
        ArrowType::Decimal256(_, scale) => {
            if let Some(a) = array.as_any().downcast_ref::<Decimal256Array>() {
                let scale = *scale;
                for i in 0..a.len() {
                    let cell = if a.is_null(i) {
                        Value::Null
                    } else {
                        let s = a.value(i).to_string();
                        let val =
                            s.parse::<f64>().unwrap_or(f64::NAN) / 10f64.powi(i32::from(scale));
                        Value::Number(val)
                    };
                    out.push(Lazy::Value(cell));
                }
                return Ok(());
            }
        }
        ArrowType::Timestamp(unit, tz) => {
            let unit = *unit;
            let has_tz = tz.is_some();
            macro_rules! push_ts {
                ($arr:ty) => {{
                    if let Some(a) = array.as_any().downcast_ref::<$arr>() {
                        for i in 0..a.len() {
                            let cell = if a.is_null(i) {
                                Value::Null
                            } else if let Some(dt) = timestamp_from_unit(a.value(i), unit) {
                                if has_tz {
                                    Value::DateTimeZone(dt.fixed_offset())
                                } else {
                                    let naive: NaiveDateTime = dt.naive_utc();
                                    Value::DateTime(naive)
                                }
                            } else {
                                Value::Null
                            };
                            out.push(Lazy::Value(cell));
                        }
                        return Ok(());
                    }
                }};
            }
            push_ts!(TimestampSecondArray);
            push_ts!(TimestampMillisecondArray);
            push_ts!(TimestampMicrosecondArray);
            push_ts!(TimestampNanosecondArray);
        }
        _ => {}
    }

    if let Ok(formatter) = ArrayFormatter::try_new(
        array.as_ref(),
        &FormatOptions::default().with_display_error(true),
    ) {
        for i in 0..array.len() {
            let cell = if array.is_null(i) {
                Value::Null
            } else {
                Value::Text(Arc::from(formatter.value(i).to_string()))
            };
            out.push(Lazy::Value(cell));
        }
        return Ok(());
    }

    for _ in 0..array.len() {
        out.push(Lazy::Value(Value::Null));
    }
    Ok(())
}
