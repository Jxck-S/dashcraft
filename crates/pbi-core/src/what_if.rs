//! Numeric range ("what-if") parameters (Power BI Desktop's Modeling → New
//! parameter → Numeric range, M11.3).
//!
//! A what-if parameter is a calculated table of evenly spaced numbers and a
//! measure that returns the number selected in it:
//!
//! ```text
//! table Discount
//!     measure 'Discount Value' = SELECTEDVALUE('Discount'[Discount], 10)
//!     column Discount            -- sourceColumn: [Value]
//!     partition Discount = calculated
//!         source = GENERATESERIES(0, 50, 5)
//! ```
//!
//! The column is named after the parameter, reads `[Value]` (the column of
//! `GENERATESERIES`), is not summarized (`SummarizationSetBy = User`) and has
//! the JSON extended property `ParameterMetadata` (`{"version":0}`). A whole
//! number parameter has the format `0`; a fixed decimal one generates
//! `CURRENCY` values.
//!
//! Evidence: the Microsoft "Regional Sales" sample (a PBIX) holds a what-if
//! table in this shape (column type, format, `[Value]`, the annotation, the
//! `GENERATESERIES` source and a `SELECTEDVALUE` measure, which its author
//! moved to another table). Its converted model has no `ParameterMetadata`;
//! the `{"version":0}` value, the measure's home table, the
//! `CURRENCY(…)` arguments of a fixed decimal parameter and the absence of a
//! format for decimal ones follow Desktop's documented behaviour but are
//! not verified against a Desktop-saved file (GT-4). Reading therefore does
//! not need the extended property: a calculated table whose expression is
//! `GENERATESERIES` over number literals is a what-if parameter.

use pbi_dax::{Expr, ExprKind, Number, UnaryOp, parse_expression};
use pbi_model::names::{is_valid_object_name, names_eq};
use pbi_model::{
    Annotation, Column, ColumnKind, DataType, Measure, Model, Partition, PartitionMode,
    PartitionSource, SummarizeBy, Table, set_json_extended_property,
};
use serde_json::json;

/// The extended property marking a what-if parameter's column.
pub const PARAMETER_METADATA: &str = "ParameterMetadata";
/// Most values Power BI Desktop shows in a what-if slicer; it samples a
/// parameter with more evenly (Microsoft Learn, "Create and use what-if
/// parameters"). DashCraft creates such a parameter with a warning.
pub const DESKTOP_VALUE_LIMIT: usize = 1_000;
/// Most values DashCraft creates in one parameter.
pub const MAX_VALUES: usize = 100_000;
/// Largest magnitude of a minimum, maximum, increment or default.
pub const MAX_MAGNITUDE: f64 = 1e15;
/// The source column of `GENERATESERIES`'s result.
pub const SOURCE_COLUMN: &str = "[Value]";

/// An invalid what-if definition, or a table that is not a what-if
/// parameter.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct WhatIfError(pub String);

fn err<T>(message: impl Into<String>) -> Result<T, WhatIfError> {
    Err(WhatIfError(message.into()))
}

/// The data type of a what-if parameter (Desktop's three choices).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WhatIfDataType {
    /// Whole number (`int64`, format `0`).
    #[default]
    Whole,
    /// Decimal number (`double`).
    Decimal,
    /// Fixed decimal number (`decimal`, at most four decimals).
    Fixed,
}

impl WhatIfDataType {
    /// The column's data type.
    pub fn data_type(self) -> DataType {
        match self {
            Self::Whole => DataType::Int64,
            Self::Decimal => DataType::Double,
            Self::Fixed => DataType::Decimal,
        }
    }

    /// The what-if data type of a column's data type (`None` for a
    /// non-numeric type).
    pub fn of(data_type: &DataType) -> Option<Self> {
        match data_type {
            DataType::Int64 => Some(Self::Whole),
            DataType::Double => Some(Self::Decimal),
            DataType::Decimal => Some(Self::Fixed),
            _ => None,
        }
    }

    /// `whole`, `decimal` or `fixed`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Whole => "whole",
            Self::Decimal => "decimal",
            Self::Fixed => "fixed",
        }
    }
}

/// The range and default of a what-if parameter.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WhatIfDefinition {
    pub data_type: WhatIfDataType,
    pub minimum: f64,
    pub maximum: f64,
    pub increment: f64,
    /// The measure's value when no single value is selected (`None`: the
    /// measure returns blank).
    pub default: Option<f64>,
}

