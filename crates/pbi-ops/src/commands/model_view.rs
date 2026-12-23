//! Model view commands: the layouts of the diagram (`diagramLayout.json`),
//! their edits, and the Model explorer tree.
//!
//! Layout edits are one undoable document step each ([`SetDiagramLayout`])
//! and are saved in place with the model; unchanged layout files stay byte
//! for byte, unknown properties are kept.

use std::collections::BTreeSet;

use pbi_model::{
    Cardinality, CrossFilter, Diagram, DiagramLayout, DiagramNode, Model, PropValue,
    SetDiagramLayout, Table, dax_column_ref, names_eq,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::edit::DocumentEditOut;
use super::{BASE, DocParams, SINCE_0_6_0, bounded, doc};
use crate::command::{Category, Command, CommandMeta};
use crate::ctx::Ctx;
use crate::error::OpError;
use crate::resolve;
use crate::workspace::{DocEntry, Workspace};

/// Most operations in one `model.diagram.update`.
const MAX_OPERATIONS: usize = 1_000;
/// Longest layout name.
const MAX_NAME: usize = 256;
/// Largest coordinate accepted (pixels at 100% zoom).
const MAX_COORDINATE: f64 = 1.0e7;
/// Gap between auto-placed cards.
const GAP: f64 = 40.0;

/// `model.diagram`.
#[derive(Debug)]
pub struct ModelDiagram;

/// A table card in a layout.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiagramNodeOut {
    /// The table's name (the model's spelling), or the card's own name when
    /// no table of the model matches it.
    pub table: String,
    /// The table's id; absent when the card names no table of the model (a
    /// deleted table: the card is kept and not shown).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table_id: Option<u64>,
    /// Position and size in pixels at 100% zoom.
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// The card is collapsed to its header.
    pub collapsed: bool,
}

/// One layout (a tab of the Model view).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiagramOut {
    pub name: String,
    /// The layout that shows every table ("All tables"): it cannot be
    /// renamed or deleted, nor tables removed from it.
    pub is_default: bool,
    /// Zoom in percent.
    pub zoom: f64,
    pub nodes: Vec<DiagramNodeOut>,
}

/// Result of `model.diagram`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ModelDiagramOut {
    /// The model has layouts (`diagramLayout.json`, a PBIX/PBIT
    /// `DiagramLayout` part, or layouts created by edits).
    pub exists: bool,
    /// Layout edits are possible: the document has a local model and no
    /// layout file DashCraft could not read.
    pub editable: bool,
    /// Why an existing layout file could not be read (it is kept as is).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The layout that shows every table.
    pub default_layout: String,
    /// The layout the file selects (absent when it names none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_layout: Option<String>,
    /// The layouts in file order.
    pub layouts: Vec<DiagramOut>,
}

