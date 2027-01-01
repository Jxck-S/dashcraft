// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! DashCraft's own built-in visual types (`dashcraft…`), drawn natively in
//! Power BI Desktop's look: theme colours (`dataColors`, foreground,
//! background), bundled fonts, light dotted gridlines. Power BI Desktop
//! does not know these types and shows its missing-visual placeholder for
//! them.
//!
//! Every type queries a table (one row per combination of its grouping
//! fields, with its measures; at most 30,000 rows) and reads its data by
//! role, so the field order in the wells does not matter. Each module
//! bounds what it reads (rows, bins, nodes, sets, steps) and never panics
//! on its data or formatting; output depends only on the data and the
//! formatting (no clock, no randomness).

use pbi_engine::Value;
use pbi_locale::Culture;

use crate::dataview::{BLANK_LABEL, CellValue, ColumnMeta, DataView, TableData};
use crate::scene::{Clip, Color, Group, Paint, PathBuilder, PathNode, Rect, RectNode, Stroke};
use crate::scene::{TextAnchor, Transform};
use crate::text::TextStyle;
use crate::theme::PropLookup;

use super::VisualCtx;
use super::charts::axis::GRIDLINE_COLOR;
use super::charts::format::{NumberStyle, compact_label_in, tick_label_in};
use super::charts::legend::{Legend, LegendItem};
use super::charts::scale::{LinearScale, nice_domain, nice_step, tick_count, ticks_with_step};
use super::common::{data_view, ellipsize, no_data, text_node, text_width};

pub mod boxplot;
pub mod bullet;
pub mod calendar;
pub mod dumbbell;
pub mod gauge;
pub mod histogram;
pub mod linearea;
pub mod mekko;
pub mod org;
pub mod sankey;
pub mod scatter;
pub mod spec;
pub mod venn;
pub mod waterfall;

/// The `visualType` ids and display names of DashCraft's own visuals.
pub const TYPES: &[(&str, &str)] = &[
    ("dashcraftSpec", "Spec chart"),
    ("dashcraftHistogram", "Histogram"),
    ("dashcraftBulletChart", "Bullet chart"),
    ("dashcraftBoxPlot", "Box plot"),
    ("dashcraftDumbbellChart", "Dumbbell chart"),
    ("dashcraftOrgChart", "Organization chart"),
    ("dashcraftVennDiagram", "Venn diagram"),
    ("dashcraftMarimekkoChart", "Marimekko chart"),
    ("dashcraftCalendarHeatmap", "Calendar heatmap"),
    ("dashcraftSankeyDiagram", "Sankey diagram"),
    ("dashcraftScatterChart", "Scatter chart (extended)"),
    ("dashcraftLineAreaChart", "Line and area chart (extended)"),
    ("dashcraftWaterfallChart", "Waterfall chart (extended)"),
    ("dashcraftGaugeKpi", "Gauge and KPI (extended)"),
];

/// Whether `visual_type` is one of DashCraft's own visuals.
pub fn handles(visual_type: &str) -> bool {
    TYPES.iter().any(|(id, _)| *id == visual_type)
}

/// The display name of one of DashCraft's own visual types.
pub fn display_name(visual_type: &str) -> Option<&'static str> {
    TYPES
        .iter()
        .find(|(id, _)| *id == visual_type)
        .map(|(_, name)| *name)
}

