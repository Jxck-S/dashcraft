//! Single-property edits.

use std::mem;

use super::{
    Applied, ChangeEvent, Command, CommandError, CommandGroup, expect_kind, model, model_mut,
};
use crate::document::{Document, ObjectKind, ObjectPath};
use crate::ids::ObjectId;
use crate::names::{dax_column_ref, names_eq};
use crate::props::{Annotation, PropValue, PropertyBag};
use crate::query::Condition;
#[cfg(doc)]
use crate::report::Page;
use crate::report::Position;
use crate::semantic::{
    Column, ColumnKind, DataType, Kpi, Measure, Model, SummarizeBy, Table, TableKind,
};

pub(super) fn changed(id: ObjectId, differs: bool) -> Vec<ChangeEvent> {
    if differs {
        vec![ChangeEvent::ObjectChanged { id }]
    } else {
        Vec::new()
    }
}

/// Replaces a measure's DAX expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetMeasureExpression {
    pub measure: ObjectId,
    pub expression: String,
}

impl Command for SetMeasureExpression {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let ObjectPath::Measure { table, measure } =
            expect_kind(doc, self.measure, ObjectKind::Measure)?
        else {
            return Err(CommandError::NotFound(self.measure));
        };
        let slot = model_mut(doc)?
            .tables
            .get_mut(table)
            .and_then(|t| t.measures.get_mut(measure))
            .ok_or(CommandError::NotFound(self.measure))?;
        let old = mem::replace(&mut slot.expression, self.expression.clone());
        let events = changed(self.measure, old != self.expression);
        Ok(Applied::new(
            SetMeasureExpression {
                measure: self.measure,
                expression: old,
            },
            events,
        ))
    }

    fn label(&self) -> String {
        "Edit measure expression".to_owned()
    }
}

/// Patches a measure's properties in one step. `None` leaves a property
/// unchanged; `Some(None)` clears an optional one.
///
/// A measure has a static format string or a dynamic one, not both: setting
/// `format_string_definition` clears the static format string (unless the
/// same edit sets it, which is refused), and a static format string can only
/// be set on a measure with a dynamic one by the edit that removes it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SetMeasureProperties {
    pub measure: ObjectId,
    pub expression: Option<String>,
    pub format_string: Option<Option<String>>,
    pub display_folder: Option<Option<String>>,
    pub description: Option<Option<String>>,
    pub is_hidden: Option<bool>,
    /// DAX of the dynamic format string (`formatStringDefinition`).
    pub format_string_definition: Option<Option<String>>,
    /// The KPI; an existing one is updated in place, keeping the members
    /// [`Kpi`] does not cover.
    pub kpi: Option<Option<Kpi>>,
    /// Replaces all the measure's annotations (e.g. `PBI_FormatHint`).
    pub annotations: Option<Vec<Annotation>>,
}

pub(super) fn swap<T: PartialEq + Clone>(
    slot: &mut T,
    new: &Option<T>,
    differs: &mut bool,
) -> Option<T> {
    let new = new.as_ref()?;
    *differs |= slot != new;
    Some(mem::replace(slot, new.clone()))
}

const FORMAT_STRING_DEFINITION: &str = "formatStringDefinition";
const KPI: &str = "kpi";

/// An untyped property to put back: its key and its index and value, or
/// `None` for absent.
type ExtraEntry = (String, Option<(usize, PropValue)>);

/// Puts `value` at `key` of `bag` (at its index) or removes the key, and
/// returns the previous entry.
fn put_extra(
    bag: &mut PropertyBag,
    key: &str,
    value: Option<(usize, PropValue)>,
) -> Option<(usize, PropValue)> {
    let old = bag.shift_remove_full(key).map(|(i, _, v)| (i, v));
    if let Some((index, v)) = value {
        bag.shift_insert(index.min(bag.len()), key.to_owned(), v);
    }
    old
}

