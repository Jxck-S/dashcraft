//! Perspectives (M11.6): `model.perspectives`, `model.perspective.create`,
//! `model.perspective.update` and `model.perspective.delete`.
//!
//! A perspective is a named subset of the model's tables, columns, measures
//! and hierarchies that a client lists instead of the whole model (TOM
//! `Perspective`). A table is in it with all its objects (`includeAll`, also
//! those added later) or with selected columns, measures and hierarchies.
//! Power BI Desktop has no perspective editor (perspectives are edited with
//! external tools such as Tabular Editor); this one is a DashCraft addition.
//! Membership is kept in the file's shape (TMDL `perspectiveTable` children
//! or the TMSL `tables` array), and unknown properties stay untouched.
//!
//! Perspectives are not security, as in Analysis Services: they restrict no
//! query. `security.viewAs` with a `perspective` only makes the Data pane
//! list the perspective's objects.
//!
//! Edits are undoable document commands. Renames and deletes of tables,
//! columns, measures and hierarchies keep the members in step, and an
//! active "View as" follows a renamed perspective and drops a deleted one.

use pbi_model::names::names_eq;
use pbi_model::{
    CreatePerspective, DeletePerspective, Document, MemberShape, Model, ObjectId, Perspective,
    PerspectiveMember, PerspectiveTable, SetPerspective, Table,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::edit::{DocumentEditOut, present};
use super::security::ViewAsOut;
use super::{BASE, DocParams, SINCE_0_7_0, doc};
use crate::command::{Category, Command, CommandMeta};
use crate::ctx::Ctx;
use crate::error::OpError;
use crate::resolve;
use crate::workspace::{DocEntry, Workspace};

/// The name of a new perspective when none is given (numbered when taken).
const DEFAULT_PERSPECTIVE: &str = "Perspective";

/// One table of a perspective with its members.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PerspectiveTableParam {
    /// The table (case-insensitive).
    pub table: String,
    /// Every column, measure and hierarchy of the table, also those added
    /// later.
    #[serde(default)]
    pub include_all: bool,
    /// Selected columns of the table.
    #[serde(default)]
    pub columns: Vec<String>,
    /// Selected measures of the table.
    #[serde(default)]
    pub measures: Vec<String>,
    /// Selected hierarchies of the table.
    #[serde(default)]
    pub hierarchies: Vec<String>,
}

/// One table of a perspective with its members.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PerspectiveTableOut {
    pub table: String,
    /// Every column, measure and hierarchy of the table is in the
    /// perspective, also those added later.
    pub include_all: bool,
    pub columns: Vec<String>,
    pub measures: Vec<String>,
    pub hierarchies: Vec<String>,
}

impl PerspectiveTableOut {
    pub(super) fn of(table: PerspectiveTable) -> Self {
        Self {
            table: table.table,
            include_all: table.include_all,
            columns: table.columns,
            measures: table.measures,
            hierarchies: table.hierarchies,
        }
    }
}

/// A perspective of the model.
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PerspectiveOut {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Its tables and members as listed, in order.
    pub tables: Vec<PerspectiveTableOut>,
}

fn perspective_out(p: &Perspective) -> PerspectiveOut {
    PerspectiveOut {
        name: p.name.clone(),
        description: p.description.clone().filter(|d| !d.trim().is_empty()),
        tables: p
            .tables()
            .into_iter()
            .map(PerspectiveTableOut::of)
            .collect(),
    }
}

/// Result of a perspective edit.
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PerspectiveEditOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    /// The perspective after the edit (absent after
    /// `model.perspective.delete`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub perspective: Option<PerspectiveOut>,
    /// The "View as" state after the edit (it follows a renamed
    /// perspective and drops a deleted one).
    pub view_as: ViewAsOut,
}

fn model_of(document: &Document) -> Result<&Model, OpError> {
    document
        .model
        .as_ref()
        .ok_or_else(|| OpError::no_document("the document has no semantic model"))
}

