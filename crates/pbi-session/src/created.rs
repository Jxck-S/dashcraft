//! Data types of calculated tables and columns before they are created or
//! changed (their values are computed when the edit is published:
//! [`crate::recalc`]).
//!
//! Power BI Desktop types a formula statically. DashCraft infers the type
//! from the values over the loaded data, and from the formula
//! ([`pbi_dax::typing`]) where the values cannot decide: no rows are
//! loaded, or every value is blank. Where both are known, the values win
//! unless the formula's type is a wider number (an integer that the formula
//! types as a currency or a double, a currency that it types as a double):
//! `IF(…, 1, 2.5)` is a double even when every row takes the integer
//! branch, as Desktop types it.
//!
//! The values a new calculated column's type is inferred from are kept
//! ([`PendingColumn`]) for the edit that creates it, so a column over many
//! rows is not computed twice.

use std::sync::{Arc, Weak};

use arrow::array::{Array, ArrayRef};
use pbi_dax::service::{Schema, SourceKind, diagnostics};
use pbi_engine::{EngineSnapshot, FilterContext};
use pbi_model::names::{dax_column_ref, names_eq};
use pbi_model::{Column, ColumnKind, CommandError, DataType, Model, Severity, TableKind};

use crate::derived::data_type_of;
use crate::session::Session;

/// The values of a new calculated column computed over the loaded data to
/// infer its type ([`Session::infer_column_type`]), kept until the next
/// edit: the edit that creates the column stores them instead of computing
/// them again when nothing changed in between.
#[derive(Debug, Clone)]
pub(crate) struct PendingColumn {
    /// The engine snapshot and session model the values were computed on
    /// (weak, so a refresh or an edit frees them; compared by address).
    snapshot: Weak<EngineSnapshot>,
    model: Weak<Model>,
    table: String,
    column: String,
    expression: String,
    /// Typed from the values, none of them blank.
    array: ArrayRef,
}

impl PendingColumn {
    /// Whether the values were computed on `snapshot` and `model`.
    pub(crate) fn computed_on(&self, snapshot: &Arc<EngineSnapshot>, model: &Arc<Model>) -> bool {
        std::ptr::eq(self.snapshot.as_ptr(), Arc::as_ptr(snapshot))
            && std::ptr::eq(self.model.as_ptr(), Arc::as_ptr(model))
    }

    /// The kept values when they are those of `column` of `table`: the same
    /// name and formula, and the array type its data type stores (what
    /// computing it would give).
    pub(crate) fn array_for(&self, table: &str, column: &Column) -> Option<ArrayRef> {
        let same = names_eq(&self.table, table)
            && names_eq(&self.column, &column.name)
            && column.expression() == Some(self.expression.as_str());
        let typed = match &column.data_type {
            DataType::Automatic | DataType::Variant | DataType::Unknown(_) | DataType::Binary => {
                true
            }
            other => &pbi_engine::arrow_type(other) == self.array.data_type(),
        };
        (same && typed).then(|| Arc::clone(&self.array))
    }

    /// Whether `new` is `old` with this column created and nothing else
    /// changed (an edit that also changes what the column uses computes
    /// it again).
    pub(crate) fn only_created_in(&self, old: &Model, new: &Model) -> bool {
        let mut without = new.clone();
        let Some(t) = without.table_mut(&self.table) else {
            return false;
        };
        let Some(i) = t
            .columns
            .iter()
            .position(|c| names_eq(&c.name, &self.column))
        else {
            return false;
        };
        t.columns.remove(i);
        &without == old
    }
}

impl Session {
    /// The data type a calculated column `name` with DAX `expression` would
    /// have on `table`, from its values over the loaded data, else from the
    /// formula (see the [module](self) documentation). `None` when it cannot
    /// be inferred: the table is unknown, or every value is blank (or no
    /// rows are loaded) and the formula has no static type. The values are
    /// kept for the next edit, which stores them if it creates this column
    /// on the same data and model.
    ///
    /// # Errors
    /// [`CommandError::NameConflict`] when the table has a column or measure
    /// named `name`; [`CommandError::Rejected`] with the DAX error when the
    /// expression does not parse or fails on a row (without rows: refers to
    /// an unknown name or calls a function with the wrong number of
    /// arguments).
    pub fn infer_column_type(
        &self,
        table: &str,
        name: &str,
        expression: &str,
    ) -> Result<Option<DataType>, CommandError> {
        let (snapshot, base) = self.base_snapshot_and_model();
        let mut model = base.as_ref().clone();
        let Some(t) = model.table_mut(table) else {
            return Ok(None);
        };
        let taken = t
            .column(name)
            .map(|c| format!("column '{}'[{}]", t.name, c.name))
            .or_else(|| {
                t.measure(name)
                    .map(|m| format!("measure '{}'[{}]", t.name, m.name))
            });
        if let Some(existing) = taken {
            return Err(CommandError::NameConflict {
                name: name.to_owned(),
                existing,
            });
        }
        let table_name = t.name.clone();
        t.columns
            .push(Column::calculated(name, DataType::Automatic, expression));
        let (data_type, values) = infer_type(&snapshot, &model, &table_name, name)?;
        if let Some(array) = values.filter(|a| a.null_count() < a.len()) {
            self.keep_pending_column(PendingColumn {
                snapshot: Arc::downgrade(&snapshot),
                model: Arc::downgrade(&base),
                table: table_name,
                column: name.to_owned(),
                expression: expression.to_owned(),
                array,
            });
        }
        Ok(data_type)
    }

