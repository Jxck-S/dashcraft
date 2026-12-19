//! Calculation groups (M11.1): `model.calcGroup.create`, `.update`, `.get`
//! and `.delete`, and `model.calcItem.create`, `.update`, `.delete` and
//! `.move`. A calculation group is a table whose rows are its calculation
//! items; the items' DAX replaces a measure reference under the item that
//! the filter context selects (`SELECTEDMEASURE()` is the measure).
//!
//! A new group has Power BI Desktop's shape: a text column (`sourceColumn:
//! Name`) sorted by a hidden whole-number `Ordinal` column, a
//! `calculationGroup` partition, lineage tags on the table and both columns,
//! and the model's "discourage implicit measures" turned on in the same undo
//! step. Items are numbered 0, 1, … (`ordinal`) in order; creating,
//! deleting and moving an item numbers them again.

use pbi_model::{
    Annotation, CalculationGroup, CalculationGroupExpression, CalculationItem, ChangeEvent, Column,
    ColumnKind, CommandGroup, CreateTable, DataType, DeleteTable, ObjectId, ObjectPath, Partition,
    PartitionMode, PartitionSource, PropertyBag, SetCalculationGroup, SetDescription,
    SetDiscourageImplicitMeasures, SummarizeBy, Table, TableKind, names_eq,
};
use pbi_session::{Session, dax_syntax_error};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::edit::{
    DocumentEditOut, ObjectDeleteOut, clearable, delete_object, present, table_target,
};
use super::{BASE, SINCE_0_7_0, doc};
use crate::command::{Category, Command, CommandMeta};
use crate::ctx::Ctx;
use crate::dto::RecalculatedOut;
use crate::error::OpError;
use crate::resolve;
use crate::workspace::{DocEntry, Workspace};

/// The name of a new calculation group's table when none is given (made
/// unique with a number, as Power BI Desktop does).
const DEFAULT_GROUP: &str = "Calculation group";
/// The name of a new calculation group's column when none is given.
const DEFAULT_COLUMN: &str = "Name";
/// The item a new calculation group gets when none is given.
const DEFAULT_ITEM: (&str, &str) = ("Calculation item", "SELECTEDMEASURE()");

/// A calculation item to create.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CalcItemParam {
    /// The item's name: a value of the group's column, unique in the group.
    pub name: String,
    /// The DAX expression; `SELECTEDMEASURE()` is the measure it applies to.
    pub expression: String,
    #[serde(default)]
    pub description: Option<String>,
    /// A DAX expression returning the format string of the item's results
    /// (dynamic format string).
    #[serde(default)]
    pub format_string_definition: Option<String>,
}

/// A selection expression of a calculation group.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SelectionExpressionParam {
    /// The DAX expression; `SELECTEDMEASURE()` is the measure.
    pub expression: String,
    /// A DAX expression returning the format string of its results.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format_string_definition: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// A calculation item.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CalcItemOut {
    pub name: String,
    pub expression: String,
    /// Its position in the group's column sort order (absent when unset).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ordinal: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format_string_definition: Option<String>,
}

/// A calculation group: its table, column, precedence, items and selection
/// expressions.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CalcGroupOut {
    pub table_id: u64,
    /// The table's name.
    pub name: String,
    /// The table's description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The column holding the items' names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<String>,
    /// Higher applies first (outermost) when several groups apply to a
    /// measure; unique in the model.
    pub precedence: i64,
    /// The items in ordinal order (the group's column sort order; items
    /// without an ordinal last).
    pub items: Vec<CalcItemOut>,
    /// Applied when several items, or none that exists, are selected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiple_or_empty_selection_expression: Option<SelectionExpressionParam>,
    /// Applied when the group's column is not filtered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_selection_expression: Option<SelectionExpressionParam>,
    /// The model's "discourage implicit measures" option (on with a
    /// calculation group).
    pub discourage_implicit_measures: bool,
}

