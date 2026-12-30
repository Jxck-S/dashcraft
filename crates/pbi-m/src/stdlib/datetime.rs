//! Date/time intrinsics (`#date`, `#datetime`, `#datetimezone`, `#time`, `#duration`) and the
//! `Date.*`, `DateTime.*`, `DateTimeZone.*`, `Time.*` and `Duration.*` functions.

use chrono::{
    DateTime, Datelike, FixedOffset, Months, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta,
    TimeZone, Timelike,
};
use pbi_locale::Culture;

use super::Builder;
use super::args::{arg, culture_arg, int_arg, num_arg, option, req_num, text_arg};
use super::convert::{
    parse_date_in, parse_datetime_in, parse_datetimezone_in, parse_duration, parse_time_in,
    to_date_in, to_datetime_in, to_datetimezone_in, to_duration, to_time_in,
};
use crate::eval::interp::{Interp, convert_error};
use crate::merror::MError;
use crate::value::format::{value_to_text, value_to_text_in};
use crate::value::{RecordValue, Value};

pub(super) fn register(b: &mut Builder) {
    b.func("#date", &["year", "month", "day"], hash_date);
    b.func(
        "#datetime",
        &["year", "month", "day", "hour", "minute", "second"],
        hash_datetime,
    );
    b.func(
        "#datetimezone",
        &[
            "year",
            "month",
            "day",
            "hour",
            "minute",
            "second",
            "offsetHours",
            "offsetMinutes",
        ],
        hash_datetimezone,
    );
    b.func("#time", &["hour", "minute", "second"], hash_time);
    b.func(
        "#duration",
        &["days", "hours", "minutes", "seconds"],
        hash_duration,
    );

    b.func("DateTimeZone.UtcNow", &[], utc_now);
    b.func("DateTimeZone.FixedUtcNow", &[], utc_now);
    b.func("DateTimeZone.LocalNow", &[], local_now_zone);
    b.func("DateTimeZone.FixedLocalNow", &[], local_now_zone);
    b.func("DateTime.LocalNow", &[], local_now);
    b.func("DateTime.FixedLocalNow", &[], local_now);
    b.func("DateTimeZone.RemoveZone", &["dateTimeZone"], remove_zone);
    b.func(
        "DateTimeZone.SwitchZone",
        &["dateTimeZone", "timezoneHours", "?timezoneMinutes"],
        switch_zone,
    );
    b.func("DateTimeZone.ToUtc", &["dateTimeZone"], to_utc);
    b.func("DateTimeZone.ToLocal", &["dateTimeZone"], to_local);
    b.func("DateTimeZone.ZoneHours", &["dateTimeZone"], zone_hours);
    b.func("DateTimeZone.ZoneMinutes", &["dateTimeZone"], zone_minutes);
    b.func(
        "DateTime.AddZone",
        &["dateTime", "timezoneHours", "?timezoneMinutes"],
        add_zone,
    );
    b.func("Date.From", &["value", "?culture"], date_from);
    b.func("DateTime.From", &["value", "?culture"], datetime_from);
    b.func(
        "DateTimeZone.From",
        &["value", "?culture"],
        datetimezone_from,
    );
    b.func("Time.From", &["value", "?culture"], time_from);
    b.func("Duration.From", &["value"], duration_from);
    b.func("Date.FromText", &["text", "?options"], date_from_text);
    b.func(
        "DateTime.FromText",
        &["text", "?options"],
        datetime_from_text,
    );
    b.func(
        "DateTimeZone.FromText",
        &["text", "?options"],
        datetimezone_from_text,
    );
    b.func("Time.FromText", &["text", "?options"], time_from_text);
    b.func("Duration.FromText", &["text"], duration_from_text);
    b.func("DateTime.Date", &["dateTime"], datetime_date);
    b.func("DateTime.Time", &["dateTime"], datetime_time);
    b.func("Date.Year", &["dateTime"], year);
    b.func("Date.Month", &["dateTime"], month);
    b.func("Date.Day", &["dateTime"], day);
    b.func(
        "Date.DayOfWeek",
        &["dateTime", "?firstDayOfWeek"],
        day_of_week,
    );
    b.func("Date.DayOfYear", &["dateTime"], day_of_year);
    b.func("Date.DaysInMonth", &["dateTime"], days_in_month);
    b.func("Date.IsLeapYear", &["dateTime"], is_leap_year);
    b.func("Date.AddDays", &["dateTime", "numberOfDays"], add_days);
    b.func(
        "Date.AddMonths",
        &["dateTime", "numberOfMonths"],
        add_months,
    );
    b.func("Date.AddYears", &["dateTime", "numberOfYears"], add_years);
    b.func("Date.StartOfMonth", &["dateTime"], start_of_month);
    b.func("Date.EndOfMonth", &["dateTime"], end_of_month);
    b.func("Date.StartOfYear", &["dateTime"], start_of_year);
    b.func("Date.EndOfYear", &["dateTime"], end_of_year);
    b.func("Date.AddWeeks", &["dateTime", "numberOfWeeks"], add_weeks);
    b.func(
        "Date.AddQuarters",
        &["dateTime", "numberOfQuarters"],
        add_quarters,
    );
    b.func("Date.StartOfDay", &["dateTime"], start_of_day_fn);
    b.func("Date.EndOfDay", &["dateTime"], end_of_day_fn);
    b.func(
        "Date.StartOfWeek",
        &["dateTime", "?firstDayOfWeek"],
        start_of_week,
    );
    b.func(
        "Date.EndOfWeek",
        &["dateTime", "?firstDayOfWeek"],
        end_of_week,
    );
    b.func("Date.StartOfQuarter", &["dateTime"], start_of_quarter);
    b.func("Date.EndOfQuarter", &["dateTime"], end_of_quarter);
    b.func(
        "Date.WeekOfYear",
        &["dateTime", "?firstDayOfWeek"],
        week_of_year,
    );
    b.func(
        "Date.WeekOfMonth",
        &["dateTime", "?firstDayOfWeek"],
        week_of_month,
    );
    b.func("Date.QuarterOfYear", &["dateTime"], quarter_of_year);
    b.func("Date.MonthName", &["date", "?culture"], month_name);
    b.func(
        "Date.DayOfWeekName",
        &["date", "?culture"],
        day_of_week_name,
    );
    b.func("Date.ToRecord", &["date"], date_to_record);
    b.func("Time.ToRecord", &["time"], time_to_record);
    b.func("DateTime.ToRecord", &["dateTime"], datetime_to_record);
    b.func(
        "DateTimeZone.ToRecord",
        &["dateTimeZone"],
        datetimezone_to_record,
    );
    b.func("Time.StartOfHour", &["dateTime"], start_of_hour);
    b.func("Time.EndOfHour", &["dateTime"], end_of_hour);
    b.func("Time.Hour", &["dateTime"], hour);
    b.func("Time.Minute", &["dateTime"], minute);
    b.func("Time.Second", &["dateTime"], second);
    b.func("Duration.Days", &["duration"], duration_days);
    b.func("Duration.Hours", &["duration"], duration_hours);
    b.func("Duration.Minutes", &["duration"], duration_minutes);
    b.func("Duration.Seconds", &["duration"], duration_seconds);
    b.func("Duration.TotalDays", &["duration"], total_days);
    b.func("Duration.TotalHours", &["duration"], total_hours);
    b.func("Duration.TotalMinutes", &["duration"], total_minutes);
    b.func("Duration.TotalSeconds", &["duration"], total_seconds);
    b.func("Duration.ToRecord", &["duration"], duration_to_record);
    b.func(
        "DateTime.FromFileTime",
        &["fileTime"],
        datetime_from_file_time,
    );
    b.func(
        "DateTimeZone.FromFileTime",
        &["fileTime"],
        datetimezone_from_file_time,
    );
    b.func("Date.ToText", &["date", "?options", "?culture"], to_text);
    b.func(
        "DateTime.ToText",
        &["dateTime", "?options", "?culture"],
        to_text,
    );
    b.func(
        "DateTimeZone.ToText",
        &["dateTimeZone", "?options", "?culture"],
        to_text,
    );
    b.func("Time.ToText", &["time", "?options", "?culture"], to_text);
    b.func("Duration.ToText", &["duration", "?format"], to_text);
    b.consts(&[
        ("Day.Sunday", 0.0),
        ("Day.Monday", 1.0),
        ("Day.Tuesday", 2.0),
        ("Day.Wednesday", 3.0),
        ("Day.Thursday", 4.0),
        ("Day.Friday", 5.0),
        ("Day.Saturday", 6.0),
    ]);
}

