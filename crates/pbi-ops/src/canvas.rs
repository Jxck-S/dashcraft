//! Interactive report canvas: the interaction and view state of every
//! (report, page) of an open document, page renders on a blocking worker,
//! and the click / scroll / tooltip logic behind the `canvas.*` commands.
//!
//! The desktop app, the CLI (`dashcraft run`/`serve`) and agents all use it
//! (ADR-0006, ADR-0007):
//!
//! - **State.** Per page: an `InteractionState` (slicer selections,
//!   selected data points, visuals a bookmark shows or hides) seeded from the report's saved selections, and a
//!   `PageViewState` (table / matrix scroll and expansion, open dropdowns
//!   with their search text). `canvas.reset` goes back to the saved state.
//! - **Renders.** Every render bumps the page's generation and runs on a
//!   blocking worker. A change of the interaction state cancels the renders
//!   of the previous state (their data is obsolete); renders of the same
//!   state (scrolling, dropdowns, search) run to completion. A finished
//!   render is kept and returned if it is newer than the newest completed
//!   one, even while a later render is still running ("newest completed
//!   wins"); an older one fails with `cancelled`, so out-of-order
//!   completions never move the page backwards (callers also drop responses
//!   older than what they show, by `generation`). Query results
//!   ([`PageData`], with its render-cache id) are reused while the
//!   interaction state and the data (engine snapshot, model) are unchanged,
//!   so scrolling and dropdowns only re-render, and `pbi-render`'s visual
//!   cache re-renders only the visuals whose inputs changed (one table on a
//!   scroll).
//! - **Themes.** PBIR reports use their theme files; PBIX layouts and
//!   PBIR-Legacy reports read their base and custom theme resources from
//!   the container.
//! - **Clicks** read the DataViews of the last completed render (what the
//!   caller saw); a page that was never rendered is rendered first.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use pbi_core::container::Container;
use pbi_core::{OpenedDocument, ReportSource};
use pbi_engine::{CancellationToken, EngineSnapshot, Value};
use pbi_model::{
    CommandGroup, ComparisonKind, Condition, DataType, Document, FieldExpr, Literal, LiteralValue,
    Model, Page, Rename, Report, ResourcePackage, ResourceRef, SetFilterDefinition,
    SetVisualObjects, SortDirection, SortItem, Visual, names_eq, renames_between,
};
use pbi_render::dataview::{
    BLANK_LABEL, CellValue, ColumnMeta, DataView, FieldRefKind, ValueColumn,
};
use pbi_render::images::{ImageResource, ImageSource, MAX_IMAGE_BYTES, decode_image};
use pbi_render::layout::{FrameOptions, auto_title};
use pbi_render::query::drillthrough::literal;
use pbi_render::query::persist;
use pbi_render::query::relative::{self, RelativeAnchor, RelativeDateSpec, RelativePeriod};
use pbi_render::query::{
    DATA_TABLE_SUFFIX, DrillAction, DrillthroughPage, FocusState, InteractionState, PointField,
    PointSelection, QueryEnv, QueryLimits, QueryReduction, ReportModels, SlicerSelection,
    VisualTable, allows_cross_report_drillthrough, coerce_literal, cross_report_targets,
    drill_through, drillthrough_page, in_condition, is_slicer_type, slicer_fields, source_name,
    synced_slicers, tooltip_state, visual_tooltip_page,
};
use pbi_render::scene::{HitId, HitKind, HitRegion, Rect};
use pbi_render::svg::{SvgOptions, to_svg};
use pbi_render::theme::{Theme, ThemeResolver};
use pbi_render::visuals::button::{self, ButtonAction};
use pbi_render::visuals::charts::{self, ChartData};
use pbi_render::visuals::matrix::RowValues;
use pbi_render::visuals::navigator::{self, Navigation};
use pbi_render::visuals::slicer::{
    self, NEXT_TILES_INDEX, PREVIOUS_TILES_INDEX, SELECT_ALL_INDEX, SlicerLayout, SlicerMode,
};
use pbi_render::visuals::table::GridScroll;
use pbi_render::visuals::{
    InteractivePage, PageData, PageRenderOptions, PageViewState, VisualInteraction,
    query_page_data, render_interactive_page,
};
use pbi_session::{
    ColumnFilterSpec, FilterSpec, RevisionSnapshot, Session, UnsupportedFilter, filters_from_page,
    filters_from_report, value_to_json,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::dto::FilterSpecOut;
use crate::error::{OpError, OpErrorCode};
use crate::resolve;
use crate::workspace::{DocEntry, lock};

/// Lines of a data point tooltip.
const MAX_TOOLTIP_LINES: usize = 12;
/// Values listed in a selection summary before "and n more".
const MAX_SUMMARY_VALUES: usize = 3;
/// Longest slicer search text (characters).
pub const MAX_SEARCH_CHARS: usize = 256;
/// Longest tooltip / summary value (characters).
const MAX_VALUE_CHARS: usize = 200;
/// Longest visual title (characters).
const MAX_TITLE_CHARS: usize = 120;
/// Hit regions returned per scene.
const MAX_HIT_REGIONS: usize = 100_000;
/// Renders of one page running at once; older ones are cancelled beyond
/// this.
const MAX_RUNNING: usize = 4;
/// Largest theme file read for a legacy report (bytes).
const MAX_THEME_BYTES: u64 = 8 * 1024 * 1024;

/// (report index, page index).
type PageKey = (usize, usize);

fn truncate(text: &str, max_chars: usize) -> String {
    match text.char_indices().nth(max_chars) {
        Some((cut, _)) => format!("{}…", text.get(..cut).unwrap_or_default()),
        None => text.to_owned(),
    }
}

fn superseded() -> OpError {
    OpError::cancelled().context("a newer render of the page started")
}

// ---------------------------------------------------------------------------
// DTOs
// ---------------------------------------------------------------------------

/// A rectangle in page units (canvas pixels at 100% zoom without a
/// viewport).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RectOut {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// A hit region: the `data-hit` id of an SVG group and its bounding box.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct HitRegionOut {
    /// Hit id, e.g. `<visual>|slicerItem|2`; pass it to `canvas.click`.
    pub id: String,
    pub rect: RectOut,
}

/// One visual of a rendered page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CanvasVisualOut {
    /// Internal name, the `visual` part of hit ids.
    pub name: String,
    pub visual_type: String,
    /// Title text, else the automatic title, else the visual type.
    pub title: Option<String>,
    /// Container rectangle (`null` for hidden visuals).
    pub rect: Option<RectOut>,
    pub hidden: bool,
    /// Query error (`⚠ field: message`).
    pub error: Option<String>,
    /// Hover text: the error with its DAX, or a button's tooltip.
    pub tooltip: Option<String>,
    /// Filters and interactions not applied (or only approximately).
    pub warnings: Vec<String>,
    /// The data was cut at the query limits.
    pub truncated: bool,
    /// A button whose click does something (`canvas.click` returns it).
    pub has_action: bool,
    /// Drill levels and options (`canvas.drill`); absent when the visual
    /// has fewer than two levels to drill on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drill: Option<DrillOut>,
    /// The fields the visual can be sorted by and its current sort
    /// (`canvas.sortVisual`); absent for visuals that do not sort.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort: Option<VisualSortOut>,
    /// The visual header's formatting (`visualHeader`); absent for groups.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<VisualHeaderOut>,
}

/// A visual header's formatting (`visualHeader`): the hover toolbar with
/// Focus mode, drill and More options.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct VisualHeaderOut {
    /// `visualHeader.show`: `false` hides the header in reading view
    /// (authoring keeps it, as Desktop does).
    pub show: bool,
    /// Background color (`#RRGGBB`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    /// Icon color (`#RRGGBB`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub foreground: Option<String>,
}

/// Sort direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum SortOrder {
    Ascending,
    Descending,
}

impl From<SortDirection> for SortOrder {
    fn from(d: SortDirection) -> Self {
        match d {
            SortDirection::Ascending => Self::Ascending,
            SortDirection::Descending => Self::Descending,
        }
    }
}

impl From<SortOrder> for SortDirection {
    fn from(d: SortOrder) -> Self {
        match d {
            SortOrder::Ascending => Self::Ascending,
            SortOrder::Descending => Self::Descending,
        }
    }
}

/// A field a visual can be sorted by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SortFieldOut {
    /// The projection's `queryRef` (`canvas.sortVisual`'s `field`).
    pub query_ref: String,
    /// Display name.
    pub label: String,
    /// A measure or an aggregated column (sorted descending by default).
    pub is_value: bool,
}

/// One key of a visual's current sort.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SortKeyOut {
    /// `queryRef` of the field (`None` when it is not on the visual).
    pub query_ref: Option<String>,
    pub label: String,
    pub direction: SortOrder,
}

/// The sort of a visual (the visual header's "Sort axis").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct VisualSortOut {
    pub fields: Vec<SortFieldOut>,
    /// Current sort keys, first first (empty: the visual's default order).
    pub current: Vec<SortKeyOut>,
    /// Sorted differently from the saved report (by `canvas.sortVisual` or
    /// a bookmark).
    pub changed: bool,
}

/// A visual in focus mode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FocusOut {
    pub visual: String,
    /// Its data is shown as a table below it (the table is the visual
    /// named `<visual>~table`).
    pub show_as_table: bool,
}

/// What a data point's context menu offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ContextMenuOut {
    /// The visual (a data table's source visual).
    pub visual: String,
    /// "Copy value": the value under the pointer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy_value: Option<String>,
    /// "Copy selection": the point's fields and values as tab-separated
    /// header and value rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy_selection: Option<String>,
}

/// The drill levels of a visual (an axis, or a matrix's rows, with two or
/// more fields) and what `canvas.drill` can do with them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DrillOut {
    /// The data role whose fields are the levels (`Category`, `Rows`, …).
    pub role: String,
    /// Level display names, top first.
    pub levels: Vec<String>,
    /// First shown level (0-based).
    pub first: usize,
    /// Last shown level (above `first`: expanded).
    pub last: usize,
    /// The drilled values, `Level = value`, top first.
    pub path: Vec<String>,
    pub can_drill_up: bool,
    /// A level below the shown ones exists (down, next, expand).
    pub can_drill_down: bool,
}

/// Scroll position and range of a table / matrix body, a slicer's list or
/// tiles, or a card.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ScrollOut {
    pub x: f64,
    pub y: f64,
    pub max_x: f64,
    pub max_y: f64,
    /// The scrolling area.
    pub viewport: RectOut,
}

/// Interactive geometry of a slicer, table, matrix or card that scrolls.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CanvasInteractionOut {
    pub visual: String,
    /// `slicer`, `table`, `matrix` or `card`.
    pub kind: String,
    pub scroll: Option<ScrollOut>,
    /// Slicers: `dropdown`, `list`, `tile`, `range` or `relative`.
    pub slicer_mode: Option<String>,
    /// Slicer header band.
    pub header: Option<RectOut>,
    /// Collapsed dropdown box, or the button of a relative date picker.
    pub dropdown: Option<RectOut>,
    /// The open popup (in the overlay), `null` when closed.
    pub popup: Option<RectOut>,
    /// Search box, when the slicer has one.
    pub search: Option<RectOut>,
    pub dropdown_open: bool,
    pub search_text: String,
    /// The slicer shows a selection (not "All"; pending or applied).
    pub has_selection: bool,
    /// The slicer has a selection that is not applied yet
    /// (`canvas.applySlicers` applies it).
    #[serde(default)]
    pub pending: bool,
    /// The report adds an Apply button to each slicer (query reduction):
    /// selections stay pending until applied.
    #[serde(default)]
    pub apply_button: bool,
    /// Range slicers: value boxes, slider and bounds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<RangeOut>,
    /// Relative date / time slicers: controls and setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relative: Option<RelativeOut>,
}

/// A range slicer's geometry and bounds; values are numbers, or OADate days
/// (days since 1899-12-30) for dates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RangeOut {
    /// Lower bound box (not in "Before" mode).
    pub low_box: Option<RectOut>,
    /// Upper bound box (not in "After" mode).
    pub high_box: Option<RectOut>,
    /// Slider track; the handles sit on its vertical middle.
    pub track: Option<RectOut>,
    /// The field's smallest and largest value.
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// The current bounds (the data range when unset).
    pub low: Option<f64>,
    pub high: Option<f64>,
    pub low_text: String,
    pub high_text: String,
    /// A date field: values are OADate days.
    pub is_date: bool,
    /// A whole-number field.
    pub integer: bool,
    /// A single value slider (what-if parameters): one box and one handle;
    /// `canvas.setRange` selects the value `low`.
    #[serde(default)]
    pub single: bool,
    /// A single value slider's step: the smallest gap between two of the
    /// field's values (absent for other sliders).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
}

/// Last, next or this period of a relative date slicer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum RelativeAnchorArg {
    #[default]
    Last,
    Next,
    This,
}

/// The period of a relative date slicer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum RelativePeriodArg {
    Minutes,
    Hours,
    #[default]
    Days,
    Weeks,
    CalendarWeeks,
    Months,
    CalendarMonths,
    Years,
    CalendarYears,
}

impl From<RelativeAnchor> for RelativeAnchorArg {
    fn from(a: RelativeAnchor) -> Self {
        match a {
            RelativeAnchor::Last => Self::Last,
            RelativeAnchor::Next => Self::Next,
            RelativeAnchor::This => Self::This,
        }
    }
}

impl From<RelativeAnchorArg> for RelativeAnchor {
    fn from(a: RelativeAnchorArg) -> Self {
        match a {
            RelativeAnchorArg::Last => Self::Last,
            RelativeAnchorArg::Next => Self::Next,
            RelativeAnchorArg::This => Self::This,
        }
    }
}

impl From<RelativePeriod> for RelativePeriodArg {
    fn from(p: RelativePeriod) -> Self {
        match p {
            RelativePeriod::Minutes => Self::Minutes,
            RelativePeriod::Hours => Self::Hours,
            RelativePeriod::Days => Self::Days,
            RelativePeriod::Weeks => Self::Weeks,
            RelativePeriod::CalendarWeeks => Self::CalendarWeeks,
            RelativePeriod::Months => Self::Months,
            RelativePeriod::CalendarMonths => Self::CalendarMonths,
            RelativePeriod::Years => Self::Years,
            RelativePeriod::CalendarYears => Self::CalendarYears,
        }
    }
}

impl From<RelativePeriodArg> for RelativePeriod {
    fn from(p: RelativePeriodArg) -> Self {
        match p {
            RelativePeriodArg::Minutes => Self::Minutes,
            RelativePeriodArg::Hours => Self::Hours,
            RelativePeriodArg::Days => Self::Days,
            RelativePeriodArg::Weeks => Self::Weeks,
            RelativePeriodArg::CalendarWeeks => Self::CalendarWeeks,
            RelativePeriodArg::Months => Self::Months,
            RelativePeriodArg::CalendarMonths => Self::CalendarMonths,
            RelativePeriodArg::Years => Self::Years,
            RelativePeriodArg::CalendarYears => Self::CalendarYears,
        }
    }
}

/// A relative date slicer's controls and setting.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RelativeOut {
    /// The Last / Next / This box.
    pub anchor_box: RectOut,
    /// The number box (not for "This").
    pub duration_box: Option<RectOut>,
    /// The period box.
    pub period_box: RectOut,
    pub anchor: RelativeAnchorArg,
    /// The number of periods, when set.
    pub duration: Option<u32>,
    pub period: RelativePeriodArg,
    pub include_today: bool,
    /// Relative time: only minutes and hours.
    pub time: bool,
    /// A relative condition filters the page.
    pub active: bool,
}

/// A bound of `canvas.setRange`: a number, or an ISO date (`2025-03-01`)
/// or OADate day number for date fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum RangeBound {
    Number(f64),
    Text(String),
}

/// Kind of a Filters pane selection card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum SelectionKind {
    Slicer,
    CrossFilter,
    /// The drillthrough that filters a drillthrough page.
    Drillthrough,
}

/// A slicer selection or the cross-filter, as a Filters pane card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SelectionOut {
    /// Slicer, or the cross-filter source visual.
    pub visual: String,
    pub kind: SelectionKind,
    pub label: String,
    /// `Table[Column]` of each field.
    pub fields: Vec<String>,
    /// `is West or East`, `is not Online`, …
    pub summary: String,
}

/// A rendered page of the interactive canvas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CanvasPageOut {
    pub doc_id: String,
    /// Report name.
    pub report: String,
    /// Page internal name.
    pub page: String,
    pub page_display_name: String,
    /// Render number of this page (increasing): drop older responses.
    pub generation: u32,
    /// The semantic document revision the report, the page and its data
    /// were read at (one revision, even while edits commit).
    pub document_revision: u64,
    /// The page as a standalone SVG document (deterministic; `data-hit`
    /// attributes on interactive groups).
    pub svg: String,
    /// Open slicer dropdown popups, drawn above the page; `null` when none
    /// is open.
    pub overlay_svg: Option<String>,
    pub width: f64,
    pub height: f64,
    /// Hit regions in paint order (hit-test from the end).
    pub hit_regions: Vec<HitRegionOut>,
    /// Hit regions of the overlay (above every page region).
    pub overlay_hit_regions: Vec<HitRegionOut>,
    /// Every visual of the page (hidden ones included), in page order.
    pub visuals: Vec<CanvasVisualOut>,
    pub interactions: Vec<CanvasInteractionOut>,
    /// Slicer selections and the cross-filter.
    pub selections: Vec<SelectionOut>,
    /// Report + page filters + selections as a filter spec (what cards are
    /// evaluated in, ignoring per-visual interactions).
    pub effective_filters: FilterSpecOut,
    /// The state equals the report's saved state.
    pub is_default: bool,
    /// Unreadable saved slicer selections.
    pub warnings: Vec<String>,
    /// Query + render wall time.
    pub duration_ms: u32,
    /// The visual in focus mode (`canvas.focus`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<FocusOut>,
    /// The spotlighted visual (`canvas.setSpotlight`, bookmarks).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spotlight: Option<String>,
}

/// What a click on an action button asks the caller to do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CanvasAction {
    /// Back to the previous page of the navigation history.
    Back,
    /// Go to a page of the same report.
    Navigate { page: String, display_name: String },
    /// A web link: never opened automatically.
    WebUrl { url: String },
    /// A bookmark was applied to the canvas state of its pages; go to
    /// `page` when present.
    Bookmark {
        name: String,
        display_name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        page: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        page_display_name: Option<String>,
        /// Parts of the bookmark DashCraft does not apply yet.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        not_applied: Vec<String>,
    },
    /// A drillthrough filtered drillthrough page `page`: go to it (in
    /// report `report` when it is another report).
    Drillthrough {
        page: String,
        display_name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        report: Option<String>,
        /// Parts of the source's filter context not kept.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        not_applied: Vec<String>,
    },
    /// An action DashCraft cannot carry out (Q&A, a drillthrough without a
    /// selection, …).
    NotAvailable { message: String },
}

/// One line of a data point tooltip.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TooltipLineOut {
    pub label: String,
    pub value: String,
}

