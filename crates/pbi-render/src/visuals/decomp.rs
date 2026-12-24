// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! Decomposition trees (`decompositionTreeVisual`), drawn from the levels
//! of [`DataView::decomp`] ([`DecompTree`]): the root bar (the analysed
//! value), one column per level its saved expansion state shows, with
//! bars proportional within the level, member and value labels, the
//! connector curves from each level's parent (the selected path in the
//! accent colour, dotted below an AI split), the scroll arrows of a level
//! longer than the bars that fit, the level headers (field, selected
//! member, the AI lightbulb, the remove cross) and the "+" of the last
//! level while Explain-by fields are left.
//!
//! Geometry and colours follow Power BI Desktop observed as a black box:
//! 130 px bars 10 px thick, 180 px between levels and 62 px between bars
//! (`tree.density` `dense` 0.9 × 0.8, `sparse` 1.2 × 1.2), the bars that
//! fit the height (not `tree.barsPerLevel`), the selected member centred in
//! its level's window and each level centred on its parent. A level
//! holding a negative value grows its bars both ways from the middle.
//!
//! Formatting: `tree` (`density`, `accentColor`, `connectorDefaultColor`,
//! `connectorType` `round`), `dataBars` (`positiveBarColor` or
//! `dataBarColor`, `negativeBarColor`, `dataBarBackgroundColor`,
//! `dataBarWidthPercent`, `dataBarScalingType` `parentNode`/`topNode`,
//! `axisStart`/`axisEnd`), `categoryLabels` and `dataLabels` fonts
//! (`categoryLabelFontSize`, … and `dataLabelDisplayUnits`,
//! `dataLabelPrecision`), `levelHeader` (`levelTitle*`, `levelSubtitle*`,
//! `showSubtitles`, `levelHeaderBackgroundColor`).
//!
//! Not drawn: hover states, tooltips, the interactive expand menu and the
//! reader's scroll positions (the tree renders as saved).

use pbi_locale::Culture;

use crate::dataview::{BLANK_LABEL, CellValue, DataView, DecompTree};
use crate::scene::{
    Clip, Color, Group, Paint, PathBuilder, PathNode, Rect, RectNode, Stroke, TextAnchor, Transform,
};
use crate::text::{PX_PER_PT, TextStyle};
use crate::theme::PropLookup;

use super::VisualCtx;
use super::charts::format::{DisplayUnit, NumberStyle, data_label_in};
use super::common::{data_view, ellipsize, family_metrics, no_data, text_node};

/// Bar width (report px).
pub const BAR_W: f64 = 130.0;
/// Bar thickness.
pub const BAR_H: f64 = 10.0;
/// Horizontal distance between levels, default density.
const PITCH_X: f64 = 180.0;
/// Vertical distance between bars, default density.
const PITCH_Y: f64 = 62.0;
/// Left edge of the root bar.
const ORIGIN_X: f64 = 24.3;
/// The level headers sit this far below the top of the band.
const HEADER_DY: f64 = 9.8;
/// Height of the level header band.
const HEADER_H: f64 = 56.4 + HEADER_DY;
/// The bars are centred on `(h + CENTRE_SHIFT) / 2`.
const CENTRE_SHIFT: f64 = 16.2;
/// The bar area is the body height less this.
const RESERVED_H: f64 = 125.0;
/// A shorter body is laid out as if it were this high (clipped below).
const MIN_LAYOUT_H: f64 = 341.0;
/// A long level with no selected member ends its window at this member, or
/// this many members before its last when that comes first.
const UNSELECTED_END: usize = 10;
const UNSELECTED_TAIL: usize = 4;
/// Where a level's scroll arrows sit: above its first bar's centre and
/// below its last's.
const ARROW_UP: f64 = 27.0;
const ARROW_DOWN: f64 = 60.0;
/// Most levels and bars drawn.
pub const MAX_LEVELS: usize = 16;
pub const MAX_BARS: usize = 100;
/// Most members of one level read.
const MAX_NODES: usize = 5000;

