//! The model root and model-level collections.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use super::expression::NamedExpression;
use super::relationship::{ColumnRef, Relationship};
use super::table::{Column, Measure, Table};
use crate::ids::ObjectId;
use crate::names::names_eq;
use crate::props::{Annotation, Origin, PropValue, PropertyBag, RawObject};
use crate::serde_util::is_false;

/// The database that wraps a model (TMDL `database.tmdl`, the root object of
/// a TMSL `model.bim`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Database {
    pub id: ObjectId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// E.g. `1601`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compatibility_level: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compatibility_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<Annotation>,
    #[serde(skip_serializing_if = "IndexMap::is_empty")]
    pub extra: PropertyBag,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
}

/// A Power Query folder (TOM `QueryGroup`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct QueryGroup {
    pub id: ObjectId,
    /// Folder path, e.g. `Parameters` or `Sources\Sales`.
    pub folder: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<Annotation>,
    #[serde(skip_serializing_if = "IndexMap::is_empty")]
    pub extra: PropertyBag,
}

/// A security role. Members and object-level security stay in `extra`,
/// read and edited through typed accessors ([`Role::members`],
/// [`TablePermission::column_permissions`], …).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Role {
    pub id: ObjectId,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// `read`, `readRefresh`, `administrator`, …
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_permission: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub table_permissions: Vec<TablePermission>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<Annotation>,
    #[serde(skip_serializing_if = "IndexMap::is_empty")]
    pub extra: PropertyBag,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
}

/// The shape role members take in a role's `extra` bag: TMDL `member 'x'`
/// children (key `member`, one [`RawObject`](crate::RawObject) each) or
/// the TMSL `members` array of `{"memberName": …}` objects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberShape {
    Tmdl,
    Tmsl,
}

impl Role {
    /// Member names listed in the model (TMDL `member` children or TMSL
    /// `members`), in order. Members are usually assigned in the Power BI
    /// service, so this is often empty.
    pub fn members(&self) -> Vec<String> {
        self.member_entries()
            .into_iter()
            .map(|(name, _)| name)
            .collect()
    }

    /// Every member with its other properties (member type, identity
    /// provider, …) as JSON, in order, whatever shape it is stored in.
    fn member_entries(&self) -> Vec<(String, serde_json::Map<String, serde_json::Value>)> {
        let mut out = Vec::new();
        for (key, value) in &self.extra {
            if key == TMDL_MEMBER || key == TMSL_MEMBERS {
                collect_members(value, &mut out);
            }
        }
        out
    }

    /// Rewrites the members in `shape`, keeping their names, order and
    /// properties: a model read from TMSL written as TMDL (or the reverse)
    /// lists them as the target format does.
    pub fn convert_members(&mut self, shape: MemberShape) {
        let (key, other) = match shape {
            MemberShape::Tmdl => (TMDL_MEMBER, TMSL_MEMBERS),
            MemberShape::Tmsl => (TMSL_MEMBERS, TMDL_MEMBER),
        };
        let in_shape = match (shape, self.extra.get(key)) {
            (_, None) => false,
            (MemberShape::Tmdl, Some(v)) => !matches!(v, PropValue::Json(_)),
            (MemberShape::Tmsl, Some(v)) => matches!(v, PropValue::Json(_)),
        };
        if !self.extra.contains_key(other) && (in_shape || !self.extra.contains_key(key)) {
            return;
        }
        let entries = self.member_entries();
        let index = [key, other]
            .iter()
            .filter_map(|k| self.extra.get_index_of(*k))
            .min();
        self.extra.shift_remove(key);
        self.extra.shift_remove(other);
        let value = match shape {
            MemberShape::Tmdl => {
                let mut items: Vec<PropValue> = entries
                    .into_iter()
                    .map(|(name, props)| {
                        PropValue::Object(Box::new(RawObject {
                            name: Some(name),
                            properties: props
                                .into_iter()
                                .map(|(k, v)| {
                                    let v = match v {
                                        serde_json::Value::String(s) => PropValue::Text(s),
                                        serde_json::Value::Bool(b) => PropValue::Bool(b),
                                        other => PropValue::Json(other),
                                    };
                                    (k, v)
                                })
                                .collect(),
                            ..RawObject::default()
                        }))
                    })
                    .collect();
                match items.len() {
                    0 => None,
                    1 => items.pop(),
                    _ => Some(PropValue::List(items)),
                }
            }
            MemberShape::Tmsl => {
                let items: Vec<serde_json::Value> = entries
                    .into_iter()
                    .map(|(name, props)| {
                        let mut map = serde_json::Map::new();
                        map.insert("memberName".to_owned(), serde_json::Value::String(name));
                        map.extend(props);
                        serde_json::Value::Object(map)
                    })
                    .collect();
                (!items.is_empty()).then(|| PropValue::Json(serde_json::Value::Array(items)))
            }
        };
        if let Some(value) = value {
            let index = index.unwrap_or(self.extra.len()).min(self.extra.len());
            self.extra.shift_insert(index, key.to_owned(), value);
        }
    }

