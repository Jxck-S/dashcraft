//! Bar (horizontal) and column (vertical) charts, clustered, stacked and
//! 100% stacked, plus the column part of line + column combos.
//!
//! # Horizontal bars
//!
//! Matched to the service's renders: the category axis title is rotated at
//! the left and category labels are right-aligned 9px left of the plot. Their
//! column is as wide as the widest label would be in bold, at most
//! `maxMarginFactor` (25%) of the width. The value axis (ticks from
//! [`scale::axis_ticks`], dotted gridlines) is at the bottom with its title
//! under it. On a categorical axis bands are laid out by [`Bands`]: when not
//! all categories fit, the first ones that fit are drawn (in DataView order)
//! and a vertical scrollbar is drawn at the right. On an axis of numbers or
//! dates every bar stands at its value, with the lowest at the bottom, and
//! there is no scrollbar: bars get thinner instead.
//!
//! The value axis starts at 0 (or the most negative value / stack) and ends
//! at a round number ([`scale::nice_domain`]). When a data label after its
//! bar would not fit, the axis is stretched until it does.

use std::collections::{BTreeMap, HashSet};

use crate::scene::{Color, Group, Paint, Rect, RectNode, TextAnchor};
use crate::text::TextStyle;

use super::analytics::Analytics;
use super::axis::{AxisKind, AxisSettings, SCROLLBAR_SIZE, scrollbar, shown_share};
use super::cartesian::{self, Spec};
use super::colors::{series_colors, series_objects};
use super::format::{DisplayUnit, NumberStyle, axis_unit, data_label_in, tick_label_in};
use super::labels::{
    BOX_PAD, DataLabels, LABEL_DROP_EM, axis_baseline, baseline_centered, line_height,
    measuring_style, prefers_white_text, rotated_text, tailor, upright_middle, width,
};
use super::legend::{Legend, LegendItem};
use super::scale::{self, Bands, LinearScale};
use super::{ChartCtx, ChartData, ChartKind, DIMMED_OPACITY, Stacking, line};

/// Gap between category labels and the plot.
const CATEGORY_GAP: f64 = 10.0;
/// Gap between the left edge and the line of an outer category level.
const SIDE_LEVEL_LINE: f64 = 4.0;
/// Gap between that line and the rotated name of the level.
const SIDE_LEVEL_TEXT: f64 = 3.4;
/// Margin above the plot.
const PLOT_MARGIN: f64 = 8.0;
/// Room a value axis title gives back when neither axis has labels.
pub(super) const TITLE_UNDER_BARE: f64 = 9.0;
/// Left margin of a plot without category labels.
pub(super) const BARE_LEFT: f64 = 4.0;
/// Room for the value labels under the plot, on top of their line height.
pub(super) const TICK_ROOM: f64 = 8.0;
/// Centre of the value labels under the plot, in font sizes.
pub(super) const TICK_CENTER_EM: f64 = 0.854;
/// Gridlines and labels sit on pixel centres.
const TICK_OFFSET: f64 = 0.5;
/// Gap between the plot and the value labels under it.
const UNDER_BARS: f64 = 3.0;
/// Gap between a label inside a column and the end it stands at.
const INSIDE_GAP: f64 = 5.4;
/// Width of a column that a label inside it leaves free.
const INSIDE_CUT: f64 = 10.0;
/// Room a label inside a column needs beside its text.
const INSIDE_SPARE: f64 = 3.8;
/// Extra inset of a label with a background.
const BOXED_INSET: f64 = 2.2;
/// Gap between a bar and the label after it.
const LABEL_GAP: f64 = 8.0;
/// The same gap for a label with a background.
const BOX_GAP: f64 = 4.0;
/// Plot width per label of a line of columns.
const LABEL_EVERY: f64 = 50.0;
/// Labels a series always gets when its columns are dense.
const FEWEST_LABELS: usize = 4;
/// Most category labels measured for the label column width.
const MAX_MEASURED: usize = 2_000;

/// Series drawn as bars (primary) and as lines (secondary, combos only).
pub fn split_series(data: &ChartData, combo: bool) -> (Vec<usize>, Vec<usize>) {
    let mut bars = Vec::new();
    let mut lines = Vec::new();
    for (i, s) in data.series.iter().enumerate() {
        if combo && s.secondary {
            lines.push(i);
        } else if !s.secondary {
            bars.push(i);
        }
    }
    (bars, lines)
}

/// One bar segment: value range `[from, to]` in axis units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    pub series: usize,
    pub category: usize,
    pub from: f64,
    pub to: f64,
    /// The data value (labels).
    pub value: f64,
    /// Slot within the band: `(index, count)` for clustered bars.
    pub slot: (usize, usize),
    /// Highlighted part `[from, to]` (another visual's selection; `None`
    /// when nothing of it is highlighted).
    pub highlight: Option<(f64, f64)>,
}

impl Segment {
    /// `(offset, width)` of one bar in a band `width` wide with `gap` between the bars.
    fn slice(&self, width: f64, gap: f64) -> (f64, f64) {
        let (index, count) = (self.slot.0 as f64, self.slot.1.max(1) as f64);
        let gap = gap * width / count;
        let bar = (width - gap * (count - 1.0)) / count;
        (index * (bar + gap), bar)
    }
}

/// Bar segments of `categories` for `series` (clustered: side by side
/// from 0; stacked: positives up from 0 and negatives down; percent:
/// stacked shares of the category's absolute total). A stacked segment's
/// highlighted part starts at the segment's base and stays inside it.
pub fn segments(
    data: &ChartData,
    series: &[usize],
    categories: std::ops::Range<usize>,
    stacking: Stacking,
) -> Vec<Segment> {
    let mut out = Vec::new();
    let k = series.len();
    for i in categories {
        let total: f64 = series
            .iter()
            .filter_map(|s| data.series.get(*s)?.value(i))
            .map(f64::abs)
            .sum();
        let (mut pos, mut neg) = (0.0, 0.0);
        for (slot, s) in series.iter().enumerate() {
            let Some(v) = data.series.get(*s).and_then(|x| x.value(i)) else {
                continue;
            };
            let h = data.series.get(*s).and_then(|x| x.highlight(i));
            match stacking {
                Stacking::Clustered => out.push(Segment {
                    series: *s,
                    category: i,
                    from: 0.0,
                    to: v,
                    value: v,
                    slot: (slot, k),
                    highlight: h.map(|h| (0.0, h)),
                }),
                Stacking::Stacked | Stacking::Percent => {
                    let share = |v: f64| {
                        if stacking == Stacking::Percent {
                            if total > 0.0 { v / total } else { 0.0 }
                        } else {
                            v
                        }
                    };
                    let v2 = share(v);
                    let (from, to) = if v2 >= 0.0 {
                        let r = (pos, pos + v2);
                        pos += v2;
                        r
                    } else {
                        let r = (neg, neg + v2);
                        neg += v2;
                        r
                    };
                    let highlight = h.map(share).and_then(|h2| {
                        let h2 = if v2 >= 0.0 {
                            h2.clamp(0.0, v2)
                        } else {
                            h2.clamp(v2, 0.0)
                        };
                        (h2 != 0.0).then_some((from, from + h2))
                    });
                    out.push(Segment {
                        series: *s,
                        category: i,
                        from,
                        to,
                        value: v,
                        slot: (0, 1),
                        highlight,
                    });
                }
            }
        }
    }
    out
}

