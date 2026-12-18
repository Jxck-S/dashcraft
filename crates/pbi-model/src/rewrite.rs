//! Reference rewriting for renames.
//!
//! [`Rename`] updates every *structured* reference to a renamed table,
//! column, measure, hierarchy or hierarchy level: relationship ends, role
//! table permissions, report field expressions (projections, sorts,
//! filters, conditions), projection `queryRef`/`nativeQueryRef`,
//! semantic-query JSON kept verbatim in `Filter::raw`, visual
//! `objects`/`visualContainerObjects` and `extra` bags (`SourceRef.Entity`,
//! `From[].Entity`, `Column`/`Measure` `Property`, `Hierarchy` and
//! `HierarchyLevel` names, selector `metadata`), the table and measure
//! references of report-level measures, and the grouping metadata of group
//! and bin columns ([`Rename::apply_to_column_metadata`]).
//!
//! DAX and M text that mention the renamed object are rewritten by
//! `pbi-session`, which has the `pbi-dax` and `pbi-m` lexers.

use std::collections::HashMap;

use serde_json::Value;

use crate::ids::ObjectId;
use crate::names::{names_eq, tmdl_name, tmdl_unquote};
use crate::props::{PropValue, PropertyBag, TMDL_EXTENDED_PROPERTY, TMSL_EXTENDED_PROPERTIES};
use crate::query::{Condition, FieldExpr, Filter};
use crate::report::{ReportMeasure, Visual};
use crate::semantic::{Column, ColumnRef, Model, Relationship, Table};

/// The annotation holding a bin's semantic-query design state (Power BI
/// Desktop's New group dialog).
pub(crate) const GROUPING_DESIGN_STATE: &str = "GroupingDesignState";

/// A rename to propagate to references. Matching is case-insensitive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rename {
    Table {
        old: String,
        new: String,
    },
    Column {
        table: String,
        old: String,
        new: String,
    },
    Measure {
        table: String,
        old: String,
        new: String,
    },
    /// Measure `measure` moved from table `old` to table `new` (its home
    /// table); its name is unchanged.
    MeasureTable {
        measure: String,
        old: String,
        new: String,
    },
    /// A user hierarchy of `table` (report `HierarchyLevel` fields).
    Hierarchy {
        table: String,
        old: String,
        new: String,
    },
    /// A level of hierarchy `hierarchy` of `table`.
    Level {
        table: String,
        hierarchy: String,
        old: String,
        new: String,
    },
}

fn set_if_different(slot: &mut String, value: &str) -> bool {
    if slot == value {
        false
    } else {
        value.clone_into(slot);
        true
    }
}

/// A projection's `nativeQueryRef` after its field is renamed from `old` to
/// `new`: the bare field name, or for an aggregated column the default
/// label Power BI gives it (`Sum of Amount` → `Sum of Revenue`). `None` if
/// the label is something else (a name the author chose) or unchanged.
#[must_use]
pub fn renamed_native_query_ref(
    native: &str,
    old: &str,
    new: &str,
    aggregated: bool,
) -> Option<String> {
    let renamed = if aggregated {
        let split = native.len().checked_sub(old.len())?;
        let (head, tail) = (native.get(..split)?, native.get(split..)?);
        if !names_eq(tail, old) || !head.ends_with(" of ") {
            return None;
        }
        format!("{head}{new}")
    } else {
        if !names_eq(native, old) {
            return None;
        }
        new.to_owned()
    };
    (renamed != native).then_some(renamed)
}

/// The table, column, measure, hierarchy and level renames from `old` to
/// `new`, matched by [`ObjectId`], as [`Rename`]s to apply in order,
/// including the measures moved to another home table
/// ([`Rename::MeasureTable`]). Every renamed name goes through a unique
/// placeholder first, so swapped names (`A` ↔ `B`) and a table renamed
/// together with its columns come out right. Empty when nothing was renamed
/// or moved.
#[must_use]
pub fn renames_between(old: &Model, new: &Model) -> Vec<Rename> {
    struct Field<'a> {
        measure: bool,
        table: &'a str,
        old: &'a str,
        new: &'a str,
        /// A moved measure: the new home table's name in `old` (`true`) or,
        /// for a table `old` does not have, in `new` (`false`).
        to: Option<(&'a str, bool)>,
    }
    impl Field<'_> {
        fn rename(&self, table: String, old: String, new: String) -> Rename {
            if self.measure {
                Rename::Measure { table, old, new }
            } else {
                Rename::Column { table, old, new }
            }
        }
    }
    let before: HashMap<ObjectId, &Table> = old
        .tables
        .iter()
        .filter(|t| t.id.is_assigned())
        .map(|t| (t.id, t))
        .collect();
    let old_measures: HashMap<ObjectId, (&Table, &str)> = old
        .tables
        .iter()
        .flat_map(|t| {
            t.measures
                .iter()
                .filter(|m| m.id.is_assigned())
                .map(move |m| (m.id, (t, m.name.as_str())))
        })
        .collect();
    let mut tables: Vec<(&str, &str)> = Vec::new();
    let mut fields: Vec<Field<'_>> = Vec::new();
    // (old table name, old name, new name)
    let mut hierarchies: Vec<(&str, &str, &str)> = Vec::new();
    // (old table name, old hierarchy name, old name, new name)
    let mut levels: Vec<(&str, &str, &str, &str)> = Vec::new();
    for table in new.tables.iter().filter(|t| t.id.is_assigned()) {
        let prev = before.get(&table.id);
        if let Some(prev) = prev {
            if prev.name != table.name {
                tables.push((&prev.name, &table.name));
            }
            for c in table.columns.iter().filter(|c| c.id.is_assigned()) {
                if let Some(o) = prev.columns.iter().find(|o| o.id == c.id)
                    && o.name != c.name
                {
                    fields.push(Field {
                        measure: false,
                        table: &prev.name,
                        old: &o.name,
                        new: &c.name,
                        to: None,
                    });
                }
            }
        }
        for m in table.measures.iter().filter(|m| m.id.is_assigned()) {
            let Some(&(home, name)) = old_measures.get(&m.id) else {
                continue;
            };
            let to = (home.id != table.id).then_some(match prev {
                Some(prev) => (prev.name.as_str(), true),
                None => (table.name.as_str(), false),
            });
            if to.is_some() || name != m.name {
                fields.push(Field {
                    measure: true,
                    table: &home.name,
                    old: name,
                    new: &m.name,
                    to,
                });
            }
        }
        let Some(prev) = prev else {
            continue;
        };
        for h in table.hierarchies.iter().filter(|h| h.id.is_assigned()) {
            let Some(o) = prev.hierarchies.iter().find(|o| o.id == h.id) else {
                continue;
            };
            if o.name != h.name {
                hierarchies.push((&prev.name, &o.name, &h.name));
            }
            for l in h.levels.iter().filter(|l| l.id.is_assigned()) {
                if let Some(ol) = o.levels.iter().find(|ol| ol.id == l.id)
                    && ol.name != l.name
                {
                    levels.push((&prev.name, &o.name, &ol.name, &l.name));
                }
            }
        }
    }
    let slot = |n: usize| format!("\u{1}dashcraft-rename-{n}\u{1}");
    let table_slot = |n: usize| slot(fields.len() + n);
    let hierarchy_slot = |n: usize| slot(fields.len() + tables.len() + n);
    let level_slot = |n: usize| slot(fields.len() + tables.len() + hierarchies.len() + n);
    let table_now = |name: &str| {
        tables
            .iter()
            .position(|(old, _)| *old == name)
            .map_or_else(|| name.to_owned(), table_slot)
    };
    let home_now = |f: &Field<'_>| match f.to {
        Some((name, true)) => table_now(name),
        Some((name, false)) => name.to_owned(),
        None => table_now(f.table),
    };
    let mut out =
        Vec::with_capacity(2 * (tables.len() + fields.len() + hierarchies.len() + levels.len()));
    for (i, (table, hierarchy, old, _)) in levels.iter().enumerate() {
        out.push(Rename::Level {
            table: (*table).to_owned(),
            hierarchy: (*hierarchy).to_owned(),
            old: (*old).to_owned(),
            new: level_slot(i),
        });
    }
    for (i, (table, old, _)) in hierarchies.iter().enumerate() {
        out.push(Rename::Hierarchy {
            table: (*table).to_owned(),
            old: (*old).to_owned(),
            new: hierarchy_slot(i),
        });
    }
    for (i, f) in fields.iter().enumerate() {
        out.push(f.rename(f.table.to_owned(), f.old.to_owned(), slot(i)));
    }
    for (i, (old, _)) in tables.iter().enumerate() {
        out.push(Rename::Table {
            old: (*old).to_owned(),
            new: table_slot(i),
        });
    }
    for (i, f) in fields.iter().enumerate() {
        if f.to.is_some() {
            out.push(Rename::MeasureTable {
                measure: slot(i),
                old: table_now(f.table),
                new: home_now(f),
            });
        }
        out.push(f.rename(home_now(f), slot(i), f.new.to_owned()));
    }
    for (i, (table, _, new)) in hierarchies.iter().enumerate() {
        out.push(Rename::Hierarchy {
            table: table_now(table),
            old: hierarchy_slot(i),
            new: (*new).to_owned(),
        });
    }
    for (i, (table, hierarchy, _, new)) in levels.iter().enumerate() {
        let hierarchy_now = hierarchies
            .iter()
            .find(|(t, o, _)| t == table && o == hierarchy)
            .map_or(*hierarchy, |(_, _, n)| *n);
        out.push(Rename::Level {
            table: table_now(table),
            hierarchy: hierarchy_now.to_owned(),
            old: level_slot(i),
            new: (*new).to_owned(),
        });
    }
    for (i, (_, new)) in tables.iter().enumerate() {
        out.push(Rename::Table {
            old: table_slot(i),
            new: (*new).to_owned(),
        });
    }
    out
}

