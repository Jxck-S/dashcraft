//! DAX- and M-aware document edits.
//!
//! [`RenameObject`] renames a table, column, measure or shared expression
//! like the `pbi-model` rename commands (structured references in
//! relationships, roles, hierarchies, sort-by columns, report fields,
//! report-level measures and the query order follow) and also rewrites the
//! DAX that refers to it: measures, their dynamic format strings, detail
//! rows and KPI expressions (target, status, trend), tables' default detail
//! rows, calculated columns, calculated tables, calculation items, role
//! filters and report-level measures (PBIR `reportExtensions.json`). Renaming a query (a table with an M
//! partition, or a shared expression: query, parameter or function) also
//! rewrites the M that names it in partitions and shared expressions
//! ([`pbi_m::rename_query`]); a rename the M could not follow (the new name
//! is a step of a query that refers to the old one, or an M library name) is
//! refused. [`preview_rename`] reports what a rename would rewrite and what
//! it cannot (expressions that do not parse, ambiguous unqualified
//! references, refresh policies) without changing anything.
//!
//! [`MoveMeasureObject`] changes the home table of a measure: report fields
//! follow ([`MoveMeasure`]), DAX that qualifies the measure with its old
//! table names the new one, and the measure's own DAX names its old table
//! where it relied on it (unqualified columns, `COUNTROWS()`);
//! [`preview_move_measure`] reports what it would rewrite.
//!
//! [`ModelRenames`] finds the renames between two document states (by
//! [`ObjectId`]) so the session can rename the loaded data and its derived
//! columns instead of reloading.

use std::collections::{HashMap, HashSet};
use std::mem;

use pbi_dax::{Expr, ExprKind, NameChange, rename_function_references, rename_references};
use pbi_engine::StorageRename;
use pbi_model::names::name_key;
use pbi_model::props::PropValue;
use pbi_model::{
    Applied, ColumnKind, Command, CommandError, CommandGroup, Document, ExpressionKind, Model,
    MoveMeasure, ObjectId, ObjectKind, ObjectPath, PartitionSource, RenameColumn, RenameExpression,
    RenameMeasure, RenameTable, ReplaceObjects, Snapshot, names_eq,
};
use serde::{Deserialize, Serialize};

use crate::derived::{DerivedColumn, DerivedEntry};
use crate::report::TableRefresh;

/// What a rename targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RenameKind {
    Table,
    Column,
    Measure,
    /// A shared expression: M query, parameter or function.
    Expression,
}

/// One DAX expression a rename rewrites.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DaxRewrite {
    /// The object holding the expression, with the names after the rename
    /// (e.g. `measure 'Orders'[Total Sales]`).
    pub location: String,
    /// The property: `expression`, `formatStringDefinition`,
    /// `filterExpression`, …
    pub property: String,
    pub before: String,
    pub after: String,
}

/// One M expression a query rename rewrites.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MRewrite {
    /// The object holding the expression, with the names after the rename:
    /// `table 'Orders'` (`table 'Orders' partition 'P'` when the table has
    /// several partitions) or `expression 'Clean Key'`.
    pub location: String,
    /// `source` (a partition) or `expression` (a shared expression).
    pub property: String,
    pub before: String,
    pub after: String,
}

/// What [`RenameObject`] does for one rename.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenamePreview {
    pub kind: RenameKind,
    /// The table: the renamed table's old name, or the table of the renamed
    /// column or measure (empty for an expression).
    pub table: String,
    pub old_name: String,
    pub new_name: String,
    /// DAX expressions that are rewritten.
    pub rewrites: Vec<DaxRewrite>,
    /// M expressions that are rewritten (query renames).
    #[serde(default)]
    pub m_rewrites: Vec<MRewrite>,
    /// References that are not rewritten and may need a manual fix.
    pub warnings: Vec<String>,
}

/// Renames a table, column, measure or shared expression and rewrites the
/// DAX and M that refer to it (see the [module docs](self)). One undo step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameObject {
    pub object: ObjectId,
    pub new_name: String,
}

impl Command for RenameObject {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let plan = Plan::new(doc, self.object, &self.new_name)?;
        let renamed = plan.model_command().apply(doc)?;
        with_rewrites(doc, &plan, renamed, self.label())
    }

    fn label(&self) -> String {
        format!("Rename to '{}'", self.new_name)
    }
}

/// Applies the DAX and M rewrites of `plan` on `doc` after the structured
/// edit `applied`, as one step with it; reverts `applied` on failure.
fn with_rewrites(
    doc: &mut Document,
    plan: &Plan,
    applied: Applied,
    label: String,
) -> Result<Applied, CommandError> {
    let rewritten = match plan.rewrite(doc) {
        Ok(rewritten) => rewritten,
        Err(err) => {
            // As below: reverting the edit just applied cannot fail.
            let _ = applied.inverse.apply(doc);
            return Err(err);
        }
    };
    if rewritten.items.is_empty() {
        return Ok(applied);
    }
    let replace = ReplaceObjects {
        label: label.clone(),
        items: rewritten.items,
    };
    match replace.apply(doc) {
        Ok(replaced) => {
            let mut events = applied.events;
            events.extend(replaced.events);
            Ok(Applied {
                inverse: Box::new(CommandGroup {
                    label,
                    commands: vec![replaced.inverse, applied.inverse],
                }),
                events,
            })
        }
        Err(err) => {
            // Reverting an edit just applied to this document cannot fail;
            // nothing better to do if it does.
            let _ = applied.inverse.apply(doc);
            Err(err)
        }
    }
}

/// What [`MoveMeasureObject`] does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeasureMovePreview {
    pub measure: String,
    /// The measure's home table before the move.
    pub old_table: String,
    /// Its home table after the move.
    pub new_table: String,
    /// DAX expressions that are rewritten: `'Old'[Measure]` → `'New'[Measure]`,
    /// and in the measure's own DAX `[Column]` → `'Old'[Column]` and
    /// `COUNTROWS()` → `COUNTROWS('Old')`.
    pub rewrites: Vec<DaxRewrite>,
    /// References that are not rewritten and may need a manual fix.
    pub warnings: Vec<String>,
}

/// Changes the home table of a measure ([`MoveMeasure`]: report fields
/// follow) and rewrites the DAX that names it with its old table
/// (`'Old'[Measure]` → `'New'[Measure]`; DAX finds a qualified measure in
/// its home table only). Unqualified `[Measure]` references need no change:
/// measure names are model-wide. The measure's own DAX (expression, format
/// string, detail rows, KPI) keeps its meaning: what resolved against the
/// old home table names it (`[Column]` → `'Old'[Column]`, `COUNTROWS()` →
/// `COUNTROWS('Old')`). One undo step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveMeasureObject {
    pub measure: ObjectId,
    pub table: ObjectId,
}

impl Command for MoveMeasureObject {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let (moved, plan) = move_measure(doc, self.measure, self.table)?;
        match plan {
            Some(plan) => with_rewrites(doc, &plan, moved, self.label()),
            None => Ok(moved),
        }
    }

    fn label(&self) -> String {
        "Change home table".to_owned()
    }
}

/// Moves the measure without rewriting DAX; with the plan of the DAX
/// rewrites unless nothing changed.
fn move_measure(
    doc: &mut Document,
    measure: ObjectId,
    table: ObjectId,
) -> Result<(Applied, Option<Plan>), CommandError> {
    let from = match doc.locate(measure) {
        Some(ObjectPath::Measure { table, .. }) => doc
            .model
            .as_ref()
            .and_then(|m| m.tables.get(table))
            .map(|t| t.name.clone()),
        _ => None,
    };
    let moved = MoveMeasure {
        measure,
        table,
        index: None,
    }
    .apply(doc)?;
    let Some(from) = from.filter(|_| !moved.events.is_empty()) else {
        return Ok((moved, None));
    };
    match Plan::new(doc, measure, "") {
        Ok(mut plan) => {
            plan.new.clone_from(&plan.old);
            plan.moved_from = Some(from);
            Ok((moved, Some(plan)))
        }
        Err(err) => {
            let _ = moved.inverse.apply(doc);
            Err(err)
        }
    }
}

/// What [`MoveMeasureObject`] would rewrite in `doc`, and what it would
/// leave.
///
/// # Errors
/// The move is invalid (see [`MoveMeasure`]).
pub fn preview_move_measure(
    doc: &Document,
    measure: ObjectId,
    table: ObjectId,
) -> Result<MeasureMovePreview, CommandError> {
    let mut working = doc.clone();
    let (_, plan) = move_measure(&mut working, measure, table)?;
    let Some(plan) = plan else {
        let name = |id| match doc.locate(id) {
            Some(ObjectPath::Measure { table, measure }) => doc
                .model
                .as_ref()
                .and_then(|m| m.tables.get(table))
                .map(|t| {
                    let m = t.measures.get(measure).map(|m| m.name.clone());
                    (t.name.clone(), m.unwrap_or_default())
                }),
            _ => None,
        };
        let (table, measure) = name(measure).unwrap_or_default();
        return Ok(MeasureMovePreview {
            measure,
            old_table: table.clone(),
            new_table: table,
            rewrites: Vec::new(),
            warnings: Vec::new(),
        });
    };
    let rewritten = plan.rewrite(&working)?;
    Ok(MeasureMovePreview {
        measure: plan.old.clone(),
        old_table: plan.moved_from.clone().unwrap_or_default(),
        new_table: plan.table.clone(),
        rewrites: rewritten.rewrites,
        warnings: rewritten.warnings.into_iter().map(|(_, w)| w).collect(),
    })
}

/// Why DAX expression `text` does not parse (`line L, column C: …`), or
/// `None` when it does. Used to warn about an edit before it is evaluated.
pub fn dax_syntax_error(text: &str) -> Option<String> {
    pbi_dax::parse_expression(text)
        .err()
        .map(|err| err.render(text))
}

/// Why DAX function definition `text` (`(params) => body`) does not parse,
/// or `None` when it does.
pub fn dax_function_syntax_error(text: &str) -> Option<String> {
    pbi_dax::parse_function_definition(text)
        .err()
        .map(|err| err.render(text))
}

/// Whether `name` is a built-in DAX function (any case), which a model
/// function may not be named after.
pub fn is_dax_builtin_function(name: &str) -> bool {
    pbi_dax::is_supported_function(name) || pbi_dax::service::catalog::function(name).is_some()
}

/// The parameters of DAX function definition `text`: each name with its raw
/// type hint (`SCALAR NUMERIC VAL`), or `None` when it does not parse.
pub fn dax_function_parameters(text: &str) -> Option<Vec<(String, Option<String>)>> {
    pbi_dax::parse_function_definition(text).ok().map(|def| {
        def.params
            .into_iter()
            .map(|p| (p.name, p.type_hint))
            .collect()
    })
}

