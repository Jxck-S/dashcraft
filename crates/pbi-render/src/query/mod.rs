//! Visual queryState + report/page/visual filters + slicer selections +
//! cross-filter → DAX evaluation → [`DataView`]. (owner: m4-semantic-query)
//!
//! # API
//!
//! - [`query_visual`] / [`query_page`]: one visual / every visual of a page
//!   → [`DataView`] or a per-visual [`VisualQueryError`] (a user-facing
//!   message and, for a failing measure, its DAX text: render it as ⚠).
//!   Nothing panics; filters that cannot be applied are reported in
//!   [`DataView::warnings`], never dropped silently.
//! - [`page_filter_context`]: the engine [`FilterContext`] a visual is
//!   evaluated in (for cross-checks with `pbi_dax::evaluate_measure`).
//! - [`InteractionState`]: slicer selections + selected data points;
//!   [`InteractionState::from_page`] reads the selections persisted in PBIR
//!   (see [`interaction`] for where they live).
//! - [`FilterBuilder`]: report-AST conditions → engine filters.
//! - [`QueryEnv`]: the same operations on a fixed engine snapshot + model
//!   (one consistent snapshot per page; usable without a `Session`).
//!   [`QueryEnv::for_report`] adds a report's report-level measures
//!   (`reportExtensions.json`) to the model, so visuals, filters and other
//!   measures can use them ([`ReportModels`] keeps one such model per
//!   report and base model).
//!
//! The functions are synchronous and CPU-bound: call them from a blocking
//! thread (`tokio::task::spawn_blocking`) in async code, and cancel through
//! [`QueryLimits::cancel`].
//!
//! # How a visual is evaluated
//!
//! 1. **Filter context** ([`page_filter_context`]), intersected:
//!    report filters, page filters, the visual's own filters, the
//!    selections of the *other* slicers on the page, and the selected data
//!    points of another visual — the last two honouring the page's
//!    `visualInteractions` (`NoFilter` → skipped; `DataFilter` →
//!    filtered; `HighlightFilter` and the default → selected points
//!    highlight the charts that draw highlights and filter the rest, see
//!    below;
//!    slicers always filter; a slicer's pending selection, see
//!    [`InteractionState::pending_slicers`], filters only once applied).
//!    Top N filters are evaluated last, in the context built so far.
//!    The report's query-reduction options ([`QueryReduction`]) can turn
//!    off the default cross-filtering.
//!    `isHiddenInViewMode` / `isLockedInViewMode` do not change evaluation.
//!    Filters on tables without a relationship path to a measure's tables
//!    have no effect on it (engine propagation), so a measure over a table
//!    without relationships ignores a filter on any other table.
//!
//!    **Field parameters** (M11.2): a projection that uses a field
//!    parameter (Desktop's `queryState.<role>.fieldParameters`, or the
//!    parameter's display column bound directly) is then replaced by the
//!    fields the parameter's rows visible in that filter context name, in
//!    the order column's order, labelled with their display names; nothing
//!    selected means every field. Slicers are not expanded (see
//!    `field_param`).
//! 2. **Query**: `EVALUATE SUMMARIZECOLUMNS(<group columns>, "v0", <value>,
//!    …)` (or `ROW(…)` without group columns) with the filter context as the
//!    outer filter. Values are measures (`'Orders'[Total Sales]`) or
//!    aggregations (`SUM(Orders[Quantity])`). Rows whose values
//!    are all BLANK are dropped (SUMMARIZECOLUMNS semantics). A slicer's
//!    list is `VALUES(<column>)` (or `SUMMARIZE(VALUES(<table>), …)`), as
//!    in Power BI's slicer queries, so bidirectional relationships
//!    cross-filter it.
//! 3. **Post-processing**: measure filters of the report, page and visual
//!    (rows), sort, row /
//!    category / series limits (`truncated`), totals by re-evaluating the
//!    values with fewer group columns, formatting with the measure / column
//!    format string in the model culture.
//!
//! **Dynamic format strings.** A measure that may have one (its own
//! `formatStringDefinition`, or a calculation group with format strings
//! that is filtered or grouped by the visual, or formats its
//! `noSelectionExpression`) gets its effective format string per result
//! row, like the format-string columns of Power BI's visual queries:
//! `pbi_dax::EvalContext::evaluate_measure_format_strings` evaluates them in
//! one batch per measure and result set, and the cell is formatted with it
//! (kept in [`crate::dataview::CellValue::format`] when it differs from the
//! column's). Other measures cost nothing extra.
//!
//! **Conditional-formatting inputs.** Fields that the visual's conditional
//! formats ([`crate::conditional`]) are based on and that are not values of
//! the visual are added to the same queries as hidden values (so they take
//! part in dropping all-BLANK rows, as in Power BI). An input that is not
//! in the model or cannot be evaluated is dropped with a warning; the
//! visual still renders.
//!
//! # Role mapping
//!
//! | Visual type | Roles → query | DataView |
//! |---|---|---|
//! | `textbox`, `shape`, `basicShape`, `actionButton`, `image`, `pageNavigator`, `bookmarkNavigator`, groups | no query | `Empty` |
//! | `card`, `cardVisual` | every role (`Values`, `Data`, …) → values | `Single` (one field) or a one-row `Table` |
//! | `slicer` (+ `advancedSlicerVisual`, `listSlicer`, `textSlicer`) | `Values` → group columns (active projections), evaluated without its own selection | `Categorical` (categories only) + `slicer` selection |
//! | `tableEx`, `table`, `multiRowCard` | `Values`: columns → group, measures / aggregations → values | `Table` (+ totals row) |
//! | `pivotTable`, `matrix` | `Rows`, `Columns` → row / column levels; `Values` → values | `Matrix` (subtotals at every level) |
//! | `pieChart`, `donutChart`, `funnel`, `treemap` | `Category` → categories; `Series` → series; `Y` (and any other role) → values | `Categorical` |
//! | `*BarChart`, `*ColumnChart`, `lineChart`, `areaChart`, other `*Chart`, `gauge`, `kpi`, `map`, `filledMap` | `Category`/`Axis`/`Details`/`Group`/`Rows`/`Location`/`Play`/`TrendLine` (kpi) → categories; `Series`/`Legend`/`ColorBy` → series; `Y`, `Y2`, `Tooltips`, `Size`, `X`, … → values | `Categorical` |
//! | anything else | columns → group, measures → values | `Table` (placeholder data) |
//!
//! Only `active` projections are queried when a role marks some active
//! (drill level). A field bound to several roles is one metadata column
//! with several roles.
//!
//! **Implicit measures.** A plain column in a value role is summarized
//! by default: the model's `summarizeBy` when it is an aggregation (`sum`,
//! `min`, `max`, `count` → `COUNTA`, `average`, `distinctCount`); otherwise
//! `SUM` for numeric columns and `COUNTA` ("Count") for text, dates,
//! booleans and `summarizeBy: none`; on cards a text column shows its first
//! value (`MIN`). Explicit `Aggregation`s map to `SUM`, `AVERAGE`, `MIN`,
//! `MAX`, `COUNTA` (CountNonNull), `DISTINCTCOUNT`, `MEDIAN`, `STDEV.P`,
//! `VAR.P` (the last three need DAX support; otherwise the visual reports
//! the unsupported function).
//!
//! **Sorting.** `sortDefinition` (fields of the visual; a column's model
//! `sortByColumn` is honoured), or the order a bookmark set
//! ([`InteractionState::sort`]). Defaults: charts by
//! category ascending, a treemap always by its value descending; tables
//! by the first column (ascending, or descending for a value); slicers
//! and matrix row and column levels ascending (by the sort-by column when
//! the model sets one). Series are ordered ascending. Text sorts case-insensitively, BLANK first.
//!
//! # Filter support
//!
//! | Filter | Report / page | Visual | Slicer selection / cross-filter |
//! |---|---|---|---|
//! | Categorical `In` / `Not In` (one column) | ✅ | ✅ | ✅ |
//! | Tuple `In` (several columns, one or related tables) | ✅ | ✅ | ✅ |
//! | Advanced `=` `<>` `<` `>` `<=` `>=`, `Between`, `And` / `Or` / `Not` | ✅ | ✅ | ✅ (persisted range) |
//! | Contains / StartsWith (and negations), is (not) blank / empty | ✅ | ✅ | — |
//! | Top N (by measure or aggregation) | ✅ (evaluated in the visual's context) | ✅ | — |
//! | Measure / aggregation conditions (`[Total Sales] > 5`) | ✅ on each visual's rows (not matrices) | ✅ on the visual's rows (not matrices) | — |
//! | Relative date / relative time | ⚠ not applied | ⚠ not applied | ⚠ not applied |
//! | Auto date/time hierarchy levels, `Exists`, `In` over tables, comparisons between fields | ⚠ not applied | ⚠ not applied | ⚠ not applied |
//!
//! ⚠ = reported as a [`QueryWarning`] with `not_applied: true`.
//!
//! # Known gaps
//!
//! - Points selected in another visual highlight bar, column, combo, pie,
//!   donut, treemap and funnel charts (unless the report's
//!   `defaultFilterActionIsDataFilter` is set or the interaction is
//!   `DataFilter`): the values keep the visual's own filter context and
//!   `ValueColumn::highlights` holds the values with the selection added
//!   (BLANK where nothing is highlighted). Other visuals (tables, lines,
//!   scatter, maps, …) are filtered instead; an explicit `HighlightFilter`
//!   on them adds a warning. A visual's own selection dims its other
//!   points.
//! - Synced slicers (`syncGroup`) are synced by the caller
//!   ([`synced_slicers`]); a visual's `general.selfFilter` narrows its own
//!   query only; drill state is [`drill`] view state.
//! - Drillthrough ([`drillthrough`]) filters the target page by the
//!   drilled points and the conditions it carries; cross-report
//!   drillthrough and drillthrough on measures are not modelled.
//! - Totals and subtotals are re-evaluations with fewer group columns
//!   (right for non-additive measures too). `ALLSELECTED` and `ISINSCOPE`
//!   work through `SUMMARIZECOLUMNS` / `ROW`: the shadow context is the
//!   visual's filter context (filters, slicers, cross-filter), the scope
//!   the group columns of the row being evaluated.
//! - Group columns from unrelated tables cross-join (as in
//!   SUMMARIZECOLUMNS); combinations whose measures are all BLANK are
//!   dropped.
//! - Data reduction is a plain cap (`QueryLimits`), not Power BI's
//!   sampling algorithms.

