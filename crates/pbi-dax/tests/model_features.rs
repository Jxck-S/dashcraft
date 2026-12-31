#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Calculation groups, many-to-many relationships, the effective user and
//! the model's user-defined functions,
//! on small hand-built models. Expected values are derived from the
//! documented semantics (Microsoft Learn "Calculation groups", "Model
//! relationships"; SQLBI on sideways recursion) and spelled out per case.

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;

use common::data::{batch, datetimes, ints, texts};
use pbi_dax::{
    DaxError, Dependency, EvalContext, evaluate_measure, evaluate_scalar, format_value,
    transitive_dependencies,
};
use pbi_engine::{ColumnFilter, Engine, FilterContext, SecurityContext, UserIdentity, Value};
use pbi_model::{
    CalculationGroup, CalculationGroupExpression, CalculationItem, Cardinality, Column, ColumnKind,
    ColumnRef, CrossFilter, DataType, Function, Measure, Model, PropValue, RawObject, Relationship,
    Table,
};
use pretty_assertions::assert_eq;

// ---- calculation groups --------------------------------------------------------

/// A calculation-group table: `Name` (`sourceColumn: Name`) and `Ordinal`.
fn calc_table(name: &str, precedence: i64, items: &[(&str, &str, Option<&str>)]) -> Table {
    let mut t = Table::new(name);
    let mut col = Column::data("Name", DataType::String);
    col.kind = ColumnKind::Data {
        source_column: "Name".into(),
    };
    t.columns = vec![col, Column::data("Ordinal", DataType::Int64)];
    t.calculation_group = Some(Box::new(CalculationGroup {
        precedence,
        calculation_items: items
            .iter()
            .enumerate()
            .map(|(n, (item, expr, format))| CalculationItem {
                ordinal: Some(n as i64),
                format_string_definition: format.map(str::to_owned),
                ..CalculationItem::new(*item, *expr)
            })
            .collect(),
        ..CalculationGroup::default()
    }));
    t
}

fn measure(name: &str, expr: &str, format: Option<&str>) -> Measure {
    Measure {
        format_string: format.map(str::to_owned),
        ..Measure::new(name, expr)
    }
}

/// `Date` (every day of 2023 and 2024) ← `Sales`, plus three calculation
/// groups: `Time Calc` (precedence 20), `Averages` (10) and `Meta` (5).
///
/// ```text
/// Sales: 2023-01-10 100   2023-02-15 50   2023-03-20 30
///        2024-01-05 200   2024-02-10 80   2024-03-15 40
/// ```
fn model(averages_precedence: i64) -> Model {
    let mut date = Table::new("Date");
    date.columns = vec![
        Column::data("Date", DataType::DateTime),
        Column::data("Year", DataType::Int64),
        Column::data("Month", DataType::Int64),
    ];
    let mut sales = Table::new("Sales");
    sales.columns = vec![
        Column::data("Date", DataType::DateTime),
        Column::data("Amount", DataType::Int64),
    ];
    let mut dynamic = measure("Dyn", "[Sales]", None);
    dynamic.extra.insert(
        "formatStringDefinition".into(),
        PropValue::Expression("IF(SELECTEDMEASURE() > 100, \"#,0.00\", \"0\")".into()),
    );
    sales.measures = vec![
        measure("Sales", "SUM(Sales[Amount])", Some("#,0")),
        measure("Units", "COUNTROWS(Sales)", Some("0")),
        measure("Sales x2", "[Sales] * 2", None),
        measure("Sum Monthly", "SUMX(VALUES('Date'[Month]), [Sales])", None),
        measure("Big", "[Sales] * 100", Some("#,0")),
        measure("Bad", "SELECTEDMEASURE()", None),
        dynamic,
    ];
    let time = calc_table(
        "Time Calc",
        20,
        &[
            ("Current", "SELECTEDMEASURE()", None),
            (
                "YTD",
                "CALCULATE(SELECTEDMEASURE(), DATESYTD('Date'[Date]))",
                None,
            ),
            (
                "PY",
                "CALCULATE(SELECTEDMEASURE(), SAMEPERIODLASTYEAR('Date'[Date]))",
                None,
            ),
            (
                "PY YTD",
                "CALCULATE(SELECTEDMEASURE(), SAMEPERIODLASTYEAR('Date'[Date]), 'Time Calc'[Name] = \"YTD\")",
                None,
            ),
            (
                "YOY %",
                "VAR py = CALCULATE(SELECTEDMEASURE(), 'Time Calc'[Name] = \"PY\") RETURN DIVIDE(SELECTEDMEASURE() - py, py)",
                Some("\"0.0%\""),
            ),
        ],
    );
    let averages = calc_table(
        "Averages",
        averages_precedence,
        &[
            ("No Average", "SELECTEDMEASURE()", None),
            (
                "Daily Average",
                "DIVIDE(SELECTEDMEASURE(), COUNTROWS('Date'))",
                None,
            ),
        ],
    );
    let mut meta = calc_table(
        "Meta",
        5,
        &[
            ("Name", "SELECTEDMEASURENAME()", None),
            (
                "Only Sales",
                "IF(ISSELECTEDMEASURE([Sales], [Big]), SELECTEDMEASURE())",
                None,
            ),
            ("Fmt", "SELECTEDMEASUREFORMATSTRING()", None),
            (
                "Text",
                "FORMAT(SELECTEDMEASURE(), SELECTEDMEASUREFORMATSTRING())",
                None,
            ),
        ],
    );
    if let Some(g) = &mut meta.calculation_group {
        g.multiple_or_empty_selection_expression =
            Some(CalculationGroupExpression::new("\"multi\""));
    }
    Model {
        tables: vec![date, sales, time, averages, meta],
        relationships: vec![Relationship::new(
            "r",
            ColumnRef::new("Sales", "Date"),
            ColumnRef::new("Date", "Date"),
        )],
        ..Model::default()
    }
}

fn days() -> Vec<(i64, u32, u32)> {
    let mut out = Vec::new();
    for year in [2023, 2024] {
        for month in 1..=12u32 {
            let n = match month {
                2 if year == 2024 => 29,
                2 => 28,
                4 | 6 | 9 | 11 => 30,
                _ => 31,
            };
            out.extend((1..=n).map(|d| (year, month, d)));
        }
    }
    out
}

/// Loads the rows of a calculation-group table: one per item.
fn load_calc_table(engine: &mut Engine, model: &Model, name: &str) {
    let g = model
        .table(name)
        .unwrap()
        .calculation_group
        .as_ref()
        .unwrap();
    let names: Vec<&str> = g
        .calculation_items
        .iter()
        .map(|i| i.name.as_str())
        .collect();
    let ordinals: Vec<Option<i64>> = g.calculation_items.iter().map(|i| i.ordinal).collect();
    engine
        .load_table(
            name,
            batch(vec![("Name", texts(&names)), ("Ordinal", ints(&ordinals))]),
        )
        .unwrap();
}

