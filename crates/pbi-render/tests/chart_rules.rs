//! Number formats, sorting and small sizes that follow Power BI, end to end on a synthetic model.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod cf_support;

use cf_support::*;
use pbi_model::{FieldExpr, SortDirection, SortItem, Visual};
use pbi_render::query::InteractionState;
use pbi_render::scene::{Group, Node, TextNode};
use pbi_render::text::FontBook;
use pbi_render::theme::ThemeResolver;
use pbi_render::visuals::charts::format::{DisplayUnit, NumberStyle, data_label};
use pbi_render::visuals::{PageRenderOptions, render_report_page};
use pretty_assertions::assert_eq;
use serde_json::{Value as Json, json};

const PLACE: (f64, f64, f64, f64) = (0.0, 0.0, 600.0, 300.0);

fn drawn(visual: Visual) -> Group {
    let page = page("p", vec![visual]);
    render_report_page(
        &env(),
        &report(&page),
        &page,
        &ThemeResolver::default(),
        &InteractionState::new(),
        &PageRenderOptions::default(),
    )
    .scene
    .root
}

fn nodes<'a>(g: &'a Group) -> Vec<&'a Node> {
    let inside = |n: &'a Node| match n {
        Node::Group(inner) => nodes(inner),
        _ => Vec::new(),
    };
    g.children
        .iter()
        .flat_map(|n| std::iter::once(n).chain(inside(n)))
        .collect()
}

fn text_nodes<'a>(g: &'a Group) -> Vec<&'a TextNode> {
    let text = |n: &'a Node| match n {
        Node::Text(t) => Some(t),
        _ => None,
    };
    nodes(g).into_iter().filter_map(text).collect()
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

fn group<'a>(g: &'a Group, class: &str) -> &'a Group {
    nodes(g)
        .into_iter()
        .find_map(|n| match n {
            Node::Group(inner) if inner.class.as_deref() == Some(class) => Some(inner),
            _ => None,
        })
        .unwrap()
}

fn chart(kind: &str, measures: &[&str], objects: Json) -> Visual {
    let values = measures.iter().map(|m| ("Y", measure(m)));
    let fields = std::iter::once(("Category", col("Region"))).chain(values);
    visual("c", kind, PLACE, fields.collect(), objects)
}

fn labels(measure: Option<&str>, properties: Json) -> Json {
    match measure {
        Some(m) => {
            json!({"properties": properties, "selector": {"metadata": format!("Sales.{m}")}})
        }
        None => json!({"properties": properties}),
    }
}

fn regions_by_change(direction: SortDirection) -> Vec<String> {
    let measures = ["Change", "Total Sales"].map(|m| ("Values", measure(m)));
    let mut fields = vec![("Values", col("Region"))];
    fields.extend(measures);
    let mut table = visual("t", "tableEx", PLACE, fields, Json::Null);
    table.sort = vec![SortItem {
        field: measure("Change"),
        direction,
    }];
    let regions = ["North", "East", "South", "West"];
    let drawn = drawn(table);
    let mut shown = text_nodes(&drawn);
    shown.retain(|t| regions.contains(&t.text.as_str()));
    shown.sort_by(|a, b| a.y.total_cmp(&b.y));
    shown.iter().map(|t| t.text.clone()).collect()
}

#[test]
fn a_blank_beside_numbers_is_sorted_as_zero() {
    let up = regions_by_change(SortDirection::Ascending);
    let down = regions_by_change(SortDirection::Descending);

    assert_eq!(up, ["West", "North", "East", "South"]);
    assert_eq!(down, ["South", "East", "North", "West"]);
}

#[test]
fn an_axis_has_the_format_that_a_measure_gives_itself() {
    let alone = drawn(chart("clusteredColumnChart", &["Share"], Json::Null));
    let second = drawn(chart(
        "clusteredColumnChart",
        &["Plain", "Total Sales"],
        Json::Null,
    ));

    assert!(texts(&alone).contains(&"0%"), "{:?}", texts(&alone));
    assert!(texts(&second).contains(&"$0"), "{:?}", texts(&second));
}

#[test]
fn a_label_that_shows_another_measure_keeps_its_zeros() {
    let shown = |own: Option<Json>| {
        let all = json!({"show": prop("true"), "labelDisplayUnits": prop("1000D")});
        let mut entries = vec![labels(None, all)];
        entries.extend(own.map(|own| {
            json!({
                "properties": {"dynamicLabelValue": {"expr": own}},
                "selector": {
                    "data": [{"dataViewWildcard": {"matchingOption": 1}}],
                    "metadata": "Sales.Plain",
                    "highlightMatching": 1
                }
            })
        }));
        let chart = chart("lineChart", &["Plain"], json!({"labels": entries}));
        let drawn = drawn(chart);
        texts(&drawn)
            .iter()
            .map(|t| (*t).to_owned())
            .collect::<Vec<_>>()
    };

    let plain = shown(None);
    let other = shown(Some(measure_expr("Plain")));

    assert!(plain.contains(&"0.4K".to_owned()), "{plain:?}");
    assert!(other.contains(&"0.40K".to_owned()), "{other:?}");
}

