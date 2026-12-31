//! Range and relative date slicers.
//!
//! - A range (`data.mode` `Between`, `Before`, `After`, `Single`) has a value
//!   box per bound and a slider below them. The bound that "Before" or
//!   "After" leaves open is greyed out. A visual too low for the boxes shows
//!   a filter icon.
//! - `Relative` and `RelativeTime` have three controls: Last / Next / This,
//!   a number and a period.
//! - `RelativeDatePicker` shows a button (`calendarButton`), the days the
//!   selection keeps (`dateRangeText`), the period in words (`relativeText`)
//!   and the slider. The button is a [`HitId::button`] that opens a popup
//!   with the three relative controls and the first and last date.

use pbi_engine::Value;
use pbi_model::{ComparisonKind, Condition, DataType, FieldExpr};

use crate::dataview::{CellValue, DataView};
use crate::query::coerce_literal;
use crate::query::relative::{self, RelativeAnchor, RelativeDateSpec, RelativePeriod, TimeUnit};
use crate::scene::{Color, Group, HitId, Paint, PathNode, Rect, RectNode, Stroke, TextAnchor};
use crate::text::{FontBook, TextStyle};
use crate::theme::PropLookup;

use super::super::VisualCtx;
use super::super::common::{text_width as width_of, wrap};
use super::super::table::grid::{ellipsize, line_metrics, text_line};
use super::icons::{
    CHEVRON_HALF_W, INFO_SIZE, calendar_icon, chevron, circle, filter_icon, info_icon, period_icon,
    relative_icon,
};
use super::{
    BOX_BORDER, BOX_TEXT_DOWN, BOX_TEXT_INSET, BOX_TOP, CHEVRON_RIGHT, CONTROL_INSET, INSET,
    PLACEHOLDER_COLOR, RangeLayout, RelativeLayout, Slicer, TILE_GAP,
};

/// The days of a picker without a selection.
const NO_FILTERS: &str = "No filters applied";
/// Size of the calendar in a picker's button.
const PICKER_ICON: f64 = 20.0;
const PICKER_BORDER: Color = Color::rgb(0xB3, 0xB0, 0xAD);
/// Space kept free right of a picker's texts.
const PICKER_MARGIN: f64 = 4.0;
/// Gap between a picker's days and the info icon.
const INFO_GAP: f64 = 7.3;
/// Padding and least width of a picker's popup.
const PANEL_PADDING: f64 = 8.0;
const PANEL_MIN_WIDTH: f64 = 240.0;
/// Space left and right of the slider.
const SLIDER_LEFT: f64 = 21.0;
const SLIDER_RIGHT: f64 = 16.0;
const SLIDER_BELOW_BOXES: f64 = 18.5;
const SLIDER_BELOW_TEXT: f64 = 23.0;
const SLIDER_WEIGHT: f64 = 3.0;
/// The lowest value from the track's left end.
const SLIDER_START: f64 = 2.5;
const TRACK_COLOR: Color = Color::rgb(0xF3, 0xF2, 0xF1);
/// Range slider handle radius, to the middle of its line.
const HANDLE_RADIUS: f64 = 12.0;
/// Value boxes of a range: the least size and what they add to their text.
const INPUT_MIN_WIDTH: f64 = 93.53;
const INPUT_MIN_HEIGHT: f64 = 26.0;
const INPUT_EXTRA_WIDTH: f64 = 38.0;
const INPUT_GAP: f64 = 6.0;
const INPUT_TEXT_INSET: f64 = 9.0;
/// Width of the grey end of a box that cannot be filled in.
const LOCKED_WIDTH: f64 = 25.0;

/// The setting a relative slicer shows.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct RelativeView {
    anchor: RelativeAnchor,
    duration: Option<u32>,
    period: RelativePeriod,
    include_today: bool,
    time: bool,
    /// A relative condition is applied.
    active: bool,
    /// The periods the setting is moved by.
    moved: Option<(i64, TimeUnit)>,
    /// Counts from the last (`true`) or first date in the data, not from now.
    from_last: Option<bool>,
    /// A relative date picker.
    picker: bool,
}

/// Formatting of the range and relative controls.
#[derive(Debug, Clone)]
pub(super) struct DateStyles {
    /// The boxes of a range (`date`).
    input: TextStyle,
    /// The days of a picker (`dateRangeText`).
    period: TextStyle,
    /// The period of a picker in words (`relativeText`).
    words: TextStyle,
    show_words: bool,
    /// Color of the slider; `None` when it is off.
    slider: Option<Color>,
    button: PickerButton,
}

