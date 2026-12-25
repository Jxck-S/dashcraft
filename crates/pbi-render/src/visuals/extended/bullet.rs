// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! The bullet chart (`dashcraftBulletChart`): one horizontal (or vertical)
//! bullet per category on one shared scale: qualitative bands in one
//! translucent colour, lighter band by band, the value as a bar and the
//! target as a tick. At most 100 rows.
//!
//! Roles: `category` (a column), `value` (required), `target`, `bands` (up
//! to four thresholds) and `maximum` (the end of the last band). Without
//! `bands` fields the thresholds are `bands.first`/`second`/`third` percent
//! of the target. Formatting:
//! `bands` (`first`, `second`, `third`, `color`, `opacity`), `bar.thickness`
//! (percent of the track), `target` (`width`, `length`), `colors`
//! (`value`, `target`), `labels.show`, `style.vertical`.

use crate::scene::{Group, Paint, Rect, Stroke, TextAnchor};

use super::{Kit, bar, label, value};

/// Most rows drawn.
pub const MAX_ROWS: usize = 100;
/// Most band fields.
pub const MAX_BANDS: usize = 4;

/// One bullet's numbers.
#[derive(Debug, Clone, PartialEq)]
struct Row {
    name: String,
    value: Option<f64>,
    target: Option<f64>,
    maximum: Option<f64>,
    thresholds: Vec<f64>,
}

/// The thresholds of a row, ascending: the `bands` fields, else `pct`
/// percent of the target.
fn thresholds(bands: &[Option<f64>], target: Option<f64>, pct: &[f64; 3]) -> Vec<f64> {
    let mut t: Vec<f64> = if bands.is_empty() {
        target.map_or_else(Vec::new, |t| {
            pct.iter()
                .filter(|p| **p > 0.0)
                .map(|p| t * p / 100.0)
                .collect()
        })
    } else {
        bands.iter().flatten().copied().collect()
    };
    t.sort_by(f64::total_cmp);
    t
}