/// The new value of a dynamic format string: an existing object or TMSL
/// `{"expression": …}` keeps its other members.
fn format_string_definition_value(existing: Option<&PropValue>, expression: &str) -> PropValue {
    match existing {
        Some(PropValue::Object(o)) if o.expression.is_some() => {
            let mut o = o.clone();
            o.expression = Some(expression.to_owned());
            PropValue::Object(o)
        }
        Some(PropValue::Json(serde_json::Value::Object(map))) if map.len() > 1 => {
            let mut map = map.clone();
            let text = if expression.contains('\n') {
                serde_json::Value::Array(
                    expression
                        .split('\n')
                        .map(|l| serde_json::Value::String(l.to_owned()))
                        .collect(),
                )
            } else {
                serde_json::Value::String(expression.to_owned())
            };
            map.insert("expression".into(), text);
            PropValue::Json(serde_json::Value::Object(map))
        }
        _ => PropValue::Expression(expression.to_owned()),
    }
}

impl SetMeasureProperties {
    /// The untyped properties this edit puts, after its checks.
    fn extra_entries(&self, slot: &Measure) -> Result<Vec<ExtraEntry>, CommandError> {
        let dynamic = slot.format_string_definition().is_some();
        match (&self.format_string, &self.format_string_definition) {
            (Some(Some(_)), Some(Some(_))) => {
                return Err(CommandError::Rejected(format!(
                    "measure '{}' cannot have both a static and a dynamic format string",
                    slot.name
                )));
            }
            (Some(Some(_)), None) if dynamic => {
                return Err(CommandError::Rejected(format!(
                    "measure '{}' has a dynamic format string; a static format string cannot be set too",
                    slot.name
                )));
            }
            _ => {}
        }
        let mut entries = Vec::new();
        let index = |key: &str| slot.extra.get_index_of(key).unwrap_or(slot.extra.len());
        if let Some(definition) = &self.format_string_definition {
            let value = match definition {
                Some(e) if e.trim().is_empty() => {
                    return Err(CommandError::Rejected(
                        "a dynamic format string needs a DAX expression".to_owned(),
                    ));
                }
                Some(e) => Some((
                    index(FORMAT_STRING_DEFINITION),
                    format_string_definition_value(slot.extra.get(FORMAT_STRING_DEFINITION), e),
                )),
                None => None,
            };
            entries.push((FORMAT_STRING_DEFINITION.to_owned(), value));
        }
        if let Some(kpi) = &self.kpi {
            let value = match kpi {
                Some(k)
                    if k.target_expression.is_none()
                        && k.status_expression.is_none()
                        && k.trend_expression.is_none() =>
                {
                    return Err(CommandError::Rejected(format!(
                        "the KPI of measure '{}' needs a target, status or trend expression",
                        slot.name
                    )));
                }
                Some(k) => Some((index(KPI), k.to_prop(slot.extra.get(KPI)))),
                None => None,
            };
            entries.push((KPI.to_owned(), value));
        }
        Ok(entries)
    }
}

impl Command for SetMeasureProperties {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let ObjectPath::Measure { table, measure } =
            expect_kind(doc, self.measure, ObjectKind::Measure)?
        else {
            return Err(CommandError::NotFound(self.measure));
        };
        let slot = model_mut(doc)?
            .tables
            .get_mut(table)
            .and_then(|t| t.measures.get_mut(measure))
            .ok_or(CommandError::NotFound(self.measure))?;
        let extra = self.extra_entries(slot)?;
        let mut props = self.clone();
        if matches!(self.format_string_definition, Some(Some(_))) && self.format_string.is_none() {
            props.format_string = Some(None);
        }
        Ok(RestoreMeasureProperties { props, extra }.patch(slot))
    }

    fn label(&self) -> String {
        "Edit measure".to_owned()
    }
}

/// Puts back a measure's properties without checks: the inverse of
/// [`SetMeasureProperties`] (and of itself).
#[derive(Debug, Clone, PartialEq)]
struct RestoreMeasureProperties {
    /// The typed properties (`format_string_definition` and `kpi` unused).
    props: SetMeasureProperties,
    extra: Vec<ExtraEntry>,
}