    /// The [`MemberShape`] this role's members already use, if it lists any.
    pub fn member_shape(&self) -> Option<MemberShape> {
        if self.extra.contains_key(TMSL_MEMBERS) {
            Some(MemberShape::Tmsl)
        } else if self.extra.contains_key(TMDL_MEMBER) {
            Some(MemberShape::Tmdl)
        } else {
            None
        }
    }

    /// Replaces the member list with `names` (trimmed; blanks and
    /// case-insensitive duplicates dropped). A member kept by name keeps
    /// its entry as it was (member type, identity provider, unknown
    /// properties); a new one is added in the shape the role already uses,
    /// else in `shape`. An empty list removes the members.
    pub fn set_members(&mut self, names: &[String], shape: MemberShape) {
        let mut wanted: Vec<&str> = Vec::new();
        for name in names.iter().map(|n| n.trim()).filter(|n| !n.is_empty()) {
            if !wanted.iter().any(|w| names_eq(w, name)) {
                wanted.push(name);
            }
        }
        let shape = self.member_shape().unwrap_or(shape);
        self.convert_members(shape);
        let (key, other) = match shape {
            MemberShape::Tmdl => (TMDL_MEMBER, TMSL_MEMBERS),
            MemberShape::Tmsl => (TMSL_MEMBERS, TMDL_MEMBER),
        };
        let other_index = self.extra.get_index_of(other);
        let (index, existing) = match self.extra.shift_remove_full(key) {
            Some((index, _, value)) => (Some(index), Some(value)),
            None => (other_index, None),
        };
        self.extra.shift_remove(other);
        let value = match shape {
            MemberShape::Tmdl => {
                let old: Vec<PropValue> = match existing {
                    Some(PropValue::List(items)) => items,
                    Some(single) => vec![single],
                    None => Vec::new(),
                };
                let mut items: Vec<PropValue> = wanted
                    .iter()
                    .map(|name| {
                        old.iter()
                            .find(|v| tmdl_member_name(v).is_some_and(|n| names_eq(&n, name)))
                            .cloned()
                            .unwrap_or_else(|| {
                                PropValue::Object(Box::new(RawObject {
                                    name: Some((*name).to_owned()),
                                    ..RawObject::default()
                                }))
                            })
                    })
                    .collect();
                match items.len() {
                    0 => None,
                    1 => items.pop(),
                    _ => Some(PropValue::List(items)),
                }
            }
            MemberShape::Tmsl => {
                let old = match existing {
                    Some(PropValue::Json(serde_json::Value::Array(items))) => items,
                    _ => Vec::new(),
                };
                let items: Vec<serde_json::Value> = wanted
                    .iter()
                    .map(|name| {
                        old.iter()
                            .find(|m| {
                                m.get("memberName")
                                    .and_then(serde_json::Value::as_str)
                                    .is_some_and(|n| names_eq(n, name))
                            })
                            .cloned()
                            .unwrap_or_else(|| serde_json::json!({ "memberName": name }))
                    })
                    .collect();
                (!items.is_empty()).then(|| PropValue::Json(serde_json::Value::Array(items)))
            }
        };
        if let Some(value) = value {
            let index = index.unwrap_or(self.extra.len()).min(self.extra.len());
            self.extra.shift_insert(index, key.to_owned(), value);
        }
    }
}

/// Bag key of a TMDL role member (`member 'name'`).
const TMDL_MEMBER: &str = "member";
/// Bag key of the TMSL role members array.
const TMSL_MEMBERS: &str = "members";

/// Adds the members in `value` (TMDL objects, TMSL `{"memberName": …}`
/// objects, or TMDL objects written as JSON `{"name": …}`) to `out`.
fn collect_members(
    value: &PropValue,
    out: &mut Vec<(String, serde_json::Map<String, serde_json::Value>)>,
) {
    match value {
        PropValue::List(items) => {
            for item in items {
                collect_members(item, out);
            }
        }
        PropValue::Object(o) => {
            if let Some(name) = &o.name {
                let props = o
                    .properties
                    .iter()
                    .map(|(k, v)| (k.clone(), v.to_json()))
                    .collect();
                out.push((name.clone(), props));
            }
        }
        PropValue::Text(t) => out.push((t.clone(), serde_json::Map::new())),
        PropValue::Json(serde_json::Value::Array(items)) => {
            for item in items {
                collect_members(&PropValue::Json(item.clone()), out);
            }
        }
        PropValue::Json(serde_json::Value::Object(map)) => {
            let name = ["memberName", "name"]
                .iter()
                .find_map(|k| map.get(*k).and_then(serde_json::Value::as_str));
            if let Some(name) = name {
                let props = map
                    .iter()
                    .filter(|(k, _)| *k != "memberName" && *k != "name")
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                out.push((name.to_owned(), props));
            }
        }
        _ => {}
    }
}

