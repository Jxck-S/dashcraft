//! `Type.*` functions on record, list, function and table types, the `Function.*` constructors,
//! table keys and partitions (`Table.AddKey`, `Table.FromPartitions`, …) and `Table.Profile`.

use std::sync::Arc;

use super::Builder;
use super::args::{
    arg, bool_arg, catch, int_arg, items, list_arg, req_func, req_list, req_record, req_table,
    req_text,
};
use super::{library, missing_column};
use crate::ast::PrimitiveType;
use crate::eval::interp::{Interp, convert_error};
use crate::merror::MError;
use crate::value::{
    FieldType, FunctionType, FunctionValue, Lazy, ListValue, NativeImpl, ParamType, RecordType,
    RecordValue, TableKey, TableType, TableValue, TypeKind, TypeValue, Value,
};

pub(super) fn register(b: &mut Builder) {
    b.func("Type.ClosedRecord", &["type"], closed_record);
    b.func("Type.OpenRecord", &["type"], open_record);
    b.func("Type.IsOpenRecord", &["type"], is_open_record);
    b.func("Type.RecordFields", &["type"], record_fields);
    b.func("Type.ForRecord", &["fields", "open"], for_record);
    b.func("Type.Facets", &["type"], facets);
    b.func("Type.ReplaceFacets", &["type", "facets"], replace_facets);
    b.func("Type.FunctionParameters", &["type"], function_parameters);
    b.func(
        "Type.FunctionRequiredParameters",
        &["type"],
        function_required_parameters,
    );
    b.func("Type.FunctionReturn", &["type"], function_return);
    b.func("Type.ForFunction", &["signature", "min"], for_function);
    b.func("Type.ListItem", &["type"], list_item);
    b.func("Type.TableRow", &["table"], table_row);
    b.func("Type.TableSchema", &["tableType"], table_schema);
    b.func("Type.TableKeys", &["tableType"], type_table_keys);
    b.func(
        "Type.TablePartitionKey",
        &["tableType"],
        type_table_partition_key,
    );
    b.func(
        "Type.AddTableKey",
        &["table", "columns", "isPrimary"],
        type_add_table_key,
    );
    b.func(
        "Type.ReplaceTableKeys",
        &["tableType", "keys"],
        type_replace_table_keys,
    );
    b.func(
        "Type.ReplaceTablePartitionKey",
        &["tableType", "partitionKey"],
        type_replace_partition_key,
    );
    b.func("Type.Union", &["types"], union);
    b.func(
        "Function.From",
        &["functionType", "function"],
        function_from,
    );
    b.func(
        "Function.ScalarVector",
        &["scalarFunctionType", "vectorFunction"],
        scalar_vector,
    );
    b.func("Function.InvokeAfter", &["function", "delay"], invoke_after);
    b.func(
        "Function.InvokeWithErrorContext",
        &["function", "context"],
        invoke_with_error_context,
    );
    b.func("Function.IsDataSource", &["function"], is_data_source);
    b.func("Table.AddKey", &["table", "columns", "isPrimary"], add_key);
    b.func("Table.Keys", &["table"], table_keys);
    b.func("Table.ReplaceKeys", &["table", "keys"], replace_keys);
    b.func("Table.PartitionKey", &["table"], partition_key);
    b.func(
        "Table.ReplacePartitionKey",
        &["table", "partitionKey"],
        replace_partition_key,
    );
    b.func("Table.PartitionValues", &["table"], partition_values);
    b.func(
        "Table.FromPartitions",
        &["partitionColumn", "partitions", "?partitionColumnType"],
        from_partitions,
    );
    b.func(
        "Table.Profile",
        &["table", "?additionalAggregates"],
        profile,
    );
}

