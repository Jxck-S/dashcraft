#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Static type inference (`pbi_dax::typing`) on the example model
//! (`AcmeOutfitters.SemanticModel`): literals, operators, functions,
//! measures, variables, calculated tables, circular references and the
//! expressions that have no static type.

mod common;

use common::data::reference_root;
use pbi_dax::{StaticColumn, static_scalar_type, static_table_columns};
use pbi_model::{Column, ColumnKind, DataType, Measure, Model};
use pretty_assertions::assert_eq;

use DataType::{Boolean, DateTime, Decimal, Double, Int64, String as Text};

/// The example's TMDL model, or `None` (after printing `SKIP`).
fn example_model() -> Option<Model> {
    let dir = reference_root().join("examples/acme-outfitters/AcmeOutfitters.SemanticModel");
    if !dir.is_dir() {
        println!("SKIP: {} missing", dir.display());
        return None;
    }
    Some(pbi_tmdl::load_model_from_dir(&dir).unwrap().model)
}

/// Asserts the static type of each `(expression, type)` as a calculated
/// column of `table`.
fn check(model: &Model, table: &str, cases: &[(&str, Option<DataType>)]) {
    for (expression, expected) in cases {
        assert_eq!(
            static_scalar_type(model, Some(table), expression),
            *expected,
            "{table}: {expression}"
        );
    }
}

/// `(name, type)` of a table expression's columns.
fn columns(model: &Model, expression: &str) -> Vec<(String, Option<DataType>)> {
    static_table_columns(model, expression)
        .unwrap_or_else(|| panic!("no columns for {expression}"))
        .into_iter()
        .map(|c| (c.name, c.data_type))
        .collect()
}

fn named(cols: &[(&str, DataType)]) -> Vec<(String, Option<DataType>)> {
    cols.iter()
        .map(|(n, t)| ((*n).to_string(), Some(t.clone())))
        .collect()
}

#[test]
fn literals_and_columns() {
    let Some(model) = example_model() else { return };
    check(
        &model,
        "Orders",
        &[
            ("1", Some(Int64)),
            ("1.5", Some(Double)),
            ("\"a\"", Some(Text)),
            ("TRUE", Some(Boolean)),
            ("TRUE()", Some(Boolean)),
            ("dt\"2024-01-31\"", Some(DateTime)),
            ("Orders[Quantity]", Some(Int64)),
            ("[Quantity]", Some(Int64)),
            ("Orders[Unit Price]", Some(Double)),
            ("Orders[Order Date]", Some(DateTime)),
            ("'Web Sessions'[Converted]", Some(Boolean)),
            ("Products[List Price]", Some(Decimal)),
            ("(Orders[Status])", Some(Text)),
        ],
    );
}

#[test]
fn arithmetic_follows_the_tabular_rules() {
    let Some(model) = example_model() else { return };
    check(
        &model,
        "Orders",
        &[
            ("Orders[Quantity] * 2", Some(Int64)),
            ("Orders[Quantity] + 1 - 3", Some(Int64)),
            ("Orders[Quantity] / 2", Some(Double)),
            ("Orders[Quantity] + Orders[Unit Price]", Some(Double)),
            ("Orders[Quantity] * 1.5", Some(Double)),
            ("2 ^ 2", Some(Double)),
            ("-Orders[Quantity]", Some(Int64)),
            ("+Orders[Unit Price]", Some(Double)),
            ("TRUE() + 1", Some(Int64)),
            ("RELATED(Products[Unit Cost]) + 1", Some(Decimal)),
            ("RELATED(Products[Unit Cost]) - 1.5", Some(Double)),
            (
                "Orders[Quantity] * RELATED(Products[Unit Cost])",
                Some(Decimal),
            ),
            ("RELATED(Products[Unit Cost]) * 1.5", Some(Decimal)),
            (
                "RELATED(Products[Unit Cost]) * RELATED(Products[List Price])",
                Some(Double),
            ),
            ("RELATED(Products[Unit Cost]) / 2", Some(Decimal)),
            ("2 / RELATED(Products[Unit Cost])", Some(Double)),
            (
                "RELATED(Products[Unit Cost]) / RELATED(Products[List Price])",
                Some(Double),
            ),
            ("Orders[Order Date] + 1", Some(DateTime)),
            ("Orders[Order Date] - 1", Some(DateTime)),
            ("1 + Orders[Order Date]", Some(DateTime)),
            ("Orders[Ship Date] - Orders[Order Date]", Some(DateTime)),
            ("1 - Orders[Order Date]", Some(Double)),
            ("BLANK() + 1", Some(Int64)),
            ("BLANK() + 1.5", Some(Double)),
            ("1 - BLANK()", Some(Int64)),
        ],
    );
}