impl Rename {
    /// Rewrites a field expression. Returns `true` if anything changed.
    pub fn apply_to_field(&self, expr: &mut FieldExpr) -> bool {
        match (self, expr) {
            (
                Rename::Table { old, new },
                FieldExpr::Column { entity, .. }
                | FieldExpr::Measure { entity, .. }
                | FieldExpr::HierarchyLevel { entity, .. },
            ) if names_eq(entity, old) => set_if_different(entity, new),
            (Rename::Column { table, old, new }, FieldExpr::Column { entity, property })
            | (Rename::Measure { table, old, new }, FieldExpr::Measure { entity, property })
                if names_eq(entity, table) && names_eq(property, old) =>
            {
                set_if_different(property, new)
            }
            (
                Rename::MeasureTable { measure, old, new },
                FieldExpr::Measure { entity, property },
            ) if names_eq(entity, old) && names_eq(property, measure) => {
                set_if_different(entity, new)
            }
            (
                Rename::Column { table, old, new },
                FieldExpr::HierarchyLevel {
                    entity,
                    variation: Some(variation),
                    ..
                },
            ) if names_eq(entity, table) && names_eq(&variation.property, old) => {
                set_if_different(&mut variation.property, new)
            }
            (
                Rename::Hierarchy { table, old, new },
                FieldExpr::HierarchyLevel {
                    entity,
                    hierarchy,
                    variation: None,
                    ..
                },
            ) if names_eq(entity, table) && names_eq(hierarchy, old) => {
                set_if_different(hierarchy, new)
            }
            (
                Rename::Level {
                    table,
                    hierarchy: owner,
                    old,
                    new,
                },
                FieldExpr::HierarchyLevel {
                    entity,
                    hierarchy,
                    level,
                    variation: None,
                },
            ) if names_eq(entity, table) && names_eq(hierarchy, owner) && names_eq(level, old) => {
                set_if_different(level, new)
            }
            (_, FieldExpr::Aggregation { expr, .. }) => self.apply_to_field(expr),
            (_, FieldExpr::Unknown(value)) => self.apply_to_json(value),
            _ => false,
        }
    }

    /// Rewrites every field of a condition, including verbatim
    /// `Condition::Unknown` JSON at any depth.
    pub fn apply_to_condition(&self, condition: &mut Condition) -> bool {
        match condition {
            Condition::And(a, b) | Condition::Or(a, b) => {
                let left = self.apply_to_condition(a);
                let right = self.apply_to_condition(b);
                left | right
            }
            Condition::Not(inner) => self.apply_to_condition(inner),
            Condition::Unknown(value) => self.apply_to_json(value),
            other => {
                let mut changed = false;
                other.visit_fields_mut(&mut |f| changed |= self.apply_to_field(f));
                changed
            }
        }
    }

    /// Rewrites a filter's field, condition and raw JSON.
    pub fn apply_to_filter(&self, filter: &mut Filter) -> bool {
        let mut changed = false;
        if let Some(field) = &mut filter.field {
            changed |= self.apply_to_field(field);
        }
        if let Some(condition) = &mut filter.condition {
            changed |= self.apply_to_condition(condition);
        }
        changed |= self.apply_to_json(&mut filter.raw);
        changed
    }

    pub fn apply_to_filters(&self, filters: &mut [Filter]) -> bool {
        filters
            .iter_mut()
            .fold(false, |acc, f| self.apply_to_filter(f) | acc)
    }

    /// Rewrites projections (including `queryRef`/`nativeQueryRef`), sorts,
    /// filters, `objects`, `container_objects` and JSON in `extra`.
    pub fn apply_to_visual(&self, visual: &mut Visual) -> bool {
        let mut changed = false;
        for p in &mut visual.projections {
            let old_property = p.field.property().map(str::to_owned);
            if !self.apply_to_field(&mut p.field) {
                continue;
            }
            changed = true;
            if let Some(query_ref) = self.apply_to_query_ref(&p.query_ref) {
                p.query_ref = query_ref;
            }
            let renames_field = matches!(
                self,
                Rename::Column { .. } | Rename::Measure { .. } | Rename::Level { .. }
            );
            let aggregated = matches!(p.field, FieldExpr::Aggregation { .. });
            if let (true, Some(native), Some(old), Some(new)) = (
                renames_field,
                p.native_query_ref.as_mut(),
                old_property,
                p.field.property(),
            ) && let Some(renamed) = renamed_native_query_ref(native, &old, new, aggregated)
            {
                *native = renamed;
            }
        }
        for s in &mut visual.sort {
            changed |= self.apply_to_field(&mut s.field);
        }
        changed |= self.apply_to_filters(&mut visual.filters);
        changed |= self.apply_to_json(&mut visual.objects);
        changed |= self.apply_to_json(&mut visual.container_objects);
        changed |= self.apply_to_bag(&mut visual.extra);
        changed
    }

