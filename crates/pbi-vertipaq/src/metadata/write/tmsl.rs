// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
// Source: crates/tmsl/src/read.rs, crates/tmsl/src/write.rs

//! TMSL JSON ↔ the writer's [`SemanticModel`].
//!
//! A property is split into a typed field only when the writer emits it back the same way;
//! everything else stays in `extra` verbatim, so `to_tmsl(from_tmsl(v))` keeps what it does not
//! model. [`to_tmsl`] orders keys the way Desktop's `model.bim` does (`name` first, then
//! ordinal).

use serde_json::{Map, Value};

use super::Error;
use super::model::{
    Annotation, Column, DataType, Measure, NamedExpression, Partition, Properties, Relationship,
    Role, SemanticModel, Table, TablePermission,
};

type Obj = Map<String, Value>;

/// Reads a TMSL `model` object, or a database root object that holds one under `model`.
pub(crate) fn from_tmsl(doc: &Value) -> Result<SemanticModel, Error> {
    let obj = doc
        .as_object()
        .ok_or_else(|| Error::Invalid("the model is not a JSON object".into()))?;
    let (root, model) = match obj.get("model").and_then(Value::as_object) {
        Some(model) => (Some(obj), model),
        None => (None, obj),
    };
    let mut m = Props::new(model);
    let mut out = SemanticModel {
        culture: m.string("culture"),
        description: m.expression("description"),
        tables: m.collection("tables", |o| Some(table(o))),
        relationships: m.collection("relationships", |o| Some(relationship(o))),
        expressions: m.collection("expressions", |o| Some(named_expression(o))),
        roles: m.collection("roles", |o| Some(role(o))),
        annotations: m.annotations(),
        extra: m.extra(),
        ..SemanticModel::default()
    };
    if let Some(root) = root {
        let mut d = Props::new(root);
        d.used.push("model");
        out.name = d.name("name");
        out.compatibility_level = d.take("compatibilityLevel", |v| {
            v.as_u64().and_then(|n| u32::try_from(n).ok())
        });
        out.database_extra = d.extra();
    }
    Ok(out)
}

fn table(o: &Obj) -> Table {
    let mut p = Props::new(o);
    Table {
        name: p.name("name"),
        description: p.expression("description"),
        lineage_tag: p.string("lineageTag"),
        is_hidden: p.flag("isHidden", false),
        columns: p.collection("columns", |o| Some(column(o))),
        measures: p.collection("measures", |o| Some(measure(o))),
        partitions: p.collection("partitions", |o| Some(partition(o))),
        annotations: p.annotations(),
        extra: p.extra(),
    }
}

fn column(o: &Obj) -> Column {
    let mut p = Props::new(o);
    let expression = p.expression("expression");
    // `type: calculated` is implied by an expression; the writer re-derives it.
    if expression.is_some() {
        p.take("type", |v| (v.as_str() == Some("calculated")).then_some(()));
    }
    Column {
        name: p.name("name"),
        data_type: p
            .take("dataType", |v| {
                v.as_str()
                    .map(DataType::from_tmsl)
                    .filter(|t| *t != DataType::Unknown)
            })
            .unwrap_or_default(),
        expression,
        source_column: p.string("sourceColumn"),
        format_string: p.string("formatString"),
        display_folder: p.string("displayFolder"),
        summarize_by: p.string("summarizeBy"),
        sort_by_column: p.string("sortByColumn"),
        data_category: p.string("dataCategory"),
        description: p.expression("description"),
        lineage_tag: p.string("lineageTag"),
        is_hidden: p.flag("isHidden", false),
        annotations: p.annotations(),
        extra: p.extra(),
    }
}

fn measure(o: &Obj) -> Measure {
    let mut p = Props::new(o);
    Measure {
        name: p.name("name"),
        expression: p.required_expression("expression"),
        format_string: p.string("formatString"),
        display_folder: p.string("displayFolder"),
        description: p.expression("description"),
        lineage_tag: p.string("lineageTag"),
        is_hidden: p.flag("isHidden", false),
        annotations: p.annotations(),
        extra: p.extra(),
    }
}

