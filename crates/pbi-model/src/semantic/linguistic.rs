//! Synonyms of a culture's Q&A linguistic schema (M11.8): the
//! `linguisticMetadata` JSON Power BI Desktop keeps per culture.
//!
//! The schema's `Entities` object maps a key (Desktop derives it from the
//! names: `table_name.column_name`, lowercase with `_` for spaces) to an
//! entity whose `Definition.Binding` names a table (`ConceptualEntity`) and
//! optionally a column or measure (`ConceptualProperty`), and whose `Terms`
//! list holds one-member objects `{"<term>": {"State": …, "Weight": …}}`.
//! Term states are `Generated` (from the names, by Desktop), `Authored`
//! (by the user), `Suggested` (offered, not used) and `Deleted` (a
//! generated term the user removed).
//!
//! The metadata stays text ([`Culture::linguistic_metadata`]); reads parse
//! it with bounded JSON parsing, and edits change only the entities they
//! touch and write the text back with [`crate::json_text`], so every other
//! entity, key order, unknown key, number spelling and the indentation are
//! kept byte for byte. XML metadata (the TOM default) is read as having no
//! synonyms and cannot be edited.
//!
//! Renames keep the entities' keys (only their bindings follow the object);
//! deleting an object removes its entities and the linguistic
//! relationships that refer to them.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::model::{Culture, MemberShape};
use crate::json_text::{JsonText, pretty_text};
use crate::names::names_eq;
use crate::props::{PropValue, RawObject};

/// Bag key of the TMDL `linguisticMetadata` child properties.
const COMPANION: &str = "linguisticMetadata";
/// Most synonyms per object.
pub const MAX_SYNONYMS: usize = 256;
/// Longest synonym (characters).
pub const MAX_SYNONYM_LEN: usize = 512;

const ENTITIES: &str = "Entities";
const RELATIONSHIPS: &str = "Relationships";
const DEFINITION: &str = "Definition";
const BINDING: &str = "Binding";
const ENTITY: &str = "ConceptualEntity";
const PROPERTY: &str = "ConceptualProperty";
const STATE: &str = "State";
const TERMS: &str = "Terms";
const WEIGHT: &str = "Weight";
const AUTHORED: &str = "Authored";
const GENERATED: &str = "Generated";
const SUGGESTED: &str = "Suggested";
const DELETED: &str = "Deleted";

/// The object an entity of the schema binds to: a table, or a column or
/// measure (`field`) of it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SynonymTarget {
    pub table: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
}

impl SynonymTarget {
    /// Table `table`.
    #[must_use]
    pub fn table(table: &str) -> Self {
        Self {
            table: table.to_owned(),
            field: None,
        }
    }

    /// Column or measure `field` of `table`.
    #[must_use]
    pub fn field(table: &str, field: &str) -> Self {
        Self {
            table: table.to_owned(),
            field: Some(field.to_owned()),
        }
    }

    /// `'Orders'[Amount]`-style label for messages.
    #[must_use]
    pub fn label(&self) -> String {
        match &self.field {
            Some(f) => format!("'{}'[{f}]", self.table),
            None => format!("table '{}'", self.table),
        }
    }

    fn matches(&self, other: &SynonymTarget) -> bool {
        names_eq(&self.table, &other.table)
            && match (&self.field, &other.field) {
                (None, None) => true,
                (Some(a), Some(b)) => names_eq(a, b),
                _ => false,
            }
    }
}

/// A term of an entity.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SynonymTerm {
    pub term: String,
    /// `Generated`, `Authored`, `Suggested`, `Deleted` or absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weight: Option<f64>,
}

impl SynonymTerm {
    /// Whether Q&A uses the term (it is neither only suggested nor
    /// deleted).
    #[must_use]
    pub fn is_synonym(&self) -> bool {
        !matches!(self.state.as_deref(), Some(SUGGESTED | DELETED))
    }
}

/// An entity of the linguistic schema.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SynonymEntity {
    pub key: String,
    /// The table, column or measure it binds to; `None` for any other
    /// binding (a hierarchy level, a filtered entity, …).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<SynonymTarget>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    pub terms: Vec<SynonymTerm>,
}

