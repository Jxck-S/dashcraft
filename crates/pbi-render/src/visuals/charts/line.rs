//! Line, area and stacked area charts, and the line part of combos.
//!
//! One polyline per series through the category centres (or the
//! continuous x positions of dates/numbers), broken at gaps (BLANK).
//! Areas fill towards 0 (stacked areas: to the running total of the
//! series below). `lineStyles.strokeWidth`
//! (theme: 3), `lineStyle`, `showMarker`/`markerSize` apply; every point
//! gets an invisible hit circle ([`HitId`](crate::scene::HitId)
//! `DataPoint{series, index}`), up to [`MAX_HIT_POINTS`] per series.

use crate::conditional::color::lerp;
use crate::scene::{
    Clip, Color, Group, Node, Paint, PathBuilder, PathData, PathNode, Rect, Stroke, TextAnchor,
};

use crate::text::{FontBook, TextStyle};
use crate::theme::PropLookup;

use super::analytics::{Analytics, dash};
use super::bar::{series_legend, split_series};
use super::cartesian::{self, Layout, Spec, ValueAxis, XAxis};
use super::colors::{series_colors, series_objects};
use super::format::{NumberStyle, data_label_in};
use super::labels::{DataLabels, baseline_centered, line_height, tailor, width};
use super::legend::{LegendLine, Mark};
use super::scale;
use super::scatter::MarkerShape;
use super::{ChartCtx, ChartData, ChartKind, SeriesData};

/// Labels stand this much under the middle of their place, in font sizes.
const LABEL_DOWN_EM: f64 = 0.021;

/// Most hit circles emitted per series.
pub const MAX_HIT_POINTS: usize = 2_000;
/// Series with more points get no data labels.
const MAX_LABELS: usize = 2_000;
/// Distance from a point to the middle of the label above it, in font sizes.
const LABEL_ABOVE_EM: f64 = 0.458;
/// Part of a label's background that another label may cover.
const BOX_OVERLAP: f64 = 3.0;
/// Distance from a point to the middle of the label under it, in font sizes.
const LABEL_BELOW_EM: f64 = 0.417;
/// Extra distance of a label with a background.
const BOXED_EXTRA: f64 = 2.2;
/// Radius of a point without neighbours, which has no line.
const SINGLE_POINT: f64 = 4.5;
/// Gap between the plot and the series names beside it.
const NAME_GAP: f64 = 5.8;
/// Largest share of the width for series names.
const NAMES_SHARE: f64 = 0.4;
/// Extra distance of a label with a background beside its point.
const BOXED_ASIDE: f64 = 4.0;
/// Width of one step where a line changes color.
const BLEND_STEP: f64 = 2.0;
/// Largest distance between a curve and the line drawn for it.
const CURVE_ERROR: f64 = 0.05;
/// Most parts of a curve between two points.
const MAX_CURVE_PARTS: f64 = 400.0;
/// Line widths drawn past the edge of the plot, so that no end shows.
const SPARE_WIDTHS: f64 = 4.0;
/// Points further outside the plot than this are drawn nearer.
const FAR_OUT: f64 = 10_000.0;
/// Lines at the edge of the plot are not cut in half.
const EDGE: f64 = 1.0;
/// Part of a marker that its label may cover.
const MARKER_SPARE: f64 = 0.08;
/// Fill opacity of areas.
const AREA_OPACITY: f64 = 0.4;

/// Renders a line, area or stacked area chart.
pub fn render(cc: &ChartCtx<'_>) -> Group {
    let mut g = Group::new();
    let data = cc.data;
    let fonts = cc.fonts();
    let colors = series_colors(&cc.data_point_colors(), data, cc.resolver());
    let mut area = cc.area;
    if let Some(legend) = series_legend(cc, &colors) {
        area = legend.draw(&mut g, area, fonts).plot;
    }
    if area.is_empty() {
        return g;
    }
    let (primary, secondary) = axes_of(data);
    let stacked = is_stacked(cc, &primary);
    let fill = cc.kind != ChartKind::Line;
    let analytics = Analytics::read(cc);
    let spec = line_spec(cc);
    let names = SeriesNames::read(cc, area.width);
    area.width -= names.as_ref().map_or(0.0, |n| n.room);
    let mut layout = cartesian::layout(cc, area, &spec);
    layout.beside = names.as_ref().map_or(0.0, |n| n.room);
    layout.draw_axes(cc, &mut g);
    analytics.draw(cc, &layout, &mut g);
    let mut placed = Vec::new();
    let mut layers = vec![draw_series(
        cc,
        &layout,
        &primary,
        &colors,
        &layout.y,
        fill,
        stacked,
        &mut placed,
    )];
    if !secondary.is_empty() {
        let axis = layout.y2.as_ref().unwrap_or(&layout.y);
        layers.push(draw_series(
            cc,
            &layout,
            &secondary,
            &colors,
            axis,
            fill && !stacked,
            false,
            &mut placed,
        ));
    }
    if layers.len() > 1 {
        layers = areas_first(layers);
    }
    for layer in layers {
        g.push(layer);
    }
    if let Some(names) = names {
        let mut group = Group::new().with_class("pbi-series-labels");
        let mut taken = Vec::new();
        let first = (&layout.y, stacked);
        names.draw(cc, &layout, &primary, first, &mut taken, &mut group);
        let axis = layout.y2.as_ref().unwrap_or(&layout.y);
        let second = (axis, false);
        names.draw(cc, &layout, &secondary, second, &mut taken, &mut group);
        g.push(group);
    }
    g
}

/// Moves the fills under the lines, so that no area hides a line.
fn areas_first(layers: Vec<Group>) -> Vec<Group> {
    let is_area = |node: &Node| match node {
        Node::Group(g) => g.class.as_deref() == Some("pbi-areas"),
        _ => false,
    };
    let mut areas = Group::new();
    let mut rest = Vec::new();
    for mut layer in layers {
        let (own, others): (Vec<_>, Vec<_>) = layer.children.into_iter().partition(is_area);
        areas.children.extend(own);
        layer.children = others;
        rest.push(layer);
    }
    rest.insert(0, areas);
    rest
}

/// The names of the lines after their last points (`seriesLabels`).
pub(super) struct SeriesNames {
    style: TextStyle,
    pub room: f64,
}

