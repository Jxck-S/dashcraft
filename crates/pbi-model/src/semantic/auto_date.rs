//! Auto date/time: the hidden local date tables Power BI Desktop keeps for
//! date columns when the model option is on.
//!
//! With the option on (model annotation `__PBI_TimeIntelligenceEnabled = 1`)
//! a model has one private template table `DateTableTemplate_<guid>` and, for
//! every eligible date column, a hidden calculated table
//! `LocalDateTable_<guid>`: a `Calendar` over the whole years the column
//! spans, with Year, MonthNo, Month, QuarterNo, Quarter and Day columns and a
//! `Date Hierarchy`. The source column joins the local table through a
//! `joinOnDateBehavior: datePartOnly` relationship and points at it with a
//! `variation` whose default hierarchy is that `Date Hierarchy`.
//!
//! [`plan_auto_date_time`] computes the model's tables, relationships and
//! annotations with the option turned on or off; the edit itself is a
//! [`crate::ReplaceModelStructure`] command.

use serde::{Deserialize, Serialize};

use super::model::Model;
use super::relationship::{ColumnRef, Relationship};
use super::table::{Column, ColumnKind, Hierarchy, Level, Partition, PartitionSource, Table};
use super::types::{Cardinality, DataType, PartitionMode, SummarizeBy};
use crate::ids::ObjectId;
use crate::names::{name_key, names_eq, parse_tmdl_column_ref, tmdl_name};
use crate::props::{Annotation, PropValue, PropertyBag, RawObject, find_annotation};

/// Model annotation holding the option: `1` on, `0` off.
pub const TIME_INTELLIGENCE_ANNOTATION: &str = "__PBI_TimeIntelligenceEnabled";
/// Table annotation (`true`) of a local date table.
pub const LOCAL_DATE_TABLE_ANNOTATION: &str = "__PBI_LocalDateTable";
/// Table annotation (`true`) of the date table template.
pub const DATE_TABLE_TEMPLATE_ANNOTATION: &str = "__PBI_TemplateDateTable";
/// Name prefix of a local date table (followed by a GUID).
pub const LOCAL_DATE_TABLE_PREFIX: &str = "LocalDateTable_";
/// Name prefix of the date table template (followed by a GUID).
pub const DATE_TABLE_TEMPLATE_PREFIX: &str = "DateTableTemplate_";
/// The hierarchy of a local date table.
pub const DATE_HIERARCHY: &str = "Date Hierarchy";
/// Name of the variation Desktop gives a source column.
pub const VARIATION_NAME: &str = "Variation";
/// Relationship property (in `extra`) and value of the auto relationships.
pub const JOIN_ON_DATE_BEHAVIOR: &str = "joinOnDateBehavior";
pub const DATE_PART_ONLY: &str = "datePartOnly";
/// Data category of the `Date` column of a local date table.
pub const PADDED_DATES_CATEGORY: &str = "PaddedDateTableDates";
/// `Calendar` of the template table (one day; Desktop's spelling).
pub const TEMPLATE_CALENDAR: &str = "Calendar(Date(2015,1,1), Date(2015,1,1))";

/// Reference to a hierarchy by table and hierarchy name.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HierarchyRef {
    pub table: String,
    pub hierarchy: String,
}

/// A column variation (TOM `Variation`): an alternate presentation of the
/// column through a relationship, here the date hierarchy of a local date
/// table.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Variation {
    pub name: String,
    /// Name of the relationship to the variation's table.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relationship: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_hierarchy: Option<HierarchyRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_column: Option<ColumnRef>,
    pub is_default: bool,
}

impl Variation {
    /// The table the variation shows (of its default hierarchy or column).
    pub fn table(&self) -> Option<&str> {
        self.default_hierarchy
            .as_ref()
            .map(|h| h.table.as_str())
            .or_else(|| self.default_column.as_ref().map(|c| c.table.as_str()))
    }

    /// The TMDL child object (`variation Variation` with `isDefault`,
    /// `relationship`, `defaultHierarchy`, `defaultColumn`, in TOM's order).
    pub fn to_tmdl_object(&self) -> RawObject {
        let mut properties = PropertyBag::new();
        if self.is_default {
            properties.insert("isDefault".into(), PropValue::Bool(true));
        }
        if let Some(relationship) = &self.relationship {
            properties.insert(
                "relationship".into(),
                PropValue::Text(tmdl_name(relationship).into_owned()),
            );
        }
        if let Some(h) = &self.default_hierarchy {
            properties.insert(
                "defaultHierarchy".into(),
                PropValue::Text(format!(
                    "{}.{}",
                    tmdl_name(&h.table),
                    tmdl_name(&h.hierarchy)
                )),
            );
        }
        if let Some(c) = &self.default_column {
            properties.insert(
                "defaultColumn".into(),
                PropValue::Text(format!("{}.{}", tmdl_name(&c.table), tmdl_name(&c.column))),
            );
        }
        RawObject {
            name: Some(self.name.clone()),
            properties,
            ..RawObject::default()
        }
    }

    /// The TOM JSON object (`variations` array item).
    pub fn to_tmsl_json(&self) -> serde_json::Value {
        let mut map = serde_json::Map::new();
        map.insert("name".into(), self.name.clone().into());
        if let Some(relationship) = &self.relationship {
            map.insert("relationship".into(), relationship.clone().into());
        }
        if let Some(h) = &self.default_hierarchy {
            map.insert(
                "defaultHierarchy".into(),
                serde_json::json!({ "table": h.table, "hierarchy": h.hierarchy }),
            );
        }
        if let Some(c) = &self.default_column {
            map.insert(
                "defaultColumn".into(),
                serde_json::json!({ "table": c.table, "column": c.column }),
            );
        }
        if self.is_default {
            map.insert("isDefault".into(), true.into());
        }
        serde_json::Value::Object(map)
    }