/// The perspective named `name` (case-insensitive).
pub(super) fn find_perspective<'a>(
    model: &'a Model,
    name: &str,
) -> Result<&'a Perspective, OpError> {
    model.perspective(name.trim()).ok_or_else(|| {
        let names: Vec<String> = model.perspectives.iter().map(|p| p.name.clone()).collect();
        let hint = if names.is_empty() {
            "the model has no perspectives".to_owned()
        } else {
            format!("perspectives: {}", names.join(", "))
        };
        OpError::not_found(format!("no perspective named '{name}' ({hint})"))
            .with_data(serde_json::json!({ "perspectives": names }))
    })
}

/// The shape new members take in this model: the one its perspectives
/// already use, else the one of the files it was read from.
pub(super) fn member_shape(model: &Model) -> MemberShape {
    if let Some(shape) = model.perspectives.iter().find_map(Perspective::shape) {
        return shape;
    }
    let tmdl = model
        .roles
        .iter()
        .filter_map(|r| r.origin.as_ref())
        .chain(model.tables.iter().filter_map(|t| t.origin.as_ref()))
        .any(|o| o.path.to_ascii_lowercase().ends_with(".tmdl"));
    if tmdl {
        MemberShape::Tmdl
    } else {
        MemberShape::Tmsl
    }
}

/// The model spelling of member `name` of `kind` in `table`.
fn member_name(table: &Table, kind: PerspectiveMember, name: &str) -> Option<String> {
    match kind {
        PerspectiveMember::Column => table
            .columns
            .iter()
            .find(|c| names_eq(&c.name, name))
            .map(|c| c.name.clone()),
        PerspectiveMember::Measure => table
            .measures
            .iter()
            .find(|m| names_eq(&m.name, name))
            .map(|m| m.name.clone()),
        PerspectiveMember::Hierarchy => table
            .hierarchies
            .iter()
            .find(|h| names_eq(&h.name, name))
            .map(|h| h.name.clone()),
    }
}

/// `requested` checked against the model and normalized to its spelling.
/// A table or member the model does not have is refused unless `old` (the
/// perspective being changed) already lists it.
fn requested_tables(
    model: &Model,
    old: Option<&Perspective>,
    requested: Vec<PerspectiveTableParam>,
) -> Result<Vec<PerspectiveTable>, OpError> {
    let old_tables = old.map(Perspective::tables).unwrap_or_default();
    let mut out: Vec<PerspectiveTable> = Vec::with_capacity(requested.len());
    for t in requested {
        let name = t.table.trim();
        let model_table = model.table(name);
        let listed = old_tables.iter().find(|o| names_eq(&o.table, name));
        let table_name = match (model_table, listed) {
            (Some(m), _) => m.name.clone(),
            (None, Some(o)) => o.table.clone(),
            (None, None) => {
                return Err(OpError::not_found(format!("no table '{}'", t.table)));
            }
        };
        if out.iter().any(|o| names_eq(&o.table, &table_name)) {
            return Err(OpError::invalid_params(format!(
                "table '{table_name}' is listed twice"
            )));
        }
        let mut table = PerspectiveTable {
            table: table_name.clone(),
            include_all: t.include_all,
            ..PerspectiveTable::default()
        };
        for (kind, names) in [
            (PerspectiveMember::Column, t.columns),
            (PerspectiveMember::Measure, t.measures),
            (PerspectiveMember::Hierarchy, t.hierarchies),
        ] {
            let mut members: Vec<String> = Vec::with_capacity(names.len());
            for member in names.iter().map(|m| m.trim()).filter(|m| !m.is_empty()) {
                let spelled = model_table
                    .and_then(|m| member_name(m, kind, member))
                    .or_else(|| {
                        listed.and_then(|o| {
                            o.members(kind)
                                .iter()
                                .find(|n| names_eq(n, member))
                                .cloned()
                        })
                    })
                    .ok_or_else(|| {
                        OpError::not_found(format!(
                            "no {} '{member}' in table '{table_name}'",
                            kind.label()
                        ))
                    })?;
                if !members.iter().any(|m| names_eq(m, &spelled)) {
                    members.push(spelled);
                }
            }
            match kind {
                PerspectiveMember::Column => table.columns = members,
                PerspectiveMember::Measure => table.measures = members,
                PerspectiveMember::Hierarchy => table.hierarchies = members,
            }
        }
        out.push(table);
    }
    Ok(out)
}

