//! Columnar table values.
//!
//! A [`TableValue`] stores one shared [`Column`] of [`Lazy`] cells per column, so column
//! operations (select, rename, reorder, add) share untouched columns. Rows are materialized
//! as [`RecordValue`]s on demand and share the table's [`Keys`].

use std::fmt;
use std::sync::Arc;

use crate::merror::MError;
use crate::value::column::WINDOW_ROWS;
use crate::value::{
    Column, Keys, Lazy, RecordValue, TableKey, TableType, TypeKind, TypeValue, Value,
};

struct TableData {
    keys: Arc<Keys>,
    types: Vec<TypeValue>,
    columns: Vec<Column>,
    rows: usize,
    constraints: Option<Arc<Constraints>>,
}

/// The keys and partition key of a table (`Table.AddKey`, `Table.ReplacePartitionKey`).
#[derive(Debug, Default)]
struct Constraints {
    keys: Vec<TableKey>,
    partition_key: Option<Vec<Arc<str>>>,
}

/// An M table.
#[derive(Clone)]
pub struct TableValue(Arc<TableData>);

impl TableValue {
    /// Builds a table from named columns of equal length. `types` may be shorter than `names`
    /// (missing column types are `any`).
    pub fn new<C: Into<Column>>(
        names: Vec<Arc<str>>,
        types: Vec<TypeValue>,
        columns: Vec<C>,
    ) -> Result<Self, MError> {
        let keys = Arc::new(Keys::try_new(names)?);
        Self::from_parts(keys, types, columns)
    }

    pub fn from_parts<C: Into<Column>>(
        keys: Arc<Keys>,
        mut types: Vec<TypeValue>,
        columns: Vec<C>,
    ) -> Result<Self, MError> {
        let columns: Vec<Column> = columns.into_iter().map(Into::into).collect();
        if columns.len() != keys.len() {
            return Err(MError::Internal(format!(
                "table has {} column names but {} columns",
                keys.len(),
                columns.len()
            )));
        }
        let rows = columns.first().map_or(0, Column::len);
        if columns.iter().any(|c| c.len() != rows) {
            return Err(MError::Internal("table columns differ in length".into()));
        }
        types.resize(keys.len(), TypeValue::any());
        Ok(Self(Arc::new(TableData {
            keys,
            types,
            columns,
            rows,
            constraints: None,
        })))
    }

    /// Builds a table from rows; every row must have one cell per column.
    pub fn from_rows(names: Vec<Arc<str>>, rows: Vec<Vec<Lazy>>) -> Result<Self, MError> {
        let width = names.len();
        let mut columns: Vec<Vec<Lazy>> =
            (0..width).map(|_| Vec::with_capacity(rows.len())).collect();
        for (i, row) in rows.into_iter().enumerate() {
            if row.len() != width {
                return Err(MError::expression(format!(
                    "Row {} has {} values but the table has {width} columns.",
                    i + 1,
                    row.len()
                )));
            }
            for (col, cell) in columns.iter_mut().zip(row) {
                col.push(cell);
            }
        }
        Self::new(
            names,
            Vec::new(),
            columns.into_iter().map(Arc::new).collect::<Vec<_>>(),
        )
    }

    pub fn empty(names: Vec<Arc<str>>) -> Result<Self, MError> {
        let n = names.len();
        Self::new(
            names,
            Vec::new(),
            (0..n).map(|_| Arc::new(Vec::new())).collect::<Vec<_>>(),
        )
    }

    pub fn row_count(&self) -> usize {
        self.0.rows
    }

    pub fn column_count(&self) -> usize {
        self.0.keys.len()
    }

    pub fn column_names(&self) -> &[Arc<str>] {
        self.0.keys.names()
    }

    pub fn keys(&self) -> &Arc<Keys> {
        &self.0.keys
    }

    pub fn column_index(&self, name: &str) -> Option<usize> {
        self.0.keys.position(name)
    }

    /// The cells of column `i`.
    pub fn column(&self, i: usize) -> Option<&[Lazy]> {
        self.0.columns.get(i).map(|c| c.cells().as_slice())
    }

    pub fn column_by_name(&self, name: &str) -> Option<&[Lazy]> {
        self.column_index(name).and_then(|i| self.column(i))
    }

    pub fn columns(&self) -> &[Column] {
        &self.0.columns
    }

    pub fn column_type(&self, i: usize) -> Option<&TypeValue> {
        self.0.types.get(i)
    }

    pub fn column_types(&self) -> &[TypeValue] {
        &self.0.types
    }

    /// A copy of the cell at `row`, `col`, without unpacking the column.
    pub(crate) fn peek(&self, row: usize, col: usize) -> Option<Lazy> {
        self.0.columns.get(col).and_then(|c| c.get_cell(row))
    }

    /// The cell at `row`, `col`.
    pub fn cell(&self, row: usize, col: usize) -> Option<&Lazy> {
        self.0.columns.get(col).and_then(|c| c.get(row))
    }

    /// Memory that the columns take.
    pub(crate) fn bytes(&self) -> usize {
        self.0
            .columns
            .iter()
            .fold(0, |sum, c| usize::saturating_add(sum, c.bytes()))
    }

    /// Whether every column is packed (see [`Column`]).
    pub(crate) fn is_packed(&self) -> bool {
        self.0.columns.iter().all(Column::is_packed)
    }

