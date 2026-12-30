// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
// Source: crates/metadata/src/lib.rs, crates/metadata/src/write.rs
//! The `metadata.sqlitedb` writer: the inverse of the reader in [`crate::metadata`].
//!
//! The model is given as a TMSL `model` JSON object (what `model.bim` holds under `model`, or
//! the whole database object); nested objects (hierarchies, perspectives, cultures and
//! translations, calculation groups, KPIs, annotations, …) are read from their TMSL shape. The
//! writer maps it to the TMSCHEMA rows of [MS-SSAS-T] §2.2.5 and back:
//!
//! - [`fresh`] writes a new database: `DBPROPERTIES` and the 68 TMSCHEMA tables with the `CREATE`
//!   text of the engine, the `Model` row, the query groups and the shared expressions. Tables,
//!   columns, relationships and everything else are then added by [`structural`], exactly as an
//!   edit of an existing file, so a model built from scratch and an edited one share every row
//!   writer.
//! - [`apply`] writes the metadata-only part of an edit (measures, descriptions, display
//!   properties, annotations, roles, translations, perspectives, …) into a copy of a base
//!   database. Edits that need new column data (tables, columns, relationships, a column's
//!   `dataType` or `expression`) are refused with [`MetadataWriteError::UnsupportedChange`].
//! - [`structural`] also adds, removes and renames tables, columns and relationships, with every
//!   storage row (`*Storage`, `StorageFolder`, `StorageFile`, `AttributeHierarchy`, the `H$`/`R$`/
//!   `U$` system tables) and the list of ABF files to add and remove ([`StoragePlan`]). The
//!   encoded VertiPaq content of the added objects comes in [`EncodedData`].
//!
//! Matching is by name, ASCII case-insensitive (measures model-wide). New objects get IDs above
//! every ID in use and `DBPROPERTIES.MAXID` follows; changed rows get `ModifiedTime` (and
//! `StructureModifiedTime` for structural changes) set to the clock, in Windows FILETIME ticks.
//! The `_at` variants take that clock explicitly, which also seeds generated lineage tags, so
//! their output is deterministic. A write that cannot be done completely is refused as a whole:
//! nothing is written.
//!
//! Base databases are untrusted input: they are opened in memory with SQLite's defensive mode,
//! untrusted-schema mode and triggers and views off, bounded by
//! [`MetadataDb::MAX_SIZE`](crate::metadata::MetadataDb::MAX_SIZE) and
//! [`MAX_CELLS`](crate::metadata::MAX_CELLS) per table and by an estimate of the bytes loaded
//! across tables (1 GiB, column names of at most 1,024 bytes), and every rewritten database is read back
//! and compared with the intended model before it is returned. See `FORMAT-NOTES.md`
//! ("metadata.sqlitedb writer").
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable,
    clippy::indexing_slicing
)]

mod apply;
mod build;
mod codes;
mod db;
pub(crate) mod fresh;
pub(crate) mod input;
pub(crate) mod locale;
pub(crate) mod model;
mod nested;
mod spec;
pub(crate) mod sqlite;
pub(crate) mod structural;
#[cfg(test)]
mod tests;
pub(crate) mod tmsl;

use serde_json::Value;

use model::SemanticModel;

pub use input::{MetaRow, MetaValue, MetadataTables};
pub use sqlite::{COMMIT_MARKERS, DATA_CHANGE_MARKER};
pub use structural::data::{
    AttributeHierarchyData, ColumnStatistics, ColumnStorageData, DictionaryData, EncodedData,
    EncodedHierarchy, EncodedNewColumn, EncodedPartition, EncodedRelationship, EncodedTable,
    FileToWrite, PartitionSegments, SegmentMap, StoragePlan, SystemColumnData, SystemTableData,
};
pub use structural::rename::Renames;
pub use structural::{ROW_NUMBER_NAME, UserHierarchyDef};

