//! `model.measure.kpi.get` and `model.measure.kpi.set`: a measure's KPI
//! (TOM `KPI`): the measure is the value, compared with a target, scored by
//! a status expression (-1, 0, 1) shown with a status graphic, and
//! optionally a trend.
//!
//! Power BI Desktop reads KPIs (they come from Analysis Services and
//! Visual Studio models) but has no KPI editor; DashCraft's follows Visual
//! Studio's KPI dialog: a target (a measure or an absolute value), two
//! thresholds of the value-to-target ratio and a status graphic.

use pbi_model::names::dax_measure_ref;
use pbi_model::{CommandGroup, Kpi, ObjectId, ObjectPath, SetMeasureProperties};
use pbi_session::{Session, dax_syntax_error};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::edit::{DocumentEditOut, MeasureEditOut, measure_names, measure_target};
use super::{BASE, SINCE_0_6_0, doc};
use crate::command::{Category, Command, CommandMeta};
use crate::ctx::Ctx;
use crate::error::OpError;
use crate::resolve;
use crate::workspace::Workspace;

/// The status graphic of a new KPI.
pub const DEFAULT_STATUS_GRAPHIC: &str = "Three Circles Colored";

/// The trend graphic of a new KPI trend.
pub const DEFAULT_TREND_GRAPHIC: &str = "Standard Arrow";

/// Status graphics of Analysis Services' KPI dialog (any other name is
/// kept as given).
pub const STATUS_GRAPHICS: &[&str] = &[
    "Three Circles Colored",
    "Three Symbols Circled Colored",
    "Three Symbols Uncircled Colored",
    "Three Flags Colored",
    "Three Signs Colored",
    "Three Stars Colored",
    "Three Triangles Colored",
    "Four Bars Colored",
    "Five Bars Colored",
    "Five Boxes Colored",
    "Traffic Light",
    "Traffic Light - Single",
    "Road Signs",
    "Shapes",
    "Smiley Face",
    "Gauge - Ascending",
    "Thermometer",
    "Cylinder",
];

/// Which side of the thresholds is good.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum KpiDirection {
    /// Below the low threshold is bad (-1), from the high one good (1).
    HigherIsBetter,
    /// Below the low threshold is good (1), from the high one bad (-1).
    LowerIsBetter,
}

/// The KPI's target: exactly one of `measure`, `value` and `expression`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KpiTargetParam {
    /// A measure of the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measure: Option<String>,
    /// An absolute value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    /// A DAX expression.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expression: Option<String>,
}

/// The KPI's status: a DAX `expression` returning -1, 0 or 1, or
/// `thresholds` that DashCraft writes the expression of.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KpiStatusParam {
    /// The status graphic (`Three Circles Colored` when absent;
    /// `model.measure.kpi.get` lists the known ones).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graphic: Option<String>,
    /// DAX returning -1 (bad), 0 (neutral) or 1 (good).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expression: Option<String>,
    /// `[low, high]`: the value-to-target ratio (the value itself without a
    /// target) below `low` scores one end, from `high` the other.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thresholds: Option<[f64; 2]>,
    /// Which side of the thresholds is good (`higherIsBetter` when absent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<KpiDirection>,
}

/// The KPI's trend.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KpiTrendParam {
    /// The trend graphic (`Standard Arrow` when absent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graphic: Option<String>,
    /// DAX returning -1, 0 or 1.
    pub expression: String,
}

/// A KPI's thresholds, read back from a status expression DashCraft wrote.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct KpiThresholdsOut {
    pub low: f64,
    pub high: f64,
    pub direction: KpiDirection,
}

/// A measure's KPI.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct KpiOut {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// DAX of the target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_expression: Option<String>,
    /// The target's measure when the target is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_measure: Option<String>,
    /// The target's value when the target is a number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_value: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_format_string: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_expression: Option<String>,
    /// The thresholds when the status expression is the one DashCraft
    /// writes for them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_thresholds: Option<KpiThresholdsOut>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_graphic: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trend_expression: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trend_graphic: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trend_description: Option<String>,
}

/// A number as DAX writes it: whole numbers without a decimal point.
fn dax_number(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{value:.0}")
    } else {
        format!("{value}")
    }
}

/// The status expression of `thresholds`: the measure's ratio to the
/// target (its value without one) scored -1, 0, 1, like Visual Studio's KPI
/// dialog writes it.
fn status_expression(
    measure: &str,
    target: Option<&str>,
    [low, high]: [f64; 2],
    direction: KpiDirection,
) -> String {
    let value = dax_measure_ref(measure);
    let (name, definition) = match target {
        Some(t) => ("_ratio", format!("DIVIDE({value}, {})", t.trim())),
        None => ("_value", value),
    };
    let (below, above) = match direction {
        KpiDirection::HigherIsBetter => (-1, 1),
        KpiDirection::LowerIsBetter => (1, -1),
    };
    format!(
        "VAR {name} = {definition}\nRETURN\n    IF(ISBLANK({name}), BLANK(), IF({name} < {}, {below}, IF({name} < {}, 0, {above})))",
        dax_number(low),
        dax_number(high),
    )
}

