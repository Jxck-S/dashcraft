//! Asserts of the values of `expected.json` that follow from the Acme
//! Outfitters model: measures, cards, "View as" and drill.

use serde_json::{Value, json};

use super::{Expected, Runner};

/// The entry `name` of a command's `measures` list.
pub fn measure<'a>(out: &'a Value, name: &str) -> &'a Value {
    out["measures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == name)
        .unwrap_or_else(|| panic!("no measure {name}"))
}

/// The entry `name` of a `tables` list.
pub fn table<'a>(tables: &'a Value, name: &str) -> &'a Value {
    tables
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == name)
        .unwrap_or_else(|| panic!("no table {name} in {tables}"))
}

/// The texts of the SVG group whose `data-hit` is `hit` (a visual).
pub fn group_texts(svg: &str, hit: &str) -> Vec<String> {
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

/// The `formatted` of an expected value as `measures.values` displays it
/// (empty for BLANK, which `expected.json` writes as "(Blank)").
pub fn display<'a>(value: &Value, formatted: &'a str) -> &'a str {
    if value.is_null() { "" } else { formatted }
}

/// Every value of `expected.json` that follows from the model: the measures
/// without filters and under each report's filters (the unrelated report
/// filter's included), every card of every page (the calculation group's
/// items on Time Intelligence among them), each role's visible rows and
/// measures under "View as", and the drill steps over the Calendar
/// hierarchy. The report-only cases (bookmarks, drillthrough, the
/// report-page tooltip) replay report state over these same measures: the
/// e2e tests check them on the committed example.
pub async fn assert_expected_values(r: &Runner, doc: &str, exp: &Expected) {
    assert_measures(r, doc, exp).await;
    let mut cards = 0;
    for report in exp.0["reports"].as_array().unwrap() {
        cards += assert_report_values(r, doc, exp, report["report"].as_str().unwrap()).await;
    }
    assert_eq!(cards, 39, "every card of expected.json");
    assert_view_as(r, doc, exp).await;
    assert_drill(r, doc, exp).await;
}

/// The measures without filters.
pub async fn assert_measures(r: &Runner, doc: &str, exp: &Expected) {
    let all = r.run("measures.values", json!({"docId": doc})).await;
    assert_eq!(all["ok"], true, "{all}");
    for (name, _, formatted) in exp.measures() {
        assert_eq!(measure(&all, name)["formatted"], formatted, "{name}");
    }
}

/// The measures under the filters of the report `name` (its full name) and
/// the cards of its pages; returns the number of cards checked.
pub async fn assert_report_values(r: &Runner, doc: &str, exp: &Expected, name: &str) -> usize {
    let report = exp.report(name);
    let values = r
        .run("measures.values", json!({"docId": doc, "report": name}))
        .await;
    for (m, value, formatted) in exp.report_measures(name) {
        assert_eq!(
            measure(&values, m)["display"],
            display(value, formatted),
            "{name}: {m}"
        );
    }
    let mut cards = 0;
    for page in report["pages"].as_array().unwrap() {
        let page_name = page["page"].as_str().unwrap();
        let rendered = r
            .run(
                "canvas.render",
                json!({"docId": doc, "report": name, "page": page_name}),
            )
            .await;
        let svg = rendered["svg"].as_str().unwrap();
        for card in page["cards"].as_array().unwrap() {
            let m = card["measure"].as_str().unwrap();
            let want = card["formatted"].as_str().unwrap();
            let texts = group_texts(svg, &format!("{}|visual", card["visual"].as_str().unwrap()));
            assert!(
                texts.iter().any(|t| t == want),
                "{name} / {page_name} / {m}: {want} in {texts:?}"
            );
            cards += 1;
        }
    }
    cards
}

/// Each role's visible rows and measures under "View as", then "View as"
/// off.
pub async fn assert_view_as(r: &Runner, doc: &str, exp: &Expected) {
    for case in exp.0["rls"].as_array().unwrap() {
        let mut params = json!({"docId": doc, "roles": case["roles"]});
        if let Some(user) = case["userName"].as_str() {
            params["userName"] = json!(user);
        }
        let out = r.run("security.viewAs", params).await;
        assert_eq!(out["viewAs"]["active"], true, "{case}");
        for (name, rows) in case["visibleRows"].as_object().unwrap() {
            assert_eq!(&table(&out["tables"], name)["rows"], rows, "{case}: {name}");
        }
        let values = r.run("measures.values", json!({"docId": doc})).await;
        for (name, want) in case["measures"].as_object().unwrap() {
            let want = display(&want["value"], want["formatted"].as_str().unwrap());
            assert_eq!(measure(&values, name)["display"], want, "{case}: {name}");
        }
    }
    let off = r
        .run("security.viewAs", json!({"docId": doc, "roles": []}))
        .await;
    assert_eq!(off["viewAs"]["active"], false);
}

/// The drill case of `expected.json`: the levels, path and categories of
/// each step, and the KPI cards the drilled chart filters.
pub async fn assert_drill(r: &Runner, doc: &str, exp: &Expected) {
    let want = &exp.0["drill"][0];
    let at = |extra: Value| {
        let mut body = json!({"docId": doc, "report": want["report"], "page": want["pageId"]});
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        body
    };
    let chart = want["visual"].as_str().unwrap();
    let check = |page: &Value, step: &Value, path: &Value, label: &str| {
        let visual = page["visuals"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["name"] == chart)
            .unwrap();
        let drill = &visual["drill"];
        assert_eq!(drill["levels"], want["levels"], "{label}");
        assert_eq!(
            (&drill["first"], &drill["last"], &drill["path"]),
            (&step["first"], &step["last"], path),
            "{label}"
        );
        let svg = page["svg"].as_str().unwrap();
        let texts = group_texts(svg, &format!("{chart}|visual"));
        for c in step["categories"].as_array().unwrap() {
            assert!(texts.iter().any(|t| t == c), "{label}: no {c} in {texts:?}");
        }
        for card in step["cards"].as_array().into_iter().flatten() {
            let texts = group_texts(svg, &format!("{}|visual", card["visual"].as_str().unwrap()));
            let text = &card["formatted"];
            assert!(
                texts.iter().any(|t| t == text),
                "{label}: no {text} in {texts:?}"
            );
        }
    };

    let mut page = r.run("canvas.render", at(json!({}))).await;
    check(&page, want, &json!([]), "saved");
    for step in want["steps"].as_array().unwrap() {
        let action = step["action"].as_str().unwrap();
        let mut body = json!({"visual": chart, "action": action});
        if let Some(point) = step.get("point").and_then(Value::as_object) {
            let value = point.values().next().unwrap();
            let text = value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned);
            let mut hit = None;
            for region in page["hitRegions"].as_array().unwrap() {
                let id = region["id"].as_str().unwrap();
                if !id.starts_with(&format!("{chart}|dataPoint|")) {
                    continue;
                }
                let tip = r.run("canvas.tooltip", at(json!({"hitId": id}))).await;
                if tip["lines"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|l| l["value"] == text.as_str())
                {
                    hit = Some(id.to_owned());
                    break;
                }
            }
            body["hitId"] = json!(hit.unwrap_or_else(|| panic!("no {text} point")));
        }
        page = r.run("canvas.drill", at(body)).await;
        let label = format!("{action} {}", step.get("point").unwrap_or(&Value::Null));
        check(&page, step, &step["path"], &label);
    }
    r.run("canvas.reset", at(json!({}))).await;
}
