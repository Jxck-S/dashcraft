// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! Tests of the three-way JSON merge on `model.bim` and PBIR shapes, and of
//! the façade choosing the format from the file name.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::{Value, json};

use super::*;

fn pretty(v: &Value) -> String {
    let mut s = serde_json::to_string_pretty(v).unwrap();
    s.push('\n');
    s
}

fn bim() -> Value {
    json!({
        "name": "Model",
        "compatibilityLevel": 1567,
        "model": {
            "culture": "en-US",
            "tables": [
                {"name": "Sales", "lineageTag": "t-sales",
                 "columns": [
                    {"name": "Amount", "dataType": "int64", "sourceColumn": "Amount", "lineageTag": "c-amount"},
                    {"name": "Qty", "dataType": "int64", "sourceColumn": "Qty", "lineageTag": "c-qty"}
                 ],
                 "measures": [
                    {"name": "Total", "expression": "SUM(Sales[Amount])", "lineageTag": "m-total"},
                    {"name": "Count", "expression": "COUNTROWS(Sales)", "lineageTag": "m-count"}
                 ]},
                {"name": "Date", "lineageTag": "t-date", "columns": [{"name": "Date", "dataType": "dateTime", "sourceColumn": "Date"}]}
            ]
        }
    })
}

fn measures(v: &Value) -> &Vec<Value> {
    v["model"]["tables"][0]["measures"].as_array().unwrap()
}

fn merged(b: &Value, o: &Value, t: &Value) -> (Value, Vec<MergeConflict>, String) {
    let m = merge_json(&pretty(b), &pretty(o), &pretty(t)).unwrap();
    let v: Value = serde_json::from_str(&m.text).unwrap();
    (v, m.conflicts, m.text)
}

#[test]
fn measures_added_on_both_sides_merge_clean() {
    let b = bim();
    let (mut o, mut t) = (b.clone(), b.clone());
    o["model"]["tables"][0]["measures"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "Margin", "expression": "1"}));
    t["model"]["tables"][0]["measures"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "Profit", "expression": "2"}));
    let (v, conflicts, text) = merged(&b, &o, &t);
    assert!(conflicts.is_empty(), "{conflicts:?}");
    let names: Vec<&str> = measures(&v)
        .iter()
        .filter_map(|m| m["name"].as_str())
        .collect();
    // Theirs' addition follows the object it follows in theirs (Count).
    assert_eq!(names, ["Total", "Count", "Profit", "Margin"]);
    // The merged model reads back as TMSL.
    let model = pbi_tmsl::read_bim(&text).unwrap().model;
    let sales = model.tables.iter().find(|t| t.name == "Sales").unwrap();
    assert_eq!(sales.measures.len(), 4);
}

#[test]
fn one_expression_changed_on_both_sides_is_a_conflict_and_ours_stays() {
    let b = bim();
    let (mut o, mut t) = (b.clone(), b.clone());
    o["model"]["tables"][0]["measures"][0]["expression"] = json!("SUM(Sales[Amount]) * 2");
    t["model"]["tables"][0]["measures"][0]["expression"] = json!("SUM(Sales[Amount]) + 1");
    t["model"]["tables"][0]["measures"][1]["expression"] = json!("COUNTROWS(Sales) + 0");
    let (v, conflicts, _) = merged(&b, &o, &t);
    let [c] = conflicts.as_slice() else {
        panic!("{conflicts:?}");
    };
    assert_eq!(c.path, "model.tables[Sales].measures[Total]");
    assert_eq!(c.property, "expression");
    assert_eq!(c.base, Some(json!("SUM(Sales[Amount])")));
    assert_eq!(c.ours, Some(json!("SUM(Sales[Amount]) * 2")));
    assert_eq!(c.theirs, Some(json!("SUM(Sales[Amount]) + 1")));
    assert_eq!(measures(&v)[0]["expression"], "SUM(Sales[Amount]) * 2");
    assert_eq!(measures(&v)[1]["expression"], "COUNTROWS(Sales) + 0");
}

