//! Small multiples: a chart per value of the `Rows` role, in a grid.
//!
//! The panels share their value axes, categories and legend. Value labels
//! stand beside the first panel of a row, category labels under the last
//! row. `smallMultiplesLayout` has the grid (`rowCount`, `columnCount`: 2 by
//! 2, `gridPadding`), `subheader` the text above each panel. Rows of panels
//! that don't fit are left out and a scrollbar is drawn.

use pbi_engine::{Value, ValueKey};

use crate::layout::TextAlign;
use crate::scene::{Color, Group, Paint, Rect, RectNode, Stroke, TextAnchor};
use crate::text::TextStyle;

use super::bar::series_legend;
use super::cartesian::{self, Panel, Spec};
use super::colors::series_colors;
use super::labels::{baseline_centered, line_height, tailor};
use super::{ChartCtx, ChartData, ChartKind, SeriesData, bar, line};

/// Default number of rows and of columns.
const DEFAULT_COUNT: f64 = 2.0;
/// Most rows or columns.
const MAX_COUNT: f64 = 6.0;
/// Default `gridPadding`.
const DEFAULT_PADDING: f64 = 6.0;
/// Gap above the first row.
const FIRST_ROW: f64 = 5.0;
/// Gap between a panel and its header.
const HEADER_GAP: f64 = 3.0;
/// Centred headers stand this much right of the middle.
const HEADER_SHIFT: f64 = 2.5;
/// Width of the scrollbar.
const SCROLLBAR: f64 = 8.0;
/// Width taken by the scrollbar and its gap.
const SCROLLBAR_ROOM: f64 = 13.0;
/// Color of the scrollbar's thumb.
const SCROLL_THUMB: Color = Color::rgb(0x8A, 0x88, 0x86);
/// Most panels split off.
const MAX_PANELS: usize = 1_000;

impl SeriesData {
    /// The series with only the given rows.
    fn pick(&self, rows: &[Option<usize>]) -> Self {
        /// `rows` of `all`, blank where a panel lacks a category.
        fn take<T: Clone + Default>(all: &[T], rows: &[Option<usize>]) -> Vec<T> {
            if all.is_empty() {
                return Vec::new();
            }
            rows.iter()
                .map(|r| r.and_then(|r| all.get(r)).cloned().unwrap_or_default())
                .collect()
        }
        Self {
            values: take(&self.values, rows),
            formatted: take(&self.formatted, rows),
            formats: take(&self.formats, rows),
            fills: take(&self.fills, rows),
            line_colors: take(&self.line_colors, rows),
            marker_colors: take(&self.marker_colors, rows),
            highlights: take(&self.highlights, rows),
            highlight_formatted: take(&self.highlight_formatted, rows),
            labels: take(&self.labels, rows),
            ..self.clone()
        }
    }
}

/// A panel or a category: its values, and the text it shows.
#[derive(Debug, Clone)]
struct Part {
    key: Vec<ValueKey>,
    values: Vec<Value>,
    labels: Vec<String>,
}

impl PartialEq for Part {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

/// The different `parts`, in the order they first appear.
fn distinct<'a>(parts: impl Iterator<Item = &'a Part>) -> Vec<Part> {
    let mut order: Vec<Part> = Vec::new();
    for part in parts {
        if !order.contains(part) {
            order.push(part.clone());
        }
    }
    order
}

/// `true` if the rows of every part stand together.
fn is_grouped<'a>(parts: impl Iterator<Item = &'a Part> + Clone) -> bool {
    let changes = parts.clone().zip(parts.clone().skip(1));
    changes.filter(|(a, b)| a != b).count() < distinct(parts).len().max(1)
}

/// The different second parts of `rows`, which are grouped by their first. Not every group has
/// every part: a new one goes after the one before it in its group.
fn merged<'a>(rows: impl Iterator<Item = (&'a Part, &'a Part)>) -> Vec<Part> {
    let mut order: Vec<Part> = Vec::new();
    let mut previous: Option<(&Part, usize)> = None;
    for (group, part) in rows {
        let at = order.iter().position(|p| p == part).unwrap_or_else(|| {
            let before = previous.filter(|(g, _)| *g == group);
            let at = before.map_or(0, |(_, at)| at + 1);
            order.insert(at, part.clone());
            at
        });
        previous = Some((group, at));
    }
    order
}

/// The panels and the categories of `rows`, each in its own order, whichever of the two the
/// query sorted first.
fn orders(rows: &[(Part, Part)]) -> (Vec<Part>, Vec<Part>) {
    let (panels, categories) = (rows.iter().map(|r| &r.0), rows.iter().map(|r| &r.1));
    match (is_grouped(panels.clone()), is_grouped(categories.clone())) {
        (false, true) => (
            merged(rows.iter().map(|(p, c)| (c, p))),
            distinct(categories),
        ),
        (true, false) => (distinct(panels), merged(rows.iter().map(|(p, c)| (p, c)))),
        _ => (distinct(panels), distinct(categories)),
    }
}

