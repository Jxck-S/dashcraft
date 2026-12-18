//! Groups and bins (Power BI Desktop's New group dialog, M10.8).
//!
//! A group or bin is a calculated column of the grouped column's table
//! with Desktop's grouping metadata:
//!
//! - a list group maps lists of values to group names, the other values to
//!   an "Other" group (or to themselves):
//!
//!   ```text
//!   SWITCH(
//!       TRUE,
//!       'Products'[Category] IN {"Camping",
//!           "Hiking"},
//!       "Outdoor",
//!       "Other"
//!   )
//!   ```
//!
//!   with `relatedColumnDetails` (grouped by the source column) and the
//!   JSON extended property `GroupingMetadata`;
//! - a bin rounds numbers (or dates) down to a multiple of the bin size:
//!
//!   ```text
//!   IF(
//!     ISBLANK('Products'[List Price]),
//!     BLANK(),
//!     INT('Products'[List Price] / 50) * 50
//!   )
//!   ```
//!
//!   with `GroupingMetadata` (`binningMetadata.binSize`) and the
//!   `GroupingDesignState` annotation (a semantic-query `Floor`, or a
//!   `Discretize` for bins by count).
//!
//! The number-bin shape is compared with a Desktop-saved sample; list
//! groups, date bins and bins by count follow the documented dialog and the
//! public semantic-query schema (their Desktop comparison, GT-4, is open).

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use pbi_dax::{BinaryOp, Expr, ExprKind, Number, UnaryOp, parse_expression};
use pbi_model::names::{dax_string_literal, is_valid_object_name, name_key, names_eq, tmdl_name};
use pbi_model::{
    Annotation, Column, DataType, PropValue, RawObject, SummarizeBy, Table, json_extended_property,
    set_json_extended_property,
};
use serde_json::{Value as Json, json};

/// The extended property holding a group's or bin's definition.
pub const GROUPING_METADATA: &str = "GroupingMetadata";
/// The annotation holding a bin's semantic-query design state.
pub const GROUPING_DESIGN_STATE: &str = "GroupingDesignState";

/// Most groups a list group can have.
pub const MAX_GROUPS: usize = 10_000;
/// Most values (over all groups) a list group can have.
pub const MAX_GROUP_VALUES: usize = 100_000;
/// Most bins a bin-by-count definition can ask for.
pub const MAX_BIN_COUNT: u32 = 100_000;

/// An invalid group definition, or a group column whose definition cannot
/// be read back.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct GroupingError(pub String);

fn err<T>(message: impl Into<String>) -> Result<T, GroupingError> {
    Err(GroupingError(message.into()))
}

/// A date and time of day (no time zone, whole seconds).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DateTimeParts {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl DateTimeParts {
    /// Parses `YYYY-MM-DD` or `YYYY-MM-DDThh:mm:ss` (a space instead of
    /// `T`, and a zero fraction, are accepted).
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (date, time) = match text.find(['T', ' ']) {
            Some(at) => (text.get(..at)?, Some(text.get(at + 1..)?)),
            None => (text, None),
        };
        let mut d = date.split('-');
        let year: i32 = d.next()?.parse().ok()?;
        let month: u32 = d.next()?.parse().ok()?;
        let day: u32 = d.next()?.parse().ok()?;
        if d.next().is_some() {
            return None;
        }
        let (mut hour, mut minute, mut second) = (0, 0, 0);
        if let Some(time) = time {
            let (hms, fraction) = match time.split_once('.') {
                Some((hms, f)) => (hms, Some(f)),
                None => (time, None),
            };
            if fraction.is_some_and(|f| f.is_empty() || f.chars().any(|c| c != '0')) {
                return None;
            }
            let mut t = hms.split(':');
            hour = t.next()?.parse().ok()?;
            minute = t.next()?.parse().ok()?;
            second = match t.next() {
                Some(s) => s.parse().ok()?,
                None => 0,
            };
            if t.next().is_some() {
                return None;
            }
        }
        let parts = Self {
            year,
            month,
            day,
            hour,
            minute,
            second,
        };
        parts.is_valid().then_some(parts)
    }

    fn is_valid(&self) -> bool {
        (1..=9999).contains(&self.year)
            && (1..=12).contains(&self.month)
            && self.day >= 1
            && self.day <= days_in_month(self.year, self.month)
            && self.hour < 24
            && self.minute < 60
            && self.second < 60
    }

    /// `YYYY-MM-DDThh:mm:ss`.
    pub fn iso(&self) -> String {
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }

    fn has_time(&self) -> bool {
        self.hour != 0 || self.minute != 0 || self.second != 0
    }
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        _ => 0,
    }
}

/// A value of the grouped column in a list group.
#[derive(Debug, Clone, PartialEq)]
pub enum GroupValue {
    /// BLANK (`(Blank)` in Desktop's dialog).
    Blank,
    Text(String),
    Integer(i64),
    Number(f64),
    Boolean(bool),
    DateTime(DateTimeParts),
}

impl GroupValue {
    /// The value for a column of `data_type` from JSON: `null` is BLANK,
    /// text columns take strings, numeric columns numbers, date columns
    /// `YYYY-MM-DD[Thh:mm:ss]` strings and true/false columns booleans.
    pub fn from_json(value: &Json, data_type: &DataType) -> Result<Self, GroupingError> {
        let kind = source_kind(data_type)?;
        let wrong = || {
            err(format!(
                "{value} is not a value of a {} column",
                data_type.as_str()
            ))
        };
        Ok(match (kind, value) {
            (_, Json::Null) => GroupValue::Blank,
            (SourceKind::Text, Json::String(s)) => GroupValue::Text(s.clone()),
            (SourceKind::Integer, Json::Number(n)) => match n.as_i64() {
                Some(i) => GroupValue::Integer(i),
                None => match n.as_f64() {
                    Some(f) if f.fract() == 0.0 && f.abs() < 9.0e15 => {
                        GroupValue::Integer(f as i64)
                    }
                    _ => return wrong(),
                },
            },
            (SourceKind::Number, Json::Number(n)) => match (n.as_i64(), n.as_f64()) {
                (Some(i), _) => GroupValue::Integer(i),
                (None, Some(f)) if f.is_finite() => GroupValue::Number(f),
                _ => return wrong(),
            },
            (SourceKind::DateTime, Json::String(s)) => match DateTimeParts::parse(s) {
                Some(parts) => GroupValue::DateTime(parts),
                None => {
                    return err(format!(
                        "{value} is not a date: use YYYY-MM-DD or YYYY-MM-DDThh:mm:ss"
                    ));
                }
            },
            (SourceKind::Boolean, Json::Bool(b)) => GroupValue::Boolean(*b),
            _ => return wrong(),
        })
    }

