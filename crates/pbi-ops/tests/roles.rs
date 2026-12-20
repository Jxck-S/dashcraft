//! Roles, the RLS editor (M11.4) and object-level security (M11.5,
//! docs/DESKTOP-PLAN.md): the `security.role.*` commands through
//! `Registry::execute` on the synthetic PBIP of `common::mini_pbip` plus a
//! `Regions` table, and on the Acme Outfitters example.
//!
//! ```text
//! Regions (1) ──< Sales      Sales: 60 rows, Region East / West / North,
//! Region  Manager                   Amount 1…60 (Total 1830)
//! East    ann@contoso.com    roles: East    Sales[Region] = "East", 2 members
//! West    bob@contoso.com           Auditor Regions (object-level security only)
//! North   cat@contoso.com
//! ```

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{
    ACME, BLOB_MAP, MINI_TOTAL, Runner, copy_dir, expected, fixture, mini_pbip, s, tmp_dir,
};
use pbi_model::{Model, PropValue};
use pbi_ops::OpErrorCode;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const DEF: &str = "Mini.SemanticModel/definition";
const AUDITOR: &str = "role Auditor\n\
                       \tmodelPermission: read\n\
                       \n\
                       \ttablePermission Regions\n\
                       \n\
                       \t\tcolumnPermission Manager\n\
                       \t\t\tmetadataPermission: none\n";

fn sum(region: usize) -> i64 {
    (1..=60i64).filter(|i| (*i % 3) as usize == region).sum()
}

const EAST: usize = 0;
const WEST: usize = 1;
const NORTH: usize = 2;

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// [`mini_pbip`] with a `Regions` table related to `Sales` and two roles.
fn roles_pbip(root: &Path) -> PathBuf {
    let pbip = mini_pbip(root);
    write(
        root,
        &format!("{DEF}/model.tmdl"),
        "model Model\n\tculture: en-US\n\nref table Sales\nref table Regions\n\n\
         ref role East\nref role Auditor\n",
    );
    write(
        root,
        &format!("{DEF}/tables/Regions.tmdl"),
        "table Regions\n\
         \n\
         \tcolumn Region\n\
         \t\tdataType: string\n\
         \t\tsummarizeBy: none\n\
         \t\tsourceColumn: Region\n\
         \n\
         \tcolumn Manager\n\
         \t\tdataType: string\n\
         \t\tsummarizeBy: none\n\
         \t\tsourceColumn: Manager\n\
         \n\
         \tpartition Regions = m\n\
         \t\tmode: import\n\
         \t\tsource =\n\
         \t\t\t\tlet\n\
         \t\t\t\t    Source = #table(type table [Region = text, Manager = text], {{\"East\", \"ann@contoso.com\"}, {\"West\", \"bob@contoso.com\"}, {\"North\", \"cat@contoso.com\"}})\n\
         \t\t\t\tin\n\
         \t\t\t\t    Source\n",
    );
    write(
        root,
        &format!("{DEF}/relationships.tmdl"),
        "relationship r1\n\tfromColumn: Sales.Region\n\ttoColumn: Regions.Region\n",
    );
    write(
        root,
        &format!("{DEF}/roles/East.tmdl"),
        "/// Sees the East region\n\
         role East\n\
         \tmodelPermission: read\n\
         \n\
         \ttablePermission Sales = [Region] = \"East\"\n\
         \n\
         \tmember 'ann@contoso.com'\n\
         \t\tmemberType: user\n\
         \n\
         \tmember 'dan@contoso.com'\n\
         \t\tmemberType: user\n",
    );
    write(root, &format!("{DEF}/roles/Auditor.tmdl"), AUDITOR);
    pbip
}

fn model(r: &Runner, doc: &str) -> Model {
    r.ws.get(doc)
        .unwrap()
        .session()
        .document()
        .model
        .clone()
        .unwrap()
}

async fn roles(r: &Runner, doc: &str) -> Value {
    r.run("security.roles", json!({"docId": doc})).await
}

fn role<'a>(roles: &'a Value, name: &str) -> &'a Value {
    roles["roles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == name)
        .unwrap_or_else(|| panic!("no role {name} in {roles}"))
}

fn names(roles: &Value) -> Vec<String> {
    roles["roles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap().to_owned())
        .collect()
}

fn table<'a>(out: &'a Value, name: &str) -> &'a Value {
    out["tables"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == name)
        .unwrap_or_else(|| panic!("no table {name} in {out}"))
}

