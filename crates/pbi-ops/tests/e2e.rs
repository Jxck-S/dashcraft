//! End to end through `Registry::execute` on the synthetic Acme Outfitters
//! example (`reference/examples/acme-outfitters/`): open → inspect → lint →
//! pages → render, then refresh → measures → DAX → canvas with the values of
//! its `expected.json`; and the local data cache of a PBIP built from a
//! committed Microsoft sample.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use common::{
    ACME, BLOB_MAP, MS_PBIX, ORDERS_CSV, PBIP, Runner, copy_dir, expected, fixture, ms_expected,
    reference_root, tmp_dir,
};
use pbi_ops::{CallerKind, Ctx, OpErrorCode};
use serde_json::{Value, json};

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

/// `visual.json` files under `dir` (counted on disk, independently of DashCraft).
fn visual_files(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .map(|p| {
            if p.is_dir() {
                visual_files(&p)
            } else {
                usize::from(p.file_name().unwrap() == "visual.json")
            }
        })
        .sum()
}

/// A copy of the example with one stale `queryRef` (a LINT003 warning) on the
/// Executive Summary KPI card.
fn acme_with_stale_query_ref(dir: &Path) -> PathBuf {
    let root = dir.join("acme");
    copy_dir(&reference_root().join(ACME), &root);
    let visual = root.join(
        "Acme Outfitters - Overview.Report/definition/pages/ef796b39c816a4afa4f1/visuals/f7a9c9413fef68532313/visual.json",
    );
    let text = std::fs::read_to_string(&visual).unwrap();
    let stale = text.replacen(
        "\"queryRef\": \"Orders.Total Sales\"",
        "\"queryRef\": \"Orders.Sales Total\"",
        1,
    );
    assert_ne!(stale, text, "the KPI card projects Orders.Total Sales");
    std::fs::write(&visual, stale).unwrap();
    root.join("AcmeOutfitters.pbip")
}

#[tokio::test(flavor = "multi_thread")]
async fn pbip_structure_lint_and_render() {
    let (Some(pbip), Some(exp)) = (fixture(PBIP), expected()) else {
        return;
    };
    let acme = reference_root().join(ACME);
    let reports = exp.0["reports"].as_array().unwrap();
    let pages: usize = reports
        .iter()
        .map(|r| r["pages"].as_array().unwrap().len())
        .sum();
    let relationships = std::fs::read_to_string(
        acme.join("AcmeOutfitters.SemanticModel/definition/relationships.tmdl"),
    )
    .unwrap()
    .lines()
    .filter(|l| l.starts_with("relationship "))
    .count();

    let r = Runner::new();
    let opened = r
        .run("doc.open", json!({"path": pbip, "autoRefresh": false}))
        .await;
    let doc = opened["docId"].as_str().unwrap().to_owned();
    assert_eq!(doc, "d1");
    assert_eq!(opened["format"], "pbip");
    assert_eq!(opened["tables"], exp.row_counts().len());
    assert_eq!(opened["measures"], exp.measures().len());
    assert_eq!(opened["reports"].as_array().unwrap().len(), reports.len());
    assert_eq!(opened["loaded"], false);

    let inspect = r.run("doc.inspect", json!({"docId": doc})).await;
    assert_eq!(inspect["schemaVersion"], 1);
    let counts = &inspect["counts"];
    assert_eq!(
        (
            &counts["tables"],
            &counts["measures"],
            &counts["relationships"],
            &counts["reports"],
            &counts["pages"],
            &counts["visuals"]
        ),
        (
            &json!(exp.row_counts().len()),
            &json!(exp.measures().len()),
            &json!(relationships),
            &json!(reports.len()),
            &json!(pages),
            &json!(visual_files(&acme))
        )
    );
    assert!(inspect.to_string().contains("DISTINCTCOUNTNOBLANK"));
    let outline = r
        .run(
            "doc.inspect",
            json!({"docId": doc, "includeExpressions": false}),
        )
        .await;
    assert!(!outline.to_string().contains("DISTINCTCOUNTNOBLANK"));

    let lint = r.run("doc.lint", json!({"docId": doc})).await;
    assert_eq!(
        (&lint["summary"]["errors"], &lint["summary"]["warnings"]),
        (&json!(0), &json!(0)),
        "{lint}"
    );
    assert_eq!(lint["ok"], true);

    let measures = r.run("model.measures", json!({"docId": doc})).await;
    let total = measure(&measures, "Total Sales");
    assert_eq!(total["table"], "Orders");
    assert_eq!(total["expression"], "SUM(Orders[Line Amount])");
    let rels = r.run("model.relationships", json!({"docId": doc})).await;
    assert_eq!(
        rels["relationships"].as_array().unwrap().len(),
        relationships
    );
    assert_eq!(
        rels["relationships"][0]["crossFilteringBehavior"],
        "bothDirections"
    );
    let tables = r.run("model.tables", json!({"docId": doc})).await;
    assert_eq!(
        tables["tables"].as_array().unwrap().len(),
        exp.row_counts().len()
    );

    let list = r.run("report.list", json!({"docId": doc})).await;
    assert_eq!(list["reports"].as_array().unwrap().len(), reports.len());
    let stores = exp.report("Stores");
    let first = &stores["pages"][0];
    let page_dir = acme.join(format!(
        "{}/definition/pages/{}",
        stores["folder"].as_str().unwrap(),
        first["pageId"].as_str().unwrap()
    ));
    let on_first_page = visual_files(&page_dir);
    let pages = r
        .run("report.pages", json!({"docId": doc, "report": "Stores"}))
        .await;
    assert_eq!(pages["report"], stores["report"]);
    assert_eq!(
        pages["pages"].as_array().unwrap().len(),
        stores["pages"].as_array().unwrap().len()
    );
    assert_eq!(pages["pages"][0]["visuals"], on_first_page);
    let visuals = r
        .run(
            "report.visuals",
            json!({"docId": doc, "report": "Stores", "page": "1"}),
        )
        .await;
    assert_eq!(visuals["visuals"].as_array().unwrap().len(), on_first_page);

    let render = r
        .run("render.page", json!({"docId": doc, "report": "Stores"}))
        .await;
    let svg = render["svg"].as_str().unwrap();
    assert!(svg.starts_with("<svg"));
    assert!(svg.contains("data-hit"), "interactive groups");
    assert_eq!(render["summary"]["visuals"], on_first_page);
    assert_eq!(render["visuals"].as_array().unwrap().len(), on_first_page);
    assert_eq!(render["page"]["displayName"], first["page"]);

    let e = r
        .try_run("report.pages", json!({"docId": doc, "report": "Nope"}))
        .await
        .unwrap_err();
    assert_eq!(e.code, OpErrorCode::NotFound);
    assert!(e.data.unwrap()["reports"].as_array().unwrap().len() == reports.len());

    let closed = r.run("doc.close", json!({"docId": doc})).await;
    assert_eq!(closed["closed"], true);
    assert_eq!(
        r.try_run("doc.inspect", json!({"docId": doc}))
            .await
            .unwrap_err()
            .code,
        OpErrorCode::NoDocument
    );

    // Lint warnings do not fail by default; `deny` makes them fail.
    let dir = tmp_dir("pbi-ops-lint-");
    let stale = acme_with_stale_query_ref(dir.path());
    let doc = r.open(json!({"path": stale, "autoRefresh": false})).await;
    let lint = r.run("doc.lint", json!({"docId": doc})).await;
    assert_eq!(lint["summary"]["warnings"], 1, "{lint}");
    assert_eq!(lint["summary"]["byRule"]["LINT003"], 1);
    assert_eq!(lint["ok"], true, "warnings do not fail by default");
    let strict = r
        .run("doc.lint", json!({"docId": doc, "deny": "warning"}))
        .await;
    assert_eq!(strict["ok"], false);
}

