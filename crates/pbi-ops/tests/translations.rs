//! Translations and cultures (M11.7, docs/DESKTOP-PLAN.md): the
//! `model.culture.*` and `model.translation.set` commands and
//! `security.viewAs` with a culture, through `Registry::execute`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{ACME, BLOB_MAP, Runner, copy_dir, expected, fixture, mini_pbip, s, tmp_dir};
use pbi_model::{Model, TranslationKind, TranslationTarget};
use pbi_ops::OpErrorCode;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const DEF: &str = "AcmeOutfitters.SemanticModel/definition";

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

fn caption(m: &Model, culture: &str, target: &TranslationTarget) -> Option<String> {
    m.culture(culture).unwrap().caption(target)
}

fn measure(table: &str, name: &str) -> TranslationTarget {
    TranslationTarget::member(TranslationKind::Measure, table, name)
}

#[tokio::test(flavor = "multi_thread")]
async fn cultures_and_translations_are_edited_with_undo_and_follow_renames() {
    let Some(acme) = fixture(ACME) else {
        return;
    };
    let dir = tmp_dir("pbi-ops-translations-edit-");
    copy_dir(&acme, dir.path());
    // Without the example's de-DE culture: the edits start from none.
    let def = dir.path().join(DEF);
    fs::remove_dir_all(def.join("cultures")).unwrap();
    let model_tmdl = fs::read_to_string(def.join("model.tmdl")).unwrap();
    fs::write(
        def.join("model.tmdl"),
        model_tmdl.replace("\nref cultureInfo de-DE\n", ""),
    )
    .unwrap();
    let r = Runner::new();
    let doc = r
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"), "autoRefresh": false}))
        .await;
    let list = r.run("model.cultures", json!({"docId": doc})).await;
    assert_eq!(list["cultures"], json!([]));
    assert_eq!(list["defaultCulture"], "en-US");
    let objects = list["objects"].as_array().unwrap();
    assert_eq!(
        objects[0],
        json!({"kind": "model", "name": "Model", "hasDisplayFolder": false})
    );
    assert!(objects.contains(
        &json!({"kind": "measure", "table": "Orders", "name": "Total Sales",
                                      "hasDisplayFolder": true})
    ));
    assert!(
        objects
            .iter()
            .any(|o| o["kind"] == "level" && o["hierarchy"] == "Calendar"),
        "{objects:?}"
    );

    // Create: a language tag, not taken (case-insensitive).
    let out = r
        .run(
            "model.culture.create",
            json!({"docId": doc, "name": " pt-PT "}),
        )
        .await;
    assert_eq!(
        (&out["changed"], &out["dirty"]),
        (&json!(true), &json!(true))
    );
    assert_eq!(
        out["culture"],
        json!({"name": "pt-PT", "translations": [], "linguisticMetadata": false})
    );
    for (params, code) in [
        (
            json!({"docId": doc, "name": "PT-pt"}),
            OpErrorCode::InvalidParams,
        ),
        (
            json!({"docId": doc, "name": "Portuguese"}),
            OpErrorCode::InvalidParams,
        ),
        (
            json!({"docId": doc, "name": ""}),
            OpErrorCode::InvalidParams,
        ),
    ] {
        let e = r
            .try_run("model.culture.create", params.clone())
            .await
            .unwrap_err();
        assert_eq!(e.code, code, "{params}: {e:?}");
    }

    // Set translations: names matched case-insensitively and normalized.
    r.run(
        "model.translation.set",
        json!({"docId": doc, "culture": "PT-PT", "caption": "Modelo"}),
    )
    .await;
    r.run(
        "model.translation.set",
        json!({"docId": doc, "culture": "pt-PT", "table": "stores", "caption": "Lojas",
               "description": "As lojas"}),
    )
    .await;
    let out = r
        .run(
            "model.translation.set",
            json!({"docId": doc, "culture": "pt-PT", "table": "Orders", "measure": "total sales",
                   "caption": "Vendas totais", "displayFolder": "Vendas"}),
        )
        .await;
    r.run(
        "model.translation.set",
        json!({"docId": doc, "culture": "pt-PT", "table": "Date", "hierarchy": "Calendar",
               "level": "year", "caption": "Ano"}),
    )
    .await;
    assert_eq!(
        out["culture"]["translations"],
        json!([
            {"kind": "model", "name": "Model", "caption": "Modelo"},
            {"kind": "table", "name": "Stores", "caption": "Lojas", "description": "As lojas"},
            {"kind": "measure", "table": "Orders", "name": "Total Sales",
             "caption": "Vendas totais", "displayFolder": "Vendas"}
        ])
    );
    // A TMDL model gets TMDL's `translations` object.
    let m = model(&r, &doc);
    assert!(
        m.culture("pt-PT")
            .unwrap()
            .extra
            .contains_key("translations")
    );
    let level = m
        .culture("pt-PT")
        .unwrap()
        .translations()
        .into_iter()
        .find(|t| t.target.kind == TranslationKind::Level)
        .unwrap();
    assert_eq!(level.caption.as_deref(), Some("Ano"));

    // Unknown culture or object, bad combinations, nothing to set.
    let bad = [
        (
            json!({"docId": doc, "culture": "fr-FR", "caption": "x"}),
            OpErrorCode::NotFound,
        ),
        (
            json!({"docId": doc, "culture": "pt-PT", "table": "Nope", "caption": "x"}),
            OpErrorCode::NotFound,
        ),
        (
            json!({"docId": doc, "culture": "pt-PT", "table": "Orders", "measure": "Nope", "caption": "x"}),
            OpErrorCode::NotFound,
        ),
        (
            json!({"docId": doc, "culture": "pt-PT", "table": "Orders", "measure": "Total Sales",
                   "column": "Order Date", "caption": "x"}),
            OpErrorCode::InvalidParams,
        ),
        (
            json!({"docId": doc, "culture": "pt-PT", "table": "Stores", "displayFolder": "x"}),
            OpErrorCode::InvalidParams,
        ),
        (
            json!({"docId": doc, "culture": "pt-PT", "table": "Stores"}),
            OpErrorCode::InvalidParams,
        ),
        (
            json!({"docId": doc, "culture": "pt-PT", "measure": "Total Sales", "caption": "x"}),
            OpErrorCode::InvalidParams,
        ),
        (
            json!({"docId": doc, "culture": "pt-PT", "table": "Date", "level": "Year", "caption": "x"}),
            OpErrorCode::InvalidParams,
        ),
    ];
    for (params, code) in bad {
        let e = r
            .try_run("model.translation.set", params.clone())
            .await
            .unwrap_err();
        assert_eq!(e.code, code, "{params}: {e:?}");
    }
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(
        history["undoLabel"],
        "Edit translation of level 'Year' of 'Date'[Calendar] (pt-PT)"
    );

    // Renames keep translations in step; a delete drops them; undo restores.
    r.run(
        "model.object.rename",
        json!({"docId": doc, "table": "Orders", "measure": "Total Sales", "newName": "Revenue"}),
    )
    .await;
    r.run(
        "model.object.rename",
        json!({"docId": doc, "table": "Orders", "newName": "Sales Orders"}),
    )
    .await;
    let m = model(&r, &doc);
    assert_eq!(
        caption(&m, "pt-PT", &measure("Sales Orders", "Revenue")).as_deref(),
        Some("Vendas totais")
    );
    assert_eq!(
        caption(&m, "pt-PT", &measure("Orders", "Total Sales")),
        None
    );
    r.run(
        "model.measure.delete",
        json!({"docId": doc, "table": "Sales Orders", "measure": "Revenue"}),
    )
    .await;
    let m = model(&r, &doc);
    assert_eq!(
        caption(&m, "pt-PT", &measure("Sales Orders", "Revenue")),
        None
    );
    for _ in 0..3 {
        r.run("doc.undo", json!({"docId": doc})).await;
    }
    let m = model(&r, &doc);
    assert_eq!(
        caption(&m, "pt-PT", &measure("Orders", "Total Sales")).as_deref(),
        Some("Vendas totais")
    );

    // Clearing every value of an object removes it.
    let out = r
        .run(
            "model.translation.set",
            json!({"docId": doc, "culture": "pt-PT", "table": "Stores", "caption": null,
                   "description": ""}),
        )
        .await;
    assert!(
        !out["culture"]["translations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == "Stores"),
        "{out}"
    );

    // Delete; undo brings it back with its id and translations.
    let before = model(&r, &doc);
    let id = before.culture("pt-PT").unwrap().id;
    let out = r
        .run(
            "model.culture.delete",
            json!({"docId": doc, "culture": "PT-PT"}),
        )
        .await;
    assert!(out.get("culture").is_none(), "{out}");
    assert_eq!(out["changedObjectIds"][0], id.get());
    r.run("doc.undo", json!({"docId": doc})).await;
    let back = model(&r, &doc);
    assert_eq!(
        back.culture("pt-PT").unwrap(),
        before.culture("pt-PT").unwrap()
    );

    // Saved as TMDL in its own file.
    r.run("doc.save", json!({"docId": doc})).await;
    let text = fs::read_to_string(dir.path().join(format!("{DEF}/cultures/pt-PT.tmdl"))).unwrap();
    assert!(text.starts_with("cultureInfo pt-PT\n"), "{text}");
    assert!(text.contains("caption: Vendas totais"), "{text}");
    let reopened = Runner::new();
    let again = reopened
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"), "autoRefresh": false}))
        .await;
    let list = reopened
        .run("model.cultures", json!({"docId": again}))
        .await;
    assert_eq!(
        list["cultures"][0]["translations"],
        r.run("model.cultures", json!({"docId": doc})).await["cultures"][0]["translations"]
    );
}

/// Acceptance 4: adding a culture and removing it again leaves every file
/// of the Acme Outfitters project byte-identical.
#[tokio::test(flavor = "multi_thread")]
async fn acme_files_stay_byte_identical_after_adding_and_removing_a_culture() {
    let Some(acme) = fixture(ACME) else {
        return;
    };
    let dir = tmp_dir("pbi-ops-translations-bytes-");
    copy_dir(&acme, dir.path());
    let before = walk(dir.path());
    let r = Runner::new();
    let doc = r
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"), "autoRefresh": false}))
        .await;
    r.run(
        "model.culture.create",
        json!({"docId": doc, "name": "nl-NL"}),
    )
    .await;
    for params in [
        json!({"table": "Stores", "caption": "Filialen"}),
        json!({"table": "Orders", "measure": "Total Sales", "caption": "Omzet", "displayFolder": "Verkoop"}),
        json!({"table": "Stores", "column": "Region", "caption": "Gebied"}),
    ] {
        let mut p = params.clone();
        p["docId"] = json!(doc);
        p["culture"] = json!("nl-NL");
        r.run("model.translation.set", p).await;
    }
    r.run("doc.save", json!({"docId": doc})).await;
    assert!(
        dir.path()
            .join(format!("{DEF}/cultures/nl-NL.tmdl"))
            .is_file()
    );
    let reopened = Runner::new();
    let again = reopened
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"), "autoRefresh": false}))
        .await;
    let list = reopened
        .run("model.cultures", json!({"docId": again}))
        .await;
    let added = list["cultures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "nl-NL")
        .unwrap();
    assert_eq!(added["translations"].as_array().unwrap().len(), 3, "{list}");

    r.run(
        "model.culture.delete",
        json!({"docId": doc, "culture": "nl-NL"}),
    )
    .await;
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

/// Acceptance 2 (the `culture` case of `expected.json`): the committed
/// `de-DE` culture lists the expected captions, relabels the Executive
/// Summary cards without changing a value, and deleted and recreated
/// through the commands saves byte-identical.
#[tokio::test(flavor = "multi_thread")]
async fn acme_second_culture_relabels_and_is_recreated_byte_identical() {
    let (Some(acme), Some(map), Some(exp)) = (fixture(ACME), fixture(BLOB_MAP), expected()) else {
        return;
    };
    let cul = &exp.0["culture"];
    let name = cul["culture"].as_str().unwrap();
    let dir = tmp_dir("pbi-ops-translations-acme-");
    copy_dir(&acme, dir.path());
    let before = walk(dir.path());
    let r = Runner::new();
    let doc = r
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"),
                     "blobMap": s(&map), "source": "query"}))
        .await;
    let out = r
        .run(
            "security.viewAs",
            json!({"docId": doc, "roles": [], "culture": name}),
        )
        .await;
    assert_eq!(out["viewAs"]["translations"], cul["translations"]);
    for (table, rows) in exp.row_counts() {
        let t = out["tables"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == table)
            .unwrap_or_else(|| panic!("no {table}"));
        assert_eq!(t["rows"], rows, "{table}");
    }
    let rel = &cul["relabelled"];
    let page = r
        .run(
            "render.page",
            json!({"docId": doc, "report": "Overview", "page": rel["page"]}),
        )
        .await;
    let svg = page["svg"].as_str().unwrap();
    for label in rel["labels"].as_array().unwrap() {
        let caption = label["caption"].as_str().unwrap();
        let measure = label["measure"].as_str().unwrap();
        let formatted = label["formatted"].as_str().unwrap();
        // A caption that is wider than its card ends in an ellipsis.
        let shown = svg.contains(&format!(">{caption}<"))
            || svg.split('…').rev().skip(1).any(|part| {
                let cut = part.rsplit('>').next().unwrap();
                cut.chars().count() > 10 && caption.starts_with(cut)
            });
        assert!(shown, "{caption}");
        assert!(!svg.contains(&format!(">{measure}<")), "{measure}");
        assert!(svg.contains(formatted), "{formatted}");
    }

    // Recreated through the commands: every file is byte-identical.
    r.run("security.viewAs", json!({"docId": doc, "roles": []}))
        .await;
    r.run(
        "model.culture.delete",
        json!({"docId": doc, "culture": name}),
    )
    .await;
    r.run("model.culture.create", json!({"docId": doc, "name": name}))
        .await;
    for t in cul["translations"].as_array().unwrap() {
        let mut p = json!({"docId": doc, "culture": name, "caption": t["caption"]});
        match t["kind"].as_str().unwrap() {
            "table" => p["table"] = t["name"].clone(),
            kind => {
                p["table"] = t["table"].clone();
                p[kind] = t["name"].clone();
            }
        }
        r.run("model.translation.set", p).await;
    }
    r.run("doc.save", json!({"docId": doc})).await;
    let after = walk(dir.path());
    let rel = |p: &PathBuf| p.strip_prefix(dir.path()).unwrap().display().to_string();
    assert_eq!(
        after.iter().map(|(p, _)| rel(p)).collect::<Vec<_>>(),
        before.iter().map(|(p, _)| rel(p)).collect::<Vec<_>>()
    );
    for ((path, bytes), (_, original)) in after.iter().zip(&before) {
        assert_eq!(
            String::from_utf8_lossy(bytes),
            String::from_utf8_lossy(original),
            "{}",
            rel(path)
        );
    }
}