/// A report-page tooltip rendered for a hovered data point.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TooltipPageOut {
    /// Internal name of the tooltip page.
    pub page: String,
    pub display_name: String,
    /// Page size (page units).
    pub width: f64,
    pub height: f64,
    /// The rendered page.
    pub svg: String,
    /// Parts of the hovered point's filter context not applied.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub not_applied: Vec<String>,
    /// Visuals of the tooltip page that failed, as `visual: message`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
    pub duration_ms: u32,
}

/// Modifier keys of a click (`ctrl` is Ctrl, or ⌘ on macOS).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub ctrl: bool,
    pub shift: bool,
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

/// Canvas state of one open document.
#[derive(Default)]
pub struct CanvasStore {
    pages: Mutex<HashMap<PageKey, PageEntry>>,
    /// Theme of each report (by index), resolved once.
    themes: Mutex<HashMap<usize, Arc<ThemeResolver>>>,
    /// The bookmark applied last in each report (by index): the selected
    /// item of its bookmark navigators.
    active_bookmarks: Mutex<HashMap<usize, String>>,
    /// The model with each report's report-level measures.
    report_models: ReportModels,
}

impl fmt::Debug for CanvasStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CanvasStore")
            .field("pages", &lock(&self.pages).len())
            .finish_non_exhaustive()
    }
}

/// Interaction and view state of one page.
struct PageEntry {
    state: InteractionState,
    /// The report's saved state, for `canvas.reset`.
    initial: InteractionState,
    /// The model whose table, column and measure names `state` and
    /// `initial` use; renames since (edits, undo, redo) are applied to them
    /// before the next use.
    names: Arc<Model>,
    /// Saved slicer selections that could not be read.
    problems: Vec<String>,
    /// The `objects` of the page's slicers `initial` was read from: when
    /// they change (`report.state.persist`, undo), `initial` is read again.
    saved: Vec<serde_json::Value>,
    /// The names of the page's slicers when `saved` was read: a slicer added
    /// since starts at its saved selection.
    slicers: Vec<String>,
    view: PageViewState,
    /// Viewport of the last `canvas.render` (later renders reuse it).
    viewport: Option<(f64, f64)>,
    /// Bumped whenever `state` changes: cached query results are stale.
    state_version: u64,
    /// Bumped by every render; a finished render is kept only if it is
    /// newer than `last`.
    generation: u32,
    /// Renders in progress, oldest first.
    running: Vec<Running>,
    /// The newest completed render.
    last: Option<Arc<LastRender>>,
}

/// A render in progress.
struct Running {
    generation: u32,
    state_version: u64,
    cancel: CancellationToken,
}

/// `a` is a later generation than `b` (wrapping counters).
fn is_newer(a: u32, b: u32) -> bool {
    a != b && a.wrapping_sub(b) < u32::MAX / 2
}

/// What the newest completed render queried and laid out.
struct LastRender {
    generation: u32,
    state_version: u64,
    snapshot: Arc<EngineSnapshot>,
    model: Arc<Model>,
    /// The page as rendered (clicks read its fields).
    page: Arc<Page>,
    /// The "view as" culture whose captions label the data.
    culture: Option<String>,
    /// The state `data` was queried with when the view widened it
    /// ([`PageViewState::query_state`]).
    query: Option<InteractionState>,
    data: Arc<PageData>,
    interactions: Vec<VisualInteraction>,
}

impl LastRender {
    fn dataview(&self, visual: &str) -> Option<&DataView> {
        self.data.get(visual).and_then(|r| r.as_ref().ok())
    }

    fn interaction(&self, visual: &str) -> Option<&VisualInteraction> {
        self.interactions.iter().find(|i| i.name == visual)
    }
}

impl PageEntry {
    fn new(page: &Page, model: &Arc<Model>) -> Self {
        let (state, problems) = InteractionState::from_page(page);
        Self {
            initial: state.clone(),
            state,
            names: Arc::clone(model),
            problems,
            saved: slicer_objects_of(page).cloned().collect(),
            slicers: slicer_names_of(page),
            view: PageViewState::new(),
            viewport: None,
            state_version: 0,
            generation: 0,
            running: Vec::new(),
            last: None,
        }
    }

    /// Renames the fields of the selections (cross-filter points, slicer
    /// conditions) after the model's tables, columns or measures were
    /// renamed, so they keep filtering; `canvas.reset` gets the renamed
    /// saved state.
    fn follow_renames(&mut self, model: &Arc<Model>) {
        if Arc::ptr_eq(&self.names, model) {
            return;
        }
        let renames = renames_between(&self.names, model);
        self.names = Arc::clone(model);
        if renames.is_empty() {
            return;
        }
        rename_state(&mut self.initial, &renames);
        let mut state = self.state.clone();
        rename_state(&mut state, &renames);
        self.set_state(state);
    }

    /// Reads the saved slicer selections (`initial`) again when the page's
    /// slicers were saved with another state since; a slicer added since
    /// (`model.whatIf.create`'s slider, a redo) takes its saved selection,
    /// the others keep the reader's.
    fn follow_page(&mut self, page: &Page) {
        if slicer_objects_of(page).eq(self.saved.iter()) {
            return;
        }
        let (initial, problems) = InteractionState::from_page(page);
        let mut state = self.state.clone();
        for v in page
            .visuals
            .iter()
            .filter(|v| is_slicer_type(&v.visual_type))
        {
            let name = &v.name;
            if self.slicers.contains(name) {
                continue;
            }
            match initial.slicer_selections.get(name) {
                Some(selection) => {
                    state
                        .slicer_selections
                        .insert(name.clone(), selection.clone());
                }
                None => {
                    state.slicer_selections.shift_remove(name);
                }
            }
        }
        self.initial = initial;
        self.problems = problems;
        self.saved = slicer_objects_of(page).cloned().collect();
        self.slicers = slicer_names_of(page);
        self.set_state(state);
    }

    /// Replaces the interaction state; `true` if it changed.
    fn set_state(&mut self, state: InteractionState) -> bool {
        if state == self.state {
            return false;
        }
        self.state = state;
        self.state_version += 1;
        true
    }

    fn last(&self) -> Result<Arc<LastRender>, OpError> {
        self.last.clone().ok_or_else(|| {
            OpError::invalid_params("the page has not been rendered yet: call canvas.render first")
        })
    }
}

/// The names of `page`'s slicers, in order.
fn slicer_names_of(page: &Page) -> Vec<String> {
    page.visuals
        .iter()
        .filter(|v| is_slicer_type(&v.visual_type))
        .map(|v| v.name.clone())
        .collect()
}

/// The `objects` of `page`'s slicers, in order.
fn slicer_objects_of(page: &Page) -> impl Iterator<Item = &serde_json::Value> {
    page.visuals
        .iter()
        .filter(|v| is_slicer_type(&v.visual_type))
        .map(|v| &v.objects)
}

/// Applies `renames`, in order, to the fields of a page's selections and
/// sort and filter overrides.
fn rename_state(state: &mut InteractionState, renames: &[Rename]) {
    for rename in renames {
        for selection in state.slicer_selections.values_mut() {
            if let Some(condition) = &mut selection.condition {
                rename.apply_to_condition(condition);
            }
        }
        if let Some(points) = &mut state.selected_points {
            for f in points.points.iter_mut().flatten() {
                rename.apply_to_field(&mut f.field);
            }
        }
        for item in state.sort.values_mut().flatten() {
            rename.apply_to_field(&mut item.field);
        }
        for condition in state.filters.conditions_mut() {
            rename.apply_to_condition(condition);
        }
        if let Some(drill) = &mut state.drillthrough {
            for f in drill.selection.points.iter_mut().flatten() {
                rename.apply_to_field(&mut f.field);
            }
            for condition in &mut drill.carried {
                rename.apply_to_condition(condition);
            }
        }
        for step in state.drill.values_mut().flat_map(|d| d.path.iter_mut()) {
            rename.apply_to_field(&mut step.field);
        }
    }
}

/// A render prepared under the store lock.
struct Job {
    key: PageKey,
    generation: u32,
    state: InteractionState,
    /// The state to query with when the view widens `state` (rows of a
    /// matrix expanded below its shown levels).
    query: Option<InteractionState>,
    is_default: bool,
    problems: Vec<String>,
    view: PageViewState,
    viewport: Option<(f64, f64)>,
    state_version: u64,
    cached: Option<Arc<PageData>>,
    cancel: CancellationToken,
    active_bookmark: Option<String>,
    culture: Option<String>,
}

impl CanvasStore {
    /// Runs `f` on the page's entry, created from `page` on first use, with
    /// its selections following the renames up to `model`.
    fn update<R>(
        &self,
        key: PageKey,
        page: &Page,
        model: &Arc<Model>,
        f: impl FnOnce(&mut PageEntry) -> R,
    ) -> R {
        let mut pages = lock(&self.pages);
        let entry = pages
            .entry(key)
            .or_insert_with(|| PageEntry::new(page, model));
        entry.follow_renames(model);
        entry.follow_page(page);
        f(entry)
    }

    /// Starts a render: a newer generation; cancels the running renders of
    /// an older interaction state (and the oldest beyond [`MAX_RUNNING`]).
    fn begin(&self, key: PageKey, page: &Page, env: &QueryEnv, culture: Option<&str>) -> Job {
        let active_bookmark = self.active_bookmark(key.0);
        self.update(key, page, &env.model, |entry| {
            entry.generation = entry.generation.wrapping_add(1);
            let version = entry.state_version;
            entry.running.retain(|r| {
                let current = r.state_version == version;
                if !current {
                    r.cancel.cancel();
                }
                current
            });
            while entry.running.len() >= MAX_RUNNING {
                let oldest = entry.running.remove(0);
                oldest.cancel.cancel();
            }
            let cancel = CancellationToken::new();
            entry.running.push(Running {
                generation: entry.generation,
                state_version: version,
                cancel: cancel.clone(),
            });
            let query = match entry.view.query_state(page, &entry.state) {
                Cow::Borrowed(_) => None,
                Cow::Owned(query) => Some(query),
            };
            let cached = entry
                .last
                .as_ref()
                .filter(|l| {
                    l.state_version == entry.state_version
                        && Arc::ptr_eq(&l.snapshot, &env.snapshot)
                        && Arc::ptr_eq(&l.model, &env.model)
                        && l.culture.as_deref() == culture
                        && l.query.as_ref().map(|q| &q.drill) == query.as_ref().map(|q| &q.drill)
                })
                .map(|l| Arc::clone(&l.data));
            Job {
                key,
                generation: entry.generation,
                is_default: entry.state == entry.initial,
                state: entry.state.clone(),
                query,
                problems: entry.problems.clone(),
                view: entry.view.clone(),
                viewport: entry.viewport,
                state_version: entry.state_version,
                cached,
                cancel,
                active_bookmark,
                culture: culture.map(str::to_owned),
            }
        })
    }

    /// Internal name of the bookmark applied last in report `report`.
    fn active_bookmark(&self, report: usize) -> Option<String> {
        lock(&self.active_bookmarks).get(&report).cloned()
    }

    /// Records `name` as the bookmark applied last; `true` if it changed.
    fn set_active_bookmark(&self, report: usize, name: &str) -> bool {
        lock(&self.active_bookmarks)
            .insert(report, name.to_owned())
            .is_none_or(|old| old != name)
    }

    /// Keeps a finished render if it was not cancelled and is newer than
    /// the newest completed one (never moves the page backwards).
    fn finish(&self, job: &Job, last: LastRender) -> Result<(), OpError> {
        let mut pages = lock(&self.pages);
        let entry = pages.get_mut(&job.key).ok_or_else(superseded)?;
        entry.running.retain(|r| r.generation != job.generation);
        let older = entry
            .last
            .as_ref()
            .is_some_and(|l| !is_newer(job.generation, l.generation));
        if job.cancel.is_cancelled() || older {
            return Err(superseded());
        }
        entry.last = Some(Arc::new(last));
        Ok(())
    }

    fn theme(&self, session: &Session, index: usize) -> Arc<ThemeResolver> {
        let mut themes = lock(&self.themes);
        let opened = session.opened();
        Arc::clone(
            themes
                .entry(index)
                .or_insert_with(|| Arc::new(report_theme(&opened, index))),
        )
    }

    fn has_render(&self, key: PageKey) -> bool {
        lock(&self.pages)
            .get(&key)
            .is_some_and(|e| e.last.is_some())
    }

    /// Pages of report `index` with a canvas state, in page order.
    fn pages_of(&self, index: usize) -> Vec<usize> {
        let mut pages: Vec<usize> = lock(&self.pages)
            .keys()
            .filter(|(r, _)| *r == index)
            .map(|(_, p)| *p)
            .collect();
        pages.sort_unstable();
        pages
    }

    /// The edits that save the reading state of report `index` into it
    /// (`report.state.persist`): the applied selection of every slicer that
    /// differs from its saved one (pending selections are not applied yet)
    /// and the filter cards a bookmark changed. Report-level filter
    /// overrides come from the first page (in page order) that has them.
    pub(crate) fn persist_plan(
        &self,
        revision: &RevisionSnapshot,
        index: usize,
    ) -> Result<PersistPlan, OpError> {
        let report = resolve::report_in(&revision.document, index)?;
        let model = self.model(revision, &report);
        let mut plan = PersistPlan {
            group: CommandGroup::new("Save reading state"),
            visuals: Vec::new(),
            filters: Vec::new(),
            skipped: Vec::new(),
        };
        let mut report_filters: HashSet<String> = HashSet::new();
        for p in self.pages_of(index) {
            let Some(page) = report.pages.get(p) else {
                continue;
            };
            let (state, initial) = self.update((index, p), page, &model, |e| {
                (e.state.clone(), e.initial.clone())
            });
            for v in page
                .visuals
                .iter()
                .filter(|v| is_slicer_type(&v.visual_type))
            {
                let applied = state.slicer_selections.get(&v.name);
                if applied == initial.slicer_selections.get(&v.name) {
                    continue;
                }
                match persist::slicer_objects(v, applied) {
                    Ok(objects) if objects != v.objects => {
                        plan.group.commands.push(Box::new(SetVisualObjects {
                            visual: v.id,
                            objects,
                        }));
                        plan.visuals.push(v.name.clone());
                    }
                    Ok(_) => {}
                    Err(reason) => plan
                        .skipped
                        .push(format!("slicer `{}`: {reason}", visual_label(v))),
                }
            }
            for (name, condition) in &state.filters.report {
                if report_filters.insert(name.clone())
                    && let Some(f) = report.filters.iter().find(|f| f.name == *name)
                {
                    plan.filter(f, condition.as_ref(), "report filter");
                }
            }
            for (name, condition) in &state.filters.page {
                if let Some(f) = page.filters.iter().find(|f| f.name == *name) {
                    plan.filter(f, condition.as_ref(), "page filter");
                }
            }
            for (visual, overrides) in &state.filters.visuals {
                let Some(v) = page.visuals.iter().find(|v| v.name == *visual) else {
                    continue;
                };
                for (name, condition) in overrides {
                    if let Some(f) = v.filters.iter().find(|f| f.name == *name) {
                        plan.filter(f, condition.as_ref(), "visual filter");
                    }
                }
            }
        }
        Ok(plan)
    }

    /// Drops the filter overrides of report `index`'s pages that no longer
    /// change anything (their condition was saved into the report).
    pub(crate) fn drop_saved_overrides(&self, revision: &RevisionSnapshot, index: usize) {
        let Ok(report) = resolve::report_in(&revision.document, index) else {
            return;
        };
        let model = self.model(revision, &report);
        let saved = |filters: &[pbi_model::Filter], name: &str, c: &Option<Condition>| {
            filters.iter().any(|f| f.name == name && f.condition == *c)
        };
        for p in self.pages_of(index) {
            let Some(page) = report.pages.get(p) else {
                continue;
            };
            self.update((index, p), page, &model, |e| {
                let mut state = e.state.clone();
                let filters = &mut state.filters;
                filters
                    .report
                    .retain(|name, c| !saved(&report.filters, name, c));
                filters
                    .page
                    .retain(|name, c| !saved(&page.filters, name, c));
                for (visual, overrides) in &mut filters.visuals {
                    if let Some(v) = page.visuals.iter().find(|v| v.name == *visual) {
                        overrides.retain(|name, c| !saved(&v.filters, name, c));
                    }
                }
                filters.visuals.retain(|_, o| !o.is_empty());
                e.set_state(state);
            });
        }
    }

    /// Cancels every running render (the document is closed).
    pub fn cancel_all(&self) {
        for entry in lock(&self.pages).values_mut() {
            for r in entry.running.drain(..) {
                r.cancel.cancel();
            }
        }
    }

    /// Cancels every running render and forgets the view state of every
    /// page and the report themes (the document was reloaded).
    pub fn reset(&self) {
        self.cancel_all();
        lock(&self.pages).clear();
        lock(&self.themes).clear();
        lock(&self.active_bookmarks).clear();
    }
}

/// What `report.state.persist` writes (see [`CanvasStore::persist_plan`]).
pub(crate) struct PersistPlan {
    /// One undoable edit.
    pub group: CommandGroup,
    /// The slicers whose selection is saved.
    pub visuals: Vec<String>,
    /// The filter cards whose condition is saved.
    pub filters: Vec<String>,
    /// What cannot be saved, and why.
    pub skipped: Vec<String>,
}

impl PersistPlan {
    fn filter(&mut self, filter: &pbi_model::Filter, condition: Option<&Condition>, level: &str) {
        if filter.condition.as_ref() == condition {
            return;
        }
        let label = filter.display_name.as_deref().unwrap_or(&filter.name);
        match persist::filter_with(filter, condition) {
            Ok(new) => {
                self.group.commands.push(Box::new(SetFilterDefinition {
                    filter: filter.id,
                    condition: new.condition,
                    raw: new.raw,
                }));
                self.filters.push(filter.name.clone());
            }
            Err(reason) => self.skipped.push(format!("{level} `{label}`: {reason}")),
        }
    }
}

/// The theme of report `index`: a PBIR report's theme files, else (PBIX
/// layouts, PBIR-Legacy) the base and custom theme resources read from the
/// container (the built-in default when they are missing or unreadable).
/// The report's registered images are attached ([`ReportImages`]).
#[must_use]
pub fn report_theme(opened: &OpenedDocument, index: usize) -> ThemeResolver {
    let theme = match opened.report_sources.get(index) {
        Some(ReportSource::Pbir { report, .. }) => ThemeResolver::from_pbir(report),
        _ => {
            let (base, custom) = report_theme_values(opened, index);
            ThemeResolver::new(Theme::from_values(base.as_ref(), custom.as_ref()))
        }
    };
    match opened.document.reports.get(index) {
        Some(report) if !report.resource_packages.is_empty() => {
            let folder = opened
                .report_sources
                .get(index)
                .map(ReportSource::folder)
                .unwrap_or_default();
            theme.with_images(Arc::new(ReportImages {
                container: Arc::clone(&opened.container),
                folder: folder.trim_end_matches('/').to_owned(),
                packages: report.resource_packages.clone(),
                decoded: Mutex::default(),
            }))
        }
        _ => theme,
    }
}

/// Most decoded images kept per report.
const MAX_DECODED_IMAGES: usize = 64;

