//! Model settings (M11.10, docs/DESKTOP-PLAN.md): `model.settings.get` and
//! `model.settings.update` through `Registry::execute` on the Acme
//! Outfitters example, and the authoring check of discourage implicit
//! measures.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{ACME, Runner, copy_dir, fixture, tmp_dir};
use pbi_model::Model;
use pbi_ops::OpErrorCode;
use pretty_assertions::assert_eq;
use serde_json::json;

const DATABASE: &str = "AcmeOutfitters.SemanticModel/definition/database.tmdl";
const OVERVIEW: &str = "Acme Outfitters - Overview";

fn model(r: &Runner, doc: &str) -> Model {
    r.ws.get(doc)
        .unwrap()
        .session()
        .document()
        .model
        .clone()
        .unwrap()
}

fn walk(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let bytes = fs::read(&path).unwrap();
                out.push((path, bytes));
            }
        }
    }
    out.sort();
    out
}

async fn open_acme(prefix: &str) -> Option<(tempfile::TempDir, Runner, String)> {
    let acme = fixture(ACME)?;
    let dir = tmp_dir(prefix);
    copy_dir(&acme, dir.path());
    let r = Runner::new();
    let doc = r
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"), "autoRefresh": false}))
        .await;
    Some((dir, r, doc))
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_are_read_and_updated_as_one_undo_step() {
    let Some((_dir, r, doc)) = open_acme("pbi-ops-model-settings-").await else {
        return;
    };
    let before = model(&r, &doc);
    let got = r.run("model.settings.get", json!({"docId": doc})).await;
    assert_eq!(
        (
            &got["discourageImplicitMeasures"],
            &got["hasCalculationGroups"],
            &got["compatibilityLevel"],
            &got["requiredCompatibilityLevel"],
            &got["culture"],
            &got["sourceQueryCulture"],
            &got["autoDateTime"],
        ),
        (
            &json!(true),
            &json!(true),
            &json!(1601),
            &json!(1601),
            &json!("en-US"),
            &json!("en-US"),
            &json!(false),
        ),
        "{got}"
    );
    let features: Vec<&str> = got["compatibilityFeatures"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        features,
        [
            "objectLevelSecurity",
            "calculationGroups",
            "formatStringDefinition"
        ]
    );
    let raisable = got["raisableCompatibilityLevels"].as_array().unwrap();
    assert_eq!(raisable.first(), Some(&json!(1603)), "{got}");
    assert!(raisable.contains(&json!(1702)), "{got}");
    let cultures = got["supportedCultures"].as_array().unwrap();
    assert!(cultures.contains(&json!("de-DE")), "{got}");

    // Several settings at once, culture tags canonicalized, auto date/time
    // delegated to M10.9: one undo step.
    let out = r
        .run(
            "model.settings.update",
            json!({"docId": doc, "compatibilityLevel": 1702, "culture": "de_de",
                   "sourceQueryCulture": "FR-fr", "autoDateTime": true}),
        )
        .await;
    assert_eq!(
        (&out["changed"], &out["dirty"]),
        (&json!(true), &json!(true))
    );
    let s = &out["settings"];
    assert_eq!(
        (
            &s["compatibilityLevel"],
            &s["culture"],
            &s["sourceQueryCulture"],
            &s["autoDateTime"],
            &s["discourageImplicitMeasures"],
        ),
        (
            &json!(1702),
            &json!("de-DE"),
            &json!("fr-FR"),
            &json!(true),
            &json!(true)
        ),
        "{out}"
    );
    assert_eq!(s["raisableCompatibilityLevels"], json!([]), "{out}");
    let auto = r.run("model.autoDateTime.get", json!({"docId": doc})).await;
    assert_eq!(auto["enabled"], true, "{auto}");
    let m = model(&r, &doc);
    assert_eq!(m.compatibility_level(), Some(1702));
    assert_eq!(m.culture.as_deref(), Some("de-DE"));
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(
        history["undoLabel"],
        "Model settings: compatibility level, model culture, source query culture, auto date/time",
        "{history}"
    );

    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(model(&r, &doc), before);

    // Only the given setting changes; setting the current value is no edit.
    let out = r
        .run(
            "model.settings.update",
            json!({"docId": doc, "sourceQueryCulture": "en-GB"}),
        )
        .await;
    assert_eq!(out["changed"], true, "{out}");
    let m = model(&r, &doc);
    assert_eq!(m.source_query_culture.as_deref(), Some("en-GB"));
    assert_eq!(m.culture, before.culture);
    assert_eq!(m.compatibility_level(), before.compatibility_level());
    let same = r
        .run(
            "model.settings.update",
            json!({"docId": doc, "culture": "en-US", "compatibilityLevel": 1601,
                   "discourageImplicitMeasures": true}),
        )
        .await;
    assert_eq!(same["changed"], false, "{same}");
}

#[tokio::test(flavor = "multi_thread")]
async fn invalid_settings_are_refused_without_an_edit() {
    let Some((_dir, r, doc)) = open_acme("pbi-ops-model-settings-bad-").await else {
        return;
    };
    let before = model(&r, &doc);
    for (params, needle) in [
        (json!({"compatibilityLevel": 1600}), "only be raised"),
        (
            json!({"compatibilityLevel": 1650}),
            "unknown compatibility level",
        ),
        (json!({"culture": "xx-YY"}), "unknown culture"),
        (json!({"sourceQueryCulture": "Klingon"}), "unknown culture"),
        (
            json!({"discourageImplicitMeasures": false}),
            "calculation group",
        ),
        (
            json!({"identifiers": ["nope"], "autoDateTime": true}),
            "GUID",
        ),
        // A valid setting next to an invalid one changes nothing either.
        (
            json!({"culture": "de-DE", "compatibilityLevel": 1200}),
            "only be raised",
        ),
    ] {
        let mut params = params;
        params["docId"] = json!(doc);
        let err = r
            .try_run("model.settings.update", params.clone())
            .await
            .unwrap_err();
        assert_eq!(err.code, OpErrorCode::InvalidParams, "{params}");
        assert!(err.message.contains(needle), "{params}: {}", err.message);
    }
    assert_eq!(model(&r, &doc), before);
    let unknown = r
        .try_run(
            "model.settings.update",
            json!({"docId": doc, "defaultSummarization": "sum"}),
        )
        .await
        .unwrap_err();
    assert_eq!(unknown.code, OpErrorCode::InvalidParams);
}

/// The feature check: a model whose features need a higher level than its
/// file states can only be raised to a level that covers them.
#[tokio::test(flavor = "multi_thread")]
async fn raising_the_level_checks_the_models_features() {
    let Some(acme) = fixture(ACME) else {
        return;
    };
    let dir = tmp_dir("pbi-ops-model-settings-level-");
    copy_dir(&acme, dir.path());
    let database = dir.path().join(DATABASE);
    let text = fs::read_to_string(&database).unwrap();
    fs::write(&database, text.replace("1601", "1500")).unwrap();
    let r = Runner::new();
    let doc = r
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"), "autoRefresh": false}))
        .await;
    let got = r.run("model.settings.get", json!({"docId": doc})).await;
    assert_eq!(got["compatibilityLevel"], 1500, "{got}");
    assert_eq!(
        got["raisableCompatibilityLevels"].as_array().unwrap()[0],
        1601,
        "{got}"
    );
    let err = r
        .try_run(
            "model.settings.update",
            json!({"docId": doc, "compatibilityLevel": 1600}),
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, OpErrorCode::InvalidParams);
    assert!(
        err.message.contains("formatStringDefinition") && err.message.contains("1601"),
        "{}",
        err.message
    );
    let out = r
        .run(
            "model.settings.update",
            json!({"docId": doc, "compatibilityLevel": 1601}),
        )
        .await;
    assert_eq!(out["settings"]["compatibilityLevel"], 1601, "{out}");
    r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(
        fs::read_to_string(&database).unwrap(),
        text,
        "only the level is written"
    );
}

/// Every Acme Outfitters file is byte-identical after setting every setting,
/// saving, undoing and saving again.
#[tokio::test(flavor = "multi_thread")]
async fn acme_files_stay_byte_identical_after_set_and_revert() {
    let Some(acme) = fixture(ACME) else {
        return;
    };
    let dir = tmp_dir("pbi-ops-model-settings-bytes-");
    copy_dir(&acme, dir.path());
    let before = walk(dir.path());
    let r = Runner::new();
    let doc = r
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"), "autoRefresh": false}))
        .await;
    r.run(
        "model.settings.update",
        json!({"docId": doc, "compatibilityLevel": 1702, "culture": "de-DE",
               "sourceQueryCulture": "de-DE", "autoDateTime": true}),
    )
    .await;
    r.run("doc.save", json!({"docId": doc})).await;
    let database = fs::read_to_string(dir.path().join(DATABASE)).unwrap();
    assert!(database.contains("compatibilityLevel: 1702"), "{database}");
    let reopened = Runner::new();
    let again = reopened
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"), "autoRefresh": false}))
        .await;
    let got = reopened
        .run("model.settings.get", json!({"docId": again}))
        .await;
    assert_eq!(
        (
            &got["culture"],
            &got["sourceQueryCulture"],
            &got["autoDateTime"]
        ),
        (&json!("de-DE"), &json!("de-DE"), &json!(true)),
        "{got}"
    );

    r.run("doc.undo", json!({"docId": doc})).await;
    r.run("doc.save", json!({"docId": doc})).await;
    let after = walk(dir.path());
    let rel = |p: &PathBuf| p.strip_prefix(dir.path()).unwrap().display().to_string();
    assert_eq!(
        after.iter().map(|(p, _)| rel(p)).collect::<Vec<_>>(),
        before.iter().map(|(p, _)| rel(p)).collect::<Vec<_>>()
    );
    for ((path, bytes), (_, original)) in after.iter().zip(&before) {
        assert!(bytes == original, "{} changed", rel(path));
    }
}

/// With discourage implicit measures on (Acme has it), authoring refuses a
/// column in a well that would summarize it, and keeps columns in grouping
/// wells and measures in value wells.
#[tokio::test(flavor = "multi_thread")]
async fn discouraged_implicit_measures_keep_columns_out_of_value_wells() {
    let Some((_dir, r, doc)) = open_acme("pbi-ops-model-settings-implicit-").await else {
        return;
    };
    let page = r
        .run(
            "report.page.add",
            json!({"docId": doc, "report": OVERVIEW, "displayName": "Implicit"}),
        )
        .await["page"]
        .as_str()
        .unwrap()
        .to_owned();
    for (visual_type, name) in [("clusteredColumnChart", "chart"), ("tableEx", "grid")] {
        r.run(
            "report.visual.add",
            json!({"docId": doc, "report": OVERVIEW, "page": page, "visualType": visual_type,
                   "name": name, "x": 20, "y": 20, "width": 400, "height": 300}),
        )
        .await;
    }
    let add = |visual: &str, role: &str, field: &str| {
        json!({"docId": doc, "report": OVERVIEW, "page": page, "visual": visual,
               "role": role, "field": field})
    };
    let err = r
        .try_run(
            "report.visual.addField",
            add("chart", "Y", "Orders[Quantity]"),
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, OpErrorCode::InvalidParams);
    assert!(
        err.message.contains("discourages implicit measures"),
        "{}",
        err.message
    );
    for (visual, role, field) in [
        ("chart", "Category", "Orders[Status]"),
        ("chart", "Y", "Orders[Total Sales]"),
        ("grid", "Values", "Orders[Quantity]"),
    ] {
        let out = r
            .run("report.visual.addField", add(visual, role, field))
            .await;
        assert_eq!(out["changed"], true, "{out}");
    }
    // Moving the category column into the values well is refused too.
    let err = r
        .try_run(
            "report.visual.moveField",
            json!({"docId": doc, "report": OVERVIEW, "page": page, "visual": "chart",
                   "role": "Category", "index": 0, "toRole": "Y"}),
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, OpErrorCode::InvalidParams, "{}", err.message);
}