impl SeriesNames {
    /// Reads `seriesLabels`; `None` unless they are shown. `wide` is the width of the chart.
    pub fn read(cc: &ChartCtx<'_>, wide: f64) -> Option<Self> {
        let o = cc.objects();
        if o.bool("seriesLabels", "show") != Some(true) {
            return None;
        }
        let combo = matches!(cc.kind, ChartKind::Combo(_));
        let style = o.text_style("seriesLabels", "smallLightLabel");
        let named = cc.data.series.iter().filter(|s| s.secondary || !combo);
        let widest = named
            .map(|s| width(cc.fonts(), &s.name, &style))
            .reduce(f64::max)?;
        let room = widest.ceil().min(wide * NAMES_SHARE) + NAME_GAP;
        Some(Self { style, room })
    }

    /// Draws the name of every series at the height of its last point.
    pub fn draw(
        &self,
        cc: &ChartCtx<'_>,
        layout: &Layout,
        idx: &[usize],
        (axis, stacked): (&ValueAxis, bool),
        taken: &mut Vec<f64>,
        g: &mut Group,
    ) {
        let visible = layout.x.visible(cc.data.len());
        let lh = line_height(&self.style);
        let mut below: Vec<&SeriesData> = Vec::new();
        for s in idx.iter().filter_map(|i| cc.data.series.get(*i)) {
            below.push(s);
            let on_axis = |i: &usize| s.value(*i).is_some() && layout.x.shows(cc, *i);
            let Some(last) = visible.clone().rev().find(on_axis) else {
                continue;
            };
            let value = if stacked {
                below.iter().filter_map(|s| s.value(last)).sum()
            } else {
                s.value(last).unwrap_or_default()
            };
            let y = axis.scale.map(value);
            if !on_plot(layout.plot, y) {
                continue;
            }
            if taken.iter().any(|t| (t - y).abs() < lh) {
                continue;
            }
            taken.push(y);
            g.text(
                layout.area.right() + NAME_GAP,
                baseline_centered(&self.style, y),
                tailor(cc.fonts(), &s.name, &self.style, self.room - NAME_GAP + 1.0),
                self.style.clone(),
                TextAnchor::Start,
            );
        }
    }
}

/// `true` if `y` is on the plot.
fn on_plot(plot: Rect, y: f64) -> bool {
    y >= plot.y - 0.5 && y <= plot.bottom() + 0.5
}

/// Series of the first and of the second axis.
fn axes_of(data: &ChartData) -> (Vec<usize>, Vec<usize>) {
    let (primary, _) = split_series(data, false);
    let secondary: Vec<usize> = data
        .series
        .iter()
        .enumerate()
        .filter(|(_, s)| s.secondary)
        .map(|(i, _)| i)
        .collect();
    (primary, secondary)
}

/// What the axes of a line or area chart need.
pub(super) fn line_spec(cc: &ChartCtx<'_>) -> Spec {
    let data = cc.data;
    let (primary, secondary) = axes_of(data);
    let stacked = is_stacked(cc, &primary);
    let fill = cc.kind != ChartKind::Line;
    let analytics = Analytics::read(cc);
    let first = if primary.is_empty() {
        &secondary
    } else {
        &primary
    };
    let domain = analytics.widen(line_domain(cc, first, stacked));
    let domain2 = (!secondary.is_empty()).then(|| line_domain(cc, &secondary, false));
    let culture = cc.culture();
    let fmt = |idx: &[usize]| {
        NumberStyle::from_format_in(
            idx.iter()
                .filter_map(|s| data.series.get(*s))
                .find_map(|s| s.format_string.as_deref()),
            culture,
        )
    };
    Spec {
        domain,
        domain2,
        style: fmt(&primary),
        style2: fmt(&secondary),
        allow_continuous: true,
        bars: false,
        above: None,
        below: None,
        single: line_extent(data, &primary).is_some_and(|(lo, hi)| lo == hi) && !stacked,
        marker: if fill { 0.0 } else { marker_radius(cc) },
    }
}

/// `true` if the areas are stacked. Power BI draws one series as an ordinary area chart.
fn is_stacked(cc: &ChartCtx<'_>, primary: &[usize]) -> bool {
    cc.kind == ChartKind::StackedArea && primary.len() > 1
}

/// Value domain of lines and areas: 0 and every running total for stacked areas, else
/// from the lowest to the highest value.
pub fn line_domain(cc: &ChartCtx<'_>, idx: &[usize], stacked: bool) -> (f64, f64) {
    let data = cc.data;
    if stacked {
        let series: Vec<_> = idx.iter().filter_map(|s| data.series.get(*s)).collect();
        let totals = (0..data.len()).flat_map(|i| {
            let values = series.iter().filter_map(move |s| s.value(i));
            values.scan(0.0, |total, v| {
                *total += v;
                Some(*total)
            })
        });
        return scale::value_domain(totals, true);
    }
    match line_extent(data, idx) {
        Some((lo, hi)) if lo == hi => scale::around(lo),
        Some(extent) => extent,
        None => (0.0, 1.0),
    }
}

/// Smallest and largest value of the series.
fn line_extent(data: &ChartData, idx: &[usize]) -> Option<(f64, f64)> {
    let series = idx.iter().filter_map(|s| data.series.get(*s));
    let values = series.flat_map(|s| s.values.iter().flatten().copied());
    values
        .filter(|v| v.is_finite())
        .fold(None, |range: Option<(f64, f64)>, v| {
            Some(range.map_or((v, v), |(lo, hi)| (lo.min(v), hi.max(v))))
        })
}

/// `lineStyles` settings.
struct LineStyle {
    width: f64,
    dash: Vec<f64>,
    markers: bool,
    marker_r: f64,
    marker_shape: MarkerShape,
    area: Option<Paint>,
    own_area: bool,
    turn: Turn,
    bend: Bend,
}

/// How a line goes from point to point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bend {
    Straight,
    Smooth,
    Step,
}

impl Bend {
    /// Reads `lineStyles.lineChartType`.
    fn read(o: &PropLookup<'_>) -> Self {
        let kind = o.text("lineStyles", "lineChartType").unwrap_or_default();
        match kind.to_ascii_lowercase().as_str() {
            "smooth" => Self::Smooth,
            "step" => Self::Step,
            _ => Self::Straight,
        }
    }
}

/// Where a line between two points of different colors changes color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Turn {
    Blend,
    Middle,
    Start,
    End,
}

impl Turn {
    /// Reads `lineStyles.segmentAlignment`.
    fn read(o: &PropLookup<'_>) -> Self {
        let alignment = o.text("lineStyles", "segmentAlignment").unwrap_or_default();
        match alignment.to_ascii_lowercase().as_str() {
            "left" => Self::Start,
            "right" => Self::End,
            _ if o.bool("lineStyles", "segmentGradient") == Some(true) => Self::Blend,
            _ => Self::Middle,
        }
    }