pub mod bookmark;
mod bound;
mod context;
pub mod drill;
pub mod drillthrough;
mod exec;
pub mod export;
mod field_param;
pub mod filter;
pub mod interaction;
pub mod persist;
mod plan;
pub mod reduction;
pub mod relative;
mod semantic;
pub mod tooltip;

use std::sync::{Arc, Mutex, PoisonError};

use pbi_dax::{DaxError, EvalContext};
use pbi_engine::{CancellationToken, EngineSnapshot, FilterContext, Value};
use pbi_model::{Measure, Model, Page, Report, ReportMeasure, Visual, names_eq};
use pbi_session::{RevisionSnapshot, Session};
use serde::Serialize;

pub use crate::dataview::{DataView, QueryWarning, WarningScope};
pub use bookmark::{BookmarkEffect, apply_bookmark};
pub use bound::BoundProperty;
pub(crate) use bound::{bound_page, takes_one_color};
pub(crate) use drill::expansion_state;
pub use drill::{
    DrillAction, DrillInfo, DrillState, DrillStep, drill, drill_filters_others, drill_info,
    drill_levels, drill_state, saved_drill,
};
pub use drillthrough::{
    DrillthroughContext, DrillthroughField, DrillthroughPage, allows_cross_report_drillthrough,
    cross_report_targets, drill_through, drillthrough_page, drillthrough_targets,
};
pub use export::{DATA_TABLE_SUFFIX, VisualTable, data_table_name, data_table_visual, source_name};
pub use filter::{
    ColumnRef, FilterBuilder, FilterPlan, coerce_literal, coerce_value, parse_datetime,
};
pub use interaction::{
    FOCUS_MARGIN, FilterLevel, FilterOverrides, FocusState, InteractionState, PointField,
    PointSelection, SlicerSelection, is_slicer_type, persisted_selection, slicer_fields,
    sync_group, synced_slicers,
};
pub use persist::{filter_definition, filter_with, slicer_objects};
pub use reduction::QueryReduction;
pub use semantic::TopNSpec;
pub use tooltip::{TooltipPage, tooltip_page, tooltip_state, visual_tooltip_page};