#[test]
fn a_reorder_on_one_side_and_an_edit_on_the_other_merge_clean_in_ours_order() {
    let b = bim();
    let mut reordered = b.clone();
    reordered["model"]["tables"]
        .as_array_mut()
        .unwrap()
        .reverse();
    reordered["model"]["tables"][1]["columns"]
        .as_array_mut()
        .unwrap()
        .reverse();
    let mut edited = b.clone();
    edited["model"]["tables"][0]["measures"][0]["formatString"] = json!("#,0");
    for (o, t) in [(&reordered, &edited), (&edited, &reordered)] {
        let (v, conflicts, _) = merged(&b, o, t);
        assert!(conflicts.is_empty(), "{conflicts:?}");
        let tables: Vec<&str> = v["model"]["tables"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect();
        let want_first = o["model"]["tables"][0]["name"].as_str().unwrap();
        assert_eq!(tables.first(), Some(&want_first), "ours' order");
        let sales = v["model"]["tables"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "Sales")
            .unwrap();
        assert_eq!(sales["measures"][0]["formatString"], "#,0");
    }
    // A reorder alone against an unchanged side is ours, byte for byte.
    let m = merge_json(&pretty(&b), &pretty(&reordered), &pretty(&b)).unwrap();
    assert_eq!(m.text, pretty(&reordered));
}

#[test]
fn a_rename_by_lineage_tag_and_an_edit_on_the_other_side_both_apply() {
    let b = bim();
    let mut renamed = b.clone();
    renamed["model"]["tables"][0]["measures"][0]["name"] = json!("Total Sales");
    let mut edited = b.clone();
    edited["model"]["tables"][0]["measures"][0]["expression"] = json!("SUMX(Sales, Sales[Amount])");
    for (o, t) in [(&renamed, &edited), (&edited, &renamed)] {
        let (v, conflicts, _) = merged(&b, o, t);
        assert!(conflicts.is_empty(), "{conflicts:?}");
        let ms = measures(&v);
        assert_eq!(ms.len(), 2, "{ms:?}");
        assert_eq!(ms[0]["name"], "Total Sales");
        assert_eq!(ms[0]["expression"], "SUMX(Sales, Sales[Amount])");
    }
}

#[test]
fn identical_sides_and_formatting_follow_ours() {
    let b = bim();
    let mut o = b.clone();
    o["model"]["culture"] = json!("fr-FR");
    let ours = pretty(&o).replace('\n', "\r\n");
    assert_eq!(merge_json(&pretty(&b), &ours, &ours).unwrap().text, ours);
    // A merge that changes something keeps ours' CRLF, final newline,
    // indentation and BOM.
    let mut t = b.clone();
    t["compatibilityLevel"] = json!(1600);
    let ours4 = {
        let mut buf = Vec::new();
        let f = serde_json::ser::PrettyFormatter::with_indent(b"    ");
        let mut ser = serde_json::Serializer::with_formatter(&mut buf, f);
        serde::Serialize::serialize(&o, &mut ser).unwrap();
        format!(
            "\u{feff}{}\r\n",
            String::from_utf8(buf).unwrap().replace('\n', "\r\n")
        )
    };
    let m = merge_json(&pretty(&b), &ours4, &pretty(&t)).unwrap();
    assert!(
        m.text.contains("\r\n    \"compatibilityLevel\": 1600,\r\n"),
        "{}",
        m.text
    );
    assert!(m.text.starts_with('\u{feff}'));
    assert!(m.text.ends_with("}\r\n"));
    assert!(!m.text.replace("\r\n", "").contains('\n'));
    // A merge equal to ours in value gives ours' bytes, whatever theirs'
    // layout.
    let compact = serde_json::to_string(&o).unwrap();
    let m = merge_json(&pretty(&b), &ours4, &compact).unwrap();
    assert_eq!(m.text, ours4);
}

#[test]
fn a_visual_moved_on_one_side_and_retitled_on_the_other_merges_clean() {
    let b = json!({
        "$schema": "https://example.invalid/visualContainer/2.0.0/schema.json",
        "name": "v1",
        "position": {"x": 10, "y": 20, "z": 0, "width": 300, "height": 200},
        "visual": {
            "visualType": "clusteredColumnChart",
            "visualContainerObjects": {
                "title": [{"properties": {"text": {"expr": {"Literal": {"Value": "'Sales'"}}}}}]
            }
        }
    });
    let mut moved = b.clone();
    moved["position"]["x"] = json!(110);
    moved["position"]["y"] = json!(220);
    let mut retitled = b.clone();
    retitled["visual"]["visualContainerObjects"]["title"][0]["properties"]["text"]["expr"]["Literal"]
        ["Value"] = json!("'Revenue'");
    retitled["$schema"] = json!("https://example.invalid/visualContainer/2.1.0/schema.json");
    moved["$schema"] = json!("https://example.invalid/visualContainer/2.2.0/schema.json");
    let (v, conflicts, _) = merged(&b, &moved, &retitled);
    assert!(conflicts.is_empty(), "{conflicts:?}");
    assert_eq!(v["position"]["x"], 110);
    assert_eq!(
        v["visual"]["visualContainerObjects"]["title"][0]["properties"]["text"]["expr"]["Literal"]
            ["Value"],
        "'Revenue'"
    );
    // The schema URL changed on both sides: ours', not a conflict.
    assert_eq!(v["$schema"], moved["$schema"]);
}

#[test]
fn page_order_merges_as_a_set_and_deletions_follow_the_rules() {
    let b = json!({"pageOrder": ["a", "b", "c"], "activePageName": "a"});
    let o = json!({"pageOrder": ["a", "b", "c", "d"], "activePageName": "a"});
    let t = json!({"pageOrder": ["a", "e", "b"], "activePageName": "a"});
    let (v, conflicts, _) = merged(&b, &o, &t);
    assert!(conflicts.is_empty(), "{conflicts:?}");
    assert_eq!(v["pageOrder"], json!(["a", "e", "b", "d"]));
    // An item deleted on one side and changed on the other.
    let b = bim();
    let mut gone = b.clone();
    gone["model"]["tables"][0]["measures"]
        .as_array_mut()
        .unwrap()
        .remove(1);
    let mut changed = b.clone();
    changed["model"]["tables"][0]["measures"][1]["expression"] = json!("1");
    for (o, t, kept) in [(&gone, &changed, 1), (&changed, &gone, 2)] {
        let (v, conflicts, _) = merged(&b, o, t);
        assert_eq!(conflicts.len(), 1, "{conflicts:?}");
        assert_eq!(conflicts[0].path, "model.tables[Sales].measures[Count]");
        assert_eq!(conflicts[0].property, "object");
        assert_eq!(measures(&v).len(), kept);
    }
    // Deleted on one side, unchanged on the other: deleted.
    let (v, conflicts, _) = merged(&b, &b.clone(), &gone);
    assert!(conflicts.is_empty());
    assert_eq!(measures(&v).len(), 1);
}

#[test]
fn nameless_items_match_by_query_ref_or_selector_never_by_position() {
    fn projections(v: &mut Value) -> &mut Vec<Value> {
        v["visual"]["query"]["queryState"]["Values"]["projections"]
            .as_array_mut()
            .unwrap()
    }
    let b = json!({"visual": {
        "query": {"queryState": {"Values": {"projections": [
            {"field": {"Column": {"Property": "Region"}}, "queryRef": "Geo.Region"},
            {"field": {"Measure": {"Property": "Amount"}}, "queryRef": "Sales.Amount"}
        ]}}},
        "objects": {"dataPoint": [
            {"properties": {"fill": "a"}},
            {"properties": {"fill": "b"}, "selector": {"metadata": "Sales.Amount"}}
        ]}
    }});
    let mut swapped = b.clone();
    projections(&mut swapped).swap(0, 1);
    swapped["visual"]["objects"]["dataPoint"]
        .as_array_mut()
        .unwrap()
        .reverse();
    let mut edited = b.clone();
    projections(&mut edited)[0]["displayName"] = json!("Territory");
    edited["visual"]["objects"]["dataPoint"][1]["properties"]["fill"] = json!("c");
    for (o, t) in [(&swapped, &edited), (&edited, &swapped)] {
        let (mut v, conflicts, _) = merged(&b, o, t);
        assert!(conflicts.is_empty(), "{conflicts:?}");
        let mut o = o.clone();
        assert_eq!(
            projections(&mut v)[0]["queryRef"],
            projections(&mut o)[0]["queryRef"]
        );
        for p in projections(&mut v).iter() {
            let want = (p["queryRef"] == "Geo.Region").then(|| json!("Territory"));
            assert_eq!(p.get("displayName").cloned(), want, "{p}");
        }
        let fills: Vec<&Value> = v["visual"]["objects"]["dataPoint"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| &e["properties"]["fill"])
            .collect();
        assert!(
            fills.contains(&&json!("a")) && fills.contains(&&json!("c")),
            "{fills:?}"
        );
    }
    // Items without an identity, changed on both sides: a conflict, ours kept.
    let b = json!({"orderBy": [{"Direction": 1, "Expr": "a"}, {"Direction": 2, "Expr": "b"}]});
    let o = json!({"orderBy": [{"Direction": 2, "Expr": "b"}, {"Direction": 1, "Expr": "a"}]});
    let t = json!({"orderBy": [{"Direction": 1, "Expr": "c"}, {"Direction": 2, "Expr": "b"}]});
    let (v, conflicts, _) = merged(&b, &o, &t);
    assert_eq!(conflicts.len(), 1, "{conflicts:?}");
    assert_eq!(conflicts[0].property, "orderBy");
    assert_eq!(v, o);
}

#[test]
fn a_rename_and_an_addition_of_that_name_keep_one_object_and_conflict() {
    let b = bim();
    let mut renamed = b.clone();
    renamed["model"]["tables"][0]["measures"][0]["name"] = json!("Revenue");
    let mut added = b.clone();
    added["model"]["tables"][0]["measures"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "Revenue", "expression": "3", "lineageTag": "m-revenue"}));
    let pairs = |v: &Value| -> Vec<(String, String)> {
        measures(v)
            .iter()
            .map(|m| {
                (
                    m["name"].as_str().unwrap().into(),
                    m["expression"].as_str().unwrap().into(),
                )
            })
            .collect()
    };
    let want = |p: &[(&str, &str)]| -> Vec<(String, String)> {
        p.iter().map(|(n, e)| ((*n).into(), (*e).into())).collect()
    };
    // Ours renamed: theirs' addition is dropped.
    let (v, conflicts, _) = merged(&b, &renamed, &added);
    let [c] = conflicts.as_slice() else {
        panic!("{conflicts:?}");
    };
    assert_eq!(c.path, "model.tables[Sales].measures[Revenue]");
    assert_eq!(c.property, "name");
    assert_eq!(
        pairs(&v),
        want(&[
            ("Revenue", "SUM(Sales[Amount])"),
            ("Count", "COUNTROWS(Sales)")
        ])
    );
    // Theirs renamed: ours' measure keeps its name.
    let (v, conflicts, _) = merged(&b, &added, &renamed);
    assert_eq!(conflicts.len(), 1, "{conflicts:?}");
    assert_eq!(conflicts[0].property, "name");
    assert_eq!(
        pairs(&v),
        want(&[
            ("Total", "SUM(Sales[Amount])"),
            ("Count", "COUNTROWS(Sales)"),
            ("Revenue", "3")
        ])
    );
}

