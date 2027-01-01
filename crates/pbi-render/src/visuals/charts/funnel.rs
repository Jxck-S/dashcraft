//! Funnel charts (`funnel`).
//!
//! Sizes, colors and the places of the labels: `docs/VISUALS.md`.
//!
//! Hit ids: `DataPoint{0, category}` (`DataPoint{measure, 0}` for a
//! funnel of measures).

use crate::scene::{
    Color, Group, Paint, PathBuilder, PathNode, Rect, RectNode, Stroke, TextAnchor,
};
use crate::text::TextStyle;

use super::format::{NumberStyle, data_label_in, short_percent_in, shown_value};
use super::labels::{
    DataLabels, baseline_centered, line_height, prefers_white_text, tailor, width,
};
use super::{ChartCtx, DIMMED_OPACITY};

/// Share of a band filled by its bar.
const BAR_FILL: f64 = 0.9;
/// Largest height of a stage.
const MAX_BAND: f64 = 60.0;
/// Stages lower than this have no texts.
const MIN_TEXT_BAND: f64 = 12.0;
/// Margins above and below the stages together, in bands.
const EDGE_BANDS: f64 = 0.1;
/// The same with conversion rates.
const EDGE_BANDS_PERCENT: f64 = 1.4;
/// Height of the conversion rates, in bands, in a funnel with the largest bands.
const PERCENT_BANDS: f64 = 1.5;
/// Share of the height filled by the only stage.
const SINGLE_FILL: f64 = 0.9375;
/// Side margin.
const SIDE: f64 = 5.0;
/// Gap between the category labels and the widest bar.
const LABEL_GAP: f64 = 11.0;
/// Largest share of the width for category labels.
const LABEL_SHARE: f64 = 0.25;
/// Category labels stand this much above the centre of their bar.
const LABEL_LIFT: f64 = 1.24;
/// Gap between a bar and the label beside it.
const OUTSIDE_GAP: f64 = 8.0;
/// Height a label needs beside its text to stand inside its bar.
const INSIDE_ROOM: f64 = 4.0;

/// Heights and places of the stages.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Rows {
    band: f64,
    bar: f64,
    top: f64,
    mark: Option<f64>,
}

impl Rows {
    /// Lays out `n` stages in `height`. `percent_line` is the line height of the conversion
    /// rates, if shown.
    fn new(n: usize, height: f64, percent_line: Option<f64>) -> Self {
        let count = n as f64;
        if let Some(line) = percent_line.filter(|_| n > 1) {
            let room = (height - 2.0 * line).min(MAX_BAND * (count + PERCENT_BANDS));
            let band = room / (count + EDGE_BANDS_PERCENT);
            if band >= MIN_TEXT_BAND {
                let bar = band * BAR_FILL;
                return Self::centred(n, height, band, bar, Some((bar / 2.0).ceil()));
            }
        }
        let room = height.min(MAX_BAND * count);
        if n == 1 {
            return Self::centred(n, height, room, room * SINGLE_FILL, None);
        }
        let band = room / (count + EDGE_BANDS);
        Self::centred(n, height, band, band * BAR_FILL, None)
    }

    /// Stages in the middle of `height`; `mark` is the distance of the conversion-rate lines to
    /// the bars.
    fn centred(n: usize, height: f64, band: f64, bar: f64, mark: Option<f64>) -> Self {
        let bars = (n - 1) as f64 * band + bar;
        Self {
            band,
            bar,
            top: (height - bars) / 2.0,
            mark,
        }
    }
}

/// One funnel stage.
#[derive(Debug, Clone, PartialEq)]
pub struct Stage {
    pub label: String,
    pub value: Option<f64>,
    pub formatted: String,
    pub format_string: Option<String>,
    pub color: Color,
    /// Hit id `(series, index)`.
    pub series: usize,
    pub index: usize,
    pub opacity: f64,
    /// The highlighted value when another visual highlights this one.
    pub highlight: Option<f64>,
    /// Its formatted text (`None` when nothing highlights the chart).
    pub highlight_formatted: Option<String>,
}

/// What a data label shows (`funnelLabelStyle`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LabelContents {
    value: bool,
    of_first: bool,
    of_previous: bool,
}

