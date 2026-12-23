//! Field-well specifications and binding invariants per Power BI visual type.

use std::collections::HashMap;

use crate::command::CommandError;
use crate::document::Document;
use crate::names::names_eq;
use crate::query::FieldExpr;
use crate::report::{Projection, Visual, VisualKind};

/// Capability and cardinality constraints of one data role on a visual type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WellSpec {
    pub role: &'static str,
    pub display_name: &'static str,
    pub max_fields: usize,
    pub accepts_measures: bool,
}

const fn well(
    role: &'static str,
    display_name: &'static str,
    max_fields: usize,
    accepts_measures: bool,
) -> WellSpec {
    WellSpec {
        role,
        display_name,
        max_fields,
        accepts_measures,
    }
}

const CARTESIAN_WELLS: &[WellSpec] = &[
    well("Category", "Axis", 16, false),
    well("Series", "Legend", 1, false),
    well("Y", "Values", 32, true),
];

const COMBO_WELLS: &[WellSpec] = &[
    well("Category", "Shared axis", 16, false),
    well("Series", "Column legend", 1, false),
    well("Y", "Column values", 32, true),
    well("Y2", "Line values", 32, true),
];

const PIE_WELLS: &[WellSpec] = &[
    well("Category", "Legend", 16, false),
    well("Y", "Values", 16, true),
];

const TREEMAP_WELLS: &[WellSpec] = &[
    well("Group", "Category", 16, false),
    well("Details", "Details", 16, false),
    well("Values", "Values", 16, true),
];

const SCATTER_WELLS: &[WellSpec] = &[
    well("Category", "Values", 16, false),
    well("Series", "Legend", 1, false),
    well("X", "X Axis", 1, true),
    well("Y", "Y Axis", 1, true),
    well("Size", "Size", 1, true),
];

const GAUGE_WELLS: &[WellSpec] = &[
    well("Y", "Value", 1, true),
    well("MinValue", "Minimum value", 1, true),
    well("MaxValue", "Maximum value", 1, true),
    well("TargetValue", "Target value", 1, true),
];

const KPI_WELLS: &[WellSpec] = &[
    well("Indicator", "Value", 1, true),
    well("TrendLine", "Trend axis", 1, false),
    well("Goal", "Target", 1, true),
];

const MAP_WELLS: &[WellSpec] = &[
    well("Category", "Location", 16, false),
    well("Series", "Legend", 1, false),
    well("Size", "Bubble size", 1, true),
    well("Y", "Values", 16, true),
];

const MATRIX_WELLS: &[WellSpec] = &[
    well("Rows", "Rows", 16, false),
    well("Columns", "Columns", 16, false),
    well("Values", "Values", 64, true),
];

const CARD_WELLS: &[WellSpec] = &[well("Values", "Fields", 1, true)];
const NEW_CARD_WELLS: &[WellSpec] = &[well("Data", "Data", 16, true)];
const MULTI_CARD_WELLS: &[WellSpec] = &[well("Values", "Fields", 32, true)];
const SLICER_WELLS: &[WellSpec] = &[well("Values", "Field", 1, false)];
const TABLE_WELLS: &[WellSpec] = &[well("Values", "Columns", 64, true)];
const DEFAULT_WELLS: &[WellSpec] = &[well("Values", "Values", 64, true)];
const NO_WELLS: &[WellSpec] = &[];

/// Data roles accepted by `visual_type` in display order.
pub fn wells_for_visual_type(visual_type: &str) -> &'static [WellSpec] {
    known_wells(visual_type).unwrap_or(DEFAULT_WELLS)
}

/// The wells of a visual type DashCraft knows, `None` for other types.
fn known_wells(visual_type: &str) -> Option<&'static [WellSpec]> {
    Some(match visual_type {
        "barChart"
        | "columnChart"
        | "clusteredBarChart"
        | "clusteredColumnChart"
        | "hundredPercentStackedBarChart"
        | "hundredPercentStackedColumnChart"
        | "lineChart"
        | "areaChart"
        | "stackedAreaChart"
        | "hundredPercentStackedAreaChart"
        | "ribbonChart" => CARTESIAN_WELLS,
        "lineStackedColumnComboChart" | "lineClusteredColumnComboChart" => COMBO_WELLS,
        "pieChart" | "donutChart" | "funnel" | "waterfallChart" => PIE_WELLS,
        "treemap" => TREEMAP_WELLS,
        "scatterChart" => SCATTER_WELLS,
        "gauge" => GAUGE_WELLS,
        "kpi" => KPI_WELLS,
        "card" => CARD_WELLS,
        "cardVisual" => NEW_CARD_WELLS,
        "multiRowCard" => MULTI_CARD_WELLS,
        "slicer" | "advancedSlicerVisual" | "listSlicer" | "textSlicer" => SLICER_WELLS,
        "tableEx" | "table" => TABLE_WELLS,
        "pivotTable" | "matrix" => MATRIX_WELLS,
        "map" | "filledMap" | "shapeMap" | "azureMap" => MAP_WELLS,
        "" | "textbox" | "image" | "shape" | "basicShape" | "actionButton"
        | "bookmarkNavigator" | "pageNavigator" | "group" => NO_WELLS,
        _ => return None,
    })
}