/// The button of a picker (`calendarButton`).
#[derive(Debug, Clone, Copy)]
struct PickerButton {
    icon: f64,
    color: Color,
    boxed: bool,
}

/// A range slicer's bounds, texts and handle positions.
#[derive(Debug, Clone)]
pub(super) struct RangeSpec {
    low_text: String,
    high_text: String,
    /// Handle positions in `[0, 1]`.
    low: f64,
    high: f64,
    show_low: bool,
    show_high: bool,
    min: Option<f64>,
    max: Option<f64>,
    low_value: Option<f64>,
    high_value: Option<f64>,
    is_date: bool,
    integer: bool,
    single: bool,
    step: Option<f64>,
}

/// Rectangles of a range slicer; no boxes when they do not fit.
#[derive(Debug, Clone, Copy, Default)]
struct RangePlaces {
    low: Option<Rect>,
    high: Option<Rect>,
    track: Option<Rect>,
}

/// Rectangles of the relative controls.
#[derive(Debug, Clone, Copy)]
struct RelativeBoxes {
    anchor: Rect,
    /// Not for "This".
    duration: Option<Rect>,
    period: Rect,
}

/// Rectangles of a picker's popup.
#[derive(Debug, Clone, Copy)]
pub(super) struct PickerPanel {
    pub(super) whole: Rect,
    relative: RelativeBoxes,
    /// The first and the last date.
    dates: Option<(Rect, Rect)>,
}

impl DateStyles {
    /// `secondary`: the theme's secondary text color.
    pub(super) fn read(o: &PropLookup<'_>, secondary: Color) -> Self {
        let mut input = o.text_style("date", "smallLabel");
        let mut period = o.text_style("dateRangeText", "largeLabel");
        if let Some(color) = o.color("dateRangeText", "color") {
            input.color = color;
            period.color = color;
        }
        let mut words = o.text_style("relativeText", "largeLabel");
        if o.color("relativeText", "color").is_none() {
            words.color = secondary;
        }
        Self {
            input,
            period,
            words,
            show_words: o.bool("relativeText", "show").unwrap_or(true),
            slider: o
                .bool("slider", "show")
                .unwrap_or(true)
                .then(|| o.color("slider", "color").unwrap_or(secondary)),
            button: PickerButton {
                icon: o
                    .state_number("calendarButton", "iconSize", "default")
                    .filter(|size| size.is_finite())
                    .map_or(PICKER_ICON, |size| size.clamp(1.0, 100.0)),
                color: o
                    .state_color("calendarButton", "iconColor", "default")
                    .unwrap_or(secondary),
                boxed: o.state_bool("calendarButton", "strokeShow", "default") != Some(false),
            },
        }
    }
}

impl RelativeView {
    /// The setting of `condition`, else the saved one (`data.relative…`), for
    /// `data.mode` `mode` in lower case.
    pub(super) fn read(o: &PropLookup<'_>, mode: &str, condition: Option<&Condition>) -> Self {
        let time = mode == "relativetime";
        let (spec, moved) = condition
            .map(relative::from_now)
            .as_ref()
            .and_then(RelativeDateSpec::from_moved_condition)
            .map_or((None, None), |(spec, moved)| (Some(spec), moved));
        let saved_period = o
            .text(
                "data",
                if time {
                    "relativeTimePeriod"
                } else {
                    "relativePeriod"
                },
            )
            .as_deref()
            .and_then(RelativePeriod::parse);
        let saved_anchor = o.text("data", "relativeRange");
        Self {
            anchor: spec
                .map(|s| s.anchor)
                .or_else(|| RelativeAnchor::parse(saved_anchor.as_deref()?))
                .unwrap_or_default(),
            duration: spec.map(|s| s.duration).or_else(|| {
                o.number("data", "relativeDuration")
                    .filter(|n| n.is_finite() && *n >= 1.0)
                    .map(|n| n.min(1_000_000.0) as u32)
            }),
            period: spec.map(|s| s.period).or(saved_period).unwrap_or(if time {
                RelativePeriod::Hours
            } else {
                RelativePeriod::Days
            }),
            include_today: spec
                .map(|s| s.include_today)
                .or_else(|| o.bool("dateRange", "includeToday"))
                .unwrap_or(true),
            time,
            active: condition.is_some_and(relative::is_relative),
            moved,
            from_last: condition
                .and_then(relative::data_anchor)
                .map(|(_, last)| last),
            picker: mode == "relativedatepicker" && (spec.is_some() || saved_anchor.is_none()),
        }
    }