/// The value roles and the grouping roles of one of DashCraft's own types,
/// in the order its automatic title names them (`Total Amount by Region`,
/// like Power BI's title of a built-in chart).
pub fn title_roles(
    visual_type: &str,
) -> Option<(&'static [&'static str], &'static [&'static str])> {
    let roles: (&[&str], &[&str]) = match visual_type {
        "dashcraftSpec" => (&["values"], &["category"]),
        "dashcraftHistogram" => (&["values", "frequency"], &[]),
        "dashcraftBulletChart" => (&["value", "target"], &["category"]),
        "dashcraftBoxPlot" => (&["value"], &["category", "sample"]),
        "dashcraftDumbbellChart" => (&["start", "end"], &["category"]),
        "dashcraftOrgChart" => (&["value"], &["label"]),
        "dashcraftVennDiagram" => (&["item"], &["set"]),
        "dashcraftMarimekkoChart" => (&["value"], &["category", "series"]),
        "dashcraftCalendarHeatmap" => (&["value"], &["date"]),
        "dashcraftSankeyDiagram" => (&["weight"], &["source", "destination", "steps"]),
        "dashcraftScatterChart" => (&["x", "y", "size"], &["details", "legend"]),
        "dashcraftLineAreaChart" => (&["value", "value2"], &["axis", "series"]),
        "dashcraftWaterfallChart" => (&["values"], &["category", "group"]),
        "dashcraftGaugeKpi" => (&["value", "target"], &["multiples"]),
        _ => return None,
    };
    Some(roles)
}

/// Renders one of DashCraft's own visuals (see the module docs).
pub fn render(ctx: &VisualCtx<'_>) -> Option<Group> {
    let c = ctx.frame.content;
    if !(c.width > 1.0 && c.height > 1.0) {
        return None;
    }
    let dv = data_view(ctx)?;
    let Some(table) = dv.table.as_ref() else {
        return Some(no_data(ctx));
    };
    let k = Kit::new(ctx, dv, table);
    let mut body = Group::new()
        .with_transform(Transform::translate(c.x, c.y))
        .with_clip(Clip::rect(Rect::new(0.0, 0.0, c.width, c.height)));
    let drawn = match ctx.visual.visual_type.as_str() {
        "dashcraftSpec" => spec::draw(&k, &mut body),
        "dashcraftHistogram" => histogram::draw(&k, &mut body),
        "dashcraftBulletChart" => bullet::draw(&k, &mut body),
        "dashcraftBoxPlot" => boxplot::draw(&k, &mut body),
        "dashcraftDumbbellChart" => dumbbell::draw(&k, &mut body),
        "dashcraftOrgChart" => org::draw(&k, &mut body),
        "dashcraftVennDiagram" => venn::draw(&k, &mut body),
        "dashcraftMarimekkoChart" => mekko::draw(&k, &mut body),
        "dashcraftCalendarHeatmap" => calendar::draw(&k, &mut body),
        "dashcraftSankeyDiagram" => sankey::draw(&k, &mut body),
        "dashcraftScatterChart" => scatter::draw(&k, &mut body),
        "dashcraftLineAreaChart" => linearea::draw(&k, &mut body),
        "dashcraftWaterfallChart" => waterfall::draw(&k, &mut body),
        "dashcraftGaugeKpi" => gauge::draw(&k, &mut body),
        _ => false,
    };
    if !drawn {
        return Some(no_data(ctx));
    }
    let class = ctx
        .visual
        .visual_type
        .strip_prefix("dashcraft")
        .unwrap_or("extended")
        .to_ascii_lowercase();
    let mut g = Group::new().with_class(format!("pbi-dashcraft-{class}"));
    g.push(body);
    Some(g)
}

// ---------------------------------------------------------------------------
// The kit shared by the visuals
// ---------------------------------------------------------------------------

static BLANK_CELL: CellValue = CellValue {
    raw: Value::Blank,
    formatted: String::new(),
    format: None,
};

/// What a visual draws from: its data, formatting, theme and size.
pub(crate) struct Kit<'a> {
    pub ctx: &'a VisualCtx<'a>,
    pub dv: &'a DataView,
    pub table: &'a TableData,
    pub o: PropLookup<'a>,
    pub w: f64,
    pub h: f64,
    pub culture: &'static Culture,
}

impl<'a> Kit<'a> {
    pub fn new(ctx: &'a VisualCtx<'a>, dv: &'a DataView, table: &'a TableData) -> Self {
        Self {
            ctx,
            dv,
            table,
            o: ctx.theme.visual(ctx.visual).objects(),
            w: ctx.frame.content.width,
            h: ctx.frame.content.height,
            culture: Culture::for_dax(dv.culture()),
        }
    }

