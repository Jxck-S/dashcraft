//! Radial gauges (`gauge`).
//!
//! Roles: `Y` (the value), `MinValue`, `MaxValue`, `TargetValue`
//! (`Tooltips` are ignored); the query has no category, so each role is
//! one cell. Missing bounds come from `axis.min` / `axis.max` /
//! `axis.target`, else Power BI's defaults: the minimum is 0 and the
//! maximum is double the value (the value sits half-way; for a negative
//! value the range is `[2 × value, 0]`), or 100% for a percentage up to that.
//!
//! Drawing, as in the service:
//!
//! - a 180° arc (outer radius as large as the box allows, inner radius 70%
//!   of it) in the theme's `backgroundLight`, filled from the minimum to the
//!   value in `dataPoint.fill` (else `defaultColor`, else `dataColors[0]`);
//! - the target as a needle across the arc (`dataPoint.target`, default the
//!   theme foreground) labelled outside the arc (`target`: `show`,
//!   `color`, font, `labelDisplayUnits`, `labelPrecision`);
//! - the minimum and maximum under the arc ends, or beside them on its
//!   bottom line where that leaves room for a larger arc (`labels`: `show`,
//!   `color`, font, display units, precision);
//! - the value in the middle (`calloutValue`: `show`, `color`, `fontSize`,
//!   `fontFamily`, `labelDisplayUnits`, `labelPrecision`; the secondary
//!   colour and a light narrow font, whatever the theme's `callout` class),
//!   sized to the inner radius unless a size is set, then shrunk to fit.
//!
//! Numbers share one display unit (Auto: from the largest of the value,
//! bounds and target) and keep the decimals of the value's format string
//! (`184.21K`, `0.00K`, `368.42K` for a `#,0.00` measure).
//!
//! Hit id: the arc is `DataPoint{series of Y, 0}` (tooltip only: a gauge
//! has no category to cross-filter by).

use crate::dataview::DataView;
use crate::scene::{
    Color, Group, Paint, PathBuilder, PathData, PathNode, Stroke, TextAnchor, Transform,
};
use crate::text::TextStyle;

use super::ChartCtx;
use super::format::{DisplayUnit, NumberStyle, data_label_in, percent_in};
use super::labels::{ascent, line_height, tailor, width};

/// Inner radius as a share of the outer radius.
pub const INNER_RATIO: f64 = 0.7;
/// Color of the unfilled part of the arc in a theme without `backgroundLight`.
pub const TRACK_COLOR: Color = Color::rgb(0xF3, 0xF2, 0xF1);
/// Gap between the arc and a label beside it.
const LABEL_GAP: f64 = 5.0;
/// Gap under the arc when its bounds stand beside it.
const BOTTOM_GAP: f64 = 5.0;
/// Room under the bounds when they stand below the arc.
const UNDER_DEPTH: f64 = 5.2;
/// Gap between the arc and the bounds below it.
const UNDER_GAP: f64 = 4.5;
/// Whole numbers below this are written in full, without a display unit.
const WHOLE_BELOW: f64 = 10_000.0;
/// Gap between the arc and the target label beside it.
const TARGET_ROOM: f64 = 11.0;
/// Height a target label at the top needs above the arc.
const TARGET_RISE: f64 = 31.4;
/// Target labels stay at least this far above the ends of the arc.
const TARGET_BASE: f64 = 10.5;
/// Gauges with a smaller radius are not drawn.
const LEAST_RADIUS: f64 = 4.0;
/// Size of the value, as a share of the inner radius.
const CALLOUT_RATIO: f64 = 0.522;
/// Width of the narrow font of the value relative to the one drawn.
const CALLOUT_WIDTH: f64 = 0.79;
/// Distance from the ends of the arc up to the value's baseline, in font sizes.
const CALLOUT_DEPTH: f64 = 0.163;
/// Arc start and sweep (degrees clockwise from 12 o'clock).
const START_DEG: f64 = 270.0;
const SWEEP_DEG: f64 = 180.0;

/// A number with its DataView text (empty for formatting constants).
#[derive(Debug, Clone, PartialEq)]
pub struct GaugeNumber {
    pub value: f64,
    pub formatted: String,
}

/// The resolved inputs of a gauge.
#[derive(Debug, Clone, PartialEq)]
pub struct GaugeData {
    pub value: Option<GaugeNumber>,
    pub min: GaugeNumber,
    pub max: GaugeNumber,
    pub target: Option<GaugeNumber>,
    pub format_string: Option<String>,
    /// Hit id series (the `Y` column among [`super::ChartData::series`]).
    pub series: usize,
}

