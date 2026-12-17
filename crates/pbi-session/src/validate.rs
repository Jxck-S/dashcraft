//! Desktop's checks of column and relationship edits that need more than one
//! object or the loaded data: a sort-by column with one value per value of
//! the column it sorts, filter paths left unambiguous by a relationship,
//! unique, non-blank keys on a relationship's one side, and the dates of a
//! date table.

use std::collections::{HashMap, HashSet, VecDeque};

use pbi_engine::EncodedColumn;
use pbi_engine::value::{MICROS_PER_DAY, civil_from_days};
use pbi_model::names::{dax_column_ref, name_key};
use pbi_model::{
    Cardinality, ColumnRef, Command, CrossFilter, DataType, Document, Model, ObjectId,
    Relationship, TableKind,
};

use crate::error::SessionError;
use crate::session::Session;

/// What makes a relationship edit invalid or risky.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditIssue {
    /// `REL001` (the model refuses the edit), `REL002` (ambiguous filter
    /// paths), `REL003` (duplicate keys on a one side, or keys that could not
    /// be checked), `REL004` (blank keys on a one side).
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

/// The duplicate keys of a column (non-blank values on more than one row).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicateKeys {
    /// Rows whose value repeats an earlier row's.
    pub count: usize,
    /// The first repeated value, as text.
    pub example: String,
}

/// Why a column cannot make its table a date table (Desktop's checks of
/// "Mark as date table"). Dates are `yyyy-mm-dd` (with `HH:MM:SS` when a
/// time of day matters).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DateTableIssue {
    /// The table is a calculation group.
    CalculationGroup,
    /// The table's data is not in the model (DirectQuery, Direct Lake, a
    /// remote model): its dates cannot be checked offline.
    Remote,
    /// The column is not a date or date/time column; its model data type
    /// (or the type of its loaded values).
    NotDate { data_type: String },
    /// The table or column has no data loaded: refresh it first.
    NotLoaded,
    /// Rows with a blank date.
    Blanks { count: u64 },
    /// Rows repeating an earlier row's date, and the first repeated date.
    Duplicates { count: u64, example: String },
    /// Two dates with different times of day.
    MixedTimes { first: String, other: String },
    /// Days missing between the first and last date: the first missing day,
    /// the date before it and how many days are missing in all.
    Gap {
        after: String,
        missing: String,
        missing_days: i64,
    },
}

impl DateTableIssue {
    /// A stable camelCase code (`blanks`, `duplicates`, `gap`, …).
    pub fn code(&self) -> &'static str {
        match self {
            DateTableIssue::CalculationGroup => "calculationGroup",
            DateTableIssue::Remote => "remoteTable",
            DateTableIssue::NotDate { .. } => "notDate",
            DateTableIssue::NotLoaded => "notLoaded",
            DateTableIssue::Blanks { .. } => "blanks",
            DateTableIssue::Duplicates { .. } => "duplicates",
            DateTableIssue::MixedTimes { .. } => "mixedTimes",
            DateTableIssue::Gap { .. } => "gap",
        }
    }

    /// The message shown for `table[column]`.
    pub fn message(&self, table: &str, column: &str) -> String {
        let field = dax_column_ref(table, column);
        let plural = |n: u64| if n == 1 { "" } else { "s" };
        match self {
            DateTableIssue::CalculationGroup => format!(
                "'{table}' is a calculation group; a calculation group cannot be a date table"
            ),
            DateTableIssue::Remote => format!(
                "'{table}' is not stored in the model (DirectQuery, Direct Lake or a remote model); its dates cannot be validated offline"
            ),
            DateTableIssue::NotDate { data_type } => format!(
                "{field} is a {data_type} column; the column of a date table must be of type date or date/time"
            ),
            DateTableIssue::NotLoaded => {
                format!("'{table}' has no data loaded; refresh it so its dates can be validated")
            }
            DateTableIssue::Blanks { count } => format!(
                "{field} has {count} blank value{}; the dates of a date table cannot be blank",
                plural(*count)
            ),
            DateTableIssue::Duplicates { count, example } => format!(
                "{field} has duplicate values: {example} is on more than one row ({count} repeated row{} in all); a date table needs one row per date",
                plural(*count)
            ),
            DateTableIssue::MixedTimes { first, other } => format!(
                "{field} has different times of day ({first} and {other}); the dates of a date table must all have the same time"
            ),
            DateTableIssue::Gap {
                after,
                missing,
                missing_days,
            } => format!(
                "{field} has gaps in dates: {missing} is missing (after {after}; {missing_days} missing day{} in all); a date table needs every day between its first and last date",
                plural(u64::try_from(*missing_days).unwrap_or(u64::MAX))
            ),
        }
    }
}

