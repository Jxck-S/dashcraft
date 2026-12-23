//! Numeric range (what-if) parameters (M11.3, docs/DESKTOP-PLAN.md):
//! `model.whatIf.create`, `.update` and `.get` through `Registry::execute`:
//! the GENERATESERIES table, the `<Name> Value` measure and the single value
//! slider created in one undo step, a measure using the parameter following
//! the slider, the saved TMDL, and validation.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::collections::VecDeque;
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use common::{ACME, BLOB_MAP, Runner, copy_dir, fixture, mini_pbip, tmp_dir};
use pbi_model::{Model, PartitionSource};
use pbi_session::{IdentifierGenerator, SessionOptions};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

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

/// The values of column `name` of parameter `name`, in order.
async fn values(r: &Runner, doc: &str, name: &str) -> Value {
    let out = r
        .run(
            "dax.query",
            json!({"docId": doc, "query": format!("EVALUATE VALUES('{name}'[{name}]) ORDER BY '{name}'[{name}]")}),
        )
        .await;
    out["tables"][0]["rows"]
        .as_array()
        .unwrap_or_else(|| panic!("{out}"))
        .iter()
        .map(|row| row[0].clone())
        .collect()
}

/// The single value of a measure in a one-row `export.visualData` CSV.
async fn shown(r: &Runner, doc: &str, visual: &str) -> f64 {
    let data = r
        .run(
            "export.visualData",
            json!({"docId": doc, "page": "overview", "visual": visual}),
        )
        .await;
    let csv = data["csv"].as_str().unwrap_or_else(|| panic!("{data}"));
    csv.lines()
        .filter(|l| !l.is_empty())
        .nth(1)
        .unwrap_or_else(|| panic!("{csv}"))
        .parse()
        .unwrap()
}

/// The slider `visual`'s range on the rendered page.
fn range<'a>(page: &'a Value, visual: &str) -> &'a Value {
    page["interactions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["visual"] == visual)
        .and_then(|v| v.get("range"))
        .unwrap_or_else(|| panic!("no range on {visual}: {}", page["interactions"]))
}

/// What Desktop writes for `Discount` (0 to 50 by 5, default 10) in a model
/// without lineage tags.
const DISCOUNT_TMDL: &str = "table Discount

\tmeasure 'Discount Value' = SELECTEDVALUE('Discount'[Discount], 10)

\tcolumn Discount
\t\tdataType: int64
\t\tformatString: 0
\t\tsummarizeBy: none
\t\tisDataTypeInferred
\t\tsourceColumn: [Value]

