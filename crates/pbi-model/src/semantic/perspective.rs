//! Perspectives (TOM `Perspective`, `PerspectiveTable`,
//! `PerspectiveColumn`, `PerspectiveMeasure`, `PerspectiveHierarchy`): a
//! named subset of the model's tables, columns, measures and hierarchies
//! that a client shows instead of the whole model. A perspective is not
//! security: queries still see every object.
//!
//! Membership stays in [`Perspective::extra`] in the shape of the file it
//! was read from, so an unchanged perspective is written back as it was:
//!
//! - TMDL: `perspectiveTable 'T'` children (key `perspectiveTable`, one
//!   [`RawObject`] each, a [`PropValue::List`] for several), each with an
//!   optional `includeAll` flag and `perspectiveColumn`,
//!   `perspectiveMeasure` and `perspectiveHierarchy` children.
//! - TMSL: a `tables` array of `{"name", "includeAll", "columns":
//!   [{"name"}], "measures": [...], "hierarchies": [...]}` objects.
//!
//! The typed accessors read either shape, and edits keep the shape in use
//! together with the entries' other properties (annotations, unknown
//! properties).

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::model::{MemberShape, Model};
use crate::ids::ObjectId;
use crate::names::names_eq;
use crate::props::{Annotation, PropValue, PropertyBag, RawObject};
use crate::serde_util::is_false;

/// Bag key of a TMDL perspective table (`perspectiveTable 'T'`).
const TMDL_TABLE: &str = "perspectiveTable";
/// Bag key of the TMSL perspective tables array.
const TMSL_TABLES: &str = "tables";
/// A perspective table includes every column, measure and hierarchy of its
/// table, also those added later.
const INCLUDE_ALL: &str = "includeAll";
/// Bag key of a TMDL annotation child.
const TMDL_ANNOTATION: &str = "annotation";
/// Key of the TMSL annotations array.
const TMSL_ANNOTATIONS: &str = "annotations";

/// A perspective. Its membership stays in `extra` (see the module
/// documentation), read and edited through [`Perspective::tables`],
/// [`Perspective::set_tables`] and the rename and remove helpers.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Perspective {
    pub id: ObjectId,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<Annotation>,
    #[serde(skip_serializing_if = "IndexMap::is_empty")]
    pub extra: PropertyBag,
}

/// One table of a perspective with its members.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PerspectiveTable {
    /// The table's name.
    pub table: String,
    /// Every column, measure and hierarchy of the table is in the
    /// perspective, also those added later; the lists may still name some.
    #[serde(skip_serializing_if = "is_false")]
    pub include_all: bool,
    /// Column names, in order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<String>,
    /// Measure names, in order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub measures: Vec<String>,
    /// Hierarchy names, in order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hierarchies: Vec<String>,
}

impl PerspectiveTable {
    /// The member list of `kind`.
    #[must_use]
    pub fn members(&self, kind: PerspectiveMember) -> &[String] {
        match kind {
            PerspectiveMember::Column => &self.columns,
            PerspectiveMember::Measure => &self.measures,
            PerspectiveMember::Hierarchy => &self.hierarchies,
        }
    }

    fn members_mut(&mut self, kind: PerspectiveMember) -> &mut Vec<String> {
        match kind {
            PerspectiveMember::Column => &mut self.columns,
            PerspectiveMember::Measure => &mut self.measures,
            PerspectiveMember::Hierarchy => &mut self.hierarchies,
        }
    }

    /// Whether the member `name` of `kind` is in the perspective (listed,
    /// or the table includes all).
    #[must_use]
    pub fn contains(&self, kind: PerspectiveMember, name: &str) -> bool {
        self.include_all || self.members(kind).iter().any(|m| names_eq(m, name))
    }
}

/// The kind of a perspective member.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PerspectiveMember {
    Column,
    Measure,
    Hierarchy,
}

impl PerspectiveMember {
    /// Every kind, in the order the formats list them.
    pub const ALL: [PerspectiveMember; 3] = [
        PerspectiveMember::Column,
        PerspectiveMember::Measure,
        PerspectiveMember::Hierarchy,
    ];

    /// The TMDL keyword (`perspectiveColumn`, …).
    #[must_use]
    pub fn tmdl_key(self) -> &'static str {
        match self {
            PerspectiveMember::Column => "perspectiveColumn",
            PerspectiveMember::Measure => "perspectiveMeasure",
            PerspectiveMember::Hierarchy => "perspectiveHierarchy",
        }
    }

    /// The TMSL array key (`columns`, …).
    #[must_use]
    pub fn tmsl_key(self) -> &'static str {
        match self {
            PerspectiveMember::Column => "columns",
            PerspectiveMember::Measure => "measures",
            PerspectiveMember::Hierarchy => "hierarchies",
        }
    }

    /// The kind in messages (`column`, …).
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            PerspectiveMember::Column => "column",
            PerspectiveMember::Measure => "measure",
            PerspectiveMember::Hierarchy => "hierarchy",
        }
    }
}