/// Decoded images by (package, item); `None` for refused ones.
type DecodedImages = HashMap<(String, String), Option<Arc<ImageResource>>>;

/// A report's resource-package images, read from its container and decoded
/// on first use ([`decode_image`]: validated, size-capped).
#[derive(Debug)]
struct ReportImages {
    container: Arc<dyn Container>,
    /// The report folder in the container (`""` at the root).
    folder: String,
    packages: Vec<ResourcePackage>,
    decoded: Mutex<DecodedImages>,
}

impl ReportImages {
    /// The bytes of a registered item (`StaticResources/<package>/<path>`).
    fn read(&self, package: &str, item: &str) -> Option<Vec<u8>> {
        let relative = self
            .packages
            .iter()
            .filter(|p| {
                names_eq(&p.name, package)
                    || p.kind.as_deref().is_some_and(|k| names_eq(k, package))
            })
            .find_map(|p| {
                p.items
                    .iter()
                    .find(|i| names_eq(&i.name, item))
                    .map(|i| format!("StaticResources/{}/{}", p.name, i.path))
            })?;
        let path = if self.folder.is_empty() {
            relative
        } else {
            format!("{}/{relative}", self.folder)
        };
        let size = self.container.entry(&path)?.size;
        if usize::try_from(size).map_or(true, |s| s > MAX_IMAGE_BYTES) {
            return None;
        }
        self.container.read(&path).ok()
    }
}

impl ImageSource for ReportImages {
    fn image(&self, package: &str, item: &str) -> Option<Arc<ImageResource>> {
        let key = (package.to_owned(), item.to_owned());
        if let Some(hit) = lock(&self.decoded).get(&key) {
            return hit.clone();
        }
        let decoded = self
            .read(package, item)
            .and_then(|bytes| decode_image(&bytes).ok())
            .map(Arc::new);
        let mut memo = lock(&self.decoded);
        if memo.len() < MAX_DECODED_IMAGES {
            memo.insert(key, decoded.clone());
        }
        decoded
    }
}

/// The base and custom theme JSON of report `index`, when readable.
#[must_use]
pub fn report_theme_values(
    opened: &OpenedDocument,
    index: usize,
) -> (Option<serde_json::Value>, Option<serde_json::Value>) {
    let Some(report) = opened.document.reports.get(index) else {
        return (None, None);
    };
    let folder = opened
        .report_sources
        .get(index)
        .map(ReportSource::folder)
        .unwrap_or_default();
    let read = |resource: Option<&ResourceRef>| {
        resource
            .and_then(|r| read_theme_resource(opened, folder, report, r))
            .map(serde_json::Value::Object)
    };
    (
        read(report.theme.base_theme.as_ref()),
        read(report.theme.custom_theme.as_ref()),
    )
}

fn read_theme_resource(
    opened: &OpenedDocument,
    folder: &str,
    report: &Report,
    resource: &ResourceRef,
) -> Option<serde_json::Map<String, serde_json::Value>> {
    let relative = report.static_resource_path(resource)?;
    let path = if folder.is_empty() {
        relative
    } else {
        format!("{}/{relative}", folder.trim_end_matches('/'))
    };
    let container = opened.container.as_ref();
    if container
        .entry(&path)
        .is_none_or(|e| e.size > MAX_THEME_BYTES)
    {
        return None;
    }
    let text = container.read_text(&path).ok()?.text;
    match serde_json::from_str(&text).ok()? {
        serde_json::Value::Object(map) => Some(map),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Targets and renders
// ---------------------------------------------------------------------------

/// A page of an open document.
pub struct Target {
    entry: Arc<DocEntry>,
    report: usize,
    page: usize,
}

impl fmt::Debug for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Target")
            .field("doc", &self.entry.id())
            .field("report", &self.report)
            .field("page", &self.page)
            .finish()
    }
}

impl Target {
    /// Resolves `report` / `page` (see [`resolve::report_index`],
    /// [`resolve::page_index`]).
    ///
    /// # Errors
    /// `notFound`, `noDocument`, `invalidParams`.
    pub fn resolve(
        entry: Arc<DocEntry>,
        report: Option<&str>,
        page: Option<&str>,
    ) -> Result<Self, OpError> {
        let session = entry.session();
        let report = resolve::report_index(session, report)?;
        let report_snapshot = resolve::report_at(session, report)?;
        let page = resolve::page_index(&report_snapshot, page)?;
        Ok(Self {
            entry,
            report,
            page,
        })
    }

    fn key(&self) -> PageKey {
        (self.report, self.page)
    }

    /// Index of the page.
    #[must_use]
    pub fn page_index(&self) -> usize {
        self.page
    }

    /// Internal names of the report's pages.
    ///
    /// # Errors
    /// `notFound` when the report is gone.
    pub fn page_names(&self) -> Result<Vec<String>, OpError> {
        let report = resolve::report_in(&self.entry.session().document(), self.report)?;
        Ok(report.pages.into_iter().map(|p| p.name).collect())
    }

    fn report_and_page(&self) -> Result<(Report, Page), OpError> {
        let document = self.entry.session().document();
        self.locate(&document)
    }

    /// The "view as" culture of the session, if any.
    fn culture(&self) -> Option<String> {
        self.entry.session().view_as().and_then(|v| v.culture)
    }

    /// The report and the page of document, the page labelled in the
    /// "view as" culture ([pbi_model::Culture::translate_page_labels]).
    fn locate(&self, document: &Document) -> Result<(Report, Page), OpError> {
        let (report, mut page) = locate(document, self.report, self.page)?;
        self.translate(document, &mut page);
        Ok((report, page))
    }

    /// Labels page's fields in the "view as" culture of document's
    /// model, if any.
    fn translate(&self, document: &Document, page: &mut Page) {
        let culture = self.culture();
        if let Some(c) = culture.and_then(|c| document.model.as_ref()?.culture(&c)) {
            c.translate_page_labels(page);
        }
    }

    fn theme(&self) -> Arc<ThemeResolver> {
        self.entry.canvas.theme(self.entry.session(), self.report)
    }

    /// The query environment of `revision` with `report`'s report-level
    /// measures.
    fn env(&self, revision: &RevisionSnapshot, report: &Report) -> QueryEnv {
        QueryEnv::from_revision(revision).for_report(report, Some(&self.entry.canvas.report_models))
    }
}

impl CanvasStore {
    /// The model of `revision` with `report`'s report-level measures (the
    /// model renders of the report query, see [`Target::env`]).
    fn model(&self, revision: &RevisionSnapshot, report: &Report) -> Arc<Model> {
        QueryEnv::from_revision(revision)
            .for_report(report, Some(&self.report_models))
            .model
    }
}

impl Target {
    fn update<R>(&self, f: impl FnOnce(&mut PageEntry, &Report, &Page) -> R) -> Result<R, OpError> {
        let revision = self.entry.session().revision_snapshot();
        let (report, page) = locate(&revision.document, self.report, self.page)?;
        let model = self.env(&revision, &report).model;
        Ok(self
            .entry
            .canvas
            .update(self.key(), &page, &model, |e| f(e, &report, &page)))
    }

    /// Copies the selection of slicer `visual` of this page to the slicers
    /// synced with it, on any page ([`synced_slicers`]); `true` if this
    /// page's state changed.
    fn sync_slicer(&self, visual: &str) -> Result<bool, OpError> {
        let revision = self.entry.session().revision_snapshot();
        let report = resolve::report_in(&revision.document, self.report)?;
        let targets = synced_slicers(&report, self.page, visual);
        let Some(page) = report.pages.get(self.page).filter(|_| !targets.is_empty()) else {
            return Ok(false);
        };
        let store = &self.entry.canvas;
        let model = &store.model(&revision, &report);
        let selection = store.update(self.key(), page, model, |e| {
            e.state.slicer_selections.get(visual).cloned()
        });
        let mut changed = false;
        for (i, name) in targets {
            let Some(p) = report.pages.get(i) else {
                continue;
            };
            let c = store.update((self.report, i), p, model, |e| {
                let mut state = e.state.clone();
                match &selection {
                    Some(s) => state.select(name, s.clone()),
                    None => state.clear_slicer(&name),
                };
                e.set_state(state)
            });
            changed |= c && i == self.page;
        }
        Ok(changed)
    }
}

fn locate(document: &Document, report: usize, page: usize) -> Result<(Report, Page), OpError> {
    let r = resolve::report_in(document, report)?;
    let p = r
        .pages
        .get(page)
        .cloned()
        .ok_or_else(|| OpError::not_found("the page is gone"))?;
    Ok((r, p))
}

/// Renders the target page with its current state: the report, the page
/// and the data of one document revision.
async fn render(target: &Target) -> Result<CanvasPageOut, OpError> {
    let revision = target.entry.session().revision_snapshot();
    let (report, page) = target.locate(&revision.document)?;
    let page = Arc::new(page);
    let env = target.env(&revision, &report);
    let culture = target.culture();
    let job = target
        .entry
        .canvas
        .begin(target.key(), &page, &env, culture.as_deref());
    let theme = target.theme();
    let entry = Arc::clone(&target.entry);
    let at = revision.revision;
    tokio::task::spawn_blocking(move || {
        let (dto, last) = run_job(&entry, env, at, (&report, &page), &theme, &job)?;
        entry.canvas.finish(&job, last)?;
        Ok(dto)
    })
    .await?
}

/// Renders the page first if it was never rendered (clicks need the data
/// the caller saw).
async fn ensure_rendered(target: &Target) -> Result<(), OpError> {
    if !target.entry.canvas.has_render(target.key()) {
        render(target).await?;
    }
    Ok(())
}

fn run_job(
    entry: &DocEntry,
    env: QueryEnv,
    revision: u64,
    (report, page): (&Report, &Arc<Page>),
    theme: &ThemeResolver,
    job: &Job,
) -> Result<(CanvasPageOut, LastRender), OpError> {
    let started = Instant::now();
    let limits = QueryLimits {
        cancel: job.cancel.clone(),
        ..QueryLimits::default()
    };
    let data = match &job.cached {
        Some(d) => Arc::clone(d),
        None => Arc::new(query_page_data(
            &env,
            report,
            page,
            job.query.as_ref().unwrap_or(&job.state),
            &limits,
        )),
    };
    if job.cancel.is_cancelled() {
        return Err(superseded());
    }
    let opts = PageRenderOptions {
        frames: FrameOptions {
            viewport: job.viewport,
            ..FrameOptions::default()
        },
        limits,
        active_bookmark: job.active_bookmark.clone(),
    };
    let rendered =
        render_interactive_page(report, page, theme, &job.state, &opts, &job.view, &data);
    // Focus mode moves visuals and adds a data table: clicks and titles
    // read the page as shown.
    let shown = match job.state.page_with_visibility(page) {
        Cow::Borrowed(_) => Arc::clone(page),
        Cow::Owned(p) => Arc::new(p),
    };
    let mut dto = page_dto(entry, report, &shown, theme, job, &data, &rendered, started);
    dto.document_revision = revision;
    let last = LastRender {
        generation: job.generation,
        state_version: job.state_version,
        snapshot: env.snapshot,
        model: env.model,
        page: shown,
        culture: job.culture.clone(),
        query: job.query.clone(),
        data,
        interactions: rendered.interactions,
    };
    Ok((dto, last))
}

/// NaN / ±∞ → 0.
fn finite(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

fn rect_out(r: &Rect) -> RectOut {
    RectOut {
        x: finite(r.x),
        y: finite(r.y),
        width: finite(r.width),
        height: finite(r.height),
    }
}

fn hit_outs(regions: Vec<HitRegion>) -> Vec<HitRegionOut> {
    regions
        .into_iter()
        .take(MAX_HIT_REGIONS)
        .map(|r| HitRegionOut {
            id: r.id.encode(),
            rect: rect_out(&r.rect),
        })
        .collect()
}

fn ms(started: Instant) -> u32 {
    u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX)
}

#[allow(clippy::too_many_arguments)]
fn page_dto(
    entry: &DocEntry,
    report: &Report,
    page: &Page,
    theme: &ThemeResolver,
    job: &Job,
    data: &PageData,
    rendered: &InteractivePage,
    started: Instant,
) -> CanvasPageOut {
    let scene = &rendered.page.scene;
    let regions = scene.hit_regions();
    let visual_rects: HashMap<&str, Rect> = regions
        .iter()
        .filter(|r| r.id.kind == HitKind::Visual)
        .map(|r| (r.id.visual.as_str(), r.rect))
        .collect();
    let visuals = rendered
        .page
        .visuals
        .iter()
        .map(|v| CanvasVisualOut {
            name: v.name.clone(),
            visual_type: v.visual_type.clone(),
            title: page.visual(&v.name).map(visual_label),
            rect: visual_rects.get(v.name.as_str()).map(rect_out),
            hidden: v.hidden,
            error: v.error.clone(),
            tooltip: v.tooltip.clone(),
            warnings: v.warnings.clone(),
            truncated: v.truncated,
            has_action: v.action.is_some(),
            drill: page
                .visual(&v.name)
                .and_then(|visual| pbi_render::query::drill_info(visual, &job.state))
                .map(|d| DrillOut {
                    role: d.role,
                    levels: d.levels,
                    first: d.first,
                    last: d.last,
                    path: d.path,
                    can_drill_up: d.can_drill_up,
                    can_drill_down: d.can_drill_down,
                }),
            sort: page
                .visual(&v.name)
                .and_then(|visual| visual_sort(visual, &job.state)),
            header: page
                .visual(&v.name)
                .filter(|visual| !visual.is_group())
                .map(|visual| {
                    let h = pbi_render::layout::visual_header(theme, visual);
                    VisualHeaderOut {
                        show: h.show,
                        background: h.background.map(|c| c.to_hex()),
                        foreground: h.foreground.map(|c| c.to_hex()),
                    }
                }),
        })
        .collect();
    let apply_button = QueryReduction::of(report).slicer_apply_button;
    let interactions = rendered
        .interactions
        .iter()
        .map(|i| interaction_out(i, job, apply_button))
        .collect();
    let (selections, effective) = selections(report, page, theme, &job.state, data);
    let overlay = rendered.overlay.as_ref();
    CanvasPageOut {
        doc_id: entry.id().to_owned(),
        report: report.name.clone(),
        page: page.name.clone(),
        page_display_name: page.display_name.clone(),
        generation: job.generation,
        document_revision: 0,
        svg: to_svg(scene, &SvgOptions::default()),
        overlay_svg: overlay.map(|s| to_svg(s, &SvgOptions::default())),
        width: finite(scene.width),
        height: finite(scene.height),
        hit_regions: hit_outs(regions),
        overlay_hit_regions: overlay
            .map(|s| hit_outs(s.hit_regions()))
            .unwrap_or_default(),
        visuals,
        interactions,
        selections,
        effective_filters: FilterSpecOut::from(&effective),
        is_default: job.is_default,
        warnings: job.problems.clone(),
        duration_ms: ms(started),
        focus: job.state.focus.as_ref().map(|f| FocusOut {
            visual: f.visual.clone(),
            show_as_table: f.show_as_table,
        }),
        spotlight: job.state.spotlight.clone(),
    }
}

/// Visual types that show a single value (nothing to sort).
const UNSORTED_TYPES: &[&str] = &["card", "cardVisual", "kpi", "gauge"];

/// The sortable fields and current sort of `visual` (`None` for groups,
/// slicers, single-value visuals, data tables and visuals without fields).
fn visual_sort(visual: &Visual, state: &InteractionState) -> Option<VisualSortOut> {
    if visual.is_group()
        || is_slicer_type(&visual.visual_type)
        || UNSORTED_TYPES.contains(&visual.visual_type.as_str())
        || visual.name.ends_with(DATA_TABLE_SUFFIX)
    {
        return None;
    }
    let mut fields: Vec<SortFieldOut> = Vec::new();
    for p in &visual.projections {
        let Some(query_ref) = p.field.query_ref() else {
            continue;
        };
        if fields.iter().any(|f| f.query_ref == query_ref) {
            continue;
        }
        fields.push(SortFieldOut {
            query_ref,
            label: p.label().to_owned(),
            is_value: is_value_field(&p.field),
        });
    }
    if fields.is_empty() {
        return None;
    }
    let changed = state.sort.contains_key(&visual.name);
    let current = state
        .sort
        .get(&visual.name)
        .unwrap_or(&visual.sort)
        .iter()
        .map(|item| {
            let projection = visual.projections.iter().find(|p| p.field == item.field);
            SortKeyOut {
                query_ref: projection.map(|p| p.query_ref.clone()),
                label: projection.map_or_else(|| field_name(&item.field), |p| p.label().to_owned()),
                direction: item.direction.into(),
            }
        })
        .collect();
    Some(VisualSortOut {
        fields,
        current,
        changed,
    })
}

fn is_value_field(field: &FieldExpr) -> bool {
    field.is_measure() || matches!(field, FieldExpr::Aggregation { .. })
}

/// Cards whose tiles or rows can scroll.
fn is_scrolled_card(visual_type: &str) -> bool {
    matches!(visual_type, "cardVisual" | "multiRowCard")
}

fn interaction_out(i: &VisualInteraction, job: &Job, apply_button: bool) -> CanvasInteractionOut {
    let kind = if is_slicer_type(&i.visual_type) {
        "slicer"
    } else if matches!(i.visual_type.as_str(), "pivotTable" | "matrix") {
        "matrix"
    } else if is_scrolled_card(&i.visual_type) {
        "card"
    } else {
        "table"
    };
    let view = job.view.get(&i.name);
    let open = view.is_some_and(|v| v.slicer.dropdown_open);
    let slicer = i.slicer.as_ref();
    CanvasInteractionOut {
        visual: i.name.clone(),
        kind: kind.to_owned(),
        scroll: i.scroll.map(|s| ScrollOut {
            x: finite(s.x),
            y: finite(s.y),
            max_x: finite(s.max_x),
            max_y: finite(s.max_y),
            viewport: rect_out(&s.viewport),
        }),
        slicer_mode: slicer.map(|s| {
            match s.mode {
                SlicerMode::Dropdown => "dropdown",
                SlicerMode::List => "list",
                SlicerMode::Tile => "tile",
                SlicerMode::Range => "range",
                SlicerMode::Relative => "relative",
            }
            .to_owned()
        }),
        header: slicer.and_then(|s| s.header.as_ref()).map(rect_out),
        dropdown: slicer.and_then(|s| s.dropdown.as_ref()).map(rect_out),
        popup: slicer
            .and_then(|s| s.popup.as_ref())
            .filter(|_| open)
            .map(rect_out),
        search: slicer
            .filter(|s| s.mode != SlicerMode::Dropdown || open)
            .and_then(|s| s.search.as_ref())
            .map(rect_out),
        dropdown_open: open,
        search_text: view.map(|v| v.slicer.search.clone()).unwrap_or_default(),
        has_selection: job
            .state
            .shown_selection(&i.name)
            .is_some_and(|s| !s.is_all()),
        pending: job.state.pending_slicers.contains_key(&i.name),
        apply_button: apply_button && kind == "slicer",
        range: slicer.and_then(|s| s.range.as_ref()).map(|r| RangeOut {
            low_box: r.low_box.as_ref().map(rect_out),
            high_box: r.high_box.as_ref().map(rect_out),
            track: r.track.as_ref().map(rect_out),
            min: r.min.filter(|v| v.is_finite()),
            max: r.max.filter(|v| v.is_finite()),
            low: r.low.filter(|v| v.is_finite()),
            high: r.high.filter(|v| v.is_finite()),
            low_text: r.low_text.clone(),
            high_text: r.high_text.clone(),
            is_date: r.is_date,
            integer: r.integer,
            single: r.single,
            step: r.step.filter(|v| v.is_finite()),
        }),
        relative: slicer
            .and_then(|s| s.relative.as_ref())
            .map(|r| RelativeOut {
                anchor_box: rect_out(&r.anchor_box),
                duration_box: r.duration_box.as_ref().map(rect_out),
                period_box: rect_out(&r.period_box),
                anchor: r.anchor.into(),
                duration: r.duration,
                period: r.period.into(),
                include_today: r.include_today,
                time: r.time,
                active: r.active,
            }),
    }
}

