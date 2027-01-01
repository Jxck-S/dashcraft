// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! The spec chart (`dashcraftSpec`): a declarative JSON spec in the
//! `spec.json` formatting property (marks, encodings from the visual's
//! data roles, scales, axes, legend), checked and drawn natively.
//!
//! Roles: `category` (the rows of the x axis) and `values` (up to 16
//! measures, `value` / `value.N` in the spec). Without a spec the chart
//! draws [`DEFAULT_SPEC`] (a bar per measure).
//!
//! The spec is untrusted input: its text is capped ([`MAX_SPEC_BYTES`])
//! and so is its nesting ([`MAX_DEPTH`]); every list and string is capped,
//! unknown keys are refused with their place, and the layout bounds its
//! loops (rows, marks, ticks). A spec that does not parse draws "Can't
//! display this spec" and the reason.

use std::cmp::Ordering;

use pbi_engine::Value;
use serde_json::{Map, Value as Json};

use crate::scene::{Clip, Color, Group, Paint, Rect, Stroke, TextAnchor};

use super::super::charts::format::{NumberStyle, compact_label_in};
use super::super::charts::labels::{prefers_white_text, rotated_text};
use super::super::charts::scale::time_ticks;
use super::super::common::{WARNING_COLOR, warning_icon, wrap};
use super::linearea::iso_serial;
use super::{Axis, Kit, bar, cell, dot, label, mix, polygon, polyline, short, value};

/// The spec version this chart reads.
pub const SPEC_VERSION: u64 = 1;
/// Longest spec text.
pub const MAX_SPEC_BYTES: usize = 32 * 1024;
/// Deepest nesting of the spec's JSON (objects and lists).
pub const MAX_DEPTH: usize = 16;
/// Most marks of a spec.
pub const MAX_MARKS: usize = 16;
/// Most measures a spec refers to (`value.0` … `value.15`).
pub const MAX_VALUES: usize = 16;
/// Most rows laid out.
pub const MAX_ROWS: usize = 1000;
/// Most colours of a palette.
pub const MAX_PALETTE: usize = 32;
/// Longest name, title or text constant.
pub const MAX_TEXT: usize = 200;
/// The mark types.
pub const MARK_TYPES: &[&str] = &["bar", "line", "point", "area", "text", "rule", "rect"];
/// The spec drawn when `spec.json` is empty: a bar per measure.
pub const DEFAULT_SPEC: &str = r#"{"marks":[{"type":"bar","y":"value"}]}"#;
/// Most marks once the spec's series are repeated over the measures.
const MAX_SERIES_MARKS: usize = 64;
/// Most legend items listing categories.
const MAX_CATEGORY_ITEMS: usize = 20;

// ---------------------------------------------------------------------------
// The spec
// ---------------------------------------------------------------------------

/// A data field: the category, or the measure at an index of `values`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ref {
    Category,
    Value(usize),
}

/// A position encoding: a field, a number or a text (a category's label,
/// an ISO date on a time scale).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Enc {
    Field(Ref),
    Num(f64),
    Text(String),
}

