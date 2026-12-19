//! Field parameters (Power BI Desktop's Modeling → New parameter → Fields,
//! M11.2).
//!
//! A field parameter is a calculated table whose rows name model fields
//! (measures or columns), one per row, in a table constructor:
//!
//! ```text
//! {
//!     ("Total Sales", NAMEOF('Orders'[Total Sales]), 0),
//!     ("Units Sold", NAMEOF('Orders'[Units Sold]), 1)
//! }
//! ```
//!
//! with three columns, as a Desktop-saved sample (Corporate Spend) has them:
//!
//! - the display column (the table's name; `sourceColumn: [Value1]`), sorted
//!   by the order column and grouped by the fields column
//!   (`relatedColumnDetails` / `groupByColumn`);
//! - the hidden fields column (`<Name> Fields`, `[Value2]`), sorted by the
//!   order column, with the JSON extended property `ParameterMetadata`
//!   (`{"version":3,"kind":2}`; kind 2 is a field parameter);
//! - the hidden order column (`<Name> Order`, `[Value3]`, whole number,
//!   format `0`, summarized by sum).
//!
//! Every column's data type is inferred (`isDataTypeInferred`) and has the
//! `SummarizationSetBy = Automatic` annotation. A report visual that uses
//! the parameter queries the fields selected in it (see `pbi-render`'s
//! query module).
//!
//! Reading does not need `ParameterMetadata` (the Desktop-saved sample's
//! metadata has none): a calculated table whose display column is grouped
//! by a column holding `NAMEOF` references is a field parameter.

use pbi_dax::{Expr, ExprKind, Number, UnaryOp, parse_expression};
use pbi_model::names::{dax_string_literal, is_valid_object_name, names_eq};
use pbi_model::{
    Annotation, Column, ColumnKind, DataType, Model, Partition, PartitionMode, PartitionSource,
    PropValue, PropertyBag, RawObject, SummarizeBy, Table, TableKind, json_extended_property,
    set_json_extended_property,
};
use serde_json::json;

/// The extended property marking a field parameter's fields column.
pub const PARAMETER_METADATA: &str = "ParameterMetadata";
/// `ParameterMetadata.kind` of a field parameter.
pub const FIELD_PARAMETER_KIND: i64 = 2;
/// Most fields a field parameter can have.
pub const MAX_FIELDS: usize = 1_000;

/// An invalid field-parameter definition, or a table that is not a field
/// parameter.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct FieldParameterError(pub String);

fn err<T>(message: impl Into<String>) -> Result<T, FieldParameterError> {
    Err(FieldParameterError(message.into()))
}

/// One field of a field parameter.
#[derive(Debug, Clone, PartialEq)]
pub struct ParameterField {
    /// The name shown in slicers and visuals.
    pub display_name: String,
    /// The measure's home table or the column's table.
    pub table: String,
    /// The measure or column name.
    pub name: String,
    /// The sort order (the third value of the row).
    pub order: f64,
}

/// Whether a field is a measure or a column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    Measure,
    Column,
}

/// The names of a field parameter's columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParameterColumns {
    /// The display column (`[Value1]`).
    pub display: String,
    /// The fields column (`[Value2]`), holding `NAMEOF` text.
    pub fields: String,
    /// The order column (`[Value3]`), when there is one.
    pub order: Option<String>,
}

/// A field parameter read from its table.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldParameter {
    pub columns: ParameterColumns,
    /// The fields in the expression's row order.
    pub fields: Vec<ParameterField>,
}

impl FieldParameter {
    /// The fields sorted by their order (rows with the same order keep
    /// their expression order).
    pub fn ordered(&self) -> Vec<&ParameterField> {
        let mut out: Vec<&ParameterField> = self.fields.iter().collect();
        out.sort_by(|a, b| a.order.total_cmp(&b.order));
        out
    }
}