/// Value-axis domain of the bars (0 included).
pub fn bar_domain(data: &ChartData, series: &[usize], stacking: Stacking) -> (f64, f64) {
    let segs = segments(data, series, 0..data.len(), stacking);
    let ends = segs
        .iter()
        .flat_map(|s| [s.from, s.to].into_iter().chain(s.highlight.map(|h| h.1)));
    let (lo, hi) = scale::value_domain(ends, true);
    if stacking == Stacking::Percent {
        return (lo.clamp(-1.0, 0.0), if hi > 0.0 { 1.0 } else { hi });
    }
    (lo, hi)
}

/// The value domain of a chart with horizontal bars.
pub(super) fn horizontal_domain(cc: &ChartCtx<'_>) -> Option<(f64, f64)> {
    let ChartKind::Bar(stacking) = cc.kind else {
        return None;
    };
    let series: Vec<usize> = (0..cc.data.series.len()).collect();
    let (lo, hi) = bar_domain(cc.data, &series, stacking);
    let inside = || {
        DataLabels::read(&cc.props, false).show && !DataLabels::read_totals(&cc.props, false).show
    };
    let room = if stacking == Stacking::Stacked && inside() {
        STACK_LABEL_ROOM
    } else {
        1.0
    };
    Some((lo * room, hi * room))
}

pub(super) fn number_style(
    data: &ChartData,
    series: &[usize],
    stacking: Stacking,
    culture: &pbi_locale::Culture,
) -> NumberStyle {
    if stacking == Stacking::Percent {
        return NumberStyle {
            percent: true,
            ..NumberStyle::default()
        };
    }
    let fmt = series
        .iter()
        .filter_map(|s| data.series.get(*s))
        .find_map(|s| s.format_string.as_deref());
    NumberStyle::from_format_in(fmt, culture)
}

/// Legend of a bar/column/line chart: shown when there is a series field
/// or more than one series (default position `Top`, title = series field).
pub fn series_legend(cc: &ChartCtx<'_>, colors: &[Color]) -> Option<Legend> {
    let data = cc.data;
    if cc.in_grid || (data.series_meta.is_none() && data.series.len() < 2) {
        return None;
    }
    let rendering = cc.objects().text("legend", "legendMarkerRendering");
    let lined = rendering.is_some_and(|r| r.eq_ignore_ascii_case("lineAndMarker"));
    let is_line = |s: &super::SeriesData| match cc.kind {
        super::ChartKind::Combo(_) => s.secondary,
        super::ChartKind::Line | super::ChartKind::Area | super::ChartKind::StackedArea => true,
        _ => false,
    };
    let items = data
        .series
        .iter()
        .zip(colors)
        .map(|(s, c)| LegendItem {
            mark: match cc.kind {
                super::ChartKind::Line => line::legend_mark(cc, s),
                super::ChartKind::Combo(_) if s.secondary && lined => line::legend_mark(cc, s),
                _ => None,
            },
            line: (lined && is_line(s)).then(|| line::legend_line(cc, s)),
            label: s.name.clone(),
            color: *c,
        })
        .collect();
    let title = data.series_meta.as_ref().map(|m| m.display_name.clone());
    Legend::read(&cc.props, true, title, items, cc.text_side())
}

/// Fill of bar `(series, category)`: a per-category `dataPoint` color for
/// single-series charts, else the series color.
pub(super) fn bar_color(
    cc: &ChartCtx<'_>,
    colors: &[Color],
    series: usize,
    category: usize,
) -> Color {
    let one = cc.data.series.len() == 1;
    let own = one.then(|| {
        let fields = cc.data.category_fields(category);
        cc.data_point_colors().scoped_color(&fields)
    });
    let by_rule = || cc.data.series.get(series)?.conditional_fill(category);
    own.flatten()
        .or_else(by_rule)
        .or_else(|| colors.get(series).copied())
        .unwrap_or_else(|| cc.resolver().data_color(series))
}

/// Color per series of the bars `bars`. As in Power BI, a color set for the only measure shows in
/// the legend, not on its bars.
pub(super) fn bar_inks(cc: &ChartCtx<'_>, colors: &[Color], bars: &[usize]) -> Vec<Color> {
    let mut inks = colors.to_vec();
    let points = cc.data_point_colors();
    if let ([only], None) = (bars, &cc.data.series_meta)
        && let (Some(ink), Some(s)) = (inks.get_mut(*only), cc.data.series.get(*only))
        && s.legend_fill.is_none()
        && points.measure_color(&s.query_ref).is_some()
    {
        *ink = points
            .default_color()
            .unwrap_or_else(|| cc.resolver().data_color(*only));
    }
    inks
}

/// How a chart draws its bars: the selection's opacity per category
/// (the chart is the selection's source), and whether another visual
/// highlights it (bars dimmed, highlighted parts solid).
pub(super) struct BarStyle {
    pub(super) opacity: Option<Vec<f64>>,
    pub(super) highlighted: bool,
    /// Space between clustered bars (`layout.clusteredGapSize`, %).
    pub(super) gap: f64,
}

impl BarStyle {
    pub(super) fn of(cc: &ChartCtx<'_>) -> Self {
        Self {
            opacity: cc.selection_opacity(),
            highlighted: cc.data.has_highlights(),
            gap: cc
                .props
                .objects()
                .number("layout", "clusteredGapSize")
                .map_or(0.0, |v| v.clamp(0.0, 90.0) / 100.0),
        }
    }
}