impl LabelContents {
    fn parse(text: Option<&str>) -> Self {
        let t = text.unwrap_or("Data value").to_ascii_lowercase();
        if t.contains("all") {
            return Self {
                value: true,
                of_first: true,
                of_previous: true,
            };
        }
        let parts = Self {
            value: t.contains("value"),
            of_first: t.contains("first"),
            of_previous: t.contains("previous"),
        };
        if parts.value || parts.of_first || parts.of_previous {
            parts
        } else {
            Self {
                value: true,
                of_first: false,
                of_previous: false,
            }
        }
    }
}

/// The stages of a funnel (see the module docs).
pub fn stages(cc: &ChartCtx<'_>) -> Vec<Stage> {
    let data = cc.data;
    let colors = cc.data_point_colors();
    let resolver = cc.resolver();
    let default = colors.default_color();
    let opacity = cc.selection_opacity();
    if data.category_metas.is_empty() {
        return data
            .series
            .iter()
            .enumerate()
            .map(|(s, series)| Stage {
                label: series.measure_name.clone(),
                value: series.value(0),
                formatted: series.formatted(0).to_owned(),
                format_string: series.format_at(0).map(str::to_owned),
                color: series
                    .conditional_fill(0)
                    .or_else(|| colors.measure_color(&series.query_ref))
                    .or(default)
                    .unwrap_or_else(|| resolver.data_color(0)),
                series: s,
                index: 0,
                opacity: 1.0,
                highlight: series.highlight(0),
                highlight_formatted: series
                    .is_highlighted()
                    .then(|| series.highlight_text(0).to_owned()),
            })
            .collect();
    }
    let Some(series) = data.series.first() else {
        return Vec::new();
    };
    let base = colors
        .measure_color(&series.query_ref)
        .or(default)
        .unwrap_or_else(|| resolver.data_color(0));
    data.categories
        .iter()
        .enumerate()
        .map(|(i, label)| Stage {
            label: label.clone(),
            value: series.value(i),
            formatted: series.formatted(i).to_owned(),
            format_string: series.format_at(i).map(str::to_owned),
            color: colors
                .scoped_color(&data.category_fields(i))
                .or_else(|| series.conditional_fill(i))
                .unwrap_or(base),
            series: 0,
            index: i,
            opacity: opacity
                .as_ref()
                .and_then(|o| o.get(i))
                .copied()
                .unwrap_or(1.0),
            highlight: series.highlight(i),
            highlight_formatted: series
                .is_highlighted()
                .then(|| series.highlight_text(i).to_owned()),
        })
        .collect()
}

