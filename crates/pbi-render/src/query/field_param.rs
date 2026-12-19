//! Field parameters in visual queries: a projection that uses a field
//! parameter queries the fields the parameter currently selects.
//!
//! A field parameter is a calculated table whose display column is grouped
//! by (`relatedColumnDetails`) a fields column holding `NAMEOF` texts
//! (`'Orders'[Total Sales]`), sorted by an order column (see
//! `pbi_core::field_parameter`). A visual uses one in two shapes:
//!
//! - **Desktop's shape**: the role keeps the fields resolved when the report
//!   was saved, and `queryState.<role>.fieldParameters` holds
//!   `{"parameterExpr": <the display column>, "index": i, "length": n}`: the
//!   role's projections `i..i+n` come from the parameter.
//! - **A projection of the display (or fields) column** itself, in any
//!   visual but a slicer.
//!
//! Either way the projections are replaced by the parameter's rows visible
//! in the visual's filter context (a slicer selection, a filter on the
//! parameter), in the order column's order: nothing selected means every
//! field. Each field keeps the parameter's display name as its label, and
//! the first replaced projection's `active` flag. Slicers are never
//! expanded: a slicer on the display column lists the parameter's rows.
//! When the parameter cannot be read, or a field is not in the model, the
//! projection is left as it is (or the field skipped) with a warning; so is
//! a `fieldParameters` entry whose `index` is past the role's projections
//! (a `length` past them is cut to the role's end). The expanded visual
//! has no `fieldParameters` entries left, so expanding it again changes
//! nothing.

use std::collections::HashMap;

use pbi_dax::{ExprKind, parse_expression};
use pbi_engine::{FilterContext, Value};
use pbi_model::names::names_eq;
use pbi_model::{
    FieldExpr, Model, Projection, Table, TableKind, Visual, dax_column_ref, dax_table_ref,
};

use crate::dataview::{QueryWarning, WarningScope};

use super::plan::{Shape, shape_of};
use super::{QueryEnv, QueryLimits};

/// The columns of a field-parameter table.
struct Columns {
    table: String,
    display: String,
    fields: String,
    order: Option<String>,
}

/// `table`'s field-parameter columns, if it is one: a calculated table
/// with a column grouped by another column of the table.
fn parameter_columns(table: &Table) -> Option<Columns> {
    if table.kind() != TableKind::CalculatedTable {
        return None;
    }
    let (display, fields) = table.columns.iter().find_map(|c| {
        let by = c.group_by_columns();
        let [by] = by.as_slice() else {
            return None;
        };
        let fields = table.column(by)?;
        (!names_eq(&fields.name, &c.name)).then_some((c, fields))
    })?;
    let order = display
        .sort_by_column
        .as_deref()
        .and_then(|n| table.column(n))
        .filter(|c| !names_eq(&c.name, &display.name) && !names_eq(&c.name, &fields.name))
        .map(|c| c.name.clone());
    Some(Columns {
        table: table.name.clone(),
        display: display.name.clone(),
        fields: fields.name.clone(),
        order,
    })
}

/// The field parameter whose display or fields column is `table[column]`.
fn parameter_of(model: &Model, table: &str, column: &str) -> Option<Columns> {
    let cols = parameter_columns(model.table(table)?)?;
    (names_eq(&cols.display, column) || names_eq(&cols.fields, column)).then_some(cols)
}

/// One `fieldParameters` entry, or a projection of a parameter column.
struct Use {
    role: String,
    /// The role's projections `index..end` come from the parameter.
    index: usize,
    end: usize,
    table: String,
}

impl Use {
    fn covers(&self, role: &str, index: usize) -> bool {
        self.role == role && (self.index..self.end).contains(&index)
    }
}

/// The `extra` key of a role's `fieldParameters` entries.
fn entries_key(role: &str) -> String {
    format!("queryState.{role}.fieldParameters")
}

/// Removes every role's `fieldParameters` entries from `visual`: after its
/// projections are expanded or moved to other roles (the data table), the
/// entries' positions no longer match them.
pub(crate) fn strip_entries(visual: &mut Visual) {
    visual
        .extra
        .retain(|k, _| !(k.starts_with("queryState.") && k.ends_with(".fieldParameters")));
}

