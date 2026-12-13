//! `report.visual.formatCatalog`, `report.visual.setProperty` and
//! `report.visual.resetProperty` through `Registry::execute` (M19 slice 1):
//! typed validation, undo and redo, unknown content kept, saves that write
//! only the changed `objects` / `visualContainerObjects`, and every
//! implemented property of every Acme visual type read back equal after a
//! save and a reopen.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use common::{ACME, Runner, copy_dir, fixture, tmp_dir};
use pbi_ops::OpErrorCode;
use serde_json::{Value, json};

/// `(report, page, visual, visualType)` of every visual of the document.
async fn visuals(r: &Runner, doc: &str) -> Vec<(String, String, String, String)> {
    let mut out = Vec::new();
    let reports = r.run("report.list", json!({"docId": doc})).await;
    for rep in reports["reports"].as_array().unwrap() {
        let report = rep["name"].as_str().unwrap().to_owned();
        let pages = r
            .run("report.pages", json!({"docId": doc, "report": report}))
            .await;
        for pg in pages["pages"].as_array().unwrap() {
            let page = pg["name"].as_str().unwrap().to_owned();
            let vs = r
                .run(
                    "report.visuals",
                    json!({"docId": doc, "report": report, "page": page}),
                )
                .await;
            for v in vs["visuals"].as_array().unwrap() {
                out.push((
                    report.clone(),
                    page.clone(),
                    v["name"].as_str().unwrap().to_owned(),
                    v["visualType"].as_str().unwrap().to_owned(),
                ));
            }
        }
    }
    out
}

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

/// A value different from the property's current and effective values.
fn probe(p: &Value) -> Value {
    let current = p.get("value").or_else(|| p.get("effective")).cloned();
    let pick = |candidates: Vec<Value>| {
        candidates
            .iter()
            .find(|c| Some(*c) != current.as_ref())
            .cloned()
            .unwrap()
    };
    match p["kind"].as_str().unwrap() {
        "bool" => json!(current != Some(json!(true))),
        "number" => {
            let (min, max) = (p["min"].as_f64().unwrap(), p["max"].as_f64().unwrap());
            pick(vec![
                json!(
                    (min + (max - min) * 0.37)
                        .round()
                        .clamp(min, max.min(1000.0))
                ),
                json!(
                    (min + (max - min) * 0.11)
                        .round()
                        .clamp(min, max.min(1000.0))
                ),
            ])
        }
        "integer" => pick(vec![json!(3), json!(1)]),
        "fontSize" => pick(vec![json!(23), json!(9)]),
        "text" => pick(vec![json!("Format probe"), json!("Other probe")]),
        "fontFamily" => pick(vec![json!("Calibri"), json!("Segoe UI Bold")]),
        "enum" => pick(
            p["options"]
                .as_array()
                .unwrap()
                .iter()
                .map(|o| o["value"].clone())
                .collect(),
        ),
        "color" => pick(vec![
            json!("#D10A7E"),
            json!({"themeColor": 3, "percent": -0.25}),
        ]),
        other => panic!("kind {other}"),
    }
}

fn prop<'a>(catalog: &'a Value, id: &str) -> &'a Value {
    catalog["properties"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == id)
        .unwrap_or_else(|| panic!("no property {id}"))
}

fn acme_copy(prefix: &str) -> Option<(tempfile::TempDir, std::path::PathBuf)> {
    let Some(acme) = fixture(ACME) else {
        eprintln!("SKIP: {ACME} missing");
        return None;
    };
    let dir = tmp_dir(prefix);
    copy_dir(&acme, dir.path());
    let pbip = dir.path().join("AcmeOutfitters.pbip");
    Some((dir, pbip))
}

