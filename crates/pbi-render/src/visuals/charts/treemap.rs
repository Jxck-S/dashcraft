//! Treemaps (`treemap`).
//!
//! Roles: `Group` (or `Category`) → branches, `Details` → leaves inside
//! them, `Values` → sizes, `Legend`/`Series` → leaves per series value
//! colored by series; `Tooltips` are ignored. The query groups by
//! Group × Details, so each DataView row is a leaf.
//!
//! Layout, colors and labels: `docs/VISUALS.md`.
//!
//! Hit ids: every leaf is `DataPoint{series, row}`; a branch without
//! details is its own leaf.

use std::collections::HashMap;

use pbi_engine::ValueKey;

use crate::conditional::colors_by_category;
use crate::dataview::BLANK_LABEL;
use crate::scene::{Color, Group, Paint, Rect, RectNode, Stroke, TextAnchor};
use crate::text::TextStyle;

use super::colors::series_colors;
use super::format::{NumberStyle, data_label_in, shown_value};
use super::labels::{DataLabels, baseline_centered, line_height, tailor};
use super::legend::{Legend, LegendItem};
use super::{ChartCtx, DIMMED_OPACITY};

/// Most labels drawn (untrusted-input guard).
const MAX_LABELS: usize = 2_000;
/// Side margin of texts inside a rectangle.
const TEXT_INSET: f64 = 5.0;
/// Margin above the name of a branch.
const TEXT_TOP: f64 = 4.33;
/// Margin under the texts at the bottom.
const TEXT_BOTTOM: f64 = 2.0;
/// Shape of rectangle that the layout aims for.
const RATIO: f64 = std::f64::consts::GOLDEN_RATIO;
/// Width of the lines between branches.
const BRANCH_LINE: f64 = 1.5;
/// Opacity of the lines between leaves.
const LEAF_LINE_OPACITY: f64 = 0.3;

/// One sized rectangle.
#[derive(Debug, Clone, PartialEq)]
pub struct Leaf {
    /// Hit id `(series, index)`.
    pub series: usize,
    pub index: usize,
    /// Details / series label (empty for a branch without details).
    pub label: String,
    pub value: f64,
    pub formatted: String,
    pub format_string: Option<String>,
    pub color: Color,
    /// The highlighted value when another visual highlights this one.
    pub highlight: Option<f64>,
    /// Its formatted text (`None` when nothing highlights the chart).
    pub highlight_formatted: Option<String>,
}

/// A top-level rectangle (one group value).
#[derive(Debug, Clone, PartialEq)]
pub struct Branch {
    pub label: String,
    pub color: Color,
    pub total: f64,
    /// The branch has nested leaves (details or series).
    pub nested: bool,
    pub leaves: Vec<Leaf>,
}