impl RestoreMeasureProperties {
    fn patch(&self, slot: &mut Measure) -> Applied {
        let p = &self.props;
        let mut differs = false;
        let inverse = SetMeasureProperties {
            measure: p.measure,
            expression: swap(&mut slot.expression, &p.expression, &mut differs),
            format_string: swap(&mut slot.format_string, &p.format_string, &mut differs),
            display_folder: swap(&mut slot.display_folder, &p.display_folder, &mut differs),
            description: swap(&mut slot.description, &p.description, &mut differs),
            is_hidden: swap(&mut slot.is_hidden, &p.is_hidden, &mut differs),
            annotations: swap(&mut slot.annotations, &p.annotations, &mut differs),
            ..SetMeasureProperties::default()
        };
        let extra = self
            .extra
            .iter()
            .map(|(key, value)| {
                let old = put_extra(&mut slot.extra, key, value.clone());
                differs |= old.as_ref().map(|(_, v)| v) != value.as_ref().map(|(_, v)| v);
                (key.clone(), old)
            })
            .collect();
        Applied::new(
            RestoreMeasureProperties {
                props: inverse,
                extra,
            },
            changed(p.measure, differs),
        )
    }
}

impl Command for RestoreMeasureProperties {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let ObjectPath::Measure { table, measure } =
            expect_kind(doc, self.props.measure, ObjectKind::Measure)?
        else {
            return Err(CommandError::NotFound(self.props.measure));
        };
        let slot = model_mut(doc)?
            .tables
            .get_mut(table)
            .and_then(|t| t.measures.get_mut(measure))
            .ok_or(CommandError::NotFound(self.props.measure))?;
        Ok(self.patch(slot))
    }

    fn label(&self) -> String {
        "Edit measure".to_owned()
    }
}

/// Patches a column's properties in one step. `None` leaves a property
/// unchanged; `Some(None)` clears an optional one. `expression` applies to
/// calculated columns only (a data column's values come from its query);
/// `data_type` to data and calculated columns (a calculated table's column
/// gets its type from the table's expression). Converting a data column's
/// loaded values is the session's job.
///
/// Checks (Desktop's model rules; the data checks, such as a sort-by column
/// having one value per value of the column, are left to the caller):
/// `sort_by_column` names another column of the same table and does not
/// close a circular sort-by chain (LINT019), and `is_key` is set on at most
/// one column of a table. The stored sort-by name is the column's own
/// spelling. A type change that makes a date column something else (text, a
/// number, …) also removes its auto date/time local date tables
/// ([`Model::local_date_tables_lost`]), their relationships and its
/// variations to them, in the same step. Undo and redo restore the previous
/// state without checks.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SetColumnProperties {
    pub column: ObjectId,
    pub expression: Option<String>,
    pub data_type: Option<DataType>,
    pub summarize_by: Option<Option<SummarizeBy>>,
    pub format_string: Option<Option<String>>,
    pub display_folder: Option<Option<String>>,
    pub description: Option<Option<String>>,
    pub is_hidden: Option<bool>,
    /// The name of a column of the same table.
    pub sort_by_column: Option<Option<String>>,
    /// TOM `DataCategory` (`City`, `WebUrl`, …).
    pub data_category: Option<Option<String>>,
    pub is_key: Option<bool>,
    /// Replaces all the column's annotations (e.g. `SummarizationSetBy`).
    pub annotations: Option<Vec<Annotation>>,
}

/// The column the sort-by column of `column` in `table` resolves to, by the
/// checks of [`SetColumnProperties`].
fn check_sort_by<'a>(
    table: &'a Table,
    column: &str,
    sort_by: &str,
) -> Result<&'a str, CommandError> {
    let Some(target) = table.column(sort_by) else {
        return Err(CommandError::Rejected(format!(
            "cannot sort {} by {}: the table has no such column, and a column sorts by a column of its own table",
            dax_column_ref(&table.name, column),
            dax_column_ref(&table.name, sort_by),
        )));
    };
    if names_eq(&target.name, column) {
        return Err(CommandError::Rejected(format!(
            "column {} cannot sort by itself",
            dax_column_ref(&table.name, column)
        )));
    }
    if let Some(cycle) = table.sort_by_cycle(column, &target.name) {
        return Err(CommandError::Rejected(format!(
            "cannot sort {} by {}: it would make a circular sort-by chain {}",
            dax_column_ref(&table.name, column),
            dax_column_ref(&table.name, &target.name),
            cycle
                .iter()
                .map(|c| dax_column_ref(&table.name, c))
                .collect::<Vec<_>>()
                .join(" → ")
        )));
    }
    Ok(&target.name)
}

