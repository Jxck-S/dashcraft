//! Commands that add and remove objects.
//!
//! New objects get a fresh [`ObjectId`] from the document's generator. Undo
//! removes them again but never rewinds the generator, so an ID handed to a
//! caller is never reused for another object. Serialized identifiers
//! (`lineageTag`) come with the object: the session draws them before the
//! command is built (ADR-0014), so undo and redo keep them.

use super::culture::culture_snapshots;
use super::edit::{SetColumnProperties, changed, swap};
use super::perspective::{and_replace, perspective_snapshots};
use super::rename::{
    check_measure_name, check_report_measures, query_name_conflict, report_snapshots, validate_name,
};
use super::snapshot::{ReplaceObjects, Snapshot};
use super::{
    Applied, ChangeEvent, Command, CommandError, CommandGroup, expect_kind, model, model_mut,
};
use crate::document::{Document, ObjectKind, ObjectPath};
use crate::ids::ObjectId;
use crate::names::{dax_column_ref, names_eq};
use crate::rewrite::renames_between;
use crate::semantic::{
    Cardinality, Column, ColumnKind, ColumnRef, CrossFilter, Hierarchy, Level, Measure, Model,
    PartitionMode, PartitionSource, PerspectiveMember, Relationship, SecurityFilteringBehavior,
    Table, TableKind, TablePermission, TranslationKind,
};

/// Adds a measure to a table. The measure's `id` is ignored: it gets a fresh
/// one (see [`Applied::events`] or [`CreateMeasure::created_id`]).
#[derive(Debug, Clone, PartialEq)]
pub struct CreateMeasure {
    pub table: ObjectId,
    pub measure: Measure,
    /// Position among the table's measures; `None` (or past the end) appends.
    pub index: Option<usize>,
}

impl CreateMeasure {
    /// The ID the measure gets when this command is applied to `doc` now.
    pub fn created_id(doc: &Document) -> ObjectId {
        doc.ids.peek()
    }
}

impl Command for CreateMeasure {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let ObjectPath::Table { table: t } = expect_kind(doc, self.table, ObjectKind::Table)?
        else {
            return Err(CommandError::NotFound(self.table));
        };
        check_measure_name(doc, t, ObjectId::UNASSIGNED, &self.measure.name)?;
        let mut measure = self.measure.clone();
        measure.id = doc.ids.peek();
        let id = measure.id;
        insert(doc, t, self.table, measure, self.index)?;
        doc.ids.reserve_through(id);
        Ok(Applied::new(
            DeleteMeasure { measure: id },
            vec![ChangeEvent::ObjectAdded { id }],
        ))
    }

    fn label(&self) -> String {
        format!("Create measure '{}'", self.measure.name)
    }
}

/// Removes a measure. References to it (DAX, report fields) are left as they
/// are; undo puts the measure back exactly where it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteMeasure {
    pub measure: ObjectId,
}

impl Command for DeleteMeasure {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let ObjectPath::Measure {
            table: t,
            measure: m,
        } = expect_kind(doc, self.measure, ObjectKind::Measure)?
        else {
            return Err(CommandError::NotFound(self.measure));
        };
        let model = model(doc)?;
        let perspectives = model
            .tables
            .get(t)
            .and_then(|table| Some((table, table.measures.get(m)?)))
            .map(|(table, measure)| {
                let mut items = perspective_snapshots(model, |p| {
                    p.remove_member(PerspectiveMember::Measure, &table.name, &measure.name)
                });
                items.extend(culture_snapshots(model, |c| {
                    c.remove_member(TranslationKind::Measure, &table.name, &measure.name)
                        | c.remove_synonym_field(&table.name, &measure.name)
                }));
                items
            })
            .unwrap_or_default();
        let table = model_mut(doc)?
            .tables
            .get_mut(t)
            .ok_or(CommandError::NotFound(self.measure))?;
        if m >= table.measures.len() {
            return Err(CommandError::NotFound(self.measure));
        }
        let measure = table.measures.remove(m);
        let applied = Applied::new(
            RestoreMeasure {
                table: table.id,
                measure,
                index: m,
            },
            vec![ChangeEvent::ObjectRemoved { id: self.measure }],
        );
        and_replace(doc, self.label(), applied, perspectives)
    }

    fn label(&self) -> String {
        "Delete measure".to_owned()
    }
}

/// Inverse of [`DeleteMeasure`]: puts the measure back as it was, ID
/// included, without re-validating its name.
#[derive(Debug, Clone, PartialEq)]
struct RestoreMeasure {
    table: ObjectId,
    measure: Measure,
    index: usize,
}

impl Command for RestoreMeasure {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let id = self.measure.id;
        if !id.is_assigned() || doc.locate(id).is_some() {
            return Err(CommandError::Rejected(format!(
                "cannot restore measure '{}': its ID {id} is in use",
                self.measure.name
            )));
        }
        let ObjectPath::Table { table: t } = expect_kind(doc, self.table, ObjectKind::Table)?
        else {
            return Err(CommandError::NotFound(self.table));
        };
        insert(doc, t, self.table, self.measure.clone(), Some(self.index))?;
        doc.ids.reserve_through(id);
        Ok(Applied::new(
            DeleteMeasure { measure: id },
            vec![ChangeEvent::ObjectAdded { id }],
        ))
    }

    fn label(&self) -> String {
        format!("Restore measure '{}'", self.measure.name)
    }
}

fn insert(
    doc: &mut Document,
    table: usize,
    table_id: ObjectId,
    measure: Measure,
    index: Option<usize>,
) -> Result<(), CommandError> {
    let measures = &mut model_mut(doc)?
        .tables
        .get_mut(table)
        .ok_or(CommandError::NotFound(table_id))?
        .measures;
    let index = index.map_or(measures.len(), |i| i.min(measures.len()));
    measures.insert(index, measure);
    Ok(())
}

/// Adds a relationship. Its `id` is ignored: it gets a fresh one (see
/// [`CreateRelationship::created_id`]).
///
/// Checks: a valid name not used by another relationship, both columns
/// exist on two different tables, no relationship already joins the same
/// two columns, security filters cross both ways only when filters do, and
/// an active one is the only active relationship between its two tables.
/// Desktop's further checks (ambiguous paths, key uniqueness in the data)
/// are left to the caller.
#[derive(Debug, Clone, PartialEq)]
pub struct CreateRelationship {
    pub relationship: Relationship,
    /// Position among the model's relationships; `None` (or past the end)
    /// appends.
    pub index: Option<usize>,
}

impl CreateRelationship {
    /// The ID the relationship gets when this command is applied to `doc`
    /// now.
    pub fn created_id(doc: &Document) -> ObjectId {
        doc.ids.peek()
    }
}

impl Command for CreateRelationship {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        check_relationship(model(doc)?, &self.relationship)?;
        let mut relationship = self.relationship.clone();
        relationship.id = doc.ids.peek();
        let id = relationship.id;
        insert_relationship(doc, relationship, self.index)?;
        doc.ids.reserve_through(id);
        Ok(Applied::new(
            DeleteRelationship { relationship: id },
            vec![ChangeEvent::ObjectAdded { id }],
        ))
    }

    fn label(&self) -> String {
        format!(
            "Create relationship {} → {}",
            dax_column_ref(
                &self.relationship.from.table,
                &self.relationship.from.column
            ),
            dax_column_ref(&self.relationship.to.table, &self.relationship.to.column)
        )
    }
}

/// Removes a relationship. DAX that names it through `USERELATIONSHIP` or
/// `CROSSFILTER` is left as it is; undo puts it back where it was. The
/// relationship of a column's auto date/time variation is refused: it goes
/// with its column or table, or with the Auto date/time option.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteRelationship {
    pub relationship: ObjectId,
}

impl Command for DeleteRelationship {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let ObjectPath::Relationship { relationship: i } =
            expect_kind(doc, self.relationship, ObjectKind::Relationship)?
        else {
            return Err(CommandError::NotFound(self.relationship));
        };
        let model = model(doc)?;
        let existing = model
            .relationships
            .get(i)
            .ok_or(CommandError::NotFound(self.relationship))?;
        if let Some(owner) = model.auto_date_relationship_owner(existing) {
            return Err(CommandError::Rejected(format!(
                "relationship {} belongs to the auto date/time table of {}: it is removed with the column or its table, or by turning off Auto date/time",
                label(existing),
                dax_column_ref(&owner.table, &owner.column)
            )));
        }
        let relationships = &mut model_mut(doc)?.relationships;
        if i >= relationships.len() {
            return Err(CommandError::NotFound(self.relationship));
        }
        let relationship = relationships.remove(i);
        Ok(Applied::new(
            RestoreRelationship {
                relationship,
                index: i,
            },
            vec![ChangeEvent::ObjectRemoved {
                id: self.relationship,
            }],
        ))
    }

    fn label(&self) -> String {
        "Delete relationship".to_owned()
    }
}

