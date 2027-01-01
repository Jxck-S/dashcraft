//! Report settings that change what a page shows, end to end on a synthetic model (`cf_support`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod cf_support;

use std::sync::Arc;

use cf_support::*;
use pbi_engine::Value;
use pbi_model::{
    ComparisonKind, Condition, FieldExpr, Filter, FilterKind, Literal, Page, SortDirection,
    SortItem, Visual,
};
use pbi_render::dataview::{Categorical, CellValue, DataView};
use pbi_render::query::{InteractionState, PointSelection, QueryEnv, QueryLimits};
use pbi_render::scene::{Color, Group, HitKind, Node, Rect, TextAnchor, TextNode};
use pbi_render::theme::ThemeResolver;
use pbi_render::visuals::{PageRenderOptions, render_report_page};
use pretty_assertions::assert_eq;
use serde_json::{Value as Json, json};

const PLACE: (f64, f64, f64, f64) = (0.0, 0.0, 600.0, 300.0);

fn drawn_with(page: &Page, theme: &ThemeResolver) -> Group {
    drawn_in(&env(), page, theme, &PageRenderOptions::default())
}

fn drawn_in(
    env: &QueryEnv,
    page: &Page,
    theme: &ThemeResolver,
    options: &PageRenderOptions,
) -> Group {
    render_report_page(
        env,
        &report(page),
        page,
        theme,
        &InteractionState::new(),
        options,
    )
    .scene
    .root
}

fn drawn(visual: Visual) -> Group {
    drawn_with(&page("p", vec![visual]), &ThemeResolver::default())
}

fn collect<'a, T>(g: &'a Group, pick: &impl Fn(&'a Node) -> Option<&'a T>) -> Vec<&'a T> {
    let mut out = Vec::new();
    for n in &g.children {
        out.extend(pick(n));
        if let Node::Group(inner) = n {
            out.extend(collect(inner, pick));
        }
    }
    out
}

fn text_nodes(g: &Group) -> Vec<&TextNode> {
    collect(g, &|n| match n {
        Node::Text(t) => Some(t),
        _ => None,
    })
}

fn texts(g: &Group) -> Vec<&str> {
    text_nodes(g).iter().map(|t| t.text.as_str()).collect()
}

fn text<'a>(g: &'a Group, wanted: &str) -> &'a TextNode {
    text_nodes(g)
        .into_iter()
        .find(|t| t.text == wanted)
        .unwrap_or_else(|| panic!("{wanted} not in {:?}", texts(g)))
}

fn filled(g: &Group, color: Color) -> Vec<Rect> {
    collect(g, &|n| match n {
        Node::Rect(r) => Some(r),
        _ => None,
    })
    .into_iter()
    .filter(|r| r.fill.is_some_and(|p| p.color == color && p.opacity > 0.0))
    .map(|r| r.rect)
    .collect()
}

fn setting(object: &str, name: &str, value: &str) -> Json {
    json!({ object: [{"properties": {name: prop(value)}}] })
}

fn table(objects: Json) -> Visual {
    visual(
        "t",
        "tableEx",
        PLACE,
        vec![
            ("Values", col("Region")),
            ("Values", measure("Total Sales")),
        ],
        objects,
    )
}

#[test]
fn a_measure_can_give_the_title() {
    let mut v = table(Json::Null);
    v.container_objects = json!({"title": [{"properties": {
        "show": prop("true"),
        "text": {"expr": measure_expr("Heading")},
    }}]});

    let g = drawn(v);

    assert!(texts(&g).contains(&"Sales of 7"), "{:?}", texts(&g));
}

#[test]
fn a_hidden_value_axis_has_no_gridlines() {
    let lines = |objects| {
        collect(
            &drawn(visual(
                "c",
                "clusteredColumnChart",
                PLACE,
                vec![("Category", col("Region")), ("Y", measure("Total Sales"))],
                objects,
            )),
            &|n| match n {
                Node::Line(l) if (l.x2 - l.x1).abs() > 300.0 => Some(l),
                _ => None,
            },
        )
        .len()
    };

    assert!(lines(Json::Null) > 2);
    assert_eq!(lines(setting("valueAxis", "show", "false")), 0);
}