// ---------------------------------------------------------------------------
// Operations (one per canvas command)
// ---------------------------------------------------------------------------

/// `canvas.render`: renders a page with its interaction state; `viewport`
/// fits the page into it (kept for later renders).
///
/// # Errors
/// `cancelled` when superseded, `notFound`.
pub async fn render_page(
    target: &Target,
    viewport: Option<(f64, f64)>,
) -> Result<CanvasPageOut, OpError> {
    let viewport = viewport.filter(|(w, h)| w.is_finite() && h.is_finite() && *w > 0.0 && *h > 0.0);
    if viewport.is_some() {
        target.update(|entry, _, _| entry.viewport = viewport)?;
    }
    render(target).await
}

/// Result of a state change: whether it changed and the page.
#[derive(Debug)]
pub struct Changed {
    pub changed: bool,
    pub page: Option<CanvasPageOut>,
    pub action: Option<CanvasAction>,
}

async fn finish_change(
    target: &Target,
    changed: bool,
    render_unchanged: bool,
    action: Option<CanvasAction>,
) -> Result<Changed, OpError> {
    let page = if changed || render_unchanged {
        Some(render(target).await?)
    } else {
        None
    };
    Ok(Changed {
        changed,
        page,
        action,
    })
}

/// `canvas.click`: applies a click on `hit` (`None`: the empty canvas).
///
/// # Errors
/// `invalidParams` for a malformed hit id, `notFound`.
pub async fn click(
    target: &Target,
    hit: Option<&str>,
    mods: Modifiers,
    render_unchanged: bool,
) -> Result<Changed, OpError> {
    let hit = hit.map(decode_hit).transpose()?;
    ensure_rendered(target).await?;
    let theme = target.theme();
    let active = target.entry.canvas.active_bookmark(target.report);
    let (mut changed, mut action, applied) = target.update(|entry, report, page| {
        let nav = Navigation::new(report, page, active.as_deref());
        let before = entry.state.slicer_selections.clone();
        let (changed, action) = apply_click(entry, report, page, &theme, &nav, hit.as_ref(), mods)?;
        let after = &entry.state.slicer_selections;
        let applied: Vec<String> = before
            .keys()
            .chain(after.keys())
            .filter(|s| before.get(*s) != after.get(*s))
            .cloned()
            .collect();
        Ok::<_, OpError>((changed, action, applied))
    })??;
    let mut synced = HashSet::new();
    for slicer in applied.iter().filter(|s| synced.insert(s.as_str())) {
        changed |= target.sync_slicer(slicer)?;
    }
    if let Some(CanvasAction::Bookmark { name, .. }) = &action {
        action = Some(match apply_bookmark(&target.entry, target.report, name) {
            Ok(applied) => {
                changed |= applied.selection_changed || applied.changed.contains(&target.page);
                applied.action
            }
            Err(e) if matches!(e.code, OpErrorCode::NotFound | OpErrorCode::InvalidParams) => {
                CanvasAction::NotAvailable {
                    message: format!(
                        "The bookmark '{}' is not in this report",
                        truncate(name, 80)
                    ),
                }
            }
            Err(e) => return Err(e),
        });
    }
    if let Some(CanvasAction::Drillthrough { page, .. }) = &action {
        let selection = target.update(|e, _, _| e.state.selected_points.clone())?;
        action = Some(match selection {
            None => CanvasAction::NotAvailable {
                message: "Select a data point to drill through".to_owned(),
            },
            Some(selection) => match drill_to(target, &selection, page, None) {
                Ok((a, _)) => a,
                Err(e) if matches!(e.code, OpErrorCode::NotFound | OpErrorCode::InvalidParams) => {
                    CanvasAction::NotAvailable {
                        message: format!("Drillthrough is not available: {}", e.message),
                    }
                }
                Err(e) => return Err(e),
            },
        });
    }
    finish_change(target, changed, render_unchanged, action).await
}

/// A bookmark applied to the canvas.
#[derive(Debug)]
pub struct AppliedBookmark {
    /// [`CanvasAction::Bookmark`].
    pub action: CanvasAction,
    /// Index of the page the bookmark shows.
    pub page: Option<usize>,
    /// Indexes of the pages whose interaction state changed.
    pub changed: Vec<usize>,
    /// It replaced another bookmark as the one applied last (bookmark
    /// navigators redraw their selection).
    pub selection_changed: bool,
}

/// Applies bookmark `name` (internal or display name) of report `report`
/// to the interaction state of the pages it captures
/// ([`pbi_render::query::apply_bookmark`]).
///
/// # Errors
/// `notFound` (no such report or bookmark), `invalidParams` (a group).
pub fn apply_bookmark(
    doc: &Arc<DocEntry>,
    report: usize,
    name: &str,
) -> Result<AppliedBookmark, OpError> {
    let revision = doc.session().revision_snapshot();
    let r = resolve::report_in(&revision.document, report)?;
    let bookmark = resolve::bookmark(&r, name)?;
    let store = &doc.canvas;
    let model = &store.model(&revision, &r);
    let index_of = |name: &str| r.pages.iter().position(|p| p.name == name);
    let current = |page: &Page| match index_of(&page.name) {
        Some(i) => store.update((report, i), page, model, |e| e.state.clone()),
        None => InteractionState::from_page(page).0,
    };
    let effect = pbi_render::query::apply_bookmark(&r, bookmark, &current);
    let mut changed = Vec::new();
    for (page_name, state) in effect.states {
        let Some((i, page)) = r
            .pages
            .iter()
            .enumerate()
            .find(|(_, p)| p.name == page_name)
        else {
            continue;
        };
        if store.update((report, i), page, model, |e| e.set_state(state)) {
            changed.push(i);
        }
    }
    let page = effect.page.as_deref().and_then(index_of);
    let shown = page.and_then(|i| r.pages.get(i));
    let selection_changed = store.set_active_bookmark(report, &bookmark.name);
    Ok(AppliedBookmark {
        action: CanvasAction::Bookmark {
            name: bookmark.name.clone(),
            display_name: bookmark.display_name.clone(),
            page: shown.map(|p| p.name.clone()),
            page_display_name: shown.map(|p| p.display_name.clone()),
            not_applied: effect.not_applied,
        },
        page,
        changed,
        selection_changed,
    })
}

/// `canvas.applyBookmark`: applies a bookmark and renders the page it
/// shows (else the page `current`).
///
/// # Errors
/// `notFound`, `invalidParams`.
pub async fn apply_bookmark_and_render(
    current: &Target,
    name: &str,
) -> Result<(AppliedBookmark, CanvasPageOut), OpError> {
    let applied = apply_bookmark(&current.entry, current.report, name)?;
    let target = Target {
        entry: Arc::clone(&current.entry),
        report: current.report,
        page: applied.page.unwrap_or(current.page),
    };
    let page = render(&target).await?;
    Ok((applied, page))
}

/// A drillthrough page a data point can go to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DrillthroughTargetOut {
    /// Internal page name.
    pub page: String,
    pub display_name: String,
    /// The page's drillthrough fields (`Table[Column]`).
    pub fields: Vec<String>,
    /// "Keep all filters": the source's filter context goes along.
    pub keep_all_filters: bool,
    /// The report of the page, when it is another report (cross-report
    /// drillthrough).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<String>,
}

impl From<DrillthroughPage> for DrillthroughTargetOut {
    fn from(p: DrillthroughPage) -> Self {
        Self {
            report: None,
            fields: p
                .fields
                .iter()
                .map(|f| f.field.query_ref().unwrap_or_else(|| f.filter.clone()))
                .collect(),
            page: p.name,
            display_name: p.display_name,
            keep_all_filters: p.keep_all_filters,
        }
    }
}

/// `canvas.drillthroughTargets`: the drillthrough pages data point `hit`
/// can drill through to (empty for other hits and points without fields):
/// those of its report, then the cross-report drillthrough pages of the
/// document's other reports that allow it.
///
/// # Errors
/// `invalidParams` for a malformed hit id, `notFound`.
pub async fn drillthrough_targets(
    target: &Target,
    hit: &str,
) -> Result<Vec<DrillthroughTargetOut>, OpError> {
    let hit = decode_hit(hit)?;
    let HitKind::DataPoint { series, index } = hit.kind else {
        return Ok(Vec::new());
    };
    ensure_rendered(target).await?;
    let page_index = target.page;
    let document = target.entry.session().document();
    target.update(|entry, report, page| {
        let visual = resolve::visual(page, &hit.visual)?;
        let Some(Some(point)) = data_point(entry, visual, series, index)? else {
            return Ok(Vec::new());
        };
        let mut out: Vec<DrillthroughTargetOut> =
            pbi_render::query::drillthrough_targets(report, page_index, &point)
                .into_iter()
                .map(DrillthroughTargetOut::from)
                .collect();
        for (_, other) in document
            .reports
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != target.report)
        {
            out.extend(cross_report_targets(other, &point).into_iter().map(|p| {
                DrillthroughTargetOut {
                    report: Some(other.name.clone()),
                    ..DrillthroughTargetOut::from(p)
                }
            }));
        }
        Ok(out)
    })?
}

/// Drills through from the points `selection` of page `src` to page
/// `page_ref` of report `report_ref` (default: the source's report; another
/// report only for its cross-report drillthrough pages): sets the target
/// page's state and returns [`CanvasAction::Drillthrough`] and the target's
/// key. Call it outside page entry updates (it updates two pages).
fn drill_to(
    src: &Target,
    selection: &PointSelection,
    page_ref: &str,
    report_ref: Option<&str>,
) -> Result<(CanvasAction, PageKey), OpError> {
    let session = src.entry.session();
    let revision = session.revision_snapshot();
    let report = resolve::report_in(&revision.document, src.report)?;
    let target_index = match report_ref {
        Some(name) => resolve::report_index(session, Some(name))?,
        None => src.report,
    };
    let cross = target_index != src.report;
    let target_report = if cross {
        resolve::report_in(&revision.document, target_index)?
    } else {
        report.clone()
    };
    let index = resolve::page_index(&target_report, Some(page_ref))?;
    let page = drillthrough_page(&target_report, index)
        .filter(|p| {
            if cross {
                p.cross_report
            } else {
                index != src.page
            }
        })
        .ok_or_else(|| {
            OpError::invalid_params(if cross {
                format!(
                    "'{}' is not a cross-report drillthrough page of {}",
                    truncate(page_ref, 80),
                    target_report.name
                )
            } else {
                format!(
                    "'{}' is not a drillthrough page of another page",
                    truncate(page_ref, 80)
                )
            })
        })?;
    if cross && !allows_cross_report_drillthrough(&target_report) {
        return Err(OpError::invalid_params(format!(
            "the report {} does not allow cross-report drillthrough",
            target_report.name
        )));
    }
    let (Some(source_page), Some(target_page)) =
        (report.pages.get(src.page), target_report.pages.get(index))
    else {
        return Err(OpError::not_found("the page is gone"));
    };
    let store = &src.entry.canvas;
    let model = &revision.model;
    let key = (target_index, index);
    let source_state = store.update(src.key(), source_page, model, |e| e.state.clone());
    let target_state = store.update(key, target_page, model, |e| e.state.clone());
    let (state, not_applied) = drill_through(
        &report,
        src.page,
        &source_state,
        &target_report,
        &page,
        selection,
        &target_state,
    )
    .map_err(OpError::invalid_params)?;
    store.update(key, target_page, model, |e| e.set_state(state));
    Ok((
        CanvasAction::Drillthrough {
            page: page.name,
            display_name: page.display_name,
            report: cross.then(|| target_report.name.clone()),
            not_applied,
        },
        key,
    ))
}

/// `canvas.drillthrough`: drills through from data point `hit` of page
/// `src` (`None`: the page's selected points) to drillthrough page
/// `target_page` (of report `target_report`, default the source's), and
/// renders that page.
///
/// # Errors
/// `invalidParams` (malformed hit, no selection, not a drillthrough page,
/// a point without a value for a drillthrough field), `notFound`.
pub async fn drillthrough(
    src: &Target,
    hit: Option<&str>,
    target_page: &str,
    target_report: Option<&str>,
) -> Result<(CanvasAction, CanvasPageOut), OpError> {
    let hit = hit.map(decode_hit).transpose()?;
    ensure_rendered(src).await?;
    let selection =
        src.update(|entry, _, page| match &hit {
            Some(h) => drill_points(entry, page, h),
            None => entry.state.selected_points.clone().ok_or_else(|| {
                OpError::invalid_params("select a data point to drill through from")
            }),
        })??;
    let (action, (report, page)) = drill_to(src, &selection, target_page, target_report)?;
    let target = Target {
        entry: Arc::clone(&src.entry),
        report,
        page,
    };
    let page = render(&target).await?;
    Ok((action, page))
}

/// `canvas.scroll`: scrolls a table, matrix, slicer or card by a delta in
/// page units.
///
/// # Errors
/// `notFound`.
pub async fn scroll(
    target: &Target,
    visual: &str,
    dx: f64,
    dy: f64,
    render_unchanged: bool,
) -> Result<Changed, OpError> {
    {
        let (_, page) = target.report_and_page()?;
        resolve::visual(&page, visual)?;
    }
    ensure_rendered(target).await?;
    let changed = target.update(|entry, _, _| apply_scroll(entry, visual, dx, dy))??;
    finish_change(target, changed, render_unchanged, None).await
}

/// `canvas.toggleMatrixRow`: expands or collapses the matrix row of a cell
/// hit, or the row of a slicer over several fields.
///
/// # Errors
/// `invalidParams` when the hit is neither.
pub async fn toggle_matrix_row(target: &Target, hit: &str) -> Result<CanvasPageOut, OpError> {
    let hit = decode_hit(hit)?;
    ensure_rendered(target).await?;
    target.update(|entry, _, _| apply_row_toggle(entry, &hit))??;
    render(target).await
}

/// `canvas.drill`: drills `visual` (or the visual of `hit`) up, down on
/// data point `hit`, to the next level or expands it one level. Drilling
/// clears the visual's own cross-filter selection.
///
/// # Errors
/// `invalidParams` when the visual has no levels to drill on, the action
/// is not possible or drill down has no data point hit; `notFound`.
pub async fn drill(
    target: &Target,
    visual: Option<&str>,
    action: DrillAction,
    hit: Option<&str>,
) -> Result<CanvasPageOut, OpError> {
    let hit = hit.map(decode_hit).transpose()?;
    let name = match (visual, &hit) {
        (Some(v), _) => v.to_owned(),
        (None, Some(h)) => h.visual.clone(),
        (None, None) => return Err(OpError::invalid_params("give `visual` or `hitId`")),
    };
    if action == DrillAction::Down {
        ensure_rendered(target).await?;
    }
    target.update(|entry, _, page| {
        let v = resolve::visual(page, &name)?;
        let point = match (action, &hit) {
            (DrillAction::Down, Some(h)) => {
                let HitKind::DataPoint { series, index } = h.kind else {
                    return Err(OpError::invalid_params(
                        "drill down starts from a data point hit",
                    ));
                };
                if h.visual != v.name {
                    return Err(OpError::invalid_params("the hit is not on this visual"));
                }
                Some(
                    data_point(entry, v, series, index)?
                        .flatten()
                        .ok_or_else(|| {
                            OpError::invalid_params("this data point has no value to drill on")
                        })?,
                )
            }
            (DrillAction::Down, None) => {
                return Err(OpError::invalid_params(
                    "drill down needs a data point `hitId`",
                ));
            }
            _ => None,
        };
        let mut state = entry.state.clone();
        pbi_render::query::drill(&mut state, v, action, point.as_deref())
            .map_err(OpError::invalid_params)?;
        if state
            .selected_points
            .as_ref()
            .is_some_and(|p| p.source == v.name)
        {
            state.selected_points = None;
        }
        if action == DrillAction::Expand
            && let Some(shown) = pbi_render::query::drill_state(v, &state)
        {
            // Rows are toggled against the shown levels: one that was opened
            // by hand would close when its level opens.
            let open = shown.last.saturating_sub(shown.first);
            let toggled = &mut entry.view.visual_mut(&v.name).matrix.toggled;
            toggled.retain(|path| path.len() > open);
        }
        entry.set_state(state);
        Ok::<(), OpError>(())
    })??;
    render(target).await
}

/// `canvas.clearSelections`: `visual` = a slicer clears its selection (or
/// the cross-filter source its points); `None` clears the cross-filter and
/// closes the dropdowns.
///
/// # Errors
/// `notFound` for an unknown visual.
pub async fn clear_selections(
    target: &Target,
    visual: Option<&str>,
) -> Result<CanvasPageOut, OpError> {
    let theme = target.theme();
    let applied = target.update(|entry, report, page| {
        let mut state = entry.state.clone();
        let mut applied = false;
        match visual {
            Some(v) => {
                let found = resolve::visual(page, v)?;
                if is_slicer_type(&found.visual_type) {
                    let deferred = SlicerApply::of(report, page, &state, &theme).deferred();
                    applied = choose(&mut state, deferred, v, None);
                } else {
                    state.clear_slicer(v);
                }
                if state
                    .selected_points
                    .as_ref()
                    .is_some_and(|p| p.source == v)
                {
                    state.selected_points = None;
                }
            }
            None => {
                state.selected_points = None;
                entry.view.close_dropdowns();
            }
        }
        entry.set_state(state);
        Ok::<bool, OpError>(applied)
    })??;
    if let Some(v) = visual.filter(|_| applied) {
        target.sync_slicer(v)?;
    }
    render(target).await
}

/// `canvas.applySlicers`: applies the pending selection of slicer
/// `visual`, or of every slicer of the page (`None`; the "Apply all
/// slicers" button).
///
/// # Errors
/// `notFound`, `invalidParams` for a visual that is not a slicer.
pub async fn apply_slicers(
    target: &Target,
    visual: Option<&str>,
) -> Result<CanvasPageOut, OpError> {
    let applied = target.update(|entry, _, page| {
        let name = match visual {
            Some(v) => Some(resolve::slicer(page, Some(v), None)?.name.clone()),
            None => None,
        };
        let mut state = entry.state.clone();
        let applied = state.apply_pending(name.as_deref());
        entry.set_state(state);
        Ok::<_, OpError>(applied)
    })??;
    for name in &applied {
        target.sync_slicer(name)?;
    }
    render(target).await
}