/// Inverse of [`DeleteRelationship`]: puts the relationship back as it was,
/// ID included, without re-validating it.
#[derive(Debug, Clone, PartialEq)]
struct RestoreRelationship {
    relationship: Relationship,
    index: usize,
}

impl Command for RestoreRelationship {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let id = self.relationship.id;
        if !id.is_assigned() || doc.locate(id).is_some() {
            return Err(CommandError::Rejected(format!(
                "cannot restore relationship '{}': its ID {id} is in use",
                self.relationship.name
            )));
        }
        insert_relationship(doc, self.relationship.clone(), Some(self.index))?;
        doc.ids.reserve_through(id);
        Ok(Applied::new(
            DeleteRelationship { relationship: id },
            vec![ChangeEvent::ObjectAdded { id }],
        ))
    }

    fn label(&self) -> String {
        "Restore relationship".to_owned()
    }
}

/// Patches a relationship's properties in one step; `None` leaves a
/// property unchanged. Its name and columns stay: to join other columns,
/// delete it and create another.
///
/// Checks: a relationship made active is the only active one between its
/// two tables (deactivate the other first, in the same group for one undo
/// step), and security filters cross both ways only when filters do
/// (`securityFilteringBehavior: bothDirections` needs
/// `crossFilteringBehavior: bothDirections`). Undo and redo restore the
/// previous state without checks.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SetRelationshipProperties {
    pub relationship: ObjectId,
    pub from_cardinality: Option<Cardinality>,
    pub to_cardinality: Option<Cardinality>,
    pub cross_filtering_behavior: Option<CrossFilter>,
    pub security_filtering_behavior: Option<SecurityFilteringBehavior>,
    pub is_active: Option<bool>,
}

impl SetRelationshipProperties {
    fn patch(&self, doc: &mut Document, check: bool) -> Result<Applied, CommandError> {
        let ObjectPath::Relationship { relationship: i } =
            expect_kind(doc, self.relationship, ObjectKind::Relationship)?
        else {
            return Err(CommandError::NotFound(self.relationship));
        };
        let current = model(doc)?
            .relationships
            .get(i)
            .ok_or(CommandError::NotFound(self.relationship))?;
        let mut next = current.clone();
        let mut differs = false;
        let inverse = SetRelationshipProperties {
            relationship: self.relationship,
            from_cardinality: swap(
                &mut next.from_cardinality,
                &self.from_cardinality,
                &mut differs,
            ),
            to_cardinality: swap(&mut next.to_cardinality, &self.to_cardinality, &mut differs),
            cross_filtering_behavior: swap(
                &mut next.cross_filtering_behavior,
                &self.cross_filtering_behavior,
                &mut differs,
            ),
            security_filtering_behavior: swap(
                &mut next.security_filtering_behavior,
                &self.security_filtering_behavior,
                &mut differs,
            ),
            is_active: swap(&mut next.is_active, &self.is_active, &mut differs),
        };
        if check {
            if next.is_active && !current.is_active {
                check_only_active(
                    model(doc)?,
                    &next,
                    Some(self.relationship),
                    "make that one inactive first",
                )?;
            }
            let filters_edited = self.cross_filtering_behavior.is_some()
                || self.security_filtering_behavior.is_some();
            if filters_edited
                && next.security_filtering_behavior == SecurityFilteringBehavior::BothDirections
                && next.cross_filtering_behavior != CrossFilter::BothDirections
            {
                return Err(CommandError::Rejected(format!(
                    "relationship {}: security filters cross both ways only when filters do; set crossFilteringBehavior to bothDirections too",
                    label(&next)
                )));
            }
        }
        let slot = model_mut(doc)?
            .relationships
            .get_mut(i)
            .ok_or(CommandError::NotFound(self.relationship))?;
        *slot = next;
        Ok(Applied::new(
            RestoreRelationshipProperties(inverse),
            changed(self.relationship, differs),
        ))
    }
}

impl Command for SetRelationshipProperties {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        self.patch(doc, true)
    }

    fn label(&self) -> String {
        "Edit relationship".to_owned()
    }
}

/// Inverse of [`SetRelationshipProperties`]: puts back properties that were
/// accepted before, without the checks (a model may come with two active
/// relationships between the same tables; undo restores that as it was).
#[derive(Debug, Clone, PartialEq, Eq)]
struct RestoreRelationshipProperties(SetRelationshipProperties);

impl Command for RestoreRelationshipProperties {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        self.0.patch(doc, false)
    }

    fn label(&self) -> String {
        "Edit relationship".to_owned()
    }
}

fn insert_relationship(
    doc: &mut Document,
    relationship: Relationship,
    index: Option<usize>,
) -> Result<(), CommandError> {
    let relationships = &mut model_mut(doc)?.relationships;
    let index = index.map_or(relationships.len(), |i| i.min(relationships.len()));
    relationships.insert(index, relationship);
    Ok(())
}

/// The checks of [`CreateRelationship`].
fn check_relationship(model: &Model, new: &Relationship) -> Result<(), CommandError> {
    validate_name(&new.name)?;
    if let Some(other) = model
        .relationships
        .iter()
        .find(|r| names_eq(&r.name, &new.name))
    {
        return Err(CommandError::NameConflict {
            name: new.name.clone(),
            existing: format!("relationship {}", label(other)),
        });
    }
    for end in [&new.from, &new.to] {
        if model.column(&end.table, &end.column).is_none() {
            return Err(CommandError::Rejected(format!(
                "there is no column {}",
                dax_column_ref(&end.table, &end.column)
            )));
        }
    }
    if names_eq(&new.from.table, &new.to.table) {
        return Err(CommandError::Rejected(format!(
            "a relationship joins two different tables; both ends are on '{}' (Power BI Desktop \
             refuses a relationship from a table to itself; use PATH for a parent-child hierarchy)",
            new.from.table
        )));
    }
    let same_ends = |a: &ColumnRef, b: &ColumnRef| a.matches(&b.table, &b.column);
    for r in &model.relationships {
        if (same_ends(&r.from, &new.from) && same_ends(&r.to, &new.to))
            || (same_ends(&r.from, &new.to) && same_ends(&r.to, &new.from))
        {
            return Err(CommandError::Rejected(format!(
                "relationship {} already joins these columns",
                label(r)
            )));
        }
    }
    if new.security_filtering_behavior == SecurityFilteringBehavior::BothDirections
        && new.cross_filtering_behavior != CrossFilter::BothDirections
    {
        return Err(CommandError::Rejected(format!(
            "relationship {}: security filters cross both ways only when filters do; set crossFilteringBehavior to bothDirections too",
            label(new)
        )));
    }
    if new.is_active {
        check_only_active(model, new, None, "create this one inactive")?;
    }
    Ok(())
}

/// Rejects `r` (assumed active) when another active relationship, other
/// than `skip`, joins the same two tables.
fn check_only_active(
    model: &Model,
    r: &Relationship,
    skip: Option<ObjectId>,
    hint: &str,
) -> Result<(), CommandError> {
    let same_tables = |o: &Relationship| {
        (names_eq(&o.from.table, &r.from.table) && names_eq(&o.to.table, &r.to.table))
            || (names_eq(&o.from.table, &r.to.table) && names_eq(&o.to.table, &r.from.table))
    };
    match model
        .relationships
        .iter()
        .find(|o| Some(o.id) != skip && o.is_active && same_tables(o))
    {
        Some(other) => Err(CommandError::Rejected(format!(
            "'{}' and '{}' already have an active relationship ({}); {} cannot be active too, {hint}",
            r.from.table,
            r.to.table,
            label(other),
            label(r)
        ))),
        None => Ok(()),
    }
}

fn label(r: &Relationship) -> String {
    format!(
        "{} → {}",
        dax_column_ref(&r.from.table, &r.from.column),
        dax_column_ref(&r.to.table, &r.to.column)
    )
}

/// Adds a calculated column to a table. Its `id` is ignored: it gets a fresh
/// one (see [`CreateColumn::created_id`]). Only calculated columns can be
/// created (data columns come from the table's query) and not on a
/// calculation group; the name must be valid and differ from the table's
/// other columns and measures. The caller sets the data type (the session
/// infers it from the data) and checks the expression.
#[derive(Debug, Clone, PartialEq)]
pub struct CreateColumn {
    pub table: ObjectId,
    pub column: Column,
    /// Position among the table's columns; `None` (or past the end) appends.
    pub index: Option<usize>,
}

impl CreateColumn {
    /// The ID the column gets when this command is applied to `doc` now.
    pub fn created_id(doc: &Document) -> ObjectId {
        doc.ids.peek()
    }
}