/// The facets `Type.Facets` reports and `Type.ReplaceFacets` accepts.
const FACETS: [&str; 11] = [
    "NumericPrecisionBase",
    "NumericPrecision",
    "NumericScale",
    "IsSigned",
    "DateTimePrecision",
    "IsUtc",
    "MaxLength",
    "IsVariableLength",
    "NativeTypeName",
    "NativeDefaultExpression",
    "NativeExpression",
];

fn type_arg(args: &[Value], i: usize) -> Result<&TypeValue, MError> {
    match arg(args, i) {
        Value::Type(t) => Ok(t),
        other => Err(convert_error(other, "Type")),
    }
}

fn not_a(what: &str) -> MError {
    MError::expression(format!("The type must be {what}."))
}

fn record(pairs: Vec<(Arc<str>, Value)>) -> Result<Value, MError> {
    Ok(Value::Record(RecordValue::from_pairs(pairs)?))
}

fn names_value(names: &[Arc<str>]) -> Value {
    Value::list(names.iter().map(|n| Value::Text(n.clone())))
}

/// Forces the fields of a record into `(name, value)` pairs.
fn fields_of(it: &Interp, r: &RecordValue) -> Result<Vec<(Arc<str>, Value)>, MError> {
    let mut out = Vec::with_capacity(r.len());
    for (name, slot) in r.iter() {
        it.tick()?;
        out.push((name.clone(), slot.force(it)?.into_plain()));
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// Record, list and function types
// ---------------------------------------------------------------------------------------------

/// The record type of `t` (`type record` is the open record type without fields).
fn record_type(t: &TypeValue) -> Result<RecordType, MError> {
    match t.kind() {
        TypeKind::Record(r) => Ok(r.clone()),
        TypeKind::Primitive(PrimitiveType::Record) => Ok(RecordType {
            fields: Vec::new(),
            open: true,
        }),
        _ => Err(not_a("a record type")),
    }
}

fn with_openness(args: &[Value], open: bool) -> Result<Value, MError> {
    let t = type_arg(args, 0)?;
    let mut r = record_type(t)?;
    r.open = open;
    Ok(Value::Type(t.with_kind(TypeKind::Record(r))))
}

fn closed_record(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    with_openness(args, false)
}

fn open_record(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    with_openness(args, true)
}

fn is_open_record(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    Ok(Value::Logical(record_type(type_arg(args, 0)?)?.open))
}

fn record_fields(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let r = record_type(type_arg(args, 0)?)?;
    let pairs = r
        .fields
        .iter()
        .map(|f| {
            Ok((
                f.name.clone(),
                record(vec![
                    ("Type".into(), Value::Type(f.ty.clone())),
                    ("Optional".into(), Value::Logical(f.optional)),
                ])?,
            ))
        })
        .collect::<Result<Vec<_>, MError>>()?;
    record(pairs)
}

fn for_record(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    let fields = req_record(args, 0)?;
    let open = bool_arg(args, 1)?.ok_or_else(|| convert_error(&Value::Null, "Logical"))?;
    let mut out = Vec::with_capacity(fields.len());
    for (name, spec) in fields_of(it, fields)? {
        let invalid = || {
            MError::expression(format!(
                "The field '{name}' must be a record with a Type and an Optional field."
            ))
        };
        let Value::Record(spec) = spec else {
            return Err(invalid());
        };
        let ty = match spec.get("Type").map(|s| s.force(it)).transpose()? {
            Some(Value::Type(t)) => t,
            _ => return Err(invalid()),
        };
        let optional = match spec.get("Optional").map(|s| s.force(it)).transpose()? {
            Some(Value::Logical(b)) => b,
            _ => return Err(invalid()),
        };
        out.push(FieldType { name, ty, optional });
    }
    Ok(Value::Type(TypeValue::new(TypeKind::Record(RecordType {
        fields: out,
        open,
    }))))
}

fn facets(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let t = type_arg(args, 0)?;
    let set = t.facet_values();
    record(
        FACETS
            .iter()
            .map(|name| {
                let v = set
                    .iter()
                    .find(|(n, _)| &**n == *name)
                    .map_or(Value::Null, |(_, v)| v.clone());
                (Arc::from(*name), v)
            })
            .collect(),
    )
}

fn replace_facets(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    let t = type_arg(args, 0)?;
    let given = fields_of(it, req_record(args, 1)?)?;
    let mut out = Vec::with_capacity(given.len());
    for (name, v) in given {
        if !FACETS.contains(&&*name) {
            return Err(MError::expression(format!(
                "The facet '{name}' isn't recognized."
            )));
        }
        if !v.is_null() {
            out.push((name, v));
        }
    }
    Ok(Value::Type(t.with_facet_values(out)))
}

/// The parameters and return type of a function type (`type function` has none and `any`).
fn function_type(t: &TypeValue) -> Result<FunctionType, MError> {
    match t.kind() {
        TypeKind::Function(f) => Ok(f.clone()),
        TypeKind::Primitive(PrimitiveType::Function) => Ok(FunctionType {
            params: Vec::new(),
            ret: TypeValue::any(),
        }),
        _ => Err(not_a("a function type")),
    }
}

/// `Type.FunctionParameters`: an optional parameter's type is reported as nullable.
fn function_parameters(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let f = function_type(type_arg(args, 0)?)?;
    record(
        f.params
            .iter()
            .map(|p| {
                let ty = if p.optional && !p.ty.is_nullable() && p.ty.base() != PrimitiveType::Any {
                    p.ty.nullable()
                } else {
                    p.ty.clone()
                };
                (p.name.clone(), Value::Type(ty))
            })
            .collect(),
    )
}

fn function_required_parameters(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let f = function_type(type_arg(args, 0)?)?;
    Ok(Value::Number(
        f.params.iter().filter(|p| !p.optional).count() as f64,
    ))
}

fn function_return(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    Ok(Value::Type(function_type(type_arg(args, 0)?)?.ret))
}

fn for_function(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    let signature = req_record(args, 0)?;
    let min = int_arg(args, 1)?.ok_or_else(|| convert_error(&Value::Null, "Number"))?;
    let invalid = || {
        MError::expression(
            "The signature must be a record with a ReturnType type and a Parameters record of types.",
        )
    };
    let ret = match signature
        .get("ReturnType")
        .map(|s| s.force(it))
        .transpose()?
    {
        Some(Value::Type(t)) => t,
        _ => return Err(invalid()),
    };
    let params = match signature
        .get("Parameters")
        .map(|s| s.force(it))
        .transpose()?
    {
        Some(Value::Record(r)) => fields_of(it, &r)?,
        _ => return Err(invalid()),
    };
    let required = usize::try_from(min)
        .ok()
        .filter(|m| *m <= params.len())
        .ok_or_else(|| {
            MError::expression(
                "The minimum number of parameters must be between 0 and the number of parameters.",
            )
        })?;
    let mut out = Vec::with_capacity(params.len());
    for (i, (name, ty)) in params.into_iter().enumerate() {
        let Value::Type(ty) = ty else {
            return Err(invalid());
        };
        out.push(ParamType {
            name,
            ty,
            optional: i >= required,
        });
    }
    Ok(Value::Type(TypeValue::new(TypeKind::Function(
        FunctionType { params: out, ret },
    ))))
}

fn list_item(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    match type_arg(args, 0)?.kind() {
        TypeKind::List(item) => Ok(Value::Type(item.clone())),
        TypeKind::Primitive(PrimitiveType::List) => Ok(Value::Type(TypeValue::any())),
        _ => Err(not_a("a list type")),
    }
}

/// `Type.Union`: the type both types' values conform to (`any` when their kinds differ).
fn union_of(a: &TypeValue, b: &TypeValue) -> TypeValue {
    if a.same_as(b) {
        return a.clone();
    }
    match (a.base(), b.base()) {
        (PrimitiveType::None, _) => b.clone(),
        (_, PrimitiveType::None) => a.clone(),
        (PrimitiveType::Null, _) => b.nullable(),
        (_, PrimitiveType::Null) => a.nullable(),
        (x, y) if x == y && !matches!(x, PrimitiveType::Any) => {
            let t = TypeValue::primitive(x);
            if a.is_nullable() || b.is_nullable() {
                t.nullable()
            } else {
                t
            }
        }
        _ => TypeValue::any(),
    }
}

fn union(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    let mut out: Option<TypeValue> = None;
    for v in items(it, req_list(args, 0)?)? {
        let Value::Type(t) = v else {
            return Err(convert_error(&v, "Type"));
        };
        out = Some(match out {
            None => t,
            Some(acc) => union_of(&acc, &t),
        });
    }
    Ok(Value::Type(out.unwrap_or_else(|| {
        TypeValue::primitive(PrimitiveType::None)
    })))
}

// ---------------------------------------------------------------------------------------------
// Table types: rows, schemas, keys and partition keys
// ---------------------------------------------------------------------------------------------

/// The table type of `t` (`type table` has no columns).
fn table_type(t: &TypeValue) -> Result<TableType, MError> {
    match t.kind() {
        TypeKind::Table(tt) => Ok(tt.clone()),
        TypeKind::Primitive(PrimitiveType::Table) => Ok(TableType {
            columns: Vec::new(),
            keys: Vec::new(),
            partition_key: None,
        }),
        _ => Err(not_a("a table type")),
    }
}

fn table_row(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let tt = table_type(type_arg(args, 0)?)?;
    Ok(Value::Type(TypeValue::new(TypeKind::Record(RecordType {
        fields: tt
            .columns
            .into_iter()
            .map(|(name, ty)| FieldType {
                name,
                ty,
                optional: false,
            })
            .collect(),
        open: false,
    }))))
}

fn table_schema(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let tt = table_type(type_arg(args, 0)?)?;
    let (names, types): (Vec<Arc<str>>, Vec<TypeValue>) = tt.columns.into_iter().unzip();
    Ok(Value::Table(super::table_rows::schema_table(
        &names, &types,
    )?))
}

fn keys_value(keys: &[TableKey]) -> Result<Value, MError> {
    Ok(Value::List(ListValue::from_values(
        keys.iter()
            .map(|k| {
                record(vec![
                    ("Columns".into(), names_value(&k.columns)),
                    ("Primary".into(), Value::Logical(k.primary)),
                ])
            })
            .collect::<Result<Vec<_>, MError>>()?,
    )))
}

/// Column names that must all be columns of the table.
fn key_columns(it: &Interp, v: &Value, columns: &[Arc<str>]) -> Result<Vec<Arc<str>>, MError> {
    let names = super::args::names_arg(it, v)?;
    names
        .into_iter()
        .map(|n| {
            columns
                .iter()
                .find(|c| ***c == *n.as_str())
                .cloned()
                .ok_or_else(|| missing_column(&n))
        })
        .collect()
}

fn parse_keys(it: &Interp, l: &ListValue, columns: &[Arc<str>]) -> Result<Vec<TableKey>, MError> {
    let invalid = || {
        MError::expression("Each key must be a record with a Columns list and a Primary logical.")
    };
    let mut keys = Vec::with_capacity(l.len());
    for v in items(it, l)? {
        let Value::Record(r) = v else {
            return Err(invalid());
        };
        let cols = match r.get("Columns").map(|s| s.force(it)).transpose()? {
            Some(c @ (Value::List(_) | Value::Text(_))) => key_columns(it, &c, columns)?,
            _ => return Err(invalid()),
        };
        let primary = match r.get("Primary").map(|s| s.force(it)).transpose()? {
            Some(Value::Logical(b)) => b,
            _ => return Err(invalid()),
        };
        keys.push(TableKey {
            columns: cols,
            primary,
        });
    }
    Ok(keys)
}

fn partition_columns(
    it: &Interp,
    v: &Value,
    columns: &[Arc<str>],
) -> Result<Option<Vec<Arc<str>>>, MError> {
    match v {
        Value::Null => Ok(None),
        Value::List(_) => key_columns(it, v, columns).map(Some),
        other => Err(convert_error(other, "List")),
    }
}

fn column_names(tt: &TableType) -> Vec<Arc<str>> {
    tt.columns.iter().map(|(n, _)| n.clone()).collect()
}

fn with_table_type(t: &TypeValue, tt: TableType) -> Value {
    Value::Type(t.with_kind(TypeKind::Table(tt)))
}

fn type_table_keys(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    keys_value(&table_type(type_arg(args, 0)?)?.keys)
}

fn type_table_partition_key(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    Ok(table_type(type_arg(args, 0)?)?
        .partition_key
        .as_deref()
        .map_or(Value::Null, names_value))
}

fn type_add_table_key(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    let t = type_arg(args, 0)?;
    let mut tt = table_type(t)?;
    let columns = key_columns(it, arg(args, 1), &column_names(&tt))?;
    let primary = bool_arg(args, 2)?.ok_or_else(|| convert_error(&Value::Null, "Logical"))?;
    tt.keys.push(TableKey { columns, primary });
    Ok(with_table_type(t, tt))
}

fn type_replace_table_keys(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    let t = type_arg(args, 0)?;
    let mut tt = table_type(t)?;
    tt.keys = parse_keys(it, req_list(args, 1)?, &column_names(&tt))?;
    Ok(with_table_type(t, tt))
}

fn type_replace_partition_key(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    let t = type_arg(args, 0)?;
    let mut tt = table_type(t)?;
    tt.partition_key = partition_columns(it, arg(args, 1), &column_names(&tt))?;
    Ok(with_table_type(t, tt))
}

fn add_key(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    let t = req_table(args, 0)?;
    let columns = key_columns(it, arg(args, 1), t.column_names())?;
    let primary = bool_arg(args, 2)?.ok_or_else(|| convert_error(&Value::Null, "Logical"))?;
    let mut keys = t.table_keys().to_vec();
    keys.push(TableKey { columns, primary });
    Ok(Value::Table(t.with_constraints(
        keys,
        t.partition_key().map(<[Arc<str>]>::to_vec),
    )))
}

fn table_keys(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    keys_value(req_table(args, 0)?.table_keys())
}

fn replace_keys(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    let t = req_table(args, 0)?;
    let keys = parse_keys(it, req_list(args, 1)?, t.column_names())?;
    Ok(Value::Table(t.with_constraints(
        keys,
        t.partition_key().map(<[Arc<str>]>::to_vec),
    )))
}

fn partition_key(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    Ok(req_table(args, 0)?
        .partition_key()
        .map_or(Value::Null, names_value))
}

fn replace_partition_key(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    let t = req_table(args, 0)?;
    let key = partition_columns(it, arg(args, 1), t.column_names())?;
    Ok(Value::Table(
        t.with_constraints(t.table_keys().to_vec(), key),
    ))
}

/// Calls a library function by name.
fn call_library(it: &Interp, name: &str, args: &[Value]) -> Result<Value, MError> {
    match library().get(name) {
        Some(Value::Function(f)) => it.call(f, args),
        _ => Err(MError::Internal(format!("library function {name} missing"))),
    }
}

/// `Table.PartitionValues`: the distinct values of the partition key columns (a table without
/// columns when the table has no partition key).
fn partition_values(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    let t = req_table(args, 0)?;
    let Some(key) = t.partition_key() else {
        return Ok(Value::Table(TableValue::empty(Vec::new())?));
    };
    let selected = call_library(
        it,
        "Table.SelectColumns",
        &[Value::Table(t.clone()), names_value(key)],
    )?;
    call_library(it, "Table.Distinct", &[selected])
}

/// `Table.FromPartitions`: appends the tables of `{value, table}` partitions, each with a
/// column `partitionColumn` holding its value.
fn from_partitions(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    let column: Arc<str> = req_text(args, 0)?.into();
    let partitions = items(it, req_list(args, 1)?)?;
    let column_type = match arg(args, 2) {
        Value::Null => TypeValue::any(),
        Value::Type(t) => t.clone(),
        other => return Err(convert_error(other, "Type")),
    };
    let invalid = || MError::expression("Each partition must be a list of a value and a table.");
    let mut tables = Vec::with_capacity(partitions.len());
    let mut inner_key: Option<Option<Vec<Arc<str>>>> = None;
    for p in partitions {
        let Value::List(pair) = p else {
            return Err(invalid());
        };
        let pair = items(it, &pair)?;
        let [value, Value::Table(table)] = pair.as_slice() else {
            return Err(invalid());
        };
        if table.column_index(&column).is_some() {
            return Err(MError::expression(format!(
                "The column '{column}' already exists in the partition."
            )));
        }
        let key = table.partition_key().map(<[Arc<str>]>::to_vec);
        inner_key = Some(match inner_key {
            Some(k) if k != key => None,
            _ => key,
        });
        let mut names = table.column_names().to_vec();
        let mut types = table.column_types().to_vec();
        let mut columns = table.columns().to_vec();
        names.push(column.clone());
        types.push(column_type.clone());
        columns.push(Arc::new(
            (0..table.row_count())
                .map(|_| Lazy::Value(value.clone()))
                .collect(),
        ));
        it.check_rows(table.row_count())?;
        tables.push(TableValue::new(names, types, columns)?);
    }
    let combined = if tables.is_empty() {
        TableValue::new(
            vec![column.clone()],
            vec![column_type],
            vec![Arc::new(Vec::new())],
        )?
    } else {
        crate::value::ops::combine_tables(&tables)?
    };
    let mut key = inner_key.flatten().unwrap_or_default();
    key.push(column);
    Ok(Value::Table(
        combined.with_constraints(Vec::new(), Some(key)),
    ))
}

// ---------------------------------------------------------------------------------------------
// Profile
// ---------------------------------------------------------------------------------------------

/// A statistic of a column's values: errors (mixed or unsupported types) give `null`.
fn statistic(it: &Interp, function: &str, values: &Value) -> Result<Value, MError> {
    match catch(call_library(it, function, std::slice::from_ref(values)))? {
        Lazy::Value(v) => Ok(v),
        _ => Ok(Value::Null),
    }
}

/// The sample standard deviation of a number column's values (nulls left out): `null` without
/// values, 0 for one.
fn sample_deviation(values: &[Value]) -> Value {
    let numbers: Vec<f64> = values
        .iter()
        .filter_map(|v| match v {
            Value::Number(n) => Some(*n),
            _ => None,
        })
        .collect();
    match numbers.len() {
        0 => Value::Null,
        1 => Value::Number(0.0),
        n => {
            let mean = numbers.iter().sum::<f64>() / n as f64;
            let squares: f64 = numbers.iter().map(|x| (x - mean) * (x - mean)).sum();
            Value::Number((squares / (n - 1) as f64).sqrt())
        }
    }
}

/// `Table.Profile`: per column, `Min`, `Max`, `Average`, `StandardDeviation`, `Count`,
/// `NullCount` and `DistinctCount`, then any `{name, typeCheck, aggregation}` aggregates.
fn profile(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    let t = req_table(args, 0)?;
    let mut aggregates = Vec::new();
    if let Some(l) = list_arg(args, 1)? {
        for v in items(it, l)? {
            let spec = match &v {
                Value::List(spec) => items(it, spec)?,
                _ => Vec::new(),
            };
            match spec.as_slice() {
                [
                    Value::Text(name),
                    Value::Function(check),
                    Value::Function(aggregate),
                ] => {
                    aggregates.push((name.clone(), check.clone(), aggregate.clone()));
                }
                _ => {
                    return Err(MError::expression(
                        "Each additional aggregate must be a list of a name, a type check function and an aggregation function.",
                    ));
                }
            }
        }
    }
    let mut names: Vec<Arc<str>> = [
        "Column",
        "Min",
        "Max",
        "Average",
        "StandardDeviation",
        "Count",
        "NullCount",
        "DistinctCount",
    ]
    .into_iter()
    .map(Arc::from)
    .collect();
    names.extend(aggregates.iter().map(|(n, _, _)| n.clone()));
    let mut rows = Vec::with_capacity(t.column_count());
    for (i, name) in t.column_names().iter().enumerate() {
        let cells = t.column(i).unwrap_or_default();
        let mut values = Vec::with_capacity(cells.len());
        for cell in cells {
            it.tick()?;
            values.push(cell.force(it)?.into_plain());
        }
        let nulls = values.iter().filter(|v| v.is_null()).count();
        let column_type = t.column_type(i).cloned().unwrap_or_else(TypeValue::any);
        let list = Value::List(ListValue::from_values(values.iter().cloned()));
        // The statistics follow the column's type: none for `any`, the average for numbers,
        // dates, date-times and durations, the standard deviation for numbers only.
        let (ordered, averaged) = match column_type.base() {
            PrimitiveType::Number
            | PrimitiveType::Date
            | PrimitiveType::DateTime
            | PrimitiveType::DateTimeZone
            | PrimitiveType::Duration => (true, true),
            PrimitiveType::Time | PrimitiveType::Text | PrimitiveType::Logical => (true, false),
            _ => (false, false),
        };
        let (min, max, distinct) = if ordered {
            let distinct = match call_library(it, "List.Distinct", std::slice::from_ref(&list))? {
                Value::List(l) => Value::Number(l.len() as f64),
                _ => Value::Null,
            };
            (
                statistic(it, "List.Min", &list)?,
                statistic(it, "List.Max", &list)?,
                distinct,
            )
        } else {
            (Value::Null, Value::Null, Value::Null)
        };
        let average = if averaged && nulls < values.len() {
            statistic(it, "List.Average", &list)?
        } else {
            Value::Null
        };
        let deviation = if column_type.base() == PrimitiveType::Number {
            sample_deviation(&values)
        } else {
            Value::Null
        };
        let mut row = vec![
            Value::Text(name.clone()),
            min,
            max,
            average,
            deviation,
            Value::Number(values.len() as f64),
            Value::Number(nulls as f64),
            distinct,
        ];
        let column_type = Value::Type(column_type);
        for (_, check, aggregate) in &aggregates {
            let applies = it.call(check, std::slice::from_ref(&column_type))?;
            row.push(match applies {
                Value::Logical(true) => it.call(aggregate, std::slice::from_ref(&list))?,
                Value::Logical(false) | Value::Null => Value::Null,
                other => return Err(convert_error(&other, "Logical")),
            });
        }
        rows.push((name.clone(), row.into_iter().map(Lazy::Value).collect()));
    }
    // One row per column, ordered by the column names' UTF-16 code units.
    rows.sort_by(|(a, _), (b, _)| a.encode_utf16().cmp(b.encode_utf16()));
    let rows = rows.into_iter().map(|(_, row)| row).collect();
    let mut types = vec![TypeValue::text()];
    types.resize(4, TypeValue::any());
    types.push(TypeValue::number().nullable());
    types.push(TypeValue::number());
    types.resize(8, TypeValue::any());
    Ok(Value::Table(
        TableValue::from_rows(names, rows)?.with_types(types),
    ))
}

// ---------------------------------------------------------------------------------------------
// Functions
// ---------------------------------------------------------------------------------------------

fn function_type_arg(args: &[Value], i: usize) -> Result<(TypeValue, FunctionType), MError> {
    let t = type_arg(args, i)?;
    match t.kind() {
        TypeKind::Function(f) => Ok((t.clone(), f.clone())),
        _ => Err(not_a("a function type")),
    }
}

fn param_specs(f: &FunctionType) -> Vec<(&str, bool)> {
    f.params.iter().map(|p| (&*p.name, p.optional)).collect()
}

/// Checks the arguments of a typed function against its parameter types (`null` is accepted
/// for optional parameters).
fn check_params(params: &[ParamType], args: &[Value]) -> Result<(), MError> {
    for (p, v) in params.iter().zip(args) {
        if !(p.optional && v.is_null()) && !p.ty.conforms(v) {
            return Err(convert_error(v, &p.ty.message_name()));
        }
    }
    Ok(())
}

/// `Function.From`: a function of type `functionType` that passes its arguments as one list.
fn function_from(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let (ty, f) = function_type_arg(args, 0)?;
    let target = req_func(args, 1)?.clone();
    let params = f.params.clone();
    let imp = NativeImpl::Dyn(Arc::new(move |it: &Interp, a: &[Value]| {
        check_params(&params, a)?;
        let mut n = a.len().min(params.len());
        while n > 0
            && params.get(n - 1).is_some_and(|p| p.optional)
            && a.get(n - 1).is_some_and(Value::is_null)
        {
            n -= 1;
        }
        let list = Value::list(a.iter().take(n).cloned());
        it.call(&target, &[list])
    }));
    Ok(Value::Function(FunctionValue::native_with(
        "Function.From",
        &param_specs(&f),
        imp,
        Some(ty.clone()),
        None,
    )))
}

/// `Function.ScalarVector`: a function of type `scalarFunctionType` that calls
/// `vectorFunction` with a one-row table of its arguments and returns the single result.
fn scalar_vector(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let (ty, f) = function_type_arg(args, 0)?;
    let vector = req_func(args, 1)?.clone();
    let params = f.params.clone();
    let names: Vec<Arc<str>> = params.iter().map(|p| p.name.clone()).collect();
    let imp = NativeImpl::Dyn(Arc::new(move |it: &Interp, a: &[Value]| {
        check_params(&params, a)?;
        let row = a
            .iter()
            .take(names.len())
            .cloned()
            .map(Lazy::Value)
            .collect();
        let table = TableValue::from_rows(names.clone(), vec![row])?;
        match it.call(&vector, &[Value::Table(table)])? {
            Value::List(l) if l.len() == 1 => match l.items().first() {
                Some(item) => item.force(it),
                None => Ok(Value::Null),
            },
            Value::List(_) => Err(MError::expression(
                "The vector function must return a list with one value per row.",
            )),
            other => Err(convert_error(&other, "List")),
        }
    }));
    Ok(Value::Function(FunctionValue::native_with(
        "Function.ScalarVector",
        &param_specs(&f),
        imp,
        Some(ty.clone()),
        None,
    )))
}

/// `Function.InvokeAfter`: evaluation never waits, so the function is invoked at once.
fn invoke_after(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    let f = req_func(args, 0)?;
    match arg(args, 1) {
        Value::Duration(d) if *d < chrono::TimeDelta::zero() => {
            return Err(MError::expression("The delay must not be negative."));
        }
        Value::Duration(_) => {}
        other => return Err(convert_error(other, "Duration")),
    }
    it.call(f, &[])
}

fn invoke_with_error_context(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    let f = req_func(args, 0)?;
    req_text(args, 1)?;
    it.call(f, &[])
}

fn is_data_source(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let f = req_func(args, 0)?;
    Ok(Value::Logical(
        f.name().is_some_and(super::is_data_source_name),
    ))
}
