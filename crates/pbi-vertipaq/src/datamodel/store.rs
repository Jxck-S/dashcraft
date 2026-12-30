// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
// Source: crates/pbix/src/structural.rs (stored columns)
//! Stored columns of the backup being edited: metadata rows of the current stage, files from
//! the original backup or added by an earlier stage, data ids decoded back to values.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use super::{Changes, MAX_ROWS, eq};
use crate::abf::AbfArchive;
use crate::metadata::write::input::Row;
use crate::metadata::write::model::DataType;
use crate::metadata::write::{MetaRow, MetaValue, MetadataTables};
use crate::vertipaq::convert::base64_decode;
use crate::vertipaq::encode::base64_encode;
use crate::vertipaq::{
    CellValue, DecodeLimits, Dictionary, decode_idf, parse_dictionary, parse_idfmeta,
};

/// First data id of a dictionary entry; id 2 is blank.
const FIRST_DATA_ID: u32 = 3;
const BLANK_DATA_ID: u32 = 2;

fn int(r: &MetaRow, col: &str) -> Option<i64> {
    Row(r).int(col)
}

fn real(r: &MetaRow, col: &str) -> Option<f64> {
    match Row(r).get(col)? {
        MetaValue::Integer(i) => Some(*i as f64),
        MetaValue::Real(f) => Some(*f),
        _ => None,
    }
}

fn text<'r>(r: &'r MetaRow, col: &str) -> Option<&'r str> {
    Row(r).text(col)
}

/// How a stored column's data ids map to values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ColumnEncoding {
    /// Hash encoding (a `.dictionary`), else value encoding.
    pub hash: bool,
    /// Value encoding: value = (data id + `base_id`) / `magnitude`.
    pub base_id: i64,
    pub magnitude: f64,
    /// The column's data type (`None`: by the physical values).
    pub logical: Option<DataType>,
}

impl ColumnEncoding {
    pub(super) fn hash(logical: Option<DataType>) -> Self {
        Self {
            hash: true,
            base_id: 0,
            magnitude: 1.0,
            logical,
        }
    }

    pub(super) fn value(base_id: i64, magnitude: f64, logical: Option<DataType>) -> Self {
        Self {
            hash: false,
            base_id,
            magnitude,
            logical,
        }
    }
}

/// The physical value of a data id.
enum Physical<'d> {
    Null,
    Int(i64),
    Real(f64),
    Text(&'d str),
}

fn physical<'d>(
    id: u32,
    dictionary: Option<&'d Dictionary>,
    enc: ColumnEncoding,
) -> Result<Physical<'d>, String> {
    if id == BLANK_DATA_ID {
        return Ok(Physical::Null);
    }
    let invalid = || format!("invalid data id {id}");
    if !enc.hash {
        if id < BLANK_DATA_ID || !enc.magnitude.is_finite() || enc.magnitude == 0.0 {
            return Err(invalid());
        }
        let v = enc.base_id.checked_add(i64::from(id)).ok_or_else(invalid)?;
        return Ok(if enc.magnitude == 1.0 {
            Physical::Int(v)
        } else {
            Physical::Real(v as f64 / enc.magnitude)
        });
    }
    let i = id
        .checked_sub(FIRST_DATA_ID)
        .and_then(|i| usize::try_from(i).ok())
        .ok_or_else(invalid)?;
    match dictionary.ok_or_else(invalid)? {
        Dictionary::Long(v) => v.get(i).map(|x| Physical::Int(*x)),
        Dictionary::Real(v) => v.get(i).map(|x| Physical::Real(*x)),
        Dictionary::String(v) => v.get(i).map(|x| Physical::Text(x.as_str())),
    }
    .ok_or_else(invalid)
}

fn real_to_i64(v: f64) -> Option<i64> {
    let r = v.round();
    (r.is_finite() && r >= i64::MIN as f64 && r < i64::MAX as f64).then_some(r as i64)
}

