//! Document edit and history commands.
//!
//! Model objects are named by `objectId` (`model.measures` lists measure
//! ids; edits return the ids they change) or by `table` with an optional
//! `column` or `measure` (case-insensitive). Visuals are named like
//! `render.visual`: `report`, `page` and the visual's name.

use pbi_core::ReportSource;
use pbi_model::{
    Annotation, Cardinality, ChangeEvent, Column, ColumnKind, ColumnRef, CommandGroup,
    CreateColumn, CreateHierarchy, CreateMeasure, CreateRelationship, CreateTable, CrossFilter,
    DataType, DeleteColumn, DeleteColumnCascade, DeleteHierarchy, DeleteMeasure,
    DeleteRelationship, DeleteTable, Hierarchy, HistoryResult, Level, LevelColumn, LevelUpdate,
    MarkAsDateTable, Measure, MoveVisual, ObjectId, ObjectPath, Page, Partition, PartitionMode,
    PartitionSource, Position, Relationship, SecurityFilteringBehavior, SetColumnProperties,
    SetDescription, SetMeasureExpression, SetMeasureProperties, SetRelationshipProperties,
    SetTableDefinition, SummarizeBy, Table, TableKind, UpdateHierarchy, names_eq,
};
use pbi_session::convert::type_label;
use pbi_session::{
    ConversionError, DateTableCheck, EditIssue, InferredColumn, MoveMeasureObject,
    RelationshipCheck, RenameKind, RenameObject, RenamePreview, Session, SuggestedRelationship,
    dax_syntax_error, preview_move_measure, preview_rename,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::number_format::{self, FormatSpec};
use super::{BASE, SINCE_0_4_0, SINCE_0_6_0, doc, loaded_doc};
use crate::command::{Category, Command, CommandMeta};
use crate::ctx::{Ctx, DocChangedEvent, ObjectChange, ObjectChangeKind};
use crate::dto::RecalculatedOut;
use crate::error::OpError;
use crate::inspect_model::PositionOut;
use crate::resolve;
use crate::workspace::{DocEntry, Workspace};

/// `model.setMeasureExpression`.
#[derive(Debug)]
pub struct ModelSetMeasureExpression;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetMeasureExpressionParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// Stable measure id returned by `model.measures`.
    pub measure_id: u64,
    /// The replacement DAX expression.
    pub expression: String,
}

/// Result of a document edit or history operation.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DocumentEditOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    /// The calculated tables and columns the edit recomputed over the
    /// loaded data, in order (absent when none); a failed one has no values
    /// until an edit or a refresh computes it again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recalculated: Vec<RecalculatedOut>,
    /// `doc.applyEdits`: problems that did not stop the edits (a measure's
    /// DAX that does not parse); absent when none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

impl DocumentEditOut {
    /// The outcome of `result` on `entry`'s document; reports the change to
    /// `ctx` when the edit committed one (ADR-0012: failed and no-op edits
    /// report nothing).
    pub(super) fn committed(ctx: &Ctx, entry: &DocEntry, result: &HistoryResult) -> Self {
        let session = entry.session();
        let recalculated = if result.changed {
            session.recalculated(result.revision)
        } else {
            Vec::new()
        };
        let out = Self {
            changed: result.changed,
            revision: result.revision,
            dirty: session.is_document_dirty(),
            changed_object_ids: result.events.iter().map(|event| event.id().get()).collect(),
            recalculated: recalculated.iter().map(RecalculatedOut::of).collect(),
            warnings: Vec::new(),
        };
        if result.changed {
            ctx.doc_changed(DocChangedEvent {
                doc_id: entry.id().to_owned(),
                command: ctx.command().unwrap_or_default().to_owned(),
                revision: out.revision,
                dirty: out.dirty,
                changes: result.events.iter().map(object_change).collect(),
                path: None,
                reloaded: false,
            });
        }
        out
    }
}

fn object_change(event: &ChangeEvent) -> ObjectChange {
    let (kind, old_name, new_name) = match event {
        ChangeEvent::ObjectAdded { .. } => (ObjectChangeKind::Added, None, None),
        ChangeEvent::ObjectChanged { .. } => (ObjectChangeKind::Changed, None, None),
        ChangeEvent::ObjectRenamed { old, new, .. } => (
            ObjectChangeKind::Renamed,
            Some(old.clone()),
            Some(new.clone()),
        ),
        ChangeEvent::ObjectRemoved { .. } => (ObjectChangeKind::Removed, None, None),
    };
    ObjectChange {
        object_id: event.id().get(),
        kind,
        old_name,
        new_name,
    }
}

impl Command for ModelSetMeasureExpression {
    type Params = SetMeasureExpressionParams;
    type Output = DocumentEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.setMeasureExpression",
            title: "Edit a measure expression",
            summary: "Replaces a measure's DAX expression as one undoable document edit.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[(
                "Update a measure",
                r#"{"docId": "d1", "measureId": 42, "expression": "SUM(Orders[Amount])"}"#,
            )],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        let result = entry
            .session()
            .execute_document_command(SetMeasureExpression {
                measure: ObjectId(params.measure_id),
                expression: params.expression,
            })
            .await?;
        Ok(DocumentEditOut::committed(ctx, &entry, &result))
    }
}

/// A semantic-model object: `objectId`, or `table` with an optional
/// `column` or `measure` (names case-insensitive).
///
/// # Errors
/// `invalidParams` for a missing or contradictory target, `notFound`,
/// `noDocument` without a semantic model.
fn model_object(
    session: &Session,
    object_id: Option<u64>,
    table: Option<&str>,
    column: Option<&str>,
    measure: Option<&str>,
) -> Result<ObjectId, OpError> {
    let Some(table) = table else {
        return match (object_id, column, measure) {
            (Some(id), None, None) => Ok(ObjectId(id)),
            (Some(_), ..) => Err(OpError::invalid_params(
                "objectId names the object alone: drop column and measure",
            )),
            (None, ..) => Err(OpError::invalid_params(
                "name the object: objectId, or table with an optional column or measure",
            )),
        };
    };
    if object_id.is_some() {
        return Err(OpError::invalid_params(
            "give either objectId or table, not both",
        ));
    }
    let document = session.document();
    let model = document
        .model
        .as_ref()
        .ok_or_else(|| OpError::no_document("the document has no semantic model"))?;
    let name = resolve::table_name(model, table)?;
    let t = model
        .table(&name)
        .ok_or_else(|| OpError::not_found(format!("no table named '{table}'")))?;
    match (column, measure) {
        (None, None) => Ok(t.id),
        (Some(column), None) => t.column(column).map(|c| c.id).ok_or_else(|| {
            OpError::not_found(format!("no column '{column}' in table '{}'", t.name)).with_data(
                json!({ "columns": t.columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>() }),
            )
        }),
        (None, Some(measure)) => t.measure(measure).map(|m| m.id).ok_or_else(|| {
            OpError::not_found(format!("no measure '{measure}' in table '{}'", t.name)).with_data(
                json!({ "measures": t.measures.iter().map(|m| m.name.as_str()).collect::<Vec<_>>() }),
            )
        }),
        (Some(_), Some(_)) => Err(OpError::invalid_params(
            "give either column or measure, not both",
        )),
    }
}

/// The object a rename names: `expression` alone, or as
/// [`model_object`].
///
/// # Errors
/// As [`model_object`]; `notFound` for an unknown expression.
fn rename_target(
    session: &Session,
    object_id: Option<u64>,
    table: Option<&str>,
    column: Option<&str>,
    measure: Option<&str>,
    expression: Option<&str>,
) -> Result<ObjectId, OpError> {
    let Some(name) = expression else {
        if object_id.is_none() && table.is_none() {
            return Err(OpError::invalid_params(
                "name the object: objectId, expression, or table with an optional column or measure",
            ));
        }
        return model_object(session, object_id, table, column, measure);
    };
    if object_id.is_some() || table.is_some() || column.is_some() || measure.is_some() {
        return Err(OpError::invalid_params(
            "expression names the object alone: drop objectId, table, column and measure",
        ));
    }
    let document = session.document();
    let model = document
        .model
        .as_ref()
        .ok_or_else(|| OpError::no_document("the document has no semantic model"))?;
    model
        .expressions
        .iter()
        .find(|e| e.name == name)
        .or_else(|| model.expressions.iter().find(|e| names_eq(&e.name, name)))
        .map(|e| e.id)
        .ok_or_else(|| {
            OpError::not_found(format!("no expression named '{name}'")).with_data(json!({
                "expressions": model.expressions.iter().map(|e| e.name.as_str()).collect::<Vec<_>>()
            }))
        })
}

/// `model.object.rename`.
#[derive(Debug)]
pub struct ModelObjectRename;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RenameObjectParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The object's id (instead of `table`).
    #[serde(default)]
    pub object_id: Option<u64>,
    /// The table, or the table of `column` / `measure`.
    #[serde(default)]
    pub table: Option<String>,
    /// A column of `table`.
    #[serde(default)]
    pub column: Option<String>,
    /// A measure of `table`.
    #[serde(default)]
    pub measure: Option<String>,
    /// A shared expression (M query, parameter or function), instead of
    /// `table`.
    #[serde(default)]
    pub expression: Option<String>,
    /// The new name.
    pub new_name: String,
    /// Only report what the rename would rewrite; the document is unchanged.
    #[serde(default)]
    pub dry_run: bool,
}

/// One DAX expression a rename rewrites.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DaxRewriteOut {
    /// The object holding the expression, with the names after the rename
    /// (e.g. `measure 'Orders'[Total Sales]`).
    pub location: String,
    /// `expression`, `formatStringDefinition`, `filterExpression`, …
    pub property: String,
    pub before: String,
    pub after: String,
}

/// One M expression a query rename rewrites.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MRewriteOut {
    /// The object holding the expression, with the names after the rename:
    /// `table 'Orders'` (`table 'Orders' partition 'P'` when the table has
    /// several partitions) or `expression 'Clean Key'`.
    pub location: String,
    /// `source` (a partition) or `expression` (a shared expression).
    pub property: String,
    pub before: String,
    pub after: String,
}

/// Result of `model.object.rename`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RenameObjectOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    /// The calculated tables and columns the edit recomputed over the
    /// loaded data, in order (absent when none); a failed one has no values
    /// until an edit or a refresh computes it again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recalculated: Vec<RecalculatedOut>,
    /// The renamed object's id.
    pub object_id: u64,
    /// `table`, `column`, `measure` or `expression`.
    pub kind: String,
    /// The renamed table's old name, or the table of the column or measure
    /// (empty for an expression).
    pub table: String,
    pub old_name: String,
    pub new_name: String,
    pub dry_run: bool,
    /// DAX expressions rewritten (or, with `dryRun`, to be rewritten).
    pub rewrites: Vec<DaxRewriteOut>,
    /// M expressions rewritten (or to be rewritten) when a query is renamed:
    /// a table with an M partition or a shared expression (absent when
    /// none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub m_rewrites: Vec<MRewriteOut>,
    /// References left as they are that may need a manual fix (DAX or M
    /// that does not parse, ambiguous unqualified names, refresh policies).
    pub warnings: Vec<String>,
}

fn rename_out(
    object: ObjectId,
    preview: RenamePreview,
    edit: DocumentEditOut,
    dry_run: bool,
) -> RenameObjectOut {
    let kind = match preview.kind {
        RenameKind::Table => "table",
        RenameKind::Column => "column",
        RenameKind::Measure => "measure",
        RenameKind::Expression => "expression",
    };
    RenameObjectOut {
        changed: edit.changed,
        revision: edit.revision,
        dirty: edit.dirty,
        changed_object_ids: edit.changed_object_ids,
        recalculated: edit.recalculated,
        object_id: object.get(),
        kind: kind.to_owned(),
        table: preview.table,
        old_name: preview.old_name,
        new_name: preview.new_name,
        dry_run,
        rewrites: preview
            .rewrites
            .into_iter()
            .map(|r| DaxRewriteOut {
                location: r.location,
                property: r.property,
                before: r.before,
                after: r.after,
            })
            .collect(),
        m_rewrites: preview
            .m_rewrites
            .into_iter()
            .map(|r| MRewriteOut {
                location: r.location,
                property: r.property,
                before: r.before,
                after: r.after,
            })
            .collect(),
        warnings: preview.warnings,
    }
}

impl Command for ModelObjectRename {
    type Params = RenameObjectParams;
    type Output = RenameObjectOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.object.rename",
            title: "Rename a table, column, measure or query",
            summary: "Renames a table, column, measure or M query/parameter as one undoable edit; DAX, M and report references follow and loaded data is kept. dryRun previews it.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "Rename a column",
                    r#"{"docId": "d1", "table": "Orders", "column": "Line Amount", "newName": "Line Total"}"#,
                ),
                (
                    "Preview a table rename",
                    r#"{"docId": "d1", "table": "Orders", "newName": "Sales Orders", "dryRun": true}"#,
                ),
                (
                    "Rename a query parameter",
                    r#"{"docId": "d1", "expression": "StorageContainerUrl", "newName": "Storage URL"}"#,
                ),
            ],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        let session = entry.session();
        let object = rename_target(
            session,
            params.object_id,
            params.table.as_deref(),
            params.column.as_deref(),
            params.measure.as_deref(),
            params.expression.as_deref(),
        )?;
        if params.dry_run {
            let preview = preview_rename(&session.document(), object, &params.new_name)?;
            let history = session.document_history();
            let unchanged = DocumentEditOut {
                changed: false,
                revision: history.revision,
                dirty: history.dirty,
                changed_object_ids: Vec::new(),
                recalculated: Vec::new(),
                warnings: Vec::new(),
            };
            return Ok(rename_out(object, preview, unchanged, true));
        }
        let (result, preview) = session.rename_object(object, &params.new_name).await?;
        Ok(rename_out(
            object,
            preview,
            DocumentEditOut::committed(ctx, &entry, &result),
            false,
        ))
    }
}

/// `model.object.setDescription`.
#[derive(Debug)]
pub struct ModelObjectSetDescription;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetObjectDescriptionParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The object's id (instead of `table`): any model object with a
    /// description (tables, columns, measures, hierarchies, roles, …).
    #[serde(default)]
    pub object_id: Option<u64>,
    /// The table, or the table of `column` / `measure`.
    #[serde(default)]
    pub table: Option<String>,
    /// A column of `table`.
    #[serde(default)]
    pub column: Option<String>,
    /// A measure of `table`.
    #[serde(default)]
    pub measure: Option<String>,
    /// The description; absent, `null` or empty clears it.
    #[serde(default)]
    pub text: Option<String>,
}

impl Command for ModelObjectSetDescription {
    type Params = SetObjectDescriptionParams;
    type Output = DocumentEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.object.setDescription",
            title: "Set an object's description",
            summary: "Sets or clears the description of a table, column, measure or other model object as one undoable edit.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "Describe a measure",
                    r#"{"docId": "d1", "table": "Orders", "measure": "Total Sales", "text": "Sum of line amounts"}"#,
                ),
                ("Clear a description", r#"{"docId": "d1", "objectId": 42}"#),
            ],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        let session = entry.session();
        let id = model_object(
            session,
            params.object_id,
            params.table.as_deref(),
            params.column.as_deref(),
            params.measure.as_deref(),
        )?;
        let text = params.text.filter(|t| !t.is_empty());
        let result = session
            .execute_document_command(SetDescription { id, text })
            .await?;
        Ok(DocumentEditOut::committed(ctx, &entry, &result))
    }
}

/// The page of `report` holding the visual `visual` (see `render.visual`),
/// and the visual's index on it.
///
/// # Errors
/// `notFound`, `noDocument`, `invalidParams`.
pub(super) fn visual_target(
    session: &Session,
    report: Option<&str>,
    page: Option<&str>,
    visual: &str,
) -> Result<(Page, usize), OpError> {
    let ri = resolve::report_index(session, report)?;
    let report = resolve::report_at(session, ri)?;
    let pi = resolve::page_index(&report, page)?;
    let page = report
        .pages
        .get(pi)
        .ok_or_else(|| OpError::not_found("no such page"))?;
    let found = resolve::visual(page, visual)?;
    let index = page
        .visuals
        .iter()
        .position(|v| std::ptr::eq(v, found))
        .ok_or_else(|| OpError::not_found("no such visual"))?;
    Ok((page.clone(), index))
}

/// Checks the values of a move or resize.
///
/// # Errors
/// `invalidParams` for a non-finite coordinate, a size that is not
/// positive, or nothing to change.
fn check_placement(
    x: Option<f64>,
    y: Option<f64>,
    width: Option<f64>,
    height: Option<f64>,
) -> Result<(), OpError> {
    if [x, y, width, height].iter().all(Option::is_none) {
        return Err(OpError::invalid_params(
            "give at least one of x, y, width and height",
        ));
    }
    for (name, value) in [("x", x), ("y", y)] {
        if value.is_some_and(|v| !v.is_finite()) {
            return Err(OpError::invalid_params(format!("{name} must be finite")));
        }
    }
    for (name, value) in [("width", width), ("height", height)] {
        if value.is_some_and(|v| !(v.is_finite() && v > 0.0)) {
            return Err(OpError::invalid_params(format!(
                "{name} must be a positive number"
            )));
        }
    }
    Ok(())
}

/// `position` with the given values replaced.
fn placed(
    position: &Position,
    x: Option<f64>,
    y: Option<f64>,
    width: Option<f64>,
    height: Option<f64>,
) -> Position {
    Position {
        x: x.unwrap_or(position.x),
        y: y.unwrap_or(position.y),
        width: width.unwrap_or(position.width),
        height: height.unwrap_or(position.height),
        ..position.clone()
    }
}

fn position_out(p: &Position) -> PositionOut {
    PositionOut {
        x: p.x,
        y: p.y,
        z: p.z,
        width: p.width,
        height: p.height,
        tab_order: p.tab_order,
    }
}

/// Result of `report.visual.move` and `report.visual.resize`.
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct VisualPositionOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    /// The visual's name.
    pub visual: String,
    /// The visual's position after the edit (page units, as in
    /// `report.visuals`).
    pub position: PositionOut,
    /// For a visual group: the visuals in it whose position changed with
    /// it, with their new positions (as in `report.visuals`: stored relative
    /// to their group when the file does so).
    pub members: Vec<MemberPositionOut>,
}

/// A visual moved or resized with its group.
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MemberPositionOut {
    pub visual: String,
    pub position: PositionOut,
}

async fn set_visual_position(
    ws: &Workspace,
    ctx: &Ctx,
    doc_id: &str,
    target: (Option<&str>, Option<&str>, &str),
    (x, y): (Option<f64>, Option<f64>),
    (width, height): (Option<f64>, Option<f64>),
) -> Result<VisualPositionOut, OpError> {
    let entry = doc(ws, doc_id)?;
    let session = entry.session();
    let (report, page, name) = target;
    check_placement(x, y, width, height)?;
    let (page, index) = visual_target(session, report, page, name)?;
    let visual = page
        .visuals
        .get(index)
        .ok_or_else(|| OpError::not_found("no such visual"))?;
    let to = placed(&visual.position, x, y, width, height);
    let placement = page.placement_of(index, &to);
    let result = session
        .execute_document_command(MoveVisual {
            visual: visual.id,
            x,
            y,
            width,
            height,
        })
        .await?;
    let edit = DocumentEditOut::committed(ctx, &entry, &result);
    let members = placement
        .iter()
        .skip(1)
        .filter_map(|(i, p)| {
            page.visuals.get(*i).map(|v| MemberPositionOut {
                visual: v.name.clone(),
                position: position_out(p),
            })
        })
        .collect();
    Ok(VisualPositionOut {
        changed: edit.changed,
        revision: edit.revision,
        dirty: edit.dirty,
        changed_object_ids: edit.changed_object_ids,
        visual: visual.name.clone(),
        position: position_out(&to),
        members,
    })
}

/// `report.visual.move`.
#[derive(Debug)]
pub struct ReportVisualMove;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MoveVisualParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report.
    #[serde(default)]
    pub report: Option<String>,
    /// Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page.
    #[serde(default)]
    pub page: Option<String>,
    /// The visual's name (see `report.visuals`).
    pub visual: String,
    /// New left edge (page units, as in `report.visuals`); unchanged when absent.
    #[serde(default)]
    pub x: Option<f64>,
    /// New top edge; unchanged when absent.
    #[serde(default)]
    pub y: Option<f64>,
}

impl Command for ReportVisualMove {
    type Params = MoveVisualParams;
    type Output = VisualPositionOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "report.visual.move",
            title: "Move a visual",
            summary: "Moves a visual or a visual group (with the visuals in it) on its page as one undoable edit.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[(
                "Move a visual",
                r#"{"docId": "d1", "page": "1", "visual": "f7a9c9413fef68532313", "x": 40, "y": 120}"#,
            )],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        set_visual_position(
            ws,
            ctx,
            &params.doc_id,
            (
                params.report.as_deref(),
                params.page.as_deref(),
                &params.visual,
            ),
            (params.x, params.y),
            (None, None),
        )
        .await
    }
}

/// `report.state.persist`.
#[derive(Debug)]
pub struct ReportStatePersist;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PersistStateParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report.
    #[serde(default)]
    pub report: Option<String>,
}

/// Result of `report.state.persist`.
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PersistStateOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    /// The slicers (visual names) whose applied selection is now saved.
    pub visuals: Vec<String>,
    /// The filter cards (filter names) whose condition is now saved.
    pub filters: Vec<String>,
    /// Selections and filters that cannot be saved, with the reason.
    pub skipped: Vec<String>,
}