/// A mark's colour: fixed, from the palette by category, or by value
/// between two colours (the mark's palette colour faded to it by default).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Fill {
    Fixed(Color),
    ByCategory,
    ByValue(Ref, Option<(Color, Color)>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Size {
    Fixed(f64),
    ByValue(Ref, f64, f64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MarkType {
    Bar,
    Line,
    Point,
    Area,
    Text,
    Rule,
    Rect,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Mark {
    pub kind: MarkType,
    pub name: Option<String>,
    pub x: Option<Enc>,
    pub y: Option<Enc>,
    pub x2: Option<Enc>,
    pub y2: Option<Enc>,
    pub color: Option<Fill>,
    pub size: Option<Size>,
    pub label: Option<Ref>,
    pub opacity: f64,
    pub decimals: Option<usize>,
    /// A bar stacked on the stacked bars before it (positive values above,
    /// negative below).
    pub stack: bool,
    /// A bar of a 100 % stack: segments are shares of the row's stack.
    pub percent: bool,
    /// `y` (and `y2`) read on the right axis (`spec.y2`).
    pub right: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScaleKind {
    Band,
    Linear,
    Time,
}

/// A band scale's row order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Sort {
    pub by: SortBy,
    pub descending: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SortBy {
    Field(Ref),
    /// The sum of the stacked bars' values at the row.
    Stack,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AxisSpec {
    pub scale: ScaleKind,
    pub axis: bool,
    pub title: Option<String>,
    pub grid: bool,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub zero: bool,
    pub padding: f64,
    pub sort: Option<Sort>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Spec {
    pub padding: f64,
    /// The spec's palette (else the theme's data colours).
    pub palette: Option<Vec<Color>>,
    pub x: AxisSpec,
    pub y: AxisSpec,
    /// The right axis of the marks whose `y` says `"axis": "right"`.
    pub y2: AxisSpec,
    pub legend: Option<bool>,
    pub marks: Vec<Mark>,
}

impl Spec {
    /// The measures the spec reads (highest index plus one).
    fn values_used(&self) -> usize {
        self.marks.iter().map(mark_reads).max().unwrap_or(0)
    }
}

/// The measures mark `m` reads (highest index plus one).
fn mark_reads(m: &Mark) -> usize {
    let mut refs: Vec<Ref> = [&m.x, &m.y, &m.x2, &m.y2]
        .into_iter()
        .flatten()
        .filter_map(|e| match e {
            Enc::Field(r) => Some(*r),
            _ => None,
        })
        .collect();
    if let Some(Fill::ByValue(r, _)) = m.color {
        refs.push(r);
    }
    if let Some(Size::ByValue(r, _, _)) = m.size {
        refs.push(r);
    }
    refs.extend(m.label);
    refs.iter()
        .map(|r| match r {
            Ref::Value(k) => k.saturating_add(1),
            Ref::Category => 0,
        })
        .max()
        .unwrap_or(0)
}

fn keys(o: &Map<String, Json>, allowed: &[&str], at: &str) -> Result<(), String> {
    for k in o.keys() {
        if !allowed.contains(&k.as_str()) {
            return Err(format!(
                "{at}: unknown key `{}` (allowed: {})",
                short(k, 40),
                allowed.join(", ")
            ));
        }
    }
    Ok(())
}

fn text_of(v: &Json, at: &str) -> Result<String, String> {
    match v {
        Json::String(s) if s.chars().count() <= MAX_TEXT && !s.chars().any(char::is_control) => {
            Ok(s.clone())
        }
        Json::String(_) => Err(format!(
            "{at}: at most {MAX_TEXT} characters, without control characters"
        )),
        _ => Err(format!("{at}: a string is needed")),
    }
}

fn num_of(v: &Json, at: &str, lo: f64, hi: f64) -> Result<f64, String> {
    match v.as_f64() {
        Some(x) if x.is_finite() && x >= lo && x <= hi => Ok(x),
        _ => Err(format!("{at}: a number from {lo} to {hi} is needed")),
    }
}

fn bool_of(v: &Json, at: &str) -> Result<bool, String> {
    v.as_bool()
        .ok_or_else(|| format!("{at}: true or false is needed"))
}

/// `#RRGGBB`.
fn color_of(v: &Json, at: &str) -> Result<Color, String> {
    let s = v.as_str().unwrap_or_default();
    let hex = s
        .strip_prefix('#')
        .filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()));
    let channel = |i: usize| {
        hex.and_then(|h| h.get(i..i + 2))
            .and_then(|p| u8::from_str_radix(p, 16).ok())
    };
    match (channel(0), channel(2), channel(4)) {
        (Some(r), Some(g), Some(b)) => Ok(Color::rgb(r, g, b)),
        _ => Err(format!("{at}: a colour as #RRGGBB is needed")),
    }
}

/// `category`, `value` (the first measure) or `value.N`.
pub(crate) fn parse_ref(s: &str) -> Option<Ref> {
    match s {
        "category" => Some(Ref::Category),
        "value" => Some(Ref::Value(0)),
        _ => {
            let n = s.strip_prefix("value.")?;
            if n.is_empty() || n.len() > 2 || !n.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let k: usize = n.parse().ok()?;
            (k < MAX_VALUES).then_some(Ref::Value(k))
        }
    }
}

fn ref_of(v: &Json, at: &str) -> Result<Ref, String> {
    v.as_str().and_then(parse_ref).ok_or_else(|| {
        format!(
            "{at}: a field is `category`, `value` (the first measure) or `value.N` (N from 0 to {})",
            MAX_VALUES - 1
        )
    })
}

/// A position encoding; `axis`: whether it may name its y axis (a mark's
/// `y`).
fn enc_of(v: &Json, at: &str, axis: bool) -> Result<Enc, String> {
    match v {
        Json::String(_) => Ok(Enc::Field(ref_of(v, at)?)),
        Json::Object(o) => {
            let allowed: &[&str] = if axis {
                &["field", "value", "axis"]
            } else {
                &["field", "value"]
            };
            keys(o, allowed, at)?;
            match (o.get("field"), o.get("value")) {
                (Some(f), None) => Ok(Enc::Field(ref_of(f, &format!("{at}.field"))?)),
                (None, Some(s @ Json::String(_))) => Ok(Enc::Text(text_of(s, at)?)),
                (None, Some(n)) => Ok(Enc::Num(num_of(n, &format!("{at}.value"), -1e15, 1e15)?)),
                _ => Err(format!("{at}: give `field` or `value`")),
            }
        }
        _ => Err(format!(
            "{at}: a field name or {{field}} / {{value}} is needed"
        )),
    }
}

fn fill_of(v: &Json, at: &str) -> Result<Fill, String> {
    let cat = format!("{at}.color");
    match v {
        Json::String(_) => Ok(Fill::Fixed(color_of(v, &cat)?)),
        Json::Object(c) => {
            keys(c, &["field", "range"], &cat)?;
            let f = ref_of(
                c.get("field").unwrap_or(&Json::Null),
                &format!("{cat}.field"),
            )?;
            match f {
                Ref::Category if c.contains_key("range") => Err(format!(
                    "{cat}: colours by category come from the palette (no range)"
                )),
                Ref::Category => Ok(Fill::ByCategory),
                r => {
                    let range = match c.get("range") {
                        None => None,
                        Some(Json::Array(l)) if l.len() == 2 => Some((
                            color_of(l.first().unwrap_or(&Json::Null), &format!("{cat}.range[0]"))?,
                            color_of(l.get(1).unwrap_or(&Json::Null), &format!("{cat}.range[1]"))?,
                        )),
                        _ => return Err(format!("{cat}.range: two colours are needed")),
                    };
                    Ok(Fill::ByValue(r, range))
                }
            }
        }
        _ => Err(format!("{cat}: #RRGGBB or {{field, range?}} is needed")),
    }
}

fn size_of(v: &Json, at: &str) -> Result<Size, String> {
    let sat = format!("{at}.size");
    let Json::Object(c) = v else {
        return Ok(Size::Fixed(num_of(v, &sat, 0.0, 200.0)?));
    };
    keys(c, &["field", "range"], &sat)?;
    let r = ref_of(
        c.get("field").unwrap_or(&Json::Null),
        &format!("{sat}.field"),
    )?;
    if r == Ref::Category {
        return Err(format!("{sat}.field: a size comes from a measure"));
    }
    let (a, b) = match c.get("range") {
        None => (3.0, 12.0),
        Some(Json::Array(l)) if l.len() == 2 => (
            num_of(
                l.first().unwrap_or(&Json::Null),
                &format!("{sat}.range[0]"),
                0.0,
                200.0,
            )?,
            num_of(
                l.get(1).unwrap_or(&Json::Null),
                &format!("{sat}.range[1]"),
                0.0,
                200.0,
            )?,
        ),
        _ => return Err(format!("{sat}.range: two numbers are needed")),
    };
    Ok(Size::ByValue(r, a, b))
}

fn mark_of(v: &Json, i: usize) -> Result<Mark, String> {
    let at = format!("marks[{i}]");
    let o = v
        .as_object()
        .ok_or_else(|| format!("{at}: an object is needed"))?;
    keys(
        o,
        &[
            "type", "name", "x", "y", "x2", "y2", "color", "size", "label", "opacity", "decimals",
            "stack",
        ],
        &at,
    )?;
    let kind = match o.get("type").and_then(Json::as_str) {
        Some("bar") => MarkType::Bar,
        Some("line") => MarkType::Line,
        Some("point") => MarkType::Point,
        Some("area") => MarkType::Area,
        Some("text") => MarkType::Text,
        Some("rule") => MarkType::Rule,
        Some("rect") => MarkType::Rect,
        _ => return Err(format!("{at}.type: one of {}", MARK_TYPES.join(", "))),
    };
    let enc = |k: &str| -> Result<Option<Enc>, String> {
        o.get(k)
            .map(|v| enc_of(v, &format!("{at}.{k}"), k == "y"))
            .transpose()
    };
    let rule = kind == MarkType::Rule;
    let x = match enc("x")? {
        None if !rule => Some(Enc::Field(Ref::Category)),
        e => e,
    };
    let y = match enc("y")? {
        None if !rule => Some(Enc::Field(Ref::Value(0))),
        e => e,
    };
    if rule && x.is_some() == y.is_some() {
        return Err(format!(
            "{at}: a rule takes `x` (a vertical line) or `y` (a horizontal one)"
        ));
    }
    let color = o.get("color").map(|c| fill_of(c, &at)).transpose()?;
    let size = o.get("size").map(|s| size_of(s, &at)).transpose()?;
    let label = o
        .get("label")
        .map(|v| ref_of(v, &format!("{at}.label")))
        .transpose()?;
    if kind == MarkType::Text && label.is_none() {
        return Err(format!(
            "{at}: a text mark needs `label` (the field it writes)"
        ));
    }
    let opacity = match o.get("opacity") {
        None if kind == MarkType::Area => 0.35,
        None => 1.0,
        Some(v) => num_of(v, &format!("{at}.opacity"), 0.0, 1.0)?,
    };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let decimals = o
        .get("decimals")
        .map(|v| num_of(v, &format!("{at}.decimals"), 0.0, 6.0).map(|d| d.floor() as usize))
        .transpose()?;
    let name = o
        .get("name")
        .map(|v| text_of(v, &format!("{at}.name")))
        .transpose()?;
    let (stack, percent) = match o.get("stack") {
        None => (false, false),
        Some(Json::String(s)) if s == "percent" => (true, true),
        Some(Json::Bool(b)) => (*b, false),
        Some(_) => {
            return Err(format!(
                "{at}.stack: true, false or \"percent\" (a 100 % stack)"
            ));
        }
    };
    let right = match o.get("y").and_then(|y| y.get("axis")) {
        None => false,
        Some(a) => match a.as_str() {
            Some("left") => false,
            Some("right") => true,
            _ => return Err(format!("{at}.y.axis: left or right")),
        },
    };
    if right && stack {
        return Err(format!("{at}.y.axis: stacked bars use the left axis"));
    }
    if stack && kind != MarkType::Bar {
        return Err(format!("{at}.stack: only bars stack"));
    }
    if stack && (!matches!(y, Some(Enc::Field(Ref::Value(_)))) || o.contains_key("y2")) {
        return Err(format!(
            "{at}: a stacked bar takes `y` as a measure and no `y2`"
        ));
    }
    Ok(Mark {
        kind,
        name: name.filter(|n| !n.trim().is_empty()),
        x,
        y,
        x2: enc("x2")?,
        y2: enc("y2")?,
        color,
        size,
        label,
        opacity,
        decimals,
        stack,
        percent,
        right,
    })
}

fn axis_of(v: Option<&Json>, at: &str, is_x: bool) -> Result<AxisSpec, String> {
    let mut a = AxisSpec {
        scale: if is_x {
            ScaleKind::Band
        } else {
            ScaleKind::Linear
        },
        axis: true,
        title: None,
        grid: !is_x,
        min: None,
        max: None,
        zero: !is_x,
        padding: 0.2,
        sort: None,
    };
    let Some(v) = v else {
        return Ok(a);
    };
    let o = v
        .as_object()
        .ok_or_else(|| format!("{at}: an object is needed"))?;
    keys(
        o,
        &[
            "scale", "axis", "title", "grid", "min", "max", "zero", "padding", "sort",
        ],
        at,
    )?;
    if let Some(s) = o.get("scale") {
        a.scale = match (s.as_str(), is_x) {
            (Some("band"), true) => ScaleKind::Band,
            (Some("linear"), _) => ScaleKind::Linear,
            (Some("time"), true) => ScaleKind::Time,
            (_, true) => return Err(format!("{at}.scale: band, linear or time")),
            (_, false) => return Err(format!("{at}.scale: the y scale is linear")),
        };
    }
    if let Some(v) = o.get("axis") {
        a.axis = bool_of(v, &format!("{at}.axis"))?;
    }
    if let Some(v) = o.get("title") {
        a.title = Some(text_of(v, &format!("{at}.title"))?).filter(|t| !t.trim().is_empty());
    }
    if let Some(v) = o.get("grid") {
        a.grid = bool_of(v, &format!("{at}.grid"))?;
    }
    if let Some(v) = o.get("zero") {
        a.zero = bool_of(v, &format!("{at}.zero"))?;
    }
    if let Some(v) = o.get("min") {
        a.min = Some(num_of(v, &format!("{at}.min"), -1e15, 1e15)?);
    }
    if let Some(v) = o.get("max") {
        a.max = Some(num_of(v, &format!("{at}.max"), -1e15, 1e15)?);
    }
    if let Some(v) = o.get("padding") {
        a.padding = num_of(v, &format!("{at}.padding"), 0.0, 0.9)?;
    }
    if let Some(v) = o.get("sort") {
        let sat = format!("{at}.sort");
        if !is_x {
            return Err(format!("{sat}: only the x axis sorts its categories"));
        }
        let so = v
            .as_object()
            .ok_or_else(|| format!("{sat}: {{field, order?}} is needed"))?;
        keys(so, &["field", "order"], &sat)?;
        let by = match so.get("field") {
            Some(Json::String(f)) if f == "stack" => SortBy::Stack,
            f => SortBy::Field(f.and_then(Json::as_str).and_then(parse_ref).ok_or_else(|| {
                format!(
                    "{sat}.field: `category`, `value`, `value.N` (N from 0 to {}) or `stack` (the stacked bars' total)",
                    MAX_VALUES - 1
                )
            })?),
        };
        let descending = match so.get("order").map(Json::as_str) {
            None | Some(Some("ascending")) => false,
            Some(Some("descending")) => true,
            Some(_) => return Err(format!("{sat}.order: ascending or descending")),
        };
        a.sort = Some(Sort { by, descending });
    }
    Ok(a)
}

/// Whether `v` nests at most [`MAX_DEPTH`] levels (checked without
/// recursion).
fn shallow(v: &Json) -> bool {
    let mut todo = vec![(v, 1usize)];
    while let Some((v, depth)) = todo.pop() {
        let children: Vec<&Json> = match v {
            Json::Array(l) => l.iter().collect(),
            Json::Object(o) => o.values().collect(),
            _ => continue,
        };
        if depth > MAX_DEPTH {
            return false;
        }
        todo.extend(children.into_iter().map(|c| (c, depth + 1)));
    }
    true
}

/// Parses and checks a spec.
pub(crate) fn parse(v: &Json) -> Result<Spec, String> {
    if !shallow(v) {
        return Err(format!("the spec nests deeper than {MAX_DEPTH} levels"));
    }
    let o = v.as_object().ok_or("the spec must be a JSON object")?;
    keys(
        o,
        &[
            "$schema", "version", "padding", "palette", "style", "text", "x", "y", "y2", "legend",
            "marks", "facet",
        ],
        "spec",
    )?;
    for k in ["text", "facet"] {
        if o.contains_key(k) {
            return Err(format!("spec.{k}: not supported by DashCraft's spec chart"));
        }
    }
    if let Some(ver) = o.get("version")
        && ver.as_u64() != Some(SPEC_VERSION)
    {
        return Err(format!(
            "spec.version: {SPEC_VERSION} is the version DashCraft reads"
        ));
    }
    if o.get("style").is_some_and(|s| !s.is_object()) {
        return Err("spec.style: an object is needed".into());
    }
    let padding = match o.get("padding") {
        None => 8.0,
        Some(p) => num_of(p, "spec.padding", 0.0, 64.0)?,
    };
    let palette = match o.get("palette") {
        None => None,
        Some(Json::Array(l)) if !l.is_empty() && l.len() <= MAX_PALETTE => Some(
            l.iter()
                .enumerate()
                .map(|(i, c)| color_of(c, &format!("spec.palette[{i}]")))
                .collect::<Result<Vec<_>, _>>()?,
        ),
        Some(_) => {
            return Err(format!(
                "spec.palette: 1 to {MAX_PALETTE} colours as #RRGGBB"
            ));
        }
    };
    let x = axis_of(o.get("x"), "spec.x", true)?;
    let y = axis_of(o.get("y"), "spec.y", false)?;
    let mut y2 = axis_of(o.get("y2"), "spec.y2", false)?;
    if o.get("y2").and_then(|v| v.get("grid")).is_none() {
        // the left axis draws the gridlines
        y2.grid = false;
    }
    if x.sort.is_some() && x.scale != ScaleKind::Band {
        return Err(
            "spec.x.sort: only a band scale sorts (a linear or time scale places rows by their value)"
                .into(),
        );
    }
    let legend = o
        .get("legend")
        .map(|v| bool_of(v, "spec.legend"))
        .transpose()?;
    let marks = match o.get("marks") {
        Some(Json::Array(l)) if !l.is_empty() && l.len() <= MAX_MARKS => l
            .iter()
            .enumerate()
            .map(|(i, m)| mark_of(m, i))
            .collect::<Result<Vec<_>, _>>()?,
        _ => {
            return Err(format!(
                "spec.marks: a list of 1 to {MAX_MARKS} marks is needed"
            ));
        }
    };
    for (i, m) in marks.iter().enumerate() {
        check_mark(m, i, &x)?;
    }
    // a 100 % stack: every stacked bar stacks the same way, and the left
    // axis is in percent
    let percent = marks.iter().find(|m| m.stack).is_some_and(|m| m.percent);
    for (i, m) in marks.iter().enumerate() {
        if m.stack && m.percent != percent {
            return Err(format!(
                "marks[{i}].stack: every stacked bar of a spec stacks the same way (true or \"percent\")"
            ));
        }
        let measure = |e: &Option<Enc>| matches!(e, Some(Enc::Field(Ref::Value(_))));
        if percent && !m.stack && !m.right && (measure(&m.y) || measure(&m.y2)) {
            return Err(format!(
                "marks[{i}]: the left axis of a 100 % stack is in percent: put this mark on the right axis (\"y\": {{\"field\": …, \"axis\": \"right\"}})"
            ));
        }
    }
    if o.contains_key("y2") && !marks.iter().any(|m| m.right) {
        return Err(
            "spec.y2: no mark reads the right axis (give a mark \"y\": {\"field\": …, \"axis\": \"right\"})"
                .into(),
        );
    }
    if x.sort.is_some_and(|s| s.by == SortBy::Stack) && !marks.iter().any(|m| m.stack) {
        return Err(
            "spec.x.sort.field: `stack` sorts by the stacked bars' total, and no mark has `stack`"
                .into(),
        );
    }
    Ok(Spec {
        padding,
        palette,
        x,
        y,
        y2,
        legend,
        marks,
    })
}

/// The checks of a mark against the x scale.
fn check_mark(m: &Mark, i: usize, x: &AxisSpec) -> Result<(), String> {
    let at = format!("marks[{i}]");
    for (k, e) in [("x", &m.x), ("x2", &m.x2)] {
        match (x.scale, e) {
            (_, None) => {}
            (ScaleKind::Band, Some(Enc::Num(_))) => {
                return Err(format!(
                    "{at}.{k}: the x scale is a band (categories): give `category` or a category's text, or make spec.x.scale linear or time"
                ));
            }
            (ScaleKind::Band, Some(Enc::Field(Ref::Value(_)))) => {
                return Err(format!(
                    "{at}.{k}: a measure on x needs spec.x.scale linear (a band scale places categories)"
                ));
            }
            (ScaleKind::Linear, Some(Enc::Text(_))) => {
                return Err(format!("{at}.{k}: the linear x scale takes numbers"));
            }
            (ScaleKind::Time, Some(Enc::Text(t))) if iso_serial(t).is_none() => {
                return Err(format!(
                    "{at}.{k}: the time scale takes ISO dates (2024-01-31)"
                ));
            }
            _ => {}
        }
    }
    for (k, e) in [("y", &m.y), ("y2", &m.y2)] {
        match e {
            Some(Enc::Field(Ref::Category)) => {
                return Err(format!(
                    "{at}.{k}: y is a measure (`value`, `value.N`) or a number"
                ));
            }
            Some(Enc::Text(_)) => return Err(format!("{at}.{k}: y takes numbers")),
            _ => {}
        }
    }
    if m.kind == MarkType::Bar && x.scale != ScaleKind::Band {
        return Err(format!(
            "{at}: bars need the band x scale (use rect on a linear scale)"
        ));
    }
    if m.kind == MarkType::Rect && x.scale != ScaleKind::Band && m.x2.is_none() {
        return Err(format!(
            "{at}: a rect on a linear or time x scale needs `x2`"
        ));
    }
    Ok(())
}

/// Parses spec text (at most [`MAX_SPEC_BYTES`]).
pub(crate) fn parse_text(text: &str) -> Result<Spec, String> {
    if text.len() > MAX_SPEC_BYTES {
        return Err(format!(
            "the spec is {} bytes; at most {MAX_SPEC_BYTES}",
            text.len()
        ));
    }
    let v: Json =
        serde_json::from_str(text).map_err(|e| format!("the spec is not valid JSON: {e}"))?;
    parse(&v)
}

// ---------------------------------------------------------------------------
// The data
// ---------------------------------------------------------------------------

/// The visual's rows as the spec reads them.
#[derive(Debug, Clone, Default)]
pub(crate) struct SpecData {
    /// The category's label by row (empty without a category).
    pub cats: Vec<String>,
    /// The category as a number (numbers; dates as serial days).
    pub cat_nums: Vec<Option<f64>>,
    /// The category holds dates.
    pub cat_dates: bool,
    pub cat_format: Option<String>,
    /// By measure, its numbers by row.
    pub values: Vec<Vec<Option<f64>>>,
    /// By measure, its texts by row (a measure returning text).
    pub texts: Vec<Vec<Option<String>>>,
    pub names: Vec<String>,
    pub formats: Vec<Option<String>>,
}

impl SpecData {
    fn from_kit(k: &Kit<'_>) -> Self {
        let cat = k.col("category");
        let cols: Vec<usize> = k.cols("values").into_iter().take(MAX_VALUES).collect();
        let mut d = SpecData {
            cat_dates: k.is_date(cat),
            cat_format: k.format(cat).map(str::to_owned),
            values: vec![Vec::new(); cols.len()],
            texts: vec![Vec::new(); cols.len()],
            names: cols.iter().map(|c| k.name(Some(*c))).collect(),
            formats: cols
                .iter()
                .map(|c| k.format(Some(*c)).map(str::to_owned))
                .collect(),
            ..SpecData::default()
        };
        for row in k.rows(MAX_ROWS) {
            d.cats
                .push(cat.map(|_| label(row, cat)).unwrap_or_default());
            d.cat_nums.push(value(row, cat));
            for (j, c) in cols.iter().enumerate() {
                if let Some(v) = d.values.get_mut(j) {
                    v.push(value(row, Some(*c)));
                }
                if let Some(t) = d.texts.get_mut(j) {
                    t.push(match &cell(row, Some(*c)).raw {
                        Value::String(s) => Some(short(s, MAX_TEXT)),
                        _ => None,
                    });
                }
            }
        }
        d
    }

    /// The rows laid out.
    fn rows(&self) -> usize {
        self.values
            .iter()
            .map(Vec::len)
            .chain([self.cats.len()])
            .max()
            .unwrap_or(0)
            .min(MAX_ROWS)
    }

    fn value(&self, k: usize, i: usize) -> Option<f64> {
        self.values
            .get(k)?
            .get(i)
            .copied()
            .flatten()
            .filter(|v| v.is_finite() && v.abs() <= 1e300)
    }

    fn text(&self, k: usize, i: usize) -> Option<&str> {
        self.texts.get(k)?.get(i)?.as_deref()
    }

    fn cat(&self, i: usize) -> &str {
        self.cats.get(i).map_or("", String::as_str)
    }

    /// The largest magnitude of measure `k` (display units of its labels).
    fn max_abs(&self, k: usize) -> f64 {
        (0..self.rows())
            .filter_map(|i| self.value(k, i))
            .fold(0.0, |a, v| a.max(v.abs()))
    }

    /// The data with its rows in `order`.
    fn reordered(&self, order: &[usize]) -> SpecData {
        let pick = |col: &Vec<Option<f64>>| -> Vec<Option<f64>> {
            order
                .iter()
                .map(|i| col.get(*i).copied().flatten())
                .collect()
        };
        SpecData {
            cats: order.iter().map(|i| self.cat(*i).to_owned()).collect(),
            cat_nums: pick(&self.cat_nums),
            values: self.values.iter().map(pick).collect(),
            texts: self
                .texts
                .iter()
                .map(|col| {
                    order
                        .iter()
                        .map(|i| col.get(*i).cloned().flatten())
                        .collect()
                })
                .collect(),
            ..self.clone()
        }
    }
}

// ---------------------------------------------------------------------------
// Series, order and stacks
// ---------------------------------------------------------------------------

/// A plain series of the first measure (repeated over every measure).
fn plain_series(m: &Mark) -> bool {
    matches!(
        m.kind,
        MarkType::Bar | MarkType::Line | MarkType::Area | MarkType::Point
    ) && m.y == Some(Enc::Field(Ref::Value(0)))
        && matches!(m.x, None | Some(Enc::Field(Ref::Category)))
        && m.x2.is_none()
        && matches!(m.y2, None | Some(Enc::Num(_)))
        && matches!(m.color, None | Some(Fill::Fixed(_)))
        && matches!(m.size, None | Some(Size::Fixed(_)))
        && matches!(m.label, None | Some(Ref::Value(0)))
}

/// Whether the marks are plain series of the first measure, or marks that
/// read no measure (rules at a value), with at least one series.
fn one_series(spec: &Spec) -> bool {
    spec.x.scale != ScaleKind::Linear
        && spec.marks.iter().any(plain_series)
        && spec
            .marks
            .iter()
            .all(|m| plain_series(m) || mark_reads(m) == 0)
}

/// A measure's name (its series name), else `value.N`.
fn series_name(d: &SpecData, k: usize) -> String {
    match d.names.get(k) {
        Some(n) if !n.trim().is_empty() => n.clone(),
        _ if k == 0 => "value".into(),
        _ => format!("value.{k}"),
    }
}

/// The spec as drawn over `data`: every bound measure as its own series
/// when the spec draws only the first one as plain series. Also how many
/// bound measures stay undrawn.
fn resolve(spec: &Spec, data: &SpecData, pal: &[Color]) -> (Spec, usize) {
    let cols = data.values.len().min(MAX_VALUES);
    let used = spec.values_used();
    let mut out = spec.clone();
    let mut hidden = cols.saturating_sub(used);
    if cols > 1 && used == 1 && one_series(spec) {
        let plain = spec.marks.iter().filter(|m| plain_series(m)).count();
        let first = spec.marks.iter().position(plain_series);
        let series = cols.min((MAX_SERIES_MARKS / plain.max(1)).max(1));
        let mut marks = Vec::new();
        for k in 0..series {
            let c = pal
                .get(k % pal.len().max(1))
                .copied()
                .unwrap_or(Color::BLACK);
            for (j, m) in spec.marks.iter().enumerate() {
                if !plain_series(m) {
                    // a mark that reads no measure (a rule at a value) is
                    // drawn once
                    if k == 0 {
                        marks.push(m.clone());
                    }
                    continue;
                }
                marks.push(Mark {
                    name: (Some(j) == first).then(|| short(&series_name(data, k), MAX_TEXT)),
                    y: Some(Enc::Field(Ref::Value(k))),
                    color: match m.color {
                        Some(c0) if k == 0 => Some(c0),
                        _ => Some(Fill::Fixed(c)),
                    },
                    label: m.label.map(|_| Ref::Value(k)),
                    ..m.clone()
                });
            }
        }
        out.marks = marks;
        hidden = cols - series;
    }
    (out, hidden)
}

/// The line saying how many bound measures the spec leaves undrawn.
fn notice_text(hidden: usize, cols: usize) -> String {
    format!("{hidden} of {cols} measures not drawn: the spec does not read them")
}

/// The rows of `data` in the order `sort` gives (stable; a row without
/// the value last). A sort by the stack reads the stacked bars of `spec`
/// as drawn over `data`.
fn sort_order(spec: &Spec, data: &SpecData, sort: Sort) -> Vec<usize> {
    let n = data.rows();
    let mut order: Vec<usize> = (0..n).collect();
    let keyed = |order: &mut Vec<usize>, keys: Vec<Option<f64>>| {
        order.sort_by(|a, b| {
            match (
                keys.get(*a).copied().flatten(),
                keys.get(*b).copied().flatten(),
            ) {
                (Some(x), Some(y)) if sort.descending => y.total_cmp(&x),
                (Some(x), Some(y)) => x.total_cmp(&y),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            }
        });
    };
    match sort.by {
        SortBy::Field(Ref::Value(k)) => {
            keyed(&mut order, (0..n).map(|i| data.value(k, i)).collect());
        }
        SortBy::Stack => {
            let ks: Vec<usize> = resolve(spec, data, &[])
                .0
                .marks
                .iter()
                .filter(|m| m.stack)
                .filter_map(|m| match m.y {
                    Some(Enc::Field(Ref::Value(k))) => Some(k),
                    _ => None,
                })
                .collect();
            let total = |i: usize| {
                ks.iter()
                    .filter_map(|k| data.value(*k, i))
                    .fold(None, |a: Option<f64>, v| Some(a.unwrap_or(0.0) + v))
            };
            keyed(&mut order, (0..n).map(total).collect());
        }
        SortBy::Field(Ref::Category) => order.sort_by(|a, b| {
            // numbers and dates before texts; texts by code point
            let key = |i: usize| match data.cat_nums.get(i).copied().flatten() {
                Some(v) => (0, v, ""),
                None => (1, 0.0, data.cat(i)),
            };
            let (x, y) = (key(*a), key(*b));
            let o =
                x.0.cmp(&y.0)
                    .then(x.1.total_cmp(&y.1))
                    .then_with(|| x.2.cmp(y.2));
            if sort.descending { o.reverse() } else { o }
        }),
    }
    order
}

/// A stacked bar's segment at a row: where it starts, its length (the
/// value, or its share of the row's stack in a 100 % stack, in percent)
/// and whether it is the outermost of its side.
type Seg = (f64, f64, bool);

/// Where each stacked bar's segment starts at each row: positive values
/// pile up from 0, negative ones down, in the marks' order.
fn stack_bases(spec: &Spec, data: &SpecData, n: usize) -> Vec<Vec<Seg>> {
    let mut out: Vec<Vec<Seg>> = vec![Vec::new(); spec.marks.len()];
    let stacked = |m: &Mark| match (m.stack, m.kind, &m.y) {
        (true, MarkType::Bar, Some(Enc::Field(Ref::Value(k)))) => Some(*k),
        _ => None,
    };
    let mut sizes = vec![0.0f64; n];
    for m in spec.marks.iter().filter(|m| m.percent) {
        if let Some(k) = stacked(m) {
            for (i, s) in sizes.iter_mut().enumerate() {
                if let Some(v) = data.value(k, i) {
                    *s += v.abs();
                }
            }
        }
    }
    let (mut pos, mut neg) = (vec![0.0f64; n], vec![0.0f64; n]);
    let (mut last_pos, mut last_neg): (Vec<Option<usize>>, Vec<Option<usize>>) =
        (vec![None; n], vec![None; n]);
    for (mi, m) in spec.marks.iter().enumerate() {
        let Some(k) = stacked(m) else {
            continue;
        };
        let mut col = vec![(0.0, 0.0, false); n];
        for i in 0..n {
            let Some(v) = data.value(k, i) else { continue };
            let len = if m.percent {
                match sizes.get(i) {
                    Some(t) if *t > 0.0 && t.is_finite() => v / t * 100.0,
                    _ => 0.0,
                }
            } else {
                v
            };
            let (sum, last) = if v < 0.0 {
                (&mut neg, &mut last_neg)
            } else {
                (&mut pos, &mut last_pos)
            };
            if let (Some(b), Some(c), Some(l)) = (sum.get_mut(i), col.get_mut(i), last.get_mut(i)) {
                *c = (*b, len, false);
                *b += len;
                *l = Some(mi);
            }
        }
        if let Some(c) = out.get_mut(mi) {
            *c = col;
        }
    }
    for last in [&last_pos, &last_neg] {
        for (i, l) in last.iter().enumerate() {
            if let Some(c) = l.and_then(|mi| out.get_mut(mi)).and_then(|c| c.get_mut(i)) {
                c.2 = true;
            }
        }
    }
    out
}

/// The values a y domain holds: every y and y2 of the marks on the left
/// (or right) axis, a stacked bar's end.
fn y_values(spec: &Spec, data: &SpecData, stack: &[Vec<Seg>], right: bool) -> Vec<f64> {
    let n = data.rows();
    let mut yv: Vec<f64> = Vec::new();
    for (mi, m) in spec.marks.iter().enumerate() {
        if m.right != right {
            continue;
        }
        let seg = |i: usize| stack.get(mi).and_then(|c| c.get(i));
        for e in [&m.y, &m.y2].into_iter().flatten() {
            match e {
                Enc::Field(Ref::Value(k)) => yv.extend((0..n).filter_map(|i| {
                    data.value(*k, i).map(|v| match seg(i) {
                        Some(s) => s.0 + s.1,
                        None => v,
                    })
                })),
                Enc::Num(v) => yv.push(*v),
                _ => {}
            }
        }
    }
    yv
}

/// Row `i`'s category as a number on a linear or time scale.
fn cat_num_of(spec: &Spec, data: &SpecData, i: usize) -> Option<f64> {
    match data.cat_nums.get(i).copied().flatten() {
        Some(v) => Some(v),
        None if spec.x.scale == ScaleKind::Time => iso_serial(data.cat(i)),
        None => None,
    }
}

/// An x encoding's value at row `i` on a linear or time scale.
fn x_value_of(spec: &Spec, data: &SpecData, e: &Enc, i: usize) -> Option<f64> {
    match e {
        Enc::Field(Ref::Category) => cat_num_of(spec, data, i),
        Enc::Field(Ref::Value(k)) => data.value(*k, i),
        Enc::Num(v) => Some(*v),
        Enc::Text(t) => iso_serial(t),
    }
}

/// The values a linear or time x domain holds.
fn x_values(spec: &Spec, data: &SpecData) -> Vec<f64> {
    let mut xv: Vec<f64> = Vec::new();
    for m in &spec.marks {
        for e in [&m.x, &m.x2].into_iter().flatten() {
            xv.extend((0..data.rows()).filter_map(|i| x_value_of(spec, data, e, i)));
        }
    }
    xv
}

/// The smallest and largest of `vals` (with 0 when `zero`), else `0..1`.
fn extent(vals: &[f64], zero: bool) -> (f64, f64) {
    let (mut lo, mut hi) = vals
        .iter()
        .filter(|v| v.is_finite())
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(*v), hi.max(*v))
        });
    if zero {
        lo = lo.min(0.0);
        hi = hi.max(0.0);
    }
    if lo.is_finite() && hi.is_finite() {
        (lo, hi)
    } else {
        (0.0, 1.0)
    }
}

/// The legend's items: the named marks, else the categories of a mark
/// coloured by category.
fn legend_items(spec: &Spec, data: &SpecData, pal: &[Color]) -> Vec<(String, Color)> {
    let at = |i: usize| {
        pal.get(i % pal.len().max(1))
            .copied()
            .unwrap_or(Color::BLACK)
    };
    let items: Vec<(String, Color)> = spec
        .marks
        .iter()
        .enumerate()
        .filter_map(|(mi, m)| {
            let name = m.name.as_ref()?;
            let c = match m.color {
                Some(Fill::Fixed(c)) => c,
                _ => at(mi),
            };
            Some((name.clone(), c))
        })
        .collect();
    if items.is_empty() && spec.marks.iter().any(|m| m.color == Some(Fill::ByCategory)) {
        return (0..data.rows().min(MAX_CATEGORY_ITEMS))
            .map(|i| (data.cat(i).to_owned(), at(i)))
            .collect();
    }
    items
}

// ---------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------

/// A finite pixel coordinate (far values pinned well outside the visual).
fn px(v: f64) -> f64 {
    if v.is_finite() {
        v.clamp(-1e6, 1e6)
    } else {
        0.0
    }
}

/// `v` on a vertical domain over `plot`.
fn ys_in(plot: Rect, d: (f64, f64), v: f64) -> f64 {
    px(plot.bottom() - (v - d.0) / (d.1 - d.0) * plot.height)
}

/// `v` on a horizontal domain over `plot`.
fn xs_in(plot: Rect, d: (f64, f64), v: f64) -> f64 {
    px(plot.x + (v - d.0) / (d.1 - d.0) * plot.width)
}

struct Frame<'a> {
    spec: &'a Spec,
    data: &'a SpecData,
    n: usize,
    plot: Rect,
    /// The y domain of the mark being drawn (left or right axis).
    y: (f64, f64),
    /// The x domain (none: the band scale).
    x: Option<(f64, f64)>,
    pal: &'a [Color],
    bg: Color,
    stack: Vec<Vec<Seg>>,
}

impl Frame<'_> {
    fn ys(&self, v: f64) -> f64 {
        ys_in(self.plot, self.y, v)
    }

    fn xs(&self, v: f64) -> f64 {
        match self.x {
            Some(d) => xs_in(self.plot, d, v),
            None => self.plot.x,
        }
    }

    /// Row `i`'s band: its start and width.
    fn band(&self, i: usize) -> (f64, f64) {
        let step = self.plot.width / self.n.max(1) as f64;
        let p = self.spec.x.padding;
        (
            px(self.plot.x + step * i as f64 + step * p / 2.0),
            step * (1.0 - p),
        )
    }

    fn x_value(&self, e: &Enc, i: usize) -> Option<f64> {
        x_value_of(self.spec, self.data, e, i)
    }

    /// An x encoding's position at row `i` (a band's middle on the band
    /// scale).
    fn x_pos(&self, e: &Enc, i: usize) -> Option<f64> {
        if self.x.is_none() {
            let row = match e {
                Enc::Text(t) => (0..self.n).find(|j| self.data.cat(*j) == t)?,
                _ => i,
            };
            let (x0, bw) = self.band(row);
            return Some(x0 + bw / 2.0);
        }
        self.x_value(e, i).map(|v| self.xs(v))
    }

    fn y_value(&self, e: &Enc, i: usize) -> Option<f64> {
        match e {
            Enc::Field(Ref::Value(k)) => self.data.value(*k, i),
            Enc::Num(v) => Some(*v),
            _ => None,
        }
    }

    /// Whether `e` reads a text value at row `i`.
    fn text_at(&self, e: &Enc, i: usize) -> bool {
        matches!(e, Enc::Field(Ref::Value(k)) if self.data.text(*k, i).is_some())
    }

    fn stack_at(&self, mi: usize, i: usize) -> Option<Seg> {
        self.stack.get(mi)?.get(i).copied()
    }

    /// The baseline of a bar, area or rect: `y2`, else 0, inside the
    /// domain.
    fn base(&self, m: &Mark, i: usize) -> f64 {
        let v =
            m.y2.as_ref()
                .and_then(|e| self.y_value(e, i))
                .unwrap_or(0.0);
        self.ys(v.clamp(self.y.0, self.y.1))
    }

    fn ref_value(&self, r: Ref, i: usize) -> Option<f64> {
        match r {
            Ref::Value(k) => self.data.value(k, i),
            Ref::Category => cat_num_of(self.spec, self.data, i),
        }
    }

    /// The smallest and largest value of a field.
    fn range(&self, r: Ref) -> Option<(f64, f64)> {
        let (lo, hi) = (0..self.n)
            .filter_map(|i| self.ref_value(r, i))
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
                (lo.min(v), hi.max(v))
            });
        (lo <= hi).then_some((lo, hi))
    }

    /// Where row `i`'s value of `r` lies in `range` (1 when flat).
    fn t_of(&self, r: Ref, i: usize, range: Option<(f64, f64)>) -> Option<f64> {
        let v = self.ref_value(r, i)?;
        let (lo, hi) = range?;
        Some(if hi > lo { (v - lo) / (hi - lo) } else { 1.0 })
    }

    fn palette(&self, i: usize) -> Color {
        self.pal
            .get(i % self.pal.len().max(1))
            .copied()
            .unwrap_or(Color::BLACK)
    }

    fn mark_color(&self, m: &Mark, mi: usize) -> Color {
        match m.color {
            Some(Fill::Fixed(c)) => c,
            _ => self.palette(mi),
        }
    }

    fn color_at(&self, m: &Mark, mi: usize, i: usize, range: Option<(f64, f64)>) -> Color {
        match m.color {
            Some(Fill::Fixed(c)) => c,
            Some(Fill::ByCategory) => self.palette(i),
            Some(Fill::ByValue(r, given)) => {
                let (a, b) = given.unwrap_or_else(|| {
                    let c = self.palette(mi);
                    (mix(c, self.bg, 0.8), c)
                });
                match self.t_of(r, i, range) {
                    Some(t) => mix(a, b, t),
                    None => a,
                }
            }
            None => self.palette(mi),
        }
    }

    fn size_at(&self, m: &Mark, i: usize, default: f64, range: Option<(f64, f64)>) -> f64 {
        match m.size {
            Some(Size::Fixed(v)) => v,
            Some(Size::ByValue(r, a, b)) => match self.t_of(r, i, range) {
                Some(t) => a + t * (b - a),
                None => a,
            },
            None => default,
        }
    }
}