const BAR_BG: Color = Color::rgb(0xEF, 0xEF, 0xEF);
const PATH_BORDER: Color = Color::rgb(0xC8, 0xC8, 0xC8);
const LINK_DEFAULT: Color = Color::rgb(0xEF, 0xEF, 0xEF);
const SECONDARY: Color = Color::rgb(0x60, 0x5E, 0x5C);

/// How bars are scaled (`dataBars.dataBarScalingType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Scaling {
    /// The largest absolute value of the level fills the bar.
    #[default]
    Level,
    /// The parent's value fills the bar.
    ParentNode,
    /// The root's value fills the bar.
    TopNode,
}

/// The layout options of a tree's formatting objects.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutOptions {
    /// Density factors of the level and bar pitches.
    pub kx: f64,
    pub ky: f64,
    /// Bar width (`dataBars.dataBarWidthPercent` of [`BAR_W`]).
    pub bar_w: f64,
    pub scaling: Scaling,
    /// `dataBars.axisStart` / `axisEnd`: bars fill that range.
    pub axis_start: Option<f64>,
    pub axis_end: Option<f64>,
}

impl Default for LayoutOptions {
    fn default() -> Self {
        Self {
            kx: 1.0,
            ky: 1.0,
            bar_w: BAR_W,
            scaling: Scaling::Level,
            axis_start: None,
            axis_end: None,
        }
    }
}

impl LayoutOptions {
    /// Reads `tree.density` and the `dataBars` geometry.
    pub fn from_objects(o: &PropLookup<'_>) -> Self {
        let (kx, ky) = match o.text("tree", "density").as_deref() {
            Some("dense") => (0.9, 0.8),
            Some("sparse") => (1.2, 1.2),
            _ => (1.0, 1.0),
        };
        let bar_w = o
            .number("dataBars", "dataBarWidthPercent")
            .filter(|p| p.is_finite())
            .map_or(BAR_W, |p| BAR_W * p.clamp(10.0, 300.0) / 100.0);
        let scaling = match o.text("dataBars", "dataBarScalingType").as_deref() {
            Some("parentNode") => Scaling::ParentNode,
            Some("topNode") => Scaling::TopNode,
            _ => Scaling::Level,
        };
        let finite = |v: Option<f64>| v.filter(|v| v.is_finite());
        Self {
            kx,
            ky,
            bar_w,
            scaling,
            axis_start: finite(o.number("dataBars", "axisStart")),
            axis_end: finite(o.number("dataBars", "axisEnd")),
        }
    }
}

/// One drawn bar.
#[derive(Debug, Clone, PartialEq)]
pub struct NodeBox {
    /// Index of the member in its level's `nodes`.
    pub index: usize,
    /// Vertical centre of the bar.
    pub y: f64,
    /// Filled length of the bar.
    pub bar: f64,
    /// Where the filled part starts, from the bar's left edge (half the
    /// bar in a level holding a negative value).
    pub from: f64,
    pub on_path: bool,
}

/// One drawn column (the root is level 0).
#[derive(Debug, Clone, PartialEq)]
pub struct LevelBox {
    pub x: f64,
    /// First member shown (the level's window).
    pub start: usize,
    pub nodes: Vec<NodeBox>,
    /// Members are hidden above (`up`) or below (`down`) the window.
    pub up: bool,
    pub down: bool,
}

/// Where everything goes, in body pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub levels: Vec<LevelBox>,
    /// Bars that fit in one level.
    pub bars: usize,
    pub bar_w: f64,
    pub pitch_x: f64,
    pub pitch_y: f64,
    /// Top and bottom bar centres.
    pub top: f64,
    pub bottom: f64,
    /// Where a level's up and down scroll arrows are centred.
    pub arrow_up: f64,
    pub arrow_down: f64,
    /// The last level is clipped on the right.
    pub right: bool,
}

/// A cell's finite number (`None`: BLANK or not a number).
fn number(cell: &CellValue) -> Option<f64> {
    if cell.raw.is_numeric() {
        cell.raw.as_f64().filter(|v| v.is_finite())
    } else {
        None
    }
}

