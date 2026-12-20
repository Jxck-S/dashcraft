//! Report page, visual and field-well authoring commands.

use pbi_model::{
    AddPage, AddVisual, AddVisualField, ChangeVisualType, DeletePage, DeleteVisual, FieldExpr,
    HistoryResult, MoveVisualField, ObjectId, Page, Position, RemoveVisualField, RenamePage,
    Report, Visual, has_series_y_exclusion, names_eq, well_summarizes_columns,
    wells_for_visual_type,
};
use pbi_session::Session;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::edit::{DocumentEditOut, visual_target};
use super::{BASE, SINCE_0_4_0, doc};
use crate::command::{Category, Command, CommandMeta};
use crate::ctx::Ctx;
use crate::error::OpError;
use crate::resolve;
use crate::workspace::{DocEntry, Workspace};

// ---------------------------------------------------------------------------
// Shared outputs & helpers
// ---------------------------------------------------------------------------

/// Capability metadata for one data role on a visual type.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct VisualWellOut {
    pub role: String,
    pub display_name: String,
    pub max_fields: usize,
    pub accepts_measures: bool,
}

/// Result of `report.visual.wells`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct VisualWellsOut {
    pub visual_type: String,
    pub has_series_y_exclusion: bool,
    pub wells: Vec<VisualWellOut>,
}

/// One bound projection returned by visual authoring commands.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BoundFieldOut {
    pub role: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub table: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    pub is_measure: bool,
}

/// Result of visual authoring commands (`visual.add`, `changeType`, field edits).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct VisualEditOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    pub page: String,
    pub visual: String,
    pub visual_type: String,
    pub fields: Vec<BoundFieldOut>,
}

/// Result of page creation and rename commands (`page.add`, `page.rename`).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PageEditOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    pub page: String,
    pub display_name: String,
}

async fn apply_visual_edit(
    ws: &Workspace,
    ctx: &Ctx,
    doc_id: &str,
    report: Option<&str>,
    page: Option<&str>,
    visual_name: &str,
    cmd: impl pbi_model::Command + 'static,
) -> Result<VisualEditOut, OpError> {
    let entry = doc(ws, doc_id)?;
    let result = entry.session().execute_document_command(cmd).await?;
    visual_edit_out(ctx, &entry, &result, report, page, visual_name)
}

fn visual_edit_out(
    ctx: &Ctx,
    entry: &DocEntry,
    result: &HistoryResult,
    report: Option<&str>,
    page: Option<&str>,
    visual_name: &str,
) -> Result<VisualEditOut, OpError> {
    let edit = DocumentEditOut::committed(ctx, entry, result);
    let session = entry.session();
    let ri = resolve::report_index(session, report)?;
    let rep = resolve::report_at(session, ri)?;
    let pi = resolve::page_index(&rep, page)?;
    let pg = rep
        .pages
        .get(pi)
        .ok_or_else(|| OpError::not_found("no such page"))?;
    let v = resolve::visual(pg, visual_name)?;
    let fields = v
        .projections
        .iter()
        .map(|p| BoundFieldOut {
            role: p.role.clone(),
            label: p.label().to_owned(),
            table: p.field.entity().map(str::to_owned),
            field: p.field.property().map(str::to_owned),
            is_measure: p.field.is_measure(),
        })
        .collect();
    Ok(VisualEditOut {
        changed: edit.changed,
        revision: edit.revision,
        dirty: edit.dirty,
        changed_object_ids: edit.changed_object_ids,
        page: pg.name.clone(),
        visual: v.name.clone(),
        visual_type: v.visual_type.clone(),
        fields,
    })
}

fn page_target(
    session: &Session,
    report: Option<&str>,
    page: Option<&str>,
) -> Result<(Report, usize, Page), OpError> {
    let ri = resolve::report_index(session, report)?;
    let rep = resolve::report_at(session, ri)?;
    let pi = resolve::page_index(&rep, page)?;
    let pg = rep
        .pages
        .get(pi)
        .cloned()
        .ok_or_else(|| OpError::not_found("no such page"))?;
    Ok((rep, pi, pg))
}

