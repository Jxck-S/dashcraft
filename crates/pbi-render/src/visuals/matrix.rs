//! Matrix (`pivotTable`): row/column headers, subtotals, stepped layout.
//! (owner: visuals-grids)
//!
//! Builds a grid model ([`super::table::grid`]) from the DataView's
//! [`Matrix`] and renders it with the same engine (and the same formatting
//! objects) as the table; see [`super::table`] for the shared objects.
//!
//! # Rows
//!
//! - **Compact layout** (default; `general.layout` or `rowHeaders.stepped`
//!   = false switches to one column per row level): one row-header column;
//!   each level is indented by `rowHeaders.steppedLayoutIndentation`
//!   (default 10px). An expanded parent row shows its subtotals (bold) on
//!   the row itself when `subTotals.rowSubtotals` is on, else empty cells.
//! - **Tabular layout**: one column per row level; the first row of a group
//!   carries its header, and a bold "Total" row with its subtotals follows.
//! - **Outline layout**: as tabular, with the total before the group's rows.
//! - `subTotals.rowSubtotalsPosition` moves the group totals in every
//!   layout; `subTotals.perRowLevel` switches them per level;
//!   `blankRows.showBlankRows` puts an empty row after every group of the
//!   first level, and after the grand total of the outline layout.
//! - `values.valuesOnRow` gives every value a row below its group instead
//!   of a column.
//! - Expansion: the row levels marked `active` are queried (the first when
//!   none is marked and no state is saved) and are all open unless the state
//!   says otherwise: [`MatrixOptions::expand_depth`] /
//!   [`MatrixOptions::toggled`], or (best effort) the visual's persisted
//!   `expansionStates` (leading levels without `isCollapsed: true`, root
//!   children with `isToggled`). `rowHeaders.showExpandCollapseButtons`
//!   draws `+`/`−` boxes on parents.
//! - The grand total row ("Total", bold) shows when row subtotals are on:
//!   pinned at the bottom in the compact layout, the first row in the
//!   outline layout, and the last row, scrolling with the others, in the
//!   tabular layout.
//!
//! # Columns
//!
//! One header row per column level (cells span their leaf columns ×
//! values), plus a row of value names when there are several values (or no
//! column levels). Subtotal and grand-total columns are headed "Total".
//! Values are right-aligned.
//!
//! # Conditional formatting
//!
//! As the table ([`super::table`]), per value field (`selector.metadata`):
//! "values" are the cells of the rows at the lowest visible level and of
//! the non-total columns; "totals" are subtotal and grand-total rows and
//! columns. Gradient bounds and percent rules use the values. Expanded
//! parents without subtotals (empty cells) are not formatted.
//!
//! # Interactive canvas
//!
//! Every body cell is a group with `HitId::data_point(visual, column,
//! row)`: `column` = grid column (row-header columns first), `row` = index
//! into [`visible_rows`] (which gives the row's level and group path, and
//! with [`MatrixRowRef::cell`] the value a grid column shows; blank rows
//! have no hit id).
//! [`render_with`] takes a scroll offset and the expansion state;
//! [`metrics`] returns the scroll geometry.

use serde::{Deserialize, Serialize};

use crate::conditional::{CellSource, CfSpec, Input, evaluate_cells, find_input};
use crate::dataview::{BLANK_LABEL, CellValue, DataView, Matrix, MatrixNode};
use crate::layout::TextAlign;
use crate::query::{DrillState, InteractionState, drill_levels, drill_state, expansion_state};
use crate::scene::Group;
use crate::theme::{as_bool, as_number, as_text};
use crate::visuals::common::one_line;
use pbi_model::Visual;

use super::VisualCtx;
use super::table::grid::{
    Applies, Grid, GridCell, GridColumn, GridMetrics, GridModel, GridRow, GridScroll, GridStyle,
    HeaderCell, OwnColors, PreparedGrid, RowKind, column_property, expander_lead,
};
use super::table::{dataview, env, parse_align, set_style};

/// Label of subtotal and grand-total rows and columns.
pub const TOTAL_LABEL: &str = "Total";
/// Default stepped-layout indentation per level.
pub const DEFAULT_INDENT: f64 = 10.0;
/// How much closer row-header text stands to its expander when the next
/// level is not pinned.
const UNPINNED_CLOSER: f64 = 3.0;

/// Interactive state of a matrix.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MatrixOptions {
    /// Scroll offset of the body (page units; clamped).
    pub scroll: GridScroll,
    /// Expand every row level above this depth (`0`: first level only,
    /// `usize::MAX`: everything). `None`: the visual's persisted state.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expand_depth: Option<usize>,
    /// Row groups (formatted values from the first level down) whose
    /// expansion is the opposite of `expand_depth`'s.
    pub toggled: Vec<Vec<String>>,
}

/// A visible body row.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatrixRowRef {
    /// Row level of the group (`None` for a tabular subtotal row: see
    /// `subtotal`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<usize>,
    /// Group values from the first level down to this row.
    pub path: Vec<CellValue>,
    /// The row shows subtotals (expanded parent or tabular total row).
    pub subtotal: bool,
    /// An empty separator row (`blankRows.showBlankRows`): no data point.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub blank: bool,
    /// Which cell of the row's node each grid column shows.
    #[serde(default)]
    pub cells: MatrixCells,
}

