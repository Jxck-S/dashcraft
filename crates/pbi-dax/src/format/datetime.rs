//! Custom date/time format strings (VB / OLE Automation dialect, letters
//! case-insensitive) with culture-aware separators and calendar names.

use chrono::{Datelike, NaiveDateTime, Timelike};
use pbi_engine::Value;
use pbi_engine::value::MICROS_PER_DAY;
use pbi_locale::{Culture, DateOrder};

use super::number::{bare_chars, split_sections};

/// `true` if the format has date/time placeholders (`d m y h n s q w c t`).
#[must_use]
pub fn is_date_format(fmt: &str) -> bool {
    bare_chars(fmt).any(|c| {
        matches!(
            c.to_ascii_lowercase(),
            'd' | 'm' | 'y' | 'h' | 'n' | 's' | 'q' | 'w' | 'c' | 't'
        )
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AmPm {
    /// `AM/PM`, `AMPM`.
    Upper,
    /// `am/pm`.
    Lower,
    /// `A/P`.
    UpperShort,
    /// `a/p`.
    LowerShort,
    /// `.NET` `tt` (uses `culture.date.am`/`pm`).
    CultureFull,
    /// `.NET` `t` (first char of `culture.date.am`/`pm`).
    CultureShort,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Tok {
    /// `d` … `dddddd`.
    Day(usize),
    WeekDay,
    WeekOfYear,
    /// `m`/`mm`: month or minute, resolved after parsing.
    MonthOrMinute(usize),
    Month(usize),
    Minute(usize),
    Quarter,
    DayOfYear,
    Year2,
    Year4,
    Hour(usize),
    Second(usize),
    Fraction(usize),
    AmPm(AmPm),
    /// `c`.
    General,
    /// `ttttt`.
    LongTime,
    /// Date separator `/` or localized equivalent.
    DateSep,
    /// Time separator `:` or localized equivalent.
    TimeSep,
    Lit(String),
}

fn starts_with_ci(chars: &[char], at: usize, pattern: &str) -> bool {
    pattern.chars().enumerate().all(|(k, p)| {
        chars
            .get(at + k)
            .is_some_and(|c| c.eq_ignore_ascii_case(&p))
    })
}

fn tokenize(section: &str) -> Vec<Tok> {
    let chars: Vec<char> = section.chars().collect();
    let mut toks = Vec::new();
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        let lower = c.to_ascii_lowercase();
        let run = chars.get(i..).map_or(1, |r| {
            r.iter().take_while(|x| x.eq_ignore_ascii_case(&c)).count()
        });
        let mut consumed = run;
        let tok = match lower {
            'd' => Tok::Day(run.min(6)),
            'w' if run == 1 => Tok::WeekDay,
            'w' => Tok::WeekOfYear,
            'm' if run <= 2 => Tok::MonthOrMinute(run),
            'm' => Tok::Month(run.min(4)),
            'n' => Tok::Minute(run.min(2)),
            'q' => {
                consumed = 1;
                Tok::Quarter
            }
            'y' if run == 1 => Tok::DayOfYear,
            'y' if run == 2 => Tok::Year2,
            'y' => Tok::Year4,
            'h' => Tok::Hour(run.min(2)),
            's' => Tok::Second(run.min(2)),
            'f' => Tok::Fraction(run.min(7)),
            'c' => {
                consumed = 1;
                Tok::General
            }
            't' if run >= 5 => {
                consumed = 5;
                Tok::LongTime
            }
            't' if run == 1 => Tok::AmPm(AmPm::CultureShort),
            't' => Tok::AmPm(AmPm::CultureFull),
            'a' if starts_with_ci(&chars, i, "am/pm") => {
                consumed = 5;
                Tok::AmPm(if c == 'A' { AmPm::Upper } else { AmPm::Lower })
            }
            'a' if starts_with_ci(&chars, i, "a/p") => {
                consumed = 3;
                Tok::AmPm(if c == 'A' {
                    AmPm::UpperShort
                } else {
                    AmPm::LowerShort
                })
            }
            'a' if starts_with_ci(&chars, i, "ampm") => {
                consumed = 4;
                Tok::AmPm(AmPm::Upper)
            }
            '\\' => {
                consumed = 2;
                Tok::Lit(chars.get(i + 1).map(char::to_string).unwrap_or_default())
            }
            '"' | '\'' => {
                let quote = c;
                let lit: String = chars
                    .get(i + 1..)
                    .map(|r| r.iter().take_while(|&&x| x != quote).collect())
                    .unwrap_or_default();
                consumed = lit.chars().count() + 2;
                Tok::Lit(lit)
            }
            '/' => {
                consumed = 1;
                Tok::DateSep
            }
            ':' => {
                consumed = 1;
                Tok::TimeSep
            }
            _ => {
                consumed = 1;
                Tok::Lit(c.to_string())
            }
        };
        toks.push(tok);
        i += consumed.max(1);
    }
    resolve_minutes(&mut toks);
    toks
}

/// `m`/`mm` right after an hour or right before a second (ignoring literal
/// separators) is a minute; otherwise a month.
fn resolve_minutes(toks: &mut [Tok]) {
    let is_sep = |t: &Tok| matches!(t, Tok::Lit(_) | Tok::DateSep | Tok::TimeSep);
    for i in 0..toks.len() {
        let Some(Tok::MonthOrMinute(n)) = toks.get(i).cloned() else {
            continue;
        };
        let prev = toks
            .get(..i)
            .and_then(|p| p.iter().rev().find(|t| !is_sep(t)));
        let next = toks
            .get(i + 1..)
            .and_then(|r| r.iter().find(|t| !is_sep(t)));
        let minute = matches!(prev, Some(Tok::Hour(_))) || matches!(next, Some(Tok::Second(_)));
        if let Some(t) = toks.get_mut(i) {
            *t = if minute {
                Tok::Minute(n)
            } else {
                Tok::Month(n)
            };
        }
    }
}

fn naive(us: i64) -> Option<NaiveDateTime> {
    chrono::DateTime::from_timestamp_micros(us).map(|d| d.naive_utc())
}

/// Microseconds of 1899-12-30T00:00 (DAX serial date 0).
const SERIAL_ZERO_MICROS: i64 = -25_569 * MICROS_PER_DAY;

fn render(
    dt: &NaiveDateTime,
    us: i64,
    toks: &[Tok],
    culture: &Culture,
    localized_names: bool,
) -> String {
    let names = if localized_names || !culture.date.vb_english_custom_names {
        culture
    } else {
        Culture::en_us()
    };
    let twelve_hour = toks.iter().any(|t| matches!(t, Tok::AmPm(_)));
    let pm = dt.hour() >= 12;
    let first_day_pos = toks.iter().position(|t| matches!(t, Tok::Day(1 | 2)));
    let first_month_pos = toks.iter().position(|t| matches!(t, Tok::Month(_)));
    let genitive_month = matches!((first_day_pos, first_month_pos), (Some(d), Some(m)) if d < m);

    let mut out = String::new();
    for t in toks {
        match t {
            Tok::Day(1) => out.push_str(&dt.day().to_string()),
            Tok::Day(2) => out.push_str(&format!("{:02}", dt.day())),
            Tok::Day(3) => out.push_str(names.day_abbr(dt.weekday().num_days_from_sunday())),
            Tok::Day(4) => out.push_str(names.day_name(dt.weekday().num_days_from_sunday())),
            Tok::Day(5) => out.push_str(&short_date(dt, culture)),
            Tok::Day(_) => out.push_str(&format_datetime_in(
                us,
                culture.date.long_date,
                culture,
                true,
            )),
            Tok::WeekDay => out.push_str(
                &(((dt.weekday().num_days_from_sunday() + 7 - u32::from(culture.date.first_day))
                    % 7)
                    + 1)
                .to_string(),
            ),
            Tok::WeekOfYear => out.push_str(&week_of_year(dt, culture.date.first_day).to_string()),
            Tok::Month(1) | Tok::MonthOrMinute(1) => out.push_str(&dt.month().to_string()),
            Tok::Month(2) | Tok::MonthOrMinute(_) => {
                out.push_str(&format!("{:02}", dt.month()));
            }
            Tok::Month(3) => out.push_str(names.month_abbr(dt.month())),
            Tok::Month(_) => out.push_str(names.month_name(dt.month(), genitive_month)),
            Tok::Minute(1) => out.push_str(&dt.minute().to_string()),
            Tok::Minute(_) => out.push_str(&format!("{:02}", dt.minute())),
            Tok::Quarter => out.push_str(&(dt.month0() / 3 + 1).to_string()),
            Tok::DayOfYear => out.push_str(&dt.ordinal().to_string()),
            Tok::Year2 => out.push_str(&format!("{:02}", dt.year().rem_euclid(100))),
            Tok::Year4 => out.push_str(&format!("{:04}", dt.year())),
            Tok::Hour(n) => {
                let h = if twelve_hour {
                    match dt.hour() % 12 {
                        0 => 12,
                        h => h,
                    }
                } else {
                    dt.hour()
                };
                if *n == 1 {
                    out.push_str(&h.to_string());
                } else {
                    out.push_str(&format!("{h:02}"));
                }
            }
            Tok::Second(1) => out.push_str(&dt.second().to_string()),
            Tok::Second(_) => out.push_str(&format!("{:02}", dt.second())),
            Tok::Fraction(n) => {
                let micros = format!("{:06}", dt.nanosecond() / 1_000);
                let digits: String = micros
                    .chars()
                    .chain(std::iter::repeat('0'))
                    .take(*n)
                    .collect();
                out.push_str(&digits);
            }
            Tok::AmPm(style) => match (style, pm) {
                (AmPm::Upper, false) => out.push_str("AM"),
                (AmPm::Upper, true) => out.push_str("PM"),
                (AmPm::Lower, false) => out.push_str("am"),
                (AmPm::Lower, true) => out.push_str("pm"),
                (AmPm::UpperShort, false) => out.push('A'),
                (AmPm::UpperShort, true) => out.push('P'),
                (AmPm::LowerShort, false) => out.push('a'),
                (AmPm::LowerShort, true) => out.push('p'),
                (AmPm::CultureFull, false) => out.push_str(culture.date.am),
                (AmPm::CultureFull, true) => out.push_str(culture.date.pm),
                (AmPm::CultureShort, false) => {
                    if let Some(c) = culture.date.am.chars().next() {
                        out.push(c);
                    }
                }
                (AmPm::CultureShort, true) => {
                    if let Some(c) = culture.date.pm.chars().next() {
                        out.push(c);
                    }
                }
            },
            Tok::General => {
                let time = us.rem_euclid(MICROS_PER_DAY) != 0;
                let date = us.div_euclid(MICROS_PER_DAY) != SERIAL_ZERO_MICROS / MICROS_PER_DAY;
                let mut parts = Vec::new();
                if date || !time {
                    parts.push(short_date(dt, culture));
                }
                if time {
                    parts.push(long_time(dt, culture));
                }
                out.push_str(&parts.join(" "));
            }
            Tok::LongTime => out.push_str(&long_time(dt, culture)),
            Tok::DateSep => out.push_str(culture.date.sep),
            Tok::TimeSep => out.push_str(culture.date.time_sep),
            Tok::Lit(s) => out.push_str(s),
        }
    }
    out
}

/// Week number with weeks starting on `first_day` (0 = Sunday) and Jan 1 in week 1.
fn week_of_year(dt: &NaiveDateTime, first_day: u8) -> u32 {
    let f = u32::from(first_day);
    let jan1_dow = (dt.weekday().num_days_from_sunday() + 7 - f) % 7;
    let jan1 = (jan1_dow + 7 - dt.ordinal0() % 7) % 7;
    (dt.ordinal0() + jan1) / 7 + 1
}

/// Zero-padded numeric short date matching `culture.date.order` (`ddddd`).
fn short_date(dt: &NaiveDateTime, culture: &Culture) -> String {
    let sep = culture.date.sep;
    match culture.date.order {
        DateOrder::Mdy => format!("{:02}{sep}{:02}{sep}{:04}", dt.month(), dt.day(), dt.year()),
        DateOrder::Dmy => format!("{:02}{sep}{:02}{sep}{:04}", dt.day(), dt.month(), dt.year()),
        DateOrder::Ymd => format!("{:04}{sep}{:02}{sep}{:02}", dt.year(), dt.month(), dt.day()),
    }
}

/// `ttttt`: 24-hour time with `culture.date.time_sep`.
fn long_time(dt: &NaiveDateTime, culture: &Culture) -> String {
    let sep = culture.date.time_sep;
    format!(
        "{:02}{sep}{:02}{sep}{:02}",
        dt.hour(),
        dt.minute(),
        dt.second()
    )
}

/// Formats a date/time (microseconds since 1970-01-01, no time zone) with a
/// custom date/time format in `en-US`. Only the first `;` section is used.
#[must_use]
pub fn format_datetime(us: i64, fmt: &str) -> String {
    format_datetime_in(us, fmt, Culture::en_us(), false)
}

/// Formats a date/time with a custom pattern in `culture`.
#[must_use]
pub fn format_datetime_in(us: i64, fmt: &str, culture: &Culture, localized_names: bool) -> String {
    let Some(dt) = naive(us) else {
        return Value::DateTime(us).to_string();
    };
    let section = split_sections(fmt).first().copied().unwrap_or_default();
    render(&dt, us, &tokenize(section), culture, localized_names)
}

/// `General Date` in `en-US`.
#[must_use]
pub fn general_date(us: i64) -> String {
    general_date_in(us, Culture::en_us())
}

/// `General Date` in `culture`: `short_date long_time`, omitting the time at
/// midnight and omitting the date on serial day 0 (1899-12-30).
#[must_use]
pub fn general_date_in(us: i64, culture: &Culture) -> String {
    let time = us.rem_euclid(MICROS_PER_DAY) != 0;
    let date = us.div_euclid(MICROS_PER_DAY) != SERIAL_ZERO_MICROS / MICROS_PER_DAY;
    match (date, time) {
        (true, false) => format_datetime_in(us, culture.date.short_date, culture, true),
        (false, _) => format_datetime_in(us, culture.date.long_time, culture, true),
        (true, true) => format!(
            "{} {}",
            format_datetime_in(us, culture.date.short_date, culture, true),
            format_datetime_in(us, culture.date.long_time, culture, true)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn us(y: i64, m: u32, d: u32, h: u32, n: u32, s: u32) -> i64 {
        Value::datetime(y, m, d, h, n, s)
            .and_then(|v| v.as_datetime_micros())
            .unwrap_or_default()
    }

    #[test]
    fn documented_examples() {
        // Thursday, June 25, 2020, 1:23:45 PM (DAX FORMAT docs, en-US).
        let t = us(2020, 6, 25, 13, 23, 45);
        let cases = [
            ("c", "06/25/2020 13:23:45"),
            ("d", "25"),
            ("dd", "25"),
            ("ddd", "Thu"),
            ("dddd", "Thursday"),
            ("ddddd", "06/25/2020"),
            ("dddddd", "Thursday, June 25, 2020"),
            ("w", "5"),
            ("ww", "26"),
            ("m", "6"),
            ("mm", "06"),
            ("mmm", "Jun"),
            ("mmmm", "June"),
            ("q", "2"),
            ("y", "177"),
            ("yy", "20"),
            ("yyyy", "2020"),
            ("\"Year\" yyyy", "Year 2020"),
            ("yyyy \\Qq", "2020 Q2"),
            ("dd/mm/yyyy", "25/06/2020"),
            ("mm/dd/yyyy", "06/25/2020"),
            ("h:nn:ss", "13:23:45"),
            ("h:nn:ss AMPM", "1:23:45 PM"),
            ("hh:nn:ss", "13:23:45"),
            ("hh:nn:ss AMPM", "01:23:45 PM"),
            ("ttttt", "13:23:45"),
            ("ttttt AMPM", "13:23:45 PM"),
            ("mm/dd/yyyy hh:nn:ss AMPM", "06/25/2020 01:23:45 PM"),
        ];
        for (fmt, expected) in cases {
            assert_eq!(format_datetime(t, fmt), expected, "{fmt}");
        }
    }

    #[test]
    fn dotnet_spellings_and_minutes() {
        let t = us(2026, 10, 21, 9, 5, 7);
        assert_eq!(format_datetime(t, "yyyy-mm-dd hh:nn"), "2026-10-21 09:05");
        assert_eq!(format_datetime(t, "yyyy-MM-dd HH:mm"), "2026-10-21 09:05");
        assert_eq!(format_datetime(t, "dd/MM/yyyy"), "21/10/2026");
        assert_eq!(format_datetime(t, "mm:ss"), "05:07");
        assert_eq!(format_datetime(t, "h:mm tt"), "9:05 AM");
        assert_eq!(format_datetime(t, "h:mm a/p"), "9:05 a");
        assert_eq!(format_datetime(t, "MMMM yyyy"), "October 2026");
        assert_eq!(format_datetime(t, "hh:nn:ss.fff"), "09:05:07.000");
        assert_eq!(format_datetime(us(2026, 1, 1, 0, 0, 0), "h AM/PM"), "12 AM");
        assert_eq!(
            format_datetime(us(2026, 1, 1, 12, 0, 0), "h am/pm"),
            "12 pm"
        );
    }

    #[test]
    fn general_date_variants() {
        assert_eq!(
            general_date(us(2008, 3, 12, 11, 7, 31)),
            "3/12/2008 11:07:31 AM"
        );
        assert_eq!(general_date(us(2008, 3, 12, 0, 0, 0)), "3/12/2008");
        assert_eq!(general_date(us(1899, 12, 30, 13, 0, 0)), "1:00:00 PM");
    }

    #[test]
    fn date_format_detection() {
        assert!(is_date_format("yyyy-mm-dd"));
        assert!(is_date_format("Short Date"));
        assert!(!is_date_format("0.0%"));
        assert!(!is_date_format("\\d\"ays\""));
    }
}