#[test]
fn text_logic_and_comparisons() {
    let Some(model) = example_model() else { return };
    check(
        &model,
        "Orders",
        &[
            ("Orders[Status] & 1", Some(Text)),
            ("Orders[Quantity] & \"\"", Some(Text)),
            ("Orders[Quantity] > 1", Some(Boolean)),
            ("Orders[Status] = \"Completed\"", Some(Boolean)),
            (
                "Orders[Quantity] <> 1 && Orders[Discount] > 0",
                Some(Boolean),
            ),
            ("Orders[Quantity] = 1 || TRUE()", Some(Boolean)),
            ("NOT Orders[Quantity] > 1", Some(Boolean)),
            (
                "Orders[Status] IN {\"Completed\", \"Shipped\"}",
                Some(Boolean),
            ),
        ],
    );
}

#[test]
fn conditional_functions_take_the_common_type_of_their_results() {
    let Some(model) = example_model() else { return };
    check(
        &model,
        "Orders",
        &[
            ("IF(Orders[Quantity] > 1, 1, 2)", Some(Int64)),
            ("IF(Orders[Quantity] > 1, 1)", Some(Int64)),
            ("IF(Orders[Quantity] > 1, 1, 2.5)", Some(Double)),
            (
                "IF(Orders[Quantity] > 1, 1, RELATED(Products[Unit Cost]))",
                Some(Decimal),
            ),
            ("IF(Orders[Quantity] > 1, BLANK(), \"x\")", Some(Text)),
            ("IF(Orders[Quantity] > 1, 1, \"a\")", None),
            (
                "SWITCH(Orders[Quantity], 1, \"one\", 2, \"two\", \"many\")",
                Some(Text),
            ),
            ("SWITCH(TRUE(), Orders[Quantity] > 1, 1, 2)", Some(Int64)),
            ("SWITCH(Orders[Quantity], 1, 1, 2, 2.5)", Some(Double)),
            ("SWITCH(Orders[Quantity], 1, 1, \"x\")", None),
            (
                "COALESCE(Orders[Ship Date], Orders[Order Date])",
                Some(DateTime),
            ),
            ("COALESCE(Orders[Quantity], 0)", Some(Int64)),
            ("IFERROR(Orders[Quantity] / 0, 0)", Some(Double)),
            ("DIVIDE(Orders[Quantity], 2, 0)", Some(Double)),
        ],
    );
}

#[test]
fn aggregations_and_scalar_functions() {
    let Some(model) = example_model() else { return };
    check(
        &model,
        "Orders",
        &[
            ("SUM(Orders[Quantity])", Some(Int64)),
            ("SUM(Orders[Line Amount])", Some(Double)),
            ("SUM(Returns[Refund Amount])", Some(Decimal)),
            ("SUMX(Orders, Orders[Quantity] * 2)", Some(Int64)),
            (
                "SUMX(RELATEDTABLE(Returns), Returns[Refund Amount])",
                Some(Decimal),
            ),
            ("AVERAGE(Orders[Quantity])", Some(Double)),
            ("AVERAGE(Returns[Refund Amount])", Some(Decimal)),
            ("AVERAGEX(Orders, Orders[Quantity])", Some(Double)),
            ("AVERAGEX(Returns, Returns[Refund Amount])", Some(Decimal)),
            ("MIN(Orders[Order Date])", Some(DateTime)),
            ("MAX(Orders[Status])", Some(Text)),
            ("MAX(1, 2.5)", Some(Double)),
            ("MAXX(Orders, Orders[Status])", Some(Text)),
            ("MINX(Orders, Orders[Quantity])", Some(Int64)),
            ("COUNTROWS(Orders)", Some(Int64)),
            ("DISTINCTCOUNT(Orders[Customer ID])", Some(Int64)),
            ("CALCULATE(SUM(Orders[Quantity]))", Some(Int64)),
            (
                "CALCULATE(MAX(Orders[Order Date]), ALL(Orders))",
                Some(DateTime),
            ),
            ("RELATED(Products[Launch Date])", Some(DateTime)),
            (
                "LOOKUPVALUE(Products[List Price], Products[Product ID], Orders[Product ID])",
                Some(Decimal),
            ),
            (
                "LOOKUPVALUE(Products[List Price], Products[Product ID], Orders[Product ID], 0.5)",
                Some(Double),
            ),
            ("SELECTEDVALUE(Orders[Status])", Some(Text)),
            ("SELECTEDVALUE(Orders[Status], 1)", None),
            ("DATE(2024, 1, 31)", Some(DateTime)),
            ("TODAY()", Some(DateTime)),
            ("YEAR(Orders[Order Date])", Some(Int64)),
            (
                "DATEDIFF(Orders[Order Date], Orders[Ship Date], DAY)",
                Some(Int64),
            ),
            ("FORMAT(Orders[Order Date], \"yyyy\")", Some(Text)),
            ("VALUE(\"1\")", Some(Double)),
            ("INT(Orders[Unit Price])", Some(Int64)),
            ("ROUND(Orders[Unit Price], 0)", Some(Double)),
            ("ROUND(Orders[Quantity], 0)", Some(Double)),
            ("ROUNDUP(RELATED(Products[Unit Cost]), 2)", Some(Decimal)),
            ("ABS(Orders[Quantity])", Some(Int64)),
            ("MOD(Orders[Quantity], 2)", Some(Int64)),
            ("MOD(Orders[Unit Price], 2)", Some(Double)),
            ("CEILING(Orders[Unit Price], 1)", Some(Int64)),
            ("CEILING(Orders[Unit Price], 0.5)", Some(Double)),
            ("CONVERT(Orders[Quantity], DOUBLE)", Some(Double)),
            ("CONVERT(Orders[Quantity], STRING)", Some(Text)),
            ("ISBLANK(Orders[Ship Date])", Some(Boolean)),
            ("CONCATENATEX(Orders, Orders[Status], \",\")", Some(Text)),
            ("UPPER(Orders[Status])", Some(Text)),
            ("LEN(Orders[Status])", Some(Int64)),
        ],
    );
}

