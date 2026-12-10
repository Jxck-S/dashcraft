//! Desktop's checks of column and relationship edits that need more than one
//! object or the loaded data: a sort-by column with one value per value of
//! the column it sorts, filter paths left unambiguous by a relationship, and
//! unique keys on a relationship's one side.

use std::collections::{HashMap, HashSet, VecDeque};

use pbi_model::names::{dax_column_ref, name_key};
use pbi_model::{
    Cardinality, ColumnRef, Command, CrossFilter, Document, Model, ObjectId, Relationship,
};

use crate::error::SessionError;
use crate::session::Session;

/// What makes a relationship edit invalid or risky.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditIssue {
    /// `REL001` (the model refuses the edit), `REL002` (ambiguous filter
    /// paths), `REL003` (duplicate keys on a one side).
    pub code: &'static str,
    pub message: String,
    /// The relationship it is about, when it exists.
    pub object: Option<ObjectId>,
}

/// The result of [`Session::validate_relationship_edit`]: errors refuse the
/// edit, warnings are shown and the edit may still be applied.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RelationshipCheck {
    pub errors: Vec<EditIssue>,
    pub warnings: Vec<EditIssue>,
}

impl RelationshipCheck {
    pub fn is_valid(&self) -> bool {
        self.errors.is_empty()
    }
}

/// Two values of a sort-by column for one value of the column it sorts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SortByConflict {
    /// The value of the sorted column, as text.
    pub value: String,
    /// Two of the sort-by column's values for it, as text.
    pub sort_values: [String; 2],
}

/// The duplicate keys of a column (values on more than one row).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicateKeys {
    /// Rows whose value repeats an earlier row's.
    pub count: usize,
    /// The first repeated value, as text (`(blank)` for a blank).
    pub example: String,
}

const NO_ID: u32 = u32::MAX;

impl Session {
    /// Desktop's sort-by rule: `table[column]` can sort by `table[sort_by]`
    /// only when the loaded data has at most one value of `sort_by` for each
    /// value of `column`. Returns the first value with two, or `None` (also
    /// when the table or either column has no data loaded).
    ///
    /// # Errors
    /// An engine error encoding a column.
    pub fn sort_by_conflict(
        &self,
        table: &str,
        column: &str,
        sort_by: &str,
    ) -> Result<Option<SortByConflict>, SessionError> {
        let (snapshot, _) = self.base_snapshot_and_model();
        let Ok(data) = snapshot.table(table) else {
            return Ok(None);
        };
        if !data.is_loaded()
            || data.row_count() == 0
            || !data.has_column(column)
            || !data.has_column(sort_by)
        {
            return Ok(None);
        }
        let sorted = data.encoded(column)?;
        let by = data.encoded(sort_by)?;
        let mut first = vec![NO_ID; sorted.cardinality()];
        for (&id, &sort_id) in sorted.ids().iter().zip(by.ids()) {
            let Some(slot) = first.get_mut(id as usize) else {
                continue;
            };
            if *slot == NO_ID {
                *slot = sort_id;
            } else if *slot != sort_id {
                let text =
                    |v: Option<&pbi_engine::Value>| v.map(ToString::to_string).unwrap_or_default();
                return Ok(Some(SortByConflict {
                    value: text(sorted.value_of(id)),
                    sort_values: [text(by.value_of(*slot)), text(by.value_of(sort_id))],
                }));
            }
        }
        Ok(None)
    }

