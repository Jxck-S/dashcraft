// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! The box plot (`dashcraftBoxPlot`): for each category, the distribution
//! of a measure over the members of the `sample` field: quartiles (linear
//! interpolation between order statistics), whiskers to the furthest values
//! within 1.5 IQR of the box, the values beyond as outliers, and the mean;
//! optionally notched, as violins (a kernel density) and horizontal.
//!
//! Roles: `category` (a column, one box per value; one box without it),
//! `sample` (a column; the query has one row per category and sample) and
//! `value` (a measure). At most 100 boxes and 500 outliers per box.
//! Formatting: `box` (`mean`, `outliers`, `horizontal`, `notch`,
//! `violin`), `colors` (`fill`, `median`, `mean`, `outliers`, `grid`),
//! `axis` (`start`, `end`, `gridlines`, `title`).

use crate::scene::{Color, Group, Paint, Rect, Stroke, TextAnchor};

use super::super::charts::labels::rotated_text;
use super::{Kit, dot, kde, label, polygon, quantile, sort_floats, value};

/// Most boxes drawn.
pub const MAX_BOXES: usize = 100;
/// Most outliers drawn per box.
pub const MAX_OUTLIERS: usize = 500;
/// Points along each side of a violin.
const VIOLIN_POINTS: usize = 32;
/// Most rows read.
const MAX_ROWS: usize = 30_000;

/// One box's statistics.
#[derive(Debug, Clone, PartialEq)]
pub struct Stats {
    pub n: usize,
    pub min: f64,
    pub q1: f64,
    pub median: f64,
    pub q3: f64,
    pub max: f64,
    /// The whiskers' ends: the furthest values within 1.5 IQR of the box.
    pub low: f64,
    pub high: f64,
    pub mean: f64,
    pub outliers: Vec<f64>,
}

/// The statistics of `vals` (any order; finite values), `None` when empty.
pub fn stats(vals: &[f64]) -> Option<Stats> {
    let mut s: Vec<f64> = vals.iter().copied().filter(|v| v.is_finite()).collect();
    sort_floats(&mut s);
    let (&min, &max) = (s.first()?, s.last()?);
    let q1 = quantile(&s, 0.25);
    let median = quantile(&s, 0.5);
    let q3 = quantile(&s, 0.75);
    let iqr = q3 - q1;
    let (lf, hf) = (q1 - 1.5 * iqr, q3 + 1.5 * iqr);
    let low = s.iter().copied().find(|v| *v >= lf).unwrap_or(min);
    let high = s.iter().rev().copied().find(|v| *v <= hf).unwrap_or(max);
    // the mean of huge values without overflowing
    let n = s.len() as f64;
    let mean = s.iter().map(|v| v / n).sum::<f64>();
    let outliers = s.iter().copied().filter(|v| *v < lf || *v > hf).collect();
    Some(Stats {
        n: s.len(),
        min,
        q1,
        median,
        q3,
        max,
        low,
        high,
        mean,
        outliers,
    })
}