impl WhatIfDefinition {
    /// The number of values the parameter holds (`(max − min) / increment`,
    /// rounded down, plus one; 0 for an invalid range).
    pub fn value_count(&self) -> f64 {
        let n = ((self.maximum - self.minimum) / self.increment + 1e-9).floor() + 1.0;
        if n.is_finite() && n > 0.0 { n } else { 0.0 }
    }
}

/// A what-if parameter read from a model.
#[derive(Debug, Clone, PartialEq)]
pub struct WhatIfParameter {
    /// The table's name.
    pub table: String,
    /// The value column (`sourceColumn: [Value]`).
    pub column: String,
    /// The measure's home table and name (`SELECTEDVALUE` of the column),
    /// when the model has one.
    pub measure: Option<(String, String)>,
    pub definition: WhatIfDefinition,
}

fn has_decimals(v: f64, places: i32) -> bool {
    let scaled = v * 10f64.powi(places);
    (scaled - scaled.round()).abs() > 1e-6 * scaled.abs().max(1.0)
}

/// Checks a definition and returns its value count.
///
/// # Errors
/// A value that is not a finite number of at most 10¹⁵, a minimum above the
/// maximum, an increment of 0 or less, a whole-number parameter with a
/// fraction, a fixed decimal one with more than four decimals, a default
/// outside the range, or more than [`MAX_VALUES`] values.
pub fn validate(def: &WhatIfDefinition) -> Result<usize, WhatIfError> {
    let numbers = [
        ("minimum", Some(def.minimum)),
        ("maximum", Some(def.maximum)),
        ("increment", Some(def.increment)),
        ("default", def.default),
    ];
    for (what, v) in numbers {
        let Some(v) = v else { continue };
        if !v.is_finite() {
            return err(format!("the {what} is not a number"));
        }
        if v.abs() > MAX_MAGNITUDE {
            return err(format!("the {what} is too large"));
        }
        match def.data_type {
            WhatIfDataType::Whole if v.fract() != 0.0 => {
                return err(format!(
                    "the {what} must be a whole number for a whole number parameter"
                ));
            }
            WhatIfDataType::Fixed if has_decimals(v, 4) => {
                return err(format!(
                    "the {what} has more than four decimals (fixed decimal number)"
                ));
            }
            _ => {}
        }
    }
    if def.minimum > def.maximum {
        return err("the minimum is greater than the maximum");
    }
    if def.increment <= 0.0 {
        return err("the increment must be greater than 0");
    }
    if let Some(d) = def.default
        && !(def.minimum..=def.maximum).contains(&d)
    {
        return err("the default is outside the range from the minimum to the maximum");
    }
    if def.data_type == WhatIfDataType::Fixed && (def.increment * 1e4).round() == 0.0 {
        return err("the increment must be at least 0.0001 (fixed decimal number)");
    }
    let quotient = (def.maximum - def.minimum) / def.increment;
    if !quotient.is_finite() || quotient + 1.0 > MAX_VALUES as f64 {
        return err(format!(
            "the parameter would have more than {MAX_VALUES} values; at most {MAX_VALUES} are allowed (raise the increment)"
        ));
    }
    let count = def.value_count();
    if count > MAX_VALUES as f64 {
        return err(format!(
            "the parameter would have {count} values; at most {MAX_VALUES} are allowed (raise the increment)"
        ));
    }
    Ok(count as usize)
}

/// `v` as a DAX number literal: `20`, `-80`, `0.05`.
pub fn dax_number(v: f64) -> String {
    if v == 0.0 {
        "0".to_owned()
    } else {
        format!("{v}")
    }
}

/// The table expression: `GENERATESERIES(0, 50, 5)`, with `CURRENCY(…)`
/// arguments for a fixed decimal parameter.
pub fn expression(def: &WhatIfDefinition) -> String {
    let arg = |v: f64| match def.data_type {
        WhatIfDataType::Fixed => format!("CURRENCY({})", dax_number(v)),
        _ => dax_number(v),
    };
    format!(
        "GENERATESERIES({}, {}, {})",
        arg(def.minimum),
        arg(def.maximum),
        arg(def.increment)
    )
}

/// `'Table'[Column]`, the table always quoted.
fn column_ref(table: &str, column: &str) -> String {
    format!(
        "'{}'[{}]",
        table.replace('\'', "''"),
        column.replace(']', "]]")
    )
}

