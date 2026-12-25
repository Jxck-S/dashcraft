// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! The extended gauge and KPI (`dashcraftGaugeKpi`): one value against its
//! range (minimum, up to three thresholds, maximum, each from a role or the
//! format pane), the range drawn as colour bands, a target marker and the
//! variance from the target or the previous value, in three styles: a
//! radial arc, a linear bullet or a KPI card. With a trend field the value
//! is the latest point's and a sparkline of every point runs along the
//! foot. With a `multiples` field, a grid of gauges, one per value.
//!
//! Roles: `trend` and `multiples` (columns); `value`, `target`, `min`,
//! `max`, `threshold1` … `threshold3`, `previous` (measures). At most 1,000
//! rows and 36 multiples; values beyond ±1e15 are not read. Formatting:
//! `gauge` (`style`, `compareTo`, `lowerIsBetter`, `showTrend`, `ticks`,
//! `needle`), `range` (`min`, `max`, `target`, `threshold1` …
//! `threshold3`), `colors` (`value`, `target`, `band1` … `band4`, `good`,
//! `bad`, `trend`), `labels` (`fontSize`).

use std::f64::consts::PI;

use crate::dataview::{BLANK_LABEL, CellValue};
use crate::scene::{Color, Group, Paint, Rect, Stroke, TextAnchor, Transform};
use crate::text::TextStyle;

use super::super::charts::scale::nice_domain;
use super::{Kit, dot, key, mix, polygon, polyline, value};

/// Most rows (trend points) read.
pub const MAX_ROWS: usize = 1000;
/// Most small multiples drawn.
pub const MAX_CELLS: usize = 36;
/// Most sparkline points drawn as dots (beyond, only the latest).
pub const MAX_DOTS: usize = 60;
/// Values beyond this size are not read.
pub const MAX_ABS: f64 = 1e15;
const GAP: f64 = 8.0;
const PAD: f64 = 4.0;

/// The gauge's style.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Arc,
    Bullet,
    Kpi,
}

/// What one gauge reads from its rows.
#[derive(Debug, Clone, Default)]
pub struct Inputs {
    /// The value of each trend point in order (the last is the value).
    pub points: Vec<f64>,
    pub target: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub thresholds: Vec<f64>,
    pub previous: Option<f64>,
}

/// One gauge's numbers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reading {
    pub points: Vec<f64>,
    pub value: f64,
    pub target: Option<f64>,
    pub min: f64,
    pub max: f64,
    /// The bands' edges: the minimum, the thresholds inside the range, the
    /// maximum.
    pub edges: Vec<f64>,
    /// What the value is compared with, and whether it is the target.
    pub reference: Option<(f64, bool)>,
}