fn parse_field_ref(session: &Session, report_idx: usize, raw: &str) -> Result<FieldExpr, OpError> {
    let text = raw.trim();
    if let Some(measure) = text.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let name = measure.replace("]]", "]");
        if name.trim().is_empty() {
            return Err(OpError::invalid_params("field measure name is empty"));
        }
        return Ok(FieldExpr::measure("", name));
    }
    let (table, prop) = if let Some(bracket) = text.find('[') {
        let Some(inner) = text.get(bracket + 1..).and_then(|s| s.strip_suffix(']')) else {
            return Err(OpError::invalid_params(format!(
                "invalid field reference '{raw}': expected Table[Field], [Measure] or Table.Field"
            )));
        };
        let t = text[..bracket].trim();
        let t = t
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .map(|s| s.replace("''", "'"))
            .unwrap_or_else(|| t.to_owned());
        (t, inner.replace("]]", "]"))
    } else if let Some((t, p)) = text.split_once('.') {
        (t.trim().to_owned(), p.trim().to_owned())
    } else {
        return Err(OpError::invalid_params(format!(
            "invalid field reference '{raw}': expected Table[Field], [Measure] or Table.Field"
        )));
    };
    if table.is_empty() || prop.trim().is_empty() {
        return Err(OpError::invalid_params(format!(
            "invalid field reference '{raw}': missing table or field name"
        )));
    }
    // Check whether (table, prop) names a measure in the model or report.
    let doc = session.document();
    let is_model_measure = doc
        .model
        .as_ref()
        .and_then(|m| m.table(&table))
        .is_some_and(|t| t.measure(&prop).is_some());
    let is_report_measure = doc
        .reports
        .get(report_idx)
        .and_then(|r| r.measure(&prop))
        .is_some_and(|m| names_eq(&m.table, &table));
    if is_model_measure || is_report_measure {
        Ok(FieldExpr::measure(table, prop))
    } else {
        Ok(FieldExpr::column(table, prop))
    }
}

/// Refuses a column (an implicit measure) in a well that summarizes
/// columns when the model discourages implicit measures (M11.10).
fn check_implicit_measure(
    session: &Session,
    visual_type: &str,
    role: &str,
    field: &FieldExpr,
) -> Result<(), OpError> {
    if field.is_measure() || !well_summarizes_columns(visual_type, role) {
        return Ok(());
    }
    let document = session.document();
    let Some(model) = document.model.as_ref() else {
        return Ok(());
    };
    // A field parameter's column switches between fields; it is not summarized.
    let is_field_parameter = field
        .entity()
        .and_then(|t| model.table(t))
        .is_some_and(pbi_core::field_parameter::is_field_parameter);
    if model.discourage_implicit_measures && !is_field_parameter {
        return Err(OpError::invalid_params(format!(
            "the model discourages implicit measures: the '{role}' well of a {visual_type} takes measures, not columns to summarize"
        )));
    }
    Ok(())
}

fn next_page_display_name(report: &Report) -> String {
    let mut n = 1usize;
    loop {
        let candidate = format!("Page {n}");
        if !report
            .pages
            .iter()
            .any(|p| names_eq(&p.display_name, &candidate))
        {
            return candidate;
        }
        n += 1;
    }
}

