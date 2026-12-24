//! `template.list` and `template.apply` through `Registry::execute`: the
//! built-in report templates (`reference/templates/`) are listed, written
//! byte for byte (each `.platform` with a fresh `logicalId`), open, refresh
//! to the row counts of
//! `reference/templates/expected.json` (decoded from the entered data by
//! `scripts/templates/port_bicraft.py`, independently of DashCraft), evaluate every measure
//! and render every page; the path policy and `overwrite` apply.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use common::{Runner, fixture, reference_root, s, tmp_dir};
use pbi_ops::{OpErrorCode, PathPolicy, Registry, Workspace};
use serde_json::{Value, json};

const IDS: [&str; 13] = [
    "retail",
    "sales-pipeline",
    "marketing-campaigns",
    "finance-pnl",
    "saas-metrics",
    "supply-chain",
    "plant",
    "energy",
    "project-portfolio",
    "support",
    "people-analytics",
    "care",
    "charity",
];

/// Files under `root`, relative with `/`, without the thumbnails.
fn files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let rel = path.strip_prefix(root).unwrap().to_str().unwrap();
                let rel = rel.replace('\\', "/");
                if rel != "thumb.png" {
                    out.insert(rel, fs::read(&path).unwrap());
                }
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn list_returns_the_thirteen_templates_in_gallery_order() {
    let r = Runner::new();
    let v = r.run("template.list", json!({})).await;
    let templates = v["templates"].as_array().unwrap();
    let ids: Vec<&str> = templates
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, IDS);
    assert_eq!(
        v["source"]["commit"],
        "688fe948a6b41111b88e6b553aa31bd065201773"
    );
    for t in templates {
        assert!(!t["pages"].as_array().unwrap().is_empty(), "{t}");
        assert!(t["pbip"].as_str().unwrap().ends_with(".pbip"), "{t}");
        assert_eq!(t["asOf"].as_str().unwrap().len(), 10, "{t}");
        for key in ["name", "description", "categoryName"] {
            assert!(!t[key].as_str().unwrap().is_empty(), "{key}: {t}");
        }
    }

    let finance = r.run("template.list", json!({"category": "Finance"})).await;
    let ids: Vec<&str> = finance["templates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["finance-pnl", "saas-metrics"]);
    let err = r
        .try_run("template.list", json!({"category": "astrology"}))
        .await
        .unwrap_err();
    assert_eq!(err.code, OpErrorCode::InvalidParams);
    assert!(err.message.contains("finance"), "{}", err.message);
}

/// Writes template `id`, checks it is the committed project, opens it,
/// refreshes it, evaluates its measures and renders its pages.
async fn check_template(id: &str) {
    let Some(expected) = fixture("templates/expected.json") else {
        return;
    };
    let expected: Value = serde_json::from_str(&fs::read_to_string(expected).unwrap()).unwrap();
    let expected = &expected[id];
    let dir = tmp_dir(&format!("template-{id}-"));
    let out = dir.path().join(id);
    let r = Runner::new();
    let v = r
        .run(
            "template.apply",
            json!({"id": id, "outDir": s(&out), "open": true}),
        )
        .await;
    let mut written = files(&out);
    let committed = files(&reference_root().join("templates").join(id));
    let mut ids = Vec::new();
    for (rel, data) in written
        .iter_mut()
        .filter(|(rel, _)| rel.ends_with(".platform"))
    {
        let logical_id = |bytes: &[u8]| {
            let v: Value = serde_json::from_slice(bytes).unwrap();
            v["config"]["logicalId"].as_str().unwrap().to_owned()
        };
        let (new, old) = (logical_id(data), logical_id(&committed[rel]));
        assert_ne!(new, old, "{id}: {rel} keeps the committed logicalId");
        assert!(
            new.len() == 36 && [8, 13, 18, 23].iter().all(|&i| new.as_bytes()[i] == b'-'),
            "{id}: {rel}: {new}"
        );
        *data = String::from_utf8(data.clone())
            .unwrap()
            .replace(&new, &old)
            .into_bytes();
        ids.push(new);
    }
    assert_eq!(ids.len(), 2, "{id}: a report and a semantic model");
    assert_ne!(ids[0], ids[1], "{id}: logicalIds are unique");
    assert_eq!(
        written, committed,
        "{id}: the written project differs from reference/templates/{id} (beyond logicalIds)"
    );
    let listed: Vec<&str> = v["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f.as_str().unwrap())
        .collect();
    assert_eq!(
        listed,
        written.keys().map(String::as_str).collect::<Vec<_>>()
    );
    let bytes: usize = written.values().map(Vec::len).sum();
    assert_eq!(v["bytes"], bytes);
    assert!(written.contains_key(v["pbip"].as_str().unwrap()));

    let document = &v["document"];
    assert_eq!(document["format"], "pbip", "{document}");
    assert_eq!(document["diagnostics"]["errors"], 0, "{id}: {document}");
    let doc = document["docId"].as_str().unwrap();

    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{id}: {refresh}");
    let rows: BTreeMap<&str, u64> = refresh["tables"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["name"].as_str().unwrap(), t["rows"].as_u64().unwrap()))
        .collect();
    let want: BTreeMap<&str, u64> = expected["tables"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_u64().unwrap()))
        .collect();
    assert_eq!(rows, want, "{id}: rows per table");

    let measures = r.run("measures.values", json!({"docId": doc})).await;
    let list = measures["measures"].as_array().unwrap();
    assert_eq!(
        list.len() as u64,
        expected["measures"].as_u64().unwrap(),
        "{id}"
    );
    let failed: Vec<String> = list
        .iter()
        .filter(|m| m.get("error").is_some())
        .map(|m| format!("{}[{}]: {}", m["table"], m["name"], m["error"]))
        .collect();
    assert!(
        failed.is_empty(),
        "{id}: measures failed:\n{}",
        failed.join("\n")
    );

    let pages = r.run("report.pages", json!({"docId": doc})).await;
    let pages = pages["pages"].as_array().unwrap();
    assert!(!pages.is_empty(), "{id}");
    for page in pages {
        let name = page["name"].as_str().unwrap();
        let out = r
            .run("render.page", json!({"docId": doc, "page": name}))
            .await;
        let errors: Vec<String> = out["visuals"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v["status"] == "error")
            .map(|v| format!("{} ({}): {}", v["name"], v["visualType"], v["error"]))
            .collect();
        assert!(
            out["ok"] == true && errors.is_empty(),
            "{id}/{}: {}",
            page["displayName"],
            errors.join("\n")
        );
    }
}

