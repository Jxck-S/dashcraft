//! Linear and time scales with Power BI-like "nice" ticks.
//!
//! - [`nice_step`]: tick step `1`, `2`, `5` × 10ⁿ for a target tick count
//!   (d3-style error thresholds).
//! - [`ticks`]: the multiples of the step inside the domain.
//! - [`axis_ticks`]: the ticks an axis shows: never more than its
//!   [`tick_count`], so the step grows until they fit.
//! - [`value_domain`]: data extent with zero included (bar/column/area
//!   charts start at 0).
//! - [`nice_domain`]: that extent rounded outwards to the step for the
//!   axis's tick count (`roundRange`), which can be finer than the step of
//!   the ticks shown: 0–4,124 on a short axis ends at 6,000 with ticks at 0
//!   and 5,000.
//! - [`time_ticks`]: day/week/month/quarter/year ticks for a continuous
//!   date axis (OLE serial days).
//!
//! Every function tolerates NaN/∞ and empty or degenerate domains.

/// Largest number of ticks generated (untrusted-input guard).
pub const MAX_TICKS: usize = 200;

/// Maps a numeric domain to a pixel range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinearScale {
    pub d0: f64,
    pub d1: f64,
    pub r0: f64,
    pub r1: f64,
}

impl LinearScale {
    /// A scale from `domain` to `range`. A degenerate or non-finite domain
    /// becomes `[d0, d0 + 1]`.
    pub fn new(domain: (f64, f64), range: (f64, f64)) -> Self {
        let (mut d0, mut d1) = domain;
        if !d0.is_finite() {
            d0 = 0.0;
        }
        if !d1.is_finite() || (d1 - d0).abs() < f64::EPSILON * d0.abs().max(1.0) {
            d1 = d0 + 1.0;
        }
        let r0 = if range.0.is_finite() { range.0 } else { 0.0 };
        let r1 = if range.1.is_finite() { range.1 } else { r0 };
        Self { d0, d1, r0, r1 }
    }

    /// Pixel position of `v` (not clamped; non-finite input maps to `r0`).
    pub fn map(&self, v: f64) -> f64 {
        if !v.is_finite() {
            return self.r0;
        }
        let t = (v - self.d0) / (self.d1 - self.d0);
        self.r0 + t * (self.r1 - self.r0)
    }

    /// Pixel position of `v`, clamped to the range.
    pub fn map_clamped(&self, v: f64) -> f64 {
        let lo = self.r0.min(self.r1);
        let hi = self.r0.max(self.r1);
        self.map(v).clamp(lo, hi)
    }
}

/// A "nice" step (`1`, `2`, `5` × 10ⁿ) splitting `span` into about
/// `count` intervals. `0` for an empty or invalid span.
pub fn nice_step(span: f64, count: usize) -> f64 {
    let span = span.abs();
    if !span.is_finite() || span <= 0.0 {
        return 0.0;
    }
    let count = count.max(1) as f64;
    let raw = span / count;
    let mut step = 10f64.powf(raw.log10().floor());
    if !step.is_finite() || step <= 0.0 {
        return 0.0;
    }
    let rest = raw / step;
    if rest >= 50f64.sqrt() {
        step *= 10.0;
    } else if rest >= 10f64.sqrt() {
        step *= 5.0;
    } else if rest >= 2f64.sqrt() {
        step *= 2.0;
    }
    step
}

/// Multiples of [`nice_step`] inside `[min(d0, d1), max(d0, d1)]`
/// (ascending, at most [`MAX_TICKS`]).
pub fn ticks(d0: f64, d1: f64, count: usize) -> Vec<f64> {
    if !d0.is_finite() || !d1.is_finite() {
        return Vec::new();
    }
    let (lo, hi) = (d0.min(d1), d0.max(d1));
    if hi - lo <= 0.0 {
        return vec![lo];
    }
    let step = nice_step(hi - lo, count);
    ticks_with_step(lo, hi, step)
}

