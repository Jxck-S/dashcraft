//! Field parameters in visual queries (M11.2): a visual that uses a field
//! parameter queries the fields the parameter selects (slicer selection,
//! nothing selected: every field in the order column's order), in Desktop's
//! `queryState.<role>.fieldParameters` shape and as a plain projection of
//! the parameter's display column.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod query_support;

use std::sync::Arc;

use arrow::array::{ArrayRef, Int64Array, StringArray};
use arrow::record_batch::RecordBatch;
use pbi_model::props::RawObject;
use pbi_model::{
    Column, DataType, Page, Partition, PartitionMode, PartitionSource, PropValue, Report, Table,
    Visual,
};
use pbi_render::dataview::{DataView, DataViewKind};
use pbi_render::query::{InteractionState, QueryEnv, QueryLimits, SlicerSelection};
use pretty_assertions::assert_eq;
use query_support::{col, env_with, measure, model, projection};
use serde_json::json;

/// A field parameter `name` over `(display, field text, order)` rows, in
/// Desktop's shape: display column grouped by `<name> Fields`, sorted by
/// `<name> Order`.
fn parameter(name: &str, rows: &[(&str, &str, i64)]) -> (Table, (String, RecordBatch)) {
    let fields = format!("{name} Fields");
    let order = format!("{name} Order");
    let mut table = Table::new(name);
    let mut display = Column::data(name, DataType::String);
    display.sort_by_column = Some(order.clone());
    let mut details = RawObject::default();
    details
        .properties
        .insert("groupByColumn".into(), format!("'{fields}'").into());
    display.extra.insert(
        "relatedColumnDetails".into(),
        PropValue::Object(Box::new(details)),
    );
    let mut field_col = Column::data(&fields, DataType::String);
    field_col.is_hidden = true;
    field_col.sort_by_column = Some(order.clone());
    let mut order_col = Column::data(&order, DataType::Int64);
    order_col.is_hidden = true;
    table.columns = vec![display, field_col, order_col];
    let body: Vec<String> = rows
        .iter()
        .map(|(d, f, o)| format!("(\"{d}\", NAMEOF({f}), {o})"))
        .collect();
    table.partitions.push(Partition {
        name: name.into(),
        mode: PartitionMode::Import,
        source: PartitionSource::Calculated {
            expression: format!("{{ {} }}", body.join(", ")),
        },
        ..Partition::default()
    });
    let strings = |i: usize| -> ArrayRef {
        Arc::new(StringArray::from(
            rows.iter()
                .map(|r| Some(if i == 0 { r.0 } else { r.1 }))
                .collect::<Vec<_>>(),
        ))
    };
    let batch = RecordBatch::try_from_iter([
        (name.to_owned(), strings(0)),
        (fields, strings(1)),
        (
            order,
            Arc::new(Int64Array::from(
                rows.iter().map(|r| Some(r.2)).collect::<Vec<_>>(),
            )) as ArrayRef,
        ),
    ])
    .unwrap();
    (table, (name.to_owned(), batch))
}

/// The miniature store model plus `Metric` (two measures, rows stored out
/// of order) and `Axis` (two columns and a field not in the model).
fn fp_env() -> QueryEnv {
    let mut m = model();
    let (metric, metric_data) = parameter(
        "Metric",
        &[
            ("Orders", "'Stores'[Order Count]", 1),
            ("Stores", "'Stores'[Store Count]", 0),
        ],
    );
    let (axis, axis_data) = parameter(
        "Axis",
        &[
            ("Region", "'Stores'[Region]", 0),
            ("Format", "Stores[Format]", 1),
            ("Lost", "'Stores'[Nowhere]", 2),
        ],
    );
    m.tables.push(metric);
    m.tables.push(axis);
    env_with(m, vec![metric_data, axis_data])
}