#[test]
fn small_multiples_of_different_dates_stay_apart_when_their_labels_are_equal() {
    let v = visual(
        "c",
        "clusteredColumnChart",
        PLACE,
        vec![
            ("Rows", col("Month")),
            ("Category", col("Region")),
            ("Y", measure("Total Sales")),
        ],
        json!({"smallMultiplesLayout": [{"properties": {
            "rowCount": prop("2L"), "columnCount": prop("4L"),
        }}]}),
    );

    let g = drawn(v);

    let mut months: Vec<&str> = texts(&g)
        .into_iter()
        .filter(|t| ["Jan", "Feb", "Mar", "Apr", "May"].contains(t))
        .collect();
    months.sort_unstable();
    assert_eq!(months, ["Apr", "Feb", "Jan", "Jan", "Mar", "Mar", "May"]);
}

#[test]
fn horizontal_small_multiples_share_one_value_scale() {
    let v = visual(
        "c",
        "clusteredBarChart",
        PLACE,
        vec![
            ("Rows", col("Product")),
            ("Category", col("Region")),
            ("Y", measure("Total Sales")),
        ],
        Json::Null,
    );

    let g = drawn(v);

    let mut widths: Vec<f64> = filled(&g, Color::rgb(0x11, 0x8D, 0xFF))
        .iter()
        .map(|r| r.width)
        .collect();
    widths.sort_by(f64::total_cmp);
    let per_unit: Vec<f64> = widths
        .iter()
        .zip([40.0, 50.0, 120.0, 200.0, 250.0, 300.0])
        .map(|(w, sales)| w / sales)
        .collect();
    assert_eq!(per_unit.len(), 6);
    assert!(
        per_unit.iter().all(|u| (u - per_unit[0]).abs() < 1e-6),
        "{widths:?}"
    );
}

#[test]
fn a_scatter_chart_keeps_to_a_lower_limit_of_the_caller() {
    let v = visual(
        "s",
        "scatterChart",
        PLACE,
        vec![
            ("Category", col("Month")),
            ("X", measure("Total Sales")),
            ("Y", measure("Margin")),
        ],
        Json::Null,
    );
    let p = page("p", vec![v]);
    let points = |limits: QueryLimits| {
        let data = env()
            .query_visual(
                &report(&p),
                &p,
                &p.visuals[0],
                &InteractionState::new(),
                &limits,
            )
            .unwrap();
        data.categorical.unwrap().len()
    };

    let limited = points(QueryLimits {
        max_categories: 3,
        ..QueryLimits::default()
    });
    let fewer_points = points(QueryLimits {
        max_categories: 5,
        max_points: 2,
        ..QueryLimits::default()
    });

    assert_eq!(limited, 3);
    assert_eq!(fewer_points, 2);
    assert_eq!(points(QueryLimits::default()), 7);
}

fn sales_per_region_and_product(kind: ComparisonKind, limit: &str) -> Page {
    let mut v = visual(
        "c",
        "clusteredColumnChart",
        PLACE,
        vec![
            ("Category", col("Region")),
            ("Series", col("Product")),
            ("Y", measure("Total Sales")),
        ],
        Json::Null,
    );
    v.filters = vec![Filter {
        name: "size".into(),
        field: Some(measure("Total Sales")),
        kind: FilterKind::Advanced,
        condition: Some(Condition::Comparison {
            kind,
            left: measure("Total Sales"),
            right: FieldExpr::Literal(Literal::new(limit)),
        }),
        ..Filter::default()
    }];
    let years = visual(
        "years",
        "clusteredColumnChart",
        PLACE,
        vec![("Category", col("Year")), ("Y", measure("Total Sales"))],
        Json::Null,
    );
    page("p", vec![v, years])
}

fn categorical(page: &Page, state: &InteractionState, limits: &QueryLimits) -> Categorical {
    env()
        .query_visual(&report(page), page, &page.visuals[0], state, limits)
        .unwrap()
        .categorical
        .unwrap()
}