    /// JSON form: `null`, a string, a number, a boolean, or
    /// `YYYY-MM-DDThh:mm:ss`.
    pub fn to_json(&self) -> Json {
        match self {
            GroupValue::Blank => Json::Null,
            GroupValue::Text(s) => Json::String(s.clone()),
            GroupValue::Integer(i) => Json::from(*i),
            GroupValue::Number(f) => {
                serde_json::Number::from_f64(*f).map_or(Json::Null, Json::Number)
            }
            GroupValue::Boolean(b) => Json::Bool(*b),
            GroupValue::DateTime(parts) => Json::String(parts.iso()),
        }
    }

    /// The DAX literal (`None` for BLANK).
    fn dax(&self) -> Option<String> {
        Some(match self {
            GroupValue::Blank => return None,
            GroupValue::Text(s) => dax_string_literal(s),
            GroupValue::Integer(i) => i.to_string(),
            GroupValue::Number(f) => number_text(*f),
            GroupValue::Boolean(true) => "TRUE()".to_owned(),
            GroupValue::Boolean(false) => "FALSE()".to_owned(),
            GroupValue::DateTime(p) => {
                let mut text = format!("DATE({}, {}, {})", p.year, p.month, p.day);
                if p.has_time() {
                    let _ = write!(text, " + TIME({}, {}, {})", p.hour, p.minute, p.second);
                }
                text
            }
        })
    }