/// What [`RenameObject`] would rewrite in `doc`, and what it would leave.
///
/// # Errors
/// The rename is invalid (unknown or unsupported object, invalid or taken
/// name, no model) or refused (see [`RenameObject`]).
pub fn preview_rename(
    doc: &Document,
    object: ObjectId,
    new_name: &str,
) -> Result<RenamePreview, CommandError> {
    let plan = Plan::new(doc, object, new_name)?;
    let mut working = doc.clone();
    plan.model_command().apply(&mut working)?;
    let rewritten = plan.rewrite(&working)?;
    Ok(RenamePreview {
        kind: plan.kind,
        table: plan.table.clone(),
        old_name: plan.old.clone(),
        new_name: plan.new.clone(),
        rewrites: rewritten.rewrites,
        m_rewrites: rewritten.m_rewrites,
        warnings: rewritten.warnings.into_iter().map(|(_, w)| w).collect(),
    })
}

/// A rename and how unqualified `[name]` references are resolved.
struct Plan {
    kind: RenameKind,
    object: ObjectId,
    /// The renamed table, or the table of the renamed column or measure
    /// (`UNASSIGNED` and empty for an expression).
    table_id: ObjectId,
    table: String,
    old: String,
    new: String,
    /// The object is a query M can refer to: a table with an M partition
    /// or a shared M expression.
    query: bool,
    /// Column rename: a measure has the column's old name.
    measure_named_old: bool,
    /// Column rename: another table has a column with the old name.
    other_column_named_old: bool,
    /// Measure rename: some table has a column with the old name.
    column_named_old: bool,
    /// Finding references ([`dax_scan`]), not renaming: warnings say
    /// what may refer to the object instead of what is not rewritten.
    probe: bool,
    /// Measure moved to `table` from this table ([`MoveMeasureObject`]):
    /// rewrites `'from'[old]` to `'table'[old]` instead of renaming, and
    /// qualifies the measure's own DAX with `from` where it relied on it.
    moved_from: Option<String>,
}

impl Plan {
    fn new(doc: &Document, object: ObjectId, new_name: &str) -> Result<Plan, CommandError> {
        let model = doc.model.as_ref().ok_or(CommandError::NoModel)?;
        let path = doc.locate(object).ok_or(CommandError::NotFound(object))?;
        let missing = || CommandError::NotFound(object);
        let (kind, t, old, query) = match path {
            ObjectPath::Table { table } => {
                let t = model.tables.get(table).ok_or_else(missing)?;
                let query = t
                    .partitions
                    .iter()
                    .any(|p| matches!(p.source, PartitionSource::M { .. }));
                (RenameKind::Table, Some(t), t.name.clone(), query)
            }
            ObjectPath::Column { table, column } => {
                let t = model.tables.get(table).ok_or_else(missing)?;
                let c = t.columns.get(column).ok_or_else(missing)?;
                (RenameKind::Column, Some(t), c.name.clone(), false)
            }
            ObjectPath::Measure { table, measure } => {
                let t = model.tables.get(table).ok_or_else(missing)?;
                let m = t.measures.get(measure).ok_or_else(missing)?;
                (RenameKind::Measure, Some(t), m.name.clone(), false)
            }
            ObjectPath::Expression { expression } => {
                let e = model.expressions.get(expression).ok_or_else(missing)?;
                let query = e.kind == ExpressionKind::M;
                (RenameKind::Expression, None, e.name.clone(), query)
            }
            other => {
                return Err(CommandError::Unsupported {
                    kind: other.kind(),
                    operation: "rename",
                });
            }
        };
        let column_in = |table: &pbi_model::Table| table.column(&old).is_some();
        let table_id = t.map_or(ObjectId::UNASSIGNED, |t| t.id);
        Ok(Plan {
            kind,
            object,
            table_id,
            table: t.map(|t| t.name.clone()).unwrap_or_default(),
            query,
            measure_named_old: model
                .tables
                .iter()
                .any(|x| x.measures.iter().any(|m| names_eq(&m.name, &old)))
                || doc.reports.iter().any(|r| r.measure(&old).is_some()),
            other_column_named_old: model
                .tables
                .iter()
                .any(|x| x.id != table_id && column_in(x)),
            column_named_old: model.tables.iter().any(column_in),
            probe: false,
            moved_from: None,
            old,
            new: new_name.to_owned(),
        })
    }

    fn model_command(&self) -> Box<dyn Command> {
        let new_name = self.new.clone();
        match self.kind {
            RenameKind::Table => Box::new(RenameTable {
                table: self.object,
                new_name,
            }),
            RenameKind::Column => Box::new(RenameColumn {
                column: self.object,
                new_name,
            }),
            RenameKind::Measure => Box::new(RenameMeasure {
                measure: self.object,
                new_name,
            }),
            RenameKind::Expression => Box::new(RenameExpression {
                expression: self.object,
                new_name,
            }),
        }
    }

    /// Whether an unqualified `[old]` in an expression evaluated on table
    /// `owner` (its home table or row context) can only mean the renamed
    /// column or measure.
    fn bare(&self, owner: ObjectId) -> bool {
        match self.kind {
            RenameKind::Table | RenameKind::Expression => false,
            RenameKind::Column => {
                !self.measure_named_old && (owner == self.table_id || !self.other_column_named_old)
            }
            RenameKind::Measure => !self.column_named_old,
        }
    }