/// Result of a calculation group or item edit.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CalcGroupEditOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    /// The calculated tables and columns the edit recomputed over the
    /// loaded data, in order (absent when none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recalculated: Vec<RecalculatedOut>,
    /// Problems that did not stop the edit (DAX that does not parse: the
    /// item returns an error until it is fixed); absent when none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// The group after the edit.
    pub group: CalcGroupOut,
}

fn selection_out(e: &CalculationGroupExpression) -> SelectionExpressionParam {
    SelectionExpressionParam {
        expression: e.expression.clone(),
        format_string_definition: e.format_string_definition.clone(),
        description: e.description.clone(),
    }
}

/// The calculation group of table `id`.
fn group_out(session: &Session, id: ObjectId) -> Result<CalcGroupOut, OpError> {
    let document = session.document();
    let model = document
        .model
        .as_ref()
        .ok_or_else(|| OpError::no_document("the document has no semantic model"))?;
    let table = match document.locate(id) {
        Some(ObjectPath::Table { table }) => model.tables.get(table),
        _ => None,
    }
    .ok_or_else(|| OpError::not_found(format!("no table with id {}", id.get())))?;
    let group = table.effective_calculation_group().ok_or_else(|| {
        OpError::invalid_params(format!("table '{}' is not a calculation group", table.name))
    })?;
    let mut items = group.calculation_items.clone();
    sort_by_ordinal(&mut items);
    Ok(CalcGroupOut {
        table_id: table.id.get(),
        name: table.name.clone(),
        description: table.description.clone(),
        column: table.calculation_group_column().map(|c| c.name.clone()),
        precedence: group.precedence,
        items: items
            .into_iter()
            .map(|i| CalcItemOut {
                name: i.name,
                expression: i.expression,
                ordinal: i.ordinal,
                description: i.description,
                format_string_definition: i.format_string_definition,
            })
            .collect(),
        multiple_or_empty_selection_expression: group
            .multiple_or_empty_selection_expression
            .as_ref()
            .map(selection_out),
        no_selection_expression: group.no_selection_expression.as_ref().map(selection_out),
        discourage_implicit_measures: model.discourage_implicit_measures,
    })
}

/// The calculation-group table named by `table_id` or `table`, and its
/// group.
fn group_target(
    session: &Session,
    table_id: Option<u64>,
    table: Option<&str>,
) -> Result<(ObjectId, CalculationGroup), OpError> {
    let id = table_target(session, table_id, table)?;
    let document = session.document();
    let t = match document.locate(id) {
        Some(ObjectPath::Table { table }) => {
            document.model.as_ref().and_then(|m| m.tables.get(table))
        }
        _ => None,
    }
    .ok_or_else(|| OpError::not_found(format!("no table with id {}", id.get())))?;
    if t.kind() != TableKind::CalculationGroup {
        return Err(OpError::invalid_params(format!(
            "table '{}' is not a calculation group",
            t.name
        )));
    }
    let group = t
        .effective_calculation_group()
        .map(std::borrow::Cow::into_owned)
        .unwrap_or_default();
    Ok((id, group))
}

/// The position of item `name` (case-insensitive).
fn item_index(group: &CalculationGroup, name: &str) -> Result<usize, OpError> {
    group
        .calculation_items
        .iter()
        .position(|i| names_eq(&i.name, name))
        .ok_or_else(|| OpError::not_found(format!("no calculation item '{name}'")))
}

/// Puts the items in their `ordinal` order (the order of the group's column),
/// items without one last in source order. Files may list items in any
/// order, so position-based edits (add at an index, delete, move) sort first.
fn sort_by_ordinal(items: &mut [CalculationItem]) {
    items.sort_by_key(|i| (i.ordinal.is_none(), i.ordinal));
}