fn tmdl_member_name(value: &PropValue) -> Option<String> {
    match value {
        PropValue::Object(o) => o.name.clone(),
        PropValue::Text(t) => Some(t.clone()),
        _ => None,
    }
}

/// Row filter and object-level security of a role on one table.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TablePermission {
    pub id: ObjectId,
    /// Table name.
    pub table: String,
    /// DAX row filter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter_expression: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<Annotation>,
    #[serde(skip_serializing_if = "IndexMap::is_empty")]
    pub extra: PropertyBag,
}

/// Object-level security of a table or column (`metadataPermission`):
/// `none` hides it from the role's users, `read` shows it, no value is the
/// default (shown).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MetadataPermission {
    Default,
    None,
    Read,
}

impl MetadataPermission {
    /// The TMDL/TMSL spelling (`default`, `none`, `read`).
    pub fn as_str(self) -> &'static str {
        match self {
            MetadataPermission::Default => "default",
            MetadataPermission::None => "none",
            MetadataPermission::Read => "read",
        }
    }

    /// Reads a spelling (case-insensitive); `None` for anything else.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim().trim_matches('"');
        [Self::Default, Self::None, Self::Read]
            .into_iter()
            .find(|p| p.as_str().eq_ignore_ascii_case(text))
    }
}

/// One column's object-level security in a table permission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnPermission {
    /// Column name as written.
    pub column: String,
    /// The `metadataPermission` text as written (`none`, `read`, …);
    /// `None` when the entry has none.
    pub metadata_permission: Option<String>,
}

impl ColumnPermission {
    /// The column is hidden from the role (`metadataPermission: none`).
    pub fn hides(&self) -> bool {
        self.metadata_permission
            .as_deref()
            .and_then(MetadataPermission::parse)
            == Some(MetadataPermission::None)
    }
}

/// Bag key of the table-level object-level security (TMDL and TMSL).
const METADATA_PERMISSION: &str = "metadataPermission";
/// Bag key of a TMDL column permission (`columnPermission Col`).
const TMDL_COLUMN_PERMISSION: &str = "columnPermission";
/// Bag key of the TMSL column permissions array.
const TMSL_COLUMN_PERMISSIONS: &str = "columnPermissions";

/// Object-level security (OLS) of a table permission, kept in `extra` so
/// unchanged files round-trip byte-identical: TMDL `metadataPermission:
/// none` and `columnPermission Col` children with their own
/// `metadataPermission`, TMSL `metadataPermission` and a `columnPermissions`
/// array of `{"name", "metadataPermission"}` objects. Edits keep the shape
/// the permission already uses (else the one given) and every other
/// property of the entries.
impl TablePermission {
    /// The table-level `metadataPermission` text as written, if any.
    pub fn metadata_permission(&self) -> Option<String> {
        self.extra
            .get(METADATA_PERMISSION)
            .and_then(PropValue::as_str)
            .map(|s| s.trim().to_owned())
    }

    /// The table is hidden from the role (`metadataPermission: none`).
    pub fn hides_table(&self) -> bool {
        self.metadata_permission()
            .as_deref()
            .and_then(MetadataPermission::parse)
            == Some(MetadataPermission::None)
    }

    /// The column permissions, in order, whatever shape they are stored in.
    pub fn column_permissions(&self) -> Vec<ColumnPermission> {
        let mut out = Vec::new();
        for (key, value) in &self.extra {
            if key == TMDL_COLUMN_PERMISSION || key == TMSL_COLUMN_PERMISSIONS {
                collect_column_permissions(value, &mut out);
            }
        }
        out
    }

    /// Columns hidden from the role (`metadataPermission: none`), as written.
    pub fn hidden_columns(&self) -> Vec<String> {
        self.column_permissions()
            .into_iter()
            .filter(ColumnPermission::hides)
            .map(|p| p.column)
            .collect()
    }

    /// The table permission carries object-level security (a table or
    /// column `metadataPermission`).
    pub fn has_object_security(&self) -> bool {
        self.extra.contains_key(METADATA_PERMISSION)
            || self.extra.contains_key(TMDL_COLUMN_PERMISSION)
            || self.extra.contains_key(TMSL_COLUMN_PERMISSIONS)
    }

    /// The [`MemberShape`] (TMDL or TMSL) the object-level security already
    /// uses, if any.
    pub fn object_security_shape(&self) -> Option<MemberShape> {
        if self.extra.contains_key(TMSL_COLUMN_PERMISSIONS)
            || matches!(
                self.extra.get(METADATA_PERMISSION),
                Some(PropValue::Json(_))
            )
        {
            Some(MemberShape::Tmsl)
        } else if self.has_object_security() {
            Some(MemberShape::Tmdl)
        } else {
            None
        }
    }