/// Multiples of `step` inside `[lo, hi]`.
pub fn ticks_with_step(lo: f64, hi: f64, step: f64) -> Vec<f64> {
    if !(step.is_finite() && step > 0.0 && lo.is_finite() && hi.is_finite()) {
        return Vec::new();
    }
    let eps = step * 1e-9;
    let first = (lo / step - 1e-9).ceil();
    let last = (hi / step + 1e-9).floor();
    if !first.is_finite() || !last.is_finite() || last < first {
        return Vec::new();
    }
    let n = ((last - first).min(MAX_TICKS as f64) as usize + 1).min(MAX_TICKS);
    // Snap float noise (0.6000000000000001 → 0.6) to the step's decimals.
    let decimals = (0..=12)
        .find(|d| {
            let scaled = step * 10f64.powi(*d);
            (scaled - scaled.round()).abs() < 1e-6 * scaled.abs().max(1.0)
        })
        .unwrap_or(12);
    let factor = 10f64.powi(decimals);
    (0..n)
        .map(|i| {
            let v = (first + i as f64) * step;
            let snapped = (v * factor).round() / factor;
            if snapped.abs() < eps || !snapped.is_finite() {
                if snapped.is_finite() { 0.0 } else { v }
            } else {
                snapped
            }
        })
        .filter(|v| *v >= lo - eps && *v <= hi + eps)
        .collect()
}

/// The ticks an axis with room for `count` ticks shows: the multiples of
/// the nice step, with a coarser step while there are more than `count` and
/// that leaves at least two.
pub fn axis_ticks(d0: f64, d1: f64, count: usize) -> Vec<f64> {
    let mut wanted = count.max(1);
    let mut out = ticks(d0, d1, wanted);
    while out.len() > count.max(1) && wanted > 1 {
        wanted -= 1;
        let fewer = ticks(d0, d1, wanted);
        if fewer.len() < 2 {
            break;
        }
        out = fewer;
    }
    out
}

/// How many of `count` ticks an axis [`around`] one value gets: at most one for each whole number.
pub fn count_around(count: usize, domain: (f64, f64)) -> usize {
    let whole = domain.1 - domain.0;
    match whole >= 1.0 {
        true => count.min(whole as usize).max(FEWEST_TICKS),
        false => count,
    }
}

/// The distance between the ticks of [`axis_ticks`] on a rounded domain.
pub fn step_of(d0: f64, d1: f64, count: usize) -> f64 {
    let ticks = axis_ticks(d0, d1, count);
    match (ticks.first(), ticks.get(1)) {
        (Some(a), Some(b)) => b - a,
        _ => (d1 - d0).abs(),
    }
}

/// Recommended tick count for an axis of `length` pixels: 3, 5 or 8, by
/// width (300 and 500px) or by height (150 and 300px).
pub fn tick_count(length: f64, horizontal: bool) -> usize {
    if !length.is_finite() || length <= 0.0 {
        return 2;
    }
    let (short, medium) = if horizontal {
        (300.0, 500.0)
    } else {
        (150.0, 300.0)
    };
    if length < short {
        3
    } else if length < medium {
        5
    } else {
        8
    }
}

/// Space before the first and after the last band, both together, in steps.
pub const OUTER_PADDING: f64 = 0.8;
/// Axes of whole numbers keep at least this many ticks to choose from.
const FEWEST_TICKS: usize = 3;
/// Bars are never wider than with this many bands.
pub const FEWEST_BANDS: f64 = 3.0;
/// The least room of a category; a smaller `preferredCategoryWidth` is ignored.
pub const LEAST_CATEGORY: f64 = 20.0;
/// Gap between bands (`innerPadding`) when the visual sets none.
pub const INNER_PADDING: f64 = 0.2;
/// The same for a ribbon chart, whose ribbons need the room.
pub const RIBBON_PADDING: f64 = 0.6;

/// Category bands along an axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bands {
    /// Number of categories shown.
    pub count: usize,
    pub step: f64,
    /// The width of a category as its name sees it, the space at both ends counted in full.
    pub room: f64,
    pub thick: f64,
    /// Start of the first band from the start of the axis.
    pub offset: f64,
    /// Gap between bands as a fraction of the step.
    pub inner: f64,
    /// Not all categories fit.
    pub scroll: bool,
}

