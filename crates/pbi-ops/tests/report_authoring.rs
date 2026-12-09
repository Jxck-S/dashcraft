//! Strict TDD tests for the `report.visual.*` and `report.page.*` registry commands.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::{Runner, mini_pbip, tmp_dir};
use pbi_ops::OpErrorCode;
use serde_json::json;

#[tokio::test]
async fn report_authoring_commands_execute_undo_redo_and_save() {
    let dir = tmp_dir("ops-report-authoring-");
    let pbip = mini_pbip(dir.path());
    let runner = Runner::new();
    let doc_id = runner.open(json!({ "path": pbip.to_string_lossy() })).await;

    // 1. Inspect visual wells without a document error.
    let wells = runner
        .run(
            "report.visual.wells",
            json!({ "visualType": "clusteredColumnChart" }),
        )
        .await;
    assert_eq!(wells["hasSeriesYExclusion"], true);
    let roles: Vec<&str> = wells["wells"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["role"].as_str().unwrap())
        .collect();
    assert_eq!(roles, vec!["Category", "Series", "Y"]);

    // 2. Add page (auto-named cleanly) & rename it.
    let added_page = runner
        .run("report.page.add", json!({ "docId": doc_id }))
        .await;
    let page_name = added_page["page"].as_str().unwrap().to_owned();
    assert_eq!(added_page["displayName"], "Page 1");

    let renamed = runner
        .run(
            "report.page.rename",
            json!({ "docId": doc_id, "page": page_name, "displayName": "Summary View" }),
        )
        .await;
    assert_eq!(renamed["displayName"], "Summary View");

    // 3. Add a chart visual and bind fields.
    let added_visual = runner
        .run(
            "report.visual.add",
            json!({
                "docId": doc_id,
                "page": page_name,
                "visualType": "clusteredColumnChart",
                "x": 32,
                "y": 48,
                "width": 440,
                "height": 280
            }),
        )
        .await;
    let visual = added_visual["visual"].as_str().unwrap().to_owned();

    runner
        .run(
            "report.visual.addField",
            json!({
                "docId": doc_id,
                "page": page_name,
                "visual": visual,
                "role": "Category",
                "field": "Sales[Region]"
            }),
        )
        .await;
    // Measure rejected on Category.
    let err = runner
        .try_run(
            "report.visual.addField",
            json!({
                "docId": doc_id,
                "page": page_name,
                "visual": visual,
                "role": "Category",
                "field": "[Total]"
            }),
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, OpErrorCode::InvalidParams);

    let bound = runner
        .run(
            "report.visual.addField",
            json!({
                "docId": doc_id,
                "page": page_name,
                "visual": visual,
                "role": "Y",
                "field": "[Total]"
            }),
        )
        .await;
    assert_eq!(bound["fields"].as_array().unwrap().len(), 2);

    // 4. Move/changeType/removeField.
    let moved = runner
        .run(
            "report.visual.moveField",
            json!({
                "docId": doc_id,
                "page": page_name,
                "visual": visual,
                "role": "Category",
                "index": 0,
                "toRole": "Series"
            }),
        )
        .await;
    assert_eq!(moved["fields"][1]["role"], "Series");

    let changed = runner
        .run(
            "report.visual.changeType",
            json!({
                "docId": doc_id,
                "page": page_name,
                "visual": visual,
                "visualType": "pieChart"
            }),
        )
        .await;
    // Pie chart has no Series well: only Y survives.
    assert_eq!(changed["fields"].as_array().unwrap().len(), 1);
    assert_eq!(changed["fields"][0]["role"], "Y");

    let removed = runner
        .run(
            "report.visual.removeField",
            json!({
                "docId": doc_id,
                "page": page_name,
                "visual": visual,
                "role": "Y",
                "index": 0
            }),
        )
        .await;
    assert!(removed["fields"].as_array().unwrap().is_empty());

    // 5. Save in place, reopen cleanly, undo delete visual/page.
    let saved = runner.run("doc.save", json!({ "docId": doc_id })).await;
    assert!(
        saved["written"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p.as_str().unwrap().contains(&visual))
    );

    runner
        .run(
            "report.visual.delete",
            json!({ "docId": doc_id, "page": page_name, "visual": visual }),
        )
        .await;
    runner
        .run(
            "report.page.delete",
            json!({ "docId": doc_id, "page": page_name }),
        )
        .await;

    // Cannot delete the last remaining page when only one is left after deleting others.
    runner
        .run(
            "report.page.delete",
            json!({ "docId": doc_id, "page": "Details" }),
        )
        .await;
    let last_err = runner
        .try_run(
            "report.page.delete",
            json!({ "docId": doc_id, "page": "Overview" }),
        )
        .await
        .unwrap_err();
    assert_eq!(last_err.code, OpErrorCode::InvalidParams);

    // Undo deletes cleanly.
    runner.run("doc.undo", json!({ "docId": doc_id })).await;
    runner.run("doc.undo", json!({ "docId": doc_id })).await;
    let pages = runner.run("report.pages", json!({ "docId": doc_id })).await;
    assert_eq!(pages["pages"].as_array().unwrap().len(), 3);

    // Page and visual names become folder names on save: unsafe ones are refused.
    for (id, params) in [
        (
            "report.visual.add",
            json!({ "docId": doc_id, "page": "Overview", "visualType": "card", "name": "../evil" }),
        ),
        ("report.page.add", json!({ "docId": doc_id, "name": "a/b" })),
    ] {
        let err = runner.try_run(id, params).await.unwrap_err();
        assert_eq!(err.code, OpErrorCode::InvalidParams, "{id}");
    }
}

#[tokio::test]
async fn resize_from_the_top_left_is_one_undo_step() {
    let dir = tmp_dir("ops-report-resize-");
    let pbip = mini_pbip(dir.path());
    let runner = Runner::new();
    let doc_id = runner.open(json!({ "path": pbip.to_string_lossy() })).await;
    let position = |visuals: &serde_json::Value| {
        let v = visuals["visuals"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["name"] == "total")
            .unwrap();
        let p = &v["position"];
        (
            p["x"].clone(),
            p["y"].clone(),
            p["width"].clone(),
            p["height"].clone(),
        )
    };
    let query = json!({ "docId": doc_id, "page": "Overview" });
    let before = position(&runner.run("report.visuals", query.clone()).await);

    let resized = runner
        .run(
            "report.visual.resize",
            json!({ "docId": doc_id, "page": "Overview", "visual": "total",
                    "x": 4, "y": 6, "width": 210, "height": 120 }),
        )
        .await;
    assert_eq!(resized["changed"], true);
    let after = position(&runner.run("report.visuals", query.clone()).await);
    assert_eq!(after, (json!(4.0), json!(6.0), json!(210.0), json!(120.0)));

    runner.run("doc.undo", json!({ "docId": doc_id })).await;
    assert_eq!(position(&runner.run("report.visuals", query).await), before);
}
