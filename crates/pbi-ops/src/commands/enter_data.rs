//! "Enter data" commands (M10.2): static tables whose rows are stored in
//! their M query, written as Power BI Desktop's Create Table dialog writes
//! them ([`pbi_core::enter_data`]).

use pbi_core::enter_data::{EnterData, EnterDataColumn, EnterDataType};
use pbi_model::{
    ChangeEvent, Column, ColumnKind, CreateTable, ObjectId, ObjectPath, PartitionMode,
    PartitionSource, SetTableDefinition, SummarizeBy, Table, names_eq,
};
use pbi_session::Session;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::edit::{DependentOut, DocumentEditOut, table_target};
use super::{BASE, SINCE_0_6_0, doc};
use crate::command::{Category, Command, CommandMeta};
use crate::ctx::Ctx;
use crate::dto::RecalculatedOut;
use crate::error::OpError;
use crate::resolve;
use crate::workspace::Workspace;

/// The type of an Enter-data column, as Power BI Desktop's Create Table
/// dialog sets it (the `Changed Type` step).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum EnterDataTypeParam {
    /// `type text`.
    Text,
    /// `Int64.Type`.
    WholeNumber,
    /// `type number`.
    DecimalNumber,
    /// `Currency.Type`.
    FixedDecimalNumber,
    /// `Percentage.Type` (`10%` is 0.1).
    Percentage,
    /// `type datetime`.
    DateTime,
    /// `type date`.
    Date,
    /// `type time`.
    Time,
    /// `type logical`.
    TrueFalse,
}

impl From<EnterDataTypeParam> for EnterDataType {
    fn from(t: EnterDataTypeParam) -> Self {
        match t {
            EnterDataTypeParam::Text => EnterDataType::Text,
            EnterDataTypeParam::WholeNumber => EnterDataType::WholeNumber,
            EnterDataTypeParam::DecimalNumber => EnterDataType::DecimalNumber,
            EnterDataTypeParam::FixedDecimalNumber => EnterDataType::FixedDecimalNumber,
            EnterDataTypeParam::Percentage => EnterDataType::Percentage,
            EnterDataTypeParam::DateTime => EnterDataType::DateTime,
            EnterDataTypeParam::Date => EnterDataType::Date,
            EnterDataTypeParam::Time => EnterDataType::Time,
            EnterDataTypeParam::TrueFalse => EnterDataType::TrueFalse,
        }
    }
}

impl From<EnterDataType> for EnterDataTypeParam {
    fn from(t: EnterDataType) -> Self {
        match t {
            EnterDataType::Text => EnterDataTypeParam::Text,
            EnterDataType::WholeNumber => EnterDataTypeParam::WholeNumber,
            EnterDataType::DecimalNumber => EnterDataTypeParam::DecimalNumber,
            EnterDataType::FixedDecimalNumber => EnterDataTypeParam::FixedDecimalNumber,
            EnterDataType::Percentage => EnterDataTypeParam::Percentage,
            EnterDataType::DateTime => EnterDataTypeParam::DateTime,
            EnterDataType::Date => EnterDataTypeParam::Date,
            EnterDataType::Time => EnterDataTypeParam::Time,
            EnterDataType::TrueFalse => EnterDataTypeParam::TrueFalse,
        }
    }
}

/// A column of the table being entered.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EnterDataColumnParam {
    /// The column name (unique, case-insensitive).
    pub name: String,
    /// The column type; absent: detected from the values as Desktop does
    /// (whole number, decimal number, percentage, true/false, date,
    /// date/time, else text).
    #[serde(default)]
    pub data_type: Option<EnterDataTypeParam>,
}

/// A column of an Enter-data table.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EnterDataColumnOut {
    /// The model column (absent when the model has no column for this
    /// query column).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column_id: Option<u64>,
    /// The column name in the query (and the dialog).
    pub name: String,
    /// The model column's name when it was renamed in the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_name: Option<String>,
    pub data_type: EnterDataTypeParam,
}

