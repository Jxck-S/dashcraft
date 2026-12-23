//! Q&A synonyms (M11.8, docs/DESKTOP-PLAN.md): `model.synonyms` and
//! `model.synonyms.set` through `Registry::execute`, the linguistic schema
//! kept in step with renames and deletes, and lossless saves.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{ACME, Runner, copy_dir, fixture, tmp_dir};
use pbi_ops::OpErrorCode;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const DEF: &str = "AcmeOutfitters.SemanticModel/definition";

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

fn assert_same_files(root: &Path, before: &[(PathBuf, Vec<u8>)]) {
    let after = walk(root);
    let rel = |p: &PathBuf| p.strip_prefix(root).unwrap().display().to_string();
    assert_eq!(
        after.iter().map(|(p, _)| rel(p)).collect::<Vec<_>>(),
        before.iter().map(|(p, _)| rel(p)).collect::<Vec<_>>()
    );
    for ((path, bytes), (_, original)) in after.iter().zip(before) {
        assert!(
            bytes == original,
            "{} changed:\n{}",
            rel(path),
            String::from_utf8_lossy(bytes)
        );
    }
}

async fn acme(prefix: &str) -> Option<(tempfile::TempDir, Runner, String)> {
    let acme = fixture(ACME)?;
    let dir = tmp_dir(prefix);
    copy_dir(&acme, dir.path());
    let r = Runner::new();
    let doc = r
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"), "autoRefresh": false}))
        .await;
    Some((dir, r, doc))
}

async fn set(r: &Runner, doc: &str, params: Value) -> Value {
    let mut p = params;
    p["docId"] = json!(doc);
    r.run("model.synonyms.set", p).await
}

/// The synonyms of the entity bound to `table` / `field` in `culture`.
async fn synonyms_of(r: &Runner, doc: &str, culture: &str, table: &str, field: &str) -> Value {
    let out = r
        .run("model.synonyms", json!({"docId": doc, "culture": culture}))
        .await;
    let found = out["cultures"][0]["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| {
            e["table"] == table
                && (field.is_empty() && e.get("field").is_none() || e["field"] == field)
        })
        .cloned();
    found.map_or(json!([]), |e| e["synonyms"].clone())
}

