//! Field parameters (M11.2): `model.fieldParameter.create`, `.update` and
//! `.get`; `model.table.delete` deletes one.
//!
//! A field parameter is a calculated table listing measures and columns
//! (`NAMEOF`), each with a display name and an order, in Power BI Desktop's
//! shape (see [`pbi_core::field_parameter`]); a report visual that uses its
//! display column queries the fields selected in it.

use pbi_core::field_parameter::{
    self, FieldKind, FieldParameter, ParameterField, field_parameter_table,
};
use pbi_model::{
    ChangeEvent, CommandGroup, CreateTable, ObjectId, ObjectPath, ReplaceObjects, SetDescription,
    Snapshot, Table, names_eq,
};
use pbi_session::Session;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::edit::{DocumentEditOut, table_target};
use super::{BASE, SINCE_0_7_0, doc, loaded_doc};
use crate::command::{Category, Command, CommandMeta};
use crate::ctx::Ctx;
use crate::dto::RecalculatedOut;
use crate::error::OpError;
use crate::resolve;
use crate::workspace::{DocEntry, Workspace};

/// The name of a new field parameter when none is given (numbered when
/// taken, as Power BI Desktop does).
const DEFAULT_NAME: &str = "Parameter";

/// A field of a field parameter to create or set.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FieldParameterFieldParam {
    /// The measure's or column's table (optional for a measure: measure
    /// names are unique in the model).
    #[serde(default)]
    pub table: Option<String>,
    /// The measure or column name.
    pub field: String,
    /// The name shown in slicers and visuals (default: the field's name);
    /// unique in the parameter.
    #[serde(default)]
    pub display_name: Option<String>,
}

/// A field of a field parameter.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FieldParameterFieldOut {
    /// The name shown in slicers and visuals.
    pub display_name: String,
    /// The measure's home table or the column's table.
    pub table: String,
    /// The measure or column name.
    pub field: String,
    /// `measure` or `column`; absent when the model has no such field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// The sort order (0, 1, … for parameters made here).
    pub order: f64,
}

/// A field parameter: its table, columns and fields.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FieldParameterOut {
    pub table_id: u64,
    /// The table's name.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The display column (the one to put on visuals and slicers).
    pub display_column: String,
    /// The hidden column holding the fields' `NAMEOF` references.
    pub fields_column: String,
    /// The hidden order column (absent when the table has none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_column: Option<String>,
    /// The fields in order.
    pub fields: Vec<FieldParameterFieldOut>,
}

/// Result of a field-parameter edit.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FieldParameterEditOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    /// The calculated tables and columns the edit recomputed over the
    /// loaded data, in order (absent when none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recalculated: Vec<RecalculatedOut>,
    /// The field parameter after the edit.
    pub parameter: FieldParameterOut,
}

/// Table `id` and its field parameter.
fn parameter_of(session: &Session, id: ObjectId) -> Result<(Table, FieldParameter), OpError> {
    let document = session.document();
    let table = match document.locate(id) {
        Some(ObjectPath::Table { table }) => {
            document.model.as_ref().and_then(|m| m.tables.get(table))
        }
        _ => None,
    }
    .ok_or_else(|| OpError::not_found(format!("no table with id {}", id.get())))?
    .clone();
    let parameter = field_parameter::read(&table).map_err(|e| {
        OpError::invalid_params(format!(
            "table '{}' is not a field parameter: {e}",
            table.name
        ))
    })?;
    Ok((table, parameter))
}

