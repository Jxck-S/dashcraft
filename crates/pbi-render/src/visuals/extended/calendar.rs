// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! The calendar heatmap (`dashcraftCalendarHeatmap`): one cell per day of
//! each year of the data (or of its months or weeks only), weeks as
//! columns and weekdays (Monday or Sunday first) as rows, coloured from the
//! low to the high colour by the day's value (summed over its rows); the
//! months and weekdays named in the model's culture.
//!
//! Roles: `date` (a date column) and `value` (a measure). At most 4,000
//! rows and the latest 4 years. Formatting: `colors` (`low`, `high`,
//! `empty`), `legend.show`, `range` (`monthsOnly`, `weeksOnly`,
//! `sundayFirst`, `fiscalStart`: the first month of a fiscal year).

use std::collections::BTreeMap;

use pbi_engine::value::{civil_from_days, days_from_civil};

use crate::scene::{Group, Paint, Rect, TextAnchor};

use super::{Kit, mix, value};

pub const MAX_ROWS: usize = 4000;
/// Most years drawn (the latest ones).
pub const MAX_YEARS: i64 = 4;
/// Days between the OLE date epoch (1899-12-30) and 1970-01-01.
const OLE_EPOCH: i64 = 25_569;
/// Furthest day accepted from 1970 (about 8,000 years).
const MAX_DAY: f64 = 3.0e6;

/// Monday 0 … Sunday 6 of a day number (1970-01-01 was a Thursday).
pub fn weekday(z: i64) -> i64 {
    (z + 3).rem_euclid(7)
}

fn civil(y: i64, m: i64, d: u32) -> i64 {
    days_from_civil(y, u32::try_from(m.clamp(1, 12)).unwrap_or(1), d).unwrap_or(0)
}

/// The first day of year `y` whose first month is `fm` (1: the calendar
/// year; else the fiscal year named after the calendar year it ends in).
pub fn year_start(y: i64, fm: i64) -> i64 {
    if fm > 1 {
        civil(y - 1, fm, 1)
    } else {
        civil(y, 1, 1)
    }
}

/// The year (as [`year_start`] names it) day `z` falls in.
pub fn year_of(z: i64, fm: i64) -> i64 {
    let (y, m, _) = civil_from_days(z);
    if fm > 1 && i64::from(m) >= fm {
        y + 1
    } else {
        y
    }
}

/// The year's twelve months in order: their first and last days and their
/// number (1: January).
fn months_of(y: i64, fm: i64) -> Vec<(i64, i64, u32)> {
    (0..12)
        .map(|i| {
            let mm = fm + i;
            let (cy, mo) = if fm > 1 {
                if mm > 12 { (y, mm - 12) } else { (y - 1, mm) }
            } else {
                (y, mm)
            };
            let last = if mo == 12 {
                civil(cy, 12, 31)
            } else {
                civil(cy, mo + 1, 1) - 1
            };
            (civil(cy, mo, 1), last, u32::try_from(mo).unwrap_or(1))
        })
        .collect()
}

/// The day number of an OLE serial date (`None` out of range).
pub fn day_of(serial: f64) -> Option<i64> {
    let z = serial.floor() - OLE_EPOCH as f64;
    (z.is_finite() && z.abs() <= MAX_DAY).then_some(z as i64)
}