/// Numbers the items 0, 1, … in order, as Power BI Desktop does when items
/// are added, deleted or moved.
fn renumber(group: &mut CalculationGroup) {
    for (n, item) in group.calculation_items.iter_mut().enumerate() {
        item.ordinal = i64::try_from(n).ok();
    }
}

/// Checks a calculation item's or selection expression's DAX: refuses an
/// empty one, warns when it does not parse (it is kept, as for measures).
fn check_dax(what: &str, expression: &str, warnings: &mut Vec<String>) -> Result<(), OpError> {
    if expression.trim().is_empty() {
        return Err(OpError::invalid_params(format!("the {what} is empty")));
    }
    if let Some(err) = dax_syntax_error(expression) {
        warnings.push(format!(
            "the {what} does not parse ({err}); it returns an error until it is fixed"
        ));
    }
    Ok(())
}

fn check_format(what: &str, format: Option<&str>, warnings: &mut Vec<String>) {
    if let Some(format) = format
        && let Some(err) = dax_syntax_error(format)
    {
        warnings.push(format!(
            "the format string expression of {what} does not parse ({err}); the default format \
             applies until it is fixed"
        ));
    }
}

fn new_item(p: CalcItemParam, warnings: &mut Vec<String>) -> Result<CalculationItem, OpError> {
    check_dax(
        &format!("expression of calculation item '{}'", p.name),
        &p.expression,
        warnings,
    )?;
    let format = p.format_string_definition.filter(|s| !s.trim().is_empty());
    check_format(
        &format!("calculation item '{}'", p.name),
        format.as_deref(),
        warnings,
    );
    Ok(CalculationItem {
        name: p.name,
        expression: p.expression,
        description: p.description.filter(|s| !s.is_empty()),
        format_string_definition: format,
        ..CalculationItem::default()
    })
}

/// A selection expression set to `p`: the existing one changed in place (its
/// annotations and unknown properties kept), else a new one.
fn set_selection(
    what: &str,
    existing: Option<CalculationGroupExpression>,
    p: SelectionExpressionParam,
    warnings: &mut Vec<String>,
) -> Result<CalculationGroupExpression, OpError> {
    check_dax(what, &p.expression, warnings)?;
    let format = p.format_string_definition.filter(|s| !s.trim().is_empty());
    check_format(&format!("the {what}"), format.as_deref(), warnings);
    let mut selection = existing.unwrap_or_default();
    selection.expression = p.expression;
    selection.format_string_definition = format;
    selection.description = p.description.filter(|s| !s.is_empty());
    Ok(selection)
}

/// Runs `command` on table `id`'s group and reports the group after it.
async fn commit(
    entry: &DocEntry,
    ctx: &Ctx,
    id: ObjectId,
    command: impl pbi_model::Command + 'static,
    warnings: Vec<String>,
) -> Result<CalcGroupEditOut, OpError> {
    let session = entry.session();
    let result = session.execute_document_command(command).await?;
    let edit = DocumentEditOut::committed(ctx, entry, &result);
    Ok(CalcGroupEditOut {
        changed: edit.changed,
        revision: edit.revision,
        dirty: edit.dirty,
        changed_object_ids: edit.changed_object_ids,
        recalculated: edit.recalculated,
        warnings,
        group: group_out(session, id)?,
    })
}

/// Sets table `id`'s group to `group`, renumbered when `renumbered`.
async fn set_group(
    entry: &DocEntry,
    ctx: &Ctx,
    id: ObjectId,
    group: CalculationGroup,
    label: &str,
    warnings: Vec<String>,
) -> Result<CalcGroupEditOut, OpError> {
    commit(
        entry,
        ctx,
        id,
        SetCalculationGroup {
            table: id,
            group,
            label: label.to_owned(),
        },
        warnings,
    )
    .await
}

/// The properties of a new calculation group.
#[derive(Debug, Clone, Default)]
pub(crate) struct NewCalcGroup {
    pub name: Option<String>,
    pub column: Option<String>,
    pub precedence: Option<i64>,
    pub description: Option<String>,
    pub items: Option<Vec<CalcItemParam>>,
}

