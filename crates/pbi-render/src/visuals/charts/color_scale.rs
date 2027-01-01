use pbi_engine::Value;
use pbi_locale::Culture;

use crate::conditional::color::lerp;
use crate::scene::{Color, Group, Paint, Rect, RectNode, TextAnchor};
use crate::text::TextStyle;

use super::axis::SHORT_CHART;
use super::format::{DisplayUnit, NumberStyle, data_label_in};
use super::labels::{DOTS, baseline_centered, tailor, width};
use super::legend::LegendPosition;
use super::{ChartCtx, ColorScale};

/// Size of the numbers.
const TEXT_PT: f64 = 9.0;
/// Width of the bar on one row with its numbers.
const BAR_WIDTH: f64 = 72.0;
/// Height of the bar.
const BAR_HEIGHT: f64 = 18.0;
/// Part of half the chart that a legend beside the plot leaves free.
const BESIDE_MARGIN: f64 = 1.0;
/// Narrower charts have no legend beside the plot.
const LEAST_BESIDE: f64 = 100.0;
/// Width of the bar with its numbers under it.
const WIDE_BAR: f64 = 120.0;
/// Gap between the bar and its numbers.
const LABEL_GAP: f64 = 3.0;
/// Gap between the title and the scale on one row.
const TITLE_GAP: f64 = 7.5;
/// Room a title leaves free before it is cut.
const TITLE_SPARE: f64 = 20.0;
/// Gap above a legend at the top.
const TOP: f64 = 3.0;
/// Height of a legend above or under the plot.
const ROOM: f64 = 31.0;
/// Part of that height between the plot and a legend under it.
const ROOM_ABOVE: f64 = 3.0;
/// Extra height for the number under the middle of the bar.
const MIDDLE_ROOM: f64 = 9.0;
/// Gap under a legend at the bottom.
const BELOW: f64 = 7.0;
/// Distance from the bar to the centre of the middle number.
const MIDDLE_LABEL: f64 = 8.5;
/// Length of the tick at the middle of the bar.
const TICK: f64 = 3.0;
/// Height of a legend beside the plot.
const BLOCK_HEIGHT: f64 = 76.0;
/// Centre of its title, from its top.
const BLOCK_TITLE: f64 = 14.5;
/// Top of its bar, from its top.
const BLOCK_BAR: f64 = 35.0;
/// Centre of its numbers, from its top.
const BLOCK_LABEL: f64 = 66.0;
/// Gap between it and the plot.
const BLOCK_GAP: f64 = 10.0;

/// The numbers of the scale, in one display unit.
fn stop_texts(scale: &ColorScale, culture: &'static Culture) -> Vec<String> {
    let format = scale.format_string.as_deref();
    let style = NumberStyle::from_format_in(format, culture);
    let values = scale.stops.iter().map(|(value, _)| *value);
    let largest = values.clone().fold(0.0, |m: f64, v| m.max(v.abs()));
    let unit = DisplayUnit::auto(largest);
    let whole = unit.is_none() || style.percent;
    let precision = (style.fractional && !whole).then_some(2);
    values
        .map(|v| {
            let text = pbi_dax::format_value(&Value::Double(v), format, culture.tag);
            data_label_in(v, &text, largest, &style, Some(unit), precision, culture)
        })
        .collect()
}

/// `title` cut to `room`; only `…` when nothing else fits.
fn short_title(cc: &ChartCtx<'_>, title: &str, style: &TextStyle, room: f64) -> String {
    let text = tailor(cc.fonts(), title, style, room - TITLE_SPARE);
    if text.is_empty() && room >= width(cc.fonts(), DOTS, style) {
        DOTS.to_owned()
    } else {
        text
    }
}

/// A legend being drawn.
struct Drawing<'a, 'c> {
    cc: &'a ChartCtx<'c>,
    group: Group,
    style: TextStyle,
    scale: &'a ColorScale,
    texts: Vec<String>,
}