use filter::ColumnRef as Col;

/// Default of [`QueryLimits::max_categories`].
const MAX_CATEGORIES: usize = 1_000;
/// Default of [`QueryLimits::max_cells`].
const MAX_CELLS: usize = 1_000_000;

/// Query limits and cancellation.
#[derive(Debug, Clone)]
pub struct QueryLimits {
    /// Rows of a table / matrix, values of a slicer (default 30 000).
    pub max_rows: usize,
    /// Categories of a chart, columns of a matrix (default 1 000).
    pub max_categories: usize,
    /// Points of a scatter chart, over all its series (default 10 000). A `max_categories` under
    /// its default holds for them too.
    pub max_points: usize,
    /// Series of a line or area chart (default 60). Other charts show every series, up to
    /// [`max_points`](Self::max_points) or [`max_cells`](Self::max_cells); all but a scatter chart
    /// show this number at least.
    pub max_series: usize,
    /// Values of all series of a chart together (default 1 000 000).
    pub max_cells: usize,
    /// Cancels the evaluation (the visual then fails with `cancelled`).
    pub cancel: CancellationToken,
}

impl QueryLimits {
    /// Most categories of a visual type: scatter charts have a limit of their own.
    fn categories_of(&self, visual_type: &str) -> usize {
        if visual_type != "scatterChart" {
            self.max_categories
        } else if self.max_categories < MAX_CATEGORIES {
            self.max_points.min(self.max_categories)
        } else {
            self.max_points
        }
    }

