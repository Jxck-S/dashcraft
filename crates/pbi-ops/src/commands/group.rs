//! Groups and bins (M10.8): `model.group.create`, `model.group.update` and
//! `model.group.get`. A group is a calculated column on another column of
//! its table with Power BI Desktop's grouping metadata
//! ([`pbi_core::grouping`]); it is deleted like any column
//! (`model.column.delete`).

use pbi_core::grouping::{
    self, BinUnit, GroupDefinition, GroupValue, Grouping, ListGroup, MAX_GROUP_VALUES,
};
use pbi_model::{
    ChangeEvent, Column, CommandGroup, CreateColumn, DataType, ObjectId, ObjectPath,
    ReplaceObjects, Snapshot, Table,
};
use pbi_session::{FilterSpec, RenameObject, Session, Value, value_to_json};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use super::edit::{DocumentEditOut, column_target};
use super::{BASE, SINCE_0_6_0, bounded, doc, loaded_doc};
use crate::command::{Category, Command, CommandMeta};
use crate::ctx::Ctx;
use crate::dto::RecalculatedOut;
use crate::error::OpError;
use crate::resolve;
use crate::workspace::Workspace;

/// The default and largest number of values `model.group.get` returns.
const DEFAULT_VALUES: usize = 1000;

/// One list group: its name and the values of the grouped column it holds.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GroupParam {
    /// The group's name (a value of the group column).
    pub name: String,
    /// Values of the grouped column: `null` is BLANK; strings for text
    /// columns, numbers for numeric columns, `YYYY-MM-DD[Thh:mm:ss]` for
    /// dates and true/false for true/false columns.
    pub values: Vec<Json>,
}

/// The unit of a bin size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum BinUnitParam {
    /// Numbers (numeric columns; the default).
    Number,
    Year,
    Month,
    Day,
    Hour,
    Minute,
    Second,
}

impl From<BinUnitParam> for BinUnit {
    fn from(unit: BinUnitParam) -> Self {
        match unit {
            BinUnitParam::Number => BinUnit::Number,
            BinUnitParam::Year => BinUnit::Year,
            BinUnitParam::Month => BinUnit::Month,
            BinUnitParam::Day => BinUnit::Day,
            BinUnitParam::Hour => BinUnit::Hour,
            BinUnitParam::Minute => BinUnit::Minute,
            BinUnitParam::Second => BinUnit::Second,
        }
    }
}

impl From<BinUnit> for BinUnitParam {
    fn from(unit: BinUnit) -> Self {
        match unit {
            BinUnit::Number => BinUnitParam::Number,
            BinUnit::Year => BinUnitParam::Year,
            BinUnit::Month => BinUnitParam::Month,
            BinUnit::Day => BinUnitParam::Day,
            BinUnit::Hour => BinUnitParam::Hour,
            BinUnit::Minute => BinUnitParam::Minute,
            BinUnit::Second => BinUnitParam::Second,
        }
    }
}

/// A group column's definition.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GroupDefinitionOut {
    /// `list` (groups of values) or `bins`.
    pub kind: String,
    /// The grouped column (same table).
    pub source_column: String,
    /// `list`: the groups in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<GroupParam>,
    /// `list`: the name of the group of the other values (absent: they keep
    /// their own value).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other: Option<String>,
    /// `bins`: the size of a bin, in `unit`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bin_size: Option<f64>,
    /// `bins`: the unit of the size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<BinUnitParam>,
    /// `bins` by count: the number of bins asked for (the size was computed
    /// from the values when the bins were defined).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bin_count: Option<u32>,
}

impl GroupDefinitionOut {
    fn of(definition: &GroupDefinition) -> Self {
        let mut out = GroupDefinitionOut {
            kind: String::new(),
            source_column: definition.source_column.clone(),
            groups: Vec::new(),
            other: None,
            bin_size: None,
            unit: None,
            bin_count: None,
        };
        match &definition.grouping {
            Grouping::List { groups, other } => {
                out.kind = "list".into();
                out.groups = groups
                    .iter()
                    .map(|g| GroupParam {
                        name: g.name.clone(),
                        values: g.values.iter().map(GroupValue::to_json).collect(),
                    })
                    .collect();
                out.other.clone_from(other);
            }
            Grouping::Bins { size, unit, count } => {
                out.kind = "bins".into();
                out.bin_size = Some(*size);
                out.unit = Some((*unit).into());
                out.bin_count = *count;
            }
        }
        out
    }
}

