// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! `merge.file`: the three-way merge by object of one project file through
//! `Registry::execute`: TMDL and PBIR JSON, conflicts, the written result and
//! report, the path policy and the errors.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{Runner, s, tmp_dir};
use pbi_ops::{OpErrorCode, PathPolicy, Registry, Workspace};
use serde_json::{Value, json};

const TABLE: &str = "AcmeOutfitters.SemanticModel/definition/tables/Orders.tmdl";
const PAGES: &str = "Acme Outfitters - Overview.Report/definition/pages/pages.json";

fn orders(measures: &[(&str, &str)]) -> String {
    let mut text =
        String::from("table Orders\n\tlineageTag: 6f1c0a52-0000-4000-8000-000000000001\n");
    for (i, (name, expr)) in measures.iter().enumerate() {
        text.push_str(&format!(
            "\n\tmeasure '{name}' = {expr}\n\t\tlineageTag: 6f1c0a52-0000-4000-8000-00000000010{i}\n"
        ));
    }
    text.push_str(
        "\n\tcolumn Amount\n\t\tdataType: decimal\n\t\tlineageTag: 6f1c0a52-0000-4000-8000-000000000002\n\t\tsummarizeBy: sum\n\t\tsourceColumn: Amount\n",
    );
    text
}

/// Writes the three versions into `dir` and returns their paths.
fn versions(dir: &Path, ext: &str, base: &str, ours: &str, theirs: &str) -> [PathBuf; 3] {
    ["base", "ours", "theirs"]
        .into_iter()
        .zip([base, ours, theirs])
        .map(|(side, text)| {
            let path = dir.join(format!("{side}.{ext}"));
            fs::write(&path, text).unwrap();
            path
        })
        .collect::<Vec<_>>()
        .try_into()
        .unwrap()
}

fn params([base, ours, theirs]: &[PathBuf; 3], path: &str) -> Value {
    json!({"base": s(base), "ours": s(ours), "theirs": s(theirs), "path": path})
}

fn pages(order: &[&str], active: &str) -> String {
    let doc = json!({
        "$schema": "https://developer.microsoft.com/json-schemas/fabric/item/report/definition/pagesMetadata/1.0.0/schema.json",
        "pageOrder": order,
        "activePageName": active,
    });
    format!("{}\n", serde_json::to_string_pretty(&doc).unwrap())
}

#[tokio::test]
async fn a_measure_added_on_each_side_merges_cleanly_inline() {
    let dir = tmp_dir("pbi-ops-merge-");
    let base = orders(&[("Order Count", "COUNTROWS(Orders)")]);
    let ours = orders(&[
        ("Order Count", "COUNTROWS(Orders)"),
        ("Total Sales", "SUM(Orders[Amount])"),
    ]);
    let theirs = base.replace(
        "\n\tcolumn Amount",
        "\n\tmeasure 'Average Sale' = AVERAGE(Orders[Amount])\n\t\tlineageTag: 6f1c0a52-0000-4000-8000-000000000201\n\n\tcolumn Amount",
    );
    let files = versions(dir.path(), "tmdl", &base, &ours, &theirs);
    let before: Vec<_> = fs::read_dir(dir.path()).unwrap().collect();

    let r = Runner::new();
    let v = r.run("merge.file", params(&files, TABLE)).await;
    assert_eq!(v["kind"], "tmdl");
    assert_eq!(v["clean"], true);
    assert_eq!(v["conflicts"], json!([]));
    assert_eq!(v["equalsOurs"], false);
    assert!(v.get("out").is_none() && v.get("report").is_none());
    let text = v["text"].as_str().unwrap();
    // Theirs' addition follows the object it follows in theirs.
    let order: Vec<&str> = ["'Order Count'", "'Average Sale'", "'Total Sales'"]
        .iter()
        .map(|m| {
            assert!(text.contains(&format!("measure {m}")), "{m} in {text}");
            *m
        })
        .collect();
    let at = |m: &str| text.find(&format!("measure {m}")).unwrap();
    assert!(at(order[0]) < at(order[1]) && at(order[1]) < at(order[2]));
    assert!(!text.contains("<<<<<<<"));
    // Nothing written without `out` or `report`.
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), before.len());
    assert_eq!(fs::read_to_string(&files[1]).unwrap(), ours);
}