/// The value of one data id, as the column's data type reads it.
fn value_of(
    id: u32,
    dictionary: Option<&Dictionary>,
    enc: ColumnEncoding,
) -> Result<CellValue, String> {
    let p = physical(id, dictionary, enc)?;
    let bad = |what: &str| format!("data id {id}: {what} cannot be read as {:?}", enc.logical);
    Ok(match (enc.logical, p) {
        (_, Physical::Null) => CellValue::Null,
        (Some(DataType::Binary), Physical::Text(s)) => {
            CellValue::Binary(base64_decode(s).ok_or_else(|| bad("text"))?)
        }
        (_, Physical::Text(s)) => CellValue::Text(s.to_string()),
        (Some(DataType::Int64), Physical::Int(v)) => CellValue::Int(v),
        (Some(DataType::Int64), Physical::Real(v)) => {
            CellValue::Int(real_to_i64(v).ok_or_else(|| bad("a real"))?)
        }
        (Some(DataType::Decimal), Physical::Int(v)) => CellValue::Decimal(v),
        (Some(DataType::Decimal), Physical::Real(v)) => {
            CellValue::Decimal(real_to_i64(v).ok_or_else(|| bad("a real"))?)
        }
        (Some(DataType::Double), Physical::Int(v)) => CellValue::Real(v as f64),
        (Some(DataType::DateTime), Physical::Int(v)) => CellValue::DateTime(v as f64),
        (Some(DataType::DateTime), Physical::Real(v)) => CellValue::DateTime(v),
        (Some(DataType::Boolean), Physical::Int(v)) => CellValue::Bool(v != 0),
        (Some(DataType::Boolean), Physical::Real(v)) => CellValue::Bool(v != 0.0),
        (_, Physical::Int(v)) => CellValue::Int(v),
        (_, Physical::Real(v)) => CellValue::Real(v),
    })
}

/// Memory a value takes in a `Vec<CellValue>`: the cell and its text or bytes.
fn value_bytes(v: &CellValue) -> u64 {
    let heap = match v {
        CellValue::Text(s) => s.len(),
        CellValue::Binary(b) => b.len(),
        _ => 0,
    };
    (std::mem::size_of::<CellValue>() as u64).saturating_add(heap as u64)
}

/// The values of data ids (one per row): each distinct id is read once. The values may take
/// at most `max_bytes` of memory ([`value_bytes`]): a few bytes of run-length segment can
/// declare millions of rows of one long text.
pub(super) fn ids_to_values(
    ids: &[u32],
    dictionary: Option<&Dictionary>,
    enc: ColumnEncoding,
    max_bytes: u64,
) -> Result<Vec<CellValue>, String> {
    let cell = std::mem::size_of::<CellValue>() as u64;
    let fits = usize::try_from(max_bytes / cell.max(1)).unwrap_or(usize::MAX);
    let mut cache: HashMap<u32, (CellValue, u64)> = HashMap::new();
    let mut out = Vec::with_capacity(ids.len().min(fits));
    let mut used: u64 = 0;
    for &id in ids {
        let (v, bytes) = match cache.get(&id) {
            Some((v, bytes)) => (v, *bytes),
            None => {
                let v = value_of(id, dictionary, enc)?;
                let bytes = value_bytes(&v);
                let (v, _) = cache.entry(id).or_insert((v, bytes));
                (&*v, bytes)
            }
        };
        used = used.saturating_add(bytes);
        if used > max_bytes {
            return Err(format!(
                "the column's values take more than {max_bytes} bytes in memory"
            ));
        }
        out.push(v.clone());
    }
    Ok(out)
}

/// Distinct data ids of `ids` (first-seen order) with their values, within `max_bytes` (see
/// [`ids_to_values`]).
pub(super) fn distinct_entries(
    ids: &[u32],
    dictionary: Option<&Dictionary>,
    enc: ColumnEncoding,
    max_bytes: u64,
) -> Result<Vec<(u32, CellValue)>, String> {
    let mut seen = HashSet::new();
    let distinct: Vec<u32> = ids.iter().copied().filter(|id| seen.insert(*id)).collect();
    let values = ids_to_values(&distinct, dictionary, enc, max_bytes)?;
    Ok(distinct.into_iter().zip(values).collect())
}