impl Command for CreateColumn {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let ObjectPath::Table { table: t } = expect_kind(doc, self.table, ObjectKind::Table)?
        else {
            return Err(CommandError::NotFound(self.table));
        };
        if !self.column.is_calculated() {
            return Err(CommandError::Rejected(
                "only calculated columns can be created: data columns come from the table's query"
                    .to_owned(),
            ));
        }
        validate_name(&self.column.name)?;
        let table = model(doc)?
            .tables
            .get(t)
            .ok_or(CommandError::NotFound(self.table))?;
        if table.calculation_group.is_some() {
            return Err(CommandError::Rejected(format!(
                "'{}' is a calculation group: it cannot have calculated columns",
                table.name
            )));
        }
        if let Some(other) = table.column(&self.column.name) {
            return Err(CommandError::NameConflict {
                name: self.column.name.clone(),
                existing: format!("column '{}'[{}]", table.name, other.name),
            });
        }
        if let Some(other) = table.measure(&self.column.name) {
            return Err(CommandError::NameConflict {
                name: self.column.name.clone(),
                existing: format!("measure '{}'[{}]", table.name, other.name),
            });
        }
        check_report_measures(doc, Some(&table.name), &self.column.name)?;
        let mut column = self.column.clone();
        column.id = doc.ids.peek();
        let id = column.id;
        let columns = &mut model_mut(doc)?
            .tables
            .get_mut(t)
            .ok_or(CommandError::NotFound(self.table))?
            .columns;
        let index = self.index.map_or(columns.len(), |i| i.min(columns.len()));
        columns.insert(index, column);
        doc.ids.reserve_through(id);
        Ok(Applied::new(
            DeleteColumn { column: id },
            vec![ChangeEvent::ObjectAdded { id }],
        ))
    }

    fn label(&self) -> String {
        format!("Create column '{}'", self.column.name)
    }
}

/// Removes a calculated column. Data columns (they come from the table's
/// query) and calculated-table columns (they come from the table's
/// expression) are refused, and so is a column that a relationship, a
/// hierarchy level or another column's sort order uses: delete or change
/// those first (in the same group for one undo step). The column's auto
/// date/time local date table and its relationship go with it, as in
/// Desktop. DAX and report fields that refer to the column are left as they
/// are; undo puts everything back where it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteColumn {
    pub column: ObjectId,
}

impl Command for DeleteColumn {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let ObjectPath::Column {
            table: t,
            column: c,
        } = expect_kind(doc, self.column, ObjectKind::Column)?
        else {
            return Err(CommandError::NotFound(self.column));
        };
        let model = model(doc)?;
        let table = model
            .tables
            .get(t)
            .ok_or(CommandError::NotFound(self.column))?;
        let column = table
            .columns
            .get(c)
            .ok_or(CommandError::NotFound(self.column))?;
        let what = dax_column_ref(&table.name, &column.name);
        let refusal = match &column.kind {
            ColumnKind::Calculated { .. } => None,
            ColumnKind::Data { .. } => Some(
                "is a data column: it comes from the table's query, which cannot be edited yet; only calculated columns can be deleted",
            ),
            ColumnKind::CalculatedTableColumn { .. } => {
                Some("comes from the calculated table's expression; change the expression instead")
            }
            ColumnKind::RowNumber => Some("is the table's internal row-number column"),
        };
        if let Some(reason) = refusal {
            return Err(CommandError::Rejected(format!("{what} {reason}")));
        }
        let owned = model.owned_local_date_tables(table, Some(column));
        let uses = column_uses(model, table, column, &owned);
        if !uses.is_empty() {
            return Err(CommandError::Rejected(format!(
                "{what} is used by {}; delete or change those first",
                uses.join(", ")
            )));
        }
        let table_id = table.id;
        // Object-level security and perspective membership of the column go
        // with it.
        let roles: Vec<Snapshot> = model
            .roles
            .iter()
            .filter_map(|role| {
                let mut role = role.clone();
                let mut changed = false;
                for p in &mut role.table_permissions {
                    if names_eq(&p.table, &table.name) {
                        changed |= p.remove_column_permission(&column.name);
                    }
                }
                changed.then_some(Snapshot::Role(role))
            })
            .chain(perspective_snapshots(model, |p| {
                p.remove_member(PerspectiveMember::Column, &table.name, &column.name)
            }))
            .chain(culture_snapshots(model, |c| {
                c.remove_member(TranslationKind::Column, &table.name, &column.name)
                    | c.remove_synonym_field(&table.name, &column.name)
            }))
            .collect();
        let secured = if roles.is_empty() {
            None
        } else {
            Some(
                ReplaceObjects {
                    label: self.label(),
                    items: roles,
                }
                .apply(doc)?,
            )
        };
        let model = model_mut(doc)?;
        let columns = &mut model
            .tables
            .get_mut(t)
            .ok_or(CommandError::NotFound(self.column))?
            .columns;
        if c >= columns.len() {
            return Err(CommandError::NotFound(self.column));
        }
        let column = columns.remove(c);
        let (tables, relationships) = remove_tables(model, &owned);
        let mut events: Vec<ChangeEvent> = std::iter::once(self.column)
            .chain(relationships.iter().map(|(_, r)| r.id))
            .chain(tables.iter().map(|(_, t)| t.id))
            .map(|id| ChangeEvent::ObjectRemoved { id })
            .collect();
        let restore = RestoreColumn {
            table: table_id,
            column,
            index: c,
            tables,
            relationships,
        };
        let Some(secured) = secured else {
            return Ok(Applied::new(restore, events));
        };
        events.extend(secured.events);
        Ok(Applied {
            inverse: Box::new(CommandGroup {
                label: self.label(),
                commands: vec![Box::new(restore), secured.inverse],
            }),
            events,
        })
    }

    fn label(&self) -> String {
        "Delete column".to_owned()
    }
}

/// Objects with their positions, in ascending order.
type Positioned<T> = Vec<(usize, T)>;

/// Removes the tables named `names` and the relationships that join them.
/// Returns them with their positions.
fn remove_tables(
    model: &mut Model,
    names: &[String],
) -> (Positioned<Table>, Positioned<Relationship>) {
    let removed = |table: &str| names.iter().any(|n| names_eq(n, table));
    let mut relationships = Vec::new();
    let mut index = 0;
    model.relationships.retain(|r| {
        let joins = removed(&r.from.table) || removed(&r.to.table);
        if joins {
            relationships.push((index, r.clone()));
        }
        index += 1;
        !joins
    });
    let mut tables = Vec::new();
    let mut index = 0;
    model.tables.retain(|t| {
        let gone = removed(&t.name);
        if gone {
            tables.push((index, t.clone()));
        }
        index += 1;
        !gone
    });
    (tables, relationships)
}

/// Inserts tables and relationships removed by [`remove_tables`] back at
/// their positions.
fn insert_tables(
    model: &mut Model,
    tables: &[(usize, Table)],
    relationships: &[(usize, Relationship)],
) {
    for (i, table) in tables {
        model
            .tables
            .insert((*i).min(model.tables.len()), table.clone());
    }
    for (i, r) in relationships {
        model
            .relationships
            .insert((*i).min(model.relationships.len()), r.clone());
    }
}

/// What in the model structure uses a column: relationships (except those
/// to the tables of `owned`, which go with the column), hierarchy levels and
/// other columns' sort order.
fn column_uses(model: &Model, table: &Table, column: &Column, owned: &[String]) -> Vec<String> {
    let is_owned = |t: &str| owned.iter().any(|o| names_eq(o, t));
    let mut uses: Vec<String> = model
        .relationships
        .iter()
        .filter(|r| {
            (r.from.matches(&table.name, &column.name) && !is_owned(&r.to.table))
                || (r.to.matches(&table.name, &column.name) && !is_owned(&r.from.table))
        })
        .map(|r| format!("relationship {}", label(r)))
        .collect();
    for h in &table.hierarchies {
        for l in h
            .levels
            .iter()
            .filter(|l| names_eq(&l.column, &column.name))
        {
            uses.push(format!("level '{}' of hierarchy '{}'", l.name, h.name));
        }
    }
    for other in &table.columns {
        if other.id != column.id
            && other
                .sort_by_column
                .as_deref()
                .is_some_and(|s| names_eq(s, &column.name))
        {
            uses.push(format!(
                "the sort order of {}",
                dax_column_ref(&table.name, &other.name)
            ));
        }
    }
    uses
}

/// Removes a calculated column together with what in the model structure
/// uses it, as Power BI Desktop does: the relationships on it, the hierarchy
/// levels on it (a hierarchy left without levels goes too) and the sort-by
/// setting of the columns that sort by it (they sort by their own values
/// again). One undo step; the column checks are those of [`DeleteColumn`],
/// which also deletes the column's auto date/time local date table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteColumnCascade {
    pub column: ObjectId,
}

