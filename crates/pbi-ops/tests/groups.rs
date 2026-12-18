//! Groups and bins (M10.8) through `Registry::execute`: `model.group.create`,
//! `model.group.update` and `model.group.get` on the mini project and the
//! Acme Outfitters example: list groups with and without an Other group,
//! bins by size and by count of numbers and dates, their values after the
//! edit, rename, undo, redo, delete, save and reopen, and the recovery
//! journal of bins by count.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use common::{ACME, BLOB_MAP, PBIP, Runner, fixture, mini_pbip, tmp_dir};
use pbi_ops::recovery::RecoveryStore;
use pbi_ops::{OpErrorCode, Registry, Workspace};
use pbi_session::{SequentialIdentifiers, SessionOptions};
use serde_json::{Value, json};

const SALES_TMDL: &str = "Mini.SemanticModel/definition/tables/Sales.tmdl";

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

async fn scalar(r: &Runner, doc: &str, dax: &str) -> Value {
    let out = r
        .run(
            "dax.query",
            json!({"docId": doc, "query": format!("EVALUATE ROW(\"n\", {dax})")}),
        )
        .await;
    out["tables"][0]["rows"][0][0].clone()
}

/// The rows of `Sales` whose `column` is `value`.
async fn rows_where(r: &Runner, doc: &str, column: &str, value: &str) -> Value {
    scalar(
        r,
        doc,
        &format!("COUNTROWS(FILTER(Sales, Sales[{column}] = {value}))"),
    )
    .await
}

async fn mini() -> (tempfile::TempDir, Runner, String) {
    let dir = tmp_dir("groups-");
    let pbip = mini_pbip(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip})).await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    (dir, r, doc)
}

#[tokio::test]
async fn list_groups_put_values_in_groups_and_the_rest_in_other() {
    let (_dir, r, doc) = mini().await;
    let out = r
        .run(
            "model.group.create",
            json!({"docId": doc, "table": "Sales", "column": "Region",
                "groups": [{"name": "Coast", "values": ["East", "west"]}], "other": "Other"}),
        )
        .await;
    assert_eq!(
        (&out["name"], &out["dataType"], &out["changed"]),
        (&json!("Region (groups)"), &json!("string"), &json!(true)),
        "{out}"
    );
    assert_eq!(
        out["definition"],
        json!({"kind": "list", "sourceColumn": "Region",
            "groups": [{"name": "Coast", "values": ["East", "west"]}], "other": "Other"})
    );
    assert_eq!(
        out["expression"],
        "SWITCH(\n\tTRUE,\n\t'Sales'[Region] IN {\"East\",\n\t\t\"west\"},\n\t\"Coast\",\n\t\"Other\"\n)"
    );
    assert_eq!(out["recalculated"][0]["column"], "Region (groups)", "{out}");
    // Text compares case-insensitively, as in Power BI Desktop.
    assert_eq!(
        rows_where(&r, &doc, "Region (groups)", "\"Coast\"").await,
        json!(40)
    );
    assert_eq!(
        rows_where(&r, &doc, "Region (groups)", "\"Other\"").await,
        json!(20)
    );

    // Without Other the values left out keep their own value.
    let out = r
        .run(
            "model.group.create",
            json!({"docId": doc, "table": "Sales", "column": "Region",
                "groups": [{"name": "Coast", "values": ["East", "West"]}]}),
        )
        .await;
    assert_eq!(out["name"], "Region (groups) 2", "a taken name is numbered");
    assert_eq!(
        rows_where(&r, &doc, "Region (groups) 2", "\"North\"").await,
        json!(20)
    );

    // Numbers too: the rest keep their value as text.
    let out = r
        .run(
            "model.group.create",
            json!({"docId": doc, "table": "Sales", "column": "Amount", "name": "Size",
                "groups": [{"name": "Small", "values": [1, 2, 3]}, {"name": "Blank", "values": [null]}]}),
        )
        .await;
    assert_eq!(out["dataType"], "string");
    assert_eq!(rows_where(&r, &doc, "Size", "\"Small\"").await, json!(3));
    assert_eq!(rows_where(&r, &doc, "Size", "\"42\"").await, json!(1));

    let get = r
        .run(
            "model.group.get",
            json!({"docId": doc, "table": "Sales", "column": "Size"}),
        )
        .await;
    assert_eq!(
        (
            &get["isGroup"],
            &get["sourceColumn"],
            &get["sourceDataType"]
        ),
        (&json!(true), &json!("Amount"), &json!("int64")),
        "{get}"
    );
    assert_eq!(
        get["definition"]["groups"],
        json!([{"name": "Small", "values": [1, 2, 3]}, {"name": "Blank", "values": [null]}])
    );
    assert_eq!(get["values"].as_array().unwrap().len(), 60);
    assert_eq!((&get["min"], &get["max"]), (&json!(1), &json!(60)));

    let plain = r
        .run(
            "model.group.get",
            json!({"docId": doc, "table": "Sales", "column": "Region", "limit": 2}),
        )
        .await;
    assert_eq!(
        (
            &plain["isGroup"],
            &plain["canBin"],
            &plain["values"],
            &plain["truncated"]
        ),
        (
            &json!(false),
            &json!(false),
            &json!(["East", "North"]),
            &json!(true)
        ),
        "{plain}"
    );
    assert!(plain.get("definition").is_none());
}