impl ModelDiagramOut {
    fn of(layout: Option<&DiagramLayout>, model: Option<&Model>, error: Option<String>) -> Self {
        let empty = Model::default();
        let model = model.unwrap_or(&empty);
        let layouts = layout
            .map(|l| {
                l.diagrams()
                    .iter()
                    .map(|d| DiagramOut {
                        name: d.name().to_owned(),
                        is_default: l.is_default(d.name()),
                        zoom: d.zoom(),
                        nodes: d
                            .nodes()
                            .iter()
                            .filter_map(|n| node_out(n, model))
                            .collect(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            exists: layout.is_some(),
            editable: error.is_none(),
            error,
            default_layout: layout
                .map_or(pbi_model::diagram::ALL_TABLES, |l| l.default_name())
                .to_owned(),
            selected_layout: layout
                .and_then(|l| l.selected_diagram.as_deref())
                .and_then(|name| layout.and_then(|l| l.diagram(name)))
                .map(|d| d.name().to_owned()),
            layouts,
        }
    }
}

fn node_out(node: &DiagramNode, model: &Model) -> Option<DiagramNodeOut> {
    let table = node.resolve(model);
    let name = table.map_or_else(|| node.table().unwrap_or_default(), |t| t.name.as_str());
    if name.trim().is_empty() {
        return None;
    }
    Some(DiagramNodeOut {
        table: name.to_owned(),
        table_id: table.map(|t| t.id.get()),
        x: node.x(),
        y: node.y(),
        width: node.width(),
        height: node.height(),
        collapsed: node.collapsed(),
    })
}

/// The document's layouts, editable or not.
fn diagram_of(entry: &DocEntry) -> Result<ModelDiagramOut, OpError> {
    resolve::require_model(entry)?;
    let session = entry.session();
    let error = session.opened().diagram_layout_error();
    let document = session.document();
    Ok(ModelDiagramOut::of(
        document.diagram_layout.as_ref(),
        document.model.as_ref(),
        error,
    ))
}

impl Command for ModelDiagram {
    type Params = DocParams;
    type Output = ModelDiagramOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.diagram",
            title: "Model view layouts",
            summary: "Lists the Model view layouts of the semantic model (diagramLayout.json): each layout's table cards with their position, size and collapsed state, the default and the selected layout.",
            category: Category::Inspect,
            examples: &[("Layouts", r#"{"docId": "d1"}"#)],
            since: SINCE_0_6_0,
            ..BASE
        }
    }

    async fn run(
        ws: &Workspace,
        params: Self::Params,
        _ctx: &Ctx,
    ) -> Result<Self::Output, OpError> {
        diagram_of(&*doc(ws, &params.doc_id)?)
    }
}

/// `model.diagram.update`.
#[derive(Debug)]
pub struct ModelDiagramUpdate;

/// Where a table goes in a layout.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TablePlacement {
    /// The table's name (case-insensitive).
    pub table: String,
    /// Left of the card in pixels at 100% zoom; absent keeps a placed
    /// card's, and places a new card to the right of the others.
    #[serde(default)]
    pub x: Option<f64>,
    /// Top of the card; absent like `x`.
    #[serde(default)]
    pub y: Option<f64>,
}

/// One change of the layouts.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "type",
    deny_unknown_fields
)]
pub enum DiagramOperation {
    /// Adds tables to a layout or moves their cards. Without `layout`, the
    /// default layout ("All tables", created with the file when the model
    /// has none).
    PlaceTables {
        #[serde(default)]
        layout: Option<String>,
        tables: Vec<TablePlacement>,
        /// Also adds the tables related to them that the layout lacks.
        #[serde(default)]
        related: bool,
    },
    /// Removes table cards from a layout other than the default one (the
    /// tables stay in the model).
    RemoveTables { layout: String, tables: Vec<String> },
    /// Adds a layout (`Layout N` when unnamed) with the given tables and
    /// selects it.
    CreateLayout {
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        tables: Vec<TablePlacement>,
        /// Also adds the tables related to them.
        #[serde(default)]
        related: bool,
    },
    /// Renames a layout other than the default one.
    RenameLayout { layout: String, new_name: String },
    /// Deletes a layout other than the default one.
    DeleteLayout { layout: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DiagramUpdateParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// Applied in order as one undo step.
    pub operations: Vec<DiagramOperation>,
    /// Undo label (default "Edit layout").
    #[serde(default)]
    pub label: Option<String>,
}

/// Result of `model.diagram.update`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiagramUpdateOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    /// The layouts after the edit.
    pub diagram: ModelDiagramOut,
}

fn coordinate(name: &str, value: Option<f64>) -> Result<Option<f64>, OpError> {
    match value {
        Some(v) if !v.is_finite() || v.abs() > MAX_COORDINATE => Err(OpError::invalid_params(
            format!("{name} must be a number between -{MAX_COORDINATE} and {MAX_COORDINATE}"),
        )),
        _ => Ok(value),
    }
}

fn layout_name(name: &str) -> Result<String, OpError> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(OpError::invalid_params("a layout name cannot be empty"));
    }
    if trimmed.chars().count() > MAX_NAME {
        return Err(OpError::invalid_params(format!(
            "a layout name has at most {MAX_NAME} characters"
        )));
    }
    Ok(trimmed.to_owned())
}