\t\textendedProperty ParameterMetadata = {\"version\":0}

\t\tannotation SummarizationSetBy = User

\tpartition Discount = calculated
\t\tmode: import
\t\tsource = GENERATESERIES(0, 50, 5)
";

#[tokio::test(flavor = "multi_thread")]
async fn a_what_if_parameter_with_a_slider_drives_a_measure_in_one_undo_step() {
    let (dir, r, doc) = mini("what-if-mini-").await;
    let before = model(&r, &doc);
    let visuals_before = r
        .run("canvas.render", json!({"docId": doc, "page": "overview"}))
        .await["visuals"]
        .as_array()
        .unwrap()
        .len();
    let out = r
        .run(
            "model.whatIf.create",
            json!({"docId": doc, "name": "Discount", "minimum": 0, "maximum": 50,
                   "increment": 5, "default": 10, "addSlicer": true, "page": "overview"}),
        )
        .await;
    assert_eq!(out["changed"], true, "{out}");
    assert_eq!(
        out["parameter"],
        json!({"tableId": out["parameter"]["tableId"], "name": "Discount", "column": "Discount",
               "measure": "Discount Value", "measureTable": "Discount", "dataType": "whole",
               "minimum": 0.0, "maximum": 50.0, "increment": 5.0, "default": 10.0,
               "valueCount": 11})
    );
    assert!(out.get("warnings").is_none(), "{out}");
    let slicer = out["slicer"]["visual"].as_str().unwrap().to_owned();
    assert_eq!(out["slicer"]["page"], "overview");
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(history["undoLabel"], "New what-if parameter 'Discount'");

    // Its values exist at once.
    assert_eq!(
        values(&r, &doc, "Discount").await,
        json!([0, 5, 10, 15, 20, 25, 30, 35, 40, 45, 50])
    );

    // A measure using the parameter follows the slider, which starts on the
    // default.
    r.run(
        "model.measure.create",
        json!({"docId": doc, "table": "Sales", "name": "Discounted",
               "expression": "[Total] * (100 - [Discount Value]) / 100"}),
    )
    .await;
    r.run(
        "report.visual.add",
        json!({"docId": doc, "page": "overview", "visualType": "tableEx", "name": "disc",
               "x": 600, "y": 300, "width": 200, "height": 100}),
    )
    .await;
    let added = r
        .run(
            "report.visual.addField",
            json!({"docId": doc, "page": "overview", "visual": "disc", "role": "Values",
                   "field": "Sales[Discounted]"}),
        )
        .await;
    assert_eq!(added["changed"], true, "{added}");
    // Total = 1 + … + 60 = 1830.
    let page = r
        .run("canvas.render", json!({"docId": doc, "page": "overview"}))
        .await;
    let slider = range(&page, &slicer);
    assert_eq!(slider["single"], true, "{slider}");
    assert_eq!(slider["step"], 5.0, "{slider}");
    assert_eq!(slider["low"], 10.0, "{slider}");
    assert_eq!(shown(&r, &doc, "disc").await, 1647.0);
    for (value, want) in [(25, 1372.5), (0, 1830.0), (50, 915.0)] {
        let page = r
            .run(
                "canvas.setRange",
                json!({"docId": doc, "page": "overview", "visual": slicer, "low": value}),
            )
            .await;
        assert_eq!(range(&page, &slicer)["low"], f64::from(value), "{value}");
        assert_eq!(shown(&r, &doc, "disc").await, want, "{value}");
    }
    // Cleared, the measure falls back to the default.
    r.run(
        "canvas.setRange",
        json!({"docId": doc, "page": "overview", "visual": slicer}),
    )
    .await;
    assert_eq!(shown(&r, &doc, "disc").await, 1647.0);

    // Undo the field, the visual, the measure and the parameter: the
    // parameter and its slider go in one step.
    for _ in 0..4 {
        r.run("doc.undo", json!({"docId": doc})).await;
    }
    assert_eq!(model(&r, &doc), before);
    let page = r
        .run("canvas.render", json!({"docId": doc, "page": "overview"}))
        .await;
    assert_eq!(page["visuals"].as_array().unwrap().len(), visuals_before);
    r.run("doc.redo", json!({"docId": doc})).await;
    let page = r
        .run("canvas.render", json!({"docId": doc, "page": "overview"}))
        .await;
    assert_eq!(range(&page, &slicer)["low"], 10.0);

    // Saved in Desktop's TMDL shape; reopened, the same parameter.
    r.run("doc.save", json!({"docId": doc})).await;
    let saved = fs::read_to_string(
        dir.path()
            .join("Mini.SemanticModel/definition/tables/Discount.tmdl"),
    )
    .unwrap();
    assert_eq!(saved.replace("\r\n", "\n"), DISCOUNT_TMDL);
    let got = r
        .run(
            "model.whatIf.get",
            json!({"docId": doc, "table": "Discount"}),
        )
        .await;
    let fresh = Runner::new();
    let doc2 = fresh
        .open(json!({"path": dir.path().join("Mini.pbip"), "autoRefresh": false}))
        .await;
    let again = fresh
        .run(
            "model.whatIf.get",
            json!({"docId": doc2, "table": "Discount"}),
        )
        .await;
    let mut want = got.clone();
    want["tableId"] = again["tableId"].clone();
    assert_eq!(again, want);
    let page = fresh
        .run("canvas.render", json!({"docId": doc2, "page": "overview"}))
        .await;
    assert_eq!(range(&page, &slicer)["single"], true);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_if_parameters_are_validated_named_and_updated() {
    let (_dir, r, doc) = mini("what-if-edit-").await;
    let create = |extra: Value| {
        let mut params = json!({"docId": doc, "minimum": 0, "maximum": 10, "increment": 1});
        for (k, v) in extra.as_object().unwrap() {
            params[k] = v.clone();
        }
        params
    };
    for (extra, what) in [
        (json!({"minimum": 20}), "greater than the maximum"),
        (json!({"increment": 0}), "greater than 0"),
        (json!({"increment": -1}), "greater than 0"),
        (json!({"maximum": 1_000_000}), "at most 100000"),
        (json!({"default": 11}), "outside the range"),
        (json!({"increment": 0.5}), "whole number"),
        (
            json!({"dataType": "fixed", "increment": 0.00001}),
            "four decimals",
        ),
        (json!({"name": "sales"}), "already has a table 'Sales'"),
        (json!({"name": "Tot"}), "measure"),
    ] {
        if extra["name"] == "Tot" {
            // `Tot Value` clashes with a measure of that name.
            r.run(
                "model.measure.create",
                json!({"docId": doc, "table": "Sales", "name": "Tot Value", "expression": "1"}),
            )
            .await;
        }
        let err = r
            .try_run("model.whatIf.create", create(extra.clone()))
            .await
            .unwrap_err();
        assert!(err.message.contains(what), "{extra}: {}", err.message);
    }

    // Names are numbered; more than Desktop's 1,000 values warns.
    let first = r.run("model.whatIf.create", create(json!({}))).await;
    assert_eq!(first["parameter"]["name"], "Parameter");
    assert!(first.get("slicer").is_none(), "{first}");
    let second = r
        .run(
            "model.whatIf.create",
            create(json!({"maximum": 2000, "increment": 1})),
        )
        .await;
    assert_eq!(second["parameter"]["name"], "Parameter 2");
    assert_eq!(second["parameter"]["valueCount"], 2001);
    assert!(
        second["warnings"][0].as_str().unwrap().contains("1000"),
        "{second}"
    );

    // A decimal series adds a double step like Desktop (recorded ground truth),
    // so 0.2 + 0.1 overshoots 0.3; `valueCount` is the dialog's arithmetic
    // count. Fixed decimal series are exact.
    let rate = r
        .run(
            "model.whatIf.create",
            json!({"docId": doc, "name": "Rate", "dataType": "decimal", "minimum": 0,
                   "maximum": 0.3, "increment": 0.1, "default": 0.1}),
        )
        .await;
    assert_eq!(rate["parameter"]["valueCount"], 4);
    assert_eq!(values(&r, &doc, "Rate").await, json!([0.0, 0.1, 0.2]));
    let price = r
        .run(
            "model.whatIf.create",
            json!({"docId": doc, "name": "Price", "dataType": "fixed", "minimum": 1,
                   "maximum": 1.2, "increment": 0.05}),
        )
        .await;
    assert_eq!(price["parameter"]["dataType"], "fixed");
    assert_eq!(price["parameter"]["valueCount"], 5);
    let m = model(&r, &doc);
    assert_eq!(
        m.table("Price").unwrap().partitions[0].source,
        PartitionSource::Calculated {
            expression: "GENERATESERIES(CURRENCY(1), CURRENCY(1.2), CURRENCY(0.05))".to_owned()
        }
    );

    // Update: range, default and type in one undo step, columns kept.
    let before = model(&r, &doc).table("Parameter").unwrap().clone();
    let updated = r
        .run(
            "model.whatIf.update",
            json!({"docId": doc, "table": "Parameter", "dataType": "decimal", "maximum": 2,
                   "increment": 0.5, "default": 1.5, "description": "Pick one"}),
        )
        .await;
    assert_eq!(
        updated["parameter"],
        json!({"tableId": before.id.get(), "name": "Parameter", "description": "Pick one",
               "column": "Parameter", "measure": "Parameter Value", "measureTable": "Parameter",
               "dataType": "decimal", "minimum": 0.0, "maximum": 2.0, "increment": 0.5,
               "default": 1.5, "valueCount": 5})
    );
    assert_eq!(
        values(&r, &doc, "Parameter").await,
        json!([0.0, 0.5, 1.0, 1.5, 2.0])
    );
    let after = model(&r, &doc).table("Parameter").unwrap().clone();
    assert_eq!(after.columns[0].id, before.columns[0].id);
    assert_eq!(after.measures[0].id, before.measures[0].id);
    assert_eq!(
        after.measures[0].expression,
        "SELECTEDVALUE('Parameter'[Parameter], 1.5)"
    );
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(history["undoLabel"], "Edit what-if parameter 'Parameter'");
    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(model(&r, &doc).table("Parameter").unwrap(), &before);
    r.run("doc.redo", json!({"docId": doc})).await;
    assert_eq!(model(&r, &doc).table("Parameter").unwrap(), &after);

    // Clearing the default; invalid updates are refused.
    let cleared = r
        .run(
            "model.whatIf.update",
            json!({"docId": doc, "table": "Parameter", "clearDefault": true}),
        )
        .await;
    assert!(cleared["parameter"].get("default").is_none(), "{cleared}");
    let bad = r
        .try_run(
            "model.whatIf.update",
            json!({"docId": doc, "table": "Parameter", "minimum": 5}),
        )
        .await
        .unwrap_err();
    assert!(bad.message.contains("greater than the maximum"), "{bad:?}");
    let not = r
        .try_run("model.whatIf.get", json!({"docId": doc, "table": "Sales"}))
        .await
        .unwrap_err();
    assert!(not.message.contains("not a what-if parameter"), "{not:?}");
}

/// The Acme Outfitters model has lineage tags: the table, column and measure
/// get new ones, in that order (the slicer visual's name takes a fourth).
/// After a refresh the slider added to a page that was already rendered starts
/// at the default on the series' grid.
#[tokio::test(flavor = "multi_thread")]
async fn a_what_if_parameter_in_a_model_with_lineage_tags() {
    let Some(acme) = fixture(ACME) else {
        return;
    };
    let dir = tmp_dir("what-if-acme-");
    copy_dir(&acme, dir.path());
    let pbip = dir.path().join("AcmeOutfitters.pbip");
    let ids = Arc::new(ScriptedIds::default());
    ids.queue
        .lock()
        .unwrap()
        .extend((0..4).map(|n| format!("00000000-0000-4000-8000-0000000000b{n}")));
    let r = Runner::new();
    let Some(blob_map) = fixture(BLOB_MAP) else {
        return;
    };
    r.ws.set_default_blob_map(Some(&blob_map)).unwrap();
    let hook_ids = Arc::clone(&ids);
    r.ws.set_open_hook(Some(Arc::new(move |o: &mut SessionOptions| {
        o.identifiers = Some(hook_ids.clone() as Arc<dyn IdentifierGenerator>);
    })));
    let doc = r
        .open(json!({"path": pbip, "source": "query", "autoRefresh": false}))
        .await;
    r.run("data.refresh", json!({"docId": doc})).await;
    r.run("canvas.render", json!({"docId": doc})).await;
    let out = r
        .run(
            "model.whatIf.create",
            json!({"docId": doc, "name": "Growth Rate", "dataType": "decimal",
                   "minimum": -0.1, "maximum": 0.2, "increment": 0.05,
                   "default": 0.05, "addSlicer": true}),
        )
        .await;
    // The slider on the page that was already rendered starts at the default.
    let page = r
        .run(
            "canvas.render",
            json!({"docId": doc, "report": out["slicer"]["report"], "page": out["slicer"]["page"]}),
        )
        .await;
    let slider = page["interactions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["visual"] == out["slicer"]["visual"])
        .unwrap_or_else(|| panic!("{page}"));
    let range = &slider["range"];
    assert_eq!(range["single"], true, "{range}");
    assert_eq!(range["highBox"], Value::Null, "{range}");
    for (key, expected) in [("min", -0.1), ("max", 0.2), ("low", 0.05), ("step", 0.05)] {
        let got = range[key].as_f64().unwrap_or(f64::NAN);
        assert!((got - expected).abs() < 1e-9, "{key}: {range}");
    }
    assert_eq!(out["parameter"]["valueCount"], 7, "{out}");
    assert_eq!(ids.unexpected.load(Ordering::Relaxed), 0);
    r.run("doc.save", json!({"docId": doc})).await;
    let saved = fs::read_to_string(
        dir.path()
            .join("AcmeOutfitters.SemanticModel/definition/tables/Growth Rate.tmdl"),
    )
    .unwrap();
    assert_eq!(
        saved.replace("\r\n", "\n"),
        "table 'Growth Rate'
\tlineageTag: 00000000-0000-4000-8000-0000000000b0

\tmeasure 'Growth Rate Value' = SELECTEDVALUE('Growth Rate'[Growth Rate], 0.05)
\t\tlineageTag: 00000000-0000-4000-8000-0000000000b2

\tcolumn 'Growth Rate'
\t\tdataType: double
\t\tlineageTag: 00000000-0000-4000-8000-0000000000b1
\t\tsummarizeBy: none
\t\tisDataTypeInferred
\t\tsourceColumn: [Value]

\t\textendedProperty ParameterMetadata = {\"version\":0}

\t\tannotation SummarizationSetBy = User

\tpartition 'Growth Rate' = calculated
\t\tmode: import
\t\tsource = GENERATESERIES(-0.1, 0.2, 0.05)
"
    );
}