/// Well metadata for `role` on `visual_type`.
pub fn well_spec(visual_type: &str, role: &str) -> Option<&'static WellSpec> {
    wells_for_visual_type(visual_type)
        .iter()
        .find(|w| w.role == role)
}

/// Whether a column bound to `role` on `visual_type` is summarized (an
/// implicit measure, such as the Sum of a numeric column in a chart's
/// values). Table and multi-row card values group columns instead, and
/// visual types without a known well list are not judged.
pub fn well_summarizes_columns(visual_type: &str, role: &str) -> bool {
    if matches!(visual_type, "tableEx" | "table" | "multiRowCard")
        || known_wells(visual_type).is_none()
    {
        return false;
    }
    well_spec(visual_type, role).is_some_and(|w| w.accepts_measures)
}

/// True when `Series` (Legend) and multiple `Y` values cannot coexist.
pub fn has_series_y_exclusion(visual_type: &str) -> bool {
    matches!(
        visual_type,
        "barChart"
            | "columnChart"
            | "clusteredBarChart"
            | "clusteredColumnChart"
            | "hundredPercentStackedBarChart"
            | "hundredPercentStackedColumnChart"
            | "lineChart"
            | "areaChart"
            | "stackedAreaChart"
            | "hundredPercentStackedAreaChart"
            | "ribbonChart"
            | "lineStackedColumnComboChart"
            | "lineClusteredColumnComboChart"
    )
}

/// Resolves `field` (preserving any `Aggregation` wrapper) against the
/// semantic model and `report`'s report-level measures, returning the
/// canonical spelling and whether the field is a measure.
pub fn resolve_field_in_document(
    doc: &Document,
    report_index: usize,
    field: &FieldExpr,
) -> Option<(FieldExpr, bool)> {
    let base = match field.base() {
        FieldExpr::Column { entity, property } => {
            let model = doc.model.as_ref()?;
            let t = model.table(entity)?;
            let c = t.column(property)?;
            FieldExpr::column(&t.name, &c.name)
        }
        FieldExpr::Measure { entity, property } => {
            let model_hit = doc.model.as_ref().and_then(|m| {
                if entity.is_empty() {
                    m.tables
                        .iter()
                        .find_map(|t| t.measure(property).map(|meas| (t, meas)))
                } else {
                    m.table(entity)
                        .and_then(|t| t.measure(property).map(|meas| (t, meas)))
                }
            });
            if let Some((t, meas)) = model_hit {
                FieldExpr::measure(&t.name, &meas.name)
            } else {
                let meas = doc.reports.get(report_index)?.measure(property)?;
                if !entity.is_empty() && !names_eq(&meas.table, entity) {
                    return None;
                }
                FieldExpr::measure(&meas.table, &meas.name)
            }
        }
        _ => return None,
    };
    let is_measure = base.is_measure();
    let canonical = match field {
        FieldExpr::Aggregation { function, .. } => FieldExpr::aggregation(base, *function),
        _ => base,
    };
    Some((canonical, is_measure))
}

/// Builds a projection record for `role` and canonical `field`.
pub fn make_projection(role: impl Into<String>, field: FieldExpr) -> Projection {
    let query_ref = field.query_ref().unwrap_or_default();
    let native_query_ref = field.property().map(str::to_owned);
    Projection {
        role: role.into(),
        field,
        query_ref,
        native_query_ref,
        ..Projection::default()
    }
}