/// The measure expression: `SELECTEDVALUE('T'[C], default)`.
pub fn measure_expression(table: &str, column: &str, default: Option<f64>) -> String {
    match default {
        Some(d) => format!(
            "SELECTEDVALUE({}, {})",
            column_ref(table, column),
            dax_number(d)
        ),
        None => format!("SELECTEDVALUE({})", column_ref(table, column)),
    }
}

/// The name of a what-if parameter's measure: `<Name> Value`.
pub fn measure_name(name: &str) -> String {
    format!("{name} Value")
}

fn format_string(data_type: WhatIfDataType) -> Option<String> {
    (data_type == WhatIfDataType::Whole).then(|| "0".to_owned())
}

/// A new what-if table `name` with its measure, in Desktop's shape (see the
/// [module](self) documentation). `lineage_tag` is called for the table,
/// the column, then the measure.
///
/// # Errors
/// An invalid name, or as [`validate`].
pub fn what_if_table(
    name: &str,
    def: &WhatIfDefinition,
    lineage_tag: &mut dyn FnMut() -> Option<String>,
) -> Result<Table, WhatIfError> {
    if !is_valid_object_name(name) {
        return err("the parameter's name cannot be blank or hold line breaks");
    }
    validate(def)?;
    let mut table = Table::new(name);
    table.lineage_tag = lineage_tag();
    let mut column = Column {
        name: name.to_owned(),
        data_type: def.data_type.data_type(),
        kind: ColumnKind::CalculatedTableColumn {
            source_column: SOURCE_COLUMN.to_owned(),
        },
        is_data_type_inferred: true,
        format_string: format_string(def.data_type),
        lineage_tag: lineage_tag(),
        summarize_by: Some(SummarizeBy::None),
        annotations: vec![Annotation::new("SummarizationSetBy", "User")],
        ..Column::default()
    };
    set_json_extended_property(
        &mut column.extra,
        PARAMETER_METADATA,
        Some(json!({"version": 0})),
    );
    let mut measure = Measure::new(
        measure_name(name),
        measure_expression(name, name, def.default),
    );
    measure.lineage_tag = lineage_tag();
    table.columns = vec![column];
    table.measures = vec![measure];
    table.partitions.push(Partition {
        name: name.to_owned(),
        mode: PartitionMode::Import,
        source: PartitionSource::Calculated {
            expression: expression(def),
        },
        ..Partition::default()
    });
    Ok(table)
}

fn number(expr: &Expr) -> Option<f64> {
    match &expr.unparen().kind {
        ExprKind::Number(Number::Integer(i)) => Some(*i as f64),
        ExprKind::Number(Number::Decimal(d)) => Some(*d),
        ExprKind::Unary {
            op: UnaryOp::Minus,
            expr,
        } => number(expr).map(|n| -n),
        ExprKind::Unary {
            op: UnaryOp::Plus,
            expr,
        } => number(expr),
        ExprKind::Call { name, args, .. } if name.eq_ignore_ascii_case("CURRENCY") => {
            match args.as_slice() {
                [arg] => number(arg),
                _ => None,
            }
        }
        _ => None,
    }
}

