// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! The Marimekko chart (`dashcraftMarimekkoChart`): 100% stacked columns
//! whose widths are the categories' shares of the total, so every
//! segment's area is its share of the whole.
//!
//! Roles: `category` and `series` (columns) and `value` (a measure); only
//! positive values count. At most 3,000 rows, 50 categories and 20 series.
//! Formatting: `colors` (`series1` … `series6`, `default`), `labels`
//! (`show`, `fontSize`), Power BI's `legend`, `columns` (`sort`: widest
//! first, `widthAxis`: the widths' shares along the top), `valueAxis`
//! (`gridlines`, `grid`).

use crate::scene::{Group, Paint, Rect, Stroke, TextAnchor};

use super::{Kit, bar, label, value};

pub const MAX_ROWS: usize = 3000;
pub const MAX_CATEGORIES: usize = 50;
pub const MAX_SERIES: usize = 20;

/// Categories, series and the positive sums by category, then series.
#[derive(Debug, Default, PartialEq)]
pub struct Mekko {
    pub categories: Vec<String>,
    pub series: Vec<String>,
    pub cells: Vec<Vec<f64>>,
}

impl Mekko {
    /// Adds `v` (positive values only) to a category and series, both in
    /// first-seen order and capped.
    pub fn add(&mut self, cat: &str, ser: &str, v: Option<f64>) {
        let ci = match self.categories.iter().position(|c| c == cat) {
            Some(i) => i,
            None if self.categories.len() < MAX_CATEGORIES => {
                self.categories.push(cat.to_owned());
                self.cells.push(Vec::new());
                self.categories.len() - 1
            }
            None => return,
        };
        let si = match self.series.iter().position(|s| s == ser) {
            Some(i) => i,
            None if self.series.len() < MAX_SERIES => {
                self.series.push(ser.to_owned());
                self.series.len() - 1
            }
            None => return,
        };
        if let Some(row) = self.cells.get_mut(ci) {
            if row.len() <= si {
                row.resize(si + 1, 0.0);
            }
            if let (Some(slot), Some(v)) = (row.get_mut(si), v.filter(|v| *v > 0.0)) {
                *slot += v;
            }
        }
    }

    pub fn cell(&self, ci: usize, si: usize) -> f64 {
        self.cells
            .get(ci)
            .and_then(|r| r.get(si))
            .copied()
            .unwrap_or(0.0)
    }

    /// Each category's total.
    pub fn totals(&self) -> Vec<f64> {
        self.cells.iter().map(|r| r.iter().sum()).collect()
    }
}