impl DeleteColumnCascade {
    /// What deleting the column also removes, e.g. `relationship
    /// 'Orders'[Store ID] → 'Stores'[Store ID]`, `level
    /// 'Date'[Calendar].[Month]`, `hierarchy 'Date'[Calendar]`, `sort by
    /// column of 'Date'[Month Name]`. Empty when [`DeleteColumn`] alone
    /// would do: the auto date/time local date table, which goes with the
    /// column either way, is not listed.
    ///
    /// # Errors
    /// The column is unknown or there is no model.
    pub fn removed(&self, doc: &Document) -> Result<Vec<String>, CommandError> {
        Ok(self.plan(doc)?.1)
    }

    fn plan(&self, doc: &Document) -> Result<(CommandGroup, Vec<String>), CommandError> {
        let ObjectPath::Column {
            table: t,
            column: c,
        } = expect_kind(doc, self.column, ObjectKind::Column)?
        else {
            return Err(CommandError::NotFound(self.column));
        };
        let model = model(doc)?;
        let table = model
            .tables
            .get(t)
            .ok_or(CommandError::NotFound(self.column))?;
        let column = table
            .columns
            .get(c)
            .ok_or(CommandError::NotFound(self.column))?;
        let mut group = CommandGroup::new(format!(
            "Delete column {}",
            dax_column_ref(&table.name, &column.name)
        ));
        let mut removed = Vec::new();
        let owned = model.owned_local_date_tables(table, Some(column));
        let is_owned = |t: &str| owned.iter().any(|o| names_eq(o, t));
        for r in model.relationships.iter().filter(|r| {
            (r.from.matches(&table.name, &column.name) && !is_owned(&r.to.table))
                || (r.to.matches(&table.name, &column.name) && !is_owned(&r.from.table))
        }) {
            removed.push(format!(
                "relationship '{}'[{}] → '{}'[{}]",
                r.from.table, r.from.column, r.to.table, r.to.column
            ));
            group = group.with(DeleteRelationship { relationship: r.id });
        }
        for h in &table.hierarchies {
            let (gone, kept): (Vec<&Level>, Vec<&Level>) = h
                .levels
                .iter()
                .partition(|l| names_eq(&l.column, &column.name));
            if gone.is_empty() {
                continue;
            }
            if kept.is_empty() {
                removed.push(format!("hierarchy '{}'[{}]", table.name, h.name));
                group = group.with(DeleteHierarchy { hierarchy: h.id });
                continue;
            }
            for l in gone {
                removed.push(format!("level '{}'[{}].[{}]", table.name, h.name, l.name));
            }
            let levels = kept
                .iter()
                .map(|l| LevelUpdate {
                    level: Some(l.id),
                    ..LevelUpdate::default()
                })
                .collect();
            group = group.with(UpdateHierarchy {
                hierarchy: h.id,
                levels: Some(levels),
                ..UpdateHierarchy::default()
            });
        }
        for other in &table.columns {
            if other.id != column.id
                && other
                    .sort_by_column
                    .as_deref()
                    .is_some_and(|s| names_eq(s, &column.name))
            {
                removed.push(format!(
                    "sort by column of '{}'[{}]",
                    table.name, other.name
                ));
                group = group.with(SetColumnProperties {
                    column: other.id,
                    sort_by_column: Some(None),
                    ..SetColumnProperties::default()
                });
            }
        }
        Ok((
            group.with(DeleteColumn {
                column: self.column,
            }),
            removed,
        ))
    }
}

impl Command for DeleteColumnCascade {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let (group, _) = self.plan(doc)?;
        group.apply(doc)
    }

    fn label(&self) -> String {
        "Delete column".to_owned()
    }
}

/// Inverse of [`DeleteColumn`]: puts the column, with the auto date/time
/// tables and relationships deleted with it, back as they were, IDs
/// included, without re-validating them.
#[derive(Debug, Clone, PartialEq)]
struct RestoreColumn {
    table: ObjectId,
    column: Column,
    index: usize,
    /// Local date tables with their positions, in ascending order.
    tables: Vec<(usize, Table)>,
    /// Relationships with their positions, in ascending order.
    relationships: Vec<(usize, Relationship)>,
}

impl Command for RestoreColumn {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let id = self.column.id;
        let ids: Vec<ObjectId> = std::iter::once(id)
            .chain(self.tables.iter().map(|(_, t)| t.id))
            .chain(self.relationships.iter().map(|(_, r)| r.id))
            .collect();
        for &used in &ids {
            if !used.is_assigned() || doc.locate(used).is_some() {
                return Err(CommandError::Rejected(format!(
                    "cannot restore column '{}': ID {used} is in use",
                    self.column.name
                )));
            }
        }
        let ObjectPath::Table { table: t } = expect_kind(doc, self.table, ObjectKind::Table)?
        else {
            return Err(CommandError::NotFound(self.table));
        };
        let model = model_mut(doc)?;
        let columns = &mut model
            .tables
            .get_mut(t)
            .ok_or(CommandError::NotFound(self.table))?
            .columns;
        columns.insert(self.index.min(columns.len()), self.column.clone());
        insert_tables(model, &self.tables, &self.relationships);
        let events = std::iter::once(id)
            .chain(self.relationships.iter().map(|(_, r)| r.id))
            .chain(self.tables.iter().map(|(_, t)| t.id))
            .map(|id| ChangeEvent::ObjectAdded { id })
            .collect();
        for used in ids {
            doc.ids.reserve_through(used);
        }
        Ok(Applied::new(DeleteColumn { column: id }, events))
    }

    fn label(&self) -> String {
        format!("Restore column '{}'", self.column.name)
    }

    fn retained_ids(&self) -> Vec<ObjectId> {
        std::iter::once(self.column.id)
            .chain(self.tables.iter().map(|(_, t)| t.id))
            .collect()
    }
}

/// Removes a table with its columns, measures and hierarchies, its columns'
/// auto date/time local date tables, the relationships that join them and
/// the roles' row filters on them, as Power BI Desktop does. A local date
/// table a column's variation shows is refused: it goes with its column or
/// table, or with the Auto date/time option. DAX and report fields that
/// refer to the table are left as they are; undo puts everything back where
/// it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteTable {
    pub table: ObjectId,
}

impl Command for DeleteTable {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let ObjectPath::Table { table: t } = expect_kind(doc, self.table, ObjectKind::Table)?
        else {
            return Err(CommandError::NotFound(self.table));
        };
        let model = model(doc)?;
        let table = model
            .tables
            .get(t)
            .ok_or(CommandError::NotFound(self.table))?;
        if table.is_local_date_table()
            && model.is_genuine_local_date_table(table)
            && let Some(owner) = model.local_date_table_owner(&table.name)
        {
            return Err(CommandError::Rejected(format!(
                "table '{}' is the auto date/time table of {}: it is removed with the column or its table, or by turning off Auto date/time",
                table.name,
                dax_column_ref(&owner.table, &owner.column)
            )));
        }
        let names: Vec<String> = std::iter::once(table.name.clone())
            .chain(model.owned_local_date_tables(table, None))
            .collect();
        let mut perspectives = perspective_snapshots(model, |p| {
            names
                .iter()
                .fold(false, |changed, n| p.remove_table(n) | changed)
        });
        perspectives.extend(culture_snapshots(model, |c| {
            names.iter().fold(false, |changed, n| {
                c.remove_table(n) | c.remove_synonym_table(n) | changed
            })
        }));
        let model = model_mut(doc)?;
        let mut permissions = Vec::new();
        for role in &mut model.roles {
            let mut index = 0;
            role.table_permissions.retain(|p| {
                let on_table = names.iter().any(|n| names_eq(n, &p.table));
                if on_table {
                    permissions.push((role.id, index, p.clone()));
                }
                index += 1;
                !on_table
            });
        }
        let (tables, relationships) = remove_tables(model, &names);
        let events = std::iter::once(self.table)
            .chain(relationships.iter().map(|(_, r)| r.id))
            .chain(permissions.iter().map(|(_, _, p)| p.id))
            .chain(
                tables
                    .iter()
                    .map(|(_, t)| t.id)
                    .filter(|&t| t != self.table),
            )
            .map(|id| ChangeEvent::ObjectRemoved { id })
            .collect();
        let applied = Applied::new(
            RestoreTable {
                table: self.table,
                tables,
                relationships,
                permissions,
            },
            events,
        );
        and_replace(doc, self.label(), applied, perspectives)
    }

    fn label(&self) -> String {
        "Delete table".to_owned()
    }
}

/// Inverse of [`DeleteTable`]: puts the table, the local date tables
/// deleted with it, their relationships and the roles' row filters on them
/// back as they were, IDs included.
#[derive(Debug, Clone, PartialEq)]
struct RestoreTable {
    /// ID of the deleted table.
    table: ObjectId,
    /// The table and its local date tables with their positions, in
    /// ascending order.
    tables: Vec<(usize, Table)>,
    /// Relationships with their positions, in ascending order.
    relationships: Vec<(usize, Relationship)>,
    /// Row filters with their role and position, in ascending order per role.
    permissions: Vec<(ObjectId, usize, TablePermission)>,
}

