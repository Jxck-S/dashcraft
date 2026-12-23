//! Field parameters (M11.2, docs/DESKTOP-PLAN.md):
//! `model.fieldParameter.create`, `.update` and `.get` through
//! `Registry::execute`; `model.table.delete` deletes one. Criterion 2
//! (part): the Acme Outfitters `Sales Metric` parameter switches a column
//! chart between Total Sales and Units Sold, with the values per selection
//! of `expected.json`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::collections::VecDeque;
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use common::{ACME, BLOB_MAP, Runner, copy_dir, expected, fixture, mini_pbip, tmp_dir};
use pbi_model::Model;
use pbi_session::{IdentifierGenerator, SessionOptions};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const SALES_METRIC: &str = "AcmeOutfitters.SemanticModel/definition/tables/Sales Metric.tmdl";

/// Hands out the queued identifiers in order (ADR-0014).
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

fn model(r: &Runner, doc: &str) -> Model {
    r.ws.get(doc)
        .unwrap()
        .session()
        .document()
        .model
        .clone()
        .unwrap()
}

/// Splits one CSV line (RFC 4180 quoting).
fn csv_cells(line: &str) -> Vec<String> {
    let (mut out, mut cell, mut quoted) = (Vec::new(), String::new(), false);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => out.push(std::mem::take(&mut cell)),
            _ => cell.push(c),
        }
    }
    out.push(cell);
    out
}

/// The parameter's TMDL as Desktop writes it, with the lineage tags the test
/// injects.
const SALES_METRIC_TMDL: &str = "table 'Sales Metric'
\tlineageTag: 00000000-0000-4000-8000-0000000000a0

\tcolumn 'Sales Metric'
\t\tdataType: string
\t\tlineageTag: 00000000-0000-4000-8000-0000000000a1
\t\tsummarizeBy: none
\t\tisDataTypeInferred\n\t\tsourceColumn: [Value1]
\t\tsortByColumn: 'Sales Metric Order'

\t\trelatedColumnDetails
\t\t\tgroupByColumn: 'Sales Metric Fields'

\t\tannotation SummarizationSetBy = Automatic

\tcolumn 'Sales Metric Fields'
\t\tdataType: string
\t\tisHidden
\t\tlineageTag: 00000000-0000-4000-8000-0000000000a2
\t\tsummarizeBy: none
\t\tisDataTypeInferred\n\t\tsourceColumn: [Value2]
\t\tsortByColumn: 'Sales Metric Order'

