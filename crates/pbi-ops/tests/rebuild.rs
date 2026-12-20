//! M10 acceptance (docs/DESKTOP-PLAN.md, "M10: Modeling core", criteria 1
//! and 2): the measures, calculated columns, calculated tables, hierarchies
//! and relationships of the Acme Outfitters example are deleted and saved,
//! then rebuilt on the reopened project through registry commands only. The
//! rebuilt model equals the committed one, every value of `expected.json`
//! that follows from the model comes back ([`assert_expected_values`]), and
//! the saved project is byte-identical to the committed one
//! with the example's identifiers injected (ADR-0014), except for the
//! deviations listed in [`MODEL_DEVIATIONS`] and [`TMDL_DEVIATIONS`]: what
//! the example's generator writes differently from what the commands (and
//! Power BI Desktop) write.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use common::{ACME, BLOB_MAP, Runner, copy_dir, expected, fixture, tmp_dir};
use pbi_model::{Column, ColumnKind, Culture, Model, Table, TableKind, TranslationKind};
use pbi_session::{IdentifierGenerator, SessionOptions};
use pretty_assertions::assert_eq;
use serde_json::{Map, Value, json};

const DEF: &str = "AcmeOutfitters.SemanticModel/definition";

/// The `model.column.update`s the rebuild needs, in order: what
/// `model.table.create` cannot set on a calculated table's columns, and what
/// `model.column.create` cannot set on a calculated column (summarize by).
/// Any other update would mean a create lost a property it was given.
const COLUMN_UPDATES: &[&str] = &[
    "Date[Date]: formatString",
    "Date[Year]: formatString, summarizeBy",
    "Date[Month Number]: formatString, isHidden, summarizeBy",
    "Date[Month]: sortByColumn",
    "Date[Month Start]: formatString",
    "Orders[Days To Ship]: summarizeBy",
    "Products Never Sold[List Price]: formatString, summarizeBy",
];

/// The `model.measure.update`s the rebuild needs, in order: what
/// `model.measure.create` cannot set, a dynamic format string and a currency
/// chosen with Desktop's Format controls (then the example's format string,
/// which the preset writes differently; [`Rebuild::measures`]).
const MEASURE_UPDATES: &[&str] = &[
    "Orders[Total Sales]: format",
    "Orders[Total Sales]: formatString",
    "Orders[Total Cost]: format",
    "Orders[Total Cost]: formatString",
    "Orders[Gross Margin]: format",
    "Orders[Gross Margin]: formatString",
    "Orders[Sales (Scaled)]: formatStringDefinition",
    "Targets[Target]: format",
    "Targets[Target]: formatString",
    "Returns[Refunds]: format",
    "Returns[Refunds]: formatString",
];

/// Differences between the rebuilt and the committed model, applied to the
/// committed model before the comparison. Each must change it: a deviation
/// that no longer applies fails the test, so the list only shrinks.
const MODEL_DEVIATIONS: &[&str] = &[
    "table order: model.table.create appends a table, as Power BI Desktop does; the example \
     lists Date before 'Time Calc' and 'Products Never Sold' before 'Last Refreshed'",
    "calculated-table columns: model.table.create marks their inferred data types \
     (isDataTypeInferred), as GT-4 records Desktop doing; the example's generator leaves it out",
    "summarizeBy none on numeric columns (Date[Year], Date[Month Number], 'Products Never \
     Sold'[List Price], Orders[Days To Ship]): Desktop defaults them to sum, so setting none is \
     the user's choice (SummarizationSetBy = User); the example's generator writes Automatic",
];

