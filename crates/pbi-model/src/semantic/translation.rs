//! Translations of a culture (TOM `Culture.ObjectTranslations`): the
//! caption, description and display folder of the model, its tables,
//! columns, measures, hierarchies and levels in one language.
//!
//! Translations stay in [`Culture::extra`] under `translations`, in the
//! shape of the file they were read from, so an unchanged culture is
//! written back as it was:
//!
//! - TMDL: a `translations` object with a `model Model` child, which has
//!   `caption`/`description` properties and `table 'T'` children; a table
//!   has `caption`, `description` and `column`, `measure` and `hierarchy`
//!   children (with `caption`, `description`, `displayFolder`), a hierarchy
//!   `level` children. Several children of one keyword are a
//!   [`PropValue::List`].
//! - TMSL: `"translations": {"model": {"name", "translatedCaption",
//!   "translatedDescription", "tables": [{"name", …, "columns": [...],
//!   "measures": [...], "hierarchies": [{…, "levels": [...]}]}]}}` with
//!   `translatedDisplayFolder` on columns, measures and hierarchies.
//!
//! The typed accessors read either shape; edits keep the shape in use and
//! every other property (annotations, perspective, role and KPI
//! translations, unknown properties), which round-trip untouched.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::model::{Culture, MemberShape, Model};
use crate::names::{names_eq, tmdl_text, tmdl_text_unquote};
use crate::props::{PropValue, PropertyBag, RawObject};
use crate::query::FieldExpr;
use crate::report::{Page, Projection};

/// Bag key of a culture's translations, in both shapes.
const TRANSLATIONS: &str = "translations";
/// Bag key of a TMDL annotation child.
const TMDL_ANNOTATION: &str = "annotation";
/// Key of the TMSL annotations array.
const TMSL_ANNOTATIONS: &str = "annotations";

/// The kind of a translated object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TranslationKind {
    #[default]
    Model,
    Table,
    Column,
    Measure,
    Hierarchy,
    Level,
}

impl TranslationKind {
    /// The TMDL keyword of the object (`table`, `column`, …).
    fn tmdl_key(self) -> &'static str {
        match self {
            TranslationKind::Model => "model",
            TranslationKind::Table => "table",
            TranslationKind::Column => "column",
            TranslationKind::Measure => "measure",
            TranslationKind::Hierarchy => "hierarchy",
            TranslationKind::Level => "level",
        }
    }

    /// The TMSL key of the object's array (`tables`, …; `model` is an
    /// object).
    fn tmsl_key(self) -> &'static str {
        match self {
            TranslationKind::Model => "model",
            TranslationKind::Table => "tables",
            TranslationKind::Column => "columns",
            TranslationKind::Measure => "measures",
            TranslationKind::Hierarchy => "hierarchies",
            TranslationKind::Level => "levels",
        }
    }

    /// Lowercase label for messages (`column`, …).
    #[must_use]
    pub fn label(self) -> &'static str {
        self.tmdl_key()
    }

    /// The properties objects of this kind can translate.
    #[must_use]
    pub fn properties(self) -> &'static [TranslationProperty] {
        match self {
            TranslationKind::Model | TranslationKind::Table | TranslationKind::Level => &[
                TranslationProperty::Caption,
                TranslationProperty::Description,
            ],
            TranslationKind::Column | TranslationKind::Measure | TranslationKind::Hierarchy => {
                &TranslationProperty::ALL
            }
        }
    }
}

/// A translatable property.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TranslationProperty {
    Caption,
    Description,
    DisplayFolder,
}

impl TranslationProperty {
    /// Every property, in the order the formats list them.
    pub const ALL: [TranslationProperty; 3] = [
        TranslationProperty::Caption,
        TranslationProperty::Description,
        TranslationProperty::DisplayFolder,
    ];

    fn tmdl_key(self) -> &'static str {
        match self {
            TranslationProperty::Caption => "caption",
            TranslationProperty::Description => "description",
            TranslationProperty::DisplayFolder => "displayFolder",
        }
    }

    fn tmsl_key(self) -> &'static str {
        match self {
            TranslationProperty::Caption => "translatedCaption",
            TranslationProperty::Description => "translatedDescription",
            TranslationProperty::DisplayFolder => "translatedDisplayFolder",
        }
    }

    /// Label for messages (`caption`, `description`, `display folder`).
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            TranslationProperty::Caption => "caption",
            TranslationProperty::Description => "description",
            TranslationProperty::DisplayFolder => "display folder",
        }
    }
}

/// The object a translation belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TranslationTarget {
    pub kind: TranslationKind,
    /// The table of a column, measure, hierarchy or level.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub table: Option<String>,
    /// The hierarchy of a level.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hierarchy: Option<String>,
    /// The object's name (the model's name for the model).
    pub name: String,
}

impl TranslationTarget {
    /// The model.
    #[must_use]
    pub fn model(name: &str) -> Self {
        Self::of(TranslationKind::Model, None, None, name)
    }

    /// Table `name`.
    #[must_use]
    pub fn table(name: &str) -> Self {
        Self::of(TranslationKind::Table, None, None, name)
    }

    /// Column, measure or hierarchy `name` of `table`.
    #[must_use]
    pub fn member(kind: TranslationKind, table: &str, name: &str) -> Self {
        Self::of(kind, Some(table), None, name)
    }

    /// Level `name` of `hierarchy` in `table`.
    #[must_use]
    pub fn level(table: &str, hierarchy: &str, name: &str) -> Self {
        Self::of(TranslationKind::Level, Some(table), Some(hierarchy), name)
    }

    fn of(kind: TranslationKind, table: Option<&str>, hierarchy: Option<&str>, name: &str) -> Self {
        Self {
            kind,
            table: table.map(str::to_owned),
            hierarchy: hierarchy.map(str::to_owned),
            name: name.to_owned(),
        }
    }

    /// `'Orders'[Total Sales]`-style label for messages.
    #[must_use]
    pub fn label(&self) -> String {
        match (self.kind, &self.table, &self.hierarchy) {
            (TranslationKind::Model, _, _) => "the model".to_owned(),
            (TranslationKind::Table, _, _) => format!("table '{}'", self.name),
            (TranslationKind::Level, Some(t), Some(h)) => {
                format!("level '{}' of '{t}'[{h}]", self.name)
            }
            (kind, Some(t), _) => format!("{} '{t}'[{}]", kind.label(), self.name),
            (kind, None, _) => format!("{} '{}'", kind.label(), self.name),
        }
    }