#[tokio::test(flavor = "multi_thread")]
async fn model_edit_commands_publish_revisions_and_history() {
    let dir = tmp_dir("edit");
    let pbip = common::mini_pbip(dir.path());
    let runner = Runner::new();
    let doc = runner
        .open(json!({"path": pbip, "autoRefresh": false}))
        .await;

    let measures = runner.run("model.measures", json!({"docId": doc})).await;
    let measure = measures["measures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|measure| measure["name"] == "Total")
        .unwrap();
    let measure_id = measure["id"].as_u64().unwrap();

    let initial = runner.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(initial["revision"], 0);
    assert_eq!(initial["dirty"], false);
    assert_eq!(initial["canUndo"], false);

    let edited = runner
        .run(
            "model.setMeasureExpression",
            json!({"docId": doc, "measureId": measure_id, "expression": "42"}),
        )
        .await;
    assert_eq!(edited["changed"], true);
    assert_eq!(edited["revision"], 1);
    assert_eq!(edited["dirty"], true);
    assert_eq!(edited["changedObjectIds"], json!([measure_id]));

    let no_op = runner
        .run(
            "model.setMeasureExpression",
            json!({"docId": doc, "measureId": measure_id, "expression": "42"}),
        )
        .await;
    assert_eq!(no_op["changed"], false);
    assert_eq!(no_op["revision"], 1);

    let failed_group = runner
        .try_run(
            "doc.applyEdits",
            json!({
                "docId": doc,
                "edits": [
                    {"type": "setMeasureExpression", "measureId": measure_id, "expression": "99"},
                    {"type": "setDescription", "objectId": u64::MAX, "text": "Missing object"}
                ]
            }),
        )
        .await;
    assert!(failed_group.is_err());
    let after_failure = runner.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(after_failure["revision"], 1);
    let unchanged = runner.run("model.measures", json!({"docId": doc})).await["measures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|measure| measure["id"] == measure_id)
        .unwrap()
        .clone();
    assert_eq!(unchanged["expression"], "42");

    let undone = runner.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(undone["revision"], 2);
    assert_eq!(undone["dirty"], false);
    assert_eq!(undone["changedObjectIds"], json!([measure_id]));

    let redone = runner.run("doc.redo", json!({"docId": doc})).await;
    assert_eq!(redone["revision"], 3);
    assert_eq!(redone["dirty"], true);
    assert_eq!(redone["changedObjectIds"], json!([measure_id]));

    let query = runner
        .run(
            "dax.query",
            json!({"docId": doc, "query": "EVALUATE ROW(\"n\", [Total])"}),
        )
        .await;
    assert_eq!(query["documentRevision"], 3);
    assert_eq!(query["tables"][0]["rows"][0][0], 42);

    let grouped = runner
        .run(
            "doc.applyEdits",
            json!({
                "docId": doc,
                "edits": [
                    {"type": "setMeasureExpression", "measureId": measure_id, "expression": "84"},
                    {"type": "setDescription", "objectId": measure_id, "text": "Grouped edit"}
                ]
            }),
        )
        .await;
    assert_eq!(grouped["changed"], true);
    assert_eq!(grouped["revision"], 4);

    let group_undo = runner.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(group_undo["revision"], 5);
    let restored = runner.run("model.measures", json!({"docId": doc})).await["measures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|measure| measure["id"] == measure_id)
        .unwrap()
        .clone();
    assert_eq!(restored["expression"], "42");
    assert!(restored.get("description").is_none());

    let group_redo = runner.run("doc.redo", json!({"docId": doc})).await;
    assert_eq!(group_redo["revision"], 6);
    let query = runner
        .run(
            "dax.query",
            json!({"docId": doc, "query": "EVALUATE ROW(\"n\", [Total])"}),
        )
        .await;
    assert_eq!(query["documentRevision"], 6);
    assert_eq!(query["tables"][0]["rows"][0][0], 84);

    let final_measures = runner.run("model.measures", json!({"docId": doc})).await;
    let final_measure = final_measures["measures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|measure| measure["name"] == "Total")
        .unwrap();
    assert_eq!(final_measure["expression"], "84");
    assert_eq!(final_measure["description"], "Grouped edit");

    // Conversions write the edited document without saving it.
    let pbip_conversion = runner
        .run(
            "convert.pbip",
            json!({"docId": doc, "outDir": dir.path().join("converted-pbip")}),
        )
        .await;
    assert!(
        pbip_conversion["files"].as_array().unwrap().len() > 3,
        "{pbip_conversion}"
    );
    runner
        .run(
            "convert.pbit",
            json!({"docId": doc, "outPath": dir.path().join("converted.pbit")}),
        )
        .await;
    let template = runner
        .open(json!({"path": dir.path().join("converted.pbit"), "autoRefresh": false}))
        .await;
    let converted = runner
        .run("model.measures", json!({"docId": template}))
        .await;
    let total = converted["measures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|measure| measure["name"] == "Total")
        .unwrap();
    assert_eq!(
        (&total["expression"], &total["description"]),
        (&json!("84"), &json!("Grouped edit"))
    );

    let close_without_discard = runner.try_run("doc.close", json!({"docId": doc})).await;
    assert!(close_without_discard.is_err());
    assert_eq!(
        runner.run("doc.history", json!({"docId": doc})).await["dirty"],
        true
    );
    let closed = runner
        .run("doc.close", json!({"docId": doc, "discardChanges": true}))
        .await;
    assert_eq!(closed["closed"], true);
}

/// The single value of `EVALUATE ROW("n", <dax>)`.
async fn scalar(r: &Runner, doc: &str, dax: &str) -> Value {
    let q = r
        .run(
            "dax.query",
            json!({"docId": doc, "query": format!("EVALUATE ROW(\"n\", {dax})")}),
        )
        .await;
    q["tables"][0]["rows"][0][0].clone()
}

fn error_code(result: Result<Value, pbi_ops::OpError>) -> OpErrorCode {
    result.expect_err("the command must fail").code
}

async fn visual_position(r: &Runner, doc: &str, page: &str, visual: &str) -> Value {
    let visuals = r
        .run("report.visuals", json!({"docId": doc, "page": page}))
        .await;
    visuals["visuals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["name"] == visual)
        .unwrap_or_else(|| panic!("no visual {visual}"))["position"]
        .clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn rename_describe_and_move_through_the_registry() {
    let dir = tmp_dir("rename");
    let pbip = common::mini_pbip(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    let sum: i64 = (1..=60).sum();
    let amount = json!({"docId": doc, "table": "Sales", "column": "Amount", "newName": "Revenue"});

    // A dry run reports the rewrite and changes nothing.
    let mut dry = amount.clone();
    dry["dryRun"] = json!(true);
    let preview = r.run("model.object.rename", dry).await;
    assert_eq!(
        (
            &preview["dryRun"],
            &preview["changed"],
            &preview["revision"],
            &preview["kind"],
            &preview["oldName"]
        ),
        (
            &json!(true),
            &json!(false),
            &json!(0),
            &json!("column"),
            &json!("Amount")
        )
    );
    assert_eq!(
        preview["rewrites"].as_array().unwrap().len(),
        1,
        "{preview}"
    );
    assert_eq!(preview["rewrites"][0]["before"], "SUM(Sales[Amount])");
    assert_eq!(preview["rewrites"][0]["after"], "SUM(Sales[Revenue])");
    let measures = r.run("model.measures", json!({"docId": doc})).await;
    assert_eq!(
        measure(&measures, "Total")["expression"],
        "SUM(Sales[Amount])"
    );
    assert_eq!(
        r.run("doc.history", json!({"docId": doc})).await["dirty"],
        false
    );

    // The rename rewrites the measure and the report fields and keeps the data.
    let renamed = r.run("model.object.rename", amount.clone()).await;
    assert_eq!(
        (&renamed["changed"], &renamed["revision"], &renamed["dirty"]),
        (&json!(true), &json!(1), &json!(true))
    );
    assert_eq!(renamed["rewrites"], preview["rewrites"]);
    let measures = r.run("model.measures", json!({"docId": doc})).await;
    assert_eq!(
        measure(&measures, "Total")["expression"],
        "SUM(Sales[Revenue])"
    );
    assert_eq!(scalar(&r, &doc, "SUM(Sales[Revenue])").await, sum);
    assert_eq!(scalar(&r, &doc, "[Total]").await, sum);
    let tables = r.run("model.tables", json!({"docId": doc})).await;
    let sales = table(&tables["tables"], "Sales");
    assert_eq!(
        (&sales["rows"], &sales["loaded"]),
        (&json!(60), &json!(true))
    );
    let details = r
        .run("report.visuals", json!({"docId": doc, "page": "Details"}))
        .await;
    assert!(details.to_string().contains("\"Revenue\""), "{details}");
    let page = r
        .run("render.page", json!({"docId": doc, "page": "Details"}))
        .await;
    assert_eq!(page["ok"], true, "{}", page["visuals"]);

    // Invalid targets and names fail without a revision.
    let rename = |params: Value| r.try_run("model.object.rename", params);
    let conflict =
        json!({"docId": doc, "table": "Sales", "column": "Revenue", "newName": "Region"});
    assert_eq!(
        error_code(rename(conflict).await),
        OpErrorCode::InvalidParams
    );
    let unknown = json!({"docId": doc, "table": "Sales", "column": "Nope", "newName": "X"});
    assert_eq!(error_code(rename(unknown).await), OpErrorCode::NotFound);
    let both = json!({"docId": doc, "table": "Sales", "column": "Item", "measure": "Total", "newName": "X"});
    assert_eq!(error_code(rename(both).await), OpErrorCode::InvalidParams);
    let none = json!({"docId": doc, "newName": "X"});
    assert_eq!(error_code(rename(none).await), OpErrorCode::InvalidParams);
    let empty = json!({"docId": doc, "table": "Sales", "column": "Item", "newName": ""});
    assert_eq!(error_code(rename(empty).await), OpErrorCode::InvalidParams);
    assert_eq!(
        r.run("doc.history", json!({"docId": doc})).await["revision"],
        1
    );

    // By id: the measure, and the card that shows it.
    let total = measure(&measures, "Total")["id"].as_u64().unwrap();
    let by_id = r
        .run(
            "model.object.rename",
            json!({"docId": doc, "objectId": total, "newName": "Total Sales"}),
        )
        .await;
    assert_eq!(
        (&by_id["kind"], &by_id["revision"]),
        (&json!("measure"), &json!(2))
    );
    assert_eq!(scalar(&r, &doc, "[Total Sales]").await, sum);
    let overview = r
        .run("report.visuals", json!({"docId": doc, "page": "Overview"}))
        .await;
    assert!(
        overview.to_string().contains("\"Total Sales\""),
        "{overview}"
    );

    // Descriptions.
    let describe =
        json!({"docId": doc, "table": "Sales", "column": "Revenue", "text": "Net amount"});
    let described = r.run("model.object.setDescription", describe).await;
    assert_eq!(
        (&described["changed"], &described["revision"]),
        (&json!(true), &json!(3))
    );
    let column = |tables: &Value| {
        table(&tables["tables"], "Sales")["columns"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == "Revenue")
            .unwrap()
            .clone()
    };
    let tables = r.run("model.tables", json!({"docId": doc})).await;
    assert_eq!(column(&tables)["description"], "Net amount");
    r.run(
        "model.object.setDescription",
        json!({"docId": doc, "table": "Sales", "column": "Revenue"}),
    )
    .await;
    let tables = r.run("model.tables", json!({"docId": doc})).await;
    assert!(column(&tables).get("description").is_none());

    // Move and resize.
    let start = visual_position(&r, &doc, "Overview", "total").await;
    let moved = r
        .run(
            "report.visual.move",
            json!({"docId": doc, "visual": "total", "x": 20, "y": 70}),
        )
        .await;
    assert_eq!(
        (&moved["changed"], &moved["revision"]),
        (&json!(true), &json!(5))
    );
    assert_eq!(
        (&moved["position"]["x"], &moved["position"]["y"]),
        (&json!(20.0), &json!(70.0))
    );
    let resized = r
        .run(
            "report.visual.resize",
            json!({"docId": doc, "visual": "total", "width": 200, "height": 100}),
        )
        .await;
    assert_eq!(resized["revision"], 6);
    let now = visual_position(&r, &doc, "Overview", "total").await;
    assert_eq!(
        (&now["x"], &now["y"], &now["width"], &now["height"]),
        (&json!(20.0), &json!(70.0), &json!(200.0), &json!(100.0))
    );
    let bad_size = json!({"docId": doc, "visual": "total", "width": 0});
    assert_eq!(
        error_code(r.try_run("report.visual.resize", bad_size).await),
        OpErrorCode::InvalidParams
    );
    let nothing = json!({"docId": doc, "visual": "total"});
    assert_eq!(
        error_code(r.try_run("report.visual.move", nothing).await),
        OpErrorCode::InvalidParams
    );
    let missing = json!({"docId": doc, "visual": "nope", "x": 1});
    assert_eq!(
        error_code(r.try_run("report.visual.move", missing).await),
        OpErrorCode::NotFound
    );
    let rendered = r.run("render.page", json!({"docId": doc})).await;
    assert_eq!(rendered["ok"], true, "{}", rendered["visuals"]);

    // One group, one undo step; a target that does not resolve applies nothing.
    let failing = json!({"docId": doc, "edits": [
        {"type": "renameObject", "table": "Sales", "newName": "Orders"},
        {"type": "setVisualPosition", "visual": "nope", "x": 1}
    ]});
    assert_eq!(
        error_code(r.try_run("doc.applyEdits", failing).await),
        OpErrorCode::NotFound
    );
    let grouped = r
        .run(
            "doc.applyEdits",
            json!({"docId": doc, "edits": [
                {"type": "renameObject", "table": "Sales", "newName": "Orders"},
                {"type": "setVisualPosition", "visual": "bars", "x": 12, "height": 180}
            ]}),
        )
        .await;
    assert_eq!(
        (&grouped["changed"], &grouped["revision"]),
        (&json!(true), &json!(7))
    );
    assert_eq!(scalar(&r, &doc, "SUM(Orders[Revenue])").await, sum);
    let measures = r.run("model.measures", json!({"docId": doc})).await;
    assert_eq!(
        measure(&measures, "Total Sales")["expression"],
        "SUM(Orders[Revenue])"
    );
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(history["undoLabel"], "Apply document edits");

    // Undo everything: the original document, data and positions.
    for _ in 0..7 {
        r.run("doc.undo", json!({"docId": doc})).await;
    }
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(
        (&history["revision"], &history["dirty"]),
        (&json!(14), &json!(false))
    );
    let measures = r.run("model.measures", json!({"docId": doc})).await;
    assert_eq!(
        measure(&measures, "Total")["expression"],
        "SUM(Sales[Amount])"
    );
    assert_eq!(scalar(&r, &doc, "[Total]").await, sum);
    assert_eq!(visual_position(&r, &doc, "Overview", "total").await, start);

    // A caller-supplied label names the history step; an over-long one is refused.
    let total_id = measure(&measures, "Total")["id"].clone();
    let labelled = json!({"docId": doc, "label": "  Edit measure 'Total'  ", "edits": [
        {"type": "setDescription", "objectId": total_id, "text": "All sales"}
    ]});
    let out = r.run("doc.applyEdits", labelled).await;
    assert_eq!(out["changed"], true);
    assert!(out.get("warnings").is_none(), "{out}");
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(history["undoLabel"], "Edit measure 'Total'");
    r.run("doc.undo", json!({"docId": doc})).await;
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(history["redoLabel"], "Edit measure 'Total'");
    let long = json!({"docId": doc, "label": "x".repeat(201), "edits": [
        {"type": "setDescription", "objectId": total_id, "text": "All sales"}
    ]});
    assert_eq!(
        error_code(r.try_run("doc.applyEdits", long).await),
        OpErrorCode::InvalidParams
    );

    // A measure's DAX that does not parse is kept, with the warning model.measure.update gives.
    let broken = json!({"docId": doc, "edits": [
        {"type": "updateMeasure", "measureId": total_id, "expression": "SUM(Orders[Amount]"}
    ]});
    let out = r.run("doc.applyEdits", broken).await;
    assert_eq!(out["changed"], true);
    assert!(
        out["warnings"][0]
            .as_str()
            .is_some_and(|w| w.starts_with("the expression does not parse")),
        "{out}"
    );
    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(scalar(&r, &doc, "[Total]").await, sum);
}

#[tokio::test(flavor = "multi_thread")]
async fn measure_create_update_delete_through_the_registry() {
    let dir = tmp_dir("measures");
    let pbip = common::mini_pbip(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    let sum: i64 = (1..=60).sum();
    let original = r.run("model.measures", json!({"docId": doc})).await;
    let total = measure(&original, "Total")["id"].as_u64().unwrap();
    let number = |v: Value| v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"));

    // Dependents of a column (by name and by id) and of a table.
    let amount = r
        .run(
            "model.dependencies",
            json!({"docId": doc, "table": "Sales", "column": "Amount"}),
        )
        .await;
    assert_eq!(
        (
            &amount["kind"],
            &amount["table"],
            &amount["name"],
            &amount["revision"]
        ),
        (
            &json!("column"),
            &json!("Sales"),
            &json!("Amount"),
            &json!(0)
        )
    );
    let pairs = |out: &Value| -> Vec<(String, String)> {
        out["dependents"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| {
                (
                    d["location"].as_str().unwrap().to_owned(),
                    d["property"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    };
    let found = pairs(&amount);
    for (location, property) in [
        ("measure 'Sales'[Total]", "expression"),
        (
            "visual 'bars' (clusteredBarChart) on page 'Overview'",
            "fields",
        ),
        ("visual 'table' (tableEx) on page 'Details'", "fields"),
    ] {
        assert!(
            found
                .iter()
                .any(|(l, p)| l.starts_with(location) && p == property),
            "{location}: {found:?}"
        );
    }
    let by_id = r
        .run(
            "model.dependencies",
            json!({"docId": doc, "objectId": amount["objectId"]}),
        )
        .await;
    assert_eq!(by_id["dependents"], amount["dependents"]);
    let sales = r
        .run(
            "model.dependencies",
            json!({"docId": doc, "table": "Sales"}),
        )
        .await;
    assert_eq!(sales["kind"], "table");
    assert!(
        pairs(&sales).contains(&("measure 'Sales'[Total]".to_owned(), "expression".to_owned())),
        "{sales}"
    );
    let dependencies = |params: Value| r.try_run("model.dependencies", params);
    let missing = json!({"docId": doc, "table": "Sales", "column": "Nope"});
    assert_eq!(
        error_code(dependencies(missing).await),
        OpErrorCode::NotFound
    );
    let nothing = json!({"docId": doc});
    assert_eq!(
        error_code(dependencies(nothing).await),
        OpErrorCode::InvalidParams
    );

    // Create: a new id, a revision, and a measure that evaluates.
    let twice = r
        .run(
            "model.measure.create",
            json!({"docId": doc, "table": "Sales", "name": "Twice", "expression": "[Total] * 2", "formatString": "#,0"}),
        )
        .await;
    assert_eq!(
        (&twice["changed"], &twice["revision"], &twice["dirty"]),
        (&json!(true), &json!(1), &json!(true))
    );
    assert_eq!(
        (&twice["table"], &twice["name"]),
        (&json!("Sales"), &json!("Twice"))
    );
    assert_eq!(twice["warnings"], json!([]));
    let twice_id = twice["measureId"].as_u64().unwrap();
    assert_ne!(twice_id, total);
    assert_eq!(twice["changedObjectIds"], json!([twice_id]));
    assert_eq!(number(scalar(&r, &doc, "[Twice]").await), (2 * sum) as f64);
    let measures = r.run("model.measures", json!({"docId": doc})).await;
    assert_eq!(measure(&measures, "Twice")["formatString"], "#,0");

    // Invalid creates change nothing.
    let create = |params: Value| r.try_run("model.measure.create", params);
    for (name, table, expression, code) in [
        ("total", "Sales", "1", OpErrorCode::InvalidParams),
        ("Amount", "Sales", "1", OpErrorCode::InvalidParams),
        ("New", "Nope", "1", OpErrorCode::NotFound),
        ("New", "Sales", " ", OpErrorCode::InvalidParams),
    ] {
        let params = json!({"docId": doc, "table": table, "name": name, "expression": expression});
        assert_eq!(error_code(create(params).await), code, "{name} in {table}");
    }
    assert_eq!(
        r.run("doc.history", json!({"docId": doc})).await["revision"],
        1
    );

    // DAX that does not parse is kept, with a warning; delete it by id.
    let broken = r
        .run(
            "model.measure.create",
            json!({"docId": doc, "table": "Sales", "name": "Broken", "expression": "SUM("}),
        )
        .await;
    assert_eq!(broken["revision"], 2);
    assert_eq!(broken["warnings"].as_array().unwrap().len(), 1, "{broken}");
    let broken_id = broken["measureId"].as_u64().unwrap();
    let deleted = r
        .run(
            "model.measure.delete",
            json!({"docId": doc, "measureId": broken_id}),
        )
        .await;
    assert_eq!(
        (
            &deleted["revision"],
            &deleted["name"],
            &deleted["dependents"]
        ),
        (&json!(3), &json!("Broken"), &json!([]))
    );

    // Update patches only the given properties; an empty text clears one.
    let updated = r
        .run(
            "model.measure.update",
            json!({"docId": doc, "table": "Sales", "measure": "Twice", "formatString": "0.00", "description": "Two totals", "isHidden": true}),
        )
        .await;
    assert_eq!(updated["revision"], 4);
    let measures = r.run("model.measures", json!({"docId": doc})).await;
    let m = measure(&measures, "Twice");
    assert_eq!(
        (
            &m["expression"],
            &m["formatString"],
            &m["description"],
            &m["isHidden"]
        ),
        (
            &json!("[Total] * 2"),
            &json!("0.00"),
            &json!("Two totals"),
            &json!(true)
        )
    );
    let cleared = r
        .run(
            "model.measure.update",
            json!({"docId": doc, "measureId": twice_id, "formatString": ""}),
        )
        .await;
    assert_eq!(cleared["revision"], 5);
    let measures = r.run("model.measures", json!({"docId": doc})).await;
    assert!(measure(&measures, "Twice").get("formatString").is_none());
    let update = |params: Value| r.try_run("model.measure.update", params);
    let nothing = json!({"docId": doc, "measureId": twice_id});
    assert_eq!(
        error_code(update(nothing).await),
        OpErrorCode::InvalidParams
    );
    let both = json!({"docId": doc, "measureId": twice_id, "table": "Sales", "measure": "Twice", "isHidden": false});
    assert_eq!(error_code(update(both).await), OpErrorCode::InvalidParams);
    let gone = json!({"docId": doc, "measureId": broken_id, "isHidden": false});
    assert_eq!(error_code(update(gone).await), OpErrorCode::NotFound);

    // A dry run lists what uses the measure and changes nothing.
    let dry = r
        .run(
            "model.measure.delete",
            json!({"docId": doc, "table": "Sales", "measure": "Total", "dryRun": true}),
        )
        .await;
    assert_eq!(
        (&dry["dryRun"], &dry["changed"], &dry["revision"]),
        (&json!(true), &json!(false), &json!(5))
    );
    let dependents: Vec<(&str, &str)> = dry["dependents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                d["location"].as_str().unwrap(),
                d["property"].as_str().unwrap(),
            )
        })
        .collect();
    assert!(
        dependents.contains(&("measure 'Sales'[Twice]", "expression")),
        "{dependents:?}"
    );
    assert!(
        dependents.iter().any(|(location, property)| location
            .starts_with("visual 'total' (cardVisual) on page 'Overview'")
            && *property == "fields"),
        "{dependents:?}"
    );
    assert_eq!(scalar(&r, &doc, "[Total]").await, sum);

    // Delete proceeds despite the dependents; undo restores it with its id.
    let deleted = r
        .run(
            "model.measure.delete",
            json!({"docId": doc, "table": "Sales", "measure": "Total"}),
        )
        .await;
    assert_eq!(
        (
            &deleted["changed"],
            &deleted["revision"],
            &deleted["dryRun"]
        ),
        (&json!(true), &json!(6), &json!(false))
    );
    assert_eq!(deleted["dependents"], dry["dependents"]);
    let measures = r.run("model.measures", json!({"docId": doc})).await;
    assert!(!measures.to_string().contains("\"Total\""), "{measures}");
    let delete = |params: Value| r.try_run("model.measure.delete", params);
    let unknown = json!({"docId": doc, "measureId": 999_999});
    assert_eq!(error_code(delete(unknown).await), OpErrorCode::NotFound);
    let region = r
        .run(
            "model.object.rename",
            json!({"docId": doc, "table": "Sales", "column": "Region", "newName": "Area", "dryRun": true}),
        )
        .await["objectId"]
        .clone();
    let column = json!({"docId": doc, "measureId": region});
    assert_eq!(error_code(delete(column).await), OpErrorCode::InvalidParams);
    r.run("doc.undo", json!({"docId": doc})).await;
    let measures = r.run("model.measures", json!({"docId": doc})).await;
    assert_eq!(measure(&measures, "Total")["id"], total);
    assert_eq!(scalar(&r, &doc, "[Total]").await, sum);

    // In a group, with a fresh id; a failing edit applies nothing.
    let failing = json!({"docId": doc, "edits": [
        {"type": "createMeasure", "table": "Sales", "name": "Half", "expression": "[Total] / 2"},
        {"type": "deleteMeasure", "table": "Sales", "measure": "Nope"}
    ]});
    assert_eq!(
        error_code(r.try_run("doc.applyEdits", failing).await),
        OpErrorCode::NotFound
    );
    let grouped = r
        .run(
            "doc.applyEdits",
            json!({"docId": doc, "edits": [
                {"type": "createMeasure", "table": "Sales", "name": "Half", "expression": "[Total] / 2"},
                {"type": "updateMeasure", "measureId": twice_id, "isHidden": false},
                {"type": "deleteMeasure", "measureId": total}
            ]}),
        )
        .await;
    assert_eq!(
        (&grouped["changed"], &grouped["revision"]),
        (&json!(true), &json!(8))
    );
    let measures = r.run("model.measures", json!({"docId": doc})).await;
    let half = measure(&measures, "Half")["id"].as_u64().unwrap();
    assert!(![total, twice_id, broken_id].contains(&half), "{half}");
    assert_eq!(measure(&measures, "Twice")["isHidden"], false);

    // Undo everything: the original measures.
    for _ in 0..6 {
        r.run("doc.undo", json!({"docId": doc})).await;
    }
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(
        (&history["revision"], &history["dirty"], &history["canUndo"]),
        (&json!(14), &json!(false), &json!(false))
    );
    let measures = r.run("model.measures", json!({"docId": doc})).await;
    assert_eq!(measures["measures"], original["measures"]);
    assert_eq!(scalar(&r, &doc, "[Total]").await, sum);
}

/// M10.4: `model.measure.move` changes a measure's home table as one undo
/// step; report fields and `'Old'[Measure]` DAX references follow, and the
/// save writes the measure into the new table's file.
#[tokio::test(flavor = "multi_thread")]
async fn measure_move_through_the_registry() {
    let dir = tmp_dir("measure-move");
    let pbip = common::mini_pbip(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    let sum: i64 = (1..=60).sum();
    let created = r
        .run(
            "model.table.create",
            json!({"docId": doc, "name": "Metrics", "expression": "ROW(\"Share\", 1)"}),
        )
        .await;
    assert_eq!(created["revision"], 1, "{created}");
    let share = r
        .run(
            "model.measure.create",
            json!({"docId": doc, "table": "Sales", "name": "Share", "expression": "DIVIDE([Total], 'Sales'[Total])"}),
        )
        .await;
    assert_eq!(share["revision"], 2, "{share}");
    let total = measure(
        &r.run("model.measures", json!({"docId": doc})).await,
        "Total",
    )["id"]
        .as_u64()
        .unwrap();
    let mv = |params: Value| r.try_run("model.measure.move", params);

    // A dry run lists the DAX rewrite and changes nothing.
    let preview = r
        .run(
            "model.measure.move",
            json!({"docId": doc, "table": "Sales", "measure": "Total", "homeTable": "Metrics", "dryRun": true}),
        )
        .await;
    assert_eq!(
        (
            &preview["changed"],
            &preview["revision"],
            &preview["dryRun"],
            &preview["previousTable"],
            &preview["table"],
            &preview["name"]
        ),
        (
            &json!(false),
            &json!(2),
            &json!(true),
            &json!("Sales"),
            &json!("Metrics"),
            &json!("Total")
        )
    );
    assert_eq!(
        preview["rewrites"],
        json!([{"location": "measure 'Sales'[Share]", "property": "expression",
            "before": "DIVIDE([Total], 'Sales'[Total])", "after": "DIVIDE([Total], 'Metrics'[Total])"}])
    );
    let measures = r.run("model.measures", json!({"docId": doc})).await;
    assert_eq!(measure(&measures, "Total")["table"], "Sales");

    // The move: one undo step, the measure evaluates and the card follows.
    let moved = r
        .run(
            "model.measure.move",
            json!({"docId": doc, "measureId": total, "homeTable": "metrics"}),
        )
        .await;
    assert_eq!(
        (
            &moved["changed"],
            &moved["revision"],
            &moved["dirty"],
            &moved["table"],
            &moved["dryRun"]
        ),
        (
            &json!(true),
            &json!(3),
            &json!(true),
            &json!("Metrics"),
            &json!(false)
        )
    );
    assert_eq!(moved["rewrites"], preview["rewrites"]);
    let measures = r.run("model.measures", json!({"docId": doc})).await;
    assert_eq!(
        (
            &measure(&measures, "Total")["table"],
            &measure(&measures, "Share")["expression"]
        ),
        (
            &json!("Metrics"),
            &json!("DIVIDE([Total], 'Metrics'[Total])")
        )
    );
    assert_eq!(scalar(&r, &doc, "[Total]").await, sum);
    assert_eq!(scalar(&r, &doc, "'Metrics'[Total]").await, sum);
    assert_eq!(scalar(&r, &doc, "[Share]").await, 1.0);
    let overview = r
        .run("report.visuals", json!({"docId": doc, "page": "Overview"}))
        .await;
    assert!(overview.to_string().contains("Metrics.Total"), "{overview}");
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(history["undoLabel"], "Change home table");

    // Saved: the measure is in the new table's file and the card names it.
    r.run("doc.save", json!({"docId": doc})).await;
    let metrics = saved_table(dir.path(), "Metrics");
    let sales = saved_table(dir.path(), "Sales");
    assert!(
        metrics.contains("measure Total = SUM(Sales[Amount])"),
        "{metrics}"
    );
    assert!(!sales.contains("measure Total"), "{sales}");
    assert!(
        sales.contains("measure Share = DIVIDE([Total], 'Metrics'[Total])"),
        "{sales}"
    );
    let card = std::fs::read_to_string(
        dir.path()
            .join("Mini.Report/definition/pages/overview/visuals/total/visual.json"),
    )
    .unwrap();
    let card: Value = serde_json::from_str(&card).unwrap();
    let field = &card["visual"]["query"]["queryState"]["Data"]["projections"][0];
    assert_eq!(
        (
            &field["field"]["Measure"]["Expression"]["SourceRef"]["Entity"],
            &field["queryRef"]
        ),
        (&json!("Metrics"), &json!("Metrics.Total"))
    );

    // Undo and redo.
    r.run("doc.undo", json!({"docId": doc})).await;
    let measures = r.run("model.measures", json!({"docId": doc})).await;
    assert_eq!(
        (
            &measure(&measures, "Total")["table"],
            &measure(&measures, "Share")["expression"]
        ),
        (&json!("Sales"), &json!("DIVIDE([Total], 'Sales'[Total])"))
    );
    assert_eq!(scalar(&r, &doc, "[Share]").await, 1.0);
    let overview = r
        .run("report.visuals", json!({"docId": doc, "page": "Overview"}))
        .await;
    assert!(overview.to_string().contains("Sales.Total"), "{overview}");
    r.run("doc.redo", json!({"docId": doc})).await;
    let measures = r.run("model.measures", json!({"docId": doc})).await;
    assert_eq!(measure(&measures, "Total")["table"], "Metrics");

    // Back through doc.applyEdits; the same table changes nothing.
    let back = r
        .run(
            "doc.applyEdits",
            json!({"docId": doc, "edits": [{"type": "moveMeasure", "measureId": total, "homeTable": "Sales"}]}),
        )
        .await;
    assert_eq!(back["changed"], true, "{back}");
    let measures = r.run("model.measures", json!({"docId": doc})).await;
    assert_eq!(measure(&measures, "Total")["table"], "Sales");
    let revision = r.run("doc.history", json!({"docId": doc})).await["revision"].clone();
    let same = r
        .run(
            "model.measure.move",
            json!({"docId": doc, "measureId": total, "homeTable": "Sales"}),
        )
        .await;
    assert_eq!(
        (&same["changed"], &same["revision"]),
        (&json!(false), &revision)
    );

    // Refused: an unknown table, a column of the same name, not a measure.
    for (params, code) in [
        (
            json!({"docId": doc, "measureId": total, "homeTable": "Nope"}),
            OpErrorCode::NotFound,
        ),
        (
            json!({"docId": doc, "table": "Sales", "measure": "Share", "homeTable": "Metrics"}),
            OpErrorCode::InvalidParams,
        ),
        (
            json!({"docId": doc, "table": "Sales", "measure": "Nope", "homeTable": "Metrics"}),
            OpErrorCode::NotFound,
        ),
        (
            json!({"docId": doc, "homeTable": "Metrics"}),
            OpErrorCode::InvalidParams,
        ),
    ] {
        assert_eq!(error_code(mv(params.clone()).await), code, "{params}");
    }
    let tables = r.run("model.tables", json!({"docId": doc})).await;
    let region = table(&tables["tables"], "Sales")["columns"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Region")
        .unwrap()["id"]
        .clone();
    let column = json!({"docId": doc, "measureId": region, "homeTable": "Metrics"});
    assert_eq!(error_code(mv(column).await), OpErrorCode::InvalidParams);
    assert_eq!(
        r.run("doc.history", json!({"docId": doc})).await["revision"],
        revision
    );
}

/// A calculation group cannot be a measure's home table.
#[tokio::test(flavor = "multi_thread")]
async fn measure_move_refuses_a_calculation_group() {
    let Some(pbip) = fixture(PBIP) else {
        eprintln!("SKIP: {PBIP} missing");
        return;
    };
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let measures = r.run("model.measures", json!({"docId": doc})).await;
    let first = &measures["measures"][0];
    let refused = r
        .try_run(
            "model.measure.move",
            json!({"docId": doc, "measureId": first["id"], "homeTable": "Time Calc"}),
        )
        .await;
    let Err(err) = refused else {
        panic!("moved into a calculation group: {refused:?}");
    };
    assert_eq!(err.code, OpErrorCode::InvalidParams);
    assert!(err.message.contains("calculation group"), "{}", err.message);
    assert_eq!(
        r.run("doc.history", json!({"docId": doc})).await["revision"],
        0
    );
}

/// The `Entity` of every `kind` field (`Column`, `Measure`) named `property`
/// in a report JSON value.
fn field_entities(value: &Value, kind: &str, property: &str, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            if let Some(field) = map.get(kind)
                && field["Property"] == property
                && let Some(entity) = field["Expression"]["SourceRef"]["Entity"].as_str()
            {
                out.push(entity.to_owned());
            }
            for v in map.values() {
                field_entities(v, kind, property, out);
            }
        }
        Value::Array(items) => {
            for v in items {
                field_entities(v, kind, property, out);
            }
        }
        _ => {}
    }
}

/// The text of every file under `dir`.
fn tree_text(dir: &Path) -> String {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .map(|p| {
            if p.is_dir() {
                tree_text(&p)
            } else {
                std::fs::read_to_string(&p).unwrap_or_default()
            }
        })
        .collect()
}

/// Tables deleted after a measure moved out of them (and the measure deleted
/// too), renamed first, or with their name taken by another table: the save
/// goes through, the deleted table's other fields (the Overview's
/// report-level `Orders[Status]` filter) follow only its own renames, never
/// the table a measure moved to, and the moved `Sales YTD` names the table
/// it went to.
#[tokio::test(flavor = "multi_thread")]
async fn deleted_tables_keep_their_fields_through_moves_and_renames() {
    let Some(pbip) = fixture(PBIP) else {
        eprintln!("SKIP: {PBIP} missing");
        return;
    };
    let mv = |from: &str, to: &str| {
        let params = json!({"table": from, "measure": "Sales YTD", "homeTable": to});
        ("model.measure.move", params)
    };
    let delete_ytd = |table: &str| {
        let params = json!({"table": table, "measure": "Sales YTD"});
        ("model.measure.delete", params)
    };
    let delete = |table: &str| ("model.table.delete", json!({"table": table}));
    let rename = |table: &str, new_name: &str| {
        let params = json!({"table": table, "newName": new_name});
        ("model.object.rename", params)
    };
    let create = |name: &str| {
        let params = json!({"name": name, "expression": "ROW(\"x\", 1)"});
        ("model.table.create", params)
    };
    // (steps, the `Status` filter's table, `Sales YTD`'s table, a table no
    // field names any more and the one its fields name now)
    let cases = [
        (
            vec![mv("Orders", "Date"), delete("Orders")],
            "Orders",
            "Date",
            None,
        ),
        (
            vec![mv("Orders", "Date"), delete_ytd("Date"), delete("Orders")],
            "Orders",
            "Date",
            None,
        ),
        (
            vec![
                rename("Orders", "Orders Old"),
                create("Orders"),
                mv("Orders Old", "Orders"),
                delete("Orders Old"),
            ],
            "Orders Old",
            "Orders",
            None,
        ),
        (
            vec![
                mv("Orders", "Date"),
                rename("Orders", "Swap"),
                rename("Date", "Orders"),
                rename("Swap", "Date"),
                delete("Date"),
            ],
            "Date",
            "Orders",
            None,
        ),
        (
            vec![
                mv("Orders", "Date"),
                delete_ytd("Date"),
                delete("Orders"),
                rename("Stores", "Orders"),
            ],
            "Orders",
            "Date",
            Some(("Stores", "Orders")),
        ),
        (
            vec![
                mv("Orders", "Date"),
                rename("Orders", "Orders 2"),
                delete("Orders 2"),
            ],
            "Orders 2",
            "Date",
            None,
        ),
        (
            vec![rename("Orders", "Orders Old"), delete("Orders Old")],
            "Orders Old",
            "Orders Old",
            None,
        ),
        (
            vec![delete("Orders"), create("Orders")],
            "Orders",
            "Orders",
            None,
        ),
        (
            vec![mv("Orders", "Date"), delete("Orders"), create("Orders")],
            "Orders",
            "Date",
            None,
        ),
        // Only measures of `Targets` are on the reports.
        (
            vec![rename("Targets", "Targets Old"), delete("Targets Old")],
            "Orders",
            "Orders",
            Some(("Targets", "Targets Old")),
        ),
    ];
    for (i, (steps, status_table, ytd_table, renamed)) in cases.into_iter().enumerate() {
        let r = Runner::new();
        let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
        for (command, mut params) in steps {
            params["docId"] = json!(doc);
            r.run(command, params).await;
        }
        let dir = tmp_dir("pbi-ops-deleted-table-");
        let out = r
            .run("doc.saveAs", json!({"docId": doc, "outDir": dir.path()}))
            .await;
        assert_eq!(out["warnings"], json!([]), "case {i}: {out}");
        let overview = dir
            .path()
            .join("Acme Outfitters - Overview.Report/definition");
        let report: Value =
            serde_json::from_str(&std::fs::read_to_string(overview.join("report.json")).unwrap())
                .unwrap();
        let mut status = Vec::new();
        field_entities(&report, "Column", "Status", &mut status);
        status.dedup();
        assert_eq!(status, [status_table], "case {i}");
        let visual = std::fs::read_to_string(
            overview.join("pages/de11804d145ce7e78111/visuals/24f8ad03f5a0230faab0/visual.json"),
        )
        .unwrap();
        assert!(
            visual.contains(&format!("\"queryRef\": \"{ytd_table}.Sales YTD\"")),
            "case {i}: {visual}"
        );
        if let Some((was, now)) = renamed {
            let text = tree_text(dir.path());
            assert!(
                !text.contains(&format!("\"Entity\": \"{was}\"")),
                "case {i}"
            );
            assert!(text.contains(&format!("\"Entity\": \"{now}\"")), "case {i}");
        }
    }
}

/// A moved measure keeps its value: what its DAX resolved against its old
/// home table (unqualified columns, `COUNTROWS()`) names that table.
#[tokio::test(flavor = "multi_thread")]
async fn moving_a_measure_keeps_its_value() {
    let dir = tmp_dir("measure-move-value");
    let pbip = common::mini_pbip(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    // The new home table has an [Amount] column of its own and one row.
    r.run(
        "model.table.create",
        json!({"docId": doc, "name": "Targets", "expression": "ROW(\"Amount\", 1000)"}),
    )
    .await;
    let measures = [
        ("Top", "MAX([Amount])", "MAX(Sales[Amount])", 60.0),
        ("Rows", "COUNTROWS()", "COUNTROWS(Sales)", 60.0),
        (
            "Big",
            "SUMX(FILTER(Sales, [Amount] > 30), [Amount])",
            "SUMX(FILTER(Sales, Sales[Amount] > 30), Sales[Amount])",
            1365.0,
        ),
    ];
    for (name, expression, _, _) in measures {
        r.run(
            "model.measure.create",
            json!({"docId": doc, "table": "Sales", "name": name, "expression": expression}),
        )
        .await;
    }
    let check = async |table: &str, qualified: bool| {
        let all = r.run("model.measures", json!({"docId": doc})).await;
        for (name, before, after, value) in measures {
            let m = measure(&all, name);
            let expression = if qualified { after } else { before };
            assert_eq!(
                (&m["table"], &m["expression"]),
                (&json!(table), &json!(expression))
            );
            let got = scalar(&r, &doc, &format!("[{name}]")).await;
            assert_eq!(got.as_f64(), Some(value), "[{name}] in {table}: {got}");
        }
    };
    check("Sales", false).await;

    let preview = r
        .run(
            "model.measure.move",
            json!({"docId": doc, "table": "Sales", "measure": "Top", "homeTable": "Targets", "dryRun": true}),
        )
        .await;
    assert_eq!(
        (&preview["rewrites"], &preview["warnings"]),
        (
            &json!([{"location": "measure 'Targets'[Top]", "property": "expression",
                "before": "MAX([Amount])", "after": "MAX(Sales[Amount])"}]),
            &json!([])
        )
    );
    for (name, ..) in measures {
        r.run(
            "model.measure.move",
            json!({"docId": doc, "table": "Sales", "measure": name, "homeTable": "Targets"}),
        )
        .await;
    }
    check("Targets", true).await;
    for _ in measures {
        r.run("doc.undo", json!({"docId": doc})).await;
    }
    check("Sales", false).await;
    r.run("doc.redo", json!({"docId": doc})).await;
    let all = r.run("model.measures", json!({"docId": doc})).await;
    assert_eq!(measure(&all, "Top")["expression"], "MAX(Sales[Amount])");
}

#[tokio::test(flavor = "multi_thread")]
async fn renaming_line_amount_keeps_the_expected_values() {
    let (Some(pbip), Some(map), Some(exp)) = (fixture(PBIP), fixture(BLOB_MAP), expected()) else {
        return;
    };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "source": "query", "autoRefresh": false}))
        .await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");

    let renamed = r
        .run(
            "model.object.rename",
            json!({"docId": doc, "table": "Orders", "column": "Line Amount", "newName": "Line Total"}),
        )
        .await;
    assert_eq!(renamed["changed"], true);
    let locations: Vec<&str> = renamed["rewrites"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["location"].as_str().unwrap())
        .collect();
    for object in ["Total Sales", "Lifetime Sales", "Order Size"] {
        assert!(
            locations.iter().any(|l| l.contains(object)),
            "{object} not rewritten: {locations:?}"
        );
    }
    // No DAX still names the old column.
    let measures = r.run("model.measures", json!({"docId": doc})).await;
    let tables = r.run("model.tables", json!({"docId": doc})).await;
    for text in [measures.to_string(), tables["tables"].to_string()] {
        assert!(!text.contains("[Line Amount]"), "a DAX reference was left");
    }

    // The loaded data follows the rename, and a refresh reloads it under the new name.
    let check = |all: &Value| {
        assert_eq!(all["ok"], true);
        for (name, _, formatted) in exp.measures() {
            assert_eq!(measure(all, name)["formatted"], formatted, "{name}");
        }
    };
    check(&r.run("measures.values", json!({"docId": doc})).await);
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    for (name, rows) in exp.row_counts() {
        assert_eq!(table(&refresh["tables"], name)["rows"], rows, "{name}");
    }
    check(&r.run("measures.values", json!({"docId": doc})).await);
    let stores = r
        .run("measures.values", json!({"docId": doc, "report": "Stores"}))
        .await;
    for (name, _, formatted) in exp.report_measures("Stores") {
        assert_eq!(measure(&stores, name)["display"], formatted, "{name}");
    }
    let render = r
        .run("render.page", json!({"docId": doc, "report": "Stores"}))
        .await;
    assert_eq!(render["ok"], true, "{}", render["visuals"]);
    let card = exp.card("Stores", "Store Performance", "kpis", "Total Sales");
    assert!(
        render["svg"]
            .as_str()
            .unwrap()
            .contains(&format!(">{card}<")),
        "no {card} on the page"
    );
}

/// The relationship of `out` (`model.relationships`) between `from` and `to`
/// (`Table[Column]`).
fn relationship<'a>(out: &'a Value, from: (&str, &str), to: (&str, &str)) -> &'a Value {
    out["relationships"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| {
            (
                &r["from"]["table"],
                &r["from"]["column"],
                &r["to"]["table"],
                &r["to"]["column"],
            ) == (&json!(from.0), &json!(from.1), &json!(to.0), &json!(to.1))
        })
        .unwrap_or_else(|| panic!("no relationship {from:?} → {to:?}: {out}"))
}

/// Relationship create and delete on the example: filters follow at once,
/// undo restores them, and USERELATIONSHIP users are the dependents.
#[tokio::test(flavor = "multi_thread")]
async fn relationship_create_and_delete_through_the_registry() {
    let (Some(pbip), Some(map)) = (fixture(PBIP), fixture(BLOB_MAP)) else {
        eprintln!("SKIP: {PBIP} missing");
        return;
    };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "source": "query", "autoRefresh": false}))
        .await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    let number = |v: Value| v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"));
    let total = number(scalar(&r, &doc, "[Total Sales]").await);
    // The smallest region's sales: below the total while Stores filters Orders.
    let smallest_region = "MINX(VALUES(Stores[Region]), CALCULATE([Total Sales]))";
    let filtered = number(scalar(&r, &doc, smallest_region).await);
    assert!(filtered < total, "{filtered} vs {total}");

    let all = r.run("model.relationships", json!({"docId": doc})).await;
    assert_eq!(all["relationships"].as_array().unwrap().len(), 8, "{all}");
    let stores = relationship(&all, ("Orders", "Store ID"), ("Stores", "Store ID")).clone();
    let stores_id = stores["relationshipId"].as_u64().unwrap();
    let shipped = relationship(&all, ("Orders", "Ship Date"), ("Date", "Date"));
    let shipped_id = shipped["relationshipId"].as_u64().unwrap();
    assert_eq!(shipped["isActive"], false);

    // The inactive relationship is used by USERELATIONSHIP: its dependent.
    let dry = r
        .run(
            "model.relationship.delete",
            json!({"docId": doc, "relationshipId": shipped_id, "dryRun": true}),
        )
        .await;
    assert_eq!(
        (&dry["changed"], &dry["revision"], &dry["dryRun"]),
        (&json!(false), &json!(0), &json!(true))
    );
    assert_eq!(
        dry["dependents"],
        json!([{"location": "measure 'Orders'[Shipped Sales]", "property": "expression", "kind": "measure"}])
    );
    let uses = r
        .run(
            "model.dependencies",
            json!({"docId": doc, "objectId": shipped_id}),
        )
        .await;
    assert_eq!(
        (&uses["kind"], &uses["table"], &uses["dependents"]),
        (&json!("relationship"), &json!("Orders"), &dry["dependents"])
    );

    // Orders → Products is the only path between them: the visuals with
    // fields on both sides lose their filter, so they are its dependents.
    let products = relationship(&all, ("Orders", "Product ID"), ("Products", "Product ID"));
    let dry = r
        .run(
            "model.relationship.delete",
            json!({"docId": doc, "relationshipId": products["relationshipId"], "dryRun": true}),
        )
        .await;
    let visuals = dry["dependents"].as_array().unwrap();
    assert!(!visuals.is_empty(), "{dry}");
    for v in visuals {
        assert_eq!(
            (&v["kind"], &v["property"]),
            (&json!("visual"), &json!("filterPath")),
            "{dry}"
        );
        let location = v["location"].as_str().unwrap();
        assert!(
            location.starts_with("visual '") && location.contains(" on page '"),
            "{v}"
        );
    }

    // Delete by name: Stores no longer filters Orders; undo restores it.
    let deleted = r
        .run(
            "model.relationship.delete",
            json!({"docId": doc, "name": stores["name"].as_str().unwrap().to_uppercase()}),
        )
        .await;
    assert_eq!(
        (
            &deleted["changed"],
            &deleted["revision"],
            &deleted["relationshipId"],
            &deleted["dependents"]
        ),
        (&json!(true), &json!(1), &json!(stores_id), &json!([]))
    );
    assert_eq!(
        (&deleted["from"], &deleted["to"]),
        (&stores["from"], &stores["to"])
    );
    assert_eq!(number(scalar(&r, &doc, smallest_region).await), total);
    let after = r.run("model.relationships", json!({"docId": doc})).await;
    assert_eq!(after["relationships"].as_array().unwrap().len(), 7);
    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(number(scalar(&r, &doc, smallest_region).await), filtered);
    let restored = r.run("model.relationships", json!({"docId": doc})).await;
    assert_eq!(restored, all, "undo restores it in place with its id");

    // Delete, then create it again (names as typed, case-insensitive): a
    // new id and a GUID name; the filters follow at once.
    r.run(
        "model.relationship.delete",
        json!({"docId": doc, "relationshipId": stores_id}),
    )
    .await;
    let created = r
        .run(
            "model.relationship.create",
            json!({"docId": doc, "from": {"table": "orders", "column": "store id"}, "to": {"table": "STORES", "column": "Store ID"}}),
        )
        .await;
    assert_eq!(
        (
            &created["changed"],
            &created["revision"],
            &created["warnings"]
        ),
        (&json!(true), &json!(4), &json!([]))
    );
    assert_eq!(
        (&created["from"], &created["to"]),
        (&stores["from"], &stores["to"])
    );
    let created_id = created["relationshipId"].as_u64().unwrap();
    assert_ne!(created_id, stores_id);
    assert_eq!(created["changedObjectIds"], json!([created_id]));
    let name = created["name"].as_str().unwrap();
    assert_eq!(
        name.split('-').map(str::len).collect::<Vec<_>>(),
        [8, 4, 4, 4, 12],
        "{name}"
    );
    assert_eq!(number(scalar(&r, &doc, smallest_region).await), filtered);
    let now = r.run("model.relationships", json!({"docId": doc})).await;
    let new = relationship(&now, ("Orders", "Store ID"), ("Stores", "Store ID"));
    assert_eq!(
        (
            &new["relationshipId"],
            &new["fromCardinality"],
            &new["toCardinality"],
            &new["crossFilteringBehavior"],
            &new["isActive"]
        ),
        (
            &json!(created_id),
            &json!("many"),
            &json!("one"),
            &json!("oneDirection"),
            &json!(true)
        )
    );

    // Invalid relationships change nothing.
    let create = |params: Value| r.try_run("model.relationship.create", params);
    let end = |t: &str, c: &str| json!({"table": t, "column": c});
    for (from, to, active, why) in [
        (
            end("Orders", "Order Date"),
            end("Date", "Date"),
            true,
            "same columns",
        ),
        (
            end("Date", "Date"),
            end("Orders", "Ship Date"),
            false,
            "same columns, reversed",
        ),
        (
            end("Orders", "Due Date"),
            end("Date", "Date"),
            false,
            "no such column",
        ),
        (
            end("Orders", "Order ID"),
            end("Orders", "Store ID"),
            false,
            "one table",
        ),
        (
            end("Orders", "Customer ID"),
            end("Stores", "Store Name"),
            true,
            "second active relationship between two tables",
        ),
    ] {
        let params = json!({"docId": doc, "from": from, "to": to, "isActive": active});
        assert_eq!(
            error_code(create(params).await),
            OpErrorCode::InvalidParams,
            "{why}"
        );
    }
    let taken = json!({"docId": doc, "from": end("Customers", "State"), "to": end("Stores", "State"), "isActive": false, "name": name.to_uppercase()});
    assert_eq!(error_code(create(taken).await), OpErrorCode::InvalidParams);
    let delete = |params: Value| r.try_run("model.relationship.delete", params);
    let unknown = json!({"docId": doc, "relationshipId": 999_999});
    assert_eq!(error_code(delete(unknown).await), OpErrorCode::NotFound);
    let not_one = json!({"docId": doc, "relationshipId": created_id, "name": name});
    assert_eq!(
        error_code(delete(not_one).await),
        OpErrorCode::InvalidParams
    );
    let orders = r
        .run(
            "model.dependencies",
            json!({"docId": doc, "table": "Orders"}),
        )
        .await["objectId"]
        .clone();
    let a_table = json!({"docId": doc, "relationshipId": orders});
    assert_eq!(
        error_code(delete(a_table).await),
        OpErrorCode::InvalidParams
    );
    assert_eq!(
        r.run("doc.history", json!({"docId": doc})).await["revision"],
        4
    );

    // Two online stores have no state: Desktop refuses blanks on the one
    // side (the value named); many-to-many is created.
    let states = json!({"docId": doc, "from": end("Customers", "State"), "to": end("Stores", "State"), "isActive": false});
    let err = create(states.clone()).await.unwrap_err();
    assert_eq!(err.code, OpErrorCode::InvalidParams);
    assert!(
        err.message
            .contains("Stores[State] has 2 blank value(s), and the one side of Customers[State] → Stores[State] cannot have blanks"),
        "{}",
        err.message
    );
    let mut many = states;
    many["toCardinality"] = json!("many");
    let states = r.run("model.relationship.create", many).await;
    assert_eq!(states["changed"], true, "{states}");
    assert_eq!(states["toCardinality"], "many");

    // In a group: one undo step; a failing edit applies nothing.
    let failing = json!({"docId": doc, "edits": [
        {"type": "deleteRelationship", "relationshipId": created_id},
        {"type": "deleteRelationship", "name": "nope"}
    ]});
    assert_eq!(
        error_code(r.try_run("doc.applyEdits", failing).await),
        OpErrorCode::NotFound
    );
    // Stores filtering Orders back would give Date a second path to Targets
    // (through Orders and Stores): Targets[Month] goes inactive with it.
    let targets_month =
        relationship(&all, ("Targets", "Month"), ("Date", "Date"))["relationshipId"].clone();
    let grouped = r
        .run(
            "doc.applyEdits",
            json!({"docId": doc, "edits": [
                {"type": "deleteRelationship", "relationshipId": created_id},
                {"type": "updateRelationship", "relationshipId": targets_month, "isActive": false},
                {"type": "createRelationship", "from": end("Orders", "Store ID"), "to": end("Stores", "Store ID"), "crossFilteringBehavior": "bothDirections"}
            ]}),
        )
        .await;
    assert_eq!(
        (&grouped["changed"], &grouped["revision"]),
        (&json!(true), &json!(6))
    );
    let now = r.run("model.relationships", json!({"docId": doc})).await;
    let both = relationship(&now, ("Orders", "Store ID"), ("Stores", "Store ID"));
    assert_eq!(both["crossFilteringBehavior"], "bothDirections");
    assert_eq!(number(scalar(&r, &doc, smallest_region).await), filtered);

    // Undo everything: the original relationships and values.
    for _ in 0..4 {
        r.run("doc.undo", json!({"docId": doc})).await;
    }
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(history["dirty"], false);
    assert_eq!(
        r.run("model.relationships", json!({"docId": doc})).await,
        all
    );
    assert_eq!(number(scalar(&r, &doc, smallest_region).await), filtered);
}

/// Relationship update on the example: cross-filter direction, the active
/// relationship and cardinality change what the engine computes at once.
#[tokio::test(flavor = "multi_thread")]
async fn relationship_update_through_the_registry() {
    let (Some(pbip), Some(map)) = (fixture(PBIP), fixture(BLOB_MAP)) else {
        eprintln!("SKIP: {PBIP} missing");
        return;
    };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "source": "query", "autoRefresh": false}))
        .await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    let number = |v: Value| v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"));
    let all = r.run("model.relationships", json!({"docId": doc})).await;
    let customers = relationship(
        &all,
        ("Orders", "Customer ID"),
        ("Customers", "Customer ID"),
    );
    let customers_id = customers["relationshipId"].as_u64().unwrap();
    assert_eq!(customers["crossFilteringBehavior"], "bothDirections");
    let order_date = relationship(&all, ("Orders", "Order Date"), ("Date", "Date"));
    let order_date_name = order_date["name"].as_str().unwrap().to_owned();
    let ship_date = relationship(&all, ("Orders", "Ship Date"), ("Date", "Date"));
    let ship_date_id = ship_date["relationshipId"].as_u64().unwrap();
    let stores = relationship(&all, ("Orders", "Store ID"), ("Stores", "Store ID"));
    let stores_id = stores["relationshipId"].as_u64().unwrap();

    // Orders filters Customers both ways: a product's buyers are fewer than
    // all customers. One direction: every product sees every customer.
    let customers_all = number(scalar(&r, &doc, "COUNTROWS(Customers)").await);
    let fewest_buyers = "MINX(VALUES(Products[Product ID]), CALCULATE(COUNTROWS(Customers)))";
    let buyers = number(scalar(&r, &doc, fewest_buyers).await);
    assert!(buyers < customers_all, "{buyers} vs {customers_all}");
    let one_way = r
        .run(
            "model.relationship.update",
            json!({"docId": doc, "relationshipId": customers_id, "crossFilteringBehavior": "oneDirection"}),
        )
        .await;
    assert_eq!(
        (
            &one_way["changed"],
            &one_way["revision"],
            &one_way["changedObjectIds"],
            &one_way["crossFilteringBehavior"],
            &one_way["warnings"]
        ),
        (
            &json!(true),
            &json!(1),
            &json!([customers_id]),
            &json!("oneDirection"),
            &json!([])
        )
    );
    assert_eq!(number(scalar(&r, &doc, fewest_buyers).await), customers_all);
    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(number(scalar(&r, &doc, fewest_buyers).await), buyers);

    // Ship Date cannot be active next to Order Date; swapped in one group,
    // dates filter Orders by ship date, as USERELATIONSHIP did.
    let by_date = |m: &str| format!("SUMX(VALUES('Date'[Date]), CALCULATE({m}))");
    let ordered = number(scalar(&r, &doc, &by_date("[Total Sales]")).await);
    let shipped = number(scalar(&r, &doc, &by_date("[Shipped Sales]")).await);
    assert!(shipped < ordered, "{shipped} vs {ordered}");
    let activate = json!({"docId": doc, "relationshipId": ship_date_id, "isActive": true});
    assert_eq!(
        error_code(r.try_run("model.relationship.update", activate).await),
        OpErrorCode::InvalidParams
    );
    let swapped = r
        .run(
            "doc.applyEdits",
            json!({"docId": doc, "edits": [
                {"type": "updateRelationship", "name": order_date_name, "isActive": false},
                {"type": "updateRelationship", "relationshipId": ship_date_id, "isActive": true}
            ]}),
        )
        .await;
    assert_eq!(
        (&swapped["changed"], &swapped["revision"]),
        (&json!(true), &json!(3))
    );
    assert_eq!(
        number(scalar(&r, &doc, &by_date("[Total Sales]")).await),
        shipped
    );

    // Many-to-many: the same values here (Store ID is unique in Stores).
    let smallest_region = "MINX(VALUES(Stores[Region]), CALCULATE([Total Sales]))";
    let filtered = number(scalar(&r, &doc, smallest_region).await);
    let many = r
        .run(
            "model.relationship.update",
            json!({"docId": doc, "relationshipId": stores_id, "toCardinality": "many"}),
        )
        .await;
    assert_eq!(
        (
            &many["revision"],
            &many["fromCardinality"],
            &many["toCardinality"]
        ),
        (&json!(4), &json!("many"), &json!("many"))
    );
    assert_eq!(number(scalar(&r, &doc, smallest_region).await), filtered);

    // Invalid updates change nothing.
    let update = |params: Value| r.try_run("model.relationship.update", params);
    let security = json!({"docId": doc, "relationshipId": stores_id, "securityFilteringBehavior": "bothDirections"});
    assert_eq!(
        error_code(update(security).await),
        OpErrorCode::InvalidParams
    );
    let nothing = json!({"docId": doc, "relationshipId": stores_id});
    assert_eq!(
        error_code(update(nothing).await),
        OpErrorCode::InvalidParams
    );
    let unknown = json!({"docId": doc, "name": "nope", "isActive": false});
    assert_eq!(error_code(update(unknown).await), OpErrorCode::NotFound);
    let wrong =
        json!({"docId": doc, "relationshipId": stores_id, "crossFilteringBehavior": "automatic"});
    assert_eq!(error_code(update(wrong).await), OpErrorCode::InvalidParams);
    assert_eq!(
        r.run("doc.history", json!({"docId": doc})).await["revision"],
        4
    );

    // Both ways would give Date a second path to Targets (through Orders and
    // Stores): refused while Targets[Month] is active. Then both ways, with
    // security filters both ways too, in one edit.
    let both = json!({"docId": doc, "relationshipId": stores_id, "crossFilteringBehavior": "bothDirections"});
    assert_eq!(error_code(update(both).await), OpErrorCode::InvalidParams);
    let targets_month =
        relationship(&all, ("Targets", "Month"), ("Date", "Date"))["relationshipId"].clone();
    r.run(
        "model.relationship.update",
        json!({"docId": doc, "relationshipId": targets_month, "isActive": false}),
    )
    .await;
    let secure = r
        .run(
            "model.relationship.update",
            json!({"docId": doc, "relationshipId": stores_id, "crossFilteringBehavior": "bothDirections", "securityFilteringBehavior": "bothDirections"}),
        )
        .await;
    assert_eq!(
        (
            &secure["crossFilteringBehavior"],
            &secure["securityFilteringBehavior"]
        ),
        (&json!("bothDirections"), &json!("bothDirections"))
    );

    // Undo everything: the original relationships and values.
    for _ in 0..4 {
        r.run("doc.undo", json!({"docId": doc})).await;
    }
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(history["dirty"], false);
    assert_eq!(
        r.run("model.relationships", json!({"docId": doc})).await,
        all
    );
    assert_eq!(
        number(scalar(&r, &doc, &by_date("[Total Sales]")).await),
        ordered
    );
    assert_eq!(number(scalar(&r, &doc, fewest_buyers).await), buyers);
}

/// Acceptance for `doc.saveAs`: the example with a column rename, saved as a new
/// project, reopened in a fresh workspace and refreshed through the blob map, gives
/// every expected value.
#[tokio::test(flavor = "multi_thread")]
async fn save_as_project_keeps_the_expected_values() {
    let (Some(pbip), Some(map), Some(exp)) = (fixture(PBIP), fixture(BLOB_MAP), expected()) else {
        return;
    };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "source": "query", "autoRefresh": false}))
        .await;
    r.run(
        "model.object.rename",
        json!({"docId": doc, "table": "Orders", "column": "Line Amount", "newName": "Line Total"}),
    )
    .await;
    let dir = tmp_dir("pbi-ops-save-as-");
    let out = r
        .run("doc.saveAs", json!({"docId": doc, "outDir": dir.path()}))
        .await;
    assert_eq!(
        (&out["previousFormat"], &out["warnings"]),
        (&json!("pbip"), &json!([])),
        "{out}"
    );

    let fresh = Runner::new();
    let saved = fresh
        .open(json!({
            "path": dir.path().join(out["pbipFile"].as_str().unwrap()),
            "blobMap": map,
            "source": "query",
            "autoRefresh": false
        }))
        .await;
    let measures = fresh.run("model.measures", json!({"docId": saved})).await;
    let text = measures.to_string();
    assert!(
        text.contains("[Line Total]") && !text.contains("[Line Amount]"),
        "the rename is saved"
    );
    let refresh = fresh.run("data.refresh", json!({"docId": saved})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    for (name, rows) in exp.row_counts() {
        assert_eq!(table(&refresh["tables"], name)["rows"], rows, "{name}");
    }
    let all = fresh.run("measures.values", json!({"docId": saved})).await;
    assert_eq!(all["ok"], true);
    for (name, _, formatted) in exp.measures() {
        assert_eq!(measure(&all, name)["formatted"], formatted, "{name}");
    }
    let render = fresh
        .run("render.page", json!({"docId": saved, "report": "Stores"}))
        .await;
    assert_eq!(render["ok"], true, "{}", render["visuals"]);
    let card = exp.card("Stores", "Store Performance", "kpis", "Total Sales");
    assert!(
        render["svg"]
            .as_str()
            .unwrap()
            .contains(&format!(">{card}<")),
        "no {card} on the page"
    );
}