/// Pushes a bar; `part` maps a value range to the bar's rectangle (for
/// the highlighted part).
pub(super) fn push_bar(
    g: &mut Group,
    cc: &ChartCtx<'_>,
    rect: Rect,
    color: Color,
    seg: &Segment,
    style: &BarStyle,
    part: impl Fn(f64, f64) -> Rect,
) {
    let fix = |r: Rect| Rect::new(r.x, r.y, r.width.max(0.0), r.height.max(0.0));
    let mut bg = Group::new().with_id(cc.hit(seg.series, seg.category));
    if let Some(o) = style
        .opacity
        .as_ref()
        .and_then(|o| o.get(seg.category))
        .filter(|o| **o < 1.0)
    {
        bg = bg.with_opacity(*o);
    }
    let bar = RectNode::new(fix(rect)).fill(Paint::solid(color));
    if style.highlighted {
        let mut dimmed = Group::new().with_opacity(DIMMED_OPACITY);
        dimmed.push(bar);
        bg.push(dimmed);
        if let Some((from, to)) = seg.highlight {
            bg.push(RectNode::new(fix(part(from, to))).fill(Paint::solid(color)));
        }
    } else {
        bg.push(bar);
    }
    g.push(bg);
}

/// Names of the outer category levels, rotated at the left of the plot.
fn draw_side_levels(
    ax: &mut Group,
    cc: &ChartCtx<'_>,
    style: &TextStyle,
    (left, plot): (f64, Rect),
    bands: &Bands,
    groups: &[Vec<(usize, usize, String)>],
) {
    let ink = cartesian::level_ink();
    let wide = line_height(style) + cartesian::LEVEL_ROOM;
    let border = |i: usize| plot.y + bands.outer_border(i, plot.height);
    for (level, row) in groups.iter().rev().enumerate() {
        let x = left + SIDE_LEVEL_LINE + level as f64 * wide;
        if level > 0
            && let (Some(first), Some(last)) = (row.first(), row.last())
        {
            let ends = (border(first.0), border(last.0 + last.1));
            ax.line(x, ends.0, x, ends.1, ink.clone());
        }
        for (start, len, label) in row {
            let (a, b) = (border(*start), border(start + len));
            for y in [a, b] {
                ax.line(x, y, plot.x, y, ink.clone());
            }
            let mid = (bands.label_center(*start) + bands.label_center(start + len - 1)) / 2.0;
            ax.push(rotated_text(
                &tailor(cc.fonts(), label, style, b - a - cartesian::GROUP_MARGIN),
                style,
                x + SIDE_LEVEL_TEXT + line_height(style) / 2.0,
                plot.y + mid,
                -90.0,
            ));
        }
    }
}