/// The result of [`Session::validate_date_table`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DateTableCheck {
    /// Rows of the loaded table.
    pub rows: usize,
    /// The first and last date of the column (`yyyy-mm-dd`).
    pub first: Option<String>,
    pub last: Option<String>,
    /// Why the column cannot mark its table as a date table, if it cannot.
    pub issue: Option<DateTableIssue>,
}

impl DateTableCheck {
    pub fn is_valid(&self) -> bool {
        self.issue.is_none()
    }
}

fn day_text(days: i64) -> String {
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// `yyyy-mm-dd`, with ` HH:MM:SS` when the time is not midnight (or `time`).
fn date_text(micros: i64, time: bool) -> String {
    let day = day_text(micros.div_euclid(MICROS_PER_DAY));
    let secs = micros.rem_euclid(MICROS_PER_DAY) / 1_000_000;
    if secs == 0 && !time {
        return day;
    }
    format!(
        "{day} {:02}:{:02}:{:02}",
        secs / 3600,
        secs / 60 % 60,
        secs % 60
    )
}

/// The data checks of [`Session::validate_date_table`] on a date column,
/// given its distinct non-blank dates in ascending order.
fn date_table_issue(encoded: &EncodedColumn, dates: &[i64]) -> Option<DateTableIssue> {
    let counts = encoded.counts(None);
    let blanks = encoded
        .blank_id()
        .and_then(|id| counts.get(id as usize).copied())
        .unwrap_or(0);
    if blanks > 0 {
        return Some(DateTableIssue::Blanks { count: blanks });
    }
    let repeated: u64 = counts.iter().map(|n| n.saturating_sub(1)).sum();
    if repeated > 0 {
        let example = encoded
            .ids()
            .iter()
            .find(|id| counts.get(**id as usize).is_some_and(|n| *n > 1))
            .and_then(|id| encoded.value_of(*id));
        let example = match example {
            Some(pbi_engine::Value::DateTime(micros)) => date_text(*micros, false),
            _ => String::new(),
        };
        return Some(DateTableIssue::Duplicates {
            count: repeated,
            example,
        });
    }
    let time = |micros: i64| micros.rem_euclid(MICROS_PER_DAY);
    if let Some(&first) = dates.first()
        && let Some(&other) = dates.iter().find(|d| time(**d) != time(first))
    {
        return Some(DateTableIssue::MixedTimes {
            first: date_text(first, true),
            other: date_text(other, true),
        });
    }
    let day = |micros: i64| micros.div_euclid(MICROS_PER_DAY);
    let after = dates.windows(2).find_map(|pair| match pair {
        [a, b] if day(*b).saturating_sub(day(*a)) > 1 => Some(day(*a)),
        _ => None,
    })?;
    let (first, last) = (dates.first()?, dates.last()?);
    let span = day(*last).saturating_sub(day(*first)).saturating_add(1);
    let present = i64::try_from(dates.len()).unwrap_or(i64::MAX);
    Some(DateTableIssue::Gap {
        after: day_text(after),
        missing: day_text(after.saturating_add(1)),
        missing_days: span.saturating_sub(present),
    })
}

/// What the loaded data says about a column as a relationship key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyProfile {
    pub rows: usize,
    /// Distinct non-blank values.
    pub distinct: usize,
    /// Rows with a blank value.
    pub blanks: usize,
    /// Non-blank values on more than one row.
    pub duplicates: Option<DuplicateKeys>,
}

impl KeyProfile {
    /// Desktop's rule for the one side of a relationship: every value is
    /// unique and none is blank.
    pub fn can_be_one_side(&self) -> bool {
        self.duplicates.is_none() && self.blanks == 0
    }
}

/// The cardinality and cross-filter direction Desktop picks from the data
/// for a new relationship between two columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestedRelationship {
    pub from_cardinality: Cardinality,
    pub to_cardinality: Cardinality,
    pub cross_filtering_behavior: CrossFilter,
}