/// `canvas.setSlicer`: replaces a slicer's selection (empty `values` and no
/// `invert` selects all).
///
/// # Errors
/// `invalidParams`, `notFound`.
pub async fn set_slicer(
    target: &Target,
    visual: Option<&str>,
    field: Option<&str>,
    values: Vec<serde_json::Value>,
    invert: bool,
) -> Result<CanvasPageOut, OpError> {
    let theme = target.theme();
    let (name, applied) = target.update(|entry, report, page| {
        let slicer = resolve::slicer(page, visual, field)?;
        let mut state = entry.state.clone();
        let selection = if values.is_empty() && !invert {
            None
        } else {
            Some(selection_of(values, invert)?)
        };
        let deferred = SlicerApply::of(report, page, &state, &theme).deferred();
        let applied = choose(&mut state, deferred, &slicer.name, selection);
        entry.set_state(state);
        Ok::<_, OpError>((slicer.name.clone(), applied))
    })??;
    if applied {
        target.sync_slicer(&name)?;
    }
    render(target).await
}

/// `canvas.setRange`: filters a numeric or date slicer to `[low, high]`
/// (either open; both `None` clears it). Dates select whole days:
/// `>= low` and `< high + 1 day`.
///
/// # Errors
/// `invalidParams` for a slicer over several fields, unreadable bounds or
/// `low > high`.
pub async fn set_range(
    target: &Target,
    visual: Option<&str>,
    field: Option<&str>,
    low: Option<RangeBound>,
    high: Option<RangeBound>,
) -> Result<CanvasPageOut, OpError> {
    let model = target.entry.session().revision_snapshot().model;
    let theme = target.theme();
    let (name, applied) = target.update(|entry, report, page| {
        let slicer = resolve::slicer(page, visual, field)?;
        let field = single_field(slicer)?;
        let data_type = field_type(&model, &field);
        let condition = if slicer::is_single_value(&theme, slicer) {
            single_value_condition(&field, data_type.as_ref(), low.or(high))?
        } else {
            range_condition(&field, data_type.as_ref(), low, high)?
        };
        let mut state = entry.state.clone();
        let selection = condition.map(|condition| SlicerSelection {
            values: Vec::new(),
            inverted: false,
            condition: Some(condition),
        });
        let deferred = SlicerApply::of(report, page, &state, &theme).deferred();
        let applied = choose(&mut state, deferred, &slicer.name, selection);
        entry.set_state(state);
        Ok::<_, OpError>((slicer.name.clone(), applied))
    })??;
    if applied {
        target.sync_slicer(&name)?;
    }
    render(target).await
}

/// `canvas.setRelativeDate`: filters a date slicer to a relative period
/// ("Last 3 months"); `None` clears it.
///
/// # Errors
/// `invalidParams` for a slicer over several fields, a field that is not a
/// date or a duration of 0.
pub async fn set_relative_date(
    target: &Target,
    visual: Option<&str>,
    field: Option<&str>,
    spec: Option<RelativeDateSpec>,
) -> Result<CanvasPageOut, OpError> {
    if let Some(s) = &spec
        && s.anchor != RelativeAnchor::This
        && !(1..=MAX_RELATIVE_DURATION).contains(&s.duration)
    {
        return Err(OpError::invalid_params(format!(
            "duration must be 1 to {MAX_RELATIVE_DURATION}"
        )));
    }
    let model = target.entry.session().revision_snapshot().model;
    let theme = target.theme();
    let (name, applied) = target.update(|entry, report, page| {
        let slicer = resolve::slicer(page, visual, field)?;
        let field = single_field(slicer)?;
        if spec.is_some() && field_type(&model, &field).is_some_and(|t| t != DataType::DateTime) {
            return Err(OpError::invalid_params(format!(
                "slicer '{}' does not filter a date field",
                slicer.name
            )));
        }
        let mut state = entry.state.clone();
        // A period that counts from the last date in the data still does.
        let current = state
            .shown_selection(&slicer.name)
            .and_then(|s| s.condition.as_ref());
        let selection = spec.map(|spec| {
            let condition = spec.normalized().condition(&field);
            SlicerSelection {
                values: Vec::new(),
                inverted: false,
                condition: Some(match current {
                    Some(old) => relative::counted_like(&condition, old),
                    None => condition,
                }),
            }
        });
        let deferred = SlicerApply::of(report, page, &state, &theme).deferred();
        let applied = choose(&mut state, deferred, &slicer.name, selection);
        entry.set_state(state);
        Ok::<_, OpError>((slicer.name.clone(), applied))
    })??;
    if applied {
        target.sync_slicer(&name)?;
    }
    render(target).await
}

/// Largest number of periods of a relative date setting.
const MAX_RELATIVE_DURATION: u32 = 100_000;

/// `canvas.focus`: shows `visual` in focus mode (filling the page, with its
/// data as a table below it when `show_as_table`); `None` goes back to the
/// report.
///
/// # Errors
/// `notFound`, `invalidParams` for a group.
pub async fn focus(
    target: &Target,
    visual: Option<&str>,
    show_as_table: bool,
) -> Result<CanvasPageOut, OpError> {
    target.update(|entry, _, page| {
        let focus = match visual {
            Some(name) => {
                let v = viewable_visual(page, name)?;
                Some(FocusState {
                    visual: v.name.clone(),
                    show_as_table,
                })
            }
            None => None,
        };
        let mut state = entry.state.clone();
        state.focus = focus;
        entry.set_state(state);
        Ok::<(), OpError>(())
    })??;
    render(target).await
}

/// `canvas.setSpotlight`: spotlights `visual` (the other visuals fade);
/// `None` ends the spotlight.
///
/// # Errors
/// `notFound`, `invalidParams` for a group.
pub async fn set_spotlight(
    target: &Target,
    visual: Option<&str>,
) -> Result<CanvasPageOut, OpError> {
    target.update(|entry, _, page| {
        let spotlight = match visual {
            Some(name) => Some(viewable_visual(page, name)?.name.clone()),
            None => None,
        };
        let mut state = entry.state.clone();
        state.spotlight = spotlight;
        entry.set_state(state);
        Ok::<(), OpError>(())
    })??;
    render(target).await
}

/// A visual focus mode or the spotlight can show: not a group (a data
/// table's name resolves to its visual).
fn viewable_visual<'a>(page: &'a Page, name: &str) -> Result<&'a Visual, OpError> {
    let v = resolve::visual(page, source_name(name))?;
    if v.is_group() {
        return Err(OpError::invalid_params(format!(
            "{} is a group; pick one of its visuals",
            v.name
        )));
    }
    Ok(v)
}

/// `canvas.sortVisual`: sorts `visual` by `field` (`queryRef`, display
/// name or `Table[Column]`; default direction: descending for values,
/// ascending for categories). Without `field`, `direction` changes the
/// direction of the current sort; without either the saved sort returns.
///
/// # Errors
/// `notFound` for an unknown visual or field, `invalidParams` for a visual
/// that does not sort or a direction without a current sort.
pub async fn sort_visual(
    target: &Target,
    visual: &str,
    field: Option<&str>,
    direction: Option<SortOrder>,
) -> Result<CanvasPageOut, OpError> {
    target.update(|entry, _, page| {
        let v = resolve::visual(page, source_name(visual))?;
        let Some(info) = visual_sort(v, &entry.state) else {
            return Err(OpError::invalid_params(format!(
                "{} ({}) cannot be sorted",
                v.name, v.visual_type
            )));
        };
        let sort =
            match (field, direction) {
                (Some(field), direction) => {
                    let wanted = field.trim();
                    let projection =
                        v.projections
                            .iter()
                            .filter(|p| p.field.query_ref().is_some())
                            .find(|p| {
                                p.query_ref.eq_ignore_ascii_case(wanted)
                                    || p.label().eq_ignore_ascii_case(wanted)
                                    || p.field.entity().zip(p.field.property()).is_some_and(
                                        |(t, c)| format!("{t}[{c}]").eq_ignore_ascii_case(wanted),
                                    )
                            })
                            .ok_or_else(|| {
                                OpError::not_found(format!("{} has no field '{wanted}'", v.name))
                                    .with_data(serde_json::json!({ "fields": info.fields }))
                            })?;
                    let direction = direction.map_or_else(
                        || {
                            if is_value_field(&projection.field) {
                                SortDirection::Descending
                            } else {
                                SortDirection::Ascending
                            }
                        },
                        SortDirection::from,
                    );
                    Some(vec![SortItem {
                        field: projection.field.clone(),
                        direction,
                    }])
                }
                (None, Some(direction)) => {
                    let current = entry.state.sort.get(&v.name).unwrap_or(&v.sort);
                    if current.is_empty() {
                        return Err(OpError::invalid_params(format!(
                            "{} has no sort to change; pass a field",
                            v.name
                        )));
                    }
                    Some(
                        current
                            .iter()
                            .map(|item| SortItem {
                                field: item.field.clone(),
                                direction: direction.into(),
                            })
                            .collect(),
                    )
                }
                (None, None) => None,
            };
        let mut state = entry.state.clone();
        state.set_sort(page, &v.name, sort);
        entry.set_state(state);
        Ok(())
    })??;
    render(target).await
}

/// `export.visualData`: the data of `visual` with its page's filters,
/// slicers and selections, summarized (as the visual shows it) or its
/// underlying rows.
///
/// # Errors
/// `notFound`, `query` when the data cannot be evaluated.
pub async fn visual_data(
    target: &Target,
    visual: &str,
    underlying: bool,
    cancel: CancellationToken,
) -> Result<VisualTable, OpError> {
    let revision = target.entry.session().revision_snapshot();
    let (report, page) = target.locate(&revision.document)?;
    let name = resolve::visual(&page, source_name(visual))?.name.clone();
    let state = target.update(|entry, _, _| entry.state.clone())?;
    let env = target.env(&revision, &report);
    tokio::task::spawn_blocking(move || {
        let Some(v) = page.visual(&name) else {
            return Err(OpError::not_found(format!("no visual '{name}'")));
        };
        let limits = QueryLimits {
            cancel,
            ..QueryLimits::default()
        };
        let result = if underlying {
            env.underlying_data(&report, &page, v, &state, &limits)
        } else {
            env.summarized_data(&report, &page, v, &state, &limits)
        };
        result.map_err(|e| {
            if e.info().cancelled {
                OpError::cancelled()
            } else {
                OpError::query(e.to_string())
            }
        })
    })
    .await?
}

/// `canvas.contextMenu`: what the context menu of hit `hit` can copy, from
/// the last render's data.
///
/// # Errors
/// `invalidParams` for a malformed hit id or a page never rendered,
/// `notFound`.
pub fn context_menu(target: &Target, hit: &str) -> Result<ContextMenuOut, OpError> {
    let hit = decode_hit(hit)?;
    target.update(|entry, _, page| {
        let last = entry.last()?;
        let visual = match page.visual(&hit.visual) {
            Some(v) => v,
            None => last.page.visual(&hit.visual).ok_or_else(|| {
                OpError::not_found(format!("no visual '{}' on the page", hit.visual))
            })?,
        };
        let mut out = ContextMenuOut {
            visual: source_name(&visual.name).to_owned(),
            copy_value: None,
            copy_selection: None,
        };
        let (HitKind::DataPoint { series, index }, Some(dv)) =
            (&hit.kind, last.dataview(&hit.visual))
        else {
            return Ok(out);
        };
        let interaction = last.interaction(&hit.visual);
        let lines = tooltip_lines(visual, dv, interaction, *series, *index);
        // The value's name in the header of a row of values.
        let value_name = interaction
            .and_then(|i| i.matrix_rows.get(*index))
            .and_then(|row| match row.cells.shows {
                RowValues::One(value) if *series + 1 == row.cells.header_cols => Some(value),
                _ => None,
            })
            .and_then(|value| dv.matrix.as_ref()?.values.get(value))
            .and_then(|&meta| dv.meta(meta))
            .map(|meta| meta.display_name.clone());
        if lines.is_empty() {
            out.copy_value = value_name;
            return Ok(out);
        }
        out.copy_value = value_name.or_else(|| match visual.visual_type.as_str() {
            "tableEx" | "table" => lines.get(*series).map(|l| l.value.clone()),
            "pivotTable" | "matrix" => {
                let row = interaction.and_then(|i| i.matrix_rows.get(*index));
                let path = row.map_or(0, |r| r.path.len());
                if row.is_some_and(|r| r.cell(*series).is_some()) && lines.len() > path {
                    lines.last().map(|l| l.value.clone())
                } else {
                    // The compact layout has every level in one column.
                    let headers = row.map_or(0, |r| r.cells.header_cols);
                    let level = if headers == 1 {
                        path.checked_sub(1)
                    } else {
                        Some(*series)
                    };
                    level
                        .filter(|&level| *series < headers && level < path)
                        .and_then(|level| lines.get(level))
                        .map(|l| l.value.clone())
                }
            }
            t if charts::handles(t) => ChartData::from_dataview(dv)
                .series
                .get(*series)
                .map(|s| s.formatted(*index).to_owned()),
            _ => None,
        });
        let clean = |s: &str| s.replace(['\t', '\r', '\n'], " ");
        let header: Vec<String> = lines.iter().map(|l| clean(&l.label)).collect();
        let values: Vec<String> = lines.iter().map(|l| clean(&l.value)).collect();
        out.copy_selection = Some(format!("{}\n{}", header.join("\t"), values.join("\t")));
        Ok(out)
    })?
}

fn single_field(slicer: &Visual) -> Result<FieldExpr, OpError> {
    match slicer_fields(slicer).as_slice() {
        [field] => Ok(field.clone()),
        _ => Err(OpError::invalid_params(format!(
            "slicer '{}' does not filter exactly one field",
            slicer.name
        ))),
    }
}

fn field_type(model: &Model, field: &FieldExpr) -> Option<DataType> {
    let (table, column) = match field {
        FieldExpr::HierarchyLevel {
            entity,
            hierarchy,
            level,
            variation: Some(v),
        } => {
            let (t, l) = model.variation_level(entity, &v.property, &v.name, hierarchy, level)?;
            return t.column(&l.column).map(|c| c.data_type.clone());
        }
        FieldExpr::HierarchyLevel {
            entity,
            hierarchy,
            level,
            variation: None,
        } => {
            let column = model
                .table(entity)?
                .hierarchy(hierarchy)?
                .level(level)?
                .column
                .clone();
            (entity.as_str(), column)
        }
        other => (other.entity()?, other.property()?.to_owned()),
    };
    model.column(table, &column).map(|c| c.data_type.clone())
}

/// The calendar day of a date bound: an ISO date or date-time, or an
/// OADate day number.
fn bound_date(b: &RangeBound) -> Option<chrono::NaiveDate> {
    let epoch = chrono::NaiveDate::from_ymd_opt(1899, 12, 30)?;
    match b {
        RangeBound::Number(n) if n.is_finite() && n.abs() < 3_000_000.0 => {
            epoch.checked_add_signed(chrono::TimeDelta::try_days(n.floor() as i64)?)
        }
        RangeBound::Number(_) => None,
        RangeBound::Text(t) => {
            let t = t.trim();
            let day = t.get(..10).unwrap_or(t);
            chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()
        }
    }
}

fn bound_number(b: &RangeBound) -> Option<f64> {
    match b {
        RangeBound::Number(n) => Some(*n),
        RangeBound::Text(t) => t.trim().parse().ok(),
    }
    .filter(|n: &f64| n.is_finite())
}

/// The condition of a single value slider: the field equals `value`
/// (`None` clears the selection).
pub(crate) fn single_value_condition(
    field: &FieldExpr,
    data_type: Option<&DataType>,
    value: Option<RangeBound>,
) -> Result<Option<Condition>, OpError> {
    let Some(value) = value else {
        return Ok(None);
    };
    if data_type == Some(&DataType::DateTime) {
        return Err(OpError::invalid_params(
            "a single value slider filters numbers, not dates",
        ));
    }
    let v = bound_number(&value)
        .ok_or_else(|| OpError::invalid_params(format!("'{value:?}' is not a number")))?;
    let right = if data_type == Some(&DataType::Int64) && v.fract() == 0.0 && v.abs() < 9.0e15 {
        Literal::integer(v as i64)
    } else {
        Literal::double(v)
    };
    Ok(Some(Condition::Comparison {
        kind: ComparisonKind::Equal,
        left: field.clone(),
        right: FieldExpr::Literal(right),
    }))
}

/// The condition of a range selection (see [`set_range`]).
fn range_condition(
    field: &FieldExpr,
    data_type: Option<&DataType>,
    low: Option<RangeBound>,
    high: Option<RangeBound>,
) -> Result<Option<Condition>, OpError> {
    let cmp = |kind, right: Literal| Condition::Comparison {
        kind,
        left: field.clone(),
        right: FieldExpr::Literal(right),
    };
    let mut parts = Vec::new();
    if data_type == Some(&DataType::DateTime) {
        let date = |b: &RangeBound| {
            bound_date(b).ok_or_else(|| {
                OpError::invalid_params(format!("'{b:?}' is not a date (use YYYY-MM-DD)"))
            })
        };
        let lo = low.as_ref().map(date).transpose()?;
        let hi = high.as_ref().map(date).transpose()?;
        if let (Some(l), Some(h)) = (lo, hi)
            && l > h
        {
            return Err(OpError::invalid_params("low is after high"));
        }
        let literal = |d: chrono::NaiveDate| Literal::datetime(&format!("{d}T00:00:00"));
        if let Some(l) = lo {
            parts.push(cmp(ComparisonKind::GreaterThanOrEqual, literal(l)));
        }
        if let Some(h) = hi {
            let next = h
                .succ_opt()
                .ok_or_else(|| OpError::invalid_params("high is out of range"))?;
            parts.push(cmp(ComparisonKind::LessThan, literal(next)));
        }
    } else {
        let number = |b: &RangeBound| {
            bound_number(b)
                .ok_or_else(|| OpError::invalid_params(format!("'{b:?}' is not a number")))
        };
        let lo = low.as_ref().map(number).transpose()?;
        let hi = high.as_ref().map(number).transpose()?;
        if let (Some(l), Some(h)) = (lo, hi)
            && l > h
        {
            return Err(OpError::invalid_params("low is greater than high"));
        }
        let integer = data_type == Some(&DataType::Int64);
        let literal = |v: f64| {
            if integer && v.fract() == 0.0 && v.abs() < 9.0e15 {
                Literal::integer(v as i64)
            } else {
                Literal::double(v)
            }
        };
        if let Some(l) = lo {
            parts.push(cmp(ComparisonKind::GreaterThanOrEqual, literal(l)));
        }
        if let Some(h) = hi {
            parts.push(cmp(ComparisonKind::LessThanOrEqual, literal(h)));
        }
    }
    Ok(Condition::and_all(parts))
}