impl MatrixRowRef {
    /// The node cell shown in grid column `series` (`None` for a row
    /// header, an empty cell or a blank row).
    #[must_use]
    pub fn cell(&self, series: usize) -> Option<MatrixCellRef> {
        let m = &self.cells;
        if self.blank || m.values == 0 {
            return None;
        }
        let k = series.checked_sub(m.header_cols)?;
        let (column, value) = match m.shows {
            RowValues::Columns => (k / m.values, k % m.values),
            RowValues::One(value) => (k, value),
            RowValues::None => return None,
        };
        if column >= m.columns || value >= m.values {
            return None;
        }
        Some(MatrixCellRef {
            cell: column.checked_mul(m.values)?.checked_add(value)?,
            value,
            column,
        })
    }
}

/// How the grid columns of a matrix row map to the cells of its node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MatrixCells {
    /// Grid columns of row headers, before the first value cell.
    pub header_cols: usize,
    /// Value fields.
    pub values: usize,
    /// Column headers (the matrix's leaf columns, totals included).
    pub columns: usize,
    /// The value fields the row shows.
    pub shows: RowValues,
}

/// The value fields a matrix row shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RowValues {
    /// Each one in its own column under every column header.
    #[default]
    Columns,
    /// Only this one, a column per column header (values on rows).
    One(usize),
    /// None: the header row of a group whose values are on the rows below.
    None,
}

/// A value cell of a matrix row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatrixCellRef {
    /// Index in the node's cells (`column * values + value`).
    pub cell: usize,
    /// Index of the value field.
    pub value: usize,
    /// Index of the column header.
    pub column: usize,
}

/// Renders the visual content (see module docs).
pub fn render(ctx: &VisualCtx<'_>) -> Option<Group> {
    render_with(ctx, &MatrixOptions::default())
}

/// Renders the matrix with a scroll offset and expansion state.
pub fn render_with(ctx: &VisualCtx<'_>, opts: &MatrixOptions) -> Option<Group> {
    let Some((model, style, _)) = build(ctx, opts) else {
        return super::placeholder::render(ctx);
    };
    let mut grid = Grid::new(env(ctx), &model, &style, opts.scroll);
    Some(grid.render())
}

/// Scroll geometry of the matrix (`None` without matrix data).
pub fn metrics(ctx: &VisualCtx<'_>, opts: &MatrixOptions) -> Option<GridMetrics> {
    let (model, style, _) = build(ctx, opts)?;
    let grid = Grid::new(env(ctx), &model, &style, opts.scroll);
    Some(grid.metrics().clone())
}

/// The matrix's model, style, layout and body rows for an expansion state,
/// for drawing at any scroll offset (`None` without matrix data;
/// [`render_with`] then draws the placeholder).
pub(crate) fn prepare(ctx: &VisualCtx<'_>, opts: &MatrixOptions) -> Option<PreparedGrid> {
    let (model, style, refs) = build(ctx, opts)?;
    let mut prepared = PreparedGrid::new(env(ctx), model, style);
    prepared.rows = refs;
    Some(prepared)
}

/// The body rows in display order (hit `index` → row identity).
pub fn visible_rows(ctx: &VisualCtx<'_>, opts: &MatrixOptions) -> Vec<MatrixRowRef> {
    build(ctx, opts)
        .map(|(_, _, refs)| refs)
        .unwrap_or_default()
}

/// The row levels to query for a matrix whose reader expanded rows below
/// its shown levels (`opts.toggled`, `opts.expand_depth`): its range in
/// `state` widened down to the deepest expanded row's children (`None`
/// when the range already holds them or the visual has no row levels to
/// drill). The matrix is still rendered with `state`: the added levels
/// only open under the expanded rows.
pub fn query_drill(
    visual: &Visual,
    state: &InteractionState,
    opts: &MatrixOptions,
) -> Option<DrillState> {
    if !matches!(visual.visual_type.as_str(), "pivotTable" | "matrix") {
        return None;
    }
    let deepest = opts.toggled.iter().map(Vec::len).max().unwrap_or(0);
    let wanted = deepest.max(opts.expand_depth.unwrap_or(0));
    if wanted == 0 {
        return None;
    }
    let (_, levels) = drill_levels(visual)?;
    let d = drill_state(visual, state)?;
    let last = d
        .first
        .saturating_add(wanted)
        .min(levels.len().saturating_sub(1));
    (last > d.last).then_some(DrillState { last, ..d })
}

/// Expansion settings.
#[derive(Debug, Clone)]
pub(super) struct Expansion {
    depth: usize,
    toggled: Vec<Vec<String>>,
}

impl Expansion {
    /// The open rows of a slicer that queries `shown` levels for every value:
    /// the saved ones, changed by the reader's `toggled` rows.
    pub(super) fn of_slicer(ctx: &VisualCtx<'_>, shown: usize, toggled: &[Vec<String>]) -> Self {
        let open = shown.saturating_sub(1);
        let mut e = persisted_expansion(ctx, "Values").unwrap_or(Self {
            depth: open,
            toggled: Vec::new(),
        });
        e.depth = e.depth.min(open);
        e.toggled.extend(toggled.iter().cloned());
        e
    }

    fn from(ctx: &VisualCtx<'_>, opts: &MatrixOptions, levels: usize) -> Self {
        // Levels queried only for the rows the reader expanded
        // ([`query_drill`]) stay closed elsewhere.
        let open = query_drill(ctx.visual, ctx.state, opts)
            .and_then(|_| drill_state(ctx.visual, ctx.state))
            .map_or(levels, |d| d.last.saturating_sub(d.first))
            .min(levels.saturating_sub(1));
        match opts.expand_depth {
            Some(depth) => Self {
                depth,
                toggled: opts.toggled.clone(),
            },
            None => {
                // Without a saved state every level that is shown is open.
                let mut e = persisted_expansion(ctx, "Rows").unwrap_or(Self {
                    depth: open,
                    toggled: Vec::new(),
                });
                e.depth = e.depth.min(open);
                e.toggled.extend(opts.toggled.iter().cloned());
                e
            }
        }
    }

