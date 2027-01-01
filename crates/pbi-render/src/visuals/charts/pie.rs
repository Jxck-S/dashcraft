//! Pie and donut charts.
//!
//! Sizes, colors and the places of the labels: `docs/VISUALS.md`.

use crate::conditional::colors_by_category;
use crate::scene::{
    Color, Group, Paint, PathBuilder, PathData, PathNode, Rect, Stroke, TextAnchor,
};
use crate::text::{FontBook, TextStyle};

use super::colors::{category_colors, series_colors};
use super::format::{
    DisplayUnit, NumberStyle, data_label_in, percent_in, short_percent_in, shown_value,
};
use super::labels::{
    DataLabels, baseline_centered, line_height, prefers_white_text, tailor, width,
};
use super::legend::{Legend, LegendItem};
use super::{ChartCtx, ChartKind, DIMMED_OPACITY, SeriesData};

/// Most labels placed (untrusted-input guard).
const MAX_LABELS: usize = 300;
/// Slices narrower than this (degrees) get no label.
const MIN_LABEL_SWEEP: f64 = 0.5;
/// Radius, as a share of half the square of the pie.
const RADIUS: f64 = 0.8;
/// Start of a leader line, as a share of that half.
const LEADER_START: f64 = 0.82;
/// Bend of a leader line, as a share of that half.
const LEADER_ELBOW: f64 = 0.9;
/// Gap between the bend and the horizontal part.
const LEADER_SHIFT: f64 = 2.0;
/// Horizontal leader segment.
const LEADER_HORIZONTAL: f64 = 10.0;
/// Gap between the leader end and the text.
const LEADER_GAP: f64 = 4.0;
/// Width that labels at the right keep free, in font sizes.
const RIGHT_SLACK_EM: f64 = 0.79;
/// The same at the left.
const LEFT_SLACK_EM: f64 = 0.92;
/// Labels closer to each other than this overlap.
const LABEL_SPARE: f64 = 0.7;
/// Labels with this much room to spare go in the middle of their slice.
const TWO_LINES_FREE: f64 = 40.0;

/// One slice to draw.
#[derive(Debug, Clone, PartialEq)]
pub struct Slice {
    pub label: String,
    /// Absolute value (slice size).
    pub size: f64,
    pub value: f64,
    pub formatted: String,
    pub format_string: Option<String>,
    pub color: Color,
    pub series: usize,
    pub index: usize,
    pub opacity: f64,
    /// The highlighted value when another visual highlights this one.
    pub highlight: Option<f64>,
    /// Its formatted text (`None` when nothing highlights the chart).
    pub highlight_formatted: Option<String>,
}

/// Start and end angles (degrees clockwise from 12 o'clock) of slices with
/// the given sizes; non-positive or non-finite sizes get an empty range.
pub fn slice_angles(sizes: &[f64]) -> Vec<(f64, f64)> {
    let total: f64 = sizes.iter().filter(|v| v.is_finite() && **v > 0.0).sum();
    let mut start = 0.0;
    sizes
        .iter()
        .map(|v| {
            let sweep = if total > 0.0 && v.is_finite() && *v > 0.0 {
                v / total * 360.0
            } else {
                0.0
            };
            let range = (start, (start + sweep).min(360.0));
            start += sweep;
            range
        })
        .collect()
}