impl SetColumnProperties {
    fn patch(&self, doc: &mut Document, check: bool) -> Result<Applied, CommandError> {
        let ObjectPath::Column { table, column } =
            expect_kind(doc, self.column, ObjectKind::Column)?
        else {
            return Err(CommandError::NotFound(self.column));
        };
        let mut sort_by_column = self.sort_by_column.clone();
        if check {
            let t = model(doc)?
                .tables
                .get(table)
                .ok_or(CommandError::NotFound(self.column))?;
            let c = t
                .columns
                .get(column)
                .ok_or(CommandError::NotFound(self.column))?;
            if let Some(Some(sort_by)) = &self.sort_by_column {
                let resolved = check_sort_by(t, &c.name, sort_by)?;
                sort_by_column = Some(Some(resolved.to_owned()));
            }
            if self.is_key == Some(true)
                && let Some(other) = t.columns.iter().find(|o| o.is_key && o.id != self.column)
            {
                return Err(CommandError::Rejected(format!(
                    "table '{}' already has a key column ({}); a table has at most one key column",
                    t.name,
                    dax_column_ref(&t.name, &other.name)
                )));
            }
        }
        let slot = model_mut(doc)?
            .tables
            .get_mut(table)
            .and_then(|t| t.columns.get_mut(column))
            .ok_or(CommandError::NotFound(self.column))?;
        if check && self.expression.is_some() && !slot.is_calculated() {
            return Err(CommandError::Rejected(format!(
                "column [{}] is not a calculated column: its values come from its query",
                slot.name
            )));
        }
        if check && self.data_type.is_some() {
            match slot.kind {
                ColumnKind::Data { .. } | ColumnKind::Calculated { .. } => {}
                ColumnKind::CalculatedTableColumn { .. } => {
                    return Err(CommandError::Rejected(format!(
                        "column [{}] is a column of a calculated table: its data type follows the table's expression",
                        slot.name
                    )));
                }
                ColumnKind::RowNumber => {
                    return Err(CommandError::Rejected(format!(
                        "column [{}] is the internal row-number column: its data type cannot change",
                        slot.name
                    )));
                }
            }
        }
        let mut differs = false;
        let expression = match (&mut slot.kind, &self.expression) {
            (ColumnKind::Calculated { expression }, Some(new)) => {
                differs |= expression != new;
                Some(mem::replace(expression, new.clone()))
            }
            _ => None,
        };
        let inverse = SetColumnProperties {
            column: self.column,
            expression,
            data_type: swap(&mut slot.data_type, &self.data_type, &mut differs),
            summarize_by: swap(&mut slot.summarize_by, &self.summarize_by, &mut differs),
            format_string: swap(&mut slot.format_string, &self.format_string, &mut differs),
            display_folder: swap(&mut slot.display_folder, &self.display_folder, &mut differs),
            description: swap(&mut slot.description, &self.description, &mut differs),
            is_hidden: swap(&mut slot.is_hidden, &self.is_hidden, &mut differs),
            sort_by_column: swap(&mut slot.sort_by_column, &sort_by_column, &mut differs),
            data_category: swap(&mut slot.data_category, &self.data_category, &mut differs),
            is_key: swap(&mut slot.is_key, &self.is_key, &mut differs),
            annotations: swap(&mut slot.annotations, &self.annotations, &mut differs),
        };
        Ok(Applied::new(
            RestoreColumnProperties(inverse),
            changed(self.column, differs),
        ))
    }
}