/// The TMDL counterpart of [`MODEL_DEVIATIONS`], plus one the model does not
/// record (an explicit default value): `(file, committed text, rebuilt text,
/// occurrences)`; each committed text must occur exactly `occurrences`
/// times. Everything else, including every lineage tag, relationship name,
/// property and object order inside each file, is byte-identical.
const TMDL_DEVIATIONS: &[(&str, &str, &str, usize)] = &[
    // Model deviation 0: created tables are appended.
    (
        "model.tmdl",
        "ref table 'Web Sessions'\nref table Date\nref table 'Time Calc'\n\
         ref table 'Products Never Sold'\nref table 'Last Refreshed'\n",
        "ref table 'Web Sessions'\nref table 'Time Calc'\nref table 'Last Refreshed'\n\
         ref table Date\nref table 'Products Never Sold'\n",
        1,
    ),
    // The example's generator spells out the default `toCardinality: one`
    // of the one-to-one relationship; the writer omits default values of a
    // new object (pbi-tmdl `canonical_writer_reproduces_the_fixture`).
    (
        "relationships.tmdl",
        "\tfromCardinality: one\n\ttoCardinality: one\n",
        "\tfromCardinality: one\n",
        1,
    ),
    // Model deviation 1: isDataTypeInferred (GT-4,
    // reference/groundtruth/gt4/deviations.json).
    (
        "tables/Date.tmdl",
        "\t\tisNameInferred\n\t\tsourceColumn:",
        "\t\tisNameInferred\n\t\tisDataTypeInferred\n\t\tsourceColumn:",
        7,
    ),
    (
        "tables/Products Never Sold.tmdl",
        "\t\tisNameInferred\n\t\tsourceColumn:",
        "\t\tisNameInferred\n\t\tisDataTypeInferred\n\t\tsourceColumn:",
        4,
    ),
    // Model deviation 2: SummarizationSetBy = User.
    (
        "tables/Date.tmdl",
        "sourceColumn: [Year]\n\n\t\tannotation SummarizationSetBy = Automatic\n",
        "sourceColumn: [Year]\n\n\t\tannotation SummarizationSetBy = User\n",
        1,
    ),
    (
        "tables/Date.tmdl",
        "sourceColumn: [Month Number]\n\n\t\tannotation SummarizationSetBy = Automatic\n",
        "sourceColumn: [Month Number]\n\n\t\tannotation SummarizationSetBy = User\n",
        1,
    ),
    (
        "tables/Products Never Sold.tmdl",
        "sourceColumn: [List Price]\n\n\t\tannotation SummarizationSetBy = Automatic\n",
        "sourceColumn: [List Price]\n\n\t\tannotation SummarizationSetBy = User\n",
        1,
    ),
    (
        "tables/Orders.tmdl",
        "lineageTag: 0808305d-c680-58b1-9809-133d7cb4ddbf\n\t\tsummarizeBy: none\n\n\
         \t\tannotation SummarizationSetBy = Automatic\n",
        "lineageTag: 0808305d-c680-58b1-9809-133d7cb4ddbf\n\t\tsummarizeBy: none\n\n\
         \t\tannotation SummarizationSetBy = User\n",
        1,
    ),
];

/// Hands out the identifiers the test queues, in the order a command draws
/// them, so recreated objects get the example's lineage tags and
/// relationship names (ADR-0014: identifiers are injectable).
#[derive(Debug, Default)]
struct ScriptedIds {
    queue: Mutex<VecDeque<String>>,
    unexpected: AtomicUsize,
}

impl IdentifierGenerator for ScriptedIds {
    fn lineage_tag(&self) -> String {
        self.queue.lock().unwrap().pop_front().unwrap_or_else(|| {
            let n = self.unexpected.fetch_add(1, Ordering::Relaxed);
            format!("00000000-0000-4000-8000-{n:012x}")
        })
    }
}

/// Every file of the project, by path relative to `root` (`/`-separated).
fn files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let rel = path.strip_prefix(root).unwrap().to_string_lossy();
                out.insert(rel.replace('\\', "/"), fs::read(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

fn measure<'a>(out: &'a Value, name: &str) -> &'a Value {
    out["measures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == name)
        .unwrap_or_else(|| panic!("no measure {name}"))
}

fn table<'a>(tables: &'a Value, name: &str) -> &'a Value {
    tables
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == name)
        .unwrap_or_else(|| panic!("no table {name} in {tables}"))
}

fn model(r: &Runner, doc: &str) -> Model {
    r.ws.get(doc)
        .unwrap()
        .session()
        .document()
        .model
        .clone()
        .unwrap()
}

/// The JSON of a model without what a rebuild cannot keep: object ids
/// (numbered per session) and source positions.
fn comparable(model: &Model) -> Value {
    fn strip(v: &mut Value) {
        match v {
            Value::Object(o) => {
                o.remove("origin");
                if o.get("id").is_some_and(Value::is_number) {
                    o.remove("id");
                }
                o.values_mut().for_each(strip);
            }
            Value::Array(a) => a.iter_mut().for_each(strip),
            _ => {}
        }
    }
    let mut v = serde_json::to_value(model).unwrap();
    strip(&mut v);
    v
}

/// Calculated tables are rebuilt; the date table first (relationships use
/// it), the others after the measures.
fn is_rebuilt_table(t: &Table) -> bool {
    t.kind() == TableKind::CalculatedTable
}

fn is_calculated_column(c: &Column) -> bool {
    matches!(c.kind, ColumnKind::Calculated { .. })
}