/// The grouping fields of `model.group.create` and `model.group.update`.
struct Spec {
    groups: Option<Vec<GroupParam>>,
    other: Option<String>,
    bin_size: Option<f64>,
    bin_count: Option<u32>,
    unit: Option<BinUnitParam>,
}

impl Spec {
    fn is_empty(&self) -> bool {
        self.groups.is_none()
            && self.other.is_none()
            && self.bin_size.is_none()
            && self.bin_count.is_none()
            && self.unit.is_none()
    }

    /// Bins by count whose size is still to be computed from the values.
    fn needs_values(&self) -> bool {
        self.bin_count.is_some() && self.bin_size.is_none()
    }
}

/// The grouping `spec` describes for `source` (of `table`), computing the
/// size of bins by count from the loaded values; also returns whether it
/// computed one (the edit then depends on the data).
async fn grouping_of(
    session: &Session,
    table: &str,
    source: &Column,
    spec: Spec,
) -> Result<(Grouping, bool), OpError> {
    let invalid = |e: grouping::GroupingError| OpError::invalid_params(e.0);
    match spec {
        Spec {
            groups: Some(groups),
            other,
            bin_size: None,
            bin_count: None,
            unit: None,
        } => {
            if groups.len() > grouping::MAX_GROUPS {
                return Err(OpError::invalid_params(format!(
                    "{} groups; the maximum is {}",
                    groups.len(),
                    grouping::MAX_GROUPS
                )));
            }
            let total: usize = groups.iter().map(|g| g.values.len()).sum();
            bounded("the number of grouped values", total, MAX_GROUP_VALUES)?;
            let groups = groups
                .into_iter()
                .map(|g| {
                    let values = g
                        .values
                        .iter()
                        .map(|v| GroupValue::from_json(v, &source.data_type))
                        .collect::<Result<Vec<_>, _>>()?;
                    Ok(ListGroup {
                        name: g.name.trim().to_owned(),
                        values,
                    })
                })
                .collect::<Result<Vec<_>, grouping::GroupingError>>()
                .map_err(invalid)?;
            let other = other.map(|o| o.trim().to_owned());
            let grouping = Grouping::List { groups, other };
            grouping::validate(&source.data_type, &grouping).map_err(invalid)?;
            Ok((grouping, false))
        }
        Spec {
            groups: Some(_), ..
        } => Err(OpError::invalid_params(
            "a list group takes groups (and other), not binSize, binCount or unit",
        )),
        Spec { other: Some(_), .. } => Err(OpError::invalid_params(
            "other names the group of the values left out of groups: give groups",
        )),
        Spec {
            bin_size: None,
            bin_count: None,
            ..
        } => Err(OpError::invalid_params(
            "define the group: groups (lists of values), binSize or binCount",
        )),
        Spec {
            bin_size,
            bin_count,
            unit,
            ..
        } => {
            let is_date = source.data_type == DataType::DateTime;
            let unit = unit.map(BinUnit::from);
            let (size, unit, computed) = match (bin_size, bin_count) {
                (Some(size), _) => {
                    let unit = unit.unwrap_or(if is_date {
                        BinUnit::Day
                    } else {
                        BinUnit::Number
                    });
                    (size, unit, false)
                }
                (None, Some(count)) => {
                    if count == 0 || count > grouping::MAX_BIN_COUNT {
                        return Err(OpError::invalid_params(format!(
                            "binCount must be between 1 and {}",
                            grouping::MAX_BIN_COUNT
                        )));
                    }
                    if unit.is_some() {
                        return Err(OpError::invalid_params(
                            "bins by count compute their size and unit from the values: drop unit",
                        ));
                    }
                    let (size, unit) = count_size(session, table, source, count).await?;
                    (size, unit, true)
                }
                (None, None) => {
                    return Err(OpError::invalid_params("give binSize or binCount"));
                }
            };
            let grouping = Grouping::Bins {
                size,
                unit,
                count: bin_count,
            };
            grouping::validate(&source.data_type, &grouping).map_err(invalid)?;
            Ok((grouping, computed))
        }
    }
}