    /// Reads a TMDL `variation` object.
    pub fn from_tmdl_object(object: &RawObject) -> Self {
        let prop = |key: &str| {
            object
                .properties
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|(_, v)| v)
        };
        let text = |key: &str| prop(key).and_then(PropValue::as_str).map(str::trim);
        Variation {
            name: object
                .name
                .as_deref()
                .map(|n| crate::names::tmdl_unquote(n).into_owned())
                .unwrap_or_default(),
            relationship: text("relationship").map(|r| crate::names::tmdl_unquote(r).into_owned()),
            default_hierarchy: text("defaultHierarchy")
                .and_then(parse_tmdl_column_ref)
                .map(|r| HierarchyRef {
                    table: r.table,
                    hierarchy: r.column,
                }),
            default_column: text("defaultColumn").and_then(parse_tmdl_column_ref),
            is_default: prop("isDefault")
                .and_then(PropValue::as_bool)
                .unwrap_or(false),
        }
    }

    /// Reads a TOM JSON `variations` item.
    pub fn from_tmsl_json(value: &serde_json::Value) -> Option<Self> {
        let object = value.as_object()?;
        let text = |key: &str| object.get(key).and_then(|v| v.as_str()).map(str::to_owned);
        let pair = |key: &str, second: &str| {
            let v = object.get(key)?;
            Some((
                v.get("table")?.as_str()?.to_owned(),
                v.get(second)?.as_str()?.to_owned(),
            ))
        };
        Some(Variation {
            name: text("name").unwrap_or_default(),
            relationship: text("relationship"),
            default_hierarchy: pair("defaultHierarchy", "hierarchy")
                .map(|(table, hierarchy)| HierarchyRef { table, hierarchy }),
            default_column: pair("defaultColumn", "column").map(|(t, c)| ColumnRef::new(t, c)),
            is_default: object
                .get("isDefault")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
        })
    }
}

/// One stored variation and where it came from, so edits keep the source
/// shape (TMDL objects or a TOM JSON array).
enum RawVariation<'a> {
    Tmdl(&'a RawObject),
    Tmsl(&'a serde_json::Value),
}

impl RawVariation<'_> {
    fn parse(&self) -> Option<Variation> {
        match self {
            RawVariation::Tmdl(o) => Some(Variation::from_tmdl_object(o)),
            RawVariation::Tmsl(v) => Variation::from_tmsl_json(v),
        }
    }
}

fn is_variation_key(key: &str) -> bool {
    key.eq_ignore_ascii_case("variation") || key.eq_ignore_ascii_case("variations")
}

fn raw_variations<'a>(value: &'a PropValue, out: &mut Vec<RawVariation<'a>>) {
    match value {
        PropValue::Object(o) => out.push(RawVariation::Tmdl(o)),
        PropValue::List(items) => items.iter().for_each(|i| raw_variations(i, out)),
        PropValue::Json(serde_json::Value::Array(items)) => {
            out.extend(items.iter().map(RawVariation::Tmsl));
        }
        PropValue::Json(v @ serde_json::Value::Object(_)) => out.push(RawVariation::Tmsl(v)),
        _ => {}
    }
}

impl Column {
    /// The column's variations (TOM `Column.Variations`), read from the TMDL
    /// `variation` objects or the TOM JSON `variations` array kept in
    /// `extra`.
    pub fn variations(&self) -> Vec<Variation> {
        let mut raw = Vec::new();
        for (key, value) in &self.extra {
            if is_variation_key(key) {
                raw_variations(value, &mut raw);
            }
        }
        raw.iter().filter_map(RawVariation::parse).collect()
    }

    /// The default variation, else the first one.
    pub fn default_variation(&self) -> Option<Variation> {
        let mut all = self.variations();
        let index = all.iter().position(|v| v.is_default).unwrap_or(0);
        (index < all.len()).then(|| all.swap_remove(index))
    }

    /// Adds a variation in the shape the column already uses (TOM JSON when
    /// it has a `variations` array or `style` is TMSL, else a TMDL object).
    fn add_variation(&mut self, variation: &Variation, style: AutoDateStyle) {
        let key = self
            .extra
            .keys()
            .find(|k| is_variation_key(k))
            .cloned()
            .unwrap_or_else(|| match style {
                AutoDateStyle::Tmsl => "variations".to_owned(),
                AutoDateStyle::Tmdl => "variation".to_owned(),
            });
        let object = PropValue::Object(Box::new(variation.to_tmdl_object()));
        let json = variation.to_tmsl_json();
        let next = match self.extra.get(&key) {
            Some(PropValue::Json(serde_json::Value::Array(items))) => {
                let mut items = items.clone();
                items.push(json);
                PropValue::Json(serde_json::Value::Array(items))
            }
            Some(PropValue::List(items)) => {
                let mut items = items.clone();
                items.push(object);
                PropValue::List(items)
            }
            Some(existing @ PropValue::Object(_)) => {
                PropValue::List(vec![existing.clone(), object])
            }
            _ if key.eq_ignore_ascii_case("variations") => {
                PropValue::Json(serde_json::Value::Array(vec![json]))
            }
            _ => object,
        };
        self.extra.insert(key, next);
    }

    /// Removes the variations `drop` selects, keeping the others verbatim.
    /// Returns whether one was removed.
    fn remove_variations(&mut self, drop: &dyn Fn(&Variation) -> bool) -> bool {
        let Some(key) = self.extra.keys().find(|k| is_variation_key(k)).cloned() else {
            return false;
        };
        let keep = |raw: RawVariation<'_>| !raw.parse().is_some_and(|v| drop(&v));
        let next = match self.extra.get(&key) {
            Some(PropValue::Object(o)) => {
                keep(RawVariation::Tmdl(o)).then(|| PropValue::Object(o.clone()))
            }
            Some(PropValue::List(items)) => {
                let kept: Vec<PropValue> = items
                    .iter()
                    .filter(|item| match item {
                        PropValue::Object(o) => keep(RawVariation::Tmdl(o)),
                        _ => true,
                    })
                    .cloned()
                    .collect();
                match kept.len() {
                    0 => None,
                    1 => kept.into_iter().next(),
                    _ => Some(PropValue::List(kept)),
                }
            }
            Some(PropValue::Json(serde_json::Value::Array(items))) => {
                let kept: Vec<serde_json::Value> = items
                    .iter()
                    .filter(|item| keep(RawVariation::Tmsl(item)))
                    .cloned()
                    .collect();
                (!kept.is_empty()).then_some(PropValue::Json(serde_json::Value::Array(kept)))
            }
            Some(other) => Some(other.clone()),
            None => None,
        };
        if next.as_ref() == self.extra.get(&key) {
            return false;
        }
        match next {
            Some(value) => {
                self.extra.insert(key, value);
            }
            None => {
                self.extra.shift_remove(&key);
            }
        }
        true
    }