/// Lays out `given` over `data` in a `w` × `h` box.
pub(crate) fn layout(k: &Kit<'_>, given: &Spec, data: &SpecData, w: f64, h: f64, g: &mut Group) {
    if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
        return;
    }
    let sorted;
    let data = match given.x.sort.filter(|_| given.x.scale == ScaleKind::Band) {
        Some(sort) => {
            sorted = data.reordered(&sort_order(given, data, sort));
            &sorted
        }
        None => data,
    };
    let pal: Vec<Color> = given
        .palette
        .clone()
        .unwrap_or_else(|| (0..MAX_PALETTE).map(|i| k.data_color(i)).collect());
    let (spec, hidden) = resolve(given, data, &pal);
    let spec = &spec;
    let n = data.rows();
    let ax = k.axis_style();
    let lh = ax.line_height();
    let pad = spec.padding;
    let mut area = Rect::new(pad, pad, w - 2.0 * pad, h - 2.0 * pad);
    if !(area.width >= 8.0 && area.height >= 8.0) {
        return;
    }
    if hidden > 0 && area.height > 4.0 * lh {
        let s = notice_text(hidden, data.values.len().min(MAX_VALUES));
        k.text(
            g,
            area.x,
            area.y + ax.ascent(),
            k.fit(&s, &ax, area.width),
            &ax,
            TextAnchor::Start,
        );
        area.y += lh + 2.0;
        area.height -= lh + 2.0;
    }
    let items = legend_items(spec, data, &pal);
    if spec.legend != Some(false) && !items.is_empty() {
        area = k.legend(g, area, true, None, items);
    }

    // the y domains: every y and y2 (a stacked bar's end) of the marks on
    // each axis
    let stack = stack_bases(spec, data, n);
    let percent = spec.marks.iter().any(|m| m.stack && m.percent);
    let right_marks = spec.marks.iter().any(|m| m.right);
    let raxis = right_marks && spec.y2.axis;
    let first_value = |right: bool| {
        spec.marks
            .iter()
            .filter(|m| m.right == right)
            .find_map(|m| match m.y {
                Some(Enc::Field(Ref::Value(c))) => Some(c),
                _ => None,
            })
            .and_then(|c| data.formats.get(c).cloned().flatten())
    };
    let bottom = if spec.x.axis { lh + 4.0 } else { 0.0 }
        + if spec.x.title.is_some() {
            lh + 4.0
        } else {
            0.0
        };
    let top = if spec.y.axis || raxis { lh / 2.0 } else { 0.0 };
    let est = (area.height - bottom - top).max(1.0);
    let (lo, hi) = extent(&y_values(spec, data, &stack, false), spec.y.zero);
    let left_fmt = if percent { None } else { first_value(false) };
    let yaxis = k.axis_fmt(
        lo,
        hi,
        est,
        false,
        (spec.y.min, spec.y.max),
        left_fmt.as_deref(),
    );
    let y2axis = right_marks.then(|| {
        let (lo, hi) = extent(&y_values(spec, data, &stack, true), spec.y2.zero);
        k.axis_fmt(
            lo,
            hi,
            est,
            false,
            (spec.y2.min, spec.y2.max),
            first_value(true).as_deref(),
        )
    });
    let tick_text = |a: &Axis, t: f64, pct: bool| {
        let s = k.tick(a, t);
        if pct { format!("{s}%") } else { s }
    };
    let widest = |a: &Axis, pct: bool| {
        a.ticks
            .iter()
            .map(|t| k.tw(&tick_text(a, *t, pct), &ax))
            .fold(0.0, f64::max)
    };
    let left = if spec.y.axis {
        widest(&yaxis, percent) + 6.0
    } else {
        0.0
    } + if spec.y.title.is_some() {
        lh + 4.0
    } else {
        0.0
    };
    let right = match (&y2axis, raxis) {
        (Some(a), true) => widest(a, false) + 6.0,
        _ => 0.0,
    } + if right_marks && spec.y2.title.is_some() {
        lh + 4.0
    } else {
        0.0
    };
    let plot = Rect::new(
        area.x + left,
        area.y + top,
        area.width - left - right,
        area.height - top - bottom,
    );
    if !(plot.width >= 8.0 && plot.height >= 8.0) {
        return;
    }

    // the x domain of a linear or time scale, with its ticks
    let reads_cat = spec
        .marks
        .iter()
        .any(|m| m.x == Some(Enc::Field(Ref::Category)));
    let dates = spec.x.scale == ScaleKind::Time
        || (spec.x.scale == ScaleKind::Linear && data.cat_dates && reads_cat);
    let mut xticks: Vec<(f64, String)> = Vec::new();
    let xdom = match spec.x.scale {
        ScaleKind::Band => None,
        _ if dates => {
            let (lo, hi) = extent(&x_values(spec, data), spec.x.zero);
            let (mut lo, mut hi) = (spec.x.min.unwrap_or(lo), spec.x.max.unwrap_or(hi));
            let days = (lo, hi.max(lo));
            if hi <= lo {
                hi = lo + 1.0;
                lo -= 1.0;
            }
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let count = ((plot.width / 90.0).floor().max(0.0) as usize).clamp(2, 12);
            for t in time_ticks(days.0, days.1, count) {
                let v = Value::from_oadate(t.serial).unwrap_or(Value::Blank);
                let s = pbi_dax::format_value(&v, Some(&t.unit.format(k.culture)), k.culture.tag);
                xticks.push((t.serial, s));
            }
            Some((lo, hi))
        }
        _ => {
            let (lo, hi) = extent(&x_values(spec, data), spec.x.zero);
            let fmt = if reads_cat {
                data.cat_format.clone()
            } else {
                spec.marks
                    .iter()
                    .find_map(|m| match m.x {
                        Some(Enc::Field(Ref::Value(c))) => Some(c),
                        _ => None,
                    })
                    .and_then(|c| data.formats.get(c).cloned().flatten())
            };
            let a = k.axis_fmt(
                lo,
                hi,
                plot.width,
                true,
                (spec.x.min, spec.x.max),
                fmt.as_deref(),
            );
            xticks = a.ticks.iter().map(|t| (*t, k.tick(&a, *t))).collect();
            Some((a.d0, a.d1))
        }
    };

    // gridlines
    let grid = k.grid("spec");
    let ydom = (yaxis.d0, yaxis.d1);
    if spec.y.grid {
        for t in &yaxis.ticks {
            let y = ys_in(plot, ydom, *t);
            g.line(plot.x, y, plot.right(), y, grid.clone());
        }
    }
    if spec.x.grid
        && let Some(d) = xdom
    {
        for (t, _) in &xticks {
            let x = xs_in(plot, d, *t);
            g.line(x, plot.y, x, plot.bottom(), grid.clone());
        }
    }
    if spec.y2.grid
        && let Some(a) = &y2axis
    {
        for t in &a.ticks {
            let y = ys_in(plot, (a.d0, a.d1), *t);
            g.line(plot.x, y, plot.right(), y, grid.clone());
        }
    }

    // marks: each bar mark has its slot of the band, the stacked ones
    // share the slot of the first
    let mut slots = vec![0usize; spec.marks.len()];
    let (mut nb, mut stacked) = (0usize, None);
    for (mi, m) in spec.marks.iter().enumerate() {
        if m.kind != MarkType::Bar {
            continue;
        }
        let slot = match (m.stack, stacked) {
            (true, Some(s)) => s,
            _ => {
                nb += 1;
                nb - 1
            }
        };
        if m.stack {
            stacked = Some(slot);
        }
        if let Some(s) = slots.get_mut(mi) {
            *s = slot;
        }
    }
    let mut f = Frame {
        spec,
        data,
        n,
        plot,
        y: ydom,
        x: xdom,
        pal: &pal,
        bg: k.bg(),
        stack,
    };
    let mut marks = Group::new().with_clip(Clip::rect(Rect::new(
        plot.x - 1.0,
        plot.y - 1.0,
        plot.width + 2.0,
        plot.height + 2.0,
    )));
    let mut labels = Group::new();
    for (mi, m) in spec.marks.iter().enumerate() {
        f.y = match &y2axis {
            Some(a) if m.right => (a.d0, a.d1),
            _ => ydom,
        };
        let slot = (nb.max(1), slots.get(mi).copied().unwrap_or(0));
        mark(k, &f, m, mi, slot, &mut marks, &mut labels);
    }
    g.push(marks);
    g.push(labels);

    // axes
    if spec.y.axis {
        for t in &yaxis.ticks {
            let y = ys_in(plot, ydom, *t);
            k.text_mid(
                g,
                plot.x - 6.0,
                y,
                tick_text(&yaxis, *t, percent),
                &ax,
                TextAnchor::End,
            );
        }
    }
    if raxis && let Some(a) = &y2axis {
        for t in &a.ticks {
            let y = ys_in(plot, (a.d0, a.d1), *t);
            k.text_mid(
                g,
                plot.right() + 6.0,
                y,
                tick_text(a, *t, false),
                &ax,
                TextAnchor::Start,
            );
        }
    }
    if spec.x.axis {
        g.line(
            plot.x,
            plot.bottom(),
            plot.right(),
            plot.bottom(),
            Stroke::new(k.neutral(), 1.0),
        );
        let base = plot.bottom() + 4.0 + ax.ascent();
        match xdom {
            None => band_labels(k, &f, g, base),
            Some(d) => {
                for (t, s) in &xticks {
                    k.text(
                        g,
                        xs_in(plot, d, *t),
                        base,
                        s.as_str(),
                        &ax,
                        TextAnchor::Middle,
                    );
                }
            }
        }
    }
    let (_, cy) = plot.center();
    if let Some(t) = &spec.y.title {
        g.push(rotated_text(
            &k.fit(t, &ax, plot.height),
            &ax,
            area.x + lh / 2.0,
            cy,
            -90.0,
        ));
    }
    if right_marks && let Some(t) = &spec.y2.title {
        g.push(rotated_text(
            &k.fit(t, &ax, plot.height),
            &ax,
            area.right() - lh / 2.0,
            cy,
            90.0,
        ));
    }
    if let Some(t) = &spec.x.title {
        k.text_mid(
            g,
            plot.x + plot.width / 2.0,
            area.bottom() - lh / 2.0,
            k.fit(t, &ax, plot.width),
            &ax,
            TextAnchor::Middle,
        );
    }
}

