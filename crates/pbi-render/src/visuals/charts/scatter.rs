//! Scatter and bubble charts (`scatterChart`).
//!
//! Roles: `Category`/`Details` (one point per value), `Series`/`Legend`
//! (color per series value), `X`, `Y`, `Size` (bubbles), `Play` and
//! `Tooltips`. The query groups by Details × Legend (× Play), so every
//! (row, legend value) pair with a numeric X and Y is a point. A play axis
//! is not animated: only its first frame (the smallest play value) is
//! drawn.
//!
//! As in the service:
//!
//! - numeric X (`categoryAxis`) and Y (`valueAxis`) axes over the data
//!   extent (zero is not forced), rounded outwards as other value axes, with
//!   gridlines on both, axis titles (the X and Y field names), `start`/`end`,
//!   display units and precision. `bubbles.preventOverflow` makes room for
//!   the markers at the edges, which are cut off otherwise;
//! - markers are circles in the series color (`dataPoint.fill` per legend
//!   value or point, `defaultColor`, else the palette) with an outline.
//!   `bubbles.bubbleSize`, `bubbles.markerShape` (`circle`, `square`,
//!   `diamond`, `triangle`) and `markers.transparency`, the last two also per
//!   legend value, and `fillPoint.show` (hollow markers when off) apply;
//! - with `Size`, bubble areas are proportional to the size: "magnitude"
//!   scaling (0 to the largest magnitude) for single-sign data, "data
//!   range" scaling (smallest to largest value) when signs are mixed, or as
//!   set by `bubbles.markerRangeType`; radii range from 2px to 7.5% of the
//!   plot's shorter side (6–60px), times `2^(bubbleSize / 10)`. Larger
//!   bubbles are drawn first so small ones stay visible;
//! - category labels (`categoryLabels.show`, off by default: the Details
//!   value under the marker) and data labels (`labels.show`, off by
//!   default: the Y value right of the marker); a label that would leave
//!   the plot or overlap an earlier one tries the other sides, else is
//!   skipped;
//! - the legend (`legend.*`) lists the legend values when there is a legend
//!   field.
//!
//! Hit ids: every marker is `DataPoint{series, row}` (`series` indexes the
//! `Y` columns, one per legend value).

use std::collections::HashMap;

use pbi_engine::Value;
use pbi_model::DataType;

use crate::dataview::{BLANK_LABEL, CellValue, ColumnMeta, ValueColumn};
use crate::scene::{
    Clip, Color, Group, Paint, PathBuilder, PathData, PathNode, Rect, Stroke, TextAnchor,
};

use super::ChartCtx;
use super::analytics::Analytics;
use super::axis::{AxisKind, AxisSettings};
use super::bar::{BARE_LEFT, TICK_CENTER_EM, TICK_ROOM, TITLE_UNDER_BARE};
use super::cartesian::{
    PLOT_TOP, TICK_GAP, TICK_OFFSET, ValueAxis, axis_with, draw_value_labels, labels_width,
    room_for_markers,
};
use super::colors::{series_colors, series_objects};
use super::format::{NumberStyle, data_label_in, decimals_for_step, number_in};
use super::labels::{
    DataLabels, baseline_centered, line_height, rotated_text, tailor, upright_middle, width,
};
use super::legend::{Legend, LegendItem, Mark};
use super::scale::{self, LinearScale};

/// Most points drawn (Power BI's scatter limit).
pub const MAX_POINTS: usize = 10_000;
/// Marker radius without a `Size` field at `bubbles.bubbleSize` 0.
pub const MARKER_RADIUS: f64 = 6.0;
/// Whole numbers below this are written without separators on the X axis, as if they were years.
const PLAIN_BELOW: f64 = 10_000.0;
/// Default of `bubbles.bubbleSize` without a `Size` field.
const DEFAULT_SIZE: f64 = -10.0;
/// Growth of a marker per step of `bubbles.bubbleSize`.
const SIZE_STEP: f64 = 0.03;
/// Width of a marker's outline.
const OUTLINE: f64 = 1.0;
/// Default of `markers.transparency`.
const DEFAULT_TRANSPARENCY: f64 = 15.0;
/// Smallest bubble radius.
pub const MIN_BUBBLE_RADIUS: f64 = 2.0;
/// Gap between a marker and its label.
const LABEL_GAP: f64 = 2.0;
/// Gaps tried for a label that is pushed away from its marker.
const LABEL_GAPS: [f64; 3] = [LABEL_GAP, 8.0, 14.0];
/// Opacity of the line from a marker to such a label.
const LEADER_OPACITY: f64 = 0.5;
/// Most labels drawn.
const MAX_LABELS: usize = 2_000;