impl Drawing<'_, '_> {
    /// Draws a text centred on `center`.
    fn text(&mut self, x: f64, center: f64, text: &str, style: &TextStyle, anchor: TextAnchor) {
        let y = baseline_centered(style, center);
        self.group
            .text(x, y, text.to_owned(), style.clone(), anchor);
    }

    /// Color at `share` (0–1) of the bar.
    fn color_at(&self, share: f64) -> Color {
        let stops = &self.scale.stops;
        let places = self.places();
        let next = places
            .partition_point(|p| *p < share)
            .clamp(1, stops.len() - 1);
        let (from, to) = (places[next - 1], places[next]);
        let t = if to > from {
            (share - from) / (to - from)
        } else {
            1.0
        };
        lerp(stops[next - 1].1, stops[next].1, t)
    }

    /// Place of every stop on the bar (0–1).
    fn places(&self) -> Vec<f64> {
        let ends = self.scale.stops.first().zip(self.scale.stops.last());
        let (min, max) = ends.map_or((0.0, 0.0), |(a, b)| (a.0, b.0));
        let last = self.scale.stops.len() - 1;
        let stops = self.scale.stops.iter().enumerate();
        stops
            .map(|(i, (value, _))| match i {
                0 => 0.0,
                i if i == last => 1.0,
                _ if max > min => ((value - min) / (max - min)).clamp(0.0, 1.0),
                _ => 0.5,
            })
            .collect()
    }

    /// Draws the bar in steps of a pixel.
    fn bar(&mut self, bar: Rect) {
        let bar = Rect::new(bar.x.round(), bar.y.round(), bar.width, bar.height);
        let opaque = self.scale.stops.iter().all(|(_, color)| color.a == 255);
        let mut x = 0.0;
        while x < bar.width {
            let color = self.color_at((x + 0.5) / bar.width);
            // Opaque steps overlap so that no seams show at fractional sizes.
            let width = if opaque { bar.width - x } else { 1.0 };
            let rest = Rect::new(bar.x + x, bar.y, width, bar.height);
            self.group
                .push(RectNode::new(rest).fill(Paint::solid(color)));
            x += 1.0;
        }
        if let (Some(place), Some(text)) = (
            self.places().get(1).filter(|_| self.scale.stops.len() == 3),
            self.texts.get(1).cloned(),
        ) {
            let x = bar.x + bar.width * place;
            let tick = Rect::new(x - 0.5, bar.y, 1.0, bar.height + TICK);
            self.group
                .push(RectNode::new(tick).fill(Paint::solid(Color::BLACK)));
            let style = self.style.clone();
            let center = bar.bottom() + MIDDLE_LABEL;
            self.text(x, center, &text, &style, TextAnchor::Middle);
        }
    }

    /// The smallest and the largest number.
    fn end_texts(&self) -> (String, String) {
        let text = |t: Option<&String>| t.cloned().unwrap_or_default();
        (text(self.texts.first()), text(self.texts.last()))
    }

    /// Width of the bar with its numbers on one row.
    fn row_width(&self) -> f64 {
        let (min, max) = self.end_texts();
        let fonts = self.cc.fonts();
        width(fonts, &min, &self.style)
            + width(fonts, &max, &self.style)
            + BAR_WIDTH
            + 2.0 * LABEL_GAP
    }

    /// Draws the bar with its numbers on one row.
    fn row(&mut self, left: f64, top: f64) {
        let (min, max) = self.end_texts();
        let style = self.style.clone();
        let center = top + BAR_HEIGHT / 2.0;
        let x = left + width(self.cc.fonts(), &min, &style) + LABEL_GAP;
        self.text(left, center, &min, &style, TextAnchor::Start);
        self.bar(Rect::new(x, top, BAR_WIDTH, BAR_HEIGHT));
        let after = x + BAR_WIDTH + LABEL_GAP;
        self.text(after, center, &max, &style, TextAnchor::Start);
    }
}