/// The 0-based value position of a `[ValueN]` source column.
fn value_position(column: &Column) -> Option<usize> {
    let source = column.source_column()?.trim();
    let inner = source.strip_prefix('[')?.strip_suffix(']')?;
    let n: usize = inner.strip_prefix("Value")?.parse().ok()?;
    n.checked_sub(1)
}

/// The columns of `table` if it has the shape of a field parameter: a
/// display column grouped by another column of the table.
pub fn parameter_columns(table: &Table) -> Option<ParameterColumns> {
    if table.kind() != TableKind::CalculatedTable {
        return None;
    }
    let (display, fields) = table.columns.iter().find_map(|c| {
        let by = c.group_by_columns();
        let [by] = by.as_slice() else {
            return None;
        };
        let fields = table.column(by)?;
        (!names_eq(&fields.name, &c.name)).then_some((c, fields))
    })?;
    let order = display
        .sort_by_column
        .as_deref()
        .and_then(|n| table.column(n))
        .or_else(|| table.columns.iter().find(|c| value_position(c) == Some(2)))
        .filter(|c| !names_eq(&c.name, &display.name) && !names_eq(&c.name, &fields.name))
        .map(|c| c.name.clone());
    Some(ParameterColumns {
        display: display.name.clone(),
        fields: fields.name.clone(),
        order,
    })
}

/// Whether `table` has `ParameterMetadata` of kind 2 on a column.
pub fn has_parameter_metadata(table: &Table) -> bool {
    table.columns.iter().any(|c| {
        json_extended_property(&c.extra, PARAMETER_METADATA)
            .and_then(|m| m.get("kind").and_then(serde_json::Value::as_i64))
            == Some(FIELD_PARAMETER_KIND)
    })
}

/// Whether `table` is a field parameter (see [`read`]).
pub fn is_field_parameter(table: &Table) -> bool {
    read(table).is_ok()
}

/// The `(table, name)` a `NAMEOF('T'[F])` call (or a string holding
/// `'T'[F]`) names.
fn named_field(expr: &Expr) -> Option<(Option<String>, String)> {
    match &expr.unparen().kind {
        ExprKind::Call { name, args, .. } if name == "NAMEOF" => match args.as_slice() {
            [arg] => match &arg.unparen().kind {
                ExprKind::ColumnRef { table, column } => Some((table.clone(), column.clone())),
                _ => None,
            },
            _ => None,
        },
        ExprKind::String(text) => parse_field_text(text),
        _ => None,
    }
}

/// The `(table, name)` of a field parameter's field text, as its fields
/// column holds it: `'Orders'[Total Sales]`, `Orders[Region]` or
/// `[Total Sales]`.
pub fn parse_field_text(text: &str) -> Option<(Option<String>, String)> {
    let expr = parse_expression(text.trim()).ok()?;
    match expr.unparen().kind.clone() {
        ExprKind::ColumnRef { table, column } => Some((table, column)),
        _ => None,
    }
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
        _ => None,
    }
}

