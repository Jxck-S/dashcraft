//! Conversion of M tables to Arrow record batches.
//!
//! | Arrow type | Accepted cell values |
//! |---|---|
//! | `Utf8` / `LargeUtf8` | any scalar (`Text.From` formatting) |
//! | `Int64` | numbers (rounded half to even), numeric text, logicals |
//! | `Float64` | numbers, numeric text, logicals |
//! | `Boolean` | logicals, `"true"`/`"false"`, numbers |
//! | `Timestamp(Microsecond, tz)` | datetime (as UTC when `tz` is set), date, datetimezone (UTC instant), text |
//! | `Date32` | date, datetime, datetimezone (local date), text |
//! | `Time64(Microsecond)` | time, datetime, text |
//! | `Duration(Microsecond)` | duration, text |
//!
//! `null` cells become Arrow nulls. A cell holding an M error, or a value that cannot be
//! coerced, fails the conversion with an error naming the row and column (Power BI Desktop
//! instead loads such cells as blanks and reports an error count; DashCraft surfaces the error).
//! [`coerce_values`] applies the same rules to any values (DashCraft converts loaded columns
//! whose data type changes with it, so the result is what the next refresh loads).

use std::sync::Arc;

use arrow::array::{
    Array, ArrayRef, AsArray, BooleanBuilder, Date32Builder, DurationMicrosecondBuilder,
    Float64Array, Float64Builder, Int64Array, Int64Builder, LargeStringBuilder, PrimitiveArray,
    StringBuilder, Time64MicrosecondBuilder, TimestampMicrosecondArray,
    TimestampMicrosecondBuilder, new_null_array,
};
use arrow::compute::{concat, max, min};
use arrow::datatypes::{
    ArrowPrimitiveType, DataType, Date32Type, Decimal128Type, Field, Float32Type, Float64Type,
    Int16Type, Int32Type, Int64Type, Schema, TimeUnit, TimestampMicrosecondType,
};
use arrow::record_batch::{RecordBatch, RecordBatchOptions};
use chrono::{Offset, Timelike, Utc};
use pbi_locale::Culture;

use crate::ast::PrimitiveType;
use crate::merror::MError;
use crate::stdlib::convert::{
    self, date_to_epoch_days, datetime_to_epoch_micros, parse_number_in, round_half_even,
};
use crate::value::column::{Chunk, WINDOW_ROWS};
use crate::value::unpack::append_cells;
use crate::value::{Column, Lazy, TableValue, TypeValue, Value};

/// The Arrow type DashCraft uses for an M column type.
pub fn arrow_type_for(ty: &TypeValue) -> DataType {
    match ty.base() {
        PrimitiveType::Text => DataType::Utf8,
        PrimitiveType::Number => match ty.facet_kind() {
            Some(f) if f.is_integer() => DataType::Int64,
            _ => DataType::Float64,
        },
        PrimitiveType::Logical => DataType::Boolean,
        PrimitiveType::Date => DataType::Date32,
        PrimitiveType::DateTime => DataType::Timestamp(TimeUnit::Microsecond, None),
        PrimitiveType::DateTimeZone => {
            DataType::Timestamp(TimeUnit::Microsecond, Some("UTC".into()))
        }
        PrimitiveType::Time => DataType::Time64(TimeUnit::Microsecond),
        PrimitiveType::Duration => DataType::Duration(TimeUnit::Microsecond),
        _ => DataType::Utf8,
    }
}

fn infer_column_type(ty: &TypeValue, cells: &Column) -> DataType {
    if !matches!(ty.base(), PrimitiveType::Any | PrimitiveType::AnyNonNull) {
        return arrow_type_for(ty);
    }
    let mut kind = None;
    let mut window = Vec::new();
    for start in (0..cells.len()).step_by(WINDOW_ROWS) {
        cells.window(start..start.saturating_add(WINDOW_ROWS), &mut window);
        for c in &window {
            if let Lazy::Value(v) = c {
                if v.is_null() {
                    continue;
                }
                let k = v.kind();
                match kind {
                    None => kind = Some(k),
                    Some(prev) if prev == k => {}
                    Some(_) => return DataType::Utf8,
                }
            }
        }
    }
    match kind {
        Some(k) => arrow_type_for(&TypeValue::primitive(k.primitive())),
        None => DataType::Utf8,
    }
}

/// Converts a resolved table to a record batch. With `expected`, the batch has exactly those
/// columns (by name, in that order) coerced to those types; missing and extra columns are
/// reported together in one error. Without it, types are derived from the column types (or
/// from the values for `any` columns).
pub fn table_to_record_batch(
    table: &TableValue,
    expected: Option<&[(String, DataType)]>,
) -> Result<RecordBatch, MError> {
    table_into_record_batch(table.clone(), expected)
}