    /// Removes the variations that show one of the local date tables
    /// `tables`, keeping the others verbatim. Returns whether one was
    /// removed.
    pub(crate) fn remove_variations_to(&mut self, tables: &[String]) -> bool {
        self.remove_variations(&|v| {
            v.table()
                .is_some_and(|t| tables.iter().any(|n| names_eq(n, t)))
        })
    }

    /// `true` for a column Power BI shows as a date: a `dateTime` column
    /// whose underlying type is not a time of day.
    fn is_date_like(&self) -> bool {
        self.data_type == DataType::DateTime
            && !matches!(self.kind, ColumnKind::RowNumber)
            && !find_annotation(&self.annotations, "UnderlyingDateTimeDataType")
                .is_some_and(|t| t.trim().eq_ignore_ascii_case("Time"))
    }
}

fn annotation_is_true(annotations: &[Annotation], name: &str) -> bool {
    find_annotation(annotations, name).is_some_and(|v| v.trim().eq_ignore_ascii_case("true"))
}

impl Table {
    /// `true` for a table named or annotated like an auto date/time local
    /// date table (`LocalDateTable_*`). A user's table can be named so too:
    /// [`Model::is_genuine_local_date_table`] tells the ones auto date/time
    /// made.
    pub fn is_local_date_table(&self) -> bool {
        annotation_is_true(&self.annotations, LOCAL_DATE_TABLE_ANNOTATION)
            || self.name.starts_with(LOCAL_DATE_TABLE_PREFIX)
    }

    /// `true` for a table named or annotated like the auto date/time
    /// template table (`DateTableTemplate_*`); see
    /// [`Model::is_genuine_date_table_template`].
    pub fn is_date_table_template(&self) -> bool {
        annotation_is_true(&self.annotations, DATE_TABLE_TEMPLATE_ANNOTATION)
            || self.name.starts_with(DATE_TABLE_TEMPLATE_PREFIX)
    }

    /// A local date table or the template.
    pub fn is_auto_date_table(&self) -> bool {
        self.is_local_date_table() || self.is_date_table_template()
    }
}

impl Relationship {
    /// `joinOnDateBehavior: datePartOnly`: date/time keys join on their date.
    pub fn joins_on_date_part(&self) -> bool {
        self.extra
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(JOIN_ON_DATE_BEHAVIOR))
            .and_then(|(_, v)| v.as_str())
            .is_some_and(|v| v.trim().eq_ignore_ascii_case(DATE_PART_ONLY))
    }
}

impl Model {
    /// The auto date/time option: `Some(true)` when the model annotation
    /// `__PBI_TimeIntelligenceEnabled` is `1`, `Some(false)` when it is set
    /// otherwise, `None` without it.
    pub fn time_intelligence_enabled(&self) -> Option<bool> {
        find_annotation(&self.annotations, TIME_INTELLIGENCE_ANNOTATION).map(|v| v.trim() == "1")
    }

    /// Whether auto date/time would give `column` of `table` a local date
    /// table (Desktop's rules): an import table (regular or calculated) that
    /// is not marked as a date table nor an auto date/time table itself, and
    /// a date or date/time column that is not the many side of a
    /// relationship (other than the auto ones).
    pub fn is_auto_date_eligible(&self, table: &Table, column: &Column) -> bool {
        use super::table::TableKind;
        matches!(
            table.kind(),
            TableKind::Regular | TableKind::CalculatedTable
        ) && !table.is_date_table()
            && column.is_date_like()
            && !self.is_genuine_auto_date_table(table)
            && !self.relationships.iter().any(|r| {
                ((r.from_cardinality == Cardinality::Many
                    && r.from.matches(&table.name, &column.name))
                    || (r.to_cardinality == Cardinality::Many
                        && r.to.matches(&table.name, &column.name)))
                    && !self.is_auto_date_relationship(r)
            })
    }

    /// A relationship to a local date table auto date/time made (see
    /// [`Model::is_genuine_local_date_table`]).
    pub fn is_auto_date_relationship(&self, r: &Relationship) -> bool {
        [&r.from.table, &r.to.table].iter().any(|t| {
            self.table(t)
                .is_some_and(|t| t.is_local_date_table() && self.is_genuine_local_date_table(t))
        })
    }

    /// `true` for a local date table auto date/time made, not just a table
    /// named `LocalDateTable_…` (a user's table can be): one named or
    /// annotated so with at least two of the marks Desktop gives them, the
    /// `__PBI_LocalDateTable` annotation, a column variation that shows it
    /// and a `datePartOnly` relationship that joins it (two, so one whose
    /// relationship was lost is still recognised and replaced). Only these
    /// are hidden from the model's lists, deleted with their column or
    /// table and removed when the option is turned off.
    pub fn is_genuine_local_date_table(&self, table: &Table) -> bool {
        if !table.is_local_date_table() {
            return false;
        }
        let annotated = annotation_is_true(&table.annotations, LOCAL_DATE_TABLE_ANNOTATION);
        let joined = self.relationships.iter().any(|r| {
            r.joins_on_date_part()
                && (names_eq(&r.from.table, &table.name) || names_eq(&r.to.table, &table.name))
        });
        if annotated && joined {
            return true;
        }
        (annotated || joined)
            && self.tables.iter().any(|t| {
                !names_eq(&t.name, &table.name)
                    && t.columns.iter().any(|c| {
                        c.variations()
                            .iter()
                            .any(|v| v.table().is_some_and(|x| names_eq(x, &table.name)))
                    })
            })
    }