impl Bands {
    /// Bands with the default margin at both ends.
    pub fn new(length: f64, n: usize, min: Option<f64>, inner: f64) -> Self {
        Self::with_ends(length, n, min, inner, OUTER_PADDING)
    }

    /// Bands of at least `min` (`preferredCategoryWidth`) with `ends` steps of space before the
    /// first and after the last one, together.
    pub fn with_ends(length: f64, n: usize, min: Option<f64>, inner: f64, ends: f64) -> Self {
        let length = if length.is_finite() {
            length.max(1.0)
        } else {
            1.0
        };
        let least = min.unwrap_or(LEAST_CATEGORY);
        let most = length / least;
        let fit = (most - ends).floor().max(1.0) as usize;
        let scroll = n > fit;
        let inner = if scroll && inner >= 1.0 {
            INNER_PADDING
        } else {
            inner
        };
        let ends = if inner < 1.0 { ends } else { OUTER_PADDING };
        let count = n.min(fit);
        let shown = count.max(1) as f64;
        let spread = if inner < 1.0 && !scroll {
            shown.max(FEWEST_BANDS.min(most.floor()))
        } else {
            shown
        };
        let all = match min {
            Some(_) if scroll => most.max(shown),
            Some(_) if inner < 1.0 => (spread + ends).min(most.max(shown)),
            _ => spread + ends,
        };
        let thick = match min {
            None if scroll => least * (1.0 - inner),
            _ => length * (1.0 - inner) / all,
        };
        let step = length / (all - inner);
        Self {
            count,
            step,
            room: length / all,
            thick,
            offset: (all - shown) / 2.0 * step,
            inner,
            scroll,
        }
    }

    /// Start of band `i` of the ones shown.
    pub fn start(&self, i: usize) -> f64 {
        self.offset + i as f64 * self.step
    }

    /// Where the label of band `i` under the axis is centred: a hair right of
    /// the band's own centre.
    pub fn label_center(&self, i: usize) -> f64 {
        self.start(i) + self.step * (1.0 - self.inner) / 2.0
    }

    /// Border between band `i` and the one before it.
    pub fn border(&self, i: usize) -> f64 {
        self.start(i) - self.step * self.inner / 2.0
    }

    /// [`Self::border`], or the end of an axis of `length` when only one band stands on it.
    pub fn outer_border(&self, i: usize, length: f64) -> f64 {
        match (self.count, i) {
            (1, 0) => 0.0,
            (1, _) => length,
            _ => self.border(i),
        }
    }

    /// Centre of band `i` of the ones shown.
    pub fn center(&self, i: usize) -> f64 {
        self.start(i) + self.thick / 2.0
    }
}