impl Command for ReportStatePersist {
    type Params = PersistStateParams;
    type Output = PersistStateOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "report.state.persist",
            title: "Save reading state",
            summary: "Writes the applied slicer selections and changed filters into the report as one undoable edit, so a save keeps them; refused when persistent filters are off.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[("Keep the slicer selections", r#"{"docId": "d1"}"#)],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        let session = entry.session();
        let index = resolve::report_index(session, params.report.as_deref())?;
        let revision = session.revision_snapshot();
        let report = resolve::report_in(&revision.document, index)?;
        if report
            .settings
            .get("isPersistentUserStateDisabled")
            .and_then(serde_json::Value::as_bool)
            == Some(true)
        {
            return Err(OpError::unsupported(format!(
                "report `{}` disables persistent filters (isPersistentUserStateDisabled): its slicer and filter state is not saved",
                report.name
            )));
        }
        if matches!(
            session.opened().report_sources.get(index),
            Some(ReportSource::Legacy { .. })
        ) {
            return Err(OpError::unsupported(format!(
                "report `{}` uses the legacy layout (report.json or a PBIX Layout), which DashCraft cannot update yet",
                report.name
            )));
        }
        let plan = entry.canvas.persist_plan(&revision, index)?;
        let (visuals, filters, skipped) = (plan.visuals, plan.filters, plan.skipped);
        let edit = if plan.group.commands.is_empty() {
            DocumentEditOut {
                changed: false,
                revision: revision.revision,
                dirty: session.is_document_dirty(),
                changed_object_ids: Vec::new(),
                recalculated: Vec::new(),
                warnings: Vec::new(),
            }
        } else {
            let result = session.execute_document_command(plan.group).await?;
            entry
                .canvas
                .drop_saved_overrides(&session.revision_snapshot(), index);
            DocumentEditOut::committed(ctx, &entry, &result)
        };
        Ok(PersistStateOut {
            changed: edit.changed,
            revision: edit.revision,
            dirty: edit.dirty,
            changed_object_ids: edit.changed_object_ids,
            visuals,
            filters,
            skipped,
        })
    }
}

/// `report.visual.resize`.
#[derive(Debug)]
pub struct ReportVisualResize;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResizeVisualParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report.
    #[serde(default)]
    pub report: Option<String>,
    /// Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page.
    #[serde(default)]
    pub page: Option<String>,
    /// The visual's name (see `report.visuals`).
    pub visual: String,
    /// New width (page units, > 0); unchanged when absent.
    #[serde(default)]
    pub width: Option<f64>,
    /// New height (> 0); unchanged when absent.
    #[serde(default)]
    pub height: Option<f64>,
    /// New left edge, for a resize from the left side; unchanged when absent.
    #[serde(default)]
    pub x: Option<f64>,
    /// New top edge, for a resize from the top side; unchanged when absent.
    #[serde(default)]
    pub y: Option<f64>,
}

impl Command for ReportVisualResize {
    type Params = ResizeVisualParams;
    type Output = VisualPositionOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "report.visual.resize",
            title: "Resize a visual",
            summary: "Resizes a visual or a visual group (top-left corner fixed unless x or y is given; the visuals in a group scale with it unless it scrolls) as one undoable edit.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[(
                "Resize a visual",
                r#"{"docId": "d1", "page": "1", "visual": "f7a9c9413fef68532313", "width": 320, "height": 180}"#,
            )],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        set_visual_position(
            ws,
            ctx,
            &params.doc_id,
            (
                params.report.as_deref(),
                params.page.as_deref(),
                &params.visual,
            ),
            (params.x, params.y),
            (params.width, params.height),
        )
        .await
    }
}

/// The measure named by `measureId`, or by `table` and `measure`.
pub(super) fn measure_target(
    session: &Session,
    measure_id: Option<u64>,
    table: Option<&str>,
    measure: Option<&str>,
) -> Result<ObjectId, OpError> {
    match (measure_id, table, measure) {
        (Some(id), None, None) => Ok(ObjectId(id)),
        (None, Some(_), Some(_)) => model_object(session, None, table, None, measure),
        _ => Err(OpError::invalid_params(
            "name the measure: measureId, or table and measure",
        )),
    }
}

/// `(table, name)` of measure `id` in the session's document.
pub(super) fn measure_names(session: &Session, id: ObjectId) -> Option<(String, String)> {
    let document = session.document();
    let ObjectPath::Measure { table, measure } = document.locate(id)? else {
        return None;
    };
    let t = document.model.as_ref()?.tables.get(table)?;
    Some((t.name.clone(), t.measures.get(measure)?.name.clone()))
}

/// `Some("")` clears an optional text property.
pub(super) fn clearable(text: Option<String>) -> Option<Option<String>> {
    text.map(|t| (!t.is_empty()).then_some(t))
}

/// Deserializes a field that is present, `null` included, as `Some`: with
/// `#[serde(default)]` an absent field stays `None` (unchanged) and `null`
/// becomes `Some(None)` (cleared).
pub(super) fn present<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

fn check_expression(expression: &str, warnings: &mut Vec<String>) -> Result<(), OpError> {
    if expression.trim().is_empty() {
        return Err(OpError::invalid_params("the measure expression is empty"));
    }
    if let Some(err) = dax_syntax_error(expression) {
        warnings.push(format!(
            "the expression does not parse ({err}); the measure returns an error until it is fixed"
        ));
    }
    Ok(())
}

/// The properties of a new measure.
#[derive(Debug, Clone, Default)]
struct NewMeasure {
    table: String,
    name: String,
    expression: String,
    format_string: Option<String>,
    display_folder: Option<String>,
    description: Option<String>,
    is_hidden: bool,
}

fn create_measure(
    session: &Session,
    new: NewMeasure,
    warnings: &mut Vec<String>,
) -> Result<CreateMeasure, OpError> {
    check_expression(&new.expression, warnings)?;
    let table = model_object(session, None, Some(&new.table), None, None)?;
    let mut measure = Measure::new(new.name, new.expression);
    measure.format_string = new.format_string.filter(|s| !s.is_empty());
    measure.display_folder = new.display_folder.filter(|s| !s.is_empty());
    measure.description = new.description.filter(|s| !s.is_empty());
    measure.is_hidden = new.is_hidden;
    measure.lineage_tag = session.new_lineage_tag();
    Ok(CreateMeasure {
        table,
        measure,
        index: None,
    })
}

/// Changes to a measure's properties; `None` leaves one as it is and an
/// empty text clears it.
#[derive(Debug, Clone, Default)]
struct MeasureChanges {
    expression: Option<String>,
    format_string: Option<String>,
    /// The format chosen with Desktop's controls (instead of
    /// `format_string`); also sets the `PBI_FormatHint` annotation.
    format: Option<FormatSpec>,
    /// The dynamic format string's DAX; empty clears it.
    format_string_definition: Option<String>,
    display_folder: Option<String>,
    description: Option<String>,
    is_hidden: Option<bool>,
}

fn update_measure(
    session: &Session,
    measure: ObjectId,
    changes: MeasureChanges,
    warnings: &mut Vec<String>,
) -> Result<SetMeasureProperties, OpError> {
    if let Some(expression) = &changes.expression {
        check_expression(expression, warnings)?;
    }
    if changes.format.is_some() && changes.format_string.is_some() {
        return Err(OpError::invalid_params(
            "give formatString or format, not both",
        ));
    }
    let format_string_definition = clearable(changes.format_string_definition);
    if changes.format.is_some() && matches!(format_string_definition, Some(Some(_))) {
        return Err(OpError::invalid_params(
            "give format (a static format) or formatStringDefinition (a dynamic one), not both",
        ));
    }
    if let Some(Some(definition)) = &format_string_definition
        && let Some(err) = dax_syntax_error(definition)
    {
        warnings.push(format!(
            "the dynamic format string does not parse ({err}); the measure shows its value unformatted until it is fixed"
        ));
    }
    let (format_string, annotations) = match &changes.format {
        Some(spec) => {
            let built = number_format::build(spec)?;
            let (current, dynamic) = measure_format_state(session, measure).ok_or_else(|| {
                OpError::not_found(format!("no measure with id {}", measure.get()))
            })?;
            if dynamic && format_string_definition.is_none() {
                return Err(OpError::invalid_params(
                    "the measure has a dynamic format string; clear it with formatStringDefinition \"\" to choose a format",
                ));
            }
            (
                Some(built.format_string),
                Some(number_format::with_hint(&current, built.hint.as_deref())),
            )
        }
        None => (clearable(changes.format_string), None),
    };
    let command = SetMeasureProperties {
        measure,
        expression: changes.expression,
        format_string,
        display_folder: clearable(changes.display_folder),
        description: clearable(changes.description),
        is_hidden: changes.is_hidden,
        format_string_definition,
        annotations,
        kpi: None,
    };
    if command
        == (SetMeasureProperties {
            measure,
            ..SetMeasureProperties::default()
        })
    {
        return Err(OpError::invalid_params(
            "give at least one of expression, formatString, format, formatStringDefinition, displayFolder, description, isHidden",
        ));
    }
    Ok(command)
}

/// The annotations of measure `id` and whether it has a dynamic format
/// string.
fn measure_format_state(session: &Session, id: ObjectId) -> Option<(Vec<Annotation>, bool)> {
    let document = session.document();
    let ObjectPath::Measure { table, measure } = document.locate(id)? else {
        return None;
    };
    let m = document
        .model
        .as_ref()?
        .tables
        .get(table)?
        .measures
        .get(measure)?;
    Some((
        m.annotations.clone(),
        m.format_string_definition().is_some(),
    ))
}

/// Result of `model.measure.create`, `model.measure.update` and
/// `model.measure.delete`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MeasureEditOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    /// The calculated tables and columns the edit recomputed over the
    /// loaded data, in order (absent when none); a failed one has no values
    /// until an edit or a refresh computes it again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recalculated: Vec<RecalculatedOut>,
    pub measure_id: u64,
    /// The measure's table.
    pub table: String,
    /// The measure's name.
    pub name: String,
    /// `model.measure.delete` only: what refers to the measure (and breaks
    /// once it is deleted).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dependents: Option<Vec<DependentOut>>,
    /// `model.measure.delete` only: whether this was a dry run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dry_run: Option<bool>,
    /// Problems that do not stop the edit (DAX that does not parse,
    /// references that cannot be confirmed).
    pub warnings: Vec<String>,
}

/// An object property that refers to another object.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DependentOut {
    /// E.g. `measure 'Orders'[Twice]` or `visual 'card1' (card) on page
    /// 'Overview' of report 'Sales'`.
    pub location: String,
    /// E.g. `expression`, `fields`, `filters`, `filterExpression`,
    /// `filterPath` (a visual whose fields only one relationship joins).
    pub property: String,
    /// What the location is, for grouping: `measure`, `calculatedColumn`,
    /// `calculatedTable`, `calculationItem`, `calculationGroup`, `table`,
    /// `expression`, `role`, `reportMeasure`, `derivedColumn`, `visual`,
    /// `pageFilter`, `reportFilter`, `relationship`, `level`, `sortBy` or
    /// `other`.
    pub kind: String,
}

impl From<pbi_session::Dependent> for DependentOut {
    fn from(d: pbi_session::Dependent) -> Self {
        Self {
            kind: d.kind().to_owned(),
            location: d.location,
            property: d.property,
        }
    }
}

impl MeasureEditOut {
    pub(super) fn new(
        edit: DocumentEditOut,
        measure: ObjectId,
        (table, name): (String, String),
        warnings: Vec<String>,
    ) -> Self {
        Self {
            changed: edit.changed,
            revision: edit.revision,
            dirty: edit.dirty,
            changed_object_ids: edit.changed_object_ids,
            recalculated: edit.recalculated,
            measure_id: measure.get(),
            table,
            name,
            dependents: None,
            dry_run: None,
            warnings,
        }
    }
}

/// `model.measure.create`.
#[derive(Debug)]
pub struct ModelMeasureCreate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateMeasureParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The measure's home table.
    pub table: String,
    /// The measure name: unique across the model and not a column of `table`.
    pub name: String,
    /// The DAX expression.
    pub expression: String,
    #[serde(default)]
    pub format_string: Option<String>,
    #[serde(default)]
    pub display_folder: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub is_hidden: bool,
}

impl Command for ModelMeasureCreate {
    type Params = CreateMeasureParams;
    type Output = MeasureEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.measure.create",
            title: "Create a measure",
            summary: "Adds a DAX measure to a table as one undoable edit and returns its id.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[(
                "Add a measure",
                r##"{"docId": "d1", "table": "Orders", "name": "Order Count", "expression": "COUNTROWS(Orders)", "formatString": "#,0"}"##,
            )],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        let session = entry.session();
        let mut warnings = Vec::new();
        let new = NewMeasure {
            table: params.table,
            name: params.name,
            expression: params.expression,
            format_string: params.format_string,
            display_folder: params.display_folder,
            description: params.description,
            is_hidden: params.is_hidden,
        };
        let command = create_measure(session, new, &mut warnings)?;
        let result = session.execute_document_command(command).await?;
        let id = result
            .events
            .iter()
            .find_map(|e| match e {
                ChangeEvent::ObjectAdded { id } => Some(*id),
                _ => None,
            })
            .ok_or_else(|| OpError::internal("the new measure has no id"))?;
        let names = measure_names(session, id).unwrap_or_default();
        Ok(MeasureEditOut::new(
            DocumentEditOut::committed(ctx, &entry, &result),
            id,
            names,
            warnings,
        ))
    }
}

/// `model.measure.update`.
#[derive(Debug)]
pub struct ModelMeasureUpdate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateMeasureParams {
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
    /// The new DAX expression.
    #[serde(default)]
    pub expression: Option<String>,
    /// The static format string; empty clears it.
    #[serde(default)]
    pub format_string: Option<String>,
    /// The format as Desktop's Formatting controls choose it (preset,
    /// currency, thousands separator, decimal places), instead of
    /// `formatString`: writes Desktop's format string and its
    /// `PBI_FormatHint` annotation. On a measure with a dynamic format
    /// string, also give `formatStringDefinition: ""`.
    #[serde(default)]
    pub format: Option<FormatSpec>,
    /// The DAX of a dynamic format string (Desktop's Format: Dynamic),
    /// evaluated for each value; replaces the static format string. Empty
    /// clears it.
    #[serde(default)]
    pub format_string_definition: Option<String>,
    /// The display folder; empty clears it.
    #[serde(default)]
    pub display_folder: Option<String>,
    /// The description; empty clears it.
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub is_hidden: Option<bool>,
}

impl UpdateMeasureParams {
    fn changes(&self) -> MeasureChanges {
        MeasureChanges {
            expression: self.expression.clone(),
            format_string: self.format_string.clone(),
            format: self.format.clone(),
            format_string_definition: self.format_string_definition.clone(),
            display_folder: self.display_folder.clone(),
            description: self.description.clone(),
            is_hidden: self.is_hidden,
        }
    }
}

impl Command for ModelMeasureUpdate {
    type Params = UpdateMeasureParams;
    type Output = MeasureEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.measure.update",
            title: "Update a measure",
            summary: "Changes a measure's expression, format (a format string, Desktop's format presets and currencies, or a dynamic format string), display folder, description or visibility as one undoable edit.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "New expression and format",
                    r#"{"docId": "d1", "table": "Orders", "measure": "Total Sales", "expression": "SUM(Orders[Line Amount])", "formatString": "$#,0"}"#,
                ),
                (
                    "Euro currency, no decimals",
                    r#"{"docId": "d1", "measureId": 42, "format": {"kind": "currency", "currency": "de-DE", "decimals": 0}}"#,
                ),
                (
                    "Dynamic format string",
                    r##"{"docId": "d1", "measureId": 42, "formatStringDefinition": "IF(SELECTEDVALUE(Currency[Code]) = \"EUR\", \"#,0.00 \\€\", \"\\$#,0.00\")"}"##,
                ),
                (
                    "Hide a measure",
                    r#"{"docId": "d1", "measureId": 42, "isHidden": true}"#,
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
        let mut warnings = Vec::new();
        let command = update_measure(session, id, params.changes(), &mut warnings)?;
        let result = session.execute_document_command(command).await?;
        let names = measure_names(session, id).unwrap_or_default();
        Ok(MeasureEditOut::new(
            DocumentEditOut::committed(ctx, &entry, &result),
            id,
            names,
            warnings,
        ))
    }
}

/// `model.measure.delete`.
#[derive(Debug)]
pub struct ModelMeasureDelete;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeleteMeasureParams {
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
    /// Only list what refers to the measure; the document is unchanged.
    #[serde(default)]
    pub dry_run: bool,
}

impl Command for ModelMeasureDelete {
    type Params = DeleteMeasureParams;
    type Output = MeasureEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.measure.delete",
            title: "Delete a measure",
            summary: "Deletes a measure as one undoable edit and lists what referred to it (DAX, report fields); dryRun only lists them.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "What uses a measure",
                    r#"{"docId": "d1", "table": "Orders", "measure": "Total Sales", "dryRun": true}"#,
                ),
                ("Delete by id", r#"{"docId": "d1", "measureId": 42}"#),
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
        let names = match measure_names(session, id) {
            Some(names) => names,
            None if session.document().locate(id).is_none() => {
                return Err(OpError::not_found(format!(
                    "no object with id {}",
                    id.get()
                )));
            }
            None => {
                return Err(OpError::invalid_params(format!(
                    "object {} is not a measure",
                    id.get()
                )));
            }
        };
        let found = session.object_dependents(id)?;
        let edit = if params.dry_run {
            let history = session.document_history();
            DocumentEditOut {
                changed: false,
                revision: history.revision,
                dirty: history.dirty,
                changed_object_ids: Vec::new(),
                recalculated: Vec::new(),
                warnings: Vec::new(),
            }
        } else {
            let result = session
                .execute_document_command(DeleteMeasure { measure: id })
                .await?;
            DocumentEditOut::committed(ctx, &entry, &result)
        };
        let mut out = MeasureEditOut::new(edit, id, names, found.warnings);
        out.dependents = Some(
            found
                .dependents
                .into_iter()
                .map(DependentOut::from)
                .collect(),
        );
        out.dry_run = Some(params.dry_run);
        Ok(out)
    }
}

/// `model.measure.move`.
#[derive(Debug)]
pub struct ModelMeasureMove;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MoveMeasureParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The measure's id (instead of `table` and `measure`).
    #[serde(default)]
    pub measure_id: Option<u64>,
    /// The measure's current home table.
    #[serde(default)]
    pub table: Option<String>,
    /// The measure's name.
    #[serde(default)]
    pub measure: Option<String>,
    /// The new home table: any table of the model except a calculation
    /// group, without a column of the measure's name.
    pub home_table: String,
    /// Only report what the move would rewrite; the document is unchanged.
    #[serde(default)]
    pub dry_run: bool,
}

/// Result of `model.measure.move`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MoveMeasureOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    /// The calculated tables and columns the edit recomputed over the
    /// loaded data, in order (absent when none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recalculated: Vec<RecalculatedOut>,
    pub measure_id: u64,
    /// The measure's name.
    pub name: String,
    /// Its home table before the move.
    pub previous_table: String,
    /// Its home table after the move.
    pub table: String,
    pub dry_run: bool,
    /// DAX expressions rewritten (or, with `dryRun`, to be rewritten):
    /// `'Old'[Measure]` → `'New'[Measure]`, and in the measure's own DAX
    /// `[Column]` of the old table → `'Old'[Column]`, `COUNTROWS()` →
    /// `COUNTROWS('Old')`.
    pub rewrites: Vec<DaxRewriteOut>,
    /// References left as they are that may need a manual fix (DAX that
    /// does not parse, an unqualified column of the old table that may name
    /// a row-context column).
    pub warnings: Vec<String>,
}

impl Command for ModelMeasureMove {
    type Params = MoveMeasureParams;
    type Output = MoveMeasureOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.measure.move",
            title: "Change a measure's home table",
            summary: "Moves a measure to another home table as one undoable edit; DAX and report fields naming it with its old table follow, and its own DAX keeps its value. dryRun previews it.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "Move a measure",
                    r#"{"docId": "d1", "table": "Orders", "measure": "Total Sales", "homeTable": "Stores"}"#,
                ),
                (
                    "Preview a move by id",
                    r#"{"docId": "d1", "measureId": 42, "homeTable": "Key Measures", "dryRun": true}"#,
                ),
            ],
            since: SINCE_0_6_0,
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
        let table = model_object(session, None, Some(&params.home_table), None, None)?;
        let (edit, preview) = if params.dry_run {
            let preview = preview_move_measure(&session.document(), id, table)?;
            let history = session.document_history();
            let unchanged = DocumentEditOut {
                changed: false,
                revision: history.revision,
                dirty: history.dirty,
                changed_object_ids: Vec::new(),
                recalculated: Vec::new(),
                warnings: Vec::new(),
            };
            (unchanged, preview)
        } else {
            let (result, preview) = session.move_measure(id, table).await?;
            (DocumentEditOut::committed(ctx, &entry, &result), preview)
        };
        Ok(MoveMeasureOut {
            changed: edit.changed,
            revision: edit.revision,
            dirty: edit.dirty,
            changed_object_ids: edit.changed_object_ids,
            recalculated: edit.recalculated,
            measure_id: id.get(),
            name: preview.measure,
            previous_table: preview.old_table,
            table: preview.new_table,
            dry_run: params.dry_run,
            rewrites: preview
                .rewrites
                .into_iter()
                .map(|r| DaxRewriteOut {
                    location: r.location,
                    property: r.property,
                    before: r.before,
                    after: r.after,
                })
                .collect(),
            warnings: preview.warnings,
        })
    }
}

/// A column data type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum DataTypeParam {
    String,
    Int64,
    Double,
    Decimal,
    DateTime,
    Boolean,
}

impl From<DataTypeParam> for DataType {
    fn from(t: DataTypeParam) -> Self {
        match t {
            DataTypeParam::String => DataType::String,
            DataTypeParam::Int64 => DataType::Int64,
            DataTypeParam::Double => DataType::Double,
            DataTypeParam::Decimal => DataType::Decimal,
            DataTypeParam::DateTime => DataType::DateTime,
            DataTypeParam::Boolean => DataType::Boolean,
        }
    }
}

/// How a column summarizes by default in visuals (TOM `SummarizeBy`;
/// Desktop's Summarization: Don't summarize, Sum, Minimum, Maximum, Count,
/// Average, Count (Distinct)).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum SummarizeByParam {
    None,
    Sum,
    Min,
    Max,
    Count,
    Average,
    DistinctCount,
}

impl From<SummarizeByParam> for SummarizeBy {
    fn from(s: SummarizeByParam) -> Self {
        match s {
            SummarizeByParam::None => SummarizeBy::None,
            SummarizeByParam::Sum => SummarizeBy::Sum,
            SummarizeByParam::Min => SummarizeBy::Min,
            SummarizeByParam::Max => SummarizeBy::Max,
            SummarizeByParam::Count => SummarizeBy::Count,
            SummarizeByParam::Average => SummarizeBy::Average,
            SummarizeByParam::DistinctCount => SummarizeBy::DistinctCount,
        }
    }
}