    /// Row `i` as a record.
    pub fn row(&self, i: usize) -> Option<RecordValue> {
        if i >= self.0.rows {
            return None;
        }
        let values = self
            .0
            .columns
            .iter()
            .map(|c| c.get_cell(i).unwrap_or(Lazy::Value(Value::Null)))
            .collect();
        Some(RecordValue::new(self.0.keys.clone(), values))
    }

    pub fn rows(&self) -> impl Iterator<Item = RecordValue> + '_ {
        let all: Vec<usize> = (0..self.column_count()).collect();
        self.rows_of(self.0.keys.clone(), all)
    }

    /// The rows as records of the cells of `columns`, named by `keys`.
    pub(crate) fn rows_of(
        &self,
        keys: Arc<Keys>,
        columns: Vec<usize>,
    ) -> impl Iterator<Item = RecordValue> + '_ {
        let mut windows: Vec<Vec<Lazy>> = columns.iter().map(|_| Vec::new()).collect();
        (0..self.0.rows).map(move |row| {
            let at = row % WINDOW_ROWS;
            if at == 0 {
                for (&c, w) in columns.iter().zip(&mut windows) {
                    if let Some(c) = self.0.columns.get(c) {
                        c.window(row..row.saturating_add(WINDOW_ROWS), w);
                    }
                }
            }
            let values = windows
                .iter()
                .map(|w| w.get(at).cloned().unwrap_or(Lazy::Value(Value::Null)))
                .collect();
            RecordValue::new(keys.clone(), values)
        })
    }

    /// The table type (`type table [col = T, ...]`), with its keys and partition key.
    pub fn table_type(&self) -> TypeValue {
        let columns = self
            .0
            .keys
            .names()
            .iter()
            .cloned()
            .zip(self.0.types.iter().cloned())
            .collect();
        match &self.0.constraints {
            None => TypeValue::table(columns),
            Some(c) => TypeValue::new(TypeKind::Table(TableType {
                columns,
                keys: c.keys.clone(),
                partition_key: c.partition_key.clone(),
            })),
        }
    }

    /// The keys of the table (`Table.Keys`).
    pub fn table_keys(&self) -> &[TableKey] {
        self.0.constraints.as_ref().map_or(&[], |c| &c.keys)
    }

    /// The partition key columns of the table (`Table.PartitionKey`).
    pub fn partition_key(&self) -> Option<&[Arc<str>]> {
        self.0
            .constraints
            .as_ref()
            .and_then(|c| c.partition_key.as_deref())
    }

    /// The same table with other keys and partition key.
    pub(crate) fn with_constraints(
        &self,
        keys: Vec<TableKey>,
        partition_key: Option<Vec<Arc<str>>>,
    ) -> TableValue {
        let constraints = (!keys.is_empty() || partition_key.is_some()).then(|| {
            Arc::new(Constraints {
                keys,
                partition_key,
            })
        });
        TableValue(Arc::new(TableData {
            keys: self.0.keys.clone(),
            types: self.0.types.clone(),
            columns: self.0.columns.clone(),
            rows: self.0.rows,
            constraints,
        }))
    }

    /// A table with the rows at `indices` (in that order).
    pub(crate) fn take_rows(&self, indices: &[usize]) -> TableValue {
        let columns = self.0.columns.iter().map(|c| c.take(indices)).collect();
        self.with_rows(columns, indices.len())
    }

    /// The rows at `indices`, which are ascending and unique; packed columns stay packed.
    pub(crate) fn take_ascending(&self, indices: &[usize]) -> TableValue {
        let columns = self
            .0
            .columns
            .iter()
            .map(|c| c.take_ascending(indices))
            .collect();
        self.with_rows(columns, indices.len())
    }

    /// The same table with other cells: `rows` per column.
    fn with_rows(&self, columns: Vec<Column>, rows: usize) -> TableValue {
        TableValue(Arc::new(TableData {
            keys: self.0.keys.clone(),
            types: self.0.types.clone(),
            columns,
            rows,
            constraints: self.0.constraints.clone(),
        }))
    }

    /// The columns, taken out of the table when nothing else uses it.
    pub fn into_columns(mut self) -> Vec<Column> {
        match Arc::get_mut(&mut self.0) {
            Some(data) => std::mem::take(&mut data.columns),
            None => self.0.columns.clone(),
        }
    }

    /// A table with the same columns and the given types.
    pub(crate) fn with_types(&self, types: Vec<TypeValue>) -> TableValue {
        let mut types = types;
        types.resize(self.0.keys.len(), TypeValue::any());
        TableValue(Arc::new(TableData {
            keys: self.0.keys.clone(),
            types,
            columns: self.0.columns.clone(),
            rows: self.0.rows,
            constraints: self.0.constraints.clone(),
        }))
    }

    pub fn ptr_eq(&self, other: &TableValue) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Drop for TableValue {
    fn drop(&mut self) {
        if let Some(data) = Arc::get_mut(&mut self.0)
            && !data.columns.is_empty()
        {
            crate::value::drop::defer(crate::value::drop::Garbage::Columns(std::mem::take(
                &mut data.columns,
            )));
        }
    }
}

impl fmt::Debug for TableValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&Value::Table(self.clone()), f)
    }
}
