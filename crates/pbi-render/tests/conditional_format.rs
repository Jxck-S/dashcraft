//! Conditional formatting and dynamic format strings end to end on a
//! synthetic model (`cf_support`): semantic query (hidden rule inputs,
//! per-cell effective format strings) → DataView → tables, matrices,
//! cards and charts → scene / SVG.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod cf_support;

use cf_support::*;
use pbi_engine::Value;
use pbi_model::{Page, Projection, Visual};
use pbi_render::dataview::{CellValue, DataView};
use pbi_render::query::{InteractionState, QueryEnv, QueryLimits};
use pbi_render::scene::{Color, Group, HitId, Node, PathSeg};
use pbi_render::svg::{SvgOptions, to_svg};
use pbi_render::theme::ThemeResolver;
use pbi_render::visuals::page::{
    PageViewState, RenderedPage, query_page_data, render_interactive_page_cached,
};
use pbi_render::visuals::{PageRenderOptions, VisualCache, render_report_page};
use pretty_assertions::assert_eq;
use serde_json::json;

fn query(env: &QueryEnv, v: &Visual) -> DataView {
    let page = page("p", vec![v.clone()]);
    env.query_visual(
        &report(&page),
        &page,
        v,
        &InteractionState::new(),
        &QueryLimits::default(),
    )
    .unwrap_or_else(|e| panic!("{}: {e:?}", v.name))
}

fn render(env: &QueryEnv, page: &Page) -> RenderedPage {
    render_report_page(
        env,
        &report(page),
        page,
        &ThemeResolver::default(),
        &InteractionState::new(),
        &PageRenderOptions::default(),
    )
}

fn find_group<'a>(g: &'a Group, id: &HitId) -> Option<&'a Group> {
    if g.id.as_ref() == Some(id) {
        return Some(g);
    }
    g.children.iter().find_map(|n| match n {
        Node::Group(c) => find_group(c, id),
        _ => None,
    })
}

fn walk<'a>(g: &'a Group, out: &mut Vec<&'a Node>) {
    for n in &g.children {
        out.push(n);
        if let Node::Group(c) = n {
            walk(c, out);
        }
    }
}

fn nodes(g: &Group) -> Vec<&Node> {
    let mut out = Vec::new();
    walk(g, &mut out);
    out
}

fn texts(g: &Group) -> Vec<String> {
    nodes(g)
        .into_iter()
        .filter_map(|n| match n {
            Node::Text(t) => Some(t.text.clone()),
            _ => None,
        })
        .collect()
}

/// The data-point group `(series, index)` of `visual`.
fn point<'a>(r: &'a RenderedPage, visual: &str, series: usize, index: usize) -> &'a Group {
    find_group(&r.scene.root, &HitId::data_point(visual, series, index))
        .unwrap_or_else(|| panic!("{visual} ({series}, {index}) not drawn"))
}

/// Fill colors of the rectangles and paths in a group, in order.
fn fills(g: &Group) -> Vec<String> {
    nodes(g)
        .into_iter()
        .filter_map(|n| match n {
            Node::Rect(r) => r.fill.filter(|p| p.opacity > 0.0).map(|p| p.color.to_hex()),
            Node::Path(p) => p.fill.filter(|p| p.opacity > 0.0).map(|p| p.color.to_hex()),
            _ => None,
        })
        .collect()
}

fn text_colors(g: &Group) -> Vec<(String, String)> {
    nodes(g)
        .into_iter()
        .filter_map(|n| match n {
            Node::Text(t) => Some((t.text.clone(), t.style.color.to_hex())),
            _ => None,
        })
        .collect()
}

fn cell_texts(cells: &[CellValue]) -> Vec<&str> {
    cells.iter().map(|c| c.formatted.as_str()).collect()
}

// ---- dynamic format strings --------------------------------------------------

#[test]
fn calculation_items_format_cells_with_their_own_format_strings() {
    let env = env();
    // Matrix: Region × item.
    let m = visual(
        "m",
        "pivotTable",
        (0.0, 0.0, 400.0, 200.0),
        vec![
            ("Rows", col("Region")),
            ("Columns", item()),
            ("Values", measure("Total Sales")),
        ],
        json!({}),
    );
    let dv = query(&env, &m);
    let matrix = dv.matrix.as_ref().unwrap();
    let north = &matrix.rows.children[1];
    assert_eq!(north.value.as_ref().unwrap().formatted, "North");
    // Current, YOY %, total column (no item: the measure's own format).
    assert_eq!(cell_texts(&north.cells), ["$300", "100.0%", "$300"]);
    assert_eq!(north.cells[0].format, None);
    assert_eq!(north.cells[1].format.as_deref(), Some("0.0%"));
    let east = &matrix.rows.children[0];
    assert_eq!(cell_texts(&east.cells), ["$120", "", "$120"]);
    assert_eq!(cell_texts(&matrix.rows.cells), ["$960", "82.4%", "$960"]);
    assert_eq!(dv.metadata[2].format_string.as_deref(), Some("\\$#,0"));

    // Table: Region, item, Total Sales; the total row has no item.
    let t = visual(
        "t",
        "tableEx",
        (0.0, 0.0, 400.0, 200.0),
        vec![
            ("Values", col("Region")),
            ("Values", item()),
            ("Values", measure("Total Sales")),
        ],
        json!({}),
    );
    let dv = query(&env, &t);
    let table = dv.table.as_ref().unwrap();
    let rows: Vec<Vec<&str>> = table.rows.iter().map(|r| cell_texts(r)).collect();
    assert_eq!(
        rows,
        [
            vec!["East", "Current", "$120"],
            vec!["North", "Current", "$300"],
            vec!["North", "YOY %", "100.0%"],
            vec!["South", "Current", "$500"],
            vec!["South", "YOY %", "50.0%"],
            vec!["West", "Current", "$40"],
            vec!["West", "YOY %", "-100.0%"],
        ]
    );
    assert_eq!(cell_texts(table.totals.as_ref().unwrap())[2], "$960");

    // Cards: one under the YOY % item (visual filter), one without.
    let mut yoy = visual(
        "yoy",
        "cardVisual",
        (0.0, 0.0, 200.0, 100.0),
        vec![("Data", measure("Total Sales"))],
        json!({}),
    );
    yoy.filters = vec![item_filter("YOY %")];
    let single = query(&env, &yoy).single.unwrap();
    assert_eq!(single.formatted, "82.4%");
    assert_eq!(single.format.as_deref(), Some("0.0%"));
    let plain = visual(
        "plain",
        "cardVisual",
        (0.0, 120.0, 200.0, 100.0),
        vec![("Data", measure("Total Sales"))],
        json!({}),
    );
    let single = query(&env, &plain).single.unwrap();
    assert_eq!((single.formatted.as_str(), single.format), ("$960", None));

    // Rendered: the card shows the percent, the matrix both formats.
    let r = render(&env, &page("p", vec![yoy, m]));
    let all = texts(&r.scene.root);
    assert!(all.contains(&"82.4%".to_owned()), "{all:?}");
    assert!(all.contains(&"100.0%".to_owned()) && all.contains(&"$300".to_owned()));
}

#[test]
fn measure_format_string_definitions_format_per_row() {
    let env = env();
    let t = visual(
        "t",
        "tableEx",
        (0.0, 0.0, 300.0, 200.0),
        vec![("Values", col("Region")), ("Values", measure("Scaled"))],
        json!({}),
    );
    let dv = query(&env, &t);
    let table = dv.table.as_ref().unwrap();
    let scaled: Vec<(&str, Option<&str>)> = table
        .rows
        .iter()
        .map(|r| (r[1].formatted.as_str(), r[1].format.as_deref()))
        .collect();
    assert_eq!(
        scaled,
        [
            ("120", Some("0")),
            ("300.0", Some("#,0.0")),
            ("500.0", Some("#,0.0")),
            ("40", Some("0"))
        ]
    );
    assert_eq!(table.totals.as_ref().unwrap()[1].formatted, "960.0");
}

#[test]
fn chart_labels_use_each_cells_format_string() {
    let env = env();
    // Display units in thousands: the currency value scales, the YOY %
    // value keeps its percent format.
    let chart = visual(
        "c",
        "clusteredColumnChart",
        (0.0, 0.0, 500.0, 300.0),
        vec![("Category", item()), ("Y", measure("Total Sales"))],
        json!({"labels": [{"properties": {"show": prop("true"), "labelDisplayUnits": prop("1000D")}}]}),
    );
    let dv = query(&env, &chart);
    let values = &dv.categorical.as_ref().unwrap().values[0].values;
    assert_eq!(cell_texts(values), ["$960", "82.4%"]);
    let r = render(&env, &page("p", vec![chart]));
    let labels = texts(&r.scene.root);
    assert!(labels.contains(&"82.4%".to_owned()), "{labels:?}");
    assert!(labels.contains(&"$1K".to_owned()), "{labels:?}");
}

#[test]
fn chart_labels_show_the_measure_chosen_for_them() {
    for kind in ["clusteredColumnChart", "lineChart"] {
        let env = env();
        let shown = |labels: serde_json::Value| {
            let chart = visual(
                "c",
                kind,
                (0.0, 0.0, 500.0, 300.0),
                vec![("Category", col("Region")), ("Y", measure("Total Sales"))],
                json!({ "labels": labels }),
            );
            let r = render(&env, &page("p", vec![chart]));
            texts(&r.scene.root)
        };
        let show = json!({"properties": {"show": prop("true")}});
        let other = json!({
            "properties": {"dynamicLabelValue": {"expr": measure_expr("Status Color")}},
            "selector": {
                "data": [{"dataViewWildcard": {"matchingOption": 1}}],
                "metadata": "Sales.Total Sales",
            },
        });

        let own = shown(json!([show]));
        let chosen = shown(json!([show, other]));

        assert!(!own.iter().any(|t| t.starts_with('#')), "{kind}: {own:?}");
        assert!(
            chosen.iter().any(|t| t.starts_with('#')),
            "{kind}: {chosen:?}"
        );
    }
}

// ---- tables and matrices -------------------------------------------------------