fn invalid_date() -> MError {
    MError::expression("The Date operation failed because the values are out of range.")
}

fn int_part(args: &[Value], i: usize) -> Result<i64, MError> {
    int_arg(args, i)?.ok_or_else(|| convert_error(&Value::Null, "Number"))
}

fn small(n: i64) -> Result<u32, MError> {
    u32::try_from(n).map_err(|_| invalid_date())
}

fn make_date(args: &[Value]) -> Result<NaiveDate, MError> {
    let y = i32::try_from(int_part(args, 0)?).map_err(|_| invalid_date())?;
    NaiveDate::from_ymd_opt(y, small(int_part(args, 1)?)?, small(int_part(args, 2)?)?)
        .ok_or_else(invalid_date)
}

fn make_time(h: i64, m: i64, s: f64) -> Result<NaiveTime, MError> {
    if !(0.0..60.0).contains(&s) {
        return Err(invalid_date());
    }
    let whole = s.trunc();
    let nanos = ((s - whole) * 1e9).round().min(999_999_999.0) as u32;
    NaiveTime::from_hms_nano_opt(small(h)?, small(m)?, whole as u32, nanos).ok_or_else(invalid_date)
}

fn hash_date(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    Ok(Value::Date(make_date(args)?))
}

fn make_datetime(args: &[Value]) -> Result<NaiveDateTime, MError> {
    let t = make_time(int_part(args, 3)?, int_part(args, 4)?, req_num(args, 5)?)?;
    Ok(NaiveDateTime::new(make_date(args)?, t))
}

fn hash_datetime(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    Ok(Value::DateTime(make_datetime(args)?))
}

fn offset(hours: i64, minutes: i64) -> Result<FixedOffset, MError> {
    let secs = hours
        .checked_mul(3600)
        .and_then(|h| h.checked_add(minutes.checked_mul(60)?))
        .and_then(|s| i32::try_from(s).ok())
        .ok_or_else(invalid_date)?;
    FixedOffset::east_opt(secs).ok_or_else(invalid_date)
}