fn check_rect(x: f64, y: f64, width: f64, height: f64) -> Result<(), OpError> {
    if !x.is_finite() || !y.is_finite() {
        return Err(OpError::invalid_params("x and y must be finite numbers"));
    }
    if !(width.is_finite() && width > 0.0 && height.is_finite() && height > 0.0) {
        return Err(OpError::invalid_params(
            "width and height must be positive finite numbers",
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// report.visual.wells
// ---------------------------------------------------------------------------

/// `report.visual.wells`.
#[derive(Debug)]
pub struct ReportVisualWells;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VisualWellsParams {
    /// PBIR `visualType` (e.g. `clusteredColumnChart`, `card`, `slicer`).
    pub visual_type: String,
}

impl Command for ReportVisualWells {
    type Params = VisualWellsParams;
    type Output = VisualWellsOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "report.visual.wells",
            title: "List visual field wells",
            summary: "Returns the data roles, limits and measure support of a visual type.",
            category: Category::Inspect,
            examples: &[(
                "Clustered column chart wells",
                r#"{"visualType": "clusteredColumnChart"}"#,
            )],
            since: SINCE_0_4_0,
            ..BASE
        }
    }

    async fn run(_ws: &Workspace, p: Self::Params, _ctx: &Ctx) -> Result<Self::Output, OpError> {
        let wells = wells_for_visual_type(p.visual_type.trim())
            .iter()
            .map(|w| VisualWellOut {
                role: w.role.to_owned(),
                display_name: w.display_name.to_owned(),
                max_fields: w.max_fields,
                accepts_measures: w.accepts_measures,
            })
            .collect();
        Ok(VisualWellsOut {
            has_series_y_exclusion: has_series_y_exclusion(p.visual_type.trim()),
            visual_type: p.visual_type,
            wells,
        })
    }
}

// ---------------------------------------------------------------------------
// report.visual.add & report.visual.delete
// ---------------------------------------------------------------------------

/// `report.visual.add`.
#[derive(Debug)]
pub struct ReportVisualAdd;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddVisualParams {
    pub doc_id: String,
    #[serde(default)]
    pub report: Option<String>,
    #[serde(default)]
    pub page: Option<String>,
    /// PBIR visual type (e.g. `clusteredColumnChart`, `card`, `tableEx`).
    pub visual_type: String,
    #[serde(default)]
    pub x: Option<f64>,
    #[serde(default)]
    pub y: Option<f64>,
    #[serde(default)]
    pub width: Option<f64>,
    #[serde(default)]
    pub height: Option<f64>,
    /// Optional explicit folder ID; defaults to a fresh 20-hex identifier.
    #[serde(default)]
    pub name: Option<String>,
}

impl Command for ReportVisualAdd {
    type Params = AddVisualParams;
    type Output = VisualEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "report.visual.add",
            title: "Add a visual",
            summary: "Adds a new visual container to a report page as one undoable edit.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[(
                "Add a column chart",
                r#"{"docId": "d1", "page": "1", "visualType": "clusteredColumnChart", "x": 40, "y": 40, "width": 400, "height": 280}"#,
            )],
            since: SINCE_0_4_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let visual_type = p.visual_type.trim();
        if visual_type.is_empty() {
            return Err(OpError::invalid_params("visualType cannot be empty"));
        }
        let (x, y) = (p.x.unwrap_or(0.0), p.y.unwrap_or(0.0));
        let (width, height) = (p.width.unwrap_or(360.0), p.height.unwrap_or(240.0));
        check_rect(x, y, width, height)?;

        let entry = doc(ws, &p.doc_id)?;
        let session = entry.session();
        let (_, _, pg) = page_target(session, p.report.as_deref(), p.page.as_deref())?;
        let name = match p
            .name
            .map(|n| n.trim().to_owned())
            .filter(|n| !n.is_empty())
        {
            Some(n) => n,
            None => session.new_pbir_id(|id| pg.visual(id).is_some()),
        };
        let z = pg
            .visuals
            .iter()
            .map(|v| v.position.z)
            .fold(0.0_f64, f64::max)
            + 1000.0;
        let schema = pg.visuals.iter().find_map(|v| v.schema.clone());
        let visual = Visual {
            id: ObjectId::UNASSIGNED,
            name: name.clone(),
            schema,
            visual_type: visual_type.to_owned(),
            position: Position {
                x,
                y,
                z,
                width,
                height,
                ..Position::default()
            },
            ..Visual::default()
        };
        let result = session
            .execute_document_command(AddVisual {
                page: pg.id,
                visual,
                index: None,
            })
            .await?;
        visual_edit_out(
            ctx,
            &entry,
            &result,
            p.report.as_deref(),
            Some(&pg.name),
            &name,
        )
    }
}