/// Squarified layout of `values` in `rect`: one rectangle per value, in
/// input order (give values sorted descending for the classic look). The
/// rectangles aim for the golden ratio, as Power BI's do.
/// Non-positive and non-finite values get an empty rectangle.
pub fn squarify(values: &[f64], rect: Rect) -> Vec<Rect> {
    let n = values.len();
    let mut out = vec![Rect::new(rect.x, rect.y, 0.0, 0.0); n];
    let valid = |v: f64| v.is_finite() && v > 0.0;
    let total: f64 = values.iter().copied().filter(|v| valid(*v)).sum();
    if !(total.is_finite() && total > 0.0 && rect.width > 0.0 && rect.height > 0.0) {
        return out;
    }
    let scale = rect.width * rect.height / total;
    let items: Vec<(usize, f64)> = values
        .iter()
        .enumerate()
        .filter(|(_, v)| valid(**v))
        .map(|(i, v)| (i, v * scale))
        .filter(|(_, a)| a.is_finite() && *a > 0.0)
        .collect();
    let mut free = rect;
    let mut i = 0;
    while let Some(&(_, first)) = items.get(i) {
        let side = free.width.min(free.height).max(f64::MIN_POSITIVE);
        let (mut sum, mut hi, mut lo) = (first, first, first);
        let mut worst = worst_ratio(sum, hi, lo, side);
        let mut j = i + 1;
        while let Some(&(_, a)) = items.get(j) {
            let (s2, h2, l2) = (sum + a, hi.max(a), lo.min(a));
            let w2 = worst_ratio(s2, h2, l2, side);
            if w2 > worst {
                break;
            }
            (sum, hi, lo, worst) = (s2, h2, l2, w2);
            j += 1;
        }
        let row = items.get(i..j).unwrap_or_default();
        let last = j == items.len();
        if free.width > free.height {
            // A column along the left edge.
            let w = if last {
                free.width
            } else {
                (sum / free.height).min(free.width)
            };
            let mut y = free.y;
            for (k, (idx, a)) in row.iter().enumerate() {
                let h = if k + 1 == row.len() {
                    free.bottom() - y
                } else {
                    a / w
                };
                if let Some(slot) = out.get_mut(*idx) {
                    *slot = Rect::new(free.x, y, w, h.max(0.0));
                }
                y += h;
            }
            free = Rect::new(free.x + w, free.y, (free.width - w).max(0.0), free.height);
        } else {
            // A row along the top edge.
            let h = if last {
                free.height
            } else {
                (sum / free.width).min(free.height)
            };
            let mut x = free.x;
            for (k, (idx, a)) in row.iter().enumerate() {
                let w = if k + 1 == row.len() {
                    free.right() - x
                } else {
                    a / h
                };
                if let Some(slot) = out.get_mut(*idx) {
                    *slot = Rect::new(x, free.y, w.max(0.0), h);
                }
                x += w;
            }
            free = Rect::new(free.x, free.y + h, free.width, (free.height - h).max(0.0));
        }
        i = j;
    }
    out
}

fn worst_ratio(sum: f64, hi: f64, lo: f64, side: f64) -> f64 {
    let s2 = sum * sum;
    let w2 = side * side;
    (w2 * hi * RATIO / s2).max(s2 / (w2 * lo * RATIO))
}

fn cell_text(c: Option<&crate::dataview::CellValue>) -> String {
    match c {
        Some(c) if !c.formatted.is_empty() => c.formatted.clone(),
        Some(c) if !c.is_blank() => c.raw.to_string(),
        _ => BLANK_LABEL.to_owned(),
    }
}