/// The category labels under the bands (every k-th one when they crowd).
fn band_labels(k: &Kit<'_>, f: &Frame<'_>, g: &mut Group, base: f64) {
    let ax = k.axis_style();
    let n = f.n;
    if n == 0 {
        return;
    }
    let labels: Vec<String> = (0..n).map(|i| short(f.data.cat(i), 20)).collect();
    let widest = labels.iter().map(|l| k.tw(l, &ax)).fold(0.0, f64::max) + 6.0;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let every = ((n as f64 * widest / f.plot.width).ceil().max(1.0) as usize).clamp(1, n);
    let room = f.plot.width / n as f64 * every as f64;
    for (i, l) in labels.iter().enumerate().step_by(every) {
        let (x0, bw) = f.band(i);
        k.text(
            g,
            x0 + bw / 2.0,
            base,
            k.fit(l, &ax, room),
            &ax,
            TextAnchor::Middle,
        );
    }
}

/// Where a data label goes from its point.
#[derive(Clone, Copy)]
enum Side {
    Above,
    Below,
    Centre,
}

/// The text of mark `m`'s label at row `i`.
fn label_text(k: &Kit<'_>, f: &Frame<'_>, m: &Mark, i: usize, max_abs: f64) -> Option<String> {
    match m.label? {
        Ref::Category => Some(f.data.cat(i).to_owned()).filter(|s| !s.is_empty()),
        Ref::Value(c) => match f.data.value(c, i) {
            Some(v) => {
                let fmt = f.data.formats.get(c).and_then(Option::as_deref);
                let style = NumberStyle::from_format_in(fmt, k.culture);
                Some(compact_label_in(v, max_abs, &style, m.decimals, k.culture))
            }
            // a measure returning text is its own label
            None => f.data.text(c, i).map(str::to_owned),
        },
    }
}