/// The table of a new calculation group in Power BI Desktop's shape; lineage
/// tags are drawn for the table, the name column and the ordinal column, in
/// that order.
pub(crate) fn calc_group_table(
    session: &Session,
    new: NewCalcGroup,
    warnings: &mut Vec<String>,
) -> Result<Table, OpError> {
    let document = session.document();
    let model = document
        .model
        .as_ref()
        .ok_or_else(|| OpError::no_document("the document has no semantic model"))?;
    let name = match new.name.filter(|n| !n.is_empty()) {
        Some(name) => name,
        None => (1..)
            .map(|n| {
                if n == 1 {
                    DEFAULT_GROUP.to_owned()
                } else {
                    format!("{DEFAULT_GROUP} {n}")
                }
            })
            .find(|n| model.table(n).is_none())
            .unwrap_or_else(|| DEFAULT_GROUP.to_owned()),
    };
    let column = new
        .column
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| DEFAULT_COLUMN.to_owned());
    if names_eq(&column, "Ordinal") {
        return Err(OpError::invalid_params(
            "the column cannot be named Ordinal: the group's ordinal column has that name",
        ));
    }
    let precedence = new.precedence.unwrap_or_else(|| {
        model
            .tables
            .iter()
            .filter_map(|t| t.effective_calculation_group().map(|g| g.precedence))
            .max()
            .map_or(0, |p| p.saturating_add(1))
    });
    let items = new.items.unwrap_or_else(|| {
        vec![CalcItemParam {
            name: DEFAULT_ITEM.0.to_owned(),
            expression: DEFAULT_ITEM.1.to_owned(),
            description: None,
            format_string_definition: None,
        }]
    });
    let mut group = CalculationGroup {
        precedence,
        calculation_items: items
            .into_iter()
            .map(|p| new_item(p, warnings))
            .collect::<Result<_, _>>()?,
        ..CalculationGroup::default()
    };
    renumber(&mut group);
    drop(document);

    let mut table = Table::new(name.clone());
    table.description = new.description.filter(|s| !s.is_empty());
    table.lineage_tag = session.new_lineage_tag();
    table.calculation_group = Some(Box::new(group));
    let automatic = || vec![Annotation::new("SummarizationSetBy", "Automatic")];
    table.columns.push(Column {
        name: column,
        data_type: DataType::String,
        kind: ColumnKind::Data {
            source_column: "Name".to_owned(),
        },
        lineage_tag: session.new_lineage_tag(),
        summarize_by: Some(SummarizeBy::None),
        sort_by_column: Some("Ordinal".to_owned()),
        annotations: automatic(),
        ..Column::default()
    });
    table.columns.push(Column {
        name: "Ordinal".to_owned(),
        data_type: DataType::Int64,
        kind: ColumnKind::Data {
            source_column: "Ordinal".to_owned(),
        },
        is_hidden: true,
        format_string: Some("0".to_owned()),
        lineage_tag: session.new_lineage_tag(),
        summarize_by: Some(SummarizeBy::Sum),
        annotations: automatic(),
        ..Column::default()
    });
    table.partitions.push(Partition {
        name,
        mode: PartitionMode::Import,
        source: PartitionSource::Unknown {
            kind: "calculationGroup".to_owned(),
            props: PropertyBag::new(),
        },
        ..Partition::default()
    });
    Ok(table)
}