/// Marker shape (`bubbles.markerShape`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkerShape {
    Circle,
    Square,
    Diamond,
    Triangle,
}

/// Half the side of a square marker, as a share of the radius.
const SQUARE_HALF: f64 = 0.89;

impl MarkerShape {
    /// Parses a shape name (case-insensitive); unknown → circle.
    pub fn parse(text: Option<&str>) -> Self {
        match text.unwrap_or("").trim().to_ascii_lowercase().as_str() {
            "square" => Self::Square,
            "diamond" => Self::Diamond,
            "triangle" => Self::Triangle,
            _ => Self::Circle,
        }
    }

    /// The shape with squares as wide as the circle.
    pub(super) fn full_path(self, x: f64, y: f64, r: f64) -> PathData {
        if self == Self::Square {
            return self.path(x, y, r / SQUARE_HALF);
        }
        self.path(x, y, r)
    }

    /// Outline of a marker with radius `r`.
    pub(super) fn path(self, cx: f64, cy: f64, r: f64) -> PathData {
        let mut b = PathBuilder::new();
        match self {
            Self::Circle => return PathData::pie_slice(cx, cy, r, 0.0, 0.0, 360.0),
            Self::Square => {
                let h = r * SQUARE_HALF;
                b.move_to(cx - h, cy - h)
                    .line_to(cx + h, cy - h)
                    .line_to(cx + h, cy + h)
                    .line_to(cx - h, cy + h);
            }
            Self::Diamond => {
                b.move_to(cx, cy - r)
                    .line_to(cx + r, cy)
                    .line_to(cx, cy + r)
                    .line_to(cx - r, cy);
            }
            Self::Triangle => {
                b.move_to(cx, cy - r)
                    .line_to(cx + r * 0.87, cy + r * 0.5)
                    .line_to(cx - r * 0.87, cy + r * 0.5);
            }
        }
        b.close();
        b.build()
    }
}

/// One plotted point.
#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    /// Hit id `(series, index)`.
    pub series: usize,
    pub index: usize,
    pub x: f64,
    pub y: f64,
    pub size: Option<f64>,
    /// Details label (category columns other than `Play`).
    pub label: String,
    pub y_formatted: String,
    pub color: Color,
    pub mark: Mark,
}

/// Points, legend entries and the axis fields of a scatter chart.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ScatterData {
    pub points: Vec<Point>,
    pub legend: Vec<LegendItem>,
    pub x_meta: Option<ColumnMeta>,
    pub y_meta: Option<ColumnMeta>,
    /// A `Size` field is bound.
    pub bubbles: bool,
}

fn number(c: Option<&CellValue>) -> Option<f64> {
    c.filter(|c| c.raw.is_numeric())
        .and_then(|c| c.raw.as_f64())
        .filter(|v| v.is_finite())
}

fn label_of(c: Option<&CellValue>) -> String {
    match c {
        Some(c) if !c.formatted.is_empty() => c.formatted.clone(),
        Some(c) if !c.is_blank() => c.raw.to_string(),
        _ => BLANK_LABEL.to_owned(),
    }
}

