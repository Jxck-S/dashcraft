// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! Synthetic data for DashCraft's own visual types (`dashcraft…`): an
//! in-memory model next to the miniature store model of `query_support`
//! (no fixture files), and helpers to build and query their visuals.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use arrow::array::{ArrayRef, Float64Array, Int64Array, StringArray, TimestampMicrosecondArray};
use arrow::record_batch::RecordBatch;
use pbi_engine::Value;
use pbi_model::{Column, DataType, FieldExpr, Measure, Page, Report, Table, Visual};
use pbi_render::dataview::DataView;
use pbi_render::query::{InteractionState, QueryEnv, QueryLimits};
use serde_json::{Value as Json, json};

use crate::query_support::{env_with, model, projection};

pub const REGIONS: [&str; 4] = ["East", "West", "Central", "North"];
pub const PRODUCTS: [&str; 5] = ["Boots", "Tents", "Packs", "Stoves", "Jackets"];
/// Days of sales from 2025-01-01.
pub const DAYS: usize = 300;

pub fn micros(y: i64, m: u32, d: u32) -> Option<i64> {
    match Value::date(y, m, d) {
        Some(Value::DateTime(us)) => Some(us),
        _ => None,
    }
}

pub fn strings(v: Vec<String>) -> ArrayRef {
    Arc::new(StringArray::from(v))
}

pub fn opt_strings(v: Vec<Option<String>>) -> ArrayRef {
    Arc::new(StringArray::from(v))
}

pub fn floats(v: Vec<Option<f64>>) -> ArrayRef {
    Arc::new(Float64Array::from(v))
}

pub fn table(name: &str, columns: &[(&str, DataType)]) -> Table {
    let mut t = Table::new(name);
    for (c, dt) in columns {
        t.columns.push(Column::data(*c, dt.clone()));
    }
    t
}