pub(super) fn draw(k: &Kit<'_>, g: &mut Group) -> bool {
    let (Some(dc), Some(vc)) = (k.col("date"), k.col("value")) else {
        return false;
    };
    let mut days: BTreeMap<i64, f64> = BTreeMap::new();
    for row in k.rows(MAX_ROWS) {
        let (Some(z), Some(v)) = (value(row, Some(dc)).and_then(day_of), value(row, Some(vc)))
        else {
            continue;
        };
        *days.entry(z).or_insert(0.0) += v;
    }
    let (Some(&max_day), Some(_)) = (days.keys().next_back(), days.keys().next()) else {
        return false;
    };
    let fiscal = k.num("range", "fiscalStart", 1.0, 1.0, 12.0).floor() as i64;
    let sunday_first = k.flag("range", "sundayFirst", false);
    let row = |z: i64| {
        if sunday_first {
            (z + 4).rem_euclid(7)
        } else {
            weekday(z)
        }
    };
    let last_year = year_of(max_day, fiscal);
    let mut first_year = days
        .keys()
        .map(|z| year_of(*z, fiscal))
        .min()
        .unwrap_or(last_year)
        .max(last_year - (MAX_YEARS - 1));
    let from = year_start(first_year, fiscal);
    let shown: Vec<f64> = days.range(from..).map(|(_, v)| *v).collect();
    let vmin = shown.iter().copied().fold(f64::INFINITY, f64::min);
    let vmax = shown.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let min_day = days.range(from..).next().map_or(max_day, |(z, _)| *z);
    let (first_day, last_day) = if k.flag("range", "weeksOnly", false) {
        first_year = year_of(min_day, fiscal);
        (min_day - row(min_day), max_day - row(max_day) + 6)
    } else if k.flag("range", "monthsOnly", false) {
        let (ay, am, _) = civil_from_days(min_day);
        let (by, bm, _) = civil_from_days(max_day);
        first_year = year_of(min_day, fiscal);
        let end = if bm >= 12 {
            civil(by, 12, 31)
        } else {
            civil(by, i64::from(bm) + 1, 1) - 1
        };
        (civil(ay, i64::from(am), 1), end)
    } else {
        (from, year_start(last_year + 1, fiscal) - 1)
    };
    let span = |y: i64| {
        (
            year_start(y, fiscal).max(first_day),
            (year_start(y + 1, fiscal) - 1).min(last_day),
        )
    };
    let high = k.color("colors", "high", k.data_color(0));
    let low = k.color("colors", "low", mix(high, k.bg(), 0.86));
    let empty = k.color("colors", "empty", mix(k.neutral(), k.bg(), 0.5));
    let show_legend = k.flag("legend", "show", true);
    let ax = k.axis_style();
    let head = k.style(10.0, k.fg());
    let year_label = |y: i64| {
        if fiscal > 1 {
            format!("FY{y}")
        } else {
            y.to_string()
        }
    };
    let wd_rows: [(u32, f64); 3] = [(1, 0.0), (3, 2.0), (5, 4.0)];
    let gutter = wd_rows
        .iter()
        .map(|(d, _)| k.tw(k.culture.day_abbr(*d), &ax) + 8.0)
        .fold(k.tw(&year_label(last_year), &head) + 8.0, f64::max)
        .max(30.0);
    let years = (last_year - first_year + 1).max(1);
    let mut weeks = 1_i64;
    for y in first_year..=last_year {
        let (z0, z1) = span(y);
        weeks = weeks.max((z1 - (z0 - row(z0))).div_euclid(7) + 1);
    }
    const PAD: f64 = 4.0;
    let lh = ax.line_height();
    let legend_h = if show_legend { lh + 8.0 } else { 0.0 };
    let block = (k.h - 2.0 * PAD - legend_h) / years as f64;
    let hdr = head.line_height() + 2.0;
    let c = 24_f64
        .min((k.w - 2.0 * PAD - gutter) / weeks as f64)
        .min((block - hdr - 8.0) / 7.0);
    if c.is_nan() || c < 2.0 {
        return true;
    }
    let gap = if c >= 10.0 {
        2.0
    } else if c >= 4.0 {
        1.0
    } else {
        0.0
    };
    let cs = c - gap;
    let x0 = PAD + gutter;
    let color_of = |v: f64| {
        let t = if vmax > vmin {
            (v - vmin) / (vmax - vmin)
        } else {
            1.0
        };
        mix(low, high, t)
    };
    for y in first_year..=last_year {
        let top = PAD + (y - first_year) as f64 * (hdr + 7.0 * c + 8.0);
        let (z0, z1) = span(y);
        if z1 < z0 {
            continue;
        }
        let start = z0 - row(z0);
        k.text(
            g,
            PAD,
            top + head.ascent(),
            year_label(y),
            &head,
            TextAnchor::Start,
        );
        for (m0, m1, mo) in months_of(y, fiscal) {
            let name = k.culture.month_abbr(mo);
            if m1 >= z0 && m0 <= z1 && c * 4.0 >= k.tw(name, &ax) {
                let col = (m0.max(z0) - start).div_euclid(7) as f64;
                let x = x0 + col * c;
                if x >= PAD + k.tw(&year_label(y), &head) + 6.0 {
                    k.text(g, x, top + head.ascent(), name, &ax, TextAnchor::Start);
                }
            }
        }
        let grid_top = top + hdr;
        if c >= 7.0 {
            for (d, r) in wd_rows {
                let r = r + if sunday_first { 1.0 } else { 0.0 };
                let cy = grid_top + r * c + cs / 2.0;
                k.text_mid(g, x0 - 4.0, cy, k.culture.day_abbr(d), &ax, TextAnchor::End);
            }
        }
        for z in z0..=z1 {
            let x = x0 + (z - start).div_euclid(7) as f64 * c;
            let yy = grid_top + row(z) as f64 * c;
            let fill = days.get(&z).map_or(empty, |v| color_of(*v));
            g.rect(Rect::new(x, yy, cs, cs), Some(Paint::solid(fill)), None);
        }
    }
    if show_legend && vmin.is_finite() && vmax.is_finite() {
        let most = vmin.abs().max(vmax.abs());
        let (lo_t, hi_t) = (k.label(vmin, most, Some(vc)), k.label(vmax, most, Some(vc)));
        let s = 10.0;
        // under the grid, its right end on the grid's
        let below = PAD + years as f64 * (hdr + 7.0 * c + 8.0) + legend_h / 2.0;
        let ly = below.min(k.h - PAD - legend_h / 2.0);
        let right = (x0 + weeks as f64 * c - gap).min(k.w - PAD);
        let xs = right - k.tw(&hi_t, &ax) - 4.0 - 5.0 * (s + 2.0);
        if xs - 4.0 - k.tw(&lo_t, &ax) >= PAD {
            k.text_mid(g, xs - 4.0, ly, lo_t, &ax, TextAnchor::End);
            for i in 0..5 {
                let fill = mix(low, high, f64::from(i) / 4.0);
                let r = Rect::new(xs + f64::from(i) * (s + 2.0), ly - s / 2.0, s, s);
                g.rect(r, Some(Paint::solid(fill)), None);
            }
            k.text_mid(
                g,
                xs + 5.0 * (s + 2.0) + 2.0,
                ly,
                hi_t,
                &ax,
                TextAnchor::Start,
            );
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weekdays_and_years() {
        // 1970-01-01 was a Thursday; 2024-01-01 a Monday
        assert_eq!(weekday(0), 3);
        assert_eq!(weekday(civil(2024, 1, 1)), 0);
        assert_eq!(year_start(2026, 1), civil(2026, 1, 1));
        // fiscal year 2026 starting in July runs from 2025-07-01
        assert_eq!(year_start(2026, 7), civil(2025, 7, 1));
        assert_eq!(year_of(civil(2025, 7, 1), 7), 2026);
        assert_eq!(year_of(civil(2025, 6, 30), 7), 2025);
        let months = months_of(2026, 7);
        assert_eq!(months.first().map(|m| m.2), Some(7));
        assert_eq!(
            months.last().map(|m| (m.1, m.2)),
            Some((civil(2026, 6, 30), 6))
        );
    }

    #[test]
    fn serial_dates_are_bounded() {
        assert_eq!(day_of(25_569.0), Some(0));
        assert_eq!(day_of(45_658.7), Some(civil(2025, 1, 1)));
        assert_eq!(day_of(f64::MAX), None);
        assert_eq!(day_of(-1.0e300), None);
    }
}
