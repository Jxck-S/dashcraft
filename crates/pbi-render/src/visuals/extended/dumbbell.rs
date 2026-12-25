// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! The dumbbell chart (`dashcraftDumbbellChart`): two measures per
//! category, `start` and `end`. As a dumbbell, one row per category with a
//! dot at each value joined by a line, on one horizontal scale; as a slope
//! chart (`style.slope`), two vertical axes (start on the left, end on the
//! right) with a line per category.
//!
//! Roles: `category` (a column), `start` and `end` (measures). At most 200
//! rows. Formatting: `style.slope`, `colors` (`start`, `end`, `line`,
//! `grid`), `labels.show`, `axis` (`start`, `end`, `gridlines`), `legend`
//! (Power BI's legend card; the start and end names).

use crate::scene::{Group, Paint, Rect, Stroke, TextAnchor};

use super::{Kit, dot, label, value};

/// Most rows drawn.
pub const MAX_ROWS: usize = 200;

/// Label positions `ys` (any order) moved apart to at least `gap` in their
/// order from the top (ties in list order), pushed down, then up where they
/// would pass `hi`.
pub fn spread(ys: &[f64], gap: f64, hi: f64) -> Vec<f64> {
    let mut order: Vec<usize> = (0..ys.len()).collect();
    let y = |i: &usize| ys.get(*i).copied().unwrap_or(0.0);
    order.sort_by(|a, b| y(a).total_cmp(&y(b)).then(a.cmp(b)));
    let mut out = ys.to_vec();
    let mut prev = f64::NEG_INFINITY;
    for i in &order {
        if let Some(v) = out.get_mut(*i) {
            *v = v.max(prev + gap);
            prev = *v;
        }
    }
    let mut next = hi + gap;
    for i in order.iter().rev() {
        if let Some(v) = out.get_mut(*i) {
            *v = v.min(next - gap);
            next = *v;
        }
    }
    out
}

/// Label positions `ys` spread apart ([`spread`]) keeping only those left
/// at `lo` or below: a label pushed above `lo` is left out (`None`) and the
/// others spread again, until all of them fit.
pub fn fit_inside(ys: &[f64], lo: f64, gap: f64, hi: f64) -> Vec<Option<f64>> {
    let mut keep: Vec<usize> = (0..ys.len()).collect();
    for _ in 0..=ys.len() {
        let sub: Vec<f64> = keep
            .iter()
            .map(|i| ys.get(*i).copied().unwrap_or(0.0))
            .collect();
        let at = spread(&sub, gap, hi);
        let fits = |p: usize| at.get(p).is_some_and(|y| *y >= lo - 1e-9);
        if (0..keep.len()).all(fits) {
            let mut out = vec![None; ys.len()];
            for (p, i) in keep.iter().enumerate() {
                if let Some(s) = out.get_mut(*i) {
                    *s = at.get(p).copied();
                }
            }
            return out;
        }
        keep = keep
            .iter()
            .enumerate()
            .filter(|(p, _)| fits(*p))
            .map(|(_, i)| *i)
            .collect();
    }
    vec![None; ys.len()]
}

struct Row {
    name: String,
    start: Option<f64>,
    end: Option<f64>,
}

