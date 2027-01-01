//! Layout of charts with the category axis at the bottom (column, line,
//! area, combo): value axis on the left (and a secondary one on the right
//! for combos), category bands or a continuous x scale, category label
//! wrapping/rotation and horizontal scrolling.
//!
//! - The plot starts 8px under the top of the area, ends at its right edge
//!   and leaves the widest value label plus 10px at the left.
//! - Bands: see [`Bands`]; when `n` bands of `preferredCategoryWidth`
//!   (20px) do not fit, only the first ones that fit are drawn and a
//!   scrollbar is shown.
//! - Labels: one line when they fit the band, else wrapped at spaces, else
//!   slanted −35° (−90° when scrolling); wrapped and slanted ones take at
//!   most `maxMarginFactor` (25%) of the height.
//! - A continuous axis (dates or numbers on a line/area chart unless
//!   `categoryAxis.axisType` is `Categorical`) uses [`scale::time_ticks`]
//!   or nice numeric ticks.

use pbi_engine::Value;
use pbi_locale::Culture;

use crate::scene::{Group, Rect, Stroke, TextAnchor, TextNode, Transform};
use crate::text::{FontBook, TextStyle};

use super::axis::{
    AxisKind, AxisSettings, GRIDLINE_COLOR, SCROLLBAR_SIZE, SMALL_LABEL_PT, scrollbar, shown_share,
};
use super::format::{DisplayUnit, NumberStyle, axis_unit, number_in, tick_label_in};
use super::labels::{
    DOTS, axis_baseline, baseline_centered, line_height, measuring_style, rotated_text,
    slanted_text, tailor, upright_middle, width,
};
use super::scale::{self, Bands, LinearScale};
use super::{ChartCtx, ContinuousKind};

/// Gap between value tick labels and the plot.
pub(super) const TICK_GAP: f64 = 10.0;
/// Space above the plot, half of which the topmost tick label uses.
pub(super) const PLOT_TOP: f64 = 9.0;
/// Room under the plot for one line of category labels, on top of its line
/// height.
pub(super) const LABEL_ROOM: f64 = 9.0;
/// Margin at both ends of a continuous axis.
const CONTINUOUS_MARGIN: f64 = 10.0;
/// Angle of slanted category labels (degrees).
const SLANT: f64 = 35.0;
/// Length of a slanted label along the axis, as a share of its width.
const SLANTED_LENGTH: f64 = 0.93;
/// Extra room for it, except with small labels.
const SLANTED_MORE: f64 = 9.6;
/// Most room made left of the plot for the first slanted label.
const MOST_NAME_ROOM: f64 = 35.0;
/// Slanted labels stay this far from the left edge.
const SLANTED_LEFT: f64 = 3.0;
/// Distance from the centre of a band to the end of its slanted label.
const SLANTED_START: f64 = 10.0;
/// Two value axes become one when they share at least this part of their range.
const MERGE_RATIO: f64 = 0.1;
/// Height of wrapped labels beside their lines.
const WRAPPED_ROOM: f64 = 14.0;
/// Gap between the plot and the first wrapped line.
const WRAPPED_TOP: f64 = 11.0;
/// Room between two labels on one line.
const NAME_GAP: f64 = 3.93;
/// Room between two wrapped labels.
const WRAP_GAP: f64 = 4.2;
/// Largest share of the width for value labels.
const MOST_SIDE_LABELS: f64 = 0.25;
/// Pixels by which a line of several words may be too wide.
const JOIN_SPARE: f64 = 0.27;
/// Room between two names of an outer category level.
pub(super) const GROUP_MARGIN: f64 = 4.0;
/// Height of an outer category level beside its text.
pub(super) const LEVEL_ROOM: f64 = 5.0;
/// Extra height between upright labels and the outer levels.
const UPRIGHT_LEVEL_ROOM: f64 = 8.3;
/// Lines between groups start this much lower under upright labels.
const UPRIGHT_BORDER: f64 = 3.0;
/// Room under slanted labels.
const ROTATED_ROOM: f64 = 2.7;
/// The part of that room that grows with the font, in font sizes.
const ROTATED_ROOM_EM: f64 = 0.15;
/// An axis title stands this much nearer to slanted labels.
const TITLE_NEARER: f64 = 1.6;
/// Room under upright labels above a scrollbar.
const SCROLLED_ROOM: f64 = 16.9;
/// Slanted and upright labels may pass `maxMarginFactor` by this much.
const ROTATED_CAP: f64 = 14.75;
/// Extra length of slanted labels without an axis title under them.
const UNTITLED_SPARE: f64 = 11.0;
/// Extra height of slanted labels before they are cut.
const SLANTED_SPARE: f64 = 2.0;
/// Small slanted labels are cut this much sooner.
const SLANTED_LESS: f64 = 4.6;
/// Room of upright labels under small multiples.
const PANEL_LABEL_ROOM: f64 = 22.4;
/// Room for the scrollbar without category labels.
const BARE_SCROLL: f64 = 6.0;
/// Labels that leave a lower plot than this are left out.
const SMALLEST_PLOT: f64 = 10.0;
/// Extra gap between slanted labels and the axis title.
const ROTATED_TITLE: f64 = 12.0;
/// Gap between the plot and the category labels.
const UNDER_AXIS: f64 = 4.0;
/// The end of a slanted label lies this much left of its tick, in font sizes.
const SLANTED_BACK_EM: f64 = 0.569;
/// And this much under it.
const SLANTED_DOWN_EM: f64 = 0.57;
/// Further shift of the end of larger slanted labels, in font sizes.
const SLANTED_MORE_EM: f64 = 0.32;
/// Length of the ticks of a second axis.
const SECOND_TICK: f64 = 6.0;
/// Ticks, gridlines and labels sit on pixel centres.
pub(super) const TICK_OFFSET: f64 = 0.5;
/// Most category labels measured for layout decisions.
const MAX_MEASURED: usize = 2_000;

/// How category labels are drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LabelMode {
    Horizontal,
    /// Broken at spaces into at most this many lines.
    Wrapped(usize),
    /// Slanted by this many degrees (negative: counter-clockwise).
    Rotated(f64),
}

/// The x axis.
#[derive(Debug, Clone, PartialEq)]
pub enum XAxis {
    /// Category bands: categories `first..first + count` are visible.
    Bands {
        first: usize,
        count: usize,
        /// Left edge of the first visible band.
        x0: f64,
        bands: Bands,
        mode: LabelMode,
        groups: Vec<Vec<(usize, usize, String)>>,
        /// Total number of categories (scrollbar).
        total: usize,
    },
    /// A continuous scale (category values as numbers / OLE dates).
    Continuous {
        scale: LinearScale,
        thick: f64,
        kind: ContinuousKind,
        ticks: Vec<(f64, String)>,
        reserve: f64,
    },
}

impl XAxis {
    /// Where the points and the label of category `i` are, if visible.
    pub fn center(&self, cc: &ChartCtx<'_>, i: usize) -> Option<f64> {
        match self {
            XAxis::Bands {
                first,
                count,
                x0,
                bands,
                ..
            } => (i >= *first && i < first + count).then(|| x0 + bands.label_center(i - first)),
            XAxis::Continuous { scale, .. } => cc.data.category_number(i).map(|v| scale.map(v)),
        }
    }

    /// Visible category indices.
    pub fn visible(&self, n: usize) -> std::ops::Range<usize> {
        match self {
            XAxis::Bands { first, count, .. } => *first..(first + count).min(n),
            XAxis::Continuous { .. } => 0..n,
        }
    }