/// The `Total` measure as displayed.
async fn total(r: &Runner, doc: &str) -> String {
    let v = r.run("measures.values", json!({"docId": doc})).await;
    v["measures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "Total")
        .unwrap()["display"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// Visible rows of `name` as `COUNTROWS` sees them.
async fn rows(r: &Runner, doc: &str, name: &str) -> i64 {
    let q = r
        .run(
            "dax.query",
            json!({"docId": doc, "query": format!("EVALUATE ROW(\"n\", COUNTROWS('{name}'))")}),
        )
        .await;
    q["tables"][0]["rows"][0][0].as_i64().unwrap_or(0)
}

#[tokio::test(flavor = "multi_thread")]
async fn roles_are_created_updated_and_deleted_with_undo() {
    let dir = tmp_dir("pbi-ops-roles-edit-");
    let pbip = roles_pbip(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;

    // Desktop's "New": Untitled, then Untitled 2; model permission read.
    let out = r.run("security.role.create", json!({"docId": doc})).await;
    assert_eq!(out["changed"], true);
    assert_eq!(out["dirty"], true);
    assert_eq!(
        out["role"],
        json!({"name": "Untitled", "modelPermission": "read", "tablePermissions": [], "dynamic": false})
    );
    let out = r.run("security.role.create", json!({"docId": doc})).await;
    assert_eq!(out["role"]["name"], "Untitled 2");

    // A role with members and a filter built from rules.
    let out = r
        .run(
            "security.role.create",
            json!({"docId": doc, "name": "North", "description": "Northern sales",
                   "members": ["cat@contoso.com", " ", "CAT@contoso.com", "North managers"],
                   "tablePermissions": [{"table": "sales", "rules": [
                       {"column": "region", "operator": "equals", "values": ["North"]},
                       {"column": "Amount", "operator": "greaterThan", "values": [0]}]}]}),
        )
        .await;
    assert_eq!(
        out["role"],
        json!({"name": "North", "description": "Northern sales", "modelPermission": "read",
               "tablePermissions": [{"table": "Sales",
                   "filterExpression": "(Sales[Region] = \"North\") && (Sales[Amount] > 0)"}],
               "members": 2, "memberNames": ["cat@contoso.com", "North managers"],
               "dynamic": false})
    );
    // Members of a TMDL model take TMDL's shape.
    let north = model(&r, &doc).role("North").unwrap().clone();
    assert!(north.extra.get("member").is_some(), "{:?}", north.extra);

    // Rename, describe, re-permission and re-member in one step.
    let out = r
        .run(
            "security.role.update",
            json!({"docId": doc, "role": "north", "name": "Northern", "description": null,
                   "modelPermission": "READREFRESH", "members": ["North managers", "eve@contoso.com"]}),
        )
        .await;
    let role_out = &out["role"];
    assert_eq!(role_out["name"], "Northern");
    assert!(role_out.get("description").is_none(), "{out}");
    assert_eq!(role_out["modelPermission"], "readRefresh");
    assert_eq!(
        role_out["memberNames"],
        json!(["North managers", "eve@contoso.com"])
    );
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert!(
        history
            .to_string()
            .contains("Rename role 'North' to 'Northern'"),
        "{history}"
    );

    // Table filters: replaced, added, a DAX one that does not parse is kept
    // with a warning, cleared.
    let set = |role: &str, table: &str, filter: Value| json!({"docId": doc, "role": role, "table": table, "filterExpression": filter});
    let out = r
        .run(
            "security.role.setTablePermission",
            set("Northern", "Regions", json!("Regions[Region] = ")),
        )
        .await;
    assert_eq!(out["warnings"].as_array().unwrap().len(), 1, "{out}");
    assert!(
        out["warnings"][0]
            .as_str()
            .unwrap()
            .contains("does not parse"),
        "{out}"
    );
    assert_eq!(
        out["role"]["tablePermissions"][1],
        json!({"table": "Regions", "filterExpression": "Regions[Region] = "})
    );
    let out = r
        .run(
            "security.role.setTablePermission",
            set("Northern", "Regions", Value::Null),
        )
        .await;
    assert_eq!(out["role"]["tablePermissions"].as_array().unwrap().len(), 1);
    let out = r
        .run(
            "security.role.setTablePermission",
            json!({"docId": doc, "role": "Northern", "table": "Sales",
                   "rules": [{"column": "Region", "operator": "in", "values": ["North", "West"]}]}),
        )
        .await;
    assert_eq!(
        out["role"]["tablePermissions"],
        json!([{"table": "Sales", "filterExpression": "Sales[Region] IN {\"North\", \"West\"}"}])
    );

    // Delete; undo brings it back with its id and members, redo deletes it.
    let id = model(&r, &doc).role("Northern").unwrap().id;
    let out = r
        .run(
            "security.role.delete",
            json!({"docId": doc, "role": "NORTHERN"}),
        )
        .await;
    assert!(out.get("role").is_none(), "{out}");
    assert_eq!(out["changedObjectIds"][0], id.get());
    assert_eq!(
        names(&roles(&r, &doc).await),
        ["East", "Auditor", "Untitled", "Untitled 2"]
    );
    r.run("doc.undo", json!({"docId": doc})).await;
    let back = model(&r, &doc);
    let restored = back.role("Northern").unwrap();
    assert_eq!(restored.id, id);
    assert_eq!(restored.members(), ["North managers", "eve@contoso.com"]);
    assert_eq!(
        names(&roles(&r, &doc).await),
        ["East", "Auditor", "Untitled", "Untitled 2", "Northern"]
    );
    r.run("doc.redo", json!({"docId": doc})).await;
    assert!(model(&r, &doc).role("Northern").is_none());

    // Undo every step: the model's roles are as read.
    while r.try_run("doc.undo", json!({"docId": doc})).await.is_ok() {}
    let state = roles(&r, &doc).await;
    assert_eq!(names(&state), ["East", "Auditor"]);
    assert_eq!(
        role(&state, "East")["memberNames"],
        json!(["ann@contoso.com", "dan@contoso.com"])
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn role_edits_are_validated() {
    let dir = tmp_dir("pbi-ops-roles-errors-");
    let pbip = roles_pbip(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let fails = |id: &'static str, params: Value| {
        let r = &r;
        async move { r.try_run(id, params).await.unwrap_err() }
    };

    let e = fails(
        "security.role.create",
        json!({"docId": doc, "name": "east"}),
    )
    .await;
    assert!(
        e.message.contains("East") || e.message.contains("east"),
        "{}",
        e.message
    );
    let e = fails(
        "security.role.create",
        json!({"docId": doc, "name": "X", "modelPermission": "write"}),
    )
    .await;
    assert_eq!(e.code, OpErrorCode::InvalidParams);
    let e = fails(
        "security.role.create",
        json!({"docId": doc, "name": "X", "tablePermissions": [{"table": "Nope", "filterExpression": "TRUE()"}]}),
    )
    .await;
    assert_eq!(e.code, OpErrorCode::NotFound);
    let e = fails(
        "security.role.update",
        json!({"docId": doc, "role": "Nobody", "name": "X"}),
    )
    .await;
    assert_eq!(e.code, OpErrorCode::NotFound);
    assert!(e.message.contains("East, Auditor"), "{}", e.message);
    let e = fails(
        "security.role.update",
        json!({"docId": doc, "role": "Auditor", "name": "EAST"}),
    )
    .await;
    assert_ne!(e.code, OpErrorCode::Internal, "{}", e.message);
    let e = fails(
        "security.role.update",
        json!({"docId": doc, "role": "Auditor", "name": "  "}),
    )
    .await;
    assert_eq!(e.code, OpErrorCode::InvalidParams);
    let e = fails(
        "security.role.setTablePermission",
        json!({"docId": doc, "role": "East", "table": "Sales"}),
    )
    .await;
    assert_eq!(e.code, OpErrorCode::InvalidParams);
    let e = fails(
        "security.role.setTablePermission",
        json!({"docId": doc, "role": "East", "table": "Sales", "filterExpression": "TRUE()",
               "rules": [{"column": "Region", "operator": "isBlank"}]}),
    )
    .await;
    assert_eq!(e.code, OpErrorCode::InvalidParams);
    let e = fails(
        "security.role.setTablePermission",
        json!({"docId": doc, "role": "East", "table": "Sales",
               "rules": [{"column": "Nope", "operator": "equals", "values": ["x"]}]}),
    )
    .await;
    assert_eq!(e.code, OpErrorCode::NotFound);
    let e = fails(
        "security.role.setTablePermission",
        json!({"docId": doc, "role": "East", "table": "Sales",
               "rules": [{"column": "Region", "operator": "in", "values": []}]}),
    )
    .await;
    assert_eq!(e.code, OpErrorCode::InvalidParams);
    let e = fails(
        "security.role.delete",
        json!({"docId": doc, "role": "East", "extra": 1}),
    )
    .await;
    assert_eq!(e.code, OpErrorCode::InvalidParams);

    // Nothing changed.
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(
        r.ws.get(&doc).unwrap().session().is_document_dirty(),
        false,
        "{history}"
    );
}

/// Edits apply to an active "View as" without a refresh: changed filters at
/// once, renamed roles stay viewed, deleted ones leave the view.
#[tokio::test(flavor = "multi_thread")]
async fn view_as_follows_role_edits_without_refresh() {
    let dir = tmp_dir("pbi-ops-roles-view-");
    let pbip = roles_pbip(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip})).await;
    let out = r
        .run("security.viewAs", json!({"docId": doc, "roles": ["East"]}))
        .await;
    assert_eq!(table(&out, "Sales")["rows"], 20);
    assert_eq!(total(&r, &doc).await, sum(EAST).to_string());
    let generation = out["generation"].as_u64().unwrap();

    let out = r
        .run(
            "security.role.setTablePermission",
            json!({"docId": doc, "role": "East", "table": "Sales",
                   "rules": [{"column": "Region", "operator": "equals", "values": ["West"]}]}),
        )
        .await;
    assert_eq!(out["viewAs"], json!({"active": true, "roles": ["East"]}));
    assert_eq!(total(&r, &doc).await, sum(WEST).to_string());
    let tables = r.run("data.tables", json!({"docId": doc})).await;
    assert!(tables["generation"].as_u64().unwrap() > generation);
    let rendered = r.run("canvas.render", json!({"docId": doc})).await;
    assert!(
        rendered["svg"]
            .as_str()
            .unwrap()
            .contains(&format!(">{}<", sum(WEST))),
        "the canvas shows the new filter's rows"
    );

    // A filter on Regions that reads Sales sees only the role's Sales rows
    // (evaluated under security): only West has sales left.
    r.run(
        "security.role.setTablePermission",
        json!({"docId": doc, "role": "East", "table": "Regions",
               "filterExpression": "CALCULATE(COUNTROWS(Sales)) > 0"}),
    )
    .await;
    assert_eq!(rows(&r, &doc, "Regions").await, 1);

    // Renamed: the view follows the new name.
    let out = r
        .run(
            "security.role.update",
            json!({"docId": doc, "role": "East", "name": "Westish"}),
        )
        .await;
    assert_eq!(out["viewAs"], json!({"active": true, "roles": ["Westish"]}));
    assert_eq!(total(&r, &doc).await, sum(WEST).to_string());
    r.run("doc.undo", json!({"docId": doc})).await;
    let state = roles(&r, &doc).await;
    assert_eq!(state["viewAs"]["roles"], json!(["East"]));
    r.run("doc.undo", json!({"docId": doc})).await;
    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(total(&r, &doc).await, sum(EAST).to_string());

    // Deleted: the view ends (all rows again).
    let out = r
        .run(
            "security.role.delete",
            json!({"docId": doc, "role": "East"}),
        )
        .await;
    assert_eq!(out["viewAs"], json!({"active": false, "roles": []}));
    assert_eq!(total(&r, &doc).await, MINI_TOTAL.to_string());
    // A new role is viewable at once.
    r.run(
        "security.role.create",
        json!({"docId": doc, "name": "North", "tablePermissions": [
            {"table": "Regions", "filterExpression": "Regions[Region] = \"North\""}]}),
    )
    .await;
    let out = r
        .run("security.viewAs", json!({"docId": doc, "roles": ["North"]}))
        .await;
    assert_eq!(table(&out, "Sales")["rows"], 20);
    assert_eq!(total(&r, &doc).await, sum(NORTH).to_string());
}

/// Saved in place: edited and new roles get their `roles/*.tmdl` file, a
/// renamed role's old file is deleted, unchanged files stay byte-identical,
/// members keep their member type and object-level security its place;
/// TMSL (a PBIT's `DataModelSchema`) too.
#[tokio::test(flavor = "multi_thread")]
async fn roles_save_in_place_and_round_trip() {
    let dir = tmp_dir("pbi-ops-roles-save-");
    let pbip = roles_pbip(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let before: Vec<(PathBuf, Vec<u8>)> = walk(dir.path());

    r.run(
        "security.role.update",
        json!({"docId": doc, "role": "East", "name": "Eastern",
               "members": ["dan@contoso.com", "new@contoso.com"]}),
    )
    .await;
    r.run(
        "security.role.setTablePermission",
        json!({"docId": doc, "role": "Auditor", "table": "Regions", "filterExpression": "TRUE()"}),
    )
    .await;
    r.run(
        "security.role.setTablePermission",
        json!({"docId": doc, "role": "Auditor", "table": "Regions", "filterExpression": ""}),
    )
    .await;
    r.run(
        "security.role.create",
        json!({"docId": doc, "name": "West", "members": ["bob@contoso.com"],
               "tablePermissions": [{"table": "Sales", "filterExpression": "Sales[Region] = \"West\""}]}),
    )
    .await;
    r.run("doc.save", json!({"docId": doc})).await;

    let roles_dir = dir.path().join(DEF).join("roles");
    assert!(
        !roles_dir.join("East.tmdl").exists(),
        "the renamed role's old file is deleted"
    );
    let eastern = fs::read_to_string(roles_dir.join("Eastern.tmdl")).unwrap();
    assert_eq!(
        eastern,
        "/// Sees the East region\n\
         role Eastern\n\
         \tmodelPermission: read\n\
         \n\
         \ttablePermission Sales = [Region] = \"East\"\n\
         \n\
         \tmember 'dan@contoso.com'\n\
         \t\tmemberType: user\n\
         \n\
         \tmember 'new@contoso.com'\n"
    );
    // Setting and clearing the filter leaves the object-level security
    // role as it was.
    assert_eq!(
        fs::read_to_string(roles_dir.join("Auditor.tmdl")).unwrap(),
        AUDITOR
    );
    let west = fs::read_to_string(roles_dir.join("West.tmdl")).unwrap();
    assert!(
        west.contains("\ttablePermission Sales = Sales[Region] = \"West\"\n"),
        "{west}"
    );
    assert!(west.contains("\tmember 'bob@contoso.com'\n"), "{west}");
    let model_tmdl = fs::read_to_string(dir.path().join(DEF).join("model.tmdl")).unwrap();
    assert!(model_tmdl.contains("ref role Eastern\n"), "{model_tmdl}");
    assert!(model_tmdl.contains("ref role West\n"), "{model_tmdl}");
    // Files the edits did not touch are byte-identical.
    for (path, bytes) in &before {
        let rel = path.strip_prefix(dir.path()).unwrap();
        let rel_s = rel.to_string_lossy().replace('\\', "/");
        if rel_s.ends_with("model.tmdl") || rel_s.ends_with("roles/East.tmdl") {
            continue;
        }
        assert_eq!(&fs::read(path).unwrap(), bytes, "{rel_s}");
    }

    // Reopened: the same roles.
    let listed = roles(&r, &doc).await["roles"].clone();
    let r2 = Runner::new();
    let doc2 = r2
        .open(json!({"path": dir.path().join("Mini.pbip"), "autoRefresh": false}))
        .await;
    assert_eq!(roles(&r2, &doc2).await["roles"], listed);
    // TMSL: members as `members` objects, the member type kept.
    let pbit = dir.path().join("Mini.pbit");
    r.run("convert.pbit", json!({"docId": doc, "outPath": pbit}))
        .await;
    let r3 = Runner::new();
    let doc3 = r3.open(json!({"path": pbit, "autoRefresh": false})).await;
    assert_eq!(roles(&r3, &doc3).await["roles"], listed);
    let tmsl = model(&r3, &doc3);
    let eastern = tmsl.role("Eastern").unwrap();
    let Some(PropValue::Json(members)) = eastern.extra.get("members") else {
        panic!("{:?}", eastern.extra)
    };
    assert_eq!(members[0]["memberName"], "dan@contoso.com");
    assert_eq!(members[0]["memberType"], "user");
    assert!(
        tmsl.role("Auditor").unwrap().table_permissions[0]
            .filter_expression
            .is_none()
    );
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
    out
}

/// A TMSL model's members stay JSON objects; a kept member keeps its
/// identity provider.
#[tokio::test(flavor = "multi_thread")]
async fn tmsl_members_keep_their_properties() {
    let bim = json!({
        "compatibilityLevel": 1567,
        "model": {
            "culture": "en-US",
            "tables": [{
                "name": "T",
                "columns": [{"name": "K", "dataType": "string", "sourceColumn": "K"}],
                "partitions": [{"name": "T", "mode": "import",
                    "source": {"type": "m", "expression": "#table({\"K\"}, {{\"a\"}, {\"b\"}})"}}]
            }],
            "roles": [{
                "name": "R",
                "modelPermission": "read",
                "members": [{"memberName": "ann@contoso.com", "identityProvider": "AzureAD"}],
                "tablePermissions": [{"name": "T", "filterExpression": "T[K] = \"a\""}]
            }]
        }
    });
    let dir = tmp_dir("pbi-ops-roles-tmsl-");
    let path = dir.path().join("roles.bim");
    fs::write(&path, bim.to_string()).unwrap();
    let r = Runner::new();
    let doc = r.open(json!({"path": path})).await;
    r.run(
        "security.role.update",
        json!({"docId": doc, "role": "R", "members": ["ann@contoso.com", "bob@contoso.com"]}),
    )
    .await;
    r.run(
        "security.role.create",
        json!({"docId": doc, "name": "S", "members": ["cat@contoso.com"]}),
    )
    .await;
    let m = model(&r, &doc);
    let Some(PropValue::Json(members)) = m.role("R").unwrap().extra.get("members") else {
        panic!()
    };
    assert_eq!(
        *members,
        json!([{"memberName": "ann@contoso.com", "identityProvider": "AzureAD"},
               {"memberName": "bob@contoso.com"}])
    );
    let Some(PropValue::Json(members)) = m.role("S").unwrap().extra.get("members") else {
        panic!()
    };
    assert_eq!(*members, json!([{"memberName": "cat@contoso.com"}]));
    let out = r
        .run("security.viewAs", json!({"docId": doc, "roles": ["R"]}))
        .await;
    assert_eq!(table(&out, "T")["rows"], 1);

    // Saved as a TMDL project: `member` children with their properties.
    let out = r
        .run(
            "doc.saveAs",
            json!({"docId": doc, "outDir": dir.path().join("project")}),
        )
        .await;
    let pbip = dir
        .path()
        .join("project")
        .join(out["pbipFile"].as_str().unwrap());
    let role_file = walk(&dir.path().join("project"))
        .into_iter()
        .find(|(p, _)| p.ends_with("roles/R.tmdl") || p.ends_with("roles\\R.tmdl"))
        .unwrap();
    let text = String::from_utf8(role_file.1).unwrap();
    assert!(
        text.contains("\tmember 'ann@contoso.com'\n\t\tidentityProvider: AzureAD\n"),
        "{text}"
    );
    assert!(text.contains("\tmember 'bob@contoso.com'\n"), "{text}");
    let r2 = Runner::new();
    let doc2 = r2.open(json!({"path": pbip, "autoRefresh": false})).await;
    assert_eq!(
        roles(&r2, &doc2).await["roles"],
        roles(&r, &doc).await["roles"]
    );
}

/// Acme Outfitters: `Region West` deleted and recreated through the
/// commands (its filter from a rule) saves byte-identical to the committed
/// file, and the RLS cases of `expected.json` hold without a refresh.
#[tokio::test(flavor = "multi_thread")]
async fn acme_region_west_is_recreated_byte_identical() {
    let (Some(acme), Some(map), Some(exp)) = (fixture(ACME), fixture(BLOB_MAP), expected()) else {
        return;
    };
    let dir = tmp_dir("pbi-ops-roles-acme-");
    copy_dir(&acme, dir.path());
    let file = "AcmeOutfitters.SemanticModel/definition/roles/Region West.tmdl";
    let original = fs::read(dir.path().join(file)).unwrap();
    let r = Runner::new();
    let doc = r
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"),
                     "blobMap": s(&map), "source": "query"}))
        .await;
    let description = model(&r, &doc)
        .role("Region West")
        .unwrap()
        .description
        .clone()
        .unwrap();
    r.run(
        "security.role.delete",
        json!({"docId": doc, "role": "Region West"}),
    )
    .await;
    r.run(
        "security.role.create",
        json!({"docId": doc, "name": "Region West", "description": description,
               "tablePermissions": [{"table": "Stores", "rules": [
                   {"column": "Region", "operator": "equals", "values": ["West"]}]}]}),
    )
    .await;
    r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(
        String::from_utf8(fs::read(dir.path().join(file)).unwrap()).unwrap(),
        String::from_utf8(original).unwrap()
    );

    for case in exp.0["rls"].as_array().unwrap() {
        let mut params = json!({"docId": doc, "roles": case["roles"]});
        if let Some(user) = case["userName"].as_str() {
            params["userName"] = json!(user);
        }
        let out = r.run("security.viewAs", params).await;
        for (name, rows) in case["visibleRows"].as_object().unwrap() {
            assert_eq!(&table(&out, name)["rows"], rows, "{case}: {name}");
        }
    }
}

/// Acceptance 2 (the `objectLevelSecurity` case of `expected.json`): the
/// committed `Customer Privacy` role hides `Customers[Email]` and nothing
/// else. Queries naming the column fail, every row count and measure keeps
/// its value, and combining the role with a row-filter role is refused.
/// Deleted and recreated through the commands, it saves byte-identical.
#[tokio::test(flavor = "multi_thread")]
async fn acme_customer_privacy_role_hides_only_the_email_column() {
    let (Some(acme), Some(map), Some(exp)) = (fixture(ACME), fixture(BLOB_MAP), expected()) else {
        return;
    };
    let ols = &exp.0["objectLevelSecurity"];
    let role = ols["role"].as_str().unwrap();
    let dir = tmp_dir("pbi-ops-roles-acme-privacy-");
    copy_dir(&acme, dir.path());
    let mut before = walk(dir.path());
    before.sort();
    let r = Runner::new();
    let doc = r
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"),
                     "blobMap": s(&map), "source": "query"}))
        .await;

    let out = r
        .run("security.viewAs", json!({"docId": doc, "roles": [role]}))
        .await;
    assert_eq!(out["viewAs"]["hiddenObjects"], ols["hiddenObjects"]);
    for (name, rows) in exp.row_counts() {
        assert_eq!(table(&out, name)["rows"], rows, "{name}");
    }
    for query in ols["failingQueries"].as_array().unwrap() {
        let e = r
            .try_run("dax.query", json!({"docId": doc, "query": query}))
            .await
            .unwrap_err();
        assert!(e.message.contains("Customers[Email]"), "{query}: {e:?}");
    }
    for case in ols["queries"].as_array().unwrap() {
        let q = r
            .run("dax.query", json!({"docId": doc, "query": case["query"]}))
            .await;
        let want: Vec<&Value> = case["row"].as_object().unwrap().values().collect();
        let got: Vec<&Value> = q["tables"][0]["rows"][0]
            .as_array()
            .unwrap()
            .iter()
            .collect();
        assert_eq!(got, want, "{}", case["query"]);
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
    let e = r
        .try_run(
            "security.viewAs",
            json!({"docId": doc, "roles": ols["refusedWith"]["roles"]}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, OpErrorCode::Unsupported, "{e:?}");

    // Recreated through the commands: every file is byte-identical.
    r.run("security.viewAs", json!({"docId": doc, "roles": []}))
        .await;
    let description = model(&r, &doc)
        .role(role)
        .unwrap()
        .description
        .clone()
        .unwrap();
    r.run("security.role.delete", json!({"docId": doc, "role": role}))
        .await;
    r.run("doc.save", json!({"docId": doc})).await;
    r.run(
        "security.role.create",
        json!({"docId": doc, "name": role, "description": description}),
    )
    .await;
    for column in ols["hiddenObjects"]["columns"].as_array().unwrap() {
        r.run(
            "security.role.setObjectPermission",
            json!({"docId": doc, "role": role, "table": column["table"],
                   "columnPermissions": [{"column": column["name"], "metadataPermission": "none"}]}),
        )
        .await;
    }
    r.run("doc.save", json!({"docId": doc})).await;
    let mut after = walk(dir.path());
    after.sort();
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

/// Rules on a date column compile to `DATE(…)` (`+ TIME(…)`) and "View as"
/// shows the rows of those dates (counted by the dates as text); a date
/// that does not exist is refused and changes nothing.
#[tokio::test(flavor = "multi_thread")]
async fn date_rules_filter_by_date() {
    let (Some(acme), Some(map)) = (fixture(ACME), fixture(BLOB_MAP)) else {
        return;
    };

    let dir = tmp_dir("pbi-ops-roles-dates-");
    copy_dir(&acme, dir.path());
    let r = Runner::new();
    let doc = r
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"),
                     "blobMap": s(&map), "source": "query"}))
        .await;
    // The expected counts, by the dates as text (before any role applies).
    let count = |since: &'static str, until: &'static str| {
        let r = &r;
        let doc = doc.clone();
        async move {
            let q = format!(
                "EVALUATE ROW(\"n\", COUNTROWS(FILTER(Orders, VAR d = FORMAT(Orders[Order Date], \"yyyy-MM-dd\") RETURN d >= \"{since}\" && d <= \"{until}\")))"
            );
            let out = r.run("dax.query", json!({"docId": doc, "query": q})).await;
            out["tables"][0]["rows"][0][0].as_i64().unwrap()
        }
    };
    let all = rows(&r, &doc, "Orders").await;
    let recent = count("2025-07-01", "9999-12-31").await;
    let early = count("0001-01-01", "2024-01-15").await;
    assert!(
        0 < early && early < recent && recent < all,
        "{early} {recent} {all}"
    );
    let out = r
        .run(
            "security.role.create",
            json!({"docId": doc, "name": "Recent", "tablePermissions": [{"table": "Orders",
                   "rules": [{"column": "Order Date", "operator": "greaterThanOrEqual",
                              "values": ["2025-07-01"]}]}]}),
        )
        .await;
    assert!(out.get("warnings").is_none(), "{out}");
    assert_eq!(
        out["role"]["tablePermissions"][0]["filterExpression"],
        "Orders[Order Date] >= DATE(2025, 7, 1)"
    );
    let view = r
        .run(
            "security.viewAs",
            json!({"docId": doc, "roles": ["Recent"]}),
        )
        .await;
    assert_eq!(table(&view, "Orders")["rows"], recent);

    r.run(
        "security.role.setTablePermission",
        json!({"docId": doc, "role": "Recent", "table": "Orders",
               "rules": [{"column": "Order Date", "operator": "lessThan",
                          "values": ["2024-01-15T12:00:00"]}]}),
    )
    .await;
    assert_eq!(rows(&r, &doc, "Orders").await, early);

    let e = r
        .try_run(
            "security.role.setTablePermission",
            json!({"docId": doc, "role": "Recent", "table": "Orders",
                   "rules": [{"column": "Order Date", "operator": "equals", "values": ["2025-02-30"]}]}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, OpErrorCode::InvalidParams);
    assert!(e.message.contains("is not a date"), "{}", e.message);
    assert_eq!(
        model(&r, &doc).role("Recent").unwrap().table_permissions[0]
            .filter_expression
            .as_deref(),
        Some("Orders[Order Date] < DATE(2024, 1, 15) + TIME(12, 0, 0)")
    );
}