/// Reads the points of a scatter chart (see the module docs).
pub fn scatter_data(cc: &ChartCtx<'_>) -> ScatterData {
    let data = cc.data;
    let mut out = ScatterData::default();
    let Some(dv) = cc.dataview() else {
        return out;
    };
    let Some(cat) = dv.categorical.as_ref() else {
        return out;
    };
    let role = |meta_idx: usize, r: &str| {
        dv.meta(meta_idx)
            .is_some_and(|m| m.roles.iter().any(|x| x == r))
    };
    let (play, details): (Vec<usize>, Vec<usize>) = (0..cat.categories.len()).partition(|k| {
        cat.categories
            .get(*k)
            .is_some_and(|c| role(c.meta_idx, "Play"))
    });
    let n = data.len();
    let play_values = |i: usize| -> Vec<&Value> {
        play.iter()
            .filter_map(|k| cat.categories.get(*k))
            .map(|c| c.values.get(i).map_or(&Value::Blank, |v| &v.raw))
            .collect()
    };
    let lexi = |a: &[&Value], b: &[&Value]| {
        a.iter()
            .zip(b)
            .map(|(x, y)| x.total_cmp(y))
            .find(|o| o.is_ne())
            .unwrap_or(std::cmp::Ordering::Equal)
    };
    let first_frame: Option<Vec<&Value>> = if play.is_empty() {
        None
    } else {
        (0..n).map(play_values).min_by(|a, b| lexi(a, b))
    };
    let in_frame = |i: usize| {
        first_frame
            .as_ref()
            .is_none_or(|f| lexi(&play_values(i), f).is_eq())
    };
    let colors = cc.data_point_colors();
    let resolver = cc.resolver();
    let palette = series_colors(&colors, data, resolver);
    let mut siblings: HashMap<Option<&str>, Vec<&ValueColumn>> = HashMap::new();
    for vc in &cat.values {
        siblings.entry(series_name(vc)).or_default().push(vc);
    }
    let by_legend = data.series.iter().any(|sd| sd.legend_fill.is_some());
    for (s, sd) in data.series.iter().enumerate() {
        let Some(ycol) = cat.values.get(sd.column) else {
            continue;
        };
        if !role(ycol.meta_idx, "Y") {
            continue;
        }
        let same_label = siblings
            .get(&series_name(ycol))
            .map_or(&[][..], Vec::as_slice);
        let sibling = |r: &str| {
            (same_label.iter()).find(|vc| vc.is_same_series(ycol) && role(vc.meta_idx, r))
        };
        let Some(xcol) = sibling("X") else {
            continue;
        };
        let size = sibling("Size");
        if out.x_meta.is_none() {
            out.x_meta = dv.meta(xcol.meta_idx).cloned();
            out.y_meta = dv.meta(ycol.meta_idx).cloned();
        }
        out.bubbles |= size.is_some();
        let explicit = colors.scoped_color(&data.series_fields(sd));
        let own_place = by_legend && sd.legend_fill.is_none() && explicit.is_none();
        let color = palette
            .get(s)
            .copied()
            .filter(|_| !own_place)
            .unwrap_or_else(|| resolver.data_color(s));
        let own = series_objects(&cc.visual.visual.objects, &["bubbles", "markers"], data, sd);
        let own = cc.props.with_objects(&own);
        let own = own.objects();
        let transparency = own
            .number("markers", "transparency")
            .filter(|t| t.is_finite())
            .unwrap_or(DEFAULT_TRANSPARENCY);
        let mark = Mark {
            outlined: true,
            shape: MarkerShape::parse(own.text("bubbles", "markerShape").as_deref()),
            opacity: 1.0 - transparency.clamp(0.0, 100.0) / 100.0,
        };
        out.legend.push(LegendItem {
            line: None,
            mark: Some(mark),
            label: sd
                .series_label
                .clone()
                .unwrap_or_else(|| sd.measure_name.clone()),
            color,
        });
        let all = if sd.rows.is_empty() { 0..n } else { 0..0 };
        for i in all.chain(sd.rows.iter().copied()) {
            if out.points.len() >= MAX_POINTS {
                break;
            }
            if !in_frame(i) {
                continue;
            }
            let (Some(x), Some(y)) = (number(xcol.value(i)), number(ycol.value(i))) else {
                continue;
            };
            let mut fields = data.category_fields(i);
            fields.extend(data.series_fields(sd));
            let label = details
                .iter()
                .filter_map(|k| cat.categories.get(*k))
                .map(|c| label_of(c.values.get(i)))
                .collect::<Vec<_>>()
                .join(" ");
            out.points.push(Point {
                series: s,
                index: i,
                x,
                y,
                size: size.and_then(|c| number(c.value(i))),
                label,
                y_formatted: sd.formatted(i).to_owned(),
                color: colors
                    .scoped_color(&fields)
                    .or_else(|| sd.conditional_fill(i))
                    .unwrap_or(color),
                mark,
            });
        }
    }
    out
}