#[tokio::test]
async fn number_bins_by_size_and_by_count() {
    let (_dir, r, doc) = mini().await;
    let out = r
        .run(
            "model.group.create",
            json!({"docId": doc, "table": "Sales", "column": "Amount", "binSize": 10}),
        )
        .await;
    assert_eq!(
        (&out["name"], &out["dataType"]),
        (&json!("Amount (bins)"), &json!("int64")),
        "{out}"
    );
    assert_eq!(
        out["definition"],
        json!({"kind": "bins", "sourceColumn": "Amount", "binSize": 10.0, "unit": "number"})
    );
    assert_eq!(
        out["expression"],
        "IF(\n  ISBLANK('Sales'[Amount]),\n  BLANK(),\n  INT('Sales'[Amount] / 10) * 10\n)"
    );
    assert_eq!(rows_where(&r, &doc, "Amount (bins)", "0").await, json!(9));
    assert_eq!(rows_where(&r, &doc, "Amount (bins)", "10").await, json!(10));
    assert_eq!(rows_where(&r, &doc, "Amount (bins)", "60").await, json!(1));

    // By count: (60 - 1) / 6 rounded up to a whole number for whole numbers.
    let out = r
        .run(
            "model.group.create",
            json!({"docId": doc, "table": "Sales", "column": "Amount", "name": "Six", "binCount": 6}),
        )
        .await;
    assert_eq!(
        out["definition"],
        json!({"kind": "bins", "sourceColumn": "Amount", "binSize": 10.0, "unit": "number", "binCount": 6})
    );
    assert_eq!(rows_where(&r, &doc, "Six", "50").await, json!(10));

    // Fractional sizes give decimal numbers.
    let out = r
        .run(
            "model.group.create",
            json!({"docId": doc, "table": "Sales", "column": "Amount", "name": "Half", "binSize": 2.5}),
        )
        .await;
    assert_eq!(out["dataType"], "double");
    assert_eq!(rows_where(&r, &doc, "Half", "7.5").await, json!(2));

    let get = r
        .run(
            "model.group.get",
            json!({"docId": doc, "table": "Sales", "column": "Amount"}),
        )
        .await;
    assert_eq!(
        (
            &get["canBin"],
            &get["suggestedBinSize"],
            &get["suggestedUnit"]
        ),
        (&json!(true), &json!(6.0), &json!("number")),
        "{get}"
    );
}