    /// Whether the row with the labels `path`, at `depth`, is open.
    pub(super) fn expanded(&self, depth: usize, path: &[String]) -> bool {
        // A row the report saved open and the reader closed is in there twice.
        let toggled = self.toggled.iter().filter(|t| t.as_slice() == path);
        (depth < self.depth) != (toggled.count() % 2 == 1)
    }
}

/// Whether the saved state has a row level below the `shown` ones that is
/// not pinned.
fn next_level_unpinned(ctx: &VisualCtx<'_>, shown: usize) -> bool {
    expansion_state(ctx.visual, "Rows")
        .as_ref()
        .and_then(|state| state.get("levels")?.get(shown))
        .is_some_and(|level| level.get("isPinned").and_then(as_bool) != Some(true))
}

/// Best-effort read of `visual.expansionStates` for the levels of `role`
/// (see module docs).
fn persisted_expansion(ctx: &VisualCtx<'_>, role: &str) -> Option<Expansion> {
    let state = expansion_state(ctx.visual, role)?;
    let mut e = Expansion {
        depth: 0,
        toggled: Vec::new(),
    };
    if let Some(levels) = state.get("levels").and_then(serde_json::Value::as_array) {
        e.depth = levels
            .iter()
            .take_while(|l| l.get("isCollapsed").and_then(as_bool) != Some(true))
            .count();
    }
    fn walk(node: &serde_json::Value, prefix: &[String], out: &mut Vec<Vec<String>>, depth: u8) {
        if depth > 32 {
            return;
        }
        let Some(children) = node.get("children").and_then(serde_json::Value::as_array) else {
            return;
        };
        for child in children {
            let mut path = prefix.to_vec();
            if let Some(ids) = child
                .get("identityValues")
                .and_then(serde_json::Value::as_array)
            {
                path.extend(ids.iter().filter_map(identity_text));
            }
            if child.get("isToggled").and_then(as_bool) == Some(true) {
                out.push(path.clone());
            }
            walk(child, &path, out, depth + 1);
        }
    }
    if let Some(root) = state.get("root") {
        walk(root, &[], &mut e.toggled, 0);
    }
    Some(e)
}

/// Display text of a persisted identity literal (`'Camping'` → `Camping`).
fn identity_text(v: &serde_json::Value) -> Option<String> {
    let raw = v
        .get("Literal")
        .or_else(|| v.get("expr").and_then(|e| e.get("Literal")))?
        .get("Value")?
        .as_str()?;
    let lit = pbi_model::Literal::new(raw).value().ok()?;
    Some(match lit {
        pbi_model::LiteralValue::Text(s) => s,
        pbi_model::LiteralValue::Null => BLANK_LABEL.to_owned(),
        other => other
            .as_f64()
            .map_or_else(|| raw.to_owned(), |n| n.to_string()),
    })
}

fn label(cell: Option<&CellValue>) -> String {
    match cell {
        Some(c) if !(c.formatted.is_empty() && c.is_blank()) => c.formatted.clone(),
        Some(_) => BLANK_LABEL.to_owned(),
        None => String::new(),
    }
}