/// Bubble radius per point (see the module docs); `MARKER_RADIUS` × the
/// size factor without a `Size` field.
pub fn radii(sd: &ScatterData, max_radius: f64, mode: Option<&str>, factor: f64) -> Vec<f64> {
    if !sd.bubbles {
        return vec![MARKER_RADIUS * factor; sd.points.len()];
    }
    let rmin = MIN_BUBBLE_RADIUS;
    let rmax = (max_radius * factor).max(rmin);
    let sizes: Vec<f64> = sd.points.iter().filter_map(|p| p.size).collect();
    let lo = sizes.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = sizes.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let mode = mode.unwrap_or("auto").to_ascii_lowercase();
    let data_range = if mode.contains("range") {
        true
    } else if mode.contains("magnitude") {
        false
    } else {
        lo < 0.0 && hi > 0.0
    };
    let magnitude = sizes.iter().map(|s| s.abs()).fold(0.0, f64::max);
    sd.points
        .iter()
        .map(|p| {
            let Some(s) = p.size else { return rmin };
            let r = if data_range {
                let span = hi - lo;
                let t = if span.is_finite() && span > 0.0 {
                    ((s - lo) / span).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                (rmin * rmin + t * (rmax * rmax - rmin * rmin)).sqrt()
            } else if magnitude > 0.0 && magnitude.is_finite() {
                rmax * (s.abs() / magnitude).clamp(0.0, 1.0).sqrt()
            } else {
                rmin
            };
            if r.is_finite() { r.max(rmin) } else { rmin }
        })
        .collect()
}

/// Legend value of a column.
fn series_name(column: &ValueColumn) -> Option<&str> {
    column.series.as_ref().map(|s| s.formatted.as_str())
}

/// Data extent of `values`, widened when degenerate.
fn extent(values: impl Iterator<Item = f64>) -> (f64, f64) {
    let (lo, hi) = scale::value_domain(values, false);
    (lo, hi)
}

/// `true` for a whole number without a format of its own.
fn is_plain_whole(field: &ColumnMeta) -> bool {
    let format = field.format_string.as_deref().map_or("", str::trim);
    field.data_type == Some(DataType::Int64) && matches!(format, "" | "0")
}

/// Number of ticks of an axis; a single value gets ticks around it.
fn tick_count(
    points: &[Point],
    value: impl Fn(&Point) -> f64,
    domain: (f64, f64),
    length: f64,
    horizontal: bool,
) -> usize {
    let count = scale::tick_count(length, horizontal);
    let first = points.first().map(&value);
    match points.iter().all(|p| Some(value(p)) == first) {
        true => scale::count_around(count, domain),
        false => count,
    }
}

/// Renders a scatter / bubble chart.
pub fn render(cc: &ChartCtx<'_>) -> Group {
    let mut g = Group::new();
    let sd = scatter_data(cc);
    let fonts = cc.fonts();
    let resolver = cc.resolver();
    let o = cc.objects();
    let mut area = cc.area;
    if cc.data.series_meta.is_some() {
        let title = cc.data.series_meta.as_ref().map(|m| m.display_name.clone());
        if let Some(legend) =
            Legend::read(&cc.props, true, title, sd.legend.clone(), cc.text_side())
        {
            area = legend.draw(&mut g, area, fonts).plot;
        }
    } else {
        area = super::color_scale::draw(cc, &mut g, area);
    }
    if sd.points.is_empty() || area.width < 8.0 || area.height < 8.0 {
        return g;
    }
    let name = |m: &Option<ColumnMeta>| m.as_ref().map(|m| m.display_name.clone());
    let mut xs = AxisSettings::read(
        &cc.props,
        resolver,
        AxisKind::Category,
        name(&sd.x_meta),
        cc.text_side(),
    );
    let ys = AxisSettings::read(
        &cc.props,
        resolver,
        AxisKind::Value,
        name(&sd.y_meta),
        cc.text_side(),
    );
    let culture = cc.culture();
    let style = |m: &Option<ColumnMeta>| {
        NumberStyle::from_format_in(m.as_ref().and_then(|m| m.format_string.as_deref()), culture)
    };
    if !xs.show {
        xs.gridlines = None;
    }
    let (x_style, y_style) = (style(&sd.x_meta), style(&sd.y_meta));
    let x_raw = extent(sd.points.iter().map(|p| p.x));
    let y_raw = extent(sd.points.iter().map(|p| p.y));
    let analytics = Analytics::read(cc);
    let (x_all, y_all) = (analytics.widen_across(x_raw), analytics.widen(y_raw));

    let top = area.y + PLOT_TOP;
    let lh_x = line_height(&xs.label_style);
    let below = match (xs.show, xs.title_room_under()) {
        (false, title) => (title - TITLE_UNDER_BARE).max(0.0),
        (true, 0.0) => lh_x + TICK_ROOM,
        (true, title) => lh_x + title,
    };
    let height = (area.bottom() - below - 1.0 - top).max(1.0);
    let y_count = tick_count(&sd.points, |p| p.y, y_all, height, false);
    let mut y = axis_with(ys, y_all, &y_style, y_count, culture);
    let left = y.settings.title_room()
        + if y.settings.show {
            labels_width(fonts, &y) + TICK_GAP
        } else if xs.show && y.settings.title.is_some() {
            BARE_LEFT
        } else {
            0.0
        };
    let mut plot = Rect::new(area.x + left, top, (area.width - left).max(1.0), height);
    let x_count = |width: f64| tick_count(&sd.points, |p| p.x, x_all, width, true);
    let plain = xs.unit.is_none()
        && x_all.0.abs().max(x_all.1.abs()) < PLAIN_BELOW
        && sd.x_meta.as_ref().is_some_and(is_plain_whole);
    let x_axis = |width: f64| {
        let mut axis = axis_with(xs.clone(), x_all, &x_style, x_count(width), culture);
        if plain {
            let step = match *axis.ticks {
                [a, b, ..] => b - a,
                _ => 1.0,
            };
            let decimals = decimals_for_step(step);
            let label = |t: &f64| number_in(*t, decimals, false, culture);
            axis.labels = axis.ticks.iter().map(label).collect();
        }
        axis
    };
    let mut x = x_axis(plot.width);
    for _ in 0..2 {
        let right = match x.labels.last() {
            Some(last) if x.settings.show => {
                (width(fonts, last, &x.settings.label_style) / 2.0).ceil()
            }
            _ => 0.0,
        };
        plot.width = (area.width - left - right).max(1.0);
        x = x_axis(plot.width);
    }

    let max_radius = (plot.width.min(plot.height) * 0.075).clamp(6.0, 60.0);
    let scaling = o.number("bubbles", "bubbleSize").filter(|v| v.is_finite());
    let factor = if sd.bubbles {
        scaling.map_or(1.0, |v| 2f64.powf(v / 10.0).clamp(0.25, 4.0))
    } else {
        1.0 + SIZE_STEP * scaling.unwrap_or(DEFAULT_SIZE).clamp(-30.0, 30.0)
    };
    let radii = radii(
        &sd,
        max_radius,
        o.text("bubbles", "markerRangeType").as_deref(),
        factor,
    );
    let inside = o.bool("bubbles", "preventOverflow").unwrap_or(false);
    let largest = radii.iter().copied().fold(0.0, f64::max) + OUTLINE / 2.0;
    let fitted = |axis: &ValueAxis, raw: (f64, f64), length: f64| {
        let domain = (axis.scale.d0, axis.scale.d1);
        let free = axis.settings.start.is_none() && axis.settings.end.is_none();
        if inside && free {
            room_for_markers(domain, raw, length, largest)
        } else {
            domain
        }
    };
    x.scale = LinearScale::new(fitted(&x, x_raw, plot.width), (plot.x, plot.right()));
    y.scale = LinearScale::new(fitted(&y, y_raw, plot.height), (plot.bottom(), plot.y));
    draw_axes(&mut g, cc, area, plot, &x, &y);

    // Markers: larger first, so small bubbles stay on top.
    let filled = o.bool("fillPoint", "show").unwrap_or(true);
    let opacity = cc.selection_opacity();
    let mut order: Vec<usize> = (0..sd.points.len()).collect();
    let radius = |k: usize| radii.get(k).copied().unwrap_or(MARKER_RADIUS);
    order.sort_by(|a, b| radius(*b).total_cmp(&radius(*a)).then(a.cmp(b)));
    let mut marks = Group::new()
        .with_class("pbi-points")
        .with_clip(Clip::rect(plot));
    let mut placed: Vec<(usize, f64, f64, f64)> = Vec::new();
    for k in order {
        let Some(p) = sd.points.get(k) else { continue };
        let r = radius(k);
        let (cx, cy) = (x.scale.map(p.x), y.scale.map(p.y));
        if !(cx.is_finite() && cy.is_finite())
            || cx < plot.x - r
            || cx > plot.right() + r
            || cy < plot.y - r
            || cy > plot.bottom() + r
        {
            continue;
        }
        let mut pg = Group::new().with_id(cc.hit(p.series, p.index));
        if let Some(op) = opacity
            .as_ref()
            .and_then(|o| o.get(p.index))
            .filter(|o| **o < 1.0)
        {
            pg = pg.with_opacity(*op);
        }
        let node = PathNode::new(p.mark.shape.path(cx, cy, r));
        pg.push(if filled {
            node.fill(Paint::new(p.color, p.mark.opacity))
                .stroke(Stroke::new(p.color, OUTLINE))
        } else {
            node.fill(Paint::new(p.color, 0.0))
                .stroke(Stroke::new(p.color, 1.5))
        });
        marks.push(pg);
        placed.push((k, cx, cy, r));
    }
    g.push(marks);
    analytics.draw_values(&mut g, plot, &y.scale, false);
    analytics.draw_across(&mut g, plot, &x.scale);

    placed.sort_by_key(|(k, ..)| *k);
    let show_cat = o.bool("categoryLabels", "show").unwrap_or(false);
    let labels = DataLabels::read(&cc.props, false);
    if !show_cat && !labels.show {
        return g;
    }
    let mut lg = Group::new().with_class("pbi-data-labels");
    let mut taken: Vec<Rect> = Vec::new();
    if show_cat {
        let mut cat_style = o.text_style("categoryLabels", "smallLightLabel");
        if let Some(c) = o.color("categoryLabels", "labelColor") {
            cat_style.color = c;
        }
        let text = |k: usize| {
            let label = sd.points.get(k).map_or("", |p| p.label.as_str());
            tailor(fonts, label, &cat_style, plot.width.min(160.0))
        };
        let lh = line_height(&cat_style);
        let points: Vec<Labelled> = (placed.iter())
            .map(|&(k, x, y, r)| Labelled {
                x,
                y,
                r,
                w: width(fonts, &text(k), &cat_style),
            })
            .collect();
        for (at, rect, leader) in category_labels(&points, lh, plot) {
            let Some((k, ..)) = placed.get(at) else {
                continue;
            };
            if let Some((from, to)) = leader {
                let mut line = Group::new().with_opacity(LEADER_OPACITY);
                let ink = Stroke::new(cat_style.color, 1.0);
                line.line(from.0, from.1, to.0, to.1, ink);
                lg.push(line);
            }
            lg.text(
                rect.x,
                baseline_centered(&cat_style, rect.y + lh / 2.0),
                text(*k),
                cat_style.clone(),
                TextAnchor::Start,
            );
            taken.push(rect);
        }
    }
    if labels.show {
        let max_abs = sd.points.iter().map(|p| p.y.abs()).fold(0.0, f64::max);
        let lh = line_height(&labels.style);
        for (k, cx, cy, r) in placed {
            if taken.len() >= MAX_LABELS {
                break;
            }
            let Some(p) = sd.points.get(k) else { continue };
            let text = data_label_in(
                p.y,
                &p.y_formatted,
                max_abs,
                &y_style,
                labels.unit,
                labels.precision,
                culture,
            );
            let w = width(fonts, &text, &labels.style);
            let spot = [Side::Right, Side::Left, Side::Above, Side::Below]
                .into_iter()
                .map(|side| side.place(cx, cy, r + LABEL_GAP, w, lh))
                .find(|q| contains(&plot, q) && !taken.iter().any(|t| overlap(q, t)));
            if let Some(rect) = spot.filter(|_| !text.is_empty()) {
                lg.text(
                    rect.x,
                    baseline_centered(&labels.style, rect.y + lh / 2.0),
                    text,
                    labels.style.clone(),
                    TextAnchor::Start,
                );
                taken.push(rect);
            }
        }
    }
    g.push(lg);
    g
}

/// Where a label stands from its marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Below,
    Above,
    Right,
    Left,
    BelowRight,
    BelowLeft,
    AboveRight,
    AboveLeft,
}