/// Binary values as the base64 text they are stored as.
pub(super) fn binary_text(b: &[u8]) -> String {
    base64_encode(b)
}

/// A stored column: data ids per row (partitions in storage order) and how to read them.
pub(super) struct StoredColumn {
    pub ids: Vec<u32>,
    pub encoding: ColumnEncoding,
    pub dictionary: Option<Dictionary>,
    /// Memory its values may take once read ([`DecodeLimits::max_column_bytes`]).
    pub max_value_bytes: u64,
}

impl StoredColumn {
    /// The value of each row.
    pub(super) fn values(&self) -> Result<Vec<CellValue>, String> {
        self.values_for(&self.ids)
    }

    /// The values of some of the column's data ids.
    pub(super) fn values_for(&self, ids: &[u32]) -> Result<Vec<CellValue>, String> {
        ids_to_values(
            ids,
            self.dictionary.as_ref(),
            self.encoding,
            self.max_value_bytes,
        )
    }

    /// Distinct data ids of the rows (first-seen order) with their values.
    pub(super) fn distinct_entries(&self) -> Result<Vec<(u32, CellValue)>, String> {
        distinct_entries(
            &self.ids,
            self.dictionary.as_ref(),
            self.encoding,
            self.max_value_bytes,
        )
    }
}

pub(super) fn decode_limits() -> DecodeLimits {
    DecodeLimits {
        max_rows: MAX_ROWS as u64,
        ..DecodeLimits::DEFAULT
    }
}

/// Reads stored columns: metadata rows of the current stage, files from the original backup or
/// added by an earlier stage.
pub(super) struct Store<'s> {
    t: &'s MetadataTables,
    archive: &'s AbfArchive,
    overlay: &'s HashMap<String, Vec<u8>>,
    /// Caps on reading columns back (`max_rows` at most [`MAX_ROWS`]).
    limits: DecodeLimits,
    /// Renames not applied to `t` yet: new table name → stored name, (new table, new column) →
    /// stored column name (lower-cased keys).
    tables_renamed: HashMap<String, String>,
    columns_renamed: HashMap<(String, String), String>,
}

impl<'s> Store<'s> {
    pub(super) fn new(
        t: &'s MetadataTables,
        archive: &'s AbfArchive,
        overlay: &'s HashMap<String, Vec<u8>>,
        limits: DecodeLimits,
    ) -> Self {
        Self {
            t,
            archive,
            overlay,
            limits: DecodeLimits {
                max_rows: limits.max_rows.min(MAX_ROWS as u64),
                ..limits
            },
            tables_renamed: HashMap::new(),
            columns_renamed: HashMap::new(),
        }
    }

    /// Names of the edited model resolved through pending renames (see [`Changes`]).
    pub(super) fn with_renames(mut self, ch: &Changes) -> Self {
        for (old, new) in &ch.renamed_tables {
            self.tables_renamed.insert(new.to_lowercase(), old.clone());
        }
        for (table, old, new) in &ch.renamed_columns {
            self.columns_renamed
                .insert((table.to_lowercase(), new.to_lowercase()), old.clone());
        }
        self
    }

    fn stored_column_name(&self, table: &str, column: &str) -> String {
        self.columns_renamed
            .get(&(table.to_lowercase(), column.to_lowercase()))
            .cloned()
            .unwrap_or_else(|| column.to_string())
    }

