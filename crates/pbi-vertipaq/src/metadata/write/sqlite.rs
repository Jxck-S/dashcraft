// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
// Source: crates/metadata/src/write.rs
//! The model → `metadata.sqlitedb` rewrite: read the base, apply the edit to its rows, replace
//! the rows of the tables that changed in an in-memory copy, serialize, read back.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};

use super::Error;
use super::db::{self, TableInfo};
use super::input::{MetaRow, MetaValue, MetadataTables, Row, column_key};
use super::model::SemanticModel;
use super::structural::data::{EncodedData, StoragePlan};
use super::structural::rename::Renames;

/// `DBPROPERTIES` entries (FILETIME values) that record the last committed change. Observed on
/// a Desktop file: every row's `ModifiedTime` / `StructureModifiedTime` / `RefreshedTime` is at
/// or before both of them.
pub const COMMIT_MARKERS: [&str; 2] = ["LASTCOMMITTED", "LASTMETADATACHANGEFORSYNCCOMMITTED"];

/// `DBPROPERTIES` entry (FILETIME) of the last data change: the engine raises it when a refresh
/// commits (it is `MDSCHEMA_CUBES.LAST_DATA_UPDATE`).
pub const DATA_CHANGE_MARKER: &str = "LASTCUBEDATACHANGE";

/// Writes the metadata-only edits of `model` into a copy of `original`.
///
/// When the model holds no difference the original bytes come back unchanged. Unsupported
/// differences are [`Error::UnsupportedChange`]; nothing is written then. Change markers (see
/// `FORMAT-NOTES.md`): `DBPROPERTIES.MAXID` follows the new IDs (done by the row writer); the
/// [`COMMIT_MARKERS`] move forward to `modified_time` (never backward), the way a commit would,
/// so that no row is newer than the last commit.
pub(crate) fn write_sqlitedb_at(
    original: &[u8],
    model: &SemanticModel,
    modified_time: i64,
) -> Result<Vec<u8>, Error> {
    let base = super::tables_from_sqlitedb(original)?;
    let model = super::with_model_name(model, &base);
    let edited = super::apply_model_at(&base, &model, modified_time)?;
    rewrite(original, &base, edited, modified_time, false)
}

/// The result of a structural rewrite, with the writer's model.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct StructuralOutput {
    pub(crate) sqlitedb: Vec<u8>,
    pub(crate) plan: StoragePlan,
    pub(crate) model: SemanticModel,
}

/// Structural edits: reads every table of `original`, applies `renames` (names only), then the
/// structural edit with the encoded `data`, and rewrites the tables that changed (storage tables
/// included).
pub(crate) fn write_structural_sqlitedb_renamed_at(
    original: &[u8],
    renames: &Renames,
    model: &SemanticModel,
    data: &EncodedData,
    modified_time: i64,
) -> Result<StructuralOutput, Error> {
    let base = super::tables_from_sqlitedb_all(original)?;
    let renamed = if renames.is_empty() {
        Cow::Borrowed(&base)
    } else {
        Cow::Owned(super::structural::rename::apply_renames(
            &base,
            renames,
            modified_time,
        )?)
    };
    let model = super::with_model_name(model, &base);
    let edit = super::apply_structural_at(&renamed, &model, data, modified_time)?;
    let data_added = !edit.plan.add.is_empty();
    let sqlitedb = rewrite(original, &base, edit.tables, modified_time, data_added)?;
    Ok(StructuralOutput {
        sqlitedb,
        plan: edit.plan,
        model: edit.model,
    })
}