/// The thresholds of a status expression [`status_expression`] wrote.
fn thresholds_of(kpi: &Kpi, measure: &str) -> Option<KpiThresholdsOut> {
    let expression = kpi.status_expression.as_deref()?.replace("\r\n", "\n");
    let mut numbers = expression.split(" < ").skip(1).filter_map(|rest| {
        let end = rest.find(',')?;
        rest.get(..end)?.trim().parse::<f64>().ok()
    });
    let (low, high) = (numbers.next()?, numbers.next()?);
    [KpiDirection::HigherIsBetter, KpiDirection::LowerIsBetter]
        .into_iter()
        .find(|&d| {
            status_expression(measure, kpi.target_expression.as_deref(), [low, high], d).trim()
                == expression.trim()
        })
        .map(|direction| KpiThresholdsOut {
            low,
            high,
            direction,
        })
}

/// `name` when `expression` is just a reference to a measure of the model.
fn target_measure(session: &Session, expression: &str) -> Option<String> {
    let inner = expression.trim().strip_prefix('[')?.strip_suffix(']')?;
    if inner.replace("]]", "").contains(']') {
        return None;
    }
    let name = inner.replace("]]", "]");
    let document = session.document();
    let (_, m) = document.model.as_ref()?.find_measure(&name)?;
    Some(m.name.clone())
}

fn kpi_out(session: &Session, kpi: &Kpi, measure: &str) -> KpiOut {
    let target = kpi.target_expression.as_deref();
    KpiOut {
        description: kpi.description.clone(),
        target_expression: kpi.target_expression.clone(),
        target_measure: target.and_then(|t| target_measure(session, t)),
        target_value: target
            .and_then(|t| t.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite()),
        target_format_string: kpi.target_format_string.clone(),
        target_description: kpi.target_description.clone(),
        status_expression: kpi.status_expression.clone(),
        status_thresholds: thresholds_of(kpi, measure),
        status_graphic: kpi.status_graphic.clone(),
        status_description: kpi.status_description.clone(),
        trend_expression: kpi.trend_expression.clone(),
        trend_graphic: kpi.trend_graphic.clone(),
        trend_description: kpi.trend_description.clone(),
    }
}

/// The KPI of measure `id` and the measure's name.
fn measure_kpi(session: &Session, id: ObjectId) -> Result<(Option<Kpi>, String), OpError> {
    let missing = || OpError::not_found(format!("no measure with id {}", id.get()));
    let document = session.document();
    let Some(ObjectPath::Measure { table, measure }) = document.locate(id) else {
        return Err(missing());
    };
    let m = document
        .model
        .as_ref()
        .and_then(|model| model.tables.get(table)?.measures.get(measure))
        .ok_or_else(missing)?;
    Ok((m.kpi(), m.name.clone()))
}

/// Parameters naming a measure.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KpiGetParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The measure's id (instead of `table` and `measure`).
    #[serde(default)]
    pub measure_id: Option<u64>,
    /// The measure's table.
    #[serde(default)]
    pub table: Option<String>,
    /// The measure's name.
    #[serde(default)]
    pub measure: Option<String>,
}

/// Result of `model.measure.kpi.get`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct KpiGetOut {
    pub measure_id: u64,
    pub table: String,
    pub name: String,
    /// The KPI (absent when the measure has none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kpi: Option<KpiOut>,
    /// The known status graphics.
    pub status_graphics: Vec<String>,
}

/// `model.measure.kpi.get`.
#[derive(Debug)]
pub struct ModelMeasureKpiGet;

impl Command for ModelMeasureKpiGet {
    type Params = KpiGetParams;
    type Output = KpiGetOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.measure.kpi.get",
            title: "Get a measure's KPI",
            summary: "A measure's KPI: target, status (expression, thresholds, graphic) and trend.",
            category: Category::Inspect,
            since: SINCE_0_6_0,
            examples: &[(
                "KPI of a measure",
                r#"{"docId": "d1", "table": "Orders", "measure": "Total Sales"}"#,
            )],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, _: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        let session = entry.session();
        let id = measure_target(
            session,
            params.measure_id,
            params.table.as_deref(),
            params.measure.as_deref(),
        )?;
        let (kpi, name) = measure_kpi(session, id)?;
        let (table, name) = measure_names(session, id).unwrap_or((String::new(), name));
        Ok(KpiGetOut {
            measure_id: id.get(),
            kpi: kpi.map(|k| kpi_out(session, &k, &name)),
            table,
            name,
            status_graphics: STATUS_GRAPHICS.iter().map(|&g| g.to_owned()).collect(),
        })
    }
}