/// A named entry in either shape, with its other properties as JSON.
type Entry = (String, Map<String, Value>);

impl Perspective {
    /// The [`MemberShape`] the membership uses, if it lists any table.
    #[must_use]
    pub fn shape(&self) -> Option<MemberShape> {
        if self.extra.contains_key(TMDL_TABLE) {
            Some(MemberShape::Tmdl)
        } else if matches!(self.extra.get(TMSL_TABLES), Some(PropValue::Json(_))) {
            Some(MemberShape::Tmsl)
        } else {
            None
        }
    }

    /// The perspective's tables with their members, in order.
    #[must_use]
    pub fn tables(&self) -> Vec<PerspectiveTable> {
        let mut out = Vec::new();
        if let Some(value) = self.extra.get(TMDL_TABLE) {
            for item in items_of(value) {
                if let PropValue::Object(o) = item
                    && let Some(name) = &o.name
                {
                    let mut table = PerspectiveTable {
                        table: name.clone(),
                        include_all: o
                            .properties
                            .get(INCLUDE_ALL)
                            .and_then(PropValue::as_bool)
                            .unwrap_or(false),
                        ..PerspectiveTable::default()
                    };
                    for kind in PerspectiveMember::ALL {
                        if let Some(members) = o.properties.get(kind.tmdl_key()) {
                            table.members_mut(kind).extend(
                                items_of(members).into_iter().filter_map(|m| match m {
                                    PropValue::Object(o) => o.name.clone(),
                                    PropValue::Text(t) => Some(t.clone()),
                                    _ => None,
                                }),
                            );
                        }
                    }
                    out.push(table);
                }
            }
        }
        if let Some(PropValue::Json(Value::Array(items))) = self.extra.get(TMSL_TABLES) {
            for item in items {
                let Some(name) = item.get("name").and_then(Value::as_str) else {
                    continue;
                };
                let mut table = PerspectiveTable {
                    table: name.to_owned(),
                    include_all: item
                        .get(INCLUDE_ALL)
                        .is_some_and(|v| v.as_bool().unwrap_or(false)),
                    ..PerspectiveTable::default()
                };
                for kind in PerspectiveMember::ALL {
                    if let Some(Value::Array(members)) = item.get(kind.tmsl_key()) {
                        table.members_mut(kind).extend(
                            members
                                .iter()
                                .filter_map(|m| m.get("name").and_then(Value::as_str))
                                .map(str::to_owned),
                        );
                    }
                }
                out.push(table);
            }
        }
        out
    }

    /// The perspective's objects that exist in `model`, in model spelling
    /// and model order: a table including all lists all its columns,
    /// measures and hierarchies; members and tables the model no longer
    /// has are left out.
    #[must_use]
    pub fn resolve(&self, model: &Model) -> Vec<PerspectiveTable> {
        let tables = self.tables();
        model
            .tables
            .iter()
            .filter_map(|t| {
                let listed: Vec<&PerspectiveTable> = tables
                    .iter()
                    .filter(|p| names_eq(&p.table, &t.name))
                    .collect();
                if listed.is_empty() {
                    return None;
                }
                let has = |kind: PerspectiveMember, name: &str| {
                    listed.iter().any(|p| p.contains(kind, name))
                };
                Some(PerspectiveTable {
                    table: t.name.clone(),
                    include_all: listed.iter().any(|p| p.include_all),
                    columns: t
                        .columns
                        .iter()
                        .filter(|c| has(PerspectiveMember::Column, &c.name))
                        .map(|c| c.name.clone())
                        .collect(),
                    measures: t
                        .measures
                        .iter()
                        .filter(|m| has(PerspectiveMember::Measure, &m.name))
                        .map(|m| m.name.clone())
                        .collect(),
                    hierarchies: t
                        .hierarchies
                        .iter()
                        .filter(|h| has(PerspectiveMember::Hierarchy, &h.name))
                        .map(|h| h.name.clone())
                        .collect(),
                })
            })
            .collect()
    }