    /// Whether it is a relative date picker: a button with the chosen days in
    /// words, whose controls are in a popup.
    pub(super) fn is_picker(&self) -> bool {
        self.picker
    }

    /// "In the last 3 months", "This year", "In the last 2 weeks from the
    /// last date, shifted by -1 week".
    fn words(&self) -> String {
        let count = |n: i64, unit: TimeUnit| {
            let name = unit_name(unit);
            match n.abs() {
                1 => name.to_owned(),
                _ => format!("{name}s"),
            }
        };
        let unit = self.period.unit().0;
        let n = self.duration.unwrap_or(1);
        let period = match n {
            1 => unit_name(unit).to_owned(),
            _ => format!("{n} {}", count(i64::from(n), unit)),
        };
        let mut words = match self.anchor {
            RelativeAnchor::This => format!("This {}", unit_name(unit)),
            RelativeAnchor::Last => format!("In the last {period}"),
            RelativeAnchor::Next => format!("In the next {period}"),
        };
        if let Some(last) = self.from_last {
            let end = if last { "last" } else { "first" };
            words.push_str(&format!(" from the {end} date"));
        }
        if let Some((by, unit)) = self.moved {
            words.push_str(&format!(", shifted by {by} {}", count(by, unit)));
        }
        words
    }
}

/// `month` for months.
fn unit_name(unit: TimeUnit) -> &'static str {
    match unit {
        TimeUnit::Second => "second",
        TimeUnit::Minute => "minute",
        TimeUnit::Hour => "hour",
        TimeUnit::Day => "day",
        TimeUnit::Week => "week",
        TimeUnit::Month => "month",
        TimeUnit::Year => "year",
        TimeUnit::Decade => "decade",
    }
}

impl Slicer {
    /// The value boxes and the slider of a range slicer.
    fn range_places(&self, ctx: &VisualCtx<'_>, r: &RangeSpec, control_top: f64) -> RangePlaces {
        let c = self.content;
        let input = &self.dates.input;
        let top = control_top + BOX_TOP;
        let full = (input.size_px() * 1.2154 + 13.33).max(INPUT_MIN_HEIGHT);
        let height = full.min(c.bottom() - top);
        if height < line_metrics(input).0 + 2.0 {
            return RangePlaces::default();
        }
        // Both boxes are as wide as the longest text needs in Segoe UI, also
        // when they have another font.
        let plain = TextStyle::new("Segoe UI", input.size_pt, input.color);
        let natural =
            |text: &str, style: &TextStyle| ctx.fonts.text_width(text, style) + INPUT_EXTRA_WIDTH;
        let least = [&r.low_text, &r.high_text]
            .iter()
            .map(|text| natural(text, &plain))
            .fold(INPUT_MIN_WIDTH, f64::max);
        let width = |text: &str| natural(text, input).max(least).min(c.width);
        let x = c.x + CONTROL_INSET;
        let low = Rect::new(x, top, width(&r.low_text), height);
        let high = Rect::new(low.right() + INPUT_GAP, top, width(&r.high_text), height);
        RangePlaces {
            low: Some(low),
            high: (!r.single).then_some(high),
            track: self.track(top + full + SLIDER_BELOW_BOXES),
        }
    }

    /// The slider at `y`, when the slicer shows one and there is room.
    fn track(&self, y: f64) -> Option<Rect> {
        let c = self.content;
        let width = c.width - SLIDER_LEFT - SLIDER_RIGHT;
        (self.dates.slider.is_some() && width > 0.0)
            .then(|| Rect::new(c.x + SLIDER_LEFT, y, width, SLIDER_WEIGHT))
    }