/// The PBIT half of M6 acceptance 6: the example with a column rename, saved as a
/// template, reopened in a fresh workspace and refreshed through the blob map, gives
/// every expected value.
#[tokio::test(flavor = "multi_thread")]
async fn save_as_template_keeps_the_expected_values() {
    let (Some(pbip), Some(map), Some(exp)) = (fixture(PBIP), fixture(BLOB_MAP), expected()) else {
        return;
    };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "source": "query", "autoRefresh": false}))
        .await;
    r.run(
        "model.object.rename",
        json!({"docId": doc, "table": "Orders", "column": "Line Amount", "newName": "Line Total"}),
    )
    .await;
    let stores = exp.report("Stores");
    let dir = tmp_dir("pbi-ops-save-as-pbit-");
    // A template's one report takes the file's name.
    let pbit = dir.path().join("Stores.pbit");
    r.run(
        "convert.pbit",
        json!({"docId": doc, "outPath": pbit, "report": stores["report"]}),
    )
    .await;

    let fresh = Runner::new();
    let saved = fresh
        .open(json!({"path": pbit, "blobMap": map, "source": "query", "autoRefresh": false}))
        .await;
    let measures = fresh.run("model.measures", json!({"docId": saved})).await;
    let text = measures.to_string();
    assert!(
        text.contains("[Line Total]") && !text.contains("[Line Amount]"),
        "the rename is in the template"
    );
    let refresh = fresh.run("data.refresh", json!({"docId": saved})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    for (name, rows) in exp.row_counts() {
        assert_eq!(table(&refresh["tables"], name)["rows"], rows, "{name}");
    }
    let all = fresh.run("measures.values", json!({"docId": saved})).await;
    assert_eq!(all["ok"], true);
    for (name, _, formatted) in exp.measures() {
        assert_eq!(measure(&all, name)["formatted"], formatted, "{name}");
    }
    let render = fresh
        .run("render.page", json!({"docId": saved, "report": "Stores"}))
        .await;
    assert_eq!(render["ok"], true, "{}", render["visuals"]);
    let card = exp.card("Stores", "Store Performance", "kpis", "Total Sales");
    assert!(
        render["svg"]
            .as_str()
            .unwrap()
            .contains(&format!(">{card}<")),
        "no {card} on the page"
    );
}

async fn expression_names(r: &Runner, doc: &str) -> Vec<String> {
    let inspect = r.run("doc.inspect", json!({"docId": doc})).await;
    inspect["model"]["expressions"]
        .as_array()
        .unwrap_or_else(|| panic!("no expressions: {inspect}"))
        .iter()
        .map(|e| e["name"].as_str().unwrap().to_owned())
        .collect()
}