    /// The color at `t` (0–1) between two points.
    fn color(self, from: Color, to: Color, t: f64) -> Color {
        match self {
            Self::Blend => lerp(from, to, t),
            Self::Middle if t < 0.5 => from,
            Self::Middle | Self::Start => to,
            Self::End => from,
        }
    }
}

/// `true` if the markers have colors of their own.
fn colors_markers(series: &SeriesData) -> bool {
    !series.fills.is_empty()
        || series.legend_marker.is_some()
        || series.marker_colors.iter().any(Option::is_some)
}

/// Radius of the largest marker of the chart.
fn marker_radius(cc: &ChartCtx<'_>) -> f64 {
    cc.data
        .series
        .iter()
        .map(|series| {
            let objects =
                series_objects(&cc.visual.visual.objects, &["lineStyles"], cc.data, series);
            let ls = line_style(&cc.props.with_objects(&objects).objects(), Color::BLACK);
            if ls.markers || colors_markers(series) {
                ls.drawn_radius()
            } else {
                0.0
            }
        })
        .fold(0.0, f64::max)
}

/// The shape of the markers of a line, for its legend; `None` for discs.
pub(super) fn legend_mark(cc: &ChartCtx<'_>, series: &SeriesData) -> Option<Mark> {
    let objects = series_objects(&cc.visual.visual.objects, &["lineStyles"], cc.data, series);
    let ls = line_style(&cc.props.with_objects(&objects).objects(), Color::BLACK);
    (ls.markers && ls.marker_shape != MarkerShape::Circle).then_some(Mark {
        shape: ls.marker_shape,
        opacity: 1.0,
        outlined: false,
    })
}

/// Whether the line of a series has markers, for its legend.
pub(super) fn legend_line(cc: &ChartCtx<'_>, series: &SeriesData) -> LegendLine {
    let objects = series_objects(&cc.visual.visual.objects, &["lineStyles"], cc.data, series);
    let ls = line_style(&cc.props.with_objects(&objects).objects(), Color::BLACK);
    LegendLine {
        marker: ls.markers || colors_markers(series),
    }
}

impl LineStyle {
    /// Radius of the marker as drawn.
    fn drawn_radius(&self) -> f64 {
        self.marker_r * 5.0 / 3.0
    }

    /// Outline of the marker at a point.
    fn marker_path(&self, x: f64, y: f64) -> PathData {
        self.marker_shape.full_path(x, y, self.drawn_radius())
    }
}

/// Line style of a series without rules of its own.
fn line_style(o: &PropLookup<'_>, color: Color) -> LineStyle {
    let width = o
        .number("lineStyles", "strokeWidth")
        .filter(|w| *w > 0.0)
        .unwrap_or(3.0)
        .min(20.0);
    let dash = dash(&o.text("lineStyles", "lineStyle").unwrap_or_default());
    let markers = o.bool("lineStyles", "showMarker").unwrap_or(false);
    let marker_r = o
        .number("lineStyles", "markerSize")
        .filter(|s| *s > 0.0)
        .unwrap_or(5.0)
        .min(30.0)
        / 2.0;
    let own_ink = o
        .color("lineStyles", "areaColor")
        .filter(|_| o.bool("lineStyles", "areaMatchStrokeColor") == Some(false));
    let area = (o.bool("lineStyles", "areaShow") == Some(true)).then(|| {
        let transparency = o.number("lineStyles", "areaTransparency").unwrap_or(60.0);
        Paint::with_transparency(own_ink.unwrap_or(color), transparency.clamp(0.0, 100.0))
    });
    LineStyle {
        width,
        dash,
        markers,
        marker_r,
        marker_shape: MarkerShape::parse(o.text("lineStyles", "markerShape").as_deref()),
        area,
        own_area: own_ink.is_some(),
        turn: Turn::read(o),
        bend: Bend::read(o),
    }
}

/// The stroke of a line; dashes keep straight ends.
fn line_stroke(ls: &LineStyle, color: Color) -> Stroke {
    let stroke = Stroke::new(color, ls.width);
    if ls.dash.is_empty() {
        stroke.with_round_ends()
    } else {
        stroke.with_dash(ls.dash.clone())
    }
}

/// A point with a data label.
struct LabelPoint {
    x: f64,
    y: f64,
    value: f64,
    text: String,
}

/// The order in which labels are placed: the ends, the largest and smallest value, the sharpest
/// peaks and dips, then the middle of the widest gaps, at most `most`.
pub(super) fn label_order(values: &[f64], most: usize) -> Vec<usize> {
    let n = values.len();
    let value = |i: usize| values.get(i).copied().unwrap_or(0.0);
    let by = |a: &usize, b: &usize| value(*a).total_cmp(&value(*b));
    let mut out: Vec<usize> = Vec::with_capacity(n);
    let mut add = |i: Option<usize>| {
        if let Some(i) = i
            && !out.contains(&i)
        {
            out.push(i);
        }
    };
    add((n > 0).then_some(0));
    add(n.checked_sub(1));
    add((0..n).rev().max_by(by));
    add((0..n).min_by(by));
    let mut turns: Vec<(usize, f64)> = (1..n.saturating_sub(1))
        .filter_map(|i| {
            let (before, after) = (value(i) - value(i - 1), value(i) - value(i + 1));
            (before * after > 0.0).then(|| (i, before.abs().min(after.abs())))
        })
        .collect();
    turns.sort_by(|a, b| b.1.total_cmp(&a.1));
    turns.truncate(most);
    for (i, _) in turns {
        add(Some(i));
    }
    let mut taken = out.clone();
    taken.sort_unstable();
    let mut gaps: Vec<(usize, usize)> = taken
        .windows(2)
        .filter_map(|w| Some((*w.first()?, *w.get(1)?)))
        .collect();
    while let Some(at) = (0..gaps.len())
        .rev()
        .max_by_key(|k| gaps.get(*k).map(|g| g.1 - g.0))
    {
        let (from, to) = gaps.remove(at);
        if to - from < 2 || out.len() >= most {
            break;
        }
        let middle = (from + to).div_ceil(2);
        out.push(middle);
        gaps.extend([(from, middle), (middle, to)]);
    }
    out
}

/// What labels keep off.
struct LabelRoom {
    marker: f64,
    plot: Rect,
}

/// The height a label of `px` keeps free of other labels.
pub(super) fn label_room(labels: &DataLabels, px: f64) -> f64 {
    labels.box_height(px + BOX_OVERLAP) - BOX_OVERLAP - 1.0
}