/// Renders a horizontal bar chart.
pub fn render_bar(cc: &ChartCtx<'_>, stacking: Stacking) -> Group {
    let mut g = Group::new();
    let data = cc.data;
    if data.is_empty() {
        return g;
    }
    let fonts = cc.fonts();
    let resolver = cc.resolver();
    let colors = series_colors(&cc.data_point_colors(), data, resolver);
    let mut area = cc.area;
    if let Some(legend) = series_legend(cc, &colors) {
        area = legend.draw(&mut g, area, fonts).plot;
    } else {
        area = super::color_scale::draw(cc, &mut g, area);
    }
    if area.is_empty() {
        return g;
    }
    let (series, _) = split_series(data, false);
    let mut cat = AxisSettings::read(
        &cc.props,
        resolver,
        AxisKind::Category,
        data.category_title(),
        cc.text_side(),
    )
    .along_side(cc.area.width);
    let mut val = AxisSettings::read(
        &cc.props,
        resolver,
        AxisKind::Value,
        data.value_title(false),
        cc.text_side(),
    )
    .along_bottom(cc.area.height);
    if !val.show {
        val.gridlines = None;
    }
    let inks = bar_inks(cc, &colors, &series);
    let culture = cc.culture();
    let style = number_style(data, &series, stacking, culture);
    let n = data.len();

    cat.title = cartesian::own_level_title(cc, cat.title.take());
    let groups = if cat.show && cartesian::splits_levels(cc) {
        cartesian::runs(&data.category_levels, n)
    } else {
        Vec::new()
    };
    let level_w = line_height(&cat.label_style) + cartesian::LEVEL_ROOM;
    let title_w = cat.title_room() + groups.len() as f64 * level_w;
    let names: Vec<String> = if groups.is_empty() {
        data.categories.clone()
    } else {
        let own = data.category_levels.iter();
        own.map(|l| l.last().cloned().unwrap_or_default()).collect()
    };
    let measured = measuring_style(&cat.label_style);
    let has_labels = cat.show && names.iter().any(|c| !c.is_empty());
    let lh_tick = line_height(&val.label_style);
    let val_title_h = val.title_room_under();
    let below = match (val.show, val_title_h > 0.0) {
        (false, true) if !cat.show => (val_title_h - TITLE_UNDER_BARE).max(0.0),
        (false, _) => val_title_h,
        (true, false) => lh_tick + TICK_ROOM,
        (true, true) => lh_tick + val_title_h,
    };
    let plot_y = area.y + PLOT_MARGIN;
    let plot_bottom = (area.bottom() - below).max(plot_y + 1.0);
    let plot_h = plot_bottom - plot_y;
    let side = cartesian::side_axis(cc, &cat, plot_y, plot_bottom);
    let side_labels: Option<Vec<String>> = side
        .as_ref()
        .map(|axis| axis.ticks.iter().map(|(_, text)| text.clone()).collect());
    let labels_w = if has_labels {
        side_labels
            .as_ref()
            .unwrap_or(&names)
            .iter()
            .take(MAX_MEASURED)
            .map(|c| width(fonts, c, &measured))
            .fold(0.0, f64::max)
            .ceil()
    } else {
        0.0
    };
    let most = (area.width * cat.max_margin).max(0.0);
    let label_room = if labels_w > most {
        most - CATEGORY_GAP
    } else {
        f64::INFINITY
    };
    let labels_w = labels_w.min(most);
    let left = if has_labels {
        (title_w + labels_w + CATEGORY_GAP).ceil()
    } else if val.show || cat.show {
        title_w + BARE_LEFT
    } else {
        title_w
    };

    let bands = Bands::with_ends(
        plot_h,
        n,
        cat.min_category,
        cat.inner_padding,
        cat.ends(&val),
    );
    let (count, scroll) = if side.is_some() {
        (n, false)
    } else {
        (bands.count, bands.scroll)
    };
    let thick = side.as_ref().map_or(bands.thick, |axis| axis.thick);
    let start_of = |i: usize| match &side {
        Some(axis) => axis.center(cc, i).map(|center| center - axis.thick / 2.0),
        None => Some(plot_y + bands.start(i)),
    };

    let mut plot_x = area.x + left;
    let track_w = match (scroll, val.show) {
        (true, true) => SCROLLBAR_SIZE,
        (true, false) => SCROLLBAR_SIZE + BARE_LEFT,
        (false, _) => 0.0,
    };
    let mut segs = segments(data, &series, 0..count, stacking);
    segs.retain(|seg| start_of(seg.category).is_some());
    let mut labels = labels_per_series(cc, false);
    let analytics = Analytics::read(cc);
    let raw = cc
        .bar_domain
        .or_else(|| horizontal_domain(cc))
        .unwrap_or_else(|| bar_domain(data, &series, stacking));
    let raw = analytics.widen(raw);
    let unit_of = |step: f64| val.unit.unwrap_or_else(|| axis_unit(step));
    let follows_axis: Vec<bool> = labels.iter().map(|l| l.unit.is_none()).collect();
    let follow = |labels: &mut [DataLabels], unit: DisplayUnit| {
        for (l, _) in labels.iter_mut().zip(&follows_axis).filter(|(_, f)| **f) {
            l.unit = Some(unit);
        }
    };
    let mut shown_unit = {
        let wanted = scale::tick_count((area.right() - track_w - plot_x).max(1.0), true);
        let (lo, hi) = val.domain(raw, wanted);
        unit_of(scale::step_of(lo, hi, wanted))
    };
    follow(&mut labels, shown_unit);
    let after_bar = labels.iter().any(DataLabels::after_bar);
    let all_segs = segments(data, &series, 0..n, stacking);
    let totals = DataLabels::read_totals(&cc.props, false).in_chart(cc.text_side());
    let texts = |labels: &[DataLabels]| {
        let ends = if totals.show && stacking == Stacking::Stacked {
            stack_ends(cc, &segs, &totals, labels.first().and_then(|l| l.unit))
        } else {
            Vec::new()
        };
        (
            bar_label_texts(cc, &segs, labels),
            bar_label_texts(cc, &all_segs, labels),
            ends,
        )
    };
    let (mut label_texts, mut all_texts, mut ends) = texts(&labels);
    let tick_text = |t: f64, step: f64| tick_label_in(t, step, &style, val.unit, culture);
    let mut domain = raw;
    let mut ticks = Vec::new();
    let mut step_v = 1.0;
    let mut plot_w = (area.right() - track_w - plot_x).max(1.0);
    let free = |end: f64| match end < 0.0 {
        true => val.start.is_none(),
        false => val.end.is_none(),
    };
    for _ in 0..LAYOUT_ROUNDS {
        let wanted = scale::tick_count(plot_w, true);
        domain = val.domain(raw, wanted);
        if cc.bar_domain.is_none() && stacking == Stacking::Clustered && after_bar {
            let ends = all_segs.iter().zip(&all_texts);
            let ends = ends.filter_map(|(seg, text)| {
                let labels = labels.get(seg.series).filter(|l| l.after_bar())?;
                Some((seg.to, text.as_ref()?, labels))
            });
            let ends = ends.filter(|(end, ..)| free(*end));
            domain = stretch_for_labels(fonts, domain, plot_w, LABEL_GAP, ends);
        }
        if cc.bar_domain.is_none() {
            let ends = ends.iter().filter(|(_, end, _)| free(*end));
            let ends = ends.map(|(_, end, text)| (*end, text, &totals));
            let gap = totals.background.map_or(LABEL_GAP, |_| BOX_GAP);
            domain = stretch_for_labels(fonts, domain, plot_w, gap, ends);
        }
        ticks = scale::axis_ticks(domain.0, domain.1, wanted);
        step_v = match (ticks.first(), ticks.get(1)) {
            (Some(a), Some(b)) => b - a,
            _ => domain.1 - domain.0,
        };
        let right = match ticks.last() {
            Some(last) if val.show => {
                (width(fonts, &tick_text(*last, step_v), &val.label_style) / 2.0).ceil()
            }
            _ => 0.0,
        };
        if let Some(first) = ticks.first().filter(|_| val.show) {
            let half = width(fonts, &tick_text(*first, step_v), &val.label_style) / 2.0;
            let gap = if has_labels { CATEGORY_GAP } else { 0.0 };
            plot_x = area.x + left.max((title_w + half + gap).ceil());
        }
        plot_w = (area.right() - track_w - right - plot_x).max(1.0);
        let unit = unit_of(step_v);
        if unit != shown_unit {
            shown_unit = unit;
            follow(&mut labels, unit);
            (label_texts, all_texts, ends) = texts(&labels);
        }
    }
    let plot = Rect::new(plot_x, plot_y, plot_w, plot_h);
    let x_scale = LinearScale::new(domain, (plot.x, plot.right()));

    // Gridlines, ticks and titles.
    let mut ax = Group::new().with_class("pbi-axes");
    if let Some(stroke) = &val.gridlines {
        for t in &ticks {
            let x = x_scale.map(*t) + TICK_OFFSET;
            ax.line(x, plot.y, x, plot.bottom(), stroke.clone());
        }
    }
    if let (Some(axis), Some(stroke)) = (&side, &cat.continuous_gridlines)
        && cat.show
    {
        for (value, _) in &axis.ticks {
            let y = axis.scale.map(*value) + TICK_OFFSET;
            ax.line(plot.x, y, plot.right(), y, stroke.clone());
        }
    }
    if val.show {
        let mut last_right = f64::NEG_INFINITY;
        for t in &ticks {
            let text = tick_text(*t, step_v);
            let x = x_scale.map(*t) + TICK_OFFSET;
            let w = width(fonts, &text, &val.label_style);
            if x - w / 2.0 < last_right + 2.0 {
                continue;
            }
            last_right = x + w / 2.0;
            ax.text(
                x,
                plot.bottom() + UNDER_BARS + val.label_style.size_px(),
                text,
                val.label_style.clone(),
                TextAnchor::Middle,
            );
        }
    }
    if let Some(zoom) = val.zoom {
        let ends = (plot.x, plot.right());
        let places = ticks
            .iter()
            .map(|t| (x_scale.map(*t) + TICK_OFFSET, tick_text(*t, step_v)));
        zoom.draw_under(&mut ax, &val, area.bottom(), ends, fonts, places);
    }
    if let Some(title) = &val.title {
        let text = tailor(fonts, title, &val.title_style, plot.width);
        ax.text(
            plot.x + plot.width / 2.0,
            baseline_centered(
                &val.title_style,
                area.bottom() - line_height(&val.title_style) / 2.0 + val.title_shift(),
            ),
            text,
            val.title_style.clone(),
            TextAnchor::Middle,
        );
    }
    if let Some(title) = &cat.title {
        let text = tailor(fonts, title, &cat.title_style, plot.height);
        ax.push(rotated_text(
            &text,
            &cat.title_style,
            area.x + upright_middle(&cat.title_style),
            plot.y + plot.height / 2.0,
            -90.0,
        ));
    }
    if cat.show {
        let places: Vec<(f64, &String)> = match &side {
            Some(axis) => {
                let ticks = axis.ticks.iter();
                ticks.map(|(v, text)| (axis.scale.map(*v), text)).collect()
            }
            None => {
                let labels = names.iter().take(count).enumerate();
                let middle = |i: usize| plot.y + bands.label_center(i);
                labels.map(|(i, text)| (middle(i), text)).collect()
            }
        };
        for (cy, label) in places {
            let text = if label_room.is_finite() {
                tailor(fonts, label, &cat.label_style, label_room)
            } else {
                label.clone()
            };
            ax.text(
                plot.x - CATEGORY_GAP + 1.0,
                axis_baseline(&cat.label_style, cy),
                text,
                cat.label_style.clone(),
                TextAnchor::End,
            );
        }
    }
    let groups = match groups.is_empty() {
        true => groups,
        false => cartesian::runs(&data.category_levels, count),
    };
    let first_level = area.x + cat.title_room();
    draw_side_levels(
        &mut ax,
        cc,
        &cat.label_style,
        (first_level, plot),
        &bands,
        &groups,
    );
    if scroll {
        let track = Rect::new(
            area.right() - SCROLLBAR_SIZE,
            plot.y,
            SCROLLBAR_SIZE,
            plot.height,
        );
        scrollbar(&mut ax, track, shown_share(count, n), 0.0, true);
    }
    g.push(ax);
    analytics.draw_values(&mut g, plot, &x_scale, true);

    // Bars.
    let style = BarStyle::of(cc);
    let mut bars = Group::new().with_class("pbi-bars");
    for seg in &segs {
        let Some(band) = start_of(seg.category) else {
            continue;
        };
        let (from_top, thick) = seg.slice(thick, style.gap);
        let y = band + from_top;
        let rect_of = |from: f64, to: f64| {
            let (xa, xb) = (x_scale.map_clamped(from), x_scale.map_clamped(to));
            let length = (xb - xa).abs();
            let shown = if stacking == Stacking::Clustered && from != to {
                length.max(1.0)
            } else {
                length
            };
            let start = if xa <= xb { xa } else { xa - shown };
            Rect::new(start, y, shown, thick)
        };
        push_bar(
            &mut bars,
            cc,
            rect_of(seg.from, seg.to),
            bar_color(cc, &inks, seg.series, seg.category),
            seg,
            &style,
            rect_of,
        );
    }
    g.push(bars);

    if labels.iter().any(|l| l.show) {
        let mut lg = Group::new().with_class("pbi-data-labels");
        let mut placed = Vec::new();
        let chosen = side.as_ref().map(|_| labelled(data, &segs, cc.area.width));
        for (seg, text) in segs.iter().zip(&label_texts) {
            let (Some(text), Some(labels)) = (text, labels.get(seg.series)) else {
                continue;
            };
            if chosen
                .as_ref()
                .is_some_and(|c| !c.contains(&(seg.series, seg.category)))
            {
                continue;
            }
            let Some(band) = start_of(seg.category) else {
                continue;
            };
            let (from_top, thick) = seg.slice(thick, style.gap);
            let cy = band + from_top + thick / 2.0;
            let (xa, xb) = (x_scale.map_clamped(seg.from), x_scale.map_clamped(seg.to));
            let color = bar_color(cc, &inks, seg.series, seg.category);
            place_label_h(
                &mut lg,
                &mut placed,
                fonts,
                labels,
                text,
                (xa, xb),
                (cy, thick),
                Rect::new(plot.x, plot.y, area.right() - track_w - plot.x, plot.height),
                stacking == Stacking::Clustered,
                color,
            );
        }
        g.push(lg);
    }
    if !ends.is_empty() {
        let mut group = Group::new().with_class("pbi-totals");
        for (category, end, text) in ends {
            let Some(band) = start_of(category) else {
                continue;
            };
            let (gap, anchor) = if end < 0.0 {
                (-gap_after(&totals), TextAnchor::End)
            } else {
                (gap_after(&totals), TextAnchor::Start)
            };
            let boxed = totals.background.filter(|_| !free(end));
            let inset = boxed.map_or(0.0, |_| BOX_PAD - BOX_GAP);
            let w = width(fonts, &text, &totals.style);
            let x = x_scale.map_clamped(end) + gap;
            let x = if end < 0.0 {
                x.max(plot.x + w + inset)
            } else {
                x.min(plot.right() - w - inset)
            };
            let middle = if anchor == TextAnchor::End {
                x - w / 2.0
            } else {
                x + w / 2.0
            };
            let at = (middle, band + thick / 2.0);
            totals.draw_box(&mut group, at, w);
            group.text(
                x,
                at.1 + LABEL_DROP_EM * totals.style.size_px(),
                text,
                totals.style.clone(),
                anchor,
            );
        }
        g.push(group);
    }
    g
}