impl Side {
    /// In the order they are tried.
    const ALL: [Self; 8] = [
        Self::Below,
        Self::Above,
        Self::Right,
        Self::Left,
        Self::BelowRight,
        Self::BelowLeft,
        Self::AboveRight,
        Self::AboveLeft,
    ];

    /// Rectangle of a label of `w` by `h`, `distance` from the centre of its marker.
    fn place(self, x: f64, y: f64, distance: f64, w: f64, h: f64) -> Rect {
        let slant = distance * std::f64::consts::FRAC_1_SQRT_2;
        let (left, top) = match self {
            Self::Below => (x - w / 2.0, y + distance),
            Self::Above => (x - w / 2.0, y - distance - h),
            Self::Right => (x + distance, y - h / 2.0),
            Self::Left => (x - distance - w, y - h / 2.0),
            Self::BelowRight => (x + slant, y + slant),
            Self::BelowLeft => (x - slant - w, y + slant),
            Self::AboveRight => (x + slant, y - slant - h),
            Self::AboveLeft => (x - slant - w, y - slant - h),
        };
        Rect::new(left, top, w, h)
    }

    /// Where the line from the marker ends.
    fn anchor(self, q: &Rect) -> (f64, f64) {
        let (mid, center) = (q.x + q.width / 2.0, q.y + q.height / 2.0);
        match self {
            Self::Below => (mid, q.y),
            Self::Above => (mid, q.bottom()),
            Self::Right | Self::BelowRight => (q.x, center),
            Self::Left | Self::BelowLeft => (q.right(), center),
            Self::AboveRight => (q.x, q.bottom()),
            Self::AboveLeft => (q.right(), q.bottom()),
        }
    }
}