/// Filters pane text of a range or relative slicer condition: `is in the
/// last 3 months`, `is between 2025-01-01 and 2025-03-31`, `is at least 10`.
fn condition_summary(c: &Condition) -> Option<String> {
    if let Some((spec, moved)) = RelativeDateSpec::from_moved_condition(&relative::from_now(c))
        .filter(|_| relative::is_relative(c))
    {
        let d = spec.describe();
        let mut text = if spec.anchor == RelativeAnchor::This {
            format!("is in {d}")
        } else {
            format!("is in the {d}")
        };
        if let Some((n, unit)) = moved {
            let direction = if n < 0 { "back" } else { "ahead" };
            let unit = format!("{unit:?}").to_ascii_lowercase();
            let s = if n.unsigned_abs() == 1 { "" } else { "s" };
            text.push_str(&format!(
                ", moved {} {unit}{s} {direction}",
                n.unsigned_abs()
            ));
        }
        if let Some((_, last)) = relative::data_anchor(c) {
            let which = if last { "last" } else { "first" };
            text.push_str(&format!(", counted from the {which} date in the data"));
        }
        return Some(text);
    }
    let text = |f: &FieldExpr, exclusive_end: bool| -> Option<String> {
        let FieldExpr::Literal(l) = f else {
            return None;
        };
        Some(match l.value().ok()? {
            LiteralValue::DateTime(iso) => {
                let day = chrono::NaiveDate::parse_from_str(iso.get(..10)?, "%Y-%m-%d").ok()?;
                let midnight = iso.get(10..).is_none_or(|t| {
                    t.trim_start_matches('T')
                        .trim_start_matches(['0', ':', '.'])
                        .is_empty()
                });
                if exclusive_end && midnight {
                    day.pred_opt()?.to_string()
                } else {
                    day.to_string()
                }
            }
            LiteralValue::Integer(n) => n.to_string(),
            LiteralValue::Double(v) | LiteralValue::Decimal(v) => v.to_string(),
            LiteralValue::Text(t) => t,
            _ => return None,
        })
    };
    let mut lo = None;
    let mut hi = None;
    let mut stack = vec![c];
    while let Some(c) = stack.pop() {
        match c {
            Condition::And(a, b) => {
                stack.push(b);
                stack.push(a);
            }
            Condition::Between { lower, upper, .. } => {
                lo = Some(text(lower, false)?);
                hi = Some(text(upper, false)?);
            }
            Condition::Comparison { kind, right, .. } => match kind {
                ComparisonKind::GreaterThanOrEqual | ComparisonKind::GreaterThan => {
                    lo = Some(text(right, false)?);
                }
                ComparisonKind::LessThan => hi = Some(text(right, true)?),
                ComparisonKind::LessThanOrEqual => hi = Some(text(right, false)?),
                ComparisonKind::Equal => return Some(format!("is {}", text(right, false)?)),
            },
            _ => return None,
        }
    }
    match (lo, hi) {
        (Some(l), Some(h)) => Some(format!("is between {l} and {h}")),
        (Some(l), None) => Some(format!("is at least {l}")),
        (None, Some(h)) => Some(format!("is at most {h}")),
        (None, None) => None,
    }
}

/// A slicer selection of JSON values (`null` = BLANK).
///
/// # Errors
/// `invalidParams` for values that are not scalars.
pub fn selection_of(
    values: Vec<serde_json::Value>,
    invert: bool,
) -> Result<SlicerSelection, OpError> {
    serde_json::from_value(serde_json::json!({ "values": values, "inverted": invert }))
        .map_err(|e| OpError::invalid_params(format!("slicer values: {e}")))
}

/// `canvas.setSlicerSearch`: filters a slicer's list by a search text.
///
/// # Errors
/// `invalidParams` when the visual is not a slicer.
pub async fn set_slicer_search(
    target: &Target,
    visual: &str,
    text: &str,
) -> Result<CanvasPageOut, OpError> {
    target.update(|entry, _, page| {
        resolve::slicer(page, Some(visual), None)?;
        let slicer = &mut entry.view.visual_mut(visual).slicer;
        slicer.search = text.chars().take(MAX_SEARCH_CHARS).collect();
        slicer.scroll = 0.0;
        Ok::<(), OpError>(())
    })??;
    render(target).await
}

/// `canvas.closePopups`: closes the open slicer dropdowns.
///
/// # Errors
/// `notFound`.
pub async fn close_popups(target: &Target, render_unchanged: bool) -> Result<Changed, OpError> {
    let changed = target.update(|entry, _, _| entry.view.close_dropdowns())?;
    finish_change(target, changed, render_unchanged, None).await
}

/// `canvas.reset`: the report's saved slicer selections, no cross-filter,
/// scroll positions and dropdowns reset.
///
/// # Errors
/// `notFound`.
pub async fn reset_page(target: &Target) -> Result<CanvasPageOut, OpError> {
    target.update(|entry, _, _| {
        let initial = entry.initial.clone();
        entry.set_state(initial);
        entry.view = PageViewState::new();
    })?;
    render(target).await
}

/// `canvas.tooltip`: the hover tooltip of a data point from the last
/// render's data (empty when there is none).
///
/// # Errors
/// `invalidParams` for a malformed hit id or a page never rendered.
pub fn tooltip(target: &Target, hit: &str) -> Result<Vec<TooltipLineOut>, OpError> {
    let hit = decode_hit(hit)?;
    target.update(|entry, _, page| {
        let last = entry.last()?;
        let Some(visual) = page
            .visual(&hit.visual)
            .or_else(|| last.page.visual(&hit.visual))
        else {
            return Ok(Vec::new());
        };
        let (HitKind::DataPoint { series, index }, Some(dv)) =
            (&hit.kind, last.dataview(&hit.visual))
        else {
            return Ok(Vec::new());
        };
        let mut lines = tooltip_lines(visual, dv, last.interaction(&hit.visual), *series, *index);
        lines.truncate(MAX_TOOLTIP_LINES);
        Ok(lines)
    })?
}

/// `canvas.tooltipPage`: the report-page tooltip of data point `hit`,
/// rendered with the point's filter context (`None` when the visual shows
/// no report-page tooltip for it). The tooltip page's own canvas state is
/// neither used nor changed.
///
/// # Errors
/// `invalidParams` for a malformed hit id, `notFound`.
pub async fn tooltip_page(target: &Target, hit: &str) -> Result<Option<TooltipPageOut>, OpError> {
    let hit = decode_hit(hit)?;
    let HitKind::DataPoint { series, index } = hit.kind else {
        return Ok(None);
    };
    ensure_rendered(target).await?;
    let (point, source_state) = target.update(|entry, _, page| {
        let visual = resolve::visual(page, &hit.visual)?;
        let point = data_point(entry, visual, series, index)?.flatten();
        Ok::<_, OpError>((point, entry.state.clone()))
    })??;
    let Some(point) = point else {
        return Ok(None);
    };
    let revision = target.entry.session().revision_snapshot();
    let report = resolve::report_in(&revision.document, target.report)?;
    let Some(tip) = visual_tooltip_page(&report, target.page, &hit.visual, &point) else {
        return Ok(None);
    };
    let (state, not_applied) = tooltip_state(
        &report,
        target.page,
        &source_state,
        &hit.visual,
        &point,
        &tip,
    );
    let mut page = report
        .pages
        .get(tip.index)
        .cloned()
        .ok_or_else(|| OpError::not_found("the tooltip page is gone"))?;
    target.translate(&revision.document, &mut page);
    let env = target.env(&revision, &report);
    let theme = target.theme();
    tokio::task::spawn_blocking(move || {
        let started = Instant::now();
        let limits = QueryLimits::default();
        let data = query_page_data(&env, &report, &page, &state, &limits);
        let opts = PageRenderOptions {
            frames: FrameOptions::default(),
            limits,
            active_bookmark: None,
        };
        let rendered = render_interactive_page(
            &report,
            &page,
            &theme,
            &state,
            &opts,
            &PageViewState::new(),
            &data,
        );
        let scene = &rendered.page.scene;
        Ok(Some(TooltipPageOut {
            page: page.name.clone(),
            display_name: page.display_name.clone(),
            width: finite(scene.width),
            height: finite(scene.height),
            svg: to_svg(scene, &SvgOptions::default()),
            not_applied,
            errors: rendered
                .page
                .visuals
                .iter()
                .filter_map(|v| v.error.as_ref().map(|e| format!("{}: {e}", v.name)))
                .collect(),
            duration_ms: ms(started),
        }))
    })
    .await?
}

/// The page's interaction and view state, as JSON.
///
/// # Errors
/// `notFound`.
pub fn state(target: &Target) -> Result<(serde_json::Value, serde_json::Value, bool), OpError> {
    target.update(|entry, _, _| {
        (
            serde_json::to_value(&entry.state).unwrap_or_default(),
            serde_json::to_value(&entry.view).unwrap_or_default(),
            entry.state == entry.initial,
        )
    })
}

fn decode_hit(text: &str) -> Result<HitId, OpError> {
    HitId::decode(text).ok_or_else(|| {
        OpError::invalid_params(format!("malformed hit id `{}`", truncate(text, 80)))
    })
}

// ---------------------------------------------------------------------------
// Click logic
// ---------------------------------------------------------------------------

fn apply_click(
    entry: &mut PageEntry,
    report: &Report,
    page: &Page,
    theme: &ThemeResolver,
    nav: &Navigation,
    hit: Option<&HitId>,
    mods: Modifiers,
) -> Result<(bool, Option<CanvasAction>), OpError> {
    let mut changed = false;
    let mut action = None;
    let Some(hit) = hit else {
        // The empty canvas: close the popups and clear the cross-filter.
        changed |= entry.view.close_dropdowns();
        let mut state = entry.state.clone();
        state.selected_points = None;
        changed |= entry.set_state(state);
        return Ok((changed, action));
    };
    // The data table of focus mode's "Show as a table" does not select.
    if hit.visual.ends_with(DATA_TABLE_SUFFIX) {
        return Ok((changed, action));
    }
    let visual = resolve::visual(page, &hit.visual)?;
    let slicer = is_slicer_type(&visual.visual_type);
    // Any click outside a slicer closes its dropdown.
    let others: Vec<String> = entry
        .view
        .open_dropdowns()
        .filter(|n| *n != visual.name)
        .map(str::to_owned)
        .collect();
    for name in others {
        entry.view.visual_mut(&name).slicer.dropdown_open = false;
        changed = true;
    }
    match &hit.kind {
        HitKind::Button if slicer => {
            let s = &mut entry.view.visual_mut(&visual.name).slicer;
            s.dropdown_open = !s.dropdown_open;
            s.scroll = 0.0;
            changed = true;
        }
        HitKind::SlicerItem {
            index: PREVIOUS_TILES_INDEX,
        } if slicer => changed |= page_tiles(entry, &visual.name, -1.0)?,
        HitKind::SlicerItem {
            index: NEXT_TILES_INDEX,
        } if slicer => changed |= page_tiles(entry, &visual.name, 1.0)?,
        HitKind::SlicerItem { index } if slicer => {
            let last = entry.last()?;
            let dv = last.dataview(&visual.name).ok_or_else(|| {
                OpError::invalid_params(format!("slicer {} has no data to click", visual.name))
            })?;
            let layout = last
                .interaction(&visual.name)
                .and_then(|i| i.slicer.as_ref());
            let current = entry.state.shown_selection(&visual.name);
            let (next, single) =
                slicer_click(current, visual, theme, dv, layout, *index, mods.ctrl)?;
            let mut state = entry.state.clone();
            let deferred = SlicerApply::of(report, page, &state, theme).deferred();
            let next = (next != SlicerSelection::default()).then_some(next);
            choose(&mut state, deferred, &visual.name, next);
            changed |= entry.set_state(state);
            if single {
                let s = &mut entry.view.visual_mut(&visual.name).slicer;
                changed |= std::mem::take(&mut s.dropdown_open);
            }
        }
        HitKind::Button => {
            if let Some(a) = button::action(visual, theme) {
                action = button_action(entry, report, a, &mut changed);
            }
        }
        HitKind::NavItem { index } => {
            if let Some(a) = navigator::item_action(visual, theme, nav, *index) {
                action = button_action(entry, report, a, &mut changed);
            }
        }
        HitKind::DataPoint { series, index } => {
            let Some(point) = data_point(entry, visual, *series, *index)? else {
                return Ok((changed, action));
            };
            let mut state = entry.state.clone();
            state.selected_points = match point {
                Some(point) => {
                    next_points(state.selected_points.take(), &visual.name, point, mods.ctrl)
                }
                // Totals and cells without a group clear the selection.
                None => state
                    .selected_points
                    .take()
                    .filter(|p| p.source != visual.name),
            };
            changed |= entry.set_state(state);
        }
        HitKind::Visual | HitKind::SlicerItem { .. } => {
            // A click on a visual's background clears its own selection.
            if entry
                .state
                .selected_points
                .as_ref()
                .is_some_and(|p| p.source == visual.name)
            {
                let mut state = entry.state.clone();
                state.selected_points = None;
                changed |= entry.set_state(state);
            }
        }
    }
    Ok((changed, action))
}

fn button_action(
    entry: &mut PageEntry,
    report: &Report,
    action: ButtonAction,
    changed: &mut bool,
) -> Option<CanvasAction> {
    let unavailable = |what: &str| {
        Some(CanvasAction::NotAvailable {
            message: format!("{what} is not available in DashCraft"),
        })
    };
    match action {
        ButtonAction::Back => Some(CanvasAction::Back),
        ButtonAction::PageNavigation { page } => match report.find_page(&page) {
            Some(p) => Some(CanvasAction::Navigate {
                page: p.name.clone(),
                display_name: p.display_name.clone(),
            }),
            None if page.is_empty() => unavailable("This page navigation (no destination)"),
            None => Some(CanvasAction::NotAvailable {
                message: format!(
                    "The destination page '{}' is not in this report",
                    truncate(&page, 80)
                ),
            }),
        },
        ButtonAction::Drillthrough { page } if page.is_empty() => {
            unavailable("This drillthrough button (no destination)")
        }
        // Applied by `click` once the page entry is released (it changes
        // the destination page).
        ButtonAction::Drillthrough { page } => Some(CanvasAction::Drillthrough {
            page,
            display_name: String::new(),
            report: None,
            not_applied: Vec::new(),
        }),
        ButtonAction::Bookmark { bookmark } if bookmark.is_empty() => {
            unavailable("This bookmark button (no bookmark)")
        }
        // Applied by `click` once the page entry is released (a bookmark
        // can change other pages).
        ButtonAction::Bookmark { bookmark } => Some(CanvasAction::Bookmark {
            name: bookmark,
            display_name: String::new(),
            page: None,
            page_display_name: None,
            not_applied: Vec::new(),
        }),
        ButtonAction::QnA => unavailable("Q&A"),
        ButtonAction::WebUrl { url } => Some(CanvasAction::WebUrl {
            url: truncate(&url, 2048),
        }),
        ButtonAction::ApplyAllSlicers => {
            let mut state = entry.state.clone();
            state.apply_pending(None);
            *changed |= entry.set_state(state);
            None
        }
        ButtonAction::ClearAllSlicers => {
            let mut state = entry.state.clone();
            state.slicer_selections.clear();
            state.pending_slicers.clear();
            *changed |= entry.set_state(state);
            None
        }
        ButtonAction::Other { kind } => {
            unavailable(&format!("The '{}' action", truncate(&kind, 40)))
        }
    }
}

/// How slicer selections apply on a page: at once, or pending until an
/// Apply button applies them.
#[derive(Debug, Clone, Copy, Default)]
struct SlicerApply {
    /// The report adds an Apply button to each slicer
    /// ([`QueryReduction::slicer_apply_button`]).
    per_slicer: bool,
    /// The page shows an "Apply all slicers" button.
    apply_all: bool,
}

impl SlicerApply {
    fn of(report: &Report, page: &Page, state: &InteractionState, theme: &ThemeResolver) -> Self {
        let per_slicer = QueryReduction::of(report).slicer_apply_button;
        let mut shown = Cow::Borrowed(page);
        if !state.visibility.is_empty() {
            let mut p = page.clone();
            for v in &mut p.visuals {
                if let Some(hidden) = state.visibility.get(&v.name) {
                    v.is_hidden = *hidden;
                }
            }
            shown = Cow::Owned(p);
        }
        let hidden = pbi_render::visuals::page::hidden_visuals(&shown);
        let apply_all = shown.visuals.iter().any(|v| {
            !hidden.contains(v.name.as_str())
                && matches!(
                    button::action(v, theme),
                    Some(ButtonAction::ApplyAllSlicers)
                )
        });
        Self {
            per_slicer,
            apply_all,
        }
    }

    fn deferred(self) -> bool {
        self.per_slicer || self.apply_all
    }
}

/// Sets slicer `name`'s selection (`None` clears it), as a pending
/// selection when `deferred`; `true` when the applied selection was set
/// (the synced slicers follow it).
fn choose(
    state: &mut InteractionState,
    deferred: bool,
    name: &str,
    selection: Option<SlicerSelection>,
) -> bool {
    if deferred {
        state.stage(name, selection);
        return false;
    }
    match selection {
        Some(s) => state.select(name.to_owned(), s),
        None => state.clear_slicer(name),
    };
    true
}

fn values_match(a: &Value, b: &Value) -> bool {
    a == b || value_to_json(a) == value_to_json(b)
}

fn tuples_match(a: &[Value], b: &[Value]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| values_match(x, y))
}

/// What two tuples share when [`tuples_match`].
fn tuple_key(tuple: &[Value]) -> Vec<String> {
    let key = |v| value_to_json(v).to_string();
    tuple.iter().map(key).collect()
}

fn tuple_keys(tuples: &[Vec<Value>]) -> HashSet<Vec<String>> {
    tuples.iter().map(|t| tuple_key(t)).collect()
}

/// The first `width` values of every row of a slicer that starts with `path`,
/// each once.
fn slicer_tuples(dv: &DataView, path: &[Value], width: usize) -> Vec<Vec<Value>> {
    let Some(cat) = dv.categorical.as_ref() else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    (0..cat.len())
        .filter_map(|row| {
            let tuple: Vec<Value> = cat
                .categories
                .iter()
                .take(width)
                .map(|c| c.values.get(row).map(|v| v.raw.clone()))
                .collect::<Option<_>>()?;
            let below = tuple
                .get(..path.len())
                .is_some_and(|t| tuples_match(t, path));
            (below && seen.insert(tuple_key(&tuple))).then_some(tuple)
        })
        .collect()
}

/// The values of a clicked slicer item, from the first field down: a row of a
/// slicer over several fields stands for every value below it.
fn slicer_path(dv: &DataView, layout: Option<&SlicerLayout>, index: usize) -> Option<Vec<Value>> {
    let rows = layout.map_or(&[][..], |l| &l.tree_rows);
    let path: Vec<Value> = if rows.is_empty() {
        let cat = dv.categorical.as_ref()?;
        cat.categories
            .iter()
            .map(|c| c.values.get(index).map(|v| v.raw.clone()))
            .collect::<Option<_>>()?
    } else {
        rows.get(index)?
            .path
            .iter()
            .map(|cell| cell.raw.clone())
            .collect()
    };
    (!path.is_empty()).then_some(path)
}

/// What a slicer has selected, as values of its first fields.
struct Chosen {
    tuples: Vec<Vec<Value>>,
    /// The tuples are the ones left out.
    inverted: bool,
}