impl SuggestedRelationship {
    /// From whether each column can be a one side: one-to-one with filters
    /// both ways when both can, many-to-one or one-to-many towards the one
    /// that can, else many-to-many; single direction but for one-to-one.
    pub fn from_keys(from_unique: bool, to_unique: bool) -> Self {
        let cardinality = |unique: bool| {
            if unique {
                Cardinality::One
            } else {
                Cardinality::Many
            }
        };
        SuggestedRelationship {
            from_cardinality: cardinality(from_unique),
            to_cardinality: cardinality(to_unique),
            cross_filtering_behavior: if from_unique && to_unique {
                CrossFilter::BothDirections
            } else {
                CrossFilter::OneDirection
            },
        }
    }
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

    /// The loaded data of `table[column]` as a relationship key: duplicate
    /// non-blank values and blanks, or `None` when the table or column has
    /// no data loaded.
    ///
    /// # Errors
    /// An engine error encoding the column.
    pub fn key_profile(
        &self,
        table: &str,
        column: &str,
    ) -> Result<Option<KeyProfile>, SessionError> {
        let (snapshot, _) = self.base_snapshot_and_model();
        let Ok(data) = snapshot.table(table) else {
            return Ok(None);
        };
        if !data.is_loaded() || !data.has_column(column) {
            return Ok(None);
        }
        let encoded = data.encoded(column)?;
        Ok(Some(profile(&encoded)))
    }

    /// The cardinality and cross-filter direction Desktop preselects for a
    /// new relationship `from → to` from the loaded data (see
    /// [`SuggestedRelationship::from_keys`]), or `None` when either column
    /// has no data loaded.
    ///
    /// # Errors
    /// An engine error encoding a column.
    pub fn suggest_relationship(
        &self,
        from: &ColumnRef,
        to: &ColumnRef,
    ) -> Result<Option<SuggestedRelationship>, SessionError> {
        let (Some(f), Some(t)) = (
            self.key_profile(&from.table, &from.column)?,
            self.key_profile(&to.table, &to.column)?,
        ) else {
            return Ok(None);
        };
        Ok(Some(SuggestedRelationship::from_keys(
            f.can_be_one_side(),
            t.can_be_one_side(),
        )))
    }

    /// Desktop's checks of "Mark as date table" for `table[column]`: a date
    /// or date/time column of a table in the model (not a calculation group,
    /// not DirectQuery or remote) whose loaded values are not blank, unique,
    /// all at the same time of day, and contiguous (every day between the
    /// first and the last). Reports the first failing check, in that order;
    /// a table or column without loaded data is [`DateTableIssue::NotLoaded`].
    ///
    /// # Errors
    /// The table or column is not in the model; an engine error encoding the
    /// column.
    pub fn validate_date_table(
        &self,
        table: &str,
        column: &str,
    ) -> Result<DateTableCheck, SessionError> {
        let (snapshot, model) = self.base_snapshot_and_model();
        let t = model
            .table(table)
            .ok_or_else(|| SessionError::UnknownTable(table.to_owned()))?;
        let c = t
            .column(column)
            .ok_or_else(|| SessionError::UnknownColumn {
                table: table.to_owned(),
                column: column.to_owned(),
            })?;
        let mut check = DateTableCheck::default();
        let issue = match t.kind() {
            TableKind::CalculationGroup => Some(DateTableIssue::CalculationGroup),
            TableKind::Remote => Some(DateTableIssue::Remote),
            _ if c.data_type != DataType::DateTime => Some(DateTableIssue::NotDate {
                data_type: c.data_type.as_str().to_owned(),
            }),
            _ => None,
        };
        if issue.is_some() {
            check.issue = issue;
            return Ok(check);
        }
        let data = snapshot
            .table(&t.name)
            .ok()
            .filter(|d| d.is_loaded() && d.has_column(&c.name));
        let Some(data) = data else {
            check.issue = Some(DateTableIssue::NotLoaded);
            return Ok(check);
        };
        let encoded = data.encoded(&c.name)?;
        check.rows = encoded.len();
        let mut dates = Vec::with_capacity(encoded.cardinality());
        for value in encoded.values() {
            match value {
                pbi_engine::Value::DateTime(micros) => dates.push(*micros),
                pbi_engine::Value::Blank => {}
                other => {
                    check.issue = Some(DateTableIssue::NotDate {
                        data_type: other.value_type().name().to_ascii_lowercase(),
                    });
                    return Ok(check);
                }
            }
        }
        dates.sort_unstable();
        let day = |micros: &i64| day_text(micros.div_euclid(MICROS_PER_DAY));
        check.first = dates.first().map(day);
        check.last = dates.last().map(day);
        check.issue = date_table_issue(&encoded, &dates);
        Ok(check)
    }