/// Draws the labels that fit above, under or beside their point, without covering one in
/// `placed`.
fn place_labels(
    g: &mut Group,
    placed: &mut Vec<Rect>,
    fonts: &FontBook,
    labels: &DataLabels,
    room: &LabelRoom,
    points: &[LabelPoint],
) {
    let style = &labels.style;
    let px = style.size_px();
    let plot = room.plot;
    let boxed = labels.box_height(px) > px + BOX_OVERLAP;
    let away = labels.offset + room.marker;
    let extra = if boxed { BOXED_EXTRA } else { 0.0 };
    let up = away + LABEL_ABOVE_EM * px + extra;
    let down = away + LABEL_BELOW_EM * px + extra;
    let half = LABEL_BELOW_EM * px + extra;
    let (top, bottom) = (plot.y + half, plot.bottom() + 1.0 - half);
    let spare = MARKER_SPARE * room.marker;
    let within = |y: f64| y > plot.y && y < plot.bottom();
    let order = if points.len() <= MAX_LABELS {
        label_order(
            &points.iter().map(|p| p.value).collect::<Vec<_>>(),
            points.len(),
        )
    } else {
        Vec::new()
    };
    let high = label_room(labels, px);
    for i in order {
        let Some(p) = points.get(i) else {
            continue;
        };
        let w = width(fonts, &p.text, style);
        let wide = labels.box_width(w);
        let around: Vec<f64> = [i.checked_sub(1), Some(i + 1)]
            .into_iter()
            .flatten()
            .filter_map(|j| points.get(j).map(|q| q.value))
            .collect();
        let dip = around.iter().all(|v| *v >= p.value) && around.iter().any(|v| *v > p.value);
        let at_end = around.len() < 2;
        let x = (p.x - w / 2.0).min(plot.right() - w).max(plot.x) + w / 2.0;
        let (above, under) = ((x, p.y - up), (x, p.y + down));
        let inside = |(cx, cy): (f64, f64)| {
            cy >= top - spare
                && cy <= bottom
                && cx - w / 2.0 >= plot.x
                && cx + w / 2.0 <= plot.right()
        };
        let seen = |(_, cy): (f64, f64)| cy + half > plot.y && cy - half < plot.bottom();
        let moved = |(cx, cy): (f64, f64)| (cx, cy.min(bottom).max(top));
        let places: Vec<(f64, f64)> = match labels.position.as_str() {
            _ if !on_plot(plot, p.y) => {
                let first = match (labels.position.as_str(), dip) {
                    ("above", _) => above,
                    ("under" | "below", _) | (_, true) => under,
                    _ => above,
                };
                Some(first)
                    .filter(|at| seen(*at))
                    .map(moved)
                    .into_iter()
                    .collect()
            }
            "above" => vec![moved(above)],
            "under" | "below" => vec![moved(under)],
            _ => {
                let (first, second) = if dip { (under, above) } else { (above, under) };
                let aside = away + w / 2.0 + if boxed { BOXED_ASIDE } else { 0.0 };
                let clear = p.x - wide / 2.0 >= plot.x && p.x + wide / 2.0 <= plot.right();
                let mut places = if at_end {
                    match (clear, boxed && !inside(first)) {
                        (true, true) => vec![second, moved(first)],
                        (true, false) => vec![first, second],
                        (false, _) if within(p.y) => vec![moved(first)],
                        (false, _) => Vec::new(),
                    }
                } else {
                    let (right, left) = (p.x + aside, p.x - aside);
                    vec![first, second, (right, p.y - 0.3), (left, p.y - 0.3)]
                };
                places.retain(|place| inside(*place));
                if clear || !at_end {
                    places.extend([moved(first), moved(second)]);
                }
                places
            }
        };
        let place = places.into_iter().find_map(|(cx, cy)| {
            let own = labels.own_width(w);
            let r = Rect::new(cx - own / 2.0, cy - high / 2.0, own, high);
            let clear = !placed.iter().any(|q| {
                r.x < q.right() && q.x < r.right() && r.y < q.bottom() && q.y < r.bottom()
            });
            clear.then_some(((cx, cy), r))
        });
        let Some((at, rect)) = place else {
            continue;
        };
        placed.push(rect);
        labels.draw(
            g,
            fonts,
            (at.0, at.1 + LABEL_DOWN_EM * px),
            p.text.clone(),
            style.clone(),
        );
    }
}

/// A point of a line: x, y, the bottom of its area, and its category.
type RunPoint = (f64, f64, f64, usize);
/// `(x, top, bottom, position in the run)`; the position tells where colors change.
type Spot = (f64, f64, f64, f64);

/// Slope at every point of a smooth line that never overshoots its points (monotone cubic).
fn slopes(points: &[(f64, f64)]) -> Vec<f64> {
    let steps: Vec<(f64, f64)> = points
        .windows(2)
        .map(|p| match p {
            [a, b] if a.0 != b.0 => (b.0 - a.0, (b.1 - a.1) / (b.0 - a.0)),
            _ => (0.0, 0.0),
        })
        .collect();
    let mut out: Vec<f64> = steps
        .windows(2)
        .map(|s| match *s {
            [(h0, s0), (h1, s1)] if s0 * s1 > 0.0 && h0 * h1 > 0.0 => {
                let mean = (s0 * h1 + s1 * h0) / (h0 + h1);
                2.0 * s0.signum() * s0.abs().min(s1.abs()).min(mean.abs() / 2.0)
            }
            _ => 0.0,
        })
        .collect();
    let end = |step: Option<&(f64, f64)>, inner: Option<&f64>| match (step, inner) {
        (Some((_, s)), Some(inner)) => (3.0 * s - inner) / 2.0,
        (Some((_, s)), None) => *s,
        _ => 0.0,
    };
    let last = end(steps.last(), out.last());
    out.insert(0, end(steps.first(), out.first()));
    if points.len() > 1 {
        out.push(last);
    }
    out
}