/// `parameterExpr` → `(entity, property)` of its column.
fn parameter_expr(value: &serde_json::Value) -> Option<(String, String)> {
    let column = value.get("Column")?;
    let entity = column
        .get("Expression")?
        .get("SourceRef")?
        .get("Entity")?
        .as_str()?;
    let property = column.get("Property")?.as_str()?;
    Some((entity.to_owned(), property.to_owned()))
}

/// The visual's field-parameter uses, and a warning per `fieldParameters`
/// entry whose range is outside the role's projections.
fn uses(model: &Model, visual: &Visual) -> (Vec<Use>, Vec<QueryWarning>) {
    let mut out: Vec<Use> = Vec::new();
    let mut warnings = Vec::new();
    for role in visual.roles() {
        let count = visual.projections_for(role).count();
        let entries = visual
            .extra
            .get(&entries_key(role))
            .map(pbi_model::PropValue::to_json)
            .unwrap_or_default();
        for entry in entries.as_array().into_iter().flatten() {
            let Some((entity, property)) = entry.get("parameterExpr").and_then(parameter_expr)
            else {
                continue;
            };
            let Some(cols) = parameter_of(model, &entity, &property) else {
                continue;
            };
            let number = |k: &str| {
                entry
                    .get(k)
                    .and_then(serde_json::Value::as_u64)
                    .and_then(|n| usize::try_from(n).ok())
            };
            let index = number("index").unwrap_or(0);
            let length = number("length").unwrap_or(1);
            let end = index.checked_add(length).map(|end| end.min(count));
            let Some(end) = end.filter(|&end| index < end) else {
                warnings.push(
                    QueryWarning::new(
                        WarningScope::Visual,
                        format!(
                            "field parameter '{}' not applied: its position in {role} is outside the role's {count} field(s)",
                            cols.table
                        ),
                    )
                    .not_applied(),
                );
                continue;
            };
            out.push(Use {
                role: role.to_owned(),
                index,
                end,
                table: cols.table,
            });
        }
        for (index, p) in visual.projections_for(role).enumerate() {
            let FieldExpr::Column { entity, property } = &p.field else {
                continue;
            };
            if out.iter().any(|u| u.covers(role, index)) {
                continue;
            }
            if let Some(cols) = parameter_of(model, entity, property) {
                out.push(Use {
                    role: role.to_owned(),
                    index,
                    end: index.saturating_add(1),
                    table: cols.table,
                });
            }
        }
    }
    (out, warnings)
}

/// A selected field: its display name and field.
struct Selected {
    display: String,
    field: FieldExpr,
    query_ref: String,
}

/// The field a fields-column text (`'Orders'[Total Sales]`) names: a
/// measure of that table, else a column, else (no table) a measure anywhere.
fn resolve(model: &Model, text: &str) -> Option<(FieldExpr, String)> {
    let expr = parse_expression(text.trim()).ok()?;
    let ExprKind::ColumnRef { table, column } = &expr.unparen().kind else {
        return None;
    };
    let field = match table {
        Some(t) => {
            let table = model.table(t)?;
            if let Some(m) = table.measure(column) {
                FieldExpr::Measure {
                    entity: table.name.clone(),
                    property: m.name.clone(),
                }
            } else if let Some(c) = table.column(column) {
                FieldExpr::Column {
                    entity: table.name.clone(),
                    property: c.name.clone(),
                }
            } else {
                let (home, m) = model.find_measure(column)?;
                FieldExpr::Measure {
                    entity: home.name.clone(),
                    property: m.name.clone(),
                }
            }
        }
        None => {
            let (home, m) = model.find_measure(column)?;
            FieldExpr::Measure {
                entity: home.name.clone(),
                property: m.name.clone(),
            }
        }
    };
    let query_ref = match &field {
        FieldExpr::Measure { entity, property } | FieldExpr::Column { entity, property } => {
            format!("{entity}.{property}")
        }
        _ => String::new(),
    };
    Some((field, query_ref))
}