\t\textendedProperty ParameterMetadata = {\"version\":3,\"kind\":2}

\t\tannotation SummarizationSetBy = Automatic

\tcolumn 'Sales Metric Order'
\t\tdataType: int64
\t\tisHidden
\t\tformatString: 0
\t\tlineageTag: 00000000-0000-4000-8000-0000000000a3
\t\tsummarizeBy: sum
\t\tisDataTypeInferred\n\t\tsourceColumn: [Value3]

\t\tannotation SummarizationSetBy = Automatic

\tpartition 'Sales Metric' = calculated
\t\tmode: import
\t\tsource =
\t\t\t\t{
\t\t\t\t    (\"Total Sales\", NAMEOF('Orders'[Total Sales]), 0),
\t\t\t\t    (\"Units Sold\", NAMEOF('Orders'[Units Sold]), 1)
\t\t\t\t}
";

#[tokio::test(flavor = "multi_thread")]
async fn acme_sales_metric_switches_a_chart_between_total_sales_and_units_sold() {
    let (Some(acme), Some(map), Some(exp)) = (fixture(ACME), fixture(BLOB_MAP), expected()) else {
        return;
    };
    let fp = &exp.0["fieldParameter"];
    let dir = tmp_dir("field-params-");
    copy_dir(&acme, dir.path());
    let pbip = dir.path().join("AcmeOutfitters.pbip");

    let ids = Arc::new(ScriptedIds::default());
    ids.queue
        .lock()
        .unwrap()
        .extend((0..4).map(|n| format!("00000000-0000-4000-8000-0000000000a{n}")));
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

    let fields: Vec<Value> = fp["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| json!({"table": f["table"], "field": f["field"], "displayName": f["displayName"]}))
        .collect();
    let created = r
        .run(
            "model.fieldParameter.create",
            json!({"docId": doc, "name": fp["table"], "fields": fields}),
        )
        .await;
    assert_eq!(created["changed"], true, "{created}");
    assert_eq!(ids.unexpected.load(Ordering::Relaxed), 0);
    let p = &created["parameter"];
    assert_eq!(p["name"], fp["table"]);
    assert_eq!(p["displayColumn"], fp["displayColumn"]);
    assert_eq!(p["fieldsColumn"], fp["fieldsColumn"]);
    assert_eq!(p["orderColumn"], fp["orderColumn"]);
    assert_eq!(
        p["fields"],
        json!([
            {"displayName": "Total Sales", "table": "Orders", "field": "Total Sales", "kind": "measure", "order": 0.0},
            {"displayName": "Units Sold", "table": "Orders", "field": "Units Sold", "kind": "measure", "order": 1.0},
        ])
    );
    assert!(
        created["recalculated"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["table"] == fp["table"]),
        "{created}"
    );

    // A page of the report with a slicer on the parameter and a column chart
    // by region whose value is the parameter.
    let report = fp["report"].as_str().unwrap();
    let page = r
        .run(
            "report.page.add",
            json!({"docId": doc, "report": report, "displayName": "Metric"}),
        )
        .await["page"]
        .as_str()
        .unwrap()
        .to_owned();
    let add = |visual_type: &str, name: &str, x: f64| {
        json!({"docId": doc, "report": report, "page": page, "visualType": visual_type,
               "name": name, "x": x, "y": 20, "width": 400, "height": 300})
    };
    r.run("report.visual.add", add("slicer", "metricslicer", 20.0))
        .await;
    r.run(
        "report.visual.add",
        add("clusteredColumnChart", "metricchart", 440.0),
    )
    .await;
    let display = format!(
        "'{}'[{}]",
        fp["table"].as_str().unwrap(),
        fp["displayColumn"].as_str().unwrap()
    );
    let category = format!(
        "{}[{}]",
        fp["category"]["table"].as_str().unwrap(),
        fp["category"]["column"].as_str().unwrap()
    );
    for (visual, role, field) in [
        ("metricslicer", "Values", display.as_str()),
        ("metricchart", "Category", category.as_str()),
        ("metricchart", "Y", display.as_str()),
    ] {
        let out = r
            .run(
                "report.visual.addField",
                json!({"docId": doc, "report": report, "page": page, "visual": visual,
                       "role": role, "field": field}),
            )
            .await;
        assert_eq!(out["changed"], true, "{out}");
    }

    let region = fp["category"]["column"].as_str().unwrap();
    for sel in fp["selections"].as_array().unwrap() {
        r.run(
            "canvas.setSlicer",
            json!({"docId": doc, "report": report, "page": page, "visual": "metricslicer",
                   "values": sel["selected"]}),
        )
        .await;
        let data = r
            .run(
                "export.visualData",
                json!({"docId": doc, "report": report, "page": page, "visual": "metricchart",
                       "formatted": true}),
            )
            .await;
        let csv = data["csv"].as_str().unwrap();
        let mut lines = csv.lines().filter(|l| !l.is_empty());
        let header = csv_cells(lines.next().unwrap());
        let mut want_header = vec![region.to_owned()];
        want_header.extend(
            sel["fields"]
                .as_array()
                .unwrap()
                .iter()
                .map(|f| f.as_str().unwrap().to_owned()),
        );
        assert_eq!(header, want_header, "{sel}");
        let mut got: Vec<Vec<String>> = lines.map(csv_cells).collect();
        got.sort();
        let want: Vec<Vec<String>> = sel["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                want_header
                    .iter()
                    .map(|h| match &row[h] {
                        Value::String(s) => s.clone(),
                        v => v["formatted"].as_str().unwrap().to_owned(),
                    })
                    .collect()
            })
            .collect();
        assert_eq!(got, want, "{sel}");
    }

    // Saved in Desktop's TMDL shape; reopened, the same parameter.
    r.run("doc.save", json!({"docId": doc})).await;
    let saved = fs::read_to_string(dir.path().join(SALES_METRIC)).unwrap();
    assert_eq!(saved.replace("\r\n", "\n"), SALES_METRIC_TMDL);
    let got = r
        .run(
            "model.fieldParameter.get",
            json!({"docId": doc, "table": fp["table"]}),
        )
        .await;
    let reopened = Runner::new();
    reopened.ws.set_default_blob_map(Some(&map)).unwrap();
    let doc2 = reopened
        .open(json!({"path": pbip, "source": "query", "autoRefresh": false}))
        .await;
    let again = reopened
        .run(
            "model.fieldParameter.get",
            json!({"docId": doc2, "table": fp["table"]}),
        )
        .await;
    let mut want = got.clone();
    want["tableId"] = again["tableId"].clone();
    assert_eq!(again, want);

    // A template (model.bim) keeps it too.
    let pbit_dir = tmp_dir("field-params-pbit-");
    let pbit = pbit_dir.path().join("acme.pbit");
    r.run("convert.pbit", json!({"docId": doc, "outPath": pbit}))
        .await;
    let fresh = Runner::new();
    let template = fresh
        .open(json!({"path": pbit, "autoRefresh": false}))
        .await;
    let from_bim = fresh
        .run(
            "model.fieldParameter.get",
            json!({"docId": template, "table": fp["table"]}),
        )
        .await;
    let mut want = got.clone();
    want["tableId"] = from_bim["tableId"].clone();
    assert_eq!(from_bim, want);
}

/// The mini project, loaded.
async fn mini(prefix: &str) -> (tempfile::TempDir, Runner, String) {
    let dir = tmp_dir(prefix);
    let pbip = mini_pbip(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    (dir, r, doc)
}

/// The parameter's rows (display, fields, order) in order.
async fn rows(r: &Runner, doc: &str, table: &str) -> Value {
    let out = r
        .run(
            "dax.query",
            json!({"docId": doc, "query": format!(
                "EVALUATE SELECTCOLUMNS('{table}', \"d\", '{table}'[{table}], \
                 \"f\", '{table}'[{table} Fields], \"o\", '{table}'[{table} Order]) \
                 ORDER BY [o]"
            )}),
        )
        .await;
    out["tables"][0]["rows"].clone()
}

fn displays(out: &Value) -> Vec<(String, String)> {
    out["parameter"]["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["displayName"].as_str().unwrap().to_owned(),
                f["field"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_field_parameter_is_created_edited_undone_and_deleted_without_a_refresh() {
    let (dir, r, doc) = mini("field-params-mini-").await;
    let out = r
        .run(
            "model.fieldParameter.create",
            json!({"docId": doc, "fields": [
                {"field": "Total"},
                {"table": "Sales", "field": "Region", "displayName": "By region"},
            ]}),
        )
        .await;
    assert_eq!(out["parameter"]["name"], "Parameter", "{out}");
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(history["undoLabel"], "New field parameter 'Parameter'");
    assert_eq!(
        out["parameter"]["fields"],
        json!([
            {"displayName": "Total", "table": "Sales", "field": "Total", "kind": "measure", "order": 0.0},
            {"displayName": "By region", "table": "Sales", "field": "Region", "kind": "column", "order": 1.0},
        ])
    );
    let m = model(&r, &doc);
    let t = m.table("Parameter").unwrap();
    // The mini model has no lineage tags, so the new objects get none.
    assert!(t.lineage_tag.is_none());
    let columns: Vec<_> = t
        .columns
        .iter()
        .map(|c| (c.name.as_str(), c.is_hidden, c.sort_by_column.as_deref()))
        .collect();
    assert_eq!(
        columns,
        [
            ("Parameter", false, Some("Parameter Order")),
            ("Parameter Fields", true, Some("Parameter Order")),
            ("Parameter Order", true, None),
        ]
    );
    assert_eq!(
        t.columns[0].group_by_columns(),
        ["Parameter Fields".to_owned()]
    );
    // Its rows exist at once.
    assert_eq!(
        rows(&r, &doc, "Parameter").await,
        json!([
            ["Total", "'Sales'[Total]", 0],
            ["By region", "'Sales'[Region]", 1],
        ])
    );

    // A second one is numbered; a taken name is refused.
    let second = r
        .run(
            "model.fieldParameter.create",
            json!({"docId": doc, "fields": [{"field": "Total"}]}),
        )
        .await;
    assert_eq!(second["parameter"]["name"], "Parameter 2");
    let taken = r
        .try_run(
            "model.fieldParameter.create",
            json!({"docId": doc, "name": "sales", "fields": [{"field": "Total"}]}),
        )
        .await;
    assert!(taken.unwrap_err().message.contains("already has a table"));
    for (fields, what) in [
        (json!([{"field": "Nope"}]), "no measure 'Nope'"),
        (
            json!([{"table": "Sales", "field": "Nope"}]),
            "no measure or column 'Sales'[Nope]",
        ),
        (json!([]), "at least one"),
        (
            json!([{"field": "Total"}, {"field": "Total"}]),
            "display name",
        ),
    ] {
        let err = r
            .try_run(
                "model.fieldParameter.create",
                json!({"docId": doc, "name": "Bad", "fields": fields}),
            )
            .await
            .unwrap_err();
        assert!(err.message.contains(what), "{what}: {}", err.message);
    }
    let not_fp = r
        .try_run(
            "model.fieldParameter.get",
            json!({"docId": doc, "table": "Sales"}),
        )
        .await
        .unwrap_err();
    assert!(
        not_fp.message.contains("not a field parameter"),
        "{not_fp:?}"
    );
    let own = r
        .try_run(
            "model.fieldParameter.update",
            json!({"docId": doc, "table": "Parameter", "fields": [
                {"table": "Parameter", "field": "Parameter Order"}]}),
        )
        .await
        .unwrap_err();
    assert!(own.message.contains("its own columns"), "{own:?}");

    // Reorder and rename: one undo step, rows recomputed, columns kept.
    let before = model(&r, &doc).table("Parameter").unwrap().clone();
    let edited = r
        .run(
            "model.fieldParameter.update",
            json!({"docId": doc, "table": "Parameter", "description": "Pick a field",
                   "fields": [
                {"table": "Sales", "field": "Region", "displayName": "Region"},
                {"field": "Total", "displayName": "Sales total"},
            ]}),
        )
        .await;
    assert_eq!(
        displays(&edited),
        [
            ("Region".to_owned(), "Region".to_owned()),
            ("Sales total".to_owned(), "Total".to_owned())
        ]
    );
    assert_eq!(edited["parameter"]["description"], "Pick a field");
    assert_eq!(
        rows(&r, &doc, "Parameter").await,
        json!([
            ["Region", "'Sales'[Region]", 0],
            ["Sales total", "'Sales'[Total]", 1],
        ])
    );
    let after = model(&r, &doc).table("Parameter").unwrap().clone();
    assert_eq!(after.id, before.id);
    assert_eq!(
        after.columns.iter().map(|c| c.id).collect::<Vec<_>>(),
        before.columns.iter().map(|c| c.id).collect::<Vec<_>>()
    );
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(history["undoLabel"], "Edit field parameter 'Parameter'");
    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(model(&r, &doc).table("Parameter").unwrap(), &before);
    assert_eq!(
        rows(&r, &doc, "Parameter").await,
        json!([
            ["Total", "'Sales'[Total]", 0],
            ["By region", "'Sales'[Region]", 1],
        ])
    );
    r.run("doc.redo", json!({"docId": doc})).await;
    assert_eq!(model(&r, &doc).table("Parameter").unwrap(), &after);

    // Saved in place, reopened: the same parameter.
    r.run("doc.save", json!({"docId": doc})).await;
    let got = r
        .run(
            "model.fieldParameter.get",
            json!({"docId": doc, "table": "Parameter"}),
        )
        .await;
    let fresh = Runner::new();
    let doc2 = fresh
        .open(json!({"path": dir.path().join("Mini.pbip"), "autoRefresh": false}))
        .await;
    let again = fresh
        .run(
            "model.fieldParameter.get",
            json!({"docId": doc2, "table": "Parameter"}),
        )
        .await;
    let mut want = got.clone();
    want["tableId"] = again["tableId"].clone();
    assert_eq!(again, want);

    // Deleted through model.table.delete; undo brings it back.
    let deleted = r
        .run(
            "model.table.delete",
            json!({"docId": doc, "table": "Parameter"}),
        )
        .await;
    assert_eq!(deleted["changed"], true, "{deleted}");
    assert!(model(&r, &doc).table("Parameter").is_none());
    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(model(&r, &doc).table("Parameter").unwrap(), &after);

    // The create is one undo step.
    let m = model(&r, &doc);
    assert!(m.table("Parameter 2").is_some());
}