fn build(
    ctx: &VisualCtx<'_>,
    opts: &MatrixOptions,
) -> Option<(GridModel, GridStyle, Vec<MatrixRowRef>)> {
    let dv = dataview(ctx)?;
    let m = dv.matrix.as_ref()?;
    let props = ctx.theme.visual(ctx.visual);
    let o = props.objects();
    let mut style = GridStyle::resolve(&props, "subTotals");
    if let Some(back) = o.color("rowTotal", "backColor") {
        style.total_bg = Some(back);
    }
    if let Some(color) = o.color("rowTotal", "fontColor") {
        style.total.color = color;
        style.total_value = Some(color);
    }
    let layout = o.text("general", "layout").unwrap_or_default();
    let outline = layout.eq_ignore_ascii_case("outline");
    let stepped = !outline
        && !layout.eq_ignore_ascii_case("tabular")
        && o.bool("rowHeaders", "stepped").unwrap_or(true);
    let per_level = o.bool("subTotals", "perRowLevel").unwrap_or(false);
    let level_totals = m
        .row_levels
        .iter()
        .map(|&meta| {
            m.row_subtotals
                && (!per_level
                    || dv
                        .meta(meta)
                        .and_then(|meta| {
                            column_property(
                                &ctx.visual.objects,
                                "subTotals",
                                "levelSubtotalEnabled",
                                &meta.query_ref,
                            )
                        })
                        .and_then(as_bool)
                        .unwrap_or(true))
        })
        .collect();
    let settings = Settings {
        stepped,
        outline,
        grand_total: m.row_total && !m.row_levels.is_empty() && !m.values.is_empty(),
        totals_first: o
            .text("subTotals", "rowSubtotalsPosition")
            .map_or(stepped || outline, |p| p.eq_ignore_ascii_case("top")),
        level_totals,
        blank_rows: o.bool("blankRows", "showBlankRows").unwrap_or(false),
        indent: o
            .number("rowHeaders", "steppedLayoutIndentation")
            .filter(|n| *n >= 0.0)
            .unwrap_or(DEFAULT_INDENT)
            .min(200.0),
        buttons: o
            .bool("rowHeaders", "showExpandCollapseButtons")
            .unwrap_or(false)
            && ctx.visual.projections_for("Rows").count() > 1,
        expander_lead: expander_lead(&style.row_header),
        closer: if next_level_unpinned(ctx, m.row_levels.len()) {
            UNPINNED_CLOSER
        } else {
            0.0
        },
        levels: m.row_levels.len(),
        more_rows: ctx.visual.projections_for("Rows").count() > m.row_levels.len(),
        column_buttons: ctx.visual.projections_for("Columns").count() > m.column_levels.len()
            && (m.row_levels.is_empty() || expansion_state(ctx.visual, "Columns").is_some()),
        expansion: Expansion::from(ctx, opts, m.row_levels.len()),
        header_align: o
            .text("columnHeaders", "alignment")
            .and_then(|a| parse_align(&a)),
    };
    let (mut model, mut refs, nodes) = model(dv, m, &settings);
    if !ctx.visual.sort.is_empty() {
        let sort = |meta: usize| dv.meta(meta).and_then(|meta| meta.sort);
        let row_cols = model.columns.iter().take_while(|c| c.row_header).count();
        let mixed = settings.stepped && !m.row_levels.iter().all(|&meta| sort(meta).is_some());
        for (column, &meta) in model.columns.iter_mut().take(row_cols).zip(&m.row_levels) {
            column.sort = sort(meta).filter(|_| !mixed);
        }
        if m.column_levels.is_empty() {
            for (column, &meta) in model.columns.iter_mut().skip(row_cols).zip(&m.values) {
                column.sort = sort(meta);
            }
        }
    }
    set_column_widths(&ctx.visual.objects, dv, m, &mut model);
    format_columns(ctx, dv, m, &mut model);
    apply_conditional(ctx, dv, m, &mut model, &nodes);
    let cells = MatrixCells {
        header_cols: model.columns.iter().take_while(|c| c.row_header).count(),
        values: m.values.len(),
        columns: m.columns.len(),
        shows: RowValues::Columns,
    };
    for (r, node) in refs.iter_mut().zip(&nodes) {
        // An open group whose subtotals are hidden or below it shows no
        // values in its own row.
        r.cells = MatrixCells {
            shows: node.map_or(RowValues::None, |_| cells.shows),
            ..cells
        };
    }
    if o.bool("values", "valuesOnRow").unwrap_or(false) && !m.values.is_empty() {
        let names = m.values.iter().map(|&v| {
            dv.meta(v)
                .map(|meta| meta.display_name.clone())
                .unwrap_or_default()
        });
        (model, refs) = values_on_rows(model, &refs, m, &names.collect::<Vec<_>>(), &settings);
    }
    Some((model, style, refs))
}

/// Applies `columnFormatting` to the columns of each value field.
fn format_columns(ctx: &VisualCtx<'_>, dv: &DataView, m: &Matrix, model: &mut GridModel) {
    let objects = &ctx.visual.objects;
    let vc = m.values.len().max(1);
    let row_cols = model.columns.len().saturating_sub(m.columns.len() * vc);
    for (v, &meta) in m.values.iter().enumerate() {
        let Some(query_ref) = dv.meta(meta).map(|meta| meta.query_ref.as_str()) else {
            continue;
        };
        let own = |prop: &str| column_property(objects, "columnFormatting", prop, query_ref);
        let align = own("alignment")
            .and_then(as_text)
            .and_then(|a| parse_align(&a));
        let applies = Applies::read(objects, query_ref);
        for column in model.columns.iter_mut().skip(row_cols + v).step_by(vc) {
            if let Some(align) = align {
                column.align = align;
                if applies.header {
                    column.header_align = align;
                }
            }
            column.font_color = own("fontColor").and_then(|c| ctx.theme.color(c));
            column.back_color = own("backColor").and_then(|c| ctx.theme.color(c));
            column.applies = applies;
        }
    }
}

/// Applies the saved `columnWidth` of row levels and of value columns.
fn set_column_widths(
    objects: &serde_json::Value,
    dv: &DataView,
    m: &Matrix,
    model: &mut GridModel,
) {
    let vc = m.values.len().max(1);
    let row_cols = model.columns.len().saturating_sub(m.columns.len() * vc);
    let query_ref = |meta: usize| dv.meta(meta).map(|meta| meta.query_ref.as_str());
    for (column, &meta) in model.columns.iter_mut().take(row_cols).zip(&m.row_levels) {
        column.width = query_ref(meta)
            .and_then(|q| column_property(objects, "columnWidth", "value", q))
            .and_then(as_number)
            .filter(|w| *w > 0.0);
    }
    for (c, header) in m.columns.iter().enumerate() {
        for v in 0..vc {
            let value = m.values.get(v).and_then(|&meta| query_ref(meta));
            let width = pbi_pbir::objects::entries(objects, "columnWidth")
                .filter(|(_, selector)| {
                    selector.is_some_and(|s| selects_column(s, dv, m, header, value))
                })
                .filter_map(|(props, _)| props.get("value").and_then(as_number))
                .filter(|w| *w > 0.0)
                .last();
            if let Some(column) = model.columns.get_mut(row_cols + c * vc + v) {
                column.width = width;
            }
        }
    }
}