/// The bin size and unit that split the loaded values of `source` into
/// `count` bins.
async fn count_size(
    session: &Session,
    table: &str,
    source: &Column,
    count: u32,
) -> Result<(f64, BinUnit), OpError> {
    let stats = session
        .column_stats(table, &source.name)
        .await
        .map_err(|e| {
            OpError::invalid_params(format!(
                "bins by count need the column's values; load the data first ({e})"
            ))
        })?;
    let min = stats.min.as_f64();
    let max = stats.max.as_f64();
    let span = match (min, max) {
        (Some(min), Some(max)) => max - min,
        _ => 0.0,
    };
    Ok(match source.data_type {
        DataType::DateTime => grouping::date_bin_size(span, count),
        _ => (
            grouping::number_bin_size(
                min.unwrap_or(0.0),
                max.unwrap_or(0.0),
                count,
                source.data_type == DataType::Int64,
            ),
            BinUnit::Number,
        ),
    })
}

/// The grouping fields of a journal entry that replays `grouping`
/// deterministically (bins by count with their computed size).
fn journal_spec(params: &mut serde_json::Map<String, Json>, grouping: &Grouping) {
    if let Grouping::Bins { size, unit, .. } = grouping {
        params.insert("binSize".into(), Json::from(*size));
        if let Ok(unit) = serde_json::to_value(BinUnitParam::from(*unit)) {
            params.insert("unit".into(), unit);
        }
    }
}

/// The column `id` and its table.
fn find_column(session: &Session, id: ObjectId) -> Result<(Table, Column), OpError> {
    let missing = || OpError::not_found(format!("no column with id {}", id.get()));
    let document = session.document();
    let Some(ObjectPath::Column { table, column }) = document.locate(id) else {
        return Err(missing());
    };
    let table = document
        .model
        .as_ref()
        .and_then(|m| m.tables.get(table))
        .ok_or_else(missing)?;
    let column = table.columns.get(column).ok_or_else(missing)?;
    Ok((table.clone(), column.clone()))
}

/// `base`, or `base 2`, `base 3`, … when a column or measure of `table`
/// already has that name.
fn unique_name(table: &Table, base: &str) -> String {
    let taken = |name: &str| table.column(name).is_some() || table.measure(name).is_some();
    if !taken(base) {
        return base.to_owned();
    }
    (2..)
        .map(|n| format!("{base} {n}"))
        .find(|name| !taken(name))
        .unwrap_or_else(|| base.to_owned())
}

/// The definition of group column `column` of `table` and its source
/// column.
fn definition_of(table: &Table, column: &Column) -> Result<(GroupDefinition, Column), OpError> {
    let mut definition = grouping::read(column)
        .map_err(|e| OpError::invalid_params(format!("'{}': {}", column.name, e.0)))?
        .ok_or_else(|| {
            OpError::invalid_params(format!(
                "{} is not a group or bin column",
                pbi_model::dax_column_ref(&table.name, &column.name)
            ))
        })?;
    let source = grouping::source_in(table, column, &definition)
        .cloned()
        .ok_or_else(|| {
            OpError::invalid_params(format!(
                "the grouped column {} of '{}' is not in the table",
                pbi_model::dax_column_ref(&table.name, &definition.source_column),
                column.name
            ))
        })?;
    definition.source_column.clone_from(&source.name);
    Ok((definition, source))
}

/// Result of `model.group.create` and `model.group.update`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GroupOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    /// The group column and what depends on it, recomputed over the loaded
    /// data (absent when none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recalculated: Vec<RecalculatedOut>,
    pub column_id: u64,
    pub table: String,
    pub name: String,
    /// `string` (list groups), `int64`, `double` or `dateTime` (bins).
    pub data_type: String,
    /// The DAX expression of the group column.
    pub expression: String,
    pub definition: GroupDefinitionOut,
}

impl GroupOut {
    fn new(
        edit: DocumentEditOut,
        table: &Table,
        column: &Column,
        definition: &GroupDefinition,
    ) -> Self {
        GroupOut {
            changed: edit.changed,
            revision: edit.revision,
            dirty: edit.dirty,
            changed_object_ids: edit.changed_object_ids,
            recalculated: edit.recalculated,
            column_id: column.id.get(),
            table: table.name.clone(),
            name: column.name.clone(),
            data_type: column.data_type.as_str().to_owned(),
            expression: column.expression().unwrap_or_default().to_owned(),
            definition: GroupDefinitionOut::of(definition),
        }
    }
}