macro_rules! template_tests {
    ($($name:ident => $id:literal,)*) => {
        $(
            #[tokio::test(flavor = "multi_thread")]
            async fn $name() {
                check_template($id).await;
            }
        )*
    };
}

template_tests! {
    retail_opens_refreshes_and_renders => "retail",
    sales_pipeline_opens_refreshes_and_renders => "sales-pipeline",
    marketing_campaigns_opens_refreshes_and_renders => "marketing-campaigns",
    finance_pnl_opens_refreshes_and_renders => "finance-pnl",
    saas_metrics_opens_refreshes_and_renders => "saas-metrics",
    supply_chain_opens_refreshes_and_renders => "supply-chain",
    plant_opens_refreshes_and_renders => "plant",
    energy_opens_refreshes_and_renders => "energy",
    project_portfolio_opens_refreshes_and_renders => "project-portfolio",
    support_opens_refreshes_and_renders => "support",
    people_analytics_opens_refreshes_and_renders => "people-analytics",
    care_opens_refreshes_and_renders => "care",
    charity_opens_refreshes_and_renders => "charity",
}

#[tokio::test(flavor = "multi_thread")]
async fn apply_refuses_a_non_empty_folder_without_overwrite() {
    let dir = tmp_dir("template-overwrite-");
    let r = Runner::new();
    let out = dir.path().join("retail");
    fs::create_dir_all(&out).unwrap();
    fs::write(out.join("notes.txt"), "mine").unwrap();
    let err = r
        .try_run("template.apply", json!({"id": "retail", "outDir": s(&out)}))
        .await
        .unwrap_err();
    assert_eq!(err.code, OpErrorCode::Io);
    assert!(err.message.contains("overwrite"), "{}", err.message);
    assert_eq!(fs::read_dir(&out).unwrap().count(), 1, "nothing written");

    let v = r
        .run(
            "template.apply",
            json!({"id": "RETAIL", "outDir": s(&out), "overwrite": true}),
        )
        .await;
    assert_eq!(v["id"], "retail");
    assert!(v.get("document").is_none(), "not opened without `open`");
    assert!(out.join("Retail.pbip").is_file());
    assert_eq!(fs::read_to_string(out.join("notes.txt")).unwrap(), "mine");
}

#[tokio::test(flavor = "multi_thread")]
async fn apply_respects_the_path_policy_and_rejects_unknown_ids() {
    let dir = tmp_dir("template-policy-");
    let write = dir.path().join("out");
    let outside = dir.path().join("elsewhere");
    fs::create_dir_all(&write).unwrap();
    let policy = PathPolicy::restricted([&write], [&write]).unwrap();
    let r = Runner::with(Registry::default_catalog(), Workspace::with_policy(policy));

    let err = r
        .try_run(
            "template.apply",
            json!({"id": "charity", "outDir": s(&outside.join("charity"))}),
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, OpErrorCode::PathDenied);
    assert!(!outside.exists(), "nothing written outside the policy");

    let err = r
        .try_run(
            "template.apply",
            json!({"id": "astrology", "outDir": s(&write.join("x"))}),
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, OpErrorCode::NotFound);
    assert!(err.message.contains("charity"), "{}", err.message);
    assert!(!write.join("x").exists());

    let v = r
        .run(
            "template.apply",
            json!({"id": "charity", "outDir": s(&write.join("charity")), "open": true}),
        )
        .await;
    assert_eq!(v["document"]["format"], "pbip", "{v}");
    assert!(write.join("charity").join("Charity.pbip").is_file());
}