fn unknown_layout(layout: &DiagramLayout, name: &str) -> OpError {
    OpError::not_found(format!("no layout named '{name}'")).with_data(json!({
        "layouts": layout.diagrams().iter().map(Diagram::name).collect::<Vec<_>>()
    }))
}

fn not_default(layout: &DiagramLayout, name: &str, action: &str) -> Result<String, OpError> {
    let diagram = layout
        .diagram(name)
        .ok_or_else(|| unknown_layout(layout, name))?;
    let name = diagram.name().to_owned();
    if layout.is_default(&name) {
        return Err(OpError::invalid_params(format!(
            "'{name}' shows every table: it cannot be {action}"
        )));
    }
    Ok(name)
}

fn unique_name(layout: &DiagramLayout, name: &str, except: Option<&str>) -> Result<(), OpError> {
    match layout.diagram(name) {
        Some(d) if except.is_none_or(|e| !names_eq(d.name(), e)) => Err(OpError::invalid_params(
            format!("a layout named '{}' already exists", d.name()),
        )),
        _ => Ok(()),
    }
}

/// The tables related to `tables` by a relationship, in model order; not the
/// hidden auto date/time tables, which Desktop never shows in a layout.
fn related_tables<'m>(model: &'m Model, tables: &[&Table]) -> Vec<&'m Table> {
    let names: Vec<&str> = tables.iter().map(|t| t.name.as_str()).collect();
    let mut related = BTreeSet::new();
    for r in model
        .relationships
        .iter()
        .filter(|r| !model.is_auto_date_relationship(r))
    {
        for (a, b) in [(&r.from.table, &r.to.table), (&r.to.table, &r.from.table)] {
            if names.iter().any(|n| names_eq(n, a)) {
                related.insert(b.to_lowercase());
            }
        }
    }
    model
        .tables
        .iter()
        .filter(|t| related.contains(&t.name.to_lowercase()))
        .collect()
}

/// Adds or moves the cards of `placements` (and their related tables) in
/// `diagram`. New cards without a position go in a column to the right of
/// the others, top to bottom.
fn place(
    diagram: &mut Diagram,
    model: &Model,
    placements: &[TablePlacement],
    related: bool,
) -> Result<(), OpError> {
    let mut resolved = Vec::with_capacity(placements.len());
    for p in placements {
        let name = resolve::table_name(model, &p.table)?;
        let table = model
            .table(&name)
            .ok_or_else(|| OpError::internal("a resolved table is missing"))?;
        let x = coordinate("x", p.x)?;
        let y = coordinate("y", p.y)?;
        resolved.push((table, x, y));
    }
    let mut extra = Vec::new();
    if related {
        let given: Vec<&Table> = resolved.iter().map(|(t, _, _)| *t).collect();
        for t in related_tables(model, &given) {
            if !given.iter().any(|g| g.id == t.id) {
                extra.push((t, None, None));
            }
        }
    }
    // Moves first, then the new cards: those without a position go right of
    // every card, including the ones placed by this call.
    let mut new_cards: Vec<(&Table, Option<f64>, Option<f64>)> = Vec::new();
    for (table, x, y) in resolved.into_iter().chain(extra) {
        if let Some(node) = diagram.node_mut(table, model) {
            if x.is_some() || y.is_some() {
                let (nx, ny) = (x.unwrap_or(node.x()), y.unwrap_or(node.y()));
                node.set_location(nx, ny);
            }
        } else if !new_cards.iter().any(|(t, _, _)| t.id == table.id) {
            new_cards.push((table, x, y));
        }
    }
    if diagram.nodes().len().saturating_add(new_cards.len()) > pbi_model::diagram::MAX_NODES {
        return Err(OpError::invalid_params("too many tables in one layout"));
    }
    let mut boxes: Vec<(f64, f64)> = diagram
        .nodes()
        .iter()
        .filter(|n| n.resolve(model).is_some())
        .map(|n| (n.x() + n.width(), n.y()))
        .collect();
    for (table, x, y) in &new_cards {
        if let (Some(x), Some(y)) = (x, y) {
            boxes.push((x + pbi_model::diagram::card_size(table).0, *y));
        }
    }
    let right = boxes.iter().map(|b| b.0).reduce(f64::max);
    let top = boxes.iter().map(|b| b.1).reduce(f64::min);
    let auto_x = right.map_or(GAP, |r| r + GAP * 2.0);
    let mut auto_y = top.unwrap_or(GAP);
    for (table, x, y) in new_cards {
        let (nx, ny) = match (x, y) {
            (Some(x), Some(y)) => (x, y),
            _ => {
                let at = (x.unwrap_or(auto_x), y.unwrap_or(auto_y));
                auto_y += pbi_model::diagram::card_size(table).1 + GAP;
                at
            }
        };
        diagram.nodes_mut().push(DiagramNode::new(table, nx, ny));
    }
    Ok(())
}