/// M6.7: renaming queries rewrites the M that names them; a refresh of the
/// renamed example gives every expected value, and undo and redo restore it.
#[tokio::test(flavor = "multi_thread")]
async fn query_renames_rewrite_m_and_keep_the_expected_values() {
    let (Some(pbip), Some(map), Some(exp)) = (fixture(PBIP), fixture(BLOB_MAP), expected()) else {
        return;
    };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "source": "query", "autoRefresh": false}))
        .await;
    let names = ["StorageContainerUrl", "fnCleanKey", "fnParseNames"];
    assert_eq!(expression_names(&r, &doc).await, names);

    let url = json!({"docId": doc, "expression": "StorageContainerUrl", "newName": "Storage URL"});
    let mut dry = url.clone();
    dry["dryRun"] = json!(true);
    let preview = r.run("model.object.rename", dry).await;
    assert_eq!(
        (
            &preview["kind"],
            &preview["table"],
            &preview["changed"],
            &preview["rewrites"],
            &preview["warnings"]
        ),
        (
            &json!("expression"),
            &json!(""),
            &json!(false),
            &json!([]),
            &json!([])
        ),
        "{preview}"
    );
    let rewrites = preview["mRewrites"].as_array().unwrap();
    // Every imported CSV table reads the container.
    assert_eq!(rewrites.len(), 7, "{preview}");
    for w in rewrites {
        assert!(
            w["location"].as_str().unwrap().starts_with("table '"),
            "{w}"
        );
        assert_eq!(w["property"], "source");
        let (before, after) = (w["before"].as_str().unwrap(), w["after"].as_str().unwrap());
        assert_eq!(
            after,
            before.replace(
                "AzureStorage.Blobs(StorageContainerUrl)",
                "AzureStorage.Blobs(#\"Storage URL\")"
            )
        );
        assert_ne!(before, after);
    }
    assert_eq!(expression_names(&r, &doc).await, names);

    let renamed = r.run("model.object.rename", url).await;
    assert_eq!(
        (&renamed["changed"], &renamed["revision"]),
        (&json!(true), &json!(1))
    );
    assert_eq!(renamed["mRewrites"], preview["mRewrites"]);
    let key = r
        .run(
            "model.object.rename",
            json!({"docId": doc, "expression": "fnCleanKey", "newName": "Clean Key"}),
        )
        .await;
    let locations: Vec<&str> = key["mRewrites"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["location"].as_str().unwrap())
        .collect();
    assert_eq!(locations.len(), 4, "{key}");
    assert!(
        key.to_string()
            .contains(r#"{\"customer_id\", #\"Clean Key\", type text}"#)
    );
    assert_eq!(
        expression_names(&r, &doc).await,
        ["Storage URL", "Clean Key", "fnParseNames"]
    );

    // The queries read the URL in `Source = AzureStorage.Blobs(...)`, next to a
    // step named "Source CSV": that name would capture the reference (a step's
    // own name would not: its initializer does not see it). A table rename
    // names the query as well.
    let capture = r
        .try_run(
            "model.object.rename",
            json!({"docId": doc, "expression": "Storage URL", "newName": "Source CSV"}),
        )
        .await
        .expect_err("refused");
    assert_eq!(capture.code, OpErrorCode::InvalidParams);
    assert!(
        capture
            .message
            .contains("where 'Source CSV' is one of its own steps"),
        "{}",
        capture.message
    );
    let taken = json!({"docId": doc, "table": "Orders", "newName": "Clean Key"});
    assert_eq!(
        error_code(r.try_run("model.object.rename", taken).await),
        OpErrorCode::InvalidParams
    );
    assert_eq!(
        r.run("doc.history", json!({"docId": doc})).await["revision"],
        2
    );

    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    for (name, rows) in exp.row_counts() {
        assert_eq!(table(&refresh["tables"], name)["rows"], rows, "{name}");
    }
    let all = r.run("measures.values", json!({"docId": doc})).await;
    for (name, _, formatted) in exp.measures() {
        assert_eq!(measure(&all, name)["formatted"], formatted, "{name}");
    }

    r.run("doc.undo", json!({"docId": doc})).await;
    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(expression_names(&r, &doc).await, names);
    let inspect = r.run("doc.inspect", json!({"docId": doc})).await;
    assert!(!inspect.to_string().contains("Clean Key"));
    r.run("doc.redo", json!({"docId": doc})).await;
    assert_eq!(
        expression_names(&r, &doc).await,
        ["Storage URL", "fnCleanKey", "fnParseNames"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn expected_values_through_the_registry() {
    let (Some(pbip), Some(map), Some(csv), Some(exp)) = (
        fixture(PBIP),
        fixture(BLOB_MAP),
        fixture(ORDERS_CSV),
        expected(),
    ) else {
        return;
    };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "source": "query", "autoRefresh": false}))
        .await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    for (name, rows) in exp.row_counts() {
        assert_eq!(table(&refresh["tables"], name)["rows"], rows, "{name}");
    }

    let all = r.run("measures.values", json!({"docId": doc})).await;
    assert_eq!(all["ok"], true);
    assert_eq!(all["documentRevision"], 0);
    for (name, _, formatted) in exp.measures() {
        assert_eq!(measure(&all, name)["formatted"], formatted, "{name}");
    }
    let stores = r
        .run("measures.values", json!({"docId": doc, "report": "Stores"}))
        .await;
    for (name, _, formatted) in exp.report_measures("Stores") {
        assert_eq!(measure(&stores, name)["display"], formatted, "{name}");
    }

    let q = r
        .run(
            "dax.query",
            json!({"docId": doc, "query": "EVALUATE ROW(\"n\", [Order Count])"}),
        )
        .await;
    assert_eq!(
        q["tables"][0]["rows"][0][0],
        exp.0["measures"]["unfiltered"]["Order Count"]["value"]
    );
    assert_eq!(q["documentRevision"], 0);
    let one = r
        .run(
            "dax.evaluateMeasure",
            json!({"docId": doc, "measure": "[Total Sales]", "report": "Online"}),
        )
        .await;
    assert_eq!(
        one["measure"]["formatted"],
        exp.measure(Some("Online"), "Total Sales")
    );
    assert_eq!(one["documentRevision"], 0);

    // The West stores: the rows the "Region West" role sees.
    let west = exp.0["rls"][0]["visibleRows"]["Stores"].clone();
    assert_eq!(exp.0["rls"][0]["roles"], json!(["Region West"]));
    let page = r
        .run(
            "data.page",
            json!({"docId": doc, "table": "Stores", "limit": 2, "filter": "\"Region\" = 'West'"}),
        )
        .await;
    assert_eq!(page["totalRows"], west);
    assert_eq!(page["rows"].as_array().unwrap().len(), 2);
    let stats = r
        .run(
            "data.columnStats",
            json!({"docId": doc, "table": "Orders", "column": "Status"}),
        )
        .await;
    assert_eq!(stats["rows"], exp.rows("Orders"));
    // The statistics of a filtered grid: the West stores' regions.
    let filtered = r
        .run(
            "data.columnStats",
            json!({"docId": doc, "table": "Stores", "column": "Region", "filter": "\"Region\" = 'West'"}),
        )
        .await;
    assert_eq!(
        (&filtered["rows"], &filtered["distinct"], &filtered["min"]),
        (&west, &json!(1), &json!("West"))
    );

    let render = r
        .run("render.page", json!({"docId": doc, "report": "Stores"}))
        .await;
    assert_eq!(render["ok"], true, "{}", render["visuals"]);
    let card = exp.card("Stores", "Store Performance", "kpis", "Total Sales");
    assert!(
        render["svg"]
            .as_str()
            .unwrap()
            .contains(&format!(">{card}<")),
        "no {card} on the page"
    );

    // A CSV load replaces a table and recomputes what depends on it (do it
    // last: the raw CSV changes the values).
    let loaded = r
        .run(
            "data.loadCsv",
            json!({"docId": doc, "table": "Orders", "path": csv}),
        )
        .await;
    assert_eq!(loaded["source"], "manual");
    assert_eq!(loaded["tables"][0]["name"], "Orders");
    // The raw CSV, without the M steps (filters, de-duplication).
    assert_eq!(
        loaded["tables"][0]["rows"],
        exp.0["rawCsvRows"]["orders.csv"]
    );

    let dir = tmp_dir("pbi-ops-e2e-");
    let out = dir.path().join("orders.csv");
    let exported = r
        .run(
            "export.table",
            json!({"docId": doc, "table": "Orders", "format": "csv", "path": out}),
        )
        .await;
    assert_eq!(exported["rows"], loaded["tables"][0]["rows"]);
    assert!(exported["columns"].as_u64().unwrap() > 10);
    let e = r
        .try_run(
            "export.table",
            json!({"docId": doc, "table": "Orders", "format": "csv", "path": out}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, OpErrorCode::Io, "no overwrite without overwrite");
}

/// The tables whose M reads the example's blob container.
const BLOB_TABLES: [&str; 7] = [
    "Orders",
    "Customers",
    "Products",
    "Stores",
    "Targets",
    "Returns",
    "Web Sessions",
];

#[tokio::test(flavor = "multi_thread")]
async fn offline_refresh_reports_failures() {
    let Some(pbip) = fixture(PBIP) else { return };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "source": "query", "autoRefresh": false}))
        .await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], false);
    let orders = table(&refresh["tables"], "Orders");
    assert_eq!(orders["status"]["state"], "error");
    assert!(
        orders["status"]["hint"]
            .as_str()
            .unwrap()
            .contains("blobMap"),
        "{}",
        orders["status"]
    );
    for name in BLOB_TABLES {
        let status = &table(&refresh["tables"], name)["status"];
        assert_eq!(status["csvFallback"], true, "{name}: {status}");
        assert_eq!(status["offline"], true, "{name}: {status}");
    }
    let e = r
        .try_run(
            "data.refresh",
            json!({"docId": doc, "tables": ["No Such Table"]}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, OpErrorCode::NotFound);

    // "Load CSV manually…" stands in for a failed table (a synthetic CSV, `;`-separated).
    let status = r.run("data.tables", json!({"docId": doc})).await;
    assert_eq!(
        table(&status["tables"], "Products Never Sold")["canLoadCsv"],
        false
    );
    let dir = tmp_dir("pbi-ops-csv-");
    let csv = dir.path().join("stores.csv");
    std::fs::write(
        &csv,
        "Store ID;Store Name;Region\nS01;North Pier;West\nS02;Lakeside;East\n;(Online);Online\n",
    )
    .unwrap();
    let options = json!({"delimiter": ";", "hasHeader": true});
    let loaded = r
        .run(
            "data.loadCsv",
            json!({"docId": doc, "table": "Stores", "path": csv, "options": options}),
        )
        .await;
    let stores = table(&loaded["tables"], "Stores");
    assert_eq!(
        (&stores["rows"], &stores["kind"]),
        (&json!(3), &json!("manual"))
    );
    let status = r.run("data.tables", json!({"docId": doc})).await;
    let stores = table(&status["tables"], "Stores");
    assert_eq!(
        (&stores["rows"], &stores["loaded"]),
        (&json!(3), &json!(true))
    );
    assert_eq!(stores["lastRefresh"]["kind"], "manual");
    // The grid's page: formatted text, BLANK as null.
    let page = r
        .run(
            "data.page",
            json!({"docId": doc, "table": "Stores", "limit": 10, "formatted": true, "blankAsNull": true}),
        )
        .await;
    let column = |name: &str| {
        page["columns"]
            .as_array()
            .unwrap()
            .iter()
            .position(|c| c["name"] == name)
            .unwrap_or_else(|| panic!("no column {name}"))
    };
    let (names, city) = (column("Store Name"), column("City"));
    let texts: Vec<&Value> = page["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| &row[names])
        .collect();
    assert_eq!(
        texts,
        [&json!("North Pier"), &json!("Lakeside"), &json!("(Online)")]
    );
    assert!(page["rows"][0][city].is_null());

    for (table_name, options) in [
        ("Products Never Sold", options.clone()),
        ("Stores", json!({"delimiter": ";;"})),
    ] {
        let e = r
            .try_run(
                "data.loadCsv",
                json!({"docId": doc, "table": table_name, "path": csv, "options": options}),
            )
            .await
            .unwrap_err();
        assert!(
            matches!(e.code, OpErrorCode::Query | OpErrorCode::InvalidParams),
            "{table_name}: {e:?}"
        );
    }
}

/// Texts of the `<text>` elements inside the SVG group with `data-hit="<hit>"`.
fn group_texts(svg: &str, hit: &str) -> Vec<String> {
    let attr = format!("data-hit=\"{hit}\"");
    let Some(at) = svg.find(&attr) else {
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

fn ids(page: &Value, key: &str) -> Vec<String> {
    page[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap().to_owned())
        .collect()
}

/// The page navigator of the example's Executive Summary: one button per page (the current one
/// selected), and clicking a button navigates to its page.
#[tokio::test(flavor = "multi_thread")]
async fn page_navigator_on_the_example_report() {
    let (Some(pbip), Some(map), Some(exp)) = (fixture(PBIP), fixture(BLOB_MAP), expected()) else {
        return;
    };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "source": "query", "autoRefresh": false}))
        .await;
    let at = |extra: Value| {
        let mut body = json!({"docId": doc, "report": exp.report_name("Overview"),
                              "page": "Executive Summary"});
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        body
    };
    let page = r.run("canvas.render", at(json!({}))).await;
    let nav = page["visuals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["visualType"] == "pageNavigator")
        .unwrap()["name"]
        .as_str()
        .unwrap()
        .to_owned();
    let svg = page["svg"].as_str().unwrap();
    let hits = ids(&page, "hitRegions");
    let labels: Vec<Vec<String>> = (0..3)
        .map(|i| {
            let hit = format!("{nav}|navItem|{i}");
            assert!(hits.contains(&hit), "{hit} not in {hits:?}");
            group_texts(svg, &hit)
        })
        .collect();
    assert!(!hits.contains(&format!("{nav}|navItem|3")));
    assert_eq!(
        labels,
        [
            ["Executive Summary"],
            ["Product Detail"],
            ["Time Intelligence"]
        ]
    );
    assert!(
        svg.contains(&format!(
            r#"class="pbi-nav-item pbi-selected" data-hit="{nav}|navItem|0""#
        )) || svg.contains(&format!(
            r#"data-hit="{nav}|navItem|0" class="pbi-nav-item pbi-selected""#
        )),
        "the current page is selected"
    );
    let clicked = r
        .run(
            "canvas.click",
            at(json!({"hitId": format!("{nav}|navItem|1")})),
        )
        .await;
    assert_eq!(clicked["action"]["kind"], "navigate", "{clicked}");
    assert_eq!(clicked["action"]["displayName"], "Product Detail");
}

/// The interactive canvas on the example's reports: SVG pages with the expected card values,
/// the Back button's action, slicer dropdown + item selection, chart cross-filtering (and
/// clearing it), the effective filters feeding `measures.values`, table scrolling, tooltips
/// and Reset to default.
#[tokio::test(flavor = "multi_thread")]
async fn canvas_on_the_example_reports() {
    let (Some(pbip), Some(map), Some(exp)) = (fixture(PBIP), fixture(BLOB_MAP), expected()) else {
        return;
    };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "source": "query", "autoRefresh": false}))
        .await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    let page_of = |report: &str, page: &str, extra: Value| {
        let mut body = json!({"docId": doc, "report": exp.report_name(report), "page": page});
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        body
    };

    // Overview, Product Detail: the KPI cards and the Back button.
    let detail = "Product Detail";
    let at = |extra: Value| page_of("Overview", detail, extra);
    let first = r.run("canvas.render", at(json!({}))).await;
    let svg = first["svg"].as_str().unwrap();
    assert!(svg.starts_with("<svg"));
    for measure in ["Total Sales", "Units Sold", "Margin %", "Revenue per Unit"] {
        let value = exp.card("Overview", detail, "kpis", measure);
        assert!(svg.contains(&format!(">{value}<")), "{measure}: no {value}");
    }
    assert!(!svg.contains("<script") && !svg.contains("@font-face"));
    assert_eq!(
        (first["width"].as_f64(), first["height"].as_f64()),
        (Some(1280.0), Some(1080.0))
    );
    assert!(first["overlaySvg"].is_null());
    assert_eq!(first["isDefault"], true);
    let again = r.run("canvas.render", at(json!({}))).await;
    assert_eq!(again["svg"], first["svg"], "renders are deterministic");
    assert!(again["generation"].as_u64() > first["generation"].as_u64());
    let fitted = r
        .run(
            "canvas.render",
            at(json!({"viewport": {"width": 640, "height": 360}})),
        )
        .await;
    assert!(
        fitted["width"].as_f64().unwrap() <= 640.0,
        "{}",
        fitted["width"]
    );
    let button = first["visuals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["visualType"] == "actionButton")
        .unwrap();
    assert_eq!(button["hasAction"], true);
    let hit = format!("{}|button", button["name"].as_str().unwrap());
    assert!(ids(&first, "hitRegions").contains(&hit));
    let clicked = r
        .run(
            "canvas.click",
            at(json!({"hitId": hit, "renderUnchanged": false})),
        )
        .await;
    assert_eq!(clicked["action"]["kind"], "back", "{clicked}");
    assert!(clicked["page"].is_null());
    let e = r
        .try_run("canvas.click", at(json!({"hitId": "nope"})))
        .await
        .unwrap_err();
    assert_eq!(e.code, OpErrorCode::InvalidParams);
    let e = r
        .try_run("canvas.render", page_of("Overview", "999999", json!({})))
        .await
        .unwrap_err();
    assert_eq!(e.code, OpErrorCode::NotFound);

    // Stores, Store Performance: saved slicers Region = West and 2025.
    let perf = "Store Performance";
    let at = |extra: Value| page_of("Stores", perf, extra);
    let click = |hit: Value| {
        let body = at(json!({"hitId": hit}));
        let r = &r;
        async move { r.run("canvas.click", body).await }
    };
    let kpis = exp.visual_id("Stores", perf, "kpis");
    let total =
        |page: &Value| group_texts(page["svg"].as_str().unwrap(), &format!("{kpis}|visual"));
    let west = exp.card("Stores", perf, "kpis", "Total Sales").to_owned();
    // Without the Region selection: every Retail and Outlet store in 2025, which is
    // the year-to-date total at the end of the data (2025-12-31).
    let all_regions = exp.measure(Some("Stores"), "Sales YTD").to_owned();
    let page = r.run("canvas.render", at(json!({}))).await;
    assert!(total(&page).contains(&west), "{:?}", total(&page));

    let region = exp.visual_id("Stores", perf, "region");
    let cleared = r
        .run("canvas.clearSelections", at(json!({"visual": region})))
        .await;
    assert!(
        total(&cleared).contains(&all_regions),
        "{:?}",
        total(&cleared)
    );
    assert_eq!(cleared["isDefault"], false);

    // The Region dropdown opens into the overlay; "West" selects.
    let open = click(json!(format!("{region}|button"))).await["page"].clone();
    let overlay = open["overlaySvg"].as_str().unwrap();
    let item = ids(&open, "overlayHitRegions")
        .into_iter()
        .find(|id| group_texts(overlay, id) == ["West"])
        .unwrap_or_else(|| panic!("no West item in {overlay}"));
    let state = open["interactions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["visual"] == region)
        .unwrap();
    assert_eq!(
        (&state["dropdownOpen"], &state["slicerMode"]),
        (&json!(true), &json!("dropdown"))
    );
    assert!(state["popup"]["height"].as_f64().unwrap() > 0.0);
    let selected = click(json!(item)).await["page"].clone();
    assert!(total(&selected).contains(&west), "{:?}", total(&selected));
    let selections = selected["selections"].as_array().unwrap();
    let slicer = selections
        .iter()
        .find(|s| s["visual"] == region)
        .unwrap_or_else(|| panic!("no Region selection in {selections:?}"));
    assert_eq!(slicer["kind"], "slicer");
    assert_eq!(slicer["summary"], "is West");
    // Clicking outside closes the dropdown; the selection stays.
    let closed = click(Value::Null).await["page"].clone();
    assert!(closed["overlaySvg"].is_null());
    assert!(total(&closed).contains(&west));

    // The table's "Seattle Flagship" row cross-filters the cards; clicking it again clears.
    let stores = exp.visual("Stores", perf, "stores");
    let table_id = stores["visual"].as_str().unwrap().to_owned();
    let row = &stores["rows"][0];
    let store = row["Store Name"].as_str().unwrap();
    let store_sales = row["Total Sales"]["formatted"].as_str().unwrap();
    let mut cell = None;
    for id in ids(&closed, "hitRegions") {
        if !id.starts_with(&format!("{table_id}|dataPoint|")) {
            continue;
        }
        let tip = r.run("canvas.tooltip", at(json!({"hitId": id}))).await;
        if tip["lines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["value"] == store)
        {
            cell = Some(id);
            break;
        }
    }
    let cell = cell.unwrap_or_else(|| panic!("no {store} row"));
    let filtered = click(json!(cell)).await["page"].clone();
    assert!(
        total(&filtered).contains(&store_sales.to_owned()),
        "{:?}",
        total(&filtered)
    );
    let cross = filtered["selections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["kind"] == "crossFilter")
        .unwrap_or_else(|| panic!("no cross-filter in {}", filtered["selections"]));
    assert_eq!(cross["visual"], table_id.as_str());
    let unfiltered = click(json!(cell)).await["page"].clone();
    assert!(total(&unfiltered).contains(&west));
    assert!(
        unfiltered["selections"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["kind"] != "crossFilter")
    );

    // Reset to default.
    let reset = r.run("canvas.reset", at(json!({}))).await;
    assert_eq!(reset["isDefault"], true);
    assert!(total(&reset).contains(&west));

    // Overview, Executive Summary: the Year list slicer (saved: 2025). The Measures panel
    // gets the page's effective filters (all categorical here): its values match the cards.
    let summary = "Executive Summary";
    let at = |extra: Value| page_of("Overview", summary, extra);
    let click = |hit: Value| {
        let body = at(json!({"hitId": hit}));
        let r = &r;
        async move { r.run("canvas.click", body).await }
    };
    let kpis = exp.visual_id("Overview", summary, "kpis");
    let total =
        |page: &Value| group_texts(page["svg"].as_str().unwrap(), &format!("{kpis}|visual"));
    let panel = |page: &Value| {
        let body = json!({"docId": doc, "filters": page["effectiveFilters"]["filters"]});
        let r = &r;
        async move {
            let out = r.run("measures.values", body).await;
            measure(&out, "Total Sales")["display"].clone()
        }
    };
    let in_2025 = exp
        .card("Overview", summary, "kpis", "Total Sales")
        .to_owned();
    let page = r.run("canvas.render", at(json!({}))).await;
    assert!(total(&page).contains(&in_2025), "{:?}", total(&page));
    assert!(
        page["effectiveFilters"]["unsupported"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(panel(&page).await, in_2025.as_str());
    // 2024: the Year 2024 row of the Time Intelligence matrix (same report filter).
    let in_2024 = exp.visual("Overview", "Time Intelligence", "calc_matrix")["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["Year"] == 2024 || row["Year"] == "2024")
        .unwrap()["Current"]["formatted"]
        .as_str()
        .unwrap()
        .to_owned();
    let year = exp.visual_id("Overview", summary, "year");
    let item = ids(&page, "hitRegions")
        .into_iter()
        .filter(|id| id.starts_with(&format!("{year}|")))
        .find(|id| group_texts(page["svg"].as_str().unwrap(), id) == ["2024"])
        .unwrap_or_else(|| panic!("no 2024 item in the Year slicer"));
    let selected = click(json!(item)).await["page"].clone();
    assert!(
        total(&selected).contains(&in_2024),
        "{:?}",
        total(&selected)
    );
    assert_eq!(panel(&selected).await, in_2024.as_str());
    // No year: the report filter only.
    let all_years = exp.measure(Some("Overview"), "Total Sales").to_owned();
    let cleared = r
        .run("canvas.clearSelections", at(json!({"visual": year})))
        .await;
    assert!(
        total(&cleared).contains(&all_years),
        "{:?}",
        total(&cleared)
    );
    assert_eq!(panel(&cleared).await, all_years.as_str());

    // Online, Online Overview: the device pie shows only the Mobile slice (report filter on
    // the unrelated Web Sessions table); cross-filtering by it changes no sales value.
    let online = "Online Overview";
    let at = |extra: Value| page_of("Online", online, extra);
    let pie = exp.visual_id("Online", online, "devices");
    let page = r.run("canvas.render", at(json!({}))).await;
    let slice = ids(&page, "hitRegions")
        .into_iter()
        .find(|id| id.starts_with(&format!("{pie}|dataPoint|")))
        .unwrap();
    let tip = r.run("canvas.tooltip", at(json!({"hitId": slice}))).await;
    let sessions = exp.card("Online", online, "sessions", "Sessions");
    let lines = tip["lines"].as_array().unwrap();
    assert!(lines.iter().any(|l| l["value"] == "Mobile"), "{tip}");
    assert!(lines.iter().any(|l| l["value"] == sessions), "{tip}");
    let filtered = r.run("canvas.click", at(json!({"hitId": slice}))).await["page"].clone();
    assert!(
        filtered["selections"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["kind"] == "crossFilter" && s["visual"] == pie.as_str()),
        "{}",
        filtered["selections"]
    );
    let values = r
        .run(
            "measures.values",
            json!({"docId": doc, "filters": filtered["effectiveFilters"]["filters"]}),
        )
        .await;
    for (key, name) in [
        ("kpis", "Total Sales"),
        ("kpis", "Order Count"),
        ("sessions", "Sessions"),
    ] {
        assert_eq!(
            measure(&values, name)["display"],
            exp.card("Online", online, key, name),
            "{name}"
        );
    }

    // Online, Customer Detail: the customer table scrolls; its first visible row moves
    // down, and stops at the top.
    let customers = "Customer Detail";
    let at = |extra: Value| page_of("Online", customers, extra);
    let table_id = exp.visual_id("Online", customers, "table");
    let first_row = |page: &Value| {
        ids(page, "hitRegions")
            .iter()
            .filter_map(|id| {
                id.strip_prefix(&format!("{table_id}|dataPoint|"))
                    .map(str::to_owned)
            })
            .map(|rest| rest.split('|').nth(1).unwrap().parse::<u64>().unwrap())
            .min()
            .unwrap()
    };
    let page = r.run("canvas.render", at(json!({}))).await;
    assert_eq!(first_row(&page), 0);
    let scroll = |dy: f64| {
        let body = at(json!({"visual": table_id, "dy": dy, "renderUnchanged": false}));
        let r = &r;
        async move { r.run("canvas.scroll", body).await }
    };
    let top = scroll(-50.0).await;
    assert_eq!(top["changed"], false, "already at the top");
    assert!(top["page"].is_null());
    let scrolled = scroll(200.0).await["page"].clone();
    assert!(first_row(&scrolled) > 0, "{}", first_row(&scrolled));
    let range = scrolled["interactions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["visual"] == table_id)
        .unwrap()["scroll"]
        .clone();
    assert_eq!(range["y"].as_f64(), Some(200.0));
    assert!(range["maxY"].as_f64().unwrap() > 200.0);
    let reset = r.run("canvas.reset", at(json!({}))).await;
    assert_eq!(reset["isDefault"], true);
    assert_eq!(first_row(&reset), 0);
}

/// A PBIP whose `.pbi/cache.abf` holds data: a committed Microsoft sample PBIX saved as a
/// PBIP with its data model as the cache (as Power BI Desktop would leave it). `doc.open`
/// announces the cache, `data.refresh` with source `cache` loads it (no M), and `query`
/// evaluates the M queries again.
#[tokio::test(flavor = "multi_thread")]
async fn pbip_local_data_cache() {
    let (Some(pbix), Some(facts)) = (fixture(MS_PBIX), ms_expected(MS_PBIX)) else {
        return;
    };
    let dir = tmp_dir("pbi-ops-cache-");
    let opened = pbi_core::open_path(&pbix, &pbi_core::OpenOptions::default()).unwrap();
    pbi_core::save_as_pbip(&opened, dir.path(), &pbi_core::SaveOptions::default()).unwrap();
    let Some(pbi_core::ModelSource::Abf { archive, .. }) = &opened.model_source else {
        panic!("the PBIX model is not read from its DataModel");
    };
    let entries: Vec<PathBuf> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    let find = |suffix: &str| {
        entries
            .iter()
            .find(|p| p.to_string_lossy().ends_with(suffix))
            .cloned()
            .unwrap()
    };
    let cache = find(".SemanticModel").join(".pbi");
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::write(cache.join("cache.abf"), archive.as_bytes()).unwrap();

    let r = Runner::new();
    let summary = r
        .run(
            "doc.open",
            json!({"path": find(".pbip"), "autoRefresh": false}),
        )
        .await;
    assert_eq!(summary["hasCache"], true, "{summary}");
    let doc = summary["docId"].as_str().unwrap().to_owned();
    let status = r.run("data.tables", json!({"docId": doc})).await;
    let info = &status["cache"];
    assert!(
        info["entry"]
            .as_str()
            .unwrap()
            .ends_with(".SemanticModel/.pbi/cache.abf"),
        "{status}"
    );
    assert_eq!(info["size"], json!(archive.as_bytes().len()));

    let report = r
        .run("data.refresh", json!({"docId": doc, "source": "cache"}))
        .await;
    assert_eq!(report["ok"], true, "{report}");
    assert!(
        report["tables"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["kind"] == "cache"),
        "{report}"
    );
    let status = r.run("data.tables", json!({"docId": doc})).await;
    for t in facts["model"]["tables"].as_array().unwrap() {
        let name = t["name"].as_str().unwrap();
        let loaded = table(&status["tables"], name);
        assert_eq!(
            (&loaded["rows"], &loaded["loaded"]),
            (&t["rows"], &json!(true)),
            "{name}"
        );
    }
    let report = r
        .run(
            "data.refresh",
            json!({"docId": doc, "tables": ["Opportunity"], "source": "query"}),
        )
        .await;
    assert_eq!(report["tables"][0]["kind"], "m", "{report}");
}

#[tokio::test(flavor = "multi_thread")]
async fn exports_and_conversions_write_files() {
    let (Some(pbip), Some(exp)) = (fixture(PBIP), expected()) else {
        return;
    };
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let dir = tmp_dir("pbi-ops-convert-");

    let md = r
        .run("export.model", json!({"docId": doc, "format": "markdown"}))
        .await;
    assert!(
        md["markdown"]
            .as_str()
            .unwrap()
            .starts_with("# AcmeOutfitters\n")
    );
    let json_doc = r
        .run(
            "export.model",
            json!({"docId": doc, "format": "json", "includeExpressions": false}),
        )
        .await;
    assert_eq!(json_doc["json"]["schemaVersion"], 1);

    // Conversions include unsaved edits and leave the document where it is.
    const NOTE: &str = "Edited before the conversion";
    r.run(
        "model.object.setDescription",
        json!({"docId": doc, "table": "Orders", "text": NOTE}),
    )
    .await;
    let project = dir.path().join("project");
    let pbip_out = r
        .run("convert.pbip", json!({"docId": doc, "outDir": project}))
        .await;
    assert!(pbip_out["files"].as_array().unwrap().len() > 10);
    let pbip_file = pbip_out["files"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .find(|f| f.ends_with(".pbip"))
        .unwrap();
    let converted = r
        .open(json!({"path": project.join(pbip_file), "autoRefresh": false}))
        .await;
    let model = r
        .run(
            "export.model",
            json!({"docId": converted, "format": "json"}),
        )
        .await;
    assert!(model.to_string().contains(NOTE), "the edit is converted");
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(history["dirty"], true, "conversion is not a save");
    let list = r.run("doc.list", json!({})).await;
    assert_eq!(list["documents"][0]["format"], "pbip");
    assert_eq!(list["documents"][0]["path"], json!(pbip));
    let e = r
        .try_run("convert.pbip", json!({"docId": doc, "outDir": project}))
        .await
        .unwrap_err();
    assert_eq!(e.code, OpErrorCode::Io, "non-empty folder needs overwrite");

    let stores = exp.report("Stores");
    let pbit = dir.path().join("stores.pbit");
    let out = r
        .run(
            "convert.pbit",
            json!({"docId": doc, "outPath": pbit, "report": stores["report"]}),
        )
        .await;
    assert_eq!(out["report"], stores["report"]);
    let reports = exp.0["reports"].as_array().unwrap().len();
    assert_eq!(out["omittedReports"].as_array().unwrap().len(), reports - 1);
    let reopened = r
        .run("doc.open", json!({"path": pbit, "autoRefresh": false}))
        .await;
    assert_eq!(reopened["format"], "pbit");
    assert_eq!(reopened["reports"].as_array().unwrap().len(), 1);
    let template = r
        .run(
            "export.model",
            json!({"docId": reopened["docId"], "format": "json"}),
        )
        .await;
    assert!(
        template.to_string().contains(NOTE),
        "the edit is in the PBIT"
    );
    assert_eq!(
        reopened["reports"][0]["pages"],
        stores["pages"].as_array().unwrap().len(),
        "the Stores report"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn column_and_table_delete_through_the_registry() {
    let (Some(pbip), Some(map)) = (fixture(PBIP), fixture(BLOB_MAP)) else {
        eprintln!("SKIP: {PBIP} missing");
        return;
    };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "source": "query", "autoRefresh": false}))
        .await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    let number = |v: Value| v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"));
    let locations = |out: &Value| -> Vec<String> {
        out["dependents"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["location"].as_str().unwrap().to_owned())
            .collect()
    };
    let fails = |dax: &str| {
        let query = format!("EVALUATE ROW(\"n\", {dax})");
        r.try_run("dax.query", json!({"docId": doc, "query": query}))
    };

    // A dry run lists what uses the column and changes nothing.
    let dry = r
        .run(
            "model.column.delete",
            json!({"docId": doc, "table": "orders", "column": "line cost", "dryRun": true}),
        )
        .await;
    assert_eq!(
        (
            &dry["changed"],
            &dry["revision"],
            &dry["dryRun"],
            &dry["kind"],
            &dry["table"],
            &dry["name"],
            &dry["removed"]
        ),
        (
            &json!(false),
            &json!(0),
            &json!(true),
            &json!("column"),
            &json!("Orders"),
            &json!("Line Cost"),
            &json!([])
        )
    );
    assert!(
        locations(&dry).contains(&"measure 'Orders'[Total Cost]".to_owned()),
        "{dry}"
    );

    // Data columns come from the query: refused, in a dry run too.
    for dry_run in [true, false] {
        let quantity =
            json!({"docId": doc, "table": "Orders", "column": "Quantity", "dryRun": dry_run});
        assert_eq!(
            error_code(r.try_run("model.column.delete", quantity).await),
            OpErrorCode::InvalidParams
        );
    }
    let table_id = json!({"docId": doc, "columnId": dry["objectId"], "table": "Orders"});
    assert_eq!(
        error_code(r.try_run("model.column.delete", table_id).await),
        OpErrorCode::InvalidParams
    );

    // Deleted, the column cannot be queried; undo brings its values back.
    let large = "CALCULATE(COUNTROWS(Orders), Orders[Order Size] = \"Large\")";
    let large_orders = number(scalar(&r, &doc, large).await);
    assert!(large_orders > 0.0);
    let deleted = r
        .run(
            "model.column.delete",
            json!({"docId": doc, "table": "Orders", "column": "Order Size"}),
        )
        .await;
    assert_eq!(
        (
            &deleted["changed"],
            &deleted["revision"],
            &deleted["dryRun"],
            &deleted["changedObjectIds"]
        ),
        (
            &json!(true),
            &json!(1),
            &json!(false),
            &json!([deleted["objectId"]])
        )
    );
    assert!(fails(large).await.is_err());
    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(number(scalar(&r, &doc, large).await), large_orders);

    // A column and the measures that use it go in one undo step.
    let margin = number(scalar(&r, &doc, "[Gross Margin]").await);
    let group = r
        .run(
            "doc.applyEdits",
            json!({"docId": doc, "edits": [
                {"type": "deleteMeasure", "table": "Orders", "measure": "Gross Margin"},
                {"type": "deleteMeasure", "table": "Orders", "measure": "Total Cost"},
                {"type": "deleteColumn", "table": "Orders", "column": "Line Cost"}
            ]}),
        )
        .await;
    assert_eq!(group["changedObjectIds"].as_array().unwrap().len(), 3);
    assert!(fails("[Gross Margin]").await.is_err());
    assert!(fails("SUM(Orders[Line Cost])").await.is_err());
    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(number(scalar(&r, &doc, "[Gross Margin]").await), margin);

    // A table goes with its relationships and role row filters.
    let sales = number(scalar(&r, &doc, "[Total Sales]").await);
    let stores_rows = number(scalar(&r, &doc, "COUNTROWS(Stores)").await);
    let relationships = r.run("model.relationships", json!({"docId": doc})).await;
    let count = relationships["relationships"].as_array().unwrap().len();
    let dry = r
        .run(
            "model.table.delete",
            json!({"docId": doc, "table": "Stores", "dryRun": true}),
        )
        .await;
    assert_eq!(
        (&dry["changed"], &dry["kind"], &dry["removed"]),
        (
            &json!(false),
            &json!("table"),
            &json!([
                "relationship 'Orders'[Store ID] → 'Stores'[Store ID]",
                "relationship 'Targets'[Region] → 'Stores'[Region]",
                "row filter of role 'Region West'",
                "row filter of role 'Store Manager'"
            ])
        )
    );
    // Its own measures and columns go with it; others' references break.
    assert!(
        locations(&dry)
            .iter()
            .all(|l| !l.starts_with("measure 'Stores'") && !l.starts_with("column 'Stores'")),
        "{dry}"
    );
    assert!(
        locations(&dry).iter().any(|l| l.starts_with("visual ")),
        "{dry}"
    );
    let deleted = r
        .run(
            "model.table.delete",
            json!({"docId": doc, "table": "Stores"}),
        )
        .await;
    assert_eq!(
        (&deleted["changed"], &deleted["revision"]),
        (&json!(true), &json!(5))
    );
    let tables = r.run("model.tables", json!({"docId": doc})).await;
    assert!(
        tables["tables"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["name"] != "Stores"),
        "{tables}"
    );
    let after = r.run("model.relationships", json!({"docId": doc})).await;
    assert_eq!(after["relationships"].as_array().unwrap().len(), count - 2);
    assert!(fails("COUNTROWS(Stores)").await.is_err());
    assert_eq!(number(scalar(&r, &doc, "[Total Sales]").await), sales);
    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(
        number(scalar(&r, &doc, "COUNTROWS(Stores)").await),
        stores_rows
    );
    let smallest_region = "MINX(VALUES(Stores[Region]), CALCULATE([Total Sales]))";
    assert!(number(scalar(&r, &doc, smallest_region).await) < sales);
    let restored = r.run("model.relationships", json!({"docId": doc})).await;
    assert_eq!(restored["relationships"], relationships["relationships"]);
}

/// M10.1: a calculated column that hierarchies and a sort order use goes
/// only with `cascade`, which removes those uses in the same undo step (as
/// Power BI Desktop does); the dry run lists them and says so.
#[tokio::test(flavor = "multi_thread")]
async fn column_delete_cascade_through_the_registry() {
    let Some(pbip) = fixture(PBIP) else {
        eprintln!("SKIP: {PBIP} missing");
        return;
    };
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let with_doc = |params: Value| {
        let mut params = params;
        params["docId"] = json!(doc);
        params
    };
    let tables = || r.run("model.tables", with_doc(json!({})));
    let date = |tables: &Value| {
        tables["tables"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "Date")
            .unwrap()
            .clone()
    };
    let before = tables().await;
    r.run(
        "model.column.create",
        with_doc(
            json!({"table": "Date", "name": "Month Index", "expression": "MONTH('Date'[Date])"}),
        ),
    )
    .await;
    r.run(
        "model.column.update",
        with_doc(json!({"table": "Date", "column": "Month", "sortByColumn": "Month Index"})),
    )
    .await;
    let fiscal = r
        .run(
            "model.hierarchy.create",
            with_doc(json!({"table": "Date", "name": "Fiscal",
                "levels": [{"column": "Year"}, {"column": "Month Index", "name": "Period"}]})),
        )
        .await;
    r.run(
        "model.hierarchy.create",
        with_doc(json!({"table": "Date", "name": "Months", "levels": [{"column": "Month Index"}]})),
    )
    .await;
    let built = tables().await;

    // A level is an object of its own for `model.dependencies`.
    let level = r
        .run(
            "model.dependencies",
            with_doc(json!({"objectId": fiscal["levelIds"][1]})),
        )
        .await;
    assert_eq!(
        (
            &level["kind"],
            &level["table"],
            &level["name"],
            &level["dependents"]
        ),
        (
            &json!("level"),
            &json!("Date"),
            &json!("Period"),
            &json!([])
        ),
        "{level}"
    );

    let column = json!({"table": "Date", "column": "Month Index"});
    let removed = json!([
        "level 'Date'[Fiscal].[Period]",
        "hierarchy 'Date'[Months]",
        "sort by column of 'Date'[Month]"
    ]);
    let mut params = column.clone();
    params["dryRun"] = json!(true);
    let dry = r.run("model.column.delete", with_doc(params)).await;
    assert_eq!(
        (
            &dry["changed"],
            &dry["revision"],
            &dry["requiresCascade"],
            &dry["removed"],
            &dry["dependents"]
        ),
        (&json!(false), &json!(4), &json!(true), &removed, &json!([])),
        "{dry}"
    );

    // Without cascade the structural uses block it, as before.
    let err = r
        .try_run("model.column.delete", with_doc(column.clone()))
        .await
        .unwrap_err();
    assert_eq!(err.code, OpErrorCode::InvalidParams);
    assert!(err.message.contains("is used by"), "{}", err.message);

    let mut params = column.clone();
    params["cascade"] = json!(true);
    let out = r.run("model.column.delete", with_doc(params)).await;
    assert_eq!(
        (
            &out["changed"],
            &out["revision"],
            &out["requiresCascade"],
            &out["removed"]
        ),
        (&json!(true), &json!(5), &json!(false), &removed),
        "{out}"
    );
    let after = date(&tables().await);
    assert_eq!(
        after["hierarchies"]
            .as_array()
            .unwrap()
            .iter()
            .map(|h| {
                let levels: Vec<&str> = h["levels"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|l| l["name"].as_str().unwrap())
                    .collect();
                (h["name"].as_str().unwrap(), levels)
            })
            .collect::<Vec<_>>(),
        [
            ("Calendar", vec!["Year", "Quarter", "Month", "Date"]),
            ("Fiscal", vec!["Year"])
        ]
    );
    let month = column_of(&after, "Month");
    assert!(month.get("sortByColumn").is_none(), "{month}");
    assert!(
        after["columns"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["name"] != "Month Index"),
        "{after}"
    );

    // One undo step brings all of it back, ids included.
    r.run("doc.undo", with_doc(json!({}))).await;
    assert_eq!(tables().await, built);

    // `doc.applyEdits` takes the same flag.
    let edits = |cascade: bool| {
        let mut edit = column.clone();
        edit["type"] = json!("deleteColumn");
        edit["cascade"] = json!(cascade);
        with_doc(json!({"edits": [edit]}))
    };
    assert_eq!(
        error_code(r.try_run("doc.applyEdits", edits(false)).await),
        OpErrorCode::InvalidParams
    );
    let applied = r.run("doc.applyEdits", edits(true)).await;
    assert_eq!(applied["changed"], true, "{applied}");
    assert_eq!(
        date(&tables().await)["hierarchies"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    for _ in 0..5 {
        r.run("doc.undo", with_doc(json!({}))).await;
    }
    assert_eq!(tables().await, before);
}

fn column_of<'a>(table: &'a Value, name: &str) -> &'a Value {
    table["columns"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap_or_else(|| panic!("no column {name}: {table}"))
}

#[tokio::test]
async fn calculated_column_create_through_the_registry() {
    let (Some(pbip), Some(map)) = (fixture(PBIP), fixture(BLOB_MAP)) else {
        eprintln!("SKIP: {PBIP} missing");
        return;
    };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "source": "query", "autoRefresh": false}))
        .await;
    let number = |v: Value| v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"));
    let fails = |dax: &str| {
        let query = format!("EVALUATE ROW(\"n\", {dax})");
        r.try_run("dax.query", json!({"docId": doc, "query": query}))
    };
    let create = |params: Value| {
        let mut params = params;
        params["docId"] = json!(doc);
        r.try_run("model.column.create", params)
    };

    // Before a refresh nothing is loaded: the data type comes from the
    // formula, and the refresh computes the column. A formula with an
    // unknown name or without a static type is refused.
    let margin = json!({"table": "Orders", "name": "Margin",
        "expression": "Orders[Line Amount] - Orders[Line Cost]"});
    for (name, expression) in [
        ("Bad", "Orders[Nope] + 1"),
        ("Bad", "IF(Orders[Nope] > 1, 1, 2)"),
        ("Bad", "SUM(Orders[Quantity], 1)"),
        ("Bad", "BLANK()"),
        ("Bad", "IF(Orders[Quantity] > 1, 1, \"x\")"),
    ] {
        let params = json!({"table": "Orders", "name": name, "expression": expression});
        assert_eq!(
            error_code(create(params).await),
            OpErrorCode::InvalidParams,
            "{name} = {expression}"
        );
    }
    let out = create(margin).await.unwrap();
    assert_eq!(
        (
            &out["changed"],
            &out["revision"],
            &out["table"],
            &out["name"],
            &out["dataType"],
            &out["dataTypeInferred"],
            &out["changedObjectIds"]
        ),
        (
            &json!(true),
            &json!(1),
            &json!("Orders"),
            &json!("Margin"),
            &json!("double"),
            &json!(true),
            &json!([out["columnId"]])
        )
    );
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    let gross = number(scalar(&r, &doc, "[Gross Margin]").await);
    let summed = number(scalar(&r, &doc, "SUM(Orders[Margin])").await);
    assert!(
        (summed - gross).abs() <= gross.abs() * 1e-9,
        "{summed} {gross}"
    );

    // Over loaded data the type is inferred and the column computed at once.
    let size = create(json!({"table": "orders", "name": "Size Code",
        "expression": "LEFT(Orders[Order Size], 1)"}))
    .await
    .unwrap();
    assert_eq!(
        (
            &size["dataType"],
            &size["dataTypeInferred"],
            &size["revision"]
        ),
        (&json!("string"), &json!(true), &json!(2))
    );
    let large = "CALCULATE(COUNTROWS(Orders), Orders[Order Size] = \"Large\")";
    let l = "CALCULATE(COUNTROWS(Orders), Orders[Size Code] = \"L\")";
    assert_eq!(scalar(&r, &doc, l).await, scalar(&r, &doc, large).await);
    let units = create(json!({"table": "Orders", "name": "Double Units",
        "expression": "Orders[Quantity] * 2"}))
    .await
    .unwrap();
    assert_eq!(units["dataType"], "int64", "{units}");

    // Refusals: names taken by a column or measure, unknown columns, DAX
    // that does not parse, all-blank values without a type, unknown tables.
    for (name, expression) in [
        ("quantity", "1"),
        ("Total Sales", "1"),
        ("Bad", "Orders[Nope] + 1"),
        ("Bad", "1 +"),
        ("Bad", ""),
        ("Bad", "BLANK()"),
    ] {
        let params = json!({"table": "Orders", "name": name, "expression": expression});
        assert_eq!(
            error_code(create(params).await),
            OpErrorCode::InvalidParams,
            "{name} = {expression}"
        );
    }
    let nowhere = json!({"table": "Nowhere", "name": "X", "expression": "1"});
    assert_eq!(error_code(create(nowhere).await), OpErrorCode::NotFound);
    let blank = json!({"table": "Orders", "name": "Nothing", "expression": "BLANK()",
        "dataType": "string"});
    create(blank).await.unwrap();
    assert_eq!(
        number(scalar(&r, &doc, "COUNTBLANK(Orders[Nothing])").await),
        number(scalar(&r, &doc, "COUNTROWS(Orders)").await)
    );

    // Undo removes the column; redo brings back its values.
    r.run("doc.undo", json!({"docId": doc})).await;
    r.run("doc.undo", json!({"docId": doc})).await;
    assert!(fails("SUM(Orders[Double Units])").await.is_err());
    r.run("doc.redo", json!({"docId": doc})).await;
    assert_eq!(
        number(scalar(&r, &doc, "SUM(Orders[Double Units])").await),
        2.0 * number(scalar(&r, &doc, "[Units Sold]").await)
    );

    // In a group, a column can use one created before it when its type is
    // given, and a measure can use both; one undo step removes all three.
    let group = r
        .run(
            "doc.applyEdits",
            json!({"docId": doc, "edits": [
                {"type": "createColumn", "table": "Orders", "name": "Unit Count",
                 "expression": "Orders[Quantity] + 0"},
                {"type": "createColumn", "table": "Orders", "name": "Units Plus One",
                 "expression": "Orders[Unit Count] + 1", "dataType": "int64"},
                {"type": "createMeasure", "table": "Orders", "name": "Units Plus Rows",
                 "expression": "SUM(Orders[Units Plus One])"}
            ]}),
        )
        .await;
    assert_eq!(group["changedObjectIds"].as_array().unwrap().len(), 3);
    let rows = number(scalar(&r, &doc, "COUNTROWS(Orders)").await);
    let units = number(scalar(&r, &doc, "[Units Sold]").await);
    assert_eq!(
        number(scalar(&r, &doc, "[Units Plus Rows]").await),
        units + rows
    );
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    assert_eq!(
        number(scalar(&r, &doc, "[Units Plus Rows]").await),
        units + rows
    );
    r.run("doc.undo", json!({"docId": doc})).await;
    assert!(fails("SUM(Orders[Unit Count])").await.is_err());
    assert!(fails("[Units Plus Rows]").await.is_err());

    // A column whose type is inferred before the group changes what it uses
    // is computed again with the change (not stored from the inference).
    r.run(
        "doc.applyEdits",
        json!({"docId": doc, "edits": [
            {"type": "updateMeasure", "table": "Orders", "measure": "Units Sold",
             "expression": "SUM(Orders[Quantity]) * 10"},
            {"type": "createColumn", "table": "Orders", "name": "Ten Units",
             "expression": "[Units Sold]"}
        ]}),
    )
    .await;
    assert_eq!(
        number(scalar(&r, &doc, "SUM(Orders[Ten Units])").await),
        10.0 * units
    );
    r.run("doc.undo", json!({"docId": doc})).await;

    // Inferring the type loads a document opened with autoRefresh first.
    let auto = r.open(json!({"path": pbip, "blobMap": map})).await;
    let out = r
        .run(
            "model.column.create",
            json!({"docId": auto, "table": "Customers", "name": "Order Lines",
                "expression": "COUNTROWS(RELATEDTABLE(Orders))"}),
        )
        .await;
    assert_eq!(
        (&out["dataType"], &out["dataTypeInferred"]),
        (&json!("int64"), &json!(true))
    );
    assert_eq!(
        scalar(&r, &auto, "SUM(Customers[Order Lines])").await,
        scalar(
            &r,
            &auto,
            "SUMX(Customers, COUNTROWS(RELATEDTABLE(Orders)))"
        )
        .await
    );
}

/// `table[column] state` of each calculated table or column an edit
/// recomputed, in order.
fn recalculated(out: &Value) -> Vec<String> {
    out["recalculated"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|x| {
            let column = x["column"]
                .as_str()
                .map(|c| format!("[{c}]"))
                .unwrap_or_default();
            format!(
                "{}{column} {}",
                x["table"].as_str().unwrap(),
                x["status"]["state"].as_str().unwrap()
            )
        })
        .collect()
}

/// M6.4: edits recompute the calculated tables and columns they reach, in
/// dependency order, without an M refresh (acceptance criterion 3); one
/// that can no longer be calculated loses its values, and undo computes
/// them again.
#[tokio::test]
async fn edits_recalculate_dependants_without_a_refresh() {
    let (Some(pbip), Some(map)) = (fixture(PBIP), fixture(BLOB_MAP)) else {
        eprintln!("SKIP: {PBIP} missing");
        return;
    };
    let events = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = Arc::clone(&events);
    let r = Runner {
        ctx: Ctx::new(CallerKind::Cli).with_progress(move |e| sink.lock().unwrap().push(e.message)),
        ..Runner::new()
    };
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "source": "query", "autoRefresh": false}))
        .await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    assert!(
        !events.lock().unwrap().is_empty(),
        "a refresh reports progress"
    );
    events.lock().unwrap().clear();
    let number = |v: Value| v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"));
    let close = |a: f64, b: f64| (a - b).abs() <= b.abs().max(1.0) * 1e-9;
    let fails = |dax: &str| {
        let query = format!("EVALUATE ROW(\"n\", {dax})");
        r.try_run("dax.query", json!({"docId": doc, "query": query}))
    };
    let undo = || r.run("doc.undo", json!({"docId": doc}));
    let sales = number(scalar(&r, &doc, "[Total Sales]").await);

    // A calculated column's new expression recomputes it and then the
    // column that uses it; its type is inferred again. Undo recomputes both.
    let lifetime = "SUM(Customers[Lifetime Sales])";
    let lifetime_before = number(scalar(&r, &doc, lifetime).await);
    let high = "CALCULATE(COUNTROWS(Customers), Customers[Value Tier] = \"High\") + 0";
    let high_before = scalar(&r, &doc, high).await;
    let doubled = r
        .run(
            "model.column.update",
            json!({"docId": doc, "table": "customers", "column": "lifetime sales",
                "expression": "CALCULATE(SUM(Orders[Line Amount])) * 2"}),
        )
        .await;
    assert_eq!(
        (
            &doubled["changed"],
            &doubled["table"],
            &doubled["name"],
            &doubled["dataType"],
            &doubled["dataTypeInferred"]
        ),
        (
            &json!(true),
            &json!("Customers"),
            &json!("Lifetime Sales"),
            &json!("double"),
            &json!(true)
        )
    );
    assert_eq!(
        recalculated(&doubled),
        ["Customers[Lifetime Sales] ok", "Customers[Value Tier] ok"]
    );
    assert!(close(
        number(scalar(&r, &doc, lifetime).await),
        2.0 * lifetime_before
    ));
    assert_eq!(
        scalar(&r, &doc, high).await,
        scalar(
            &r,
            &doc,
            "COUNTROWS(FILTER(Customers, Customers[Lifetime Sales] >= 3000)) + 0"
        )
        .await
    );
    let undone = undo().await;
    assert_eq!(recalculated(&undone), recalculated(&doubled), "{undone}");
    assert!(close(
        number(scalar(&r, &doc, lifetime).await),
        lifetime_before
    ));
    assert_eq!(scalar(&r, &doc, high).await, high_before);

    // Refused: a circular dependency (also on itself), DAX that fails, an
    // expression on a data column, a type on a calculated table's column,
    // nothing to change. Nothing is committed.
    let revision = r.run("doc.history", json!({"docId": doc})).await["revision"].clone();
    for params in [
        json!({"table": "Customers", "column": "Lifetime Sales", "expression": "LEN(Customers[Value Tier])"}),
        json!({"table": "Customers", "column": "Lifetime Sales", "expression": "Customers[Lifetime Sales] + 1"}),
        json!({"table": "Customers", "column": "Lifetime Sales", "expression": "Customers[Nope] + 1"}),
        json!({"table": "Customers", "column": "Lifetime Sales", "expression": "1 +"}),
        json!({"table": "Customers", "column": "Lifetime Sales", "expression": " "}),
        json!({"table": "Customers", "column": "Customer ID", "expression": "1"}),
        json!({"table": "Products Never Sold", "column": "Product ID", "dataType": "int64"}),
        json!({"table": "Customers", "column": "Lifetime Sales"}),
    ] {
        let mut params = params;
        params["docId"] = json!(doc);
        assert_eq!(
            error_code(r.try_run("model.column.update", params.clone()).await),
            OpErrorCode::InvalidParams,
            "{params}"
        );
    }
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(history["revision"], revision);
    assert!(close(
        number(scalar(&r, &doc, lifetime).await),
        lifetime_before
    ));
    // Properties of a data column can change; nothing is recalculated.
    let formatted = r
        .run(
            "model.column.update",
            json!({"docId": doc, "table": "Customers", "column": "Customer ID", "description": "Key"}),
        )
        .await;
    assert_eq!(
        (&formatted["changed"], &formatted["dataTypeInferred"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(recalculated(&formatted), Vec::<String>::new());
    undo().await;

    // A measure edit recomputes the columns that use the measure; the new
    // values need no M refresh (acceptance criterion 3).
    let spend = r
        .run(
            "model.column.create",
            json!({"docId": doc, "table": "Customers", "name": "Spend", "expression": "[Total Sales]"}),
        )
        .await;
    assert_eq!(recalculated(&spend), ["Customers[Spend] ok"]);
    let spend_sum = "SUM(Customers[Spend])";
    let spend_before = number(scalar(&r, &doc, spend_sum).await);
    let twice = r
        .run(
            "model.measure.update",
            json!({"docId": doc, "table": "Orders", "measure": "Total Sales",
                "expression": "SUM(Orders[Line Amount]) * 2"}),
        )
        .await;
    assert_eq!(recalculated(&twice), ["Customers[Spend] ok"]);
    assert!(close(
        number(scalar(&r, &doc, spend_sum).await),
        2.0 * spend_before
    ));
    let values = r.run("measures.values", json!({"docId": doc})).await;
    assert!(close(
        number(measure(&values, "Total Sales")["value"].clone()),
        2.0 * sales
    ));
    assert_eq!(*events.lock().unwrap(), Vec::<String>::new());
    // A format change recomputes nothing.
    let format = r
        .run(
            "model.measure.update",
            json!({"docId": doc, "table": "Orders", "measure": "Total Sales", "formatString": "0"}),
        )
        .await;
    assert_eq!(recalculated(&format), Vec::<String>::new());
    undo().await;
    undo().await;
    assert!(close(
        number(scalar(&r, &doc, spend_sum).await),
        spend_before
    ));
    undo().await;
    assert!(fails(spend_sum).await.is_err());

    // A relationship change recomputes every calculated table and column
    // that reads another table, in dependency order.
    let everything = |states: [&str; 7]| {
        [
            "Customers[Lifetime Sales]",
            "Customers[Value Tier]",
            "Orders[Line Cost]",
            "Orders[Is Returned]",
            "Customers[Has Orders]",
            "Products[Units Sold (All Time)]",
            "Products Never Sold",
        ]
        .iter()
        .zip(states)
        .map(|(node, state)| format!("{node} {state}"))
        .collect::<Vec<_>>()
    };
    let all_ok = everything(["ok"; 7]);
    // Deactivating Orders → Customers: a customer's lifetime sales are all
    // sales. Undo recomputes them.
    let all = r.run("model.relationships", json!({"docId": doc})).await;
    let customers = relationship(
        &all,
        ("Orders", "Customer ID"),
        ("Customers", "Customer ID"),
    )["relationshipId"]
        .as_u64()
        .unwrap();
    let products =
        relationship(&all, ("Orders", "Product ID"), ("Products", "Product ID"))["relationshipId"]
            .as_u64()
            .unwrap();
    let min_lifetime = "MIN(Customers[Lifetime Sales])";
    let min_before = number(scalar(&r, &doc, min_lifetime).await);
    let off = r
        .run(
            "model.relationship.update",
            json!({"docId": doc, "relationshipId": customers, "isActive": false}),
        )
        .await;
    assert_eq!(recalculated(&off), all_ok);
    assert!(close(number(scalar(&r, &doc, min_lifetime).await), sales));
    let on = undo().await;
    assert_eq!(recalculated(&on), all_ok);
    assert!(close(
        number(scalar(&r, &doc, min_lifetime).await),
        min_before
    ));

    // Deactivating Orders → Products: RELATED fails, so Line Cost loses its
    // values (and Total Cost errors), as do the objects that read the whole
    // Orders table, until undo computes them again.
    let cost = number(scalar(&r, &doc, "[Total Cost]").await);
    let off = r
        .run(
            "model.relationship.update",
            json!({"docId": doc, "relationshipId": products, "isActive": false}),
        )
        .await;
    let lost = ["ok", "ok", "error", "ok", "skipped", "skipped", "skipped"];
    assert_eq!(recalculated(&off), everything(lost));
    assert!(fails("[Total Cost]").await.is_err());
    assert!(fails("SUM(Products[Units Sold (All Time)])").await.is_err());
    let on = undo().await;
    assert_eq!(recalculated(&on), all_ok);
    assert!(close(number(scalar(&r, &doc, "[Total Cost]").await), cost));

    // Deleting a table a calculated column uses: that column errors, with
    // what reads all of Orders (its relationship goes too); undo brings the
    // table's data back and recomputes them.
    let returned = "CALCULATE(COUNTROWS(Orders), Orders[Is Returned] = \"Yes\") + 0";
    let returned_before = scalar(&r, &doc, returned).await;
    let deleted = r
        .run(
            "model.table.delete",
            json!({"docId": doc, "table": "Returns"}),
        )
        .await;
    assert_eq!(
        recalculated(&deleted),
        [
            "Orders[Is Returned] error",
            "Customers[Lifetime Sales] ok",
            "Customers[Value Tier] ok",
            "Orders[Line Cost] ok",
            "Customers[Has Orders] skipped",
            "Products[Units Sold (All Time)] skipped",
            "Products Never Sold skipped",
        ]
    );
    assert!(fails(returned).await.is_err());
    assert_eq!(recalculated(&undo().await), all_ok);
    assert_eq!(scalar(&r, &doc, returned).await, returned_before);

    // None of it re-evaluated an M partition.
    assert_eq!(*events.lock().unwrap(), Vec::<String>::new());
}

#[tokio::test]
async fn hierarchy_create_and_delete_through_the_registry() {
    let Some(pbip) = fixture(PBIP) else {
        eprintln!("SKIP: {PBIP} missing");
        return;
    };
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let with_doc = |params: Value| {
        let mut params = params;
        params["docId"] = json!(doc);
        params
    };
    let create = |params: Value| r.try_run("model.hierarchy.create", with_doc(params));
    let delete = |params: Value| r.try_run("model.hierarchy.delete", with_doc(params));

    let out = create(json!({"table": "stores", "name": "Places",
        "levels": [{"column": "Region"}, {"column": "store name", "name": "Store"}]}))
    .await
    .unwrap();
    let id = out["hierarchyId"].as_u64().unwrap();
    assert_eq!(
        (
            &out["changed"],
            &out["revision"],
            &out["table"],
            &out["name"],
            &out["changedObjectIds"]
        ),
        (
            &json!(true),
            &json!(1),
            &json!("Stores"),
            &json!("Places"),
            &json!([id])
        ),
        "{out}"
    );
    assert_eq!(out["levelIds"], json!([id + 1, id + 2]), "{out}");

    // Desktop's checks: a free name, levels on different columns of the table.
    for bad in [
        json!({"table": "Stores", "name": "Region", "levels": [{"column": "Region"}]}),
        json!({"table": "Stores", "name": "geography", "levels": [{"column": "Region"}]}),
        json!({"table": "Stores", "name": "H", "levels": []}),
        json!({"table": "Stores", "name": "H", "levels": [{"column": "Nope"}]}),
        json!({"table": "Stores", "name": "H",
            "levels": [{"column": "Region"}, {"column": "Region", "name": "Again"}]}),
    ] {
        assert_eq!(
            error_code(create(bad.clone()).await),
            OpErrorCode::InvalidParams,
            "{bad}"
        );
    }

    // A dry run lists the report fields on the hierarchy and changes nothing.
    let out =
        delete(json!({"table": "Products", "hierarchy": "product hierarchy", "dryRun": true}))
            .await
            .unwrap();
    assert_eq!(
        (
            &out["changed"],
            &out["kind"],
            &out["name"],
            &out["revision"]
        ),
        (
            &json!(false),
            &json!("hierarchy"),
            &json!("Product Hierarchy"),
            &json!(1)
        ),
        "{out}"
    );
    let dependents = out["dependents"].as_array().unwrap();
    assert_eq!(dependents.len(), 1, "{out}");
    let location = dependents[0]["location"].as_str().unwrap();
    assert!(
        location.contains("(pivotTable) on page 'Product Detail'"),
        "{location}"
    );
    assert_eq!(dependents[0]["kind"], "visual", "{out}");
    let uses = r
        .run(
            "model.dependencies",
            with_doc(json!({"objectId": out["objectId"]})),
        )
        .await;
    assert_eq!(
        (&uses["kind"], &uses["table"], &uses["dependents"]),
        (&json!("hierarchy"), &json!("Products"), &out["dependents"]),
        "{uses}"
    );

    let out = delete(json!({"hierarchyId": id})).await.unwrap();
    assert_eq!(
        (&out["changed"], &out["revision"], &out["name"]),
        (&json!(true), &json!(2), &json!("Places")),
        "{out}"
    );
    assert_eq!(
        error_code(delete(json!({"hierarchyId": id})).await),
        OpErrorCode::NotFound
    );
    r.run("doc.undo", with_doc(json!({}))).await;
    let out = delete(json!({"table": "Stores", "hierarchy": "Places", "dryRun": true}))
        .await
        .unwrap();
    assert_eq!(out["objectId"], json!(id), "undo restores the same id");
    assert_eq!(
        error_code(delete(json!({"table": "Stores", "column": "Region"})).await),
        OpErrorCode::InvalidParams
    );

    // One group: create over a column and delete another hierarchy.
    let out = r
        .run(
            "doc.applyEdits",
            with_doc(json!({"edits": [
                {"type": "createHierarchy", "table": "Products", "name": "By Brand",
                    "levels": [{"column": "Category"}, {"column": "Product Name"}]},
                {"type": "deleteHierarchy", "table": "Products", "hierarchy": "Product Hierarchy"}
            ]})),
        )
        .await;
    assert_eq!(out["revision"], json!(4), "{out}");
    assert_eq!(
        out["changedObjectIds"].as_array().unwrap().len(),
        2,
        "{out}"
    );
    r.run("doc.undo", with_doc(json!({}))).await;
    let out =
        delete(json!({"table": "Products", "hierarchy": "Product Hierarchy", "dryRun": true}))
            .await
            .unwrap();
    assert_eq!(out["name"], json!("Product Hierarchy"), "{out}");
    assert_eq!(
        error_code(delete(json!({"table": "Products", "hierarchy": "By Brand"})).await),
        OpErrorCode::NotFound
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn hierarchy_update_through_the_registry() {
    let (Some(pbip), Some(map)) = (fixture(PBIP), fixture(BLOB_MAP)) else {
        eprintln!("SKIP: {PBIP} missing");
        return;
    };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "source": "query", "autoRefresh": false}))
        .await;
    let with_doc = |params: Value| {
        let mut params = params;
        params["docId"] = json!(doc);
        params
    };
    let update = |params: Value| r.try_run("model.hierarchy.update", with_doc(params));
    let hierarchies = |table: &'static str| {
        let tables = r.run("model.tables", with_doc(json!({})));
        async move {
            let tables = tables.await;
            tables["tables"]
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["name"] == table)
                .unwrap()["hierarchies"]
                .clone()
        }
    };
    let revision = || async { r.run("doc.history", with_doc(json!({}))).await["revision"].clone() };

    // Without changes: the ids, and nothing changes.
    let out = update(json!({"table": "products", "hierarchy": "product hierarchy"}))
        .await
        .unwrap();
    assert_eq!(
        (&out["changed"], &out["table"], &out["name"]),
        (
            &json!(false),
            &json!("Products"),
            &json!("Product Hierarchy")
        ),
        "{out}"
    );
    let id = out["hierarchyId"].as_u64().unwrap();
    let levels: Vec<u64> = out["levelIds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l.as_u64().unwrap())
        .collect();
    assert_eq!(levels.len(), 3, "{out}");
    let original = hierarchies("Products").await;
    let price = r
        .run(
            "model.column.update",
            with_doc(json!({"table": "Products", "column": "List Price", "isHidden": false})),
        )
        .await["columnId"]
        .as_u64()
        .unwrap();
    let region = r
        .run(
            "model.column.update",
            with_doc(json!({"table": "Stores", "column": "Region", "isHidden": false})),
        )
        .await["columnId"]
        .as_u64()
        .unwrap();

    // One edit: name, description, folder, hidden; a renamed level, a
    // swap, a removed level and a new one by column id.
    let out = update(json!({"hierarchyId": id, "name": "Catalog",
    "description": "Browse the catalog", "displayFolder": "Browse\\Products", "isHidden": true,
    "levels": [
        {"levelId": levels[1]},
        {"levelId": levels[0], "name": "Group"},
        {"columnId": price}
    ]}))
    .await
    .unwrap();
    assert_eq!(
        (&out["changed"], &out["revision"], &out["name"]),
        (&json!(true), &json!(1), &json!("Catalog")),
        "{out}"
    );
    let ids = out["levelIds"].as_array().unwrap();
    assert_eq!((&ids[0], &ids[1]), (&json!(levels[1]), &json!(levels[0])));
    assert!(!levels.contains(&ids[2].as_u64().unwrap()), "{out}");
    assert_eq!(
        hierarchies("Products").await,
        json!([{"name": "Catalog", "isHidden": true, "description": "Browse the catalog",
        "displayFolder": "Browse\\Products", "levels": [
            {"name": "Subcategory", "column": "Subcategory"},
            {"name": "Group", "column": "Category"},
            {"name": "List Price", "column": "List Price"}
        ]}])
    );

    // The matrix on the hierarchy follows the renames and still renders.
    let visuals = r
        .run(
            "report.visuals",
            with_doc(json!({"report": "Overview", "page": "Product Detail"})),
        )
        .await
        .to_string();
    assert!(
        visuals.contains("Products.Catalog.Group") && !visuals.contains("Product Hierarchy"),
        "{visuals}"
    );
    let page = r
        .run(
            "render.page",
            with_doc(json!({"report": "Overview", "page": "Product Detail"})),
        )
        .await;
    assert_eq!(page["ok"], true, "{}", page["visuals"]);

    // Typed refusals change nothing.
    for (bad, code) in [
        (
            json!({"hierarchyId": id, "levels": []}),
            OpErrorCode::InvalidParams,
        ),
        (
            json!({"hierarchyId": id, "levels": [{"column": "Nope"}]}),
            OpErrorCode::InvalidParams,
        ),
        (
            json!({"hierarchyId": id, "levels": [{"columnId": region}]}),
            OpErrorCode::InvalidParams,
        ),
        (
            json!({"hierarchyId": id, "levels": [{"column": "Category", "columnId": price}]}),
            OpErrorCode::InvalidParams,
        ),
        (
            json!({"hierarchyId": id, "levels": [{"levelId": levels[1]}, {"column": "Subcategory"}]}),
            OpErrorCode::InvalidParams,
        ),
        (
            json!({"hierarchyId": id, "levels": [{"levelId": levels[1]}, {"column": "Category", "name": "Subcategory"}]}),
            OpErrorCode::InvalidParams,
        ),
        (
            json!({"hierarchyId": id, "levels": [{"levelId": levels[2]}]}),
            OpErrorCode::InvalidParams,
        ),
        (
            json!({"hierarchyId": id, "levels": [{"levelId": levels[1]}, {"levelId": levels[1]}]}),
            OpErrorCode::InvalidParams,
        ),
        (
            json!({"hierarchyId": id, "levels": [{"name": "Level"}]}),
            OpErrorCode::InvalidParams,
        ),
        (
            json!({"hierarchyId": id, "name": "Category"}),
            OpErrorCode::InvalidParams,
        ),
        (
            json!({"hierarchyId": id, "name": ""}),
            OpErrorCode::InvalidParams,
        ),
        (json!({"hierarchyId": price}), OpErrorCode::InvalidParams),
        (
            json!({"table": "Products", "hierarchy": "Product Hierarchy"}),
            OpErrorCode::NotFound,
        ),
    ] {
        assert_eq!(error_code(update(bad.clone()).await), code, "{bad}");
    }
    assert_eq!(revision().await, json!(1));

    // One undo step restores everything, the report fields included.
    r.run("doc.undo", with_doc(json!({}))).await;
    assert_eq!(hierarchies("Products").await, original);
    let visuals = r
        .run(
            "report.visuals",
            with_doc(json!({"report": "Overview", "page": "Product Detail"})),
        )
        .await
        .to_string();
    assert!(
        visuals.contains("Products.Product Hierarchy.Category"),
        "{visuals}"
    );

    // In a group with other edits, one undo step too: a hierarchy and the
    // properties of columns and measures of several tables at once.
    let out = r
        .run(
            "doc.applyEdits",
            with_doc(json!({"edits": [
                {"type": "updateHierarchy", "table": "Stores", "hierarchy": "Geography",
                    "displayFolder": "Places", "levels": [{"column": "Region"}]},
                {"type": "updateColumn", "table": "Stores", "column": "City", "displayFolder": "Places", "isHidden": true},
                {"type": "updateColumn", "table": "Products", "column": "Category", "displayFolder": "Places", "isHidden": true},
                {"type": "updateMeasure", "table": "Orders", "measure": "Total Sales", "displayFolder": "Places", "isHidden": true}
            ]})),
        )
        .await;
    assert_eq!(out["revision"], json!(3), "{out}");
    let stores = hierarchies("Stores").await;
    assert_eq!(
        (&stores[0]["displayFolder"], &stores[0]["levels"]),
        (
            &json!("Places"),
            &json!([{"name": "Region", "column": "Region"}])
        )
    );
    r.run("doc.undo", with_doc(json!({}))).await;
    let stores = hierarchies("Stores").await;
    assert_eq!(stores[0]["levels"].as_array().unwrap().len(), 2);
    assert!(stores[0].get("displayFolder").is_none(), "{stores}");
    let tables = r.run("model.tables", with_doc(json!({}))).await.to_string();
    assert!(!tables.contains("\"Places\""), "{tables}");

    // In a group, each hierarchy edit applies to the hierarchy as the
    // earlier edits left it: none of them is lost.
    let batch = |edits: Value| r.try_run("doc.applyEdits", with_doc(json!({ "edits": edits })));
    let product_detail = || async {
        r.run(
            "report.visuals",
            with_doc(json!({"report": "Overview", "page": "Product Detail"})),
        )
        .await
        .to_string()
    };
    batch(json!([
        {"type": "setDescription", "objectId": id, "text": "Browse the catalog"},
        {"type": "updateHierarchy", "hierarchyId": id, "isHidden": true}
    ]))
    .await
    .unwrap();
    let products = hierarchies("Products").await;
    assert_eq!(
        (&products[0]["description"], &products[0]["isHidden"]),
        (&json!("Browse the catalog"), &json!(true)),
        "{products}"
    );
    r.run("doc.undo", with_doc(json!({}))).await;
    assert_eq!(hierarchies("Products").await, original);

    batch(json!([
        {"type": "updateHierarchy", "hierarchyId": id, "name": "Catalog"},
        {"type": "updateHierarchy", "hierarchyId": id, "isHidden": true}
    ]))
    .await
    .unwrap();
    let products = hierarchies("Products").await;
    assert_eq!(
        (&products[0]["name"], &products[0]["isHidden"]),
        (&json!("Catalog"), &json!(true)),
        "{products}"
    );
    let visuals = product_detail().await;
    assert!(
        visuals.contains("Products.Catalog.Category") && !visuals.contains("Product Hierarchy"),
        "{visuals}"
    );
    r.run("doc.undo", with_doc(json!({}))).await;
    assert_eq!(hierarchies("Products").await, original);

    batch(json!([
        {"type": "updateHierarchy", "hierarchyId": id,
            "levels": [{"levelId": levels[0], "name": "Group"}, {"levelId": levels[1]}]},
        {"type": "updateHierarchy", "hierarchyId": id,
            "levels": [{"levelId": levels[1], "name": "Sub"}, {"levelId": levels[0]}]}
    ]))
    .await
    .unwrap();
    assert_eq!(
        hierarchies("Products").await[0]["levels"],
        json!([
            {"name": "Sub", "column": "Subcategory"},
            {"name": "Group", "column": "Category"}
        ])
    );
    let visuals = product_detail().await;
    assert!(
        visuals.contains("Products.Product Hierarchy.Group"),
        "{visuals}"
    );
    r.run("doc.undo", with_doc(json!({}))).await;
    assert_eq!(hierarchies("Products").await, original);

    // A level an earlier edit of the group removed is refused, and the
    // group changes nothing.
    let before = revision().await;
    let refused = batch(json!([
        {"type": "updateHierarchy", "hierarchyId": id, "levels": [{"levelId": levels[0]}]},
        {"type": "updateHierarchy", "hierarchyId": id, "levels": [{"levelId": levels[1]}]}
    ]))
    .await;
    assert_eq!(error_code(refused), OpErrorCode::InvalidParams);
    assert_eq!(revision().await, before);
    assert_eq!(hierarchies("Products").await, original);
}

#[tokio::test]
async fn calculated_table_create_through_the_registry() {
    let (Some(pbip), Some(map)) = (fixture(PBIP), fixture(BLOB_MAP)) else {
        eprintln!("SKIP: {PBIP} missing");
        return;
    };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "source": "query", "autoRefresh": false}))
        .await;
    let with_doc = |params: Value| {
        let mut params = params;
        params["docId"] = json!(doc);
        params
    };
    let create = |params: Value| r.try_run("model.table.create", with_doc(params));
    let number = |v: Value| v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"));

    // Without data the types come from the columns the result's columns
    // stem from and from the formula, and a refresh computes the table.
    let out = create(json!({"name": "Regions", "expression": "VALUES(Stores[Region])"}))
        .await
        .unwrap();
    let id = out["tableId"].as_u64().unwrap();
    assert_eq!(
        (
            &out["changed"],
            &out["revision"],
            &out["name"],
            &out["changedObjectIds"]
        ),
        (&json!(true), &json!(1), &json!("Regions"), &json!([id])),
        "{out}"
    );
    assert_eq!(
        out["columns"],
        json!([{"columnId": id + 1, "name": "Region", "dataType": "string",
            "sourceColumn": "Stores[Region]"}]),
        "{out}"
    );
    let device_pages = |name: &str| {
        json!({"name": name,
        "expression": "ADDCOLUMNS(VALUES('Web Sessions'[Device]), \"Pages\", CALCULATE(SUM('Web Sessions'[Pages Viewed])), \"Share\", DIVIDE(CALCULATE([Sessions]), [Sessions (All Devices)]))"})
    };
    let device_columns = [
        (
            json!("Device"),
            json!("string"),
            json!("Web Sessions[Device]"),
        ),
        (json!("Pages"), json!("int64"), json!("[Pages]")),
        (json!("Share"), json!("double"), json!("[Share]")),
    ];
    let columns_of = |out: &Value| -> Vec<_> {
        out["columns"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                (
                    c["name"].clone(),
                    c["dataType"].clone(),
                    c["sourceColumn"].clone(),
                )
            })
            .collect()
    };
    let out = create(device_pages("Device Pages")).await.unwrap();
    assert_eq!(columns_of(&out), device_columns, "{out}");
    for bad in [
        json!({"name": "T",
            "expression": "ADDCOLUMNS(VALUES(Stores[Region]), \"X\", Stores[Nope])"}),
        json!({"name": "T",
            "expression": "ADDCOLUMNS(VALUES(Stores[Region]), \"X\", BLANK())"}),
    ] {
        assert_eq!(
            error_code(create(bad.clone()).await),
            OpErrorCode::InvalidParams,
            "{bad}"
        );
    }
    let refresh = r.run("data.refresh", with_doc(json!({}))).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    let regions = number(scalar(&r, &doc, "COUNTROWS(Regions)").await);
    assert!(regions > 1.0, "{regions}");
    assert_eq!(
        regions,
        number(scalar(&r, &doc, "COUNTROWS(VALUES(Stores[Region]))").await)
    );
    let pages = number(scalar(&r, &doc, "SUM('Device Pages'[Pages])").await);
    let all = number(scalar(&r, &doc, "SUM('Web Sessions'[Pages Viewed])").await);
    assert_eq!(pages, all);

    // Over loaded data the types come from the values and the table is
    // computed at once.
    let out = create(device_pages("Device Share")).await.unwrap();
    assert_eq!(columns_of(&out), device_columns, "{out}");
    let pages = number(scalar(&r, &doc, "SUM('Device Share'[Pages])").await);
    assert_eq!(pages, all);
    let share = number(scalar(&r, &doc, "SUM('Device Share'[Share])").await);
    assert!((share - 1.0).abs() < 1e-9, "{share}");

    // A calculated column on the new table is computed too.
    let out = r
        .run(
            "model.column.create",
            with_doc(json!({"table": "Regions", "name": "Length",
                "expression": "LEN(Regions[Region])"})),
        )
        .await;
    assert_eq!(out["dataType"], json!("int64"), "{out}");
    assert_eq!(
        scalar(&r, &doc, "SUM(Regions[Length])").await,
        scalar(
            &r,
            &doc,
            "SUMX(VALUES(Stores[Region]), LEN(Stores[Region]))"
        )
        .await
    );

    // Refusals: a taken name, a broken or empty expression, a scalar, and
    // duplicate column names.
    for bad in [
        json!({"name": "orders", "expression": "VALUES(Stores[Region])"}),
        json!({"name": "Regions", "expression": "VALUES(Stores[Region])"}),
        json!({"name": "T", "expression": "VALUES(Stores[Region]"}),
        json!({"name": "T", "expression": "  "}),
        json!({"name": "T", "expression": "1 + 1"}),
        json!({"name": "T", "expression": "VALUES(Stores[Nope])"}),
        json!({"name": "T",
            "expression": "SELECTCOLUMNS(Stores, \"A\", Stores[Region], \"A\", Stores[City])"}),
        json!({"name": "", "expression": "VALUES(Stores[Region])"}),
    ] {
        assert_eq!(
            error_code(create(bad.clone()).await),
            OpErrorCode::InvalidParams,
            "{bad}"
        );
    }

    // Undo removes the column, the three tables in turn; redo brings the
    // first back with the same id and computes it again.
    for _ in 0..4 {
        r.run("doc.undo", with_doc(json!({}))).await;
    }
    let gone = r
        .try_run(
            "dax.query",
            with_doc(json!({"query": "EVALUATE ROW(\"n\", COUNTROWS(Regions))"})),
        )
        .await;
    assert!(gone.is_err(), "{gone:?}");
    r.run("doc.redo", with_doc(json!({}))).await;
    r.run("doc.redo", with_doc(json!({}))).await;
    assert_eq!(
        scalar(&r, &doc, "COUNTROWS(Regions)").await,
        scalar(&r, &doc, "COUNTROWS(VALUES(Stores[Region]))").await
    );
    let out = r
        .run(
            "model.table.delete",
            with_doc(json!({"table": "Regions", "dryRun": true})),
        )
        .await;
    assert_eq!(out["objectId"], json!(id), "redo keeps the id: {out}");

    // One group: a calculated table and the deletion of another.
    let out = r
        .run(
            "doc.applyEdits",
            with_doc(json!({"edits": [
                {"type": "createTable", "name": "Segments",
                    "expression": "DISTINCT(Customers[Segment])"},
                {"type": "deleteTable", "table": "Device Pages"}
            ]})),
        )
        .await;
    assert_eq!(
        out["changedObjectIds"].as_array().unwrap().len(),
        2,
        "{out}"
    );
    assert_eq!(
        scalar(&r, &doc, "COUNTROWS(Segments)").await,
        scalar(&r, &doc, "COUNTROWS(DISTINCT(Customers[Segment]))").await
    );
    r.run("doc.undo", with_doc(json!({}))).await;
    assert_eq!(
        number(scalar(&r, &doc, "SUM('Device Pages'[Pages])").await),
        all
    );
}