    /// The path of names from the model down to the object.
    fn path(&self) -> Vec<(TranslationKind, &str)> {
        let mut path = vec![(TranslationKind::Model, "")];
        match self.kind {
            TranslationKind::Model => {}
            TranslationKind::Table => path.push((TranslationKind::Table, self.name.as_str())),
            TranslationKind::Level => {
                path.push((TranslationKind::Table, self.table.as_deref().unwrap_or("")));
                path.push((
                    TranslationKind::Hierarchy,
                    self.hierarchy.as_deref().unwrap_or(""),
                ));
                path.push((TranslationKind::Level, self.name.as_str()));
            }
            kind => {
                path.push((TranslationKind::Table, self.table.as_deref().unwrap_or("")));
                path.push((kind, self.name.as_str()));
            }
        }
        path
    }
}

/// The translations of one object in a culture.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ObjectTranslation {
    pub target: TranslationTarget,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_folder: Option<String>,
}

impl ObjectTranslation {
    /// The translated `property`, if any.
    #[must_use]
    pub fn get(&self, property: TranslationProperty) -> Option<&str> {
        match property {
            TranslationProperty::Caption => self.caption.as_deref(),
            TranslationProperty::Description => self.description.as_deref(),
            TranslationProperty::DisplayFolder => self.display_folder.as_deref(),
        }
    }

    fn slot(&mut self, property: TranslationProperty) -> &mut Option<String> {
        match property {
            TranslationProperty::Caption => &mut self.caption,
            TranslationProperty::Description => &mut self.description,
            TranslationProperty::DisplayFolder => &mut self.display_folder,
        }
    }
}

impl Culture {
    /// The shape the translations are stored in (`None` without any).
    #[must_use]
    pub fn translation_shape(&self) -> Option<MemberShape> {
        match self.extra.get(TRANSLATIONS)? {
            PropValue::Object(_) => Some(MemberShape::Tmdl),
            PropValue::Json(Value::Object(_)) => Some(MemberShape::Tmsl),
            _ => None,
        }
    }

    /// Every translated object (with at least one caption, description or
    /// display folder), in file order: the model, then each table followed
    /// by its columns, measures, hierarchies and their levels.
    #[must_use]
    pub fn translations(&self) -> Vec<ObjectTranslation> {
        let mut copy = self.extra.get(TRANSLATIONS).cloned();
        let mut out = Vec::new();
        let Some(mut root) = copy.as_mut().and_then(Node::root) else {
            return out;
        };
        for mut model in root.children(TranslationKind::Model) {
            let model_name = model.name();
            push(&mut out, &model, TranslationTarget::model(&model_name));
            for mut table in model.children(TranslationKind::Table) {
                let t = table.name();
                push(&mut out, &table, TranslationTarget::table(&t));
                for kind in [
                    TranslationKind::Column,
                    TranslationKind::Measure,
                    TranslationKind::Hierarchy,
                ] {
                    for mut member in table.children(kind) {
                        let name = member.name();
                        push(
                            &mut out,
                            &member,
                            TranslationTarget::member(kind, &t, &name),
                        );
                        if kind == TranslationKind::Hierarchy {
                            for level in member.children(TranslationKind::Level) {
                                let target = TranslationTarget::level(&t, &name, &level.name());
                                push(&mut out, &level, target);
                            }
                        }
                    }
                }
            }
        }
        out
    }

    /// The translations of `target` (`None` when it has none).
    #[must_use]
    pub fn translation(&self, target: &TranslationTarget) -> Option<ObjectTranslation> {
        let mut copy = self.extra.get(TRANSLATIONS).cloned();
        let root = copy.as_mut().and_then(Node::root)?;
        let node = find_path(root, &target.path())?;
        let mut out = ObjectTranslation {
            target: target.clone(),
            ..ObjectTranslation::default()
        };
        for p in TranslationProperty::ALL {
            *out.slot(p) = node.get(p);
        }
        (!(out.caption.is_none() && out.description.is_none() && out.display_folder.is_none()))
            .then_some(out)
    }

    /// The translated caption of `target`, if any.
    #[must_use]
    pub fn caption(&self, target: &TranslationTarget) -> Option<String> {
        self.translation(target).and_then(|t| t.caption)
    }

    /// Sets (`Some`) or clears (`None`) the translated `property` of
    /// `target`; `true` if the culture changed. Missing objects are created
    /// (in `shape` when the culture has no translations yet; the model
    /// object takes `model_name`), and objects a clear leaves without any
    /// property are removed. Blank values clear.
    pub fn set_translation(
        &mut self,
        target: &TranslationTarget,
        property: TranslationProperty,
        value: Option<&str>,
        shape: MemberShape,
        model_name: &str,
    ) -> bool {
        let value = value.filter(|v| !v.trim().is_empty());
        if value.is_some() && self.translation_shape().is_none() {
            let empty = match shape {
                MemberShape::Tmdl => PropValue::Object(Box::default()),
                MemberShape::Tmsl => PropValue::Json(Value::Object(Map::new())),
            };
            self.extra.shift_remove(TRANSLATIONS);
            self.extra.shift_insert(0, TRANSLATIONS.to_owned(), empty);
        }
        let path = target.path();
        let changed = {
            let Some(root) = self.extra.get_mut(TRANSLATIONS).and_then(Node::root) else {
                return false;
            };
            match value {
                Some(v) => {
                    let mut node = Some(root);
                    for (kind, name) in &path {
                        let name = if *kind == TranslationKind::Model {
                            model_name
                        } else {
                            name
                        };
                        node = node.and_then(|n| n.child_or_add(*kind, name));
                    }
                    node.is_some_and(|mut n| n.set(property, Some(v)))
                }
                None => match find_path(root, &path) {
                    Some(mut node) => node.set(property, None),
                    None => false,
                },
            }
        };
        if changed && value.is_none() {
            self.prune(&path);
        }
        changed
    }

    /// Renames table `old` to `new` in the translations; `true` if any
    /// changed.
    pub fn rename_table(&mut self, old: &str, new: &str) -> bool {
        self.each_node(&[(TranslationKind::Table, old)], |n| n.set_name(new))
    }