fn formatted(cells: &[CellValue]) -> Vec<&str> {
    cells.iter().map(|c| c.formatted.as_str()).collect()
}

#[test]
fn a_measure_filter_of_a_chart_judges_each_series_of_a_category() {
    let p = sales_per_region_and_product(ComparisonKind::LessThan, "220L");

    let data = categorical(&p, &InteractionState::new(), &QueryLimits::default());

    let shown: Vec<_> = data.values.iter().map(|c| formatted(&c.values)).collect();
    assert_eq!(shown, [["$120", "", "$200", ""], ["", "$50", "", "$40"]]);
}

#[test]
fn a_category_limit_counts_only_the_categories_a_measure_filter_leaves() {
    let p = sales_per_region_and_product(ComparisonKind::LessThan, "130L");
    let limits = QueryLimits {
        max_categories: 2,
        ..QueryLimits::default()
    };

    let data = categorical(&p, &InteractionState::new(), &limits);

    assert_eq!(formatted(&data.categories[0].values), ["East", "North"]);
}

#[test]
fn a_highlight_keeps_the_series_that_pass_a_measure_filter_on_their_full_value() {
    let p = sales_per_region_and_product(ComparisonKind::GreaterThan, "220L");
    let mut state = InteractionState::new();
    state.selected_points = Some(PointSelection::point(
        "years",
        vec![(col("Year"), Value::from(2025_i64))],
    ));

    let data = categorical(&p, &state, &QueryLimits::default());

    assert_eq!(formatted(&data.categories[0].values), ["North", "South"]);
    let shown: Vec<_> = data.values.iter().map(|c| formatted(&c.values)).collect();
    assert_eq!(shown, [["$250", ""], ["", "$300"]]);
    let highlighted: Vec<_> = data
        .values
        .iter()
        .map(|c| formatted(c.highlights.as_deref().unwrap()))
        .collect();
    assert_eq!(highlighted, [["$100", ""], ["", ""]]);
}

#[test]
fn a_chart_cut_at_the_category_limit_shows_a_badge() {
    let v = visual(
        "c",
        "clusteredColumnChart",
        PLACE,
        vec![("Category", col("Region")), ("Y", measure("Total Sales"))],
        Json::Null,
    );
    let p = page("p", vec![v]);
    let mut options = PageRenderOptions::default();
    options.limits.max_categories = 2;

    let rendered = render_report_page(
        &env(),
        &report(&p),
        &p,
        &ThemeResolver::default(),
        &InteractionState::new(),
        &options,
    );

    assert!(rendered.visuals[0].truncated);
    let g = &rendered.scene.root;
    assert!(texts(g).contains(&"i"), "{:?}", texts(g));
}