#[tokio::test]
async fn groups_refuse_definitions_they_cannot_have() {
    let (_dir, r, doc) = mini().await;
    let cases = [
        (
            json!({"column": "Region", "binSize": 5}),
            "only number and date columns",
        ),
        (
            json!({"column": "Region", "groups": [{"name": "A", "values": ["East"]}, {"name": "B", "values": ["east"]}]}),
            "two groups",
        ),
        (
            json!({"column": "Region", "groups": [{"name": "A", "values": [1]}]}),
            "not a value",
        ),
        (
            json!({"column": "Region", "groups": [{"name": "A", "values": ["East"]}], "binSize": 2}),
            "not binSize",
        ),
        (json!({"column": "Amount", "binSize": 0}), "size"),
        (
            json!({"column": "Amount", "binSize": 1, "unit": "month"}),
            "unit",
        ),
        (json!({"column": "Amount"}), "define the group"),
        (json!({"column": "Amount", "other": "Rest"}), "give groups"),
    ];
    for (params, message) in cases {
        let mut params = params;
        params["docId"] = json!(doc);
        params["table"] = json!("Sales");
        let err = r
            .try_run("model.group.create", params.clone())
            .await
            .unwrap_err();
        assert_eq!(err.code, OpErrorCode::InvalidParams, "{params}: {err:?}");
        assert!(
            err.message.contains(message),
            "{params}: {} lacks {message}",
            err.message
        );
    }
    let err = r
        .try_run(
            "model.group.update",
            json!({"docId": doc, "table": "Sales", "column": "Region", "binSize": 2}),
        )
        .await
        .unwrap_err();
    assert!(err.message.contains("not a group or bin column"), "{err:?}");
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(history["canUndo"], json!(false), "{history}");
}

#[tokio::test]
async fn updates_rename_undo_redo_and_delete() {
    let (_dir, r, doc) = mini().await;
    let created = r
        .run(
            "model.group.create",
            json!({"docId": doc, "table": "Sales", "column": "Amount", "binSize": 10}),
        )
        .await;
    let id = created["columnId"].clone();
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(
        history["undoLabel"], "New group 'Amount (bins)'",
        "{history}"
    );
    r.run(
        "model.measure.create",
        json!({"docId": doc, "table": "Sales", "name": "Top Bin",
            "expression": "MAX(Sales[Amount (bins)])"}),
    )
    .await;

    let out = r
        .run(
            "model.group.update",
            json!({"docId": doc, "columnId": id, "binSize": 25, "name": "Band"}),
        )
        .await;
    assert_eq!(
        (
            &out["columnId"],
            &out["name"],
            &out["definition"]["binSize"]
        ),
        (&id, &json!("Band"), &json!(25.0)),
        "{out}"
    );
    assert_eq!(rows_where(&r, &doc, "Band", "25").await, json!(25));
    assert_eq!(
        scalar(&r, &doc, "[Top Bin]").await,
        json!(50),
        "renamed in DAX"
    );
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(
        history["undoLabel"], "Edit group 'Amount (bins)'",
        "{history}"
    );

    // A rename alone keeps the definition.
    let out = r
        .run(
            "model.group.update",
            json!({"docId": doc, "table": "Sales", "column": "Band", "name": "Amount Band"}),
        )
        .await;
    assert_eq!(out["definition"]["binSize"], json!(25.0));

    r.run("doc.undo", json!({"docId": doc})).await;
    r.run("doc.undo", json!({"docId": doc})).await;
    let get = r
        .run("model.group.get", json!({"docId": doc, "columnId": id}))
        .await;
    assert_eq!(
        (&get["name"], &get["definition"]["binSize"]),
        (&json!("Amount (bins)"), &json!(10.0)),
        "{get}"
    );
    assert_eq!(rows_where(&r, &doc, "Amount (bins)", "10").await, json!(10));
    r.run("doc.redo", json!({"docId": doc})).await;
    assert_eq!(rows_where(&r, &doc, "Band", "25").await, json!(25));

    // A bin becomes a list group and back.
    let out = r
        .run(
            "model.group.update",
            json!({"docId": doc, "columnId": id,
                "groups": [{"name": "Low", "values": [1, 2]}], "other": "High"}),
        )
        .await;
    assert_eq!(out["dataType"], "string");
    assert_eq!(rows_where(&r, &doc, "Band", "\"High\"").await, json!(58));

    r.run("model.column.delete", json!({"docId": doc, "columnId": id}))
        .await;
    let err = r
        .try_run("model.group.get", json!({"docId": doc, "columnId": id}))
        .await
        .unwrap_err();
    assert_eq!(err.code, OpErrorCode::NotFound);
    r.run("doc.undo", json!({"docId": doc})).await;
    let get = r
        .run("model.group.get", json!({"docId": doc, "columnId": id}))
        .await;
    assert_eq!(get["definition"]["other"], "High", "{get}");
}