/// The field parameter of table `id`.
fn parameter_out(session: &Session, id: ObjectId) -> Result<FieldParameterOut, OpError> {
    let (table, parameter) = parameter_of(session, id)?;
    let document = session.document();
    let model = document.model.as_ref();
    let fields = parameter
        .ordered()
        .into_iter()
        .map(|f| {
            let resolved = model.and_then(|m| field_parameter::resolve_field(m, &f.table, &f.name));
            FieldParameterFieldOut {
                display_name: f.display_name.clone(),
                table: resolved
                    .as_ref()
                    .map_or_else(|| f.table.clone(), |(_, t, _)| t.clone()),
                field: f.name.clone(),
                kind: resolved.map(|(kind, _, _)| match kind {
                    FieldKind::Measure => "measure".to_owned(),
                    FieldKind::Column => "column".to_owned(),
                }),
                order: f.order,
            }
        })
        .collect();
    Ok(FieldParameterOut {
        table_id: table.id.get(),
        name: table.name.clone(),
        description: table.description.clone(),
        display_column: parameter.columns.display,
        fields_column: parameter.columns.fields,
        order_column: parameter.columns.order,
        fields,
    })
}

/// `fields` checked against the model, numbered 0, 1, … in order.
fn resolve_fields(
    session: &Session,
    parameter: &str,
    fields: Vec<FieldParameterFieldParam>,
) -> Result<Vec<ParameterField>, OpError> {
    let document = session.document();
    let model = document
        .model
        .as_ref()
        .ok_or_else(|| OpError::no_document("the document has no semantic model"))?;
    let mut out = Vec::with_capacity(fields.len());
    for (n, f) in fields.into_iter().enumerate() {
        let table = f.table.as_deref().map(str::trim).unwrap_or_default();
        let Some((_, home, name)) = field_parameter::resolve_field(model, table, f.field.trim())
        else {
            let what = if table.is_empty() {
                format!("no measure '{}'", f.field)
            } else {
                format!("no measure or column '{table}'[{}]", f.field)
            };
            return Err(OpError::not_found(format!("field {}: {what}", n + 1)));
        };
        if names_eq(&home, parameter) {
            return Err(OpError::invalid_params(format!(
                "field {}: a field parameter cannot list its own columns",
                n + 1
            )));
        }
        let display_name = f
            .display_name
            .map(|d| d.trim().to_owned())
            .filter(|d| !d.is_empty())
            .unwrap_or_else(|| name.clone());
        out.push(ParameterField {
            display_name,
            table: home,
            name,
            order: n as f64,
        });
    }
    Ok(out)
}

/// Runs `command` on field parameter `id` and reports it after the edit.
async fn commit(
    entry: &DocEntry,
    ctx: &Ctx,
    id: Option<ObjectId>,
    command: impl pbi_model::Command + 'static,
) -> Result<FieldParameterEditOut, OpError> {
    let session = entry.session();
    let result = session.execute_document_command(command).await?;
    let id = match id {
        Some(id) => id,
        None => result
            .events
            .iter()
            .find_map(|e| match e {
                ChangeEvent::ObjectAdded { id } => Some(*id),
                _ => None,
            })
            .ok_or_else(|| OpError::internal("the new field parameter has no id"))?,
    };
    let edit = DocumentEditOut::committed(ctx, entry, &result);
    Ok(FieldParameterEditOut {
        changed: edit.changed,
        revision: edit.revision,
        dirty: edit.dirty,
        changed_object_ids: edit.changed_object_ids,
        recalculated: edit.recalculated,
        parameter: parameter_out(session, id)?,
    })
}

/// `model.fieldParameter.create`.
#[derive(Debug)]
pub struct ModelFieldParameterCreate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateFieldParameterParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The table name, not used by another table (default `Parameter`,
    /// numbered when taken); also the display column's name.
    #[serde(default)]
    pub name: Option<String>,
    /// The measures and columns, in order (at least one).
    pub fields: Vec<FieldParameterFieldParam>,
    /// The table's description.
    #[serde(default)]
    pub description: Option<String>,
}