/// A marker with a category label.
struct Labelled {
    x: f64,
    y: f64,
    r: f64,
    w: f64,
}

/// The line from a marker to its label.
type Leader = ((f64, f64), (f64, f64));

/// Places the category labels: the point, its rectangle and its line.
fn category_labels(points: &[Labelled], h: f64, plot: Rect) -> Vec<(usize, Rect, Option<Leader>)> {
    let mut out: Vec<(usize, Rect, Option<Leader>)> = Vec::new();
    let mut done = vec![false; points.len()];
    let covers = |q: &Rect, at: usize| {
        points.iter().enumerate().any(|(i, p)| {
            i != at
                && q.x < p.x + p.r
                && p.x - p.r < q.right()
                && q.y < p.y + p.r
                && p.y - p.r < q.bottom()
        })
    };
    let passes = std::iter::once((LABEL_GAP, true)).chain(LABEL_GAPS.map(|gap| (gap, false)));
    for (gap, alone) in passes {
        for (i, (p, done)) in points.iter().zip(&mut done).enumerate() {
            if *done || p.w <= 0.0 || out.len() >= MAX_LABELS {
                continue;
            }
            let sides: &[Side] = if alone { &[Side::Below] } else { &Side::ALL };
            let spot = sides.iter().find_map(|side| {
                let q = side.place(p.x, p.y, p.r + gap, p.w, h);
                let free = contains(&plot, &q) && !out.iter().any(|(_, t, _)| overlap(&q, t));
                (free && !(alone && covers(&q, i))).then_some((*side, q))
            });
            if let Some((side, q)) = spot {
                *done = true;
                let leader = (gap > LABEL_GAP).then(|| ((p.x, p.y), side.anchor(&q)));
                out.push((i, q, leader));
            }
        }
    }
    out
}