impl Chosen {
    /// `selection` of the slicer that queried `fields` for `dv`. A range or
    /// another condition than a list of values counts as none.
    fn of(selection: &SlicerSelection, fields: &[FieldExpr], dv: &DataView) -> Self {
        let Some(condition) = &selection.condition else {
            return Self {
                tuples: selection.values.clone(),
                inverted: selection.inverted,
            };
        };
        let none = Self {
            tuples: Vec::new(),
            inverted: false,
        };
        let Some((Condition::In { exprs, values }, inverted)) = in_condition(condition) else {
            return none;
        };
        if fields.starts_with(exprs) {
            let types = |i: usize| {
                let cat = dv.categorical.as_ref()?.categories.get(i)?;
                dv.meta(cat.meta_idx)?.data_type.as_ref()
            };
            let tuples = values
                .iter()
                .map(|tuple| {
                    (tuple.iter().enumerate())
                        .map(|(i, l)| Some(coerce_literal(&l.value().ok()?, types(i))))
                        .collect::<Option<Vec<Value>>>()
                })
                .collect::<Option<_>>();
            return tuples.map_or(none, |tuples| Self { tuples, inverted });
        }
        // A list of values of other columns: the rows it marks.
        let marked = dv.slicer.as_ref().map_or(&[][..], |s| &s.selected);
        let tuples = marked
            .iter()
            .filter_map(|&row| slicer_path(dv, None, row))
            .collect();
        Self { tuples, inverted }
    }

    fn width(&self) -> usize {
        self.tuples.iter().map(Vec::len).max().unwrap_or(0)
    }

    /// The same values as tuples of `width` fields.
    fn widened(self, dv: &DataView, width: usize) -> Self {
        let mut tuples: Vec<Vec<Value>> = Vec::with_capacity(self.tuples.len());
        for tuple in self.tuples {
            if tuple.len() >= width {
                tuples.push(tuple);
            } else {
                tuples.extend(slicer_tuples(dv, &tuple, width));
            }
        }
        Self { tuples, ..self }
    }

    /// The selection of `fields`: values for the `saved` fields of the slicer,
    /// a condition when it reaches below them.
    fn selection(self, fields: &[FieldExpr], saved: usize) -> SlicerSelection {
        let width = self.width();
        if width <= saved {
            return SlicerSelection {
                values: self.tuples,
                inverted: self.inverted,
                condition: None,
            };
        }
        let list = Condition::In {
            exprs: fields.iter().take(width).cloned().collect(),
            values: self
                .tuples
                .iter()
                .map(|tuple| tuple.iter().map(literal).collect())
                .collect(),
        };
        SlicerSelection {
            condition: Some(if self.inverted {
                Condition::Not(Box::new(list))
            } else {
                list
            }),
            ..SlicerSelection::default()
        }
    }
}

/// The selection after clicking slicer item `index`, and whether the slicer
/// behaves as single select (a dropdown then closes). Same rules as Power
/// BI: "Single select", "Multi-select with Ctrl" (default), plain toggles,
/// inverted "Select all" mode. A row with rows below it selects them all.
fn slicer_click(
    current: Option<&SlicerSelection>,
    visual: &Visual,
    theme: &ThemeResolver,
    dv: &DataView,
    layout: Option<&SlicerLayout>,
    index: usize,
    ctrl: bool,
) -> Result<(SlicerSelection, bool), OpError> {
    let props = theme.visual(visual);
    let o = props.objects();
    let strict = o.bool("selection", "strictSingleSelect").unwrap_or(false);
    let ctrl_mode = o.bool("selection", "singleSelect").unwrap_or(true);
    let inverted_mode = o
        .bool("data", "isInvertedSelectionMode")
        .or_else(|| o.bool("general", "isInvertedSelectionMode"))
        .unwrap_or(false);
    let none = SlicerSelection::default();
    let current = current.unwrap_or(&none);
    let all_checked = current.is_all() && (inverted_mode || current.inverted);
    if index == SELECT_ALL_INDEX {
        let next = SlicerSelection {
            inverted: !all_checked,
            ..none
        };
        return Ok((next, false));
    }
    let path = slicer_path(dv, layout, index)
        .ok_or_else(|| OpError::invalid_params(format!("the slicer has no row {index}")))?;
    let fields: Vec<FieldExpr> = dv
        .categorical
        .iter()
        .flat_map(|cat| &cat.categories)
        .map_while(|c| field_of(visual, dv.meta(c.meta_idx)?))
        .collect();
    let saved = slicer_fields(visual).len();
    let chosen = Chosen::of(current, &fields, dv);
    let replace = strict || (ctrl_mode && !ctrl);
    let width = if replace { 0 } else { chosen.width() };
    let width = width.max(path.len()).max(saved);
    let clicked = slicer_tuples(dv, &path, width);
    if replace {
        let only_this = !chosen.inverted
            && chosen.tuples.len() == clicked.len()
            && tuple_keys(&chosen.tuples) == tuple_keys(&clicked);
        if only_this && !strict {
            return Ok((SlicerSelection::default(), true));
        }
        let next = Chosen {
            tuples: clicked,
            inverted: false,
        };
        return Ok((next.selection(&fields, saved), true));
    }
    let mut next = chosen.widened(dv, width);
    if all_checked {
        next.inverted = true;
    }
    let listed = tuple_keys(&next.tuples);
    let listed = |t: &Vec<Value>| listed.contains(&tuple_key(t));
    // A row that is partly selected is selected as a whole.
    let remove = if next.inverted {
        clicked.iter().any(listed)
    } else {
        clicked.iter().all(listed)
    };
    if remove {
        let clicked = tuple_keys(&clicked);
        next.tuples.retain(|t| !clicked.contains(&tuple_key(t)));
    } else {
        let missing: Vec<Vec<Value>> = clicked.into_iter().filter(|t| !listed(t)).collect();
        next.tuples.extend(missing);
    }
    Ok((next.selection(&fields, saved), false))
}

/// The model field of a DataView column (measures and aggregations have
/// none).
fn field_of(visual: &Visual, meta: &ColumnMeta) -> Option<FieldExpr> {
    if meta.is_measure {
        return None;
    }
    visual
        .projections
        .iter()
        .find(|p| p.query_ref == meta.query_ref)
        .map(|p| p.field.clone())
        .or_else(
            || match (meta.source.kind, &meta.source.entity, &meta.source.property) {
                (FieldRefKind::Column, Some(e), Some(p)) => Some(FieldExpr::column(e, p)),
                _ => None,
            },
        )
}

/// The identity of a clicked data point: chart category (+ series), table
/// row groups, matrix row path. `None` for totals.
fn point_fields(
    visual: &Visual,
    dv: &DataView,
    interaction: Option<&VisualInteraction>,
    series: usize,
    index: usize,
) -> Option<Vec<PointField>> {
    let field = |meta: Option<&ColumnMeta>, value: Value| {
        meta.and_then(|m| field_of(visual, m))
            .map(|field| PointField { field, value })
    };
    let fields: Vec<PointField> = match visual.visual_type.as_str() {
        "tableEx" | "table" => {
            let table = dv.table.as_ref()?;
            let row = table.rows.get(index)?;
            table
                .columns
                .iter()
                .zip(row)
                .filter_map(|(&mi, cell)| field(dv.meta(mi), cell.raw.clone()))
                .collect()
        }
        "pivotTable" | "matrix" => {
            let matrix = dv.matrix.as_ref()?;
            let row = interaction?.matrix_rows.get(index)?;
            matrix
                .row_levels
                .iter()
                .zip(&row.path)
                .filter_map(|(&mi, cell)| field(dv.meta(mi), cell.raw.clone()))
                .collect()
        }
        t if charts::handles(t) => {
            let chart = ChartData::from_dataview(dv);
            let mut fields: Vec<PointField> = chart
                .category_fields(index)
                .into_iter()
                .filter_map(|(m, v)| field(Some(m), v.clone()))
                .collect();
            if let (Some(meta), Some(value)) = (
                chart.series_meta.as_ref(),
                chart
                    .series
                    .get(series)
                    .and_then(|s| s.series_value.clone()),
            ) && let Some(f) = field(Some(meta), value)
            {
                fields.push(f);
            }
            fields
        }
        _ => return None,
    };
    (!fields.is_empty()).then_some(fields)
}

/// The identity of data point (`series`, `index`) of `visual` in the last
/// render, in today's field names: `None` when the visual has no data,
/// `Some(None)` for totals and cells without a group.
fn data_point(
    entry: &PageEntry,
    visual: &Visual,
    series: usize,
    index: usize,
) -> Result<Option<Option<Vec<PointField>>>, OpError> {
    let last = entry.last()?;
    let Some(dv) = last.dataview(&visual.name) else {
        return Ok(None);
    };
    // The fields of the page the caller saw.
    let seen = last.page.visual(&visual.name).unwrap_or(visual);
    let mut point = point_fields(seen, dv, last.interaction(&visual.name), series, index);
    if let Some(fields) = &mut point
        && !Arc::ptr_eq(&last.model, &entry.names)
    {
        for rename in renames_between(&last.model, &entry.names) {
            for f in fields.iter_mut() {
                rename.apply_to_field(&mut f.field);
            }
        }
    }
    Ok(Some(point))
}

/// The points a drillthrough from data point hit `hit` uses: the visual's
/// selection when it includes the point, else the point alone.
fn drill_points(entry: &PageEntry, page: &Page, hit: &HitId) -> Result<PointSelection, OpError> {
    let HitKind::DataPoint { series, index } = hit.kind else {
        return Err(OpError::invalid_params(
            "drillthrough starts from a data point hit",
        ));
    };
    let visual = resolve::visual(page, &hit.visual)?;
    let point = data_point(entry, visual, series, index)?
        .flatten()
        .ok_or_else(|| OpError::invalid_params("this data point has no fields to drill on"))?;
    Ok(match &entry.state.selected_points {
        Some(sel) if sel.source == visual.name && sel.points.contains(&point) => sel.clone(),
        _ => PointSelection {
            source: visual.name.clone(),
            points: vec![point],
        },
    })
}

/// The point selection after clicking `point` in `source`.
fn next_points(
    current: Option<PointSelection>,
    source: &str,
    point: Vec<PointField>,
    ctrl: bool,
) -> Option<PointSelection> {
    let same = |a: &[PointField], b: &[PointField]| {
        a.len() == b.len()
            && a.iter()
                .zip(b)
                .all(|(x, y)| x.field == y.field && values_match(&x.value, &y.value))
    };
    match current {
        Some(mut sel) if sel.source == source => {
            let pos = sel.points.iter().position(|p| same(p, &point));
            if ctrl {
                match pos {
                    Some(i) => {
                        sel.points.remove(i);
                    }
                    None => sel.points.push(point),
                }
                (!sel.points.is_empty()).then_some(sel)
            } else if sel.points.len() == 1 && pos == Some(0) {
                None
            } else {
                Some(PointSelection {
                    source: source.to_owned(),
                    points: vec![point],
                })
            }
        }
        _ => Some(PointSelection {
            source: source.to_owned(),
            points: vec![point],
        }),
    }
}

fn clamp(v: f64, max: f64) -> f64 {
    if v.is_finite() {
        v.clamp(0.0, max.max(0.0))
    } else {
        0.0
    }
}

/// Scrolls the tiles of slicer `name` a page back (`-1.0`) or on (`1.0`).
fn page_tiles(entry: &mut PageEntry, name: &str, direction: f64) -> Result<bool, OpError> {
    let page = entry
        .last()?
        .interaction(name)
        .and_then(|i| i.slicer.as_ref())
        .map_or(0.0, |s| s.page);
    let by = direction * page;
    apply_scroll(entry, name, 0.0, by)
}

/// Where a scroll by `dx`, `dy` of `visual` leaves it: tables, matrices and
/// cards in both directions, a slicer along its list or its tiles.
fn apply_scroll(entry: &mut PageEntry, visual: &str, dx: f64, dy: f64) -> Result<bool, OpError> {
    let last = entry.last()?;
    let Some(info) = last.interaction(visual) else {
        return Ok(false);
    };
    let Some(range) = info.scroll else {
        return Ok(false);
    };
    let kind = info.visual_type.as_str();
    let view = entry.view.visual_mut(visual);
    let (x, y) = if is_slicer_type(kind) {
        (0.0, view.slicer.scroll)
    } else if is_scrolled_card(kind) {
        (view.card.scroll.x, view.card.scroll.y)
    } else if matches!(kind, "pivotTable" | "matrix") {
        (view.matrix.scroll.x, view.matrix.scroll.y)
    } else {
        (view.table.scroll.x, view.table.scroll.y)
    };
    let (x0, y0) = (clamp(x, range.max_x), clamp(y, range.max_y));
    // A slicer has one offset, also for tiles that scroll across.
    let dy = if is_slicer_type(kind) && dy == 0.0 {
        dx
    } else {
        dy
    };
    let (x1, y1) = (
        clamp(x0 + finite(dx), range.max_x),
        clamp(y0 + finite(dy), range.max_y),
    );
    if (x1 - x0).abs() < 0.01 && (y1 - y0).abs() < 0.01 {
        return Ok(false);
    }
    if is_slicer_type(kind) {
        view.slicer.scroll = y1;
    } else if is_scrolled_card(kind) {
        view.card.scroll = GridScroll { x: x1, y: y1 };
    } else if matches!(kind, "pivotTable" | "matrix") {
        view.matrix.scroll = GridScroll { x: x1, y: y1 };
    } else {
        view.table.scroll = GridScroll { x: x1, y: y1 };
    }
    Ok(true)
}

/// Matrix row labels as the expansion state keys them.
fn row_label(cell: &CellValue) -> String {
    if cell.formatted.is_empty() && cell.is_blank() {
        BLANK_LABEL.to_owned()
    } else {
        cell.formatted.clone()
    }
}

/// Opens or closes the row of a matrix cell or of an item of a slicer over
/// several fields.
fn apply_row_toggle(entry: &mut PageEntry, hit: &HitId) -> Result<(), OpError> {
    if let HitKind::SlicerItem { index } = hit.kind {
        let last = entry.last()?;
        let row = last
            .interaction(&hit.visual)
            .and_then(|i| i.slicer.as_ref()?.tree_rows.get(index))
            .ok_or_else(|| OpError::invalid_params(format!("the slicer has no row {index}")))?;
        if row.open.is_some() {
            let key = row.key();
            toggle_key(&mut entry.view.visual_mut(&hit.visual).slicer.toggled, key);
        }
        return Ok(());
    }
    let HitKind::DataPoint { index, .. } = hit.kind else {
        return Err(OpError::invalid_params("not a matrix cell or slicer row"));
    };
    let last = entry.last()?;
    let row = last
        .interaction(&hit.visual)
        .filter(|i| matches!(i.visual_type.as_str(), "pivotTable" | "matrix"))
        .ok_or_else(|| OpError::invalid_params(format!("{} is not a matrix", hit.visual)))?
        .matrix_rows
        .get(index)
        .ok_or_else(|| OpError::invalid_params(format!("the matrix has no row {index}")))?;
    if row.path.is_empty() {
        return Ok(());
    }
    let key: Vec<String> = row.path.iter().map(row_label).collect();
    toggle_key(&mut entry.view.visual_mut(&hit.visual).matrix.toggled, key);
    Ok(())
}

/// Adds `key`, or removes it when it is there.
fn toggle_key(toggled: &mut Vec<Vec<String>>, key: Vec<String>) {
    match toggled.iter().position(|t| *t == key) {
        Some(i) => {
            toggled.remove(i);
        }
        None => toggled.push(key),
    }
}

// ---------------------------------------------------------------------------
// Tooltips
// ---------------------------------------------------------------------------

fn cell_text(cell: Option<&CellValue>, category: bool) -> String {
    let text = match cell {
        Some(c) if !c.formatted.is_empty() => c.formatted.clone(),
        Some(c) if !c.is_blank() => c.raw.to_string(),
        _ if category => BLANK_LABEL.to_owned(),
        _ => String::new(),
    };
    truncate(&text, MAX_VALUE_CHARS)
}

fn line(label: &str, value: String) -> TooltipLineOut {
    TooltipLineOut {
        label: truncate(label, MAX_VALUE_CHARS),
        value,
    }
}

fn tooltip_lines(
    visual: &Visual,
    dv: &DataView,
    interaction: Option<&VisualInteraction>,
    series: usize,
    index: usize,
) -> Vec<TooltipLineOut> {
    let label = |mi: usize| {
        dv.meta(mi)
            .map(|m| m.display_name.clone())
            .unwrap_or_default()
    };
    match visual.visual_type.as_str() {
        "tableEx" | "table" => {
            let Some(table) = dv.table.as_ref() else {
                return Vec::new();
            };
            let Some(row) = table.rows.get(index) else {
                return Vec::new();
            };
            table
                .columns
                .iter()
                .zip(row)
                .map(|(&mi, cell)| line(&label(mi), cell_text(Some(cell), false)))
                .collect()
        }
        "pivotTable" | "matrix" => {
            let (Some(matrix), Some(row)) = (
                dv.matrix.as_ref(),
                interaction.and_then(|i| i.matrix_rows.get(index)),
            ) else {
                return Vec::new();
            };
            if row.blank {
                return Vec::new();
            }
            let mut lines: Vec<TooltipLineOut> = matrix
                .row_levels
                .iter()
                .zip(&row.path)
                .map(|(&mi, cell)| line(&label(mi), cell_text(Some(cell), true)))
                .collect();
            // The cell the render drew in grid column `series` (layouts and
            // values on rows move them).
            if let Some(at) = row.cell(series)
                && let Some(node) = find_node(&matrix.rows, &row.path)
                && let Some(cell) = node.cells.get(at.cell)
            {
                let mut name = matrix
                    .values
                    .get(at.value)
                    .map(|&mi| label(mi))
                    .unwrap_or_default();
                if let Some(col) = matrix.columns.get(at.column) {
                    let path: Vec<String> = col.path.iter().map(row_label).collect();
                    if !path.is_empty() {
                        name = format!("{name} ({})", path.join(", "));
                    }
                }
                lines.push(line(&name, cell_text(Some(cell), false)));
            }
            lines
        }
        t if charts::handles(t) => {
            let chart = ChartData::from_dataview(dv);
            let Some(cat) = dv.categorical.as_ref() else {
                return Vec::new();
            };
            let mut lines: Vec<TooltipLineOut> = cat
                .categories
                .iter()
                .map(|c| line(&label(c.meta_idx), cell_text(c.values.get(index), true)))
                .collect();
            let s = chart.series.get(series);
            if let (Some(meta), Some(s)) = (chart.series_meta.as_ref(), s)
                && s.series_value.is_some()
            {
                let value = s
                    .name
                    .strip_suffix(&format!(" {}", s.measure_name))
                    .unwrap_or(&s.name);
                lines.push(line(&meta.display_name, truncate(value, MAX_VALUE_CHARS)));
            }
            let series_value = s.and_then(|s| s.series_value.as_ref());
            let has_role = |vc: &ValueColumn, role: &str| {
                dv.meta(vc.meta_idx)
                    .is_some_and(|m| m.roles.iter().any(|r| r == role))
            };
            let same_series = |vc: &ValueColumn| match (&vc.series, series_value) {
                (Some(a), Some(b)) => values_match(&a.raw, b),
                (None, _) => true,
                _ => false,
            };
            let value_line = |vc: &ValueColumn| {
                line(&label(vc.meta_idx), cell_text(vc.values.get(index), false))
            };
            // A scatter point (series = its Y column) also shows its X and
            // Size values, around Y as in the service.
            let scatter_field = |role: &str| {
                (visual.visual_type == "scatterChart")
                    .then(|| {
                        cat.values
                            .iter()
                            .find(|vc| has_role(vc, role) && same_series(vc))
                    })
                    .flatten()
            };
            lines.extend(scatter_field("X").map(value_line));
            if let Some(s) = s {
                lines.push(line(
                    &s.measure_name,
                    truncate(s.formatted(index), MAX_VALUE_CHARS),
                ));
                // Highlighted by another visual's selection: the
                // highlighted part, as Power BI's "Highlighted" line.
                if s.is_highlighted() {
                    lines.push(line(
                        "Highlighted",
                        truncate(s.highlight_text(index), MAX_VALUE_CHARS),
                    ));
                }
            }
            lines.extend(scatter_field("Size").map(value_line));
            for vc in &cat.values {
                if has_role(vc, "Tooltips") && same_series(vc) {
                    lines.push(value_line(vc));
                }
            }
            lines
        }
        _ => Vec::new(),
    }
}

