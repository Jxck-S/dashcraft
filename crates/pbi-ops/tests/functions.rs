//! User-defined functions (M11.9, docs/DESKTOP-PLAN.md): the
//! `model.function.*` commands through `Registry::execute`, the functions
//! called from measures, calculated columns and queries, and the Model
//! explorer's Functions section.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{ACME, MINI_TOTAL, Runner, copy_dir, fixture, mini_pbip, tmp_dir};
use pbi_model::Model;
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

/// The first value of `EVALUATE ROW("v", expr)`.
async fn value(r: &Runner, doc: &str, expr: &str) -> Value {
    let out = r
        .run(
            "dax.query",
            json!({"docId": doc, "query": format!("EVALUATE ROW(\"v\", {expr})")}),
        )
        .await;
    out["tables"][0]["rows"][0][0].clone()
}

fn locations(out: &Value) -> Vec<String> {
    out["dependents"]
        .as_array()
        .map(|d| {
            d.iter()
                .map(|d| d["location"].as_str().unwrap().to_owned())
                .collect()
        })
        .unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread")]
async fn functions_are_created_called_changed_and_deleted_with_undo() {
    let dir = tmp_dir("pbi-ops-functions-edit-");
    let pbip = mini_pbip(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");

    let out = r
        .run(
            "model.function.create",
            json!({"docId": doc, "name": "Sales.Net", "expression": "(amount : SCALAR NUMERIC VAL) => amount * 0.5",
                   "description": "Half of an amount"}),
        )
        .await;
    assert_eq!(
        (&out["changed"], &out["dirty"]),
        (&json!(true), &json!(true))
    );
    let id = out["function"]["id"].as_u64().unwrap();
    assert_eq!(
        out["function"],
        json!({"id": id, "name": "Sales.Net",
               "expression": "(amount : SCALAR NUMERIC VAL) => amount * 0.5",
               "description": "Half of an amount",
               "parameters": [{"name": "amount", "typeHint": "SCALAR NUMERIC VAL"}]})
    );
    assert!(out.get("warnings").is_none(), "{out}");
    assert_eq!(model(&r, &doc).function("sales.net").unwrap().id.get(), id);

    // Called from a measure, a calculated column and a query.
    r.run(
        "model.measure.create",
        json!({"docId": doc, "table": "Sales", "name": "Net", "expression": "SALES.NET ( [Total] )"}),
    )
    .await;
    r.run(
        "model.column.create",
        json!({"docId": doc, "table": "Sales", "name": "Half", "expression": "Sales.Net ( Sales[Amount] )"}),
    )
    .await;
    let half = MINI_TOTAL as f64 / 2.0;
    assert_eq!(value(&r, &doc, "[Net]").await.as_f64(), Some(half));
    assert_eq!(
        value(&r, &doc, "SUM ( Sales[Half] )").await.as_f64(),
        Some(half)
    );
    assert_eq!(
        value(&r, &doc, "Sales.Net ( 10 )").await.as_f64(),
        Some(5.0)
    );

    // The Model explorer lists it with its parameters.
    let explorer = r.run("model.explorer", json!({"docId": doc})).await;
    let section = explorer["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["kind"] == "functions")
        .unwrap();
    assert_eq!(
        section["items"],
        json!([{"id": id, "name": "Sales.Net", "kind": "function", "detail": "(amount)"}])
    );

    // A new definition recomputes the column that calls it.
    let out = r
        .run(
            "model.function.update",
            json!({"docId": doc, "function": "sales.net", "expression": "(amount) => amount * 2", "description": null}),
        )
        .await;
    assert_eq!(out["changedObjectIds"], json!([id]));
    assert!(out["function"].get("description").is_none(), "{out}");
    let recalculated: Vec<&str> = out["recalculated"]
        .as_array()
        .unwrap_or_else(|| panic!("{out}"))
        .iter()
        .filter_map(|c| c["column"].as_str())
        .collect();
    assert!(recalculated.contains(&"Half"), "{out}");
    let double = (MINI_TOTAL * 2) as f64;
    assert_eq!(value(&r, &doc, "[Net]").await.as_f64(), Some(double));
    assert_eq!(
        value(&r, &doc, "SUM ( Sales[Half] )").await.as_f64(),
        Some(double)
    );

    // A rename lists the callers of the old name; undo restores it.
    let out = r
        .run(
            "model.function.update",
            json!({"docId": doc, "function": "Sales.Net", "name": "Sales.Double"}),
        )
        .await;
    assert_eq!(out["function"]["name"], "Sales.Double");
    assert_eq!(
        locations(&out),
        ["measure 'Sales'[Net]", "column 'Sales'[Half]"]
    );
    r.run("doc.undo", json!({"docId": doc})).await;
    assert!(model(&r, &doc).function("Sales.Net").is_some());
    // A case-only rename keeps every call working.
    let out = r
        .run(
            "model.function.update",
            json!({"docId": doc, "function": "Sales.Net", "name": "SALES.NET"}),
        )
        .await;
    assert!(out.get("dependents").is_none(), "{out}");
    r.run("doc.undo", json!({"docId": doc})).await;

    // Delete: a dry run lists the callers and changes nothing.
    let dry = r
        .run(
            "model.function.delete",
            json!({"docId": doc, "function": "Sales.Net", "dryRun": true}),
        )
        .await;
    assert_eq!(
        (&dry["changed"], &dry["dryRun"]),
        (&json!(false), &json!(true))
    );
    assert_eq!(
        locations(&dry),
        ["measure 'Sales'[Net]", "column 'Sales'[Half]"]
    );
    assert!(model(&r, &doc).function("Sales.Net").is_some());
    let before = model(&r, &doc).function("Sales.Net").unwrap().clone();
    let out = r
        .run(
            "model.function.delete",
            json!({"docId": doc, "function": "Sales.Net"}),
        )
        .await;
    assert_eq!(out["changed"], true);
    assert!(out.get("function").is_none(), "{out}");
    assert_eq!(locations(&out), locations(&dry));
    assert!(model(&r, &doc).function("Sales.Net").is_none());
    let e = r
        .try_run(
            "dax.query",
            json!({"docId": doc, "query": "EVALUATE ROW(\"v\", [Net])"}),
        )
        .await;
    let e = e.unwrap_err();
    assert!(e.message.to_lowercase().contains("sales.net"), "{e:?}");
    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(model(&r, &doc).function("Sales.Net").unwrap(), &before);
    assert_eq!(value(&r, &doc, "[Net]").await.as_f64(), Some(double));
}

#[tokio::test(flavor = "multi_thread")]
async fn renames_and_deletes_follow_the_dax_in_function_bodies() {
    let dir = tmp_dir("pbi-ops-functions-renames-");
    let pbip = mini_pbip(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    let original = "(n) => [Total] * n + 0 * SUM ( Sales[Amount] )";
    r.run(
        "model.function.create",
        json!({"docId": doc, "name": "Sales.Scaled", "expression": original}),
    )
    .await;
    r.run(
        "model.measure.create",
        json!({"docId": doc, "table": "Sales", "name": "Scaled", "expression": "Sales.Scaled ( 2 )"}),
    )
    .await;
    let double = (MINI_TOTAL * 2) as f64;
    assert_eq!(value(&r, &doc, "[Scaled]").await.as_f64(), Some(double));
    let body = |r: &Runner| {
        model(r, &doc)
            .function("Sales.Scaled")
            .unwrap()
            .expression
            .clone()
    };

    // Renaming a measure, a column and a table rewrites the body, in the same
    // undo step; the dry run shows it.
    let steps = [
        (
            json!({"docId": doc, "table": "Sales", "measure": "Total", "newName": "Gross"}),
            "(n) => [Gross] * n + 0 * SUM ( Sales[Amount] )",
        ),
        (
            json!({"docId": doc, "table": "Sales", "column": "Amount", "newName": "Revenue"}),
            "(n) => [Gross] * n + 0 * SUM ( Sales[Revenue] )",
        ),
        (
            json!({"docId": doc, "table": "Sales", "newName": "Orders"}),
            "(n) => [Gross] * n + 0 * SUM ( Orders[Revenue] )",
        ),
    ];
    for (params, after) in &steps {
        let mut dry = params.clone();
        dry["dryRun"] = json!(true);
        let preview = r.run("model.object.rename", dry).await;
        let rewrite = preview["rewrites"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["location"] == "function 'Sales.Scaled'")
            .unwrap_or_else(|| panic!("{preview}"))
            .clone();
        assert_eq!(rewrite["after"], *after, "{preview}");
        let out = r.run("model.object.rename", params.clone()).await;
        assert_eq!(out["changed"], true, "{out}");
        assert_eq!(body(&r), *after);
    }
    assert_eq!(value(&r, &doc, "[Scaled]").await.as_f64(), Some(double));
    for _ in &steps {
        r.run("doc.undo", json!({"docId": doc})).await;
    }
    assert_eq!(body(&r), original);
    assert_eq!(value(&r, &doc, "[Scaled]").await.as_f64(), Some(double));

    // A measure the function uses lists the function and what calls it.
    let dry = r
        .run(
            "model.measure.delete",
            json!({"docId": doc, "table": "Sales", "measure": "Total", "dryRun": true}),
        )
        .await;
    let found = locations(&dry);
    for expected in ["function 'Sales.Scaled'", "measure 'Sales'[Scaled]"] {
        assert!(found.iter().any(|l| l == expected), "{found:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn function_edits_are_checked() {
    let dir = tmp_dir("pbi-ops-functions-check-");
    let pbip = mini_pbip(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    r.run(
        "model.function.create",
        json!({"docId": doc, "name": "Twice", "expression": "(x) => x * 2"}),
    )
    .await;

    let bad = [
        (
            "model.function.create",
            json!({"docId": doc, "name": "SUM", "expression": "(x) => x"}),
            OpErrorCode::InvalidParams,
        ),
        (
            "model.function.create",
            json!({"docId": doc, "name": " ", "expression": "(x) => x"}),
            OpErrorCode::InvalidParams,
        ),
        (
            "model.function.update",
            json!({"docId": doc, "function": "Nope", "expression": "(x) => x"}),
            OpErrorCode::NotFound,
        ),
        (
            "model.function.delete",
            json!({"docId": doc, "function": "Nope"}),
            OpErrorCode::NotFound,
        ),
        (
            "model.function.update",
            json!({"docId": doc, "function": "Twice", "name": "Filter"}),
            OpErrorCode::InvalidParams,
        ),
    ];
    for (id, params, code) in bad {
        let e = r.try_run(id, params.clone()).await.unwrap_err();
        assert_eq!(e.code, code, "{id} {params}: {e:?}");
    }
    // Refused by the document command: a taken or invalid name, no
    // definition. Nothing changes.
    for params in [
        json!({"docId": doc, "name": "twice", "expression": "(x) => x"}),
        json!({"docId": doc, "name": "1st", "expression": "(x) => x"}),
        json!({"docId": doc, "name": "Empty", "expression": "  "}),
    ] {
        let e = r
            .try_run("model.function.create", params.clone())
            .await
            .unwrap_err();
        assert_ne!(e.code, OpErrorCode::Internal, "{params}: {e:?}");
    }
    assert_eq!(model(&r, &doc).functions.len(), 1);

    // A definition that does not parse is kept with a warning.
    let out = r
        .run(
            "model.function.create",
            json!({"docId": doc, "name": "Broken", "expression": "(x) => x +"}),
        )
        .await;
    assert_eq!(out["changed"], true);
    assert_eq!(out["function"]["parameters"], json!([]));
    let warnings = out["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1, "{out}");
    assert!(
        warnings[0].as_str().unwrap().contains("does not parse"),
        "{out}"
    );
}

/// Acceptance: a function is saved to `functions.tmdl`, reloads typed, and
/// adding then deleting one leaves every file of the Acme Outfitters
/// project byte-identical.
#[tokio::test(flavor = "multi_thread")]
async fn acme_files_stay_byte_identical_after_adding_and_removing_a_function() {
    let Some(acme) = fixture(ACME) else {
        return;
    };
    let dir = tmp_dir("pbi-ops-functions-bytes-");
    copy_dir(&acme, dir.path());
    let before = walk(dir.path());
    let r = Runner::new();
    let doc = r
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"), "autoRefresh": false}))
        .await;
    r.run(
        "model.function.create",
        json!({"docId": doc, "name": "Margin.Pct", "expression": "(sales, cost) => DIVIDE ( sales - cost, sales )",
               "description": "Margin as a share of sales"}),
    )
    .await;
    r.run("doc.save", json!({"docId": doc})).await;
    let text = fs::read_to_string(dir.path().join(format!("{DEF}/functions.tmdl"))).unwrap();
    assert!(
        text.starts_with(
            "/// Margin as a share of sales\nfunction 'Margin.Pct' = (sales, cost) => DIVIDE ( sales - cost, sales )\n"
        ),
        "{text}"
    );
    let reopened = Runner::new();
    let again = reopened
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"), "autoRefresh": false}))
        .await;
    let f = model(&reopened, &again);
    let f = f.function("margin.pct").unwrap();
    assert_eq!(
        (f.name.as_str(), f.description.as_deref()),
        ("Margin.Pct", Some("Margin as a share of sales"))
    );

    r.run(
        "model.function.delete",
        json!({"docId": doc, "function": "Margin.Pct"}),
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