    /// Rewrites a relationship end.
    pub fn apply_to_column_ref(&self, column: &mut ColumnRef) -> bool {
        match self {
            Rename::Table { old, new } if names_eq(&column.table, old) => {
                set_if_different(&mut column.table, new)
            }
            Rename::Column { table, old, new }
                if names_eq(&column.table, table) && names_eq(&column.column, old) =>
            {
                set_if_different(&mut column.column, new)
            }
            _ => false,
        }
    }

    pub fn apply_to_relationship(&self, relationship: &mut Relationship) -> bool {
        let from = self.apply_to_column_ref(&mut relationship.from);
        let to = self.apply_to_column_ref(&mut relationship.to);
        from | to
    }

    /// Rewrites the references a column of `table` keeps in its metadata
    /// (table and column renames): the semantic-query JSON of its JSON
    /// extended properties (a group's `GroupingMetadata`) and of its
    /// `GroupingDesignState` annotation, and the columns of its own table
    /// it is grouped by (`relatedColumnDetails`). Changed JSON is written
    /// back compact.
    pub fn apply_to_column_metadata(&self, table: &str, column: &mut Column) -> bool {
        if !matches!(self, Rename::Table { .. } | Rename::Column { .. }) {
            return false;
        }
        let mut changed = false;
        for (key, value) in &mut column.extra {
            if key == TMDL_EXTENDED_PROPERTY {
                changed |= self.apply_to_tmdl_extended_property(value);
            } else if key == TMSL_EXTENDED_PROPERTIES {
                let PropValue::Json(Value::Array(items)) = value else {
                    continue;
                };
                for item in items {
                    match item.get_mut("value") {
                        Some(Value::String(text)) => changed |= self.apply_to_json_text(text),
                        Some(value) => changed |= self.apply_to_metadata_json(value),
                        None => {}
                    }
                }
            } else if key.eq_ignore_ascii_case("relatedColumnDetails")
                && let Rename::Column {
                    table: owner,
                    old,
                    new,
                } = self
                && names_eq(owner, table)
            {
                changed |= rename_group_by(value, old, new);
            }
        }
        for annotation in &mut column.annotations {
            if names_eq(&annotation.name, GROUPING_DESIGN_STATE) {
                changed |= self.apply_to_json_text(&mut annotation.value);
            }
        }
        changed
    }

    fn apply_to_tmdl_extended_property(&self, value: &mut PropValue) -> bool {
        match value {
            PropValue::List(items) => items.iter_mut().fold(false, |acc, v| {
                self.apply_to_tmdl_extended_property(v) | acc
            }),
            PropValue::Object(object) => object
                .expression
                .as_mut()
                .is_some_and(|text| self.apply_to_json_text(text)),
            _ => false,
        }
    }

    /// Rewrites JSON text in place; left alone unless it parses and changes.
    fn apply_to_json_text(&self, text: &mut String) -> bool {
        let Ok(mut value) = serde_json::from_str::<Value>(text) else {
            return false;
        };
        if !self.apply_to_metadata_json(&mut value) {
            return false;
        }
        match serde_json::to_string(&value) {
            Ok(rewritten) => set_if_different(text, &rewritten),
            Err(_) => false,
        }
    }

    /// [`apply_to_json`](Self::apply_to_json) that also resolves the
    /// `Sources: [{Name, Entity}]` aliases of a grouping design state.
    fn apply_to_metadata_json(&self, value: &mut Value) -> bool {
        let mut aliases = HashMap::new();
        if matches!(self, Rename::Column { .. }) {
            collect_aliases_under(value, &["From", "Sources"], &mut aliases);
        }
        self.rewrite_json(value, &aliases)
    }

    /// Rewrites the table of a report-level measure and the measure
    /// references it lists (`references.measures`); its DAX is rewritten by
    /// `pbi-session`.
    pub fn apply_to_report_measure(&self, measure: &mut ReportMeasure) -> bool {
        let mut changed = false;
        if let Rename::Table { old, new } = self
            && names_eq(&measure.table, old)
        {
            changed |= set_if_different(&mut measure.table, new);
        }
        for r in &mut measure.references {
            changed |= match self {
                Rename::Table { old, new } if names_eq(&r.table, old) => {
                    set_if_different(&mut r.table, new)
                }
                Rename::Measure { table, old, new }
                    if r.schema.is_empty()
                        && names_eq(&r.table, table)
                        && names_eq(&r.name, old) =>
                {
                    set_if_different(&mut r.name, new)
                }
                Rename::MeasureTable { measure, old, new }
                    if r.schema.is_empty()
                        && names_eq(&r.table, old)
                        && names_eq(&r.name, measure) =>
                {
                    set_if_different(&mut r.table, new)
                }
                _ => false,
            };
        }
        changed
    }

    pub fn apply_to_report_measures(&self, measures: &mut [ReportMeasure]) -> bool {
        measures
            .iter_mut()
            .fold(false, |acc, m| self.apply_to_report_measure(m) | acc)
    }

    /// Rewrites a `queryRef`-style string (`Table.Field` or
    /// `Func(Table.Field)`). Returns the new string if it changed. Only an
    /// alphanumeric name before the `(` makes a function call, so names with
    /// parentheses (`Orders.Sales (Scaled)`) stay plain fields.
    pub fn apply_to_query_ref(&self, query_ref: &str) -> Option<String> {
        let (prefix, inner, suffix) = match (query_ref.find('('), query_ref.strip_suffix(')')) {
            (Some(open), Some(body))
                if open > 0
                    && open < body.len()
                    && query_ref[..open].chars().all(|c| c.is_ascii_alphanumeric()) =>
            {
                (&query_ref[..=open], &body[open + 1..], ")")
            }
            _ => ("", query_ref, ""),
        };
        let rewritten = match self {
            Rename::Table { old, new } => {
                let head = inner.get(..old.len())?;
                let rest = inner.get(old.len()..)?;
                if !names_eq(head, old) || !rest.starts_with('.') {
                    return None;
                }
                format!("{new}{rest}")
            }
            Rename::Column { table, old, new } | Rename::Measure { table, old, new } => {
                let head = inner.get(..table.len())?;
                let rest = inner.get(table.len()..)?.strip_prefix('.')?;
                if !names_eq(head, table) || !names_eq(rest, old) {
                    return None;
                }
                format!("{head}.{new}")
            }
            Rename::MeasureTable { measure, old, new } => {
                let head = inner.get(..old.len())?;
                let rest = inner.get(old.len()..)?.strip_prefix('.')?;
                if !names_eq(head, old) || !names_eq(rest, measure) {
                    return None;
                }
                format!("{new}.{rest}")
            }
            // `Table.Hierarchy.Level`
            Rename::Hierarchy { table, old, new } => {
                let head = inner.get(..table.len())?;
                let rest = inner.get(table.len()..)?.strip_prefix('.')?;
                let name = rest.get(..old.len())?;
                let tail = rest.get(old.len()..)?;
                if !names_eq(head, table) || !names_eq(name, old) || !tail.starts_with('.') {
                    return None;
                }
                format!("{head}.{new}{tail}")
            }
            Rename::Level {
                table,
                hierarchy,
                old,
                new,
            } => {
                let head = inner.get(..table.len())?;
                let rest = inner.get(table.len()..)?.strip_prefix('.')?;
                let owner = rest.get(..hierarchy.len())?;
                let level = rest.get(hierarchy.len()..)?.strip_prefix('.')?;
                if !names_eq(head, table) || !names_eq(owner, hierarchy) || !names_eq(level, old) {
                    return None;
                }
                format!("{head}.{owner}.{new}")
            }
        };
        let out = format!("{prefix}{rewritten}{suffix}");
        (out != query_ref).then_some(out)
    }