fn find_node<'a>(
    root: &'a pbi_render::dataview::MatrixNode,
    path: &[CellValue],
) -> Option<&'a pbi_render::dataview::MatrixNode> {
    let mut node = root;
    for cell in path {
        node = node.children.iter().find(|c| {
            c.value
                .as_ref()
                .is_some_and(|v| values_match(&v.raw, &cell.raw))
        })?;
    }
    Some(node)
}

// ---------------------------------------------------------------------------
// Selections and effective filters
// ---------------------------------------------------------------------------

/// `Table[Column]`-style name of a field.
fn field_name(field: &FieldExpr) -> String {
    match (field.entity(), field.property()) {
        (Some(t), Some(c)) => format!("{t}[{c}]"),
        _ => field.query_ref().unwrap_or_else(|| "(field)".into()),
    }
}

fn column_of(field: &FieldExpr) -> Option<(String, String)> {
    match field {
        FieldExpr::Column { entity, property } => Some((entity.clone(), property.clone())),
        _ => None,
    }
}

fn value_label(v: &Value) -> String {
    if v.is_blank() {
        BLANK_LABEL.to_owned()
    } else {
        truncate(&v.to_string(), MAX_VALUE_CHARS)
    }
}

/// `A`, `A or B`, `A, B, C and 2 more`.
fn list_summary(values: &[String]) -> String {
    match values {
        [] => "(none)".to_owned(),
        [a] => a.clone(),
        [a, b] => format!("{a} or {b}"),
        _ if values.len() <= MAX_SUMMARY_VALUES => values.join(", "),
        _ => format!(
            "{} and {} more",
            values
                .iter()
                .take(MAX_SUMMARY_VALUES)
                .cloned()
                .collect::<Vec<_>>()
                .join(", "),
            values.len() - MAX_SUMMARY_VALUES
        ),
    }
}

fn slicer_label(visual: &Visual, theme: &ThemeResolver) -> String {
    theme
        .visual(visual)
        .objects()
        .text("header", "text")
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| slicer_projection_labels(visual).join(", "))
}

fn slicer_projection_labels(visual: &Visual) -> Vec<String> {
    let all: Vec<_> = visual.projections_for("Values").collect();
    let any_active = all.iter().any(|p| p.active == Some(true));
    all.into_iter()
        .filter(|p| !any_active || p.active == Some(true))
        .map(|p| p.label().to_owned())
        .collect()
}

fn non_empty(text: Option<&str>) -> Option<String> {
    text.map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
}

/// A visual's explicit title: its display name, title text, or a textbox's
/// text.
fn visual_title(v: &Visual) -> Option<String> {
    if let Some(name) = non_empty(v.display_name.as_deref()) {
        return Some(truncate(&name, MAX_TITLE_CHARS));
    }
    for objects in [&v.container_objects, &v.objects] {
        let raw = objects
            .pointer("/title/0/properties/text/expr/Literal/Value")
            .and_then(serde_json::Value::as_str);
        if let Some(Ok(LiteralValue::Text(text))) = raw.map(|r| Literal::new(r).value())
            && !text.trim().is_empty()
        {
            return Some(truncate(text.trim(), MAX_TITLE_CHARS));
        }
    }
    let paragraphs = v
        .objects
        .pointer("/general/0/properties/paragraphs")
        .and_then(serde_json::Value::as_array)?;
    let mut text = String::new();
    for run in paragraphs
        .iter()
        .filter_map(|p| p.get("textRuns").and_then(serde_json::Value::as_array))
        .flatten()
    {
        if let Some(value) = run.get("value").and_then(serde_json::Value::as_str) {
            if !text.is_empty() && !text.ends_with(' ') {
                text.push(' ');
            }
            text.push_str(value.trim());
        }
        if text.chars().count() > MAX_TITLE_CHARS {
            break;
        }
    }
    non_empty(Some(&text)).map(|t| truncate(&t, MAX_TITLE_CHARS))
}

/// The visual's title (its title text, else the automatic "<values> by
/// <category>" title, else its type).
#[must_use]
pub fn visual_label(visual: &Visual) -> String {
    visual_title(visual)
        .or_else(|| Some(auto_title(visual)).filter(|t| !t.trim().is_empty()))
        .map_or_else(
            || visual.visual_type.clone(),
            |t| truncate(&t, MAX_VALUE_CHARS),
        )
}

/// The page's slicer selections and cross-filter as Filters pane entries,
/// and the effective filter spec (report + page filters + selections).
fn selections(
    report: &Report,
    page: &Page,
    theme: &ThemeResolver,
    state: &InteractionState,
    data: &PageData,
) -> (Vec<SelectionOut>, FilterSpec) {
    let mut spec = filters_from_report(report);
    spec.extend(filters_from_page(page));
    let mut out = Vec::new();
    for v in page
        .visuals
        .iter()
        .filter(|v| is_slicer_type(&v.visual_type))
    {
        let Some(sel) = state.slicer_selections.get(&v.name).filter(|s| !s.is_all()) else {
            continue;
        };
        let fields = slicer_fields(v);
        let names: Vec<String> = fields.iter().map(field_name).collect();
        let label = slicer_label(v, theme);
        let unsupported = |reason: &str| UnsupportedFilter {
            name: format!("Slicer: {label}"),
            kind: "Slicer".into(),
            field: fields.first().and_then(FieldExpr::query_ref),
            reason: reason.to_owned(),
        };
        // The selected values as the slicer shows them.
        let shown: Option<Vec<String>> = data
            .get(&v.name)
            .and_then(|r| r.as_ref().ok())
            .and_then(|dv| dv.slicer.as_ref())
            .map(|s| {
                let text = |c: &CellValue| cell_text(Some(c), true);
                let tuple = |t: &Vec<CellValue>| t.iter().map(text).collect::<Vec<_>>().join(", ");
                s.values.iter().map(tuple).collect()
            });
        let list = |texts: &[String], inverted: bool| {
            let not = if inverted { "not " } else { "" };
            format!("is {not}{}", list_summary(texts))
        };
        let mut summary = if sel.values.is_empty() {
            String::new()
        } else {
            let texts = shown
                .clone()
                .filter(|texts| texts.len() == sel.values.len())
                .unwrap_or_else(|| {
                    let tuple =
                        |t: &Vec<Value>| t.iter().map(value_label).collect::<Vec<_>>().join(", ");
                    sel.values.iter().map(tuple).collect()
                });
            list(&texts, sel.inverted)
        };
        if let Some(condition) = &sel.condition {
            if !summary.is_empty() {
                summary.push_str("; ");
            }
            // A list of values below the slicer's fields or of another column.
            let listed = in_condition(condition)
                .zip(shown.filter(|texts| !texts.is_empty()))
                .map(|((_, inverted), texts)| list(&texts, inverted));
            summary.push_str(
                &listed
                    .or_else(|| condition_summary(condition))
                    .unwrap_or_else(|| "has a range or advanced condition".to_owned()),
            );
            spec.unsupported.push(unsupported(
                "range and advanced slicer conditions are not translated",
            ));
        }
        if !sel.values.is_empty() {
            match (fields.as_slice(), fields.first().and_then(column_of)) {
                ([_], Some((table, column))) => spec.filters.push(ColumnFilterSpec {
                    table,
                    column,
                    values: sel
                        .values
                        .iter()
                        .filter_map(|t| t.first())
                        .map(value_to_json)
                        .collect(),
                    exclude: sel.inverted,
                }),
                _ => spec.unsupported.push(unsupported(
                    "selections over several fields are not translated",
                )),
            }
        }
        out.push(SelectionOut {
            visual: v.name.clone(),
            kind: SelectionKind::Slicer,
            label,
            fields: names,
            summary,
        });
    }
    if let Some(drill) = state
        .drillthrough
        .as_ref()
        .filter(|d| !d.selection.points.is_empty())
    {
        let from = match &drill.source_report {
            Some(other) => format!("the {other} report"),
            None => report
                .find_page(&drill.source_page)
                .map_or_else(|| drill.source_page.clone(), |p| p.display_name.clone()),
        };
        let label = format!("Drillthrough from {from}");
        if !drill.carried.is_empty() {
            spec.unsupported.push(UnsupportedFilter {
                name: format!("Filters kept from {from}"),
                kind: "Drillthrough".into(),
                field: None,
                reason: "filters kept by a drillthrough are not translated".into(),
            });
        }
        out.push(points_selection(
            &drill.selection,
            label,
            SelectionKind::Drillthrough,
            &mut spec,
        ));
    }
    if let Some(points) = state
        .selected_points
        .as_ref()
        .filter(|p| !p.points.is_empty())
    {
        let source = page.visual(&points.source);
        let label = source.map_or_else(|| points.source.clone(), visual_label);
        out.push(points_selection(
            points,
            label,
            SelectionKind::CrossFilter,
            &mut spec,
        ));
    }
    (out, spec)
}

/// Selected points as a Filters pane card; adds their column filters to
/// `spec` (or why they cannot be).
fn points_selection(
    points: &PointSelection,
    label: String,
    kind: SelectionKind,
    spec: &mut FilterSpec,
) -> SelectionOut {
    let first = points.points.first().map(Vec::as_slice).unwrap_or_default();
    let fields: Vec<FieldExpr> = first.iter().map(|p| p.field.clone()).collect();
    let texts: Vec<String> = points
        .points
        .iter()
        .map(|p| {
            p.iter()
                .map(|f| value_label(&f.value))
                .collect::<Vec<_>>()
                .join(", ")
        })
        .collect();
    let uniform = points
        .points
        .iter()
        .all(|p| p.len() == fields.len() && p.iter().zip(&fields).all(|(a, b)| a.field == *b));
    let columns: Option<Vec<(String, String)>> = fields.iter().map(column_of).collect();
    match columns {
        Some(columns) if uniform && (points.points.len() == 1 || fields.len() == 1) => {
            for (i, (table, column)) in columns.into_iter().enumerate() {
                let mut values: Vec<serde_json::Value> = Vec::new();
                for p in &points.points {
                    if let Some(f) = p.get(i) {
                        let json = value_to_json(&f.value);
                        if !values.contains(&json) {
                            values.push(json);
                        }
                    }
                }
                spec.filters.push(ColumnFilterSpec {
                    table,
                    column,
                    values,
                    exclude: false,
                });
            }
        }
        _ => spec.unsupported.push(UnsupportedFilter {
            name: format!("Selection in {label}"),
            kind: match kind {
                SelectionKind::Drillthrough => "Drillthrough",
                _ => "CrossFilter",
            }
            .into(),
            field: fields.first().and_then(FieldExpr::query_ref),
            reason: "this selection cannot be expressed as column filters".into(),
        }),
    }
    SelectionOut {
        visual: points.source.clone(),
        kind,
        label,
        fields: fields.iter().map(field_name).collect(),
        summary: format!("is {}", list_summary(&texts)),
    }
}

#[cfg(test)]
mod tests {
    use pbi_engine::Engine;

    use super::*;

    fn env() -> QueryEnv {
        let model = Model::default();
        QueryEnv::new(Engine::new(&model).snapshot(), Arc::new(model), "en-US")
    }

    fn done(job: &Job, env: &QueryEnv) -> LastRender {
        LastRender {
            generation: job.generation,
            state_version: job.state_version,
            snapshot: Arc::clone(&env.snapshot),
            model: Arc::clone(&env.model),
            page: Arc::new(Page::default()),
            culture: job.culture.clone(),
            query: job.query.clone(),
            data: Arc::new(PageData::default()),
            interactions: Vec::new(),
        }
    }

    fn shown(store: &CanvasStore, key: PageKey) -> Option<u32> {
        lock(&store.pages)
            .get(&key)
            .and_then(|e| e.last.as_ref().map(|l| l.generation))
    }

    #[test]
    fn newest_completed_render_wins_and_never_regresses() {
        let (store, env, page, key) = (CanvasStore::default(), env(), Page::default(), (1, 1));
        // Two renders of the same state (a scroll during a scroll): neither is cancelled.
        let a = store.begin(key, &page, &env, None);
        let b = store.begin(key, &page, &env, None);
        assert!(!a.cancel.is_cancelled());
        // The newer one finishes first; the older one can no longer replace it.
        assert!(store.finish(&b, done(&b, &env)).is_ok());
        let err = store.finish(&a, done(&a, &env)).err().map(|e| e.code);
        assert_eq!(err, Some(crate::OpErrorCode::Cancelled));
        assert_eq!(shown(&store, key), Some(b.generation));

        // In order: the older render is shown while the newer one is still running.
        let c = store.begin(key, &page, &env, None);
        let d = store.begin(key, &page, &env, None);
        assert!(store.finish(&c, done(&c, &env)).is_ok());
        assert_eq!(shown(&store, key), Some(c.generation));
        assert!(store.finish(&d, done(&d, &env)).is_ok());
        assert_eq!(shown(&store, key), Some(d.generation));

        // A new interaction state cancels the renders of the old one.
        let e = store.begin(key, &page, &env, None);
        store.update(key, &page, &env.model, |entry| {
            let mut state = entry.state.clone();
            state.selected_points = Some(PointSelection::default());
            assert!(entry.set_state(state));
        });
        let f = store.begin(key, &page, &env, None);
        assert!(e.cancel.is_cancelled() && !f.cancel.is_cancelled());
        assert!(store.finish(&e, done(&e, &env)).is_err());
        assert!(store.finish(&f, done(&f, &env)).is_ok());
        assert_eq!(shown(&store, key), Some(f.generation));

        // At most MAX_RUNNING renders of one state run at once: the oldest is cancelled.
        let running: Vec<Job> = (0..=MAX_RUNNING)
            .map(|_| store.begin(key, &page, &env, None))
            .collect();
        assert!(running.first().is_some_and(|j| j.cancel.is_cancelled()));
        assert!(running.iter().skip(1).all(|j| !j.cancel.is_cancelled()));

        // Closing the document cancels whatever still runs.
        let g = store.begin(key, &page, &env, None);
        store.cancel_all();
        assert!(g.cancel.is_cancelled());
        assert!(running.iter().all(|j| j.cancel.is_cancelled()));
        assert!(is_newer(0, u32::MAX) && !is_newer(u32::MAX, 0) && !is_newer(3, 3));
    }

    #[test]
    fn saved_and_current_selections_follow_model_renames() {
        use pbi_model::{Column, ComparisonKind, Condition, ObjectId, Table};
        let model = |table: &str, column: &str| {
            Arc::new(Model {
                tables: vec![Table {
                    id: ObjectId(1),
                    name: table.into(),
                    columns: vec![Column {
                        id: ObjectId(2),
                        name: column.into(),
                        ..Column::default()
                    }],
                    ..Table::default()
                }],
                ..Model::default()
            })
        };
        let at_least = |table: &str, column: &str| {
            let mut state = InteractionState::new();
            state.select(
                "range",
                SlicerSelection {
                    condition: Some(Condition::Comparison {
                        kind: ComparisonKind::GreaterThanOrEqual,
                        left: FieldExpr::column(table, column),
                        right: FieldExpr::Unknown(serde_json::json!(10)),
                    }),
                    ..SlicerSelection::default()
                },
            );
            state
        };
        let (before, after) = (model("Sales", "Amount"), model("Orders", "Revenue"));
        let mut entry = PageEntry::new(&Page::default(), &before);
        // A saved range selection (`canvas.reset` restores it) and the same one now.
        entry.initial = at_least("Sales", "Amount");
        entry.state = at_least("Sales", "Amount");
        entry.follow_renames(&after);
        assert_eq!(entry.state, at_least("Orders", "Revenue"));
        assert_eq!(entry.initial, entry.state);
        assert_eq!(entry.state_version, 1, "cached query results are stale");
        // The same model again, or a model without renames: nothing changes.
        entry.follow_renames(&after);
        entry.follow_renames(&model("Orders", "Revenue"));
        assert_eq!(entry.state_version, 1);
    }

    #[test]
    fn cached_query_results_are_reused_while_state_and_data_are_unchanged() {
        let (store, env, page, key) = (CanvasStore::default(), env(), Page::default(), (0, 0));
        let a = store.begin(key, &page, &env, None);
        assert!(a.cached.is_none());
        let data = Arc::new(PageData {
            id: PageData::next_id(),
            ..PageData::default()
        });
        let last = LastRender {
            data: Arc::clone(&data),
            ..done(&a, &env)
        };
        assert!(store.finish(&a, last).is_ok());
        // Same state and snapshot: the same results (same render-cache id) are reused.
        let b = store.begin(key, &page, &env, None);
        assert!(b.cached.as_ref().is_some_and(|c| Arc::ptr_eq(c, &data)));
        // A new snapshot (data changed) or a new interaction state invalidates them.
        let other = super::tests::env();
        assert!(store.begin(key, &page, &other, None).cached.is_none());
        store.update(key, &page, &env.model, |entry| {
            let mut state = entry.state.clone();
            state.selected_points = Some(PointSelection::default());
            entry.set_state(state);
        });
        assert!(store.begin(key, &page, &env, None).cached.is_none());
    }

    #[test]
    fn summaries_list_a_few_values() {
        assert_eq!(list_summary(&[]), "(none)");
        assert_eq!(list_summary(&["A".into(), "B".into()]), "A or B");
        let many: Vec<String> = ["A", "B", "C", "D", "E"].map(String::from).to_vec();
        assert_eq!(list_summary(&many), "A, B, C and 2 more");
    }

    #[test]
    fn slicer_values_become_selections() {
        let sel = selection_of(
            vec![serde_json::json!("West"), serde_json::Value::Null],
            true,
        );
        let sel = sel.unwrap_or_default();
        assert!(sel.inverted);
        assert_eq!(sel.values.len(), 2);
        assert!(selection_of(vec![serde_json::json!({"a": 1})], false).is_err());
    }
}
