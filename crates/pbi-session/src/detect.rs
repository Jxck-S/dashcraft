//! Desktop's relationship autodetect (Manage relationships → Autodetect, and
//! after a data load): columns with the same name in two tables, joined
//! where the loaded data has a unique side and the values match.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::Arc;

use pbi_engine::{EncodedColumn, TableData, ValueKey};
use pbi_model::names::{dax_column_ref, name_key};
use pbi_model::{
    Cardinality, ColumnKind, ColumnRef, DataType, Model, ObjectId, Relationship, TableKind,
};

use crate::error::SessionError;
use crate::session::Session;
use crate::validate::{KeyProfile, SuggestedRelationship, ambiguity, label, profile};

/// The share of the many side's distinct values the one side must have, in
/// percent.
const MIN_MATCH_PERCENT: usize = 50;

/// A relationship autodetect proposes.
#[derive(Debug, Clone, PartialEq)]
pub struct DetectedRelationship {
    /// Active, with Desktop's cardinality and cross-filter direction; its
    /// name is empty and its id a placeholder until it is created.
    pub relationship: Relationship,
    /// Distinct non-blank values of the `from` column also in the `to`
    /// column.
    pub matched_values: usize,
    /// Distinct non-blank values of the `from` column.
    pub from_values: usize,
}

/// Two columns with the same name autodetect leaves alone, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedPair {
    pub from: ColumnRef,
    pub to: ColumnRef,
    pub reason: String,
}

/// The result of [`Session::detect_relationships`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Detection {
    /// In the order they can be created (each keeps filter paths
    /// unambiguous with the model's and the ones before it).
    pub relationships: Vec<DetectedRelationship>,
    pub skipped: Vec<SkippedPair>,
    /// Tables autodetect would look at that have no data loaded.
    pub unloaded: Vec<String>,
}

/// A column autodetect may join, before its values are read.
struct Column<'a> {
    table: &'a str,
    column: &'a str,
    data_type: &'a DataType,
    is_key: bool,
    data: &'a TableData,
    /// [`match_key`] of its name.
    name: String,
}

/// A column autodetect can join, with its values.
struct Key<'a> {
    table: &'a str,
    column: &'a str,
    is_key: bool,
    rows: usize,
    encoded: Arc<EncodedColumn>,
    profile: KeyProfile,
}

impl<'a> Column<'a> {
    /// Reads its values (encodings are cached with the table, so only
    /// columns with a same-named column in another table are read).
    fn key(&self) -> Result<Key<'a>, String> {
        let encoded = self.data.encoded(self.column).map_err(|e| e.to_string())?;
        let profile = profile(&encoded);
        Ok(Key {
            table: self.table,
            column: self.column,
            is_key: self.is_key,
            rows: self.data.row_count(),
            encoded,
            profile,
        })
    }
}

/// A candidate relationship and how much autodetect prefers it.
struct Candidate {
    relationship: Relationship,
    matched_values: usize,
    from_values: usize,
    /// Lower first: a key column on the one side, a name like a key, many to
    /// one before one to one, then model order.
    rank: (bool, bool, bool, usize),
}