    /// Sets the table-level `metadataPermission`; `Default` removes it.
    pub fn set_metadata_permission(&mut self, permission: MetadataPermission, shape: MemberShape) {
        if permission == MetadataPermission::Default {
            self.extra.shift_remove(METADATA_PERMISSION);
            return;
        }
        let shape = self.object_security_shape().unwrap_or(shape);
        let text = permission.as_str().to_owned();
        let value = match shape {
            MemberShape::Tmdl => PropValue::Text(text),
            MemberShape::Tmsl => PropValue::Json(serde_json::Value::String(text)),
        };
        match self.extra.get_mut(METADATA_PERMISSION) {
            Some(slot) => *slot = value,
            None => {
                self.extra
                    .shift_insert(0, METADATA_PERMISSION.to_owned(), value);
            }
        }
    }

    /// Sets the `metadataPermission` of `column` (matched
    /// case-insensitively); `Default` removes it, and the entry when
    /// nothing else is left in it. A new entry is added last.
    pub fn set_column_permission(
        &mut self,
        column: &str,
        permission: MetadataPermission,
        shape: MemberShape,
    ) {
        let shape = self.object_security_shape().unwrap_or(shape);
        self.convert_object_security(shape);
        let text = (permission != MetadataPermission::Default).then(|| permission.as_str());
        match shape {
            MemberShape::Tmdl => {
                let index = self.extra.get_index_of(TMDL_COLUMN_PERMISSION);
                let mut items: Vec<PropValue> =
                    match self.extra.shift_remove(TMDL_COLUMN_PERMISSION) {
                        Some(PropValue::List(items)) => items,
                        Some(single) => vec![single],
                        None => Vec::new(),
                    };
                let at = items.iter().position(|v| {
                    matches!(v, PropValue::Object(o) if o.name.as_deref().is_some_and(|n| names_eq(n, column)))
                });
                match (at, text) {
                    (Some(i), text) => {
                        if let Some(PropValue::Object(o)) = items.get_mut(i) {
                            match text {
                                Some(t) => {
                                    set_or_insert(
                                        &mut o.properties,
                                        METADATA_PERMISSION,
                                        PropValue::Text(t.to_owned()),
                                    );
                                }
                                None => {
                                    o.properties.shift_remove(METADATA_PERMISSION);
                                }
                            }
                            if o.properties.is_empty()
                                && o.description.is_none()
                                && o.expression.is_none()
                            {
                                items.remove(i);
                            }
                        }
                    }
                    (None, Some(t)) => items.push(PropValue::Object(Box::new(RawObject {
                        name: Some(column.to_owned()),
                        properties: std::iter::once((
                            METADATA_PERMISSION.to_owned(),
                            PropValue::Text(t.to_owned()),
                        ))
                        .collect(),
                        ..RawObject::default()
                    }))),
                    (None, None) => {}
                }
                let value = match items.len() {
                    0 => None,
                    1 => items.pop(),
                    _ => Some(PropValue::List(items)),
                };
                if let Some(value) = value {
                    let index = index.unwrap_or(self.extra.len()).min(self.extra.len());
                    self.extra
                        .shift_insert(index, TMDL_COLUMN_PERMISSION.to_owned(), value);
                }
            }
            MemberShape::Tmsl => {
                let index = self.extra.get_index_of(TMSL_COLUMN_PERMISSIONS);
                let mut items = match self.extra.shift_remove(TMSL_COLUMN_PERMISSIONS) {
                    Some(PropValue::Json(serde_json::Value::Array(items))) => items,
                    _ => Vec::new(),
                };
                let at = items.iter().position(|v| {
                    v.get("name")
                        .and_then(serde_json::Value::as_str)
                        .is_some_and(|n| names_eq(n, column))
                });
                match (at, text) {
                    (Some(i), text) => {
                        if let Some(serde_json::Value::Object(map)) = items.get_mut(i) {
                            match text {
                                Some(t) => {
                                    map.insert(
                                        METADATA_PERMISSION.to_owned(),
                                        serde_json::Value::String(t.to_owned()),
                                    );
                                }
                                None => {
                                    map.remove(METADATA_PERMISSION);
                                }
                            }
                            if map.keys().all(|k| k == "name") {
                                items.remove(i);
                            }
                        }
                    }
                    (None, Some(t)) => items.push(serde_json::json!({
                        "name": column,
                        (METADATA_PERMISSION): t,
                    })),
                    (None, None) => {}
                }
                if !items.is_empty() {
                    let index = index.unwrap_or(self.extra.len()).min(self.extra.len());
                    self.extra.shift_insert(
                        index,
                        TMSL_COLUMN_PERMISSIONS.to_owned(),
                        PropValue::Json(serde_json::Value::Array(items)),
                    );
                }
            }
        }
    }

    /// Renames the column permissions of `old` (matched
    /// case-insensitively) to `new`, in whatever shape they are stored;
    /// `true` if one changed.
    pub fn rename_column_permission(&mut self, old: &str, new: &str) -> bool {
        let mut changed = false;
        for (key, value) in &mut self.extra {
            if key == TMDL_COLUMN_PERMISSION || key == TMSL_COLUMN_PERMISSIONS {
                changed |= rename_column_entries(value, old, new);
            }
        }
        changed
    }