/// What a column's values are (TOM `DataCategory`, Desktop's Data category):
/// `country` is Country/Region.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum DataCategoryParam {
    Address,
    City,
    Continent,
    Country,
    County,
    Latitude,
    Longitude,
    Place,
    PostalCode,
    StateOrProvince,
    WebUrl,
    ImageUrl,
    Barcode,
}

impl DataCategoryParam {
    /// The TOM spelling written to TMDL and TMSL.
    fn tom(self) -> &'static str {
        match self {
            Self::Address => "Address",
            Self::City => "City",
            Self::Continent => "Continent",
            Self::Country => "Country",
            Self::County => "County",
            Self::Latitude => "Latitude",
            Self::Longitude => "Longitude",
            Self::Place => "Place",
            Self::PostalCode => "PostalCode",
            Self::StateOrProvince => "StateOrProvince",
            Self::WebUrl => "WebUrl",
            Self::ImageUrl => "ImageUrl",
            Self::Barcode => "Barcode",
        }
    }
}

/// A column of the same table, by id or by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum SortByParam {
    Id(u64),
    Name(String),
}

/// The properties of a new calculated column.
#[derive(Debug, Clone)]
struct NewColumn {
    table: String,
    name: String,
    expression: String,
    data_type: Option<DataTypeParam>,
    format_string: Option<String>,
    display_folder: Option<String>,
    description: Option<String>,
    is_hidden: bool,
}

/// The command that creates `new`, and whether its data type was inferred.
/// Like Power BI Desktop, numeric columns summarize by sum and the others do
/// not summarize.
fn create_column(session: &Session, new: NewColumn) -> Result<(CreateColumn, bool), OpError> {
    if new.expression.trim().is_empty() {
        return Err(OpError::invalid_params("the column expression is empty"));
    }
    if let Some(err) = dax_syntax_error(&new.expression) {
        return Err(OpError::invalid_params(format!(
            "the expression does not parse: {err}"
        )));
    }
    let table = model_object(session, None, Some(&new.table), None, None)?;
    let (data_type, was_inferred) = match new.data_type {
        Some(t) => (DataType::from(t), false),
        None => match session.infer_column_type(&new.table, &new.name, &new.expression)? {
            Some(t) => (t, true),
            None => {
                return Err(OpError::invalid_params(format!(
                    "the data type of {} cannot be inferred from its formula or its values: give dataType",
                    pbi_model::names::dax_column_ref(&new.table, &new.name)
                )));
            }
        },
    };
    let numeric = data_type.is_numeric();
    let mut column = Column::calculated(new.name, data_type, new.expression);
    column.format_string = new.format_string.filter(|s| !s.is_empty());
    column.display_folder = new.display_folder.filter(|s| !s.is_empty());
    column.description = new.description.filter(|s| !s.is_empty());
    column.is_hidden = new.is_hidden;
    column.is_data_type_inferred = was_inferred;
    column.lineage_tag = session.new_lineage_tag();
    column.summarize_by = Some(if numeric {
        SummarizeBy::Sum
    } else {
        SummarizeBy::None
    });
    column
        .annotations
        .push(Annotation::new("SummarizationSetBy", "Automatic"));
    Ok((
        CreateColumn {
            table,
            column,
            index: None,
        },
        was_inferred,
    ))
}

/// Result of `model.column.create`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ColumnCreateOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    /// The calculated tables and columns the edit recomputed over the
    /// loaded data, in order (absent when none); a failed one has no values
    /// until an edit or a refresh computes it again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recalculated: Vec<RecalculatedOut>,
    pub column_id: u64,
    pub table: String,
    pub name: String,
    /// `string`, `int64`, `double`, `decimal`, `dateTime` or `boolean`.
    pub data_type: String,
    /// Whether the data type was inferred from the values or the formula (no
    /// `dataType` given).
    pub data_type_inferred: bool,
}

/// `model.column.create`.
#[derive(Debug)]
pub struct ModelColumnCreate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateColumnParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The column's table.
    pub table: String,
    /// The column name: not a column or measure of `table`.
    pub name: String,
    /// The DAX expression, evaluated per row of `table`.
    pub expression: String,
    /// The data type; inferred from the values when omitted (after the
    /// automatic first load), else from the formula when no rows are loaded
    /// or every value is blank (required when neither decides).
    #[serde(default)]
    pub data_type: Option<DataTypeParam>,
    #[serde(default)]
    pub format_string: Option<String>,
    #[serde(default)]
    pub display_folder: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub is_hidden: bool,
}

impl Command for ModelColumnCreate {
    type Params = CreateColumnParams;
    type Output = ColumnCreateOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.column.create",
            title: "Create a calculated column",
            summary: "Adds a DAX calculated column to a table as one undoable edit, computes it over the loaded data and infers its data type unless dataType is given.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[(
                "Add a calculated column",
                r##"{"docId": "d1", "table": "Orders", "name": "Margin", "expression": "Orders[Line Amount] - Orders[Line Cost]", "formatString": "#,0.00"}"##,
            )],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        // Inferring the type needs the data: the automatic first load.
        let entry = if params.data_type.is_none() {
            loaded_doc(ws, &params.doc_id, ctx).await?
        } else {
            doc(ws, &params.doc_id)?
        };
        resolve::require_model(&entry)?;
        let session = entry.session();
        let (command, data_type_inferred) = create_column(
            session,
            NewColumn {
                table: params.table,
                name: params.name,
                expression: params.expression,
                data_type: params.data_type,
                format_string: params.format_string,
                display_folder: params.display_folder,
                description: params.description,
                is_hidden: params.is_hidden,
            },
        )?;
        let data_type = command.column.data_type.as_str().to_owned();
        let result = session.execute_document_command(command).await?;
        let id = result
            .events
            .iter()
            .find_map(|e| match e {
                ChangeEvent::ObjectAdded { id } => Some(*id),
                _ => None,
            })
            .ok_or_else(|| OpError::internal("the new column has no id"))?;
        let (table, name) = {
            let document = session.document();
            match document.locate(id) {
                Some(ObjectPath::Column { table, column }) => document
                    .model
                    .as_ref()
                    .and_then(|m| m.tables.get(table))
                    .and_then(|t| Some((t.name.clone(), t.columns.get(column)?.name.clone())))
                    .unwrap_or_default(),
                _ => Default::default(),
            }
        };
        let edit = DocumentEditOut::committed(ctx, &entry, &result);
        Ok(ColumnCreateOut {
            changed: edit.changed,
            revision: edit.revision,
            dirty: edit.dirty,
            changed_object_ids: edit.changed_object_ids,
            recalculated: edit.recalculated,
            column_id: id.get(),
            table,
            name,
            data_type,
            data_type_inferred,
        })
    }
}

/// Changes to a column: `expression` applies to calculated columns only,
/// `dataType` to data and calculated columns; `None` leaves a property as it
/// is and an empty text clears it.
#[derive(Debug, Clone, Default)]
struct ColumnChanges {
    expression: Option<String>,
    data_type: Option<DataTypeParam>,
    format_string: Option<String>,
    /// The format chosen with Desktop's controls (instead of
    /// `format_string`); also sets the `PBI_FormatHint` annotation.
    format: Option<FormatSpec>,
    display_folder: Option<String>,
    description: Option<String>,
    is_hidden: Option<bool>,
    /// `Some(None)` clears it.
    sort_by_column: Option<Option<SortByParam>>,
    /// `Some(None)` clears it.
    summarize_by: Option<Option<SummarizeByParam>>,
    /// `Some(None)` clears it.
    data_category: Option<Option<DataCategoryParam>>,
    is_key: Option<bool>,
}

impl ColumnChanges {
    /// Whether the edit needs the loaded values: to infer the data type, or
    /// to check a new sort-by column against them.
    fn needs_data(&self) -> bool {
        (self.expression.is_some() && self.data_type.is_none())
            || matches!(self.sort_by_column, Some(Some(_)))
    }
}

/// The name of the sort-by column `by` names in `table` (where `column`
/// is): a column id must be a column of the same table.
fn sort_by_name(
    session: &Session,
    table: &str,
    column: &str,
    by: SortByParam,
) -> Result<String, OpError> {
    match by {
        SortByParam::Name(name) => Ok(name),
        SortByParam::Id(id) => {
            let document = session.document();
            let Some(ObjectPath::Column {
                table: t,
                column: c,
            }) = document.locate(ObjectId(id))
            else {
                return Err(OpError::not_found(format!("no column with id {id}")));
            };
            let other = document
                .model
                .as_ref()
                .and_then(|m| m.tables.get(t))
                .and_then(|t| Some((t.name.as_str(), t.columns.get(c)?.name.as_str())))
                .ok_or_else(|| OpError::not_found(format!("no column with id {id}")))?;
            if names_eq(other.0, table) {
                Ok(other.1.to_owned())
            } else {
                Err(OpError::invalid_params(format!(
                    "cannot sort {} by {}: a column sorts by a column of its own table",
                    pbi_model::names::dax_column_ref(table, column),
                    pbi_model::names::dax_column_ref(other.0, other.1)
                )))
            }
        }
    }
}

/// Desktop's sort-by check over the loaded data: at most one value of the
/// sort-by column for each value of the column.
fn check_sort_by_data(
    session: &Session,
    table: &str,
    column: &str,
    sort_by: &str,
) -> Result<(), OpError> {
    let sort_by = session
        .document()
        .model
        .as_ref()
        .and_then(|m| m.table(table)?.column(sort_by))
        .map_or_else(|| sort_by.to_owned(), |c| c.name.clone());
    if let Some(conflict) = session.sort_by_conflict(table, column, &sort_by)? {
        let [a, b] = conflict.sort_values;
        return Err(OpError::invalid_params(format!(
            "cannot sort {} by {}: there can't be more than one value in {} for the same value in {} ('{}' has '{a}' and '{b}')",
            pbi_model::names::dax_column_ref(table, column),
            pbi_model::names::dax_column_ref(table, &sort_by),
            pbi_model::names::dax_column_ref(table, &sort_by),
            pbi_model::names::dax_column_ref(table, column),
            conflict.value,
        )));
    }
    Ok(())
}

/// The command that applies `changes` to column `id`, and whether its data
/// type was inferred. Like Power BI Desktop, a new expression without
/// `dataType` gets its data type from the values or the formula (the current
/// one is kept when it cannot be inferred), and a column summarized
/// automatically then sums when numeric and does not summarize otherwise. A
/// data column's new `dataType` converts its loaded values: the first value
/// that does not convert refuses it (see [`conversion_error`]).
fn update_column(
    session: &Session,
    id: ObjectId,
    changes: ColumnChanges,
) -> Result<(SetColumnProperties, bool), OpError> {
    let missing = || OpError::not_found(format!("no column with id {}", id.get()));
    let (table, name, kind, current_type, automatic_summary, current_annotations) = {
        let document = session.document();
        let Some(ObjectPath::Column { table, column }) = document.locate(id) else {
            return Err(missing());
        };
        let t = document
            .model
            .as_ref()
            .and_then(|m| m.tables.get(table))
            .ok_or_else(missing)?;
        let c = t.columns.get(column).ok_or_else(missing)?;
        (
            t.name.clone(),
            c.name.clone(),
            c.kind.clone(),
            c.data_type.clone(),
            pbi_model::props::find_annotation(&c.annotations, "SummarizationSetBy")
                .is_some_and(|v| v.eq_ignore_ascii_case("Automatic")),
            c.annotations.clone(),
        )
    };
    let column_ref = || pbi_model::names::dax_column_ref(&table, &name);
    if changes.expression.is_some() && !matches!(kind, ColumnKind::Calculated { .. }) {
        return Err(OpError::invalid_params(format!(
            "{} is not a calculated column: its values come from its query",
            column_ref()
        )));
    }
    if changes.data_type.is_some() {
        match kind {
            ColumnKind::CalculatedTableColumn { .. } => {
                return Err(OpError::invalid_params(format!(
                    "{} is a column of a calculated table: its data type follows the table's expression",
                    column_ref()
                )));
            }
            ColumnKind::RowNumber => {
                return Err(OpError::invalid_params(format!(
                    "{} is the internal row-number column: its data type cannot change",
                    column_ref()
                )));
            }
            ColumnKind::Data { .. } | ColumnKind::Calculated { .. } => {}
        }
    }
    if let Some(expression) = &changes.expression {
        if expression.trim().is_empty() {
            return Err(OpError::invalid_params("the column expression is empty"));
        }
        if let Some(err) = dax_syntax_error(expression) {
            return Err(OpError::invalid_params(format!(
                "the expression does not parse: {err}"
            )));
        }
    }
    let (data_type, inferred) = match (changes.data_type, &changes.expression) {
        (Some(t), _) => (Some(DataType::from(t)), false),
        (None, Some(expression)) => {
            match session.infer_changed_column_type(&table, &name, expression)? {
                Some(t) => (Some(t), true),
                None => (None, false),
            }
        }
        (None, None) => (None, false),
    };
    let (summarize_by, annotations) = match changes.summarize_by {
        // Chosen by the user, as Desktop records it.
        Some(summarize_by) => {
            let mut annotations = current_annotations.clone();
            match annotations
                .iter_mut()
                .find(|a| a.name.eq_ignore_ascii_case("SummarizationSetBy"))
            {
                Some(a) if a.value == "User" => {}
                Some(a) => a.value = "User".to_owned(),
                None => annotations.push(Annotation::new("SummarizationSetBy", "User")),
            }
            (Some(summarize_by.map(Into::into)), Some(annotations))
        }
        None => (
            data_type
                .as_ref()
                .filter(|t| automatic_summary && t.is_numeric() != current_type.is_numeric())
                .map(|t| {
                    Some(if t.is_numeric() {
                        SummarizeBy::Sum
                    } else {
                        SummarizeBy::None
                    })
                }),
            None,
        ),
    };
    let (format_string, annotations) = match &changes.format {
        Some(_) if changes.format_string.is_some() => {
            return Err(OpError::invalid_params(
                "give formatString or format, not both",
            ));
        }
        Some(spec) => {
            let target_type = data_type.as_ref().unwrap_or(&current_type);
            number_format::check_kind_for(spec.kind, target_type)?;
            let built = number_format::build(spec)?;
            // Desktop's General hint is a number's.
            let hint = built.hint.filter(|_| {
                spec.kind != number_format::FormatKind::General || target_type.is_numeric()
            });
            let base = annotations.unwrap_or(current_annotations);
            (
                Some(built.format_string),
                Some(number_format::with_hint(&base, hint.as_deref())),
            )
        }
        None => (clearable(changes.format_string), annotations),
    };
    let sort_by_column = match changes.sort_by_column {
        Some(Some(by)) => Some(Some(sort_by_name(session, &table, &name, by)?)),
        Some(None) => Some(None),
        None => None,
    };
    if let Some(Some(sort_by)) = &sort_by_column {
        check_sort_by_data(session, &table, &name, sort_by)?;
    }
    let command = SetColumnProperties {
        column: id,
        expression: changes.expression,
        data_type,
        summarize_by,
        format_string,
        display_folder: clearable(changes.display_folder),
        description: clearable(changes.description),
        is_hidden: changes.is_hidden,
        sort_by_column,
        data_category: changes.data_category.map(|c| c.map(|c| c.tom().to_owned())),
        is_key: changes.is_key,
        annotations,
    };
    if command
        == (SetColumnProperties {
            column: id,
            ..SetColumnProperties::default()
        })
    {
        return Err(OpError::invalid_params(
            "give at least one of expression, dataType, formatString, format, displayFolder, description, isHidden, sortByColumn, summarizeBy, dataCategory, isKey",
        ));
    }
    // Last, so no later refusal leaves a checked conversion behind.
    if let (ColumnKind::Data { .. }, Some(to)) = (&kind, &command.data_type) {
        session
            .check_column_conversion(id, to)
            .map_err(|e| conversion_error(&e))?;
    }
    Ok((command, inferred))
}

/// A data column's values that do not convert to a new data type:
/// `invalidParams` with Desktop's message ("Cannot convert value 'x' of type
/// Text to type Number.") and, for a value, `{table, column, row, value,
/// from, to}` (`row` zero-based in load order, `from`/`to` the type names of
/// the message).
fn conversion_error(e: &ConversionError) -> OpError {
    let error = OpError::invalid_params(e.to_string());
    match e {
        ConversionError::Value {
            table,
            column,
            row,
            value,
            from,
            to,
        } => error.with_data(json!({
            "table": table,
            "column": column,
            "row": row,
            "value": value,
            "from": type_label(from),
            "to": type_label(to),
        })),
        ConversionError::Data { table, column, .. } => {
            error.with_data(json!({ "table": table, "column": column }))
        }
    }
}

/// Result of `model.column.update`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ColumnUpdateOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    pub column_id: u64,
    pub table: String,
    pub name: String,
    /// The data type after the edit: `string`, `int64`, `double`,
    /// `decimal`, `dateTime` or `boolean`.
    pub data_type: String,
    /// Whether the data type was inferred from the values or the formula of
    /// the new expression (no `dataType` given).
    pub data_type_inferred: bool,
    /// The column (a data column whose loaded values were converted to its
    /// new data type, or a recomputed calculated column) and what depends
    /// on it, recomputed over the loaded data, in order (absent when none);
    /// a failed one has no values until an edit or a refresh computes it
    /// again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recalculated: Vec<RecalculatedOut>,
}

/// `model.column.update`.
#[derive(Debug)]
pub struct ModelColumnUpdate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateColumnParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The column's id (instead of `table` and `column`).
    #[serde(default)]
    pub column_id: Option<u64>,
    /// The column's table.
    #[serde(default)]
    pub table: Option<String>,
    /// The column's name.
    #[serde(default)]
    pub column: Option<String>,
    /// A calculated column's new DAX expression. Without `dataType` the data
    /// type is inferred again from its values (after the automatic first
    /// load), else from the formula when no rows are loaded or every value
    /// is blank (kept when neither decides).
    #[serde(default)]
    pub expression: Option<String>,
    /// The data type of a calculated column, or of a data column: its
    /// loaded values are converted as the next refresh loads them (numbers
    /// rounded half to even to whole numbers, text read as en-US numbers and
    /// dates, values written as text as M's `Text.From` writes them, whole
    /// numbers with every digit) and, like Desktop, the first value that
    /// does not convert refuses the change ("Cannot convert value 'x' of
    /// type Text to type Number."). Undo restores the exact values. A
    /// calculated table's columns get their type from its expression.
    #[serde(default)]
    pub data_type: Option<DataTypeParam>,
    /// The format string; empty clears it.
    #[serde(default)]
    pub format_string: Option<String>,
    /// The format as Desktop's Formatting controls choose it (preset,
    /// currency, thousands separator, decimal places; a date/time format for
    /// a date column), instead of `formatString`: writes Desktop's format
    /// string and its `PBI_FormatHint` annotation.
    #[serde(default)]
    pub format: Option<FormatSpec>,
    /// The display folder; empty clears it.
    #[serde(default)]
    pub display_folder: Option<String>,
    /// The description; empty clears it.
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub is_hidden: Option<bool>,
    /// The column of the same table it sorts by (Desktop's Sort by column),
    /// by id or by name; `null` or `""` clears it. Like Desktop, it is
    /// refused when the loaded data has two values of it for one value of
    /// the column, and when it would make a circular sort-by chain.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Option<SortByParam>")]
    pub sort_by_column: Option<Option<SortByParam>>,
    /// How visuals summarize it by default; `null` clears it. Records the
    /// choice as the user's (`SummarizationSetBy = User`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Option<SummarizeByParam>")]
    pub summarize_by: Option<Option<SummarizeByParam>>,
    /// What its values are (map roles, links, images); `null` clears it.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Option<DataCategoryParam>")]
    pub data_category: Option<Option<DataCategoryParam>>,
    /// Whether it is the table's key (Desktop's Is key); a table has at most
    /// one.
    #[serde(default)]
    pub is_key: Option<bool>,
}

impl UpdateColumnParams {
    fn changes(&self) -> ColumnChanges {
        ColumnChanges {
            expression: self.expression.clone(),
            data_type: self.data_type,
            format_string: self.format_string.clone(),
            format: self.format.clone(),
            display_folder: self.display_folder.clone(),
            description: self.description.clone(),
            is_hidden: self.is_hidden,
            sort_by_column: sort_by_change(self.sort_by_column.clone()),
            summarize_by: self.summarize_by,
            data_category: self.data_category,
            is_key: self.is_key,
        }
    }
}

/// `""` clears the sort-by column, like `null`.
fn sort_by_change(by: Option<Option<SortByParam>>) -> Option<Option<SortByParam>> {
    by.map(|by| by.filter(|b| !matches!(b, SortByParam::Name(n) if n.is_empty())))
}

impl Command for ModelColumnUpdate {
    type Params = UpdateColumnParams;
    type Output = ColumnUpdateOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.column.update",
            title: "Update a column",
            summary: "Changes a column's expression, type (converting loaded data), format, folder, description, visibility, sort-by column, summarization, category or key flag; dependants are recomputed.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "New expression",
                    r##"{"docId": "d1", "table": "Orders", "column": "Line Cost", "expression": "Orders[Quantity] * RELATED(Products[Unit Cost]) * 1.1"}"##,
                ),
                (
                    "Format a column",
                    r##"{"docId": "d1", "columnId": 42, "formatString": "#,0.00"}"##,
                ),
                (
                    "Percentage with one decimal place",
                    r##"{"docId": "d1", "table": "Orders", "column": "Discount", "format": {"kind": "percentage", "decimals": 1}}"##,
                ),
                (
                    "Change a data column's type (converts its loaded values)",
                    r##"{"docId": "d1", "table": "Orders", "column": "Quantity", "dataType": "double"}"##,
                ),
                (
                    "Sort month names by month number",
                    r##"{"docId": "d1", "table": "Date", "column": "Month", "sortByColumn": "Month Number"}"##,
                ),
                (
                    "Don't summarize, a city, not the key",
                    r##"{"docId": "d1", "table": "Stores", "column": "City", "summarizeBy": "none", "dataCategory": "city", "isKey": false}"##,
                ),
            ],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let changes = params.changes();
        // Inferring the type or checking a sort-by column needs the data:
        // the automatic first load.
        let entry = if changes.needs_data() {
            loaded_doc(ws, &params.doc_id, ctx).await?
        } else {
            doc(ws, &params.doc_id)?
        };
        resolve::require_model(&entry)?;
        let session = entry.session();
        let id = column_target(
            session,
            params.column_id,
            params.table.as_deref(),
            params.column.as_deref(),
        )?;
        let (command, data_type_inferred) = update_column(session, id, changes)?;
        let result = session.execute_document_command(command).await?;
        let (table, name, data_type) = {
            let document = session.document();
            match document.locate(id) {
                Some(ObjectPath::Column { table, column }) => document
                    .model
                    .as_ref()
                    .and_then(|m| m.tables.get(table))
                    .and_then(|t| {
                        let c = t.columns.get(column)?;
                        Some((
                            t.name.clone(),
                            c.name.clone(),
                            c.data_type.as_str().to_owned(),
                        ))
                    })
                    .unwrap_or_default(),
                _ => Default::default(),
            }
        };
        let edit = DocumentEditOut::committed(ctx, &entry, &result);
        Ok(ColumnUpdateOut {
            changed: edit.changed,
            revision: edit.revision,
            dirty: edit.dirty,
            changed_object_ids: edit.changed_object_ids,
            column_id: id.get(),
            table,
            name,
            data_type,
            data_type_inferred,
            recalculated: edit.recalculated,
        })
    }
}