#[tokio::test]
async fn a_merge_equal_to_ours_returns_ours_bytes() {
    let dir = tmp_dir("pbi-ops-merge-");
    let base = pages(&["a1", "b2"], "a1");
    let ours = pages(&["a1", "b2", "c3"], "a1");
    // Theirs only reformatted: not a change.
    let theirs: Value = serde_json::from_str(&base).unwrap();
    let theirs = serde_json::to_string(&theirs).unwrap();
    let files = versions(dir.path(), "json", &base, &ours, &theirs);
    let v = Runner::new().run("merge.file", params(&files, PAGES)).await;
    assert_eq!(v["kind"], "pbir");
    assert_eq!(v["clean"], true);
    assert_eq!(v["equalsOurs"], true);
    assert_eq!(v["text"], ours);
}

#[tokio::test]
async fn conflicts_keep_ours_and_are_listed() {
    let dir = tmp_dir("pbi-ops-merge-");
    let base = orders(&[("Order Count", "COUNTROWS(Orders)")]);
    let ours = orders(&[("Order Count", "COUNTROWS(Orders) + 0")]);
    let theirs = orders(&[("Order Count", "DISTINCTCOUNT(Orders[OrderID])")]);
    let files = versions(dir.path(), "tmdl", &base, &ours, &theirs);
    let v = Runner::new().run("merge.file", params(&files, TABLE)).await;
    assert_eq!(v["clean"], false);
    assert_eq!(
        v["conflicts"],
        json!([{
            "path": "table Orders / measure 'Order Count'",
            "property": "expression",
            "base": "COUNTROWS(Orders)",
            "ours": "COUNTROWS(Orders) + 0",
            "theirs": "DISTINCTCOUNT(Orders[OrderID])",
        }])
    );
    let text = v["text"].as_str().unwrap();
    assert!(text.contains("<<<<<<< ours") && text.contains(">>>>>>> theirs"));

    // JSON: the conflict keeps ours' value, without markers.
    let files = versions(
        dir.path(),
        "json",
        &pages(&["a1", "b2"], "a1"),
        &pages(&["a1", "b2"], "b2"),
        &pages(&["a1", "b2", "c3"], "c3"),
    );
    let v = Runner::new().run("merge.file", params(&files, PAGES)).await;
    assert_eq!(v["clean"], false);
    assert_eq!(
        v["conflicts"],
        json!([{"path": "", "property": "activePageName", "base": "a1", "ours": "b2", "theirs": "c3"}])
    );
    let merged: Value = serde_json::from_str(v["text"].as_str().unwrap()).unwrap();
    assert_eq!(merged["activePageName"], "b2");
    assert_eq!(merged["pageOrder"], json!(["a1", "b2", "c3"]));
}

#[tokio::test]
async fn as_a_merge_driver_it_writes_over_ours_and_a_report() {
    let dir = tmp_dir("pbi-ops-merge-");
    let files = versions(
        dir.path(),
        "json",
        &pages(&["a1", "b2"], "a1"),
        &pages(&["a1", "b2"], "b2"),
        &pages(&["a1", "b2", "c3"], "c3"),
    );
    let report = dir.path().join("report.json");
    let mut p = params(&files, PAGES);
    p["out"] = json!(s(&files[1]));
    p["report"] = json!(s(&report));
    let r = Runner::new();

    // `ours` exists: replacing it needs `overwrite`.
    let err = r.try_run("merge.file", p.clone()).await.unwrap_err();
    assert_eq!(err.code, OpErrorCode::Io, "{err:?}");
    assert!(!report.exists());

    p["overwrite"] = json!(true);
    let v = r.run("merge.file", p).await;
    assert_eq!(v["clean"], false);
    assert!(v.get("text").is_none());
    assert!(v["out"].as_str().unwrap().ends_with("ours.json"));
    assert!(v["report"].as_str().unwrap().ends_with("report.json"));
    let merged: Value = serde_json::from_str(&fs::read_to_string(&files[1]).unwrap()).unwrap();
    assert_eq!(merged["pageOrder"], json!(["a1", "b2", "c3"]));
    assert_eq!(merged["activePageName"], "b2");
    let report: Value = serde_json::from_str(&fs::read_to_string(&report).unwrap()).unwrap();
    assert_eq!(report["path"], PAGES);
    assert_eq!(report["kind"], "pbir");
    assert_eq!(report["clean"], false);
    assert_eq!(report["ours"], s(&files[1]));
    assert_eq!(report["conflicts"], v["conflicts"]);
}