/// `report.visual.delete`.
#[derive(Debug)]
pub struct ReportVisualDelete;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeleteVisualParams {
    pub doc_id: String,
    #[serde(default)]
    pub report: Option<String>,
    #[serde(default)]
    pub page: Option<String>,
    pub visual: String,
}

impl Command for ReportVisualDelete {
    type Params = DeleteVisualParams;
    type Output = DocumentEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "report.visual.delete",
            title: "Delete a visual",
            summary: "Removes a visual from a report page as one undoable edit.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[(
                "Delete a visual",
                r#"{"docId": "d1", "page": "1", "visual": "f7a9c9413fef68532313"}"#,
            )],
            since: SINCE_0_4_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &p.doc_id)?;
        let session = entry.session();
        let (pg, idx) = visual_target(session, p.report.as_deref(), p.page.as_deref(), &p.visual)?;
        let id = pg
            .visuals
            .get(idx)
            .ok_or_else(|| OpError::not_found("no such visual"))?
            .id;
        let result = session
            .execute_document_command(DeleteVisual { visual: id })
            .await?;
        Ok(DocumentEditOut::committed(ctx, &entry, &result))
    }
}

// ---------------------------------------------------------------------------
// report.visual.changeType & field-well commands
// ---------------------------------------------------------------------------

/// `report.visual.changeType`.
#[derive(Debug)]
pub struct ReportVisualChangeType;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChangeVisualTypeParams {
    pub doc_id: String,
    #[serde(default)]
    pub report: Option<String>,
    #[serde(default)]
    pub page: Option<String>,
    pub visual: String,
    pub visual_type: String,
}

impl Command for ReportVisualChangeType {
    type Params = ChangeVisualTypeParams;
    type Output = VisualEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "report.visual.changeType",
            title: "Change visual type",
            summary: "Switches a visual's visualType and prunes incompatible wells as one undoable edit.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[(
                "Switch to pie chart",
                r#"{"docId": "d1", "page": "1", "visual": "v1", "visualType": "pieChart"}"#,
            )],
            since: SINCE_0_4_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &p.doc_id)?;
        let (pg, idx) = visual_target(
            entry.session(),
            p.report.as_deref(),
            p.page.as_deref(),
            &p.visual,
        )?;
        let visual = pg
            .visuals
            .get(idx)
            .ok_or_else(|| OpError::not_found("no such visual"))?;
        let name = visual.name.clone();
        let id = visual.id;
        apply_visual_edit(
            ws,
            ctx,
            &p.doc_id,
            p.report.as_deref(),
            Some(&pg.name),
            &name,
            ChangeVisualType {
                visual: id,
                visual_type: p.visual_type,
            },
        )
        .await
    }
}

/// `report.visual.addField`.
#[derive(Debug)]
pub struct ReportVisualAddField;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddVisualFieldParams {
    pub doc_id: String,
    #[serde(default)]
    pub report: Option<String>,
    #[serde(default)]
    pub page: Option<String>,
    pub visual: String,
    /// Well role (`Category`, `Series`, `Y`, `Values`, `Rows`, `Columns`, …).
    pub role: String,
    /// Field reference: `Table[Column]`, `[Measure]`, `Table[Measure]`, or `Table.Column`.
    pub field: String,
    #[serde(default)]
    pub index: Option<usize>,
}

impl Command for ReportVisualAddField {
    type Params = AddVisualFieldParams;
    type Output = VisualEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "report.visual.addField",
            title: "Bind field to visual well",
            summary: "Adds a model column or measure to a visual's data well as one undoable edit.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[(
                "Add column to axis",
                r#"{"docId": "d1", "page": "1", "visual": "v1", "role": "Category", "field": "Sales[Region]"}"#,
            )],
            since: SINCE_0_4_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &p.doc_id)?;
        let session = entry.session();
        let ri = resolve::report_index(session, p.report.as_deref())?;
        let (pg, idx) = visual_target(session, p.report.as_deref(), p.page.as_deref(), &p.visual)?;
        let visual = pg
            .visuals
            .get(idx)
            .ok_or_else(|| OpError::not_found("no such visual"))?;
        let name = visual.name.clone();
        let id = visual.id;
        let field = parse_field_ref(session, ri, &p.field)?;
        check_implicit_measure(session, &visual.visual_type, &p.role, &field)?;
        apply_visual_edit(
            ws,
            ctx,
            &p.doc_id,
            p.report.as_deref(),
            Some(&pg.name),
            &name,
            AddVisualField {
                visual: id,
                role: p.role,
                field,
                index: p.index,
            },
        )
        .await
    }
}