/// Renders a funnel chart.
pub fn render(cc: &ChartCtx<'_>) -> Group {
    let mut g = Group::new();
    let stages = stages(cc);
    let area = cc.area;
    if stages.is_empty() || area.is_empty() {
        return g;
    }
    let fonts = cc.fonts();
    let o = cc.objects();
    let cat_show = o.bool("categoryAxis", "show").unwrap_or(true);
    let mut cat_style = o.text_style("categoryAxis", "lightLabel");
    if let Some(c) = o.color("categoryAxis", "labelColor") {
        cat_style.color = c;
    }
    let labels = DataLabels::read_funnel(&cc.props);
    let contents = LabelContents::parse(
        o.text("labels", "funnelLabelStyle")
            .or_else(|| o.text("labels", "labelStyle"))
            .as_deref(),
    );
    let explicit_label_color =
        o.color("labels", "color").is_some() || o.color("labels", "labelColor").is_some();
    let show_pct = o.bool("percentBarLabel", "show").unwrap_or(true);
    let mut pct_style = o.text_style("percentBarLabel", "lightLabel");
    if let Some(c) = o.color("percentBarLabel", "labelColor") {
        pct_style.color = c;
    }
    let first = stages.first().and_then(|s| s.value).filter(|v| *v != 0.0);
    let last = stages.iter().rev().find_map(|s| s.value);
    let n = stages.len();
    let rows = Rows::new(
        n,
        area.height,
        (show_pct && first.is_some()).then(|| line_height(&pct_style).ceil()),
    );
    let texts = rows.band >= MIN_TEXT_BAND;
    let show_categories = cat_show && texts;
    let inner = area.width - 2.0 * SIDE;
    let label_w = if show_categories {
        let widest = stages
            .iter()
            .map(|s| width(fonts, &s.label, &cat_style))
            .fold(0.0, f64::max);
        (widest + LABEL_GAP).min((inner - 2.0 * SIDE) * LABEL_SHARE + 2.0 * SIDE)
    } else {
        0.0
    };
    let plot = Rect::new(
        area.x + SIDE + label_w,
        area.y,
        (inner - label_w).max(1.0),
        area.height,
    );
    let cx = plot.x + plot.width / 2.0;
    let max = stages.iter().filter_map(|s| s.value).fold(0.0, f64::max);
    let bar_w = |v: Option<f64>| match v {
        Some(v) if max > 0.0 => (v / max * plot.width).clamp(0.0, plot.width),
        _ => 0.0,
    };
    let bar_h = rows.bar;
    let bar_y = |k: usize| area.y + rows.top + k as f64 * rows.band;

    let mut ax = Group::new().with_class("pbi-axes");
    if show_categories {
        let room = SIDE + label_w + 1.0;
        for (k, s) in stages.iter().enumerate() {
            let text = tailor(fonts, &s.label, &cat_style, room);
            ax.text(
                area.x,
                baseline_centered(&cat_style, bar_y(k) + bar_h / 2.0 - LABEL_LIFT),
                text,
                cat_style.clone(),
                TextAnchor::Start,
            );
        }
    }
    g.push(ax);

    // Highlighted by another visual: bars dimmed, the highlighted value
    // drawn solid on the same scale, centred, never wider than its bar.
    let highlighted = cc.data.has_highlights();
    let mut bars = Group::new().with_class("pbi-bars");
    for (k, s) in stages.iter().enumerate() {
        let w = bar_w(s.value);
        if w <= 0.0 {
            continue;
        }
        let rect = Rect::new(cx - w / 2.0, bar_y(k), w, bar_h);
        let mut bg = Group::new().with_id(cc.hit(s.series, s.index));
        if s.opacity < 1.0 {
            bg = bg.with_opacity(s.opacity);
        }
        let bar = RectNode::new(rect).fill(Paint::solid(s.color));
        if highlighted {
            let mut dimmed = Group::new().with_opacity(DIMMED_OPACITY);
            dimmed.push(bar);
            bg.push(dimmed);
            let hw = bar_w(s.highlight.filter(|h| h.is_finite())).min(w);
            if hw > 0.0 {
                bg.push(
                    RectNode::new(Rect::new(cx - hw / 2.0, bar_y(k), hw, bar_h))
                        .fill(Paint::solid(s.color)),
                );
            }
        } else {
            bg.push(bar);
        }
        bars.push(bg);
    }
    g.push(bars);

    let culture = cc.culture();
    if labels.show && texts {
        let mut lg = Group::new().with_class("pbi-data-labels");
        let mut previous: Option<f64> = None;
        let mut taken: Option<Rect> = None;
        let lh = line_height(&labels.style).ceil();
        for (k, s) in stages.iter().enumerate() {
            let prev = previous;
            previous = s.value.or(previous);
            let Some(v) = s.value else { continue };
            let text = label_text(s, v, contents, &labels, max, first, prev, culture);
            if text.is_empty() {
                continue;
            }
            let w = bar_w(s.value);
            let tw = width(fonts, &text, &labels.style);
            let cy = bar_y(k) + bar_h / 2.0;
            let outside = labels.position.starts_with("outside");
            let beside = cx + w / 2.0 + OUTSIDE_GAP;
            let spot = Rect::new(beside, cy - lh / 2.0, tw, lh);
            let fits_beside = spot.right() <= area.right()
                && spot.y >= area.y
                && spot.bottom() <= area.bottom()
                && taken.is_none_or(|t| t.intersect(&spot).is_none_or(|r| r.is_empty()));
            let fits_inside = tw + 6.0 <= w && lh + INSIDE_ROOM <= bar_h;
            if v < 0.0 {
                lg.text(
                    cx,
                    baseline_centered(&labels.style, cy),
                    text,
                    labels.style.clone(),
                    TextAnchor::Middle,
                );
            } else if fits_inside && !(outside && fits_beside) {
                let st = if explicit_label_color {
                    labels.style.clone()
                } else {
                    inside_style(&labels.style, s.color)
                };
                let (x, anchor) = if outside {
                    (cx + w / 2.0 - OUTSIDE_GAP, TextAnchor::End)
                } else {
                    (cx, TextAnchor::Middle)
                };
                lg.text(x, baseline_centered(&st, cy), text, st, anchor);
            } else if fits_beside {
                taken = Some(spot);
                lg.text(
                    beside,
                    baseline_centered(&labels.style, cy),
                    text,
                    labels.style.clone(),
                    TextAnchor::Start,
                );
            }
        }
        g.push(lg);
    }

    if let (Some(mark), Some(first_v)) = (rows.mark, first) {
        let mut pg = Group::new().with_class("pbi-conversion-rate");
        let stroke = Stroke::new(
            cc.resolver()
                .named_color("foregroundNeutralTertiary")
                .unwrap_or(Color::rgb(0xB3, 0xB0, 0xAD)),
            1.0,
        );
        let lh = line_height(&pct_style).ceil();
        let first_y = bar_y(0) - mark;
        marked_line(&mut pg, cx, bar_w(Some(first_v)), first_y, mark, &stroke);
        pg.text(
            cx,
            baseline_centered(&pct_style, first_y - mark / 2.0 - lh / 2.0),
            short_percent_in(1.0, 1, culture),
            pct_style.clone(),
            TextAnchor::Middle,
        );
        if let Some(last_v) = last {
            let last_y = bar_y(n - 1) + bar_h + mark;
            marked_line(&mut pg, cx, bar_w(Some(last_v)), last_y, mark, &stroke);
            pg.text(
                cx,
                baseline_centered(&pct_style, last_y + mark / 2.0 + lh / 2.0),
                short_percent_in(last_v / first_v, 1, culture),
                pct_style.clone(),
                TextAnchor::Middle,
            );
        }
        g.push(pg);
    }
    g
}

