//! query_visual / query_page on an in-memory miniature of the
//! Acme-style store model: role mapping per visual type, slicers, interactions,
//! sorting, totals, matrices, errors and warnings (no fixture files).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod query_support;

use arrow::array::ArrayRef;
use arrow::record_batch::RecordBatch;
use pbi_model::{
    Column, Condition, DataType, FieldExpr, Filter, FilterKind, Measure, Page, PropValue, Report,
    SortDirection, SortItem, Table, Visual,
};
use pbi_render::dataview::DataView;
use pbi_render::query::{InteractionState, QueryEnv, QueryLimits, VisualQueryError};
use pretty_assertions::assert_eq;
use query_support::{col, env, env_with, measure, model, projection};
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

fn categories(dv: &DataView) -> Vec<String> {
    dv.categorical.as_ref().unwrap().categories[0]
        .values
        .iter()
        .map(|c| c.formatted.clone())
        .collect()
}

fn known(dv: &DataView) -> Vec<String> {
    let all = categories(dv).into_iter();
    all.filter(|c| !c.is_empty() && c != "(Blank)").collect()
}

fn series(dv: &DataView) -> Vec<String> {
    let values = &dv.categorical.as_ref().unwrap().values;
    let named = values.iter().filter_map(|v| v.series.as_ref());
    named
        .map(|s| s.formatted.clone())
        .filter(|s| s != "(Blank)")
        .collect()
}

fn staff_chart(visual_type: &str) -> Visual {
    let mut chart = visual(
        "chart",
        visual_type,
        vec![
            projection("Category", col("Stores", "Staff")),
            projection("Y", measure("Order Count")),
        ],
    );
    chart.sort = vec![SortItem {
        field: measure("Order Count"),
        direction: SortDirection::Descending,
    }];
    chart
}

fn query_alone(chart: Visual) -> DataView {
    let report = report(Page {
        name: "p".into(),
        visuals: vec![chart],
        ..Page::default()
    });
    query(&env(), &report, "chart", &InteractionState::new())
}

#[test]
fn a_chart_on_a_number_axis_keeps_the_order_of_the_axis() {
    let by_number = ["10", "20", "30", "40"];
    for kind in ["lineChart", "areaChart", "clusteredColumnChart"] {
        assert_eq!(known(&query_alone(staff_chart(kind))), by_number, "{kind}");
    }

    let mut unsorted = staff_chart("clusteredBarChart");
    unsorted
        .extra
        .insert("isDefaultSort".into(), PropValue::Json(json!(true)));
    assert_eq!(known(&query_alone(unsorted)), by_number);
}

#[test]
fn a_categorical_axis_and_horizontal_bars_keep_the_chosen_sort_on_a_number() {
    let mut named = staff_chart("clusteredColumnChart");
    named.objects = json!({"categoryAxis": [{"properties": {
        "axisType": {"expr": {"Literal": {"Value": "'Categorical'"}}}
    }}]});

    for chart in [named, staff_chart("clusteredBarChart")] {
        assert_eq!(known(&query_alone(chart))[3], "20");
    }
}

#[test]
fn a_legend_follows_the_sort_by_column_of_its_field() {
    let chart = visual(
        "chart",
        "stackedColumnChart",
        vec![
            projection("Category", col("Stores", "Region")),
            projection("Series", col("Stores", "Size")),
            projection("Y", measure("Store Count")),
        ],
    );

    assert_eq!(series(&query_alone(chart)), ["Small", "Medium", "Large"]);
}

#[test]
fn a_chart_with_a_legend_leaves_out_categories_without_a_value() {
    let chart = visual(
        "chart",
        "stackedColumnChart",
        vec![
            projection("Category", col("Stores", "Store Name")),
            projection("Series", col("Stores", "Region")),
            projection("Y", measure("Staff Sum")),
        ],
    );

    let mut shown = known(&query_alone(chart));
    shown.sort_unstable();
    assert_eq!(shown, ["Store 1", "Store 2", "Store 3", "Store 4"]);
}

#[test]
fn a_series_with_only_a_tooltip_value_is_not_in_the_legend() {
    for kind in ["stackedColumnChart", "lineStackedColumnComboChart"] {
        let chart = visual(
            "chart",
            kind,
            vec![
                projection("Category", col("Stores", "Region")),
                projection("Series", col("Stores", "Store Name")),
                projection("Y", measure("Staff Sum")),
                projection("Tooltips", measure("Order Count")),
            ],
        );

        let mut shown = series(&query_alone(chart));

        shown.sort_unstable();
        shown.dedup();
        assert_eq!(
            shown,
            ["Store 1", "Store 2", "Store 3", "Store 4"],
            "{kind}"
        );
    }
}

fn numbers() -> QueryEnv {
    let mut model = model();
    let mut table = Table::new("Numbers");
    table.columns.push(Column::data("N", DataType::Int64));
    table.columns.push(Column::data("Group", DataType::Int64));
    for (name, dax) in [
        ("One", "1"),
        ("Max", "MAX(Numbers[N])"),
        ("Five", "IF(MAX(Numbers[N]) = 2, 5)"),
        (
            "Total Only",
            "IF(NOT ISINSCOPE(Numbers[N]), COUNTROWS(Numbers))",
        ),
        (
            "Bits",
            "IF(ISINSCOPE(Numbers[N]), IF(MAX(Numbers[N]) <= 4, MAX(Numbers[N])), \
             SUMX(VALUES(Numbers[N]), POWER(2, Numbers[N])))",
        ),
    ] {
        let mut measure = Measure::new(name, dax);
        measure.format_string = Some("0".into());
        table.measures.push(measure);
    }
    model.tables.push(table);
    let ints = |of: fn(i64) -> i64| -> ArrayRef {
        Arc::new(arrow::array::Int64Array::from_iter_values((1..=12).map(of)))
    };
    let data =
        RecordBatch::try_from_iter([("N", ints(|n| n)), ("Group", ints(|n| (n + 2) / 3))]).unwrap();
    env_with(model, vec![("Numbers".to_owned(), data)])
}

fn number_measure(name: &str) -> FieldExpr {
    FieldExpr::measure("Numbers", name)
}

fn filtered(mut visual: Visual, condition: Option<Condition>) -> DataView {
    visual.filters = (condition.into_iter())
        .map(|condition| Filter {
            name: "f".into(),
            kind: FilterKind::Advanced,
            condition: Some(condition),
            ..Filter::default()
        })
        .collect();
    let name = visual.name.clone();
    let report = report(Page {
        name: "p".into(),
        visuals: vec![visual],
        ..Page::default()
    });
    query(&numbers(), &report, &name, &InteractionState::new())
}

#[test]
fn a_category_with_only_a_tooltip_value_is_not_drawn() {
    for (kind, role) in [("columnChart", "Y"), ("pieChart", "Y"), ("lineChart", "Y")] {
        let chart = visual(
            "chart",
            kind,
            vec![
                projection("Category", col("Numbers", "N")),
                projection(role, number_measure("Bits")),
                projection("Tooltips", number_measure("One")),
            ],
        );

        let categories = filtered(chart, None).categorical.unwrap().categories;

        let shown: Vec<&str> = (categories[0].values.iter())
            .map(|c| c.formatted.as_str())
            .collect();
        assert_eq!(shown, ["1", "2", "3", "4"], "{kind}");
    }
}