/// The parameter's rows visible in `filter`, in order.
fn selected(
    env: &QueryEnv,
    cols: &Columns,
    filter: &FilterContext,
    limits: &QueryLimits,
    warnings: &mut Vec<QueryWarning>,
) -> Option<Vec<Selected>> {
    let col = |c: &str| dax_column_ref(&cols.table, c);
    let mut select = format!(
        "{}, \"d\", {}, \"f\", {}",
        dax_table_ref(&cols.table),
        col(&cols.display),
        col(&cols.fields)
    );
    if let Some(order) = &cols.order {
        select.push_str(&format!(", \"o\", {}", col(order)));
    }
    let query = format!("EVALUATE SELECTCOLUMNS({select})");
    let rows = match env.eval_context(filter, limits).evaluate_query(&query) {
        Ok(tables) => tables
            .first()
            .map(pbi_dax::VirtualTable::rows)
            .unwrap_or_default(),
        Err(e) => {
            warnings.push(
                QueryWarning::new(
                    WarningScope::Visual,
                    format!("field parameter '{}' not applied: {e}", cols.table),
                )
                .not_applied(),
            );
            return None;
        }
    };
    let mut rows: Vec<(usize, Vec<Value>)> = rows.into_iter().enumerate().collect();
    rows.sort_by(|(i, a), (j, b)| {
        let (x, y) = (a.get(2), b.get(2));
        match (x, y) {
            (Some(x), Some(y)) => x.total_cmp(y).then(i.cmp(j)),
            _ => i.cmp(j),
        }
    });
    let mut out = Vec::new();
    for (_, row) in rows {
        let display = row.first().map(Value::to_text).unwrap_or_default();
        let text = row.get(1).map(Value::to_text).unwrap_or_default();
        match resolve(&env.model, &text) {
            Some((field, query_ref)) => out.push(Selected {
                display,
                field,
                query_ref,
            }),
            None => warnings.push(
                QueryWarning::new(
                    WarningScope::Visual,
                    format!(
                        "field parameter '{}': {text} is not a field of the model",
                        cols.table
                    ),
                )
                .not_applied(),
            ),
        }
    }
    Some(out)
}

/// `visual` with its field-parameter projections replaced by the selected
/// fields in `filter` (see the module docs), or `None` when it uses no
/// field parameter. Slicers are not expanded.
pub(crate) fn expand(
    env: &QueryEnv,
    visual: &Visual,
    filter: &FilterContext,
    limits: &QueryLimits,
) -> Option<(Visual, Vec<QueryWarning>)> {
    if matches!(shape_of(visual), Shape::Slicer | Shape::Empty) {
        return None;
    }
    let (uses, mut warnings) = uses(&env.model, visual);
    if uses.is_empty() && warnings.is_empty() {
        return None;
    }
    let mut cache: HashMap<String, Option<Vec<Selected>>> = HashMap::new();
    for u in &uses {
        if !cache.contains_key(&u.table) {
            let rows = env
                .model
                .table(&u.table)
                .and_then(parameter_columns)
                .and_then(|cols| selected(env, &cols, filter, limits, &mut warnings));
            cache.insert(u.table.clone(), rows);
        }
    }
    let mut projections: Vec<Projection> = Vec::with_capacity(visual.projections.len());
    let mut position: HashMap<&str, usize> = HashMap::new();
    let mut done: Vec<bool> = vec![false; uses.len()];
    for p in &visual.projections {
        let at = position.entry(p.role.as_str()).or_insert(0);
        let index = *at;
        *at += 1;
        let hit = uses
            .iter()
            .enumerate()
            .find(|(_, u)| u.covers(&p.role, index));
        let Some((k, u)) = hit else {
            projections.push(p.clone());
            continue;
        };
        let Some(Some(rows)) = cache.get(&u.table) else {
            projections.push(p.clone());
            continue;
        };
        if done.get(k).copied().unwrap_or(true) {
            continue;
        }
        if let Some(d) = done.get_mut(k) {
            *d = true;
        }
        for s in rows {
            if projections
                .iter()
                .any(|q| q.role == p.role && q.field == s.field)
            {
                continue;
            }
            projections.push(Projection {
                role: p.role.clone(),
                field: s.field.clone(),
                query_ref: s.query_ref.clone(),
                native_query_ref: None,
                display_name: Some(s.display.clone()),
                active: p.active,
                extra: Default::default(),
            });
        }
    }
    let mut out = visual.clone();
    out.projections = projections;
    // The entries described the projections before expansion: expanding
    // the result again (the data table, `query_visual`) must not re-apply them.
    strip_entries(&mut out);
    Some((out, warnings))
}