/// `model.calcGroup.create`.
#[derive(Debug)]
pub struct ModelCalcGroupCreate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateCalcGroupParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The table name, not used by another table (default `Calculation
    /// group`, numbered when taken).
    #[serde(default)]
    pub name: Option<String>,
    /// The name of the column holding the items' names (default `Name`).
    #[serde(default)]
    pub column: Option<String>,
    /// Higher applies first when several groups apply to a measure; each
    /// group needs its own (default: one more than the model's highest, 0
    /// for the first group).
    #[serde(default)]
    pub precedence: Option<i64>,
    /// The table's description.
    #[serde(default)]
    pub description: Option<String>,
    /// The items, in order (default: one `Calculation item` returning
    /// `SELECTEDMEASURE()`, as Power BI Desktop creates; `[]` for none).
    #[serde(default)]
    pub items: Option<Vec<CalcItemParam>>,
}

impl Command for ModelCalcGroupCreate {
    type Params = CreateCalcGroupParams;
    type Output = CalcGroupEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.calcGroup.create",
            title: "Create a calculation group",
            summary: "Adds a calculation group in Power BI Desktop's shape (Name column sorted by a hidden Ordinal) with its items; turns on discourage implicit measures in the same undo step.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                ("A group with Desktop's first item", r#"{"docId": "d1"}"#),
                (
                    "Time calculations",
                    r#"{"docId": "d1", "name": "Time Calc", "column": "Time Calculation", "precedence": 10, "items": [{"name": "Current", "expression": "SELECTEDMEASURE()"}, {"name": "YTD", "expression": "CALCULATE(SELECTEDMEASURE(), DATESYTD('Date'[Date]))"}]}"#,
                ),
            ],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        let session = entry.session();
        let mut warnings = Vec::new();
        let table = calc_group_table(
            session,
            NewCalcGroup {
                name: params.name,
                column: params.column,
                precedence: params.precedence,
                description: params.description,
                items: params.items,
            },
            &mut warnings,
        )?;
        let discourage = session
            .document()
            .model
            .as_ref()
            .is_some_and(|m| m.discourage_implicit_measures);
        let mut command =
            CommandGroup::new("New calculation group").with(CreateTable { table, index: None });
        if !discourage {
            command = command.with(SetDiscourageImplicitMeasures { value: true });
        }
        let result = session.execute_document_command(command).await?;
        let id = result
            .events
            .iter()
            .find_map(|e| match e {
                ChangeEvent::ObjectAdded { id } => Some(*id),
                _ => None,
            })
            .ok_or_else(|| OpError::internal("the new calculation group has no id"))?;
        let edit = DocumentEditOut::committed(ctx, &entry, &result);
        Ok(CalcGroupEditOut {
            changed: edit.changed,
            revision: edit.revision,
            dirty: edit.dirty,
            changed_object_ids: edit.changed_object_ids,
            recalculated: edit.recalculated,
            warnings,
            group: group_out(session, id)?,
        })
    }
}

/// `model.calcGroup.update`.
#[derive(Debug)]
pub struct ModelCalcGroupUpdate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateCalcGroupParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The table's id (instead of `table`).
    #[serde(default)]
    pub table_id: Option<u64>,
    /// The calculation group's table name.
    #[serde(default)]
    pub table: Option<String>,
    /// Unique in the model.
    #[serde(default)]
    pub precedence: Option<i64>,
    /// The table's description (`""` clears it).
    #[serde(default)]
    pub description: Option<String>,
    /// Applied when several items, or none that exists, are selected
    /// (`null` clears it).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Option<SelectionExpressionParam>")]
    pub multiple_or_empty_selection_expression: Option<Option<SelectionExpressionParam>>,
    /// Applied when the group's column is not filtered (`null` clears it).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Option<SelectionExpressionParam>")]
    pub no_selection_expression: Option<Option<SelectionExpressionParam>>,
}