impl Command for SetColumnProperties {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let before = column_of(doc, self.column).map(|(_, c)| c.clone());
        let applied = self.patch(doc, true)?;
        let lost = match (&before, doc.model.as_ref(), column_of(doc, self.column)) {
            (Some(before), Some(model), Some((table, after))) => {
                model.local_date_tables_lost(table, before, after)
            }
            _ => Vec::new(),
        };
        if lost.is_empty() {
            return Ok(applied);
        }
        match super::structure::remove_lost_local_date_tables(doc, self.column, lost) {
            Ok(cleanup) => {
                let mut events = applied.events;
                for event in cleanup.events {
                    if !events.contains(&event) {
                        events.push(event);
                    }
                }
                Ok(Applied {
                    inverse: Box::new(CommandGroup {
                        label: self.label(),
                        commands: vec![cleanup.inverse, applied.inverse],
                    }),
                    events,
                })
            }
            Err(err) => {
                // The inverse of the patch just applied cannot fail on the
                // patched document.
                let _ = applied.inverse.apply(doc);
                Err(err)
            }
        }
    }

    fn label(&self) -> String {
        "Edit column".to_owned()
    }
}

/// The table and column with ID `id`.
fn column_of(doc: &Document, id: ObjectId) -> Option<(&Table, &Column)> {
    let ObjectPath::Column { table, column } = doc.locate(id)? else {
        return None;
    };
    let t = doc.model.as_ref()?.tables.get(table)?;
    Some((t, t.columns.get(column)?))
}

/// Inverse of [`SetColumnProperties`]: puts back properties that were
/// accepted before, without the checks (a model may come with two key
/// columns in a table; undo restores that as it was).
#[derive(Debug, Clone, PartialEq)]
struct RestoreColumnProperties(SetColumnProperties);

impl Command for RestoreColumnProperties {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        self.0.patch(doc, false)
    }

    fn label(&self) -> String {
        "Edit column".to_owned()
    }
}

/// Desktop's "Mark as date table" (`date_column: Some`) and its unmarking
/// (`None`), in one step.
///
/// Marking sets the table's data category to `Time` and makes the date
/// column the table's only key column (`isKey`), as Desktop saves it; marking
/// a marked table with another column moves the key. Unmarking clears the
/// category and the key of the table's date/time columns; it changes nothing
/// on a table that is not marked. Checks: the date column is a date/time
/// column of the table, and the table is not a calculation group. Desktop's
/// checks of the loaded data (no blanks, unique and contiguous dates, one
/// time of day) are left to the caller. Undo restores the previous category
/// and key flags exactly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkAsDateTable {
    pub table: ObjectId,
    pub date_column: Option<ObjectId>,
}

impl Command for MarkAsDateTable {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let ObjectPath::Table { table: index } = expect_kind(doc, self.table, ObjectKind::Table)?
        else {
            return Err(CommandError::NotFound(self.table));
        };
        let t = model(doc)?
            .tables
            .get(index)
            .ok_or(CommandError::NotFound(self.table))?;
        let target = match self.date_column {
            Some(column) => {
                expect_kind(doc, column, ObjectKind::Column)?;
                let Some(c) = t.columns.iter().find(|c| c.id == column) else {
                    return Err(CommandError::Rejected(format!(
                        "the date column of table '{}' must be one of its columns",
                        t.name
                    )));
                };
                if t.kind() == TableKind::CalculationGroup {
                    return Err(CommandError::Rejected(format!(
                        "'{}' is a calculation group; a calculation group cannot be a date table",
                        t.name
                    )));
                }
                if c.data_type != DataType::DateTime {
                    return Err(CommandError::Rejected(format!(
                        "{} is a {} column; the column of a date table must be of type date or date/time",
                        dax_column_ref(&t.name, &c.name),
                        c.data_type.as_str()
                    )));
                }
                Some(column)
            }
            None => None,
        };
        let marked = t.is_date_table();
        let category = match target {
            Some(_) if marked => t.data_category.clone(),
            Some(_) => Some(Table::DATE_CATEGORY.to_owned()),
            None if marked => None,
            None => t.data_category.clone(),
        };
        let keys: Vec<(ObjectId, bool)> = t
            .columns
            .iter()
            .filter_map(|c| {
                let key = match target {
                    Some(id) => c.id == id,
                    None if marked => c.is_key && c.data_type != DataType::DateTime,
                    None => c.is_key,
                };
                (key != c.is_key).then_some((c.id, key))
            })
            .collect();
        let (inverse, events) = RestoreDateTable {
            table: self.table,
            data_category: category,
            keys,
        }
        .swap(doc)?;
        Ok(Applied::new(inverse, events))
    }

    fn label(&self) -> String {
        if self.date_column.is_some() {
            "Mark as date table".to_owned()
        } else {
            "Unmark as date table".to_owned()
        }
    }
}