#[test]
fn small_multiples_and_their_categories_stand_in_order_whichever_field_comes_first() {
    let by_product = |descending: bool| {
        let direction = if descending {
            SortDirection::Descending
        } else {
            SortDirection::Ascending
        };
        vec![SortItem {
            field: col("Product"),
            direction,
        }]
    };
    let apart = [("East", "Tents", 1), ("West", "Boots", 2)];
    let tied = [("East", "Tents", 1), ("West", "Boots", 1)];
    let sparse = [
        ("East", "Axes", 1),
        ("East", "Boots", 1),
        ("North", "Axes", 1),
        ("North", "Ropes", 1),
        ("West", "Axes", 1),
        ("West", "Boots", 1),
        ("West", "Ropes", 1),
    ];
    let cases = [
        (
            &sparse[..],
            by_product(false),
            false,
            vec!["Axes", "Boots", "Ropes"],
        ),
        (&apart[..], Vec::new(), false, vec!["Boots", "Tents"]),
        (&apart[..], by_product(false), false, vec!["Boots", "Tents"]),
        (&apart[..], by_product(true), false, vec!["Tents", "Boots"]),
        (&apart[..], by_product(false), true, vec!["Tents", "Boots"]),
        (&tied[..], by_product(true), true, vec!["Boots", "Tents"]),
    ];

    for (sold, sort, by_cost, expected) in cases {
        let sold_rows = sold
            .iter()
            .map(|&(r, p, cost)| (r.into(), p.into(), 10, cost));
        let mut env = env_of(&sold_rows.collect::<Vec<_>>());
        if by_cost {
            let product = &mut Arc::make_mut(&mut env.model).tables[0].columns[1];
            product.sort_by_column = Some("Cost".into());
        }
        let mut regions: Vec<&str> = sold.iter().map(|s| s.0).collect();
        regions.dedup();
        let (panel, category) = (("Rows", col("Region")), ("Category", col("Product")));

        for fields in [[panel.clone(), category.clone()], [category, panel]] {
            let mut projections = fields.to_vec();
            projections.push(("Y", measure("Total Sales")));
            let place = (0.0, 0.0, 600.0, 500.0);
            let mut v = visual("c", "clusteredColumnChart", place, projections, Json::Null);
            v.sort.clone_from(&sort);

            let options = PageRenderOptions::default();
            let g = drawn_in(
                &env,
                &page("p", vec![v]),
                &ThemeResolver::default(),
                &options,
            );

            let shown = texts(&g);
            let only = |names: &[&str]| -> Vec<String> {
                let named = shown.iter().filter(|t| names.contains(t));
                named.map(ToString::to_string).collect()
            };
            assert_eq!(only(&regions), regions);
            assert_eq!(only(&expected)[..expected.len()], expected);
        }
    }
}

#[test]
fn small_multiples_stand_a_whole_number_of_units_apart() {
    let v = visual(
        "c",
        "clusteredColumnChart",
        (0.0, 0.0, 602.0, 301.0),
        vec![
            ("Rows", col("Region")),
            ("Category", col("Product")),
            ("Y", measure("Total Sales")),
        ],
        Json::Null,
    );

    let g = drawn(v);

    let at = |name: &str| text(&g, name).x;
    let apart = (at("North") - at("East")).abs();
    assert!(apart > 100.0, "{apart}");
    assert!((apart - apart.round()).abs() < 1e-6, "{apart}");
}

#[test]
fn small_multiples_reserve_room_for_the_labels_they_draw() {
    let zero_line = |size: &str, width: f64| {
        let g = drawn(visual(
            "c",
            "clusteredColumnChart",
            (0.0, 0.0, width, 400.0),
            vec![
                ("Rows", col("Product")),
                ("Category", col("Region")),
                ("Y", measure("Total Sales")),
            ],
            setting("categoryAxis", "fontSize", size),
        ));
        let slanted = text(&g, "North").anchor == TextAnchor::End;
        let lowest = text_nodes(&g)
            .iter()
            .filter(|t| t.text == "$0")
            .map(|t| t.y)
            .fold(0.0, f64::max);
        (slanted, lowest)
    };

    for size in ["9D", "10D", "11D", "12D"] {
        let mut places: Vec<(bool, f64)> = Vec::new();
        for step in 0..300 {
            let place = zero_line(size, 350.0 + f64::from(step));
            if !places.contains(&place) {
                places.push(place);
            }
        }
        assert_eq!(places.len(), 2, "{size}: {places:?}");
    }
}

fn sales_by_month(kind: &str) -> Page {
    page(
        "p",
        vec![visual(
            "c",
            kind,
            PLACE,
            vec![
                ("Category", col("Region")),
                ("Series", col("Product")),
                ("Y", measure("Total Sales")),
            ],
            Json::Null,
        )],
    )
}

fn series_shown(kind: &str) -> (Vec<String>, Vec<String>, Vec<String>) {
    let p = sales_by_month(kind);
    let limits = QueryLimits {
        max_series: 1,
        ..QueryLimits::default()
    };
    let view = env()
        .query_visual(
            &report(&p),
            &p,
            &p.visuals[0],
            &InteractionState::new(),
            &limits,
        )
        .unwrap();
    let data = view.categorical.unwrap();
    let of = |cells: &[CellValue]| formatted(cells).iter().map(|s| (*s).to_owned()).collect();
    let series = data.values.iter().filter_map(|v| v.series.clone());
    (
        of(&series.collect::<Vec<_>>()),
        of(&data.categories[0].values),
        view.warnings.into_iter().map(|w| w.message).collect(),
    )
}