    /// The duplicate values of `table[column]` in the loaded data (a blank
    /// twice counts, as in the engine's relationship index), or `None` (also
    /// when the table has no data loaded).
    ///
    /// # Errors
    /// An engine error encoding the column.
    pub fn duplicate_keys(
        &self,
        table: &str,
        column: &str,
    ) -> Result<Option<DuplicateKeys>, SessionError> {
        let (snapshot, _) = self.base_snapshot_and_model();
        let Ok(data) = snapshot.table(table) else {
            return Ok(None);
        };
        if !data.is_loaded() || !data.has_column(column) {
            return Ok(None);
        }
        let encoded = data.encoded(column)?;
        let mut seen = vec![false; encoded.cardinality()];
        let mut count = 0usize;
        let mut example = None;
        for &id in encoded.ids() {
            let Some(slot) = seen.get_mut(id as usize) else {
                continue;
            };
            if *slot {
                count += 1;
                example.get_or_insert(id);
            } else {
                *slot = true;
            }
        }
        Ok(example.map(|id| DuplicateKeys {
            count,
            example: encoded
                .value_of(id)
                .map(ToString::to_string)
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "(blank)".to_owned()),
        }))
    }

    /// Dry-runs a relationship edit (create, update, delete, or a group of
    /// them) on a copy of the document and checks the result as Desktop
    /// does, without changing anything:
    ///
    /// - errors: what the model refuses (a relationship within one table,
    ///   two relationships joining the same columns, two active ones between
    ///   two tables, …; `REL001`) and an active relationship that adds a
    ///   second active filter path between two tables (`REL002`);
    /// - warnings: duplicate values in the loaded data on the one side of an
    ///   added or changed relationship (`REL003`).
    pub fn validate_relationship_edit(&self, command: &dyn Command) -> RelationshipCheck {
        let mut check = RelationshipCheck::default();
        let before = self.document();
        let mut after: Document = (*before).clone();
        if let Err(e) = command.apply(&mut after) {
            check.errors.push(EditIssue {
                code: "REL001",
                message: e.to_string(),
                object: None,
            });
            return check;
        }
        let (Some(old), Some(new)) = (before.model.as_ref(), after.model.as_ref()) else {
            return check;
        };
        let changed: Vec<&Relationship> = new
            .relationships
            .iter()
            .filter(|r| !old.relationships.iter().any(|o| o == *r))
            .collect();
        for r in &changed {
            let previous = old.relationships.iter().find(|o| o.id == r.id);
            if let Some(issue) = ambiguity(new, r, previous) {
                check.errors.push(issue);
            }
            for end in one_sides(r) {
                match self.duplicate_keys(&end.table, &end.column) {
                    Ok(Some(dup)) => check.warnings.push(EditIssue {
                        code: "REL003",
                        message: format!(
                            "{} has {} duplicate value(s) (for example '{}') on the one side of {}; the first row with each key is used, or use a many-to-many cardinality",
                            dax_column_ref(&end.table, &end.column),
                            dup.count,
                            dup.example,
                            label(r)
                        ),
                        object: Some(r.id),
                    }),
                    Ok(None) => {}
                    Err(e) => check.warnings.push(EditIssue {
                        code: "REL003",
                        message: format!(
                            "the keys of {} could not be checked: {e}",
                            dax_column_ref(&end.table, &end.column)
                        ),
                        object: Some(r.id),
                    }),
                }
            }
        }
        check
    }
}

/// `'Orders'[Ship Date] → 'Date'[Date]`.
fn label(r: &Relationship) -> String {
    format!(
        "{} → {}",
        dax_column_ref(&r.from.table, &r.from.column),
        dax_column_ref(&r.to.table, &r.to.column)
    )
}

/// The one side(s) of a relationship: none for many-to-many.
fn one_sides(r: &Relationship) -> Vec<&ColumnRef> {
    match (&r.from_cardinality, &r.to_cardinality) {
        (Cardinality::Many, Cardinality::One) => vec![&r.to],
        (Cardinality::One, Cardinality::Many) => vec![&r.from],
        (Cardinality::One, Cardinality::One) => vec![&r.from, &r.to],
        _ => Vec::new(),
    }
}

/// A filter flowing over relationship `rel` from table `from` to table `to`
/// (name keys).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Edge {
    from: String,
    to: String,
    rel: ObjectId,
}

/// The filter directions of an active relationship: one side → many side,
/// and back when filters cross both ways (always for one-to-one).
fn edges(r: &Relationship) -> Vec<Edge> {
    if !r.is_active {
        return Vec::new();
    }
    let (many, one, one_to_one) = match (&r.from_cardinality, &r.to_cardinality) {
        (Cardinality::One, Cardinality::Many) => (&r.to, &r.from, false),
        (Cardinality::One, Cardinality::One) => (&r.from, &r.to, true),
        _ => (&r.from, &r.to, false),
    };
    let edge = |from: &ColumnRef, to: &ColumnRef| Edge {
        from: name_key(&from.table),
        to: name_key(&to.table),
        rel: r.id,
    };
    let mut out = vec![edge(one, many)];
    if one_to_one || r.cross_filtering_behavior == CrossFilter::BothDirections {
        out.push(edge(many, one));
    }
    out
}