/// The layout of `tree` in a body of `w` × `h` report pixels.
pub fn layout(tree: &DecompTree, opts: &LayoutOptions, w: f64, h: f64) -> Layout {
    let bar_w = if opts.bar_w.is_finite() {
        opts.bar_w.clamp(BAR_W * 0.1, BAR_W * 3.0)
    } else {
        BAR_W
    };
    let density = |k: f64| {
        if k.is_finite() {
            k.clamp(0.1, 10.0)
        } else {
            1.0
        }
    };
    let (kx, ky) = (density(opts.kx), density(opts.ky));
    let (px, py) = (PITCH_X * kx * bar_w.max(BAR_W) / BAR_W, PITCH_Y * ky);
    let h = if h.is_finite() {
        h.max(MIN_LAYOUT_H)
    } else {
        MIN_LAYOUT_H
    };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let fit = ((h - RESERVED_H) / py).floor().clamp(1.0, MAX_BARS as f64) as usize;
    let bars = fit.clamp(1, MAX_BARS);
    let centre = (h + CENTRE_SHIFT) / 2.0;
    let span = bars.saturating_sub(1) as f64 * py;
    let (top, bottom) = (centre - span / 2.0, centre + span / 2.0);
    // a bar runs from zero, kept inside the axis range, to its value, kept
    // inside too: (start, length)
    let ranged = |v: f64, base: Option<f64>| -> Option<(f64, f64)> {
        if opts.axis_start.is_none() && opts.axis_end.is_none() {
            return None;
        }
        let lo = opts.axis_start.unwrap_or(0.0);
        let hi = opts.axis_end.or(base).unwrap_or(lo);
        if hi <= lo {
            return Some((0.0, 0.0));
        }
        let at = |x: f64| (x.clamp(lo, hi) - lo) / (hi - lo) * bar_w;
        let (a, b) = (at(0.0), at(v));
        Some((a.min(b), (b - a).abs()))
    };
    let root = number(&tree.root);
    let root_range = root.and_then(|r| ranged(r, Some(r.abs())));
    let mut levels = vec![LevelBox {
        x: ORIGIN_X,
        start: 0,
        nodes: vec![NodeBox {
            index: 0,
            y: centre,
            bar: match (root, root_range) {
                (_, Some(r)) => r.1,
                (Some(r), None) if r != 0.0 => bar_w,
                _ => 0.0,
            },
            from: root_range.map_or(0.0, |r| r.0),
            on_path: true,
        }],
        up: false,
        down: false,
    }];
    let mut parent_y = centre;
    let mut parent_v = root;
    for (li, level) in tree.levels.iter().take(MAX_LEVELS).enumerate() {
        let vals: Vec<Option<f64>> = level
            .nodes
            .iter()
            .take(MAX_NODES)
            .map(|n| number(&n.value))
            .collect();
        let total = vals.len();
        if total == 0 {
            break;
        }
        let n = total.min(bars);
        let sel = level.selected.filter(|s| *s < total);
        // the selected member in the middle of the window; without one the
        // window ends at the tenth member, or four before the last
        let start = match sel {
            Some(s) => s.saturating_sub(n / 2),
            None => total
                .saturating_sub(UNSELECTED_TAIL)
                .min(UNSELECTED_END)
                .saturating_sub(n),
        }
        .min(total - n);
        let rows = n.saturating_sub(1) as f64;
        // centred on the parent, kept inside the bar area
        let first = (parent_y - rows * py / 2.0)
            .min(bottom - rows * py)
            .max(top);
        let max = vals.iter().flatten().fold(0.0f64, |m, x| m.max(x.abs()));
        let half = vals.iter().flatten().any(|x| *x < 0.0);
        let room = if half { bar_w / 2.0 } else { bar_w };
        let x = ORIGIN_X + (li + 1) as f64 * px;
        let nodes: Vec<NodeBox> = (start..start + n)
            .enumerate()
            .map(|(k, i)| {
                let signed = vals.get(i).copied().flatten().unwrap_or(0.0);
                let base = match opts.scaling {
                    Scaling::ParentNode => parent_v.map(f64::abs),
                    Scaling::TopNode => root.map(f64::abs),
                    Scaling::Level => Some(max),
                };
                let (bar, from) = match ranged(signed, base) {
                    Some((from, bar)) => (bar, from),
                    None => {
                        let f = base
                            .filter(|b| *b > 0.0)
                            .map_or(0.0, |b| (signed.abs() / b).min(1.0));
                        let bar = room * f;
                        let from = match (half, signed < 0.0) {
                            (false, _) => 0.0,
                            (true, false) => room,
                            (true, true) => room - bar,
                        };
                        (bar, from)
                    }
                };
                NodeBox {
                    index: i,
                    y: first + k as f64 * py,
                    bar,
                    from,
                    on_path: sel == Some(i),
                }
            })
            .collect();
        // a selected member scrolled out of the window: the level below
        // hangs from the end of the bar area it went past
        let next = nodes
            .iter()
            .find(|nb| nb.on_path)
            .map(|nb| nb.y)
            .or(match sel {
                Some(s) if s < start => Some(top),
                Some(_) => Some(bottom),
                None => None,
            });
        levels.push(LevelBox {
            x,
            start,
            nodes,
            up: start > 0,
            down: start + n < total,
        });
        match next {
            Some(y) => {
                parent_y = y;
                parent_v = sel.and_then(|s| vals.get(s).copied().flatten());
            }
            None => break,
        }
    }
    let right = levels
        .last()
        .is_some_and(|l| l.x + bar_w > w.max(0.0) + 0.5);
    Layout {
        levels,
        bars,
        bar_w,
        pitch_x: px,
        pitch_y: py,
        top,
        bottom,
        arrow_up: top - ARROW_UP,
        arrow_down: bottom + ARROW_DOWN,
        right,
    }
}