#[test]
fn measures_and_variables() {
    let Some(model) = example_model() else { return };
    check(
        &model,
        "Orders",
        &[
            ("[Total Sales]", Some(Double)),
            ("[Order Count]", Some(Int64)),
            ("[Units Sold]", Some(Int64)),
            ("[Sessions]", Some(Int64)),
            ("[Margin %]", Some(Double)),
            ("[Last Order Date]", Some(DateTime)),
            ("[Target]", Some(Decimal)),
            ("[Target Stretch]", Some(Decimal)),
            ("'Web Sessions'[Conversion Rate]", Some(Double)),
            ("[Order Count] * 2", Some(Int64)),
            ("VAR x = Orders[Quantity] RETURN x * 2", Some(Int64)),
            (
                "VAR a = Orders[Quantity] VAR b = a / 2 RETURN b",
                Some(Double),
            ),
            (
                "VAR t = FILTER(Orders, Orders[Quantity] > 1) RETURN MAXX(t, Orders[Order Date])",
                Some(DateTime),
            ),
            ("VAR s = \"a\" RETURN s & s", Some(Text)),
        ],
    );
}

#[test]
fn a_one_column_table_counts_as_its_value() {
    let Some(model) = example_model() else { return };
    check(
        &model,
        "Orders",
        &[
            ("VALUES(Stores[Region])", Some(Text)),
            ("{1}", Some(Int64)),
            ("Stores", None),
        ],
    );
}

#[test]
fn unknown_expressions_have_no_type() {
    let Some(model) = example_model() else { return };
    check(
        &model,
        "Orders",
        &[
            ("Orders[Nope]", None),
            ("[Nope]", None),
            ("NOPE(1)", None),
            ("SUM(Orders[Quantity], 1)", None),
            ("1 +", None),
            ("", None),
            ("BLANK()", None),
            ("BLANK() * 2", None),
            ("\"1\" + 1", None),
            ("VAR x = 1 RETURN y", None),
        ],
    );
    assert_eq!(
        static_scalar_type(&model, None, "[Total Sales]"),
        Some(Double)
    );
    assert_eq!(
        static_scalar_type(&model, None, "Orders[Quantity]"),
        Some(Int64)
    );
    assert_eq!(static_scalar_type(&model, Some("Nope"), "1"), Some(Int64));
}