/// Adds `projection` to `role`, enforcing well existence, measure rules,
/// duplicate guards, capacity limits, single-slot replacement, `Series` vs
/// multi-`Y` mutual exclusion, and sort pruning.
pub fn add_projection(
    visual: &mut Visual,
    role: &str,
    projection: Projection,
    index: Option<usize>,
) -> Result<(), CommandError> {
    if visual.kind == VisualKind::Group {
        return Err(CommandError::Rejected(
            "visual groups do not have field wells".into(),
        ));
    }
    let spec = well_spec(&visual.visual_type, role).ok_or_else(|| {
        CommandError::Rejected(format!(
            "visual type '{}' has no '{role}' well",
            visual.visual_type
        ))
    })?;
    if projection.field.is_measure() && !spec.accepts_measures {
        return Err(CommandError::Rejected(format!(
            "the '{}' well takes columns, not measures",
            spec.role
        )));
    }
    let count = visual.projections_for(spec.role).count();
    if spec.max_fields <= 1 {
        if index.is_some_and(|i| i > 0) {
            return Err(CommandError::Rejected(format!(
                "`index` must be 0 for single-field well '{}'",
                spec.role
            )));
        }
        if let Some(pos) = visual.projections.iter().position(|p| p.role == spec.role) {
            visual.projections[pos] = projection;
        } else {
            visual.projections.push(projection);
        }
    } else {
        if !spec.accepts_measures
            && visual
                .projections_for(spec.role)
                .any(|p| p.field == projection.field)
        {
            return Err(CommandError::Rejected(format!(
                "that field is already in the '{}' well",
                spec.role
            )));
        }
        if count >= spec.max_fields {
            return Err(CommandError::Rejected(format!(
                "the '{}' well takes at most {} fields",
                spec.role, spec.max_fields
            )));
        }
        let at = index.unwrap_or(count);
        if at > count {
            return Err(CommandError::Rejected(format!(
                "`index` must be from 0 to {count}"
            )));
        }
        let pos = insert_position(&visual.projections, spec.role, at);
        visual.projections.insert(pos, projection);
    }

    if has_series_y_exclusion(&visual.visual_type) {
        if spec.role == "Series" {
            let mut kept_y = false;
            visual
                .projections
                .retain(|p| p.role != "Y" || !std::mem::replace(&mut kept_y, true));
        } else if spec.role == "Y" && visual.projections_for("Y").count() > 1 {
            visual.projections.retain(|p| p.role != "Series");
        }
    }
    prune_sort(visual);
    Ok(())
}

/// Removes the `index`-th projection from `role`, pruning stale sorts.
pub fn remove_projection(
    visual: &mut Visual,
    role: &str,
    index: usize,
) -> Result<Projection, CommandError> {
    let pos = position_in_role(&visual.projections, role, index).ok_or_else(|| {
        CommandError::Rejected(format!("no field at index {index} in the '{role}' well"))
    })?;
    let removed = visual.projections.remove(pos);
    prune_sort(visual);
    Ok(removed)
}

/// Moves `role[index]` into `to_role` (defaulting to `role`) at `to_index`,
/// preserving any sort on the moved field unless well rules evict it.
pub fn move_projection(
    visual: &mut Visual,
    role: &str,
    index: usize,
    to_role: Option<&str>,
    to_index: Option<usize>,
) -> Result<(), CommandError> {
    let pos = position_in_role(&visual.projections, role, index).ok_or_else(|| {
        CommandError::Rejected(format!("no field at index {index} in the '{role}' well"))
    })?;
    let mut item = visual.projections.remove(pos);
    let target = to_role.unwrap_or(role);
    let saved_sort = std::mem::take(&mut visual.sort);
    target.clone_into(&mut item.role);
    add_projection(visual, target, item, to_index)?;
    visual.sort = saved_sort;
    prune_sort(visual);
    Ok(())
}

/// Changes `visual.visual_type`, dropping unsupported wells, excess fields,
/// conflicting `Series`/multi-`Y` entries, and unprojected sorts.
pub fn change_visual_type(visual: &mut Visual, visual_type: &str) -> Result<(), CommandError> {
    if visual.kind == VisualKind::Group {
        return Err(CommandError::Rejected(
            "cannot change the visualType of a visual group".into(),
        ));
    }
    if visual_type.trim().is_empty() {
        return Err(CommandError::InvalidName(visual_type.to_owned()));
    }
    visual.visual_type = visual_type.to_owned();
    let mut counts: HashMap<&str, usize> = HashMap::new();
    visual.projections.retain(|p| {
        let Some(spec) = well_spec(visual_type, &p.role) else {
            return false;
        };
        let n = counts.entry(spec.role).or_insert(0);
        if *n >= spec.max_fields {
            return false;
        }
        *n += 1;
        true
    });
    if has_series_y_exclusion(visual_type) && visual.projections_for("Series").count() > 0 {
        let mut kept_y = false;
        visual
            .projections
            .retain(|p| p.role != "Y" || !std::mem::replace(&mut kept_y, true));
    }
    prune_sort(visual);
    Ok(())
}

fn position_in_role(projections: &[Projection], role: &str, index: usize) -> Option<usize> {
    projections
        .iter()
        .enumerate()
        .filter(|(_, p)| p.role == role)
        .nth(index)
        .map(|(i, _)| i)
}

fn insert_position(projections: &[Projection], role: &str, role_index: usize) -> usize {
    if let Some(pos) = position_in_role(projections, role, role_index) {
        return pos;
    }
    projections
        .iter()
        .rposition(|p| p.role == role)
        .map_or(projections.len(), |last| last + 1)
}

fn prune_sort(visual: &mut Visual) {
    visual
        .sort
        .retain(|s| visual.projections.iter().any(|p| p.field == s.field));
}
