#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Which true/false filters `CALCULATE` takes and what they give, as answered by the
//! Power BI service (`executeQueries`) for the made-up tables below.

mod common;

use std::sync::Arc;

use common::data::{batch, ints};
use pbi_dax::EvalContext;
use pbi_engine::{Engine, Value};
use pbi_model::{Column, DataType, Measure, Model, Table};

/// A filter, the filter around it, and the sum of `Pairs[A]` that the service gives.
const ANSWERS: &[(&str, &str, Option<i64>)] = &[
    ("Pairs[A] < MIN(Limits[Key])", "ALL(Pairs)", Some(4)),
    ("Pairs[A] < MIN(Limits[Key])", "Limits[Key] = 7", Some(9)),
    ("Pairs[A] < MAX(Limits[Key])", "Pairs[A] = 8", Some(9)),
    ("Pairs[A] < MAX(Limits[Key])", "Pairs[B] = 9", Some(5)),
    (
        "Pairs[A] < MAX(Limits[Key]) && Pairs[B] > 2",
        "Pairs[B] = 1",
        Some(8),
    ),
    (
        "Pairs[A] + 1 = SELECTEDVALUE(Limits[Key])",
        "Limits[Key] = 4",
        Some(3),
    ),
    (
        "Pairs[A] < MAX(Limits[Key]) + MAX(Pairs[B])",
        "Pairs[B] = 9",
        Some(5),
    ),
    ("Pairs[A] < MAX(Pairs[B])", "Pairs[B] = 9", Some(5)),
    (
        "Pairs[A] IN {MIN(Limits[Key]) - 1, 8}",
        "ALL(Pairs)",
        Some(11),
    ),
    (
        "KEEPFILTERS(Pairs[A] < MAX(Limits[Key]))",
        "Pairs[A] > 2",
        Some(8),
    ),
    (
        "Pairs[A] > DAY(DATE(2020, 1, MIN(Limits[Key])))",
        "ALL(Pairs)",
        Some(13),
    ),
    (
        "Pairs[A] < SUMX(Limits, Limits[Key])",
        "Limits[Key] = 4",
        Some(4),
    ),
    (
        "Pairs[A] < MAXX(Limits, [Key] - 1)",
        "Pairs[B] = 9",
        Some(5),
    ),
    (
        "Pairs[A] < MAXX(FILTER(ALL(Limits), Limits[Key] < 6), Limits[Key])",
        "Limits[Key] = 7",
        Some(4),
    ),
    (
        "Pairs[A] < IF(FALSE(), MAX(Limits[Key]), Pairs[B])",
        "ALL(Pairs)",
        Some(6),
    ),
    (
        "Pairs[A] < MAXX(ADDCOLUMNS(VALUES(Limits[Key]), \"Half\", Limits[Key] / 2), [Half])",
        "ALL(Pairs)",
        Some(4),
    ),
    (
        "Pairs[A] < MAXX(SELECTCOLUMNS(Limits, \"K\", Limits[Key]), [K])",
        "Limits[Key] = 4",
        Some(4),
    ),
    (
        "Pairs[A] < MAXX(CROSSJOIN(ALL(Pairs[B]), Limits), Pairs[B] - Limits[Key])",
        "ALL(Pairs)",
        Some(4),
    ),
    ("Pairs[A] < MAXX(Pairs, Pairs[B])", "Pairs[B] = 9", Some(5)),
    (
        "Pairs[A] < MAXX(SELECTCOLUMNS(Limits, Limits[Key]), Limits[Key])",
        "Limits[Key] = 4",
        Some(4),
    ),
    (
        "Pairs[A] <= COUNTROWS(UNION(VALUES(Limits[Key]), VALUES(Limits[Key])))",
        "ALL(Pairs)",
        Some(4),
    ),
    (
        "Pairs[A] < MINX(UNION(VALUES(Limits[Key]), {5}), [Key])",
        "ALL(Pairs)",
        Some(4),
    ),
    (
        "Pairs[A] < MAXX(GENERATE(Limits, {1, 2}), Limits[Key] - [Value])",
        "Limits[Key] = 7",
        Some(9),
    ),
    ("Pairs[A] < MAXX({2, 4}, [Value])", "Pairs[B] = 3", Some(3)),
    (
        "Pairs[A] > PERCENTILEX.INC(Limits, Limits[Key], 0.5)",
        "ALL(Pairs)",
        Some(8),
    ),
    (
        "FORMAT(Pairs[A], \"0\") = CONCATENATEX(Limits, Limits[Key] + 1, \"\")",
        "Limits[Key] = 7",
        Some(8),
    ),
    ("Pairs[A] IN VALUES(Limits[Key])", "ALL(Pairs)", None),
    (
        "Pairs[A] < MAXX(DATATABLE(\"x\", INTEGER, {{4}}), [x])",
        "ALL(Pairs)",
        Some(4),
    ),
    ("Pairs[A] IN VALUES(Pairs[B])", "ALL(Pairs)", Some(4)),
    (
        "Pairs[A] < MAXX(TREATAS({4}, Limits[Key]), Limits[Key])",
        "ALL(Pairs)",
        Some(4),
    ),
    (
        "Pairs[A] < MAXX(SUMMARIZE(Limits, Limits[Key]), Limits[Key])",
        "ALL(Pairs)",
        Some(9),
    ),
    (
        "Pairs[A] < RANKX(Limits, Limits[Key], 5)",
        "ALL(Pairs)",
        Some(1),
    ),
    (
        "Pairs[A] + 1 IN VALUES(Limits[Key])",
        "Limits[Key] = 4",
        Some(3),
    ),
    ("Pairs[A] + 1 IN VALUES(Limits[Key])", "ALL(Pairs)", Some(3)),
    ("NOT Pairs[A] IN VALUES(Pairs[B])", "ALL(Pairs)", Some(13)),
    ("Pairs[A] IN VALUES(Pairs[B])", "Pairs[B] = 9", None),
    (
        "Pairs[A] + 1 IN DISTINCT(Limits[Key])",
        "ALL(Pairs)",
        Some(3),
    ),
    (
        "Pairs[A] + 1 IN ALL(Limits[Key])",
        "Limits[Key] = 4",
        Some(3),
    ),
    ("Pairs[A] + 1 IN Limits", "ALL(Pairs)", Some(3)),
    (
        "Pairs[A] IN UNION(VALUES(Pairs[B]), VALUES(Limits[Key]))",
        "ALL(Pairs)",
        Some(4),
    ),
    (
        "Pairs[A] IN GENERATESERIES(1, MIN(Limits[Key]))",
        "ALL(Pairs)",
        Some(4),
    ),
    (
        "Pairs[A] + 1 IN CALCULATETABLE(VALUES(Limits[Key]), Limits[Key] = 4)",
        "ALL(Pairs)",
        Some(3),
    ),
    (
        "Pairs[A] + 1 IN TREATAS({4}, Limits[Key])",
        "ALL(Pairs)",
        Some(3),
    ),
    (
        "CONTAINSROW(VALUES(Limits[Key]), Pairs[A] + 1)",
        "ALL(Pairs)",
        Some(3),
    ),
    ("Pairs[A] < VALUES(Limits[Key])", "Limits[Key] = 4", Some(4)),
    (
        "Pairs[A] < DIVIDE(MAX(Limits[Key]), 2)",
        "ALL(Pairs)",
        Some(4),
    ),
    (
        "Pairs[A] < MAXX(Limits, LOOKUPVALUE(Limits[Key], Limits[Key], 4))",
        "ALL(Pairs)",
        Some(4),
    ),
    (
        "IF(ISEMPTY(Limits), Pairs[A] < 2, Pairs[A] < 4)",
        "ALL(Pairs)",
        Some(4),
    ),
    (
        "IF(HASONEVALUE(Limits[Key]), Pairs[A] < 2, Pairs[A] < 4)",
        "Limits[Key] = 4",
        Some(1),
    ),
    (
        "IF(ISFILTERED(Limits[Key]), Pairs[A] < 2, Pairs[A] < 4)",
        "Limits[Key] = 4",
        Some(1),
    ),
    (
        "IF(ISCROSSFILTERED(Limits[Key]), Pairs[A] < 2, Pairs[A] < 4)",
        "Limits[Key] = 4",
        Some(1),
    ),
    (
        "IF(HASONEFILTER(Limits[Key]), Pairs[A] < 2, Pairs[A] < 4)",
        "Limits[Key] = 4",
        Some(1),
    ),
    (
        "Pairs[A] < RANKX(Limits, Limits[Key], 5, ASC)",
        "ALL(Pairs)",
        Some(1),
    ),
    ("Pairs[A] < MEDIAN(Limits[Key])", "ALL(Pairs)", Some(9)),
    (
        "Pairs[A] < DISTINCTCOUNT(Limits[Key])",
        "ALL(Pairs)",
        Some(1),
    ),
    (
        "Pairs[A] < MAXX(GENERATESERIES(1, 4), [Value])",
        "ALL(Pairs)",
        Some(4),
    ),
    ("Pairs[A] < MAXX(ROW(\"x\", 4), [x])", "ALL(Pairs)", Some(4)),
    (
        "Pairs[A] < MAXX(TOPN(1, Limits, Limits[Key], ASC), Limits[Key])",
        "ALL(Pairs)",
        Some(4),
    ),
    (
        "Pairs[A] < MAXX(CALCULATETABLE(Limits, Limits[Key] = 4), Limits[Key])",
        "ALL(Pairs)",
        Some(4),
    ),
    (
        "Pairs[A] < MAXX(Limits, CALCULATE(MAX(Limits[Key])))",
        "ALL(Pairs)",
        Some(9),
    ),
    ("Pairs[A] < MAXX(Limits, [Top key])", "ALL(Pairs)", Some(9)),
    ("Pairs[A] < SUMX(Limits, [Top key])", "ALL(Pairs)", Some(17)),
    ("Pairs[A] < Pairs[B]", "ALL(Pairs)", Some(6)),
    (
        "Pairs[A] < SUM(Limits[Key]) - SUMX(Limits, Limits[Key] / 2)",
        "ALL(Pairs)",
        Some(9),
    ),
    (
        "Pairs[A] < STDEVX.P(Limits, Limits[Key])",
        "ALL(Pairs)",
        Some(1),
    ),
    (
        "Pairs[A] < SELECTEDVALUE(Limits[Key], MAX(Pairs[B]))",
        "ALL(Pairs)",
        Some(17),
    ),
    (
        "Pairs[A] < SELECTEDVALUE(Limits[Key], 5)",
        "ALL(Pairs)",
        Some(4),
    ),
    ("Pairs[A] < MAX(MIN(Limits[Key]), 5)", "ALL(Pairs)", Some(4)),
    ("Pairs[A] < MAX(Pairs[B], 5)", "ALL(Pairs)", Some(9)),
    (
        "Pairs[A] < MAXX(FILTER(Pairs, Pairs[B] < MAX(Limits[Key])), Pairs[A])",
        "ALL(Pairs)",
        Some(9),
    ),
    (
        "Pairs[A] < PRODUCTX(Limits, Limits[Key]) / 4",
        "Limits[Key] = 7",
        Some(1),
    ),
    ("Pairs[A] < SUMX(Pairs, [B])", "ALL(Pairs)", Some(17)),
];