#[test]
fn circular_references_have_no_type() {
    let Some(mut model) = example_model() else {
        return;
    };
    let orders = model.table_mut("Orders").unwrap();
    for (name, expression) in [("A", "[B] + 1"), ("B", "[A] * 2"), ("C", "[C]")] {
        orders.measures.push(Measure {
            name: name.into(),
            expression: expression.into(),
            ..Measure::default()
        });
    }
    orders.columns.push(Column {
        name: "Self".into(),
        data_type: DataType::Automatic,
        kind: ColumnKind::Calculated {
            expression: "Orders[Self] + 1".into(),
        },
        ..Column::default()
    });
    check(
        &model,
        "Orders",
        &[
            ("[A]", None),
            ("[B]", None),
            ("[C]", None),
            ("Orders[Self]", None),
            ("Orders[Quantity] + 1", Some(Int64)),
        ],
    );
}

#[test]
fn automatic_calculated_columns_are_typed_from_their_formula() {
    let Some(mut model) = example_model() else {
        return;
    };
    let orders = model.table_mut("Orders").unwrap();
    for c in &mut orders.columns {
        if c.name == "Days To Ship" || c.name == "Order Size" {
            c.data_type = DataType::Automatic;
        }
    }
    orders.columns.push(Column {
        name: "Twice".into(),
        data_type: DataType::Automatic,
        kind: ColumnKind::Calculated {
            expression: "Orders[Days To Ship] * 2".into(),
        },
        ..Column::default()
    });
    check(
        &model,
        "Orders",
        &[
            ("Orders[Days To Ship]", Some(Int64)),
            ("Orders[Order Size]", Some(Text)),
            ("Orders[Twice]", Some(Int64)),
            ("Orders[Twice] / 2", Some(Double)),
        ],
    );
}

/// Every calculated column of the example declares the type its formula
/// has, except `Orders[Line Cost]`: integer × currency is a currency in
/// Analysis Services, while the synthetic example declares a double.
#[test]
fn example_calculated_columns_match_their_declared_types() {
    let Some(model) = example_model() else { return };
    let mut checked = 0;
    for table in &model.tables {
        for column in &table.columns {
            let ColumnKind::Calculated { expression } = &column.kind else {
                continue;
            };
            let inferred = static_scalar_type(&model, Some(&table.name), expression);
            if (table.name.as_str(), column.name.as_str()) == ("Orders", "Line Cost") {
                assert_eq!(inferred, Some(Decimal));
            } else {
                assert_eq!(
                    inferred,
                    Some(column.data_type.clone()),
                    "{}[{}]",
                    table.name,
                    column.name
                );
            }
            checked += 1;
        }
    }
    assert!(checked >= 10, "only {checked} calculated columns");
}

#[test]
fn example_calculated_tables_match_their_declared_columns() {
    let Some(model) = example_model() else { return };
    for name in ["Date", "Products Never Sold"] {
        let table = model.table(name).unwrap();
        let expression = table.calculated_expression().unwrap();
        let declared: Vec<(String, Option<DataType>)> = table
            .columns
            .iter()
            .filter(|c| matches!(c.kind, ColumnKind::CalculatedTableColumn { .. }))
            .map(|c| (c.name.clone(), Some(c.data_type.clone())))
            .collect();
        assert!(!declared.is_empty(), "{name}");
        assert_eq!(columns(&model, expression), declared, "{name}");
    }
}