/// `report.visual.removeField`.
#[derive(Debug)]
pub struct ReportVisualRemoveField;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RemoveVisualFieldParams {
    pub doc_id: String,
    #[serde(default)]
    pub report: Option<String>,
    #[serde(default)]
    pub page: Option<String>,
    pub visual: String,
    pub role: String,
    pub index: usize,
}

impl Command for ReportVisualRemoveField {
    type Params = RemoveVisualFieldParams;
    type Output = VisualEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "report.visual.removeField",
            title: "Remove field from visual well",
            summary: "Unbinds a field from a visual's data well as one undoable edit.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[(
                "Remove first Category field",
                r#"{"docId": "d1", "page": "1", "visual": "v1", "role": "Category", "index": 0}"#,
            )],
            since: SINCE_0_4_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &p.doc_id)?;
        let (pg, idx) = visual_target(
            entry.session(),
            p.report.as_deref(),
            p.page.as_deref(),
            &p.visual,
        )?;
        let visual = pg
            .visuals
            .get(idx)
            .ok_or_else(|| OpError::not_found("no such visual"))?;
        let name = visual.name.clone();
        let id = visual.id;
        apply_visual_edit(
            ws,
            ctx,
            &p.doc_id,
            p.report.as_deref(),
            Some(&pg.name),
            &name,
            RemoveVisualField {
                visual: id,
                role: p.role,
                index: p.index,
            },
        )
        .await
    }
}

/// `report.visual.moveField`.
#[derive(Debug)]
pub struct ReportVisualMoveField;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MoveVisualFieldParams {
    pub doc_id: String,
    #[serde(default)]
    pub report: Option<String>,
    #[serde(default)]
    pub page: Option<String>,
    pub visual: String,
    pub role: String,
    pub index: usize,
    #[serde(default)]
    pub to_role: Option<String>,
    #[serde(default)]
    pub to_index: Option<usize>,
}

impl Command for ReportVisualMoveField {
    type Params = MoveVisualFieldParams;
    type Output = VisualEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "report.visual.moveField",
            title: "Move or reorder visual field",
            summary: "Reorders a bound field within its well or moves it across wells as one undoable edit.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[(
                "Move first Y field to index 1",
                r#"{"docId": "d1", "page": "1", "visual": "v1", "role": "Y", "index": 0, "toIndex": 1}"#,
            )],
            since: SINCE_0_4_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &p.doc_id)?;
        let (pg, idx) = visual_target(
            entry.session(),
            p.report.as_deref(),
            p.page.as_deref(),
            &p.visual,
        )?;
        let visual = pg
            .visuals
            .get(idx)
            .ok_or_else(|| OpError::not_found("no such visual"))?;
        if let Some(to_role) = p.to_role.as_deref().filter(|r| *r != p.role)
            && let Some(moved) = visual.projections_for(&p.role).nth(p.index)
        {
            check_implicit_measure(entry.session(), &visual.visual_type, to_role, &moved.field)?;
        }
        let name = visual.name.clone();
        let id = visual.id;
        apply_visual_edit(
            ws,
            ctx,
            &p.doc_id,
            p.report.as_deref(),
            Some(&pg.name),
            &name,
            MoveVisualField {
                visual: id,
                role: p.role,
                index: p.index,
                to_role: p.to_role,
                to_index: p.to_index,
            },
        )
        .await
    }
}

// ---------------------------------------------------------------------------
// report.page.add / rename / delete
// ---------------------------------------------------------------------------