    // --- data -------------------------------------------------------------

    fn meta(&self, col: usize) -> Option<&'a ColumnMeta> {
        self.table
            .columns
            .get(col)
            .and_then(|m| self.dv.metadata.get(*m))
    }

    /// The row positions of the columns bound to `role`, in well order.
    pub fn cols(&self, role: &str) -> Vec<usize> {
        (0..self.table.columns.len())
            .filter(|i| {
                self.meta(*i)
                    .is_some_and(|m| m.roles.iter().any(|r| r == role))
            })
            .collect()
    }

    /// The first column bound to `role`.
    pub fn col(&self, role: &str) -> Option<usize> {
        self.cols(role).into_iter().next()
    }

    /// The display name of a column (empty without one).
    pub fn name(&self, col: Option<usize>) -> String {
        col.and_then(|c| self.meta(c))
            .map(|m| m.display_name.clone())
            .unwrap_or_default()
    }

    /// The format string of a column.
    pub fn format(&self, col: Option<usize>) -> Option<&'a str> {
        col.and_then(|c| self.meta(c))
            .and_then(|m| m.format_string.as_deref())
    }

    /// Whether a column holds dates (its type, else its first value).
    pub fn is_date(&self, col: Option<usize>) -> bool {
        let Some(c) = col else {
            return false;
        };
        if self
            .meta(c)
            .is_some_and(|m| m.data_type == Some(pbi_model::DataType::DateTime))
        {
            return true;
        }
        self.table
            .rows
            .iter()
            .filter_map(|r| r.get(c))
            .find(|v| !v.is_blank())
            .is_some_and(|v| matches!(v.raw, Value::DateTime(_)))
    }

    /// The first `max` rows.
    pub fn rows(&self, max: usize) -> impl Iterator<Item = &'a [CellValue]> {
        self.table.rows.iter().take(max).map(Vec::as_slice)
    }

    // --- formatting -------------------------------------------------------

    pub fn flag(&self, object: &str, prop: &str, default: bool) -> bool {
        self.o.bool(object, prop).unwrap_or(default)
    }

    /// A number property clamped to `lo..=hi`, `default` when missing.
    pub fn num(&self, object: &str, prop: &str, default: f64, lo: f64, hi: f64) -> f64 {
        self.o
            .number(object, prop)
            .filter(|n| n.is_finite())
            .map_or(default, |n| n.clamp(lo, hi))
    }

    /// A finite number property, if set.
    pub fn opt(&self, object: &str, prop: &str) -> Option<f64> {
        self.o
            .number(object, prop)
            .filter(|n| n.is_finite() && n.abs() <= 1e15)
    }

    /// A text property, trimmed and lowercase (empty when missing).
    pub fn word(&self, object: &str, prop: &str) -> String {
        self.o
            .text(object, prop)
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default()
    }

    pub fn color(&self, object: &str, prop: &str, default: Color) -> Color {
        self.o.color(object, prop).unwrap_or(default)
    }

    // --- theme ------------------------------------------------------------

    pub fn data_color(&self, i: usize) -> Color {
        self.ctx.theme.data_color(i)
    }

    pub fn fg(&self) -> Color {
        self.ctx.theme.foreground()
    }

    /// The secondary text colour (axis labels).
    pub fn fg2(&self) -> Color {
        self.ctx
            .theme
            .named_color("foregroundNeutralSecondary")
            .unwrap_or(Color::rgb(0x60, 0x5E, 0x5C))
    }

    pub fn bg(&self) -> Color {
        self.ctx.theme.background()
    }

    /// A theme colour by name (`good`, `bad`, `neutral`, …), else
    /// `fallback`.
    pub fn named(&self, name: &str, fallback: Color) -> Color {
        self.ctx.theme.named_color(name).unwrap_or(fallback)
    }

    /// A neutral grey for empty cells and tracks (the theme's
    /// `backgroundNeutral`, else a light grey).
    pub fn neutral(&self) -> Color {
        self.ctx
            .theme
            .named_color("backgroundNeutral")
            .unwrap_or(Color::rgb(0xE1, 0xDF, 0xDD))
    }

    /// The gridline stroke (dotted, Power BI's default), in the colour of
    /// `colors.grid` when set.
    pub fn grid(&self, object: &str) -> Stroke {
        let c = self.o.color(object, "grid").unwrap_or_else(|| {
            self.ctx
                .theme
                .named_color("backgroundNeutral")
                .unwrap_or(GRIDLINE_COLOR)
        });
        Stroke::new(c, 1.0).with_dash(vec![1.0, 4.0])
    }

    // --- text ---------------------------------------------------------------

    /// The theme's label family at `pt` in `color`.
    pub fn style(&self, pt: f64, color: Color) -> TextStyle {
        let base = self.ctx.theme.text_class("label");
        TextStyle::new(base.family, pt.clamp(1.0, 100.0), color)
    }

    /// Axis labels: the `smallLightLabel` class (9pt, secondary colour).
    pub fn axis_style(&self) -> TextStyle {
        self.ctx.theme.text_class("smallLightLabel")
    }

    pub fn tw(&self, text: &str, style: &TextStyle) -> f64 {
        text_width(self.ctx.fonts, text, style)
    }

    pub fn fit(&self, text: &str, style: &TextStyle, width: f64) -> String {
        ellipsize(self.ctx.fonts, text, style, width)
    }

    /// One line of text at a baseline.
    pub fn text(
        &self,
        g: &mut Group,
        x: f64,
        baseline: f64,
        text: impl Into<String>,
        style: &TextStyle,
        anchor: TextAnchor,
    ) {
        let text = text.into();
        if !text.is_empty() && x.is_finite() && baseline.is_finite() {
            g.push(text_node(x, baseline, text, style, anchor, None));
        }
    }

    /// One line of text vertically centred on `cy`.
    pub fn text_mid(
        &self,
        g: &mut Group,
        x: f64,
        cy: f64,
        text: impl Into<String>,
        style: &TextStyle,
        anchor: TextAnchor,
    ) {
        self.text(g, x, mid_baseline(style, cy), text, style, anchor);
    }

    // --- numbers --------------------------------------------------------------

    /// A data label of `v` in the format of `col` (display units from
    /// `max_abs`, Power BI's `Auto`).
    pub fn label(&self, v: f64, max_abs: f64, col: Option<usize>) -> String {
        let style = NumberStyle::from_format_in(self.format(col), self.culture);
        compact_label_in(v, max_abs, &style, None, self.culture)
    }

    /// A value axis over `lo..hi` for `length` pixels (nice ends unless
    /// `start`/`end` fix them).
    pub fn axis(
        &self,
        lo: f64,
        hi: f64,
        length: f64,
        horizontal: bool,
        range: (Option<f64>, Option<f64>),
        col: Option<usize>,
    ) -> Axis {
        self.axis_fmt(lo, hi, length, horizontal, range, self.format(col))
    }

    /// [`Kit::axis`] with its tick labels in `format`.
    pub fn axis_fmt(
        &self,
        lo: f64,
        hi: f64,
        length: f64,
        horizontal: bool,
        range: (Option<f64>, Option<f64>),
        format: Option<&str>,
    ) -> Axis {
        let (mut lo, mut hi) = if lo.is_finite() && hi.is_finite() && lo <= hi {
            (lo, hi)
        } else {
            (0.0, 1.0)
        };
        if hi - lo <= f64::EPSILON * lo.abs().max(1.0) {
            let pad = if lo == 0.0 { 1.0 } else { lo.abs() * 0.1 };
            lo -= if lo == 0.0 { 0.0 } else { pad };
            hi += pad;
        }
        let count = tick_count(length, horizontal);
        let (mut d0, mut d1) = nice_domain(lo, hi, count);
        let mut step = nice_step(hi - lo, count);
        if !(d0.is_finite() && d1.is_finite() && d1 > d0) {
            (d0, d1) = (lo, hi);
        }
        let mut fixed = false;
        if let Some(s) = range.0.filter(|s| s.is_finite()) {
            d0 = s;
            fixed = true;
        }
        if let Some(e) = range.1.filter(|e| e.is_finite()) {
            d1 = e;
            fixed = true;
        }
        if d0.is_nan() || d1.is_nan() || d1 <= d0 {
            (d0, d1) = (lo, hi);
        }
        if fixed || !(step > 0.0 && step.is_finite()) {
            step = nice_step(d1 - d0, count);
        }
        let ticks = ticks_with_step(d0, d1, step);
        Axis {
            d0,
            d1,
            step,
            ticks,
            style: NumberStyle::from_format_in(format, self.culture),
        }
    }

    /// The text of an axis tick.
    pub fn tick(&self, axis: &Axis, v: f64) -> String {
        tick_label_in(v, axis.step, &axis.style, None, self.culture)
    }

    /// The width of the widest tick label of `axis`.
    pub fn tick_width(&self, axis: &Axis) -> f64 {
        let style = self.axis_style();
        axis.ticks
            .iter()
            .map(|t| self.tw(&self.tick(axis, *t), &style))
            .fold(0.0, f64::max)
    }

    /// Vertical value axis: gridlines across `plot` and the tick labels
    /// right-aligned left of it.
    pub fn y_axis(
        &self,
        g: &mut Group,
        axis: &Axis,
        plot: Rect,
        grid: Option<&Stroke>,
    ) -> LinearScale {
        let s = LinearScale::new((axis.d0, axis.d1), (plot.bottom(), plot.y));
        let style = self.axis_style();
        for t in &axis.ticks {
            let y = s.map(*t);
            if let Some(st) = grid {
                g.line(plot.x, y, plot.right(), y, st.clone());
            }
            self.text_mid(
                g,
                plot.x - 6.0,
                y,
                self.tick(axis, *t),
                &style,
                TextAnchor::End,
            );
        }
        s
    }

    /// Horizontal value axis: gridlines across `plot` and the tick labels
    /// under it.
    pub fn x_axis(
        &self,
        g: &mut Group,
        axis: &Axis,
        plot: Rect,
        grid: Option<&Stroke>,
    ) -> LinearScale {
        let s = LinearScale::new((axis.d0, axis.d1), (plot.x, plot.right()));
        let style = self.axis_style();
        let base = plot.bottom() + 4.0 + style.ascent();
        for t in &axis.ticks {
            let x = s.map(*t);
            if let Some(st) = grid {
                g.line(x, plot.y, x, plot.bottom(), st.clone());
            }
            self.text(g, x, base, self.tick(axis, *t), &style, TextAnchor::Middle);
        }
        s
    }

    /// A Power BI legend (the `legend` object) in `area`; returns the rest
    /// of the area.
    pub fn legend(
        &self,
        g: &mut Group,
        area: Rect,
        default_show: bool,
        title: Option<String>,
        items: Vec<(String, Color)>,
    ) -> Rect {
        let items = items
            .into_iter()
            .map(|(label, color)| LegendItem {
                line: None,
                label,
                color,
                mark: None,
            })
            .collect();
        match Legend::read(
            &self.ctx.theme.visual(self.ctx.visual),
            default_show,
            title,
            items,
            area.height,
        ) {
            Some(legend) => legend.draw(g, area, self.ctx.fonts).plot,
            None => area,
        }
    }
}

