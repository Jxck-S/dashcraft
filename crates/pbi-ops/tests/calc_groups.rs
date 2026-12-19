//! Calculation groups (M11.1, docs/DESKTOP-PLAN.md): `model.calcGroup.*`
//! and `model.calcItem.*` through `Registry::execute`. Criterion 1: the
//! Acme Outfitters `Time Calc` group, deleted and recreated through the
//! commands with the example's lineage tags injected, saves byte-identical
//! to the committed file, and the calculation-group values of
//! `expected.json` come back without a refresh and after a reopen.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::collections::VecDeque;
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use common::{ACME, BLOB_MAP, Runner, copy_dir, expected, fixture, mini_pbip, tmp_dir};
use pbi_model::Model;
use pbi_session::{IdentifierGenerator, SessionOptions};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const TIME_CALC: &str = "AcmeOutfitters.SemanticModel/definition/tables/Time Calc.tmdl";

/// Hands out the queued identifiers in order (ADR-0014).
#[derive(Debug, Default)]
struct ScriptedIds {
    queue: Mutex<VecDeque<String>>,
    unexpected: AtomicUsize,
}

impl IdentifierGenerator for ScriptedIds {
    fn lineage_tag(&self) -> String {
        self.queue.lock().unwrap().pop_front().unwrap_or_else(|| {
            let n = self.unexpected.fetch_add(1, Ordering::Relaxed);
            format!("00000000-0000-4000-8000-{n:012x}")
        })
    }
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

/// The texts of the SVG group whose `data-hit` is `hit` (a visual).
fn group_texts(svg: &str, hit: &str) -> Vec<String> {
    let Some(at) = svg.find(&format!("data-hit=\"{hit}\"")) else {
        return Vec::new();
    };
    let start = svg[..at].rfind("<g").unwrap();
    let (mut depth, mut i, mut out) = (0usize, start, Vec::new());
    while i < svg.len() {
        let rest = &svg[i..];
        if rest.starts_with("<g ") || rest.starts_with("<g>") {
            depth += 1;
        } else if rest.starts_with("</g>") {
            depth -= 1;
            if depth == 0 {
                break;
            }
        } else if rest.starts_with("<text") {
            let open = rest.find('>').unwrap();
            let close = rest.find("</text>").unwrap();
            out.push(rest[open + 1..close].replace("&amp;", "&"));
        }
        i += rest.chars().next().unwrap().len_utf8();
    }
    out
}

/// The cards of `expected.json` under a calculation item (Time
/// Intelligence: Total Sales under Current, YTD, PY and YoY %), checked on
/// the rendered page, and the group's own values.
async fn assert_group_values(r: &Runner, doc: &str, exp: &common::Expected) {
    let group = &exp.0["calculationGroup"];
    let mut checked = 0;
    for report in exp.0["reports"].as_array().unwrap() {
        for page in report["pages"].as_array().unwrap() {
            let cards: Vec<&Value> = page["cards"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|c| c.get("calculationItem").is_some())
                .collect();
            if cards.is_empty() {
                continue;
            }
            let rendered = r
                .run(
                    "canvas.render",
                    json!({"docId": doc, "report": report["report"], "page": page["page"]}),
                )
                .await;
            let svg = rendered["svg"].as_str().unwrap();
            for card in cards {
                let item = card["calculationItem"].as_str().unwrap();
                let want = card["formatted"].as_str().unwrap();
                assert_eq!(group["items"][item]["formatted"], want, "{item}");
                let texts =
                    group_texts(svg, &format!("{}|visual", card["visual"].as_str().unwrap()));
                assert!(
                    texts.iter().any(|t| t == want),
                    "{item}: {want} in {texts:?}"
                );
                checked += 1;
            }
        }
    }
    assert_eq!(
        checked, 4,
        "the four calculation-item cards of expected.json"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn acme_time_calc_is_recreated_byte_identical() {
    let (Some(acme), Some(map), Some(exp)) = (fixture(ACME), fixture(BLOB_MAP), expected()) else {
        return;
    };
    let dir = tmp_dir("calc-groups-");
    copy_dir(&acme, dir.path());
    let pbip = dir.path().join("AcmeOutfitters.pbip");
    let committed = fs::read(dir.path().join(TIME_CALC)).unwrap();

    let ids = Arc::new(ScriptedIds::default());
    let r = Runner::new();
    r.ws.set_default_blob_map(Some(&map)).unwrap();
    let hook_ids = Arc::clone(&ids);
    r.ws.set_open_hook(Some(Arc::new(move |o: &mut SessionOptions| {
        o.identifiers = Some(hook_ids.clone() as Arc<dyn IdentifierGenerator>);
    })));
    let doc = r
        .open(json!({"path": pbip, "source": "query", "autoRefresh": false}))
        .await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    assert_group_values(&r, &doc, &exp).await;

    let before = model(&r, &doc);
    let table = before.table("Time Calc").unwrap().clone();
    let group = table.calculation_group.as_deref().unwrap().clone();
    let got = r
        .run(
            "model.calcGroup.get",
            json!({"docId": doc, "table": "Time Calc"}),
        )
        .await;
    assert_eq!(got["precedence"], 10);
    assert_eq!(got["column"], "Time Calculation");
    assert_eq!(got["items"].as_array().unwrap().len(), 4);

    let deleted = r
        .run(
            "model.calcGroup.delete",
            json!({"docId": doc, "table": "Time Calc"}),
        )
        .await;
    assert_eq!(deleted["changed"], true, "{deleted}");
    assert!(model(&r, &doc).table("Time Calc").is_none());

    // Recreate: the lineage tags in the order the command draws them
    // (table, name column, ordinal column).
    let tags: Vec<String> = std::iter::once(&table.lineage_tag)
        .chain(table.columns.iter().map(|c| &c.lineage_tag))
        .map(|t| t.clone().unwrap())
        .collect();
    ids.queue.lock().unwrap().extend(tags);
    let items: Vec<Value> = group
        .calculation_items
        .iter()
        .map(|i| {
            let mut item = json!({"name": i.name, "expression": i.expression});
            if let Some(d) = &i.description {
                item["description"] = json!(d);
            }
            if let Some(f) = &i.format_string_definition {
                item["formatStringDefinition"] = json!(f);
            }
            item
        })
        .collect();
    let created = r
        .run(
            "model.calcGroup.create",
            json!({
                "docId": doc,
                "name": table.name,
                "column": table.calculation_group_column().unwrap().name,
                "precedence": group.precedence,
                "description": table.description,
                "items": items,
            }),
        )
        .await;
    assert_eq!(created["changed"], true, "{created}");
    assert!(created.get("warnings").is_none(), "{created}");
    assert_eq!(ids.unexpected.load(Ordering::Relaxed), 0);
    assert!(ids.queue.lock().unwrap().is_empty());
    let mut want = got.clone();
    want["tableId"] = created["group"]["tableId"].clone();
    assert_eq!(created["group"], want);

    // The items' rows and values come back without a refresh.
    assert_group_values(&r, &doc, &exp).await;

    r.run("doc.save", json!({"docId": doc})).await;
    let saved = fs::read(dir.path().join(TIME_CALC)).unwrap();
    assert_eq!(
        String::from_utf8(saved).unwrap(),
        String::from_utf8(committed).unwrap()
    );

    // Save and reopen: the same group and values.
    let reopened = Runner::new();
    reopened.ws.set_default_blob_map(Some(&map)).unwrap();
    let doc2 = reopened
        .open(json!({"path": pbip, "source": "query", "autoRefresh": false}))
        .await;
    let refresh = reopened.run("data.refresh", json!({"docId": doc2})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    let again = reopened
        .run(
            "model.calcGroup.get",
            json!({"docId": doc2, "table": "Time Calc"}),
        )
        .await;
    let mut want = got.clone();
    want["tableId"] = again["tableId"].clone();
    assert_eq!(again, want);
    assert_group_values(&reopened, &doc2, &exp).await;
}

/// The mini project, loaded.
async fn mini(prefix: &str) -> (tempfile::TempDir, Runner, String) {
    let dir = tmp_dir(prefix);
    let pbip = mini_pbip(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    (dir, r, doc)
}

/// `[Total]` under `item` of group `table` (column `column`).
async fn total_under(r: &Runner, doc: &str, table: &str, column: &str, item: &str) -> Value {
    let out = r
        .run(
            "dax.query",
            json!({"docId": doc, "query": format!(
                "EVALUATE ROW(\"v\", CALCULATE([Total], '{table}'[{column}] = \"{item}\"))"
            )}),
        )
        .await;
    out["tables"][0]["rows"][0][0].clone()
}

/// The group's rows (`column`, ordinal), in the column's sort order.
async fn rows(r: &Runner, doc: &str, table: &str, column: &str) -> Value {
    let out = r
        .run(
            "dax.query",
            json!({"docId": doc, "query": format!(
                "EVALUATE '{table}' ORDER BY '{table}'[Ordinal]"
            )}),
        )
        .await;
    let t = &out["tables"][0];
    let names: Vec<String> = t["columns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap_or_default().to_owned())
        .collect();
    let at = names.iter().position(|n| n.contains(column)).unwrap();
    Value::Array(
        t["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row[at].clone())
            .collect(),
    )
}

fn item_names(out: &Value) -> Vec<(String, i64)> {
    out["group"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            (
                i["name"].as_str().unwrap().to_owned(),
                i["ordinal"].as_i64().unwrap(),
            )
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_group_has_desktops_shape_and_turns_on_discourage_implicit_measures() {
    let (_dir, r, doc) = mini("calc-groups-new-").await;
    assert!(!model(&r, &doc).discourage_implicit_measures);
    let out = r.run("model.calcGroup.create", json!({"docId": doc})).await;
    let g = &out["group"];
    assert_eq!(g["name"], "Calculation group", "{out}");
    assert_eq!(g["column"], "Name");
    assert_eq!(g["precedence"], 0);
    assert_eq!(g["discourageImplicitMeasures"], true);
    assert_eq!(
        g["items"],
        json!([{"name": "Calculation item", "expression": "SELECTEDMEASURE()", "ordinal": 0}])
    );
    let m = model(&r, &doc);
    let t = m.table("Calculation group").unwrap();
    // The mini model has no lineage tags, so the new objects get none.
    assert!(t.lineage_tag.is_none());
    let columns: Vec<_> = t
        .columns
        .iter()
        .map(|c| (c.name.as_str(), c.is_hidden, c.sort_by_column.as_deref()))
        .collect();
    assert_eq!(
        columns,
        [("Name", false, Some("Ordinal")), ("Ordinal", true, None)]
    );
    // Its row exists at once and the measure goes through its item.
    assert_eq!(
        rows(&r, &doc, "Calculation group", "Name").await,
        json!(["Calculation item"])
    );
    assert_eq!(
        total_under(&r, &doc, "Calculation group", "Name", "Calculation item").await,
        json!(common::MINI_TOTAL)
    );

    // One undo step removes the group and the option.
    let undo = r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(undo["changed"], true, "{undo}");
    let m = model(&r, &doc);
    assert!(m.table("Calculation group").is_none());
    assert!(!m.discourage_implicit_measures);
    r.run("doc.redo", json!({"docId": doc})).await;
    assert!(model(&r, &doc).discourage_implicit_measures);

    // A second group: the next name and precedence; a taken precedence is
    // refused.
    let second = r
        .run("model.calcGroup.create", json!({"docId": doc, "items": []}))
        .await;
    assert_eq!(second["group"]["name"], "Calculation group 2");
    assert_eq!(second["group"]["precedence"], 1);
    assert_eq!(second["group"]["items"], json!([]));
    let err = r
        .try_run(
            "model.calcGroup.create",
            json!({"docId": doc, "name": "Third", "precedence": 1}),
        )
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("already has precedence 1"),
        "{err}"
    );
    let err = r
        .try_run(
            "model.calcGroup.update",
            json!({"docId": doc, "table": "Calculation group 2", "precedence": 0}),
        )
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("already has precedence 0"),
        "{err}"
    );
    // Not a calculation group.
    let err = r
        .try_run(
            "model.calcItem.create",
            json!({"docId": doc, "table": "Sales", "name": "X", "expression": "1"}),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("not a calculation group"), "{err}");
    let err = r
        .try_run(
            "model.calcGroup.delete",
            json!({"docId": doc, "table": "Sales"}),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("not a calculation group"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn items_are_created_changed_moved_and_deleted_without_a_refresh() {
    let (dir, r, doc) = mini("calc-groups-items-").await;
    let base = json!({"docId": doc, "table": "Scale"});
    let with = |extra: Value| {
        let mut p = base.clone();
        p.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        p
    };
    r.run(
        "model.calcGroup.create",
        json!({"docId": doc, "name": "Scale", "column": "Factor", "precedence": 5,
               "items": [{"name": "One", "expression": "SELECTEDMEASURE()"}]}),
    )
    .await;
    let out = r
        .run(
            "model.calcItem.create",
            with(json!({"name": "Double", "expression": "SELECTEDMEASURE() * 2"})),
        )
        .await;
    assert_eq!(item_names(&out), [("One".into(), 0), ("Double".into(), 1)]);
    assert_eq!(
        total_under(&r, &doc, "Scale", "Factor", "Double").await,
        json!(2 * common::MINI_TOTAL)
    );
    let out = r
        .run(
            "model.calcItem.create",
            with(
                json!({"name": "Half", "expression": "SELECTEDMEASURE() / 2", "index": 0,
                        "formatStringDefinition": "\"0.0\""}),
            ),
        )
        .await;
    assert_eq!(
        item_names(&out),
        [("Half".into(), 0), ("One".into(), 1), ("Double".into(), 2)]
    );
    assert_eq!(
        rows(&r, &doc, "Scale", "Factor").await,
        json!(["Half", "One", "Double"])
    );

    // Change: the expression applies at once; a rename renames the row.
    let out = r
        .run(
            "model.calcItem.update",
            with(
                json!({"item": "double", "name": "Triple", "expression": "SELECTEDMEASURE() * 3",
                        "description": "Three times"}),
            ),
        )
        .await;
    assert_eq!(out["changed"], true);
    assert_eq!(out["group"]["items"][2]["description"], "Three times");
    assert_eq!(
        total_under(&r, &doc, "Scale", "Factor", "Triple").await,
        json!(3 * common::MINI_TOTAL)
    );
    // A DAX error is kept with a warning; a duplicate name is refused.
    let out = r
        .run(
            "model.calcItem.update",
            with(json!({"item": "One", "expression": "SELECTEDMEASURE( +"})),
        )
        .await;
    assert!(
        out["warnings"][0]
            .as_str()
            .unwrap()
            .contains("does not parse"),
        "{out}"
    );
    r.run("doc.undo", json!({"docId": doc})).await;
    let err = r
        .try_run(
            "model.calcItem.update",
            with(json!({"item": "One", "name": "half"})),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("calculation item 'Half'"), "{err}");
    let err = r
        .try_run(
            "model.calcItem.create",
            with(json!({"name": "X", "expression": " "})),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("is empty"), "{err}");

    // Move and delete renumber the ordinals; the rows follow.
    let out = r
        .run(
            "model.calcItem.move",
            with(json!({"item": "Triple", "index": 0})),
        )
        .await;
    assert_eq!(
        item_names(&out),
        [("Triple".into(), 0), ("Half".into(), 1), ("One".into(), 2)]
    );
    assert_eq!(
        rows(&r, &doc, "Scale", "Factor").await,
        json!(["Triple", "Half", "One"])
    );
    let out = r
        .run("model.calcItem.delete", with(json!({"item": "Half"})))
        .await;
    assert_eq!(item_names(&out), [("Triple".into(), 0), ("One".into(), 1)]);
    assert_eq!(
        rows(&r, &doc, "Scale", "Factor").await,
        json!(["Triple", "One"])
    );
    // Undo puts the item, its ordinal and its row back.
    r.run("doc.undo", json!({"docId": doc})).await;
    let got = r.run("model.calcGroup.get", base.clone()).await;
    let names: Vec<_> = got["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| (i["name"].as_str().unwrap(), i["ordinal"].as_i64().unwrap()))
        .collect();
    assert_eq!(names, [("Triple", 0), ("Half", 1), ("One", 2)]);
    assert_eq!(
        rows(&r, &doc, "Scale", "Factor").await,
        json!(["Triple", "Half", "One"])
    );

    // Group properties: description and selection expressions, set and
    // cleared.
    let out = r
        .run(
            "model.calcGroup.update",
            with(json!({"description": "Scaling", "precedence": 7,
                        "multipleOrEmptySelectionExpression": {"expression": "BLANK()"},
                        "noSelectionExpression": {"expression": "SELECTEDMEASURE() * 10",
                                                  "formatStringDefinition": "\"#,0\""}})),
        )
        .await;
    let g = &out["group"];
    assert_eq!(g["description"], "Scaling");
    assert_eq!(g["precedence"], 7);
    assert_eq!(
        g["noSelectionExpression"],
        json!({"expression": "SELECTEDMEASURE() * 10", "formatStringDefinition": "\"#,0\""})
    );
    let value = r
        .run(
            "dax.query",
            json!({"docId": doc, "query": "EVALUATE ROW(\"v\", [Total])"}),
        )
        .await;
    assert_eq!(
        value["tables"][0]["rows"][0][0],
        json!(10 * common::MINI_TOTAL)
    );

    // Save and reopen: the group round-trips.
    r.run("doc.save", json!({"docId": doc})).await;
    let tmdl = fs::read_to_string(
        dir.path()
            .join("Mini.SemanticModel/definition/tables/Scale.tmdl"),
    )
    .unwrap();
    assert!(
        tmdl.contains("\tcalculationGroup\n\t\tprecedence: 7\n"),
        "{tmdl}"
    );
    assert!(
        tmdl.contains("partition Scale = calculationGroup"),
        "{tmdl}"
    );
    let model_tmdl =
        fs::read_to_string(dir.path().join("Mini.SemanticModel/definition/model.tmdl")).unwrap();
    assert!(
        model_tmdl.contains("discourageImplicitMeasures"),
        "{model_tmdl}"
    );
    let r2 = Runner::new();
    let doc2 = r2
        .open(json!({"path": dir.path().join("Mini.pbip"), "autoRefresh": false}))
        .await;
    let again = r2
        .run(
            "model.calcGroup.get",
            json!({"docId": doc2, "table": "Scale"}),
        )
        .await;
    let mut want = g.clone();
    want["tableId"] = again["tableId"].clone();
    assert_eq!(again, want);
    // TMSL (a PBIT's DataModelSchema) too.
    let pbit = dir.path().join("Mini.pbit");
    r.run("convert.pbit", json!({"docId": doc, "outPath": pbit}))
        .await;
    let r3 = Runner::new();
    let doc3 = r3.open(json!({"path": pbit, "autoRefresh": false})).await;
    let again = r3
        .run(
            "model.calcGroup.get",
            json!({"docId": doc3, "table": "Scale"}),
        )
        .await;
    want["tableId"] = again["tableId"].clone();
    assert_eq!(again, want);

    // Clear the selection expressions; delete the group (dry run first).
    let out = r
        .run(
            "model.calcGroup.update",
            with(json!({"multipleOrEmptySelectionExpression": null,
                        "noSelectionExpression": null, "description": ""})),
        )
        .await;
    assert!(out["group"].get("noSelectionExpression").is_none(), "{out}");
    assert!(out["group"].get("description").is_none(), "{out}");
    let dry = r
        .run("model.calcGroup.delete", with(json!({"dryRun": true})))
        .await;
    assert_eq!(dry["changed"], false);
    assert_eq!(dry["kind"], "table");
    let gone = r.run("model.calcGroup.delete", base.clone()).await;
    assert_eq!(gone["changed"], true);
    assert!(model(&r, &doc).table("Scale").is_none());
    // Discourage implicit measures stays on, as in Desktop.
    assert!(model(&r, &doc).discourage_implicit_measures);
    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(
        total_under(&r, &doc, "Scale", "Factor", "Triple").await,
        json!(3 * common::MINI_TOTAL)
    );
}

/// A mini model with group `Calc` read from TMDL: items listed out of ordinal
/// order (Current 0, YTD 2, PY 1) and a no-selection expression carrying an
/// annotation and a property DashCraft does not type.
async fn mini_with_calc(prefix: &str) -> (tempfile::TempDir, Runner, String) {
    let dir = tmp_dir(prefix);
    let pbip = mini_pbip(dir.path());
    let def = dir.path().join("Mini.SemanticModel/definition");
    fs::write(
        def.join("model.tmdl"),
        "model Model\n\tculture: en-US\n\nref table Sales\nref table Calc\n",
    )
    .unwrap();
    fs::write(
        def.join("tables/Calc.tmdl"),
        "table Calc\n\
         \n\
         \tcalculationGroup\n\
         \t\tprecedence: 1\n\
         \n\
         \t\tnoSelectionExpression = SELECTEDMEASURE()\n\
         \t\t\tstate: ready\n\
         \n\
         \t\t\tannotation Note = keep\n\
         \n\
         \t\tcalculationItem Current = SELECTEDMEASURE()\n\
         \t\t\tordinal: 0\n\
         \n\
         \t\tcalculationItem YTD = SELECTEDMEASURE() * 3\n\
         \t\t\tordinal: 2\n\
         \n\
         \t\tcalculationItem PY = SELECTEDMEASURE() * 2\n\
         \t\t\tordinal: 1\n\
         \n\
         \tcolumn Item\n\
         \t\tdataType: string\n\
         \t\tsummarizeBy: none\n\
         \t\tsourceColumn: Name\n\
         \t\tsortByColumn: Ordinal\n\
         \n\
         \tcolumn Ordinal\n\
         \t\tdataType: int64\n\
         \t\tisHidden\n\
         \t\tsummarizeBy: sum\n\
         \t\tsourceColumn: Ordinal\n\
         \n\
         \tpartition Calc = calculationGroup\n\
         \t\tmode: import\n",
    )
    .unwrap();
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let refresh = r.run("data.refresh", json!({"docId": doc})).await;
    assert_eq!(refresh["ok"], true, "{refresh}");
    (dir, r, doc)
}

#[tokio::test(flavor = "multi_thread")]
async fn items_listed_out_of_ordinal_order_keep_their_ordinal_order() {
    let (dir, r, doc) = mini_with_calc("calc-groups-ordinals-").await;
    let pairs = |v: &[(&str, i64)]| -> Vec<(String, i64)> {
        v.iter().map(|(n, o)| ((*n).to_owned(), *o)).collect()
    };
    let out = r
        .run(
            "model.calcGroup.get",
            json!({"docId": doc, "table": "Calc"}),
        )
        .await;
    assert_eq!(
        item_names(&json!({"group": out})),
        pairs(&[("Current", 0), ("PY", 1), ("YTD", 2)])
    );

    // Adding at the end keeps the column's order instead of the file's.
    let out = r
        .run(
            "model.calcItem.create",
            json!({"docId": doc, "table": "Calc", "name": "Last", "expression": "SELECTEDMEASURE() * 4"}),
        )
        .await;
    assert_eq!(
        item_names(&out),
        pairs(&[("Current", 0), ("PY", 1), ("YTD", 2), ("Last", 3)])
    );
    assert_eq!(
        rows(&r, &doc, "Calc", "Item").await,
        json!(["Current", "PY", "YTD", "Last"])
    );
    r.run("doc.undo", json!({"docId": doc})).await;

    // Moving and deleting count positions in ordinal order too.
    let out = r
        .run(
            "model.calcItem.move",
            json!({"docId": doc, "table": "Calc", "item": "Current", "index": 1}),
        )
        .await;
    assert_eq!(
        item_names(&out),
        pairs(&[("PY", 0), ("Current", 1), ("YTD", 2)])
    );
    r.run("doc.undo", json!({"docId": doc})).await;
    let out = r
        .run(
            "model.calcItem.delete",
            json!({"docId": doc, "table": "Calc", "item": "Current"}),
        )
        .await;
    assert_eq!(item_names(&out), pairs(&[("PY", 0), ("YTD", 1)]));
    assert_eq!(
        total_under(&r, &doc, "Calc", "Item", "YTD").await,
        json!(3 * common::MINI_TOTAL)
    );
    r.run("doc.save", json!({"docId": doc})).await;
    let tmdl = fs::read_to_string(
        dir.path()
            .join("Mini.SemanticModel/definition/tables/Calc.tmdl"),
    )
    .unwrap();
    let py = tmdl.find("calculationItem PY").unwrap();
    let ytd = tmdl.find("calculationItem YTD").unwrap();
    assert!(py < ytd, "{tmdl}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_selection_expression_update_keeps_its_annotations_and_unknown_properties() {
    let (dir, r, doc) = mini_with_calc("calc-groups-selection-meta-").await;
    let before = model(&r, &doc);
    let selection = |m: &Model| {
        m.tables
            .iter()
            .find(|t| t.name == "Calc")
            .and_then(|t| t.calculation_group.as_ref())
            .and_then(|g| g.no_selection_expression.clone())
            .unwrap()
    };
    let old = selection(&before);
    assert_eq!(old.annotations.len(), 1);
    assert!(!old.extra.is_empty());

    let out = r
        .run(
            "model.calcGroup.update",
            json!({"docId": doc, "table": "Calc", "noSelectionExpression":
                   {"expression": "SELECTEDMEASURE() * 10", "formatStringDefinition": "\"0.0\""}}),
        )
        .await;
    assert_eq!(out["changed"], true);
    let new = selection(&model(&r, &doc));
    assert_eq!(new.expression, "SELECTEDMEASURE() * 10");
    assert_eq!(new.format_string_definition.as_deref(), Some("\"0.0\""));
    assert_eq!(new.annotations, old.annotations);
    assert_eq!(new.extra, old.extra);

    r.run("doc.save", json!({"docId": doc})).await;
    let tmdl = fs::read_to_string(
        dir.path()
            .join("Mini.SemanticModel/definition/tables/Calc.tmdl"),
    )
    .unwrap();
    assert!(
        tmdl.contains("noSelectionExpression = SELECTEDMEASURE() * 10"),
        "{tmdl}"
    );
    assert!(tmdl.contains("state: ready"), "{tmdl}");
    assert!(tmdl.contains("annotation Note = keep"), "{tmdl}");

    // Clearing still drops it.
    r.run(
        "model.calcGroup.update",
        json!({"docId": doc, "table": "Calc", "noSelectionExpression": null}),
    )
    .await;
    let m = model(&r, &doc);
    let group = m
        .tables
        .iter()
        .find(|t| t.name == "Calc")
        .and_then(|t| t.calculation_group.as_ref())
        .unwrap();
    assert!(group.no_selection_expression.is_none());
}