    /// Whether category `i` lies on the axis, which `start` and `end` can shorten.
    pub fn shows(&self, cc: &ChartCtx<'_>, i: usize) -> bool {
        match self {
            XAxis::Bands { .. } => true,
            XAxis::Continuous { scale, .. } => cc
                .data
                .category_number(i)
                .is_some_and(|v| (scale.d0..=scale.d1).contains(&v)),
        }
    }

    /// Bar slot `(x, width)` of category `i` .
    pub fn bar_slot(&self, cc: &ChartCtx<'_>, i: usize) -> Option<(f64, f64)> {
        match self {
            XAxis::Bands {
                first,
                count,
                x0,
                bands,
                ..
            } if i >= *first && i < first + count => {
                Some((x0 + bands.start(i - first), bands.thick))
            }
            XAxis::Continuous { thick, .. } if *thick > 0.0 && self.shows(cc, i) => {
                self.center(cc, i).map(|x| (x - thick / 2.0, *thick))
            }
            _ => None,
        }
    }
}

/// A value axis: scale, ticks and their labels.
#[derive(Debug, Clone, PartialEq)]
pub struct ValueAxis {
    pub settings: AxisSettings,
    pub scale: LinearScale,
    pub ticks: Vec<f64>,
    pub labels: Vec<String>,
    /// The unit of the labels.
    pub unit: DisplayUnit,
}

impl ValueAxis {
    /// Where the labels of an axis on the side stand.
    pub(super) fn places(&self) -> impl Iterator<Item = (f64, String)> {
        let ticks = self.ticks.iter().zip(&self.labels);
        ticks.map(|(t, label)| (self.scale.map(*t) + TICK_OFFSET, label.clone()))
    }
}

/// What [`layout`] needs from the chart.
#[derive(Debug, Clone, PartialEq)]
pub struct Spec {
    /// Primary data domain.
    pub domain: (f64, f64),
    /// Secondary (combo line) data domain.
    pub domain2: Option<(f64, f64)>,
    pub style: NumberStyle,
    pub style2: NumberStyle,
    /// Lines/areas may use a continuous axis.
    pub allow_continuous: bool,
    /// Bands have an inner padding (bars) or none (points).
    pub bars: bool,
    /// The highest value with a label above it, and the height it needs.
    pub above: Option<(f64, f64)>,
    /// The lowest value with a label under it, and the height it needs.
    pub below: Option<(f64, f64)>,
    /// All values are the same.
    pub single: bool,
    /// Radius of the markers on the points, which stay inside the plot.
    pub marker: f64,
}

/// The place of one of the small multiples, which share their axes.
#[derive(Debug, Clone, PartialEq)]
pub struct Panel {
    /// The panel without its text.
    pub cell: Rect,
    /// Height of all panels together.
    pub height: f64,
    pub domain: (f64, f64),
    pub domain2: Option<(f64, f64)>,
    /// The side the labels of the value axis stand against, on the first
    /// panel of a row.
    pub left: Option<f64>,
    /// The same for the second value axis, on the last panel of a row.
    pub right: Option<f64>,
    /// Where the category labels hang from, on the last panel of a column.
    pub under: Option<f64>,
}

/// The computed layout.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub area: Rect,
    pub plot: Rect,
    pub category: AxisSettings,
    pub x: XAxis,
    pub y: ValueAxis,
    pub y2: Option<ValueAxis>,
    /// Height of the category label row.
    label_row: f64,
    scroll: bool,
    left: f64,
    right: f64,
    under: f64,
    /// What stands right of the plot and counts as part of it for the title.
    pub beside: f64,
}

fn value_axis(
    settings: AxisSettings,
    domain: (f64, f64),
    style: &NumberStyle,
    h: f64,
    culture: &Culture,
) -> ValueAxis {
    axis_with(
        settings,
        domain,
        style,
        scale::tick_count(h, false),
        culture,
    )
}

/// The first axis and, for series that have one, the second. Unless the ends are fixed, both get
/// the same number of ticks.
fn with_second(
    first: ValueAxis,
    (style, bars): (&NumberStyle, Option<(f64, f64)>),
    second: Option<(AxisSettings, (f64, f64), &NumberStyle)>,
    (count, automatic): (usize, bool),
    culture: &Culture,
) -> (ValueAxis, Option<ValueAxis>) {
    let Some((settings, data2, style2)) = second else {
        return (first, None);
    };
    let y2 = axis_with(settings, data2, style2, count, culture);
    let most = first.ticks.len().max(y2.ticks.len());
    if !automatic || most >= count {
        return (first, Some(y2));
    }
    let again = |axis: ValueAxis, style, data: Option<(f64, f64)>| {
        let settings = axis.settings.clone();
        let fuller = match data {
            Some(data) => axis_with(settings, data, style, most, culture),
            None => {
                let domain = (axis.scale.d0, axis.scale.d1);
                let ticks = scale::axis_ticks(domain.0, domain.1, most);
                axis_in(settings, domain, style, ticks, culture)
            }
        };
        if fuller.ticks.len() < axis.ticks.len().min(2) {
            axis
        } else {
            fuller
        }
    };
    (
        again(first, style, bars),
        Some(again(y2, style2, bars.and(Some(data2)))),
    )
}

/// `true` if the chart itself decides whether to draw a second axis.
fn automatic_second(cc: &ChartCtx<'_>) -> bool {
    second_shown(cc).is_none() && !fixed_ends(cc)
}

/// `true` if an end of either value axis of a combo is set.
fn fixed_ends(cc: &ChartCtx<'_>) -> bool {
    let own = |name| cc.props.objects().number("valueAxis", name).is_some();
    is_combo(cc) && ["start", "end", "secStart", "secEnd"].into_iter().any(own)
}

/// `secShow` of a combo, if set.
fn second_shown(cc: &ChartCtx<'_>) -> Option<bool> {
    let set = cc.props.objects().bool("valueAxis", "secShow");
    set.filter(|_| is_combo(cc))
}

/// `true` if every series of a line or area chart is on the second axis.
fn only_second(cc: &ChartCtx<'_>) -> bool {
    let series = &cc.data.series;
    !is_combo(cc) && !series.is_empty() && series.iter().all(|s| s.secondary)
}

/// `settings` of the first axis, hidden when no series uses it.
fn first_shown(cc: &ChartCtx<'_>, settings: AxisSettings) -> AxisSettings {
    let hidden = only_second(cc);
    AxisSettings {
        show: settings.show && !hidden,
        title: settings.title.filter(|_| !hidden),
        zoom: settings.zoom.filter(|_| !hidden),
        ..settings
    }
}

/// `true` for line and column combos.
fn is_combo(cc: &ChartCtx<'_>) -> bool {
    cc.props.visual_type().ends_with("ComboChart")
}

/// A value axis over `domain` with about `count` ticks.
pub(super) fn axis_with(
    settings: AxisSettings,
    domain: (f64, f64),
    style: &NumberStyle,
    count: usize,
    culture: &Culture,
) -> ValueAxis {
    let domain = settings.domain(domain, count);
    axis_in(
        settings,
        domain,
        style,
        scale::axis_ticks(domain.0, domain.1, count),
        culture,
    )
}