impl Command for ModelCalcGroupUpdate {
    type Params = UpdateCalcGroupParams;
    type Output = CalcGroupEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.calcGroup.update",
            title: "Change a calculation group",
            summary: "Sets a calculation group's precedence, description and selection expressions (multiple or empty, no selection; null clears) as one undoable edit.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "Precedence",
                    r#"{"docId": "d1", "table": "Time Calc", "precedence": 20}"#,
                ),
                (
                    "Blank when several items are selected",
                    r#"{"docId": "d1", "table": "Time Calc", "multipleOrEmptySelectionExpression": {"expression": "BLANK()"}}"#,
                ),
                (
                    "Clear the no-selection expression",
                    r#"{"docId": "d1", "table": "Time Calc", "noSelectionExpression": null}"#,
                ),
            ],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        let session = entry.session();
        let (id, mut group) = group_target(session, params.table_id, params.table.as_deref())?;
        let mut warnings = Vec::new();
        if let Some(precedence) = params.precedence {
            group.precedence = precedence;
        }
        if let Some(selection) = params.multiple_or_empty_selection_expression {
            let existing = group.multiple_or_empty_selection_expression.take();
            group.multiple_or_empty_selection_expression = selection
                .map(|s| {
                    set_selection(
                        "multiple or empty selection expression",
                        existing,
                        s,
                        &mut warnings,
                    )
                })
                .transpose()?;
        }
        if let Some(selection) = params.no_selection_expression {
            let existing = group.no_selection_expression.take();
            group.no_selection_expression = selection
                .map(|s| set_selection("no selection expression", existing, s, &mut warnings))
                .transpose()?;
        }
        let mut command = CommandGroup::new("Edit calculation group");
        if let Some(description) = clearable(params.description) {
            command = command.with(SetDescription {
                id,
                text: description,
            });
        }
        command = command.with(SetCalculationGroup {
            table: id,
            group,
            label: "Edit calculation group".to_owned(),
        });
        commit(&entry, ctx, id, command, warnings).await
    }
}

/// `model.calcGroup.get`.
#[derive(Debug)]
pub struct ModelCalcGroupGet;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CalcGroupTargetParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The table's id (instead of `table`).
    #[serde(default)]
    pub table_id: Option<u64>,
    /// The calculation group's table name.
    #[serde(default)]
    pub table: Option<String>,
}

impl Command for ModelCalcGroupGet {
    type Params = CalcGroupTargetParams;
    type Output = CalcGroupOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.calcGroup.get",
            title: "Calculation group",
            summary: "A calculation group's column, precedence, items (with their expressions, ordinals and format string expressions) and selection expressions.",
            category: Category::Inspect,
            examples: &[(
                "Time calculations",
                r#"{"docId": "d1", "table": "Time Calc"}"#,
            )],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, _: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        let session = entry.session();
        let (id, _) = group_target(session, params.table_id, params.table.as_deref())?;
        group_out(session, id)
    }
}

/// `model.calcGroup.delete`.
#[derive(Debug)]
pub struct ModelCalcGroupDelete;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeleteCalcGroupParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The table's id (instead of `table`).
    #[serde(default)]
    pub table_id: Option<u64>,
    /// The calculation group's table name.
    #[serde(default)]
    pub table: Option<String>,
    /// Only list what refers to the group (DAX, report fields and filters on
    /// its column); the document is unchanged.
    #[serde(default)]
    pub dry_run: bool,
}

impl Command for ModelCalcGroupDelete {
    type Params = DeleteCalcGroupParams;
    type Output = ObjectDeleteOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.calcGroup.delete",
            title: "Delete a calculation group",
            summary: "Deletes a calculation group with its items as one undoable edit and lists what referred to it; dryRun only lists them. Discourage implicit measures stays on, as in Desktop.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "What a delete breaks",
                    r#"{"docId": "d1", "table": "Time Calc", "dryRun": true}"#,
                ),
                ("Delete", r#"{"docId": "d1", "table": "Time Calc"}"#),
            ],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        let (id, _) = group_target(entry.session(), params.table_id, params.table.as_deref())?;
        delete_object(&entry, ctx, id, DeleteTable { table: id }, params.dry_run).await
    }
}