#[test]
fn the_labels_of_a_measure_can_be_off_beside_those_of_another() {
    let own = json!({"labels": [
        labels(None, json!({"show": prop("true"), "labelDisplayUnits": prop("1D")})),
        labels(Some("Total Sales"), json!({"showSeries": prop("false")})),
    ]});

    let both = drawn(chart(
        "clusteredColumnChart",
        &["Total Sales", "Margin"],
        own.clone(),
    ));
    let alone = drawn(chart("clusteredColumnChart", &["Total Sales"], own));

    assert!(texts(&both).contains(&"220"), "{:?}", texts(&both));
    assert!(!texts(&both).contains(&"$500"), "{:?}", texts(&both));
    assert!(texts(&alone).contains(&"$500"), "{:?}", texts(&alone));
}

#[test]
fn series_of_a_legend_keep_values_without_a_format_apart() {
    let show = json!({"show": prop("true"), "labelDisplayUnits": prop("1D")});
    let fields = vec![
        ("Category", col("Product")),
        ("Series", col("Region")),
        ("Y", measure("Mixed")),
    ];
    let objects = json!({"labels": [labels(None, show)]});
    let drawn = drawn(visual("c", "clusteredColumnChart", PLACE, fields, objects));

    assert!(texts(&drawn).contains(&"12000%"), "{:?}", texts(&drawn));
    assert!(texts(&drawn).contains(&"200"), "{:?}", texts(&drawn));
}

#[test]
fn the_ends_of_a_gauge_stand_under_it_when_that_makes_it_larger() {
    let shown = |(width, height)| {
        let place = (0.0, 0.0, width, height);
        let fields: Vec<(&str, FieldExpr)> = vec![("Y", measure("Total Sales"))];
        let drawn = drawn(visual("g", "gauge", place, fields, Json::Null));
        let arc = nodes(group(&drawn, "pbi-gauge-arc"))
            .into_iter()
            .find_map(|n| match n {
                Node::Path(p) => p.d.bounds(),
                _ => None,
            })
            .unwrap();
        (text(&drawn, "$0K").y, arc)
    };

    let (wide, high) = (shown((400.0, 120.0)), shown((200.0, 200.0)));

    assert!(wide.0 <= wide.1.bottom() + 0.5, "{wide:?}");
    assert!(high.0 > high.1.bottom() + 5.0, "{high:?}");
}

#[test]
fn labels_in_an_automatic_unit_have_more_decimals_the_smaller_the_largest_is() {
    let label = |largest: f64| {
        data_label(
            largest,
            "",
            largest,
            &NumberStyle::from_format(None),
            Some(DisplayUnit::auto(1000.0)),
            None,
        )
    };

    assert_eq!(label(960.0), "0.96K");
    assert_eq!(label(9600.0), "9.6K");
    assert_eq!(label(96_000.0), "96K");
}

#[test]
fn a_legend_with_too_many_names_leaves_room_for_its_arrows() {
    let end_of = |width: f64| {
        let legend = json!({"legend": [{"properties": {
            "show": prop("true"), "position": prop("'Top'"), "showTitle": prop("false")
        }}]});
        let fields = vec![
            ("Category", col("Product")),
            ("Series", col("Region")),
            ("Y", measure("Total Sales")),
        ];
        let place = (0.0, 0.0, width, 300.0);
        let drawn = drawn(visual("c", "clusteredColumnChart", place, fields, legend));
        let names = text_nodes(group(&drawn, "pbi-legend"));
        let last = names.last().unwrap();
        let book = FontBook::shared();
        (names.len() < 4).then(|| last.x + book.measure(&last.text, &last.style, None).width)
    };

    let ends: Vec<_> = (120..240)
        .step_by(4)
        .filter_map(|w| end_of(f64::from(w)).map(|end| f64::from(w) - end))
        .collect();

    assert!(ends.len() > 5, "{ends:?}");
    assert!(ends.iter().all(|free| *free >= 33.0), "{ends:?}");
}

#[test]
fn the_labels_at_the_ends_of_a_line_stand_above_or_below_their_points() {
    let show = json!({"labels": [labels(None, json!({
        "show": prop("true"), "labelDisplayUnits": prop("1D")
    }))]});
    let place = (0.0, 0.0, 300.0, 150.0);
    let fields = vec![("Category", col("Region")), ("Y", measure("Total Sales"))];
    let drawn = drawn(visual("c", "lineChart", place, fields, show));

    for (label, category) in [("$120", "East"), ("$40", "West")] {
        let (label, category) = (text(&drawn, label), text(&drawn, category));
        assert!((label.x - category.x).abs() < 1.0, "{label:?} {category:?}");
    }
}
