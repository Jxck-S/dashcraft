//! What slicers select and filter, queried on a synthetic model
//! (`cf_support`): saved choices on other columns, rows of several fields,
//! dates that count from the data, and the days a date picker names.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod cf_support;

use cf_support::*;
use pbi_engine::Value;
use pbi_model::{ComparisonKind, Condition, FieldExpr, Literal, Visual};
use pbi_render::dataview::{CellValue, DataView, SlicerData};
use pbi_render::query::relative::{
    RelativeAnchor, RelativeDateSpec, RelativePeriod, counted_like, data_anchor, from_now,
};
use pbi_render::query::{InteractionState, QueryEnv, QueryLimits, SlicerSelection};
use pretty_assertions::assert_eq;
use serde_json::{Value as Json, json};

const PLACE: (f64, f64, f64, f64) = (0.0, 0.0, 600.0, 300.0);

fn setting(object: &str, name: &str, value: &str) -> Json {
    json!({ object: [{"properties": {name: prop(value)}}] })
}

fn formatted(cells: &[CellValue]) -> Vec<&str> {
    cells.iter().map(|c| c.formatted.as_str()).collect()
}

fn slicer(fields: &[&str], mode: &str) -> Visual {
    let fields = fields.iter().map(|name| ("Values", col(name))).collect();
    visual("s", "slicer", PLACE, fields, setting("data", "mode", mode))
}

/// The data of the first of `visuals` with `selection` on slicer `s`.
fn queried(env: &QueryEnv, visuals: Vec<Visual>, selection: SlicerSelection) -> DataView {
    let p = page("p", visuals);
    let mut state = InteractionState::new();
    state.select("s", selection);
    env.query_visual(
        &report(&p),
        &p,
        &p.visuals[0],
        &state,
        &QueryLimits::default(),
    )
    .unwrap()
}

fn by(condition: Condition) -> SlicerSelection {
    SlicerSelection {
        condition: Some(condition),
        ..SlicerSelection::default()
    }
}

fn chosen(fields: &[&str], condition: Condition, mode: &str) -> SlicerData {
    queried(&env(), vec![slicer(fields, mode)], by(condition))
        .slicer
        .unwrap()
}

/// The regions a table shows while slicer `s` on Day keeps `condition`.
fn regions(env: &QueryEnv, condition: Condition) -> Vec<String> {
    let table = visual(
        "t",
        "tableEx",
        PLACE,
        vec![("Values", col("Region"))],
        Json::Null,
    );
    let mode = "'RelativeDatePicker'";
    let dv = queried(env, vec![table, slicer(&["Day"], mode)], by(condition));
    let rows = dv.table.unwrap().rows;
    rows.iter().map(|r| r[0].formatted.clone()).collect()
}

/// The first (function 3) or last (4) date in the data, moved by `days`.
fn date_of_data(function: i64, days: i64) -> Json {
    json!({"DateAdd": {
        "Expression": {"ScopedEval": {
            "Expression": {"Aggregation": {
                "Expression": {"Column": {
                    "Expression": {"SourceRef": {"Entity": "Sales"}}, "Property": "Day"
                }},
                "Function": function
            }},
            "Scope": []
        }},
        "Amount": days, "TimeUnit": 0
    }})
}

#[test]
fn a_slicer_shows_the_choice_that_was_saved_for_another_column() {
    let year = |year: &str| Condition::In {
        exprs: vec![col("Year")],
        values: vec![vec![Literal::new(year)]],
    };
    let region = Condition::In {
        exprs: vec![col("Region")],
        values: vec![vec![Literal::text("North")]],
    };

    let hidden = chosen(&["Region"], year("2025L"), "'Dropdown'");
    let not = Condition::Not(Box::new(year("2025L")));
    let without = chosen(&["Region"], not, "'Dropdown'");
    let outer = chosen(&["Region", "Product"], region, "'Basic'");

    let names = |s: &SlicerData| -> Vec<String> {
        s.values.iter().map(|t| formatted(t).join("/")).collect()
    };
    assert_eq!(names(&hidden), ["North", "South", "West"]);
    assert_eq!((hidden.selected, hidden.inverted), (vec![1, 2, 3], false));
    assert!(without.inverted);
    assert_eq!(names(&outer), ["North"]);
    assert_eq!(outer.selected, [1, 2]);
}