#[tokio::test(flavor = "multi_thread")]
async fn synonyms_are_set_with_undo_and_follow_renames_and_deletes() {
    let Some((dir, r, doc)) = acme("pbi-ops-synonyms-edit-").await else {
        return;
    };
    let out = r.run("model.synonyms", json!({"docId": doc})).await;
    // The example's de-DE culture translates captions and has no synonyms.
    assert_eq!(
        out,
        json!({"defaultCulture": "en-US",
               "cultures": [{"name": "de-DE", "editable": true, "entities": []}]})
    );

    // No culture named: the default culture, created in the same step.
    let out = set(
        &r,
        &doc,
        json!({"table": "stores", "synonyms": [" shops ", "outlets", "Shops", ""]}),
    )
    .await;
    assert_eq!(out["changed"], true, "{out}");
    assert_eq!(out["createdCulture"], true, "{out}");
    assert_eq!(out["synonyms"], json!(["shops", "outlets"]));
    assert_eq!(out["culture"]["name"], "en-US");
    assert_eq!(out["culture"]["editable"], true);
    assert_eq!(
        out["culture"]["entities"],
        json!([{"key": "stores", "kind": "table", "table": "Stores", "state": "Authored",
                "terms": [{"term": "shops", "state": "Authored"},
                          {"term": "outlets", "state": "Authored"}],
                "synonyms": ["shops", "outlets"]}])
    );
    r.run("doc.undo", json!({"docId": doc})).await;
    let cultures = r.run("model.cultures", json!({"docId": doc})).await;
    assert!(
        cultures["cultures"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["name"] != "en-US"),
        "undo removes the culture"
    );
    r.run("doc.redo", json!({"docId": doc})).await;
    assert_eq!(
        synonyms_of(&r, &doc, "en-US", "Stores", "").await,
        json!(["shops", "outlets"])
    );

    // Columns and measures, names matched case-insensitively.
    let out = set(
        &r,
        &doc,
        json!({"culture": "EN-us", "table": "Stores", "column": "region", "synonyms": ["area"]}),
    )
    .await;
    assert!(out.get("createdCulture").is_none(), "{out}");
    set(
        &r,
        &doc,
        json!({"table": "Orders", "measure": "total sales", "synonyms": ["revenue", "turnover"]}),
    )
    .await;
    let out = r
        .run("model.synonyms", json!({"docId": doc, "culture": "en-us"}))
        .await;
    let entities = out["cultures"][0]["entities"].as_array().unwrap();
    assert_eq!(
        entities
            .iter()
            .map(|e| (
                e["key"].as_str().unwrap(),
                e["kind"].as_str().unwrap(),
                e["synonyms"].clone()
            ))
            .collect::<Vec<_>>(),
        vec![
            ("stores", "table", json!(["shops", "outlets"])),
            ("stores.region", "column", json!(["area"])),
            (
                "orders.total_sales",
                "measure",
                json!(["revenue", "turnover"])
            ),
        ]
    );

    // A second set replaces the list; unchanged lists change nothing.
    let out = set(
        &r,
        &doc,
        json!({"table": "Stores", "synonyms": ["outlets", "branches"]}),
    )
    .await;
    assert_eq!(out["synonyms"], json!(["outlets", "branches"]));
    let out = set(
        &r,
        &doc,
        json!({"table": "Stores", "synonyms": ["OUTLETS", "branches"]}),
    )
    .await;
    assert_eq!(out["changed"], false, "{out}");

    // Errors.
    let too_many: Vec<String> = (0..257).map(|i| format!("s{i}")).collect();
    for (params, code) in [
        (
            json!({"culture": "fr-FR", "table": "Stores", "synonyms": ["x"]}),
            OpErrorCode::NotFound,
        ),
        (
            json!({"table": "Nope", "synonyms": ["x"]}),
            OpErrorCode::NotFound,
        ),
        (
            json!({"table": "Stores", "measure": "Nope", "synonyms": ["x"]}),
            OpErrorCode::NotFound,
        ),
        (
            json!({"table": "Orders", "column": "Total Sales", "synonyms": ["x"]}),
            OpErrorCode::NotFound,
        ),
        (
            json!({"table": "Stores", "column": "Region", "measure": "Total Sales", "synonyms": []}),
            OpErrorCode::InvalidParams,
        ),
        (
            json!({"table": " ", "synonyms": []}),
            OpErrorCode::InvalidParams,
        ),
        (
            json!({"table": "Stores", "synonyms": too_many}),
            OpErrorCode::InvalidParams,
        ),
        (
            json!({"table": "Stores", "synonyms": ["x".repeat(513)]}),
            OpErrorCode::InvalidParams,
        ),
    ] {
        let mut p = params.clone();
        p["docId"] = json!(doc);
        let e = r.try_run("model.synonyms.set", p).await.unwrap_err();
        assert_eq!(e.code, code, "{params}: {e:?}");
    }

    // Renames keep the bindings (and the keys); deletes remove them.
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
    assert_eq!(
        synonyms_of(&r, &doc, "en-US", "Sales Orders", "Revenue").await,
        json!(["revenue", "turnover"])
    );
    r.run(
        "model.measure.delete",
        json!({"docId": doc, "table": "Sales Orders", "measure": "Revenue"}),
    )
    .await;
    assert_eq!(
        synonyms_of(&r, &doc, "en-US", "Sales Orders", "Revenue").await,
        json!([])
    );
    for _ in 0..3 {
        r.run("doc.undo", json!({"docId": doc})).await;
    }
    assert_eq!(
        synonyms_of(&r, &doc, "en-US", "Orders", "Total Sales").await,
        json!(["revenue", "turnover"])
    );

    // Saved as JSON linguistic metadata in the culture's file.
    r.run("doc.save", json!({"docId": doc})).await;
    let text = fs::read_to_string(dir.path().join(format!("{DEF}/cultures/en-US.tmdl"))).unwrap();
    assert!(text.starts_with("cultureInfo en-US\n"), "{text}");
    assert!(text.contains("\t\tcontentType: json\n"), "{text}");
    assert!(text.contains("\"outlets\""), "{text}");
    let reopened = Runner::new();
    let again = reopened
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"), "autoRefresh": false}))
        .await;
    assert_eq!(
        reopened
            .run("model.synonyms", json!({"docId": again}))
            .await,
        r.run("model.synonyms", json!({"docId": doc})).await
    );
}