/// The slices of a pie: one per category (first series), one per measure
/// without categories, or one per category × series with both.
fn slices(cc: &ChartCtx<'_>) -> Vec<Slice> {
    let data = cc.data;
    let colors = cc.data_point_colors();
    let opacity = cc.selection_opacity();
    let op = |i: usize| {
        opacity
            .as_ref()
            .and_then(|o| o.get(i))
            .copied()
            .unwrap_or(1.0)
    };
    let mut out = Vec::new();
    if data.category_metas.is_empty() && (data.series.len() > 1 || data.series_meta.is_none()) {
        let of_legend = series_colors(&colors, data, cc.resolver());
        let color_of = |s: usize, series: &SeriesData| match data.series_meta {
            Some(_) => of_legend.get(s).copied(),
            None => (colors.measure_color(&series.query_ref))
                .or(colors.default_fill())
                .or(colors.theme_default)
                .or(Some(cc.resolver().data_color(s))),
        };
        for (s, series) in data.series.iter().enumerate() {
            let Some(v) = series.value(0) else { continue };
            out.push(Slice {
                label: series.name.clone(),
                size: v.abs(),
                value: v,
                formatted: series.formatted(0).to_owned(),
                format_string: series.format_at(0).map(str::to_owned),
                color: series
                    .conditional_fill(0)
                    .or_else(|| color_of(s, series))
                    .unwrap_or(Color::BLACK),
                series: 0,
                index: s,
                opacity: 1.0,
                highlight: series.highlight(0),
                highlight_formatted: series
                    .is_highlighted()
                    .then(|| series.highlight_text(0).to_owned()),
            });
        }
        return out;
    }
    let by_category = colors_by_category(cc.visual.visual);
    if data.series.len() <= 1 {
        let Some(series) = data.series.first() else {
            return out;
        };
        let palette = category_colors(&colors, data, by_category);
        let pinned = |i: usize| {
            let mut fields = data.category_fields(i);
            fields.extend(data.series_fields(series));
            colors.scoped_color(&fields)
        };
        for (i, label) in data.categories.iter().enumerate() {
            let Some(v) = series.value(i) else { continue };
            out.push(Slice {
                label: label.clone(),
                size: v.abs(),
                value: v,
                formatted: series.formatted(i).to_owned(),
                format_string: series.format_at(i).map(str::to_owned),
                color: pinned(i).or(series.conditional_fill(i)).unwrap_or_else(|| {
                    palette
                        .get(i)
                        .copied()
                        .unwrap_or_else(|| cc.resolver().data_color(i))
                }),
                series: 0,
                index: i,
                opacity: op(i),
                highlight: series.highlight(i),
                highlight_formatted: series
                    .is_highlighted()
                    .then(|| series.highlight_text(i).to_owned()),
            });
        }
        return out;
    }
    let palette = category_colors(&colors, data, by_category);
    for (i, label) in data.categories.iter().enumerate() {
        for (s, series) in data.series.iter().enumerate() {
            let Some(v) = series.value(i) else { continue };
            let mut fields = data.category_fields(i);
            fields.extend(data.series_fields(series));
            let by_rule = series.conditional_fill(i);
            let own = colors.scoped_color(&fields).or(by_rule);
            let color = own.or(palette.get(i).copied()).unwrap_or(Color::BLACK);
            out.push(Slice {
                label: format!("{label} {}", series.name),
                size: v.abs(),
                value: v,
                formatted: series.formatted(i).to_owned(),
                format_string: series.format_at(i).map(str::to_owned),
                color,
                series: s,
                index: i,
                opacity: op(i),
                highlight: series.highlight(i),
                highlight_formatted: series
                    .is_highlighted()
                    .then(|| series.highlight_text(i).to_owned()),
            });
        }
    }
    out
}

/// Half the side of the square of the pie. Labels beside it need room, less in a tall chart.
fn half_size(area: &Rect, labels: bool) -> f64 {
    let parts = if labels {
        let tall = area.height / area.width - 1.0;
        2.0 + 1.0 / (1.0 + (-5.0 * tall).exp())
    } else {
        2.0
    };
    (area.width.min(area.height) / parts).max(1.0)
}

