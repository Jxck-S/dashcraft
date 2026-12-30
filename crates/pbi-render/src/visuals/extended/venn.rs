// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! The Venn diagram (`dashcraftVennDiagram`): up to four sets read from an
//! item and set membership table, drawn as fixed overlapping circles (one
//! to three sets; two sets optionally area-proportional) or four ellipses,
//! with the count of items in each region. With five sets or more the four
//! largest are drawn and a note says how many are not.
//!
//! Roles: `item` and `set` (columns; the query has one row per item and
//! set). At most 5,000 rows and 50 sets. Formatting: `colors` (`set1` …
//! `set4`), `layout.proportional`, `labels` (`show`, `fontSize`), Power
//! BI's `legend`.

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::{FRAC_1_SQRT_2, PI};

use crate::scene::{Group, Paint, Rect, Stroke, TextAnchor};

use super::{Kit, dot, key, polygon};

/// Most membership rows read.
pub const MAX_ROWS: usize = 5000;
/// Most distinct sets counted (four are drawn).
pub const MAX_SETS: usize = 50;

/// The four-set layout: four equal ellipses of semi-axes [`ELLIPSE_A`] and
/// [`ELLIPSE_B`] at 45°, the first and last centred at (∓[`ELLIPSE_U`],
/// [`ELLIPSE_V`]) leaning in, the middle two crossed at the origin, y down.
pub const ELLIPSE_A: f64 = 1.43;
pub const ELLIPSE_B: f64 = 0.68;
pub const ELLIPSE_U: f64 = 0.33;
pub const ELLIPSE_V: f64 = 0.38;

/// Each four-set ellipse's centre and lean (+1: its long axis down to the
/// right).
pub const ELLIPSES: [(f64, f64, f64); 4] = [
    (-ELLIPSE_U, ELLIPSE_V, 1.0),
    (0.0, 0.0, 1.0),
    (0.0, 0.0, -1.0),
    (ELLIPSE_U, ELLIPSE_V, -1.0),
];

/// The count's point of each of the fifteen regions of four sets (index:
/// the mask of its sets, bit j for drawn set j), in the ellipses' units.
pub const REGION_POINTS: [(f64, f64); 16] = [
    (0.0, 0.0),
    (-1.12, -0.01),
    (-0.44, -0.8),
    (-0.8, -0.42),
    (0.44, -0.8),
    (-0.8, 0.41),
    (0.0, -0.56),
    (-0.42, -0.18),
    (1.12, -0.01),
    (0.0, 1.13),
    (0.8, 0.41),
    (0.45, 0.79),
    (0.8, -0.42),
    (-0.45, 0.79),
    (0.42, -0.18),
    (0.0, 0.35),
];

/// Whether point (`x`, `y`), in the ellipses' units, is inside four-set
/// ellipse `j`.
pub fn in_ellipse(j: usize, x: f64, y: f64) -> bool {
    let Some(&(ex, ey, s)) = ELLIPSES.get(j) else {
        return false;
    };
    let (dx, dy) = (x - ex, y - ey);
    let (u, v) = ((dx + s * dy) * FRAC_1_SQRT_2, (dy - s * dx) * FRAC_1_SQRT_2);
    (u * u) / (ELLIPSE_A * ELLIPSE_A) + (v * v) / (ELLIPSE_B * ELLIPSE_B) <= 1.0
}

/// The area of the overlap of two circles of radii `a` and `b` whose
/// centres are `d` apart.
fn lens(a: f64, b: f64, d: f64) -> f64 {
    let ca = ((d * d + a * a - b * b) / (2.0 * d * a)).clamp(-1.0, 1.0);
    let cb = ((d * d + b * b - a * a) / (2.0 * d * b)).clamp(-1.0, 1.0);
    let k = ((-d + a + b) * (d + a - b) * (d - a + b) * (d + a + b)).max(0.0);
    a * a * ca.acos() + b * b * cb.acos() - 0.5 * k.sqrt()
}

/// The distance between the centres of two circles of radii `a` and `b`
/// whose overlap has the area π·`ab` (60 halvings): touching when `ab` is
/// 0, one inside the other when it is the smaller circle's whole area.
pub fn apart(a: f64, b: f64, ab: f64) -> f64 {
    let mut lo = (a - b).abs();
    let mut hi = a + b;
    if ab <= 0.0 {
        return hi;
    }
    if ab >= (a * a).min(b * b) {
        return lo;
    }
    let target = PI * ab;
    for _ in 0..60 {
        let d = (lo + hi) / 2.0;
        if lens(a, b, d) > target {
            lo = d;
        } else {
            hi = d;
        }
    }
    (lo + hi) / 2.0
}

/// Sets in first-seen order with their distinct items.
#[derive(Debug, Default)]
pub struct Sets {
    pub sets: Vec<(String, BTreeSet<String>)>,
}

impl Sets {
    pub fn add(&mut self, item: &str, set: &str) {
        match self.sets.iter().position(|(n, _)| n == set) {
            Some(i) => {
                if let Some((_, items)) = self.sets.get_mut(i) {
                    items.insert(item.to_owned());
                }
            }
            None if self.sets.len() < MAX_SETS => {
                self.sets
                    .push((set.to_owned(), BTreeSet::from([item.to_owned()])));
            }
            None => {}
        }
    }

