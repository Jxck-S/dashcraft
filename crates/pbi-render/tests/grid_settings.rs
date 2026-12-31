//! Table and matrix settings, end to end from the visual's definition to the drawn page, on the
//! synthetic model of `cf_support`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod cf_support;

use cf_support::*;
use pbi_model::{Page, PropValue, SortDirection, SortItem, Visual};
use pbi_render::query::InteractionState;
use pbi_render::scene::{Color, Group, Node, Rect, TextAnchor, TextNode};
use pbi_render::theme::{Theme, ThemeResolver};
use pbi_render::visuals::{PageRenderOptions, render_report_page};
use pretty_assertions::assert_eq;
use serde_json::{Value as Json, json};

const PLACE: (f64, f64, f64, f64) = (0.0, 0.0, 600.0, 300.0);

fn drawn_with(page: &Page, theme: &ThemeResolver) -> Group {
    render_report_page(
        &env(),
        &report(page),
        page,
        theme,
        &InteractionState::new(),
        &PageRenderOptions::default(),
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

fn matrix(value: &str, objects: Json) -> Visual {
    let mut v = visual(
        "m",
        "pivotTable",
        PLACE,
        vec![
            ("Rows", col("Region")),
            ("Rows", col("Product")),
            ("Columns", col("Year")),
            ("Values", measure(value)),
        ],
        objects,
    );
    for p in v.projections.iter_mut().filter(|p| p.role == "Rows") {
        p.active = Some(true);
    }
    v
}

#[test]
fn a_matrix_keeps_its_columns_when_the_grand_total_is_blank() {
    let g = drawn(matrix("Region Sales", Json::Null));

    let shown = texts(&g);
    assert!(
        shown.contains(&"2025") && shown.contains(&"2026"),
        "{shown:?}"
    );
    assert!(
        shown.contains(&"200") && shown.contains(&"300"),
        "{shown:?}"
    );
}

#[test]
fn a_format_on_the_field_of_a_visual_wins_over_that_of_the_model() {
    let mut v = table(Json::Null);
    v.projections[1]
        .extra
        .insert("format".into(), PropValue::Text("0.0".into()));

    let g = drawn(v);

    assert!(texts(&g).contains(&"500.0"), "{:?}", texts(&g));
}

#[test]
fn a_text_column_referred_to_as_an_aggregate_is_left_aligned() {
    let mut v = table(Json::Null);
    v.projections.push(v.projections[0].clone());
    v.projections[2].field = col("Product");
    v.projections[2].query_ref = "Min(Sales.Product)".into();

    let g = drawn(v);

    assert_eq!(text(&g, "Product").x, text(&g, "A").x);
}

#[test]
fn columns_that_grow_to_fit_fill_the_table() {
    let right = |objects| text(&drawn(table(objects)), "$500").x;

    let own_width = right(Json::Null);
    let grown = right(setting("columnHeaders", "columnAdjustment", "'growToFit'"));

    assert!(own_width < 300.0, "{own_width}");
    assert!(grown > 550.0, "{grown}");
}

#[test]
fn the_total_row_stays_at_the_bottom_of_a_table_with_more_rows_than_fit() {
    let mut v = table(Json::Null);
    v.position.height = 90.0;

    let g = drawn(v);

    let total = text(&g, "$960");
    assert!((60.0..90.0).contains(&total.y), "{}", total.y);
}

#[test]
fn collapsed_rows_have_a_button_to_open_them() {
    let mut v = matrix(
        "Total Sales",
        setting("rowHeaders", "showExpandCollapseButtons", "true"),
    );
    v.projections[0].active = Some(true);
    v.projections[1].active = Some(false);

    let g = drawn(v);

    assert!(texts(&g).contains(&"North"));
    assert!(!texts(&g).contains(&"A"), "{:?}", texts(&g));
    let buttons = collect(&g, &|n| match n {
        Node::Group(inner) if inner.class.as_deref() == Some("pbi-expander") => Some(inner),
        _ => None,
    });
    assert_eq!(buttons.len(), 4);
}

#[test]
fn the_sort_arrow_of_row_headers_stands_at_their_left_edge() {
    let mut v = matrix(
        "Total Sales",
        setting("columnHeaders", "alignment", "'Right'"),
    );
    v.projections.remove(1);
    v.sort = vec![SortItem {
        field: col("Region"),
        direction: SortDirection::Ascending,
    }];

    let g = drawn(v);

    let header = text(&g, "Region");
    let arrow = collect(&g, &|n| match n {
        Node::Path(p) => Some(p),
        _ => None,
    })
    .into_iter()
    .filter_map(|p| p.d.bounds())
    .find(|b| b.width == 8.0)
    .unwrap();
    assert!(arrow.right() < header.x - 10.0, "{arrow:?} {}", header.x);
}

#[test]
fn a_group_row_without_details_is_bold_like_the_other_groups() {
    let mut v = matrix("Region Only", Json::Null);
    v.extra.insert(
        "expansionStates".into(),
        PropValue::Json(json!([{
            "roles": ["Rows"],
            "levels": [{"queryRefs": ["Sales.Region"]}, {"queryRefs": ["Sales.Product"]}],
        }])),
    );

    let g = drawn(v);

    assert_eq!(text(&g, "North").style.weight, 700);
    assert_eq!(text(&g, "East").style.weight, 700);
}

#[test]
fn a_tabular_matrix_has_a_column_per_row_field() {
    let g = drawn(matrix(
        "Total Sales",
        setting("general", "layout", "'Tabular'"),
    ));

    let (region, product) = (text(&g, "Region"), text(&g, "Product"));
    assert_eq!(region.y, product.y);
    assert!(product.x > region.x + 20.0);
}

#[test]
fn the_grand_total_of_a_minimal_matrix_has_the_text_colour_and_its_subtotals_do_not() {
    let grey: pbi_pbir::theme::ThemeJson = serde_json::from_value(json!({
        "textClasses": {"label": {"color": "#7A7A7A"}},
    }))
    .unwrap();
    let theme = ThemeResolver::new(Theme::from_json(Some(&grey), None));
    let colours = |preset: &str| {
        let v = matrix("Total Sales", setting("stylePreset", "name", preset));
        let g = drawn_with(&page("p", vec![v]), &theme);
        (text(&g, "$960").style.color, text(&g, "$500").style.color)
    };

    let (total, subtotal) = colours("'Minimal'");
    let (default_total, default_subtotal) = colours("'Default'");

    assert_ne!(total, subtotal);
    assert_eq!(default_total, default_subtotal);
    assert_eq!(subtotal, default_subtotal);
}

#[test]
fn a_table_cell_joins_repeated_spaces_and_drops_those_at_its_ends() {
    let v = visual(
        "t",
        "tableEx",
        PLACE,
        vec![
            ("Values", col("Region")),
            ("Values", measure("Note")),
            ("Values", measure("Tabbed")),
        ],
        Json::Null,
    );

    let g = drawn(v);

    text(&g, "Extra hours");
    text(&g, "Extra time");
}

#[test]
fn the_headings_of_rows_and_columns_join_repeated_spaces_alike() {
    let v = visual(
        "m",
        "pivotTable",
        PLACE,
        vec![
            ("Rows", col("Spaced")),
            ("Columns", col("Spaced")),
            ("Values", measure("Total Sales")),
        ],
        Json::Null,
    );

    let g = drawn(v);

    let joined = texts(&g).iter().filter(|t| **t == "Team A").count();
    assert_eq!(joined, 2, "{:?}", texts(&g));
}

#[test]
fn a_minimal_matrix_has_a_grid_line_above_its_grand_total() {
    let line = Color::rgb(0x12, 0x34, 0x56);
    let mut v = matrix(
        "Total Sales",
        json!({
            "stylePreset": [{"properties": {"name": prop("'Minimal'")}}],
            "grid": [{"properties": {
                "gridHorizontal": prop("true"),
                "gridHorizontalColor": color("#123456"),
                "gridHorizontalWeight": prop("2D"),
            }}],
        }),
    );

    v.projections[1].active = None;

    let g = drawn(v);

    let total = text(&g, "$960").y;
    let last = text_nodes(&g)
        .iter()
        .map(|t| t.y)
        .filter(|y| *y < total - 1.0)
        .fold(0.0, f64::max);
    let above: Vec<Rect> = filled(&g, line)
        .into_iter()
        .filter(|r| r.y > last && r.y < total)
        .collect();
    assert!(above.iter().any(|r| r.height == 2.0), "{above:?}");
}

#[test]
fn a_column_has_the_decimals_set_for_it() {
    let g = drawn(table(json!({"columnFormatting": [{
        "properties": {"labelPrecision": prop("1L")},
        "selector": {"metadata": "Sales.Total Sales"}
    }]})));

    assert!(texts(&g).contains(&"$500.0"), "{:?}", texts(&g));
}

#[test]
fn the_colour_of_a_column_applies_to_the_cells_it_is_switched_on_for() {
    let red = Color::parse("#C00000").unwrap();
    let is_red = |switches: Json| {
        let mut properties = json!({"fontColor": color("#C00000")});
        for (name, on) in switches.as_object().unwrap() {
            properties[name] = prop(on.as_str().unwrap());
        }
        let v = table(json!({"columnFormatting": [{
            "properties": properties,
            "selector": {"metadata": "Sales.Total Sales"}
        }]}));
        let g = drawn(v);
        ["Total Sales", "$500", "$960"].map(|t| text(&g, t).style.color == red)
    };

    assert_eq!(is_red(json!({})), [false, true, false]);
    assert_eq!(
        is_red(json!({"styleHeader": "true", "styleValues": "false", "styleTotal": "true"})),
        [true, false, true]
    );
}

#[test]
fn values_on_rows_keep_the_formatting_of_their_own_value_under_every_column() {
    let red = Color::parse("#C00000").unwrap();
    let green = Color::parse("#00A000").unwrap();
    let drawn_by = |years: bool| {
        let mut fields = vec![("Rows", col("Region"))];
        if years {
            fields.push(("Columns", col("Year")));
        }
        fields.extend([
            ("Values", measure("Total Sales")),
            ("Values", measure("Margin")),
        ]);
        let objects = json!({
            "values": [{"properties": {"valuesOnRow": prop("true")}}],
            "columnFormatting": [
                {"properties": {"fontColor": color("#C00000")},
                 "selector": {"metadata": "Sales.Total Sales"}},
                {"properties": {"fontColor": color("#00A000"), "styleTotal": prop("true")},
                 "selector": {"metadata": "Sales.Margin"}}
            ]
        });
        drawn(visual(
            "m",
            "pivotTable",
            (0.0, 0.0, 600.0, 600.0),
            fields,
            objects,
        ))
    };

    for years in [false, true] {
        let g = drawn_by(years);
        // Body values above the grand total: sales ($) red, margins green.
        let all = text_nodes(&g);
        let top = all.iter().find(|t| t.text == "Region").unwrap().y;
        let grand = all
            .iter()
            .filter(|t| t.text == "Total" && t.anchor == TextAnchor::Start)
            .map(|t| t.y)
            .fold(0.0, f64::max);
        let body: Vec<&&TextNode> = all
            .iter()
            .filter(|t| t.anchor == TextAnchor::End && t.y > top && t.y < grand)
            .collect();
        assert!(body.len() >= 8, "{:?}", texts(&g));
        for t in body {
            let want = if t.text.starts_with('$') { red } else { green };
            assert_eq!(t.style.color, want, "{} (years: {years})", t.text);
        }
        // The grand total: only the margin is switched on for totals.
        assert_ne!(text(&g, "$960").style.color, red, "years: {years}");
        assert_eq!(text(&g, "280").style.color, green, "years: {years}");
    }

    // The total column is drawn as totals for both values (North 60, South
    // $500 are only there).
    let g = drawn_by(true);
    for total in ["$500", "60", "220"] {
        assert_eq!(text(&g, total).style.weight, 700, "{total}");
    }
    assert_eq!(text(&g, "170").style.weight, 400);
}

#[test]
fn a_collapsed_column_level_has_a_button_in_its_headers() {
    let expanders = |saved: Json| {
        let mut v = matrix("Total Sales", Json::Null);
        v.projections[1].role = "Columns".into();
        v.projections[1].active = Some(false);
        v.projections[2].active = Some(true);
        v.extra
            .insert("expansionStates".into(), PropValue::Json(saved));
        let g = drawn(v);
        collect(&g, &|n| match n {
            Node::Group(inner) if inner.class.as_deref() == Some("pbi-expander") => Some(inner),
            _ => None,
        })
        .len()
    };

    let saved = json!([{"roles": ["Columns"], "levels": [{"isCollapsed": true}]}]);

    assert_eq!((expanders(json!([])), expanders(saved)), (0, 2));
}

#[test]
fn the_row_padding_is_put_above_and_below_the_text() {
    let step = |padding: &str| {
        let g = drawn(table(setting("grid", "rowPadding", padding)));
        text(&g, "South").y - text(&g, "North").y
    };

    assert_eq!(step("6L") - step("2L"), 8.0);
}

#[test]
fn the_bands_of_a_table_come_from_the_colours_of_the_theme() {
    let light = json!({"foreground": "#000000", "background": "#FFFFFF"});
    let dark = json!({"foreground": "#FFFFFF", "background": "#000000"});
    let bands = |theme: &Json, color: &str| {
        let theme: pbi_pbir::theme::ThemeJson = serde_json::from_value(theme.clone()).unwrap();
        let theme = ThemeResolver::new(Theme::from_json(Some(&theme), None));
        let objects = json!({"stylePreset": [{"properties": {"name": prop("'Default'")}}]});
        let g = drawn_with(&page("p", vec![table(objects)]), &theme);
        filled(&g, Color::parse(color).unwrap()).len()
    };

    assert!(bands(&light, "#EBEBEB") > 0);
    assert!(bands(&dark, "#141414") > 0);
    assert_eq!(bands(&dark, "#EBEBEB"), 0);
}

#[test]
fn a_saved_width_is_kept_when_the_other_columns_grow() {
    let mut objects = setting("columnHeaders", "columnAdjustment", "'growToFit'");
    objects["columnWidth"] = json!([{
        "properties": {"value": prop("150D")},
        "selector": {"metadata": "Sales.Region"}
    }]);
    let g = drawn(table(objects));

    let header = text(&g, "Region");
    let next = text(&g, "Total Sales");

    assert_eq!(next.x - header.x, 150.0);
}

#[test]
fn a_column_header_takes_the_alignment_of_its_column_when_it_is_switched_on() {
    let anchors = |header: &str| {
        let g = drawn(table(json!({"columnFormatting": [{
            "properties": {"alignment": prop("'Center'"), "styleHeader": prop(header)},
            "selector": {"metadata": "Sales.Total Sales"}
        }]})));
        ["Total Sales", "$500"].map(|t| text(&g, t).anchor)
    };

    assert_eq!(anchors("true"), [TextAnchor::Middle, TextAnchor::Middle]);
    assert_eq!(anchors("false")[1], TextAnchor::Middle);
    assert_ne!(anchors("false")[0], TextAnchor::Middle);
}