impl SynonymEntity {
    /// The terms Q&A uses, in order.
    #[must_use]
    pub fn synonyms(&self) -> Vec<String> {
        self.terms
            .iter()
            .filter(|t| t.is_synonym())
            .map(|t| t.term.clone())
            .collect()
    }
}

/// The parts of a culture's linguistic schema DashCraft reads.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LinguisticSchema {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    pub entities: Vec<SynonymEntity>,
}

/// Why synonyms could not be set.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SynonymError {
    #[error(
        "the culture's linguistic metadata is not a JSON object (XML or invalid) and cannot be edited"
    )]
    NotEditable,
    #[error("too many synonyms: at most {MAX_SYNONYMS} per object")]
    TooMany,
    #[error("synonym '{0}' is longer than {MAX_SYNONYM_LEN} characters")]
    TooLong(String),
}

impl Culture {
    /// The linguistic schema, when the metadata is a JSON object (`None`
    /// without metadata, for XML or unreadable text).
    #[must_use]
    pub fn linguistic_schema(&self) -> Option<LinguisticSchema> {
        let text = self.linguistic_metadata.as_deref()?;
        let parsed = JsonText::parse(text)?;
        let root = parsed.value().as_object()?;
        Some(LinguisticSchema {
            version: root
                .get("Version")
                .and_then(Value::as_str)
                .map(str::to_owned),
            language: root
                .get("Language")
                .and_then(Value::as_str)
                .map(str::to_owned),
            entities: root
                .get(ENTITIES)
                .and_then(Value::as_object)
                .map(|e| e.iter().map(|(k, v)| entity(k, v)).collect())
                .unwrap_or_default(),
        })
    }

    /// Whether synonyms can be edited: no metadata yet, or a JSON object.
    #[must_use]
    pub fn synonyms_editable(&self) -> bool {
        match self.linguistic_metadata.as_deref() {
            None => true,
            Some(text) => {
                JsonText::parse(text).is_some_and(|p| matches!(p.value(), Value::Object(_)))
            }
        }
    }

    /// The entities of the schema (empty without a JSON schema).
    #[must_use]
    pub fn synonym_entities(&self) -> Vec<SynonymEntity> {
        self.linguistic_schema()
            .map(|s| s.entities)
            .unwrap_or_default()
    }