impl Reading {
    /// Where `v` is between the minimum (0) and the maximum (1).
    pub fn frac(&self, v: f64) -> f64 {
        let f = (v - self.min) / (self.max - self.min);
        if f.is_finite() {
            f.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
}

/// The numbers of a gauge: the latest point is the value; without a
/// maximum above the minimum, the maximum is a round number over the
/// value, thresholds and target; the reference is the previous value when
/// asked for (or without a target), else the target.
pub fn reading(i: &Inputs, compare_previous: bool) -> Option<Reading> {
    let ok = |v: &f64| v.is_finite() && v.abs() <= MAX_ABS;
    let points: Vec<f64> = i.points.iter().copied().filter(ok).collect();
    let value = *points.last()?;
    let target = i.target.filter(ok);
    let min = i.min.filter(ok).unwrap_or(0.0);
    let given: Vec<f64> = i.thresholds.iter().copied().filter(ok).collect();
    let max = match i.max.filter(ok) {
        Some(m) if m > min => m,
        _ => {
            let hi = given
                .iter()
                .copied()
                .chain(target)
                .fold(value.max(min), f64::max);
            let (_, nice) = nice_domain(min, hi, 4);
            if nice.is_finite() && nice > min {
                nice
            } else if hi > min {
                hi
            } else {
                min + 1.0
            }
        }
    };
    let mut ts: Vec<f64> = given.into_iter().filter(|t| *t > min && *t < max).collect();
    ts.sort_by(f64::total_cmp);
    ts.dedup();
    let mut edges = vec![min];
    edges.extend(ts);
    edges.push(max);
    let previous = i.previous.filter(ok).or_else(|| {
        points
            .len()
            .checked_sub(2)
            .and_then(|j| points.get(j))
            .copied()
    });
    let reference = match (compare_previous, previous, target) {
        (true, Some(p), _) => Some((p, false)),
        (_, _, Some(t)) => Some((t, true)),
        (_, Some(p), None) => Some((p, false)),
        _ => None,
    };
    Some(Reading {
        points,
        value,
        target,
        min,
        max,
        edges,
        reference,
    })
}

/// The grid of `n` cells in a `w`×`h` visual: its columns, each cell's
/// width and height (the columns that give the largest of a cell's width
/// and 1.5 times its height, whichever is smaller).
pub fn grid(n: usize, w: f64, h: f64) -> (usize, f64, f64) {
    let size = |c: usize| {
        let r = n.max(1).div_ceil(c.max(1));
        (
            (w - GAP * (c as f64 - 1.0)) / c as f64,
            (h - GAP * (r as f64 - 1.0)) / r as f64,
        )
    };
    let mut best = (1, f64::NEG_INFINITY);
    for c in 1..=n.clamp(1, MAX_CELLS) {
        let (cw, ch) = size(c);
        let s = cw.min(ch * 1.5);
        if s > best.1 {
            best = (c, s);
        }
    }
    let (cw, ch) = size(best.0);
    (best.0, cw, ch)
}

/// Where a ray from (`cx`, `cy`) along (`dx`, `dy`) leaves the boxes it
/// crosses: the largest exit distance, 0 when it crosses none.
fn ray_exit(cx: f64, cy: f64, dx: f64, dy: f64, boxes: &[(f64, f64, f64, f64)]) -> f64 {
    let slab = |p: f64, d: f64, a: f64, b: f64| -> Option<(f64, f64)> {
        if d.abs() < 1e-12 {
            return (a <= p && p <= b).then_some((f64::NEG_INFINITY, f64::INFINITY));
        }
        let (t1, t2) = ((a - p) / d, (b - p) / d);
        Some((t1.min(t2), t1.max(t2)))
    };
    let mut far: f64 = 0.0;
    for &(x0, y0, x1, y1) in boxes {
        let (Some(sx), Some(sy)) = (slab(cx, dx, x0, x1), slab(cy, dy, y0, y1)) else {
            continue;
        };
        let (t0, t1) = (sx.0.max(sy.0).max(0.0), sx.1.min(sy.1));
        if t1 >= t0 {
            far = far.max(t1);
        }
    }
    far
}

/// A point of the half circle at fraction `f` (0 at the left end).
fn on_arc(cx: f64, cy: f64, r: f64, f: f64) -> (f64, f64) {
    let t = PI * (1.0 - f);
    (cx + r * t.cos(), cy - r * t.sin())
}

/// A ring sector of the half circle from fraction `f0` to `f1` between
/// radii `r0` and `r1`.
fn sector(cx: f64, cy: f64, r0: f64, r1: f64, f0: f64, f1: f64) -> Vec<(f64, f64)> {
    let n = ((f1 - f0).abs() * 48.0).ceil().clamp(1.0, 48.0) as usize;
    let at = |j: usize| f0 + (f1 - f0) * j as f64 / n as f64;
    let mut pts: Vec<(f64, f64)> = (0..=n).map(|j| on_arc(cx, cy, r1, at(j))).collect();
    pts.extend((0..=n).rev().map(|j| on_arc(cx, cy, r0, at(j))));
    pts
}

/// How every gauge of the visual is drawn.
struct Look {
    style: Style,
    value_fill: Color,
    target: Color,
    bands: [Color; 4],
    band_set: [bool; 4],
    track: Color,
    good: Color,
    bad: Color,
    trend: Option<Color>,
    lower: bool,
    show_trend: bool,
    ticks: bool,
    needle: bool,
    value_pt: Option<f64>,
    scale: TextStyle,
    name: TextStyle,
    col: Option<usize>,
}

impl Look {
    /// The bands' colours, worst to best (flipped when lower is better).
    fn bands(&self, k: &Kit<'_>, n: usize) -> Vec<Color> {
        let [bad, mid, good, best] = self.bands;
        let picks: &[Color] = match n {
            0 | 1 => &[],
            2 => &[bad, good],
            3 => &[bad, mid, good],
            _ => &[bad, mid, good, best],
        };
        if picks.is_empty() {
            return vec![if self.band_set[0] { bad } else { self.track }];
        }
        (0..n)
            .map(|j| {
                let i = if self.lower { n - 1 - j } else { j };
                let base = picks.get(i).copied().unwrap_or(self.track);
                let set = self.band_set.get(j).copied().unwrap_or(false);
                if set {
                    self.bands.get(j).copied().unwrap_or(base)
                } else {
                    mix(base, k.bg(), 0.62)
                }
            })
            .collect()
    }
}

/// Texts of one gauge.
struct Texts {
    value: String,
    min: String,
    max: String,
    ticks: Vec<(f64, String)>,
    /// The variance with less and less of it: the whole line, without its
    /// words, the difference alone.
    var: Vec<String>,
    var_good: bool,
    reference: String,
}

fn bold(mut s: TextStyle, weight: u16) -> TextStyle {
    s.weight = weight;
    s
}

fn texts(k: &Kit<'_>, l: &Look, r: &Reading) -> Texts {
    let f = |v: f64| k.label(v, v.abs(), l.col);
    let mut var = Vec::new();
    let mut reference = String::new();
    let mut var_good = true;
    if let Some((rf, is_target)) = r.reference {
        let diff = r.value - rf;
        let d = f(diff);
        let d = if diff > 0.0 && !d.starts_with(['+', '-']) {
            format!("+{d}")
        } else {
            d
        };
        let bare = if rf != 0.0 {
            let p = diff / rf.abs() * 100.0;
            format!("{d} ({}{p:.1}%)", if p > 0.0 { "+" } else { "" })
        } else {
            d.clone()
        };
        let word = if is_target { "target" } else { "previous" };
        var = vec![format!("{bare} vs {word}"), bare, d];
        var_good = if l.lower { diff <= 0.0 } else { diff >= 0.0 };
        reference = format!(
            "{}: {}",
            if is_target { "Target" } else { "Previous" },
            f(rf)
        );
    }
    let n = r.edges.len();
    Texts {
        value: f(r.value),
        min: f(r.min),
        max: f(r.max),
        ticks: r
            .edges
            .iter()
            .take(n.saturating_sub(1))
            .skip(1)
            .map(|t| (*t, f(*t)))
            .collect(),
        var,
        var_good,
        reference,
    }
}

/// The sparkline in the box (`x0`, `y0`)–(`x1`, `y1`).
fn spark(g: &mut Group, l: &Look, r: &Reading, x0: f64, y0: f64, x1: f64, y1: f64) {
    let n = r.points.len();
    let lo = r.points.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = r.points.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let xs = |i: usize| {
        if n <= 1 {
            (x0 + x1) / 2.0
        } else {
            x0 + (x1 - x0) * i as f64 / (n - 1) as f64
        }
    };
    let ys = |v: f64| {
        if hi > lo {
            y1 - (v - lo) / (hi - lo) * (y1 - y0)
        } else {
            (y0 + y1) / 2.0
        }
    };
    let ink = l.trend.unwrap_or(l.value_fill);
    let pts: Vec<(f64, f64)> = r
        .points
        .iter()
        .enumerate()
        .map(|(i, v)| (xs(i), ys(*v)))
        .collect();
    polyline(g, &pts, Stroke::new(ink, 1.5));
    let from = if n <= MAX_DOTS { 0 } else { n - 1 };
    for (i, (x, y)) in pts.iter().enumerate().skip(from) {
        let rad = if i + 1 == n { 3.0 } else { 2.0 };
        dot(g, *x, *y, rad, Some(Paint::solid(ink)), None);
    }
}

fn arc_style(k: &Kit<'_>, g: &mut Group, l: &Look, r: &Reading, t: &Texts, w: f64, h: f64) {
    let ss = l.scale.line_height();
    let trend = l.show_trend && r.points.len() >= 2;
    let trend_h = if trend && h >= 120.0 {
        (h * 0.22).min(40.0)
    } else {
        0.0
    };
    let ah = h - 2.0 * PAD - if trend_h > 0.0 { trend_h + 6.0 } else { 0.0 } - (ss + 6.0);
    let mut big_r = ((w - 2.0 * PAD) / 2.0 - 4.0).min(ah - 4.0);
    let ticks = l.ticks && !t.ticks.is_empty();
    let side = t
        .ticks
        .iter()
        .map(|x| k.tw(&x.1, &l.scale))
        .fold(0.0, f64::max)
        + 6.0;
    let with_r = ((w - 2.0 * PAD) / 2.0 - 4.0 - side).min(ah - 4.0 - (ss + 6.0));
    let tick_texts = ticks && with_r >= 16.0;
    if tick_texts {
        big_r = with_r;
    }
    if big_r.is_nan() || big_r < 16.0 {
        let vs = bold(
            k.style(
                l.value_pt.unwrap_or_else(|| (h * 0.22).clamp(8.0, 21.0)),
                k.fg(),
            ),
            700,
        );
        let s = k.fit(&t.value, &vs, w - 2.0 * PAD);
        k.text_mid(g, w / 2.0, h / 2.0, s, &vs, TextAnchor::Middle);
        return;
    }
    let cx = w / 2.0;
    let above = 4.0 + if tick_texts { ss + 6.0 } else { 0.0 };
    // centred in the height left by the trend
    let spare = (ah - above - big_r - 4.0).max(0.0) / 2.0;
    let cy = PAD + spare + above + big_r;
    let thick = big_r * 0.26;
    for (j, fill) in l
        .bands(k, r.edges.len().saturating_sub(1))
        .iter()
        .enumerate()
    {
        let (Some(a), Some(b)) = (r.edges.get(j), r.edges.get(j + 1)) else {
            continue;
        };
        let pts = sector(cx, cy, big_r - thick, big_r, r.frac(*a), r.frac(*b));
        polygon(g, &pts, Some(Paint::solid(*fill)), None);
    }
    let fv = r.frac(r.value);
    if fv > 0.0 {
        let pts = sector(cx, cy, big_r - thick * 0.8, big_r - thick * 0.2, 0.0, fv);
        polygon(g, &pts, Some(Paint::solid(l.value_fill)), None);
    }
    if ticks {
        let mut placed: Vec<(f64, f64, f64, f64)> = Vec::new();
        for (v, label) in &t.ticks {
            let a = on_arc(cx, cy, big_r - thick, r.frac(*v));
            let b = on_arc(cx, cy, big_r + 4.0, r.frac(*v));
            g.line(a.0, a.1, b.0, b.1, Stroke::new(k.fg2(), 1.5));
            if !tick_texts {
                continue;
            }
            let tw = k.tw(label, &l.scale);
            let th = PI * (1.0 - r.frac(*v));
            let (s, c) = th.sin_cos();
            let px = cx + (big_r + 6.0) * c + c * tw / 2.0;
            let py = cy - (big_r + 6.0) * s - s * ss / 2.0;
            let bx = (px - tw / 2.0, py - ss / 2.0, px + tw / 2.0, py + ss / 2.0);
            if placed
                .iter()
                .any(|p| bx.0 < p.2 && p.0 < bx.2 && bx.1 < p.3 && p.1 < bx.3)
            {
                continue;
            }
            placed.push(bx);
            k.text_mid(g, px, py, label.clone(), &l.scale, TextAnchor::Middle);
        }
    }
    if let Some(tv) = r.target {
        let a = on_arc(cx, cy, big_r - thick - 3.0, r.frac(tv));
        let b = on_arc(cx, cy, big_r + 3.0, r.frac(tv));
        g.line(a.0, a.1, b.0, b.1, Stroke::new(l.target, 2.0));
    }
    let ly = cy + 4.0 + ss / 2.0;
    let inside = |x: f64, s: &str| {
        let half = k.tw(s, &l.scale) / 2.0;
        x.clamp(PAD + half, (w - PAD - half).max(PAD + half))
    };
    let min_x = inside(cx - big_r + thick / 2.0, &t.min);
    let max_x = inside(cx + big_r - thick / 2.0, &t.max);
    let inner = big_r - thick;
    let vs = bold(
        k.style(
            l.value_pt
                .unwrap_or_else(|| (big_r * 0.22).clamp(9.0, 30.0)),
            k.fg(),
        ),
        700,
    );
    let vh = vs.line_height();
    let vy = cy - inner * 0.35;
    let s = k.fit(&t.value, &vs, 2.0 * inner - 8.0);
    let gap =
        (cx - min_x - k.tw(&t.min, &l.scale) / 2.0).min(max_x - k.tw(&t.max, &l.scale) / 2.0 - cx);
    let var_styles = [bold(k.style(10.0, k.fg()), 600), bold(l.scale.clone(), 600)];
    let var_y = |st: &TextStyle| vy + vh / 2.0 + 3.0 + st.line_height() / 2.0;
    let room = |st: &TextStyle| {
        let r = 2.0 * inner - 8.0;
        if var_y(st) + st.line_height() / 2.0 > ly - ss / 2.0 {
            r.min(2.0 * gap - 8.0)
        } else {
            r
        }
    };
    let pick = t
        .var
        .iter()
        .flat_map(|v| var_styles.iter().map(move |st| (v, st)))
        .find(|(v, st)| !v.is_empty() && k.tw(v, st) <= room(st));
    if l.needle {
        let mut boxes = Vec::new();
        if !s.is_empty() {
            let sw = k.tw(&s, &vs) / 2.0;
            boxes.push((cx - sw, vy - vh / 2.0, cx + sw, vy + vh / 2.0));
        }
        if let Some((v, st)) = pick {
            let (hw, y, lh) = (k.tw(v, st) / 2.0, var_y(st), st.line_height());
            boxes.push((cx - hw, y - lh / 2.0, cx + hw, y + lh / 2.0));
        }
        let th = PI * (1.0 - fv);
        let (sn, cs) = th.sin_cos();
        let hw = (big_r * 0.035).clamp(2.0, 6.0);
        let from = ray_exit(cx, cy, cs, -sn, &boxes);
        let from = if from > 0.0 { from + hw + 2.0 } else { 0.0 };
        let to = big_r - 1.0;
        if to - from >= 6.0 {
            let (bx, by) = (cx + from * cs, cy - from * sn);
            let pts = [
                (bx + hw * sn, by + hw * cs),
                (cx + to * cs, cy - to * sn),
                (bx - hw * sn, by - hw * cs),
            ];
            polygon(g, &pts, Some(Paint::solid(k.fg())), None);
            dot(g, bx, by, hw, Some(Paint::solid(k.fg())), None);
        }
    }
    k.text_mid(g, min_x, ly, t.min.clone(), &l.scale, TextAnchor::Middle);
    k.text_mid(g, max_x, ly, t.max.clone(), &l.scale, TextAnchor::Middle);
    k.text_mid(g, cx, vy, s, &vs, TextAnchor::Middle);
    if let Some((v, st)) = pick {
        let mut st = st.clone();
        st.color = if t.var_good { l.good } else { l.bad };
        k.text_mid(g, cx, var_y(&st), v.clone(), &st, TextAnchor::Middle);
    }
    if trend_h > 0.0 {
        spark(
            g,
            l,
            r,
            PAD + 4.0,
            h - PAD - trend_h,
            w - PAD - 4.0,
            h - PAD - 4.0,
        );
    }
}

fn bullet_style(k: &Kit<'_>, g: &mut Group, l: &Look, r: &Reading, t: &Texts, w: f64, h: f64) {
    let ss = l.scale.line_height();
    let vs = bold(
        k.style(
            l.value_pt.unwrap_or_else(|| (h * 0.15).clamp(9.0, 22.0)),
            k.fg(),
        ),
        700,
    );
    let vh = vs.line_height();
    let hy = PAD + vh / 2.0 + 2.0;
    let s = k.fit(&t.value, &vs, (w - 2.0 * PAD) * 0.6);
    let room = w - 2.0 * PAD - k.tw(&s, &vs) - 12.0;
    k.text_mid(g, PAD + 2.0, hy, s, &vs, TextAnchor::Start);
    let mut var_style = bold(k.style(10.0, k.fg()), 600);
    var_style.color = if t.var_good { l.good } else { l.bad };
    if let Some(v) = t.var.first() {
        let v = k.fit(v, &var_style, room);
        k.text_mid(g, w - PAD - 2.0, hy, v, &var_style, TextAnchor::End);
    }
    let trend = l.show_trend && r.points.len() >= 2;
    let trend_h = if trend && h >= 120.0 {
        (h * 0.22).min(36.0)
    } else {
        0.0
    };
    let by0 = PAD + vh + 10.0;
    let avail = h - by0 - PAD - (ss + 8.0) - if trend_h > 0.0 { trend_h + 6.0 } else { 0.0 };
    let bh = avail.clamp(0.0, 40.0);
    let (bx0, bx1) = (PAD + 2.0, w - PAD - 2.0);
    let bw = bx1 - bx0;
    if bh >= 6.0 && bw >= 20.0 {
        let x_of = |x: f64| bx0 + r.frac(x) * bw;
        for (j, fill) in l
            .bands(k, r.edges.len().saturating_sub(1))
            .iter()
            .enumerate()
        {
            let (Some(e0), Some(e1)) = (r.edges.get(j), r.edges.get(j + 1)) else {
                continue;
            };
            let a = x_of(*e0);
            g.rect(
                Rect::new(a, by0, x_of(*e1) - a, bh),
                Some(Paint::solid(*fill)),
                None,
            );
        }
        let vbh = bh * 0.42;
        let fv = r.frac(r.value);
        if fv > 0.0 {
            let rect = Rect::new(bx0, by0 + (bh - vbh) / 2.0, fv * bw, vbh);
            g.rect(rect, Some(Paint::solid(l.value_fill)), None);
        }
        if let Some(tv) = r.target {
            let tx = x_of(tv);
            g.line(
                tx,
                by0 - 3.0,
                tx,
                by0 + bh + 3.0,
                Stroke::new(l.target, 2.0),
            );
        }
        let ly = by0 + bh + 4.0 + ss / 2.0;
        let min = k.fit(&t.min, &l.scale, bw / 2.0 - 4.0);
        let max = k.fit(&t.max, &l.scale, bw / 2.0 - 4.0);
        k.text_mid(g, bx0, ly, min, &l.scale, TextAnchor::Start);
        k.text_mid(g, bx1, ly, max, &l.scale, TextAnchor::End);
    }
    if trend_h > 0.0 {
        spark(
            g,
            l,
            r,
            PAD + 4.0,
            h - PAD - trend_h,
            w - PAD - 4.0,
            h - PAD - 4.0,
        );
    }
}

fn kpi_style(k: &Kit<'_>, g: &mut Group, l: &Look, r: &Reading, t: &Texts, w: f64, h: f64) {
    let rs = l.scale.line_height();
    let trend = l.show_trend && r.points.len() >= 2;
    let mut trend_h = if trend && h >= 80.0 {
        (h * 0.3).min(60.0)
    } else {
        0.0
    };
    let area_of = |t: f64| h - 2.0 * PAD - if t > 0.0 { t + 6.0 } else { 0.0 };
    let vpt = l
        .value_pt
        .unwrap_or_else(|| ((area_of(trend_h) * 0.42).min(w * 0.16) * 0.75).clamp(9.0, 36.0));
    let vs = bold(k.style(vpt, k.fg()), 700);
    let vh = vs.line_height();
    let mut var_style = bold(k.style(10.0, k.fg()), 600);
    var_style.color = if t.var_good { l.good } else { l.bad };
    let nh = var_style.line_height();
    let (mut show_var, mut show_ref) = (!t.var.is_empty(), !t.reference.is_empty());
    let block_of = |var: bool, rf: bool| {
        vh + if var { nh + 6.0 } else { 0.0 } + if rf { rs + 4.0 } else { 0.0 }
    };
    if trend_h > 0.0 && block_of(show_var, show_ref) > area_of(trend_h) {
        trend_h = h - 2.0 * PAD - 6.0 - block_of(show_var, show_ref);
        if trend_h < 16.0 {
            trend_h = 0.0;
        }
    }
    let area = area_of(trend_h);
    if block_of(show_var, show_ref) > area {
        show_ref = false;
    }
    if block_of(show_var, show_ref) > area {
        show_var = false;
    }
    let mut y = PAD + ((area - block_of(show_var, show_ref)) / 2.0).max(0.0);
    let cx = w / 2.0;
    let s = k.fit(&t.value, &vs, w - 2.0 * PAD);
    k.text_mid(g, cx, y + vh / 2.0, s, &vs, TextAnchor::Middle);
    y += vh;
    if show_var {
        let v = t
            .var
            .iter()
            .find(|v| k.tw(v, &var_style) <= w - 2.0 * PAD)
            .cloned()
            .unwrap_or_else(|| {
                k.fit(
                    t.var.first().map_or("", String::as_str),
                    &var_style,
                    w - 2.0 * PAD,
                )
            });
        k.text_mid(g, cx, y + 6.0 + nh / 2.0, v, &var_style, TextAnchor::Middle);
        y += nh + 6.0;
    }
    if show_ref {
        let rt = k.fit(&t.reference, &l.scale, w - 2.0 * PAD);
        k.text_mid(g, cx, y + 4.0 + rs / 2.0, rt, &l.scale, TextAnchor::Middle);
    }
    if trend_h > 0.0 {
        spark(
            g,
            l,
            r,
            PAD + 6.0,
            h - PAD - trend_h,
            w - PAD - 6.0,
            h - PAD - 4.0,
        );
    }
}

fn draw_one(k: &Kit<'_>, g: &mut Group, l: &Look, r: &Reading, w: f64, h: f64) {
    let t = texts(k, l, r);
    match l.style {
        Style::Arc => arc_style(k, g, l, r, &t, w, h),
        Style::Bullet => bullet_style(k, g, l, r, &t, w, h),
        Style::Kpi => kpi_style(k, g, l, r, &t, w, h),
    }
}

pub(super) fn draw(k: &Kit<'_>, g: &mut Group) -> bool {
    let Some(vc) = k.col("value") else {
        return false;
    };
    let roles = |name: &str| k.col(name);
    let (tc, minc, maxc, pc, mc) = (
        roles("target"),
        roles("min"),
        roles("max"),
        roles("previous"),
        roles("multiples"),
    );
    let thc = [
        roles("threshold1"),
        roles("threshold2"),
        roles("threshold3"),
    ];
    let rows: Vec<_> = k.rows(MAX_ROWS).collect();
    // the rows of each multiple, in the order first seen
    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
    match mc {
        Some(m) => {
            for (i, r) in rows.iter().enumerate() {
                let mut name = key(r, Some(m));
                if name.is_empty() {
                    name = BLANK_LABEL.to_owned();
                }
                match groups.iter().position(|x| x.0 == name) {
                    Some(p) => {
                        if let Some(x) = groups.get_mut(p) {
                            x.1.push(i);
                        }
                    }
                    None if groups.len() < MAX_CELLS => groups.push((name, vec![i])),
                    None => {}
                }
            }
        }
        None => groups.push((String::new(), (0..rows.len()).collect())),
    }
    let opt = |obj: &str, prop: &str| k.opt(obj, prop);
    let compare_previous = k.word("gauge", "compareTo") == "previous";
    let readings: Vec<(String, Reading)> = groups
        .into_iter()
        .filter_map(|(name, idx)| {
            let with_value: Vec<&&[CellValue]> = idx
                .iter()
                .filter_map(|i| rows.get(*i))
                .filter(|r| value(r, Some(vc)).is_some())
                .collect();
            let last = with_value.last()?;
            let at = |c: Option<usize>, prop: &str| value(last, c).or_else(|| opt("range", prop));
            let inputs = Inputs {
                points: with_value
                    .iter()
                    .filter_map(|r| value(r, Some(vc)))
                    .collect(),
                target: at(tc, "target"),
                min: at(minc, "min"),
                max: at(maxc, "max"),
                thresholds: thc
                    .iter()
                    .enumerate()
                    .filter_map(|(j, c)| at(*c, &format!("threshold{}", j + 1)))
                    .collect(),
                previous: value(last, pc),
            };
            reading(&inputs, compare_previous).map(|r| (name, r))
        })
        .collect();
    if readings.is_empty() {
        return false;
    }
    let style = match k.word("gauge", "style").as_str() {
        "bullet" => Style::Bullet,
        "kpi" => Style::Kpi,
        _ => Style::Arc,
    };
    let band = |j: usize| k.o.color("colors", &format!("band{}", j + 1));
    let good = k.named("good", Color::rgb(0x1A, 0xAB, 0x40));
    let bad = k.named("bad", Color::rgb(0xD6, 0x45, 0x54));
    let neutral = k.named("neutral", Color::rgb(0xD9, 0xB3, 0x00));
    let defaults = [bad, neutral, good, mix(good, k.fg(), 0.3)];
    let look = Look {
        style,
        value_fill: k.color("colors", "value", k.data_color(0)),
        target: k.color("colors", "target", k.fg()),
        bands: [0, 1, 2, 3].map(|j| band(j).unwrap_or(defaults[j])),
        band_set: [0, 1, 2, 3].map(|j| band(j).is_some()),
        track: k.neutral(),
        good: k.color("colors", "good", good),
        bad: k.color("colors", "bad", bad),
        trend: k.o.color("colors", "trend"),
        lower: k.flag("gauge", "lowerIsBetter", false),
        show_trend: k.flag("gauge", "showTrend", true),
        ticks: k.flag("gauge", "ticks", false),
        needle: k.flag("gauge", "needle", false),
        value_pt: k.opt("labels", "fontSize").map(|v| v.clamp(6.0, 60.0)),
        scale: k.axis_style(),
        name: k.style(10.0, k.fg()),
        col: Some(vc),
    };
    if mc.is_none() {
        if let Some((_, r)) = readings.first() {
            draw_one(k, g, &look, r, k.w, k.h);
        }
        return true;
    }
    let (cols, cw, ch) = grid(readings.len(), k.w, k.h);
    if !(cw >= 8.0 && ch >= 8.0) {
        return true;
    }
    let nh = look.name.line_height() + 2.0;
    for (i, (name, r)) in readings.iter().enumerate() {
        let (c, row) = (i % cols, i / cols);
        let (x, y) = (c as f64 * (cw + GAP), row as f64 * (ch + GAP));
        let mut cell = Group::new().with_transform(Transform::translate(x, y));
        let title = k.fit(name, &look.name, cw - 2.0 * PAD);
        k.text_mid(
            &mut cell,
            cw / 2.0,
            nh / 2.0,
            title,
            &look.name,
            TextAnchor::Middle,
        );
        let mut body = Group::new().with_transform(Transform::translate(0.0, nh));
        draw_one(k, &mut body, &look, r, cw, ch - nh);
        cell.push(body);
        g.push(cell);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readings_take_the_latest_point_and_a_round_maximum() {
        let i = Inputs {
            points: vec![40.0, 55.0, 62.0],
            target: Some(70.0),
            thresholds: vec![30.0, 60.0, f64::NAN],
            ..Inputs::default()
        };
        let Some(r) = reading(&i, false) else {
            panic!("no reading");
        };
        assert_eq!(r.value, 62.0);
        assert_eq!((r.min, r.max), (0.0, 80.0));
        assert_eq!(r.edges, vec![0.0, 30.0, 60.0, 80.0]);
        assert_eq!(r.reference, Some((70.0, true)));
        assert_eq!(
            reading(&i, true).and_then(|r| r.reference),
            Some((55.0, false))
        );
        assert_eq!(r.frac(100.0), 1.0);
        assert!(reading(&Inputs::default(), false).is_none());
    }

    #[test]
    fn odd_ranges_stay_finite() {
        let i = Inputs {
            points: vec![-5.0],
            min: Some(10.0),
            max: Some(10.0),
            ..Inputs::default()
        };
        let r = reading(&i, false);
        assert!(
            r.as_ref()
                .is_some_and(|r| r.max > r.min && r.frac(r.value) == 0.0)
        );
        let huge = Inputs {
            points: vec![1e300],
            ..Inputs::default()
        };
        assert!(reading(&huge, false).is_none());
    }

    #[test]
    fn grids_fit_the_cells() {
        assert_eq!(grid(1, 300.0, 200.0).0, 1);
        let (cols, cw, ch) = grid(6, 600.0, 200.0);
        assert_eq!(cols, 3);
        assert!(cw > 0.0 && ch > 0.0);
        assert_eq!(grid(4, 400.0, 400.0).0, 2);
    }

    #[test]
    fn rays_leave_the_boxes() {
        assert_eq!(ray_exit(0.0, 0.0, 1.0, 0.0, &[(-5.0, -1.0, 5.0, 1.0)]), 5.0);
        assert_eq!(
            ray_exit(0.0, 0.0, 0.0, -1.0, &[(10.0, 10.0, 12.0, 12.0)]),
            0.0
        );
    }
}
