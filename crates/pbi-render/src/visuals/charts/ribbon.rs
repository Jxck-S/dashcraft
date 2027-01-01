//! Ribbon charts (`ribbonChart`): stacked columns whose series are ranked by
//! value within each category (largest on top), joined between adjacent
//! categories by smooth cubic Bézier ribbons.

use std::collections::HashMap;

use crate::scene::{Color, Group, Paint, PathBuilder, PathNode, Rect, Stroke, TextAnchor};

use super::bar::{
    BarStyle, Segment, bar_color, bar_domain, inside_style, number_style, push_bar, series_legend,
    split_series,
};
use super::cartesian::{self, Spec};
use super::colors::series_colors;
use super::format::{NumberStyle, data_label_in};
use super::labels::{DataLabels, baseline_centered, line_height, width};
use super::{ChartCtx, ChartData, DIMMED_OPACITY, Stacking};

/// Room a label needs beside its text inside a segment.
const LABEL_ROOM: f64 = 2.0;
/// How far the control points of a ribbon lie from its ends, as a share of its length.
const BEND: f64 = 0.7;
/// Opacity without `ribbon.transparency`.
const DEFAULT_RIBBON_OPACITY: f64 = 0.7;

/// Ranks series segments per category: positive segments ascend from `0` so the
/// largest series sits on top; negative segments descend below `0` cleanly.
fn ranked_segments(
    data: &ChartData,
    series: &[usize],
    categories: std::ops::Range<usize>,
) -> Vec<Segment> {
    let mut out = Vec::new();
    for cat in categories {
        let mut pos: Vec<(usize, f64, Option<f64>)> = Vec::new();
        let mut neg: Vec<(usize, f64, Option<f64>)> = Vec::new();
        for &s in series {
            let Some(v) = data.series.get(s).and_then(|sd| sd.value(cat)) else {
                continue;
            };
            let h = data.series.get(s).and_then(|sd| sd.highlight(cat));
            if v >= 0.0 {
                pos.push((s, v, h));
            } else {
                neg.push((s, v, h));
            }
        }
        // Smallest at the base, largest at the top (highest `to`).
        pos.sort_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)));
        neg.sort_by(|a, b| b.1.total_cmp(&a.1).then(b.0.cmp(&a.0)));

        let mut acc = 0.0;
        for (s, v, h) in pos {
            let highlight = h.and_then(|hv| {
                let c = hv.clamp(0.0, v);
                (c != 0.0).then_some((acc, acc + c))
            });
            out.push(Segment {
                series: s,
                category: cat,
                from: acc,
                to: acc + v,
                value: v,
                slot: (0, 1),
                highlight,
            });
            acc += v;
        }

        let mut neg_acc = 0.0;
        for (s, v, h) in neg {
            let highlight = h.and_then(|hv| {
                let c = hv.clamp(v, 0.0);
                (c != 0.0).then_some((neg_acc, neg_acc + c))
            });
            out.push(Segment {
                series: s,
                category: cat,
                from: neg_acc,
                to: neg_acc + v,
                value: v,
                slot: (0, 1),
                highlight,
            });
            neg_acc += v;
        }
    }
    out
}

fn ribbon_opacity(cc: &ChartCtx<'_>) -> f64 {
    cc.objects()
        .number("ribbon", "transparency")
        .map_or(DEFAULT_RIBBON_OPACITY, |t| {
            (1.0 - t / 100.0).clamp(0.05, 1.0)
        })
}

fn push_ribbons(
    g: &mut Group,
    cc: &ChartCtx<'_>,
    layout: &cartesian::Layout,
    segs: &[Segment],
    colors: &[Color],
    style: &BarStyle,
    base_opacity: f64,
) {
    let mut by_key: HashMap<(usize, usize), Rect> = HashMap::with_capacity(segs.len());
    for seg in segs {
        if seg.value == 0.0 {
            continue;
        }
        let Some((x, w)) = layout.x.bar_slot(cc, seg.category) else {
            continue;
        };
        let ya = layout.y.scale.map_clamped(seg.from);
        let yb = layout.y.scale.map_clamped(seg.to);
        by_key.insert(
            (seg.series, seg.category),
            Rect::new(x, ya.min(yb), w, (yb - ya).abs()),
        );
    }

    let o = cc.objects();
    let show_border = o.bool("ribbon", "showBorder").unwrap_or(false);
    let border_color = o.color("ribbon", "borderColor");
    let custom_fill = (!o.bool("ribbon", "matchSeriesColor").unwrap_or(true))
        .then(|| o.color("ribbon", "fill"))
        .flatten();

    let mut ribbons = Group::new().with_class("pbi-ribbons");
    let visible = layout.x.visible(cc.data.len());
    let mut cats: Vec<(usize, f64)> = visible
        .filter_map(|c| Some((c, layout.x.bar_slot(cc, c)?.0)))
        .collect();
    cats.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut by_category: HashMap<usize, Vec<&Segment>> = HashMap::new();
    for seg in segs {
        by_category.entry(seg.category).or_default().push(seg);
    }
    for pair in cats.windows(2) {
        let (c1, c2) = (pair[0].0, pair[1].0);
        // Draw transitions for segments present in both adjacent categories.
        let mut active: Vec<(&Segment, Rect, Rect)> = by_category
            .get(&c1)
            .into_iter()
            .flatten()
            .filter_map(|s| {
                let r1 = by_key.get(&(s.series, c1)).copied()?;
                let r2 = by_key.get(&(s.series, c2)).copied()?;
                Some((*s, r1, r2))
            })
            .collect();
        // Lower-ranked segments first so top-ranked ribbons read clearly across crossings.
        active.sort_by(|a, b| b.1.y.total_cmp(&a.1.y));
        for (seg, r1, r2) in active {
            let (x1, x2) = (r1.right(), r2.x);
            if x2 <= x1 {
                continue;
            }
            let bend = (x2 - x1) * BEND;
            let (m1, m2) = (x1 + bend, x2 - bend);
            let (y1_top, y1_bot) = (r1.y, r1.bottom());
            let (y2_top, y2_bot) = (r2.y, r2.bottom());
            let mut pb = PathBuilder::new();
            pb.move_to(x1, y1_top)
                .cubic_to(m1, y1_top, m2, y2_top, x2, y2_top)
                .line_to(x2, y2_bot)
                .cubic_to(m2, y2_bot, m1, y1_bot, x1, y1_bot)
                .close();

            let color = custom_fill.unwrap_or_else(|| bar_color(cc, colors, seg.series, c1));
            let sel_mul = match &style.opacity {
                Some(op) => op
                    .get(c1)
                    .copied()
                    .unwrap_or(1.0)
                    .min(op.get(c2).copied().unwrap_or(1.0)),
                None => 1.0,
            };
            let hl_mul = if style.highlighted {
                DIMMED_OPACITY
            } else {
                1.0
            };
            let alpha = (base_opacity * sel_mul * hl_mul).clamp(0.04, 1.0);
            let mut node = PathNode::new(pb.build()).fill(Paint::new(color, alpha));
            if show_border {
                node = node.stroke(Stroke::new(border_color.unwrap_or(color), 0.75));
            }
            ribbons.push(node);
        }
    }
    g.push(ribbons);
}