/// What the test deletes, as `(kind, table, name)` lines.
fn rebuilt_objects(model: &Model) -> Vec<String> {
    let mut out = Vec::new();
    for t in &model.tables {
        if is_rebuilt_table(t) {
            out.push(format!("table {}", t.name));
            continue;
        }
        out.extend(
            t.measures
                .iter()
                .map(|m| format!("measure {}[{}]", t.name, m.name)),
        );
        out.extend(
            t.columns
                .iter()
                .filter(|c| is_calculated_column(c))
                .map(|c| format!("column {}[{}]", t.name, c.name)),
        );
        out.extend(
            t.hierarchies
                .iter()
                .map(|h| format!("hierarchy {}[{}]", t.name, h.name)),
        );
    }
    out.extend(model.relationships.iter().map(|r| {
        format!(
            "relationship {}[{}] -> {}[{}]",
            r.from.table, r.from.column, r.to.table, r.to.column
        )
    }));
    out
}

/// Deletes the example's DAX objects and relationships through the
/// registry: hierarchies, relationships, measures, calculated columns (last
/// first), calculated tables.
async fn strip(r: &Runner, doc: &str, committed: &Model) {
    let run = |id: &'static str, params: Value| async move {
        let out = r.run(id, params).await;
        assert_eq!(out["changed"], true, "{id}: {out}");
    };
    for t in &committed.tables {
        for h in &t.hierarchies {
            run(
                "model.hierarchy.delete",
                json!({"docId": doc, "table": t.name, "hierarchy": h.name}),
            )
            .await;
        }
    }
    for rel in &committed.relationships {
        run(
            "model.relationship.delete",
            json!({"docId": doc, "name": rel.name}),
        )
        .await;
    }
    for t in committed.tables.iter().filter(|t| !is_rebuilt_table(t)) {
        for m in &t.measures {
            run(
                "model.measure.delete",
                json!({"docId": doc, "table": t.name, "measure": m.name}),
            )
            .await;
        }
        for c in t.columns.iter().rev().filter(|c| is_calculated_column(c)) {
            run(
                "model.column.delete",
                json!({"docId": doc, "table": t.name, "column": c.name}),
            )
            .await;
        }
    }
    for t in committed
        .tables
        .iter()
        .rev()
        .filter(|t| is_rebuilt_table(t))
    {
        run("model.table.delete", json!({"docId": doc, "table": t.name})).await;
    }
}

/// Runs registry commands on the rebuilt document, each with the
/// identifiers it draws queued.
struct Rebuild<'a> {
    r: &'a Runner,
    ids: &'a ScriptedIds,
    doc: &'a str,
    /// The commands run, by id.
    commands: BTreeMap<String, usize>,
    /// The `model.column.update`s run: `Table[Column]: properties`.
    updates: Vec<String>,
    /// The `model.measure.update`s run: `Table[Measure]: properties`.
    measure_updates: Vec<String>,
}

