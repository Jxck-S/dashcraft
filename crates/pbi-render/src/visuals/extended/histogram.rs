// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! The histogram (`dashcraftHistogram`): the values of a numeric column,
//! each weighted by its `frequency` (else 1), counted in bins of equal
//! width (`bins.count`, or `bins.size` starting at a multiple of it; at
//! most 200), optionally cumulative, as densities and with a kernel
//! density curve.
//!
//! Roles: `values` (a column, one row per distinct value) and `frequency`
//! (a measure; rows without a positive frequency are skipped). Formatting:
//! `bins` (`count`, `size`, `cumulative`, `density`, `curve`), `colors`
//! (`fill`, `curve`, `grid`), `labels.show`, `axis` (`start`, `end` of the
//! count axis, `gridlines`, `title`: the values' name under the axis).

use crate::scene::{Group, Paint, Rect, Stroke, TextAnchor};

use super::{Kit, bar, kde, mix, polyline, value};

/// Most bins drawn.
pub const MAX_BINS: usize = 200;
/// Points of the density curve.
const CURVE_POINTS: usize = 64;
/// Most rows read.
const MAX_ROWS: usize = 30_000;

/// The bins: their start, width and the counted weight of each.
#[derive(Debug, Clone, PartialEq)]
pub struct Bins {
    pub start: f64,
    pub size: f64,
    pub counts: Vec<f64>,
}

/// The bins of weighted values: `count` bins from the smallest value to
/// the largest, or bins of `size` (when positive) starting at a multiple
/// of it, at most [`MAX_BINS`].
pub fn bins(vals: &[(f64, f64)], count: usize, size: f64) -> Option<Bins> {
    let lo = vals.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
    let hi = vals.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
    if !(lo.is_finite() && hi.is_finite()) {
        return None;
    }
    let (start, size, n) = if size > 0.0 && size.is_finite() {
        let start = (lo / size).floor() * size;
        let n = ((hi - start) / size).floor() + 1.0;
        if !n.is_finite() || n > MAX_BINS as f64 {
            (start, (hi - start) / MAX_BINS as f64, MAX_BINS)
        } else {
            (start, size, n.max(1.0) as usize)
        }
    } else if hi == lo {
        (lo - 0.5, 1.0, 1)
    } else {
        let n = count.clamp(1, MAX_BINS);
        (lo, (hi - lo) / n as f64, n)
    };
    if !(size > 0.0
        && size.is_finite()
        && start.is_finite()
        && (start + size * n as f64).is_finite())
    {
        return None;
    }
    let mut counts = vec![0.0; n];
    for (v, f) in vals {
        let k = ((v - start) / size).floor().clamp(0.0, (n - 1) as f64) as usize;
        if let Some(c) = counts.get_mut(k) {
            *c += f;
        }
    }
    Some(Bins {
        start,
        size,
        counts,
    })
}