    /// Removes the translations of table `table` (and its objects).
    pub fn remove_table(&mut self, table: &str) -> bool {
        self.remove_at(&[
            (TranslationKind::Model, ""),
            (TranslationKind::Table, table),
        ])
    }

    /// Renames column, measure or hierarchy `old` of `table` to `new`.
    pub fn rename_member(
        &mut self,
        kind: TranslationKind,
        table: &str,
        old: &str,
        new: &str,
    ) -> bool {
        self.each_node(&[(TranslationKind::Table, table), (kind, old)], |n| {
            n.set_name(new)
        })
    }

    /// Removes the translations of column, measure or hierarchy `name` of
    /// `table`.
    pub fn remove_member(&mut self, kind: TranslationKind, table: &str, name: &str) -> bool {
        self.remove_at(&[
            (TranslationKind::Model, ""),
            (TranslationKind::Table, table),
            (kind, name),
        ])
    }

    /// Renames level `old` of `table`'s hierarchy `hierarchy` to `new`.
    pub fn rename_level(&mut self, table: &str, hierarchy: &str, old: &str, new: &str) -> bool {
        self.each_node(
            &[
                (TranslationKind::Table, table),
                (TranslationKind::Hierarchy, hierarchy),
                (TranslationKind::Level, old),
            ],
            |n| n.set_name(new),
        )
    }

    /// Removes the translations of level `name` of `table`'s hierarchy
    /// `hierarchy`.
    pub fn remove_level(&mut self, table: &str, hierarchy: &str, name: &str) -> bool {
        self.remove_at(&[
            (TranslationKind::Model, ""),
            (TranslationKind::Table, table),
            (TranslationKind::Hierarchy, hierarchy),
            (TranslationKind::Level, name),
        ])
    }

    /// Moves the translations of measure `name` from table `from` to table
    /// `to` (a measure's home table changed).
    pub fn move_measure(&mut self, from: &str, to: &str, name: &str) -> bool {
        if names_eq(from, to) {
            return false;
        }
        let mut taken = Vec::new();
        if let Some(root) = self.extra.get_mut(TRANSLATIONS).and_then(Node::root) {
            for mut model in root.into_children(TranslationKind::Model) {
                for mut table in model.children(TranslationKind::Table) {
                    if names_eq(&table.name(), from) {
                        taken.extend(table.take_children(TranslationKind::Measure, name));
                    }
                }
            }
        }
        if taken.is_empty() {
            return false;
        }
        if let Some(root) = self.extra.get_mut(TRANSLATIONS).and_then(Node::root)
            && let Some(model) = root
                .into_children(TranslationKind::Model)
                .into_iter()
                .next()
            && let Some(mut table) = model.child_or_add(TranslationKind::Table, to)
        {
            table.take_children(TranslationKind::Measure, name);
            for raw in taken {
                table.insert_child(TranslationKind::Measure, raw);
            }
        }
        self.prune(&[(TranslationKind::Model, ""), (TranslationKind::Table, from)]);
        true
    }

    /// Rewrites the translations in `shape`, keeping every object, property
    /// and their order: a model read from TMSL written as TMDL (or the
    /// reverse) stores them as the target format does.
    pub fn convert_shape(&mut self, shape: MemberShape) {
        self.convert_linguistic_shape(shape);
        let Some(current) = self.translation_shape() else {
            return;
        };
        if current == shape {
            return;
        }
        let Some(index) = self.extra.get_index_of(TRANSLATIONS) else {
            return;
        };
        let Some(value) = self.extra.get(TRANSLATIONS) else {
            return;
        };
        let converted = match (value, shape) {
            (PropValue::Object(o), MemberShape::Tmsl) => {
                PropValue::Json(Value::Object(tmdl_to_json(o)))
            }
            (PropValue::Json(Value::Object(map)), MemberShape::Tmdl) => {
                PropValue::Object(Box::new(json_to_tmdl(None, map)))
            }
            _ => return,
        };
        self.extra.shift_remove(TRANSLATIONS);
        self.extra
            .shift_insert(index, TRANSLATIONS.to_owned(), converted);
    }

    /// Calls `f` on every node at `path` below the model; `true` if any
    /// call returned `true`.
    fn each_node(
        &mut self,
        path: &[(TranslationKind, &str)],
        mut f: impl FnMut(&mut Node<'_>) -> bool,
    ) -> bool {
        let Some(root) = self.extra.get_mut(TRANSLATIONS).and_then(Node::root) else {
            return false;
        };
        let mut nodes = root.into_children(TranslationKind::Model);
        for (kind, name) in path {
            nodes = nodes
                .into_iter()
                .flat_map(|n| n.into_children(*kind))
                .filter(|n| names_eq(&n.name(), name))
                .collect();
        }
        let mut changed = false;
        for mut n in nodes {
            changed |= f(&mut n);
        }
        changed
    }

    /// Removes the object at `path` (starting at the model) and prunes the
    /// parents it leaves empty.
    fn remove_at(&mut self, path: &[(TranslationKind, &str)]) -> bool {
        let Some(((kind, name), parent)) = path.split_last() else {
            return false;
        };
        let removed = self.each_node(parent.get(1..).unwrap_or_default(), |n| {
            !n.take_children(*kind, name).is_empty()
        });
        if removed {
            self.prune(parent);
        }
        removed
    }

    /// Removes the objects along `path` (from the deepest up) that are left
    /// without any property, then the translations when nothing is left.
    fn prune(&mut self, path: &[(TranslationKind, &str)]) {
        for depth in (1..=path.len()).rev() {
            let Some(((kind, name), parent)) = path.get(..depth).and_then(<[_]>::split_last) else {
                continue;
            };
            let below_model = parent.get(1..).unwrap_or_default();
            let Some(root) = self.extra.get_mut(TRANSLATIONS).and_then(Node::root) else {
                return;
            };
            let parents: Vec<Node<'_>> = if parent.is_empty() {
                vec![root]
            } else {
                let mut nodes = root.into_children(TranslationKind::Model);
                for (k, n) in below_model {
                    nodes = nodes
                        .into_iter()
                        .flat_map(|x| x.into_children(*k))
                        .filter(|x| names_eq(&x.name(), n))
                        .collect();
                }
                nodes
            };
            for mut p in parents {
                p.remove_empty_children(*kind, name);
            }
        }
        if let Some(mut root) = self.extra.get_mut(TRANSLATIONS).and_then(Node::root)
            && root.is_empty()
        {
            self.extra.shift_remove(TRANSLATIONS);
        }
    }
}