    /// Removes the column permissions of `column` (matched
    /// case-insensitively) with all their properties; `true` if one was
    /// removed.
    pub fn remove_column_permission(&mut self, column: &str) -> bool {
        let mut changed = false;
        for key in [TMDL_COLUMN_PERMISSION, TMSL_COLUMN_PERMISSIONS] {
            let Some(value) = self.extra.get_mut(key) else {
                continue;
            };
            let removed = match value {
                PropValue::List(items) => {
                    let before = items.len();
                    items.retain(|v| !is_column_entry(v, column));
                    let removed = items.len() != before;
                    if items.len() == 1
                        && let Some(single) = items.pop()
                    {
                        *value = single;
                    }
                    removed
                }
                PropValue::Json(serde_json::Value::Array(items)) => {
                    let before = items.len();
                    items.retain(|v| !is_column_entry(&PropValue::Json(v.clone()), column));
                    items.len() != before
                }
                single => is_column_entry(single, column),
            };
            if !removed {
                continue;
            }
            changed = true;
            let empty = match self.extra.get(key) {
                Some(PropValue::List(items)) => items.is_empty(),
                Some(PropValue::Json(serde_json::Value::Array(items))) => items.is_empty(),
                Some(single) => is_column_entry(single, column),
                None => false,
            };
            if empty {
                self.extra.shift_remove(key);
            }
        }
        changed
    }

    /// Rewrites the object-level security in `shape`, keeping the entries,
    /// their order and other properties: a model read from TMSL written as
    /// TMDL (or the reverse) lists it as the target format does.
    pub fn convert_object_security(&mut self, shape: MemberShape) {
        if let Some(value) = self.extra.get_mut(METADATA_PERMISSION) {
            let text = value.as_str().map(str::to_owned);
            if let Some(text) = text {
                *value = match shape {
                    MemberShape::Tmdl => PropValue::Text(text),
                    MemberShape::Tmsl => PropValue::Json(serde_json::Value::String(text)),
                };
            }
        }
        let (key, other) = match shape {
            MemberShape::Tmdl => (TMDL_COLUMN_PERMISSION, TMSL_COLUMN_PERMISSIONS),
            MemberShape::Tmsl => (TMSL_COLUMN_PERMISSIONS, TMDL_COLUMN_PERMISSION),
        };
        let in_shape = match (shape, self.extra.get(key)) {
            (_, None) => false,
            (MemberShape::Tmdl, Some(v)) => !matches!(v, PropValue::Json(_)),
            (MemberShape::Tmsl, Some(v)) => matches!(v, PropValue::Json(_)),
        };
        if !self.extra.contains_key(other) && (in_shape || !self.extra.contains_key(key)) {
            return;
        }
        let mut entries = Vec::new();
        for (k, value) in &self.extra {
            if k == key || k == other {
                collect_column_entries(value, &mut entries);
            }
        }
        let index = [key, other]
            .iter()
            .filter_map(|k| self.extra.get_index_of(*k))
            .min();
        self.extra.shift_remove(key);
        self.extra.shift_remove(other);
        let value = match shape {
            MemberShape::Tmdl => {
                let mut items: Vec<PropValue> = entries
                    .into_iter()
                    .map(|(name, props)| {
                        PropValue::Object(Box::new(RawObject {
                            name: Some(name),
                            properties: props
                                .into_iter()
                                .map(|(k, v)| (k, json_to_prop(v)))
                                .collect(),
                            ..RawObject::default()
                        }))
                    })
                    .collect();
                match items.len() {
                    0 => None,
                    1 => items.pop(),
                    _ => Some(PropValue::List(items)),
                }
            }
            MemberShape::Tmsl => {
                let items: Vec<serde_json::Value> = entries
                    .into_iter()
                    .map(|(name, props)| {
                        let mut map = serde_json::Map::new();
                        map.insert("name".to_owned(), serde_json::Value::String(name));
                        map.extend(props);
                        serde_json::Value::Object(map)
                    })
                    .collect();
                (!items.is_empty()).then(|| PropValue::Json(serde_json::Value::Array(items)))
            }
        };
        if let Some(value) = value {
            let index = index.unwrap_or(self.extra.len()).min(self.extra.len());
            self.extra.shift_insert(index, key.to_owned(), value);
        }
    }
}

fn set_or_insert(bag: &mut PropertyBag, key: &str, value: PropValue) {
    match bag.get_mut(key) {
        Some(slot) => *slot = value,
        None => {
            bag.insert(key.to_owned(), value);
        }
    }
}

fn json_to_prop(value: serde_json::Value) -> PropValue {
    match value {
        serde_json::Value::String(s) => PropValue::Text(s),
        serde_json::Value::Bool(b) => PropValue::Bool(b),
        other => PropValue::Json(other),
    }
}

/// `value` is the column permission (TMDL object or TMSL object) of `column`.
fn is_column_entry(value: &PropValue, column: &str) -> bool {
    match value {
        PropValue::Object(o) => o.name.as_deref().is_some_and(|n| names_eq(n, column)),
        PropValue::Json(v) => v
            .get("name")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|n| names_eq(n, column)),
        _ => false,
    }
}