#[test]
fn a_date_picker_shows_the_last_day_its_filter_keeps() {
    let bound = |kind, day: &str| {
        Box::new(Condition::Comparison {
            kind,
            left: col("Day"),
            right: FieldExpr::Literal(Literal::new(format!("datetime'{day}'"))),
        })
    };
    let days = |from, start: &str, to, end: &str, mode: &str| -> Vec<String> {
        let range = Condition::And(bound(from, start), bound(to, end));
        let shown = chosen(&["Day"], range, mode).period;
        shown
            .iter()
            .map(|c| {
                format!("{:?}", c.raw)
                    .chars()
                    .filter(char::is_ascii_digit)
                    .collect()
            })
            .collect()
    };
    use ComparisonKind::{GreaterThan, GreaterThanOrEqual, LessThan, LessThanOrEqual};
    let picker = "'RelativeDatePicker'";
    let (first, after) = ("2026-01-01T00:00:00", "2026-07-02T00:00:00");

    let half_open = days(GreaterThanOrEqual, first, LessThan, after, picker);
    let closed = days(
        GreaterThan,
        "2025-12-31T00:00:00",
        LessThanOrEqual,
        "2026-07-01T00:00:00",
        picker,
    );
    let range = days(GreaterThanOrEqual, first, LessThan, after, "'Between'");

    assert_eq!(half_open.len(), 2);
    assert_eq!(half_open, closed);
    assert!(range.is_empty());
}

#[test]
fn a_choice_of_only_the_first_field_marks_the_rows_below_it() {
    let north = SlicerSelection {
        values: vec![vec![Value::string("North")]],
        ..SlicerSelection::default()
    };

    let dv = queried(
        &env(),
        vec![slicer(&["Region", "Product"], "'Basic'")],
        north,
    );

    assert_eq!(dv.slicer.unwrap().selected, [1, 2]);
}

#[test]
fn a_period_that_counts_from_the_last_date_in_the_data_ignores_today() {
    let now = |day: &str| env().with_now(format!("{day}T09:00:00").parse().unwrap());
    let last_two_months = Condition::Between {
        expr: col("Day"),
        lower: FieldExpr::Unknown(date_of_data(4, -60)),
        upper: FieldExpr::Unknown(date_of_data(4, 0)),
    };

    let then = regions(&now("2026-05-02"), last_two_months.clone());
    let later = regions(&now("2031-01-01"), last_two_months);

    assert_eq!(then, ["East", "North", "South"]);
    assert_eq!(later, then);
}

#[test]
fn a_period_that_counts_from_the_first_date_in_the_data_starts_there() {
    let first_month = Condition::Between {
        expr: col("Day"),
        lower: FieldExpr::Unknown(date_of_data(3, 0)),
        upper: FieldExpr::Unknown(date_of_data(3, 30)),
    };
    let env = env().with_now("2026-05-02T09:00:00".parse().unwrap());

    assert_eq!(regions(&env, first_month), ["North", "West"]);
}

#[test]
fn another_period_still_counts_from_the_same_date_in_the_data() {
    let old = Condition::Between {
        expr: col("Day"),
        lower: FieldExpr::Unknown(date_of_data(4, -60)),
        upper: FieldExpr::Unknown(date_of_data(4, 0)),
    };
    let spec = RelativeDateSpec {
        anchor: RelativeAnchor::Last,
        duration: 1,
        period: RelativePeriod::Days,
        include_today: true,
    };
    let fresh = spec.condition(&col("Day"));

    let counted = counted_like(&fresh, &old);

    assert_eq!(data_anchor(&counted), Some((&col("Day"), true)));
    assert_eq!(
        RelativeDateSpec::from_condition(&from_now(&counted)),
        Some(spec)
    );
    assert_eq!(counted_like(&fresh, &fresh), fresh);
    let env = env().with_now("2031-01-01T09:00:00".parse().unwrap());
    assert_eq!(regions(&env, counted), ["East"]);
}
