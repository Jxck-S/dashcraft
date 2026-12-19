//! Numeric range ("what-if") parameters (M11.3): `model.whatIf.create`,
//! `.update` and `.get`; `model.table.delete` deletes one.
//!
//! A what-if parameter is a calculated table of evenly spaced numbers
//! (`GENERATESERIES`) and a measure returning the selected one
//! (`SELECTEDVALUE`), in Power BI Desktop's shape (see
//! [`pbi_core::what_if`]). Creating one can also add a single value slider
//! on it to a report page, in the same undo step.

use pbi_core::what_if::{
    self, DESKTOP_VALUE_LIMIT, WhatIfDataType, WhatIfDefinition, WhatIfParameter, what_if_table,
};
use pbi_model::report_wells::{add_projection, make_projection};
use pbi_model::{
    AddVisual, CommandGroup, CreateMeasure, CreateTable, DataType, FieldExpr, ObjectId, ObjectPath,
    Position, ReplaceObjects, SetDescription, Snapshot, Table, Visual, names_eq,
};
use pbi_session::Session;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::edit::{DocumentEditOut, table_target};
use super::{BASE, SINCE_0_7_0, doc, loaded_doc};
use crate::canvas::{RangeBound, single_value_condition};
use crate::command::{Category, Command, CommandMeta};
use crate::ctx::Ctx;
use crate::dto::RecalculatedOut;
use crate::error::OpError;
use crate::resolve;
use crate::workspace::{DocEntry, Workspace};

/// The name of a new parameter when none is given (numbered when taken, as
/// Power BI Desktop does).
const DEFAULT_NAME: &str = "Parameter";
/// The slider's size on the page (Desktop's default slicer size is not
/// verified).
const SLICER_SIZE: (f64, f64) = (240.0, 100.0);
/// Its distance from the page's top left corner.
const SLICER_OFFSET: f64 = 20.0;

/// The data type of a what-if parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum WhatIfDataTypeArg {
    /// Whole number.
    #[default]
    Whole,
    /// Decimal number.
    Decimal,
    /// Fixed decimal number (at most four decimals).
    Fixed,
}

impl From<WhatIfDataTypeArg> for WhatIfDataType {
    fn from(arg: WhatIfDataTypeArg) -> Self {
        match arg {
            WhatIfDataTypeArg::Whole => Self::Whole,
            WhatIfDataTypeArg::Decimal => Self::Decimal,
            WhatIfDataTypeArg::Fixed => Self::Fixed,
        }
    }
}

impl From<WhatIfDataType> for WhatIfDataTypeArg {
    fn from(t: WhatIfDataType) -> Self {
        match t {
            WhatIfDataType::Whole => Self::Whole,
            WhatIfDataType::Decimal => Self::Decimal,
            WhatIfDataType::Fixed => Self::Fixed,
        }
    }
}

/// A what-if parameter: its table, column, measure and range.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WhatIfOut {
    pub table_id: u64,
    /// The table's name.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The value column (the one to put on a slicer).
    pub column: String,
    /// The measure returning the selected value (absent when the model has
    /// none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measure: Option<String>,
    /// The measure's home table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measure_table: Option<String>,
    pub data_type: WhatIfDataTypeArg,
    pub minimum: f64,
    pub maximum: f64,
    pub increment: f64,
    /// The measure's value when no single value is selected (absent: blank).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<f64>,
    /// How many values the table holds.
    pub value_count: u64,
}

/// The slicer a create added.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WhatIfSlicerOut {
    /// The report's name.
    pub report: String,
    /// The page's name.
    pub page: String,
    /// The slicer's name.
    pub visual: String,
}

/// Result of a what-if edit.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WhatIfEditOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    /// The calculated tables and columns the edit recomputed over the
    /// loaded data, in order (absent when none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recalculated: Vec<RecalculatedOut>,
    /// The parameter after the edit.
    pub parameter: WhatIfOut,
    /// The single value slider `model.whatIf.create` added.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slicer: Option<WhatIfSlicerOut>,
    /// Notes that did not stop the edit (more values than Power BI Desktop
    /// shows in a slicer); absent when none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// Table `id` and its what-if parameter.
fn parameter_of(session: &Session, id: ObjectId) -> Result<(Table, WhatIfParameter), OpError> {
    let document = session.document();
    let model = document
        .model
        .as_ref()
        .ok_or_else(|| OpError::no_document("the document has no semantic model"))?;
    let table = match document.locate(id) {
        Some(ObjectPath::Table { table }) => model.tables.get(table),
        _ => None,
    }
    .ok_or_else(|| OpError::not_found(format!("no table with id {}", id.get())))?
    .clone();
    let parameter = what_if::read(model, &table).map_err(|e| {
        OpError::invalid_params(format!(
            "table '{}' is not a what-if parameter: {e}",
            table.name
        ))
    })?;
    Ok((table, parameter))
}