/// Draws mark `m` (`mi` in the marks) into `g` and its data labels into
/// `labels`; `slot`: the bar slots of a band and this bar's.
fn mark(
    k: &Kit<'_>,
    f: &Frame<'_>,
    m: &Mark,
    mi: usize,
    slot: (usize, usize),
    g: &mut Group,
    labels: &mut Group,
) {
    let n = f.n;
    let crange = match m.color {
        Some(Fill::ByValue(r, _)) => f.range(r),
        _ => None,
    };
    let srange = match m.size {
        Some(Size::ByValue(r, _, _)) => f.range(r),
        _ => None,
    };
    let lmax = match m.label {
        Some(Ref::Value(c)) => f.data.max_abs(c),
        _ => 0.0,
    };
    let ls = k.style(9.0, k.fg2());
    let mut put = |i: usize, x: f64, y: f64, side: Side, gap: f64, ink: Option<Color>| {
        let Some(s) = label_text(k, f, m, i, lmax) else {
            return;
        };
        let style = match ink {
            Some(c) => k.style(9.0, c),
            None => ls.clone(),
        };
        match side {
            Side::Above => k.text(labels, x, y - gap, s, &style, TextAnchor::Middle),
            Side::Below => k.text(
                labels,
                x,
                y + gap + style.ascent(),
                s,
                &style,
                TextAnchor::Middle,
            ),
            Side::Centre => k.text_mid(labels, x, y, s, &style, TextAnchor::Middle),
        }
    };
    match m.kind {
        MarkType::Bar | MarkType::Rect => {
            let (nb, j) = if m.kind == MarkType::Bar {
                slot
            } else {
                (1, 0)
            };
            for i in 0..n {
                let Some(v) = m.y.as_ref().and_then(|e| f.y_value(e, i)) else {
                    continue;
                };
                let (x0, x1) = match (f.x, &m.x, &m.x2) {
                    (None, _, _) => {
                        let (x0, bw) = f.band(i);
                        let sub = bw / nb.max(1) as f64;
                        (x0 + sub * j as f64, x0 + sub * (j as f64 + 1.0))
                    }
                    (Some(_), Some(a), Some(b)) => {
                        let (Some(a), Some(b)) = (f.x_value(a, i), f.x_value(b, i)) else {
                            continue;
                        };
                        let (a, b) = (f.xs(a), f.xs(b));
                        (a.min(b), a.max(b))
                    }
                    _ => continue,
                };
                // a stacked segment starts where the one below it ends
                let seg = f.stack_at(mi, i);
                let base = match seg {
                    Some((b, _, _)) => f.ys(b.clamp(f.y.0, f.y.1)),
                    None => f.base(m, i),
                };
                let from = seg.map_or(0.0, |s| s.0);
                let len = seg.map_or(v, |s| s.1);
                let c = f.color_at(m, mi, i, crange);
                let yv = f.ys(from + len);
                let (y0, y1) = (yv.min(base), yv.max(base));
                bar(
                    g,
                    x0,
                    y0,
                    x1 - x0,
                    y1 - y0,
                    Some(Paint::new(c, m.opacity)),
                    None,
                );
                let cx = (x0 + x1) / 2.0;
                if seg.is_some() {
                    if y1 - y0 >= ls.line_height() {
                        let ink = if prefers_white_text(c) {
                            Color::WHITE
                        } else {
                            k.fg()
                        };
                        put(i, cx, (y0 + y1) / 2.0, Side::Centre, 0.0, Some(ink));
                    }
                } else if yv <= base {
                    put(i, cx, y0, Side::Above, 4.0, None);
                } else {
                    put(i, cx, y1, Side::Below, 4.0, None);
                }
            }
        }
        MarkType::Line | MarkType::Area => {
            let mut runs: Vec<Vec<(f64, f64, usize)>> = vec![Vec::new()];
            for i in 0..n {
                let p = match (&m.x, &m.y) {
                    (Some(xe), Some(ye)) => f.x_pos(xe, i).zip(f.y_value(ye, i).map(|v| f.ys(v))),
                    _ => None,
                };
                match p {
                    Some((x, y)) => {
                        if let Some(r) = runs.last_mut() {
                            r.push((x, y, i));
                        }
                    }
                    None => {
                        if runs.last().is_some_and(|r| !r.is_empty()) {
                            runs.push(Vec::new());
                        }
                    }
                }
            }
            let c = f.mark_color(m, mi);
            for r in runs.iter().filter(|r| !r.is_empty()) {
                let pts: Vec<(f64, f64)> = r.iter().map(|(x, y, _)| (*x, *y)).collect();
                if m.kind == MarkType::Line {
                    let width = f.size_at(m, 0, 2.0, srange);
                    polyline(g, &pts, Stroke::new(c, width).with_opacity(m.opacity));
                } else if pts.len() >= 2 {
                    let mut poly = pts.clone();
                    poly.extend(r.iter().rev().map(|(x, _, i)| (*x, f.base(m, *i))));
                    polygon(g, &poly, Some(Paint::new(c, m.opacity)), None);
                }
                for (x, y, i) in r {
                    put(*i, *x, *y, Side::Above, 8.0, None);
                }
            }
        }
        MarkType::Point | MarkType::Text => {
            let (Some(xe), Some(ye)) = (&m.x, &m.y) else {
                return;
            };
            for i in 0..n {
                let Some(x) = f.x_pos(xe, i) else { continue };
                // a text mark on a text value: in the plot's middle
                let y = match f.y_value(ye, i) {
                    Some(v) => f.ys(v),
                    None if m.kind == MarkType::Text && f.text_at(ye, i) => {
                        f.plot.y + f.plot.height / 2.0
                    }
                    None => continue,
                };
                let c = f.color_at(m, mi, i, crange);
                if m.kind == MarkType::Point {
                    let r = f.size_at(m, i, 4.0, srange);
                    dot(g, x, y, r, Some(Paint::new(c, m.opacity)), None);
                    put(i, x, y, Side::Above, r + 4.0, None);
                } else if let Some(s) = label_text(k, f, m, i, lmax) {
                    let pt = f.size_at(m, i, 11.0, srange) * 0.75;
                    let style = k.style(pt, c);
                    k.text_mid(g, x, y, s, &style, TextAnchor::Middle);
                }
            }
        }
        MarkType::Rule => {
            let stroke = Stroke::new(f.mark_color(m, mi), f.size_at(m, 0, 1.0, srange))
                .with_opacity(m.opacity);
            let (top, bottom) = (f.plot.y, f.plot.bottom());
            match (&m.x, &m.y) {
                (None, Some(Enc::Num(v))) => {
                    let y = f.ys(*v);
                    g.line(f.plot.x, y, f.plot.right(), y, stroke);
                }
                (None, Some(ye)) => {
                    for i in 0..n {
                        let Some(v) = f.y_value(ye, i) else { continue };
                        let y = f.ys(v);
                        let (x0, x1) = match f.x {
                            None => {
                                let (x0, bw) = f.band(i);
                                (x0, x0 + bw)
                            }
                            Some(_) => match f.x_pos(&Enc::Field(Ref::Category), i) {
                                Some(x) => (x - 5.0, x + 5.0),
                                None => continue,
                            },
                        };
                        g.line(x0, y, x1, y, stroke.clone());
                    }
                }
                (Some(xe @ (Enc::Num(_) | Enc::Text(_))), None) => {
                    if let Some(x) = f.x_pos(xe, 0) {
                        g.line(x, top, x, bottom, stroke);
                    }
                }
                (Some(xe), None) => {
                    for i in 0..n {
                        if let Some(x) = f.x_pos(xe, i) {
                            g.line(x, top, x, bottom, stroke.clone());
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

/// "Can't display this spec" and the reason, centred in the visual.
fn refusal(k: &Kit<'_>, g: &mut Group, message: &str) {
    let (w, h) = (k.w, k.h);
    if !(w.is_finite() && h.is_finite() && w > 2.0 && h > 2.0) {
        return;
    }
    let title_style = k.ctx.theme.text_class("semiboldLabel");
    let msg_style = k.ctx.theme.text_class("smallLightLabel");
    let icon = 16.0_f64.min(h).min(w);
    let title_h = title_style.line_height();
    let msg_lh = msg_style.line_height();
    let room = (h - icon - 4.0 - title_h).max(0.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let max_lines = ((room / msg_lh).floor().max(0.0) as usize).min(4);
    let lines = if max_lines > 0 {
        wrap(
            k.ctx.fonts,
            &short(message, 600),
            &msg_style,
            w - 8.0,
            Some(max_lines),
        )
    } else {
        Vec::new()
    };
    let show_title = h >= icon + 4.0 + title_h;
    let block = icon + if show_title { 4.0 + title_h } else { 0.0 } + msg_lh * lines.len() as f64;
    let cx = w / 2.0;
    let mut y = ((h - block) / 2.0).max(0.0);
    g.push(warning_icon(cx, y + icon / 2.0, icon, WARNING_COLOR));
    y += icon;
    if show_title {
        y += 4.0;
        let t = k.fit("Can't display this spec", &title_style, w - 4.0);
        k.text(
            g,
            cx,
            y + title_style.ascent(),
            t,
            &title_style,
            TextAnchor::Middle,
        );
        y += title_h;
    }
    for line in lines {
        k.text(
            g,
            cx,
            y + msg_style.ascent(),
            line,
            &msg_style,
            TextAnchor::Middle,
        );
        y += msg_lh;
    }
}

/// Draws the spec chart (see the module docs).
pub(super) fn draw(k: &Kit<'_>, g: &mut Group) -> bool {
    let text = k.o.text("spec", "json").filter(|t| !t.trim().is_empty());
    let spec = match parse_text(text.as_deref().unwrap_or(DEFAULT_SPEC)) {
        Ok(s) => s,
        Err(e) => {
            refusal(k, g, &e);
            return true;
        }
    };
    let data = SpecData::from_kit(k);
    if data.rows() == 0 {
        return false;
    }
    layout(k, &spec, &data, k.w, k.h, g);
    true
}

// ---------------------------------------------------------------------------
// A kit without a report (tests and fuzzing)
// ---------------------------------------------------------------------------

/// Runs `work` with a kit over an empty data view in a `w` × `h` visual
/// with the default theme and `objects` as its formatting.
pub(crate) fn with_kit<R>(w: f64, h: f64, objects: Json, work: impl FnOnce(&Kit<'_>) -> R) -> R {
    use crate::dataview::{DataView, TableData};
    use crate::layout::{VisualFrame, VisualHeader};
    use crate::query::InteractionState;
    use crate::scene::Insets;
    use crate::text::FontBook;
    use crate::theme::ThemeResolver;

    let r = Rect::new(0.0, 0.0, w, h);
    let frame = VisualFrame {
        name: "spec".into(),
        visual_type: "dashcraftSpec".into(),
        is_group: false,
        parent_group: None,
        z: 0.0,
        tab_order: None,
        outer: r,
        inner: r,
        content: r,
        padding: Insets::ZERO,
        radius: 0.0,
        title: None,
        subtitle: None,
        background: None,
        border: None,
        drop_shadow: None,
        header: VisualHeader::default(),
        hidden: false,
    };
    let visual = pbi_model::Visual {
        name: "spec".into(),
        visual_type: "dashcraftSpec".into(),
        objects,
        ..Default::default()
    };
    let theme = ThemeResolver::default();
    let state = InteractionState::new();
    let ctx = super::super::VisualCtx {
        frame: &frame,
        visual: &visual,
        theme: &theme,
        fonts: FontBook::shared(),
        data: None,
        state: &state,
        nav: &super::super::navigator::EMPTY,
    };
    let dv = DataView::default();
    let table = TableData::default();
    let mut k = Kit::new(&ctx, &dv, &table);
    k.w = w;
    k.h = h;
    work(&k)
}

/// Synthetic data for fuzzing: text and number categories, blanks,
/// negatives, huge values and a text measure.
fn fuzz_data() -> SpecData {
    let n = 12;
    SpecData {
        cats: (0..n)
            .map(|i| match i {
                0 => String::new(),
                1 => "2024-01-31".into(),
                _ => format!("c{i}"),
            })
            .collect(),
        cat_nums: (0..n)
            .map(|i| (i % 3 != 0).then_some(i as f64 * 7.0 - 20.0))
            .collect(),
        values: vec![
            (0..n).map(|i| Some(i as f64 * 10.0 - 30.0)).collect(),
            (0..n)
                .map(|i| match i {
                    2 => None,
                    5 => Some(1e300),
                    7 => Some(-1e300),
                    _ => Some(i as f64),
                })
                .collect(),
            (0..n).map(|_| None).collect(),
        ],
        texts: vec![
            Vec::new(),
            Vec::new(),
            (0..n).map(|i| Some(format!("t{i}"))).collect(),
        ],
        names: vec!["A".into(), String::new(), "Text".into()],
        formats: vec![Some("#,0.00".into()), None, None],
        ..SpecData::default()
    }
}

/// Parses `data` as spec text and lays it out (or its refusal) over
/// synthetic data at hostile and ordinary sizes. Never panics.
pub fn fuzz(data: &[u8]) {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let parsed = parse_text(text);
    let rows = fuzz_data();
    for (w, h) in [
        (300.0, 200.0),
        (0.0, 0.0),
        (2.0, 2.0),
        (1e9, 1e9),
        (f64::NAN, 10.0),
        (-5.0, 100.0),
    ] {
        with_kit(w, h, Json::Null, |k| {
            let mut g = Group::new();
            match &parsed {
                Ok(spec) => layout(k, spec, &rows, w, h, &mut g),
                Err(e) => refusal(k, &mut g, e),
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::scene::Node;

    fn data(cats: &[&str], values: &[&[Option<f64>]]) -> SpecData {
        SpecData {
            cats: cats.iter().map(|c| (*c).to_owned()).collect(),
            cat_nums: cats.iter().map(|c| c.parse::<f64>().ok()).collect(),
            values: values.iter().map(|v| v.to_vec()).collect(),
            ..SpecData::default()
        }
    }

    fn abc() -> SpecData {
        data(
            &["a", "b", "c"],
            &[
                &[Some(100.0), Some(200.0), Some(442.0)],
                &[Some(3.0), None, Some(1.0)],
            ],
        )
    }

    fn spec(v: Json) -> Spec {
        match parse(&v) {
            Ok(s) => s,
            Err(e) => panic!("{v}: {e}"),
        }
    }

    fn run(s: &Spec, d: &SpecData, w: f64, h: f64) -> Group {
        with_kit(w, h, Json::Null, |k| {
            let mut g = Group::new();
            layout(k, s, d, w, h, &mut g);
            g
        })
    }

    fn walk<'a>(g: &'a Group, out: &mut Vec<&'a Node>) {
        for c in &g.children {
            out.push(c);
            if let Node::Group(child) = c {
                walk(child, out);
            }
        }
    }

    fn nodes(g: &Group) -> Vec<&Node> {
        let mut out = Vec::new();
        walk(g, &mut out);
        out
    }

    /// The filled rectangles (bars) as (x, y, w, h).
    fn rects(g: &Group) -> Vec<(f64, f64, f64, f64)> {
        nodes(g)
            .into_iter()
            .filter_map(|n| match n {
                Node::Rect(r) if r.fill.is_some() && r.radius == 0.0 => {
                    Some((r.rect.x, r.rect.y, r.rect.width, r.rect.height))
                }
                _ => None,
            })
            .collect()
    }

    fn texts(g: &Group, anchor: TextAnchor) -> Vec<String> {
        nodes(g)
            .into_iter()
            .filter_map(|n| match n {
                Node::Text(t) if t.anchor == anchor => Some(t.text.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn bad_specs_are_refused_with_their_place() {
        let cases = [
            (json!([]), "JSON object"),
            (json!({"marks": []}), "spec.marks"),
            (json!({"marks": [{"type": "pie"}]}), "marks[0].type"),
            (
                json!({"marks": [{"type": "bar", "colour": "#000000"}]}),
                "unknown key `colour`",
            ),
            (
                json!({"marks": [{"type": "bar", "color": "red"}]}),
                "#RRGGBB",
            ),
            (
                json!({"marks": [{"type": "bar", "y": "category"}]}),
                "marks[0].y",
            ),
            (
                json!({"marks": [{"type": "bar", "y": "value.16"}]}),
                "value.N",
            ),
            (
                json!({"marks": [{"type": "bar"}], "x": {"scale": "linear"}}),
                "band x scale",
            ),
            (
                json!({"marks": [{"type": "point", "x": "value"}]}),
                "linear",
            ),
            (json!({"marks": [{"type": "rule"}]}), "a rule takes"),
            (json!({"marks": [{"type": "text"}]}), "label"),
            (
                json!({"marks": [{"type": "rect", "x": "value"}], "x": {"scale": "linear"}}),
                "x2",
            ),
            (
                json!({"version": 2, "marks": [{"type": "bar"}]}),
                "spec.version: 1 is the version DashCraft reads",
            ),
            (
                json!({"padding": 1e9, "marks": [{"type": "bar"}]}),
                "spec.padding",
            ),
            (
                json!({"marks": [{"type": "bar", "name": "x".repeat(300)}]}),
                "200 characters",
            ),
            (
                json!({"marks": [{"type": "point", "x": {"value": "2024-99-01"}}], "x": {"scale": "time"}}),
                "ISO",
            ),
            (
                json!({"marks": [{"type": "bar"}], "text": {}}),
                "spec.text: not supported by DashCraft's spec chart",
            ),
            (
                json!({"marks": [{"type": "bar"}], "facet": {"columns": 2}}),
                "spec.facet: not supported",
            ),
            (
                json!({"marks": [{"type": "bar"}], "style": true}),
                "spec.style",
            ),
            (
                json!({"marks": [{"type": "bar"}], "palette": []}),
                "spec.palette",
            ),
        ];
        for (v, want) in cases {
            match parse(&v) {
                Ok(_) => panic!("{v} parsed"),
                Err(e) => assert!(e.contains(want), "{v}: {e}"),
            }
        }
        let marks: Vec<Json> = (0..17).map(|_| json!({"type": "bar"})).collect();
        assert!(parse(&json!({"marks": marks})).is_err());
        // the look options of other tools are accepted and ignored
        assert!(
            parse(&json!({"$schema": "x", "style": {"preset": "x"}, "marks": [{"type": "bar"}]}))
                .is_ok()
        );
    }

    #[test]
    fn size_and_depth_are_capped() {
        let big = format!(
            "{{\"marks\": [{{\"type\": \"bar\", \"name\": \"{}\"}}]}}",
            " ".repeat(MAX_SPEC_BYTES)
        );
        assert!(parse_text(&big).is_err_and(|e| e.contains("bytes")));
        assert!(parse_text("{").is_err_and(|e| e.contains("JSON")));
        let deep = format!(
            "{{\"style\": {}1{}, \"marks\": [{{\"type\": \"bar\"}}]}}",
            "{\"a\": ".repeat(20),
            "}".repeat(20)
        );
        assert!(parse_text(&deep).is_err_and(|e| e.contains("nests deeper")));
        // far deeper than serde's own limit: refused, never a stack overflow
        let deeper = format!("{}{}", "[".repeat(5000), "]".repeat(5000));
        assert!(parse_text(&deeper).is_err());
    }

    #[test]
    fn stacking_and_sorting_are_checked() {
        for (sp, want) in [
            (
                json!({"marks": [{"type": "line", "stack": true}]}),
                "marks[0].stack: only bars stack",
            ),
            (
                json!({"marks": [{"type": "bar", "y2": 5, "stack": true}]}),
                "marks[0]: a stacked bar takes",
            ),
            (
                json!({"marks": [{"type": "bar", "y": {"value": 5}, "stack": true}]}),
                "marks[0]: a stacked bar takes",
            ),
            (
                json!({"marks": [{"type": "bar", "stack": 1}]}),
                "marks[0].stack",
            ),
            (
                json!({"x": {"scale": "linear", "sort": {"field": "value"}}, "marks": [{"type": "point"}]}),
                "spec.x.sort: only a band scale",
            ),
            (
                json!({"y": {"sort": {"field": "value"}}, "marks": [{"type": "bar"}]}),
                "spec.y.sort: only the x axis",
            ),
            (
                json!({"x": {"sort": {"field": "value", "order": "up"}}, "marks": [{"type": "bar"}]}),
                "spec.x.sort.order",
            ),
            (
                json!({"x": {"sort": "value"}}),
                "spec.x.sort: {field, order?}",
            ),
            (
                json!({"x": {"sort": {"field": "stack"}}, "marks": [{"type": "bar"}]}),
                "no mark has `stack`",
            ),
            (
                json!({"marks": [{"type": "bar", "stack": true}, {"type": "bar", "y": "value.1", "stack": "percent"}]}),
                "stacks the same way",
            ),
            (
                json!({"marks": [{"type": "bar", "stack": "percent"}, {"type": "line", "y": "value.1"}]}),
                "right axis",
            ),
            (
                json!({"y2": {}, "marks": [{"type": "bar"}]}),
                "spec.y2: no mark reads the right axis",
            ),
        ] {
            match parse(&sp) {
                Ok(_) => panic!("{sp} parsed"),
                Err(e) => assert!(e.contains(want), "{sp}: {e}"),
            }
        }
    }

    #[test]
    fn bars_stand_on_the_baseline_in_their_band() {
        let s = spec(json!({"marks": [{"type": "bar"}], "y": {"grid": false}}));
        let one = data(
            &["a", "b", "c"],
            &[&[Some(100.0), Some(200.0), Some(442.0)]],
        );
        let g = run(&s, &one, 300.0, 200.0);
        let r = rects(&g);
        assert_eq!(r.len(), 3);
        // equal bands, 80 % wide, tallest last, all on one baseline
        let base = r[0].1 + r[0].3;
        assert!(r.iter().all(|b| (b.1 + b.3 - base).abs() < 1e-6), "{r:?}");
        assert!((r[1].0 - r[0].0 - (r[2].0 - r[1].0)).abs() < 1e-6);
        assert!(r[2].3 > r[1].3 && r[1].3 > r[0].3);
        assert!((r[2].3 / r[0].3 - 4.42).abs() < 1e-6);
        // the y axis: 0 … 500
        let ticks = texts(&g, TextAnchor::End);
        assert_eq!(ticks.first().map(String::as_str), Some("0"));
        assert_eq!(ticks.last().map(String::as_str), Some("500"));
        assert_eq!(texts(&g, TextAnchor::Middle), ["a", "b", "c"]);
    }

    #[test]
    fn a_missing_value_breaks_a_line() {
        let s = spec(json!({"marks": [{"type": "line", "y": "value.1"}]}));
        let paths = nodes(&run(&s, &abc(), 300.0, 200.0))
            .into_iter()
            .filter(|n| matches!(n, Node::Path(_)))
            .count();
        // a, (b missing), c: two runs of one point each, so no path
        assert_eq!(paths, 0);
        let whole = spec(json!({"marks": [{"type": "line"}]}));
        let one = data(&["a", "b", "c"], &[&[Some(1.0), Some(2.0), Some(3.0)]]);
        let paths = nodes(&run(&whole, &one, 300.0, 200.0))
            .into_iter()
            .filter(|n| matches!(n, Node::Path(_)))
            .count();
        assert_eq!(paths, 1);
    }

    #[test]
    fn stacked_bars_pile_up_in_one_slot() {
        let d = data(
            &["a", "b"],
            &[
                &[Some(100.0), Some(50.0)],
                &[Some(30.0), Some(-20.0)],
                &[Some(60.0), Some(40.0)],
            ],
        );
        let s = spec(json!({"legend": false, "marks": [
            {"type": "bar", "y": "value", "stack": true},
            {"type": "bar", "y": "value.1", "stack": true},
            {"type": "bar", "y": "value.2", "stack": true}
        ]}));
        let r = rects(&run(&s, &d, 300.0, 200.0));
        assert_eq!(r.len(), 6);
        // marks in order, rows in order: a0 b0 a1 b1 a2 b2
        let (a0, a1, a2) = (r[0], r[2], r[4]);
        assert!(a0.0 == a1.0 && a1.0 == a2.0 && a0.2 == a2.2);
        assert!((a1.1 + a1.3 - a0.1).abs() < 1e-6, "{a0:?} {a1:?}");
        assert!((a2.1 + a2.3 - a1.1).abs() < 1e-6, "{a1:?} {a2:?}");
        // row b: the negative segment hangs below zero, where b0 starts
        let (b0, b1) = (r[1], r[3]);
        assert!((b1.1 - (b0.1 + b0.3)).abs() < 1e-6, "{b0:?} {b1:?}");
        // grouped bars beside a stack take a slot of their own
        let grouped = spec(json!({"legend": false, "marks": [
            {"type": "bar", "y": "value", "stack": true},
            {"type": "bar", "y": "value.1", "stack": true},
            {"type": "bar", "y": "value.2"}
        ]}));
        let r = rects(&run(&grouped, &d, 300.0, 200.0));
        assert!(
            r[0].0 == r[2].0 && r[4].0 >= r[0].0 + r[0].2 - 1e-6,
            "{r:?}"
        );
        // a 100 % stack fills the plot's height
        let pct = spec(json!({"legend": false, "marks": [
            {"type": "bar", "y": "value", "stack": "percent"},
            {"type": "bar", "y": "value.2", "stack": "percent"}
        ]}));
        let g = run(&pct, &d, 300.0, 200.0);
        let r = rects(&g);
        let total = r[0].3 + r[2].3;
        assert!((total - (r[1].3 + r[3].3)).abs() < 1e-6, "{r:?}");
        assert_eq!(
            texts(&g, TextAnchor::End).last().map(String::as_str),
            Some("100%")
        );
    }

    #[test]
    fn a_sorted_band_scale_orders_its_rows() {
        let d = data(
            &["a", "b", "c", "d"],
            &[&[Some(5.0), None, Some(9.0), Some(1.0)]],
        );
        let s = spec(
            json!({"x": {"sort": {"field": "value", "order": "descending"}}, "marks": [{"type": "bar"}]}),
        );
        let g = run(&s, &d, 300.0, 200.0);
        let r = rects(&g);
        assert_eq!(r.len(), 3);
        assert!(r[0].0 < r[1].0 && r[1].0 < r[2].0);
        assert!(r[0].3 > r[1].3 && r[1].3 > r[2].3, "{r:?}");
        // the band labels follow: c, a, d, then b (no value) last
        assert_eq!(texts(&g, TextAnchor::Middle), ["c", "a", "d", "b"]);
        // by category: numbers before texts
        let mixed = data(
            &["b", "3", "a", "1"],
            &[&[Some(1.0), Some(2.0), Some(3.0), Some(4.0)]],
        );
        let s = spec(json!({"x": {"sort": {"field": "category"}}, "marks": [{"type": "bar"}]}));
        assert_eq!(
            texts(&run(&s, &mixed, 300.0, 200.0), TextAnchor::Middle),
            ["1", "3", "a", "b"]
        );
    }

    #[test]
    fn a_plain_series_repeats_over_the_measures() {
        let s = spec(json!({"marks": [{"type": "bar"}, {"type": "rule", "y": {"value": 150}}]}));
        let mut d = abc();
        d.names = vec!["Sales".into(), "Cost".into()];
        let (r, hidden) = resolve(&s, &d, &[Color::BLACK, Color::WHITE]);
        assert_eq!(hidden, 0);
        assert_eq!(r.marks.len(), 3);
        assert_eq!(r.marks[0].name.as_deref(), Some("Sales"));
        assert_eq!(r.marks[2].name.as_deref(), Some("Cost"));
        assert_eq!(r.marks[2].y, Some(Enc::Field(Ref::Value(1))));
        // a spec reading one measure in its own way leaves the other undrawn
        let own = spec(json!({"marks": [{"type": "point", "label": "category"}]}));
        assert_eq!(resolve(&own, &d, &[]).1, 1);
        let g = run(&own, &d, 300.0, 200.0);
        assert!(
            texts(&g, TextAnchor::Start)
                .iter()
                .any(|t| t.starts_with("1 of 2 measures not drawn"))
        );
    }

    #[test]
    fn the_right_axis_has_its_own_scale() {
        let s = spec(json!({"marks": [
            {"type": "bar", "y": "value"},
            {"type": "line", "y": {"field": "value.1", "axis": "right"}}
        ], "y2": {"title": "Units"}}));
        let d = data(
            &["a", "b"],
            &[&[Some(1000.0), Some(2000.0)], &[Some(3.0), Some(4.0)]],
        );
        let g = run(&s, &d, 400.0, 250.0);
        let right = texts(&g, TextAnchor::Start);
        assert!(right.iter().any(|t| t == "4"), "{right:?}");
        assert!(texts(&g, TextAnchor::End).iter().any(|t| t.contains("2")));
    }

    #[test]
    fn colours_and_sizes_by_value_span_their_range() {
        let s = spec(
            json!({"x": {"scale": "linear"}, "legend": false, "marks": [{"type": "point",
            "x": "value", "y": "value.1",
            "color": {"field": "value", "range": ["#000000", "#FFFFFF"]},
            "size": {"field": "value", "range": [2, 10]}}]}),
        );
        let d = data(
            &["a", "b", "c"],
            &[
                &[Some(0.0), Some(5.0), Some(10.0)],
                &[Some(1.0), Some(2.0), Some(3.0)],
            ],
        );
        let dots: Vec<(f64, Option<Color>)> = nodes(&run(&s, &d, 300.0, 200.0))
            .into_iter()
            .filter_map(|n| match n {
                Node::Rect(r) if r.radius > 0.0 => Some((r.radius, r.fill.map(|p| p.color))),
                _ => None,
            })
            .collect();
        assert_eq!(dots.len(), 3);
        assert_eq!(dots[0], (2.0, Some(Color::rgb(0, 0, 0))));
        assert_eq!(dots[2], (10.0, Some(Color::rgb(255, 255, 255))));
    }

    /// Hostile sizes and values never panic and keep the output bounded.
    #[test]
    fn hostile_layouts_are_bounded() {
        let s = spec(
            json!({"y": {"min": -1e15, "max": 1e15}, "x": {"scale": "linear"},
            "marks": [{"type": "point", "x": "value", "y": "value.1", "size": {"field": "value", "range": [0, 200]}}]}),
        );
        let d = SpecData {
            values: vec![
                (0..5000).map(|i| Some(i as f64 * 1e12)).collect(),
                vec![Some(f64::NAN), None],
            ],
            ..SpecData::default()
        };
        for (w, h) in [
            (0.0, 0.0),
            (1e9, 1e9),
            (f64::NAN, 10.0),
            (300.0, 200.0),
            (-5.0, 100.0),
        ] {
            let n = nodes(&run(&s, &d, w, h)).len();
            assert!(n <= MAX_ROWS * 2 + 400, "{w}x{h}: {n}");
        }
        let flat = spec(json!({"marks": [{"type": "bar"}], "y": {"min": 5, "max": 5}}));
        assert!(!run(&flat, &abc(), 300.0, 200.0).is_empty());
        let many = SpecData {
            cats: (0..MAX_ROWS * 3).map(|i| format!("c{i}")).collect(),
            values: (0..MAX_VALUES + 4)
                .map(|k| (0..MAX_ROWS).map(|i| Some((i * k) as f64)).collect())
                .collect(),
            ..SpecData::default()
        };
        let sorted = spec(
            json!({"x": {"sort": {"field": "value"}}, "marks": [{"type": "bar", "label": "value"}, {"type": "line"}]}),
        );
        for (w, h) in [(1e9, 1e9), (f64::NAN, 10.0), (300.0, 200.0), (2.0, 2.0)] {
            let n = nodes(&run(&sorted, &many, w, h)).len();
            assert!(n <= MAX_SERIES_MARKS * MAX_ROWS * 2 + 400, "{w}x{h}: {n}");
        }
        for bytes in [
            &b"\xff\xfe"[..],
            b"",
            b"null",
            b"{\"marks\":[{\"type\":\"area\",\"y\":\"value.1\",\"y2\":{\"value\":-1e15}}]}",
            b"{\"x\":{\"scale\":\"time\"},\"marks\":[{\"type\":\"rule\",\"x\":{\"value\":\"2024-01-31\"}},{\"type\":\"point\"}]}",
            b"{\"marks\":[{\"type\":\"text\",\"label\":\"value.2\",\"y\":\"value.2\"}]}",
        ] {
            fuzz(bytes);
        }
    }
}