/// `true` if `q` lies inside `outer`.
fn contains(outer: &Rect, q: &Rect) -> bool {
    q.x >= outer.x - 0.5
        && q.right() <= outer.right() + 0.5
        && q.y >= outer.y - 0.5
        && q.bottom() <= outer.bottom() + 0.5
}

/// `true` if two rectangles overlap.
fn overlap(a: &Rect, b: &Rect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

/// Draws gridlines, tick labels and axis titles.
fn draw_axes(
    g: &mut Group,
    cc: &ChartCtx<'_>,
    area: Rect,
    plot: Rect,
    x: &ValueAxis,
    y: &ValueAxis,
) {
    let fonts = cc.fonts();
    let mut ax = Group::new().with_class("pbi-axes");
    if let Some(stroke) = &y.settings.gridlines {
        for t in &y.ticks {
            let py = y.scale.map(*t) + TICK_OFFSET;
            ax.line(plot.x, py, plot.right(), py, stroke.clone());
        }
    }
    if let Some(stroke) = &x.settings.gridlines {
        for t in &x.ticks {
            let px = x.scale.map(*t) + TICK_OFFSET;
            ax.line(px, plot.y - 1.0, px, plot.bottom() + 1.0, stroke.clone());
        }
    }
    draw_value_labels(&mut ax, y, plot.x - TICK_GAP, TextAnchor::End);
    if let Some(zoom) = y.settings.zoom {
        let ends = (plot.y, plot.bottom());
        zoom.draw_beside(&mut ax, &y.settings, area.x, ends, y.places());
    }
    if let Some(zoom) = x.settings.zoom {
        let ends = (plot.x, plot.right());
        zoom.draw_under(&mut ax, &x.settings, area.bottom(), ends, fonts, x.places());
    }
    if let Some(title) = &y.settings.title {
        let ts = &y.settings.title_style;
        ax.push(rotated_text(
            &tailor(fonts, title, ts, plot.height),
            ts,
            area.x + upright_middle(ts) + y.settings.title_shift(),
            plot.y + plot.height / 2.0,
            -90.0,
        ));
    }
    if x.settings.show {
        let style = &x.settings.label_style;
        let baseline = baseline_centered(
            style,
            plot.bottom() + 1.0 + style.size_px() * TICK_CENTER_EM,
        );
        let mut last_right = f64::NEG_INFINITY;
        for (t, label) in x.ticks.iter().zip(&x.labels) {
            let px = x.scale.map(*t) + TICK_OFFSET;
            let w = width(fonts, label, style);
            if px - w / 2.0 < last_right + 2.0 {
                continue;
            }
            last_right = px + w / 2.0;
            ax.text(
                px,
                baseline,
                label.clone(),
                style.clone(),
                TextAnchor::Middle,
            );
        }
    }
    if let Some(title) = &x.settings.title {
        let ts = &x.settings.title_style;
        let middle = area.bottom() - line_height(ts) / 2.0 + x.settings.title_shift();
        ax.text(
            plot.x + plot.width / 2.0,
            baseline_centered(ts, middle),
            tailor(fonts, title, ts, plot.width),
            ts.clone(),
            TextAnchor::Middle,
        );
    }
    g.push(ax);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(sizes: &[Option<f64>]) -> ScatterData {
        ScatterData {
            points: sizes
                .iter()
                .enumerate()
                .map(|(i, s)| Point {
                    series: 0,
                    index: i,
                    x: i as f64,
                    y: i as f64,
                    size: *s,
                    label: String::new(),
                    y_formatted: String::new(),
                    color: Color::BLACK,
                    mark: Mark {
                        outlined: true,
                        shape: MarkerShape::Circle,
                        opacity: 1.0,
                    },
                })
                .collect(),
            bubbles: true,
            ..ScatterData::default()
        }
    }

    #[test]
    fn bubble_areas_follow_power_bi_range_scaling() {
        // Magnitude (single sign): area ∝ value, 0 → the minimum.
        let r = radii(
            &data(&[Some(100.0), Some(25.0), Some(0.0), None]),
            40.0,
            None,
            1.0,
        );
        assert!((r[0] - 40.0).abs() < 1e-9);
        assert!((r[1] - 20.0).abs() < 1e-9, "quarter area → half radius");
        assert_eq!(r[2], MIN_BUBBLE_RADIUS);
        assert_eq!(r[3], MIN_BUBBLE_RADIUS);
        // Mixed signs: data range, smallest value → smallest bubble.
        let r = radii(
            &data(&[Some(-10.0), Some(10.0), Some(0.0)]),
            40.0,
            None,
            1.0,
        );
        assert_eq!(r[0], MIN_BUBBLE_RADIUS);
        assert!((r[1] - 40.0).abs() < 1e-9);
        let mid = (MIN_BUBBLE_RADIUS.powi(2) + 0.5 * (1600.0 - MIN_BUBBLE_RADIUS.powi(2))).sqrt();
        assert!((r[2] - mid).abs() < 1e-9);
        // Forced magnitude: |-10| is as large as 10.
        let r = radii(
            &data(&[Some(-10.0), Some(10.0)]),
            40.0,
            Some("magnitude"),
            1.0,
        );
        assert_eq!(r[0], r[1]);
        // No size field: fixed markers, scaled by bubbleSize.
        let mut plain = data(&[None]);
        plain.bubbles = false;
        assert_eq!(radii(&plain, 40.0, None, 2.0), vec![MARKER_RADIUS * 2.0]);
    }
}