fn hash_datetimezone(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let dt = make_datetime(args)?;
    let off = offset(int_part(args, 6)?, int_part(args, 7)?)?;
    off.from_local_datetime(&dt)
        .single()
        .map(Value::DateTimeZone)
        .ok_or_else(invalid_date)
}

fn hash_time(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    Ok(Value::Time(make_time(
        int_part(args, 0)?,
        int_part(args, 1)?,
        req_num(args, 2)?,
    )?))
}

fn hash_duration(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let secs = req_num(args, 0)? * 86_400.0
        + req_num(args, 1)? * 3_600.0
        + req_num(args, 2)? * 60.0
        + req_num(args, 3)?;
    let micros = (secs * 1e6).round();
    if !micros.is_finite() || micros.abs() > 9.0e18 {
        return Err(MError::expression("The duration is out of range."));
    }
    Ok(Value::Duration(TimeDelta::microseconds(micros as i64)))
}

fn utc_now(it: &Interp, _: &[Value]) -> Result<Value, MError> {
    Ok(Value::DateTimeZone(it.now.fixed_offset()))
}

fn local_now_zone(it: &Interp, _: &[Value]) -> Result<Value, MError> {
    Ok(Value::DateTimeZone(it.now.with_timezone(&it.local_offset)))
}

fn local_now(it: &Interp, _: &[Value]) -> Result<Value, MError> {
    Ok(Value::DateTime(
        it.now.with_timezone(&it.local_offset).naive_local(),
    ))
}

fn dtz_arg(args: &[Value]) -> Result<Option<DateTime<FixedOffset>>, MError> {
    match arg(args, 0) {
        Value::Null => Ok(None),
        Value::DateTimeZone(d) => Ok(Some(*d)),
        other => Err(convert_error(other, "DateTimeZone")),
    }
}

fn remove_zone(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    Ok(dtz_arg(args)?.map_or(Value::Null, |d| Value::DateTime(d.naive_local())))
}

fn switch_zone(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let off = offset(int_part(args, 1)?, int_arg(args, 2)?.unwrap_or(0))?;
    Ok(dtz_arg(args)?.map_or(Value::Null, |d| Value::DateTimeZone(d.with_timezone(&off))))
}

fn to_utc(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    Ok(dtz_arg(args)?.map_or(Value::Null, |d| {
        Value::DateTimeZone(d.to_utc().fixed_offset())
    }))
}

fn to_local(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    Ok(dtz_arg(args)?.map_or(Value::Null, |d| {
        Value::DateTimeZone(d.with_timezone(&it.local_offset))
    }))
}

fn zone_hours(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    Ok(dtz_arg(args)?.map_or(Value::Null, |d| {
        Value::Number(f64::from(d.offset().local_minus_utc() / 3600))
    }))
}

fn zone_minutes(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    Ok(dtz_arg(args)?.map_or(Value::Null, |d| {
        Value::Number(f64::from((d.offset().local_minus_utc() % 3600) / 60))
    }))
}

fn add_zone(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let off = offset(int_part(args, 1)?, int_arg(args, 2)?.unwrap_or(0))?;
    match arg(args, 0) {
        Value::Null => Ok(Value::Null),
        Value::DateTime(dt) => off
            .from_local_datetime(dt)
            .single()
            .map(Value::DateTimeZone)
            .ok_or_else(invalid_date),
        other => Err(convert_error(other, "DateTime")),
    }
}

fn date_from(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    to_date_in(arg(args, 0), culture_arg(args, 1)?)
}

fn datetime_from(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    to_datetime_in(arg(args, 0), it.local_offset, culture_arg(args, 1)?)
}

fn datetimezone_from(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    to_datetimezone_in(arg(args, 0), it.local_offset, culture_arg(args, 1)?)
}

fn time_from(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    to_time_in(arg(args, 0), culture_arg(args, 1)?)
}

fn duration_from(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    to_duration(arg(args, 0))
}

fn from_text_with(
    args: &[Value],
    target: &str,
    parse: impl FnOnce(&str, &Culture) -> Option<Value>,
) -> Result<Value, MError> {
    let culture = culture_arg(args, 1)?;
    match text_arg(args, 0, target)? {
        None => Ok(Value::Null),
        Some(t) => parse(t, culture).ok_or_else(|| MError::Evaluation {
            reason: "DataFormat.Error".into(),
            message: format!("We couldn't parse the input provided as a {target} value."),
            detail: Some(Box::new(Value::text(t))),
            location: None,
            fields: None,
        }),
    }
}

fn date_from_text(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    from_text_with(args, "Date", |t, c| parse_date_in(t, c).map(Value::Date))
}

fn datetime_from_text(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    from_text_with(args, "DateTime", |t, c| {
        parse_datetime_in(t, c).map(Value::DateTime)
    })
}

fn datetimezone_from_text(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    from_text_with(args, "DateTimeZone", |t, c| {
        parse_datetimezone_in(t, it.local_offset, c).map(Value::DateTimeZone)
    })
}

fn time_from_text(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    from_text_with(args, "Time", |t, c| parse_time_in(t, c).map(Value::Time))
}

fn duration_from_text(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    from_text_with(args, "Duration", |t, _| {
        parse_duration(t).map(Value::Duration)
    })
}

type Parts = (Option<NaiveDate>, Option<NaiveTime>);