/// `report.page.add`.
#[derive(Debug)]
pub struct ReportPageAdd;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddPageParams {
    pub doc_id: String,
    #[serde(default)]
    pub report: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub index: Option<usize>,
    #[serde(default)]
    pub width: Option<f64>,
    #[serde(default)]
    pub height: Option<f64>,
}

impl Command for ReportPageAdd {
    type Params = AddPageParams;
    type Output = PageEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "report.page.add",
            title: "Add report page",
            summary: "Adds a new blank page to a report as one undoable edit.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[("Add a page", r#"{"docId": "d1", "displayName": "Details"}"#)],
            since: SINCE_0_4_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let width = p.width.unwrap_or(1280.0);
        let height = p.height.unwrap_or(720.0);
        check_rect(0.0, 0.0, width, height)?;

        let entry = doc(ws, &p.doc_id)?;
        let session = entry.session();
        let ri = resolve::report_index(session, p.report.as_deref())?;
        let rep = resolve::report_at(session, ri)?;
        let display_name = match p
            .display_name
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
        {
            Some(s) => s,
            None => next_page_display_name(&rep),
        };
        let name = match p
            .name
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
        {
            Some(s) => s,
            None => session.new_pbir_id(|id| rep.page(id).is_some()),
        };
        let schema = rep.pages.iter().find_map(|pg| pg.schema.clone());
        let page = Page {
            id: ObjectId::UNASSIGNED,
            name: name.clone(),
            display_name: display_name.clone(),
            schema,
            width,
            height,
            ..Page::default()
        };
        let result = session
            .execute_document_command(AddPage {
                report: rep.id,
                page,
                index: p.index,
            })
            .await?;
        let edit = DocumentEditOut::committed(ctx, &entry, &result);
        Ok(PageEditOut {
            changed: edit.changed,
            revision: edit.revision,
            dirty: edit.dirty,
            changed_object_ids: edit.changed_object_ids,
            page: name,
            display_name,
        })
    }
}

/// `report.page.rename`.
#[derive(Debug)]
pub struct ReportPageRename;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RenamePageParams {
    pub doc_id: String,
    #[serde(default)]
    pub report: Option<String>,
    pub page: String,
    pub display_name: String,
}

impl Command for ReportPageRename {
    type Params = RenamePageParams;
    type Output = PageEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "report.page.rename",
            title: "Rename report page",
            summary: "Changes a report page's display name as one undoable edit.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[(
                "Rename first page",
                r#"{"docId": "d1", "page": "1", "displayName": "Summary"}"#,
            )],
            since: SINCE_0_4_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &p.doc_id)?;
        let session = entry.session();
        let (_, _, pg) = page_target(session, p.report.as_deref(), Some(&p.page))?;
        let display_name = p.display_name.trim().to_owned();
        let result = session
            .execute_document_command(RenamePage {
                page: pg.id,
                display_name: display_name.clone(),
            })
            .await?;
        let edit = DocumentEditOut::committed(ctx, &entry, &result);
        Ok(PageEditOut {
            changed: edit.changed,
            revision: edit.revision,
            dirty: edit.dirty,
            changed_object_ids: edit.changed_object_ids,
            page: pg.name,
            display_name,
        })
    }
}

/// `report.page.delete`.
#[derive(Debug)]
pub struct ReportPageDelete;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeletePageParams {
    pub doc_id: String,
    #[serde(default)]
    pub report: Option<String>,
    pub page: String,
}

impl Command for ReportPageDelete {
    type Params = DeletePageParams;
    type Output = DocumentEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "report.page.delete",
            title: "Delete report page",
            summary: "Removes a page from a report as one undoable edit.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[("Delete page 2", r#"{"docId": "d1", "page": "2"}"#)],
            since: SINCE_0_4_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &p.doc_id)?;
        let session = entry.session();
        let (_, _, pg) = page_target(session, p.report.as_deref(), Some(&p.page))?;
        let result = session
            .execute_document_command(DeletePage { page: pg.id })
            .await?;
        Ok(DocumentEditOut::committed(ctx, &entry, &result))
    }
}