fn apply(layout: &mut DiagramLayout, model: &Model, op: &DiagramOperation) -> Result<(), OpError> {
    match op {
        DiagramOperation::PlaceTables {
            layout: name,
            tables,
            related,
        } => {
            let name = match name {
                Some(n) => layout
                    .diagram(n)
                    .map(|d| d.name().to_owned())
                    .ok_or_else(|| unknown_layout(layout, n))?,
                None => {
                    let name = layout.default_name().to_owned();
                    if layout.diagram(&name).is_none() {
                        let ordinal = layout.next_ordinal();
                        layout.diagrams_mut().push(Diagram::new(&name, ordinal));
                    }
                    name
                }
            };
            let diagram = layout
                .diagram_mut(&name)
                .ok_or_else(|| OpError::internal("the layout is missing"))?;
            place(diagram, model, tables, *related)
        }
        DiagramOperation::RemoveTables {
            layout: name,
            tables,
        } => {
            let name = not_default(layout, name, "changed")?;
            let diagram = layout
                .diagram_mut(&name)
                .ok_or_else(|| OpError::internal("the layout is missing"))?;
            for table in tables {
                let before = diagram.nodes().len();
                let target = model.table(table);
                diagram.nodes_mut().retain(|n| match target {
                    Some(t) => !n.is_for(t, model),
                    None => !n.table().is_some_and(|own| names_eq(own, table)),
                });
                if diagram.nodes().len() == before {
                    return Err(OpError::not_found(format!(
                        "layout '{name}' has no table '{table}'"
                    )));
                }
            }
            Ok(())
        }
        DiagramOperation::CreateLayout {
            name,
            tables,
            related,
        } => {
            let name = match name {
                Some(n) => layout_name(n)?,
                None => layout.next_layout_name(),
            };
            unique_name(layout, &name, None)?;
            if layout.diagrams().len() >= pbi_model::diagram::MAX_DIAGRAMS {
                return Err(OpError::invalid_params("too many layouts"));
            }
            let mut diagram = Diagram::new(&name, layout.next_ordinal());
            place(&mut diagram, model, tables, *related)?;
            layout.diagrams_mut().push(diagram);
            layout.selected_diagram = Some(name);
            Ok(())
        }
        DiagramOperation::RenameLayout {
            layout: name,
            new_name,
        } => {
            let old = not_default(layout, name, "renamed")?;
            let new = layout_name(new_name)?;
            unique_name(layout, &new, Some(&old))?;
            if let Some(diagram) = layout.diagram_mut(&old) {
                diagram.name = Some(new.clone());
            }
            if layout
                .selected_diagram
                .as_deref()
                .is_some_and(|s| names_eq(s, &old))
            {
                layout.selected_diagram = Some(new);
            }
            Ok(())
        }
        DiagramOperation::DeleteLayout { layout: name } => {
            let name = not_default(layout, name, "deleted")?;
            layout.diagrams_mut().retain(|d| !names_eq(d.name(), &name));
            if layout
                .selected_diagram
                .as_deref()
                .is_some_and(|s| names_eq(s, &name))
            {
                layout.selected_diagram = Some(layout.default_name().to_owned());
            }
            Ok(())
        }
    }
}