/// The date and time parts of a date/datetime/datetimezone/time argument.
fn parts(v: &Value) -> Result<Option<Parts>, MError> {
    Ok(Some(match v.plain() {
        Value::Null => return Ok(None),
        Value::Date(d) => (Some(*d), None),
        Value::DateTime(dt) => (Some(dt.date()), Some(dt.time())),
        Value::DateTimeZone(dt) => (Some(dt.date_naive()), Some(dt.time())),
        Value::Time(t) => (None, Some(*t)),
        other => return Err(convert_error(other, "Date")),
    }))
}

fn date_part(args: &[Value], f: impl FnOnce(NaiveDate) -> f64) -> Result<Value, MError> {
    match parts(arg(args, 0))? {
        None => Ok(Value::Null),
        Some((Some(d), _)) => Ok(Value::Number(f(d))),
        Some((None, _)) => Err(convert_error(arg(args, 0), "Date")),
    }
}

fn time_part(args: &[Value], f: impl FnOnce(NaiveTime) -> f64) -> Result<Value, MError> {
    match parts(arg(args, 0))? {
        None => Ok(Value::Null),
        Some((_, Some(t))) => Ok(Value::Number(f(t))),
        Some((_, None)) => Err(convert_error(arg(args, 0), "Time")),
    }
}

fn datetime_date(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    match parts(arg(args, 0))? {
        Some((Some(d), _)) => Ok(Value::Date(d)),
        Some((None, _)) => Err(convert_error(arg(args, 0), "DateTime")),
        None => Ok(Value::Null),
    }
}

fn datetime_time(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    match parts(arg(args, 0))? {
        Some((_, t)) => Ok(Value::Time(t.unwrap_or(NaiveTime::MIN))),
        None => Ok(Value::Null),
    }
}

fn year(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    date_part(args, |d| f64::from(d.year()))
}

fn month(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    date_part(args, |d| f64::from(d.month()))
}

fn day(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    date_part(args, |d| f64::from(d.day()))
}

fn day_of_week(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let first = first_day(args, 1)?;
    date_part(args, |d| f64::from(weekday_from(d, first)))
}

/// The day of the week of `d` counted from `first` (0 = Sunday).
fn weekday_from(d: NaiveDate, first: u32) -> u32 {
    (d.weekday().num_days_from_sunday() + 7 - first) % 7
}

/// An integral number that fits in 32 bits (Desktop's `Int32` arguments).
fn int32_arg(args: &[Value], i: usize) -> Result<Option<i64>, MError> {
    match num_arg(args, i)? {
        None => Ok(None),
        Some(n) if n.fract() == 0.0 && n >= f64::from(i32::MIN) && n <= f64::from(i32::MAX) => {
            Ok(Some(n as i64))
        }
        Some(_) => Err(MError::expression(
            "The number is out of range of a 32 bit integer value.",
        )),
    }
}

fn req_int32(args: &[Value], i: usize) -> Result<i64, MError> {
    int32_arg(args, i)?.ok_or_else(|| convert_error(&Value::Null, "Number"))
}

/// The optional `firstDayOfWeek` argument: `Day.Sunday` (0) to `Day.Saturday` (6).
fn first_day(args: &[Value], i: usize) -> Result<u32, MError> {
    match int32_arg(args, i)? {
        None => Ok(0),
        Some(n) => u32::try_from(n)
            .ok()
            .filter(|d| *d < 7)
            .ok_or_else(|| MError::expression("The Day value provided is invalid.")),
    }
}

fn no_date_component() -> MError {
    MError::expression("The Date value must contain the Date component.")
}

/// The date of a date/datetime/datetimezone; `None` for null, an error for anything else.
fn date_of(v: &Value) -> Result<Option<NaiveDate>, MError> {
    match parts(v) {
        Ok(None) => Ok(None),
        Ok(Some((Some(d), _))) => Ok(Some(d)),
        _ => Err(no_date_component()),
    }
}

fn date_number(args: &[Value], f: impl FnOnce(NaiveDate) -> u32) -> Result<Value, MError> {
    Ok(date_of(arg(args, 0))?.map_or(Value::Null, |d| Value::Number(f64::from(f(d)))))
}

fn week_of_year(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let first = first_day(args, 1)?;
    date_number(args, |d| {
        let jan1 = d.with_ordinal(1).unwrap_or(d);
        (d.ordinal0() + weekday_from(jan1, first)) / 7 + 1
    })
}

fn week_of_month(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let first = first_day(args, 1)?;
    date_number(args, |d| {
        let day1 = d.with_day(1).unwrap_or(d);
        (d.day0() + weekday_from(day1, first)) / 7 + 1
    })
}

fn quarter_of_year(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    date_number(args, |d| d.month0() / 3 + 1)
}

/// The date used for names: times count as Desktop's base date, 1899-12-30.
fn name_date(v: &Value) -> Result<Option<NaiveDate>, MError> {
    match v.plain() {
        Value::Time(_) => Ok(NaiveDate::from_ymd_opt(1899, 12, 30)),
        other => date_of(other),
    }
}

fn month_name(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let Some(d) = name_date(arg(args, 0))? else {
        return Ok(Value::Null);
    };
    let culture = culture_arg(args, 1)?;
    Ok(Value::text(culture.month_name(d.month(), false)))
}