    /// `true` for the template auto date/time made, not just a table named
    /// `DateTableTemplate_…`: two of its name, the `__PBI_TemplateDateTable`
    /// annotation and its private flag.
    pub fn is_genuine_date_table_template(&self, table: &Table) -> bool {
        let marks = [
            table.name.starts_with(DATE_TABLE_TEMPLATE_PREFIX),
            annotation_is_true(&table.annotations, DATE_TABLE_TEMPLATE_ANNOTATION),
            table.is_private,
        ];
        marks.iter().filter(|m| **m).count() >= 2
    }

    /// A local date table or the template auto date/time made.
    pub fn is_genuine_auto_date_table(&self, table: &Table) -> bool {
        self.is_genuine_local_date_table(table) || self.is_genuine_date_table_template(table)
    }

    /// The local date table a column's default variation shows, with the
    /// hierarchy it uses (when it exists in the model).
    pub fn variation_hierarchy(&self, column: &Column) -> Option<(&Table, &Hierarchy)> {
        let variation = column.default_variation()?;
        let target = variation.default_hierarchy?;
        let table = self.table(&target.table)?;
        Some((table, table.hierarchy(&target.hierarchy)?))
    }

    /// The table and level a report's variation hierarchy level refers to
    /// (PBIR `PropertyVariationSource`): level `level` of hierarchy
    /// `hierarchy` of the table that variation `variation` of
    /// `table[column]` shows (a local date table).
    pub fn variation_level(
        &self,
        table: &str,
        column: &str,
        variation: &str,
        hierarchy: &str,
        level: &str,
    ) -> Option<(&Table, &Level)> {
        let column = self.column(table, column)?;
        let variations = column.variations();
        let chosen = variations
            .iter()
            .find(|v| names_eq(&v.name, variation))
            .or_else(|| variations.iter().find(|v| v.is_default))
            .or(variations.first())?;
        let target = chosen.table()?;
        let target = self.table(target)?;
        let h = target.hierarchy(hierarchy).or_else(|| {
            chosen
                .default_hierarchy
                .as_ref()
                .and_then(|d| target.hierarchy(&d.hierarchy))
        })?;
        Some((target, h.level(level)?))
    }

    /// Whether `variation` of `table[column]` works: it shows an existing
    /// local date table that the relationship it names joins to the column.
    pub fn is_live_auto_date_variation(
        &self,
        table: &str,
        column: &str,
        variation: &Variation,
    ) -> bool {
        let Some(local) = variation
            .table()
            .and_then(|t| self.table(t))
            .filter(|t| self.is_genuine_local_date_table(t))
        else {
            return false;
        };
        variation.relationship.as_deref().is_some_and(|name| {
            self.relationships.iter().any(|r| {
                names_eq(&r.name, name)
                    && ((r.from.matches(table, column) && names_eq(&r.to.table, &local.name))
                        || (r.to.matches(table, column) && names_eq(&r.from.table, &local.name)))
            })
        })
    }

    /// The column whose variation shows local date table `name`.
    pub fn local_date_table_owner(&self, name: &str) -> Option<ColumnRef> {
        self.tables.iter().find_map(|t| {
            t.columns
                .iter()
                .find(|c| {
                    !names_eq(&t.name, name)
                        && c.variations()
                            .iter()
                            .any(|v| v.table().is_some_and(|x| names_eq(x, name)))
                })
                .map(|c| ColumnRef::new(&t.name, &c.name))
        })
    }

    /// The column whose working auto date/time variation goes through
    /// `relationship`.
    pub fn auto_date_relationship_owner(&self, relationship: &Relationship) -> Option<ColumnRef> {
        self.tables.iter().find_map(|t| {
            t.columns
                .iter()
                .find(|c| {
                    c.variations().iter().any(|v| {
                        v.relationship
                            .as_deref()
                            .is_some_and(|r| names_eq(r, &relationship.name))
                            && self.is_live_auto_date_variation(&t.name, &c.name, v)
                    })
                })
                .map(|c| ColumnRef::new(&t.name, &c.name))
        })
    }

    /// The local date tables that exist only for `column` of `table` (for
    /// all its columns when `None`): the ones auto date/time made
    /// ([`Model::is_genuine_local_date_table`]) that their variations show
    /// or a relationship joins them to, unless a variation of another column
    /// shows them too. Deleting the column or the table deletes them (and
    /// their relationships) with it, as Desktop does.
    pub fn owned_local_date_tables(&self, table: &Table, column: Option<&Column>) -> Vec<String> {
        let mine = |t: &str, c: &str| {
            names_eq(t, &table.name) && column.is_none_or(|col| names_eq(c, &col.name))
        };
        let mut owned: Vec<String> = Vec::new();
        let mut add = |name: &str| {
            if let Some(local) = self
                .table(name)
                .filter(|l| !names_eq(&l.name, &table.name) && self.is_genuine_local_date_table(l))
                && !owned.iter().any(|o| names_eq(o, &local.name))
            {
                owned.push(local.name.clone());
            }
        };
        for c in table.columns.iter().filter(|c| mine(&table.name, &c.name)) {
            for v in c.variations() {
                if let Some(t) = v.table() {
                    add(t);
                }
            }
        }
        for r in &self.relationships {
            if mine(&r.from.table, &r.from.column) {
                add(&r.to.table);
            }
            if mine(&r.to.table, &r.to.column) {
                add(&r.from.table);
            }
        }
        owned.retain(|local| {
            !self.tables.iter().any(|t| {
                t.columns.iter().any(|c| {
                    !mine(&t.name, &c.name)
                        && c.variations()
                            .iter()
                            .any(|v| v.table().is_some_and(|x| names_eq(x, local)))
                })
            })
        });
        owned
    }