#[test]
fn a_clash_on_an_item_whose_name_is_not_a_string_ends() {
    let b = json!({"items": [{"name": 5, "queryRef": "A", "lineageTag": "L"}]});
    let o = json!({"items": [
        {"name": 5, "queryRef": "A", "lineageTag": "L", "x": 1},
        {"queryRef": "B"}
    ]});
    let t = json!({"items": [{"name": 5, "queryRef": "B", "lineageTag": "L"}]});
    let (v, conflicts, _) = merged(&b, &o, &t);
    assert_eq!(v, o);
    let [c] = conflicts.as_slice() else {
        panic!("{conflicts:?}");
    };
    assert_eq!(c.property, "name");
}

#[test]
fn long_conflicting_values_are_summarized() {
    let b = json!({"expression": "a"});
    let o = json!({"expression": "b".repeat(MAX_VALUE_BYTES + 1)});
    let t = json!({"expression": {"big": "c".repeat(MAX_VALUE_BYTES)}});
    let (_, conflicts, _) = merged(&b, &o, &t);
    let [c] = conflicts.as_slice() else {
        panic!("{conflicts:?}");
    };
    assert_eq!(c.base, Some(json!("a")));
    assert_eq!(
        c.ours,
        Some(json!(format!("<{} characters>", MAX_VALUE_BYTES + 1)))
    );
    let theirs = c.theirs.as_ref().and_then(Value::as_str).unwrap();
    assert!(theirs.ends_with(" bytes of JSON>"), "{theirs}");
}