    /// The data type the calculated column `column` of `table` would have
    /// with DAX `expression` instead of its own, as
    /// [`Session::infer_column_type`] infers it (as Power BI Desktop does
    /// when a calculated column's formula changes). `None` when it cannot be
    /// inferred: the table or column is unknown, or every value is blank (or
    /// no rows are loaded) and the formula has no static type.
    ///
    /// # Errors
    /// [`CommandError::Rejected`] when the column is not a calculated column,
    /// or with the DAX error when the expression fails on a row (a circular
    /// dependency included) or, without rows, refers to an unknown name.
    pub fn infer_changed_column_type(
        &self,
        table: &str,
        column: &str,
        expression: &str,
    ) -> Result<Option<DataType>, CommandError> {
        let (snapshot, model) = self.base_snapshot_and_model();
        let mut model = model.as_ref().clone();
        let Some(t) = model.table_mut(table) else {
            return Ok(None);
        };
        let table_name = t.name.clone();
        let Some(c) = t.columns.iter_mut().find(|c| names_eq(&c.name, column)) else {
            return Ok(None);
        };
        let ColumnKind::Calculated { expression: slot } = &mut c.kind else {
            return Err(CommandError::Rejected(format!(
                "{} is not a calculated column: its values and data type come from its query",
                dax_column_ref(&table_name, &c.name)
            )));
        };
        expression.clone_into(slot);
        c.data_type = DataType::Automatic;
        let column_name = c.name.clone();
        infer_type(&snapshot, &model, &table_name, &column_name).map(|(data_type, _)| data_type)
    }
}

/// The data type of the calculated column `name` of `table` in `model`, from
/// its values over `snapshot` and its formula (see the [module](self)
/// documentation), with the values when rows are loaded.
fn infer_type(
    snapshot: &EngineSnapshot,
    model: &Model,
    table: &str,
    name: &str,
) -> Result<(Option<DataType>, Option<ArrayRef>), CommandError> {
    let expression = model
        .table(table)
        .and_then(|t| t.column(name))
        .and_then(|c| match &c.kind {
            ColumnKind::Calculated { expression } => Some(expression.as_str()),
            _ => None,
        });
    let from_formula = expression.and_then(|e| pbi_dax::static_scalar_type(model, Some(table), e));
    if snapshot.table(table).map_or(true, |d| d.row_count() == 0) {
        if let Some(e) = expression {
            check_formula(model, e, &dax_column_ref(table, name))?;
        }
        return Ok((from_formula, None));
    }
    let array = pbi_dax::compute_calculated_column(snapshot, model, table, name).map_err(|e| {
        CommandError::Rejected(format!(
            "{} cannot be calculated: {e}",
            dax_column_ref(table, name)
        ))
    })?;
    let from_values = (array.null_count() < array.len())
        .then(|| data_type_of(array.data_type()))
        .filter(|t| *t != DataType::Variant);
    Ok((prefer(from_values, from_formula), Some(array)))
}

/// The type from the values, else from the formula; the formula's when it
/// is a wider number than the values'.
fn prefer(from_values: Option<DataType>, from_formula: Option<DataType>) -> Option<DataType> {
    match (from_values, from_formula) {
        (Some(values), Some(formula))
            if matches!(
                (&values, &formula),
                (DataType::Int64, DataType::Decimal | DataType::Double)
                    | (DataType::Decimal, DataType::Double)
            ) =>
        {
            Some(formula)
        }
        (Some(values), _) => Some(values),
        (None, formula) => formula,
    }
}

/// Refuses `expression` when the language service finds an error in it (an
/// unknown table, column, measure or variable, a wrong number of
/// arguments): without rows, nothing evaluates the formula to find it.
fn check_formula(model: &Model, expression: &str, what: &str) -> Result<(), CommandError> {
    let schema = Schema::from_model(model);
    match diagnostics(expression, SourceKind::Expression, &schema)
        .into_iter()
        .find(|d| d.severity == Severity::Error)
    {
        Some(d) => Err(CommandError::Rejected(format!(
            "{what} cannot be calculated: {}",
            d.message
        ))),
        None => Ok(()),
    }
}