/// Sets the M query (`Partition.QueryDefinition`) of every partition of the named tables
/// (`queries`: table name, query), nothing else. Tables are matched by name, exactly first,
/// then ASCII case-insensitively; an unknown name is refused. The commit markers move forward
/// to `modified_time`.
pub(crate) fn set_partition_queries_at(
    original: &[u8],
    queries: &[(String, String)],
    modified_time: i64,
) -> Result<Vec<u8>, Error> {
    let base = super::tables_from_sqlitedb(original)?;
    let mut edited = base.clone();
    let user_tables: Vec<(String, i64)> = base
        .rows("Table")
        .iter()
        .filter(|r| Row(r).int("SystemFlags").unwrap_or(0) & 1 == 0)
        .filter_map(|r| Some((Row(r).raw_text("Name")?.to_owned(), Row(r).int("ID")?)))
        .collect();
    for (table, query) in queries {
        let id = user_tables
            .iter()
            .find(|(n, _)| n == table)
            .or_else(|| {
                user_tables
                    .iter()
                    .find(|(n, _)| n.eq_ignore_ascii_case(table))
            })
            .map(|(_, id)| *id)
            .ok_or_else(|| Error::Invalid(format!("table '{table}' is not in the model")))?;
        let Some(rows) = edited.rows_mut("Partition") else {
            return Err(Error::Invalid("the metadata has no Partition table".into()));
        };
        for r in rows
            .iter_mut()
            .filter(|r| Row(r).int("TableID") == Some(id))
        {
            let key = column_key(r, "QueryDefinition")
                .unwrap_or("QueryDefinition")
                .to_owned();
            r.insert(key, MetaValue::Text(query.clone()));
        }
    }
    rewrite(original, &base, edited, modified_time, false)
}

/// Names of the tables of `edited` whose rows differ from `base`.
pub(super) fn changed_tables<'a>(
    edited: &'a MetadataTables,
    base: &MetadataTables,
) -> Vec<&'a str> {
    edited
        .iter()
        .filter(|(name, rows)| base.rows(name) != *rows)
        .map(|(name, _)| name)
        .collect()
}

/// Rewrites the tables of `edited` that differ from `base`; the original bytes when none does.
fn rewrite(
    original: &[u8],
    base: &MetadataTables,
    mut edited: MetadataTables,
    modified_time: i64,
    data_added: bool,
) -> Result<Vec<u8>, Error> {
    if changed_tables(&edited, base).is_empty() {
        return Ok(original.to_vec());
    }
    bump_commit_markers(&mut edited, modified_time, data_added);
    let changed: Vec<String> = changed_tables(&edited, base)
        .into_iter()
        .map(str::to_owned)
        .collect();
    let mut conn = db::open(original)?;
    let existing = db::table_names(&conn)?;
    {
        let tx = conn.transaction()?;
        for name in &changed {
            let actual = existing
                .iter()
                .find(|t| t.eq_ignore_ascii_case(name))
                .ok_or_else(|| Error::Invalid(format!("table `{name}` is not in the database")))?;
            let info = db::table_info(&tx, actual)?;
            let rows = if info.id_column.is_some() {
                rows_for(&edited, &info)?
            } else {
                rows_for_keyed(&edited, &info, &db::rows_with_rowid(&tx, &info)?)?
            };
            db::replace_rows(&tx, &info, &rows)?;
        }
        tx.commit()?;
    }
    let out = db::serialize(&mut conn)?;
    drop(conn);
    // Read back: the written file must describe the edited model.
    if super::read_sqlitedb(&out)? != super::build_model(&edited)? {
        return Err(Error::Invalid(
            "the rewritten metadata.sqlitedb does not read back as the edited model".into(),
        ));
    }
    Ok(out)
}

/// Raises the [`COMMIT_MARKERS`] present in `DBPROPERTIES` to `now` (never lowers them), and
/// [`DATA_CHANGE_MARKER`] too when the write materialized new data (`data_added`).
fn bump_commit_markers(t: &mut MetadataTables, now: i64, data_added: bool) {
    let Some(rows) = t.rows_mut("DBPROPERTIES") else {
        return;
    };
    for r in rows.iter_mut() {
        let is_marker = Row(r)
            .get("NAME")
            .and_then(|v| match v {
                MetaValue::Text(s) => Some(s.as_str()),
                _ => None,
            })
            .is_some_and(|n| {
                COMMIT_MARKERS.iter().any(|m| m.eq_ignore_ascii_case(n))
                    || (data_added && DATA_CHANGE_MARKER.eq_ignore_ascii_case(n))
            });
        if !is_marker {
            continue;
        }
        let Some(key) = column_key(r, "VALUE").map(str::to_string) else {
            continue;
        };
        if let Some(v @ MetaValue::Integer(_)) = r.get_mut(&key)
            && matches!(v, MetaValue::Integer(old) if *old < now)
        {
            *v = MetaValue::Integer(now);
        }
    }
}