#[test]
fn hostile_input_is_an_error_or_bounded() {
    assert!(matches!(
        merge_json("{}", "{", "{\"a\": 1}"),
        Err(MergeError::Json { side: "ours", .. })
    ));
    assert!(matches!(
        merge_json("{}", "[]", &"x".repeat(MAX_BYTES + 1)),
        Err(MergeError::TooLarge { side: "theirs", .. })
    ));
    // Nesting past MAX_DEPTH is compared whole: a conflict, not a stack
    // overflow.
    let nest = |leaf: &str| format!("{}{leaf}{}", "{\"a\":".repeat(100), "}".repeat(100));
    let m = merge_json(&nest("0"), &nest("1"), &nest("2")).unwrap();
    assert_eq!(m.conflicts.len(), 1);
    // Nesting past the JSON reader's own limit is an error.
    let deep = |leaf: &str| format!("{}{leaf}{}", "[".repeat(10_000), "]".repeat(10_000));
    assert!(merge_json(&deep("0"), &deep("1"), &deep("2")).is_err());
    // Duplicate names: the array is compared whole, a conflict, ours kept.
    let b = json!({"items": [{"name": "x", "v": 0}, {"name": "x", "v": 0}]});
    let o = json!({"items": [{"name": "x", "v": 1}, {"name": "x", "v": 0}]});
    let t = json!({"items": [{"name": "x", "v": 0}, {"name": "x", "v": 2}]});
    let (v, conflicts, _) = merged(&b, &o, &t);
    assert_eq!(conflicts.len(), 1, "{conflicts:?}");
    assert_eq!(v["items"], o["items"]);
}

