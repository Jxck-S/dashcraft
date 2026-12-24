// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
// Source: crates/pbix/src/structural.rs (DataModelEditor)
//! [`DataModelEditor`]: an existing `DataModel` (or ABF backup) edited into a new one.

use std::collections::HashMap;

use serde_json::Value;

use super::diff::{base_table, diff, without_tables};
use super::encoder::Encoder;
use super::store::{Store, decode_limits};
use super::{
    Changes, DataModelError as Error, PartitionRows, StructuralData, eq, find, structural,
    structural_error,
};
use crate::abf::AbfArchive;
use crate::metadata::write::model::{Column, SemanticModel};
use crate::metadata::write::sqlite::{write_sqlitedb_at, write_structural_sqlitedb_renamed_at};
use crate::metadata::write::{
    FileToWrite, Renames, build_model, filetime_now, input_model, read_sqlitedb,
    tables_from_sqlitedb_all, tmsl,
};
use crate::metadata::{ModelOptions, load_model};
use crate::vertipaq::system::{Collation, TextStorage};
use crate::vertipaq::{CellValue, DecodeLimits};
use crate::xpress9::{
    DataModelFormat, FramingPlan, Limits, compress_datamodel, decompress_datamodel, detect_format,
};

/// Rows per segment Power BI Desktop writes (2^20).
const DEFAULT_SEGMENT_ROWS: u64 = 1 << 20;

/// An existing `DataModel` part (XPress9-compressed, or a plain ABF backup) whose model is edited
/// and written back as a new part: metadata-only edits rewrite `metadata.sqlitedb`; structural
/// ones (tables, columns, relationships and user hierarchies added or replaced) also encode the
/// new VertiPaq storage from caller-supplied values ([`StructuralData`]) and add and remove the
/// backup files that go with it. The files of every untouched table are kept as they are.
///
/// Models are TMSL JSON (a `model` object, or a database object holding one), as
/// [`crate::metadata::write::apply`] takes them. Every write reads its result back before it is
/// returned: the encoded columns decode to the given values, the backup parses, its metadata
/// loads, and a compressed part decompresses to the written backup.
#[derive(Debug, Clone)]
pub struct DataModelEditor {
    /// The part was XPress9-compressed (it is written back so).
    compressed: bool,
    /// The uncompressed backup.
    archive: AbfArchive,
    /// The stored model.
    base: SemanticModel,
    segment_rows: u64,
    /// Caps on reading stored columns back.
    decode: DecodeLimits,
}

/// The `metadata.sqlitedb` image of a backup.
fn sqlitedb_of(archive: &AbfArchive) -> Result<Vec<u8>, Error> {
    let file = archive.metadata_file().ok_or(Error::NoMetadata)?;
    Ok(archive.read_file(file)?.into_owned())
}

/// A key of the files of one write: `/` separators, lower case.
fn file_key(path: &str) -> String {
    path.replace('\\', "/").to_lowercase()
}

impl DataModelEditor {
    /// Opens a `DataModel` part (XPress9-compressed within `limits`, or an uncompressed ABF
    /// backup) and reads its model.
    pub fn open(part: &[u8], limits: &Limits) -> Result<Self, Error> {
        let compressed = match detect_format(part) {
            Some(DataModelFormat::Uncompressed) => false,
            Some(_) => true,
            None => return Err(Error::NotDataModel),
        };
        let abf = if compressed {
            decompress_datamodel(part, limits)?
        } else {
            part.to_vec()
        };
        let archive = AbfArchive::parse(abf)?;
        let base = read_sqlitedb(&sqlitedb_of(&archive)?)?;
        Ok(Self {
            compressed,
            archive,
            base,
            segment_rows: DEFAULT_SEGMENT_ROWS,
            decode: decode_limits(),
        })
    }

    /// Caps on reading stored columns back ([`column_values`](Self::column_values), and the
    /// stored columns a structural write re-reads): rows per column (at most 2^28),
    /// dictionary entries and bytes, and the memory of one column's values
    /// (`max_column_bytes`). [`DecodeLimits::DEFAULT`] with 2^28 rows by default; a read or
    /// write that needs more fails with an error.
    #[must_use]
    pub fn with_decode_limits(mut self, limits: DecodeLimits) -> Self {
        self.decode = limits;
        self
    }

    /// Rows per segment of the columns this editor writes: 2^20 by default, as Power BI Desktop
    /// writes them. A smaller size lets tests cover segment boundaries without millions of rows;
    /// 0 keeps the default.
    #[must_use]
    pub fn with_segment_rows(mut self, rows: u64) -> Self {
        if rows > 0 {
            self.segment_rows = rows;
        }
        self
    }

    /// The stored model as a TMSL `model` object.
    pub fn base(&self) -> Value {
        tmsl::to_tmsl(&self.base)
    }

    /// Whether the part was XPress9-compressed (writes keep it so).
    pub fn is_compressed(&self) -> bool {
        self.compressed
    }

