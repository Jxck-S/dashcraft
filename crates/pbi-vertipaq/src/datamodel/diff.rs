// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
// Source: crates/pbix/src/structural.rs (diff, Changes)
//! The structural diff of an edited model against the stored one ([`Changes`]).

use std::collections::HashSet;

use serde_json::Value;

use super::{Changes, eq, find};
use crate::metadata::write::UserHierarchyDef;
use crate::metadata::write::model::{Column, Relationship, SemanticModel, Table};
use crate::metadata::write::structural::user_hierarchies;

/// The stored table an edited table stands for: same name, else the same lineage tag (a rename).
pub(super) fn base_table<'a>(
    base: &'a SemanticModel,
    model: &SemanticModel,
    t: &Table,
) -> Option<&'a Table> {
    if let Some(b) = find(&base.tables, &t.name, |x| &x.name) {
        // A stored table with this name, unless it was renamed away and another took the name.
        let renamed_away = b.lineage_tag.is_some()
            && b.lineage_tag != t.lineage_tag
            && model
                .tables
                .iter()
                .any(|o| !std::ptr::eq(o, t) && o.lineage_tag == b.lineage_tag);
        if !renamed_away {
            return Some(b);
        }
    }
    let tag = t.lineage_tag.as_deref()?;
    base.tables.iter().find(|b| {
        b.lineage_tag.as_deref() == Some(tag) && find(&model.tables, &b.name, |x| &x.name).is_none()
    })
}

fn base_column<'a>(b: &'a Table, t: &Table, c: &Column) -> Option<&'a Column> {
    if let Some(o) = find(&b.columns, &c.name, |x| &x.name) {
        return Some(o);
    }
    let tag = c.lineage_tag.as_deref()?;
    b.columns.iter().find(|o| {
        o.lineage_tag.as_deref() == Some(tag) && find(&t.columns, &o.name, |x| &x.name).is_none()
    })
}

/// Structural diff (see [`Changes`]).
pub(crate) fn diff(base: &SemanticModel, model: &SemanticModel) -> Changes {
    let mut ch = Changes::default();
    let mut kept = HashSet::new();
    for t in &model.tables {
        let Some(b) = base_table(base, model, t) else {
            ch.added_tables.push(t.name.clone());
            for h in user_hierarchies(t) {
                ch.added_hierarchies.push((t.name.clone(), h.name));
            }
            continue;
        };
        kept.insert(b.name.to_lowercase());
        if b.name != t.name {
            ch.renamed_tables.push((b.name.clone(), t.name.clone()));
        }
        // A calculation group's rows are its items: other items (names, order) are new data. A
        // column whose stored values no longer hold needs the table's data again.
        if b.partitions != t.partitions
            || calculation_rows(b) != calculation_rows(t)
            || values_change(b, t)
        {
            ch.replaced_tables.push(t.name.clone());
            continue;
        }
        let mut kept_cols = HashSet::new();
        for c in &t.columns {
            match base_column(b, t, c) {
                None => ch.added_columns.push((t.name.clone(), c.name.clone())),
                Some(o) => {
                    kept_cols.insert(o.name.to_lowercase());
                    if o.name != c.name {
                        ch.renamed_columns
                            .push((t.name.clone(), o.name.clone(), c.name.clone()));
                    }
                }
            }
        }
        for o in &b.columns {
            if !kept_cols.contains(&o.name.to_lowercase()) {
                ch.removed_columns.push((t.name.clone(), o.name.clone()));
            }
        }
        hierarchy_changes(b, t, &mut ch);
    }
    for b in &base.tables {
        if !kept.contains(&b.name.to_lowercase()) {
            ch.removed_tables.push(b.name.clone());
        }
    }
    // A relationship whose cardinality or ends changed keeps its name; its storage (the `R$`
    // indexes, the hash-encoded "one" ends) is rebuilt: removed, then added.
    let reshaped = |o: &Relationship, r: &Relationship| {
        let card = |c: &Option<String>, d: &str| c.as_deref().unwrap_or(d).to_ascii_lowercase();
        card(&o.from_cardinality, "many") != card(&r.from_cardinality, "many")
            || card(&o.to_cardinality, "one") != card(&r.to_cardinality, "one")
            || o.from_table != r.from_table
            || o.from_column != r.from_column
            || o.to_table != r.to_table
            || o.to_column != r.to_column
    };
    // A renamed relationship is kept: its row is renamed.
    let renames = model.relationship_renames(base);
    let same = |o: &Relationship, r: &Relationship| {
        (o.name == r.name || renames.iter().any(|(a, b)| *a == o.name && *b == r.name))
            && !reshaped(o, r)
    };
    for o in &base.relationships {
        if !model.relationships.iter().any(|r| same(o, r)) {
            ch.removed_relationships.push(o.name.clone());
        }
    }
    for r in &model.relationships {
        if !base.relationships.iter().any(|o| same(o, r)) {
            ch.added_relationships.push(r.name.clone());
        }
    }
    ch
}

/// Whether a kept column of `t` changed its calculated column's expression (a rename rewrites
/// the expressions that refer to the renamed object), its data type or a data column's source
/// column: its stored values are then stale, and the metadata writer refuses these changes on
/// stored data. (A calculated-table column's source column follows renames and keeps its
/// values.)
fn values_change(b: &Table, t: &Table) -> bool {
    t.columns.iter().any(|c| {
        base_column(b, t, c).is_some_and(|o| {
            let table_column =
                c.extra.get("type").and_then(Value::as_str) == Some("calculatedTableColumn");
            o.expression != c.expression
                || o.data_type != c.data_type
                || (o.source_column != c.source_column && !table_column)
        })
    })
}