impl Model {
    /// The culture named `name` (case-insensitive).
    #[must_use]
    pub fn culture(&self, name: &str) -> Option<&Culture> {
        self.cultures.iter().find(|c| names_eq(&c.name, name))
    }
}

impl Culture {
    /// The translated caption of the model object a report field reads (a
    /// column, a measure or a level of a user hierarchy, below any
    /// aggregation); `None` for anything else or without a caption.
    #[must_use]
    pub fn field_caption(&self, field: &FieldExpr) -> Option<String> {
        let target = match field.base() {
            FieldExpr::Column { entity, property } => {
                TranslationTarget::member(TranslationKind::Column, entity, property)
            }
            FieldExpr::Measure { entity, property } => {
                TranslationTarget::member(TranslationKind::Measure, entity, property)
            }
            FieldExpr::HierarchyLevel {
                entity,
                hierarchy,
                level,
                variation: None,
            } => TranslationTarget::level(entity, hierarchy, level),
            _ => return None,
        };
        self.caption(&target)
    }

    /// Shows the culture's captions in `page`'s visuals ("view as
    /// culture"): a field with no label of its own (no `displayName`, a
    /// `nativeQueryRef` that is its name or ends with it, as in `Sum of
    /// Sales`) gets the translated caption as its display name, which
    /// headers, axes, legends and automatic titles show. `true` if any
    /// changed. Queries do not read display names.
    pub fn translate_page_labels(&self, page: &mut Page) -> bool {
        let mut changed = false;
        for visual in &mut page.visuals {
            for p in &mut visual.projections {
                if let Some(label) = self.projection_label(p) {
                    p.display_name = Some(label);
                    changed = true;
                }
            }
        }
        changed
    }

    fn projection_label(&self, p: &Projection) -> Option<String> {
        if p.display_name.is_some() {
            return None;
        }
        let property = p.field.property()?;
        let caption = self.field_caption(&p.field)?;
        match p.native_query_ref.as_deref() {
            None => Some(caption),
            Some(native) if native == property => Some(caption),
            Some(native) => native
                .strip_suffix(property)
                .filter(|prefix| prefix.ends_with(' '))
                .map(|prefix| format!("{prefix}{caption}")),
        }
    }
}

fn push(out: &mut Vec<ObjectTranslation>, node: &Node<'_>, target: TranslationTarget) {
    let mut t = ObjectTranslation {
        target,
        ..ObjectTranslation::default()
    };
    for p in TranslationProperty::ALL {
        *t.slot(p) = node.get(p);
    }
    if t.caption.is_some() || t.description.is_some() || t.display_folder.is_some() {
        out.push(t);
    }
}

/// The node at `path` (starting with the model, whose name is not
/// compared).
fn find_path<'a>(root: Node<'a>, path: &[(TranslationKind, &str)]) -> Option<Node<'a>> {
    let mut node = root;
    for (kind, name) in path {
        node = node
            .into_children(*kind)
            .into_iter()
            .find(|n| *kind == TranslationKind::Model || names_eq(&n.name(), name))?;
    }
    Some(node)
}