fn engine(model: &Model) -> Engine {
    let mut engine = Engine::new(model);
    let days = days();
    engine
        .load_table(
            "Date",
            batch(vec![
                (
                    "Date",
                    datetimes(
                        &days
                            .iter()
                            .map(|(y, m, d)| Some((*y, *m, *d, 0, 0, 0)))
                            .collect::<Vec<_>>(),
                    ),
                ),
                (
                    "Year",
                    ints(&days.iter().map(|(y, _, _)| Some(*y)).collect::<Vec<_>>()),
                ),
                (
                    "Month",
                    ints(
                        &days
                            .iter()
                            .map(|(_, m, _)| Some(i64::from(*m)))
                            .collect::<Vec<_>>(),
                    ),
                ),
            ]),
        )
        .unwrap();
    engine
        .load_table(
            "Sales",
            batch(vec![
                (
                    "Date",
                    datetimes(&[
                        Some((2023, 1, 10, 0, 0, 0)),
                        Some((2023, 2, 15, 0, 0, 0)),
                        Some((2023, 3, 20, 0, 0, 0)),
                        Some((2024, 1, 5, 0, 0, 0)),
                        Some((2024, 2, 10, 0, 0, 0)),
                        Some((2024, 3, 15, 0, 0, 0)),
                    ]),
                ),
                (
                    "Amount",
                    ints(&[Some(100), Some(50), Some(30), Some(200), Some(80), Some(40)]),
                ),
            ]),
        )
        .unwrap();
    for t in ["Time Calc", "Averages", "Meta"] {
        load_calc_table(&mut engine, model, t);
    }
    engine
}

struct Fx {
    engine: Engine,
    model: Model,
}

impl Fx {
    fn new(averages_precedence: i64) -> Self {
        let model = model(averages_precedence);
        Self {
            engine: engine(&model),
            model,
        }
    }

    fn measure(&self, name: &str, filter: &FilterContext) -> Value {
        evaluate_measure(&self.engine.snapshot(), &self.model, name, filter)
            .unwrap_or_else(|e| panic!("[{name}]: {e}"))
    }

    fn scalar(&self, src: &str, filter: &FilterContext) -> Value {
        evaluate_scalar(&self.engine.snapshot(), &self.model, src, filter)
            .unwrap_or_else(|e| panic!("{src}: {e}"))
    }

    fn ctx(&self, filter: &FilterContext) -> EvalContext {
        EvalContext::new(self.engine.snapshot(), Arc::new(self.model.clone()))
            .with_filter(filter.clone())
    }

    /// `(value, formatted with the effective format string)`.
    fn formatted(&self, name: &str, filter: &FilterContext) -> (Value, Option<String>, String) {
        let (v, f) = self.ctx(filter).evaluate_measure_formatted(name).unwrap();
        let text = format_value(&v, f.as_deref(), "en-US");
        (v, f, text)
    }

    fn query(&self, src: &str, filter: &FilterContext) -> Vec<Vec<Value>> {
        let tables = self.ctx(filter).evaluate_query(src).unwrap();
        tables[0].rows()
    }
}

/// February 2024 (`Date[Year] = 2024`, `Date[Month] = 2`) plus a selection
/// on each named calculation group.
fn feb_2024(selections: &[(&str, &str)]) -> FilterContext {
    let mut f = FilterContext::new()
        .with(ColumnFilter::equals("Date", "Year", Value::Integer(2024)))
        .with(ColumnFilter::equals("Date", "Month", Value::Integer(2)));
    for (group, item) in selections {
        f.add(ColumnFilter::equals(*group, "Name", *item));
    }
    f
}

fn i(v: i64) -> Value {
    Value::Integer(v)
}

#[test]
fn a_single_selected_item_replaces_the_measure() {
    let fx = Fx::new(10);
    // Feb 2024 sales: 80. YTD = Jan + Feb 2024 = 200 + 80. PY = Feb 2023 =
    // 50. PY YTD: SAMEPERIODLASTYEAR moves to Feb 2023, then (sideways
    // recursion) the YTD item applies there: Jan + Feb 2023 = 100 + 50.
    // YOY % = (80 - 50) / 50.
    let cases = [
        ("Current", i(80)),
        ("YTD", i(280)),
        ("PY", i(50)),
        ("PY YTD", i(150)),
        ("YOY %", Value::Double(0.6)),
    ];
    for (item, expected) in cases {
        assert_eq!(
            fx.measure("Sales", &feb_2024(&[("Time Calc", item)])),
            expected,
            "{item}"
        );
    }
    // Any measure: COUNTROWS through YTD = 2 sales rows.
    assert_eq!(
        fx.measure("Units", &feb_2024(&[("Time Calc", "YTD")])),
        i(2)
    );
    // No selection: the measure itself.
    assert_eq!(fx.measure("Sales", &feb_2024(&[])), i(80));
    // Several items or an unknown item, and no selection expression: the
    // group does not apply.
    let mut both = feb_2024(&[]);
    both.add(ColumnFilter::in_values(
        "Time Calc",
        "Name",
        [Value::string("YTD"), Value::string("PY")],
    ));
    assert_eq!(fx.measure("Sales", &both), i(80));
    assert_eq!(
        fx.measure("Sales", &feb_2024(&[("Time Calc", "Nope")])),
        i(80)
    );
}

#[test]
fn calculate_selects_an_item_for_explicit_measures_only() {
    let fx = Fx::new(10);
    let f = feb_2024(&[]);
    assert_eq!(
        fx.scalar("CALCULATE([Sales], 'Time Calc'[Name] = \"YTD\")", &f),
        i(280)
    );
    // An inline aggregation is not a measure reference: no item applies.
    assert_eq!(
        fx.scalar(
            "CALCULATE(SUM(Sales[Amount]), 'Time Calc'[Name] = \"YTD\")",
            &f
        ),
        i(80)
    );
    // Items apply to the measure reference, not again to the measures it
    // references: PY applied to [Sales x2] moves to Feb 2023 once (50 × 2);
    // re-applying it to the inner [Sales] would move to 2022 (BLANK).
    assert_eq!(
        fx.measure("Sales x2", &feb_2024(&[("Time Calc", "PY")])),
        i(100)
    );
    // [Sum Monthly] = SUMX(VALUES(Date[Month]), [Sales]) with YTD selected
    // over 2024: YTD applies to [Sum Monthly] (Jan 1 – Dec 31 2024), and
    // not again to the inner [Sales] of each month: 200 + 80 + 40.
    let year = FilterContext::new()
        .with(ColumnFilter::equals("Date", "Year", Value::Integer(2024)))
        .with(ColumnFilter::equals("Time Calc", "Name", "YTD"));
    assert_eq!(fx.measure("Sum Monthly", &year), i(320));
    // The same iterator inline: each [Sales] reference gets YTD applied
    // for its month: Jan 200, Feb 280, Mar–Dec 320 each → 200 + 280 + 10 ×
    // 320. The columnar SUMX fast path (no measure reference) is not
    // affected.
    assert_eq!(
        fx.scalar("SUMX(VALUES('Date'[Month]), [Sales])", &year),
        i(3680)
    );
    assert_eq!(fx.scalar("SUMX(Sales, Sales[Amount])", &year), i(320));
}