#[test]
fn table_gradients_field_values_data_bars_and_icons() {
    let env = env();
    let t = showcase_table("t", (0.0, 0.0, 420.0, 220.0));
    let dv = query(&env, &t);
    // The field-value measures are hidden inputs, not columns.
    let hidden: Vec<&str> = dv
        .metadata
        .iter()
        .filter(|m| m.hidden)
        .map(|m| m.query_ref.as_str())
        .collect();
    assert_eq!(hidden, ["Sales.Status Color", "Sales.Status Icon"]);
    let table = dv.table.as_ref().unwrap();
    assert_eq!(table.columns, [0, 1, 2]);
    assert_eq!(table.hidden.len(), 2);
    assert_eq!(
        cell_texts(&table.hidden[0].values),
        ["#00AA00", "#00AA00", "#00AA00", "Red"]
    );
    assert!(dv.warnings.is_empty(), "{:?}", dv.warnings);

    let r = render(&env, &page("p", vec![t]));
    // Rows: East 120, North 300, South 500, West 40. Background gradient
    // over 40..500 from white to #118DFF.
    let bg: Vec<String> = (0..4)
        .map(|i| fills(point(&r, "t", 1, i))[0].clone())
        .collect();
    assert_eq!(bg, ["#D6EBFF", "#78BFFF", "#118DFF", "#FFFFFF"]);
    // Region font colors from [Status Color].
    let regions: Vec<(String, String)> = (0..4)
        .map(|i| text_colors(point(&r, "t", 0, i))[0].clone())
        .collect();
    assert_eq!(
        regions,
        [
            ("East".to_owned(), "#00AA00".to_owned()),
            ("North".to_owned(), "#00AA00".to_owned()),
            ("South".to_owned(), "#00AA00".to_owned()),
            ("West".to_owned(), "#FF0000".to_owned()),
        ]
    );
    // Icons from [Status Icon]: up arrows (green) except West (red).
    let icon_color = |i: usize| {
        let cell = point(&r, "t", 1, i);
        let icon = nodes(cell)
            .into_iter()
            .find_map(|n| match n {
                Node::Group(g) if g.class.as_deref() == Some("pbi-cf-icon") => Some(g),
                _ => None,
            })
            .expect("icon");
        nodes(icon)
            .into_iter()
            .filter_map(|n| match n {
                Node::Path(p) => p.stroke.as_ref().map(|s| s.color.to_hex()),
                _ => None,
            })
            .next_back()
            .expect("arrow")
    };
    assert_eq!(icon_color(0), "#64B178");
    assert_eq!(icon_color(3), "#F36D5F");
    // Data bars on Margin (20, 60, 220, -20): the axis sits at 20/240 of
    // the bar area; West's bar is red and left of it.
    let bar_rects = |i: usize| -> Vec<(String, f64, f64)> {
        nodes(point(&r, "t", 2, i))
            .into_iter()
            .filter_map(|n| match n {
                Node::Rect(rect) => rect
                    .fill
                    .filter(|p| p.opacity > 0.0)
                    .map(|p| (p.color.to_hex(), rect.rect.x, rect.rect.width)),
                _ => None,
            })
            .collect()
    };
    let south = bar_rects(2);
    let west = bar_rects(3);
    assert_eq!(south[0].0, "#5FA35F");
    assert_eq!(west[0].0, "#D64554");
    let axis = south[1].clone();
    assert_eq!(axis.0, "#252423");
    let area = south[0].2 / (1.0 - 20.0 / 240.0);
    assert!((west[0].2 - area * 20.0 / 240.0).abs() < 0.01, "{west:?}");
    assert!((west[0].1 + west[0].2 - south[0].1).abs() < 0.01);
    // The values are still drawn over the bars.
    let margin_texts = texts(point(&r, "t", 2, 3));
    assert_eq!(margin_texts, ["-20"]);
}

#[test]
fn table_rules_and_font_gradients_with_blanks() {
    let env = env();
    // West has no Sales 2026, and Total Sales keeps its row.
    let sales = measure_expr("Sales 2026");
    let t = visual(
        "t",
        "tableEx",
        (0.0, 0.0, 400.0, 200.0),
        vec![
            ("Values", col("Region")),
            ("Values", measure("Sales 2026")),
            ("Values", measure("Total Sales")),
        ],
        json!({"values": [
            values_entry("Sales.Region", 1, json!({"fontColor": cf(measure_expr("Status Color"))})),
            values_entry("Sales.Sales 2026", 1, json!({
                "fontColor": cf(gradient3(sales.clone(), "#FF0000", "#FFFFFF", "#0000FF")),
                "backColor": cf(rules(vec![
                    (cmp(&sales, 0, "null"), "'#C8C6C4'"),
                    (cmp(&sales, 3, "150D"), "'#F4B6BB'"),
                    (and(cmp(&sales, 2, "150D"), cmp(&sales, 3, "250D")), "'#FCE6A4'"),
                ]))
            }))
        ]}),
    );
    let r = render(&env, &page("p", vec![t]));
    let back: Vec<Vec<String>> = (0..4).map(|i| fills(point(&r, "t", 1, i))).collect();
    assert_eq!(
        back,
        [
            vec!["#F4B6BB".to_owned()],
            vec!["#FCE6A4".to_owned()],
            vec![],
            vec!["#C8C6C4".to_owned()],
        ]
    );
    // Font over 120..300 (middle 210): red → white → blue.
    let font: Vec<(String, String)> = (0..3)
        .map(|i| text_colors(point(&r, "t", 1, i))[0].clone())
        .collect();
    assert_eq!(
        font,
        [
            ("$120".to_owned(), "#FF0000".to_owned()),
            ("$200".to_owned(), "#FFE3E3".to_owned()),
            ("$300".to_owned(), "#0000FF".to_owned()),
        ]
    );
    assert!(texts(point(&r, "t", 1, 3)).is_empty());
}

#[test]
fn matrix_rules_apply_to_values_not_totals() {
    let env = env();
    let m = showcase_matrix("m", (0.0, 0.0, 420.0, 220.0));
    let r = render(&env, &page("p", vec![m]));
    // Grid columns: Region, Current, YOY %, Total. Rows East, North,
    // South, West.
    let colors = |row: usize| -> Vec<Option<String>> {
        (1..4)
            .map(|c| fills(point(&r, "m", c, row)).first().cloned())
            .collect()
    };
    let green = Some("#B7E1B4".to_owned());
    assert_eq!(colors(0), [green.clone(), Some("#C8C6C4".into()), None]);
    assert_eq!(colors(1), [green.clone(), green.clone(), None]);
    assert_eq!(colors(2), [green.clone(), Some("#FCE6A4".into()), None]);
    assert_eq!(colors(3), [green, Some("#F4B6BB".into()), None]);
}

// ---- charts -------------------------------------------------------------------

#[test]
fn chart_conditional_fills() {
    let env = env();
    let margin = measure_expr("Margin");
    let column = visual(
        "column",
        "clusteredColumnChart",
        (0.0, 0.0, 400.0, 300.0),
        vec![("Category", col("Region")), ("Y", measure("Margin"))],
        data_point_fill(gradient2(margin.clone(), "#FFFFFF", "#000000")),
    );
    let pie = visual(
        "pie",
        "pieChart",
        (400.0, 0.0, 400.0, 300.0),
        vec![("Category", col("Region")), ("Y", measure("Total Sales"))],
        data_point_fill(measure_expr("Status Color")),
    );
    let funnel = visual(
        "funnel",
        "funnel",
        (800.0, 0.0, 400.0, 300.0),
        vec![("Category", col("Region")), ("Y", measure("Total Sales"))],
        data_point_fill(rules(vec![(cmp(&margin, 3, "50D"), "'#FF0000'")])),
    );
    let treemap = visual(
        "treemap",
        "treemap",
        (0.0, 300.0, 400.0, 300.0),
        vec![("Group", col("Region")), ("Values", measure("Total Sales"))],
        data_point_fill(measure_expr("Status Color")),
    );
    let scatter = visual(
        "scatter",
        "scatterChart",
        (400.0, 300.0, 400.0, 300.0),
        vec![
            ("Details", col("Region")),
            ("X", measure("Margin")),
            ("Y", measure("Total Sales")),
        ],
        data_point_fill(measure_expr("Status Color")),
    );
    let r = render(
        &env,
        &page("p", vec![column, pie, funnel, treemap, scatter]),
    );
    let col_fill: Vec<String> = (0..4)
        .map(|i| fills(point(&r, "column", 0, i))[0].clone())
        .collect();
    assert_eq!(col_fill, ["#D5D5D5", "#AAAAAA", "#000000", "#FFFFFF"]);
    let pie_fill: Vec<String> = (0..4)
        .map(|i| fills(point(&r, "pie", 0, i))[0].clone())
        .collect();
    assert_eq!(pie_fill, ["#00AA00", "#00AA00", "#00AA00", "#FF0000"]);
    assert_eq!(fills(point(&r, "treemap", 0, 3))[0], "#FF0000");
    assert_eq!(fills(point(&r, "treemap", 0, 0))[0], "#00AA00");
    // Funnel: Margin < 50 in red, the others keep the default color.
    let funnel_fill: Vec<String> = (0..4)
        .map(|i| fills(point(&r, "funnel", 0, i))[0].clone())
        .collect();
    let base = ThemeResolver::default().data_color(0).to_hex();
    assert_eq!(
        funnel_fill,
        ["#FF0000".into(), base.clone(), base, "#FF0000".into()]
    );
    let scatter_fills: Vec<String> = nodes(&r.scene.root)
        .into_iter()
        .filter_map(|n| match n {
            Node::Group(g)
                if matches!(&g.id, Some(id) if id.visual == "scatter" && id != &HitId::visual("scatter")) =>
            {
                fills(g).first().cloned()
            }
            _ => None,
        })
        .collect();
    assert!(
        scatter_fills.contains(&"#FF0000".to_owned()),
        "{scatter_fills:?}"
    );
    assert!(
        scatter_fills.contains(&"#00AA00".to_owned()),
        "{scatter_fills:?}"
    );
}

// ---- determinism, cache, diagnostics ---------------------------------------------

fn showcase_page() -> Page {
    page(
        "showcase",
        vec![
            showcase_table("t", (0.0, 0.0, 420.0, 220.0)),
            showcase_matrix("m", (440.0, 0.0, 420.0, 220.0)),
        ],
    )
}

#[test]
fn renders_are_deterministic() {
    let env = env();
    let page = showcase_page();
    let a = to_svg(&render(&env, &page).scene, &SvgOptions::default());
    let b = to_svg(
        &render(&cf_support::env(), &page).scene,
        &SvgOptions::default(),
    );
    assert_eq!(a, b);
}

#[test]
fn the_render_cache_follows_rule_changes() {
    let env = env();
    let theme = ThemeResolver::default();
    let state = InteractionState::new();
    let opts = PageRenderOptions::default();
    let view = PageViewState::new();
    let cache = VisualCache::new();
    let draw = |page: &Page, cache: Option<&VisualCache>| {
        let report = report(page);
        let data = query_page_data(&env, &report, page, &state, &opts.limits);
        let r = render_interactive_page_cached(
            &report, page, &theme, &state, &opts, &view, &data, cache,
        );
        to_svg(&r.page.scene, &SvgOptions::default())
    };
    let first = showcase_page();
    let svg1 = draw(&first, Some(&cache));
    assert_eq!(svg1, draw(&first, Some(&cache)));
    let hits = cache.stats().hits;
    // A new maximum color, and font colors from a gradient on Margin
    // instead of [Status Color] (a different hidden input).
    let mut second = first.clone();
    let table = &mut second.visuals[0];
    table.objects["values"][1]["properties"]["backColor"] =
        cf(gradient2(measure_expr("Total Sales"), "#FFFFFF", "#E81123"));
    table.objects["values"][0]["properties"]["fontColor"] =
        cf(gradient2(measure_expr("Margin"), "#000000", "#00FF00"));
    let svg2 = draw(&second, Some(&cache));
    assert_ne!(svg1, svg2);
    assert!(svg2.contains("#E81123") && !svg1.contains("#E81123"));
    assert_eq!(svg2, draw(&second, None));
    // The unchanged matrix was reused.
    assert!(cache.stats().hits > hits);
}