/// Data extent of `values` (finite only), with 0 included when
/// `include_zero`. `(0, 1)` when there is no data; a single value `v`
/// gives `(min(0, v), max(0, v))` or the room of [`around`] it.
pub fn value_domain(values: impl IntoIterator<Item = f64>, include_zero: bool) -> (f64, f64) {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for v in values.into_iter().filter(|v| v.is_finite()) {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    if !lo.is_finite() || !hi.is_finite() {
        return (0.0, 1.0);
    }
    if include_zero {
        lo = lo.min(0.0);
        hi = hi.max(0.0);
    }
    if hi - lo <= 0.0 {
        if include_zero {
            return (0.0, 1.0);
        }
        return around(lo);
    }
    (lo, hi)
}

/// The domain of an axis whose values are all `value`: a fifth of it to both sides, a whole number
/// from 1.
pub fn around(value: f64) -> (f64, f64) {
    let fifth = value * 0.2;
    let room = match value {
        0.0 => 1.0,
        v if v.abs() >= 1.0 => fifth.ceil().abs().max(1.0),
        _ => fifth.abs(),
    };
    (value - room, value + room)
}

/// `domain` stretched so that a label of the given height or width fits above its highest value and
/// under its lowest one (value and room), on an axis of `length`.
pub fn with_label_room(
    domain: (f64, f64),
    above: Option<(f64, f64)>,
    below: Option<(f64, f64)>,
    length: f64,
) -> (f64, f64) {
    let (mut lo, mut hi) = domain;
    for _ in 0..LABEL_ROOM_ROUNDS {
        if let Some((value, room)) = above {
            let left = length - room;
            if value > lo && left > length * 0.2 {
                hi = hi.max(lo + (value - lo) * length / left);
            }
        }
        if let Some((value, room)) = below {
            let left = length - room;
            if value < hi && left > length * 0.2 {
                lo = lo.min(hi - (hi - value) * length / left);
            }
        }
    }
    (lo, hi)
}

/// Most rounds of widening an axis for its labels.
const LABEL_ROOM_ROUNDS: usize = 8;

/// Most rounds of [`nice_domain`].
const NICE_ROUNDS: usize = 10;

/// Extends `(lo, hi)` outwards to multiples of the nice step, again while
/// the wider extent has a wider step.
pub fn nice_domain(lo: f64, hi: f64, count: usize) -> (f64, f64) {
    let (mut lo, mut hi) = (lo, hi);
    let mut last = 0.0;
    for _ in 0..NICE_ROUNDS {
        let step = nice_step(hi - lo, count);
        if step <= last {
            break;
        }
        let snap = |v: f64| (v * 1e9 / step).round() / 1e9 * step;
        lo = snap(((lo / step) + 1e-9).floor() * step);
        hi = snap(((hi / step) - 1e-9).ceil() * step);
        last = step;
    }
    (lo, hi)
}

/// A tick on a continuous date axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimeTick {
    /// OLE serial date (days since 1899-12-30).
    pub serial: f64,
    /// Tick spacing unit (for label formatting).
    pub unit: TimeUnit,
}

/// Seconds in a day.
const DAY: f64 = 86_400.0;
/// Steps between ticks on whole hours.
const HOUR_STEPS: [i64; 6] = [1, 2, 3, 6, 12, 24];
/// Steps between ticks on whole minutes.
const MINUTE_STEPS: [i64; 12] = [1, 2, 5, 10, 15, 30, 60, 120, 180, 360, 720, 1440];
/// Steps between ticks on whole seconds.
const SECOND_STEPS: [i64; 13] = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600];

/// Spacing of [`time_ticks`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeUnit {
    Millisecond,
    Second,
    Minute,
    Hour,
    Day,
    Month,
    Year,
}

impl TimeUnit {
    /// Power BI-like label format for ticks of this unit.
    pub fn format(self, culture: &pbi_locale::Culture) -> String {
        let (short, long) = (culture.date.short_time, culture.date.long_time);
        // Power BI writes the hours of a Dutch time axis without a leading zero.
        let time = |pattern: &str| match culture.tag {
            "nl-NL" | "nl-BE" => pattern.replacen("HH", "H", 1),
            _ => pattern.to_owned(),
        };
        let day = match culture.tag {
            "en-US" => "MMM dd",
            _ => "dd MMM",
        };
        match self {
            TimeUnit::Millisecond => time(&long.replace("ss", "ss.fff")),
            TimeUnit::Second => time(long),
            TimeUnit::Minute => time(short),
            TimeUnit::Hour => format!("{day} {}", time(short).replace(":mm tt", " tt")),
            TimeUnit::Day => day.to_owned(),
            TimeUnit::Month => "MMM yyyy".to_owned(),
            TimeUnit::Year => "yyyy".to_owned(),
        }
    }
}

/// The ticks of a date axis from `lo` to `hi`: those of the rule, and the two
/// ends when fewer than two of them fit.
pub fn time_ticks(lo: f64, hi: f64, count: usize) -> Vec<TimeTick> {
    // Serial days beyond ±3M (year ~10,000) are not dates.
    let sane = |v: f64| v.is_finite() && v.abs() <= 3_000_000.0;
    if !(sane(lo) && sane(hi)) || hi < lo {
        return Vec::new();
    }
    let ticks = ruled_ticks(lo, hi, count);
    if ticks.len() > 1 || lo >= hi {
        return ticks;
    }
    let unit = match ticks.first() {
        _ if (hi - lo) * DAY < 2.0 => TimeUnit::Millisecond,
        Some(tick) => tick.unit,
        None => unit_of(lo),
    };
    vec![TimeTick { serial: lo, unit }, TimeTick { serial: hi, unit }]
}