/// Whether a `columnWidth` selector names the column under `header` that
/// shows `value`: by the value field (`metadata`), by the header's path
/// (`scopeId` comparisons) and by whether it is a total.
fn selects_column(
    selector: &serde_json::Value,
    dv: &DataView,
    m: &Matrix,
    header: &crate::dataview::MatrixColumn,
    value: Option<&str>,
) -> bool {
    let metadata = selector.get("metadata").and_then(serde_json::Value::as_str);
    if metadata.is_some() && metadata != value {
        return false;
    }
    let Some(scopes) = selector.get("data").and_then(serde_json::Value::as_array) else {
        return metadata.is_some();
    };
    let property = |column: &serde_json::Value| {
        column
            .pointer("/Column/Property")
            .or_else(|| column.pointer("/HierarchyLevel/Level"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
    };
    let level = |name: &str| {
        m.column_levels.iter().position(|&meta| {
            dv.meta(meta)
                .and_then(|meta| meta.source.property.as_deref())
                .is_some_and(|p| p.eq_ignore_ascii_case(name))
        })
    };
    let mut values = 0;
    let mut total = false;
    for scope in scopes {
        if let Some(of) = scope.pointer("/total/0") {
            let at = property(of).and_then(|p| level(&p));
            if !header.is_total || at != Some(header.path.len()) {
                return false;
            }
            total = true;
            continue;
        }
        let Some(comparison) = scope.pointer("/scopeId/Comparison") else {
            return false;
        };
        let cell = comparison
            .get("Left")
            .and_then(property)
            .and_then(|p| level(&p))
            .and_then(|l| header.path.get(l));
        let wanted = comparison.get("Right").and_then(identity_text);
        let same = cell.zip(wanted).is_some_and(|(cell, wanted)| {
            match (cell.raw.as_f64(), wanted.parse::<f64>()) {
                (Some(a), Ok(b)) => (a - b).abs() < 1e-9,
                _ => cell.raw.to_string() == wanted || cell.formatted == wanted,
            }
        });
        if !same {
            return false;
        }
        values += 1;
    }
    total == header.is_total && values == header.path.len()
}

#[derive(Debug, Clone)]
struct Settings {
    stepped: bool,
    outline: bool,
    grand_total: bool,
    totals_first: bool,
    level_totals: Vec<bool>,
    blank_rows: bool,
    indent: f64,
    buttons: bool,
    expander_lead: f64,
    closer: f64,
    levels: usize,
    more_rows: bool,
    column_buttons: bool,
    expansion: Expansion,
    header_align: Option<TextAlign>,
}

/// `model` with a row per value instead of a column per value (`values.valuesOnRow`).
fn values_on_rows(
    model: GridModel,
    refs: &[MatrixRowRef],
    m: &Matrix,
    names: &[String],
    s: &Settings,
) -> (GridModel, Vec<MatrixRowRef>) {
    let vc = names.len();
    let row_cols = model.columns.len().saturating_sub(m.columns.len() * vc);
    let label_col = row_cols.saturating_sub(1);
    let mut header_rows = model.header_rows;
    let corner: Vec<HeaderCell> = header_rows
        .last()
        .into_iter()
        .flatten()
        .filter(|h| h.col < row_cols)
        .cloned()
        .collect();
    // The last header row holds the names of the values.
    if vc > 1 || m.column_levels.is_empty() {
        header_rows.pop();
    }
    if header_rows.is_empty() {
        header_rows.push(Vec::new());
    }
    for row in &mut header_rows {
        row.retain(|h| h.col >= row_cols);
        for h in row {
            h.col = row_cols + (h.col - row_cols) / vc;
            h.span = (h.span / vc).max(1);
        }
    }
    if let Some(last) = header_rows.last_mut() {
        last.splice(0..0, corner);
    }

    let lone = m.row_levels.is_empty();
    let cells_of = |shows| MatrixCells {
        header_cols: row_cols,
        values: vc,
        columns: m.columns.len(),
        shows,
    };
    let mut rows = Vec::new();
    let mut out_refs = Vec::new();
    let body = model.rows.into_iter().map(Some).zip(refs.iter().map(Some));
    let total = model.total.map(|t| (Some(t), None));
    for (row, id) in body.chain(total) {
        let Some(row) = row else { continue };
        let id = id.cloned().unwrap_or(MatrixRowRef {
            subtotal: true,
            ..MatrixRowRef::default()
        });
        if id.blank {
            let mut row = row;
            row.cells
                .resize(row_cols + m.columns.len(), GridCell::default());
            rows.push(row);
            out_refs.push(id);
            continue;
        }
        let header: Vec<GridCell> = row.cells.iter().take(row_cols).cloned().collect();
        let indent = header.first().map_or(0.0, |c| c.indent);
        if !lone {
            let mut cells = header;
            cells.resize(row_cols + m.columns.len(), GridCell::default());
            rows.push(GridRow {
                cells,
                kind: row.kind,
                line_from: 0,
                band_from: 0,
            });
            out_refs.push(MatrixRowRef {
                cells: cells_of(RowValues::None),
                ..id.clone()
            });
        }
        for (v, name) in names.iter().enumerate() {
            let mut cells = vec![GridCell::default(); row_cols];
            for cell in &mut cells {
                cell.row_header = true;
            }
            if let Some(cell) = cells.get_mut(label_col) {
                cell.text.clone_from(name);
                if !lone && s.stepped {
                    cell.indent = indent + s.indent;
                }
            }
            // Each cell keeps the formatting of the value column it comes from.
            cells.extend((0..m.columns.len()).map(|c| {
                let from = row_cols + c * vc + v;
                let mut cell = row.cells.get(from).cloned().unwrap_or_default();
                if let Some(column) = model.columns.get(from) {
                    cell.align = cell.align.or(Some(column.align));
                    cell.own = Some(OwnColors::of(column));
                }
                cell
            }));
            rows.push(GridRow {
                cells,
                kind: if lone { RowKind::Data } else { row.kind },
                line_from: 0,
                band_from: 0,
            });
            out_refs.push(MatrixRowRef {
                cells: cells_of(RowValues::One(v)),
                ..id.clone()
            });
        }
    }
    for ((index, row), id) in rows.iter_mut().enumerate().zip(&out_refs) {
        for (c, cell) in row.cells.iter_mut().enumerate() {
            cell.hit = (!id.blank).then_some((c, index));
        }
    }
    // One column per column header, with the size, sort and kind of its
    // first value's; the values' own formatting went to their cells.
    let mut columns: Vec<GridColumn> = model.columns.iter().take(row_cols).cloned().collect();
    columns.extend((0..m.columns.len()).map(|c| {
        let first = model
            .columns
            .get(row_cols + c * vc)
            .cloned()
            .unwrap_or_default();
        GridColumn {
            header_align: s.header_align.unwrap_or(TextAlign::Left),
            font_color: None,
            back_color: None,
            applies: Applies::default(),
            ..first
        }
    }));
    (
        GridModel {
            columns,
            header_rows,
            rows,
            total: None,
            first_band: model.first_band,
            truncated: model.truncated,
        },
        out_refs,
    )
}

/// The grid model, the body rows' identities and the node each body row
/// (then the grand-total row) shows values of (`None`: empty cells).
fn model<'m>(
    dv: &DataView,
    m: &'m Matrix,
    s: &Settings,
) -> (GridModel, Vec<MatrixRowRef>, Vec<Option<&'m MatrixNode>>) {
    let vc = m.values.len().max(1);
    let row_cols = if s.stepped {
        1
    } else {
        m.row_levels.len().max(1)
    };
    let value_cols = m.columns.len() * vc;
    let name = |idx: usize| {
        dv.meta(idx)
            .map(|meta| meta.display_name.clone())
            .unwrap_or_default()
    };

    let mut columns = vec![
        GridColumn {
            row_header: true,
            ..GridColumn::default()
        };
        row_cols
    ];
    for k in 0..value_cols {
        columns.push(GridColumn {
            total: m.columns.get(k / vc).is_some_and(|c| c.is_total),
            align: TextAlign::Right,
            header_align: s.header_align.unwrap_or(TextAlign::Left),
            ..GridColumn::default()
        });
    }

    // Header rows: one per column level, then value names.
    let levels = m.column_levels.len();
    let value_names = m.values.len() > 1 || levels == 0;
    let mut header_rows: Vec<Vec<HeaderCell>> = Vec::new();
    for l in 0..levels {
        let mut row = Vec::new();
        let mut c = 0;
        while c < m.columns.len() {
            let Some(col) = m.columns.get(c) else {
                break;
            };
            let col_start = row_cols + c * vc;
            if col.is_total && col.path.len() == l {
                row.push(HeaderCell {
                    col: col_start,
                    span: vc,
                    text: TOTAL_LABEL.to_owned(),
                    total: true,
                    align: None,
                    ..HeaderCell::default()
                });
                c += 1;
                continue;
            }
            if col.path.len() <= l {
                c += 1;
                continue;
            }
            let prefix = col.path.get(..=l);
            let mut end = c + 1;
            while m
                .columns
                .get(end)
                .is_some_and(|n| n.path.len() > l && n.path.get(..=l) == prefix)
            {
                end += 1;
            }
            row.push(HeaderCell {
                col: col_start,
                span: (end - c) * vc,
                text: col
                    .path
                    .get(l)
                    .filter(|value| !value.is_blank())
                    .map_or_else(String::new, |value| one_line(label(Some(value)))),
                expander: s.column_buttons && l + 1 == levels,
                align: None,
                ..HeaderCell::default()
            });
            c = end;
        }
        header_rows.push(row);
    }
    if value_names {
        let mut row = Vec::new();
        for c in 0..m.columns.len() {
            for (v, &idx) in m.values.iter().enumerate() {
                row.push(HeaderCell {
                    col: row_cols + c * vc + v,
                    span: 1,
                    text: name(idx),
                    align: None,
                    ..HeaderCell::default()
                });
            }
        }
        header_rows.push(row);
    }
    if header_rows.is_empty() {
        header_rows.push(Vec::new());
    }
    let corner_rows = header_rows.len().saturating_sub(1);
    for (row, &level) in header_rows
        .iter_mut()
        .take(corner_rows)
        .zip(&m.column_levels)
    {
        row.insert(
            0,
            HeaderCell {
                col: 0,
                span: row_cols,
                text: name(level),
                align: s.header_align,
                ..HeaderCell::default()
            },
        );
    }
    if let Some(last) = header_rows.last_mut() {
        if s.stepped {
            last.insert(
                0,
                HeaderCell {
                    col: 0,
                    span: 1,
                    text: m.row_levels.first().map(|&i| name(i)).unwrap_or_default(),
                    align: Some(s.header_align.unwrap_or(TextAlign::Left)),
                    ..HeaderCell::default()
                },
            );
        } else {
            for (k, &idx) in m.row_levels.iter().enumerate() {
                last.insert(
                    k,
                    HeaderCell {
                        col: k,
                        span: 1,
                        text: name(idx),
                        align: Some(s.header_align.unwrap_or(TextAlign::Left)),
                        ..HeaderCell::default()
                    },
                );
            }
        }
    }

    // Body rows.
    let mut b = RowBuilder {
        s,
        row_cols,
        value_cols,
        rows: Vec::new(),
        refs: Vec::new(),
        nodes: Vec::new(),
    };
    let mut total = s.grand_total.then(|| {
        let mut cells = vec![GridCell::default(); row_cols];
        if let Some(first) = cells.first_mut() {
            first.text = TOTAL_LABEL.to_owned();
            first.spans = row_cols > 1;
            if b.has_expander(0) || (s.buttons && s.stepped) {
                first.indent = s.expander_lead;
            }
        }
        for cell in &mut cells {
            cell.row_header = true;
        }
        cells.extend(b.value_cells(&m.rows, false));
        cells
    });
    let whole = MatrixRowRef {
        subtotal: true,
        ..MatrixRowRef::default()
    };
    if s.outline
        && let Some(cells) = total.take()
    {
        b.push(cells, RowKind::Total, whole.clone(), Some(&m.rows));
        if s.blank_rows {
            b.blank_row();
        }
    }
    b.walk(&m.rows, 0, &[], &[], &mut Vec::new());
    if !s.stepped
        && let Some(cells) = total.take()
    {
        b.push(cells, RowKind::Total, whole, Some(&m.rows));
    }
    b.lines();
    if m.row_levels.is_empty() && !m.values.is_empty() {
        let mut cells = vec![GridCell::default(); row_cols];
        cells.extend(b.value_cells(&m.rows, false));
        b.push(cells, RowKind::Data, MatrixRowRef::default(), Some(&m.rows));
    }
    let total = total.map(|cells| GridRow {
        cells,
        kind: RowKind::Total,
        line_from: 0,
        band_from: 0,
    });
    let mut nodes = b.nodes;
    if total.is_some() {
        nodes.push(Some(&m.rows));
    }
    (
        GridModel {
            columns,
            header_rows,
            rows: b.rows,
            total,
            first_band: usize::from(s.blank_rows && !s.stepped),
            truncated: dv.truncated,
        },
        b.refs,
        nodes,
    )
}

/// The cells of one value field of a matrix as conditional-formatting
/// rules see them: body rows (then the grand-total row) × columns.
struct ValueCells<'a> {
    dv: &'a DataView,
    m: &'a Matrix,
    nodes: &'a [Option<&'a MatrixNode>],
    kinds: Vec<RowKind>,
    value: usize,
}