    /// The DAX name change (`None` for an expression: DAX cannot name one).
    fn change(&self, bare: bool) -> Option<NameChange<'_>> {
        Some(match self.kind {
            RenameKind::Table => NameChange::Table {
                old: &self.old,
                new: &self.new,
            },
            RenameKind::Column => NameChange::Column {
                table: &self.table,
                old: &self.old,
                new: &self.new,
                bare,
            },
            RenameKind::Measure => NameChange::Measure {
                table: &self.table,
                old: &self.old,
                new: &self.new,
                bare,
            },
            RenameKind::Expression => return None,
        })
    }

    /// The DAX and M rewrites on `doc` (after the structured rename).
    ///
    /// # Errors
    /// [`CommandError::Rejected`] when the M cannot follow the rename.
    fn rewrite(&self, doc: &Document) -> Result<Rewritten, CommandError> {
        let mut out = Rewritten::default();
        let Some(model) = doc.model.as_ref() else {
            return Ok(out);
        };
        if self.query && !self.probe && pbi_m::library_names().contains(&self.new.as_str()) {
            return Err(CommandError::Rejected(format!(
                "cannot rename '{}' to '{}': M queries would call the library function '{}' instead",
                self.old, self.new, self.new
            )));
        }
        let home = self
            .moved_from
            .as_deref()
            .map(|from| HomeTables::new(doc, from));
        for table in &model.tables {
            let mut t = table.clone();
            let mut changed = self.kind != RenameKind::Expression
                && self.rewrite_table(&mut t, home.as_ref(), &mut out);
            if self.query {
                changed |= self.rewrite_m_table(&mut t, &mut out)?;
            }
            if changed {
                out.items.push(Snapshot::Table(t));
            }
        }
        if self.query {
            for e in model
                .expressions
                .iter()
                .filter(|e| e.kind == ExpressionKind::M)
            {
                let mut x = e.clone();
                let location = format!("expression '{}'", e.name);
                let owner = ObjectId::UNASSIGNED;
                if self.m_text(&mut x.expression, owner, &location, "expression", &mut out)? {
                    out.items.push(Snapshot::Expression(x));
                }
            }
        }
        if self.kind != RenameKind::Expression {
            // A model function has no home table: its body sees the model
            // without a row context, and its parameters are never renamed.
            for f in &model.functions {
                let mut x = f.clone();
                let location = format!("function '{}'", f.name);
                let owner = ObjectId::UNASSIGNED;
                if self.text_in(
                    &mut x.expression,
                    owner,
                    (&location, "expression"),
                    true,
                    &mut out,
                ) {
                    out.items.push(Snapshot::Function(x));
                }
            }
        }
        for role in &model.roles {
            let mut r = role.clone();
            let mut changed = false;
            for p in &mut r.table_permissions {
                let owner = model.table(&p.table).map_or(ObjectId::UNASSIGNED, |t| t.id);
                let location = format!("role '{}' on '{}'", role.name, p.table);
                if let Some(filter) = &mut p.filter_expression {
                    changed |= self.text(filter, owner, &location, "filterExpression", &mut out);
                }
            }
            if changed {
                out.items.push(Snapshot::Role(r));
            }
        }
        for report in &doc.reports {
            let mut measures = report.measures.clone();
            let mut changed = false;
            for m in &mut measures {
                let location = report_measure_location(&m.table, &m.name, &report.name);
                // Unqualified references resolve in the table it is shown
                // in, but the measure stays in the report when that table
                // is deleted: it has no home table to go with.
                let owner = model.table(&m.table).map_or(ObjectId::UNASSIGNED, |t| t.id);
                let (rewrites, warnings) = (out.owners.len(), out.warnings.len());
                changed |= self.text(&mut m.expression, owner, &location, "expression", &mut out);
                for o in out.owners.iter_mut().skip(rewrites) {
                    *o = ObjectId::UNASSIGNED;
                }
                for (o, _) in out.warnings.iter_mut().skip(warnings) {
                    *o = ObjectId::UNASSIGNED;
                }
            }
            if changed {
                out.items.push(Snapshot::ReportMeasures {
                    report: report.id,
                    measures,
                });
            }
        }
        Ok(out)
    }

    /// Rewrites the M partitions of `t` naming the renamed query; `true` if
    /// one changed.
    fn rewrite_m_table(
        &self,
        t: &mut pbi_model::Table,
        out: &mut Rewritten,
    ) -> Result<bool, CommandError> {
        let (owner, name) = (t.id, t.name.clone());
        let several = t.partitions.len() > 1;
        let mut changed = false;
        for p in &mut t.partitions {
            if let PartitionSource::M { expression } = &mut p.source {
                let location = if several {
                    format!("table '{name}' partition '{}'", p.name)
                } else {
                    format!("table '{name}'")
                };
                changed |= self.m_text(expression, owner, &location, "source", out)?;
            }
        }
        if let Some(policy) = t.extra.get("refreshPolicy")
            && serde_json::to_string(policy).is_ok_and(|text| m_mentions(&text, &self.old))
        {
            let warning = if self.probe {
                format!(
                    "the refresh policy of table '{name}' may refer to '{}'",
                    self.old
                )
            } else {
                format!(
                    "the refresh policy of table '{name}' mentions '{}'; it is not rewritten",
                    self.old
                )
            };
            out.warnings.push((owner, warning));
        }
        Ok(changed)
    }

    /// Rewrites one M expression in place; `true` if it changed. Probing,
    /// only warns about a mention.
    fn m_text(
        &self,
        text: &mut String,
        owner: ObjectId,
        location: &str,
        property: &str,
        out: &mut Rewritten,
    ) -> Result<bool, CommandError> {
        if self.probe {
            if m_mentions(text, &self.old) {
                let warning = format!("the M query of {location} refers to '{}'", self.old);
                out.warnings.push((owner, warning));
            }
            return Ok(false);
        }
        match pbi_m::rename_query(text, &self.old, &self.new) {
            Ok(None) => Ok(false),
            Ok(Some(after)) => {
                let before = mem::replace(text, after.clone());
                out.m_rewrites.push(MRewrite {
                    location: location.to_owned(),
                    property: property.to_owned(),
                    before,
                    after,
                });
                Ok(true)
            }
            Err(pbi_m::RenameError::Parse(_)) => {
                if m_mentions(text, &self.old) {
                    out.warnings.push((
                        owner,
                        format!(
                            "the M query of {location} does not parse; references to '{}' in it were not rewritten",
                            self.old
                        ),
                    ));
                }
                Ok(false)
            }
            Err(pbi_m::RenameError::Captured { .. }) => Err(CommandError::Rejected(format!(
                "cannot rename '{}' to '{}': the M query of {location} refers to '{}' where '{}' is one of its own steps, parameters or fields",
                self.old, self.new, self.old, self.new
            ))),
        }
    }

    /// `home`: the move's model facts, for the moved measure's own DAX.
    fn rewrite_table(
        &self,
        t: &mut pbi_model::Table,
        home: Option<&HomeTables>,
        out: &mut Rewritten,
    ) -> bool {
        let owner = t.id;
        let name = t.name.clone();
        let mut changed = false;
        for m in &mut t.measures {
            let location = format!("measure '{name}'[{}]", m.name);
            let own = m.id == self.object;
            let home = home.filter(|_| own);
            let text = |text: &mut String, property: &str, out: &mut Rewritten| match home {
                Some(home) => self.rehome_text(text, owner, (&location, property), home, out),
                None => self.text(text, owner, &location, property, out),
            };
            changed |= text(&mut m.expression, "expression", out);
            // A measure's own format string, detail rows and KPI go with
            // it: they are not its dependents.
            if self.probe && own {
                continue;
            }
            for (key, member) in MEASURE_DAX {
                let Some(value) = m.extra.get_mut(key) else {
                    continue;
                };
                let property = member.map_or_else(|| key.to_owned(), |m| format!("{key}.{m}"));
                changed |= rewrite_prop(value, member, &mut |s| text(s, &property, out));
            }
        }
        if let Some(value) = t.extra.get_mut("defaultDetailRowsDefinition") {
            let location = format!("table '{name}'");
            changed |= rewrite_prop(value, None, &mut |text| {
                self.text(text, owner, &location, "defaultDetailRowsDefinition", out)
            });
        }
        for c in &mut t.columns {
            if let ColumnKind::Calculated { expression } = &mut c.kind {
                let location = format!("column '{name}'[{}]", c.name);
                changed |= self.text(expression, owner, &location, "expression", out);
            }
        }
        // A calculated table's expression defines its columns: its `[Date]`
        // names a column of its own result (CALENDAR's, say), and its model
        // columns cannot be used in it (a circular dependency). Renaming one
        // of them leaves it alone.
        let own_column = self.kind == RenameKind::Column && self.table_id == owner;
        for p in t.partitions.iter_mut().filter(|_| !own_column) {
            if let PartitionSource::Calculated { expression } = &mut p.source {
                let location = format!("calculated table '{name}'");
                changed |= self.text(expression, owner, &location, "expression", out);
            }
        }
        if let Some(group) = &mut t.calculation_group {
            for item in &mut group.calculation_items {
                let location = format!("calculation item '{name}'[{}]", item.name);
                changed |= self.text(&mut item.expression, owner, &location, "expression", out);
                if let Some(text) = &mut item.format_string_definition {
                    changed |= self.text(text, owner, &location, "formatStringDefinition", out);
                }
            }
            let location = format!("calculation group '{name}'");
            for (property, selection) in [
                (
                    "multipleOrEmptySelectionExpression",
                    &mut group.multiple_or_empty_selection_expression,
                ),
                ("noSelectionExpression", &mut group.no_selection_expression),
            ] {
                let Some(selection) = selection else {
                    continue;
                };
                changed |= self.text(&mut selection.expression, owner, &location, property, out);
                if let Some(text) = &mut selection.format_string_definition {
                    let property = format!("{property}.formatStringDefinition");
                    changed |= self.text(text, owner, &location, &property, out);
                }
            }
        }
        changed
    }

    /// Rewrites one expression in place; `true` if it changed.
    fn text(
        &self,
        text: &mut String,
        owner: ObjectId,
        location: &str,
        property: &str,
        out: &mut Rewritten,
    ) -> bool {
        self.text_in(text, owner, (location, property), false, out)
    }

    /// [`text`](Self::text); `definition`: `text` is a user-defined function
    /// definition `(params) => body`.
    fn text_in(
        &self,
        text: &mut String,
        owner: ObjectId,
        (location, property): (&str, &str),
        definition: bool,
        out: &mut Rewritten,
    ) -> bool {
        if let Some(from) = &self.moved_from {
            return self.requalify_text(text, owner, (location, property, definition), from, out);
        }
        let bare = self.bare(owner);
        let Some(change) = self.change(bare) else {
            return false;
        };
        let rename = |text: &str, change: &NameChange<'_>| {
            if definition {
                rename_function_references(text, change)
            } else {
                rename_references(text, change)
            }
        };
        let rewritten = match rename(text, &change) {
            Ok(rewritten) => rewritten,
            Err(_) => {
                if self.probe {
                    out.unparsed.push(DaxText {
                        owner,
                        location: location.to_owned(),
                        property: property.to_owned(),
                        text: text.clone(),
                    });
                }
                if text.to_lowercase().contains(&self.old.to_lowercase()) {
                    let warning = if self.probe {
                        format!(
                            "{location} {property} does not parse and mentions '{}'; it may refer to it",
                            self.old
                        )
                    } else {
                        format!(
                            "{location} {property} does not parse; references to '{}' in it were not rewritten",
                            self.old
                        )
                    };
                    out.warnings.push((owner, warning));
                }
                return false;
            }
        };
        if !bare
            && self.kind != RenameKind::Table
            && let Some(change) = self.change(true)
            && let Ok(Some(all)) = rename(text, &change)
            && Some(&all) != rewritten.as_ref()
        {
            let warning = if self.probe {
                format!(
                    "{location} {property}: unqualified [{}] references may refer to it or to another object",
                    self.old
                )
            } else {
                format!(
                    "{location} {property}: unqualified [{}] references were not rewritten because they may refer to another object",
                    self.old
                )
            };
            out.warnings.push((owner, warning));
        }
        let Some(after) = rewritten else {
            return false;
        };
        let before = mem::replace(text, after.clone());
        out.owners.push(owner);
        out.rewrites.push(DaxRewrite {
            location: location.to_owned(),
            property: property.to_owned(),
            before,
            after,
        });
        true
    }

    /// [`text`](Self::text) for a moved measure: rewrites `'from'[old]` to
    /// name the new home table.
    fn requalify_text(
        &self,
        text: &mut String,
        owner: ObjectId,
        (location, property, definition): (&str, &str, bool),
        from: &str,
        out: &mut Rewritten,
    ) -> bool {
        match requalify_measure_in(text, from, &self.old, &self.table, definition) {
            Ok(None) => false,
            Ok(Some(after)) => {
                let before = mem::replace(text, after.clone());
                out.owners.push(owner);
                out.rewrites.push(DaxRewrite {
                    location: location.to_owned(),
                    property: property.to_owned(),
                    before,
                    after,
                });
                true
            }
            Err(_) => {
                if text.to_lowercase().contains(&self.old.to_lowercase()) {
                    out.warnings.push((
                        owner,
                        format!(
                            "{location} {property} does not parse; references to '{from}'[{}] in it were not rewritten",
                            self.old
                        ),
                    ));
                }
                false
            }
        }
    }

    /// [`text`](Self::text) for the moved measure's own DAX: also names its
    /// old home table where the DAX relied on it
    /// ([`qualify_home_references`]).
    fn rehome_text(
        &self,
        text: &mut String,
        owner: ObjectId,
        (location, property): (&str, &str),
        home: &HomeTables,
        out: &mut Rewritten,
    ) -> bool {
        let Ok(requalified) = requalify_measure(text, &home.from, &self.old, &self.table) else {
            out.warnings.push((
                owner,
                format!(
                    "{location} {property} does not parse; it was not rewritten for its new home table '{}'",
                    self.table
                ),
            ));
            return false;
        };
        let current = requalified.as_deref().unwrap_or(text.as_str());
        let (qualified, left) = qualify_home_references(current, home).unwrap_or_default();
        for name in left {
            out.warnings.push((
                owner,
                format!(
                    "{location} {property}: [{name}] was not qualified with its old home table '{}' because it may name a row-context column or a measure; check that it still means the same",
                    home.from
                ),
            ));
        }
        let Some(after) = qualified.or(requalified) else {
            return false;
        };
        let before = mem::replace(text, after.clone());
        out.owners.push(owner);
        out.rewrites.push(DaxRewrite {
            location: location.to_owned(),
            property: property.to_owned(),
            before,
            after,
        });
        true
    }
}

/// Rewrites the references to measure `measure` qualified with table `old`
/// (`old[measure]`, `'old'[measure]`) to name table `new`, quoted only if
/// the old name was quoted or the new one needs it. `Ok(None)` when there is
/// none.
///
/// # Errors
/// The expression does not parse; nothing is rewritten.
pub(crate) fn requalify_measure(
    src: &str,
    old: &str,
    measure: &str,
    new: &str,
) -> Result<Option<String>, pbi_dax::ParseError> {
    requalify_measure_in(src, old, measure, new, false)
}

