//! M10.4 measure properties through `Registry::execute` on a temporary PBIP
//! project: Desktop's Format controls (`model.format.*` and the `format` of
//! `model.measure.update` / `model.column.update`) write Desktop's format
//! strings, dynamic format strings format cards, KPIs set and remove, and
//! each edit undoes, saves in place and reopens.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use common::{MINI_TOTAL, Runner, mini_pbip, tmp_dir};
use pbi_ops::{OpError, OpErrorCode};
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

/// The files `doc.save` changed: every other file stays byte-identical.
fn changed(before: &BTreeMap<String, Vec<u8>>, after: &BTreeMap<String, Vec<u8>>) -> Vec<String> {
    assert_eq!(
        before.keys().collect::<Vec<_>>(),
        after.keys().collect::<Vec<_>>()
    );
    before
        .iter()
        .filter(|(k, v)| after[*k] != **v)
        .map(|(k, _)| k.clone())
        .collect()
}

fn error_code(result: Result<Value, OpError>) -> OpErrorCode {
    result.expect_err("the command must fail").code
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

async fn measure(r: &Runner, doc: &str, name: &str) -> Value {
    let out = r.run("model.measures", json!({"docId": doc})).await;
    out["measures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == name)
        .cloned()
        .unwrap_or_else(|| panic!("no measure {name}: {out}"))
}

async fn amount_column(r: &Runner, doc: &str) -> Value {
    let out = r.run("model.tables", json!({"docId": doc})).await;
    out["tables"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "Sales")
        .and_then(|t| t["columns"].as_array())
        .and_then(|c| c.iter().find(|c| c["name"] == "Amount"))
        .cloned()
        .unwrap()
}

async fn formatted(r: &Runner, doc: &str, name: &str) -> Value {
    let out = r
        .run(
            "dax.evaluateMeasure",
            json!({"docId": doc, "measure": name}),
        )
        .await;
    out["measure"]["formatted"].clone()
}

fn dax_text(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

#[tokio::test(flavor = "multi_thread")]
async fn format_controls_write_desktop_strings_and_read_them_back() {
    let dir = tmp_dir("format-controls-");
    let pbip = mini_pbip(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip})).await;

    for (format, string, hint, kind, decimals, thousands) in [
        (
            json!({"kind": "currency"}),
            Some(r"\$#,0.00;(\$#,0.00);\$#,0.00"),
            Some(r#"{"currencyCulture":"en-US"}"#),
            "currency",
            json!(2),
            true,
        ),
        (
            json!({"kind": "currency", "currency": "de-DE", "decimals": 0}),
            Some(r"#,0 \€;-#,0 \€;#,0 \€"),
            Some(r#"{"currencyCulture":"de-DE"}"#),
            "currency",
            json!(0),
            true,
        ),
        (
            json!({"kind": "currency", "currency": "en-GB", "thousands": false, "decimals": 1}),
            Some(r"\£0.0;-\£0.0;\£0.0"),
            Some(r#"{"currencyCulture":"en-GB"}"#),
            "currency",
            json!(1),
            false,
        ),
        (
            json!({"kind": "wholeNumber", "thousands": true}),
            Some("#,0"),
            None,
            "wholeNumber",
            json!(0),
            true,
        ),
        (
            json!({"kind": "decimalNumber", "decimals": 3}),
            Some("0.000"),
            None,
            "decimalNumber",
            json!(3),
            false,
        ),
        (
            json!({"kind": "percentage", "decimals": 1}),
            Some("0.0%"),
            None,
            "percentage",
            json!(1),
            false,
        ),
        (
            json!({"kind": "scientific"}),
            Some("0.00E+000"),
            None,
            "scientific",
            json!(2),
            false,
        ),
        (
            json!({"kind": "general"}),
            None,
            Some(r#"{"isGeneralNumber":true}"#),
            "general",
            Value::Null,
            false,
        ),
        (
            json!({"kind": "dateTime", "formatString": "Long Date"}),
            Some("Long Date"),
            None,
            "dateTime",
            Value::Null,
            false,
        ),
    ] {
        let built = r
            .run("model.format.describe", json!({"format": format}))
            .await;
        assert_eq!(
            (
                built["formatString"].as_str(),
                built["formatHint"].as_str(),
                built["kind"].as_str().unwrap(),
                &built["decimals"],
                &built["thousands"],
            ),
            (string, hint, kind, &decimals, &json!(thousands)),
            "{format}"
        );
        // The controls read the string back, without and with the hint.
        if let Some(s) = string {
            let read = r
                .run("model.format.describe", json!({"formatString": s}))
                .await;
            assert_eq!(read["kind"], kind, "{s}");
            assert_eq!(read["decimals"], decimals, "{s}");
        }
    }
    let custom = r
        .run(
            "model.format.describe",
            json!({"formatString": "0.0,,\"M\""}),
        )
        .await;
    assert_eq!(custom["kind"], "custom");
    let auto = r
        .run(
            "model.format.describe",
            json!({"formatString": r"\$#,0.###############;(\$#,0.###############);\$#,0.###############"}),
        )
        .await;
    assert_eq!(
        (&auto["kind"], &auto["currency"], &auto.get("decimals")),
        (&json!("currency"), &json!("en-US"), &None)
    );

    for format in [
        json!({"kind": "wholeNumber", "decimals": 2}),
        json!({"kind": "decimalNumber", "decimals": 16}),
        json!({"kind": "currency", "currency": "xx-XX"}),
        json!({"kind": "percentage", "currency": "en-US"}),
        json!({"kind": "scientific", "thousands": true}),
        json!({"kind": "custom"}),
        json!({"kind": "decimalNumber", "formatString": "0.0"}),
    ] {
        let out = r
            .try_run("model.format.describe", json!({"format": format}))
            .await;
        assert_eq!(error_code(out), OpErrorCode::InvalidParams, "{format}");
    }
    let both = json!({"formatString": "0", "format": {"kind": "general"}});
    assert_eq!(
        error_code(r.try_run("model.format.describe", both).await),
        OpErrorCode::InvalidParams
    );

    // Each currency's format string formats with FORMAT like its example,
    // each date/time preset like its sample.
    let catalog = r.run("model.format.catalog", json!({})).await;
    let currencies = catalog["currencies"].as_array().unwrap();
    assert!(currencies.len() >= 30, "{catalog}");
    for c in currencies {
        let fs = c["formatString"].as_str().unwrap();
        let text = scalar(&r, &doc, &format!("FORMAT(123, {})", dax_text(fs))).await;
        let example = c["example"].as_str().unwrap().replace("123", "123.00");
        assert_eq!(text, json!(example), "{}", c["tag"]);
        let read = r
            .run("model.format.describe", json!({"formatString": fs}))
            .await;
        assert_eq!(read["kind"], "currency", "{fs}");
    }
    assert_eq!(
        scalar(
            &r,
            &doc,
            &format!(
                "FORMAT(-1234.5, {})",
                dax_text(r"\$#,0.00;(\$#,0.00);\$#,0.00")
            )
        )
        .await,
        json!("($1,234.50)")
    );
    let date_times = catalog["dateTimeFormats"].as_array().unwrap();
    assert!(!date_times.is_empty());
    for f in date_times {
        let fs = f["formatString"].as_str().unwrap();
        let text = scalar(
            &r,
            &doc,
            &format!(
                "FORMAT(DATE(2001, 3, 14) + TIME(13, 30, 55), {})",
                dax_text(fs)
            ),
        )
        .await;
        assert_eq!(text, f["sample"], "{fs}");
    }
    let kinds: Vec<&str> = catalog["kinds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["kind"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        [
            "general",
            "wholeNumber",
            "decimalNumber",
            "currency",
            "percentage",
            "scientific",
            "dateTime",
            "custom"
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn measure_and_column_formats_undo_save_and_reopen() {
    let dir = tmp_dir("measure-format-");
    let pbip = mini_pbip(dir.path());
    let original = files(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip})).await;
    let update = |params: Value| r.try_run("model.measure.update", params);

    let out = r
        .run(
            "model.measure.update",
            json!({"docId": doc, "table": "Sales", "measure": "Total", "format": {"kind": "currency"}}),
        )
        .await;
    assert_eq!(
        (&out["changed"], &out["revision"]),
        (&json!(true), &json!(1))
    );
    assert_eq!(
        measure(&r, &doc, "Total").await["formatString"],
        r"\$#,0.00;(\$#,0.00);\$#,0.00"
    );
    assert_eq!(formatted(&r, &doc, "Total").await, "$1,830.00");

    let out = r
        .run(
            "model.measure.update",
            json!({"docId": doc, "table": "Sales", "measure": "Total", "format": {"kind": "general"}}),
        )
        .await;
    assert_eq!(out["revision"], 2);
    assert_eq!(measure(&r, &doc, "Total").await.get("formatString"), None);
    assert_eq!(formatted(&r, &doc, "Total").await, "1830");

    for params in [
        json!({"format": {"kind": "general"}, "formatString": "0"}),
        json!({"format": {"kind": "currency", "currency": "xx-XX"}}),
        json!({"format": {"kind": "general", "decimals": 2, "extra": 1}}),
    ] {
        let mut params = params;
        params["docId"] = json!(doc);
        params["measureId"] = measure(&r, &doc, "Total").await["id"].clone();
        assert_eq!(
            error_code(update(params.clone()).await),
            OpErrorCode::InvalidParams,
            "{params}"
        );
    }

    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(
        measure(&r, &doc, "Total").await["formatString"],
        r"\$#,0.00;(\$#,0.00);\$#,0.00"
    );
    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(measure(&r, &doc, "Total").await["formatString"], "0");
    r.run("doc.redo", json!({"docId": doc})).await;

    // Columns: number presets for numbers only, checked against a new type.
    let column = |params: Value| r.try_run("model.column.update", params);
    let out = r
        .run(
            "model.column.update",
            json!({"docId": doc, "table": "Sales", "column": "Amount", "format": {"kind": "percentage", "decimals": 1}}),
        )
        .await;
    assert_eq!(out["changed"], true, "{out}");
    assert_eq!(amount_column(&r, &doc).await["formatString"], "0.0%");
    for params in [
        json!({"column": "Item", "format": {"kind": "dateTime", "formatString": "Long Date"}}),
        json!({"column": "Item", "format": {"kind": "currency"}}),
        json!({"column": "Amount", "dataType": "string", "format": {"kind": "wholeNumber"}}),
        json!({"column": "Amount", "formatString": "0", "format": {"kind": "wholeNumber"}}),
    ] {
        let mut params = params;
        params["docId"] = json!(doc);
        params["table"] = json!("Sales");
        assert_eq!(
            error_code(column(params.clone()).await),
            OpErrorCode::InvalidParams,
            "{params}"
        );
    }
    // The same through doc.applyEdits.
    let out = r
        .run(
            "doc.applyEdits",
            json!({"docId": doc, "edits": [
                {"type": "updateColumn", "table": "Sales", "column": "Amount",
                    "format": {"kind": "wholeNumber", "thousands": true}},
                {"type": "updateMeasure", "table": "Sales", "measure": "Total",
                    "format": {"kind": "currency", "currency": "de-DE", "decimals": 0}},
            ]}),
        )
        .await;
    assert_eq!(out["changed"], true, "{out}");
    assert_eq!(amount_column(&r, &doc).await["formatString"], "#,0");
    assert_eq!(formatted(&r, &doc, "Total").await, "1,830 €");

    let out = r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(out["written"], json!([SALES_TMDL]), "{out}");
    let saved = files(dir.path());
    assert_eq!(changed(&original, &saved), [SALES_TMDL]);
    let text = String::from_utf8(saved[SALES_TMDL].clone()).unwrap();
    for line in [
        "\tmeasure Total = SUM(Sales[Amount])\n\t\tformatString: #,0 \\€;-#,0 \\€;#,0 \\€\n",
        "\t\tannotation PBI_FormatHint = {\"currencyCulture\":\"de-DE\"}\n",
        "\t\tdataType: int64\n\t\tformatString: #,0\n",
    ] {
        assert!(text.contains(line), "{line:?} in\n{text}");
    }

    let fresh = Runner::new();
    let reopened = fresh.open(json!({"path": pbip})).await;
    let total = measure(&fresh, &reopened, "Total").await;
    let read = fresh
        .run(
            "model.format.describe",
            json!({"formatString": total["formatString"], "formatHint": "{\"currencyCulture\":\"de-DE\"}"}),
        )
        .await;
    assert_eq!(
        (&read["kind"], &read["currency"], &read["decimals"]),
        (&json!("currency"), &json!("de-DE"), &json!(0))
    );
    assert_eq!(formatted(&fresh, &reopened, "Total").await, "1,830 €");

    for _ in 0..3 {
        r.run("doc.undo", json!({"docId": doc})).await;
    }
    r.run("doc.save", json!({"docId": doc})).await;
    assert!(
        files(dir.path()) == original,
        "undoing the format edits saves the original project"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn dynamic_format_strings_format_cards_and_round_trip() {
    const DYNAMIC: &str = r##"IF(SELECTEDMEASURE() >= 1000, "#,0.0,\K", "0")"##;
    let dir = tmp_dir("dynamic-format-");
    let pbip = mini_pbip(dir.path());
    let original = files(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip})).await;
    let update = |params: Value| r.try_run("model.measure.update", params);

    let out = r
        .run(
            "model.measure.update",
            json!({"docId": doc, "table": "Sales", "measure": "Total", "formatStringDefinition": DYNAMIC}),
        )
        .await;
    assert_eq!(
        (&out["changed"], &out["warnings"]),
        (&json!(true), &json!([])),
        "{out}"
    );
    let total = measure(&r, &doc, "Total").await;
    assert_eq!(
        (&total["formatStringDefinition"], total.get("formatString")),
        (&json!(DYNAMIC), None),
        "the dynamic format string replaces the static one"
    );
    assert_eq!(formatted(&r, &doc, "Total").await, "1.8K");
    let page = r.run("render.page", json!({"docId": doc})).await;
    let svg = page["svg"].as_str().unwrap();
    assert!(svg.contains(">1.8K<"), "the card shows the dynamic format");
    assert!(!svg.contains(&format!(">{MINI_TOTAL}<")));

    let id = total["id"].clone();
    for params in [
        json!({"formatStringDefinition": "\"0\"", "formatString": "0"}),
        json!({"formatStringDefinition": "\"0\"", "format": {"kind": "general"}}),
        json!({"format": {"kind": "general"}}),
    ] {
        let mut params = params;
        params["docId"] = json!(doc);
        params["measureId"] = id.clone();
        assert_eq!(
            error_code(update(params.clone()).await),
            OpErrorCode::InvalidParams,
            "{params}"
        );
    }
    // A definition that does not parse is kept with a warning.
    let out = r
        .run(
            "model.measure.update",
            json!({"docId": doc, "measureId": id, "formatStringDefinition": "IF("}),
        )
        .await;
    assert_eq!(out["warnings"].as_array().unwrap().len(), 1, "{out}");
    r.run("doc.undo", json!({"docId": doc})).await;

    let out = r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(out["written"], json!([SALES_TMDL]), "{out}");
    let saved = files(dir.path());
    assert_eq!(changed(&original, &saved), [SALES_TMDL]);
    let text = String::from_utf8(saved[SALES_TMDL].clone()).unwrap();
    let expected = String::from_utf8(original[SALES_TMDL].clone())
        .unwrap()
        .replacen(
            "\t\tformatString: 0\n\n\tcolumn Item",
            &format!("\n\t\tformatStringDefinition = {DYNAMIC}\n\n\tcolumn Item"),
            1,
        );
    assert_eq!(text, expected);

    let fresh = Runner::new();
    let reopened = fresh.open(json!({"path": pbip})).await;
    assert_eq!(
        measure(&fresh, &reopened, "Total").await["formatStringDefinition"],
        DYNAMIC
    );
    assert_eq!(formatted(&fresh, &reopened, "Total").await, "1.8K");

    // Clearing it leaves the measure without a format string; undo restores it.
    let out = r
        .run(
            "model.measure.update",
            json!({"docId": doc, "measureId": id, "formatStringDefinition": ""}),
        )
        .await;
    assert_eq!(out["changed"], true);
    let total = measure(&r, &doc, "Total").await;
    assert_eq!(
        (
            total.get("formatStringDefinition"),
            total.get("formatString")
        ),
        (None, None)
    );
    assert_eq!(formatted(&r, &doc, "Total").await, "1830");
    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(formatted(&r, &doc, "Total").await, "1.8K");
    r.run("doc.undo", json!({"docId": doc})).await;
    r.run("doc.save", json!({"docId": doc})).await;
    assert!(
        files(dir.path()) == original,
        "undoing the dynamic format string saves the original project"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn kpis_set_remove_undo_save_and_reopen() {
    let dir = tmp_dir("kpi-");
    let pbip = mini_pbip(dir.path());
    let original = files(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip})).await;
    let set = |params: Value| r.try_run("model.measure.kpi.set", params);
    let get = || {
        r.run(
            "model.measure.kpi.get",
            json!({"docId": doc, "table": "Sales", "measure": "Total"}),
        )
    };

    let none = get().await;
    assert_eq!(none.get("kpi"), None, "{none}");
    assert!(
        none["statusGraphics"]
            .as_array()
            .unwrap()
            .contains(&json!("Traffic Light - Single"))
    );
    assert_eq!(measure(&r, &doc, "Total").await.get("hasKpi"), None);

    // A target value and thresholds of the value-to-target ratio.
    let out = r
        .run(
            "model.measure.kpi.set",
            json!({"docId": doc, "table": "Sales", "measure": "Total",
                "target": {"value": 2000}, "status": {"thresholds": [0.8, 1]}}),
        )
        .await;
    assert_eq!(
        (&out["changed"], &out["revision"], &out["warnings"]),
        (&json!(true), &json!(1), &json!([])),
        "{out}"
    );
    let kpi = &out["kpi"];
    assert_eq!(
        (
            &kpi["targetExpression"],
            &kpi["targetValue"],
            &kpi["statusGraphic"],
            &kpi["statusThresholds"]
        ),
        (
            &json!("2000"),
            &json!(2000.0),
            &json!("Three Circles Colored"),
            &json!({"low": 0.8, "high": 1.0, "direction": "higherIsBetter"})
        )
    );
    assert_eq!(get().await["kpi"], out["kpi"]);
    assert_eq!(measure(&r, &doc, "Total").await["hasKpi"], true);
    let status = kpi["statusExpression"].as_str().unwrap();
    // 1830 / 2000 is between the thresholds.
    assert_eq!(scalar(&r, &doc, status).await, json!(0));

    // A target measure, lower-is-better thresholds and a trend.
    r.run(
        "model.measure.create",
        json!({"docId": doc, "table": "Sales", "name": "Goal", "expression": "2000"}),
    )
    .await;
    let out = r
        .run(
            "model.measure.kpi.set",
            json!({"docId": doc, "table": "Sales", "measure": "Total",
                "target": {"measure": "goal"},
                "status": {"thresholds": [0.5, 0.9], "direction": "lowerIsBetter", "graphic": "Traffic Light - Single"},
                "trend": {"expression": "[Total] - 1000"},
                "description": "Sales against the goal"}),
        )
        .await;
    let kpi = &out["kpi"];
    assert_eq!(
        (
            &kpi["targetExpression"],
            &kpi["targetMeasure"],
            &kpi["statusGraphic"],
            &kpi["statusThresholds"]["direction"],
            &kpi["trendGraphic"],
            &kpi["description"]
        ),
        (
            &json!("[Goal]"),
            &json!("Goal"),
            &json!("Traffic Light - Single"),
            &json!("lowerIsBetter"),
            &json!("Standard Arrow"),
            &json!("Sales against the goal")
        )
    );
    let status = kpi["statusExpression"].as_str().unwrap();
    // Above the high threshold is bad when lower is better.
    assert_eq!(scalar(&r, &doc, status).await, json!(-1));

    for params in [
        json!({}),
        json!({"target": {"value": 1, "measure": "Goal"}}),
        json!({"status": {"thresholds": [1, 0.5]}}),
        json!({"status": {"expression": "1", "thresholds": [0, 1]}}),
        json!({"status": {"expression": "1", "direction": "lowerIsBetter"}}),
        json!({"trend": {"expression": " "}}),
        json!({"statusDescription": "x", "target": {"value": 1}}),
        json!({"remove": true, "target": {"value": 1}}),
    ] {
        let mut params = params;
        params["docId"] = json!(doc);
        params["table"] = json!("Sales");
        params["measure"] = json!("Total");
        assert_eq!(
            error_code(set(params.clone()).await),
            OpErrorCode::InvalidParams,
            "{params}"
        );
    }
    let missing =
        json!({"docId": doc, "table": "Sales", "measure": "Total", "target": {"measure": "Nope"}});
    assert_eq!(error_code(set(missing).await), OpErrorCode::NotFound);
    let no_kpi = json!({"docId": doc, "table": "Sales", "measure": "Goal", "remove": true});
    assert_eq!(error_code(set(no_kpi).await), OpErrorCode::InvalidParams);

    let out = r.run("doc.save", json!({"docId": doc})).await;
    assert_eq!(out["written"], json!([SALES_TMDL]), "{out}");
    let saved = files(dir.path());
    assert_eq!(changed(&original, &saved), [SALES_TMDL]);
    let text = String::from_utf8(saved[SALES_TMDL].clone()).unwrap();
    for line in [
        "\t\tkpi\n",
        "\t\t/// Sales against the goal\n\t\tkpi\n",
        "\t\t\ttargetExpression = [Goal]\n",
        "\t\t\tstatusGraphic: Traffic Light - Single\n",
        "\t\t\tstatusExpression =\n\t\t\t\tVAR _ratio = DIVIDE([Total], [Goal])\n",
        "\t\t\ttrendGraphic: Standard Arrow\n",
        "\t\t\ttrendExpression = [Total] - 1000\n",
    ] {
        assert!(text.contains(line), "{line:?} in\n{text}");
    }
    let fresh = Runner::new();
    let reopened = fresh.open(json!({"path": pbip})).await;
    let again = fresh
        .run(
            "model.measure.kpi.get",
            json!({"docId": reopened, "table": "Sales", "measure": "Total"}),
        )
        .await;
    assert_eq!(again["kpi"], kpi.clone(), "the KPI reopens as saved");

    // A template (TMSL) keeps the KPI and a dynamic format string.
    r.run(
        "model.measure.update",
        json!({"docId": doc, "table": "Sales", "measure": "Goal", "formatStringDefinition": "\"#,0.0\""}),
    )
    .await;
    let out_dir = tmp_dir("kpi-pbit-");
    let pbit = out_dir.path().join("Mini.pbit");
    r.run("convert.pbit", json!({"docId": doc, "outPath": pbit}))
        .await;
    let template = fresh
        .open(json!({"path": pbit, "autoRefresh": false}))
        .await;
    let from_template = fresh
        .run(
            "model.measure.kpi.get",
            json!({"docId": template, "table": "Sales", "measure": "Total"}),
        )
        .await;
    assert_eq!(
        from_template["kpi"],
        kpi.clone(),
        "the KPI is in the template"
    );
    assert_eq!(
        measure(&fresh, &template, "Goal").await["formatStringDefinition"],
        "\"#,0.0\""
    );
    r.run("doc.undo", json!({"docId": doc})).await;

    // Remove, undo, redo.
    let out = r
        .run(
            "model.measure.kpi.set",
            json!({"docId": doc, "table": "Sales", "measure": "Total", "remove": true}),
        )
        .await;
    assert_eq!((&out["changed"], out.get("kpi")), (&json!(true), None));
    assert_eq!(get().await.get("kpi"), None);
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(history["undoLabel"], "Remove the KPI of measure 'Total'");
    r.run("doc.undo", json!({"docId": doc})).await;
    assert_eq!(get().await["kpi"], kpi.clone());
    let history = r.run("doc.history", json!({"docId": doc})).await;
    assert_eq!(history["redoLabel"], "Remove the KPI of measure 'Total'");
    assert_eq!(history["undoLabel"], "Change the KPI of measure 'Total'");
    r.run("doc.redo", json!({"docId": doc})).await;
    assert_eq!(get().await.get("kpi"), None);
    // Undo the removal, the second KPI, the Goal measure and the first KPI.
    for _ in 0..4 {
        r.run("doc.undo", json!({"docId": doc})).await;
    }
    r.run("doc.save", json!({"docId": doc})).await;
    assert!(
        files(dir.path()) == original,
        "undoing the KPI edits saves the original project"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn multi_line_kpi_descriptions_save_as_tmdl_and_reopen() {
    let dir = tmp_dir("kpi-lines-");
    let pbip = mini_pbip(dir.path());
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip})).await;
    let out = r
        .run(
            "model.measure.kpi.set",
            json!({"docId": doc, "table": "Sales", "measure": "Total",
                "target": {"value": 2000}, "status": {"thresholds": [0.8, 1]},
                "trend": {"expression": "[Total] - 1000"},
                "description": "Sales KPI\nagainst the goal",
                "targetDescription": "The goal\nfor the year",
                "statusDescription": "Red below 80%\ngreen from 100%",
                "trendDescription": "Up or\ndown"}),
        )
        .await;
    let kpi = out["kpi"].clone();
    let status = kpi["statusExpression"].as_str().unwrap().to_owned();
    assert!(status.contains('\n'), "a multi-line status: {status}");

    r.run("doc.save", json!({"docId": doc})).await;
    let text = fs::read_to_string(dir.path().join(SALES_TMDL)).unwrap();
    assert!(!text.contains("= [\""), "no JSON lines in\n{text}");
    for line in [
        "\t\t/// Sales KPI\n\t\t/// against the goal\n\t\tkpi\n",
        "\t\t\ttargetDescription: The goal for the year\n",
        "\t\t\tstatusExpression =\n\t\t\t\tVAR _ratio = DIVIDE([Total], 2000)\n",
    ] {
        assert!(text.contains(line), "{line:?} in\n{text}");
    }

    let fresh = Runner::new();
    let reopened = fresh.open(json!({"path": pbip})).await;
    let again = fresh
        .run(
            "model.measure.kpi.get",
            json!({"docId": reopened, "table": "Sales", "measure": "Total"}),
        )
        .await["kpi"]
        .clone();
    assert_eq!(again["statusExpression"], json!(status));
    assert_eq!(again["statusThresholds"], kpi["statusThresholds"]);
    assert_eq!(scalar(&fresh, &reopened, &status).await, json!(0));
    // TMDL text has no line feeds: member descriptions reopen on one line.
    let mut expected = kpi.clone();
    for (key, flat) in [
        ("targetDescription", "The goal for the year"),
        ("statusDescription", "Red below 80% green from 100%"),
        ("trendDescription", "Up or down"),
    ] {
        expected[key] = json!(flat);
    }
    assert_eq!(again, expected);
}