/// Whole expressions and what the service gives.
const EXPRESSIONS: &[(&str, i64)] = &[
    (
        "VAR low = FILTER(Limits, Limits[Key] < 6) RETURN CALCULATE(SUM(Pairs[A]), Pairs[A] < MAXX(low, Limits[Key]))",
        4,
    ),
    (
        "SUMX(Limits, CALCULATE(SUM(Pairs[A]), Pairs[A] < MAXX(Pairs, Limits[Key])))",
        13,
    ),
    (
        "SUMX(Pairs, CALCULATE(SUM(Pairs[A]), ALL(Pairs), Pairs[A] < EARLIER(Pairs[A])))",
        14,
    ),
    (
        "VAR t = VALUES(Limits[Key]) RETURN CALCULATE(SUM(Pairs[A]), Pairs[A] + 1 IN t)",
        3,
    ),
    (
        "SUMX(Limits, VAR k = Limits[Key] RETURN CALCULATE(SUM(Pairs[A]), Pairs[A] < k))",
        13,
    ),
];

/// Filters that the service refuses.
const REFUSED: &[&str] = &[
    "Pairs[A] < MAXX(SELECTCOLUMNS(Pairs, \"K\", Pairs[A]), Pairs[A])",
    "Pairs[A] <= MAXX(SELECTCOLUMNS(Pairs, \"K\", Pairs[A]), Pairs[A])",
    "Pairs[A] >= COUNTROWS(FILTER(Limits, Limits[Key] > Pairs[A]))",
    "Pairs[A] + SUMX(Limits, IF(Limits[Key] < Pairs[B], 1)) = 7",
    "Pairs[A] < SELECTEDVALUE(Limits[Key], Pairs[B])",
    "Pairs[A] < LOOKUPVALUE(Limits[Key], Limits[Key], 4)",
    "Pairs[A] < Limits[Key]",
    "Pairs[A] < MIN(Limits[Key], 4)",
    "Pairs[A] < SELECTEDVALUE(Pairs[B], Limits[Key])",
    "Pairs[A] < SUMX(Pairs, Limits[Key])",
    "Pairs[A] < RELATED(Limits[Key])",
    "Pairs[A] < CALCULATE(MAX(Limits[Key]), Pairs[B] = 9)",
    "MAX(Limits[Key]) > 3",
    "ISEMPTY(FILTER(Limits, Limits[Key] < Pairs[A]))",
    "Pairs[A] + 1 IN FILTER(ALL(Limits[Key]), Limits[Key] < 6)",
    "Pairs[A] + 1 IN FILTER(ALL(Limits[Key]), Limits[Key] > Pairs[A])",
    "Pairs[A] + 1 IN SELECTCOLUMNS(Limits, \"K\", Limits[Key])",
    "Pairs[A] IN SELECTCOLUMNS(Limits, \"K\", Limits[Key] - 1)",
    "Pairs[A] + 1 IN TOPN(1, Limits, Limits[Key], ASC)",
    "Pairs[A] + 1 IN SUMMARIZE(Limits, Limits[Key])",
    "CONTAINS(Limits, Limits[Key], Pairs[A] + 1)",
    "VAR low = TOPN(1, Limits, Limits[Key], ASC) VAR most = MAXX(low, Limits[Key]) RETURN Pairs[A] < most",
    "VAR n = Pairs[A] RETURN n < MAX(Limits[Key])",
    "VAR n = MIN(Limits[Key]) RETURN Pairs[A] < n",
    "VAR n = Pairs[A] RETURN n < MAXX(Limits, Limits[Key] - n)",
    "Pairs[A] < COUNTROWS(FILTER(Limits, Limits[Key] > 3))",
    "IF(ISEMPTY(FILTER(Limits, Limits[Key] > 9)), Pairs[A] < 2, Pairs[A] < 4)",
    "Pairs[A] < RANKX(Limits, Limits[Key], Pairs[B])",
    "Pairs[A] < RANKX(ALL(Pairs), Pairs[B])",
    "Pairs[A] < COUNTROWS(EXCEPT(ALL(Limits), VALUES(Limits[Key])))",
    "Pairs[A] < FIRSTNONBLANK(Limits[Key], 1)",
    "COUNTROWS(Pairs) > 3",
];