/// Text of the data label of every segment.
fn bar_label_texts(
    cc: &ChartCtx<'_>,
    segs: &[Segment],
    labels: &[DataLabels],
) -> Vec<Option<String>> {
    let culture = cc.culture();
    let max_abs = segs.iter().map(|s| s.value.abs()).fold(0.0, f64::max);
    segs.iter()
        .map(|seg| {
            let labels = labels.get(seg.series).filter(|l| l.show)?;
            let s = cc.data.series.get(seg.series)?;
            let (value, formatted) = s.label_value(seg.category)?;
            Some(data_label_in(
                value,
                formatted,
                max_abs,
                &s.label_style(seg.category, labels.unit, culture),
                labels.unit,
                labels.precision,
                culture,
            ))
        })
        .collect()
}

/// Gap between a bar and its label, background included.
fn gap_after(labels: &DataLabels) -> f64 {
    labels.background.map_or(LABEL_GAP, |_| BOX_GAP + BOX_PAD)
}

/// Widens `domain` until every label fits after its bar. `length` is the plot length, `ends`
/// the bar ends with their labels.
fn stretch_for_labels<'a>(
    fonts: &crate::text::FontBook,
    mut domain: (f64, f64),
    length: f64,
    gap: f64,
    ends: impl Iterator<Item = (f64, &'a String, &'a DataLabels)>,
) -> (f64, f64) {
    let mut rooms: Vec<(f64, f64)> = ends
        .map(|(end, text, labels)| {
            let pad = labels.background.map_or(0.0, |_| BOX_PAD);
            (end, gap + pad + width(fonts, text, &labels.style).ceil())
        })
        .collect();
    let most = |below: bool| {
        let side = rooms.iter().filter(|(end, _)| (*end < 0.0) == below);
        side.map(|(_, room)| *room).fold(0.0, f64::max)
    };
    let (below, above) = (most(true), most(false));
    if below + above >= length {
        return domain;
    }
    let kept = kept_share(below, above, length);
    for (_, room) in &mut rooms {
        *room *= kept;
    }
    for _ in 0..LABEL_ROUNDS {
        let before = domain;
        for room in &rooms {
            let (above, below) = if room.0 < 0.0 {
                (None, Some(*room))
            } else {
                (Some(*room), None)
            };
            domain = scale::with_label_room(domain, above, below, length);
        }
        if (domain.1 - domain.0) - (before.1 - before.0) <= (domain.1 - domain.0) * 1e-6 {
            break;
        }
    }
    domain
}