/// Ticks on round dates and times inside the range.
fn ruled_ticks(lo: f64, hi: f64, count: usize) -> Vec<TimeTick> {
    if lo >= hi {
        let unit = unit_of(lo);
        return vec![TimeTick { serial: lo, unit }];
    }
    let count = count.max(2) as i64;
    let most = count as f64;
    let days = hi - lo;
    if days > 356.0 && days >= 180.0 * most {
        return year_ticks(lo, hi, count);
    }
    if days > 60.0 && days > 7.0 * most {
        return month_ticks(lo, hi, count);
    }
    if days <= 2.0 || days * 24.0 <= 12.0 * most {
        return clock_ticks(lo, hi, count);
    }
    let day = lo.floor();
    let (first, unit, steps): (f64, f64, &[i64]) = if days > 14.0 && days > 2.0 * most {
        (day - (day - 1.0).rem_euclid(7.0), 7.0, &[1, 2, 4, 8])
    } else {
        (day, 1.0, &[1, 2, 7, 14])
    };
    let until = ((hi - first) / unit).ceil() as i64;
    let step = unit * time_step(0, until, count, steps) as f64;
    (0..MAX_TICKS)
        .map(|i| first + i as f64 * step)
        .take_while(|s| *s <= hi + 1e-9)
        .filter(|s| *s >= lo - 1e-9)
        .map(|serial| TimeTick {
            serial,
            unit: TimeUnit::Day,
        })
        .collect()
}

/// The largest unit that `serial` is the start of.
fn unit_of(serial: f64) -> TimeUnit {
    let second = (serial * DAY).round() as i64;
    let (_, month, day) = civil_from_serial(second.div_euclid(86_400));
    match (second.rem_euclid(86_400), month, day) {
        (0, 1, 1) => TimeUnit::Year,
        (0, _, 1) => TimeUnit::Month,
        (0, ..) => TimeUnit::Day,
        (time, ..) if time % 3_600 == 0 => TimeUnit::Hour,
        (time, ..) if time % 60 == 0 => TimeUnit::Minute,
        _ => TimeUnit::Second,
    }
}

/// Ticks for ranges under a few days.
fn clock_ticks(lo: f64, hi: f64, count: i64) -> Vec<TimeTick> {
    let (from, to) = ((lo * DAY).round() as i64, (hi * DAY).round() as i64);
    let span = to - from;
    let (unit, base, seconds, steps): (_, i64, i64, &[i64]) =
        if span >= 86_400 && span >= count * 3_600 {
            (TimeUnit::Hour, 86_400, 3_600, &HOUR_STEPS)
        } else if span > 120 && span >= count * 60 {
            (TimeUnit::Minute, 3_600, 60, &MINUTE_STEPS)
        } else {
            (TimeUnit::Second, 60, 1, &SECOND_STEPS)
        };
    let start = from.div_euclid(base) * base;
    let until = -(start - to).div_euclid(seconds);
    let first = (from - start).div_euclid(seconds);
    let step = time_step(first, until, count, steps);
    (0i64..)
        .map(|i| (start + (first.div_euclid(step) + i) * step * seconds) as f64 / DAY)
        .take_while(|serial| *serial <= hi + 1e-9)
        .filter(|serial| *serial >= lo - 1e-9)
        .take(MAX_TICKS)
        .map(|serial| TimeTick { serial, unit })
        .collect()
}

/// The smallest step that needs at most `count` ticks.
fn time_step(from: i64, to: i64, count: i64, steps: &[i64]) -> i64 {
    let to = to.max(from + 1);
    let needed = |step: &i64| -(-to).div_euclid(*step) - from.div_euclid(*step);
    let fits = steps.iter().find(|step| needed(step) <= count);
    fits.or(steps.last()).copied().unwrap_or(1)
}