/// Object-level security (M11.5) on the mini model: edited through
/// `security.role.setObjectPermission` in the file's shape, validated,
/// undoable, and the Auditor file is rewritten byte-identical when its
/// settings are recreated.
#[tokio::test(flavor = "multi_thread")]
async fn object_permissions_are_edited_validated_and_saved() {
    let dir = tmp_dir("pbi-ops-roles-ols-");
    let pbip = roles_pbip(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip})).await;
    let auditor = role(&roles(&r, &doc).await, "Auditor").clone();
    assert_eq!(
        auditor["tablePermissions"][0]["columnPermissions"],
        json!([{"column": "Manager", "metadataPermission": "none"}])
    );

    // Hidden column: queries naming it fail, every value stays.
    let out = r
        .run(
            "security.viewAs",
            json!({"docId": doc, "roles": ["Auditor"]}),
        )
        .await;
    assert_eq!(
        out["viewAs"]["hiddenObjects"],
        json!({"tables": [], "columns": [{"table": "Regions", "name": "Manager"}], "measures": []})
    );
    assert_eq!(total(&r, &doc).await, "1830");
    let e = r
        .try_run(
            "dax.query",
            json!({"docId": doc, "query": "EVALUATE VALUES(Regions[Manager])"}),
        )
        .await
        .unwrap_err();
    assert!(e.message.contains("Manager"), "{e:?}");
    assert_eq!(rows(&r, &doc, "Regions").await, 3);

    // Show the column, hide the table: the view follows without a refresh.
    let out = r
        .run(
            "security.role.setObjectPermission",
            json!({"docId": doc, "role": "auditor", "table": "regions", "metadataPermission": "none",
                   "columnPermissions": [{"column": "manager", "metadataPermission": "default"}]}),
        )
        .await;
    assert_eq!(
        out["role"]["tablePermissions"][0],
        json!({"table": "Regions", "metadataPermission": "none"})
    );
    let out = r
        .run(
            "security.viewAs",
            json!({"docId": doc, "roles": ["Auditor"]}),
        )
        .await;
    assert_eq!(out["viewAs"]["hiddenObjects"]["tables"], json!(["Regions"]));
    assert!(
        out["tables"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["name"] != "Regions"),
        "{out}"
    );
    assert!(
        r.try_run(
            "dax.query",
            json!({"docId": doc, "query": "EVALUATE ROW(\"n\", COUNTROWS(Regions))"}),
        )
        .await
        .is_err()
    );
    assert_eq!(total(&r, &doc).await, "1830");

    // Validation: unknown role, table or column; nothing to set.
    for (params, code) in [
        (
            json!({"role": "Nope", "table": "Regions", "metadataPermission": "none"}),
            OpErrorCode::NotFound,
        ),
        (
            json!({"role": "Auditor", "table": "Nope", "metadataPermission": "none"}),
            OpErrorCode::NotFound,
        ),
        (
            json!({"role": "Auditor", "table": "Regions",
                   "columnPermissions": [{"column": "Nope", "metadataPermission": "none"}]}),
            OpErrorCode::NotFound,
        ),
        (
            json!({"role": "Auditor", "table": "Regions"}),
            OpErrorCode::InvalidParams,
        ),
        (
            json!({"role": "Auditor", "table": "Regions", "metadataPermission": "hidden"}),
            OpErrorCode::InvalidParams,
        ),
    ] {
        let mut params = params;
        params["docId"] = json!(doc);
        let e = r
            .try_run("security.role.setObjectPermission", params.clone())
            .await
            .unwrap_err();
        assert_eq!(e.code, code, "{params}: {e:?}");
    }

    // Row filters of another role cannot combine with object security.
    let e = r
        .try_run(
            "security.viewAs",
            json!({"docId": doc, "roles": ["Auditor", "East"]}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, OpErrorCode::Unsupported, "{e:?}");

    // Undo restores the column setting; redo the table one.
    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(role(&roles(&r, &doc).await, "Auditor"), &auditor);
    r.run("doc.redo", json!({"docId": doc})).await;
    let m = model(&r, &doc);
    let tp = &m.role("Auditor").unwrap().table_permissions[0];
    assert!(tp.hides_table() && tp.hidden_columns().is_empty());

    // Cleared, the empty permission goes; recreated, the file is as read.
    r.run(
        "security.role.setObjectPermission",
        json!({"docId": doc, "role": "Auditor", "table": "Regions", "metadataPermission": "default"}),
    )
    .await;
    assert!(
        model(&r, &doc)
            .role("Auditor")
            .unwrap()
            .table_permissions
            .is_empty()
    );
    r.run(
        "security.role.setObjectPermission",
        json!({"docId": doc, "role": "Auditor", "table": "Regions",
               "columnPermissions": [{"column": "Manager", "metadataPermission": "none"}]}),
    )
    .await;
    r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(
        fs::read_to_string(dir.path().join(DEF).join("roles/Auditor.tmdl")).unwrap(),
        AUDITOR
    );

    // Saved as TMSL: `metadataPermission` and a `columnPermissions` array;
    // reopened, the same roles.
    let listed = roles(&r, &doc).await["roles"].clone();
    r.run(
        "security.role.setObjectPermission",
        json!({"docId": doc, "role": "Auditor", "table": "Sales", "metadataPermission": "read"}),
    )
    .await;
    let pbit = dir.path().join("Mini.pbit");
    r.run("convert.pbit", json!({"docId": doc, "outPath": pbit}))
        .await;
    let r2 = Runner::new();
    let doc2 = r2.open(json!({"path": pbit, "autoRefresh": false})).await;
    let tmsl = model(&r2, &doc2);
    let auditor = tmsl.role("Auditor").unwrap();
    let regions = auditor
        .table_permissions
        .iter()
        .find(|p| p.table == "Regions")
        .unwrap();
    assert_eq!(
        regions.extra.get("columnPermissions"),
        Some(&PropValue::Json(
            json!([{"name": "Manager", "metadataPermission": "none"}])
        ))
    );
    let sales = auditor
        .table_permissions
        .iter()
        .find(|p| p.table == "Sales")
        .unwrap();
    assert_eq!(
        sales.extra.get("metadataPermission"),
        Some(&PropValue::Json(json!("read")))
    );
    let reopened = roles(&r2, &doc2).await["roles"].clone();
    assert_eq!(
        role(&json!({"roles": reopened}), "Auditor")["tablePermissions"][0],
        role(&json!({"roles": listed}), "Auditor")["tablePermissions"][0]
    );
}