fn partition(o: &Obj) -> Partition {
    let mut p = Props::new(o);
    let name = p.name("name");
    let mode = p.string("mode");
    // Only a non-empty `source` object is split into typed fields; anything else stays verbatim.
    let source = p.take("source", |v| {
        v.as_object().filter(|s| !s.is_empty()).cloned()
    });
    let (source_type, expression, source_extra) = match &source {
        Some(s) => {
            let mut s = Props::new(s);
            let source_type = s.name("type");
            let expression = s.expression("expression");
            (source_type, expression, s.extra())
        }
        None => (String::new(), None, Properties::new()),
    };
    Partition {
        name,
        mode,
        source_type,
        expression,
        extra: p.extra(),
        source_extra,
    }
}

fn relationship(o: &Obj) -> Relationship {
    let mut p = Props::new(o);
    Relationship {
        name: p.name("name"),
        from_table: p.name("fromTable"),
        from_column: p.name("fromColumn"),
        to_table: p.name("toTable"),
        to_column: p.name("toColumn"),
        is_active: p.flag("isActive", true),
        cross_filtering_behavior: p.string("crossFilteringBehavior"),
        from_cardinality: p.string("fromCardinality"),
        to_cardinality: p.string("toCardinality"),
        annotations: p.annotations(),
        extra: p.extra(),
    }
}

fn named_expression(o: &Obj) -> NamedExpression {
    let mut p = Props::new(o);
    NamedExpression {
        name: p.name("name"),
        kind: p.name("kind"),
        expression: p.required_expression("expression"),
        description: p.expression("description"),
        lineage_tag: p.string("lineageTag"),
        annotations: p.annotations(),
        extra: p.extra(),
    }
}

fn role(o: &Obj) -> Role {
    let mut p = Props::new(o);
    Role {
        name: p.name("name"),
        model_permission: p.string("modelPermission"),
        table_permissions: p.collection("tablePermissions", |o| {
            let mut t = Props::new(o);
            Some(TablePermission {
                table: t.name("name"),
                filter_expression: t.expression("filterExpression"),
                extra: t.extra(),
            })
        }),
        annotations: p.annotations(),
        extra: p.extra(),
    }
}

/// TMSL stores expressions as one string or as an array of lines (joined with `\n`).
pub(crate) fn expression_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Array(lines) if !lines.is_empty() => {
            let mut text = String::new();
            for (i, line) in lines.iter().enumerate() {
                if i > 0 {
                    text.push('\n');
                }
                text.push_str(line.as_str()?);
            }
            Some(text)
        }
        _ => None,
    }
}

/// A JSON object being split into typed fields.
struct Props<'a> {
    src: &'a Obj,
    used: Vec<&'static str>,
}

impl<'a> Props<'a> {
    fn new(src: &'a Obj) -> Self {
        Self {
            src,
            used: Vec::new(),
        }
    }

    /// Consumes `key` when `f` accepts its value.
    fn take<T>(&mut self, key: &'static str, f: impl FnOnce(&Value) -> Option<T>) -> Option<T> {
        let value = f(self.src.get(key)?)?;
        self.used.push(key);
        Some(value)
    }

    /// A required string: only a non-empty string is consumed.
    fn name(&mut self, key: &'static str) -> String {
        self.take(key, |v| {
            v.as_str().filter(|s| !s.is_empty()).map(str::to_string)
        })
        .unwrap_or_default()
    }

    fn string(&mut self, key: &'static str) -> Option<String> {
        self.take(key, |v| v.as_str().map(str::to_string))
    }

    fn expression(&mut self, key: &'static str) -> Option<String> {
        self.take(key, expression_text)
    }

    fn required_expression(&mut self, key: &'static str) -> String {
        self.take(key, |v| expression_text(v).filter(|s| !s.is_empty()))
            .unwrap_or_default()
    }

    /// A boolean whose `default` the writer omits; an explicit default stays in `extra`.
    fn flag(&mut self, key: &'static str, default: bool) -> bool {
        self.take(key, |v| v.as_bool().filter(|b| *b != default))
            .unwrap_or(default)
    }

    /// A child collection: consumed only when it is a non-empty array whose every element is an
    /// object that `f` accepts. Otherwise it is kept verbatim in `extra`.
    fn collection<T>(&mut self, key: &'static str, f: impl Fn(&Obj) -> Option<T>) -> Vec<T> {
        self.take(key, |v| {
            let items = v.as_array().filter(|a| !a.is_empty())?;
            items.iter().map(|i| i.as_object().and_then(&f)).collect()
        })
        .unwrap_or_default()
    }