    /// Most series of a visual type, given the number of cells each takes.
    fn series_of(&self, visual_type: &str, cells: usize) -> usize {
        if matches!(visual_type, "lineChart" | "areaChart" | "stackedAreaChart") {
            return self.max_series;
        }
        if visual_type == "scatterChart" {
            return self.max_points;
        }
        (self.max_cells / cells.max(1))
            .min(self.max_points)
            .max(self.max_series)
    }
}

impl Default for QueryLimits {
    fn default() -> Self {
        Self {
            max_rows: 30_000,
            max_categories: MAX_CATEGORIES,
            max_points: 10_000,
            max_series: 60,
            max_cells: MAX_CELLS,
            cancel: CancellationToken::new(),
        }
    }
}

/// A visual that could not be queried. Render it as a placeholder with ⚠,
/// the message, and the DAX text when present. The details are boxed (the
/// error travels through `Result`s); fields are reachable through `Deref`
/// ([`VisualErrorInfo`]).
#[derive(Debug, Clone, PartialEq, Serialize, thiserror::Error)]
#[serde(transparent)]
#[error("{0}")]
pub struct VisualQueryError(Box<VisualErrorInfo>);

/// Details of a [`VisualQueryError`].
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VisualErrorInfo {
    /// Visual name.
    pub visual: String,
    pub visual_type: String,
    /// User-facing message.
    pub message: String,
    /// Label of the failing field.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// DAX of the failing measure (its expression) or of the query.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dax: Option<String>,
    /// The failure is an unsupported DAX feature.
    pub unsupported: bool,
    /// The query was cancelled.
    pub cancelled: bool,
    /// Filter warnings collected before the failure.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<QueryWarning>,
}