    /// Bytes of the decompressed backup the editor holds in memory.
    pub fn backup_len(&self) -> usize {
        self.archive.as_bytes().len()
    }

    /// Structural differences of `model` (TMSL) from the stored model.
    pub fn changes(&self, model: &Value) -> Result<Changes, Error> {
        Ok(diff(&self.base, &self.edited(model)?))
    }

    /// [`changes`](Self::changes) plus a refresh of `refresh` (Desktop's "Refresh data"): each
    /// of those tables that the stored model has and `model` keeps is replaced (new data, same
    /// definition), as a table whose partitions changed is. Unknown names are left out.
    pub fn changes_refreshing(&self, model: &Value, refresh: &[String]) -> Result<Changes, Error> {
        Ok(self.changes_of(&self.edited(model)?, refresh))
    }

    /// The edited model model (TMSL) as the writer takes it. A table that the stored model
    /// keeps but that lists no row-number column (TMSL as Desktop's DataModelSchema writes it
    /// leaves the engine's implicit row-number columns out) keeps its stored one.
    fn edited(&self, model: &Value) -> Result<SemanticModel, Error> {
        let mut model = input_model(model, None)?;
        let mut implicit = Vec::new();
        for (i, t) in model.tables.iter().enumerate() {
            if t.columns.iter().any(Column::is_row_number) {
                continue;
            }
            let Some(b) = base_table(&self.base, &model, t) else {
                continue;
            };
            if let Some((at, c)) = b
                .columns
                .iter()
                .enumerate()
                .find(|(_, c)| c.is_row_number())
            {
                implicit.push((i, at, c.clone()));
            }
        }
        for (i, at, c) in implicit {
            if let Some(t) = model.tables.get_mut(i) {
                let at = at.min(t.columns.len());
                t.columns.insert(at, c);
            }
        }
        Ok(model)
    }

    fn changes_of(&self, model: &SemanticModel, refresh: &[String]) -> Changes {
        let mut ch = diff(&self.base, model);
        for name in refresh {
            let Some(t) = find(&model.tables, name, |t| &t.name) else {
                continue;
            };
            let kept = base_table(&self.base, model, t).is_some();
            let listed = ch
                .added_tables
                .iter()
                .chain(&ch.replaced_tables)
                .any(|x| eq(x, &t.name));
            if kept && !listed {
                ch.replaced_tables.push(t.name.clone());
            }
        }
        ch
    }