    /// `annotations`: modelled only when every entry is exactly `{name, value}`; a value given
    /// as an array of lines is joined with `\n`.
    fn annotations(&mut self) -> Vec<Annotation> {
        self.collection("annotations", |o| {
            if o.len() != 2 {
                return None;
            }
            Some(Annotation {
                name: o.get("name")?.as_str()?.to_string(),
                value: expression_text(o.get("value")?)?,
            })
        })
    }

    fn extra(self) -> Properties {
        self.src
            .iter()
            .filter(|(k, _)| !self.used.contains(&k.as_str()))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }
}

/// The TMSL `model` object of `m`.
pub(crate) fn to_tmsl(m: &SemanticModel) -> Value {
    let mut model = Out::default();
    model.string("culture", m.culture.as_deref());
    model.string("description", m.description.as_deref());
    model.list("tables", &m.tables, table_json);
    model.list("relationships", &m.relationships, relationship_json);
    model.list("expressions", &m.expressions, named_expression_json);
    model.list("roles", &m.roles, role_json);
    model.list("annotations", &m.annotations, annotation_json);
    model.finish(&m.extra)
}

fn table_json(t: &Table) -> Value {
    let mut o = Out::default();
    o.name("name", &t.name);
    o.string("description", t.description.as_deref());
    o.string("lineageTag", t.lineage_tag.as_deref());
    o.flag("isHidden", t.is_hidden, false);
    o.list("columns", &t.columns, column_json);
    o.list("measures", &t.measures, measure_json);
    o.list("partitions", &t.partitions, partition_json);
    o.list("annotations", &t.annotations, annotation_json);
    o.finish(&t.extra)
}

fn column_json(c: &Column) -> Value {
    let mut o = Out::default();
    o.name("name", &c.name);
    if let Some(data_type) = c.data_type.as_tmsl() {
        o.put("dataType", Value::from(data_type));
    }
    if let Some(expression) = &c.expression {
        o.put("expression", expression_value(expression));
        if !c.extra.contains_key("type") {
            o.put("type", Value::from("calculated"));
        }
    }
    o.string("sourceColumn", c.source_column.as_deref());
    o.string("formatString", c.format_string.as_deref());
    o.string("displayFolder", c.display_folder.as_deref());
    o.string("summarizeBy", c.summarize_by.as_deref());
    o.string("sortByColumn", c.sort_by_column.as_deref());
    o.string("dataCategory", c.data_category.as_deref());
    o.string("description", c.description.as_deref());
    o.string("lineageTag", c.lineage_tag.as_deref());
    o.flag("isHidden", c.is_hidden, false);
    o.list("annotations", &c.annotations, annotation_json);
    o.finish(&c.extra)
}

fn measure_json(m: &Measure) -> Value {
    let mut o = Out::default();
    o.name("name", &m.name);
    o.required_expression("expression", &m.expression);
    o.string("formatString", m.format_string.as_deref());
    o.string("displayFolder", m.display_folder.as_deref());
    o.string("description", m.description.as_deref());
    o.string("lineageTag", m.lineage_tag.as_deref());
    o.flag("isHidden", m.is_hidden, false);
    o.list("annotations", &m.annotations, annotation_json);
    o.finish(&m.extra)
}

fn partition_json(p: &Partition) -> Value {
    let mut source = Out::default();
    source.name("type", &p.source_type);
    if let Some(expression) = &p.expression {
        source.put("expression", expression_value(expression));
    }
    let source = source.finish(&p.source_extra);
    let mut o = Out::default();
    o.name("name", &p.name);
    o.string("mode", p.mode.as_deref());
    if source.as_object().is_some_and(|s| !s.is_empty()) {
        o.put("source", source);
    }
    o.finish(&p.extra)
}

fn relationship_json(r: &Relationship) -> Value {
    let mut o = Out::default();
    o.name("name", &r.name);
    o.name("fromTable", &r.from_table);
    o.name("fromColumn", &r.from_column);
    o.name("toTable", &r.to_table);
    o.name("toColumn", &r.to_column);
    o.flag("isActive", r.is_active, true);
    o.string(
        "crossFilteringBehavior",
        r.cross_filtering_behavior.as_deref(),
    );
    o.string("fromCardinality", r.from_cardinality.as_deref());
    o.string("toCardinality", r.to_cardinality.as_deref());
    o.list("annotations", &r.annotations, annotation_json);
    o.finish(&r.extra)
}