impl RestoreTable {
    fn name(&self) -> &str {
        self.tables
            .iter()
            .find(|(_, t)| t.id == self.table)
            .map_or("", |(_, t)| t.name.as_str())
    }
}

impl Command for RestoreTable {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let id = self.table;
        let ids: Vec<ObjectId> = self
            .tables
            .iter()
            .map(|(_, t)| t.id)
            .chain(self.relationships.iter().map(|(_, r)| r.id))
            .chain(self.permissions.iter().map(|(_, _, p)| p.id))
            .collect();
        for &used in &ids {
            if !used.is_assigned() || doc.locate(used).is_some() {
                return Err(CommandError::Rejected(format!(
                    "cannot restore table '{}': ID {used} is in use",
                    self.name()
                )));
            }
        }
        let mut roles = Vec::new();
        for (role, _, _) in &self.permissions {
            let ObjectPath::Role { role: r } = expect_kind(doc, *role, ObjectKind::Role)? else {
                return Err(CommandError::NotFound(*role));
            };
            if !roles.iter().any(|(id, _)| id == role) {
                roles.push((*role, r));
            }
        }
        let model = model_mut(doc)?;
        insert_tables(model, &self.tables, &self.relationships);
        let mut events: Vec<ChangeEvent> = std::iter::once(id)
            .chain(self.relationships.iter().map(|(_, r)| r.id))
            .map(|id| ChangeEvent::ObjectAdded { id })
            .collect();
        for (role, i, p) in &self.permissions {
            let Some(r) = roles
                .iter()
                .find(|(id, _)| id == role)
                .and_then(|(_, r)| model.roles.get_mut(*r))
            else {
                continue;
            };
            let at = (*i).min(r.table_permissions.len());
            r.table_permissions.insert(at, p.clone());
            events.push(ChangeEvent::ObjectAdded { id: p.id });
        }
        events.extend(
            self.tables
                .iter()
                .map(|(_, t)| t.id)
                .filter(|&t| t != id)
                .map(|id| ChangeEvent::ObjectAdded { id }),
        );
        for used in ids {
            doc.ids.reserve_through(used);
        }
        Ok(Applied::new(DeleteTable { table: id }, events))
    }

    fn label(&self) -> String {
        format!("Restore table '{}'", self.name())
    }

    fn retained_ids(&self) -> Vec<ObjectId> {
        self.tables.iter().map(|(_, t)| t.id).collect()
    }
}

/// Removes tables and the relationships that join them, as part of another
/// edit (the auto date/time tables of the columns a table's new definition
/// no longer has); the inverse puts them back, IDs included.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RemoveTables {
    names: Vec<String>,
}

impl Command for RemoveTables {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let (tables, relationships) = remove_tables(model_mut(doc)?, &self.names);
        let events = relationships
            .iter()
            .map(|(_, r)| r.id)
            .chain(tables.iter().map(|(_, t)| t.id))
            .map(|id| ChangeEvent::ObjectRemoved { id })
            .collect();
        Ok(Applied::new(
            RestoreTables {
                tables,
                relationships,
            },
            events,
        ))
    }

    fn label(&self) -> String {
        "Remove tables".to_owned()
    }
}

/// Inverse of [`RemoveTables`].
#[derive(Debug, Clone, PartialEq)]
struct RestoreTables {
    tables: Positioned<Table>,
    relationships: Positioned<Relationship>,
}

impl Command for RestoreTables {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let ids: Vec<ObjectId> = self
            .tables
            .iter()
            .map(|(_, t)| t.id)
            .chain(self.relationships.iter().map(|(_, r)| r.id))
            .collect();
        for &used in &ids {
            if !used.is_assigned() || doc.locate(used).is_some() {
                return Err(CommandError::Rejected(format!(
                    "cannot restore the tables: ID {used} is in use"
                )));
            }
        }
        insert_tables(model_mut(doc)?, &self.tables, &self.relationships);
        let events = self
            .tables
            .iter()
            .map(|(_, t)| t.id)
            .chain(self.relationships.iter().map(|(_, r)| r.id))
            .map(|id| ChangeEvent::ObjectAdded { id })
            .collect();
        for used in ids {
            doc.ids.reserve_through(used);
        }
        Ok(Applied::new(
            RemoveTables {
                names: self.tables.iter().map(|(_, t)| t.name.clone()).collect(),
            },
            events,
        ))
    }

    fn label(&self) -> String {
        "Restore tables".to_owned()
    }

    fn retained_ids(&self) -> Vec<ObjectId> {
        self.tables.iter().map(|(_, t)| t.id).collect()
    }
}

/// Removes the auto date/time local date tables `names` that column
/// `column` loses with a type change away from date
/// ([`Model::local_date_tables_lost`]), the relationships that join them
/// and the column's variations to them, as part of the type change; the
/// inverse puts them back exactly.
pub(super) fn remove_lost_local_date_tables(
    doc: &mut Document,
    column: ObjectId,
    names: Vec<String>,
) -> Result<Applied, CommandError> {
    let ObjectPath::Column { table, column: c } = expect_kind(doc, column, ObjectKind::Column)?
    else {
        return Err(CommandError::NotFound(column));
    };
    let mut stripped = model(doc)?
        .tables
        .get(table)
        .and_then(|t| t.columns.get(c))
        .ok_or(CommandError::NotFound(column))?
        .clone();
    stripped.remove_variations_to(&names);
    CommandGroup::new("Remove auto date/time tables")
        .with(ReplaceObjects {
            label: "Remove auto date/time variations".to_owned(),
            items: vec![Snapshot::Column(stripped)],
        })
        .with(RemoveTables { names })
        .apply(doc)
}

/// Adds a calculated table, an import table loaded by one M query (an
/// "Enter data" table) or a calculation group. Its `id` and its columns' and
/// partition's ids are ignored: the table gets a fresh one (see
/// [`CreateTable::created_id`]) and its columns, then its partition, the
/// next ones in order.
///
/// A calculated table has one partition with a DAX source and columns that
/// come from the expression or are calculated; an M table one import
/// partition with an M source and data columns; a calculation group (see
/// [`super::SetCalculationGroup`]) a typed calculation group, one
/// `calculationGroup` partition and data columns of the item names
/// (`sourceColumn: Name`) and ordinals (`sourceColumn: Ordinal`). None has
/// measures or hierarchies (add them with their own commands). The name must
/// be valid and not used by another table nor, for an M table, by a shared
/// M expression (queries share one namespace); the column names valid and
/// unique. The caller computes the columns and their data types from the
/// expression (the session does).
#[derive(Debug, Clone, PartialEq)]
pub struct CreateTable {
    pub table: Table,
    /// Position among the model's tables; `None` (or past the end) appends.
    pub index: Option<usize>,
}

impl CreateTable {
    /// The ID the table gets when this command is applied to `doc` now.
    pub fn created_id(doc: &Document) -> ObjectId {
        doc.ids.peek()
    }
}

/// Whether `table` is a calculation-group table as Power BI Desktop creates
/// one: a typed calculation group, one `calculationGroup` partition and a
/// column of item names (`sourceColumn: Name`).
fn is_calculation_group_table(table: &Table) -> bool {
    table.calculation_group.is_some()
        && matches!(
            table.partitions.as_slice(),
            [p] if matches!(&p.source, PartitionSource::Unknown { kind, .. } if kind.eq_ignore_ascii_case("calculationGroup"))
        )
        && table
            .columns
            .iter()
            .filter(|c| matches!(&c.kind, ColumnKind::Data { source_column } if names_eq(source_column, "Name")))
            .count()
            == 1
        && table
            .columns
            .iter()
            .filter(|c| matches!(&c.kind, ColumnKind::Data { source_column } if names_eq(source_column, "Ordinal")))
            .count()
            <= 1
}

/// Whether `table` is an import table loaded by exactly one M partition.
fn is_m_import_table(table: &Table) -> bool {
    table.calculation_group.is_none()
        && matches!(
            table.partitions.as_slice(),
            [p] if matches!(p.source, PartitionSource::M { .. }) && p.mode == PartitionMode::Import
        )
}