    /// Rewrites semantic-query JSON (PBIR shapes) in place.
    pub fn apply_to_json(&self, value: &mut Value) -> bool {
        if value.is_null() {
            return false;
        }
        let mut aliases = HashMap::new();
        let mut moved = false;
        match self {
            Rename::Table { .. } => {}
            Rename::MeasureTable { measure, old, new } => {
                moved = move_aliased_measures(value, measure, old, new);
            }
            Rename::Column { .. }
            | Rename::Measure { .. }
            | Rename::Hierarchy { .. }
            | Rename::Level { .. } => {
                collect_aliases(value, &mut aliases);
            }
        }
        let rewritten = self.rewrite_json(value, &aliases);
        moved || rewritten
    }

    /// Rewrites JSON values inside a property bag.
    pub fn apply_to_bag(&self, bag: &mut PropertyBag) -> bool {
        bag.values_mut()
            .fold(false, |acc, v| self.apply_to_prop(v) | acc)
    }

    fn apply_to_prop(&self, value: &mut PropValue) -> bool {
        match value {
            PropValue::Json(v) => self.apply_to_json(v),
            PropValue::Object(o) => self.apply_to_bag(&mut o.properties),
            PropValue::List(items) => items
                .iter_mut()
                .fold(false, |acc, v| self.apply_to_prop(v) | acc),
            PropValue::Bool(_) | PropValue::Text(_) | PropValue::Expression(_) => false,
        }
    }

    fn rewrite_json(&self, value: &mut Value, aliases: &HashMap<String, String>) -> bool {
        let mut changed = false;
        match value {
            Value::Object(map) => {
                match self {
                    Rename::Table { old, new } => {
                        if let Some(Value::String(entity)) = map.get_mut("Entity")
                            && names_eq(entity, old)
                        {
                            changed |= set_if_different(entity, new);
                        }
                    }
                    Rename::Column { table, old, new } | Rename::Measure { table, old, new } => {
                        let keys: &[&str] = if matches!(self, Rename::Column { .. }) {
                            &["Column", "PropertyVariationSource"]
                        } else {
                            &["Measure"]
                        };
                        for key in keys {
                            let Some(Value::Object(field)) = map.get_mut(*key) else {
                                continue;
                            };
                            let entity = field
                                .get("Expression")
                                .and_then(|e| resolve_entity(e, aliases));
                            if !entity.is_some_and(|e| names_eq(&e, table)) {
                                continue;
                            }
                            if let Some(Value::String(property)) = field.get_mut("Property")
                                && names_eq(property, old)
                            {
                                changed |= set_if_different(property, new);
                            }
                        }
                    }
                    Rename::MeasureTable { measure, old, new } => {
                        if let Some(Value::Object(field)) = map.get_mut("Measure")
                            && field
                                .get("Property")
                                .and_then(Value::as_str)
                                .is_some_and(|p| names_eq(p, measure))
                            && let Some(Value::String(entity)) = field
                                .get_mut("Expression")
                                .and_then(|e| e.get_mut("SourceRef"))
                                .and_then(|s| s.get_mut("Entity"))
                            && names_eq(entity, old)
                        {
                            changed |= set_if_different(entity, new);
                        }
                    }
                    // `{"Hierarchy": {"Expression": {"SourceRef": …}, "Hierarchy": name}}`
                    Rename::Hierarchy { table, old, new } => {
                        if let Some(Value::Object(h)) = map.get_mut("Hierarchy") {
                            let entity =
                                h.get("Expression").and_then(|e| resolve_entity(e, aliases));
                            if entity.is_some_and(|e| names_eq(&e, table))
                                && let Some(Value::String(name)) = h.get_mut("Hierarchy")
                                && names_eq(name, old)
                            {
                                changed |= set_if_different(name, new);
                            }
                        }
                    }
                    // `{"HierarchyLevel": {"Expression": {"Hierarchy": …}, "Level": name}}`
                    Rename::Level {
                        table,
                        hierarchy,
                        old,
                        new,
                    } => {
                        if let Some(Value::Object(hl)) = map.get_mut("HierarchyLevel") {
                            let owner = hl
                                .get("Expression")
                                .and_then(|e| e.get("Hierarchy"))
                                .is_some_and(|h| {
                                    h.get("Expression")
                                        .and_then(|e| resolve_entity(e, aliases))
                                        .is_some_and(|e| names_eq(&e, table))
                                        && h.get("Hierarchy")
                                            .and_then(Value::as_str)
                                            .is_some_and(|n| names_eq(n, hierarchy))
                                });
                            if owner
                                && let Some(Value::String(level)) = hl.get_mut("Level")
                                && names_eq(level, old)
                            {
                                changed |= set_if_different(level, new);
                            }
                        }
                    }
                }
                for key in ["metadata", "queryRef"] {
                    if let Some(Value::String(s)) = map.get_mut(key)
                        && let Some(rewritten) = self.apply_to_query_ref(s)
                    {
                        *s = rewritten;
                        changed = true;
                    }
                }
                for child in map.values_mut() {
                    changed |= self.rewrite_json(child, aliases);
                }
            }
            Value::Array(items) => {
                for child in items {
                    changed |= self.rewrite_json(child, aliases);
                }
            }
            _ => {}
        }
        changed
    }
}

/// Collects `From: [{Name, Entity}]` aliases anywhere in `value`.
fn collect_aliases(value: &Value, aliases: &mut HashMap<String, String>) {
    collect_aliases_under(value, &["From"], aliases);
}

/// Collects `{Name, Entity}` aliases listed under any of `keys` anywhere in
/// `value`.
fn collect_aliases_under(value: &Value, keys: &[&str], aliases: &mut HashMap<String, String>) {
    match value {
        Value::Object(map) => {
            for key in keys {
                let Some(Value::Array(sources)) = map.get(*key) else {
                    continue;
                };
                for s in sources {
                    if let (Some(Value::String(name)), Some(Value::String(entity))) =
                        (s.get("Name"), s.get("Entity"))
                    {
                        aliases.insert(name.clone(), entity.clone());
                    }
                }
            }
            map.values()
                .for_each(|v| collect_aliases_under(v, keys, aliases));
        }
        Value::Array(items) => items
            .iter()
            .for_each(|v| collect_aliases_under(v, keys, aliases)),
        _ => {}
    }
}