/// `Sales` (one row per day of 2025 from January: Day, Month, Region,
/// Product, Amount, Cost, Target, Units), `Org` (Id, Parent, Name,
/// Headcount), `Members` (Item, Group), `Flows` (Source, Destination,
/// Weight), `Wide` (twelve series Name over six Steps, with outliers),
/// `Quads` and `Pairs` (Item, Group: four and two groups), `Teams` (Id,
/// Parent, Name: a tree a compact layout narrows) next to the miniature
/// store model.
pub fn env() -> QueryEnv {
    let mut m = model();
    let mut sales = table(
        "Sales",
        &[
            ("Day", DataType::DateTime),
            ("Month", DataType::Int64),
            ("Region", DataType::String),
            ("Product", DataType::String),
            ("Amount", DataType::Double),
            ("Cost", DataType::Double),
            ("Target", DataType::Double),
            ("Units", DataType::Int64),
        ],
    );
    for (name, expr, fmt) in [
        ("Total Amount", "SUM(Sales[Amount])", "#,0"),
        ("Total Cost", "SUM(Sales[Cost])", "#,0"),
        ("Total Target", "SUM(Sales[Target])", "#,0"),
        ("Total Units", "SUM(Sales[Units])", "0"),
        ("Row Count", "COUNTROWS(Sales)", "0"),
        ("Amount PY", "SUM(Sales[Amount]) * 0.9", "#,0"),
        (
            "Variance",
            "SUM(Sales[Amount]) - SUM(Sales[Target]) * 1.1",
            "#,0",
        ),
    ] {
        let mut ms = Measure::new(name, expr);
        ms.format_string = Some(fmt.to_owned());
        sales.measures.push(ms);
    }
    m.tables.push(sales);
    m.tables.push(table(
        "Org",
        &[
            ("Id", DataType::String),
            ("Parent", DataType::String),
            ("Name", DataType::String),
            ("Headcount", DataType::Int64),
        ],
    ));
    m.tables.push(table(
        "Members",
        &[("Item", DataType::String), ("Group", DataType::String)],
    ));
    m.tables.push(table(
        "Flows",
        &[
            ("Source", DataType::String),
            ("Destination", DataType::String),
            ("Weight", DataType::Double),
        ],
    ));
    let odd = [
        ("Key", DataType::String),
        ("Other", DataType::String),
        ("When", DataType::DateTime),
        ("Num", DataType::Double),
    ];
    m.tables.push(table("Weird", &odd));
    m.tables.push(table("Nothing", &odd));
    let mut wide = table(
        "Wide",
        &[
            ("Step", DataType::Int64),
            ("Name", DataType::String),
            ("Value", DataType::Double),
        ],
    );
    wide.measures
        .push(Measure::new("Wide Value", "SUM(Wide[Value])"));
    m.tables.push(wide);
    for name in ["Quads", "Pairs"] {
        m.tables.push(table(
            name,
            &[("Item", DataType::String), ("Group", DataType::String)],
        ));
    }
    m.tables.push(table(
        "Teams",
        &[
            ("Id", DataType::String),
            ("Parent", DataType::String),
            ("Name", DataType::String),
        ],
    ));

    let start = micros(2025, 1, 1).unwrap();
    let day = 86_400_000_000_i64;
    let mut days = Vec::new();
    let mut months = Vec::new();
    let mut regions = Vec::new();
    let mut products = Vec::new();
    let mut amounts = Vec::new();
    let mut costs = Vec::new();
    let mut targets = Vec::new();
    let mut units = Vec::new();
    for i in 0..DAYS {
        let us = start + day * i as i64;
        days.push(Some(us));
        let month = match Value::DateTime(us).as_f64() {
            // OLE serial of 2025-01-01 is 45658; months by cumulative days
            Some(s) => {
                let d = (s - 45_658.0) as i64;
                let ends = [31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334, 365];
                ends.iter().position(|e| d < *e).unwrap_or(11) as i64 + 1
            }
            None => 1,
        };
        months.push(month);
        regions.push(REGIONS[i % 4].to_owned());
        products.push(PRODUCTS[(i * 7 / 3) % 5].to_owned());
        let wave = ((i as f64) / 23.0).sin() * 30.0;
        let amount = (60.0 + ((i * 37) % 101) as f64 + wave + (i % 4) as f64 * 15.0).round();
        amounts.push(Some(amount));
        costs.push(Some((amount * 0.55 + ((i * 11) % 17) as f64).round()));
        targets.push(Some(100.0 + (i % 4) as f64 * 10.0));
        units.push(1 + ((i * 13) % 9) as i64);
    }
    let sales_batch = RecordBatch::try_from_iter([
        (
            "Day",
            Arc::new(TimestampMicrosecondArray::from(days)) as ArrayRef,
        ),
        ("Month", Arc::new(Int64Array::from(months)) as ArrayRef),
        ("Region", strings(regions)),
        ("Product", strings(products)),
        ("Amount", floats(amounts)),
        ("Cost", floats(costs)),
        ("Target", floats(targets)),
        ("Units", Arc::new(Int64Array::from(units)) as ArrayRef),
    ])
    .unwrap();

    let org: [(&str, Option<&str>, &str, i64); 9] = [
        ("1", None, "Avery Stone", 1),
        ("2", Some("1"), "Blake Rivers", 4),
        ("3", Some("1"), "Casey Moore", 6),
        ("4", Some("2"), "Drew Hart", 2),
        ("5", Some("2"), "Emery Lane", 3),
        ("6", Some("3"), "Finley Park", 5),
        ("7", Some("3"), "Gray Ellis", 2),
        ("8", Some("3"), "Harper Quinn", 1),
        ("9", Some("6"), "Indigo Shaw", 2),
    ];
    let org_batch = RecordBatch::try_from_iter([
        ("Id", strings(org.iter().map(|r| r.0.to_owned()).collect())),
        (
            "Parent",
            opt_strings(org.iter().map(|r| r.1.map(str::to_owned)).collect()),
        ),
        (
            "Name",
            strings(org.iter().map(|r| r.2.to_owned()).collect()),
        ),
        (
            "Headcount",
            Arc::new(Int64Array::from(
                org.iter().map(|r| r.3).collect::<Vec<_>>(),
            )) as ArrayRef,
        ),
    ])
    .unwrap();

    // customers 1..=40 in up to three groups
    let mut items = Vec::new();
    let mut groups = Vec::new();
    for c in 1..=40 {
        for (g, every) in [("Newsletter", 2), ("Loyalty", 3), ("App", 5)] {
            if c % every == 0 || (g == "App" && c % 7 == 0) {
                items.push(format!("C{c:02}"));
                groups.push(g.to_owned());
            }
        }
    }
    let members_batch =
        RecordBatch::try_from_iter([("Item", strings(items)), ("Group", strings(groups))]).unwrap();

    let flows: [(&str, &str, f64); 9] = [
        ("Web", "Cart", 120.0),
        ("Store", "Cart", 80.0),
        ("Phone", "Cart", 20.0),
        ("Cart", "Checkout", 150.0),
        ("Cart", "Abandoned", 70.0),
        ("Checkout", "Paid", 130.0),
        ("Checkout", "Failed", 20.0),
        ("Web", "Abandoned", 15.0),
        ("Paid", "Web", 5.0),
    ];
    let flows_batch = RecordBatch::try_from_iter([
        (
            "Source",
            strings(flows.iter().map(|f| f.0.to_owned()).collect()),
        ),
        (
            "Destination",
            strings(flows.iter().map(|f| f.1.to_owned()).collect()),
        ),
        ("Weight", floats(flows.iter().map(|f| Some(f.2)).collect())),
    ])
    .unwrap();

    // twelve series over six steps; every fourth series spikes at the last step
    let (mut steps, mut names, mut values) = (Vec::new(), Vec::new(), Vec::new());
    for step in 1..=6_i64 {
        for s in 1..=12_i64 {
            steps.push(step);
            names.push(format!("S{s:02}"));
            let spike = if step == 6 && s % 4 == 1 { 150.0 } else { 0.0 };
            values.push(Some((10 + s * 3 + (step * s) % 7) as f64 + spike));
        }
    }
    let wide_batch = RecordBatch::try_from_iter([
        ("Step", Arc::new(Int64Array::from(steps)) as ArrayRef),
        ("Name", strings(names)),
        ("Value", floats(values)),
    ])
    .unwrap();
    type Membership<'a> = (&'a str, fn(i32) -> bool);
    let memberships = |groups: &[Membership<'_>]| {
        let (mut items, mut out) = (Vec::new(), Vec::new());
        for c in 1..=30 {
            for (g, member) in groups {
                if member(c) {
                    items.push(format!("C{c:02}"));
                    out.push((*g).to_owned());
                }
            }
        }
        RecordBatch::try_from_iter([("Item", strings(items)), ("Group", strings(out))]).unwrap()
    };
    let quads_batch = memberships(&[
        ("Email", |c| c % 2 == 0),
        ("Events", |c| c % 3 == 0),
        ("Mobile", |c| c % 5 == 0 || c % 7 == 0),
        ("Rewards", |c| c % 4 == 1),
    ]);
    let pairs_batch = memberships(&[("Online", |c| c % 2 == 0), ("In store", |c| c % 3 == 0)]);
    // a deep narrow branch next to a shallow wide one: a compact tree is
    // narrower than one with a slot per leaf
    let teams: [(&str, Option<&str>); 10] = [
        ("A", None),
        ("B", Some("A")),
        ("C", Some("A")),
        ("D", Some("B")),
        ("E", Some("D")),
        ("F", Some("D")),
        ("G", Some("D")),
        ("H", Some("C")),
        ("I", Some("C")),
        ("J", Some("C")),
    ];
    let teams_batch = RecordBatch::try_from_iter([
        (
            "Id",
            strings(teams.iter().map(|t| t.0.to_owned()).collect()),
        ),
        (
            "Parent",
            opt_strings(teams.iter().map(|t| t.1.map(str::to_owned)).collect()),
        ),
        (
            "Name",
            strings(teams.iter().map(|t| format!("Team {}", t.0)).collect()),
        ),
    ])
    .unwrap();
    env_with(
        m,
        vec![
            ("Sales".to_owned(), sales_batch),
            ("Org".to_owned(), org_batch),
            ("Members".to_owned(), members_batch),
            ("Flows".to_owned(), flows_batch),
            ("Weird".to_owned(), weird_batch(false)),
            ("Nothing".to_owned(), weird_batch(true)),
            ("Wide".to_owned(), wide_batch),
            ("Quads".to_owned(), quads_batch),
            ("Pairs".to_owned(), pairs_batch),
            ("Teams".to_owned(), teams_batch),
        ],
    )
}