/// The content of a table whose `ID` is its rowid (every TMSCHEMA object table): rowid = `ID`,
/// sorted. Errors: a row without an integer `ID`, a duplicate `ID`, or a non-NULL value in a
/// column the table does not declare.
pub(super) fn rows_for(
    t: &MetadataTables,
    table: &TableInfo,
) -> Result<Vec<(i64, Vec<MetaValue>)>, Error> {
    let id_col = table.id_column.ok_or_else(|| {
        Error::Invalid(format!(
            "table `{}` has no INTEGER PRIMARY KEY `ID`",
            table.name
        ))
    })?;
    let rows = t.rows(&table.name);
    let mut out = Vec::with_capacity(rows.len());
    let mut seen = HashSet::new();
    for r in rows {
        let id = Row(r)
            .get("ID")
            .and_then(|v| match v {
                MetaValue::Integer(i) => Some(*i),
                _ => None,
            })
            .ok_or_else(|| Error::Invalid(format!("a `{}` row has no integer ID", table.name)))?;
        if !seen.insert(id) {
            return Err(Error::Invalid(format!(
                "duplicate ID {id} in `{}`",
                table.name
            )));
        }
        let mut values = values(table, r)?;
        if let Some(slot) = values.get_mut(id_col) {
            *slot = MetaValue::Integer(id);
        }
        out.push((id, values));
    }
    out.sort_by_key(|r| r.0);
    Ok(out)
}

/// The content of a table without a rowid alias (`DBPROPERTIES`), keeping the rowids of
/// `original` (the table's current rows): each edited row is matched to an original row by the
/// declared primary-key columns (`DBPROPERTIES.NAME`). Edited rows without an original get
/// rowids above the largest one.
pub(super) fn rows_for_keyed(
    t: &MetadataTables,
    table: &TableInfo,
    original: &[(i64, Vec<MetaValue>)],
) -> Result<Vec<(i64, Vec<MetaValue>)>, Error> {
    let key_cols: Vec<usize> = table
        .columns
        .iter()
        .enumerate()
        .filter(|(_, c)| c.primary_key)
        .map(|(i, _)| i)
        .collect();
    if key_cols.is_empty() {
        return Err(Error::Invalid(format!(
            "table `{}` has no primary key",
            table.name
        )));
    }
    let key_of = |vals: &[MetaValue]| -> String {
        let key: Vec<&MetaValue> = key_cols
            .iter()
            .map(|&i| vals.get(i).unwrap_or(&MetaValue::Null))
            .collect();
        format!("{key:?}")
    };
    let mut by_key: BTreeMap<String, i64> = BTreeMap::new();
    let mut next = 0i64;
    for (rowid, values) in original {
        by_key.insert(key_of(values), *rowid);
        next = next.max(*rowid);
    }
    let mut out = Vec::new();
    let mut used = HashSet::new();
    for r in t.rows(&table.name) {
        let values = values(table, r)?;
        let rowid = match by_key.get(&key_of(&values)) {
            Some(&id) => id,
            None => {
                next = next.checked_add(1).ok_or_else(|| {
                    Error::Invalid(format!("rowids of `{}` exhausted", table.name))
                })?;
                next
            }
        };
        if !used.insert(rowid) {
            return Err(Error::Invalid(format!(
                "duplicate primary key in `{}`",
                table.name
            )));
        }
        out.push((rowid, values));
    }
    out.sort_by_key(|r| r.0);
    Ok(out)
}

/// One value per declared column. Missing columns are NULL (no TMSCHEMA column declares a
/// default); non-NULL values for undeclared columns are an error.
fn values(table: &TableInfo, r: &MetaRow) -> Result<Vec<MetaValue>, Error> {
    for (k, v) in r {
        if *v != MetaValue::Null && table.column_index(k).is_none() {
            return Err(Error::Invalid(format!(
                "table `{}` has no column `{k}` to store a value in",
                table.name
            )));
        }
    }
    Ok(table
        .columns
        .iter()
        .map(|c| {
            column_key(r, &c.name)
                .and_then(|k| r.get(k))
                .cloned()
                .unwrap_or(MetaValue::Null)
        })
        .collect())
}