/// Reads a field parameter from its table: its columns and, from its
/// expression, its fields (a field without a table keeps an empty one).
///
/// # Errors
/// The table is not a calculated table with a display column grouped by a
/// fields column, or its expression is not a table constructor of
/// `("Name", NAMEOF('Table'[Field]), order)` rows.
pub fn read(table: &Table) -> Result<FieldParameter, FieldParameterError> {
    let Some(columns) = parameter_columns(table) else {
        return err(format!("'{}' is not a field parameter", table.name));
    };
    let Some(expression) = table.calculated_expression() else {
        return err(format!("'{}' is not a calculated table", table.name));
    };
    let position = |name: &str, default: usize| {
        table
            .column(name)
            .and_then(value_position)
            .unwrap_or(default)
    };
    let at_display = position(&columns.display, 0);
    let at_fields = position(&columns.fields, 1);
    let at_order = columns.order.as_deref().map(|o| position(o, 2));
    let parsed = parse_expression(expression).map_err(|e| {
        FieldParameterError(format!(
            "the field parameter's expression does not parse: {e}"
        ))
    })?;
    let ExprKind::TableConstructor { rows } = &parsed.unparen().kind else {
        return err("the field parameter's expression is not a table constructor");
    };
    let mut fields = Vec::with_capacity(rows.len());
    for (i, row) in rows.iter().enumerate() {
        let what = || format!("row {} of the field parameter", i + 1);
        let display_name = match row.get(at_display).map(|e| &e.unparen().kind) {
            Some(ExprKind::String(s)) => s.clone(),
            _ => return err(format!("{}: the display name is not text", what())),
        };
        let Some((field_table, name)) = row.get(at_fields).and_then(named_field) else {
            return err(format!("{}: the field is not a NAMEOF reference", what()));
        };
        let order = match at_order {
            Some(at) => match row.get(at).and_then(number) {
                Some(n) => n,
                None => return err(format!("{}: the order is not a number", what())),
            },
            None => i as f64,
        };
        fields.push(ParameterField {
            display_name,
            table: field_table.unwrap_or_default(),
            name,
            order,
        });
    }
    if fields.is_empty() {
        return err("the field parameter has no fields");
    }
    Ok(FieldParameter { columns, fields })
}

/// Whether `table[name]` is a measure or a column of `model` (a measure
/// found by name alone when `table` is empty or not its home table).
/// Returns the home table and the model's spelling.
pub fn resolve_field(
    model: &Model,
    table: &str,
    name: &str,
) -> Option<(FieldKind, String, String)> {
    if let Some(t) = model.tables.iter().find(|t| names_eq(&t.name, table)) {
        if let Some(m) = t.measure(name) {
            return Some((FieldKind::Measure, t.name.clone(), m.name.clone()));
        }
        if let Some(c) = t.column(name) {
            return Some((FieldKind::Column, t.name.clone(), c.name.clone()));
        }
    }
    model.tables.iter().find_map(|t| {
        t.measure(name)
            .map(|m| (FieldKind::Measure, t.name.clone(), m.name.clone()))
    })
}

/// `NAMEOF('Table'[Field])`, as Desktop writes it (the table always
/// quoted).
pub fn nameof(table: &str, name: &str) -> String {
    format!(
        "NAMEOF('{}'[{}])",
        table.replace('\'', "''"),
        name.replace(']', "]]")
    )
}

fn format_order(order: f64) -> String {
    if order.fract() == 0.0 && order.abs() < 1e15 {
        format!("{}", order as i64)
    } else {
        format!("{order}")
    }
}

/// The table expression of `fields`, in Desktop's layout:
///
/// ```text
/// {
///     ("Total Sales", NAMEOF('Orders'[Total Sales]), 0),
///     ("Units Sold", NAMEOF('Orders'[Units Sold]), 1)
/// }
/// ```
pub fn expression(fields: &[ParameterField]) -> String {
    let rows: Vec<String> = fields
        .iter()
        .map(|f| {
            format!(
                "    ({}, {}, {})",
                dax_string_literal(&f.display_name),
                nameof(&f.table, &f.name),
                format_order(f.order)
            )
        })
        .collect();
    format!("{{\n{}\n}}", rows.join(",\n"))
}

/// Checks a field parameter's name and fields (the fields are not checked
/// against a model here).
///
/// # Errors
/// An invalid name, no fields, too many, a blank or multi-line display
/// name, or two fields with the same display name.
pub fn validate(name: &str, fields: &[ParameterField]) -> Result<(), FieldParameterError> {
    if !is_valid_object_name(name) {
        return err("the field parameter's name cannot be blank or hold line breaks");
    }
    if fields.is_empty() {
        return err("a field parameter needs at least one field");
    }
    if fields.len() > MAX_FIELDS {
        return err(format!("a field parameter has at most {MAX_FIELDS} fields"));
    }
    for (i, f) in fields.iter().enumerate() {
        if !is_valid_object_name(&f.display_name) {
            return err(format!(
                "field {}: the display name cannot be blank or hold line breaks",
                i + 1
            ));
        }
        if f.name.trim().is_empty() {
            return err(format!("field {}: no field", i + 1));
        }
        if !f.order.is_finite() {
            return err(format!("field {}: the order is not a number", i + 1));
        }
        if fields[..i]
            .iter()
            .any(|o| names_eq(&o.display_name, &f.display_name))
        {
            return err(format!(
                "two fields have the display name '{}'",
                f.display_name
            ));
        }
    }
    Ok(())
}