/// Draws the color scale of the chart into `g` and returns what is left of `area` for the plot.
pub(super) fn draw(cc: &ChartCtx<'_>, g: &mut Group, area: Rect) -> Rect {
    let o = cc.objects();
    let Some(scale) = cc.data.scale.as_ref().filter(|s| s.stops.len() >= 2) else {
        return area;
    };
    if cc.in_grid
        || o.bool("legend", "show") == Some(false)
        || area.is_empty()
        || cc.area.height < SHORT_CHART
    {
        return area;
    }
    let mut position = o
        .text("legend", "position")
        .map_or(LegendPosition::Top, |p| LegendPosition::parse(&p));
    let mut style = cc.resolver().text_class("lightLabel");
    style.size_pt = TEXT_PT;
    if let Some(color) = o.color("legend", "labelColor") {
        style.color = color;
    }
    let title = (o.bool("legend", "showTitle") != Some(false)).then(|| {
        o.text("legend", "titleText")
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| scale.title.clone())
    });
    let title_style = style.clone().bold();
    let mut d = Drawing {
        cc,
        group: Group::new().with_class("pbi-legend"),
        style,
        scale,
        texts: stop_texts(scale, cc.culture()),
    };
    let three = scale.stops.len() == 3;
    let row = d.row_width();
    let most = area.width / 2.0 - BESIDE_MARGIN;
    if position.is_vertical() && most < row.max(LEAST_BESIDE) {
        position = LegendPosition::Top;
    }
    let plot = if position.is_vertical() {
        let bar = WIDE_BAR.min(most - LABEL_GAP);
        let taken = if three { row } else { bar + LABEL_GAP };
        let on_left = matches!(position, LegendPosition::Left | LegendPosition::LeftCenter);
        let x = if on_left {
            area.x
        } else {
            area.right() - taken
        };
        let y = if position.is_centered() {
            area.y + ((area.height - BLOCK_HEIGHT) / 2.0).max(0.0)
        } else {
            area.y
        };
        if let Some(title) = title {
            let title = tailor(cc.fonts(), &title, &title_style, taken);
            d.text(x, y + BLOCK_TITLE, &title, &title_style, TextAnchor::Start);
        }
        if three {
            d.row(x, y + BLOCK_BAR);
        } else {
            let (min, max) = d.end_texts();
            let style = d.style.clone();
            d.bar(Rect::new(x, y + BLOCK_BAR, bar, BAR_HEIGHT));
            d.text(x, y + BLOCK_LABEL, &min, &style, TextAnchor::Start);
            d.text(x + bar, y + BLOCK_LABEL, &max, &style, TextAnchor::End);
        }
        let room = (taken + BLOCK_GAP).min(area.width);
        let left = if on_left { area.x + room } else { area.x };
        Rect::new(left, area.y, area.width - room, area.height)
    } else {
        let middle = if three { MIDDLE_ROOM } else { 0.0 };
        let title = title.map(|t| short_title(cc, &t, &title_style, area.width - row - TITLE_GAP));
        let titled = title
            .as_ref()
            .map_or(0.0, |t| width(cc.fonts(), t, &title_style) + TITLE_GAP);
        let total = titled + row;
        let x = match position {
            p if p.is_centered() => area.x + ((area.width - total) / 2.0).max(0.0),
            LegendPosition::TopRight | LegendPosition::BottomRight => {
                area.x + (area.width - total).max(0.0)
            }
            _ => area.x,
        };
        let top = if position.is_bottom() {
            area.bottom() - BAR_HEIGHT - BELOW - middle
        } else {
            area.y + TOP
        };
        if let Some(title) = title {
            let center = top + BAR_HEIGHT / 2.0;
            d.text(x, center, &title, &title_style, TextAnchor::Start);
        }
        d.row(x + titled, top);
        let room = (ROOM + middle).min(area.height);
        let above = if position.is_bottom() {
            ROOM_ABOVE.min(room)
        } else {
            room
        };
        Rect::new(area.x, area.y + above, area.width, area.height - room)
    };
    g.push(d.group);
    plot
}