    /// Rectangles and bounds of the range controls the reader can use now: a
    /// picker's boxes only while its popup is `open`.
    pub(super) fn range_layout(
        &self,
        ctx: &VisualCtx<'_>,
        control_top: f64,
        open: bool,
    ) -> Option<RangeLayout> {
        let r = self.range.as_ref()?;
        let places = if self.is_picker() {
            let panel = open.then(|| self.picker_panel(control_top));
            let boxes = panel.and_then(|panel| panel.dates);
            RangePlaces {
                low: boxes.map(|b| b.0),
                high: boxes.map(|b| b.1),
                track: self.track(self.picker_boxes(control_top).1.bottom() + SLIDER_BELOW_TEXT),
            }
        } else {
            self.range_places(ctx, r, control_top)
        };
        Some(RangeLayout {
            low_box: places.low.filter(|_| r.show_low),
            high_box: places.high.filter(|_| r.show_high),
            track: places.track.map(|track| {
                let start = track.x + SLIDER_START;
                Rect::new(start, track.y, track.right() - start, track.height)
            }),
            min: r.min,
            max: r.max,
            low: r.low_value,
            high: r.high_value,
            low_text: r.low_text.clone(),
            high_text: r.high_text.clone(),
            is_date: r.is_date,
            integer: r.integer,
            single: r.single,
            step: r.step,
        })
    }

    /// Rectangles and setting of the relative controls (a picker's only while
    /// its popup is `open`).
    pub(super) fn relative_layout(&self, control_top: f64, open: bool) -> Option<RelativeLayout> {
        let rv = self.relative.filter(|rv| !rv.picker || open)?;
        let boxes = if rv.picker {
            self.picker_panel(control_top).relative
        } else {
            self.relative_boxes(&rv, control_top)
        };
        Some(RelativeLayout {
            anchor_box: boxes.anchor,
            duration_box: boxes.duration,
            period_box: boxes.period,
            anchor: rv.anchor,
            duration: rv.duration,
            period: rv.period,
            include_today: rv.include_today,
            time: rv.time,
            active: rv.active,
        })
    }

    /// See [`RelativeView::is_picker`].
    pub(super) fn is_picker(&self) -> bool {
        self.relative.is_some_and(|rv| rv.picker)
    }

    /// The button of a relative date picker (toggles the popup).
    pub(super) fn picker_button(&self, control_top: f64) -> Rect {
        self.picker_boxes(control_top).0
    }

    pub(super) fn draw_range(&self, ctx: &VisualCtx<'_>, g: &mut Group, control_top: f64) {
        let Some(r) = &self.range else {
            return;
        };
        let places = self.range_places(ctx, r, control_top);
        let Some(low) = places.low else {
            let (cx, _) = self.content.center();
            g.push(filter_icon(cx, (control_top + self.content.bottom()) / 2.0));
            return;
        };
        self.range_box(g, r, low, (&r.low_text, r.show_low));
        if let Some(high) = places.high {
            self.range_box(g, r, high, (&r.high_text, r.show_high));
        }
        if let Some(track) = places.track {
            self.draw_slider(g, r, track);
        }
    }

    /// The box `b` with a bound; one that is not `open` is greyed out (the
    /// upper bound in "After" mode, the lower one in "Before" mode).
    fn range_box(&self, g: &mut Group, r: &RangeSpec, b: Rect, (text, open): (&str, bool)) {
        g.push(
            RectNode::new(b.inset_uniform(0.5))
                .fill(Paint::new(Color::WHITE, 0.0))
                .stroke(Stroke::new(BOX_BORDER, 1.0)),
        );
        let mut style = self.dates.input.clone();
        if !open {
            style.color = PLACEHOLDER_COLOR;
            let side = b.width.min(LOCKED_WIDTH);
            g.push(
                RectNode::new(Rect::new(b.right() - side, b.y, side, b.height))
                    .fill(Paint::solid(TRACK_COLOR)),
            );
        }
        if !text.is_empty() {
            let (line, ascent) = line_metrics(&style);
            g.push(text_line(
                b.x + INPUT_TEXT_INSET,
                b.y + (b.height - line) / 2.0 + ascent,
                text.to_owned(),
                &style,
                TextAnchor::Start,
            ));
        }
        if r.is_date {
            g.push(calendar_icon(b.right() - 11.2, b.y + 12.0, style.color));
        }
    }