/// The checked content of an Enter-data edit: names trimmed, absent types
/// detected from the values, blank cells of typed columns made null.
fn content(
    columns: Vec<EnterDataColumnParam>,
    rows: Vec<Vec<Option<String>>>,
) -> Result<EnterData, OpError> {
    let invalid = |e: pbi_core::enter_data::EnterDataError| OpError::invalid_params(e.to_string());
    let mut data = EnterData {
        columns: columns
            .iter()
            .map(|c| EnterDataColumn {
                name: c.name.trim().to_owned(),
                data_type: EnterDataType::Text,
            })
            .collect(),
        rows,
    };
    data.validate().map_err(invalid)?;
    for (c, (column, param)) in data.columns.iter_mut().zip(&columns).enumerate() {
        column.data_type = match param.data_type {
            Some(t) => t.into(),
            None => EnterDataType::infer(
                data.rows
                    .iter()
                    .map(|r| r.get(c).and_then(Option::as_deref)),
            ),
        };
    }
    for row in &mut data.rows {
        for (cell, column) in row.iter_mut().zip(&data.columns) {
            if column.data_type != EnterDataType::Text
                && cell.as_deref().is_some_and(|v| v.trim().is_empty())
            {
                *cell = None;
            }
        }
    }
    data.check_values().map_err(invalid)?;
    Ok(data)
}

/// The query of an import table loaded by exactly one M partition.
fn single_query(table: &Table) -> Option<&str> {
    match table.partitions.as_slice() {
        [p] if p.mode == PartitionMode::Import && table.calculation_group.is_none() => {
            match &p.source {
                PartitionSource::M { expression } => Some(expression),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The content of `table` when it is an Enter-data table.
fn table_content(table: &Table) -> Option<EnterData> {
    single_query(table).and_then(EnterData::parse)
}

/// The model column a query column loads.
fn model_column<'t>(table: &'t Table, source: &str) -> Option<&'t Column> {
    table.columns.iter().find(|c| match &c.kind {
        ColumnKind::Data { source_column } => {
            let source_column = if source_column.trim().is_empty() {
                c.name.as_str()
            } else {
                source_column.as_str()
            };
            source_column == source
        }
        _ => false,
    })
}

fn columns_out(table: &Table, data: &EnterData) -> Vec<EnterDataColumnOut> {
    data.columns
        .iter()
        .map(|c| {
            let column = model_column(table, &c.name);
            EnterDataColumnOut {
                column_id: column.map(|m| m.id.get()),
                name: c.name.clone(),
                model_name: column.filter(|m| m.name != c.name).map(|m| m.name.clone()),
                data_type: c.data_type.into(),
            }
        })
        .collect()
}

/// Table `id` of the session's document.
fn find_table(session: &Session, id: ObjectId) -> Result<Table, OpError> {
    let document = session.document();
    match document.locate(id) {
        Some(ObjectPath::Table { table }) => document
            .model
            .as_ref()
            .and_then(|m| m.tables.get(table))
            .cloned()
            .ok_or_else(|| OpError::not_found(format!("no table with id {}", id.get()))),
        _ => Err(OpError::not_found(format!("no table with id {}", id.get()))),
    }
}

fn not_enter_data(table: &Table) -> OpError {
    OpError::invalid_params(format!(
        "'{}' is not an Enter data table: its query is not the static table Power BI Desktop's Create Table dialog writes",
        table.name
    ))
}

/// Result of `model.enterData` and `model.enterData.update`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EnterDataOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    /// The table (its query evaluated) and the calculated tables and
    /// columns the edit recomputed, in order (absent when none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recalculated: Vec<RecalculatedOut>,
    pub table_id: u64,
    pub name: String,
    /// The query's columns with their types and model columns.
    pub columns: Vec<EnterDataColumnOut>,
    /// The number of rows.
    pub rows: usize,
    /// `model.enterData.update`: model columns added (absent when none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added_columns: Vec<String>,
    /// `model.enterData.update`: model columns removed with their query
    /// column (absent when none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_columns: Vec<String>,
    /// `model.enterData.update`: what refers to a removed column and is now
    /// broken (DAX, report fields; absent when none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dependents: Vec<DependentOut>,
}

impl EnterDataOut {
    fn new(edit: DocumentEditOut, table: &Table, data: &EnterData) -> Self {
        EnterDataOut {
            changed: edit.changed,
            revision: edit.revision,
            dirty: edit.dirty,
            changed_object_ids: edit.changed_object_ids,
            recalculated: edit.recalculated,
            table_id: table.id.get(),
            name: table.name.clone(),
            columns: columns_out(table, data),
            rows: data.rows.len(),
            added_columns: Vec::new(),
            removed_columns: Vec::new(),
            dependents: Vec::new(),
        }
    }
}

/// `model.enterData`.
#[derive(Debug)]
pub struct ModelEnterData;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EnterDataParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The table name: not used by another table or M query (shared
    /// expressions and query tables share one namespace).
    pub name: String,
    /// The columns, in order (at least one).
    pub columns: Vec<EnterDataColumnParam>,
    /// The rows: one value per column, as text (`null`: blank).
    #[serde(default)]
    pub rows: Vec<Vec<Option<String>>>,
    #[serde(default)]
    pub description: Option<String>,
}

/// The command that creates Enter-data table `name` with `data`
/// ([`EnterData::table`]).
fn create_command(
    session: &Session,
    name: &str,
    description: Option<String>,
    data: &EnterData,
) -> Result<CreateTable, OpError> {
    let mut table = data
        .table(name, session.new_partition_name(name), || {
            session.new_lineage_tag()
        })
        .map_err(|e| OpError::invalid_params(e.to_string()))?;
    table.description = description.filter(|d| !d.trim().is_empty());
    Ok(CreateTable { table, index: None })
}

impl Command for ModelEnterData {
    type Params = EnterDataParams;
    type Output = EnterDataOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.enterData",
            title: "Enter data",
            summary: "Creates a static import table from typed-in rows as one undoable edit, with the M query of Power BI Desktop's Create Table dialog (compressed rows, Changed Type), and loads it.",
            category: Category::Edit,
            mutates_document: true,
            since: SINCE_0_6_0,
            examples: &[(
                "A small lookup table",
                r#"{"docId": "d1", "name": "Targets", "columns": [{"name": "Region"}, {"name": "Target", "dataType": "wholeNumber"}], "rows": [["North", "1200"], ["South", null]]}"#,
            )],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        let session = entry.session();
        let name = params.name.trim();
        if name.is_empty() {
            return Err(OpError::invalid_params("the table needs a name"));
        }
        let data = content(params.columns, params.rows)?;
        let command = create_command(session, name, params.description, &data)?;
        let result = session.execute_document_command(command).await?;
        let id = result
            .events
            .iter()
            .find_map(|e| match e {
                ChangeEvent::ObjectAdded { id } => Some(*id),
                _ => None,
            })
            .ok_or_else(|| OpError::internal("the new table has no id"))?;
        let table = find_table(session, id)?;
        let edit = DocumentEditOut::committed(ctx, &entry, &result);
        Ok(EnterDataOut::new(edit, &table, &data))
    }
}