impl Rebuild<'_> {
    async fn run(&mut self, command: &str, mut params: Value, ids: Vec<&Option<String>>) -> Value {
        params["docId"] = json!(self.doc);
        self.ids.queue.lock().unwrap().extend(
            ids.into_iter()
                .map(|t| t.clone().expect("the example's objects have lineage tags")),
        );
        let out = self.r.run(command, params.clone()).await;
        let left: Vec<String> = self.ids.queue.lock().unwrap().drain(..).collect();
        assert!(
            left.is_empty(),
            "{command} {params} left {left:?} unused: {out}"
        );
        assert_eq!(
            self.ids.unexpected.load(Ordering::Relaxed),
            0,
            "{command} {params} drew an identifier the test did not queue"
        );
        *self.commands.entry(command.to_owned()).or_default() += 1;
        out
    }

    /// `model.column.update` of what differs between the column as it is and
    /// the committed one, if anything does. A column `created` through
    /// `model.column.create` was given its formula, data type, format
    /// string, display folder, description and visibility there: those must
    /// match already, and only what the create cannot set (key, summarize
    /// by, sort by) is updated.
    async fn column_properties(&mut self, table: &str, target: &Column, created: bool) {
        let current = model(self.r, self.doc)
            .column(table, &target.name)
            .cloned()
            .unwrap_or_else(|| panic!("no column {table}[{}] after its create", target.name));
        if created {
            assert_eq!(
                (target.expression(), &target.data_type),
                (current.expression(), &current.data_type),
                "{table}[{}]: model.column.create did not keep its formula and data type",
                target.name
            );
        }
        let mut p = Map::new();
        let given = [
            (
                "formatString",
                json!(target.format_string),
                json!(current.format_string),
            ),
            (
                "displayFolder",
                json!(target.display_folder),
                json!(current.display_folder),
            ),
            (
                "description",
                json!(target.description),
                json!(current.description),
            ),
            (
                "isHidden",
                json!(target.is_hidden),
                json!(current.is_hidden),
            ),
        ];
        for (key, want, have) in given {
            if want == have {
                continue;
            }
            assert!(
                !created,
                "{table}[{}]: model.column.create was given {key} {want}, the column has {have}",
                target.name
            );
            p.insert(key.into(), if want.is_null() { json!("") } else { want });
        }
        if target.is_key != current.is_key {
            p.insert("isKey".into(), json!(target.is_key));
        }
        if target.summarize_by != current.summarize_by {
            p.insert(
                "summarizeBy".into(),
                serde_json::to_value(&target.summarize_by).unwrap(),
            );
        }
        if target.sort_by_column != current.sort_by_column {
            p.insert("sortByColumn".into(), json!(target.sort_by_column));
        }
        assert_eq!(
            target.data_category, current.data_category,
            "{table}[{}]: data categories are not rebuilt by this test",
            target.name
        );
        if !p.is_empty() {
            let keys: Vec<&str> = p.keys().map(String::as_str).collect();
            self.updates
                .push(format!("{table}[{}]: {}", target.name, keys.join(", ")));
            p.insert("table".into(), json!(table));
            p.insert("column".into(), json!(target.name));
            self.run("model.column.update", Value::Object(p), vec![])
                .await;
        }
    }

    async fn calculated_table(&mut self, t: &Table) {
        let mut ids = vec![&t.lineage_tag];
        ids.extend(
            t.columns
                .iter()
                .filter(|c| !is_calculated_column(c))
                .map(|c| &c.lineage_tag),
        );
        self.run(
            "model.table.create",
            json!({
                "name": t.name,
                "expression": t.calculated_expression().unwrap(),
                "description": t.description,
                "isHidden": t.is_hidden,
            }),
            ids,
        )
        .await;
        if t.is_date_table() {
            let key = t.columns.iter().find(|c| c.is_key).unwrap();
            self.run(
                "model.table.markAsDate",
                json!({"table": t.name, "dateColumn": key.name}),
                vec![],
            )
            .await;
        }
        for c in t.columns.iter().filter(|c| !is_calculated_column(c)) {
            self.column_properties(&t.name, c, false).await;
        }
    }

    async fn calculated_columns(&mut self, t: &Table) {
        for c in t.columns.iter().filter(|c| is_calculated_column(c)) {
            self.run(
                "model.column.create",
                json!({
                    "table": t.name,
                    "name": c.name,
                    "expression": c.expression().unwrap(),
                    "dataType": c.data_type,
                    "formatString": c.format_string,
                    "displayFolder": c.display_folder,
                    "description": c.description,
                    "isHidden": c.is_hidden,
                }),
                vec![&c.lineage_tag],
            )
            .await;
            self.column_properties(&t.name, c, true).await;
        }
    }

    /// Creates each measure, then sets what `model.measure.create` cannot:
    /// a dynamic format string, and a currency chosen with Desktop's Format
    /// controls (its `PBI_FormatHint` annotation).
    async fn measures(&mut self, t: &Table) {
        for m in &t.measures {
            self.run(
                "model.measure.create",
                json!({
                    "table": t.name,
                    "name": m.name,
                    "expression": m.expression,
                    "formatString": m.format_string,
                    "displayFolder": m.display_folder,
                    "description": m.description,
                    "isHidden": m.is_hidden,
                }),
                vec![&m.lineage_tag],
            )
            .await;
            if let Some(definition) = m.format_string_definition() {
                self.update_measure(t, m, json!({"formatStringDefinition": definition}))
                    .await;
            }
            if let Some(hint) = pbi_model::props::find_annotation(&m.annotations, "PBI_FormatHint")
            {
                // The controls as Desktop reads the example's format back.
                let controls = self
                    .r
                    .run(
                        "model.format.describe",
                        json!({"formatString": m.format_string, "formatHint": hint}),
                    )
                    .await;
                assert_eq!(controls["formatHint"], hint, "{}: {controls}", m.name);
                let format = json!({
                    "kind": controls["kind"],
                    "decimals": controls["decimals"],
                    "thousands": controls["thousands"],
                    "currency": controls["currency"],
                });
                self.update_measure(t, m, json!({"format": format})).await;
                // The preset writes Desktop's three-section currency string
                // (`\$#,0.00;(\$#,0.00);\$#,0.00`); the example has the
                // one-section form, typed in as a static format string,
                // which keeps the hint.
                self.update_measure(t, m, json!({"formatString": m.format_string}))
                    .await;
            }
        }
    }

    /// A `model.measure.update` that changes the measure.
    async fn update_measure(&mut self, t: &Table, m: &pbi_model::Measure, mut params: Value) {
        let keys: Vec<String> = params.as_object().unwrap().keys().cloned().collect();
        self.measure_updates
            .push(format!("{}[{}]: {}", t.name, m.name, keys.join(", ")));
        params["table"] = json!(t.name);
        params["measure"] = json!(m.name);
        let out = self.run("model.measure.update", params, vec![]).await;
        assert_eq!(out["changed"], true, "{}[{}]: {out}", t.name, m.name);
    }

    async fn hierarchies(&mut self, t: &Table) {
        for h in &t.hierarchies {
            let mut ids: Vec<_> = h.levels.iter().map(|l| &l.lineage_tag).collect();
            ids.push(&h.lineage_tag);
            let levels: Vec<Value> = h
                .levels
                .iter()
                .map(|l| json!({"column": l.column, "name": l.name}))
                .collect();
            self.run(
                "model.hierarchy.create",
                json!({
                    "table": t.name,
                    "name": h.name,
                    "levels": levels,
                    "displayFolder": h.display_folder,
                    "description": h.description,
                    "isHidden": h.is_hidden,
                }),
                ids,
            )
            .await;
        }
    }

    /// Rebuilds in the order a modeler works: the date table, the
    /// relationships, calculated columns, measures, the other calculated
    /// tables (they read the relationships), hierarchies.
    async fn all(&mut self, committed: &Model) {
        let (dates, others): (Vec<&Table>, Vec<&Table>) = committed
            .tables
            .iter()
            .filter(|t| is_rebuilt_table(t))
            .partition(|t| t.is_date_table());
        for t in &dates {
            self.calculated_table(t).await;
        }
        for rel in &committed.relationships {
            let name = Some(rel.name.clone());
            let out = self
                .run(
                    "model.relationship.create",
                    json!({
                        "from": {"table": rel.from.table, "column": rel.from.column},
                        "to": {"table": rel.to.table, "column": rel.to.column},
                        "fromCardinality": rel.from_cardinality.as_str(),
                        "toCardinality": rel.to_cardinality.as_str(),
                        "crossFilteringBehavior": rel.cross_filtering_behavior.as_str(),
                        "securityFilteringBehavior": rel.security_filtering_behavior.as_str(),
                        "isActive": rel.is_active,
                    }),
                    vec![&name],
                )
                .await;
            let warnings = out["warnings"].as_array().unwrap();
            if out["fromCardinality"] == "many" && out["toCardinality"] == "many" {
                assert!(
                    warnings.len() == 1 && warnings[0].as_str().unwrap().starts_with("ENG003"),
                    "only the many-to-many note: {out}"
                );
            } else {
                assert!(warnings.is_empty(), "{out}");
            }
        }
        let early = |t: &&Table| !others.iter().any(|o| o.name == t.name);
        for t in committed.tables.iter().filter(early) {
            self.calculated_columns(t).await;
        }
        for t in committed.tables.iter().filter(early) {
            self.measures(t).await;
        }
        for t in &others {
            self.calculated_table(t).await;
            self.calculated_columns(t).await;
            self.measures(t).await;
        }
        for t in &committed.tables {
            self.hierarchies(t).await;
        }
        self.translations(committed).await;
    }

    /// `model.translation.set` of each committed caption the deletes
    /// removed with its object (the example translates captions only).
    async fn translations(&mut self, committed: &Model) {
        for culture in &committed.cultures {
            let have = model(self.r, self.doc)
                .culture(&culture.name)
                .map(Culture::translations)
                .unwrap_or_default();
            for t in culture.translations() {
                assert!(
                    t.description.is_none() && t.display_folder.is_none(),
                    "{t:?}"
                );
                if have.contains(&t) {
                    continue;
                }
                let mut params = json!({"culture": culture.name, "caption": t.caption});
                let target = &t.target;
                match target.kind {
                    TranslationKind::Table => params["table"] = json!(target.name),
                    TranslationKind::Column => {
                        params["table"] = json!(target.table);
                        params["column"] = json!(target.name);
                    }
                    TranslationKind::Measure => {
                        params["table"] = json!(target.table);
                        params["measure"] = json!(target.name);
                    }
                    kind => panic!("no {kind:?} translation in the example"),
                }
                self.run("model.translation.set", params, vec![]).await;
            }
        }
    }
}

