// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! The extended scatter chart (`dashcraftScatterChart`): one marker per
//! row at (x, y), sized by `size` when set (area by value, largest drawn
//! first) and coloured by its `legend` group, with an optional least-squares
//! trend line and its R², quadrant lines at the averages or given values
//! with each quadrant's share of the points, and labels on the top points
//! by y.
//!
//! Roles: `details` and `legend` (columns), `x`, `y` and `size` (measures).
//! At most 10,000 points (a note says how many were left out), 12 legend
//! groups (later ones share the last colour) and 50 labels. Formatting:
//! `markers` (`size`, `opacity`, `border`, `color`), `trend` (`show`,
//! `color`), `quadrants` (`show`, `at`, `x`, `y`, `lineColor`, `topRight`,
//! `topLeft`, `bottomLeft`, `bottomRight`), `labels` (`show`, `count`,
//! `fontSize`, `color`), `legend`, `valueAxis` and `categoryAxis`
//! (`start`, `end`, `gridlines`, `title`).

use std::collections::BTreeMap;

use crate::scene::{Color, Group, Paint, Rect, Stroke, TextAnchor};

use super::{Kit, dot, key, label, mix, value};

/// Most points drawn.
pub const MAX_POINTS: usize = 10_000;
/// Most legend groups with their own colour.
pub const MAX_GROUPS: usize = 12;
/// Most point labels.
pub const MAX_LABELS: usize = 50;

/// One point of the chart.
#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
    pub size: Option<f64>,
    pub group: usize,
    pub row: usize,
}

/// A least-squares line `y = a + b·x` and its R².
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trend {
    pub a: f64,
    pub b: f64,
    pub r2: f64,
}

/// The least-squares line through the points (`None` under two points or
/// without spread in x).
pub fn trend(pts: &[(f64, f64)]) -> Option<Trend> {
    let n = pts.len();
    if n < 2 {
        return None;
    }
    let mx = pts.iter().map(|p| p.0).sum::<f64>() / n as f64;
    let my = pts.iter().map(|p| p.1).sum::<f64>() / n as f64;
    let (mut sxx, mut sxy, mut syy) = (0.0, 0.0, 0.0);
    for (x, y) in pts {
        sxx += (x - mx) * (x - mx);
        sxy += (x - mx) * (y - my);
        syy += (y - my) * (y - my);
    }
    if !(sxx > 0.0 && sxx.is_finite() && sxy.is_finite()) {
        return None;
    }
    let b = sxy / sxx;
    let a = my - b * mx;
    let r2 = if syy > 0.0 {
        sxy * sxy / (sxx * syy)
    } else {
        1.0
    };
    (a.is_finite() && b.is_finite()).then_some(Trend {
        a,
        b,
        r2: r2.clamp(0.0, 1.0),
    })
}

/// Where along `x0..x1` the line stays inside `y0..y1`: the fractions
/// (`t0`, `t1`) of the span, `None` when it never does.
pub fn clip(t: &Trend, (x0, x1): (f64, f64), (y0, y1): (f64, f64)) -> Option<(f64, f64)> {
    let ya = t.a + t.b * x0;
    let dy = t.a + t.b * x1 - ya;
    let (mut t0, mut t1): (f64, f64) = (0.0, 1.0);
    if dy != 0.0 {
        let lo = (y0 - ya) / dy;
        let hi = (y1 - ya) / dy;
        t0 = t0.max(lo.min(hi));
        t1 = t1.min(lo.max(hi));
    } else if !(ya >= y0 && ya <= y1) {
        return None;
    }
    (t0 < t1).then_some((t0, t1))
}

/// The points in each quadrant around (`qx`, `qy`): top right, top left,
/// bottom left, bottom right.
pub fn quadrant_counts(pts: &[(f64, f64)], qx: f64, qy: f64) -> [usize; 4] {
    let mut n = [0usize; 4];
    for (x, y) in pts {
        let i = match (*y >= qy, *x >= qx) {
            (true, true) => 0,
            (true, false) => 1,
            (false, false) => 2,
            (false, true) => 3,
        };
        if let Some(c) = n.get_mut(i) {
            *c += 1;
        }
    }
    n
}