/// A resolved value axis.
#[derive(Debug, Clone)]
pub(crate) struct Axis {
    pub d0: f64,
    pub d1: f64,
    pub step: f64,
    pub ticks: Vec<f64>,
    style: NumberStyle,
}

// ---------------------------------------------------------------------------
// Free helpers
// ---------------------------------------------------------------------------

/// The cell of a row's column (BLANK outside the row).
pub(crate) fn cell(row: &[CellValue], col: Option<usize>) -> &CellValue {
    col.and_then(|c| row.get(c)).unwrap_or(&BLANK_CELL)
}

/// A cell as a finite number (BLANK, text and logical values are none;
/// dates are OLE serial days).
pub(crate) fn value(row: &[CellValue], col: Option<usize>) -> Option<f64> {
    match &cell(row, col).raw {
        Value::String(_) | Value::Boolean(_) | Value::Blank => None,
        v => v.as_f64().filter(|n| n.is_finite() && n.abs() <= 1e300),
    }
}

/// A cell's text (`(Blank)` for BLANK).
pub(crate) fn label(row: &[CellValue], col: Option<usize>) -> String {
    let c = cell(row, col);
    if c.formatted.is_empty() {
        if c.is_blank() {
            BLANK_LABEL.to_owned()
        } else {
            short(&format!("{:?}", c.raw), 200)
        }
    } else {
        short(&c.formatted, 200)
    }
}