/// The branches of a treemap, sorted by size (see the module docs).
pub fn branches(cc: &ChartCtx<'_>) -> Vec<Branch> {
    let data = cc.data;
    let Some(cat) = cc.dataview().and_then(|dv| dv.categorical.as_ref()) else {
        return Vec::new();
    };
    if data.series.is_empty() {
        return Vec::new();
    }
    let dv = cc.dataview();
    let role_of = |meta_idx: usize, role: &str| {
        dv.and_then(|dv| dv.meta(meta_idx))
            .is_some_and(|m| m.roles.iter().any(|r| r == role))
    };
    let details: Option<usize> = cat
        .categories
        .iter()
        .position(|c| role_of(c.meta_idx, "Details"));
    let mut groups: Vec<usize> = (0..cat.categories.len())
        .filter(|c| Some(*c) != details)
        .collect();
    let details = if groups.is_empty() {
        groups.extend(details);
        None
    } else {
        details
    };
    let legend = data.series_meta.is_some();
    let colors = cc.data_point_colors();
    let resolver = cc.resolver();
    let series_palette = series_colors(&colors, data, resolver);
    let mut out: Vec<Branch> = Vec::new();
    let mut by_key: HashMap<Vec<ValueKey>, usize> = HashMap::new();
    let mut explicit: Vec<(Option<Color>, Option<Color>, Vec<ValueKey>)> = Vec::new();
    let mut scattered = false;
    for i in 0..data.len() {
        let mut leaves = Vec::new();
        let series: Vec<usize> = if legend {
            (0..data.series.len()).collect()
        } else {
            vec![0]
        };
        for s in series {
            let Some(sd) = data.series.get(s) else {
                continue;
            };
            let Some(v) = sd.value(i).filter(|v| *v > 0.0) else {
                continue;
            };
            let mut label = details
                .and_then(|d| cat.categories.get(d))
                .map(|c| cell_text(c.values.get(i)))
                .unwrap_or_default();
            if legend {
                let name = sd.series_label.clone().unwrap_or_else(|| sd.name.clone());
                label = if label.is_empty() {
                    name
                } else {
                    format!("{label} {name}")
                };
            }
            leaves.push(Leaf {
                series: s,
                index: i,
                label,
                value: v,
                formatted: sd.formatted(i).to_owned(),
                format_string: sd.format_at(i).map(str::to_owned),
                color: sd.conditional_fill(i).unwrap_or_else(|| {
                    series_palette
                        .get(s)
                        .copied()
                        .unwrap_or_else(|| resolver.data_color(s))
                }),
                highlight: sd.highlight(i),
                highlight_formatted: sd.is_highlighted().then(|| sd.highlight_text(i).to_owned()),
            });
        }
        if leaves.is_empty() {
            continue;
        }
        let key: Vec<ValueKey> = groups
            .iter()
            .map(|g| {
                cat.categories
                    .get(*g)
                    .and_then(|c| c.values.get(i))
                    .map_or(ValueKey::Blank, |c| ValueKey::from(&c.raw))
            })
            .collect();
        let at = match by_key.get(&key) {
            Some(at) => {
                scattered |= at + 1 != out.len();
                *at
            }
            None => {
                let label = groups
                    .iter()
                    .filter_map(|g| cat.categories.get(*g))
                    .map(|c| cell_text(c.values.get(i)))
                    .collect::<Vec<_>>()
                    .join(" ");
                let fields: Vec<_> = data
                    .category_fields(i)
                    .into_iter()
                    .enumerate()
                    .filter(|(c, _)| groups.contains(c))
                    .map(|(_, f)| f)
                    .collect();
                let rule = data.series.first().and_then(|s| s.conditional_fill(i));
                explicit.push((colors.scoped_color(&fields), rule, key.clone()));
                out.push(Branch {
                    label,
                    color: Color::BLACK,
                    total: 0.0,
                    nested: details.is_some() || legend,
                    leaves: Vec::new(),
                });
                by_key.insert(key, out.len() - 1);
                out.len() - 1
            }
        };
        if let Some(b) = out.get_mut(at) {
            b.total += leaves.iter().map(|l| l.value).sum::<f64>();
            b.leaves.extend(leaves);
        }
    }
    let mut order: Vec<_> = out.into_iter().zip(explicit).collect();
    if scattered {
        order.sort_by(|a, b| b.0.total.total_cmp(&a.0.total));
    }
    let default = colors.every_point_color();
    let mut next = 0usize;
    let mut sorted = Vec::with_capacity(order.len());
    let by_category = colors_by_category(cc.visual.visual);
    for (mut b, (own, rule, key)) in order {
        let explicit = own.or(rule.filter(|_| by_category));
        let color = explicit
            .or(default)
            .unwrap_or_else(|| resolver.data_color(colors.slot(&key, &mut next)));
        b.color = own.or(rule).unwrap_or(color);
        b.leaves.sort_by(|x, y| y.value.total_cmp(&x.value));
        if !legend {
            for l in &mut b.leaves {
                l.color = b.color;
            }
        }
        sorted.push(b);
    }
    sorted.sort_by(|a, b| b.total.total_cmp(&a.total));
    sorted
}