/// [`table_to_record_batch`] that frees every column of the table once it is converted.
pub fn table_into_record_batch(
    table: TableValue,
    expected: Option<&[(String, DataType)]>,
) -> Result<RecordBatch, MError> {
    let columns: Vec<(String, usize, DataType)> = match expected {
        Some(expected) => {
            let missing: Vec<&str> = expected
                .iter()
                .filter(|(n, _)| table.column_index(n).is_none())
                .map(|(n, _)| n.as_str())
                .collect();
            let extra: Vec<&str> = table
                .column_names()
                .iter()
                .filter(|n| !expected.iter().any(|(e, _)| e.as_str() == &***n))
                .map(|n| &**n)
                .collect();
            if !missing.is_empty() || !extra.is_empty() {
                let mut parts = Vec::new();
                if !missing.is_empty() {
                    parts.push(format!("missing column(s): {}", quote_list(&missing)));
                }
                if !extra.is_empty() {
                    parts.push(format!("unexpected column(s): {}", quote_list(&extra)));
                }
                return Err(MError::expression(format!(
                    "The query result does not match the table's columns: {}.",
                    parts.join("; ")
                )));
            }
            expected
                .iter()
                .filter_map(|(n, t)| table.column_index(n).map(|i| (n.clone(), i, t.clone())))
                .collect()
        }
        None => (0..table.column_count())
            .map(|i| {
                let ty = table.column_type(i).cloned().unwrap_or_else(TypeValue::any);
                let dt = match table.columns().get(i) {
                    Some(cells) => infer_column_type(&ty, cells),
                    None => DataType::Utf8,
                };
                (table.column_names()[i].to_string(), i, dt)
            })
            .collect(),
    };
    let mut fields = Vec::with_capacity(columns.len());
    let mut arrays: Vec<ArrayRef> = Vec::with_capacity(columns.len());
    let rows = table.row_count();
    let mut uses = vec![0usize; table.column_count()];
    for (_, index, _) in &columns {
        if let Some(n) = uses.get_mut(*index) {
            *n += 1;
        }
    }
    let mut sources: Vec<Option<Column>> = table
        .into_columns()
        .into_iter()
        .zip(&uses)
        .map(|(c, &n)| (n > 0).then_some(c))
        .collect();
    for (name, index, dt) in columns {
        let last = uses.get_mut(index).is_some_and(|n| {
            *n = n.saturating_sub(1);
            *n == 0
        });
        let source = sources
            .get_mut(index)
            .and_then(|c| if last { c.take() } else { c.clone() })
            .ok_or_else(|| MError::Internal("a table column is missing".into()))?;
        arrays.push(build_array(&name, &source, &dt)?);
        fields.push(Field::new(name, dt, true));
    }
    let options = RecordBatchOptions::new().with_row_count(Some(rows));
    RecordBatch::try_new_with_options(Arc::new(Schema::new(fields)), arrays, &options)
        .map_err(|e| MError::Internal(format!("building the Arrow batch failed: {e}")))
}