#[test]
fn rules_color_the_parts_that_have_one_color_per_visual() {
    let env = env();
    let sales = measure_expr("Total Sales");
    let above = |limit: &str| rules(vec![(cmp(&sales, 1, limit), "'#112233'")]);
    let entry = |name: &str, expr: serde_json::Value| {
        let mut properties = json!({"show": prop("true")});
        properties[name] = cf(expr);
        json!([{"properties": properties}])
    };
    let mut card = visual(
        "card",
        "card",
        (0.0, 0.0, 300.0, 150.0),
        vec![("Values", measure("Total Sales"))],
        json!({"labels": entry("color", above("900D"))}),
    );
    card.container_objects = json!({"title": [{"properties": {
        "show": prop("true"),
        "text": prop("'Sales'"),
        "fontColor": cf(above("900D"))
    }}]});
    let mut low = visual(
        "low",
        "card",
        (0.0, 200.0, 300.0, 150.0),
        vec![("Values", measure("Total Sales"))],
        json!({"labels": entry("color", above("1000D"))}),
    );
    low.container_objects = card.container_objects.clone();
    let columns = visual(
        "columns",
        "clusteredColumnChart",
        (400.0, 0.0, 400.0, 300.0),
        vec![("Category", col("Region")), ("Y", measure("Total Sales"))],
        json!({"labels": entry("color", above("900D"))}),
    );
    for v in [&card, &low, &columns] {
        let warnings = query(&env, v).warnings;
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    let r = render(&env, &page("p", vec![card, low, columns]));
    let colored: Vec<String> = text_colors(&r.scene.root)
        .into_iter()
        .filter(|(_, color)| color == "#112233")
        .map(|(text, _)| text)
        .collect();
    assert_eq!(
        colored,
        ["Sales", "$960", "Sales", "$120", "$300", "$500", "$40"]
    );
}

#[test]
fn measures_and_theme_colors_color_headers_backgrounds_and_borders() {
    let env = env();
    let sales = measure_expr("Total Sales");
    let theme_color = |id: u8| json!({"ThemeDataColor": {"ColorId": id, "Percent": 0}});
    let high = json!({"Conditional": {
        "Cases": [{"Condition": cmp(&sales, 1, "900D"), "Value": theme_color(2)}]
    }});
    let shown = |name: &str, expr: serde_json::Value| {
        let mut properties = json!({"show": prop("true")});
        properties[name] = cf(expr);
        json!([{"properties": properties}])
    };
    let mut table = visual(
        "table",
        "tableEx",
        (0.0, 0.0, 300.0, 200.0),
        vec![("Values", col("Region"))],
        json!({"columnHeaders": [{"properties": {"fontColor": cf(measure_expr("Status Color"))}}]}),
    );
    table.container_objects = json!({
        "background": shown("color", measure_expr("Named Color")),
        "border": shown("color", high)
    });
    assert!(query(&env, &table).warnings.is_empty());

    let r = render(&env, &page("p", vec![table.clone()]));
    let header = text_colors(&r.scene.root)
        .into_iter()
        .find(|(text, _)| text == "Region")
        .unwrap();
    assert_eq!(header.1, "#00AA00");
    let svg = to_svg(&r.scene, &SvgOptions::default());
    let theme = ThemeResolver::default().color(&theme_color(2)).unwrap();
    assert!(svg.contains(r##"fill="#FF0000""##), "{svg}");
    assert!(
        svg.contains(&format!(r#"stroke="{}""#, theme.to_hex())),
        "{svg}"
    );

    table.container_objects =
        json!({"background": shown("color", rules(vec![(cmp(&sales, 1, "1000D"), "'#112233'")]))});
    let r = render(&env, &page("p", vec![table]));
    let svg = to_svg(&r.scene, &SvgOptions::default());
    assert!(
        !svg.contains("#112233") && svg.contains(r##"fill="#FFFFFF""##),
        "{svg}"
    );
}

#[test]
fn a_measure_can_name_a_color_of_the_theme() {
    let env = env();
    let card = visual(
        "card",
        "card",
        (0.0, 0.0, 300.0, 150.0),
        vec![("Values", measure("Total Sales"))],
        json!({"labels": [{"properties": {"color": cf(measure_expr("Theme Name"))}}]}),
    );
    let r = render(&env, &page("p", vec![card]));
    let value = text_colors(&r.scene.root)
        .into_iter()
        .find(|(text, _)| text == "$960")
        .unwrap();
    let bad = ThemeResolver::default().named_color("bad").unwrap();
    assert_eq!(value.1, bad.to_hex());
}

#[test]
fn rules_of_a_visual_follow_its_own_filters() {
    let env = env();
    let sales = measure_expr("Total Sales");
    let card = |name: &str, y: f64| {
        visual(
            name,
            "card",
            (0.0, y, 300.0, 150.0),
            vec![("Values", measure("Total Sales"))],
            json!({"labels": [{"properties": {
                "color": cf(rules(vec![(cmp(&sales, 1, "900D"), "'#112233'")]))
            }}]}),
        )
    };
    let all = card("all", 0.0);
    let mut north = card("north", 200.0);
    north.filters = vec![region_filter("North")];
    let r = render(&env, &page("p", vec![all, north]));
    let colors = text_colors(&r.scene.root);
    let color_of = |value: &str| {
        colors
            .iter()
            .find(|(text, _)| text == value)
            .map(|(_, color)| color.as_str())
    };
    assert_eq!(color_of("$960"), Some("#112233"));
    assert!(
        color_of("$300").is_some_and(|color| color != "#112233"),
        "{colors:?}"
    );
}

#[test]
fn a_color_that_fails_is_reported_with_its_property() {
    let env = env();
    let mut card = visual(
        "card",
        "card",
        (0.0, 0.0, 300.0, 150.0),
        vec![("Values", measure("Total Sales"))],
        json!({"labels": [{"properties": {"color": cf(measure_expr("Broken"))}}]}),
    );
    card.container_objects = json!({"title": [{"properties": {
        "fontColor": cf(rules(vec![(cmp(&measure_expr("Missing"), 1, "1D"), "'#112233'")]))
    }}]});
    let warnings = query(&env, &card).warnings;
    assert!(warnings.iter().all(|w| w.not_applied), "{warnings:?}");
    let named: Vec<&str> = warnings
        .iter()
        .map(|w| w.message.split(" not applied").next().unwrap())
        .collect();
    assert_eq!(named, ["title.fontColor", "labels.color"]);
}

#[test]
fn unsupported_and_broken_rules_render_without_formatting() {
    let env = env();
    let t = visual(
        "t",
        "tableEx",
        (0.0, 0.0, 400.0, 200.0),
        vec![
            ("Values", col("Region")),
            ("Values", measure("Total Sales")),
        ],
        json!({
            "values": [
                values_entry("Sales.Total Sales", 1, json!({"backColor": cf(json!({"FillRule": {
                    "Input": measure_expr("Total Sales"),
                    "FillRule": {"stepped": {}}
                }}))})),
                values_entry("Sales.Region", 1, json!({"fontColor": cf(measure_expr("Broken"))})),
                values_entry("Sales.Region", 1, json!({"backColor": cf(measure_expr("Missing"))}))
            ]
        }),
    );
    let dv = query(&env, &t);
    let warnings: Vec<&str> = dv.warnings.iter().map(|w| w.message.as_str()).collect();
    assert_eq!(warnings.len(), 3, "{warnings:?}");
    assert!(
        warnings
            .iter()
            .all(|w| w.starts_with("conditional formatting"))
    );
    assert!(dv.warnings.iter().all(|w| w.not_applied));
    assert!(warnings.iter().any(|w| w.contains("stepped")));
    assert!(warnings.iter().any(|w| w.contains("Missing")));
    assert!(warnings.iter().any(|w| w.contains("Broken")));
    // No hidden input survived; the table renders plainly.
    assert!(dv.metadata.iter().all(|m| !m.hidden));
    let r = render(&env, &page("p", vec![t]));
    assert!(fills(point(&r, "t", 1, 0)).is_empty());
    assert_eq!(text_colors(point(&r, "t", 0, 0))[0].1, "#252423");
}

#[test]
fn hidden_inputs_keep_rows_power_bi_would_show() {
    // A field-value measure that is never BLANK keeps rows whose visible
    // values are all BLANK (as in Power BI, where the formatting measure
    // is part of the visual's query).
    let env = env();
    let mut t = visual(
        "t",
        "tableEx",
        (0.0, 0.0, 400.0, 200.0),
        vec![("Values", col("Region")), ("Values", measure("Sales 2026"))],
        json!({}),
    );
    let plain = query(&env, &t);
    assert_eq!(plain.table.as_ref().unwrap().rows.len(), 3);
    t.objects = json!({"values": [values_entry(
        "Sales.Sales 2026",
        1,
        json!({"fontColor": cf(measure_expr("Status Color"))})
    )]});
    let formatted = query(&env, &t);
    let table = formatted.table.unwrap();
    assert_eq!(table.rows.len(), 4);
    assert_eq!(table.rows[3][0].raw, Value::from("West"));
    assert!(table.rows[3][1].is_blank());
    assert_eq!(table.hidden[0].values[3].formatted, "Red");
    assert_eq!(table.hidden[0].total.as_ref().unwrap().formatted, "#00AA00");
    assert_eq!(Color::parse("#00AA00"), Some(Color::rgb(0, 0xAA, 0)));
}

fn legend_chart(visual_type: &str, expr: serde_json::Value) -> Visual {
    visual(
        "chart",
        visual_type,
        (0.0, 0.0, 500.0, 300.0),
        vec![
            ("Category", col("Product")),
            ("Series", col("Region")),
            ("Y", measure("Total Sales")),
        ],
        chart_color("dataPoint", "fill", expr, by_role("Series", true)),
    )
}

fn by_role(role: &str, matched: bool) -> serde_json::Value {
    let mut selector = json!({"data": [{"roles": [role]}]});
    if matched {
        selector["hierarchyMatching"] = json!(1);
    }
    selector
}

fn every_point() -> serde_json::Value {
    json!({"data": [{"dataViewWildcard": {"matchingOption": 1}}]})
}

fn chart_color(
    object: &str,
    prop: &str,
    expr: serde_json::Value,
    selector: serde_json::Value,
) -> serde_json::Value {
    json!({object: [{"properties": {prop: cf(expr)}, "selector": selector}]})
}

fn sales_by_region(visual_type: &str, objects: serde_json::Value) -> Visual {
    let mut v = visual(
        "chart",
        visual_type,
        (0.0, 0.0, 500.0, 300.0),
        vec![("Category", col("Region")), ("Y", measure("Total Sales"))],
        objects,
    );
    v.sort = vec![pbi_model::SortItem {
        field: measure("Total Sales"),
        direction: pbi_model::SortDirection::Descending,
    }];
    v
}

fn draw(env: &QueryEnv, v: &Visual) -> RenderedPage {
    render(env, &page("p", vec![v.clone()]))
}

fn strokes(g: &Group) -> Vec<String> {
    nodes(g)
        .into_iter()
        .filter_map(|n| match n {
            Node::Path(p) => p.stroke.as_ref().map(|s| s.color.to_hex()),
            _ => None,
        })
        .collect()
}

fn group_of_class<'a>(g: &'a Group, class: &str) -> &'a Group {
    nodes(g)
        .into_iter()
        .find_map(|n| match n {
            Node::Group(c) if c.class.as_deref() == Some(class) => Some(c),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no group {class}"))
}

#[test]
fn a_gradient_colors_each_legend_value_by_its_total() {
    let env = env();
    let sales = measure_expr("Total Sales");
    let v = legend_chart(
        "clusteredColumnChart",
        gradient2(sales, "#000000", "#0000E6"),
    );

    let dv = query(&env, &v);
    let r = render(&env, &page("p", vec![v]));

    assert_eq!(dv.warnings, []);
    assert_eq!(fills(point(&r, "chart", 0, 0)), ["#000028"]);
    assert_eq!(fills(point(&r, "chart", 1, 0)), ["#000082"]);
    assert_eq!(fills(point(&r, "chart", 1, 1)), ["#000082"]);
    assert_eq!(fills(point(&r, "chart", 2, 0)), ["#0000E6"]);
}

#[test]
fn a_measure_colors_the_legend_values_of_every_chart_type() {
    let env = env();
    for kind in [
        "barChart",
        "hundredPercentStackedColumnChart",
        "ribbonChart",
        "stackedAreaChart",
    ] {
        let v = legend_chart(kind, measure_expr("Status Color"));

        let r = render(&env, &page("p", vec![v]));

        let svg = to_svg(&r.scene, &SvgOptions::default());
        assert!(svg.contains("#00AA00") && svg.contains("#FF0000"), "{kind}");
        assert!(!svg.contains("#118DFF"), "{kind} still has a default color");
    }
}

#[test]
fn a_color_set_for_one_legend_value_wins_over_the_rule() {
    let env = env();
    let mut v = legend_chart("clusteredColumnChart", measure_expr("Status Color"));
    let south = json!({
        "properties": {"fill": color("#123456")},
        "selector": {"data": [{"scopeId": {"Comparison": {
            "ComparisonKind": 0,
            "Left": {"Column": {"Expression": {"SourceRef": {"Entity": "Sales"}}, "Property": "Region"}},
            "Right": lit("'South'")
        }}}]}
    });
    v.objects["dataPoint"].as_array_mut().unwrap().push(south);

    let r = render(&env, &page("p", vec![v]));

    assert_eq!(fills(point(&r, "chart", 1, 0)), ["#00AA00"]);
    assert_eq!(fills(point(&r, "chart", 2, 0)), ["#123456"]);
}

#[test]
fn a_chart_with_a_legend_and_no_rule_asks_no_extra_query() {
    let env = env();
    let mut v = legend_chart("clusteredColumnChart", measure_expr("Status Color"));
    v.objects = json!({"dataPoint": [{"properties": {"fill": color("#123456")}}]});

    let dv = query(&env, &v);

    assert!(dv.legend.is_none());
}

#[test]
fn lines_with_a_legend_take_one_color_each() {
    let env = env();
    let v = legend_chart("lineChart", measure_expr("Status Color"));

    let r = render(&env, &page("p", vec![v]));

    let ink = strokes(group_of_class(&r.scene.root, "pbi-lines"));
    assert_eq!(ink, ["#00AA00", "#00AA00"]);
}

#[test]
fn a_gradient_colors_a_card_and_a_title() {
    let env = env();
    let between = |low: &str, high: &str| {
        json!({"FillRule": {"Input": measure_expr("Total Sales"), "FillRule": {"linearGradient2": {
            "min": {"color": lit("'#000000'"), "value": lit(low)},
            "max": {"color": lit("'#0000C8'"), "value": lit(high)}
        }}}})
    };
    let mut v = visual(
        "card",
        "card",
        (0.0, 0.0, 300.0, 200.0),
        vec![("Values", measure("Total Sales"))],
        json!({"labels": [{"properties": {"color": cf(between("0D", "1920D"))}}]}),
    );
    v.container_objects = json!({"title": [{"properties": {
        "show": prop("true"),
        "text": prop("'Heading'"),
        "fontColor": cf(between("0D", "960D"))
    }}]});

    let dv = query(&env, &v);
    let r = render(&env, &page("p", vec![v]));

    assert_eq!(dv.warnings, []);
    let colors = text_colors(&r.scene.root);
    let color_of = |text: &str| {
        colors
            .iter()
            .find(|(t, _)| t == text)
            .map(|(_, c)| c.as_str())
    };
    assert_eq!(color_of("$960"), Some("#000064"));
    assert_eq!(color_of("Heading"), Some("#0000C8"));
}

#[test]
fn a_waterfall_takes_its_own_colors_from_measures_and_reports_a_color_it_lacks() {
    let env = env();
    let v = visual(
        "w",
        "waterfallChart",
        (0.0, 0.0, 500.0, 300.0),
        vec![("Category", col("Region")), ("Y", measure("Margin"))],
        json!({
            "sentimentColors": [{"properties": {
                "increaseFill": cf(measure_expr("Status Color")),
                "decreaseFill": cf(measure_expr("Named Color")),
                "totalFill": cf(gradient2(measure_expr("Margin"), "#000000", "#0000C8"))
            }}],
            "dataPoint": [{"properties": {"fill": cf(measure_expr("Status Color"))}}]
        }),
    );

    let dv = query(&env, &v);
    let r = render(&env, &page("p", vec![v]));

    let svg = to_svg(&r.scene, &SvgOptions::default());
    for color in ["#00AA00", "#FF0000", "#000064"] {
        assert!(svg.contains(color), "{color}");
    }
    let warnings: Vec<&str> = dv.warnings.iter().map(|w| w.message.as_str()).collect();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("dataPoint.fill"), "{warnings:?}");
}

#[test]
fn a_gauge_takes_its_fill_from_a_rule() {
    let env = env();
    let sales = measure_expr("Total Sales");
    let v = visual(
        "gauge",
        "gauge",
        (0.0, 0.0, 300.0, 200.0),
        vec![("Y", measure("Total Sales"))],
        json!({"dataPoint": [{"properties": {
            "fill": cf(rules(vec![(cmp(&sales, 1, "900D"), "'#112233'")]))
        }}]}),
    );

    let dv = query(&env, &v);
    let r = render(&env, &page("p", vec![v]));

    assert_eq!(dv.warnings, []);
    assert!(fills(&r.scene.root).contains(&"#112233".to_owned()));
}

fn sales_line(styles: serde_json::Value, category: &str) -> Visual {
    let mut own = json!({"segmentGradient": prop("true")});
    for (name, value) in styles.as_object().unwrap() {
        own[name] = value.clone();
    }
    let mut objects = chart_color(
        "lineStyles",
        "strokeColor",
        gradient2(measure_expr("Total Sales"), "#000000", "#0000E6"),
        every_point(),
    );
    let entries = objects["lineStyles"].as_array_mut().unwrap();
    entries.push(json!({"properties": own}));
    visual(
        "line",
        "lineChart",
        (0.0, 0.0, 500.0, 300.0),
        vec![("Category", col(category)), ("Y", measure("Total Sales"))],
        objects,
    )
}

fn line_ends(g: &Group) -> Vec<((f64, f64), (f64, f64))> {
    nodes(group_of_class(g, "pbi-lines"))
        .into_iter()
        .filter_map(|n| match n {
            Node::Path(p) => {
                let points: Vec<(f64, f64)> =
                    p.d.segs
                        .iter()
                        .filter_map(|s| match s {
                            PathSeg::MoveTo(x, y) | PathSeg::LineTo(x, y) => Some((*x, *y)),
                            _ => None,
                        })
                        .collect();
                Some((*points.first()?, *points.last()?))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn a_blended_line_is_whole_on_an_axis_in_reverse_order() {
    let env = env();
    let mut v = sales_line(json!({}), "Year");
    v.sort = vec![pbi_model::SortItem {
        field: col("Year"),
        direction: pbi_model::SortDirection::Descending,
    }];

    let r = render(&env, &page("p", vec![v]));

    let ends = line_ends(&r.scene.root);
    assert!(ends.len() > 20);
    assert!(ends[0].0.0 > ends[ends.len() - 1].1.0, "left to right");
    for pair in ends.windows(2) {
        let (a, b) = (pair[0].1, pair[1].0);
        assert!(
            (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01,
            "{a:?} {b:?}"
        );
        assert!(
            (pair[0].0.1 - pair[0].1.1).abs() > 0.0,
            "a flat piece: {pair:?}"
        );
    }
}

#[test]
fn dashed_and_dotted_lines_blend_and_keep_their_pattern() {
    let env = env();
    for (style, period) in [("'dashed'", 10.0), ("'dotted'", 5.0)] {
        let v = sales_line(json!({"lineStyle": prop(style)}), "Year");

        let r = render(&env, &page("p", vec![v]));

        let lines = group_of_class(&r.scene.root, "pbi-lines");
        let ink = if style == "'dotted'" {
            fills(lines)
        } else {
            strokes(lines)
        };
        let mut distinct = ink.clone();
        distinct.dedup();
        assert!(distinct.len() > 20, "{style}: {distinct:?}");
        let starts: Vec<f64> = nodes(lines)
            .into_iter()
            .filter_map(|n| match n {
                Node::Path(p) => p.d.bounds().map(|b| b.x),
                _ => None,
            })
            .collect();
        let gaps: Vec<f64> = starts.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(
            gaps.iter()
                .all(|g| (g - gaps[0]).abs() < 0.01 && *g <= period),
            "{style}: {gaps:?}"
        );
    }
}

#[test]
fn an_area_with_its_own_color_keeps_it_below_a_blended_line() {
    let env = env();
    let v = sales_line(
        json!({
            "areaShow": prop("true"),
            "areaMatchStrokeColor": prop("false"),
            "areaColor": color("#118DFF")
        }),
        "Region",
    );

    let r = render(&env, &page("p", vec![v]));

    let areas = fills(group_of_class(&r.scene.root, "pbi-areas"));
    assert_eq!(areas, ["#118DFF"]);
    assert!(strokes(group_of_class(&r.scene.root, "pbi-lines")).len() > 20);
}

fn line_chart(objects: serde_json::Value) -> Visual {
    sales_by_region("lineChart", objects)
}

fn ink_of_lines(r: &RenderedPage) -> Vec<String> {
    let mut ink = strokes(group_of_class(&r.scene.root, "pbi-lines"));
    ink.dedup();
    ink
}

fn markers(r: &RenderedPage) -> Vec<String> {
    fills(group_of_class(&r.scene.root, "pbi-points"))
}

fn blue_by_sales() -> serde_json::Value {
    gradient2(measure_expr("Total Sales"), "#000000", "#0000E6")
}

#[test]
fn a_fill_rule_colors_the_markers_of_a_line_and_not_the_line() {
    let env = env();
    let v = line_chart(data_point_fill(measure_expr("Status Color")));

    let r = draw(&env, &v);

    assert_eq!(query(&env, &v).warnings, []);
    assert_eq!(ink_of_lines(&r), ["#118DFF"]);
    let green = "#00AA00";
    assert_eq!(markers(&r), [green, green, green, "#FF0000"]);
}

#[test]
fn a_marker_rule_shows_only_the_markers_that_get_a_color() {
    let env = env();
    let sales = measure_expr("Total Sales");
    let high = rules(vec![(cmp(&sales, 1, "200D"), "'#112233'")]);
    let v = line_chart(chart_color(
        "lineStyles",
        "markerColor",
        high,
        every_point(),
    ));

    let r = draw(&env, &v);

    assert_eq!(ink_of_lines(&r), ["#118DFF"]);
    assert_eq!(markers(&r), ["#112233"; 2]);
}

#[test]
fn a_line_rule_turns_halfway_two_points_or_where_the_alignment_says() {
    let env = env();
    let status = || measure_expr("Status Color");
    let turn = |alignment: Option<&str>| {
        let mut objects = chart_color("lineStyles", "strokeColor", status(), every_point());
        if let Some(name) = alignment {
            let entries = objects["lineStyles"].as_array_mut().unwrap();
            entries.push(json!({"properties": {"segmentAlignment": prop(name)}}));
        }
        let r = draw(&env, &line_chart(objects));
        let ends = line_ends(&r.scene.root);
        let ink = strokes(group_of_class(&r.scene.root, "pbi-lines"));
        assert_eq!(
            ink.last().unwrap(),
            if alignment == Some("'right'") {
                "#00AA00"
            } else {
                "#FF0000"
            }
        );
        let red: f64 = ink
            .iter()
            .zip(&ends)
            .filter(|(ink, _)| *ink == "#FF0000")
            .map(|(_, (a, b))| b.0 - a.0)
            .sum();
        red / (ends.last().unwrap().1.0 - ends[0].0.0)
    };

    let shares = [turn(None), turn(Some("'left'")), turn(Some("'right'"))];

    for (share, expected) in shares.iter().zip([1.0 / 6.0, 1.0 / 3.0, 0.0]) {
        assert!((share - expected).abs() < 0.01, "{shares:?}");
    }
}

#[test]
fn a_line_and_the_area_below_it_blend_when_the_gradient_is_on() {
    let env = env();
    let mut v = sales_line(json!({}), "Region");
    v.visual_type = "areaChart".into();

    let r = draw(&env, &v);

    let ink = ink_of_lines(&r);
    assert!(ink.len() > 20, "{ink:?}");
    assert!(ink.first().unwrap().starts_with("#0000"), "{ink:?}");
    assert!(ink.contains(&"#0000E5".to_owned()) || ink.contains(&"#0000E6".to_owned()));
    assert!(fills(group_of_class(&r.scene.root, "pbi-areas")).len() > 20);
}

#[test]
fn markers_and_lines_take_a_fixed_color_of_their_own() {
    let env = env();
    let v = line_chart(json!({"lineStyles": [{"properties": {
        "showMarker": prop("true"),
        "markerColor": color("#112233"),
        "strokeColor": color("#445566")
    }}]}));

    let r = draw(&env, &v);

    assert_eq!(ink_of_lines(&r), ["#445566"]);
    assert_eq!(markers(&r), ["#112233"; 4]);
}

#[test]
fn a_legend_takes_colors_only_from_a_rule_for_its_own_values() {
    let env = env();
    for selector in [
        every_point(),
        by_role("Series", false),
        json!({"metadata": "Sales.Total Sales"}),
    ] {
        let mut v = legend_chart("clusteredColumnChart", json!({}));
        v.objects = chart_color(
            "dataPoint",
            "fill",
            measure_expr("Named Color"),
            selector.clone(),
        );

        let dv = query(&env, &v);
        let r = draw(&env, &v);

        assert_eq!(dv.warnings, [], "{selector}");
        assert_eq!(fills(point(&r, "chart", 0, 0)), ["#118DFF"], "{selector}");
    }
}

#[test]
fn a_combo_chart_colors_its_columns_and_leaves_its_line() {
    let env = env();
    let kind = "lineClusteredColumnComboChart";
    let with_line = |mut v: Visual| {
        v.projections.push(Projection {
            role: "Y2".into(),
            query_ref: "Sales.Margin".into(),
            field: measure("Margin"),
            ..Projection::default()
        });
        v
    };
    let plain = with_line(sales_by_region(
        kind,
        data_point_fill(measure_expr("Status Color")),
    ));
    let split = with_line(legend_chart(kind, measure_expr("Named Color")));

    let one = draw(&env, &plain);
    let two = draw(&env, &split);

    assert_eq!(fills(point(&one, "chart", 0, 0)), ["#00AA00"]);
    assert_eq!(fills(point(&one, "chart", 0, 3)), ["#FF0000"]);
    assert_eq!(ink_of_lines(&one), ["#12239E"]);
    assert_eq!(fills(point(&two, "chart", 0, 0)), ["#FF0000"]);
    assert_eq!(ink_of_lines(&two), ["#118DFF"]);
}

#[test]
fn several_measures_take_a_color_set_for_one_of_them_and_no_rule_for_every_point() {
    let env = env();
    let two = |selector: serde_json::Value| {
        let mut v = sales_by_region(
            "clusteredColumnChart",
            chart_color("dataPoint", "fill", measure_expr("Named Color"), selector),
        );
        v.projections.push(Projection {
            role: "Y".into(),
            query_ref: "Sales.Margin".into(),
            field: measure("Margin"),
            ..Projection::default()
        });
        draw(&env, &v)
    };

    let named = two(json!({"metadata": "Sales.Margin"}));
    let every = two(every_point());

    assert_eq!(fills(point(&named, "chart", 0, 0)), ["#118DFF"]);
    assert_eq!(fills(point(&named, "chart", 1, 0)), ["#FF0000"]);
    assert_eq!(fills(point(&every, "chart", 0, 0)), ["#118DFF"]);
    assert_eq!(fills(point(&every, "chart", 1, 0)), ["#12239E"]);
}

#[test]
fn a_line_takes_one_color_from_a_measure_only_when_it_is_set_for_the_line() {
    let env = env();
    let named = |selector: serde_json::Value| {
        let v = line_chart(chart_color(
            "dataPoint",
            "fill",
            measure_expr("Named Color"),
            selector,
        ));
        assert_eq!(query(&env, &v).warnings, []);
        ink_of_lines(&draw(&env, &v))
    };

    assert_eq!(named(json!({"metadata": "Sales.Total Sales"})), ["#FF0000"]);
    assert_eq!(named(json!({})), ["#118DFF"]);
}

#[test]
fn a_column_chart_takes_one_color_from_a_measure_but_not_from_a_gradient() {
    let env = env();
    let first = |expr: serde_json::Value, selector: Option<serde_json::Value>| {
        let mut objects = chart_color("dataPoint", "fill", expr, json!({}));
        match selector {
            Some(selector) => objects["dataPoint"][0]["selector"] = selector,
            None => {
                let entry = objects["dataPoint"][0].as_object_mut().unwrap();
                entry.remove("selector");
            }
        }
        let v = sales_by_region("clusteredColumnChart", objects);
        let r = draw(&env, &v);
        assert_eq!(query(&env, &v).warnings, []);
        fills(point(&r, "chart", 0, 0))
    };
    let named = || measure_expr("Named Color");

    assert_eq!(first(named(), None), ["#FF0000"]);
    assert_eq!(first(blue_by_sales(), None), ["#118DFF"]);
    let of_measure = json!({"metadata": "Sales.Total Sales"});
    assert_eq!(first(named(), Some(of_measure)), ["#118DFF"]);
}

#[test]
fn a_rule_can_make_a_color_transparent() {
    let env = env();
    let sales = measure_expr("Total Sales");
    let rule = rules(vec![
        (cmp(&sales, 1, "400D"), "'#11223380'"),
        (cmp(&sales, 1, "200D"), "'#11223333'"),
        (cmp(&sales, 1, "100D"), "'transparent'"),
        (cmp(&sales, 1, "0D"), "'#00000000'"),
    ]);
    let v = sales_by_region("clusteredColumnChart", data_point_fill(rule));

    let r = draw(&env, &v);
    let svg = to_svg(&r.scene, &SvgOptions::default());

    let drawn: Vec<(String, f64)> = (0..4)
        .flat_map(|i| nodes(point(&r, "chart", 0, i)))
        .filter_map(|n| match n {
            Node::Rect(rect) => rect.fill.as_ref(),
            _ => None,
        })
        .map(|p| (p.color.to_hex(), (p.drawn_opacity() * 100.0).round()))
        .collect();
    assert_eq!(
        drawn,
        [
            ("#112233".to_owned(), 50.0),
            ("#112233".to_owned(), 20.0),
            ("#118DFF".to_owned(), 100.0),
            ("#000000".to_owned(), 0.0),
        ]
    );
    assert!(svg.contains("fill-opacity=\"0.5"), "{svg}");
}

#[test]
fn a_funnel_ignores_its_legend_field_and_takes_a_rule_for_every_point() {
    let env = env();
    let rule = || data_point_fill(measure_expr("Status Color"));
    let plain = sales_by_region("funnel", rule());
    let mut split = plain.clone();
    split.projections.push(Projection {
        role: "Series".into(),
        query_ref: "Sales.Product".into(),
        field: col("Product"),
        ..Projection::default()
    });

    let (a, b) = (draw(&env, &plain), draw(&env, &split));

    assert_eq!(query(&env, &split).warnings, []);
    assert_eq!(fills(point(&b, "chart", 0, 0)), ["#00AA00"]);
    assert_eq!(fills(point(&b, "chart", 0, 3)), ["#FF0000"]);
    assert_eq!(fills(&a.scene.root), fills(&b.scene.root));
}

#[test]
fn several_legend_fields_split_and_color_by_each_combination() {
    let env = env();
    let mut v = legend_chart("clusteredColumnChart", blue_by_sales());
    v.projections[1].field = col("Product");
    v.projections[1].query_ref = "Sales.Product".into();
    v.projections[0].field = col("Region");
    v.projections[0].query_ref = "Sales.Region".into();
    v.projections.push(Projection {
        role: "Series".into(),
        query_ref: "Sales.Year".into(),
        field: col("Year"),
        ..Projection::default()
    });

    let dv = query(&env, &v);
    let r = draw(&env, &v);

    assert_eq!(dv.warnings, []);
    let shown = texts(&r.scene.root);
    assert_eq!(
        shown.iter().filter(|t| *t == "2025").count(),
        2,
        "{shown:?}"
    );
    assert_eq!(
        shown.iter().filter(|t| *t == "2026").count(),
        2,
        "{shown:?}"
    );
    assert!(shown.contains(&"Year".to_owned()), "{shown:?}");
    let svg = to_svg(&r.scene, &SvgOptions::default());
    assert!(svg.contains("#0000E6") && svg.contains("#000000"));
    assert!(!svg.contains("#118DFF"));
}

fn pie_with_details(selector: serde_json::Value, expr: serde_json::Value) -> Visual {
    visual(
        "chart",
        "pieChart",
        (0.0, 0.0, 500.0, 300.0),
        vec![
            ("Category", col("Region")),
            ("Series", col("Product")),
            ("Y", measure("Total Sales")),
        ],
        chart_color("dataPoint", "fill", expr, selector),
    )
}

#[test]
fn the_details_of_a_pie_share_the_color_and_legend_entry_of_their_category() {
    let env = env();
    let ruled = pie_with_details(by_role("Category", false), measure_expr("Status Color"));
    let ignored = pie_with_details(every_point(), measure_expr("Named Color"));

    let (a, b) = (draw(&env, &ruled), draw(&env, &ignored));

    for r in [&a, &b] {
        let shown = texts(&r.scene.root);
        assert_eq!(
            shown.iter().filter(|t| *t == "North").count(),
            1,
            "{shown:?}"
        );
        assert!(!shown.iter().any(|t| t == "North A"), "{shown:?}");
    }
    let colors = |r: &RenderedPage| {
        let mut out = fills(group_of_class(&r.scene.root, "pbi-slices"));
        out.sort();
        out.dedup();
        out
    };
    assert_eq!(colors(&a), ["#00AA00", "#FF0000"]);
    assert_eq!(colors(&b).len(), 4);
    assert!(!colors(&b).contains(&"#FF0000".to_owned()));
}

#[test]
fn a_category_without_a_color_takes_the_next_free_one_only_for_a_rule_by_category() {
    let env = env();
    let sales = measure_expr("Total Sales");
    let rule = || {
        rules(vec![
            (cmp(&sales, 1, "400D"), "'#112233'"),
            (cmp(&sales, 1, "200D"), "'#445566'"),
        ])
    };
    let pie = |kind: &str, role: &str, selector: serde_json::Value| {
        let mut v = sales_by_region(kind, chart_color("dataPoint", "fill", rule(), selector));
        v.projections[0].role = role.into();
        if kind == "treemap" {
            v.projections[1].role = "Values".into();
        }
        to_svg(&draw(&env, &v).scene, &SvgOptions::default())
    };

    for (kind, role) in [("pieChart", "Category"), ("treemap", "Group")] {
        let by_point = pie(kind, role, every_point());
        let by_category = pie(kind, role, by_role(role, false));

        assert!(by_point.contains("#445566") && by_category.contains("#445566"));
        assert!(!by_point.contains("#118DFF"), "{kind}");
        assert!(by_category.contains("#118DFF"), "{kind}");
    }
}

fn scale_bar(r: &RenderedPage) -> pbi_render::scene::Rect {
    let steps: Vec<_> = nodes(group_of_class(&r.scene.root, "pbi-legend"))
        .into_iter()
        .filter_map(|n| match n {
            Node::Rect(rect) => Some(rect.rect),
            _ => None,
        })
        .collect();
    let right = steps.iter().map(|s| s.right()).fold(0.0, f64::max);
    let first = steps[0];
    pbi_render::scene::Rect::new(first.x, first.y, right - first.x, first.height)
}

#[test]
fn a_gradient_of_columns_shows_its_scale_in_place_of_a_legend() {
    let env = env();
    let scale = |position: &str| {
        let mut objects = data_point_fill(blue_by_sales());
        objects["legend"] = json!([{"properties": {"position": prop(position)}}]);
        draw(&env, &sales_by_region("clusteredColumnChart", objects))
    };

    let (top, bottom, right) = (scale("'Top'"), scale("'Bottom'"), scale("'Right'"));

    let shown = texts(group_of_class(&top.scene.root, "pbi-legend"));
    assert_eq!(shown, ["Total Sales", "$40", "$500"]);
    let bars = [scale_bar(&top), scale_bar(&bottom), scale_bar(&right)];
    assert_eq!((bars[0].width, bars[0].height), (72.0, 18.0));
    assert_eq!((bars[2].width, bars[2].height), (120.0, 18.0));
    assert!(bars[0].y < 60.0 && bars[1].y > 250.0, "{bars:?}");
    assert!(bars[2].x > 350.0, "{bars:?}");
}

#[test]
fn no_scale_is_shown_when_it_is_switched_off_or_the_chart_has_a_legend() {
    let env = env();
    let mut off = data_point_fill(blue_by_sales());
    off["legend"] = json!([{"properties": {"show": prop("false")}}]);
    let hidden = sales_by_region("clusteredColumnChart", off);
    let legend = legend_chart("clusteredColumnChart", blue_by_sales());
    let line = line_chart(data_point_fill(blue_by_sales()));

    for v in [hidden, legend, line] {
        let r = draw(&env, &v);

        let shown = texts(&r.scene.root);
        assert!(!shown.contains(&"$40".to_owned()), "{shown:?}");
    }
}

#[test]
fn a_gradient_between_transparent_colors_colors_only_its_ends_and_blends_in_its_scale() {
    let env = env();
    let half = gradient2(measure_expr("Total Sales"), "#00000080", "#0000E680");
    let v = sales_by_region("clusteredColumnChart", data_point_fill(half));

    let r = draw(&env, &v);

    let columns: Vec<String> = (0..4)
        .flat_map(|i| fills(point(&r, "chart", 0, i)))
        .collect();
    assert_eq!(columns, ["#0000E6", "#118DFF", "#118DFF", "#000000"]);
    let steps: Vec<_> = nodes(group_of_class(&r.scene.root, "pbi-legend"))
        .into_iter()
        .filter_map(|n| match n {
            Node::Rect(rect) => Some((rect.rect, rect.fill?.drawn_opacity())),
            _ => None,
        })
        .collect();
    assert!(steps.iter().all(|(_, o)| (o - 0.5).abs() < 0.01));
    assert!(steps.windows(2).all(|w| w[0].0.right() <= w[1].0.x + 0.001));
}

#[test]
fn a_transparent_color_is_transparent_in_a_pdf() {
    let env = env();
    let pdf_of = |hex: &str| {
        let sales = measure_expr("Total Sales");
        let rule = rules(vec![(cmp(&sales, 1, "0D"), hex)]);
        let v = sales_by_region("clusteredColumnChart", data_point_fill(rule));
        let r = draw(&env, &v);
        let options = pbi_render::pdf::PdfOptions::default();
        let pdf = pbi_render::pdf::render_page_pdf(&r.scene, &options).unwrap();
        String::from_utf8_lossy(&pdf).into_owned()
    };

    assert!(pdf_of("'#11223380'").contains("/ca 0.50"));
    assert!(!pdf_of("'#112233'").contains("/ca 0.50"));
}

#[test]
fn a_scale_is_titled_by_the_measure_of_its_gradient() {
    let env = env();
    let by_margin = gradient2(measure_expr("Margin"), "#000000", "#0000E6");
    let v = sales_by_region("clusteredColumnChart", data_point_fill(by_margin));

    let r = draw(&env, &v);

    let shown = texts(group_of_class(&r.scene.root, "pbi-legend"));
    assert_eq!(shown, ["Margin", "-20", "220"]);
}

fn pinned(field: &str, value: &str, hex: &str) -> serde_json::Value {
    json!({
        "properties": {"fill": color(hex)},
        "selector": {"data": [{"scopeId": {"Comparison": {
            "ComparisonKind": 0,
            "Left": {"Column": {"Expression": {"SourceRef": {"Entity": "Sales"}}, "Property": field}},
            "Right": lit(value)
        }}}]}
    })
}

#[test]
fn a_color_pinned_to_a_point_of_a_line_wins_over_every_rule_for_its_markers() {
    let env = env();
    let with_pin = |mut objects: serde_json::Value| {
        let pin = pinned("Region", "'South'", "#123456");
        match objects["dataPoint"].as_array_mut() {
            Some(entries) => entries.push(pin),
            None => objects["dataPoint"] = json!([pin]),
        }
        markers(&draw(&env, &line_chart(objects)))
    };
    let named = || measure_expr("Named Color");

    let fill = with_pin(data_point_fill(named()));
    let marker = with_pin(chart_color(
        "lineStyles",
        "markerColor",
        named(),
        every_point(),
    ));

    let red = "#FF0000";
    assert_eq!(fill, ["#123456", red, red, red]);
    assert_eq!(marker, ["#123456", red, red, red]);
}

#[test]
fn lines_of_several_measures_ignore_a_fixed_line_color_and_keep_their_place_in_the_palette() {
    let env = env();
    let mut v = line_chart(json!({
        "lineStyles": [
            {"properties": {"strokeColor": color("#112233")}, "selector": {"metadata": "Sales.Margin"}}
        ],
        "dataPoint": [
            {"properties": {"fill": color("#445566")}, "selector": {"metadata": "Sales.Total Sales"}}
        ]
    }));
    v.projections.push(Projection {
        role: "Y".into(),
        query_ref: "Sales.Margin".into(),
        field: measure("Margin"),
        ..Projection::default()
    });

    let r = draw(&env, &v);

    assert_eq!(ink_of_lines(&r), ["#445566", "#12239E"]);
    let mut legend = fills(group_of_class(&r.scene.root, "pbi-legend"));
    legend.dedup();
    assert_eq!(legend, ["#445566", "#12239E"]);
}

#[test]
fn a_wildcard_colors_the_points_of_a_chart_whatever_cells_it_names() {
    let env = env();
    for cells in [0, 1, 2] {
        let selector = json!({"data": [{"dataViewWildcard": {"matchingOption": cells}}]});
        let v = sales_by_region(
            "clusteredColumnChart",
            chart_color("dataPoint", "fill", blue_by_sales(), selector),
        );

        let r = draw(&env, &v);

        assert_eq!(fills(point(&r, "chart", 0, 0)), ["#0000E6"], "{cells}");
        assert_eq!(scale_bar(&r).width, 72.0, "{cells}");
    }
}

#[test]
fn a_gradient_for_one_measure_shows_its_scale_and_leaves_the_columns() {
    let env = env();
    let mut selector = every_point();
    selector["metadata"] = json!("Sales.Total Sales");
    let v = sales_by_region(
        "clusteredColumnChart",
        chart_color("dataPoint", "fill", blue_by_sales(), selector),
    );

    let r = draw(&env, &v);

    assert_eq!(fills(point(&r, "chart", 0, 0)), ["#118DFF"]);
    assert_eq!(scale_bar(&r).width, 72.0);
}

#[test]
fn a_rule_for_a_role_without_categories_is_ignored() {
    let env = env();
    for role in ["Y", "Tooltips"] {
        let v = sales_by_region(
            "clusteredColumnChart",
            chart_color("dataPoint", "fill", blue_by_sales(), by_role(role, false)),
        );

        let r = draw(&env, &v);

        assert_eq!(fills(point(&r, "chart", 0, 0)), ["#118DFF"], "{role}");
        assert!(!texts(&r.scene.root).contains(&"$40".to_owned()), "{role}");
    }
}

#[test]
fn the_details_of_a_treemap_share_the_color_of_their_group() {
    let env = env();
    let v = visual(
        "chart",
        "treemap",
        (0.0, 0.0, 500.0, 300.0),
        vec![
            ("Group", col("Region")),
            ("Details", col("Product")),
            ("Values", measure("Total Sales")),
        ],
        chart_color(
            "dataPoint",
            "fill",
            measure_expr("Status Color"),
            by_role("Group", false),
        ),
    );

    let r = draw(&env, &v);

    let blocks = fills(&r.scene.root);
    let count = |hex: &str| blocks.iter().filter(|c| *c == hex).count();
    assert_eq!((count("#00AA00"), count("#FF0000")), (5, 1), "{blocks:?}");
}

fn scatter(role: &str, objects: serde_json::Value) -> Visual {
    visual(
        "chart",
        "scatterChart",
        (0.0, 0.0, 500.0, 300.0),
        vec![
            (role, col("Region")),
            ("X", measure("Total Sales")),
            ("Y", measure("Margin")),
        ],
        objects,
    )
}

#[test]
fn a_gradient_of_a_scatter_chart_colors_its_points_and_shows_the_scale() {
    let env = env();

    let r = draw(&env, &scatter("Category", data_point_fill(blue_by_sales())));

    let points: Vec<String> = (0..4)
        .flat_map(|i| fills(point(&r, "chart", 0, i)))
        .collect();
    assert_eq!(points, ["#000028", "#000082", "#0000E6", "#000000"]);
    assert_eq!(scale_bar(&r).width, 72.0);
    let shown = texts(group_of_class(&r.scene.root, "pbi-legend"));
    assert_eq!(shown, ["Total Sales", "$40", "$500"]);
}

#[test]
fn a_scatter_chart_keeps_the_color_of_a_legend_value_that_its_rule_skips() {
    let env = env();
    let sales = measure_expr("Total Sales");
    let high = rules(vec![(cmp(&sales, 1, "200D"), "'#112233'")]);
    let mut objects = chart_color("dataPoint", "fill", high, by_role("Series", true));
    let entries = objects["dataPoint"].as_array_mut().unwrap();
    entries.push(pinned("Region", "'West'", "#445566"));

    let r = draw(&env, &scatter("Series", objects));

    let mut legend = fills(group_of_class(&r.scene.root, "pbi-legend"));
    legend.dedup();
    assert_eq!(legend, ["#118DFF", "#112233", "#445566"]);
}

#[test]
fn the_measures_of_a_pie_share_the_color_and_the_name_of_their_category() {
    let env = env();
    let mut v = sales_by_region("pieChart", json!({}));
    v.projections.push(Projection {
        role: "Y".into(),
        query_ref: "Sales.Margin".into(),
        field: measure("Margin"),
        ..Projection::default()
    });

    let r = draw(&env, &v);

    let legend = texts(group_of_class(&r.scene.root, "pbi-legend"));
    assert_eq!(legend, ["Region", "South", "North", "East", "West"]);
    let slices: Vec<String> = (0..4)
        .flat_map(|i| [0, 1].map(|s| fills(point(&r, "chart", s, i))[0].clone()))
        .collect();
    assert!(slices.chunks(2).all(|c| c[0] == c[1]), "{slices:?}");
    assert_eq!(
        (slices[0].as_str(), slices[2].as_str()),
        ("#118DFF", "#12239E")
    );
}

#[test]
fn markers_that_a_rule_shows_get_the_room_of_markers_that_are_switched_on() {
    let env = env();
    let heights = |styles: serde_json::Value, rule: bool| {
        let mut objects = if rule {
            chart_color(
                "lineStyles",
                "markerColor",
                measure_expr("Named Color"),
                every_point(),
            )
        } else {
            json!({"lineStyles": []})
        };
        let entries = objects["lineStyles"].as_array_mut().unwrap();
        entries.push(json!({"properties": styles}));
        line_ends(&draw(&env, &line_chart(objects)).scene.root)
    };
    let large = || json!({"markerSize": prop("20D")});
    let mut shown = large();
    shown["showMarker"] = prop("true");

    let (by_rule, switched_on, without) = (
        heights(large(), true),
        heights(shown, false),
        heights(large(), false),
    );

    assert_eq!(by_rule, switched_on);
    assert_ne!(by_rule, without);
}

#[test]
fn a_color_scale_beside_a_narrow_chart_moves_above_it() {
    let env = env();
    let scale = |width: f64| {
        let mut objects = data_point_fill(blue_by_sales());
        objects["legend"] = json!([{"properties": {"position": prop("'Right'")}}]);
        let mut chart = sales_by_region("clusteredColumnChart", objects);
        chart.position.width = width;
        scale_bar(&draw(&env, &chart))
    };

    let (wide, narrow) = (scale(500.0), scale(180.0));

    assert!(wide.x > 250.0 && wide.width == 120.0, "{wide:?}");
    assert!(narrow.x < 90.0 && narrow.width == 72.0, "{narrow:?}");
}

fn colored_by(kind: &str, role: &str, field: &str, y: f64, region: Option<&str>) -> Visual {
    let values = if kind == "treemap" { "Values" } else { "Y" };
    let mut v = visual(
        kind,
        kind,
        (0.0, y, 500.0, 220.0),
        vec![(role, col(field)), (values, measure("Total Sales"))],
        json!({}),
    );
    v.filters = region.map(region_filter).into_iter().collect();
    v
}

#[test]
fn a_value_has_the_same_color_in_every_chart_of_the_page() {
    let env = env();
    let mut product = colored_by("pieChart", "Category", "Product", 0.0, None);
    product.position.x = 600.0;
    let page = page(
        "p",
        vec![
            colored_by("clusteredColumnChart", "Series", "Region", 480.0, None),
            colored_by("treemap", "Group", "Region", 240.0, None),
            colored_by("donutChart", "Category", "Region", 0.0, Some("South")),
            product,
        ],
    );

    let r = render(&env, &page);

    let first = "#118DFF";
    let of = |chart: &str, series: usize, index: usize| fills(point(&r, chart, series, index));
    assert_eq!(of("donutChart", 0, 0), [first]);
    let columns: Vec<String> = (0..4)
        .flat_map(|s| of("clusteredColumnChart", s, 0))
        .collect();
    let by_value = [2, 1, 0, 3];
    let tiles: Vec<String> = (by_value.iter())
        .flat_map(|i| of("treemap", 0, *i))
        .collect();
    assert_eq!(columns, tiles);
    assert_eq!(columns[2], first);
    assert!(!columns[..2].contains(&first.to_owned()), "{columns:?}");
    assert_eq!(of("pieChart", 0, 0), [first]);
}

#[test]
fn a_color_pinned_in_one_chart_leaves_the_other_charts_of_the_page_alone() {
    let env = env();
    let mut donut = colored_by("donutChart", "Category", "Region", 0.0, Some("South"));
    donut.objects = json!({"dataPoint": [pinned("Region", "'South'", "#123456")]});
    let treemap = colored_by("treemap", "Group", "Region", 240.0, None);

    let alone = render(&env, &page("p", vec![treemap.clone()]));
    let both = render(&env, &page("p", vec![donut, treemap]));

    assert_eq!(fills(point(&both, "donutChart", 0, 0)), ["#123456"]);
    let south = fills(point(&both, "treemap", 0, 2));
    assert!(!south.contains(&"#123456".to_owned()), "{south:?}");
    let count = |r: &RenderedPage| {
        let tiles = (0..4).flat_map(|i| fills(point(r, "treemap", 0, i)));
        tiles.collect::<std::collections::BTreeSet<String>>()
    };
    assert_eq!(count(&both), count(&alone));
}

#[test]
fn the_line_of_a_combo_chart_takes_the_color_after_the_shared_ones() {
    let env = env();
    let line = |region: Option<&str>, with_donut: bool, other: &str| {
        let combo = |name: &str, value: &str, y: f64| {
            let fields = vec![
                ("Series", col("Region")),
                ("Category", col("Product")),
                ("Y", measure("Total Sales")),
                ("Y2", measure(value)),
            ];
            let kind = "lineClusteredColumnComboChart";
            let mut v = visual(name, kind, (0.0, y, 500.0, 220.0), fields, json!({}));
            v.filters = region.map(region_filter).into_iter().collect();
            v
        };
        let combos = [combo("a", "Margin", 240.0), combo("b", other, 480.0)];
        let donut = colored_by("donutChart", "Category", "Region", 0.0, None);
        let visuals = combos.into_iter().chain(with_donut.then_some(donut));
        let r = render(&env, &page("p", visuals.collect()));
        let lines = nodes(&r.scene.root).into_iter().filter_map(|n| match n {
            Node::Group(g) if g.class.as_deref() == Some("pbi-lines") => Some(strokes(g)),
            _ => None,
        });
        lines.collect::<Vec<_>>()
    };

    let after_four = line(None, false, "Margin");

    assert_eq!(after_four[0], after_four[1]);
    assert_eq!(line(Some("South"), true, "Margin"), after_four);
    assert_eq!(line(Some("South"), true, "Plain"), after_four);
    assert_ne!(line(Some("South"), false, "Margin"), after_four);
}

#[test]
fn charts_with_legends_that_cannot_share_colors_keep_their_own() {
    let env = env();
    let mut two = colored_by("clusteredColumnChart", "Series", "Region", 240.0, None);
    two.projections.push(Projection {
        role: "Y".into(),
        query_ref: "Sales.Margin".into(),
        field: measure("Margin"),
        ..Projection::default()
    });
    let mut rows = colored_by("pieChart", "Category", "Region", 0.0, None);
    rows.position.x = 600.0;
    rows.projections[0].role = "Rows".into();
    let funnel = colored_by("funnel", "Category", "Region", 480.0, None);
    let donut = colored_by("donutChart", "Category", "Region", 0.0, Some("South"));

    let r = render(&env, &page("p", vec![two, rows, funnel, donut]));

    let first = ["#118DFF"];
    assert_eq!(fills(point(&r, "clusteredColumnChart", 0, 0)), first);
    assert_eq!(fills(point(&r, "funnel", 0, 0)), first);
    assert_eq!(fills(point(&r, "donutChart", 0, 0)), first);
}

#[test]
fn the_render_cache_follows_the_colors_that_another_chart_takes() {
    let env = env();
    let theme = ThemeResolver::default();
    let state = InteractionState::new();
    let opts = PageRenderOptions::default();
    let cache = VisualCache::new();
    let draw = |region: &str, cache: Option<&VisualCache>| {
        let page = page(
            "p",
            vec![
                colored_by("donutChart", "Category", "Region", 0.0, Some(region)),
                colored_by("treemap", "Group", "Region", 240.0, None),
            ],
        );
        let report = report(&page);
        let data = query_page_data(&env, &report, &page, &state, &opts.limits);
        let view = PageViewState::new();
        let r = render_interactive_page_cached(
            &report, &page, &theme, &state, &opts, &view, &data, cache,
        );
        fills(point(&r.page, "treemap", 0, 2))
    };

    let south_first = draw("South", Some(&cache));
    let west_first = draw("West", Some(&cache));

    assert_ne!(south_first, west_first);
    assert_eq!(west_first, draw("West", None));
}

#[test]
fn a_pie_with_details_takes_the_shared_color_of_its_category() {
    let env = env();
    let mut pie = colored_by("pieChart", "Category", "Region", 240.0, None);
    pie.projections.push(Projection {
        role: "Details".into(),
        query_ref: "Sales.Product".into(),
        field: col("Product"),
        ..Projection::default()
    });
    let treemap = colored_by("treemap", "Group", "Region", 0.0, Some("West"));

    let r = render(&env, &page("p", vec![pie.clone(), treemap]));
    let dv = query(&env, &pie);

    let cat = dv.categorical.unwrap();
    let regions = &cat.categories[0].values;
    let west = regions.iter().position(|c| c.formatted == "West").unwrap();
    assert_eq!(cat.categories.len(), 2);
    assert_eq!(fills(point(&r, "treemap", 0, 0)), ["#118DFF"]);
    assert_eq!(fills(point(&r, "pieChart", 0, west)), ["#118DFF"]);
}

#[test]
fn a_chart_in_one_color_of_its_own_leaves_the_shared_colors_free() {
    let env = env();
    let donut = colored_by("donutChart", "Category", "Region", 240.0, Some("South"));
    let own = json!({"dataPoint": [{"properties": {"defaultColor": color("#123456")}}]});

    let mut columns = colored_by("clusteredColumnChart", "Series", "Region", 0.0, None);
    columns.objects = own;

    let r = render(&env, &page("p", vec![columns, donut]));

    for series in 0..4 {
        let bar = fills(point(&r, "clusteredColumnChart", series, 0));
        assert_eq!(bar, ["#123456"], "{series}");
    }
    assert_eq!(fills(point(&r, "donutChart", 0, 0)), ["#118DFF"]);
}

#[test]
fn one_color_for_all_colors_every_legend_value_and_slice() {
    let env = env();
    let every = json!([{"properties": {"fill": color("#123456")}, "selector": every_point()}]);
    let own = json!([{"properties": {"defaultColor": color("#123456")}}]);
    let wildcard_default =
        json!([{"properties": {"defaultColor": color("#123456")}, "selector": every_point()}]);
    let drawn = |kind: &str, role: &str, region: Option<&str>, points: &serde_json::Value| {
        let mut v = colored_by(kind, role, "Region", 0.0, region);
        v.objects = json!({"dataPoint": points});
        let mut shown = fills(&render(&env, &page("p", vec![v])).scene.root);
        shown.retain(|c| ["#123456", "#118DFF"].contains(&c.as_str()));
        shown.dedup();
        shown
    };

    for region in [None, Some("West")] {
        for (kind, role) in [("clusteredColumnChart", "Series"), ("pieChart", "Category")] {
            assert_eq!(drawn(kind, role, region, &every), ["#123456"], "{kind}");
            assert_eq!(drawn(kind, role, region, &own), ["#123456"], "{kind}");
            let ignored = drawn(kind, role, region, &wildcard_default);
            assert!(!ignored.contains(&"#123456".to_owned()), "{kind}");
        }
        assert_eq!(drawn("treemap", "Group", region, &every), ["#123456"]);
    }
}

#[test]
fn a_treemap_ignores_a_color_for_all_of_its_groups_and_texts() {
    let env = env();
    let mut treemap = colored_by("treemap", "Group", "Region", 0.0, None);
    let plain = render(&env, &page("p", vec![treemap.clone()]));

    treemap.objects = json!({
        "dataPoint": [{"properties": {"defaultColor": color("#123456"), "fill": color("#123456")}}],
        "categoryLabels": [{"properties": {"color": color("#654321")}}],
    });
    let colored = render(&env, &page("p", vec![treemap]));

    let svg = |r: &RenderedPage| to_svg(&r.scene, &SvgOptions::default());
    assert_eq!(svg(&colored), svg(&plain));
}

#[test]
fn the_line_of_a_combo_chart_leaves_its_color_to_the_next_value() {
    let env = env();
    let combo = |name: &str, y: f64, points: serde_json::Value| {
        let fields = vec![
            ("Series", col("Region")),
            ("Category", col("Product")),
            ("Y", measure("Total Sales")),
            ("Y2", measure("Margin")),
        ];
        let kind = "lineClusteredColumnComboChart";
        let mut v = visual(name, kind, (0.0, y, 500.0, 220.0), fields, points);
        v.filters = vec![region_filter("South")];
        v
    };
    let fill = json!([{"properties": {"fill": color("#123456")}, "selector": every_point()}]);
    let page = page(
        "p",
        vec![
            combo("plain", 0.0, json!({})),
            colored_by("donutChart", "Category", "Region", 240.0, Some("West")),
            combo("one color", 480.0, json!({"dataPoint": fill})),
        ],
    );

    let r = render(&env, &page);

    let lines: Vec<Vec<String>> = nodes(&r.scene.root)
        .into_iter()
        .filter_map(|n| match n {
            Node::Group(g) if g.class.as_deref() == Some("pbi-lines") => Some(strokes(g)),
            _ => None,
        })
        .collect();
    assert_eq!(lines, [["#12239E"], ["#118DFF"]]);
    assert_eq!(fills(point(&r, "donutChart", 0, 0)), ["#12239E"]);
}

#[test]
fn a_pie_of_only_measures_follows_the_default_color_and_not_a_fill_for_every_point() {
    let env = env();
    let slices = |points: serde_json::Value| {
        let fields = vec![("Y", measure("Total Sales")), ("Y", measure("Margin"))];
        let objects = json!({"dataPoint": points});
        let v = visual(
            "chart",
            "pieChart",
            (0.0, 0.0, 400.0, 300.0),
            fields,
            objects,
        );
        fills(group_of_class(&draw(&env, &v).scene.root, "pbi-slices"))
    };

    let own = slices(json!([
        {"properties": {"defaultColor": color("#123456")}},
        {"properties": {"fill": color("#654321")}, "selector": {"metadata": "Sales.Margin"}}
    ]));
    let every = slices(json!([
        {"properties": {"fill": color("#123456")}, "selector": every_point()}
    ]));

    assert_eq!(own, ["#123456", "#654321"]);
    assert_eq!(every, ["#118DFF", "#12239E"]);
}

#[test]
fn a_fill_without_a_selector_does_not_color_a_legend_even_with_one_value_left() {
    let env = env();
    for region in [None, Some("West")] {
        let mut v = colored_by("clusteredColumnChart", "Series", "Region", 0.0, region);
        v.objects = json!({"dataPoint": [{"properties": {"fill": color("#123456")}}]});

        let shown = fills(&render(&env, &page("p", vec![v])).scene.root);

        assert!(!shown.contains(&"#123456".to_owned()), "{region:?}");
        assert!(shown.contains(&"#118DFF".to_owned()), "{region:?}");
    }
}

#[test]
fn a_pie_of_only_a_legend_keeps_the_color_pinned_to_a_value_beside_a_default_color() {
    let env = env();
    let fields = vec![("Series", col("Region")), ("Y", measure("Total Sales"))];
    let objects = json!({"dataPoint": [
        {"properties": {"defaultColor": color("#123456")}},
        pinned("Region", "'South'", "#654321")
    ]});
    let v = visual(
        "chart",
        "pieChart",
        (0.0, 0.0, 400.0, 300.0),
        fields,
        objects,
    );

    let slices = fills(group_of_class(&draw(&env, &v).scene.root, "pbi-slices"));

    assert_eq!(slices, ["#123456", "#123456", "#654321", "#123456"]);
}

#[test]
fn a_pie_of_one_measure_follows_the_same_colors_as_one_of_more() {
    let env = env();
    let slice = |points: serde_json::Value| {
        let fields = vec![("Y", measure("Total Sales"))];
        let place = (0.0, 0.0, 400.0, 300.0);
        let v = visual(
            "chart",
            "pieChart",
            place,
            fields,
            json!({"dataPoint": points}),
        );
        fills(group_of_class(&draw(&env, &v).scene.root, "pbi-slices"))
    };
    let default = || json!({"properties": {"defaultColor": color("#123456")}});
    let every = || json!({"properties": {"fill": color("#654321")}, "selector": every_point()});

    assert_eq!(slice(json!([default(), every()])), ["#123456"]);
    assert_eq!(slice(json!([every()])), ["#118DFF"]);
}

#[test]
fn a_line_with_a_color_of_its_own_still_takes_a_theme_color() {
    let env = env();
    let lines = |pinned_first: bool| {
        let fields = vec![
            ("Series", col("Region")),
            ("Category", col("Product")),
            ("Y", measure("Total Sales")),
            ("Y2", measure("Margin")),
            ("Y2", measure("Plain")),
        ];
        let points = json!([{
            "properties": {"fill": color("#123456")},
            "selector": {"metadata": "Sales.Margin"}
        }]);
        let objects = if pinned_first {
            json!({"dataPoint": points})
        } else {
            json!({})
        };
        let place = (0.0, 0.0, 500.0, 300.0);
        let v = visual("c", "lineClusteredColumnComboChart", place, fields, objects);
        strokes(group_of_class(&draw(&env, &v).scene.root, "pbi-lines"))
    };

    let (plain, pinned) = (lines(false), lines(true));

    assert_eq!(pinned[0], "#123456");
    assert_ne!(plain[0], pinned[0]);
    assert_eq!(plain[1], pinned[1]);
}