impl Command for ModelDiagramUpdate {
    type Params = DiagramUpdateParams;
    type Output = DiagramUpdateOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.diagram.update",
            title: "Edit Model view layouts",
            summary: "Moves table cards, adds and removes tables (with their related tables), and creates, renames and deletes Model view layouts, as one undo step; saved in diagramLayout.json.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "Move a table card",
                    r#"{"docId": "d1", "operations": [{"type": "placeTables", "tables": [{"table": "Orders", "x": 320, "y": 40}]}]}"#,
                ),
                (
                    "New layout with a table and its related tables",
                    r#"{"docId": "d1", "operations": [{"type": "createLayout", "name": "Sales", "tables": [{"table": "Orders"}], "related": true}]}"#,
                ),
                (
                    "Rename a layout",
                    r#"{"docId": "d1", "operations": [{"type": "renameLayout", "layout": "Layout 1", "newName": "Customers"}]}"#,
                ),
            ],
            since: SINCE_0_6_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        if params.operations.is_empty() {
            return Err(OpError::invalid_params("operations is empty"));
        }
        bounded("operations", params.operations.len(), MAX_OPERATIONS)?;
        let session = entry.session();
        if let Some(error) = session.opened().diagram_layout_error() {
            return Err(OpError::unsupported(format!(
                "the model's layout file could not be read ({error}); it is kept as is and cannot be edited"
            )));
        }
        let document = session.document();
        let model = document
            .model
            .as_ref()
            .ok_or_else(|| OpError::no_document("the document has no semantic model"))?;
        let mut layout = document
            .diagram_layout
            .clone()
            .unwrap_or_else(DiagramLayout::new);
        for (i, op) in params.operations.iter().enumerate() {
            apply(&mut layout, model, op).map_err(|e| e.context(format!("operation {i}")))?;
        }
        let label = params.label.as_deref().unwrap_or("Edit layout");
        let command = SetDiagramLayout::new(Some(layout), label);
        drop(document);
        let result = session.execute_document_command(command).await?;
        let edit = DocumentEditOut::committed(ctx, &entry, &result);
        Ok(DiagramUpdateOut {
            changed: edit.changed,
            revision: edit.revision,
            dirty: edit.dirty,
            diagram: diagram_of(&entry)?,
        })
    }
}

/// `model.explorer`.
#[derive(Debug)]
pub struct ModelExplorer;

/// An object under a Model explorer item.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExplorerChildOut {
    /// The object's id (absent for objects without one: calculation
    /// items).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    pub name: String,
    /// `column`, `measure`, `hierarchy`, `calculationItem`,
    /// `tablePermission`.
    pub kind: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

/// An item of a Model explorer section.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExplorerItemOut {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    pub name: String,
    /// `table`, `calculationGroup`, `culture`, `expression`, `parameter`,
    /// `function`, `measure`, `perspective`, `relationship`, `role`.
    pub kind: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// A short description: a measure's table, a relationship's
    /// cardinality and cross-filter direction, an expression's kind, a
    /// function's parameters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<ExplorerChildOut>,
}

/// A section of the Model explorer.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExplorerSectionOut {
    /// `calculationGroups`, `cultures`, `expressions`, `functions`,
    /// `measures`, `perspectives`, `relationships`, `roles`, `tables`.
    pub kind: String,
    pub label: String,
    pub items: Vec<ExplorerItemOut>,
}