    fn row(&self, table: &str, id: i64) -> Option<&'s MetaRow> {
        self.t.rows(table).iter().find(|r| int(r, "ID") == Some(id))
    }

    fn table_id(&self, name: &str) -> Option<i64> {
        let name = self
            .tables_renamed
            .get(&name.to_lowercase())
            .map_or(name, String::as_str);
        let users: Vec<&MetaRow> = self
            .t
            .rows("Table")
            .iter()
            .filter(|r| int(r, "SystemFlags").unwrap_or(0) & 1 == 0)
            .collect();
        users
            .iter()
            .find(|r| text(r, "Name") == Some(name))
            .or_else(|| {
                users
                    .iter()
                    .find(|r| text(r, "Name").is_some_and(|n| eq(n, name)))
            })
            .and_then(|r| int(r, "ID"))
    }

    fn partition_record_count(&self, p: &MetaRow) -> Option<(i64, i64, u64)> {
        let ps = int(p, "PartitionStorageID").and_then(|ps| self.row("PartitionStorage", ps))?;
        let n = int(ps, "SegmentMapStorageID")
            .and_then(|sm| self.row("SegmentMapStorage", sm))
            .and_then(|sm| int(sm, "RecordCount"))
            .and_then(|n| u64::try_from(n).ok())?;
        Some((
            int(ps, "StoragePosition").unwrap_or(0),
            int(ps, "ID").unwrap_or(0),
            n,
        ))
    }

    /// Rows of each partition of `table`, in storage order.
    pub(super) fn partition_rows(&self, table: &str) -> Option<Vec<u64>> {
        let tid = self.table_id(table)?;
        let mut parts = Vec::new();
        for p in self
            .t
            .rows("Partition")
            .iter()
            .filter(|p| int(p, "TableID") == Some(tid))
        {
            parts.push(self.partition_record_count(p)?);
        }
        parts.sort_unstable();
        Some(parts.into_iter().map(|(_, _, n)| n).collect())
    }

    /// Rows stored for `table` (sum of its partitions), `None` when it has no stored data.
    pub(super) fn table_rows(&self, table: &str) -> Option<u64> {
        let parts = self.partition_rows(table)?;
        (!parts.is_empty()).then(|| parts.iter().fold(0u64, |a, &n| a.saturating_add(n)))
    }

    fn file(&self, id: i64) -> Option<Cow<'s, [u8]>> {
        let f = self.row("StorageFile", id)?;
        let name = text(f, "FileName")?;
        let folder = int(f, "StorageFolderID")
            .and_then(|fid| self.row("StorageFolder", fid))
            .and_then(|r| text(r, "Path"))
            .unwrap_or("");
        let path = if folder.is_empty() {
            name.to_string()
        } else {
            format!("{folder}/{name}")
        };
        let key = path.replace('\\', "/").to_lowercase();
        if let Some(b) = self.overlay.get(&key) {
            return Some(Cow::Borrowed(b.as_slice()));
        }
        self.archive.read_file(path.as_str()).ok()
    }

    /// The `Column` row of a stored column.
    fn column_row(&self, table: &str, column: &str) -> Result<&'s MetaRow, String> {
        let object = format!("'{table}'[{column}]");
        let stored_column = self.stored_column_name(table, column);
        let tid = self
            .table_id(table)
            .ok_or_else(|| format!("{object}: the table has no stored data"))?;
        self.t
            .rows("Column")
            .iter()
            .filter(|c| int(c, "TableID") == Some(tid))
            .find(|c| {
                text(c, "ExplicitName")
                    .or_else(|| text(c, "InferredName"))
                    .is_some_and(|n| eq(n, &stored_column))
            })
            .ok_or_else(|| format!("{object}: the column has no stored data"))
    }

    /// Data ids of one `.idf` with its `.idfmeta`, appended to `out`.
    fn decode_into(
        &self,
        object: &str,
        idf: i64,
        meta: i64,
        out: &mut Vec<u32>,
    ) -> Result<(), String> {
        let missing = |what: &str| format!("{object}: stored {what} is missing");
        let idf = self.file(idf).ok_or_else(|| missing("segment file"))?;
        let meta = self
            .file(meta)
            .ok_or_else(|| missing("segment statistics"))?;
        let meta = parse_idfmeta(&meta).map_err(|e| format!("{object}: {e}"))?;
        decode_idf(&idf, &meta, self.limits.max_rows, out).map_err(|e| format!("{object}: {e}"))
    }

    /// The member order of a stored column's attribute hierarchy: the first
    /// `DistinctDataCount` values of its `H$` table's `POS_TO_ID` column.
    pub(super) fn hierarchy_members(&self, table: &str, column: &str) -> Result<Vec<u32>, String> {
        let object = format!("'{table}'[{column}]");
        let missing = |what: &str| format!("{object}: stored {what} is missing");
        let c = self.column_row(table, column)?;
        let ahs = int(c, "AttributeHierarchyID")
            .and_then(|a| self.row("AttributeHierarchy", a))
            .and_then(|a| int(a, "AttributeHierarchyStorageID"))
            .and_then(|a| self.row("AttributeHierarchyStorage", a))
            .ok_or_else(|| missing("attribute hierarchy"))?;
        let count = int(ahs, "DistinctDataCount")
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| format!("{object}: the column has no attribute hierarchy"))?;
        let sys = int(ahs, "SystemTableID")
            .filter(|&s| s != 0)
            .ok_or_else(|| format!("{object}: the column has no attribute hierarchy"))?;
        let pos = self
            .t
            .rows("Column")
            .iter()
            .filter(|c| int(c, "TableID") == Some(sys))
            .find(|c| text(c, "ExplicitName") == Some("POS_TO_ID"))
            .ok_or_else(|| missing("POS_TO_ID column"))?;
        let cs = int(pos, "ColumnStorageID").ok_or_else(|| missing("POS_TO_ID storage"))?;
        let cps = self
            .t
            .rows("ColumnPartitionStorage")
            .iter()
            .find(|r| int(r, "ColumnStorageID") == Some(cs))
            .ok_or_else(|| missing("POS_TO_ID segments"))?;
        let idf = int(cps, "StorageFileID").ok_or_else(|| missing("POS_TO_ID file"))?;
        let meta = int(cps, "SegmentStorageID")
            .and_then(|s| self.row("SegmentStorage", s))
            .and_then(|s| int(s, "StorageFileID"))
            .ok_or_else(|| missing("POS_TO_ID statistics"))?;
        let mut members = Vec::new();
        self.decode_into(&object, idf, meta, &mut members)?;
        if members.len() < count {
            return Err(format!(
                "{object}: the stored attribute hierarchy is truncated"
            ));
        }
        members.truncate(count);
        Ok(members)
    }

    /// A stored column's data ids (partitions in storage order), encoding and dictionary.
    pub(super) fn column(&self, table: &str, column: &str) -> Result<StoredColumn, String> {
        let object = format!("'{table}'[{column}]");
        let c = self.column_row(table, column)?;
        let missing = |what: &str| format!("{object}: stored {what} is missing");
        let cs_id = int(c, "ColumnStorageID").ok_or_else(|| missing("column storage"))?;
        let cs = self
            .row("ColumnStorage", cs_id)
            .ok_or_else(|| missing("column storage"))?;
        let ds = int(cs, "DictionaryStorageID")
            .and_then(|d| self.row("DictionaryStorage", d))
            .ok_or_else(|| missing("dictionary storage"))?;
        let logical = int(c, "ExplicitDataType")
            .filter(|t| *t != 1)
            .or_else(|| int(c, "InferredDataType"))
            .map(data_type_of_code);
        let encoding = match int(ds, "Type") {
            Some(1) => ColumnEncoding::hash(logical),
            Some(2) => ColumnEncoding::value(
                int(ds, "BaseId").unwrap_or(0),
                real(ds, "Magnitude").unwrap_or(1.0),
                logical,
            ),
            other => {
                return Err(format!(
                    "{object}: dictionary storage type {other:?} is not supported"
                ));
            }
        };
        // A hash-encoded column holding only blanks has no `.dictionary` (`StorageFileID` 0).
        let dictionary = match int(ds, "StorageFileID").filter(|&f| f != 0) {
            Some(f) if encoding.hash => {
                let bytes = self.file(f).ok_or_else(|| missing("dictionary"))?;
                Some(parse_dictionary(&bytes, &self.limits).map_err(|e| format!("{object}: {e}"))?)
            }
            _ => None,
        };
        let mut parts: Vec<(i64, i64, i64)> = Vec::new();
        for cps in self
            .t
            .rows("ColumnPartitionStorage")
            .iter()
            .filter(|r| int(r, "ColumnStorageID") == Some(cs_id))
        {
            let idf = int(cps, "StorageFileID").ok_or_else(|| missing("segment file"))?;
            let meta = int(cps, "SegmentStorageID")
                .and_then(|s| self.row("SegmentStorage", s))
                .and_then(|s| int(s, "StorageFileID"))
                .ok_or_else(|| missing("segment statistics"))?;
            let order = int(cps, "PartitionStorageID")
                .and_then(|p| self.row("PartitionStorage", p))
                .and_then(|p| int(p, "StoragePosition"))
                .unwrap_or(0);
            parts.push((order, idf, meta));
        }
        parts.sort_by_key(|p| p.0);
        let mut ids = Vec::new();
        for (_, idf, meta) in parts {
            self.decode_into(&object, idf, meta, &mut ids)?;
        }
        Ok(StoredColumn {
            ids,
            encoding,
            dictionary,
            max_value_bytes: self.limits.max_column_bytes,
        })
    }
}

