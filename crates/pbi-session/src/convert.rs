//! Changing the data type of a data (source) column converts its loaded
//! values in place, as Power BI Desktop does when the type is changed in
//! Table view or Column tools: no M step is added and the next refresh
//! loads the query result as the new type.
//!
//! The values convert with the rules a refresh applies to a query result
//! ([`pbi_m::eval::arrow::coerce_values`]), so the column holds what the
//! next refresh of an M query loads: numbers round half to even to whole
//! numbers; text parses as an en-US number, date, date and time or
//! `true`/`false` (whatever the model culture, as a refresh does); numbers,
//! dates and logicals become text as `Text.From` writes them (whole numbers
//! with every digit, also beyond 2^53); numbers are
//! `TRUE` unless 0; dates do not convert to numbers or `TRUE`/`FALSE`, and
//! `TRUE`/`FALSE` not to dates. A loaded date/time column whose values are
//! all at midnight converts as dates (it was loaded from dates). BLANK stays
//! BLANK.
//!
//! A value that does not convert refuses the change
//! ([`ConversionError::Value`], the message Desktop shows), unless the step
//! is an undo or a redo (they must not get stuck): then it becomes BLANK
//! and the column reports an error. The arrays before and after each
//! conversion are kept per history state ([`Conversions`]) so undoing and
//! redoing a lossy conversion (e.g. decimals to whole numbers) restores the
//! exact values; they are released with the undo and redo steps that reach
//! their states, and when a refresh replaces the column's data. They count
//! toward the session's memory cap, and at most [`MAX_KEPT_PER_COLUMN`] are
//! kept per column: past either, an edit drops the oldest undo steps, as a
//! refresh does for the cap.

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use arrow::array::{Array, ArrayRef, AsArray};
use arrow::datatypes::TimestampMicrosecondType;
use pbi_engine::Value;
use pbi_m::MError;
use pbi_m::eval::arrow::{CoerceError, Unconverted, coerce_values};
use pbi_model::{DataType, Model, ObjectId};

use crate::refresh::mquery::{m_arrow_type, to_engine_type};
use crate::refresh::{millis, plain_error};
use crate::report::{Recalculated, TableStatus};

/// Microseconds per day.
const DAY_MICROS: i64 = 86_400_000_000;

/// The most arrays kept per converted column to undo and redo its
/// conversions (one more than the conversions undo can reach).
pub(crate) const MAX_KEPT_PER_COLUMN: usize = 32;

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

/// The model type of an M value, for messages (`column` when it has none).
fn value_label(value: &pbi_m::Value, column: &DataType) -> DataType {
    match value {
        pbi_m::Value::Text(_) => DataType::String,
        pbi_m::Value::Number(_) => DataType::Double,
        pbi_m::Value::Logical(_) => DataType::Boolean,
        pbi_m::Value::Date(_) | pbi_m::Value::DateTime(_) | pbi_m::Value::DateTimeZone(_) => {
            DataType::DateTime
        }
        _ => column.clone(),
    }
}

/// `true` when every value of a date/time array is at midnight.
fn all_midnight(array: &dyn Array) -> bool {
    array
        .as_primitive_opt::<TimestampMicrosecondType>()
        .is_some_and(|a| a.iter().flatten().all(|us| us.rem_euclid(DAY_MICROS) == 0))
}

/// Row `row` of an array of a canonical engine type as the M value a query
/// would have returned. Whole numbers bound for `text` are written in full
/// (as `Text.From` writes those up to 2^53; beyond, an M number would lose
/// digits and merge distinct keys).
fn m_value(array: &ArrayRef, row: usize, dates: bool, text: bool) -> Result<pbi_m::Value, MError> {
    let value = pbi_engine::value::value_from_array(array, row)
        .map_err(|e| MError::Internal(e.to_string()))?;
    Ok(match value {
        Value::Blank => pbi_m::Value::Null,
        Value::Boolean(b) => pbi_m::Value::Logical(b),
        Value::Integer(i) if text => pbi_m::Value::Text(i.to_string().into()),
        Value::Integer(i) => pbi_m::Value::Number(i as f64),
        Value::Double(d) => pbi_m::Value::Number(d),
        Value::Decimal(raw) => pbi_m::Value::Number(pbi_engine::value::decimal_to_f64(raw)),
        Value::String(s) => pbi_m::Value::Text(s),
        Value::DateTime(us) => {
            let at = chrono::DateTime::from_timestamp_micros(us)
                .ok_or_else(|| MError::Internal(format!("date/time {us} out of range")))?
                .naive_utc();
            if dates {
                pbi_m::Value::Date(at.date())
            } else {
                pbi_m::Value::DateTime(at)
            }
        }
    })
}

