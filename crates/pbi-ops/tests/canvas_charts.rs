//! Charts on the interactive canvas: what a reader sees when pointing at,
//! clicking, copying, drilling and redrawing them (synthetic PBIP with
//! inline M data).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::path::{Path, PathBuf};

use common::{Runner, mini_pbip, tmp_dir};
use serde_json::{Value, json};

/// Region, channel, item and amount of every row. South sells no Lamp on the
/// web and West only has one row, so that no two series have the same rows.
const ROWS: [(&str, &str, &str, i64); 6] = [
    ("North", "Web", "Chair", 10),
    ("North", "Store", "Chair", 20),
    ("North", "Web", "Lamp", 5),
    ("South", "Web", "Chair", 7),
    ("South", "Store", "Lamp", 3),
    ("West", "Store", "Chair", 9),
];

/// A visual of the page: name, type, `(role, field)` wells, objects and the
/// place of its left edge.
struct Chart<'a> {
    name: &'a str,
    kind: &'a str,
    wells: &'a [(&'a str, &'a str)],
    objects: Value,
    left: f64,
}

impl<'a> Chart<'a> {
    fn new(name: &'a str, kind: &'a str, wells: &'a [(&'a str, &'a str)]) -> Self {
        Self {
            name,
            kind,
            wells,
            objects: json!({}),
            left: 10.0,
        }
    }

    fn at(self, left: f64) -> Self {
        Self { left, ..self }
    }
}

fn field(name: &str) -> Value {
    let kind = if matches!(name, "Total" | "Double" | "Tint") {
        "Measure"
    } else {
        "Column"
    };
    json!({kind: {"Expression": {"SourceRef": {"Entity": "Sales"}}, "Property": name}})
}

/// A project with [`ROWS`] and `charts` next to a card with the total and a
/// region slicer on its Details page.
fn project(dir: &Path, charts: &[Chart<'_>]) -> PathBuf {
    let pbip = mini_pbip(dir);
    let rows: Vec<String> = (ROWS.iter())
        .map(|(region, channel, item, amount)| {
            format!("{{\"{region}\", \"{channel}\", \"{item}\", {amount}}}")
        })
        .collect();
    let text = |name: &str| {
        format!(
            "\tcolumn {name}\n\t\tdataType: string\n\t\tsummarizeBy: none\n\t\tsourceColumn: {name}\n\n"
        )
    };
    let table = format!(
        "table Sales\n\n\
         \tmeasure Total = SUM(Sales[Amount])\n\t\tformatString: 0\n\n\
         \tmeasure Double = 2 * [Total]\n\t\tformatString: 0\n\n\
         \tmeasure Tint = IF([Total] > 40, \"#C00000\", \"#107C10\")\n\n\
         {}{}{}\
         \tcolumn Amount\n\t\tdataType: int64\n\t\tsummarizeBy: sum\n\t\tsourceColumn: Amount\n\n\
         \tpartition Sales = m\n\t\tmode: import\n\t\tsource =\n\
         \t\t\t\tlet\n\
         \t\t\t\t    Source = #table(type table [Region = text, Channel = text, Item = text, Amount = number], {{{}}})\n\
         \t\t\t\tin\n\
         \t\t\t\t    Source\n",
        text("Region"),
        text("Channel"),
        text("Item"),
        rows.join(", ")
    );
    std::fs::write(
        dir.join("Mini.SemanticModel/definition/tables/Sales.tmdl"),
        table,
    )
    .unwrap();
    let details = dir.join("Mini.Report/definition/pages/details");
    std::fs::remove_dir_all(details.join("visuals/table")).unwrap();
    std::fs::write(
        details.join("page.json"),
        json!({"name": "details", "displayName": "Details", "displayOption": "FitToPage", "width": 1280, "height": 720})
            .to_string(),
    )
    .unwrap();
    let card = Chart::new("card", "card", &[("Values", "Total")]);
    let slicer = Chart::new("region", "slicer", &[("Values", "Region")]).at(300.0);
    for (chart, top, size) in (charts.iter().map(|c| (c, 120.0, (600.0, 560.0)))).chain([
        (&card, 10.0, (200.0, 100.0)),
        (&slicer, 10.0, (200.0, 100.0)),
    ]) {
        let mut state = json!({});
        for (role, name) in chart.wells {
            let well = &mut state[*role]["projections"];
            let projection = json!({"field": field(name), "queryRef": format!("Sales.{name}"), "nativeQueryRef": name, "active": well.is_null() || *role != "Category"});
            match well.as_array_mut() {
                Some(all) => all.push(projection),
                None => *well = json!([projection]),
            }
        }
        let body = json!({
            "$schema": "https://developer.microsoft.com/json-schemas/fabric/item/report/definition/visualContainer/2.4.0/schema.json",
            "name": chart.name,
            "position": {"x": chart.left, "y": top, "z": 0, "width": size.0, "height": size.1, "tabOrder": 0},
            "visual": {"visualType": chart.kind, "query": {"queryState": state}, "objects": chart.objects}
        });
        let path = details.join(format!("visuals/{}/visual.json", chart.name));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body.to_string()).unwrap();
    }
    pbip
}

