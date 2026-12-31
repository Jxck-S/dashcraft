//! Arrow arrays to M cells.

use std::sync::Arc;

use arrow::array::{
    Array, ArrayRef, BinaryArray, BooleanArray, Date32Array, Date64Array, Decimal128Array,
    Decimal256Array, DurationMicrosecondArray, DurationMillisecondArray, DurationNanosecondArray,
    DurationSecondArray, FixedSizeBinaryArray, Float32Array, Float64Array, Int8Array, Int16Array,
    Int32Array, Int64Array, LargeBinaryArray, LargeStringArray, StringArray, StringViewArray,
    Time32MillisecondArray, Time32SecondArray, Time64MicrosecondArray, Time64NanosecondArray,
    TimestampMicrosecondArray, TimestampMillisecondArray, TimestampNanosecondArray,
    TimestampSecondArray, UInt8Array, UInt16Array, UInt32Array, UInt64Array,
};
use arrow::datatypes::{DataType as ArrowType, TimeUnit};
use arrow::util::display::{ArrayFormatter, FormatOptions};
use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, Utc};

use crate::value::{BinaryValue, Lazy, Value};

/// Whether unpacking `array` gives `cells` again.
pub(crate) fn unpacked_same(array: &ArrayRef, cells: &[Lazy]) -> bool {
    let mut out = Vec::new();
    append_cells(array, &mut out);
    out.len() == cells.len()
        && out.iter().zip(cells).all(|(a, b)| match (a, b) {
            (Lazy::Value(Value::Null), Lazy::Value(Value::Null)) => true,
            (Lazy::Value(Value::DateTime(a)), Lazy::Value(Value::DateTime(b))) => a == b,
            _ => false,
        })
}

fn epoch() -> NaiveDate {
    NaiveDate::from_ymd_opt(1970, 1, 1).unwrap_or(NaiveDate::MIN)
}

fn timestamp_from_unit(raw: i64, unit: TimeUnit) -> Option<DateTime<Utc>> {
    match unit {
        TimeUnit::Second => DateTime::from_timestamp(raw, 0),
        TimeUnit::Millisecond => DateTime::from_timestamp_millis(raw),
        TimeUnit::Microsecond => DateTime::from_timestamp_micros(raw),
        TimeUnit::Nanosecond => Some(DateTime::from_timestamp_nanos(raw)),
    }
}

fn time_from_nanos(nanos: i64) -> Option<NaiveTime> {
    if nanos < 0 {
        return None;
    }
    let secs = u32::try_from(nanos / 1_000_000_000).ok()?;
    let rem_nanos = u32::try_from(nanos % 1_000_000_000).ok()?;
    NaiveTime::from_num_seconds_from_midnight_opt(secs, rem_nanos)
}