impl std::fmt::Display for VisualErrorInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}: {}", self.visual_type, self.visual, self.message)
    }
}

impl std::ops::Deref for VisualQueryError {
    type Target = VisualErrorInfo;
    fn deref(&self) -> &VisualErrorInfo {
        &self.0
    }
}

impl std::ops::DerefMut for VisualQueryError {
    fn deref_mut(&mut self) -> &mut VisualErrorInfo {
        &mut self.0
    }
}

impl VisualQueryError {
    fn new(visual: &Visual, message: impl Into<String>) -> Self {
        Self(Box::new(VisualErrorInfo {
            visual: visual.name.clone(),
            visual_type: visual.visual_type.clone(),
            message: message.into(),
            field: None,
            dax: None,
            unsupported: false,
            cancelled: false,
            warnings: Vec::new(),
        }))
    }

    fn with_field(mut self, field: impl Into<String>) -> Self {
        self.0.field = Some(field.into());
        self
    }

    fn with_dax(mut self, dax: impl Into<String>) -> Self {
        self.0.dax = Some(dax.into());
        self
    }

    fn cancelled(mut self) -> Self {
        self.0.cancelled = true;
        self
    }

    /// The details.
    pub fn info(&self) -> &VisualErrorInfo {
        &self.0
    }

    /// `⚠ <field>: <message>` for display.
    pub fn display(&self) -> String {
        match &self.field {
            Some(f) => format!("⚠ {f}: {}", self.message),
            None => format!("⚠ {}", self.message),
        }
    }
}

/// An engine snapshot + model + culture to query against.
#[derive(Debug, Clone)]
pub struct QueryEnv {
    pub snapshot: Arc<EngineSnapshot>,
    pub model: Arc<Model>,
    /// Culture used to format values (`en-US`, …).
    pub culture: String,
    /// The current local date and time for relative date filters and
    /// slicers; `None` skips them with a warning (no wall clock is read
    /// here, so renders stay deterministic).
    pub now: Option<chrono::NaiveDateTime>,
}

/// The model with a report's report-level measures, or `None` when none
/// of them can be added.
fn with_report_measures(model: &Model, measures: &[ReportMeasure]) -> Option<Model> {
    let mut merged = model.clone();
    let mut added = false;
    for m in measures {
        if merged.find_measure(&m.name).is_some() {
            continue;
        }
        let Some(table) = merged.table_mut(&m.table) else {
            continue;
        };
        if table.columns.iter().any(|c| names_eq(&c.name, &m.name)) {
            continue;
        }
        table.measures.push(Measure {
            name: m.name.clone(),
            expression: m.expression.clone(),
            format_string: m.format_string.clone(),
            display_folder: m.display_folder.clone(),
            is_hidden: m.hidden,
            description: m.description.clone(),
            ..Measure::default()
        });
        added = true;
    }
    added.then_some(merged)
}

/// Memoized models with report-level measures ([`QueryEnv::for_report`]):
/// one per base model and set of measures, the most recent few kept.
#[derive(Debug, Default)]
pub struct ReportModels {
    entries: Mutex<Vec<ReportModel>>,
}

#[derive(Debug)]
struct ReportModel {
    base: Arc<Model>,
    measures: Vec<ReportMeasure>,
    merged: Option<Arc<Model>>,
}

impl ReportModels {
    const KEEP: usize = 8;