#[tokio::test]
async fn enter_data_tables_through_the_registry() {
    let (Some(pbip), Some(map)) = (fixture(PBIP), fixture(BLOB_MAP)) else {
        eprintln!("SKIP: {PBIP} missing");
        return;
    };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "source": "query", "autoRefresh": false}))
        .await;
    let with_doc = |params: Value| {
        let mut params = params;
        params["docId"] = json!(doc);
        params
    };
    let number = |v: Value| v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"));
    let rows = json!([
        ["North", "1200", "10%"],
        ["South", null, "25%"],
        ["Ünïcode \"q\" , [x]", "-3", null]
    ]);

    // Created on a document without data: the table is loaded at once.
    let out = r
        .run(
            "model.enterData",
            with_doc(json!({"name": "Goals", "columns": [
                {"name": "Region"}, {"name": "Goal"},
                {"name": "Share", "dataType": "percentage"}
            ], "rows": rows})),
        )
        .await;
    let id = out["tableId"].as_u64().unwrap();
    assert_eq!(
        (
            &out["changed"],
            &out["revision"],
            &out["name"],
            &out["rows"]
        ),
        (&json!(true), &json!(1), &json!("Goals"), &json!(3)),
        "{out}"
    );
    assert_eq!(
        out["columns"],
        json!([
            {"columnId": id + 1, "name": "Region", "dataType": "text"},
            {"columnId": id + 2, "name": "Goal", "dataType": "wholeNumber"},
            {"columnId": id + 3, "name": "Share", "dataType": "percentage"}
        ]),
        "{out}"
    );
    assert_eq!(
        scalar(&r, &doc, "COUNTROWS(Goals)").await,
        json!(3),
        "the new table is loaded"
    );
    assert_eq!(number(scalar(&r, &doc, "SUM(Goals[Goal])").await), 1197.0);
    let share = number(scalar(&r, &doc, "SUM(Goals[Share])").await);
    assert!((share - 0.35).abs() < 1e-9, "{share}");
    let got = r
        .run("model.enterData.get", with_doc(json!({"table": "goals"})))
        .await;
    assert_eq!(
        (&got["tableId"], &got["enterData"], &got["rows"]),
        (&json!(id), &json!(true), &rows),
        "{got}"
    );
    let model = r.run("model.tables", with_doc(json!({}))).await;
    let goals = table(&model["tables"], "Goals");
    assert_eq!(goals["columns"].as_array().unwrap().len(), 3, "{goals}");

    // A measure on it, then an edit: a row more, a column retyped, one
    // removed and one added. The table keeps its id, the kept columns
    // theirs, and the measure works on the new values.
    r.run(
        "model.measure.create",
        with_doc(json!({"table": "Goals", "name": "Total Goal",
            "expression": "SUM(Goals[Goal])"})),
    )
    .await;
    let edited = json!([
        ["North", "1200.5", "a"],
        ["South", null, null],
        ["West", "800", ""]
    ]);
    let update = |columns: Value, rows: Value| {
        r.try_run(
            "model.enterData.update",
            with_doc(json!({"table": "Goals", "columns": columns, "rows": rows})),
        )
    };
    let out = update(
        json!([{"name": "Region"}, {"name": "goal", "dataType": "decimalNumber"},
            {"name": "Note"}]),
        edited.clone(),
    )
    .await
    .unwrap();
    assert_eq!(
        (
            &out["tableId"],
            &out["revision"],
            &out["addedColumns"],
            &out["removedColumns"]
        ),
        (&json!(id), &json!(3), &json!(["Note"]), &json!(["Share"])),
        "{out}"
    );
    assert_eq!(out["columns"][0]["columnId"], json!(id + 1), "{out}");
    assert_eq!(
        (
            &out["columns"][1]["columnId"],
            &out["columns"][1]["modelName"]
        ),
        (&json!(id + 2), &json!("Goal")),
        "{out}"
    );
    assert_eq!(
        number(scalar(&r, &doc, "[Total Goal]").await),
        2000.5,
        "the measure sees the new rows"
    );
    assert_eq!(scalar(&r, &doc, "COUNTROWS(Goals)").await, json!(3));
    let got = r
        .run("model.enterData.get", with_doc(json!({"tableId": id})))
        .await;
    assert_eq!(got["rows"], edited, "{got}");

    // Undo brings the first content back, redo the edit.
    r.run("doc.undo", with_doc(json!({}))).await;
    assert_eq!(number(scalar(&r, &doc, "[Total Goal]").await), 1197.0);
    let got = r
        .run("model.enterData.get", with_doc(json!({"tableId": id})))
        .await;
    assert_eq!(got["rows"], rows, "{got}");
    r.run("doc.redo", with_doc(json!({}))).await;
    assert_eq!(number(scalar(&r, &doc, "[Total Goal]").await), 2000.5);

    // Refusals: names, shapes, values, a taken table name, a table that is
    // not an Enter data table, a removed column a hierarchy uses.
    let create = |params: Value| r.try_run("model.enterData", with_doc(params));
    for bad in [
        json!({"name": "orders", "columns": [{"name": "A"}]}),
        json!({"name": " ", "columns": [{"name": "A"}]}),
        json!({"name": "T", "columns": []}),
        json!({"name": "T", "columns": [{"name": "A"}, {"name": " "}]}),
        json!({"name": "T", "columns": [{"name": "A"}, {"name": "a"}]}),
        json!({"name": "T", "columns": [{"name": "A"}], "rows": [["1", "2"]]}),
        json!({"name": "T", "columns": [{"name": "A", "dataType": "wholeNumber"}],
            "rows": [["x"]]}),
        json!({"name": "T", "columns": [{"name": "A", "dataType": "bogus"}]}),
        json!({"name": "T", "columns": [{"name": "A"}], "extra": 1}),
    ] {
        assert_eq!(
            error_code(create(bad.clone()).await),
            OpErrorCode::InvalidParams,
            "{bad}"
        );
    }
    // Queries share one namespace in M: a shared expression's name (a
    // parameter, a function) is taken too.
    for taken in ["StorageContainerUrl", "fncleankey"] {
        let refused = create(json!({"name": taken, "columns": [{"name": "A"}]}))
            .await
            .expect_err(taken);
        assert_eq!(refused.code, OpErrorCode::InvalidParams, "{taken}");
        assert!(refused.message.contains("query"), "{}", refused.message);
    }
    let not_enter_data = r
        .try_run(
            "model.enterData.update",
            with_doc(json!({"table": "Orders", "columns": [{"name": "A"}]})),
        )
        .await;
    assert_eq!(error_code(not_enter_data), OpErrorCode::InvalidParams);
    let orders = r
        .run("model.enterData.get", with_doc(json!({"table": "Orders"})))
        .await;
    assert_eq!(
        (&orders["enterData"], &orders["rows"]),
        (&json!(false), &json!([]))
    );
    r.run(
        "model.hierarchy.create",
        with_doc(json!({"table": "Goals", "name": "By Region",
            "levels": [{"column": "Region"}]})),
    )
    .await;
    let refused = update(json!([{"name": "Goal"}]), json!([["1"]])).await;
    let message = refused.expect_err("a hierarchy uses Region").message;
    assert!(message.contains("hierarch"), "{message}");
    assert_eq!(scalar(&r, &doc, "COUNTROWS(Goals)").await, json!(3));
}