    /// The synonyms Q&A uses for `target`, in order, from every entity
    /// bound to it.
    #[must_use]
    pub fn synonyms(&self, target: &SynonymTarget) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for e in self.synonym_entities() {
            if e.target.as_ref().is_some_and(|t| t.matches(target)) {
                for s in e.synonyms() {
                    if seen.insert(s.to_lowercase()) {
                        out.push(s);
                    }
                }
            }
        }
        out
    }

    /// Makes `synonyms` the terms Q&A uses for `target`; `true` if the
    /// culture changed. Blank terms are ignored and repeats (ignoring
    /// case) dropped. Terms already there are kept as they are (a
    /// suggested or deleted one becomes `Authored`); terms no longer
    /// wanted are removed, except generated ones, which become `Deleted`
    /// (so that Desktop does not generate them again). New terms are
    /// added as `Authored` to the first entity bound to `target`, or to a
    /// new entity. Without metadata a schema is created, in `shape`
    /// (TMDL also gets `contentType: json`).
    pub fn set_synonyms(
        &mut self,
        target: &SynonymTarget,
        synonyms: &[String],
        shape: MemberShape,
    ) -> Result<bool, SynonymError> {
        let wanted = clean_terms(synonyms)?;
        let created = self.linguistic_metadata.is_none();
        let fresh;
        let text = match self.linguistic_metadata.as_deref() {
            Some(text) => text,
            None => {
                if wanted.is_empty() {
                    return Ok(false);
                }
                let mut root = Map::new();
                root.insert("Version".into(), Value::String("1.0.0".into()));
                root.insert("Language".into(), Value::String(self.name.clone()));
                fresh = pretty_text(&Value::Object(root));
                fresh.as_str()
            }
        };
        let parsed = JsonText::parse(text).ok_or(SynonymError::NotEditable)?;
        let mut root = parsed.value().clone();
        let Value::Object(map) = &mut root else {
            return Err(SynonymError::NotEditable);
        };
        if !edit_terms(map, target, &wanted) && !created {
            return Ok(false);
        }
        let new_text = parsed.rewrite(&root);
        self.linguistic_metadata = Some(new_text);
        if created && shape == MemberShape::Tmdl {
            self.add_json_companion();
        }
        Ok(true)
    }

    /// Table `old` is now `new`: every binding to it follows.
    pub fn rename_synonym_table(&mut self, old: &str, new: &str) -> bool {
        self.edit_schema(|root| {
            let mut changed = false;
            walk_bindings(root, &mut |b| {
                if b.get(ENTITY)
                    .and_then(Value::as_str)
                    .is_some_and(|t| names_eq(t, old))
                {
                    b.insert(ENTITY.into(), Value::String(new.to_owned()));
                    changed = true;
                }
            });
            changed
        })
    }

    /// Column or measure `old` of `table` is now `new`.
    pub fn rename_synonym_field(&mut self, table: &str, old: &str, new: &str) -> bool {
        self.edit_schema(|root| {
            let mut changed = false;
            walk_bindings(root, &mut |b| {
                if binds(b, table, Some(old)) {
                    b.insert(PROPERTY.into(), Value::String(new.to_owned()));
                    changed = true;
                }
            });
            changed
        })
    }

    /// Measure `field` moved from table `from` to table `to`.
    pub fn move_synonym_field(&mut self, from: &str, to: &str, field: &str) -> bool {
        if names_eq(from, to) {
            return false;
        }
        self.edit_schema(|root| {
            let mut changed = false;
            walk_bindings(root, &mut |b| {
                if binds(b, from, Some(field)) {
                    b.insert(ENTITY.into(), Value::String(to.to_owned()));
                    changed = true;
                }
            });
            changed
        })
    }

    /// Table `table` was deleted: removes the entities bound to it or its
    /// columns and measures.
    pub fn remove_synonym_table(&mut self, table: &str) -> bool {
        self.edit_schema(|root| remove_bound(root, |b| binds(b, table, None)))
    }

    /// Column or measure `field` of `table` was deleted: removes the
    /// entities bound to it.
    pub fn remove_synonym_field(&mut self, table: &str, field: &str) -> bool {
        self.edit_schema(|root| remove_bound(root, |b| binds(b, table, Some(field))))
    }

    /// Removes the entities bound to exactly `target` (an object the model
    /// no longer has, whose leftover synonyms are cleared) and the
    /// relationships that refer to them, whatever their terms' states.
    pub fn remove_synonym_target(&mut self, target: &SynonymTarget) -> bool {
        self.edit_schema(|root| {
            remove_bound(root, |b| plain_target(b).is_some_and(|t| t.matches(target)))
        })
    }

    /// Adds the TMDL `contentType: json` of JSON metadata when missing.
    pub(crate) fn add_json_companion(&mut self) {
        if self.extra.contains_key(COMPANION) {
            return;
        }
        let mut companion = RawObject::default();
        companion
            .properties
            .insert("contentType".into(), PropValue::Text("json".into()));
        self.extra
            .insert(COMPANION.into(), PropValue::Object(Box::new(companion)));
    }

    /// Converts the TMDL `linguisticMetadata` child properties for
    /// `shape`: TMDL needs `contentType: json` for JSON metadata (TOM's
    /// default is XML); TMSL keeps the content type in the metadata
    /// object itself, so a companion holding only it is dropped.
    pub(crate) fn convert_linguistic_shape(&mut self, shape: MemberShape) {
        let is_json = self
            .linguistic_metadata
            .as_deref()
            .and_then(JsonText::parse)
            .is_some_and(|p| p.value().is_object());
        match shape {
            MemberShape::Tmdl if is_json => self.add_json_companion(),
            MemberShape::Tmdl => {}
            MemberShape::Tmsl => {
                let only_content_type = matches!(
                    self.extra.get(COMPANION),
                    Some(PropValue::Object(o))
                        if o.name.is_none()
                            && o.expression.is_none()
                            && o.description.is_none()
                            && o.properties.len() == 1
                            && o.properties.contains_key("contentType")
                );
                if only_content_type {
                    self.extra.shift_remove(COMPANION);
                }
            }
        }
    }

    /// Applies `edit` to the parsed JSON metadata and writes it back when
    /// it reports a change.
    fn edit_schema(&mut self, edit: impl FnOnce(&mut Map<String, Value>) -> bool) -> bool {
        let Some(text) = self.linguistic_metadata.as_deref() else {
            return false;
        };
        let Some(parsed) = JsonText::parse(text) else {
            return false;
        };
        let mut root = parsed.value().clone();
        let Value::Object(map) = &mut root else {
            return false;
        };
        if !edit(map) {
            return false;
        }
        let new_text = parsed.rewrite(&root);
        self.linguistic_metadata = Some(new_text);
        true
    }
}