fn quote_list(names: &[&str]) -> String {
    names
        .iter()
        .map(|n| format!("'{n}'"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn cell_value(column: &str, row: usize, cell: &Lazy) -> Result<Value, MError> {
    cell.resolved()
        .map(Value::into_plain)
        .map_err(|e| e.with_context(&format!("Row {}, column '{column}'", row + 1)))
}

fn coerce_error(column: &str, row: usize, v: &Value, target: &str) -> MError {
    MError::data_format(format!(
        "Row {}, column '{column}': cannot convert {} to {target}.",
        row + 1,
        crate::value::format::describe(v)
    ))
}

fn build_array(column: &str, source: &Column, dt: &DataType) -> Result<ArrayRef, MError> {
    let chunks = match source.chunks() {
        None => return cells_to_array(column, 0, source.cells(), dt),
        Some([]) => return cells_to_array(column, 0, &[], dt),
        Some(chunks) => chunks,
    };
    let mut parts = Vec::with_capacity(chunks.len());
    let mut start = 0;
    let mut unpacked = Vec::new();
    for chunk in chunks {
        parts.push(match chunk {
            Chunk::Cells(cells) => cells_to_array(column, start, cells, dt)?,
            Chunk::Arrow(a) => match convert_array(a, dt) {
                Some(array) => array,
                None => {
                    unpacked.clear();
                    append_cells(a, &mut unpacked);
                    cells_to_array(column, start, &unpacked, dt)?
                }
            },
        });
        start += parts.last().map_or(0, |p| p.len());
    }
    if let [only] = parts.as_slice() {
        return Ok(Arc::clone(only));
    }
    let parts: Vec<&dyn Array> = parts.iter().map(AsRef::as_ref).collect();
    concat(&parts)
        .map_err(|e| MError::expression(format!("Column '{column}' is too large to load: {e}")))
}

/// `array` as `dt` in one go, exactly as [`cells_to_array`] converts its cells; `None` when that is
/// not possible for these types or values.
fn convert_array(array: &ArrayRef, dt: &DataType) -> Option<ArrayRef> {
    const DAYS: i32 = 90_000_000;
    const MICROS_PER_DAY: i64 = 86_400_000_000;
    match (array.data_type(), dt) {
        (DataType::Null, _) => Some(new_null_array(dt, array.len())),
        (DataType::Utf8, DataType::Utf8) | (DataType::Boolean, DataType::Boolean) => {
            Some(Arc::clone(array))
        }
        (DataType::Date32, DataType::Date32) => {
            in_range(array.as_primitive::<Date32Type>(), DAYS).then(|| Arc::clone(array))
        }
        (DataType::Date32, DataType::Timestamp(TimeUnit::Microsecond, tz)) => {
            let days = array.as_primitive::<Date32Type>();
            in_range(days, DAYS).then(|| {
                let micros: TimestampMicrosecondArray =
                    days.unary(|d| i64::from(d) * MICROS_PER_DAY);
                Arc::new(micros.with_timezone_opt(tz.clone())) as ArrayRef
            })
        }
        (
            DataType::Timestamp(TimeUnit::Microsecond, _),
            DataType::Timestamp(TimeUnit::Microsecond, tz),
        ) => {
            let micros = array.as_primitive::<TimestampMicrosecondType>();
            in_range(micros, i64::from(DAYS) * MICROS_PER_DAY)
                .then(|| Arc::new(micros.clone().with_timezone_opt(tz.clone())) as ArrayRef)
        }
        (_, DataType::Float64) => numbers(array).map(|n| Arc::new(n) as ArrayRef),
        (_, DataType::Int64) => {
            let numbers = numbers(array)?;
            let fits = numbers
                .iter()
                .flatten()
                .all(|n| n.is_finite() && round_half_even(n, 0).abs() < 9.2e18);
            fits.then(|| {
                let ints: Int64Array = numbers.unary(|n| round_half_even(n, 0) as i64);
                Arc::new(ints) as ArrayRef
            })
        }
        _ => None,
    }
}

/// Whether every value lies within `limit` of 0, so that M has a date for it.
fn in_range<T: ArrowPrimitiveType>(array: &PrimitiveArray<T>, limit: T::Native) -> bool
where
    T::Native: std::ops::Neg<Output = T::Native>,
{
    min(array).is_none_or(|v| v >= -limit) && max(array).is_none_or(|v| v <= limit)
}

/// The numbers of `array` as M sees them.
fn numbers(array: &ArrayRef) -> Option<Float64Array> {
    Some(match array.data_type() {
        DataType::Int16 => array.as_primitive::<Int16Type>().unary(f64::from),
        DataType::Int32 => array.as_primitive::<Int32Type>().unary(f64::from),
        DataType::Int64 => array.as_primitive::<Int64Type>().unary(|n| n as f64),
        DataType::Float32 => array.as_primitive::<Float32Type>().unary(f64::from),
        DataType::Float64 => array.as_primitive::<Float64Type>().clone(),
        DataType::Decimal128(_, scale) => {
            let factor = 10f64.powi(i32::from(*scale));
            array
                .as_primitive::<Decimal128Type>()
                .unary(|n| n as f64 / factor)
        }
        _ => return None,
    })
}

/// Converts `cells`, of which the first is row `start` of the column.
fn cells_to_array(
    column: &str,
    start: usize,
    cells: &[Lazy],
    dt: &DataType,
) -> Result<ArrayRef, MError> {
    let cell = |row: usize| match cells.get(row) {
        Some(c) => cell_value(column, start + row, c),
        None => Ok(Value::Null),
    };
    match coerce_values(cells.len(), dt, cell, false) {
        Ok((array, _)) => Ok(array),
        Err(CoerceError::Value(u)) => Err(coerce_error(column, start + u.row, &u.value, u.target)),
        Err(CoerceError::Cell(e)) => Err(e),
        Err(CoerceError::Unsupported(other)) => Err(MError::expression(format!(
            "Column '{column}': Arrow type {other} is not supported (use Utf8, Int64, Float64, Boolean, Timestamp(µs), Date32, Time64(µs) or Duration(µs))."
        ))),
    }
}

/// A value that does not convert to an Arrow type (see the module docs).
#[derive(Debug, Clone)]
pub struct Unconverted {
    /// Zero-based row.
    pub row: usize,
    pub value: Value,
    /// The value as text (`Text.From`, or a description of a compound value).
    pub text: String,
    /// The target in messages: `text`, `Int64`, `Float64`, `Boolean`,
    /// `datetime`, `date`, `time` or `duration`.
    pub target: &'static str,
}

impl Unconverted {
    fn new(row: usize, value: Value, target: &'static str) -> Self {
        let text = text_of(&value).unwrap_or_else(|| crate::value::format::describe(&value));
        Self {
            row,
            value,
            text,
            target,
        }
    }
}

/// Why [`coerce_values`] failed.
#[derive(Debug, Clone)]
pub enum CoerceError {
    /// A value does not convert (and the conversion is not lenient).
    Value(Unconverted),
    /// Reading a value failed.
    Cell(MError),
    /// The Arrow type is not one of the module docs.
    Unsupported(DataType),
}

/// Converts the values `cell(0)`, …, `cell(len - 1)` to an Arrow array of
/// type `dt` with the rules of the module docs (the ones a refresh applies
/// to a query result). `null` becomes an Arrow null. A value that does not
/// convert fails the conversion; with `lenient` it becomes null too and the
/// first one is returned with the array.
///
/// # Errors
/// [`CoerceError::Value`] for the first value that does not convert (unless
/// `lenient`), [`CoerceError::Cell`] when `cell` fails and
/// [`CoerceError::Unsupported`] for an unsupported type.
pub fn coerce_values(
    len: usize,
    dt: &DataType,
    mut cell: impl FnMut(usize) -> Result<Value, MError>,
    lenient: bool,
) -> Result<(ArrayRef, Option<Unconverted>), CoerceError> {
    let utc = Utc.fix();
    let mut first: Option<Unconverted> = None;
    macro_rules! fill {
        ($builder:expr, $target:expr, |$v:ident| $conv:expr) => {{
            let mut b = $builder;
            for row in 0..len {
                let $v = cell(row).map_err(CoerceError::Cell)?;
                if $v.is_null() {
                    b.append_null();
                    continue;
                }
                let converted: Option<_> = $conv;
                match converted {
                    Some(x) => b.append_value(x),
                    None => {
                        if !lenient {
                            return Err(CoerceError::Value(Unconverted::new(row, $v, $target)));
                        }
                        if first.is_none() {
                            first = Some(Unconverted::new(row, $v, $target));
                        }
                        b.append_null();
                    }
                }
            }
            Arc::new(b.finish()) as ArrayRef
        }};
    }
    let array = match dt {
        DataType::Utf8 => fill!(StringBuilder::new(), "text", |v| text_of(&v)),
        DataType::LargeUtf8 => fill!(LargeStringBuilder::new(), "text", |v| text_of(&v)),
        DataType::Int64 => fill!(Int64Builder::new(), "Int64", |v| number_of(&v)
            .map(|n| round_half_even(n, 0))
            .filter(|n| n.is_finite() && n.abs() < 9.2e18)
            .map(|n| n as i64)),
        DataType::Float64 => fill!(Float64Builder::new(), "Float64", |v| number_of(&v)),
        DataType::Boolean => fill!(BooleanBuilder::new(), "Boolean", |v| match &v {
            Value::Logical(b) => Some(*b),
            Value::Number(n) => Some(*n != 0.0),
            Value::Text(_) => convert::to_logical(&v).ok().and_then(|x| x.as_logical()),
            _ => None,
        }),
        DataType::Timestamp(TimeUnit::Microsecond, tz) => {
            let builder = match tz {
                Some(tz) => TimestampMicrosecondBuilder::new().with_timezone(tz.clone()),
                None => TimestampMicrosecondBuilder::new(),
            };
            fill!(builder, "datetime", |v| match &v {
                Value::DateTimeZone(d) => Some(d.timestamp_micros()),
                _ => match convert::to_datetime_in(&v, utc, Culture::en_us()) {
                    Ok(Value::DateTime(d)) => Some(datetime_to_epoch_micros(d)),
                    _ => None,
                },
            })
        }
        DataType::Date32 => fill!(Date32Builder::new(), "date", |v| match convert::to_date_in(
            &v,
            Culture::en_us()
        ) {
            Ok(Value::Date(d)) => Some(date_to_epoch_days(d)),
            _ => None,
        }),
        DataType::Time64(TimeUnit::Microsecond) => {
            fill!(
                Time64MicrosecondBuilder::new(),
                "time",
                |v| match convert::to_time_in(&v, Culture::en_us()) {
                    Ok(Value::Time(t)) => Some(
                        i64::from(t.num_seconds_from_midnight()) * 1_000_000
                            + i64::from(t.nanosecond() % 1_000_000_000) / 1_000,
                    ),
                    _ => None,
                }
            )
        }
        DataType::Duration(TimeUnit::Microsecond) => {
            fill!(
                DurationMicrosecondBuilder::new(),
                "duration",
                |v| match convert::to_duration(&v) {
                    Ok(Value::Duration(d)) => d.num_microseconds(),
                    _ => None,
                }
            )
        }
        other => return Err(CoerceError::Unsupported(other.clone())),
    };
    Ok((array, first))
}

fn text_of(v: &Value) -> Option<String> {
    crate::value::format::value_to_text(v)
}

fn number_of(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => Some(*n),
        Value::Logical(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Text(t) => parse_number_in(t, Culture::en_us()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use arrow::array::{
        BooleanArray, Date32Array, Decimal128Array, Float32Array, Int16Array, Int32Array,
        StringArray,
    };

    fn arrays() -> Vec<ArrayRef> {
        let micros = vec![
            Some(0),
            None,
            Some(-1),
            Some(1_700_000_000_123_456),
            Some(i64::MAX),
        ];
        let decimals = vec![Some(12_345), None, Some(-5), Some(10i128.pow(30))];
        vec![
            Arc::new(Int16Array::from(vec![Some(1), None, Some(-3)])),
            Arc::new(Int32Array::from(vec![Some(1), None, Some(i32::MIN)])),
            Arc::new(Int64Array::from(vec![Some((1 << 53) + 1), None, Some(-7)])),
            Arc::new(Int64Array::from(vec![Some(i64::MAX), None])),
            Arc::new(Float32Array::from(vec![Some(1.1), None])),
            Arc::new(Float64Array::from(vec![
                Some(2.5),
                Some(3.5),
                None,
                Some(-0.4),
            ])),
            Arc::new(Float64Array::from(vec![Some(f64::NAN), Some(1e300)])),
            Arc::new(
                Decimal128Array::from(decimals)
                    .with_precision_and_scale(38, 3)
                    .unwrap(),
            ),
            Arc::new(StringArray::from(vec![Some("a"), None, Some("")])),
            Arc::new(StringArray::from(vec![Some("12"), None, Some("1.5")])),
            Arc::new(BooleanArray::from(vec![Some(true), None, Some(false)])),
            Arc::new(Date32Array::from(vec![
                Some(0),
                None,
                Some(-719_163),
                Some(20_000),
            ])),
            Arc::new(Date32Array::from(vec![Some(i32::MAX), Some(1)])),
            Arc::new(TimestampMicrosecondArray::from(micros.clone())),
            Arc::new(TimestampMicrosecondArray::from(micros[..4].to_vec()).with_timezone("UTC")),
            new_null_array(&DataType::Null, 3),
        ]
    }

    #[test]
    fn converting_a_whole_array_gives_what_converting_its_cells_gives() {
        let types = [
            DataType::Utf8,
            DataType::Int64,
            DataType::Float64,
            DataType::Boolean,
            DataType::Date32,
            DataType::Timestamp(TimeUnit::Microsecond, None),
            DataType::Timestamp(TimeUnit::Microsecond, Some("UTC".into())),
        ];
        let mut converted = 0;

        for array in arrays() {
            let mut cells = Vec::new();
            append_cells(&array, &mut cells);
            for dt in &types {
                let Some(whole) = convert_array(&array, dt) else {
                    continue;
                };
                let by_cell = cells_to_array("c", 0, &cells, dt).unwrap();

                assert_eq!(whole.data_type(), dt);
                assert_eq!(format!("{whole:?}"), format!("{by_cell:?}"));
                converted += 1;
            }
        }

        assert!(converted > 25, "{converted}");
    }

    #[test]
    fn an_error_in_a_later_chunk_names_its_row() {
        let text = |t: &str| Arc::new(StringArray::from(vec!["1", t])) as ArrayRef;
        let column = Column::packed(vec![Chunk::Arrow(text("2")), Chunk::Arrow(text("x"))]);

        let error = build_array("Qty", &column, &DataType::Int64).unwrap_err();

        assert_eq!(
            error.to_string(),
            "DataFormat.Error: Row 4, column 'Qty': cannot convert \"x\" to Int64."
        );
    }
}
