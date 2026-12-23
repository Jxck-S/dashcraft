//! Perspectives (M11.6, docs/DESKTOP-PLAN.md): the `model.perspective.*`
//! commands and `security.viewAs` with a perspective, through
//! `Registry::execute` on the Acme Outfitters example.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{ACME, BLOB_MAP, Runner, copy_dir, expected, fixture, s, tmp_dir};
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

fn names(out: &Value) -> Vec<String> {
    out["perspectives"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap().to_owned())
        .collect()
}

/// The members a perspective lists for `table`.
fn listed(m: &Model, perspective: &str, table: &str) -> Option<pbi_model::PerspectiveTable> {
    m.perspective(perspective)
        .unwrap()
        .tables()
        .into_iter()
        .find(|t| t.table == table)
}

#[tokio::test(flavor = "multi_thread")]
async fn perspectives_are_created_updated_and_deleted_with_undo() {
    let Some(acme) = fixture(ACME) else {
        return;
    };
    let dir = tmp_dir("pbi-ops-perspectives-edit-");
    copy_dir(&acme, dir.path());
    let r = Runner::new();
    let doc = r
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"), "autoRefresh": false}))
        .await;
    let list = r.run("model.perspectives", json!({"docId": doc})).await;
    assert_eq!(list, json!({"perspectives": []}));

    // The default name, numbered when taken.
    let out = r
        .run("model.perspective.create", json!({"docId": doc}))
        .await;
    assert_eq!(
        (&out["changed"], &out["dirty"]),
        (&json!(true), &json!(true))
    );
    assert_eq!(
        out["perspective"],
        json!({"name": "Perspective", "tables": []})
    );
    let out = r
        .run("model.perspective.create", json!({"docId": doc}))
        .await;
    assert_eq!(out["perspective"]["name"], "Perspective 2");

    // Tables and members are matched case-insensitively and normalized.
    let out = r
        .run(
            "model.perspective.create",
            json!({"docId": doc, "name": "Store sales", "description": "For store managers",
                   "tables": [
                       {"table": "stores", "includeAll": true},
                       {"table": "Orders", "columns": ["order date"],
                        "measures": ["total sales", "Order Count", "TOTAL SALES"]},
                       {"table": "Date", "hierarchies": ["calendar"]}]}),
        )
        .await;
    assert_eq!(
        out["perspective"],
        json!({"name": "Store sales", "description": "For store managers", "tables": [
            {"table": "Stores", "includeAll": true, "columns": [], "measures": [], "hierarchies": []},
            {"table": "Orders", "includeAll": false, "columns": ["Order Date"],
             "measures": ["Total Sales", "Order Count"], "hierarchies": []},
            {"table": "Date", "includeAll": false, "columns": [], "measures": [],
             "hierarchies": ["Calendar"]}]})
    );
    // A TMDL model gets TMDL's `perspectiveTable` children.
    let m = model(&r, &doc);
    assert!(
        m.perspective("Store sales")
            .unwrap()
            .extra
            .contains_key("perspectiveTable")
    );

    // Unknown tables and members, a table listed twice, a taken name.
    let bad = [
        (
            json!({"docId": doc, "tables": [{"table": "Nope"}]}),
            OpErrorCode::NotFound,
        ),
        (
            json!({"docId": doc, "tables": [{"table": "Orders", "measures": ["Nope"]}]}),
            OpErrorCode::NotFound,
        ),
        (
            json!({"docId": doc, "tables": [{"table": "Orders"}, {"table": "ORDERS"}]}),
            OpErrorCode::InvalidParams,
        ),
        (
            json!({"docId": doc, "tables": [{"table": "Orders", "rows": []}]}),
            OpErrorCode::InvalidParams,
        ),
    ];
    for (params, code) in bad {
        let e = r
            .try_run("model.perspective.create", params.clone())
            .await
            .unwrap_err();
        assert_eq!(e.code, code, "{params}: {e:?}");
    }
    let e = r
        .try_run(
            "model.perspective.update",
            json!({"docId": doc, "perspective": "Perspective 2", "name": "store SALES"}),
        )
        .await
        .unwrap_err();
    assert_ne!(e.code, OpErrorCode::Internal, "{}", e.message);
    let e = r
        .try_run(
            "model.perspective.update",
            json!({"docId": doc, "perspective": "Nope", "name": "X"}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, OpErrorCode::NotFound);
    assert_eq!(
        names(&r.run("model.perspectives", json!({"docId": doc})).await),
        ["Perspective", "Perspective 2", "Store sales"]
    );

    // Rename, clear the description and set the membership in one step.
    let out = r
        .run(
            "model.perspective.update",
            json!({"docId": doc, "perspective": "store sales", "name": "Store view",
                   "description": null,
                   "tables": [{"table": "Orders", "measures": ["Total Sales"]},
                              {"table": "Products", "hierarchies": ["Product Hierarchy"]}]}),
        )
        .await;
    assert_eq!(
        out["perspective"],
        json!({"name": "Store view", "tables": [
            {"table": "Orders", "includeAll": false, "columns": [], "measures": ["Total Sales"], "hierarchies": []},
            {"table": "Products", "includeAll": false, "columns": [], "measures": [],
             "hierarchies": ["Product Hierarchy"]}]})
    );
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert!(
        history
            .to_string()
            .contains("Rename perspective 'Store sales' to 'Store view'"),
        "{history}"
    );

    // Renames keep members in step; deletes drop them; undo restores them.
    r.run(
        "model.object.rename",
        json!({"docId": doc, "table": "Orders", "measure": "Total Sales", "newName": "Revenue"}),
    )
    .await;
    r.run(
        "model.object.rename",
        json!({"docId": doc, "table": "Products", "newName": "Items"}),
    )
    .await;
    let m = model(&r, &doc);
    assert_eq!(
        listed(&m, "Store view", "Orders").unwrap().measures,
        ["Revenue"]
    );
    assert_eq!(
        listed(&m, "Store view", "Items").unwrap().hierarchies,
        ["Product Hierarchy"]
    );
    r.run(
        "model.hierarchy.delete",
        json!({"docId": doc, "table": "Items", "hierarchy": "Product Hierarchy"}),
    )
    .await;
    let m = model(&r, &doc);
    assert!(
        listed(&m, "Store view", "Items")
            .unwrap()
            .hierarchies
            .is_empty()
    );
    r.run("doc.undo", json!({"docId": doc})).await;
    r.run("doc.undo", json!({"docId": doc})).await;
    r.run("doc.undo", json!({"docId": doc})).await;
    let m = model(&r, &doc);
    assert_eq!(
        listed(&m, "Store view", "Orders").unwrap().measures,
        ["Total Sales"]
    );
    assert_eq!(
        listed(&m, "Store view", "Products").unwrap().hierarchies,
        ["Product Hierarchy"]
    );

    // Delete; undo brings it back with its id and members.
    let id = m.perspective("Store view").unwrap().id;
    let out = r
        .run(
            "model.perspective.delete",
            json!({"docId": doc, "perspective": "STORE VIEW"}),
        )
        .await;
    assert!(out.get("perspective").is_none(), "{out}");
    assert_eq!(out["changedObjectIds"][0], id.get());
    r.run("doc.undo", json!({"docId": doc})).await;
    let back = model(&r, &doc);
    assert_eq!(back.perspective("Store view").unwrap().id, id);
    assert_eq!(
        back.perspective("Store view").unwrap(),
        m.perspective("Store view").unwrap()
    );

    // Saved as TMDL in its own file, referenced from the model.
    r.run("doc.save", json!({"docId": doc})).await;
    let text = fs::read_to_string(
        dir.path()
            .join(format!("{DEF}/perspectives/Store view.tmdl")),
    )
    .unwrap();
    assert_eq!(
        text,
        "perspective 'Store view'\n\n\tperspectiveTable Orders\n\n\t\tperspectiveMeasure 'Total Sales'\n\n\tperspectiveTable Products\n\n\t\tperspectiveHierarchy 'Product Hierarchy'\n"
    );
}

/// Acceptance 4: adding a perspective and removing it again leaves every
/// file of the Acme Outfitters project byte-identical.
#[tokio::test(flavor = "multi_thread")]
async fn acme_files_stay_byte_identical_after_adding_and_removing_a_perspective() {
    let Some(acme) = fixture(ACME) else {
        return;
    };
    let dir = tmp_dir("pbi-ops-perspectives-bytes-");
    copy_dir(&acme, dir.path());
    let before = walk(dir.path());
    let r = Runner::new();
    let doc = r
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"), "autoRefresh": false}))
        .await;
    r.run(
        "model.perspective.create",
        json!({"docId": doc, "name": "Store sales",
               "tables": [{"table": "Stores", "includeAll": true},
                          {"table": "Orders", "columns": ["Order Date"], "measures": ["Total Sales"]},
                          {"table": "Date", "hierarchies": ["Calendar"]}]}),
    )
    .await;
    r.run("doc.save", json!({"docId": doc})).await;
    let file = dir
        .path()
        .join(format!("{DEF}/perspectives/Store sales.tmdl"));
    assert!(file.is_file());
    let reopened = Runner::new();
    let again = reopened
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"), "autoRefresh": false}))
        .await;
    let list = reopened
        .run("model.perspectives", json!({"docId": again}))
        .await;
    assert_eq!(
        list["perspectives"][0]["tables"].as_array().unwrap().len(),
        3
    );

    r.run(
        "model.perspective.delete",
        json!({"docId": doc, "perspective": "Store sales"}),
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

/// "View as" a perspective lists only its objects and restricts no query
/// (perspectives are not security); it follows a rename, combines with
/// roles and leaves the view when deleted.
#[tokio::test(flavor = "multi_thread")]
async fn view_as_a_perspective_lists_its_objects_and_restricts_nothing() {
    let (Some(acme), Some(map), Some(exp)) = (fixture(ACME), fixture(BLOB_MAP), expected()) else {
        return;
    };
    let dir = tmp_dir("pbi-ops-perspectives-view-");
    copy_dir(&acme, dir.path());
    let r = Runner::new();
    let doc = r
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"),
                     "blobMap": s(&map), "source": "query"}))
        .await;
    r.run(
        "model.perspective.create",
        json!({"docId": doc, "name": "Store sales",
               "tables": [{"table": "Stores", "includeAll": true},
                          {"table": "Orders", "columns": ["Order Date"], "measures": ["Total Sales"]}]}),
    )
    .await;
    let generation = r.run("security.roles", json!({"docId": doc})).await;
    assert_eq!(generation["viewAs"]["active"], false);

    let e = r
        .try_run(
            "security.viewAs",
            json!({"docId": doc, "roles": [], "perspective": "Nope"}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, OpErrorCode::NotFound);
    assert!(e.message.contains("Store sales"), "{}", e.message);

    let first = r
        .run(
            "security.viewAs",
            json!({"docId": doc, "roles": [], "perspective": "store SALES"}),
        )
        .await;
    let view = &first["viewAs"];
    assert_eq!(view["active"], true);
    assert_eq!(view["perspective"], "Store sales");
    assert_eq!(view["roles"], json!([]));
    let objects = view["perspectiveObjects"].as_array().unwrap();
    assert_eq!(objects.len(), 2);
    // Listed in model order.
    let stores = &objects[1];
    assert_eq!(stores["table"], "Stores");
    let m = model(&r, &doc);
    let all_columns: Vec<&str> = m
        .table("Stores")
        .unwrap()
        .columns
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(stores["columns"], json!(all_columns));
    assert_eq!(
        objects[0],
        json!({"table": "Orders", "includeAll": false, "columns": ["Order Date"],
               "measures": ["Total Sales"], "hierarchies": []})
    );
    // Every table keeps all its rows and every measure its value.
    for (name, rows) in exp.row_counts() {
        let t = first["tables"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == name)
            .unwrap_or_else(|| panic!("no {name}"));
        assert_eq!(t["rows"], rows, "{name}");
    }
    let all = r.run("measures.values", json!({"docId": doc})).await;
    for (name, _, formatted) in exp.measures() {
        let m = all["measures"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["name"] == name)
            .unwrap();
        assert_eq!(m["formatted"], formatted, "{name}");
    }
    let q = r
        .run(
            "dax.query",
            json!({"docId": doc, "query": "EVALUATE ROW(\"n\", COUNTROWS(Customers))"}),
        )
        .await;
    assert_eq!(q["tables"][0]["rows"][0][0], exp.rows("Customers"));
    // Viewing a perspective changes no data: cached results stay valid.
    let again = r
        .run(
            "security.viewAs",
            json!({"docId": doc, "roles": [], "perspective": "Store sales"}),
        )
        .await;
    assert_eq!(again["generation"], first["generation"]);

    // The view follows a rename and an edit of the membership.
    let out = r
        .run(
            "model.perspective.update",
            json!({"docId": doc, "perspective": "Store sales", "name": "Stores only",
                   "tables": [{"table": "Stores", "columns": ["Store Name"]}]}),
        )
        .await;
    assert_eq!(out["viewAs"]["perspective"], "Stores only");
    assert_eq!(
        out["viewAs"]["perspectiveObjects"],
        json!([{"table": "Stores", "includeAll": false, "columns": ["Store Name"],
                "measures": [], "hierarchies": []}])
    );

    // With a role: its rows are filtered, the perspective is still listed.
    let case = exp.0["rls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["roles"] == json!(["Region West"]))
        .unwrap()
        .clone();
    let out = r
        .run(
            "security.viewAs",
            json!({"docId": doc, "roles": ["Region West"], "perspective": "Stores only"}),
        )
        .await;
    assert_eq!(out["viewAs"]["perspective"], "Stores only");
    for (name, rows) in case["visibleRows"].as_object().unwrap() {
        let t = out["tables"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == name.as_str())
            .unwrap();
        assert_eq!(&t["rows"], rows, "{name}");
    }

    // Deleting the perspective leaves the role's view; then a view with only
    // the perspective stops when it is deleted.
    let out = r
        .run(
            "model.perspective.delete",
            json!({"docId": doc, "perspective": "Stores only"}),
        )
        .await;
    assert_eq!(out["viewAs"]["roles"], json!(["Region West"]));
    assert!(out["viewAs"].get("perspective").is_none(), "{out}");
    r.run("doc.undo", json!({"docId": doc})).await;
    r.run(
        "security.viewAs",
        json!({"docId": doc, "roles": [], "perspective": "Stores only"}),
    )
    .await;
    let out = r
        .run(
            "model.perspective.delete",
            json!({"docId": doc, "perspective": "Stores only"}),
        )
        .await;
    assert_eq!(out["viewAs"]["active"], false);
    let out = r
        .run("security.viewAs", json!({"docId": doc, "roles": []}))
        .await;
    assert_eq!(out["viewAs"], json!({"active": false, "roles": []}));
}
