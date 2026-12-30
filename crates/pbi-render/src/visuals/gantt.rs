// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! The Gantt visual, drawn natively: Power BI's `ganttChart` and
//! Microsoft's MIT-licensed Gantt custom visual (visual types starting with
//! `Gantt1448688115699`; its packaged code is never run or bundled).
//!
//! On the left the task list: the task column and the detail columns, with
//! up to three levels of category rows (bold, an expand/collapse icon, the
//! row colour lighter at each level). On the right the time line: one bar
//! per task from its start to its end (at least 2 px wide), a milestone
//! (diamond by default) for a task with a start and no later end, the
//! progress as a white veil over the bar's start, the axis labels (one
//! auto-scaled unit, or the two units the `axis` object fixes), gridlines
//! at the finest unit, row dividers and optional shaded week days. At most
//! 1,000 rows are read; the lines that do not fit are cut and a static
//! scroll bar shows the share of the list visible.
//!
//! Roles. `ganttChart`: `Task`, `StartDate`, `EndDate`, `Progress`,
//! `Category` (three levels), `Columns` (twenty detail columns). The MIT
//! Gantt: `Task`, `StartDate`, `EndDate`, `Duration` (without an end: the
//! start plus the duration in `general.durationUnit`, days unless `hour`,
//! `minute` or `second`), `Completion` (the progress), `Parent` (one category
//! level); its `Legend`, `Resource`, `ExtraInformation` and `Milestones` are
//! not drawn. Of the MIT Gantt's own formatting only `general.durationUnit`,
//! `taskLabels` (`show`, `width`, `fontSize`, `fill`), `taskConfig.fill` and
//! `daysOff` (`show`, `fill`) are read; the rest draws in the built-in
//! Gantt's look.
//!
//! Formatting of `ganttChart` (whole-visual entries): `bar`, `milestone`,
//! `progress` (show, colour, `customizeColor`, transparency, height, corner
//! radius, relative height, milestone shape and size, borders), `row`
//! (colour, background, dividers, the icon's colour and type,
//! `isCollapsed`, `steppedLayoutIndentation`), `axis` (`autoScale`, `start`,
//! `end`, `formatDay`/`formatMonth`/`formatYear`, `primaryUnit`,
//! `secondaryUnit`, `position`, `invertAxis`, gridlines, shading),
//! `axisTick`, `columnHeaders` (incl. `defaultColumnWidth`), `columnValue`
//! and `columnPanel.width`.
//!
//! Not drawn: per-member `row` entries (their colour and collapse state),
//! the detail columns' values on category rows (category subtotals), a
//! today line (rendering never reads the clock), zoom and scrolling (view
//! state), tooltips.

use pbi_engine::Value;
use pbi_model::LiteralValue;

use crate::dataview::{BLANK_LABEL, CellValue, DataView, TableData};
use crate::scene::{
    Clip, Color, Group, Paint, PathBuilder, PathNode, Rect, RectNode, Stroke, TextAnchor, Transform,
};
use crate::text::{PX_PER_PT, TextStyle};
use crate::theme::PropLookup;
use crate::theme::value::literal;

use super::VisualCtx;
use super::charts::scale::{civil_from_serial, serial_from_civil};
use super::common::{data_view, ellipsize, no_data};
use super::decomp::{central, polyline};

/// The visual type prefix of Microsoft's MIT Gantt custom visual.
pub const MIT_GANTT: &str = "Gantt1448688115699";
/// Most tasks read (a Gantt shows at most 1,000 rows).
pub const MAX_ROWS: usize = 1000;
/// Most category levels (the `Category` well takes three fields).
const MAX_CATS: usize = 3;
/// Most detail columns read.
const MAX_COLUMNS: usize = 20;
/// Most axis labels or gridlines per level.
const MAX_TICKS: usize = 2000;
/// Height of one axis label level.
const LEVEL_H: f64 = 22.0;
/// The narrowest unit of the time line that gets a label.
const MIN_LABEL_UNIT: f64 = 34.0;
/// What a time-line label leaves of its unit's width, both sides together.
const LABEL_MARGIN: f64 = 10.0;
/// Default width of each column of the task list.
const COLUMN_W: f64 = 200.0;
/// The space between the task list and the time line, and after it.
const CHART_PAD: f64 = 10.0;
/// Default bar height.
const BAR_H: f64 = 15.0;
/// The least height of a line of the list.
const ROW_H: f64 = 22.0;
/// Default indentation of each category level.
const INDENT: f64 = 12.0;
/// Room of the expand/collapse icon.
const ICON_W: f64 = 14.0;
/// Padding of the list's text.
const PAD: f64 = 4.0;
/// Category backgrounds: the row colour at 70 %, 80 % and 90 % transparency.
const CATEGORY_TRANSPARENCY: [f64; 3] = [0.7, 0.8, 0.9];
/// The progress veil's transparency when none is set, in percent.
const PROGRESS_TRANSPARENCY: f64 = 70.0;
/// Days of the serial range DAX accepts (0100-01-01 to 9999-12-31).
const SERIAL_MIN: f64 = -657_434.0;
const SERIAL_MAX: f64 = 2_958_466.0;
/// The width a month needs for auto-scale to show months.
const MONTH_MIN_PX: f64 = 45.0;
/// Thickness of the scroll bar.
pub const SCROLL_W: f64 = 8.0;

const GRID: Color = Color::rgb(0xE1, 0xDF, 0xDD);
const BAND: Color = Color::rgb(0xF3, 0xF2, 0xF1);
const THUMB: Color = Color::rgb(0xC8, 0xC6, 0xC4);
const SECONDARY: Color = Color::rgb(0x60, 0x5E, 0x5C);
const WHITE: Color = Color::rgb(0xFF, 0xFF, 0xFF);

/// Whether `visual_type` is drawn by this module.
pub fn handles(visual_type: &str) -> bool {
    visual_type == "ganttChart" || visual_type.starts_with(MIT_GANTT)
}

/// A date unit of the time axis, finest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Unit {
    Day,
    Month,
    Year,
}

impl Unit {
    fn of(s: &str) -> Option<Unit> {
        match s.trim().to_ascii_lowercase().as_str() {
            "day" => Some(Unit::Day),
            "month" => Some(Unit::Month),
            "year" => Some(Unit::Year),
            _ => None,
        }
    }

    /// The start of the unit holding serial day `t`.
    fn floor(self, t: f64) -> f64 {
        let d = t.floor() as i64;
        match self {
            Unit::Day => d as f64,
            Unit::Month => {
                let (y, m, _) = civil_from_serial(d);
                serial_from_civil(y, m, 1) as f64
            }
            Unit::Year => {
                let (y, _, _) = civil_from_serial(d);
                serial_from_civil(y, 1, 1) as f64
            }
        }
    }

    /// The start of the next unit after the one holding `t`.
    fn next(self, t: f64) -> f64 {
        let d = t.floor() as i64;
        match self {
            Unit::Day => d.saturating_add(1) as f64,
            Unit::Month => {
                let (y, m, _) = civil_from_serial(d);
                let (y, m) = if m >= 12 {
                    (y.saturating_add(1), 1)
                } else {
                    (y, m + 1)
                };
                serial_from_civil(y, m, 1) as f64
            }
            Unit::Year => {
                let (y, _, _) = civil_from_serial(d);
                serial_from_civil(y.saturating_add(1), 1, 1) as f64
            }
        }
    }
}

/// What a line of the list is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    /// A category member at `level` (0: the first category field).
    Category { level: usize, collapsed: bool },
    /// A task: its row in the data.
    Task { row: usize },
}

/// One line of the list, top to bottom.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub kind: Kind,
    /// Indentation steps.
    pub level: usize,
    /// The task or category member's text.
    pub label: String,
    /// Start and end (OLE serial days); a task without an end is a
    /// milestone at its start.
    pub start: Option<f64>,
    pub end: Option<f64>,
    /// Share done, 0 to 1.
    pub progress: Option<f64>,
    /// Top of the line.
    pub y: f64,
}

