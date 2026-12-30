//! `doc.save` through `Registry::execute` on a temporary PBIP project:
//! only changed files are written, renames follow into the report files
//! and back byte for byte, a reopen shows the saved document, and files
//! changed on disk are a conflict until `overwrite`, reported by `doc.status`
//! and `doc.externalChanges` and reread by `doc.reload`. `doc.saveAs` writes
//! a new project from any source and moves the document there.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use common::{
    ACME, BLOB_MAP, MINI_TOTAL, MS_PBIX, PBIP, Runner, copy_dir, expected, fixture, mini_pbip,
    ms_expected, tmp_dir, values,
};
use pbi_ops::{CallerKind, Ctx, DocChangedEvent, OpErrorCode};
use pbi_session::{SequentialIdentifiers, SessionOptions};
use serde_json::{Value, json};

const SALES_TMDL: &str = "Mini.SemanticModel/definition/tables/Sales.tmdl";
const SALES_DATA_TMDL: &str = "Mini.SemanticModel/definition/tables/Sales Data.tmdl";
const MODEL_TMDL: &str = "Mini.SemanticModel/definition/model.tmdl";
const TOTAL_CARD: &str = "Mini.Report/definition/pages/overview/visuals/total/visual.json";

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

fn strings(v: &Value) -> Vec<&str> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap())
        .collect()
}