/// Renames the column permissions of `old` in `value` to `new`; `true` if
/// one changed.
fn rename_column_entries(value: &mut PropValue, old: &str, new: &str) -> bool {
    match value {
        PropValue::List(items) => {
            let mut changed = false;
            for item in items {
                changed |= rename_column_entries(item, old, new);
            }
            changed
        }
        PropValue::Object(o) => match &mut o.name {
            Some(name) if names_eq(name, old) && name != new => {
                new.clone_into(name);
                true
            }
            _ => false,
        },
        PropValue::Json(serde_json::Value::Array(items)) => {
            let mut changed = false;
            for item in items {
                if let Some(serde_json::Value::String(name)) = item.get_mut("name")
                    && names_eq(name, old)
                    && name != new
                {
                    new.clone_into(name);
                    changed = true;
                }
            }
            changed
        }
        _ => false,
    }
}

/// Adds the column permissions in `value` (TMDL objects or the TMSL array)
/// to `out`.
fn collect_column_permissions(value: &PropValue, out: &mut Vec<ColumnPermission>) {
    let mut entries = Vec::new();
    collect_column_entries(value, &mut entries);
    out.extend(entries.into_iter().map(|(column, props)| {
        ColumnPermission {
            column,
            metadata_permission: props
                .get(METADATA_PERMISSION)
                .and_then(serde_json::Value::as_str)
                .map(|s| s.trim().to_owned()),
        }
    }));
}

/// Every column permission in `value` with its other properties as JSON.
fn collect_column_entries(
    value: &PropValue,
    out: &mut Vec<(String, serde_json::Map<String, serde_json::Value>)>,
) {
    match value {
        PropValue::List(items) => {
            for item in items {
                collect_column_entries(item, out);
            }
        }
        PropValue::Object(o) => {
            if let Some(name) = &o.name {
                let props = o
                    .properties
                    .iter()
                    .map(|(k, v)| (k.clone(), v.to_json()))
                    .collect();
                out.push((name.clone(), props));
            }
        }
        PropValue::Json(serde_json::Value::Array(items)) => {
            for item in items {
                collect_column_entries(&PropValue::Json(item.clone()), out);
            }
        }
        PropValue::Json(serde_json::Value::Object(map)) => {
            if let Some(name) = map.get("name").and_then(serde_json::Value::as_str) {
                let props = map
                    .iter()
                    .filter(|(k, _)| *k != "name")
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                out.push((name.to_owned(), props));
            }
        }
        _ => {}
    }
}

/// A culture (translations / linguistic schema). Translations stay opaque in
/// `extra`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Culture {
    pub id: ObjectId,
    /// Culture name, e.g. `en-US`.
    pub name: String,
    /// Linguistic metadata JSON text, verbatim.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub linguistic_metadata: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<Annotation>,
    #[serde(skip_serializing_if = "IndexMap::is_empty")]
    pub extra: PropertyBag,
}

/// A perspective. Its table/column/measure membership stays opaque in `extra`.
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

/// Whether a field name resolves to a column or a measure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FieldKind {
    Column,
    Measure,
}

/// The semantic model (TOM `Model`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Model {
    pub id: ObjectId,
    /// Usually `Model`.
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub culture: Option<String>,
    #[serde(
        rename = "defaultPowerBIDataSourceVersion",
        skip_serializing_if = "Option::is_none"
    )]
    pub default_power_bi_data_source_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_query_culture: Option<String>,
    #[serde(skip_serializing_if = "is_false")]
    pub discourage_implicit_measures: bool,
    /// The enclosing database (compatibility level, …), if the source has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub database: Option<Database>,
    /// Tables in source order (TMDL `ref table` order when present).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tables: Vec<Table>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub relationships: Vec<Relationship>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub expressions: Vec<NamedExpression>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub query_groups: Vec<QueryGroup>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub roles: Vec<Role>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cultures: Vec<Culture>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub perspectives: Vec<Perspective>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<Annotation>,
    /// Untyped properties (e.g. `dataAccessOptions`, `defaultMode`).
    #[serde(skip_serializing_if = "IndexMap::is_empty")]
    pub extra: PropertyBag,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
}

impl Model {
    /// Table by name (case-insensitive).
    pub fn table(&self, name: &str) -> Option<&Table> {
        self.tables.iter().find(|t| names_eq(&t.name, name))
    }

    /// Mutable table by name (case-insensitive).
    pub fn table_mut(&mut self, name: &str) -> Option<&mut Table> {
        self.tables.iter_mut().find(|t| names_eq(&t.name, name))
    }

    /// Index of a table by name (case-insensitive).
    pub fn table_index(&self, name: &str) -> Option<usize> {
        self.tables.iter().position(|t| names_eq(&t.name, name))
    }