/// The properties of a new calculated table.
#[derive(Debug, Clone)]
struct NewTable {
    name: String,
    expression: String,
    description: Option<String>,
    is_hidden: bool,
}

/// The command that creates `new` with the columns its expression returns
/// (data types from the values, else from the formula, as Power BI Desktop
/// infers them). Like Desktop, the table and its columns get a lineage tag
/// and numeric columns summarize by sum.
fn create_table(session: &Session, new: NewTable) -> Result<CreateTable, OpError> {
    if new.expression.trim().is_empty() {
        return Err(OpError::invalid_params("the table expression is empty"));
    }
    if let Some(err) = dax_syntax_error(&new.expression) {
        return Err(OpError::invalid_params(format!(
            "the expression does not parse: {err}"
        )));
    }
    let inferred = session.infer_table_columns(&new.name, &new.expression)?;
    let mut table = Table::new(new.name.clone());
    table.description = new.description.filter(|s| !s.is_empty());
    table.is_hidden = new.is_hidden;
    table.lineage_tag = session.new_lineage_tag();
    for c in inferred {
        let numeric = c.data_type.is_numeric();
        table.columns.push(Column {
            name: c.name,
            data_type: c.data_type,
            is_name_inferred: true,
            is_data_type_inferred: true,
            kind: ColumnKind::CalculatedTableColumn {
                source_column: c.source_column,
            },
            lineage_tag: session.new_lineage_tag(),
            summarize_by: Some(if numeric {
                SummarizeBy::Sum
            } else {
                SummarizeBy::None
            }),
            annotations: vec![Annotation::new("SummarizationSetBy", "Automatic")],
            ..Column::default()
        });
    }
    table.partitions.push(Partition {
        name: new.name,
        mode: PartitionMode::Import,
        source: PartitionSource::Calculated {
            expression: new.expression,
        },
        ..Partition::default()
    });
    Ok(CreateTable { table, index: None })
}

/// A column of a table created or changed by `model.table.create` or
/// `model.table.update`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreatedTableColumnOut {
    pub column_id: u64,
    pub name: String,
    /// `string`, `int64`, `double`, `decimal`, `dateTime` or `boolean`.
    pub data_type: String,
    /// Where the values come from: in a calculated table's expression
    /// result, as Power BI Desktop writes it, `Web Sessions[Device]` (the
    /// table unquoted) or `[Total]`; the query's column for a data column;
    /// empty for a calculated column.
    pub source_column: String,
}

/// The name and columns of table `id` (empty when there is none).
fn table_columns(session: &Session, id: ObjectId) -> (String, Vec<CreatedTableColumnOut>) {
    let document = session.document();
    match document.locate(id) {
        Some(ObjectPath::Table { table }) => document
            .model
            .as_ref()
            .and_then(|m| m.tables.get(table))
            .map(|t| {
                let columns = t
                    .columns
                    .iter()
                    .map(|c| CreatedTableColumnOut {
                        column_id: c.id.get(),
                        name: c.name.clone(),
                        data_type: c.data_type.as_str().to_owned(),
                        source_column: c.source_column().unwrap_or_default().to_owned(),
                    })
                    .collect();
                (t.name.clone(), columns)
            })
            .unwrap_or_default(),
        _ => Default::default(),
    }
}

/// Result of `model.table.create`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TableCreateOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    /// The calculated tables and columns the edit recomputed over the
    /// loaded data, in order (absent when none); a failed one has no values
    /// until an edit or a refresh computes it again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recalculated: Vec<RecalculatedOut>,
    pub table_id: u64,
    pub name: String,
    /// The columns, in order, with the data types inferred from the values
    /// or the formula.
    pub columns: Vec<CreatedTableColumnOut>,
}

/// `model.table.create`.
#[derive(Debug)]
pub struct ModelTableCreate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateTableParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The table name: not used by another table.
    pub name: String,
    /// The DAX table expression; its result's columns become the table's.
    pub expression: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub is_hidden: bool,
}

impl Command for ModelTableCreate {
    type Params = CreateTableParams;
    type Output = TableCreateOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.table.create",
            title: "Create a calculated table",
            summary: "Adds a DAX calculated table as one undoable edit: its columns and their data types come from the expression's result over the loaded data (else its formula), and it is computed at once.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[(
                "Add a calculated table",
                r#"{"docId": "d1", "name": "Regions", "expression": "VALUES(Stores[Region])"}"#,
            )],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        // Inferring the columns needs the data: the automatic first load.
        let entry = loaded_doc(ws, &params.doc_id, ctx).await?;
        resolve::require_model(&entry)?;
        let session = entry.session();
        let command = create_table(
            session,
            NewTable {
                name: params.name,
                expression: params.expression,
                description: params.description,
                is_hidden: params.is_hidden,
            },
        )?;
        let result = session.execute_document_command(command).await?;
        let id = result
            .events
            .iter()
            .find_map(|e| match e {
                ChangeEvent::ObjectAdded { id } => Some(*id),
                _ => None,
            })
            .ok_or_else(|| OpError::internal("the new table has no id"))?;
        let (name, columns) = table_columns(session, id);
        let edit = DocumentEditOut::committed(ctx, &entry, &result);
        Ok(TableCreateOut {
            changed: edit.changed,
            revision: edit.revision,
            dirty: edit.dirty,
            changed_object_ids: edit.changed_object_ids,
            recalculated: edit.recalculated,
            table_id: id.get(),
            name,
            columns,
        })
    }
}

/// The changes `model.table.update` makes to a table.
#[derive(Debug, Clone, Default)]
struct TableChanges {
    expression: Option<String>,
    description: Option<String>,
    is_hidden: Option<bool>,
}

/// A calculated table's new expression and the columns it returns.
#[derive(Debug, Clone)]
struct NewTableDefinition {
    expression: String,
    columns: Vec<InferredColumn>,
    /// A lineage tag for each of `columns`, used when it is new.
    lineage_tags: Vec<Option<String>>,
}

/// The document command of `model.table.update`: the changes are merged
/// with the table as it is when the command applies (after the earlier
/// edits of a group), then checked and applied by [`SetTableDefinition`].
#[derive(Debug, Clone)]
struct UpdateTable {
    table: ObjectId,
    name: String,
    definition: Option<NewTableDefinition>,
    description: Option<Option<String>>,
    is_hidden: Option<bool>,
}

impl pbi_model::Command for UpdateTable {
    fn apply(
        &self,
        doc: &mut pbi_model::Document,
    ) -> Result<pbi_model::Applied, pbi_model::CommandError> {
        let missing = pbi_model::CommandError::NotFound(self.table);
        let Some(ObjectPath::Table { table }) = doc.locate(self.table) else {
            return Err(missing);
        };
        let mut table = doc
            .model
            .as_ref()
            .and_then(|m| m.tables.get(table))
            .ok_or(missing)?
            .clone();
        if let Some(description) = &self.description {
            table.description.clone_from(description);
        }
        if let Some(is_hidden) = self.is_hidden {
            table.is_hidden = is_hidden;
        }
        if let Some(definition) = &self.definition {
            redefine(&mut table, definition)?;
        }
        SetTableDefinition { table }.apply(doc)
    }

    fn label(&self) -> String {
        format!("Change table '{}'", self.name)
    }
}

/// Gives calculated table `table` a new expression and the columns it
/// returns, as Power BI Desktop does: a column the result still has (the
/// same source column, else the same name) keeps its ID, name, lineage tag
/// and properties and takes the new source column (and data type, when it
/// was inferred; a column summarized automatically then sums when numeric
/// and does not summarize otherwise); the result's other columns are added
/// at the end; columns the result no longer has are removed. Calculated
/// columns stay.
fn redefine(
    table: &mut Table,
    definition: &NewTableDefinition,
) -> Result<(), pbi_model::CommandError> {
    let Some(source) = table
        .partitions
        .iter_mut()
        .find_map(|p| match &mut p.source {
            PartitionSource::Calculated { expression } => Some(expression),
            _ => None,
        })
    else {
        return Err(pbi_model::CommandError::Rejected(format!(
            "'{}' is not a calculated table: its columns come from its query",
            table.name
        )));
    };
    source.clone_from(&definition.expression);
    let from_expression = |c: &Column| matches!(c.kind, ColumnKind::CalculatedTableColumn { .. });
    // The existing column each result column keeps, by source column first.
    let mut kept: Vec<Option<usize>> = vec![None; definition.columns.len()];
    let mut taken = vec![false; table.columns.len()];
    for by_source in [true, false] {
        for (k, new) in kept.iter_mut().zip(&definition.columns) {
            if k.is_some() {
                continue;
            }
            let found = table.columns.iter().enumerate().position(|(i, c)| {
                !taken.get(i).copied().unwrap_or(true)
                    && from_expression(c)
                    && if by_source {
                        c.source_column()
                            .is_some_and(|s| names_eq(s, &new.source_column))
                    } else {
                        names_eq(&c.name, &new.name)
                    }
            });
            if let Some(i) = found {
                if let Some(t) = taken.get_mut(i) {
                    *t = true;
                }
                *k = Some(i);
            }
        }
    }
    for (k, new) in kept.iter().zip(&definition.columns) {
        let Some(c) = k.and_then(|i| table.columns.get_mut(i)) else {
            continue;
        };
        c.kind = ColumnKind::CalculatedTableColumn {
            source_column: new.source_column.clone(),
        };
        if c.is_data_type_inferred && c.data_type != new.data_type {
            let automatic = pbi_model::props::find_annotation(&c.annotations, "SummarizationSetBy")
                .is_some_and(|v| v.eq_ignore_ascii_case("Automatic"));
            if automatic && new.data_type.is_numeric() != c.data_type.is_numeric() {
                c.summarize_by = Some(if new.data_type.is_numeric() {
                    SummarizeBy::Sum
                } else {
                    SummarizeBy::None
                });
            }
            c.data_type = new.data_type.clone();
        }
    }
    let mut i = 0;
    table.columns.retain(|c| {
        let keep = !from_expression(c) || taken.get(i).copied().unwrap_or(false);
        i += 1;
        keep
    });
    for ((k, new), tag) in kept
        .iter()
        .zip(&definition.columns)
        .zip(&definition.lineage_tags)
    {
        if k.is_some() {
            continue;
        }
        let numeric = new.data_type.is_numeric();
        table.columns.push(Column {
            name: new.name.clone(),
            data_type: new.data_type.clone(),
            is_name_inferred: true,
            is_data_type_inferred: true,
            kind: ColumnKind::CalculatedTableColumn {
                source_column: new.source_column.clone(),
            },
            lineage_tag: tag.clone(),
            summarize_by: Some(if numeric {
                SummarizeBy::Sum
            } else {
                SummarizeBy::None
            }),
            annotations: vec![Annotation::new("SummarizationSetBy", "Automatic")],
            ..Column::default()
        });
    }
    Ok(())
}

/// The command that applies `changes` to table `id`. A new expression must
/// parse; the columns it returns are inferred from its values over the
/// loaded data, else from the formula (as for `model.table.create`).
fn update_table(
    session: &Session,
    id: ObjectId,
    changes: TableChanges,
) -> Result<UpdateTable, OpError> {
    let missing = || OpError::not_found(format!("no table with id {}", id.get()));
    let (name, kind) = {
        let document = session.document();
        let Some(ObjectPath::Table { table }) = document.locate(id) else {
            return Err(missing());
        };
        let t = document
            .model
            .as_ref()
            .and_then(|m| m.tables.get(table))
            .ok_or_else(missing)?;
        (t.name.clone(), t.kind())
    };
    if changes.expression.is_none() && changes.description.is_none() && changes.is_hidden.is_none()
    {
        return Err(OpError::invalid_params(
            "give at least one of expression, description, isHidden",
        ));
    }
    let definition = match changes.expression {
        Some(expression) => {
            if kind != TableKind::CalculatedTable {
                return Err(OpError::invalid_params(format!(
                    "'{name}' is not a calculated table: its columns and data come from its query"
                )));
            }
            if expression.trim().is_empty() {
                return Err(OpError::invalid_params("the table expression is empty"));
            }
            if let Some(err) = dax_syntax_error(&expression) {
                return Err(OpError::invalid_params(format!(
                    "the expression does not parse: {err}"
                )));
            }
            let columns = session.infer_changed_table_columns(&name, &expression)?;
            let lineage_tags = columns.iter().map(|_| session.new_lineage_tag()).collect();
            Some(NewTableDefinition {
                expression,
                columns,
                lineage_tags,
            })
        }
        None => None,
    };
    Ok(UpdateTable {
        table: id,
        name,
        definition,
        description: clearable(changes.description),
        is_hidden: changes.is_hidden,
    })
}

/// Result of `model.table.update`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TableUpdateOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    /// The table and what depends on it, recomputed over the loaded data,
    /// in order (absent when none); a failed one has no values until an
    /// edit or a refresh computes it again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recalculated: Vec<RecalculatedOut>,
    pub table_id: u64,
    pub name: String,
    /// The columns after the edit, in order.
    pub columns: Vec<CreatedTableColumnOut>,
    /// The columns the new expression added (absent when none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added_columns: Vec<String>,
    /// The columns the new expression no longer returns, removed (absent
    /// when none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_columns: Vec<String>,
}

/// `model.table.update`.
#[derive(Debug)]
pub struct ModelTableUpdate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateTableParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The table's id (instead of `table`).
    #[serde(default)]
    pub table_id: Option<u64>,
    /// The table's name.
    #[serde(default)]
    pub table: Option<String>,
    /// A calculated table's new DAX expression. A column its result still
    /// has (the same source column, else the same name) keeps its ID, name
    /// and properties; the result's other columns are added and the ones
    /// it no longer has are removed (refused while a relationship,
    /// hierarchy or sort order uses one).
    #[serde(default)]
    pub expression: Option<String>,
    /// The description; empty clears it.
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub is_hidden: Option<bool>,
}

impl Command for ModelTableUpdate {
    type Params = UpdateTableParams;
    type Output = TableUpdateOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.table.update",
            title: "Update a table",
            summary: "Changes a calculated table's DAX expression, its columns following the result, or a table's description or visibility; the table and what depends on it are recomputed.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "New expression",
                    r#"{"docId": "d1", "table": "Regions", "expression": "DISTINCT(Stores[Region])"}"#,
                ),
                (
                    "Hide a table",
                    r#"{"docId": "d1", "tableId": 42, "isHidden": true}"#,
                ),
            ],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        // Inferring the columns needs the data: the automatic first load.
        let entry = if params.expression.is_some() {
            loaded_doc(ws, &params.doc_id, ctx).await?
        } else {
            doc(ws, &params.doc_id)?
        };
        resolve::require_model(&entry)?;
        let session = entry.session();
        let id = table_target(session, params.table_id, params.table.as_deref())?;
        let changes = TableChanges {
            expression: params.expression,
            description: params.description,
            is_hidden: params.is_hidden,
        };
        let command = update_table(session, id, changes)?;
        let (_, before) = table_columns(session, id);
        let result = session.execute_document_command(command).await?;
        let (name, columns) = table_columns(session, id);
        let added_columns = columns
            .iter()
            .filter(|c| !before.iter().any(|b| b.column_id == c.column_id))
            .map(|c| c.name.clone())
            .collect();
        let removed_columns = before
            .iter()
            .filter(|b| !columns.iter().any(|c| c.column_id == b.column_id))
            .map(|b| b.name.clone())
            .collect();
        let edit = DocumentEditOut::committed(ctx, &entry, &result);
        Ok(TableUpdateOut {
            changed: edit.changed,
            revision: edit.revision,
            dirty: edit.dirty,
            changed_object_ids: edit.changed_object_ids,
            recalculated: edit.recalculated,
            table_id: id.get(),
            name,
            columns,
            added_columns,
            removed_columns,
        })
    }
}

/// `model.table.markAsDate`.
#[derive(Debug)]
pub struct ModelTableMarkAsDate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MarkAsDateParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The table's id (instead of `table`).
    #[serde(default)]
    pub table_id: Option<u64>,
    /// The table's name.
    #[serde(default)]
    pub table: Option<String>,
    /// The date column that makes the table a date table: a date or
    /// date/time column of the table whose loaded data has no blanks, one
    /// row per date, every day between its first and last date and one time
    /// of day. Absent or null unmarks the table.
    #[serde(default)]
    pub date_column: Option<String>,
    /// Only validate the date column and report the result; the document is
    /// unchanged.
    #[serde(default)]
    pub dry_run: bool,
}

/// How a date column passes Desktop's date table checks.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DateTableValidationOut {
    /// The column can make the table a date table.
    pub valid: bool,
    /// Why it cannot (absent when valid): `calculationGroup`,
    /// `remoteTable`, `notDate`, `notLoaded`, `blanks`, `duplicates`,
    /// `mixedTimes` or `gap`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
    /// `Validated successfully`, or the problem.
    pub message: String,
    /// Rows of the loaded table.
    pub rows: u64,
    /// The column's first date (`yyyy-mm-dd`; absent without dates).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first: Option<String>,
    /// The column's last date (`yyyy-mm-dd`; absent without dates).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<String>,
}

impl DateTableValidationOut {
    fn of(check: &DateTableCheck, table: &str, column: &str) -> Self {
        Self {
            valid: check.is_valid(),
            issue: check.issue.as_ref().map(|i| i.code().to_owned()),
            message: check.issue.as_ref().map_or_else(
                || "Validated successfully".to_owned(),
                |i| i.message(table, column),
            ),
            rows: u64::try_from(check.rows).unwrap_or(u64::MAX),
            first: check.first.clone(),
            last: check.last.clone(),
        }
    }
}

/// Result of `model.table.markAsDate`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MarkAsDateOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    /// The calculated tables and columns the edit recomputed over the
    /// loaded data, in order (absent when none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recalculated: Vec<RecalculatedOut>,
    pub table_id: u64,
    pub table: String,
    pub dry_run: bool,
    /// The table is a date table after the edit (with `dryRun`, as the
    /// edit would leave it).
    pub marked: bool,
    /// Its date column after the edit (with `dryRun`, as the edit would
    /// leave it; absent when it has none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date_column: Option<String>,
    /// The table was a date table before the edit.
    pub was_marked: bool,
    /// Its date column before the edit (absent when it had none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_date_column: Option<String>,
    /// The checks of `dateColumn` (absent when unmarking).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub validation: Option<DateTableValidationOut>,
}

/// Table `id`'s name, whether it is a date table and its date column (the
/// date key column of a marked table).
fn date_table_state(
    session: &Session,
    id: ObjectId,
) -> Result<(String, bool, Option<String>), OpError> {
    let document = session.document();
    let t = match document.locate(id) {
        Some(ObjectPath::Table { table }) => {
            document.model.as_ref().and_then(|m| m.tables.get(table))
        }
        _ => None,
    }
    .ok_or_else(|| OpError::not_found(format!("no table with id {}", id.get())))?;
    let marked = t.is_date_table();
    let column = t
        .columns
        .iter()
        .find(|c| marked && c.is_key && c.data_type == DataType::DateTime)
        .map(|c| c.name.clone());
    Ok((t.name.clone(), marked, column))
}

impl Command for ModelTableMarkAsDate {
    type Params = MarkAsDateParams;
    type Output = MarkAsDateOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.table.markAsDate",
            title: "Mark as date table",
            summary: "Marks a table as the date table with its date column after Desktop's checks over the loaded data, changes the date column, or unmarks it; one undo step.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "Mark a date table",
                    r#"{"docId": "d1", "table": "Date", "dateColumn": "Date"}"#,
                ),
                (
                    "Only validate a date column",
                    r#"{"docId": "d1", "table": "Date", "dateColumn": "Date", "dryRun": true}"#,
                ),
                (
                    "Unmark",
                    r#"{"docId": "d1", "table": "Date", "dateColumn": null}"#,
                ),
            ],
            since: SINCE_0_6_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        // The checks need the data: the automatic first load.
        let entry = if params.date_column.is_some() {
            loaded_doc(ws, &params.doc_id, ctx).await?
        } else {
            doc(ws, &params.doc_id)?
        };
        resolve::require_model(&entry)?;
        let session = entry.session();
        let id = table_target(session, params.table_id, params.table.as_deref())?;
        let (table, was_marked, previous_date_column) = date_table_state(session, id)?;
        let (column, validation) = match params.date_column.as_deref() {
            Some(name) => {
                let column_id = model_object(session, None, Some(&table), Some(name), None)?;
                let column = {
                    let document = session.document();
                    document
                        .model
                        .as_ref()
                        .and_then(|m| m.table(&table))
                        .and_then(|t| t.columns.iter().find(|c| c.id == column_id))
                        .map(|c| c.name.clone())
                        .ok_or_else(|| {
                            OpError::not_found(format!("no column '{name}' in table '{table}'"))
                        })?
                };
                let check = session.validate_date_table(&table, &column)?;
                if let Some(issue) = check.issue.as_ref().filter(|_| !params.dry_run) {
                    return Err(
                        OpError::invalid_params(issue.message(&table, &column)).with_data(json!({
                            "issue": issue.code(),
                            "table": table,
                            "column": column,
                        })),
                    );
                }
                let validation = DateTableValidationOut::of(&check, &table, &column);
                (Some((column_id, column)), Some(validation))
            }
            None => (None, None),
        };
        let command = MarkAsDateTable {
            table: id,
            date_column: column.as_ref().map(|(id, _)| *id),
        };
        if params.dry_run {
            let valid = validation.as_ref().is_none_or(|v| v.valid);
            if valid {
                let mut copy = (*session.document()).clone();
                pbi_model::Command::apply(&command, &mut copy)?;
            }
            let history = session.document_history();
            let (marked, date_column) = match (&column, valid) {
                (Some((_, name)), true) => (true, Some(name.clone())),
                (None, _) => (false, None),
                (Some(_), false) => (was_marked, previous_date_column.clone()),
            };
            return Ok(MarkAsDateOut {
                changed: false,
                revision: history.revision,
                dirty: history.dirty,
                changed_object_ids: Vec::new(),
                recalculated: Vec::new(),
                table_id: id.get(),
                table,
                dry_run: true,
                marked,
                date_column,
                was_marked,
                previous_date_column,
                validation,
            });
        }
        let result = session.execute_document_command(command).await?;
        let edit = DocumentEditOut::committed(ctx, &entry, &result);
        let (table, marked, date_column) = date_table_state(session, id)?;
        Ok(MarkAsDateOut {
            changed: edit.changed,
            revision: edit.revision,
            dirty: edit.dirty,
            changed_object_ids: edit.changed_object_ids,
            recalculated: edit.recalculated,
            table_id: id.get(),
            table,
            dry_run: false,
            marked,
            date_column,
            was_marked,
            previous_date_column,
            validation,
        })
    }
}