/// Renders a decomposition tree (see the module docs).
pub fn render(ctx: &VisualCtx<'_>) -> Option<Group> {
    let c = ctx.frame.content;
    if c.width <= 1.0 || c.height <= 1.0 {
        return None;
    }
    let dv = data_view(ctx)?;
    let Some(tree) = dv.decomp.as_ref() else {
        return Some(no_data(ctx));
    };
    let mut body = Group::new()
        .with_transform(Transform::translate(c.x, c.y))
        .with_clip(Clip::rect(Rect::new(0.0, 0.0, c.width, c.height)));
    draw(&mut body, ctx, dv, tree, c.width, c.height);
    let mut g = Group::new().with_class("pbi-decomposition-tree");
    g.push(body);
    Some(g)
}

/// Fonts of one label kind: `{prefix}FontFamily`, `{prefix}FontSize` (pt),
/// `{prefix}FontColor`, `{prefix}Bold`, `{prefix}Italic` of `object`.
fn font_of(
    ctx: &VisualCtx<'_>,
    o: &PropLookup<'_>,
    object: &str,
    prefix: &str,
    default_px: f64,
) -> TextStyle {
    let base = ctx.theme.text_class("label");
    let family = o
        .text(object, &format!("{prefix}FontFamily"))
        .filter(|f| !f.trim().is_empty())
        .unwrap_or(base.family);
    let size_pt = o
        .number(object, &format!("{prefix}FontSize"))
        .filter(|s| s.is_finite())
        .map_or(default_px / PX_PER_PT, |pt| pt.clamp(5.0, 72.0));
    let color = o
        .color(object, &format!("{prefix}FontColor"))
        .unwrap_or_else(|| ctx.theme.foreground());
    let mut style = TextStyle::new(family, size_pt, color);
    if o.bool(object, &format!("{prefix}Bold")) == Some(true) {
        style = style.bold();
    }
    style.italic = o.bool(object, &format!("{prefix}Italic")) == Some(true);
    style
}

/// One line of text vertically centred on `y` (SVG's `central` baseline).
pub(super) fn central(
    g: &mut Group,
    x: f64,
    y: f64,
    text: String,
    style: &TextStyle,
    anchor: TextAnchor,
) {
    let m = family_metrics(style);
    let baseline = y + (m.ascent - m.descent) / 2.0 * style.size_px();
    g.push(text_node(x, baseline, text, style, anchor, None));
}

/// A member's label (`(Blank)` for BLANK and empty text).
fn member_text(cell: &CellValue) -> String {
    if cell.formatted.is_empty() {
        BLANK_LABEL.to_owned()
    } else {
        cell.formatted.clone()
    }
}