#[tokio::test]
async fn groups_are_dependents_of_their_source_column() {
    let (_dir, r, doc) = mini().await;
    let pairs = |out: &Value| -> Vec<(String, String, String)> {
        out["dependents"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| {
                let s = |k: &str| d[k].as_str().unwrap().to_owned();
                (s("location"), s("property"), s("kind"))
            })
            .collect()
    };
    let dependent = |name: &str| {
        (
            format!("column 'Sales'[{name}]"),
            "expression".to_owned(),
            "calculatedColumn".to_owned(),
        )
    };
    r.run(
        "model.group.create",
        json!({"docId": doc, "table": "Sales", "column": "Region",
            "groups": [{"name": "Coast", "values": ["East", "West"]}], "other": "Other"}),
    )
    .await;
    let uses = r
        .run(
            "model.dependencies",
            json!({"docId": doc, "table": "Sales", "column": "Region"}),
        )
        .await;
    assert!(
        pairs(&uses).contains(&dependent("Region (groups)")),
        "{uses}"
    );

    // A calculated source column: deleting it lists its group and bins.
    r.run(
        "model.column.create",
        json!({"docId": doc, "table": "Sales", "name": "Net", "expression": "Sales[Amount] * 2"}),
    )
    .await;
    r.run(
        "model.group.create",
        json!({"docId": doc, "table": "Sales", "column": "Net", "binSize": 20}),
    )
    .await;
    r.run(
        "model.group.create",
        json!({"docId": doc, "table": "Sales", "column": "Net",
            "groups": [{"name": "Low", "values": [2, 4]}]}),
    )
    .await;
    let before = r.run("doc.history", json!({"docId": doc})).await;
    let dry = r
        .run(
            "model.column.delete",
            json!({"docId": doc, "table": "Sales", "column": "Net", "dryRun": true}),
        )
        .await;
    let found = pairs(&dry);
    for name in ["Net (bins)", "Net (groups)"] {
        assert!(found.contains(&dependent(name)), "{name}: {dry}");
    }
    assert_eq!(
        (&dry["changed"], &dry["requiresCascade"], &dry["removed"]),
        (&json!(false), &json!(false), &json!([])),
        "{dry}"
    );
    let after = r.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(after["revision"], before["revision"]);

    let deleted = r
        .run(
            "model.column.delete",
            json!({"docId": doc, "table": "Sales", "column": "Net"}),
        )
        .await;
    assert_eq!(deleted["dependents"], dry["dependents"]);
    r.run("doc.undo", json!({"docId": doc})).await;
    let get = r
        .run(
            "model.group.get",
            json!({"docId": doc, "table": "Sales", "column": "Net (bins)"}),
        )
        .await;
    assert_eq!(
        (
            &get["definition"]["sourceColumn"],
            &get["definition"]["binSize"]
        ),
        (&json!("Net"), &json!(20.0)),
        "{get}"
    );
    assert_eq!(rows_where(&r, &doc, "Net (bins)", "20").await, json!(10));
}