const OWN: usize = usize::MAX;
const HIDDEN: usize = usize::MAX / 4;

impl ValueCells<'_> {
    fn columns(&self) -> usize {
        self.m.columns.len().max(1)
    }
}

impl CellSource for ValueCells<'_> {
    fn cell_count(&self) -> usize {
        self.nodes.len() * self.columns()
    }

    fn is_total(&self, cell: usize) -> bool {
        let (r, c) = (cell / self.columns(), cell % self.columns());
        self.kinds.get(r).is_some_and(|k| *k != RowKind::Data)
            || self.m.columns.get(c).is_some_and(|col| col.is_total)
    }

    fn bind(&self, input: &Input) -> Option<usize> {
        let Input::Field(field) = input else {
            return Some(OWN);
        };
        let meta = find_input(&self.dv.metadata, field)?;
        if let Some(v) = self.m.values.iter().position(|&x| x == meta) {
            return Some(v);
        }
        let h = self.m.hidden.iter().position(|&x| x == meta)?;
        Some(HIDDEN + h)
    }

    fn value(&self, column: usize, cell: usize) -> pbi_engine::Value {
        let (r, c) = (cell / self.columns(), cell % self.columns());
        let Some(node) = self.nodes.get(r).copied().flatten() else {
            return pbi_engine::Value::Blank;
        };
        let column = if column == OWN { self.value } else { column };
        let found = if column >= HIDDEN {
            node.hidden.get(c * self.m.hidden.len() + (column - HIDDEN))
        } else {
            node.cells.get(c * self.m.values.len() + column)
        };
        found.map(|v| v.raw.clone()).unwrap_or_default()
    }
}