/// The typed view of entity `key`.
fn entity(key: &str, value: &Value) -> SynonymEntity {
    let target = value
        .get(DEFINITION)
        .and_then(|d| d.get(BINDING))
        .and_then(Value::as_object)
        .and_then(plain_target);
    let terms = value
        .get(TERMS)
        .and_then(Value::as_array)
        .map(|terms| terms.iter().filter_map(term).collect())
        .unwrap_or_default();
    SynonymEntity {
        key: key.to_owned(),
        target,
        state: value.get(STATE).and_then(Value::as_str).map(str::to_owned),
        terms,
    }
}

/// The table, column or measure a binding with only `ConceptualEntity`
/// (and `ConceptualProperty`) names.
fn plain_target(binding: &Map<String, Value>) -> Option<SynonymTarget> {
    let table = binding.get(ENTITY)?.as_str()?;
    let field = match binding.get(PROPERTY) {
        None => None,
        Some(Value::String(f)) => Some(f.clone()),
        Some(_) => return None,
    };
    let expected = 1 + usize::from(field.is_some());
    (binding.len() == expected).then(|| SynonymTarget {
        table: table.to_owned(),
        field,
    })
}

/// A term entry `{"<term>": {…}}`.
fn term(value: &Value) -> Option<SynonymTerm> {
    let map = value.as_object()?;
    if map.len() != 1 {
        return None;
    }
    let (term, props) = map.iter().next()?;
    Some(SynonymTerm {
        term: term.clone(),
        state: props.get(STATE).and_then(Value::as_str).map(str::to_owned),
        weight: props.get(WEIGHT).and_then(Value::as_f64),
    })
}

/// Trimmed, non-blank, unique (ignoring case) terms within the caps.
fn clean_terms(synonyms: &[String]) -> Result<Vec<String>, SynonymError> {
    let mut out: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for s in synonyms {
        let s = s.trim();
        if s.is_empty() || !seen.insert(s.to_lowercase()) {
            continue;
        }
        if s.chars().count() > MAX_SYNONYM_LEN {
            return Err(SynonymError::TooLong(s.chars().take(40).collect()));
        }
        out.push(s.to_owned());
        if out.len() > MAX_SYNONYMS {
            return Err(SynonymError::TooMany);
        }
    }
    Ok(out)
}