#[tokio::test]
async fn groups_save_reopen_and_undo_to_the_original_files() {
    let dir = tmp_dir("groups-save-");
    let pbip = mini_pbip(dir.path());
    let before = files(dir.path());
    let r = Runner::new();
    r.ws.set_open_hook(Some(Arc::new(|o: &mut SessionOptions| {
        o.identifiers = Some(Arc::new(SequentialIdentifiers::new(0x6b)));
    })));
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let list = r
        .run(
            "model.group.create",
            json!({"docId": doc, "table": "Sales", "column": "Region",
                "groups": [{"name": "Coast", "values": ["East", "West"]}], "other": "Other"}),
        )
        .await;
    let bins = r
        .run(
            "model.group.create",
            json!({"docId": doc, "table": "Sales", "column": "Amount",
                "binSize": 20, "binCount": 3}),
        )
        .await;
    let out = r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(out["written"], json!([SALES_TMDL]), "{out}");
    let after = files(dir.path());
    for (path, bytes) in &before {
        if path != SALES_TMDL {
            assert!(after[path] == *bytes, "{path} changed");
        }
    }
    let sales = fs::read_to_string(dir.path().join(SALES_TMDL)).unwrap();
    assert!(
        sales.contains("\t\tisDataTypeInferred\n\n\t\trelatedColumnDetails\n\t\t\tgroupByColumn: Region\n\n\t\textendedProperty GroupingMetadata = {\"version\":0,\"groupedColumns\":[{\"Column\":{\"Expression\":{\"SourceRef\":{\"Entity\":\"Sales\"}},\"Property\":\"Region\"}}]}\n\n\t\tannotation SummarizationSetBy = Automatic\n"),
        "{sales}"
    );
    assert!(
        sales.contains(
            "\t\tannotation GroupingDesignState = {\"Version\":0,\"Sources\":[{\"Name\":\"s\",\"Entity\":\"Sales\"}],\"GroupedColumns\":[{\"Column\":{\"Expression\":{\"SourceRef\":{\"Source\":\"s\"}},\"Property\":\"Amount\"}}],\"BinItem\":{\"Expression\":{\"Discretize\":{\"Expression\":{\"Column\":{\"Expression\":{\"SourceRef\":{\"Source\":\"s\"}},\"Property\":\"Amount\"}},\"Count\":3}}}}\n\n\t\tannotation SummarizationSetBy = Automatic\n"
        ),
        "{sales}"
    );

    let fresh = Runner::new();
    let reopened = fresh.open(json!({"path": pbip})).await;
    for (created, column) in [(&list, "Region (groups)"), (&bins, "Amount (bins)")] {
        let get = fresh
            .run(
                "model.group.get",
                json!({"docId": reopened, "table": "Sales", "column": column}),
            )
            .await;
        assert_eq!(get["definition"], created["definition"], "{column}");
    }
    assert_eq!(
        rows_where(&fresh, &reopened, "Region (groups)", "\"Other\"").await,
        json!(20)
    );
    assert_eq!(
        rows_where(&fresh, &reopened, "Amount (bins)", "40").await,
        json!(20)
    );

    r.run("doc.undo", json!({"docId": doc})).await;
    r.run("doc.undo", json!({"docId": doc})).await;
    r.run("doc.save", json!({"docId": doc})).await;
    assert!(
        files(dir.path()) == before,
        "undone groups save the original"
    );
}

/// The text of the saved TMDL files, to find a table's TMDL after its rename.
fn saved_tmdl(root: &Path) -> String {
    files(root)
        .into_iter()
        .filter(|(path, _)| path.ends_with(".tmdl"))
        .map(|(_, bytes)| String::from_utf8_lossy(&bytes).into_owned())
        .collect::<Vec<_>>()
        .join("\n")
}