#[tokio::test]
async fn calculated_table_update_through_the_registry() {
    let (Some(pbip), Some(map)) = (fixture(PBIP), fixture(BLOB_MAP)) else {
        eprintln!("SKIP: {PBIP} missing");
        return;
    };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "source": "query", "autoRefresh": false}))
        .await;
    let with_doc = |params: Value| {
        let mut params = params;
        params["docId"] = json!(doc);
        params
    };
    let update = |params: Value| r.try_run("model.table.update", with_doc(params));
    let number = |v: Value| v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"));
    let table = |name: &'static str| {
        let r = &r;
        let doc = doc.clone();
        async move {
            let out = r.run("model.tables", json!({"docId": doc})).await;
            out["tables"]
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["name"] == name)
                .cloned()
                .unwrap_or_else(|| panic!("no table {name}: {out}"))
        }
    };
    let column = |t: &Value, name: &str| {
        t["columns"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == name)
            .cloned()
            .unwrap_or_else(|| panic!("no column {name}: {t}"))
    };
    let names = |out: &Value| -> Vec<String> {
        out["columns"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].as_str().unwrap().to_owned())
            .collect()
    };
    let refresh = r.run("data.refresh", with_doc(json!({}))).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    let never_sold = "COUNTROWS(FILTER(ALL(Products), ISEMPTY(RELATEDTABLE(Orders))))";
    let count = number(scalar(&r, &doc, never_sold).await);
    assert!(count > 0.0, "{count}");

    // Description and visibility of a data table: no recomputation.
    let out = update(json!({"table": "Orders", "description": "Order lines", "isHidden": true}))
        .await
        .unwrap();
    let orders = out["tableId"].as_u64().unwrap();
    assert_eq!(
        (&out["changed"], &out["changedObjectIds"], &out["name"]),
        (&json!(true), &json!([orders]), &json!("Orders")),
        "{out}"
    );
    assert!(out.get("recalculated").is_none(), "{out}");
    assert!(out.get("addedColumns").is_none(), "{out}");
    let t = table("Orders").await;
    assert_eq!(
        (&t["description"], &t["isHidden"]),
        (&json!("Order lines"), &json!(true)),
        "{t}"
    );
    let out = update(json!({"tableId": orders, "description": "", "isHidden": false}))
        .await
        .unwrap();
    assert_eq!(out["changed"], json!(true), "{out}");
    let t = table("Orders").await;
    assert!(t.get("description").is_none(), "{t}");

    // A new expression: kept columns keep their ids and properties, the
    // result's new column is added and the columns it no longer returns
    // are removed; the table and its measure are computed at once.
    let before = table("Products Never Sold").await;
    let out = update(json!({"table": "Products Never Sold",
        "expression": "SELECTCOLUMNS(FILTER(ALL(Products), ISEMPTY(RELATEDTABLE(Orders))), \"Product ID\", Products[Product ID], \"Product\", Products[Product Name], \"Unit Cost\", Products[Unit Cost])"}))
    .await
    .unwrap();
    let id = out["tableId"].as_u64().unwrap();
    assert_eq!(names(&out), ["Product ID", "Product", "Unit Cost"], "{out}");
    assert_eq!(out["addedColumns"], json!(["Unit Cost"]), "{out}");
    assert_eq!(
        out["removedColumns"],
        json!(["Category", "List Price"]),
        "{out}"
    );
    assert_eq!(
        out["recalculated"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| (c["objectId"].clone(), c["status"]["state"].clone()))
            .collect::<Vec<_>>(),
        [(json!(id), json!("ok"))],
        "{out}"
    );
    let after = table("Products Never Sold").await;
    for kept in ["Product ID", "Product"] {
        assert_eq!(column(&after, kept), column(&before, kept), "{kept}");
    }
    let unit_cost = column(&after, "Unit Cost");
    assert_eq!(
        (
            &unit_cost["dataType"],
            &unit_cost["summarizeBy"],
            &unit_cost["sourceColumn"]
        ),
        (
            &column(&table("Products").await, "Unit Cost")["dataType"],
            &json!("sum"),
            &json!("[Unit Cost]")
        ),
        "{unit_cost}"
    );
    assert_eq!(
        number(scalar(&r, &doc, "COUNTROWS('Products Never Sold')").await),
        count
    );
    assert_eq!(
        scalar(&r, &doc, "SUM('Products Never Sold'[Unit Cost])").await,
        scalar(
            &r,
            &doc,
            "SUMX(FILTER(ALL(Products), ISEMPTY(RELATEDTABLE(Orders))), Products[Unit Cost])"
        )
        .await
    );
    assert_eq!(
        number(scalar(&r, &doc, "[Products Never Sold Count]").await),
        count
    );

    // An inferred data type follows the values, and summarization with it.
    let created = r
        .run(
            "model.table.create",
            with_doc(json!({"name": "Regions", "expression": "VALUES(Stores[Region])"})),
        )
        .await;
    let region = created["columns"][0]["columnId"].clone();
    let out = update(json!({"table": "Regions",
        "expression": "SELECTCOLUMNS(VALUES(Stores[Region]), \"Region\", LEN(Stores[Region]))"}))
    .await
    .unwrap();
    assert_eq!(
        out["columns"],
        json!([{"columnId": region, "name": "Region", "dataType": "int64",
            "sourceColumn": "[Region]"}]),
        "{out}"
    );
    assert_eq!(
        column(&table("Regions").await, "Region")["summarizeBy"],
        json!("sum")
    );
    assert_eq!(
        scalar(&r, &doc, "SUM(Regions[Region])").await,
        scalar(
            &r,
            &doc,
            "SUMX(VALUES(Stores[Region]), LEN(Stores[Region]))"
        )
        .await
    );

    // Refusals: no change, a data table's expression, a broken, empty or
    // circular expression, a removed column still used (Date's hierarchy
    // and sort order), a column named like a measure, an unknown table.
    let refused = [
        json!({"table": "Regions"}),
        json!({"table": "Orders", "expression": "VALUES(Stores[Region])"}),
        json!({"table": "Regions", "expression": "VALUES(Stores[Region]"}),
        json!({"table": "Regions", "expression": " "}),
        json!({"table": "Regions", "expression": "VALUES(Stores[Nope])"}),
        json!({"table": "Regions", "expression": "1 + 1"}),
        json!({"table": "Regions", "expression": "ADDCOLUMNS(Regions, \"N\", 1)"}),
        json!({"table": "Date",
            "expression": "CALENDAR(DATE(2024, 1, 1), DATE(2025, 12, 31))"}),
        json!({"table": "Products Never Sold",
            "expression": "ROW(\"Products Never Sold Count\", 1)"}),
    ];
    for bad in refused {
        let e = update(bad.clone()).await.unwrap_err();
        assert_eq!(e.code, OpErrorCode::InvalidParams, "{bad}: {}", e.message);
        if bad["expression"]
            .as_str()
            .is_some_and(|x| x.contains("Regions,"))
        {
            assert!(e.message.contains("circular dependency"), "{}", e.message);
        }
        if bad["table"] == "Date" {
            assert!(
                e.message.contains("[Year], which is used by level 'Year'"),
                "{}",
                e.message
            );
        }
    }
    assert_eq!(
        error_code(update(json!({"table": "Nope", "isHidden": true})).await),
        OpErrorCode::NotFound
    );

    // Undo restores the columns and the values; redo changes them again
    // with the same ids.
    r.run("doc.undo", with_doc(json!({}))).await;
    r.run("doc.undo", with_doc(json!({}))).await;
    r.run("doc.undo", with_doc(json!({}))).await;
    assert_eq!(table("Products Never Sold").await, before);
    assert_eq!(
        number(scalar(&r, &doc, "COUNTROWS('Products Never Sold')").await),
        count
    );
    assert_eq!(
        scalar(&r, &doc, "SUM('Products Never Sold'[List Price])").await,
        scalar(
            &r,
            &doc,
            "SUMX(FILTER(ALL(Products), ISEMPTY(RELATEDTABLE(Orders))), Products[List Price])"
        )
        .await
    );
    r.run("doc.redo", with_doc(json!({}))).await;
    let redone = table("Products Never Sold").await;
    assert_eq!(
        column(&redone, "Unit Cost")["sourceColumn"],
        json!("[Unit Cost]")
    );
    r.run("doc.undo", with_doc(json!({}))).await;

    // In a group the expression's columns merge with the table as the
    // earlier edits leave it.
    let out = r
        .run(
            "doc.applyEdits",
            with_doc(json!({"edits": [
                {"type": "updateColumn", "table": "Products Never Sold",
                    "column": "Product", "description": "The product's name"},
                {"type": "updateTable", "tableId": id, "description": "Never ordered",
                    "expression": "SELECTCOLUMNS(FILTER(ALL(Products), ISEMPTY(RELATEDTABLE(Orders))), \"Product ID\", Products[Product ID], \"Product\", Products[Product Name])"}
            ]})),
        )
        .await;
    assert_eq!(out["changed"], json!(true), "{out}");
    let t = table("Products Never Sold").await;
    assert_eq!(names(&t), ["Product ID", "Product"], "{t}");
    assert_eq!(
        (&t["description"], &column(&t, "Product")["description"]),
        (&json!("Never ordered"), &json!("The product's name")),
        "{t}"
    );
    r.run("doc.undo", with_doc(json!({}))).await;
    assert_eq!(table("Products Never Sold").await, before);
}

/// Renaming a column of a calculated table leaves the table's expression
/// alone: its `[Date]` names CALENDAR's column, not the renamed one, so the
/// table still computes (a nightly property test found the rewrite).
#[tokio::test(flavor = "multi_thread")]
async fn renaming_a_calculated_table_column_keeps_its_expression() {
    let (Some(pbip), Some(map)) = (fixture(PBIP), fixture(BLOB_MAP)) else {
        eprintln!("SKIP: {PBIP} missing");
        return;
    };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "source": "query"}))
        .await;
    let expression = || {
        r.ws.get(&doc)
            .unwrap()
            .session()
            .model()
            .table("Date")
            .and_then(|t| t.calculated_expression().map(str::to_owned))
    };
    let original = expression();
    assert!(
        original
            .as_deref()
            .is_some_and(|e| e.contains("YEAR([Date])")),
        "{original:?}"
    );
    let rows = scalar(&r, &doc, "COUNTROWS('Date')").await;
    let ytd = scalar(&r, &doc, "[Sales YTD]").await;
    assert!(ytd.as_f64().is_some(), "{ytd}");

    let out = r
        .run(
            "model.object.rename",
            json!({"docId": doc, "table": "Date", "column": "Date", "newName": "Day"}),
        )
        .await;
    assert_eq!(out["changed"], true, "{out}");
    assert!(out.get("recalculated").is_none(), "{out}");
    assert_eq!(expression(), original);
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    assert_eq!(scalar(&r, &doc, "COUNTROWS('Date')").await, rows);
    assert_eq!(scalar(&r, &doc, "[Sales YTD]").await, ytd);

    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(expression(), original);
    assert_eq!(scalar(&r, &doc, "[Sales YTD]").await, ytd);
}