pub(super) fn draw(k: &Kit<'_>, g: &mut Group) -> bool {
    let Some(vc) = k.col("value") else {
        return false;
    };
    let cat = k.col("category");
    // the boxes in the order of their first row
    let mut boxes: Vec<(String, Vec<f64>)> = Vec::new();
    for row in k.rows(MAX_ROWS) {
        let Some(v) = value(row, Some(vc)) else {
            continue;
        };
        let name = cat.map(|c| label(row, Some(c))).unwrap_or_default();
        match boxes.iter().position(|(n, _)| *n == name) {
            Some(i) => {
                if let Some((_, vals)) = boxes.get_mut(i) {
                    vals.push(v);
                }
            }
            None if boxes.len() < MAX_BOXES => boxes.push((name, vec![v])),
            None => {}
        }
    }
    let boxes: Vec<(String, Stats, Vec<f64>)> = boxes
        .into_iter()
        .filter_map(|(n, v)| stats(&v).map(|s| (n, s, v)))
        .collect();
    if boxes.is_empty() {
        return false;
    }
    let fill = k.color("colors", "fill", k.data_color(0));
    let median_c = k.color("colors", "median", fill);
    let mean_c = k.color("colors", "mean", k.fg());
    let out_c = k.color("colors", "outliers", fill);
    let show_mean = k.flag("box", "mean", true);
    let show_out = k.flag("box", "outliers", true);
    let horizontal = k.flag("box", "horizontal", false);
    let notch = k.flag("box", "notch", false);
    let violin = k.flag("box", "violin", false);
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for (_, s, _) in &boxes {
        let mut extend = |v: f64| {
            lo = lo.min(v);
            hi = hi.max(v);
        };
        extend(s.low);
        extend(s.high);
        if violin {
            extend(s.min);
            extend(s.max);
        }
        if show_mean {
            extend(s.mean);
        }
        if show_out {
            s.outliers
                .iter()
                .take(MAX_OUTLIERS)
                .for_each(|v| extend(*v));
        }
    }
    let ax = k.axis_style();
    let lh = ax.line_height();
    let title = if k.flag("axis", "title", false) {
        k.name(Some(vc))
    } else {
        String::new()
    };
    let th = if title.is_empty() { 0.0 } else { lh + 4.0 };
    let range = (k.opt("axis", "start"), k.opt("axis", "end"));
    let name_style = k.style(9.0, k.fg2());
    let plot = if horizontal {
        let lw = if cat.is_some() {
            boxes
                .iter()
                .map(|(n, _, _)| k.tw(n, &name_style))
                .fold(0.0, f64::max)
                .min((k.w - 8.0) * 0.4)
                + 6.0
        } else {
            0.0
        };
        let left = 4.0 + lw;
        let bottom = k.h - 4.0 - lh - 4.0 - th;
        Rect::new(left, 4.0, k.w - 12.0 - left, bottom - 4.0)
    } else {
        let top = 4.0 + lh / 2.0;
        let bottom = k.h - 4.0 - if cat.is_some() { lh + 4.0 } else { 0.0 };
        let probe = k.axis(lo, hi, bottom - top, false, range, Some(vc));
        let left = 4.0 + th + k.tick_width(&probe) + 6.0;
        Rect::new(left, top, k.w - 4.0 - left, bottom - top)
    };
    if plot.width < 8.0 || plot.height < 8.0 {
        return true;
    }
    let grid = k.flag("axis", "gridlines", true).then(|| k.grid("colors"));
    let axis = k.axis(
        lo,
        hi,
        if horizontal { plot.width } else { plot.height },
        horizontal,
        range,
        Some(vc),
    );
    let scale = if horizontal {
        k.x_axis(g, &axis, plot, grid.as_ref())
    } else {
        k.y_axis(g, &axis, plot, grid.as_ref())
    };
    // the point at value `v` and `u` across the value axis
    let pt = |v: f64, u: f64| -> (f64, f64) {
        let p = scale.map(v);
        if horizontal { (p, u) } else { (u, p) }
    };
    let mut body = Group::new().with_clip(crate::scene::Clip::rect(plot));
    let seg = |body: &mut Group, v1: f64, u1: f64, v2: f64, u2: f64, color: Color, width: f64| {
        let (a, b) = (pt(v1, u1), pt(v2, u2));
        if [a.0, a.1, b.0, b.1].iter().all(|v| v.is_finite()) {
            body.line(a.0, a.1, b.0, b.1, Stroke::new(color, width));
        }
    };
    let count = boxes.len() as f64;
    let step = if horizontal { plot.height } else { plot.width } / count;
    let vw = (step * 0.8).min(96.0);
    let bw = if violin {
        vw / 4.0
    } else {
        (step * 0.5).min(48.0)
    };
    for (i, (_, s, values)) in boxes.iter().enumerate() {
        let c = if horizontal { plot.y } else { plot.x } + step * (i as f64 + 0.5);
        if violin {
            let weighted: Vec<(f64, f64)> = values.iter().map(|v| (*v, 1.0)).collect();
            if let Some(ds) = kde(&weighted, s.min, s.max, VIOLIN_POINTS) {
                let most = ds.iter().copied().fold(0.0, f64::max);
                if most > 0.0 {
                    let last = (VIOLIN_POINTS - 1) as f64;
                    let at = |j: usize| s.min + (s.max - s.min) * j as f64 / last;
                    let half = |y: f64| y / most * vw / 2.0;
                    let mut pts: Vec<(f64, f64)> = ds
                        .iter()
                        .enumerate()
                        .map(|(j, y)| pt(at(j), c - half(*y)))
                        .collect();
                    pts.extend(
                        ds.iter()
                            .enumerate()
                            .rev()
                            .map(|(j, y)| pt(at(j), c + half(*y))),
                    );
                    polygon(
                        &mut body,
                        &pts,
                        Some(Paint::new(fill, 0.2)),
                        Some(Stroke::new(fill, 1.0)),
                    );
                }
            }
        }
        seg(&mut body, s.low, c, s.q1, c, fill, 1.0);
        seg(&mut body, s.q3, c, s.high, c, fill, 1.0);
        seg(
            &mut body,
            s.low,
            c - bw / 4.0,
            s.low,
            c + bw / 4.0,
            fill,
            1.0,
        );
        seg(
            &mut body,
            s.high,
            c - bw / 4.0,
            s.high,
            c + bw / 4.0,
            fill,
            1.0,
        );
        let (a, b) = (c - bw / 2.0, c + bw / 2.0);
        let half = if notch { bw / 4.0 } else { bw / 2.0 };
        let outline = if notch {
            // narrowing to half the width at the median, over median ± 1.58 IQR / √n
            let nd = 1.58 * (s.q3 - s.q1) / (s.n as f64).sqrt();
            let (n_lo, n_hi) = ((s.median - nd).max(s.q1), (s.median + nd).min(s.q3));
            let (na, nb) = (c - bw / 4.0, c + bw / 4.0);
            vec![
                pt(s.q1, a),
                pt(n_lo, a),
                pt(s.median, na),
                pt(n_hi, a),
                pt(s.q3, a),
                pt(s.q3, b),
                pt(n_hi, b),
                pt(s.median, nb),
                pt(n_lo, b),
                pt(s.q1, b),
            ]
        } else {
            vec![pt(s.q1, a), pt(s.q3, a), pt(s.q3, b), pt(s.q1, b)]
        };
        polygon(
            &mut body,
            &outline,
            Some(Paint::new(fill, 0.3)),
            Some(Stroke::new(fill, 1.0)),
        );
        seg(
            &mut body,
            s.median,
            c - half,
            s.median,
            c + half,
            median_c,
            2.0,
        );
        if show_mean {
            let p = pt(s.mean, c);
            dot(&mut body, p.0, p.1, 3.0, Some(Paint::solid(mean_c)), None);
        }
        if show_out {
            for v in s.outliers.iter().take(MAX_OUTLIERS) {
                let p = pt(*v, c);
                dot(&mut body, p.0, p.1, 2.5, Some(Paint::new(out_c, 0.6)), None);
            }
        }
    }
    g.push(body);
    let base = Stroke::new(k.neutral(), 1.0);
    if horizontal {
        g.line(plot.x, plot.y, plot.x, plot.bottom(), base);
        if !title.is_empty() {
            let t = k.fit(&title, &ax, plot.width);
            k.text(
                g,
                plot.x + plot.width / 2.0,
                k.h - 4.0 - lh + ax.ascent(),
                t,
                &ax,
                TextAnchor::Middle,
            );
        }
        if cat.is_some() {
            for (i, (name, _, _)) in boxes.iter().enumerate() {
                let y = plot.y + step * (i as f64 + 0.5);
                let t = k.fit(name, &name_style, plot.x - 10.0);
                k.text_mid(g, plot.x - 6.0, y, t, &name_style, TextAnchor::End);
            }
        }
    } else {
        g.line(plot.x, plot.bottom(), plot.right(), plot.bottom(), base);
        if !title.is_empty() {
            let t = k.fit(&title, &ax, plot.height);
            g.push(rotated_text(
                &t,
                &ax,
                4.0 + lh / 2.0,
                plot.y + plot.height / 2.0,
                -90.0,
            ));
        }
        if cat.is_some() {
            for (i, (name, _, _)) in boxes.iter().enumerate() {
                let x = plot.x + step * (i as f64 + 0.5);
                let t = k.fit(name, &name_style, step - 4.0);
                k.text(
                    g,
                    x,
                    plot.bottom() + 4.0 + ax.ascent(),
                    t,
                    &name_style,
                    TextAnchor::Middle,
                );
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quartiles_whiskers_and_outliers() {
        let s = stats(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 100.0]);
        let s = s.unwrap_or_else(|| panic!("stats"));
        assert_eq!((s.q1, s.median, s.q3), (3.0, 5.0, 7.0));
        assert_eq!((s.low, s.high), (1.0, 8.0));
        assert_eq!(s.outliers, vec![100.0]);
        assert_eq!(s.n, 9);
        assert!((s.mean - 136.0 / 9.0).abs() < 1e-9);
    }

    #[test]
    fn stats_of_odd_inputs() {
        assert!(stats(&[]).is_none());
        assert!(stats(&[f64::NAN]).is_none());
        let s = stats(&[4.0]).map(|s| (s.q1, s.median, s.q3, s.low, s.high));
        assert_eq!(s, Some((4.0, 4.0, 4.0, 4.0, 4.0)));
        // huge values keep a finite mean
        let s = stats(&[1e300, 1e300, -1e300]).map(|s| s.mean.is_finite());
        assert_eq!(s, Some(true));
    }
}