/// The committed model with [`MODEL_DEVIATIONS`] applied, in order.
fn expected_model(committed: &Model, rebuilt_tables: &[String]) -> Model {
    let mut m = committed.clone();
    let changed = |what: &str, before: &Model, after: &Model| {
        assert!(
            comparable(before) != comparable(after),
            "the deviation no longer applies, delete it: {what}"
        );
    };
    let deviation = |i: usize| MODEL_DEVIATIONS[i];

    let before = m.clone();
    for name in rebuilt_tables {
        let at = m.table_index(name).unwrap();
        let t = m.tables.remove(at);
        m.tables.push(t);
    }
    changed(deviation(0), &before, &m);

    let before = m.clone();
    for t in m.tables.iter_mut().filter(|t| is_rebuilt_table(t)) {
        for c in &mut t.columns {
            if matches!(c.kind, ColumnKind::CalculatedTableColumn { .. }) {
                c.is_data_type_inferred = true;
            }
        }
    }
    changed(deviation(1), &before, &m);

    let before = m.clone();
    for (table, column) in [
        ("Date", "Year"),
        ("Date", "Month Number"),
        ("Products Never Sold", "List Price"),
        ("Orders", "Days To Ship"),
    ] {
        let c = m.table_mut(table).unwrap().column_mut(column).unwrap();
        assert!(c.data_type.is_numeric(), "{table}[{column}]");
        for a in &mut c.annotations {
            if a.name == "SummarizationSetBy" {
                a.value = "User".to_owned();
            }
        }
    }
    changed(deviation(2), &before, &m);
    m
}