/// Hostile rows: BLANK keys and values, huge, tiny, negative and
/// non-finite numbers, dates far apart, a key equal to its parent, long
/// text. `empty`: the same columns without rows.
pub fn weird_batch(empty: bool) -> RecordBatch {
    let long = "W".repeat(400);
    let keys: [Option<&str>; 12] = [
        Some("A"),
        None,
        Some("A"),
        Some(""),
        Some("B"),
        Some(long.as_str()),
        Some("C"),
        Some("B"),
        None,
        Some("D"),
        Some("E"),
        Some("A"),
    ];
    let others: [Option<&str>; 12] = [
        Some("A"),
        Some("A"),
        None,
        Some("B"),
        Some("A"),
        Some("C"),
        Some("C"),
        Some(""),
        Some("B"),
        None,
        Some("D"),
        Some("E"),
    ];
    let when = [
        micros(2025, 1, 1),
        None,
        micros(1900, 1, 1),
        micros(9999, 12, 31),
        micros(2025, 1, 1),
        micros(2025, 2, 29),
        micros(2024, 2, 29),
        micros(1970, 1, 1),
        None,
        micros(2025, 6, 30),
        micros(2025, 7, 1),
        micros(2025, 7, 2),
    ];
    let nums = [
        Some(1.0),
        None,
        Some(-5.0),
        Some(1e300),
        Some(-1e300),
        Some(f64::NAN),
        Some(f64::INFINITY),
        Some(0.0),
        Some(-0.0),
        Some(1e-300),
        Some(f64::NEG_INFINITY),
        Some(42.0),
    ];
    let n = if empty { 0 } else { keys.len() };
    let own = |v: &[Option<&str>]| -> ArrayRef {
        opt_strings(v.iter().take(n).map(|s| s.map(str::to_owned)).collect())
    };
    RecordBatch::try_from_iter([
        ("Key", own(&keys)),
        ("Other", own(&others)),
        (
            "When",
            Arc::new(TimestampMicrosecondArray::from(
                when.iter().take(n).copied().collect::<Vec<_>>(),
            )) as ArrayRef,
        ),
        ("Num", floats(nums.iter().take(n).copied().collect())),
    ])
    .unwrap()
}