impl GaugeData {
    /// Fill fraction of the arc (0–1).
    pub fn fraction(&self, v: f64) -> f64 {
        let span = self.max.value - self.min.value;
        if !(span.is_finite() && span > 0.0) || !v.is_finite() {
            return 0.0;
        }
        ((v - self.min.value) / span).clamp(0.0, 1.0)
    }
}

fn has_role(dv: &DataView, meta_idx: usize, roles: &[&str]) -> bool {
    dv.meta(meta_idx)
        .is_some_and(|m| m.roles.iter().any(|r| roles.contains(&r.as_str())))
}

/// Row-0 cell of the first value column bound to one of `roles`.
fn role_number(dv: &DataView, roles: &[&str]) -> Option<(GaugeNumber, usize)> {
    let cat = dv.categorical.as_ref()?;
    let (k, vc) = cat
        .values
        .iter()
        .enumerate()
        .find(|(_, vc)| has_role(dv, vc.meta_idx, roles))?;
    let cell = vc.values.first()?;
    let v = cell
        .raw
        .is_numeric()
        .then(|| cell.raw.as_f64())
        .flatten()
        .filter(|v| v.is_finite())?;
    Some((
        GaugeNumber {
            value: v,
            formatted: cell.formatted.clone(),
        },
        k,
    ))
}

fn constant(v: f64) -> GaugeNumber {
    GaugeNumber {
        value: v,
        formatted: String::new(),
    }
}

/// Reads the gauge's value, bounds and target (see the module docs).
pub fn gauge_data(cc: &ChartCtx<'_>) -> Option<GaugeData> {
    let dv = cc.dataview()?;
    let cat = dv.categorical.as_ref()?;
    let bounds = ["MinValue", "MaxValue", "TargetValue", "Tooltips"];
    let y_column = cat
        .values
        .iter()
        .position(|vc| has_role(dv, vc.meta_idx, &["Y", "Values"]))
        .or_else(|| {
            cat.values
                .iter()
                .position(|vc| !has_role(dv, vc.meta_idx, &bounds))
        })?;
    let y = cat.values.get(y_column)?;
    let value = y.values.first().and_then(|cell| {
        let v = cell.raw.as_f64().filter(|v| v.is_finite())?;
        cell.raw.is_numeric().then(|| GaugeNumber {
            value: v,
            formatted: cell.formatted.clone(),
        })
    });
    let format_string = dv.meta(y.meta_idx).and_then(|m| m.format_string.clone());
    let o = cc.objects();
    let axis = |prop: &str| o.number("axis", prop).filter(|v| v.is_finite());
    let v = value.as_ref().map_or(0.0, |n| n.value);
    let twice = if (2.0 * v).is_finite() { 2.0 * v } else { v };
    let percent = NumberStyle::from_format_in(format_string.as_deref(), cc.culture()).percent;
    let top = if percent && v > 0.0 && v <= 1.0 {
        1.0
    } else {
        twice.max(0.0)
    };
    let min = role_number(dv, &["MinValue"])
        .map(|(n, _)| n)
        .or_else(|| axis("min").map(constant))
        .unwrap_or_else(|| constant(if v < 0.0 { twice } else { 0.0 }));
    let mut max = role_number(dv, &["MaxValue"])
        .map(|(n, _)| n)
        .or_else(|| axis("max").map(constant))
        .unwrap_or_else(|| constant(top));
    let ordered = max.value.is_finite() && max.value > min.value;
    if !ordered {
        let span = if v > min.value {
            2.0 * (v - min.value)
        } else {
            0.0
        };
        let span = if span.is_finite() && span > 0.0 {
            span
        } else {
            min.value.abs().max(1.0)
        };
        max = constant(min.value + span);
    }
    let target = role_number(dv, &["TargetValue"])
        .map(|(n, _)| n)
        .or_else(|| axis("target").map(constant))
        .filter(|t| t.value >= min.value && t.value <= max.value);
    let series = cc
        .data
        .series
        .iter()
        .position(|s| s.column == y_column)
        .unwrap_or(cc.data.series.len());
    Some(GaugeData {
        value,
        min,
        max,
        target,
        format_string,
        series,
    })
}