/// A value axis with the given ticks.
fn axis_in(
    settings: AxisSettings,
    domain: (f64, f64),
    style: &NumberStyle,
    ticks: Vec<f64>,
    culture: &Culture,
) -> ValueAxis {
    let step = match (ticks.first(), ticks.get(1)) {
        (Some(a), Some(b)) => b - a,
        _ => (domain.1 - domain.0).abs(),
    };
    let settings_unit = settings.unit;
    let labels = ticks
        .iter()
        .map(|t| tick_label_in(*t, step, style, settings.unit, culture))
        .collect();
    ValueAxis {
        settings,
        scale: LinearScale::new(domain, (0.0, 1.0)),
        ticks,
        labels,
        unit: settings_unit.unwrap_or_else(|| axis_unit(step)),
    }
}

/// Width of the value labels; 0 when they are hidden.
pub(super) fn labels_width(fonts: &FontBook, axis: &ValueAxis) -> f64 {
    if !axis.settings.show {
        return 0.0;
    }
    widest(fonts, axis, &axis.settings.label_style)
}

/// Width of the widest label in `style`, in whole pixels.
fn widest(fonts: &FontBook, axis: &ValueAxis, style: &TextStyle) -> f64 {
    let labels = axis.labels.iter().map(|l| width(fonts, l, style));
    labels.fold(0.0, f64::max).ceil()
}

/// The range that holds both.
fn united(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    (a.0.min(b.0), a.1.max(b.1))
}

/// Number of ticks of the value axis for a plot `height` high.
fn ticks_for(spec: &Spec, height: f64) -> usize {
    let count = scale::tick_count(height, false);
    match spec.single {
        true => scale::count_around(count, spec.domain),
        false => count,
    }
}

/// `true` if two ranges share enough to be drawn on one axis ([`MERGE_RATIO`]).
fn overlap(a: (f64, f64), b: (f64, f64)) -> bool {
    let all = united(a, b);
    let shared = a.1.min(b.1) - a.0.max(b.0);
    shared > 0.0 && shared >= MERGE_RATIO * (all.1 - all.0)
}

/// Lays out the axes inside `area`.
pub fn layout(cc: &ChartCtx<'_>, area: Rect, spec: &Spec) -> Layout {
    if let Some(panel) = cc.panel {
        return panel_layout(cc, spec, panel);
    }
    let fonts = cc.fonts();
    let data = cc.data;
    let resolver = cc.resolver();
    let category = AxisSettings::read(
        &cc.props,
        resolver,
        AxisKind::Category,
        data.category_title(),
        cc.text_side(),
    )
    .along_bottom(cc.area.height);
    let val_settings = AxisSettings::read(
        &cc.props,
        resolver,
        AxisKind::Value,
        data.value_title(false),
        cc.text_side(),
    )
    .along_side(cc.area.width);
    let val_settings = first_shown(cc, val_settings);
    let category = AxisSettings {
        show: category.show && !data.category_metas.is_empty(),
        title: own_level_title(cc, category.title),
        ..category
    };
    let lh_cat = line_height(&category.label_style);
    let mut category = category;
    let mut bottom_title = category.title_room();
    if category.title.is_some() {
        let over = match (category.show, val_settings.show) {
            (true, _) | (false, true) => LABEL_ROOM - 1.0,
            (false, false) => 2.0 * (LABEL_ROOM - 1.0),
        };
        bottom_title = (bottom_title - over).max(0.0);
    }
    let continuous = spec.allow_continuous && !category.categorical;
    let continuous_kind = if continuous {
        data.continuous_kind()
    } else {
        None
    };
    if continuous_kind.is_some() {
        category
            .gridlines
            .clone_from(&category.continuous_gridlines);
    }
    if !category.show {
        category.gridlines = None;
    }
    let ends = category.ends(&val_settings);
    let whole = (area.x, area.width);
    let est_row = match continuous_kind {
        None if category.show => bands(cc, &category, spec, whole, area, (ends, 0.0)).1,
        _ => lh_cat + LABEL_ROOM,
    };
    let est_h = (area.height - PLOT_TOP - bottom_title - est_row).max(1.0);
    let (domain, domain2) = value_domains(cc, spec, &val_settings, est_h);
    let y2_settings = domain2.map(|_| {
        AxisSettings::read(
            &cc.props,
            resolver,
            AxisKind::Second,
            data.value_title(true),
            cc.text_side(),
        )
        .along_side(cc.area.width)
    });
    let bare = if category.title.is_none()
        && !val_settings.show
        && !y2_settings.as_ref().is_some_and(|s| s.show)
    {
        1.0
    } else {
        PLOT_TOP
    };
    let left_title = val_settings.title_room();
    let right_title = y2_settings.as_ref().map_or(0.0, AxisSettings::title_room);
    let culture = cc.culture();
    let (est_settings, est_domain) = shared_axis(&val_settings, domain, spec, domain2, est_h);
    let y_est = value_axis(est_settings, est_domain, &spec.style, est_h, culture);
    let automatic = automatic_second(cc);
    let (y_est, y2_est) = with_second(
        y_est,
        (&spec.style, spec.bars.then_some(domain)),
        y2_settings
            .clone()
            .zip(domain2)
            .map(|(s, d)| (s, d, &spec.style2)),
        (scale::tick_count(est_h, false), automatic),
        culture,
    );
    let most = cc.area.width * MOST_SIDE_LABELS;
    let (tick_w, tick_gap) = if val_settings.show {
        (labels_width(fonts, &y_est).min(most), TICK_GAP)
    } else {
        (0.0, 0.0)
    };
    let right_w = match &y2_est {
        Some(axis) if axis.settings.show => {
            // Power BI measures the second axis in the font of the first and cuts wider labels.
            let first = &val_settings.label_style;
            right_title + widest(fonts, axis, first) + TICK_GAP
        }
        Some(_) => right_title,
        None => 0.0,
    };
    let across = |tick_w: f64| {
        let left = left_title + tick_w + tick_gap;
        (area.x + left, (area.width - left - right_w).max(1.0))
    };
    let (mut plot_x, mut plot_w) = across(tick_w);
    let bar_padding = spec.bars.then_some(category.inner_padding);
    let (x, label_row, scroll) = match continuous_kind {
        Some(kind) => {
            let place = |(x, w)| continuous_axis(cc, kind, &category, x, w, bar_padding);
            let mut x = place((plot_x, plot_w));
            let room = first_tick_room(cc, &category, &x, plot_x);
            if room > tick_w {
                (plot_x, plot_w) = across(room);
                x = place((plot_x, plot_w));
            }
            let row = if category.show {
                lh_cat + LABEL_ROOM
            } else {
                bare
            };
            (x, row, false)
        }
        None => {
            let place = |span| bands(cc, &category, spec, span, area, (ends, bare));
            let first = place((plot_x, plot_w));
            match first_name_room(cc, &category, &first.0) {
                Some(room) if room > tick_w => {
                    (plot_x, plot_w) = across(room);
                    place((plot_x, plot_w))
                }
                _ => first,
            }
        }
    };
    let slanted = matches!(
        &x,
        XAxis::Bands {
            mode: LabelMode::Rotated(_),
            ..
        }
    );
    if area.height - PLOT_TOP - bottom_title - label_row < SMALLEST_PLOT {
        category.title = None;
        bottom_title = 0.0;
    }
    let bottom_title = if slanted && !small(&category) && bottom_title > 0.0 {
        bottom_title + ROTATED_TITLE
    } else {
        bottom_title
    };
    let scroll_h = if scroll { SCROLLBAR_SIZE } else { 0.0 };
    let plot_y = area.y + PLOT_TOP;
    let plot_bottom = (area.bottom() - bottom_title - label_row - scroll_h).max(plot_y + 1.0);
    let plot = Rect::new(plot_x, plot_y, plot_w, plot_bottom - plot_y);
    let fixed_end = val_settings.end.is_some();
    let count = ticks_for(spec, plot.height);
    let (val_settings, domain) = shared_axis(&val_settings, domain, spec, domain2, plot.height);
    let y = axis_with(val_settings, domain, &spec.style, count, culture);
    let (mut y, y2) = with_second(
        y,
        (&spec.style, spec.bars.then_some(domain)),
        y2_settings.zip(domain2).map(|(s, d)| (s, d, &spec.style2)),
        (count, automatic),
        culture,
    );
    if only_second(cc) {
        y.ticks.clear();
        y.labels.clear();
    }
    let (mut lo, mut hi) = (y.scale.d0, y.scale.d1);
    let above = spec.above.filter(|_| !fixed_end);
    let below = spec.below.filter(|_| y.settings.start.is_none());
    (lo, hi) = scale::with_label_room((lo, hi), above, below, plot.height);
    if spec.marker > 0.0 {
        let roomy = room_for_markers((lo, hi), spec.domain, plot.height, spec.marker);
        lo = if y.settings.start.is_none() {
            roomy.0
        } else {
            lo
        };
        hi = if fixed_end { hi } else { roomy.1 };
    }
    y.scale = LinearScale::new((lo, hi), (plot.bottom(), plot.y));
    if labels_width(fonts, &y) > most {
        let style = &y.settings.label_style;
        for label in &mut y.labels {
            *label = tailor(fonts, label, style, most - TICK_GAP);
        }
    }
    let y2 = y2.map(|mut axis| {
        axis.scale = LinearScale::new((axis.scale.d0, axis.scale.d1), (plot.bottom(), plot.y));
        axis
    });
    Layout {
        area,
        plot,
        category,
        x,
        y,
        y2,
        label_row,
        scroll,
        left: plot.x,
        right: plot.right(),
        under: plot.bottom(),
        beside: 0.0,
    }
}