/// `model.group.create`.
#[derive(Debug)]
pub struct ModelGroupCreate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateGroupParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The grouped column's id (instead of `table` and `column`).
    #[serde(default)]
    pub column_id: Option<u64>,
    /// The grouped column's table.
    #[serde(default)]
    pub table: Option<String>,
    /// The grouped column.
    #[serde(default)]
    pub column: Option<String>,
    /// The group column's name (default `<column> (groups)` or
    /// `<column> (bins)`, numbered when taken).
    #[serde(default)]
    pub name: Option<String>,
    /// A list group: the groups of values, in order.
    #[serde(default)]
    pub groups: Option<Vec<GroupParam>>,
    /// A list group: puts the values left out of `groups` in a group of
    /// this name (Desktop's "Include Other group"); without it they keep
    /// their own value.
    #[serde(default)]
    pub other: Option<String>,
    /// Bins of this size (number and date columns), in `unit`.
    #[serde(default)]
    pub bin_size: Option<f64>,
    /// Bins by count: the size (and, for dates, the unit) that splits the
    /// column's loaded values into this many bins (with `binSize`: the size
    /// computed for this count).
    #[serde(default)]
    pub bin_count: Option<u32>,
    /// The unit of `binSize`: `number` for numeric columns (default);
    /// `year`, `month`, `day` (default), `hour`, `minute` or `second` for
    /// date columns.
    #[serde(default)]
    pub unit: Option<BinUnitParam>,
}

impl Command for ModelGroupCreate {
    type Params = CreateGroupParams;
    type Output = GroupOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.group.create",
            title: "New group",
            summary: "Adds a group column: named lists of values (with an optional Other group) or bins by size or count of a number or date column; one undoable edit.",
            category: Category::Edit,
            mutates_document: true,
            since: SINCE_0_6_0,
            examples: &[
                (
                    "Group categories",
                    r#"{"docId": "d1", "table": "Products", "column": "Category", "groups": [{"name": "Outdoor", "values": ["Camping", "Hiking"]}], "other": "Other"}"#,
                ),
                (
                    "Price bins of 100",
                    r#"{"docId": "d1", "table": "Products", "column": "List Price", "binSize": 100}"#,
                ),
                (
                    "Launch dates in 10 bins",
                    r#"{"docId": "d1", "table": "Products", "column": "Launch Date", "binCount": 10}"#,
                ),
            ],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let spec = Spec {
            groups: params.groups.clone(),
            other: params.other.clone(),
            bin_size: params.bin_size,
            bin_count: params.bin_count,
            unit: params.unit,
        };
        let entry = if spec.needs_values() {
            loaded_doc(ws, &params.doc_id, ctx).await?
        } else {
            doc(ws, &params.doc_id)?
        };
        resolve::require_model(&entry)?;
        let session = entry.session();
        let source_id = column_target(
            session,
            params.column_id,
            params.table.as_deref(),
            params.column.as_deref(),
        )?;
        let (table, source) = find_column(session, source_id)?;
        let (grouping, computed) = grouping_of(session, &table.name, &source, spec).await?;
        let name = match params.name.as_deref().map(str::trim) {
            Some(name) if !name.is_empty() => name.to_owned(),
            _ => unique_name(&table, &grouping::default_name(&source.name, &grouping)),
        };
        let mut column = grouping::group_column(&table.name, &source, &name, &grouping, None)
            .map_err(|e| OpError::invalid_params(e.0))?;
        column.lineage_tag = session.new_lineage_tag();
        if computed && let Ok(Json::Object(mut journal)) = serde_json::to_value(&params) {
            journal_spec(&mut journal, &grouping);
            ctx.journal_as(Self::meta().id, Json::Object(journal));
        }
        let label = format!("New group '{name}'");
        let result = session
            .execute_document_command(CommandGroup::new(label).with(CreateColumn {
                table: table.id,
                column,
                index: None,
            }))
            .await?;
        let id = result
            .events
            .iter()
            .find_map(|e| match e {
                ChangeEvent::ObjectAdded { id } => Some(*id),
                _ => None,
            })
            .ok_or_else(|| OpError::internal("the new group column has no id"))?;
        let (table, column) = find_column(session, id)?;
        let definition = GroupDefinition {
            source_column: source.name.clone(),
            grouping,
        };
        let edit = DocumentEditOut::committed(ctx, &entry, &result);
        Ok(GroupOut::new(edit, &table, &column, &definition))
    }
}