/// Renders a treemap.
pub fn render(cc: &ChartCtx<'_>) -> Group {
    let mut g = Group::new();
    let branches = branches(cc);
    let mut area = cc.area;
    let fonts = cc.fonts();
    let o = cc.objects();
    let legend_items: Vec<LegendItem> = if cc.data.series_meta.is_some() {
        let palette = series_colors(&cc.data_point_colors(), cc.data, cc.resolver());
        cc.data
            .series
            .iter()
            .zip(palette)
            .map(|(s, color)| LegendItem {
                line: None,
                mark: None,
                label: s.series_label.clone().unwrap_or_else(|| s.name.clone()),
                color,
            })
            .collect()
    } else {
        branches
            .iter()
            .map(|b| LegendItem {
                line: None,
                mark: None,
                label: b.label.clone(),
                color: b.color,
            })
            .collect()
    };
    let legend_title = cc
        .data
        .series_meta
        .as_ref()
        .map(|m| m.display_name.clone())
        .or_else(|| {
            cc.data
                .category_metas
                .first()
                .map(|m| m.display_name.clone())
        });
    if let Some(legend) =
        Legend::read_plain(&cc.props, false, legend_title, legend_items, cc.area.height)
    {
        area = legend.draw(&mut g, area, fonts).plot;
    }
    if branches.is_empty() || area.width < 2.0 || area.height < 2.0 {
        return g;
    }
    let white = |object: &str, class: &str| TextStyle {
        color: Color::WHITE,
        ..o.text_style(object, class)
    };
    let show_cat = o.bool("categoryLabels", "show").unwrap_or(true);
    let cat_style = white("categoryLabels", "label");
    let labels = DataLabels::read(&cc.props, false);
    let value_style = white("labels", "smallLightLabel");
    let opacity = cc.selection_opacity();
    let highlighted = cc.data.has_highlights();
    let max_abs = branches
        .iter()
        .flat_map(|b| b.leaves.iter().map(|l| l.value.abs()))
        .fold(0.0, f64::max);

    let totals: Vec<f64> = branches.iter().map(|b| b.total).collect();
    let rects = squarify(&totals, area);
    let mut tiles = Group::new().with_class("pbi-treemap");
    let mut texts = Group::new().with_class("pbi-data-labels");
    let mut labels_left = MAX_LABELS;
    let lh = line_height(&cat_style);
    let vlh = line_height(&value_style);
    for (b, br) in branches.iter().zip(&rects) {
        let outer = *br;
        if outer.width <= 0.0 || outer.height <= 0.0 {
            continue;
        }
        let values: Vec<f64> = b.leaves.iter().map(|l| l.value).collect();
        let leaf_rects = if b.nested {
            squarify(&values, outer)
        } else {
            vec![outer]
        };
        for (l, lr) in b.leaves.iter().zip(&leaf_rects) {
            let r = *lr;
            if r.width <= 0.0 || r.height <= 0.0 {
                continue;
            }
            let mut lg = Group::new().with_id(cc.hit(l.series, l.index));
            if let Some(op) = opacity
                .as_ref()
                .and_then(|o| o.get(l.index))
                .filter(|o| **o < 1.0)
            {
                lg = lg.with_opacity(*op);
            }
            let tile = RectNode::new(r).fill(Paint::solid(l.color));
            let line = if b.nested {
                Stroke::new(Color::WHITE, 1.0).with_opacity(LEAF_LINE_OPACITY)
            } else {
                Stroke::new(Color::WHITE, BRANCH_LINE)
            };
            if highlighted {
                // Dimmed tile; the highlighted share drawn solid from the
                // bottom, its height in proportion.
                let mut dimmed = Group::new().with_opacity(DIMMED_OPACITY);
                dimmed.push(tile);
                lg.push(dimmed);
                let ratio = l
                    .highlight
                    .filter(|h| h.is_finite() && l.value > 0.0)
                    .map_or(0.0, |h| (h.abs() / l.value).clamp(0.0, 1.0));
                if ratio > 0.0 {
                    let h = r.height * ratio;
                    lg.push(
                        RectNode::new(Rect::new(r.x, r.bottom() - h, r.width, h))
                            .fill(Paint::solid(l.color)),
                    );
                }
            } else {
                lg.push(tile);
            }
            lg.push(RectNode::new(r).stroke(line));
            tiles.push(lg);
        }
        let room = outer.width - 2.0 * TEXT_INSET;
        let mut header_bottom = outer.y;
        if show_cat && labels_left > 0 && room > 4.0 && outer.height >= lh + TEXT_TOP {
            let text = tailor(fonts, &b.label, &cat_style, room);
            if !text.is_empty() {
                labels_left -= 1;
                texts.text(
                    outer.x + TEXT_INSET,
                    baseline_centered(&cat_style, outer.y + TEXT_TOP + lh / 2.0),
                    text,
                    cat_style.clone(),
                    TextAnchor::Start,
                );
                header_bottom = outer.y + TEXT_TOP + lh;
            }
        }
        if labels.show
            && !b.nested
            && labels_left > 0
            && let Some(l) = b.leaves.first()
        {
            let text = value_text(l, &labels, max_abs, cc.culture());
            let bottom = outer.bottom() - TEXT_BOTTOM;
            if bottom - vlh >= header_bottom && room > 4.0 && !text.is_empty() {
                let text = tailor(fonts, &text, &value_style, room);
                labels_left = labels_left.saturating_sub(1);
                texts.text(
                    outer.x + TEXT_INSET,
                    baseline_centered(&value_style, bottom - vlh / 2.0),
                    text,
                    value_style.clone(),
                    TextAnchor::Start,
                );
            }
        }
        if !b.nested {
            continue;
        }
        // Leaf labels (and values) at the bottom left.
        for (l, lr) in b.leaves.iter().zip(&leaf_rects) {
            if labels_left == 0 {
                break;
            }
            let r = *lr;
            let room = r.width - 2.0 * TEXT_INSET;
            let bottom = r.bottom() - TEXT_BOTTOM;
            // Keep clear of the branch label.
            let top_limit = if (r.y - outer.y).abs() < 1.0 {
                header_bottom.max(r.y)
            } else {
                r.y
            };
            if room <= 4.0 {
                continue;
            }
            let mut parts = Vec::new();
            if show_cat && !l.label.is_empty() {
                parts.push(l.label.clone());
            }
            let value = value_text(l, &labels, max_abs, cc.culture());
            if labels.show && !value.is_empty() {
                parts.push(value);
            }
            let text = tailor(fonts, &parts.join(" "), &value_style, room);
            if !text.is_empty() && bottom - vlh >= top_limit {
                labels_left -= 1;
                texts.text(
                    r.x + TEXT_INSET,
                    baseline_centered(&value_style, bottom - vlh / 2.0),
                    text,
                    value_style.clone(),
                    TextAnchor::Start,
                );
            }
        }
    }
    g.push(tiles);
    g.push(texts);
    g
}