/// Acceptance 4: adding synonyms and removing them again leaves every
/// file of the Acme Outfitters project byte-identical.
#[tokio::test(flavor = "multi_thread")]
async fn acme_files_stay_byte_identical_after_adding_and_removing_synonyms() {
    let Some((dir, r, doc)) = acme("pbi-ops-synonyms-bytes-").await else {
        return;
    };
    let before = walk(dir.path());
    let objects = [
        json!({"table": "Stores"}),
        json!({"table": "Stores", "column": "Region"}),
        json!({"table": "Orders", "measure": "Total Sales"}),
    ];
    for (i, o) in objects.iter().enumerate() {
        let mut p = o.clone();
        p["synonyms"] = json!([format!("word {i}"), "other"]);
        set(&r, &doc, p).await;
    }
    r.run("doc.save", json!({"docId": doc})).await;
    assert!(
        dir.path()
            .join(format!("{DEF}/cultures/en-US.tmdl"))
            .is_file()
    );
    for o in &objects {
        let mut p = o.clone();
        p["synonyms"] = json!([]);
        set(&r, &doc, p).await;
    }
    let out = r
        .run("model.synonyms", json!({"docId": doc, "culture": "en-US"}))
        .await;
    assert_eq!(out["cultures"][0]["entities"], json!([]), "{out}");
    r.run(
        "model.culture.delete",
        json!({"docId": doc, "culture": "en-US"}),
    )
    .await;
    r.run("doc.save", json!({"docId": doc})).await;
    assert_same_files(dir.path(), &before);
}

/// A Desktop-style schema: generated terms, other keys and entities, and
/// the text's formatting are kept; removing a generated term marks it
/// deleted; setting a list back restores the file byte for byte.
#[tokio::test(flavor = "multi_thread")]
async fn desktop_linguistic_schema_is_edited_losslessly() {
    let Some(acme) = fixture(ACME) else {
        return;
    };
    let dir = tmp_dir("pbi-ops-synonyms-desktop-");
    copy_dir(&acme, dir.path());
    let def = dir.path().join(DEF);
    let model_tmdl = def.join("model.tmdl");
    let model_text = fs::read_to_string(&model_tmdl).unwrap();
    fs::write(&model_tmdl, format!("{model_text}ref cultureInfo en-US\n")).unwrap();
    fs::create_dir_all(def.join("cultures")).unwrap();
    let culture = "cultureInfo en-US\n\
\n\
\tlinguisticMetadata =\n\
\t\t\t{\n\
\t\t\t  \"Version\": \"2.0.0\",\n\
\t\t\t  \"Language\": \"en-US\",\n\
\t\t\t  \"DynamicImprovement\": \"HighConfidence\",\n\
\t\t\t  \"Entities\": {\n\
\t\t\t    \"stores\": {\n\
\t\t\t      \"Definition\": {\n\
\t\t\t        \"Binding\": {\n\
\t\t\t          \"ConceptualEntity\": \"Stores\"\n\
\t\t\t        }\n\
\t\t\t      },\n\
\t\t\t      \"State\": \"Generated\",\n\
\t\t\t      \"Terms\": [\n\
\t\t\t        {\n\
\t\t\t          \"store\": {\n\
\t\t\t            \"State\": \"Generated\"\n\
\t\t\t          }\n\
\t\t\t        },\n\
\t\t\t        {\n\
\t\t\t          \"shop\": {\n\
\t\t\t            \"Type\": \"Noun\",\n\
\t\t\t            \"State\": \"Suggested\",\n\
\t\t\t            \"Source\": {\n\
\t\t\t              \"Agent\": \"Thesaurus\"\n\
\t\t\t            },\n\
\t\t\t            \"Weight\": 0.50\n\
\t\t\t          }\n\
\t\t\t        }\n\
\t\t\t      ]\n\
\t\t\t    },\n\
\t\t\t    \"stores.region\": {\n\
\t\t\t      \"Definition\": {\n\
\t\t\t        \"Binding\": {\n\
\t\t\t          \"ConceptualEntity\": \"Stores\",\n\
\t\t\t          \"ConceptualProperty\": \"Region\"\n\
\t\t\t        }\n\
\t\t\t      },\n\
\t\t\t      \"State\": \"Generated\",\n\
\t\t\t      \"Terms\": [\n\
\t\t\t        {\n\
\t\t\t          \"region\": {\n\
\t\t\t            \"State\": \"Generated\"\n\
\t\t\t          }\n\
\t\t\t        }\n\
\t\t\t      ]\n\
\t\t\t    }\n\
\t\t\t  }\n\
\t\t\t}\n\
\t\tcontentType: json\n";
    let culture_path = def.join("cultures/en-US.tmdl");
    fs::write(&culture_path, culture).unwrap();
    let before = walk(dir.path());

    let r = Runner::new();
    let doc = r
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"), "autoRefresh": false}))
        .await;
    let out = r
        .run("model.synonyms", json!({"docId": doc, "culture": "en-US"}))
        .await;
    let stores = &out["cultures"][0]["entities"][0];
    assert_eq!(out["cultures"][0]["version"], "2.0.0");
    assert_eq!(
        stores["terms"],
        json!([{"term": "store", "state": "Generated"},
               {"term": "shop", "state": "Suggested", "weight": 0.5}])
    );
    assert_eq!(stores["synonyms"], json!(["store"]));

    // Accepting the suggestion and removing the generated term.
    let out = set(&r, &doc, json!({"table": "Stores", "synonyms": ["shop"]})).await;
    assert_eq!(out["synonyms"], json!(["shop"]));
    assert_eq!(
        out["culture"]["entities"][0]["terms"],
        json!([{"term": "store", "state": "Deleted"},
               {"term": "shop", "state": "Authored", "weight": 0.5}])
    );
    r.run("doc.save", json!({"docId": doc})).await;
    let text = fs::read_to_string(&culture_path).unwrap();
    assert!(
        text.contains("\t\t\t            \"Weight\": 0.50\n"),
        "{text}"
    );
    assert!(text.contains("\"DynamicImprovement\": \"HighConfidence\""));

    // Undo restores the file byte for byte; so does a new entity removed
    // again.
    r.run("doc.undo", json!({"docId": doc})).await;
    set(
        &r,
        &doc,
        json!({"table": "Orders", "measure": "Total Sales", "synonyms": ["revenue"]}),
    )
    .await;
    set(
        &r,
        &doc,
        json!({"table": "Orders", "measure": "Total Sales", "synonyms": []}),
    )
    .await;
    r.run("doc.save", json!({"docId": doc})).await;
    assert_same_files(dir.path(), &before);

    // Deleting the table removes its entities and those of its columns.
    r.run(
        "model.table.delete",
        json!({"docId": doc, "table": "Stores"}),
    )
    .await;
    let out = r
        .run("model.synonyms", json!({"docId": doc, "culture": "en-US"}))
        .await;
    assert_eq!(out["cultures"][0]["entities"], json!([]), "{out}");
    r.run("doc.undo", json!({"docId": doc})).await;
    let out = r
        .run("model.synonyms", json!({"docId": doc, "culture": "en-US"}))
        .await;
    assert_eq!(
        out["cultures"][0]["entities"].as_array().unwrap().len(),
        2,
        "{out}"
    );
}