    /// The local date tables `before`, a column of `table`, loses when an
    /// edit makes it `after`: its own ones
    /// ([`Model::owned_local_date_tables`]) when it stops being a date or
    /// date/time column (a type change to text, a number, a time of day,
    /// …); auto date/time keeps local date tables for date columns only.
    /// Empty when it stays a date column (another date type or format) or
    /// was not one; a column that becomes a date column gets no local date
    /// table until Auto date/time is turned on again.
    pub fn local_date_tables_lost(
        &self,
        table: &Table,
        before: &Column,
        after: &Column,
    ) -> Vec<String> {
        if before.is_date_like() && !after.is_date_like() {
            self.owned_local_date_tables(table, Some(before))
        } else {
            Vec::new()
        }
    }
}

/// How new auto date/time objects are spelled: like TMDL saved by Desktop
/// (types left to inference, no level ordinals) or like a TOM JSON model
/// (`dataType` with `isDataTypeInferred`, level ordinals).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AutoDateStyle {
    #[default]
    Tmdl,
    Tmsl,
}

/// The model with auto date/time turned on or off.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AutoDatePlan {
    pub tables: Vec<Table>,
    pub relationships: Vec<Relationship>,
    pub annotations: Vec<Annotation>,
    /// Names of the tables created (template first).
    pub created_tables: Vec<String>,
    /// Names of the tables removed.
    pub removed_tables: Vec<String>,
    /// Columns given a variation (on) or stripped of one (off).
    pub columns: Vec<ColumnRef>,
}

/// Computes the model's tables, relationships and annotations with auto
/// date/time `enabled`, or `None` when the model already is that way.
///
/// On: sets the annotation to `1`, creates the template if there is none
/// and a local date table, relationship and variation for every eligible
/// column without one (cloned from the template). Off: sets the annotation
/// to `0` and removes every local date table, the template, their
/// relationships and the variations that use them. `new_guid` names new
/// tables, partitions and relationships and, when the model uses lineage
/// tags, gives new objects theirs (in a fixed order, for determinism).
pub fn plan_auto_date_time(
    model: &Model,
    enabled: bool,
    style: AutoDateStyle,
    new_guid: &mut dyn FnMut() -> String,
) -> Option<AutoDatePlan> {
    let mut plan = AutoDatePlan {
        tables: model.tables.clone(),
        relationships: model.relationships.clone(),
        annotations: model.annotations.clone(),
        ..AutoDatePlan::default()
    };
    set_annotation(
        &mut plan.annotations,
        TIME_INTELLIGENCE_ANNOTATION,
        if enabled { "1" } else { "0" },
    );
    if enabled {
        turn_on(model, &mut plan, style, new_guid);
    } else {
        turn_off(model, &mut plan);
    }
    let unchanged = plan.tables == model.tables
        && plan.relationships == model.relationships
        && plan.annotations == model.annotations;
    (!unchanged).then_some(plan)
}

fn set_annotation(annotations: &mut Vec<Annotation>, name: &str, value: &str) {
    match annotations.iter_mut().find(|a| names_eq(&a.name, name)) {
        Some(a) => value.clone_into(&mut a.value),
        None => annotations.insert(0, Annotation::new(name, value)),
    }
}

fn turn_off(model: &Model, plan: &mut AutoDatePlan) {
    let removed: Vec<String> = model
        .tables
        .iter()
        .filter(|t| t.is_auto_date_table() && model.is_genuine_auto_date_table(t))
        .map(|t| t.name.clone())
        .collect();
    if removed.is_empty() {
        return;
    }
    let is_removed = |table: &str| removed.iter().any(|r| names_eq(r, table));
    let dropped: Vec<String> = model
        .relationships
        .iter()
        .filter(|r| is_removed(&r.from.table) || is_removed(&r.to.table))
        .map(|r| r.name.clone())
        .collect();
    plan.relationships
        .retain(|r| !dropped.iter().any(|d| names_eq(d, &r.name)));
    plan.tables.retain(|t| !is_removed(&t.name));
    let drop = |v: &Variation| {
        v.table().is_some_and(is_removed)
            || v.relationship
                .as_deref()
                .is_some_and(|r| dropped.iter().any(|d| names_eq(d, r)))
    };
    for table in &mut plan.tables {
        for column in &mut table.columns {
            if column.remove_variations(&drop) {
                plan.columns.push(ColumnRef::new(&table.name, &column.name));
            }
        }
    }
    plan.removed_tables = removed;
}