#[tokio::test]
async fn groups_follow_renames_of_their_source_column_and_table() {
    let dir = tmp_dir("groups-rename-");
    let pbip = mini_pbip(dir.path());
    let before = files(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip})).await;
    r.run("data.refresh", json!({"docId": doc})).await;
    let list = r
        .run(
            "model.group.create",
            json!({"docId": doc, "table": "Sales", "column": "Region",
                "groups": [{"name": "Coast", "values": ["East", "West"]}], "other": "Other"}),
        )
        .await;
    let bins = r
        .run(
            "model.group.create",
            json!({"docId": doc, "table": "Sales", "column": "Amount",
                "binSize": 20, "binCount": 3}),
        )
        .await;
    let (list_id, bins_id) = (list["columnId"].clone(), bins["columnId"].clone());

    for (column, new_name) in [("Region", "Sales Region"), ("Amount", "Amount USD")] {
        r.run(
            "model.object.rename",
            json!({"docId": doc, "table": "Sales", "column": column, "newName": new_name}),
        )
        .await;
    }
    let get = r
        .run(
            "model.group.get",
            json!({"docId": doc, "columnId": list_id}),
        )
        .await;
    assert_eq!(get["definition"]["sourceColumn"], "Sales Region", "{get}");
    assert_eq!(get["definition"]["groups"], list["definition"]["groups"]);
    let get = r
        .run(
            "model.group.get",
            json!({"docId": doc, "columnId": bins_id}),
        )
        .await;
    assert_eq!(get["definition"]["sourceColumn"], "Amount USD", "{get}");
    assert_eq!(get["definition"]["binCount"], json!(3), "{get}");

    r.run(
        "model.object.rename",
        json!({"docId": doc, "table": "Sales", "newName": "Order Lines"}),
    )
    .await;
    for id in [&list_id, &bins_id] {
        let get = r
            .run("model.group.get", json!({"docId": doc, "columnId": id}))
            .await;
        assert_eq!(get["table"], "Order Lines", "{get}");
    }
    r.run("doc.save", json!({"docId": doc})).await;
    let saved = saved_tmdl(dir.path());
    for expected in [
        "\t\trelatedColumnDetails\n\t\t\tgroupByColumn: 'Sales Region'\n",
        "{\"Column\":{\"Expression\":{\"SourceRef\":{\"Entity\":\"Order Lines\"}},\"Property\":\"Sales Region\"}}",
        "{\"Column\":{\"Expression\":{\"SourceRef\":{\"Entity\":\"Order Lines\"}},\"Property\":\"Amount USD\"}}",
        "annotation GroupingDesignState = {\"Version\":0,\"Sources\":[{\"Name\":\"s\",\"Entity\":\"Order Lines\"}],\"GroupedColumns\":[{\"Column\":{\"Expression\":{\"SourceRef\":{\"Source\":\"s\"}},\"Property\":\"Amount USD\"}}]",
    ] {
        assert!(saved.contains(expected), "{expected} not in {saved}");
    }
    for stale in [
        "groupByColumn: Region",
        "\"Property\":\"Amount\"",
        "\"Entity\":\"Sales\"",
    ] {
        assert!(!saved.contains(stale), "{stale} in {saved}");
    }
    let fresh = Runner::new();
    let reopened = fresh.open(json!({"path": pbip})).await;
    for (column, created) in [("Region (groups)", &list), ("Amount (bins)", &bins)] {
        let get = fresh
            .run(
                "model.group.get",
                json!({"docId": reopened, "table": "Order Lines", "column": column}),
            )
            .await;
        let mut expected = created["definition"].clone();
        expected["sourceColumn"] = get["definition"]["sourceColumn"].clone();
        assert_eq!(get["definition"], expected, "{get}");
    }

    let out = r
        .run(
            "model.group.update",
            json!({"docId": doc, "columnId": list_id,
                "groups": [{"name": "Coast", "values": ["East", "West", "North"]}], "other": "Other"}),
        )
        .await;
    assert_eq!(
        out["expression"],
        "SWITCH(\n\tTRUE,\n\t'Order Lines'[Sales Region] IN {\"East\",\n\t\t\"West\",\n\t\t\"North\"},\n\t\"Coast\",\n\t\"Other\"\n)",
        "{out}"
    );
    let out = r
        .run(
            "model.group.update",
            json!({"docId": doc, "columnId": bins_id, "binSize": 25}),
        )
        .await;
    assert_eq!(out["definition"]["sourceColumn"], "Amount USD", "{out}");
    assert_eq!(
        scalar(
            &r,
            &doc,
            "COUNTROWS(FILTER('Order Lines', 'Order Lines'[Region (groups)] = \"Coast\"))"
        )
        .await,
        json!(60)
    );
    assert_eq!(
        scalar(
            &r,
            &doc,
            "COUNTROWS(FILTER('Order Lines', 'Order Lines'[Amount (bins)] = 25))"
        )
        .await,
        json!(25)
    );

    // Each rename undoes with its metadata: back to the groups as created.
    for _ in 0..5 {
        r.run("doc.undo", json!({"docId": doc})).await;
    }
    for (id, created) in [(&list_id, &list), (&bins_id, &bins)] {
        let get = r
            .run("model.group.get", json!({"docId": doc, "columnId": id}))
            .await;
        assert_eq!(
            (&get["table"], &get["definition"]),
            (&json!("Sales"), &created["definition"]),
            "{get}"
        );
    }
    r.run("doc.undo", json!({"docId": doc})).await;
    r.run("doc.undo", json!({"docId": doc})).await;
    r.run("doc.save", json!({"docId": doc})).await;
    assert!(
        files(dir.path()) == before,
        "undone edits save the original"
    );
}