pub(super) fn draw(k: &Kit<'_>, g: &mut Group) -> bool {
    let Some(vc) = k.col("value") else {
        return false;
    };
    let cat = k.col("category");
    let tc = k.col("target");
    let mc = k.col("maximum");
    let bc: Vec<usize> = k.cols("bands").into_iter().take(MAX_BANDS).collect();
    let pct = [
        k.num("bands", "first", 60.0, 0.0, 1000.0),
        k.num("bands", "second", 80.0, 0.0, 1000.0),
        k.num("bands", "third", 100.0, 0.0, 1000.0),
    ];
    let rows: Vec<Row> = k
        .rows(MAX_ROWS)
        .map(|r| {
            let target = value(r, tc);
            let bands: Vec<Option<f64>> = bc.iter().map(|c| value(r, Some(*c))).collect();
            Row {
                name: cat.map(|c| label(r, Some(c))).unwrap_or_default(),
                value: value(r, Some(vc)),
                target,
                maximum: value(r, mc),
                thresholds: thresholds(&bands, target, &pct),
            }
        })
        .collect();
    if rows.is_empty() {
        return false;
    }
    let mut lo = 0.0_f64;
    let mut hi = 0.0_f64;
    for r in &rows {
        for v in r
            .value
            .iter()
            .chain(&r.target)
            .chain(&r.maximum)
            .chain(&r.thresholds)
        {
            lo = lo.min(*v);
            hi = hi.max(*v);
        }
    }
    let vcolor = k.color("colors", "value", k.data_color(0));
    let tcolor = k.color("colors", "target", k.fg());
    let bcolor = k.color("bands", "color", vcolor);
    let bopacity = k.num("bands", "opacity", 30.0, 0.0, 100.0) / 100.0;
    let thick = k.num("bar", "thickness", 100.0 / 3.0, 5.0, 100.0) / 100.0;
    let tlen = k.num("target", "length", 70.0, 10.0, 100.0) / 100.0;
    let twidth = k.num("target", "width", 2.0, 1.0, 12.0);
    let labels = k.flag("labels", "show", false);
    let vertical = k.flag("style", "vertical", false);
    let name_style = k.style(9.0, k.fg());
    let lstyle = k.style(9.0, k.fg2());
    let ax = k.axis_style();
    let n = rows.len();
    let most = lo.abs().max(hi.abs());

    // the shared geometry: `pos(i)` is the row's band (start, thickness) across,
    // `scale` maps values along
    let (plot, axis) = if vertical {
        let bottom = k.h
            - 4.0
            - if cat.is_some() {
                ax.line_height() + 4.0
            } else {
                0.0
            };
        let top = 4.0 + ax.line_height() / 2.0;
        let axis = k.axis(lo, hi, bottom - top, false, (None, None), Some(vc));
        let left = 4.0 + k.tick_width(&axis) + 6.0;
        (Rect::new(left, top, k.w - 4.0 - left, bottom - top), axis)
    } else {
        let lw = if cat.is_some() {
            rows.iter()
                .map(|r| k.tw(&r.name, &name_style))
                .fold(0.0, f64::max)
                .min((k.w - 8.0) * 0.4)
                + 6.0
        } else {
            0.0
        };
        let left = 4.0 + lw;
        let bottom = k.h - 4.0 - ax.line_height() - 4.0;
        let right = k.w - 12.0;
        let axis = k.axis(lo, hi, right - left, true, (None, None), Some(vc));
        (Rect::new(left, 4.0, right - left, bottom - 4.0), axis)
    };
    if plot.width < 8.0 || plot.height < 8.0 {
        return true;
    }
    let across = if vertical { plot.width } else { plot.height };
    let rh = across / n as f64;
    if rh < 3.0 {
        return true;
    }
    let bh = (rh * 0.7).min(32.0);
    let scale = if vertical {
        k.y_axis(g, &axis, plot, None)
    } else {
        k.x_axis(g, &axis, plot, None)
    };
    let (d0, d1) = (axis.d0, axis.d1);
    let clampv = |v: f64| v.clamp(d0.min(d1), d0.max(d1));
    let zero = scale.map(clampv(0.0));
    // a rectangle from value `a` to `b` across `c0..c0 + cw`
    let span = |a: f64, b: f64, c0: f64, cw: f64| -> (f64, f64, f64, f64) {
        let (pa, pb) = (scale.map(a), scale.map(b));
        if vertical {
            (c0, pa.min(pb), cw, (pa - pb).abs())
        } else {
            (pa.min(pb), c0, (pb - pa).abs(), cw)
        }
    };
    for (i, r) in rows.iter().enumerate() {
        let start = if vertical { plot.x } else { plot.y } + rh * i as f64 + (rh - bh) / 2.0;
        let mid = start + bh / 2.0;
        let th: Vec<f64> = r.thresholds.iter().map(|t| clampv(*t)).collect();
        let end = r.maximum.map_or(d1, clampv);
        let kk = th.len() + 1;
        let mut from = d0;
        for (j, edge) in th.iter().copied().chain(std::iter::once(end)).enumerate() {
            let edge = edge.max(from);
            if edge > from {
                let (x, y, w, h) = span(from, edge, start, bh);
                let a = bopacity * (kk - j) as f64 / kk as f64;
                bar(g, x, y, w, h, Some(Paint::new(bcolor, a)), None);
            }
            from = edge;
        }
        if let Some(v) = r.value {
            let (x, y, w, h) = span(
                clampv(0.0),
                clampv(v),
                start + bh * (1.0 - thick) / 2.0,
                bh * thick,
            );
            bar(g, x, y, w, h, Some(Paint::solid(vcolor)), None);
            if labels {
                let p = scale.map(clampv(v));
                let text = k.label(v, most, Some(vc));
                if vertical {
                    let y = if v >= 0.0 {
                        p - 3.0
                    } else {
                        p + 3.0 + lstyle.ascent()
                    };
                    k.text(g, mid, y, text, &lstyle, TextAnchor::Middle);
                } else if v >= 0.0 {
                    k.text_mid(g, p + 4.0, mid, text, &lstyle, TextAnchor::Start);
                } else {
                    k.text_mid(g, p - 4.0, mid, text, &lstyle, TextAnchor::End);
                }
            }
        }
        if let Some(t) = r.target {
            let p = scale.map(clampv(t));
            let a = start + bh * (1.0 - tlen) / 2.0;
            let b = start + bh * (1.0 + tlen) / 2.0;
            let st = Stroke::new(tcolor, twidth);
            if vertical {
                g.line(a, p, b, p, st);
            } else {
                g.line(p, a, p, b, st);
            }
        }
        if cat.is_some() {
            if vertical {
                let t = k.fit(&r.name, &ax, rh - 2.0);
                k.text(
                    g,
                    mid,
                    plot.bottom() + 4.0 + ax.ascent(),
                    t,
                    &ax,
                    TextAnchor::Middle,
                );
            } else {
                let t = k.fit(&r.name, &name_style, plot.x - 10.0);
                k.text_mid(g, plot.x - 6.0, mid, t, &name_style, TextAnchor::End);
            }
        }
    }
    let base = Stroke::new(k.neutral(), 1.0);
    if vertical {
        g.line(plot.x, zero, plot.right(), zero, base);
    } else {
        g.line(zero, plot.y, zero, plot.bottom(), base);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thresholds_come_from_bands_or_the_target() {
        let pct = [60.0, 80.0, 100.0];
        assert_eq!(
            thresholds(&[], Some(200.0), &pct),
            vec![120.0, 160.0, 200.0]
        );
        assert_eq!(
            thresholds(&[Some(9.0), None, Some(3.0)], Some(200.0), &pct),
            vec![3.0, 9.0]
        );
        assert!(thresholds(&[], None, &pct).is_empty());
        assert_eq!(thresholds(&[], Some(10.0), &[0.0, 50.0, 0.0]), vec![5.0]);
    }
}