impl Command for CreateTable {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let new = &self.table;
        let calculated = new.partitions.len() == 1
            && new.calculation_group.is_none()
            && new.kind() == TableKind::CalculatedTable;
        let query = is_m_import_table(new);
        let group = is_calculation_group_table(new);
        if !calculated && !query && !group {
            return Err(CommandError::Rejected(
                "only calculated tables, import tables of one M query and calculation groups can be created: one partition with a DAX or M expression, or a calculationGroup partition"
                    .to_owned(),
            ));
        }
        if let Some(g) = new.calculation_group.as_deref() {
            super::calc_group::check_group(model(doc)?, ObjectId::UNASSIGNED, g, None)?;
        }
        if !new.measures.is_empty() || !new.hierarchies.is_empty() {
            return Err(CommandError::Rejected(format!(
                "table '{}': create its measures and hierarchies after the table",
                new.name
            )));
        }
        validate_name(&new.name)?;
        if let Some(other) = model(doc)?.table(&new.name) {
            return Err(CommandError::NameConflict {
                name: new.name.clone(),
                existing: format!("table '{}'", other.name),
            });
        }
        if query
            && let Some(err) = query_name_conflict(model(doc)?, ObjectId::UNASSIGNED, &new.name)
        {
            return Err(err);
        }
        if new.columns.is_empty() {
            return Err(CommandError::Rejected(format!(
                "table '{}' has no columns",
                new.name
            )));
        }
        for (i, column) in new.columns.iter().enumerate() {
            validate_name(&column.name)?;
            if calculated
                && !matches!(
                    column.kind,
                    ColumnKind::CalculatedTableColumn { .. } | ColumnKind::Calculated { .. }
                )
            {
                return Err(CommandError::Rejected(format!(
                    "column '{}': a calculated table's columns come from its expression or are calculated",
                    column.name
                )));
            }
            if query && !matches!(column.kind, ColumnKind::Data { .. }) {
                return Err(CommandError::Rejected(format!(
                    "column '{}': a new query table's columns come from its query; add calculated columns after the table",
                    column.name
                )));
            }
            if group
                && !matches!(&column.kind, ColumnKind::Data { source_column }
                    if names_eq(source_column, "Name") || names_eq(source_column, "Ordinal"))
            {
                return Err(CommandError::Rejected(format!(
                    "column '{}': a calculation group's columns hold the item names (sourceColumn Name) and ordinals (sourceColumn Ordinal)",
                    column.name
                )));
            }
            if let Some(earlier) = new
                .columns
                .iter()
                .take(i)
                .find(|c| names_eq(&c.name, &column.name))
            {
                return Err(CommandError::NameConflict {
                    name: column.name.clone(),
                    existing: format!("column '{}'[{}]", new.name, earlier.name),
                });
            }
        }
        let mut table = new.clone();
        table.id = doc.ids.next_id();
        let id = table.id;
        for column in &mut table.columns {
            column.id = doc.ids.next_id();
        }
        for partition in &mut table.partitions {
            partition.id = doc.ids.next_id();
        }
        let tables = &mut model_mut(doc)?.tables;
        let index = self.index.map_or(tables.len(), |i| i.min(tables.len()));
        tables.insert(index, table);
        Ok(Applied::new(
            DeleteTable { table: id },
            vec![ChangeEvent::ObjectAdded { id }],
        ))
    }

    fn label(&self) -> String {
        format!("Create table '{}'", self.table.name)
    }
}

/// Changes a table's definition as one exactly reversible step: a
/// calculated table's expression or an M import table's query and the
/// columns they return, and any table's own properties (description,
/// visibility, …).
///
/// `table` is the table as it should be, with the same ID and name (rename
/// with [`super::RenameTable`], which also updates references), measures,
/// hierarchies and calculation group, and the same partitions except for a
/// calculated or M partition's expression. Only the columns of a calculated
/// table or of an import table loaded by one M query (an "Enter data"
/// table) can change: a column with an assigned ID must be one of the
/// table's and keep its name and kind; one with an unassigned ID is new,
/// comes from the expression or query and gets the next ID in order; a
/// column left out must come from the expression or query and must not be
/// used by a relationship, a hierarchy level or another column's sort order
/// (unless a column of the same name takes its place). Column names must be
/// valid and unique among the table's columns and measures. A left-out
/// column's auto date/time local date table and its relationship are
/// deleted with it, as in Desktop; so are those of a kept column whose type
/// changes away from date, with its variation to them. The caller computes
/// the columns from the expression (the session does).
#[derive(Debug, Clone, PartialEq)]
pub struct SetTableDefinition {
    pub table: Table,
}

impl Command for SetTableDefinition {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let id = self.table.id;
        let ObjectPath::Table { table: t } = expect_kind(doc, id, ObjectKind::Table)? else {
            return Err(CommandError::NotFound(id));
        };
        let model = model(doc)?;
        let old = model.tables.get(t).ok_or(CommandError::NotFound(id))?;
        let new = &self.table;
        let rejected = |why: String| {
            Err(CommandError::Rejected(format!(
                "table '{}': {why}",
                old.name
            )))
        };
        if new.name != old.name {
            return rejected("rename it with a rename, which also updates references".to_owned());
        }
        if new.measures != old.measures
            || new.hierarchies != old.hierarchies
            || new.calculation_group != old.calculation_group
        {
            return rejected(
                "change its measures, hierarchies and calculation items with their own commands"
                    .to_owned(),
            );
        }
        let same_partitions = new.partitions.len() == old.partitions.len()
            && new.partitions.iter().zip(&old.partitions).all(|(a, b)| {
                let mut same_but_source = a.clone();
                same_but_source.source = b.source.clone();
                same_but_source == *b
                    && (a.source == b.source
                        || matches!(
                            (&a.source, &b.source),
                            (
                                PartitionSource::Calculated { .. },
                                PartitionSource::Calculated { .. }
                            ) | (PartitionSource::M { .. }, PartitionSource::M { .. })
                        ))
            });
        if !same_partitions {
            return rejected(
                "only a calculated or M partition's expression can change, not the partitions"
                    .to_owned(),
            );
        }
        // The auto date/time tables of the columns the new definition no
        // longer has, deleted with them as in Desktop, or whose type it
        // changes away from date (with the columns' variations to them).
        let mut local_date_tables: Vec<String> = Vec::new();
        let mut retyped: Vec<(ObjectId, Vec<String>)> = Vec::new();
        if new.columns != old.columns {
            let query = is_m_import_table(old);
            if old.kind() != TableKind::CalculatedTable && !query {
                return rejected(
                    "it is not a calculated table or a table of one M query: change its columns with their own commands"
                        .to_owned(),
                );
            }
            // The columns an M query or a DAX table expression returns.
            let from_source = |kind: &ColumnKind| {
                if query {
                    matches!(kind, ColumnKind::Data { .. })
                } else {
                    matches!(kind, ColumnKind::CalculatedTableColumn { .. })
                }
            };
            if new.columns.is_empty() {
                return rejected("a table needs at least one column".to_owned());
            }
            for (i, column) in new.columns.iter().enumerate() {
                validate_name(&column.name)?;
                if column.id.is_assigned() {
                    let Some(prior) = old.columns.iter().find(|c| c.id == column.id) else {
                        return rejected(format!(
                            "column ID {} is not one of its columns",
                            column.id
                        ));
                    };
                    if prior.name != column.name {
                        return rejected(format!(
                            "column [{}] cannot be renamed here: rename it with a rename",
                            prior.name
                        ));
                    }
                    if std::mem::discriminant(&prior.kind) != std::mem::discriminant(&column.kind) {
                        return rejected(format!("column [{}] cannot change kind", prior.name));
                    }
                } else if !from_source(&column.kind) {
                    return rejected(format!(
                        "new column [{}] must come from the expression; create calculated columns with their own command",
                        column.name
                    ));
                }
                if let Some(earlier) = new.columns.iter().take(i).find(|c| {
                    names_eq(&c.name, &column.name)
                        || (column.id.is_assigned() && c.id == column.id)
                }) {
                    return Err(CommandError::NameConflict {
                        name: column.name.clone(),
                        existing: format!("column '{}'[{}]", old.name, earlier.name),
                    });
                }
                if let Some(other) = new.measure(&column.name) {
                    return Err(CommandError::NameConflict {
                        name: column.name.clone(),
                        existing: format!("measure '{}'[{}]", old.name, other.name),
                    });
                }
            }
            for removed in old
                .columns
                .iter()
                .filter(|c| !new.columns.iter().any(|n| n.id == c.id))
            {
                if !from_source(&removed.kind) {
                    return rejected(format!(
                        "column [{}] does not come from the expression: delete it with its own command",
                        removed.name
                    ));
                }
                if new.column(&removed.name).is_some() {
                    continue;
                }
                let owned = model.owned_local_date_tables(old, Some(removed));
                let uses = column_uses(model, new, removed, &owned);
                for name in owned {
                    if !local_date_tables.iter().any(|n| names_eq(n, &name)) {
                        local_date_tables.push(name);
                    }
                }
                if !uses.is_empty() {
                    return rejected(format!(
                        "the expression no longer returns [{}], which is used by {}; delete or change those first",
                        removed.name,
                        uses.join(", ")
                    ));
                }
            }
            for column in new.columns.iter().filter(|c| c.id.is_assigned()) {
                let Some(prior) = old.columns.iter().find(|c| c.id == column.id) else {
                    continue;
                };
                let lost = model.local_date_tables_lost(old, prior, column);
                if lost.is_empty() {
                    continue;
                }
                for name in &lost {
                    if !local_date_tables.iter().any(|n| names_eq(n, name)) {
                        local_date_tables.push(name.clone());
                    }
                }
                retyped.push((column.id, lost));
            }
        }
        // Object-level security, perspectives and cultures drop the columns the
        // table no longer has.
        let gone: Vec<&str> = old
            .columns
            .iter()
            .filter(|c| new.column(&c.name).is_none())
            .map(|c| c.name.as_str())
            .collect();
        let roles: Vec<Snapshot> = model
            .roles
            .iter()
            .filter_map(|role| {
                let mut role = role.clone();
                let mut changed = false;
                for p in &mut role.table_permissions {
                    if names_eq(&p.table, &old.name) {
                        for c in &gone {
                            changed |= p.remove_column_permission(c);
                        }
                    }
                }
                changed.then_some(Snapshot::Role(role))
            })
            .collect();
        let mut perspectives = perspective_snapshots(model, |p| {
            gone.iter().fold(false, |changed, c| {
                p.remove_member(PerspectiveMember::Column, &old.name, c) | changed
            })
        });
        perspectives.extend(culture_snapshots(model, |culture| {
            gone.iter().fold(false, |changed, c| {
                culture.remove_member(TranslationKind::Column, &old.name, c)
                    | culture.remove_synonym_field(&old.name, c)
                    | changed
            })
        }));
        let mut table = new.clone();
        for column in table.columns.iter_mut().filter(|c| !c.id.is_assigned()) {
            column.id = doc.ids.next_id();
        }
        for (id, lost) in &retyped {
            if let Some(column) = table.columns.iter_mut().find(|c| c.id == *id) {
                column.remove_variations_to(lost);
            }
        }
        let mut items = vec![Snapshot::Table(table)];
        items.extend(roles);
        items.extend(perspectives);
        let replace = ReplaceObjects {
            label: self.label(),
            items,
        };
        if local_date_tables.is_empty() {
            return replace.apply(doc);
        }
        CommandGroup::new(self.label())
            .with(replace)
            .with(RemoveTables {
                names: local_date_tables,
            })
            .apply(doc)
    }

    fn label(&self) -> String {
        format!("Change table '{}'", self.table.name)
    }

    fn retained_ids(&self) -> Vec<ObjectId> {
        std::iter::once(self.table.id)
            .chain(self.table.columns.iter().map(|c| c.id))
            .collect()
    }
}