#[test]
fn only_line_and_area_charts_stop_at_the_series_limit_and_say_so() {
    let columns = series_shown("clusteredColumnChart");
    let lines = series_shown("lineChart");

    assert_eq!(columns.0, ["A", "B"]);
    assert!(columns.2.is_empty(), "{:?}", columns.2);
    assert_eq!(lines.0, ["A"]);
    assert_eq!(lines.1, ["East", "North", "South"]);
    assert_eq!(lines.2, ["the chart shows the first 1 of 2 legend values"]);
}

#[test]
fn a_category_with_only_a_line_is_left_out_of_a_chart_with_a_legend() {
    let mut v = visual(
        "c",
        "lineClusteredColumnComboChart",
        PLACE,
        vec![
            ("Category", col("Region")),
            ("Series", col("Product")),
            ("Y", measure("Sales 2026")),
            ("Y2", measure("Total Sales")),
        ],
        Json::Null,
    );
    let p = page("p", vec![v.clone()]);
    v.projections.retain(|p| p.role != "Series");
    let plain = page("p", vec![v]);
    let shown = |p: &Page| {
        let data = categorical(p, &InteractionState::new(), &QueryLimits::default());
        let names: Vec<String> = formatted(&data.categories[0].values)
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        names
    };

    assert_eq!(shown(&p), ["East", "North", "South"]);
    assert_eq!(shown(&plain), ["East", "North", "South", "West"]);
}

#[test]
fn a_scatter_chart_draws_the_points_of_one_legend_value_together() {
    let v = visual(
        "s",
        "scatterChart",
        PLACE,
        vec![
            ("Category", col("Month")),
            ("Series", col("Region")),
            ("X", measure("Total Sales")),
            ("Y", measure("Margin")),
        ],
        Json::Null,
    );
    let p = page("p", vec![v]);
    let values = |limits: QueryLimits| {
        let state = InteractionState::new();
        let data = env().query_visual(&report(&p), &p, &p.visuals[0], &state, &limits);
        data.unwrap().categorical.unwrap()
    };

    let all = values(QueryLimits::default());
    let two = values(QueryLimits {
        max_series: 2,
        max_points: 2,
        ..QueryLimits::default()
    });

    let (north, south) = (&all.values[2], &all.values[4]);
    assert_eq!(all.len(), 7);
    assert_eq!(
        (north.rows.as_slice(), north.values.len()),
        (&[0, 3, 4][..], 3)
    );
    assert!(north.value(1).is_none() && !north.value(3).unwrap().is_blank());
    assert_eq!((south.rows.len(), south.values.len()), (2, 2));
    let points = |c: &Categorical| c.values.iter().map(|v| v.values.len()).sum::<usize>() / 2;
    assert_eq!((points(&all) > 2, points(&two)), (true, 2));
}

fn many_legend_values() -> Vec<(String, String, i64, i64)> {
    let row = |i: i64, product: i64| {
        let (region, product) = (format!("Region {i:04}"), format!("Product {product:04}"));
        (region, product, 1000 + i, 1000 + 3 * i)
    };
    (0..1200)
        .flat_map(|i| [row(i, i), row(i, 2399 - i)])
        .collect()
}

fn scatter_by_region() -> Visual {
    visual(
        "s",
        "scatterChart",
        PLACE,
        vec![
            ("Category", col("Product")),
            ("Series", col("Region")),
            ("X", measure("Total Sales")),
            ("Y", measure("Margin")),
        ],
        Json::Null,
    )
}