/// The relationships of a shortest filter path from `from` to `to` over
/// `graph`, or `None`.
fn path<'a>(graph: &'a [Edge], from: &'a str, to: &str) -> Option<Vec<ObjectId>> {
    let mut parent: HashMap<&str, (&str, ObjectId)> = HashMap::new();
    let mut seen: HashSet<&str> = HashSet::from([from]);
    let mut queue = VecDeque::from([from]);
    while let Some(table) = queue.pop_front() {
        if table == to {
            let mut out = Vec::new();
            let mut current = to;
            while let Some(&(previous, rel)) = parent.get(current) {
                out.push(rel);
                current = previous;
            }
            out.reverse();
            return Some(out);
        }
        for e in graph.iter().filter(|e| e.from == table) {
            if seen.insert(e.to.as_str()) {
                parent.insert(e.to.as_str(), (table, e.rel));
                queue.push_back(e.to.as_str());
            }
        }
    }
    None
}

/// The tables with a filter path to `to` over `graph` (`to` included).
fn reaching<'a>(graph: &'a [Edge], to: &'a str) -> Vec<&'a str> {
    let mut seen: Vec<&str> = vec![to];
    let mut queue = VecDeque::from([to]);
    while let Some(table) = queue.pop_front() {
        for e in graph.iter().filter(|e| e.to == table) {
            if !seen.contains(&e.from.as_str()) {
                seen.push(e.from.as_str());
                queue.push_back(e.from.as_str());
            }
        }
    }
    seen
}

/// The tables `from` filters over `graph` (`from` included).
fn reached<'a>(graph: &'a [Edge], from: &'a str) -> Vec<&'a str> {
    let mut seen: Vec<&str> = vec![from];
    let mut queue = VecDeque::from([from]);
    while let Some(table) = queue.pop_front() {
        for e in graph.iter().filter(|e| e.from == table) {
            if !seen.contains(&e.to.as_str()) {
                seen.push(e.to.as_str());
                queue.push_back(e.to.as_str());
            }
        }
    }
    seen
}

/// `REL002` when `r`, as it is in `model`, filters a table along a second
/// active path: a direction it adds (compared to `previous`, its state
/// before the edit) lets some table filter a table it already filters
/// through other active relationships.
fn ambiguity(
    model: &Model,
    r: &Relationship,
    previous: Option<&Relationship>,
) -> Option<EditIssue> {
    let had = previous.map(edges).unwrap_or_default();
    let graph: Vec<Edge> = model
        .relationships
        .iter()
        .filter(|o| o.id != r.id)
        .flat_map(edges)
        .collect();
    let display = |key: &str| {
        model
            .tables
            .iter()
            .find(|t| name_key(&t.name) == key)
            .map_or_else(|| key.to_owned(), |t| t.name.clone())
    };
    let describe = |rels: &[ObjectId]| {
        rels.iter()
            .filter_map(|id| model.relationships.iter().find(|o| o.id == *id))
            .map(label)
            .collect::<Vec<_>>()
            .join(" then ")
    };
    for added in edges(r)
        .into_iter()
        .filter(|e| !had.iter().any(|h| h.from == e.from && h.to == e.to))
    {
        let sources = reaching(&graph, &added.from);
        let targets = reached(&graph, &added.to);
        for source in &sources {
            for target in &targets {
                if source == target {
                    continue;
                }
                let Some(existing) = path(&graph, source, target) else {
                    continue;
                };
                let mut through = path(&graph, source, &added.from).unwrap_or_default();
                through.push(r.id);
                through.extend(path(&graph, &added.to, target).unwrap_or_default());
                return Some(EditIssue {
                    code: "REL002",
                    message: format!(
                        "{} cannot be active: '{}' would filter '{}' along two active paths, through {} and through {}; deactivate or delete a relationship on one of them first",
                        label(r),
                        display(source),
                        display(target),
                        describe(&through),
                        describe(&existing)
                    ),
                    object: Some(r.id),
                });
            }
        }
    }
    None
}