/// The chart of every panel with its name; `None` without small multiples.
fn split(data: &ChartData) -> Option<Vec<(String, ChartData)>> {
    let is_panel: Vec<bool> = data
        .category_metas
        .iter()
        .map(|m| m.roles.iter().any(|r| r == "Rows"))
        .collect();
    if !is_panel.contains(&true) {
        return None;
    }
    let part = |row: usize, panel: bool| -> Part {
        let single = data.categories.get(row).map(std::slice::from_ref);
        let labels = data.category_levels.get(row).map(Vec::as_slice).or(single);
        let of = |i: &usize| is_panel.get(*i) == Some(&panel);
        let values: Vec<Value> = data
            .category_values
            .get(row)
            .into_iter()
            .flatten()
            .enumerate()
            .filter(|(i, _)| of(i))
            .map(|(_, v)| v.clone())
            .collect();
        Part {
            key: values.iter().map(ValueKey::from).collect(),
            values,
            labels: labels
                .into_iter()
                .flatten()
                .enumerate()
                .filter(|(i, _)| of(i))
                .map(|(_, l)| l.clone())
                .collect(),
        }
    };
    let keys: Vec<(Part, Part)> = (0..data.len())
        .map(|row| (part(row, true), part(row, false)))
        .collect();
    let (panels, categories) = orders(&keys);
    let metas: Vec<_> = data
        .category_metas
        .iter()
        .zip(&is_panel)
        .filter(|(_, p)| !**p)
        .map(|(m, _)| m.clone())
        .collect();
    let out = panels
        .into_iter()
        .take(MAX_PANELS)
        .map(|panel| {
            let find =
                |category: &Part| keys.iter().position(|(p, c)| *p == panel && c == category);
            let rows: Vec<Option<usize>> = categories.iter().map(find).collect();
            let chart = ChartData {
                categories: categories.iter().map(|c| c.labels.join(" ")).collect(),
                category_values: categories.iter().map(|c| c.values.clone()).collect(),
                category_metas: metas.clone(),
                category_levels: if metas.len() > 1 {
                    categories.iter().map(|c| c.labels.clone()).collect()
                } else {
                    Vec::new()
                },
                series: data.series.iter().map(|s| s.pick(&rows)).collect(),
                rows,
                ..data.clone()
            };
            (panel.labels.join(" "), chart)
        })
        .collect();
    Some(out)
}

/// Draws the chart of one panel.
fn draw(cc: &ChartCtx<'_>) -> Group {
    match cc.kind {
        ChartKind::Bar(stacking) => bar::render_bar(cc, stacking),
        ChartKind::Column(stacking) => bar::render_column(cc, stacking, false),
        ChartKind::Combo(stacking) => bar::render_column(cc, stacking, true),
        _ => line::render(cc),
    }
}

/// The value ranges of one panel, for charts with a category axis at the bottom.
fn spec(cc: &ChartCtx<'_>) -> Option<Spec> {
    match cc.kind {
        ChartKind::Column(stacking) => Some(bar::column_spec(cc, stacking, false)),
        ChartKind::Combo(stacking) => Some(bar::column_spec(cc, stacking, true)),
        ChartKind::Line | ChartKind::Area | ChartKind::StackedArea => Some(line::line_spec(cc)),
        _ => None,
    }
}

/// The range that holds both, if any.
fn unite(a: Option<(f64, f64)>, b: Option<(f64, f64)>) -> Option<(f64, f64)> {
    match (a, b) {
        (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.max(b.1))),
        (a, b) => a.or(b),
    }
}

/// Rows, columns and spacing of the panels.
struct Grid {
    rows: usize,
    columns: usize,
    padding: f64,
    header: TextStyle,
    align: TextAlign,
}

impl Grid {
    /// Reads `smallMultiplesLayout`; no more rows and columns than `panels` need.
    fn read(cc: &ChartCtx<'_>, panels: usize) -> Self {
        let o = cc.objects();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let count = |name: &str| {
            o.number("smallMultiplesLayout", name)
                .unwrap_or(DEFAULT_COUNT)
                .clamp(1.0, MAX_COUNT) as usize
        };
        let columns = count("columnCount").min(panels.max(1));
        Self {
            columns,
            rows: count("rowCount").min(panels.div_ceil(columns).max(1)),
            padding: o
                .number("smallMultiplesLayout", "gridPadding")
                .unwrap_or(DEFAULT_PADDING)
                .clamp(0.0, 50.0),
            header: o.text_style("subheader", "label"),
            align: o
                .text("subheader", "alignment")
                .map_or(TextAlign::Center, |a| TextAlign::parse(&a)),
        }
    }

    /// Height of the header above every panel.
    fn header_height(&self, cc: &ChartCtx<'_>) -> f64 {
        if cc.objects().bool("subheader", "show") == Some(false) {
            0.0
        } else {
            line_height(&self.header).floor()
        }
    }
}