#[tokio::test]
async fn the_kind_comes_from_path_else_ours() {
    let dir = tmp_dir("pbi-ops-merge-");
    let text = pages(&["a1"], "a1");
    let files = versions(dir.path(), "json", &text, &text, &text);
    let r = Runner::new();

    // `ours.json` alone names no mergeable file.
    let mut p = params(&files, PAGES);
    p.as_object_mut().unwrap().remove("path");
    let err = r.try_run("merge.file", p).await.unwrap_err();
    assert_eq!(err.code, OpErrorCode::Unsupported, "{err:?}");
    assert!(err.message.contains("line by line"), "{}", err.message);

    let err = r
        .try_run("merge.file", params(&files, "data/orders.csv"))
        .await
        .unwrap_err();
    assert_eq!(err.code, OpErrorCode::Unsupported);

    // A JSON file of another name merges as that kind.
    let kind = r
        .try_run("merge.file", params(&files, "model.bim"))
        .await
        .map(|v| v["kind"].clone());
    assert_eq!(kind, Ok(json!("tmsl")));
    // A version that does not parse (sides equal to base are not read).
    let broken = versions(
        dir.path(),
        "tmdl",
        "table A\n",
        "table B\n",
        "table 'unterminated\n",
    );
    let err = r
        .try_run("merge.file", params(&broken, TABLE))
        .await
        .unwrap_err();
    assert_eq!(err.code, OpErrorCode::Unsupported, "{err:?}");
}

#[tokio::test]
async fn bad_params_and_unreadable_versions_are_errors() {
    let dir = tmp_dir("pbi-ops-merge-");
    let text = pages(&["a1"], "a1");
    let files = versions(dir.path(), "json", &text, &text, &text);
    let r = Runner::new();

    let mut p = params(&files, PAGES);
    p["out"] = json!("");
    let err = r.try_run("merge.file", p).await.unwrap_err();
    assert_eq!(err.code, OpErrorCode::InvalidParams);

    let mut p = params(&files, PAGES);
    p["strategy"] = json!("ours");
    let err = r.try_run("merge.file", p).await.unwrap_err();
    assert_eq!(err.code, OpErrorCode::InvalidParams);

    let mut p = params(&files, PAGES);
    p["theirs"] = json!(s(&dir.path().join("missing.json")));
    let err = r.try_run("merge.file", p).await.unwrap_err();
    assert_eq!(err.code, OpErrorCode::Io);

    fs::write(&files[2], [0xff, 0xfe, 0x00]).unwrap();
    let err = r
        .try_run("merge.file", params(&files, PAGES))
        .await
        .unwrap_err();
    assert_eq!(err.code, OpErrorCode::InvalidParams);
    assert!(err.message.contains("UTF-8"), "{}", err.message);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_path_policy_applies_to_every_file() {
    let dir = tmp_dir("pbi-ops-merge-");
    let read = dir.path().join("in");
    let write = dir.path().join("out");
    let outside = dir.path().join("secret");
    for d in [&read, &write, &outside] {
        fs::create_dir_all(d).unwrap();
    }
    let text = pages(&["a1"], "a1");
    let files = versions(&read, "json", &text, &text, &text);
    fs::write(outside.join("theirs.json"), &text).unwrap();
    let policy = PathPolicy::restricted([&read], [&write]).unwrap();
    let r = Runner::with(Registry::default_catalog(), Workspace::with_policy(policy));

    let mut p = params(&files, PAGES);
    p["out"] = json!(s(&write.join("merged.json")));
    let v = r.run("merge.file", p).await;
    assert_eq!(v["equalsOurs"], true);
    assert_eq!(fs::read_to_string(write.join("merged.json")).unwrap(), text);

    let mut p = params(&files, PAGES);
    p["theirs"] = json!(s(&outside.join("theirs.json")));
    let err = r.try_run("merge.file", p).await.unwrap_err();
    assert_eq!(err.code, OpErrorCode::PathDenied);

    let mut p = params(&files, PAGES);
    p["report"] = json!(s(&outside.join("report.json")));
    let err = r.try_run("merge.file", p).await.unwrap_err();
    assert_eq!(err.code, OpErrorCode::PathDenied);
    assert!(!outside.join("report.json").exists());
}
