//! query_visual / query_page on an in-memory miniature of the
//! Acme-style store model: role mapping per visual type, slicers, interactions,
//! sorting, totals, matrices, errors and warnings (no fixture files).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod query_support;

use pbi_engine::Value;
use pbi_model::{
    AggregationFunction, Bookmark, ComparisonKind, Condition, FieldExpr, Filter, FilterKind,
    InteractionKind, Literal, Page, Report, ReportMeasure, SortDirection, SortItem, Visual,
    VisualInteraction,
};
use pbi_render::dataview::{DataView, DataViewKind};
use pbi_render::query::{
    InteractionState, PointSelection, QueryEnv, QueryLimits, ReportModels, SlicerSelection,
    VisualQueryError, apply_bookmark,
};
use pretty_assertions::assert_eq;
use query_support::{col, env, lit, measure, projection};
use serde_json::json;
use std::sync::Arc;

fn visual(name: &str, visual_type: &str, projections: Vec<pbi_model::Projection>) -> Visual {
    Visual {
        name: name.into(),
        visual_type: visual_type.into(),
        projections,
        ..Visual::default()
    }
}

fn card(name: &str, m: &str) -> Visual {
    visual(name, "cardVisual", vec![projection("Data", measure(m))])
}

/// A page with cards, two slicers, a bar chart, a pie, a table, a matrix,
/// a series chart and a textbox.
fn page() -> Page {
    let mut table = visual(
        "table",
        "tableEx",
        vec![
            projection("Values", col("Stores", "Store Name")),
            projection("Values", col("Stores", "Format")),
            projection(
                "Values",
                FieldExpr::aggregation(col("Stores", "Staff"), AggregationFunction::Sum),
            ),
        ],
    );
    table.projections[1].display_name = Some("Tier".into());
    table.sort = vec![SortItem {
        field: FieldExpr::aggregation(col("Stores", "Staff"), AggregationFunction::Sum),
        direction: SortDirection::Descending,
    }];
    let mut bar = visual(
        "bar",
        "clusteredBarChart",
        vec![
            projection("Category", col("Stores", "Store Name")),
            projection("Y", measure("Order Count")),
        ],
    );
    bar.sort = vec![SortItem {
        field: measure("Order Count"),
        direction: SortDirection::Descending,
    }];
    Page {
        name: "p1".into(),
        display_name: "Page 1".into(),
        visuals: vec![
            card("total", "Store Count"),
            card("orders", "Order Count"),
            card("sessions", "Sessions"),
            visual(
                "format",
                "slicer",
                vec![projection("Values", col("Stores", "Format"))],
            ),
            visual(
                "payment",
                "slicer",
                vec![projection("Values", col("Orders", "Payment"))],
            ),
            bar,
            visual(
                "pie",
                "pieChart",
                vec![
                    projection("Category", col("Stores", "Format")),
                    projection(
                        "Y",
                        FieldExpr::aggregation(
                            col("Stores", "Store Name"),
                            AggregationFunction::CountNonNull,
                        ),
                    ),
                ],
            ),
            table,
            visual(
                "matrix",
                "pivotTable",
                vec![
                    active(projection("Rows", col("Stores", "Format"))),
                    active(projection("Rows", col("Stores", "Store Name"))),
                    projection("Columns", col("Orders", "Payment")),
                    projection("Values", measure("Order Count")),
                ],
            ),
            visual(
                "stacked",
                "stackedColumnChart",
                vec![
                    projection("Category", col("Stores", "Region")),
                    projection("Series", col("Orders", "Payment")),
                    projection("Y", measure("Order Count")),
                ],
            ),
            visual("text", "textbox", vec![]),
        ],
        ..Page::default()
    }
}

fn report(page: Page) -> Report {
    Report {
        name: "r".into(),
        pages: vec![page],
        ..Report::default()
    }
}