/// Renames `old` to `new` among the columns a `relatedColumnDetails` value
/// groups by: TMDL `groupByColumn: Name` (written quoted when needed) or
/// TMSL `{"groupByColumns": [{"groupingColumn": "Name"}]}`.
fn rename_group_by(value: &mut PropValue, old: &str, new: &str) -> bool {
    match value {
        PropValue::Object(object) => {
            let mut changed = false;
            for (key, v) in &mut object.properties {
                if key.eq_ignore_ascii_case("groupByColumn") {
                    changed |= rename_group_by_name(v, old, new);
                }
            }
            changed
        }
        PropValue::Json(Value::Object(map)) => {
            let Some(Value::Array(items)) = map.get_mut("groupByColumns") else {
                return false;
            };
            let mut changed = false;
            for item in items {
                if let Some(Value::String(name)) = item.get_mut("groupingColumn")
                    && names_eq(name, old)
                {
                    changed |= set_if_different(name, new);
                }
            }
            changed
        }
        PropValue::List(items) => items
            .iter_mut()
            .fold(false, |acc, v| rename_group_by(v, old, new) | acc),
        _ => false,
    }
}

fn rename_group_by_name(value: &mut PropValue, old: &str, new: &str) -> bool {
    let rename = |name: &mut String| {
        names_eq(&tmdl_unquote(name.trim()), old) && set_if_different(name, &tmdl_name(new))
    };
    match value {
        PropValue::List(items) => items
            .iter_mut()
            .fold(false, |acc, v| rename_group_by_name(v, old, new) | acc),
        PropValue::Object(object) => object.name.as_mut().is_some_and(rename),
        PropValue::Text(name)
        | PropValue::Expression(name)
        | PropValue::Json(Value::String(name)) => rename(name),
        _ => false,
    }
}

/// Table name of a `{"SourceRef": {"Entity"|"Source": …}}` expression.
fn resolve_entity(expression: &Value, aliases: &HashMap<String, String>) -> Option<String> {
    let source_ref = expression.get("SourceRef")?;
    if let Some(Value::String(entity)) = source_ref.get("Entity") {
        return Some(entity.clone());
    }
    match source_ref.get("Source") {
        Some(Value::String(alias)) => aliases.get(alias).cloned(),
        _ => None,
    }
}

/// Points the references to measure `measure` that go through a `From`
/// alias of table `old` at table `new`, query by query (each object with a
/// `From` list): the alias's own entity becomes `new` when the measure is
/// all it is used for, else the references use an alias of `new` (an
/// existing one, or one added to the `From` list).
fn move_aliased_measures(value: &mut Value, measure: &str, old: &str, new: &str) -> bool {
    let mut changed = false;
    match value {
        Value::Object(map) => {
            let aliases: Vec<String> = match map.get("From") {
                Some(Value::Array(from)) => from
                    .iter()
                    .filter(|s| {
                        s.get("Entity")
                            .and_then(Value::as_str)
                            .is_some_and(|e| names_eq(e, old))
                    })
                    .filter_map(|s| s.get("Name").and_then(Value::as_str).map(str::to_owned))
                    .collect(),
                _ => Vec::new(),
            };
            for alias in aliases {
                let (mut all, mut moved) = (0usize, 0usize);
                for (key, child) in map.iter() {
                    if key != "From" {
                        count_alias(child, &alias, measure, &mut all, &mut moved);
                    }
                }
                if moved == 0 {
                    continue;
                }
                let Some(Value::Array(from)) = map.get_mut("From") else {
                    continue;
                };
                if moved == all {
                    for source in from.iter_mut() {
                        if source.get("Name").and_then(Value::as_str) == Some(alias.as_str())
                            && let Some(Value::String(entity)) = source.get_mut("Entity")
                        {
                            changed |= set_if_different(entity, new);
                        }
                    }
                    continue;
                }
                let target = alias_of(from, new);
                for (key, child) in map.iter_mut() {
                    if key != "From" {
                        changed |= retarget_alias(child, &alias, measure, &target);
                    }
                }
            }
            for child in map.values_mut() {
                changed |= move_aliased_measures(child, measure, old, new);
            }
        }
        Value::Array(items) => {
            for child in items {
                changed |= move_aliased_measures(child, measure, old, new);
            }
        }
        _ => {}
    }
    changed
}

/// Whether `field` (a `Measure` object) names `measure` through `alias`.
fn is_aliased_measure(field: &Value, alias: &str, measure: &str) -> bool {
    field
        .get("Expression")
        .and_then(|e| e.get("SourceRef"))
        .and_then(|s| s.get("Source"))
        .and_then(Value::as_str)
        == Some(alias)
        && field
            .get("Property")
            .and_then(Value::as_str)
            .is_some_and(|p| names_eq(p, measure))
}

/// Counts the uses of `alias` (`SourceRef.Source`) in `value`: all of them,
/// and those that name measure `measure`.
fn count_alias(value: &Value, alias: &str, measure: &str, all: &mut usize, moved: &mut usize) {
    match value {
        Value::Object(map) => {
            if map
                .get("SourceRef")
                .and_then(|s| s.get("Source"))
                .and_then(Value::as_str)
                == Some(alias)
            {
                *all += 1;
            }
            if map
                .get("Measure")
                .is_some_and(|f| is_aliased_measure(f, alias, measure))
            {
                *moved += 1;
            }
            map.values()
                .for_each(|v| count_alias(v, alias, measure, all, moved));
        }
        Value::Array(items) => items
            .iter()
            .for_each(|v| count_alias(v, alias, measure, all, moved)),
        _ => {}
    }
}

/// The name of a `From` source of table `table`, added (with a free name)
/// when there is none.
fn alias_of(from: &mut Vec<Value>, table: &str) -> String {
    let name_of = |s: &Value| s.get("Name").and_then(Value::as_str).map(str::to_owned);
    if let Some(name) = from
        .iter()
        .filter(|s| {
            s.get("Entity")
                .and_then(Value::as_str)
                .is_some_and(|e| names_eq(e, table))
                && s.get("Type").and_then(Value::as_u64).unwrap_or(0) == 0
        })
        .find_map(name_of)
    {
        return name;
    }
    let taken: Vec<String> = from.iter().filter_map(name_of).collect();
    let base: String = table
        .chars()
        .find(char::is_ascii_alphabetic)
        .map_or_else(|| "t".to_owned(), |c| c.to_ascii_lowercase().to_string());
    let name = std::iter::once(base.clone())
        .chain((1..).map(|n| format!("{base}{n}")))
        .find(|n| !taken.contains(n))
        .unwrap_or(base);
    from.push(serde_json::json!({"Name": name, "Entity": table, "Type": 0}));
    name
}