/// The committed file with [`TMDL_DEVIATIONS`] applied.
fn expected_file(path: &str, committed: &[u8]) -> Vec<u8> {
    let mut text = String::from_utf8(committed.to_vec()).unwrap();
    for (file, from, to, count) in TMDL_DEVIATIONS {
        if path == format!("{DEF}/{file}") {
            assert_eq!(
                text.matches(from).count(),
                *count,
                "{file}: the deviation no longer applies, delete it: {from:?}"
            );
            text = text.replace(from, to);
        }
    }
    text.into_bytes()
}

/// The texts of the SVG group whose `data-hit` is `hit` (a visual).
fn group_texts(svg: &str, hit: &str) -> Vec<String> {
    let Some(at) = svg.find(&format!("data-hit=\"{hit}\"")) else {
        return Vec::new();
    };
    let start = svg[..at].rfind("<g").unwrap();
    let (mut depth, mut i, mut out) = (0usize, start, Vec::new());
    while i < svg.len() {
        let rest = &svg[i..];
        if rest.starts_with("<g ") || rest.starts_with("<g>") {
            depth += 1;
        } else if rest.starts_with("</g>") {
            depth -= 1;
            if depth == 0 {
                break;
            }
        } else if rest.starts_with("<text") {
            let open = rest.find('>').unwrap();
            let close = rest.find("</text>").unwrap();
            out.push(rest[open + 1..close].replace("&amp;", "&"));
        }
        i += rest.chars().next().unwrap().len_utf8();
    }
    out
}

/// The `formatted` of an expected value as `measures.values` displays it
/// (empty for BLANK, which `expected.json` writes as "(Blank)").
fn display<'a>(value: &Value, formatted: &'a str) -> &'a str {
    if value.is_null() { "" } else { formatted }
}

/// Every value of `expected.json` that follows from the model: the measures
/// without filters and under each report's filters (the unrelated report
/// filter's included), every card of every page (the calculation group's
/// items on Time Intelligence among them), each role's visible rows and
/// measures under "View as", and the drill steps over the rebuilt Calendar
/// hierarchy. The report-only cases (bookmarks, drillthrough, the
/// report-page tooltip) replay report state over these same measures: the
/// e2e tests check them on the committed example.
async fn assert_expected_values(r: &Runner, doc: &str, exp: &common::Expected) {
    let all = r.run("measures.values", json!({"docId": doc})).await;
    assert_eq!(all["ok"], true, "{all}");
    for (name, _, formatted) in exp.measures() {
        assert_eq!(measure(&all, name)["formatted"], formatted, "{name}");
    }

    let mut cards = 0;
    for report in exp.0["reports"].as_array().unwrap() {
        let name = report["report"].as_str().unwrap();
        let values = r
            .run("measures.values", json!({"docId": doc, "report": name}))
            .await;
        for (m, value, formatted) in exp.report_measures(name) {
            assert_eq!(
                measure(&values, m)["display"],
                display(value, formatted),
                "{name}: {m}"
            );
        }
        for page in report["pages"].as_array().unwrap() {
            let page_name = page["page"].as_str().unwrap();
            let rendered = r
                .run(
                    "canvas.render",
                    json!({"docId": doc, "report": name, "page": page_name}),
                )
                .await;
            let svg = rendered["svg"].as_str().unwrap();
            for card in page["cards"].as_array().unwrap() {
                let m = card["measure"].as_str().unwrap();
                let want = card["formatted"].as_str().unwrap();
                let texts =
                    group_texts(svg, &format!("{}|visual", card["visual"].as_str().unwrap()));
                assert!(
                    texts.iter().any(|t| t == want),
                    "{name} / {page_name} / {m}: {want} in {texts:?}"
                );
                cards += 1;
            }
        }
    }
    assert_eq!(cards, 39, "every card of expected.json");

    for case in exp.0["rls"].as_array().unwrap() {
        let mut params = json!({"docId": doc, "roles": case["roles"]});
        if let Some(user) = case["userName"].as_str() {
            params["userName"] = json!(user);
        }
        let out = r.run("security.viewAs", params).await;
        assert_eq!(out["viewAs"]["active"], true, "{case}");
        for (name, rows) in case["visibleRows"].as_object().unwrap() {
            assert_eq!(&table(&out["tables"], name)["rows"], rows, "{case}: {name}");
        }
        let values = r.run("measures.values", json!({"docId": doc})).await;
        for (name, want) in case["measures"].as_object().unwrap() {
            let want = display(&want["value"], want["formatted"].as_str().unwrap());
            assert_eq!(measure(&values, name)["display"], want, "{case}: {name}");
        }
    }
    let off = r
        .run("security.viewAs", json!({"docId": doc, "roles": []}))
        .await;
    assert_eq!(off["viewAs"]["active"], false);

    assert_drill(r, doc, exp).await;
}