fn turn_on(
    model: &Model,
    plan: &mut AutoDatePlan,
    style: AutoDateStyle,
    new_guid: &mut dyn FnMut() -> String,
) {
    let lineage = model.tables.iter().any(|t| t.lineage_tag.is_some());
    let template = match model
        .tables
        .iter()
        .find(|t| model.is_genuine_date_table_template(t))
    {
        Some(t) => t.clone(),
        None => {
            let t = build_template(style, lineage, new_guid);
            plan.created_tables.push(t.name.clone());
            plan.tables.insert(0, t.clone());
            t
        }
    };
    let mut taken: std::collections::HashSet<String> =
        plan.tables.iter().map(|t| name_key(&t.name)).collect();
    let rel_taken: std::collections::HashSet<String> = model
        .relationships
        .iter()
        .map(|r| name_key(&r.name))
        .collect();
    // Local date tables left over from a broken setup (their relationship or
    // the column's variation is gone); replaced below.
    let mut stale: Vec<String> = Vec::new();
    for source in &model.tables {
        for column in &source.columns {
            if !model.is_auto_date_eligible(source, column)
                || has_local_table(model, &source.name, column)
            {
                continue;
            }
            stale.extend(model.owned_local_date_tables(source, Some(column)));
            let dead = |v: &Variation| {
                v.relationship
                    .as_deref()
                    .is_none_or(|r| !model.relationships.iter().any(|x| names_eq(&x.name, r)))
                    || v.table().is_none_or(|t| {
                        model
                            .table(t)
                            .is_none_or(|t| model.is_genuine_local_date_table(t))
                    })
            };
            let Some(target) = plan
                .tables
                .iter_mut()
                .find(|t| t.id == source.id && names_eq(&t.name, &source.name))
                .and_then(|t| {
                    t.columns
                        .iter_mut()
                        .find(|c| c.id == column.id && names_eq(&c.name, &column.name))
                })
            else {
                continue;
            };
            if target.remove_variations(&dead) {
                plan.columns
                    .push(ColumnRef::new(&source.name, &column.name));
            }
            if !target.variations().is_empty() {
                continue;
            }
            let name = unique(
                || format!("{LOCAL_DATE_TABLE_PREFIX}{}", new_guid()),
                &taken,
            );
            taken.insert(name_key(&name));
            let local = local_table(&template, &name, source, column, lineage, new_guid);
            let relationship_name = unique(&mut *new_guid, &rel_taken);
            let date_column = date_column_name(&local);
            let mut relationship = Relationship::new(
                relationship_name.clone(),
                ColumnRef::new(&source.name, &column.name),
                ColumnRef::new(&name, &date_column),
            );
            relationship.extra.insert(
                JOIN_ON_DATE_BEHAVIOR.into(),
                PropValue::Text(DATE_PART_ONLY.into()),
            );
            let hierarchy = local
                .hierarchies
                .first()
                .map_or_else(|| DATE_HIERARCHY.to_owned(), |h| h.name.clone());
            let variation = Variation {
                name: VARIATION_NAME.into(),
                relationship: Some(relationship_name),
                default_hierarchy: Some(HierarchyRef {
                    table: name.clone(),
                    hierarchy,
                }),
                default_column: None,
                is_default: true,
            };
            target.add_variation(&variation, style);
            let column_ref = ColumnRef::new(&source.name, &column.name);
            if !plan.columns.contains(&column_ref) {
                plan.columns.push(column_ref);
            }
            plan.created_tables.push(name);
            plan.tables.push(local);
            plan.relationships.push(relationship);
        }
    }
    if !stale.is_empty() {
        let is_stale = |t: &str| stale.iter().any(|s| names_eq(s, t));
        plan.tables.retain(|t| !is_stale(&t.name));
        plan.relationships
            .retain(|r| !is_stale(&r.from.table) && !is_stale(&r.to.table));
        plan.removed_tables.extend(stale);
    }
}

/// `true` when a variation of `table[column]` already shows an existing
/// local date table through a relationship that joins them.
fn has_local_table(model: &Model, table: &str, column: &Column) -> bool {
    column
        .variations()
        .iter()
        .any(|v| model.is_live_auto_date_variation(table, &column.name, v))
}

fn unique(mut make: impl FnMut() -> String, taken: &std::collections::HashSet<String>) -> String {
    let mut name = make();
    for _ in 0..8 {
        if !taken.contains(&name_key(&name)) {
            break;
        }
        name = make();
    }
    name
}

fn date_column_name(table: &Table) -> String {
    table
        .columns
        .iter()
        .find(|c| {
            c.data_category
                .as_deref()
                .is_some_and(|d| d.eq_ignore_ascii_case(PADDED_DATES_CATEGORY))
        })
        .or_else(|| table.column("Date"))
        .map_or_else(|| "Date".to_owned(), |c| c.name.clone())
}

/// `Calendar(Date(Year(MIN('T'[C])), 1, 1), Date(Year(MAX('T'[C])), 12, 31))`:
/// the whole years `table[column]` spans (Desktop's expression; the table is
/// always quoted).
pub fn local_date_table_expression(table: &str, column: &str) -> String {
    let column_ref = format!(
        "'{}'[{}]",
        table.replace('\'', "''"),
        column.replace(']', "]]")
    );
    format!("Calendar(Date(Year(MIN({column_ref})), 1, 1), Date(Year(MAX({column_ref})), 12, 31))")
}

struct ColumnSpec {
    name: &'static str,
    expression: &'static str,
    category: &'static str,
    sort_by: Option<&'static str>,
    template_id: &'static str,
    data_type: DataType,
}

const CALCULATED_COLUMNS: [ColumnSpec; 6] = [
    ColumnSpec {
        name: "Year",
        expression: "YEAR([Date])",
        category: "Years",
        sort_by: None,
        template_id: "Year",
        data_type: DataType::Int64,
    },
    ColumnSpec {
        name: "MonthNo",
        expression: "MONTH([Date])",
        category: "MonthOfYear",
        sort_by: None,
        template_id: "MonthNumber",
        data_type: DataType::Int64,
    },
    ColumnSpec {
        name: "Month",
        expression: "FORMAT([Date], \"MMMM\")",
        category: "Months",
        sort_by: Some("MonthNo"),
        template_id: "Month",
        data_type: DataType::String,
    },
    ColumnSpec {
        name: "QuarterNo",
        expression: "INT(([MonthNo] + 2) / 3)",
        category: "QuarterOfYear",
        sort_by: None,
        template_id: "QuarterNumber",
        data_type: DataType::Int64,
    },
    ColumnSpec {
        name: "Quarter",
        expression: "\"Qtr \" & [QuarterNo]",
        category: "Quarters",
        sort_by: Some("QuarterNo"),
        template_id: "Quarter",
        data_type: DataType::String,
    },
    ColumnSpec {
        name: "Day",
        expression: "DAY([Date])",
        category: "DayOfMonth",
        sort_by: None,
        template_id: "Day",
        data_type: DataType::Int64,
    },
];

const HIERARCHY_LEVELS: [&str; 4] = ["Year", "Quarter", "Month", "Day"];

fn summarization_set_by_user() -> Annotation {
    Annotation::new("SummarizationSetBy", "User")
}