/// The ranges of the first and the second axis, before rounding.
fn value_domains(
    cc: &ChartCtx<'_>,
    spec: &Spec,
    settings: &AxisSettings,
    height: f64,
) -> ((f64, f64), Option<(f64, f64)>) {
    let first = spec.domain;
    let count = scale::tick_count(height, false);
    let nice = |(lo, hi)| match settings.round_range {
        true => scale::nice_domain(lo, hi, count),
        false => (lo, hi),
    };
    let apart = fixed_ends(cc) || !is_combo(cc);
    let shown = second_shown(cc).or(apart.then_some(true));
    match (spec.domain2, shown) {
        (Some(second), Some(false)) => (united(first, second), None),
        (Some(second), None) if overlap(nice(first), nice(second)) => (united(first, second), None),
        (second, _) => (first, second),
    }
}

/// Settings and range of the first axis when it also holds the series of the second.
fn shared_axis(
    settings: &AxisSettings,
    domain: (f64, f64),
    spec: &Spec,
    second: Option<(f64, f64)>,
    height: f64,
) -> (AxisSettings, (f64, f64)) {
    let other = spec.domain2.filter(|_| second.is_none());
    let free = settings.round_range && settings.start.is_none() && settings.end.is_none();
    let Some(other) = other.filter(|_| free) else {
        return (settings.clone(), domain);
    };
    let count = scale::tick_count(height, false);
    let round = |(lo, hi)| scale::nice_domain(lo, hi, count);
    let settings = AxisSettings {
        round_range: false,
        ..settings.clone()
    };
    (settings, united(round(spec.domain), round(other)))
}

/// Height that `maxMarginFactor` is a share of: of the panel with small multiples.
fn chart_height(cc: &ChartCtx<'_>) -> f64 {
    cc.panel.map_or(cc.area.height, |p| p.height)
}

/// Axis settings inside a panel: no title and no zoom slider.
fn panel_axis(cc: &ChartCtx<'_>, kind: AxisKind, height: f64) -> AxisSettings {
    AxisSettings {
        title: None,
        zoom: None,
        ..AxisSettings::read(&cc.props, cc.resolver(), kind, None, height)
    }
}

/// The value axes shared by the panels.
fn panel_values(cc: &ChartCtx<'_>, spec: &Spec, height: f64) -> (ValueAxis, Option<ValueAxis>) {
    let culture = cc.culture();
    let first = first_shown(cc, panel_axis(cc, AxisKind::Value, height));
    let (domain, domain2) = value_domains(cc, spec, &first, height);
    let (first, domain) = shared_axis(&first, domain, spec, domain2, height);
    let y = value_axis(first, domain, &spec.style, height, culture);
    let (mut y, y2) = with_second(
        y,
        (&spec.style, spec.bars.then_some(domain)),
        domain2.map(|d| (panel_axis(cc, AxisKind::Second, height), d, &spec.style2)),
        (scale::tick_count(height, false), automatic_second(cc)),
        culture,
    );
    if only_second(cc) {
        y.ticks.clear();
        y.labels.clear();
    }
    (y, y2)
}

/// Room left and right of a row of small multiples of about `height`.
pub fn panel_sides(cc: &ChartCtx<'_>, spec: &Spec, height: f64) -> (f64, f64) {
    let (y, y2) = panel_values(cc, spec, (height - 2.0 * PLOT_TOP).max(1.0));
    let side = |axis: &ValueAxis| match labels_width(cc.fonts(), axis) {
        w if w > 0.0 => w + TICK_GAP,
        _ => 0.0,
    };
    (side(&y), y2.as_ref().map_or(0.0, side))
}

/// How category labels stand under small multiples of `w` wide, and the
/// height they take.
pub fn panel_label_mode(cc: &ChartCtx<'_>, spec: &Spec, w: f64) -> (LabelMode, f64) {
    let category = panel_axis(cc, AxisKind::Category, chart_height(cc));
    let style = &category.label_style;
    if !category.show || cc.data.category_metas.is_empty() {
        return (LabelMode::Horizontal, 0.0);
    }
    let flat = (LabelMode::Horizontal, line_height(style) + LABEL_ROOM);
    if spec.allow_continuous && !category.categorical && cc.data.continuous_kind().is_some() {
        return flat;
    }
    let inner = if spec.bars {
        category.inner_padding
    } else {
        1.0
    };
    let bands = Bands::new(w, cc.data.len(), category.min_category, inner);
    let widest = cc
        .data
        .categories
        .iter()
        .take(bands.count.min(MAX_MEASURED))
        .map(|t| width(cc.fonts(), t, style))
        .fold(0.0, f64::max);
    if widest <= bands.step {
        return flat;
    }
    let most = chart_height(cc) * category.max_margin + ROTATED_CAP;
    (
        LabelMode::Rotated(-90.0),
        (widest + PANEL_LABEL_ROOM).min(most),
    )
}

