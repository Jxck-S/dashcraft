// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
// Source: crates/pbix/src/structural.rs, crates/pbix/src/fresh.rs
//! The PBIX `DataModel` builder and editor: a semantic model and its VertiPaq data written as a
//! `DataModel` part (an ABF backup, XPress9-framed as Power BI Desktop writes it).
//!
//! - [`build_data_model_at`] builds a `DataModel` from scratch: an empty database holding the
//!   model-level part of the model ([`empty_data_model_at`]: the `Model` row, query groups and
//!   shared expressions, in the backup layout the engine uses for a database it has just
//!   created), then every table, column, relationship, hierarchy, role, perspective, culture
//!   and annotation added by the editor as if the user had added them to an empty file.
//! - [`DataModelEditor`] edits an existing `DataModel`. [`DataModelEditor::changes`] diffs an
//!   edited model against the stored one ([`Changes`]); the caller supplies the values of every
//!   new table and column ([`StructuralData`]) and [`DataModelEditor::write_at`] produces the
//!   new part:
//!   1. Values are encoded ([`crate::vertipaq::encode`]: dictionary or value encoding, `.idf`,
//!      `.idfmeta`, `.hidx`), with the `H$` attribute hierarchy of each column, the `R$` index
//!      of each new relationship (keys read from the new values or decoded from the backup)
//!      and the `U$` table of each new user hierarchy ([`crate::vertipaq::system`]).
//!   2. The `metadata.sqlitedb` writer ([`crate::metadata::write`]) writes the storage rows,
//!      renames first, and lists the ABF files to remove and add.
//!   3. A table whose partitions changed (new data for an existing table) is replaced in two
//!      stages: removed with the relationships that touch it, then added back with the same
//!      name, lineage tags, measures and relationships.
//!   4. The ABF is re-packed ([`crate::AbfWriter`]), compressed like the original part
//!      (uncompressed stays uncompressed) and read back.
//!
//!   Without structural changes the write is the metadata-only writer.
//!
//! Models are TMSL JSON (a `model` object or a database object holding one), as for the
//! metadata writer. Every encoded column is decoded again and compared with its values, the
//! metadata writer reads back what it wrote, and the compressed part is decompressed and
//! compared with the backup before it is returned. Inputs are bounded: at most [`MAX_ROWS`]
//! rows per table; the base part is decompressed within the caller's [`Limits`](crate::Limits).
//! See `FORMAT-NOTES.md`, "DataModel builder and editor".
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable,
    clippy::indexing_slicing
)]

mod diff;
mod editor;
mod encoder;
mod fresh;
mod store;
#[cfg(test)]
mod tests;

use arrow::record_batch::RecordBatch;

use crate::abf::{AbfError, AbfWriteError};
use crate::metadata::write::MetadataWriteError;
use crate::vertipaq::{CellValue, VertipaqError, cells_from_arrow};
use crate::xpress9::Xpress9Error;

pub use editor::DataModelEditor;
pub use fresh::{
    build_data_model, build_data_model_at, empty_data_model, empty_data_model_at,
    set_partition_queries, set_partition_queries_at,
};

/// Most rows of one table (and of one column) a write accepts: the decoder's default row
/// limit ([`DecodeLimits::DEFAULT`](crate::DecodeLimits::DEFAULT)), so that whatever is written
/// can be read back.
pub const MAX_ROWS: usize = 1 << 28;