    /// The slider with a handle per open bound; a single value slider fills
    /// the track up to its handle.
    fn draw_slider(&self, g: &mut Group, r: &RangeSpec, track: Rect) {
        let color = self.dates.slider.unwrap_or(self.items_style.color);
        g.push(RectNode::new(track).fill(Paint::solid(TRACK_COLOR)));
        let start = track.x + SLIDER_START;
        let at = |part: f64| start + (track.right() - start) * part;
        let (low, high) = (at(r.low), at(r.high));
        let (from, to) = if r.single {
            (track.x, low)
        } else {
            (low, high)
        };
        g.push(
            RectNode::new(Rect::new(from, track.y, (to - from).max(0.0), track.height))
                .fill(Paint::solid(color)),
        );
        for (shown, x) in [(r.show_low, low), (r.show_high, high)] {
            if shown {
                g.push(
                    PathNode::new(circle(x, track.y + track.height / 2.0, HANDLE_RADIUS))
                        .fill(Paint::solid(Color::WHITE))
                        .stroke(Stroke::new(color, 2.0)),
                );
            }
        }
    }

    /// The anchor, number and period boxes of a relative slicer.
    fn relative_boxes(&self, rv: &RelativeView, control_top: f64) -> RelativeBoxes {
        let c = self.content;
        let width = (c.width - 2.0 * INSET).max(0.0);
        self.relative_row(rv, c.x + INSET, control_top + BOX_TOP, width)
    }

    /// The three boxes next to each other in `width`.
    fn relative_row(&self, rv: &RelativeView, x: f64, y: f64, width: f64) -> RelativeBoxes {
        let h = self.box_height();
        if rv.anchor == RelativeAnchor::This {
            let w = ((width - TILE_GAP) / 2.0).max(0.0);
            return RelativeBoxes {
                anchor: Rect::new(x, y, w, h),
                duration: None,
                period: Rect::new(x + w + TILE_GAP, y, w, h),
            };
        }
        let avail = (width - 2.0 * TILE_GAP).max(0.0);
        let (aw, dw) = (avail * 0.3, avail * 0.25);
        RelativeBoxes {
            anchor: Rect::new(x, y, aw, h),
            duration: Some(Rect::new(x + aw + TILE_GAP, y, dw, h)),
            period: Rect::new(x + aw + dw + 2.0 * TILE_GAP, y, avail - aw - dw, h),
        }
    }

    pub(super) fn draw_relative(&self, ctx: &VisualCtx<'_>, g: &mut Group, control_top: f64) {
        let Some(rv) = self.relative else {
            return;
        };
        if rv.picker {
            self.draw_picker(ctx, g, control_top);
        } else {
            self.relative_controls(ctx, g, &rv, &self.relative_boxes(&rv, control_top));
        }
    }

    fn relative_controls(
        &self,
        ctx: &VisualCtx<'_>,
        g: &mut Group,
        rv: &RelativeView,
        boxes: &RelativeBoxes,
    ) {
        self.value_box(ctx, g, boxes.anchor, rv.anchor.label(), true);
        if let Some(b) = boxes.duration {
            let text = rv.duration.map(|d| d.to_string()).unwrap_or_default();
            self.value_box(ctx, g, b, &text, false);
        }
        self.value_box(ctx, g, boxes.period, rv.period.label(), true);
    }

    /// The popup below a picker's button: the relative controls, and the
    /// first and last date when there are dates.
    pub(super) fn picker_panel(&self, control_top: f64) -> PickerPanel {
        let button = self.picker_button(control_top);
        let row = self.box_height();
        let rv = self.relative.unwrap_or_default();
        let width = (self.content.width - 2.0 * CONTROL_INSET).max(PANEL_MIN_WIDTH);
        let has_dates = self.range.as_ref().is_some_and(|r| r.min.is_some());
        let rows = if has_dates { 2.0 } else { 1.0 };
        let whole = Rect::new(
            button.x,
            button.bottom() + 2.0,
            width,
            rows * (row + PANEL_PADDING) + PANEL_PADDING,
        );
        let inner = whole.inset_uniform(PANEL_PADDING);
        let half = (inner.width - TILE_GAP) / 2.0;
        let y = inner.bottom() - row;
        PickerPanel {
            whole,
            relative: self.relative_row(&rv, inner.x, inner.y, inner.width),
            dates: has_dates.then(|| {
                (
                    Rect::new(inner.x, y, half, row),
                    Rect::new(inner.right() - half, y, half, row),
                )
            }),
        }
    }

    /// Draws the controls of a picker's popup.
    pub(super) fn draw_panel(&self, ctx: &VisualCtx<'_>, g: &mut Group, panel: &PickerPanel) {
        let Some(rv) = self.relative else {
            return;
        };
        self.relative_controls(ctx, g, &rv, &panel.relative);
        if let (Some(r), Some((low, high))) = (&self.range, panel.dates) {
            self.value_box(ctx, g, low, &r.low_text, false);
            self.value_box(ctx, g, high, &r.high_text, false);
        }
    }

