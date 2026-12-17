//! Changing the data type of a data (source) column converts its loaded
//! values in place, as Power BI Desktop does when the type is changed in
//! Table view or Column tools: no M step is added and the next refresh
//! loads the query result as the new type.
//!
//! A value that does not convert refuses the change
//! ([`ConversionError::Value`], the message Desktop shows), unless the step
//! is an undo or a redo (they must not get stuck): then it becomes BLANK
//! and the column reports an error. The arrays of consecutive conversions
//! are kept ([`Conversions`]) so undoing and redoing a lossy conversion
//! (e.g. decimals to whole numbers) restores the exact values.
//!
//! Rules (the model culture parses and formats text):
//! - to text: numbers, dates and booleans as `FORMAT` without a format
//!   string shows them;
//! - to whole number: numbers rounded half away from zero, dates as their
//!   serial number, `TRUE`/`FALSE` as 1/0, text parsed as a number;
//! - to decimal / fixed decimal: the same without rounding (fixed decimals
//!   keep 4 decimals);
//! - to date/time: numbers as serial dates, text parsed as a date, a date
//!   and a time, or a time (on 1899-12-30); `TRUE`/`FALSE` do not convert;
//! - to true/false: numbers are `TRUE` unless 0, text `true`/`false`;
//!   dates do not convert;
//! - BLANK stays BLANK; empty text does not convert to a number, a date or
//!   a boolean (Desktop: "Cannot convert value '' of type Text …").

use std::collections::HashMap;
use std::time::Instant;

use arrow::array::ArrayRef;
use pbi_engine::Value;
use pbi_engine::value::{values_from_array, values_to_array};
use pbi_locale::Culture;
use pbi_model::{DataType, ObjectId};

use crate::refresh::{millis, plain_error};
use crate::report::{Recalculated, TableStatus};

/// Fixed decimals are stored as integers scaled by 10⁴ with 19 digits.
const DECIMAL_FACTOR: i128 = 10_000;
const DECIMAL_LIMIT: i128 = 10_000_000_000_000_000_000;

/// Converted arrays kept per column for undo and redo.
const MAX_CHAIN: usize = 16;

/// Why a data column's loaded values cannot change to a data type.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ConversionError {
    /// A value does not convert; nothing changed.
    #[error(
        "Cannot convert value '{value}' of type {} to type {}.",
        type_label(from),
        type_label(to)
    )]
    Value {
        table: String,
        column: String,
        /// Zero-based row of the first value that does not convert.
        row: usize,
        /// The value as text.
        value: String,
        from: DataType,
        to: DataType,
    },
    /// The column's values cannot be converted at all (e.g. to binary).
    #[error(
        "Cannot change the data type of '{table}'[{column}] to {}: {message}",
        type_label(to)
    )]
    Data {
        table: String,
        column: String,
        to: DataType,
        message: String,
    },
}

/// The type names Power BI's engine uses in conversion errors.
#[must_use]
pub fn type_label(data_type: &DataType) -> &str {
    match data_type {
        DataType::String => "Text",
        DataType::Int64 | DataType::Double | DataType::Decimal => "Number",
        DataType::DateTime => "Date",
        DataType::Boolean => "True/False",
        DataType::Binary => "Binary",
        DataType::Variant => "Variant",
        DataType::Automatic => "Automatic",
        DataType::Unknown(other) => other,
    }
}

fn value_label(value: &Value, column: &DataType) -> DataType {
    match value {
        Value::String(_) => DataType::String,
        Value::Integer(_) => DataType::Int64,
        Value::Double(_) => DataType::Double,
        Value::Decimal(_) => DataType::Decimal,
        Value::DateTime(_) => DataType::DateTime,
        Value::Boolean(_) => DataType::Boolean,
        Value::Blank => column.clone(),
    }
}