/// The rows of a calculation group table: its items' (name, ordinal); empty for other tables.
pub(crate) fn calculation_rows(t: &Table) -> Vec<(String, i64)> {
    let mut rows: Vec<(String, i64)> = t
        .extra
        .get("calculationGroup")
        .and_then(|g| g.get("calculationItems"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|i| {
            (
                i.get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                i.get("ordinal").and_then(Value::as_i64).unwrap_or(0),
            )
        })
        .collect();
    rows.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    rows
}

/// Hierarchies of a kept table added, removed or restructured. Stored level columns are named
/// by the edited model (renamed columns follow their lineage tag), so a column rename alone
/// is no structural change.
fn hierarchy_changes(b: &Table, t: &Table, ch: &mut Changes) {
    let current = |stored: &str| -> String {
        t.columns
            .iter()
            .find(|c| base_column(b, t, c).is_some_and(|o| eq(&o.name, stored)))
            .map_or_else(|| stored.to_string(), |c| c.name.clone())
    };
    let before: Vec<UserHierarchyDef> = user_hierarchies(b)
        .into_iter()
        .map(|mut h| {
            for l in &mut h.levels {
                l.1 = current(&l.1);
            }
            h
        })
        .collect();
    let after = user_hierarchies(t);
    let same = |a: &UserHierarchyDef, b: &UserHierarchyDef| {
        a.levels.len() == b.levels.len()
            && a.levels
                .iter()
                .zip(&b.levels)
                .all(|((an, ac), (bn, bc))| eq(an, bn) && eq(ac, bc))
    };
    for h in &before {
        if !find(&after, &h.name, |x| &x.name).is_some_and(|n| same(h, n)) {
            ch.removed_hierarchies
                .push((t.name.clone(), h.name.clone()));
        }
    }
    for h in &after {
        if !find(&before, &h.name, |x| &x.name).is_some_and(|o| same(o, h)) {
            ch.added_hierarchies.push((t.name.clone(), h.name.clone()));
        }
    }
}

/// `model` without `tables`, the relationships that touch them, the role permissions on them,
/// and their perspective memberships and translations (the next stage brings them back).
pub(super) fn without_tables(model: &SemanticModel, tables: &[String]) -> SemanticModel {
    let gone = |n: &str| tables.iter().any(|t| eq(t, n));
    let mut m = model.clone();
    m.tables.retain(|t| !gone(&t.name));
    m.relationships
        .retain(|r| !gone(&r.from_table) && !gone(&r.to_table));
    for role in &mut m.roles {
        role.table_permissions.retain(|p| !gone(&p.table));
    }
    let named_gone = |v: &Value| v.get("name").and_then(Value::as_str).is_some_and(gone);
    for p in m
        .extra
        .get_mut("perspectives")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        if let Some(t) = p.get_mut("tables").and_then(Value::as_array_mut) {
            t.retain(|x| !named_gone(x));
        }
    }
    for c in m
        .extra
        .get_mut("cultures")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        if let Some(t) = c
            .pointer_mut("/translations/model/tables")
            .and_then(Value::as_array_mut)
        {
            t.retain(|x| !named_gone(x));
        }
    }
    m
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::panic)]
mod tests {
    use super::*;
    use crate::metadata::write::model::Partition;

    fn model(tables: Vec<Table>) -> SemanticModel {
        SemanticModel {
            tables,
            ..Default::default()
        }
    }

    fn table(name: &str, tag: &str, cols: &[(&str, &str)]) -> Table {
        Table {
            name: name.into(),
            lineage_tag: Some(tag.into()),
            columns: cols
                .iter()
                .map(|(n, t)| Column {
                    name: (*n).into(),
                    lineage_tag: Some((*t).into()),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn diff_finds_renames_by_lineage_tag() {
        let base = model(vec![
            table("A", "ta", &[("x", "cx"), ("y", "cy")]),
            table("B", "tb", &[]),
        ]);
        let mut edited = model(vec![
            table("A2", "ta", &[("x2", "cx"), ("z", "cz")]),
            table("C", "tc", &[]),
        ]);
        let ch = diff(&base, &edited);
        assert_eq!(ch.renamed_tables, vec![("A".to_string(), "A2".to_string())]);
        assert_eq!(
            ch.renamed_columns,
            vec![("A2".to_string(), "x".to_string(), "x2".to_string())]
        );
        assert_eq!(ch.added_columns, vec![("A2".to_string(), "z".to_string())]);
        assert_eq!(
            ch.removed_columns,
            vec![("A2".to_string(), "y".to_string())]
        );
        assert_eq!(ch.added_tables, vec!["C".to_string()]);
        assert_eq!(ch.removed_tables, vec!["B".to_string()]);
        // Same name, other partition: replaced.
        edited = base.clone();
        if let Some(t) = edited.tables.get_mut(1) {
            t.partitions.push(Partition::default());
        }
        let ch = diff(&base, &edited);
        assert_eq!(ch.replaced_tables, vec!["B".to_string()]);
        assert!(diff(&base, &base).is_empty());
    }
}