    /// The four largest sets (ties: the first seen), in the order seen.
    pub fn drawn(&self) -> Vec<usize> {
        let mut ranked: Vec<usize> = (0..self.sets.len()).collect();
        let n = |i: &usize| self.sets.get(*i).map_or(0, |s| s.1.len());
        ranked.sort_by(|a, b| n(b).cmp(&n(a)).then(a.cmp(b)));
        let mut drawn: Vec<usize> = ranked.into_iter().take(4).collect();
        drawn.sort_unstable();
        drawn
    }

    /// The number of items in each region of the drawn sets (index: the
    /// mask of its sets, bit j for drawn set j).
    pub fn regions(&self, drawn: &[usize]) -> [usize; 16] {
        let mut masks: BTreeMap<&str, usize> = BTreeMap::new();
        for (j, d) in drawn.iter().enumerate().take(4) {
            if let Some((_, items)) = self.sets.get(*d) {
                for item in items {
                    *masks.entry(item.as_str()).or_insert(0) |= 1 << j;
                }
            }
        }
        let mut counts = [0_usize; 16];
        for m in masks.values() {
            if let Some(c) = counts.get_mut(*m) {
                *c += 1;
            }
        }
        counts
    }
}

pub(super) fn draw(k: &Kit<'_>, g: &mut Group) -> bool {
    let (Some(ic), Some(sc)) = (k.col("item"), k.col("set")) else {
        return false;
    };
    let mut sets = Sets::default();
    for row in k.rows(MAX_ROWS) {
        let (item, set) = (key(row, Some(ic)), key(row, Some(sc)));
        if !item.is_empty() && !set.is_empty() {
            sets.add(&item, &set);
        }
    }
    if sets.sets.is_empty() {
        return false;
    }
    let drawn = sets.drawn();
    let counts = sets.regions(&drawn);
    let colors: Vec<_> = (0..4)
        .map(|j| k.color("colors", &format!("set{}", j + 1), k.data_color(j)))
        .collect();
    let names: Vec<(String, _)> = drawn
        .iter()
        .zip(&colors)
        .filter_map(|(d, c)| sets.sets.get(*d).map(|s| (s.0.clone(), *c)))
        .collect();
    let mut area = k.legend(
        g,
        Rect::new(0.0, 0.0, k.w, k.h),
        true,
        Some(k.name(Some(sc))),
        names,
    );
    let ax = k.axis_style();
    let more = sets.sets.len() - drawn.len();
    if more > 0 {
        let note = if more == 1 {
            "1 more set not drawn".to_owned()
        } else {
            format!("{more} more sets not drawn")
        };
        let baseline = area.bottom() - 4.0 - ax.line_height() + ax.ascent();
        k.text(g, area.x + 4.0, baseline, note, &ax, TextAnchor::Start);
        area.height -= ax.line_height() + 4.0;
    }
    let (aw, ah) = (area.width - 8.0, area.height - 8.0);
    if aw < 16.0 || ah < 16.0 {
        return true;
    }
    let (cx, cy) = (area.x + area.width / 2.0, area.y + area.height / 2.0);
    let s3 = 3_f64.sqrt();
    let mut circles: Vec<(f64, f64, f64)> = Vec::new();
    let mut at: [Option<(f64, f64)>; 16] = [None; 16];
    let mut ellipses: Vec<Vec<(f64, f64)>> = Vec::new();
    let n_of = |j: usize| {
        drawn
            .get(j)
            .and_then(|d| sets.sets.get(*d))
            .map_or(1, |s| s.1.len())
    };
    match drawn.len() {
        4 => {
            let e = ((ELLIPSE_A * ELLIPSE_A + ELLIPSE_B * ELLIPSE_B) / 2.0).sqrt();
            let f = (aw / (2.0 * (ELLIPSE_U + e))).min(ah / (ELLIPSE_V + 2.0 * e));
            let to = |x: f64, y: f64| (cx + x * f, cy + (y - ELLIPSE_V / 2.0) * f);
            for &(ex, ey, s) in &ELLIPSES {
                let pts = (0..72)
                    .map(|i| {
                        let t = PI * f64::from(i) / 36.0;
                        let (u, v) = (ELLIPSE_A * t.cos(), ELLIPSE_B * t.sin());
                        to(
                            ex + (u - s * v) * FRAC_1_SQRT_2,
                            ey + (s * u + v) * FRAC_1_SQRT_2,
                        )
                    })
                    .collect();
                ellipses.push(pts);
            }
            for (m, p) in REGION_POINTS.iter().enumerate().skip(1) {
                if let Some(slot) = at.get_mut(m) {
                    *slot = Some(to(p.0, p.1));
                }
            }
        }
        1 => {
            circles.push((cx, cy, aw.min(ah) / 2.0));
            at[1] = Some((cx, cy));
        }
        2 if k.flag("layout", "proportional", false) => {
            let a = (n_of(0) as f64).sqrt();
            let b = (n_of(1) as f64).sqrt();
            let d = apart(a, b, counts[3] as f64);
            let (lo, hi) = ((-a).min(d - b), a.max(d + b));
            let f = (aw / (hi - lo)).min(ah / (2.0 * a.max(b)));
            let xa = cx - ((lo + hi) / 2.0) * f;
            let xb = xa + d * f;
            circles.push((xa, cy, a * f));
            circles.push((xb, cy, b * f));
            let (al, ar) = (xa - a * f, xa + a * f);
            let (bl, br) = (xb - b * f, xb + b * f);
            at[1] = Some(((al + al.max(bl.min(ar))) / 2.0, cy));
            at[2] = Some(((br + br.min(ar.max(bl))) / 2.0, cy));
            at[3] = Some(((al.max(bl) + ar.min(br)) / 2.0, cy));
        }
        2 => {
            let r = (aw / 3.0).min(ah / 2.0);
            circles.push((cx - r / 2.0, cy, r));
            circles.push((cx + r / 2.0, cy, r));
            at[1] = Some((cx - r, cy));
            at[2] = Some((cx + r, cy));
            at[3] = Some((cx, cy));
        }
        _ => {
            let r = (aw / 3.0).min(ah / (2.0 + s3 / 2.0));
            let gy = cy - (r * s3) / 12.0;
            circles.push((cx - r / 2.0, gy - r / (2.0 * s3), r));
            circles.push((cx + r / 2.0, gy - r / (2.0 * s3), r));
            circles.push((cx, gy + r / s3, r));
            for (j, c) in circles.iter().enumerate() {
                if let Some(slot) = at.get_mut(1 << j) {
                    *slot = Some((c.0 + (c.0 - cx) * s3 * 0.45, c.1 + (c.1 - gy) * s3 * 0.45));
                }
            }
            for (a, b) in [(0_usize, 1_usize), (0, 2), (1, 2)] {
                if let (Some(p), Some(q)) = (circles.get(a), circles.get(b)) {
                    let (mx, my) = ((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0);
                    if let Some(slot) = at.get_mut((1 << a) | (1 << b)) {
                        *slot = Some((mx + (mx - cx) * s3 * 0.5, my + (my - gy) * s3 * 0.5));
                    }
                }
            }
            at[7] = Some((cx, gy));
        }
    }
    for ((x, y, r), c) in circles.iter().zip(&colors) {
        dot(
            g,
            *x,
            *y,
            *r,
            Some(Paint::new(*c, 0.35)),
            Some(Stroke::new(*c, 1.0)),
        );
    }
    for (pts, c) in ellipses.iter().zip(&colors) {
        polygon(
            g,
            pts,
            Some(Paint::new(*c, 0.35)),
            Some(Stroke::new(*c, 1.0)),
        );
    }
    if k.flag("labels", "show", true) {
        let style = k.style(k.num("labels", "fontSize", 12.0, 8.0, 24.0), k.fg());
        let most = counts.iter().skip(1).copied().max().unwrap_or(0) as f64;
        for (m, p) in at.iter().enumerate().skip(1) {
            if let Some((x, y)) = p {
                let n = counts.get(m).copied().unwrap_or(0) as f64;
                k.text_mid(
                    g,
                    *x,
                    *y,
                    k.label(n, most, None),
                    &style,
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
    fn regions_count_items_by_membership() {
        let mut s = Sets::default();
        for (item, set) in [
            ("a", "X"),
            ("b", "X"),
            ("b", "Y"),
            ("c", "Y"),
            ("c", "Z"),
            ("b", "Z"),
        ] {
            s.add(item, set);
        }
        let drawn = s.drawn();
        assert_eq!(drawn, vec![0, 1, 2]);
        let r = s.regions(&drawn);
        assert_eq!((r[1], r[3], r[6], r[7]), (1, 0, 1, 1));
        assert_eq!(r.iter().sum::<usize>(), 3);
    }

    #[test]
    fn the_four_largest_sets_are_drawn() {
        let mut s = Sets::default();
        for (j, set) in ["A", "B", "C", "D", "E"].iter().enumerate() {
            for i in 0..=j {
                s.add(&format!("i{i}"), set);
            }
        }
        assert_eq!(s.drawn(), vec![1, 2, 3, 4]);
    }

    #[test]
    fn proportional_circles_overlap_by_the_shared_count() {
        // equal circles of area π sharing half of it
        let d = apart(1.0, 1.0, 0.5);
        assert!((lens(1.0, 1.0, d) - PI * 0.5).abs() < 1e-9);
        assert_eq!(apart(1.0, 2.0, 0.0), 3.0);
        assert_eq!(apart(1.0, 2.0, 5.0), 1.0);
    }

    #[test]
    fn region_points_lie_in_their_regions() {
        for (m, (x, y)) in REGION_POINTS.iter().enumerate().skip(1) {
            for j in 0..4 {
                assert_eq!(
                    in_ellipse(j, *x, *y),
                    m & (1 << j) != 0,
                    "region {m}, set {j}"
                );
            }
        }
    }
}