    /// Dry-runs a relationship edit (create, update, delete, or a group of
    /// them) on a copy of the document and checks the result as Desktop
    /// does, without changing anything:
    ///
    /// - errors: what the model refuses (a relationship within one table,
    ///   two relationships joining the same columns, two active ones between
    ///   two tables, …; `REL001`), an active relationship that adds a second
    ///   active filter path between two tables (`REL002`), and, for a
    ///   relationship added or whose cardinality changed, a one side whose
    ///   loaded data has duplicate values (`REL003`) or blanks (`REL004`):
    ///   Desktop's "The cardinality you selected isn't valid for this
    ///   relationship";
    /// - warnings: a one side whose table has no data loaded, so its keys
    ///   could not be checked (`REL003`).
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
            let keys_changed = previous.is_none_or(|p| {
                p.from != r.from
                    || p.to != r.to
                    || p.from_cardinality != r.from_cardinality
                    || p.to_cardinality != r.to_cardinality
            });
            if keys_changed {
                self.check_keys(r, &mut check);
            }
        }
        check
    }

    /// `REL003`/`REL004` for the one side(s) of `r`.
    fn check_keys(&self, r: &Relationship, check: &mut RelationshipCheck) {
        const INVALID: &str = "The cardinality you selected isn't valid for this relationship";
        for end in one_sides(r) {
            let column = dax_column_ref(&end.table, &end.column);
            let issue = |code, message| EditIssue {
                code,
                message,
                object: Some(r.id),
            };
            match self.key_profile(&end.table, &end.column) {
                Ok(Some(p)) => {
                    if let Some(dup) = &p.duplicates {
                        check.errors.push(issue(
                            "REL003",
                            format!(
                                "{INVALID}: {column} has {} duplicate value(s) (for example '{}'), and the one side of {} needs unique values; use a many-to-many cardinality instead",
                                dup.count,
                                dup.example,
                                label(r)
                            ),
                        ));
                    } else if p.blanks > 0 {
                        check.errors.push(issue(
                            "REL004",
                            format!(
                                "{INVALID}: {column} has {} blank value(s), and the one side of {} cannot have blanks; use a many-to-many cardinality instead",
                                p.blanks,
                                label(r)
                            ),
                        ));
                    }
                }
                Ok(None) => check.warnings.push(issue(
                    "REL003",
                    format!(
                        "{column} has no data loaded, so the one side of {} was not checked for duplicate or blank values; refresh to check it",
                        label(r)
                    ),
                )),
                Err(e) => check.warnings.push(issue(
                    "REL003",
                    format!("the keys of {column} could not be checked: {e}"),
                )),
            }
        }
    }
}

/// The key profile of an encoded column.
pub(crate) fn profile(encoded: &pbi_engine::EncodedColumn) -> KeyProfile {
    let blank = encoded.blank_id();
    let mut seen = vec![false; encoded.cardinality()];
    let mut blanks = 0usize;
    let mut count = 0usize;
    let mut example = None;
    for &id in encoded.ids() {
        if Some(id) == blank {
            blanks += 1;
            continue;
        }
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
    KeyProfile {
        rows: encoded.len(),
        distinct: encoded
            .cardinality()
            .saturating_sub(usize::from(blank.is_some())),
        blanks,
        duplicates: example.map(|id| DuplicateKeys {
            count,
            example: encoded
                .value_of(id)
                .map(ToString::to_string)
                .unwrap_or_default(),
        }),
    }
}

/// `'Orders'[Ship Date] → 'Date'[Date]`.
pub(crate) fn label(r: &Relationship) -> String {
    format!(
        "{} → {}",
        dax_column_ref(&r.from.table, &r.from.column),
        dax_column_ref(&r.to.table, &r.to.column)
    )
}

/// The one side(s) of a relationship: none for many-to-many.
pub(crate) fn one_sides(r: &Relationship) -> Vec<&ColumnRef> {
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
pub(crate) fn ambiguity(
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