/// [`requalify_measure`]; `definition`: `src` is a user-defined function
/// definition `(params) => body`.
fn requalify_measure_in(
    src: &str,
    old: &str,
    measure: &str,
    new: &str,
    definition: bool,
) -> Result<Option<String>, pbi_dax::ParseError> {
    let expr = if definition {
        pbi_dax::parse_function_definition(src)?.body
    } else {
        pbi_dax::parse_expression(src)?
    };
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for (reference, span) in pbi_dax::reference_sites(&expr) {
        let pbi_dax::Reference::Column { table, column } = &reference else {
            continue;
        };
        if !names_eq(table, old) || !names_eq(column, measure) {
            continue;
        }
        let Some(token) = pbi_dax::tokenize(span.text(src))
            .into_iter()
            .find(|t| !t.is_trivia())
        else {
            continue;
        };
        let quoted = match token.kind {
            pbi_dax::TokenKind::Ident => false,
            pbi_dax::TokenKind::QuotedIdent => true,
            _ => continue,
        };
        if let (Some(start), Some(end)) = (
            span.start.checked_add(token.span.start),
            span.start.checked_add(token.span.end),
        ) {
            edits.push((start, end, pbi_dax::rename::quote_table_name(new, !quoted)));
        }
    }
    if edits.is_empty() {
        return Ok(None);
    }
    edits.sort_by_key(|(start, _, _)| *start);
    let mut out = String::with_capacity(src.len());
    let mut at = 0;
    for (start, end, text) in edits {
        if start < at {
            continue;
        }
        out.push_str(src.get(at..start).unwrap_or(""));
        out.push_str(&text);
        at = end;
    }
    out.push_str(src.get(at..).unwrap_or(""));
    Ok((out != src).then_some(out))
}

/// What qualifying a moved measure's own DAX needs to know about the model
/// ([`qualify_home_references`]).
pub(crate) struct HomeTables {
    /// The measure's home table before the move.
    from: String,
    /// The name keys of each table's columns, by table name key.
    columns: HashMap<String, HashSet<String>>,
    /// The name keys of the measures, model and report-level.
    measures: HashSet<String>,
}

impl HomeTables {
    pub(crate) fn new(doc: &Document, from: &str) -> HomeTables {
        let tables = doc.model.iter().flat_map(|m| &m.tables);
        HomeTables {
            from: from.to_owned(),
            columns: tables
                .clone()
                .map(|t| {
                    let columns = t.columns.iter().map(|c| name_key(&c.name)).collect();
                    (name_key(&t.name), columns)
                })
                .collect(),
            measures: tables
                .flat_map(|t| &t.measures)
                .map(|m| name_key(&m.name))
                .chain(
                    doc.reports
                        .iter()
                        .flat_map(|r| &r.measures)
                        .map(|m| name_key(&m.name)),
                )
                .collect(),
        }
    }

    /// Whether table `table` has a column with name key `column`; `None`
    /// for an unknown table.
    fn has_column(&self, table: &str, column: &str) -> Option<bool> {
        self.columns
            .get(&name_key(table))
            .map(|c| c.contains(column))
    }

    /// Whether an unqualified `[column]` (name key) in the argument `at` of
    /// call `name(args)`, which evaluates arguments in a row context, means
    /// the column of the old home table either way: the argument is the
    /// iterated table (outside the row context), or no table the row
    /// context can come from has such a column but the old home table.
    fn row_context_agrees(&self, (name, args, at): Frame<'_>, column: &str) -> bool {
        if at == 0 && !TABLE_NOT_FIRST.contains(&name) {
            return true;
        }
        let mut tables = Vec::new();
        for (_, arg) in args.iter().enumerate().filter(|(i, _)| *i != at) {
            let mut known = true;
            pbi_dax::for_each_expr(arg, |x| match &x.kind {
                ExprKind::VarRef(_) | ExprKind::TableConstructor { .. } => known = false,
                ExprKind::String(s) if name_key(s) == column => known = false,
                ExprKind::Call { name, .. } if NEW_COLUMNS.contains(&name.as_str()) => {
                    known = false;
                }
                _ => {}
            });
            if !known {
                return false;
            }
            tables.extend(pbi_dax::referenced_tables(arg));
        }
        !tables.is_empty()
            && tables
                .iter()
                .all(|t| names_eq(t, &self.from) || self.has_column(t, column) == Some(false))
    }
}

/// Functions that evaluate some arguments in a row context over a table
/// argument (iterators).
const ROW_CONTEXT_FUNCTIONS: &[&str] = &[
    "ADDCOLUMNS",
    "AVERAGEX",
    "CONCATENATEX",
    "COUNTAX",
    "COUNTX",
    "FILTER",
    "FIRSTNONBLANK",
    "FIRSTNONBLANKVALUE",
    "GENERATE",
    "GENERATEALL",
    "GEOMEANX",
    "GROUPBY",
    "INDEX",
    "LASTNONBLANK",
    "LASTNONBLANKVALUE",
    "LINESTX",
    "MAXX",
    "MEDIANX",
    "MINX",
    "OFFSET",
    "PERCENTILEX.EXC",
    "PERCENTILEX.INC",
    "PRODUCTX",
    "RANK",
    "RANKX",
    "ROWNUMBER",
    "SAMPLE",
    "SELECTCOLUMNS",
    "STDEVX.P",
    "STDEVX.S",
    "SUMMARIZE",
    "SUMX",
    "TOPN",
    "TOPNSKIP",
    "VARX.P",
    "VARX.S",
    "WINDOW",
    "XIRR",
    "XNPV",
];

/// Of [`ROW_CONTEXT_FUNCTIONS`], those whose first argument is not the
/// iterated table.
const TABLE_NOT_FIRST: &[&str] = &[
    "INDEX",
    "OFFSET",
    "RANK",
    "ROWNUMBER",
    "SAMPLE",
    "TOPN",
    "TOPNSKIP",
    "WINDOW",
];

/// Table functions whose columns are not those of the tables they name.
const NEW_COLUMNS: &[&str] = &[
    "CALENDAR",
    "CALENDARAUTO",
    "CURRENTGROUP",
    "DATATABLE",
    "DETAILROWS",
    "GENERATESERIES",
    "ROW",
];

/// An enclosing call that evaluates arguments in a row context: its
/// (upper-cased) name, its arguments and the index of the argument holding
/// the expression.
type Frame<'e> = (&'e str, &'e [Expr], usize);

/// Qualifies what a measure's DAX `src` resolves against its home table
/// `home.from`, so that it keeps its meaning in another home table: an
/// unqualified `[Column]` of that table becomes `'Table'[Column]` and
/// `COUNTROWS()` becomes `COUNTROWS('Table')`. A `[Column]` that may name a
/// column of a row context instead (an iterator over another table with
/// such a column, a variable, a generated table) or a measure stays; its
/// name is returned. `None` when nothing changes.
///
/// # Errors
/// The expression does not parse; nothing is rewritten.
pub(crate) fn qualify_home_references(
    src: &str,
    home: &HomeTables,
) -> Result<(Option<String>, Vec<String>), pbi_dax::ParseError> {
    let expr = pbi_dax::parse_expression(src)?;
    let mut q = HomeQualifier {
        home,
        src,
        inserts: Vec::new(),
        left: Vec::new(),
    };
    q.walk(&expr, &mut Vec::new());
    if q.inserts.is_empty() {
        return Ok((None, q.left));
    }
    let table = pbi_dax::rename::quote_table_name(&home.from, true);
    q.inserts.sort_unstable();
    q.inserts.dedup();
    let mut out = String::with_capacity(src.len() + q.inserts.len() * table.len());
    let mut at = 0;
    for insert in q.inserts {
        out.push_str(src.get(at..insert).unwrap_or(""));
        out.push_str(&table);
        at = insert;
    }
    out.push_str(src.get(at..).unwrap_or(""));
    Ok((Some(out), q.left))
}

struct HomeQualifier<'a> {
    home: &'a HomeTables,
    src: &'a str,
    /// Where the table name goes (byte offsets into `src`).
    inserts: Vec<usize>,
    /// The unqualified names left as they are.
    left: Vec<String>,
}

impl HomeQualifier<'_> {
    fn walk<'e>(&mut self, e: &'e Expr, frames: &mut Vec<Frame<'e>>) {
        match &e.kind {
            ExprKind::ColumnRef {
                table: None,
                column,
            } => self.bare(e.span.start, column, frames),
            ExprKind::Call { name, args, .. } => {
                if name == "COUNTROWS" && args.iter().all(|a| matches!(a.kind, ExprKind::Omitted)) {
                    self.countrows(e);
                }
                let iterates = ROW_CONTEXT_FUNCTIONS.contains(&name.as_str());
                for (i, arg) in args.iter().enumerate() {
                    if iterates {
                        frames.push((name.as_str(), args.as_slice(), i));
                    }
                    self.walk(arg, frames);
                    if iterates {
                        frames.pop();
                    }
                }
            }
            _ => {
                for child in e.children() {
                    self.walk(child, frames);
                }
            }
        }
    }

    /// `[column]` at byte offset `at`.
    fn bare(&mut self, at: usize, column: &str, frames: &[Frame<'_>]) {
        let key = name_key(column);
        if self.home.has_column(&self.home.from, &key) != Some(true) {
            return;
        }
        if !self.home.measures.contains(&key)
            && frames
                .iter()
                .all(|f| self.home.row_context_agrees(*f, &key))
        {
            self.inserts.push(at);
        } else if !self.left.iter().any(|l| names_eq(l, column)) {
            self.left.push(column.to_owned());
        }
    }

    /// `COUNTROWS()`: the table goes after the parenthesis.
    fn countrows(&mut self, call: &Expr) {
        let open = pbi_dax::tokenize(call.span.text(self.src))
            .into_iter()
            .find(|t| matches!(t.kind, pbi_dax::TokenKind::LParen));
        if let Some(at) = open.and_then(|t| call.span.start.checked_add(t.span.end)) {
            self.inserts.push(at);
        }
    }
}

/// How rewrites, warnings and dependents name a report-level measure.
pub(crate) fn report_measure_location(table: &str, name: &str, report: &str) -> String {
    format!("report-level measure '{table}'[{name}] of report '{report}'")
}

/// A DAX expression kept outside the document (a session derived column)
/// that [`dax_scan`] searches too.
pub(crate) struct ExtraDax<'a> {
    /// The expression's home table.
    pub table: &'a str,
    pub location: String,
    pub property: &'static str,
    pub text: &'a str,
}

/// One DAX expression of the document, where it lives and its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DaxText {
    /// The expression's home table (`UNASSIGNED` when unknown).
    pub owner: ObjectId,
    pub location: String,
    pub property: String,
    pub text: String,
}

/// What [`dax_scan`] finds.
pub(crate) struct DaxScan {
    /// The expressions that refer to the object, with their text.
    pub references: Vec<DaxText>,
    /// With the home table of the expression they are about (`UNASSIGNED`
    /// for M expressions).
    pub warnings: Vec<(ObjectId, String)>,
    /// Every expression that does not parse.
    pub unparsed: Vec<DaxText>,
}

