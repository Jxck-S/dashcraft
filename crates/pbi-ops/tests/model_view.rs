//! Model view commands through `Registry::execute`: `model.diagram` lists
//! the layouts, `model.diagram.update` edits them as undoable steps that
//! `doc.save` writes to `diagramLayout.json` (and nothing else), and
//! `model.explorer` lists the Model explorer sections.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::fs;
use std::path::Path;

use common::{ACME, Runner, copy_dir, fixture, mini_pbip, tmp_dir};
use pbi_ops::OpErrorCode;
use serde_json::{Value, json};

const LAYOUT: &str = "AcmeOutfitters.SemanticModel/diagramLayout.json";

fn names(v: &Value, key: &str) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x[key].as_str().unwrap().to_owned())
        .collect()
}

fn node<'a>(diagram: &'a Value, layout: &str, table: &str) -> &'a Value {
    diagram["layouts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["name"] == layout)
        .unwrap_or_else(|| panic!("no layout {layout} in {diagram}"))["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["table"] == table)
        .unwrap_or_else(|| panic!("no {table} in {layout}: {diagram}"))
}

async fn update(r: &Runner, doc: &str, operations: Value) -> Result<Value, pbi_ops::OpError> {
    r.try_run(
        "model.diagram.update",
        json!({"docId": doc, "operations": operations}),
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn layouts_are_created_edited_undone_and_saved() {
    let Some(acme) = fixture(ACME) else {
        return;
    };
    let dir = tmp_dir("diagram-");
    copy_dir(&acme, dir.path());
    let pbip = dir.path().join("AcmeOutfitters.pbip");
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;

    let empty = r.run("model.diagram", json!({"docId": doc})).await;
    assert_eq!(
        (
            &empty["exists"],
            &empty["editable"],
            &empty["defaultLayout"],
            &empty["layouts"]
        ),
        (
            &json!(false),
            &json!(true),
            &json!("All tables"),
            &json!([])
        ),
        "{empty}"
    );

    // Placing tables creates the default layout; a card without a position
    // goes to the right of the others.
    let out = update(
        &r,
        &doc,
        json!([{"type": "placeTables", "tables": [
            {"table": "orders", "x": 40, "y": 40},
            {"table": "Customers"}
        ]}]),
    )
    .await
    .unwrap();
    assert_eq!(
        (&out["changed"], &out["dirty"]),
        (&json!(true), &json!(true))
    );
    let diagram = &out["diagram"];
    assert_eq!(names(&diagram["layouts"], "name"), ["All tables"]);
    let orders = node(diagram, "All tables", "Orders");
    assert_eq!(
        (&orders["x"], &orders["y"], &orders["width"]),
        (&json!(40.0), &json!(40.0), &json!(234.0))
    );
    let customers = node(diagram, "All tables", "Customers");
    assert_eq!(
        (&customers["x"], &customers["y"]),
        (&json!(354.0), &json!(40.0))
    );

    // A new layout with Orders and its related tables, renamed.
    let out = update(
        &r,
        &doc,
        json!([
            {"type": "createLayout", "tables": [{"table": "Orders", "x": 0, "y": 0}], "related": true},
            {"type": "renameLayout", "layout": "layout 1", "newName": "Sales"}
        ]),
    )
    .await
    .unwrap();
    let diagram = &out["diagram"];
    assert_eq!(names(&diagram["layouts"], "name"), ["All tables", "Sales"]);
    assert_eq!(diagram["selectedLayout"], "Sales");
    let sales = &diagram["layouts"][1];
    assert_eq!(sales["isDefault"], false);
    assert_eq!(
        names(&sales["nodes"], "table"),
        [
            "Orders",
            "Customers",
            "Products",
            "Stores",
            "Returns",
            "Date"
        ]
    );

    // Refused edits change nothing.
    for (ops, code) in [
        (
            json!([{"type": "createLayout", "name": "sales"}]),
            OpErrorCode::InvalidParams,
        ),
        (
            json!([{"type": "renameLayout", "layout": "All tables", "newName": "X"}]),
            OpErrorCode::InvalidParams,
        ),
        (
            json!([{"type": "deleteLayout", "layout": "All tables"}]),
            OpErrorCode::InvalidParams,
        ),
        (
            json!([{"type": "removeTables", "layout": "All tables", "tables": ["Orders"]}]),
            OpErrorCode::InvalidParams,
        ),
        (
            json!([{"type": "placeTables", "tables": [{"table": "Nope"}]}]),
            OpErrorCode::NotFound,
        ),
        (
            json!([{"type": "placeTables", "layout": "Nope", "tables": [{"table": "Orders"}]}]),
            OpErrorCode::NotFound,
        ),
        (
            json!([{"type": "placeTables", "tables": [{"table": "Orders", "x": 1e300}]}]),
            OpErrorCode::InvalidParams,
        ),
        (json!([]), OpErrorCode::InvalidParams),
    ] {
        let err = update(&r, &doc, ops.clone()).await.unwrap_err();
        assert_eq!(err.code, code, "{ops}: {err:?}");
    }
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(history["revision"], 2, "{history}");

    // Remove a card, undo, redo.
    update(
        &r,
        &doc,
        json!([{"type": "removeTables", "layout": "Sales", "tables": ["Returns"]}]),
    )
    .await
    .unwrap();
    let tables_of_sales = |d: &Value| names(&d["layouts"][1]["nodes"], "table");
    let undone = r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(undone["changed"], true);
    let diagram = r.run("model.diagram", json!({"docId": doc})).await;
    assert!(tables_of_sales(&diagram).contains(&"Returns".to_owned()));
    r.run("doc.redo", json!({"docId": doc})).await;
    let diagram = r.run("model.diagram", json!({"docId": doc})).await;
    assert!(!tables_of_sales(&diagram).contains(&"Returns".to_owned()));

    // A table rename follows into the layouts.
    r.run(
        "model.object.rename",
        json!({"docId": doc, "table": "Customers", "newName": "Clients"}),
    )
    .await;
    let renamed = r.run("model.diagram", json!({"docId": doc})).await;
    assert_eq!(node(&renamed, "All tables", "Clients")["x"], 354.0);
    r.run("doc.undo", json!({"docId": doc})).await;

    // Saving writes the layout file in Power BI Desktop's style.
    let saved = r.run("doc.save", json!({"docId": doc})).await;
    assert!(
        saved["written"]
            .as_array()
            .unwrap()
            .contains(&json!(LAYOUT)),
        "{saved}"
    );
    let text = fs::read_to_string(dir.path().join(LAYOUT)).unwrap();
    assert!(text.contains("\r\n") && !text.ends_with('\n'), "{text}");
    let file: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        (
            &file["version"],
            &file["selectedDiagram"],
            &file["defaultDiagram"]
        ),
        (&json!("1.1.0"), &json!("Sales"), &json!("All tables"))
    );
    let orders = &file["diagrams"][0]["nodes"][0];
    assert_eq!(orders["nodeIndex"], "Orders");
    assert_eq!(
        orders["nodeLineageTag"],
        "f6eb36ee-2aeb-54c2-8434-b9a3773f02ac"
    );
    assert_eq!(orders["location"], json!({"x": 40, "y": 40}));

    // A move writes only the layout file; a reopen shows the saved layouts.
    let diagram = r.run("model.diagram", json!({"docId": doc})).await;
    update(
        &r,
        &doc,
        json!([{"type": "placeTables", "tables": [{"table": "Orders", "y": 96}]}]),
    )
    .await
    .unwrap();
    let saved = r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(saved["written"], json!([LAYOUT]), "{saved}");
    let r2 = Runner::new();
    let doc2 = r2.open(json!({"path": pbip, "autoRefresh": false})).await;
    let reopened = r2.run("model.diagram", json!({"docId": doc2})).await;
    assert_eq!(node(&reopened, "All tables", "Orders")["y"], 96.0);
    assert_eq!(reopened["layouts"][1], diagram["layouts"][1]);
    assert_eq!(reopened["selectedLayout"], "Sales");

    // Deleting the selected layout selects the default one.
    let out = update(
        &r2,
        &doc2,
        json!([{"type": "deleteLayout", "layout": "sales"}]),
    )
    .await
    .unwrap();
    assert_eq!(names(&out["diagram"]["layouts"], "name"), ["All tables"]);
    assert_eq!(out["diagram"]["selectedLayout"], "All tables");
}

/// Layout files that are not JSON, or whose layouts or nodes are not all
/// objects: reading only some of them would drop the rest on the next edit,
/// so the file is read-only and saved byte for byte.
#[tokio::test(flavor = "multi_thread")]
async fn an_unreadable_layout_file_is_kept_and_not_edited() {
    let sources = [
        "{ not json",
        r#"{"version":"1.1.0","diagrams":[{"ordinal":0,"nodes":[{"nodeIndex":"Sales","location":{"x":1,"y":2}}],"name":"All tables"},{"ordinal":1,"nodes":[],"name":"Sales"},"x"]}"#,
        r#"{"version":"1.1.0","diagrams":[{"ordinal":0,"nodes":[{"nodeIndex":"Sales","location":{"x":1,"y":2}},null],"name":"All tables"}]}"#,
    ];
    for source in sources {
        let dir = tmp_dir("diagram-bad-");
        let pbip = mini_pbip(dir.path());
        let layout = dir.path().join("Mini.SemanticModel/diagramLayout.json");
        fs::write(&layout, source).unwrap();
        let r = Runner::new();
        let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
        let diagram = r.run("model.diagram", json!({"docId": doc})).await;
        assert_eq!(
            (&diagram["exists"], &diagram["editable"]),
            (&json!(false), &json!(false)),
            "{source}"
        );
        assert!(diagram["error"].is_string(), "{diagram}");
        for operations in [
            json!([{"type": "placeTables", "tables": [{"table": "Sales"}]}]),
            json!([{"type": "createLayout", "tables": [{"table": "Sales"}]}]),
        ] {
            let err = update(&r, &doc, operations).await.unwrap_err();
            assert_eq!(err.code, OpErrorCode::Unsupported, "{source}: {err:?}");
        }
        r.run(
            "model.object.setDescription",
            json!({"docId": doc, "table": "Sales", "text": "Rows"}),
        )
        .await;
        r.run("doc.save", json!({"docId": doc})).await;
        assert_eq!(
            fs::read(Path::new(&layout)).unwrap(),
            source.as_bytes(),
            "{source}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_model_explorer_lists_desktop_sections() {
    let Some(pbip) = fixture(common::PBIP) else {
        return;
    };
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let out = r.run("model.explorer", json!({"docId": doc})).await;
    let sections = out["sections"].as_array().unwrap();
    assert_eq!(
        names(&out["sections"], "kind"),
        [
            "calculationGroups",
            "cultures",
            "expressions",
            "functions",
            "measures",
            "perspectives",
            "relationships",
            "roles",
            "tables"
        ]
    );
    let section =
        |kind: &str| sections.iter().find(|s| s["kind"] == kind).unwrap()["items"].clone();
    assert_eq!(names(&section("calculationGroups"), "name"), ["Time Calc"]);
    assert!(!names(&section("tables"), "name").contains(&"Time Calc".to_owned()));
    assert_eq!(
        names(&section("roles"), "name"),
        ["Region West", "Store Manager", "Customer Privacy"]
    );
    assert_eq!(names(&section("cultures"), "name"), ["de-DE"]);
    assert_eq!(section("roles")[0]["children"][0]["name"], "Stores");
    let relationships = section("relationships");
    assert_eq!(relationships.as_array().unwrap().len(), 8);
    assert_eq!(
        relationships[0]["name"],
        "Orders[Customer ID] → Customers[Customer ID]"
    );
    assert_eq!(relationships[0]["detail"], "Many to one, both directions");
    assert_eq!(relationships[1]["detail"], "Many to one, single direction");
    assert_eq!(relationships[5]["detail"], "One to one, both directions");
    assert!(
        relationships
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["detail"].as_str().unwrap().ends_with(", inactive"))
    );
    assert_eq!(section("expressions").as_array().unwrap().len(), 3);
    assert!(section("measures").as_array().unwrap().len() >= 30);
    let orders = section("tables")
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "Orders")
        .cloned()
        .unwrap();
    assert!(orders["id"].is_u64());
    assert!(
        orders["children"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["kind"] == "measure")
    );
}