/// An error of the `metadata.sqlitedb` writer.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum MetadataWriteError {
    /// The base database has no `Model` row.
    #[error("metadata has no `Model` row")]
    NoModel,
    /// The base bytes are not an SQLite database.
    #[error("not an SQLite database")]
    NotSqlite,
    /// The base database is larger than
    /// [`MetadataDb::MAX_SIZE`](crate::metadata::MetadataDb::MAX_SIZE).
    #[error("metadata.sqlitedb of {size} bytes exceeds the {limit}-byte limit")]
    TooLarge { size: u64, limit: u64 },
    #[error("metadata.sqlitedb: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// The edited model differs from the base in ways that cannot be written (they need new
    /// VertiPaq data the caller did not supply, or the writer does not support them). Lists
    /// every such difference; nothing was written.
    #[error("unsupported model change: {}", list(.0))]
    UnsupportedChange(Vec<UnsupportedChange>),
    /// The model or the base metadata is invalid or inconsistent (not a JSON object, duplicate
    /// IDs, ID overflow, a row the edit needs is missing, a value that does not fit the table
    /// schema, a result that does not read back as the intended model, …).
    #[error("cannot write metadata: {0}")]
    Invalid(String),
}

pub(crate) use MetadataWriteError as Error;

/// One difference between the base and the edited model that the writer cannot write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsupportedChange {
    /// What changed, e.g. "column added" or "dataType changed".
    pub what: String,
    /// The object, e.g. `column 'Sales'[Amount]`.
    pub object: String,
}

impl std::fmt::Display for UnsupportedChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.object, self.what)
    }
}