pub(super) fn draw(k: &Kit<'_>, g: &mut Group) -> bool {
    let Some(vc) = k.col("values") else {
        return false;
    };
    let fc = k.col("frequency");
    let vals: Vec<(f64, f64)> = k
        .rows(MAX_ROWS)
        .filter_map(|row| {
            let v = value(row, Some(vc))?;
            let f = match fc {
                Some(_) => value(row, fc).filter(|f| *f > 0.0)?,
                None => 1.0,
            };
            Some((v, f))
        })
        .collect();
    let count = k.num("bins", "count", 10.0, 1.0, MAX_BINS as f64).round() as usize;
    let size = k.num("bins", "size", 0.0, 0.0, 1e15);
    let Some(mut b) = bins(&vals, count, size) else {
        return false;
    };
    let fill = k.color("colors", "fill", k.data_color(0));
    let curve_c = k.color(
        "colors",
        "curve",
        mix(fill, crate::scene::Color::BLACK, 0.35),
    );
    let cumulative = k.flag("bins", "cumulative", false);
    let dens = k.flag("bins", "density", false);
    let show_curve = k.flag("bins", "curve", false) && !cumulative;
    let total: f64 = b.counts.iter().sum();
    if cumulative {
        let mut acc = 0.0;
        for c in &mut b.counts {
            acc += *c;
            *c = acc;
        }
    }
    let n = b.counts.len();
    let end = b.start + b.size * n as f64;
    let per = if cumulative { total } else { total * b.size };
    let heights: Vec<f64> = if dens && per > 0.0 {
        b.counts.iter().map(|c| c / per).collect()
    } else {
        b.counts.clone()
    };
    let curve: Vec<f64> = if show_curve {
        let f = if dens { 1.0 } else { total * b.size };
        kde(&vals, b.start, end, CURVE_POINTS)
            .unwrap_or_default()
            .iter()
            .map(|y| y * f)
            .collect()
    } else {
        Vec::new()
    };
    let ymax = heights
        .iter()
        .chain(&curve)
        .copied()
        .filter(|v| v.is_finite())
        .fold(0.0, f64::max);

    let ax = k.axis_style();
    let lh = ax.line_height();
    let title = if k.flag("axis", "title", false) {
        k.name(Some(vc))
    } else {
        String::new()
    };
    let bottom = k.h - 4.0 - lh - 4.0 - if title.is_empty() { 0.0 } else { lh + 2.0 };
    let top = 4.0 + lh / 2.0;
    let ya = k.axis(
        0.0,
        ymax,
        bottom - top,
        false,
        (k.opt("axis", "start"), k.opt("axis", "end")),
        if dens { None } else { fc },
    );
    let left = 4.0 + k.tick_width(&ya) + 6.0;
    let right = k.w - 12.0;
    if right - left < 8.0 || bottom - top < 8.0 {
        return true;
    }
    let plot = Rect::new(left, top, right - left, bottom - top);
    let grid = k.flag("axis", "gridlines", true).then(|| k.grid("colors"));
    let ys = k.y_axis(g, &ya, plot, grid.as_ref());
    let xa = k.axis(
        b.start,
        end,
        plot.width,
        true,
        (Some(b.start), Some(end)),
        Some(vc),
    );
    let xs = k.x_axis(g, &xa, plot, None);
    let labels = k.flag("labels", "show", false);
    let lstyle = k.style(9.0, k.fg2());
    let most = heights.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
    let mut body = Group::new().with_clip(crate::scene::Clip::rect(plot));
    for (j, c) in heights.iter().enumerate() {
        if c.is_nan() || *c <= 0.0 {
            continue;
        }
        let x0 = xs.map(b.start + b.size * j as f64);
        let x1 = xs.map(b.start + b.size * (j + 1) as f64);
        let bw = x1 - x0;
        let gap = if bw > 3.0 { 1.0 } else { 0.0 };
        let y = ys.map(*c).max(plot.y - 1.0);
        bar(
            &mut body,
            x0 + gap / 2.0,
            y,
            bw - gap,
            plot.bottom() - y,
            Some(Paint::solid(fill)),
            None,
        );
        if labels {
            k.text(
                g,
                (x0 + x1) / 2.0,
                y - 3.0,
                k.label(*c, most, if dens { None } else { fc }),
                &lstyle,
                TextAnchor::Middle,
            );
        }
    }
    if curve.len() >= 2 {
        let last = (curve.len() - 1) as f64;
        let pts: Vec<(f64, f64)> = curve
            .iter()
            .enumerate()
            .map(|(i, y)| {
                let x = b.start + (end - b.start) * i as f64 / last;
                (xs.map(x), ys.map(*y))
            })
            .collect();
        polyline(&mut body, &pts, Stroke::new(curve_c, 1.5));
    }
    g.push(body);
    g.line(
        plot.x,
        plot.bottom(),
        plot.right(),
        plot.bottom(),
        Stroke::new(k.neutral(), 1.0),
    );
    if !title.is_empty() {
        let style = k.style(ax.size_pt, k.fg2());
        let t = k.fit(&title, &style, plot.width);
        k.text(
            g,
            plot.x + plot.width / 2.0,
            k.h - 4.0 - style.line_height() + style.ascent(),
            t,
            &style,
            TextAnchor::Middle,
        );
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bins_by_count_and_by_size() {
        let v: Vec<(f64, f64)> = [1.0, 2.0, 3.0, 4.0, 10.0]
            .iter()
            .map(|x| (*x, 1.0))
            .collect();
        let b = bins(&v, 3, 0.0).unwrap_or_else(|| Bins {
            start: 0.0,
            size: 0.0,
            counts: Vec::new(),
        });
        assert_eq!(b.start, 1.0);
        assert_eq!(b.size, 3.0);
        assert_eq!(b.counts, vec![3.0, 1.0, 1.0]);
        let b = bins(&v, 3, 5.0).map(|b| (b.start, b.counts));
        assert_eq!(b, Some((0.0, vec![4.0, 0.0, 1.0])));
        // one value: one bin around it
        let b = bins(&[(7.0, 2.0)], 10, 0.0).map(|b| (b.start, b.size, b.counts));
        assert_eq!(b, Some((6.5, 1.0, vec![2.0])));
    }

    #[test]
    fn bins_are_bounded() {
        assert!(bins(&[], 10, 0.0).is_none());
        let v = [(0.0, 1.0), (1e12, 1.0)];
        let b = bins(&v, 10_000, 1e-9).map(|b| b.counts.len());
        assert_eq!(b, Some(MAX_BINS));
        let b = bins(&[(-1e300, 1.0), (1e300, 1.0)], 10, 0.0).map(|b| b.counts.len());
        assert!(b.is_none() || b == Some(10));
    }
}