#[test]
fn a_scatter_chart_draws_every_point_of_more_than_a_thousand_legend_values() {
    let g = drawn_in(
        &env_of(&many_legend_values()),
        &page("p", vec![scatter_by_region()]),
        &ThemeResolver::default(),
        &PageRenderOptions::default(),
    );

    let points: Vec<(usize, f64, f64)> = collect(&g, &|n| match n {
        Node::Group(g) => Some(g),
        _ => None,
    })
    .into_iter()
    .filter_map(|g| {
        let HitKind::DataPoint { series, .. } = g.id.as_ref()?.kind else {
            return None;
        };
        let Some(Node::Path(mark)) = g.children.first() else {
            return None;
        };
        let (x, y) = mark.d.bounds()?.center();
        Some((series, x, y))
    })
    .collect();
    let place = |wanted: usize| {
        let found = points.iter().find(|(series, ..)| *series == wanted);
        found.map(|(_, x, y)| (*x, *y)).unwrap()
    };
    let (first, last) = (place(0), place(1199));
    assert_eq!(points.len(), 2400);
    assert!(last.0 - first.0 > 200.0 && last.1 - first.1 > 100.0);
    for (series, x, y) in &points {
        let part = *series as f64 / 1199.0;
        let expected = (
            first.0 + part * (last.0 - first.0),
            first.1 + part * (last.1 - first.1),
        );
        let off = (x - expected.0).abs().max((y - expected.1).abs());
        assert!(off < 1e-6, "{series}: {x}, {y} instead of {expected:?}");
    }
}

#[test]
fn a_scatter_chart_holds_a_value_per_point_and_keeps_to_the_limit_of_them() {
    let p = page("p", vec![scatter_by_region()]);
    let env = env_of(&many_legend_values());
    let query = |limits: QueryLimits| {
        let state = InteractionState::new();
        let data = env.query_visual(&report(&p), &p, &p.visuals[0], &state, &limits);
        data.unwrap()
    };
    let held = |data: &DataView| -> usize {
        let columns = &data.categorical.as_ref().unwrap().values;
        columns.iter().map(|v| v.values.len()).sum()
    };

    let all = query(QueryLimits::default());
    let some = query(QueryLimits {
        max_cells: 30,
        ..QueryLimits::default()
    });

    assert_eq!(held(&all), 2 * 2400);
    assert!(!all.truncated);
    assert_eq!(held(&some), 30);
    assert!(some.truncated);

    let one = query(QueryLimits {
        max_cells: 2,
        ..QueryLimits::default()
    });
    assert_eq!(held(&one), 2);
    assert!(one.truncated);
    let warned = one
        .warnings
        .iter()
        .any(|w| w.message.contains("first 1 of 2400 points"));
    assert!(warned, "{:?}", one.warnings);

    let none = query(QueryLimits {
        max_cells: 1,
        ..QueryLimits::default()
    });
    assert_eq!(held(&none), 0);
}

#[test]
fn points_without_a_place_do_not_count_for_the_limit_of_a_scatter_chart() {
    let sales = [160, 160, 150, 140, 130];
    let rows: Vec<_> = (sales.iter().enumerate())
        .map(|(i, amount)| (format!("Region {i}"), format!("Product {i}"), *amount, 100))
        .collect();
    let env = env_of(&rows);

    for legend in [false, true] {
        let mut chart = scatter_by_region();
        chart.projections.retain(|p| legend || p.role != "Series");
        let y = chart.projections.iter_mut().find(|p| p.role == "Y");
        y.unwrap().field = measure("Change");
        let p = page("p", vec![chart]);
        let query = |max_points: usize, max_cells: usize| {
            let limits = QueryLimits {
                max_points,
                max_cells,
                ..QueryLimits::default()
            };
            let state = InteractionState::new();
            env.query_visual(&report(&p), &p, &p.visuals[0], &state, &limits)
                .unwrap()
        };
        let products = |data: &DataView| {
            let categories = &data.categorical.as_ref().unwrap().categories[0];
            let names = categories.values.iter().map(|c| c.formatted.clone());
            names.collect::<Vec<_>>()
        };

        let whole = query(3, 1000);
        assert_eq!(products(&whole), ["Product 2", "Product 3", "Product 4"]);
        assert!(!whole.truncated && whole.warnings.is_empty(), "{legend}");

        let cut = query(1000, 4);
        assert_eq!(products(&cut), ["Product 2", "Product 3"]);
        let said = cut.warnings.iter().map(|w| w.message.as_str());
        assert_eq!(
            said.collect::<Vec<_>>(),
            ["the chart shows the first 2 of 3 points"]
        );
        assert!(cut.truncated, "{legend}");
        assert_eq!(products(&query(1000, 1000)).len(), 5);
    }
}