/// Result of `model.explorer`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ModelExplorerOut {
    /// The model's id and name.
    pub id: u64,
    pub name: String,
    /// The sections in Power BI Desktop's order, empty ones included.
    pub sections: Vec<ExplorerSectionOut>,
}

fn item(id: Option<u64>, name: &str, kind: &str) -> ExplorerItemOut {
    ExplorerItemOut {
        id,
        name: name.to_owned(),
        kind: kind.to_owned(),
        hidden: false,
        detail: None,
        children: Vec::new(),
    }
}

fn child(id: Option<u64>, name: &str, kind: &str, hidden: bool) -> ExplorerChildOut {
    ExplorerChildOut {
        id,
        name: name.to_owned(),
        kind: kind.to_owned(),
        hidden,
    }
}

/// The names of user-defined functions kept untyped in the model's
/// unknown properties (a reader that does not type them).
fn untyped_function_names(model: &Model) -> Vec<String> {
    fn collect(value: &PropValue, out: &mut Vec<String>) {
        match value {
            PropValue::Object(o) => out.extend(o.name.clone()),
            PropValue::List(items) => items.iter().for_each(|v| collect(v, out)),
            PropValue::Json(Value::Array(items)) => out.extend(
                items
                    .iter()
                    .filter_map(|v| v.get("name").and_then(Value::as_str))
                    .map(str::to_owned),
            ),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for (key, value) in &model.extra {
        if key.eq_ignore_ascii_case("function") || key.eq_ignore_ascii_case("functions") {
            collect(value, &mut out);
        }
    }
    out
}

fn relationship_detail(r: &pbi_model::Relationship) -> String {
    let end = |c: &Cardinality| match c {
        Cardinality::One => "one",
        _ => "many",
    };
    let filter = match r.cross_filtering_behavior {
        CrossFilter::BothDirections => "both directions",
        _ => "single direction",
    };
    let mut detail = format!(
        "{} to {}, {filter}",
        end(&r.from_cardinality),
        end(&r.to_cardinality)
    );
    if let Some(first) = detail.get(..1) {
        detail = first.to_uppercase() + detail.get(1..).unwrap_or_default();
    }
    if !r.is_active {
        detail.push_str(", inactive");
    }
    detail
}

fn table_children(t: &Table) -> Vec<ExplorerChildOut> {
    let mut children: Vec<ExplorerChildOut> = t
        .columns
        .iter()
        .filter(|c| c.kind != pbi_model::ColumnKind::RowNumber)
        .map(|c| child(Some(c.id.get()), &c.name, "column", c.is_hidden))
        .collect();
    children.extend(
        t.measures
            .iter()
            .map(|m| child(Some(m.id.get()), &m.name, "measure", m.is_hidden)),
    );
    children.extend(
        t.hierarchies
            .iter()
            .map(|h| child(Some(h.id.get()), &h.name, "hierarchy", h.is_hidden)),
    );
    children
}

fn explorer(model: &Model) -> ModelExplorerOut {
    let section = |kind: &str, label: &str, items: Vec<ExplorerItemOut>| ExplorerSectionOut {
        kind: kind.to_owned(),
        label: label.to_owned(),
        items,
    };
    let calculation_groups = model
        .tables
        .iter()
        .filter_map(|t| {
            let group = t.calculation_group.as_ref()?;
            let mut it = item(Some(t.id.get()), &t.name, "calculationGroup");
            it.hidden = t.is_hidden;
            let mut items: Vec<_> = group.calculation_items.iter().collect();
            items.sort_by_key(|c| (c.ordinal.is_none(), c.ordinal));
            it.children = items
                .into_iter()
                .map(|c| child(None, &c.name, "calculationItem", false))
                .collect();
            Some(it)
        })
        .collect();
    let cultures = model
        .cultures
        .iter()
        .map(|c| item(Some(c.id.get()), &c.name, "culture"))
        .collect();
    let expressions = model
        .expressions
        .iter()
        .map(|e| {
            let kind = if e.is_parameter() {
                "parameter"
            } else {
                "expression"
            };
            let mut it = item(Some(e.id.get()), &e.name, kind);
            it.detail = Some(
                if e.is_parameter() {
                    "Parameter"
                } else {
                    "M query"
                }
                .to_owned(),
            );
            it
        })
        .collect();
    let mut functions: Vec<ExplorerItemOut> = model
        .functions
        .iter()
        .map(|f| {
            let mut it = item(Some(f.id.get()), &f.name, "function");
            it.hidden = f.is_hidden;
            it.detail = pbi_session::dax_function_parameters(&f.expression).map(|params| {
                let names: Vec<String> = params.into_iter().map(|(name, _)| name).collect();
                format!("({})", names.join(", "))
            });
            it
        })
        .collect();
    for name in untyped_function_names(model) {
        if model.function(&name).is_none() {
            functions.push(item(None, &name, "function"));
        }
    }
    let measures = model
        .tables
        .iter()
        .flat_map(|t| {
            t.measures.iter().map(|m| {
                let mut it = item(Some(m.id.get()), &m.name, "measure");
                it.hidden = m.is_hidden;
                it.detail = Some(t.name.clone());
                it
            })
        })
        .collect();
    let perspectives = model
        .perspectives
        .iter()
        .map(|p| item(Some(p.id.get()), &p.name, "perspective"))
        .collect();
    let relationships = model
        .relationships
        .iter()
        .filter(|r| !model.is_auto_date_relationship(r))
        .map(|r| {
            let name = format!(
                "{} → {}",
                dax_column_ref(&r.from.table, &r.from.column),
                dax_column_ref(&r.to.table, &r.to.column)
            );
            let mut it = item(Some(r.id.get()), &name, "relationship");
            it.detail = Some(relationship_detail(r));
            it
        })
        .collect();
    let roles = model
        .roles
        .iter()
        .map(|r| {
            let mut it = item(Some(r.id.get()), &r.name, "role");
            it.children = r
                .table_permissions
                .iter()
                .map(|p| child(Some(p.id.get()), &p.table, "tablePermission", false))
                .collect();
            it
        })
        .collect();
    let tables = model
        .tables
        .iter()
        .filter(|t| t.calculation_group.is_none() && !model.is_genuine_auto_date_table(t))
        .map(|t| {
            let mut it = item(Some(t.id.get()), &t.name, "table");
            it.hidden = t.is_hidden;
            it.children = table_children(t);
            it
        })
        .collect();
    ModelExplorerOut {
        id: model.id.get(),
        name: model.name.clone(),
        sections: vec![
            section(
                "calculationGroups",
                "Calculation groups",
                calculation_groups,
            ),
            section("cultures", "Cultures", cultures),
            section("expressions", "Expressions", expressions),
            section("functions", "Functions", functions),
            section("measures", "Measures", measures),
            section("perspectives", "Perspectives", perspectives),
            section("relationships", "Relationships", relationships),
            section("roles", "Roles", roles),
            section("tables", "Tables", tables),
        ],
    }
}

impl Command for ModelExplorer {
    type Params = DocParams;
    type Output = ModelExplorerOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.explorer",
            title: "Model explorer",
            summary: "The model's objects in the Model explorer's sections: calculation groups, cultures, expressions, functions, measures, perspectives, relationships, roles, tables.",
            category: Category::Inspect,
            examples: &[("Model explorer", r#"{"docId": "d1"}"#)],
            since: SINCE_0_6_0,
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
        let document = entry.session().document();
        let model = document
            .model
            .as_ref()
            .ok_or_else(|| OpError::no_document("the document has no semantic model"))?;
        Ok(explorer(model))
    }
}