/// The names of the fields and order columns of a field parameter `name`.
pub fn column_names(name: &str) -> (String, String) {
    (format!("{name} Fields"), format!("{name} Order"))
}

fn related_column_details(fields_column: &str) -> PropValue {
    let mut properties = PropertyBag::new();
    properties.insert(
        "groupByColumn".to_owned(),
        PropValue::Text(pbi_model::names::tmdl_name(fields_column).into_owned()),
    );
    PropValue::Object(Box::new(RawObject {
        properties,
        ..RawObject::default()
    }))
}

/// A new field-parameter table `name` with `fields` (their `order` as
/// given), in Desktop's shape (see the [module](self) documentation).
/// `lineage_tag` is called for the table, then each column.
///
/// # Errors
/// As [`validate`].
pub fn field_parameter_table(
    name: &str,
    fields: &[ParameterField],
    lineage_tag: &mut dyn FnMut() -> Option<String>,
) -> Result<Table, FieldParameterError> {
    validate(name, fields)?;
    let (fields_name, order_name) = column_names(name);
    let mut table = Table::new(name);
    table.lineage_tag = lineage_tag();
    let column = |name: &str,
                  data_type: DataType,
                  source: &str,
                  summarize_by: SummarizeBy,
                  tag: Option<String>| Column {
        name: name.to_owned(),
        data_type,
        kind: ColumnKind::CalculatedTableColumn {
            source_column: source.to_owned(),
        },
        is_data_type_inferred: true,
        lineage_tag: tag,
        summarize_by: Some(summarize_by),
        annotations: vec![Annotation::new("SummarizationSetBy", "Automatic")],
        ..Column::default()
    };
    let mut display = column(
        name,
        DataType::String,
        "[Value1]",
        SummarizeBy::None,
        lineage_tag(),
    );
    display.sort_by_column = Some(order_name.clone());
    display.extra.insert(
        "relatedColumnDetails".to_owned(),
        related_column_details(&fields_name),
    );
    let mut field_column = column(
        &fields_name,
        DataType::String,
        "[Value2]",
        SummarizeBy::None,
        lineage_tag(),
    );
    field_column.is_hidden = true;
    field_column.sort_by_column = Some(order_name.clone());
    set_json_extended_property(
        &mut field_column.extra,
        PARAMETER_METADATA,
        Some(json!({"version": 3, "kind": FIELD_PARAMETER_KIND})),
    );
    let mut order = column(
        &order_name,
        DataType::Int64,
        "[Value3]",
        SummarizeBy::Sum,
        lineage_tag(),
    );
    order.is_hidden = true;
    order.format_string = Some("0".to_owned());
    if fields.iter().any(|f| f.order.fract() != 0.0) {
        order.data_type = DataType::Double;
    }
    table.columns = vec![display, field_column, order];
    table.partitions.push(Partition {
        name: name.to_owned(),
        mode: PartitionMode::Import,
        source: PartitionSource::Calculated {
            expression: expression(fields),
        },
        ..Partition::default()
    });
    Ok(table)
}