/// Inverse of [`MarkAsDateTable`]: puts back a table's data category and its
/// columns' key flags, without checks.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RestoreDateTable {
    table: ObjectId,
    data_category: Option<String>,
    keys: Vec<(ObjectId, bool)>,
}

impl RestoreDateTable {
    /// Writes the stored state and returns the state it replaced plus the
    /// change events.
    fn swap(
        &self,
        doc: &mut Document,
    ) -> Result<(RestoreDateTable, Vec<ChangeEvent>), CommandError> {
        let ObjectPath::Table { table: index } = expect_kind(doc, self.table, ObjectKind::Table)?
        else {
            return Err(CommandError::NotFound(self.table));
        };
        let t = model(doc)?
            .tables
            .get(index)
            .ok_or(CommandError::NotFound(self.table))?;
        if let Some((missing, _)) = self
            .keys
            .iter()
            .find(|(id, _)| !t.columns.iter().any(|c| c.id == *id))
        {
            return Err(CommandError::NotFound(*missing));
        }
        let t = model_mut(doc)?
            .tables
            .get_mut(index)
            .ok_or(CommandError::NotFound(self.table))?;
        let mut events = Vec::new();
        let old_category = mem::replace(&mut t.data_category, self.data_category.clone());
        if old_category != t.data_category {
            events.push(ChangeEvent::ObjectChanged { id: self.table });
        }
        let mut old_keys = Vec::with_capacity(self.keys.len());
        for (id, key) in &self.keys {
            if let Some(c) = t.columns.iter_mut().find(|c| c.id == *id) {
                old_keys.push((*id, c.is_key));
                if c.is_key != *key {
                    c.is_key = *key;
                    events.push(ChangeEvent::ObjectChanged { id: *id });
                }
            }
        }
        Ok((
            RestoreDateTable {
                table: self.table,
                data_category: old_category,
                keys: old_keys,
            },
            events,
        ))
    }
}

impl Command for RestoreDateTable {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let (inverse, events) = self.swap(doc)?;
        Ok(Applied::new(inverse, events))
    }

    fn label(&self) -> String {
        "Mark as date table".to_owned()
    }
}

/// Sets (or clears, with `None`) the description of any object that has one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetDescription {
    pub id: ObjectId,
    pub text: Option<String>,
}

fn table(model: &mut Model, index: usize) -> Option<&mut Table> {
    model.tables.get_mut(index)
}