/// `model.group.update`.
#[derive(Debug)]
pub struct ModelGroupUpdate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateGroupParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The group column's id (instead of `table` and `column`).
    #[serde(default)]
    pub column_id: Option<u64>,
    /// The group column's table.
    #[serde(default)]
    pub table: Option<String>,
    /// The group column.
    #[serde(default)]
    pub column: Option<String>,
    /// A new name for the group column (DAX that refers to it is
    /// rewritten).
    #[serde(default)]
    pub name: Option<String>,
    /// New groups of a list group (replaces the definition, with `other`).
    #[serde(default)]
    pub groups: Option<Vec<GroupParam>>,
    /// With `groups`: the name of the group of the other values (absent:
    /// they keep their own value).
    #[serde(default)]
    pub other: Option<String>,
    /// A new bin size (replaces the definition, with `unit`).
    #[serde(default)]
    pub bin_size: Option<f64>,
    /// A new bin count (the size is computed from the loaded values).
    #[serde(default)]
    pub bin_count: Option<u32>,
    /// The unit of `binSize` (see `model.group.create`).
    #[serde(default)]
    pub unit: Option<BinUnitParam>,
}

impl Command for ModelGroupUpdate {
    type Params = UpdateGroupParams;
    type Output = GroupOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.group.update",
            title: "Edit groups",
            summary: "Redefines a group or bin column (its groups, Other group, bin size or count) and optionally renames it, as one undoable edit.",
            category: Category::Edit,
            mutates_document: true,
            since: SINCE_0_6_0,
            examples: &[
                (
                    "Change the bin size",
                    r#"{"docId": "d1", "table": "Products", "column": "List Price (bins)", "binSize": 250}"#,
                ),
                (
                    "Rename a group column",
                    r#"{"docId": "d1", "table": "Products", "column": "Category (groups)", "name": "Category Group"}"#,
                ),
            ],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let spec = Spec {
            groups: params.groups.clone(),
            other: params.other.clone(),
            bin_size: params.bin_size,
            bin_count: params.bin_count,
            unit: params.unit,
        };
        let entry = if spec.needs_values() {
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
        let (table, column) = find_column(session, id)?;
        let (definition, source) = definition_of(&table, &column)?;
        let (grouping, computed) = if spec.is_empty() {
            (definition.grouping, false)
        } else {
            grouping_of(session, &table.name, &source, spec).await?
        };
        let name = params
            .name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .unwrap_or(&column.name)
            .to_owned();
        let redefined =
            grouping::group_column(&table.name, &source, &column.name, &grouping, Some(&column))
                .map_err(|e| OpError::invalid_params(e.0))?;
        let label = format!("Edit group '{}'", column.name);
        let mut command = CommandGroup::new(label.clone()).with(ReplaceObjects {
            label,
            items: vec![Snapshot::Column(redefined)],
        });
        if name != column.name {
            command = command.with(RenameObject {
                object: id,
                new_name: name,
            });
        }
        if computed && let Ok(Json::Object(mut journal)) = serde_json::to_value(&params) {
            journal_spec(&mut journal, &grouping);
            ctx.journal_as(Self::meta().id, Json::Object(journal));
        }
        let result = session.execute_document_command(command).await?;
        let (table, column) = find_column(session, id)?;
        let definition = GroupDefinition {
            source_column: source.name.clone(),
            grouping,
        };
        let edit = DocumentEditOut::committed(ctx, &entry, &result);
        Ok(GroupOut::new(edit, &table, &column, &definition))
    }
}

/// `model.group.get`.
#[derive(Debug)]
pub struct ModelGroupGet;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetGroupParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The column's id (instead of `table` and `column`).
    #[serde(default)]
    pub column_id: Option<u64>,
    /// The column's table.
    #[serde(default)]
    pub table: Option<String>,
    /// A group column (to edit it) or the column to group.
    #[serde(default)]
    pub column: Option<String>,
    /// The most distinct values to return (default and maximum 1000).
    #[serde(default)]
    pub limit: Option<usize>,
}