/// Points the `Measure` fields naming `measure` through `alias` at alias
/// `target`.
fn retarget_alias(value: &mut Value, alias: &str, measure: &str, target: &str) -> bool {
    let mut changed = false;
    match value {
        Value::Object(map) => {
            if let Some(field) = map.get_mut("Measure")
                && is_aliased_measure(field, alias, measure)
                && let Some(Value::String(source)) = field
                    .get_mut("Expression")
                    .and_then(|e| e.get_mut("SourceRef"))
                    .and_then(|s| s.get_mut("Source"))
            {
                changed |= set_if_different(source, target);
            }
            for child in map.values_mut() {
                changed |= retarget_alias(child, alias, measure, target);
            }
        }
        Value::Array(items) => {
            for child in items {
                changed |= retarget_alias(child, alias, measure, target);
            }
        }
        _ => {}
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::AggregationFunction;
    use serde_json::json;

    fn table(old: &str, new: &str) -> Rename {
        Rename::Table {
            old: old.into(),
            new: new.into(),
        }
    }

    fn column(table: &str, old: &str, new: &str) -> Rename {
        Rename::Column {
            table: table.into(),
            old: old.into(),
            new: new.into(),
        }
    }

    #[test]
    fn renames_between_models_follow_ids_through_swaps() {
        use crate::semantic::{Column, Measure};
        let column = |id, name: &str| Column {
            id: ObjectId(id),
            name: name.into(),
            ..Column::default()
        };
        let model = |sales: &str, a: &str, b: &str, total: &str| Model {
            tables: vec![
                Table {
                    id: ObjectId(1),
                    name: sales.into(),
                    columns: vec![column(2, a), column(3, b), column(0, "Unassigned")],
                    measures: vec![Measure {
                        id: ObjectId(4),
                        name: total.into(),
                        ..Measure::default()
                    }],
                    ..Table::default()
                },
                Table {
                    id: ObjectId(5),
                    name: "Dates".into(),
                    columns: vec![column(6, "Region")],
                    ..Table::default()
                },
            ],
            ..Model::default()
        };
        let old = model("Sales", "Region", "Amount", "Total");
        assert!(renames_between(&old, &old).is_empty());
        // The table is renamed, its two columns swap names, the measure is
        // renamed (case only).
        let new = model("Orders", "Amount", "Region", "TOTAL");
        let renames = renames_between(&old, &new);
        let follow = |mut f: FieldExpr| {
            for r in &renames {
                r.apply_to_field(&mut f);
            }
            (
                f.entity().map(str::to_owned),
                f.property().map(str::to_owned),
            )
        };
        let names = |t: &str, p: &str| (Some(t.to_owned()), Some(p.to_owned()));
        assert_eq!(
            follow(FieldExpr::column("Sales", "Region")),
            names("Orders", "Amount")
        );
        assert_eq!(
            follow(FieldExpr::column("sales", "amount")),
            names("Orders", "Region")
        );
        assert_eq!(
            follow(FieldExpr::measure("Sales", "Total")),
            names("Orders", "TOTAL")
        );
        assert_eq!(
            follow(FieldExpr::column("Dates", "Region")),
            names("Dates", "Region")
        );
        // And back (an undo).
        let back = renames_between(&new, &old);
        let mut f = FieldExpr::column("Orders", "Amount");
        for r in &back {
            r.apply_to_field(&mut f);
        }
        assert_eq!((f.entity(), f.property()), (Some("Sales"), Some("Region")));
    }

    #[test]
    fn field_expressions_are_rewritten_case_insensitively() {
        let mut f = FieldExpr::aggregation(
            FieldExpr::column("stores", "Region"),
            AggregationFunction::Sum,
        );
        assert!(table("Stores", "Shops").apply_to_field(&mut f));
        assert_eq!(f.entity(), Some("Shops"));
        assert!(column("SHOPS", "region", "Area").apply_to_field(&mut f));
        assert_eq!(f.property(), Some("Area"));
        // A measure rename does not touch columns with the same name.
        let mut c = FieldExpr::column("Shops", "Area");
        let measure = Rename::Measure {
            table: "Shops".into(),
            old: "Area".into(),
            new: "X".into(),
        };
        assert!(!measure.apply_to_field(&mut c));
        // Renaming to the identical name reports no change.
        assert!(!table("Shops", "Shops").apply_to_field(&mut c));
    }

    #[test]
    fn query_refs_are_rewritten() {
        let r = table("Web Sessions", "Sessions");
        assert_eq!(
            r.apply_to_query_ref("Web Sessions.Device").as_deref(),
            Some("Sessions.Device")
        );
        assert_eq!(
            r.apply_to_query_ref("CountNonNull(web sessions.Device)")
                .as_deref(),
            Some("CountNonNull(Sessions.Device)")
        );
        assert_eq!(r.apply_to_query_ref("Web Sessionsx.Device"), None);
        // Field names ending in a parenthesis are not function calls.
        let orders = table("Orders", "Sales Orders");
        assert_eq!(
            orders
                .apply_to_query_ref("Orders.Sales (Scaled)")
                .as_deref(),
            Some("Sales Orders.Sales (Scaled)")
        );
        assert_eq!(
            orders
                .apply_to_query_ref("Sum(Orders.Amount (USD))")
                .as_deref(),
            Some("Sum(Sales Orders.Amount (USD))")
        );
        assert_eq!(
            column("Orders", "Sales (Scaled)", "Scaled")
                .apply_to_query_ref("Orders.Sales (Scaled)")
                .as_deref(),
            Some("Orders.Scaled")
        );
        let c = column("Stores", "Region", "Area");
        assert_eq!(
            c.apply_to_query_ref("Stores.Region").as_deref(),
            Some("Stores.Area")
        );
        assert_eq!(c.apply_to_query_ref("Stores.Region2"), None);
        assert_eq!(c.apply_to_query_ref("Ä"), None);
    }

    #[test]
    fn native_query_refs_follow_the_field_name() {
        let native =
            |n: &str, aggregated| renamed_native_query_ref(n, "Amount", "Revenue", aggregated);
        assert_eq!(native("amount", false).as_deref(), Some("Revenue"));
        assert_eq!(
            native("Sum of Amount", true).as_deref(),
            Some("Sum of Revenue")
        );
        assert_eq!(
            native("Count of amount", true).as_deref(),
            Some("Count of Revenue")
        );
        // Labels the author chose are kept.
        assert_eq!(native("Sales", false), None);
        assert_eq!(native("Total Amount", true), None);
        assert_eq!(native("Sum of Amount", false), None);
        assert_eq!(native("Amount", true), None);
        assert_eq!(native("Ä", true), None);
        assert_eq!(
            renamed_native_query_ref("Revenue", "revenue", "Revenue", false),
            None
        );
    }

    #[test]
    fn semantic_query_json_is_rewritten_through_aliases() {
        let mut filter = json!({
            "Version": 2,
            "From": [{"Name": "s", "Entity": "Stores", "Type": 0}],
            "Where": [{"Condition": {"In": {
                "Expressions": [{"Column": {"Expression": {"SourceRef": {"Source": "s"}}, "Property": "Region"}}],
                "Values": [[{"Literal": {"Value": "'West'"}}]]
            }}}]
        });
        let original = filter.clone();
        assert!(column("Stores", "Region", "Area").apply_to_json(&mut filter));
        assert_eq!(
            filter["Where"][0]["Condition"]["In"]["Expressions"][0]["Column"]["Property"],
            "Area"
        );
        assert!(table("Stores", "Shops").apply_to_json(&mut filter));
        assert_eq!(filter["From"][0]["Entity"], "Shops");
        // Literal values are never touched.
        assert_eq!(
            filter["Where"][0]["Condition"]["In"]["Values"],
            original["Where"][0]["Condition"]["In"]["Values"]
        );

        let mut selector = json!({"selector": {"metadata": "Stores.Region"}});
        assert!(column("Stores", "Region", "Area").apply_to_json(&mut selector));
        assert_eq!(selector["selector"]["metadata"], "Stores.Area");
        assert!(!column("Other", "Area", "X").apply_to_json(&mut selector));
    }

    #[test]
    fn moved_measures_follow_to_their_new_table() {
        let moved = Rename::MeasureTable {
            measure: "Total".into(),
            old: "Sales".into(),
            new: "Metrics".into(),
        };
        let mut f = FieldExpr::measure("sales", "TOTAL");
        assert!(moved.apply_to_field(&mut f));
        assert_eq!((f.entity(), f.property()), (Some("Metrics"), Some("TOTAL")));
        // Other measures of the table and same-named columns stay.
        let mut other = FieldExpr::measure("Sales", "Count");
        let mut column = FieldExpr::column("Sales", "Total");
        assert!(!moved.apply_to_field(&mut other));
        assert!(!moved.apply_to_field(&mut column));
        assert_eq!(
            moved.apply_to_query_ref("Sales.Total").as_deref(),
            Some("Metrics.Total")
        );
        assert_eq!(moved.apply_to_query_ref("Sales.Count"), None);

        // An alias only the measure uses now names the new table; an alias
        // shared with a column keeps its table and the measure gets one of
        // its own.
        let mut only = json!({
            "From": [{"Name": "s", "Entity": "Sales", "Type": 0}],
            "Where": [{"Condition": {"Comparison": {"Left": {"Measure": {
                "Expression": {"SourceRef": {"Source": "s"}}, "Property": "Total"}}}}}]
        });
        assert!(moved.apply_to_json(&mut only));
        assert_eq!(
            only["From"],
            json!([{"Name": "s", "Entity": "Metrics", "Type": 0}])
        );
        let measure = || json!({"Measure": {"Expression": {"SourceRef": {"Source": "s"}}, "Property": "Total"}});
        let mut shared = json!({
            "From": [
                {"Name": "s", "Entity": "Sales", "Type": 0},
                {"Name": "m", "Entity": "Stores", "Type": 0}
            ],
            "Select": [
                {"Column": {"Expression": {"SourceRef": {"Source": "s"}}, "Property": "Amount"}},
                measure()
            ],
            "OrderBy": [{"Expression": measure()}]
        });
        assert!(moved.apply_to_json(&mut shared));
        assert_eq!(
            shared["From"][2],
            json!({"Name": "m1", "Entity": "Metrics", "Type": 0})
        );
        assert_eq!(shared["From"][0]["Entity"], "Sales");
        assert_eq!(
            shared["Select"][0]["Column"]["Expression"]["SourceRef"]["Source"],
            "s"
        );
        for m in [&shared["Select"][1], &shared["OrderBy"][0]["Expression"]] {
            assert_eq!(m["Measure"]["Expression"]["SourceRef"]["Source"], "m1");
        }
        // Entity references and selector metadata.
        let mut visual = json!({
            "field": {"Measure": {"Expression": {"SourceRef": {"Entity": "Sales"}}, "Property": "Total"}},
            "queryRef": "Sales.Total",
            "selector": {"metadata": "Sales.Total"}
        });
        assert!(moved.apply_to_json(&mut visual));
        assert_eq!(
            visual["field"]["Measure"]["Expression"]["SourceRef"]["Entity"],
            "Metrics"
        );
        assert_eq!(visual["queryRef"], "Metrics.Total");
        assert_eq!(visual["selector"]["metadata"], "Metrics.Total");
        assert!(!moved.apply_to_json(&mut visual));

        let mut report_measure = ReportMeasure {
            table: "Sales".into(),
            name: "Share".into(),
            expression: "[Total] / 2".into(),
            references: vec![crate::report::MeasureReference {
                schema: String::new(),
                table: "Sales".into(),
                name: "Total".into(),
            }],
            ..ReportMeasure::default()
        };
        assert!(moved.apply_to_report_measure(&mut report_measure));
        assert_eq!(report_measure.table, "Sales");
        assert_eq!(report_measure.references[0].table, "Metrics");
    }

    #[test]
    fn renames_between_models_follow_moved_measures() {
        use crate::semantic::Measure;
        let measure = |id, name: &str| Measure {
            id: ObjectId(id),
            name: name.into(),
            ..Measure::default()
        };
        let table = |id, name: &str, measures| Table {
            id: ObjectId(id),
            name: name.into(),
            measures,
            ..Table::default()
        };
        let old = Model {
            tables: vec![
                table(1, "Sales", vec![measure(2, "Total"), measure(3, "Count")]),
                table(4, "Stores", vec![]),
            ],
            ..Model::default()
        };
        // Total moves to Stores, which is renamed; Count moves to a new
        // table and is renamed.
        let new = Model {
            tables: vec![
                table(1, "Sales", vec![]),
                table(4, "Shops", vec![measure(2, "Total")]),
                table(5, "Metrics", vec![measure(3, "Rows")]),
            ],
            ..Model::default()
        };
        let renames = renames_between(&old, &new);
        let follow = |mut f: FieldExpr| {
            for r in &renames {
                r.apply_to_field(&mut f);
            }
            (
                f.entity().map(str::to_owned),
                f.property().map(str::to_owned),
            )
        };
        let names = |t: &str, p: &str| (Some(t.to_owned()), Some(p.to_owned()));
        assert_eq!(
            follow(FieldExpr::measure("Sales", "Total")),
            names("Shops", "Total")
        );
        assert_eq!(
            follow(FieldExpr::measure("Sales", "Count")),
            names("Metrics", "Rows")
        );
        let back = renames_between(&new, &old);
        let mut f = FieldExpr::measure("Shops", "Total");
        for r in &back {
            r.apply_to_field(&mut f);
        }
        assert_eq!((f.entity(), f.property()), (Some("Sales"), Some("Total")));
    }

    #[test]
    fn relationship_ends_are_rewritten() {
        let mut r = Relationship::new(
            "r",
            ColumnRef::new("Orders", "Store ID"),
            ColumnRef::new("Stores", "Store ID"),
        );
        assert!(column("orders", "store id", "Key").apply_to_relationship(&mut r));
        assert_eq!(r.from, ColumnRef::new("Orders", "Key"));
        assert_eq!(r.to, ColumnRef::new("Stores", "Store ID"));
        assert!(table("Stores", "Shops").apply_to_relationship(&mut r));
        assert_eq!(r.to.table, "Shops");
    }

    #[test]
    fn grouping_metadata_of_tmsl_columns_is_rewritten() {
        use crate::props::Annotation;
        let mut c = Column::data("G", crate::semantic::DataType::String);
        let grouped = json!([{"Column": {"Expression": {"SourceRef": {"Entity": "Orders"}},
            "Property": "Store ID"}}]);
        c.extra.insert(
            TMSL_EXTENDED_PROPERTIES.into(),
            PropValue::Json(json!([{"type": "json", "name": "GroupingMetadata",
                "value": {"version": 0, "groupedColumns": grouped}}])),
        );
        c.extra.insert(
            "relatedColumnDetails".into(),
            PropValue::Json(json!({"groupByColumns": [{"groupingColumn": "Store ID"}]})),
        );
        c.annotations.push(Annotation::new(
            GROUPING_DESIGN_STATE,
            r#"{"Sources":[{"Name":"o","Entity":"Orders"}],"GroupedColumns":[{"Column":{"Expression":{"SourceRef":{"Source":"o"}},"Property":"Store ID"}}]}"#,
        ));
        assert!(column("orders", "store id", "Key").apply_to_column_metadata("Orders", &mut c));
        assert!(table("Orders", "Sales").apply_to_column_metadata("Sales", &mut c));
        assert_eq!(
            c.extra[TMSL_EXTENDED_PROPERTIES],
            PropValue::Json(json!([{"type": "json", "name": "GroupingMetadata",
                "value": {"version": 0, "groupedColumns": [{"Column": {"Expression":
                    {"SourceRef": {"Entity": "Sales"}}, "Property": "Key"}}]}}]))
        );
        assert_eq!(
            c.extra["relatedColumnDetails"],
            PropValue::Json(json!({"groupByColumns": [{"groupingColumn": "Key"}]}))
        );
        assert_eq!(
            c.annotations[0].value,
            r#"{"Sources":[{"Name":"o","Entity":"Sales"}],"GroupedColumns":[{"Column":{"Expression":{"SourceRef":{"Source":"o"}},"Property":"Key"}}]}"#
        );
        assert!(!column("Sales", "Other", "X").apply_to_column_metadata("Sales", &mut c));
    }

    fn hierarchy(table: &str, old: &str, new: &str) -> Rename {
        Rename::Hierarchy {
            table: table.into(),
            old: old.into(),
            new: new.into(),
        }
    }

    fn level(table: &str, hierarchy: &str, old: &str, new: &str) -> Rename {
        Rename::Level {
            table: table.into(),
            hierarchy: hierarchy.into(),
            old: old.into(),
            new: new.into(),
        }
    }

    fn level_field(entity: &str, hierarchy: &str, level: &str) -> FieldExpr {
        FieldExpr::HierarchyLevel {
            entity: entity.into(),
            hierarchy: hierarchy.into(),
            level: level.into(),
            variation: None,
        }
    }

    #[test]
    fn hierarchy_and_level_renames_rewrite_fields_and_query_refs() {
        let mut f = level_field("products", "Product Hierarchy", "Category");
        assert!(hierarchy("Products", "product hierarchy", "Catalog").apply_to_field(&mut f));
        assert!(level("Products", "CATALOG", "category", "Group").apply_to_field(&mut f));
        assert_eq!(f, level_field("products", "Catalog", "Group"));
        // Another table's hierarchy, another hierarchy's level and a column
        // with the hierarchy's name are not touched.
        assert!(!hierarchy("Stores", "Catalog", "X").apply_to_field(&mut f));
        assert!(!level("Products", "Other", "Group", "X").apply_to_field(&mut f));
        let mut c = FieldExpr::column("Products", "Catalog");
        assert!(!hierarchy("Products", "Catalog", "X").apply_to_field(&mut c));
        // Auto date/time hierarchies hang off a column variation.
        let mut variation = FieldExpr::HierarchyLevel {
            entity: "Sales".into(),
            hierarchy: "Date Hierarchy".into(),
            level: "Year".into(),
            variation: Some(crate::query::PropertyVariation {
                name: "Variation".into(),
                property: "OrderDate".into(),
            }),
        };
        assert!(!hierarchy("Sales", "Date Hierarchy", "X").apply_to_field(&mut variation));
        assert!(!level("Sales", "Date Hierarchy", "Year", "X").apply_to_field(&mut variation));

        let h = hierarchy("Products", "Product Hierarchy", "Catalog");
        assert_eq!(
            h.apply_to_query_ref("Products.Product Hierarchy.Category")
                .as_deref(),
            Some("Products.Catalog.Category")
        );
        assert_eq!(h.apply_to_query_ref("Products.Product Hierarchy"), None);
        assert_eq!(h.apply_to_query_ref("Products.Product Hierarchyx.A"), None);
        let l = level("Products", "Product Hierarchy", "Category", "Group");
        assert_eq!(
            l.apply_to_query_ref("Products.product hierarchy.category")
                .as_deref(),
            Some("Products.product hierarchy.Group")
        );
        assert_eq!(l.apply_to_query_ref("Products.Category"), None);
    }

    #[test]
    fn hierarchy_level_json_and_projection_labels_are_rewritten() {
        let field = || {
            json!({"HierarchyLevel": {
                "Expression": {"Hierarchy": {
                    "Expression": {"SourceRef": {"Source": "p"}},
                    "Hierarchy": "Product Hierarchy"
                }},
                "Level": "Category"
            }})
        };
        let mut query = json!({
            "From": [{"Name": "p", "Entity": "Products", "Type": 0}],
            "Select": [field()]
        });
        assert!(
            level("Products", "Product Hierarchy", "Category", "Group").apply_to_json(&mut query)
        );
        assert!(hierarchy("Products", "Product Hierarchy", "Catalog").apply_to_json(&mut query));
        let level_json = &query["Select"][0]["HierarchyLevel"];
        assert_eq!(level_json["Level"], "Group");
        assert_eq!(
            level_json["Expression"]["Hierarchy"]["Hierarchy"],
            "Catalog"
        );
        // A hierarchy of another table keeps its name.
        let mut other = json!({"From": [{"Name": "p", "Entity": "Stores"}], "Select": [field()]});
        assert!(!hierarchy("Products", "Product Hierarchy", "X").apply_to_json(&mut other));

        let mut visual = Visual {
            projections: vec![crate::report::Projection {
                role: "Rows".into(),
                field: level_field("Products", "Product Hierarchy", "Category"),
                query_ref: "Products.Product Hierarchy.Category".into(),
                native_query_ref: Some("Category".into()),
                ..crate::report::Projection::default()
            }],
            ..Visual::default()
        };
        assert!(
            level("Products", "Product Hierarchy", "Category", "Group")
                .apply_to_visual(&mut visual)
        );
        assert!(hierarchy("Products", "Product Hierarchy", "Catalog").apply_to_visual(&mut visual));
        let p = &visual.projections[0];
        assert_eq!(p.query_ref, "Products.Catalog.Group");
        assert_eq!(p.native_query_ref.as_deref(), Some("Group"));
    }

    #[test]
    fn renames_between_models_include_hierarchies_and_levels() {
        use crate::semantic::{Hierarchy, Level};
        let model = |table: &str, name: &str, a: &str, b: &str| Model {
            tables: vec![Table {
                id: ObjectId(1),
                name: table.into(),
                hierarchies: vec![Hierarchy {
                    id: ObjectId(2),
                    name: name.into(),
                    levels: vec![
                        Level {
                            id: ObjectId(3),
                            name: a.into(),
                            ..Level::default()
                        },
                        Level {
                            id: ObjectId(4),
                            name: b.into(),
                            ..Level::default()
                        },
                    ],
                    ..Hierarchy::default()
                }],
                ..Table::default()
            }],
            ..Model::default()
        };
        let old = model("Products", "Product Hierarchy", "Category", "Subcategory");
        assert!(renames_between(&old, &old).is_empty());
        // Table and hierarchy renamed, the two levels swap names.
        let new = model("Catalog", "Groups", "Subcategory", "Category");
        let follow = |renames: &[Rename], mut f: FieldExpr| {
            for r in renames {
                r.apply_to_field(&mut f);
            }
            f
        };
        let renames = renames_between(&old, &new);
        assert_eq!(
            follow(
                &renames,
                level_field("Products", "Product Hierarchy", "Category")
            ),
            level_field("Catalog", "Groups", "Subcategory")
        );
        assert_eq!(
            follow(
                &renames,
                level_field("Products", "Product Hierarchy", "Subcategory")
            ),
            level_field("Catalog", "Groups", "Category")
        );
        let back = renames_between(&new, &old);
        assert_eq!(
            follow(&back, level_field("Catalog", "Groups", "Subcategory")),
            level_field("Products", "Product Hierarchy", "Category")
        );
    }
}