#[tokio::test(flavor = "multi_thread")]
async fn catalog_of_a_visual_type_without_a_document() {
    let r = Runner::new();
    let out = r
        .run(
            "report.visual.formatCatalog",
            json!({"visualType": "clusteredColumnChart"}),
        )
        .await;
    assert_eq!(out["supported"], true);
    let legend = prop(&out, "legend.position");
    assert_eq!(legend["kind"], "enum");
    assert_eq!(legend["tab"], "visual");
    assert_eq!(
        legend["requires"],
        json!({"property": "show", "value": true})
    );
    let border = prop(&out, "border.show");
    assert_eq!(border["scope"], "visualContainerObjects");
    assert_eq!(border["tab"], "general");
    assert_eq!(border["default"], false);
    assert_eq!(prop(&out, "dataPoint.fill")["selector"], "perMeasure");
    assert_eq!(prop(&out, "subTitle.show")["status"], "implemented");
    assert!(out["fonts"].as_array().unwrap().contains(&json!("Calibri")));
    assert_eq!(out["themeColors"][2]["hex"], "#118DFF");
    let slicer = r
        .run(
            "report.visual.formatCatalog",
            json!({"visualType": "slicer"}),
        )
        .await;
    assert_eq!(slicer["supported"], false);
    assert_eq!(slicer["properties"], json!([]));
    let err = r
        .try_run("report.visual.formatCatalog", json!({}))
        .await
        .unwrap_err();
    assert_eq!(err.code, OpErrorCode::InvalidParams);
}