/// TOM data-type code → the model's data type.
fn data_type_of_code(code: i64) -> DataType {
    match code {
        2 => DataType::String,
        6 => DataType::Int64,
        8 => DataType::Double,
        9 => DataType::DateTime,
        10 => DataType::Decimal,
        11 => DataType::Boolean,
        17 => DataType::Binary,
        20 => DataType::Variant,
        _ => DataType::Unknown,
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn value_encoded_ids_follow_the_column_type() {
        let int = ColumnEncoding::value(-2, 1.0, Some(DataType::Int64));
        assert_eq!(
            ids_to_values(&[2, 3, 7], None, int, u64::MAX).unwrap(),
            vec![CellValue::Null, CellValue::Int(1), CellValue::Int(5)]
        );
        // Decimals stored as value × 10⁴ with a magnitude of 10⁻⁴ (whole numbers).
        let dec = ColumnEncoding::value(0, 1e-4, Some(DataType::Decimal));
        assert_eq!(
            ids_to_values(&[12], None, dec, u64::MAX).unwrap(),
            vec![CellValue::Decimal(120_000)]
        );
        let dict = Dictionary::String(vec!["AQI=".into()]);
        let bin = ColumnEncoding::hash(Some(DataType::Binary));
        assert_eq!(
            ids_to_values(&[3], Some(&dict), bin, u64::MAX).unwrap(),
            vec![CellValue::Binary(vec![1, 2])]
        );
        assert!(ids_to_values(&[4], Some(&dict), bin, u64::MAX).is_err());
        assert!(ids_to_values(&[1], None, int, u64::MAX).is_err());
    }

    #[test]
    fn values_read_back_stay_within_their_memory_budget() {
        // One long text repeated on every row, as a single run-length entry can declare.
        let dict = Dictionary::String(vec!["x".repeat(4096)]);
        let text = ColumnEncoding::hash(Some(DataType::String));
        let ids = vec![3u32; 1000];
        let one = value_bytes(&CellValue::Text("x".repeat(4096)));
        assert_eq!(
            ids_to_values(&ids, Some(&dict), text, one * 1000)
                .unwrap()
                .len(),
            1000
        );
        let err = ids_to_values(&ids, Some(&dict), text, one * 1000 - 1).unwrap_err();
        assert!(err.contains("bytes in memory"), "{err}");
        assert!(distinct_entries(&ids, Some(&dict), text, one).is_ok());
        let int = ColumnEncoding::value(0, 1.0, Some(DataType::Int64));
        assert!(ids_to_values(&vec![5u32; 1 << 20], None, int, 1 << 20).is_err());
    }
}