#[tokio::test(flavor = "multi_thread")]
async fn open_and_detect_name_a_missing_input_once() {
    let runner = Runner::new();
    for id in ["doc.open", "doc.detect"] {
        let e = runner
            .try_run(id, json!({"path": "no/such.pbip"}))
            .await
            .unwrap_err();
        assert_eq!(e.code, OpErrorCode::NotFound, "{id}");
        assert_eq!(
            e.message, "cannot open no/such.pbip: no such file or directory",
            "{id}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn lint_findings_carry_the_object_id() {
    let dir = tmp_dir("lint-object");
    let pbip = common::mini_pbip(dir.path());
    let runner = Runner::new();
    let doc = runner
        .open(json!({"path": pbip, "autoRefresh": false}))
        .await;
    runner
        .run(
            "model.measure.create",
            json!({"docId": doc, "table": "Sales", "name": "Broken", "expression": "SUM(Sales[Nope])"}),
        )
        .await;
    let measures = runner.run("model.measures", json!({"docId": doc})).await;
    let id = &measures["measures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "Broken")
        .unwrap()["id"];
    let lint = runner.run("doc.lint", json!({"docId": doc})).await;
    let finding = lint["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["message"].as_str().unwrap_or_default().contains("Nope"))
        .unwrap_or_else(|| panic!("no finding for Sales[Nope]: {lint}"));
    assert_eq!(&finding["object"], id, "{finding}");
}

/// M10.11: `doc.lint` checks the document as edited, with the rules that
/// need loaded data: a sort-by column that is not one value per value of the
/// column once the data is in (LINT022), a broken reference left by a delete
/// (LINT007) and visible measures of a hidden table (LINT023); undo clears
/// them again.
#[tokio::test(flavor = "multi_thread")]
async fn lint_follows_edits_through_the_registry() {
    let (Some(pbip), Some(map)) = (fixture(PBIP), fixture(BLOB_MAP)) else {
        eprintln!("SKIP: {PBIP} missing");
        return;
    };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "source": "query", "autoRefresh": false}))
        .await;
    let lint = || r.run("doc.lint", json!({"docId": doc}));
    let undo = || r.run("doc.undo", json!({"docId": doc}));
    let of = |report: &Value, rule: &str| -> Vec<Value> {
        report["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["rule"] == rule)
            .cloned()
            .collect()
    };
    let clean = lint().await;
    assert_eq!(clean["findings"], json!([]), "{clean}");

    // Not loaded yet, the sort-by edit is accepted and nothing contradicts it.
    r.run(
        "model.column.update",
        json!({"docId": doc, "table": "Date", "column": "Year", "sortByColumn": "Month Number"}),
    )
    .await;
    assert!(of(&lint().await, "LINT022").is_empty());
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    let report = lint().await;
    let found = of(&report, "LINT022");
    assert_eq!(found.len(), 1, "{report}");
    assert_eq!(found[0]["severity"], "error", "{report}");
    assert!(
        found[0]["message"].as_str().unwrap().starts_with(
            "column `Date[Year]` sorts by `Date[Month Number]`, which has more than one value for `"
        ),
        "{report}"
    );
    undo().await;
    assert_eq!(lint().await["findings"], json!([]));

    // A deleted measure breaks the ones that use it until undo.
    r.run(
        "model.measure.delete",
        json!({"docId": doc, "table": "Orders", "measure": "Total Cost"}),
    )
    .await;
    let report = lint().await;
    let broken = of(&report, "LINT007");
    assert!(
        broken
            .iter()
            .any(|f| f["message"].as_str().unwrap().contains("Gross Margin")),
        "{report}"
    );
    undo().await;
    assert_eq!(lint().await["findings"], json!([]));

    r.run(
        "model.table.update",
        json!({"docId": doc, "table": "Orders", "isHidden": true}),
    )
    .await;
    let report = lint().await;
    let hidden = of(&report, "LINT023");
    assert!(!hidden.is_empty(), "{report}");
    assert!(hidden.iter().all(|f| f["severity"] == "info"), "{report}");
    assert_eq!(report["summary"]["errors"], 0, "{report}");
    undo().await;
    assert_eq!(lint().await["findings"], json!([]));
}

/// Bookmarks on the example's Stores report: `report.bookmarks`, `canvas.applyBookmark` from
/// another page (it navigates and sets the Region slicer) and the bookmark buttons of Store
/// Performance; the KPI cards match each bookmark's expected values.
#[tokio::test(flavor = "multi_thread")]
async fn bookmarks_on_the_example_report() {
    let (Some(pbip), Some(map), Some(exp)) = (fixture(PBIP), fixture(BLOB_MAP), expected()) else {
        return;
    };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "source": "query", "autoRefresh": false}))
        .await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    let report = exp.report_name("Stores");
    let wanted = exp.0["bookmarks"].as_array().unwrap();
    assert_eq!(wanted.len(), 2);
    let perf = wanted[0]["pageId"].as_str().unwrap();
    let kpis = exp.visual_id("Stores", "Store Performance", "kpis");
    let cards =
        |page: &Value| group_texts(page["svg"].as_str().unwrap(), &format!("{kpis}|visual"));
    let check = |page: &Value, bookmark: &Value| {
        let texts = cards(page);
        for card in bookmark["cards"].as_array().unwrap() {
            let value = card["formatted"].as_str().unwrap().to_owned();
            assert!(
                texts.contains(&value),
                "{} / {}: no {value} in {texts:?}",
                bookmark["bookmark"],
                card["measure"]
            );
        }
    };

    let list = r
        .run("report.bookmarks", json!({"docId": doc, "report": report}))
        .await;
    let listed = list["bookmarks"].as_array().unwrap();
    assert_eq!(listed.len(), wanted.len());
    for (got, want) in listed.iter().zip(wanted) {
        assert_eq!(got["name"], want["name"]);
        assert_eq!(got["displayName"], want["bookmark"]);
        assert_eq!(got["page"], want["pageId"]);
        assert_eq!(got["targetVisuals"], json!([want["slicer"]]));
        assert_eq!(
            (&got["data"], &got["display"]),
            (&json!(true), &json!(true))
        );
    }

    // From another page: the bookmark navigates and changes only Store Performance.
    let other = exp.report("Stores")["pages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["pageId"] != perf)
        .unwrap()["pageId"]
        .as_str()
        .unwrap();
    let all = &wanted[1];
    let applied = r
        .run(
            "canvas.applyBookmark",
            json!({"docId": doc, "report": report, "page": other,
                   "bookmark": all["bookmark"].as_str().unwrap().to_uppercase()}),
        )
        .await;
    assert_eq!(applied["bookmark"], all["name"]);
    assert_eq!(applied["navigated"], true);
    assert_eq!(applied["changedPages"], json!([perf]));
    assert_eq!(applied["notApplied"], json!([]));
    assert_eq!(applied["rendered"]["page"], perf);
    assert_eq!(applied["rendered"]["isDefault"], false);
    check(&applied["rendered"], all);
    let again = r
        .run(
            "canvas.render",
            json!({"docId": doc, "report": report, "page": perf}),
        )
        .await;
    check(&again, all);

    // The bookmark buttons on the page apply their bookmark.
    let buttons: Vec<String> = again["visuals"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| v["visualType"] == "actionButton" && v["hasAction"] == true)
        .map(|v| v["name"].as_str().unwrap().to_owned())
        .collect();
    let mut seen = Vec::new();
    for button in &buttons {
        let clicked = r
            .run(
                "canvas.click",
                json!({"docId": doc, "report": report, "page": perf,
                       "hitId": format!("{button}|button")}),
            )
            .await;
        let action = &clicked["action"];
        if action["kind"] != "bookmark" {
            continue;
        }
        let want = wanted
            .iter()
            .find(|b| b["name"] == action["name"])
            .unwrap_or_else(|| panic!("unknown bookmark {action}"));
        assert_eq!(action["displayName"], want["bookmark"]);
        assert_eq!(action["page"], perf);
        assert!(action.get("notApplied").is_none(), "{action}");
        check(&clicked["page"], want);
        seen.push(want["bookmark"].as_str().unwrap().to_owned());
    }
    seen.sort();
    assert_eq!(seen, ["All regions", "West region"], "{buttons:?}");

    let e = r
        .try_run(
            "canvas.applyBookmark",
            json!({"docId": doc, "report": report, "bookmark": "Nope"}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, OpErrorCode::NotFound);
    assert_eq!(e.data.unwrap()["bookmarks"].as_array().unwrap().len(), 2);
}

/// Drillthrough on the example's Stores report: a Store Performance table row lists Store Detail
/// (bound to Region, "Keep all filters") and drilling filters it on the row's region plus the
/// source's slicers; the page's visuals match `expected.json`.
#[tokio::test(flavor = "multi_thread")]
async fn drillthrough_on_the_example_report() {
    let (Some(pbip), Some(map), Some(exp)) = (fixture(PBIP), fixture(BLOB_MAP), expected()) else {
        return;
    };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "source": "query", "autoRefresh": false}))
        .await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    let report = exp.report_name("Stores");
    let wanted = exp.0["drillthrough"].as_array().unwrap();
    assert_eq!(wanted.len(), 1);
    let want = &wanted[0];
    let src = want["sourcePageId"].as_str().unwrap();
    let table = want["sourceVisual"].as_str().unwrap();
    let store = want["point"]["Store Name"].as_str().unwrap();
    let at = |extra: Value| {
        let mut body = json!({"docId": doc, "report": report, "page": src});
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        body
    };

    let page = r.run("canvas.render", at(json!({}))).await;
    let mut cell = None;
    for id in ids(&page, "hitRegions") {
        if !id.starts_with(&format!("{table}|dataPoint|")) {
            continue;
        }
        let tip = r.run("canvas.tooltip", at(json!({"hitId": id}))).await;
        if tip["lines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["value"] == store)
        {
            cell = Some(id);
            break;
        }
    }
    let cell = cell.unwrap_or_else(|| panic!("no {store} row"));
    let targets = r
        .run("canvas.drillthroughTargets", at(json!({"hitId": cell})))
        .await;
    assert_eq!(
        targets["targets"],
        json!([{"page": want["pageId"], "displayName": want["page"],
                "fields": ["Stores.Region"], "keepAllFilters": want["keepAllFilters"]}]),
        "{targets}"
    );

    let drilled = r
        .run(
            "canvas.drillthrough",
            at(json!({"hitId": cell, "target": want["pageId"]})),
        )
        .await;
    assert_eq!(drilled["page"], want["pageId"]);
    assert_eq!(drilled["notApplied"], json!([]), "{drilled}");
    let rendered = &drilled["rendered"];
    assert_eq!(rendered["page"], want["pageId"]);
    let svg = rendered["svg"].as_str().unwrap();
    for visual in want["visuals"].as_array().unwrap() {
        let texts = group_texts(
            svg,
            &format!("{}|visual", visual["visual"].as_str().unwrap()),
        );
        let mut expect: Vec<&str> = Vec::new();
        for row in visual["rows"].as_array().unwrap() {
            for v in row.as_object().unwrap().values() {
                expect.push(v["formatted"].as_str().or(v.as_str()).unwrap());
            }
        }
        for v in visual["total"]
            .as_object()
            .into_iter()
            .flat_map(|t| t.values())
        {
            expect.push(v["formatted"].as_str().unwrap());
        }
        for text in expect {
            assert!(
                texts.iter().any(|t| t == text),
                "{}: no {text} in {texts:?}",
                visual["visualKey"]
            );
        }
    }
    let kinds: Vec<&Value> = rendered["selections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| &s["kind"])
        .collect();
    assert!(kinds.contains(&&json!("drillthrough")), "{kinds:?}");
}

/// Report-page tooltip on the example's Stores report: hovering a segment of Store Performance's
/// stacked chart renders Store Tooltip filtered by the point and the page's slicers; its card
/// shows the values of `expected.json`, and the tooltip page's own canvas state is untouched.
#[tokio::test(flavor = "multi_thread")]
async fn report_page_tooltip_on_the_example_report() {
    let (Some(pbip), Some(map), Some(exp)) = (fixture(PBIP), fixture(BLOB_MAP), expected()) else {
        return;
    };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "source": "query", "autoRefresh": false}))
        .await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    let report = exp.report_name("Stores");
    let wanted = exp.0["tooltipPages"].as_array().unwrap();
    assert_eq!(wanted.len(), 1);
    let want = &wanted[0];
    let src = want["sourcePageId"].as_str().unwrap();
    let chart = want["sourceVisual"].as_str().unwrap();
    let store = want["point"]["Store Name"].as_str().unwrap();
    let category = want["point"]["Category"].as_str().unwrap();
    let at = |page: &str, extra: Value| {
        let mut body = json!({"docId": doc, "report": report, "page": page});
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        body
    };

    let page = r.run("canvas.render", at(src, json!({}))).await;
    let tip_page = want["pageId"].as_str().unwrap();
    let before = r.run("canvas.state", at(tip_page, json!({}))).await;
    let mut segment = None;
    for id in ids(&page, "hitRegions") {
        if !id.starts_with(&format!("{chart}|dataPoint|")) {
            continue;
        }
        let tip = r.run("canvas.tooltip", at(src, json!({"hitId": id}))).await;
        let lines = tip["lines"].as_array().unwrap();
        if lines.iter().any(|l| l["value"] == store) && lines.iter().any(|l| l["value"] == category)
        {
            segment = Some(id);
            break;
        }
    }
    let segment = segment.unwrap_or_else(|| panic!("no {store} / {category} segment"));
    let out = r
        .run("canvas.tooltipPage", at(src, json!({"hitId": segment})))
        .await;
    let tooltip = &out["tooltip"];
    assert_eq!(tooltip["page"], want["pageId"], "{out}");
    assert_eq!(tooltip["displayName"], want["page"]);
    assert_eq!(tooltip["width"], want["width"].as_f64().unwrap());
    assert_eq!(tooltip["height"], want["height"].as_f64().unwrap());
    assert!(tooltip.get("notApplied").is_none(), "{out}");
    assert!(tooltip.get("errors").is_none(), "{out}");
    let svg = tooltip["svg"].as_str().unwrap();
    for card in want["cards"].as_array().unwrap() {
        let texts = group_texts(svg, &format!("{}|visual", card["visual"].as_str().unwrap()));
        let text = card["formatted"].as_str().unwrap();
        assert!(
            texts.iter().any(|t| t == text),
            "{}: no {text} in {texts:?}",
            card["measure"]
        );
    }
    let after = r.run("canvas.state", at(tip_page, json!({}))).await;
    assert_eq!(before, after, "the tooltip page's state is unchanged");

    // A hit that is not a data point, and a visual without a report-page tooltip.
    let none = r
        .run(
            "canvas.tooltipPage",
            at(src, json!({"hitId": format!("{chart}|visual")})),
        )
        .await;
    assert!(none.get("tooltip").is_none(), "{none}");
    let table = exp.0["drillthrough"][0]["sourceVisual"].as_str().unwrap();
    let row = ids(&page, "hitRegions")
        .into_iter()
        .find(|id| id.starts_with(&format!("{table}|dataPoint|")))
        .unwrap();
    let none = r
        .run("canvas.tooltipPage", at(src, json!({"hitId": row})))
        .await;
    assert!(none.get("tooltip").is_none(), "{none}");
}

/// Drill down and up on the example's Online Overview: the "Loyalty mix by quarter" chart's axis
/// is the Calendar hierarchy (Year, Quarter, Month) showing Quarter. Each `canvas.drill` step
/// shows the categories of `expected.json` and, as drilling filters the page, the KPI cards'
/// values; `canvas.reset` restores the saved level.
#[tokio::test(flavor = "multi_thread")]
async fn drill_down_and_up_on_the_example_report() {
    let (Some(pbip), Some(map), Some(exp)) = (fixture(PBIP), fixture(BLOB_MAP), expected()) else {
        return;
    };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "source": "query", "autoRefresh": false}))
        .await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    let report = exp.report_name("Online");
    let wanted = exp.0["drill"].as_array().unwrap();
    assert_eq!(wanted.len(), 1);
    let want = &wanted[0];
    let page_id = want["pageId"].as_str().unwrap();
    let chart = want["visual"].as_str().unwrap().to_owned();
    let at = |extra: Value| {
        let mut body = json!({"docId": doc, "report": report, "page": page_id});
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        body
    };
    let check =
        |page: &Value, first: &Value, last: &Value, path: &Value, cats: &Value, step: &str| {
            let visual = page["visuals"]
                .as_array()
                .unwrap()
                .iter()
                .find(|v| v["name"] == chart.as_str())
                .unwrap();
            let drill = &visual["drill"];
            assert_eq!(drill["levels"], want["levels"], "{step}");
            assert_eq!((&drill["first"], &drill["last"]), (first, last), "{step}");
            assert_eq!(&drill["path"], path, "{step}");
            assert!(
                visual["warnings"].as_array().unwrap().is_empty(),
                "{step}: {visual}"
            );
            let texts = group_texts(page["svg"].as_str().unwrap(), &format!("{chart}|visual"));
            for c in cats.as_array().unwrap() {
                let c = c.as_str().unwrap();
                assert!(texts.iter().any(|t| t == c), "{step}: no {c} in {texts:?}");
            }
        };

    let mut page = r.run("canvas.render", at(json!({}))).await;
    check(
        &page,
        &want["first"],
        &want["last"],
        &json!([]),
        &want["categories"],
        "saved",
    );
    for step in want["steps"].as_array().unwrap() {
        let action = step["action"].as_str().unwrap();
        let mut body = json!({"visual": chart, "action": action});
        if let Some(point) = step.get("point").and_then(Value::as_object) {
            let value = point.values().next().unwrap();
            let text = value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned);
            let mut hit = None;
            for id in ids(&page, "hitRegions") {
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
                    hit = Some(id);
                    break;
                }
            }
            body["hitId"] = json!(hit.unwrap_or_else(|| panic!("no {text} point")));
        }
        page = r.run("canvas.drill", at(body)).await;
        let name = format!("{action} {}", step.get("point").unwrap_or(&Value::Null));
        check(
            &page,
            &step["first"],
            &step["last"],
            &step["path"],
            &step["categories"],
            &name,
        );
        let svg = page["svg"].as_str().unwrap();
        for card in step["cards"].as_array().unwrap() {
            let texts = group_texts(svg, &format!("{}|visual", card["visual"].as_str().unwrap()));
            let text = card["formatted"].as_str().unwrap();
            assert!(
                texts.iter().any(|t| t == text),
                "{name}: {}: no {text} in {texts:?}",
                card["measure"]
            );
        }
        assert!(!page["isDefault"].as_bool().unwrap(), "{name}");
    }

    // Drill down needs a data point.
    let err = r
        .try_run(
            "canvas.drill",
            at(json!({"visual": chart, "action": "down"})),
        )
        .await
        .unwrap_err();
    assert!(err.message.contains("hitId"), "{err:?}");
    page = r.run("canvas.reset", at(json!({}))).await;
    check(
        &page,
        &want["first"],
        &want["last"],
        &json!([]),
        &want["categories"],
        "reset",
    );
    assert!(page["isDefault"].as_bool().unwrap());
}

fn column<'a>(tables: &'a Value, table_name: &str, name: &str) -> &'a Value {
    table(&tables["tables"], table_name)["columns"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap_or_else(|| panic!("no column {table_name}[{name}]"))
}

/// The `.tmdl` file of `table` under a saved project in `dir`.
fn saved_table(dir: &Path, table: &str) -> String {
    let model = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|e| e == "SemanticModel"))
        .unwrap();
    std::fs::read_to_string(model.join(format!("definition/tables/{table}.tmdl"))).unwrap()
}

/// M10.3: sortByColumn, summarizeBy, dataCategory and isKey set and clear
/// through `model.column.update` (and `doc.applyEdits`), each one undo step;
/// Desktop's sort-by rules are enforced with the column named; renames and
/// deletes follow the new reference; the saved TMDL carries the properties
/// and is byte-identical again after undo (issue #115, criteria 1 and 2).
#[tokio::test(flavor = "multi_thread")]
async fn column_properties_through_the_registry() {
    let (Some(pbip), Some(map)) = (fixture(PBIP), fixture(BLOB_MAP)) else {
        eprintln!("SKIP: {PBIP} missing");
        return;
    };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "source": "query"}))
        .await;
    let update = |params: Value| {
        let mut params = params;
        params["docId"] = json!(doc);
        r.try_run("model.column.update", params)
    };
    let undo = || r.run("doc.undo", json!({"docId": doc}));
    let columns = || r.run("model.tables", json!({"docId": doc}));
    let lint = || r.run("doc.lint", json!({"docId": doc}));
    let before = columns().await;

    // Set and clear each property; undo restores it.
    let cases = [
        (
            "Stores",
            "City",
            json!({"dataCategory": "place"}),
            "dataCategory",
            json!("Place"),
        ),
        (
            "Stores",
            "City",
            json!({"dataCategory": null}),
            "dataCategory",
            Value::Null,
        ),
        (
            "Stores",
            "City",
            json!({"summarizeBy": "count"}),
            "summarizeBy",
            json!("count"),
        ),
        (
            "Stores",
            "Store ID",
            json!({"isKey": false}),
            "isKey",
            json!(false),
        ),
    ];
    for (table_name, name, params, field, want) in &cases {
        let mut set = params.clone();
        set["table"] = json!(table_name);
        set["column"] = json!(name);
        let out = update(set).await.unwrap();
        assert_eq!(out["changed"], true, "{out}");
        let after = columns().await;
        assert_eq!(column(&after, table_name, name)[*field], *want, "{field}");
        undo().await;
        assert_eq!(
            column(&columns().await, table_name, name),
            column(&before, table_name, name),
            "{field}"
        );
    }
    let cleared = update(
        json!({"table": "Date", "column": "Month", "sortByColumn": null, "summarizeBy": null}),
    )
    .await
    .unwrap();
    assert_eq!(cleared["changed"], true);
    let after = columns().await;
    let month = column(&after, "Date", "Month");
    assert!(
        month.get("sortByColumn").is_none() && month.get("summarizeBy").is_none(),
        "{month}"
    );
    undo().await;
    assert_eq!(
        column(&columns().await, "Date", "Month"),
        column(&before, "Date", "Month")
    );
    // `""` clears the sort-by column too; a column id sets it.
    update(json!({"table": "Date", "column": "Month", "sortByColumn": ""}))
        .await
        .unwrap();
    assert!(
        column(&columns().await, "Date", "Month")
            .get("sortByColumn")
            .is_none()
    );
    let number_id = r
        .run(
            "model.dependencies",
            json!({"docId": doc, "table": "Date", "column": "Month Number"}),
        )
        .await["objectId"]
        .clone();
    let by_name =
        update(json!({"table": "date", "column": "month", "sortByColumn": "month number"}))
            .await
            .unwrap();
    assert_eq!(by_name["changed"], true);
    assert_eq!(
        column(&columns().await, "Date", "Month")["sortByColumn"],
        "Month Number",
        "stored in the column's own spelling"
    );
    undo().await;
    if let Some(id) = number_id.as_u64() {
        update(json!({"table": "Date", "column": "Month", "sortByColumn": id}))
            .await
            .unwrap();
        assert_eq!(
            column(&columns().await, "Date", "Month")["sortByColumn"],
            "Month Number"
        );
        undo().await;
    }
    undo().await;
    assert_eq!(
        column(&columns().await, "Date", "Month"),
        column(&before, "Date", "Month")
    );

    // Refused, with the column named, nothing committed: a column of another
    // table, one that is not there, itself, two sort values for one value
    // (Desktop's rule), a circular chain, a second key column.
    let history = r.run("doc.history", json!({"docId": doc})).await["revision"].clone();
    for (params, named) in [
        (
            json!({"table": "Date", "column": "Month", "sortByColumn": "Store ID"}),
            "Date[Store ID]",
        ),
        (
            json!({"table": "Date", "column": "Month", "sortByColumn": "Nope"}),
            "Date[Nope]",
        ),
        (
            json!({"table": "Date", "column": "Month", "sortByColumn": "Month"}),
            "Date[Month]",
        ),
        (
            json!({"table": "Date", "column": "Month", "sortByColumn": "Year"}),
            "more than one value in Date[Year] for the same value in Date[Month]",
        ),
        (
            json!({"table": "Date", "column": "Month Number", "sortByColumn": "Month"}),
            "circular",
        ),
        (
            json!({"table": "Date", "column": "Year", "isKey": true}),
            "Date[Date]",
        ),
    ] {
        let err = update(params.clone()).await.unwrap_err();
        assert_eq!(err.code, OpErrorCode::InvalidParams, "{params}");
        assert!(err.message.contains(named), "{params}: {}", err.message);
    }
    let store_id = r
        .run(
            "model.dependencies",
            json!({"docId": doc, "table": "Stores", "column": "Store ID"}),
        )
        .await["objectId"]
        .clone();
    if let Some(id) = store_id.as_u64() {
        let err = update(json!({"table": "Date", "column": "Month", "sortByColumn": id}))
            .await
            .unwrap_err();
        assert!(err.message.contains("Stores[Store ID]"), "{}", err.message);
    }
    assert_eq!(
        r.run("doc.history", json!({"docId": doc})).await["revision"],
        history
    );
    assert_eq!(lint().await["summary"]["byRule"].get("LINT019"), None);

    // One `doc.applyEdits` group sets several columns as one undo step.
    let applied = r
        .run(
            "doc.applyEdits",
            json!({"docId": doc, "label": "Column properties", "edits": [
                {"type": "updateColumn", "table": "Stores", "column": "City", "summarizeBy": "none"},
                {"type": "updateColumn", "table": "Stores", "column": "Store Name", "dataCategory": "place"},
                {"type": "updateColumn", "table": "Stores", "column": "Region", "sortByColumn": "Region Code"}
            ]}),
        )
        .await;
    assert_eq!(applied["changed"], true, "{applied}");
    let after = columns().await;
    assert_eq!(
        (
            &column(&after, "Stores", "City")["summarizeBy"],
            &column(&after, "Stores", "Store Name")["dataCategory"],
            &column(&after, "Stores", "Region")["sortByColumn"]
        ),
        (&json!("none"), &json!("Place"), &json!("Region Code"))
    );
    let dir = tmp_dir("pbi-ops-column-props-");
    let saved = r
        .run(
            "doc.saveAs",
            json!({"docId": doc, "outDir": dir.path().join("set")}),
        )
        .await;
    assert_eq!(saved["warnings"], json!([]), "{saved}");
    let stores = saved_table(&dir.path().join("set"), "Stores");
    assert!(stores.contains("\t\tdataCategory: Place\n"), "{stores}");
    assert!(
        stores.contains("\t\tannotation SummarizationSetBy = User\n"),
        "{stores}"
    );
    assert!(
        stores.contains("\t\tsortByColumn: 'Region Code'\n"),
        "{stores}"
    );
    // The rename follows the sort-by reference; a used sort column is not deleted.
    r.run(
        "model.object.rename",
        json!({"docId": doc, "table": "Stores", "column": "Region Code", "newName": "Region Key"}),
    )
    .await;
    assert_eq!(
        column(&columns().await, "Stores", "Region")["sortByColumn"],
        "Region Key"
    );
    let delete = r
        .try_run(
            "model.column.delete",
            json!({"docId": doc, "table": "Stores", "column": "Region Key"}),
        )
        .await
        .unwrap_err();
    assert!(delete.message.contains("Region"), "{}", delete.message);
    undo().await;
    undo().await;
    r.run(
        "doc.saveAs",
        json!({"docId": doc, "outDir": dir.path().join("undone")}),
    )
    .await;
    let model = reference_root()
        .join(ACME)
        .join("AcmeOutfitters.SemanticModel");
    for name in ["Stores", "Date"] {
        let source =
            std::fs::read_to_string(model.join(format!("definition/tables/{name}.tmdl"))).unwrap();
        assert_eq!(
            saved_table(&dir.path().join("undone"), name),
            source,
            "{name} is byte-identical after undo"
        );
    }
}