/// The drill case of `expected.json`: the levels, path and categories of
/// each step, and the KPI cards the drilled chart filters.
async fn assert_drill(r: &Runner, doc: &str, exp: &common::Expected) {
    let want = &exp.0["drill"][0];
    let at = |extra: Value| {
        let mut body = json!({"docId": doc, "report": want["report"], "page": want["pageId"]});
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        body
    };
    let chart = want["visual"].as_str().unwrap();
    let check = |page: &Value, step: &Value, path: &Value, label: &str| {
        let visual = page["visuals"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["name"] == chart)
            .unwrap();
        let drill = &visual["drill"];
        assert_eq!(drill["levels"], want["levels"], "{label}");
        assert_eq!(
            (&drill["first"], &drill["last"], &drill["path"]),
            (&step["first"], &step["last"], path),
            "{label}"
        );
        let svg = page["svg"].as_str().unwrap();
        let texts = group_texts(svg, &format!("{chart}|visual"));
        for c in step["categories"].as_array().unwrap() {
            assert!(texts.iter().any(|t| t == c), "{label}: no {c} in {texts:?}");
        }
        for card in step["cards"].as_array().into_iter().flatten() {
            let texts = group_texts(svg, &format!("{}|visual", card["visual"].as_str().unwrap()));
            let text = &card["formatted"];
            assert!(
                texts.iter().any(|t| t == text),
                "{label}: no {text} in {texts:?}"
            );
        }
    };

    let mut page = r.run("canvas.render", at(json!({}))).await;
    check(&page, want, &json!([]), "saved");
    for step in want["steps"].as_array().unwrap() {
        let action = step["action"].as_str().unwrap();
        let mut body = json!({"visual": chart, "action": action});
        if let Some(point) = step.get("point").and_then(Value::as_object) {
            let value = point.values().next().unwrap();
            let text = value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned);
            let mut hit = None;
            for region in page["hitRegions"].as_array().unwrap() {
                let id = region["id"].as_str().unwrap();
                if !id.starts_with(&format!("{chart}|dataPoint|")) {
                    continue;
                }
                let tip = r.run("canvas.tooltip", at(json!({"hitId": id}))).await;
                if tip["lines"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|l| l["value"] == text.as_str())
                {
                    hit = Some(id.to_owned());
                    break;
                }
            }
            body["hitId"] = json!(hit.unwrap_or_else(|| panic!("no {text} point")));
        }
        page = r.run("canvas.drill", at(body)).await;
        let label = format!("{action} {}", step.get("point").unwrap_or(&Value::Null));
        check(&page, step, &step["path"], &label);
    }
    r.run("canvas.reset", at(json!({}))).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn acme_model_rebuilds_through_registry_commands() {
    let (Some(acme), Some(map), Some(exp)) = (fixture(ACME), fixture(BLOB_MAP), expected()) else {
        return;
    };
    let dir = tmp_dir("rebuild-");
    copy_dir(&acme, dir.path());
    let pbip = dir.path().join("AcmeOutfitters.pbip");
    let committed_files = files(dir.path());

    // The committed model: what to delete, then what to rebuild.
    let reader = Runner::new();
    let source = reader
        .open(json!({"path": pbip, "autoRefresh": false}))
        .await;
    let committed = model(&reader, &source);
    let objects = rebuilt_objects(&committed);
    assert_eq!(
        objects.len(),
        2 + 32 + 10 + 2 + 8,
        "two calculated tables, then 32 measures, 10 calculated columns, 2 hierarchies and 8 \
         relationships outside them: {objects:#?}"
    );
    let rebuilt_tables: Vec<String> = committed
        .tables
        .iter()
        .filter(|t| is_rebuilt_table(t))
        .map(|t| t.name.clone())
        .collect();
    assert_eq!(rebuilt_tables, ["Date", "Products Never Sold"]);

    // Strip and save.
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    strip(&r, &doc, &committed).await;
    r.run("doc.save", json!({"docId": doc})).await;
    let stripped = Runner::new();
    let doc = stripped
        .open(json!({"path": pbip, "autoRefresh": false}))
        .await;
    assert_eq!(
        rebuilt_objects(&model(&stripped, &doc)),
        Vec::<String>::new()
    );

    // Reopen with the example's identifiers queued per command, load the
    // data and rebuild. The open hook applies to opens without a `blobMap`
    // parameter, so the blob map is the workspace default.
    let ids = Arc::new(ScriptedIds::default());
    let r = Runner::new();
    r.ws.set_default_blob_map(Some(&map)).unwrap();
    let hook_ids = Arc::clone(&ids);
    r.ws.set_open_hook(Some(Arc::new(move |o: &mut SessionOptions| {
        o.identifiers = Some(hook_ids.clone() as Arc<dyn IdentifierGenerator>);
    })));
    let doc = r
        .open(json!({"path": pbip, "source": "query", "autoRefresh": false}))
        .await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    // Auto date/time (M10.9) is off in the example, so the rebuilt date
    // columns get no local date tables (criterion 1 would show them).
    let auto = r.run("model.autoDateTime.get", json!({"docId": doc})).await;
    assert_eq!(auto["enabled"], false, "{auto}");
    let mut rebuild = Rebuild {
        r: &r,
        ids: &ids,
        doc: &doc,
        commands: BTreeMap::new(),
        updates: Vec::new(),
        measure_updates: Vec::new(),
    };
    rebuild.all(&committed).await;
    println!("rebuilt with registry commands {:?}", rebuild.commands);
    // One create per object (the calculated tables hold one more calculated
    // column, measure and hierarchy than the 10, 32 and 2 outside them),
    // marking the date table, a property update only for what the creates
    // cannot set, and the 11 de-DE captions the deletes removed with their
    // measures and the date table: 87 commands, no fix-ups.
    assert_eq!(rebuild.updates, COLUMN_UPDATES);
    assert_eq!(rebuild.measure_updates, MEASURE_UPDATES);
    let counts: Vec<(&str, usize)> = rebuild
        .commands
        .iter()
        .map(|(id, n)| (id.as_str(), *n))
        .collect();
    assert_eq!(
        counts,
        [
            ("model.column.create", 11),
            ("model.column.update", COLUMN_UPDATES.len()),
            ("model.hierarchy.create", 3),
            ("model.measure.create", 33),
            ("model.measure.update", MEASURE_UPDATES.len()),
            ("model.relationship.create", 8),
            ("model.table.create", 2),
            ("model.table.markAsDate", 1),
            ("model.translation.set", 11),
        ]
    );
    assert_eq!(rebuild.commands.values().sum::<usize>(), 87);

    // Criterion 1: the model equals the committed one.
    assert_eq!(
        comparable(&model(&r, &doc)),
        comparable(&expected_model(&committed, &rebuilt_tables))
    );

    // Criterion 2: the expected values, before and after a save, reopen and
    // refresh.
    assert_expected_values(&r, &doc, &exp).await;
    r.run("doc.save", json!({"docId": doc})).await;
    let saved = files(dir.path());
    for (file, ..) in TMDL_DEVIATIONS {
        assert!(
            committed_files.contains_key(&format!("{DEF}/{file}")),
            "{file}"
        );
    }
    assert_eq!(
        saved.keys().collect::<Vec<_>>(),
        committed_files.keys().collect::<Vec<_>>()
    );
    for (path, bytes) in &committed_files {
        let expected = expected_file(path, bytes);
        if saved[path] != expected {
            assert_eq!(
                String::from_utf8_lossy(&saved[path]),
                String::from_utf8_lossy(&expected),
                "{path}"
            );
        }
    }

    let fresh = Runner::new();
    let reopened = fresh
        .open(json!({"path": pbip, "blobMap": map, "source": "query", "autoRefresh": false}))
        .await;
    let refresh = fresh.run("data.refresh", json!({"docId": reopened})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    for (name, rows) in exp.row_counts() {
        assert_eq!(table(&refresh["tables"], name)["rows"], rows, "{name}");
    }
    assert_expected_values(&fresh, &reopened, &exp).await;
    assert_eq!(
        comparable(&model(&fresh, &reopened)),
        comparable(&model(&r, &doc)),
        "the saved model reopens as rebuilt"
    );
}