    /// Hash key under which equal values meet: text case-insensitively
    /// ([`name_key`]), numbers by value (`1` and `1.0` are the same).
    fn key(&self) -> ValueKey {
        match self {
            GroupValue::Blank => ValueKey::Blank,
            GroupValue::Text(s) => ValueKey::Text(name_key(s)),
            GroupValue::Integer(i) => ValueKey::Integer(*i),
            // Whole numbers in the i64 range meet the equal integers; -0.0
            // is 0.
            GroupValue::Number(f) if f.fract() == 0.0 && f.abs() < 9.2e18 => {
                ValueKey::Integer(*f as i64)
            }
            GroupValue::Number(f) => ValueKey::Number(f.to_bits()),
            GroupValue::Boolean(b) => ValueKey::Boolean(*b),
            GroupValue::DateTime(parts) => ValueKey::DateTime(*parts),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum ValueKey {
    Blank,
    Text(String),
    Integer(i64),
    /// Bits of a finite number with a fraction.
    Number(u64),
    Boolean(bool),
    DateTime(DateTimeParts),
}

/// A named list of values of a list group.
#[derive(Debug, Clone, PartialEq)]
pub struct ListGroup {
    pub name: String,
    pub values: Vec<GroupValue>,
}

/// The unit of a bin size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BinUnit {
    /// A number (numeric columns).
    Number,
    Year,
    Month,
    Day,
    Hour,
    Minute,
    Second,
}

impl BinUnit {
    pub const DATE_UNITS: [BinUnit; 6] = [
        BinUnit::Year,
        BinUnit::Month,
        BinUnit::Day,
        BinUnit::Hour,
        BinUnit::Minute,
        BinUnit::Second,
    ];

    /// `binningMetadata.binSize.unit` (0 for numbers; the date codes are
    /// not confirmed against Desktop, GT-4).
    fn metadata_code(self) -> u64 {
        match self {
            BinUnit::Number => 0,
            BinUnit::Year => 1,
            BinUnit::Month => 2,
            BinUnit::Day => 3,
            BinUnit::Hour => 4,
            BinUnit::Minute => 5,
            BinUnit::Second => 6,
        }
    }

    fn from_metadata_code(code: u64) -> Option<Self> {
        Some(match code {
            0 => BinUnit::Number,
            1 => BinUnit::Year,
            2 => BinUnit::Month,
            3 => BinUnit::Day,
            4 => BinUnit::Hour,
            5 => BinUnit::Minute,
            6 => BinUnit::Second,
            _ => return None,
        })
    }

    /// The semantic-query `TimeUnit` of a `Floor` (public schema: Day 0,
    /// Week 1, Month 2, Year 3, Decade 4, Second 5, Minute 6, Hour 7).
    fn time_unit(self) -> Option<u64> {
        match self {
            BinUnit::Number => None,
            BinUnit::Day => Some(0),
            BinUnit::Month => Some(2),
            BinUnit::Year => Some(3),
            BinUnit::Second => Some(5),
            BinUnit::Minute => Some(6),
            BinUnit::Hour => Some(7),
        }
    }

    fn from_time_unit(code: u64) -> Option<Self> {
        Some(match code {
            0 => BinUnit::Day,
            2 => BinUnit::Month,
            3 => BinUnit::Year,
            5 => BinUnit::Second,
            6 => BinUnit::Minute,
            7 => BinUnit::Hour,
            _ => return None,
        })
    }

    /// Units per day of the sub-day units.
    fn per_day(self) -> Option<u32> {
        match self {
            BinUnit::Hour => Some(24),
            BinUnit::Minute => Some(1440),
            BinUnit::Second => Some(86_400),
            _ => None,
        }
    }
}

/// What a group column does with its source column's values.
#[derive(Debug, Clone, PartialEq)]
pub enum Grouping {
    /// Lists of values; `other` names the group of the remaining values
    /// (`None`: they keep their own value).
    List {
        groups: Vec<ListGroup>,
        other: Option<String>,
    },
    /// Equal-size bins starting at multiples of `size` (in `unit`);
    /// `count` records a bin-by-count definition (its size was computed
    /// from the data when it was created).
    Bins {
        size: f64,
        unit: BinUnit,
        count: Option<u32>,
    },
}

/// A group column's definition: its source column (same table) and its
/// grouping.
#[derive(Debug, Clone, PartialEq)]
pub struct GroupDefinition {
    pub source_column: String,
    pub grouping: Grouping,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SourceKind {
    Text,
    Integer,
    Number,
    DateTime,
    Boolean,
}

fn source_kind(data_type: &DataType) -> Result<SourceKind, GroupingError> {
    Ok(match data_type {
        DataType::String => SourceKind::Text,
        DataType::Int64 => SourceKind::Integer,
        DataType::Double | DataType::Decimal => SourceKind::Number,
        DataType::DateTime => SourceKind::DateTime,
        DataType::Boolean => SourceKind::Boolean,
        other => {
            return err(format!(
                "columns of type {} cannot be grouped",
                other.as_str()
            ));
        }
    })
}

/// The default name of a new group column: `<column> (groups)` or
/// `<column> (bins)`.
pub fn default_name(source_column: &str, grouping: &Grouping) -> String {
    match grouping {
        Grouping::List { .. } => format!("{source_column} (groups)"),
        Grouping::Bins { .. } => format!("{source_column} (bins)"),
    }
}

/// `'Table'[Column]`: Desktop quotes the table of a group's references.
fn column_ref(table: &str, column: &str) -> String {
    format!(
        "'{}'[{}]",
        table.replace('\'', "''"),
        column.replace(']', "]]")
    )
}

/// Shortest text of a finite number (`5`, `0.25`, `-12.5`).
fn number_text(f: f64) -> String {
    if f.fract() == 0.0 && f.abs() < 1.0e15 {
        format!("{f:.0}")
    } else {
        format!("{f}")
    }
}

/// Checks `grouping` for a column of `data_type`.
///
/// # Errors
/// A grouping the column cannot have: bins of text, a non-positive size, a
/// date unit for numbers, an empty or repeated group, a value in two groups.
pub fn validate(data_type: &DataType, grouping: &Grouping) -> Result<(), GroupingError> {
    let kind = source_kind(data_type)?;
    match grouping {
        Grouping::Bins { size, unit, count } => {
            if !matches!(
                kind,
                SourceKind::Integer | SourceKind::Number | SourceKind::DateTime
            ) {
                return err(format!(
                    "only number and date columns have bins (this column is {})",
                    data_type.as_str()
                ));
            }
            if !size.is_finite() || *size <= 0.0 {
                return err("the bin size must be a positive number");
            }
            if count.is_some_and(|c| c == 0 || c > MAX_BIN_COUNT) {
                return err(format!("the bin count must be 1 to {MAX_BIN_COUNT}"));
            }
            match (kind, unit) {
                (SourceKind::DateTime, BinUnit::Number) => {
                    return err("date bins need a unit: year, month, day, hour, minute or second");
                }
                (SourceKind::Integer | SourceKind::Number, u) if *u != BinUnit::Number => {
                    return err("number bins have no date unit");
                }
                (SourceKind::DateTime, u) if u.per_day().is_none() && size.fract() != 0.0 => {
                    return err("year, month and day bins have a whole-number size");
                }
                _ => {}
            }
            if *size > 1.0e15 {
                return err("the bin size is too large");
            }
        }
        Grouping::List { groups, other } => {
            if groups.is_empty() {
                return err("a list group needs at least one group");
            }
            if groups.len() > MAX_GROUPS {
                return err(format!("a list group has at most {MAX_GROUPS} groups"));
            }
            let total: usize = groups.iter().map(|g| g.values.len()).sum();
            if total > MAX_GROUP_VALUES {
                return err(format!(
                    "a list group has at most {MAX_GROUP_VALUES} values"
                ));
            }
            let mut names: HashSet<String> = HashSet::with_capacity(groups.len());
            for group in groups {
                if !is_valid_object_name(&group.name) {
                    return err("group names cannot be blank or hold line breaks");
                }
                if !names.insert(name_key(&group.name)) {
                    return err(format!("two groups are named '{}'", group.name));
                }
                if group.values.is_empty() {
                    return err(format!("the group '{}' has no values", group.name));
                }
            }
            if let Some(other) = other {
                if !is_valid_object_name(other) {
                    return err("the Other group's name cannot be blank or hold line breaks");
                }
                if names.contains(&name_key(other)) {
                    return err(format!("'{other}' names a group and the Other group"));
                }
            }
            let mut seen: HashMap<ValueKey, &str> = HashMap::with_capacity(total);
            for group in groups {
                for value in &group.values {
                    if let GroupValue::Number(f) = value
                        && !f.is_finite()
                    {
                        return err("group values must be finite numbers");
                    }
                    let fits = matches!(
                        (kind, value),
                        (_, GroupValue::Blank)
                            | (SourceKind::Text, GroupValue::Text(_))
                            | (
                                SourceKind::Integer | SourceKind::Number,
                                GroupValue::Integer(_)
                            )
                            | (SourceKind::Number, GroupValue::Number(_))
                            | (SourceKind::DateTime, GroupValue::DateTime(_))
                            | (SourceKind::Boolean, GroupValue::Boolean(_))
                    );
                    if !fits {
                        return err(format!(
                            "{} is not a value of a {} column",
                            value.to_json(),
                            data_type.as_str()
                        ));
                    }
                    if let Some(first) = seen.insert(value.key(), &group.name) {
                        return err(format!(
                            "{} is in two groups: '{first}' and '{}'",
                            value.to_json(),
                            group.name
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

/// The DAX expression of a group column on `table[column]` (of
/// `data_type`).
///
/// # Errors
/// As [`validate`].
pub fn expression(
    table: &str,
    column: &str,
    data_type: &DataType,
    grouping: &Grouping,
) -> Result<String, GroupingError> {
    validate(data_type, grouping)?;
    let x = column_ref(table, column);
    Ok(match grouping {
        Grouping::List { groups, other } => {
            let mut out = String::from("SWITCH(\n\tTRUE,\n");
            for group in groups {
                let blank = group.values.contains(&GroupValue::Blank);
                let literals: Vec<String> =
                    group.values.iter().filter_map(GroupValue::dax).collect();
                let mut cond = String::new();
                if blank {
                    let _ = write!(cond, "ISBLANK({x})");
                }
                if !literals.is_empty() {
                    if blank {
                        cond.push_str(" || ");
                    }
                    let _ = write!(cond, "{x} IN {{{}}}", literals.join(",\n\t\t"));
                }
                let _ = writeln!(out, "\t{cond},");
                let _ = writeln!(out, "\t{},", dax_string_literal(&group.name));
            }
            let fallback = match (other, source_kind(data_type)?) {
                (Some(other), _) => dax_string_literal(other),
                (None, SourceKind::Text) => x,
                (None, _) => format!("CONVERT({x}, STRING)"),
            };
            let _ = write!(out, "\t{fallback}\n)");
            out
        }
        Grouping::Bins { size, unit, .. } => {
            let s = number_text(*size);
            let bin = match unit {
                BinUnit::Number => format!("INT({x} / {s}) * {s}"),
                BinUnit::Year => format!("DATE(INT(YEAR({x}) / {s}) * {s}, 1, 1)"),
                BinUnit::Month => format!(
                    "VAR __month = INT((YEAR({x}) * 12 + MONTH({x}) - 1) / {s}) * {s}\n  RETURN DATE(INT(__month / 12), MOD(__month, 12) + 1, 1)"
                ),
                BinUnit::Day => format!("CONVERT(INT(CONVERT({x}, DOUBLE) / {s}) * {s}, DATETIME)"),
                BinUnit::Hour | BinUnit::Minute | BinUnit::Second => {
                    let per_day = unit.per_day().unwrap_or(1);
                    format!(
                        "CONVERT(INT(ROUND(CONVERT({x}, DOUBLE) * {per_day}, 9) / {s}) * {s} / {per_day}, DATETIME)"
                    )
                }
            };
            format!("IF(\n  ISBLANK({x}),\n  BLANK(),\n  {bin}\n)")
        }
    })
}

fn column_field(table: &str, column: &str) -> Json {
    json!({"Column": {"Expression": {"SourceRef": {"Entity": table}}, "Property": column}})
}

/// The `GroupingMetadata` extended property.
pub fn grouping_metadata(table: &str, column: &str, grouping: &Grouping) -> Json {
    let mut out = json!({
        "version": 0,
        "groupedColumns": [column_field(table, column)],
    });
    if let (Grouping::Bins { size, unit, .. }, Json::Object(map)) = (grouping, &mut out) {
        map.insert(
            "binningMetadata".into(),
            json!({"binSize": {"value": size, "unit": unit.metadata_code()}}),
        );
    }
    out
}

/// The `GroupingDesignState` annotation of a bin (`None` for list groups).
pub fn design_state(table: &str, column: &str, grouping: &Grouping) -> Option<Json> {
    let Grouping::Bins { size, unit, count } = grouping else {
        return None;
    };
    let alias: String = table
        .chars()
        .find(|c| c.is_alphanumeric())
        .map_or_else(|| "t".to_owned(), |c| c.to_lowercase().collect());
    let field =
        json!({"Column": {"Expression": {"SourceRef": {"Source": alias}}, "Property": column}});
    let item = match count {
        Some(count) => json!({"Discretize": {"Expression": field, "Count": count}}),
        None => {
            let mut floor = json!({"Expression": field, "Size": size});
            if let (Some(code), Json::Object(map)) = (unit.time_unit(), &mut floor) {
                map.insert("TimeUnit".into(), Json::from(code));
            }
            json!({"Floor": floor})
        }
    };
    Some(json!({
        "Version": 0,
        "Sources": [{"Name": alias, "Entity": table}],
        "GroupedColumns": [field],
        "BinItem": {"Expression": item},
    }))
}

/// The data type of a group column on a column of `data_type`: text for
/// list groups, dates for date bins, whole numbers for whole-size number
/// bins, else decimal numbers.
pub fn result_type(data_type: &DataType, grouping: &Grouping) -> DataType {
    match grouping {
        Grouping::List { .. } => DataType::String,
        Grouping::Bins { .. } if *data_type == DataType::DateTime => DataType::DateTime,
        Grouping::Bins { size, .. } if size.fract() == 0.0 => DataType::Int64,
        Grouping::Bins { .. } => DataType::Double,
    }
}

fn is_related_column_details(key: &str) -> bool {
    key.eq_ignore_ascii_case("relatedColumnDetails")
}

/// The group column `name` on `table[source]`: a new calculated column
/// (`existing: None`; the caller sets its lineage tag), or `existing`
/// redefined, keeping its id, name, lineage tag, description, folder,
/// visibility, summarization and other properties.
///
/// # Errors
/// As [`validate`]; an invalid name.
pub fn group_column(
    table: &str,
    source: &Column,
    name: &str,
    grouping: &Grouping,
    existing: Option<&Column>,
) -> Result<Column, GroupingError> {
    if !is_valid_object_name(name) {
        return err("the group name cannot be blank or hold line breaks");
    }
    let expr = expression(table, &source.name, &source.data_type, grouping)?;
    let data_type = result_type(&source.data_type, grouping);
    let mut column = match existing {
        Some(existing) => {
            let mut c = existing.clone();
            if c.data_type != data_type {
                c.format_string = None;
            }
            c.data_type = data_type.clone();
            c.kind = pbi_model::ColumnKind::Calculated { expression: expr };
            c
        }
        None => {
            let mut c = Column::calculated(name, data_type.clone(), expr);
            c.is_data_type_inferred = true;
            c.summarize_by = Some(SummarizeBy::None);
            c.annotations
                .push(Annotation::new("SummarizationSetBy", "Automatic"));
            c
        }
    };
    if matches!(grouping, Grouping::Bins { .. }) && column.format_string.is_none() {
        column.format_string = source.format_string.clone();
    }

    // relatedColumnDetails: a list group is grouped by its source column.
    let details = match grouping {
        Grouping::List { .. } => {
            let mut properties = pbi_model::PropertyBag::new();
            properties.insert(
                "groupByColumn".to_owned(),
                PropValue::Text(tmdl_name(&source.name).into_owned()),
            );
            Some(PropValue::Object(Box::new(RawObject {
                properties,
                ..RawObject::default()
            })))
        }
        Grouping::Bins { .. } => None,
    };
    let at = column
        .extra
        .keys()
        .position(|k| is_related_column_details(k));
    match (at, details) {
        (Some(at), Some(details)) => {
            if let Some((_, value)) = column.extra.get_index_mut(at) {
                *value = details;
            }
        }
        (Some(at), None) => {
            column.extra.shift_remove_index(at);
        }
        (None, Some(details)) => {
            let before = column.extra.keys().position(|k| {
                k == pbi_model::TMDL_EXTENDED_PROPERTY || k == pbi_model::TMSL_EXTENDED_PROPERTIES
            });
            let at = before.unwrap_or(column.extra.len());
            column
                .extra
                .shift_insert(at, "relatedColumnDetails".to_owned(), details);
        }
        (None, None) => {}
    }
    set_json_extended_property(
        &mut column.extra,
        GROUPING_METADATA,
        Some(grouping_metadata(table, &source.name, grouping)),
    );

    let state = design_state(table, &source.name, grouping)
        .map(|s| serde_json::to_string(&s).unwrap_or_default());
    let at = column
        .annotations
        .iter()
        .position(|a| names_eq(&a.name, GROUPING_DESIGN_STATE));
    match (at, state) {
        (Some(at), Some(state)) => {
            if let Some(a) = column.annotations.get_mut(at) {
                a.value = state;
            }
        }
        (Some(at), None) => {
            column.annotations.remove(at);
        }
        // Power BI Desktop writes it before `SummarizationSetBy`.
        (None, Some(state)) => {
            let at = column
                .annotations
                .iter()
                .position(|a| names_eq(&a.name, "SummarizationSetBy"))
                .unwrap_or(column.annotations.len());
            column
                .annotations
                .insert(at, Annotation::new(GROUPING_DESIGN_STATE, state));
        }
        (None, None) => {}
    }
    Ok(column)
}

/// Whether `column` is a group or bin (it has `GroupingMetadata`).
pub fn is_group_column(column: &Column) -> bool {
    column.is_calculated() && json_extended_property(&column.extra, GROUPING_METADATA).is_some()
}

/// Reads a group column's definition back: `Ok(None)` for other columns.
///
/// # Errors
/// A group column whose metadata or expression is not one this module
/// writes (edited by hand, or a shape not supported yet).
pub fn read(column: &Column) -> Result<Option<GroupDefinition>, GroupingError> {
    if !column.is_calculated() {
        return Ok(None);
    }
    let Some(metadata) = json_extended_property(&column.extra, GROUPING_METADATA) else {
        return Ok(None);
    };
    let source_column = metadata
        .pointer("/groupedColumns/0/Column/Property")
        .and_then(Json::as_str)
        .map(str::to_owned);
    let Some(source_column) = source_column else {
        return err("the group's metadata names no grouped column");
    };
    if let Some(bin) = metadata.pointer("/binningMetadata/binSize") {
        let size = bin.get("value").and_then(Json::as_f64);
        let Some(size) = size.filter(|s| s.is_finite() && *s > 0.0) else {
            return err("the bin's metadata has no valid bin size");
        };
        let state: Option<Json> =
            pbi_model::props::find_annotation(&column.annotations, GROUPING_DESIGN_STATE)
                .and_then(|s| serde_json::from_str(s).ok());
        let item = state
            .as_ref()
            .and_then(|s| s.pointer("/BinItem/Expression"));
        let count = item
            .and_then(|i| i.pointer("/Discretize/Count"))
            .and_then(Json::as_u64)
            .and_then(|c| u32::try_from(c).ok());
        let unit = item
            .and_then(|i| i.pointer("/Floor/TimeUnit"))
            .and_then(Json::as_u64)
            .and_then(BinUnit::from_time_unit)
            .or_else(|| {
                bin.get("unit")
                    .and_then(Json::as_u64)
                    .and_then(BinUnit::from_metadata_code)
            });
        let Some(unit) = unit else {
            return err("the bin's unit is not one DashCraft knows");
        };
        return Ok(Some(GroupDefinition {
            source_column,
            grouping: Grouping::Bins { size, unit, count },
        }));
    }
    let expression = column.expression().unwrap_or_default();
    let parsed = parse_expression(expression)
        .map_err(|e| GroupingError(format!("the group's expression does not parse: {e}")))?;
    match parse_switch(&parsed) {
        Some((groups, other)) => Ok(Some(GroupDefinition {
            source_column,
            grouping: Grouping::List { groups, other },
        })),
        None => err("the group's expression is not a list of groups DashCraft can edit"),
    }
}

/// The source column of group column `column` of `table`: the column its
/// metadata names or, when no column has that name (metadata a rename or a
/// hand edit did not update), the column of `table` its expression refers
/// to first.
pub fn source_in<'a>(
    table: &'a Table,
    column: &Column,
    definition: &GroupDefinition,
) -> Option<&'a Column> {
    if let Some(source) = table.column(&definition.source_column) {
        return Some(source);
    }
    let parsed = parse_expression(column.expression()?).ok()?;
    let mut stack = vec![&parsed];
    while let Some(expr) = stack.pop() {
        if let ExprKind::ColumnRef {
            table: owner,
            column: name,
        } = &expr.kind
            && owner.as_deref().is_none_or(|t| names_eq(t, &table.name))
            && let Some(source) = table
                .column(name)
                .filter(|c| !names_eq(&c.name, &column.name))
        {
            return Some(source);
        }
        stack.extend(expr.children().into_iter().rev());
    }
    None
}

fn unparen(mut expr: &Expr) -> &Expr {
    while let ExprKind::Paren(inner) = &expr.kind {
        expr = inner;
    }
    expr
}

type ParsedList = (Vec<ListGroup>, Option<String>);

fn parse_switch(expr: &Expr) -> Option<ParsedList> {
    let ExprKind::Call { name, args, .. } = &unparen(expr).kind else {
        return None;
    };
    if name != "SWITCH" || !matches!(unparen(args.first()?).kind, ExprKind::Boolean(true)) {
        return None;
    }
    let rest = args.get(1..)?;
    let mut groups = Vec::new();
    let (pairs, remainder) = rest.as_chunks::<2>();
    for [cond, result] in pairs {
        let ExprKind::String(name) = &unparen(result).kind else {
            return None;
        };
        let mut values = Vec::new();
        parse_condition(cond, &mut values)?;
        groups.push(ListGroup {
            name: name.clone(),
            values,
        });
    }
    let other = match remainder {
        [] => None,
        [fallback] => match &unparen(fallback).kind {
            ExprKind::String(other) => Some(other.clone()),
            _ => None,
        },
        _ => return None,
    };
    Some((groups, other))
}

fn parse_condition(expr: &Expr, out: &mut Vec<GroupValue>) -> Option<()> {
    match &unparen(expr).kind {
        ExprKind::Binary {
            op: BinaryOp::Or,
            lhs,
            rhs,
        } => {
            parse_condition(lhs, out)?;
            parse_condition(rhs, out)
        }
        ExprKind::Call { name, args, .. } if name == "ISBLANK" && args.len() == 1 => {
            out.push(GroupValue::Blank);
            Some(())
        }
        ExprKind::Binary {
            op: BinaryOp::In,
            rhs,
            ..
        } => {
            let ExprKind::TableConstructor { rows } = &unparen(rhs).kind else {
                return None;
            };
            for row in rows {
                let [value] = row.as_slice() else {
                    return None;
                };
                out.push(parse_literal(value)?);
            }
            Some(())
        }
        _ => None,
    }
}

fn parse_literal(expr: &Expr) -> Option<GroupValue> {
    Some(match &unparen(expr).kind {
        ExprKind::String(s) => GroupValue::Text(s.clone()),
        ExprKind::Number(Number::Integer(i)) => GroupValue::Integer(*i),
        ExprKind::Number(Number::Decimal(f)) => GroupValue::Number(*f),
        ExprKind::Boolean(b) => GroupValue::Boolean(*b),
        ExprKind::Unary {
            op: UnaryOp::Minus,
            expr,
        } => match parse_literal(expr)? {
            GroupValue::Integer(i) => GroupValue::Integer(i.checked_neg()?),
            GroupValue::Number(f) => GroupValue::Number(-f),
            _ => return None,
        },
        ExprKind::Call { name, args, .. } if name == "DATE" => {
            let [y, m, d] = int_args(args)?;
            GroupValue::DateTime(date_time([y, m, d, 0, 0, 0])?)
        }
        ExprKind::Binary {
            op: BinaryOp::Add,
            lhs,
            rhs,
        } => {
            let (
                ExprKind::Call {
                    name: dn, args: da, ..
                },
                ExprKind::Call {
                    name: tn, args: ta, ..
                },
            ) = (&unparen(lhs).kind, &unparen(rhs).kind)
            else {
                return None;
            };
            if dn != "DATE" || tn != "TIME" {
                return None;
            }
            let [y, m, d] = int_args(da)?;
            let [h, mi, s] = int_args(ta)?;
            GroupValue::DateTime(date_time([y, m, d, h, mi, s])?)
        }
        _ => return None,
    })
}

fn int_args(args: &[Expr]) -> Option<[i64; 3]> {
    let mut out = [0; 3];
    if args.len() != 3 {
        return None;
    }
    for (slot, arg) in out.iter_mut().zip(args) {
        let ExprKind::Number(Number::Integer(i)) = unparen(arg).kind else {
            return None;
        };
        *slot = i;
    }
    Some(out)
}

fn date_time([y, m, d, h, mi, s]: [i64; 6]) -> Option<DateTimeParts> {
    let parts = DateTimeParts {
        year: i32::try_from(y).ok()?,
        month: u32::try_from(m).ok()?,
        day: u32::try_from(d).ok()?,
        hour: u32::try_from(h).ok()?,
        minute: u32::try_from(mi).ok()?,
        second: u32::try_from(s).ok()?,
    };
    parts.is_valid().then_some(parts)
}

/// Rounds to 12 significant digits (drops floating-point noise such as
/// `0.30000000000000004`).
fn tidy(x: f64) -> f64 {
    format!("{x:.11e}").parse().unwrap_or(x)
}

/// The bin size that splits `min..=max` into `count` bins: the span over
/// the count, rounded up to a whole number for whole-number columns
/// (`whole`); 1 when the span is empty.
pub fn number_bin_size(min: f64, max: f64, count: u32, whole: bool) -> f64 {
    let span = max - min;
    if !span.is_finite() || span <= 0.0 || count == 0 {
        return 1.0;
    }
    let size = tidy(span / f64::from(count));
    if whole { size.ceil().max(1.0) } else { size }
}

/// The bin size and unit that split a span of `span_days` days into
/// `count` bins: whole days when a bin is at least a day, else whole
/// hours, minutes or seconds.
pub fn date_bin_size(span_days: f64, count: u32) -> (f64, BinUnit) {
    if !span_days.is_finite() || span_days <= 0.0 || count == 0 {
        return (1.0, BinUnit::Day);
    }
    let per_bin = span_days / f64::from(count);
    if per_bin >= 1.0 {
        return (tidy(per_bin).ceil(), BinUnit::Day);
    }
    for unit in [BinUnit::Hour, BinUnit::Minute] {
        let size = per_bin * f64::from(unit.per_day().unwrap_or(1));
        if size >= 1.0 {
            return (tidy(size).ceil(), unit);
        }
    }
    ((tidy(per_bin * 86_400.0).ceil()).max(1.0), BinUnit::Second)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn text(values: &[&str]) -> Vec<GroupValue> {
        values
            .iter()
            .map(|v| GroupValue::Text((*v).to_owned()))
            .collect()
    }

    fn outdoor() -> Grouping {
        Grouping::List {
            groups: vec![
                ListGroup {
                    name: "Outdoor".into(),
                    values: text(&["Camping", "Hiking"]),
                },
                ListGroup {
                    name: "Water \"wet\"".into(),
                    values: vec![GroupValue::Blank, GroupValue::Text("Paddling".into())],
                },
            ],
            other: Some("Other".into()),
        }
    }

    #[test]
    fn list_groups_are_switch_expressions_that_read_back() {
        let source = Column::data("Category", DataType::String);
        let grouping = outdoor();
        let column =
            group_column("Products", &source, "Category (groups)", &grouping, None).unwrap();
        assert_eq!(
            column.expression().unwrap(),
            "SWITCH(\n\tTRUE,\n\t'Products'[Category] IN {\"Camping\",\n\t\t\"Hiking\"},\n\t\"Outdoor\",\n\tISBLANK('Products'[Category]) || 'Products'[Category] IN {\"Paddling\"},\n\t\"Water \"\"wet\"\"\",\n\t\"Other\"\n)"
        );
        assert_eq!(column.data_type, DataType::String);
        assert_eq!(column.summarize_by, Some(SummarizeBy::None));
        assert_eq!(column.group_by_columns(), ["Category"]);
        assert_eq!(
            json_extended_property(&column.extra, GROUPING_METADATA).unwrap(),
            json!({"version": 0, "groupedColumns": [{"Column": {"Expression": {"SourceRef": {"Entity": "Products"}}, "Property": "Category"}}]})
        );
        assert!(
            pbi_model::props::find_annotation(&column.annotations, GROUPING_DESIGN_STATE).is_none()
        );
        assert!(is_group_column(&column));
        let read_back = read(&column).unwrap().unwrap();
        assert_eq!(read_back.source_column, "Category");
        assert_eq!(read_back.grouping, grouping);

        // Without an Other group the other values keep their own value.
        let mut keep = grouping.clone();
        if let Grouping::List { other, .. } = &mut keep {
            *other = None;
        }
        let e = expression("Products", "Category", &DataType::String, &keep).unwrap();
        assert!(e.ends_with("\t'Products'[Category]\n)"), "{e}");
        let e = expression(
            "T",
            "N",
            &DataType::Int64,
            &Grouping::List {
                groups: vec![ListGroup {
                    name: "Low".into(),
                    values: vec![GroupValue::Integer(-1), GroupValue::Integer(2)],
                }],
                other: None,
            },
        )
        .unwrap();
        assert!(
            e.contains("'T'[N] IN {-1,\n\t\t2}") && e.ends_with("CONVERT('T'[N], STRING)\n)"),
            "{e}"
        );
    }

    #[test]
    fn values_of_every_type_round_trip() {
        let date = |s: &str| GroupValue::DateTime(DateTimeParts::parse(s).unwrap());
        for (data_type, values) in [
            (
                DataType::Double,
                vec![
                    GroupValue::Number(19.99),
                    GroupValue::Integer(5),
                    GroupValue::Number(-0.5),
                ],
            ),
            (
                DataType::Boolean,
                // BLANK reads back first (its ISBLANK test leads).
                vec![GroupValue::Blank, GroupValue::Boolean(true)],
            ),
            (
                DataType::DateTime,
                vec![date("2024-02-29"), date("2023-12-31T23:59:30")],
            ),
        ] {
            let grouping = Grouping::List {
                groups: vec![ListGroup {
                    name: "G".into(),
                    values,
                }],
                other: Some("Rest".into()),
            };
            let source = Column::data("C", data_type);
            let column = group_column("T", &source, "C (groups)", &grouping, None).unwrap();
            assert_eq!(
                read(&column).unwrap().unwrap().grouping,
                grouping,
                "{:?}",
                column.expression()
            );
        }
        assert_eq!(
            GroupValue::from_json(&json!("2024-01-02T03:04:05"), &DataType::DateTime)
                .unwrap()
                .to_json(),
            json!("2024-01-02T03:04:05")
        );
        assert_eq!(
            GroupValue::from_json(&json!("2024-01-02"), &DataType::DateTime)
                .unwrap()
                .dax()
                .unwrap(),
            "DATE(2024, 1, 2)"
        );
        assert!(GroupValue::from_json(&json!("2024-02-30"), &DataType::DateTime).is_err());
        assert!(
            GroupValue::from_json(&json!("2024-01-02T00:00:00.5"), &DataType::DateTime).is_err()
        );
        assert!(GroupValue::from_json(&json!(1.5), &DataType::Int64).is_err());
        assert!(GroupValue::from_json(&json!(1), &DataType::String).is_err());
        assert_eq!(
            GroupValue::from_json(&json!(2.0), &DataType::Int64).unwrap(),
            GroupValue::Integer(2)
        );
    }

    #[test]
    fn invalid_list_groups_are_refused() {
        let list = |groups: Vec<ListGroup>, other: Option<&str>| Grouping::List {
            groups,
            other: other.map(str::to_owned),
        };
        let g = |name: &str, values: &[&str]| ListGroup {
            name: name.into(),
            values: text(values),
        };
        let cases = [
            (list(vec![], None), "at least one group"),
            (list(vec![g("A", &[])], None), "has no values"),
            (
                list(vec![g("A", &["x"]), g("a", &["y"])], None),
                "two groups are named",
            ),
            (
                list(vec![g("A", &["x"]), g("B", &["X"])], None),
                "is in two groups",
            ),
            (
                list(vec![g("A", &["x"])], Some("a")),
                "names a group and the Other group",
            ),
            (list(vec![g(" ", &["x"])], None), "cannot be blank"),
        ];
        for (grouping, message) in cases {
            let e = validate(&DataType::String, &grouping).unwrap_err();
            assert!(e.0.contains(message), "{e} / {message}");
        }
        let bins = |size, unit| Grouping::Bins {
            size,
            unit,
            count: None,
        };
        assert!(validate(&DataType::String, &bins(5.0, BinUnit::Number)).is_err());
        assert!(validate(&DataType::Int64, &bins(0.0, BinUnit::Number)).is_err());
        assert!(validate(&DataType::Int64, &bins(5.0, BinUnit::Day)).is_err());
        assert!(validate(&DataType::DateTime, &bins(5.0, BinUnit::Number)).is_err());
        assert!(validate(&DataType::DateTime, &bins(1.5, BinUnit::Month)).is_err());
        assert!(validate(&DataType::DateTime, &bins(1.5, BinUnit::Hour)).is_ok());
        assert!(validate(&DataType::Binary, &bins(1.0, BinUnit::Number)).is_err());
    }

    #[test]
    fn large_list_groups_validate_quickly() {
        let groups: Vec<ListGroup> = (0..1_000)
            .map(|g| ListGroup {
                name: format!("Group {g}"),
                values: (0..MAX_GROUP_VALUES / 1_000)
                    .map(|v| GroupValue::Text(format!("Value {g}-{v}")))
                    .collect(),
            })
            .collect();
        let mut grouping = Grouping::List {
            groups,
            other: Some("Other".into()),
        };
        let started = std::time::Instant::now();
        validate(&DataType::String, &grouping).unwrap();
        assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
        if let Grouping::List { groups, .. } = &mut grouping {
            groups[999].values[99] = GroupValue::Text("VALUE 0-0".into());
        }
        let e = validate(&DataType::String, &grouping).unwrap_err();
        assert!(
            e.0.contains("in two groups: 'Group 0' and 'Group 999'"),
            "{e}"
        );

        // Numbers meet by value: 1 and 1.0, 0 and -0.0.
        let numbers = |a: GroupValue, b: GroupValue| Grouping::List {
            groups: vec![
                ListGroup {
                    name: "A".into(),
                    values: vec![a],
                },
                ListGroup {
                    name: "B".into(),
                    values: vec![b],
                },
            ],
            other: None,
        };
        let same = [
            (GroupValue::Integer(1), GroupValue::Number(1.0)),
            (GroupValue::Integer(0), GroupValue::Number(-0.0)),
            (GroupValue::Number(2.5), GroupValue::Number(2.5)),
        ];
        for (a, b) in same {
            assert!(validate(&DataType::Double, &numbers(a, b)).is_err());
        }
        let different = numbers(GroupValue::Integer(2), GroupValue::Number(2.5));
        assert!(validate(&DataType::Double, &different).is_ok());
    }

    #[test]
    fn number_bins_have_desktops_shape() {
        let mut source = Column::data("List Price", DataType::Decimal);
        source.format_string = Some("\\$#,0.00".into());
        let grouping = Grouping::Bins {
            size: 50.0,
            unit: BinUnit::Number,
            count: None,
        };
        let column =
            group_column("Products", &source, "List Price (bins)", &grouping, None).unwrap();
        assert_eq!(
            column.expression().unwrap(),
            "IF(\n  ISBLANK('Products'[List Price]),\n  BLANK(),\n  INT('Products'[List Price] / 50) * 50\n)"
        );
        assert_eq!(column.data_type, DataType::Int64);
        assert_eq!(column.format_string.as_deref(), Some("\\$#,0.00"));
        assert!(column.group_by_columns().is_empty());
        assert_eq!(
            serde_json::to_string(
                &json_extended_property(&column.extra, GROUPING_METADATA).unwrap()
            )
            .unwrap(),
            r#"{"version":0,"groupedColumns":[{"Column":{"Expression":{"SourceRef":{"Entity":"Products"}},"Property":"List Price"}}],"binningMetadata":{"binSize":{"value":50.0,"unit":0}}}"#
        );
        assert_eq!(
            pbi_model::props::find_annotation(&column.annotations, GROUPING_DESIGN_STATE).unwrap(),
            r#"{"Version":0,"Sources":[{"Name":"p","Entity":"Products"}],"GroupedColumns":[{"Column":{"Expression":{"SourceRef":{"Source":"p"}},"Property":"List Price"}}],"BinItem":{"Expression":{"Floor":{"Expression":{"Column":{"Expression":{"SourceRef":{"Source":"p"}},"Property":"List Price"}},"Size":50.0}}}}"#
        );
        assert_eq!(read(&column).unwrap().unwrap().grouping, grouping);

        // A fractional size gives decimal numbers; by count records the count.
        let by_count = Grouping::Bins {
            size: 2.5,
            unit: BinUnit::Number,
            count: Some(8),
        };
        let edited = group_column(
            "Products",
            &source,
            "List Price (bins)",
            &by_count,
            Some(&column),
        )
        .unwrap();
        assert_eq!(edited.data_type, DataType::Double);
        // The type changed: the source column's format again.
        assert_eq!(edited.format_string.as_deref(), Some("\\$#,0.00"));
        assert!(
            edited
                .expression()
                .unwrap()
                .contains("INT('Products'[List Price] / 2.5) * 2.5")
        );
        assert_eq!(read(&edited).unwrap().unwrap().grouping, by_count);
        assert_eq!(edited.annotations.len(), column.annotations.len());
    }

    #[test]
    fn date_bins_read_back_with_their_unit() {
        let source = Column::data("Launch Date", DataType::DateTime);
        for (size, unit, fragment) in [
            (
                2.0,
                BinUnit::Year,
                "DATE(INT(YEAR('P'[Launch Date]) / 2) * 2, 1, 1)",
            ),
            (
                3.0,
                BinUnit::Month,
                "VAR __month = INT((YEAR('P'[Launch Date]) * 12 + MONTH('P'[Launch Date]) - 1) / 3) * 3",
            ),
            (
                7.0,
                BinUnit::Day,
                "CONVERT(INT(CONVERT('P'[Launch Date], DOUBLE) / 7) * 7, DATETIME)",
            ),
            (
                6.0,
                BinUnit::Hour,
                "CONVERT(INT(ROUND(CONVERT('P'[Launch Date], DOUBLE) * 24, 9) / 6) * 6 / 24, DATETIME)",
            ),
            (15.0, BinUnit::Minute, "* 1440"),
            (30.0, BinUnit::Second, "* 86400"),
        ] {
            let grouping = Grouping::Bins {
                size,
                unit,
                count: None,
            };
            let column = group_column("P", &source, "Launch Date (bins)", &grouping, None).unwrap();
            assert_eq!(column.data_type, DataType::DateTime);
            let e = column.expression().unwrap();
            assert!(e.contains(fragment), "{e}");
            assert!(parse_expression(e).is_ok(), "{e}");
            assert_eq!(read(&column).unwrap().unwrap().grouping, grouping);
        }
    }

    #[test]
    fn editing_switches_between_lists_and_bins_in_place() {
        let source = Column::data("Category", DataType::String);
        let mut column = group_column("Products", &source, "G", &outdoor(), None).unwrap();
        column.description = Some("kept".into());
        column
            .extra
            .insert("isAvailableInMdx".into(), PropValue::Bool(false));
        let number = Column::data("Category", DataType::Int64);
        let bins = Grouping::Bins {
            size: 10.0,
            unit: BinUnit::Number,
            count: None,
        };
        let edited = group_column("Products", &number, "G", &bins, Some(&column)).unwrap();
        assert_eq!(edited.description.as_deref(), Some("kept"));
        assert!(edited.group_by_columns().is_empty());
        assert!(
            pbi_model::props::find_annotation(&edited.annotations, GROUPING_DESIGN_STATE).is_some()
        );
        let back = group_column("Products", &source, "G", &outdoor(), Some(&edited)).unwrap();
        assert_eq!(
            back.extra.keys().collect::<Vec<_>>(),
            column.extra.keys().collect::<Vec<_>>()
        );
        assert_eq!(back.annotations, column.annotations);
    }

    #[test]
    fn hand_edited_groups_are_reported() {
        let source = Column::data("Category", DataType::String);
        let mut column = group_column("Products", &source, "G", &outdoor(), None).unwrap();
        column.kind = pbi_model::ColumnKind::Calculated {
            expression: "UPPER('Products'[Category])".into(),
        };
        assert!(read(&column).is_err());
        assert_eq!(read(&source).unwrap(), None);
    }

    #[test]
    fn stale_metadata_falls_back_to_the_expressions_column() {
        let source = Column::data("Category", DataType::String);
        let group = group_column("Products", &source, "G", &outdoor(), None).unwrap();
        let mut table = pbi_model::Table::new("Products");
        let mut renamed = source.clone();
        renamed.name = "Product Category".into();
        table.columns = vec![renamed, group.clone()];
        let stale = read(&group).unwrap().unwrap();
        assert_eq!(
            source_in(&table, &group, &stale).map(|c| c.name.as_str()),
            None,
            "the expression still names Category"
        );
        let mut edited = group.clone();
        edited.kind = pbi_model::ColumnKind::Calculated {
            expression: column_expression(&edited).replace("[Category]", "[Product Category]"),
        };
        assert_eq!(
            source_in(&table, &edited, &stale).map(|c| c.name.as_str()),
            Some("Product Category")
        );
        table.columns[0].name = "Category".into();
        assert_eq!(
            source_in(&table, &edited, &stale).map(|c| c.name.as_str()),
            Some("Category"),
            "the metadata's column wins when it exists"
        );
    }

    fn column_expression(column: &Column) -> String {
        column.expression().unwrap().to_owned()
    }

    #[test]
    fn bin_sizes_for_a_count() {
        assert_eq!(number_bin_size(19.0, 1289.0, 10, true), 127.0);
        assert_eq!(number_bin_size(0.1, 0.9, 4, false), 0.2);
        assert_eq!(number_bin_size(1.0, 1.0, 4, true), 1.0);
        assert_eq!(number_bin_size(0.0, 10.0, 3, true), 4.0);
        assert_eq!(date_bin_size(2172.0, 10), (218.0, BinUnit::Day));
        assert_eq!(date_bin_size(0.5, 4), (3.0, BinUnit::Hour));
        assert_eq!(date_bin_size(0.01, 10), (2.0, BinUnit::Minute));
        assert_eq!(date_bin_size(0.0001, 10), (1.0, BinUnit::Second));
    }
}