/// Edits the terms of the entities bound to `target` (see
/// [`Culture::set_synonyms`]); `true` if anything changed.
fn edit_terms(root: &mut Map<String, Value>, target: &SynonymTarget, wanted: &[String]) -> bool {
    let had_entities = root
        .get(ENTITIES)
        .and_then(Value::as_object)
        .is_some_and(|e| !e.is_empty());
    if !matches!(root.get(ENTITIES), Some(Value::Object(_))) {
        if wanted.is_empty() {
            return false;
        }
        // A missing (or malformed) `Entities` is replaced by an object.
        root.insert(ENTITIES.into(), Value::Object(Map::new()));
    }
    let Some(Value::Object(entities)) = root.get_mut(ENTITIES) else {
        return false;
    };
    let bound: Vec<String> = entities
        .iter()
        .filter(|(_, v)| {
            v.get(DEFINITION)
                .and_then(|d| d.get(BINDING))
                .and_then(Value::as_object)
                .and_then(plain_target)
                .is_some_and(|t| t.matches(target))
        })
        .map(|(k, _)| k.clone())
        .collect();
    let wanted_folded: HashSet<String> = wanted.iter().map(|w| w.to_lowercase()).collect();
    let mut changed = false;
    // The wanted terms found, folded.
    let mut present: HashSet<String> = HashSet::new();
    let mut emptied: HashSet<String> = HashSet::new();
    for key in &bound {
        let Some(Value::Object(entity)) = entities.get_mut(key) else {
            continue;
        };
        let Some(Value::Array(terms)) = entity.get_mut(TERMS) else {
            continue;
        };
        let before = terms.len();
        terms.retain_mut(|entry| keep_term(entry, &wanted_folded, &mut present, &mut changed));
        changed |= terms.len() != before;
        if terms.is_empty()
            && before > 0
            && entity
                .keys()
                .all(|k| k == DEFINITION || k == STATE || k == TERMS)
        {
            emptied.insert(key.clone());
        }
    }
    let missing: Vec<&String> = wanted
        .iter()
        .filter(|w| !present.contains(&w.to_lowercase()))
        .collect();
    if !missing.is_empty() {
        let new_terms = missing.iter().map(|w| authored(w));
        let first = bound.first().and_then(|k| entities.get_mut(k));
        match first.and_then(Value::as_object_mut) {
            Some(entity) => {
                if let Some(first) = bound.first() {
                    emptied.remove(first);
                }
                match entity.get_mut(TERMS) {
                    Some(Value::Array(terms)) => terms.extend(new_terms),
                    _ => {
                        entity.insert(TERMS.into(), Value::Array(new_terms.collect()));
                    }
                }
            }
            None => {
                let key = entity_key(entities, target);
                entities.insert(key, new_entity(target, new_terms.collect()));
            }
        }
        changed = true;
    }
    if !emptied.is_empty() {
        entities.retain(|k, _| !emptied.contains(k));
    }
    if entities.is_empty() && (had_entities || changed) {
        root.shift_remove(ENTITIES);
    }
    changed
}

/// Whether term `entry` stays; records the wanted terms found in
/// `present` and sets `changed` when the entry is edited.
fn keep_term(
    entry: &mut Value,
    wanted: &HashSet<String>,
    present: &mut HashSet<String>,
    changed: &mut bool,
) -> bool {
    let Some(map) = entry.as_object_mut() else {
        return true;
    };
    if map.len() != 1 {
        return true;
    }
    let Some((term, props)) = map.iter_mut().next() else {
        return true;
    };
    let state = props.get(STATE).and_then(Value::as_str).map(str::to_owned);
    let folded = term.to_lowercase();
    if wanted.contains(&folded) && !present.contains(&folded) {
        present.insert(folded);
        if matches!(state.as_deref(), Some(SUGGESTED | DELETED)) {
            set_state(props, AUTHORED);
            *changed = true;
        }
        return true;
    }
    match state.as_deref() {
        Some(SUGGESTED | DELETED) => true,
        Some(GENERATED) => {
            set_state(props, DELETED);
            *changed = true;
            true
        }
        _ => false,
    }
}

fn set_state(props: &mut Value, state: &str) {
    match props {
        Value::Object(p) => {
            p.insert(STATE.into(), Value::String(state.into()));
        }
        other => {
            let mut p = Map::new();
            p.insert(STATE.into(), Value::String(state.into()));
            *other = Value::Object(p);
        }
    }
}

fn authored(term: &str) -> Value {
    let mut props = Map::new();
    props.insert(STATE.into(), Value::String(AUTHORED.into()));
    let mut entry = Map::new();
    entry.insert(term.to_owned(), Value::Object(props));
    Value::Object(entry)
}

fn new_entity(target: &SynonymTarget, terms: Vec<Value>) -> Value {
    let mut binding = Map::new();
    binding.insert(ENTITY.into(), Value::String(target.table.clone()));
    if let Some(f) = &target.field {
        binding.insert(PROPERTY.into(), Value::String(f.clone()));
    }
    let mut definition = Map::new();
    definition.insert(BINDING.into(), Value::Object(binding));
    let mut entity = Map::new();
    entity.insert(DEFINITION.into(), Value::Object(definition));
    entity.insert(STATE.into(), Value::String(AUTHORED.into()));
    entity.insert(TERMS.into(), Value::Array(terms));
    Value::Object(entity)
}