/// Data label settings (`dataLabels.dataLabelDisplayUnits`,
/// `dataLabelPrecision`): without a unit the formatted text is shown.
struct ValueFormat<'a> {
    unit: Option<DisplayUnit>,
    precision: Option<usize>,
    format: Option<&'a str>,
    culture: &'static Culture,
}

impl ValueFormat<'_> {
    fn text(&self, cell: &CellValue) -> String {
        let (Some(unit), Some(v)) = (self.unit, number(cell)) else {
            return member_text(cell);
        };
        let format = cell.format.as_deref().or(self.format);
        let style = NumberStyle::from_format_in(format, self.culture);
        data_label_in(
            v,
            &cell.formatted,
            v.abs(),
            &style,
            Some(unit),
            self.precision,
            self.culture,
        )
    }
}

/// A horizontal connector from `a` to `b` (both control points at the
/// middle; `round`: the first at the start).
fn link(g: &mut Group, a: (f64, f64), b: (f64, f64), round: bool, stroke: Stroke) {
    let mid = (a.0 + b.0) / 2.0;
    let mut pb = PathBuilder::new();
    pb.move_to(a.0, a.1);
    if round {
        pb.cubic_to(a.0, a.1, mid, b.1, b.0, b.1);
    } else {
        pb.cubic_to(mid, a.1, mid, b.1, b.0, b.1);
    }
    g.push(PathNode::new(pb.build()).stroke(stroke));
}

/// An open polyline.
pub(super) fn polyline(g: &mut Group, points: &[(f64, f64)], stroke: Stroke) {
    let mut pb = PathBuilder::new();
    for (i, (x, y)) in points.iter().enumerate() {
        if i == 0 {
            pb.move_to(*x, *y);
        } else {
            pb.line_to(*x, *y);
        }
    }
    g.push(PathNode::new(pb.build()).stroke(stroke));
}

/// A small chevron (scroll arrow) centred at `(x, y)`.
fn chevron(g: &mut Group, x: f64, y: f64, up: bool, c: Color) {
    let dy = if up { -3.0 } else { 3.0 };
    polyline(
        g,
        &[(x - 6.0, y - dy), (x, y + dy), (x + 6.0, y - dy)],
        Stroke::new(c, 1.2),
    );
}

/// A sideways chevron (the tree continues on the right) centred at `(x, y)`.
fn side_chevron(g: &mut Group, x: f64, y: f64, c: Color) {
    polyline(
        g,
        &[(x - 3.0, y - 6.0), (x + 3.0, y), (x - 3.0, y + 6.0)],
        Stroke::new(c, 1.2),
    );
}

/// The AI lightbulb of a level header, centred at `(x, y)`.
fn bulb(g: &mut Group, x: f64, y: f64, c: Color) {
    let r = 4.2;
    g.push(
        RectNode::new(Rect::new(x - r, y - 1.5 - r, 2.0 * r, 2.0 * r))
            .radius(r)
            .stroke(Stroke::new(c, 1.1)),
    );
    g.line(x - 2.0, y + 4.0, x + 2.0, y + 4.0, Stroke::new(c, 1.1));
    g.line(x - 1.5, y + 5.8, x + 1.5, y + 5.8, Stroke::new(c, 1.1));
}