fn parameter_out(table: &Table, parameter: WhatIfParameter) -> WhatIfOut {
    let def = parameter.definition;
    let (measure_table, measure) = parameter.measure.unzip();
    WhatIfOut {
        table_id: table.id.get(),
        name: table.name.clone(),
        description: table.description.clone(),
        column: parameter.column,
        measure,
        measure_table,
        data_type: def.data_type.into(),
        minimum: def.minimum,
        maximum: def.maximum,
        increment: def.increment,
        default: def.default,
        value_count: def.value_count() as u64,
    }
}

fn warnings(def: &WhatIfDefinition) -> Vec<String> {
    let count = def.value_count();
    if count > DESKTOP_VALUE_LIMIT as f64 {
        vec![format!(
            "the parameter has {count} values; Power BI Desktop shows at most {DESKTOP_VALUE_LIMIT} in a slicer and samples the rest evenly"
        )]
    } else {
        Vec::new()
    }
}

/// Runs `command` and reports parameter `name` after it.
async fn commit(
    entry: &DocEntry,
    ctx: &Ctx,
    name: &str,
    command: impl pbi_model::Command + 'static,
) -> Result<(DocumentEditOut, WhatIfOut), OpError> {
    let session = entry.session();
    let result = session.execute_document_command(command).await?;
    let edit = DocumentEditOut::committed(ctx, entry, &result);
    let id = session
        .document()
        .model
        .as_ref()
        .and_then(|m| m.table(name))
        .map(|t| t.id)
        .ok_or_else(|| OpError::internal("the what-if parameter's table is missing"))?;
    let (table, parameter) = parameter_of(session, id)?;
    Ok((edit, parameter_out(&table, parameter)))
}

fn edit_out(
    edit: DocumentEditOut,
    parameter: WhatIfOut,
    slicer: Option<WhatIfSlicerOut>,
    warnings: Vec<String>,
) -> WhatIfEditOut {
    WhatIfEditOut {
        changed: edit.changed,
        revision: edit.revision,
        dirty: edit.dirty,
        changed_object_ids: edit.changed_object_ids,
        recalculated: edit.recalculated,
        parameter,
        slicer,
        warnings,
    }
}

/// A single value slider on column `name` of table `name`, selecting
/// `default` when given.
fn slider(
    name: &str,
    visual_name: String,
    def: &WhatIfDefinition,
    position: Position,
    schema: Option<String>,
) -> Result<Visual, OpError> {
    let field = FieldExpr::column(name, name);
    let mut visual = Visual {
        id: ObjectId::UNASSIGNED,
        name: visual_name,
        schema,
        visual_type: "slicer".to_owned(),
        position,
        ..Visual::default()
    };
    add_projection(
        &mut visual,
        "Values",
        make_projection("Values", field.clone()),
        None,
    )
    .map_err(|e| OpError::internal(e.to_string()))?;
    let mut objects = json!({
        "data": [{"properties": {"mode": {"expr": {"Literal": {"Value": "'Single'"}}}}}]
    });
    let data_type: DataType = def.data_type.data_type();
    if let Some(condition) = single_value_condition(
        &field,
        Some(&data_type),
        def.default.map(RangeBound::Number),
    )? {
        let filter = pbi_render::query::filter_definition(&condition).map_err(OpError::internal)?;
        objects["general"] = json!([{"properties": {"filter": {"filter": filter}}}]);
    }
    visual.objects = objects;
    Ok(visual)
}

/// `model.whatIf.create`.
#[derive(Debug)]
pub struct ModelWhatIfCreate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateWhatIfParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The table name, not used by another table (default `Parameter`,
    /// numbered when taken); also the column's name. The measure is
    /// `<name> Value`.
    #[serde(default)]
    pub name: Option<String>,
    /// Whole (default), decimal or fixed decimal number.
    #[serde(default)]
    pub data_type: WhatIfDataTypeArg,
    /// The first value.
    pub minimum: f64,
    /// The last value (kept when the increment reaches it exactly).
    pub maximum: f64,
    /// The gap between two values (greater than 0).
    pub increment: f64,
    /// The measure's value when no single value is selected (between the
    /// minimum and the maximum; absent: blank). The slider starts on it.
    #[serde(default)]
    pub default: Option<f64>,
    /// Also add a single value slider on the parameter to a report page
    /// (Desktop's "Add slicer to this page").
    #[serde(default)]
    pub add_slicer: bool,
    /// The slider's report (default: the first).
    #[serde(default)]
    pub report: Option<String>,
    /// The slider's page (name, display name or position; default: the
    /// active page).
    #[serde(default)]
    pub page: Option<String>,
    /// The table's description.
    #[serde(default)]
    pub description: Option<String>,
}