/// Runs `command` and reports the perspective `id` after it.
async fn commit(
    entry: &DocEntry,
    ctx: &Ctx,
    id: Option<ObjectId>,
    command: impl pbi_model::Command + 'static,
) -> Result<PerspectiveEditOut, OpError> {
    let session = entry.session();
    let result = session.execute_document_command(command).await?;
    let edit = DocumentEditOut::committed(ctx, entry, &result);
    let perspective = id.and_then(|id| {
        let document = session.document();
        document
            .model
            .as_ref()
            .and_then(|m| m.perspectives.iter().find(|p| p.id == id))
            .map(perspective_out)
    });
    Ok(PerspectiveEditOut {
        changed: edit.changed,
        revision: edit.revision,
        dirty: edit.dirty,
        changed_object_ids: edit.changed_object_ids,
        perspective,
        view_as: ViewAsOut::of(session),
    })
}

// ---------------------------------------------------------------------------

/// `model.perspectives`.
#[derive(Debug)]
pub struct ModelPerspectives;

#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ModelPerspectivesOut {
    /// The model's perspectives, in model order.
    pub perspectives: Vec<PerspectiveOut>,
}

impl Command for ModelPerspectives {
    type Params = DocParams;
    type Output = ModelPerspectivesOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.perspectives",
            title: "Perspectives",
            summary: "The model's perspectives with their tables, columns, measures and hierarchies (a perspective lists objects; it is not security).",
            category: Category::Inspect,
            examples: &[("Perspectives of d1", r#"{"docId": "d1"}"#)],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, _ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &p.doc_id)?;
        let document = entry.session().document();
        let perspectives = document
            .model
            .as_ref()
            .map(|m| m.perspectives.iter().map(perspective_out).collect())
            .unwrap_or_default();
        Ok(ModelPerspectivesOut { perspectives })
    }
}

// ---------------------------------------------------------------------------

/// `model.perspective.create`.
#[derive(Debug)]
pub struct ModelPerspectiveCreate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PerspectiveCreateParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The perspective name, not used by another perspective (default
    /// `Perspective`, numbered when taken).
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// Its tables, each with all its objects or selected ones.
    #[serde(default)]
    pub tables: Vec<PerspectiveTableParam>,
}

impl Command for ModelPerspectiveCreate {
    type Params = PerspectiveCreateParams;
    type Output = PerspectiveEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.perspective.create",
            title: "Create a perspective",
            summary: "Adds a perspective: tables with all or selected columns, measures and hierarchies (a DashCraft addition; Desktop has no perspective editor).",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                ("An empty perspective", r#"{"docId": "d1"}"#),
                (
                    "Store sales",
                    r#"{"docId": "d1", "name": "Store sales", "tables": [{"table": "Stores", "includeAll": true}, {"table": "Orders", "measures": ["Total Sales"]}]}"#,
                ),
            ],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &p.doc_id)?;
        resolve::require_model(&entry)?;
        let (command, created) = {
            let document = entry.session().document();
            let model = model_of(&document)?;
            let name = match p.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
                Some(name) => name.to_owned(),
                None => (1..)
                    .map(|n| {
                        if n == 1 {
                            DEFAULT_PERSPECTIVE.to_owned()
                        } else {
                            format!("{DEFAULT_PERSPECTIVE} {n}")
                        }
                    })
                    .find(|n| model.perspective(n).is_none())
                    .unwrap_or_else(|| DEFAULT_PERSPECTIVE.to_owned()),
            };
            let tables = requested_tables(model, None, p.tables)?;
            let mut perspective = Perspective {
                name,
                description: p.description.filter(|d| !d.trim().is_empty()),
                ..Perspective::default()
            };
            perspective.set_tables(&tables, member_shape(model));
            (
                CreatePerspective {
                    perspective,
                    index: None,
                },
                CreatePerspective::created_id(&document),
            )
        };
        commit(&entry, ctx, Some(created), command).await
    }
}