    /// Table by stable ID.
    pub fn table_by_id(&self, id: ObjectId) -> Option<&Table> {
        self.tables.iter().find(|t| t.id == id)
    }

    /// Column `table[column]` (case-insensitive).
    pub fn column(&self, table: &str, column: &str) -> Option<&Column> {
        self.table(table)?.column(column)
    }

    /// Column referenced by a [`ColumnRef`] (case-insensitive).
    pub fn column_by_ref(&self, column: &ColumnRef) -> Option<&Column> {
        self.column(&column.table, &column.column)
    }

    /// Measure `table[name]` (case-insensitive).
    pub fn measure(&self, table: &str, name: &str) -> Option<&Measure> {
        self.table(table)?.measure(name)
    }

    /// Measure by name in any table (measure names are model-unique), with
    /// its home table. Used to resolve DAX `[Measure]` references.
    pub fn find_measure(&self, name: &str) -> Option<(&Table, &Measure)> {
        self.tables
            .iter()
            .find_map(|t| t.measure(name).map(|m| (t, m)))
    }

    /// Whether `name` in `table` is a column or a measure (columns win).
    pub fn find_field(&self, table: &str, name: &str) -> Option<FieldKind> {
        let t = self.table(table)?;
        if t.column(name).is_some() {
            Some(FieldKind::Column)
        } else if t.measure(name).is_some() {
            Some(FieldKind::Measure)
        } else {
            None
        }
    }