/// Renders a pie or donut chart.
pub fn render(cc: &ChartCtx<'_>) -> Group {
    let mut g = Group::new();
    let slices = slices(cc);
    let fonts = cc.fonts();
    let labels = DataLabels::read(&cc.props, true);
    let mut area = cc.area;
    let legend_title = if cc.data.category_metas.is_empty() {
        None
    } else {
        cc.data.category_title()
    };
    let has_parts = !cc.data.category_metas.is_empty() && cc.data.series.len() > 1;
    let continues = |k: usize| {
        let before = k.checked_sub(1).and_then(|p| slices.get(p));
        has_parts && before.map(|s| s.index) == slices.get(k).map(|s| s.index)
    };
    let items = slices
        .iter()
        .enumerate()
        .filter(|(k, _)| !continues(*k))
        .map(|(_, s)| LegendItem {
            line: None,
            mark: None,
            label: if has_parts {
                cc.data.categories.get(s.index).cloned().unwrap_or_default()
            } else {
                s.label.clone()
            },
            color: s.color,
        })
        .collect();
    if let Some(legend) = Legend::read_plain(&cc.props, true, legend_title, items, cc.area.height) {
        area = legend.draw(&mut g, area, fonts).plot;
    }
    let sizes: Vec<f64> = slices.iter().map(|s| s.size).collect();
    let angles = slice_angles(&sizes);
    if area.is_empty() || angles.iter().all(|(a, b)| b <= a) {
        return g;
    }
    let outside = labels.show && labels.position != "inside";
    let half = half_size(&area, labels.show);
    let r = half * RADIUS;
    let (cx, cy) = area.center();
    let inner = if cc.kind == ChartKind::Donut {
        let ratio = cc
            .objects()
            .number("slices", "innerRadiusRatio")
            .map_or(0.6, |p| (p / 100.0).clamp(0.0, 0.95));
        r * ratio
    } else {
        0.0
    };
    // Highlighted by another visual: every slice dimmed, and the highlighted
    // share drawn solid from the inner radius out, its length in proportion.
    let highlighted = cc.data.has_highlights();
    let mut pie = Group::new().with_class("pbi-slices");
    for (s, (a0, a1)) in slices.iter().zip(&angles) {
        if a1 <= a0 {
            continue;
        }
        let mut sg = Group::new().with_id(cc.hit(s.series, s.index));
        if s.opacity < 1.0 {
            sg = sg.with_opacity(s.opacity);
        }
        let slice = PathNode::new(PathData::pie_slice(cx, cy, r, inner, *a0, *a1))
            .fill(Paint::solid(s.color));
        if highlighted {
            let mut dimmed = Group::new().with_opacity(DIMMED_OPACITY);
            dimmed.push(slice);
            sg.push(dimmed);
            let ratio = s
                .highlight
                .filter(|h| h.is_finite() && s.size > 0.0)
                .map_or(0.0, |h| (h.abs() / s.size).clamp(0.0, 1.0));
            if ratio > 0.0 {
                let outer = inner + (r - inner) * ratio;
                sg.push(
                    PathNode::new(PathData::pie_slice(cx, cy, outer, inner, *a0, *a1))
                        .fill(Paint::solid(s.color)),
                );
            }
        } else {
            sg.push(slice);
        }
        pie.push(sg);
    }
    for (k, (start, _)) in angles.iter().enumerate().filter(|(k, _)| continues(*k)) {
        if sizes.get(k).is_some_and(|size| *size > 0.0) {
            let (sin, cos) = start.to_radians().sin_cos();
            let mut line = PathBuilder::new();
            line.move_to(cx + inner * sin, cy - inner * cos);
            line.line_to(cx + r * sin, cy - r * cos);
            pie.push(PathNode::new(line.build()).stroke(Stroke::new(Color::WHITE, 1.0)));
        }
    }
    g.push(pie);
    if labels.show {
        let total: f64 = sizes.iter().filter(|v| v.is_finite() && **v > 0.0).sum();
        let max_abs = slices.iter().map(|s| s.size).fold(0.0, f64::max);
        let culture = cc.culture();
        let texts: Vec<Vec<String>> = slices
            .iter()
            .map(|s| label_parts(s, &labels, total, max_abs, culture))
            .collect();
        let geo = PieGeometry {
            cx,
            cy,
            half,
            r,
            inner,
            area,
        };
        let lg = if outside {
            outside_labels(fonts, &labels.style, &geo, &angles, &texts)
        } else {
            inside_labels(fonts, &labels.style, &geo, &angles, &texts, &slices)
        };
        g.push(lg);
    }
    g
}