fn day_of_week_name(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let Some(d) = name_date(arg(args, 0))? else {
        return Ok(Value::Null);
    };
    let culture = culture_arg(args, 1)?;
    Ok(Value::text(
        culture.day_name(d.weekday().num_days_from_sunday()),
    ))
}

fn num(n: impl Into<f64>) -> Value {
    Value::Number(n.into())
}

fn seconds_of(t: NaiveTime) -> f64 {
    f64::from(t.second()) + f64::from(t.nanosecond() % 1_000_000_000) / 1e9
}

fn date_fields(d: NaiveDate) -> [(&'static str, Value); 3] {
    [
        ("Year", num(d.year())),
        ("Month", num(d.month())),
        ("Day", num(d.day())),
    ]
}

fn time_fields(t: NaiveTime) -> [(&'static str, Value); 3] {
    [
        ("Hour", num(t.hour())),
        ("Minute", num(t.minute())),
        ("Second", num(seconds_of(t))),
    ]
}

fn record_of(fields: Vec<(&'static str, Value)>) -> Result<Value, MError> {
    Ok(Value::Record(RecordValue::from_pairs(fields)?))
}

fn date_to_record(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    match arg(args, 0).plain() {
        Value::Date(d) => record_of(date_fields(*d).to_vec()),
        other => Err(convert_error(other, "Date")),
    }
}

fn time_to_record(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    match arg(args, 0).plain() {
        Value::Time(t) => record_of(time_fields(*t).to_vec()),
        other => Err(convert_error(other, "Time")),
    }
}

fn datetime_to_record(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    match arg(args, 0).plain() {
        Value::DateTime(dt) => {
            let mut fields = date_fields(dt.date()).to_vec();
            fields.extend(time_fields(dt.time()));
            record_of(fields)
        }
        other => Err(convert_error(other, "DateTime")),
    }
}

fn datetimezone_to_record(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    match arg(args, 0).plain() {
        Value::DateTimeZone(dt) => {
            let mut fields = date_fields(dt.date_naive()).to_vec();
            fields.extend(time_fields(dt.time()));
            let offset = dt.offset().local_minus_utc() / 60;
            fields.push(("ZoneHours", num(offset / 60)));
            fields.push(("ZoneMinutes", num(offset % 60)));
            record_of(fields)
        }
        other => Err(convert_error(other, "DateTimeZone")),
    }
}

fn day_of_year(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    date_part(args, |d| f64::from(d.ordinal()))
}

fn month_length(d: NaiveDate) -> u32 {
    let first = NaiveDate::from_ymd_opt(d.year(), d.month(), 1).unwrap_or(d);
    first.checked_add_months(Months::new(1)).map_or(31, |next| {
        next.signed_duration_since(first).num_days() as u32
    })
}

fn days_in_month(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    date_part(args, |d| f64::from(month_length(d)))
}

fn is_leap_year(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    match parts(arg(args, 0))? {
        Some((Some(d), _)) => Ok(Value::Logical(d.leap_year())),
        Some(_) => Err(convert_error(arg(args, 0), "Date")),
        None => Ok(Value::Null),
    }
}

fn date_overflow() -> MError {
    MError::expression(
        "The Date operation failed because the resulting value falls outside the range of allowed values.",
    )
}

/// Applies a date transformation to a date/datetime/datetimezone, keeping its kind.
fn map_date(v: &Value, f: impl FnOnce(NaiveDate) -> Option<NaiveDate>) -> Result<Value, MError> {
    // Desktop's dates run from 0001-01-01 to 9999-12-31.
    let f = |d| f(d).filter(|r: &NaiveDate| (1..=9999).contains(&r.year()));
    Ok(match v.plain() {
        Value::Null => Value::Null,
        Value::Date(d) => Value::Date(f(*d).ok_or_else(date_overflow)?),
        Value::DateTime(dt) => Value::DateTime(NaiveDateTime::new(
            f(dt.date()).ok_or_else(date_overflow)?,
            dt.time(),
        )),
        Value::DateTimeZone(dt) => {
            let local =
                NaiveDateTime::new(f(dt.date_naive()).ok_or_else(date_overflow)?, dt.time());
            Value::DateTimeZone(
                dt.offset()
                    .from_local_datetime(&local)
                    .single()
                    .ok_or_else(date_overflow)?,
            )
        }
        Value::Time(_) => return Err(no_date_component()),
        other => return Err(convert_error(other, "Date")),
    })
}

/// Applies a time transformation to a time/datetime/datetimezone, keeping its kind; dates are
/// returned unchanged.
fn map_time(v: &Value, f: impl FnOnce(NaiveTime) -> Option<NaiveTime>) -> Result<Value, MError> {
    Ok(match v.plain() {
        Value::Null => Value::Null,
        Value::Date(d) => Value::Date(*d),
        Value::Time(t) => Value::Time(f(*t).ok_or_else(date_overflow)?),
        Value::DateTime(dt) => Value::DateTime(NaiveDateTime::new(
            dt.date(),
            f(dt.time()).ok_or_else(date_overflow)?,
        )),
        Value::DateTimeZone(dt) => {
            let local =
                NaiveDateTime::new(dt.date_naive(), f(dt.time()).ok_or_else(date_overflow)?);
            Value::DateTimeZone(
                dt.offset()
                    .from_local_datetime(&local)
                    .single()
                    .ok_or_else(date_overflow)?,
            )
        }
        other => return Err(convert_error(other, "Time")),
    })
}

fn add_days(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let n = req_int32(args, 1)?;
    map_date(arg(args, 0), |d| {
        d.checked_add_signed(TimeDelta::try_days(n)?)
    })
}

fn add_months_to(d: NaiveDate, n: i64) -> Option<NaiveDate> {
    let m = u32::try_from(n.unsigned_abs()).ok()?;
    if n >= 0 {
        d.checked_add_months(Months::new(m))
    } else {
        d.checked_sub_months(Months::new(m))
    }
}

fn add_months(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let n = req_int32(args, 1)?;
    map_date(arg(args, 0), |d| add_months_to(d, n))
}

fn add_years(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let n = req_int32(args, 1)?;
    map_date(arg(args, 0), |d| add_months_to(d, n.checked_mul(12)?))
}

fn add_weeks(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let n = req_int32(args, 1)?;
    map_date(arg(args, 0), |d| {
        d.checked_add_signed(TimeDelta::try_days(n.checked_mul(7)?)?)
    })
}

fn add_quarters(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let n = req_int32(args, 1)?;
    map_date(arg(args, 0), |d| add_months_to(d, n.checked_mul(3)?))
}

fn start_of_day_fn(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    map_date(arg(args, 0), Some).map(start_of_day)
}

fn end_of_day_fn(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    map_date(arg(args, 0), Some).map(end_of_day)
}

fn start_of_week(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let first = first_day(args, 1)?;
    map_date(arg(args, 0), |d| {
        d.checked_sub_signed(TimeDelta::try_days(i64::from(weekday_from(d, first)))?)
    })
    .map(start_of_day)
}

fn end_of_week(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let first = first_day(args, 1)?;
    map_date(arg(args, 0), |d| {
        d.checked_add_signed(TimeDelta::try_days(i64::from(6 - weekday_from(d, first)))?)
    })
    .map(end_of_day)
}

fn quarter_start(d: NaiveDate) -> Option<NaiveDate> {
    NaiveDate::from_ymd_opt(d.year(), d.month0() / 3 * 3 + 1, 1)
}

fn start_of_quarter(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    map_date(arg(args, 0), quarter_start).map(start_of_day)
}

fn end_of_quarter(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    map_date(arg(args, 0), |d| {
        let last_month = NaiveDate::from_ymd_opt(d.year(), d.month0() / 3 * 3 + 3, 1)?;
        last_month.with_day(month_length(last_month))
    })
    .map(end_of_day)
}

/// The last instant of a day or an hour, in Desktop's 100-nanosecond ticks.
const LAST_TICK: u32 = 999_999_900;

fn start_of_hour(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    map_time(arg(args, 0), |t| NaiveTime::from_hms_opt(t.hour(), 0, 0))
}

fn end_of_hour(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    map_time(arg(args, 0), |t| {
        NaiveTime::from_hms_nano_opt(t.hour(), 59, 59, LAST_TICK)
    })
}

fn start_of_day(v: Value) -> Value {
    match v {
        Value::DateTime(dt) => Value::DateTime(NaiveDateTime::new(dt.date(), NaiveTime::MIN)),
        Value::DateTimeZone(dt) => dt
            .offset()
            .from_local_datetime(&NaiveDateTime::new(dt.date_naive(), NaiveTime::MIN))
            .single()
            .map_or(Value::DateTimeZone(dt), Value::DateTimeZone),
        other => other,
    }
}

fn end_of_day(v: Value) -> Value {
    let end = NaiveTime::from_hms_nano_opt(23, 59, 59, LAST_TICK).unwrap_or(NaiveTime::MIN);
    match v {
        Value::DateTime(dt) => Value::DateTime(NaiveDateTime::new(dt.date(), end)),
        Value::DateTimeZone(dt) => dt
            .offset()
            .from_local_datetime(&NaiveDateTime::new(dt.date_naive(), end))
            .single()
            .map_or(Value::DateTimeZone(dt), Value::DateTimeZone),
        other => other,
    }
}

fn start_of_month(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    map_date(arg(args, 0), |d| {
        NaiveDate::from_ymd_opt(d.year(), d.month(), 1)
    })
    .map(start_of_day)
}

fn end_of_month(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    map_date(arg(args, 0), |d| {
        NaiveDate::from_ymd_opt(d.year(), d.month(), month_length(d))
    })
    .map(end_of_day)
}

fn start_of_year(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    map_date(arg(args, 0), |d| NaiveDate::from_ymd_opt(d.year(), 1, 1)).map(start_of_day)
}

fn end_of_year(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    map_date(arg(args, 0), |d| NaiveDate::from_ymd_opt(d.year(), 12, 31)).map(end_of_day)
}

fn hour(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    time_part(args, |t| f64::from(t.hour()))
}

fn minute(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    time_part(args, |t| f64::from(t.minute()))
}

fn second(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    time_part(args, seconds_of)
}

fn duration_arg(args: &[Value]) -> Result<Option<TimeDelta>, MError> {
    match arg(args, 0) {
        Value::Null => Ok(None),
        Value::Duration(d) => Ok(Some(*d)),
        other => Err(convert_error(other, "Duration")),
    }
}

fn duration_part(args: &[Value], f: impl FnOnce(TimeDelta) -> f64) -> Result<Value, MError> {
    Ok(duration_arg(args)?.map_or(Value::Null, |d| Value::Number(f(d))))
}

fn micros(d: TimeDelta) -> f64 {
    d.num_microseconds()
        .map_or(d.num_milliseconds() as f64 * 1e3, |m| m as f64)
}

fn duration_days(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    duration_part(args, |d| d.num_days() as f64)
}

fn duration_hours(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    duration_part(args, |d| (d.num_hours() % 24) as f64)
}

fn duration_minutes(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    duration_part(args, |d| (d.num_minutes() % 60) as f64)
}

fn duration_seconds(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    duration_part(args, |d| (micros(d) / 1e6) % 60.0)
}

fn total_days(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    duration_part(args, |d| micros(d) / 86_400e6)
}

fn total_hours(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    duration_part(args, |d| micros(d) / 3_600e6)
}

fn total_minutes(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    duration_part(args, |d| micros(d) / 60e6)
}

fn total_seconds(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    duration_part(args, |d| micros(d) / 1e6)
}

fn duration_to_record(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let d = duration_arg(args)?.ok_or_else(|| convert_error(&Value::Null, "Duration"))?;
    record_of(vec![
        ("Days", num(d.num_days() as f64)),
        ("Hours", num((d.num_hours() % 24) as f64)),
        ("Minutes", num((d.num_minutes() % 60) as f64)),
        ("Seconds", num((micros(d) / 1e6) % 60.0)),
    ])
}

/// The instant of a Windows file time (100-nanosecond ticks since 1601-01-01 UTC) in the local
/// time zone; `null` stays `null`. `target` names the type in the out-of-range error.
fn file_time(
    it: &Interp,
    args: &[Value],
    target: &str,
) -> Result<Option<DateTime<FixedOffset>>, MError> {
    // Ticks of 10000-01-01 UTC, the first file time .NET rejects (exact as a double).
    const END_TICKS: f64 = 2_650_467_744_000_000_000.0;
    let Some(n) = num_arg(args, 0)? else {
        return Ok(None);
    };
    if n.fract() != 0.0 || !(-9.223_372_036_854_776e18..9.223_372_036_854_776e18).contains(&n) {
        return Err(MError::expression(
            "The number is out of range of a 64 bit integer value.",
        ));
    }
    let out_of_range = || MError::data_format(format!("We couldn't convert to {target}."));
    if !(0.0..END_TICKS).contains(&n) {
        return Err(out_of_range());
    }
    let ticks = n as i64;
    let utc = NaiveDate::from_ymd_opt(1601, 1, 1)
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .and_then(|epoch| epoch.checked_add_signed(TimeDelta::microseconds(ticks / 10)))
        .and_then(|t| t.checked_add_signed(TimeDelta::nanoseconds((ticks % 10) * 100)))
        .ok_or_else(out_of_range)?;
    let local = it.local_offset.from_utc_datetime(&utc);
    if local.naive_local().year() > 9999 {
        return Err(out_of_range());
    }
    Ok(Some(local))
}

fn datetime_from_file_time(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    Ok(file_time(it, args, "DateTime")?.map_or(Value::Null, |t| Value::DateTime(t.naive_local())))
}

fn datetimezone_from_file_time(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    Ok(file_time(it, args, "DateTimeZone")?.map_or(Value::Null, Value::DateTimeZone))
}

fn has_preceding_day_number(chars: &[char], before: usize) -> bool {
    let mut i = 0;
    while i < before {
        let c = chars[i];
        if c == '\'' || c == '"' {
            i += 1;
            while i < before && chars[i] != c {
                i += 1;
            }
            i += 1;
            continue;
        }
        if c == '\\' {
            i += 2;
            continue;
        }
        let mut n = 1;
        while i + n < chars.len() && chars[i + n] == c {
            n += 1;
        }
        if c == 'd' && n <= 2 {
            return true;
        }
        i += n;
    }
    false
}

#[cfg(test)]
pub(crate) fn format_datetime(
    date: Option<NaiveDate>,
    time: Option<NaiveTime>,
    offset: Option<FixedOffset>,
    fmt: &str,
) -> String {
    format_datetime_in(date, time, offset, fmt, Culture::en_us())
}

/// Formats date/time parts with a .NET-style format string in `culture`.
pub(crate) fn format_datetime_in(
    date: Option<NaiveDate>,
    time: Option<NaiveTime>,
    offset: Option<FixedOffset>,
    fmt: &str,
    culture: &Culture,
) -> String {
    let composite;
    let expanded = match fmt {
        "d" => culture.date.short_date,
        "D" => culture.date.long_date,
        "t" => culture.date.short_time,
        "T" => culture.date.long_time,
        "g" => {
            composite = format!("{} {}", culture.date.short_date, culture.date.short_time);
            &composite
        }
        "G" => {
            composite = format!("{} {}", culture.date.short_date, culture.date.long_time);
            &composite
        }
        "m" | "M" => culture.date.month_day,
        "y" | "Y" => culture.date.year_month,
        "s" => "yyyy-MM-ddTHH:mm:ss",
        "o" | "O" => "yyyy-MM-ddTHH:mm:ss.fffffffzzz",
        "u" => "yyyy-MM-dd HH:mm:ssZ",
        other => other,
    };
    let d = date.unwrap_or(NaiveDate::MIN);
    let t = time.unwrap_or(NaiveTime::MIN);
    let chars: Vec<char> = expanded.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let mut n = 1;
        while i + n < chars.len() && chars[i + n] == c {
            n += 1;
        }
        match c {
            'y' => {
                if n <= 2 {
                    out.push_str(&format!("{:0n$}", d.year().rem_euclid(100)));
                } else {
                    out.push_str(&format!("{:0n$}", d.year()));
                }
            }
            'M' => match n {
                1 => out.push_str(&d.month().to_string()),
                2 => out.push_str(&format!("{:02}", d.month())),
                3 => out.push_str(culture.month_abbr(d.month())),
                _ => {
                    let genitive = has_preceding_day_number(&chars, i);
                    out.push_str(culture.month_name(d.month(), genitive));
                }
            },
            'd' => match n {
                1 => out.push_str(&d.day().to_string()),
                2 => out.push_str(&format!("{:02}", d.day())),
                3 => out.push_str(culture.day_abbr(d.weekday().num_days_from_sunday())),
                _ => out.push_str(culture.day_name(d.weekday().num_days_from_sunday())),
            },
            'H' => out.push_str(&format!("{:0w$}", t.hour(), w = n.min(2))),
            'h' => out.push_str(&format!("{:0w$}", t.hour12().1, w = n.min(2))),
            'm' => out.push_str(&format!("{:0w$}", t.minute(), w = n.min(2))),
            's' => out.push_str(&format!("{:0w$}", t.second(), w = n.min(2))),
            'f' | 'F' => {
                let frac = format!("{:09}", t.nanosecond() % 1_000_000_000);
                let mut digits = frac[..n.min(9)].to_owned();
                if c == 'F' {
                    while digits.ends_with('0') {
                        digits.pop();
                    }
                }
                out.push_str(&digits);
            }
            't' => {
                let ampm = if t.hour12().0 {
                    culture.date.pm
                } else {
                    culture.date.am
                };
                if n == 1 {
                    if let Some(ch) = ampm.chars().next() {
                        out.push(ch);
                    }
                } else {
                    out.push_str(ampm);
                }
            }
            'z' => {
                let off = offset.map_or(0, |o| o.local_minus_utc());
                let sign = if off < 0 { '-' } else { '+' };
                let (h, m) = (off.abs() / 3600, (off.abs() % 3600) / 60);
                out.push_str(&match n {
                    1 => format!("{sign}{h}"),
                    2 => format!("{sign}{h:02}"),
                    _ => format!("{sign}{h:02}:{m:02}"),
                });
            }
            '/' => {
                for _ in 0..n {
                    out.push_str(culture.date.sep);
                }
            }
            ':' => {
                for _ in 0..n {
                    out.push_str(culture.date.time_sep);
                }
            }
            '\'' | '"' => {
                let mut j = i + 1;
                while j < chars.len() && chars[j] != c {
                    out.push(chars[j]);
                    j += 1;
                }
                i = j + 1;
                continue;
            }
            '\\' => {
                if let Some(next) = chars.get(i + 1) {
                    out.push(*next);
                }
                i += 2;
                continue;
            }
            other => {
                for _ in 0..n {
                    out.push(other);
                }
            }
        }
        i += n;
    }
    out
}

fn to_text(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    let v = arg(args, 0);
    if v.is_null() {
        return Ok(Value::Null);
    }
    let mut rec_culture = None;
    let fmt = match arg(args, 1) {
        Value::Null => None,
        Value::Text(t) => Some(t.to_string()),
        Value::Record(r) => {
            rec_culture =
                option(it, Some(r), "Culture")?.and_then(|c| c.as_text().map(str::to_owned));
            option(it, Some(r), "Format")?.and_then(|f| f.as_text().map(str::to_owned))
        }
        other => return Err(convert_error(other, "Text")),
    };
    let culture = match text_arg(args, 2, "")? {
        Some(tag) => Culture::get(tag),
        None => rec_culture
            .as_deref()
            .map(Culture::get)
            .unwrap_or_else(Culture::en_us),
    };
    let Some(fmt) = fmt else {
        return Ok(value_to_text_in(v, culture).map_or(Value::Null, Value::text));
    };
    if let Value::Duration(_) = v.plain() {
        return Ok(value_to_text(v).map_or(Value::Null, Value::text));
    }
    let offset = match v.plain() {
        Value::DateTimeZone(d) => Some(*d.offset()),
        _ => None,
    };
    let (date, time) = parts(v)?.unwrap_or((None, None));
    Ok(Value::text(format_datetime_in(
        date, time, offset, &fmt, culture,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_dates_like_dotnet() {
        let d = NaiveDate::from_ymd_opt(2024, 3, 5);
        let t = NaiveTime::from_hms_opt(14, 7, 9);
        assert_eq!(
            format_datetime(d, t, None, "yyyy-MM-dd HH:mm:ss"),
            "2024-03-05 14:07:09"
        );
        assert_eq!(format_datetime(d, t, None, "d"), "3/5/2024");
        assert_eq!(format_datetime(d, t, None, "dddd, MMM d"), "Tuesday, Mar 5");
        assert_eq!(format_datetime(d, t, None, "h:mm tt"), "2:07 PM");
        assert_eq!(format_datetime(d, t, None, "'Q'yy"), "Q24");
    }
}