/// Ticks on 1 January.
fn year_ticks(lo: f64, hi: f64, count: i64) -> Vec<TimeTick> {
    let (from, ..) = civil_from_serial(lo.floor() as i64);
    let (to, ..) = civil_from_serial(hi.floor() as i64);
    let steps = [1, 2, 5, 10, 20, 50, 100, 200, 500, 1000, 2000, 5000];
    let step = time_step(0, to - from, count, &steps);
    calendar_ticks(
        lo,
        hi,
        from.div_euclid(step) * step * 12,
        step * 12,
        TimeUnit::Year,
    )
}

/// Ticks on the first of a month.
fn month_ticks(lo: f64, hi: f64, count: i64) -> Vec<TimeTick> {
    let (year, month, _) = civil_from_serial(lo.floor() as i64);
    let (last_year, last_month, _) = civil_from_serial(hi.floor() as i64);
    let to = (last_year - year) * 12 + last_month - 1;
    let step = time_step(month - 1, to, count, &[1, 2, 3, 6, 12]);
    calendar_ticks(lo, hi, year * 12, step, TimeUnit::Month)
}

/// Ticks every `months` months, from month `first` (counted from year 0).
fn calendar_ticks(lo: f64, hi: f64, first: i64, months: i64, unit: TimeUnit) -> Vec<TimeTick> {
    (0i64..)
        .map(|i| first + i * months)
        .map(|m| serial_from_civil(m.div_euclid(12), m.rem_euclid(12) + 1, 1) as f64)
        .take_while(|serial| *serial <= hi + 1e-9)
        .filter(|serial| *serial >= lo - 1e-9)
        .take(MAX_TICKS)
        .map(|serial| TimeTick { serial, unit })
        .collect()
}

/// Days between 1899-12-30 (OLE serial 0) and 1970-01-01.
const OLE_UNIX_DAYS: i64 = 25_569;