fn draw(g: &mut Group, ctx: &VisualCtx<'_>, dv: &DataView, tree: &DecompTree, w: f64, h: f64) {
    let o = ctx.theme.visual(ctx.visual).objects();
    let lay = layout(tree, &LayoutOptions::from_objects(&o), w, h);
    let accent = o
        .color("tree", "accentColor")
        .unwrap_or_else(|| ctx.theme.data_color(0));
    let bar_c = o
        .color("dataBars", "dataBarColor")
        .or_else(|| o.color("dataBars", "positiveBarColor"))
        .unwrap_or_else(|| ctx.theme.data_color(0));
    let neg_c = o
        .color("dataBars", "negativeBarColor")
        .unwrap_or_else(|| ctx.theme.data_color(1));
    let bg_c = o
        .color("dataBars", "dataBarBackgroundColor")
        .unwrap_or(BAR_BG);
    let link_c = o
        .color("tree", "connectorDefaultColor")
        .unwrap_or(LINK_DEFAULT);
    let round = o.text("tree", "connectorType").as_deref() == Some("round");
    let fg2 = ctx
        .theme
        .named_color("foregroundNeutralSecondary")
        .unwrap_or(SECONDARY);
    let analyze_meta = dv.meta(tree.analyze);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let values = ValueFormat {
        unit: DisplayUnit::from_setting(o.number("dataLabels", "dataLabelDisplayUnits"))
            .filter(|u| !u.is_none()),
        precision: o
            .number("dataLabels", "dataLabelPrecision")
            .filter(|p| p.is_finite())
            .map(|p| p.clamp(0.0, 10.0) as usize),
        format: analyze_meta.and_then(|m| m.format_string.as_deref()),
        culture: Culture::for_dax(dv.culture()),
    };
    let label_f = font_of(ctx, &o, "categoryLabels", "categoryLabel", 12.0);
    let value_f = font_of(ctx, &o, "dataLabels", "dataLabel", 12.0);
    let symbol_f = TextStyle::new(label_f.family.clone(), 20.0 / PX_PER_PT, fg2);

    // the connectors first
    for (li, lb) in lay.levels.iter().enumerate().skip(1) {
        let Some(prev) = lay.levels.get(li - 1) else {
            continue;
        };
        let Some(parent) = prev.nodes.iter().find(|n| n.on_path) else {
            continue;
        };
        let px = prev.x + lay.bar_w;
        // the link to a member an AI split selected is dotted
        let auto = tree.levels.get(li - 1).is_some_and(|l| l.auto);
        for nb in &lb.nodes {
            let stroke = if nb.on_path {
                let s = Stroke::new(accent, 1.5);
                if auto { s.with_dash(vec![1.5, 2.5]) } else { s }
            } else {
                Stroke::new(link_c, 1.0)
            };
            link(g, (px - 1.0, parent.y), (lb.x, nb.y), round, stroke);
        }
    }
    // the bars and their labels
    let last_level = lay.levels.len().saturating_sub(1);
    for (li, lb) in lay.levels.iter().enumerate() {
        let level = if li == 0 {
            None
        } else {
            tree.levels.get(li - 1)
        };
        for nb in &lb.nodes {
            let (label, value) = match level {
                None => (
                    analyze_meta.map_or_else(String::new, |m| m.display_name.clone()),
                    Some(&tree.root),
                ),
                Some(l) => match l.nodes.get(nb.index) {
                    Some(n) => (member_text(&n.member), Some(&n.value)),
                    None => (String::new(), None),
                },
            };
            let (x, y0) = (lb.x, nb.y - BAR_H / 2.0);
            let negative = value.and_then(number).is_some_and(|v| v < 0.0);
            let fill = if negative { neg_c } else { bar_c };
            g.rect(
                Rect::new(x, y0, lay.bar_w, BAR_H),
                Some(Paint::solid(bg_c)),
                None,
            );
            if nb.on_path {
                g.rect(
                    Rect::new(x, y0, lay.bar_w, BAR_H),
                    None,
                    Some(Stroke::new(PATH_BORDER, 1.0)),
                );
            }
            if nb.bar > 0.0 {
                g.rect(
                    Rect::new(x + nb.from, y0, nb.bar, BAR_H),
                    Some(Paint::solid(fill)),
                    None,
                );
            }
            let lf = if nb.on_path {
                label_f.clone().bold()
            } else {
                label_f.clone()
            };
            let t = ellipsize(ctx.fonts, &label, &lf, lay.bar_w - 6.0);
            central(g, x + 4.9, nb.y + 14.0, t, &lf, TextAnchor::Start);
            let vt = value.map_or_else(|| BLANK_LABEL.to_owned(), |v| values.text(v));
            let vt = ellipsize(ctx.fonts, &vt, &value_f, lay.bar_w - 6.0);
            central(g, x + 4.9, nb.y + 27.6, vt, &value_f, TextAnchor::Start);
            // "+" on the last level while fields are left
            if li == last_level && tree.unused > 0 {
                central(
                    g,
                    x + lay.bar_w + 11.0,
                    nb.y - 2.4,
                    "+".to_owned(),
                    &symbol_f,
                    TextAnchor::Middle,
                );
            }
        }
        // the scroll arrows of a level longer than its window
        let cx = lb.x + lay.bar_w / 2.0 - 2.0;
        if lb.up {
            chevron(g, cx, lay.arrow_up, true, fg2);
        }
        if lb.down {
            chevron(g, cx, lay.arrow_down, false, fg2);
        }
    }
    // the level headers, over a band of the visual's background
    if lay.levels.len() > 1 {
        let band = o
            .color("levelHeader", "levelHeaderBackgroundColor")
            .unwrap_or_else(|| ctx.theme.background());
        g.rect(
            Rect::new(0.0, 0.0, w, HEADER_H.min(h)),
            Some(Paint::solid(band)),
            None,
        );
        let title_f = font_of(ctx, &o, "levelHeader", "levelTitle", 16.0);
        let sub_f = font_of(ctx, &o, "levelHeader", "levelSubtitle", 12.0);
        let subtitles = o.bool("levelHeader", "showSubtitles") != Some(false);
        for (li, lb) in lay.levels.iter().enumerate().skip(1) {
            let Some(l) = tree.levels.get(li - 1) else {
                continue;
            };
            let name = dv
                .meta(l.field)
                .map_or_else(String::new, |m| m.display_name.clone());
            let t = ellipsize(ctx.fonts, &name, &title_f, lay.bar_w - 18.0);
            central(g, lb.x, 19.9 + HEADER_DY, t, &title_f, TextAnchor::Start);
            g.rect(
                Rect::new(lb.x, 29.1 + HEADER_DY, lay.bar_w, 1.95),
                Some(Paint::solid(accent)),
                None,
            );
            central(
                g,
                lb.x + lay.bar_w - 6.5,
                18.5 + HEADER_DY,
                "\u{d7}".to_owned(),
                &symbol_f,
                TextAnchor::Middle,
            );
            if l.ai.is_some() {
                bulb(g, lb.x - 11.0, 20.5 + HEADER_DY, accent);
            }
            // the selected member, under the header of a level with another
            // one below
            if subtitles
                && li < last_level
                && let Some(n) = lb
                    .nodes
                    .iter()
                    .find(|n| n.on_path)
                    .and_then(|nb| l.nodes.get(nb.index))
            {
                let s = ellipsize(ctx.fonts, &member_text(&n.member), &sub_f, lay.bar_w);
                central(g, lb.x, 41.8 + HEADER_DY, s, &sub_f, TextAnchor::Start);
            }
        }
    }
    // the tree goes on past the right edge
    if lay.right {
        let mid = (lay.top + lay.bottom) / 2.0;
        let x = (w - 18.0).max(0.0);
        g.rect(
            Rect::new(x, mid - 16.0, 18.0, 32.0),
            Some(Paint::new(ctx.theme.background(), 0.9)),
            None,
        );
        side_chevron(g, x + 9.0, mid, fg2);
    }
}