/// Appends the M values of an Arrow array (null for a value that M cannot hold).
pub(crate) fn append_cells(array: &ArrayRef, out: &mut Vec<Lazy>) {
    out.reserve(array.len());
    if array.data_type() == &ArrowType::Null {
        out.extend((0..array.len()).map(|_| Lazy::Value(Value::Null)));
        return;
    }
    macro_rules! push_prim {
        ($arr:ty, |$v:ident| $conv:expr) => {{
            if let Some(a) = array.as_any().downcast_ref::<$arr>() {
                for i in 0..a.len() {
                    let cell = if a.is_null(i) {
                        Value::Null
                    } else {
                        let $v = a.value(i);
                        $conv
                    };
                    out.push(Lazy::Value(cell));
                }
                return;
            }
        }};
    }

    push_prim!(BooleanArray, |v| Value::Logical(v));
    push_prim!(Int8Array, |v| Value::Number(f64::from(v)));
    push_prim!(Int16Array, |v| Value::Number(f64::from(v)));
    push_prim!(Int32Array, |v| Value::Number(f64::from(v)));
    push_prim!(Int64Array, |v| Value::Number(v as f64));
    push_prim!(UInt8Array, |v| Value::Number(f64::from(v)));
    push_prim!(UInt16Array, |v| Value::Number(f64::from(v)));
    push_prim!(UInt32Array, |v| Value::Number(f64::from(v)));
    push_prim!(UInt64Array, |v| Value::Number(v as f64));
    push_prim!(Float32Array, |v| Value::Number(f64::from(v)));
    push_prim!(Float64Array, |v| Value::Number(v));
    push_prim!(StringArray, |v| Value::Text(Arc::from(v)));
    push_prim!(LargeStringArray, |v| Value::Text(Arc::from(v)));
    push_prim!(StringViewArray, |v| Value::Text(Arc::from(v)));
    push_prim!(BinaryArray, |v| Value::Binary(BinaryValue::from_bytes(
        v.to_vec()
    )));
    push_prim!(LargeBinaryArray, |v| Value::Binary(
        BinaryValue::from_bytes(v.to_vec())
    ));
    push_prim!(FixedSizeBinaryArray, |v| {
        Value::Binary(BinaryValue::from_bytes(v.to_vec()))
    });
    push_prim!(Date32Array, |v| {
        epoch()
            .checked_add_signed(TimeDelta::days(i64::from(v)))
            .map_or(Value::Null, Value::Date)
    });
    push_prim!(Date64Array, |v| {
        DateTime::from_timestamp_millis(v).map_or(Value::Null, |dt| Value::Date(dt.date_naive()))
    });
    push_prim!(Time32SecondArray, |v| {
        time_from_nanos(i64::from(v) * 1_000_000_000).map_or(Value::Null, Value::Time)
    });
    push_prim!(Time32MillisecondArray, |v| {
        time_from_nanos(i64::from(v) * 1_000_000).map_or(Value::Null, Value::Time)
    });
    push_prim!(Time64MicrosecondArray, |v| {
        v.checked_mul(1_000)
            .and_then(time_from_nanos)
            .map_or(Value::Null, Value::Time)
    });
    push_prim!(Time64NanosecondArray, |v| {
        time_from_nanos(v).map_or(Value::Null, Value::Time)
    });
    push_prim!(DurationSecondArray, |v| TimeDelta::try_seconds(v)
        .map_or(Value::Null, Value::Duration));
    push_prim!(DurationMillisecondArray, |v| {
        TimeDelta::try_milliseconds(v).map_or(Value::Null, Value::Duration)
    });
    push_prim!(DurationMicrosecondArray, |v| {
        Value::Duration(TimeDelta::microseconds(v))
    });
    push_prim!(DurationNanosecondArray, |v| {
        Value::Duration(TimeDelta::nanoseconds(v))
    });

    match array.data_type() {
        ArrowType::Decimal128(_, scale) => {
            if let Some(a) = array.as_any().downcast_ref::<Decimal128Array>() {
                let factor = 10f64.powi(i32::from(*scale));
                for i in 0..a.len() {
                    let cell = if a.is_null(i) {
                        Value::Null
                    } else {
                        Value::Number((a.value(i) as f64) / factor)
                    };
                    out.push(Lazy::Value(cell));
                }
                return;
            }
        }
        ArrowType::Decimal256(_, scale) => {
            if let Some(a) = array.as_any().downcast_ref::<Decimal256Array>() {
                let scale = *scale;
                for i in 0..a.len() {
                    let cell = if a.is_null(i) {
                        Value::Null
                    } else {
                        let s = a.value(i).to_string();
                        let val =
                            s.parse::<f64>().unwrap_or(f64::NAN) / 10f64.powi(i32::from(scale));
                        Value::Number(val)
                    };
                    out.push(Lazy::Value(cell));
                }
                return;
            }
        }
        ArrowType::Timestamp(unit, tz) => {
            let unit = *unit;
            let has_tz = tz.is_some();
            macro_rules! push_ts {
                ($arr:ty) => {{
                    if let Some(a) = array.as_any().downcast_ref::<$arr>() {
                        for i in 0..a.len() {
                            let cell = if a.is_null(i) {
                                Value::Null
                            } else if let Some(dt) = timestamp_from_unit(a.value(i), unit) {
                                if has_tz {
                                    Value::DateTimeZone(dt.fixed_offset())
                                } else {
                                    let naive: NaiveDateTime = dt.naive_utc();
                                    Value::DateTime(naive)
                                }
                            } else {
                                Value::Null
                            };
                            out.push(Lazy::Value(cell));
                        }
                        return;
                    }
                }};
            }
            push_ts!(TimestampSecondArray);
            push_ts!(TimestampMillisecondArray);
            push_ts!(TimestampMicrosecondArray);
            push_ts!(TimestampNanosecondArray);
        }
        _ => {}
    }

    if let Ok(formatter) = ArrayFormatter::try_new(
        array.as_ref(),
        &FormatOptions::default().with_display_error(true),
    ) {
        for i in 0..array.len() {
            let cell = if array.is_null(i) {
                Value::Null
            } else {
                Value::Text(Arc::from(formatter.value(i).to_string()))
            };
            out.push(Lazy::Value(cell));
        }
        return;
    }

    for _ in 0..array.len() {
        out.push(Lazy::Value(Value::Null));
    }
}