/// Result of `model.group.get`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GroupGetOut {
    pub column_id: u64,
    pub table: String,
    pub name: String,
    /// Whether the column is a group or bin column (then `definition` is
    /// set and the values are its grouped column's).
    pub is_group: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<GroupDefinitionOut>,
    /// The column grouped: the group's grouped column, else the column.
    pub source_column: String,
    /// The grouped column's type (`string`, `int64`, `double`, `decimal`,
    /// `dateTime`, `boolean`).
    pub source_data_type: String,
    /// Whether the grouped column can have bins (numbers and dates).
    pub can_bin: bool,
    /// Whether the column's data is loaded (`values`, `min`, `max` and
    /// the suggested bin size need it).
    pub loaded: bool,
    /// The grouped column's distinct values, sorted (BLANK first, as
    /// `null`).
    pub values: Vec<Json>,
    /// Whether there are more distinct values than `values` holds.
    pub truncated: bool,
    pub min: Json,
    pub max: Json,
    /// The bin size (in `suggestedUnit`) that splits the values into about
    /// ten bins (bins only, with loaded data).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested_bin_size: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested_unit: Option<BinUnitParam>,
}

/// The number of bins `model.group.get` suggests a size for.
const SUGGESTED_BINS: u32 = 10;

impl Command for ModelGroupGet {
    type Params = GetGroupParams;
    type Output = GroupGetOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.group.get",
            title: "Read a group",
            summary: "Returns a group or bin column's definition, or a column's distinct values, range and suggested bin size for a new group.",
            category: Category::Inspect,
            since: SINCE_0_6_0,
            examples: &[
                (
                    "Read a group",
                    r#"{"docId": "d1", "table": "Products", "column": "Category (groups)"}"#,
                ),
                (
                    "Values of a column to group",
                    r#"{"docId": "d1", "table": "Products", "column": "Category"}"#,
                ),
            ],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let limit = bounded(
            "limit",
            params.limit.unwrap_or(DEFAULT_VALUES),
            DEFAULT_VALUES,
        )?;
        let entry = loaded_doc(ws, &params.doc_id, ctx).await?;
        resolve::require_model(&entry)?;
        let session = entry.session();
        let id = column_target(
            session,
            params.column_id,
            params.table.as_deref(),
            params.column.as_deref(),
        )?;
        let (table, column) = find_column(session, id)?;
        let (definition, source) = if grouping::is_group_column(&column) {
            let (definition, source) = definition_of(&table, &column)?;
            (Some(GroupDefinitionOut::of(&definition)), source)
        } else {
            (None, column.clone())
        };
        let can_bin = matches!(
            source.data_type,
            DataType::Int64 | DataType::Double | DataType::Decimal | DataType::DateTime
        );
        let mut out = GroupGetOut {
            column_id: column.id.get(),
            table: table.name.clone(),
            name: column.name.clone(),
            is_group: definition.is_some(),
            definition,
            source_column: source.name.clone(),
            source_data_type: source.data_type.as_str().to_owned(),
            can_bin,
            loaded: false,
            values: Vec::new(),
            truncated: false,
            min: Json::Null,
            max: Json::Null,
            suggested_bin_size: None,
            suggested_unit: None,
        };
        let Ok(stats) = session.column_stats(&table.name, &source.name).await else {
            return Ok(out);
        };
        out.loaded = true;
        out.min = value_to_json(&stats.min);
        out.max = value_to_json(&stats.max);
        if can_bin && stats.count > 0 {
            let (size, unit) = count_size(session, &table.name, &source, SUGGESTED_BINS).await?;
            out.suggested_bin_size = Some(size);
            out.suggested_unit = Some(unit.into());
        }
        let query = format!(
            "EVALUATE DISTINCT({})",
            pbi_model::dax_column_ref(&table.name, &source.name)
        );
        let tables = session
            .dax_query_tables(
                &query,
                &FilterSpec::default(),
                ctx.cancel_token().child_token(),
            )
            .await?;
        let mut values: Vec<Value> = tables
            .first()
            .map(|t| {
                t.rows()
                    .into_iter()
                    .filter_map(|row| row.into_iter().next())
                    .collect()
            })
            .unwrap_or_default();
        values.sort_by(|a, b| match (a.is_blank(), b.is_blank()) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            _ => a.total_cmp(b),
        });
        out.truncated = values.len() > limit;
        out.values = values.iter().take(limit).map(value_to_json).collect();
        Ok(out)
    }
}