/// The DAX expressions of `doc` (and `extra`) that refer to table, column or
/// measure `object`, with their texts and home tables; warnings about
/// references that cannot be confirmed (expressions that do not parse,
/// ambiguous unqualified references, M queries naming a table); and every
/// expression that does not parse.
pub(crate) fn dax_scan(
    doc: &Document,
    object: ObjectId,
    extra: &[ExtraDax<'_>],
) -> Result<DaxScan, CommandError> {
    // Any name other than the old one: a reference shows up as a rewrite.
    const PROBE: &str = "\u{e000}";
    let unsupported = |kind| CommandError::Unsupported {
        kind,
        operation: "dependents",
    };
    let mut plan = Plan::new(doc, object, PROBE).map_err(|err| match err {
        CommandError::Unsupported { kind, .. } => unsupported(kind),
        other => other,
    })?;
    if plan.kind == RenameKind::Expression {
        return Err(unsupported(ObjectKind::Expression));
    }
    plan.probe = true;
    let mut out = plan.rewrite(doc)?;
    if let Some(model) = doc.model.as_ref() {
        for e in extra {
            let owner = model.table(e.table).map_or(ObjectId::UNASSIGNED, |t| t.id);
            let mut text = e.text.to_owned();
            plan.text(&mut text, owner, &e.location, e.property, &mut out);
        }
    }
    let references = out
        .rewrites
        .into_iter()
        .zip(out.owners)
        .map(|(r, owner)| DaxText {
            owner,
            location: r.location,
            property: r.property,
            text: r.before,
        })
        .collect();
    Ok(DaxScan {
        references,
        warnings: out.warnings,
        unparsed: out.unparsed,
    })
}

#[derive(Default)]
struct Rewritten {
    items: Vec<Snapshot>,
    rewrites: Vec<DaxRewrite>,
    m_rewrites: Vec<MRewrite>,
    /// The home table of each rewrite.
    owners: Vec<ObjectId>,
    /// With the home table of the expression they are about.
    warnings: Vec<(ObjectId, String)>,
    /// Probe only: the expressions that do not parse.
    unparsed: Vec<DaxText>,
}

/// The DAX a measure keeps in untyped properties: the key and, for an
/// object holding several expressions (a KPI), the member.
const MEASURE_DAX: [(&str, Option<&str>); 5] = [
    ("formatStringDefinition", None),
    ("detailRowsDefinition", None),
    ("kpi", Some("targetExpression")),
    ("kpi", Some("statusExpression")),
    ("kpi", Some("trendExpression")),
];

/// Rewrites with `f` the DAX kept in untyped property `value` (its
/// `member` when given): an expression, an object with an `expression`, or
/// TMSL's list of lines; `true` if it changed.
fn rewrite_prop(
    value: &mut PropValue,
    member: Option<&str>,
    f: &mut dyn FnMut(&mut String) -> bool,
) -> bool {
    match (value, member) {
        (PropValue::Expression(s) | PropValue::Text(s), None) => f(s),
        (PropValue::Object(o), None) => o.expression.as_mut().is_some_and(&mut *f),
        (PropValue::Object(o), Some(member)) => o
            .properties
            .get_mut(member)
            .is_some_and(|v| rewrite_prop(v, None, f)),
        (PropValue::Json(v), member) => rewrite_json(v, member, f),
        (PropValue::List(items), member) => items
            .first_mut()
            .is_some_and(|v| rewrite_prop(v, member, f)),
        _ => false,
    }
}

/// [`rewrite_prop`] on a JSON value (TMSL).
fn rewrite_json(
    value: &mut serde_json::Value,
    member: Option<&str>,
    f: &mut dyn FnMut(&mut String) -> bool,
) -> bool {
    use serde_json::Value;
    match (value, member) {
        (Value::Object(map), Some(member)) => map
            .get_mut(member)
            .is_some_and(|v| !v.is_object() && rewrite_json(v, None, f)),
        (Value::Object(map), None) => map
            .get_mut("expression")
            .is_some_and(|v| !v.is_object() && rewrite_json(v, None, f)),
        (Value::String(s), None) => f(s),
        (Value::Array(lines), None) => {
            let Some(parts) = lines.iter().map(Value::as_str).collect::<Option<Vec<_>>>() else {
                return false;
            };
            let mut text = parts.join("\n");
            if !f(&mut text) {
                return false;
            }
            *lines = text.split('\n').map(|l| Value::String(l.into())).collect();
            true
        }
        _ => false,
    }
}

/// Whether M `src` has an identifier `name` (`name` or `#"name"`; M names
/// are case-sensitive). Text that does not lex is searched as plain text.
fn m_mentions(src: &str, name: &str) -> bool {
    match pbi_m::tokenize(src) {
        Ok(lexed) => lexed.tokens.iter().any(|t| {
            matches!(&t.kind, pbi_m::TokenKind::Identifier(s) | pbi_m::TokenKind::QuotedIdentifier(s) if s == name)
        }),
        Err(_) => src.contains(name),
    }
}

/// Table, column and measure renames between two states of a model,
/// matched by [`ObjectId`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ModelRenames {
    /// `(old, new)` table names.
    pub tables: Vec<(String, String)>,
    /// `(table, old, new)` with the table's new name.
    pub columns: Vec<(String, String, String)>,
    /// `(table, old, new)` with the table's new name.
    pub measures: Vec<(String, String, String)>,
    /// Measures moved to another home table: `(old table, measure, new
    /// table)` with the new names.
    pub moved: Vec<(String, String, String)>,
}

impl ModelRenames {
    pub fn between(old: &Model, new: &Model) -> ModelRenames {
        let mut out = ModelRenames::default();
        let old_tables: HashMap<ObjectId, &pbi_model::Table> = old
            .tables
            .iter()
            .filter(|t| t.id.is_assigned())
            .map(|t| (t.id, t))
            .collect();
        let homes: HashMap<ObjectId, ObjectId> = old
            .tables
            .iter()
            .flat_map(|t| {
                t.measures
                    .iter()
                    .filter(|m| m.id.is_assigned())
                    .map(move |m| (m.id, t.id))
            })
            .collect();
        for table in &new.tables {
            for m in &table.measures {
                if let Some(&home) = homes.get(&m.id)
                    && home != table.id
                    && let Some(from) = new
                        .tables
                        .iter()
                        .find(|t| t.id == home)
                        .or_else(|| old_tables.get(&home).copied())
                {
                    out.moved
                        .push((from.name.clone(), m.name.clone(), table.name.clone()));
                }
            }
            let Some(before) = old_tables.get(&table.id).filter(|_| table.id.is_assigned()) else {
                continue;
            };
            if before.name != table.name {
                out.tables.push((before.name.clone(), table.name.clone()));
            }
            for c in &table.columns {
                if let Some(o) = before
                    .columns
                    .iter()
                    .find(|o| o.id == c.id && c.id.is_assigned())
                    && o.name != c.name
                {
                    out.columns
                        .push((table.name.clone(), o.name.clone(), c.name.clone()));
                }
            }
            for m in &table.measures {
                if let Some(o) = before
                    .measures
                    .iter()
                    .find(|o| o.id == m.id && m.id.is_assigned())
                    && o.name != m.name
                {
                    out.measures
                        .push((table.name.clone(), o.name.clone(), m.name.clone()));
                }
            }
        }
        out
    }

    /// `true` when nothing was renamed.
    pub fn is_empty(&self) -> bool {
        self.tables.is_empty()
            && self.columns.is_empty()
            && self.measures.is_empty()
            && self.moved.is_empty()
    }

    /// The renames of stored tables and columns.
    pub fn storage(&self) -> Vec<StorageRename> {
        let tables = self.tables.iter().map(|(old, new)| StorageRename::Table {
            old: old.clone(),
            new: new.clone(),
        });
        let columns = self
            .columns
            .iter()
            .map(|(table, old, new)| StorageRename::Column {
                table: table.clone(),
                old: old.clone(),
                new: new.clone(),
            });
        tables.chain(columns).collect()
    }

    /// Refuses renames onto the name of a derived column: a column of the
    /// same table, or a measure (DAX could not tell them apart).
    pub fn check_derived(&self, entries: &[DerivedEntry]) -> Result<(), CommandError> {
        let table_of = |e: &DerivedEntry| {
            self.tables
                .iter()
                .find(|(old, _)| names_eq(old, &e.info.table))
                .map_or(e.info.table.clone(), |(_, new)| new.clone())
        };
        let taken = |table: Option<&str>, name: &str| {
            entries.iter().find(|e| {
                names_eq(&e.info.name, name) && table.is_none_or(|t| names_eq(&table_of(e), t))
            })
        };
        let clash = self
            .columns
            .iter()
            .find_map(|(table, _, new)| taken(Some(table), new))
            .or_else(|| {
                self.measures
                    .iter()
                    .find_map(|(_, _, new)| taken(None, new))
            });
        match clash {
            Some(e) => Err(CommandError::Rejected(format!(
                "the name '{}' is already used by the derived column '{}'[{}]",
                e.info.name, e.info.table, e.info.name
            ))),
            None => Ok(()),
        }
    }

    /// Moves derived columns to renamed tables and rewrites their source
    /// columns and DAX. `model` is the new model.
    pub fn apply_to_derived(&self, entries: &mut [DerivedEntry], model: &Model) {
        for entry in entries.iter_mut() {
            if let Some((_, new)) = self
                .tables
                .iter()
                .find(|(old, _)| names_eq(old, &entry.info.table))
            {
                entry.info.table.clone_from(new);
            }
            let table = entry.info.table.clone();
            match &mut entry.column {
                DerivedColumn::People { source_column } => {
                    if let Some((_, _, new)) = self
                        .columns
                        .iter()
                        .find(|(t, old, _)| names_eq(t, &table) && names_eq(old, source_column))
                    {
                        source_column.clone_from(new);
                        entry.info.source_column = Some(new.clone());
                    }
                }
                DerivedColumn::Expression { dax } => {
                    if self.rewrite_dax(dax, &table, model) {
                        entry.info.dax = Some(dax.clone());
                    }
                }
                DerivedColumn::Array(_) => {}
            }
        }
    }

    /// Rewrites the references in `dax`, evaluated on `table`, to every
    /// rename; `true` if it changed.
    pub fn rewrite_dax(&self, dax: &mut String, table: &str, model: &Model) -> bool {
        self.rewrite(dax, table, model, true)
    }

    /// [`rewrite_dax`](Self::rewrite_dax) for the expression of calculated
    /// table `table`, which renames of its own columns leave alone (its
    /// `[Date]` names a column of its own result).
    pub fn rewrite_calculated_table_dax(
        &self,
        dax: &mut String,
        table: &str,
        model: &Model,
    ) -> bool {
        self.rewrite(dax, table, model, false)
    }