#[cfg(test)]
mod tests {
    use pbi_engine::Value;

    use super::*;
    use crate::dataview::{DecompLevel, DecompNode};

    fn cell(v: f64) -> CellValue {
        CellValue::new(Value::Double(v), v.to_string())
    }

    fn level(nodes: &[(&str, f64)], selected: Option<usize>) -> DecompLevel {
        DecompLevel {
            field: 1,
            nodes: nodes
                .iter()
                .map(|(m, v)| DecompNode {
                    member: CellValue::new(Value::String((*m).into()), *m),
                    value: cell(*v),
                })
                .collect(),
            total: nodes.len(),
            selected,
            ..DecompLevel::default()
        }
    }

    fn tree(levels: Vec<DecompLevel>) -> DecompTree {
        DecompTree {
            analyze: 0,
            root: cell(593_333.0),
            levels,
            unused: 0,
        }
    }

    #[test]
    fn layout_matches_desktop_geometry() {
        // South (4th of 5) selected; 4 bars fit in a 390 px body
        let regions = [
            ("East", 1.0),
            ("North", 2.0),
            ("South", 3.0),
            ("West", 0.5),
            ("Central", 0.2),
        ];
        let t = tree(vec![
            level(&regions, Some(3)),
            level(&[("A", 1.0), ("B", 2.0), ("C", 3.0)], None),
        ]);
        let l = layout(&t, &LayoutOptions::default(), 990.0, 390.0);
        assert_eq!(l.bars, 4);
        let root = &l.levels[0];
        assert!((root.nodes[0].y - 203.1).abs() < 0.1);
        let l1 = &l.levels[1];
        assert_eq!((l1.start, l1.up, l1.down), (1, true, false));
        assert!((l1.nodes[0].y - 110.1).abs() < 0.1 && (l1.x - 204.3).abs() < 0.1);
        // children centred on their parent, kept inside the bar area
        let l2 = &l.levels[2];
        assert!((l2.nodes[2].y - 296.1).abs() < 0.1, "{:?}", l2.nodes);
        // bars proportional within the level
        assert!((l1.nodes[1].bar - BAR_W).abs() < 1e-9);
        assert!((l1.nodes[0].bar - BAR_W * 2.0 / 3.0).abs() < 1e-9);
        // dense pitches
        let dense = LayoutOptions {
            kx: 0.9,
            ky: 0.8,
            ..LayoutOptions::default()
        };
        let d = layout(&tree(Vec::new()), &dense, 990.0, 390.0);
        assert_eq!(d.bars, 5);
        assert!((d.pitch_y - 49.6).abs() < 0.05);
    }