/// The points of a run as they are drawn: curves as short straight parts.
fn bent(run: &[RunPoint], bend: Bend, seen: (f64, f64)) -> Vec<Spot> {
    let spot = |(k, p): (usize, &RunPoint)| (p.0, p.1, p.2, k as f64);
    if bend == Bend::Straight || run.len() < 2 {
        return run.iter().enumerate().map(spot).collect();
    }
    let tops = slopes(&run.iter().map(|p| (p.0, p.1)).collect::<Vec<_>>());
    let bases = slopes(&run.iter().map(|p| (p.0, p.2)).collect::<Vec<_>>());
    let mut out: Vec<Spot> = run.iter().enumerate().take(1).map(spot).collect();
    let ends = run.iter().zip(tops.iter().zip(&bases)).enumerate();
    for ((k, (a, (ta, ba))), (_, (b, (tb, bb)))) in ends.clone().zip(ends.skip(1)) {
        let wide = b.0 - a.0;
        if bend == Bend::Step {
            let middle = a.0 + wide / 2.0;
            out.push((middle, a.1, a.2, k as f64 + 0.5));
            out.push((middle, b.1, b.2, k as f64 + 0.5));
        } else if let Some((from, to)) = seen_part(a.0, b.0, seen).filter(|_| wide != 0.0) {
            let curve = |y0: f64, y1: f64, s0: f64, s1: f64| {
                let (c0, c1) = (s0 * wide - (y1 - y0), (y1 - y0) - s1 * wide);
                move |t: f64| {
                    let u = 1.0 - t;
                    y0 * u + y1 * t + t * u * (c0 * u + c1 * t)
                }
            };
            let off = |y0: f64, y1: f64, s0: f64, s1: f64| {
                (s0 * wide - (y1 - y0)).abs() + (s1 * wide - (y1 - y0)).abs()
            };
            let (top, base) = (curve(a.1, b.1, *ta, *tb), curve(a.2, b.2, *ba, *bb));
            let most = off(a.1, b.1, *ta, *tb).max(off(a.2, b.2, *ba, *bb));
            let parts = ((most / CURVE_ERROR).sqrt() * (to - from)).ceil();
            let parts = parts.clamp(1.0, MAX_CURVE_PARTS);
            for n in 0..=parts as usize {
                let t = from + (to - from) * n as f64 / parts;
                if t > 0.0 && t < 1.0 {
                    out.push((a.0 + wide * t, top(t), base(t), k as f64 + t));
                }
            }
        }
        out.push(spot((k + 1, b)));
    }
    out
}

/// A stretch of a line in one color; both ends are x, y and the bottom of the area.
struct Piece {
    from: (f64, f64, f64),
    to: (f64, f64, f64),
    color: Color,
}

/// The part (0–1) of a segment between two edges.
pub(super) fn seen_part(x0: f64, x1: f64, (left, right): (f64, f64)) -> Option<(f64, f64)> {
    if x0.max(x1) < left || x0.min(x1) > right {
        return None;
    }
    if x0 == x1 {
        return Some((0.0, 1.0));
    }
    let (a, b) = ((left - x0) / (x1 - x0), (right - x0) / (x1 - x0));
    Some((a.min(b).clamp(0.0, 1.0), a.max(b).clamp(0.0, 1.0)))
}

/// The parts of a run between the edges of the plot.
fn cut(run: &[Spot], seen: (f64, f64)) -> Vec<Vec<(f64, f64, f64)>> {
    let mut out: Vec<Vec<(f64, f64, f64)>> = Vec::new();
    let mut open = false;
    for pair in run.windows(2) {
        let [(x0, y0, b0, _), (x1, y1, b1, _)] = *pair else {
            continue;
        };
        let Some((from, to)) = seen_part(x0, x1, seen) else {
            open = false;
            continue;
        };
        let at = |t: f64| match t {
            0.0 => (x0, y0, b0),
            1.0 => (x1, y1, b1),
            _ => (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t, b0 + (b1 - b0) * t),
        };
        match out.last_mut().filter(|_| open && from == 0.0) {
            Some(stretch) => stretch.push(at(to)),
            None => out.push(vec![at(from), at(to)]),
        }
        open = to == 1.0;
    }
    out
}

/// The pieces of a line whose color changes from point to point.
fn blend(
    run: &[Spot],
    color_of: impl Fn(usize) -> Color,
    turn: Turn,
    seen: (f64, f64),
) -> Vec<Piece> {
    let mut out = Vec::new();
    for pair in run.windows(2) {
        let [(x0, y0, b0, p0), (x1, y1, b1, p1)] = *pair else {
            continue;
        };
        let Some((first, last)) = seen_part(x0, x1, seen) else {
            continue;
        };
        let k = p0.floor();
        let (from, to) = (color_of(k as usize), color_of(k as usize + 1));
        let mut cuts = vec![first];
        let middle = (k + 0.5 - p0) / (p1 - p0);
        if from != to && turn == Turn::Middle && first < middle && last > middle {
            cuts.push(middle);
        }
        if from != to && turn == Turn::Blend {
            let (left, right) = (x0.min(x1).max(seen.0), x0.max(x1).min(seen.1));
            let mut x = (left + BLEND_STEP / 2.0).ceil();
            while x < right {
                cuts.push((x - x0) / (x1 - x0));
                x += BLEND_STEP;
            }
        }
        cuts.push(last);
        cuts.sort_by(f64::total_cmp);
        let at = |t: f64| (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t, b0 + (b1 - b0) * t);
        for cut in cuts.windows(2) {
            let [a, b] = *cut else {
                continue;
            };
            out.push(Piece {
                from: at(a),
                to: at(b),
                color: turn.color(from, to, p0 + (p1 - p0) * (a + b) / 2.0 - k),
            });
        }
    }
    out
}

/// One dash of a line: its corners and its color.
type Dash = (Vec<(f64, f64)>, Color);

/// The dashes of a line whose color changes from point to point (`on` = 0: dots).
fn blend_dashes(
    run: &[Spot],
    color_of: impl Fn(usize) -> Color,
    turn: Turn,
    (on, off): (f64, f64),
    seen: (f64, f64),
) -> Vec<Dash> {
    let mut ends = vec![0.0];
    let mut total = 0.0;
    let mut stretches: Vec<(f64, f64)> = Vec::new();
    for pair in run.windows(2) {
        if let [a, b] = pair {
            let long = (b.0 - a.0).hypot(b.1 - a.1);
            if let Some((from, to)) = seen_part(a.0, b.0, seen) {
                let (first, last) = (total + long * from, total + long * to);
                match stretches.last_mut().filter(|s| s.1 == first) {
                    Some(stretch) => stretch.1 = last,
                    None => stretches.push((first, last)),
                }
            }
            total += long;
            ends.push(total);
        }
    }
    let step = on + off;
    if step <= 0.0 {
        return Vec::new();
    }
    let place = |s: f64| {
        let k = ends.partition_point(|e| *e < s).max(1);
        let (a, b) = (run.get(k - 1)?, run.get(k)?);
        let (from, to) = (*ends.get(k - 1)?, *ends.get(k)?);
        let t = if to > from {
            (s - from) / (to - from)
        } else {
            0.0
        };
        let passed = a.3.floor();
        let (from, to) = (color_of(passed as usize), color_of(passed as usize + 1));
        let color = turn.color(from, to, a.3 + (b.3 - a.3) * t - passed);
        Some(((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t), color))
    };
    let mut out = Vec::new();
    let mut next = 0.0;
    for (from, to) in stretches {
        let begin = f64::max(next, (from / step).floor());
        let most = ((to - from) / step).ceil() as usize + 2;
        for start in (0..most).map(|k| (begin + k as f64) * step) {
            if start > to {
                break;
            }
            let end = f64::min(start + on, total);
            let after = ends.partition_point(|e| *e <= start);
            let before = ends.partition_point(|e| *e < end).max(after);
            let inside = run.get(after..before).unwrap_or_default();
            if let (Some((first, _)), Some((_, color)), Some((last, _))) =
                (place(start), place((start + end) / 2.0), place(end))
            {
                let mut line = vec![first];
                line.extend(inside.iter().map(|p| (p.0, p.1)));
                line.push(last);
                out.push((line, color));
            }
            next = start / step + 1.0;
        }
    }
    out
}