/// Result of `model.column.delete`, `model.table.delete` and
/// `model.hierarchy.delete`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ObjectDeleteOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    /// The calculated tables and columns the edit recomputed over the
    /// loaded data, in order (absent when none); a failed one has no values
    /// until an edit or a refresh computes it again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recalculated: Vec<RecalculatedOut>,
    pub object_id: u64,
    /// `column`, `table` or `hierarchy`.
    pub kind: String,
    /// The table, or the column's or hierarchy's table.
    pub table: String,
    pub name: String,
    pub dry_run: bool,
    /// What refers to the object and breaks once it is deleted (DAX,
    /// report fields). A table's own measures, columns and expressions go
    /// with it and are not listed, nor is what is in `removed`.
    pub dependents: Vec<DependentOut>,
    /// What is deleted with the object: for a table, the relationships
    /// that join it and the role row filters on it; for a column, the
    /// relationships on it, its hierarchy levels (and a hierarchy left
    /// without levels) and other columns' sort by it (see `requiresCascade`);
    /// for both, the auto date/time local date tables of the date columns
    /// (with their relationships), which need no cascade.
    pub removed: Vec<String>,
    /// `model.column.delete`: the column can only go with `cascade`, which
    /// also deletes what `removed` lists.
    pub requires_cascade: bool,
    /// References that cannot be confirmed (DAX that does not parse,
    /// ambiguous unqualified names, M queries naming a table).
    pub warnings: Vec<String>,
}

/// The auto date/time local date tables `owned` and their relationships, as
/// [`ObjectDeleteOut::removed`] lists them.
fn auto_date_tables_removed(model: &pbi_model::Model, owned: &[String]) -> Vec<String> {
    let is_owned = |t: &str| owned.iter().any(|o| names_eq(o, t));
    model
        .relationships
        .iter()
        .filter(|r| is_owned(&r.from.table) || is_owned(&r.to.table))
        .map(|r| {
            format!(
                "relationship '{}'[{}] → '{}'[{}]",
                r.from.table, r.from.column, r.to.table, r.to.column
            )
        })
        .chain(owned.iter().map(|l| format!("auto date/time table '{l}'")))
        .collect()
}

/// Deletes `id` (a column, table or hierarchy) with `command`, or with `dryRun` checks
/// the delete on a copy of the document; lists what breaks.
pub(super) async fn delete_object(
    entry: &DocEntry,
    ctx: &Ctx,
    id: ObjectId,
    command: impl pbi_model::Command + Clone + 'static,
    dry_run: bool,
) -> Result<ObjectDeleteOut, OpError> {
    let session = entry.session();
    let (kind, table, name, removed, requires_cascade) = {
        let document = session.document();
        let model = document
            .model
            .as_ref()
            .ok_or_else(|| OpError::no_document("the document has no semantic model"))?;
        let path = document
            .locate(id)
            .ok_or_else(|| OpError::not_found(format!("no object with id {}", id.get())))?;
        match path {
            ObjectPath::Column { table, column } => {
                let t = model
                    .tables
                    .get(table)
                    .ok_or_else(|| OpError::not_found(format!("no column with id {}", id.get())))?;
                let c = t
                    .columns
                    .get(column)
                    .ok_or_else(|| OpError::not_found(format!("no column with id {}", id.get())))?;
                let owned = model.owned_local_date_tables(t, Some(c));
                let cascade = DeleteColumnCascade { column: id }.removed(&document)?;
                let requires_cascade = !cascade.is_empty();
                let mut removed = cascade;
                removed.extend(auto_date_tables_removed(model, &owned));
                (
                    "column",
                    t.name.clone(),
                    c.name.clone(),
                    removed,
                    requires_cascade,
                )
            }
            ObjectPath::Table { table } => {
                let t = model
                    .tables
                    .get(table)
                    .ok_or_else(|| OpError::not_found(format!("no table with id {}", id.get())))?;
                let mut removed: Vec<String> = model
                    .relationships
                    .iter()
                    .filter(|r| names_eq(&r.from.table, &t.name) || names_eq(&r.to.table, &t.name))
                    .map(|r| {
                        format!(
                            "relationship '{}'[{}] → '{}'[{}]",
                            r.from.table, r.from.column, r.to.table, r.to.column
                        )
                    })
                    .collect();
                for role in &model.roles {
                    if role
                        .table_permissions
                        .iter()
                        .any(|p| names_eq(&p.table, &t.name))
                    {
                        removed.push(format!("row filter of role '{}'", role.name));
                    }
                }
                let owned = model.owned_local_date_tables(t, None);
                removed.extend(owned.iter().map(|l| format!("auto date/time table '{l}'")));
                ("table", t.name.clone(), t.name.clone(), removed, false)
            }
            ObjectPath::Hierarchy { table, hierarchy } => {
                let t = model.tables.get(table).ok_or_else(|| {
                    OpError::not_found(format!("no hierarchy with id {}", id.get()))
                })?;
                let h = t.hierarchies.get(hierarchy).ok_or_else(|| {
                    OpError::not_found(format!("no hierarchy with id {}", id.get()))
                })?;
                (
                    "hierarchy",
                    t.name.clone(),
                    h.name.clone(),
                    Vec::new(),
                    false,
                )
            }
            _ => {
                return Err(OpError::invalid_params(format!(
                    "object {} is not a column, table or hierarchy",
                    id.get()
                )));
            }
        }
    };
    let found = session.delete_dependents(id)?;
    let edit = if dry_run {
        let mut copy = (*session.document()).clone();
        pbi_model::Command::apply(&command, &mut copy)?;
        let history = session.document_history();
        DocumentEditOut {
            changed: false,
            revision: history.revision,
            dirty: history.dirty,
            changed_object_ids: Vec::new(),
            recalculated: Vec::new(),
            warnings: Vec::new(),
        }
    } else {
        let result = session.execute_document_command(command).await?;
        DocumentEditOut::committed(ctx, entry, &result)
    };
    Ok(ObjectDeleteOut {
        changed: edit.changed,
        revision: edit.revision,
        dirty: edit.dirty,
        changed_object_ids: edit.changed_object_ids,
        recalculated: edit.recalculated,
        object_id: id.get(),
        kind: kind.to_owned(),
        table,
        name,
        dry_run,
        dependents: found
            .dependents
            .into_iter()
            .map(DependentOut::from)
            .collect(),
        removed,
        requires_cascade,
        warnings: found.warnings,
    })
}

/// A column: `columnId`, or `table` and `column`.
pub(super) fn column_target(
    session: &Session,
    column_id: Option<u64>,
    table: Option<&str>,
    column: Option<&str>,
) -> Result<ObjectId, OpError> {
    match (column_id, table, column) {
        (Some(id), None, None) => Ok(ObjectId(id)),
        (None, Some(table), Some(column)) => {
            model_object(session, None, Some(table), Some(column), None)
        }
        _ => Err(OpError::invalid_params(
            "name the column: columnId, or table and column",
        )),
    }
}

/// A table: `tableId` or `table`.
pub(super) fn table_target(
    session: &Session,
    table_id: Option<u64>,
    table: Option<&str>,
) -> Result<ObjectId, OpError> {
    match (table_id, table) {
        (Some(id), None) => Ok(ObjectId(id)),
        (None, Some(table)) => model_object(session, None, Some(table), None, None),
        _ => Err(OpError::invalid_params("name the table: tableId or table")),
    }
}

/// `model.column.delete`.
#[derive(Debug)]
pub struct ModelColumnDelete;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeleteColumnParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The column's id (instead of `table` and `column`).
    #[serde(default)]
    pub column_id: Option<u64>,
    /// The column's table.
    #[serde(default)]
    pub table: Option<String>,
    /// The column's name.
    #[serde(default)]
    pub column: Option<String>,
    /// Only check the delete and list what refers to the column and what
    /// goes with it; the document is unchanged.
    #[serde(default)]
    pub dry_run: bool,
    /// Also delete the relationships on the column, its hierarchy levels
    /// and other columns' sort by it, in the same undo step, as Power BI
    /// Desktop does; without it such a column is refused.
    #[serde(default)]
    pub cascade: bool,
}

impl Command for ModelColumnDelete {
    type Params = DeleteColumnParams;
    type Output = ObjectDeleteOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.column.delete",
            title: "Delete a calculated column",
            summary: "Deletes a calculated column as one undoable edit and lists what referred to it; refuses data columns, and ones relationships, levels or sort orders use unless cascade deletes those too.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "What uses a calculated column",
                    r#"{"docId": "d1", "table": "Orders", "column": "Line Cost", "dryRun": true}"#,
                ),
                ("Delete by id", r#"{"docId": "d1", "columnId": 42}"#),
                (
                    "Delete with its relationships, levels and sort orders",
                    r#"{"docId": "d1", "table": "Orders", "column": "Line Cost", "cascade": true}"#,
                ),
            ],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        let id = column_target(
            entry.session(),
            params.column_id,
            params.table.as_deref(),
            params.column.as_deref(),
        )?;
        if !matches!(
            entry.session().document().locate(id),
            Some(ObjectPath::Column { .. }) | None
        ) {
            return Err(OpError::invalid_params(format!(
                "object {} is not a column",
                id.get()
            )));
        }
        // A dry run checks the cascade, so it also answers for a column that
        // needs one.
        let mut out = if params.cascade || params.dry_run {
            delete_object(
                &entry,
                ctx,
                id,
                DeleteColumnCascade { column: id },
                params.dry_run,
            )
            .await?
        } else {
            delete_object(&entry, ctx, id, DeleteColumn { column: id }, false).await?
        };
        out.requires_cascade &= !params.cascade;
        Ok(out)
    }
}

/// `model.table.delete`.
#[derive(Debug)]
pub struct ModelTableDelete;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeleteTableParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The table's id (instead of `table`).
    #[serde(default)]
    pub table_id: Option<u64>,
    /// The table's name.
    #[serde(default)]
    pub table: Option<String>,
    /// Only list what refers to the table and what goes with it; the
    /// document is unchanged.
    #[serde(default)]
    pub dry_run: bool,
}

impl Command for ModelTableDelete {
    type Params = DeleteTableParams;
    type Output = ObjectDeleteOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.table.delete",
            title: "Delete a table",
            summary: "Deletes a table with its columns, measures, relationships and role row filters as one undoable edit and lists what referred to it (DAX, report fields); dryRun only lists them.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "What a table delete breaks",
                    r#"{"docId": "d1", "table": "Stores", "dryRun": true}"#,
                ),
                ("Delete by id", r#"{"docId": "d1", "tableId": 3}"#),
            ],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        let id = table_target(entry.session(), params.table_id, params.table.as_deref())?;
        if !matches!(
            entry.session().document().locate(id),
            Some(ObjectPath::Table { .. }) | None
        ) {
            return Err(OpError::invalid_params(format!(
                "object {} is not a table",
                id.get()
            )));
        }
        delete_object(&entry, ctx, id, DeleteTable { table: id }, params.dry_run).await
    }
}
/// A hierarchy level: a column of the hierarchy's table.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LevelParam {
    /// The level's column.
    pub column: String,
    /// The level name; the column name when omitted.
    #[serde(default)]
    pub name: Option<String>,
}

struct NewHierarchy {
    table: String,
    name: String,
    levels: Vec<LevelParam>,
    display_folder: Option<String>,
    description: Option<String>,
    is_hidden: bool,
}

/// The command that creates `new`, with lineage tags for the hierarchy and
/// its levels as Power BI Desktop writes them.
fn create_hierarchy(session: &Session, new: NewHierarchy) -> Result<CreateHierarchy, OpError> {
    let table = model_object(session, None, Some(&new.table), None, None)?;
    let levels = new
        .levels
        .into_iter()
        .map(|l| Level {
            name: l.name.unwrap_or_else(|| l.column.clone()),
            column: l.column,
            lineage_tag: session.new_lineage_tag(),
            ..Level::default()
        })
        .collect();
    Ok(CreateHierarchy {
        table,
        hierarchy: Hierarchy {
            name: new.name,
            description: new.description.filter(|s| !s.is_empty()),
            lineage_tag: session.new_lineage_tag(),
            is_hidden: new.is_hidden,
            display_folder: new.display_folder.filter(|s| !s.is_empty()),
            levels,
            ..Hierarchy::default()
        },
        index: None,
    })
}

/// Result of `model.hierarchy.create`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct HierarchyCreateOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    pub hierarchy_id: u64,
    pub table: String,
    pub name: String,
    /// The levels' ids, top level first.
    pub level_ids: Vec<u64>,
}

/// `model.hierarchy.create`.
#[derive(Debug)]
pub struct ModelHierarchyCreate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateHierarchyParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The hierarchy's table.
    pub table: String,
    /// The hierarchy name: not a column, measure or hierarchy of `table`.
    pub name: String,
    /// The levels, top level first: different columns of `table`.
    pub levels: Vec<LevelParam>,
    #[serde(default)]
    pub display_folder: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub is_hidden: bool,
}

impl Command for ModelHierarchyCreate {
    type Params = CreateHierarchyParams;
    type Output = HierarchyCreateOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.hierarchy.create",
            title: "Create a hierarchy",
            summary: "Adds a user hierarchy over columns of a table as one undoable edit; levels are listed top first and named after their columns unless named.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[(
                "Region over store",
                r#"{"docId": "d1", "table": "Stores", "name": "Places", "levels": [{"column": "Region"}, {"column": "Store Name", "name": "Store"}]}"#,
            )],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        let session = entry.session();
        let command = create_hierarchy(
            session,
            NewHierarchy {
                table: params.table,
                name: params.name,
                levels: params.levels,
                display_folder: params.display_folder,
                description: params.description,
                is_hidden: params.is_hidden,
            },
        )?;
        let result = session.execute_document_command(command).await?;
        let id = result
            .events
            .iter()
            .find_map(|e| match e {
                ChangeEvent::ObjectAdded { id } => Some(*id),
                _ => None,
            })
            .ok_or_else(|| OpError::internal("the new hierarchy has no id"))?;
        let (table, name, level_ids) = {
            let document = session.document();
            match document.locate(id) {
                Some(ObjectPath::Hierarchy { table, hierarchy }) => document
                    .model
                    .as_ref()
                    .and_then(|m| m.tables.get(table))
                    .and_then(|t| {
                        let h = t.hierarchies.get(hierarchy)?;
                        Some((
                            t.name.clone(),
                            h.name.clone(),
                            h.levels.iter().map(|l| l.id.get()).collect(),
                        ))
                    })
                    .unwrap_or_default(),
                _ => Default::default(),
            }
        };
        let edit = DocumentEditOut::committed(ctx, &entry, &result);
        Ok(HierarchyCreateOut {
            changed: edit.changed,
            revision: edit.revision,
            dirty: edit.dirty,
            changed_object_ids: edit.changed_object_ids,
            hierarchy_id: id.get(),
            table,
            name,
            level_ids,
        })
    }
}

/// A hierarchy: `hierarchyId`, or `table` and `hierarchy`.
fn hierarchy_target(
    session: &Session,
    hierarchy_id: Option<u64>,
    table: Option<&str>,
    hierarchy: Option<&str>,
) -> Result<ObjectId, OpError> {
    match (hierarchy_id, table, hierarchy) {
        (Some(id), None, None) => Ok(ObjectId(id)),
        (None, Some(table), Some(hierarchy)) => {
            let document = session.document();
            let model = document
                .model
                .as_ref()
                .ok_or_else(|| OpError::no_document("the document has no semantic model"))?;
            let name = resolve::table_name(model, table)?;
            let t = model
                .table(&name)
                .ok_or_else(|| OpError::not_found(format!("no table named '{table}'")))?;
            t.hierarchies
                .iter()
                .find(|h| names_eq(&h.name, hierarchy))
                .map(|h| h.id)
                .ok_or_else(|| {
                    OpError::not_found(format!(
                        "no hierarchy '{hierarchy}' in table '{}'",
                        t.name
                    ))
                    .with_data(json!({
                        "hierarchies": t.hierarchies.iter().map(|h| h.name.as_str()).collect::<Vec<_>>()
                    }))
                })
        }
        _ => Err(OpError::invalid_params(
            "name the hierarchy: hierarchyId, or table and hierarchy",
        )),
    }
}

/// `model.hierarchy.delete`.
#[derive(Debug)]
pub struct ModelHierarchyDelete;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeleteHierarchyParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The hierarchy's id (instead of `table` and `hierarchy`).
    #[serde(default)]
    pub hierarchy_id: Option<u64>,
    /// The hierarchy's table.
    #[serde(default)]
    pub table: Option<String>,
    /// The hierarchy's name.
    #[serde(default)]
    pub hierarchy: Option<String>,
    /// Only list the report fields that use the hierarchy; the document is
    /// unchanged.
    #[serde(default)]
    pub dry_run: bool,
}

impl Command for ModelHierarchyDelete {
    type Params = DeleteHierarchyParams;
    type Output = ObjectDeleteOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.hierarchy.delete",
            title: "Delete a hierarchy",
            summary: "Deletes a user hierarchy with its levels as one undoable edit and lists the report fields that used it; dryRun only lists them.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "What uses a hierarchy",
                    r#"{"docId": "d1", "table": "Stores", "hierarchy": "Geography", "dryRun": true}"#,
                ),
                ("Delete by id", r#"{"docId": "d1", "hierarchyId": 57}"#),
            ],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        let id = hierarchy_target(
            entry.session(),
            params.hierarchy_id,
            params.table.as_deref(),
            params.hierarchy.as_deref(),
        )?;
        if !matches!(
            entry.session().document().locate(id),
            Some(ObjectPath::Hierarchy { .. }) | None
        ) {
            return Err(OpError::invalid_params(format!(
                "object {} is not a hierarchy",
                id.get()
            )));
        }
        delete_object(
            &entry,
            ctx,
            id,
            DeleteHierarchy { hierarchy: id },
            params.dry_run,
        )
        .await
    }
}

/// A level of `model.hierarchy.update`: one of the hierarchy's levels
/// (`levelId`), or a new one on a column of the hierarchy's table.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateLevelParam {
    /// A level of the hierarchy to keep (renamed with `name`); omitted for a
    /// new level.
    #[serde(default)]
    pub level_id: Option<u64>,
    /// The level's column by name: required for a new level (or
    /// `columnId`), moves a kept level to another column.
    #[serde(default)]
    pub column: Option<String>,
    /// The level's column by id, instead of `column`.
    #[serde(default)]
    pub column_id: Option<u64>,
    /// The level name; a new level is named after its column when omitted.
    #[serde(default)]
    pub name: Option<String>,
}

/// What `model.hierarchy.update` changes; `None` keeps the value.
struct HierarchyChanges {
    name: Option<String>,
    description: Option<String>,
    display_folder: Option<String>,
    is_hidden: Option<bool>,
    levels: Option<Vec<UpdateLevelParam>>,
}

/// The command that applies `changes` to hierarchy `id`. Levels named by
/// `levelId` keep their ids; new ones get lineage tags as Power BI Desktop
/// writes them. The parameters are checked here against the document as it
/// is (typed errors for a single command); the command itself applies the
/// changes to the hierarchy as it is when it runs, so an earlier edit of
/// the same `doc.applyEdits` batch is kept.
fn update_hierarchy(
    session: &Session,
    id: ObjectId,
    changes: HierarchyChanges,
) -> Result<UpdateHierarchy, OpError> {
    let document = session.document();
    let not_hierarchy = || OpError::not_found(format!("no hierarchy with id {}", id.get()));
    let (table, hierarchy) = match document.locate(id) {
        Some(ObjectPath::Hierarchy { table, hierarchy }) => (table, hierarchy),
        Some(_) => {
            return Err(OpError::invalid_params(format!(
                "object {} is not a hierarchy",
                id.get()
            )));
        }
        None => return Err(not_hierarchy()),
    };
    let model = document
        .model
        .as_ref()
        .ok_or_else(|| OpError::no_document("the document has no semantic model"))?;
    let t = model.tables.get(table).ok_or_else(not_hierarchy)?;
    let h = t.hierarchies.get(hierarchy).ok_or_else(not_hierarchy)?;
    let levels = match changes.levels {
        None => None,
        Some(levels) => {
            let mut out = Vec::with_capacity(levels.len());
            for (i, param) in levels.into_iter().enumerate() {
                let column = match (param.column, param.column_id) {
                    (Some(_), Some(_)) => {
                        return Err(OpError::invalid_params(format!(
                            "levels[{i}]: give column or columnId, not both"
                        )));
                    }
                    (Some(name), None) => Some(LevelColumn::Name(name)),
                    (None, Some(column_id)) => {
                        let Some(ObjectPath::Column { table: ct, .. }) =
                            document.locate(ObjectId(column_id))
                        else {
                            return Err(OpError::not_found(format!(
                                "levels[{i}]: no column with id {column_id}"
                            )));
                        };
                        if ct != table {
                            let owner = model.tables.get(ct).map_or("", |o| o.name.as_str());
                            return Err(OpError::invalid_params(format!(
                                "levels[{i}]: column {column_id} is in table '{owner}', not in the hierarchy's table '{}'",
                                t.name
                            )));
                        }
                        Some(LevelColumn::Id(ObjectId(column_id)))
                    }
                    (None, None) => None,
                };
                let level = match param.level_id {
                    Some(level_id) => {
                        if !h.levels.iter().any(|l| l.id.get() == level_id) {
                            return Err(OpError::invalid_params(format!(
                                "levels[{i}]: {level_id} is not a level of hierarchy '{}'",
                                h.name
                            ))
                            .with_data(json!({
                                "levelIds": h.levels.iter().map(|l| l.id.get()).collect::<Vec<_>>()
                            })));
                        }
                        LevelUpdate {
                            level: Some(ObjectId(level_id)),
                            name: param.name,
                            column,
                            lineage_tag: None,
                        }
                    }
                    None => {
                        if column.is_none() {
                            return Err(OpError::invalid_params(format!(
                                "levels[{i}]: a new level needs column or columnId"
                            )));
                        }
                        LevelUpdate {
                            level: None,
                            name: param.name,
                            column,
                            lineage_tag: session.new_lineage_tag(),
                        }
                    }
                };
                out.push(level);
            }
            Some(out)
        }
    };
    Ok(UpdateHierarchy {
        hierarchy: id,
        name: changes.name,
        description: changes
            .description
            .map(|s| Some(s).filter(|s| !s.is_empty())),
        display_folder: changes
            .display_folder
            .map(|s| Some(s).filter(|s| !s.is_empty())),
        is_hidden: changes.is_hidden,
        levels,
    })
}