/// The parts of a slice's detail label (category, value, `(percent)`).
fn label_parts(
    s: &Slice,
    labels: &DataLabels,
    total: f64,
    max_abs: f64,
    culture: &pbi_locale::Culture,
) -> Vec<String> {
    let mut parts = Vec::new();
    if labels.parts.category {
        parts.push(s.label.clone());
    }
    let style = NumberStyle::from_format_in(s.format_string.as_deref(), culture);
    if labels.parts.value
        && let Some((value, text)) = shown_value(
            s.value,
            &s.formatted,
            s.highlight,
            s.highlight_formatted.as_deref(),
        )
    {
        let whole = labels.unit.is_none() && max_abs >= 1e3 && !style.missing && !style.fractional;
        parts.push(data_label_in(
            value,
            text,
            max_abs,
            &style,
            labels.unit.or(Some(DisplayUnit::auto(max_abs))),
            labels.precision.or(whole.then_some(0)),
            culture,
        ));
    }
    if labels.parts.percent && total > 0.0 {
        let share = s.size / total;
        let p = match labels.percent_decimals {
            Some(decimals) => percent_in(share, decimals, culture),
            None => short_percent_in(share, 2, culture),
        };
        parts.push(if labels.parts.value {
            format!("({p})")
        } else {
            p
        });
    }
    parts.retain(|p| !p.is_empty());
    parts
}

#[derive(Debug, Clone, Copy)]
struct PieGeometry {
    cx: f64,
    cy: f64,
    half: f64,
    r: f64,
    inner: f64,
    area: Rect,
}

impl PieGeometry {
    fn at(&self, radius: f64, deg: f64) -> (f64, f64) {
        let (s, c) = deg.to_radians().sin_cos();
        (self.cx + radius * s, self.cy - radius * c)
    }
}

/// The place of a label at the end of a leader line.
#[derive(Debug, Clone, Copy)]
struct Hook {
    angle: f64,
    right: bool,
    x: f64,
    y: f64,
    room: f64,
}

impl Hook {
    /// The place of a label of a slice at `angle`.
    fn new(geo: &PieGeometry, angle: f64) -> Self {
        let (ex, y) = geo.at(geo.half * LEADER_ELBOW, angle);
        let right = angle.rem_euclid(360.0) < 180.0;
        let reach = LEADER_SHIFT + LEADER_HORIZONTAL + LEADER_GAP;
        let (x, room) = if right {
            (ex + reach, geo.area.right() - ex - reach)
        } else {
            (ex - reach, ex - reach - geo.area.x)
        };
        Self {
            angle,
            right,
            x,
            y,
            room,
        }
    }

    /// The rectangle of a label of `w` by `h`.
    fn rect(&self, w: f64, h: f64) -> Rect {
        let x = if self.right { self.x } else { self.x - w };
        Rect::new(x, self.y - h / 2.0, w, h)
    }

    /// `label` with the horizontal part of its leader line, which other labels keep off.
    fn with_leader(&self, label: Rect) -> Rect {
        if !self.right {
            return label;
        }
        let leader = LEADER_HORIZONTAL + LEADER_GAP;
        Rect::new(
            label.x - leader,
            label.y,
            label.width + leader,
            label.height,
        )
    }
}

/// The parts of a label, measured.
struct LabelText<'a> {
    fonts: &'a FontBook,
    style: &'a TextStyle,
    head: String,
    head_w: f64,
    rest: Option<String>,
    rest_w: f64,
    space_w: f64,
    long: bool,
}

impl<'a> LabelText<'a> {
    /// Measures the parts: the first one and the rest in parentheses.
    fn new(fonts: &'a FontBook, style: &'a TextStyle, parts: &'a [String]) -> Self {
        let (head, rest) = parts
            .split_first()
            .map_or((String::new(), &[][..]), |(h, r)| (h.clone(), r));
        let rest = (!rest.is_empty()).then(|| rest.join(" "));
        Self {
            fonts,
            style,
            head_w: width(fonts, &head, style),
            head,
            rest_w: rest.as_ref().map_or(0.0, |r| width(fonts, r, style)),
            space_w: rest.as_ref().map_or(0.0, |_| width(fonts, " ", style)),
            rest,
            long: parts.len() > 2,
        }
    }