/// An error of the `DataModel` builder and editor.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum DataModelError {
    /// The part is not a `DataModel` (neither XPress9-framed nor an ABF backup).
    #[error("not a DataModel (no XPress9 or ABF signature)")]
    NotDataModel,
    /// The backup holds no `metadata.sqlitedb`.
    #[error("the DataModel has no metadata.sqlitedb")]
    NoMetadata,
    #[error(transparent)]
    Abf(#[from] AbfError),
    #[error(transparent)]
    AbfWrite(#[from] AbfWriteError),
    #[error(transparent)]
    Xpress9(#[from] Xpress9Error),
    #[error(transparent)]
    Metadata(#[from] MetadataWriteError),
    #[error(transparent)]
    Vertipaq(#[from] VertipaqError),
    /// A structural edit that cannot be written: missing or inconsistent data, a value the
    /// column cannot store, a relationship whose "one" side is not unique, … (every problem
    /// found, joined with `; `).
    #[error("{0}")]
    Structural(String),
    /// A check of the written part failed (an internal error: nothing is returned).
    #[error("{0}")]
    Verify(&'static str),
}

pub(crate) fn structural(msg: impl Into<String>) -> DataModelError {
    DataModelError::Structural(msg.into())
}

/// Values of one column of a new (or replaced) table, one per row.
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnValues {
    pub name: String,
    pub values: Vec<CellValue>,
}

impl ColumnValues {
    /// A column from one value per row.
    pub fn new(name: impl Into<String>, values: Vec<CellValue>) -> Self {
        ColumnValues {
            name: name.into(),
            values,
        }
    }

    /// Converts the values to the kind a column of `data_type` stores, as the engine converts
    /// a query's or a DAX expression's result to the column's type: whole numbers (also
    /// integral reals and fixed decimals, `TRUE`/`FALSE` as 1/0) for `int64`, reals for
    /// `double`, fixed decimals rounded to 4 places for `decimal`, serial dates for
    /// `dateTime`, and 0/1 for `boolean`. Blanks stay blank; other types are left as they
    /// are.
    ///
    /// # Errors
    /// [`DataModelError::Structural`] for a value the type cannot hold (text in a numeric
    /// column, a fraction in a whole-number one, a non-finite or out-of-range number).
    pub fn coerce_to(&mut self, data_type: &pbi_model::DataType) -> Result<(), DataModelError> {
        use pbi_model::DataType as T;
        const SCALE: f64 = 10_000.0;
        let name = &self.name;
        for (row, v) in self.values.iter_mut().enumerate() {
            let bad = || {
                structural(format!(
                    "column '{name}': value {v:?} at row {row} does not fit type {}",
                    data_type.as_str()
                ))
            };
            let new = match (data_type, &*v) {
                (_, CellValue::Null) => continue,
                (T::Int64, CellValue::Bool(b)) => CellValue::Int(i64::from(*b)),
                (T::Int64, CellValue::Real(r)) => {
                    if r.fract() != 0.0 || !r.is_finite() || r.abs() >= 9.2e18 {
                        return Err(bad());
                    }
                    CellValue::Int(*r as i64)
                }
                (T::Int64, CellValue::Decimal(d)) if d % 10_000 == 0 => CellValue::Int(d / 10_000),
                (T::Double, CellValue::Int(n)) => CellValue::Real(*n as f64),
                (T::Double, CellValue::Decimal(d)) => CellValue::Real(*d as f64 / SCALE),
                (T::Double, CellValue::Bool(b)) => CellValue::Real(f64::from(u8::from(*b))),
                (T::Decimal, CellValue::Int(n)) => {
                    CellValue::Decimal(n.checked_mul(10_000).ok_or_else(bad)?)
                }
                (T::Decimal, CellValue::Real(r)) => {
                    let scaled = (r * SCALE).round();
                    if !scaled.is_finite() || scaled.abs() >= 9.2e18 {
                        return Err(bad());
                    }
                    CellValue::Decimal(scaled as i64)
                }
                (T::Decimal, CellValue::Bool(b)) => CellValue::Decimal(i64::from(*b) * 10_000),
                (T::DateTime, CellValue::Real(r)) => CellValue::DateTime(*r),
                (T::Boolean, CellValue::Int(n @ (0 | 1))) => CellValue::Bool(*n == 1),
                (T::Int64, CellValue::Int(_))
                | (T::Double, CellValue::Real(_))
                | (T::Decimal, CellValue::Decimal(_))
                | (T::DateTime, CellValue::DateTime(_))
                | (T::Boolean, CellValue::Bool(_))
                | (T::String, CellValue::Text(_))
                | (T::Binary, CellValue::Binary(_)) => continue,
                (T::Int64 | T::Double | T::Decimal | T::DateTime | T::Boolean, _)
                | (T::String | T::Binary, _) => return Err(bad()),
                _ => continue,
            };
            *v = new;
        }
        Ok(())
    }
}

/// Values of every column of a new or replaced table (the row-number column excluded).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableValues {
    pub name: String,
    pub columns: Vec<ColumnValues>,
}

impl TableValues {
    /// The columns of `batch`, named by its schema ([`cells_from_arrow`] decides which Arrow
    /// types are accepted).
    pub fn from_batch(
        name: impl Into<String>,
        batch: &RecordBatch,
    ) -> Result<Self, DataModelError> {
        let name = name.into();
        let schema = batch.schema();
        let mut columns = Vec::with_capacity(batch.num_columns());
        for (field, array) in schema.fields().iter().zip(batch.columns()) {
            let values = cells_from_arrow(array.as_ref())
                .map_err(|e| structural(format!("column '{name}'[{}]: {e}", field.name())))?;
            columns.push(ColumnValues::new(field.name().clone(), values));
        }
        Ok(TableValues { name, columns })
    }

    /// Rows: the length of the first column (0 without columns).
    pub fn rows(&self) -> usize {
        self.columns.first().map_or(0, |c| c.values.len())
    }
}

/// Values of a new column of an existing table, one per stored row.
#[derive(Debug, Clone, PartialEq)]
pub struct NewColumnValues {
    pub table: String,
    pub column: String,
    pub values: Vec<CellValue>,
}

/// The data a structural write needs: see [`Changes::tables_needing_data`] and
/// [`Changes::added_columns`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StructuralData {
    pub tables: Vec<TableValues>,
    pub columns: Vec<NewColumnValues>,
}

/// Rows of each partition of a new or replaced table of several partitions (model order): the
/// values of its [`TableValues`] are those partitions' rows concatenated. See
/// [`DataModelEditor::write_partitioned`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PartitionRows {
    pub table: String,
    pub rows: Vec<u64>,
}

/// Structural differences between the stored model and an edited one. Names are the edited
/// model's, except for removals (the stored names).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    pub added_tables: Vec<String>,
    pub removed_tables: Vec<String>,
    /// Existing tables whose data is replaced: their partitions changed, a calculated column's
    /// expression or a column's data type changed, or they are refreshed
    /// ([`DataModelEditor::changes_refreshing`]). Their columns and hierarchies are written
    /// anew, so the column and hierarchy lists below leave them out.
    pub replaced_tables: Vec<String>,
    /// (old, new).
    pub renamed_tables: Vec<(String, String)>,
    /// (table, column) of kept tables.
    pub added_columns: Vec<(String, String)>,
    pub removed_columns: Vec<(String, String)>,
    /// (table, old column name, new column name), the table by its new name.
    pub renamed_columns: Vec<(String, String, String)>,
    pub added_relationships: Vec<String>,
    pub removed_relationships: Vec<String>,
    /// (table, hierarchy) of user hierarchies added to new or kept tables, or restructured
    /// (levels changed: also in `removed_hierarchies`).
    pub added_hierarchies: Vec<(String, String)>,
    /// (table, hierarchy) of kept tables, the table by its new name.
    pub removed_hierarchies: Vec<(String, String)>,
}

impl Changes {
    /// No structural change: a metadata-only save.
    pub fn is_empty(&self) -> bool {
        self.added_tables.is_empty()
            && self.removed_tables.is_empty()
            && self.replaced_tables.is_empty()
            && self.renamed_tables.is_empty()
            && self.added_columns.is_empty()
            && self.removed_columns.is_empty()
            && self.renamed_columns.is_empty()
            && self.added_relationships.is_empty()
            && self.removed_relationships.is_empty()
            && self.added_hierarchies.is_empty()
            && self.removed_hierarchies.is_empty()
    }

    /// Tables whose every column needs values: added and replaced ones.
    pub fn tables_needing_data(&self) -> impl Iterator<Item = &String> {
        self.added_tables.iter().chain(&self.replaced_tables)
    }

    /// Lists kept table `name` (the edited model's name) as replaced, without the column and
    /// hierarchy changes the diff found in it: the table is removed, then added back whole.
    fn replace_table(&mut self, name: &str) {
        let other = |(t, _): &(String, String)| !eq(t, name);
        self.added_columns.retain(other);
        self.removed_columns.retain(other);
        self.renamed_columns.retain(|(t, _, _)| !eq(t, name));
        self.added_hierarchies.retain(other);
        self.removed_hierarchies.retain(other);
        self.replaced_tables.push(name.to_string());
    }
}

fn eq(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// The item named `name`: exact match first, then ASCII case-insensitive.
fn find<'a, T>(items: &'a [T], name: &str, get: impl Fn(&T) -> &str) -> Option<&'a T> {
    items
        .iter()
        .find(|x| get(x) == name)
        .or_else(|| items.iter().find(|x| eq(get(x), name)))
}