    #[test]
    fn negative_levels_grow_from_the_middle() {
        let t = tree(vec![level(&[("A", 4.0), ("B", -2.0)], None)]);
        let l = layout(&t, &LayoutOptions::default(), 990.0, 390.0);
        let nodes = &l.levels[1].nodes;
        assert!((nodes[0].from - BAR_W / 2.0).abs() < 1e-9);
        assert!((nodes[0].bar - BAR_W / 2.0).abs() < 1e-9);
        assert!((nodes[1].bar - BAR_W / 4.0).abs() < 1e-9);
        assert!((nodes[1].from - BAR_W / 4.0).abs() < 1e-9);
    }

    #[test]
    fn axis_ranges_and_scaling() {
        let t = tree(vec![level(&[("A", 5000.0)], Some(0))]);
        let ranged = LayoutOptions {
            axis_start: Some(-5000.0),
            axis_end: Some(15000.0),
            ..LayoutOptions::default()
        };
        let l = layout(&t, &ranged, 990.0, 390.0);
        let n = &l.levels[1].nodes[0];
        assert!((n.from - BAR_W / 4.0).abs() < 1e-9 && (n.bar - BAR_W / 4.0).abs() < 1e-9);
        let top = LayoutOptions {
            scaling: Scaling::TopNode,
            ..LayoutOptions::default()
        };
        let l = layout(&t, &top, 990.0, 390.0);
        let n = &l.levels[1].nodes[0];
        assert!((n.bar - BAR_W * 5000.0 / 593_333.0).abs() < 1e-9);
    }

    #[test]
    fn hostile_trees_are_bounded() {
        let nodes: Vec<(String, f64)> = (0..5000).map(|i| (i.to_string(), f64::from(i))).collect();
        let refs: Vec<(&str, f64)> = nodes.iter().map(|(m, v)| (m.as_str(), *v)).collect();
        let levels = (0..100).map(|_| level(&refs, Some(4999))).collect();
        let l = layout(&tree(levels), &LayoutOptions::default(), 10.0, 1e6);
        assert!(l.levels.len() <= MAX_LEVELS + 1);
        assert!(l.levels.iter().all(|x| x.nodes.len() <= MAX_BARS));
        let odd = LayoutOptions {
            kx: f64::NAN,
            ky: f64::INFINITY,
            bar_w: f64::NAN,
            ..LayoutOptions::default()
        };
        let mut t = tree(vec![level(&[("A", f64::NAN)], Some(7))]);
        t.root = CellValue::new(Value::String("y".into()), "y");
        let l = layout(&t, &odd, -5.0, f64::NAN);
        assert_eq!(l.levels.len(), 2);
        assert!(
            l.levels
                .iter()
                .flat_map(|x| &x.nodes)
                .all(|n| n.y.is_finite() && n.bar.is_finite())
        );
    }
}