/// Layout of one panel, with the axes that all panels share.
fn panel_layout(cc: &ChartCtx<'_>, spec: &Spec, panel: &Panel) -> Layout {
    let cell = panel.cell;
    let height = (cell.height - 2.0 * PLOT_TOP).max(1.0);
    let plot = Rect::new(cell.x, cell.y + PLOT_TOP, cell.width, height);
    let shared = Spec {
        domain: panel.domain,
        domain2: panel.domain2,
        ..spec.clone()
    };
    let (mut y, mut y2) = panel_values(cc, &shared, height);
    y.settings.show &= panel.left.is_some();
    y.scale = LinearScale::new((y.scale.d0, y.scale.d1), (plot.bottom(), plot.y));
    if let Some(y2) = &mut y2 {
        y2.settings.show &= panel.right.is_some();
        y2.scale = LinearScale::new((y2.scale.d0, y2.scale.d1), (plot.bottom(), plot.y));
    }
    let mut category = panel_axis(cc, AxisKind::Category, chart_height(cc));
    let continuous = if spec.allow_continuous && !category.categorical {
        cc.data.continuous_kind()
    } else {
        None
    };
    let inner = if spec.bars {
        category.inner_padding
    } else {
        1.0
    };
    let x = match continuous {
        Some(kind) => {
            let padding = spec.bars.then_some(category.inner_padding);
            continuous_axis(cc, kind, &category, plot.x, plot.width, padding)
        }
        None => {
            let n = cc.data.len();
            let bands = Bands::new(plot.width, n, category.min_category, inner);
            XAxis::Bands {
                first: 0,
                count: bands.count,
                x0: plot.x,
                bands,
                mode: panel_label_mode(cc, spec, plot.width).0,
                groups: Vec::new(),
                total: n,
            }
        }
    };
    category.show &= panel.under.is_some() && !cc.data.category_metas.is_empty();
    Layout {
        area: cell,
        plot,
        category,
        x,
        y,
        y2,
        label_row: 0.0,
        scroll: false,
        left: panel.left.unwrap_or(plot.x),
        right: panel.right.unwrap_or(plot.right()),
        under: panel.under.unwrap_or(plot.bottom()),
        beside: 0.0,
    }
}

/// `axis` widened until markers of `radius` at both ends of `data` fit in `height`.
pub(super) fn room_for_markers(
    (mut lo, mut hi): (f64, f64),
    data: (f64, f64),
    height: f64,
    radius: f64,
) -> (f64, f64) {
    let rest = height - radius;
    if rest <= height * 0.5 || hi <= lo {
        return (lo, hi);
    }
    if (data.0 - lo) / (hi - lo) * height < radius {
        lo = (data.0 * height - radius * hi) / rest;
    }
    if (hi - data.1) / (hi - lo) * height < radius {
        hi = (data.1 * height - radius * lo) / rest;
    }
    (lo, hi)
}

/// Range and ticks of a continuous category axis.
struct Continuous {
    domain: (f64, f64),
    ticks: Vec<(f64, String)>,
    gap: f64,
}

/// Values shown on both sides of the only one on the axis.
const ONLY_BAND: f64 = 1.5;
/// Decimals of the labels around a single number.
const ONLY_DECIMALS: usize = 2;

/// Range and ticks for the numbers or dates of the categories.
fn continuous_domain(
    cc: &ChartCtx<'_>,
    kind: ContinuousKind,
    count: usize,
    category: &AxisSettings,
) -> Continuous {
    let nums: Vec<f64> = (0..cc.data.len())
        .filter_map(|i| cc.data.category_number(i))
        .collect();
    let mut lo = nums.iter().copied().fold(f64::INFINITY, f64::min);
    let mut hi = nums.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let mut sorted = nums.clone();
    sorted.sort_by(f64::total_cmp);
    let gap = sorted
        .windows(2)
        .filter_map(|w| Some(w.get(1)? - w.first()?))
        .filter(|d| *d > 0.0)
        .fold(f64::INFINITY, f64::min);
    if !lo.is_finite() || !hi.is_finite() {
        lo = 0.0;
        hi = 1.0;
    }
    let mut only = (hi - lo <= 0.0).then_some(lo);
    let mut gap = if gap.is_finite() { gap } else { 1.0 };
    if let Some(value) = only {
        let around = (value - ONLY_BAND, value + ONLY_BAND);
        let fixed = match (category.start, category.end) {
            (Some(start), None) if start < value => Some((start, value)),
            (None, Some(end)) if end > value => Some((value, end)),
            (Some(start), Some(end)) if start < end => Some((start, end)),
            _ => None,
        };
        // Power BI ignores a single fixed end that hides the only value.
        only = only.filter(|_| fixed.is_none());
        (lo, hi) = fixed.unwrap_or(around);
        gap = (hi - lo) / (2.0 * ONLY_BAND);
    } else {
        let free = category.start.is_none() && category.end.is_none();
        if free && kind == ContinuousKind::Number {
            (lo, hi) = scale::nice_domain(lo, hi, count);
        }
        (lo, hi) = match (category.start, category.end) {
            (Some(only), None) if only >= hi => (only, only + gap / 2.0),
            (None, Some(only)) if only <= lo => (only - gap / 2.0, only),
            _ => category.apply_range((lo, hi)),
        };
    }
    let culture = cc.culture();
    let (from, to) = only.map_or((lo, hi), |v| (v, v));
    let ticks: Vec<(f64, String)> = match kind {
        ContinuousKind::Date => scale::time_ticks(from, to, count)
            .into_iter()
            .map(|t| {
                let v = Value::from_oadate(t.serial).unwrap_or(Value::Blank);
                (
                    t.serial,
                    pbi_dax::format_value(&v, Some(&t.unit.format(culture)), culture.tag),
                )
            })
            .collect(),
        ContinuousKind::Number => {
            let ticks = scale::axis_ticks(from, to, count);
            let step = match (ticks.first(), ticks.get(1)) {
                (Some(a), Some(b)) => b - a,
                _ => 1.0,
            };
            let d = super::format::decimals_for_step(step);
            let grouped = cc
                .data
                .category_metas
                .first()
                .and_then(|m| m.format_string.as_deref())
                .is_some_and(|f| NumberStyle::from_format_in(Some(f), culture).grouped);
            let whole = nums.iter().all(|v| v.fract() == 0.0);
            let d = match (whole, only) {
                (true, _) => 0,
                (false, Some(_)) => ONLY_DECIMALS,
                _ => d,
            };
            ticks
                .into_iter()
                .filter(|t| !whole || t.fract() == 0.0)
                .map(|t| (t, number_in(t, d, grouped, culture)))
                .collect()
        }
    };
    Continuous {
        domain: (lo, hi),
        ticks,
        gap,
    }
}

/// A continuous category axis at the left of horizontal bars.
pub(super) struct SideAxis {
    pub scale: LinearScale,
    pub thick: f64,
    pub ticks: Vec<(f64, String)>,
    domain: (f64, f64),
}

impl SideAxis {
    /// The y of category `i`, if it is on the axis.
    pub fn center(&self, cc: &ChartCtx<'_>, i: usize) -> Option<f64> {
        let (lo, hi) = self.domain;
        let number = cc.data.category_number(i)?;
        (lo..=hi).contains(&number).then(|| self.scale.map(number))
    }
}

/// The continuous axis of horizontal bars; `None` for categories.
pub(super) fn side_axis(
    cc: &ChartCtx<'_>,
    category: &AxisSettings,
    top: f64,
    bottom: f64,
) -> Option<SideAxis> {
    let kind = cc
        .data
        .continuous_kind()
        .filter(|_| !category.categorical)?;
    let height = bottom - top;
    let count = scale::tick_count(height, false);
    let axis = continuous_domain(cc, kind, count, category);
    let (lo, hi) = axis.domain;
    let step = height / (((hi - lo) / axis.gap).max(scale::FEWEST_BANDS) + scale::OUTER_PADDING);
    let half = scale::OUTER_PADDING / 2.0 * step;
    let ends = (bottom - half, top + half);
    let inverted = cc.props.objects().bool("categoryAxis", "invertAxis") == Some(true);
    let ends = if inverted { (ends.1, ends.0) } else { ends };
    Some(SideAxis {
        scale: LinearScale::new(axis.domain, ends),
        thick: step * (1.0 - category.inner_padding),
        ticks: axis.ticks,
        domain: axis.domain,
    })
}