/// Desktop's key for `target` (`table_name.field_name`, lowercase, `_`
/// for spaces and dots), with `_2`, `_3`, … when taken.
fn entity_key(entities: &Map<String, Value>, target: &SynonymTarget) -> String {
    let part = |s: &str| -> String {
        s.trim()
            .chars()
            .map(|c| {
                if c.is_whitespace() || c == '.' {
                    '_'
                } else {
                    c
                }
            })
            .collect::<String>()
            .to_lowercase()
    };
    let base = match &target.field {
        Some(f) => format!("{}.{}", part(&target.table), part(f)),
        None => part(&target.table),
    };
    if !entities.contains_key(&base) {
        return base;
    }
    (2..)
        .map(|n| format!("{base}_{n}"))
        .find(|k| !entities.contains_key(k))
        .unwrap_or(base)
}

/// Whether binding `b` names `table` and, with `field`, that column or
/// measure.
fn binds(b: &Map<String, Value>, table: &str, field: Option<&str>) -> bool {
    b.get(ENTITY)
        .and_then(Value::as_str)
        .is_some_and(|t| names_eq(t, table))
        && field.is_none_or(|f| {
            b.get(PROPERTY)
                .and_then(Value::as_str)
                .is_some_and(|p| names_eq(p, f))
        })
}

/// Calls `f` on every object with a string `ConceptualEntity` (a binding)
/// in `value`.
fn walk_bindings(root: &mut Map<String, Value>, f: &mut impl FnMut(&mut Map<String, Value>)) {
    fn walk(value: &mut Value, f: &mut impl FnMut(&mut Map<String, Value>)) {
        match value {
            Value::Object(map) => {
                if map.get(ENTITY).is_some_and(Value::is_string) {
                    f(map);
                }
                for v in map.values_mut() {
                    walk(v, f);
                }
            }
            Value::Array(items) => {
                for v in items {
                    walk(v, f);
                }
            }
            _ => {}
        }
    }
    if root.get(ENTITY).is_some_and(Value::is_string) {
        f(root);
    }
    for v in root.values_mut() {
        walk(v, f);
    }
}

/// Removes the entities whose binding satisfies `bound` and the
/// relationships that refer to them or hold such a binding.
fn remove_bound(
    root: &mut Map<String, Value>,
    bound: impl Fn(&Map<String, Value>) -> bool,
) -> bool {
    let mut removed: HashSet<String> = HashSet::new();
    if let Some(Value::Object(entities)) = root.get_mut(ENTITIES) {
        // `retain`, not a `shift_remove` per key: one pass over the map.
        entities.retain(|k, v| {
            let gone = v
                .get(DEFINITION)
                .and_then(|d| d.get(BINDING))
                .and_then(Value::as_object)
                .is_some_and(&bound);
            if gone {
                removed.insert(k.clone());
            }
            !gone
        });
    }
    let mut changed = !removed.is_empty();
    if let Some(Value::Object(relationships)) = root.get_mut(RELATIONSHIPS) {
        let before = relationships.len();
        relationships.retain(|_, v| !refers(v, &removed, &bound));
        changed |= relationships.len() != before;
    }
    changed
}