/// Converts a column's values (`from` is the column's current model type;
/// see the module docs). With `lenient`, values that do not convert become
/// BLANK and the first one is returned with the array.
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
    let value_error = |u: Unconverted| ConversionError::Value {
        table: table.to_owned(),
        column: column.to_owned(),
        row: u.row,
        from: value_label(&u.value, from),
        value: u.text,
        to: to.clone(),
    };
    let target = m_arrow_type(to)
        .ok_or_else(|| data_error(format!("values cannot be stored as {}", to.as_str())))?;
    let canonical =
        pbi_engine::value::to_canonical(array).map_err(|e| data_error(e.to_string()))?;
    let dates = all_midnight(canonical.as_ref());
    let text = *to == DataType::String;
    let cell = |row: usize| m_value(&canonical, row, dates, text);
    let (converted, first) = match coerce_values(canonical.len(), &target, cell, lenient) {
        Ok(done) => done,
        Err(CoerceError::Value(u)) => return Err(Box::new(value_error(u))),
        Err(CoerceError::Cell(e)) => return Err(data_error(e.to_string())),
        Err(CoerceError::Unsupported(t)) => {
            return Err(data_error(format!("Arrow type {t} is not supported")));
        }
    };
    let stored = to_engine_type(&converted, to)
        .map_err(|e| data_error(format!("cannot store the values: {e}")))?;
    Ok((stored, first.map(value_error)))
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

/// The history states (see [`pbi_model::History::current_state`]) a step
/// goes from and to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct States {
    pub from: u64,
    pub to: u64,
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

/// The arrays of converted data columns in the history states before and
/// after each conversion, so undo and redo restore exact values.
#[derive(Debug, Clone, Default)]
pub(crate) struct Conversions {
    arrays: HashMap<(ObjectId, u64), ArrayRef>,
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

    /// Forgets the checked conversion (the edit is done or did not happen).
    pub fn clear_pending(&mut self) {
        self.pending = None;
    }

    /// The array a step converting `current` to `to` produced before: the
    /// checked one for a new edit, the one of the target state for an undo
    /// or a redo that starts from the array it recorded.
    fn cached(
        &self,
        id: ObjectId,
        current: &ArrayRef,
        to: &DataType,
        step: Step,
        states: States,
    ) -> Option<ArrayRef> {
        if step == Step::Do {
            return self
                .pending
                .as_ref()
                .filter(|p| p.id == id && &p.to == to && same_array(&p.source, current))
                .map(|p| p.converted.clone());
        }
        let before = self.arrays.get(&(id, states.from))?;
        if !same_array(before, current) {
            return None;
        }
        self.arrays.get(&(id, states.to)).cloned()
    }

    /// Records a step that converted `current` to `converted`.
    fn record(&mut self, id: ObjectId, current: &ArrayRef, converted: &ArrayRef, states: States) {
        self.arrays.insert((id, states.from), current.clone());
        self.arrays.insert((id, states.to), converted.clone());
    }

    /// Keeps only the arrays of `states` (the states undo and redo can
    /// still reach).
    pub fn retain_states(&mut self, states: &HashSet<u64>) {
        self.arrays.retain(|(_, state), _| states.contains(state));
    }

    /// Drops the arrays of the columns whose loaded array in `engine` is
    /// none of them (a refresh or a load replaced it). Columns not in
    /// `model` keep theirs (an undo can bring a deleted column back).
    pub fn retain_loaded(&mut self, engine: &pbi_engine::Engine, model: &Model) {
        let ids: HashSet<ObjectId> = self.arrays.keys().map(|(id, _)| *id).collect();
        for id in ids {
            let loaded = model.tables.iter().find_map(|t| {
                let c = t.columns.iter().find(|c| c.id == id)?;
                engine.table(&t.name).ok()?.column(&c.name).ok().cloned()
            });
            let Some(loaded) = loaded else { continue };
            let known = self
                .arrays
                .iter()
                .any(|((i, _), a)| *i == id && same_array(a, &loaded));
            if !known {
                self.arrays.retain(|(i, _), _| *i != id);
            }
        }
    }

    /// `true` if an array of one of `states` is kept.
    pub fn holds_any(&self, states: &HashSet<u64>) -> bool {
        self.arrays.keys().any(|(_, state)| states.contains(state))
    }

    /// `true` if an array of a state other than `states` is kept.
    pub fn holds_other_than(&self, states: &HashSet<u64>) -> bool {
        self.arrays.keys().any(|(_, state)| !states.contains(state))
    }

    pub fn is_empty(&self) -> bool {
        self.arrays.is_empty()
    }