// ---------------------------------------------------------------------------

/// `model.perspective.update`.
#[derive(Debug)]
pub struct ModelPerspectiveUpdate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PerspectiveUpdateParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The perspective to change (its name, case-insensitive).
    pub perspective: String,
    /// A new name, not used by another perspective (rename).
    #[serde(default)]
    pub name: Option<String>,
    /// The description (`null` or empty clears it).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Option<String>")]
    pub description: Option<Option<String>>,
    /// The membership, replacing it (`[]` empties the perspective); kept
    /// tables and members keep their annotations and unknown properties.
    #[serde(default)]
    pub tables: Option<Vec<PerspectiveTableParam>>,
}

impl Command for ModelPerspectiveUpdate {
    type Params = PerspectiveUpdateParams;
    type Output = PerspectiveEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.perspective.update",
            title: "Change a perspective",
            summary: "Renames a perspective, changes its description or sets its tables, columns, measures and hierarchies in one undo step; \"View as\" follows a rename.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "Rename",
                    r#"{"docId": "d1", "perspective": "Perspective", "name": "Store sales"}"#,
                ),
                (
                    "Set the membership",
                    r#"{"docId": "d1", "perspective": "Store sales", "tables": [{"table": "Stores", "columns": ["Store Name", "Region"], "hierarchies": ["Geography"]}]}"#,
                ),
            ],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &p.doc_id)?;
        resolve::require_model(&entry)?;
        let (command, id) = {
            let document = entry.session().document();
            let model = model_of(&document)?;
            let old = find_perspective(model, &p.perspective)?;
            let mut perspective = old.clone();
            if let Some(name) = p.name.as_deref().map(str::trim) {
                if name.is_empty() {
                    return Err(OpError::invalid_params("a perspective needs a name"));
                }
                perspective.name = name.to_owned();
            }
            if let Some(description) = p.description {
                perspective.description = description.filter(|d| !d.trim().is_empty());
            }
            if let Some(tables) = p.tables {
                let tables = requested_tables(model, Some(old), tables)?;
                perspective.set_tables(&tables, member_shape(model));
            }
            let label = if perspective.name != old.name {
                format!(
                    "Rename perspective '{}' to '{}'",
                    old.name, perspective.name
                )
            } else {
                format!("Edit perspective '{}'", old.name)
            };
            (SetPerspective { perspective, label }, old.id)
        };
        commit(&entry, ctx, Some(id), command).await
    }
}

// ---------------------------------------------------------------------------

/// `model.perspective.delete`.
#[derive(Debug)]
pub struct ModelPerspectiveDelete;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PerspectiveDeleteParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The perspective to delete (its name, case-insensitive).
    pub perspective: String,
}

impl Command for ModelPerspectiveDelete {
    type Params = PerspectiveDeleteParams;
    type Output = PerspectiveEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.perspective.delete",
            title: "Delete a perspective",
            summary: "Deletes a perspective (undoable); it leaves an active \"View as\".",
            category: Category::Edit,
            mutates_document: true,
            examples: &[(
                "Delete a perspective",
                r#"{"docId": "d1", "perspective": "Store sales"}"#,
            )],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &p.doc_id)?;
        resolve::require_model(&entry)?;
        let id = {
            let document = entry.session().document();
            find_perspective(model_of(&document)?, &p.perspective)?.id
        };
        commit(&entry, ctx, None, DeletePerspective { perspective: id }).await
    }
}