/// Object-level security names columns: a rename keeps the column secured
/// (saved under its new name), a deleted calculated column takes its entry
/// along and undo brings it back as it was, and an entry naming a column
/// the table no longer has can be cleared.
#[tokio::test(flavor = "multi_thread")]
async fn object_security_follows_column_renames_and_deletes() {
    let dir = tmp_dir("pbi-ops-roles-ols-rename-");
    let pbip = roles_pbip(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip})).await;
    let hidden =
        |r: &Runner| model(r, &doc).role("Auditor").unwrap().table_permissions[0].hidden_columns();
    let view_as = async |r: &Runner| {
        r.run(
            "security.viewAs",
            json!({"docId": doc, "roles": ["Auditor"]}),
        )
        .await["viewAs"]["hiddenObjects"]["columns"]
            .clone()
    };

    r.run(
        "model.object.rename",
        json!({"docId": doc, "table": "Regions", "column": "Manager", "newName": "Region Manager"}),
    )
    .await;
    assert_eq!(hidden(&r), ["Region Manager"]);
    assert_eq!(
        view_as(&r).await,
        json!([{"table": "Regions", "name": "Region Manager"}])
    );
    let e = r
        .try_run(
            "dax.query",
            json!({"docId": doc, "query": "EVALUATE VALUES(Regions[Region Manager])"}),
        )
        .await
        .unwrap_err();
    assert!(e.message.contains("Region Manager"), "{e:?}");
    // The role's other edits still pass validation.
    r.run(
        "security.role.setTablePermission",
        json!({"docId": doc, "role": "Auditor", "table": "Regions", "filterExpression": "TRUE()"}),
    )
    .await;
    r.run("doc.undo", json!({"docId": doc})).await;
    r.run("doc.save", json!({"docId": doc})).await;
    let saved = fs::read_to_string(dir.path().join(DEF).join("roles/Auditor.tmdl")).unwrap();
    assert_eq!(
        saved,
        AUDITOR.replace(
            "columnPermission Manager",
            "columnPermission 'Region Manager'"
        )
    );
    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(hidden(&r), ["Manager"]);
    r.run("security.viewAs", json!({"docId": doc, "roles": []}))
        .await;

    // A secured calculated column deleted: its entry goes, undo restores it.
    r.run(
        "model.column.create",
        json!({"docId": doc, "table": "Regions", "name": "Initial", "expression": "LEFT(Regions[Region], 1)"}),
    )
    .await;
    r.run(
        "security.role.setObjectPermission",
        json!({"docId": doc, "role": "Auditor", "table": "Regions",
               "columnPermissions": [{"column": "Initial", "metadataPermission": "none"}]}),
    )
    .await;
    assert_eq!(hidden(&r), ["Manager", "Initial"]);
    let before = model(&r, &doc).role("Auditor").unwrap().clone();
    r.run("doc.save", json!({"docId": doc})).await;
    let file = dir.path().join(DEF).join("roles/Auditor.tmdl");
    let saved = fs::read_to_string(&file).unwrap();
    r.run(
        "model.column.delete",
        json!({"docId": doc, "table": "Regions", "column": "Initial"}),
    )
    .await;
    assert_eq!(hidden(&r), ["Manager"]);
    r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(fs::read_to_string(&file).unwrap(), AUDITOR);
    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(model(&r, &doc).role("Auditor").unwrap(), &before);
    r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(fs::read_to_string(&file).unwrap(), saved);
    r.run("doc.redo", json!({"docId": doc})).await;
    assert_eq!(hidden(&r), ["Manager"]);

    // An entry left behind by an edit outside DashCraft can be cleared,
    // not set.
    let stale = tmp_dir("pbi-ops-roles-ols-stale-");
    let pbip = roles_pbip(stale.path());
    write(
        stale.path(),
        &format!("{DEF}/roles/Auditor.tmdl"),
        &format!("{AUDITOR}\n\t\tcolumnPermission Gone\n\t\t\tmetadataPermission: none\n"),
    );
    let doc = r.open(json!({"path": pbip})).await;
    let e = r
        .try_run(
            "security.role.setObjectPermission",
            json!({"docId": doc, "role": "Auditor", "table": "Regions",
                   "columnPermissions": [{"column": "Gone", "metadataPermission": "none"}]}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, OpErrorCode::NotFound, "{e:?}");
    r.run(
        "security.role.setTablePermission",
        json!({"docId": doc, "role": "Auditor", "table": "Regions", "filterExpression": "TRUE()"}),
    )
    .await;
    r.run("doc.undo", json!({"docId": doc})).await;
    r.run(
        "security.role.setObjectPermission",
        json!({"docId": doc, "role": "Auditor", "table": "Regions",
               "columnPermissions": [{"column": "gone", "metadataPermission": "default"}]}),
    )
    .await;
    assert_eq!(
        model(&r, &doc).role("Auditor").unwrap().table_permissions[0].hidden_columns(),
        ["Manager"]
    );
    r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(
        fs::read_to_string(stale.path().join(DEF).join("roles/Auditor.tmdl")).unwrap(),
        AUDITOR
    );
}