fn query(env: &QueryEnv, report: &Report, name: &str, state: &InteractionState) -> DataView {
    try_query(env, report, name, state).unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

fn try_query(
    env: &QueryEnv,
    report: &Report,
    name: &str,
    state: &InteractionState,
) -> Result<DataView, VisualQueryError> {
    let page = &report.pages[0];
    let v = page.visual(name).unwrap();
    env.query_visual(report, page, v, state, &QueryLimits::default())
}

fn single(dv: &DataView) -> String {
    assert_eq!(dv.kind, DataViewKind::Single, "{dv:?}");
    dv.single.as_ref().unwrap().formatted.clone()
}

fn categories(dv: &DataView) -> Vec<String> {
    dv.categorical.as_ref().unwrap().categories[0]
        .values
        .iter()
        .map(|c| c.formatted.clone())
        .collect()
}

fn values(dv: &DataView, i: usize) -> Vec<String> {
    dv.categorical.as_ref().unwrap().values[i]
        .values
        .iter()
        .map(|c| c.formatted.clone())
        .collect()
}

#[test]
fn cards_are_single_values_with_metadata() {
    let env = env();
    let report = report(page());
    let none = InteractionState::new();
    let dv = query(&env, &report, "total", &none);
    assert_eq!(single(&dv), "5");
    let meta = &dv.metadata[0];
    assert_eq!(meta.roles, vec!["Data"]);
    assert_eq!(meta.display_name, "Store Count");
    assert_eq!(meta.source.source_name, "Stores[Store Count]");
    assert!(meta.is_measure);
    assert_eq!(meta.format_string.as_deref(), Some("0"));
    assert_eq!(meta.expression.as_deref(), Some("COUNTROWS(Stores)"));
    assert_eq!(single(&query(&env, &report, "orders", &none)), "5");
    assert_eq!(single(&query(&env, &report, "sessions", &none)), "2");
    assert_eq!(query(&env, &report, "text", &none), DataView::empty());
}

fn report_measure(table: &str, name: &str, expression: &str) -> ReportMeasure {
    ReportMeasure {
        table: table.into(),
        name: name.into(),
        expression: expression.into(),
        format_string: Some("0".into()),
        ..ReportMeasure::default()
    }
}

#[test]
fn report_level_measures_evaluate_in_visuals_and_other_measures() {
    let base = env();
    let mut report = report(Page {
        name: "p".into(),
        visuals: vec![
            card("double", "Double Stores"),
            card("quad", "Quad Stores"),
            card("clash", "Store Count"),
            visual(
                "bars",
                "clusteredColumnChart",
                vec![
                    projection("Category", col("Stores", "Region")),
                    projection("Y", measure("Double Stores")),
                ],
            ),
        ],
        ..Page::default()
    });
    let none = InteractionState::new();
    let missing = try_query(&base, &report, "double", &none);
    assert!(missing.is_err(), "{missing:?}");

    report.measures = vec![
        report_measure("Stores", "Double Stores", "[Store Count] * 2"),
        report_measure("Stores", "Quad Stores", "[Double Stores] * 2"),
        // A model measure keeps its definition; a measure on a missing table
        // or named like a column is left out.
        report_measure("Stores", "Store Count", "0"),
        report_measure("Nowhere", "Lost", "1"),
        report_measure("Stores", "Region", "1"),
    ];
    let cache = ReportModels::default();
    let env = base.clone().for_report(&report, Some(&cache));
    assert_eq!(single(&query(&env, &report, "double", &none)), "10");
    assert_eq!(single(&query(&env, &report, "quad", &none)), "20");
    assert_eq!(single(&query(&env, &report, "clash", &none)), "5");
    let bars = query(&env, &report, "bars", &none);
    let east = categories(&bars).iter().position(|c| c == "East").unwrap();
    assert_eq!(values(&bars, 0)[east], "2");
    assert!(env.model.find_measure("Lost").is_none());
    let region = env.model.table("Stores").unwrap();
    assert!(!region.measures.iter().any(|m| m.name == "Region"));

    // The cache hands out the same model, so pointer-keyed caches hit.
    let again = base.clone().for_report(&report, Some(&cache));
    assert!(Arc::ptr_eq(&env.model, &again.model));
    let uncached = base.clone().for_report(&report, None);
    assert!(!Arc::ptr_eq(&env.model, &uncached.model));
    let plain = base.clone().for_report(&Report::default(), Some(&cache));
    assert!(Arc::ptr_eq(&base.model, &plain.model));
}

#[test]
fn slicers_list_values_under_other_filters_and_show_their_selection() {
    let env = env();
    let report = report(page());
    let none = InteractionState::new();
    let format = query(&env, &report, "format", &none);
    assert_eq!(format.kind, DataViewKind::Categorical);
    assert_eq!(
        categories(&format),
        ["(Blank)", "Flagship", "Outlet", "Pop-up"]
    );
    assert!(format.slicer.as_ref().unwrap().all_selected);

    let mut state = InteractionState::new();
    state.select("format", SlicerSelection::values(["Flagship"]));
    // Its own selection does not filter the slicer.
    let format = query(&env, &report, "format", &state);
    assert_eq!(categories(&format).len(), 4);
    let sel = format.slicer.unwrap();
    assert_eq!(sel.selected, vec![1]);
    assert!(!sel.all_selected);
    // It filters the other slicer (through the bidirectional relationship).
    assert_eq!(
        categories(&query(&env, &report, "payment", &state)),
        ["Card", "Cash"]
    );
    state.select("payment", SlicerSelection::values(["Cash"]));
    assert_eq!(
        categories(&query(&env, &report, "format", &state)),
        ["Flagship", "Outlet"]
    );
    // Inverted selection.
    let mut state = InteractionState::new();
    state.select("format", SlicerSelection::excluding(["Flagship", "Pop-up"]));
    assert_eq!(single(&query(&env, &report, "total", &state)), "2");
}

#[test]
fn a_slicer_on_a_column_with_a_sort_by_column_keeps_the_blank_row() {
    let env = env();
    let mut page = page();
    page.visuals.push(visual(
        "size",
        "slicer",
        vec![projection("Values", col("Stores", "Size"))],
    ));
    let report = report(page);
    // The order without a store adds the blank row, as in a slicer of one
    // column (`Format`).
    assert_eq!(
        categories(&query(&env, &report, "size", &InteractionState::new())),
        ["(Blank)", "Small", "Medium", "Large"]
    );
    let mut state = InteractionState::new();
    state.select("payment", SlicerSelection::values(["Cash"]));
    assert_eq!(categories(&query(&env, &report, "size", &state)), ["Large"]);
}

/// Power BI lists such a visual with `CALCULATETABLE(VALUES(…))` or `SUMMARIZE`, where a filter on a
/// related table counts, unlike for the groups of `SUMMARIZECOLUMNS`.
#[test]
fn a_table_without_values_lists_only_what_the_filters_on_related_tables_leave() {
    let env = env();
    let mut page = page();
    let of = |name: &str, columns: &[(&str, &str)]| {
        let columns = columns
            .iter()
            .map(|(t, c)| projection("Values", col(t, c)))
            .collect();
        visual(name, "tableEx", columns)
    };
    page.visuals.extend([
        of("payments", &[("Orders", "Payment")]),
        of("keys", &[("Orders", "Payment"), ("Orders", "StoreKey")]),
        of("both", &[("Stores", "Region"), ("Orders", "Payment")]),
        of(
            "unrelated",
            &[("Stores", "Region"), ("Web Sessions", "Device")],
        ),
    ]);
    let report = report(page);
    let mut state = InteractionState::new();
    state.select("format", SlicerSelection::values(["Pop-up"]));
    let rows = |name: &str, state: &InteractionState| -> Vec<String> {
        let shown = query(&env, &report, name, state);
        let mut rows: Vec<String> = shown
            .table
            .unwrap()
            .rows
            .iter()
            .map(|row| {
                let cells: Vec<&str> = row.iter().map(|c| c.formatted.as_str()).collect();
                cells.join(" ")
            })
            .collect();
        rows.sort();
        rows
    };

    // Only store S3 is a Pop-up; it is in the West and has one order, paid by card.
    assert_eq!(rows("payments", &state), ["Card"]);
    assert_eq!(rows("keys", &state), ["Card S3"]);
    assert_eq!(rows("both", &state), ["West Card"]);
    assert_eq!(rows("unrelated", &state), ["West Desktop", "West Mobile"]);
    let none = InteractionState::new();
    assert_eq!(rows("payments", &none), ["Card", "Cash"]);
    // The order of an unknown store has no region.
    assert_eq!(
        rows("both", &none),
        [
            " Card",
            "Central Cash",
            "East Card",
            "East Cash",
            "West Card"
        ]
    );
}

#[test]
fn a_self_filter_narrows_only_its_own_visual() {
    let env = env();
    let mut page = page();
    let format = page
        .visuals
        .iter_mut()
        .find(|v| v.name == "format")
        .unwrap();
    format.objects = json!({"general": [{"properties": {"selfFilter": {"filter": {
        "Version": 2,
        "From": [{"Name": "s", "Entity": "Stores", "Type": 0}],
        "Where": [{"Condition": {"In": {
            "Expressions": [{"Column": {"Expression": {"SourceRef": {"Source": "s"}}, "Property": "Format"}}],
            "Values": [[{"Literal": {"Value": "'Outlet'"}}], [{"Literal": {"Value": "'Pop-up'"}}]]
        }}}]
    }}}}]});
    let report = report(page);
    let none = InteractionState::new();
    let dv = query(&env, &report, "format", &none);
    assert_eq!(categories(&dv), ["Outlet", "Pop-up"]);
    assert!(dv.warnings.is_empty(), "{:?}", dv.warnings);
    // Other visuals are not narrowed by it.
    assert_eq!(single(&query(&env, &report, "total", &none)), "5");
}

#[test]
fn slicer_selections_filter_cards_except_unrelated_tables() {
    let env = env();
    let report = report(page());
    let mut state = InteractionState::new();
    state.select("format", SlicerSelection::values(["Flagship"]));
    assert_eq!(single(&query(&env, &report, "total", &state)), "2");
    assert_eq!(single(&query(&env, &report, "orders", &state)), "2");
    assert_eq!(single(&query(&env, &report, "sessions", &state)), "2");
    // Cross-check with the DAX engine in the same filter context.
    let page = &report.pages[0];
    let v = page.visual("total").unwrap();
    let (ctx, warnings) = env.page_filter_context(&report, page, v, &state);
    assert!(warnings.is_empty());
    assert_eq!(
        pbi_dax::evaluate_measure(&env.snapshot, &env.model, "Store Count", &ctx).unwrap(),
        Value::Integer(2)
    );
}

#[test]
fn visual_interactions_are_honoured() {
    let env = env();
    let mut page = page();
    page.visual_interactions = vec![
        VisualInteraction {
            source: "format".into(),
            target: "total".into(),
            kind: InteractionKind::NoFilter,
        },
        VisualInteraction {
            source: "format".into(),
            target: "orders".into(),
            kind: InteractionKind::HighlightFilter,
        },
    ];
    let report = report(page);
    let mut state = InteractionState::new();
    state.select("format", SlicerSelection::values(["Flagship"]));
    assert_eq!(single(&query(&env, &report, "total", &state)), "5");
    let orders = query(&env, &report, "orders", &state);
    assert_eq!(single(&orders), "2");
    assert!(
        orders
            .warnings
            .iter()
            .any(|w| w.message.contains("highlight")),
        "{:?}",
        orders.warnings
    );
}

#[test]
fn selected_points_cross_filter_other_visuals() {
    let env = env();
    let report = report(page());
    let mut state = InteractionState::new();
    state.selected_points = Some(PointSelection::point(
        "pie",
        vec![(col("Stores", "Format"), Value::from("Pop-up"))],
    ));
    assert_eq!(single(&query(&env, &report, "total", &state)), "1");
    // The source visual is not filtered by its own selection.
    let pie = query(&env, &report, "pie", &state);
    assert_eq!(categories(&pie).len(), 4);
    // Two points (OR).
    state
        .selected_points
        .as_mut()
        .unwrap()
        .points
        .push(vec![pbi_render::query::PointField {
            field: col("Stores", "Format"),
            value: Value::from("Outlet"),
        }]);
    assert_eq!(single(&query(&env, &report, "total", &state)), "2");
}

fn highlights(dv: &DataView, i: usize) -> Option<Vec<String>> {
    dv.categorical.as_ref().unwrap().values[i]
        .highlights
        .as_ref()
        .map(|h| h.iter().map(|c| c.formatted.clone()).collect())
}

#[test]
fn selected_points_highlight_bar_column_and_pie_charts() {
    let env = env();
    let mut page = page();
    page.visual_interactions = vec![VisualInteraction {
        source: "pie".into(),
        target: "stacked".into(),
        kind: InteractionKind::DataFilter,
    }];
    let mut report = report(page);
    let mut state = InteractionState::new();
    state.selected_points = Some(PointSelection::point(
        "pie",
        vec![(col("Stores", "Format"), Value::from("Pop-up"))],
    ));

    // The bar chart keeps every store; only Store 3 (the Pop-up) is
    // highlighted.
    let bar = query(&env, &report, "bar", &state);
    assert_eq!(
        categories(&bar),
        [
            "Store 1", "(Blank)", "Store 3", "Store 4", "Store 2", "Store 5"
        ]
    );
    assert_eq!(values(&bar, 0), ["2", "1", "1", "1", "0", "0"]);
    let hl = highlights(&bar, 0).unwrap();
    assert_eq!(hl[2], "1", "{hl:?}");
    for (i, h) in hl.iter().enumerate().filter(|(i, _)| *i != 2) {
        assert!(h.is_empty() || h == "(Blank)", "{i}: {hl:?}");
    }
    assert!(
        !bar.warnings.iter().any(|w| w.message.contains("highlight")),
        "{:?}",
        bar.warnings
    );

    // An explicit filter interaction filters it.
    let stacked = query(&env, &report, "stacked", &state);
    assert_eq!(categories(&stacked), ["West"]);
    assert_eq!(highlights(&stacked, 0), None);

    // Pies highlight too: every format stays, only the Pop-up's share is
    // highlighted.
    state.selected_points = Some(PointSelection::point(
        "bar",
        vec![(col("Stores", "Store Name"), Value::from("Store 3"))],
    ));
    let pie = query(&env, &report, "pie", &state);
    let formats = categories(&pie);
    assert!(formats.len() > 1, "{formats:?}");
    let hl = highlights(&pie, 0).unwrap();
    for (format, h) in formats.iter().zip(&hl) {
        if format == "Pop-up" {
            assert_eq!(h, "1");
        } else {
            assert!(h.is_empty() || h == "(Blank)", "{format}: {hl:?}");
        }
    }
    assert!(
        !pie.warnings.iter().any(|w| w.message.contains("highlight")),
        "{:?}",
        pie.warnings
    );

    // A table cannot draw highlights: an explicit highlight filters it,
    // with a note.
    report.pages[0].visual_interactions.push(VisualInteraction {
        source: "bar".into(),
        target: "table".into(),
        kind: InteractionKind::HighlightFilter,
    });
    let table = query(&env, &report, "table", &state);
    assert!(
        table
            .warnings
            .iter()
            .any(|w| w.message.contains("highlight")),
        "{:?}",
        table.warnings
    );

    // Series charts highlight per series.
    report.pages[0].visual_interactions.clear();
    let stacked = query(&env, &report, "stacked", &state);
    assert_eq!(categories(&stacked), ["East", "(Blank)", "Central", "West"]);
    let west = 3;
    assert_eq!(highlights(&stacked, 0).unwrap()[west], "1");
    assert_eq!(highlights(&stacked, 0).unwrap()[0], "");

    // "Selections filter other visuals" turns highlighting off.
    report.settings = json!({ "defaultFilterActionIsDataFilter": true });
    state.selected_points = Some(PointSelection::point(
        "pie",
        vec![(col("Stores", "Format"), Value::from("Pop-up"))],
    ));
    let bar = query(&env, &report, "bar", &state);
    assert_eq!(categories(&bar), ["Store 3"]);
    assert_eq!(highlights(&bar, 0), None);
}

#[test]
fn bar_charts_sort_by_value_and_pies_sum_to_the_total() {
    let env = env();
    let report = report(page());
    let none = InteractionState::new();
    let bar = query(&env, &report, "bar", &none);
    assert_eq!(bar.kind, DataViewKind::Categorical);
    // Store 1 has 2 orders; the unmatched order shows as (Blank); `+ 0`
    // keeps stores without orders; ties are ordered by category.
    assert_eq!(
        categories(&bar),
        [
            "Store 1", "(Blank)", "Store 3", "Store 4", "Store 2", "Store 5"
        ]
    );
    assert_eq!(values(&bar, 0), ["2", "1", "1", "1", "0", "0"]);
    let meta = &bar.metadata[1];
    assert_eq!(meta.sort, Some(SortDirection::Descending));

    let pie = query(&env, &report, "pie", &none);
    let total: i64 = pie.categorical.as_ref().unwrap().values[0]
        .values
        .iter()
        .map(|c| c.raw.as_i64().unwrap_or(0))
        .sum();
    assert_eq!(total, 5);
    // Default sort of a pie: by value, descending.
    assert_eq!(categories(&pie)[0], "Flagship");
    assert_eq!(pie.metadata[1].display_name, "Store Name");
    assert_eq!(pie.metadata[1].query_ref, "CountNonNull(Stores.Store Name)");
}

#[test]
fn series_charts_pivot_values_per_series() {
    let env = env();
    let report = report(page());
    let dv = query(&env, &report, "stacked", &InteractionState::new());
    let cat = dv.categorical.as_ref().unwrap();
    assert_eq!(cat.series_meta_idx, Some(1));
    // Category order: by value desc, ties by category.
    assert_eq!(categories(&dv), ["East", "(Blank)", "Central", "West"]);
    let series: Vec<String> = cat
        .values
        .iter()
        .map(|v| v.series.as_ref().unwrap().formatted.clone())
        .collect();
    assert_eq!(series, ["Card", "Cash"]);
    let cats = categories(&dv);
    let idx = |c: &str| cats.iter().position(|x| x == c).unwrap();
    assert_eq!(cat.values[0].values[idx("East")].formatted, "1");
    assert_eq!(cat.values[1].values[idx("East")].formatted, "1");
    assert_eq!(cat.values[0].values[idx("West")].formatted, "1");
    // `+ 0` measures are never BLANK: every combination has a value.
    assert_eq!(cat.values[1].values[idx("West")].formatted, "0");
}

#[test]
fn tables_group_sort_and_total() {
    let env = env();
    let report = report(page());
    let dv = query(&env, &report, "table", &InteractionState::new());
    assert_eq!(dv.kind, DataViewKind::Table);
    let t = dv.table.as_ref().unwrap();
    assert_eq!(t.columns, vec![0, 1, 2]);
    let names: Vec<&str> = t.rows.iter().map(|r| r[0].formatted.as_str()).collect();
    // Store 5 has a BLANK staff sum: the row is dropped.
    assert_eq!(names, ["Store 4", "Store 3", "Store 2", "Store 1"]);
    assert_eq!(t.rows[0][2].formatted, "40");
    let totals = t.totals.as_ref().unwrap();
    assert_eq!(totals[2].formatted, "100");
    assert!(totals[0].is_blank());
    assert_eq!(dv.metadata[1].display_name, "Tier");
    assert_eq!(dv.metadata[1].source.property.as_deref(), Some("Format"));
    assert_eq!(
        dv.metadata[2].expression.as_deref(),
        Some("SUM(Stores[Staff])")
    );
}

#[test]
fn bookmarks_sort_visuals() {
    let env = env();
    let report = report(page());
    let names = |state: &InteractionState| -> Vec<String> {
        let dv = query(&env, &report, "table", state);
        let t = dv.table.unwrap();
        t.rows.iter().map(|r| r[0].formatted.clone()).collect()
    };
    let by_name = json!([{"Direction": 1, "Expression": {"Column": {
        "Expression": {"SourceRef": {"Entity": "Stores"}}, "Property": "Store Name"
    }}}]);
    let bookmark = |order: serde_json::Value| Bookmark {
        name: "bm".into(),
        exploration_state: json!({"sections": {"p1": {"visualContainers": {
            "table": {"singleVisual": {"visualType": "tableEx", "orderBy": order}}
        }}}}),
        ..Bookmark::default()
    };
    let saved = |_: &Page| InteractionState::new();
    let effect = apply_bookmark(&report, &bookmark(by_name), &saved);
    assert!(effect.not_applied.is_empty(), "{:?}", effect.not_applied);
    let state = &effect.states["p1"];
    assert_eq!(
        state.sort["table"],
        [SortItem {
            field: col("Stores", "Store Name"),
            direction: SortDirection::Ascending,
        }]
    );
    assert_eq!(names(state), ["Store 1", "Store 2", "Store 3", "Store 4"]);
    let dv = query(&env, &report, "table", state);
    assert_eq!(dv.metadata[0].sort, Some(SortDirection::Ascending));
    assert_eq!(dv.metadata[2].sort, None);

    // The saved order (staff, descending) is not kept as an override; an
    // "All visuals" bookmark without `orderBy` goes back to it.
    let staff = json!([{"Direction": 2, "Expression": {"Aggregation": {"Function": 0, "Expression": {"Column": {
        "Expression": {"SourceRef": {"Entity": "Stores"}}, "Property": "Staff"
    }}}}}]);
    let effect = apply_bookmark(&report, &bookmark(staff), &|_| state.clone());
    assert!(effect.states["p1"].sort.is_empty());
    let effect = apply_bookmark(&report, &bookmark(serde_json::Value::Null), &|_| {
        state.clone()
    });
    assert!(effect.states["p1"].sort.is_empty());
    assert_eq!(
        names(&effect.states["p1"]),
        ["Store 4", "Store 3", "Store 2", "Store 1"]
    );

    // An unreadable clause is listed and the order stays.
    let effect = apply_bookmark(&report, &bookmark(json!([{"Direction": 3}])), &|_| {
        state.clone()
    });
    assert_eq!(effect.not_applied, ["Page 1: sort"]);
}

#[test]
fn bookmarks_set_filter_cards() {
    let env = env();
    let mut page = page();
    let card = |name: &str| Filter {
        name: name.into(),
        kind: FilterKind::Categorical,
        field: Some(col("Stores", "Format")),
        ..Filter::default()
    };
    page.filters = vec![card("pf")];
    let total = page.visuals.iter_mut().find(|v| v.name == "total").unwrap();
    total.filters = vec![card("vf")];
    let mut report = report(page);
    report.filters = vec![Filter {
        condition: Some(Condition::In {
            exprs: vec![col("Stores", "Format")],
            values: vec![
                vec![Literal::text("Flagship")],
                vec![Literal::text("Pop-up")],
            ],
        }),
        ..card("rf")
    }];
    let count = |state: &InteractionState| single(&query(&env, &report, "total", state));
    assert_eq!(count(&InteractionState::new()), "3");

    let format =
        json!({"Column": {"Expression": {"SourceRef": {"Source": "s"}}, "Property": "Format"}});
    let values = |v: &[&str]| -> serde_json::Value {
        v.iter()
            .map(|s| json!([{"Literal": {"Value": format!("'{s}'")}}]))
            .collect()
    };
    let def = |condition: serde_json::Value| {
        json!({"Version": 2, "From": [{"Name": "s", "Entity": "Stores", "Type": 0}],
               "Where": [{"Condition": condition}]})
    };
    let is_in = |v: &[&str]| json!({"In": {"Expressions": [format], "Values": values(v)}});
    let bookmark = |options: serde_json::Value, state: serde_json::Value| Bookmark {
        name: "bm".into(),
        options,
        exploration_state: state,
        ..Bookmark::default()
    };
    let saved = |_: &Page| InteractionState::new();

    // Report card cleared (no `filter`), visual card set by name.
    let all = bookmark(
        json!({}),
        json!({
            "filters": {"byName": {"rf": {"type": "Categorical"}}},
            "sections": {"p1": {"visualContainers": {"total": {"filters": {"byName": {
                "vf": {"filter": def(json!({"Not": {"Expression": is_in(&["Flagship", "Pop-up"])}}))}
            }}}}}}
        }),
    );
    let effect = apply_bookmark(&report, &all, &saved);
    assert!(effect.not_applied.is_empty(), "{:?}", effect.not_applied);
    let state = effect.states["p1"].clone();
    assert_eq!(state.filters.report["rf"], None);
    assert_eq!(count(&state), "2");

    // A page card matched by its field; the same filter as a slicer.
    let by_expr = bookmark(
        json!({}),
        json!({"sections": {"p1": {"visualContainers": {}, "filters": {"byExpr": [
            {"expression": {"Column": {"Expression": {"SourceRef": {"Entity": "Stores"}}, "Property": "Format"}},
             "filter": def(is_in(&["Outlet"]))},
            {"expression": {"Column": {"Expression": {"SourceRef": {"Entity": "Stores"}}, "Property": "Store Name"}}}
        ], "byType": [{"type": "Advanced"}]}}}}),
    );
    let effect = apply_bookmark(&report, &by_expr, &|_| state.clone());
    assert_eq!(
        effect.not_applied,
        [
            "Page 1: a page filter not in the report",
            "Page 1: page filters byType"
        ]
    );
    // "All visuals" starts from the saved cards: only the page card differs.
    let outlet = &effect.states["p1"];
    assert_eq!(outlet.filters.report.len(), 0);
    assert_eq!(outlet.filters.visuals.len(), 0);
    let mut slicer = InteractionState::new();
    slicer.select("format", SlicerSelection::values(["Outlet"]));
    slicer.filters.report.insert("rf".into(), None);
    let mut cleared = outlet.clone();
    cleared.filters.report.insert("rf".into(), None);
    assert_ne!(count(&cleared), "5");
    assert_eq!(count(&cleared), count(&slicer));

    // "Selected visuals": the target's cards go back to their saved state,
    // the report card keeps its current override.
    let target = bookmark(
        json!({"applyOnlyToTargetVisuals": true, "targetVisualNames": ["total"]}),
        json!({"sections": {"p1": {"visualContainers": {"total": {}}}}}),
    );
    let effect = apply_bookmark(&report, &target, &|_| state.clone());
    let reset = &effect.states["p1"];
    assert!(reset.filters.visuals.is_empty());
    assert_eq!(reset.filters.report["rf"], None);
    assert_eq!(count(reset), "5");
}

#[test]
fn row_limits_truncate() {
    let env = env();
    let report = report(page());
    let page = &report.pages[0];
    let limits = QueryLimits {
        max_rows: 2,
        ..QueryLimits::default()
    };
    let dv = env
        .query_visual(
            &report,
            page,
            page.visual("table").unwrap(),
            &InteractionState::new(),
            &limits,
        )
        .unwrap();
    assert!(dv.truncated);
    assert_eq!(dv.table.unwrap().rows.len(), 2);
}

fn active(mut p: pbi_model::Projection) -> pbi_model::Projection {
    p.active = Some(true);
    p
}

#[test]
fn matrices_have_subtotals_at_every_level() {
    let env = env();
    let report = report(page());
    let dv = query(&env, &report, "matrix", &InteractionState::new());
    assert_eq!(dv.kind, DataViewKind::Matrix);
    let m = dv.matrix.as_ref().unwrap();
    let headers: Vec<String> = m
        .columns
        .iter()
        .map(|c| {
            c.path
                .iter()
                .map(|p| p.formatted.clone())
                .collect::<Vec<_>>()
                .join("/")
        })
        .collect();
    assert_eq!(headers, ["Card", "Cash", ""]);
    assert!(m.columns[2].is_total);
    // Grand total row: Card 3, Cash 2, total 5.
    let cells: Vec<&str> = m.rows.cells.iter().map(|c| c.formatted.as_str()).collect();
    assert_eq!(cells, ["3", "2", "5"]);
    let level0: Vec<&str> = m
        .rows
        .children
        .iter()
        .map(|n| n.value.as_ref().unwrap().formatted.as_str())
        .collect();
    assert_eq!(level0, ["(Blank)", "Flagship", "Outlet", "Pop-up"]);
    let flagship = &m.rows.children[1];
    let sub: Vec<&str> = flagship
        .cells
        .iter()
        .map(|c| c.formatted.as_str())
        .collect();
    assert_eq!(sub, ["1", "1", "2"]);
    let stores: Vec<&str> = flagship
        .children
        .iter()
        .map(|n| n.value.as_ref().unwrap().formatted.as_str())
        .collect();
    assert_eq!(stores, ["Store 1", "Store 2"]);
    assert_eq!(flagship.children[0].level, Some(1));
}

#[test]
fn matrix_totals_can_be_switched_off_per_level() {
    let env = env();
    let totals = |per_level: &str, disabled: &str| {
        let mut page = page();
        let matrix = page.visuals.iter_mut().find(|v| v.name == "matrix");
        matrix.unwrap().objects = json!({"subTotals": [
            {"properties": {per_level: {"expr": {"Literal": {"Value": "true"}}}}},
            {"properties": {"levelSubtotalEnabled": {"expr": {"Literal": {"Value": "false"}}}},
             "selector": {"metadata": disabled}}
        ]});
        let dv = query(&env, &report(page), "matrix", &InteractionState::new());
        let m = dv.matrix.unwrap();
        (m.row_total, m.columns.iter().any(|c| c.is_total))
    };

    assert_eq!(totals("perRowLevel", "Stores.Format"), (false, true));
    assert_eq!(totals("perRowLevel", "Stores.Store Name"), (true, true));
    assert_eq!(totals("perColumnLevel", "Orders.Payment"), (true, false));
}

#[test]
fn a_matrix_group_with_a_value_stays_when_its_details_are_blank() {
    let mut model = query_support::model();
    model.tables[0].measures.push(pbi_model::Measure::new(
        "Group Only",
        "IF(ISINSCOPE(Stores[Store Name]), BLANK(), 7)",
    ));
    let env = query_support::env_with(model, Vec::new());
    let mut page = page();
    page.visuals = vec![visual(
        "groups",
        "pivotTable",
        vec![
            projection("Rows", col("Stores", "Format")),
            projection("Rows", col("Stores", "Store Name")),
            projection("Values", measure("Group Only")),
        ],
    )];

    let dv = query(&env, &report(page), "groups", &InteractionState::new());

    let rows = dv.matrix.unwrap().rows.children;
    let shown: Vec<(&str, usize)> = rows
        .iter()
        .map(|n| {
            let name = n.value.as_ref().unwrap().formatted.as_str();
            (name, n.children.len())
        })
        .collect();
    assert_eq!(
        shown,
        [
            ("(Blank)", 0),
            ("Flagship", 0),
            ("Outlet", 0),
            ("Pop-up", 0)
        ]
    );
}

#[test]
fn matrix_levels_follow_the_sort_by_column() {
    let env = env();
    let mut page = page();
    let mut by_size = visual(
        "by_size",
        "pivotTable",
        vec![
            projection("Rows", col("Stores", "Size")),
            projection("Values", measure("Store Count")),
        ],
    );
    page.visuals.push(by_size.clone());
    by_size.name = "by_size_desc".into();
    by_size.sort = vec![SortItem {
        field: col("Stores", "Size"),
        direction: SortDirection::Descending,
    }];
    page.visuals.push(by_size);
    page.visuals.push(visual(
        "size_columns",
        "pivotTable",
        vec![
            projection("Rows", col("Stores", "Format")),
            projection("Columns", col("Stores", "Size")),
            projection("Values", measure("Store Count")),
        ],
    ));
    let report = report(page);
    let none = InteractionState::new();
    let rows = |name: &str| -> Vec<String> {
        let dv = query(&env, &report, name, &none);
        dv.matrix
            .unwrap()
            .rows
            .children
            .iter()
            .map(|n| n.value.as_ref().unwrap().formatted.clone())
            .collect()
    };
    // `Size` is sorted by `Size Order`, not alphabetically.
    assert_eq!(rows("by_size"), ["Small", "Medium", "Large"]);
    assert_eq!(rows("by_size_desc"), ["Large", "Medium", "Small"]);
    let dv = query(&env, &report, "size_columns", &none);
    let m = dv.matrix.unwrap();
    let headers: Vec<String> = m
        .columns
        .iter()
        .map(|c| c.path.iter().map(|p| p.formatted.clone()).collect())
        .collect();
    assert_eq!(headers, ["Small", "Medium", "Large", ""]);
    // Store Count per size in the grand total row: 2 small, 1 medium, 2 large.
    let cells: Vec<&str> = m.rows.cells.iter().map(|c| c.formatted.as_str()).collect();
    assert_eq!(cells, ["2", "1", "2", "5"]);
}

#[test]
fn failing_measures_report_their_dax() {
    let env = env();
    let mut page = page();
    page.visuals.push(card("broken", "Broken"));
    page.visuals.push(card("missing", "Nope"));
    let report = report(page);
    let err = try_query(&env, &report, "broken", &InteractionState::new()).unwrap_err();
    assert_eq!(err.dax.as_deref(), Some("NOSUCHFUNCTION(Stores[Staff])"));
    assert_eq!(err.field.as_deref(), Some("Broken"));
    assert!(err.display().starts_with("⚠ Broken: "));
    let err = try_query(&env, &report, "missing", &InteractionState::new()).unwrap_err();
    assert!(err.message.contains("Nope"), "{err:?}");
    // query_page returns every visual, failures included.
    let page = &report.pages[0];
    let results = env.query_page(
        &report,
        page,
        &InteractionState::new(),
        &QueryLimits::default(),
    );
    assert_eq!(results.len(), page.visuals.len());
    assert_eq!(results.iter().filter(|(_, r)| r.is_err()).count(), 2);
}

#[test]
fn report_page_and_visual_filters_with_warnings() {
    let env = env();
    let mut page = page();
    let this_month = pbi_render::query::relative::RelativeDateSpec {
        anchor: pbi_render::query::relative::RelativeAnchor::This,
        period: pbi_render::query::relative::RelativePeriod::Months,
        ..Default::default()
    };
    page.filters = vec![Filter {
        name: "pf".into(),
        kind: FilterKind::RelativeDate,
        field: Some(col("Stores", "Opened")),
        condition: Some(this_month.condition(&col("Stores", "Opened"))),
        ..Filter::default()
    }];
    let mut report = report(page);
    report.filters = vec![Filter {
        name: "rf".into(),
        kind: FilterKind::Categorical,
        condition: Some(Condition::In {
            exprs: vec![col("Stores", "Format")],
            values: vec![
                vec![Literal::text("Flagship")],
                vec![Literal::text("Pop-up")],
            ],
        }),
        is_hidden_in_view_mode: true,
        ..Filter::default()
    }];
    let dv = query(&env, &report, "total", &InteractionState::new());
    assert_eq!(single(&dv), "3");
    assert_eq!(dv.warnings.len(), 1, "{:?}", dv.warnings);
    assert!(dv.warnings[0].not_applied);
    assert_eq!(dv.warnings[0].source.as_deref(), Some("pf"));
    assert_eq!(
        single(&query(&env, &report, "sessions", &InteractionState::new())),
        "2"
    );
    // With a current date the relative page filter applies: only store 2
    // opened in February 2026.
    let now = chrono::NaiveDate::from_ymd_opt(2026, 2, 15)
        .and_then(|d| d.and_hms_opt(9, 30, 0))
        .unwrap();
    let dated = env.clone().with_now(now);
    let dv = query(&dated, &report, "total", &InteractionState::new());
    assert_eq!(single(&dv), "1");
    assert!(dv.warnings.is_empty(), "{:?}", dv.warnings);
}

#[test]
fn visual_measure_filters_and_top_n() {
    let env = env();
    let mut page = page();
    let bar = page.visuals.iter_mut().find(|v| v.name == "bar").unwrap();
    bar.filters = vec![Filter {
        name: "vf".into(),
        kind: FilterKind::Advanced,
        condition: Some(Condition::Comparison {
            kind: ComparisonKind::GreaterThanOrEqual,
            left: measure("Order Count"),
            right: lit("2L"),
        }),
        ..Filter::default()
    }];
    let table = page.visuals.iter_mut().find(|v| v.name == "table").unwrap();
    let top = serde_json::json!({
        "name": "top",
        "type": "TopN",
        "filter": {
            "Version": 2,
            "From": [
                {"Name": "subquery", "Expression": {"Subquery": {"Query": {
                    "Version": 2,
                    "From": [{"Name": "a", "Entity": "Stores", "Type": 0}],
                    "Select": [{"Column": {"Expression": {"SourceRef": {"Source": "a"}}, "Property": "Store Name"}}],
                    "OrderBy": [{"Direction": 2, "Expression": {"Measure": {"Expression": {"SourceRef": {"Source": "a"}}, "Property": "Staff Sum"}}}],
                    "Top": 2
                }}}, "Type": 2},
                {"Name": "a", "Entity": "Stores", "Type": 0}
            ],
            "Where": [{"Condition": {"In": {
                "Expressions": [{"Column": {"Expression": {"SourceRef": {"Source": "a"}}, "Property": "Store Name"}}],
                "Table": {"SourceRef": {"Source": "subquery"}}
            }}}]
        }
    });
    table.filters = vec![Filter {
        name: "top".into(),
        kind: FilterKind::TopN,
        condition: Some(Condition::Unknown(serde_json::Value::Null)),
        raw: top,
        ..Filter::default()
    }];
    let report = report(page);
    let bar = query(&env, &report, "bar", &InteractionState::new());
    assert_eq!(categories(&bar), ["Store 1"]);
    let table = query(&env, &report, "table", &InteractionState::new());
    let names: Vec<&str> = table
        .table
        .as_ref()
        .unwrap()
        .rows
        .iter()
        .map(|r| r[0].formatted.as_str())
        .collect();
    assert_eq!(names, ["Store 4", "Store 3"]);
    assert!(table.warnings.is_empty(), "{:?}", table.warnings);
}

#[test]
fn dataviews_serialize_for_the_app() {
    let env = env();
    let report = report(page());
    let dv = query(&env, &report, "bar", &InteractionState::new());
    let json = serde_json::to_value(&dv).unwrap();
    assert_eq!(json["kind"], "categorical");
    assert_eq!(
        json["categorical"]["categories"][0]["values"][0]["raw"],
        "Store 1"
    );
    assert_eq!(json["categorical"]["values"][0]["values"][0]["raw"], 2);
    assert_eq!(json["metadata"][1]["queryRef"], "Stores.Order Count");
}

#[test]
fn allselected_sees_the_visual_filter_context() {
    let env = env();
    let mut page = page();
    page.visuals.push(visual(
        "share",
        "columnChart",
        vec![
            projection("Category", col("Stores", "Format")),
            projection("Y", measure("Share")),
        ],
    ));
    let report = report(page);
    let mut state = InteractionState::new();
    state.select("format", SlicerSelection::excluding(["Pop-up"]));
    let dv = query(&env, &report, "share", &state);
    // 4 selected stores: Flagship 2 → 50%, Outlet 1 and (Blank) 1 → 25%.
    assert_eq!(categories(&dv), ["Flagship", "(Blank)", "Outlet"]);
    assert_eq!(values(&dv, 0), ["50.0%", "25.0%", "25.0%"]);
}

#[test]
fn table_columns_summarized_through_their_query_ref() {
    let env = env();
    let mut page = page();
    let mut staff = projection("Values", col("Stores", "Staff"));
    staff.query_ref = "Sum(Stores.Staff)".into();
    staff.native_query_ref = Some("Staff".into());
    page.visuals.push(visual(
        "plain",
        "tableEx",
        vec![projection("Values", col("Stores", "Store Name")), staff],
    ));
    let report = report(page);
    let dv = query(&env, &report, "plain", &InteractionState::new());
    assert!(dv.metadata[1].is_measure);
    assert_eq!(
        dv.metadata[1].expression.as_deref(),
        Some("SUM(Stores[Staff])")
    );
    let t = dv.table.unwrap();
    assert_eq!(t.rows.len(), 4);
    assert_eq!(t.totals.unwrap()[1].formatted, "100");
}

#[test]
fn scatter_gauge_treemap_and_waterfall_query_their_roles() {
    use pbi_render::visuals::charts::{ChartData, waterfall};
    let env = env();
    let page = Page {
        name: "p1".into(),
        visuals: vec![
            visual(
                "waterfall",
                "waterfallChart",
                vec![
                    projection("Category", col("Stores", "Format")),
                    projection("Breakdown", col("Orders", "Payment")),
                    projection("Y", measure("Order Count")),
                ],
            ),
            visual(
                "scatter",
                "scatterChart",
                vec![
                    projection("Category", col("Stores", "Store Name")),
                    projection("Series", col("Stores", "Format")),
                    projection("X", measure("Staff Sum")),
                    projection("Y", measure("Order Count")),
                    projection("Size", measure("Store Count")),
                ],
            ),
            visual(
                "gauge",
                "gauge",
                vec![
                    projection("Y", measure("Order Count")),
                    projection("MaxValue", measure("Store Count")),
                    projection("TargetValue", measure("Staff Sum")),
                ],
            ),
            visual(
                "treemap",
                "treemap",
                vec![
                    projection("Group", col("Stores", "Format")),
                    projection("Details", col("Stores", "Store Name")),
                    projection("Values", measure("Order Count")),
                ],
            ),
        ],
        ..Page::default()
    };
    let report = report(page);
    let none = InteractionState::new();

    // Waterfall: Breakdown is the series field; categories ascending (the
    // service's default for waterfalls), not by value.
    let wf = query(&env, &report, "waterfall", &none);
    let cat = wf.categorical.as_ref().unwrap();
    let breakdown = &wf.metadata[cat.series_meta_idx.unwrap()];
    assert_eq!(breakdown.roles, ["Breakdown"]);
    assert!(!breakdown.is_measure);
    let cats = categories(&wf);
    assert_eq!(cats, ["(Blank)", "Flagship", "Outlet", "Pop-up"]);
    let series: Vec<&str> = cat
        .values
        .iter()
        .map(|v| v.series.as_ref().unwrap().formatted.as_str())
        .collect();
    assert_eq!(series, ["Card", "Cash"]);
    let steps = waterfall::steps(&ChartData::from_dataview(&wf), 5);
    assert_eq!(steps[0].label, "(Blank)");
    assert_eq!(steps.last().unwrap().label, "Pop-up");

    // Scatter: X, Y and Size per legend value, categories ascending.
    let sc = query(&env, &report, "scatter", &none);
    let cat = sc.categorical.as_ref().unwrap();
    assert!(cat.series_meta_idx.is_some());
    let roles: Vec<&str> = cat
        .values
        .iter()
        .map(|v| sc.metadata[v.meta_idx].roles[0].as_str())
        .collect();
    assert_eq!(roles.len() % 3, 0);
    for chunk in roles.chunks(3) {
        assert_eq!(chunk, ["X", "Y", "Size"]);
    }
    let names = categories(&sc);
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted);

    // Gauge: one row, one cell per role.
    let gauge = query(&env, &report, "gauge", &none);
    assert_eq!(gauge.kind, DataViewKind::Categorical);
    assert_eq!(values(&gauge, 0), ["5"]);
    assert_eq!(values(&gauge, 1), ["5"]);
    assert_eq!(values(&gauge, 2), ["100"]);

    // Treemap: Group × Details rows, by value descending.
    let tm = query(&env, &report, "treemap", &none);
    let cat = tm.categorical.as_ref().unwrap();
    assert_eq!(cat.categories.len(), 2);
    let v: Vec<i64> = cat.values[0]
        .values
        .iter()
        .map(|c| c.raw.as_i64().unwrap_or(0))
        .collect();
    assert!(v.windows(2).all(|w| w[0] >= w[1]), "{v:?}");
    assert_eq!(v.iter().sum::<i64>(), 5);
}