    /// The days of a picker in words: "In the last 3 months", or the days
    /// again after "Selected:" for a fixed period.
    fn picker_words(&self) -> Option<String> {
        let relative = self.relative.as_ref()?;
        if !self.dates.show_words || self.period.is_empty() {
            return None;
        }
        Some(if relative.active {
            relative.words()
        } else {
            format!("Selected: {}", self.period_days())
        })
    }

    /// The first and the last chosen day, or that there is no selection.
    fn period_days(&self) -> String {
        if self.period.is_empty() {
            return NO_FILTERS.to_owned();
        }
        let days: Vec<String> = self
            .period
            .iter()
            .map(|day| {
                if day.formatted.is_empty() {
                    pbi_dax::format_value(&day.raw, Some("Long Date"), self.culture)
                } else {
                    day.formatted.clone()
                }
            })
            .collect();
        days.join(" – ")
    }

    /// An info icon follows the days of a relative period.
    fn has_info(&self) -> bool {
        !self.period.is_empty()
            && self
                .relative
                .is_some_and(|rv| rv.active && rv.from_last.is_none())
    }

    /// A value box with its text and, for a list, a chevron.
    fn value_box(&self, ctx: &VisualCtx<'_>, g: &mut Group, b: Rect, text: &str, list: bool) {
        let (lh, ascent) = line_metrics(&self.items_style);
        g.push(
            RectNode::new(b.inset_uniform(0.5))
                .fill(Paint::solid(self.items_bg.unwrap_or(Color::WHITE)))
                .stroke(Stroke::new(BOX_BORDER, 1.0)),
        );
        let chevron_w = if list {
            CHEVRON_RIGHT + CHEVRON_HALF_W
        } else {
            0.0
        };
        let shown = ellipsize(
            ctx.fonts,
            text,
            &self.items_style,
            (b.width - 2.0 * BOX_TEXT_INSET - chevron_w).max(0.0),
        );
        if !shown.is_empty() {
            g.push(text_line(
                b.x + BOX_TEXT_INSET,
                b.y + (b.height - lh) / 2.0 + ascent + BOX_TEXT_DOWN,
                shown,
                &self.items_style,
                TextAnchor::Start,
            ));
        }
        if list && b.width > 2.0 * CHEVRON_RIGHT {
            g.push(chevron(
                b.right() - CHEVRON_RIGHT,
                b.y + b.height / 2.0,
                false,
                self.items_style.color,
            ));
        }
    }

    /// The button of a picker and the room for its texts.
    fn picker_boxes(&self, control_top: f64) -> (Rect, Rect) {
        let c = self.content;
        let look = self.dates.button;
        let size = look.icon + if look.boxed { 4.0 } else { 2.0 };
        let button = Rect::new(c.x + CONTROL_INSET, control_top + 6.0, size, size);
        let x = button.right() + 8.0;
        let line = line_metrics(&self.dates.period).0;
        let width = (c.right() - x - PICKER_MARGIN).max(0.0);
        let count = |text: &str, style: &TextStyle| {
            wrap(FontBook::shared(), text, style, width, None)
                .len()
                .max(1)
        };
        let mut lines = count(&self.period_days(), &self.dates.period);
        if lines == 1 && self.info_wraps(width) {
            lines = 2;
        }
        let mut height = lines as f64 * line;
        if let Some(words) = self.picker_words() {
            let below = line_metrics(&self.dates.words).0;
            height += 2.0 + count(&words, &self.dates.words) as f64 * below;
        }
        let top = control_top + 4.0;
        let texts = Rect::new(x, top, width, height.max(button.bottom() - top));
        (button, texts)
    }

    /// Whether the info icon goes to a line of its own in a width of `room`.
    fn info_wraps(&self, room: f64) -> bool {
        let text = width_of(FontBook::shared(), &self.period_days(), &self.dates.period);
        self.has_info() && text < room && text + 2.0 * INFO_GAP + INFO_SIZE > room
    }