/// M10.3: a data column's new data type converts its loaded values, as
/// Power BI Desktop's Table view does: dependants are recomputed, undo and
/// redo restore the exact values and type, the first value that does not
/// convert refuses the change with Desktop's message, and the saved TMDL has
/// the new type (byte-identical again after undo). Without loaded data only
/// the type changes.
#[tokio::test(flavor = "multi_thread")]
async fn data_column_type_changes_convert_the_loaded_values() {
    let (Some(pbip), Some(map)) = (fixture(PBIP), fixture(BLOB_MAP)) else {
        eprintln!("SKIP: {PBIP} missing");
        return;
    };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "source": "query", "autoRefresh": false}))
        .await;
    let update = |table: &str, column: &str, data_type: &str| {
        r.try_run(
            "model.column.update",
            json!({"docId": doc, "table": table, "column": column, "dataType": data_type}),
        )
    };
    let undo = || r.run("doc.undo", json!({"docId": doc}));
    let redo = || r.run("doc.redo", json!({"docId": doc}));
    let (runner, id) = (&r, doc.as_str());
    let revision = move || async move {
        runner.run("doc.history", json!({"docId": id})).await["revision"].clone()
    };
    // The raw values of a column, sorted by `key`.
    let values = move |table: &'static str, key: &'static str, column: &'static str| async move {
        let page = runner
            .run(
                "data.page",
                json!({"docId": id, "table": table, "limit": 5000, "sort": {"column": key}}),
            )
            .await;
        let at = page["columns"]
            .as_array()
            .unwrap()
            .iter()
            .position(|c| c["name"] == column)
            .unwrap();
        page["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row[at].clone())
            .collect::<Vec<_>>()
    };

    // Nothing loaded: the type alone changes.
    let unloaded = update("Orders", "Quantity", "double").await.unwrap();
    assert_eq!(
        (&unloaded["changed"], &unloaded["dataType"]),
        (&json!(true), &json!("double"))
    );
    assert_eq!(recalculated(&unloaded), Vec::<String>::new());
    undo().await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");

    // Whole number to decimal: the values and Line Cost (which uses them)
    // are recomputed; the sums are unchanged. Undo restores the whole
    // numbers.
    let quantities = values("Orders", "Order ID", "Quantity").await;
    assert!(quantities.iter().all(Value::is_i64), "{quantities:?}");
    let units = scalar(&r, &doc, "SUM(Orders[Quantity])").await;
    let cost = scalar(&r, &doc, "[Total Cost]").await;
    let double = update("Orders", "Quantity", "double").await.unwrap();
    assert_eq!(double["dataType"], "double");
    let recalc = recalculated(&double);
    assert_eq!(
        recalc.first().map(String::as_str),
        Some("Orders[Quantity] ok")
    );
    assert!(
        recalc.contains(&"Orders[Line Cost] ok".to_owned()),
        "{recalc:?}"
    );
    let doubles = values("Orders", "Order ID", "Quantity").await;
    assert!(doubles.iter().all(Value::is_f64), "{doubles:?}");
    assert_eq!(
        doubles.iter().map(Value::as_f64).collect::<Vec<_>>(),
        quantities.iter().map(Value::as_f64).collect::<Vec<_>>()
    );
    assert_eq!(
        scalar(&r, &doc, "SUM(Orders[Quantity])").await.as_f64(),
        units.as_f64()
    );
    assert_eq!(scalar(&r, &doc, "[Total Cost]").await, cost);
    let dir = tmp_dir("pbi-ops-column-type-");
    r.run(
        "doc.saveAs",
        json!({"docId": doc, "outDir": dir.path().join("double")}),
    )
    .await;
    let orders = saved_table(&dir.path().join("double"), "Orders");
    assert!(
        orders.contains("\tcolumn Quantity\n\t\tdataType: double\n"),
        "{orders}"
    );
    let undone = undo().await;
    assert_eq!(
        recalculated(&undone).first().map(String::as_str),
        Some("Orders[Quantity] ok")
    );
    assert_eq!(values("Orders", "Order ID", "Quantity").await, quantities);
    r.run(
        "doc.saveAs",
        json!({"docId": doc, "outDir": dir.path().join("undone")}),
    )
    .await;
    let source = reference_root()
        .join(ACME)
        .join("AcmeOutfitters.SemanticModel/definition/tables/Orders.tmdl");
    assert_eq!(
        saved_table(&dir.path().join("undone"), "Orders"),
        std::fs::read_to_string(source).unwrap(),
        "byte-identical after undo"
    );

    // Decimal to whole number rounds half to even, as a refresh does; undo
    // and redo restore the exact values of each side.
    let discounts = values("Orders", "Order ID", "Discount").await;
    update("Orders", "Discount", "int64").await.unwrap();
    let rounded = values("Orders", "Order ID", "Discount").await;
    assert!(rounded.iter().all(Value::is_i64), "{rounded:?}");
    let round = |v: &Value| v.as_f64().map(|n| n.round_ties_even() as i64);
    assert_eq!(
        rounded.iter().map(Value::as_i64).collect::<Vec<_>>(),
        discounts.iter().map(round).collect::<Vec<_>>()
    );
    undo().await;
    assert_eq!(values("Orders", "Order ID", "Discount").await, discounts);
    redo().await;
    assert_eq!(values("Orders", "Order ID", "Discount").await, rounded);
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    assert_eq!(values("Orders", "Order ID", "Discount").await, rounded);
    undo().await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    assert_eq!(values("Orders", "Order ID", "Discount").await, discounts);

    // Decimal to text, as M's Text.From writes it.
    let prices = values("Orders", "Order ID", "Unit Price").await;
    update("Orders", "Unit Price", "string").await.unwrap();
    let texts = values("Orders", "Order ID", "Unit Price").await;
    assert_eq!(
        texts
            .iter()
            .map(|v| v.as_str().and_then(|t| t.parse::<f64>().ok()))
            .collect::<Vec<_>>(),
        prices.iter().map(Value::as_f64).collect::<Vec<_>>()
    );
    undo().await;

    // Whole number to text and back by a new edit: the text parses.
    let managers = values("Customers", "Customer ID", "Account Manager Count").await;
    update("Customers", "Account Manager Count", "string")
        .await
        .unwrap();
    assert!(
        values("Customers", "Customer ID", "Account Manager Count")
            .await
            .iter()
            .all(|v| v.is_string() || v.is_null())
    );
    update("Customers", "Account Manager Count", "int64")
        .await
        .unwrap();
    assert_eq!(
        values("Customers", "Customer ID", "Account Manager Count").await,
        managers
    );
    undo().await;
    undo().await;

    // Date to text and back.
    let joined = values("Customers", "Customer ID", "Join Date").await;
    update("Customers", "Join Date", "string").await.unwrap();
    let joined_text = values("Customers", "Customer ID", "Join Date").await;
    assert_ne!(joined_text, joined);
    assert!(joined_text.iter().all(|v| v.is_string() || v.is_null()));
    update("Customers", "Join Date", "dateTime").await.unwrap();
    assert_eq!(
        values("Customers", "Customer ID", "Join Date").await,
        joined
    );
    undo().await;
    undo().await;

    // Text that is not a number refuses the change with Desktop's message
    // and the value named; nothing is committed.
    let before = revision().await;
    let err = update("Orders", "Status", "int64").await.unwrap_err();
    assert_eq!(err.code, OpErrorCode::InvalidParams);
    let data = err.data.clone().unwrap_or_default();
    assert_eq!(
        err.message,
        format!(
            "Cannot convert value '{}' of type Text to type Number.",
            data["value"].as_str().unwrap_or_default()
        )
    );
    assert_eq!(
        (&data["table"], &data["column"], &data["from"], &data["to"]),
        (
            &json!("Orders"),
            &json!("Status"),
            &json!("Text"),
            &json!("Number")
        )
    );
    assert_eq!(revision().await, before);
    assert_eq!(scalar(&r, &doc, "[Total Cost]").await, cost);
}

/// M10.6: `model.relationship.validate` checks a create, update or delete
/// without applying it, and the edits refuse what it refuses (issue #115,
/// criteria 3 and 5): a second active relationship between two tables names
/// both; a second active filter path names both paths; duplicate one-side
/// keys in the loaded data are refused like Desktop's "The cardinality you
/// selected isn't valid", with the cardinality the data suggests.
#[tokio::test(flavor = "multi_thread")]
async fn relationship_validation_through_the_registry() {
    let (Some(pbip), Some(map)) = (fixture(PBIP), fixture(BLOB_MAP)) else {
        eprintln!("SKIP: {PBIP} missing");
        return;
    };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "source": "query"}))
        .await;
    let validate = |edit: Value| {
        r.run(
            "model.relationship.validate",
            json!({"docId": doc, "edit": edit}),
        )
    };
    let all = r.run("model.relationships", json!({"docId": doc})).await;
    let id = |from: (&str, &str), to: (&str, &str)| {
        relationship(&all, from, to)["relationshipId"]
            .as_u64()
            .unwrap()
    };
    let shipped = id(("Orders", "Ship Date"), ("Date", "Date"));
    let targets = id(("Targets", "Region"), ("Stores", "Region"));
    let revision =
        || async { r.run("doc.history", json!({"docId": doc})).await["revision"].clone() };

    // Ship Date while Order Date is active: refused, both relationships named.
    let ship =
        validate(json!({"type": "update", "relationshipId": shipped, "isActive": true})).await;
    assert_eq!(ship["valid"], false, "{ship}");
    let message = ship["errors"][0]["message"].as_str().unwrap();
    assert_eq!(ship["errors"][0]["code"], "REL001");
    assert!(
        message.contains("Orders[Order Date] → Date[Date]")
            && message.contains("Orders[Ship Date] → Date[Date]"),
        "{message}"
    );
    let err = r
        .try_run(
            "model.relationship.update",
            json!({"docId": doc, "relationshipId": shipped, "isActive": true}),
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, OpErrorCode::InvalidParams);
    assert_eq!(err.message, message);

    // Filtering Stores from Targets too would give Date two active paths to
    // Orders: refused by validate, update and doc.applyEdits, paths named.
    let both = json!({"type": "update", "relationshipId": targets, "crossFilteringBehavior": "bothDirections"});
    let ambiguous = validate(both).await;
    assert_eq!(
        (&ambiguous["valid"], &ambiguous["errors"][0]["code"]),
        (&json!(false), &json!("REL002")),
        "{ambiguous}"
    );
    assert_eq!(ambiguous["errors"][0]["relationshipId"], targets);
    let message = ambiguous["errors"][0]["message"].as_str().unwrap();
    assert!(
        message.contains("'Date' would filter 'Orders' along two active paths")
            && message.contains("Targets[Month] → Date[Date]")
            && message.contains("Targets[Region] → Stores[Region]")
            && message.contains("Orders[Store ID] → Stores[Store ID]")
            && message.contains("Orders[Order Date] → Date[Date]"),
        "{message}"
    );
    let err = r
        .try_run(
            "model.relationship.update",
            json!({"docId": doc, "relationshipId": targets, "crossFilteringBehavior": "bothDirections"}),
        )
        .await
        .unwrap_err();
    assert_eq!(
        (err.code, err.message.as_str()),
        (OpErrorCode::InvalidParams, message)
    );
    let err = r
        .try_run(
            "doc.applyEdits",
            json!({"docId": doc, "edits": [{"type": "updateRelationship", "relationshipId": targets, "crossFilteringBehavior": "bothDirections"}]}),
        )
        .await
        .unwrap_err();
    assert_eq!(err.message, message);
    // In one group with deactivating Order Date it is fine: one undo step.
    let order_date = id(("Orders", "Order Date"), ("Date", "Date"));
    let group = r
        .run(
            "doc.applyEdits",
            json!({"docId": doc, "edits": [
                {"type": "updateRelationship", "relationshipId": order_date, "isActive": false},
                {"type": "updateRelationship", "relationshipId": targets, "crossFilteringBehavior": "bothDirections"}
            ]}),
        )
        .await;
    assert_eq!(group["changed"], true, "{group}");
    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(
        r.run("model.relationships", json!({"docId": doc})).await,
        all
    );

    // Within one table, the same columns twice, a missing column: refused.
    for edit in [
        json!({"type": "create", "from": {"table": "Orders", "column": "Store ID"}, "to": {"table": "Orders", "column": "Order ID"}}),
        json!({"type": "create", "from": {"table": "Orders", "column": "Store ID"}, "to": {"table": "Stores", "column": "Store ID"}, "isActive": false}),
        json!({"type": "create", "from": {"table": "Orders", "column": "Nope"}, "to": {"table": "Stores", "column": "Store ID"}}),
    ] {
        let out = validate(edit.clone()).await;
        assert_eq!(
            (&out["valid"], &out["errors"][0]["code"]),
            (&json!(false), &json!("REL001")),
            "{edit}: {out}"
        );
        assert!(out["errors"][0].get("relationshipId").is_none());
    }

    // Many-to-one on Stores[Region], which repeats (four stores in the
    // West, ...): Desktop's "The cardinality you selected isn't valid";
    // validate, update and doc.applyEdits refuse it, the value named, and
    // suggest many-to-many from the data.
    let before = revision().await;
    let one = json!({"type": "update", "relationshipId": targets, "toCardinality": "one"});
    let refused = validate(one).await;
    assert_eq!(
        (
            &refused["valid"],
            &refused["errors"][0]["code"],
            &refused["warnings"]
        ),
        (&json!(false), &json!("REL003"), &json!([])),
        "{refused}"
    );
    assert_eq!(refused["errors"][0]["relationshipId"], targets);
    let error = refused["errors"][0]["message"].as_str().unwrap();
    assert!(
        error.starts_with("The cardinality you selected isn't valid for this relationship: Stores[Region] has 10 duplicate value(s) (for example 'West'), and the one side of Targets[Region] → Stores[Region] needs unique values"),
        "{error}"
    );
    assert_eq!(
        refused["suggested"],
        json!({"fromCardinality": "many", "toCardinality": "many", "crossFilteringBehavior": "oneDirection"})
    );
    assert_eq!(revision().await, before, "validate changes nothing");
    let err = r
        .try_run(
            "model.relationship.update",
            json!({"docId": doc, "relationshipId": targets, "toCardinality": "one"}),
        )
        .await
        .unwrap_err();
    assert_eq!(
        (err.code, err.message.as_str()),
        (OpErrorCode::InvalidParams, error)
    );
    let err = r
        .try_run(
            "doc.applyEdits",
            json!({"docId": doc, "edits": [{"type": "updateRelationship", "relationshipId": targets, "toCardinality": "one"}]}),
        )
        .await
        .unwrap_err();
    assert_eq!(err.message, error);
    assert_eq!(revision().await, before);
    // One-to-one needs unique, non-blank values on both sides: Customers[City]
    // repeats and Stores[City] has blanks, both named, and the data suggests
    // many-to-many. Returns[Order ID] and Orders[Order ID] are unique: the
    // data suggests one-to-one, both ways, as the example has it.
    let cities = validate(json!({"type": "create", "from": {"table": "Customers", "column": "City"}, "to": {"table": "Stores", "column": "City"}, "fromCardinality": "one", "isActive": false})).await;
    let errors = cities["errors"].as_array().unwrap();
    assert_eq!(
        (
            &cities["valid"],
            errors.len(),
            &errors[0]["code"],
            &errors[1]["code"]
        ),
        (&json!(false), 2, &json!("REL003"), &json!("REL004")),
        "{cities}"
    );
    assert!(
        errors[0]["message"]
            .as_str()
            .unwrap()
            .contains("Customers[City] has 380 duplicate value(s)")
    );
    assert!(
        errors[1]["message"]
            .as_str()
            .unwrap()
            .contains("Stores[City] has 2 blank value(s)")
    );
    assert_eq!(cities["suggested"]["toCardinality"], "many");
    let returns = id(("Returns", "Order ID"), ("Orders", "Order ID"));
    let one_to_one =
        validate(json!({"type": "update", "relationshipId": returns, "isActive": true})).await;
    assert_eq!(
        (&one_to_one["valid"], &one_to_one["suggested"]),
        (
            &json!(true),
            &json!({"fromCardinality": "one", "toCardinality": "one", "crossFilteringBehavior": "bothDirections"})
        ),
        "{one_to_one}"
    );
    // Deleting is valid; an unknown relationship is not found.
    let delete = validate(json!({"type": "delete", "relationshipId": targets})).await;
    assert_eq!(
        (&delete["valid"], &delete["errors"], &delete["warnings"]),
        (&json!(true), &json!([]), &json!([]))
    );
    let missing = r
        .try_run(
            "model.relationship.validate",
            json!({"docId": doc, "edit": {"type": "delete", "name": "nope"}}),
        )
        .await
        .unwrap_err();
    assert_eq!(missing.code, OpErrorCode::NotFound);
    assert_eq!(
        r.run("model.relationships", json!({"docId": doc})).await,
        all
    );
}

/// M10.2: `model.table.markAsDate` validates the date column over the
/// loaded data as Desktop does (dry run, typed refusals naming the problem),
/// unmarks and marks again as one undo step each.
#[tokio::test(flavor = "multi_thread")]
async fn mark_as_date_table_through_the_registry() {
    let (Some(pbip), Some(map)) = (fixture(PBIP), fixture(BLOB_MAP)) else {
        eprintln!("SKIP: {PBIP} missing");
        return;
    };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "source": "query"}))
        .await;
    let mark = |params: Value| {
        let mut params = params;
        params["docId"] = json!(doc);
        r.try_run("model.table.markAsDate", params)
    };
    let revision =
        || async { r.run("doc.history", json!({"docId": doc})).await["revision"].clone() };
    let state = || async {
        let tables = r.run("model.tables", json!({"docId": doc})).await;
        let date = table(&tables["tables"], "Date").clone();
        let keys: Vec<Value> = date["columns"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["isKey"] == true)
            .map(|c| c["name"].clone())
            .collect();
        (date["dataCategory"].clone(), keys)
    };
    let marked = (json!("Time"), vec![json!("Date")]);
    assert_eq!(state().await, marked);
    let start = revision().await;

    // A dry run validates and changes nothing.
    let ok = mark(json!({"table": "date", "dateColumn": "date", "dryRun": true}))
        .await
        .unwrap();
    let days = expected().map_or(731, |e| e.rows("Date"));
    assert_eq!(
        (
            &ok["validation"]["valid"],
            &ok["validation"]["message"],
            &ok["validation"]["rows"],
            &ok["validation"]["first"],
            &ok["validation"]["last"],
        ),
        (
            &json!(true),
            &json!("Validated successfully"),
            &json!(days),
            &json!("2024-01-01"),
            &json!("2025-12-31"),
        ),
        "{ok}"
    );
    assert_eq!(
        (
            &ok["table"],
            &ok["dateColumn"],
            &ok["wasMarked"],
            &ok["previousDateColumn"],
            &ok["changed"],
        ),
        (
            &json!("Date"),
            &json!("Date"),
            &json!(true),
            &json!("Date"),
            &json!(false),
        )
    );
    let checks = [
        ("Date", "Month Start", "duplicates", "2024-01-01"),
        ("Date", "Year", "notDate", "int64"),
        ("Orders", "Ship Date", "blanks", "blank"),
        (
            "Time Calc",
            "Time Calculation",
            "calculationGroup",
            "calculation group",
        ),
    ];
    for (table, column, issue, text) in checks {
        let dry = mark(json!({"table": table, "dateColumn": column, "dryRun": true}))
            .await
            .unwrap();
        let validation = &dry["validation"];
        assert_eq!(validation["valid"], false, "{dry}");
        assert_eq!(validation["issue"], issue, "{dry}");
        let message = validation["message"].as_str().unwrap();
        assert!(message.contains(text), "{message}");
        let err = mark(json!({"table": table, "dateColumn": column}))
            .await
            .unwrap_err();
        assert_eq!(err.code, OpErrorCode::InvalidParams, "{err:?}");
        assert_eq!(err.message, message);
        assert_eq!(err.data.as_ref().unwrap()["issue"], issue, "{err:?}");
    }
    let missing = mark(json!({"table": "Date", "dateColumn": "Nope"}))
        .await
        .unwrap_err();
    assert_eq!(missing.code, OpErrorCode::NotFound);
    assert_eq!(revision().await, start, "validation changes nothing");
    assert_eq!(state().await, marked);

    // Marking with the same column again changes nothing.
    let same = mark(json!({"table": "Date", "dateColumn": "Date"}))
        .await
        .unwrap();
    assert_eq!(same["changed"], false, "{same}");

    // Unmark, undo, redo: one step each.
    let unmarked = mark(json!({"table": "Date", "dateColumn": null}))
        .await
        .unwrap();
    assert_eq!(
        (
            &unmarked["changed"],
            &unmarked["marked"],
            &unmarked["wasMarked"],
            &unmarked["previousDateColumn"],
        ),
        (&json!(true), &json!(false), &json!(true), &json!("Date")),
        "{unmarked}"
    );
    assert!(unmarked.get("dateColumn").is_none() && unmarked.get("validation").is_none());
    assert_eq!(state().await, (Value::Null, vec![]));
    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(state().await, marked);
    r.run("doc.redo", json!({"docId": doc})).await;
    assert_eq!(state().await, (Value::Null, vec![]));
    let again = mark(json!({"table": "Date"})).await.unwrap();
    assert_eq!(
        again["changed"], false,
        "unmarking an unmarked table: {again}"
    );

    // Mark again.
    let remarked = mark(json!({"table": "Date", "dateColumn": "Date"}))
        .await
        .unwrap();
    assert_eq!(
        (
            &remarked["changed"],
            &remarked["marked"],
            &remarked["dateColumn"],
            &remarked["wasMarked"],
            &remarked["validation"]["valid"],
        ),
        (
            &json!(true),
            &json!(true),
            &json!("Date"),
            &json!(false),
            &json!(true)
        ),
        "{remarked}"
    );
    assert_eq!(state().await, marked);
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert!(
        history.to_string().contains("Mark as date table"),
        "{history}"
    );
}

/// Marking a table as a date table changes what a filter on its date column
/// removes (the whole table's filters), so mark, unmark, undo and redo
/// recompute the calculated columns that use the table (here a calendar
/// joined on an integer key, so its date column is not a relationship key).
#[tokio::test(flavor = "multi_thread")]
async fn marking_a_date_table_recalculates_its_users() {
    let days = r#"#table({"Date", "DateKey"}, {{#date(2024, 1, 1), 20240101}, {#date(2024, 1, 2), 20240102}, {#date(2024, 1, 3), 20240103}, {#date(2024, 1, 4), 20240104}})"#;
    let sales = r#"#table({"DateKey", "Amount"}, {{20240101, 1}, {20240103, 2}})"#;
    let partition = |name: &str, m: &str| json!([{"name": name, "mode": "import", "source": {"type": "m", "expression": m}}]);
    let bim = json!({
        "compatibilityLevel": 1567,
        "model": {
            "culture": "en-US",
            "tables": [
                {
                    "name": "Date",
                    "columns": [
                        {"name": "Date", "dataType": "dateTime", "sourceColumn": "Date"},
                        {"name": "DateKey", "dataType": "int64", "sourceColumn": "DateKey"},
                        {"type": "calculated", "name": "N", "dataType": "int64",
                         "expression": "CALCULATE(COUNTROWS('Date'), 'Date'[Date] <= DATE(2024, 1, 2))"}
                    ],
                    "partitions": partition("Date", days)
                },
                {
                    "name": "Sales",
                    "columns": [
                        {"name": "DateKey", "dataType": "int64", "sourceColumn": "DateKey"},
                        {"name": "Amount", "dataType": "int64", "sourceColumn": "Amount"}
                    ],
                    "partitions": partition("Sales", sales)
                }
            ],
            "relationships": [{"name": "Sales-Date", "fromTable": "Sales", "fromColumn": "DateKey",
                               "toTable": "Date", "toColumn": "DateKey"}]
        }
    });
    let dir = tmp_dir("pbi-ops-date-table-");
    let path = dir.path().join("calendar.bim");
    std::fs::write(&path, bim.to_string()).unwrap();
    let r = Runner::new();
    let doc = r.open(json!({"path": path, "autoRefresh": false})).await;
    let report = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(report["ok"], true, "{report}");
    let total = || scalar(&r, &doc, "SUM('Date'[N])");
    let mark = |column: Value| {
        r.run(
            "model.table.markAsDate",
            json!({"docId": doc, "table": "Date", "dateColumn": column}),
        )
    };
    // Unmarked, the filter replaces only the context's Date[Date] filter:
    // the row's DateKey filter stays, so N is 1 on the first two days.
    assert_eq!(total().await, json!(2));

    // Marked, it removes every filter on Date: N counts both days on every row.
    let marked = mark(json!("Date")).await;
    assert_eq!(recalculated(&marked), ["Date[N] ok"], "{marked}");
    assert_eq!(total().await, json!(8));

    let unmarked = mark(Value::Null).await;
    assert_eq!(recalculated(&unmarked), ["Date[N] ok"], "{unmarked}");
    assert_eq!(total().await, json!(2));

    let undone = r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(recalculated(&undone), ["Date[N] ok"], "{undone}");
    assert_eq!(total().await, json!(8));
    let undone = r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(recalculated(&undone), ["Date[N] ok"], "{undone}");
    assert_eq!(total().await, json!(2));
    let redone = r.run("doc.redo", json!({"docId": doc})).await;
    assert_eq!(recalculated(&redone), ["Date[N] ok"], "{redone}");
    assert_eq!(total().await, json!(8));

    // The values match a refresh under the marking.
    let report = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(report["ok"], true, "{report}");
    assert_eq!(total().await, json!(8));
}

/// M10.6: `model.relationship.detect` finds the example's key relationships
/// again after they are deleted, as Desktop's Autodetect does: listed, then
/// created as one undo step and saved as TMDL. "Apply security filter in
/// both directions" needs filters both ways.
#[tokio::test(flavor = "multi_thread")]
async fn relationship_autodetect_through_the_registry() {
    let (Some(pbip), Some(map)) = (fixture(PBIP), fixture(BLOB_MAP)) else {
        eprintln!("SKIP: {PBIP} missing");
        return;
    };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "source": "query"}))
        .await;
    let detect = |apply: bool| {
        r.run(
            "model.relationship.detect",
            json!({"docId": doc, "apply": apply}),
        )
    };
    let all = r.run("model.relationships", json!({"docId": doc})).await;
    let count = |v: &Value| v["relationships"].as_array().unwrap().len();
    let none = detect(true).await;
    assert_eq!(
        (
            &none["relationships"],
            &none["applied"],
            &none["unloaded"],
            none.get("edit")
        ),
        (&json!([]), &json!(false), &json!([]), None),
        "nothing new in the example as committed: {none}"
    );
    let skipped = none["skipped"].as_array().unwrap();
    assert!(
        skipped.iter().any(|s| s["from"]["column"] == "City"
            && s["reason"].as_str().unwrap().contains("many-to-many")),
        "{none}"
    );

    // Delete the key relationships (one undo step), then find them again.
    let keys = [
        (("Orders", "Customer ID"), ("Customers", "Customer ID")),
        (("Orders", "Product ID"), ("Products", "Product ID")),
        (("Orders", "Store ID"), ("Stores", "Store ID")),
        (("Returns", "Order ID"), ("Orders", "Order ID")),
    ];
    let deletes: Vec<Value> = keys
        .iter()
        .map(|(from, to)| {
            json!({"type": "deleteRelationship", "relationshipId": relationship(&all, *from, *to)["relationshipId"]})
        })
        .collect();
    r.run("doc.applyEdits", json!({"docId": doc, "edits": deletes}))
        .await;
    let before = r.run("doc.history", json!({"docId": doc})).await["revision"].clone();
    let found = detect(false).await;
    let describe = |d: &Value| {
        format!(
            "{}[{}] {}:{} {}[{}] {}",
            d["from"]["table"].as_str().unwrap(),
            d["from"]["column"].as_str().unwrap(),
            d["fromCardinality"].as_str().unwrap(),
            d["toCardinality"].as_str().unwrap(),
            d["to"]["table"].as_str().unwrap(),
            d["to"]["column"].as_str().unwrap(),
            d["crossFilteringBehavior"].as_str().unwrap()
        )
    };
    let mut proposed: Vec<String> = found["relationships"]
        .as_array()
        .unwrap()
        .iter()
        .map(describe)
        .collect();
    proposed.sort();
    assert_eq!(
        proposed,
        [
            "Orders[Customer ID] many:one Customers[Customer ID] oneDirection",
            "Orders[Product ID] many:one Products[Product ID] oneDirection",
            "Orders[Store ID] many:one Stores[Store ID] oneDirection",
            "Returns[Order ID] one:one Orders[Order ID] bothDirections",
        ],
        "{found}"
    );
    assert_eq!(found["applied"], false);
    assert_eq!(
        r.run("doc.history", json!({"docId": doc})).await["revision"],
        before,
        "listing changes nothing"
    );

    // Applied: one undo step, the ids and names returned.
    let applied = detect(true).await;
    assert_eq!(
        (&applied["applied"], &applied["edit"]["changed"]),
        (&json!(true), &json!(true)),
        "{applied}"
    );
    let listed = r.run("model.relationships", json!({"docId": doc})).await;
    assert_eq!(count(&listed), count(&all));
    for d in applied["relationships"].as_array().unwrap() {
        let from = (
            d["from"]["table"].as_str().unwrap(),
            d["from"]["column"].as_str().unwrap(),
        );
        let to = (
            d["to"]["table"].as_str().unwrap(),
            d["to"]["column"].as_str().unwrap(),
        );
        let created = relationship(&listed, from, to);
        assert_eq!(
            (&created["relationshipId"], &created["name"]),
            (&d["relationshipId"], &d["name"])
        );
    }
    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(
        count(&r.run("model.relationships", json!({"docId": doc})).await),
        count(&all) - keys.len()
    );
    r.run("doc.redo", json!({"docId": doc})).await;
    assert_eq!(
        r.run("model.relationships", json!({"docId": doc})).await,
        listed
    );

    // Saved: the detected relationships are in relationships.tmdl, the
    // one-to-one with filters both ways.
    let dir = tmp_dir("pbi-ops-autodetect-");
    let saved = r
        .run(
            "doc.saveAs",
            json!({"docId": doc, "outDir": dir.path().join("detected")}),
        )
        .await;
    assert_eq!(saved["warnings"], json!([]), "{saved}");
    let tmdl = saved_relationships(&dir.path().join("detected"));
    for ((from_table, from), (to_table, to)) in keys {
        let quote = |c: &str| {
            if c.contains(' ') {
                format!("'{c}'")
            } else {
                c.to_owned()
            }
        };
        let columns = format!(
            "\tfromColumn: {from_table}.{}\n\ttoColumn: {to_table}.{}\n",
            quote(from),
            quote(to)
        );
        assert!(tmdl.contains(&columns), "{columns} in {tmdl}");
    }
    assert!(
        tmdl.contains("\tcrossFilteringBehavior: bothDirections\n\tfromCardinality: one\n\tfromColumn: Returns.'Order ID'\n"),
        "{tmdl}"
    );

    // The security filter goes both ways only when filters do.
    r.run("doc.undo", json!({"docId": doc})).await;
    let returns = |cross: &str| json!({"docId": doc, "from": {"table": "Returns", "column": "Order ID"}, "to": {"table": "Orders", "column": "Order ID"}, "fromCardinality": "one", "crossFilteringBehavior": cross, "securityFilteringBehavior": "bothDirections"});
    let err = r
        .try_run("model.relationship.create", returns("oneDirection"))
        .await
        .unwrap_err();
    assert_eq!(err.code, OpErrorCode::InvalidParams, "{}", err.message);
    assert!(err.message.contains("security"), "{}", err.message);
    let secure = r
        .run("model.relationship.create", returns("bothDirections"))
        .await;
    assert_eq!(
        (
            &secure["crossFilteringBehavior"],
            &secure["securityFilteringBehavior"]
        ),
        (&json!("bothDirections"), &json!("bothDirections"))
    );
}

/// The `relationships.tmdl` of the project saved in `dir`.
fn saved_relationships(dir: &Path) -> String {
    let model = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|e| e == "SemanticModel"))
        .unwrap();
    std::fs::read_to_string(model.join("definition/relationships.tmdl")).unwrap()
}