/// `model.measure.kpi.set`.
#[derive(Debug)]
pub struct ModelMeasureKpiSet;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KpiSetParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The measure's id (instead of `table` and `measure`).
    #[serde(default)]
    pub measure_id: Option<u64>,
    /// The measure's table.
    #[serde(default)]
    pub table: Option<String>,
    /// The measure's name.
    #[serde(default)]
    pub measure: Option<String>,
    /// Remove the KPI (no other parameter).
    #[serde(default)]
    pub remove: bool,
    #[serde(default)]
    pub target: Option<KpiTargetParam>,
    /// The target's format string.
    #[serde(default)]
    pub target_format_string: Option<String>,
    #[serde(default)]
    pub status: Option<KpiStatusParam>,
    #[serde(default)]
    pub trend: Option<KpiTrendParam>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub target_description: Option<String>,
    #[serde(default)]
    pub status_description: Option<String>,
    #[serde(default)]
    pub trend_description: Option<String>,
}

/// Result of `model.measure.kpi.set`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct KpiSetOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    pub measure_id: u64,
    pub table: String,
    pub name: String,
    /// The KPI after the edit (absent when removed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kpi: Option<KpiOut>,
    /// Problems that do not stop the edit (DAX that does not parse).
    pub warnings: Vec<String>,
}

fn non_empty(text: Option<String>) -> Option<String> {
    text.filter(|t| !t.trim().is_empty())
}

fn check_dax(what: &str, expression: &str, warnings: &mut Vec<String>) -> Result<(), OpError> {
    if expression.trim().is_empty() {
        return Err(OpError::invalid_params(format!("the {what} is empty")));
    }
    if let Some(err) = dax_syntax_error(expression) {
        warnings.push(format!("the {what} does not parse ({err})"));
    }
    Ok(())
}

/// The DAX of `target`.
fn target_dax(
    session: &Session,
    target: KpiTargetParam,
    warnings: &mut Vec<String>,
) -> Result<String, OpError> {
    match (target.measure, target.value, target.expression) {
        (Some(name), None, None) => {
            let document = session.document();
            let (_, m) = document
                .model
                .as_ref()
                .and_then(|model| model.find_measure(&name))
                .ok_or_else(|| OpError::not_found(format!("no measure named '{name}'")))?;
            Ok(dax_measure_ref(&m.name))
        }
        (None, Some(value), None) if value.is_finite() => Ok(dax_number(value)),
        (None, Some(_), None) => Err(OpError::invalid_params("the target value is not finite")),
        (None, None, Some(expression)) => {
            check_dax("target expression", &expression, warnings)?;
            Ok(expression)
        }
        _ => Err(OpError::invalid_params(
            "give the target as one of measure, value and expression",
        )),
    }
}

/// The KPI `params` describe for measure `measure`.
fn new_kpi(
    session: &Session,
    measure: &str,
    params: KpiSetParams,
    warnings: &mut Vec<String>,
) -> Result<Kpi, OpError> {
    let target = params
        .target
        .map(|t| target_dax(session, t, warnings))
        .transpose()?;
    let mut kpi = Kpi {
        description: non_empty(params.description),
        target_description: non_empty(params.target_description),
        target_format_string: non_empty(params.target_format_string),
        status_description: non_empty(params.status_description),
        trend_description: non_empty(params.trend_description),
        ..Kpi::default()
    };
    if let Some(status) = params.status {
        let expression = match (status.expression, status.thresholds) {
            (Some(e), None) => {
                if status.direction.is_some() {
                    return Err(OpError::invalid_params(
                        "direction goes with thresholds, not with a status expression",
                    ));
                }
                check_dax("status expression", &e, warnings)?;
                e
            }
            (None, Some([low, high])) => {
                if !low.is_finite() || !high.is_finite() || low > high {
                    return Err(OpError::invalid_params(
                        "thresholds are two finite numbers, the low one first",
                    ));
                }
                status_expression(
                    measure,
                    target.as_deref(),
                    [low, high],
                    status.direction.unwrap_or(KpiDirection::HigherIsBetter),
                )
            }
            _ => {
                return Err(OpError::invalid_params(
                    "give the status as an expression or as thresholds",
                ));
            }
        };
        kpi.status_expression = Some(expression);
        kpi.status_graphic =
            Some(non_empty(status.graphic).unwrap_or_else(|| DEFAULT_STATUS_GRAPHIC.to_owned()));
    } else if kpi.status_description.is_some() {
        return Err(OpError::invalid_params("statusDescription needs a status"));
    }
    if let Some(trend) = params.trend {
        check_dax("trend expression", &trend.expression, warnings)?;
        kpi.trend_expression = Some(trend.expression);
        kpi.trend_graphic =
            Some(non_empty(trend.graphic).unwrap_or_else(|| DEFAULT_TREND_GRAPHIC.to_owned()));
    } else if kpi.trend_description.is_some() {
        return Err(OpError::invalid_params("trendDescription needs a trend"));
    }
    if target.is_none() && (kpi.target_format_string.is_some() || kpi.target_description.is_some())
    {
        return Err(OpError::invalid_params(
            "targetFormatString and targetDescription need a target",
        ));
    }
    kpi.target_expression = target;
    if kpi.target_expression.is_none()
        && kpi.status_expression.is_none()
        && kpi.trend_expression.is_none()
    {
        return Err(OpError::invalid_params(
            "give at least one of target, status and trend (or remove)",
        ));
    }
    Ok(kpi)
}