/// A translation object (the container, the model, a table, …) in either
/// shape.
enum Node<'a> {
    Tmdl(&'a mut RawObject),
    Tmsl(&'a mut Map<String, Value>),
}

/// A detached object being moved.
enum Detached {
    Tmdl(PropValue),
    Tmsl(Value),
}

impl<'a> Node<'a> {
    /// The translations container stored under `translations`.
    fn root(value: &'a mut PropValue) -> Option<Node<'a>> {
        match value {
            PropValue::Object(o) => Some(Node::Tmdl(o)),
            PropValue::Json(Value::Object(map)) => Some(Node::Tmsl(map)),
            _ => None,
        }
    }

    fn name(&self) -> String {
        match self {
            Node::Tmdl(o) => o.name.clone().unwrap_or_default(),
            Node::Tmsl(map) => map
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        }
    }

    fn set_name(&mut self, name: &str) -> bool {
        if self.name() == name {
            return false;
        }
        match self {
            Node::Tmdl(o) => o.name = Some(name.to_owned()),
            Node::Tmsl(map) => {
                map.insert("name".to_owned(), Value::String(name.to_owned()));
            }
        }
        true
    }

    fn get(&self, property: TranslationProperty) -> Option<String> {
        let value = match self {
            Node::Tmdl(o) => match o.properties.get(property.tmdl_key()) {
                Some(PropValue::Text(t)) => Some(tmdl_text_unquote(t)),
                Some(PropValue::Expression(e)) => Some(e.clone()),
                Some(PropValue::Json(Value::String(s))) => Some(s.clone()),
                _ if property == TranslationProperty::Description => o.description.clone(),
                _ => None,
            },
            Node::Tmsl(map) => match map.get(property.tmsl_key()) {
                Some(Value::String(s)) => Some(s.clone()),
                Some(Value::Array(lines)) => Some(
                    lines
                        .iter()
                        .map(|l| l.as_str().unwrap_or_default())
                        .collect::<Vec<_>>()
                        .join("\n"),
                ),
                _ => None,
            },
        };
        value.filter(|v| !v.is_empty())
    }

    /// Sets or clears `property`; `true` if it changed.
    fn set(&mut self, property: TranslationProperty, value: Option<&str>) -> bool {
        if self.get(property).as_deref() == value {
            return false;
        }
        match self {
            Node::Tmdl(o) => {
                let key = property.tmdl_key();
                let doc_comment =
                    property == TranslationProperty::Description && !o.properties.contains_key(key);
                match value {
                    Some(v) if doc_comment && o.description.is_some() => {
                        o.description = Some(v.to_owned());
                    }
                    Some(v) => {
                        let text = PropValue::Text(tmdl_text(v));
                        match o.properties.get_mut(key) {
                            Some(slot) => *slot = text,
                            None => {
                                let index = tmdl_property_index(&o.properties, property);
                                o.properties.shift_insert(index, key.to_owned(), text);
                            }
                        }
                    }
                    None => {
                        o.properties.shift_remove(key);
                        if doc_comment {
                            o.description = None;
                        }
                    }
                }
            }
            Node::Tmsl(map) => {
                let key = property.tmsl_key();
                match value {
                    Some(v) => {
                        let text = Value::String(v.to_owned());
                        if let Some(slot) = map.get_mut(key) {
                            *slot = text;
                        } else {
                            let index = tmsl_property_index(map, property);
                            insert_at(map, index, key, text);
                        }
                    }
                    None => {
                        map.remove(key);
                    }
                }
            }
        }
        true
    }

    /// The children of `kind`.
    fn children(&mut self, kind: TranslationKind) -> Vec<Node<'_>> {
        match self {
            Node::Tmdl(o) => tmdl_children(&mut o.properties, kind),
            Node::Tmsl(map) => tmsl_children(map, kind),
        }
    }

    fn into_children(self, kind: TranslationKind) -> Vec<Node<'a>> {
        match self {
            Node::Tmdl(o) => tmdl_children(&mut o.properties, kind),
            Node::Tmsl(map) => tmsl_children(map, kind),
        }
    }

    /// The first child of `kind` named `name` (any model), added last when
    /// there is none.
    fn child_or_add(self, kind: TranslationKind, name: &str) -> Option<Node<'a>> {
        let exists = |n: &Node<'_>| kind == TranslationKind::Model || names_eq(&n.name(), name);
        match self {
            Node::Tmdl(o) => {
                let props = &mut o.properties;
                if !tmdl_children(props, kind).iter().any(exists) {
                    let child = PropValue::Object(Box::new(RawObject {
                        name: Some(name.to_owned()),
                        ..RawObject::default()
                    }));
                    tmdl_add(props, kind, child);
                }
                tmdl_children(props, kind).into_iter().find(exists)
            }
            Node::Tmsl(map) => {
                if !tmsl_children(map, kind).iter().any(exists) {
                    let mut child = Map::new();
                    child.insert("name".to_owned(), Value::String(name.to_owned()));
                    tmsl_add(map, kind, Value::Object(child));
                }
                tmsl_children(map, kind).into_iter().find(exists)
            }
        }
    }

    /// Removes and returns the children of `kind` named `name`.
    fn take_children(&mut self, kind: TranslationKind, name: &str) -> Vec<Detached> {
        let mut out = Vec::new();
        match self {
            Node::Tmdl(o) => {
                let key = kind.tmdl_key();
                if let Some((index, _, value)) = o.properties.shift_remove_full(key) {
                    let mut keep = Vec::new();
                    for item in into_items(value) {
                        if tmdl_named(&item, name) {
                            out.push(Detached::Tmdl(item));
                        } else {
                            keep.push(item);
                        }
                    }
                    if let Some(v) = from_items(keep) {
                        o.properties.shift_insert(index, key.to_owned(), v);
                    }
                }
            }
            Node::Tmsl(map) => {
                let key = kind.tmsl_key();
                if kind == TranslationKind::Model {
                    if let Some(v) = map.remove(key) {
                        out.push(Detached::Tmsl(v));
                    }
                } else if let Some(Value::Array(items)) = map.get_mut(key) {
                    let (taken, keep): (Vec<Value>, Vec<Value>) =
                        items.drain(..).partition(|v| json_named(v, name));
                    *items = keep;
                    out.extend(taken.into_iter().map(Detached::Tmsl));
                    if items.is_empty() {
                        map.remove(key);
                    }
                }
            }
        }
        out
    }

    /// Adds a detached child of `kind` (converted to this node's shape).
    fn insert_child(&mut self, kind: TranslationKind, child: Detached) {
        match (self, child) {
            (Node::Tmdl(o), Detached::Tmdl(v)) => tmdl_add(&mut o.properties, kind, v),
            (Node::Tmdl(o), Detached::Tmsl(Value::Object(map))) => {
                let name = map.get("name").and_then(Value::as_str).map(str::to_owned);
                let v = PropValue::Object(Box::new(json_to_tmdl(name, &map)));
                tmdl_add(&mut o.properties, kind, v);
            }
            (Node::Tmsl(map), Detached::Tmsl(v)) => tmsl_add(map, kind, v),
            (Node::Tmsl(map), Detached::Tmdl(PropValue::Object(o))) => {
                tmsl_add(map, kind, Value::Object(tmdl_to_json(&o)));
            }
            _ => {}
        }
    }

    /// Removes the children of `kind` named `name` that have no property.
    fn remove_empty_children(&mut self, kind: TranslationKind, name: &str) {
        let any = kind == TranslationKind::Model;
        let empty: Vec<bool> = self
            .children(kind)
            .iter_mut()
            .map(|c| (any || names_eq(&c.name(), name)) && c.is_empty())
            .collect();
        if !empty.contains(&true) {
            return;
        }
        let mut flags = empty.into_iter();
        match self {
            Node::Tmdl(o) => {
                let key = kind.tmdl_key();
                if let Some((index, _, value)) = o.properties.shift_remove_full(key) {
                    let keep: Vec<PropValue> = into_items(value)
                        .into_iter()
                        .filter(|v| {
                            !matches!(v, PropValue::Object(_)) || !flags.next().unwrap_or(false)
                        })
                        .collect();
                    if let Some(v) = from_items(keep) {
                        o.properties.shift_insert(index, key.to_owned(), v);
                    }
                }
            }
            Node::Tmsl(map) => {
                let key = kind.tmsl_key();
                if kind == TranslationKind::Model {
                    if flags.next().unwrap_or(false) {
                        map.remove(key);
                    }
                } else if let Some(Value::Array(items)) = map.get_mut(key) {
                    items.retain(|v| !v.is_object() || !flags.next().unwrap_or(false));
                    if items.is_empty() {
                        map.remove(key);
                    }
                }
            }
        }
    }

    /// No property besides the name.
    fn is_empty(&mut self) -> bool {
        match self {
            Node::Tmdl(o) => {
                o.properties.is_empty() && o.description.is_none() && o.expression.is_none()
            }
            Node::Tmsl(map) => map.keys().all(|k| k == "name"),
        }
    }
}