    /// Replaces the membership with `tables` (tables and members matched
    /// case-insensitively; blanks and duplicates dropped). A table or member
    /// kept by name keeps its entry as it was (annotations, unknown
    /// properties); new ones are added in the shape the perspective already
    /// uses, else in `shape`. An empty list removes the membership.
    pub fn set_tables(&mut self, tables: &[PerspectiveTable], shape: MemberShape) {
        let shape = self.shape().unwrap_or(shape);
        self.convert_shape(shape);
        let mut wanted: Vec<PerspectiveTable> = Vec::new();
        for t in tables {
            let name = t.table.trim();
            if name.is_empty() || wanted.iter().any(|w| names_eq(&w.table, name)) {
                continue;
            }
            let mut table = PerspectiveTable {
                table: name.to_owned(),
                include_all: t.include_all,
                ..PerspectiveTable::default()
            };
            for kind in PerspectiveMember::ALL {
                let list = table.members_mut(kind);
                for m in t.members(kind).iter().map(|m| m.trim()) {
                    if !m.is_empty() && !list.iter().any(|l| names_eq(l, m)) {
                        list.push(m.to_owned());
                    }
                }
            }
            wanted.push(table);
        }
        match shape {
            MemberShape::Tmdl => {
                let (index, old) = take(&mut self.extra, TMDL_TABLE);
                let old: Vec<PropValue> = old.map(into_items).unwrap_or_default();
                let items: Vec<PropValue> = wanted
                    .iter()
                    .map(|t| {
                        let prior = old.iter().find_map(|v| match v {
                            PropValue::Object(o)
                                if o.name.as_deref().is_some_and(|n| names_eq(n, &t.table)) =>
                            {
                                Some((**o).clone())
                            }
                            _ => None,
                        });
                        PropValue::Object(Box::new(tmdl_table(prior, t)))
                    })
                    .collect();
                put(&mut self.extra, TMDL_TABLE, index, from_items(items));
            }
            MemberShape::Tmsl => {
                let (index, old) = take(&mut self.extra, TMSL_TABLES);
                let old = match old {
                    Some(PropValue::Json(Value::Array(items))) => items,
                    _ => Vec::new(),
                };
                let items: Vec<Value> = wanted
                    .iter()
                    .map(|t| {
                        let prior = old.iter().find_map(|v| match v {
                            Value::Object(map)
                                if map
                                    .get("name")
                                    .and_then(Value::as_str)
                                    .is_some_and(|n| names_eq(n, &t.table)) =>
                            {
                                Some(map.clone())
                            }
                            _ => None,
                        });
                        Value::Object(tmsl_table(prior, t))
                    })
                    .collect();
                put(
                    &mut self.extra,
                    TMSL_TABLES,
                    index,
                    (!items.is_empty()).then(|| PropValue::Json(Value::Array(items))),
                );
            }
        }
    }

    /// Renames the perspective's entries of table `old` (matched
    /// case-insensitively) to `new`; `true` if one changed.
    pub fn rename_table(&mut self, old: &str, new: &str) -> bool {
        let mut changed = false;
        self.each_table(|name| {
            if names_eq(name, old) && name != new {
                new.clone_into(name);
                changed = true;
            }
        });
        changed
    }

    /// Removes the perspective's entries of `table` with their members;
    /// `true` if one was removed.
    pub fn remove_table(&mut self, table: &str) -> bool {
        let mut changed = false;
        if let Some(value) = self.extra.get_mut(TMDL_TABLE) {
            changed |= retain_items(value, |v| !is_named(v, table));
            if is_empty_list(value) {
                self.extra.shift_remove(TMDL_TABLE);
            }
        }
        if let Some(PropValue::Json(Value::Array(items))) = self.extra.get_mut(TMSL_TABLES) {
            let before = items.len();
            items.retain(|v| !json_named(v, table));
            if items.len() != before {
                changed = true;
                if items.is_empty() {
                    self.extra.shift_remove(TMSL_TABLES);
                }
            }
        }
        changed
    }

    /// Renames member `old` of `kind` in the entries of `table` to `new`;
    /// `true` if one changed.
    pub fn rename_member(
        &mut self,
        kind: PerspectiveMember,
        table: &str,
        old: &str,
        new: &str,
    ) -> bool {
        let mut changed = false;
        self.each_member_list(table, kind, |list| match list {
            MemberList::Tmdl(value) => {
                for item in items_mut(value) {
                    if let PropValue::Object(o) = item
                        && let Some(name) = &mut o.name
                        && names_eq(name, old)
                        && name != new
                    {
                        new.clone_into(name);
                        changed = true;
                    }
                }
            }
            MemberList::Tmsl(items) => {
                for item in items {
                    if let Some(Value::String(name)) = item.get_mut("name")
                        && names_eq(name, old)
                        && name != new
                    {
                        new.clone_into(name);
                        changed = true;
                    }
                }
            }
        });
        changed
    }

    /// Removes member `name` of `kind` from the entries of `table`; `true`
    /// if one was removed.
    pub fn remove_member(&mut self, kind: PerspectiveMember, table: &str, name: &str) -> bool {
        let mut changed = false;
        self.each_member_list(table, kind, |list| match list {
            MemberList::Tmdl(value) => changed |= retain_items(value, |v| !is_named(v, name)),
            MemberList::Tmsl(items) => {
                let before = items.len();
                items.retain(|v| !json_named(v, name));
                changed |= items.len() != before;
            }
        });
        if changed {
            self.drop_empty_member_lists(kind);
        }
        changed
    }