    fn rewrite(&self, dax: &mut String, table: &str, model: &Model, own_columns: bool) -> bool {
        let mut changed = false;
        let mut apply = |change: NameChange<'_>| {
            if let Ok(Some(text)) = rename_references(dax, &change) {
                *dax = text;
                changed = true;
            }
        };
        for (old, new) in &self.tables {
            apply(NameChange::Table { old, new });
        }
        for (owner, old, new) in &self.columns {
            if !own_columns && names_eq(owner, table) {
                continue;
            }
            let ambiguous = model
                .tables
                .iter()
                .any(|t| t.measures.iter().any(|m| names_eq(&m.name, old)))
                || (!names_eq(owner, table)
                    && model
                        .tables
                        .iter()
                        .any(|t| !names_eq(&t.name, owner) && t.column(old).is_some()));
            apply(NameChange::Column {
                table: owner,
                old,
                new,
                bare: !ambiguous,
            });
        }
        for (owner, old, new) in &self.measures {
            let ambiguous = model.tables.iter().any(|t| t.column(old).is_some());
            apply(NameChange::Measure {
                table: owner,
                old,
                new,
                bare: !ambiguous,
            });
        }
        for (from, measure, to) in &self.moved {
            if let Ok(Some(text)) = requalify_measure(dax, from, measure, to) {
                *dax = text;
                changed = true;
            }
        }
        changed
    }
}

/// Whether the engine must re-sync with `new` (tables, columns,
/// relationships or roles changed; renames are handled separately).
pub(crate) fn structure_changed(old: &Model, new: &Model) -> bool {
    old.relationships != new.relationships
        || old.roles != new.roles
        || old.tables.len() != new.tables.len()
        || old.tables.iter().zip(&new.tables).any(|(a, b)| {
            a.name != b.name
                || a.columns.len() != b.columns.len()
                || a.columns
                    .iter()
                    .zip(&b.columns)
                    .any(|(x, y)| x.name != y.name)
        })
}