/// An open project, its Details page rendered by the canvas.
struct Canvas {
    runner: Runner,
    doc: String,
}

impl Canvas {
    async fn open(pbip: &Path) -> Self {
        let runner = Runner::new();
        let doc = runner.open(json!({"path": pbip})).await;
        Self { runner, doc }
    }

    /// Runs `command` on the page with `params` added.
    async fn run(&self, command: &str, params: Value) -> Value {
        let mut all = json!({"docId": self.doc, "page": "Details"});
        let all_params = all.as_object_mut().unwrap();
        all_params.extend(params.as_object().unwrap().clone());
        self.runner.run(command, all).await
    }

    async fn page(&self) -> Value {
        self.run("canvas.render", json!({})).await
    }

    /// The page after a click on `hit`.
    async fn click(&self, hit: &str) -> Value {
        self.run("canvas.click", json!({"hitId": hit})).await["page"].clone()
    }

    async fn tooltip(&self, hit: &str) -> Vec<(String, String)> {
        let tip = self.run("canvas.tooltip", json!({"hitId": hit})).await;
        let text = |v: &Value| v.as_str().unwrap().to_owned();
        (tip["lines"].as_array().unwrap().iter())
            .map(|l| (text(&l["label"]), text(&l["value"])))
            .collect()
    }
}

/// The data point hits of `visual`, each once.
fn points(page: &Value, visual: &str) -> Vec<String> {
    let prefix = format!("{visual}|dataPoint|");
    let mut out: Vec<String> = (page["hitRegions"].as_array().unwrap().iter())
        .filter_map(|h| h["id"].as_str())
        .filter(|id| id.starts_with(&prefix))
        .map(str::to_owned)
        .collect();
    out.sort();
    out.dedup();
    out
}

fn svg(page: &Value) -> &str {
    page["svg"].as_str().unwrap()
}

/// The part of the page that draws `visual`.
fn drawn<'a>(page: &'a Value, visual: &str) -> &'a str {
    let svg = svg(page);
    let start = svg.find(&format!("data-hit=\"{visual}|visual\"")).unwrap();
    let rest = &svg[start..];
    let end = rest.match_indices("|visual\"").nth(1);
    &rest[..end.map_or(rest.len(), |(at, _)| at)]
}

/// The sum over the rows that have every value named in `lines`.
fn sum_of(lines: &[(String, String)]) -> i64 {
    let named = |label: &str| lines.iter().find(|l| l.0 == label).map(|l| l.1.as_str());
    (ROWS.iter())
        .filter(|(region, channel, item, _)| {
            named("Region").is_none_or(|r| r == *region)
                && named("Channel").is_none_or(|c| c == *channel)
                && named("Item").is_none_or(|i| i == *item)
        })
        .map(|r| r.3)
        .sum()
}

fn labels(lines: &[(String, String)]) -> Vec<&str> {
    lines.iter().map(|l| l.0.as_str()).collect()
}