/// `table` with new content `data` (its query `expression`), as Desktop
/// maps a query's columns to the model: a model column whose source column
/// is still in the query (case-insensitively) keeps its ID, name, lineage
/// tag and properties and takes the new type (with that type's format,
/// annotations and, when summarized automatically, summarization); new
/// query columns are added at the end; data columns whose source column is
/// gone are removed. Calculated columns stay.
fn redefine(
    table: &Table,
    old: &EnterData,
    data: &EnterData,
    expression: String,
    mut lineage_tag: impl FnMut() -> Option<String>,
) -> Table {
    let mut out = table.clone();
    if let Some(p) = out.partitions.first_mut() {
        p.source = PartitionSource::M { expression };
    }
    let source_of = |c: &Column| match &c.kind {
        ColumnKind::Data { source_column } if source_column.trim().is_empty() => {
            Some(c.name.clone())
        }
        ColumnKind::Data { source_column } => Some(source_column.clone()),
        _ => None,
    };
    let mut kept = vec![false; data.columns.len()];
    let mut columns = Vec::with_capacity(out.columns.len());
    for column in &out.columns {
        let Some(source) = source_of(column) else {
            columns.push(column.clone());
            continue;
        };
        let found = data
            .columns
            .iter()
            .enumerate()
            .find(|(i, c)| !kept.get(*i).copied().unwrap_or(true) && c.name == source)
            .or_else(|| {
                data.columns.iter().enumerate().find(|(i, c)| {
                    !kept.get(*i).copied().unwrap_or(true) && names_eq(&c.name, &source)
                })
            });
        let Some((i, new)) = found else {
            continue;
        };
        if let Some(k) = kept.get_mut(i) {
            *k = true;
        }
        let mut column = column.clone();
        column.kind = ColumnKind::Data {
            source_column: new.name.clone(),
        };
        let before = old
            .columns
            .iter()
            .find(|c| c.name == source)
            .map(|c| c.data_type);
        if before != Some(new.data_type) {
            retype(&mut column, new.data_type);
        }
        columns.push(column);
    }
    for (new, _) in data.columns.iter().zip(&kept).filter(|(_, k)| !**k) {
        let mut column = new.data_type.column(&new.name);
        column.lineage_tag = lineage_tag();
        columns.push(column);
    }
    out.columns = columns;
    out
}