    /// Width of the widest line.
    fn width(&self, lines: &[String]) -> f64 {
        lines
            .iter()
            .map(|l| width(self.fonts, l, self.style))
            .fold(0.0, f64::max)
    }

    /// Width that the label keeps free at its side.
    fn slack(&self, hook: &Hook) -> f64 {
        let em = if hook.right {
            RIGHT_SLACK_EM
        } else {
            LEFT_SLACK_EM
        };
        em * self.style.size_px()
    }

    /// The label on one line, if it fits.
    fn one_line(&self, hook: &Hook) -> Option<Vec<String>> {
        let room = hook.room;
        let Some(rest) = &self.rest else {
            return (self.head_w <= room).then(|| vec![self.head.clone()]);
        };
        let first = (self.head_w + self.space_w) * if self.long { 2.0 } else { 1.0 };
        let needed = first + 2.0 * self.rest_w;
        (needed <= room + self.slack(hook)).then(|| vec![format!("{} {rest}", self.head)])
    }

    /// The label on two lines, the second one cut inside its parentheses.
    fn two_lines(&self, room: f64) -> Option<Vec<String>> {
        let rest = self.cut_rest(self.rest.as_ref()?, room)?;
        Some(vec![tailor(self.fonts, &self.head, self.style, room), rest])
    }

    /// The label on one line, cut to the room there is.
    fn cut_line(&self, hook: &Hook) -> Option<Vec<String>> {
        let room = hook.room;
        let Some(rest) = &self.rest else {
            let text = tailor(self.fonts, &self.head, self.style, room);
            return (!text.is_empty()).then(|| vec![text]);
        };
        let left = (room + self.slack(hook) - self.head_w - self.space_w) / 2.0;
        let rest = self.cut_rest(rest, left)?;
        Some(vec![format!("{} {rest}", self.head)])
    }

    /// The part in parentheses, cut to `room`; `None` if nothing is left of it.
    fn cut_rest(&self, rest: &str, room: f64) -> Option<String> {
        if self.rest_w <= room {
            return Some(rest.to_owned());
        }
        let open = rest.trim_end_matches(')');
        open.char_indices().rev().find_map(|(end, _)| {
            let start = open.get(..end).filter(|s| !s.is_empty())?;
            let close = if start.contains('(') { ")" } else { "" };
            let text = format!("{start}…{close}");
            (width(self.fonts, &text, self.style) <= room).then_some(text)
        })
    }
}

fn outside_labels(
    fonts: &FontBook,
    style: &TextStyle,
    geo: &PieGeometry,
    angles: &[(f64, f64)],
    texts: &[Vec<String>],
) -> Group {
    let mut g = Group::new().with_class("pbi-data-labels");
    let lh = line_height(style);
    let mut placed: Vec<Rect> = Vec::new();
    for ((a0, a1), parts) in angles.iter().zip(texts) {
        let sweep = a1 - a0;
        if sweep <= 0.0 || parts.is_empty() || placed.len() >= MAX_LABELS {
            continue;
        }
        let text = LabelText::new(fonts, style, parts);
        let free = |hook: &Hook, w: f64, lines: usize| {
            let rect = hook.rect(w, lh * lines as f64);
            (rect.y >= geo.area.y
                && rect.bottom() <= geo.area.bottom()
                && !placed.iter().any(|q| overlaps(q, &hook.with_leader(rect))))
            .then_some(rect)
        };
        let fit = |hook: &Hook, lines: Option<Vec<String>>| {
            let lines = lines?;
            let rect = free(hook, text.width(&lines), lines.len())?;
            Some((*hook, lines, rect))
        };
        let middle = Hook::new(geo, a0 + sweep * 0.5);
        let mut sides = [0.75, 0.25].map(|f| Hook::new(geo, a0 + sweep * f));
        sides.sort_by(most_room_first);
        let mut all = [middle, sides[0], sides[1]];
        let easy = text.rest_w + TWO_LINES_FREE <= middle.room;
        let mut chosen = all
            .iter()
            .find_map(|h| fit(h, text.one_line(h)))
            .or_else(|| fit(&middle, text.two_lines(middle.room).filter(|_| easy)));
        all.sort_by(most_room_first);
        for hook in &all {
            if chosen.is_some() {
                break;
            }
            chosen =
                fit(hook, text.two_lines(hook.room)).or_else(|| fit(hook, text.cut_line(hook)));
            if chosen.is_none()
                && text.cut_line(hook).is_none()
                && let Some(rect) = free(hook, text.head_w, 1)
            {
                placed.push(rect);
                break;
            }
        }
        let Some((hook, lines, rect)) = chosen else {
            continue;
        };
        placed.push(rect);
        draw_leader(&mut g, geo, &hook, style.color);
        let anchor = if hook.right {
            TextAnchor::Start
        } else {
            TextAnchor::End
        };
        for (k, line) in lines.into_iter().enumerate() {
            let cy = rect.y + lh * (k as f64 + 0.5);
            g.text(
                hook.x,
                baseline_centered(style, cy),
                line,
                style.clone(),
                anchor,
            );
        }
    }
    g
}