impl Command for ModelFieldParameterCreate {
    type Params = CreateFieldParameterParams;
    type Output = FieldParameterEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.fieldParameter.create",
            title: "Create a field parameter",
            summary: "Adds a field parameter (Modeling → New parameter → Fields) in Power BI Desktop's shape: a calculated table of NAMEOF references with display names and an order, computed at once; one undo step.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[(
                "Switch a chart between two measures",
                r#"{"docId": "d1", "name": "Sales Metric", "fields": [{"table": "Orders", "field": "Total Sales"}, {"table": "Orders", "field": "Units Sold"}]}"#,
            )],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        // Computing the new table at once needs the data: the automatic
        // first load.
        let entry = loaded_doc(ws, &params.doc_id, ctx).await?;
        resolve::require_model(&entry)?;
        let session = entry.session();
        let name = {
            let document = session.document();
            let model = document
                .model
                .as_ref()
                .ok_or_else(|| OpError::no_document("the document has no semantic model"))?;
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
                    .find(|n| model.table(n).is_none())
                    .unwrap_or_else(|| DEFAULT_NAME.to_owned()),
            }
        };
        let fields = resolve_fields(session, &name, params.fields)?;
        let mut tag = || session.new_lineage_tag();
        let mut table = field_parameter_table(&name, &fields, &mut tag)
            .map_err(|e| OpError::invalid_params(e.0))?;
        table.description = params.description.filter(|s| !s.is_empty());
        let command = CommandGroup::new(format!("New field parameter '{name}'"))
            .with(CreateTable { table, index: None });
        commit(&entry, ctx, None, command).await
    }
}

/// `model.fieldParameter.update`.
#[derive(Debug)]
pub struct ModelFieldParameterUpdate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateFieldParameterParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The table's id (instead of `table`).
    #[serde(default)]
    pub table_id: Option<u64>,
    /// The field parameter's table name.
    #[serde(default)]
    pub table: Option<String>,
    /// The new fields, in order (at least one): they replace the
    /// parameter's, numbered 0, 1, ….
    #[serde(default)]
    pub fields: Option<Vec<FieldParameterFieldParam>>,
    /// The table's description (`""` clears it).
    #[serde(default)]
    pub description: Option<String>,
}

impl Command for ModelFieldParameterUpdate {
    type Params = UpdateFieldParameterParams;
    type Output = FieldParameterEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.fieldParameter.update",
            title: "Change a field parameter",
            summary: "Sets a field parameter's fields (which, their order and display names) and description as one undoable edit; the table is computed again at once, its columns and lineage tags kept.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[(
                "Reorder and rename",
                r#"{"docId": "d1", "table": "Sales Metric", "fields": [{"table": "Orders", "field": "Units Sold", "displayName": "Units"}, {"table": "Orders", "field": "Total Sales", "displayName": "Sales"}]}"#,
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
        let (mut table, _) = parameter_of(session, id)?;
        let label = format!("Edit field parameter '{}'", table.name);
        if let Some(fields) = params.fields {
            let fields = resolve_fields(session, &table.name, fields)?;
            field_parameter::redefine(&mut table, &fields)
                .map_err(|e| OpError::invalid_params(e.0))?;
        }
        let mut command = CommandGroup::new(label.clone()).with(ReplaceObjects {
            label,
            items: vec![Snapshot::Table(table)],
        });
        if let Some(description) = params.description {
            command = command.with(SetDescription {
                id,
                text: Some(description).filter(|s| !s.is_empty()),
            });
        }
        commit(&entry, ctx, Some(id), command).await
    }
}

/// `model.fieldParameter.get`.
#[derive(Debug)]
pub struct ModelFieldParameterGet;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FieldParameterTargetParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The table's id (instead of `table`).
    #[serde(default)]
    pub table_id: Option<u64>,
    /// The field parameter's table name.
    #[serde(default)]
    pub table: Option<String>,
}

impl Command for ModelFieldParameterGet {
    type Params = FieldParameterTargetParams;
    type Output = FieldParameterOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.fieldParameter.get",
            title: "Field parameter",
            summary: "A field parameter's columns and fields in order: display name, table, measure or column, and order.",
            category: Category::Inspect,
            examples: &[(
                "Sales metric",
                r#"{"docId": "d1", "table": "Sales Metric"}"#,
            )],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, _: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        let session = entry.session();
        let id = table_target(session, params.table_id, params.table.as_deref())?;
        parameter_out(session, id)
    }
}