pub fn c(table: &str, column: &str) -> FieldExpr {
    FieldExpr::column(table, column)
}

pub fn m(name: &str) -> FieldExpr {
    FieldExpr::measure("Sales", name)
}

pub fn visual(visual_type: &str, projections: Vec<(&str, FieldExpr)>, objects: Json) -> Visual {
    Visual {
        name: "v1".into(),
        visual_type: visual_type.into(),
        projections: projections
            .into_iter()
            .map(|(role, f)| projection(role, f))
            .collect(),
        objects,
        ..Visual::default()
    }
}

pub fn query(env: &QueryEnv, v: &Visual) -> DataView {
    let page = Page {
        name: "p1".into(),
        display_name: "Page 1".into(),
        visuals: vec![v.clone()],
        ..Page::default()
    };
    let report = Report {
        name: "r".into(),
        pages: vec![page],
        ..Report::default()
    };
    let page = &report.pages[0];
    env.query_visual(
        &report,
        page,
        &page.visuals[0],
        &InteractionState::new(),
        &QueryLimits::default(),
    )
    .unwrap_or_else(|e| panic!("{}: {e:?}", v.visual_type))
}

pub fn lit(raw: &str) -> Json {
    json!({"expr": {"Literal": {"Value": raw}}})
}

/// `objects` from `(object, property, literal)` triples.
pub fn objects(props: &[(&str, &str, &str)]) -> Json {
    let mut out = serde_json::Map::new();
    for (object, prop, raw) in props {
        let entry = out
            .entry((*object).to_owned())
            .or_insert_with(|| json!([{"properties": {}}]));
        entry[0]["properties"][*prop] = lit(raw);
    }
    Json::Object(out)
}