/// Gives `column` type `t` with its format and annotations, as Desktop does
/// when a query column's type changes.
fn retype(column: &mut Column, t: EnterDataType) {
    let numeric_before = column.data_type.is_numeric();
    column.data_type = t.data_type();
    column.format_string = t.format_string().map(str::to_owned);
    column
        .annotations
        .retain(|a| a.name != "PBI_FormatHint" && a.name != "UnderlyingDateTimeDataType");
    column.annotations.extend(
        t.annotations()
            .into_iter()
            .filter(|a| a.name != "SummarizationSetBy"),
    );
    let automatic = pbi_model::props::find_annotation(&column.annotations, "SummarizationSetBy")
        .is_some_and(|v| v.eq_ignore_ascii_case("Automatic"));
    if automatic && numeric_before != column.data_type.is_numeric() {
        column.summarize_by = Some(if column.data_type.is_numeric() {
            SummarizeBy::Sum
        } else {
            SummarizeBy::None
        });
    }
}

/// `model.enterData.update`.
#[derive(Debug)]
pub struct ModelEnterDataUpdate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateEnterDataParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The table's id (instead of `table`).
    #[serde(default)]
    pub table_id: Option<u64>,
    /// The table's name.
    #[serde(default)]
    pub table: Option<String>,
    /// The columns, in order (at least one). A column named like one of the
    /// query's (case-insensitively) keeps its model column; others are
    /// added, and model columns of query columns left out are removed
    /// (refused while a relationship, hierarchy or sort order uses one).
    pub columns: Vec<EnterDataColumnParam>,
    /// The rows: one value per column, as text (`null`: blank).
    #[serde(default)]
    pub rows: Vec<Vec<Option<String>>>,
}

impl Command for ModelEnterDataUpdate {
    type Params = UpdateEnterDataParams;
    type Output = EnterDataOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.enterData.update",
            title: "Edit an Enter data table",
            summary: "Replaces the columns and rows of a table created with Enter data as one undoable edit; kept columns keep their identity, lineage tags, measures and relationships, and the table is loaded again.",
            category: Category::Edit,
            mutates_document: true,
            since: SINCE_0_6_0,
            examples: &[(
                "Add a row",
                r#"{"docId": "d1", "table": "Targets", "columns": [{"name": "Region"}, {"name": "Target", "dataType": "wholeNumber"}], "rows": [["North", "1200"], ["South", null], ["West", "800"]]}"#,
            )],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        let session = entry.session();
        let id = table_target(session, params.table_id, params.table.as_deref())?;
        let table = find_table(session, id)?;
        let old = table_content(&table).ok_or_else(|| not_enter_data(&table))?;
        let data = content(params.columns, params.rows)?;
        let expression = data
            .to_m()
            .map_err(|e| OpError::invalid_params(e.to_string()))?;
        let next = redefine(&table, &old, &data, expression, || {
            session.new_lineage_tag()
        });
        let removed: Vec<&Column> = table
            .columns
            .iter()
            .filter(|c| !next.columns.iter().any(|n| n.id == c.id))
            .collect();
        let mut dependents = Vec::new();
        for column in &removed {
            let found = session.delete_dependents(column.id)?;
            dependents.extend(found.dependents.into_iter().map(|d| DependentOut {
                location: d.location,
                property: d.property,
            }));
        }
        let removed_columns: Vec<String> = removed.iter().map(|c| c.name.clone()).collect();
        let added_columns = next
            .columns
            .iter()
            .filter(|c| !c.id.is_assigned())
            .map(|c| c.name.clone())
            .collect();
        let result = session
            .execute_document_command(SetTableDefinition { table: next })
            .await?;
        let table = find_table(session, id)?;
        let edit = DocumentEditOut::committed(ctx, &entry, &result);
        Ok(EnterDataOut {
            added_columns,
            removed_columns,
            dependents,
            ..EnterDataOut::new(edit, &table, &data)
        })
    }
}

/// `model.enterData.get`.
#[derive(Debug)]
pub struct ModelEnterDataGet;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetEnterDataParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The table's id (instead of `table`).
    #[serde(default)]
    pub table_id: Option<u64>,
    /// The table's name.
    #[serde(default)]
    pub table: Option<String>,
}

/// Result of `model.enterData.get`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EnterDataGetOut {
    pub table_id: u64,
    pub name: String,
    /// `false` when the table was not created with Enter data (`columns`
    /// and `rows` are then empty).
    pub enter_data: bool,
    pub columns: Vec<EnterDataColumnOut>,
    /// The rows as stored: one value per column, as text (`null`: blank).
    pub rows: Vec<Vec<Option<String>>>,
}