/// Decimals of the first section of a format string (`#,0.00` → 2),
/// `None` without one.
pub fn format_decimals(format: Option<&str>) -> Option<usize> {
    let fmt = format.map(str::trim).filter(|f| !f.is_empty())?;
    match fmt.to_ascii_lowercase().as_str() {
        "percent" | "currency" | "fixed" | "standard" => return Some(2),
        "general number" | "g" => return None,
        _ => {}
    }
    let mut in_quotes = false;
    let mut escaped = false;
    let mut seen_digit = false;
    let mut decimals: Option<usize> = None;
    for c in fmt.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' => escaped = true,
            '"' => in_quotes = !in_quotes,
            _ if in_quotes => {}
            ';' => break,
            '0' | '#' => match decimals.as_mut() {
                Some(d) => *d += 1,
                None => seen_digit = true,
            },
            '.' if decimals.is_none() => decimals = Some(0),
            _ if decimals.is_some_and(|d| d > 0) => break,
            _ => {}
        }
    }
    (seen_digit || decimals.is_some()).then(|| decimals.unwrap_or(0))
}

/// Number formatting shared by the callout, bounds and target labels.
struct Formatter {
    style: NumberStyle,
    decimals: Option<usize>,
    max_abs: f64,
    culture: &'static pbi_locale::Culture,
}

impl Formatter {
    /// Text of a number; whole numbers under [`WHOLE_BELOW`] have no display unit.
    fn whole_text(
        &self,
        n: &GaugeNumber,
        unit: Option<DisplayUnit>,
        precision: Option<usize>,
    ) -> String {
        let whole = precision.or(self.decimals) == Some(0) && n.value.abs() < WHOLE_BELOW;
        self.text(n, unit.or(whole.then_some(DisplayUnit::NONE)), precision)
    }

    fn text(&self, n: &GaugeNumber, unit: Option<DisplayUnit>, precision: Option<usize>) -> String {
        let precision = precision.or(self.decimals);
        if self.style.percent {
            return if n.formatted.is_empty() {
                percent_in(n.value, precision.unwrap_or(0), self.culture)
            } else {
                n.formatted.clone()
            };
        }
        let unit = unit.unwrap_or_else(|| DisplayUnit::auto(self.max_abs));
        data_label_in(
            n.value,
            &n.formatted,
            self.max_abs,
            &self.style,
            Some(unit),
            precision,
            self.culture,
        )
    }
}

/// `labelDisplayUnits` / `labelPrecision` of an object.
fn units(cc: &ChartCtx<'_>, object: &str) -> (Option<DisplayUnit>, Option<usize>) {
    let o = cc.objects();
    (
        DisplayUnit::from_setting(o.number(object, "labelDisplayUnits")),
        o.number(object, "labelPrecision")
            .filter(|p| *p >= 0.0)
            .map(|p| p.min(10.0) as usize),
    )
}

fn label_style(cc: &ChartCtx<'_>, object: &str) -> TextStyle {
    let o = cc.objects();
    let mut style = o.text_style(object, "largeLightLabel");
    if let Some(c) = o.color(object, "labelColor") {
        style.color = c;
    }
    style
}