/// Converts one value to `to` (see the module docs); `None` when it does
/// not convert.
#[must_use]
pub fn convert_value(value: &Value, to: &DataType, culture: &str) -> Option<Value> {
    if value.is_blank() {
        return Some(Value::Blank);
    }
    let cult = Culture::for_dax(culture);
    let number = |v: &Value| -> Option<f64> {
        match v {
            Value::Boolean(b) => Some(if *b { 1.0 } else { 0.0 }),
            Value::String(s) => cult.parse_number(s.trim(), false),
            other => other.as_f64(),
        }
    };
    match to {
        DataType::String => Some(match value {
            Value::String(_) => value.clone(),
            other => Value::string(pbi_dax::format_value(other, None, culture)),
        }),
        DataType::Int64 => match value {
            Value::Integer(_) => Some(value.clone()),
            Value::Decimal(raw) => round_decimal(*raw).map(Value::Integer),
            other => number(other).and_then(round_to_i64).map(Value::Integer),
        },
        DataType::Double => match value {
            Value::Double(_) => Some(value.clone()),
            other => number(other).filter(|n| n.is_finite()).map(Value::Double),
        },
        DataType::Decimal => match value {
            Value::Decimal(_) => Some(value.clone()),
            Value::Integer(i) => {
                let raw = i128::from(*i) * DECIMAL_FACTOR;
                (raw.abs() < DECIMAL_LIMIT).then_some(Value::Decimal(raw))
            }
            other => number(other)
                .and_then(Value::decimal_from_f64)
                .filter(|d| matches!(d, Value::Decimal(raw) if raw.abs() < DECIMAL_LIMIT)),
        },
        DataType::DateTime => match value {
            Value::DateTime(_) => Some(value.clone()),
            Value::Boolean(_) => None,
            Value::String(s) => parse_datetime(cult, s.trim()),
            other => other.as_f64().and_then(Value::from_oadate),
        },
        DataType::Boolean => match value {
            Value::Boolean(_) => Some(value.clone()),
            Value::DateTime(_) => None,
            Value::String(s) => {
                let s = s.trim();
                if s.eq_ignore_ascii_case("true") {
                    Some(Value::Boolean(true))
                } else if s.eq_ignore_ascii_case("false") {
                    Some(Value::Boolean(false))
                } else {
                    None
                }
            }
            other => other.as_f64().map(|n| Value::Boolean(n != 0.0)),
        },
        DataType::Binary | DataType::Variant | DataType::Automatic | DataType::Unknown(_) => None,
    }
}

fn round_to_i64(n: f64) -> Option<i64> {
    let r = n.round();
    // `i64::MAX as f64` rounds up to 2^63, which is out of range.
    (r.is_finite() && (-9_223_372_036_854_775_808.0..9_223_372_036_854_775_808.0).contains(&r))
        .then_some(r as i64)
}

fn round_decimal(raw: i128) -> Option<i64> {
    let quotient = raw / DECIMAL_FACTOR;
    let remainder = raw % DECIMAL_FACTOR;
    let rounded = if remainder.abs() * 2 >= DECIMAL_FACTOR {
        quotient + raw.signum()
    } else {
        quotient
    };
    i64::try_from(rounded).ok()
}

/// A date, a date and a time (`T` or white space between them) or a time.
fn parse_datetime(cult: &Culture, text: &str) -> Option<Value> {
    let at = |(y, m, d): (i32, u32, u32), (h, mi, s, nanos): (u32, u32, u32, u32)| {
        let micros = i64::from(nanos / 1000);
        match Value::datetime(i64::from(y), m, d, h, mi, s)? {
            Value::DateTime(us) => us.checked_add(micros).map(Value::DateTime),
            _ => None,
        }
    };
    if text.is_empty() {
        return None;
    }
    if let Some(date) = cult.parse_date(text) {
        return at(date, (0, 0, 0, 0));
    }
    let splits = text
        .char_indices()
        .filter(|(_, c)| c.is_whitespace() || *c == 'T')
        .map(|(i, c)| (i, c.len_utf8()));
    for (i, len) in splits {
        let (date, time) = (text.get(..i)?, text.get(i + len..)?);
        if let (Some(date), Some(time)) =
            (cult.parse_date(date.trim()), cult.parse_time(time.trim()))
        {
            return at(date, time);
        }
    }
    cult.parse_time(text)
        .and_then(|time| at((1899, 12, 30), time))
}

fn value_text(value: &Value, culture: &str) -> String {
    match value {
        Value::String(s) => s.to_string(),
        other => pbi_dax::format_value(other, None, culture),
    }
}