/// The continuous axis under the plot. `bar_padding` is set for columns, which need room at
/// both ends.
fn continuous_axis(
    cc: &ChartCtx<'_>,
    kind: ContinuousKind,
    category: &AxisSettings,
    plot_x: f64,
    plot_w: f64,
    bar_padding: Option<f64>,
) -> XAxis {
    let count = scale::tick_count(plot_w, true);
    let combo = cc.props.visual_type().ends_with("ComboChart");
    let Continuous {
        domain: (lo, hi),
        ticks,
        gap,
    } = continuous_domain(cc, kind, count, category);
    let inverted = cc.props.objects().bool("categoryAxis", "invertAxis") == Some(true);
    let last = if inverted {
        ticks.first()
    } else {
        ticks.last()
    };
    let label_half = if category.show && ticks.len() > 1 {
        let style = if bar_padding.is_some() {
            measuring_style(&category.label_style)
        } else {
            category.label_style.clone()
        };
        last.map_or(0.0, |(_, t)| width(cc.fonts(), t, &style)) / 2.0
    } else {
        0.0
    };
    let (left, right, thick, reserve) = match bar_padding {
        Some(inner) => {
            let ends = if combo {
                1.0 - inner
            } else {
                scale::OUTER_PADDING
            };
            let step_for = |w: f64| w / (((hi - lo) / gap).max(scale::FEWEST_BANDS) + ends);
            let half = ends / 2.0;
            let reserve = (label_half - half * step_for(plot_w)).ceil().max(0.0);
            let step = step_for(plot_w - reserve);
            (
                half * step,
                half * step + reserve,
                step * (1.0 - inner),
                reserve,
            )
        }
        None => {
            let reserve = (label_half.ceil() - CONTINUOUS_MARGIN).max(0.0);
            (CONTINUOUS_MARGIN, CONTINUOUS_MARGIN + reserve, 0.0, reserve)
        }
    };
    let ends = if inverted {
        (plot_x + plot_w - right, plot_x + left)
    } else {
        (plot_x + left, plot_x + plot_w - right)
    };
    XAxis::Continuous {
        scale: LinearScale::new((lo, hi), ends),
        thick,
        kind,
        ticks,
        reserve,
    }
}

/// Room that the first label of a continuous axis needs left of the plot.
fn first_tick_room(cc: &ChartCtx<'_>, category: &AxisSettings, x: &XAxis, plot_x: f64) -> f64 {
    let XAxis::Continuous { scale, ticks, .. } = x else {
        return 0.0;
    };
    let first = if scale.map(scale.d0) > scale.map(scale.d1) {
        ticks.last()
    } else {
        ticks.first()
    };
    let style = measuring_style(&category.label_style);
    match first {
        Some((at, text)) if category.show && ticks.len() > 1 => {
            width(cc.fonts(), text, &style) / 2.0 - (scale.map(*at) - plot_x)
        }
        _ => 0.0,
    }
}

/// `true` for labels smaller than the default size.
fn small(axis: &AxisSettings) -> bool {
    axis.label_style.size_pt < SMALL_LABEL_PT
}

/// Room that the first slanted name needs left of the plot.
fn first_name_room(cc: &ChartCtx<'_>, category: &AxisSettings, x: &XAxis) -> Option<f64> {
    let XAxis::Bands {
        mode: LabelMode::Rotated(deg),
        bands,
        ..
    } = x
    else {
        return None;
    };
    let first = cc.data.categories.first().filter(|_| *deg > -90.0)?;
    let long = SLANTED_LENGTH * width(cc.fonts(), first, &category.label_style);
    let more = if small(category) { 0.0 } else { SLANTED_MORE };
    Some((long + more - bands.label_center(0)).min(MOST_NAME_ROOM))
}

/// Category bands, label mode and label row height.
fn bands(
    cc: &ChartCtx<'_>,
    category: &AxisSettings,
    spec: &Spec,
    (plot_x, plot_w): (f64, f64),
    area: Rect,
    (ends, bare): (f64, f64),
) -> (XAxis, f64, bool) {
    let fonts = cc.fonts();
    let style = &category.label_style;
    let lh = line_height(style);
    let inner = if spec.bars {
        category.inner_padding
    } else {
        1.0
    };
    let n = cc.data.len();
    let bands = Bands::with_ends(plot_w, n, category.min_category, inner, ends);
    let (count, step, scroll) = (bands.count, bands.step, bands.scroll);
    let levels = &cc.data.category_levels;
    let split = splits_levels(cc);
    let groups = if split {
        runs(levels, count)
    } else {
        Vec::new()
    };
    let visible: Vec<&String> = cc
        .data
        .categories
        .iter()
        .take(count.min(MAX_MEASURED))
        .collect();
    let wrap_at = (bands.room - WRAP_GAP).max(1.0);
    let cap = area.height * category.max_margin;
    let max_w = visible
        .iter()
        .map(|t| width(fonts, t, style))
        .fold(0.0, f64::max);
    let one_word = |t: &str| t.split_whitespace().nth(1).is_none();
    let fits = |t: &str| width(fonts, t, style) <= (bands.room - NAME_GAP).max(1.0);
    let widest = || {
        let all = cc.data.category_levels.iter().take(MAX_MEASURED);
        all.filter_map(|l| l.last())
            .map(|t| width(fonts, t, style))
            .fold(0.0, f64::max)
    };
    let most_lines = (cap / lh).floor().max(1.0) as usize;
    let wraps = || {
        let whole = |t: &&String| !one_word(t) || fits(t);
        let (sin, cos) = SLANT.to_radians().sin_cos();
        let shown = |text: &str| text.trim_end_matches(DOTS).chars().count();
        let wrapped_shows_most = |(i, name): &(usize, &&String)| {
            let across = plot_x - area.x + bands.label_center(*i) - SLANTED_START;
            let slanted = tailor(fonts, name, style, (across / cos).min(cap / sin));
            let lines = wrap_words(fonts, name, style, wrap_at, most_lines);
            let wrapped = lines.iter().map(|l| shown(l) + 1).sum::<usize>();
            wrapped > shown(&slanted)
        };
        // Power BI rounds half of the names down, so two of five are enough.
        visible.iter().all(whole)
            && visible
                .iter()
                .enumerate()
                .filter(wrapped_shows_most)
                .count()
                >= visible.len() / 2
    };
    let (mode, row) = if !category.show {
        (
            LabelMode::Horizontal,
            if scroll { bare.max(BARE_SCROLL) } else { bare },
        )
    } else if split && widest() > step {
        let outer = groups.len() as f64 * (lh + LEVEL_ROOM);
        let row = widest().min(cap) + UPRIGHT_LEVEL_ROOM + LABEL_ROOM + outer;
        (LabelMode::Rotated(-90.0), row)
    } else if split || visible.iter().all(|t| fits(t)) {
        let outer = groups.len() as f64 * (lh + LEVEL_ROOM);
        (LabelMode::Horizontal, lh + LABEL_ROOM + outer)
    } else if wraps() {
        let lines = visible
            .iter()
            .map(|t| wrap_words(fonts, t, style, wrap_at, most_lines).len())
            .max()
            .unwrap_or(1);
        (LabelMode::Wrapped(lines), lines as f64 * lh + WRAPPED_ROOM)
    } else {
        let deg: f64 = if scroll { -90.0 } else { -SLANT };
        let (s, c) = deg.abs().to_radians().sin_cos();
        let (row, room) = if scroll {
            (max_w, SCROLLED_ROOM)
        } else {
            let bold = measuring_style(style);
            let len = visible
                .iter()
                .map(|t| width(fonts, t, &bold))
                .fold(0.0, f64::max);
            let title = if category.title.is_some() {
                TITLE_NEARER
            } else {
                0.0
            };
            (
                len * s + lh * c,
                ROTATED_ROOM + ROTATED_ROOM_EM * style.size_px() - title,
            )
        };
        let row = if scroll {
            (row + room).min(cap + ROTATED_CAP)
        } else {
            row.min(cap + slanted_spare(category)) + room
        };
        (LabelMode::Rotated(deg), row)
    };
    (
        XAxis::Bands {
            first: 0,
            count,
            x0: plot_x,
            bands,
            mode,
            groups,
            total: n,
        },
        row,
        scroll,
    )
}