/// Renders a gauge.
pub fn render(cc: &ChartCtx<'_>) -> Group {
    let mut g = Group::new();
    let area = cc.area;
    let Some(gd) = gauge_data(cc) else {
        return g;
    };
    if area.is_empty() {
        return g;
    }
    let fonts = cc.fonts();
    let o = cc.objects();
    let resolver = cc.resolver();
    let max_abs = [
        Some(gd.min.value),
        Some(gd.max.value),
        gd.value.as_ref().map(|n| n.value),
        gd.target.as_ref().map(|n| n.value),
    ]
    .into_iter()
    .flatten()
    .map(f64::abs)
    .fold(0.0, f64::max);
    let culture = cc.culture();
    let fmt = Formatter {
        style: NumberStyle::from_format_in(gd.format_string.as_deref(), culture),
        decimals: format_decimals(gd.format_string.as_deref()).or((max_abs >= 1000.0).then_some(2)),
        max_abs,
        culture,
    };
    let show_bounds = o.bool("labels", "show").unwrap_or(true);
    let bounds_style = label_style(cc, "labels");
    let show_target_label = o.bool("target", "show").unwrap_or(true);
    let target_style = label_style(cc, "target");
    let (b_unit, b_prec) = units(cc, "labels");
    let (t_unit, t_prec) = units(cc, "target");
    let target_text = gd
        .target
        .as_ref()
        .filter(|_| show_target_label)
        .filter(|t| {
            let rise = (180.0 * gd.fraction(t.value)).to_radians().sin();
            area.height - BOTTOM_GAP - TARGET_RISE * rise * rise >= LEAST_RADIUS
        })
        .map(|t| {
            let text = fmt.whole_text(t, t_unit, t_prec);
            tailor(fonts, &text, &target_style, area.width / 2.0 - TARGET_ROOM)
        });

    let bounds_in = |room: f64| {
        [&gd.min, &gd.max].map(|n| {
            let text = tailor(fonts, &fmt.text(n, b_unit, b_prec), &bounds_style, room);
            show_bounds.then_some(text).filter(|t| !t.is_empty())
        })
    };
    let bounds = bounds_in(area.width * 0.25);
    let [left, right] = bounds.each_ref().map(|text| {
        text.as_ref()
            .map_or(0.0, |t| width(fonts, t, &bounds_style) + LABEL_GAP)
    });
    let line = line_height(&bounds_style);
    let depth = UNDER_GAP + UNDER_DEPTH + line;
    let labelled = left > 0.0 || right > 0.0;
    let margin = if labelled { LABEL_GAP } else { 0.0 };
    let target = gd.target.as_ref().zip(target_text.as_ref()).map(|(t, s)| {
        let (rise, aside) = (180.0 * gd.fraction(t.value)).to_radians().sin_cos();
        (rise, aside, width(fonts, s, &target_style) + TARGET_ROOM)
    });
    let lift = |r: f64| {
        target.map_or(0.0, |(rise, _, _)| {
            (r * rise + TARGET_RISE * rise * rise - r).max(0.0)
        })
    };
    let radius = |sides: [f64; 2], height: f64| {
        let mut r = ((area.width - sides[0] - sides[1]) / 2.0).min(height);
        if let Some((rise, aside, room)) = target {
            let other = if aside > 0.0 { sides[1] } else { sides[0] };
            r = r.min((area.width - other - room) / (1.0 + aside.abs()));
            if rise > 0.0 {
                r = r.min((height - TARGET_RISE * rise * rise) / rise);
            }
        }
        r
    };
    let beside_sides = [left + margin, right + margin];
    let level = area.height - if labelled { BOTTOM_GAP } else { 0.0 };
    let beside = radius(beside_sides, level);
    let below = radius([0.0; 2], area.height - depth);
    let under = labelled && below > beside;
    let bounds = if under {
        bounds_in(area.width * 0.5)
    } else {
        bounds
    };
    let (r, height, shift) = if under {
        (below, area.height - depth, 0.0)
    } else {
        (beside, level, (left - right) / 2.0)
    };
    if r < LEAST_RADIUS {
        return g;
    }
    let inner = r * INNER_RATIO;
    let middle = area.x + area.width / 2.0 + shift;
    let cx = match target {
        Some((_, aside, room)) if aside > 0.0 => middle.max(area.x + r * aside + room),
        Some((_, aside, room)) => middle.min(area.right() + r * aside - room),
        None => middle,
    };
    let cy = area.y + height - (height - r - lift(r)) / 2.0;
    let at = |radius: f64, deg: f64| {
        let (s, c) = deg.to_radians().sin_cos();
        (cx + radius * s, cy - radius * c)
    };

    let fill = cc
        .data_point_colors()
        .default_color()
        .or_else(|| o.color("dataPoint", "fill"))
        .unwrap_or_else(|| resolver.data_color(0));
    let track = resolver
        .named_color("backgroundLight")
        .unwrap_or(TRACK_COLOR);
    let mut arc = Group::new().with_id(cc.hit(gd.series, 0));
    if let Some(op) = cc
        .selection_opacity()
        .and_then(|o| o.first().copied())
        .filter(|o| *o < 1.0)
    {
        arc = arc.with_opacity(op);
    }
    arc.push(
        PathNode::new(PathData::pie_slice(
            cx,
            cy,
            r,
            inner,
            START_DEG,
            START_DEG + SWEEP_DEG,
        ))
        .fill(Paint::solid(track)),
    );
    if let Some(v) = &gd.value {
        let sweep = SWEEP_DEG * gd.fraction(v.value);
        if sweep > 0.0 {
            arc.push(
                PathNode::new(PathData::pie_slice(
                    cx,
                    cy,
                    r,
                    inner,
                    START_DEG,
                    START_DEG + sweep,
                ))
                .fill(Paint::solid(fill)),
            );
        }
    }
    g.push(arc.with_class("pbi-gauge-arc"));

    let mut lg = Group::new().with_class("pbi-data-labels");
    if let Some(t) = &gd.target {
        let deg = START_DEG + SWEEP_DEG * gd.fraction(t.value);
        let color = o
            .color("dataPoint", "target")
            .unwrap_or_else(|| resolver.foreground());
        let (x0, y0) = at(inner, deg);
        let (x1, y1) = at(r, deg);
        let mut b = PathBuilder::new();
        b.move_to(x0, y0).line_to(x1, y1);
        let mut needle = Group::new().with_class("pbi-gauge-target");
        needle.push(PathNode::new(b.build()).stroke(Stroke::new(color, 2.0)));
        g.push(needle);
        if let Some(text) = &target_text {
            let (x, wanted) = at(r + LABEL_GAP, deg);
            let y = wanted.min(cy - TARGET_BASE);
            let anchor = if gd.fraction(t.value) > 0.5 {
                TextAnchor::Start
            } else {
                TextAnchor::End
            };
            let room = match anchor {
                TextAnchor::Start => area.right() - x,
                _ => x - area.x,
            };
            let text = tailor(fonts, text, &target_style, room);
            if y < wanted {
                let mut b = PathBuilder::new();
                b.move_to(x1, y1).line_to(x, y);
                let line = Stroke::new(target_style.color, 1.0);
                lg.push(PathNode::new(b.build()).stroke(line));
            }
            lg.text(x, y, text, target_style.clone(), anchor);
        }
    }
    let (away, base, anchors) = if under {
        let base = cy + UNDER_GAP + ascent(&bounds_style);
        (r, base, [TextAnchor::Start, TextAnchor::End])
    } else {
        (r + LABEL_GAP, cy, [TextAnchor::End, TextAnchor::Start])
    };
    for ((text, side), anchor) in bounds.into_iter().zip([-1.0, 1.0]).zip(anchors) {
        if let Some(text) = text {
            lg.text(cx + side * away, base, text, bounds_style.clone(), anchor);
        }
    }
    if o.bool("calloutValue", "show").unwrap_or(true) {
        let text = match &gd.value {
            Some(v) => {
                let (unit, prec) = units(cc, "calloutValue");
                fmt.whole_text(v, unit, prec)
            }
            None => crate::dataview::BLANK_LABEL.to_owned(),
        };
        let mut style = o.text_style("calloutValue", "largeLightLabel");
        let narrow = o.text("calloutValue", "fontFamily").is_none();
        if narrow {
            style.family = "Segoe UI Light".to_owned();
        }
        if let Some(c) = o.color("calloutValue", "labelColor") {
            style.color = c;
        }
        let squeeze = if narrow { CALLOUT_WIDTH } else { 1.0 };
        if o.number("calloutValue", "fontSize").is_none() {
            style.size_pt = (inner * CALLOUT_RATIO * 0.75).clamp(6.0, 200.0);
        }
        let max_w = inner * 1.7 / squeeze;
        while style.size_pt > 6.0
            && (width(fonts, &text, &style) > max_w || ascent(&style) > inner * 0.85)
        {
            style.size_pt = (style.size_pt * 0.9).max(6.0);
        }
        let text = tailor(fonts, &text, &style, max_w);
        let y = cy - style.size_pt / 0.75 * CALLOUT_DEPTH;
        let mut value = Group::new().with_transform(
            Transform::translate(cx, 0.0)
                .then(&Transform::scale(squeeze, 1.0))
                .then(&Transform::translate(-cx, 0.0)),
        );
        value.text(cx, y, text, style, TextAnchor::Middle);
        lg.push(value);
    }
    g.push(lg);
    g
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimals_of_format_strings() {
        assert_eq!(format_decimals(Some("#,0.00")), Some(2));
        assert_eq!(format_decimals(Some("0")), Some(0));
        assert_eq!(format_decimals(Some("0.0%;-0.0%;0.0%")), Some(1));
        assert_eq!(format_decimals(Some("\\$#,0.000 \"units\"")), Some(3));
        assert_eq!(format_decimals(Some("Percent")), Some(2));
        assert_eq!(format_decimals(None), None);
        assert_eq!(format_decimals(Some("General Number")), None);
    }
}