pub(super) fn draw(k: &Kit<'_>, g: &mut Group) -> bool {
    let (sc, ec) = (k.col("start"), k.col("end"));
    if sc.is_none() && ec.is_none() {
        return false;
    }
    let cat = k.col("category");
    let rows: Vec<Row> = k
        .rows(MAX_ROWS)
        .map(|r| Row {
            name: cat.map(|c| label(r, Some(c))).unwrap_or_default(),
            start: value(r, sc),
            end: value(r, ec),
        })
        .collect();
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for v in rows.iter().flat_map(|r| r.start.into_iter().chain(r.end)) {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    if !(lo.is_finite() && hi.is_finite()) {
        return false;
    }
    let start_c = k.color("colors", "start", k.data_color(0));
    let end_c = k.color("colors", "end", k.data_color(1));
    let line_c = k.color("colors", "line", k.neutral());
    let labels = k.flag("labels", "show", true);
    let fmt_col = sc.or(ec);
    let name_of = |c: Option<usize>, def: &str| {
        let n = k.name(c);
        if n.is_empty() { def.to_owned() } else { n }
    };
    let names = (name_of(sc, "Start"), name_of(ec, "End"));
    let area = Rect::new(0.0, 0.0, k.w, k.h);
    let area = k.legend(
        g,
        area,
        true,
        None,
        vec![(names.0.clone(), start_c), (names.1.clone(), end_c)],
    );
    if k.flag("style", "slope", false) {
        slope(
            k,
            g,
            area,
            &rows,
            (lo, hi),
            (start_c, end_c, line_c),
            labels,
            fmt_col,
        );
    } else {
        dumbbell(
            k,
            g,
            area,
            &rows,
            cat.is_some(),
            (lo, hi),
            (start_c, end_c, line_c),
            labels,
            fmt_col,
        );
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn dumbbell(
    k: &Kit<'_>,
    g: &mut Group,
    area: Rect,
    rows: &[Row],
    has_cat: bool,
    (lo, hi): (f64, f64),
    (start_c, end_c, line_c): (
        crate::scene::Color,
        crate::scene::Color,
        crate::scene::Color,
    ),
    labels: bool,
    fmt_col: Option<usize>,
) {
    let name_style = k.style(9.0, k.fg());
    let lstyle = k.style(9.0, k.fg2());
    let ax = k.axis_style();
    let lw = if has_cat {
        rows.iter()
            .map(|r| k.tw(&r.name, &name_style))
            .fold(0.0, f64::max)
            .min((area.width - 8.0) * 0.4)
            + 6.0
    } else {
        0.0
    };
    let top = area.y + 6.0;
    let bottom = area.bottom() - 4.0 - ax.line_height() - 4.0;
    let n = rows.len().max(1) as f64;
    let rh = (bottom - top) / n;
    if bottom - top < 8.0 || rh < 3.0 {
        return;
    }
    let most = lo.abs().max(hi.abs());
    let text = |v: f64| k.label(v, most, fmt_col);
    // room beside the scale for the widest smaller and larger values' labels
    let (mut w_lo, mut w_hi) = (0.0_f64, 0.0_f64);
    if labels {
        for r in rows {
            let (a, b) = ends(r);
            w_lo = a.map_or(w_lo, |v| w_lo.max(k.tw(&text(v), &lstyle)));
            w_hi = b.map_or(w_hi, |v| w_hi.max(k.tw(&text(v), &lstyle)));
        }
    }
    let rad = (rh * 0.3).clamp(2.0, 6.0);
    let gap = rad + 4.0;
    let room = (area.width - 8.0 - lw) * 0.3;
    let margin = |wd: f64| {
        if labels {
            (gap + wd + 2.0).min(room)
        } else {
            8.0
        }
    };
    let left = area.x + 4.0 + lw + margin(w_lo);
    let right = area.right() - 4.0 - margin(w_hi);
    if right - left < 8.0 {
        return;
    }
    let plot = Rect::new(left, top, right - left, bottom - top);
    let axis = k.axis(
        lo,
        hi,
        plot.width,
        true,
        (k.opt("axis", "start"), k.opt("axis", "end")),
        fmt_col,
    );
    let grid = k.flag("axis", "gridlines", true).then(|| k.grid("colors"));
    let xs = k.x_axis(g, &axis, plot, grid.as_ref());
    for (i, r) in rows.iter().enumerate() {
        let y = top + rh * (i as f64 + 0.5);
        if let (Some(a), Some(b)) = (r.start, r.end) {
            g.line(
                xs.map(a),
                y,
                xs.map(b),
                y,
                Stroke::new(line_c, 2.0_f64.min(rad)),
            );
        }
        for (v, c) in [(r.start, start_c), (r.end, end_c)] {
            if let Some(v) = v {
                dot(g, xs.map(v), y, rad, Some(Paint::solid(c)), None);
            }
        }
        if labels {
            let (a, b) = ends(r);
            if let Some(v) = a {
                let x = xs.map(v) - gap;
                let t = text(v);
                if x - k.tw(&t, &lstyle) >= area.x + lw {
                    k.text_mid(g, x, y, t, &lstyle, TextAnchor::End);
                }
            }
            if let Some(v) = b {
                let x = xs.map(v) + gap;
                let t = text(v);
                if x + k.tw(&t, &lstyle) <= area.right() {
                    k.text_mid(g, x, y, t, &lstyle, TextAnchor::Start);
                }
            }
        }
        if has_cat {
            let t = k.fit(&r.name, &name_style, lw - 6.0);
            k.text_mid(
                g,
                area.x + 4.0 + lw - 6.0,
                y,
                t,
                &name_style,
                TextAnchor::End,
            );
        }
    }
}

/// A row's smaller and larger value (one alone counts as the larger).
fn ends(r: &Row) -> (Option<f64>, Option<f64>) {
    match (r.start, r.end) {
        (Some(a), Some(b)) if a > b => (Some(b), Some(a)),
        (Some(a), Some(b)) => (Some(a), Some(b)),
        (x, None) | (None, x) => (None, x),
    }
}

#[allow(clippy::too_many_arguments)]
fn slope(
    k: &Kit<'_>,
    g: &mut Group,
    area: Rect,
    rows: &[Row],
    (lo, hi): (f64, f64),
    (start_c, end_c, line_c): (
        crate::scene::Color,
        crate::scene::Color,
        crate::scene::Color,
    ),
    labels: bool,
    fmt_col: Option<usize>,
) {
    let lstyle = k.style(9.0, k.fg2());
    let most = lo.abs().max(hi.abs());
    let num = |v: f64| k.label(v, most, fmt_col);
    let left_text = |r: &Row| r.start.map(|v| format!("{} {}", r.name, num(v)));
    let right_text = |r: &Row| r.end.map(|v| format!("{} {}", num(v), r.name));
    let lw = if labels {
        rows.iter()
            .flat_map(|r| left_text(r).into_iter().chain(right_text(r)))
            .map(|t| k.tw(&t, &lstyle))
            .fold(0.0, f64::max)
            .min((area.width - 8.0) * 0.3)
            + 8.0
    } else {
        4.0
    };
    let x0 = area.x + 4.0 + lw;
    let x1 = area.right() - 4.0 - lw;
    let top = area.y + 8.0;
    let bottom = area.bottom() - 6.0;
    if x1 - x0 < 8.0 || bottom - top < 8.0 {
        return;
    }
    let axis = k.axis(
        lo,
        hi,
        bottom - top,
        false,
        (k.opt("axis", "start"), k.opt("axis", "end")),
        fmt_col,
    );
    let ys = super::super::charts::scale::LinearScale::new((axis.d0, axis.d1), (bottom, top));
    let axis_c = Stroke::new(k.neutral(), 1.0);
    g.line(x0, top, x0, bottom, axis_c.clone());
    g.line(x1, top, x1, bottom, axis_c);
    let gap = lstyle.line_height();
    let place = |side_start: bool| -> Vec<Option<f64>> {
        let want: Vec<f64> = rows
            .iter()
            .map(|r| if side_start { r.start } else { r.end })
            .map(|v| v.map_or(f64::NAN, |v| ys.map(v)))
            .collect();
        let idx: Vec<usize> = (0..want.len())
            .filter(|i| want.get(*i).is_some_and(|v| v.is_finite()))
            .collect();
        let sub: Vec<f64> = idx.iter().filter_map(|i| want.get(*i).copied()).collect();
        let got = fit_inside(&sub, top, gap, bottom);
        let mut out = vec![None; rows.len()];
        for (i, y) in idx.into_iter().zip(got) {
            if let Some(s) = out.get_mut(i) {
                *s = y;
            }
        }
        out
    };
    let (at0, at1) = if labels {
        (place(true), place(false))
    } else {
        (Vec::new(), Vec::new())
    };
    for (i, r) in rows.iter().enumerate() {
        if let (Some(a), Some(b)) = (r.start, r.end) {
            g.line(x0, ys.map(a), x1, ys.map(b), Stroke::new(line_c, 2.0));
        }
        if let Some(a) = r.start {
            dot(g, x0, ys.map(a), 4.0, Some(Paint::solid(start_c)), None);
            if let (Some(t), Some(Some(y))) = (left_text(r), at0.get(i)) {
                let t = k.fit(&t, &lstyle, lw - 8.0);
                k.text_mid(g, x0 - 8.0, *y, t, &lstyle, TextAnchor::End);
            }
        }
        if let Some(b) = r.end {
            dot(g, x1, ys.map(b), 4.0, Some(Paint::solid(end_c)), None);
            if let (Some(t), Some(Some(y))) = (right_text(r), at1.get(i)) {
                let t = k.fit(&t, &lstyle, lw - 8.0);
                k.text_mid(g, x1 + 8.0, *y, t, &lstyle, TextAnchor::Start);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spread_moves_labels_apart_within_bounds() {
        assert_eq!(
            spread(&[10.0, 11.0, 30.0], 5.0, 100.0),
            vec![10.0, 15.0, 30.0]
        );
        // pushed back up from the bottom
        assert_eq!(spread(&[98.0, 99.0], 5.0, 100.0), vec![95.0, 100.0]);
    }

    #[test]
    fn labels_that_cannot_fit_are_left_out() {
        let at = fit_inside(&[0.0, 0.0, 0.0], 0.0, 6.0, 10.0);
        assert_eq!(at.iter().filter(|y| y.is_some()).count(), 2);
        assert!(fit_inside(&[], 0.0, 6.0, 10.0).is_empty());
    }
}