/// Re-keys the per-table refresh results after table renames
/// (simultaneously, so a swap works) and renames their column results.
pub(crate) fn rename_results(map: &mut HashMap<String, TableRefresh>, renames: &ModelRenames) {
    let moved: Vec<(String, TableRefresh)> = renames
        .tables
        .iter()
        .filter_map(|(old, new)| map.remove(&name_key(old)).map(|v| (new.clone(), v)))
        .collect();
    for (new, mut result) in moved {
        result.name.clone_from(&new);
        map.insert(name_key(&new), result);
    }
    for (table, old, new) in &renames.columns {
        if let Some(result) = map.get_mut(&name_key(table)) {
            for c in &mut result.columns {
                if names_eq(&c.name, old) {
                    c.name.clone_from(new);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pbi_model::{Column, DataType, Measure, Table};

    fn doc() -> Document {
        let mut orders = Table::new("Orders");
        orders
            .columns
            .push(Column::data("Line Amount", DataType::Double));
        orders.columns.push(Column::calculated(
            "Big",
            DataType::Boolean,
            "[Line Amount] > 100",
        ));
        orders
            .measures
            .push(Measure::new("Total Sales", "SUM ( Orders[Line Amount] )"));
        orders
            .measures
            .push(Measure::new("Twice", "[Total Sales] * 2"));
        let mut returns = Table::new("Returns");
        returns
            .columns
            .push(Column::data("Line Amount", DataType::Double));
        returns.columns.push(Column::calculated(
            "Ratio",
            DataType::Double,
            "[Line Amount] / [Total Sales]",
        ));
        returns
            .measures
            .push(Measure::new("Broken", "SUM(Orders[Line Amount]"));
        let mut doc = Document {
            model: Some(Model {
                tables: vec![orders, returns],
                ..Model::default()
            }),
            ..Document::default()
        };
        doc.assign_ids();
        doc
    }

    fn id(doc: &Document, f: impl Fn(&Model) -> Option<ObjectId>) -> ObjectId {
        f(doc.model.as_ref().unwrap()).unwrap()
    }

    #[test]
    fn moving_a_measure_requalifies_dax_references() {
        let mut d = doc();
        let model = d.model.as_mut().unwrap();
        model.tables[0].measures.push(Measure::new(
            "Share",
            "DIVIDE ( Orders[Total Sales], 'orders'[Total Sales] ) + [Total Sales]",
        ));
        model.tables[1]
            .measures
            .push(Measure::new("Broken Ref", "SUM(Orders[Total Sales]"));
        d.assign_ids();
        let original = d.clone();
        let measure = id(&d, |m| m.measure("Orders", "Total Sales").map(|x| x.id));
        let returns = id(&d, |m| m.table("Returns").map(|t| t.id));
        let preview = preview_move_measure(&d, measure, returns).unwrap();
        assert_eq!(
            (preview.old_table.as_str(), preview.new_table.as_str()),
            ("Orders", "Returns")
        );
        assert_eq!(preview.rewrites.len(), 1, "{preview:#?}");
        assert!(
            preview
                .warnings
                .iter()
                .any(|w| w.contains("'Returns'[Broken Ref]")),
            "{preview:#?}"
        );
        let applied = MoveMeasureObject {
            measure,
            table: returns,
        }
        .apply(&mut d)
        .unwrap();
        let model = d.model.as_ref().unwrap();
        assert!(model.measure("Orders", "Total Sales").is_none());
        assert_eq!(model.measure("Returns", "Total Sales").unwrap().id, measure);
        assert_eq!(
            model.measure("Orders", "Share").unwrap().expression,
            "DIVIDE ( Returns[Total Sales], 'Returns'[Total Sales] ) + [Total Sales]"
        );
        applied.inverse.apply(&mut d).unwrap();
        assert_eq!(d, original);

        // Moving it to its own table changes nothing.
        let orders = id(&d, |m| m.table("Orders").map(|t| t.id));
        let same = MoveMeasureObject {
            measure,
            table: orders,
        }
        .apply(&mut d)
        .unwrap();
        assert!(same.events.is_empty());
        assert_eq!(d, original);

        let renames = ModelRenames::between(original.model.as_ref().unwrap(), &{
            let mut moved = original.clone();
            MoveMeasure {
                measure,
                table: returns,
                index: None,
            }
            .apply(&mut moved)
            .unwrap();
            moved.model.unwrap()
        });
        assert_eq!(
            renames.moved,
            [("Orders".into(), "Total Sales".into(), "Returns".into())]
        );
        let mut dax = "CALCULATE('Orders'[Total Sales])".to_owned();
        assert!(renames.rewrite_dax(&mut dax, "Orders", original.model.as_ref().unwrap()));
        assert_eq!(dax, "CALCULATE('Returns'[Total Sales])");
    }

    #[test]
    fn requalified_table_names_are_quoted_only_when_needed() {
        let rewrite = |src: &str, new: &str| requalify_measure(src, "Sales", "M", new).unwrap();
        assert_eq!(
            rewrite("Sales[M]", "Web Sales"),
            Some("'Web Sales'[M]".into())
        );
        assert_eq!(rewrite("'Sales'[M]", "Web"), Some("'Web'[M]".into()));
        assert_eq!(
            rewrite("Sales[M] + SALES [M]", "Web"),
            Some("Web[M] + Web [M]".into())
        );
        // Other measures, other tables, strings and comments stay.
        assert_eq!(
            rewrite("Sales[N] + Other[M] + \"Sales[M]\" -- Sales[M]", "Web"),
            None
        );
        assert!(requalify_measure("Sales[M", "Sales", "M", "Web").is_err());
    }

    fn home_tables(from: &str, tables: &[(&str, &[&str])], measures: &[&str]) -> HomeTables {
        HomeTables {
            from: from.into(),
            columns: tables
                .iter()
                .map(|(t, cs)| (name_key(t), cs.iter().map(|c| name_key(c)).collect()))
                .collect(),
            measures: measures.iter().map(|m| name_key(m)).collect(),
        }
    }

    #[test]
    fn a_moved_measure_names_its_old_home_table_where_it_relied_on_it() {
        let home = home_tables(
            "Sales",
            &[
                ("Sales", &["Date", "Qty", "Region", "Both"]),
                ("Date", &["Date", "Year"]),
            ],
            &["Total", "Both"],
        );
        let q = |src: &str| qualify_home_references(src, &home).unwrap();
        let some = |s: &str| Some(s.to_owned());
        assert_eq!(q("MAX([Date])"), (some("MAX(Sales[Date])"), vec![]));
        assert_eq!(
            q("COUNTROWS ( ) + COUNTROWS()"),
            (some("COUNTROWS (Sales ) + COUNTROWS(Sales)"), vec![])
        );
        // Measures, other tables' columns, qualified references, strings
        // and COUNTROWS of a table stay.
        assert_eq!(
            q("[Total] + MAX([Year]) + MAX('Date'[Date]) + COUNTROWS(Sales) & \"[Qty]\""),
            (None, vec![])
        );
        // A row context over the old home table, or over a table without
        // the column, resolves it there either way.
        assert_eq!(
            q("SUMX(FILTER(Sales, [Qty] > 1), [Qty])"),
            (
                some("SUMX(FILTER(Sales, Sales[Qty] > 1), Sales[Qty])"),
                vec![]
            )
        );
        assert_eq!(
            q("SUMX(FILTER('Date', [Year] = MAX([Qty])), 1)"),
            (
                some("SUMX(FILTER('Date', [Year] = MAX(Sales[Qty])), 1)"),
                vec![]
            )
        );
        // A row context that may have the column, or a name that is also
        // a measure, is left as it is and reported.
        assert_eq!(q("SUMX('Date', MAX([Date]))"), (None, vec!["Date".into()]));
        assert_eq!(
            q("VAR t = Sales RETURN SUMX(t, [Qty]) + MAX([Both])"),
            (None, vec!["Qty".into(), "Both".into()])
        );
        assert_eq!(
            q("SUMX(ADDCOLUMNS(Sales, \"Region\", 1), [Region]) + MAX([Qty])"),
            (
                some("SUMX(ADDCOLUMNS(Sales, \"Region\", 1), [Region]) + MAX(Sales[Qty])"),
                vec!["Region".into()]
            )
        );
        assert!(qualify_home_references("MAX([Date]", &home).is_err());

        let home = home_tables("Web Sales", &[("Web Sales", &["Qty"])], &[]);
        assert_eq!(
            qualify_home_references("SUM([qty]) / COUNTROWS()", &home).unwrap(),
            (
                some("SUM('Web Sales'[qty]) / COUNTROWS('Web Sales')"),
                vec![]
            )
        );
    }

    #[test]
    fn moving_a_measure_qualifies_its_own_dax() {
        let mut d = doc();
        let model = d.model.as_mut().unwrap();
        let mut rows = Measure::new("Rows", "COUNTROWS()");
        rows.extra.insert(
            "formatStringDefinition".into(),
            PropValue::Expression("IF(MAX([Line Amount]) > 1, \"0\", \"0.0\")".into()),
        );
        model.tables[0].measures.push(rows);
        model.tables[0]
            .measures
            .push(Measure::new("Peak", "SUMX(Returns, MAX([Line Amount]))"));
        d.assign_ids();
        let original = d.clone();
        let rows = id(&d, |m| m.measure("Orders", "Rows").map(|x| x.id));
        let returns = id(&d, |m| m.table("Returns").map(|t| t.id));
        let preview = preview_move_measure(&d, rows, returns).unwrap();
        assert_eq!(
            preview
                .rewrites
                .iter()
                .map(|r| (r.location.as_str(), r.property.as_str(), r.after.as_str()))
                .collect::<Vec<_>>(),
            [
                ("measure 'Returns'[Rows]", "expression", "COUNTROWS(Orders)"),
                (
                    "measure 'Returns'[Rows]",
                    "formatStringDefinition",
                    "IF(MAX(Orders[Line Amount]) > 1, \"0\", \"0.0\")"
                ),
            ],
            "{preview:#?}"
        );
        assert!(preview.warnings.is_empty(), "{preview:#?}");
        let applied = MoveMeasureObject {
            measure: rows,
            table: returns,
        }
        .apply(&mut d)
        .unwrap();
        let moved = d
            .model
            .as_ref()
            .unwrap()
            .measure("Returns", "Rows")
            .unwrap();
        assert_eq!(moved.expression, "COUNTROWS(Orders)");
        applied.inverse.apply(&mut d).unwrap();
        assert_eq!(d, original);

        // Iterating a table that has the column: left as it is, reported.
        let peak = id(&d, |m| m.measure("Orders", "Peak").map(|x| x.id));
        let preview = preview_move_measure(&d, peak, returns).unwrap();
        assert!(preview.rewrites.is_empty(), "{preview:#?}");
        assert!(
            preview.warnings.iter().any(|w| w
                .contains("measure 'Returns'[Peak] expression: [Line Amount] was not qualified")),
            "{preview:#?}"
        );
    }

    #[test]
    fn column_rename_rewrites_qualified_and_unambiguous_references() {
        let mut d = doc();
        let column = id(&d, |m| m.column("Orders", "Line Amount").map(|c| c.id));
        let preview = preview_rename(&d, column, "Net Amount").unwrap();
        assert_eq!(preview.kind, RenameKind::Column);
        assert_eq!(preview.rewrites.len(), 2, "{preview:#?}");
        // The other table also has [Line Amount]: its bare reference stays.
        assert!(
            preview
                .warnings
                .iter()
                .any(|w| w.contains("'Returns'[Broken]"))
        );
        let original = d.clone();
        let applied = RenameObject {
            object: column,
            new_name: "Net Amount".into(),
        }
        .apply(&mut d)
        .unwrap();
        let model = d.model.as_ref().unwrap();
        assert_eq!(
            model.measure("Orders", "Total Sales").unwrap().expression,
            "SUM ( Orders[Net Amount] )"
        );
        let calc = |t: &str, c: &str| match &model.column(t, c).unwrap().kind {
            ColumnKind::Calculated { expression } => expression.clone(),
            _ => String::new(),
        };
        assert_eq!(calc("Orders", "Big"), "[Net Amount] > 100");
        assert_eq!(calc("Returns", "Ratio"), "[Line Amount] / [Total Sales]");
        applied.inverse.apply(&mut d).unwrap();
        assert_eq!(d, original);
    }

    #[test]
    fn table_and_measure_renames_round_trip() {
        let mut d = doc();
        let original = d.clone();
        let table = id(&d, |m| m.table("Orders").map(|t| t.id));
        let applied = RenameObject {
            object: table,
            new_name: "Sales".into(),
        }
        .apply(&mut d)
        .unwrap();
        let model = d.model.as_ref().unwrap();
        assert_eq!(
            model.measure("Sales", "Total Sales").unwrap().expression,
            "SUM ( Sales[Line Amount] )"
        );
        let redo = applied.inverse.apply(&mut d).unwrap();
        assert_eq!(d, original);
        redo.inverse.apply(&mut d).unwrap();
        assert!(d.model.as_ref().unwrap().table("Sales").is_some());

        let mut d = doc();
        let measure = id(&d, |m| m.measure("Orders", "Total Sales").map(|x| x.id));
        RenameObject {
            object: measure,
            new_name: "Revenue".into(),
        }
        .apply(&mut d)
        .unwrap();
        let model = d.model.as_ref().unwrap();
        assert_eq!(
            model.measure("Orders", "Twice").unwrap().expression,
            "[Revenue] * 2"
        );
        let ratio = &model.column("Returns", "Ratio").unwrap().kind;
        assert!(
            matches!(ratio, ColumnKind::Calculated { expression } if expression == "[Line Amount] / [Revenue]")
        );
    }

    #[test]
    fn renames_rewrite_kpi_and_detail_rows_expressions() {
        use pbi_model::props::RawObject;
        let mut d = doc();
        let model = d.model.as_mut().unwrap();
        let orders = &mut model.tables[0];
        // TMDL and PBIX: a `kpi` object with expression properties.
        let mut kpi = RawObject::default();
        for (key, text) in [
            ("targetExpression", "1000"),
            ("statusExpression", "IF([Total Sales] >= 1000, 1, -1)"),
            ("trendExpression", "SIGN([Total Sales] - [Twice])"),
        ] {
            kpi.properties
                .insert(key.into(), PropValue::Expression(text.into()));
        }
        kpi.properties
            .insert("statusGraphic".into(), "Traffic Light - Single".into());
        let total = &mut orders.measures[0];
        total
            .extra
            .insert("kpi".into(), PropValue::Object(kpi.into()));
        total.extra.insert(
            "detailRowsDefinition".into(),
            PropValue::Expression("SELECTCOLUMNS(Orders, \"Amount\", Orders[Line Amount])".into()),
        );
        // TMSL: JSON, with multi-line expressions as lists of lines.
        orders.measures[1].extra.insert(
            "kpi".into(),
            PropValue::Json(serde_json::json!({
                "targetExpression": ["[Total Sales]", "  * 1.1"],
                "statusGraphic": "Shapes"
            })),
        );
        orders.extra.insert(
            "defaultDetailRowsDefinition".into(),
            PropValue::Json(serde_json::json!({"expression": "Orders[Line Amount]"})),
        );
        let original = d.clone();

        let measure = id(&d, |m| m.measure("Orders", "Total Sales").map(|x| x.id));
        let preview = preview_rename(&d, measure, "Revenue").unwrap();
        let properties: Vec<_> = preview
            .rewrites
            .iter()
            .map(|r| format!("{} {}", r.location, r.property))
            .collect();
        assert_eq!(
            properties,
            [
                "measure 'Orders'[Revenue] kpi.statusExpression",
                "measure 'Orders'[Revenue] kpi.trendExpression",
                "measure 'Orders'[Twice] expression",
                "measure 'Orders'[Twice] kpi.targetExpression",
                "column 'Returns'[Ratio] expression",
            ]
        );
        // Its own KPI goes with the measure; another measure's KPI is a dependent.
        let found = crate::dependents::object_dependents(&d, measure).unwrap();
        let found: Vec<_> = found
            .dependents
            .iter()
            .map(|r| format!("{} {}", r.location, r.property))
            .collect();
        assert!(
            found.contains(&"measure 'Orders'[Twice] kpi.targetExpression".to_owned())
                && !found.iter().any(|f| f.contains("[Total Sales] kpi")),
            "{found:?}"
        );

        let applied = RenameObject {
            object: measure,
            new_name: "Revenue".into(),
        }
        .apply(&mut d)
        .unwrap();
        let column = id(&d, |m| m.column("Orders", "Line Amount").map(|c| c.id));
        let renamed = RenameObject {
            object: column,
            new_name: "Net".into(),
        }
        .apply(&mut d)
        .unwrap();
        let orders = d.model.as_ref().unwrap().table("Orders").unwrap();
        let kpi = orders.measures[0].extra["kpi"].to_json();
        assert_eq!(kpi["statusExpression"], "IF([Revenue] >= 1000, 1, -1)");
        assert_eq!(kpi["trendExpression"], "SIGN([Revenue] - [Twice])");
        assert_eq!(kpi["targetExpression"], "1000");
        assert_eq!(
            orders.measures[0].extra["detailRowsDefinition"],
            PropValue::Expression("SELECTCOLUMNS(Orders, \"Amount\", Orders[Net])".into())
        );
        assert_eq!(
            orders.measures[1].extra["kpi"],
            PropValue::Json(serde_json::json!({
                "targetExpression": ["[Revenue]", "  * 1.1"],
                "statusGraphic": "Shapes"
            }))
        );
        assert_eq!(
            orders.extra["defaultDetailRowsDefinition"],
            PropValue::Json(serde_json::json!({"expression": "Orders[Net]"}))
        );
        renamed.inverse.apply(&mut d).unwrap();
        applied.inverse.apply(&mut d).unwrap();
        assert_eq!(d, original);
    }

    #[test]
    fn renames_rewrite_report_level_measures() {
        let mut d = doc();
        d.reports.push(pbi_model::Report {
            name: "Sales".into(),
            measures: vec![
                pbi_model::ReportMeasure {
                    table: "Orders".into(),
                    name: "Per Line".into(),
                    expression: "DIVIDE([Total Sales], SUM([Line Amount]))".into(),
                    references: vec![pbi_model::MeasureReference {
                        schema: String::new(),
                        table: "Orders".into(),
                        name: "Total Sales".into(),
                    }],
                    ..pbi_model::ReportMeasure::default()
                },
                pbi_model::ReportMeasure {
                    table: "Returns".into(),
                    name: "Returned".into(),
                    expression: "SUM(Orders[Line Amount]) - [Per Line]".into(),
                    ..pbi_model::ReportMeasure::default()
                },
            ],
            ..pbi_model::Report::default()
        });
        d.assign_ids();
        let original = d.clone();
        let location = "report-level measure 'Orders'[Per Line] of report 'Sales'";

        let column = id(&d, |m| m.column("Orders", "Line Amount").map(|c| c.id));
        let preview = preview_rename(&d, column, "Net Amount").unwrap();
        assert!(
            preview
                .rewrites
                .iter()
                .any(|r| r.location == location
                    && r.after == "DIVIDE([Total Sales], SUM([Net Amount]))"),
            "{preview:#?}"
        );
        let applied = RenameObject {
            object: column,
            new_name: "Net Amount".into(),
        }
        .apply(&mut d)
        .unwrap();
        let measures = &d.reports[0].measures;
        assert_eq!(
            measures[0].expression,
            "DIVIDE([Total Sales], SUM([Net Amount]))"
        );
        // Returns has its own [Line Amount]: only the qualified one follows.
        assert_eq!(
            measures[1].expression,
            "SUM(Orders[Net Amount]) - [Per Line]"
        );
        applied.inverse.apply(&mut d).unwrap();
        assert_eq!(d, original);

        let table = id(&d, |m| m.table("Orders").map(|t| t.id));
        RenameObject {
            object: table,
            new_name: "Sales".into(),
        }
        .apply(&mut d)
        .unwrap();
        let measures = &d.reports[0].measures;
        assert_eq!(measures[0].table, "Sales");
        assert_eq!(measures[0].references[0].table, "Sales");
        assert_eq!(
            measures[1].expression,
            "SUM(Sales[Line Amount]) - [Per Line]"
        );

        let mut d = original.clone();
        let measure = id(&d, |m| m.measure("Orders", "Total Sales").map(|x| x.id));
        let applied = RenameObject {
            object: measure,
            new_name: "Revenue".into(),
        }
        .apply(&mut d)
        .unwrap();
        let per_line = &d.reports[0].measures[0];
        assert_eq!(per_line.expression, "DIVIDE([Revenue], SUM([Line Amount]))");
        assert_eq!(per_line.references[0].name, "Revenue");
        applied.inverse.apply(&mut d).unwrap();
        assert_eq!(d, original);
    }

    #[test]
    fn invalid_renames_leave_the_document_unchanged() {
        let mut d = doc();
        let original = d.clone();
        let column = id(&d, |m| m.column("Orders", "Line Amount").map(|c| c.id));
        let err = RenameObject {
            object: column,
            new_name: "Big".into(),
        }
        .apply(&mut d)
        .unwrap_err();
        assert!(matches!(err, CommandError::NameConflict { .. }));
        assert_eq!(d, original);
        assert!(matches!(
            preview_rename(&d, ObjectId(999_999), "X"),
            Err(CommandError::NotFound(_))
        ));
    }

    fn m_doc() -> Document {
        let m_table = |name: &str, source: &str| {
            let mut t = Table::new(name);
            t.columns.push(Column::data("Key", DataType::String));
            t.partitions.push(pbi_model::Partition {
                name: name.to_owned(),
                source: PartitionSource::M {
                    expression: source.to_owned(),
                },
                ..pbi_model::Partition::default()
            });
            t
        };
        let orders = m_table(
            "Orders",
            "let\n    Source = Csv.Document(Files),\n    Clean = fnClean(Source)\nin\n    Clean",
        );
        let summary = m_table(
            "Summary",
            "let\n    Rows = Orders,\n    Count = Table.RowCount(Rows)\nin\n    #table({\"N\"}, {{Count}})",
        );
        let broken = m_table("Broken", "let x = Orders in");
        let mut calc = Table::new("Orders Calc");
        calc.partitions.push(pbi_model::Partition {
            name: "Orders Calc".into(),
            source: PartitionSource::Calculated {
                expression: "Orders".into(),
            },
            ..pbi_model::Partition::default()
        });
        let mut doc = Document {
            model: Some(Model {
                tables: vec![orders, summary, broken, calc],
                expressions: vec![
                    pbi_model::NamedExpression::m(
                        "Files",
                        r#""C:\data" meta [IsParameterQuery=true, Type="Text"]"#,
                    ),
                    pbi_model::NamedExpression::m(
                        "fnClean",
                        "(t as table) as table => Table.Distinct(t)",
                    ),
                    pbi_model::NamedExpression::m("Everything", "fnClean(Orders)"),
                ],
                ..Model::default()
            }),
            ..Document::default()
        };
        doc.assign_ids();
        doc
    }

    fn partition(doc: &Document, table: &str) -> String {
        match &doc.model.as_ref().unwrap().table(table).unwrap().partitions[0].source {
            PartitionSource::M { expression } | PartitionSource::Calculated { expression } => {
                expression.clone()
            }
            _ => String::new(),
        }
    }

    #[test]
    fn query_renames_rewrite_m_references() {
        let mut d = m_doc();
        let original = d.clone();
        let table = id(&d, |m| m.table("Orders").map(|t| t.id));
        let preview = preview_rename(&d, table, "Sales Orders").unwrap();
        assert_eq!(preview.kind, RenameKind::Table);
        let rewritten: Vec<_> = preview
            .m_rewrites
            .iter()
            .map(|r| (r.location.as_str(), r.property.as_str()))
            .collect();
        assert_eq!(
            rewritten,
            [
                ("table 'Summary'", "source"),
                ("expression 'Everything'", "expression")
            ]
        );
        assert_eq!(
            preview.warnings,
            [
                "the M query of table 'Broken' does not parse; references to 'Orders' in it were not rewritten"
            ]
        );
        let applied = RenameObject {
            object: table,
            new_name: "Sales Orders".into(),
        }
        .apply(&mut d)
        .unwrap();
        assert!(partition(&d, "Summary").starts_with("let\n    Rows = #\"Sales Orders\","));
        // DAX in a calculated table follows; the M query of the renamed table
        // and the unparsable one stay as they were.
        assert_eq!(partition(&d, "Orders Calc"), "'Sales Orders'");
        assert_eq!(
            partition(&d, "Sales Orders"),
            partition(&original, "Orders")
        );
        assert_eq!(partition(&d, "Broken"), "let x = Orders in");
        let model = d.model.as_ref().unwrap();
        assert_eq!(
            model.expressions[2].expression,
            "fnClean(#\"Sales Orders\")"
        );
        applied.inverse.apply(&mut d).unwrap();
        assert_eq!(d, original);

        // A shared function: its callers follow, its own text does not
        // change; a case-only rename rewrites too (M is case-sensitive).
        let function = d.model.as_ref().unwrap().expressions[1].id;
        for new_name in ["Clean Key", "FnClean"] {
            let mut d = original.clone();
            RenameObject {
                object: function,
                new_name: new_name.into(),
            }
            .apply(&mut d)
            .unwrap();
            let call = pbi_m::refs::identifier(new_name);
            assert!(partition(&d, "Orders").contains(&format!("Clean = {call}(Source)")));
            let model = d.model.as_ref().unwrap();
            assert_eq!(model.expressions[1].name, new_name);
            assert_eq!(
                model.expressions[1].expression,
                original.model.as_ref().unwrap().expressions[1].expression
            );
            assert_eq!(model.expressions[2].expression, format!("{call}(Orders)"));
        }

        // A calculated table is not a query: M is left alone.
        let mut d = original.clone();
        let calc = id(&d, |m| m.table("Orders Calc").map(|t| t.id));
        let preview = preview_rename(&d, calc, "Orders").unwrap_err();
        assert!(matches!(preview, CommandError::NameConflict { .. }));
        let preview = preview_rename(&d, calc, "Copy").unwrap();
        assert!(preview.m_rewrites.is_empty() && preview.warnings.is_empty());
        RenameObject {
            object: calc,
            new_name: "Copy".into(),
        }
        .apply(&mut d)
        .unwrap();
    }

    #[test]
    fn query_renames_the_m_cannot_follow_are_refused() {
        let mut d = m_doc();
        let original = d.clone();
        let files = d.model.as_ref().unwrap().expressions[0].id;
        let orders = id(&d, |m| m.table("Orders").map(|t| t.id));
        for (object, new_name, message) in [
            (
                files,
                "Clean",
                "cannot rename 'Files' to 'Clean': the M query of table 'Orders' refers to 'Files' where 'Clean' is one of its own steps, parameters or fields",
            ),
            (
                orders,
                "Count",
                "cannot rename 'Orders' to 'Count': the M query of table 'Summary' refers to 'Orders' where 'Count' is one of its own steps, parameters or fields",
            ),
            (
                files,
                "Table.RowCount",
                "cannot rename 'Files' to 'Table.RowCount': M queries would call the library function 'Table.RowCount' instead",
            ),
        ] {
            let err = preview_rename(&d, object, new_name).unwrap_err();
            assert_eq!(
                err.to_string(),
                CommandError::Rejected(message.into()).to_string()
            );
            let err = RenameObject {
                object,
                new_name: new_name.into(),
            }
            .apply(&mut d)
            .unwrap_err();
            assert!(matches!(err, CommandError::Rejected(_)), "{err}");
            assert_eq!(d, original);
        }
        // A step is not in scope in its own initializer, so the reference
        // still means the query, as in Power BI Desktop…
        RenameObject {
            object: files,
            new_name: "Source".into(),
        }
        .apply(&mut d)
        .unwrap();
        assert!(partition(&d, "Orders").contains("Source = Csv.Document(Source)"));
        // …and a step of a query that does not refer to the old name is no
        // obstacle.
        let mut d = original.clone();
        RenameObject {
            object: files,
            new_name: "Count".into(),
        }
        .apply(&mut d)
        .unwrap();
        assert!(partition(&d, "Orders").contains("Csv.Document(Count)"));
        // Finding references is DAX only; a query rename's M warnings are
        // still reported when probing a table.
        assert!(matches!(
            dax_scan(&original, files, &[]),
            Err(CommandError::Unsupported { .. })
        ));
        let scan = dax_scan(&original, orders, &[]).ok().unwrap();
        assert!(
            scan.warnings
                .iter()
                .any(|(_, w)| w == "the M query of table 'Summary' refers to 'Orders'")
        );
    }

    #[test]
    fn model_renames_are_matched_by_id() {
        let before = doc();
        let mut after = before.clone();
        let table = id(&after, |m| m.table("Orders").map(|t| t.id));
        RenameTable {
            table,
            new_name: "Sales".into(),
        }
        .apply(&mut after)
        .unwrap();
        let renames = ModelRenames::between(
            before.model.as_ref().unwrap(),
            after.model.as_ref().unwrap(),
        );
        assert_eq!(renames.tables, [("Orders".to_owned(), "Sales".to_owned())]);
        assert!(renames.columns.is_empty() && renames.measures.is_empty());

        let result = |name: &str| TableRefresh {
            name: name.to_owned(),
            kind: crate::report::RefreshKind::Manual,
            rows: 0,
            duration_ms: 0,
            status: crate::report::TableStatus::Ok,
            columns: Vec::new(),
        };
        let mut map = HashMap::from([
            ("orders".to_owned(), result("Orders")),
            ("sales".to_owned(), result("Sales")),
        ]);
        let swap = ModelRenames {
            tables: vec![
                ("Orders".into(), "Sales".into()),
                ("Sales".into(), "Orders".into()),
            ],
            ..ModelRenames::default()
        };
        rename_results(&mut map, &swap);
        assert_eq!(map["sales"].name, "Sales");
        assert_eq!(map["orders"].name, "Orders");
        assert_eq!(map.len(), 2);
    }
}