/// Acme Outfitters: a role hiding `Customers[Email]` and the
/// `Web Sessions` table. Queries naming them fail like Desktop's; the
/// measures reading them fail; every other value of `expected.json` stays.
#[tokio::test(flavor = "multi_thread")]
async fn acme_object_security_hides_only_the_secured_objects() {
    let (Some(acme), Some(map), Some(exp)) = (fixture(ACME), fixture(BLOB_MAP), expected()) else {
        return;
    };
    let dir = tmp_dir("pbi-ops-roles-acme-ols-");
    copy_dir(&acme, dir.path());
    let r = Runner::new();
    let doc = r
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"),
                     "blobMap": s(&map), "source": "query"}))
        .await;
    r.run(
        "security.role.create",
        json!({"docId": doc, "name": "Auditor"}),
    )
    .await;
    r.run(
        "security.role.setObjectPermission",
        json!({"docId": doc, "role": "Auditor", "table": "Customers",
               "columnPermissions": [{"column": "Email", "metadataPermission": "none"}]}),
    )
    .await;
    r.run(
        "security.role.setObjectPermission",
        json!({"docId": doc, "role": "Auditor", "table": "Web Sessions", "metadataPermission": "none"}),
    )
    .await;
    // Orders links Returns to Customers, Products, Stores and Date: hiding
    // it would break the chain, which Power BI refuses.
    let e = r
        .try_run(
            "security.role.setObjectPermission",
            json!({"docId": doc, "role": "Auditor", "table": "Orders", "metadataPermission": "none"}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, OpErrorCode::InvalidParams, "{e:?}");
    let out = r
        .run(
            "security.viewAs",
            json!({"docId": doc, "roles": ["Auditor"]}),
        )
        .await;
    let hidden = &out["viewAs"]["hiddenObjects"];
    assert_eq!(hidden["tables"], json!(["Web Sessions"]));
    assert_eq!(
        hidden["columns"],
        json!([{"table": "Customers", "name": "Email"}])
    );
    assert_eq!(table(&out, "Customers")["rows"], exp.rows("Customers"));
    assert!(
        out["tables"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["name"] != "Web Sessions")
    );

    let e = r
        .try_run(
            "dax.query",
            json!({"docId": doc, "query": "EVALUATE VALUES(Customers[Email])"}),
        )
        .await
        .unwrap_err();
    assert!(e.message.contains("Customers[Email]"), "{e:?}");
    let q = r
        .run(
            "dax.query",
            json!({"docId": doc, "query": "EVALUATE ROW(\"n\", COUNTROWS(VALUES(Customers[Segment])))"}),
        )
        .await;
    assert!(q["tables"][0]["rows"][0][0].as_i64().unwrap() > 0);

    let secured: Vec<&str> = hidden["measures"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["name"].as_str().unwrap())
        .collect();
    let all = r.run("measures.values", json!({"docId": doc})).await;
    let mut failed = 0;
    for (name, _, formatted) in exp.measures() {
        let m = all["measures"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["name"] == name)
            .unwrap();
        if m["table"] == "Web Sessions" || secured.contains(&name) {
            assert!(m["error"].is_string(), "{name}: {m}");
            failed += 1;
        } else {
            assert_eq!(m["formatted"], formatted, "{name}");
        }
    }
    assert!(failed >= 5, "{failed}");

    // Visuals: the Executive Summary's cards keep their values; the
    // Online Overview's session visuals (on Web Sessions) fail.
    let page = |report: &str, page: &str| json!({"docId": doc, "report": exp.report_name(report), "page": page});
    let summary = "Executive Summary";
    let overview = r.run("canvas.render", page("Overview", summary)).await;
    let svg = overview["svg"].as_str().unwrap();
    for measure in ["Total Sales", "Order Count", "Margin %", "Active Customers"] {
        let value = exp.card("Overview", summary, "kpis", measure);
        assert!(svg.contains(&format!(">{value}<")), "{measure}: no {value}");
    }
    let online = r
        .run("canvas.render", page("Online", "Online Overview"))
        .await;
    for key in ["devices", "sessions"] {
        let id = exp.visual_id("Online", "Online Overview", key);
        let visual = online["visuals"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["name"] == id.as_str())
            .unwrap();
        assert!(visual["error"].is_string(), "{key}: {visual}");
    }

    // Under no view, every value is back.
    r.run("security.viewAs", json!({"docId": doc, "roles": []}))
        .await;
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
}