/// The template table Desktop creates first (`DateTableTemplate_<guid>`).
fn build_template(
    style: AutoDateStyle,
    lineage: bool,
    new_guid: &mut dyn FnMut() -> String,
) -> Table {
    let tmsl = style == AutoDateStyle::Tmsl;
    let name = format!("{DATE_TABLE_TEMPLATE_PREFIX}{}", new_guid());
    let mut tag = |on: bool| on.then(&mut *new_guid);
    let lineage_tag = tag(lineage);
    let mut columns = vec![Column {
        name: "Date".into(),
        lineage_tag: tag(lineage),
        data_type: if tmsl {
            DataType::DateTime
        } else {
            DataType::Automatic
        },
        kind: ColumnKind::CalculatedTableColumn {
            source_column: "[Date]".into(),
        },
        is_hidden: true,
        is_name_inferred: true,
        is_data_type_inferred: tmsl,
        summarize_by: Some(SummarizeBy::None),
        data_category: Some(PADDED_DATES_CATEGORY.into()),
        annotations: vec![summarization_set_by_user()],
        ..Column::default()
    }];
    for spec in &CALCULATED_COLUMNS {
        columns.push(Column {
            name: spec.name.into(),
            lineage_tag: tag(lineage),
            data_type: if tmsl {
                spec.data_type.clone()
            } else {
                DataType::Automatic
            },
            kind: ColumnKind::Calculated {
                expression: spec.expression.into(),
            },
            is_hidden: true,
            is_data_type_inferred: tmsl,
            summarize_by: Some(SummarizeBy::None),
            sort_by_column: spec.sort_by.map(str::to_owned),
            data_category: Some(spec.category.into()),
            annotations: vec![
                summarization_set_by_user(),
                Annotation::new("TemplateId", spec.template_id),
            ],
            ..Column::default()
        });
    }
    let hierarchy_tag = tag(lineage);
    let levels = HIERARCHY_LEVELS
        .iter()
        .zip(0i64..)
        .map(|(level, ordinal)| Level {
            name: (*level).into(),
            ordinal: tmsl.then_some(ordinal),
            column: (*level).into(),
            lineage_tag: tag(lineage),
            ..Level::default()
        })
        .collect();
    let hierarchy = Hierarchy {
        name: DATE_HIERARCHY.into(),
        lineage_tag: hierarchy_tag,
        levels,
        annotations: vec![Annotation::new("TemplateId", "DateHierarchy")],
        ..Hierarchy::default()
    };
    let partition = calculated_partition(&name, TEMPLATE_CALENDAR, new_guid);
    Table {
        name,
        lineage_tag,
        is_hidden: true,
        is_private: true,
        columns,
        partitions: vec![partition],
        hierarchies: vec![hierarchy],
        annotations: vec![
            Annotation::new(DATE_TABLE_TEMPLATE_ANNOTATION, "true"),
            Annotation::new("DefaultItem", "DateHierarchy"),
        ],
        ..Table::default()
    }
}

fn calculated_partition(
    table: &str,
    expression: &str,
    new_guid: &mut dyn FnMut() -> String,
) -> Partition {
    Partition {
        name: format!("{table}-{}", new_guid()),
        mode: PartitionMode::Import,
        source: PartitionSource::Calculated {
            expression: expression.into(),
        },
        ..Partition::default()
    }
}