/// Applies the visual's conditional formats to the value cells.
fn apply_conditional(
    ctx: &VisualCtx<'_>,
    dv: &DataView,
    m: &Matrix,
    model: &mut GridModel,
    nodes: &[Option<&MatrixNode>],
) {
    let spec = CfSpec::parse(ctx.visual);
    if spec.is_empty() || m.values.is_empty() {
        return;
    }
    let row_cols = model
        .columns
        .len()
        .saturating_sub(m.columns.len() * m.values.len());
    let kinds: Vec<RowKind> = model
        .rows
        .iter()
        .chain(model.total.iter())
        .map(|r| r.kind)
        .collect();
    for (v, &mi) in m.values.iter().enumerate() {
        let Some(meta) = dv.meta(mi) else {
            continue;
        };
        let rules = spec.rules_for(&meta.query_ref, false);
        if rules.is_empty() {
            continue;
        }
        let source = ValueCells {
            dv,
            m,
            nodes,
            kinds: kinds.clone(),
            value: v,
        };
        let ncols = source.columns();
        let styles = evaluate_cells(&rules, &source, ctx.theme);
        let rows = model.rows.iter_mut().chain(model.total.iter_mut());
        for (r, row) in rows.enumerate() {
            if nodes.get(r).copied().flatten().is_none() {
                continue;
            }
            for c in 0..m.columns.len() {
                let style = styles.get(r * ncols + c).cloned().unwrap_or_default();
                if let Some(cell) = row.cells.get_mut(row_cols + c * m.values.len() + v) {
                    set_style(cell, style);
                }
            }
        }
    }
}

/// Flattens the row hierarchy into grid rows.
struct RowBuilder<'a, 'm> {
    s: &'a Settings,
    row_cols: usize,
    value_cols: usize,
    rows: Vec<GridRow>,
    refs: Vec<MatrixRowRef>,
    /// The node whose values each row shows (`None`: empty cells).
    nodes: Vec<Option<&'m MatrixNode>>,
}