#[test]
fn a_scatter_chart_with_only_a_legend_spends_its_limit_on_points_it_draws() {
    let rows: Vec<_> = [160, 160, 150, 140, 130]
        .iter()
        .enumerate()
        .map(|(i, amount)| (format!("Region {i}"), "Product".to_owned(), *amount, 100))
        .collect();
    let mut chart = scatter_by_region();
    chart.projections.retain(|p| p.role != "Category");
    let y = chart.projections.iter_mut().find(|p| p.role == "Y");
    y.unwrap().field = measure("Change");
    let env = env_of(&rows);
    let legend = |max_points: usize, direction: SortDirection| {
        let mut chart = chart.clone();
        chart.sort = vec![SortItem {
            field: col("Region"),
            direction,
        }];
        let p = page("p", vec![chart]);
        let limits = QueryLimits {
            max_points,
            ..QueryLimits::default()
        };
        let state = InteractionState::new();
        let data = env.query_visual(&report(&p), &p, &p.visuals[0], &state, &limits);
        let data = data.unwrap();
        let columns = &data.categorical.as_ref().unwrap().values;
        let names = columns.iter().step_by(2);
        let names = names.map(|v| v.series.as_ref().unwrap().formatted.clone());
        (names.collect::<Vec<_>>(), data.truncated)
    };

    let valid = ["Region 2", "Region 3", "Region 4"].map(str::to_owned);
    let up = || SortDirection::Ascending;
    assert_eq!(legend(3, up()), (valid.to_vec(), false));
    assert_eq!(legend(2, up()), (valid[..2].to_vec(), true));
    let last = ["Region 4", "Region 3"].map(str::to_owned);
    assert_eq!(legend(2, SortDirection::Descending), (last.to_vec(), true));
}

#[test]
fn a_scatter_chart_spends_its_limit_on_the_first_value_of_its_play_axis() {
    let mut chart = scatter_by_region();
    for p in chart.projections.iter_mut().filter(|p| p.role == "Series") {
        p.role = "Play".into();
        p.field = col("Year");
    }
    let p = page("p", vec![chart]);
    let limits = QueryLimits {
        max_points: 2,
        ..QueryLimits::default()
    };

    let state = InteractionState::new();
    let data = env().query_visual(&report(&p), &p, &p.visuals[0], &state, &limits);

    let data = data.unwrap();
    let years = data.categorical.unwrap().categories.into_iter();
    let years = years.map(|c| {
        c.values
            .into_iter()
            .map(|v| v.formatted)
            .collect::<Vec<_>>()
    });
    assert!(years.into_iter().any(|c| c == ["2025", "2025"]));
    assert!(!data.truncated && data.warnings.is_empty());
}

#[test]
fn a_treemap_is_ordered_by_its_values_and_not_by_a_tooltip() {
    let v = visual(
        "t",
        "treemap",
        PLACE,
        vec![
            ("Tooltips", measure("Change")),
            ("Group", col("Region")),
            ("Values", measure("Total Sales")),
        ],
        Json::Null,
    );
    let p = page("p", vec![v]);

    let data = env().query_visual(
        &report(&p),
        &p,
        &p.visuals[0],
        &InteractionState::new(),
        &QueryLimits::default(),
    );

    let regions = data.unwrap().categorical.unwrap().categories.remove(0);
    let names: Vec<&str> = (regions.values.iter())
        .map(|c| c.formatted.as_str())
        .collect();
    assert_eq!(names, ["South", "North", "East", "West"]);
}