pub(super) fn draw(k: &Kit<'_>, g: &mut Group) -> bool {
    let Some(vc) = k.col("value") else {
        return false;
    };
    let (cc, sc) = (k.col("category"), k.col("series"));
    let mut m = Mekko::default();
    for row in k.rows(MAX_ROWS) {
        let cat = cc.map(|c| label(row, Some(c))).unwrap_or_default();
        let ser = sc.map(|c| label(row, Some(c))).unwrap_or_default();
        m.add(&cat, &ser, value(row, Some(vc)));
    }
    let totals = m.totals();
    let grand: f64 = totals.iter().sum();
    if !(grand > 0.0 && grand.is_finite()) {
        return false;
    }
    let default = k.o.color("colors", "default");
    let colors: Vec<_> = (0..m.series.len())
        .map(|i| {
            let base = default.unwrap_or_else(|| k.data_color(i));
            if i < 6 {
                k.color("colors", &format!("series{}", i + 1), base)
            } else {
                base
            }
        })
        .collect();
    let mut area = Rect::new(0.0, 0.0, k.w, k.h);
    if sc.is_some() {
        let items = m
            .series
            .iter()
            .cloned()
            .zip(colors.iter().copied())
            .collect();
        area = k.legend(g, area, true, Some(k.name(sc)), items);
    }
    let ax = k.axis_style();
    let lh = ax.line_height();
    let pct = |t: f64| format!("{t:.0}%");
    let width_axis = k.flag("columns", "widthAxis", false);
    let x0 = area.x + 4.0 + k.tw(&pct(100.0), &ax) + 6.0;
    let x1 = area.right() - 4.0;
    let y0 = area.y + lh / 2.0 + 2.0 + if width_axis { lh + 4.0 } else { 0.0 };
    let y1 = area.bottom() - 4.0 - if cc.is_some() { lh + 4.0 } else { 0.0 };
    let (pw, ph) = (x1 - x0, y1 - y0);
    if pw < 8.0 || ph < 8.0 {
        return true;
    }
    let grid = k
        .flag("valueAxis", "gridlines", true)
        .then(|| k.grid("valueAxis"));
    for t in [0.0, 25.0, 50.0, 75.0, 100.0] {
        let y = y1 - ph * t / 100.0;
        if let Some(st) = &grid {
            g.line(x0, y, x1, y, st.clone());
        }
        k.text_mid(g, x0 - 6.0, y, pct(t), &ax, TextAnchor::End);
    }
    if width_axis {
        for t in [0.0, 25.0, 50.0, 75.0, 100.0] {
            let x = x0 + pw * t / 100.0;
            let anchor = if t <= 0.0 {
                TextAnchor::Start
            } else if t >= 100.0 {
                TextAnchor::End
            } else {
                TextAnchor::Middle
            };
            g.line(x, y0 - 3.0, x, y0, Stroke::new(k.neutral(), 1.0));
            k.text(g, x, y0 - 5.0, pct(t), &ax, anchor);
        }
    }
    let mut order: Vec<usize> = (0..m.categories.len()).collect();
    if k.flag("columns", "sort", false) {
        let total = |i: &usize| totals.get(*i).copied().unwrap_or(0.0);
        order.sort_by(|a, b| total(b).total_cmp(&total(a)).then(a.cmp(b)));
    }
    let show_labels = k.flag("labels", "show", true);
    let lstyle = k.style(k.num("labels", "fontSize", 9.0, 8.0, 20.0), k.bg());
    let name_style = k.style(9.0, k.fg2());
    let mut x = x0;
    for ci in order {
        let (Some(&total), Some(name)) = (totals.get(ci), m.categories.get(ci)) else {
            continue;
        };
        if total.is_nan() || total <= 0.0 {
            continue;
        }
        let cw = pw * total / grand;
        let inner = if cw >= 3.0 { cw - 1.0 } else { cw };
        let mut base = y1;
        for si in 0..m.series.len() {
            let v = m.cell(ci, si);
            if v.is_nan() || v <= 0.0 {
                continue;
            }
            let share = v / total;
            let sh = ph * share;
            let color = colors.get(si).copied().unwrap_or_else(|| k.data_color(si));
            bar(g, x, base - sh, inner, sh, Some(Paint::solid(color)), None);
            if show_labels {
                let t = pct(share * 100.0);
                if k.tw(&t, &lstyle) + 4.0 <= inner && sh >= lstyle.line_height() + 2.0 {
                    k.text_mid(
                        g,
                        x + inner / 2.0,
                        base - sh / 2.0,
                        t,
                        &lstyle,
                        TextAnchor::Middle,
                    );
                }
            }
            base -= sh;
        }
        if cc.is_some() {
            let t = k.fit(name, &name_style, cw - 2.0);
            k.text(
                g,
                x + cw / 2.0,
                y1 + 4.0 + name_style.ascent(),
                t,
                &name_style,
                TextAnchor::Middle,
            );
        }
        x += cw;
    }
    g.line(x0, y1, x1, y1, Stroke::new(k.neutral(), 1.0));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_positive_values_by_category_and_series() {
        let mut m = Mekko::default();
        m.add("A", "x", Some(2.0));
        m.add("A", "y", Some(3.0));
        m.add("B", "x", Some(5.0));
        m.add("A", "x", Some(1.0));
        m.add("B", "y", Some(-4.0));
        m.add("B", "y", None);
        assert_eq!(m.categories, ["A", "B"]);
        assert_eq!(m.series, ["x", "y"]);
        assert_eq!(m.totals(), vec![6.0, 5.0]);
        assert_eq!(m.cell(1, 1), 0.0);
        assert_eq!(m.cell(9, 9), 0.0);
    }

    #[test]
    fn categories_and_series_are_capped() {
        let mut m = Mekko::default();
        for i in 0..(MAX_CATEGORIES + 10) {
            m.add(&format!("c{i}"), &format!("s{i}"), Some(1.0));
        }
        assert_eq!(m.categories.len(), MAX_CATEGORIES);
        assert_eq!(m.series.len(), MAX_SERIES);
    }
}