/// `table` (a field parameter) with `fields` instead of its own: the
/// expression is rewritten, the columns and everything else are kept.
///
/// # Errors
/// `table` is not a field parameter, or as [`validate`].
pub fn redefine(table: &mut Table, fields: &[ParameterField]) -> Result<(), FieldParameterError> {
    let current = read(table)?;
    validate(&table.name, fields)?;
    let expr = expression(fields);
    let Some(partition) = table
        .partitions
        .iter_mut()
        .find(|p| matches!(p.source, PartitionSource::Calculated { .. }))
    else {
        return err(format!("'{}' is not a calculated table", table.name));
    };
    partition.source = PartitionSource::Calculated { expression: expr };
    if let Some(order) = current.columns.order.as_deref()
        && let Some(c) = table.column_mut(order)
    {
        let fractional = fields.iter().any(|f| f.order.fract() != 0.0);
        if fractional && c.data_type == DataType::Int64 && c.is_data_type_inferred {
            c.data_type = DataType::Double;
        } else if !fractional && c.data_type == DataType::Double && c.is_data_type_inferred {
            c.data_type = DataType::Int64;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    fn field(display: &str, table: &str, name: &str, order: f64) -> ParameterField {
        ParameterField {
            display_name: display.into(),
            table: table.into(),
            name: name.into(),
            order,
        }
    }

    fn sales() -> Vec<ParameterField> {
        vec![
            field("Total Sales", "Orders", "Total Sales", 0.0),
            field("Units \"Sold\"", "Order's", "Units]", 1.0),
        ]
    }

    #[test]
    fn expression_is_written_as_desktop_writes_it() {
        assert_eq!(
            expression(&sales()),
            "{\n    (\"Total Sales\", NAMEOF('Orders'[Total Sales]), 0),\n    (\"Units \"\"Sold\"\"\", NAMEOF('Order''s'[Units]]]), 1)\n}"
        );
    }

    #[test]
    fn a_new_table_reads_back() {
        let mut n = 0;
        let mut tag = || {
            n += 1;
            Some(format!("t{n}"))
        };
        let table = field_parameter_table("Metric", &sales(), &mut tag).unwrap();
        assert_eq!(table.lineage_tag.as_deref(), Some("t1"));
        let names: Vec<&str> = table.columns.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Metric", "Metric Fields", "Metric Order"]);
        assert!(has_parameter_metadata(&table));
        let read = read(&table).unwrap();
        assert_eq!(
            read.columns,
            ParameterColumns {
                display: "Metric".into(),
                fields: "Metric Fields".into(),
                order: Some("Metric Order".into()),
            }
        );
        assert_eq!(read.fields, sales());
    }

    #[test]
    fn redefine_rewrites_the_expression_only() {
        let mut tag = || None;
        let mut table = field_parameter_table("Metric", &sales(), &mut tag).unwrap();
        let before = table.columns.clone();
        let mut fields = sales();
        fields.reverse();
        fields[0].order = 0.0;
        fields[1].order = 1.0;
        fields[1].display_name = "Revenue".into();
        redefine(&mut table, &fields).unwrap();
        assert_eq!(table.columns, before);
        assert_eq!(read(&table).unwrap().fields, fields);
    }

    #[test]
    fn invalid_definitions_are_refused() {
        let mut tag = || None;
        assert!(field_parameter_table("Metric", &[], &mut tag).is_err());
        assert!(field_parameter_table(" ", &sales(), &mut tag).is_err());
        let mut twice = sales();
        twice[1].display_name = "total sales".into();
        assert!(validate("Metric", &twice).is_err());
    }

    #[test]
    fn other_tables_are_not_field_parameters() {
        let mut t = Table::new("T");
        t.columns = vec![Column::data("A", DataType::String)];
        assert!(!is_field_parameter(&t));
        let mut tag = || None;
        let mut fp = field_parameter_table("Metric", &sales(), &mut tag).unwrap();
        fp.partitions[0].source = PartitionSource::Calculated {
            expression: "{(\"A\", 1, 0)}".into(),
        };
        assert!(read(&fp).is_err());
    }

    #[test]
    fn field_text_parses() {
        assert_eq!(
            parse_field_text("'Web Sessions'[Device]"),
            Some((Some("Web Sessions".into()), "Device".into()))
        );
        assert_eq!(parse_field_text("[Total]"), Some((None, "Total".into())));
        assert_eq!(parse_field_text("1 + 2"), None);
    }
}