impl Command for ModelWhatIfCreate {
    type Params = CreateWhatIfParams;
    type Output = WhatIfEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.whatIf.create",
            title: "Create a what-if parameter",
            summary: "Adds a what-if parameter in Power BI Desktop's shape: a GENERATESERIES table, a `<Name> Value` measure and optionally a single value slider on a page; one undo step.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[(
                "A discount from 0 to 50 % in steps of 5, with a slider",
                r#"{"docId": "d1", "name": "Discount", "minimum": 0, "maximum": 50, "increment": 5, "default": 10, "addSlicer": true}"#,
            )],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = loaded_doc(ws, &params.doc_id, ctx).await?;
        resolve::require_model(&entry)?;
        let session = entry.session();
        let def = WhatIfDefinition {
            data_type: params.data_type.into(),
            minimum: params.minimum,
            maximum: params.maximum,
            increment: params.increment,
            default: params.default,
        };
        what_if::validate(&def).map_err(|e| OpError::invalid_params(e.0))?;
        let name = {
            let document = session.document();
            let model = document
                .model
                .as_ref()
                .ok_or_else(|| OpError::no_document("the document has no semantic model"))?;
            let measure_taken = |name: &str| {
                let measure = what_if::measure_name(name);
                model
                    .tables
                    .iter()
                    .flat_map(|t| &t.measures)
                    .find(|m| names_eq(&m.name, &measure))
                    .map(|m| m.name.clone())
            };
            match params
                .name
                .map(|n| n.trim().to_owned())
                .filter(|n| !n.is_empty())
            {
                Some(name) => {
                    if let Some(other) = model.table(&name) {
                        return Err(OpError::invalid_params(format!(
                            "the model already has a table '{}'",
                            other.name
                        )));
                    }
                    if let Some(other) = measure_taken(&name) {
                        return Err(OpError::invalid_params(format!(
                            "the model already has a measure '{other}'"
                        )));
                    }
                    name
                }
                None => (1..)
                    .map(|n| {
                        if n == 1 {
                            DEFAULT_NAME.to_owned()
                        } else {
                            format!("{DEFAULT_NAME} {n}")
                        }
                    })
                    .find(|n| model.table(n).is_none() && measure_taken(n).is_none())
                    .unwrap_or_else(|| DEFAULT_NAME.to_owned()),
            }
        };
        let mut tag = || session.new_lineage_tag();
        let mut table =
            what_if_table(&name, &def, &mut tag).map_err(|e| OpError::invalid_params(e.0))?;
        table.description = params.description.filter(|s| !s.is_empty());
        // A new table takes its measures in a second command.
        let measures = std::mem::take(&mut table.measures);
        let table_id = CreateTable::created_id(&session.document());
        let mut command = CommandGroup::new(format!("New what-if parameter '{name}'"))
            .with(CreateTable { table, index: None });
        for measure in measures {
            command = command.with(CreateMeasure {
                table: table_id,
                measure,
                index: None,
            });
        }
        let mut slicer = None;
        if params.add_slicer {
            let report_index = resolve::report_index(session, params.report.as_deref())?;
            let report = resolve::report_at(session, report_index)?;
            let page_index = resolve::page_index(&report, params.page.as_deref())?;
            let page = report
                .pages
                .get(page_index)
                .ok_or_else(|| OpError::not_found("no such page"))?;
            let visual_name = session.new_pbir_id(|id| page.visual(id).is_some());
            let z = page
                .visuals
                .iter()
                .map(|v| v.position.z)
                .fold(0.0_f64, f64::max)
                + 1000.0;
            let position = Position {
                x: SLICER_OFFSET,
                y: SLICER_OFFSET,
                z,
                width: SLICER_SIZE.0,
                height: SLICER_SIZE.1,
                ..Position::default()
            };
            let schema = page.visuals.iter().find_map(|v| v.schema.clone());
            let visual = slider(&name, visual_name.clone(), &def, position, schema)?;
            command = command.with(AddVisual {
                page: page.id,
                visual,
                index: None,
            });
            slicer = Some(WhatIfSlicerOut {
                report: report.name.clone(),
                page: page.name.clone(),
                visual: visual_name,
            });
        }
        let (edit, parameter) = commit(&entry, ctx, &name, command).await?;
        Ok(edit_out(edit, parameter, slicer, warnings(&def)))
    }
}