fn visual(name: &str, visual_type: &str, projections: Vec<pbi_model::Projection>) -> Visual {
    Visual {
        name: name.into(),
        visual_type: visual_type.into(),
        projections,
        ..Visual::default()
    }
}

/// `visual`'s `role` takes its projections `index..index + length` from
/// `Metric`, as Desktop saves it.
fn use_metric(visual: &mut Visual, role: &str, index: u64, length: u64) {
    visual.extra.insert(
        format!("queryState.{role}.fieldParameters"),
        PropValue::Json(json!([{
            "parameterExpr": {"Column": {"Expression": {"SourceRef": {"Entity": "Metric"}},
                                         "Property": "Metric"}},
            "index": index, "length": length
        }])),
    );
}

/// `Metric`'s fields as Desktop resolves them when saving with nothing
/// selected.
fn metric_fields(role: &str) -> Vec<pbi_model::Projection> {
    let mut stores = projection(role, measure("Store Count"));
    stores.display_name = Some("Stores".into());
    let mut orders = projection(role, measure("Order Count"));
    orders.display_name = Some("Orders".into());
    vec![stores, orders]
}

/// A column chart by region whose `Y` comes from `Metric`, as Desktop saves
/// it: the field resolved at save time plus a `fieldParameters` entry.
fn desktop_chart() -> Visual {
    let mut y = projection("Y", measure("Order Count"));
    y.display_name = Some("Orders".into());
    let mut chart = visual(
        "chart",
        "clusteredColumnChart",
        vec![projection("Category", col("Stores", "Region")), y],
    );
    use_metric(&mut chart, "Y", 0, 1);
    chart
}

fn report() -> Report {
    Report {
        name: "r".into(),
        pages: vec![Page {
            name: "p".into(),
            visuals: vec![
                visual(
                    "metric",
                    "slicer",
                    vec![projection("Values", col("Metric", "Metric"))],
                ),
                visual(
                    "axis",
                    "slicer",
                    vec![projection("Values", col("Axis", "Axis"))],
                ),
                desktop_chart(),
                visual(
                    "table",
                    "tableEx",
                    vec![
                        projection("Values", col("Stores", "Region")),
                        projection("Values", col("Metric", "Metric")),
                    ],
                ),
                visual(
                    "by",
                    "clusteredBarChart",
                    vec![
                        projection("Category", col("Axis", "Axis")),
                        projection("Y", measure("Store Count")),
                    ],
                ),
            ],
            ..Page::default()
        }],
        ..Report::default()
    }
}

fn query(env: &QueryEnv, report: &Report, name: &str, state: &InteractionState) -> DataView {
    let page = &report.pages[0];
    env.query_visual(
        report,
        page,
        page.visual(name).unwrap(),
        state,
        &QueryLimits::default(),
    )
    .unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

fn categories(dv: &DataView) -> Vec<String> {
    dv.categorical.as_ref().unwrap().categories[0]
        .values
        .iter()
        .map(|c| c.formatted.clone())
        .collect()
}

/// `(display name, formatted values)` of each value column.
fn series(dv: &DataView) -> Vec<(String, Vec<String>)> {
    dv.categorical
        .as_ref()
        .unwrap()
        .values
        .iter()
        .map(|v| {
            (
                dv.meta(v.meta_idx).unwrap().display_name.clone(),
                v.values.iter().map(|c| c.formatted.clone()).collect(),
            )
        })
        .collect()
}

fn select(slicer: &str, values: &[&str]) -> InteractionState {
    let mut state = InteractionState::new();
    state.select(slicer, SlicerSelection::values(values.iter().copied()));
    state
}

#[test]
fn a_desktop_field_parameter_switches_the_charts_measure() {
    let env = fp_env();
    let report = report();
    let none = InteractionState::new();

    // The slicer lists the parameter in its order.
    let slicer = query(&env, &report, "metric", &none);
    assert_eq!(categories(&slicer), ["Stores", "Orders"]);

    // Nothing selected: every field, in order, labelled with display names.
    let all = query(&env, &report, "chart", &none);
    let regions = categories(&all);
    let at = |r: &str| regions.iter().position(|c| c == r).unwrap();
    let both = series(&all);
    assert_eq!(
        both.iter().map(|s| s.0.as_str()).collect::<Vec<_>>(),
        ["Stores", "Orders"]
    );
    assert_eq!(both[0].1[at("Central")], "3");
    assert_eq!(both[1].1[at("East")], "2");

    let orders = query(&env, &report, "chart", &select("metric", &["Orders"]));
    let s = series(&orders);
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].0, "Orders");
    let regions = categories(&orders);
    let at = |r: &str| regions.iter().position(|c| c == r).unwrap();
    assert_eq!(s[0].1[at("East")], "2");
    assert_eq!(s[0].1[at("West")], "1");
    let meta = orders.meta(orders.categorical.as_ref().unwrap().values[0].meta_idx);
    assert_eq!(meta.unwrap().source.source_name, "Stores[Order Count]");

    let stores = query(&env, &report, "chart", &select("metric", &["Stores"]));
    let s = series(&stores);
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].0, "Stores");
    let regions = categories(&stores);
    let at = |r: &str| regions.iter().position(|c| c == r).unwrap();
    assert_eq!(s[0].1[at("Central")], "3");
    assert_eq!(s[0].1[at("East")], "1");
}