/// "View as" a culture lists its captions, restricts nothing, follows a
/// deleted culture and relabels the visuals of renders.
#[tokio::test(flavor = "multi_thread")]
async fn view_as_a_culture_shows_its_captions_and_restricts_nothing() {
    let (Some(acme), Some(map), Some(exp)) = (fixture(ACME), fixture(BLOB_MAP), expected()) else {
        return;
    };
    let dir = tmp_dir("pbi-ops-translations-view-");
    copy_dir(&acme, dir.path());
    let r = Runner::new();
    let doc = r
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"),
                     "blobMap": s(&map), "source": "query"}))
        .await;
    r.run(
        "model.culture.create",
        json!({"docId": doc, "name": "pt-PT"}),
    )
    .await;
    r.run(
        "model.translation.set",
        json!({"docId": doc, "culture": "pt-PT", "table": "Stores", "caption": "Lojas"}),
    )
    .await;
    let e = r
        .try_run(
            "security.viewAs",
            json!({"docId": doc, "roles": [], "culture": "fr-FR"}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, OpErrorCode::NotFound);
    let before = r
        .run("security.viewAs", json!({"docId": doc, "roles": []}))
        .await;
    let out = r
        .run(
            "security.viewAs",
            json!({"docId": doc, "roles": [], "culture": "PT-pt"}),
        )
        .await;
    let view = &out["viewAs"];
    assert_eq!(view["active"], true);
    assert_eq!(view["culture"], "pt-PT");
    assert_eq!(
        view["translations"],
        json!([{"kind": "table", "name": "Stores", "caption": "Lojas"}])
    );
    // Renders are relabelled: the generation moves on.
    assert!(out["generation"].as_u64() > before["generation"].as_u64());
    // Every table keeps all its rows.
    for (name, rows) in exp.row_counts() {
        let t = out["tables"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == name)
            .unwrap_or_else(|| panic!("no {name}"));
        assert_eq!(t["rows"], rows, "{name}");
    }
    // Edits show in the view; deleting the culture stops it.
    let out = r
        .run(
            "model.translation.set",
            json!({"docId": doc, "culture": "pt-PT", "table": "Stores", "caption": "Filiais"}),
        )
        .await;
    assert_eq!(out["viewAs"]["translations"][0]["caption"], "Filiais");
    let out = r
        .run(
            "model.culture.delete",
            json!({"docId": doc, "culture": "pt-PT"}),
        )
        .await;
    assert_eq!(out["viewAs"]["active"], false);
}