/// A column of a new calculated table, from its expression's result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InferredColumn {
    /// The column's name: `Category` for `Products[Category]`.
    pub name: String,
    /// Where the values come from, as Power BI Desktop writes a calculated
    /// table column's `sourceColumn`: `Products[Category]` or `[Total]`.
    pub source_column: String,
    pub data_type: DataType,
}

impl Session {
    /// The columns a calculated table `name` with DAX `expression` would
    /// have, in order, with data types from the values over the loaded data,
    /// else from the model column they come from, else from the formula
    /// (see the [module](self) documentation).
    ///
    /// # Errors
    /// [`CommandError::NameConflict`] when the model has a table named
    /// `name`; [`CommandError::Rejected`] when the expression does not parse
    /// or fails (without rows: refers to an unknown name), or a column's
    /// type cannot be inferred (no rows or only blanks, not a model column,
    /// and no static type).
    pub fn infer_table_columns(
        &self,
        name: &str,
        expression: &str,
    ) -> Result<Vec<InferredColumn>, CommandError> {
        let (snapshot, model) = self.base_snapshot_and_model();
        if let Some(other) = model.table(name) {
            return Err(CommandError::NameConflict {
                name: name.to_owned(),
                existing: format!("table '{}'", other.name),
            });
        }
        infer_columns(&snapshot, &model, name, expression)
    }

    /// The columns the calculated table `table` would have with DAX
    /// `expression` instead of its own, as [`Session::infer_table_columns`]
    /// infers them. The expression runs on the current data, the table's
    /// included: an expression that uses the table is refused by the edit
    /// (a circular dependency).
    ///
    /// # Errors
    /// [`CommandError::Rejected`] when the model has no calculated table
    /// `table`, or as [`Session::infer_table_columns`].
    pub fn infer_changed_table_columns(
        &self,
        table: &str,
        expression: &str,
    ) -> Result<Vec<InferredColumn>, CommandError> {
        let (snapshot, model) = self.base_snapshot_and_model();
        let Some(t) = model.table(table) else {
            return Err(CommandError::Rejected(format!("no table '{table}'")));
        };
        if t.kind() != TableKind::CalculatedTable {
            return Err(CommandError::Rejected(format!(
                "'{}' is not a calculated table: its columns come from its query",
                t.name
            )));
        }
        infer_columns(&snapshot, &model, &t.name, expression)
    }
}

/// The columns of a calculated table `name` with DAX `expression` (see
/// [`Session::infer_table_columns`]).
fn infer_columns(
    snapshot: &EngineSnapshot,
    model: &Model,
    name: &str,
    expression: &str,
) -> Result<Vec<InferredColumn>, CommandError> {
    let what = format!("table '{name}'");
    let table = pbi_dax::evaluate_table(snapshot, model, expression, &FilterContext::new())
        .map_err(|e| CommandError::Rejected(format!("{what} cannot be calculated: {e}")))?;
    if table.row_count() == 0 {
        check_formula(model, expression, &what)?;
    }
    let statics = pbi_dax::static_table_columns(model, expression).unwrap_or_default();
    let aligned = statics.len() == table.columns().len();
    let from_formula = |i: usize, column: &str| {
        let by_index = statics
            .get(i)
            .filter(|c| aligned && names_eq(&c.name, column));
        let by_name = || {
            let mut same = statics.iter().filter(|c| names_eq(&c.name, column));
            same.next().filter(|_| same.next().is_none())
        };
        by_index.or_else(by_name)?.data_type.clone()
    };
    let batch = pbi_dax::to_record_batch(&table);
    let mut out = Vec::with_capacity(table.columns().len());
    for (i, (column, array)) in table.columns().iter().zip(batch.columns()).enumerate() {
        let from_values = (array.null_count() < array.len())
            .then(|| data_type_of(array.data_type()))
            .filter(|t| *t != DataType::Variant);
        let from_formula = from_formula(i, &column.name);
        let from_model = || {
            let lineage = column.lineage.as_ref()?;
            let data_type = &model
                .table(&lineage.table)?
                .column(&lineage.column)?
                .data_type;
            (!matches!(data_type, DataType::Variant | DataType::Automatic))
                .then(|| data_type.clone())
        };
        let data_type = match from_values {
            Some(values) => prefer(Some(values), from_formula),
            None => from_model().or(from_formula),
        };
        let Some(data_type) = data_type else {
            return Err(CommandError::Rejected(format!(
                "{what}: the type of column [{}] cannot be inferred from its formula or its values",
                column.name
            )));
        };
        out.push(InferredColumn {
            name: column.name.clone(),
            // Desktop's form: the result's column name, the table unquoted
            // (`Web Sessions[Device]`, `[Pages]`).
            source_column: match &column.table {
                Some(t) => format!("{t}[{}]", column.name.replace(']', "]]")),
                None => format!("[{}]", column.name.replace(']', "]]")),
            },
            data_type,
        });
    }
    Ok(out)
}