/// `model.hierarchy.update`.
#[derive(Debug)]
pub struct ModelHierarchyUpdate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateHierarchyParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The hierarchy's id (instead of `table` and `hierarchy`).
    #[serde(default)]
    pub hierarchy_id: Option<u64>,
    /// The hierarchy's table.
    #[serde(default)]
    pub table: Option<String>,
    /// The hierarchy's name.
    #[serde(default)]
    pub hierarchy: Option<String>,
    /// A new name: not a column, measure or other hierarchy of the table.
    /// Report fields that use the hierarchy follow.
    #[serde(default)]
    pub name: Option<String>,
    /// The description; empty clears it.
    #[serde(default)]
    pub description: Option<String>,
    /// The display folder (`A\B` nests); empty clears it.
    #[serde(default)]
    pub display_folder: Option<String>,
    #[serde(default)]
    pub is_hidden: Option<bool>,
    /// All the levels in their new order, top first: kept levels by
    /// `levelId`, new ones by column; levels left out are removed. Omitted:
    /// the levels stay as they are.
    #[serde(default)]
    pub levels: Option<Vec<UpdateLevelParam>>,
}

impl Command for ModelHierarchyUpdate {
    type Params = UpdateHierarchyParams;
    type Output = HierarchyCreateOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.hierarchy.update",
            title: "Change a hierarchy",
            summary: "Renames a user hierarchy, sets its description, display folder or hidden flag, and adds, removes, reorders or renames its levels as one undoable edit; report fields follow renamed levels.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "Hide and move to a folder",
                    r#"{"docId": "d1", "table": "Stores", "hierarchy": "Geography", "isHidden": true, "displayFolder": "Places\\Hierarchies"}"#,
                ),
                (
                    "Rename a level and add one below it",
                    r#"{"docId": "d1", "hierarchyId": 57, "levels": [{"levelId": 58, "name": "Area"}, {"levelId": 59}, {"column": "Store ID", "name": "Code"}]}"#,
                ),
            ],
            since: SINCE_0_6_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        let session = entry.session();
        let id = hierarchy_target(
            session,
            params.hierarchy_id,
            params.table.as_deref(),
            params.hierarchy.as_deref(),
        )?;
        let command = update_hierarchy(
            session,
            id,
            HierarchyChanges {
                name: params.name,
                description: params.description,
                display_folder: params.display_folder,
                is_hidden: params.is_hidden,
                levels: params.levels,
            },
        )?;
        let result = session.execute_document_command(command).await?;
        let (table, name, level_ids) = {
            let document = session.document();
            match document.locate(id) {
                Some(ObjectPath::Hierarchy { table, hierarchy }) => document
                    .model
                    .as_ref()
                    .and_then(|m| m.tables.get(table))
                    .and_then(|t| {
                        let h = t.hierarchies.get(hierarchy)?;
                        Some((
                            t.name.clone(),
                            h.name.clone(),
                            h.levels.iter().map(|l| l.id.get()).collect(),
                        ))
                    })
                    .unwrap_or_default(),
                _ => Default::default(),
            }
        };
        let edit = DocumentEditOut::committed(ctx, &entry, &result);
        Ok(HierarchyCreateOut {
            changed: edit.changed,
            revision: edit.revision,
            dirty: edit.dirty,
            changed_object_ids: edit.changed_object_ids,
            hierarchy_id: id.get(),
            table,
            name,
            level_ids,
        })
    }
}

/// `model.dependencies`.
#[derive(Debug)]
pub struct ModelDependencies;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DependenciesParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The object's id (instead of `table`): also a relationship's id from
    /// `model.relationships`, or a hierarchy's or level's id.
    #[serde(default)]
    pub object_id: Option<u64>,
    /// The table, or the table of `column` / `measure`.
    #[serde(default)]
    pub table: Option<String>,
    /// A column of `table`.
    #[serde(default)]
    pub column: Option<String>,
    /// A measure of `table`.
    #[serde(default)]
    pub measure: Option<String>,
}

/// Result of `model.dependencies`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DependenciesOut {
    pub object_id: u64,
    /// `table`, `column`, `measure`, `hierarchy`, `level` or
    /// `relationship`.
    pub kind: String,
    /// The table, or the table of the column, measure, hierarchy or level
    /// (the from table of a relationship).
    pub table: String,
    pub name: String,
    /// The document revision the list was computed on.
    pub revision: u64,
    /// What refers to the object: DAX expressions, relationships, hierarchy
    /// levels, sort-by columns, role permissions, report, page and visual
    /// fields and filters; for a relationship, also the visuals that lose
    /// their only filter path without it.
    pub dependents: Vec<DependentOut>,
    /// References that cannot be confirmed (DAX that does not parse,
    /// ambiguous unqualified names, M queries naming a table).
    pub warnings: Vec<String>,
}

impl Command for ModelDependencies {
    type Params = DependenciesParams;
    type Output = DependenciesOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.dependencies",
            title: "Object dependents",
            summary: "Lists what refers to a table, column, measure, hierarchy, level or relationship: DAX, relationships, hierarchies, sort-by columns, roles and report fields.",
            category: Category::Inspect,
            examples: &[
                (
                    "What uses a measure",
                    r#"{"docId": "d1", "table": "Orders", "measure": "Total Sales"}"#,
                ),
                (
                    "What uses a column",
                    r#"{"docId": "d1", "table": "Orders", "column": "Line Amount"}"#,
                ),
            ],
            ..BASE
        }
    }

    async fn run(
        ws: &Workspace,
        params: Self::Params,
        _ctx: &Ctx,
    ) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        let session = entry.session();
        let id = model_object(
            session,
            params.object_id,
            params.table.as_deref(),
            params.column.as_deref(),
            params.measure.as_deref(),
        )?;
        let (kind, table, name) = {
            let document = session.document();
            let model = document
                .model
                .as_ref()
                .ok_or_else(|| OpError::no_document("the document has no semantic model"))?;
            let path = document
                .locate(id)
                .ok_or_else(|| OpError::not_found(format!("no object with id {}", id.get())))?;
            let names = match path {
                ObjectPath::Table { table } => model
                    .tables
                    .get(table)
                    .map(|t| ("table", t.name.clone(), t.name.clone())),
                ObjectPath::Column { table, column } => model.tables.get(table).and_then(|t| {
                    let c = t.columns.get(column)?;
                    Some(("column", t.name.clone(), c.name.clone()))
                }),
                ObjectPath::Measure { table, measure } => model.tables.get(table).and_then(|t| {
                    let m = t.measures.get(measure)?;
                    Some(("measure", t.name.clone(), m.name.clone()))
                }),
                ObjectPath::Relationship { relationship } => model
                    .relationships
                    .get(relationship)
                    .map(|r| ("relationship", r.from.table.clone(), r.name.clone())),
                ObjectPath::Hierarchy { table, hierarchy } => {
                    model.tables.get(table).and_then(|t| {
                        let h = t.hierarchies.get(hierarchy)?;
                        Some(("hierarchy", t.name.clone(), h.name.clone()))
                    })
                }
                ObjectPath::Level {
                    table,
                    hierarchy,
                    level,
                } => model.tables.get(table).and_then(|t| {
                    let l = t.hierarchies.get(hierarchy)?.levels.get(level)?;
                    Some(("level", t.name.clone(), l.name.clone()))
                }),
                _ => None,
            };
            names.ok_or_else(|| {
                OpError::invalid_params(format!(
                    "object {} is not a table, column, measure, hierarchy, level or relationship",
                    id.get()
                ))
            })?
        };
        let revision = session.document_history().revision;
        let found = session.object_dependents(id)?;
        Ok(DependenciesOut {
            object_id: id.get(),
            kind: kind.to_owned(),
            table,
            name,
            revision,
            dependents: found
                .dependents
                .into_iter()
                .map(DependentOut::from)
                .collect(),
            warnings: found.warnings,
        })
    }
}

/// A column named by table and column (case-insensitive).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ColumnParam {
    pub table: String,
    pub column: String,
}

/// One end of a relationship.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum CardinalityParam {
    One,
    Many,
}

impl From<CardinalityParam> for Cardinality {
    fn from(c: CardinalityParam) -> Self {
        match c {
            CardinalityParam::One => Cardinality::One,
            CardinalityParam::Many => Cardinality::Many,
        }
    }
}

/// Which way filters cross a relationship.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum CrossFilterParam {
    OneDirection,
    BothDirections,
}

impl From<CrossFilterParam> for CrossFilter {
    fn from(c: CrossFilterParam) -> Self {
        match c {
            CrossFilterParam::OneDirection => CrossFilter::OneDirection,
            CrossFilterParam::BothDirections => CrossFilter::BothDirections,
        }
    }
}

/// Which way row-level security filters cross a relationship.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum SecurityFilterParam {
    OneDirection,
    /// Needs `crossFilteringBehavior: bothDirections`.
    BothDirections,
    None,
}

impl From<SecurityFilterParam> for SecurityFilteringBehavior {
    fn from(c: SecurityFilterParam) -> Self {
        match c {
            SecurityFilterParam::OneDirection => SecurityFilteringBehavior::OneDirection,
            SecurityFilterParam::BothDirections => SecurityFilteringBehavior::BothDirections,
            SecurityFilterParam::None => SecurityFilteringBehavior::None,
        }
    }
}

/// The properties of a new relationship.
#[derive(Debug, Clone)]
struct NewRelationship {
    from: ColumnParam,
    to: ColumnParam,
    from_cardinality: Option<CardinalityParam>,
    to_cardinality: Option<CardinalityParam>,
    cross_filtering_behavior: Option<CrossFilterParam>,
    security_filtering_behavior: Option<SecurityFilterParam>,
    is_active: Option<bool>,
    name: Option<String>,
}

/// The model's spelling of `c` (as given when there is no such column: the
/// model command rejects it).
fn column_ref(session: &Session, c: &ColumnParam) -> ColumnRef {
    let document = session.document();
    document
        .model
        .as_ref()
        .and_then(|m| {
            let t = m.table(&c.table)?;
            Some(ColumnRef::new(&t.name, &t.column(&c.column)?.name))
        })
        .unwrap_or_else(|| ColumnRef::new(&c.table, &c.column))
}

fn create_relationship(session: &Session, new: NewRelationship) -> CreateRelationship {
    let name = new
        .name
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| session.new_relationship_name());
    let mut relationship = Relationship::new(
        name,
        column_ref(session, &new.from),
        column_ref(session, &new.to),
    );
    relationship.from_cardinality = new
        .from_cardinality
        .unwrap_or(CardinalityParam::Many)
        .into();
    relationship.to_cardinality = new.to_cardinality.unwrap_or(CardinalityParam::One).into();
    relationship.cross_filtering_behavior = new
        .cross_filtering_behavior
        .unwrap_or(CrossFilterParam::OneDirection)
        .into();
    relationship.security_filtering_behavior = new
        .security_filtering_behavior
        .unwrap_or(SecurityFilterParam::OneDirection)
        .into();
    relationship.is_active = new.is_active.unwrap_or(true);
    CreateRelationship {
        relationship,
        index: None,
    }
}

/// The relationship named by `relationshipId` or by `name`.
fn relationship_target(
    session: &Session,
    relationship_id: Option<u64>,
    name: Option<&str>,
) -> Result<ObjectId, OpError> {
    let document = session.document();
    let model = document
        .model
        .as_ref()
        .ok_or_else(|| OpError::no_document("the document has no semantic model"))?;
    match (relationship_id, name) {
        (Some(id), None) => match document.locate(ObjectId(id)) {
            Some(ObjectPath::Relationship { .. }) => Ok(ObjectId(id)),
            Some(_) => Err(OpError::invalid_params(format!(
                "object {id} is not a relationship"
            ))),
            None => Err(OpError::not_found(format!("no object with id {id}"))),
        },
        (None, Some(name)) => model
            .relationships
            .iter()
            .find(|r| names_eq(&r.name, name))
            .map(|r| r.id)
            .ok_or_else(|| {
                OpError::not_found(format!("no relationship named '{name}'")).with_data(json!({
                    "relationships": model.relationships.iter().map(|r| r.name.as_str()).collect::<Vec<_>>()
                }))
            }),
        _ => Err(OpError::invalid_params(
            "name the relationship: relationshipId or name",
        )),
    }
}

/// Result of `model.relationship.create`, `model.relationship.update` and
/// `model.relationship.delete`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RelationshipEditOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    /// The calculated tables and columns the edit recomputed over the
    /// loaded data, in order (absent when none); a failed one has no values
    /// until an edit or a refresh computes it again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recalculated: Vec<RecalculatedOut>,
    pub relationship_id: u64,
    /// The relationship's name (a GUID unless one was given).
    pub name: String,
    /// The from column (usually the many side).
    pub from: ColumnParam,
    /// The to column (usually the one side).
    pub to: ColumnParam,
    /// `many` or `one` (after the edit; before it for a delete).
    pub from_cardinality: String,
    /// `many` or `one`.
    pub to_cardinality: String,
    /// `oneDirection`, `bothDirections` or `automatic`.
    pub cross_filtering_behavior: String,
    /// `oneDirection`, `bothDirections` or `none`.
    pub security_filtering_behavior: String,
    pub is_active: bool,
    /// `model.relationship.delete` only: the DAX whose `USERELATIONSHIP`
    /// or `CROSSFILTER` calls name the relationship.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dependents: Option<Vec<DependentOut>>,
    /// `model.relationship.delete` only: whether this was a dry run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dry_run: Option<bool>,
    /// Problems that do not stop the edit: what the engine finds in the
    /// loaded data (duplicate keys on the one side, differing key types,
    /// ambiguous filter paths), references that cannot be confirmed.
    pub warnings: Vec<String>,
}

impl RelationshipEditOut {
    fn new(edit: DocumentEditOut, r: &Relationship, warnings: Vec<String>) -> Self {
        let end = |c: &ColumnRef| ColumnParam {
            table: c.table.clone(),
            column: c.column.clone(),
        };
        Self {
            changed: edit.changed,
            revision: edit.revision,
            dirty: edit.dirty,
            changed_object_ids: edit.changed_object_ids,
            recalculated: edit.recalculated,
            relationship_id: r.id.get(),
            name: r.name.clone(),
            from: end(&r.from),
            to: end(&r.to),
            from_cardinality: r.from_cardinality.as_str().to_owned(),
            to_cardinality: r.to_cardinality.as_str().to_owned(),
            cross_filtering_behavior: r.cross_filtering_behavior.as_str().to_owned(),
            security_filtering_behavior: r.security_filtering_behavior.as_str().to_owned(),
            is_active: r.is_active,
            dependents: None,
            dry_run: None,
            warnings,
        }
    }
}

/// Relationship `id` in the session's document.
fn find_relationship(session: &Session, id: ObjectId) -> Option<Relationship> {
    let document = session.document();
    let Some(ObjectPath::Relationship { relationship }) = document.locate(id) else {
        return None;
    };
    document
        .model
        .as_ref()?
        .relationships
        .get(relationship)
        .cloned()
}

/// `model.relationship.create`.
#[derive(Debug)]
pub struct ModelRelationshipCreate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateRelationshipParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The from column (TOM `fromColumn`, usually the many side).
    pub from: ColumnParam,
    /// The to column (TOM `toColumn`, usually the one side).
    pub to: ColumnParam,
    /// Default `many`.
    #[serde(default)]
    pub from_cardinality: Option<CardinalityParam>,
    /// Default `one`.
    #[serde(default)]
    pub to_cardinality: Option<CardinalityParam>,
    /// Default `oneDirection`.
    #[serde(default)]
    pub cross_filtering_behavior: Option<CrossFilterParam>,
    /// Default `oneDirection`; `bothDirections` ("Apply security filter in
    /// both directions") needs `crossFilteringBehavior: bothDirections`.
    #[serde(default)]
    pub security_filtering_behavior: Option<SecurityFilterParam>,
    /// Default `true`. Two tables have at most one active relationship.
    #[serde(default)]
    pub is_active: Option<bool>,
    /// Unique among relationships; a new GUID by default, as Power BI
    /// Desktop names them.
    #[serde(default)]
    pub name: Option<String>,
}

impl CreateRelationshipParams {
    fn new_relationship(self) -> NewRelationship {
        NewRelationship {
            from: self.from,
            to: self.to,
            from_cardinality: self.from_cardinality,
            to_cardinality: self.to_cardinality,
            cross_filtering_behavior: self.cross_filtering_behavior,
            security_filtering_behavior: self.security_filtering_behavior,
            is_active: self.is_active,
            name: self.name,
        }
    }
}

impl Command for ModelRelationshipCreate {
    type Params = CreateRelationshipParams;
    type Output = RelationshipEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.relationship.create",
            title: "Create a relationship",
            summary: "Adds a relationship as one undoable edit; refuses a second active filter path and one-side keys with duplicates or blanks in the loaded data. Filters follow it at once.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "Many-to-one, single direction",
                    r#"{"docId": "d1", "from": {"table": "Orders", "column": "Store ID"}, "to": {"table": "Stores", "column": "Store ID"}}"#,
                ),
                (
                    "Inactive, both directions",
                    r#"{"docId": "d1", "from": {"table": "Orders", "column": "Ship Date"}, "to": {"table": "Date", "column": "Date"}, "crossFilteringBehavior": "bothDirections", "isActive": false}"#,
                ),
            ],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        let session = entry.session();
        let command = create_relationship(session, params.new_relationship());
        refuse_invalid(&session.validate_relationship_edit(&command))?;
        let result = session.execute_document_command(command).await?;
        let id = result
            .events
            .iter()
            .find_map(|e| match e {
                ChangeEvent::ObjectAdded { id } => Some(*id),
                _ => None,
            })
            .ok_or_else(|| OpError::internal("the new relationship has no id"))?;
        let relationship = find_relationship(session, id)
            .ok_or_else(|| OpError::internal("the new relationship is missing"))?;
        Ok(RelationshipEditOut::new(
            DocumentEditOut::committed(ctx, &entry, &result),
            &relationship,
            relationship_warnings(session, id),
        ))
    }
}

/// What the engine reports about relationship `id` in the loaded data.
fn relationship_warnings(session: &Session, id: ObjectId) -> Vec<String> {
    session
        .diagnostics()
        .into_iter()
        .filter(|d| d.object == Some(id))
        .map(|d| format!("{}: {}", d.code, d.message))
        .collect()
}

/// The property changes of `model.relationship.update` and
/// `updateRelationship`.
#[derive(Debug, Clone, Default)]
struct RelationshipChanges {
    from_cardinality: Option<CardinalityParam>,
    to_cardinality: Option<CardinalityParam>,
    cross_filtering_behavior: Option<CrossFilterParam>,
    security_filtering_behavior: Option<SecurityFilterParam>,
    is_active: Option<bool>,
}

fn update_relationship(
    relationship: ObjectId,
    changes: RelationshipChanges,
) -> Result<SetRelationshipProperties, OpError> {
    let command = SetRelationshipProperties {
        relationship,
        from_cardinality: changes.from_cardinality.map(Into::into),
        to_cardinality: changes.to_cardinality.map(Into::into),
        cross_filtering_behavior: changes.cross_filtering_behavior.map(Into::into),
        security_filtering_behavior: changes.security_filtering_behavior.map(Into::into),
        is_active: changes.is_active,
    };
    if command
        == (SetRelationshipProperties {
            relationship,
            ..SetRelationshipProperties::default()
        })
    {
        return Err(OpError::invalid_params(
            "give at least one of fromCardinality, toCardinality, crossFilteringBehavior, securityFilteringBehavior, isActive",
        ));
    }
    Ok(command)
}

/// `model.relationship.delete`.
#[derive(Debug)]
pub struct ModelRelationshipDelete;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeleteRelationshipParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The relationship's id from `model.relationships` (instead of `name`).
    #[serde(default)]
    pub relationship_id: Option<u64>,
    /// The relationship's name (case-insensitive).
    #[serde(default)]
    pub name: Option<String>,
    /// Only list what uses the relationship; the document is unchanged.
    #[serde(default)]
    pub dry_run: bool,
}

impl Command for ModelRelationshipDelete {
    type Params = DeleteRelationshipParams;
    type Output = RelationshipEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.relationship.delete",
            title: "Delete a relationship",
            summary: "Deletes a relationship as one undoable edit and lists the DAX that names it and the visuals that lose their only filter path; dryRun only lists them.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "What uses a relationship",
                    r#"{"docId": "d1", "relationshipId": 7, "dryRun": true}"#,
                ),
                (
                    "Delete by name",
                    r#"{"docId": "d1", "name": "d0c1e2f3-a4b5-4c6d-8e7f-000000000001"}"#,
                ),
            ],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        let session = entry.session();
        let id = relationship_target(session, params.relationship_id, params.name.as_deref())?;
        let relationship = find_relationship(session, id)
            .ok_or_else(|| OpError::not_found(format!("no relationship with id {}", id.get())))?;
        let found = session.object_dependents(id)?;
        let edit = if params.dry_run {
            let history = session.document_history();
            DocumentEditOut {
                changed: false,
                revision: history.revision,
                dirty: history.dirty,
                changed_object_ids: Vec::new(),
                recalculated: Vec::new(),
                warnings: Vec::new(),
            }
        } else {
            let result = session
                .execute_document_command(DeleteRelationship { relationship: id })
                .await?;
            DocumentEditOut::committed(ctx, &entry, &result)
        };
        let mut out = RelationshipEditOut::new(edit, &relationship, found.warnings);
        out.dependents = Some(
            found
                .dependents
                .into_iter()
                .map(DependentOut::from)
                .collect(),
        );
        out.dry_run = Some(params.dry_run);
        Ok(out)
    }
}