fn export_report() -> Report {
    let stores = visual(
        "stores",
        "clusteredColumnChart",
        vec![
            projection("Category", col("Stores", "Region")),
            projection("Y", measure("Store Count")),
        ],
    );
    let orders = visual(
        "orders",
        "clusteredColumnChart",
        vec![
            projection("Category", col("Stores", "Region")),
            projection("Y", measure("Order Count")),
        ],
    );
    report(Page {
        name: "p".into(),
        visuals: vec![stores, orders],
        visual_interactions: vec![VisualInteraction {
            source: "orders".into(),
            target: "stores".into(),
            kind: InteractionKind::DataFilter,
        }],
        ..Page::default()
    })
}

fn texts(rows: &[Vec<pbi_render::dataview::CellValue>]) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = rows
        .iter()
        .map(|r| r.iter().map(|c| c.formatted.clone()).collect())
        .collect();
    out.sort();
    out
}

#[test]
fn export_summarized_and_underlying_data() {
    let env = env();
    let report = export_report();
    let page = &report.pages[0];
    let limits = QueryLimits::default();
    let state = InteractionState::new();
    let stores = page.visual("stores").unwrap();

    let summary = env
        .summarized_data(&report, page, stores, &state, &limits)
        .unwrap();
    assert_eq!(summary.headers, ["Region", "Store Count"]);
    assert_eq!(
        texts(&summary.rows),
        [["Central", "3"], ["East", "1"], ["West", "1"]]
    );
    assert!(!summary.truncated);

    let rows = env
        .underlying_data(&report, page, stores, &state, &limits)
        .unwrap();
    assert_eq!(rows.headers[0], "Region");
    assert!(
        rows.headers.iter().any(|h| h == "Store Name"),
        "{:?}",
        rows.headers
    );
    assert_eq!(rows.headers.iter().filter(|h| *h == "Region").count(), 1);
    assert_eq!(rows.rows.len(), 5);

    // A selected data point that filters the visual narrows its rows.
    let mut selected = InteractionState::new();
    selected.selected_points = Some(PointSelection::point(
        "orders",
        vec![(col("Stores", "Region"), Value::string("Central"))],
    ));
    let rows = env
        .underlying_data(&report, page, stores, &selected, &limits)
        .unwrap();
    assert_eq!(rows.rows.len(), 3, "{:?}", texts(&rows.rows));

    // Order rows read the store's region through the relationship.
    let orders = page.visual("orders").unwrap();
    let rows = env
        .underlying_data(&report, page, orders, &state, &limits)
        .unwrap();
    assert_eq!(rows.headers, ["Region", "StoreKey", "Payment"]);
    let mut regions: Vec<String> = rows.rows.iter().map(|r| r[0].formatted.clone()).collect();
    regions.sort();
    assert_eq!(regions, ["", "Central", "East", "East", "West"]);

    // Capped at the row limit.
    let one = QueryLimits {
        max_rows: 2,
        ..QueryLimits::default()
    };
    let rows = env
        .underlying_data(&report, page, orders, &state, &one)
        .unwrap();
    assert_eq!(rows.rows.len(), 2);
    assert!(rows.truncated);
}