fn list(changes: &[UnsupportedChange]) -> String {
    changes
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

/// The result of [`structural`]: the new `metadata.sqlitedb` image, the ABF files to remove and
/// add with it, and the model as written (TMSL `model` object): the input plus what the writer
/// generated (the row-number column of each new table, lineage tags of new objects that had
/// none), every collection in creation (ID) order.
#[derive(Debug, Clone, PartialEq)]
pub struct StructuralWrite {
    pub sqlitedb: Vec<u8>,
    pub plan: StoragePlan,
    pub model: Value,
}

/// The current time as Windows FILETIME ticks (100 ns since 1601-01-01 UTC).
pub fn filetime_now() -> Result<i64, MetadataWriteError> {
    apply::filetime_now()
}

/// A new `metadata.sqlitedb` for `model` (a TMSL `model` object): its model-level part (the
/// `Model` row, query groups, shared expressions). Add the tables with [`structural`] on the
/// result. Model-level properties that point at objects which do not exist yet
/// (`defaultMeasure`, an expression's `parameterValuesColumn`) are refused.
pub fn fresh(model: &Value) -> Result<Vec<u8>, MetadataWriteError> {
    fresh_at(model, filetime_now()?)
}

/// [`fresh`] with an explicit clock (FILETIME ticks) for every time column and commit marker.
pub fn fresh_at(model: &Value, now: i64) -> Result<Vec<u8>, MetadataWriteError> {
    fresh::fresh_sqlitedb_at(&input_model(model, Some(DEFAULT_MODEL_NAME))?, now)
}

/// A new `metadata.sqlitedb` for the whole `model` with the encoded VertiPaq content of its
/// tables (the fresh-PBIX path): [`fresh`], then [`structural`] on the result.
pub fn fresh_with_data(
    model: &Value,
    data: &EncodedData,
) -> Result<StructuralWrite, MetadataWriteError> {
    fresh_with_data_at(model, data, filetime_now()?)
}

/// [`fresh_with_data`] with an explicit clock (FILETIME ticks).
pub fn fresh_with_data_at(
    model: &Value,
    data: &EncodedData,
    now: i64,
) -> Result<StructuralWrite, MetadataWriteError> {
    let base = fresh_at(model, now)?;
    structural_at(&base, model, data, now)
}

/// Writes the metadata-only edits of `model` (a TMSL `model` object) into a copy of the
/// `metadata.sqlitedb` image `base`. Only the tables whose rows changed are rewritten; when the
/// model holds no difference, `base` comes back byte for byte. The commit markers
/// ([`COMMIT_MARKERS`]) move forward to the clock.
pub fn apply(base: &[u8], model: &Value) -> Result<Vec<u8>, MetadataWriteError> {
    apply_at(base, model, filetime_now()?)
}

/// [`apply`] with an explicit clock (FILETIME ticks).
pub fn apply_at(base: &[u8], model: &Value, now: i64) -> Result<Vec<u8>, MetadataWriteError> {
    sqlite::write_sqlitedb_at(base, &input_model(model, None)?, now)
}

/// Writes every difference between `base` and `model`, structural ones included: tables,
/// columns and relationships added or removed, with their storage rows and the ABF files to add
/// and remove ([`StructuralWrite::plan`]). `data` carries the encoded VertiPaq content of every
/// added table, column, relationship and user hierarchy (matched by name); a missing entry is an
/// [`UnsupportedChange`]. Other differences are written as by [`apply`].
///
/// The fresh-PBIX path is [`fresh_with_data`]: `structural(&fresh(model)?, model, data)`.
pub fn structural(
    base: &[u8],
    model: &Value,
    data: &EncodedData,
) -> Result<StructuralWrite, MetadataWriteError> {
    structural_at(base, model, data, filetime_now()?)
}

/// [`structural`] with an explicit clock (FILETIME ticks).
pub fn structural_at(
    base: &[u8],
    model: &Value,
    data: &EncodedData,
    now: i64,
) -> Result<StructuralWrite, MetadataWriteError> {
    structural_renamed_at(base, &Renames::default(), model, data, now)
}

/// [`structural_at`] after renaming tables and columns: the renames are applied to the base rows
/// first (names only; storage names and files stay), then the structural edit runs on the
/// renamed base, so `model` names the renamed objects by their new names.
pub fn structural_renamed_at(
    base: &[u8],
    renames: &Renames,
    model: &Value,
    data: &EncodedData,
    now: i64,
) -> Result<StructuralWrite, MetadataWriteError> {
    let model = input_model(model, None)?;
    let out = sqlite::write_structural_sqlitedb_renamed_at(base, renames, &model, data, now)?;
    Ok(StructuralWrite {
        sqlitedb: out.sqlitedb,
        plan: out.plan,
        model: tmsl::to_tmsl(&out.model),
    })
}

/// TOM's name of a model that does not spell one out (the name every engine-written database
/// holds).
pub(crate) const DEFAULT_MODEL_NAME: &str = "Model";

/// The writer's model of a TMSL `model` (or database) object. A model without `name` (as
/// `model.bim` files often hold) gets `default_name`: TOM's default for a fresh database, the
/// base's name for an edit (see [`with_model_name`]).
pub(crate) fn input_model(
    model: &Value,
    default_name: Option<&str>,
) -> Result<SemanticModel, MetadataWriteError> {
    let mut m = tmsl::from_tmsl(model)?;
    if let Some(name) = default_name
        && !m.extra.contains_key("name")
    {
        m.extra.insert("name".into(), Value::String(name.into()));
    }
    Ok(m)
}

/// `model` named after the `base`'s model when it spells no name, so that an omitted name is no
/// rename; borrowed when it has one (or the base has none).
pub(crate) fn with_model_name<'m>(
    model: &'m SemanticModel,
    base: &MetadataTables,
) -> std::borrow::Cow<'m, SemanticModel> {
    let base_name = base
        .rows("Model")
        .first()
        .and_then(|row| input::Row(row).raw_text("Name"));
    match base_name {
        Some(name) if !model.extra.contains_key("name") => {
            let mut out = model.clone();
            out.extra.insert("name".into(), Value::String(name.into()));
            std::borrow::Cow::Owned(out)
        }
        _ => std::borrow::Cow::Borrowed(model),
    }
}

/// The model of a `metadata.sqlitedb` image as the writer sees it (the diff base of [`apply`]
/// and [`structural`]), as a TMSL `model` object: properties at their TOM default are left out
/// and collections are in ID order. Writing it back with [`apply`] changes nothing.
pub fn read_tmsl(bytes: &[u8]) -> Result<Value, MetadataWriteError> {
    Ok(tmsl::to_tmsl(&read_sqlitedb(bytes)?))
}

/// Every table of a `metadata.sqlitedb` image as plain rows (storage tables included).
pub fn read_tables(bytes: &[u8]) -> Result<MetadataTables, MetadataWriteError> {
    tables_from_sqlitedb_all(bytes)
}