fn made_up() -> EvalContext {
    let mut pairs = Table::new("Pairs");
    pairs.columns = vec![
        Column::data("A", DataType::Int64),
        Column::data("B", DataType::Int64),
    ];
    pairs.measures = vec![Measure::new("Top key", "MAX(Limits[Key])")];
    let mut limits = Table::new("Limits");
    limits.columns = vec![Column::data("Key", DataType::Int64)];
    let model = Model {
        tables: vec![pairs, limits],
        ..Model::default()
    };
    let numbers = |of: &[i64]| ints(&of.iter().copied().map(Some).collect::<Vec<_>>());
    let mut engine = Engine::new(&model);
    let columns = vec![("A", numbers(&[1, 3, 5, 8])), ("B", numbers(&[2, 3, 9, 1]))];
    engine.load_table("Pairs", batch(columns)).unwrap();
    engine
        .load_table("Limits", batch(vec![("Key", numbers(&[4, 7]))]))
        .unwrap();
    EvalContext::new(engine.snapshot(), Arc::new(model))
}

fn sum(filter: &str, outer: &str) -> String {
    format!("CALCULATE(CALCULATE(SUM(Pairs[A]), {filter}), {outer})")
}

#[test]
fn a_filter_gives_what_the_power_bi_service_gives() {
    let ctx = made_up();
    let mut wrong = Vec::new();

    for (filter, outer, expected) in ANSWERS {
        let expected = expected.map_or(Value::Blank, Value::Integer);
        let given = ctx.evaluate_scalar(&sum(filter, outer));
        if given.as_ref().ok() != Some(&expected) {
            wrong.push(format!("{filter} in {outer}: {given:?}, not {expected:?}"));
        }
    }
    for (expression, expected) in EXPRESSIONS {
        let given = ctx.evaluate_scalar(expression);
        if given.as_ref().ok() != Some(&Value::Integer(*expected)) {
            wrong.push(format!("{expression}: {given:?}, not {expected}"));
        }
    }

    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_filter_the_power_bi_service_refuses_is_an_error() {
    let ctx = made_up();

    let taken: Vec<&str> = REFUSED
        .iter()
        .copied()
        .filter(|filter| ctx.evaluate_scalar(&sum(filter, "ALL(Pairs)")).is_ok())
        .collect();

    assert!(taken.is_empty(), "{}", taken.join("\n"));
}