/// Refusals of the structural metadata writer, listed.
fn structural_error(e: MetadataWriteError) -> DataModelError {
    match e {
        MetadataWriteError::UnsupportedChange(list) => DataModelError::Structural(
            list.iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; "),
        ),
        other => DataModelError::Metadata(other),
    }
}

fn to_i64(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// Fuzz entry point (`fuzz/fuzz_targets/datamodel_edit.rs`): an untrusted `DataModel` part (or
/// ABF backup) opened by the editor, its stored columns read, and written back unchanged and
/// without its first table. Never panics.
#[doc(hidden)]
pub fn fuzz_datamodel_edit(data: &[u8]) {
    use serde_json::Value;

    const NOW: i64 = 133_000_000_000_000_000;
    let Ok(editor) = DataModelEditor::open(data, &crate::xpress9::Limits::SMALL) else {
        return;
    };
    let editor = editor.with_decode_limits(crate::DecodeLimits::SMALL);
    let base = editor.base();
    let _ = editor.changes(&base);
    let tables = base
        .get("tables")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for t in tables.iter().take(4) {
        let Some(name) = t.get("name").and_then(Value::as_str) else {
            continue;
        };
        let _ = editor.row_count(name);
        let _ = editor.partition_rows(name);
        let columns = t.get("columns").and_then(Value::as_array);
        for c in columns.into_iter().flatten().take(4) {
            if let Some(column) = c.get("name").and_then(Value::as_str) {
                let _ = editor.column_values(name, column);
                let _ = editor.column_sort_order(name, column);
            }
        }
    }
    let _ = editor.write_at(&base, &StructuralData::default(), NOW);
    if tables.len() > 1 {
        let mut smaller = base.clone();
        if let Some(Value::Array(t)) = smaller.get_mut("tables") {
            t.remove(0);
        }
        if let Some(Value::Array(r)) = smaller.get_mut("relationships") {
            r.clear();
        }
        let _ = editor.changes(&smaller);
        let _ = editor.write_at(&smaller, &StructuralData::default(), NOW);
    }
}