/// Each point's radius: `size` without size values, else area by value
/// from 0.6× to 2.4× `size` (0.6× for a point without one).
pub fn radii(sizes: &[Option<f64>], size: f64) -> Vec<f64> {
    let (lo, hi) = sizes
        .iter()
        .flatten()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), s| {
            (lo.min(*s), hi.max(*s))
        });
    let sized = lo <= hi;
    sizes
        .iter()
        .map(|s| match (sized, s) {
            (false, _) => size,
            (true, None) => size * 0.6,
            (true, Some(s)) if hi > lo => size * 0.6 + size * 1.8 * ((s - lo) / (hi - lo)).sqrt(),
            (true, Some(_)) => size,
        })
        .collect()
}

pub(super) fn draw(k: &Kit<'_>, g: &mut Group) -> bool {
    let (Some(xc), Some(yc)) = (k.col("x"), k.col("y")) else {
        return false;
    };
    let (dc, lc, sc) = (k.col("details"), k.col("legend"), k.col("size"));
    let total = k.table.rows.len();
    let mut groups: BTreeMap<String, usize> = BTreeMap::new();
    let mut names: Vec<String> = Vec::new();
    let mut pts: Vec<Point> = Vec::new();
    for (row, r) in k.rows(MAX_POINTS).enumerate() {
        let (Some(x), Some(y)) = (value(r, Some(xc)), value(r, Some(yc))) else {
            continue;
        };
        let name = key(r, lc);
        let group = match groups.get(&name) {
            Some(i) => *i,
            None if names.len() < MAX_GROUPS => {
                groups.insert(name, names.len());
                names.push(label(r, lc));
                names.len() - 1
            }
            None => MAX_GROUPS - 1,
        };
        let size = value(r, sc).filter(|s| *s >= 0.0);
        pts.push(Point {
            x,
            y,
            size,
            group,
            row,
        });
    }
    if pts.is_empty() {
        return false;
    }
    let one = k.o.color("markers", "color");
    let colors: Vec<Color> = (0..names.len())
        .map(|i| one.unwrap_or_else(|| k.data_color(i)))
        .collect();
    let area = Rect::new(0.0, 0.0, k.w, k.h);
    let area = match lc {
        Some(_) => k.legend(
            g,
            area,
            true,
            Some(k.name(lc)),
            names.iter().cloned().zip(colors.iter().copied()).collect(),
        ),
        None => area,
    };
    let xy: Vec<(f64, f64)> = pts.iter().map(|p| (p.x, p.y)).collect();
    let n = xy.len() as f64;
    let (mx, my) = (
        xy.iter().map(|p| p.0).sum::<f64>() / n,
        xy.iter().map(|p| p.1).sum::<f64>() / n,
    );
    let quadrants = k.flag("quadrants", "show", false);
    let (qx, qy) = if k.word("quadrants", "at") == "value" {
        (
            k.opt("quadrants", "x").unwrap_or(0.0),
            k.opt("quadrants", "y").unwrap_or(0.0),
        )
    } else {
        (mx, my)
    };
    let fold = |f: fn(&(f64, f64)) -> f64| {
        let mut lo = xy.iter().map(f).fold(f64::INFINITY, f64::min);
        let mut hi = xy.iter().map(f).fold(f64::NEG_INFINITY, f64::max);
        if quadrants {
            let q = f(&(qx, qy));
            lo = lo.min(q);
            hi = hi.max(q);
        }
        (lo, hi)
    };
    let ((xlo, xhi), (ylo, yhi)) = (fold(|p| p.0), fold(|p| p.1));
    let ax = k.axis_style();
    let lh = ax.line_height();
    let y_title = if k.flag("valueAxis", "title", true) {
        k.name(Some(yc))
    } else {
        String::new()
    };
    let x_title = if k.flag("categoryAxis", "title", true) {
        k.name(Some(xc))
    } else {
        String::new()
    };
    let notes = if total > MAX_POINTS {
        format!("First {MAX_POINTS} of {total} points")
    } else {
        String::new()
    };
    let top = area.y
        + 4.0
        + if y_title.is_empty() {
            lh / 2.0
        } else {
            lh + 4.0
        };
    let foot = if x_title.is_empty() && notes.is_empty() {
        0.0
    } else {
        lh + 2.0
    };
    let bottom = area.bottom() - 4.0 - lh - 4.0 - foot;
    let yrange = (k.opt("valueAxis", "start"), k.opt("valueAxis", "end"));
    let xrange = (k.opt("categoryAxis", "start"), k.opt("categoryAxis", "end"));
    let probe = k.axis(ylo, yhi, bottom - top, false, yrange, Some(yc));
    let left = area.x + 4.0 + k.tick_width(&probe) + 6.0;
    let plot = Rect::new(left, top, area.right() - 12.0 - left, bottom - top);
    if !(plot.width >= 20.0 && plot.height >= 20.0) {
        return true;
    }
    let yaxis = k.axis(ylo, yhi, plot.height, false, yrange, Some(yc));
    let xaxis = k.axis(xlo, xhi, plot.width, true, xrange, Some(xc));
    let ygrid = k
        .flag("valueAxis", "gridlines", true)
        .then(|| k.grid("valueAxis"));
    let xgrid = k
        .flag("categoryAxis", "gridlines", true)
        .then(|| k.grid("categoryAxis"));
    let sy = k.y_axis(g, &yaxis, plot, ygrid.as_ref());
    let sx = k.x_axis(g, &xaxis, plot, xgrid.as_ref());
    if !y_title.is_empty() {
        let s = k.fit(&y_title, &ax, area.width - 8.0);
        k.text_mid(
            g,
            area.x + 4.0,
            area.y + 4.0 + lh / 2.0,
            s,
            &ax,
            TextAnchor::Start,
        );
    }
    let foot_y = area.bottom() - 4.0 - lh / 2.0;
    if !notes.is_empty() {
        let s = k.fit(&notes, &ax, plot.width / 2.0 - 4.0);
        k.text_mid(g, plot.x, foot_y, s, &ax, TextAnchor::Start);
    }
    if !x_title.is_empty() {
        let room = if notes.is_empty() {
            plot.width
        } else {
            plot.width / 2.0 - 4.0
        };
        let s = k.fit(&x_title, &ax, room);
        let (x, anchor) = if notes.is_empty() {
            (plot.x + plot.width / 2.0, TextAnchor::Middle)
        } else {
            (plot.right(), TextAnchor::End)
        };
        k.text_mid(g, x, foot_y, s, &ax, anchor);
    }
    let mut body = Group::new().with_clip(crate::scene::Clip::rect(plot));
    let (px, py) = (|v: f64| sx.map(v), |v: f64| sy.map(v));
    if quadrants {
        let ink = k.color("quadrants", "lineColor", k.fg2());
        let dash = Stroke::new(ink, 1.0).with_dash(vec![4.0, 3.0]);
        if qx >= xaxis.d0 && qx <= xaxis.d1 {
            body.line(px(qx), plot.y, px(qx), plot.bottom(), dash.clone());
        }
        if qy >= yaxis.d0 && qy <= yaxis.d1 {
            body.line(plot.x, py(qy), plot.right(), py(qy), dash);
        }
    }
    let size = k.num("markers", "size", 5.0, 2.0, 20.0);
    let opacity = k.num("markers", "opacity", 70.0, 10.0, 100.0) / 100.0;
    let border = k.flag("markers", "border", true);
    let sizes: Vec<Option<f64>> = pts.iter().map(|p| p.size).collect();
    let radius = radii(&sizes, size);
    let rad = |i: usize| radius.get(i).copied().unwrap_or(size);
    let mut order: Vec<usize> = (0..pts.len()).collect();
    order.sort_by(|a, b| rad(*b).total_cmp(&rad(*a)).then(a.cmp(b)));
    for i in order {
        let Some(p) = pts.get(i) else { continue };
        let c = colors
            .get(p.group)
            .copied()
            .unwrap_or_else(|| k.data_color(p.group));
        let stroke = border.then(|| Stroke::new(mix(c, Color::rgb(0, 0, 0), 0.3), 1.0));
        dot(
            &mut body,
            px(p.x),
            py(p.y),
            rad(i),
            Some(Paint::new(c, opacity)),
            stroke,
        );
    }
    let lstyle = k.style(
        k.num("labels", "fontSize", 9.0, 6.0, 20.0),
        k.color("labels", "color", k.fg()),
    );
    let meets = |a: &[f64; 4], b: &[f64; 4]| {
        a[0] < b[2] + 1.0 && b[0] < a[2] + 1.0 && a[1] < b[3] + 1.0 && b[1] < a[3] + 1.0
    };
    let mut boxes: Vec<[f64; 4]> = Vec::new();
    // the quadrants' shares (drawn last; the other labels keep clear of them)
    let mut quads: Vec<(String, f64, f64, TextAnchor)> = Vec::new();
    let mut qst = k.axis_style();
    qst.weight = 600;
    if quadrants && plot.height >= 40.0 {
        let counts = quadrant_counts(&xy, qx, qy);
        let half = qst.line_height() / 2.0;
        let (top, bottom) = (plot.y + half + 2.0, plot.bottom() - half - 2.0);
        let (left, right) = (plot.x + 6.0, plot.right() - 6.0);
        let at = [
            ("topRight", right, top, TextAnchor::End),
            ("topLeft", left, top, TextAnchor::Start),
            ("bottomLeft", left, bottom, TextAnchor::Start),
            ("bottomRight", right, bottom, TextAnchor::End),
        ];
        for ((prop, x, y, anchor), c) in at.into_iter().zip(counts) {
            let share = format!("{:.0}%", c as f64 / n * 100.0);
            let name =
                k.o.text("quadrants", prop)
                    .map(|t| super::short(t.trim(), 60))
                    .unwrap_or_default();
            let full = if name.is_empty() {
                share
            } else {
                format!("{name} · {share}")
            };
            let s = k.fit(&full, &qst, plot.width / 2.0 - 8.0);
            let tw = k.tw(&s, &qst);
            let x0 = if anchor == TextAnchor::End { x - tw } else { x };
            boxes.push([x0, y - half, x0 + tw, y + half]);
            quads.push((s, x, y, anchor));
        }
    }
    if k.flag("labels", "show", false) && dc.is_some() {
        let count = k.num("labels", "count", 5.0, 1.0, MAX_LABELS as f64) as usize;
        let mut chosen: Vec<usize> = (0..pts.len()).collect();
        let yv = |i: usize| pts.get(i).map_or(0.0, |p| p.y);
        chosen.sort_by(|a, b| yv(*b).total_cmp(&yv(*a)).then(a.cmp(b)));
        chosen.truncate(count);
        let rows: Vec<&[crate::dataview::CellValue]> = k.rows(MAX_POINTS).collect();
        let half = lstyle.line_height() / 2.0;
        for i in chosen {
            let Some(p) = pts.get(i) else { continue };
            let Some(r) = rows.get(p.row) else { continue };
            let full = k.fit(&label(r, dc), &lstyle, 140.0);
            if full.is_empty() {
                continue;
            }
            let cx = px(p.x);
            let ty = py(p.y).clamp(plot.y + half, (plot.bottom() - half).max(plot.y + half));
            // right of the point, else left of it; left out when both
            // overlap a label already placed
            let right = (cx + rad(i) + 3.0, TextAnchor::Start, full.clone());
            let left_x = cx - rad(i) - 3.0;
            let left = (
                left_x,
                TextAnchor::End,
                k.fit(&full, &lstyle, left_x - plot.x - 1.0),
            );
            let spot = [right, left].into_iter().find_map(|(gx, anchor, s)| {
                let tw = k.tw(&s, &lstyle);
                let x0 = if anchor == TextAnchor::Start {
                    gx
                } else {
                    gx - tw
                };
                let b = [x0, ty - half, x0 + tw, ty + half];
                let fits = !s.is_empty() && x0 >= plot.x && x0 + tw <= plot.right();
                (fits && !boxes.iter().any(|a| meets(a, &b))).then_some((gx, anchor, s, b))
            });
            if let Some((gx, anchor, s, b)) = spot {
                boxes.push(b);
                k.text_mid(&mut body, gx, ty, s, &lstyle, anchor);
            }
        }
    }
    if k.flag("trend", "show", false)
        && let Some(t) = trend(&xy)
        && let Some((t0, t1)) = clip(&t, (xaxis.d0, xaxis.d1), (yaxis.d0, yaxis.d1))
    {
        let ink = k.color("trend", "color", k.fg());
        let at = |f: f64| {
            let x = xaxis.d0 + (xaxis.d1 - xaxis.d0) * f;
            (px(x), py(t.a + t.b * x))
        };
        let ((ax0, ay0), (bx, by)) = (at(t0), at(t1));
        body.line(ax0, ay0, bx, by, Stroke::new(ink, 1.5));
        let mut st = k.axis_style();
        st.color = ink;
        st.weight = 600;
        let s = format!("R² = {:.2}", t.r2);
        let tw = k.tw(&s, &st);
        let half = st.line_height() / 2.0;
        let far = 8.0 + 2.0 * half + 3.0;
        let places = [
            (bx - 4.0, by - 8.0),
            (bx - 4.0, by + 8.0),
            (bx - 4.0, by - far),
            (bx - 4.0, by + far),
            (ax0 + 4.0 + tw, ay0 - 8.0),
            (ax0 + 4.0 + tw, ay0 + 8.0),
            (plot.x + 4.0 + tw, plot.y + half + 2.0),
            (plot.right() - 4.0, plot.bottom() - half - 2.0),
        ];
        let place = |(x, y): (f64, f64)| {
            let tx = x.max(plot.x + tw + 2.0);
            let ty = y.clamp(
                plot.y + half + 2.0,
                (plot.bottom() - half - 2.0).max(plot.y + half + 2.0),
            );
            (tx, ty, [tx - tw, ty - half, tx, ty + half])
        };
        let (tx, ty, _) = places
            .iter()
            .map(|p| place(*p))
            .find(|(_, _, b)| !boxes.iter().any(|a| meets(a, b)))
            .unwrap_or_else(|| place((bx - 4.0, by - 8.0)));
        k.text_mid(&mut body, tx, ty, s, &st, TextAnchor::End);
    }
    for (s, x, y, anchor) in quads {
        k.text_mid(&mut body, x, y, s, &qst, anchor);
    }
    g.push(body);
    let axis_ink = Stroke::new(k.neutral(), 1.0);
    g.line(
        plot.x,
        plot.bottom(),
        plot.right(),
        plot.bottom(),
        axis_ink.clone(),
    );
    g.line(plot.x, plot.y, plot.x, plot.bottom(), axis_ink);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn least_squares_and_r2() {
        let Some(t) = trend(&[(0.0, 1.0), (1.0, 3.0), (2.0, 5.0)]) else {
            panic!("no trend");
        };
        assert!((t.a - 1.0).abs() < 1e-12 && (t.b - 2.0).abs() < 1e-12);
        assert!((t.r2 - 1.0).abs() < 1e-12);
        assert!(trend(&[(1.0, 1.0), (1.0, 2.0)]).is_none());
        assert!(trend(&[(1.0, 1.0)]).is_none());
        assert!(trend(&[(f64::MAX, 1.0), (-f64::MAX, 2.0)]).is_none());
    }

    #[test]
    fn trend_lines_are_clipped_to_the_plot() {
        let t = Trend {
            a: 0.0,
            b: 1.0,
            r2: 1.0,
        };
        assert_eq!(clip(&t, (0.0, 10.0), (0.0, 5.0)), Some((0.0, 0.5)));
        let flat = Trend {
            a: 20.0,
            b: 0.0,
            r2: 1.0,
        };
        assert_eq!(clip(&flat, (0.0, 10.0), (0.0, 5.0)), None);
    }

    #[test]
    fn quadrants_count_points() {
        let pts = [
            (1.0, 1.0),
            (-1.0, 1.0),
            (-1.0, -1.0),
            (1.0, -1.0),
            (2.0, 2.0),
        ];
        assert_eq!(quadrant_counts(&pts, 0.0, 0.0), [2, 1, 1, 1]);
    }

    #[test]
    fn sizes_scale_by_area() {
        let r = radii(&[Some(0.0), Some(100.0), None], 5.0);
        assert_eq!(r, vec![3.0, 12.0, 3.0]);
        assert_eq!(radii(&[None, None], 5.0), vec![5.0, 5.0]);
        assert_eq!(radii(&[Some(4.0), Some(4.0)], 5.0), vec![5.0, 5.0]);
    }
}