/// Share of its width a label needs inside a stacked segment.
const STACK_LABEL_ROOM: f64 = 1.05;
/// Share of the room for labels that is kept free: Power BI keeps a little less than they need, the
/// more so the narrower the chart.
fn kept_share(below: f64, above: f64, length: f64) -> f64 {
    let room = below + above;
    let (of_room, of_length) = if below.min(above) > 0.0 {
        (0.073, 0.026)
    } else {
        (0.021, 0.003)
    };
    1.0 - ((room * of_room - length * of_length) / room.max(1.0)).max(0.0)
}

/// Most rounds of stretching the axis for its labels.
const LABEL_ROUNDS: usize = 12;
/// Most rounds of laying out the plot: the label column and the bands depend on each other.
const LAYOUT_ROUNDS: usize = 3;

/// Pixels by which a label inside its bar may stick out.
const FIT_SLACK: f64 = 0.02;
/// The same for a label that may leave its bar.
const MOST_SPILL: f64 = 4.0;
/// Room beside a label that has to fit inside its bar.
const LABEL_CLEARANCE: f64 = 4.0;
/// Height of a label's digits, in font sizes.
const LABEL_TALL_EM: f64 = 0.9;

/// `(series, category)` of the columns that get a label: all of them, or a spread of them when
/// the columns are dense.
fn labelled(data: &ChartData, segs: &[Segment], width: f64) -> HashSet<(usize, usize)> {
    let most = ((width / LABEL_EVERY).ceil() as usize).max(FEWEST_LABELS);
    let most = FEWEST_LABELS + (most - FEWEST_LABELS) / 2;
    let mut series: BTreeMap<usize, Vec<(f64, usize, f64)>> = BTreeMap::new();
    for seg in segs {
        if let Some(number) = data.category_number(seg.category) {
            let points = series.entry(seg.series).or_default();
            points.push((number, seg.category, seg.value));
        }
    }
    let mut out = HashSet::new();
    for (series, mut points) in series {
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        let values: Vec<f64> = points.iter().map(|p| p.2).collect();
        let order = line::label_order(&values, most).into_iter().take(most);
        out.extend(order.filter_map(|i| points.get(i).map(|p| (series, p.1))));
    }
    out
}

/// Places a horizontal bar's data label: after the bar end when there is
/// room (clustered), else inside the end (or centred for stacks) with a
/// contrasting color; omitted when it does not fit or would cover a label
/// placed before it.
#[allow(clippy::too_many_arguments)]
fn place_label_h(
    g: &mut Group,
    placed: &mut Vec<Rect>,
    fonts: &crate::text::FontBook,
    labels: &DataLabels,
    text: &str,
    (xa, xb): (f64, f64),
    (cy, thick): (f64, f64),
    plot: Rect,
    outside_first: bool,
    bar: Color,
) {
    let style = &labels.style;
    let w = width(fonts, text, style);
    let mut put = |x: f64, st: TextStyle, anchor: TextAnchor| {
        let left = match anchor {
            TextAnchor::Start => x,
            TextAnchor::Middle => x - w / 2.0,
            TextAnchor::End => x - w,
        };
        let (long, h) = (labels.box_width(w), labels.box_height(st.size_px()));
        let spot = Rect::new(left - (long - w) / 2.0, cy - h / 2.0, long, h);
        let free = |o: &Rect| {
            o.right() <= spot.x
                || spot.right() <= o.x
                || o.bottom() <= spot.y
                || spot.bottom() <= o.y
        };
        if placed.iter().all(free) {
            placed.push(spot);
            labels.draw_box(g, (left + w / 2.0, cy), w);
            g.text(
                x,
                cy + LABEL_DROP_EM * st.size_px(),
                text.to_owned(),
                st,
                anchor,
            );
        }
    };
    let gap = gap_after(labels);
    let forward = xb >= xa;
    let len = (xb - xa).abs();
    let pos = labels.position.as_str();
    let fits_inside = labels.box_width(w) + LABEL_CLEARANCE <= len;
    let spill = if fits_inside && pos != "outsideend" {
        FIT_SLACK
    } else {
        MOST_SPILL
    };
    let outside_ok = if forward {
        xb + gap + w <= plot.right() + spill
    } else {
        xb - gap - w >= plot.x - spill
    };
    if outside_first && labels.after_bar() && outside_ok {
        let (x, anchor) = if forward {
            ((xb + gap).min(plot.right() - w), TextAnchor::Start)
        } else {
            ((xb - gap).max(plot.x + w), TextAnchor::End)
        };
        put(x, style.clone(), anchor);
        return;
    }
    if !fits_inside || labels.box_height(0.0) > thick {
        return;
    }
    let st = inside_label_style(labels, bar);
    let gap = gap.min((len - w) / 2.0);
    let (x, anchor) = if !outside_first || pos == "insidecenter" {
        ((xa + xb) / 2.0, TextAnchor::Middle)
    } else if pos == "insidebase" {
        if forward {
            (xa + gap, TextAnchor::Start)
        } else {
            (xa - gap, TextAnchor::End)
        }
    } else if forward {
        (xb - gap, TextAnchor::End)
    } else {
        (xb + gap, TextAnchor::Start)
    };
    put(x, st, anchor);
}

/// Whether `r` covers part of any of `placed`.
pub(super) fn overlaps(r: &Rect, placed: &[Rect]) -> bool {
    placed
        .iter()
        .any(|q| r.x < q.right() && q.x < r.right() && r.y < q.bottom() && q.y < r.bottom())
}

/// The style of a label inside a bar: the label color when the visual or
/// theme sets one, else a color contrasting with the bar.
fn inside_label_style(labels: &DataLabels, bar: Color) -> TextStyle {
    if labels.explicit_color {
        labels.style.clone()
    } else {
        inside_style(&labels.style, bar)
    }
}

pub(super) fn inside_style(style: &TextStyle, bar: Color) -> TextStyle {
    let mut st = style.clone();
    st.color = if prefers_white_text(bar) {
        Color::WHITE
    } else {
        Color::rgb(0x25, 0x24, 0x23)
    };
    st
}