impl<'m> RowBuilder<'_, 'm> {
    fn push(
        &mut self,
        mut cells: Vec<GridCell>,
        kind: RowKind,
        r: MatrixRowRef,
        node: Option<&'m MatrixNode>,
    ) {
        let index = self.rows.len();
        for (c, cell) in cells.iter_mut().enumerate() {
            cell.hit = (!r.blank).then_some((c, index));
        }
        self.rows.push(GridRow {
            cells,
            kind,
            line_from: 0,
            band_from: 0,
        });
        self.refs.push(r);
        self.nodes.push(node);
    }

    fn value_cells(&self, node: &MatrixNode, blank: bool) -> Vec<GridCell> {
        (0..self.value_cols)
            .map(|k| {
                let text = if blank {
                    String::new()
                } else {
                    node.cells
                        .get(k)
                        .map(|c| c.formatted.clone())
                        .unwrap_or_default()
                };
                GridCell::text(text)
            })
            .collect()
    }

    fn walk(
        &mut self,
        node: &'m MatrixNode,
        depth: usize,
        labels: &[String],
        path: &[CellValue],
        open: &mut Vec<GridCell>,
    ) {
        if depth > 64 {
            return;
        }
        let stepped = self.s.stepped;
        for child in &node.children {
            let text = label(child.value.as_ref());
            let mut child_labels = labels.to_vec();
            child_labels.push(text.clone());
            let mut child_path = path.to_vec();
            child_path.push(child.value.clone().unwrap_or_else(CellValue::blank));
            let has_children = !child.children.is_empty();
            let expanded = has_children && self.s.expansion.expanded(depth, &child_labels);
            let total = expanded && self.s.level_totals.get(depth + 1).copied().unwrap_or(false);
            let first = total && self.s.totals_first;

            let mut cell = GridCell {
                text: one_line(text),
                strong: expanded && !stepped,
                ..GridCell::default()
            };
            if stepped {
                cell.indent = depth as f64 * self.s.indent;
            }
            if self.s.buttons && (has_children || self.s.more_rows) {
                cell.expander = Some(expanded);
                cell.closer = self.s.closer;
            } else if self.s.buttons && stepped {
                cell.indent += self.s.expander_lead;
            }

            let id = MatrixRowRef {
                level: child.level.or(Some(depth)),
                path: child_path.clone(),
                subtotal: first,
                ..MatrixRowRef::default()
            };
            if stepped {
                let blank = expanded && !first;
                let mut cells = self.header(vec![cell]);
                cells.extend(self.value_cells(child, blank));
                let kind = if has_children || depth + 1 < self.s.levels {
                    RowKind::Subtotal
                } else {
                    RowKind::Data
                };
                self.push(cells, kind, id, (!blank).then_some(child));
            } else {
                open.resize(depth, GridCell::default());
                open.push(cell);
                if first {
                    self.total_row(child, depth, &child_path, open);
                } else if !expanded {
                    let mut cells = self.header(std::mem::take(open));
                    cells.extend(self.value_cells(child, false));
                    self.push(cells, RowKind::Data, id, Some(child));
                }
            }
            if expanded {
                self.walk(child, depth + 1, &child_labels, &child_path, open);
            }
            if total && !first {
                self.total_row(child, depth, &child_path, open);
            }
            if depth == 0 && self.s.blank_rows {
                self.blank_row();
            }
        }
    }

    /// Whether the row headers of `column` have expand/collapse boxes.
    fn has_expander(&self, column: usize) -> bool {
        self.s.buttons && (column + 1 < self.s.levels || self.s.more_rows)
    }

    /// Row-header cells, filled up to one per row-header column.
    fn header(&self, mut cells: Vec<GridCell>) -> Vec<GridCell> {
        cells.resize(self.row_cols, GridCell::default());
        for cell in &mut cells {
            cell.row_header = true;
        }
        cells
    }

    /// A "Total" row with the subtotals of `node`, after the open group headers.
    fn total_row(
        &mut self,
        node: &'m MatrixNode,
        depth: usize,
        path: &[CellValue],
        open: &mut Vec<GridCell>,
    ) {
        let mut cell = GridCell::text(TOTAL_LABEL);
        let mut cells = Vec::new();
        if self.s.stepped {
            cell.indent = (depth + 1) as f64 * self.s.indent;
            if self.s.buttons {
                cell.indent += self.s.expander_lead - self.s.closer;
            }
        } else {
            cells = std::mem::take(open);
            cells.resize(depth + 1, GridCell::default());
            cell.spans = depth + 2 < self.row_cols;
            if self.has_expander(depth + 1) {
                cell.indent = self.s.expander_lead;
            }
        }
        cells.push(cell);
        let mut cells = self.header(cells);
        cells.extend(self.value_cells(node, false));
        let id = MatrixRowRef {
            path: path.to_vec(),
            subtotal: true,
            ..MatrixRowRef::default()
        };
        self.push(cells, RowKind::Subtotal, id, Some(node));
    }

    /// An empty row (`blankRows.showBlankRows`).
    fn blank_row(&mut self) {
        let mut cells = self.header(Vec::new());
        cells.resize(self.row_cols + self.value_cols, GridCell::default());
        let id = MatrixRowRef {
            blank: true,
            ..MatrixRowRef::default()
        };
        self.push(cells, RowKind::Data, id, None);
    }

    /// Sets where the grid line above each row and its band start: the headers
    /// of groups that go on are left out.
    fn lines(&mut self) {
        if self.s.stepped {
            return;
        }
        for row in &mut self.rows {
            row.line_from = row
                .cells
                .iter()
                .take(self.row_cols)
                .position(|cell| !cell.text.is_empty())
                .unwrap_or(0);
            row.band_from = row
                .cells
                .iter()
                .take(self.row_cols)
                .position(|cell| !cell.text.is_empty() && !cell.strong)
                .unwrap_or(0);
        }
    }
}