/// A path through `points`.
fn open_path(points: &[(f64, f64)]) -> PathData {
    let mut b = PathBuilder::new();
    for (k, (x, y)) in points.iter().enumerate() {
        if k == 0 {
            b.move_to(*x, *y);
        } else {
            b.line_to(*x, *y);
        }
    }
    b.build()
}

fn circle(cx: f64, cy: f64, r: f64) -> PathData {
    PathData::pie_slice(cx, cy, r, 0.0, 0.0, 360.0)
}

/// Draws `idx` series as lines (and areas with `fill`) on `axis`.
#[allow(clippy::too_many_arguments)]
pub fn draw_series(
    cc: &ChartCtx<'_>,
    layout: &Layout,
    idx: &[usize],
    colors: &[Color],
    axis: &ValueAxis,
    fill: bool,
    stacked: bool,
    placed_labels: &mut Vec<Rect>,
) -> Group {
    let data = cc.data;
    let scale = axis.scale;
    let visible = layout.x.visible(data.len());
    let baseline = scale.map_clamped(0.0);
    let (top_edge, bottom_edge) = (layout.plot.y, layout.plot.bottom());
    let place = |v: f64| match scale.map(v) {
        y if y.is_finite() => y.clamp(top_edge - FAR_OUT, bottom_edge + FAR_OUT),
        _ => scale.map_clamped(v),
    };
    let inside = |y: f64| on_plot(layout.plot, y);
    let mut cut_off = false;
    let mut fills = Group::new().with_class("pbi-areas");
    let mut lines = Group::new().with_class("pbi-lines");
    let mut points = Group::new().with_class("pbi-points");
    let mut label_group = Group::new().with_class("pbi-data-labels");
    let mut totals = vec![0.0; data.len()];
    let max_abs = idx
        .iter()
        .filter_map(|s| data.series.get(*s))
        .flat_map(|s| s.values.iter().flatten())
        .fold(0.0f64, |m, v| m.max(v.abs()));
    // Power BI ignores the fixed colors of a line and its markers next to other series.
    let lone = data.is_lone();
    let pinned = cc.data_point_colors();
    for s in idx {
        let Some(series) = data.series.get(*s) else {
            continue;
        };
        let objects = series_objects(
            &cc.visual.visual.objects,
            &["labels", "lineStyles"],
            data,
            series,
        );
        let props = cc.props.with_objects(&objects);
        let label_props = if lone { &cc.props } else { &props };
        let labels = if matches!(cc.kind, ChartKind::Combo(_)) {
            DataLabels::read_combo(label_props)
        } else {
            DataLabels::read(label_props, false)
        }
        .in_chart(cc.text_side());
        let color = colors
            .get(*s)
            .copied()
            .unwrap_or_else(|| cc.resolver().data_color(*s));
        let own_color = |prop: &str| {
            let own = props.objects().color("lineStyles", prop);
            own.filter(|_| lone)
        };
        let ink = own_color("strokeColor").unwrap_or(color);
        let ls = line_style(&props.objects(), ink);
        let area = if fill {
            Some(Paint::new(ink, AREA_OPACITY))
        } else {
            ls.area
        };
        let own_area = !fill && ls.own_area;
        // Runs of consecutive points: (x, y top, y base, category).
        let mut runs: Vec<Vec<RunPoint>> = vec![Vec::new()];
        for i in visible.clone() {
            let (Some(x), Some(v)) = (layout.x.center(cc, i), series.value(i)) else {
                if runs.last().is_some_and(|r| !r.is_empty()) {
                    runs.push(Vec::new());
                }
                continue;
            };
            let (top, base) = if stacked {
                match totals.get_mut(i) {
                    Some(acc) => {
                        let from = *acc;
                        *acc += v;
                        (place(*acc), place(from))
                    }
                    None => (place(v), baseline),
                }
            } else {
                (place(v), baseline)
            };
            cut_off |= !inside(top) || (stacked && !inside(base));
            if let Some(run) = runs.last_mut() {
                run.push((x, top, base, i));
            }
        }
        let of = |colors: &[Option<Color>], i: usize| colors.get(i).copied().flatten();
        let blended = series.line_colors.iter().any(Option::is_some);
        let color_of = |i: usize| of(&series.line_colors, i).unwrap_or(ink);
        let own_marker = own_color("markerColor");
        let pin_of = |i: usize| {
            let fields = lone.then(|| data.category_fields(i))?;
            pinned.scoped_color(&fields)
        };
        let marker_of = |i: usize| {
            let by_rule = of(&series.fills, i)
                .or_else(|| of(&series.marker_colors, i))
                .or(series.legend_marker);
            let shown = ls.markers || !series.fills.is_empty() || by_rule.is_some();
            shown.then(|| pin_of(i).or(by_rule).or(own_marker).unwrap_or(color))
        };
        let spare = SPARE_WIDTHS * ls.width;
        let seen = match &layout.x {
            XAxis::Continuous { .. } => (layout.plot.x - spare, layout.plot.right() + spare),
            XAxis::Bands { .. } => (f64::NEG_INFINITY, f64::INFINITY),
        };
        for run in runs.iter().filter(|r| !r.is_empty()) {
            let bent = bent(run, ls.bend, seen);
            let color_at = |k: usize| run.get(k).map_or(ink, |p| color_of(p.3));
            let stretches = cut(&bent, seen);
            if let Some(area) = area.filter(|_| own_area || !blended) {
                for near in &stretches {
                    let mut b = PathBuilder::new();
                    for (k, (x, y, _)) in near.iter().enumerate() {
                        if k == 0 {
                            b.move_to(*x, *y);
                        } else {
                            b.line_to(*x, *y);
                        }
                    }
                    for (x, _, base) in near.iter().rev() {
                        b.line_to(*x, *base);
                    }
                    b.close();
                    fills.push(PathNode::new(b.build()).fill(area));
                }
            }
            if blended && run.len() > 1 {
                for piece in blend(&bent, color_at, ls.turn, seen) {
                    let (from, to) = (piece.from, piece.to);
                    if let Some(area) = area.filter(|_| !own_area) {
                        let mut b = PathBuilder::new();
                        b.move_to(from.0, from.1);
                        b.line_to(to.0, to.1);
                        b.line_to(to.0, to.2);
                        b.line_to(from.0, from.2);
                        b.close();
                        let paint = Paint::new(piece.color, area.opacity);
                        fills.push(PathNode::new(b.build()).fill(paint));
                    }
                    if ls.dash.is_empty() {
                        let line = open_path(&[(from.0, from.1), (to.0, to.1)]);
                        lines.push(PathNode::new(line).stroke(line_stroke(&ls, piece.color)));
                    }
                }
                if let [on, off] = *ls.dash.as_slice() {
                    for (line, dash_color) in
                        blend_dashes(&bent, color_at, ls.turn, (on, off), seen)
                    {
                        lines.push(match line.first() {
                            Some((x, y)) if on == 0.0 => {
                                PathNode::new(circle(*x, *y, ls.width / 2.0))
                                    .fill(Paint::solid(dash_color))
                            }
                            _ => PathNode::new(open_path(&line))
                                .stroke(Stroke::new(dash_color, ls.width)),
                        });
                    }
                }
                continue;
            }
            if run.len() == 1 {
                if let Some((x, y, _, i)) = run.first() {
                    lines.push(
                        PathNode::new(circle(*x, *y, SINGLE_POINT))
                            .fill(Paint::solid(color_of(*i))),
                    );
                }
                continue;
            }
            for near in &stretches {
                let corners: Vec<(f64, f64)> = near.iter().map(|p| (p.0, p.1)).collect();
                lines.push(PathNode::new(open_path(&corners)).stroke(line_stroke(&ls, ink)));
            }
        }
        let near = |p: &&RunPoint, room: f64| {
            let on_axis = p.1 >= top_edge - room && p.1 <= bottom_edge + room;
            layout.x.shows(cc, p.3) && on_axis
        };
        let shown = runs.iter().flatten().filter(|p| near(p, ls.marker_r));
        for (n, (x, y, _, i)) in shown.enumerate() {
            if let Some(marker) = marker_of(*i) {
                points.push(PathNode::new(ls.marker_path(*x, *y)).fill(Paint::solid(marker)));
            }
            if n < MAX_HIT_POINTS {
                let mut hit = Group::new().with_id(cc.hit(*s, *i));
                hit.push(
                    PathNode::new(circle(*x, *y, ls.marker_r.max(4.0)))
                        .fill(Paint::new(color, 0.0)),
                );
                points.push(hit);
            }
        }
        if labels.show {
            let points: Vec<LabelPoint> = runs
                .iter()
                .flatten()
                .filter(|p| near(p, bottom_edge - top_edge))
                .filter_map(|(x, y, _, i)| {
                    let value = series.value(*i)?;
                    let (shown, formatted) = if series.labels.is_empty() {
                        (value, series.formatted(*i))
                    } else {
                        series.label_value(*i)?
                    };
                    let text = data_label_in(
                        shown,
                        if series.label_format(*i).is_some() || !series.labels.is_empty() {
                            formatted
                        } else {
                            ""
                        },
                        max_abs,
                        &series.label_style(*i, labels.unit, cc.culture()),
                        labels.unit.or(Some(axis.unit)),
                        labels.precision,
                        cc.culture(),
                    );
                    Some(LabelPoint {
                        x: *x,
                        y: *y,
                        value,
                        text,
                    })
                })
                .collect();
            let marked = ls.markers || colors_markers(series);
            let marker = if marked { ls.marker_r * 2.0 } else { 0.0 };
            place_labels(
                &mut label_group,
                placed_labels,
                cc.fonts(),
                &labels,
                &LabelRoom {
                    marker,
                    plot: layout.plot,
                },
                &points,
            );
        }
    }
    let past_ends = match &layout.x {
        XAxis::Continuous { scale, .. } => visible
            .filter_map(|i| cc.data.category_number(i))
            .any(|v| !(scale.d0..=scale.d1).contains(&v)),
        XAxis::Bands { .. } => false,
    };
    let fixed = axis.settings.start.is_some() || axis.settings.end.is_some();
    if past_ends || cut_off || fixed {
        let (x, wide) = if past_ends {
            (layout.plot.x, layout.plot.width)
        } else {
            (cc.area.x, cc.area.width)
        };
        let (y, high) = if cut_off || fixed {
            (top_edge - EDGE, bottom_edge - top_edge + 2.0 * EDGE)
        } else {
            (cc.area.y, cc.area.height)
        };
        for group in [&mut fills, &mut lines] {
            group.clip = Some(Clip::rect(Rect::new(x, y, wide, high)));
        }
        points.clip = Some(Clip::rect(Rect::new(x, y, wide, high)));
    }
    let mut g = Group::new();
    g.push(fills);
    g.push(lines);
    g.push(points);
    g.push(label_group);
    g
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_go_first_to_the_ends_the_extremes_and_the_sharpest_turns() {
        let points = [5.0, 9.0, 4.0, 4.5, 4.2, 8.0, 6.0, 6.5];

        assert_eq!(label_order(&points, 8), [0, 7, 1, 2, 5, 6, 3, 4]);
    }

    const ALL: (f64, f64) = (f64::NEG_INFINITY, f64::INFINITY);

    #[test]
    fn only_the_visible_part_of_a_long_line_is_drawn() {
        let ink = |i: usize| [Color::BLACK, Color::WHITE][i % 2];
        for ends in [(-1e9, 1e9), (1e9, -1e9)] {
            let run = [(ends.0, 0.0, 9.0, 0.0), (ends.1, 100.0, 9.0, 1.0)];
            let seen = (0.0, 200.0);

            let pieces = blend(&run, ink, Turn::Blend, seen);
            let dashes = blend_dashes(&run, ink, Turn::Blend, (10.0, 5.0), seen);

            assert!((90..=110).contains(&pieces.len()), "{}", pieces.len());
            assert!((13..=16).contains(&dashes.len()), "{}", dashes.len());
            let line = cut(&run, seen);
            let mut xs: Vec<f64> = line.iter().flatten().map(|p| p.0.round()).collect();
            xs.sort_by(f64::total_cmp);
            assert_eq!(xs, [0.0, 200.0]);
            assert_eq!(line.len(), 1);
            assert!(
                line.iter().flatten().all(|p| (p.1 - 50.0).abs() < 1e-3),
                "{line:?}"
            );
        }
    }

    #[test]
    fn dashes_on_an_enormous_line_come_to_an_end() {
        let run = [(-1e18, 0.0, 9.0, 0.0), (1e18, 100.0, 9.0, 1.0)];

        let dashes = blend_dashes(
            &run,
            |_| Color::BLACK,
            Turn::Blend,
            (10.0, 5.0),
            (0.0, 200.0),
        );

        assert!(dashes.len() < 100, "{}", dashes.len());
    }

    #[test]
    fn a_line_that_leaves_the_plot_and_returns_is_drawn_in_two_parts() {
        let run = [
            (10.0, 0.0, 9.0, 0.0),
            (1e9, 0.0, 9.0, 1.0),
            (2e9, 0.0, 9.0, 2.0),
            (20.0, 0.0, 9.0, 3.0),
            (60.0, 0.0, 9.0, 4.0),
        ];
        let seen = (0.0, 200.0);

        let line = cut(&run, seen);
        let dashes = blend_dashes(&run, |_| Color::BLACK, Turn::Blend, (10.0, 5.0), seen);

        let xs: Vec<Vec<f64>> = line
            .iter()
            .map(|part| part.iter().map(|p| p.0.round()).collect())
            .collect();
        assert_eq!(xs, [vec![10.0, 200.0], vec![200.0, 20.0, 60.0]]);
        assert!((28..=32).contains(&dashes.len()), "{}", dashes.len());
    }

    #[test]
    fn a_line_that_turns_outside_the_plot_comes_back_at_its_own_height() {
        let run = [
            (0.0, 0.0, 9.0, 0.0),
            (400.0, 40.0, 9.0, 1.0),
            (0.0, 80.0, 9.0, 2.0),
        ];

        let line = cut(&run, (0.0, 200.0));

        assert_eq!(
            line,
            [
                vec![(0.0, 0.0, 9.0), (200.0, 20.0, 9.0)],
                vec![(200.0, 60.0, 9.0), (0.0, 80.0, 9.0)],
            ]
        );
    }

    #[test]
    fn a_cut_line_changes_color_where_the_whole_line_does() {
        let run = [(0.0, 0.0, 9.0, 0.0), (100.0, 0.0, 9.0, 1.0)];
        let ink = |i: usize| [Color::BLACK, Color::WHITE][i];

        let pieces = blend(&run, ink, Turn::Middle, (40.0, 90.0));

        let shown: Vec<_> = pieces.iter().map(|p| (p.from.0, p.to.0, p.color)).collect();
        assert_eq!(
            shown,
            [(40.0, 50.0, Color::BLACK), (50.0, 90.0, Color::WHITE)]
        );
    }

    #[test]
    fn a_dash_over_a_bend_turns_there_once() {
        let run = [
            (0.0, 0.0, 0.0, 0.0),
            (6.0, 0.0, 0.0, 1.0),
            (6.0, 24.0, 0.0, 2.0),
        ];

        let dashes = blend_dashes(&run, |_| Color::BLACK, Turn::Blend, (10.0, 5.0), ALL);

        let corners: Vec<_> = dashes.into_iter().map(|(line, _)| line).collect();
        assert_eq!(
            corners,
            [
                vec![(0.0, 0.0), (6.0, 0.0), (6.0, 4.0)],
                vec![(6.0, 9.0), (6.0, 19.0)],
                vec![(6.0, 24.0), (6.0, 24.0)],
            ]
        );
    }

    #[test]
    fn a_curve_with_two_colors_turns_halfway_its_points() {
        let run = [
            (0.0, 90.0, 99.0, 4),
            (90.0, 0.0, 99.0, 5),
            (180.0, 90.0, 99.0, 6),
        ];
        let ink = |k: usize| [Color::BLACK, Color::WHITE, Color::BLACK][k];

        for bend in [Bend::Straight, Bend::Smooth, Bend::Step] {
            let pieces = blend(&bent(&run, bend, ALL), ink, Turn::Middle, ALL);

            let white = pieces.iter().filter(|p| p.color == Color::WHITE);
            let ends = white.flat_map(|p| [p.from.0, p.to.0]);
            let (from, to) = ends.fold((f64::MAX, 0.0), |(a, b), x| (x.min(a), x.max(b)));
            assert!((from - 45.0).abs() < 1e-6, "{bend:?}: {from}");
            assert!((to - 135.0).abs() < 1e-6, "{bend:?}: {to}");
        }
    }

    #[test]
    fn a_curve_keeps_points_at_the_same_place_and_skips_what_is_out_of_sight() {
        let run = [
            (-1e9, 0.0, 9.0, 0),
            (10.0, 50.0, 9.0, 1),
            (10.0, 80.0, 9.0, 2),
            (60.0, 20.0, 9.0, 3),
        ];

        let line = bent(&run, Bend::Smooth, (0.0, 200.0));

        assert!(line.len() < 100, "{}", line.len());
        assert!(line.iter().all(|p| p.1.is_finite()), "{line:?}");
        assert!(line.contains(&(10.0, 50.0, 9.0, 1.0)) && line.contains(&(10.0, 80.0, 9.0, 2.0)));
        assert_eq!(bent(&run[..1], Bend::Step, ALL), [(-1e9, 0.0, 9.0, 0.0)]);
    }

    #[test]
    fn a_marker_is_five_thirds_of_its_size_whatever_the_line_width() {
        let size = |r: f64, shape| {
            let style = LineStyle {
                width: 7.0,
                dash: Vec::new(),
                markers: true,
                marker_r: r,
                marker_shape: shape,
                area: None,
                own_area: false,
                turn: Turn::Middle,
                bend: Bend::Straight,
            };
            style.marker_path(50.0, 50.0).bounds().unwrap()
        };

        assert!((size(1.5, MarkerShape::Circle).width - 5.0).abs() < 0.05);
        assert!((size(3.0, MarkerShape::Circle).width - 10.0).abs() < 0.05);
        assert_eq!(
            size(1.5, MarkerShape::Square),
            Rect::new(47.5, 47.5, 5.0, 5.0)
        );
    }
}