/// `text` cut to `max` characters.
pub(crate) fn short(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// A cell's text, empty for BLANK (an id or a name).
pub(crate) fn key(row: &[CellValue], col: Option<usize>) -> String {
    if cell(row, col).is_blank() {
        String::new()
    } else {
        label(row, col)
    }
}

/// The baseline that centres one line of `style` on `cy`.
pub(crate) fn mid_baseline(style: &TextStyle, cy: f64) -> f64 {
    cy - style.line_height() / 2.0 + style.ascent()
}

/// A closed polygon.
pub(crate) fn polygon(
    g: &mut Group,
    pts: &[(f64, f64)],
    fill: Option<Paint>,
    stroke: Option<Stroke>,
) {
    if pts.len() < 2 || pts.iter().any(|(x, y)| !x.is_finite() || !y.is_finite()) {
        return;
    }
    let mut pb = PathBuilder::new();
    for (i, (x, y)) in pts.iter().enumerate() {
        if i == 0 {
            pb.move_to(*x, *y);
        } else {
            pb.line_to(*x, *y);
        }
    }
    pb.close();
    let mut node = PathNode::new(pb.build());
    node.fill = fill;
    node.stroke = stroke;
    g.push(node);
}

/// An open polyline.
pub(crate) fn polyline(g: &mut Group, pts: &[(f64, f64)], stroke: Stroke) {
    let pts: Vec<(f64, f64)> = pts
        .iter()
        .copied()
        .filter(|(x, y)| x.is_finite() && y.is_finite())
        .collect();
    if pts.len() < 2 {
        return;
    }
    let mut pb = PathBuilder::new();
    for (i, (x, y)) in pts.iter().enumerate() {
        if i == 0 {
            pb.move_to(*x, *y);
        } else {
            pb.line_to(*x, *y);
        }
    }
    g.push(PathNode::new(pb.build()).stroke(stroke));
}

/// A circle (a fully rounded square).
pub(crate) fn dot(
    g: &mut Group,
    cx: f64,
    cy: f64,
    r: f64,
    fill: Option<Paint>,
    stroke: Option<Stroke>,
) {
    if !(cx.is_finite() && cy.is_finite() && r.is_finite() && r > 0.0) {
        return;
    }
    let mut node = RectNode::new(Rect::new(cx - r, cy - r, 2.0 * r, 2.0 * r)).radius(r);
    node.fill = fill;
    node.stroke = stroke;
    g.push(node);
}

/// A rectangle with non-negative size (nothing when degenerate).
pub(crate) fn bar(
    g: &mut Group,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    fill: Option<Paint>,
    stroke: Option<Stroke>,
) {
    let (x0, x1) = (x.min(x + w), x.max(x + w));
    let (y0, y1) = (y.min(y + h), y.max(y + h));
    if [x0, x1, y0, y1].iter().all(|v| v.is_finite()) && x1 > x0 && y1 > y0 {
        g.rect(Rect::new(x0, y0, x1 - x0, y1 - y0), fill, stroke);
    }
}

/// `a` mixed toward `b` by `t` (0 = `a`, 1 = `b`).
pub(crate) fn mix(a: Color, b: Color, t: f64) -> Color {
    let t = if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let ch = |x: u8, y: u8| (f64::from(x) + (f64::from(y) - f64::from(x)) * t).round() as u8;
    Color::rgb(ch(a.r, b.r), ch(a.g, b.g), ch(a.b, b.b))
}

/// Quantile `p` of sorted finite values (linear interpolation, `h = (n − 1)p`).
pub(crate) fn quantile(sorted: &[f64], p: f64) -> f64 {
    let n = sorted.len();
    if n == 0 {
        return f64::NAN;
    }
    let h = (n - 1) as f64 * p.clamp(0.0, 1.0);
    let lo = h.floor() as usize;
    let hi = h.ceil() as usize;
    let a = sorted.get(lo).copied().unwrap_or(f64::NAN);
    let b = sorted.get(hi).copied().unwrap_or(a);
    a + (b - a) * (h - lo as f64)
}

/// Sorts finite values ascending.
pub(crate) fn sort_floats(v: &mut [f64]) {
    v.sort_by(f64::total_cmp);
}

/// Gaussian kernel density of weighted values `(value, weight)` at `points`
/// evenly spaced over `lo..=hi` (bandwidth 1.06·σ·W^(−1/5) for the total
/// weight W); `None` without spread.
pub(crate) fn kde(values: &[(f64, f64)], lo: f64, hi: f64, points: usize) -> Option<Vec<f64>> {
    let total: f64 = values.iter().map(|(_, w)| *w).sum();
    if !(total > 0.0 && total.is_finite() && hi > lo && points >= 2) {
        return None;
    }
    let mean = values.iter().map(|(v, w)| v * w).sum::<f64>() / total;
    let var = values
        .iter()
        .map(|(v, w)| w * (v - mean) * (v - mean))
        .sum::<f64>()
        / total;
    let bw = 1.06 * var.sqrt() * total.powf(-0.2);
    if !(bw > 0.0 && bw.is_finite()) {
        return None;
    }
    let norm = 1.0 / (total * bw * (2.0 * std::f64::consts::PI).sqrt());
    let out: Vec<f64> = (0..points)
        .map(|i| {
            let x = lo + (hi - lo) * i as f64 / (points - 1) as f64;
            let d: f64 = values
                .iter()
                .map(|(v, w)| {
                    let z = (x - v) / bw;
                    if z.abs() < 8.0 {
                        w * (-0.5 * z * z).exp()
                    } else {
                        0.0
                    }
                })
                .sum();
            d * norm
        })
        .collect();
    out.iter().all(|d| d.is_finite()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantiles_interpolate() {
        let v = [1.0, 2.0, 3.0, 4.0];
        assert_eq!(quantile(&v, 0.0), 1.0);
        assert_eq!(quantile(&v, 0.5), 2.5);
        assert_eq!(quantile(&v, 0.25), 1.75);
        assert_eq!(quantile(&v, 1.0), 4.0);
        assert!(quantile(&[], 0.5).is_nan());
    }

    #[test]
    fn mixing_and_kde_are_bounded() {
        let a = Color::rgb(0, 0, 0);
        let b = Color::rgb(255, 255, 255);
        assert_eq!(mix(a, b, 0.5), Color::rgb(128, 128, 128));
        assert_eq!(mix(a, b, f64::NAN), a);
        assert!(kde(&[(1.0, 1.0)], 0.0, 1.0, 10).is_none());
        assert!(kde(&[(1.0, 1.0), (1.0, 2.0)], 0.0, 2.0, 5).is_none());
        let d = kde(&[(0.0, 1.0), (1.0, 1.0), (2.0, 2.0)], 0.0, 2.0, 5).unwrap_or_default();
        assert_eq!(d.len(), 5);
        assert!(d.iter().all(|y| y.is_finite() && *y > 0.0));
    }

    #[test]
    fn every_type_is_named() {
        assert_eq!(TYPES.len(), 14);
        assert!(TYPES.iter().all(|(id, _)| id.starts_with("dashcraft")));
        assert_eq!(
            display_name("dashcraftOrgChart"),
            Some("Organization chart")
        );
        assert!(!handles("histogram"));
    }
}