fn tmdl_children(props: &mut PropertyBag, kind: TranslationKind) -> Vec<Node<'_>> {
    match props.get_mut(kind.tmdl_key()) {
        Some(value) => items_mut(value)
            .into_iter()
            .filter_map(|v| match v {
                PropValue::Object(o) => Some(Node::Tmdl(o)),
                _ => None,
            })
            .collect(),
        None => Vec::new(),
    }
}

fn tmsl_children(map: &mut Map<String, Value>, kind: TranslationKind) -> Vec<Node<'_>> {
    match map.get_mut(kind.tmsl_key()) {
        Some(Value::Object(m)) if kind == TranslationKind::Model => vec![Node::Tmsl(m)],
        Some(Value::Array(items)) if kind != TranslationKind::Model => items
            .iter_mut()
            .filter_map(|v| match v {
                Value::Object(m) => Some(Node::Tmsl(m)),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The kinds listed next to `kind` in a parent, in the formats' order.
fn sibling_kinds(kind: TranslationKind) -> &'static [TranslationKind] {
    match kind {
        TranslationKind::Model => &[TranslationKind::Model],
        TranslationKind::Table => &[TranslationKind::Table],
        TranslationKind::Column | TranslationKind::Measure | TranslationKind::Hierarchy => &[
            TranslationKind::Column,
            TranslationKind::Measure,
            TranslationKind::Hierarchy,
        ],
        TranslationKind::Level => &[TranslationKind::Level],
    }
}

/// Adds a TMDL child of `kind`: after the existing ones, else after the
/// kinds before it, else before the annotations.
fn tmdl_add(props: &mut PropertyBag, kind: TranslationKind, child: PropValue) {
    let key = kind.tmdl_key();
    if let Some(existing) = props.get_mut(key) {
        match existing {
            PropValue::List(items) => items.push(child),
            single => {
                let prev = std::mem::replace(single, PropValue::Bool(false));
                *single = PropValue::List(vec![prev, child]);
            }
        }
        return;
    }
    let order = sibling_kinds(kind);
    let index = order
        .iter()
        .take_while(|k| **k != kind)
        .filter_map(|k| props.get_index_of(k.tmdl_key()))
        .max()
        .map(|i| i + 1)
        .or_else(|| {
            order
                .iter()
                .skip_while(|k| **k != kind)
                .filter_map(|k| props.get_index_of(k.tmdl_key()))
                .min()
        })
        .or_else(|| props.get_index_of(TMDL_ANNOTATION))
        .unwrap_or(props.len());
    props.shift_insert(index.min(props.len()), key.to_owned(), child);
}

/// Adds a TMSL child of `kind` (like [`tmdl_add`]).
fn tmsl_add(map: &mut Map<String, Value>, kind: TranslationKind, child: Value) {
    let key = kind.tmsl_key();
    if kind == TranslationKind::Model {
        map.insert(key.to_owned(), child);
        return;
    }
    if let Some(Value::Array(items)) = map.get_mut(key) {
        items.push(child);
        return;
    }
    let order = sibling_kinds(kind);
    let keys: Vec<&String> = map.keys().collect();
    let position = |k: &str| keys.iter().position(|x| x.as_str() == k);
    let index = order
        .iter()
        .take_while(|k| **k != kind)
        .filter_map(|k| position(k.tmsl_key()))
        .max()
        .map(|i| i + 1)
        .or_else(|| {
            order
                .iter()
                .skip_while(|k| **k != kind)
                .filter_map(|k| position(k.tmsl_key()))
                .min()
        })
        .or_else(|| position(TMSL_ANNOTATIONS))
        .or_else(|| position("extendedProperties"))
        .unwrap_or(keys.len());
    insert_at(map, index, key, Value::Array(vec![child]));
}

/// Where a new TMDL property goes: after the properties before it, else
/// before the first child object.
fn tmdl_property_index(props: &PropertyBag, property: TranslationProperty) -> usize {
    TranslationProperty::ALL
        .iter()
        .take_while(|p| **p != property)
        .filter_map(|p| props.get_index_of(p.tmdl_key()))
        .max()
        .map(|i| i + 1)
        .or_else(|| {
            TranslationProperty::ALL
                .iter()
                .skip_while(|p| **p != property)
                .filter_map(|p| props.get_index_of(p.tmdl_key()))
                .min()
        })
        .or_else(|| props.values().position(|v| !is_scalar(v)))
        .unwrap_or(props.len())
}

/// Where a new TMSL property goes: after the properties before it, else
/// after the name.
fn tmsl_property_index(map: &Map<String, Value>, property: TranslationProperty) -> usize {
    let keys: Vec<&String> = map.keys().collect();
    let position = |k: &str| keys.iter().position(|x| x.as_str() == k);
    TranslationProperty::ALL
        .iter()
        .take_while(|p| **p != property)
        .filter_map(|p| position(p.tmsl_key()))
        .max()
        .map(|i| i + 1)
        .or_else(|| {
            TranslationProperty::ALL
                .iter()
                .skip_while(|p| **p != property)
                .filter_map(|p| position(p.tmsl_key()))
                .min()
        })
        .or_else(|| position("name").map(|i| i + 1))
        .unwrap_or(0)
}

/// Inserts `key` at `index` of a JSON object, keeping the other keys'
/// order.
fn insert_at(map: &mut Map<String, Value>, index: usize, key: &str, value: Value) {
    let old = std::mem::take(map);
    let mut inserted = false;
    for (i, (k, v)) in old.into_iter().enumerate() {
        if i == index {
            map.insert(key.to_owned(), value.clone());
            inserted = true;
        }
        map.insert(k, v);
    }
    if !inserted {
        map.insert(key.to_owned(), value);
    }
}

fn is_scalar(value: &PropValue) -> bool {
    matches!(
        value,
        PropValue::Text(_) | PropValue::Bool(_) | PropValue::Expression(_) | PropValue::Json(_)
    )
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

fn from_items(mut items: Vec<PropValue>) -> Option<PropValue> {
    match items.len() {
        0 => None,
        1 => items.pop(),
        _ => Some(PropValue::List(items)),
    }
}

fn tmdl_named(value: &PropValue, name: &str) -> bool {
    matches!(value, PropValue::Object(o) if o.name.as_deref().is_some_and(|n| names_eq(n, name)))
}

fn json_named(value: &Value, name: &str) -> bool {
    value
        .get("name")
        .and_then(Value::as_str)
        .is_some_and(|n| names_eq(n, name))
}

/// TMDL keyword ↔ TMSL key of the child objects a translation tree has.
const CHILD_KEYS: [(&str, &str); 9] = [
    ("model", "model"),
    ("table", "tables"),
    ("column", "columns"),
    ("measure", "measures"),
    ("hierarchy", "hierarchies"),
    ("level", "levels"),
    ("perspective", "perspectives"),
    ("role", "roles"),
    ("expression", "expressions"),
];

/// TMDL property ↔ TMSL key of the translated properties.
const PROPERTY_KEYS: [(&str, &str); 3] = [
    ("caption", "translatedCaption"),
    ("description", "translatedDescription"),
    ("displayFolder", "translatedDisplayFolder"),
];

/// A TMDL translation object as TMSL JSON.
fn tmdl_to_json(o: &RawObject) -> Map<String, Value> {
    let mut map = Map::new();
    if let Some(name) = &o.name {
        map.insert("name".to_owned(), Value::String(name.clone()));
    }
    let mut described = false;
    for (key, value) in &o.properties {
        if let Some((_, tmsl)) = CHILD_KEYS.iter().find(|(t, _)| t == key) {
            let items: Vec<Value> = items_of(value)
                .into_iter()
                .filter_map(|v| match v {
                    PropValue::Object(c) => Some(Value::Object(tmdl_to_json(c))),
                    _ => None,
                })
                .collect();
            if *tmsl == "model" {
                if let Some(first) = items.into_iter().next() {
                    map.insert((*tmsl).to_owned(), first);
                }
            } else {
                map.insert((*tmsl).to_owned(), Value::Array(items));
            }
        } else if let Some((_, tmsl)) = PROPERTY_KEYS.iter().find(|(t, _)| t == key) {
            described |= *key == "description";
            let text = match value {
                PropValue::Text(t) => tmdl_text_unquote(t),
                other => match other.to_json() {
                    Value::String(s) => s,
                    v => v.to_string(),
                },
            };
            map.insert((*tmsl).to_owned(), Value::String(text));
        } else if key == TMDL_ANNOTATION {
            let items: Vec<Value> = items_of(value)
                .into_iter()
                .filter_map(|v| match v {
                    PropValue::Object(a) => a.name.clone().map(|n| {
                        serde_json::json!({
                            "name": n,
                            "value": a.expression.clone().unwrap_or_default(),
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
    if !described && let Some(d) = &o.description {
        let index = tmsl_property_index(&map, TranslationProperty::Description);
        insert_at(
            &mut map,
            index,
            "translatedDescription",
            Value::String(d.clone()),
        );
    }
    map
}

/// A TMDL translation object from TMSL JSON (see [`tmdl_to_json`]).
fn json_to_tmdl(name: Option<String>, map: &Map<String, Value>) -> RawObject {
    let mut bag = PropertyBag::new();
    for (key, value) in map {
        if key == "name" {
            continue;
        }
        if let Some((tmdl, _)) = CHILD_KEYS.iter().find(|(_, t)| t == key) {
            let objects: Vec<&Map<String, Value>> = match value {
                Value::Array(items) => items.iter().filter_map(Value::as_object).collect(),
                Value::Object(m) => vec![m],
                _ => Vec::new(),
            };
            let items: Vec<PropValue> = objects
                .into_iter()
                .map(|m| {
                    let n = m.get("name").and_then(Value::as_str).map(str::to_owned);
                    PropValue::Object(Box::new(json_to_tmdl(n, m)))
                })
                .collect();
            if let Some(v) = from_items(items) {
                bag.insert((*tmdl).to_owned(), v);
            }
        } else if let Some((tmdl, _)) = PROPERTY_KEYS.iter().find(|(_, t)| t == key) {
            let text = match value {
                Value::String(s) => s.clone(),
                Value::Array(lines) => lines
                    .iter()
                    .map(|l| l.as_str().unwrap_or_default())
                    .collect::<Vec<_>>()
                    .join("\n"),
                other => other.to_string(),
            };
            bag.insert((*tmdl).to_owned(), PropValue::Text(tmdl_text(&text)));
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
                Value::String(s) => PropValue::Text(s.clone()),
                Value::Bool(b) => PropValue::Bool(*b),
                other => PropValue::Json(other.clone()),
            };
            bag.insert(key.clone(), v);
        }
    }
    RawObject {
        name,
        properties: bag,
        ..RawObject::default()
    }
}

fn items_of(value: &PropValue) -> Vec<&PropValue> {
    match value {
        PropValue::List(items) => items.iter().collect(),
        single => vec![single],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(name: Option<&str>, props: Vec<(&str, PropValue)>) -> PropValue {
        PropValue::Object(Box::new(RawObject {
            name: name.map(str::to_owned),
            properties: props.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
            ..RawObject::default()
        }))
    }

    fn text(t: &str) -> PropValue {
        PropValue::Text(t.to_owned())
    }

    /// A TMDL culture as the reader stores it: the model caption, table
    /// Sales with a caption, a measure with a display folder and an
    /// annotation, a hierarchy with a level.
    fn tmdl_culture() -> Culture {
        let mut c = Culture {
            name: "pt-PT".into(),
            ..Culture::default()
        };
        let measure = object(
            Some("Sales Amount"),
            vec![
                ("caption", text("Total de Vendas")),
                ("displayFolder", text("Métricas")),
                (
                    "annotation",
                    PropValue::Object(Box::new(RawObject {
                        name: Some("Note".into()),
                        expression: Some("x".into()),
                        ..RawObject::default()
                    })),
                ),
            ],
        );
        let level = object(Some("Year"), vec![("caption", text("Ano"))]);
        let hierarchy = object(
            Some("Calendar"),
            vec![("caption", text("Calendário")), ("level", level)],
        );
        let table = object(
            Some("Sales"),
            vec![
                ("caption", text("Vendas")),
                ("measure", measure),
                ("hierarchy", hierarchy),
            ],
        );
        let model = object(
            Some("Model"),
            vec![("caption", text("Modelo")), ("table", table)],
        );
        c.extra
            .insert(TRANSLATIONS.into(), object(None, vec![("model", model)]));
        c
    }

    fn tmsl_culture() -> Culture {
        let mut c = Culture {
            name: "pt-PT".into(),
            ..Culture::default()
        };
        c.extra.insert(
            TRANSLATIONS.into(),
            PropValue::Json(serde_json::json!({
                "model": {
                    "name": "Model",
                    "translatedCaption": "Modelo",
                    "tables": [{
                        "name": "Sales",
                        "translatedCaption": "Vendas",
                        "measures": [{
                            "name": "Sales Amount",
                            "translatedCaption": "Total de Vendas",
                            "translatedDisplayFolder": "Métricas",
                            "annotations": [{"name": "Note", "value": "x"}]
                        }],
                        "hierarchies": [{
                            "name": "Calendar",
                            "translatedCaption": "Calendário",
                            "levels": [{"name": "Year", "translatedCaption": "Ano"}]
                        }]
                    }]
                }
            })),
        );
        c
    }

    fn captions(c: &Culture) -> Vec<(String, Option<String>, Option<String>)> {
        c.translations()
            .into_iter()
            .map(|t| (t.target.label(), t.caption, t.display_folder))
            .collect()
    }

    #[test]
    fn translations_read_both_shapes() {
        let expected = vec![
            ("the model".to_owned(), Some("Modelo".to_owned()), None),
            ("table 'Sales'".to_owned(), Some("Vendas".to_owned()), None),
            (
                "measure 'Sales'[Sales Amount]".to_owned(),
                Some("Total de Vendas".to_owned()),
                Some("Métricas".to_owned()),
            ),
            (
                "hierarchy 'Sales'[Calendar]".to_owned(),
                Some("Calendário".to_owned()),
                None,
            ),
            (
                "level 'Year' of 'Sales'[Calendar]".to_owned(),
                Some("Ano".to_owned()),
                None,
            ),
        ];
        assert_eq!(captions(&tmdl_culture()), expected);
        assert_eq!(captions(&tmsl_culture()), expected);
        assert_eq!(tmdl_culture().translation_shape(), Some(MemberShape::Tmdl));
        assert_eq!(tmsl_culture().translation_shape(), Some(MemberShape::Tmsl));
    }

    #[test]
    fn shapes_convert_both_ways_without_loss() {
        let mut c = tmdl_culture();
        c.convert_shape(MemberShape::Tmsl);
        assert_eq!(c.extra, tmsl_culture().extra);
        c.convert_shape(MemberShape::Tmdl);
        assert_eq!(c.extra, tmdl_culture().extra);
    }

    #[test]
    fn set_creates_updates_and_clears_with_pruning() {
        for (mut c, shape) in [
            (Culture::default(), MemberShape::Tmdl),
            (Culture::default(), MemberShape::Tmsl),
        ] {
            let target = TranslationTarget::member(TranslationKind::Column, "Stores", "Region");
            assert!(c.set_translation(
                &target,
                TranslationProperty::Caption,
                Some("Região"),
                shape,
                "Model"
            ));
            assert_eq!(c.translation_shape(), Some(shape));
            assert_eq!(c.caption(&target).as_deref(), Some("Região"));
            assert!(!c.set_translation(
                &target,
                TranslationProperty::Caption,
                Some("Região"),
                shape,
                "Model"
            ));
            assert!(c.set_translation(
                &target,
                TranslationProperty::DisplayFolder,
                Some("Geo"),
                shape,
                "Model"
            ));
            assert!(c.set_translation(&target, TranslationProperty::Caption, None, shape, "Model"));
            assert_eq!(c.translations().len(), 1);
            assert!(c.set_translation(
                &target,
                TranslationProperty::DisplayFolder,
                Some(" "),
                shape,
                "Model"
            ));
            assert!(c.extra.is_empty(), "{shape:?}: {:?}", c.extra);
        }
    }

    #[test]
    fn clearing_keeps_objects_with_other_properties() {
        let mut c = tmdl_culture();
        let measure = TranslationTarget::member(TranslationKind::Measure, "Sales", "Sales Amount");
        for p in [
            TranslationProperty::Caption,
            TranslationProperty::DisplayFolder,
        ] {
            assert!(c.set_translation(&measure, p, None, MemberShape::Tmdl, "Model"));
        }
        // The measure keeps its annotation.
        let mut copy = c.clone();
        copy.convert_shape(MemberShape::Tmsl);
        let json = copy.extra.get(TRANSLATIONS).map(PropValue::to_json);
        assert_eq!(
            json.as_ref()
                .and_then(|j| j.pointer("/model/tables/0/measures/0/annotations/0/name")),
            Some(&Value::String("Note".into()))
        );
    }

    #[test]
    fn renames_removals_and_moves_follow_in_both_shapes() {
        for mut c in [tmdl_culture(), tmsl_culture()] {
            assert!(c.rename_table("Sales", "Orders"));
            assert!(c.rename_member(TranslationKind::Measure, "Orders", "Sales Amount", "Total"));
            assert!(c.rename_level("Orders", "Calendar", "Year", "Yr"));
            assert_eq!(
                c.caption(&TranslationTarget::level("Orders", "Calendar", "Yr"))
                    .as_deref(),
                Some("Ano")
            );
            assert!(c.move_measure("Orders", "Stores", "Total"));
            assert_eq!(
                c.caption(&TranslationTarget::member(
                    TranslationKind::Measure,
                    "Stores",
                    "Total"
                ))
                .as_deref(),
                Some("Total de Vendas")
            );
            assert!(c.remove_level("Orders", "Calendar", "Yr"));
            assert!(c.remove_member(TranslationKind::Hierarchy, "Orders", "Calendar"));
            assert!(c.remove_table("Stores"));
            assert_eq!(
                captions(&c),
                vec![
                    ("the model".to_owned(), Some("Modelo".to_owned()), None),
                    ("table 'Orders'".to_owned(), Some("Vendas".to_owned()), None),
                ]
            );
        }
    }

    #[test]
    fn tmdl_values_are_quoted_when_needed() {
        let mut c = Culture::default();
        let t = TranslationTarget::table("Sales");
        c.set_translation(
            &t,
            TranslationProperty::Caption,
            Some("\"Quoted\" sales"),
            MemberShape::Tmdl,
            "Model",
        );
        assert_eq!(c.caption(&t).as_deref(), Some("\"Quoted\" sales"));
    }
}