#[test]
fn precedence_orders_several_groups() {
    // YTD (precedence 20) wraps Daily Average (10):
    // CALCULATE(DIVIDE([Sales], COUNTROWS('Date')), DATESYTD(...)) =
    // 280 / (31 + 29 days).
    let fx = Fx::new(10);
    let f = feb_2024(&[("Time Calc", "YTD"), ("Averages", "Daily Average")]);
    assert_eq!(fx.measure("Sales", &f), Value::Double(280.0 / 60.0));
    // Daily Average alone: 80 / 29 days of February 2024.
    let f = feb_2024(&[("Averages", "Daily Average")]);
    assert_eq!(fx.measure("Sales", &f), Value::Double(80.0 / 29.0));
    // With Averages at precedence 30 it wraps YTD instead:
    // DIVIDE(CALCULATE([Sales], DATESYTD(...)), COUNTROWS('Date')) = 280 / 29.
    let fx = Fx::new(30);
    let f = feb_2024(&[("Time Calc", "YTD"), ("Averages", "Daily Average")]);
    assert_eq!(fx.measure("Sales", &f), Value::Double(280.0 / 29.0));
}

#[test]
fn selected_measure_functions() {
    let fx = Fx::new(10);
    let meta = |item| feb_2024(&[("Meta", item)]);
    assert_eq!(fx.measure("Sales", &meta("Name")), Value::string("Sales"));
    assert_eq!(fx.measure("Units", &meta("Name")), Value::string("Units"));
    assert_eq!(fx.measure("Sales", &meta("Only Sales")), i(80));
    assert_eq!(fx.measure("Units", &meta("Only Sales")), Value::Blank);
    assert_eq!(fx.measure("Big", &meta("Fmt")), Value::string("#,0"));
    // FORMAT with the measure's format string: 80 × 100 → "8,000".
    assert_eq!(fx.measure("Big", &meta("Text")), Value::string("8,000"));
    // Two Meta items selected: its multipleOrEmptySelectionExpression.
    let mut two = feb_2024(&[]);
    two.add(ColumnFilter::in_values(
        "Meta",
        "Name",
        [Value::string("Name"), Value::string("Fmt")],
    ));
    assert_eq!(fx.measure("Sales", &two), Value::string("multi"));
    // Time Calc (precedence 20) applies outside Meta (5): the measure name
    // is still the measure's.
    let both = feb_2024(&[("Time Calc", "YTD"), ("Meta", "Name")]);
    assert_eq!(fx.measure("Sales", &both), Value::string("Sales"));
    // Outside a calculation item SELECTEDMEASURE is an error.
    let err =
        evaluate_measure(&fx.engine.snapshot(), &fx.model, "Bad", &feb_2024(&[])).unwrap_err();
    assert!(
        matches!(&err, DaxError::Evaluation { message } if message.contains("calculation item")),
        "{err}"
    );
}

#[test]
fn dynamic_format_strings_follow_precedence() {
    let fx = Fx::new(10);
    // The item's format string wins over the measure's.
    let (v, f, text) = fx.formatted("Sales", &feb_2024(&[("Time Calc", "YOY %")]));
    assert_eq!(v, Value::Double(0.6));
    assert_eq!(f.as_deref(), Some("0.0%"));
    assert_eq!(text, "60.0%");
    // No item format string: the measure's static one.
    let (_, f, text) = fx.formatted("Big", &feb_2024(&[("Time Calc", "YTD")]));
    assert_eq!((f.as_deref(), text.as_str()), (Some("#,0"), "28,000"));
    // A measure's own dynamic format string sees the displayed value:
    // 80 → "0"; with YTD, 280 > 100 → "#,0.00".
    let (_, f, text) = fx.formatted("Dyn", &feb_2024(&[]));
    assert_eq!((f.as_deref(), text.as_str()), (Some("0"), "80"));
    let (_, f, text) = fx.formatted("Dyn", &feb_2024(&[("Time Calc", "YTD")]));
    assert_eq!((f.as_deref(), text.as_str()), (Some("#,0.00"), "280.00"));
    // No format string at all.
    let (_, f, _) = fx.formatted("Sales x2", &feb_2024(&[]));
    assert_eq!(f, None);
}

