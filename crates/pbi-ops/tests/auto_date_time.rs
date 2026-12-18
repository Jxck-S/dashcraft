//! Auto date/time (M10.9) through `Registry::execute`: `model.autoDateTime.set`
//! creates Power BI Desktop's hidden local date tables for the eligible date
//! columns of a small project, computes them, joins date/times on their date
//! and removes them again; undo/redo, save, reopen and recovery keep the
//! exact objects; the Acme Outfitters values hold with the option on.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{ACME, BLOB_MAP, Runner, copy_dir, expected, fixture, tmp_dir};
use pbi_ops::recovery::RecoveryStore;
use pbi_ops::{Registry, Workspace};
use pbi_session::{SequentialIdentifiers, SessionOptions};
use serde_json::{Value, json};

const MODEL_TMDL: &str = "Shop.SemanticModel/definition/model.tmdl";
const ORDERS_TMDL: &str = "Shop.SemanticModel/definition/tables/Orders.tmdl";
const DATES_TMDL: &str = "Shop.SemanticModel/definition/tables/Dates.tmdl";
const RELATIONSHIPS_TMDL: &str = "Shop.SemanticModel/definition/relationships.tmdl";
const BY_YEAR: &str = "Shop.Report/definition/pages/sales/visuals/byyear/visual.json";
const SEED: u32 = 0xda7e;