/// Every chart with a legend: pointing at, clicking and copying a data
/// point gives the values it is drawn for, also when the legend has two
/// fields.
#[tokio::test(flavor = "multi_thread")]
async fn a_point_shows_filters_by_and_copies_the_values_it_is_drawn_for() {
    for (kind, legend) in [
        ("clusteredColumnChart", "Series"),
        ("barChart", "Series"),
        ("lineChart", "Series"),
        ("stackedAreaChart", "Series"),
        ("ribbonChart", "Series"),
        ("lineClusteredColumnComboChart", "Series"),
    ] {
        let wells = [
            ("Category", "Region"),
            (legend, "Channel"),
            (legend, "Item"),
            ("Y", "Total"),
        ];
        let dir = tmp_dir("pbi-ops-charts-");
        let pbip = project(dir.path(), &[Chart::new("chart", kind, &wells)]);
        let canvas = Canvas::open(&pbip).await;
        let page = canvas.page().await;
        let hits = points(&page, "chart");
        assert_eq!(hits.len(), ROWS.len(), "{kind}: {hits:?}");

        let mut shown = Vec::new();
        for hit in &hits {
            let lines = canvas.tooltip(hit).await;
            assert_eq!(
                labels(&lines),
                ["Region", "Channel", "Item", "Total"],
                "{kind}"
            );
            let total = sum_of(&lines).to_string();
            assert_eq!(lines[3].1, total, "{kind}: {lines:?}");
            let menu = canvas
                .run("canvas.contextMenu", json!({"hitId": hit}))
                .await;
            assert_eq!(menu["copyValue"], json!(total), "{kind}: {menu}");

            let clicked = canvas.click(hit).await;
            let card = format!(">{total}<");
            assert!(drawn(&clicked, "card").contains(&card), "{kind}: {lines:?}");
            let again = canvas.click(hit).await;
            assert_eq!(svg(&again), svg(&page), "{kind}: a second click undoes it");
            shown.push(total.parse::<i64>().unwrap());
        }

        assert_eq!(shown.iter().sum::<i64>(), 54, "{kind}: {shown:?}");
    }
}

/// A scatter chart leaves out the rows that a legend value does not have;
/// its points still find their own values.
#[tokio::test(flavor = "multi_thread")]
async fn scatter_points_of_sparse_legend_values_find_their_own_values() {
    let wells = [
        ("Category", "Region"),
        ("Series", "Channel"),
        ("Series", "Item"),
        ("X", "Double"),
        ("Y", "Total"),
    ];
    let dir = tmp_dir("pbi-ops-charts-");
    let pbip = project(dir.path(), &[Chart::new("chart", "scatterChart", &wells)]);
    let canvas = Canvas::open(&pbip).await;
    let page = canvas.page().await;
    let hits = points(&page, "chart");
    assert_eq!(hits.len(), ROWS.len(), "{hits:?}");

    for hit in &hits {
        let lines = canvas.tooltip(hit).await;
        assert_eq!(
            labels(&lines),
            ["Region", "Channel", "Item", "Double", "Total"]
        );
        let total = sum_of(&lines);
        assert_eq!(lines[3].1, (2 * total).to_string(), "{lines:?}");
        assert_eq!(lines[4].1, total.to_string(), "{lines:?}");
        let clicked = canvas.click(hit).await;
        let card = format!(">{total}<");
        assert!(drawn(&clicked, "card").contains(&card), "{lines:?}");
        canvas.click(hit).await;
    }
}

/// The points of small multiples belong to their panel.
#[tokio::test(flavor = "multi_thread")]
async fn points_of_small_multiples_belong_to_their_panel() {
    for kind in ["clusteredColumnChart", "clusteredBarChart", "lineChart"] {
        let wells = [
            ("Category", "Region"),
            ("Rows", "Channel"),
            ("Series", "Item"),
            ("Y", "Total"),
        ];
        let dir = tmp_dir("pbi-ops-charts-");
        let pbip = project(dir.path(), &[Chart::new("chart", kind, &wells)]);
        let canvas = Canvas::open(&pbip).await;
        let page = canvas.page().await;
        let hits = points(&page, "chart");
        assert_eq!(hits.len(), ROWS.len(), "{kind}: {hits:?}");

        for hit in &hits {
            let lines = canvas.tooltip(hit).await;
            let mut named = labels(&lines);
            named.sort_unstable();
            assert_eq!(named, ["Channel", "Item", "Region", "Total"], "{kind}");
            let total = sum_of(&lines).to_string();
            let value = lines.iter().find(|l| l.0 == "Total").unwrap();
            assert_eq!(value.1, total, "{kind}: {lines:?}");
            let clicked = canvas.click(hit).await;
            let card = format!(">{total}<");
            assert!(drawn(&clicked, "card").contains(&card), "{kind}: {lines:?}");
            canvas.click(hit).await;
        }
    }
}