/// Extra length of slanted labels: more without an axis title under them.
fn slanted_spare(category: &AxisSettings) -> f64 {
    if category.title.is_some() {
        0.0
    } else {
        UNTITLED_SPARE
    }
}

/// The title of a category axis whose levels stand apart: the name of the last level.
pub(super) fn own_level_title(cc: &ChartCtx<'_>, title: Option<String>) -> Option<String> {
    let chosen = cc.props.objects().text("categoryAxis", "titleText");
    match cc.data.category_metas.last() {
        Some(last) if title.is_some() && chosen.is_none() && splits_levels(cc) => {
            Some(last.display_name.clone())
        }
        _ => title,
    }
}

/// `true` if the outer category levels get rows of their own (`concatenateLabels` off).
pub(super) fn splits_levels(cc: &ChartCtx<'_>) -> bool {
    !cc.data.category_levels.is_empty()
        && cc.props.objects().bool("categoryAxis", "concatenateLabels") == Some(false)
}

/// The dotted lines between groups of categories.
pub(super) fn level_ink() -> Stroke {
    Stroke::new(GRIDLINE_COLOR, 1.0).with_dash(vec![0.0, 5.0])
}

/// Per outer level, from the inside out: `(first, last, name)` of neighbours with the same
/// names.
pub(super) fn runs(levels: &[Vec<String>], count: usize) -> Vec<Vec<(usize, usize, String)>> {
    let depth = levels.first().map_or(0, Vec::len);
    let mut out = Vec::new();
    for level in (0..depth.saturating_sub(1)).rev() {
        let mut row: Vec<(usize, usize, String)> = Vec::new();
        for (i, labels) in levels.iter().take(count).enumerate() {
            let same =
                i > 0 && levels.get(i - 1).and_then(|p| p.get(..=level)) == labels.get(..=level);
            match row.last_mut() {
                Some(last) if same => last.1 += 1,
                _ => row.push((i, 1, labels.get(level).cloned().unwrap_or_default())),
            }
        }
        out.push(row);
    }
    out
}

/// Breaks `text` at spaces into at most `most` lines of `max` wide.
fn wrap_words(
    fonts: &FontBook,
    text: &str,
    style: &TextStyle,
    max: f64,
    most: usize,
) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        let full = lines.len() >= most;
        let joined = lines.last().map(|l| format!("{l} {word}"));
        match (joined, lines.last_mut()) {
            (Some(j), Some(last)) if full || width(fonts, &j, style) <= max + JOIN_SPARE => {
                *last = j
            }
            _ => lines.push(word.to_owned()),
        }
    }
    let room = |line: &str| match line.contains(' ') {
        true => max + JOIN_SPARE,
        false => max,
    };
    let lines = lines.iter();
    lines.map(|l| tailor(fonts, l, style, room(l))).collect()
}

impl Layout {
    /// Draws gridlines, tick labels, category labels, titles and the
    /// scrollbar (call before the marks so gridlines stay behind).
    pub fn draw_axes(&self, cc: &ChartCtx<'_>, g: &mut Group) {
        let fonts = cc.fonts();
        let plot = self.plot;
        let mut ax = Group::new().with_class("pbi-axes");
        let (end, over) = match &self.x {
            XAxis::Continuous { reserve, .. } => (plot.right() - reserve, 1.0),
            XAxis::Bands { .. } => (plot.right(), 0.0),
        };
        if let Some(stroke) = &self.y.settings.gridlines {
            for t in &self.y.ticks {
                let y = self.y.scale.map(*t) + TICK_OFFSET;
                ax.line(plot.x, y, end, y, stroke.clone());
            }
        }
        let second = self.y2.as_ref().filter(|y2| y2.settings.show);
        if let (Some(y2), Some(stroke)) = (second, &self.y.settings.gridlines) {
            for t in &y2.ticks {
                let y = y2.scale.map(*t) + TICK_OFFSET;
                ax.line(
                    plot.right() - SECOND_TICK,
                    y,
                    plot.right(),
                    y,
                    stroke.clone(),
                );
            }
        }
        if let Some(stroke) = &self.category.gridlines {
            let at: Vec<f64> = match &self.x {
                XAxis::Continuous { scale, ticks, .. } => ticks
                    .iter()
                    .map(|(v, _)| scale.map(*v) + TICK_OFFSET)
                    .collect(),
                bands @ XAxis::Bands { .. } => bands
                    .visible(cc.data.len())
                    .filter_map(|i| bands.center(cc, i))
                    .collect(),
            };
            for x in at {
                ax.line(x, plot.y - over, x, plot.bottom() + over, stroke.clone());
            }
        }
        draw_value_labels(&mut ax, &self.y, self.left - TICK_GAP, TextAnchor::End);
        if let Some(y2) = &self.y2 {
            draw_value_labels(&mut ax, y2, self.right + TICK_GAP, TextAnchor::Start);
        }
        // Value axis titles (rotated).
        let s = &self.y.settings;
        if let Some(zoom) = s.zoom {
            let ends = (plot.y, plot.bottom());
            zoom.draw_beside(&mut ax, s, self.area.x, ends, self.y.places());
        }
        if let Some(title) = &s.title {
            let text = tailor(fonts, title, &s.title_style, plot.height);
            ax.push(rotated_text(
                &text,
                &s.title_style,
                self.area.x + upright_middle(&s.title_style) + s.title_shift(),
                plot.y + plot.height / 2.0,
                -90.0,
            ));
        }
        if let Some(y2) = &self.y2 {
            let s = &y2.settings;
            if let Some(title) = &s.title {
                let text = tailor(fonts, title, &s.title_style, plot.height);
                ax.push(rotated_text(
                    &text,
                    &s.title_style,
                    self.area.right() - line_height(&s.title_style)
                        + upright_middle(&s.title_style),
                    plot.y + plot.height / 2.0,
                    -90.0,
                ));
            }
        }
        self.draw_category_labels(cc, &mut ax);
        let c = &self.category;
        if let Some(title) = &c.title {
            let lh = line_height(&c.title_style);
            let wide = plot.width + self.beside;
            let text = tailor(fonts, title, &c.title_style, wide);
            ax.text(
                plot.x + wide / 2.0,
                baseline_centered(
                    &c.title_style,
                    self.area.bottom() - if self.scroll { SCROLLBAR_SIZE } else { 0.0 } - lh / 2.0,
                ),
                text,
                c.title_style.clone(),
                TextAnchor::Middle,
            );
        }
        if self.scroll
            && let XAxis::Bands { count, total, .. } = &self.x
        {
            let y = self.area.bottom() - SCROLLBAR_SIZE;
            let track = Rect::new(plot.x, y, plot.width, SCROLLBAR_SIZE);
            scrollbar(&mut ax, track, shown_share(*count, *total), 0.0, false);
        }
        g.push(ax);
    }

