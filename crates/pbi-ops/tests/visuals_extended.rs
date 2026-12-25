//! DashCraft's own visual types (`dashcraft…`) through `Registry::execute`:
//! each one added to a page of the Acme Outfitters example, its wells filled
//! with `report.visual.addField`, one of its options set with
//! `report.visual.setProperty`, and rendered with `render.visual` by its
//! own renderer, without errors and with the option changing the render.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::{ACME, BLOB_MAP, PBIP, Runner, fixture};
use serde_json::{Value, json};

/// A visual type, its fields by well, and an option with a new value.
struct Case {
    visual_type: &'static str,
    fields: &'static [(&'static str, &'static str)],
    option: (&'static str, &'static str, Value),
}

fn cases() -> Vec<Case> {
    vec![
        Case {
            visual_type: "dashcraftSpec",
            fields: &[
                ("category", "Stores[Region]"),
                ("values", "Orders[Total Sales]"),
                ("values", "Orders[Total Cost]"),
            ],
            option: (
                "spec",
                "json",
                json!(r#"{"marks": [{"type": "line", "y": "value"}]}"#),
            ),
        },
        Case {
            visual_type: "dashcraftHistogram",
            fields: &[("values", "Orders[Line Amount]")],
            option: ("bins", "count", json!(20)),
        },
        Case {
            visual_type: "dashcraftBulletChart",
            fields: &[
                ("category", "Stores[Region]"),
                ("value", "Orders[Total Sales]"),
                ("target", "Targets[Target]"),
            ],
            option: ("style", "vertical", json!(true)),
        },
        Case {
            visual_type: "dashcraftBoxPlot",
            fields: &[
                ("category", "Stores[Region]"),
                ("sample", "Date[Month]"),
                ("value", "Orders[Total Sales]"),
            ],
            option: ("box", "violin", json!(true)),
        },
        Case {
            visual_type: "dashcraftDumbbellChart",
            fields: &[
                ("category", "Products[Category]"),
                ("start", "Orders[Total Cost]"),
                ("end", "Orders[Total Sales]"),
            ],
            option: ("style", "slope", json!(true)),
        },
        Case {
            visual_type: "dashcraftOrgChart",
            fields: &[
                ("id", "Products[Product Name]"),
                ("parent", "Products[Category]"),
                ("value", "Orders[Total Sales]"),
            ],
            option: ("tree", "leftToRight", json!(true)),
        },
        Case {
            visual_type: "dashcraftVennDiagram",
            fields: &[("item", "Orders[Customer ID]"), ("set", "Orders[Status]")],
            option: ("labels", "show", json!(false)),
        },
        Case {
            visual_type: "dashcraftMarimekkoChart",
            fields: &[
                ("category", "Stores[Region]"),
                ("series", "Stores[Channel]"),
                ("value", "Orders[Total Sales]"),
            ],
            option: ("columns", "widthAxis", json!(true)),
        },
        Case {
            visual_type: "dashcraftCalendarHeatmap",
            fields: &[("date", "Date[Date]"), ("value", "Orders[Total Sales]")],
            option: ("range", "sundayFirst", json!(true)),
        },
        Case {
            visual_type: "dashcraftSankeyDiagram",
            fields: &[
                ("source", "Stores[Region]"),
                ("destination", "Products[Category]"),
                ("weight", "Orders[Total Sales]"),
            ],
            option: ("links", "colorBy", json!("destination")),
        },
        Case {
            visual_type: "dashcraftScatterChart",
            fields: &[
                ("details", "Stores[Store Name]"),
                ("x", "Orders[Total Sales]"),
                ("y", "Orders[Total Cost]"),
                ("size", "Orders[Order Count]"),
            ],
            option: ("trend", "show", json!(true)),
        },
        Case {
            visual_type: "dashcraftLineAreaChart",
            fields: &[
                ("axis", "Date[Month]"),
                ("series", "Stores[Channel]"),
                ("value", "Orders[Total Sales]"),
            ],
            option: ("area", "show", json!(true)),
        },
        Case {
            visual_type: "dashcraftWaterfallChart",
            fields: &[
                ("category", "Products[Category]"),
                ("values", "Orders[Gross Margin]"),
            ],
            option: ("waterfall", "orientation", json!("horizontal")),
        },
        Case {
            visual_type: "dashcraftGaugeKpi",
            fields: &[
                ("value", "Orders[Total Sales]"),
                ("target", "Targets[Target]"),
            ],
            option: ("gauge", "needle", json!(true)),
        },
    ]
}

/// The visual's SVG after checking that it rendered without a query error
/// or a warning.
async fn render(r: &Runner, at: &Value) -> String {
    let out = r.run("render.visual", at.clone()).await;
    let status = &out["visuals"][0];
    assert_eq!(out["ok"], true, "{at}: {status}");
    assert_eq!(status["status"], "ok", "{at}: {status}");
    out["svg"].as_str().unwrap().to_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn every_dashcraft_type_is_added_bound_formatted_and_rendered() {
    let (Some(pbip), Some(map)) = (fixture(PBIP), fixture(BLOB_MAP)) else {
        eprintln!("SKIP: {ACME} missing");
        return;
    };
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "blobMap": map})).await;
    let page = r.run("report.page.add", json!({"docId": doc})).await["page"]
        .as_str()
        .unwrap()
        .to_owned();
    for case in cases() {
        let t = case.visual_type;
        let wells = r.run("report.visual.wells", json!({"visualType": t})).await;
        let roles: Vec<&str> = wells["wells"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w["role"].as_str().unwrap())
            .collect();
        let added = r
            .run(
                "report.visual.add",
                json!({"docId": doc, "page": page, "visualType": t,
                       "x": 20, "y": 20, "width": 640, "height": 400}),
            )
            .await;
        let visual = added["visual"].as_str().unwrap().to_owned();
        let at = json!({"docId": doc, "page": page, "visual": visual});
        let with = |extra: Value| {
            let mut p = at.clone();
            for (k, v) in extra.as_object().unwrap() {
                p[k] = v.clone();
            }
            p
        };
        for (role, field) in case.fields {
            assert!(roles.contains(role), "{t}: no well {role} in {roles:?}");
            r.run(
                "report.visual.addField",
                with(json!({"role": role, "field": field})),
            )
            .await;
        }

        let before = render(&r, &at).await;
        let class = format!(
            "pbi-dashcraft-{}",
            t.strip_prefix("dashcraft").unwrap().to_ascii_lowercase()
        );
        assert!(before.contains(&class), "{t} was not drawn by its renderer");

        let (object, property, value) = &case.option;
        let catalog = r.run("report.visual.formatCatalog", at.clone()).await;
        let id = format!("{object}.{property}");
        let descriptor = catalog["properties"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == id.as_str())
            .unwrap_or_else(|| panic!("{t}: no property {id}"));
        assert_eq!(descriptor["status"], "implemented", "{t} {id}");
        let set = r
            .run(
                "report.visual.setProperty",
                with(json!({"object": object, "property": property, "value": value})),
            )
            .await;
        assert_eq!(set["changed"], true, "{t} {id}: {set}");
        let after = render(&r, &at).await;
        assert!(after.contains(&class), "{t} after {id}");
        assert!(
            !after.contains("display this spec"),
            "{t}: {id} was refused"
        );
        assert_ne!(before, after, "{t}: {id} does not change the render");
    }
    let visuals = r
        .run("report.visuals", json!({"docId": doc, "page": page}))
        .await;
    assert_eq!(visuals["visuals"].as_array().unwrap().len(), cases().len());
}