impl Command for ModelMeasureKpiSet {
    type Params = KpiSetParams;
    type Output = KpiSetOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.measure.kpi.set",
            title: "Set a measure's KPI",
            summary: "Sets (replaces) or removes a measure's KPI as one undoable edit: a target (a measure, a value or DAX), a status from thresholds of the value-to-target ratio or from DAX with its graphic, and a trend.",
            category: Category::Edit,
            mutates_document: true,
            since: SINCE_0_6_0,
            examples: &[
                (
                    "Status against a target measure",
                    r#"{"docId": "d1", "table": "Orders", "measure": "Total Sales", "target": {"measure": "Sales Target"}, "status": {"thresholds": [0.8, 1]}}"#,
                ),
                (
                    "Absolute target",
                    r#"{"docId": "d1", "measureId": 42, "target": {"value": 1000000}, "status": {"thresholds": [0.9, 1], "graphic": "Traffic Light"}}"#,
                ),
                (
                    "Remove the KPI",
                    r#"{"docId": "d1", "measureId": 42, "remove": true}"#,
                ),
            ],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        let session = entry.session();
        let id = measure_target(
            session,
            params.measure_id,
            params.table.as_deref(),
            params.measure.as_deref(),
        )?;
        let (current, name) = measure_kpi(session, id)?;
        let mut warnings = Vec::new();
        let kpi = if params.remove {
            let others = params.target.is_some()
                || params.target_format_string.is_some()
                || params.status.is_some()
                || params.trend.is_some()
                || params.description.is_some()
                || params.target_description.is_some()
                || params.status_description.is_some()
                || params.trend_description.is_some();
            if others {
                return Err(OpError::invalid_params(
                    "remove takes no other KPI parameter",
                ));
            }
            if current.is_none() {
                return Err(OpError::invalid_params(format!(
                    "measure '{name}' has no KPI"
                )));
            }
            None
        } else {
            Some(new_kpi(session, &name, params, &mut warnings)?)
        };
        let label = format!(
            "{} the KPI of measure '{name}'",
            if kpi.is_some() { "Change" } else { "Remove" }
        );
        let command = CommandGroup::new(label).with(SetMeasureProperties {
            measure: id,
            kpi: Some(kpi),
            ..SetMeasureProperties::default()
        });
        let result = session.execute_document_command(command).await?;
        let (kpi, _) = measure_kpi(session, id)?;
        let edit = MeasureEditOut::new(
            DocumentEditOut::committed(ctx, &entry, &result),
            id,
            measure_names(session, id).unwrap_or_default(),
            Vec::new(),
        );
        Ok(KpiSetOut {
            changed: edit.changed,
            revision: edit.revision,
            dirty: edit.dirty,
            changed_object_ids: edit.changed_object_ids,
            measure_id: edit.measure_id,
            kpi: kpi.map(|k| kpi_out(session, &k, &edit.name)),
            table: edit.table,
            name: edit.name,
            warnings,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thresholds_read_back_from_the_status_expression_they_write() {
        for direction in [KpiDirection::HigherIsBetter, KpiDirection::LowerIsBetter] {
            for target in [Some("[Sales Target]"), Some("1000"), None] {
                let kpi = Kpi {
                    target_expression: target.map(str::to_owned),
                    status_expression: Some(status_expression(
                        "Total Sales",
                        target,
                        [0.8, 1.0],
                        direction,
                    )),
                    ..Kpi::default()
                };
                assert_eq!(
                    thresholds_of(&kpi, "Total Sales"),
                    Some(KpiThresholdsOut {
                        low: 0.8,
                        high: 1.0,
                        direction
                    })
                );
            }
        }
        let edited = Kpi {
            status_expression: Some("IF([Total Sales] < 5, -1, 1)".to_owned()),
            ..Kpi::default()
        };
        assert_eq!(thresholds_of(&edited, "Total Sales"), None);
    }
}
