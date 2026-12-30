//! SQLite access for the writer: the base image opened writable in memory, a fresh empty
//! database, table loading into [`MetadataTables`] (bounded) and row-level replacement of the
//! tables an edit changed. Everything runs on in-memory connections (`sqlite3_deserialize` /
//! `sqlite3_serialize`); no file, no WAL.

use std::collections::{HashMap, HashSet};

use rusqlite::Connection;
use rusqlite::config::DbConfig;
use rusqlite::types::{Value, ValueRef};

use super::Error;
use super::input::{MetaRow, MetaValue, MetadataTables};
use crate::metadata::{MAX_CELLS, MetadataDb};

const SQLITE_MAGIC: &[u8] = b"SQLite format 3\0";

/// Page size of the databases the engine writes (`FORMAT-NOTES.md`, "Fresh database").
pub(crate) const PAGE_SIZE: i64 = 4096;

/// Most tables a base database may declare (the engine's schema has 69).
const MAX_TABLES: usize = 4096;

/// Most columns of one table.
const MAX_COLUMNS: usize = 2000;

/// Longest column name, in bytes (the engine's are under 64).
const MAX_COLUMN_NAME: usize = 1024;

/// Most bytes one load may hold in memory, estimated per cell as its column name, its value and
/// a fixed overhead, across every table loaded (a few megabytes for a real model).
const MAX_LOADED_BYTES: u64 = 1 << 30;

/// Estimated per-cell overhead of a loaded row (map entry, value enum, key string header).
const CELL_OVERHEAD: u64 = 64;

fn harden(conn: &Connection) -> Result<(), Error> {
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false)?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_VIEW, false)?;
    Ok(())
}

/// Opens `bytes` as a writable in-memory database (a copy; `bytes` is not modified).
pub(crate) fn open(bytes: &[u8]) -> Result<Connection, Error> {
    let size = bytes.len() as u64;
    if size > MetadataDb::MAX_SIZE {
        return Err(Error::TooLarge {
            size,
            limit: MetadataDb::MAX_SIZE,
        });
    }
    if !bytes.starts_with(SQLITE_MAGIC) {
        return Err(Error::NotSqlite);
    }
    let mut conn = Connection::open_in_memory()?;
    harden(&conn)?;
    conn.deserialize_read_exact("main", bytes, bytes.len(), false)?;
    conn.pragma_update(None, "cell_size_check", true)?;
    let tables = table_names(&conn)?;
    if tables.len() > MAX_TABLES {
        return Err(Error::Invalid(format!(
            "the database declares {} tables (limit {MAX_TABLES})",
            tables.len()
        )));
    }
    Ok(conn)
}

/// A new, empty in-memory database with the engine's page size and encoding.
pub(crate) fn create() -> Result<Connection, Error> {
    let conn = Connection::open_in_memory()?;
    harden(&conn)?;
    conn.pragma_update(None, "page_size", PAGE_SIZE)?;
    conn.pragma_update(None, "encoding", "UTF-8")?;
    conn.pragma_update(None, "auto_vacuum", 0)?;
    Ok(conn)
}

/// The database image.
pub(crate) fn serialize(conn: &mut Connection) -> Result<Vec<u8>, Error> {
    Ok(conn.serialize("main")?.to_vec())
}

/// Names of the real tables, in `sqlite_master` order (internal `sqlite_*` tables skipped).
pub(crate) fn table_names(conn: &Connection) -> Result<Vec<String>, Error> {
    let mut stmt = conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
    let mut rows = stmt.query([])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        if let ValueRef::Text(bytes) = row.get_ref(0)? {
            let name = String::from_utf8_lossy(bytes).into_owned();
            if !name.starts_with("sqlite_") {
                out.push(name);
            }
        }
        if out.len() > MAX_TABLES {
            break;
        }
    }
    Ok(out)
}

/// One declared column.
#[derive(Debug, Clone)]
pub(crate) struct ColumnInfo {
    pub(crate) name: String,
    /// Part of the declared primary key.
    pub(crate) primary_key: bool,
}

/// The declared columns of a table and whether its `ID` is the rowid.
#[derive(Debug, Clone)]
pub(crate) struct TableInfo {
    pub(crate) name: String,
    pub(crate) columns: Vec<ColumnInfo>,
    /// Index of the `INTEGER PRIMARY KEY` column named `ID` (the rowid alias), if any.
    pub(crate) id_column: Option<usize>,
}

impl TableInfo {
    pub(crate) fn column_index(&self, name: &str) -> Option<usize> {
        self.columns
            .iter()
            .position(|c| c.name.eq_ignore_ascii_case(name))
    }
}

fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

pub(crate) fn table_info(conn: &Connection, table: &str) -> Result<TableInfo, Error> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({})", quote(table)))?;
    let mut rows = stmt.query([])?;
    let mut cols: Vec<(i64, String, String, i64)> = Vec::new();
    while let Some(row) = rows.next()? {
        let cid = match row.get_ref(0)? {
            ValueRef::Integer(i) => i,
            _ => i64::MAX,
        };
        let text = |i: usize| -> Result<String, rusqlite::Error> {
            Ok(match row.get_ref(i)? {
                ValueRef::Text(b) => String::from_utf8_lossy(b).into_owned(),
                _ => String::new(),
            })
        };
        let pk = match row.get_ref(5)? {
            ValueRef::Integer(i) => i,
            _ => 0,
        };
        let name = text(1)?;
        if name.len() > MAX_COLUMN_NAME {
            return Err(Error::Invalid(format!(
                "table `{table}` declares a column name longer than {MAX_COLUMN_NAME} bytes"
            )));
        }
        cols.push((cid, name, text(2)?, pk));
        if cols.len() > MAX_COLUMNS {
            return Err(Error::Invalid(format!(
                "table `{table}` declares more than {MAX_COLUMNS} columns"
            )));
        }
    }
    cols.sort_by_key(|c| c.0);
    let pk_count = cols.iter().filter(|c| c.3 > 0).count();
    let id_column = cols.iter().position(|c| {
        pk_count == 1
            && c.3 > 0
            && c.1.eq_ignore_ascii_case("ID")
            && c.2.eq_ignore_ascii_case("INTEGER")
    });
    Ok(TableInfo {
        name: table.to_owned(),
        columns: cols
            .into_iter()
            .map(|(_, name, _, pk)| ColumnInfo {
                name,
                primary_key: pk > 0,
            })
            .collect(),
        id_column,
    })
}

fn meta_value(v: ValueRef<'_>) -> MetaValue {
    match v {
        ValueRef::Null => MetaValue::Null,
        ValueRef::Integer(i) => MetaValue::Integer(i),
        ValueRef::Real(f) => MetaValue::Real(f),
        ValueRef::Text(b) => MetaValue::Text(String::from_utf8_lossy(b).into_owned()),
        ValueRef::Blob(b) => MetaValue::Blob(b.to_vec()),
    }
}

pub(crate) fn sql_value(v: &MetaValue) -> Value {
    match v {
        MetaValue::Null => Value::Null,
        MetaValue::Integer(i) => Value::Integer(*i),
        MetaValue::Real(f) => Value::Real(*f),
        MetaValue::Text(s) => Value::Text(s.clone()),
        MetaValue::Blob(b) => Value::Blob(b.clone()),
    }
}

fn payload_len(v: &MetaValue) -> u64 {
    match v {
        MetaValue::Text(s) => s.len() as u64,
        MetaValue::Blob(b) => b.len() as u64,
        MetaValue::Null | MetaValue::Integer(_) | MetaValue::Real(_) => 0,
    }
}

/// Every row of `table` as (rowid, one value per declared column), bounded by
/// [`MAX_CELLS`](crate::metadata::MAX_CELLS) and [`MAX_LOADED_BYTES`].
pub(crate) fn rows_with_rowid(
    conn: &Connection,
    info: &TableInfo,
) -> Result<Vec<(i64, Vec<MetaValue>)>, Error> {
    rows_within(conn, info, &mut 0)
}

/// [`rows_with_rowid`], adding the estimated size of what it loads to `loaded` (shared by
/// every table of one load) and failing once that exceeds [`MAX_LOADED_BYTES`].
fn rows_within(
    conn: &Connection,
    info: &TableInfo,
    loaded: &mut u64,
) -> Result<Vec<(i64, Vec<MetaValue>)>, Error> {
    let cols: Vec<String> = info.columns.iter().map(|c| quote(&c.name)).collect();
    let select = if cols.is_empty() {
        format!("SELECT rowid FROM {}", quote(&info.name))
    } else {
        format!(
            "SELECT rowid, {} FROM {}",
            cols.join(", "),
            quote(&info.name)
        )
    };
    let mut stmt = conn.prepare(&select)?;
    let width = cols.len();
    let mut rows = stmt.query([])?;
    let mut out = Vec::new();
    let mut cells: u64 = 0;
    while let Some(row) = rows.next()? {
        cells = cells.saturating_add(width as u64 + 1);
        if cells > MAX_CELLS {
            return Err(Error::Invalid(format!(
                "metadata table `{}` is too large ({cells} cells)",
                info.name
            )));
        }
        let rowid = match row.get_ref(0)? {
            ValueRef::Integer(i) => i,
            _ => {
                return Err(Error::Invalid(format!(
                    "`{}`: rowid is not an integer",
                    info.name
                )));
            }
        };
        let mut values = Vec::with_capacity(width);
        for (i, column) in info.columns.iter().enumerate() {
            let value = meta_value(row.get_ref(i.saturating_add(1))?);
            *loaded = loaded
                .saturating_add(CELL_OVERHEAD)
                .saturating_add(column.name.len() as u64)
                .saturating_add(payload_len(&value));
            if *loaded > MAX_LOADED_BYTES {
                return Err(Error::Invalid(format!(
                    "the metadata database is too large to load (more than {MAX_LOADED_BYTES} bytes \
                     by the time table `{}` is read)",
                    info.name
                )));
            }
            values.push(value);
        }
        out.push((rowid, values));
    }
    Ok(out)
}