/// `(year, month, day)` of an OLE serial day.
pub fn civil_from_serial(serial: i64) -> (i64, i64, i64) {
    // Howard Hinnant's days-from-civil inverse.
    let z = serial.saturating_sub(OLE_UNIX_DAYS).saturating_add(719_468);
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// OLE serial day of a calendar date.
pub fn serial_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468 + OLE_UNIX_DAYS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_round_trip() {
        for serial in [0, 1, 25_569, 46_000, 60, 61, -700] {
            let (y, m, d) = civil_from_serial(serial);
            assert_eq!(serial_from_civil(y, m, d), serial, "{serial}");
        }
        assert_eq!(civil_from_serial(25_569), (1970, 1, 1));
        assert_eq!(civil_from_serial(46_023), (2026, 1, 1));
    }

    fn shown(lo: f64, hi: f64, count: usize) -> Vec<String> {
        let dutch = pbi_locale::Culture::get("nl-NL");
        let ticks = time_ticks(lo, hi, count).into_iter();
        ticks
            .map(|t| {
                let at = pbi_engine::Value::from_oadate(t.serial).unwrap();
                pbi_dax::format_value(&at, Some(&t.unit.format(dutch)), dutch.tag)
            })
            .collect()
    }

    #[test]
    fn a_date_axis_has_the_ticks_of_power_bi() {
        let day = |m, d| serial_from_civil(2026, m, d) as f64;
        let tenth = day(3, 10);
        let cases: [(f64, f64, usize, &[&str]); 12] = [
            (
                tenth,
                tenth + 9.0,
                5,
                &["10 mrt", "12 mrt", "14 mrt", "16 mrt", "18 mrt"],
            ),
            (day(3, 11), day(3, 23), 5, &["11 mrt", "18 mrt"]),
            (tenth, tenth + 16.0, 5, &["15 mrt", "22 mrt"]),
            (tenth, tenth + 39.0, 5, &["22 mrt", "05 apr"]),
            (tenth, tenth + 57.0, 3, &["05 apr", "03 mei"]),
            (tenth, tenth + 61.0, 5, &["apr 2026", "mei 2026"]),
            (
                day(2, 10),
                day(7, 29),
                5,
                &["mrt 2026", "apr 2026", "mei 2026", "jun 2026", "jul 2026"],
            ),
            (
                day(2, 10) - 365.0,
                day(10, 2),
                5,
                &["jul 2025", "jan 2026", "jul 2026"],
            ),
            (day(3, 10) - 4_018.0, tenth, 5, &["2020", "2025"]),
            (
                tenth,
                tenth + 1.0,
                3,
                &["10 mrt 0:00", "10 mrt 12:00", "11 mrt 0:00"],
            ),
            (
                tenth + 0.375,
                tenth + 0.375 + 115.0 / 1_440.0,
                5,
                &["9:00", "9:30", "10:00", "10:30"],
            ),
            (
                tenth + 0.375,
                tenth + 0.375 + 23.0 / DAY,
                5,
                &["9:00:00", "9:00:05", "9:00:10", "9:00:15", "9:00:20"],
            ),
        ];

        for (lo, hi, count, ticks) in cases {
            assert_eq!(shown(lo, hi, count), ticks, "{lo} to {hi}");
        }
    }

    #[test]
    fn a_date_axis_with_room_for_one_tick_shows_both_ends() {
        let morning = 46_091.0 + 560.0 / 1_440.0;

        assert_eq!(shown(morning, morning + 23.0 / 24.0, 3), ["9:20", "8:20"]);
    }

    #[test]
    fn a_range_of_a_few_seconds_has_ticks_inside_the_range() {
        let nine = 46_091.375;

        let whole = ["9:00:00", "9:00:01", "9:00:02", "9:00:03"];
        assert_eq!(shown(nine, nine + 3.0 / DAY, 5), whole);
        let (lo, hi) = (nine + 0.4 / DAY, nine + 3.4 / DAY);
        assert_eq!(shown(lo, hi, 5), &whole[1..]);
        let (lo, hi) = (nine + 0.2 / DAY, nine + 0.6 / DAY);
        assert_eq!(shown(lo, hi, 5), ["9:00:00.200", "9:00:00.600"]);
        let (lo, hi) = (nine + 0.6 / DAY, nine + 1.4 / DAY);
        assert_eq!(shown(lo, hi, 5), ["9:00:00.600", "9:00:01.400"]);
    }

    #[test]
    fn one_moment_is_named_by_the_largest_unit_that_it_starts() {
        let first = serial_from_civil(2026, 3, 1) as f64;
        let cases = [
            (serial_from_civil(2026, 1, 1) as f64, "2026"),
            (first, "mrt 2026"),
            (first + 9.0, "10 mrt"),
            (first + 9.625, "10 mrt 15:00"),
            (first + 9.0 + 930.0 / 1_440.0, "15:30"),
            (first + 9.0 + 5.0 / DAY, "0:00:05"),
        ];

        for (at, name) in cases {
            assert_eq!(shown(at, at, 5), [name]);
        }
    }

    #[test]
    fn the_hours_of_an_english_axis_have_no_minutes() {
        let english = pbi_locale::Culture::en_us();

        assert_eq!(TimeUnit::Hour.format(english), "MMM dd h tt");
        assert_eq!(TimeUnit::Minute.format(english), "h:mm tt");
    }

    #[test]
    fn month_and_year_ticks() {
        let lo = serial_from_civil(2026, 1, 15) as f64;
        let hi = serial_from_civil(2026, 12, 1) as f64;
        let t = time_ticks(lo, hi, 6);
        assert!(t.iter().all(|t| t.unit == TimeUnit::Month), "{t:?}");
        assert_eq!(civil_from_serial(t[0].serial as i64), (2026, 3, 1));
        let decade = time_ticks(lo, lo + 3_650.0, 5);
        assert!(decade.iter().all(|t| t.unit == TimeUnit::Year));
        assert!(time_ticks(f64::NAN, 1.0, 3).is_empty());
    }
}