/// Data label settings of every series.
fn labels_per_series(cc: &ChartCtx<'_>, combo: bool) -> Vec<DataLabels> {
    let objects = &cc.visual.visual.objects;
    (cc.data.series.iter())
        .map(|series| {
            let own = series_objects(objects, &["labels"], cc.data, series);
            let props = cc.props.with_objects(&own);
            let props = if cc.data.is_lone() { &cc.props } else { &props };
            if combo {
                DataLabels::read_combo(props)
            } else {
                DataLabels::read(props, false)
            }
            .in_chart(cc.text_side())
        })
        .collect()
}

/// What the axes of a column chart need.
pub(super) fn column_spec(cc: &ChartCtx<'_>, stacking: Stacking, combo: bool) -> Spec {
    let data = cc.data;
    let culture = cc.culture();
    let (bars_idx, lines_idx) = split_series(data, combo);
    let domain = Analytics::read(cc).widen(bar_domain(data, &bars_idx, stacking));
    let domain2 = (!lines_idx.is_empty()).then(|| line::line_domain(cc, &lines_idx, false));
    let labels = labels_per_series(cc, combo);
    let totals = DataLabels::read_totals(&cc.props, combo).in_chart(cc.text_side());
    let highest = (bars_idx.iter())
        .filter_map(|s| {
            labels
                .get(*s)
                .filter(|l| l.show && (combo || l.after_bar()))
        })
        .max_by(|a, b| a.room_above().total_cmp(&b.room_above()));
    let room = match stacking {
        Stacking::Clustered => highest.map(DataLabels::room_above),
        Stacking::Stacked if totals.show => Some(totals.room_above()),
        _ => None,
    };
    let (some_up, some_down) = match stacking {
        Stacking::Stacked if room.is_some() => {
            let segs = segments(data, &bars_idx, 0..data.len(), stacking);
            let mut sums: BTreeMap<usize, f64> = BTreeMap::new();
            for seg in &segs {
                *sums.entry(seg.category).or_default() += seg.value;
            }
            let up = sums.values().any(|sum| *sum >= 0.0);
            (up, sums.values().any(|sum| *sum < 0.0))
        }
        _ => (domain.1 > 0.0, domain.0 < 0.0),
    };
    let above = room.filter(|_| some_up).map(|room| (domain.1, room));
    let below = room.filter(|_| some_down).map(|room| (domain.0, room));
    Spec {
        domain,
        domain2,
        style: number_style(data, &bars_idx, stacking, culture),
        style2: number_style(data, &lines_idx, Stacking::Clustered, culture),
        allow_continuous: true,
        bars: true,
        above: above.filter(|(highest, _)| *highest > 0.0),
        below,
        single: false,
        marker: 0.0,
    }
}