/// Converts a column's values (`from` is the column's current model type).
/// With `lenient`, values that do not convert become BLANK and the first
/// one is returned with the array.
///
/// # Errors
/// [`ConversionError::Value`] for the first value that does not convert
/// (unless `lenient`); [`ConversionError::Data`] when the values cannot be
/// read or the target type cannot hold values.
pub fn convert_array(
    array: &ArrayRef,
    location: (&str, &str),
    from: &DataType,
    to: &DataType,
    culture: &str,
    lenient: bool,
) -> Result<(ArrayRef, Option<ConversionError>), Box<ConversionError>> {
    let (table, column) = location;
    let data_error = |message: String| {
        Box::new(ConversionError::Data {
            table: table.to_owned(),
            column: column.to_owned(),
            to: to.clone(),
            message,
        })
    };
    let values = values_from_array(array).map_err(|e| data_error(e.to_string()))?;
    let mut out = Vec::with_capacity(values.len());
    let mut first = None;
    for (row, value) in values.iter().enumerate() {
        match convert_value(value, to, culture) {
            Some(v) => out.push(v),
            None => {
                let error = ConversionError::Value {
                    table: table.to_owned(),
                    column: column.to_owned(),
                    row,
                    value: value_text(value, culture),
                    from: value_label(value, from),
                    to: to.clone(),
                };
                if !lenient {
                    return Err(Box::new(error));
                }
                first.get_or_insert(error);
                out.push(Value::Blank);
            }
        }
    }
    let target = pbi_engine::arrow_type(to);
    let converted = values_to_array(&out, &target).map_err(|e| data_error(e.to_string()))?;
    Ok((converted, first))
}

/// Which history step an edit is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// A new edit (strict: see [`crate::recalc`]).
    Do,
    Undo,
    Redo,
}

impl Step {
    pub fn strict(self) -> bool {
        self == Step::Do
    }
}

/// A data column whose data type an edit changed.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Converted {
    pub id: ObjectId,
    /// Table and column names after the edit.
    pub table: String,
    pub column: String,
    pub from: DataType,
    pub to: DataType,
}

/// A conversion checked before the edit that makes it
/// ([`Session::check_column_conversion`](crate::Session::check_column_conversion)).
#[derive(Debug, Clone)]
struct Pending {
    id: ObjectId,
    source: ArrayRef,
    to: DataType,
    converted: ArrayRef,
}

/// The arrays of the consecutive conversions of data columns, in history
/// order, so undo and redo restore exact values.
#[derive(Debug, Clone, Default)]
pub(crate) struct Conversions {
    chains: HashMap<ObjectId, Vec<(DataType, ArrayRef)>>,
    pending: Option<Pending>,
}

fn same_array(a: &ArrayRef, b: &ArrayRef) -> bool {
    std::ptr::addr_eq(std::sync::Arc::as_ptr(a), std::sync::Arc::as_ptr(b))
}

impl Conversions {
    /// Remembers a checked conversion for the edit that follows.
    pub fn set_pending(
        &mut self,
        id: ObjectId,
        source: ArrayRef,
        to: DataType,
        converted: ArrayRef,
    ) {
        self.pending = Some(Pending {
            id,
            source,
            to,
            converted,
        });
    }

    /// The array a step converting `current` to `to` produced before.
    fn cached(
        &self,
        id: ObjectId,
        current: &ArrayRef,
        to: &DataType,
        step: Step,
    ) -> Option<ArrayRef> {
        if step == Step::Do {
            return self
                .pending
                .as_ref()
                .filter(|p| p.id == id && &p.to == to && same_array(&p.source, current))
                .map(|p| p.converted.clone());
        }
        let chain = self.chains.get(&id)?;
        let at = chain.iter().position(|(_, a)| same_array(a, current))?;
        let next = match step {
            Step::Undo => at.checked_sub(1)?,
            _ => at.checked_add(1)?,
        };
        chain
            .get(next)
            .filter(|(t, _)| t == to)
            .map(|(_, a)| a.clone())
    }

    /// Records a conversion of `current` (of type `from`) to `converted`.
    fn record(
        &mut self,
        id: ObjectId,
        (from, current): (&DataType, &ArrayRef),
        (to, converted): (&DataType, &ArrayRef),
        step: Step,
    ) {
        let chain = self.chains.entry(id).or_default();
        let at = chain.iter().position(|(_, a)| same_array(a, current));
        let new_pair = (to.clone(), converted.clone());
        let old_pair = (from.clone(), current.clone());
        match (step, at) {
            (Step::Undo, _) => *chain = vec![new_pair, old_pair],
            (_, Some(at)) => {
                chain.truncate(at + 1);
                chain.push(new_pair);
            }
            (_, None) => *chain = vec![old_pair, new_pair],
        }
        if chain.len() > MAX_CHAIN {
            let excess = chain.len() - MAX_CHAIN;
            chain.drain(..excess);
        }
    }
}