/// GUID `n` of [`SequentialIdentifiers`] seeded with [`SEED`].
fn g(n: u64) -> String {
    format!("{SEED:08x}-0000-4000-8000-{n:012x}")
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// A small PBIP project: `Orders` (five orders from 2023-11 to 2024-03 with
/// an order date, a ship date with a time of day and a due date related to
/// `Dates`) and `Dates`, a calculated table marked as the date table.
fn shop_pbip(root: &Path) -> PathBuf {
    write(
        root,
        "Shop.pbip",
        r#"{"version": "1.0", "artifacts": [{"report": {"path": "Shop.Report"}}]}"#,
    );
    write(
        root,
        "Shop.Report/definition.pbir",
        r#"{"version": "4.0", "datasetReference": {"byPath": {"path": "../Shop.SemanticModel"}}}"#,
    );
    write(
        root,
        "Shop.Report/definition/version.json",
        r#"{"$schema": "https://developer.microsoft.com/json-schemas/fabric/item/report/definition/versionMetadata/1.0.0/schema.json", "version": "2.0.0"}"#,
    );
    write(
        root,
        "Shop.Report/definition/report.json",
        r#"{"$schema": "https://developer.microsoft.com/json-schemas/fabric/item/report/definition/report/3.0.0/schema.json"}"#,
    );
    write(
        root,
        "Shop.Report/definition/pages/pages.json",
        r#"{"pageOrder": ["sales"], "activePageName": "sales"}"#,
    );
    write(
        root,
        "Shop.Report/definition/pages/sales/page.json",
        r#"{"name": "sales", "displayName": "Sales", "displayOption": "FitToPage", "width": 640, "height": 360}"#,
    );
    // Amount by OrderDate's auto date/time hierarchy (Year, then Quarter),
    // as Desktop writes it.
    write(
        root,
        BY_YEAR,
        r#"{
  "$schema": "https://developer.microsoft.com/json-schemas/fabric/item/report/definition/visualContainer/2.4.0/schema.json",
  "name": "byyear",
  "position": {"x": 10, "y": 10, "z": 0, "width": 300, "height": 200, "tabOrder": 0},
  "visual": {
    "visualType": "clusteredColumnChart",
    "query": {"queryState": {
      "Category": {"projections": [
        {"field": {"HierarchyLevel": {"Expression": {"Hierarchy": {"Expression": {"PropertyVariationSource": {"Expression": {"SourceRef": {"Entity": "Orders"}}, "Name": "Variation", "Property": "OrderDate"}}, "Hierarchy": "Date Hierarchy"}}, "Level": "Year"}},
         "queryRef": "Orders.OrderDate.Variation.Date Hierarchy.Year", "nativeQueryRef": "OrderDate Year", "active": true},
        {"field": {"HierarchyLevel": {"Expression": {"Hierarchy": {"Expression": {"PropertyVariationSource": {"Expression": {"SourceRef": {"Entity": "Orders"}}, "Name": "Variation", "Property": "OrderDate"}}, "Hierarchy": "Date Hierarchy"}}, "Level": "Quarter"}},
         "queryRef": "Orders.OrderDate.Variation.Date Hierarchy.Quarter", "nativeQueryRef": "OrderDate Quarter"}
      ]},
      "Y": {"projections": [
        {"field": {"Measure": {"Expression": {"SourceRef": {"Entity": "Orders"}}, "Property": "Total Amount"}},
         "queryRef": "Orders.Total Amount", "nativeQueryRef": "Total Amount"}
      ]}
    }}
  }
}"#,
    );
    write(
        root,
        "Shop.SemanticModel/definition.pbism",
        r#"{"version": "4.2", "settings": {}}"#,
    );
    write(
        root,
        "Shop.SemanticModel/definition/database.tmdl",
        "database\n\tcompatibilityLevel: 1567\n",
    );
    write(
        root,
        MODEL_TMDL,
        "model Model\n\tculture: en-US\n\nannotation __PBI_TimeIntelligenceEnabled = 0\n\n\
         ref table Orders\nref table Dates\n",
    );
    let rows = [
        (
            "2023, 11, 5, 0, 0",
            "2023, 11, 7, 14, 30",
            "2023, 12, 5",
            100,
        ),
        (
            "2023, 12, 20, 0, 0",
            "2023, 12, 22, 9, 15",
            "2024, 1, 19",
            200,
        ),
        ("2024, 1, 10, 0, 0", "2024, 1, 11, 18, 0", "2024, 2, 9", 300),
        ("2024, 2, 29, 0, 0", "2024, 3, 4, 8, 45", "2024, 3, 30", 400),
        ("2024, 3, 15, 0, 0", "2024, 3, 18, 0, 0", "2024, 4, 14", 500),
    ];
    let rows: Vec<String> = rows
        .iter()
        .enumerate()
        .map(|(i, (order, ship, due, amount))| {
            format!(
                "{{{}, #datetime({order}, 0), #datetime({ship}, 0), #datetime({due}, 0, 0, 0), {amount}}}",
                i + 1
            )
        })
        .collect();
    let column = |name: &str, n: u32, data_type: &str, format: &str, by: &str, set_by: &str| {
        format!(
            "\tcolumn {name}\n\t\tdataType: {data_type}\n\t\tformatString: {format}\n\t\t\
             lineageTag: 5a0f0000-0000-4000-8000-{n:012}\n\t\tsummarizeBy: {by}\n\t\t\
             sourceColumn: {name}\n\n\t\tannotation SummarizationSetBy = {set_by}\n\n"
        )
    };
    let orders = format!(
        "table Orders\n\tlineageTag: 5a0f0000-0000-4000-8000-000000000001\n\n\
         \tmeasure 'Total Amount' = SUM(Orders[Amount])\n\t\tformatString: 0\n\t\t\
         lineageTag: 5a0f0000-0000-4000-8000-000000000002\n\n{}{}{}{}{}\
         \tpartition Orders = m\n\t\tmode: import\n\t\tsource =\n\t\t\t\tlet\n\t\t\t\t    \
         Source = #table(type table [OrderId = Int64.Type, OrderDate = datetime, ShipDate = datetime, DueDate = datetime, Amount = Int64.Type], {{{}}})\n\
         \t\t\t\tin\n\t\t\t\t    Source\n",
        column("OrderId", 3, "int64", "0", "none", "User"),
        column("OrderDate", 4, "dateTime", "Long Date", "none", "Automatic"),
        column(
            "ShipDate",
            5,
            "dateTime",
            "General Date",
            "none",
            "Automatic"
        ),
        column("DueDate", 6, "dateTime", "Long Date", "none", "Automatic"),
        column("Amount", 7, "int64", "0", "sum", "Automatic"),
        rows.join(", ")
    );
    write(root, ORDERS_TMDL, &orders);
    write(
        root,
        DATES_TMDL,
        "table Dates\n\tdataCategory: Time\n\tlineageTag: 5a0f0000-0000-4000-8000-000000000008\n\n\
         \tcolumn Date\n\t\tdataType: dateTime\n\t\tisKey\n\t\tformatString: Long Date\n\t\t\
         lineageTag: 5a0f0000-0000-4000-8000-000000000009\n\t\tsummarizeBy: none\n\t\t\
         isNameInferred\n\t\tsourceColumn: [Date]\n\n\t\tannotation SummarizationSetBy = Automatic\n\n\
         \tpartition Dates = calculated\n\t\tmode: import\n\t\t\
         source = CALENDAR(DATE(2023, 1, 1), DATE(2024, 12, 31))\n",
    );
    write(
        root,
        RELATIONSHIPS_TMDL,
        "relationship 5a0f0000-0000-4000-8000-000000000010\n\tfromColumn: Orders.DueDate\n\t\
         toColumn: Dates.Date\n",
    );
    root.join("Shop.pbip")
}

/// Every file of the project, by path relative to `root` (`/`-separated).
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

fn sequential(r: &Runner) {
    r.ws.set_open_hook(Some(Arc::new(|o: &mut SessionOptions| {
        o.identifiers = Some(Arc::new(SequentialIdentifiers::new(SEED)));
    })));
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

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| a.iter().map(|s| s.as_str().unwrap().to_owned()).collect())
        .unwrap_or_default()
}