/// `model.calcItem.create`.
#[derive(Debug)]
pub struct ModelCalcItemCreate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateCalcItemParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The table's id (instead of `table`).
    #[serde(default)]
    pub table_id: Option<u64>,
    /// The calculation group's table name.
    #[serde(default)]
    pub table: Option<String>,
    /// The item's name, unique in the group.
    pub name: String,
    /// The DAX expression; `SELECTEDMEASURE()` is the measure it applies to.
    pub expression: String,
    #[serde(default)]
    pub description: Option<String>,
    /// A DAX expression returning the format string of the item's results.
    #[serde(default)]
    pub format_string_definition: Option<String>,
    /// Its position, 0 first (default: last).
    #[serde(default)]
    pub index: Option<usize>,
}

impl Command for ModelCalcItemCreate {
    type Params = CreateCalcItemParams;
    type Output = CalcGroupEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.calcItem.create",
            title: "Create a calculation item",
            summary: "Adds a calculation item as one undoable edit and renumbers the items; the group's column has the row at once. DAX that does not parse is kept with a warning.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[(
                "Prior year",
                r#"{"docId": "d1", "table": "Time Calc", "name": "PY", "expression": "CALCULATE(SELECTEDMEASURE(), SAMEPERIODLASTYEAR('Date'[Date]))"}"#,
            )],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        let (id, mut group) =
            group_target(entry.session(), params.table_id, params.table.as_deref())?;
        let mut warnings = Vec::new();
        let item = new_item(
            CalcItemParam {
                name: params.name,
                expression: params.expression,
                description: params.description,
                format_string_definition: params.format_string_definition,
            },
            &mut warnings,
        )?;
        sort_by_ordinal(&mut group.calculation_items);
        let at = params
            .index
            .unwrap_or(usize::MAX)
            .min(group.calculation_items.len());
        group.calculation_items.insert(at, item);
        renumber(&mut group);
        set_group(&entry, ctx, id, group, "New calculation item", warnings).await
    }
}

/// `model.calcItem.update`.
#[derive(Debug)]
pub struct ModelCalcItemUpdate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateCalcItemParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The table's id (instead of `table`).
    #[serde(default)]
    pub table_id: Option<u64>,
    /// The calculation group's table name.
    #[serde(default)]
    pub table: Option<String>,
    /// The item's current name.
    pub item: String,
    /// A new name, unique in the group. DAX and report filters naming the
    /// item's old value are not rewritten.
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub expression: Option<String>,
    /// `""` clears it.
    #[serde(default)]
    pub description: Option<String>,
    /// A DAX expression returning the format string of the item's results
    /// (`""` clears it).
    #[serde(default)]
    pub format_string_definition: Option<String>,
}

impl Command for ModelCalcItemUpdate {
    type Params = UpdateCalcItemParams;
    type Output = CalcGroupEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.calcItem.update",
            title: "Change a calculation item",
            summary: "Renames a calculation item or sets its expression, description or format string expression (\"\" clears) as one undoable edit; DAX that does not parse is kept with a warning.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "Expression",
                    r#"{"docId": "d1", "table": "Time Calc", "item": "YTD", "expression": "CALCULATE(SELECTEDMEASURE(), DATESYTD('Date'[Date], \"6/30\"))"}"#,
                ),
                (
                    "Dynamic format string",
                    r#"{"docId": "d1", "table": "Time Calc", "item": "YoY %", "formatStringDefinition": "\"0.0%\""}"#,
                ),
            ],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        let (id, mut group) =
            group_target(entry.session(), params.table_id, params.table.as_deref())?;
        let at = item_index(&group, &params.item)?;
        let mut warnings = Vec::new();
        let item = group
            .calculation_items
            .get_mut(at)
            .ok_or_else(|| OpError::not_found(format!("no calculation item '{}'", params.item)))?;
        if let Some(name) = params.name {
            item.name = name;
        }
        if let Some(expression) = params.expression {
            check_dax(
                &format!("expression of calculation item '{}'", item.name),
                &expression,
                &mut warnings,
            )?;
            item.expression = expression;
        }
        if let Some(description) = clearable(params.description) {
            item.description = description;
        }
        if let Some(format) = params.format_string_definition {
            let format = (!format.trim().is_empty()).then_some(format);
            check_format(
                &format!("calculation item '{}'", item.name),
                format.as_deref(),
                &mut warnings,
            );
            item.format_string_definition = format;
        }
        set_group(&entry, ctx, id, group, "Edit calculation item", warnings).await
    }
}