/// The bound fields, as cell positions of the table's rows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Roles {
    pub task: Option<usize>,
    pub start: Option<usize>,
    pub end: Option<usize>,
    /// The MIT Gantt's `Duration`.
    pub duration: Option<usize>,
    pub progress: Option<usize>,
    pub cats: Vec<usize>,
    pub details: Vec<usize>,
}

impl Roles {
    /// The roles of `table`'s columns; `mit`: the MIT Gantt's role names.
    pub fn of(dv: &DataView, table: &TableData, mit: bool) -> Roles {
        let mut r = Roles::default();
        for (i, m) in table.columns.iter().enumerate() {
            let Some(meta) = dv.metadata.get(*m) else {
                continue;
            };
            if meta.hidden {
                continue;
            }
            for role in &meta.roles {
                match (role.to_ascii_lowercase().as_str(), mit) {
                    ("task", _) if r.task.is_none() => r.task = Some(i),
                    ("startdate", _) if r.start.is_none() => r.start = Some(i),
                    ("enddate", _) if r.end.is_none() => r.end = Some(i),
                    ("duration", true) if r.duration.is_none() => r.duration = Some(i),
                    ("progress", false) | ("completion", true) if r.progress.is_none() => {
                        r.progress = Some(i)
                    }
                    ("category", false) if r.cats.len() < MAX_CATS => r.cats.push(i),
                    ("parent", true) if r.cats.is_empty() => r.cats.push(i),
                    ("columns", false) if r.details.len() < MAX_COLUMNS => r.details.push(i),
                    _ => {}
                }
            }
        }
        r
    }
}

/// Where everything goes, in content-box pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub roles: Roles,
    /// The lines shown (collapsed categories hide their members), at most
    /// what fits.
    pub lines: Vec<Line>,
    /// Every line of the list, and those below the body (not drawn).
    pub total: usize,
    pub cut: usize,
    /// The bottom of the rows' area (the bottom axis below it).
    pub rows_bottom: f64,
    /// More lines than fit: the scroll bar.
    pub vbar: bool,
    /// The task column and each detail column.
    pub task_w: f64,
    pub detail_w: Vec<f64>,
    /// Left edge and width of the time line.
    pub chart_x: f64,
    pub chart_w: f64,
    /// Header band (column headers, axis labels on top) and axis labels at
    /// the bottom.
    pub header_h: f64,
    pub footer_h: f64,
    pub row_h: f64,
    pub bar_h: f64,
    /// The time line's first and last day (serials); `None` without dates.
    pub domain: Option<(f64, f64)>,
    /// Axis label levels, top first.
    pub units: Vec<Unit>,
    /// Labels on top and at the bottom.
    pub top: bool,
    pub bottom: bool,
    /// Time runs right to left.
    pub invert: bool,
}

impl Layout {
    /// The x of serial day `t`.
    pub fn x_of(&self, t: f64) -> f64 {
        let Some((lo, hi)) = self.domain else {
            return self.chart_x;
        };
        let k = (t - lo) / (hi - lo).max(1e-9);
        let k = if self.invert { 1.0 - k } else { k };
        self.chart_x + k * self.chart_w
    }

    /// The bar of a line: `(x, w)`, `None` for a milestone or a line
    /// without dates.
    pub fn bar(&self, l: &Line) -> Option<(f64, f64)> {
        let (s, e) = (l.start?, l.end?);
        if e <= s {
            return None;
        }
        let (a, b) = (self.x_of(s), self.x_of(e));
        let (a, b) = (a.min(b), a.max(b));
        Some((a, (b - a).max(2.0)))
    }

    /// The milestone of a task: its centre x (a task with a start and no
    /// end after it).
    pub fn milestone(&self, l: &Line) -> Option<f64> {
        if !matches!(l.kind, Kind::Task { .. }) {
            return None;
        }
        let s = l.start?;
        match l.end {
            Some(e) if e > s => None,
            _ => Some(self.x_of(s)),
        }
    }
}

fn flag(o: &PropLookup<'_>, object: &str, prop: &str, default: bool) -> bool {
    o.bool(object, prop).unwrap_or(default)
}

fn number(o: &PropLookup<'_>, object: &str, prop: &str, default: f64, lo: f64, hi: f64) -> f64 {
    o.number(object, prop)
        .filter(|n| n.is_finite())
        .map_or(default, |n| n.clamp(lo, hi))
}

fn word(o: &PropLookup<'_>, object: &str, prop: &str) -> String {
    o.text(object, prop)
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default()
}

/// `transparency` (percent) as an opacity.
fn alpha(o: &PropLookup<'_>, object: &str, prop: &str, default: f64) -> f64 {
    1.0 - number(o, object, prop, default, 0.0, 100.0) / 100.0
}