    /// Runs `f` over the stored columns.
    fn with_store<T>(&self, f: impl FnOnce(&Store<'_>) -> Result<T, Error>) -> Result<T, Error> {
        let t = tables_from_sqlitedb_all(&sqlitedb_of(&self.archive)?)?;
        let overlay = HashMap::new();
        f(&Store::new(&t, &self.archive, &overlay, self.decode))
    }

    /// Rows of each stored partition of `table`, in storage order (`None` when it has no
    /// stored data).
    pub fn partition_rows(&self, table: &str) -> Result<Option<Vec<u64>>, Error> {
        self.with_store(|s| Ok(s.partition_rows(table)))
    }

    /// Rows stored for `table` (sum of its partitions), `None` when it has no stored data.
    pub fn row_count(&self, table: &str) -> Result<Option<u64>, Error> {
        self.with_store(|s| Ok(s.table_rows(table)))
    }

    /// The stored values of a column, one per row (partitions in storage order).
    pub fn column_values(&self, table: &str, column: &str) -> Result<Vec<CellValue>, Error> {
        self.with_store(|store| {
            let s = store.column(table, column).map_err(structural)?;
            s.values()
                .map_err(|e| structural(format!("'{table}'[{column}]: {e}")))
        })
    }

    /// The distinct values of a stored column in the sort order its attribute hierarchy holds
    /// (the `H$` table's `POS_TO_ID`, blank included).
    pub fn column_sort_order(&self, table: &str, column: &str) -> Result<Vec<CellValue>, Error> {
        self.with_store(|store| {
            let s = store.column(table, column).map_err(structural)?;
            let members = store.hierarchy_members(table, column).map_err(structural)?;
            s.values_for(&members)
                .map_err(|e| structural(format!("'{table}'[{column}]: {e}")))
        })
    }

    /// Writes `model` (TMSL) with `data` into a new `DataModel` part, stamped with the current
    /// time.
    pub fn write(&self, model: &Value, data: &StructuralData) -> Result<Vec<u8>, Error> {
        self.write_at(model, data, filetime_now()?)
    }

    /// [`write`](Self::write) with an explicit clock (Windows FILETIME ticks): the same inputs
    /// give the same bytes.
    pub fn write_at(
        &self,
        model: &Value,
        data: &StructuralData,
        now: i64,
    ) -> Result<Vec<u8>, Error> {
        self.write_refreshed(model, data, &[], &[], now)
    }

    /// [`write_at`](Self::write_at) for new or replaced tables of several partitions: each
    /// partition gets its own segments (one dictionary, `.hidx` and `H$` per column; row
    /// numbers continue across partitions), `partitions` giving each one's rows.
    pub fn write_partitioned(
        &self,
        model: &Value,
        data: &StructuralData,
        partitions: &[PartitionRows],
        now: i64,
    ) -> Result<Vec<u8>, Error> {
        self.write_refreshed(model, data, partitions, &[], now)
    }

    /// [`write_partitioned`](Self::write_partitioned) with the tables `refresh` given new data
    /// although their definition did not change
    /// ([`changes_refreshing`](Self::changes_refreshing)): `data` holds every column of each of
    /// them. The other tables' storage files are kept as they are; the relationships that touch
    /// a refreshed table get new indexes.
    pub fn write_refreshed(
        &self,
        model: &Value,
        data: &StructuralData,
        partitions: &[PartitionRows],
        refresh: &[String],
        now: i64,
    ) -> Result<Vec<u8>, Error> {
        self.write_model(&self.edited(model)?, data, partitions, refresh, now)
    }

    pub(super) fn write_model(
        &self,
        model: &SemanticModel,
        data: &StructuralData,
        partitions: &[PartitionRows],
        refresh: &[String],
        now: i64,
    ) -> Result<Vec<u8>, Error> {
        let archive = &self.archive;
        let sqlitedb = sqlitedb_of(archive)?;
        let changes = self.changes_of(model, refresh);
        let mut removes: Vec<String> = Vec::new();
        let mut adds: Vec<FileToWrite> = Vec::new();
        let new_sqlitedb = if changes.is_empty() {
            write_sqlitedb_at(&sqlitedb, model, now)?
        } else {
            let culture = model.culture.as_deref().unwrap_or("en-US");
            let mut enc = Encoder {
                model,
                data,
                partitions,
                collation: Collation::for_culture(culture),
                keys: TextStorage::for_culture(culture, false),
                cache: HashMap::new(),
                segment_rows: self.segment_rows,
            };
            enc.check_data(&changes)?;
            let renames = Renames {
                tables: changes.renamed_tables.clone(),
                columns: changes
                    .renamed_columns
                    .iter()
                    .map(|(t, old, new)| {
                        let old_table = changes
                            .renamed_tables
                            .iter()
                            .find(|(_, n)| n == t)
                            .map_or(t.clone(), |(o, _)| o.clone());
                        (old_table, old.clone(), new.clone())
                    })
                    .collect(),
            };
            // A replaced table is removed first (with what depends on it), then added back.
            let mut stages = Vec::new();
            if !changes.replaced_tables.is_empty() {
                stages.push(without_tables(model, &changes.replaced_tables));
            }
            stages.push(model.clone());
            let mut current = sqlitedb.clone();
            let mut overlay: HashMap<String, Vec<u8>> = HashMap::new();
            for (i, stage) in stages.iter().enumerate() {
                let tables = tables_from_sqlitedb_all(&current)?;
                let stage_base = build_model(&tables)?;
                let stage_changes = if i == 0 {
                    diff(&self.base, stage)
                } else {
                    diff(&stage_base, stage)
                };
                let store = Store::new(&tables, archive, &overlay, self.decode);
                let store = if i == 0 {
                    store.with_renames(&changes)
                } else {
                    store
                };
                let encoded = enc.encode_stage(&stage_changes, stage, &store)?;
                let empty = Renames::default();
                let w = write_structural_sqlitedb_renamed_at(
                    &current,
                    if i == 0 { &renames } else { &empty },
                    stage,
                    &encoded,
                    now,
                )
                .map_err(structural_error)?;
                for r in w.plan.remove {
                    let key = file_key(&r);
                    if overlay.remove(&key).is_some() {
                        adds.retain(|a| file_key(&a.path) != key);
                    } else {
                        removes.push(r);
                    }
                }
                for a in w.plan.add {
                    overlay.insert(file_key(&a.path), a.bytes.clone());
                    adds.push(a);
                }
                current = w.sqlitedb;
            }
            current
        };
        let mut writer = archive.to_writer()?;
        for r in &removes {
            writer.remove(r)?;
        }
        for a in adds {
            writer.add(&a.path, a.bytes)?;
        }
        if new_sqlitedb != sqlitedb {
            writer.replace_metadata_sqlitedb(new_sqlitedb)?;
        }
        let new_abf = writer.finish()?;
        // Read back: the backup parses and its metadata loads as a model with storage.
        let back = AbfArchive::parse(new_abf.clone())?;
        load_model(&back, &ModelOptions::default())
            .map_err(|_| Error::Verify("the written backup's metadata does not load"))?;
        if !self.compressed {
            return Ok(new_abf);
        }
        let out = compress_datamodel(&new_abf, &FramingPlan::new())?;
        let limits = Limits::DEFAULT.with_max_output_bytes(new_abf.len() as u64);
        if decompress_datamodel(&out, &limits)? != new_abf {
            return Err(Error::Verify(
                "the compressed DataModel does not decode to the written backup",
            ));
        }
        Ok(out)
    }
}