    /// Draws the outer category levels under the labels.
    fn draw_levels(
        &self,
        cc: &ChartCtx<'_>,
        ax: &mut Group,
        x0: f64,
        bands: &Bands,
        groups: &[Vec<(usize, usize, String)>],
    ) {
        let style = &self.category.label_style;
        let lh = line_height(style);
        let bottom = self.plot.bottom();
        let upright = matches!(
            &self.x,
            XAxis::Bands {
                mode: LabelMode::Rotated(_),
                ..
            }
        );
        let extra = if upright && !groups.is_empty() {
            self.label_row - LABEL_ROOM - groups.len() as f64 * (lh + LEVEL_ROOM) - lh
        } else {
            0.0
        };
        let border = if upright { UPRIGHT_BORDER } else { 0.0 };
        let first = bottom + UNDER_AXIS + style.size_px();
        let ink = level_ink();
        let border_at = |i: usize| bands.outer_border(i, self.plot.width);
        for (level, row) in groups.iter().enumerate() {
            let down = extra + (lh + 1.0) + level as f64 * (lh + LEVEL_ROOM);
            if level + 1 < groups.len()
                && let (Some(first), Some(last)) = (row.first(), row.last())
            {
                let y = bottom + down + lh + LEVEL_ROOM;
                let right = border_at(last.0 + last.1);
                ax.line(x0 + border_at(first.0), y, x0 + right, y, ink.clone());
            }
            for (start, len, label) in row {
                let (a, b) = (border_at(*start), border_at(start + len));
                for x in [a, b] {
                    ax.line(
                        x0 + x,
                        bottom + 1.0,
                        x0 + x,
                        bottom + down + lh + LEVEL_ROOM + 1.0 + border,
                        ink.clone(),
                    );
                }
                let mid = (bands.label_center(*start) + bands.label_center(start + len - 1)) / 2.0;
                ax.text(
                    x0 + mid,
                    first + down,
                    tailor(cc.fonts(), label, style, b - a - GROUP_MARGIN),
                    style.clone(),
                    TextAnchor::Middle,
                );
            }
        }
    }

    fn draw_category_labels(&self, cc: &ChartCtx<'_>, ax: &mut Group) {
        let c = &self.category;
        if !c.show {
            return;
        }
        let fonts = cc.fonts();
        let style = &c.label_style;
        let lh = line_height(style);
        let bottom = self.under;
        let baseline = bottom + UNDER_AXIS + style.size_px();
        match &self.x {
            XAxis::Continuous { scale, ticks, .. } => {
                let mut last_right = f64::NEG_INFINITY;
                let mut places: Vec<(f64, &String)> = ticks
                    .iter()
                    .map(|(v, text)| (scale.map(*v), text))
                    .collect();
                places.sort_by(|a, b| a.0.total_cmp(&b.0));
                for (x, text) in places {
                    let w = width(fonts, text, style);
                    if x - w / 2.0 < last_right {
                        continue;
                    }
                    last_right = x + w / 2.0;
                    ax.text(
                        x + TICK_OFFSET,
                        baseline,
                        text.clone(),
                        style.clone(),
                        TextAnchor::Middle,
                    );
                }
            }
            XAxis::Bands {
                first,
                count,
                bands,
                mode,
                x0,
                groups,
                ..
            } => {
                self.draw_levels(cc, ax, *x0, bands, groups);
                let step = bands.step;
                let avail = step.max(1.0);
                let skip = match mode {
                    // Thin out labels that would overlap when slanted.
                    LabelMode::Rotated(_) => (lh * 0.9 / step).ceil().max(1.0) as usize,
                    _ => 1,
                };
                for i in (*first..(first + count).min(cc.data.len())).step_by(skip) {
                    let leaf = cc.data.category_levels.get(i).and_then(|l| l.last());
                    let label = match leaf {
                        Some(leaf) if !groups.is_empty() => Some(leaf),
                        _ => cc.data.categories.get(i),
                    };
                    let Some(text) = label else {
                        continue;
                    };
                    let x = x0 + bands.label_center(i - first);
                    match mode {
                        LabelMode::Horizontal => {
                            let t = tailor(fonts, text, style, avail);
                            ax.text(x, baseline, t, style.clone(), TextAnchor::Middle);
                        }
                        LabelMode::Wrapped(lines) => {
                            let wide = bands.room - WRAP_GAP;
                            let rows = wrap_words(fonts, text, style, wide, *lines);
                            for (k, t) in rows.into_iter().enumerate() {
                                let y = bottom + WRAPPED_TOP + (k as f64 + 0.5) * lh;
                                ax.text(
                                    x,
                                    baseline_centered(style, y),
                                    t,
                                    style.clone(),
                                    TextAnchor::Middle,
                                );
                            }
                        }
                        LabelMode::Rotated(deg) => {
                            let (s, slope) = deg.abs().to_radians().sin_cos();
                            let room = cc.panel.map_or(self.area.height, |p| p.height);
                            let spare = if *deg <= -90.0 { 0.0 } else { slanted_spare(c) };
                            let shorter = if *deg <= -90.0 || small(c) || c.title.is_some() {
                                0.0
                            } else {
                                SLANTED_LESS
                            };
                            let most =
                                room * c.max_margin + spare + SLANTED_SPARE - lh * slope - shorter;
                            let max_len = most.max(lh) / s.max(0.1);
                            if *deg <= -90.0 {
                                let t = tailor(fonts, text, style, max_len);
                                ax.push(slanted_text(&t, style, x - 0.15, bottom + 6.5, *deg));
                                continue;
                            }
                            let px = style.size_px();
                            let back = SLANTED_BACK_EM * px
                                + if c.own_margin {
                                    0.0
                                } else {
                                    SLANTED_MORE_EM * px
                                };
                            let (along, down) = (-back, SLANTED_DOWN_EM * px);
                            let (sin, cos) = deg.to_radians().sin_cos();
                            let (tx, ty) = (
                                x + along * cos - down * sin,
                                bottom + along * sin + down * cos,
                            );
                            let to_edge = match cc.panel {
                                Some(_) => max_len,
                                None => (tx - self.area.x - SLANTED_LEFT) / slope,
                            };
                            let t = tailor(fonts, text, style, max_len.min(to_edge));
                            let mut line =
                                Group::new().with_transform(Transform::rotate_about(*deg, tx, ty));
                            line.push(
                                TextNode::new(tx, ty, t, style.clone()).anchor(TextAnchor::End),
                            );
                            ax.push(line);
                        }
                    }
                }
            }
        }
    }
}

/// Draws the labels of a value axis at `x`.
pub(super) fn draw_value_labels(ax: &mut Group, axis: &ValueAxis, x: f64, anchor: TextAnchor) {
    if !axis.settings.show {
        return;
    }
    let style = &axis.settings.label_style;
    for (t, label) in axis.ticks.iter().zip(&axis.labels) {
        let y = axis.scale.map(*t) + TICK_OFFSET;
        ax.text(
            x,
            axis_baseline(style, y),
            label.clone(),
            style.clone(),
            anchor,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{overlap, scale};

    #[test]
    fn two_axes_merge_by_the_ranges_they_show() {
        let nice = |hi| scale::nice_domain(0.0, hi, 5);

        assert!(overlap(nice(1000.0), nice(92.0)));
        assert!(!overlap(nice(1000.0), nice(40.0)));
    }
}