/// Orders places by their room, in tenths of a pixel.
fn most_room_first(a: &Hook, b: &Hook) -> std::cmp::Ordering {
    let tenths = |v: f64| (v * 10.0).round();
    tenths(b.room)
        .total_cmp(&tenths(a.room))
        .then(tenths(b.y).total_cmp(&tenths(a.y)))
}

/// Draws the leader line of a label.
fn draw_leader(g: &mut Group, geo: &PieGeometry, hook: &Hook, color: Color) {
    let (x0, y0) = geo.at(geo.half * LEADER_START, hook.angle);
    let out = if hook.right { 1.0 } else { -1.0 };
    let end = hook.x - LEADER_GAP * out;
    let mut b = PathBuilder::new();
    b.move_to(x0, y0)
        .line_to(end - LEADER_HORIZONTAL * out, hook.y)
        .line_to(end, hook.y);
    g.push(PathNode::new(b.build()).stroke(Stroke::new(color, 1.0)));
}

fn overlaps(a: &Rect, b: &Rect) -> bool {
    let beside = (a.x - b.right()).max(b.x - a.right());
    beside < LABEL_SPARE && a.y < b.bottom() && b.y < a.bottom()
}

fn inside_labels(
    fonts: &FontBook,
    style: &TextStyle,
    geo: &PieGeometry,
    angles: &[(f64, f64)],
    texts: &[Vec<String>],
    slices: &[Slice],
) -> Group {
    let mut g = Group::new().with_class("pbi-data-labels");
    let lh = line_height(style);
    let rc = if geo.inner > 0.0 {
        (geo.r + geo.inner) / 2.0
    } else {
        geo.r * 0.6
    };
    let thickness = geo.r - geo.inner;
    for (((a0, a1), parts), s) in angles.iter().zip(texts).zip(slices).take(MAX_LABELS) {
        let sweep = a1 - a0;
        if sweep < MIN_LABEL_SWEEP || parts.is_empty() || thickness < lh {
            continue;
        }
        let chord = if sweep >= 180.0 {
            2.0 * rc
        } else {
            2.0 * rc * (sweep.to_radians() / 2.0).sin()
        };
        let text = tailor(fonts, &parts.join(" "), style, chord.min(thickness * 1.6));
        if text.is_empty() {
            continue;
        }
        let (x, y) = geo.at(rc, a0 + sweep / 2.0);
        let mut st = style.clone();
        st.color = if prefers_white_text(s.color) {
            Color::WHITE
        } else {
            Color::rgb(0x25, 0x24, 0x23)
        };
        g.text(x, baseline_centered(&st, y), text, st, TextAnchor::Middle);
    }
    g
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_at_one_height_keep_a_little_free_between_them() {
        let label = Rect::new(0.0, 0.0, 40.0, 12.0);

        assert!(overlaps(&label, &Rect::new(40.5, 0.0, 40.0, 12.0)));
        assert!(!overlaps(&label, &Rect::new(41.0, 0.0, 40.0, 12.0)));
        assert!(!overlaps(&label, &Rect::new(0.0, 12.0, 40.0, 12.0)));
    }
}