/// A local date table for `source[column]`, built from the template's
/// columns and hierarchies with fresh identities.
fn local_table(
    template: &Table,
    name: &str,
    source: &Table,
    column: &Column,
    lineage: bool,
    new_guid: &mut dyn FnMut() -> String,
) -> Table {
    let lineage = lineage || template.lineage_tag.is_some();
    let mut tag = |on: bool| on.then(&mut *new_guid);
    let lineage_tag = tag(lineage);
    let columns = template
        .columns
        .iter()
        .map(|c| Column {
            id: ObjectId::UNASSIGNED,
            lineage_tag: tag(lineage),
            source_lineage_tag: None,
            extra: PropertyBag::new(),
            origin: None,
            ..c.clone()
        })
        .collect();
    let hierarchies = template
        .hierarchies
        .iter()
        .map(|h| Hierarchy {
            id: ObjectId::UNASSIGNED,
            lineage_tag: tag(lineage),
            extra: PropertyBag::new(),
            origin: None,
            levels: h
                .levels
                .iter()
                .map(|l| Level {
                    id: ObjectId::UNASSIGNED,
                    lineage_tag: tag(lineage),
                    extra: PropertyBag::new(),
                    ..l.clone()
                })
                .collect(),
            ..h.clone()
        })
        .collect();
    let partition = calculated_partition(
        name,
        &local_date_table_expression(&source.name, &column.name),
        new_guid,
    );
    let mut extra = PropertyBag::new();
    extra.insert("showAsVariationsOnly".into(), PropValue::Bool(true));
    Table {
        name: name.to_owned(),
        lineage_tag,
        is_hidden: true,
        columns,
        partitions: vec![partition],
        hierarchies,
        annotations: vec![Annotation::new(LOCAL_DATE_TABLE_ANNOTATION, "true")],
        extra,
        ..Table::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guids() -> impl FnMut() -> String {
        let mut n = 0u32;
        move || {
            n += 1;
            format!("00000000-0000-0000-0000-{n:012}")
        }
    }

    fn model() -> Model {
        let mut orders = Table::new("Orders");
        orders.lineage_tag = Some("t1".into());
        orders.partitions.push(Partition {
            name: "Orders".into(),
            ..Partition::default()
        });
        orders
            .columns
            .push(Column::data("Order Date", DataType::DateTime));
        orders
            .columns
            .push(Column::data("Ship Date", DataType::DateTime));
        orders
            .columns
            .push(Column::data("Amount", DataType::Double));
        let mut time = Column::data("Time", DataType::DateTime);
        time.annotations
            .push(Annotation::new("UnderlyingDateTimeDataType", "Time"));
        orders.columns.push(time);
        let mut date = Table::new("Date");
        date.data_category = Some("Time".into());
        date.partitions.push(Partition {
            name: "Date".into(),
            source: PartitionSource::Calculated {
                expression: "CALENDARAUTO()".into(),
            },
            ..Partition::default()
        });
        date.columns.push(Column::data("Date", DataType::DateTime));
        let mut model = Model {
            tables: vec![orders, date],
            ..Model::default()
        };
        model.relationships.push(Relationship::new(
            "r1",
            ColumnRef::new("Orders", "Ship Date"),
            ColumnRef::new("Date", "Date"),
        ));
        model
            .annotations
            .push(Annotation::new(TIME_INTELLIGENCE_ANNOTATION, "0"));
        model
    }

    #[test]
    fn turning_on_creates_the_template_and_one_local_table_per_eligible_column() {
        let model = model();
        let plan = plan_auto_date_time(&model, true, AutoDateStyle::Tmdl, &mut guids()).unwrap();
        // Only Orders[Order Date]: Ship Date is a many side, Time a time of
        // day, Date[Date] on a marked date table.
        assert_eq!(plan.columns, vec![ColumnRef::new("Orders", "Order Date")]);
        assert_eq!(plan.created_tables.len(), 2);
        let template = &plan.tables[0];
        assert!(template.is_date_table_template() && template.is_private && template.is_hidden);
        assert_eq!(template.calculated_expression(), Some(TEMPLATE_CALENDAR));
        let local = plan.tables.last().unwrap();
        assert!(local.is_local_date_table() && local.is_hidden && !local.is_private);
        assert_eq!(
            local.calculated_expression(),
            Some(
                "Calendar(Date(Year(MIN('Orders'[Order Date])), 1, 1), Date(Year(MAX('Orders'[Order Date])), 12, 31))"
            )
        );
        let names: Vec<&str> = local.columns.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Date",
                "Year",
                "MonthNo",
                "Month",
                "QuarterNo",
                "Quarter",
                "Day"
            ]
        );
        assert!(local.columns.iter().all(|c| c.lineage_tag.is_some()));
        assert_eq!(local.hierarchies[0].name, DATE_HIERARCHY);
        let rel = plan.relationships.last().unwrap();
        assert!(rel.joins_on_date_part());
        assert!(rel.to.matches(&local.name, "Date"));
        let column = plan.tables[1].column("Order Date").unwrap();
        let variation = column.default_variation().unwrap();
        assert_eq!(variation.relationship.as_deref(), Some(rel.name.as_str()));
        assert_eq!(
            variation.default_hierarchy.unwrap(),
            HierarchyRef {
                table: local.name.clone(),
                hierarchy: DATE_HIERARCHY.into()
            }
        );
        assert_eq!(
            find_annotation(&plan.annotations, TIME_INTELLIGENCE_ANNOTATION),
            Some("1")
        );
    }

    #[test]
    fn on_then_off_restores_the_model_and_both_are_idempotent() {
        let model = model();
        let plan = plan_auto_date_time(&model, true, AutoDateStyle::Tmdl, &mut guids()).unwrap();
        let on = Model {
            tables: plan.tables,
            relationships: plan.relationships,
            annotations: plan.annotations,
            ..model.clone()
        };
        assert!(plan_auto_date_time(&on, true, AutoDateStyle::Tmdl, &mut guids()).is_none());
        let off = plan_auto_date_time(&on, false, AutoDateStyle::Tmdl, &mut guids()).unwrap();
        assert_eq!(off.removed_tables.len(), 2);
        assert_eq!(off.tables, model.tables);
        assert_eq!(off.relationships, model.relationships);
        assert_eq!(off.annotations, model.annotations);
        assert!(plan_auto_date_time(&model, false, AutoDateStyle::Tmdl, &mut guids()).is_none());
    }

    #[test]
    fn variations_read_and_write_both_shapes() {
        let variation = Variation {
            name: "Variation".into(),
            relationship: Some("abc".into()),
            default_hierarchy: Some(HierarchyRef {
                table: "LocalDateTable_1".into(),
                hierarchy: "Date Hierarchy".into(),
            }),
            default_column: None,
            is_default: true,
        };
        let mut tmdl = Column::data("D", DataType::DateTime);
        tmdl.add_variation(&variation, AutoDateStyle::Tmdl);
        assert!(matches!(
            tmdl.extra.get("variation"),
            Some(PropValue::Object(_))
        ));
        let mut tmsl = Column::data("D", DataType::DateTime);
        tmsl.add_variation(&variation, AutoDateStyle::Tmsl);
        assert_eq!(
            tmsl.extra.get("variations").map(PropValue::to_json),
            Some(serde_json::json!([{
                "name": "Variation",
                "relationship": "abc",
                "defaultHierarchy": {"table": "LocalDateTable_1", "hierarchy": "Date Hierarchy"},
                "isDefault": true
            }]))
        );
        for column in [&tmdl, &tmsl] {
            assert_eq!(column.variations(), vec![variation.clone()]);
        }
        let other = Variation {
            name: "Other".into(),
            ..variation.clone()
        };
        tmdl.add_variation(&other, AutoDateStyle::Tmdl);
        assert!(matches!(tmdl.extra.get("variation"), Some(PropValue::List(l)) if l.len() == 2));
        assert!(tmdl.remove_variations(&|v| v.name == "Variation"));
        assert_eq!(tmdl.variations(), vec![other]);
        assert!(tmsl.remove_variations(&|_| true));
        assert!(tmsl.extra.is_empty());
    }

    #[test]
    fn tmsl_style_spells_types_and_level_ordinals() {
        let mut model = model();
        model.tables.iter_mut().for_each(|t| t.lineage_tag = None);
        let plan = plan_auto_date_time(&model, true, AutoDateStyle::Tmsl, &mut guids()).unwrap();
        let local = plan.tables.last().unwrap();
        assert_eq!(local.columns[0].data_type, DataType::DateTime);
        assert!(local.columns.iter().all(|c| c.is_data_type_inferred));
        assert!(local.columns.iter().all(|c| c.lineage_tag.is_none()));
        assert_eq!(local.hierarchies[0].levels[3].ordinal, Some(3));
        assert!(matches!(
            plan.tables[1]
                .column("Order Date")
                .unwrap()
                .extra
                .get("variations"),
            Some(PropValue::Json(_))
        ));
    }
}