impl Session {
    /// Desktop's relationship autodetect over the loaded data, without
    /// changing anything. Two columns are a candidate when they have the
    /// same name (ignoring case and spaces) in two regular tables (not
    /// calculated tables or calculation groups) and comparable data types
    /// (text, numbers, dates). A candidate is proposed when one side has
    /// unique, non-blank values (one-to-one with filters both ways when both
    /// do, else many-to-one towards it) and at least half of the other
    /// side's distinct values are found there. It is skipped when the two
    /// tables are already related, or when it would add a second active
    /// filter path between two tables, as Desktop does. `tables` limits it
    /// to pairs with at least one of these tables (after a refresh that
    /// loaded them).
    ///
    /// Only columns with a same-named column in another table are read; a
    /// pair whose values cannot be read is skipped with the reason.
    ///
    /// # Errors
    /// None today; the `Result` leaves room for engine errors.
    pub fn detect_relationships(
        &self,
        tables: Option<&[String]>,
    ) -> Result<Detection, SessionError> {
        let mut detection = Detection::default();
        let document = self.document();
        let Some(model) = document.model.as_ref() else {
            return Ok(detection);
        };
        let (snapshot, _) = self.base_snapshot_and_model();
        let wanted = |table: &str| {
            tables.is_none_or(|list| list.iter().any(|t| name_key(t) == name_key(table)))
        };

        let mut columns: Vec<Column> = Vec::new();
        for table in model
            .tables
            .iter()
            .filter(|t| t.kind() == TableKind::Regular)
        {
            let data = snapshot.table(&table.name).ok().filter(|d| d.is_loaded());
            let Some(data) = data else {
                if wanted(&table.name) {
                    detection.unloaded.push(table.name.clone());
                }
                continue;
            };
            for column in &table.columns {
                if !matches!(column.kind, ColumnKind::Data { .. })
                    || family(&column.data_type).is_none()
                    || !data.has_column(&column.name)
                {
                    continue;
                }
                columns.push(Column {
                    table: &table.name,
                    column: &column.name,
                    data_type: &column.data_type,
                    is_key: column.is_key,
                    data,
                    name: match_key(&column.name),
                });
            }
        }

        // Same-named columns of two tables, at least one of them wanted, not
        // joined yet; in model order.
        let mut by_name: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, c) in columns.iter().enumerate() {
            by_name.entry(c.name.as_str()).or_default().push(i);
        }
        let mut pairs: Vec<(usize, usize)> = Vec::new();
        for same in by_name.values() {
            for (n, &i) in same.iter().enumerate() {
                for &j in same.iter().skip(n + 1) {
                    let (Some(a), Some(b)) = (columns.get(i), columns.get(j)) else {
                        continue;
                    };
                    if name_key(a.table) == name_key(b.table)
                        || !(wanted(a.table) || wanted(b.table))
                    {
                        continue;
                    }
                    let joined = model.relationships.iter().any(|r| {
                        (r.from.matches(a.table, a.column) && r.to.matches(b.table, b.column))
                            || (r.from.matches(b.table, b.column)
                                && r.to.matches(a.table, a.column))
                    });
                    if !joined {
                        pairs.push((i, j));
                    }
                }
            }
        }
        pairs.sort_unstable();

        let comparable = |i: usize, j: usize| match (columns.get(i), columns.get(j)) {
            (Some(a), Some(b)) => family(a.data_type) == family(b.data_type),
            _ => false,
        };

        // Only the columns of these pairs, of comparable types, are read.
        let mut keys: HashMap<usize, Result<Key, String>> = HashMap::new();
        for &(i, j) in pairs.iter().filter(|&&(i, j)| comparable(i, j)) {
            for k in [i, j] {
                if let (Entry::Vacant(slot), Some(c)) = (keys.entry(k), columns.get(k)) {
                    slot.insert(c.key());
                }
            }
        }

        let mut candidates: Vec<Candidate> = Vec::new();
        for (i, j) in pairs {
            let (Some(ca), Some(cb)) = (columns.get(i), columns.get(j)) else {
                continue;
            };
            let skip = |reason: String| SkippedPair {
                from: ColumnRef::new(ca.table, ca.column),
                to: ColumnRef::new(cb.table, cb.column),
                reason,
            };
            if !comparable(i, j) {
                detection.skipped.push(skip(format!(
                    "their data types differ ({} and {})",
                    ca.data_type.as_str(),
                    cb.data_type.as_str()
                )));
                continue;
            }
            let (a, b) = match (keys.get(&i), keys.get(&j)) {
                (Some(Ok(a)), Some(Ok(b))) => (a, b),
                (Some(Err(e)), _) | (_, Some(Err(e))) => {
                    detection
                        .skipped
                        .push(skip(format!("their values cannot be read: {e}")));
                    continue;
                }
                _ => continue,
            };
            match candidate(a, b, candidates.len()) {
                Ok(c) => candidates.push(c),
                Err(skip) => detection.skipped.push(skip),
            }
        }
        candidates.sort_by_key(|c| c.rank);