#[test]
fn table_functions_type_their_columns() {
    let Some(model) = example_model() else { return };
    assert_eq!(
        static_table_columns(&model, "DISTINCT(Orders[Status])").unwrap(),
        vec![StaticColumn {
            table: Some("Orders".into()),
            name: "Status".into(),
            data_type: Some(Text),
        }]
    );
    let cases: &[(&str, &[(&str, DataType)])] = &[
        ("VALUES(Products[List Price])", &[("List Price", Decimal)]),
        (
            "ADDCOLUMNS(VALUES('Web Sessions'[Device]), \"Pages\", \
             CALCULATE(SUM('Web Sessions'[Pages Viewed])), \"Share\", \
             DIVIDE(CALCULATE([Sessions]), [Sessions (All Devices)]))",
            &[("Device", Text), ("Pages", Int64), ("Share", Double)],
        ),
        (
            "SELECTCOLUMNS(Orders, \"Q\", Orders[Quantity] * 2, Orders[Status])",
            &[("Q", Int64), ("Status", Text)],
        ),
        (
            "SUMMARIZECOLUMNS(Stores[Region], \"Sales\", [Total Sales])",
            &[("Region", Text), ("Sales", Double)],
        ),
        (
            "SUMMARIZE(Orders, Orders[Status], \"Units\", SUM(Orders[Quantity]))",
            &[("Status", Text), ("Units", Int64)],
        ),
        (
            "GROUPBY(Orders, Orders[Status], \"Q\", SUMX(CURRENTGROUP(), Orders[Quantity]))",
            &[("Status", Text), ("Q", Int64)],
        ),
        (
            "CALENDAR(DATE(2024, 1, 1), DATE(2024, 12, 31))",
            &[("Date", DateTime)],
        ),
        ("CALENDARAUTO()", &[("Date", DateTime)]),
        ("GENERATESERIES(1, 10, 1)", &[("Value", Int64)]),
        ("GENERATESERIES(1, 10, 0.5)", &[("Value", Double)]),
        ("{1, 2, 3}", &[("Value", Int64)]),
        (
            "{(1, \"a\"), (2.5, \"b\")}",
            &[("Value1", Double), ("Value2", Text)],
        ),
        ("ROW(\"A\", 1, \"B\", \"x\")", &[("A", Int64), ("B", Text)]),
        (
            "UNION(VALUES(Stores[Region]), VALUES(Customers[State]))",
            &[("Region", Text)],
        ),
        (
            "DATATABLE(\"N\", INTEGER, \"S\", STRING, {{1, \"a\"}})",
            &[("N", Int64), ("S", Text)],
        ),
        (
            "CROSSJOIN(VALUES(Stores[Region]), VALUES(Products[Category]))",
            &[("Region", Text), ("Category", Text)],
        ),
        (
            "TOPN(3, VALUES(Stores[Square Feet]), Stores[Square Feet])",
            &[("Square Feet", Int64)],
        ),
        (
            "FILTER(VALUES(Orders[Order Date]), Orders[Order Date] > DATE(2024, 1, 1))",
            &[("Order Date", DateTime)],
        ),
        (
            "VAR t = VALUES(Stores[Region]) RETURN ADDCOLUMNS(t, \"Len\", LEN(Stores[Region]))",
            &[("Region", Text), ("Len", Int64)],
        ),
    ];
    for (expression, expected) in cases {
        assert_eq!(columns(&model, expression), named(expected), "{expression}");
    }
}

#[test]
fn whole_tables_keep_their_model_columns() {
    let Some(model) = example_model() else { return };
    let products = model.table("Products").unwrap();
    let expected: Vec<(String, Option<DataType>)> = products
        .columns
        .iter()
        .filter(|c| !matches!(c.kind, ColumnKind::RowNumber))
        .map(|c| (c.name.clone(), Some(c.data_type.clone())))
        .collect();
    assert_eq!(columns(&model, "Products"), expected);
    assert_eq!(
        columns(&model, "FILTER(Products, Products[List Price] > 10)"),
        expected
    );
    assert_eq!(columns(&model, "'Products Never Sold'").len(), 4);
}

#[test]
fn unknown_table_expressions_have_no_columns() {
    let Some(model) = example_model() else { return };
    for expression in [
        "1 + 1",
        "VALUES(Stores[Nope])",
        "Nope",
        "NOPE()",
        "FILTER(",
        "",
    ] {
        assert_eq!(
            static_table_columns(&model, expression),
            None,
            "{expression}"
        );
    }
    assert_eq!(
        columns(
            &model,
            "ADDCOLUMNS(VALUES(Stores[Region]), \"X\", 1 & 1 + \"a\")"
        ),
        vec![
            ("Region".to_string(), Some(Text)),
            ("X".to_string(), Some(Text)),
        ]
    );
    assert_eq!(
        columns(&model, "ADDCOLUMNS(VALUES(Stores[Region]), \"X\", NOPE())"),
        vec![("Region".to_string(), Some(Text)), ("X".to_string(), None)]
    );
}

#[test]
fn deep_nesting_does_not_overflow() {
    let Some(model) = example_model() else { return };
    let deep = format!("{}1{}", "(".repeat(5000), ")".repeat(5000));
    let _ = static_scalar_type(&model, Some("Orders"), &deep);
    let sum = vec!["1"; 200].join(" + ");
    assert_eq!(
        static_scalar_type(&model, Some("Orders"), &sum),
        Some(Int64)
    );
    let sum = vec!["1"; 5000].join(" + ");
    let _ = static_scalar_type(&model, Some("Orders"), &sum);
    let mut model = model;
    let orders = model.table_mut("Orders").unwrap();
    for i in 0..2000 {
        orders.measures.push(Measure {
            name: format!("Chain {i}"),
            expression: format!("[Chain {}] + 1", i + 1),
            ..Measure::default()
        });
    }
    orders.measures.push(Measure {
        name: "Chain 2000".into(),
        expression: "1".into(),
        ..Measure::default()
    });
    let _ = static_scalar_type(&model, Some("Orders"), "[Chain 0]");
}