/// Whether `value` holds an `"Entity": <one of keys>` member or a binding
/// satisfying `bound`.
fn refers(
    value: &Value,
    keys: &HashSet<String>,
    bound: &impl Fn(&Map<String, Value>) -> bool,
) -> bool {
    match value {
        Value::Object(map) => {
            let entity_ref = map
                .get("Entity")
                .and_then(Value::as_str)
                .is_some_and(|e| keys.contains(e));
            let binding = map.get(ENTITY).is_some_and(Value::is_string) && bound(map);
            entity_ref || binding || map.values().any(|v| refers(v, keys, bound))
        }
        Value::Array(items) => items.iter().any(|v| refers(v, keys, bound)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    const DESKTOP: &str = r#"{
  "Version": "2.0.0",
  "Language": "en-US",
  "DynamicImprovement": "HighConfidence",
  "Entities": {
    "orders": {
      "Definition": {
        "Binding": {
          "ConceptualEntity": "Orders"
        }
      },
      "State": "Generated",
      "Terms": [
        {
          "orders": {
            "State": "Generated"
          }
        },
        {
          "sale": {
            "State": "Suggested",
            "Weight": 0.50
          }
        }
      ]
    },
    "orders.amount": {
      "Definition": {
        "Binding": {
          "ConceptualEntity": "Orders",
          "ConceptualProperty": "Amount"
        }
      },
      "State": "Generated",
      "Terms": [
        {
          "amount": {
            "State": "Generated"
          }
        }
      ]
    }
  },
  "Relationships": {
    "orders_has_amount": {
      "Binding": {
        "ConceptualEntity": "Orders"
      },
      "Roles": {
        "orders": {
          "Target": {
            "Entity": "orders"
          }
        },
        "amount": {
          "Target": {
            "Entity": "orders.amount"
          }
        }
      }
    }
  }
}"#;

    fn culture(text: Option<&str>) -> Culture {
        Culture {
            name: "en-US".into(),
            linguistic_metadata: text.map(str::to_owned),
            ..Culture::default()
        }
    }

    fn strings(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn reads_the_entities_and_their_synonyms() {
        let c = culture(Some(DESKTOP));
        let schema = c.linguistic_schema().unwrap();
        assert_eq!(schema.version.as_deref(), Some("2.0.0"));
        assert_eq!(schema.entities.len(), 2);
        assert_eq!(
            schema.entities[1].target,
            Some(SynonymTarget::field("Orders", "Amount"))
        );
        assert_eq!(schema.entities[0].terms[1].weight, Some(0.5));
        assert_eq!(
            c.synonyms(&SynonymTarget::table("ORDERS")),
            strings(&["orders"])
        );
        assert!(culture(Some("<xml/>")).linguistic_schema().is_none());
        assert!(!culture(Some("<xml/>")).synonyms_editable());
        assert!(culture(None).synonyms_editable());
    }

    #[test]
    fn set_then_restore_gives_the_same_text() {
        let mut c = culture(Some(DESKTOP));
        let table = SynonymTarget::table("Orders");
        assert!(
            c.set_synonyms(
                &table,
                &strings(&["orders", "sale", "purchases"]),
                MemberShape::Tmdl
            )
            .unwrap()
        );
        assert_eq!(
            c.synonyms(&table),
            strings(&["orders", "sale", "purchases"])
        );
        let text = c.linguistic_metadata.clone().unwrap();
        assert!(text.contains(
            "\"sale\": {\n            \"State\": \"Authored\",\n            \"Weight\": 0.50"
        ));
        assert!(c.extra.is_empty(), "existing metadata keeps its companion");
        let field = SynonymTarget::field("Customers", "City");
        assert!(
            c.set_synonyms(&field, &strings(&["town"]), MemberShape::Tmdl)
                .unwrap()
        );
        assert!(
            c.linguistic_metadata
                .as_deref()
                .unwrap()
                .contains("\"customers.city\": {")
        );
        assert!(c.set_synonyms(&field, &[], MemberShape::Tmdl).unwrap());
        assert!(
            c.set_synonyms(&table, &strings(&["orders"]), MemberShape::Tmdl)
                .unwrap()
        );
        // `sale` was suggested, authored, then no longer wanted: dropped.
        assert!(!c.linguistic_metadata.as_deref().unwrap().contains("sale"));
        assert!(
            !c.set_synonyms(&table, &strings(&[" orders ", "ORDERS"]), MemberShape::Tmdl)
                .unwrap()
        );

        let mut c = culture(Some(DESKTOP));
        c.set_synonyms(
            &table,
            &strings(&["orders", "purchases"]),
            MemberShape::Tmdl,
        )
        .unwrap();
        c.set_synonyms(&table, &strings(&["orders"]), MemberShape::Tmdl)
            .unwrap();
        assert_eq!(c.linguistic_metadata.as_deref(), Some(DESKTOP));
    }

    #[test]
    fn removing_a_generated_term_marks_it_deleted() {
        let mut c = culture(Some(DESKTOP));
        let amount = SynonymTarget::field("Orders", "Amount");
        c.set_synonyms(&amount, &strings(&["value"]), MemberShape::Tmdl)
            .unwrap();
        let e = &c.synonym_entities()[1];
        assert_eq!(e.terms[0].state.as_deref(), Some("Deleted"));
        assert_eq!(e.synonyms(), strings(&["value"]));
        c.set_synonyms(&amount, &strings(&["amount"]), MemberShape::Tmdl)
            .unwrap();
        assert_eq!(
            c.synonym_entities()[1].terms[0].state.as_deref(),
            Some("Authored")
        );
    }

    #[test]
    fn a_new_schema_is_created_and_emptied() {
        let mut c = culture(None);
        let t = SynonymTarget::field("Sales Data", "Net.Amount");
        assert!(!c.set_synonyms(&t, &[], MemberShape::Tmdl).unwrap());
        assert!(
            c.set_synonyms(&t, &strings(&["net"]), MemberShape::Tmdl)
                .unwrap()
        );
        assert_eq!(
            c.linguistic_metadata.as_deref().unwrap(),
            "{\n  \"Version\": \"1.0.0\",\n  \"Language\": \"en-US\",\n  \"Entities\": {\n    \"sales_data.net_amount\": {\n      \"Definition\": {\n        \"Binding\": {\n          \"ConceptualEntity\": \"Sales Data\",\n          \"ConceptualProperty\": \"Net.Amount\"\n        }\n      },\n      \"State\": \"Authored\",\n      \"Terms\": [\n        {\n          \"net\": {\n            \"State\": \"Authored\"\n          }\n        }\n      ]\n    }\n  }\n}"
        );
        assert!(c.extra.contains_key(COMPANION));
        assert!(c.set_synonyms(&t, &[], MemberShape::Tmdl).unwrap());
        assert_eq!(
            c.linguistic_metadata.as_deref().unwrap(),
            "{\n  \"Version\": \"1.0.0\",\n  \"Language\": \"en-US\"\n}"
        );
        let mut tmsl = culture(None);
        tmsl.set_synonyms(&t, &strings(&["net"]), MemberShape::Tmsl)
            .unwrap();
        assert!(tmsl.extra.is_empty());
        assert_eq!(
            culture(Some("<xml/>")).set_synonyms(&t, &strings(&["x"]), MemberShape::Tmdl),
            Err(SynonymError::NotEditable)
        );
        let long = "x".repeat(MAX_SYNONYM_LEN + 1);
        assert!(matches!(
            c.set_synonyms(&t, &[long], MemberShape::Tmdl),
            Err(SynonymError::TooLong(_))
        ));
        let many: Vec<String> = (0..=MAX_SYNONYMS).map(|i| format!("s{i}")).collect();
        assert_eq!(
            c.set_synonyms(&t, &many, MemberShape::Tmdl),
            Err(SynonymError::TooMany)
        );
    }

    #[test]
    fn renames_and_deletes_follow_the_objects() {
        let mut c = culture(Some(DESKTOP));
        assert!(c.rename_synonym_field("orders", "AMOUNT", "Total"));
        assert_eq!(
            c.synonym_entities()[1].target,
            Some(SynonymTarget::field("Orders", "Total"))
        );
        assert!(c.rename_synonym_table("Orders", "Sales"));
        let text = c.linguistic_metadata.clone().unwrap();
        assert_eq!(
            text.matches("\"Sales\"").count(),
            3,
            "entities and the relationship"
        );
        assert!(text.contains("\"orders.amount\": {"), "keys are kept");
        assert!(c.move_synonym_field("Sales", "Other", "Total"));
        assert!(!c.rename_synonym_table("Missing", "X"));

        let mut c = culture(Some(DESKTOP));
        assert!(c.remove_synonym_field("Orders", "Amount"));
        let text = c.linguistic_metadata.clone().unwrap();
        assert!(!text.contains("orders.amount") && !text.contains("Relationships\": {\n    \""));
        assert!(c.remove_synonym_table("Orders"));
        assert!(c.synonym_entities().is_empty());
        assert!(!c.remove_synonym_table("Orders"));
    }

    #[test]
    fn the_tmdl_companion_follows_the_shape() {
        let mut c = culture(Some(DESKTOP));
        c.convert_linguistic_shape(MemberShape::Tmdl);
        assert!(c.extra.contains_key(COMPANION));
        c.convert_linguistic_shape(MemberShape::Tmsl);
        assert!(c.extra.is_empty());
        let mut xml = culture(Some("<xml/>"));
        xml.convert_linguistic_shape(MemberShape::Tmdl);
        assert!(xml.extra.is_empty());
    }
}