#[tokio::test(flavor = "multi_thread")]
async fn visual_header_formatting_reaches_the_canvas() {
    let Some((_dir, pbip)) = acme_copy("format-header-") else {
        return;
    };
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let (report, page, visual, _) = visuals(&r, &doc)
        .await
        .into_iter()
        .find(|(_, _, _, t)| t == "clusteredColumnChart")
        .unwrap();
    let at = json!({"docId": doc, "report": report, "page": page});
    let header = |page: &Value| {
        page["visuals"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["name"] == visual.as_str())
            .unwrap()["header"]
            .clone()
    };
    let before = r.run("canvas.render", at.clone()).await;
    assert_eq!(header(&before), json!({"show": true}));
    for (property, value) in [
        ("show", json!(false)),
        ("background", json!("#1A2B3C")),
        ("foreground", json!("#D10A7E")),
    ] {
        let mut p = at.clone();
        p.as_object_mut().unwrap().extend(
            json!({"visual": visual, "object": "visualHeader", "property": property, "value": value})
                .as_object()
                .unwrap()
                .clone(),
        );
        r.run("report.visual.setProperty", p).await;
    }
    let after = r.run("canvas.render", at.clone()).await;
    assert_eq!(
        header(&after),
        json!({"show": false, "background": "#1A2B3C", "foreground": "#D10A7E"})
    );
    // Static renders do not draw the header: the SVG is unchanged.
    assert_eq!(after["svg"], before["svg"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn set_reset_undo_redo_and_save_only_the_changed_objects() {
    let Some((dir, pbip)) = acme_copy("format-edit-") else {
        return;
    };
    let before_files = files(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let all = visuals(&r, &doc).await;
    let (report, page, visual, _) = all
        .iter()
        .find(|(_, _, _, t)| t == "clusteredColumnChart")
        .unwrap()
        .clone();
    let at = json!({"docId": doc, "report": report, "page": page, "visual": visual});
    let with = |extra: Value| {
        let mut p = at.clone();
        p.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        p
    };
    let catalog = r.run("report.visual.formatCatalog", at.clone()).await;
    let original_title = prop(&catalog, "title.fontSize")["value"].clone();
    let original_border = prop(&catalog, "border.color")["value"].clone();

    // Typed validation.
    for (params, code) in [
        (
            json!({"object": "title", "property": "nope", "value": 1}),
            OpErrorCode::InvalidParams,
        ),
        (
            json!({"object": "title", "property": "fontSize", "value": "big"}),
            OpErrorCode::InvalidParams,
        ),
        (
            json!({"object": "title", "property": "fontSize", "value": 0}),
            OpErrorCode::InvalidParams,
        ),
        (
            json!({"object": "border", "property": "color", "value": "red"}),
            OpErrorCode::InvalidParams,
        ),
        (
            json!({"object": "legend", "property": "position", "value": "Middle"}),
            OpErrorCode::InvalidParams,
        ),
        (
            json!({"object": "border", "property": "show", "value": true, "selector": {"metadata": "x"}}),
            OpErrorCode::InvalidParams,
        ),
        (
            json!({"object": "dataPoint", "property": "fill", "value": "#112233"}),
            OpErrorCode::InvalidParams,
        ),
    ] {
        let err = r
            .try_run("report.visual.setProperty", with(params.clone()))
            .await
            .unwrap_err();
        assert_eq!(err.code, code, "{params}");
    }

    let set = r
        .run(
            "report.visual.setProperty",
            with(json!({"object": "title", "property": "fontSize", "value": 21})),
        )
        .await;
    assert_eq!(set["changed"], true);
    assert_eq!(set["value"], 21.0);
    assert_eq!(set["id"], "title.fontSize");
    let svg_set = r.run("render.visual", at.clone()).await["svg"].clone();
    r.run(
        "report.visual.setProperty",
        with(json!({"object": "border", "property": "color", "value": {"themeColor": 2, "percent": 0.4}})),
    )
    .await;
    let c = r.run("report.visual.formatCatalog", at.clone()).await;
    assert_eq!(prop(&c, "title.fontSize")["value"], 21.0);
    assert_eq!(
        prop(&c, "border.color")["value"],
        json!({"themeColor": 2, "percent": 0.4})
    );

    // Undo and redo restore the value and the render.
    r.run("doc.undo", json!({"docId": doc})).await;
    let c = r.run("report.visual.formatCatalog", at.clone()).await;
    assert_eq!(prop(&c, "border.color")["value"], original_border);
    assert_eq!(r.run("render.visual", at.clone()).await["svg"], svg_set);
    r.run("doc.undo", json!({"docId": doc})).await;
    let c = r.run("report.visual.formatCatalog", at.clone()).await;
    assert_eq!(prop(&c, "title.fontSize")["value"], original_title);
    let svg_original = r.run("render.visual", at.clone()).await["svg"].clone();
    assert_ne!(svg_original, svg_set, "the title size changes the render");
    r.run("doc.redo", json!({"docId": doc})).await;
    assert_eq!(r.run("render.visual", at.clone()).await["svg"], svg_set);

    // Reset removes the property; undo brings it back.
    let reset = r
        .run(
            "report.visual.resetProperty",
            with(json!({"object": "title", "property": "fontSize"})),
        )
        .await;
    assert!(reset.get("value").is_none());
    let svg_reset = r.run("render.visual", at.clone()).await["svg"].clone();
    assert_ne!(svg_reset, svg_set);
    if original_title.is_null() {
        assert_eq!(svg_reset, svg_original);
    }
    let c = r.run("report.visual.formatCatalog", at.clone()).await;
    assert!(prop(&c, "title.fontSize").get("value").is_none());
    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(r.run("render.visual", at.clone()).await["svg"], svg_set);

    // Per-measure colors.
    let fill = prop(&c, "dataPoint.fill");
    let series = fill["series"].as_array().unwrap();
    assert!(!series.is_empty(), "{fill}");
    let selector = series[0]["selector"].clone();
    r.run(
        "report.visual.setProperty",
        with(json!({"object": "dataPoint", "property": "fill", "value": "#123456", "selector": selector})),
    )
    .await;
    let c = r.run("report.visual.formatCatalog", at.clone()).await;
    assert_eq!(prop(&c, "dataPoint.fill")["series"][0]["value"], "#123456");

    // The save writes only this visual's file, and only its formatting bags change.
    let out = r.run("doc.save", json!({"docId": doc})).await;
    let written: Vec<&str> = out["written"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(written.len(), 1, "{out}");
    assert!(
        written[0].ends_with(&format!("/visuals/{visual}/visual.json")),
        "{out}"
    );
    let after_files = files(dir.path());
    for (path, bytes) in &before_files {
        if path == written[0] {
            continue;
        }
        assert_eq!(after_files.get(path), Some(bytes), "{path} changed");
    }
    let old: Value = serde_json::from_slice(&before_files[written[0]]).unwrap();
    let new: Value = serde_json::from_slice(&after_files[written[0]]).unwrap();
    let strip = |mut v: Value| {
        let vis = v["visual"].as_object_mut().unwrap();
        vis.remove("objects");
        vis.remove("visualContainerObjects");
        v
    };
    assert_eq!(strip(old.clone()), strip(new.clone()));
    // Entries the edit did not address are kept.
    for (object, entries) in old["visual"]["objects"].as_object().into_iter().flatten() {
        if object != "dataPoint" {
            assert_eq!(&new["visual"]["objects"][object], entries, "{object}");
        }
    }
    assert_eq!(
        new["visual"]["visualContainerObjects"]["title"][0]["properties"]["fontSize"],
        json!({"expr": {"Literal": {"Value": "21D"}}})
    );
    let out = r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(out["written"], json!([]), "a second save writes nothing");
}

/// Criterion 2: every implemented property of every visual type on the
/// Acme pages can be set, saved, reopened and read back equal.
#[tokio::test(flavor = "multi_thread")]
async fn every_implemented_property_round_trips_through_save_and_reopen() {
    let Some((_dir, pbip)) = acme_copy("format-roundtrip-") else {
        return;
    };
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let all = visuals(&r, &doc).await;
    let mut by_type: BTreeMap<String, (String, String, String)> = BTreeMap::new();
    for (report, page, visual, vt) in all {
        by_type.entry(vt).or_insert((report, page, visual));
    }
    let mut expected: Vec<(Value, String, Value)> = Vec::new();
    let mut covered = 0usize;
    for (vt, (report, page, visual)) in &by_type {
        let at = json!({"docId": doc, "report": report, "page": page, "visual": visual});
        let catalog = r.run("report.visual.formatCatalog", at.clone()).await;
        if catalog["supported"] != true {
            continue;
        }
        covered += 1;
        for p in catalog["properties"].as_array().unwrap() {
            if p["status"] != "implemented" || p["selector"] != "none" {
                continue;
            }
            let value = probe(p);
            let mut params = at.clone();
            let o = params.as_object_mut().unwrap();
            o.insert("object".into(), p["object"].clone());
            o.insert("property".into(), p["property"].clone());
            o.insert("value".into(), value.clone());
            let out = r
                .try_run("report.visual.setProperty", params)
                .await
                .unwrap_or_else(|e| panic!("{vt} {}: {e:?}", p["id"]));
            let normalized = out["value"].clone();
            expected.push((at.clone(), p["id"].as_str().unwrap().to_owned(), normalized));
        }
    }
    assert!(covered >= 13, "visual types covered: {covered}");
    r.run("doc.save", json!({"docId": doc})).await;

    let fresh = Runner::new();
    let doc2 = fresh
        .open(json!({"path": pbip, "autoRefresh": false}))
        .await;
    let mut catalogs: BTreeMap<String, Value> = BTreeMap::new();
    for (at, id, value) in &expected {
        let mut at = at.clone();
        at["docId"] = json!(doc2);
        let key = at.to_string();
        if !catalogs.contains_key(&key) {
            let c = fresh.run("report.visual.formatCatalog", at.clone()).await;
            catalogs.insert(key.clone(), c);
        }
        let got = &prop(&catalogs[&key], id)["value"];
        assert_eq!(got, value, "{at} {id}");
    }
    assert!(
        expected.len() > 300,
        "{} properties checked",
        expected.len()
    );
}