/// Adds a user hierarchy to a table. Its `id` and its levels' ids are
/// ignored: the hierarchy gets a fresh one (see
/// [`CreateHierarchy::created_id`]) and its levels the next ones, in order.
///
/// Checks: a valid name not used by a column, measure or hierarchy of the
/// table; at least one level; valid level names, unique within the
/// hierarchy; each level on a different column of the table. The levels'
/// order is their position (as in TMDL).
#[derive(Debug, Clone, PartialEq)]
pub struct CreateHierarchy {
    pub table: ObjectId,
    pub hierarchy: Hierarchy,
    /// Position among the table's hierarchies; `None` (or past the end)
    /// appends.
    pub index: Option<usize>,
}

impl CreateHierarchy {
    /// The ID the hierarchy gets when this command is applied to `doc` now.
    pub fn created_id(doc: &Document) -> ObjectId {
        doc.ids.peek()
    }
}

impl Command for CreateHierarchy {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let ObjectPath::Table { table: t } = expect_kind(doc, self.table, ObjectKind::Table)?
        else {
            return Err(CommandError::NotFound(self.table));
        };
        let new = &self.hierarchy;
        let table = model(doc)?
            .tables
            .get(t)
            .ok_or(CommandError::NotFound(self.table))?;
        check_hierarchy(table, new, ObjectId::UNASSIGNED)?;
        let mut hierarchy = new.clone();
        hierarchy.id = doc.ids.next_id();
        let id = hierarchy.id;
        for level in &mut hierarchy.levels {
            level.id = doc.ids.next_id();
        }
        let hierarchies = &mut model_mut(doc)?
            .tables
            .get_mut(t)
            .ok_or(CommandError::NotFound(self.table))?
            .hierarchies;
        let index = self
            .index
            .map_or(hierarchies.len(), |i| i.min(hierarchies.len()));
        hierarchies.insert(index, hierarchy);
        Ok(Applied::new(
            DeleteHierarchy { hierarchy: id },
            vec![ChangeEvent::ObjectAdded { id }],
        ))
    }

    fn label(&self) -> String {
        format!("Create hierarchy '{}'", self.hierarchy.name)
    }
}

/// Removes a user hierarchy with its levels. Report fields that use it are
/// left as they are; undo puts it back where it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteHierarchy {
    pub hierarchy: ObjectId,
}

impl Command for DeleteHierarchy {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let ObjectPath::Hierarchy {
            table: t,
            hierarchy: h,
        } = expect_kind(doc, self.hierarchy, ObjectKind::Hierarchy)?
        else {
            return Err(CommandError::NotFound(self.hierarchy));
        };
        let model = model(doc)?;
        let perspectives = model
            .tables
            .get(t)
            .and_then(|table| Some((table, table.hierarchies.get(h)?)))
            .map(|(table, hierarchy)| {
                let mut items = perspective_snapshots(model, |p| {
                    p.remove_member(PerspectiveMember::Hierarchy, &table.name, &hierarchy.name)
                });
                items.extend(culture_snapshots(model, |c| {
                    c.remove_member(TranslationKind::Hierarchy, &table.name, &hierarchy.name)
                }));
                items
            })
            .unwrap_or_default();
        let table = model_mut(doc)?
            .tables
            .get_mut(t)
            .ok_or(CommandError::NotFound(self.hierarchy))?;
        if h >= table.hierarchies.len() {
            return Err(CommandError::NotFound(self.hierarchy));
        }
        let hierarchy = table.hierarchies.remove(h);
        let applied = Applied::new(
            RestoreHierarchy {
                table: table.id,
                hierarchy,
                index: h,
            },
            vec![ChangeEvent::ObjectRemoved { id: self.hierarchy }],
        );
        and_replace(doc, self.label(), applied, perspectives)
    }

    fn label(&self) -> String {
        "Delete hierarchy".to_owned()
    }
}

/// Inverse of [`DeleteHierarchy`]: puts the hierarchy back as it was, IDs
/// included, without re-validating it.
#[derive(Debug, Clone, PartialEq)]
struct RestoreHierarchy {
    table: ObjectId,
    hierarchy: Hierarchy,
    index: usize,
}

impl Command for RestoreHierarchy {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let ids: Vec<ObjectId> = std::iter::once(self.hierarchy.id)
            .chain(self.hierarchy.levels.iter().map(|l| l.id))
            .collect();
        for &used in &ids {
            if !used.is_assigned() || doc.locate(used).is_some() {
                return Err(CommandError::Rejected(format!(
                    "cannot restore hierarchy '{}': ID {used} is in use",
                    self.hierarchy.name
                )));
            }
        }
        let ObjectPath::Table { table: t } = expect_kind(doc, self.table, ObjectKind::Table)?
        else {
            return Err(CommandError::NotFound(self.table));
        };
        let hierarchies = &mut model_mut(doc)?
            .tables
            .get_mut(t)
            .ok_or(CommandError::NotFound(self.table))?
            .hierarchies;
        hierarchies.insert(self.index.min(hierarchies.len()), self.hierarchy.clone());
        for used in ids {
            doc.ids.reserve_through(used);
        }
        let id = self.hierarchy.id;
        Ok(Applied::new(
            DeleteHierarchy { hierarchy: id },
            vec![ChangeEvent::ObjectAdded { id }],
        ))
    }

    fn label(&self) -> String {
        format!("Restore hierarchy '{}'", self.hierarchy.name)
    }
}