/// `(minimum, maximum, increment)` of `GENERATESERIES` over number literals.
fn series(expression: &str) -> Option<(f64, f64, f64)> {
    let parsed = parse_expression(expression).ok()?;
    match &parsed.unparen().kind {
        ExprKind::Call { name, args, .. } if name.eq_ignore_ascii_case("GENERATESERIES") => {
            match args.as_slice() {
                [s, e] => Some((number(s)?, number(e)?, 1.0)),
                [s, e, i] => Some((number(s)?, number(e)?, number(i)?)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The default of `SELECTEDVALUE(table[column][, default])`: `Some(None)`
/// without a default, `None` when `expression` is not that call.
fn selected_value_default(expression: &str, table: &str, column: &str) -> Option<Option<f64>> {
    let parsed = parse_expression(expression).ok()?;
    let ExprKind::Call { name, args, .. } = &parsed.unparen().kind else {
        return None;
    };
    if !name.eq_ignore_ascii_case("SELECTEDVALUE") {
        return None;
    }
    let (first, default) = match args.as_slice() {
        [first] => (first, None),
        [first, default] => (first, Some(number(default)?)),
        _ => return None,
    };
    match &first.unparen().kind {
        ExprKind::ColumnRef {
            table: Some(t),
            column: c,
        } if names_eq(t, table) && names_eq(c, column) => Some(default),
        _ => None,
    }
}

/// The value column of a what-if table: the one reading `[Value]`, else the
/// only column.
fn value_column(table: &Table) -> Option<&Column> {
    table
        .columns
        .iter()
        .find(|c| match &c.kind {
            ColumnKind::CalculatedTableColumn { source_column } => {
                source_column.eq_ignore_ascii_case(SOURCE_COLUMN)
                    || source_column.eq_ignore_ascii_case("Value")
            }
            _ => false,
        })
        .or(match table.columns.as_slice() {
            [only] => Some(only),
            _ => None,
        })
}

/// Reads table `table` of `model` as a what-if parameter; its measure is the
/// first `SELECTEDVALUE` of its column on the table itself, else anywhere in
/// the model.
///
/// # Errors
/// The table is not a calculated table of `GENERATESERIES` over number
/// literals with a numeric value column.
pub fn read(model: &Model, table: &Table) -> Result<WhatIfParameter, WhatIfError> {
    let not = || WhatIfError(format!("'{}' is not a what-if parameter", table.name));
    let expression = table.calculated_expression().ok_or_else(not)?;
    let (minimum, maximum, increment) = series(expression).ok_or_else(not)?;
    let column = value_column(table).ok_or_else(not)?;
    let data_type = WhatIfDataType::of(&column.data_type)
        .or_else(|| {
            let fixed = expression.to_ascii_uppercase().contains("CURRENCY(");
            let whole = [minimum, maximum, increment]
                .iter()
                .all(|v| v.fract() == 0.0);
            Some(if fixed {
                WhatIfDataType::Fixed
            } else if whole {
                WhatIfDataType::Whole
            } else {
                WhatIfDataType::Decimal
            })
        })
        .unwrap_or_default();
    let own = table.measures.iter().map(|m| (table, m));
    let others = model
        .tables
        .iter()
        .filter(|t| !names_eq(&t.name, &table.name))
        .flat_map(|t| t.measures.iter().map(move |m| (t, m)));
    let measure = own.chain(others).find_map(|(t, m)| {
        selected_value_default(&m.expression, &table.name, &column.name)
            .map(|default| ((t.name.clone(), m.name.clone()), default))
    });
    Ok(WhatIfParameter {
        table: table.name.clone(),
        column: column.name.clone(),
        definition: WhatIfDefinition {
            data_type,
            minimum,
            maximum,
            increment,
            default: measure.as_ref().and_then(|(_, d)| *d),
        },
        measure: measure.map(|(m, _)| m),
    })
}

/// `table` (a what-if parameter) and its `measure` with `def` instead of
/// their own: the expression, the column's data type and format, and the
/// measure's default are rewritten; everything else is kept.
///
/// # Errors
/// `table` is not a what-if parameter, or as [`validate`].
pub fn redefine(
    model: &Model,
    table: &mut Table,
    measure: Option<&mut Measure>,
    def: &WhatIfDefinition,
) -> Result<(), WhatIfError> {
    let current = read(model, table)?;
    validate(def)?;
    let Some(partition) = table
        .partitions
        .iter_mut()
        .find(|p| matches!(p.source, PartitionSource::Calculated { .. }))
    else {
        return err(format!("'{}' is not a calculated table", table.name));
    };
    partition.source = PartitionSource::Calculated {
        expression: expression(def),
    };
    if let Some(c) = table.column_mut(&current.column)
        && current.definition.data_type != def.data_type
    {
        c.data_type = def.data_type.data_type();
        if c.format_string.is_none() || c.format_string.as_deref() == Some("0") {
            c.format_string = format_string(def.data_type);
        }
    }
    let target_name = current.measure.as_ref().map(|(_, m)| m.clone());
    let own = target_name
        .as_deref()
        .and_then(|name| table.measures.iter_mut().find(|m| names_eq(&m.name, name)));
    if let Some(m) = measure.or(own) {
        m.expression = measure_expression(&table.name, &current.column, def.default);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    fn def(data_type: WhatIfDataType, min: f64, max: f64, inc: f64) -> WhatIfDefinition {
        WhatIfDefinition {
            data_type,
            minimum: min,
            maximum: max,
            increment: inc,
            default: None,
        }
    }

    #[test]
    fn expressions_are_written_as_desktop_writes_them() {
        let whole = def(WhatIfDataType::Whole, -80.0, 20.0, 10.0);
        assert_eq!(expression(&whole), "GENERATESERIES(-80, 20, 10)");
        let decimal = def(WhatIfDataType::Decimal, 0.0, 1.0, 0.05);
        assert_eq!(expression(&decimal), "GENERATESERIES(0, 1, 0.05)");
        let fixed = def(WhatIfDataType::Fixed, 0.5, 2.0, 0.25);
        assert_eq!(
            expression(&fixed),
            "GENERATESERIES(CURRENCY(0.5), CURRENCY(2), CURRENCY(0.25))"
        );
        assert_eq!(
            measure_expression("Pa'ram", "Col]", Some(-0.0)),
            "SELECTEDVALUE('Pa''ram'[Col]]], 0)"
        );
        assert_eq!(measure_expression("P", "P", None), "SELECTEDVALUE('P'[P])");
    }

    #[test]
    fn validation_refuses_what_desktop_cannot_generate() {
        let ok = def(WhatIfDataType::Whole, 0.0, 20.0, 1.0);
        assert_eq!(validate(&ok).unwrap(), 21);
        assert_eq!(
            validate(&def(WhatIfDataType::Decimal, 0.0, 0.3, 0.1)).unwrap(),
            4
        );
        for (bad, what) in [
            (def(WhatIfDataType::Whole, 5.0, 1.0, 1.0), "greater than"),
            (def(WhatIfDataType::Whole, 0.0, 1.0, 0.0), "greater than 0"),
            (def(WhatIfDataType::Whole, 0.0, 1.0, -1.0), "greater than 0"),
            (def(WhatIfDataType::Whole, 0.0, 1.5, 1.0), "whole number"),
            (
                def(WhatIfDataType::Fixed, 0.0, 1.0, 0.00001),
                "four decimals",
            ),
            (
                def(WhatIfDataType::Decimal, 0.0, f64::NAN, 1.0),
                "not a number",
            ),
            (def(WhatIfDataType::Decimal, 0.0, 1e16, 1.0), "too large"),
            (
                def(WhatIfDataType::Whole, 0.0, 1_000_000.0, 1.0),
                "at most 100000",
            ),
            (
                def(WhatIfDataType::Decimal, -1e15, 1e15, 1e-300),
                "at most 100000",
            ),
            (
                def(WhatIfDataType::Fixed, 0.0, 1.0, 1e-300),
                "at least 0.0001",
            ),
            (
                WhatIfDefinition {
                    default: Some(30.0),
                    ..ok
                },
                "outside the range",
            ),
        ] {
            let e = validate(&bad).unwrap_err();
            assert!(e.0.contains(what), "{what}: {e}");
        }
    }

    #[test]
    fn a_new_parameter_reads_back_and_is_redefined() {
        let mut n = 0;
        let mut tag = || {
            n += 1;
            Some(format!("tag-{n}"))
        };
        let d = WhatIfDefinition {
            default: Some(10.0),
            ..def(WhatIfDataType::Whole, 0.0, 50.0, 5.0)
        };
        let table = what_if_table("Discount", &d, &mut tag).unwrap();
        assert_eq!(table.lineage_tag.as_deref(), Some("tag-1"));
        assert_eq!(table.columns[0].lineage_tag.as_deref(), Some("tag-2"));
        assert_eq!(table.measures[0].name, "Discount Value");
        assert_eq!(
            table.measures[0].expression,
            "SELECTEDVALUE('Discount'[Discount], 10)"
        );
        let mut model = Model::default();
        model.tables.push(table);
        let read_back = read(&model, &model.tables[0]).unwrap();
        assert_eq!(read_back.definition, d);
        assert_eq!(
            read_back.measure,
            Some(("Discount".to_owned(), "Discount Value".to_owned()))
        );

        let decimal = WhatIfDefinition {
            default: None,
            ..def(WhatIfDataType::Decimal, 0.0, 1.0, 0.1)
        };
        let mut table = model.tables[0].clone();
        redefine(&model, &mut table, None, &decimal).unwrap();
        assert_eq!(table.columns[0].data_type, DataType::Double);
        assert_eq!(table.columns[0].format_string, None);
        assert_eq!(
            table.measures[0].expression,
            "SELECTEDVALUE('Discount'[Discount])"
        );
        model.tables[0] = table;
        assert_eq!(read(&model, &model.tables[0]).unwrap().definition, decimal);

        let mut other = Table::new("Sales");
        other.columns.push(Column::default());
        assert!(read(&model, &other).is_err());
    }
}
