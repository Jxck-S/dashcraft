//! Analytics lines: `referenceLine` / `y1AxisReferenceLine` (a constant, or
//! the average, sum, lowest, highest or median of a measure's points) and
//! `trend` (least squares over the points).

use serde_json::Value as Json;

use crate::scene::{Color, Group, Rect, Stroke};
use crate::theme::ThemeResolver;

use super::ChartCtx;
use super::cartesian::Layout;
use super::scale::LinearScale;

/// Objects that hold reference lines.
const REFERENCE_OBJECTS: [&str; 2] = ["referenceLine", "y1AxisReferenceLine"];
/// Default transparency of a reference line (percent).
const REFERENCE_TRANSPARENCY: f64 = 50.0;

/// Strokes of dashed and dotted lines, whatever their width.
pub fn dash(style: &str) -> Vec<f64> {
    match style.to_ascii_lowercase().as_str() {
        "dashed" => vec![5.0, 5.0],
        "dotted" => vec![0.0, 5.0],
        _ => Vec::new(),
    }
}

/// A line at a fixed value.
#[derive(Debug)]
struct ReferenceLine {
    value: f64,
    stroke: Stroke,
}

/// The lines of a chart, found before its axes so that they fit.
#[derive(Debug)]
pub struct Analytics {
    lines: Vec<ReferenceLine>,
    across: Vec<ReferenceLine>,
    trend: Option<Stroke>,
}

/// Line style, color and transparency of an analytics line, with defaults.
fn stroke(
    resolver: &ThemeResolver,
    props: &Json,
    (style, color, transparency): (&str, Color, f64),
) -> Stroke {
    let number = |p: &str| props.get(p).and_then(crate::theme::value::as_number);
    let color = props
        .get("lineColor")
        .and_then(|c| resolver.color(c))
        .unwrap_or(color);
    let style = props
        .get("style")
        .and_then(crate::theme::value::as_text)
        .unwrap_or_else(|| style.to_owned());
    let width = number("width")
        .filter(|w| *w > 0.0)
        .unwrap_or(3.0)
        .min(20.0);
    let transparency = number("transparency").unwrap_or(transparency);
    Stroke::new(color, width)
        .with_opacity(1.0 - transparency.clamp(0.0, 100.0) / 100.0)
        .with_dash(dash(&style))
}

/// `show` is on unless it is set to off.
fn shown(props: &Json) -> bool {
    props.get("show").and_then(crate::theme::value::as_bool) != Some(false)
}

/// Value of a reference line: a literal or an aggregate of a measure's points.
fn line_value(cc: &ChartCtx<'_>, value: &Json) -> Option<f64> {
    if let Some(v) = crate::theme::value::as_number(value) {
        return Some(v);
    }
    let value = value.get("expr").unwrap_or(value);
    let aggregation = value.get("Aggregation")?;
    let name = aggregation
        .pointer("/Expression/SelectRef/ExpressionName")?
        .as_str()?;
    let mut points: Vec<f64> = cc
        .data
        .series
        .iter()
        .filter(|s| s.query_ref == name)
        .flat_map(|s| s.values.iter().flatten().copied())
        .collect();
    aggregate(aggregation.get("Function")?.as_i64()?, &mut points)
}

/// Applies a PBIR aggregate function (0 sum, 1 average, 3 min, 4 max, 6 median) to the points.
fn aggregate(function: i64, points: &mut [f64]) -> Option<f64> {
    if points.is_empty() {
        return None;
    }
    let n = points.len();
    let sum: f64 = points.iter().sum();
    match function {
        0 => Some(sum),
        1 => Some(sum / n as f64),
        3 => points.iter().copied().reduce(f64::min),
        4 => points.iter().copied().reduce(f64::max),
        6 => {
            points.sort_by(f64::total_cmp);
            let (low, high) = (points.get((n - 1) / 2)?, points.get(n / 2)?);
            Some(f64::midpoint(*low, *high))
        }
        _ => None,
    }
}

/// Slope and intercept of the best line through `points`.
fn least_squares(points: &[(f64, f64)]) -> Option<(f64, f64)> {
    let n = points.len() as f64;
    let mean = |f: fn(&(f64, f64)) -> f64| points.iter().map(f).sum::<f64>() / n;
    let (mx, my) = (mean(|p| p.0), mean(|p| p.1));
    let spread: f64 = points.iter().map(|p| (p.0 - mx).powi(2)).sum();
    if points.len() < 2 || spread <= 0.0 {
        return None;
    }
    let slope = points.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum::<f64>() / spread;
    Some((my - slope * mx, slope))
}

/// `domain` widened to show every line.
fn reach(lines: &[ReferenceLine], domain: (f64, f64)) -> (f64, f64) {
    let values = lines.iter().map(|l| l.value);
    values.fold(domain, |(lo, hi), v| (lo.min(v), hi.max(v)))
}