#[test]
fn page_query_matches_individual_visuals_with_shared_page_filter_base() {
    let env = env();
    let mut page = page();
    page.filters.push(Filter {
        name: "CentralOnly".into(),
        kind: FilterKind::Categorical,
        field: Some(col("Stores", "Region")),
        condition: Some(Condition::In {
            exprs: vec![col("Stores", "Region")],
            values: vec![vec![Literal::text("Central")]],
        }),
        ..Filter::default()
    });
    let report = Report {
        filters: vec![Filter {
            name: "FlagshipReport".into(),
            kind: FilterKind::Categorical,
            field: Some(col("Stores", "Format")),
            condition: Some(Condition::In {
                exprs: vec![col("Stores", "Format")],
                values: vec![vec![Literal::text("Flagship")]],
            }),
            ..Filter::default()
        }],
        pages: vec![page.clone()],
        ..Report::default()
    };
    let state = InteractionState::new();
    let limits = QueryLimits::default();

    let page_results = env.query_page(&report, &page, &state, &limits);
    assert_eq!(page_results.len(), page.visuals.len());
    for ((name, res), visual) in page_results.iter().zip(&page.visuals) {
        assert_eq!(name, &visual.name);
        let single = env.query_visual(&report, &page, visual, &state, &limits);
        assert_eq!(res, &single, "mismatch for visual {name}");
    }
}