/// Synonyms Desktop generated for a column the model no longer has are
/// cleared by removing the entity and the relationships that refer to it;
/// the culture's other edits accept the leftover; undo restores it.
#[tokio::test(flavor = "multi_thread")]
async fn leftover_synonyms_of_a_missing_column_are_cleared() {
    let Some(acme) = fixture(ACME) else {
        return;
    };
    let dir = tmp_dir("pbi-ops-synonyms-leftover-");
    copy_dir(&acme, dir.path());
    let def = dir.path().join(DEF);
    let model_tmdl = def.join("model.tmdl");
    let model_text = fs::read_to_string(&model_tmdl).unwrap();
    fs::write(&model_tmdl, format!("{model_text}ref cultureInfo en-US\n")).unwrap();
    fs::create_dir_all(def.join("cultures")).unwrap();
    let metadata = r#"{
  "Version": "2.0.0",
  "Language": "en-US",
  "Entities": {
    "stores": {
      "Definition": { "Binding": { "ConceptualEntity": "Stores" } },
      "State": "Generated",
      "Terms": [ { "store": { "State": "Generated" } } ]
    },
    "stores.legacy_code": {
      "Definition": {
        "Binding": { "ConceptualEntity": "Stores", "ConceptualProperty": "Legacy Code" }
      },
      "State": "Generated",
      "Terms": [ { "legacy code": { "State": "Generated" } } ]
    }
  },
  "Relationships": {
    "stores_has_legacy_code": {
      "Binding": { "ConceptualEntity": "Stores" },
      "State": "Generated",
      "Roles": {
        "stores": { "Target": { "Entity": "stores" } },
        "stores.legacy_code": { "Target": { "Entity": "stores.legacy_code" } }
      }
    }
  }
}"#;
    let body: String = metadata.lines().map(|l| format!("\t\t\t{l}\n")).collect();
    let culture_path = def.join("cultures/en-US.tmdl");
    fs::write(
        &culture_path,
        format!("cultureInfo en-US\n\n\tlinguisticMetadata =\n{body}\t\tcontentType: json\n"),
    )
    .unwrap();
    let before = walk(dir.path());

    let r = Runner::new();
    let doc = r
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"), "autoRefresh": false}))
        .await;
    assert_eq!(
        synonyms_of(&r, &doc, "en-US", "Stores", "Legacy Code").await,
        json!(["legacy code"])
    );
    // Editing another object leaves the leftover entity alone.
    set(
        &r,
        &doc,
        json!({"table": "Stores", "synonyms": ["store", "shop"]}),
    )
    .await;
    r.run("doc.undo", json!({"docId": doc})).await;

    // Only clearing is accepted for an object the model does not have.
    let p =
        json!({"docId": doc, "table": "Stores", "column": "Legacy Code", "synonyms": ["old code"]});
    let e = r.try_run("model.synonyms.set", p).await.unwrap_err();
    assert_eq!(e.code, OpErrorCode::NotFound, "{e:?}");

    let out = set(
        &r,
        &doc,
        json!({"table": "Stores", "column": "Legacy Code", "synonyms": []}),
    )
    .await;
    assert_eq!(out["synonyms"], json!([]), "{out}");
    let out = r
        .run("model.synonyms", json!({"docId": doc, "culture": "en-US"}))
        .await;
    let entities = out["cultures"][0]["entities"].as_array().unwrap();
    assert_eq!(entities.len(), 1, "{out}");
    assert_eq!(entities[0]["table"], "Stores");
    r.run("doc.save", json!({"docId": doc})).await;
    let text = fs::read_to_string(&culture_path).unwrap();
    assert!(!text.contains("legacy"), "{text}");
    assert!(!text.contains("Roles"), "{text}");

    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(
        synonyms_of(&r, &doc, "en-US", "Stores", "Legacy Code").await,
        json!(["legacy code"])
    );
    r.run("doc.save", json!({"docId": doc})).await;
    assert_same_files(dir.path(), &before);
}