/// `model.calcItem.delete`.
#[derive(Debug)]
pub struct ModelCalcItemDelete;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CalcItemTargetParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The table's id (instead of `table`).
    #[serde(default)]
    pub table_id: Option<u64>,
    /// The calculation group's table name.
    #[serde(default)]
    pub table: Option<String>,
    /// The item's name.
    pub item: String,
}

impl Command for ModelCalcItemDelete {
    type Params = CalcItemTargetParams;
    type Output = CalcGroupEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.calcItem.delete",
            title: "Delete a calculation item",
            summary: "Deletes a calculation item as one undoable edit and numbers the others again in order; the group's column loses the row at once.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[(
                "Delete",
                r#"{"docId": "d1", "table": "Time Calc", "item": "PY"}"#,
            )],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        let (id, mut group) =
            group_target(entry.session(), params.table_id, params.table.as_deref())?;
        sort_by_ordinal(&mut group.calculation_items);
        let at = item_index(&group, &params.item)?;
        group.calculation_items.remove(at);
        renumber(&mut group);
        set_group(
            &entry,
            ctx,
            id,
            group,
            "Delete calculation item",
            Vec::new(),
        )
        .await
    }
}

/// `model.calcItem.move`.
#[derive(Debug)]
pub struct ModelCalcItemMove;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MoveCalcItemParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The table's id (instead of `table`).
    #[serde(default)]
    pub table_id: Option<u64>,
    /// The calculation group's table name.
    #[serde(default)]
    pub table: Option<String>,
    /// The item's name.
    pub item: String,
    /// Its new position, 0 first (past the end: last).
    pub index: usize,
}

impl Command for ModelCalcItemMove {
    type Params = MoveCalcItemParams;
    type Output = CalcGroupEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.calcItem.move",
            title: "Move a calculation item",
            summary: "Moves a calculation item to another position as one undoable edit and numbers the items again in order (the group's column sorts by them).",
            category: Category::Edit,
            mutates_document: true,
            examples: &[(
                "First",
                r#"{"docId": "d1", "table": "Time Calc", "item": "YTD", "index": 0}"#,
            )],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        let (id, mut group) =
            group_target(entry.session(), params.table_id, params.table.as_deref())?;
        sort_by_ordinal(&mut group.calculation_items);
        let at = item_index(&group, &params.item)?;
        let item = group.calculation_items.remove(at);
        let to = params.index.min(group.calculation_items.len());
        group.calculation_items.insert(to, item);
        renumber(&mut group);
        set_group(&entry, ctx, id, group, "Move calculation item", Vec::new()).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_are_numbered_in_order() {
        let mut group = CalculationGroup {
            calculation_items: vec![
                CalculationItem::new("B", "1"),
                CalculationItem {
                    ordinal: Some(7),
                    ..CalculationItem::new("A", "2")
                },
            ],
            ..CalculationGroup::default()
        };
        renumber(&mut group);
        let ordinals: Vec<_> = group
            .calculation_items
            .iter()
            .map(|i| (i.name.as_str(), i.ordinal))
            .collect();
        assert_eq!(ordinals, [("B", Some(0)), ("A", Some(1))]);
        assert_eq!(item_index(&group, "a").ok(), Some(1));
        assert!(item_index(&group, "C").is_err());
    }
}