    /// Follows measure `name` moving from table `from` to table `to`: a
    /// measure in the perspective (listed, or its table includes all) is
    /// listed under `to` instead, so it stays in; `true` if anything
    /// changed.
    pub fn move_measure(&mut self, from: &str, to: &str, name: &str) -> bool {
        let mut tables = self.tables();
        let Some(source) = tables.iter_mut().find(|t| names_eq(&t.table, from)) else {
            return false;
        };
        let listed = source.measures.iter().any(|m| names_eq(m, name));
        if !listed && !source.include_all {
            return false;
        }
        source.measures.retain(|m| !names_eq(m, name));
        let mut changed = listed;
        match tables.iter_mut().find(|t| names_eq(&t.table, to)) {
            Some(target) if target.contains(PerspectiveMember::Measure, name) => {}
            Some(target) => {
                target.measures.push(name.to_owned());
                changed = true;
            }
            None => {
                tables.push(PerspectiveTable {
                    table: to.to_owned(),
                    measures: vec![name.to_owned()],
                    ..PerspectiveTable::default()
                });
                changed = true;
            }
        }
        if changed {
            let shape = self.shape().unwrap_or(MemberShape::Tmdl);
            self.set_tables(&tables, shape);
        }
        changed
    }

    /// Rewrites the membership in `shape`, keeping the tables, members,
    /// their order and other properties: a model read from TMSL written as
    /// TMDL (or the reverse) lists it as the target format does.
    pub fn convert_shape(&mut self, shape: MemberShape) {
        let (key, other) = match shape {
            MemberShape::Tmdl => (TMDL_TABLE, TMSL_TABLES),
            MemberShape::Tmsl => (TMSL_TABLES, TMDL_TABLE),
        };
        let other_present = match shape {
            MemberShape::Tmdl => matches!(self.extra.get(other), Some(PropValue::Json(_))),
            MemberShape::Tmsl => self.extra.contains_key(other),
        };
        if !other_present {
            return;
        }
        let entries = self.table_entries();
        let index = [key, other]
            .iter()
            .filter_map(|k| self.extra.get_index_of(*k))
            .min();
        self.extra.shift_remove(TMDL_TABLE);
        if matches!(self.extra.get(TMSL_TABLES), Some(PropValue::Json(_))) {
            self.extra.shift_remove(TMSL_TABLES);
        }
        let value = match shape {
            MemberShape::Tmdl => from_items(
                entries
                    .into_iter()
                    .map(|(name, props)| PropValue::Object(Box::new(json_to_tmdl(name, props))))
                    .collect(),
            ),
            MemberShape::Tmsl => (!entries.is_empty()).then(|| {
                PropValue::Json(Value::Array(
                    entries
                        .into_iter()
                        .map(|(name, props)| Value::Object(named_json(name, props)))
                        .collect(),
                ))
            }),
        };
        put(&mut self.extra, key, index, value);
    }

    /// Every table entry as JSON in the TMSL shape (members under
    /// `columns`, …, annotations under `annotations`).
    fn table_entries(&self) -> Vec<Entry> {
        let mut out = Vec::new();
        if let Some(value) = self.extra.get(TMDL_TABLE) {
            for item in items_of(value) {
                if let PropValue::Object(o) = item
                    && let Some(name) = &o.name
                {
                    out.push((name.clone(), tmdl_to_json(&o.properties)));
                }
            }
        }
        if let Some(PropValue::Json(Value::Array(items))) = self.extra.get(TMSL_TABLES) {
            for item in items {
                if let Value::Object(map) = item
                    && let Some(name) = map.get("name").and_then(Value::as_str)
                {
                    let mut props = map.clone();
                    props.remove("name");
                    out.push((name.to_owned(), props));
                }
            }
        }
        out
    }

    /// Calls `f` with the name of every table entry.
    fn each_table(&mut self, mut f: impl FnMut(&mut String)) {
        if let Some(value) = self.extra.get_mut(TMDL_TABLE) {
            for item in items_mut(value) {
                if let PropValue::Object(o) = item
                    && let Some(name) = &mut o.name
                {
                    f(name);
                }
            }
        }
        if let Some(PropValue::Json(Value::Array(items))) = self.extra.get_mut(TMSL_TABLES) {
            for item in items {
                if let Some(Value::String(name)) = item.get_mut("name") {
                    f(name);
                }
            }
        }
    }