    /// The most arrays of `states` kept for one column.
    pub fn most_per_column(&self, states: &HashSet<u64>) -> usize {
        let mut counts: HashMap<ObjectId, usize> = HashMap::new();
        for (id, state) in self.arrays.keys() {
            if states.contains(state) {
                *counts.entry(*id).or_default() += 1;
            }
        }
        counts.into_values().max().unwrap_or(0)
    }

    /// Adds the arrays of `states` (all with `None`) to `held`.
    pub fn add_to_held(&self, states: Option<&HashSet<u64>>, held: &mut pbi_engine::HeldBuffers) {
        for ((_, state), array) in &self.arrays {
            if states.is_none_or(|s| s.contains(state)) {
                held.add_array_data(&array.to_data());
            }
        }
    }

    #[cfg(test)]
    pub fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    #[cfg(test)]
    pub fn states(&self) -> HashSet<u64> {
        self.arrays.keys().map(|(_, state)| *state).collect()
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
    step: Step,
    states: States,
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
        let array = match conversions.cached(c.id, &current, &c.to, step, states) {
            Some(array) => array,
            None => {
                let (array, failed) = convert_array(
                    &current,
                    (&c.table, &c.column),
                    &c.from,
                    &c.to,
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
        conversions.record(c.id, &current, &array, states);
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
        conversions.clear_pending();
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use arrow::array::{
        BooleanArray, Decimal128Array, Float64Array, Int64Array, StringArray,
        TimestampMicrosecondArray,
    };
    use std::sync::Arc;

    fn convert(array: ArrayRef, from: DataType, to: DataType) -> ArrayRef {
        match convert_array(&array, ("T", "C"), &from, &to, false) {
            Ok((out, None)) => out,
            other => panic!("conversion failed: {other:?}"),
        }
    }

    fn micros(y: i32, m: u32, d: u32, h: u32, mi: u32) -> i64 {
        chrono::NaiveDate::from_ymd_opt(y, m, d)
            .and_then(|date| date.and_hms_opt(h, mi, 0))
            .map(|at| at.and_utc().timestamp_micros())
            .unwrap_or_default()
    }

    #[test]
    fn numbers_round_half_to_even_as_a_refresh_does() {
        let doubles: ArrayRef = Arc::new(Float64Array::from(vec![
            Some(2.5),
            Some(-2.5),
            Some(3.5),
            Some(1.4),
            None,
        ]));
        let out = convert(doubles, DataType::Double, DataType::Int64);
        assert_eq!(
            out.as_primitive_opt::<arrow::datatypes::Int64Type>()
                .map(|a| a.iter().collect::<Vec<_>>()),
            Some(vec![Some(2), Some(-2), Some(4), Some(1), None])
        );
        let decimals: ArrayRef = Arc::new(
            Decimal128Array::from(vec![15_000, -25_000])
                .with_precision_and_scale(19, 4)
                .unwrap_or_else(|e| panic!("{e}")),
        );
        let out = convert(decimals, DataType::Decimal, DataType::Int64);
        assert_eq!(
            out.as_primitive_opt::<arrow::datatypes::Int64Type>()
                .map(|a| a.values().to_vec()),
            Some(vec![2, -2])
        );
        let ints: ArrayRef = Arc::new(Int64Array::from(vec![7]));
        let out = convert(ints, DataType::Int64, DataType::Decimal);
        assert_eq!(out.data_type(), &pbi_engine::arrow_type(&DataType::Decimal));
    }

    #[test]
    fn text_parses_as_en_us_and_values_format_as_text_from() {
        let texts: ArrayRef =
            Arc::new(StringArray::from(vec![Some(" 42 "), Some("1,234.5"), None]));
        let out = convert(texts, DataType::String, DataType::Double);
        assert_eq!(
            out.as_primitive_opt::<arrow::datatypes::Float64Type>()
                .map(|a| a.iter().collect::<Vec<_>>()),
            Some(vec![Some(42.0), Some(1234.5), None])
        );
        let dates: ArrayRef =
            Arc::new(StringArray::from(vec!["03/04/2024", "2024-03-15T10:30:00"]));
        let out = convert(dates, DataType::String, DataType::DateTime);
        assert_eq!(
            out.as_primitive_opt::<TimestampMicrosecondType>()
                .map(|a| a.values().to_vec()),
            Some(vec![micros(2024, 3, 4, 0, 0), micros(2024, 3, 15, 10, 30)])
        );
        let flags: ArrayRef = Arc::new(BooleanArray::from(vec![true, false]));
        let out = convert(flags, DataType::Boolean, DataType::String);
        assert_eq!(
            out.as_string_opt::<i32>()
                .map(|a| a.iter().collect::<Vec<_>>()),
            Some(vec![Some("true"), Some("false")])
        );
    }

    #[test]
    fn whole_numbers_become_text_with_every_digit() {
        let keys: ArrayRef = Arc::new(Int64Array::from(vec![
            Some(1_234_567_890_123_456_789),
            Some(1_234_567_890_123_456_788),
            Some(-12_000),
            None,
        ]));
        let out = convert(keys, DataType::Int64, DataType::String);
        assert_eq!(
            out.as_string_opt::<i32>()
                .map(|a| a.iter().collect::<Vec<_>>()),
            Some(vec![
                Some("1234567890123456789"),
                Some("1234567890123456788"),
                Some("-12000"),
                None
            ])
        );
    }

    #[test]
    fn date_columns_convert_as_dates_and_date_times_as_date_times() {
        let dates: ArrayRef = Arc::new(TimestampMicrosecondArray::from(vec![
            Some(micros(2024, 3, 15, 0, 0)),
            None,
        ]));
        let out = convert(dates.clone(), DataType::DateTime, DataType::String);
        assert_eq!(
            out.as_string_opt::<i32>().map(|a| a.value(0).to_owned()),
            Some("3/15/2024".to_owned())
        );
        let times: ArrayRef = Arc::new(TimestampMicrosecondArray::from(vec![
            micros(2024, 3, 15, 0, 0),
            micros(2024, 3, 15, 22, 30),
        ]));
        let out = convert(times, DataType::DateTime, DataType::String);
        assert_eq!(
            out.as_string_opt::<i32>().map(|a| a.value(1).to_owned()),
            Some("3/15/2024 10:30:00 PM".to_owned())
        );
        // A refresh does not turn dates into numbers either.
        let err = convert_array(
            &dates,
            ("T", "C"),
            &DataType::DateTime,
            &DataType::Int64,
            false,
        )
        .err()
        .map(|e| e.to_string());
        assert_eq!(
            err.as_deref(),
            Some("Cannot convert value '3/15/2024' of type Date to type Number.")
        );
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
        assert!(matches!(
            convert_array(
                &array,
                ("T", "C"),
                &DataType::String,
                &DataType::Binary,
                false
            )
            .err()
            .as_deref(),
            Some(ConversionError::Data { .. })
        ));
    }

    /// The column's array after each step, as `convert_columns` sees it:
    /// `cached` first, `record` after every step.
    #[test]
    fn undo_and_redo_restore_the_exact_arrays_of_consecutive_conversions() {
        let id = ObjectId(7);
        let original: ArrayRef = Arc::new(Float64Array::from(vec![1.4, 2.6]));
        let rounded: ArrayRef = Arc::new(Int64Array::from(vec![1, 3]));
        let again: ArrayRef = Arc::new(Float64Array::from(vec![1.0, 3.0]));
        let mut conversions = Conversions::default();
        let mut current = original.clone();
        let step = |conversions: &mut Conversions,
                    current: &mut ArrayRef,
                    step: Step,
                    (from, to): (u64, u64),
                    fresh: &ArrayRef| {
            let states = States { from, to };
            let next = conversions
                .cached(id, current, &DataType::Double, step, states)
                .unwrap_or_else(|| fresh.clone());
            conversions.record(id, current, &next, states);
            *current = next;
        };
        let lossy: ArrayRef = Arc::new(Float64Array::from(vec![0.0, 0.0]));
        step(&mut conversions, &mut current, Step::Do, (0, 1), &rounded);
        step(&mut conversions, &mut current, Step::Do, (1, 2), &again);
        step(&mut conversions, &mut current, Step::Undo, (2, 1), &lossy);
        assert!(same_array(&current, &rounded));
        step(&mut conversions, &mut current, Step::Undo, (1, 0), &lossy);
        assert!(same_array(&current, &original));
        step(&mut conversions, &mut current, Step::Redo, (0, 1), &lossy);
        assert!(same_array(&current, &rounded));
        step(&mut conversions, &mut current, Step::Redo, (1, 2), &lossy);
        assert!(same_array(&current, &again));
        step(&mut conversions, &mut current, Step::Undo, (2, 1), &lossy);
        step(&mut conversions, &mut current, Step::Undo, (1, 0), &lossy);
        assert!(same_array(&current, &original));
        // A new edit from the same state is fresh, not the old result.
        assert!(
            conversions
                .cached(
                    id,
                    &original,
                    &DataType::Int64,
                    Step::Do,
                    States { from: 0, to: 3 }
                )
                .is_none()
        );
        // Unreachable states and replaced data release their arrays.
        conversions.retain_states(&HashSet::from([0, 1]));
        assert_eq!(conversions.states(), HashSet::from([0, 1]));
        assert!(!conversions.holds_any(&HashSet::from([2])));
        conversions.retain_states(&HashSet::new());
        assert!(conversions.is_empty());
    }
}