/// Renders a column chart (vertical bars); with `combo`, `Y2` series are
/// drawn as lines on a secondary axis.
pub fn render_column(cc: &ChartCtx<'_>, stacking: Stacking, combo: bool) -> Group {
    let mut g = Group::new();
    let data = cc.data;
    if data.is_empty() {
        return g;
    }
    let fonts = cc.fonts();
    let colors = series_colors(&cc.data_point_colors(), data, cc.resolver());
    let mut area = cc.area;
    if let Some(legend) = series_legend(cc, &colors) {
        area = legend.draw(&mut g, area, fonts).plot;
    } else {
        area = super::color_scale::draw(cc, &mut g, area);
    }
    if area.is_empty() {
        return g;
    }
    let (bars_idx, lines_idx) = split_series(data, combo);
    let inks = bar_inks(cc, &colors, &bars_idx);
    let culture = cc.culture();
    let labels = labels_per_series(cc, combo);
    let totals = DataLabels::read_totals(&cc.props, combo).in_chart(cc.text_side());
    let spec = column_spec(cc, stacking, combo);
    let names = line::SeriesNames::read(cc, area.width);
    area.width -= names.as_ref().map_or(0.0, |n| n.room);
    let mut layout = cartesian::layout(cc, area, &spec);
    layout.beside = names.as_ref().map_or(0.0, |n| n.room);
    layout.draw_axes(cc, &mut g);
    Analytics::read(cc).draw(cc, &layout, &mut g);
    let visible = layout.x.visible(data.len());
    let segs = segments(data, &bars_idx, visible.clone(), stacking);
    let style = BarStyle::of(cc);
    let mut bars = Group::new().with_class("pbi-bars");
    for seg in &segs {
        let Some((x, w)) = layout.x.bar_slot(cc, seg.category) else {
            continue;
        };
        let (from_left, thick) = seg.slice(w, style.gap);
        let x = x + from_left;
        let rect_of = |from: f64, to: f64| {
            let (ya, yb) = (
                layout.y.scale.map_clamped(from),
                layout.y.scale.map_clamped(to),
            );
            let height = (yb - ya).abs();
            let shown = if stacking == Stacking::Clustered && from != to {
                height.max(1.0)
            } else {
                height
            };
            let top = if ya <= yb { ya } else { ya - shown };
            Rect::new(x, top, thick, shown)
        };
        push_bar(
            &mut bars,
            cc,
            rect_of(seg.from, seg.to),
            bar_color(cc, &inks, seg.series, seg.category),
            seg,
            &style,
            rect_of,
        );
    }
    g.push(bars);
    let (mut placed, mut taken) = (Vec::new(), Vec::new());
    let mut lg = Group::new().with_class("pbi-data-labels");
    if labels.iter().any(|l| l.show) {
        let max_abs = segs.iter().map(|s| s.value.abs()).fold(0.0, f64::max);
        let chosen = matches!(layout.x, cartesian::XAxis::Continuous { .. }).then(|| {
            let on_axis = |s: &&Segment| layout.x.shows(cc, s.category);
            let shown: Vec<Segment> = segs.iter().filter(on_axis).copied().collect();
            labelled(data, &shown, cc.area.width)
        });
        let clustered = stacking == Stacking::Clustered;
        let mut by_series: Vec<&Segment> = segs.iter().collect();
        by_series.sort_by_key(|s| s.series);
        for seg in by_series {
            if chosen
                .as_ref()
                .is_some_and(|c| !c.contains(&(seg.series, seg.category)))
            {
                continue;
            }
            let (Some(s), Some(labels), Some((x, w))) = (
                data.series.get(seg.series),
                labels.get(seg.series).filter(|l| l.show),
                layout.x.bar_slot(cc, seg.category),
            ) else {
                continue;
            };
            let (from_left, thick) = seg.slice(w, style.gap);
            let cx = x + from_left + thick / 2.0;
            let Some((value, formatted)) = s.label_value(seg.category) else {
                continue;
            };
            let text = data_label_in(
                value,
                formatted,
                max_abs,
                &s.label_style(seg.category, labels.unit, culture),
                labels.unit.or(Some(layout.y.unit)),
                labels.precision,
                culture,
            );
            let placed_inside = labels.position.starts_with("inside");
            let text = if placed_inside {
                tailor(fonts, &text, &labels.style, thick - INSIDE_CUT)
            } else {
                text
            };
            let tw = width(fonts, &text, &labels.style);
            let need = labels.box_width(tw);
            let spare = if placed_inside { INSIDE_SPARE } else { -1.0 };
            if (placed_inside || !clustered) && (text.is_empty() || need > thick + spare) {
                continue;
            }
            let (ya, yb) = (
                layout.y.scale.map_clamped(seg.from),
                layout.y.scale.map_clamped(seg.to),
            );
            let lh = line_height(&labels.style);
            let up = yb <= ya;
            let outside_y = if up {
                yb - labels.offset - 0.433 * labels.style.size_px()
            } else {
                yb + labels.offset + 0.442 * labels.style.size_px()
            };
            let fits_outside = outside_y - lh / 2.0 >= layout.plot.y - 0.5
                && outside_y + lh / 2.0 <= layout.plot.bottom() + 0.5;
            let at_base = labels.position == "insidebase";
            let at_end = !at_base
                && labels.position != "insidecenter"
                && (clustered || labels.position == "insideend");
            let gap = if at_base || at_end { INSIDE_GAP } else { 0.0 };
            let (cy, st) = if clustered && fits_outside && !labels.position.starts_with("inside") {
                (outside_y, labels.style.clone())
            } else if (ya - yb).abs() >= labels.box_height(lh) + gap {
                let color = bar_color(cc, &inks, seg.series, seg.category);
                let away = INSIDE_GAP + lh / 2.0 + labels.background.map_or(0.0, |_| BOXED_INSET);
                let inset = if up == at_base { -away } else { away };
                let cy = if at_base {
                    ya + inset
                } else if at_end {
                    yb + inset
                } else {
                    (ya + yb) / 2.0
                };
                let style = match combo {
                    true => labels.style.clone(),
                    false => inside_label_style(labels, color),
                };
                (cy, style)
            } else {
                continue;
            };
            let px = st.size_px();
            let cx = (cx - tw / 2.0)
                .min(layout.plot.right() - tw)
                .max(layout.plot.x)
                + tw / 2.0;
            let tall = LABEL_TALL_EM * px;
            let wide = labels.own_width(tw);
            let rect = Rect::new(cx - wide / 2.0, cy - tall / 2.0, wide, tall);
            if overlaps(&rect, &placed) {
                continue;
            }
            placed.push(rect);
            let high = line::label_room(labels, px);
            taken.push(Rect::new(cx - wide / 2.0, cy - high / 2.0, wide, high));
            labels.draw(&mut lg, fonts, (cx, cy), text, st);
        }
    }
    let lines = (!lines_idx.is_empty()).then(|| {
        let axis = layout.y2.as_ref().unwrap_or(&layout.y);
        line::draw_series(
            cc, &layout, &lines_idx, &colors, axis, false, false, &mut taken,
        )
    });
    if let Some(lines) = lines {
        g.push(lines);
    }
    if stacking == Stacking::Stacked {
        column_totals(cc, &mut g, &layout, &segs, &totals);
    }
    if !lg.is_empty() {
        g.push(lg);
    }
    if let Some(names) = names {
        let axis = layout.y2.as_ref().unwrap_or(&layout.y);
        let mut group = Group::new().with_class("pbi-series-labels");
        names.draw(
            cc,
            &layout,
            &lines_idx,
            (axis, false),
            &mut Vec::new(),
            &mut group,
        );
        g.push(group);
    }
    g
}

/// Gap between a stack and its total with a background.
const TOTAL_GAP: f64 = 6.0;
/// Gap between a stack and its total.
const PLAIN_TOTAL_GAP: f64 = 7.0;

/// `(category, end, text)` of the total of every stack.
fn stack_ends(
    cc: &ChartCtx<'_>,
    segs: &[Segment],
    totals: &DataLabels,
    unit: Option<DisplayUnit>,
) -> Vec<(usize, f64, String)> {
    let mut stacks: BTreeMap<usize, (f64, f64, f64)> = BTreeMap::new();
    for seg in segs {
        let (sum, low, high) = stacks.entry(seg.category).or_default();
        *sum += seg.value;
        *low = low.min(seg.to);
        *high = high.max(seg.to);
    }
    let max_abs = stacks.values().map(|s| s.0.abs()).fold(0.0, f64::max);
    let series = segs.first().and_then(|s| cc.data.series.get(s.series));
    let format = series.and_then(|s| s.format_string.as_deref());
    let format = NumberStyle::from_format_in(format, cc.culture());
    let unit = totals.unit.or(unit);
    let decimals = totals.precision;
    let text = |sum| data_label_in(sum, "", max_abs, &format, unit, decimals, cc.culture());
    stacks
        .into_iter()
        .filter(|(_, (sum, ..))| *sum != 0.0)
        .map(|(category, (sum, low, high))| {
            let end = if sum < 0.0 { low } else { high };
            (category, end, text(sum))
        })
        .collect()
}

/// Draws the totals above stacked columns.
fn column_totals(
    cc: &ChartCtx<'_>,
    g: &mut Group,
    layout: &cartesian::Layout,
    segs: &[Segment],
    totals: &DataLabels,
) {
    if !totals.show {
        return;
    }
    let mut group = Group::new().with_class("pbi-totals");
    let gap = if totals.background.is_some() {
        TOTAL_GAP
    } else {
        PLAIN_TOTAL_GAP
    };
    for (category, end, text) in stack_ends(cc, segs, totals, Some(layout.y.unit)) {
        let Some((x, w)) = layout.x.bar_slot(cc, category) else {
            continue;
        };
        let px = totals.style.size_px();
        let end_y = layout.y.scale.map_clamped(end);
        let y = if end < 0.0 {
            end_y + gap + 0.442 * px
        } else {
            end_y - gap - 0.433 * px
        };
        let half = totals.box_height(LABEL_TALL_EM * px) / 2.0;
        let (top, bottom) = (layout.plot.y + half, layout.plot.bottom() - half);
        let y = y.min(bottom).max(top);
        totals.draw(
            &mut group,
            cc.fonts(),
            (x + w / 2.0, y),
            text,
            totals.style.clone(),
        );
    }
    g.push(group);
}