/// XML linguistic metadata (older models) is read-only.
#[tokio::test(flavor = "multi_thread")]
async fn xml_linguistic_metadata_is_not_editable() {
    let Some(acme) = fixture(ACME) else {
        return;
    };
    let dir = tmp_dir("pbi-ops-synonyms-xml-");
    copy_dir(&acme, dir.path());
    let def = dir.path().join(DEF);
    let model_tmdl = def.join("model.tmdl");
    let model_text = fs::read_to_string(&model_tmdl).unwrap();
    fs::write(&model_tmdl, format!("{model_text}ref cultureInfo en-US\n")).unwrap();
    fs::create_dir_all(def.join("cultures")).unwrap();
    fs::write(
        def.join("cultures/en-US.tmdl"),
        "cultureInfo en-US\n\n\tlinguisticMetadata = <LinguisticSchema Language=\"en-US\" />\n",
    )
    .unwrap();
    let r = Runner::new();
    let doc = r
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"), "autoRefresh": false}))
        .await;
    let out = r
        .run("model.synonyms", json!({"docId": doc, "culture": "en-US"}))
        .await;
    let en_us = out["cultures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "en-US")
        .unwrap();
    assert_eq!(
        en_us,
        &json!({"name": "en-US", "editable": false, "entities": []})
    );
    let e = r
        .try_run(
            "model.synonyms.set",
            json!({"docId": doc, "table": "Stores", "synonyms": ["shops"]}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, OpErrorCode::Unsupported, "{e:?}");
}

/// A template keeps the synonyms (TMSL `linguisticMetadata.content`).
#[tokio::test(flavor = "multi_thread")]
async fn synonyms_survive_a_template() {
    let Some((_dir, r, doc)) = acme("pbi-ops-synonyms-pbit-").await else {
        return;
    };
    set(
        &r,
        &doc,
        json!({"table": "Stores", "column": "Region", "synonyms": ["area", "territory"]}),
    )
    .await;
    let pbit_dir = tmp_dir("pbi-ops-synonyms-pbit-out-");
    let pbit = pbit_dir.path().join("acme.pbit");
    r.run("convert.pbit", json!({"docId": doc, "outPath": pbit}))
        .await;
    let fresh = Runner::new();
    let template = fresh
        .open(json!({"path": pbit, "autoRefresh": false}))
        .await;
    assert_eq!(
        synonyms_of(&fresh, &template, "en-US", "Stores", "Region").await,
        json!(["area", "territory"])
    );
    let out = set(
        &fresh,
        &template,
        json!({"table": "Stores", "column": "Region", "synonyms": ["zone"]}),
    )
    .await;
    assert_eq!(out["synonyms"], json!(["zone"]));
}