/// `model.relationship.update`.
#[derive(Debug)]
pub struct ModelRelationshipUpdate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateRelationshipParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The relationship's id from `model.relationships` (instead of `name`).
    #[serde(default)]
    pub relationship_id: Option<u64>,
    /// The relationship's name (case-insensitive).
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub from_cardinality: Option<CardinalityParam>,
    #[serde(default)]
    pub to_cardinality: Option<CardinalityParam>,
    #[serde(default)]
    pub cross_filtering_behavior: Option<CrossFilterParam>,
    /// How row-level security filters cross it; `bothDirections` needs
    /// `crossFilteringBehavior: bothDirections`.
    #[serde(default)]
    pub security_filtering_behavior: Option<SecurityFilterParam>,
    /// Two tables have at most one active relationship: deactivate the
    /// other one first (both in one `doc.applyEdits` for one undo step).
    #[serde(default)]
    pub is_active: Option<bool>,
}

impl UpdateRelationshipParams {
    fn changes(&self) -> RelationshipChanges {
        RelationshipChanges {
            from_cardinality: self.from_cardinality,
            to_cardinality: self.to_cardinality,
            cross_filtering_behavior: self.cross_filtering_behavior,
            security_filtering_behavior: self.security_filtering_behavior,
            is_active: self.is_active,
        }
    }
}

impl Command for ModelRelationshipUpdate {
    type Params = UpdateRelationshipParams;
    type Output = RelationshipEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.relationship.update",
            title: "Update a relationship",
            summary: "Changes a relationship's cardinality, cross-filter direction, security filtering or active state as one undoable edit; filters follow it at once.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "Filter both ways",
                    r#"{"docId": "d1", "relationshipId": 7, "crossFilteringBehavior": "bothDirections"}"#,
                ),
                (
                    "Deactivate",
                    r#"{"docId": "d1", "name": "d0c1e2f3-a4b5-4c6d-8e7f-000000000001", "isActive": false}"#,
                ),
            ],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        let session = entry.session();
        let id = relationship_target(session, params.relationship_id, params.name.as_deref())?;
        let command = update_relationship(id, params.changes())?;
        refuse_invalid(&session.validate_relationship_edit(&command))?;
        let result = session.execute_document_command(command).await?;
        let relationship = find_relationship(session, id)
            .ok_or_else(|| OpError::internal("the relationship is missing"))?;
        Ok(RelationshipEditOut::new(
            DocumentEditOut::committed(ctx, &entry, &result),
            &relationship,
            relationship_warnings(session, id),
        ))
    }
}

/// One reversible edit accepted by `doc.applyEdits`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "type",
    deny_unknown_fields
)]
pub enum EditOperation {
    SetMeasureExpression {
        measure_id: u64,
        expression: String,
    },
    SetDescription {
        object_id: u64,
        /// `null` clears the description.
        text: Option<String>,
    },
    /// Like `model.object.rename` (without `dryRun`).
    RenameObject {
        #[serde(default)]
        object_id: Option<u64>,
        #[serde(default)]
        table: Option<String>,
        #[serde(default)]
        column: Option<String>,
        #[serde(default)]
        measure: Option<String>,
        #[serde(default)]
        expression: Option<String>,
        new_name: String,
    },
    /// Moves and/or resizes a visual (`report.visual.move`,
    /// `report.visual.resize`).
    SetVisualPosition {
        #[serde(default)]
        report: Option<String>,
        #[serde(default)]
        page: Option<String>,
        visual: String,
        #[serde(default)]
        x: Option<f64>,
        #[serde(default)]
        y: Option<f64>,
        #[serde(default)]
        width: Option<f64>,
        #[serde(default)]
        height: Option<f64>,
    },
    /// Like `model.measure.create`.
    CreateMeasure {
        table: String,
        name: String,
        expression: String,
        #[serde(default)]
        format_string: Option<String>,
        #[serde(default)]
        display_folder: Option<String>,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        is_hidden: bool,
    },
    /// Like `model.measure.update`.
    UpdateMeasure {
        #[serde(default)]
        measure_id: Option<u64>,
        #[serde(default)]
        table: Option<String>,
        #[serde(default)]
        measure: Option<String>,
        #[serde(default)]
        expression: Option<String>,
        #[serde(default)]
        format_string: Option<String>,
        #[serde(default)]
        format: Option<FormatSpec>,
        #[serde(default)]
        format_string_definition: Option<String>,
        #[serde(default)]
        display_folder: Option<String>,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        is_hidden: Option<bool>,
    },
    /// Like `model.measure.delete` (without `dryRun`).
    DeleteMeasure {
        #[serde(default)]
        measure_id: Option<u64>,
        #[serde(default)]
        table: Option<String>,
        #[serde(default)]
        measure: Option<String>,
    },
    /// Like `model.measure.move` (without `dryRun`).
    MoveMeasure {
        #[serde(default)]
        measure_id: Option<u64>,
        #[serde(default)]
        table: Option<String>,
        #[serde(default)]
        measure: Option<String>,
        home_table: String,
    },
    /// Like `model.relationship.create`.
    CreateRelationship {
        from: ColumnParam,
        to: ColumnParam,
        #[serde(default)]
        from_cardinality: Option<CardinalityParam>,
        #[serde(default)]
        to_cardinality: Option<CardinalityParam>,
        #[serde(default)]
        cross_filtering_behavior: Option<CrossFilterParam>,
        #[serde(default)]
        security_filtering_behavior: Option<SecurityFilterParam>,
        #[serde(default)]
        is_active: Option<bool>,
        #[serde(default)]
        name: Option<String>,
    },
    /// Like `model.relationship.update`.
    UpdateRelationship {
        #[serde(default)]
        relationship_id: Option<u64>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        from_cardinality: Option<CardinalityParam>,
        #[serde(default)]
        to_cardinality: Option<CardinalityParam>,
        #[serde(default)]
        cross_filtering_behavior: Option<CrossFilterParam>,
        #[serde(default)]
        security_filtering_behavior: Option<SecurityFilterParam>,
        #[serde(default)]
        is_active: Option<bool>,
    },
    /// Like `model.relationship.delete` (without `dryRun`).
    DeleteRelationship {
        #[serde(default)]
        relationship_id: Option<u64>,
        #[serde(default)]
        name: Option<String>,
    },
    /// Like `model.column.create`. Without `dataType` the type is inferred
    /// against the document before the group, so the expression cannot use
    /// objects created earlier in the group.
    CreateColumn {
        table: String,
        name: String,
        expression: String,
        #[serde(default)]
        data_type: Option<DataTypeParam>,
        #[serde(default)]
        format_string: Option<String>,
        #[serde(default)]
        display_folder: Option<String>,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        is_hidden: bool,
    },
    /// Like `model.column.update`. Without `dataType` a new expression's
    /// type is inferred against the document before the group.
    UpdateColumn {
        #[serde(default)]
        column_id: Option<u64>,
        #[serde(default)]
        table: Option<String>,
        #[serde(default)]
        column: Option<String>,
        #[serde(default)]
        expression: Option<String>,
        #[serde(default)]
        data_type: Option<DataTypeParam>,
        #[serde(default)]
        format_string: Option<String>,
        #[serde(default)]
        format: Option<FormatSpec>,
        #[serde(default)]
        display_folder: Option<String>,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        is_hidden: Option<bool>,
        #[serde(
            default,
            deserialize_with = "present",
            skip_serializing_if = "Option::is_none"
        )]
        #[schemars(with = "Option<SortByParam>")]
        sort_by_column: Option<Option<SortByParam>>,
        #[serde(
            default,
            deserialize_with = "present",
            skip_serializing_if = "Option::is_none"
        )]
        #[schemars(with = "Option<SummarizeByParam>")]
        summarize_by: Option<Option<SummarizeByParam>>,
        #[serde(
            default,
            deserialize_with = "present",
            skip_serializing_if = "Option::is_none"
        )]
        #[schemars(with = "Option<DataCategoryParam>")]
        data_category: Option<Option<DataCategoryParam>>,
        #[serde(default)]
        is_key: Option<bool>,
    },
    /// Like `model.column.delete` (without `dryRun`).
    DeleteColumn {
        #[serde(default)]
        column_id: Option<u64>,
        #[serde(default)]
        table: Option<String>,
        #[serde(default)]
        column: Option<String>,
        #[serde(default)]
        cascade: bool,
    },
    /// Like `model.table.create`. The columns are inferred against the
    /// document before the group, so the expression cannot use objects
    /// created earlier in the group.
    CreateTable {
        name: String,
        expression: String,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        is_hidden: bool,
    },
    /// Like `model.table.update`. A new expression's columns are inferred
    /// against the document before the group, so it cannot use objects
    /// created earlier in the group; they are merged with the table as it
    /// is when the edit applies.
    UpdateTable {
        #[serde(default)]
        table_id: Option<u64>,
        #[serde(default)]
        table: Option<String>,
        #[serde(default)]
        expression: Option<String>,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        is_hidden: Option<bool>,
    },
    /// Like `model.table.delete` (without `dryRun`).
    DeleteTable {
        #[serde(default)]
        table_id: Option<u64>,
        #[serde(default)]
        table: Option<String>,
    },
    /// Like `model.hierarchy.create`.
    CreateHierarchy {
        table: String,
        name: String,
        levels: Vec<LevelParam>,
        #[serde(default)]
        display_folder: Option<String>,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        is_hidden: bool,
    },
    /// Like `model.hierarchy.delete` (without `dryRun`).
    DeleteHierarchy {
        #[serde(default)]
        hierarchy_id: Option<u64>,
        #[serde(default)]
        table: Option<String>,
        #[serde(default)]
        hierarchy: Option<String>,
    },
    /// Like `model.hierarchy.update`.
    UpdateHierarchy {
        #[serde(default)]
        hierarchy_id: Option<u64>,
        #[serde(default)]
        table: Option<String>,
        #[serde(default)]
        hierarchy: Option<String>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        display_folder: Option<String>,
        #[serde(default)]
        is_hidden: Option<bool>,
        #[serde(default)]
        levels: Option<Vec<UpdateLevelParam>>,
    },
}

/// `doc.applyEdits`.
#[derive(Debug)]
pub struct DocumentApplyEdits;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApplyEditsParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// Edits applied atomically and undone as one history step. Names are
    /// resolved against the document before the first edit.
    pub edits: Vec<EditOperation>,
    /// The history step's label (`doc.history` `undoLabel` and `redoLabel`,
    /// at most 200 characters); default `Apply document edits`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// The longest `doc.applyEdits` label accepted.
const MAX_EDIT_LABEL_CHARS: usize = 200;

impl Command for DocumentApplyEdits {
    type Params = ApplyEditsParams;
    type Output = DocumentEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "doc.applyEdits",
            title: "Apply document edits",
            summary: "Applies a group of document edits atomically as one undoable history step.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "Update a measure and its description",
                    r#"{"docId": "d1", "edits": [{"type": "setMeasureExpression", "measureId": 42, "expression": "SUM(Orders[Amount])"}, {"type": "setDescription", "objectId": 42, "text": "Total amount"}]}"#,
                ),
                (
                    "Rename and edit a measure as one labelled step",
                    r#"{"docId": "d1", "label": "Edit measure 'Sales'", "edits": [{"type": "renameObject", "objectId": 42, "newName": "Sales"}, {"type": "updateMeasure", "measureId": 42, "expression": "SUM(Orders[Amount])"}]}"#,
                ),
            ],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let label = match params.label.as_deref().map(str::trim) {
            None | Some("") => "Apply document edits",
            Some(label) if label.chars().count() > MAX_EDIT_LABEL_CHARS => {
                return Err(OpError::invalid_params(format!(
                    "label: at most {MAX_EDIT_LABEL_CHARS} characters"
                )));
            }
            Some(label) => label,
        };
        let entry = doc(ws, &params.doc_id)?;
        if params.edits.iter().any(|e| {
            matches!(
                e,
                EditOperation::CreateColumn {
                    data_type: None,
                    ..
                } | EditOperation::UpdateColumn {
                    expression: Some(_),
                    data_type: None,
                    ..
                } | EditOperation::UpdateColumn {
                    sort_by_column: Some(Some(_)),
                    ..
                } | EditOperation::CreateTable { .. }
                    | EditOperation::UpdateTable {
                        expression: Some(_),
                        ..
                    }
            )
        }) {
            entry.ensure_loaded(ctx).await?;
        }
        let session = entry.session();
        let mut warnings = Vec::new();
        let mut group = CommandGroup::new(label);
        let relationships = params.edits.iter().any(|e| {
            matches!(
                e,
                EditOperation::CreateRelationship { .. }
                    | EditOperation::UpdateRelationship { .. }
                    | EditOperation::DeleteRelationship { .. }
            )
        });
        for edit in params.edits {
            group = match edit {
                EditOperation::SetMeasureExpression {
                    measure_id,
                    expression,
                } => group.with(SetMeasureExpression {
                    measure: ObjectId(measure_id),
                    expression,
                }),
                EditOperation::SetDescription { object_id, text } => group.with(SetDescription {
                    id: ObjectId(object_id),
                    text,
                }),
                EditOperation::RenameObject {
                    object_id,
                    table,
                    column,
                    measure,
                    expression,
                    new_name,
                } => group.with(RenameObject {
                    object: rename_target(
                        session,
                        object_id,
                        table.as_deref(),
                        column.as_deref(),
                        measure.as_deref(),
                        expression.as_deref(),
                    )?,
                    new_name,
                }),
                EditOperation::SetVisualPosition {
                    report,
                    page,
                    visual,
                    x,
                    y,
                    width,
                    height,
                } => {
                    check_placement(x, y, width, height)?;
                    let (page, index) =
                        visual_target(session, report.as_deref(), page.as_deref(), &visual)?;
                    let visual = page
                        .visuals
                        .get(index)
                        .ok_or_else(|| OpError::not_found("no such visual"))?;
                    group.with(MoveVisual {
                        visual: visual.id,
                        x,
                        y,
                        width,
                        height,
                    })
                }
                EditOperation::CreateMeasure {
                    table,
                    name,
                    expression,
                    format_string,
                    display_folder,
                    description,
                    is_hidden,
                } => {
                    let new = NewMeasure {
                        table,
                        name,
                        expression,
                        format_string,
                        display_folder,
                        description,
                        is_hidden,
                    };
                    group.with(create_measure(session, new, &mut warnings)?)
                }
                EditOperation::UpdateMeasure {
                    measure_id,
                    table,
                    measure,
                    expression,
                    format_string,
                    format,
                    format_string_definition,
                    display_folder,
                    description,
                    is_hidden,
                } => {
                    let id =
                        measure_target(session, measure_id, table.as_deref(), measure.as_deref())?;
                    let changes = MeasureChanges {
                        expression,
                        format_string,
                        format,
                        format_string_definition,
                        display_folder,
                        description,
                        is_hidden,
                    };
                    group.with(update_measure(session, id, changes, &mut warnings)?)
                }
                EditOperation::DeleteMeasure {
                    measure_id,
                    table,
                    measure,
                } => group.with(DeleteMeasure {
                    measure: measure_target(
                        session,
                        measure_id,
                        table.as_deref(),
                        measure.as_deref(),
                    )?,
                }),
                EditOperation::MoveMeasure {
                    measure_id,
                    table,
                    measure,
                    home_table,
                } => group.with(MoveMeasureObject {
                    measure: measure_target(
                        session,
                        measure_id,
                        table.as_deref(),
                        measure.as_deref(),
                    )?,
                    table: model_object(session, None, Some(&home_table), None, None)?,
                }),
                EditOperation::CreateRelationship {
                    from,
                    to,
                    from_cardinality,
                    to_cardinality,
                    cross_filtering_behavior,
                    security_filtering_behavior,
                    is_active,
                    name,
                } => group.with(create_relationship(
                    session,
                    NewRelationship {
                        from,
                        to,
                        from_cardinality,
                        to_cardinality,
                        cross_filtering_behavior,
                        security_filtering_behavior,
                        is_active,
                        name,
                    },
                )),
                EditOperation::UpdateRelationship {
                    relationship_id,
                    name,
                    from_cardinality,
                    to_cardinality,
                    cross_filtering_behavior,
                    security_filtering_behavior,
                    is_active,
                } => {
                    let id = relationship_target(session, relationship_id, name.as_deref())?;
                    let changes = RelationshipChanges {
                        from_cardinality,
                        to_cardinality,
                        cross_filtering_behavior,
                        security_filtering_behavior,
                        is_active,
                    };
                    group.with(update_relationship(id, changes)?)
                }
                EditOperation::DeleteRelationship {
                    relationship_id,
                    name,
                } => group.with(DeleteRelationship {
                    relationship: relationship_target(session, relationship_id, name.as_deref())?,
                }),
                EditOperation::CreateColumn {
                    table,
                    name,
                    expression,
                    data_type,
                    format_string,
                    display_folder,
                    description,
                    is_hidden,
                } => {
                    let new = NewColumn {
                        table,
                        name,
                        expression,
                        data_type,
                        format_string,
                        display_folder,
                        description,
                        is_hidden,
                    };
                    group.with(create_column(session, new)?.0)
                }
                EditOperation::UpdateColumn {
                    column_id,
                    table,
                    column,
                    expression,
                    data_type,
                    format_string,
                    format,
                    display_folder,
                    description,
                    is_hidden,
                    sort_by_column,
                    summarize_by,
                    data_category,
                    is_key,
                } => {
                    let id =
                        column_target(session, column_id, table.as_deref(), column.as_deref())?;
                    let changes = ColumnChanges {
                        expression,
                        data_type,
                        format_string,
                        format,
                        display_folder,
                        description,
                        is_hidden,
                        sort_by_column: sort_by_change(sort_by_column),
                        summarize_by,
                        data_category,
                        is_key,
                    };
                    group.with(update_column(session, id, changes)?.0)
                }
                EditOperation::DeleteColumn {
                    column_id,
                    table,
                    column,
                    cascade,
                } => {
                    let column =
                        column_target(session, column_id, table.as_deref(), column.as_deref())?;
                    if cascade {
                        group.with(DeleteColumnCascade { column })
                    } else {
                        group.with(DeleteColumn { column })
                    }
                }
                EditOperation::CreateTable {
                    name,
                    expression,
                    description,
                    is_hidden,
                } => group.with(create_table(
                    session,
                    NewTable {
                        name,
                        expression,
                        description,
                        is_hidden,
                    },
                )?),
                EditOperation::UpdateTable {
                    table_id,
                    table,
                    expression,
                    description,
                    is_hidden,
                } => {
                    let id = table_target(session, table_id, table.as_deref())?;
                    let changes = TableChanges {
                        expression,
                        description,
                        is_hidden,
                    };
                    group.with(update_table(session, id, changes)?)
                }
                EditOperation::DeleteTable { table_id, table } => group.with(DeleteTable {
                    table: table_target(session, table_id, table.as_deref())?,
                }),
                EditOperation::CreateHierarchy {
                    table,
                    name,
                    levels,
                    display_folder,
                    description,
                    is_hidden,
                } => group.with(create_hierarchy(
                    session,
                    NewHierarchy {
                        table,
                        name,
                        levels,
                        display_folder,
                        description,
                        is_hidden,
                    },
                )?),
                EditOperation::DeleteHierarchy {
                    hierarchy_id,
                    table,
                    hierarchy,
                } => group.with(DeleteHierarchy {
                    hierarchy: hierarchy_target(
                        session,
                        hierarchy_id,
                        table.as_deref(),
                        hierarchy.as_deref(),
                    )?,
                }),
                EditOperation::UpdateHierarchy {
                    hierarchy_id,
                    table,
                    hierarchy,
                    name,
                    description,
                    display_folder,
                    is_hidden,
                    levels,
                } => {
                    let id = hierarchy_target(
                        session,
                        hierarchy_id,
                        table.as_deref(),
                        hierarchy.as_deref(),
                    )?;
                    let changes = HierarchyChanges {
                        name,
                        description,
                        display_folder,
                        is_hidden,
                        levels,
                    };
                    group.with(update_hierarchy(session, id, changes)?)
                }
            };
        }
        if relationships {
            refuse_invalid(&session.validate_relationship_edit(&group))?;
        }
        let result = session.execute_document_command(group).await?;
        let mut out = DocumentEditOut::committed(ctx, &entry, &result);
        out.warnings = warnings;
        Ok(out)
    }
}

/// A problem `model.relationship.validate` finds.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RelationshipIssueOut {
    /// `REL001`: the model refuses the edit (a relationship within one
    /// table, two joining the same columns, two active ones between two
    /// tables, a missing column, …); `REL002`: an active relationship that
    /// adds a second active filter path between two tables; `REL003`:
    /// duplicate values in the loaded data on a one side (an error), or a
    /// one side whose data is not loaded (a warning); `REL004`: blank values
    /// in the loaded data on a one side.
    pub code: String,
    pub message: String,
    /// The relationship it is about (absent for one not created yet).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relationship_id: Option<u64>,
}

/// `list` as output; `created`: the edit creates the relationship, whose id
/// is not known before it is applied.
fn issues(list: &[EditIssue], created: bool) -> Vec<RelationshipIssueOut> {
    list.iter()
        .map(|i| RelationshipIssueOut {
            code: i.code.to_owned(),
            message: i.message.clone(),
            relationship_id: i.object.filter(|_| !created).map(ObjectId::get),
        })
        .collect()
}