impl Command for ModelEnterDataGet {
    type Params = GetEnterDataParams;
    type Output = EnterDataGetOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.enterData.get",
            title: "Read an Enter data table",
            summary: "Returns the columns, types and rows stored in the query of a table created with Enter data (to edit them again), or says that the table is not one.",
            category: Category::Inspect,
            since: SINCE_0_6_0,
            examples: &[("Read a table", r#"{"docId": "d1", "table": "Targets"}"#)],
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
        let id = table_target(session, params.table_id, params.table.as_deref())?;
        let table = find_table(session, id)?;
        let (enter_data, columns, rows) = match table_content(&table) {
            Some(data) => (true, columns_out(&table, &data), data.rows),
            None => (false, Vec::new(), Vec::new()),
        };
        Ok(EnterDataGetOut {
            table_id: id.get(),
            name: table.name.clone(),
            enter_data,
            columns,
            rows,
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;
    use pbi_model::Partition;

    fn column(name: &str, data_type: EnterDataType) -> EnterDataColumn {
        EnterDataColumn {
            name: name.to_owned(),
            data_type,
        }
    }

    #[test]
    fn redefine_keeps_columns_by_source_and_retypes_them() {
        let old = EnterData {
            columns: vec![
                column("A", EnterDataType::Text),
                column("B", EnterDataType::WholeNumber),
                column("C", EnterDataType::Text),
            ],
            rows: Vec::new(),
        };
        let mut table = Table::new("T");
        for (i, c) in old.columns.iter().enumerate() {
            let mut model = c.data_type.column(&c.name);
            model.id = ObjectId(10 + i as u64);
            model.lineage_tag = Some(format!("tag{i}"));
            table.columns.push(model);
        }
        table.columns[1].name = "Renamed B".into();
        let mut calculated = Column::calculated("D", pbi_model::DataType::String, "\"d\"");
        calculated.id = ObjectId(20);
        table.columns.push(calculated);
        table.partitions.push(Partition {
            source: PartitionSource::M {
                expression: "old".into(),
            },
            ..Partition::default()
        });
        let new = EnterData {
            columns: vec![
                column("a", EnterDataType::Text),
                column("B", EnterDataType::DecimalNumber),
                column("E", EnterDataType::Date),
            ],
            rows: Vec::new(),
        };
        let out = redefine(&table, &old, &new, "new".into(), || Some("fresh".into()));
        let names: Vec<(u64, &str, Option<&str>)> = out
            .columns
            .iter()
            .map(|c| (c.id.get(), c.name.as_str(), c.source_column()))
            .collect();
        assert_eq!(
            names,
            [
                (10, "A", Some("a")),
                (11, "Renamed B", Some("B")),
                (20, "D", None),
                (0, "E", Some("E")),
            ]
        );
        let b = &out.columns[1];
        assert_eq!(b.data_type, pbi_model::DataType::Double);
        assert_eq!(b.format_string, None);
        assert_eq!(b.lineage_tag.as_deref(), Some("tag1"));
        assert!(b.annotations.iter().any(|a| a.name == "PBI_FormatHint"));
        assert_eq!(out.columns[3].lineage_tag.as_deref(), Some("fresh"));
        assert_eq!(out.columns[3].format_string.as_deref(), Some("Long Date"));
        assert!(matches!(
            &out.partitions[0].source,
            PartitionSource::M { expression } if expression == "new"
        ));
    }

    #[test]
    fn content_infers_types_and_blanks_empty_typed_cells() {
        let columns = vec![
            EnterDataColumnParam {
                name: " Name ".into(),
                data_type: None,
            },
            EnterDataColumnParam {
                name: "Qty".into(),
                data_type: None,
            },
        ];
        let rows = vec![
            vec![Some("a".into()), Some("1".into())],
            vec![Some(String::new()), Some(" ".into())],
        ];
        let data = content(columns, rows).unwrap();
        assert_eq!(data.columns[0], column("Name", EnterDataType::Text));
        assert_eq!(data.columns[1], column("Qty", EnterDataType::WholeNumber));
        assert_eq!(data.rows[1], [Some(String::new()), None]);
        let bad = content(
            vec![EnterDataColumnParam {
                name: "N".into(),
                data_type: Some(EnterDataTypeParam::WholeNumber),
            }],
            vec![vec![Some("x".into())]],
        )
        .unwrap_err();
        assert!(bad.to_string().contains("row 1, column 'N'"), "{bad}");
    }
}