/// Renders a ribbon chart (`ribbonChart`).
pub fn render(cc: &ChartCtx<'_>) -> Group {
    let mut g = Group::new();
    let data = cc.data;
    let fonts = cc.fonts();
    let colors = series_colors(&cc.data_point_colors(), data, cc.resolver());
    let mut area = cc.area;
    if let Some(legend) = series_legend(cc, &colors) {
        area = legend.draw(&mut g, area, fonts).plot;
    }
    if area.is_empty() || area.width < 4.0 || area.height < 4.0 {
        return g;
    }

    let (series, _) = split_series(data, false);
    let domain = bar_domain(data, &series, Stacking::Stacked);
    let culture = cc.culture();
    let spec = Spec {
        domain,
        domain2: None,
        style: number_style(data, &series, Stacking::Stacked, culture),
        style2: NumberStyle::from_format_in(None, culture),
        allow_continuous: true,
        bars: true,
        above: None,
        below: None,
        single: false,
        marker: 0.0,
    };
    let layout = cartesian::layout(cc, area, &spec);
    layout.draw_axes(cc, &mut g);

    let visible = layout.x.visible(data.len());
    let segs = ranked_segments(data, &series, visible);
    let style = BarStyle::of(cc);
    let r_opacity = ribbon_opacity(cc);

    push_ribbons(&mut g, cc, &layout, &segs, &colors, &style, r_opacity);

    let mut bars = Group::new().with_class("pbi-bars");
    for seg in &segs {
        let Some((x, w)) = layout.x.bar_slot(cc, seg.category) else {
            continue;
        };
        let rect_of = |from: f64, to: f64| {
            let (ya, yb) = (
                layout.y.scale.map_clamped(from),
                layout.y.scale.map_clamped(to),
            );
            Rect::new(x, ya.min(yb), w, (yb - ya).abs())
        };
        push_bar(
            &mut bars,
            cc,
            rect_of(seg.from, seg.to),
            bar_color(cc, &colors, seg.series, seg.category),
            seg,
            &style,
            rect_of,
        );
    }
    g.push(bars);

    let labels = DataLabels::read(&cc.props, false);
    if labels.show {
        let max_abs = segs.iter().map(|s| s.value.abs()).fold(0.0, f64::max);
        let lh = line_height(&labels.style);
        let mut lg = Group::new().with_class("pbi-data-labels");
        for seg in &segs {
            let (Some(s), Some((x, w))) = (
                data.series.get(seg.series),
                layout.x.bar_slot(cc, seg.category),
            ) else {
                continue;
            };
            let Some((value, formatted)) = s.label_value(seg.category) else {
                continue;
            };
            let text = data_label_in(
                value,
                formatted,
                max_abs,
                &NumberStyle::from_format_in(s.format_at(seg.category), culture),
                labels.unit,
                labels.precision,
                culture,
            );
            let tw = width(fonts, &text, &labels.style);
            let ya = layout.y.scale.map_clamped(seg.from);
            let yb = layout.y.scale.map_clamped(seg.to);
            if tw + LABEL_ROOM > w || (ya - yb).abs() < lh + 2.0 {
                continue;
            }
            let st = inside_style(
                &labels.style,
                bar_color(cc, &colors, seg.series, seg.category),
            );
            lg.text(
                x + w * 0.5,
                baseline_centered(&st, (ya + yb) * 0.5),
                text,
                st,
                TextAnchor::Middle,
            );
        }
        g.push(lg);
    }
    g
}