/// Checks a new or changed hierarchy against its `table` (see
/// [`CreateHierarchy`]); `own` is the ID of the hierarchy being changed, or
/// [`ObjectId::UNASSIGNED`] for a new one.
fn check_hierarchy(table: &Table, new: &Hierarchy, own: ObjectId) -> Result<(), CommandError> {
    validate_name(&new.name)?;
    let existing = table
        .column(&new.name)
        .map(|c| format!("column '{}'[{}]", table.name, c.name))
        .or_else(|| {
            table
                .measure(&new.name)
                .map(|m| format!("measure '{}'[{}]", table.name, m.name))
        })
        .or_else(|| {
            table
                .hierarchies
                .iter()
                .find(|h| h.id != own && names_eq(&h.name, &new.name))
                .map(|h| format!("hierarchy '{}' of table '{}'", h.name, table.name))
        });
    if let Some(existing) = existing {
        return Err(CommandError::NameConflict {
            name: new.name.clone(),
            existing,
        });
    }
    if new.levels.is_empty() {
        return Err(CommandError::Rejected(format!(
            "hierarchy '{}' has no levels",
            new.name
        )));
    }
    for (i, level) in new.levels.iter().enumerate() {
        validate_name(&level.name)?;
        let Some(column) = table.column(&level.column) else {
            return Err(CommandError::Rejected(format!(
                "level '{}': table '{}' has no column '{}'",
                level.name, table.name, level.column
            )));
        };
        if column.kind == ColumnKind::RowNumber {
            return Err(CommandError::Rejected(format!(
                "level '{}': the row-number column cannot be a level",
                level.name
            )));
        }
        for earlier in new.levels.iter().take(i) {
            if names_eq(&earlier.name, &level.name) {
                return Err(CommandError::NameConflict {
                    name: level.name.clone(),
                    existing: format!("level '{}' of hierarchy '{}'", earlier.name, new.name),
                });
            }
            if names_eq(&earlier.column, &level.column) {
                return Err(CommandError::Rejected(format!(
                    "levels '{}' and '{}' use the same column '{}'",
                    earlier.name, level.name, level.column
                )));
            }
        }
    }
    Ok(())
}

/// The column of a level in [`LevelUpdate`]: a column of the hierarchy's
/// table, by ID or by name.
#[derive(Debug, Clone, PartialEq)]
pub enum LevelColumn {
    Id(ObjectId),
    Name(String),
}

/// One level of the new level list of [`UpdateHierarchy`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LevelUpdate {
    /// A level of the hierarchy to keep (with its ID); `None` adds a level.
    pub level: Option<ObjectId>,
    /// A new name; a new level is named after its column when `None`.
    pub name: Option<String>,
    /// The column: required for a new level, moves a kept one.
    pub column: Option<LevelColumn>,
    /// The lineage tag of a new level.
    pub lineage_tag: Option<String>,
}

/// Changes a user hierarchy: name, description, display folder, hidden flag
/// and levels, as one exactly reversible edit. `None` leaves a property
/// unchanged; `Some(None)` clears an optional one.
///
/// The changes apply to the hierarchy as it is when the command runs, so
/// earlier edits of a [`CommandGroup`](super::CommandGroup) stay. `levels`
/// is the whole new level list, top first: a kept level keeps its ID (so a
/// rename or move is not a remove and add), a new level gets a fresh ID, and
/// levels left out are removed. The checks are those of [`CreateHierarchy`].
/// When the hierarchy or a kept level gets a new name, report fields,
/// filters and query refs that use it follow. If the source numbered its
/// levels (`ordinal`), they are renumbered by position.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct UpdateHierarchy {
    pub hierarchy: ObjectId,
    pub name: Option<String>,
    pub description: Option<Option<String>>,
    pub display_folder: Option<Option<String>>,
    pub is_hidden: Option<bool>,
    pub levels: Option<Vec<LevelUpdate>>,
}

/// The level list `changes` makes of hierarchy `old` of `table` (at
/// `table_index`), by the rules of [`UpdateHierarchy`]; new levels have no
/// ID yet.
fn updated_levels(
    doc: &Document,
    table_index: usize,
    table: &Table,
    old: &Hierarchy,
    changes: &[LevelUpdate],
) -> Result<Vec<Level>, CommandError> {
    let mut out: Vec<Level> = Vec::with_capacity(changes.len());
    for (i, change) in changes.iter().enumerate() {
        let column = match &change.column {
            None => None,
            Some(LevelColumn::Name(name)) => Some(
                table
                    .column(name)
                    .map_or_else(|| name.clone(), |c| c.name.clone()),
            ),
            Some(LevelColumn::Id(column)) => match doc.locate(*column) {
                Some(ObjectPath::Column {
                    table: t,
                    column: c,
                }) if t == table_index => Some(
                    table
                        .columns
                        .get(c)
                        .ok_or(CommandError::NotFound(*column))?
                        .name
                        .clone(),
                ),
                Some(ObjectPath::Column { .. }) => {
                    return Err(CommandError::Rejected(format!(
                        "level {}: column {column} is not a column of table '{}'",
                        i + 1,
                        table.name
                    )));
                }
                _ => return Err(CommandError::NotFound(*column)),
            },
        };
        let level = match change.level {
            Some(id) => {
                if out.iter().any(|l| l.id == id) {
                    return Err(CommandError::Rejected(format!(
                        "level ID {id} is used twice in hierarchy '{}'",
                        old.name
                    )));
                }
                let mut level =
                    old.levels
                        .iter()
                        .find(|l| l.id == id)
                        .cloned()
                        .ok_or_else(|| {
                            CommandError::Rejected(format!(
                                "ID {id} is not a level of hierarchy '{}'",
                                old.name
                            ))
                        })?;
                if let Some(name) = &change.name {
                    level.name.clone_from(name);
                }
                if let Some(column) = column {
                    level.column = column;
                }
                level
            }
            None => {
                let Some(column) = column else {
                    return Err(CommandError::Rejected(format!(
                        "level {}: a new level of hierarchy '{}' needs a column",
                        i + 1,
                        old.name
                    )));
                };
                Level {
                    name: change.name.clone().unwrap_or_else(|| column.clone()),
                    column,
                    lineage_tag: change.lineage_tag.clone(),
                    ..Level::default()
                }
            }
        };
        out.push(level);
    }
    Ok(out)
}

impl Command for UpdateHierarchy {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let id = self.hierarchy;
        let ObjectPath::Hierarchy {
            table: t,
            hierarchy: h,
        } = expect_kind(doc, id, ObjectKind::Hierarchy)?
        else {
            return Err(CommandError::NotFound(id));
        };
        let table = model(doc)?
            .tables
            .get(t)
            .ok_or(CommandError::NotFound(id))?;
        let old = table.hierarchies.get(h).ok_or(CommandError::NotFound(id))?;
        let mut new = old.clone();
        if let Some(name) = &self.name {
            new.name.clone_from(name);
        }
        if let Some(description) = &self.description {
            new.description.clone_from(description);
        }
        if let Some(folder) = &self.display_folder {
            new.display_folder.clone_from(folder);
        }
        if let Some(hidden) = self.is_hidden {
            new.is_hidden = hidden;
        }
        if let Some(levels) = &self.levels {
            new.levels = updated_levels(doc, t, table, old, levels)?;
        }
        check_hierarchy(table, &new, id)?;
        let numbered = old.levels.iter().any(|l| l.ordinal.is_some());
        let (table_name, old_name) = (table.name.clone(), old.name.clone());
        let old_levels: Vec<(ObjectId, String)> =
            old.levels.iter().map(|l| (l.id, l.name.clone())).collect();
        let before = Model {
            tables: vec![Table {
                id: table.id,
                name: table.name.clone(),
                hierarchies: vec![old.clone()],
                ..Table::default()
            }],
            ..Model::default()
        };
        for (i, level) in new.levels.iter_mut().enumerate() {
            if !level.id.is_assigned() {
                level.id = doc.ids.next_id();
            }
            if numbered {
                level.ordinal = i64::try_from(i).ok();
            }
        }
        let mut after = before.clone();
        if let Some(t) = after.tables.first_mut() {
            t.hierarchies = vec![new.clone()];
        }
        let renames = renames_between(&before, &after);
        let label = self.label();
        let model = model(doc)?;
        let perspectives = perspective_snapshots(model, |p| {
            p.rename_member(
                PerspectiveMember::Hierarchy,
                &table_name,
                &old_name,
                &new.name,
            )
        });
        let cultures = culture_snapshots(model, |c| {
            // Through placeholders, so that levels swapping names keep
            // their own translations.
            let mut changed = false;
            let mut renamed = Vec::new();
            for (i, (id, name)) in old_levels.iter().enumerate() {
                match new.levels.iter().find(|l| l.id == *id) {
                    Some(kept) if kept.name != *name => {
                        let placeholder = format!("\u{0}level{i}");
                        changed |= c.rename_level(&table_name, &old_name, name, &placeholder);
                        renamed.push((placeholder, kept.name.as_str()));
                    }
                    Some(_) => {}
                    None => changed |= c.remove_level(&table_name, &old_name, name),
                }
            }
            for (placeholder, name) in renamed {
                c.rename_level(&table_name, &old_name, &placeholder, name);
            }
            changed
                | c.rename_member(
                    TranslationKind::Hierarchy,
                    &table_name,
                    &old_name,
                    &new.name,
                )
        });
        let mut items = vec![Snapshot::Hierarchy(new)];
        items.extend(perspectives);
        items.extend(cultures);
        items.extend(report_snapshots(doc, &renames));
        ReplaceObjects { label, items }.apply(doc)
    }

    fn label(&self) -> String {
        match &self.name {
            Some(name) => format!("Change hierarchy '{name}'"),
            None => "Change hierarchy".to_owned(),
        }
    }
}