/// Draws reference lines across the plot.
fn draw_lines(
    g: &mut Group,
    lines: &[ReferenceLine],
    plot: Rect,
    scale: &LinearScale,
    upright: bool,
) {
    let mut out = Group::new().with_class("pbi-analytics");
    for line in lines {
        let at = scale.map(line.value);
        let stroke = line.stroke.clone();
        if upright && at >= plot.x - 0.5 && at <= plot.right() + 0.5 {
            out.line(at, plot.y, at, plot.bottom(), stroke);
        } else if !upright && at >= plot.y - 0.5 && at <= plot.bottom() + 0.5 {
            out.line(plot.x, at, plot.right(), at, stroke);
        }
    }
    if !out.is_empty() {
        g.push(out);
    }
}

impl Analytics {
    /// Reads the analytics lines of a chart.
    pub fn read(cc: &ChartCtx<'_>) -> Self {
        let objects = &cc.visual.visual.objects;
        let resolver = cc.resolver();
        let read = |object: &str| -> Vec<ReferenceLine> {
            pbi_pbir::objects::entries(objects, object)
                .filter(|(props, _)| shown(props))
                .filter_map(|(props, _)| {
                    let value = match props.get("value") {
                        Some(value) => line_value(cc, value)?,
                        None if object == "referenceLine" => return None,
                        None => 0.0,
                    };
                    let ink = resolver.data_color(0);
                    let look = ("dashed", ink, REFERENCE_TRANSPARENCY);
                    value.is_finite().then(|| ReferenceLine {
                        value,
                        stroke: stroke(resolver, props, look),
                    })
                })
                .collect()
        };
        let lines = REFERENCE_OBJECTS.iter().flat_map(|o| read(o)).collect();
        let across = read("xAxisReferenceLine");
        let trend = pbi_pbir::objects::entries(objects, "trend")
            .find(|(props, _)| {
                props.get("show").and_then(crate::theme::value::as_bool) == Some(true)
            })
            .map(|(props, _)| stroke(resolver, props, ("dashed", Color::BLACK, 0.0)));
        Self {
            lines,
            across,
            trend,
        }
    }

    /// `domain` with room for the reference lines.
    pub fn widen(&self, domain: (f64, f64)) -> (f64, f64) {
        reach(&self.lines, domain)
    }

    /// `domain` of the X axis of a scatter chart with room for its reference lines.
    pub fn widen_across(&self, domain: (f64, f64)) -> (f64, f64) {
        reach(&self.across, domain)
    }

    /// Draws the lines at a value of the value axis, upright for horizontal bars.
    pub fn draw_values(&self, g: &mut Group, plot: Rect, scale: &LinearScale, upright: bool) {
        draw_lines(g, &self.lines, plot, scale, upright);
    }

    /// Draws the lines at a value of the X axis of a scatter chart.
    pub fn draw_across(&self, g: &mut Group, plot: Rect, scale: &LinearScale) {
        draw_lines(g, &self.across, plot, scale, true);
    }

    /// Draws the lines behind the data.
    pub fn draw(&self, cc: &ChartCtx<'_>, layout: &Layout, g: &mut Group) {
        self.draw_values(g, layout.plot, &layout.y.scale, false);
        let mut out = Group::new().with_class("pbi-analytics");
        if let Some(stroke) = &self.trend {
            let points: Vec<(f64, f64)> = cc
                .data
                .series
                .iter()
                .filter(|s| !s.secondary)
                .flat_map(|s| {
                    (0..cc.data.len()).filter_map(|i| Some((layout.x.center(cc, i)?, s.value(i)?)))
                })
                .collect();
            if let Some((intercept, slope)) = least_squares(&points) {
                let first = points.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
                let last = points.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
                let (first, last) = (first.max(layout.plot.x), last.min(layout.plot.right()));
                let y = |x: f64| layout.y.scale.map(intercept + slope * x);
                let (from, to) = (y(first), y(last));
                let high = (layout.plot.y, layout.plot.bottom());
                if first < last
                    && let Some((a, b)) = super::line::seen_part(from, to, high)
                {
                    let at = |t: f64| (first + (last - first) * t, from + (to - from) * t);
                    let ((x1, y1), (x2, y2)) = (at(a), at(b));
                    out.line(x1, y1, x2, y2, stroke.clone());
                }
            }
        }
        if !out.is_empty() {
            g.push(out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reference_line_aggregates_the_points_of_its_measure() {
        let points = [4.0, 1.0, 7.0, 2.0];
        let of = |function| aggregate(function, &mut points.clone());

        assert_eq!(of(0), Some(14.0));
        assert_eq!(of(1), Some(3.5));
        assert_eq!(of(3), Some(1.0));
        assert_eq!(of(4), Some(7.0));
        assert_eq!(of(6), Some(3.0));
        assert_eq!(of(99), None);
        assert_eq!(aggregate(1, &mut []), None);
    }

    #[test]
    fn a_trend_line_is_the_least_squares_line() {
        let (intercept, slope) =
            least_squares(&[(1.0, 2.0), (2.0, 4.0), (3.0, 5.0), (4.0, 9.0)]).unwrap();

        assert!((slope - 2.2).abs() < 1e-9);
        assert!((intercept + 0.5).abs() < 1e-9);
        assert!(least_squares(&[(1.0, 2.0)]).is_none());
    }
}