async fn total_expression(r: &Runner, doc: &str) -> String {
    let measures = r.run("model.measures", json!({"docId": doc})).await;
    measures["measures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "Total")
        .unwrap()["expression"]
        .as_str()
        .unwrap()
        .to_owned()
}

async fn scalar(r: &Runner, doc: &str, dax: &str) -> Value {
    let out = r
        .run(
            "dax.query",
            json!({"docId": doc, "query": format!("EVALUATE ROW(\"n\", {dax})")}),
        )
        .await;
    out["tables"][0]["rows"][0][0].clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn save_writes_the_edits_and_a_reopen_shows_them() {
    let dir = tmp_dir("save-");
    let pbip = mini_pbip(dir.path());
    let original = files(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let save = json!({"docId": doc});

    // Nothing to save.
    let out = r.run("doc.save", save.clone()).await;
    assert_eq!(
        (&out["written"], &out["deleted"], &out["dirty"]),
        (&json!([]), &json!([]), &json!(false)),
        "{out}"
    );
    let project_dir = out["projectDir"].as_str().unwrap();
    assert!(
        Path::new(project_dir).is_absolute() && !project_dir.starts_with(r"\\?\"),
        "{project_dir}"
    );
    assert_eq!(files(dir.path()), original);

    // A measure edit and a move write only their files.
    let measures = r.run("model.measures", json!({"docId": doc})).await;
    let total = measures["measures"][0]["id"].as_u64().unwrap();
    r.run(
        "model.setMeasureExpression",
        json!({"docId": doc, "measureId": total, "expression": "SUM(Sales[Amount]) * 2"}),
    )
    .await;
    r.run(
        "report.visual.move",
        json!({"docId": doc, "page": "Overview", "visual": "total", "x": 20}),
    )
    .await;
    let out = r.run("doc.save", save.clone()).await;
    assert_eq!(strings(&out["written"]), [SALES_TMDL, TOTAL_CARD], "{out}");
    assert_eq!(
        (&out["deleted"], &out["revision"], &out["dirty"]),
        (&json!([]), &json!(2), &json!(false))
    );
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(
        (&history["dirty"], &history["canUndo"]),
        (&json!(false), &json!(true)),
        "the history survives the save"
    );
    let saved = files(dir.path());
    let changed: Vec<&String> = saved
        .iter()
        .filter(|(path, bytes)| original.get(*path) != Some(*bytes))
        .map(|(path, _)| path)
        .collect();
    assert_eq!(changed, [TOTAL_CARD, SALES_TMDL]);
    let sales = String::from_utf8(saved[SALES_TMDL].clone()).unwrap();
    assert!(
        sales.contains("\tmeasure Total = SUM(Sales[Amount]) * 2\n"),
        "{sales}"
    );
    let card: Value = serde_json::from_slice(&saved[TOTAL_CARD]).unwrap();
    assert_eq!(card["position"]["x"], json!(20));
    assert_eq!(
        card["position"]["y"],
        json!(60.0),
        "untouched numbers keep their text"
    );

    // Renaming the table and a column moves the table file and rewrites the
    // model and every visual that uses them.
    r.run(
        "model.object.rename",
        json!({"docId": doc, "table": "Sales", "newName": "Sales Data"}),
    )
    .await;
    r.run(
        "model.object.rename",
        json!({"docId": doc, "table": "Sales Data", "column": "Amount", "newName": "Revenue"}),
    )
    .await;
    let out = r.run("doc.save", save.clone()).await;
    assert_eq!(strings(&out["deleted"]), [SALES_TMDL], "{out}");
    let written = strings(&out["written"]);
    for path in [SALES_DATA_TMDL, MODEL_TMDL, TOTAL_CARD] {
        assert!(written.contains(&path), "{path} not in {written:?}");
    }
    assert_eq!(
        written
            .iter()
            .filter(|p| p.ends_with("/visual.json"))
            .count(),
        4,
        "every visual uses Sales: {written:?}"
    );

    // A fresh workspace opens what was saved.
    let fresh = Runner::new();
    let reopened = fresh.open(json!({"path": pbip})).await;
    assert_eq!(
        total_expression(&fresh, &reopened).await,
        "SUM('Sales Data'[Revenue]) * 2"
    );
    assert_eq!(
        scalar(&fresh, &reopened, "[Total]").await,
        json!(2 * MINI_TOTAL)
    );
    let details = fresh
        .run(
            "report.visuals",
            json!({"docId": reopened, "page": "Details"}),
        )
        .await
        .to_string();
    assert!(
        details.contains("\"ref\":\"Sum('Sales Data'[Revenue])\"")
            && details.contains("\"nativeQueryRef\":\"Sum of Revenue\"")
            && !details.contains("\"table\":\"Sales\""),
        "{details}"
    );
    let lint = fresh.run("doc.lint", json!({"docId": reopened})).await;
    assert!(lint["summary"]["byRule"].get("LINT003").is_none(), "{lint}");
    let page = fresh
        .run(
            "render.page",
            json!({"docId": reopened, "page": "Overview"}),
        )
        .await;
    assert_eq!(page["ok"], true, "{}", page["visuals"]);

    // Undoing the renames and saving restores the files byte for byte.
    r.run("doc.undo", json!({"docId": doc})).await;
    r.run("doc.undo", json!({"docId": doc})).await;
    let out = r.run("doc.save", save).await;
    assert_eq!(strings(&out["deleted"]), [SALES_DATA_TMDL], "{out}");
    assert_eq!(files(dir.path()), saved);
}

#[tokio::test(flavor = "multi_thread")]
async fn files_changed_on_disk_are_a_conflict_until_overwrite() {
    let dir = tmp_dir("save-conflict-");
    let pbip = mini_pbip(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let measures = r.run("model.measures", json!({"docId": doc})).await;
    let total = measures["measures"][0]["id"].as_u64().unwrap();
    r.run(
        "model.object.setDescription",
        json!({"docId": doc, "objectId": total, "text": "Sum of all amounts"}),
    )
    .await;

    // Another program edits a file and adds one.
    let sales = dir.path().join(SALES_TMDL);
    let external = fs::read_to_string(&sales)
        .unwrap()
        .replace("formatString: 0\n", "formatString: #,0\n");
    fs::write(&sales, &external).unwrap();
    fs::write(dir.path().join("Mini.Report/notes.txt"), "kept").unwrap();

    let err = r
        .try_run("doc.save", json!({"docId": doc}))
        .await
        .unwrap_err();
    assert_eq!(err.code, OpErrorCode::Conflict, "{err:?}");
    assert_eq!(
        err.data.unwrap()["conflicts"],
        json!([
            {"path": "Mini.Report/notes.txt", "change": "added"},
            {"path": SALES_TMDL, "change": "modified"}
        ])
    );
    assert_eq!(
        fs::read_to_string(&sales).unwrap(),
        external,
        "nothing written"
    );
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(history["dirty"], true);

    let out = r
        .run("doc.save", json!({"docId": doc, "overwrite": true}))
        .await;
    assert_eq!(strings(&out["written"]), [SALES_TMDL], "{out}");
    assert_eq!(out["overwritten"].as_array().unwrap().len(), 2, "{out}");
    assert_eq!(out["dirty"], false);
    let saved = fs::read_to_string(&sales).unwrap();
    assert!(saved.contains("Sum of all amounts"), "{saved}");
    assert!(!saved.contains("#,0"), "the document's version wins");
    assert_eq!(
        fs::read_to_string(dir.path().join("Mini.Report/notes.txt")).unwrap(),
        "kept"
    );

    // The overwrite is the new baseline.
    let again = r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(
        (&again["written"], &again["overwritten"]),
        (&json!([]), &json!([]))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn external_changes_are_reported_and_reload_rereads_them() {
    let dir = tmp_dir("reload-");
    let pbip = mini_pbip(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip})).await;
    let id = json!({"docId": doc});
    let status = r.run("doc.status", id.clone()).await;
    assert_eq!(
        (
            &status["canSave"],
            &status["tracksExternalChanges"],
            &status["externalChanges"],
            &status["dirty"]
        ),
        (&json!(true), &json!(true), &json!([]), &json!(false)),
        "{status}"
    );
    assert_eq!(scalar(&r, &doc, "[Total]").await, json!(MINI_TOTAL));
    let measures = r.run("model.measures", id.clone()).await;
    let total = measures["measures"][0]["id"].as_u64().unwrap();
    r.run(
        "model.object.setDescription",
        json!({"docId": doc, "objectId": total, "text": "Unsaved"}),
    )
    .await;

    // Another program (a pull) changes the measure.
    let sales = dir.path().join(SALES_TMDL);
    let external = fs::read_to_string(&sales).unwrap().replace(
        "measure Total = SUM(Sales[Amount])",
        "measure Total = SUM(Sales[Amount]) * 3",
    );
    fs::write(&sales, &external).unwrap();
    let changed = json!([{"path": SALES_TMDL, "change": "modified"}]);
    let out = r.run("doc.externalChanges", id.clone()).await;
    assert_eq!(
        (&out["tracked"], &out["changes"], &out["conflict"]),
        (&json!(true), &changed, &json!(true)),
        "{out}"
    );
    let status = r.run("doc.status", id.clone()).await;
    assert_eq!(
        (&status["externalChanges"], &status["dirty"]),
        (&changed, &json!(true)),
        "{status}"
    );
    let err = r.try_run("doc.save", id.clone()).await.unwrap_err();
    assert_eq!(err.code, OpErrorCode::Conflict, "{err:?}");

    // Reload never discards edits implicitly, and agents cannot reload.
    let err = r.try_run("doc.reload", id.clone()).await.unwrap_err();
    assert_eq!(err.code, OpErrorCode::Unsupported, "{err:?}");
    let agent = Ctx::new(CallerKind::Agent);
    let reload = json!({"docId": doc, "discardChanges": true});
    let err = r
        .registry
        .execute(&r.ws, "doc.reload", reload.clone(), &agent)
        .await
        .unwrap_err();
    assert_eq!(err.code, OpErrorCode::Unsupported, "{err:?}");
    let status = r.run("doc.status", id.clone()).await;
    let before = status["revision"].as_u64().unwrap();
    assert_eq!(status["dirty"], true, "nothing changed");

    // A reload that cannot read the project changes nothing.
    let pbip_text = fs::read(&pbip).unwrap();
    fs::remove_file(&pbip).unwrap();
    assert!(r.try_run("doc.reload", reload.clone()).await.is_err());
    fs::write(&pbip, pbip_text).unwrap();
    let status = r.run("doc.status", id.clone()).await;
    assert_eq!(
        (&status["revision"], &status["dirty"], &status["canUndo"]),
        (&json!(before), &json!(true), &json!(true)),
        "{status}"
    );

    let events: Arc<Mutex<Vec<DocChangedEvent>>> = Arc::default();
    let sink = Arc::clone(&events);
    let ctx = Ctx::new(CallerKind::Cli).with_doc_changed(move |e| sink.lock().unwrap().push(e));
    let out = r
        .registry
        .execute(&r.ws, "doc.reload", reload, &ctx)
        .await
        .unwrap();
    let revision = out["revision"].as_u64().unwrap();
    assert!(revision > before, "{out}");
    assert_eq!(
        (
            &out["docId"],
            &out["discardedEdits"],
            &out["dataUnloaded"],
            &out["summary"]["loaded"]
        ),
        (&json!(doc), &json!(true), &json!(true), &json!(false)),
        "{out}"
    );
    let events = events.lock().unwrap().clone();
    assert_eq!(events.len(), 1, "{events:?}");
    assert!(events[0].reloaded && !events[0].dirty && events[0].revision == revision);

    // The document is the project on disk: clean, no history, the new
    // measure (data loaded again on first use), and nothing to save.
    let status = r.run("doc.status", id.clone()).await;
    assert_eq!(
        (
            &status["revision"],
            &status["dirty"],
            &status["canUndo"],
            &status["externalChanges"]
        ),
        (&json!(revision), &json!(false), &json!(false), &json!([])),
        "{status}"
    );
    assert_eq!(total_expression(&r, &doc).await, "SUM(Sales[Amount]) * 3");
    assert_eq!(scalar(&r, &doc, "[Total]").await, json!(3 * MINI_TOTAL));
    let out = r.run("doc.save", id.clone()).await;
    assert_eq!(out["written"], json!([]), "{out}");
    assert_eq!(fs::read_to_string(&sales).unwrap(), external);
}

#[tokio::test(flavor = "multi_thread")]
async fn documents_without_a_project_track_no_external_changes() {
    let dir = tmp_dir("status-model-");
    mini_pbip(dir.path());
    let r = Runner::new();
    let doc = r
        .open(json!({"path": dir.path().join("Mini.SemanticModel"), "autoRefresh": false}))
        .await;
    let status = r.run("doc.status", json!({"docId": doc})).await;
    assert_eq!(
        (
            &status["canSave"],
            &status["tracksExternalChanges"],
            &status["externalChanges"]
        ),
        (&json!(false), &json!(false), &json!([])),
        "{status}"
    );
    let out = r.run("doc.externalChanges", json!({"docId": doc})).await;
    assert_eq!(
        (&out["tracked"], &out["conflict"]),
        (&json!(false), &json!(false))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn diff_compares_the_revision_with_disk_and_other_documents() {
    let dir = tmp_dir("diff-");
    let pbip = mini_pbip(dir.path());
    let other_dir = tmp_dir("diff-other-");
    let other_pbip = mini_pbip(other_dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let id = json!({"docId": doc});
    let out = r.run("doc.diff", id.clone()).await;
    assert_eq!(
        (&out["against"], &out["identical"], &out["objects"]),
        (&json!("disk"), &json!(true), &json!([])),
        "{out}"
    );

    let measures = r.run("model.measures", id.clone()).await;
    let total = measures["measures"][0]["id"].as_u64().unwrap();
    r.run(
        "model.object.setDescription",
        json!({"docId": doc, "objectId": total, "text": "Unsaved"}),
    )
    .await;
    let out = r.run("doc.diff", id.clone()).await;
    assert_eq!(
        (&out["identical"], &out["changed"], &out["revision"]),
        (&json!(false), &json!(1), &json!(1)),
        "{out}"
    );
    let object = &out["objects"][0];
    assert_eq!(
        (&object["kind"], &object["path"], &object["change"]),
        (&json!("measure"), &json!("Sales[Total]"), &json!("changed")),
        "{out}"
    );
    assert_eq!(
        object["properties"],
        json!([{"name": "description", "after": "Unsaved"}])
    );
    assert_eq!(object["after"]["path"], SALES_TMDL, "{object}");
    let snippet = &object["snippet"];
    assert_eq!(snippet["language"], "tmdl", "{object}");
    assert!(
        snippet["before"]
            .as_str()
            .unwrap()
            .starts_with("measure Total = SUM(Sales[Amount])")
    );
    assert!(
        snippet["after"]
            .as_str()
            .unwrap()
            .starts_with("/// Unsaved\nmeasure Total = SUM(Sales[Amount])"),
        "{object}"
    );

    // An external change shows up too, as the other side of the property.
    let sales = dir.path().join(SALES_TMDL);
    let text = fs::read_to_string(&sales).unwrap().replace(
        "measure Total = SUM(Sales[Amount])",
        "measure Total = SUM(Sales[Amount]) * 3",
    );
    fs::write(&sales, text).unwrap();
    let out = r.run("doc.diff", id.clone()).await;
    let props = &out["objects"][0]["properties"];
    assert_eq!(
        props[1],
        json!({"name": "expression", "before": "SUM(Sales[Amount]) * 3", "after": "SUM(Sales[Amount])"}),
        "{out}"
    );

    // Against another open copy, or a copy on disk: only the edit.
    let other = r
        .open(json!({"path": other_pbip, "autoRefresh": false}))
        .await;
    let want = json!([{"name": "description", "after": "Unsaved"}]);
    let out = r
        .run("doc.diff", json!({"docId": doc, "againstDocId": other}))
        .await;
    assert_eq!(
        (
            &out["against"],
            &out["againstName"],
            &out["objects"][0]["properties"]
        ),
        (&json!("document"), &json!(other), &want),
        "{out}"
    );
    let out = r
        .run("doc.diff", json!({"docId": doc, "againstPath": other_pbip}))
        .await;
    assert_eq!(
        (
            &out["against"],
            &out["changed"],
            &out["objects"][0]["properties"]
        ),
        (&json!("path"), &json!(1), &want),
        "{out}"
    );
    let err = r
        .try_run(
            "doc.diff",
            json!({"docId": doc, "againstDocId": other, "againstPath": other_pbip}),
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, OpErrorCode::InvalidParams, "{err:?}");

    // A report object shows as its PBIR file, before and after the edit.
    r.run(
        "report.visual.move",
        json!({"docId": other, "page": "Overview", "visual": "total", "x": 20}),
    )
    .await;
    let out = r.run("doc.diff", json!({"docId": other})).await;
    let visual = out["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["kind"] == "visual")
        .unwrap_or_else(|| panic!("{out}"));
    let snippet = &visual["snippet"];
    let card = fs::read_to_string(other_dir.path().join(TOTAL_CARD)).unwrap();
    assert_eq!(snippet["language"], "json", "{visual}");
    assert_eq!(
        snippet["before"].as_str().unwrap().trim_end(),
        card.trim_end()
    );
    let after = snippet["after"].as_str().unwrap();
    assert!(
        after.contains("\"$schema\"") && after != snippet["before"],
        "{visual}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn only_pbip_projects_save_in_place() {
    let dir = tmp_dir("save-model-");
    mini_pbip(dir.path());
    let r = Runner::new();
    let doc = r
        .open(json!({"path": dir.path().join("Mini.SemanticModel"), "autoRefresh": false}))
        .await;
    let err = r
        .try_run("doc.save", json!({"docId": doc}))
        .await
        .unwrap_err();
    assert_eq!(err.code, OpErrorCode::Unsupported, "{err:?}");
    assert!(err.message.contains("doc.saveAs"), "{err:?}");

    // Save As makes it a project that saves in place.
    let out = r
        .run(
            "doc.saveAs",
            json!({"docId": doc, "outDir": dir.path().join("project")}),
        )
        .await;
    assert_eq!(out["previousFormat"], "semanticModelFolder", "{out}");
    let measures = r.run("model.measures", json!({"docId": doc})).await;
    let total = measures["measures"][0]["id"].as_u64().unwrap();
    r.run(
        "model.object.setDescription",
        json!({"docId": doc, "objectId": total, "text": "Sum of all amounts"}),
    )
    .await;
    let saved = r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(strings(&saved["written"]), [SALES_TMDL], "{saved}");
}

const VISUALS: &str = "Mini.Report/definition/pages/overview/visuals";

/// The `x`, `y`, `width` and `height` stored in a `visual.json`.
fn rect_in(bytes: &[u8]) -> [f64; 4] {
    let v: Value = serde_json::from_slice(bytes).unwrap();
    ["x", "y", "width", "height"].map(|k| v["position"][k].as_f64().unwrap())
}

/// The `x`, `y`, `width` and `height` stored in a visual's file.
fn stored_rect(root: &Path, visual: &str) -> [f64; 4] {
    rect_in(&fs::read(root.join(format!("{VISUALS}/{visual}/visual.json"))).unwrap())
}

#[tokio::test(flavor = "multi_thread")]
async fn visual_groups_move_and_resize_with_their_members() {
    let dir = tmp_dir("save-group-");
    let pbip = mini_pbip(dir.path());
    // A group around the card (stored relative to the group, as Power BI
    // writes it) and the slicer (stored in page units).
    let group = json!({
        "$schema": "https://developer.microsoft.com/json-schemas/fabric/item/report/definition/visualContainer/2.4.0/schema.json",
        "name": "grp",
        "position": {"x": 10, "y": 50, "z": 0, "width": 620, "height": 110},
        "visualGroup": {"displayName": "Header", "groupMode": "ScaleMode"}
    });
    fs::create_dir_all(dir.path().join(format!("{VISUALS}/grp"))).unwrap();
    fs::write(
        dir.path().join(format!("{VISUALS}/grp/visual.json")),
        serde_json::to_string_pretty(&group).unwrap(),
    )
    .unwrap();
    for (visual, x, y) in [("total", 0.0, 10.0), ("region", 440.0, 60.0)] {
        let path = dir.path().join(format!("{VISUALS}/{visual}/visual.json"));
        let mut v: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        v["parentGroupName"] = json!("grp");
        v["position"]["x"] = json!(x);
        v["position"]["y"] = json!(y);
        fs::write(&path, serde_json::to_string_pretty(&v).unwrap()).unwrap();
    }
    let original = files(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let rendered = r.run("render.page", json!({"docId": doc})).await;
    assert_eq!(rendered["ok"], true, "{}", rendered["visuals"]);

    // Moving the group carries the slicer; the card's offsets stay.
    let moved = r
        .run(
            "report.visual.move",
            json!({"docId": doc, "visual": "grp", "x": 0, "y": 20}),
        )
        .await;
    assert_eq!(moved["members"].as_array().unwrap().len(), 1, "{moved}");
    assert_eq!(moved["members"][0]["visual"], "region");
    assert_eq!(
        (
            &moved["members"][0]["position"]["x"],
            &moved["members"][0]["position"]["y"]
        ),
        (&json!(430.0), &json!(30.0))
    );

    // Halving the group scales both members; then a batched move and
    // resize of the same group compose.
    let resized = r
        .run(
            "report.visual.resize",
            json!({"docId": doc, "visual": "grp", "width": 310, "height": 55}),
        )
        .await;
    let mut members: Vec<&str> = resized["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["visual"].as_str().unwrap())
        .collect();
    members.sort_unstable();
    assert_eq!(members, ["region", "total"], "{resized}");
    let batch = r
        .run(
            "doc.applyEdits",
            json!({"docId": doc, "edits": [
                {"type": "setVisualPosition", "visual": "grp", "x": 100},
                {"type": "setVisualPosition", "visual": "grp", "width": 620}
            ]}),
        )
        .await;
    assert_eq!(batch["revision"], 3, "{batch}");

    let out = r.run("doc.save", json!({"docId": doc})).await;
    let mut written = strings(&out["written"]);
    written.sort_unstable();
    assert_eq!(
        written,
        ["grp", "region", "total"].map(|v| format!("{VISUALS}/{v}/visual.json")),
        "{out}"
    );
    let root = dir.path();
    assert_eq!(stored_rect(root, "grp"), [100.0, 20.0, 620.0, 55.0]);
    assert_eq!(stored_rect(root, "total"), [0.0, 5.0, 180.0, 45.0]);
    // 430 → 215 (halved at x 0) → 315 (moved by 100) → 530 (doubled at 100).
    assert_eq!(stored_rect(root, "region"), [530.0, 25.0, 190.0, 45.0]);
    let fresh = Runner::new();
    let reopened = fresh
        .open(json!({"path": pbip, "autoRefresh": false}))
        .await;
    let page = fresh.run("render.page", json!({"docId": reopened})).await;
    assert_eq!(page["ok"], true, "{}", page["visuals"]);

    // Three undo steps restore every position.
    for _ in 0..3 {
        r.run("doc.undo", json!({"docId": doc})).await;
    }
    r.run("doc.save", json!({"docId": doc})).await;
    for visual in ["grp", "total", "region"] {
        let path = format!("{VISUALS}/{visual}/visual.json");
        assert_eq!(
            stored_rect(root, visual),
            rect_in(&original[&path]),
            "{visual}"
        );
    }
}

/// `path` relative to the current folder (`..` up to the root, then down;
/// both are on the same drive here).
fn relative_to_cwd(path: &Path) -> std::path::PathBuf {
    use std::path::Component;
    let normal = |p: &Path| -> Vec<std::ffi::OsString> {
        p.components()
            .filter_map(|c| match c {
                Component::Normal(n) => Some(n.to_owned()),
                _ => None,
            })
            .collect()
    };
    let up = normal(&std::env::current_dir().unwrap()).len();
    let mut rel: std::path::PathBuf = std::iter::repeat_n("..", up).collect();
    rel.extend(normal(path));
    rel
}

/// The files of `out["files"]`, sorted.
fn sorted(v: &Value) -> Vec<&str> {
    let mut files = strings(v);
    files.sort_unstable();
    files
}

#[tokio::test(flavor = "multi_thread")]
async fn save_as_moves_the_document_to_a_new_project() {
    let dir = tmp_dir("save-as-");
    let source = dir.path().join("source");
    let pbip = mini_pbip(&source);
    let original = files(&source);
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let first = total_expression(&r, &doc).await;
    let measures = r.run("model.measures", json!({"docId": doc})).await;
    let total = measures["measures"][0]["id"].as_u64().unwrap();
    r.run(
        "model.setMeasureExpression",
        json!({"docId": doc, "measureId": total, "expression": "SUM(Sales[Amount]) * 2"}),
    )
    .await;
    r.run(
        "model.object.rename",
        json!({"docId": doc, "table": "Sales", "newName": "Sales Data"}),
    )
    .await;

    let copy = dir.path().join("copy");
    let out = r
        .run("doc.saveAs", json!({"docId": doc, "outDir": copy}))
        .await;
    assert_eq!(
        (
            &out["pbipFile"],
            &out["previousFormat"],
            &out["revision"],
            &out["dirty"],
            &out["warnings"]
        ),
        (
            &json!("Mini.pbip"),
            &json!("pbip"),
            &json!(2),
            &json!(false),
            &json!([])
        ),
        "{out}"
    );
    let written = files(&copy);
    assert_eq!(
        sorted(&out["files"]),
        written.keys().map(String::as_str).collect::<Vec<_>>()
    );
    assert_eq!(
        out["bytes"],
        json!(written.values().map(Vec::len).sum::<usize>())
    );
    assert!(
        written.contains_key(SALES_DATA_TMDL) && !written.contains_key(SALES_TMDL),
        "{:?}",
        written.keys()
    );
    let project_dir = out["projectDir"].as_str().unwrap();
    assert!(
        Path::new(project_dir).is_absolute() && !project_dir.starts_with(r"\\?\"),
        "{project_dir}"
    );
    assert_eq!(files(&source), original, "the source is untouched");
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(
        (&history["dirty"], &history["canUndo"]),
        (&json!(false), &json!(true)),
        "the history survives the Save As"
    );
    let list = r.run("doc.list", json!({})).await;
    assert_eq!(
        (
            &list["documents"][0]["path"],
            &list["documents"][0]["format"]
        ),
        (
            &json!(copy.join("Mini.pbip").to_string_lossy()),
            &json!("pbip")
        ),
        "{list}"
    );

    // Later saves write to the new project only.
    r.run(
        "report.visual.move",
        json!({"docId": doc, "page": "Overview", "visual": "total", "x": 20}),
    )
    .await;
    let out = r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(strings(&out["written"]), [TOTAL_CARD], "{out}");
    assert_eq!(out["projectDir"], json!(project_dir));
    assert_eq!(files(&source), original);

    // A fresh workspace opens the new project with the edits.
    let fresh = Runner::new();
    let reopened = fresh.open(json!({"path": copy.join("Mini.pbip")})).await;
    assert_eq!(
        total_expression(&fresh, &reopened).await,
        "SUM('Sales Data'[Amount]) * 2"
    );
    assert_eq!(
        scalar(&fresh, &reopened, "[Total]").await,
        json!(2 * MINI_TOTAL)
    );
    let card: Value = serde_json::from_slice(&files(&copy)[TOTAL_CARD]).unwrap();
    assert_eq!(card["position"]["x"], json!(20));

    // Undo reaches back past the Save As, and the undo is saved there too.
    for _ in 0..3 {
        r.run("doc.undo", json!({"docId": doc})).await;
    }
    let out = r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(strings(&out["deleted"]), [SALES_DATA_TMDL], "{out}");
    let fresh = Runner::new();
    let reopened = fresh.open(json!({"path": copy.join("Mini.pbip")})).await;
    assert_eq!(total_expression(&fresh, &reopened).await, first);
    assert_eq!(
        scalar(&fresh, &reopened, "[Total]").await,
        json!(MINI_TOTAL)
    );

    // A relative folder is reported as the absolute folder doc.save uses.
    let relative = relative_to_cwd(&copy);
    assert!(relative.is_relative(), "{}", relative.display());
    let out = r
        .run(
            "doc.saveAs",
            json!({"docId": doc, "outDir": relative, "overwrite": true}),
        )
        .await;
    assert_eq!(out["projectDir"], json!(project_dir), "{out}");
    let again = r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(again["projectDir"], json!(project_dir), "{again}");

    // A folder with files needs overwrite.
    let err = r
        .try_run("doc.saveAs", json!({"docId": doc, "outDir": source}))
        .await
        .unwrap_err();
    assert_eq!(err.code, OpErrorCode::Io, "{err:?}");
    assert_eq!(files(&source), original);
    let out = r
        .run(
            "doc.saveAs",
            json!({"docId": doc, "outDir": source, "overwrite": true}),
        )
        .await;
    assert_eq!(out["dirty"], false, "{out}");
    let list = r.run("doc.list", json!({})).await;
    assert_eq!(
        list["documents"][0]["path"],
        json!(source.join("Mini.pbip").to_string_lossy())
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn save_as_from_a_pbix_keeps_the_loaded_data() {
    let (Some(pbix), Some(facts)) = (fixture(MS_PBIX), ms_expected(MS_PBIX)) else {
        return;
    };
    let tables = facts["model"]["tables"].as_array().unwrap();
    let largest = tables
        .iter()
        .max_by_key(|t| t["rows"].as_u64().unwrap())
        .unwrap();
    let count = format!("COUNTROWS('{}')", largest["name"].as_str().unwrap());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbix})).await;
    assert_eq!(scalar(&r, &doc, &count).await, largest["rows"]);

    let dir = tmp_dir("save-as-pbix-");
    let project = dir.path().join("project");
    let out = r
        .run("doc.saveAs", json!({"docId": doc, "outDir": project}))
        .await;
    assert_eq!(out["previousFormat"], "pbix", "{out}");
    let warnings = out["warnings"].to_string();
    assert!(warnings.contains("imported data"), "{warnings}");
    assert!(
        project.join(out["pbipFile"].as_str().unwrap()).is_file(),
        "{out}"
    );
    assert_eq!(
        scalar(&r, &doc, &count).await,
        largest["rows"],
        "the loaded data stays in memory"
    );
    let list = r.run("doc.list", json!({})).await;
    let summary = &list["documents"][0];
    assert_eq!(
        (&summary["format"], &summary["embeddedData"]),
        (&json!("pbip"), &json!(false)),
        "{summary}"
    );
    let again = r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(
        (&again["written"], &again["deleted"]),
        (&json!([]), &json!([])),
        "nothing changed since the Save As: {again}"
    );

    let fresh = Runner::new();
    let reopened = fresh
        .run(
            "doc.open",
            json!({"path": project.join(out["pbipFile"].as_str().unwrap()), "autoRefresh": false}),
        )
        .await;
    assert_eq!(reopened["tables"], json!(tables.len()), "{reopened}");
    assert_eq!(reopened["format"], "pbip");
}

/// The description of the table `name` in the document's model.
fn table_description(r: &Runner, doc: &str, name: &str) -> Option<String> {
    let document = r.ws.get(doc).unwrap().session().document();
    document
        .model
        .as_ref()
        .unwrap()
        .tables
        .iter()
        .find(|t| t.name == name)
        .unwrap_or_else(|| panic!("no table {name}"))
        .description
        .clone()
}

/// `convert.pbix` repacks an opened PBIX around its `DataModel`: a report
/// edit and a metadata-only model edit are written over the stored data,
/// and a new calculated column encodes its table from the loaded data.
#[tokio::test(flavor = "multi_thread")]
async fn convert_pbix_repacks_report_and_model_edits() {
    let (Some(pbix), Some(facts)) = (fixture(MS_PBIX), ms_expected(MS_PBIX)) else {
        return;
    };
    let tables = facts["model"]["tables"].as_array().unwrap();
    let largest = tables
        .iter()
        .max_by_key(|t| t["rows"].as_u64().unwrap())
        .unwrap();
    let name = largest["name"].as_str().unwrap();
    let count = format!("COUNTROWS('{name}')");
    let r = Runner::new();
    let doc = r.open(json!({"path": pbix})).await;
    r.run(
        "report.page.rename",
        json!({"docId": doc, "page": "1", "displayName": "Pipeline overview"}),
    )
    .await;
    r.run(
        "model.object.setDescription",
        json!({"docId": doc, "table": name, "text": "Edited"}),
    )
    .await;
    let dir = tmp_dir("convert-pbix-");
    let out = dir.path().join("Edited.pbix");
    let written = r
        .run("convert.pbix", json!({"docId": doc, "outPath": out}))
        .await;
    assert_eq!(written["mode"], "repack", "{written}");
    assert_eq!(
        written.get("dataTables"),
        None,
        "the stored data: {written}"
    );
    assert_eq!(written["bytes"], json!(fs::metadata(&out).unwrap().len()));
    let again = r
        .try_run("convert.pbix", json!({"docId": doc, "outPath": out}))
        .await
        .unwrap_err();
    assert_eq!(again.code, OpErrorCode::Io, "{again:?}");

    let fresh = Runner::new();
    let reopened = fresh.open(json!({"path": out})).await;
    assert_eq!(scalar(&fresh, &reopened, &count).await, largest["rows"]);
    let pages = fresh.run("report.pages", json!({"docId": reopened})).await;
    assert_eq!(pages["pages"][0]["displayName"], "Pipeline overview");
    assert_eq!(
        table_description(&fresh, &reopened, name).as_deref(),
        Some("Edited")
    );

    r.run(
        "model.column.create",
        json!({"docId": doc, "table": name, "name": "Row One", "expression": "1"}),
    )
    .await;
    let column = dir.path().join("Column.pbix");
    let written = r
        .run("convert.pbix", json!({"docId": doc, "outPath": column}))
        .await;
    assert_eq!(written["dataTables"], json!([name]), "{written}");
    let fresh = Runner::new();
    let reopened = fresh.open(json!({"path": column})).await;
    assert_eq!(scalar(&fresh, &reopened, &count).await, largest["rows"]);
    assert_eq!(
        scalar(&fresh, &reopened, &format!("SUM('{name}'[Row One])")).await,
        largest["rows"]
    );
    assert_eq!(
        table_description(&fresh, &reopened, name).as_deref(),
        Some("Edited")
    );
}

/// `convert.pbix` mode `full` builds a PBIX from scratch with the semantic
/// model and the data loaded in the session. Each written PBIX (one per
/// report) reopens from its own VertiPaq data, with no M refresh, and shows
/// every value of `expected.json`: row counts, measures, the report's cards,
/// "View as" and the drill steps.
#[tokio::test(flavor = "multi_thread")]
async fn convert_pbix_full_writes_the_model_and_its_loaded_data() {
    let (Some(pbip), Some(map), Some(exp)) = (fixture(PBIP), fixture(BLOB_MAP), expected()) else {
        return;
    };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "autoRefresh": false}))
        .await;
    let dir = tmp_dir("convert-full-");
    let full = |out: &str, report: &Value| json!({"docId": doc, "outPath": dir.path().join(out), "mode": "full", "report": report});
    let unloaded = r
        .try_run("convert.pbix", full("Unloaded.pbix", &Value::Null))
        .await
        .unwrap_err();
    assert_eq!(unloaded.code, OpErrorCode::Unsupported, "{unloaded:?}");
    assert!(unloaded.message.contains("data.refresh"), "{unloaded:?}");
    let mut thin = full("Thin.pbix", &Value::Null);
    thin["model"] = json!("Acme Outfitters");
    let mixed = r.try_run("convert.pbix", thin).await.unwrap_err();
    assert_eq!(mixed.code, OpErrorCode::InvalidParams, "{mixed:?}");

    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    let mut loaded: Vec<&str> = refresh["tables"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    loaded.sort_unstable();

    let mut cards = 0;
    for (i, report) in exp.0["reports"].as_array().unwrap().iter().enumerate() {
        // A PBIX's report takes the file's name.
        let name = report["report"].as_str().unwrap();
        let written = r
            .run("convert.pbix", full(&format!("{name}.pbix"), &json!(name)))
            .await;
        assert_eq!(
            (&written["mode"], &written["report"]),
            (&json!("full"), &json!(name)),
            "{written}"
        );
        let mut data_tables = strings(&written["dataTables"]);
        data_tables.sort_unstable();
        assert_eq!(data_tables, loaded, "every table with its data");

        let fresh = Runner::new();
        let reopened = fresh
            .run("doc.open", json!({"path": written["outPath"]}))
            .await;
        assert_eq!(
            (&reopened["format"], &reopened["reports"][0]["name"]),
            (&json!("pbix"), &json!(name)),
            "{reopened}"
        );
        let id = reopened["docId"].as_str().unwrap();
        // A PBIX loads its own VertiPaq data (no blob map: M could not run).
        let loaded = fresh.run("data.refresh", json!({"docId": id})).await;
        assert_eq!(loaded["ok"], true, "{loaded}");
        let status = fresh.run("data.tables", json!({"docId": id})).await;
        for (table, rows) in exp.row_counts() {
            assert_eq!(
                values::table(&status["tables"], table)["rows"],
                rows,
                "{table}"
            );
        }
        if i == 0 {
            values::assert_measures(&fresh, id, &exp).await;
            values::assert_view_as(&fresh, id, &exp).await;
        }
        cards += values::assert_report_values(&fresh, id, &exp, name).await;
        if exp.0["drill"][0]["report"] == name {
            values::assert_drill(&fresh, id, &exp).await;
        }
    }
    assert_eq!(cards, 39, "every card of expected.json");
}

/// A DAX result as a number.
fn number(v: &Value) -> f64 {
    v.as_f64()
        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        .unwrap_or_else(|| panic!("not a number: {v}"))
}

fn assert_close(actual: &Value, expected: f64, what: &str) {
    let actual = number(actual);
    assert!(
        (actual - expected).abs() <= 1e-9 * expected.abs().max(1.0),
        "{what}: {actual} != {expected}"
    );
}

/// `convert.pbix` repacks a PBIX after a column rename and a measure edit:
/// the calculated columns whose expression the rename rewrote get their
/// tables' data again (the metadata-only write refused them), and a
/// calculated column that uses the edited measure is written with its
/// recalculated values instead of the stale stored ones. A table whose
/// calculated values did not change keeps its stored data.
#[tokio::test(flavor = "multi_thread")]
async fn convert_pbix_repack_rewrites_the_calculated_values_an_edit_changes() {
    let (Some(pbip), Some(map)) = (fixture(PBIP), fixture(BLOB_MAP)) else {
        return;
    };
    let r = Runner::new();
    let doc = r
        .open(json!({"path": pbip, "blobMap": map, "autoRefresh": false}))
        .await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    r.run(
        "model.column.create",
        json!({"docId": doc, "table": "Products", "name": "Sales Via Measure", "expression": "[Total Sales]"}),
    )
    .await;
    let orders = scalar(&r, &doc, "COUNTROWS(Orders)").await;
    let total = number(&scalar(&r, &doc, "[Total Sales]").await);
    let lifetime = number(&scalar(&r, &doc, "SUM(Customers[Lifetime Sales])").await);
    let by_product = number(&scalar(&r, &doc, "SUM(Products[Sales Via Measure])").await);
    assert!(by_product > 0.0);
    let dir = tmp_dir("convert-recalc-");
    let full = dir.path().join("Full.pbix");
    r.run(
        "convert.pbix",
        json!({"docId": doc, "outPath": full, "mode": "full"}),
    )
    .await;

    let e = Runner::new();
    let pbix = e.open(json!({"path": full})).await;
    e.run(
        "model.object.rename",
        json!({"docId": pbix, "table": "Orders", "column": "Line Amount", "newName": "Line Total"}),
    )
    .await;
    let renamed = dir.path().join("Renamed.pbix");
    // The stored data loads on first use, after the rename: the renamed
    // column is read under its stored name.
    assert_close(
        &scalar(&e, &pbix, "SUM(Orders[Line Total])").await,
        total,
        "renamed before the data was loaded",
    );
    let written = e
        .run("convert.pbix", json!({"docId": pbix, "outPath": renamed}))
        .await;
    let tables = strings(&written["dataTables"]);
    assert!(
        tables.contains(&"Orders") && tables.contains(&"Customers"),
        "the tables of the rewritten calculated columns: {written}"
    );
    assert!(
        !tables.contains(&"Products"),
        "unchanged values are kept: {written}"
    );
    let f = Runner::new();
    let reopened = f.open(json!({"path": renamed})).await;
    assert_eq!(scalar(&f, &reopened, "COUNTROWS(Orders)").await, orders);
    assert_close(
        &scalar(&f, &reopened, "SUM(Orders[Line Total])").await,
        total,
        "renamed column",
    );
    assert_close(
        &scalar(&f, &reopened, "[Total Sales]").await,
        total,
        "rewritten measure",
    );
    assert_close(
        &scalar(&f, &reopened, "SUM(Customers[Lifetime Sales])").await,
        lifetime,
        "rewritten calculated column",
    );
    assert_close(
        &scalar(&f, &reopened, "SUM(Products[Sales Via Measure])").await,
        by_product,
        "kept calculated column",
    );

    e.run(
        "model.measure.update",
        json!({"docId": pbix, "table": "Orders", "measure": "Total Sales", "expression": "SUM(Orders[Line Total]) * 2"}),
    )
    .await;
    let doubled = dir.path().join("Doubled.pbix");
    let written = e
        .run("convert.pbix", json!({"docId": pbix, "outPath": doubled}))
        .await;
    assert!(
        strings(&written["dataTables"]).contains(&"Products"),
        "the column that uses the measure: {written}"
    );
    let g = Runner::new();
    let reopened = g.open(json!({"path": doubled})).await;
    assert_close(
        &scalar(&g, &reopened, "[Total Sales]").await,
        2.0 * total,
        "edited measure",
    );
    assert_close(
        &scalar(&g, &reopened, "SUM(Products[Sales Via Measure])").await,
        2.0 * by_product,
        "stored values of the column that uses the measure",
    );

    // Edits before the stored data is first loaded: the load recalculates
    // the calculated values they made stale instead of reading the stored
    // ones, and computes a column created since the read.
    let h = Runner::new();
    let early = h.open(json!({"path": full})).await;
    h.run(
        "model.measure.update",
        json!({"docId": early, "table": "Orders", "measure": "Total Sales", "expression": "SUM(Orders[Line Amount]) * 2"}),
    )
    .await;
    let early_out = dir.path().join("EarlyMeasure.pbix");
    let written = h
        .run(
            "convert.pbix",
            json!({"docId": early, "outPath": early_out}),
        )
        .await;
    assert!(
        strings(&written["dataTables"]).contains(&"Products"),
        "the column that uses the measure edited before the load: {written}"
    );
    let reopened = g.open(json!({"path": early_out})).await;
    assert_close(
        &scalar(&g, &reopened, "SUM(Products[Sales Via Measure])").await,
        2.0 * by_product,
        "measure edited before the load",
    );

    let i = Runner::new();
    let early = i.open(json!({"path": full})).await;
    i.run(
        "model.column.create",
        json!({"docId": early, "table": "Products", "name": "Triple Via Measure", "expression": "[Total Sales] * 3"}),
    )
    .await;
    let early_out = dir.path().join("EarlyColumn.pbix");
    i.run(
        "convert.pbix",
        json!({"docId": early, "outPath": early_out}),
    )
    .await;
    let reopened = g.open(json!({"path": early_out})).await;
    assert_close(
        &scalar(&g, &reopened, "SUM(Products[Triple Via Measure])").await,
        3.0 * by_product,
        "column created before the load",
    );
    assert_close(
        &scalar(&g, &reopened, "SUM(Products[Sales Via Measure])").await,
        by_product,
        "kept column next to the created one",
    );
}

/// `convert.pbix` in thin mode writes a report connected to a published
/// semantic model, which reopens as a live-connected report.
#[tokio::test(flavor = "multi_thread")]
async fn convert_pbix_writes_a_thin_report() {
    let Some(pbip) = fixture(PBIP) else { return };
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let dir = tmp_dir("convert-thin-");
    let out = dir.path().join("Thin.pbix");
    let base = json!({"docId": doc, "outPath": out, "mode": "thin"});
    let missing = r.try_run("convert.pbix", base.clone()).await.unwrap_err();
    assert_eq!(missing.code, OpErrorCode::InvalidParams, "{missing:?}");
    let mut params = base;
    params["connection"] = json!("powerbi://api.powerbi.com/v1.0/myorg/Acme Analytics");
    params["model"] = json!("Acme Outfitters");
    let written = r.run("convert.pbix", params).await;
    assert_eq!(written["mode"], "thin", "{written}");
    assert!(!written["omittedReports"].as_array().unwrap().is_empty());

    let fresh = Runner::new();
    let opened = fresh
        .run("doc.open", json!({"path": out, "autoRefresh": false}))
        .await;
    assert_eq!(opened["format"], "pbix", "{opened}");
    assert_eq!(
        (&opened["hasModel"], &opened["tables"]),
        (&json!(false), &json!(0)),
        "{opened}"
    );
    assert_eq!(opened["reports"].as_array().unwrap().len(), 1, "{opened}");

    // A repack needs a PBIX source.
    let repack = r
        .try_run(
            "convert.pbix",
            json!({"docId": doc, "outPath": dir.path().join("Repack.pbix")}),
        )
        .await
        .unwrap_err();
    assert_eq!(repack.code, OpErrorCode::Unsupported, "{repack:?}");
}

/// The lineage tag of the measure `name` in the document's model.
fn measure_tag(r: &Runner, doc: &str, name: &str) -> Option<String> {
    let document = r.ws.get(doc).unwrap().session().document();
    document
        .model
        .as_ref()
        .unwrap()
        .tables
        .iter()
        .flat_map(|t| &t.measures)
        .find(|m| m.name == name)
        .unwrap_or_else(|| panic!("no measure {name}"))
        .lineage_tag
        .clone()
}

/// New measures get a lineage tag from the session's identifier generator
/// when the model uses lineage tags (ADR-0014); undo/redo, the save and a
/// reopen keep it.
#[tokio::test(flavor = "multi_thread")]
async fn new_measures_get_lineage_tags_from_the_injected_generator() {
    const ORDERS_TMDL: &str = "AcmeOutfitters.SemanticModel/definition/tables/Orders.tmdl";
    const FIRST: &str = "0000acce-0000-4000-8000-000000000001";
    let Some(acme) = fixture(ACME) else {
        eprintln!("SKIP: {ACME} missing");
        return;
    };
    let dir = tmp_dir("tags-");
    copy_dir(&acme, dir.path());
    let pbip = dir.path().join("AcmeOutfitters.pbip");
    let r = Runner::new();
    r.ws.set_open_hook(Some(Arc::new(|o: &mut SessionOptions| {
        o.identifiers = Some(Arc::new(SequentialIdentifiers::new(0xacce)));
    })));
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    r.run(
        "model.measure.create",
        json!({"docId": doc, "table": "Orders", "name": "Tag Check", "expression": "COUNTROWS(Orders)"}),
    )
    .await;
    assert_eq!(measure_tag(&r, &doc, "Tag Check").as_deref(), Some(FIRST));
    r.run("doc.undo", json!({"docId": doc})).await;
    r.run("doc.redo", json!({"docId": doc})).await;
    assert_eq!(
        measure_tag(&r, &doc, "Tag Check").as_deref(),
        Some(FIRST),
        "redo keeps the tag"
    );
    r.run(
        "doc.applyEdits",
        json!({"docId": doc, "edits": [
            {"type": "createMeasure", "table": "Orders", "name": "Tag Check A", "expression": "1"},
            {"type": "createMeasure", "table": "Orders", "name": "Tag Check B", "expression": "2"}
        ]}),
    )
    .await;
    assert_eq!(
        [
            measure_tag(&r, &doc, "Tag Check A"),
            measure_tag(&r, &doc, "Tag Check B")
        ],
        [
            Some("0000acce-0000-4000-8000-000000000002".to_owned()),
            Some("0000acce-0000-4000-8000-000000000003".to_owned())
        ]
    );

    let out = r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(strings(&out["written"]), [ORDERS_TMDL], "{out}");
    let orders = fs::read_to_string(dir.path().join(ORDERS_TMDL)).unwrap();
    let at = orders
        .find("\tmeasure 'Tag Check' = ")
        .expect("the new measure");
    let block = &orders[at..];
    let block = &block[..block[1..]
        .find("\n\tmeasure ")
        .map_or(block.len(), |i| i + 1)];
    assert!(
        block.contains(&format!("\n\t\tlineageTag: {FIRST}\n")),
        "{block}"
    );
    let out = r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(out["written"], json!([]), "saving again writes nothing");

    let fresh = Runner::new();
    let reopened = fresh
        .open(json!({"path": pbip, "autoRefresh": false}))
        .await;
    assert_eq!(
        measure_tag(&fresh, &reopened, "Tag Check").as_deref(),
        Some(FIRST)
    );
}

/// A model without lineage tags gets none (no format upgrade); otherwise the
/// default generator gives random version 4 GUIDs.
#[tokio::test(flavor = "multi_thread")]
async fn lineage_tags_are_random_and_only_where_the_model_uses_them() {
    let dir = tmp_dir("notags-");
    let pbip = mini_pbip(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    r.run(
        "model.measure.create",
        json!({"docId": doc, "table": "Sales", "name": "Count", "expression": "COUNTROWS(Sales)"}),
    )
    .await;
    assert_eq!(measure_tag(&r, &doc, "Count"), None);
    r.run("doc.save", json!({"docId": doc})).await;
    let sales = fs::read_to_string(dir.path().join(SALES_TMDL)).unwrap();
    assert!(
        sales.contains("measure Count") && !sales.contains("lineageTag"),
        "{sales}"
    );

    let Some(acme) = fixture(PBIP) else {
        eprintln!("SKIP: {PBIP} missing");
        return;
    };
    let doc = r.open(json!({"path": acme, "autoRefresh": false})).await;
    let mut tags = Vec::new();
    for name in ["Tag Check A", "Tag Check B"] {
        r.run(
            "model.measure.create",
            json!({"docId": doc, "table": "Orders", "name": name, "expression": "1"}),
        )
        .await;
        tags.push(measure_tag(&r, &doc, name).unwrap());
    }
    assert_ne!(tags[0], tags[1]);
    for tag in &tags {
        let groups: Vec<usize> = tag.split('-').map(str::len).collect();
        assert_eq!(groups, [8, 4, 4, 4, 12], "{tag}");
        assert!(
            tag.as_bytes()[14] == b'4'
                && tag
                    .chars()
                    .all(|c| c == '-' || c.is_ascii_digit() || ('a'..='f').contains(&c)),
            "a lowercase version 4 GUID: {tag}"
        );
    }
}

/// Relationship create and delete save into `relationships.tmdl` only: a new
/// relationship is named by the session's identifier generator, a reopen
/// shows it, and undoing both edits saves the original bytes again.
#[tokio::test(flavor = "multi_thread")]
async fn relationship_edits_save_and_reopen() {
    const RELATIONSHIPS_TMDL: &str = "AcmeOutfitters.SemanticModel/definition/relationships.tmdl";
    const FIRST: &str = "0000acce-0000-4000-8000-000000000001";
    const STORES: &str = "d4926a14-f8ee-5523-be56-0dd865b87eee";
    let Some(acme) = fixture(ACME) else {
        eprintln!("SKIP: {ACME} missing");
        return;
    };
    let dir = tmp_dir("relationships-");
    copy_dir(&acme, dir.path());
    let pbip = dir.path().join("AcmeOutfitters.pbip");
    let original = fs::read(dir.path().join(RELATIONSHIPS_TMDL)).unwrap();
    let r = Runner::new();
    r.ws.set_open_hook(Some(Arc::new(|o: &mut SessionOptions| {
        o.identifiers = Some(Arc::new(SequentialIdentifiers::new(0xacce)));
    })));
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    r.run(
        "model.relationship.delete",
        json!({"docId": doc, "name": STORES}),
    )
    .await;
    let created = r
        .run(
            "model.relationship.create",
            json!({"docId": doc, "from": {"table": "Orders", "column": "Store ID"}, "to": {"table": "Stores", "column": "Store ID"}}),
        )
        .await;
    assert_eq!(created["name"], FIRST, "{created}");

    let out = r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(strings(&out["written"]), [RELATIONSHIPS_TMDL], "{out}");
    let saved = fs::read_to_string(dir.path().join(RELATIONSHIPS_TMDL)).unwrap();
    assert!(!saved.contains(STORES), "{saved}");
    assert!(
        saved.contains(&format!(
            "relationship {FIRST}\n\tfromColumn: Orders.'Store ID'\n\ttoColumn: Stores.'Store ID'\n"
        )),
        "{saved}"
    );
    assert_eq!(saved.matches("\nrelationship ").count() + 1, 8, "{saved}");
    assert!(
        saved.contains("\tfromCardinality: one\n\ttoCardinality: one\n"),
        "untouched relationships keep their text: {saved}"
    );

    let fresh = Runner::new();
    let reopened = fresh
        .open(json!({"path": pbip, "autoRefresh": false}))
        .await;
    let relationships = fresh
        .run("model.relationships", json!({"docId": reopened}))
        .await;
    let names: Vec<&str> = relationships["relationships"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert_eq!(names.len(), 8);
    assert!(
        names.contains(&FIRST) && !names.contains(&STORES),
        "{names:?}"
    );

    r.run("doc.undo", json!({"docId": doc})).await;
    r.run("doc.undo", json!({"docId": doc})).await;
    let out = r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(strings(&out["written"]), [RELATIONSHIPS_TMDL], "{out}");
    assert_eq!(
        fs::read(dir.path().join(RELATIONSHIPS_TMDL)).unwrap(),
        original,
        "undoing both edits saves the original bytes"
    );
}

/// Relationship updates save into `relationships.tmdl` only: changed
/// properties are written (a default one is left out), untouched
/// relationships keep their text, a reopen shows the same relationships, and
/// undoing saves the original bytes again.
#[tokio::test(flavor = "multi_thread")]
async fn relationship_updates_save_and_reopen() {
    const RELATIONSHIPS_TMDL: &str = "AcmeOutfitters.SemanticModel/definition/relationships.tmdl";
    const CUSTOMERS: &str = "c79d4066-724d-5669-b57b-f6bf11da6f40";
    const STORES: &str = "d4926a14-f8ee-5523-be56-0dd865b87eee";
    const ORDER_DATE: &str = "5fd8dd36-8b63-5abf-b8b9-50b8de54f509";
    const SHIP_DATE: &str = "976ded3b-d763-50ba-be93-faf5d31cd63c";
    const TARGETS_MONTH: &str = "add3c6ca-dc4b-5b99-8e8c-0f18a493c9f2";
    let Some(acme) = fixture(ACME) else {
        eprintln!("SKIP: {ACME} missing");
        return;
    };
    let dir = tmp_dir("relationship-updates-");
    copy_dir(&acme, dir.path());
    let pbip = dir.path().join("AcmeOutfitters.pbip");
    let original = fs::read(dir.path().join(RELATIONSHIPS_TMDL)).unwrap();
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    r.run(
        "model.relationship.update",
        json!({"docId": doc, "name": CUSTOMERS, "crossFilteringBehavior": "oneDirection"}),
    )
    .await;
    r.run(
        "doc.applyEdits",
        json!({"docId": doc, "edits": [
            {"type": "updateRelationship", "name": ORDER_DATE, "isActive": false},
            {"type": "updateRelationship", "name": SHIP_DATE, "isActive": true}
        ]}),
    )
    .await;
    // Stores filtering Orders back would give Date a second path to Targets:
    // Targets[Month] goes inactive in the same group.
    r.run(
        "doc.applyEdits",
        json!({"docId": doc, "edits": [
            {"type": "updateRelationship", "name": TARGETS_MONTH, "isActive": false},
            {"type": "updateRelationship", "name": STORES, "toCardinality": "many", "crossFilteringBehavior": "bothDirections", "securityFilteringBehavior": "bothDirections"}
        ]}),
    )
    .await;
    let edited = r.run("model.relationships", json!({"docId": doc})).await;

    let out = r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(strings(&out["written"]), [RELATIONSHIPS_TMDL], "{out}");
    let saved = fs::read_to_string(dir.path().join(RELATIONSHIPS_TMDL)).unwrap();
    for block in [
        format!(
            "relationship {CUSTOMERS}\n\tfromColumn: Orders.'Customer ID'\n\ttoColumn: Customers.'Customer ID'\n\n"
        ),
        format!(
            "relationship {STORES}\n\tcrossFilteringBehavior: bothDirections\n\tsecurityFilteringBehavior: bothDirections\n\ttoCardinality: many\n\tfromColumn: Orders.'Store ID'\n\ttoColumn: Stores.'Store ID'\n\n"
        ),
        format!(
            "relationship {ORDER_DATE}\n\tisActive: false\n\tfromColumn: Orders.'Order Date'\n\ttoColumn: Date.Date\n\n"
        ),
        format!(
            "relationship {SHIP_DATE}\n\tfromColumn: Orders.'Ship Date'\n\ttoColumn: Date.Date\n\n"
        ),
        "\tfromCardinality: one\n\ttoCardinality: one\n".to_owned(),
        format!(
            "relationship {TARGETS_MONTH}\n\tisActive: false\n\tfromColumn: Targets.Month\n\ttoColumn: Date.Date\n"
        ),
    ] {
        assert!(saved.contains(&block), "{block:?} missing from {saved}");
    }

    let fresh = Runner::new();
    let reopened = fresh
        .open(json!({"path": pbip, "autoRefresh": false}))
        .await;
    assert_eq!(
        fresh
            .run("model.relationships", json!({"docId": reopened}))
            .await,
        edited
    );

    for _ in 0..3 {
        r.run("doc.undo", json!({"docId": doc})).await;
    }
    let out = r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(strings(&out["written"]), [RELATIONSHIPS_TMDL], "{out}");
    assert_eq!(
        fs::read(dir.path().join(RELATIONSHIPS_TMDL)).unwrap(),
        original,
        "undoing the updates saves the original bytes"
    );
}

/// Deleting a calculated column and a table saves as removed TMDL: the
/// column's block leaves its table file; the table's file is deleted with
/// its `ref table` line, relationships and role row filters. A reopen no
/// longer shows them, and undoing both saves the original project again.
#[tokio::test(flavor = "multi_thread")]
async fn column_and_table_deletes_save_and_reopen() {
    const DEF: &str = "AcmeOutfitters.SemanticModel/definition";
    let Some(acme) = fixture(ACME) else {
        eprintln!("SKIP: {ACME} missing");
        return;
    };
    let dir = tmp_dir("deletes-");
    copy_dir(&acme, dir.path());
    let pbip = dir.path().join("AcmeOutfitters.pbip");
    let before = files(dir.path());
    let text = |f: &str| String::from_utf8(before[&format!("{DEF}/{f}")].clone()).unwrap();
    let saved = |f: &str| fs::read_to_string(dir.path().join(DEF).join(f)).unwrap();
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    r.run(
        "model.column.delete",
        json!({"docId": doc, "table": "Orders", "column": "Order Size"}),
    )
    .await;
    r.run(
        "model.table.delete",
        json!({"docId": doc, "table": "Stores"}),
    )
    .await;

    let out = r.run("doc.save", json!({"docId": doc})).await;
    let model_files = [
        "cultures/de-DE.tmdl",
        "model.tmdl",
        "relationships.tmdl",
        "roles/Region West.tmdl",
        "roles/Store Manager.tmdl",
        "tables/Orders.tmdl",
    ]
    .map(|f| format!("{DEF}/{f}"));
    assert_eq!(sorted(&out["written"]), model_files, "{out}");
    assert_eq!(
        strings(&out["deleted"]),
        [format!("{DEF}/tables/Stores.tmdl")],
        "{out}"
    );
    assert!(!dir.path().join(DEF).join("tables/Stores.tmdl").exists());
    let orders = text("tables/Orders.tmdl");
    let start = orders.find("\tcolumn 'Order Size'").unwrap();
    let end = orders.find("\t/// Context transition").unwrap();
    assert_eq!(
        saved("tables/Orders.tmdl"),
        format!("{}{}", &orders[..start], &orders[end..])
    );
    assert_eq!(
        saved("model.tmdl"),
        text("model.tmdl").replace("ref table Stores\n", "")
    );
    let relationships = saved("relationships.tmdl");
    assert!(!relationships.contains("Stores"), "{relationships}");
    assert_eq!(relationships.matches("\nrelationship ").count() + 1, 6);
    for role in ["roles/Region West.tmdl", "roles/Store Manager.tmdl"] {
        let saved = saved(role);
        assert!(
            !saved.contains("tablePermission") && saved.contains("modelPermission: read"),
            "{saved}"
        );
    }
    let culture = saved("cultures/de-DE.tmdl");
    assert!(
        !culture.contains("table Stores") && culture.contains("table Customers"),
        "{culture}"
    );

    let fresh = Runner::new();
    let reopened = fresh
        .open(json!({"path": pbip, "autoRefresh": false}))
        .await;
    let tables = fresh.run("model.tables", json!({"docId": reopened})).await;
    let names: Vec<&str> = tables["tables"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names.len(), 10);
    assert!(!names.contains(&"Stores"), "{names:?}");
    let orders = tables["tables"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "Orders")
        .unwrap();
    assert!(!orders.to_string().contains("Order Size"), "{orders}");
    assert!(orders.to_string().contains("Is Returned"), "{orders}");

    r.run("doc.undo", json!({"docId": doc})).await;
    r.run("doc.undo", json!({"docId": doc})).await;
    let out = r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(sorted(&out["written"]).len(), 7, "{out}");
    assert!(
        files(dir.path()) == before,
        "undoing both deletes saves the original project"
    );
}

#[tokio::test]
async fn created_column_saves_and_reopens() {
    const DEF: &str = "AcmeOutfitters.SemanticModel/definition";
    let Some(acme) = fixture(ACME) else {
        eprintln!("SKIP: {ACME} missing");
        return;
    };
    let dir = tmp_dir("create-column-");
    copy_dir(&acme, dir.path());
    let pbip = dir.path().join("AcmeOutfitters.pbip");
    let before = files(dir.path());
    let text = |f: &str| String::from_utf8(before[&format!("{DEF}/{f}")].clone()).unwrap();
    let saved = |f: &str| fs::read_to_string(dir.path().join(DEF).join(f)).unwrap();
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let out = r
        .run(
            "model.column.create",
            json!({"docId": doc, "table": "Orders", "name": "Margin",
                "expression": "Orders[Line Amount] - Orders[Line Cost]",
                "dataType": "double", "formatString": "#,0.00", "displayFolder": "Profit"}),
        )
        .await;
    assert_eq!(out["dataTypeInferred"], false, "{out}");

    let out = r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(
        sorted(&out["written"]),
        [format!("{DEF}/tables/Orders.tmdl")],
        "{out}"
    );
    // Like Power BI Desktop: after the table's columns, a lineage tag, sum
    // for a numeric column and the SummarizationSetBy annotation.
    let orders = saved("tables/Orders.tmdl");
    let tag = orders
        .split("column Margin = ")
        .nth(1)
        .and_then(|block| block.split("lineageTag: ").nth(1))
        .and_then(|rest| rest.lines().next())
        .unwrap();
    assert_eq!(tag.len(), 36, "{tag}");
    let block = format!(
        "\tcolumn Margin = Orders[Line Amount] - Orders[Line Cost]\n\
         \t\tdataType: double\n\
         \t\tformatString: #,0.00\n\
         \t\tdisplayFolder: Profit\n\
         \t\tlineageTag: {tag}\n\
         \t\tsummarizeBy: sum\n\
         \n\
         \t\tannotation SummarizationSetBy = Automatic\n\
         \n"
    );
    let original = text("tables/Orders.tmdl");
    let at = original.find("\tpartition Orders").unwrap();
    assert_eq!(
        orders,
        format!("{}{block}{}", &original[..at], &original[at..])
    );

    let fresh = Runner::new();
    let reopened = fresh
        .open(json!({"path": pbip, "autoRefresh": false}))
        .await;
    let tables = fresh.run("model.tables", json!({"docId": reopened})).await;
    let orders = tables["tables"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "Orders")
        .unwrap();
    assert!(orders.to_string().contains("Margin"), "{orders}");

    r.run("doc.undo", json!({"docId": doc})).await;
    r.run("doc.save", json!({"docId": doc})).await;
    assert!(
        files(dir.path()) == before,
        "undoing the create saves the original project"
    );
}

#[tokio::test]
async fn columns_typed_from_their_formula_save_without_data() {
    const DEF: &str = "AcmeOutfitters.SemanticModel/definition";
    let Some(acme) = fixture(ACME) else {
        eprintln!("SKIP: {ACME} missing");
        return;
    };
    let dir = tmp_dir("formula-types-");
    copy_dir(&acme, dir.path());
    let pbip = dir.path().join("AcmeOutfitters.pbip");
    let saved = |f: &str| fs::read_to_string(dir.path().join(DEF).join(f)).unwrap();
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let out = r
        .run(
            "model.column.create",
            json!({"docId": doc, "table": "Orders", "name": "Double Units",
                "expression": "Orders[Quantity] * 2"}),
        )
        .await;
    assert_eq!(
        (&out["dataType"], &out["dataTypeInferred"]),
        (&json!("int64"), &json!(true)),
        "{out}"
    );
    let out = r
        .run(
            "model.table.create",
            json!({"docId": doc, "name": "Device Pages",
                "expression": "ADDCOLUMNS(VALUES('Web Sessions'[Device]), \"Pages\", CALCULATE(SUM('Web Sessions'[Pages Viewed])), \"Share\", DIVIDE(CALCULATE([Sessions]), [Sessions (All Devices)]))"}),
        )
        .await;
    let types: Vec<_> = out["columns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["name"].clone(), c["dataType"].clone()))
        .collect();
    assert_eq!(
        types,
        [
            (json!("Device"), json!("string")),
            (json!("Pages"), json!("int64")),
            (json!("Share"), json!("double")),
        ],
        "{out}"
    );
    r.run("doc.save", json!({"docId": doc})).await;
    let orders = saved("tables/Orders.tmdl");
    assert!(
        orders.contains(
            "\tcolumn 'Double Units' = Orders[Quantity] * 2\n\
             \t\tdataType: int64\n"
        ),
        "{orders}"
    );
    let table = saved("tables/Device Pages.tmdl");
    for (column, data_type) in [
        ("Device", "string"),
        ("Pages", "int64"),
        ("Share", "double"),
    ] {
        assert!(
            table.contains(&format!("\tcolumn {column}\n\t\tdataType: {data_type}\n")),
            "{table}"
        );
    }
}

#[tokio::test]
async fn updated_columns_save_and_reopen() {
    const DEF: &str = "AcmeOutfitters.SemanticModel/definition";
    const CUSTOMERS: &str = "tables/Customers.tmdl";
    let Some(acme) = fixture(ACME) else {
        eprintln!("SKIP: {ACME} missing");
        return;
    };
    let dir = tmp_dir("update-column-");
    copy_dir(&acme, dir.path());
    let pbip = dir.path().join("AcmeOutfitters.pbip");
    let before = files(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let out = r
        .run(
            "doc.applyEdits",
            json!({"docId": doc, "edits": [
                {"type": "updateColumn", "table": "Customers", "column": "Lifetime Sales",
                    "expression": "FORMAT(CALCULATE(SUM(Orders[Line Amount])), \"0\")",
                    "dataType": "string", "formatString": ""},
                {"type": "updateColumn", "table": "Customers", "column": "Customer ID",
                    "isHidden": true},
            ]}),
        )
        .await;
    assert_eq!(out["changed"], true, "{out}");

    let out = r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(
        sorted(&out["written"]),
        [format!("{DEF}/{CUSTOMERS}")],
        "{out}"
    );
    // The expression and type change in place; an automatic summarization
    // follows the type, like in Power BI Desktop.
    let original = String::from_utf8(before[&format!("{DEF}/{CUSTOMERS}")].clone()).unwrap();
    let edited = [
        (
            "\tcolumn 'Lifetime Sales' = CALCULATE(SUM(Orders[Line Amount]))\n\
             \t\tdataType: double\n\
             \t\tformatString: \\$#,0\n",
            "\tcolumn 'Lifetime Sales' = FORMAT(CALCULATE(SUM(Orders[Line Amount])), \"0\")\n\
             \t\tdataType: string\n",
        ),
        (
            "\t\tlineageTag: d5939a53-f184-57f2-9044-f1673e1ec8fa\n\
             \t\tsummarizeBy: sum\n",
            "\t\tlineageTag: d5939a53-f184-57f2-9044-f1673e1ec8fa\n\
             \t\tsummarizeBy: none\n",
        ),
        (
            "\tcolumn 'Customer ID'\n\
             \t\tdataType: string\n",
            "\tcolumn 'Customer ID'\n\
             \t\tdataType: string\n\
             \t\tisHidden\n",
        ),
    ]
    .iter()
    .fold(original.replace("\r\n", "\n"), |text, (from, to)| {
        assert_eq!(text.matches(from).count(), 1, "{from}");
        text.replace(from, to)
    });
    let saved = fs::read_to_string(dir.path().join(DEF).join(CUSTOMERS)).unwrap();
    assert_eq!(saved.replace("\r\n", "\n"), edited);

    let fresh = Runner::new();
    let reopened = fresh
        .open(json!({"path": pbip, "autoRefresh": false}))
        .await;
    let tables = fresh.run("model.tables", json!({"docId": reopened})).await;
    let column = |name: &str| {
        tables["tables"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "Customers")
            .and_then(|t| t["columns"].as_array())
            .and_then(|c| c.iter().find(|c| c["name"] == name))
            .cloned()
            .unwrap()
    };
    let lifetime = column("Lifetime Sales");
    assert_eq!(
        (
            &lifetime["expression"],
            &lifetime["dataType"],
            &lifetime["summarizeBy"]
        ),
        (
            &json!("FORMAT(CALCULATE(SUM(Orders[Line Amount])), \"0\")"),
            &json!("string"),
            &json!("none")
        )
    );
    assert_eq!(column("Customer ID")["isHidden"], true);

    r.run("doc.undo", json!({"docId": doc})).await;
    r.run("doc.save", json!({"docId": doc})).await;
    assert!(
        files(dir.path()) == before,
        "undoing the update saves the original project"
    );
}

/// M10.2: unmarking the date table saves its TMDL without the table's
/// `dataCategory: Time` and the date column's `isKey`; marking it again
/// writes Desktop's shape, byte-identical to the example; marking needs the
/// data loaded.
#[tokio::test]
async fn date_table_marking_saves_and_reopens() {
    const DEF: &str = "AcmeOutfitters.SemanticModel/definition";
    const DATE: &str = "tables/Date.tmdl";
    const CATEGORY: &str = "\tdataCategory: Time\n";
    const KEY: &str = "\tcolumn Date\n\t\tdataType: dateTime\n\t\tisKey\n";
    let Some(acme) = fixture(ACME) else {
        eprintln!("SKIP: {ACME} missing");
        return;
    };
    let dir = tmp_dir("date-table-");
    copy_dir(&acme, dir.path());
    let pbip = dir.path().join("AcmeOutfitters.pbip");
    let before = files(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let mark = |column: Value| {
        r.try_run(
            "model.table.markAsDate",
            json!({"docId": doc, "table": "Date", "dateColumn": column}),
        )
    };

    // Without data the dates cannot be checked: refused, nothing changes.
    let err = mark(json!("Date")).await.unwrap_err();
    assert_eq!(err.code, OpErrorCode::InvalidParams, "{err:?}");
    assert_eq!(err.data.as_ref().unwrap()["issue"], "notLoaded", "{err:?}");
    assert!(err.message.contains("refresh"), "{}", err.message);

    // Unmarking needs no data.
    let out = mark(Value::Null).await.unwrap();
    assert_eq!(out["changed"], true, "{out}");
    let out = r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(sorted(&out["written"]), [format!("{DEF}/{DATE}")], "{out}");
    let original = String::from_utf8(before[&format!("{DEF}/{DATE}")].clone()).unwrap();
    let original = original.replace("\r\n", "\n");
    assert_eq!(
        (
            original.matches(CATEGORY).count(),
            original.matches(KEY).count()
        ),
        (1, 1)
    );
    let unmarked = original
        .replace(CATEGORY, "")
        .replace(KEY, "\tcolumn Date\n\t\tdataType: dateTime\n");
    let saved = fs::read_to_string(dir.path().join(DEF).join(DATE)).unwrap();
    assert_eq!(saved.replace("\r\n", "\n"), unmarked);

    let fresh = Runner::new();
    let reopened = fresh
        .open(json!({"path": pbip, "autoRefresh": false}))
        .await;
    let tables = fresh.run("model.tables", json!({"docId": reopened})).await;
    let date = tables["tables"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "Date")
        .unwrap();
    assert_eq!(date["dataCategory"], Value::Null, "{date}");
    assert!(
        date["columns"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["isKey"] == false)
    );

    // Marked again over the loaded calendar: the example's bytes.
    r.run("data.refresh", json!({"docId": doc, "tables": ["Date"]}))
        .await;
    let out = mark(json!("Date")).await.unwrap();
    assert_eq!(
        (&out["changed"], &out["validation"]["valid"]),
        (&json!(true), &json!(true)),
        "{out}"
    );
    r.run("doc.save", json!({"docId": doc})).await;
    assert!(
        files(dir.path()) == before,
        "marking the table again saves the original project"
    );
}

#[tokio::test]
async fn created_and_deleted_hierarchies_save_and_reopen() {
    const DEF: &str = "AcmeOutfitters.SemanticModel/definition";
    let Some(acme) = fixture(ACME) else {
        eprintln!("SKIP: {ACME} missing");
        return;
    };
    let dir = tmp_dir("hierarchies-");
    copy_dir(&acme, dir.path());
    let pbip = dir.path().join("AcmeOutfitters.pbip");
    let before = files(dir.path());
    let text = |f: &str| String::from_utf8(before[&format!("{DEF}/{f}")].clone()).unwrap();
    let saved = |f: &str| fs::read_to_string(dir.path().join(DEF).join(f)).unwrap();
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    r.run(
        "doc.applyEdits",
        json!({"docId": doc, "edits": [
            {"type": "deleteHierarchy", "table": "Stores", "hierarchy": "Geography"},
            {"type": "createHierarchy", "table": "Stores", "name": "Places",
                "levels": [{"column": "Region"}, {"column": "Store Name", "name": "Store"}]}
        ]}),
    )
    .await;
    let out = r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(
        sorted(&out["written"]),
        [format!("{DEF}/tables/Stores.tmdl")],
        "{out}"
    );
    // Like Power BI Desktop: lineage tags on the hierarchy and its levels,
    // levels in order without ordinals, where Geography was.
    let stores = saved("tables/Stores.tmdl");
    let tags: Vec<&str> = stores
        .split("hierarchy Places")
        .nth(1)
        .unwrap()
        .split("lineageTag: ")
        .skip(1)
        .take(3)
        .map(|rest| rest.lines().next().unwrap())
        .collect();
    assert!(tags.iter().all(|t| t.len() == 36), "{tags:?}");
    let block = format!(
        "\thierarchy Places\n\
         \t\tlineageTag: {}\n\
         \n\
         \t\tlevel Region\n\
         \t\t\tlineageTag: {}\n\
         \t\t\tcolumn: Region\n\
         \n\
         \t\tlevel Store\n\
         \t\t\tlineageTag: {}\n\
         \t\t\tcolumn: 'Store Name'\n\
         \n",
        tags[0], tags[1], tags[2]
    );
    let original = text("tables/Stores.tmdl");
    let (start, end) = (
        original.find("\thierarchy Geography").unwrap(),
        original.find("\tpartition Stores").unwrap(),
    );
    assert_eq!(
        stores,
        format!("{}{block}{}", &original[..start], &original[end..])
    );

    let fresh = Runner::new();
    let reopened = fresh
        .open(json!({"path": pbip, "autoRefresh": false}))
        .await;
    let out = fresh
        .run(
            "model.hierarchy.delete",
            json!({"docId": reopened, "table": "Stores", "hierarchy": "Places", "dryRun": true}),
        )
        .await;
    assert_eq!(out["name"], json!("Places"), "{out}");
    let gone = fresh
        .try_run(
            "model.hierarchy.delete",
            json!({"docId": reopened, "table": "Stores", "hierarchy": "Geography"}),
        )
        .await;
    assert_eq!(gone.unwrap_err().code, OpErrorCode::NotFound);
}

#[tokio::test(flavor = "multi_thread")]
async fn updated_hierarchies_save_reopen_and_convert() {
    const DEF: &str = "AcmeOutfitters.SemanticModel/definition";
    const MATRIX: &str = "Acme Outfitters - Overview.Report/definition/pages/59126dbf5023ae95f4dc/visuals/919615d40ce0dca8a7ba/visual.json";
    let Some(acme) = fixture(ACME) else {
        eprintln!("SKIP: {ACME} missing");
        return;
    };
    let dir = tmp_dir("update-hierarchy-");
    copy_dir(&acme, dir.path());
    let pbip = dir.path().join("AcmeOutfitters.pbip");
    let before = files(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let out = r
        .run(
            "model.hierarchy.update",
            json!({"docId": doc, "table": "Products", "hierarchy": "Product Hierarchy"}),
        )
        .await;
    let levels = out["levelIds"].clone();
    r.run(
        "model.hierarchy.update",
        json!({"docId": doc, "hierarchyId": out["hierarchyId"], "name": "Catalog",
        "description": "Browse the catalog", "displayFolder": "Browse\\Products", "isHidden": true,
        "levels": [
            {"levelId": levels[0], "name": "Group"},
            {"levelId": levels[1]},
            {"column": "List Price", "name": "Price"}
        ]}),
    )
    .await;
    let out = r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(
        sorted(&out["written"]),
        [MATRIX.to_owned(), format!("{DEF}/tables/Products.tmdl")],
        "{out}"
    );
    let products = fs::read_to_string(dir.path().join(DEF).join("tables/Products.tmdl"))
        .unwrap()
        .replace("\r\n", "\n");
    let block = products
        .split("\thierarchy Catalog\n")
        .nth(1)
        .and_then(|rest| rest.split("\n\tpartition ").next())
        .unwrap_or_else(|| panic!("{products}"));
    let tag = block
        .split("lineageTag: ")
        .nth(4)
        .and_then(|rest| rest.lines().next())
        .unwrap();
    assert_eq!(tag.len(), 36, "{block}");
    assert!(
        products.contains("\t/// Browse the catalog\n\thierarchy Catalog\n"),
        "{products}"
    );
    for line in [
        "\t\tisHidden\n",
        "\t\tdisplayFolder: Browse\\Products\n",
        "\t\tlevel Group\n",
        "\t\t\tcolumn: Category\n",
        "\t\tlevel Subcategory\n",
        "\t\tlevel Price\n",
        "\t\t\tcolumn: 'List Price'\n",
    ] {
        assert!(block.contains(line), "{line:?} in {block}");
    }
    assert!(!block.contains("level Product\n"), "{block}");
    let matrix = fs::read_to_string(dir.path().join(MATRIX)).unwrap();
    assert!(
        matrix.contains("\"Products.Catalog.Group\"") && !matrix.contains("Product Hierarchy"),
        "{matrix}"
    );

    let expected = json!([{"name": "Catalog", "isHidden": true,
    "description": "Browse the catalog", "displayFolder": "Browse\\Products", "levels": [
        {"name": "Group", "column": "Category"},
        {"name": "Subcategory", "column": "Subcategory"},
        {"name": "Price", "column": "List Price"}
    ]}]);
    let hierarchies = |tables: &Value| {
        tables["tables"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "Products")
            .unwrap()["hierarchies"]
            .clone()
    };
    let fresh = Runner::new();
    let reopened = fresh
        .open(json!({"path": pbip, "autoRefresh": false}))
        .await;
    let tables = fresh.run("model.tables", json!({"docId": reopened})).await;
    assert_eq!(hierarchies(&tables), expected, "TMDL");

    // A template keeps it too (TMSL).
    let pbit = dir.path().join("Catalog.pbit");
    r.run("convert.pbit", json!({"docId": doc, "outPath": pbit}))
        .await;
    let template = fresh
        .open(json!({"path": pbit, "autoRefresh": false}))
        .await;
    let tables = fresh.run("model.tables", json!({"docId": template})).await;
    assert_eq!(hierarchies(&tables), expected, "TMSL");

    r.run("doc.undo", json!({"docId": doc})).await;
    r.run("doc.save", json!({"docId": doc})).await;
    let mut after = files(dir.path());
    after.remove("Catalog.pbit");
    assert!(
        after == before,
        "undoing the update saves the original project"
    );
}

#[tokio::test]
async fn created_table_saves_and_reopens() {
    const DEF: &str = "AcmeOutfitters.SemanticModel/definition";
    let Some(acme) = fixture(ACME) else {
        eprintln!("SKIP: {ACME} missing");
        return;
    };
    let dir = tmp_dir("create-table-");
    copy_dir(&acme, dir.path());
    let pbip = dir.path().join("AcmeOutfitters.pbip");
    let before = files(dir.path());
    let text = |f: &str| String::from_utf8(before[&format!("{DEF}/{f}")].clone()).unwrap();
    let saved = |f: &str| fs::read_to_string(dir.path().join(DEF).join(f)).unwrap();
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    r.run(
        "model.table.create",
        json!({"docId": doc, "name": "Store Places",
            "expression": "SUMMARIZE(Stores, Stores[Region], Stores[Square Feet])"}),
    )
    .await;
    let out = r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(
        sorted(&out["written"]),
        [
            format!("{DEF}/model.tmdl"),
            format!("{DEF}/tables/Store Places.tmdl")
        ],
        "{out}"
    );
    // Like Power BI Desktop: lineage tags, inferred names and types, the
    // result's columns as source columns, sum for a numeric column, and a
    // calculated partition named after the table.
    let table = saved("tables/Store Places.tmdl");
    let tags: Vec<&str> = table
        .split("lineageTag: ")
        .skip(1)
        .map(|rest| rest.lines().next().unwrap())
        .collect();
    assert!(
        tags.len() == 3 && tags.iter().all(|t| t.len() == 36),
        "{tags:?}"
    );
    assert_eq!(
        table,
        format!(
            "table 'Store Places'\n\
             \tlineageTag: {}\n\
             \n\
             \tcolumn Region\n\
             \t\tdataType: string\n\
             \t\tlineageTag: {}\n\
             \t\tsummarizeBy: none\n\
             \t\tisNameInferred\n\
             \t\tisDataTypeInferred\n\
             \t\tsourceColumn: Stores[Region]\n\
             \n\
             \t\tannotation SummarizationSetBy = Automatic\n\
             \n\
             \tcolumn 'Square Feet'\n\
             \t\tdataType: int64\n\
             \t\tlineageTag: {}\n\
             \t\tsummarizeBy: sum\n\
             \t\tisNameInferred\n\
             \t\tisDataTypeInferred\n\
             \t\tsourceColumn: Stores[Square Feet]\n\
             \n\
             \t\tannotation SummarizationSetBy = Automatic\n\
             \n\
             \tpartition 'Store Places' = calculated\n\
             \t\tmode: import\n\
             \t\tsource = SUMMARIZE(Stores, Stores[Region], Stores[Square Feet])\n",
            tags[0], tags[1], tags[2]
        )
    );
    let model = text("model.tmdl");
    let last = "ref table 'Last Refreshed'\n";
    let at = model.find(last).unwrap() + last.len();
    assert_eq!(
        saved("model.tmdl"),
        format!("{}ref table 'Store Places'\n{}", &model[..at], &model[at..])
    );

    let fresh = Runner::new();
    let reopened = fresh
        .open(
            json!({"path": pbip, "blobMap": dir.path().join("blob-map.json"),
            "source": "query"}),
        )
        .await;
    let q = fresh
        .run(
            "dax.query",
            json!({"docId": reopened, "query": "EVALUATE ROW(\"a\", COUNTROWS('Store Places'), \"b\", COUNTROWS(SUMMARIZE(Stores, Stores[Region], Stores[Square Feet])))"}),
        )
        .await;
    let row = &q["tables"][0]["rows"][0];
    assert!(row[0].as_i64().unwrap() > 1, "{q}");
    assert_eq!(row[0], row[1], "{q}");

    r.run("doc.undo", json!({"docId": doc})).await;
    r.run("doc.save", json!({"docId": doc})).await;
    assert!(
        files(dir.path()) == before,
        "undoing the create saves the original project"
    );
}

#[tokio::test]
async fn updated_table_saves_and_reopens() {
    const DEF: &str = "AcmeOutfitters.SemanticModel/definition";
    const NEVER_SOLD: &str = "tables/Products Never Sold.tmdl";
    const EXPRESSION: &str = "SELECTCOLUMNS(FILTER(ALL(Products), ISEMPTY(RELATEDTABLE(Orders))), \"Product ID\", Products[Product ID], \"Product\", Products[Product Name], \"Unit Cost\", Products[Unit Cost])";
    let Some(acme) = fixture(ACME) else {
        eprintln!("SKIP: {ACME} missing");
        return;
    };
    let dir = tmp_dir("update-table-");
    copy_dir(&acme, dir.path());
    let pbip = dir.path().join("AcmeOutfitters.pbip");
    let before = files(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    r.run(
        "model.table.update",
        json!({"docId": doc, "table": "Products Never Sold", "expression": EXPRESSION}),
    )
    .await;
    let out = r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(
        sorted(&out["written"]),
        [format!("{DEF}/{NEVER_SOLD}")],
        "{out}"
    );
    // Kept columns stay as they are; the columns the expression no longer
    // returns go, the new one comes with an inferred name and type, a
    // lineage tag and sum, like a column of a created table.
    let saved = fs::read_to_string(dir.path().join(DEF).join(NEVER_SOLD)).unwrap();
    let tag = saved
        .split("column 'Unit Cost'")
        .nth(1)
        .and_then(|rest| rest.split("lineageTag: ").nth(1))
        .and_then(|rest| rest.lines().next())
        .unwrap();
    assert_eq!(tag.len(), 36, "{saved}");
    let original = String::from_utf8(before[&format!("{DEF}/{NEVER_SOLD}")].clone())
        .unwrap()
        .replace("\r\n", "\n");
    let (columns, partition) = (
        original.find("\tcolumn Category\n").unwrap(),
        original.find("\tpartition ").unwrap(),
    );
    assert!(original[partition..].starts_with("\tpartition 'Products Never Sold' = calculated\n"));
    let edited = format!(
        "{}\tcolumn 'Unit Cost'\n\
         \t\tdataType: decimal\n\
         \t\tlineageTag: {tag}\n\
         \t\tsummarizeBy: sum\n\
         \t\tisNameInferred\n\
         \t\tisDataTypeInferred\n\
         \t\tsourceColumn: [Unit Cost]\n\
         \n\
         \t\tannotation SummarizationSetBy = Automatic\n\
         \n\
         \tpartition 'Products Never Sold' = calculated\n\
         \t\tmode: import\n\
         \t\tsource = {EXPRESSION}\n",
        &original[..columns]
    );
    assert_eq!(saved.replace("\r\n", "\n"), edited);

    let fresh = Runner::new();
    let reopened = fresh
        .open(
            json!({"path": pbip, "blobMap": dir.path().join("blob-map.json"),
            "source": "query"}),
        )
        .await;
    let q = fresh
        .run(
            "dax.query",
            json!({"docId": reopened, "query": "EVALUATE ROW(\"a\", SUM('Products Never Sold'[Unit Cost]), \"b\", SUMX(FILTER(ALL(Products), ISEMPTY(RELATEDTABLE(Orders))), Products[Unit Cost]), \"c\", [Products Never Sold Count])"}),
        )
        .await;
    let row = &q["tables"][0]["rows"][0];
    assert!(row[2].as_i64().unwrap() > 0, "{q}");
    assert_eq!(row[0], row[1], "{q}");

    r.run("doc.undo", json!({"docId": doc})).await;
    r.run("doc.save", json!({"docId": doc})).await;
    assert!(
        files(dir.path()) == before,
        "undoing the update saves the original project"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn enter_data_tables_save_like_power_bi_desktop_and_reopen() {
    use pbi_core::enter_data::{EnterData, EnterDataColumn, EnterDataType};
    const DEF: &str = "AcmeOutfitters.SemanticModel/definition";
    const GOALS: &str = "tables/Goals.tmdl";
    let Some(acme) = fixture(ACME) else {
        eprintln!("SKIP: {ACME} missing");
        return;
    };
    let tag = |n: u64| format!("000000ed-0000-4000-8000-{n:012x}");
    let dir = tmp_dir("enter-data-");
    copy_dir(&acme, dir.path());
    let pbip = dir.path().join("AcmeOutfitters.pbip");
    let before = files(dir.path());
    let saved = |f: &str| fs::read_to_string(dir.path().join(DEF).join(f)).unwrap();
    let r = Runner::new();
    r.ws.set_open_hook(Some(Arc::new(|o: &mut SessionOptions| {
        o.identifiers = Some(Arc::new(SequentialIdentifiers::new(0xed)));
    })));
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let rows = json!([["North", "1200"], ["Ünïcode \"q\", [x]", null]]);
    r.run(
        "model.enterData",
        json!({"docId": doc, "name": "Goals", "columns": [{"name": "Region"},
            {"name": "Goal", "dataType": "wholeNumber"}], "rows": rows}),
    )
    .await;
    let out = r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(
        sorted(&out["written"]),
        [format!("{DEF}/model.tmdl"), format!("{DEF}/{GOALS}")],
        "{out}"
    );
    // Like Power BI Desktop's Create Table dialog: lineage tags, columns
    // by type, an import partition named after the table and a GUID whose
    // M holds the compressed rows, and the result type annotation.
    let m = EnterData {
        columns: vec![
            EnterDataColumn {
                name: "Region".to_owned(),
                data_type: EnterDataType::Text,
            },
            EnterDataColumn {
                name: "Goal".to_owned(),
                data_type: EnterDataType::WholeNumber,
            },
        ],
        rows: vec![
            vec![Some("North".to_owned()), Some("1200".to_owned())],
            vec![Some("Ünïcode \"q\", [x]".to_owned()), None],
        ],
    }
    .to_m()
    .unwrap();
    let source: String = m.lines().map(|l| format!("\t\t\t\t{l}\n")).collect();
    let goals = saved(GOALS);
    assert_eq!(
        goals,
        format!(
            "table Goals\n\
             \tlineageTag: {}\n\
             \n\
             \tcolumn Region\n\
             \t\tdataType: string\n\
             \t\tlineageTag: {}\n\
             \t\tsummarizeBy: none\n\
             \t\tsourceColumn: Region\n\
             \n\
             \t\tannotation SummarizationSetBy = Automatic\n\
             \n\
             \tcolumn Goal\n\
             \t\tdataType: int64\n\
             \t\tformatString: 0\n\
             \t\tlineageTag: {}\n\
             \t\tsummarizeBy: sum\n\
             \t\tsourceColumn: Goal\n\
             \n\
             \t\tannotation SummarizationSetBy = Automatic\n\
             \n\
             \tpartition Goals-{} = m\n\
             \t\tmode: import\n\
             \t\tsource =\n\
             {source}\n\
             \tannotation PBI_ResultType = Table\n",
            tag(2),
            tag(3),
            tag(4),
            tag(1)
        )
    );
    let model = String::from_utf8(before[&format!("{DEF}/model.tmdl")].clone()).unwrap();
    let last = "ref table 'Last Refreshed'\n";
    let at = model.find(last).unwrap() + last.len();
    assert_eq!(
        saved("model.tmdl"),
        format!("{}ref table Goals\n{}", &model[..at], &model[at..])
    );

    // Undo saves the original project, redo the same table again.
    r.run("doc.undo", json!({"docId": doc})).await;
    r.run("doc.save", json!({"docId": doc})).await;
    assert!(
        files(dir.path()) == before,
        "undoing the create saves the original project"
    );
    r.run("doc.redo", json!({"docId": doc})).await;
    r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(saved(GOALS), goals);

    // A PBIT keeps it too (model.bim's shape is tested in pbi-core).
    let pbit_dir = tmp_dir("enter-data-pbit-");
    let pbit = pbit_dir.path().join("goals.pbit");
    r.run("convert.pbit", json!({"docId": doc, "outPath": pbit}))
        .await;
    let fresh = Runner::new();
    let template = fresh
        .open(json!({"path": pbit, "autoRefresh": false}))
        .await;
    let got = fresh
        .run(
            "model.enterData.get",
            json!({"docId": template, "table": "Goals"}),
        )
        .await;
    assert_eq!((&got["enterData"], &got["rows"]), (&json!(true), &rows));

    // Reopened, the M evaluates; an edit there saves and reopens again.
    let reopen = json!({"path": pbip, "blobMap": dir.path().join("blob-map.json"),
        "source": "query"});
    let fresh = Runner::new();
    let reopened = fresh.open(reopen.clone()).await;
    let count = "EVALUATE ROW(\"n\", COUNTROWS(Goals), \"s\", SUM(Goals[Goal]))";
    let q = fresh
        .run("dax.query", json!({"docId": reopened, "query": count}))
        .await;
    assert_eq!(q["tables"][0]["rows"][0], json!([2, 1200]), "{q}");
    let edited = json!([
        ["North", "1200"],
        ["Ünïcode \"q\", [x]", null],
        ["West", "800"]
    ]);
    fresh
        .run(
            "model.enterData.update",
            json!({"docId": reopened, "table": "Goals", "columns": [{"name": "Region"},
                {"name": "Goal", "dataType": "wholeNumber"}], "rows": edited}),
        )
        .await;
    let out = fresh.run("doc.save", json!({"docId": reopened})).await;
    assert_eq!(sorted(&out["written"]), [format!("{DEF}/{GOALS}")], "{out}");
    let third = Runner::new();
    let again = third.open(reopen).await;
    let q = third
        .run("dax.query", json!({"docId": again, "query": count}))
        .await;
    assert_eq!(q["tables"][0]["rows"][0], json!([3, 2000]), "{q}");
    let got = third
        .run(
            "model.enterData.get",
            json!({"docId": again, "table": "Goals"}),
        )
        .await;
    assert_eq!(got["rows"], edited, "{got}");
    let kept = saved(GOALS);
    assert_eq!(
        kept.split("lineageTag: ").count(),
        goals.split("lineageTag: ").count(),
        "{kept}"
    );
    assert!(kept.contains(&format!("partition Goals-{} = m", tag(1))));
}

#[tokio::test(flavor = "multi_thread")]
async fn renamed_queries_save_and_reopen() {
    const DEF: &str = "AcmeOutfitters.SemanticModel/definition";
    let (Some(acme), Some(exp)) = (fixture(ACME), expected()) else {
        eprintln!("SKIP: {ACME} missing");
        return;
    };
    let dir = tmp_dir("rename-query-");
    copy_dir(&acme, dir.path());
    let pbip = dir.path().join("AcmeOutfitters.pbip");
    let before = files(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    for (old, new) in [
        ("StorageContainerUrl", "Storage URL"),
        ("fnCleanKey", "Clean Key"),
    ] {
        r.run(
            "model.object.rename",
            json!({"docId": doc, "expression": old, "newName": new}),
        )
        .await;
    }
    let out = r.run("doc.save", json!({"docId": doc})).await;
    let tables = [
        "Customers",
        "Orders",
        "Products",
        "Returns",
        "Stores",
        "Targets",
        "Web Sessions",
    ];
    let mut expected_files: Vec<String> = ["expressions.tmdl", "model.tmdl"]
        .iter()
        .map(|f| format!("{DEF}/{f}"))
        .chain(tables.iter().map(|t| format!("{DEF}/tables/{t}.tmdl")))
        .collect();
    expected_files.sort();
    assert_eq!(sorted(&out["written"]), expected_files, "{out}");

    // Only the names change: the declarations, the M references and the
    // query order.
    let text = |bytes: &[u8]| {
        String::from_utf8(bytes.to_vec())
            .unwrap()
            .replace("\r\n", "\n")
    };
    for path in &expected_files {
        let original = text(&before[path]);
        let edited = if path.ends_with("/expressions.tmdl") {
            original
                .replace(
                    "expression StorageContainerUrl = ",
                    "expression 'Storage URL' = ",
                )
                .replace("expression fnCleanKey = ", "expression 'Clean Key' = ")
        } else if path.ends_with("/model.tmdl") {
            original.replace(
                r#""StorageContainerUrl","fnCleanKey""#,
                r#""Storage URL","Clean Key""#,
            )
        } else {
            original
                .replace("StorageContainerUrl", "#\"Storage URL\"")
                .replace("fnCleanKey", "#\"Clean Key\"")
        };
        assert_ne!(edited, original, "{path}");
        let saved = text(&fs::read(dir.path().join(path)).unwrap());
        assert_eq!(saved, edited, "{path}");
    }

    let fresh = Runner::new();
    let reopened = fresh
        .open(
            json!({"path": pbip, "blobMap": dir.path().join("blob-map.json"),
            "source": "query", "autoRefresh": false}),
        )
        .await;
    let refresh = fresh.run("data.refresh", json!({"docId": reopened})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    for (name, rows) in exp.row_counts() {
        let t = refresh["tables"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == name)
            .unwrap();
        assert_eq!(t["rows"], rows, "{name}");
    }

    r.run("doc.undo", json!({"docId": doc})).await;
    r.run("doc.undo", json!({"docId": doc})).await;
    r.run("doc.save", json!({"docId": doc})).await;
    assert!(
        files(dir.path()) == before,
        "undoing the renames saves the original project"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn renames_rewrite_kpi_and_detail_rows_and_save_them() {
    let dir = tmp_dir("save-kpi-");
    let pbip = mini_pbip(dir.path());
    let path = dir.path().join(SALES_TMDL);
    let tmdl = fs::read_to_string(&path).unwrap();
    // In the form Power BI Desktop saves (GT-6 s25), which the rewritten
    // measures and table keep.
    let tmdl = tmdl
        .replacen(
            "table Sales\n",
            "table Sales\n\
             \n\
             \tdefaultDetailRowsDefinition = SELECTCOLUMNS(Sales, \"Item\", Sales[Item], \"Amount\", Sales[Amount])\n",
            1,
        )
        .replacen(
            "\t\tformatString: 0\n\n",
            "\t\tformatString: 0\n\
             \n\
             \t\tdetailRowsDefinition = SELECTCOLUMNS(Sales, \"Amount\", Sales[Amount])\n\
             \n\
             \tmeasure Share = DIVIDE([Total], 2000)\n\
             \n\
             \t\tkpi\n\
             \t\t\ttargetExpression = [Total] / 1830\n\
             \t\t\tstatusGraphic: Traffic Light - Single\n\
             \t\t\tstatusExpression =\n\
             \t\t\t\tIF([Share] >= 1, 1,\n\
             \t\t\t\t    IF(SUM(Sales[Amount]) > 900, 0, -1))\n\
             \n",
            1,
        );
    fs::write(&path, &tmdl).unwrap();
    let original = files(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;

    let preview = r
        .run(
            "model.object.rename",
            json!({"docId": doc, "table": "Sales", "column": "Amount", "newName": "Revenue", "dryRun": true}),
        )
        .await;
    let mut properties: Vec<String> = preview["rewrites"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| {
            format!(
                "{} | {}",
                w["location"].as_str().unwrap(),
                w["property"].as_str().unwrap()
            )
        })
        .collect();
    properties.sort();
    assert_eq!(
        properties,
        [
            "measure 'Sales'[Share] | kpi.statusExpression",
            "measure 'Sales'[Total] | detailRowsDefinition",
            "measure 'Sales'[Total] | expression",
            "table 'Sales' | defaultDetailRowsDefinition",
        ],
        "{preview}"
    );

    for mut params in [
        json!({"table": "Sales", "measure": "Total", "newName": "Grand Total"}),
        json!({"table": "Sales", "column": "Amount", "newName": "Revenue"}),
    ] {
        params["docId"] = json!(doc);
        r.run("model.object.rename", params).await;
    }
    let out = r.run("doc.save", json!({"docId": doc})).await;
    assert!(strings(&out["written"]).contains(&SALES_TMDL), "{out}");
    let saved = String::from_utf8(files(dir.path())[SALES_TMDL].clone()).unwrap();
    let expected = tmdl
        .replace("measure Total =", "measure 'Grand Total' =")
        .replace("[Total]", "[Grand Total]")
        .replace("Sales[Amount]", "Sales[Revenue]")
        .replace("column Amount\n", "column Revenue\n");
    assert_eq!(saved, expected);

    r.run("doc.undo", json!({"docId": doc})).await;
    r.run("doc.undo", json!({"docId": doc})).await;
    r.run("doc.save", json!({"docId": doc})).await;
    assert!(
        files(dir.path()) == original,
        "undoing the renames saves the original project"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn renames_rewrite_report_level_measures_and_save_them() {
    const EXT: &str = "Mini.Report/definition/reportExtensions.json";
    const DOUBLE_CARD: &str = "Mini.Report/definition/pages/overview/visuals/double/visual.json";
    let dir = tmp_dir("save-ext-");
    let pbip = mini_pbip(dir.path());
    let ext = json!({
        "$schema": "https://developer.microsoft.com/json-schemas/fabric/item/report/definition/reportExtension/1.0.0/schema.json",
        "name": "extension",
        "entities": [{
            "name": "Sales",
            "measures": [
                {
                    "name": "Double Total",
                    "dataType": "Integer",
                    "expression": "[Total] * 2",
                    "formatString": "0",
                    "references": {"measures": [{"entity": "Sales", "name": "Total"}]}
                },
                {"name": "Mean Amount", "dataType": "Double", "expression": "AVERAGE(Sales[Amount])"}
            ]
        }]
    });
    fs::write(
        dir.path().join(EXT),
        serde_json::to_string_pretty(&ext).unwrap(),
    )
    .unwrap();
    // A card showing the report-level measure.
    let mut card: Value =
        serde_json::from_slice(&fs::read(dir.path().join(TOTAL_CARD)).unwrap()).unwrap();
    card["name"] = json!("double");
    card["visual"]["query"]["queryState"]["Data"]["projections"][0] = json!({
        "field": {"Measure": {"Expression": {"SourceRef": {"Schema": "extension", "Entity": "Sales"}}, "Property": "Double Total"}},
        "queryRef": "Sales.Double Total",
        "nativeQueryRef": "Double Total"
    });
    fs::create_dir_all(dir.path().join(DOUBLE_CARD).parent().unwrap()).unwrap();
    fs::write(
        dir.path().join(DOUBLE_CARD),
        serde_json::to_string_pretty(&card).unwrap(),
    )
    .unwrap();
    let original = files(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let lint = r.run("doc.lint", json!({"docId": doc})).await;
    assert!(lint["summary"]["byRule"].get("LINT003").is_none(), "{lint}");

    // The preview lists the report-level measure's DAX.
    let preview = r
        .run(
            "model.object.rename",
            json!({"docId": doc, "table": "Sales", "measure": "Total", "newName": "Grand Total", "dryRun": true}),
        )
        .await;
    let rewrites = preview["rewrites"].as_array().unwrap();
    assert!(
        rewrites.iter().any(|w| w["location"]
            .as_str()
            .unwrap()
            .starts_with("report-level measure 'Sales'[Double Total] of report ")
            && w["after"] == "[Grand Total] * 2"),
        "{preview}"
    );
    for mut params in [
        json!({"table": "Sales", "measure": "Total", "newName": "Grand Total"}),
        json!({"table": "Sales", "column": "Amount", "newName": "Revenue"}),
        json!({"table": "Sales", "newName": "Sales Data"}),
    ] {
        params["docId"] = json!(doc);
        r.run("model.object.rename", params).await;
    }
    let out = r.run("doc.save", json!({"docId": doc})).await;
    let written = strings(&out["written"]);
    assert!(
        written.contains(&EXT) && written.contains(&DOUBLE_CARD),
        "{out}"
    );
    let saved = files(dir.path());
    let mut expected = ext.clone();
    expected["entities"][0]["name"] = json!("Sales Data");
    let measures = &mut expected["entities"][0]["measures"];
    measures[0]["expression"] = json!("[Grand Total] * 2");
    measures[0]["references"]["measures"][0] =
        json!({"entity": "Sales Data", "name": "Grand Total"});
    measures[1]["expression"] = json!("AVERAGE('Sales Data'[Revenue])");
    assert_eq!(
        String::from_utf8(saved[EXT].clone()).unwrap(),
        serde_json::to_string_pretty(&expected).unwrap()
    );
    let card = String::from_utf8(saved[DOUBLE_CARD].clone()).unwrap();
    assert!(
        card.contains("\"Entity\": \"Sales Data\"")
            && card.contains("\"queryRef\": \"Sales Data.Double Total\""),
        "{card}"
    );

    // Reopened: the report-level measures still bind, and deleting their
    // table lists them.
    let fresh = Runner::new();
    let reopened = fresh
        .open(json!({"path": pbip, "autoRefresh": false}))
        .await;
    let lint = fresh.run("doc.lint", json!({"docId": reopened})).await;
    assert!(lint["summary"]["byRule"].get("LINT003").is_none(), "{lint}");
    let delete = fresh
        .run(
            "model.table.delete",
            json!({"docId": reopened, "table": "Sales Data", "dryRun": true}),
        )
        .await;
    let dependents = delete["dependents"].to_string();
    assert!(
        dependents.contains("report-level measure 'Sales Data'[Double Total]")
            && dependents.contains("report-level measure 'Sales Data'[Mean Amount]"),
        "{dependents}"
    );

    // Undo the renames and save: the original bytes.
    for _ in 0..3 {
        r.run("doc.undo", json!({"docId": doc})).await;
    }
    r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(files(dir.path()), original);
}

fn is_guid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

/// The words of `text` made of hex digits and `-` (GUIDs among them).
fn hex_words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_ascii_hexdigit() || c == '-'))
}

/// `text` with every GUID that is not in `known` replaced by `<new id>`.
fn new_ids(text: &str, known: &BTreeSet<&str>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if is_guid(word) && !known.contains(word.as_str()) {
            out.push_str("<new id>");
        } else {
            out.push_str(word);
        }
        word.clear();
    };
    for c in text.chars() {
        if c.is_ascii_hexdigit() || c == '-' {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            out.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

/// GT-4 (ADR-0014): Power BI Desktop 2.159 made the edits of
/// `reference/groundtruth/gt4/s24/edits.json` on a project it saved
/// (`before/`) and saved the files of `after/`. The same edits through the
/// registry save the same bytes, apart from new identifiers and the entries
/// of `gt4/deviations.json`.
#[tokio::test(flavor = "multi_thread")]
async fn edits_save_like_power_bi_desktop() {
    const DEF: &str = "AcmeOutfitters.SemanticModel/definition";
    const SESSION: &str = "s24";
    let (Some(acme), Some(gt4)) = (fixture(ACME), fixture("groundtruth/gt4")) else {
        return;
    };
    let session = gt4.join(SESSION);
    let dir = tmp_dir("gt4-");
    copy_dir(&acme, dir.path());
    let def = dir.path().join(DEF);
    // Desktop saved `before/` from an earlier example: its roles and
    // cultures (none) replace the example's.
    for folder in ["roles", "cultures"] {
        fs::remove_dir_all(def.join(folder)).unwrap();
    }
    copy_dir(&session.join("before"), &def);
    let before = files(&def);
    let after = files(&session.join("after"));
    let text = |b: &[u8]| String::from_utf8(b.to_vec()).unwrap();
    let before_text: Vec<String> = before.values().map(|b| text(b)).collect();
    let known: BTreeSet<&str> = before_text
        .iter()
        .flat_map(|t| hex_words(t))
        .filter(|w| is_guid(w))
        .collect();

    let r = Runner::new();
    let doc = r
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"),
            "blobMap": dir.path().join("blob-map.json")}))
        .await;
    // Desktop's calculation items carry no `ordinal`: numbered by position, as Desktop answers.
    let recorded: Value = serde_json::from_str(
        &fs::read_to_string(gt4.parent().unwrap().join("recordings/acme-tables.json")).unwrap(),
    )
    .unwrap();
    let time_calc = recorded["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "time-calc")
        .unwrap();
    let items = r
        .run(
            "dax.query",
            json!({"docId": doc, "query": "EVALUATE 'Time Calc'"}),
        )
        .await;
    assert_eq!(items["tables"][0]["rows"], time_calc["rows"], "{items}");
    let edits: Value =
        serde_json::from_str(&fs::read_to_string(session.join("edits.json")).unwrap()).unwrap();
    let mut last = Value::Null;
    for step in edits.as_array().unwrap() {
        let mut params = step["params"].clone();
        params["docId"] = json!(doc);
        last = r.run(step["id"].as_str().unwrap(), params).await;
    }
    // The last step saves: the files Desktop changed and no other.
    let changed: Vec<String> = after.keys().map(|f| format!("{DEF}/{f}")).collect();
    assert_eq!(sorted(&last["written"]), changed, "{last}");
    assert_eq!(last["deleted"], json!([]), "{last}");

    let deviations: Value =
        serde_json::from_str(&fs::read_to_string(gt4.join("deviations.json")).unwrap()).unwrap();
    let deviations = deviations["deviations"].as_array().unwrap();
    assert!(
        deviations.len() <= 20,
        "ADR-0014 caps the deviation list at 20"
    );
    let mut desktop = before.clone();
    desktop.extend(after);
    for d in deviations.iter().filter(|d| d["session"] == SESSION) {
        assert!(
            desktop.contains_key(d["file"].as_str().unwrap()),
            "deviation for a file Desktop did not save: {d}"
        );
    }
    let saved = files(&def);
    assert_eq!(
        saved.keys().collect::<Vec<_>>(),
        desktop.keys().collect::<Vec<_>>()
    );
    for (file, bytes) in &desktop {
        let mut expected = new_ids(&text(bytes), &known);
        let eol = if expected.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        for d in deviations
            .iter()
            .filter(|d| d["session"] == SESSION && d["file"] == file.as_str())
        {
            let lines = |key: &str| -> String {
                d[key]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|l| format!("{}{eol}", l.as_str().unwrap()))
                    .collect()
            };
            let (from, to) = (lines("desktop"), lines("dashcraft"));
            assert_eq!(
                expected.matches(&from).count(),
                1,
                "deviation no longer applies to {file}: {d}"
            );
            expected = expected.replace(&from, &to);
        }
        let actual = new_ids(&text(&saved[file]), &known);
        pretty_assertions::assert_eq!(actual, expected, "{file}");
    }
}

/// M11 acceptance 4: adding each new object kind of M11 and removing it again
/// leaves every file of the Acme Outfitters project byte-identical, saved
/// after each step. (Perspectives, new cultures, synonyms and functions have
/// their own tests in `perspectives.rs`, `translations.rs`, `synonyms.rs`
/// and `functions.rs`.)
#[tokio::test(flavor = "multi_thread")]
async fn acme_files_stay_byte_identical_after_adding_and_removing_each_m11_object() {
    let Some(acme) = fixture(ACME) else {
        return;
    };
    type Steps<'a> = &'a [(&'a str, Value)];
    let cases: &[(&str, Steps, Steps)] = &[
        (
            "calculation group",
            &[(
                "model.calcGroup.create",
                json!({"name": "Scenario",
                "items": [{"name": "Base", "expression": "SELECTEDMEASURE()"}]}),
            )],
            &[("model.table.delete", json!({"table": "Scenario"}))],
        ),
        (
            "calculation item",
            &[(
                "model.calcItem.create",
                json!({"table": "Time Calc", "name": "QTD",
                "expression": "CALCULATE(SELECTEDMEASURE(), DATESQTD('Date'[Date]))"}),
            )],
            &[(
                "model.calcItem.delete",
                json!({"table": "Time Calc", "item": "QTD"}),
            )],
        ),
        (
            "field parameter",
            &[(
                "model.fieldParameter.create",
                json!({"name": "Breakdown", "fields": [
                {"table": "Stores", "field": "Region"}, {"table": "Products", "field": "Category"}]}),
            )],
            &[("model.table.delete", json!({"table": "Breakdown"}))],
        ),
        (
            "what-if parameter",
            &[(
                "model.whatIf.create",
                json!({"name": "Discount", "minimum": 0, "maximum": 0.5,
                "increment": 0.05, "default": 0.1, "dataType": "decimal"}),
            )],
            &[("model.table.delete", json!({"table": "Discount"}))],
        ),
        (
            "role",
            &[(
                "security.role.create",
                json!({"name": "Auditor", "description": "Reads all",
                "tablePermissions": [{"table": "Stores", "filterExpression": "Stores[Region] = \"East\""}]}),
            )],
            &[("security.role.delete", json!({"role": "Auditor"}))],
        ),
        (
            "table permission",
            &[(
                "security.role.setTablePermission",
                json!({"role": "Region West", "table": "Products",
                "filterExpression": "Products[Category] <> \"Gift Cards\""}),
            )],
            &[(
                "security.role.setTablePermission",
                json!({"role": "Region West", "table": "Products",
                "filterExpression": null}),
            )],
        ),
        (
            "table object permission",
            &[(
                "security.role.setObjectPermission",
                json!({"role": "Customer Privacy",
                "table": "Web Sessions", "metadataPermission": "none"}),
            )],
            &[(
                "security.role.setObjectPermission",
                json!({"role": "Customer Privacy",
                "table": "Web Sessions", "metadataPermission": "default"}),
            )],
        ),
        (
            "column object permission",
            &[(
                "security.role.setObjectPermission",
                json!({"role": "Customer Privacy",
                "table": "Customers", "columnPermissions": [{"column": "City", "metadataPermission": "none"}]}),
            )],
            &[(
                "security.role.setObjectPermission",
                json!({"role": "Customer Privacy",
                "table": "Customers", "columnPermissions": [{"column": "City", "metadataPermission": "default"}]}),
            )],
        ),
        (
            "translation",
            &[(
                "model.translation.set",
                json!({"culture": "de-DE", "table": "Stores",
                "column": "Region", "caption": "Gebiet"}),
            )],
            &[(
                "model.translation.set",
                json!({"culture": "de-DE", "table": "Stores",
                "column": "Region", "caption": null}),
            )],
        ),
    ];
    let dir = tmp_dir("pbi-ops-save-m11-bytes-");
    copy_dir(&acme, dir.path());
    let before = files(dir.path());
    let r = Runner::new();
    let doc = r
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"), "autoRefresh": false}))
        .await;
    for (kind, add, remove) in cases {
        for (steps, removed) in [(add, false), (remove, true)] {
            for (id, params) in steps.iter() {
                let mut p = params.clone();
                p["docId"] = json!(doc);
                r.try_run(id, p)
                    .await
                    .unwrap_or_else(|e| panic!("{kind}: {id}: {e:?}"));
            }
            r.run("doc.save", json!({"docId": doc})).await;
            let now = files(dir.path());
            if removed {
                assert_eq!(
                    now.keys().collect::<Vec<_>>(),
                    before.keys().collect::<Vec<_>>(),
                    "{kind}"
                );
                for (path, bytes) in &now {
                    assert!(bytes == &before[path], "{kind}: {path} changed");
                }
            } else {
                assert!(now != before, "{kind}: adding saved nothing");
            }
        }
    }
}