        let mut working: Model = model.clone();
        let mut next_id = u64::MAX;
        for mut c in candidates {
            let r = &c.relationship;
            if let Some(other) = working
                .relationships
                .iter()
                .find(|o| related(o, &r.from.table, &r.to.table))
            {
                detection.skipped.push(SkippedPair {
                    reason: format!(
                        "'{}' and '{}' are already related by {}",
                        r.from.table,
                        r.to.table,
                        label(other)
                    ),
                    from: r.from.clone(),
                    to: r.to.clone(),
                });
                continue;
            }
            c.relationship.id = ObjectId(next_id);
            working.relationships.push(c.relationship.clone());
            if let Some(issue) = ambiguity(&working, &c.relationship, None) {
                working.relationships.pop();
                detection.skipped.push(SkippedPair {
                    from: c.relationship.from,
                    to: c.relationship.to,
                    reason: issue.message,
                });
                continue;
            }
            next_id = next_id.saturating_sub(1);
            detection.relationships.push(DetectedRelationship {
                relationship: c.relationship,
                matched_values: c.matched_values,
                from_values: c.from_values,
            });
        }
        Ok(detection)
    }
}

/// Text, numbers and dates join among themselves; other types never.
fn family(data_type: &DataType) -> Option<u8> {
    match data_type {
        DataType::String => Some(0),
        t if t.is_numeric() => Some(1),
        DataType::DateTime => Some(2),
        _ => None,
    }
}

/// A column name for matching: lowercase, without whitespace.
fn match_key(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

/// `true` when `r` joins tables `a` and `b`, either way.
fn related(r: &Relationship, a: &str, b: &str) -> bool {
    (name_key(&r.from.table) == name_key(a) && name_key(&r.to.table) == name_key(b))
        || (name_key(&r.from.table) == name_key(b) && name_key(&r.to.table) == name_key(a))
}

/// The relationship `a` and `b` (of comparable types) would make, or why
/// not.
fn candidate(a: &Key, b: &Key, order: usize) -> Result<Candidate, SkippedPair> {
    let skip = |from: &Key, to: &Key, reason: String| SkippedPair {
        from: ColumnRef::new(from.table, from.column),
        to: ColumnRef::new(to.table, to.column),
        reason,
    };
    let (a_one, b_one) = (a.profile.can_be_one_side(), b.profile.can_be_one_side());
    // `from` is the many side; of two unique columns, the smaller table.
    let (from, to) = match (a_one, b_one) {
        (true, true) if b.rows < a.rows => (b, a),
        (true, true) | (false, true) => (a, b),
        (true, false) => (b, a),
        (false, false) => {
            return Err(skip(
                a,
                b,
                "neither column has unique, non-blank values (it would be many-to-many)".to_owned(),
            ));
        }
    };
    let from_values = from.profile.distinct;
    let matched_values = from
        .encoded
        .values()
        .iter()
        .filter(|v| !v.is_blank())
        .filter(|v| to.encoded.id_of(&ValueKey::from(*v)).is_some())
        .count();
    if from_values == 0
        || matched_values.saturating_mul(100) < from_values.saturating_mul(MIN_MATCH_PERCENT)
    {
        return Err(skip(
            from,
            to,
            format!(
                "only {matched_values} of the {from_values} values of {} are in {}",
                dax_column_ref(from.table, from.column),
                dax_column_ref(to.table, to.column)
            ),
        ));
    }
    let suggested = SuggestedRelationship::from_keys(a_one && b_one, true);
    let relationship = Relationship {
        from: ColumnRef::new(from.table, from.column),
        to: ColumnRef::new(to.table, to.column),
        from_cardinality: suggested.from_cardinality,
        to_cardinality: suggested.to_cardinality,
        cross_filtering_behavior: suggested.cross_filtering_behavior,
        ..Relationship::default()
    };
    let one_to_one = relationship.from_cardinality == Cardinality::One;
    let named_like_key = |k: &Key| {
        let n = match_key(k.column);
        n.ends_with("id") || n.ends_with("key") || n.ends_with("code")
    };
    Ok(Candidate {
        rank: (!to.is_key, !named_like_key(to), one_to_one, order),
        relationship,
        matched_values,
        from_values,
    })
}