    fn get(&self, base: &Arc<Model>, measures: &[ReportMeasure]) -> Option<Arc<Model>> {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(e) = entries
            .iter()
            .find(|e| Arc::ptr_eq(&e.base, base) && e.measures == measures)
        {
            return e.merged.clone();
        }
        let merged = with_report_measures(base, measures).map(Arc::new);
        if entries.len() >= Self::KEEP {
            entries.remove(0);
        }
        entries.push(ReportModel {
            base: Arc::clone(base),
            measures: measures.to_vec(),
            merged: merged.clone(),
        });
        merged
    }
}

impl QueryEnv {
    pub fn new(
        snapshot: Arc<EngineSnapshot>,
        model: Arc<Model>,
        culture: impl Into<String>,
    ) -> Self {
        Self {
            snapshot,
            model,
            culture: culture.into(),
            now: None,
        }
    }

    /// Sets the current local date and time (see [`QueryEnv::now`]).
    #[must_use]
    pub fn with_now(mut self, now: chrono::NaiveDateTime) -> Self {
        self.now = Some(now);
        self
    }

    /// The session's current snapshot, model and culture, all of one
    /// revision (see [`from_revision`](Self::from_revision)).
    pub fn from_session(session: &Session) -> Self {
        Self::from_revision(&session.revision_snapshot())
    }

    /// The snapshot, model and culture of a captured revision: query its
    /// data and read the report from `revision.document`, so an edit
    /// committing meanwhile cannot mix two revisions.
    pub fn from_revision(revision: &RevisionSnapshot) -> Self {
        Self::new(
            Arc::clone(&revision.snapshot),
            Arc::clone(&revision.model),
            revision.culture(),
        )
        .with_now(revision.local_now())
    }

    /// This environment with `report`'s report-level measures added to
    /// their tables in the model (unchanged when it has none). A measure
    /// whose name is taken in the model, or whose table is not in it, is
    /// left out, so a visual using it fails as before. With `cache`, the
    /// model is built once per report and base model and keeps its `Arc`
    /// (render caches compare models by pointer).
    #[must_use]
    pub fn for_report(mut self, report: &Report, cache: Option<&ReportModels>) -> Self {
        if report.measures.is_empty() {
            return self;
        }
        let merged = match cache {
            Some(cache) => cache.get(&self.model, &report.measures),
            None => with_report_measures(&self.model, &report.measures).map(Arc::new),
        };
        if let Some(model) = merged {
            self.model = model;
        }
        self
    }