/// Draws the small multiples of `cc`; `None` when the chart has none.
pub fn render(cc: &ChartCtx<'_>) -> Option<Group> {
    if !matches!(
        cc.kind,
        ChartKind::Bar(_)
            | ChartKind::Column(_)
            | ChartKind::Combo(_)
            | ChartKind::Line
            | ChartKind::Area
            | ChartKind::StackedArea
    ) {
        return None;
    }
    let panels = split(cc.data)?;
    let mut g = Group::new();
    let colors = series_colors(&cc.data_point_colors(), cc.data, cc.resolver());
    let mut area = cc.area;
    if let Some(legend) = series_legend(cc, &colors) {
        area = legend.draw(&mut g, area, cc.fonts()).plot;
    }
    let grid = Grid::read(cc, panels.len());
    let header = grid.header_height(cc);
    let contexts: Vec<ChartCtx<'_>> = panels
        .iter()
        .map(|(_, data)| ChartCtx {
            data,
            in_grid: true,
            ..*cc
        })
        .collect();
    let shared = contexts.iter().filter_map(spec).reduce(|a, b| Spec {
        domain: unite(Some(a.domain), Some(b.domain)).unwrap_or(a.domain),
        domain2: unite(a.domain2, b.domain2),
        ..a
    });
    let bars = contexts
        .iter()
        .filter_map(bar::horizontal_domain)
        .fold(None, |all, domain| unite(all, Some(domain)));
    let total_rows = panels.len().div_ceil(grid.columns);
    let scrolls = total_rows > grid.rows;
    let pad = grid.padding;
    let right = area.right() - if scrolls { SCROLLBAR_ROOM } else { 0.0 };
    let rows = grid.rows as f64;
    let columns = grid.columns as f64;
    let between = 2.0 * pad + 1.0;
    let above = header + if header > 0.0 { HEADER_GAP } else { 0.0 };
    let row_gap = 2.0 * pad + above;
    let top = area.y + pad + FIRST_ROW + above;
    let room = |under: f64| {
        let taken = (rows - 1.0) * row_gap + pad + under;
        ((area.bottom() - top - taken) / rows).floor().max(1.0)
    };

    let gaps = 4.0 * pad + (columns - 1.0) * between;
    let panel_width = |sides: f64| ((right - area.x - sides - gaps) / columns).floor().max(1.0);
    let (mut left_w, mut right_w, mut under) = (0.0, 0.0, 0.0);
    if let (Some(shared), Some(first)) = (&shared, contexts.first()) {
        let sides = cartesian::panel_sides(first, shared, room(0.0));
        (left_w, right_w) = sides;
        under = cartesian::panel_label_mode(first, shared, panel_width(left_w + right_w)).1;
    }
    let w = panel_width(left_w + right_w);
    let bounds = Rect::new(area.x + left_w, area.y, columns * w + gaps, area.height);
    let h = room(under);
    let ink = cc.resolver().foreground();
    let last_row_end = top + rows * h + (rows - 1.0) * row_gap + pad;
    let shown = grid.rows * grid.columns;
    for (i, ((name, _), panel_cc)) in panels.iter().zip(&contexts).take(shown).enumerate() {
        let (row, column) = (i / grid.columns, i % grid.columns);
        let x = bounds.x + 2.0 * pad + column as f64 * (w + between);
        let y = top + row as f64 * (h + row_gap);
        let cell = Rect::new(x, y, w, h);
        if header > 0.0 {
            let text = tailor(cc.fonts(), name, &grid.header, w);
            let (tx, anchor) = match grid.align {
                TextAlign::Left => (x, TextAnchor::Start),
                TextAlign::Center => (x + w / 2.0 + HEADER_SHIFT, TextAnchor::Middle),
                TextAlign::Right => (x + w, TextAnchor::End),
            };
            let middle = y - HEADER_GAP - header / 2.0;
            g.text(
                tx,
                baseline_centered(&grid.header, middle),
                text,
                grid.header.clone(),
                anchor,
            );
        }
        let last = i + grid.columns >= panels.len().min(shown);
        let panel = shared.as_ref().map(|s| Panel {
            cell,
            height: cc.area.height,
            domain: s.domain,
            domain2: s.domain2,
            left: (column == 0).then_some(bounds.x),
            right: (column + 1 == grid.columns).then_some(bounds.right()),
            under: last.then_some(y + h + (pad - 1.0).max(0.0)),
        });
        g.push(draw(&ChartCtx {
            area: cell,
            panel: panel.as_ref(),
            bar_domain: bars,
            ..*panel_cc
        }));
    }
    for column in 1..grid.columns {
        let x = bounds.x + 2.0 * pad + column as f64 * (w + between) - pad - 0.5;
        g.line(x, area.y, x, last_row_end, Stroke::new(ink, 1.0));
    }
    for row in 1..grid.rows {
        let y = top + row as f64 * (h + row_gap) - above - pad + 0.5;
        g.line(bounds.x, y, bounds.right(), y, Stroke::new(ink, 1.0));
    }
    if scrolls {
        // Power BI loads one row of panels more than it shows, and sizes the thumb by that.
        let loaded = total_rows.min(grid.rows + 1);
        let track = last_row_end - area.y;
        g.push(
            RectNode::new(Rect::new(
                area.right() - SCROLLBAR,
                area.y,
                SCROLLBAR,
                track * rows / loaded as f64,
            ))
            .fill(Paint::solid(SCROLL_THUMB)),
        );
    }
    Some(g)
}