fn value_text(
    l: &Leaf,
    labels: &DataLabels,
    max_abs: f64,
    culture: &pbi_locale::Culture,
) -> String {
    let Some((value, text)) = shown_value(
        l.value,
        &l.formatted,
        l.highlight,
        l.highlight_formatted.as_deref(),
    ) else {
        return String::new();
    };
    data_label_in(
        value,
        text,
        max_abs,
        &NumberStyle::from_format_in(l.format_string.as_deref(), culture),
        labels.unit,
        labels.precision,
        culture,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(r: &Rect) -> f64 {
        r.width * r.height
    }

    #[test]
    fn squarified_rectangles_tile_the_area_proportionally() {
        let bounds = Rect::new(0.0, 0.0, 600.0, 400.0);
        let values = [6.0, 6.0, 4.0, 3.0, 2.0, 2.0, 1.0];
        let rects = squarify(&values, bounds);
        let total: f64 = values.iter().sum();
        for (v, r) in values.iter().zip(&rects) {
            let expected = v / total * 240_000.0;
            assert!((area(r) - expected).abs() < 1e-6, "{r:?}");
            assert!(bounds.contains_rect(r, 1e-9), "{r:?}");
        }
        // The worked example of the paper (6 × 4, scaled by 100): the two
        // 6s make a column filling the left half, then 4 and 3 a row on
        // top of the right half.
        assert_eq!((rects[0].x, rects[1].x), (0.0, 0.0));
        assert!((rects[0].width - 300.0).abs() < 1e-9);
        assert!((rects[1].y - 200.0).abs() < 1e-9);
        assert!((rects[2].x - 300.0).abs() < 1e-9 && rects[2].y == 0.0);
        assert!((rects[3].y - rects[2].y).abs() < 1e-9 && rects[3].x > rects[2].x);
        // No two rectangles overlap.
        for (a, ra) in rects.iter().enumerate() {
            for rb in rects.iter().skip(a + 1) {
                let overlap = ra.intersect(rb).map_or(0.0, |r| area(&r));
                assert!(overlap < 1e-6, "{ra:?} {rb:?}");
            }
        }
        let odd = squarify(&[1.0, f64::NAN, -2.0, 0.0, 3.0], bounds);
        assert_eq!(area(&odd[1]) + area(&odd[2]) + area(&odd[3]), 0.0);
        assert!((area(&odd[0]) + area(&odd[4]) - 240_000.0).abs() < 1e-6);
        assert!(squarify(&[1.0], Rect::new(0.0, 0.0, 0.0, 10.0))[0].is_empty());
        assert!(squarify(&[], bounds).is_empty());
    }
}