#[test]
fn a_projection_of_the_display_column_expands_to_its_fields() {
    let env = fp_env();
    let report = report();
    let dv = query(&env, &report, "table", &InteractionState::new());
    assert_eq!(dv.kind, DataViewKind::Table);
    let names: Vec<String> = dv.metadata.iter().map(|m| m.display_name.clone()).collect();
    assert_eq!(names, ["Region", "Stores", "Orders"]);
    let dv = query(&env, &report, "table", &select("metric", &["Orders"]));
    let names: Vec<String> = dv.metadata.iter().map(|m| m.display_name.clone()).collect();
    assert_eq!(names, ["Region", "Orders"]);
}

#[test]
fn a_category_parameter_switches_columns_and_skips_unknown_fields() {
    let env = fp_env();
    let report = report();
    let format = query(&env, &report, "by", &select("axis", &["Format"]));
    let cats = categories(&format);
    for c in ["Flagship", "Outlet", "Pop-up"] {
        assert!(cats.contains(&c.to_owned()), "{cats:?}");
    }
    assert!(!cats.contains(&"East".to_owned()), "{cats:?}");
    assert_eq!(format.metadata[0].display_name, "Format");

    let region = query(&env, &report, "by", &select("axis", &["Region"]));
    assert!(categories(&region).contains(&"East".to_owned()));

    // A field that is not in the model is skipped with a warning.
    let lost = query(&env, &report, "by", &select("axis", &["Region", "Lost"]));
    assert!(categories(&lost).contains(&"East".to_owned()));
    assert!(
        lost.warnings
            .iter()
            .any(|w| w.message.contains("'Stores'[Nowhere]")),
        "{:?}",
        lost.warnings
    );
}

#[test]
fn summarized_export_data_uses_the_selected_fields() {
    let env = fp_env();
    let report = report();
    let page = &report.pages[0];
    let chart = page.visual("chart").unwrap();
    let state = select("metric", &["Stores"]);
    let data = env
        .summarized_data(&report, page, chart, &state, &QueryLimits::default())
        .unwrap();
    assert_eq!(data.headers, ["Region", "Stores"]);
}

fn export_headers(
    env: &QueryEnv,
    report: &Report,
    visual: &Visual,
    metric: &[&str],
) -> Vec<String> {
    let page = &report.pages[0];
    env.summarized_data(
        report,
        page,
        visual,
        &select("metric", metric),
        &QueryLimits::default(),
    )
    .unwrap()
    .headers
}