/// `model.whatIf.update`.
#[derive(Debug)]
pub struct ModelWhatIfUpdate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateWhatIfParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The table's id (instead of `table`).
    #[serde(default)]
    pub table_id: Option<u64>,
    /// The what-if parameter's table name.
    #[serde(default)]
    pub table: Option<String>,
    /// The new data type (default: unchanged).
    #[serde(default)]
    pub data_type: Option<WhatIfDataTypeArg>,
    #[serde(default)]
    pub minimum: Option<f64>,
    #[serde(default)]
    pub maximum: Option<f64>,
    #[serde(default)]
    pub increment: Option<f64>,
    /// The new default.
    #[serde(default)]
    pub default: Option<f64>,
    /// Remove the default (the measure returns blank without a single
    /// selection).
    #[serde(default)]
    pub clear_default: bool,
    /// The table's description (`""` clears it).
    #[serde(default)]
    pub description: Option<String>,
}

impl Command for ModelWhatIfUpdate {
    type Params = UpdateWhatIfParams;
    type Output = WhatIfEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.whatIf.update",
            title: "Change a what-if parameter",
            summary: "Sets a what-if parameter's data type, range, increment, default and description as one undo step; the table is computed again, columns and lineage tags kept.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[(
                "Widen the range",
                r#"{"docId": "d1", "table": "Discount", "maximum": 80, "default": 20}"#,
            )],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = loaded_doc(ws, &params.doc_id, ctx).await?;
        resolve::require_model(&entry)?;
        let session = entry.session();
        let id = table_target(session, params.table_id, params.table.as_deref())?;
        let (mut table, current) = parameter_of(session, id)?;
        let name = table.name.clone();
        let label = format!("Edit what-if parameter '{name}'");
        let old = current.definition;
        let def = WhatIfDefinition {
            data_type: params.data_type.map_or(old.data_type, Into::into),
            minimum: params.minimum.unwrap_or(old.minimum),
            maximum: params.maximum.unwrap_or(old.maximum),
            increment: params.increment.unwrap_or(old.increment),
            default: if params.clear_default {
                None
            } else {
                params.default.or(old.default)
            },
        };
        let mut items = Vec::new();
        {
            let document = session.document();
            let model = document
                .model
                .as_ref()
                .ok_or_else(|| OpError::no_document("the document has no semantic model"))?;
            // A measure the parameter's table does not hold is replaced on
            // its own table.
            let mut other = current.measure.as_ref().and_then(|(home, measure)| {
                (!names_eq(home, &name))
                    .then(|| model.table(home).and_then(|t| t.measure(measure)).cloned())
                    .flatten()
            });
            what_if::redefine(model, &mut table, other.as_mut(), &def)
                .map_err(|e| OpError::invalid_params(e.0))?;
            items.push(Snapshot::Table(table));
            if let Some(m) = other {
                items.push(Snapshot::Measure(m));
            }
        }
        let mut command = CommandGroup::new(label.clone()).with(ReplaceObjects { label, items });
        if let Some(description) = params.description {
            command = command.with(SetDescription {
                id,
                text: Some(description).filter(|s| !s.is_empty()),
            });
        }
        let (edit, parameter) = commit(&entry, ctx, &name, command).await?;
        Ok(edit_out(edit, parameter, None, warnings(&def)))
    }
}

/// `model.whatIf.get`.
#[derive(Debug)]
pub struct ModelWhatIfGet;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WhatIfTargetParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The table's id (instead of `table`).
    #[serde(default)]
    pub table_id: Option<u64>,
    /// The what-if parameter's table name.
    #[serde(default)]
    pub table: Option<String>,
}

impl Command for ModelWhatIfGet {
    type Params = WhatIfTargetParams;
    type Output = WhatIfOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.whatIf.get",
            title: "What-if parameter",
            summary: "A what-if parameter's column, measure, data type, range, increment, default and value count.",
            category: Category::Inspect,
            examples: &[("Discount", r#"{"docId": "d1", "table": "Discount"}"#)],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, _: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        let session = entry.session();
        let id = table_target(session, params.table_id, params.table.as_deref())?;
        let (table, parameter) = parameter_of(session, id)?;
        Ok(parameter_out(&table, parameter))
    }
}