#[tokio::test]
async fn bins_by_count_replay_their_size_from_the_journal() {
    let dir = tmp_dir("groups-recovery-");
    let pbip = mini_pbip(dir.path());
    let store = dir.path().join("store");
    let runner = || {
        let ws = Workspace::new();
        ws.set_recovery(Some(RecoveryStore::new(&store)));
        Runner::with(Registry::default_catalog(), ws)
    };
    {
        let r = runner();
        let doc = r.open(json!({"path": pbip})).await;
        r.run(
            "model.group.create",
            json!({"docId": doc, "table": "Sales", "column": "Amount", "binCount": 4}),
        )
        .await;
    }
    let r = runner();
    let list = r.run("doc.recovery.list", json!({})).await;
    let id = list["journals"][0]["recoveryId"].clone();
    let journal = RecoveryStore::new(&store)
        .read(id.as_str().unwrap())
        .unwrap();
    let entry = &journal.entries[0];
    assert_eq!(entry.command, "model.group.create");
    assert_eq!(
        (
            &entry.params["binCount"],
            &entry.params["binSize"],
            &entry.params["unit"]
        ),
        (&json!(4), &json!(15.0), &json!("number")),
        "{:?}",
        entry.params
    );
    let restored = r
        .run("doc.recovery.restore", json!({"recoveryId": id}))
        .await;
    let doc = restored["docId"].as_str().unwrap().to_owned();
    let get = r
        .run(
            "model.group.get",
            json!({"docId": doc, "table": "Sales", "column": "Amount (bins)"}),
        )
        .await;
    assert_eq!(
        get["definition"],
        json!({"kind": "bins", "sourceColumn": "Amount", "binSize": 15.0, "unit": "number", "binCount": 4})
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn acme_products_group_by_category_price_and_launch_date() {
    let (Some(pbip), Some(map)) = (fixture(PBIP), fixture(BLOB_MAP)) else {
        eprintln!("SKIP: {ACME} missing");
        return;
    };
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "blobMap": map})).await;
    let products = |dax: &str| format!("COUNTROWS(FILTER(Products, {dax}))");
    let create = |params: Value| {
        let mut params = params;
        params["docId"] = json!(doc);
        params["table"] = json!("Products");
        r.run("model.group.create", params)
    };

    create(json!({"column": "Category", "name": "Outdoor",
        "groups": [{"name": "Trail", "values": ["Camping", "Hiking"]}], "other": "Other"}))
    .await;
    let trail = scalar(&r, &doc, &products("Products[Outdoor] = \"Trail\"")).await;
    assert_eq!(
        trail,
        scalar(
            &r,
            &doc,
            &products("Products[Category] IN {\"Camping\", \"Hiking\"}")
        )
        .await
    );
    assert!(trail.as_i64().unwrap() > 0, "{trail}");
    let other = scalar(&r, &doc, &products("Products[Outdoor] = \"Other\"")).await;
    assert_eq!(
        other.as_i64().unwrap() + trail.as_i64().unwrap(),
        scalar(&r, &doc, "COUNTROWS(Products)")
            .await
            .as_i64()
            .unwrap()
    );

    // List Price runs from 19 to 1289: ten bins of 127.
    let out = create(json!({"column": "List Price", "binCount": 10})).await;
    assert_eq!(out["definition"]["binSize"], json!(127.0), "{out}");
    assert_eq!(
        scalar(
            &r,
            &doc,
            &products(
                "Products[List Price] < Products[List Price (bins)] || Products[List Price] >= Products[List Price (bins)] + 127"
            )
        )
        .await,
        Value::Null
    );

    let out = create(json!({"column": "Launch Date", "name": "Launch Year",
        "binSize": 1, "unit": "year"}))
    .await;
    assert_eq!(out["dataType"], "dateTime");
    assert_eq!(
        scalar(&r, &doc, "MIN(Products[Launch Year])").await,
        json!("2018-01-01T00:00:00")
    );
    assert_eq!(
        scalar(&r, &doc, "COUNTROWS(DISTINCT(Products[Launch Year]))").await,
        json!(6)
    );
    create(json!({"column": "Launch Date", "name": "Launch Quarter",
        "binSize": 3, "unit": "month"}))
    .await;
    assert_eq!(
        scalar(
            &r,
            &doc,
            &products(
                "DAY(Products[Launch Quarter]) <> 1 || NOT MONTH(Products[Launch Quarter]) IN {1, 4, 7, 10} || (YEAR(Products[Launch Date]) * 12 + MONTH(Products[Launch Date])) - (YEAR(Products[Launch Quarter]) * 12 + MONTH(Products[Launch Quarter])) >= 3"
            )
        )
        .await,
        Value::Null
    );

    // Launch dates span 2018-01-18 to 2023-12-30: ten bins of 218 days.
    let out = create(json!({"column": "Launch Date", "binCount": 10})).await;
    assert_eq!(
        (&out["definition"]["binSize"], &out["definition"]["unit"]),
        (&json!(218.0), &json!("day")),
        "{out}"
    );
    assert_eq!(
        scalar(
            &r,
            &doc,
            &products(
                "CONVERT(Products[Launch Date], DOUBLE) - CONVERT(Products[Launch Date (bins)], DOUBLE) >= 218 || Products[Launch Date (bins)] > Products[Launch Date]"
            )
        )
        .await,
        Value::Null
    );

    // The linter accepts the groups' DAX.
    let lint = r
        .run(
            "doc.lint",
            json!({"docId": doc, "disable": ["LINT015", "LINT016"]}),
        )
        .await;
    let dax_findings: Vec<&Value> = lint["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| matches!(f["rule"].as_str(), Some("LINT007" | "LINT008")))
        .collect();
    assert!(dax_findings.is_empty(), "{dax_findings:?}");
}