/// An ISO date or date/time (`2025-01-31`, `2025-01-31T12:00:00`) as an OLE
/// serial day; `None` for anything else.
fn iso_serial(s: &str) -> Option<f64> {
    let s = s.trim();
    let date = s.get(..10)?;
    let mut parts = date.split('-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: i64 = parts.next()?.parse().ok()?;
    let d: i64 = parts.next()?.parse().ok()?;
    if !(1..=9999).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let day = serial_from_civil(y, m, d);
    if civil_from_serial(day) != (y, m, d) {
        return None;
    }
    let mut t = day as f64;
    if let Some(time) = s.get(10..).and_then(|r| r.strip_prefix(['T', ' '])) {
        let mut hms = time.trim_end_matches('Z').split(':');
        let mut part = || {
            hms.next()
                .and_then(|x| x.trim().parse::<f64>().ok())
                .filter(|x| x.is_finite() && (0.0..=60.0).contains(x))
                .unwrap_or(0.0)
        };
        let (h, mi, sec) = (part(), part(), part());
        t += (h.min(24.0) * 3600.0 + mi * 60.0 + sec) / 86_400.0;
    }
    Some(t)
}

/// A date cell as an OLE serial day: a date, a number taken as a serial,
/// or ISO text.
pub fn serial(cell: &CellValue) -> Option<f64> {
    let t = match &cell.raw {
        Value::String(s) => iso_serial(s),
        Value::Boolean(_) => None,
        v => v.as_f64(),
    }?;
    (t.is_finite() && (SERIAL_MIN..=SERIAL_MAX).contains(&t)).then_some(t)
}

/// A progress cell as a share, 0 to 1.
fn share(cell: &CellValue) -> Option<f64> {
    match &cell.raw {
        Value::DateTime(_) | Value::Boolean(_) => None,
        v => v
            .as_f64()
            .filter(|p| p.is_finite())
            .map(|p| p.clamp(0.0, 1.0)),
    }
}

static BLANK_CELL: CellValue = CellValue {
    raw: Value::Blank,
    formatted: String::new(),
    format: None,
};

fn cell(table: &TableData, row: usize, col: Option<usize>) -> &CellValue {
    col.and_then(|c| table.rows.get(row).and_then(|r| r.get(c)))
        .unwrap_or(&BLANK_CELL)
}

/// A member's or task's text (`(Blank)` for BLANK).
fn label_of(cell: &CellValue) -> String {
    if cell.formatted.is_empty() {
        BLANK_LABEL.to_owned()
    } else {
        cell.formatted.clone()
    }
}

fn same(a: &CellValue, b: &CellValue) -> bool {
    a.raw == b.raw && a.formatted == b.formatted
}

/// The days of one unit of the MIT Gantt's `general.durationUnit`.
fn duration_unit(o: &PropLookup<'_>) -> f64 {
    match word(o, "general", "durationUnit").as_str() {
        "hour" => 1.0 / 24.0,
        "minute" => 1.0 / 1440.0,
        "second" => 1.0 / 86_400.0,
        _ => 1.0,
    }
}

/// A task's start and end: the end cell, else the start plus the duration.
fn task_dates(
    table: &TableData,
    roles: &Roles,
    row: usize,
    unit: f64,
) -> (Option<f64>, Option<f64>) {
    let start = serial(cell(table, row, roles.start));
    let end = match roles.end {
        Some(_) => serial(cell(table, row, roles.end)),
        None => start.and_then(|s| {
            let d = share_free(cell(table, row, roles.duration))?;
            let e = s + d * unit;
            (e.is_finite() && (SERIAL_MIN..=SERIAL_MAX).contains(&e)).then_some(e)
        }),
    };
    (start, end)
}

/// A number cell (not a date).
fn share_free(cell: &CellValue) -> Option<f64> {
    match &cell.raw {
        Value::DateTime(_) | Value::Boolean(_) | Value::String(_) => None,
        v => v.as_f64().filter(|x| x.is_finite()),
    }
}

/// The lines of the list: categories in the order of their first task, each
/// followed by its members unless collapsed; tasks in data order.
fn lines(table: &TableData, roles: &Roles, collapse: bool, unit: f64) -> Vec<Line> {
    let rows: Vec<usize> = (0..table.rows.len().min(MAX_ROWS)).collect();
    let mut out = Vec::new();
    group(table, roles, collapse, unit, &rows, 0, &mut out);
    out
}

fn group(
    table: &TableData,
    roles: &Roles,
    collapse: bool,
    unit: f64,
    rows: &[usize],
    level: usize,
    out: &mut Vec<Line>,
) {
    let Some(&col) = roles.cats.get(level) else {
        for &r in rows {
            let (start, end) = task_dates(table, roles, r, unit);
            out.push(Line {
                kind: Kind::Task { row: r },
                level,
                label: label_of(cell(table, r, roles.task)),
                start,
                end,
                progress: share(cell(table, r, roles.progress)),
                y: 0.0,
            });
        }
        return;
    };
    let mut members: Vec<(&CellValue, Vec<usize>)> = Vec::new();
    for &r in rows {
        let m = cell(table, r, Some(col));
        match members.iter_mut().find(|(x, _)| same(x, m)) {
            Some((_, list)) => list.push(r),
            None => members.push((m, vec![r])),
        }
    }
    for (m, list) in members {
        let mut start: Option<f64> = None;
        let mut end: Option<f64> = None;
        for &r in &list {
            let (s, e) = task_dates(table, roles, r, unit);
            if let Some(s) = s {
                start = Some(start.map_or(s, |a| a.min(s)));
            }
            if let Some(e) = e.or(s) {
                end = Some(end.map_or(e, |a| a.max(e)));
            }
        }
        out.push(Line {
            kind: Kind::Category {
                level,
                collapsed: collapse,
            },
            level,
            label: label_of(m),
            start,
            end,
            progress: None,
            y: 0.0,
        });
        if !collapse {
            group(table, roles, collapse, unit, &list, level + 1, out);
        }
    }
}

/// A fixed axis bound (`axis.start` / `axis.end`): a date, ISO text or a
/// serial.
fn bound(o: &PropLookup<'_>, prop: &str) -> Option<f64> {
    let v = o.value("axis", prop)?;
    let t = match literal(&v)? {
        LiteralValue::DateTime(s) => iso_serial(&s),
        LiteralValue::Text(s) => {
            let s = s.trim().trim_matches('\'');
            iso_serial(s).or_else(|| s.parse::<f64>().ok())
        }
        other => other.as_f64(),
    }?;
    (t.is_finite() && (SERIAL_MIN..=SERIAL_MAX).contains(&t)).then_some(t)
}

/// The auto-scaled unit for `span` days on `width` pixels.
fn auto_unit(span: f64, width: f64) -> Unit {
    let per_day = width / span.max(1e-9);
    if per_day >= 18.0 {
        Unit::Day
    } else if per_day * 30.44 >= MONTH_MIN_PX {
        Unit::Month
    } else {
        Unit::Year
    }
}

/// The layout of the Gantt formatted by `o` with the data `table` in a
/// content box of `w` × `h`; `mit`: the MIT Gantt.
pub fn layout(
    o: &PropLookup<'_>,
    dv: &DataView,
    table: &TableData,
    mit: bool,
    w: f64,
    h: f64,
) -> Layout {
    let roles = Roles::of(dv, table, mit);
    let unit = if mit { duration_unit(o) } else { 1.0 };
    let collapse = flag(o, "row", "isCollapsed", false);
    let all = lines(table, &roles, collapse, unit);
    // the task list: every column as wide as `defaultColumnWidth`, cut at
    // `columnPanel.width` when set
    let col_w = number(
        o,
        "columnHeaders",
        "defaultColumnWidth",
        COLUMN_W,
        10.0,
        2000.0,
    );
    let natural = col_w * (1 + roles.details.len()) as f64;
    let set_panel = if mit {
        if flag(o, "taskLabels", "show", true) {
            o.number("taskLabels", "width").or(Some(natural))
        } else {
            Some(0.0)
        }
    } else {
        o.number("columnPanel", "width")
    };
    let panel = match set_panel.filter(|p| p.is_finite()) {
        Some(p) => p.max(0.0).min(w),
        None => natural.min(w),
    };
    let task_w = col_w.min(panel);
    let mut room = panel - task_w;
    let detail_w: Vec<f64> = roles
        .details
        .iter()
        .map(|_| {
            let d = col_w.min(room.max(0.0));
            room -= d;
            d
        })
        .collect();
    let chart_x = panel + CHART_PAD;
    let mut chart_w = (w - chart_x - CHART_PAD).max(1.0);
    // the time line: every task's dates (collapsed ones too), or the fixed
    // bounds
    let mut lo: Option<f64> = None;
    let mut hi: Option<f64> = None;
    for r in 0..table.rows.len().min(MAX_ROWS) {
        let (s, e) = task_dates(table, &roles, r, unit);
        for t in [s, e].into_iter().flatten() {
            lo = Some(lo.map_or(t, |x| x.min(t)));
            hi = Some(hi.map_or(t, |x| x.max(t)));
        }
    }
    let auto = flag(o, "axis", "autoScale", true);
    let domain = match (bound(o, "start").or(lo), bound(o, "end").or(hi)) {
        (Some(a), Some(b)) if b > a => Some((a, b)),
        (Some(a), _) => Some((a, a + 1.0)),
        (None, Some(b)) => Some((b - 1.0, b)),
        (None, None) => None,
    };
    let units: Vec<Unit> = if auto {
        let span = domain.map_or(30.0, |(a, b)| (b - a).max(1.0));
        vec![auto_unit(span, chart_w)]
    } else {
        // the primary unit on the lower row, the secondary unit above it
        // (the primary again when unset or finer), one row with `none`
        let p = Unit::of(&word(o, "axis", "primaryUnit")).unwrap_or(Unit::Month);
        match word(o, "axis", "secondaryUnit").as_str() {
            "none" => vec![p],
            s => vec![Unit::of(s).map_or(p, |u| u.max(p)), p],
        }
    };
    let show_axis = flag(o, "axisTick", "show", true);
    let (top, bottom) = match word(o, "axis", "position").as_str() {
        "bottom" => (false, true),
        "both" => (true, true),
        _ => (true, false),
    };
    let (top, bottom) = (top && show_axis, bottom && show_axis);
    let levels = units.len() as f64 * LEVEL_H;
    let header_h = if top {
        levels
    } else if flag(o, "columnHeaders", "show", true) {
        LEVEL_H
    } else {
        0.0
    };
    let footer_h = if bottom { levels } else { 0.0 };
    let bar_h = number(o, "bar", "height", BAR_H, 2.0, 80.0);
    let value_px = value_pt(o, mit) * PX_PER_PT;
    let row_h = (bar_h + 7.0).max(value_px * 1.9).max(ROW_H).round();
    let rows_bottom = (h - footer_h).max(header_h);
    let fit = ((rows_bottom - header_h + 0.5) / row_h).floor().max(0.0) as usize;
    let total = all.len();
    let vbar = total > fit && fit > 0;
    if vbar {
        chart_w = (chart_w - SCROLL_W).max(1.0);
    }
    let mut shown: Vec<Line> = all.into_iter().take(fit).collect();
    for (k, l) in shown.iter_mut().enumerate() {
        l.y = header_h + k as f64 * row_h;
    }
    let cut = total.saturating_sub(shown.len());
    Layout {
        roles,
        lines: shown,
        total,
        cut,
        rows_bottom,
        vbar,
        task_w,
        detail_w,
        chart_x,
        chart_w,
        header_h,
        footer_h,
        row_h,
        bar_h,
        domain,
        units,
        top,
        bottom,
        invert: flag(o, "axis", "invertAxis", false),
    }
}

/// The list's text size in points.
fn value_pt(o: &PropLookup<'_>, mit: bool) -> f64 {
    let object = if mit { "taskLabels" } else { "columnValue" };
    number(o, object, "fontSize", 9.0, 5.0, 40.0)
}

/// The ticks of `unit` in the time line: (start serial, label).
fn ticks(
    lay: &Layout,
    unit: Unit,
    o: &PropLookup<'_>,
    culture: &str,
    single: bool,
) -> Vec<(f64, String)> {
    let Some((lo, hi)) = lay.domain else {
        return Vec::new();
    };
    let prop = match unit {
        Unit::Day => "formatDay",
        Unit::Month => "formatMonth",
        Unit::Year => "formatYear",
    };
    let own = o.text("axis", prop).filter(|s| !s.trim().is_empty());
    let mut out = Vec::new();
    let mut t = unit.floor(lo);
    let mut first = true;
    while t < hi && out.len() < MAX_TICKS {
        let (_, _, d) = civil_from_serial(t as i64);
        let format = match (&own, unit) {
            (Some(f), _) => f.as_str(),
            (None, Unit::Year) => "yyyy",
            (None, Unit::Month) => "MMM",
            (None, Unit::Day) if single && (first || d == 1) => "d MMM",
            (None, Unit::Day) => "d",
        };
        let label = Value::from_oadate(t)
            .map(|v| pbi_dax::format_value(&v, Some(format), culture))
            .unwrap_or_default();
        out.push((t, label));
        first = false;
        let n = unit.next(t);
        if n <= t {
            break;
        }
        t = n;
    }
    out
}

/// The text style of a formatting object's font properties.
fn font(ctx: &VisualCtx<'_>, o: &PropLookup<'_>, object: &str, pt: f64, color: Color) -> TextStyle {
    // the first family of a CSS-style list ("'Segoe UI', wf_segoe-ui_normal")
    let family = o
        .text(object, "fontFamily")
        .and_then(|s| {
            s.split(',')
                .next()
                .map(|f| f.trim().trim_matches(['\'', '"']).to_owned())
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| ctx.theme.text_class("label").family);
    let mut style = TextStyle::new(family, pt, color);
    if flag(o, object, "bold", false) {
        style = style.bold();
    }
    style.italic = flag(o, object, "italic", false);
    style
}

fn dash_of(style: &str, width: f64) -> Vec<f64> {
    match style {
        "dashed" => vec![width * 4.0, width * 3.0],
        "dotted" => vec![width, width * 2.0],
        _ => Vec::new(),
    }
}

fn polygon(g: &mut Group, points: &[(f64, f64)], fill: Option<Paint>, stroke: Option<Stroke>) {
    let mut pb = PathBuilder::new();
    for (i, (x, y)) in points.iter().enumerate() {
        if i == 0 {
            pb.move_to(*x, *y);
        } else {
            pb.line_to(*x, *y);
        }
    }
    pb.close();
    let mut node = PathNode::new(pb.build());
    node.fill = fill;
    node.stroke = stroke;
    g.push(node);
}

/// The expand/collapse icon of a category row
/// (`row.expandCollapseToggleType`: 0 chevron, 1 plus/minus, 2 caret).
fn toggle_icon(g: &mut Group, kind: u8, x: f64, cy: f64, open: bool, c: Color) {
    let s = 3.5;
    let cx = x + ICON_W / 2.0 - 2.0;
    match kind {
        1 => {
            g.push(
                RectNode::new(Rect::new(cx - s, cy - s, 2.0 * s, 2.0 * s))
                    .stroke(Stroke::new(c, 1.0)),
            );
            g.line(cx - s + 1.5, cy, cx + s - 1.5, cy, Stroke::new(c, 1.0));
            if !open {
                g.line(cx, cy - s + 1.5, cx, cy + s - 1.5, Stroke::new(c, 1.0));
            }
        }
        2 => {
            let pts = if open {
                [
                    (cx - s, cy - s / 2.0),
                    (cx + s, cy - s / 2.0),
                    (cx, cy + s / 2.0 + 1.0),
                ]
            } else {
                [
                    (cx - s / 2.0, cy - s),
                    (cx - s / 2.0, cy + s),
                    (cx + s / 2.0 + 1.0, cy),
                ]
            };
            polygon(g, &pts, Some(Paint::solid(c)), None);
        }
        _ => {
            let pts = if open {
                [
                    (cx - s, cy - s / 2.0),
                    (cx, cy + s / 2.0),
                    (cx + s, cy - s / 2.0),
                ]
            } else {
                [
                    (cx - s / 2.0, cy - s),
                    (cx + s / 2.0, cy),
                    (cx - s / 2.0, cy + s),
                ]
            };
            polyline(g, &pts, Stroke::new(c, 1.3));
        }
    }
}

/// A milestone shape centred on `(cx, cy)` of size `s`.
fn milestone_shape(
    g: &mut Group,
    shape: &str,
    cx: f64,
    cy: f64,
    s: f64,
    fill: Paint,
    line: Option<Stroke>,
) {
    let r = s / 2.0;
    let pts: Vec<(f64, f64)> = match shape {
        "circle" => {
            let mut node = RectNode::new(Rect::new(cx - r, cy - r, s, s))
                .radius(r)
                .fill(fill);
            node.stroke = line;
            g.push(node);
            return;
        }
        "square" => vec![
            (cx - r, cy - r),
            (cx + r, cy - r),
            (cx + r, cy + r),
            (cx - r, cy + r),
        ],
        "triangle" => vec![(cx, cy - r), (cx + r, cy + r), (cx - r, cy + r)],
        _ => vec![(cx, cy - r), (cx + r, cy), (cx, cy + r), (cx - r, cy)],
    };
    polygon(g, &pts, Some(fill), line);
}

/// A shape object's border (`bar`, `milestone`, `progress`), when shown.
fn border(o: &PropLookup<'_>, object: &str, fill: Color, fg: Color) -> Option<Stroke> {
    if !flag(o, object, "borderShow", false) {
        return None;
    }
    let c = if flag(o, object, "borderColorMatchFill", false) {
        fill
    } else {
        o.color(object, "borderColor").unwrap_or(fg)
    };
    let a = alpha(o, object, "borderTransparency", 0.0);
    Some(Stroke::new(c, number(o, object, "borderWidth", 1.0, 0.0, 20.0)).with_opacity(a))
}

/// The fill of `milestone` or `progress`: its own colour unless switched
/// off (a colour set without the switch applies too).
fn shape_color(o: &PropLookup<'_>, object: &str, base: Color) -> Color {
    if flag(o, object, "customizeColor", true) {
        o.color(object, "color").unwrap_or(base)
    } else {
        base
    }
}

/// Renders the Gantt (see the module docs).
pub fn render(ctx: &VisualCtx<'_>) -> Option<Group> {
    let c = ctx.frame.content;
    if c.width <= 1.0 || c.height <= 1.0 {
        return None;
    }
    let dv = data_view(ctx)?;
    let Some(table) = dv.table.as_ref() else {
        return Some(no_data(ctx));
    };
    let o = ctx.theme.visual(ctx.visual).objects();
    let mit = ctx.visual.visual_type.starts_with(MIT_GANTT);
    let lay = layout(&o, dv, table, mit, c.width, c.height);
    if lay.roles.task.is_none() || lay.total == 0 {
        return Some(no_data(ctx));
    }
    let mut body = Group::new()
        .with_transform(Transform::translate(c.x, c.y))
        .with_clip(Clip::rect(Rect::new(0.0, 0.0, c.width, c.height)));
    draw(&mut body, ctx, &o, dv, table, &lay, mit, c.width, c.height);
    let mut g = Group::new().with_class("pbi-gantt");
    g.push(body);
    Some(g)
}

#[allow(clippy::too_many_arguments)]
fn draw(
    g: &mut Group,
    ctx: &VisualCtx<'_>,
    o: &PropLookup<'_>,
    dv: &DataView,
    table: &TableData,
    lay: &Layout,
    mit: bool,
    w: f64,
    h: f64,
) {
    let fg = ctx.theme.foreground();
    let fg2 = ctx
        .theme
        .named_color("foregroundNeutralSecondary")
        .unwrap_or(SECONDARY);
    let culture = dv.culture();
    let rows_end = lay
        .lines
        .last()
        .map_or(lay.header_h, |l| l.y + lay.row_h)
        .min(lay.rows_bottom);
    let value_object = if mit { "taskLabels" } else { "columnValue" };
    let ink = o
        .color(value_object, if mit { "fill" } else { "color" })
        .unwrap_or(fg);
    let head_ink = o.color("columnHeaders", "color").unwrap_or(fg);
    let tick_ink = o.color("axisTick", "color").unwrap_or(fg2);
    let grid = o.color("axis", "gridlineColor").unwrap_or(GRID);
    let indent = number(o, "row", "steppedLayoutIndentation", INDENT, 0.0, 100.0);
    let toggle = number(o, "row", "expandCollapseToggleType", 0.0, 0.0, 2.0).round() as u8;
    let icon_ink = o.color("row", "expandCollapseIconColor").unwrap_or(fg2);
    let base = o
        .color("row", "color")
        .unwrap_or_else(|| ctx.theme.data_color(0));

    // the column headers' band
    if lay.header_h > 0.0
        && let Some(bg) = o.color("columnHeaders", "backgroundColor")
    {
        let a = alpha(o, "columnHeaders", "backgroundTransparency", 0.0);
        g.rect(
            Rect::new(0.0, 0.0, lay.chart_x, lay.header_h),
            Some(Paint::new(bg, a)),
            None,
        );
    }
    // category backgrounds: the row colour, lighter at each level
    if flag(o, "row", "backgroundShow", true) {
        let custom = flag(o, "row", "backgroundCustomizeColor", true);
        for l in &lay.lines {
            let Kind::Category { level, .. } = l.kind else {
                continue;
            };
            let paint = match o.color("row", "backgroundColor") {
                Some(c) if custom => Paint::new(c, alpha(o, "row", "backgroundTransparency", 70.0)),
                _ => {
                    // the cascade ends at the deepest level
                    let k = MAX_CATS
                        .saturating_sub(lay.roles.cats.len().clamp(1, MAX_CATS))
                        .saturating_add(level);
                    let t = CATEGORY_TRANSPARENCY.get(k).copied().unwrap_or(0.9);
                    Paint::new(base, 1.0 - t)
                }
            };
            g.rect(Rect::new(0.0, l.y, w, lay.row_h), Some(paint), None);
        }
    }
    // shaded week days (where a day is at least 2 px wide)
    let (shade_object, shade_show, shade_color) = if mit {
        ("daysOff", "show", "fill")
    } else {
        ("axis", "shadingShow", "shadingColor")
    };
    if flag(o, shade_object, shade_show, false)
        && let Some((lo, hi)) = lay.domain
    {
        let day_w = lay.chart_w / (hi - lo).max(1e-9);
        if day_w >= 2.0 {
            let paint = Paint::new(
                o.color(shade_object, shade_color).unwrap_or(BAND),
                alpha(o, "axis", "shadingTransparency", 0.0),
            );
            let mut t = lo.floor();
            let mut n = 0;
            while t < hi && n < MAX_TICKS * 4 {
                // 0: Sunday, 6: Saturday (serial 0 is a Saturday)
                let wd = (t as i64 + 6).rem_euclid(7);
                if wd == 0 || wd == 6 {
                    let (x0, x1) = (lay.x_of(t.max(lo)), lay.x_of((t + 1.0).min(hi)));
                    g.rect(
                        Rect::new(
                            x0.min(x1),
                            lay.header_h,
                            (x1 - x0).abs(),
                            rows_end - lay.header_h,
                        ),
                        Some(paint),
                        None,
                    );
                }
                t += 1.0;
                n += 1;
            }
        }
    }
    // gridlines at the finest level's units
    let grid_show = if mit {
        flag(o, "general", "displayGridLines", true)
    } else {
        flag(o, "axis", "gridlineShow", true)
    };
    if grid_show && let Some(u) = lay.units.last().copied() {
        let width = number(o, "axis", "gridlineThickness", 1.0, 0.0, 10.0);
        let stroke = Stroke::new(grid, width)
            .with_opacity(alpha(o, "axis", "gridlineTransparency", 0.0))
            .with_dash(dash_of(&word(o, "axis", "gridlineStyle"), width));
        let ts = ticks(lay, u, o, culture, lay.units.len() == 1);
        // too dense: every k-th
        let step = (ts.len() as f64 * 4.0 / lay.chart_w.max(1.0))
            .ceil()
            .max(1.0) as usize;
        let lo = lay.domain.map_or(f64::MIN, |d| d.0);
        for (t, _) in ts.iter().step_by(step) {
            if *t < lo {
                continue;
            }
            let x = lay.x_of(*t);
            g.line(x, lay.header_h, x, rows_end, stroke.clone());
        }
    }
    // row dividers
    if flag(o, "row", "dividerShow", true) {
        let width = number(o, "row", "dividerWidth", 1.0, 0.0, 10.0);
        let stroke = Stroke::new(o.color("row", "dividerColor").unwrap_or(GRID), width)
            .with_opacity(alpha(o, "row", "dividerTransparency", 0.0))
            .with_dash(dash_of(&word(o, "row", "dividerStyle"), width));
        for l in &lay.lines {
            let y = l.y + lay.row_h - width / 2.0;
            g.line(0.0, y, w, y, stroke.clone());
        }
    }
    // the separators of the task list and the axis band
    if lay.chart_x > 0.0 {
        g.line(
            lay.chart_x - 0.5,
            0.0,
            lay.chart_x - 0.5,
            lay.rows_bottom,
            Stroke::new(GRID, 1.0),
        );
    }
    if lay.header_h > 0.0 {
        g.line(
            0.0,
            lay.header_h - 0.5,
            w,
            lay.header_h - 0.5,
            Stroke::new(GRID, 1.0),
        );
    }
    // column headers
    if flag(o, "columnHeaders", "show", true) && lay.header_h > 0.0 {
        let pt = number(o, "columnHeaders", "fontSize", 12.0, 5.0, 40.0);
        let mut style = font(ctx, o, "columnHeaders", pt, head_ink);
        if style.weight < 600 {
            style = style.with_weight(600);
        }
        let y = lay.header_h - LEVEL_H / 2.0;
        let mut x = 0.0;
        let heads = lay.roles.task.into_iter().zip([lay.task_w]).chain(
            lay.roles
                .details
                .iter()
                .copied()
                .zip(lay.detail_w.iter().copied()),
        );
        for (c, cw) in heads {
            let name = table
                .columns
                .get(c)
                .and_then(|m| dv.metadata.get(*m))
                .map(|m| m.display_name.as_str())
                .unwrap_or("");
            let s = ellipsize(ctx.fonts, name, &style, (cw - 2.0 * PAD).max(0.0));
            if !s.is_empty() && cw > 2.0 * PAD {
                central(g, x + PAD, y, s, &style, TextAnchor::Start);
            }
            x += cw;
        }
    }
    // axis labels
    let tick_pt = number(o, "axisTick", "fontSize", 12.0, 5.0, 40.0);
    let tick_style = font(ctx, o, "axisTick", tick_pt, tick_ink);
    // one auto-scaled row of days names the month with the first day and
    // each 1st
    let single = lay.units.len() == 1 && flag(o, "axis", "autoScale", true);
    if let Some((lo, hi)) = lay.domain {
        for (k, u) in lay.units.iter().enumerate() {
            let ts = ticks(lay, *u, o, culture, single);
            let mut bands = Vec::new();
            if lay.top {
                bands.push(k as f64 * LEVEL_H);
            }
            if lay.bottom {
                bands.push(h - lay.footer_h + k as f64 * LEVEL_H);
            }
            for by in bands {
                for (t, s) in &ts {
                    let x = lay.x_of(t.max(lo));
                    if k + 1 < lay.units.len() && lay.units.get(k + 1) != Some(u) {
                        // an upper level: its boundaries across the band
                        g.line(x, by, x, by + LEVEL_H, Stroke::new(GRID, 1.0));
                    }
                    let end = lay.x_of(u.next(*t).min(hi));
                    let (x0, x1) = (x.min(end), x.max(end));
                    // a unit narrower than MIN_LABEL_UNIT has no label; the
                    // partial first and last units are judged on their whole
                    // width
                    let whole = (lay.x_of(u.next(*t)) - lay.x_of(*t)).abs();
                    if whole < MIN_LABEL_UNIT {
                        continue;
                    }
                    let s = ellipsize(ctx.fonts, s, &tick_style, (x1 - x0 - LABEL_MARGIN).max(0.0));
                    if s.is_empty() {
                        continue;
                    }
                    central(
                        g,
                        (x0 + x1) / 2.0,
                        by + LEVEL_H / 2.0,
                        s,
                        &tick_style,
                        TextAnchor::Middle,
                    );
                }
            }
        }
    }
    // the lines: labels, details, bars, milestones, progress
    let value_style = font(ctx, o, value_object, value_pt(o, mit), ink);
    let bar_show = flag(o, "bar", "show", true);
    let ms_show = flag(o, "milestone", "show", true);
    let pr_show = if mit {
        flag(o, "taskCompletion", "show", true)
    } else {
        flag(o, "progress", "show", true)
    } && lay.roles.progress.is_some();
    let radius = number(o, "bar", "cornerRadius", 2.0, 0.0, 40.0);
    let bar_a = alpha(o, "bar", "transparency", 0.0);
    let pr_a = alpha(o, "progress", "transparency", PROGRESS_TRANSPARENCY);
    let pr_rel = number(o, "progress", "relativeHeight", 100.0, 1.0, 100.0) / 100.0;
    let pr_radius = number(o, "progress", "cornerRadius", radius, 0.0, 40.0);
    let ms_size = number(o, "milestone", "size", lay.bar_h, 2.0, 80.0);
    let ms_a = alpha(o, "milestone", "transparency", 0.0);
    let ms_shape = word(o, "milestone", "shape");
    let bar_fill = if mit {
        o.color("taskConfig", "fill").unwrap_or(base)
    } else if flag(o, "bar", "customizeColor", false) {
        o.color("bar", "color").unwrap_or(base)
    } else {
        base
    };
    let (cx0, cx1) = (lay.chart_x, lay.chart_x + lay.chart_w);
    for l in &lay.lines {
        let cy = l.y + lay.row_h / 2.0;
        let is_cat = matches!(l.kind, Kind::Category { .. });
        // the label, indented, with its icon
        let x = PAD + l.level as f64 * indent;
        let lx = if let Kind::Category { collapsed, .. } = l.kind {
            toggle_icon(g, toggle, x, cy, !collapsed, icon_ink);
            x + ICON_W
        } else if lay.roles.cats.is_empty() {
            x
        } else {
            x + ICON_W
        };
        let style = if is_cat {
            value_style.clone().with_weight(600)
        } else {
            value_style.clone()
        };
        let s = ellipsize(
            ctx.fonts,
            &l.label,
            &style,
            (lay.task_w - lx - PAD).max(0.0),
        );
        if !s.is_empty() && lay.task_w - lx - PAD > 0.0 {
            central(g, lx, cy, s, &style, TextAnchor::Start);
        }
        // a task's detail values
        if let Kind::Task { row } = l.kind {
            let mut dx = lay.task_w;
            for (c, cw) in lay.roles.details.iter().zip(&lay.detail_w) {
                let value = cell(table, row, Some(*c));
                let numeric = matches!(
                    value.raw,
                    Value::Integer(_) | Value::Double(_) | Value::Decimal(_)
                );
                let s = ellipsize(
                    ctx.fonts,
                    &value.formatted,
                    &value_style,
                    (cw - 2.0 * PAD).max(0.0),
                );
                if !s.is_empty() && *cw > 2.0 * PAD {
                    let (tx, anchor) = match word(o, "columnValue", "horizontalAlignment").as_str()
                    {
                        "center" => (dx + cw / 2.0, TextAnchor::Middle),
                        "right" => (dx + cw - PAD, TextAnchor::End),
                        "left" => (dx + PAD, TextAnchor::Start),
                        _ if numeric => (dx + cw - PAD, TextAnchor::End),
                        _ => (dx + PAD, TextAnchor::Start),
                    };
                    central(g, tx, cy, s, &value_style, anchor);
                }
                dx += cw;
            }
        }
        // the bar, clipped to the time line (a category has no bar)
        if bar_show
            && !is_cat
            && let Some((bx, bw)) = lay.bar(l)
        {
            let (x0, x1) = (bx.max(cx0), (bx + bw).min(cx1));
            if x1 > x0 {
                let mut node =
                    RectNode::new(Rect::new(x0, cy - lay.bar_h / 2.0, x1 - x0, lay.bar_h))
                        .radius(radius)
                        .fill(Paint::new(bar_fill, bar_a));
                node.stroke = border(o, "bar", bar_fill, fg);
                g.push(node);
                if pr_show && let Some(p) = l.progress.filter(|p| *p > 0.0) {
                    // done: a veil over the bar's start, white unless the
                    // progress has its own colour
                    let pf = shape_color(o, "progress", WHITE);
                    let ph = lay.bar_h * pr_rel;
                    let pw = bw * p;
                    let (p0, p1) = if lay.invert {
                        (bx + bw - pw, bx + bw)
                    } else {
                        (bx, bx + pw)
                    };
                    let (p0, p1) = (p0.max(cx0), p1.min(cx1));
                    if p1 > p0 {
                        let mut node = RectNode::new(Rect::new(p0, cy - ph / 2.0, p1 - p0, ph))
                            .radius(pr_radius)
                            .fill(Paint::new(pf, pr_a));
                        node.stroke = border(o, "progress", pf, fg);
                        g.push(node);
                    }
                }
            }
        }
        if ms_show
            && let Some(mx) = lay.milestone(l)
            && mx >= cx0
            && mx <= cx1
        {
            let fill = shape_color(o, "milestone", bar_fill);
            milestone_shape(
                g,
                &ms_shape,
                mx,
                cy,
                ms_size,
                Paint::new(fill, ms_a),
                border(o, "milestone", fill, fg),
            );
        }
    }
    // the rows' scroll bar: the share of the list shown, at its top
    if lay.vbar {
        let (x, y0) = (lay.chart_x + lay.chart_w, lay.header_h);
        let len = (lay.rows_bottom - y0).max(0.0);
        let total = lay.total.max(1) as f64;
        let tl = (len * lay.lines.len() as f64 / total).max(12.0_f64.min(len));
        g.rect(
            Rect::new(x, y0, SCROLL_W, len),
            Some(Paint::solid(BAND)),
            None,
        );
        g.push(
            RectNode::new(Rect::new(x + 1.5, y0, SCROLL_W - 3.0, tl))
                .radius(2.5)
                .fill(Paint::solid(THUMB)),
        );
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use crate::dataview::{ColumnMeta, FieldRef, FieldRefKind};
    use crate::theme::ThemeResolver;
    use pbi_model::Visual;
    use serde_json::json;

    fn meta(role: &str, name: &str, measure: bool) -> ColumnMeta {
        ColumnMeta {
            roles: vec![role.to_owned()],
            query_ref: format!("Plan.{name}"),
            display_name: name.to_owned(),
            source: FieldRef {
                kind: if measure {
                    FieldRefKind::Measure
                } else {
                    FieldRefKind::Column
                },
                entity: Some("Plan".to_owned()),
                property: Some(name.to_owned()),
                aggregation: None,
                hierarchy: None,
                source_name: format!("Plan[{name}]"),
            },
            is_measure: measure,
            format_string: None,
            data_type: None,
            expression: None,
            sort: None,
            sort_order: None,
            hidden: false,
        }
    }

    fn date(y: i64, m: i64, d: i64) -> CellValue {
        let v = Value::from_oadate(serial_from_civil(y, m, d) as f64).unwrap();
        CellValue::new(v, format!("{m}/{d}/{y}"))
    }

    fn text(s: &str) -> CellValue {
        CellValue::new(Value::String(s.into()), s)
    }

    fn num(x: f64) -> CellValue {
        CellValue::new(Value::Double(x), format!("{x}"))
    }

    /// Phases Build (Design, Code) and Launch (Review: a milestone, Ship).
    fn plan() -> DataView {
        let metadata = vec![
            meta("Category", "Phase", false),
            meta("Task", "Task", false),
            meta("StartDate", "Start", false),
            meta("EndDate", "End", false),
            meta("Progress", "Done", true),
            meta("Columns", "Owner", false),
        ];
        let row = |p: &str, t: &str, s: CellValue, e: CellValue, d: CellValue, o: &str| {
            vec![text(p), text(t), s, e, d, text(o)]
        };
        let rows = vec![
            row(
                "Build",
                "Design",
                date(2025, 1, 6),
                date(2025, 1, 31),
                num(1.0),
                "Ann",
            ),
            row(
                "Build",
                "Code",
                date(2025, 2, 3),
                date(2025, 3, 28),
                num(0.4),
                "Bob",
            ),
            row(
                "Launch",
                "Review",
                date(2025, 4, 1),
                CellValue::blank(),
                CellValue::blank(),
                "Ann",
            ),
            row(
                "Launch",
                "Ship",
                date(2025, 4, 7),
                date(2025, 4, 30),
                num(0.0),
                "Cy",
            ),
        ];
        DataView {
            metadata,
            table: Some(TableData {
                columns: (0..6).collect(),
                rows,
                ..TableData::default()
            }),
            ..DataView::default()
        }
    }

    fn visual(kind: &str, objects: serde_json::Value) -> Visual {
        Visual {
            name: "g".to_owned(),
            visual_type: kind.to_owned(),
            objects,
            ..Visual::default()
        }
    }

    fn lay_of(objects: serde_json::Value, dv: &DataView, w: f64, h: f64) -> Layout {
        let theme = ThemeResolver::default();
        let v = visual("ganttChart", objects);
        let o = theme.visual(&v).objects();
        layout(&o, dv, dv.table.as_ref().unwrap(), false, w, h)
    }

    fn lit(raw: &str) -> serde_json::Value {
        json!({"expr": {"Literal": {"Value": raw}}})
    }

    #[test]
    fn recognizes_the_built_in_and_the_mit_gantt() {
        assert!(handles("ganttChart"));
        assert!(handles("Gantt1448688115699"));
        assert!(handles("Gantt1448688115699_v2"));
        assert!(!handles("gantt"));
        assert!(!handles("tableEx"));
    }

    #[test]
    fn lines_bars_and_milestones() {
        let dv = plan();
        let lay = lay_of(json!({}), &dv, 900.0, 300.0);
        let kinds: Vec<(&str, usize)> = lay
            .lines
            .iter()
            .map(|l| (l.label.as_str(), l.level))
            .collect();
        assert_eq!(
            kinds,
            [
                ("Build", 0),
                ("Design", 1),
                ("Code", 1),
                ("Launch", 0),
                ("Review", 1),
                ("Ship", 1)
            ]
        );
        // a category spans its tasks
        let build = &lay.lines[0];
        assert_eq!(build.start, Some(serial_from_civil(2025, 1, 6) as f64));
        assert_eq!(build.end, Some(serial_from_civil(2025, 3, 28) as f64));
        // the time line runs from the first start to the last end
        let lo = serial_from_civil(2025, 1, 6) as f64;
        let hi = serial_from_civil(2025, 4, 30) as f64;
        assert_eq!(lay.domain, Some((lo, hi)));
        assert_eq!(lay.units, [Unit::Month]);
        // one task column and one detail column of 200 px
        assert_eq!(lay.task_w, 200.0);
        assert_eq!(lay.detail_w, [200.0]);
        assert_eq!(lay.chart_x, 410.0);
        assert_eq!(lay.chart_w, 480.0);
        // rows: the bar plus 7 px, or 1.9 times the 9 pt list text (23 px)
        assert_eq!((lay.header_h, lay.row_h), (22.0, 23.0));
        assert_eq!(lay.lines[2].y, 22.0 + 2.0 * 23.0);
        // bars from start to end; a milestone for the task without an end
        let (bx, bw) = lay.bar(&lay.lines[1]).unwrap();
        assert!((bx - 410.0).abs() < 1e-9);
        let span = hi - lo;
        assert!((bw - 25.0 / span * 480.0).abs() < 1e-9);
        assert_eq!(lay.bar(&lay.lines[4]), None);
        let mx = lay.milestone(&lay.lines[4]).unwrap();
        let review = serial_from_civil(2025, 4, 1) as f64;
        assert!((mx - (410.0 + (review - lo) / span * 480.0)).abs() < 1e-9);
        assert_eq!(lay.milestone(&lay.lines[0]), None);
        assert_eq!(lay.lines[1].progress, Some(1.0));
        assert_eq!(lay.lines[4].progress, None);
        assert!(!lay.vbar);
        assert_eq!(lay.cut, 0);
    }

    #[test]
    fn collapsed_categories_hide_their_tasks() {
        let dv = plan();
        let lay = lay_of(
            json!({"row": [{"properties": {"isCollapsed": lit("true")}}]}),
            &dv,
            900.0,
            300.0,
        );
        let labels: Vec<&str> = lay.lines.iter().map(|l| l.label.as_str()).collect();
        assert_eq!(labels, ["Build", "Launch"]);
        assert!(matches!(
            lay.lines[0].kind,
            Kind::Category {
                collapsed: true,
                ..
            }
        ));
        // the time line still covers every task
        assert_eq!(
            lay.domain.map(|d| d.1),
            Some(serial_from_civil(2025, 4, 30) as f64)
        );
    }

    #[test]
    fn units_bounds_and_inversion_follow_the_axis_object() {
        let dv = plan();
        let lay = lay_of(
            json!({"axis": [{"properties": {
                "autoScale": lit("false"),
                "primaryUnit": lit("'day'"),
                "secondaryUnit": lit("'month'"),
                "start": lit("datetime'2025-01-01T00:00:00'"),
                "end": lit("'2025-06-30'"),
                "invertAxis": lit("true"),
                "position": lit("'both'")
            }}]}),
            &dv,
            900.0,
            300.0,
        );
        assert_eq!(lay.units, [Unit::Month, Unit::Day]);
        let lo = serial_from_civil(2025, 1, 1) as f64;
        let hi = serial_from_civil(2025, 6, 30) as f64;
        assert_eq!(lay.domain, Some((lo, hi)));
        assert!(lay.invert);
        assert_eq!(lay.x_of(lo), lay.chart_x + lay.chart_w);
        assert_eq!((lay.top, lay.bottom), (true, true));
        assert_eq!((lay.header_h, lay.footer_h), (44.0, 44.0));
        // `none` keeps one row; a finer secondary unit is the primary again
        let one = lay_of(
            json!({"axis": [{"properties": {"autoScale": lit("false"), "primaryUnit": lit("'year'"), "secondaryUnit": lit("'none'")}}]}),
            &dv,
            900.0,
            300.0,
        );
        assert_eq!(one.units, [Unit::Year]);
        let finer = lay_of(
            json!({"axis": [{"properties": {"autoScale": lit("false"), "primaryUnit": lit("'month'"), "secondaryUnit": lit("'day'")}}]}),
            &dv,
            900.0,
            300.0,
        );
        assert_eq!(finer.units, [Unit::Month, Unit::Month]);
    }

    #[test]
    fn column_widths_and_the_panel() {
        let dv = plan();
        let lay = lay_of(
            json!({"columnHeaders": [{"properties": {"defaultColumnWidth": lit("92D")}}]}),
            &dv,
            900.0,
            300.0,
        );
        assert_eq!((lay.task_w, lay.detail_w.clone()), (92.0, vec![92.0]));
        assert_eq!(lay.chart_x, 194.0);
        // the panel cuts the columns
        let cut = lay_of(
            json!({"columnPanel": [{"properties": {"width": lit("250D")}}]}),
            &dv,
            900.0,
            300.0,
        );
        assert_eq!((cut.task_w, cut.detail_w.clone()), (200.0, vec![50.0]));
        assert_eq!(cut.chart_x, 260.0);
    }

    #[test]
    fn auto_scale_switches_units_by_pixels_per_month() {
        assert_eq!(auto_unit(30.0, 600.0), Unit::Day);
        assert_eq!(auto_unit(365.0, 12.0 * 46.0), Unit::Month);
        assert_eq!(auto_unit(365.0, 12.0 * 44.0), Unit::Year);
    }

    #[test]
    fn too_many_lines_get_a_scroll_bar() {
        let dv = plan();
        let lay = lay_of(json!({}), &dv, 900.0, 100.0);
        // 78 px of rows: three lines of 22 px
        assert_eq!(lay.lines.len(), 3);
        assert_eq!((lay.total, lay.cut), (6, 3));
        assert!(lay.vbar);
        assert_eq!(lay.chart_w, 480.0 - SCROLL_W);
    }

    #[test]
    fn mit_gantt_roles_and_durations() {
        let metadata = vec![
            meta("Parent", "Phase", false),
            meta("Task", "Task", false),
            meta("StartDate", "Start", false),
            meta("Duration", "Days", true),
            meta("Completion", "Done", true),
            meta("Legend", "Owner", false),
        ];
        let rows = vec![
            vec![
                text("Build"),
                text("Design"),
                date(2025, 1, 6),
                num(10.0),
                num(0.5),
                text("Ann"),
            ],
            vec![
                text("Build"),
                text("Code"),
                date(2025, 1, 20),
                num(5.0),
                num(0.0),
                text("Bob"),
            ],
        ];
        let dv = DataView {
            metadata,
            table: Some(TableData {
                columns: (0..6).collect(),
                rows,
                ..TableData::default()
            }),
            ..DataView::default()
        };
        let theme = ThemeResolver::default();
        let v = visual(
            "Gantt1448688115699",
            json!({"general": [{"properties": {"durationUnit": lit("'hour'")}}]}),
        );
        let o = theme.visual(&v).objects();
        let lay = layout(&o, &dv, dv.table.as_ref().unwrap(), true, 900.0, 300.0);
        assert_eq!(lay.roles.cats, [0]);
        assert_eq!(lay.roles.task, Some(1));
        assert_eq!(lay.roles.duration, Some(3));
        assert_eq!(lay.roles.progress, Some(4));
        assert!(lay.roles.details.is_empty());
        let design = &lay.lines[1];
        let s = serial_from_civil(2025, 1, 6) as f64;
        assert_eq!(design.start, Some(s));
        assert!((design.end.unwrap() - (s + 10.0 / 24.0)).abs() < 1e-9);
        assert_eq!(design.progress, Some(0.5));
        // the task list has no detail columns: one 200 px column
        assert_eq!(lay.chart_x, 210.0);
    }

    #[test]
    fn serials_from_dates_numbers_and_text() {
        assert_eq!(serial(&date(2025, 1, 6)), Some(45663.0));
        assert_eq!(serial(&num(45663.0)), Some(45663.0));
        assert_eq!(serial(&text("2025-01-06")), Some(45663.0));
        assert_eq!(serial(&text("2025-01-06T12:00:00")), Some(45663.5));
        assert_eq!(serial(&text("2025-02-30")), None);
        assert_eq!(serial(&text("soon")), None);
        assert_eq!(serial(&num(1e12)), None);
        assert_eq!(serial(&CellValue::blank()), None);
        assert_eq!(share(&num(1.7)), Some(1.0));
        assert_eq!(share(&num(-1.0)), Some(0.0));
    }

    #[test]
    fn ticks_name_months_and_days() {
        let dv = plan();
        let lay = lay_of(json!({}), &dv, 900.0, 300.0);
        let theme = ThemeResolver::default();
        let v = visual("ganttChart", json!({}));
        let o = theme.visual(&v).objects();
        let months: Vec<String> = ticks(&lay, Unit::Month, &o, "en-US", true)
            .into_iter()
            .map(|(_, s)| s)
            .collect();
        assert_eq!(months, ["Jan", "Feb", "Mar", "Apr"]);
        let days = ticks(&lay, Unit::Day, &o, "en-US", true);
        assert_eq!(days[0].1, "6 Jan");
        assert_eq!(days[1].1, "7");
        assert!(days.iter().any(|(_, s)| s == "1 Feb"));
        let years = ticks(&lay, Unit::Year, &o, "en-US", false);
        assert_eq!(years.len(), 1);
        assert_eq!(years[0].1, "2025");
    }

    #[test]
    fn hostile_sizes_and_data_are_bounded() {
        let dv = plan();
        for (w, h) in [
            (1.0, 1.0),
            (3.0, 3.0),
            (40.0, 30.0),
            (5000.0, 20.0),
            (60.0, 2000.0),
        ] {
            let lay = lay_of(json!({}), &dv, w, h);
            assert!(lay.chart_w >= 1.0);
            assert!(
                lay.lines
                    .iter()
                    .all(|l| l.y + lay.row_h <= h.max(lay.header_h) + 0.5)
            );
        }
        // a hundred years of days with a fixed day unit stays bounded
        let lay = lay_of(
            json!({"axis": [{"properties": {
                "autoScale": lit("false"),
                "primaryUnit": lit("'day'"),
                "secondaryUnit": lit("'none'"),
                "start": lit("'1950-01-01'"),
                "end": lit("'2050-01-01'")
            }}]}),
            &dv,
            900.0,
            300.0,
        );
        let theme = ThemeResolver::default();
        let v = visual("ganttChart", json!({}));
        let o = theme.visual(&v).objects();
        assert_eq!(ticks(&lay, Unit::Day, &o, "en-US", false).len(), MAX_TICKS);
    }
}