/// The user hierarchies of a TMSL table object, levels sorted by `ordinal`: the `U$` tables a
/// structural write of the table needs ([`EncodedHierarchy`]).
pub fn user_hierarchies(table: &Value) -> Vec<UserHierarchyDef> {
    let mut t = model::Table::default();
    if let Some(h) = table.get("hierarchies") {
        t.extra.insert("hierarchies".into(), h.clone());
    }
    structural::user_hierarchies(&t)
}

/// References between metadata rows that do not resolve (a consistency check for tests and
/// diagnostics; empty for a database the engine wrote).
pub fn dangling_references(tables: &MetadataTables) -> Vec<String> {
    structural::check::dangling_references(tables)
}

/// The ABF logical paths of every `StorageFile` row (`folder/file`), sorted.
pub fn storage_file_paths(tables: &MetadataTables) -> Vec<String> {
    structural::check::storage_file_paths(tables)
}

/// Fuzz entry point (`fuzz/fuzz_targets/metadata_write.rs`): `data` as an untrusted base
/// `metadata.sqlitedb` (read back, rewritten unchanged and structurally), or as a TMSL model
/// for a fresh database. Errors are expected; a panic is a bug.
#[doc(hidden)]
pub fn fuzz_metadata_write(data: &[u8]) {
    const NOW: i64 = 133_000_000_000_000_000;
    if let Ok(tables) = read_tables(data) {
        let _ = dangling_references(&tables);
        let _ = storage_file_paths(&tables);
    }
    if let Ok(model) = read_tmsl(data) {
        let _ = apply_at(data, &model, NOW);
        let _ = structural_at(data, &model, &EncodedData::default(), NOW);
        if let Some(table) = model
            .get("tables")
            .and_then(Value::as_array)
            .and_then(|t| t.first())
        {
            let _ = user_hierarchies(table);
        }
    }
    if let Ok(model) = serde_json::from_slice::<Value>(data) {
        let _ = fresh_with_data_at(&model, &EncodedData::default(), NOW);
        let _ = apply_at(&[], &model, NOW);
    }
}

/// The metadata tables the mapping reads, plus the few the metadata-only writer needs to keep
/// references and the ID counter consistent (`ObjectTranslation`, `ExcludedArtifact`,
/// `DBPROPERTIES`). Everything else (storage tables) is left alone by [`apply`].
pub(crate) const TABLES: &[&str] = &[
    "Model",
    "Table",
    "Column",
    "Measure",
    "Partition",
    "Relationship",
    "Expression",
    "Annotation",
    "ExtendedProperty",
    "ChangedProperty",
    "Hierarchy",
    "Level",
    "Variation",
    "KPI",
    "DetailRowsDefinition",
    "FormatStringDefinition",
    "CalculationGroup",
    "CalculationItem",
    "DataSource",
    "QueryGroup",
    "Culture",
    "LinguisticMetadata",
    "Perspective",
    "PerspectiveTable",
    "PerspectiveColumn",
    "PerspectiveHierarchy",
    "PerspectiveMeasure",
    "Role",
    "RoleMembership",
    "TablePermission",
    "ColumnPermission",
    "Function",
    "CalculationExpression",
    "RefreshPolicy",
    "RelatedColumnDetails",
    "GroupByColumn",
    "AlternateOf",
    "Calendar",
    "CalendarColumnGroup",
    "CalendarColumnReference",
    "DataCoverageDefinition",
    "ObjectTranslation",
    "ExcludedArtifact",
    "Set",
    "PerspectiveSet",
    "AnalyticsAIMetadata",
    "BindingInfo",
    "DBPROPERTIES",
];

/// TOM's JSON name of a column's `IsAvailableInMDX` (TMSL and TMDL): the spelling the mapping
/// produces. Desktop refuses the engine's spelling in TMSL/TMDL.
pub(crate) const AVAILABLE_IN_MDX: &str = "isAvailableInMdx";

/// The engine's spelling: still accepted on input.
const AVAILABLE_IN_MDX_LEGACY: &str = "isAvailableInMDX";