    /// Relationships with either end on `table` (case-insensitive).
    pub fn relationships_for<'a>(
        &'a self,
        table: &'a str,
    ) -> impl Iterator<Item = &'a Relationship> + 'a {
        self.relationships.iter().filter(move |r| r.involves(table))
    }

    /// Named expression by name (case-insensitive).
    pub fn expression(&self, name: &str) -> Option<&NamedExpression> {
        self.expressions.iter().find(|e| names_eq(&e.name, name))
    }

    /// Power Query parameters (named expressions with `IsParameterQuery=true`).
    pub fn parameters(&self) -> impl Iterator<Item = &NamedExpression> {
        self.expressions.iter().filter(|e| e.is_parameter())
    }

    /// Query group by folder (case-insensitive).
    pub fn query_group(&self, folder: &str) -> Option<&QueryGroup> {
        self.query_groups
            .iter()
            .find(|g| names_eq(&g.folder, folder))
    }

    /// Role by name (case-insensitive).
    pub fn role(&self, name: &str) -> Option<&Role> {
        self.roles.iter().find(|r| names_eq(&r.name, name))
    }

    /// `database.compatibilityLevel`, if known.
    pub fn compatibility_level(&self) -> Option<i64> {
        self.database.as_ref()?.compatibility_level
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::semantic::DataType;

    fn model() -> Model {
        let mut stores = Table::new("Stores");
        stores
            .columns
            .push(Column::data("StoreKey", DataType::String));
        stores.measures.push(Measure::new("Store Count", "1"));
        let mut sessions = Table::new("Web Sessions");
        sessions
            .columns
            .push(Column::data("StoreKey", DataType::String));
        Model {
            name: "Model".into(),
            tables: vec![stores, sessions, Table::new("Last Refreshed")],
            relationships: vec![Relationship::new(
                "r1",
                ColumnRef::new("Web Sessions", "StoreKey"),
                ColumnRef::new("Stores", "StoreKey"),
            )],
            expressions: vec![
                NamedExpression::m("StorageContainerUrl", "\"x\" meta [IsParameterQuery=true]"),
                NamedExpression::m("Helper", "1"),
            ],
            database: Some(Database {
                compatibility_level: Some(1601),
                ..Database::default()
            }),
            ..Model::default()
        }
    }

    #[test]
    fn lookups_are_case_insensitive() {
        let m = model();
        assert_eq!(m.table("web SESSIONS").unwrap().name, "Web Sessions");
        assert_eq!(m.table_index("LAST REFRESHED"), Some(2));
        assert!(m.column("stores", "storekey").is_some());
        assert!(
            m.column_by_ref(&ColumnRef::new("WEB SESSIONS", "STOREKEY"))
                .is_some()
        );
        assert_eq!(
            m.find_field("Stores", "STORE COUNT"),
            Some(FieldKind::Measure)
        );
        assert_eq!(m.find_field("stores", "StoreKey"), Some(FieldKind::Column));
        assert_eq!(m.find_field("Stores", "Nope"), None);
        assert_eq!(m.find_field("Nope", "StoreKey"), None);
        assert_eq!(m.find_measure("store count").unwrap().0.name, "Stores");
        assert_eq!(
            m.expression("storagecontainerurl").unwrap().name,
            "StorageContainerUrl"
        );
        assert_eq!(m.compatibility_level(), Some(1601));
    }

    #[test]
    fn relationships_and_parameters_are_filtered() {
        let mut m = model();
        assert_eq!(m.relationships_for("STORES").count(), 1);
        assert_eq!(m.relationships_for("Last Refreshed").count(), 0);
        let names: Vec<_> = m.parameters().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["StorageContainerUrl"]);
        m.table_mut("last refreshed").unwrap().is_hidden = true;
        assert!(m.tables[2].is_hidden);
    }

    #[test]
    fn object_security_is_edited_in_either_shape_and_converted() {
        // TMDL shape, as the reader stores it: `metadataPermission` text and
        // `columnPermission` objects with an unknown property kept.
        let mut tmdl = TablePermission {
            table: "Customers".into(),
            ..TablePermission::default()
        };
        tmdl.set_column_permission("Email", MetadataPermission::None, MemberShape::Tmdl);
        tmdl.set_column_permission("City", MetadataPermission::Read, MemberShape::Tmsl);
        if let Some(PropValue::List(items)) = tmdl.extra.get_mut("columnPermission")
            && let Some(PropValue::Object(o)) = items.first_mut()
        {
            o.properties
                .insert("futureProperty".into(), PropValue::Text("x".into()));
        }
        assert!(matches!(
            tmdl.extra.get("columnPermission"),
            Some(PropValue::List(items)) if items.len() == 2
        ));
        assert_eq!(tmdl.hidden_columns(), ["Email"]);
        assert!(!tmdl.hides_table());
        tmdl.set_metadata_permission(MetadataPermission::None, MemberShape::Tmsl);
        assert_eq!(
            tmdl.extra.get("metadataPermission"),
            Some(&PropValue::Text("none".into()))
        );
        assert!(tmdl.hides_table());

        // Converted to TMSL: one `columnPermissions` array, order and the
        // unknown property kept; and back.
        let mut tmsl = tmdl.clone();
        tmsl.convert_object_security(MemberShape::Tmsl);
        assert_eq!(
            tmsl.extra.get("columnPermissions"),
            Some(&PropValue::Json(serde_json::json!([
                {"name": "Email", "metadataPermission": "none", "futureProperty": "x"},
                {"name": "City", "metadataPermission": "read"}
            ])))
        );
        assert_eq!(
            tmsl.extra.get("metadataPermission"),
            Some(&PropValue::Json(serde_json::json!("none")))
        );
        assert_eq!(tmsl.column_permissions(), tmdl.column_permissions());
        let mut back = tmsl.clone();
        back.convert_object_security(MemberShape::Tmdl);
        assert_eq!(back, tmdl);

        // Edits keep the TMSL shape; default removes entries and keys.
        tmsl.set_column_permission("email", MetadataPermission::Default, MemberShape::Tmdl);
        assert_eq!(
            tmsl.extra.get("columnPermissions"),
            Some(&PropValue::Json(serde_json::json!([
                {"name": "Email", "futureProperty": "x"},
                {"name": "City", "metadataPermission": "read"}
            ])))
        );
        tmsl.set_column_permission("City", MetadataPermission::Default, MemberShape::Tmdl);
        tmsl.set_metadata_permission(MetadataPermission::Default, MemberShape::Tmdl);
        assert_eq!(tmsl.hidden_columns(), Vec::<String>::new());
        assert!(!tmsl.hides_table());
        assert_eq!(tmsl.extra.len(), 1, "{:?}", tmsl.extra);
        tmdl.set_column_permission("City", MetadataPermission::Default, MemberShape::Tmdl);
        tmdl.set_metadata_permission(MetadataPermission::Default, MemberShape::Tmdl);
        tmdl.set_column_permission("Email", MetadataPermission::Default, MemberShape::Tmdl);
        assert!(matches!(
            tmdl.extra.get("columnPermission"),
            Some(PropValue::Object(o)) if o.properties.len() == 1
        ));
        assert_eq!(
            MetadataPermission::parse(" NONE "),
            Some(MetadataPermission::None)
        );
        assert_eq!(MetadataPermission::parse("hidden"), None);
    }

    #[test]
    fn column_permissions_are_renamed_and_removed_in_either_shape() {
        let mut tmdl = TablePermission {
            table: "Customers".into(),
            ..TablePermission::default()
        };
        tmdl.set_column_permission("Email", MetadataPermission::None, MemberShape::Tmdl);
        tmdl.set_column_permission("City", MetadataPermission::Read, MemberShape::Tmdl);
        let mut tmsl = tmdl.clone();
        tmsl.convert_object_security(MemberShape::Tmsl);
        for p in [&mut tmdl, &mut tmsl] {
            assert!(p.rename_column_permission("EMAIL", "Email Address"));
            assert!(!p.rename_column_permission("Phone", "Mobile"));
            assert_eq!(p.hidden_columns(), ["Email Address"]);
            assert!(p.remove_column_permission("city"));
            assert!(!p.remove_column_permission("City"));
            assert_eq!(
                p.column_permissions(),
                [ColumnPermission {
                    column: "Email Address".into(),
                    metadata_permission: Some("none".into()),
                }]
            );
            assert!(p.remove_column_permission("Email Address"));
            assert!(p.extra.is_empty(), "{:?}", p.extra);
        }
    }
}