#[test]
fn export_expands_a_desktop_field_parameter_once() {
    let env = fp_env();
    let report = report();

    // Values = [Region, Metric's two fields, Staff Sum]: the fields after
    // the parameter keep their place whatever is selected.
    let mut values = vec![projection("Values", col("Stores", "Region"))];
    values.extend(metric_fields("Values"));
    values.push(projection("Values", measure("Staff Sum")));
    let mut table = visual("fpTable", "tableEx", values);
    use_metric(&mut table, "Values", 1, 2);
    assert_eq!(
        export_headers(&env, &report, &table, &["Orders"]),
        ["Region", "Orders", "Staff Sum"]
    );
    assert_eq!(
        export_headers(&env, &report, &table, &[]),
        ["Region", "Stores", "Orders", "Staff Sum"]
    );

    // A matrix whose Values start with the parameter: the data table puts
    // Rows first, and Region stays.
    let mut matrix_fields = vec![projection("Rows", col("Stores", "Region"))];
    matrix_fields.extend(metric_fields("Values"));
    let mut matrix = visual("fpMatrix", "pivotTable", matrix_fields);
    use_metric(&mut matrix, "Values", 0, 2);
    assert_eq!(
        export_headers(&env, &report, &matrix, &["Stores"]),
        ["Region", "Stores"]
    );
    assert_eq!(
        export_headers(&env, &report, &matrix, &[]),
        ["Region", "Stores", "Orders"]
    );
}

#[test]
fn a_field_parameter_entry_out_of_range_is_ignored_with_a_warning() {
    let env = fp_env();
    let mut report = report();
    let chart = report.pages[0]
        .visuals
        .iter_mut()
        .find(|v| v.name == "chart")
        .unwrap();

    // An index past the role's fields (and past usize::MAX with the length):
    // the saved field stays and the entry is reported.
    use_metric(chart, "Y", u64::MAX, 2);
    let dv = query(&env, &report, "chart", &select("metric", &["Stores"]));
    let s = series(&dv);
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].0, "Orders");
    assert!(
        dv.warnings
            .iter()
            .any(|w| w.message.contains("field parameter 'Metric' not applied")),
        "{:?}",
        dv.warnings
    );

    // A length past the role's end is cut to it.
    let chart = report.pages[0]
        .visuals
        .iter_mut()
        .find(|v| v.name == "chart")
        .unwrap();
    use_metric(chart, "Y", 0, u64::MAX);
    let dv = query(&env, &report, "chart", &select("metric", &["Stores"]));
    let s = series(&dv);
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].0, "Stores");
}

#[test]
fn a_saved_choice_marks_its_item_only_when_it_is_on_the_hidden_column() {
    let env = fp_env();
    let marked = |columns: &[(&str, &str)]| {
        let mut report = report();
        let exprs: Vec<_> = columns
            .iter()
            .map(|(name, _)| {
                json!({"Column": {
                    "Expression": {"SourceRef": {"Source": "m"}}, "Property": name
                }})
            })
            .collect();
        let values: Vec<_> = columns
            .iter()
            .map(|(_, value)| json!({"Literal": {"Value": format!("'{value}'")}}))
            .collect();
        report.pages[0].visuals[0].objects = json!({"general": [{"properties": {"filter": {"filter": {
            "Version": 2,
            "From": [{"Name": "m", "Entity": "Metric", "Type": 0}],
            "Where": [{"Condition": {"In": {"Expressions": exprs, "Values": [values]}}}]
        }}}}]});
        let (state, problems) = InteractionState::from_page(&report.pages[0]);
        assert_eq!(problems, Vec::<String>::new());
        let view = query(&env, &report, "metric", &state);
        view.slicer.unwrap().selected
    };

    let shown = marked(&[("Metric", "Orders")]);
    let hidden = marked(&[("Metric Fields", "''Stores''[Order Count]")]);

    assert_eq!(shown, Vec::<usize>::new());
    assert_eq!(hidden, [1]);
}