    /// The button, the days, the period in words and the slider of a picker.
    fn draw_picker(&self, ctx: &VisualCtx<'_>, g: &mut Group, control_top: f64) {
        let (button, texts) = self.picker_boxes(control_top);
        let active = self.relative.is_some_and(|rv| rv.active);
        let look = self.dates.button;
        let mut control = Group::new()
            .with_id(HitId::button(&self.visual))
            .with_class("pbi-slicer-dropdown");
        control.push(RectNode::new(button).fill(Paint::new(Color::WHITE, 0.0)));
        if look.boxed {
            control.push(
                RectNode::new(button.inset_uniform(0.5))
                    .radius(if active { 1.5 } else { 3.0 })
                    .fill(Paint::solid(Color::WHITE))
                    .stroke(Stroke::new(PICKER_BORDER, 1.0)),
            );
        }
        if active {
            control.push(relative_icon(button.x, button.y));
        } else {
            let (x, y) = button.center();
            control.push(period_icon(x, y, look.icon / PICKER_ICON, look.color));
        }
        g.push(control);
        let days = self.period_days();
        let words = self.picker_words();
        let mut y = texts.y;
        let mut first = true;
        for (text, style) in [
            (Some(days.clone()), &self.dates.period),
            (words, &self.dates.words),
        ] {
            let Some(text) = text else {
                continue;
            };
            let (lh, ascent) = line_metrics(style);
            let lines = wrap(ctx.fonts, &text, style, texts.width, None);
            let count = lines.len().max(1);
            for (row, line) in lines.into_iter().enumerate() {
                let baseline = y + row as f64 * lh + ascent;
                let shown = ellipsize(ctx.fonts, &line, style, texts.width);
                g.push(text_line(
                    texts.x,
                    baseline,
                    shown,
                    style,
                    TextAnchor::Start,
                ));
            }
            y += count as f64 * lh + 2.0;
            if first && count == 1 && self.info_wraps(texts.width) {
                y += lh;
            }
            first = false;
        }
        if self.has_info() {
            let style = &self.dates.period;
            let line = line_metrics(style).0;
            let (x, y) = if self.info_wraps(texts.width) {
                (texts.x, texts.y + line)
            } else {
                (texts.x + width_of(ctx.fonts, &days, style), texts.y)
            };
            if x + INFO_GAP + INFO_SIZE <= self.content.right() {
                info_icon(
                    g,
                    x + INFO_GAP + INFO_SIZE / 2.0,
                    y + line / 2.0 + 1.0,
                    style.color,
                );
            }
        }
        if let (Some(range), Some(track)) =
            (&self.range, self.track(texts.bottom() + SLIDER_BELOW_TEXT))
        {
            self.draw_slider(g, range, track);
        }
    }
}

/// Range bounds and handle positions for `data.mode` `mode` in lower case;
/// `period`: the first and last day of the selection, when they are known.
pub(super) fn range_spec(
    ctx: &VisualCtx<'_>,
    dv: Option<&DataView>,
    mode: &str,
    data_type: Option<&DataType>,
    period: &[CellValue],
) -> RangeSpec {
    let cells: Vec<&CellValue> = dv
        .and_then(|d| d.categorical.as_ref())
        .and_then(|c| c.categories.first())
        .map(|col| col.values.iter().filter(|v| !v.is_blank()).collect())
        .unwrap_or_default();
    let numeric: Vec<(f64, &CellValue)> = cells
        .iter()
        .filter_map(|c| c.raw.as_f64().map(|n| (n, *c)))
        .collect();
    let min = numeric
        .iter()
        .map(|(n, _)| *n)
        .fold(f64::INFINITY, f64::min);
    let max = numeric
        .iter()
        .map(|(n, _)| *n)
        .fold(f64::NEG_INFINITY, f64::max);
    let condition = ctx
        .state
        .shown_selection(&ctx.visual.name)
        .and_then(|s| s.condition.as_ref());
    let (mut lo, mut hi) = condition.map_or((None, None), |c| condition_bounds(c, data_type));
    if let [first, last] = period {
        (lo, hi) = (first.raw.as_f64(), last.raw.as_f64());
    }
    let culture = dv.map_or("en-US", DataView::culture);
    let is_date = data_type == Some(&DataType::DateTime);
    let integer = data_type == Some(&DataType::Int64);
    let single = mode == "single";
    let show_low = mode != "before";
    let show_high = mode != "after" && !single;
    if !min.is_finite() || !max.is_finite() {
        return RangeSpec {
            low_text: String::new(),
            high_text: String::new(),
            low: 0.0,
            high: 1.0,
            show_low,
            show_high,
            min: None,
            max: None,
            low_value: None,
            high_value: None,
            is_date,
            integer,
            single,
            step: None,
        };
    }
    lo = lo.map(|v| v.clamp(min, max));
    hi = hi.map(|v| v.clamp(min, max));
    if single {
        lo = lo.or(hi);
        hi = lo;
    }
    let lo_v = lo.unwrap_or(min);
    let hi_v = hi.unwrap_or(if single { lo_v } else { max });
    let step = single
        .then(|| value_step(numeric.iter().map(|(n, _)| *n)))
        .flatten();
    let text_of = |v: f64| {
        if is_date {
            let short = pbi_locale::Culture::for_dax(culture).date.short_date;
            return pbi_dax::format_value(&Value::Double(v), Some(short), culture);
        }
        numeric
            .iter()
            .min_by(|a, b| (a.0 - v).abs().total_cmp(&(b.0 - v).abs()))
            .filter(|(n, _)| (n - v).abs() < 1e-9)
            .map(|(_, c)| c.formatted.clone())
            .unwrap_or_else(|| plain_number(v))
    };
    let span = max - min;
    let pos = |v: f64| if span > 0.0 { (v - min) / span } else { 0.0 };
    RangeSpec {
        low_text: text_of(lo_v),
        high_text: text_of(hi_v),
        low: pos(lo_v),
        high: if span > 0.0 { pos(hi_v) } else { 1.0 },
        show_low,
        show_high,
        min: Some(min),
        max: Some(max),
        low_value: Some(lo_v),
        high_value: Some(hi_v),
        is_date,
        integer,
        single,
        step,
    }
}