fn description_slot(doc: &mut Document, id: ObjectId) -> Result<&mut Option<String>, CommandError> {
    let path = doc.locate(id).ok_or(CommandError::NotFound(id))?;
    let kind = path.kind();
    let missing = || CommandError::NotFound(id);
    let unsupported = CommandError::Unsupported {
        kind,
        operation: "descriptions",
    };
    let model = match kind {
        ObjectKind::Report
        | ObjectKind::Page
        | ObjectKind::Visual
        | ObjectKind::Filter
        | ObjectKind::Relationship
        | ObjectKind::TablePermission
        | ObjectKind::Culture => return Err(unsupported),
        _ => model_mut(doc)?,
    };
    Ok(match path {
        ObjectPath::Model => &mut model.description,
        ObjectPath::Database => &mut model.database.as_mut().ok_or_else(missing)?.description,
        ObjectPath::Table { table: t } => &mut table(model, t).ok_or_else(missing)?.description,
        ObjectPath::Column { table: t, column } => {
            &mut table(model, t)
                .and_then(|t| t.columns.get_mut(column))
                .ok_or_else(missing)?
                .description
        }
        ObjectPath::Measure { table: t, measure } => {
            &mut table(model, t)
                .and_then(|t| t.measures.get_mut(measure))
                .ok_or_else(missing)?
                .description
        }
        ObjectPath::Partition {
            table: t,
            partition,
        } => {
            &mut table(model, t)
                .and_then(|t| t.partitions.get_mut(partition))
                .ok_or_else(missing)?
                .description
        }
        ObjectPath::Hierarchy {
            table: t,
            hierarchy,
        } => {
            &mut table(model, t)
                .and_then(|t| t.hierarchies.get_mut(hierarchy))
                .ok_or_else(missing)?
                .description
        }
        ObjectPath::Level {
            table: t,
            hierarchy,
            level,
        } => {
            &mut table(model, t)
                .and_then(|t| t.hierarchies.get_mut(hierarchy))
                .and_then(|h| h.levels.get_mut(level))
                .ok_or_else(missing)?
                .description
        }
        ObjectPath::Expression { expression } => {
            &mut model
                .expressions
                .get_mut(expression)
                .ok_or_else(missing)?
                .description
        }
        ObjectPath::QueryGroup { group } => {
            &mut model
                .query_groups
                .get_mut(group)
                .ok_or_else(missing)?
                .description
        }
        ObjectPath::Role { role } => {
            &mut model.roles.get_mut(role).ok_or_else(missing)?.description
        }
        ObjectPath::Perspective { perspective } => {
            &mut model
                .perspectives
                .get_mut(perspective)
                .ok_or_else(missing)?
                .description
        }
        ObjectPath::Function { function } => {
            &mut model
                .functions
                .get_mut(function)
                .ok_or_else(missing)?
                .description
        }
        _ => return Err(unsupported),
    })
}

impl Command for SetDescription {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let slot = description_slot(doc, self.id)?;
        let old = mem::replace(slot, self.text.clone());
        let events = changed(self.id, old != self.text);
        Ok(Applied::new(
            SetDescription {
                id: self.id,
                text: old,
            },
            events,
        ))
    }

    fn label(&self) -> String {
        "Edit description".to_owned()
    }
}

/// Moves/resizes a visual.
#[derive(Debug, Clone, PartialEq)]
pub struct SetVisualPosition {
    pub visual: ObjectId,
    pub position: Position,
}

impl Command for SetVisualPosition {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let ObjectPath::Visual {
            report,
            page,
            visual,
        } = expect_kind(doc, self.visual, ObjectKind::Visual)?
        else {
            return Err(CommandError::NotFound(self.visual));
        };
        let slot = doc
            .reports
            .get_mut(report)
            .and_then(|r| r.pages.get_mut(page))
            .and_then(|p| p.visuals.get_mut(visual))
            .ok_or(CommandError::NotFound(self.visual))?;
        let old = mem::replace(&mut slot.position, self.position.clone());
        let events = changed(self.visual, old != self.position);
        Ok(Applied::new(
            SetVisualPosition {
                visual: self.visual,
                position: old,
            },
            events,
        ))
    }

    fn label(&self) -> String {
        "Move visual".to_owned()
    }
}

/// Replaces a visual's `objects` (formatting and persisted slicer state).
#[derive(Debug, Clone, PartialEq)]
pub struct SetVisualObjects {
    pub visual: ObjectId,
    pub objects: serde_json::Value,
}

impl Command for SetVisualObjects {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let ObjectPath::Visual {
            report,
            page,
            visual,
        } = expect_kind(doc, self.visual, ObjectKind::Visual)?
        else {
            return Err(CommandError::NotFound(self.visual));
        };
        let slot = doc
            .reports
            .get_mut(report)
            .and_then(|r| r.pages.get_mut(page))
            .and_then(|p| p.visuals.get_mut(visual))
            .ok_or(CommandError::NotFound(self.visual))?;
        let old = mem::replace(&mut slot.objects, self.objects.clone());
        let events = changed(self.visual, old != self.objects);
        Ok(Applied::new(
            SetVisualObjects {
                visual: self.visual,
                objects: old,
            },
            events,
        ))
    }

    fn label(&self) -> String {
        "Edit visual objects".to_owned()
    }
}