/// Drilling into a column shows the level below it, and drilling up gives
/// the first drawing back.
#[tokio::test(flavor = "multi_thread")]
async fn drilling_into_a_column_shows_its_items_and_back() {
    let wells = [("Category", "Region"), ("Category", "Item"), ("Y", "Total")];
    let dir = tmp_dir("pbi-ops-charts-");
    let chart = Chart::new("chart", "clusteredColumnChart", &wells);
    let pbip = project(dir.path(), &[chart]);
    let canvas = Canvas::open(&pbip).await;
    let page = canvas.page().await;
    let hits = points(&page, "chart");
    assert_eq!(hits.len(), 3, "a column per region: {hits:?}");
    let lines = canvas.tooltip(&hits[0]).await;
    assert_eq!(lines[0], ("Region".to_owned(), "North".to_owned()));

    let down = canvas
        .run("canvas.drill", json!({"action": "down", "hitId": hits[0]}))
        .await;

    let items = points(&down, "chart");
    assert_eq!(items.len(), 2, "Chair and Lamp: {items:?}");
    let mut totals = Vec::new();
    for hit in &items {
        totals.push(canvas.tooltip(hit).await.last().unwrap().1.clone());
    }
    assert_eq!(totals, ["30", "5"]);
    let up = canvas
        .run("canvas.drill", json!({"action": "up", "visual": "chart"}))
        .await;
    assert_eq!(svg(&up), svg(&page));
}

/// Charts of one page share their colors. A redraw after a selection may
/// reuse the charts that did not change, but has to end up with the same
/// page as a first drawing in that state.
#[tokio::test(flavor = "multi_thread")]
async fn a_redraw_with_shared_colors_equals_a_first_drawing() {
    let by_channel = [
        ("Category", "Region"),
        ("Series", "Channel"),
        ("Y", "Total"),
    ];
    let of_channel = [("Category", "Channel"), ("Y", "Total")];
    let dir = tmp_dir("pbi-ops-charts-");
    let pbip = project(
        dir.path(),
        &[
            Chart::new("columns", "clusteredColumnChart", &by_channel),
            Chart::new("pie", "pieChart", &of_channel).at(640.0),
        ],
    );
    let canvas = Canvas::open(&pbip).await;
    let first = canvas.page().await;

    for region in ["West", "South", "North"] {
        let select = json!({"visual": "region", "values": [region]});
        let redrawn = canvas.run("canvas.setSlicer", select.clone()).await;

        let fresh = Canvas::open(&pbip).await;
        let drawn_first = fresh.run("canvas.setSlicer", select).await;
        assert_eq!(svg(&redrawn), svg(&drawn_first), "{region}");
        assert_ne!(svg(&redrawn), svg(&first), "{region}");
    }

    let reset = canvas.run("canvas.reset", json!({})).await;
    assert_eq!(svg(&reset), svg(&first));
}

/// A color from a measure follows the selection, through the render cache.
#[tokio::test(flavor = "multi_thread")]
async fn a_color_from_a_measure_follows_the_selection() {
    let wells = [("Category", "Channel"), ("Y", "Total")];
    let dir = tmp_dir("pbi-ops-charts-");
    let mut chart = Chart::new("chart", "clusteredColumnChart", &wells);
    chart.objects = json!({
        "dataPoint": [{"properties": {"defaultColor": {"solid": {"color": {"expr": field("Tint")}}}}}]
    });
    let pbip = project(dir.path(), &[chart]);
    let canvas = Canvas::open(&pbip).await;
    let (high, low) = ("#C00000", "#107C10");

    let page = canvas.page().await;
    let all = drawn(&page, "chart");
    assert!(all.contains(high) && !all.contains(low), "{all}");

    let south = json!({"visual": "region", "values": ["South"]});
    let page = canvas.run("canvas.setSlicer", south).await;
    let south = drawn(&page, "chart");
    assert!(south.contains(low) && !south.contains(high), "{south}");

    let page = canvas.run("canvas.reset", json!({})).await;
    let all = drawn(&page, "chart");
    assert!(all.contains(high) && !all.contains(low), "{all}");
}

/// A saved and reopened report draws its charts as before.
#[tokio::test(flavor = "multi_thread")]
async fn a_saved_and_reopened_report_draws_the_same_charts() {
    let wells = [
        ("Category", "Region"),
        ("Rows", "Channel"),
        ("Series", "Item"),
        ("Y", "Total"),
    ];
    let dir = tmp_dir("pbi-ops-charts-");
    let pbip = project(dir.path(), &[Chart::new("chart", "columnChart", &wells)]);
    let canvas = Canvas::open(&pbip).await;
    let select = json!({"visual": "region", "values": ["North"]});
    let page = canvas.run("canvas.setSlicer", select).await;
    let doc = json!({"docId": canvas.doc});
    canvas.runner.run("report.state.persist", doc.clone()).await;
    canvas.runner.run("doc.save", doc).await;

    let reopened = Canvas::open(&pbip).await.page().await;

    assert_eq!(svg(&reopened), svg(&page));
    assert_eq!(points(&reopened, "chart").len(), 3);
}