/// Loads the tables named in `names` (exact or ASCII case-insensitive; absent ones skipped).
pub(crate) fn load_tables<'n>(
    conn: &Connection,
    names: impl Iterator<Item = &'n str>,
) -> Result<MetadataTables, Error> {
    let existing = table_names(conn)?;
    let mut out = MetadataTables::new();
    let mut seen = HashSet::new();
    let mut loaded = 0u64;
    for name in names {
        let Some(actual) = existing
            .iter()
            .find(|t| t.as_str() == name)
            .or_else(|| existing.iter().find(|t| t.eq_ignore_ascii_case(name)))
        else {
            continue;
        };
        if !seen.insert(actual.to_ascii_lowercase()) {
            continue;
        }
        let info = table_info(conn, actual)?;
        let rows = rows_within(conn, &info, &mut loaded)?
            .into_iter()
            .map(|(_, values)| {
                info.columns
                    .iter()
                    .zip(values)
                    .map(|(c, v)| (c.name.clone(), v))
                    .collect::<MetaRow>()
            })
            .collect();
        out.insert_table(actual.clone(), rows);
    }
    Ok(out)
}

/// Every table of the database.
pub(crate) fn load_all(conn: &Connection) -> Result<MetadataTables, Error> {
    let names = table_names(conn)?;
    load_tables(conn, names.iter().map(String::as_str))
}

/// Replaces the content of `info`'s table with `rows` (rowid, one value per declared column):
/// rows that are gone are deleted, changed and new ones written; equal rows are not touched.
pub(crate) fn replace_rows(
    conn: &Connection,
    info: &TableInfo,
    rows: &[(i64, Vec<MetaValue>)],
) -> Result<(), Error> {
    let current: HashMap<i64, Vec<MetaValue>> = rows_with_rowid(conn, info)?.into_iter().collect();
    let wanted: HashSet<i64> = rows.iter().map(|(id, _)| *id).collect();
    let table = quote(&info.name);
    let mut delete = conn.prepare(&format!("DELETE FROM {table} WHERE rowid = ?1"))?;
    let mut gone: Vec<i64> = current
        .keys()
        .filter(|id| !wanted.contains(id))
        .copied()
        .collect();
    gone.sort_unstable();
    for id in gone {
        delete.execute([id])?;
    }
    let names: Vec<String> = info.columns.iter().map(|c| quote(&c.name)).collect();
    let placeholders: Vec<String> = (0..=names.len()).map(|i| format!("?{}", i + 1)).collect();
    let insert = format!(
        "INSERT OR REPLACE INTO {table} (rowid{}{}) VALUES ({})",
        if names.is_empty() { "" } else { ", " },
        names.join(", "),
        placeholders.join(", ")
    );
    let mut insert = conn.prepare(&insert)?;
    for (rowid, values) in rows {
        if current
            .get(rowid)
            .is_some_and(|old| meta_rows_equal(old, values))
        {
            continue;
        }
        let mut params: Vec<Value> = Vec::with_capacity(values.len().saturating_add(1));
        params.push(Value::Integer(*rowid));
        params.extend(values.iter().map(sql_value));
        insert.execute(rusqlite::params_from_iter(params))?;
    }
    Ok(())
}

/// Equality that treats `NaN` like any other bit pattern (a stored `NaN` is not a change).
fn meta_rows_equal(a: &[MetaValue], b: &[MetaValue]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| match (x, y) {
            (MetaValue::Real(p), MetaValue::Real(q)) => p.to_bits() == q.to_bits(),
            _ => x == y,
        })
}