fn named_expression_json(e: &NamedExpression) -> Value {
    let mut o = Out::default();
    o.name("name", &e.name);
    o.name("kind", &e.kind);
    o.required_expression("expression", &e.expression);
    o.string("description", e.description.as_deref());
    o.string("lineageTag", e.lineage_tag.as_deref());
    o.list("annotations", &e.annotations, annotation_json);
    o.finish(&e.extra)
}

fn role_json(r: &Role) -> Value {
    let mut o = Out::default();
    o.name("name", &r.name);
    o.string("modelPermission", r.model_permission.as_deref());
    o.list(
        "tablePermissions",
        &r.table_permissions,
        table_permission_json,
    );
    o.list("annotations", &r.annotations, annotation_json);
    o.finish(&r.extra)
}

fn table_permission_json(t: &TablePermission) -> Value {
    let mut o = Out::default();
    o.name("name", &t.table);
    if let Some(filter) = &t.filter_expression {
        o.put("filterExpression", expression_value(filter));
    }
    o.finish(&t.extra)
}

fn annotation_json(a: &Annotation) -> Value {
    let mut o = Out::default();
    o.put("name", Value::from(a.name.as_str()));
    o.put("value", Value::from(a.value.as_str()));
    o.finish(&Properties::new())
}

/// A multi-line expression as an array of its lines, a one-line one as a string.
fn expression_value(text: &str) -> Value {
    if text.contains('\n') {
        Value::Array(text.split('\n').map(Value::from).collect())
    } else {
        Value::from(text)
    }
}

/// An object under construction: typed properties first, then `finish` merges `extra` and
/// orders the keys.
#[derive(Default)]
struct Out(Vec<(String, Value)>);

impl Out {
    fn put(&mut self, key: &str, value: Value) {
        self.0.push((key.to_string(), value));
    }

    fn name(&mut self, key: &str, value: &str) {
        if !value.is_empty() {
            self.put(key, Value::from(value));
        }
    }

    fn string(&mut self, key: &str, value: Option<&str>) {
        if let Some(value) = value {
            self.put(key, Value::from(value));
        }
    }

    fn required_expression(&mut self, key: &str, value: &str) {
        if !value.is_empty() {
            self.put(key, expression_value(value));
        }
    }

    fn flag(&mut self, key: &str, value: bool, default: bool) {
        if value != default {
            self.put(key, Value::Bool(value));
        }
    }

    fn list<T>(&mut self, key: &str, items: &[T], f: fn(&T) -> Value) {
        if !items.is_empty() {
            self.put(key, Value::Array(items.iter().map(f).collect()));
        }
    }

    /// Adds the `extra` properties a typed field did not already write, then orders keys
    /// `name` first and the rest ordinally, at every depth.
    fn finish(mut self, extra: &Properties) -> Value {
        for (key, value) in extra {
            if !self.0.iter().any(|(k, _)| k == key) {
                let mut value = value.clone();
                sort_keys(&mut value, 0);
                self.0.push((key.clone(), value));
            }
        }
        sort_entries(&mut self.0);
        Value::Object(self.0.into_iter().collect::<Map<String, Value>>())
    }
}

/// Deeper objects than this keep their key order (bounded recursion on hostile input).
const MAX_SORT_DEPTH: usize = 64;

fn sort_entries(entries: &mut [(String, Value)]) {
    entries.sort_by(|(a, _), (b, _)| (a != "name").cmp(&(b != "name")).then_with(|| a.cmp(b)));
}

fn sort_keys(v: &mut Value, depth: usize) {
    if depth > MAX_SORT_DEPTH {
        return;
    }
    match v {
        Value::Object(m) => {
            let mut entries: Vec<(String, Value)> = std::mem::take(m).into_iter().collect();
            for (_, child) in &mut entries {
                sort_keys(child, depth.saturating_add(1));
            }
            sort_entries(&mut entries);
            m.extend(entries);
        }
        Value::Array(items) => {
            for item in items {
                sort_keys(item, depth.saturating_add(1));
            }
        }
        _ => {}
    }
}