/// A column's `isAvailableInMdx` (default true), under either spelling.
pub(crate) fn column_available_in_mdx(extra: &model::Properties) -> bool {
    extra
        .get(AVAILABLE_IN_MDX)
        .or_else(|| extra.get(AVAILABLE_IN_MDX_LEGACY))
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

/// `model` with legacy property spellings (`isAvailableInMDX`) renamed to TOM's and
/// `isNameInferred: false` (the default, which TMSL files may spell out; the metadata reads it
/// back as absent) dropped, and relationship properties spelled with their default value
/// (`fromCardinality: many`, `toCardinality: one`, `crossFilteringBehavior: oneDirection`,
/// which the metadata reads back as absent) cleared; borrowed when there is none.
pub(crate) fn normalize_spellings(model: &SemanticModel) -> std::borrow::Cow<'_, SemanticModel> {
    const NAME_INFERRED: &str = "isNameInferred";
    let legacy = |c: &model::Column| {
        c.extra.contains_key(AVAILABLE_IN_MDX_LEGACY)
            || c.extra.get(NAME_INFERRED) == Some(&Value::Bool(false))
    };
    let is = |v: &Option<String>, default: &str| {
        v.as_deref()
            .is_some_and(|x| x.eq_ignore_ascii_case(default))
    };
    let default_spelled = |r: &model::Relationship| {
        is(&r.from_cardinality, "many")
            || is(&r.to_cardinality, "one")
            || is(&r.cross_filtering_behavior, "oneDirection")
    };
    if !model.tables.iter().any(|t| t.columns.iter().any(legacy))
        && !model.relationships.iter().any(default_spelled)
    {
        return std::borrow::Cow::Borrowed(model);
    }
    let mut out = model.clone();
    for r in &mut out.relationships {
        if is(&r.from_cardinality, "many") {
            r.from_cardinality = None;
        }
        if is(&r.to_cardinality, "one") {
            r.to_cardinality = None;
        }
        if is(&r.cross_filtering_behavior, "oneDirection") {
            r.cross_filtering_behavior = None;
        }
    }
    for column in out.tables.iter_mut().flat_map(|t| t.columns.iter_mut()) {
        if let Some(v) = column.extra.shift_remove(AVAILABLE_IN_MDX_LEGACY) {
            column
                .extra
                .entry(AVAILABLE_IN_MDX.to_string())
                .or_insert(v);
        }
        if column.extra.get(NAME_INFERRED) == Some(&Value::Bool(false)) {
            column.extra.shift_remove(NAME_INFERRED);
        }
    }
    std::borrow::Cow::Owned(out)
}

/// Maps metadata rows to the writer's model.
pub(crate) fn build_model(tables: &MetadataTables) -> Result<SemanticModel, Error> {
    build::build(tables)
}

/// Loads the [`TABLES`] of a `metadata.sqlitedb` image (absent ones skipped).
pub(crate) fn tables_from_sqlitedb(bytes: &[u8]) -> Result<MetadataTables, Error> {
    let conn = db::open(bytes)?;
    db::load_tables(&conn, TABLES.iter().copied())
}

/// Loads every table of a `metadata.sqlitedb` image, storage tables included: the base a
/// structural edit needs.
pub(crate) fn tables_from_sqlitedb_all(bytes: &[u8]) -> Result<MetadataTables, Error> {
    let conn = db::open(bytes)?;
    db::load_all(&conn)
}

/// Reads a `metadata.sqlitedb` image into the writer's model.
pub(crate) fn read_sqlitedb(bytes: &[u8]) -> Result<SemanticModel, Error> {
    build_model(&tables_from_sqlitedb(bytes)?)
}

/// Applies an edited `model` to the `base` metadata rows (metadata-only; see [`apply`]).
pub(crate) fn apply_model_at(
    base: &MetadataTables,
    model: &SemanticModel,
    modified_time: i64,
) -> Result<MetadataTables, Error> {
    apply::apply(base, model, modified_time)
}

/// Applies an edited `model` to the `base` metadata rows, structural changes included (see
/// [`structural`]). `base` must hold every table of the database.
pub(crate) fn apply_structural_at(
    base: &MetadataTables,
    model: &SemanticModel,
    data: &EncodedData,
    modified_time: i64,
) -> Result<structural::StructuralEdit, Error> {
    structural::apply(base, model, data, modified_time)
}