/// Replaces a report, page or visual filter's condition and source JSON
/// (`raw`, which holds its `filter` definition) together.
#[derive(Debug, Clone, PartialEq)]
pub struct SetFilterDefinition {
    pub filter: ObjectId,
    pub condition: Option<Condition>,
    pub raw: serde_json::Value,
}

impl Command for SetFilterDefinition {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let path = expect_kind(doc, self.filter, ObjectKind::Filter)?;
        let slot = match path {
            ObjectPath::ReportFilter { report, filter } => doc
                .reports
                .get_mut(report)
                .and_then(|r| r.filters.get_mut(filter)),
            ObjectPath::PageFilter {
                report,
                page,
                filter,
            } => doc
                .reports
                .get_mut(report)
                .and_then(|r| r.pages.get_mut(page))
                .and_then(|p| p.filters.get_mut(filter)),
            ObjectPath::VisualFilter {
                report,
                page,
                visual,
                filter,
            } => doc
                .reports
                .get_mut(report)
                .and_then(|r| r.pages.get_mut(page))
                .and_then(|p| p.visuals.get_mut(visual))
                .and_then(|v| v.filters.get_mut(filter)),
            _ => None,
        }
        .ok_or(CommandError::NotFound(self.filter))?;
        let condition = mem::replace(&mut slot.condition, self.condition.clone());
        let raw = mem::replace(&mut slot.raw, self.raw.clone());
        let events = changed(self.filter, condition != self.condition || raw != self.raw);
        Ok(Applied::new(
            SetFilterDefinition {
                filter: self.filter,
                condition,
                raw,
            },
            events,
        ))
    }

    fn label(&self) -> String {
        "Edit filter".to_owned()
    }
}

/// Moves and/or resizes a visual or visual group to the given values (the
/// others are kept), evaluated against the document it is applied to. A
/// group takes the visuals in it along (see [`Page::placement_of`]); the
/// inverse restores every changed position exactly.
#[derive(Debug, Clone, PartialEq)]
pub struct MoveVisual {
    pub visual: ObjectId,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub width: Option<f64>,
    pub height: Option<f64>,
}

impl Command for MoveVisual {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let ObjectPath::Visual {
            report,
            page,
            visual,
        } = expect_kind(doc, self.visual, ObjectKind::Visual)?
        else {
            return Err(CommandError::NotFound(self.visual));
        };
        let slot = doc
            .reports
            .get_mut(report)
            .and_then(|r| r.pages.get_mut(page))
            .ok_or(CommandError::NotFound(self.visual))?;
        let mut to = slot
            .visuals
            .get(visual)
            .ok_or(CommandError::NotFound(self.visual))?
            .position
            .clone();
        for (name, value, target) in [("x", self.x, &mut to.x), ("y", self.y, &mut to.y)] {
            if let Some(v) = value {
                if !v.is_finite() {
                    return Err(CommandError::Rejected(format!("{name} must be finite")));
                }
                *target = v;
            }
        }
        for (name, value, target) in [
            ("width", self.width, &mut to.width),
            ("height", self.height, &mut to.height),
        ] {
            if let Some(v) = value {
                if !(v.is_finite() && v > 0.0) {
                    return Err(CommandError::Rejected(format!(
                        "{name} must be a positive number"
                    )));
                }
                *target = v;
            }
        }
        let mut inverse = CommandGroup::new(self.label());
        let mut events = Vec::new();
        for (i, position) in slot.placement_of(visual, &to) {
            let Some(v) = slot.visuals.get_mut(i) else {
                continue;
            };
            let old = mem::replace(&mut v.position, position);
            if old != v.position {
                events.push(ChangeEvent::ObjectChanged { id: v.id });
            }
            inverse = inverse.with(SetVisualPosition {
                visual: v.id,
                position: old,
            });
        }
        Ok(Applied::new(inverse, events))
    }

    fn label(&self) -> String {
        if self.width.is_some() || self.height.is_some() {
            "Resize visual".to_owned()
        } else {
            "Move visual".to_owned()
        }
    }
}