#[test]
fn summarizecolumns_applies_items_per_row_and_falls_back_from_fast_paths() {
    let fx = Fx::new(10);
    // Visual-query shape: one row per calculation item.
    let rows = fx.query(
        "EVALUATE SUMMARIZECOLUMNS('Time Calc'[Name], \"v0\", Sales[Sales])",
        &feb_2024(&[]),
    );
    let by_item: BTreeMap<String, Value> = rows
        .into_iter()
        .map(|r| (r[0].to_string(), r[1].clone()))
        .collect();
    let expected: BTreeMap<String, Value> = [
        ("Current", i(80)),
        ("PY", i(50)),
        ("PY YTD", i(150)),
        ("YOY %", Value::Double(0.6)),
        ("YTD", i(280)),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    assert_eq!(by_item, expected);
    // Grand total (no item selected): the plain measure.
    assert_eq!(
        fx.query("EVALUATE ROW(\"v0\", Sales[Sales])", &feb_2024(&[]))[0][0],
        i(80)
    );
    // A slicer on YTD and months on rows: the one-pass grouped aggregation
    // would give monthly sums; with the item applied, YTD runs on: Jan 200,
    // Feb 280, then 320 for March to December.
    let ytd_2024 = FilterContext::new()
        .with(ColumnFilter::equals("Date", "Year", Value::Integer(2024)))
        .with(ColumnFilter::equals("Time Calc", "Name", "YTD"));
    let rows = fx.query(
        "EVALUATE SUMMARIZECOLUMNS('Date'[Month], \"v0\", Sales[Sales])",
        &ytd_2024,
    );
    let mut expected = vec![vec![i(1), i(200)], vec![i(2), i(280)]];
    expected.extend((3..=12).map(|m| vec![i(m), i(320)]));
    assert_eq!(rows, expected);
    // Without a selection the fast path's monthly sums are right.
    let year =
        FilterContext::new().with(ColumnFilter::equals("Date", "Year", Value::Integer(2024)));
    assert_eq!(
        fx.query(
            "EVALUATE SUMMARIZECOLUMNS('Date'[Month], \"v0\", Sales[Sales])",
            &year
        ),
        vec![vec![i(1), i(200)], vec![i(2), i(80)], vec![i(3), i(40)]]
    );
}

#[test]
fn selection_expressions_apply_to_empty_multiple_and_no_selection() {
    let mut model = model(10);
    let scale = calc_table("Scale", 50, &[("Half", "SELECTEDMEASURE() / 2", None)]);
    model.tables.push(scale);
    if let Some(g) = &mut model.tables[5].calculation_group {
        g.no_selection_expression = Some(CalculationGroupExpression::new("SELECTEDMEASURE() * 10"));
        g.multiple_or_empty_selection_expression =
            Some(CalculationGroupExpression::new("-SELECTEDMEASURE()"));
    }
    let mut engine = engine(&model);
    load_calc_table(&mut engine, &model, "Scale");
    let fx = Fx { engine, model };
    // Not filtered: noSelectionExpression (80 × 10).
    assert_eq!(fx.measure("Sales", &feb_2024(&[])), i(800));
    // One item: the item (80 / 2).
    assert_eq!(
        fx.measure("Sales", &feb_2024(&[("Scale", "Half")])),
        Value::Double(40.0)
    );
    // An item that does not exist: multipleOrEmptySelectionExpression.
    assert_eq!(fx.measure("Sales", &feb_2024(&[("Scale", "Nope")])), i(-80));
    // The no-selection expression wraps the other groups' items too
    // (precedence 50 > 20): (YTD 280) × 10.
    assert_eq!(
        fx.measure("Sales", &feb_2024(&[("Time Calc", "YTD")])),
        i(2800)
    );
    // `selectionExpressionBehavior: visual`: a multiple selection without a
    // selection expression returns BLANK.
    let mut visual = fx.model.clone();
    visual.extra.insert(
        "selectionExpressionBehavior".into(),
        PropValue::Text("visual".into()),
    );
    let mut both = feb_2024(&[]);
    both.add(ColumnFilter::in_values(
        "Time Calc",
        "Name",
        [Value::string("YTD"), Value::string("PY")],
    ));
    let v = evaluate_measure(&fx.engine.snapshot(), &visual, "Units", &both).unwrap();
    assert_eq!(v, Value::Blank);
}

// ---- user-defined functions of the model ----------------------------------------

#[test]
fn model_functions_are_callable_from_measures_expressions_and_queries() {
    let mut fx = Fx::new(10);
    fx.model.functions = vec![
        Function::new("Double", "(x) => x * 2"),
        Function::new(
            "Sales.OfYear",
            "(y : INT64) => CALCULATE([Sales], 'Date'[Year] = y)",
        ),
        Function::new("Broken", "(x) => x +"),
    ];
    fx.model.tables[1]
        .measures
        .push(measure("Twice", "Double([Sales])", None));
    let feb = feb_2024(&[]);
    // Feb 2024 sales: 80; Feb 2023 (the year filter replaced): 50.
    assert_eq!(fx.measure("Twice", &feb), i(160));
    assert_eq!(fx.scalar("sales.ofyear(2023) + DOUBLE(1)", &feb), i(52));
    // A query's own function of the same name shadows the model's.
    assert_eq!(
        fx.query(
            "DEFINE FUNCTION Double = (x) => x * 3 EVALUATE { Double(1), Sales.OfYear(2024) }",
            &feb
        ),
        vec![vec![i(3)], vec![i(80)]]
    );
    // A definition that does not parse fails the call with a typed error.
    let err = evaluate_scalar(&fx.engine.snapshot(), &fx.model, "Broken(1)", &feb).unwrap_err();
    assert!(
        matches!(&err, DaxError::Parse { message, .. } if message.contains("function Broken")),
        "{err:?}"
    );
    // Dependencies follow the function bodies, without their parameters.
    let deps = transitive_dependencies(&fx.model, None, "Double(Sales.OfYear(1))").unwrap();
    for expected in [
        Dependency::Function("Double".into()),
        Dependency::Function("Sales.OfYear".into()),
        Dependency::Measure("Sales".into()),
        Dependency::Column {
            table: "Sales".into(),
            column: "Amount".into(),
        },
        Dependency::Column {
            table: "Date".into(),
            column: "Year".into(),
        },
    ] {
        assert!(deps.contains(&expected), "{expected:?} in {deps:?}");
    }
    assert!(
        !deps
            .iter()
            .any(|d| matches!(d, Dependency::Table(t) if t == "y"))
    );
    assert!(pbi_dax::refers_to_table(&fx.model, "Date", "Sales.OfYear(1)").unwrap());
}

// ---- many-to-many relationships ------------------------------------------------

/// `Sales[Customer] (*) – (*) Targets[Customer]` (see
/// `pbi-engine/tests/m2m_security.rs` for the data):
///
/// ```text
/// Sales: C1 10, C1 20, C2 5, C3 7, C9 100
/// Targets: C1 East 50, C1 West 60, C2 East 30, C4 West 40
/// ```
fn m2m(cross_filter: CrossFilter) -> (Engine, Model) {
    let mut rel = Relationship::new(
        "m2m",
        ColumnRef::new("Sales", "Customer"),
        ColumnRef::new("Targets", "Customer"),
    );
    rel.from_cardinality = Cardinality::Many;
    rel.to_cardinality = Cardinality::Many;
    rel.cross_filtering_behavior = cross_filter;
    let mut sales = Table::new("Sales");
    sales.columns = vec![
        Column::data("Customer", DataType::String),
        Column::data("Amount", DataType::Int64),
    ];
    sales.measures = vec![Measure::new("Amount", "SUM(Sales[Amount])")];
    let mut targets = Table::new("Targets");
    targets.columns = vec![
        Column::data("Customer", DataType::String),
        Column::data("Region", DataType::String),
        Column::data("Target", DataType::Int64),
    ];
    targets.measures = vec![Measure::new("Target", "SUM(Targets[Target])")];
    let model = Model {
        tables: vec![sales, targets],
        relationships: vec![rel],
        ..Model::default()
    };
    let mut engine = Engine::new(&model);
    engine
        .load_table(
            "Sales",
            batch(vec![
                ("Customer", texts(&["C1", "C1", "C2", "C3", "C9"])),
                (
                    "Amount",
                    ints(&[Some(10), Some(20), Some(5), Some(7), Some(100)]),
                ),
            ]),
        )
        .unwrap();
    engine
        .load_table(
            "Targets",
            batch(vec![
                ("Customer", texts(&["C1", "C1", "C2", "C4"])),
                ("Region", texts(&["East", "West", "East", "West"])),
                ("Target", ints(&[Some(50), Some(60), Some(30), Some(40)])),
            ]),
        )
        .unwrap();
    (engine, model)
}

#[test]
fn many_to_many_measures_by_the_other_side_with_totals() {
    let (engine, model) = m2m(CrossFilter::OneDirection);
    let ctx = EvalContext::new(engine.snapshot(), Arc::new(model.clone()));
    let rows = ctx
        .evaluate_query(
            "EVALUATE SUMMARIZECOLUMNS(Targets[Region], \"Amount\", [Amount], \"Target\", [Target])",
        )
        .unwrap()[0]
        .rows();
    // East: customers C1, C2 → 10 + 20 + 5; West: C1, C4 → 30. Targets per
    // region are local sums. No blank row for the sales without a target.
    assert_eq!(
        rows,
        vec![
            vec![Value::string("East"), i(35), i(80)],
            vec![Value::string("West"), i(30), i(100)],
        ]
    );
    // The total is not the sum of the rows: C1 counts once and the sales
    // without a target (C3 7, C9 100) are included.
    let total = evaluate_measure(&engine.snapshot(), &model, "Amount", &FilterContext::new());
    assert_eq!(total.unwrap(), i(142));
    // Single direction: Sales does not filter Targets.
    let rows = ctx
        .evaluate_query("EVALUATE SUMMARIZECOLUMNS(Sales[Customer], \"Target\", [Target])")
        .unwrap()[0]
        .rows();
    assert!(rows.iter().all(|r| r[1] == i(180)), "{rows:?}");
}

#[test]
fn many_to_many_both_directions_and_related_functions() {
    let (engine, model) = m2m(CrossFilter::BothDirections);
    let snapshot = engine.snapshot();
    let f = FilterContext::new();
    let ctx = EvalContext::new(engine.snapshot(), Arc::new(model.clone()));
    // Targets by sale customer: C1 → 50 + 60; C2 → 30; C3 and C9 have no
    // target (dropped as BLANK).
    let rows = ctx
        .evaluate_query("EVALUATE SUMMARIZECOLUMNS(Sales[Customer], \"Target\", [Target])")
        .unwrap()[0]
        .rows();
    assert_eq!(
        rows,
        vec![
            vec![Value::string("C1"), i(110)],
            vec![Value::string("C2"), i(30)]
        ]
    );
    // RELATEDTABLE follows the relationship through filter propagation: the
    // sales of the first target's customer (C1: two rows).
    assert_eq!(
        evaluate_scalar(
            &snapshot,
            &model,
            "MAXX(FILTER(Targets, Targets[Region] = \"East\" && Targets[Customer] = \"C1\"), COUNTROWS(RELATEDTABLE(Sales)))",
            &f
        )
        .unwrap(),
        i(2)
    );
    // RELATED cannot follow a many-to-many relationship (as in Power BI).
    let err = evaluate_scalar(
        &snapshot,
        &model,
        "MAXX(Sales, RELATED(Targets[Region]))",
        &f,
    )
    .unwrap_err();
    assert!(err.to_string().contains("many-to-many"), "{err}");
}

#[test]
fn a_filter_on_another_table_that_the_measure_removes_hides_no_group() {
    let (engine, model) = m2m(CrossFilter::BothDirections);
    let ctx = EvalContext::new(engine.snapshot(), Arc::new(model));
    let by_region = |measure: &str| {
        ctx.evaluate_table(&format!(
            "SUMMARIZECOLUMNS(Targets[Region], TREATAS({{\"C2\"}}, Sales[Customer]), \"v\", {measure})"
        ))
        .unwrap()
        .rows()
    };

    // Customer C2 only has a target in East.
    assert_eq!(
        by_region("[Amount]"),
        vec![vec![Value::string("East"), i(5)]]
    );
    assert_eq!(
        by_region("CALCULATE([Amount], REMOVEFILTERS(Sales))"),
        vec![
            vec![Value::string("East"), i(35)],
            vec![Value::string("West"), i(30)],
        ]
    );
}

#[test]
fn a_fact_row_without_a_match_counts_under_the_blank_group_of_a_snowflake() {
    let mut sales = Table::new("Sales");
    sales.columns = vec![
        Column::data("Product", DataType::String),
        Column::data("Amount", DataType::Int64),
    ];
    let mut products = Table::new("Products");
    products.columns = vec![
        Column::data("Product", DataType::String),
        Column::data("Category", DataType::String),
    ];
    let mut categories = Table::new("Categories");
    categories.columns = vec![Column::data("Category", DataType::String)];
    let to = |from: &str, table: &str, key: &str| {
        Relationship::new(from, ColumnRef::new(from, key), ColumnRef::new(table, key))
    };
    let model = Model {
        tables: vec![sales, products, categories],
        relationships: vec![
            to("Sales", "Products", "Product"),
            to("Products", "Categories", "Category"),
        ],
        ..Model::default()
    };
    let mut engine = Engine::new(&model);
    engine
        .load_table("Categories", batch(vec![("Category", texts(&["Tents"]))]))
        .unwrap();
    engine
        .load_table(
            "Products",
            batch(vec![
                ("Product", texts(&["Dome"])),
                ("Category", texts(&["Tents"])),
            ]),
        )
        .unwrap();
    engine
        .load_table(
            "Sales",
            batch(vec![
                ("Product", texts(&["Dome", "Unknown"])),
                ("Amount", ints(&[Some(10), Some(5)])),
            ]),
        )
        .unwrap();
    let ctx = EvalContext::new(engine.snapshot(), Arc::new(model));

    // Once as a plain aggregation, once as an expression.
    for amount in ["SUM(Sales[Amount])", "SUM(Sales[Amount]) + 0"] {
        let query = format!("SUMMARIZECOLUMNS(Categories[Category], \"v\", {amount})");
        assert_eq!(
            ctx.evaluate_table(&query).unwrap().rows(),
            vec![
                vec![Value::string("Tents"), i(10)],
                vec![Value::Blank, i(5)],
            ],
            "{amount}"
        );
    }
}

/// `Sales → Products → Categories`: Tents (Dome, Tunnel), Stoves (Burner), Bags (Mummy);
/// sales of Dome 10 + 6 and Burner 4. `sales_products` is the cross-filtering of the
/// `Sales → Products` relationship.
fn catalog(sales_products: CrossFilter) -> (Engine, Model) {
    let mut sales = Table::new("Sales");
    sales.columns = vec![
        Column::data("Product", DataType::String),
        Column::data("Amount", DataType::Int64),
    ];
    sales.measures = vec![Measure::new("Sales", "SUM(Sales[Amount])")];
    let mut products = Table::new("Products");
    products.columns = vec![
        Column::data("Product", DataType::String),
        Column::data("Category", DataType::String),
    ];
    let mut categories = Table::new("Categories");
    categories.columns = vec![Column::data("Category", DataType::String)];
    let to = |from: &str, table: &str, key: &str| {
        Relationship::new(from, ColumnRef::new(from, key), ColumnRef::new(table, key))
    };
    let mut sales_to_products = to("Sales", "Products", "Product");
    sales_to_products.cross_filtering_behavior = sales_products;
    let model = Model {
        tables: vec![sales, products, categories],
        relationships: vec![sales_to_products, to("Products", "Categories", "Category")],
        ..Model::default()
    };
    let mut engine = Engine::new(&model);
    engine
        .load_table(
            "Categories",
            batch(vec![("Category", texts(&["Tents", "Stoves", "Bags"]))]),
        )
        .unwrap();
    engine
        .load_table(
            "Products",
            batch(vec![
                ("Product", texts(&["Dome", "Tunnel", "Burner", "Mummy"])),
                ("Category", texts(&["Tents", "Tents", "Stoves", "Bags"])),
            ]),
        )
        .unwrap();
    engine
        .load_table(
            "Sales",
            batch(vec![
                ("Product", texts(&["Dome", "Burner", "Dome"])),
                ("Amount", ints(&[Some(10), Some(4), Some(6)])),
            ]),
        )
        .unwrap();
    (engine, model)
}

/// Power BI (service and Desktop): a filter restricts the values of a group column only when it
/// has columns of that column's table. It makes no difference whether it is a filter argument, is
/// around the call or comes from a row, nor whether there are expressions.
#[test]
fn only_filters_with_columns_of_a_group_table_restrict_its_values() {
    // The first eight are the same with every direction of `Sales → Products`.
    for direction in [CrossFilter::OneDirection, CrossFilter::BothDirections] {
        let (engine, model) = catalog(direction.clone());
        let ctx = EvalContext::new(engine.snapshot(), Arc::new(model));
        let every = &["Dome", "Tunnel", "Burner", "Mummy"][..];
        let cases: &[(&str, &[&str])] = &[
            // The group's own table: a column, rows, and a tuple with a column of another table.
            ("TREATAS({\"Dome\"}, Products[Product])", &["Dome"]),
            (
                "FILTER(Products, Products[Category] = \"Tents\")",
                &["Dome", "Tunnel"],
            ),
            (
                "TREATAS({(\"Dome\", \"Bags\")}, Products[Product], Categories[Category])",
                &["Dome"],
            ),
            // Rows of a table that has Products in its expanded table.
            ("FILTER(Sales, Sales[Amount] < 5)", &["Burner"]),
            ("FILTER(ALL(Sales), Sales[Amount] < 5)", &["Burner"]),
            // The one side of a relationship: a column, and whole rows.
            ("TREATAS({\"Tents\"}, Categories[Category])", every),
            (
                "FILTER(Categories, Categories[Category] = \"Tents\")",
                every,
            ),
            // The many side: columns only.
            ("TREATAS({\"Dome\"}, Sales[Product])", every),
            (
                "FILTER(ALL(Sales[Product], Sales[Amount]), Sales[Amount] < 5)",
                every,
            ),
        ];

        for (filter, listed) in cases {
            for value in ["", ", \"v\", 1", ", \"v\", [Sales] + 0"] {
                let group = "SUMMARIZECOLUMNS(Products[Product]";
                for query in [
                    format!("{group}, {filter}{value})"),
                    format!("{group}, KEEPFILTERS({filter}){value})"),
                    format!("CALCULATETABLE({group}{value}), {filter})"),
                ] {
                    let rows = ctx.evaluate_table(&query).unwrap().rows();
                    let products: Vec<Value> = rows.into_iter().map(|row| row[0].clone()).collect();
                    let listed: Vec<Value> = listed.iter().map(|p| Value::string(*p)).collect();
                    assert_eq!(products, listed, "{direction:?}: {query}");
                }
            }
        }
    }
}

#[test]
fn a_row_restricts_the_values_of_a_nested_group_by_only_with_columns_of_its_table() {
    let (engine, model) = catalog(CrossFilter::BothDirections);
    let ctx = EvalContext::new(engine.snapshot(), Arc::new(model));

    for (row, listed) in [
        ("VALUES(Products[Category])", 2 + 1 + 1),
        ("FILTER(Products, Products[Product] = \"Dome\")", 1),
        ("VALUES(Categories[Category])", 3 * 4),
        ("Categories", 3 * 4),
        ("VALUES(Sales[Amount])", 3 * 4),
        ("FILTER(Sales, Sales[Amount] > 4)", 1 + 1),
    ] {
        for value in ["", ", \"v\", 1", ", \"v\", [Sales] + 0"] {
            let nested = format!(
                "SUMX({row}, CALCULATE(COUNTROWS(SUMMARIZECOLUMNS(Products[Product]{value}))))"
            );
            assert_eq!(ctx.evaluate_scalar(&nested).unwrap(), i(listed), "{nested}");
        }
    }
}

/// A chart of hours per booker over all time, under a report filter on the current employees:
/// the measure takes the filters off the hours by switching the relationships off.
#[test]
fn a_filter_that_the_measure_switches_off_hides_no_group() {
    let mut orders = Table::new("Orders");
    orders.columns = vec![
        Column::data("Employee", DataType::String),
        Column::data("Year", DataType::Int64),
        Column::data("Booked by", DataType::String),
        Column::data("Minutes", DataType::Int64),
    ];
    orders.measures = vec![
        Measure::new("Minutes booked", "SUM(Orders[Minutes])"),
        Measure::new(
            "All minutes",
            "CALCULATE([Minutes booked], CROSSFILTER(Orders[Employee], Employees[Employee], NONE), \
             CROSSFILTER(Orders[Year], Years[Year], NONE))",
        ),
        Measure::new("All hours", "DIVIDE([All minutes], 60)"),
    ];
    let mut employees = Table::new("Employees");
    employees.columns = vec![Column::data("Employee", DataType::String)];
    let mut years = Table::new("Years");
    years.columns = vec![Column::data("Year", DataType::Int64)];
    let to = |table: &str, key: &str| {
        Relationship::new(
            table,
            ColumnRef::new("Orders", key),
            ColumnRef::new(table, key),
        )
    };
    let model = Model {
        tables: vec![orders, employees, years],
        relationships: vec![to("Employees", "Employee"), to("Years", "Year")],
        ..Model::default()
    };
    let mut engine = Engine::new(&model);
    engine
        .load_table(
            "Employees",
            batch(vec![("Employee", texts(&["Ann", "Bob"]))]),
        )
        .unwrap();
    engine
        .load_table(
            "Years",
            batch(vec![("Year", ints(&[Some(2025), Some(2026)]))]),
        )
        .unwrap();
    let orders = batch(vec![
        ("Employee", texts(&["Ann", "Bob", "Bob"])),
        ("Year", ints(&[Some(2026), Some(2025), Some(2026)])),
        ("Booked by", texts(&["desk", "phone", "desk"])),
        ("Minutes", ints(&[Some(60), Some(120), Some(180)])),
    ]);
    engine.load_table("Orders", orders).unwrap();
    let ctx = EvalContext::new(engine.snapshot(), Arc::new(model));
    let filters = "TREATAS({\"Ann\"}, Employees[Employee]), TREATAS({2026}, Years[Year])";
    let hours = |by: &str, n: f64| vec![Value::string(by), Value::Double(n)];

    for query in [
        format!("SUMMARIZECOLUMNS(Orders[Booked by], {filters}, \"v\", [All hours])"),
        format!(
            "CALCULATETABLE(SUMMARIZECOLUMNS(Orders[Booked by], \"v\", [All hours]), {filters})"
        ),
    ] {
        assert_eq!(
            ctx.evaluate_table(&query).unwrap().rows(),
            [hours("desk", 4.0), hours("phone", 2.0)],
            "{query}"
        );
    }
    assert_eq!(
        ctx.evaluate_table(&format!(
            "SUMMARIZECOLUMNS(Orders[Booked by], {filters}, \"v\", [Minutes booked])"
        ))
        .unwrap()
        .rows(),
        [vec![Value::string("desk"), i(60)]]
    );
}

/// Without expressions too, the columns of several tables give every combination of the values
/// of each table, also when the tables are related.
#[test]
fn group_columns_of_several_tables_give_every_combination() {
    let (engine, model) = catalog(CrossFilter::OneDirection);
    let ctx = EvalContext::new(engine.snapshot(), Arc::new(model));
    let count = |arguments: &str| {
        ctx.evaluate_scalar(&format!("COUNTROWS(SUMMARIZECOLUMNS({arguments}))"))
            .unwrap()
    };

    for value in ["", ", \"v\", 1"] {
        for (arguments, rows) in [
            ("Products[Product], Categories[Category]", 4 * 3),
            ("Sales[Amount], Products[Product]", 3 * 4),
            ("Sales[Product], Sales[Amount]", 3),
            (
                "Products[Product], Categories[Category], TREATAS({\"Tents\"}, Categories[Category])",
                4,
            ),
            (
                "Products[Product], Categories[Category], FILTER(Sales, Sales[Amount] = 4)",
                1,
            ),
        ] {
            assert_eq!(
                count(&format!("{arguments}{value}")),
                i(rows),
                "{arguments}{value}"
            );
        }
    }
}

/// `Pairs`: A 1, 3, 5, 8 with B 2, 3, 9, 1.
fn pairs() -> EvalContext {
    let mut pairs = Table::new("Pairs");
    pairs.columns = vec![
        Column::data("A", DataType::Int64),
        Column::data("B", DataType::Int64),
    ];
    let model = Model {
        tables: vec![pairs],
        ..Model::default()
    };
    let mut engine = Engine::new(&model);
    let numbers = |of: [i64; 4]| ints(&of.map(Some));
    engine
        .load_table(
            "Pairs",
            batch(vec![
                ("A", numbers([1, 3, 5, 8])),
                ("B", numbers([2, 3, 9, 1])),
            ]),
        )
        .unwrap();
    EvalContext::new(engine.snapshot(), Arc::new(model))
}

/// Answers of the Power BI service.
#[test]
fn a_renamed_column_only_has_its_new_name_and_still_filters_the_column_it_comes_from() {
    let ctx = pairs();

    for (expression, answer) in [
        ("MAXX(SELECTCOLUMNS(Pairs,\"K\",Pairs[A]),[K])", 8),
        ("MAXX(SELECTCOLUMNS(Pairs,\"A\",Pairs[A]),[A])", 8),
        ("MAXX(SELECTCOLUMNS(Pairs,Pairs[A]),Pairs[A])", 8),
        (
            "SUMX(Pairs,MAXX(SELECTCOLUMNS(Pairs,\"K\",Pairs[A]),Pairs[A]))",
            17,
        ),
        (
            "SUMX(SELECTCOLUMNS(Pairs,\"K\",Pairs[A]),CALCULATE(SUM(Pairs[B])))",
            15,
        ),
        (
            "SUMX(SELECTCOLUMNS(Pairs,Pairs[A]),CALCULATE(SUM(Pairs[B])))",
            15,
        ),
        (
            "MAXX(FILTER(SELECTCOLUMNS(Pairs,\"K\",Pairs[A]),[K]<8),[K])",
            5,
        ),
        (
            "CALCULATE(SUM(Pairs[B]),SELECTCOLUMNS(FILTER(Pairs,Pairs[A]<5),\"K\",Pairs[A]))",
            5,
        ),
    ] {
        let got = ctx.evaluate_scalar(expression).unwrap();
        assert_eq!(got, i(answer), "{expression}");
    }
    for expression in [
        "MAXX(SELECTCOLUMNS(Pairs,\"K\",Pairs[A]),Pairs[A])",
        "MAXX(SELECTCOLUMNS(Pairs,\"A\",Pairs[A]),Pairs[A])",
        "MAXX(SELECTCOLUMNS(Pairs,\"A\",Pairs[A]+1),Pairs[A])",
        "COUNTROWS(FILTER(SELECTCOLUMNS(Pairs,\"K\",Pairs[A]),Pairs[A]>1))",
        "MAXX(ADDCOLUMNS(SELECTCOLUMNS(Pairs,\"K\",Pairs[A]),\"L\",Pairs[A]),[L])",
        "MAXX(DISTINCT(SELECTCOLUMNS(Pairs,\"K\",Pairs[A])),Pairs[A])",
        "MAXX(UNION(SELECTCOLUMNS(Pairs,\"K\",Pairs[A]),{9}),Pairs[A])",
        "SUMX(NATURALINNERJOIN(SELECTCOLUMNS(Pairs,\"K\",Pairs[A]),SELECTCOLUMNS(Pairs,\"L\",Pairs[B])),[K])",
    ] {
        assert!(ctx.evaluate_scalar(expression).is_err(), "{expression}");
    }
}

#[test]
fn a_window_function_finds_the_row_of_a_renamed_column() {
    let ctx = pairs();

    let ranks = "VAR t = SELECTCOLUMNS(Pairs, \"K\", Pairs[A]) \
        RETURN SUMX(t, RANK(DENSE, t, ORDERBY([K])))";

    assert_eq!(ctx.evaluate_scalar(ranks).unwrap(), i(10));

    let nested = "VAR t = SELECTCOLUMNS(Pairs, \"K\", Pairs[A]) \
        RETURN SUMX(Pairs, SUMX(t, RANK(DENSE, t, ORDERBY([K])) * Pairs[A]))";
    assert_eq!(ctx.evaluate_scalar(nested).unwrap(), i(170));
}

/// An aggregation in a true/false filter is evaluated once, before the filter, while a condition of
/// `FILTER` is evaluated for every row: only that one gives every row its own random number.
#[test]
fn a_filter_works_out_an_aggregation_once_for_all_rows() {
    let mut many = Table::new("Many");
    many.columns = vec![Column::data("N", DataType::Int64)];
    let model = Model {
        tables: vec![many],
        ..Model::default()
    };
    let numbers: Vec<Option<i64>> = (1..=64).map(Some).collect();
    let mut engine = Engine::new(&model);
    engine
        .load_table("Many", batch(vec![("N", ints(&numbers))]))
        .unwrap();
    let ctx = EvalContext::new(engine.snapshot(), Arc::new(model));

    for part in ["0.2", "0.5", "0.8"] {
        let kept = ctx
            .evaluate_scalar(&format!(
                "COUNTROWS(FILTER(ALL(Many), Many[N] * 0 + {part} < RAND())) + 0"
            ))
            .unwrap();
        assert!(kept != i(0) && kept != i(64), "{part}: {kept:?}");

        let kept = ctx
            .evaluate_scalar(&format!(
                "CALCULATE(COUNTROWS(Many), Many[N] * 0 + {part} < SUMX({{1}}, RAND())) + 0"
            ))
            .unwrap();
        assert!(kept == i(0) || kept == i(64), "{part}: {kept:?}");
    }
}

// ---- effective user ------------------------------------------------------------

#[test]
fn identity_functions_return_the_effective_user() {
    let (mut engine, model) = m2m(CrossFilter::OneDirection);
    let f = FilterContext::new();
    let eval =
        |engine: &Engine, src: &str| evaluate_scalar(&engine.snapshot(), &model, src, &f).unwrap();
    assert_eq!(eval(&engine, "USERPRINCIPALNAME()"), Value::string(""));
    assert_eq!(eval(&engine, "CUSTOMDATA()"), Value::Blank);
    engine.set_security_context(Some(SecurityContext {
        roles: Vec::new(),
        identity: UserIdentity {
            user_name: Some("ann@contoso.com".into()),
            user_object_id: Some("0f1e".into()),
            custom_data: Some("tenant=7".into()),
        },
    }));
    assert_eq!(
        eval(&engine, "USERPRINCIPALNAME() & \"|\" & USERNAME()"),
        Value::string("ann@contoso.com|ann@contoso.com")
    );
    assert_eq!(eval(&engine, "USEROBJECTID()"), Value::string("0f1e"));
    assert_eq!(eval(&engine, "CUSTOMDATA()"), Value::string("tenant=7"));
}

// ---- field parameters ------------------------------------------------------------

/// A field-parameter table: the display column `Breakdown by` is grouped by
/// `Parameter Fields` (`relatedColumnDetails`), so the two form a composite
/// key. Desktop (ground truth, Corporate Spend) refuses to aggregate the
/// display column alone; the other columns and the table aggregate normally.
#[test]
fn field_parameter_display_column_is_part_of_a_composite_key() {
    let mut display = Column::data("Breakdown by", DataType::String);
    let mut details = RawObject::default();
    details.properties.insert(
        "groupByColumn".into(),
        PropValue::Text("'Parameter Fields'".into()),
    );
    display.extra.insert(
        "relatedColumnDetails".into(),
        PropValue::Object(Box::new(details)),
    );
    let mut t = Table::new("Toggle");
    t.columns = vec![
        display,
        Column::data("Parameter Fields", DataType::String),
        Column::data("Parameter Order", DataType::Int64),
    ];
    t.measures = vec![Measure::new("Kinds", "DISTINCTCOUNT(Toggle[Breakdown by])")];
    let model = Model {
        tables: vec![t],
        ..Model::default()
    };
    let mut engine = Engine::new(&model);
    engine
        .load_table(
            "Toggle",
            batch(vec![
                ("Breakdown by", texts(&["Region", "Category"])),
                (
                    "Parameter Fields",
                    texts(&["'Geo'[Region]", "'Item'[Category]"]),
                ),
                ("Parameter Order", ints(&[Some(0), Some(1)])),
            ]),
        )
        .unwrap();
    let snapshot = engine.snapshot();
    let ctx = FilterContext::new();
    for expr in [
        "DISTINCTCOUNT(Toggle[Breakdown by])",
        "COUNTBLANK(Toggle[Breakdown by])",
        "MIN(Toggle[Breakdown by])",
        "MAX(Toggle[Breakdown by])",
    ] {
        let err = evaluate_scalar(&snapshot, &model, expr, &ctx).unwrap_err();
        assert!(
            err.to_string().contains("is part of composite key"),
            "{expr}: {err}"
        );
    }
    // The storage-engine fast path falls back to the interpreter's error.
    let ectx = EvalContext::new(snapshot.clone(), Arc::new(model.clone()));
    assert!(
        ectx.evaluate_query("EVALUATE SUMMARIZECOLUMNS(Toggle[Parameter Order], \"K\", [Kinds])")
            .is_err()
    );
    assert_eq!(
        evaluate_scalar(
            &snapshot,
            &model,
            "DISTINCTCOUNT(Toggle[Parameter Fields])",
            &ctx
        )
        .unwrap(),
        i(2)
    );
    assert_eq!(
        evaluate_scalar(&snapshot, &model, "MAX(Toggle[Parameter Order])", &ctx).unwrap(),
        i(1)
    );
    assert_eq!(
        evaluate_scalar(
            &snapshot,
            &model,
            "COUNTROWS(VALUES(Toggle[Breakdown by]))",
            &ctx
        )
        .unwrap(),
        i(2)
    );
}

#[test]
fn a_filter_on_a_shown_column_leaves_out_the_combinations_without_data() {
    let mut facts = Table::new("Facts");
    facts.columns = vec![
        Column::data("Id", DataType::Int64),
        Column::data("Name", DataType::String),
        Column::data("Kind", DataType::String),
    ];
    let mut names = Table::new("Names");
    names.columns = vec![Column::data("Name", DataType::String)];
    let model = Model {
        tables: vec![facts, names],
        relationships: vec![Relationship::new(
            "names",
            ColumnRef::new("Facts", "Name"),
            ColumnRef::new("Names", "Name"),
        )],
        ..Model::default()
    };
    let ids: Vec<i64> = (0..3_000).collect();
    let of: Vec<String> = ids.iter().map(|n| format!("n{n}")).collect();
    let of: Vec<&str> = of.iter().map(String::as_str).collect();
    let kinds: Vec<&str> = ids
        .iter()
        .map(|n| if n % 3 == 0 { "a" } else { "b" })
        .collect();
    let mut engine = Engine::new(&model);
    engine
        .load_table("Names", batch(vec![("Name", texts(&of))]))
        .unwrap();
    engine
        .load_table(
            "Facts",
            batch(vec![
                (
                    "Id",
                    ints(&ids.iter().copied().map(Some).collect::<Vec<_>>()),
                ),
                ("Name", texts(&of)),
                ("Kind", texts(&kinds)),
            ]),
        )
        .unwrap();
    let ctx = EvalContext::new(engine.snapshot(), Arc::new(model));

    let table = ctx
        .evaluate_table(
            "SUMMARIZECOLUMNS(ROLLUPADDISSUBTOTAL(ROLLUPGROUP(Facts[Id], Names[Name], Facts[Kind]), \"t\"), \
             \"v\", CALCULATE(COUNTROWS(Facts), Facts[Kind] = \"a\"))",
        )
        .unwrap();

    assert_eq!(table.row_count(), 1_001);
}