/// The smallest positive gap between two of `values` (`None` with fewer
/// than two distinct values).
fn value_step(values: impl Iterator<Item = f64>) -> Option<f64> {
    let mut sorted: Vec<f64> = values.filter(|v| v.is_finite()).collect();
    sorted.sort_by(f64::total_cmp);
    sorted
        .windows(2)
        .filter_map(|w| match w {
            [a, b] => Some(((b - a) * 1e10).round() / 1e10).filter(|gap| *gap > 0.0),
            _ => None,
        })
        .min_by(f64::total_cmp)
}

/// `1234.5` → `1234.5`, `3.0` → `3`.
fn plain_number(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{v:.0}")
    } else {
        let s = format!("{v:.4}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

/// Lower / upper bounds of a range condition (`Between`, `>=`/`>`,
/// `<=`/`<`, combined with `And`).
fn condition_bounds(c: &Condition, data_type: Option<&DataType>) -> (Option<f64>, Option<f64>) {
    let number = |e: &FieldExpr| match e {
        FieldExpr::Literal(lit) => lit
            .value()
            .ok()
            .and_then(|lv| coerce_literal(&lv, data_type).as_f64().or(lv.as_f64())),
        _ => None,
    };
    match c {
        Condition::Between { lower, upper, .. } => (number(lower), number(upper)),
        Condition::Comparison { kind, right, .. } => match kind {
            ComparisonKind::GreaterThan | ComparisonKind::GreaterThanOrEqual => {
                (number(right), None)
            }
            ComparisonKind::LessThan | ComparisonKind::LessThanOrEqual => (None, number(right)),
            ComparisonKind::Equal => (number(right), number(right)),
        },
        Condition::And(a, b) => {
            let (a_lo, a_hi) = condition_bounds(a, data_type);
            let (b_lo, b_hi) = condition_bounds(b, data_type);
            (a_lo.or(b_lo), a_hi.or(b_hi))
        }
        _ => (None, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_bounds_from_conditions() {
        use pbi_model::Literal;
        let lit = |v: &str| FieldExpr::Literal(Literal::new(v));
        let col = FieldExpr::Literal(Literal::null());
        let c = Condition::And(
            Box::new(Condition::Comparison {
                kind: ComparisonKind::GreaterThanOrEqual,
                left: col.clone(),
                right: lit("10L"),
            }),
            Box::new(Condition::Comparison {
                kind: ComparisonKind::LessThan,
                left: col.clone(),
                right: lit("20L"),
            }),
        );
        assert_eq!(condition_bounds(&c, None), (Some(10.0), Some(20.0)));
        let b = Condition::Between {
            expr: col,
            lower: lit("1.5D"),
            upper: lit("2.5D"),
        };
        assert_eq!(condition_bounds(&b, None), (Some(1.5), Some(2.5)));
        assert_eq!(plain_number(3.0), "3");
        assert_eq!(plain_number(2.25), "2.25");
    }
}