/// Refuses an edit that adds an ambiguous active filter path (`REL002`) or
/// whose one side has duplicate (`REL003`) or blank (`REL004`) values in
/// the loaded data; what the model itself refuses (`REL001`) fails when it
/// runs, with its own error code.
fn refuse_invalid(check: &RelationshipCheck) -> Result<(), OpError> {
    let invalid: Vec<&EditIssue> = check.errors.iter().filter(|e| e.code != "REL001").collect();
    if invalid.is_empty() {
        return Ok(());
    }
    Err(OpError::invalid_params(
        invalid
            .iter()
            .map(|e| e.message.as_str())
            .collect::<Vec<_>>()
            .join("; "),
    )
    .with_data(json!({"errors": invalid.iter().map(|e| json!({"code": e.code, "message": e.message})).collect::<Vec<_>>()})))
}

/// The relationship edit `model.relationship.validate` checks.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "type",
    deny_unknown_fields
)]
pub enum RelationshipEditParam {
    /// Like `model.relationship.create`.
    Create {
        from: ColumnParam,
        to: ColumnParam,
        #[serde(default)]
        from_cardinality: Option<CardinalityParam>,
        #[serde(default)]
        to_cardinality: Option<CardinalityParam>,
        #[serde(default)]
        cross_filtering_behavior: Option<CrossFilterParam>,
        #[serde(default)]
        security_filtering_behavior: Option<SecurityFilterParam>,
        #[serde(default)]
        is_active: Option<bool>,
        #[serde(default)]
        name: Option<String>,
    },
    /// Like `model.relationship.update`.
    Update {
        #[serde(default)]
        relationship_id: Option<u64>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        from_cardinality: Option<CardinalityParam>,
        #[serde(default)]
        to_cardinality: Option<CardinalityParam>,
        #[serde(default)]
        cross_filtering_behavior: Option<CrossFilterParam>,
        #[serde(default)]
        security_filtering_behavior: Option<SecurityFilterParam>,
        #[serde(default)]
        is_active: Option<bool>,
    },
    /// Like `model.relationship.delete`.
    Delete {
        #[serde(default)]
        relationship_id: Option<u64>,
        #[serde(default)]
        name: Option<String>,
    },
}

/// `model.relationship.validate`.
#[derive(Debug)]
pub struct ModelRelationshipValidate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ValidateRelationshipParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The edit to check, as `model.relationship.create`, `.update` or
    /// `.delete` would make it.
    pub edit: RelationshipEditParam,
}

/// The cardinality and cross-filter direction Desktop picks from the loaded
/// data for two columns: one-to-one with `bothDirections` when both have
/// unique, non-blank values, many-to-one (or one-to-many) towards the one
/// that has, else many-to-many; `oneDirection` but for one-to-one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SuggestedRelationshipOut {
    /// `many` or `one`.
    pub from_cardinality: String,
    /// `many` or `one`.
    pub to_cardinality: String,
    /// `oneDirection` or `bothDirections`.
    pub cross_filtering_behavior: String,
}

impl From<SuggestedRelationship> for SuggestedRelationshipOut {
    fn from(s: SuggestedRelationship) -> Self {
        Self {
            from_cardinality: s.from_cardinality.as_str().to_owned(),
            to_cardinality: s.to_cardinality.as_str().to_owned(),
            cross_filtering_behavior: s.cross_filtering_behavior.as_str().to_owned(),
        }
    }
}

/// Result of `model.relationship.validate`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RelationshipValidateOut {
    /// No errors: the edit can be applied (warnings do not stop it).
    pub valid: bool,
    /// What stops the edit.
    pub errors: Vec<RelationshipIssueOut>,
    /// What the edit would leave to look at.
    pub warnings: Vec<RelationshipIssueOut>,
    /// Create and update: the cardinality and cross-filter direction the
    /// loaded data suggests for the relationship's two columns, as Desktop
    /// preselects them (absent when either column has no data loaded).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested: Option<SuggestedRelationshipOut>,
}

/// What the loaded data suggests for a relationship from `from` to `to`;
/// `None` when either column has no data loaded.
fn suggestion(
    session: &Session,
    from: &ColumnRef,
    to: &ColumnRef,
) -> Option<SuggestedRelationshipOut> {
    session
        .suggest_relationship(from, to)
        .ok()
        .flatten()
        .map(Into::into)
}

impl Command for ModelRelationshipValidate {
    type Params = ValidateRelationshipParams;
    type Output = RelationshipValidateOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.relationship.validate",
            title: "Validate a relationship edit",
            summary: "Checks a relationship create, update or delete without applying it (model rules, ambiguous paths, duplicate or blank one-side keys); suggests a cardinality from the data.",
            category: Category::Edit,
            examples: &[
                (
                    "Activate a second date relationship",
                    r#"{"docId": "d1", "edit": {"type": "update", "relationshipId": 7, "isActive": true}}"#,
                ),
                (
                    "A new relationship",
                    r#"{"docId": "d1", "edit": {"type": "create", "from": {"table": "Returns", "column": "Order ID"}, "to": {"table": "Orders", "column": "Order ID"}}}"#,
                ),
            ],
            since: SINCE_0_4_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        // Duplicate keys are found in the loaded data: the automatic first load.
        let entry = loaded_doc(ws, &params.doc_id, ctx).await?;
        resolve::require_model(&entry)?;
        let session = entry.session();
        let (check, created, suggested) = match params.edit {
            RelationshipEditParam::Create {
                from,
                to,
                from_cardinality,
                to_cardinality,
                cross_filtering_behavior,
                security_filtering_behavior,
                is_active,
                name,
            } => {
                let command = create_relationship(
                    session,
                    NewRelationship {
                        from,
                        to,
                        from_cardinality,
                        to_cardinality,
                        cross_filtering_behavior,
                        security_filtering_behavior,
                        is_active,
                        name,
                    },
                );
                let r = &command.relationship;
                let suggested = suggestion(session, &r.from, &r.to);
                (
                    session.validate_relationship_edit(&command),
                    true,
                    suggested,
                )
            }
            RelationshipEditParam::Update {
                relationship_id,
                name,
                from_cardinality,
                to_cardinality,
                cross_filtering_behavior,
                security_filtering_behavior,
                is_active,
            } => {
                let id = relationship_target(session, relationship_id, name.as_deref())?;
                let command = update_relationship(
                    id,
                    RelationshipChanges {
                        from_cardinality,
                        to_cardinality,
                        cross_filtering_behavior,
                        security_filtering_behavior,
                        is_active,
                    },
                )?;
                let suggested = find_relationship(session, id)
                    .and_then(|r| suggestion(session, &r.from, &r.to));
                (
                    session.validate_relationship_edit(&command),
                    false,
                    suggested,
                )
            }
            RelationshipEditParam::Delete {
                relationship_id,
                name,
            } => {
                let id = relationship_target(session, relationship_id, name.as_deref())?;
                (
                    session.validate_relationship_edit(&DeleteRelationship { relationship: id }),
                    false,
                    None,
                )
            }
        };
        Ok(RelationshipValidateOut {
            valid: check.is_valid(),
            errors: issues(&check.errors, created),
            warnings: issues(&check.warnings, created),
            suggested,
        })
    }
}

/// `model.relationship.detect`.
#[derive(Debug)]
pub struct ModelRelationshipDetect;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DetectRelationshipsParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// Create the relationships found, as one undoable edit. Default
    /// `false`: only list them.
    #[serde(default)]
    pub apply: bool,
    /// Only pairs with at least one of these tables (the tables a refresh
    /// just loaded); default all tables.
    #[serde(default)]
    pub tables: Option<Vec<String>>,
}

/// A relationship `model.relationship.detect` finds.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DetectedRelationshipOut {
    /// The many side (of a one-to-one, the smaller table).
    pub from: ColumnParam,
    /// The one side.
    pub to: ColumnParam,
    /// `many` or `one`.
    pub from_cardinality: String,
    /// `one`.
    pub to_cardinality: String,
    /// `oneDirection`, or `bothDirections` for one-to-one.
    pub cross_filtering_behavior: String,
    /// Always `true`: ambiguous ones are skipped.
    pub is_active: bool,
    /// Distinct non-blank values of `from` also in `to`.
    pub matched_values: usize,
    /// Distinct non-blank values of `from`.
    pub from_values: usize,
    /// With `apply`: the created relationship's id and name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relationship_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Two columns with the same name `model.relationship.detect` leaves alone.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SkippedPairOut {
    pub from: ColumnParam,
    pub to: ColumnParam,
    /// Why: data types that differ, no unique side (many-to-many is never
    /// detected), too few matching values, tables already related, or a
    /// second active filter path between two tables.
    pub reason: String,
}

/// Result of `model.relationship.detect`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RelationshipDetectOut {
    /// The new relationships, in the order they are created.
    pub relationships: Vec<DetectedRelationshipOut>,
    /// Same-named column pairs left alone, with the reason.
    pub skipped: Vec<SkippedPairOut>,
    /// Tables that were not looked at because their data is not loaded:
    /// refresh them first.
    pub unloaded: Vec<String>,
    /// Whether the relationships were created (`apply` and at least one).
    pub applied: bool,
    /// After `apply`: the document's state as for any edit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edit: Option<DocumentEditOut>,
}

impl Command for ModelRelationshipDetect {
    type Params = DetectRelationshipsParams;
    type Output = RelationshipDetectOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.relationship.detect",
            title: "Autodetect relationships",
            summary: "Finds relationships as Desktop's Autodetect: same-named columns, one side unique and non-blank in the loaded data, no ambiguous path; apply creates them as one undo step.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "List the relationships autodetect would add",
                    r#"{"docId": "d1"}"#,
                ),
                ("Create them", r#"{"docId": "d1", "apply": true}"#),
                (
                    "After loading new tables",
                    r#"{"docId": "d1", "apply": true, "tables": ["Returns"]}"#,
                ),
            ],
            since: SINCE_0_6_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = loaded_doc(ws, &params.doc_id, ctx).await?;
        resolve::require_model(&entry)?;
        let session = entry.session();
        let detection = session.detect_relationships(params.tables.as_deref())?;
        let end = |c: &ColumnRef| ColumnParam {
            table: c.table.clone(),
            column: c.column.clone(),
        };
        let mut relationships: Vec<DetectedRelationshipOut> = detection
            .relationships
            .iter()
            .map(|d| {
                let r = &d.relationship;
                DetectedRelationshipOut {
                    from: end(&r.from),
                    to: end(&r.to),
                    from_cardinality: r.from_cardinality.as_str().to_owned(),
                    to_cardinality: r.to_cardinality.as_str().to_owned(),
                    cross_filtering_behavior: r.cross_filtering_behavior.as_str().to_owned(),
                    is_active: r.is_active,
                    matched_values: d.matched_values,
                    from_values: d.from_values,
                    relationship_id: None,
                    name: None,
                }
            })
            .collect();
        let mut out = RelationshipDetectOut {
            relationships: Vec::new(),
            skipped: detection
                .skipped
                .iter()
                .map(|s| SkippedPairOut {
                    from: end(&s.from),
                    to: end(&s.to),
                    reason: s.reason.clone(),
                })
                .collect(),
            unloaded: detection.unloaded.clone(),
            applied: false,
            edit: None,
        };
        if params.apply && !detection.relationships.is_empty() {
            let mut names: Vec<String> = Vec::new();
            let mut edits: Vec<EditOperation> = Vec::new();
            for d in &detection.relationships {
                let r = &d.relationship;
                let mut name = session.new_relationship_name();
                // The session checks the document only, not the names given
                // to these edits.
                for _ in 0..8 {
                    if !names.iter().any(|n| names_eq(n, &name)) {
                        break;
                    }
                    name = session.new_relationship_name();
                }
                names.push(name.clone());
                edits.push(EditOperation::CreateRelationship {
                    from: end(&r.from),
                    to: end(&r.to),
                    from_cardinality: Some(cardinality_param(&r.from_cardinality)),
                    to_cardinality: Some(cardinality_param(&r.to_cardinality)),
                    cross_filtering_behavior: Some(match r.cross_filtering_behavior {
                        CrossFilter::BothDirections => CrossFilterParam::BothDirections,
                        _ => CrossFilterParam::OneDirection,
                    }),
                    security_filtering_behavior: Some(match r.security_filtering_behavior {
                        SecurityFilteringBehavior::BothDirections => {
                            SecurityFilterParam::BothDirections
                        }
                        SecurityFilteringBehavior::None => SecurityFilterParam::None,
                        _ => SecurityFilterParam::OneDirection,
                    }),
                    is_active: Some(r.is_active),
                    name: Some(name),
                });
            }
            let count = edits.len();
            // Created through doc.applyEdits, and journaled as it: a recovery
            // replay creates these relationships, whatever data is loaded then.
            let apply = ApplyEditsParams {
                doc_id: params.doc_id.clone(),
                edits,
                label: Some(format!(
                    "Autodetect {count} relationship{}",
                    if count == 1 { "" } else { "s" }
                )),
            };
            let journal = serde_json::to_value(&apply)
                .map_err(|e| OpError::internal(format!("journal: {e}")))?;
            let edit = DocumentApplyEdits::run(ws, apply, ctx).await?;
            ctx.journal_as(DocumentApplyEdits::meta().id, journal);
            let document = session.document();
            if let Some(model) = document.model.as_ref() {
                for (detected, name) in relationships.iter_mut().zip(&names) {
                    if let Some(r) = model.relationships.iter().find(|r| names_eq(&r.name, name)) {
                        detected.relationship_id = Some(r.id.get());
                        detected.name = Some(r.name.clone());
                    }
                }
            }
            out.applied = true;
            out.edit = Some(edit);
        }
        out.relationships = relationships;
        Ok(out)
    }
}

fn cardinality_param(c: &Cardinality) -> CardinalityParam {
    match c {
        Cardinality::One => CardinalityParam::One,
        _ => CardinalityParam::Many,
    }
}

/// `doc.undo`.
#[derive(Debug)]
pub struct DocumentUndo;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DocumentParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
}

impl Command for DocumentUndo {
    type Params = DocumentParams;
    type Output = DocumentEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "doc.undo",
            title: "Undo document edit",
            summary: "Undoes the latest document edit.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[("Undo the latest edit", r#"{"docId": "d1"}"#)],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        let result = entry.session().undo_document_command().await?;
        Ok(DocumentEditOut::committed(ctx, &entry, &result))
    }
}

/// `doc.redo`.
#[derive(Debug)]
pub struct DocumentRedo;

impl Command for DocumentRedo {
    type Params = DocumentParams;
    type Output = DocumentEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "doc.redo",
            title: "Redo document edit",
            summary: "Reapplies the latest undone document edit.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[("Redo the latest undone edit", r#"{"docId": "d1"}"#)],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        let result = entry.session().redo_document_command().await?;
        Ok(DocumentEditOut::committed(ctx, &entry, &result))
    }
}

/// `doc.history`.
#[derive(Debug)]
pub struct DocumentHistory;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DocumentHistoryOut {
    pub revision: u64,
    pub dirty: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub undo_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub redo_label: Option<String>,
}

impl Command for DocumentHistory {
    type Params = DocumentParams;
    type Output = DocumentHistoryOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "doc.history",
            title: "Document edit history",
            summary: "Returns the document revision, dirty state and undo/redo availability.",
            category: Category::Edit,
            examples: &[("Current edit history", r#"{"docId": "d1"}"#)],
            ..BASE
        }
    }

    async fn run(
        ws: &Workspace,
        params: Self::Params,
        _ctx: &Ctx,
    ) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        let session = entry.session();
        let history = session.document_history();
        Ok(DocumentHistoryOut {
            revision: history.revision,
            dirty: history.dirty,
            can_undo: history.can_undo,
            can_redo: history.can_redo,
            undo_label: history.undo_label,
            redo_label: history.redo_label,
        })
    }
}

/// `doc.save`.
#[derive(Debug)]
pub struct DocumentSave;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DocumentSaveParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// Save even if project files changed on disk since the open or last
    /// save: files DashCraft writes get the document's version, other
    /// files are kept. Without it such a save fails with `conflict`.
    #[serde(default)]
    pub overwrite: bool,
}

/// How a project file changed on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum FileChangeKind {
    Added,
    Modified,
    Removed,
}

/// A project file changed on disk by another program.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileChangeOut {
    /// Path relative to the project folder.
    pub path: String,
    pub change: FileChangeKind,
}

impl From<pbi_core::FileChange> for FileChangeOut {
    fn from(c: pbi_core::FileChange) -> Self {
        Self {
            path: c.path,
            change: match c.change {
                pbi_core::ChangeKind::Added => FileChangeKind::Added,
                pbi_core::ChangeKind::Modified => FileChangeKind::Modified,
                pbi_core::ChangeKind::Removed => FileChangeKind::Removed,
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DocumentSaveOut {
    /// The project folder.
    pub project_dir: String,
    /// Files written, relative to the project folder.
    pub written: Vec<String>,
    /// Files deleted (e.g. the `.tmdl` file of a renamed table).
    pub deleted: Vec<String>,
    /// Files changed on disk since the open or last save (only with
    /// `overwrite`).
    pub overwritten: Vec<FileChangeOut>,
    /// The revision saved.
    pub revision: u64,
    /// Whether the document has edits after the save (always `false`).
    pub dirty: bool,
}

impl Command for DocumentSave {
    type Params = DocumentSaveParams;
    type Output = DocumentSaveOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "doc.save",
            title: "Save",
            summary: "Saves the edits into the opened PBIP project, writing only changed files; files changed on disk since the open are a conflict unless overwrite.",
            category: Category::Edit,
            mutates_document: true,
            writes_files: true,
            examples: &[
                ("Save the edits", r#"{"docId": "d1"}"#),
                (
                    "Save over external changes",
                    r#"{"docId": "d1", "overwrite": true}"#,
                ),
            ],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        let session = entry.session();
        let opened = session.opened();
        let root = opened
            .container
            .root_dir()
            .filter(|_| opened.document.source.format == pbi_model::SourceFormat::Pbip);
        let Some(root) = root else {
            return Err(OpError::unsupported(
                "cannot save: only a PBIP project opened from a folder can be saved in place; use doc.saveAs to save it as a new PBIP project",
            ));
        };
        // Every file written lies under the project folder (the save refuses
        // other paths and symbolic links).
        let project_dir = ws.policy().check_write(root)?;
        let was_dirty = session.is_document_dirty();
        let report = session.save(params.overwrite).await.map_err(|e| {
            let mut e = OpError::from(e);
            if e.message.ends_with("save it as a new PBIP project instead") {
                e.message.push_str(" with doc.saveAs");
            }
            e
        })?;
        let dirty = session.is_document_dirty();
        if was_dirty && !dirty {
            ctx.doc_changed(DocChangedEvent {
                doc_id: entry.id().to_owned(),
                command: ctx.command().unwrap_or_default().to_owned(),
                revision: report.revision,
                dirty,
                changes: Vec::new(),
                path: None,
                reloaded: false,
            });
        }
        Ok(DocumentSaveOut {
            project_dir: shown_dir(&project_dir),
            written: report.written,
            deleted: report.deleted,
            overwritten: report
                .overwritten
                .into_iter()
                .map(FileChangeOut::from)
                .collect(),
            revision: report.revision,
            dirty,
        })
    }
}

/// `doc.saveAs`.
#[derive(Debug)]
pub struct DocumentSaveAs;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DocumentSaveAsParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The new project folder (created if missing; must be empty unless
    /// `overwrite`).
    pub out_dir: std::path::PathBuf,
    /// Write into a non-empty folder (files with the same paths are
    /// replaced, others kept).
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DocumentSaveAsOut {
    /// The new project folder.
    pub project_dir: String,
    /// The project's `.pbip` file, relative to `projectDir`.
    pub pbip_file: String,
    /// Files written, relative to `projectDir`.
    pub files: Vec<String>,
    pub bytes: u64,
    /// The format the document had before (`pbix`, `pbit`, `pbip`, …).
    pub previous_format: String,
    /// The revision saved.
    pub revision: u64,
    /// Whether the document has edits after the save (always `false`).
    pub dirty: bool,
    /// What the new project does not carry over (imported data, a local
    /// data cache).
    pub warnings: Vec<String>,
}

impl Command for DocumentSaveAs {
    type Params = DocumentSaveAsParams;
    type Output = DocumentSaveAsOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "doc.saveAs",
            title: "Save As",
            summary: "Saves the document, edits included, as a new PBIP project from any format and continues editing there: later doc.save writes to it; imported data is not carried over.",
            category: Category::Edit,
            mutates_document: true,
            writes_files: true,
            long_running: true,
            examples: &[
                (
                    "Save as a new project",
                    r#"{"docId": "d1", "outDir": "target/tmp/acme-copy"}"#,
                ),
                (
                    "Into an existing folder",
                    r#"{"docId": "d1", "outDir": "target/tmp/acme-copy", "overwrite": true}"#,
                ),
            ],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let out_dir = super::export::check_out_dir(ws, &params.out_dir, params.overwrite)?;
        let entry = doc(ws, &params.doc_id)?;
        let session = entry.session();
        let report = session.save_as(out_dir.path(), params.overwrite).await?;
        let mut warnings = Vec::new();
        if report.data_not_carried {
            warnings.push(
                "the imported data of the source is not carried over: refresh the project from its data sources".to_owned(),
            );
        }
        if report.cache_not_copied {
            warnings.push(
                "the local data cache (.pbi/cache.abf) of the source is not copied: refresh the project from its data sources".to_owned(),
            );
        }
        // The reread project's folder (absolute), as doc.save reports it.
        let project_dir = session.opened().container.root_dir().map_or_else(
            || out_dir.path().to_path_buf(),
            std::path::Path::to_path_buf,
        );
        entry.relocate(
            project_dir.join(&report.pbip_file),
            params
                .out_dir
                .join(&report.pbip_file)
                .to_string_lossy()
                .into_owned(),
        );
        let dirty = session.is_document_dirty();
        ctx.doc_changed(DocChangedEvent {
            doc_id: entry.id().to_owned(),
            command: ctx.command().unwrap_or_default().to_owned(),
            revision: report.revision,
            dirty,
            changes: Vec::new(),
            path: Some(entry.shown_path()),
            reloaded: false,
        });
        Ok(DocumentSaveAsOut {
            project_dir: shown_dir(&project_dir),
            pbip_file: report.pbip_file,
            files: report.written,
            bytes: report.bytes,
            previous_format: report.previous_format.as_str().to_owned(),
            revision: report.revision,
            dirty,
            warnings,
        })
    }
}

/// An absolute folder as people write it: without the `\\?\` prefix that
/// canonicalizing adds on Windows.
fn shown_dir(path: &std::path::Path) -> String {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        rest.to_owned()
    } else {
        text.into_owned()
    }
}