#[test]
fn truncated_versions_never_panic() {
    let b = pretty(&bim());
    let mut o = bim();
    o["model"]["culture"] = json!("fr-FR");
    let o = pretty(&o);
    let mut t = bim();
    t["model"]["tables"][0]["measures"][0]["expression"] = json!("1");
    let t = pretty(&t);
    for cut in (0..t.len()).step_by(7) {
        let _ = merge_json(&b, &o, &t[..cut]);
        let _ = merge_json(&t[..cut], &o, &t);
    }
}

#[test]
fn the_kind_comes_from_the_file_name() {
    for (name, kind) in [
        ("tables/Sales.tmdl", Some(MergeKind::Tmdl)),
        ("definition/MODEL.TMDL", Some(MergeKind::Tmdl)),
        ("Model.SemanticModel/model.bim", Some(MergeKind::Tmsl)),
        ("definition/report.json", Some(MergeKind::Pbir)),
        ("definition/pages/pages.json", Some(MergeKind::Pbir)),
        ("pages/p1/page.json", Some(MergeKind::Pbir)),
        ("pages/p1/visuals/v1/visual.json", Some(MergeKind::Pbir)),
        ("bookmarks/bookmarks.json", Some(MergeKind::Pbir)),
        ("bookmarks/b1.bookmark.json", Some(MergeKind::Pbir)),
        ("definition.pbir", None),
        ("StaticResources/theme.json", None),
        ("README.md", None),
        ("", None),
    ] {
        assert_eq!(merge_kind(name), kind, "{name}");
    }
    let err = merge_file("theme.json", "{}", "{}", "{}").unwrap_err();
    assert!(matches!(err, MergeError::NotMergeable { .. }));
    assert!(err.to_string().contains("merge it line by line instead"));
}

#[test]
fn merge_file_routes_tmdl_and_json() {
    let base = "table Sales\n\tlineageTag: t\n\n\tmeasure Total = 1\n\t\tlineageTag: m\n";
    let ours = base.replace("Total = 1", "Total = 2");
    let theirs = base.replace("Total = 1", "Total = 3");
    let m = merge_file("tables/Sales.tmdl", base, &ours, &theirs).unwrap();
    assert_eq!(m.kind, MergeKind::Tmdl);
    assert!(!m.is_clean());
    assert!(!m.equals_ours);
    let [c] = m.conflicts.as_slice() else {
        panic!("{:?}", m.conflicts);
    };
    assert_eq!(
        (c.path.as_str(), c.property.as_str()),
        ("table Sales / measure Total", "expression")
    );
    assert_eq!(c.ours, Some(json!("2")));
    assert!(m.text.contains(pbi_tmdl::merge::MARKER_OURS));

    let b = pretty(&bim());
    let mut o = bim();
    o["model"]["culture"] = json!("fr-FR");
    let o = pretty(&o);
    let m = merge_file("model.bim", &b, &o, &b).unwrap();
    assert_eq!(m.kind, MergeKind::Tmsl);
    assert!(m.is_clean() && m.equals_ours);
    assert_eq!(m.text, o);
}