    /// Calls `f` with the member list of `kind` of every entry of `table`.
    fn each_member_list(
        &mut self,
        table: &str,
        kind: PerspectiveMember,
        mut f: impl FnMut(MemberList<'_>),
    ) {
        if let Some(value) = self.extra.get_mut(TMDL_TABLE) {
            for item in items_mut(value) {
                if let PropValue::Object(o) = item
                    && o.name.as_deref().is_some_and(|n| names_eq(n, table))
                    && let Some(list) = o.properties.get_mut(kind.tmdl_key())
                {
                    f(MemberList::Tmdl(list));
                }
            }
        }
        if let Some(PropValue::Json(Value::Array(items))) = self.extra.get_mut(TMSL_TABLES) {
            for item in items {
                if json_named(item, table)
                    && let Some(Value::Array(list)) = item.get_mut(kind.tmsl_key())
                {
                    f(MemberList::Tmsl(list));
                }
            }
        }
    }

    /// Removes member lists of `kind` left empty by a removal.
    fn drop_empty_member_lists(&mut self, kind: PerspectiveMember) {
        if let Some(value) = self.extra.get_mut(TMDL_TABLE) {
            for item in items_mut(value) {
                if let PropValue::Object(o) = item
                    && o.properties.get(kind.tmdl_key()).is_some_and(is_empty_list)
                {
                    o.properties.shift_remove(kind.tmdl_key());
                }
            }
        }
        if let Some(PropValue::Json(Value::Array(items))) = self.extra.get_mut(TMSL_TABLES) {
            for item in items {
                if let Value::Object(map) = item
                    && map
                        .get(kind.tmsl_key())
                        .is_some_and(|v| v.as_array().is_some_and(Vec::is_empty))
                {
                    map.remove(kind.tmsl_key());
                }
            }
        }
    }
}

impl Model {
    /// The perspective named `name` (case-insensitive).
    #[must_use]
    pub fn perspective(&self, name: &str) -> Option<&Perspective> {
        self.perspectives.iter().find(|p| names_eq(&p.name, name))
    }
}

/// A member list in either shape.
enum MemberList<'a> {
    Tmdl(&'a mut PropValue),
    Tmsl(&'a mut Vec<Value>),
}

/// The items of a TMDL value: the list's items, or the value itself.
fn items_of(value: &PropValue) -> Vec<&PropValue> {
    match value {
        PropValue::List(items) => items.iter().collect(),
        single => vec![single],
    }
}

fn items_mut(value: &mut PropValue) -> Vec<&mut PropValue> {
    match value {
        PropValue::List(items) => items.iter_mut().collect(),
        single => vec![single],
    }
}

fn into_items(value: PropValue) -> Vec<PropValue> {
    match value {
        PropValue::List(items) => items,
        single => vec![single],
    }
}

/// One item stays a single value, several a list, none nothing.
fn from_items(mut items: Vec<PropValue>) -> Option<PropValue> {
    match items.len() {
        0 => None,
        1 => items.pop(),
        _ => Some(PropValue::List(items)),
    }
}

/// Keeps the items `keep` accepts; `true` if one was dropped. A list left
/// with one item becomes that item; one left with none stays an empty list
/// (see [`is_empty_list`]).
fn retain_items(value: &mut PropValue, keep: impl Fn(&PropValue) -> bool) -> bool {
    match value {
        PropValue::List(items) => {
            let before = items.len();
            items.retain(|v| keep(v));
            let changed = items.len() != before;
            if items.len() == 1
                && let Some(single) = items.pop()
            {
                *value = single;
            }
            changed
        }
        single => {
            if keep(single) {
                false
            } else {
                *single = PropValue::List(Vec::new());
                true
            }
        }
    }
}

fn is_empty_list(value: &PropValue) -> bool {
    matches!(value, PropValue::List(items) if items.is_empty())
}

fn is_named(value: &PropValue, name: &str) -> bool {
    match value {
        PropValue::Object(o) => o.name.as_deref().is_some_and(|n| names_eq(n, name)),
        PropValue::Text(t) => names_eq(t, name),
        _ => false,
    }
}

fn json_named(value: &Value, name: &str) -> bool {
    value
        .get("name")
        .and_then(Value::as_str)
        .is_some_and(|n| names_eq(n, name))
}

/// Removes `key` from `bag`, returning its position and value.
fn take(bag: &mut PropertyBag, key: &str) -> (Option<usize>, Option<PropValue>) {
    match bag.shift_remove_full(key) {
        Some((index, _, value)) => (Some(index), Some(value)),
        None => (None, None),
    }
}

/// Inserts `value` under `key` at `index` (last when `None`).
fn put(bag: &mut PropertyBag, key: &str, index: Option<usize>, value: Option<PropValue>) {
    if let Some(value) = value {
        let index = index.unwrap_or(bag.len()).min(bag.len());
        bag.shift_insert(index, key.to_owned(), value);
    }
}

/// The TMDL entry of `table`, from its prior entry if any.
fn tmdl_table(prior: Option<RawObject>, table: &PerspectiveTable) -> RawObject {
    let mut o = prior.unwrap_or_default();
    if o.name.is_none() {
        o.name = Some(table.table.clone());
    }
    if table.include_all {
        if !o
            .properties
            .get(INCLUDE_ALL)
            .and_then(PropValue::as_bool)
            .unwrap_or(false)
        {
            match o.properties.get_mut(INCLUDE_ALL) {
                Some(slot) => *slot = PropValue::Bool(true),
                None => {
                    o.properties
                        .shift_insert(0, INCLUDE_ALL.to_owned(), PropValue::Bool(true));
                }
            }
        }
    } else {
        o.properties.shift_remove(INCLUDE_ALL);
    }
    for kind in PerspectiveMember::ALL {
        let key = kind.tmdl_key();
        let (index, old) = take(&mut o.properties, key);
        let old: Vec<PropValue> = old.map(into_items).unwrap_or_default();
        let items: Vec<PropValue> = table
            .members(kind)
            .iter()
            .map(|name| {
                old.iter()
                    .find(|v| matches!(v, PropValue::Object(_)) && is_named(v, name))
                    .cloned()
                    .unwrap_or_else(|| {
                        PropValue::Object(Box::new(RawObject {
                            name: Some(name.clone()),
                            ..RawObject::default()
                        }))
                    })
            })
            .collect();
        // A new member list goes after the kinds before it, else before
        // those after it, else before the annotations.
        let index = index
            .or_else(|| {
                PerspectiveMember::ALL
                    .iter()
                    .take_while(|k| **k != kind)
                    .filter_map(|k| o.properties.get_index_of(k.tmdl_key()))
                    .max()
                    .map(|i| i + 1)
            })
            .or_else(|| {
                PerspectiveMember::ALL
                    .iter()
                    .skip_while(|k| **k != kind)
                    .filter_map(|k| o.properties.get_index_of(k.tmdl_key()))
                    .min()
            })
            .or_else(|| o.properties.get_index_of(TMDL_ANNOTATION));
        put(&mut o.properties, key, index, from_items(items));
    }
    o
}

/// The TMSL entry of `table`, from its prior entry if any: the entry's key
/// order is kept; `includeAll` goes after the name and a new member array
/// after the kinds before it (else before the annotations).
fn tmsl_table(prior: Option<Map<String, Value>>, table: &PerspectiveTable) -> Map<String, Value> {
    let map = prior.unwrap_or_default();
    let include_all = table.include_all.then(|| match map.get(INCLUDE_ALL) {
        Some(v) if v.as_bool() == Some(true) => v.clone(),
        _ => Value::Bool(true),
    });
    let member = |kind: PerspectiveMember| {
        let old: &[Value] = match map.get(kind.tmsl_key()) {
            Some(Value::Array(items)) => items,
            _ => &[],
        };
        let items: Vec<Value> = table
            .members(kind)
            .iter()
            .map(|name| {
                old.iter()
                    .find(|v| json_named(v, name))
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!({ "name": name }))
            })
            .collect();
        (!items.is_empty()).then_some(Value::Array(items))
    };
    let mut out = Map::new();
    let name = match map.get("name") {
        Some(Value::String(n)) => n.clone(),
        _ => table.table.clone(),
    };
    out.insert("name".to_owned(), Value::String(name));
    if let Some(v) = &include_all {
        out.insert(INCLUDE_ALL.to_owned(), v.clone());
    }
    let add_members = |out: &mut Map<String, Value>, upto: Option<PerspectiveMember>| {
        for kind in PerspectiveMember::ALL {
            if Some(kind) == upto {
                break;
            }
            if !out.contains_key(kind.tmsl_key())
                && let Some(v) = member(kind)
            {
                out.insert(kind.tmsl_key().to_owned(), v);
            }
        }
    };
    for (key, value) in &map {
        if key == "name" || key == INCLUDE_ALL {
            continue;
        }
        if let Some(&kind) = PerspectiveMember::ALL.iter().find(|k| k.tmsl_key() == key) {
            add_members(&mut out, Some(kind));
            if let Some(v) = member(kind) {
                out.insert(key.clone(), v);
            }
            continue;
        }
        if key == TMSL_ANNOTATIONS || key == "extendedProperties" {
            add_members(&mut out, None);
        }
        out.insert(key.clone(), value.clone());
    }
    add_members(&mut out, None);
    out
}
/// The properties of a TMDL table or member entry as TMSL JSON: member
/// children as `columns`/`measures`/`hierarchies` arrays, annotations as
/// the `annotations` array.
fn tmdl_to_json(bag: &PropertyBag) -> Map<String, Value> {
    let mut map = Map::new();
    for (key, value) in bag {
        if let Some(kind) = PerspectiveMember::ALL.iter().find(|k| k.tmdl_key() == key) {
            let items: Vec<Value> = items_of(value)
                .into_iter()
                .filter_map(|v| match v {
                    PropValue::Object(o) => o
                        .name
                        .clone()
                        .map(|n| Value::Object(named_json(n, tmdl_to_json(&o.properties)))),
                    PropValue::Text(t) => Some(serde_json::json!({ "name": t })),
                    _ => None,
                })
                .collect();
            map.insert(kind.tmsl_key().to_owned(), Value::Array(items));
        } else if key == TMDL_ANNOTATION {
            let items: Vec<Value> = items_of(value)
                .into_iter()
                .filter_map(|v| match v {
                    PropValue::Object(o) => o.name.clone().map(|n| {
                        serde_json::json!({
                            "name": n,
                            "value": o.expression.clone().unwrap_or_default(),
                        })
                    }),
                    _ => None,
                })
                .collect();
            map.insert(TMSL_ANNOTATIONS.to_owned(), Value::Array(items));
        } else {
            map.insert(key.clone(), value.to_json());
        }
    }
    map
}

/// A TMDL entry named `name` from TMSL JSON properties (see
/// [`tmdl_to_json`]).
fn json_to_tmdl(name: String, props: Map<String, Value>) -> RawObject {
    let mut bag = PropertyBag::new();
    for (key, value) in props {
        if let Some(kind) = PerspectiveMember::ALL.iter().find(|k| k.tmsl_key() == key) {
            let items: Vec<PropValue> = value
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|m| {
                    let Value::Object(map) = m else { return None };
                    let name = map.get("name").and_then(Value::as_str)?.to_owned();
                    let mut props = map.clone();
                    props.remove("name");
                    Some(PropValue::Object(Box::new(json_to_tmdl(name, props))))
                })
                .collect();
            if let Some(v) = from_items(items) {
                bag.insert(kind.tmdl_key().to_owned(), v);
            }
        } else if key == TMSL_ANNOTATIONS {
            let items: Vec<PropValue> = value
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|a| {
                    let name = a.get("name").and_then(Value::as_str)?;
                    let value = match a.get("value") {
                        Some(Value::String(s)) => s.clone(),
                        Some(other) => other.to_string(),
                        None => String::new(),
                    };
                    Some(PropValue::Object(Box::new(RawObject {
                        name: Some(name.to_owned()),
                        expression: Some(value),
                        ..RawObject::default()
                    })))
                })
                .collect();
            if let Some(v) = from_items(items) {
                bag.insert(TMDL_ANNOTATION.to_owned(), v);
            }
        } else {
            let v = match value {
                Value::String(s) => PropValue::Text(s),
                Value::Bool(b) => PropValue::Bool(b),
                other => PropValue::Json(other),
            };
            bag.insert(key, v);
        }
    }
    RawObject {
        name: Some(name),
        properties: bag,
        ..RawObject::default()
    }
}