#[tokio::test(flavor = "multi_thread")]
async fn renders_label_fields_with_the_view_culture_captions() {
    let dir = tmp_dir("pbi-ops-translations-render-");
    let pbip = mini_pbip(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip})).await;
    r.run(
        "model.culture.create",
        json!({"docId": doc, "name": "pt-PT"}),
    )
    .await;
    for (column, caption) in [
        ("Region", "Regiao"),
        ("Amount", "Valor"),
        ("Item", "Artigo"),
    ] {
        r.run(
            "model.translation.set",
            json!({"docId": doc, "culture": "pt-PT", "table": "Sales", "column": column,
                   "caption": caption}),
        )
        .await;
    }
    let svg = |v: &Value| v["svg"].as_str().unwrap().to_owned();
    let plain = svg(&r.run("canvas.render", json!({"docId": doc})).await);
    assert!(!plain.contains("Regiao"));

    r.run(
        "security.viewAs",
        json!({"docId": doc, "roles": [], "culture": "pt-PT"}),
    )
    .await;
    // The canvas does not reuse the labels it queried before.
    let page = svg(&r.run("canvas.render", json!({"docId": doc})).await);
    assert!(page.contains("Regiao"), "slicer header and axis");
    assert!(page.contains("Sum of Valor"), "aggregated label");
    assert!(page.contains(">1830<"), "the data is unchanged");
    let details = svg(&r
        .run("render.page", json!({"docId": doc, "page": "Details"}))
        .await);
    assert!(details.contains("Artigo") && details.contains("Regiao"));

    // Back to the object names.
    r.run("security.viewAs", json!({"docId": doc, "roles": []}))
        .await;
    let page = svg(&r.run("canvas.render", json!({"docId": doc})).await);
    assert!(!page.contains("Regiao") && page.contains("Region"));
}
