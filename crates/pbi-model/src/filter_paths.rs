//! Filter paths over active relationships: which way filters flow along
//! each relationship and whether a relationship lets a table filter another
//! along a second active path (an ambiguous model, which Power BI Desktop
//! refuses). Shared by the relationship edit checks (`pbi-session`) and the
//! linter (`pbi-core`).

use std::collections::{HashMap, HashSet, VecDeque};

use crate::ObjectId;
use crate::names::name_key;
use crate::semantic::{Cardinality, ColumnRef, CrossFilter, Relationship};

/// A filter flowing over relationship `rel` from table `from` to table `to`
/// (name keys, see [`name_key`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterEdge {
    pub from: String,
    pub to: String,
    pub rel: ObjectId,
}

/// The filter directions of an active relationship: one side → many side,
/// and back when filters cross both ways (always for one-to-one). None for
/// an inactive relationship.
pub fn filter_edges(r: &Relationship) -> Vec<FilterEdge> {
    if !r.is_active {
        return Vec::new();
    }
    let (many, one, one_to_one) = match (&r.from_cardinality, &r.to_cardinality) {
        (Cardinality::One, Cardinality::Many) => (&r.to, &r.from, false),
        (Cardinality::One, Cardinality::One) => (&r.from, &r.to, true),
        _ => (&r.from, &r.to, false),
    };
    let edge = |from: &ColumnRef, to: &ColumnRef| FilterEdge {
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
/// `graph` (empty when `from == to`), or `None`.
pub fn filter_path(graph: &[FilterEdge], from: &str, to: &str) -> Option<Vec<ObjectId>> {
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
pub fn tables_reaching<'a>(graph: &'a [FilterEdge], to: &'a str) -> Vec<&'a str> {
    walk(graph, to, |e| (e.to.as_str(), e.from.as_str()))
}

/// The tables `from` filters over `graph` (`from` included).
pub fn tables_reached<'a>(graph: &'a [FilterEdge], from: &'a str) -> Vec<&'a str> {
    walk(graph, from, |e| (e.from.as_str(), e.to.as_str()))
}

fn walk<'a>(
    graph: &'a [FilterEdge],
    start: &'a str,
    step: impl Fn(&'a FilterEdge) -> (&'a str, &'a str),
) -> Vec<&'a str> {
    let mut seen: Vec<&str> = vec![start];
    let mut queue = VecDeque::from([start]);
    while let Some(table) = queue.pop_front() {
        for (at, next) in graph.iter().map(&step) {
            if at == table && !seen.contains(&next) {
                seen.push(next);
                queue.push_back(next);
            }
        }
    }
    seen
}

/// Two active filter paths between the same pair of tables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AmbiguousPath {
    /// The filtering table (name key).
    pub source: String,
    /// The filtered table (name key).
    pub target: String,
    /// The new path, through the relationship being checked.
    pub through: Vec<ObjectId>,
    /// The path that already exists in `graph`.
    pub existing: Vec<ObjectId>,
}

/// Whether the filter directions `added` of relationship `rel` let some
/// table filter a table it already filters over `graph` (which must not
/// hold `rel`): the first such pair, or `None`.
pub fn ambiguous_path(
    graph: &[FilterEdge],
    rel: ObjectId,
    added: &[FilterEdge],
) -> Option<AmbiguousPath> {
    for added in added {
        let sources = tables_reaching(graph, &added.from);
        let targets = tables_reached(graph, &added.to);
        for source in &sources {
            for target in &targets {
                if source == target {
                    continue;
                }
                let Some(existing) = filter_path(graph, source, target) else {
                    continue;
                };
                let mut through = filter_path(graph, source, &added.from).unwrap_or_default();
                through.push(rel);
                through.extend(filter_path(graph, &added.to, target).unwrap_or_default());
                return Some(AmbiguousPath {
                    source: (*source).to_owned(),
                    target: (*target).to_owned(),
                    through,
                    existing,
                });
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rel(id: u64, from: &str, to: &str) -> Relationship {
        let mut r = Relationship::new(
            format!("r{id}"),
            ColumnRef::new(from, "k"),
            ColumnRef::new(to, "k"),
        );
        r.id = ObjectId(id);
        r
    }

    #[test]
    fn a_second_path_between_two_tables_is_ambiguous() {
        // A filters B and C; B filters C too: A → C is reachable twice.
        let rels = [rel(1, "B", "A"), rel(2, "C", "B")];
        let graph: Vec<FilterEdge> = rels.iter().flat_map(filter_edges).collect();
        let r3 = rel(3, "C", "A");
        let found = ambiguous_path(&graph, r3.id, &filter_edges(&r3));
        assert_eq!(
            found,
            Some(AmbiguousPath {
                source: "a".into(),
                target: "c".into(),
                through: vec![ObjectId(3)],
                existing: vec![ObjectId(1), ObjectId(2)],
            })
        );

        let mut inactive = r3.clone();
        inactive.is_active = false;
        assert!(filter_edges(&inactive).is_empty());
        let r4 = rel(4, "D", "C");
        assert_eq!(ambiguous_path(&graph, r4.id, &filter_edges(&r4)), None);
    }

    #[test]
    fn both_directions_add_the_reverse_edge() {
        let mut r = rel(1, "Orders", "Customers");
        assert_eq!(filter_edges(&r).len(), 1);
        assert_eq!(filter_edges(&r)[0].from, "customers");
        r.cross_filtering_behavior = CrossFilter::BothDirections;
        assert_eq!(filter_edges(&r).len(), 2);
        assert_eq!(tables_reached(&filter_edges(&r), "orders").len(), 2);
        assert_eq!(tables_reaching(&filter_edges(&r), "orders").len(), 2);
    }
}