fn named_json(name: String, props: Map<String, Value>) -> Map<String, Value> {
    let mut map = Map::new();
    map.insert("name".to_owned(), Value::String(name));
    map.extend(props);
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmdl_object(name: &str, props: Vec<(&str, PropValue)>) -> PropValue {
        PropValue::Object(Box::new(RawObject {
            name: Some(name.to_owned()),
            properties: props.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
            ..RawObject::default()
        }))
    }

    /// `perspectiveTable Sales` with two columns, a measure and an
    /// annotation, and `perspectiveTable Stores` including all, as the TMDL
    /// reader stores them.
    fn tmdl_perspective() -> Perspective {
        let mut p = Perspective {
            name: "Sales View".into(),
            ..Perspective::default()
        };
        p.extra.insert(
            TMDL_TABLE.into(),
            PropValue::List(vec![
                tmdl_object(
                    "Sales",
                    vec![
                        (
                            "perspectiveColumn",
                            PropValue::List(vec![
                                tmdl_object("Quantity", vec![]),
                                tmdl_object("Unit Price", vec![]),
                            ]),
                        ),
                        ("perspectiveMeasure", tmdl_object("Sales Amount", vec![])),
                        (
                            "annotation",
                            PropValue::Object(Box::new(RawObject {
                                name: Some("Note".into()),
                                expression: Some("x".into()),
                                ..RawObject::default()
                            })),
                        ),
                    ],
                ),
                tmdl_object("Stores", vec![("includeAll", PropValue::Bool(true))]),
            ]),
        );
        p
    }

    fn tmsl_perspective() -> Perspective {
        let mut p = Perspective {
            name: "Sales View".into(),
            ..Perspective::default()
        };
        p.extra.insert(
            TMSL_TABLES.into(),
            PropValue::Json(serde_json::json!([
                {
                    "name": "Sales",
                    "columns": [{"name": "Quantity"}, {"name": "Unit Price"}],
                    "measures": [{"name": "Sales Amount"}],
                    "annotations": [{"name": "Note", "value": "x"}]
                },
                {"name": "Stores", "includeAll": true}
            ])),
        );
        p
    }

    fn expected() -> Vec<PerspectiveTable> {
        vec![
            PerspectiveTable {
                table: "Sales".into(),
                columns: vec!["Quantity".into(), "Unit Price".into()],
                measures: vec!["Sales Amount".into()],
                ..PerspectiveTable::default()
            },
            PerspectiveTable {
                table: "Stores".into(),
                include_all: true,
                ..PerspectiveTable::default()
            },
        ]
    }

    #[test]
    fn tables_read_both_shapes() {
        assert_eq!(tmdl_perspective().tables(), expected());
        assert_eq!(tmsl_perspective().tables(), expected());
        assert_eq!(tmdl_perspective().shape(), Some(MemberShape::Tmdl));
        assert_eq!(tmsl_perspective().shape(), Some(MemberShape::Tmsl));
        assert_eq!(Perspective::default().shape(), None);
    }

    #[test]
    fn shapes_convert_both_ways_without_loss() {
        let mut p = tmdl_perspective();
        p.convert_shape(MemberShape::Tmsl);
        assert_eq!(p, tmsl_perspective());
        p.convert_shape(MemberShape::Tmdl);
        assert_eq!(p, tmdl_perspective());
        // Already in shape: untouched.
        let mut same = tmdl_perspective();
        same.convert_shape(MemberShape::Tmdl);
        assert_eq!(same, tmdl_perspective());
    }

    #[test]
    fn set_tables_keeps_kept_entries_and_the_shape() {
        for (mut p, shape) in [
            (tmdl_perspective(), MemberShape::Tmdl),
            (tmsl_perspective(), MemberShape::Tmsl),
        ] {
            // The same membership is a no-op, annotations included.
            let before = p.clone();
            p.set_tables(&expected(), MemberShape::Tmdl);
            assert_eq!(p, before);
            let mut wanted = expected();
            wanted[0].columns = vec!["unit price".into(), "Discount".into()];
            wanted[0].hierarchies = vec!["Calendar".into()];
            wanted[1].include_all = false;
            wanted[1].measures = vec!["Store Count".into()];
            wanted.push(PerspectiveTable {
                table: "Date".into(),
                include_all: true,
                ..PerspectiveTable::default()
            });
            p.set_tables(&wanted, MemberShape::Tmdl);
            assert_eq!(p.shape(), Some(shape));
            let got = p.tables();
            // A kept member keeps its spelling.
            assert_eq!(got[0].columns, ["Unit Price", "Discount"]);
            assert_eq!(got[0].hierarchies, ["Calendar"]);
            assert!(!got[1].include_all);
            assert_eq!(got[1].measures, ["Store Count"]);
            assert!(got[2].include_all);
            // The annotation of the kept table stays.
            let mut back = p.clone();
            back.convert_shape(MemberShape::Tmsl);
            let Some(PropValue::Json(tables)) = back.extra.get(TMSL_TABLES) else {
                panic!("tables")
            };
            assert_eq!(tables[0]["annotations"][0]["name"], "Note");
            p.set_tables(&[], shape);
            assert!(p.extra.is_empty(), "{:?}", p.extra);
        }
    }

    #[test]
    fn new_tmdl_members_go_before_annotations_in_kind_order() {
        let mut p = tmdl_perspective();
        let mut wanted = expected();
        wanted[0].hierarchies = vec!["H".into()];
        p.set_tables(&wanted, MemberShape::Tmdl);
        let Some(PropValue::List(items)) = p.extra.get(TMDL_TABLE) else {
            panic!("list")
        };
        let PropValue::Object(sales) = &items[0] else {
            panic!("object")
        };
        let keys: Vec<&str> = sales.properties.keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            [
                "perspectiveColumn",
                "perspectiveMeasure",
                "perspectiveHierarchy",
                "annotation"
            ]
        );
    }

    #[test]
    fn renames_and_removals_follow_in_both_shapes() {
        for mut p in [tmdl_perspective(), tmsl_perspective()] {
            assert!(p.rename_member(PerspectiveMember::Column, "sales", "quantity", "Qty"));
            assert!(!p.rename_member(PerspectiveMember::Measure, "Sales", "Quantity", "Qty"));
            assert!(p.rename_table("SALES", "Orders"));
            assert!(!p.rename_table("Nope", "X"));
            let t = p.tables();
            assert_eq!(t[0].table, "Orders");
            assert_eq!(t[0].columns, ["Qty", "Unit Price"]);
            assert!(p.remove_member(PerspectiveMember::Measure, "Orders", "Sales Amount"));
            assert!(!p.remove_member(PerspectiveMember::Measure, "Orders", "Sales Amount"));
            assert!(p.remove_member(PerspectiveMember::Column, "Orders", "Qty"));
            assert!(p.remove_member(PerspectiveMember::Column, "Orders", "Unit Price"));
            let t = p.tables();
            assert!(t[0].columns.is_empty() && t[0].measures.is_empty());
            assert!(p.remove_table("Stores"));
            assert!(p.remove_table("Orders"));
            assert!(p.tables().is_empty());
            assert!(p.extra.is_empty(), "{:?}", p.extra);
        }
    }

    #[test]
    fn resolve_expands_include_all_and_drops_missing_objects() {
        use crate::semantic::{Column, Measure, Table};
        let model = Model {
            tables: vec![
                Table {
                    name: "Stores".into(),
                    columns: vec![Column {
                        name: "Region".into(),
                        ..Column::default()
                    }],
                    measures: vec![Measure {
                        name: "Store Count".into(),
                        ..Measure::default()
                    }],
                    ..Table::default()
                },
                Table {
                    name: "Sales".into(),
                    columns: vec![
                        Column {
                            name: "Unit Price".into(),
                            ..Column::default()
                        },
                        Column {
                            name: "Other".into(),
                            ..Column::default()
                        },
                    ],
                    ..Table::default()
                },
            ],
            perspectives: vec![tmdl_perspective()],
            ..Model::default()
        };
        let p = model.perspective("sales view").cloned().unwrap_or_default();
        let resolved = p.resolve(&model);
        assert_eq!(resolved.len(), 2);
        assert_eq!(resolved[0].table, "Stores");
        assert_eq!(resolved[0].columns, ["Region"]);
        assert_eq!(resolved[0].measures, ["Store Count"]);
        assert_eq!(resolved[1].columns, ["Unit Price"]);
        assert!(resolved[1].measures.is_empty());
    }
}