    /// A [`FilterBuilder`] on this model and snapshot.
    pub fn builder(&self) -> FilterBuilder<'_> {
        FilterBuilder::new(&self.model, &self.snapshot).with_now(self.now)
    }

    /// See [`query_visual`].
    ///
    /// # Errors
    /// [`VisualQueryError`] when the visual cannot be evaluated.
    pub fn query_visual(
        &self,
        report: &Report,
        page: &Page,
        visual: &Visual,
        state: &InteractionState,
        limits: &QueryLimits,
    ) -> Result<DataView, VisualQueryError> {
        self.query_visual_with_base(report, page, visual, state, limits, None)
    }

    fn query_visual_with_base(
        &self,
        report: &Report,
        page: &Page,
        visual: &Visual,
        state: &InteractionState,
        limits: &QueryLimits,
        page_base: Option<&context::PageFilterBase>,
    ) -> Result<DataView, VisualQueryError> {
        let sorted = match state.sort.get(&visual.name) {
            Some(sort) if *sort != visual.sort => {
                let mut sorted = visual.clone();
                sorted.sort.clone_from(sort);
                std::borrow::Cow::Owned(sorted)
            }
            _ => std::borrow::Cow::Borrowed(visual),
        };
        let drilled = drill::drilled_visual(&sorted, state);
        let mut data =
            exec::run_visual_with_base(self, report, page, &drilled, state, limits, page_base)?;
        self.query_legend(report, page, &drilled, state, limits, page_base, &mut data);
        self.bind_properties(report, page, visual, state, limits, page_base, &mut data);
        Ok(data)
    }

    /// See [`query_page`].
    pub fn query_page(
        &self,
        report: &Report,
        page: &Page,
        state: &InteractionState,
        limits: &QueryLimits,
    ) -> Vec<(String, Result<DataView, VisualQueryError>)> {
        let page_base = context::page_filter_base(self, report, page, state);
        page.visuals
            .iter()
            .map(|v| {
                (
                    v.name.clone(),
                    self.query_visual_with_base(report, page, v, state, limits, Some(&page_base)),
                )
            })
            .collect()
    }

    /// See [`page_filter_context`].
    pub fn page_filter_context(
        &self,
        report: &Report,
        page: &Page,
        visual: &Visual,
        state: &InteractionState,
    ) -> (FilterContext, Vec<QueryWarning>) {
        let f = context::visual_filters(self, report, page, visual, state, &QueryLimits::default());
        let mut warnings = f.warnings;
        if !f.value_conditions.is_empty() {
            warnings.push(QueryWarning::new(
                WarningScope::Visual,
                "measure filters apply to the visual's rows and are not part of the filter context",
            ));
        }
        (f.context, warnings)
    }

    /// An evaluation context with `filter` as the filter context.
    pub fn eval_context(&self, filter: &FilterContext, limits: &QueryLimits) -> EvalContext {
        EvalContext::new(Arc::clone(&self.snapshot), Arc::clone(&self.model))
            .with_filter(filter.clone())
            .with_culture(self.culture.clone())
            .with_cancellation_token(limits.cancel.clone())
    }

    /// Rows of `SUMMARIZECOLUMNS(group…, "v0", values[0], …)` (or `ROW`
    /// without groups) in `filter`: group values, then values.
    pub(crate) fn summarize(
        &self,
        filter: &FilterContext,
        group: &[&Col],
        values: &[&str],
        limits: &QueryLimits,
    ) -> Result<Vec<Vec<Value>>, DaxError> {
        self.rows(filter, &exec::summarize_dax(group, values), limits)
    }

    /// Rows of the first table of DAX `query` in `filter`.
    pub(crate) fn rows(
        &self,
        filter: &FilterContext,
        query: &str,
        limits: &QueryLimits,
    ) -> Result<Vec<Vec<Value>>, DaxError> {
        let tables = self.eval_context(filter, limits).evaluate_query(query)?;
        Ok(tables
            .first()
            .map(pbi_dax::VirtualTable::rows)
            .unwrap_or_default())
    }
}

/// Evaluates one visual: its projections under the report, page and visual
/// filters, the other slicers' selections and the cross-filter from the
/// selected visual (see the module docs for the role mapping).
///
/// # Errors
/// [`VisualQueryError`] when a field is missing from the model or a
/// measure cannot be evaluated (with its DAX text), or on cancellation.
pub fn query_visual(
    session: &Session,
    report: &Report,
    page: &Page,
    visual: &Visual,
    state: &InteractionState,
    limits: &QueryLimits,
) -> Result<DataView, VisualQueryError> {
    QueryEnv::from_session(session).query_visual(report, page, visual, state, limits)
}

/// Evaluates every visual of `page` on one engine snapshot, in page order.
pub fn query_page(
    session: &Session,
    report: &Report,
    page: &Page,
    state: &InteractionState,
    limits: &QueryLimits,
) -> Vec<(String, Result<DataView, VisualQueryError>)> {
    QueryEnv::from_session(session).query_page(report, page, state, limits)
}

/// The filter context `visual` is evaluated in: report + page + visual
/// filters, other slicers' selections and the cross-filter, per
/// `visualInteractions`, with Top N filters resolved. Warnings list what
/// was not applied (measure filters apply to rows and are not part of the
/// context).
pub fn page_filter_context(
    report: &Report,
    page: &Page,
    visual: &Visual,
    state: &InteractionState,
    session: &Session,
) -> (FilterContext, Vec<QueryWarning>) {
    QueryEnv::from_session(session).page_filter_context(report, page, visual, state)
}