fn columns(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .map(|c| {
                    format!(
                        "{}[{}]",
                        c["table"].as_str().unwrap(),
                        c["column"].as_str().unwrap()
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

fn model_tables(r: &Runner, doc: &str) -> Vec<String> {
    let doc = r.ws.get(doc).unwrap();
    let document = doc.session().document();
    document
        .model
        .as_ref()
        .unwrap()
        .tables
        .iter()
        .map(|t| t.name.clone())
        .collect()
}

/// The local date tables of `OrderDate` and `ShipDate` and the template, as
/// the injected identifiers name them.
fn names() -> (String, String, String) {
    (
        format!("DateTableTemplate_{}", g(1)),
        format!("LocalDateTable_{}", g(16)),
        format!("LocalDateTable_{}", g(32)),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn turning_auto_date_time_on_creates_computes_and_saves_desktop_local_date_tables() {
    let dir = tmp_dir("autodate-");
    let pbip = shop_pbip(dir.path());
    let original = files(dir.path());
    let r = Runner::new();
    sequential(&r);
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    let (template, order_local, ship_local) = names();

    let state = r.run("model.autoDateTime.get", json!({"docId": doc})).await;
    assert_eq!(
        (
            &state["enabled"],
            &state["annotation"],
            &state["localDateTables"]
        ),
        (&json!(false), &json!(false), &json!([])),
        "{state}"
    );
    assert_eq!(
        columns(&state["eligibleColumns"]),
        ["Orders[OrderDate]", "Orders[ShipDate]"],
        "not the many side of a relationship nor a date table: {state}"
    );

    let on = r
        .run(
            "model.autoDateTime.set",
            json!({"docId": doc, "enabled": true}),
        )
        .await;
    assert_eq!(
        (&on["changed"], &on["enabled"], &on["dirty"]),
        (&json!(true), &json!(true), &json!(true))
    );
    assert_eq!(
        strings(&on["createdTables"]),
        [template.clone(), order_local.clone(), ship_local.clone()]
    );
    assert_eq!(
        columns(&on["columns"]),
        ["Orders[OrderDate]", "Orders[ShipDate]"]
    );
    let recalculated: Vec<&str> = on["recalculated"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["status"]["state"] == "ok")
        .filter_map(|c| c["table"].as_str())
        .collect();
    for table in [&template, &order_local, &ship_local] {
        assert!(
            recalculated.contains(&table.as_str()),
            "{table} computed: {on}"
        );
    }
    assert_eq!(
        model_tables(&r, &doc),
        [
            template.as_str(),
            "Orders",
            "Dates",
            order_local.as_str(),
            ship_local.as_str()
        ]
    );

    // The local tables span whole years; date/times join on their date.
    let count = |t: &str| format!("COUNTROWS('{t}')");
    assert_eq!(scalar(&r, &doc, &count(&order_local)).await, json!(731));
    assert_eq!(scalar(&r, &doc, &count(&ship_local)).await, json!(731));
    assert_eq!(scalar(&r, &doc, &count(&template)).await, json!(1));
    assert_eq!(
        scalar(
            &r,
            &doc,
            &format!("CALCULATE([Total Amount], '{order_local}'[Year] = 2024)")
        )
        .await,
        json!(1200)
    );
    assert_eq!(
        scalar(
            &r,
            &doc,
            &format!("CALCULATE([Total Amount], '{order_local}'[Quarter] = \"Qtr 4\")")
        )
        .await,
        json!(300)
    );
    assert_eq!(
        scalar(
            &r,
            &doc,
            &format!("CALCULATE(COUNTROWS(Orders), '{ship_local}'[Month] = \"March\")")
        )
        .await,
        json!(2),
        "a ship date at 08:45 joins its date"
    );

    // A chart drilled to the Year level of OrderDate's variation groups by
    // the local date table: it renders and exports per year.
    let page = r
        .run("render.page", json!({"docId": doc, "page": "Sales"}))
        .await;
    assert_eq!(page["ok"], true, "{}", page["visuals"]);
    let data = r
        .run(
            "export.visualData",
            json!({"docId": doc, "visual": "byyear"}),
        )
        .await;
    assert_eq!(data["warnings"], json!([]), "{data}");
    let csv = data["csv"].as_str().unwrap().replace("\r\n", "\n");
    assert!(csv.contains("2023,300\n2024,1200"), "{csv}");
    let state = r.run("model.autoDateTime.get", json!({"docId": doc})).await;
    assert_eq!(
        (
            &state["enabled"],
            &state["template"],
            &state["eligibleColumns"]
        ),
        (&json!(true), &json!(template), &json!([])),
        "{state}"
    );
    assert_eq!(
        state["localDateTables"],
        json!([
            {"table": "Orders", "column": "OrderDate", "localTable": order_local, "hierarchy": "Date Hierarchy",
             "levels": ["Year", "Quarter", "Month", "Day"], "relationship": g(31)},
            {"table": "Orders", "column": "ShipDate", "localTable": ship_local, "hierarchy": "Date Hierarchy",
             "levels": ["Year", "Quarter", "Month", "Day"], "relationship": g(47)}
        ])
    );

    // Turning it on again changes nothing.
    let again = r
        .run(
            "model.autoDateTime.set",
            json!({"docId": doc, "enabled": true}),
        )
        .await;
    assert_eq!(
        (&again["changed"], &again["revision"]),
        (&json!(false), &on["revision"])
    );

    // One undo step each way; redo brings back the same objects.
    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(model_tables(&r, &doc), ["Orders", "Dates"]);
    let state = r.run("model.autoDateTime.get", json!({"docId": doc})).await;
    assert_eq!(state["enabled"], json!(false));
    r.run("doc.redo", json!({"docId": doc})).await;
    assert_eq!(
        model_tables(&r, &doc),
        [
            template.as_str(),
            "Orders",
            "Dates",
            order_local.as_str(),
            ship_local.as_str()
        ]
    );
    assert_eq!(scalar(&r, &doc, &count(&order_local)).await, json!(731));

    // The save writes Desktop's files and leaves the others byte for byte.
    let out = r.run("doc.save", json!({"docId": doc})).await;
    let local_file = |t: &str| format!("Shop.SemanticModel/definition/tables/{t}.tmdl");
    let mut written = strings(&out["written"]);
    written.sort();
    let mut want = vec![
        MODEL_TMDL.to_owned(),
        RELATIONSHIPS_TMDL.to_owned(),
        local_file(&template),
        local_file(&order_local),
        local_file(&ship_local),
        ORDERS_TMDL.to_owned(),
    ];
    want.sort();
    assert_eq!(written, want, "{out}");
    let saved = files(dir.path());
    for (path, bytes) in &original {
        if !want.contains(path) {
            assert_eq!(saved.get(path), Some(bytes), "{path} is unchanged");
        }
    }
    let text = |rel: &str| String::from_utf8(saved[rel].clone()).unwrap();
    assert_eq!(
        text(MODEL_TMDL),
        format!(
            "model Model\n\tculture: en-US\n\nannotation __PBI_TimeIntelligenceEnabled = 1\n\n\
             ref table {template}\nref table Orders\nref table Dates\nref table {order_local}\n\
             ref table {ship_local}\n"
        )
    );
    let local = text(&local_file(&order_local));
    assert!(
        local.starts_with(&format!(
            "table {order_local}\n\tisHidden\n\tshowAsVariationsOnly\n\tlineageTag: {}\n\n\tcolumn Date\n",
            g(17)
        )),
        "{local}"
    );
    assert!(
        local.ends_with(&format!(
            "\tpartition {order_local}-{} = calculated\n\t\tmode: import\n\t\t\
             source = Calendar(Date(Year(MIN('Orders'[OrderDate])), 1, 1), Date(Year(MAX('Orders'[OrderDate])), 12, 31))\n\n\t\
             annotation __PBI_LocalDateTable = true\n",
            g(30)
        )),
        "{local}"
    );
    assert!(
        text(&local_file(&template)).contains("\tisHidden\n\tisPrivate\n"),
        "the template is private"
    );
    assert_eq!(
        text(RELATIONSHIPS_TMDL),
        format!(
            "relationship 5a0f0000-0000-4000-8000-000000000010\n\tfromColumn: Orders.DueDate\n\t\
             toColumn: Dates.Date\n\n\
             relationship {}\n\tjoinOnDateBehavior: datePartOnly\n\tfromColumn: Orders.OrderDate\n\t\
             toColumn: {order_local}.Date\n\n\
             relationship {}\n\tjoinOnDateBehavior: datePartOnly\n\tfromColumn: Orders.ShipDate\n\t\
             toColumn: {ship_local}.Date\n",
            g(31),
            g(47)
        )
    );
    assert!(
        text(ORDERS_TMDL).contains(&format!(
            "\t\tsourceColumn: OrderDate\n\n\t\tvariation Variation\n\t\t\tisDefault\n\t\t\t\
             relationship: {}\n\t\t\tdefaultHierarchy: {order_local}.'Date Hierarchy'\n\n\t\t\
             annotation SummarizationSetBy = Automatic\n",
            g(31)
        )),
        "{}",
        text(ORDERS_TMDL)
    );

    // A reopen reads the tables back and computes them.
    let fresh = Runner::new();
    let reopened = fresh.open(json!({"path": pbip})).await;
    let state = fresh
        .run("model.autoDateTime.get", json!({"docId": reopened}))
        .await;
    assert_eq!(
        state["localDateTables"].as_array().unwrap().len(),
        2,
        "{state}"
    );
    assert_eq!(
        scalar(
            &fresh,
            &reopened,
            &format!("CALCULATE([Total Amount], '{order_local}'[Year] = 2023)")
        )
        .await,
        json!(300)
    );
    let out = fresh.run("doc.save", json!({"docId": reopened})).await;
    assert_eq!(
        out["written"],
        json!([]),
        "a no-op save writes nothing: {out}"
    );

    // Off removes the tables, relationships and variations: the project is
    // the original again.
    let off = fresh
        .run(
            "model.autoDateTime.set",
            json!({"docId": reopened, "enabled": false}),
        )
        .await;
    assert_eq!(
        strings(&off["removedTables"]),
        [template.clone(), order_local.clone(), ship_local.clone()]
    );
    assert_eq!(
        columns(&off["columns"]),
        ["Orders[OrderDate]", "Orders[ShipDate]"]
    );
    assert_eq!(model_tables(&fresh, &reopened), ["Orders", "Dates"]);
    let off_again = fresh
        .run(
            "model.autoDateTime.set",
            json!({"docId": reopened, "enabled": false}),
        )
        .await;
    assert_eq!(off_again["changed"], json!(false));
    fresh.run("doc.save", json!({"docId": reopened})).await;
    assert_eq!(files(dir.path()), original);
}

/// The local date table and relationship of `column` in a
/// `model.autoDateTime.get` output.
fn local_of(state: &Value, column: &str) -> (String, String) {
    let entry = state["localDateTables"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["column"] == column)
        .unwrap_or_else(|| panic!("{column} has a local date table: {state}"));
    (
        entry["localTable"].as_str().unwrap().to_owned(),
        entry["relationship"].as_str().unwrap().to_owned(),
    )
}

fn assert_recalculated_ok(out: &Value) {
    for r in out["recalculated"].as_array().into_iter().flatten() {
        assert_eq!(r["status"]["state"], "ok", "{out}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_a_date_column_or_table_deletes_its_local_date_tables() {
    let dir = tmp_dir("autodate-delete-");
    let pbip = shop_pbip(dir.path());
    let r = Runner::new();
    sequential(&r);
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    r.run("data.refresh", json!({"docId": doc})).await;
    r.run(
        "model.column.create",
        json!({"docId": doc, "table": "Orders", "name": "PromisedDate",
               "expression": "Orders[OrderDate] + 7", "dataType": "dateTime"}),
    )
    .await;
    r.run(
        "model.autoDateTime.set",
        json!({"docId": doc, "enabled": true}),
    )
    .await;
    let state = r.run("model.autoDateTime.get", json!({"docId": doc})).await;
    let (order_local, order_relationship) = local_of(&state, "OrderDate");
    let (ship_local, _) = local_of(&state, "ShipDate");
    let (promised_local, _) = local_of(&state, "PromisedDate");
    let template = state["template"].as_str().unwrap().to_owned();

    // The relationship and table of a variation go only with their column.
    let before = model_tables(&r, &doc);
    for (id, params) in [
        (
            "model.relationship.delete",
            json!({"docId": doc, "name": order_relationship}),
        ),
        (
            "model.table.delete",
            json!({"docId": doc, "table": order_local}),
        ),
    ] {
        let err = r.try_run(id, params).await.unwrap_err();
        assert!(
            err.message
                .contains("auto date/time table of Orders[OrderDate]"),
            "{id}: {err}"
        );
    }
    assert_eq!(model_tables(&r, &doc), before);

    // A calculated date column takes its local date table along, with no
    // cascade: nothing visible uses it, and the hidden table is not a
    // dependent that breaks.
    let dry = r
        .run(
            "model.column.delete",
            json!({"docId": doc, "table": "Orders", "column": "PromisedDate", "dryRun": true}),
        )
        .await;
    assert_eq!(
        (&dry["dependents"], &dry["requiresCascade"]),
        (&json!([]), &json!(false)),
        "{dry}"
    );
    let out = r
        .run(
            "model.column.delete",
            json!({"docId": doc, "table": "Orders", "column": "PromisedDate"}),
        )
        .await;
    assert_eq!(out["changed"], true, "{out}");
    assert!(
        strings(&out["removed"]).contains(&format!("auto date/time table '{promised_local}'")),
        "{out}"
    );
    assert_recalculated_ok(&out);
    assert!(!model_tables(&r, &doc).contains(&promised_local));
    let state = r.run("model.autoDateTime.get", json!({"docId": doc})).await;
    assert_eq!(
        state["localDateTables"].as_array().unwrap().len(),
        2,
        "{state}"
    );

    // A table takes its columns' local date tables along: nothing refers to
    // the deleted table any more.
    let dry = r
        .run(
            "model.table.delete",
            json!({"docId": doc, "table": "Orders", "dryRun": true}),
        )
        .await;
    assert!(
        !dry["dependents"].to_string().contains("LocalDateTable_"),
        "{dry}"
    );
    let out = r
        .run(
            "model.table.delete",
            json!({"docId": doc, "table": "Orders"}),
        )
        .await;
    let removed = strings(&out["removed"]);
    for local in [&order_local, &ship_local] {
        assert!(
            removed.contains(&format!("auto date/time table '{local}'")),
            "{out}"
        );
    }
    assert_recalculated_ok(&out);
    assert_eq!(model_tables(&r, &doc), [template.as_str(), "Dates"]);
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");

    // Undo puts them back with their data; redo deletes them again.
    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(
        model_tables(&r, &doc),
        [
            template.as_str(),
            "Orders",
            "Dates",
            order_local.as_str(),
            ship_local.as_str()
        ]
    );
    assert_eq!(
        scalar(&r, &doc, &format!("COUNTROWS('{order_local}')")).await,
        json!(731)
    );
    r.run("doc.redo", json!({"docId": doc})).await;

    // The save leaves no local date table behind, and the project reopens.
    r.run("doc.save", json!({"docId": doc})).await;
    let tables = dir.path().join("Shop.SemanticModel/definition/tables");
    for local in [&order_local, &ship_local, &promised_local] {
        assert!(!tables.join(format!("{local}.tmdl")).exists(), "{local}");
    }
    let r2 = Runner::new();
    let reopened = r2.open(json!({"path": pbip})).await;
    assert_eq!(model_tables(&r2, &reopened), [template.as_str(), "Dates"]);
    let refresh = r2.run("data.refresh", json!({"docId": reopened})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
}

/// A calculated table's new expression can leave out a date column with a
/// local date table: the local table and its relationship go with it in the
/// same undo step. A user's table that is only named `LocalDateTable_…` is
/// not auto date/time's: it is listed like any other, gets a local date
/// table of its own and stays when the table it is related to is deleted or
/// the option is turned off.
#[tokio::test(flavor = "multi_thread")]
async fn table_updates_take_local_date_tables_along_and_look_alikes_stay() {
    const FISCAL: &str = "LocalDateTable_Fiscal";
    let dir = tmp_dir("autodate-update-");
    let pbip = shop_pbip(dir.path());
    let r = Runner::new();
    sequential(&r);
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    r.run("data.refresh", json!({"docId": doc})).await;
    for (name, expression) in [
        ("Cal", "CALENDAR(DATE(2020, 1, 1), DATE(2020, 1, 31))"),
        (
            "Periods",
            "SELECTCOLUMNS(CALENDAR(DATE(2021, 1, 1), DATE(2021, 1, 31)), \"Period\", [Date])",
        ),
        (
            FISCAL,
            "SELECTCOLUMNS(CALENDAR(DATE(2021, 1, 1), DATE(2021, 1, 31)), \"Day\", [Date], \"Period End\", EOMONTH([Date], 0))",
        ),
    ] {
        r.run(
            "model.table.create",
            json!({"docId": doc, "name": name, "expression": expression}),
        )
        .await;
    }
    r.run(
        "model.relationship.create",
        json!({"docId": doc, "from": {"table": FISCAL, "column": "Day"},
               "to": {"table": "Periods", "column": "Period"}}),
    )
    .await;
    let explorer = |out: &Value, kind: &str| -> Vec<String> {
        out["sections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["kind"] == kind)
            .unwrap()["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["name"].as_str().unwrap().to_owned())
            .collect()
    };
    r.run(
        "model.autoDateTime.set",
        json!({"docId": doc, "enabled": true}),
    )
    .await;
    let state = r.run("model.autoDateTime.get", json!({"docId": doc})).await;
    let (cal_local, _) = local_of(&state, "Date");
    let (periods_local, _) = local_of(&state, "Period");
    let (fiscal_local, _) = local_of(&state, "Period End");
    let listed = r.run("model.explorer", json!({"docId": doc})).await;
    assert!(
        explorer(&listed, "tables").contains(&FISCAL.to_owned()),
        "{listed}"
    );
    assert!(
        explorer(&listed, "relationships")
            .iter()
            .any(|n| n.contains(FISCAL)),
        "{listed}"
    );

    let out = r
        .run(
            "model.table.update",
            json!({"docId": doc, "table": "Cal", "expression": "ROW(\"N\", 1)"}),
        )
        .await;
    assert_eq!(strings(&out["removedColumns"]), ["Date"], "{out}");
    assert_recalculated_ok(&out);
    assert!(!model_tables(&r, &doc).contains(&cal_local));
    let state = r.run("model.autoDateTime.get", json!({"docId": doc})).await;
    assert!(!state.to_string().contains(&cal_local), "{state}");
    r.run("doc.undo", json!({"docId": doc})).await;
    assert!(model_tables(&r, &doc).contains(&cal_local));
    assert_eq!(
        scalar(&r, &doc, &format!("COUNTROWS('{cal_local}')")).await,
        json!(366)
    );
    r.run("doc.redo", json!({"docId": doc})).await;
    assert!(!model_tables(&r, &doc).contains(&cal_local));

    let out = r
        .run(
            "model.table.delete",
            json!({"docId": doc, "table": "Periods"}),
        )
        .await;
    assert!(
        strings(&out["removed"]).contains(&format!("auto date/time table '{periods_local}'")),
        "{out}"
    );
    assert!(
        !strings(&out["removed"]).contains(&format!("auto date/time table '{FISCAL}'")),
        "{out}"
    );
    let tables = model_tables(&r, &doc);
    assert!(
        tables.contains(&FISCAL.to_owned()) && tables.contains(&fiscal_local),
        "{tables:?}"
    );

    let off = r
        .run(
            "model.autoDateTime.set",
            json!({"docId": doc, "enabled": false}),
        )
        .await;
    assert!(
        !strings(&off["removedTables"]).contains(&FISCAL.to_owned()),
        "{off}"
    );
    assert_eq!(model_tables(&r, &doc), ["Orders", "Dates", "Cal", FISCAL]);
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
}

#[tokio::test(flavor = "multi_thread")]
async fn identifiers_are_injectable_and_checked() {
    let dir = tmp_dir("autodate-ids-");
    let pbip = shop_pbip(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let err = r
        .try_run(
            "model.autoDateTime.set",
            json!({"docId": doc, "enabled": true, "identifiers": ["x'y"]}),
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, pbi_ops::OpErrorCode::InvalidParams, "{err:?}");
    let ids: Vec<String> = (1..=47)
        .map(|n| format!("D10BC129-7E77-4C5A-B3DD-{n:012X}"))
        .collect();
    let on = r
        .run(
            "model.autoDateTime.set",
            json!({"docId": doc, "enabled": true, "identifiers": ids}),
        )
        .await;
    assert_eq!(
        strings(&on["createdTables"]),
        [
            "DateTableTemplate_d10bc129-7e77-4c5a-b3dd-000000000001",
            "LocalDateTable_d10bc129-7e77-4c5a-b3dd-000000000010",
            "LocalDateTable_d10bc129-7e77-4c5a-b3dd-000000000020"
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn recovery_replays_the_same_local_date_tables() {
    let dir = tmp_dir("autodate-recovery-");
    let pbip = shop_pbip(dir.path());
    let store = dir.path().join("store");
    let runner = || {
        let ws = Workspace::new();
        ws.set_recovery(Some(RecoveryStore::new(&store)));
        Runner::with(Registry::default_catalog(), ws)
    };
    let before = {
        let r = runner();
        let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
        r.run(
            "model.autoDateTime.set",
            json!({"docId": doc, "enabled": true}),
        )
        .await;
        model_tables(&r, &doc)
    };
    assert!(
        before.iter().any(|t| t.starts_with("LocalDateTable_")),
        "{before:?}"
    );
    let r = runner();
    let list = r.run("doc.recovery.list", json!({})).await;
    let id = list["journals"][0]["recoveryId"].clone();
    let restored = r
        .run("doc.recovery.restore", json!({"recoveryId": id}))
        .await;
    assert_eq!(restored["replayed"], json!(1), "{restored}");
    let doc = restored["docId"].as_str().unwrap();
    assert_eq!(model_tables(&r, doc), before, "the same random GUIDs");
}

/// The example's row counts and measure values are the same with the
/// option off (its default) and on.
#[tokio::test(flavor = "multi_thread")]
async fn acme_values_hold_with_auto_date_time_on() {
    let (Some(acme), Some(map), Some(exp)) = (fixture(ACME), fixture(BLOB_MAP), expected()) else {
        eprintln!("SKIP: {ACME} missing");
        return;
    };
    let dir = tmp_dir("autodate-acme-");
    copy_dir(&acme, dir.path());
    let r = Runner::new();
    let doc = r
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"), "blobMap": map}))
        .await;
    let state = r.run("model.autoDateTime.get", json!({"docId": doc})).await;
    assert_eq!(state["enabled"], json!(false), "{state}");
    let explorer = |out: &Value, kind: &str| -> Vec<String> {
        let section = out["sections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["kind"] == kind)
            .unwrap();
        section["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["name"].as_str().unwrap().to_owned())
            .collect()
    };
    let before = r.run("model.explorer", json!({"docId": doc})).await;
    let on = r
        .run(
            "model.autoDateTime.set",
            json!({"docId": doc, "enabled": true}),
        )
        .await;
    assert!(on["createdTables"].as_array().unwrap().len() > 1, "{on}");
    // Desktop never shows the hidden tables in the Model explorer or a layout.
    let after = r.run("model.explorer", json!({"docId": doc})).await;
    for kind in ["tables", "relationships"] {
        assert_eq!(explorer(&after, kind), explorer(&before, kind), "{kind}");
    }
    let layout = r
        .run(
            "model.diagram.update",
            json!({"docId": doc, "operations": [
                {"type": "createLayout", "tables": [{"table": "Customers", "x": 0, "y": 0}], "related": true}
            ]}),
        )
        .await;
    let nodes: Vec<String> = layout["diagram"]["layouts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["isDefault"] == false)
        .map(|l| {
            l["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .map(|n| n["table"].as_str().unwrap().to_owned())
                .collect()
        })
        .unwrap_or_default();
    assert!(
        nodes.contains(&"Orders".to_owned())
            && !nodes.iter().any(|t| t.starts_with("LocalDateTable_")),
        "{nodes:?}"
    );
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    let table = |name: &str| {
        refresh["tables"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == name)
            .unwrap_or_else(|| panic!("no table {name}"))
            .clone()
    };
    for (name, rows) in exp.row_counts() {
        assert_eq!(table(name)["rows"], rows, "{name}");
    }
    let all = r.run("measures.values", json!({"docId": doc})).await;
    assert_eq!(all["ok"], true);
    let measure = |name: &str| {
        all["measures"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["name"] == name)
            .unwrap_or_else(|| panic!("no measure {name}"))
            .clone()
    };
    for (name, _, formatted) in exp.measures() {
        assert_eq!(measure(name)["formatted"], formatted, "{name}");
    }
    r.run(
        "model.autoDateTime.set",
        json!({"docId": doc, "enabled": false}),
    )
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

/// A date column whose type changes away from date loses its local date
/// table, the relationship to it and its variation in the same undo step
/// (no blank-year hierarchy or dangling table is left behind); undo puts
/// them back with their data.
#[tokio::test(flavor = "multi_thread")]
async fn retyping_a_date_column_away_from_date_deletes_its_local_date_table() {
    let (Some(acme), Some(map)) = (fixture(ACME), fixture(BLOB_MAP)) else {
        eprintln!("SKIP: {ACME} missing");
        return;
    };
    let dir = tmp_dir("autodate-retype-");
    copy_dir(&acme, dir.path());
    let r = Runner::new();
    let doc = r
        .open(json!({"path": dir.path().join("AcmeOutfitters.pbip"), "blobMap": map}))
        .await;
    r.run(
        "model.autoDateTime.set",
        json!({"docId": doc, "enabled": true}),
    )
    .await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    let state = r.run("model.autoDateTime.get", json!({"docId": doc})).await;
    let (local, _) = local_of(&state, "Join Date");
    let listed = state["localDateTables"].as_array().unwrap().len();
    let rows = scalar(&r, &doc, &format!("COUNTROWS('{local}')")).await;
    let joined = |r: &Runner| {
        let doc = r.ws.get(&doc).unwrap();
        let document = doc.session().document();
        document
            .model
            .as_ref()
            .unwrap()
            .relationships
            .iter()
            .any(|rel| {
                rel.from.table == "Customers"
                    && rel.from.column == "Join Date"
                    && rel.to.table.starts_with("LocalDateTable_")
            })
    };
    assert!(joined(&r));

    let out = r
        .run(
            "model.column.update",
            json!({"docId": doc, "table": "Customers", "column": "Join Date", "dataType": "string"}),
        )
        .await;
    assert_eq!(out["changed"], true, "{out}");
    let state = r.run("model.autoDateTime.get", json!({"docId": doc})).await;
    let entries = state["localDateTables"].as_array().unwrap();
    assert_eq!(entries.len(), listed - 1, "{state}");
    assert!(
        !entries.iter().any(|e| e["column"] == "Join Date"),
        "{state}"
    );
    assert!(!model_tables(&r, &doc).contains(&local));
    assert!(!joined(&r));
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");

    r.run("doc.undo", json!({"docId": doc})).await;
    let state = r.run("model.autoDateTime.get", json!({"docId": doc})).await;
    assert_eq!(local_of(&state, "Join Date").0, local);
    assert!(joined(&r));
    assert_eq!(
        scalar(&r, &doc, &format!("COUNTROWS('{local}')")).await,
        rows
    );
    r.run("doc.redo", json!({"docId": doc})).await;
    assert!(!model_tables(&r, &doc).contains(&local));
    assert!(!joined(&r));
}