/// Converts the loaded values of the data columns whose type an edit
/// changed (see the module docs), records the arrays in `conversions` and
/// returns a result per converted column of a loaded table. Columns that
/// are not stored are skipped (the type alone changes).
///
/// # Errors
/// On a [`Step::Do`], the first value that does not convert (or the data
/// cannot be stored); nothing in `engine` should be published then.
pub(crate) fn convert_columns(
    engine: &mut pbi_engine::Engine,
    converted: &[Converted],
    conversions: &mut Conversions,
    culture: &str,
    step: Step,
) -> Result<Vec<Recalculated>, Box<ConversionError>> {
    let mut out = Vec::new();
    for c in converted {
        let Some((current, loaded)) = engine.table(&c.table).ok().and_then(|data| {
            data.column(&c.column)
                .ok()
                .map(|a| (a.clone(), data.is_loaded()))
        }) else {
            continue;
        };
        let start = Instant::now();
        let mut status = TableStatus::Ok;
        let array = match conversions.cached(c.id, &current, &c.to, step) {
            Some(array) => array,
            None => {
                let (array, failed) = convert_array(
                    &current,
                    (&c.table, &c.column),
                    &c.from,
                    &c.to,
                    culture,
                    !step.strict(),
                )?;
                if let Some(e) = failed {
                    status = plain_error(
                        format!("{e} The values that do not convert are blank."),
                        false,
                    );
                }
                array
            }
        };
        engine
            .add_column(&c.table, &c.column, array.clone())
            .map_err(|e| {
                Box::new(ConversionError::Data {
                    table: c.table.clone(),
                    column: c.column.clone(),
                    to: c.to.clone(),
                    message: format!("cannot store the column: {e}"),
                })
            })?;
        conversions.record(c.id, (&c.from, &current), (&c.to, &array), step);
        if loaded {
            out.push(Recalculated {
                table: c.table.clone(),
                column: Some(c.column.clone()),
                id: c.id,
                duration_ms: millis(start.elapsed()),
                status,
            });
        }
    }
    if step == Step::Do {
        conversions.pending = None;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use arrow::array::{Float64Array, Int64Array, StringArray};
    use std::sync::Arc;

    fn conv(v: Value, to: DataType) -> Option<Value> {
        convert_value(&v, &to, "en-US")
    }

    #[test]
    fn numbers_round_half_away_from_zero() {
        assert_eq!(
            conv(Value::Double(2.5), DataType::Int64),
            Some(Value::Integer(3))
        );
        assert_eq!(
            conv(Value::Double(-2.5), DataType::Int64),
            Some(Value::Integer(-3))
        );
        assert_eq!(
            conv(Value::Decimal(15_000), DataType::Int64),
            Some(Value::Integer(2))
        );
        assert_eq!(
            conv(Value::Decimal(-14_999), DataType::Int64),
            Some(Value::Integer(-1))
        );
        assert_eq!(
            conv(Value::Boolean(true), DataType::Int64),
            Some(Value::Integer(1))
        );
        assert_eq!(conv(Value::Double(f64::NAN), DataType::Int64), None);
        assert_eq!(conv(Value::Double(1e300), DataType::Int64), None);
    }

    #[test]
    fn text_parses_with_the_culture() {
        assert_eq!(
            conv(Value::string(" 42 "), DataType::Int64),
            Some(Value::Integer(42))
        );
        assert_eq!(
            conv(Value::string("1,234.5"), DataType::Double),
            Some(Value::Double(1234.5))
        );
        assert_eq!(
            convert_value(&Value::string("1.234,5"), &DataType::Double, "de-DE"),
            Some(Value::Double(1234.5))
        );
        assert_eq!(conv(Value::string("abc"), DataType::Int64), None);
        assert_eq!(conv(Value::string(""), DataType::Double), None);
        assert_eq!(conv(Value::Blank, DataType::Double), Some(Value::Blank));
        assert_eq!(
            conv(Value::string("TRUE"), DataType::Boolean),
            Some(Value::Boolean(true))
        );
        assert_eq!(conv(Value::string("yes"), DataType::Boolean), None);
    }

    #[test]
    fn dates_convert_to_and_from_text_and_numbers() {
        let day = Value::date(2024, 3, 15);
        assert_eq!(conv(Value::string("2024-03-15"), DataType::DateTime), day);
        assert_eq!(
            conv(Value::string("2024-03-15T10:30:00"), DataType::DateTime),
            Value::datetime(2024, 3, 15, 10, 30, 0)
        );
        assert_eq!(
            conv(Value::string("3/15/2024 10:30 PM"), DataType::DateTime),
            Value::datetime(2024, 3, 15, 22, 30, 0)
        );
        assert_eq!(conv(Value::string("not a date"), DataType::DateTime), None);
        let Some(Value::String(text)) = conv(day.clone().unwrap_or(Value::Blank), DataType::String)
        else {
            panic!("a date converts to text");
        };
        assert!(text.starts_with("3/15/2024"), "{text}");
        assert_eq!(conv(Value::Integer(45366), DataType::DateTime), day);
        assert_eq!(conv(Value::Boolean(true), DataType::DateTime), None);
        assert_eq!(
            conv(day.unwrap_or(Value::Blank), DataType::Int64),
            Some(Value::Integer(45366))
        );
    }

    #[test]
    fn fixed_decimals_keep_four_decimals_and_19_digits() {
        assert_eq!(
            conv(Value::Double(1.23456), DataType::Decimal),
            Some(Value::Decimal(12_346))
        );
        assert_eq!(
            conv(Value::Integer(7), DataType::Decimal),
            Some(Value::Decimal(70_000))
        );
        assert_eq!(conv(Value::Integer(i64::MAX), DataType::Decimal), None);
    }

    #[test]
    fn arrays_convert_or_name_the_first_failing_value() {
        let array: ArrayRef = Arc::new(StringArray::from(vec![
            Some("1"),
            None,
            Some("x"),
            Some("y"),
        ]));
        let err = convert_array(
            &array,
            ("T", "C"),
            &DataType::String,
            &DataType::Int64,
            "en-US",
            false,
        )
        .err();
        assert_eq!(
            err.as_ref().map(ToString::to_string).as_deref(),
            Some("Cannot convert value 'x' of type Text to type Number.")
        );
        assert!(matches!(
            err.as_deref(),
            Some(ConversionError::Value { row: 2, .. })
        ));
        let Ok((out, first)) = convert_array(
            &array,
            ("T", "C"),
            &DataType::String,
            &DataType::Int64,
            "en-US",
            true,
        ) else {
            panic!("lenient conversion succeeds");
        };
        assert!(matches!(first, Some(ConversionError::Value { row: 2, .. })));
        let ints = out
            .as_any()
            .downcast_ref::<Int64Array>()
            .map(|a| a.iter().collect::<Vec<_>>());
        assert_eq!(ints, Some(vec![Some(1), None, None, None]));
    }

    #[test]
    fn undo_and_redo_restore_the_exact_arrays() {
        let id = ObjectId(7);
        let original: ArrayRef = Arc::new(Float64Array::from(vec![1.4, 2.6]));
        let mut conversions = Conversions::default();
        let rounded: ArrayRef = Arc::new(Int64Array::from(vec![1, 3]));
        conversions.record(
            id,
            (&DataType::Double, &original),
            (&DataType::Int64, &rounded),
            Step::Do,
        );
        let undo = conversions.cached(id, &rounded, &DataType::Double, Step::Undo);
        assert!(undo.is_some_and(|a| same_array(&a, &original)));
        let redo = conversions.cached(id, &original, &DataType::Int64, Step::Redo);
        assert!(redo.is_some_and(|a| same_array(&a, &rounded)));
        // A new conversion back to Double is fresh, not the original values.
        assert!(
            conversions
                .cached(id, &rounded, &DataType::Double, Step::Do)
                .is_none()
        );
        let again: ArrayRef = Arc::new(Float64Array::from(vec![1.0, 3.0]));
        conversions.record(
            id,
            (&DataType::Int64, &rounded),
            (&DataType::Double, &again),
            Step::Do,
        );
        let back = conversions.cached(id, &again, &DataType::Int64, Step::Undo);
        assert!(back.is_some_and(|a| same_array(&a, &rounded)));
        let first = conversions.cached(id, &rounded, &DataType::Double, Step::Undo);
        assert!(first.is_some_and(|a| same_array(&a, &original)));
    }
}