/// A line `w` wide centred on `cx` at `y`, with end ticks `mark` long (down when positive).
fn marked_line(g: &mut Group, cx: f64, w: f64, y: f64, mark: f64, stroke: &Stroke) {
    let (x0, x1) = (cx - w / 2.0, cx + w / 2.0);
    let mut b = PathBuilder::new();
    b.move_to(x0, y).line_to(x1, y);
    for x in [x0, x1] {
        b.move_to(x, y - mark / 2.0).line_to(x, y + mark / 2.0);
    }
    g.push(PathNode::new(b.build()).stroke(stroke.clone()));
}

#[allow(clippy::too_many_arguments)]
fn label_text(
    s: &Stage,
    v: f64,
    contents: LabelContents,
    labels: &DataLabels,
    max_abs: f64,
    first: Option<f64>,
    previous: Option<f64>,
    culture: &pbi_locale::Culture,
) -> String {
    let mut parts = Vec::new();
    if contents.value
        && let Some((v, text)) = shown_value(
            v,
            &s.formatted,
            s.highlight,
            s.highlight_formatted.as_deref(),
        )
    {
        parts.push(data_label_in(
            v,
            text,
            max_abs,
            &NumberStyle::from_format_in(s.format_string.as_deref(), culture),
            labels.unit,
            labels.precision,
            culture,
        ));
    }
    if contents.of_first
        && let Some(f) = first
    {
        parts.push(short_percent_in(v / f, 1, culture));
    }
    if contents.of_previous {
        match previous.filter(|p| *p != 0.0) {
            Some(p) => parts.push(short_percent_in(v / p, 1, culture)),
            None if previous.is_none() => parts.push(short_percent_in(1.0, 1, culture)),
            None => {}
        }
    }
    parts.retain(|p| !p.is_empty());
    parts.join(" ")
}

fn inside_style(style: &TextStyle, bar: Color) -> TextStyle {
    let mut st = style.clone();
    st.color = if prefers_white_text(bar) {
        Color::WHITE
    } else {
        Color::rgb(0x25, 0x24, 0x23)
    };
    st
}