#[tokio::test(flavor = "multi_thread")]
async fn dashcraft_types_refuse_unknown_options_and_wells() {
    let Some(pbip) = fixture(PBIP) else {
        eprintln!("SKIP: {ACME} missing");
        return;
    };
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let page = r.run("report.page.add", json!({"docId": doc})).await["page"]
        .as_str()
        .unwrap()
        .to_owned();
    let visual = r
        .run(
            "report.visual.add",
            json!({"docId": doc, "page": page, "visualType": "dashcraftHistogram"}),
        )
        .await["visual"]
        .as_str()
        .unwrap()
        .to_owned();
    let at = json!({"docId": doc, "page": page, "visual": visual});
    let mut bad_well = at.clone();
    bad_well["role"] = json!("Category");
    bad_well["field"] = json!("Stores[Region]");
    assert!(r.try_run("report.visual.addField", bad_well).await.is_err());
    for (property, value) in [
        ("count", json!(0)),
        ("count", json!(500)),
        ("nope", json!(1)),
    ] {
        let mut p = at.clone();
        p["object"] = json!("bins");
        p["property"] = json!(property);
        p["value"] = value.clone();
        let err = r.try_run("report.visual.setProperty", p).await;
        assert!(err.is_err(), "bins.{property} = {value}");
    }
}
