//! Table functions: `FILTER`, `ALL`, `ALLSELECTED`, `VALUES`, `FILTERS`,
//! `SUMMARIZE`, `SUMMARIZECOLUMNS` (with `ROLLUPADDISSUBTOTAL`/`ROLLUPGROUP`
//! `IGNORE` and `NONVISUAL`), `GROUPBY`/`CURRENTGROUP`, `SELECTCOLUMNS`, `ADDCOLUMNS`,
//! `TOPN`, `GENERATE`, natural joins, set operations, constructors,
//! `CALCULATETABLE`/`RELATEDTABLE` …

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use arrow::datatypes::DataType as ArrowType;
use pbi_engine::value::{DECIMAL_PRECISION, DECIMAL_SCALE};
use pbi_engine::{ColumnFilter, FilterContext, RowSet, TableFilter, Value, ValueKey};
use pbi_model::ColumnRef;
use pbi_model::names::{name_key, names_eq};

use super::aggregate::{cmp_keys, order_specs, sort_positions};
use super::{Builtin, arg, arity, name_arg, opt_arg, scalar_fn, table_fn};
use crate::eval::budget::key_heap_bytes;
use crate::eval::context::{Env, RowFrame, Shadow, VarValue};
use crate::eval::error::{DaxError, Result};
use crate::eval::fast;
use crate::eval::filters::{FilterArgs, FilterSpec};
use crate::eval::grouped::Grouped;
use crate::eval::interp::{Interp, Val};
use crate::eval::occurring::Occurring;
use crate::eval::ops;
use crate::eval::table::{RowPos, VColumn, VirtualTable, group_positions};
use crate::syntax::{Expr, ExprKind};

/// Upper bound on rows produced by `CROSSJOIN`/`GENERATESERIES`/
/// `SUMMARIZECOLUMNS` cross products.
const MAX_GENERATED_ROWS: usize = 5_000_000;

pub(super) const BUILTINS: &[Builtin] = &[
    table_fn("FILTER", filter),
    table_fn("ALL", all),
    table_fn("ALLNOBLANKROW", allnoblankrow),
    table_fn("REMOVEFILTERS", removefilters),
    table_fn("ALLEXCEPT", allexcept),
    table_fn("VALUES", values),
    table_fn("DISTINCT", distinct),
    table_fn("SUMMARIZE", summarize),
    table_fn("SUMMARIZECOLUMNS", summarizecolumns),
    table_fn("SELECTCOLUMNS", selectcolumns),
    table_fn("ADDCOLUMNS", addcolumns),
    table_fn("TOPN", topn),
    table_fn("UNION", union),
    table_fn("INTERSECT", intersect),
    table_fn("EXCEPT", except),
    table_fn("ROW", row),
    table_fn("DATATABLE", datatable),
    table_fn("RELATEDTABLE", relatedtable),
    table_fn("CALCULATETABLE", calculatetable),
    table_fn("CROSSJOIN", crossjoin),
    table_fn("TREATAS", treatas),
    table_fn("KEEPFILTERS", keepfilters),
    table_fn("GENERATESERIES", generateseries),
    table_fn("ALLSELECTED", allselected),
    table_fn("FILTERS", filters),
    table_fn("GENERATE", generate),
    table_fn("GENERATEALL", generateall),
    table_fn("NATURALINNERJOIN", naturalinnerjoin),
    table_fn("NATURALLEFTOUTERJOIN", naturalleftouterjoin),
    table_fn("GROUPBY", groupby),
    table_fn("CURRENTGROUP", currentgroup),
    table_fn("ROLLUPADDISSUBTOTAL", rollup_only),
    table_fn("ROLLUPGROUP", rollup_only),
    table_fn("ROLLUP", rollup_in_summarize),
    scalar_fn("IGNORE", ignore),
    table_fn("NONVISUAL", nonvisual),
];

/// Variable holding the current group of `GROUPBY` (not a valid DAX name).
const CURRENTGROUP_VAR: &str = "<currentgroup>";

type R = Result<Val>;

/// Group values and, for stored tables, the group's rows (+ blank row).
type SummaryGroup = (Vec<Value>, Option<(RowSet, bool)>);

fn tbl(i: &Interp<'_>, t: VirtualTable) -> R {
    i.set_scope_retained(t.memory_bytes())?;
    Ok(Val::Table(Arc::new(t)))
}

fn filter(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("FILTER", args, 2, 2)?;
    let table = i.iter_table(env, arg("FILTER", args, 0)?)?;
    let pred = arg("FILTER", args, 1)?;
    let mut keep = Vec::new();
    i.iterate(env, &table, |row_env, pos| {
        if i.condition(row_env, pred)? {
            keep.push(pos);
        }
        Ok(true)
    })?;
    tbl(i, table.subset(&keep))
}

/// Name of a table-reference argument, if it is one.
fn table_name(e: &Expr) -> Option<&str> {
    match &e.unparen().kind {
        ExprKind::TableRef { name } | ExprKind::Keyword(name) => Some(name),
        _ => None,
    }
}

fn all_impl(i: &Interp<'_>, env: &Env, args: &[Expr], f: &str, with_blank: bool) -> R {
    if args.is_empty() {
        return Err(DaxError::argument(
            f,
            "without arguments it can only be used as a CALCULATE filter",
        ));
    }
    let first = arg(f, args, 0)?;
    if let Some(name) = table_name(first) {
        if args.len() > 1 {
            return Err(DaxError::argument(f, "expects a single table reference"));
        }
        if let Some(t) = i.query_tables.get(&name_key(name)) {
            return Ok(Val::Table(Arc::clone(t)));
        }
        let data = i.snapshot.table(name).map_err(|_| DaxError::UnknownTable {
            name: name.to_owned(),
        })?;
        let blank = with_blank && i.snapshot.graph().has_blank_row(data.name());
        let n = data.row_count();
        return tbl(
            i,
            VirtualTable::from_base(Arc::clone(data), RowSet::all(n), blank),
        );
    }
    let mut table: Option<String> = None;
    let mut cols = Vec::with_capacity(args.len());
    for a in args {
        let (t, c) = i.column_arg(env, a, f)?;
        match &table {
            Some(existing) if !names_eq(existing, &t) => {
                return Err(DaxError::argument(
                    f,
                    "all columns must belong to the same table",
                ));
            }
            Some(_) => {}
            None => table = Some(t),
        }
        cols.push(c);
    }
    let table = table.unwrap_or_default();
    Ok(Val::Table(i.all_columns(&table, &cols, with_blank)?))
}

fn all(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    all_impl(i, env, args, "ALL", true)
}

fn allnoblankrow(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    all_impl(i, env, args, "ALLNOBLANKROW", false)
}

fn removefilters(_: &Interp<'_>, _: &Env, _: &[Expr]) -> R {
    Err(DaxError::argument(
        "REMOVEFILTERS",
        "can only be used as a CALCULATE filter argument",
    ))
}

fn allexcept(_: &Interp<'_>, _: &Env, _: &[Expr]) -> R {
    Err(DaxError::Unsupported {
        feature: "ALLEXCEPT outside of CALCULATE filter arguments".into(),
    })
}

/// A one-column table of `values` with the lineage of `table[column]`.
pub(super) fn column_table(
    i: &Interp<'_>,
    table: &str,
    column: &str,
    values: Vec<Value>,
) -> VirtualTable {
    let data_type = i
        .snapshot
        .table(table)
        .ok()
        .and_then(|d| d.column_type(column).ok().cloned());
    VirtualTable::materialized(
        vec![VColumn::model(table, column, data_type)],
        values.into_iter().map(|v| vec![v]).collect(),
    )
}

fn values(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("VALUES", args, 1, 1)?;
    let a = arg("VALUES", args, 0)?;
    if let Some(name) = table_name(a)
        && !i.query_tables.contains_key(&name_key(name))
        && let Ok(data) = i.snapshot.table(name)
    {
        let vis = i.snapshot.visible_shared(&env.filter, data.name())?;
        return tbl(
            i,
            VirtualTable::from_base(Arc::clone(data), vis.rows.clone(), vis.blank_row),
        );
    }
    if let ExprKind::ColumnRef { .. } = a.unparen().kind {
        let (t, c) = i.column_arg(env, a, "VALUES")?;
        let vals = i.snapshot.values(&env.filter, &t, &c)?;
        return tbl(i, column_table(i, &t, &c, vals));
    }
    Ok(Val::Table(i.table(env, a)?))
}

fn distinct(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("DISTINCT", args, 1, 1)?;
    let a = arg("DISTINCT", args, 0)?;
    if let ExprKind::ColumnRef { .. } = a.unparen().kind {
        let (t, c) = i.column_arg(env, a, "DISTINCT")?;
        let vis = i.snapshot.visible_shared(&env.filter, &t)?;
        let vals = i.snapshot.distinct(&t, &c, &vis.rows)?;
        return tbl(i, column_table(i, &t, &c, vals));
    }
    tbl(i, i.table(env, a)?.distinct())
}

/// `"name", expr` pairs starting at `args[from]`.
fn name_expr_pairs<'e>(f: &str, args: &'e [Expr], from: usize) -> Result<Vec<(String, &'e Expr)>> {
    let rest = args.get(from..).unwrap_or_default();
    if rest.len() % 2 != 0 {
        return Err(DaxError::argument(
            f,
            "expects pairs of a column name and an expression",
        ));
    }
    let (pairs, _) = rest.as_chunks::<2>();
    pairs
        .iter()
        .map(|[name, expr]| Ok((name_arg(f, name)?, expr)))
        .collect()
}

/// Column metadata for `name = expr` over rows of `source`: a plain column
/// reference keeps its lineage and type.
fn derived_column(
    i: &Interp<'_>,
    env: &Env,
    source: &VirtualTable,
    name: String,
    expr: &Expr,
    keep_table: bool,
) -> VColumn {
    if let ExprKind::ColumnRef { table, column } = &expr.unparen().kind {
        if let Some(idx) = source.find_column(table.as_deref(), column)
            && let Some(src) = source.columns.get(idx)
        {
            return VColumn {
                table: if keep_table { src.table.clone() } else { None },
                name,
                lineage: src.lineage.clone(),
                data_type: src.data_type.clone(),
            };
        }
        if let Ok((t, c)) = i.resolve_column(env, table.as_deref(), column)
            && i.find_measure(table.as_deref(), column)
                .ok()
                .flatten()
                .is_none()
        {
            let data_type = i
                .snapshot
                .table(&t)
                .ok()
                .and_then(|d| d.column_type(&c).ok().cloned());
            return VColumn {
                table: keep_table.then(|| t.clone()),
                name,
                lineage: Some(ColumnRef::new(t, c)),
                data_type,
            };
        }
    }
    VColumn::new(name)
}

/// Evaluates `exprs` for every row of `table`.
fn row_values(
    i: &Interp<'_>,
    env: &Env,
    table: &Arc<VirtualTable>,
    exprs: &[&Expr],
) -> Result<Vec<Vec<Value>>> {
    let base_stride = std::mem::size_of::<Vec<Value>>()
        .saturating_add(exprs.len().saturating_mul(std::mem::size_of::<Value>()));
    i.charge_bytes(table.row_count().saturating_mul(base_stride))?;
    let mut out = Vec::with_capacity(table.row_count());
    i.iterate(env, table, |row_env, _| {
        let row = exprs
            .iter()
            .map(|e| i.scalar(row_env, e))
            .collect::<Result<Vec<_>>>()?;
        let row_bytes = base_stride.saturating_add(
            row.iter()
                .map(super::super::budget::value_heap_bytes)
                .sum::<usize>(),
        );
        i.retain_bytes(row_bytes)?;
        out.push(row);
        Ok(true)
    })?;
    Ok(out)
}

fn selectcolumns(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("SELECTCOLUMNS", args, 1, usize::MAX)?;
    let table = i.iter_table(env, arg("SELECTCOLUMNS", args, 0)?)?;
    let mut columns = Vec::new();
    let mut exprs: Vec<&Expr> = Vec::new();
    let mut k = 1;
    while let Some(a) = args.get(k) {
        match &a.unparen().kind {
            ExprKind::String(name) => {
                let expr = arg("SELECTCOLUMNS", args, k + 1)?;
                columns.push(derived_column(i, env, &table, name.clone(), expr, false));
                exprs.push(expr);
                k += 2;
            }
            ExprKind::ColumnRef { column, .. } => {
                columns.push(derived_column(i, env, &table, column.clone(), a, true));
                exprs.push(a);
                k += 1;
            }
            _ => {
                return Err(DaxError::argument(
                    "SELECTCOLUMNS",
                    "expects column names in double quotes followed by expressions",
                ));
            }
        }
    }
    let rows = row_values(i, env, &table, &exprs)?;
    tbl(i, VirtualTable::materialized(columns, rows))
}

fn addcolumns(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("ADDCOLUMNS", args, 3, usize::MAX)?;
    let table = i.iter_table(env, arg("ADDCOLUMNS", args, 0)?)?;
    let pairs = name_expr_pairs("ADDCOLUMNS", args, 1)?;
    let columns = pairs
        .iter()
        .map(|(name, e)| derived_column(i, env, &table, name.clone(), e, false))
        .collect();
    let exprs: Vec<&Expr> = pairs.iter().map(|(_, e)| *e).collect();
    let rows = row_values(i, env, &table, &exprs)?;
    tbl(i, table.with_columns(columns, rows))
}

fn summarize(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("SUMMARIZE", args, 1, usize::MAX)?;
    let table = i.table(env, arg("SUMMARIZE", args, 0)?)?;
    let mut k = 1;
    let mut group_refs: Vec<(Option<String>, String)> = Vec::new();
    // ROLLUP levels (positions among the group-by columns), outermost first.
    let mut levels: Vec<Vec<usize>> = Vec::new();
    while let Some(a) = args.get(k) {
        match (&a.unparen().kind, a.unparen().as_call()) {
            (ExprKind::ColumnRef { table, column }, _) => {
                group_refs.push((table.clone(), column.clone()));
                k += 1;
            }
            (_, Some(("ROLLUP", rargs))) => {
                if !levels.is_empty() {
                    return Err(DaxError::Unsupported {
                        feature: "SUMMARIZE with several ROLLUP arguments".into(),
                    });
                }
                levels = rollup_levels(rargs, &mut group_refs)?;
                k += 1;
            }
            (ExprKind::Call { name, .. }, _) if name.starts_with("ROLLUP") => {
                return Err(DaxError::UnsupportedFunction { name: name.clone() });
            }
            _ => break,
        }
    }
    let pairs = name_expr_pairs("SUMMARIZE", args, k)?;

    // Group values (and, for stored tables, the rows of each group).
    let mut columns: Vec<VColumn> = Vec::new();
    let mut groups: Vec<SummaryGroup> = Vec::new();
    if let (Some(data), Some((rows, blank))) = (&table.base, table.base_rowset()) {
        let mut refs = Vec::new();
        for (t, c) in &group_refs {
            let (t, c) = i.resolve_column(env, t.as_deref(), c)?;
            let data_type = i
                .snapshot
                .table(&t)
                .ok()
                .and_then(|d| d.column_type(&c).ok().cloned());
            columns.push(VColumn::model(&t, &c, data_type));
            refs.push(ColumnRef::new(t, c));
        }
        for g in i.snapshot.group_by(data.name(), &refs, &rows)? {
            groups.push((g.values, Some((g.rows, false))));
        }
        if blank {
            let blank_values = vec![Value::Blank; refs.len()];
            match groups
                .iter_mut()
                .find(|(v, _)| v.iter().all(Value::is_blank))
            {
                Some((_, Some(set))) => set.1 = true,
                _ => groups.push((blank_values, Some((RowSet::empty(data.row_count()), true)))),
            }
        }
    } else {
        let mut idx = Vec::new();
        for (t, c) in &group_refs {
            let col = table
                .find_column(t.as_deref(), c)
                .ok_or_else(|| DaxError::unknown_column(t.as_deref().unwrap_or_default(), c))?;
            columns.push(
                table
                    .columns
                    .get(col)
                    .cloned()
                    .unwrap_or_else(|| VColumn::new(c)),
            );
            idx.push(col);
        }
        for (values, _) in group_positions(&table, &idx) {
            groups.push((values, None));
        }
    }
    let mut rolled_of: Vec<Arc<[usize]>> = vec![Arc::from(Vec::new()); groups.len()];
    if !levels.is_empty() {
        if !pairs.is_empty() && groups.iter().any(|(_, rows)| rows.is_none()) {
            return Err(DaxError::Unsupported {
                feature: "SUMMARIZE with ROLLUP and expressions over a table expression".into(),
            });
        }
        add_rollup_groups(i, &levels, &mut groups, &mut rolled_of)?;
    }
    let group_table = Arc::new(VirtualTable::materialized(
        columns,
        groups.iter().map(|(v, _)| v.clone()).collect(),
    ));
    if pairs.is_empty() {
        i.set_scope_retained(group_table.memory_bytes())?;
        return Ok(Val::Table(group_table));
    }
    let mut ext_values = Vec::with_capacity(groups.len());
    for (gi, ((_, rows), rolled)) in groups.iter().zip(&rolled_of).enumerate() {
        i.check_cancel()?;
        let mut genv = env.clone();
        if let (Some(data), Some((set, blank))) = (&table.base, rows) {
            let mut f: FilterContext = (*env.filter).clone();
            f.add(TableFilter::new(data.name(), set.clone()).with_blank_row(*blank));
            genv.filter = Arc::new(f);
        }
        let genv = genv.with_row(RowFrame::summarize_group(
            Arc::clone(&group_table),
            RowPos::Item(gi),
            Arc::clone(rolled),
        ));
        ext_values.push(
            pairs
                .iter()
                .map(|(_, e)| i.scalar(&genv, e))
                .collect::<Result<Vec<_>>>()?,
        );
    }
    let ext_columns = pairs.iter().map(|(n, _)| VColumn::new(n.clone())).collect();
    tbl(i, group_table.with_columns(ext_columns, ext_values))
}

/// Levels of `ROLLUP(column | ROLLUPGROUP(column, …), …)` in `SUMMARIZE`,
/// appended to the group-by columns: their positions, outermost first.
fn rollup_levels(
    args: &[Expr],
    group_refs: &mut Vec<(Option<String>, String)>,
) -> Result<Vec<Vec<usize>>> {
    if args.is_empty() {
        return Err(DaxError::argument("ROLLUP", "expects at least one column"));
    }
    let mut levels = Vec::with_capacity(args.len());
    for a in args {
        let cols: Vec<&Expr> = match a.unparen().as_call() {
            Some(("ROLLUPGROUP", inner)) if !inner.is_empty() => inner.iter().collect(),
            _ => vec![a],
        };
        let mut level = Vec::with_capacity(cols.len());
        for c in cols {
            let ExprKind::ColumnRef { table, column } = &c.unparen().kind else {
                return Err(DaxError::argument(
                    "ROLLUP",
                    "expects group-by columns or ROLLUPGROUP of columns",
                ));
            };
            level.push(group_refs.len());
            group_refs.push((table.clone(), column.clone()));
        }
        levels.push(level);
    }
    Ok(levels)
}

/// Adds the `ROLLUP` subtotal groups after the detail groups: the last
/// level rolled up (its columns BLANK), then the last two, … down to the
/// grand total. A subtotal group holds the rows of the detail groups it
/// merges; `rolled_of` gets the rolled-up positions of each new group.
fn add_rollup_groups(
    i: &Interp<'_>,
    levels: &[Vec<usize>],
    groups: &mut Vec<SummaryGroup>,
    rolled_of: &mut Vec<Arc<[usize]>>,
) -> Result<()> {
    let detail = groups.len();
    for depth in 1..=levels.len() {
        i.check_cancel()?;
        let rolled: Vec<usize> = levels
            .iter()
            .skip(levels.len() - depth)
            .flatten()
            .copied()
            .collect();
        let mut index: HashMap<Vec<ValueKey>, usize> = HashMap::new();
        let mut merged: Vec<(Vec<Value>, Vec<usize>)> = Vec::new();
        for (g, (values, _)) in groups.iter().take(detail).enumerate() {
            let values: Vec<Value> = values
                .iter()
                .enumerate()
                .map(|(c, v)| {
                    if rolled.contains(&c) {
                        Value::Blank
                    } else {
                        v.clone()
                    }
                })
                .collect();
            let key: Vec<ValueKey> = values.iter().map(ValueKey::from).collect();
            match index.get(&key) {
                Some(&at) => {
                    if let Some((_, members)) = merged.get_mut(at) {
                        members.push(g);
                    }
                }
                None => {
                    index.insert(key, merged.len());
                    merged.push((values, vec![g]));
                }
            }
        }
        let added = merged.len();
        for (values, members) in merged {
            let mut rows: Option<(RowSet, bool)> = None;
            for g in members {
                if let Some((_, Some((set, blank)))) = groups.get(g) {
                    match &mut rows {
                        Some((acc, acc_blank)) => {
                            acc.union_with(set);
                            *acc_blank |= *blank;
                        }
                        None => rows = Some((set.clone(), *blank)),
                    }
                }
            }
            groups.push((values, rows));
        }
        rolled_of.extend(std::iter::repeat_n(Arc::from(rolled), added));
    }
    Ok(())
}

/// Value combinations of `cols` (all of `table`) visible in `filter`.
pub(super) fn visible_combos(
    i: &Interp<'_>,
    filter: &FilterContext,
    table: &str,
    cols: &[String],
) -> Result<Vec<Vec<Value>>> {
    Ok(fast::table_combos(i, filter, table, cols)?)
}

/// A `ROLLUPADDISSUBTOTAL` group: levels (indices into the group-by
/// columns; a `ROLLUPGROUP` level has several) and their subtotal flag
/// column names, outermost first.
struct Rollup {
    levels: Vec<Vec<usize>>,
    flags: Vec<String>,
}

/// Group-by columns of `ROLLUPADDISSUBTOTAL(col | ROLLUPGROUP(…), "flag", …)`.
fn rollup_spec(
    i: &Interp<'_>,
    env: &Env,
    args: &[Expr],
    group: &mut Vec<(String, String)>,
) -> Result<Rollup> {
    let mut out = Rollup {
        levels: Vec::new(),
        flags: Vec::new(),
    };
    let mut k = 0;
    while let Some(a) = args.get(k) {
        let cols: Vec<&Expr> = match (&a.unparen().kind, a.as_call()) {
            (ExprKind::ColumnRef { .. }, _) => vec![a],
            (_, Some(("ROLLUPGROUP", inner))) => inner.iter().collect(),
            _ => {
                return Err(DaxError::Unsupported {
                    feature: "ROLLUPADDISSUBTOTAL with grand-total or group-level filters".into(),
                });
            }
        };
        let mut level = Vec::with_capacity(cols.len());
        for c in cols {
            level.push(group.len());
            group.push(i.column_arg(env, c, "ROLLUPADDISSUBTOTAL")?);
        }
        let flag = args.get(k + 1).ok_or_else(|| {
            DaxError::argument(
                "ROLLUPADDISSUBTOTAL",
                "each column must be followed by the name of its subtotal column",
            )
        })?;
        out.flags.push(name_arg("ROLLUPADDISSUBTOTAL", flag)?);
        out.levels.push(level);
        k += 2;
    }
    if out.levels.is_empty() {
        return Err(DaxError::argument(
            "ROLLUPADDISSUBTOTAL",
            "expects at least one column",
        ));
    }
    Ok(out)
}

fn summarizecolumns(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    let mut k = 0;
    let mut group: Vec<(String, String)> = Vec::new();
    let mut rollups: Vec<Rollup> = Vec::new();
    while let Some(a) = args.get(k) {
        if let ExprKind::ColumnRef { .. } = a.unparen().kind {
            group.push(i.column_arg(env, a, "SUMMARIZECOLUMNS")?);
        } else if let Some(("ROLLUPADDISSUBTOTAL", rargs)) = a.as_call() {
            rollups.push(rollup_spec(i, env, rargs, &mut group)?);
        } else if let Some(("ROLLUPGROUP", cols)) = a.as_call() {
            for c in cols {
                group.push(i.column_arg(env, c, "SUMMARIZECOLUMNS")?);
            }
        } else {
            break;
        }
        k += 1;
    }
    // NONVISUAL(filter) filters like any filter argument but is left out of
    // the shadow context, so ALLSELECTED inside does not restore it.
    let mut filter_args: Vec<Expr> = Vec::new();
    let mut visual_args: Vec<Expr> = Vec::new();
    let mut nonvisual_args: Vec<Expr> = Vec::new();
    while let Some(a) = args.get(k) {
        if matches!(a.unparen().kind, ExprKind::String(_)) {
            break;
        }
        match a.as_call() {
            Some((name, _)) if name.starts_with("ROLLUP") => {
                return Err(DaxError::argument(
                    "SUMMARIZECOLUMNS",
                    format!("{name} must come before the filter arguments"),
                ));
            }
            Some(("NONVISUAL", nargs)) => {
                let [inner] = nargs else {
                    return Err(DaxError::argument(
                        "NONVISUAL",
                        "expects exactly one filter",
                    ));
                };
                filter_args.push(inner.clone());
                nonvisual_args.push(inner.clone());
                k += 1;
                continue;
            }
            _ => {}
        }
        filter_args.push(a.clone());
        visual_args.push(a.clone());
        k += 1;
    }
    let nonvisual = !nonvisual_args.is_empty();
    if nonvisual {
        check_nonvisual_columns(i, env, &nonvisual_args, &group)?;
    }
    let pairs: Vec<(String, &Expr, bool)> = name_expr_pairs("SUMMARIZECOLUMNS", args, k)?
        .into_iter()
        .map(|(n, e)| match e.unparen().as_call() {
            Some(("IGNORE", [inner])) => (n, inner, true),
            _ => (n, e, false),
        })
        .collect();
    let fa = i.collect_filter_args(env, &filter_args, "SUMMARIZECOLUMNS")?;
    let together = Together::plan(i, &fa, &group)?;
    let fctx = Arc::new(i.apply_filter_args(&env.filter, fa));
    let shadow = if nonvisual {
        let visual = i.collect_filter_args(env, &visual_args, "SUMMARIZECOLUMNS")?;
        Shadow::fixed(Arc::new(i.apply_filter_args(&env.filter, visual)))
    } else {
        Shadow::fixed(Arc::clone(&fctx))
    };

    // Group columns by table, remembering their output positions.
    let mut by_table: Vec<(String, Vec<(usize, String)>)> = Vec::new();
    for (pos, (t, c)) in group.iter().enumerate() {
        match by_table.iter_mut().find(|(bt, _)| names_eq(bt, t)) {
            Some((_, cols)) => cols.push((pos, c.clone())),
            None => by_table.push((t.clone(), vec![(pos, c.clone())])),
        }
    }
    // Each group table lists its values under the filters (outer ones and filter arguments
    // alike) that have columns of that table. Any other filter hides a value only through the
    // expressions, also one on a table that this table is related to.
    let graph = i.snapshot.graph_for(&fctx);
    let listed: Vec<Arc<FilterContext>> = by_table
        .iter()
        .map(|(t, _)| {
            fctx.with_columns_of(&graph, t)
                .map_or_else(|| Arc::clone(&fctx), Arc::new)
        })
        .collect();
    let width = group.len();
    if rollups.is_empty() && !pairs.is_empty() {
        let exprs: Vec<(&Expr, bool)> = pairs.iter().map(|(_, e, ig)| (*e, *ig)).collect();
        if let Some(mut rows) =
            fast::summarize_columns(i, env, &fctx, &group, &by_table, &listed, &exprs)?
        {
            together.iter().for_each(|t| t.keep(&mut rows));
            let columns = summarize_columns_header(i, &group, &rollups, &pairs);
            return tbl(i, VirtualTable::materialized(columns, rows));
        }
    }
    let counted: Vec<&Expr> = pairs
        .iter()
        .filter(|(_, _, ignored)| !ignored)
        .map(|(_, e, _)| *e)
        .collect();
    let occurring = Occurring::plan(i, env, &fctx, &group, &counted)?;
    let mut combos: Vec<Vec<Value>> = vec![vec![Value::Blank; width]];
    // Per group table the positions of its columns and its values; only when `occurring`
    // combines them.
    let mut shown = Vec::new();
    for ((t, cols), filter) in by_table.iter().zip(&listed) {
        let names: Vec<String> = cols.iter().map(|(_, c)| c.clone()).collect();
        let table_combos = visible_combos(i, filter, t, &names)?;
        if occurring.is_some() {
            shown.push((cols.iter().map(|(pos, _)| *pos).collect(), table_combos));
            continue;
        }
        if combos.len().saturating_mul(table_combos.len()) > MAX_GENERATED_ROWS {
            return Err(DaxError::evaluation(
                "SUMMARIZECOLUMNS: the result is too large",
            ));
        }
        let mut next = Vec::with_capacity(combos.len() * table_combos.len());
        for base in &combos {
            for tc in &table_combos {
                let mut row = base.clone();
                for ((pos, _), v) in cols.iter().zip(tc) {
                    if let Some(slot) = row.get_mut(*pos) {
                        *slot = v.clone();
                    }
                }
                next.push(row);
            }
            i.check_cancel()?;
        }
        combos = next;
    }

    // Detail rows first, then every subtotal level (rolled-up columns BLANK).
    let flag_count: usize = rollups.iter().map(|r| r.flags.len()).sum();
    let mut states: Vec<Vec<usize>> = vec![vec![0; rollups.len()]];
    for (ri, r) in rollups.iter().enumerate() {
        let mut next = Vec::new();
        for st in &states {
            for depth in 0..=r.levels.len() {
                let mut s2 = st.clone();
                if let Some(slot) = s2.get_mut(ri) {
                    *slot = depth;
                }
                next.push(s2);
            }
        }
        states = next;
    }
    let mut out_rows = Vec::new();
    let of_row = size_of::<Vec<Value>>() + (width + flag_count + pairs.len()) * size_of::<Value>();
    for state in &states {
        let mut rolled = vec![false; width];
        let mut flags = Vec::with_capacity(flag_count);
        for (r, depth) in rollups.iter().zip(state) {
            let first_rolled = r.levels.len() - depth;
            for (li, level) in r.levels.iter().enumerate() {
                let is_rolled = li >= first_rolled;
                flags.push(Value::Boolean(is_rolled));
                for c in level {
                    if let Some(slot) = rolled.get_mut(*c) {
                        *slot = is_rolled;
                    }
                }
            }
        }
        let scope: Arc<[ColumnRef]> = group
            .iter()
            .zip(&rolled)
            .filter(|(_, r)| !**r)
            .map(|((t, c), _)| ColumnRef::new(t.as_str(), c.as_str()))
            .collect();
        let kept: Vec<usize> = (0..width)
            .filter(|p| !rolled.get(*p).copied().unwrap_or(false))
            .collect();
        let _level = i.memory_scope();
        let rows_before = out_rows.len();
        // Per level, as a subtotal can have a value while none of its details has one.
        let mut level = match &occurring {
            Some(occurring) => occurring
                .among(i, width, &kept, &shown, MAX_GENERATED_ROWS)?
                .ok_or_else(|| DaxError::evaluation("SUMMARIZECOLUMNS: the result is too large"))?,
            None => distinct_level(i, &combos, &rolled)?,
        };
        for t in &together {
            if t.columns.iter().all(|c| kept.contains(c)) {
                t.keep(&mut level);
            }
        }
        let mut cenv = env.with_filter(Arc::clone(&fctx));
        cenv.shadow = Some(shadow.clone());
        cenv.scope = Arc::clone(&scope);
        let known = one_pass(i, &cenv, &group, &kept, &level, &pairs)?;
        let all_known = known.iter().all(Option::is_some);
        for (n, combo) in level.into_iter().enumerate() {
            i.check_cancel()?;
            let mut row = combo.clone();
            row.extend(flags.iter().cloned());
            if pairs.is_empty() {
                i.charge_bytes(of_row)?;
                out_rows.push(row);
                continue;
            }
            if !all_known {
                let mut f = (*fctx).clone();
                for p in &kept {
                    if let (Some((t, c)), Some(v)) = (group.get(*p), combo.get(*p)) {
                        let own = [v.clone()];
                        f.replace_column(ColumnFilter::in_values(t.as_str(), c.as_str(), own));
                    }
                }
                cenv.filter = Arc::new(f);
            }
            let values = pairs
                .iter()
                .zip(&known)
                .map(|((_, e, _), known)| match known {
                    Some(values) => Ok(values.get(n).cloned().unwrap_or_default()),
                    None => i.scalar(&cenv, e),
                })
                .collect::<Result<Vec<_>>>()?;
            let counted: Vec<&Value> = values
                .iter()
                .zip(&pairs)
                .filter(|(_, (_, _, ignored))| !ignored)
                .map(|(v, _)| v)
                .collect();
            // Only non-IGNORE values decide whether a row is kept; with
            // every expression ignored, every combination is kept.
            let empty = !counted.is_empty() && counted.iter().all(|v| v.is_blank());
            if empty {
                continue;
            }
            row.extend(values);
            i.charge_bytes(of_row)?;
            out_rows.push(row);
        }
        i.set_scope_retained((out_rows.len() - rows_before).saturating_mul(of_row))?;
    }
    let columns = summarize_columns_header(i, &group, &rollups, &pairs);
    tbl(i, VirtualTable::materialized(columns, out_rows))
}

/// The combinations of group columns of several tables that one filter argument keeps:
/// `FILTER(Sales, …)` leaves the products and stores that have such a sale together, not every
/// kept product with every kept store. Power BI does this for the filter arguments of
/// `SUMMARIZECOLUMNS` only, not for a filter around it.
struct Together {
    /// Positions of the group columns.
    columns: Vec<usize>,
    combinations: HashSet<Vec<ValueKey>>,
}

impl Together {
    fn plan(
        i: &Interp<'_>,
        filters: &FilterArgs,
        group: &[(String, String)],
    ) -> Result<Vec<Together>> {
        let graph = i.snapshot.graph();
        let mut out = Vec::new();
        for (spec, _) in &filters.filters {
            let (filter, listed) = match spec {
                FilterSpec::Column(_) => continue,
                FilterSpec::Table(filter) => (filter, None),
                FilterSpec::Tuple { filter, columns } => (filter, Some(columns)),
            };
            let columns: Vec<usize> = (0..group.len())
                .filter(|n| {
                    group.get(*n).is_some_and(|(t, c)| {
                        graph.expanded_path(&filter.table, t).is_some()
                            && listed.is_none_or(|listed| {
                                listed
                                    .iter()
                                    .any(|(lt, lc)| names_eq(lt, t) && names_eq(lc, c))
                            })
                    })
                })
                .collect();
            let refs: Vec<ColumnRef> = columns
                .iter()
                .filter_map(|n| group.get(*n))
                .map(|(t, c)| ColumnRef::new(t.as_str(), c.as_str()))
                .collect();
            let is_one_table = refs
                .iter()
                .zip(refs.iter().skip(1))
                .all(|(a, b)| names_eq(&a.table, &b.table));
            if is_one_table {
                continue;
            }
            let (index, _) = i.group_index(&filter.table, &refs, &filter.rows)?;
            let values = index.into_values();
            let mut combinations = HashSet::with_capacity(values.len());
            for row in &values {
                let key: Vec<ValueKey> = row.iter().map(ValueKey::from).collect();
                let heap: usize = key.iter().map(key_heap_bytes).sum();
                i.charge_bytes(size_of::<Vec<ValueKey>>() + size_of_val(key.as_slice()) + heap)?;
                combinations.insert(key);
            }
            if filter.include_blank_row {
                combinations.insert(vec![ValueKey::from(&Value::Blank); columns.len()]);
            }
            out.push(Together {
                columns,
                combinations,
            });
        }
        Ok(out)
    }

    /// Leaves the combinations of this filter in `rows`, which start with the group columns.
    fn keep(&self, rows: &mut Vec<Vec<Value>>) {
        rows.retain(|row| {
            let key: Vec<ValueKey> = self
                .columns
                .iter()
                .filter_map(|n| row.get(*n))
                .map(ValueKey::from)
                .collect();
            self.combinations.contains(&key)
        });
    }
}

/// The combinations of one subtotal level: rolled-up columns BLANK, each combination once.
fn distinct_level(
    i: &Interp<'_>,
    combos: &[Vec<Value>],
    rolled: &[bool],
) -> Result<Vec<Vec<Value>>> {
    let is_subtotal = rolled.iter().any(|r| *r);
    let mut seen: HashSet<Vec<ValueKey>> = HashSet::new();
    let mut level = Vec::with_capacity(if is_subtotal { 0 } else { combos.len() });
    for combo in combos {
        i.check_cancel()?;
        let combo: Vec<Value> = combo
            .iter()
            .zip(rolled)
            .map(|(v, r)| if *r { Value::Blank } else { v.clone() })
            .collect();
        if !is_subtotal || seen.insert(combo.iter().map(ValueKey::from).collect()) {
            level.push(combo);
        }
    }
    Ok(level)
}

/// Per extension expression its value for every combination of `level`, when one pass over the
/// data finds them all (see [`Grouped`]).
fn one_pass(
    i: &Interp<'_>,
    env: &Env,
    group: &[(String, String)],
    kept: &[usize],
    level: &[Vec<Value>],
    pairs: &[(String, &Expr, bool)],
) -> Result<Vec<Option<Vec<Value>>>> {
    let _axes = i.memory_scope();
    let Some(grouped) = Grouped::new(i, group, kept, level) else {
        return Ok(vec![None; pairs.len()]);
    };
    let known = pairs
        .iter()
        .map(|(_, e, _)| grouped.evaluate(i, env, e))
        .collect::<Result<Vec<_>>>()?;
    let values: usize = known.iter().flatten().map(Vec::len).sum();
    i.set_scope_retained(values.saturating_mul(size_of::<Value>()))?;
    Ok(known)
}

/// Result columns of `SUMMARIZECOLUMNS`: group columns, subtotal flags,
/// extension columns.
fn summarize_columns_header(
    i: &Interp<'_>,
    group: &[(String, String)],
    rollups: &[Rollup],
    pairs: &[(String, &Expr, bool)],
) -> Vec<VColumn> {
    let mut columns: Vec<VColumn> = group
        .iter()
        .map(|(t, c)| {
            let dt = i
                .snapshot
                .table(t)
                .ok()
                .and_then(|d| d.column_type(c).ok().cloned());
            VColumn::model(t, c, dt)
        })
        .collect();
    for r in rollups {
        for name in &r.flags {
            let mut col = VColumn::new(name.clone());
            col.data_type = Some(ArrowType::Boolean);
            columns.push(col);
        }
    }
    columns.extend(pairs.iter().map(|(n, _, _)| VColumn::new(n.clone())));
    columns
}

fn rollup_only(_: &Interp<'_>, _: &Env, _: &[Expr]) -> R {
    Err(DaxError::argument(
        "ROLLUPADDISSUBTOTAL",
        "ROLLUPADDISSUBTOTAL and ROLLUPGROUP can only be used as group-by arguments of SUMMARIZECOLUMNS",
    ))
}

/// `ROLLUP(…)` is only valid as a group-by argument of `SUMMARIZE`, which
/// unwraps it.
fn rollup_in_summarize(_: &Interp<'_>, _: &Env, _: &[Expr]) -> R {
    Err(DaxError::argument(
        "ROLLUP",
        "it can only be used as a group-by argument of SUMMARIZE",
    ))
}

/// `IGNORE(expr)` is only valid as a whole extension expression of
/// `SUMMARIZECOLUMNS`, which unwraps it; evaluated anywhere else it is an
/// error, as in Power BI.
fn ignore(_: &Interp<'_>, _: &Env, args: &[Expr]) -> R {
    arity("IGNORE", args, 1, 1)?;
    Err(DaxError::argument(
        "IGNORE",
        "it can only be used in the SUMMARIZECOLUMNS function",
    ))
}

/// `NONVISUAL(filter)` is only valid as a filter argument of
/// `SUMMARIZECOLUMNS`, which unwraps it.
fn nonvisual(_: &Interp<'_>, _: &Env, args: &[Expr]) -> R {
    arity("NONVISUAL", args, 1, 1)?;
    Err(DaxError::argument(
        "NONVISUAL",
        "it can only be used as a filter argument of SUMMARIZECOLUMNS",
    ))
}

/// Like Desktop, a `NONVISUAL` filter may only filter `SUMMARIZECOLUMNS`
/// group-by columns (a whole-table filter never qualifies).
fn check_nonvisual_columns(
    i: &Interp<'_>,
    env: &Env,
    filters: &[Expr],
    group: &[(String, String)],
) -> Result<()> {
    let grouped = |t: &str, c: &str| {
        group
            .iter()
            .any(|(gt, gc)| names_eq(gt, t) && names_eq(gc, c))
    };
    let fa = i.collect_filter_args(env, filters, "SUMMARIZECOLUMNS")?;
    for (spec, _) in &fa.filters {
        let ok = match spec {
            FilterSpec::Column(c) => grouped(&c.table, &c.column),
            FilterSpec::Tuple { columns, .. } => columns.iter().all(|(t, c)| grouped(t, c)),
            FilterSpec::Table(_) => false,
        };
        if !ok {
            return Err(DaxError::evaluation(
                "NONVISUAL function cannot be applied on non group-by columns.",
            ));
        }
    }
    Ok(())
}

/// `ALLSELECTED(T)` / `ALLSELECTED(T[c], …)` as a table: the rows (value
/// combinations) visible once the filters on that scope are replaced by
/// the shadow context's (see [`crate::EvalContext::with_allselected`]).
fn allselected(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    if args.is_empty() {
        return Err(DaxError::argument(
            "ALLSELECTED",
            "without arguments it can only be used as a CALCULATE filter",
        ));
    }
    let target = i.selected_target(env, args)?;
    let f = i.allselected_table_context(env, &target)?;
    match target {
        crate::eval::filters::Selected::Table(t) => {
            let data = i.snapshot.table(&t)?;
            let vis = i.snapshot.visible_shared(&f, data.name())?;
            tbl(
                i,
                VirtualTable::from_base(Arc::clone(data), vis.rows.clone(), vis.blank_row),
            )
        }
        crate::eval::filters::Selected::Columns(cols) => {
            let Some((table, _)) = cols.first().cloned() else {
                return tbl(i, VirtualTable::empty(Vec::new()));
            };
            if cols.iter().any(|(t, _)| !names_eq(t, &table)) {
                return Err(DaxError::argument(
                    "ALLSELECTED",
                    "all columns must belong to the same table",
                ));
            }
            let names: Vec<String> = cols.iter().map(|(_, c)| c.clone()).collect();
            let rows = visible_combos(i, &f, &table, &names)?;
            let columns = cols
                .iter()
                .map(|(t, c)| {
                    let dt = i
                        .snapshot
                        .table(t)
                        .ok()
                        .and_then(|d| d.column_type(c).ok().cloned());
                    VColumn::model(t, c, dt)
                })
                .collect();
            tbl(i, VirtualTable::materialized(columns, rows))
        }
        crate::eval::filters::Selected::All => Err(DaxError::argument(
            "ALLSELECTED",
            "without arguments it can only be used as a CALCULATE filter",
        )),
    }
}

/// `FILTERS(T[c])`: the values allowed by the filters applied directly to
/// the column (all values when it is not filtered).
fn filters(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("FILTERS", args, 1, 1)?;
    let (t, c) = i.column_arg(env, arg("FILTERS", args, 0)?, "FILTERS")?;
    let values = super::info::direct_filter_values(i, env, &t, &c)?;
    tbl(i, column_table(i, &t, &c, values))
}

/// `GENERATE(t1, t2)`: for each row of `t1`, the rows of `t2` evaluated in
/// that row context, side by side (`all`: keep `t1` rows with no match,
/// with BLANKs).
fn generate_impl(i: &Interp<'_>, env: &Env, args: &[Expr], f: &str, all: bool) -> R {
    arity(f, args, 2, 2)?;
    let left = i.iter_table(env, arg(f, args, 0)?)?;
    let right_expr = arg(f, args, 1)?;
    let mut right_columns: Option<Vec<VColumn>> = None;
    let mut rows: Vec<(Vec<Value>, Vec<Vec<Value>>)> = Vec::new();
    i.iterate(env, &left, |row_env, pos| {
        let right = i.table(row_env, right_expr)?;
        if right_columns.is_none() {
            right_columns = Some(right.columns().to_vec());
        }
        let lrow = left.row_values(pos);
        let rrows = right.rows();
        let added = rrows.len().max(usize::from(all));
        let cols = left.column_count().saturating_add(right.column_count());
        let stride = super::super::budget::estimate_row_bytes(cols, &lrow);
        i.retain_bytes(added.saturating_mul(stride))?;
        rows.push((lrow, rrows));
        Ok(true)
    })?;
    let right_columns = match right_columns {
        Some(c) => c,
        None => i
            .table(env, right_expr)
            .map_or_else(|_| Vec::new(), |t| t.columns().to_vec()),
    };
    let width = right_columns.len();
    let mut out = Vec::new();
    for (l, rs) in rows {
        if rs.is_empty() && all {
            let mut row = l.clone();
            row.extend(std::iter::repeat_n(Value::Blank, width));
            out.push(row);
        }
        for r in rs {
            if out.len() >= MAX_GENERATED_ROWS {
                return Err(DaxError::evaluation(format!(
                    "{f}: the result is too large"
                )));
            }
            let mut row = l.clone();
            row.extend(
                r.into_iter()
                    .chain(std::iter::repeat(Value::Blank))
                    .take(width),
            );
            out.push(row);
        }
    }
    let mut columns = left.columns().to_vec();
    columns.extend(right_columns);
    tbl(i, VirtualTable::materialized(columns, out))
}

fn generate(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    generate_impl(i, env, args, "GENERATE", false)
}

fn generateall(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    generate_impl(i, env, args, "GENERATEALL", true)
}

/// Natural join on the columns with the same name (case-insensitive)
/// whose lineages, when both have one, agree.
fn natural_join(i: &Interp<'_>, env: &Env, args: &[Expr], f: &str, outer: bool) -> R {
    arity(f, args, 2, 2)?;
    let left = i.table(env, arg(f, args, 0)?)?;
    let right = i.table(env, arg(f, args, 1)?)?;
    let mut keys: Vec<(usize, usize)> = Vec::new();
    for (li, lc) in left.columns().iter().enumerate() {
        let found = right.columns().iter().position(|rc| {
            names_eq(&rc.name, &lc.name)
                && match (&lc.lineage, &rc.lineage) {
                    (Some(a), Some(b)) => a.matches(&b.table, &b.column),
                    _ => true,
                }
        });
        if let Some(ri) = found {
            keys.push((li, ri));
        }
    }
    if keys.is_empty() {
        return Err(DaxError::argument(f, "no common join columns were found"));
    }
    let right_keep: Vec<usize> = (0..right.column_count())
        .filter(|c| !keys.iter().any(|(_, r)| r == c))
        .collect();
    let mut index: HashMap<Vec<ValueKey>, Vec<Vec<Value>>> = HashMap::new();
    for p in right.positions() {
        let key: Vec<ValueKey> = keys
            .iter()
            .map(|(_, r)| ValueKey::from(right.value(p, *r)))
            .collect();
        let extra = right_keep.iter().map(|c| right.value(p, *c)).collect();
        index.entry(key).or_default().push(extra);
    }
    let mut out = Vec::new();
    for p in left.positions() {
        i.check_cancel()?;
        let key: Vec<ValueKey> = keys
            .iter()
            .map(|(l, _)| ValueKey::from(left.value(p, *l)))
            .collect();
        let base = left.row_values(p);
        match index.get(&key) {
            Some(matches) => {
                for extra in matches {
                    if out.len() >= MAX_GENERATED_ROWS {
                        return Err(DaxError::evaluation(format!(
                            "{f}: the result is too large"
                        )));
                    }
                    let mut row = base.clone();
                    row.extend(extra.iter().cloned());
                    i.charge_bytes(super::super::budget::estimate_row_bytes(row.len(), &row))?;
                    out.push(row);
                }
            }
            None if outer => {
                let mut row = base;
                row.extend(std::iter::repeat_n(Value::Blank, right_keep.len()));
                out.push(row);
            }
            None => {}
        }
    }
    let mut columns = left.columns().to_vec();
    columns.extend(
        right_keep
            .iter()
            .filter_map(|c| right.columns().get(*c).cloned()),
    );
    tbl(i, VirtualTable::materialized(columns, out))
}

fn naturalinnerjoin(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    natural_join(i, env, args, "NATURALINNERJOIN", false)
}

fn naturalleftouterjoin(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    natural_join(i, env, args, "NATURALLEFTOUTERJOIN", true)
}

/// How a `GROUPBY` column is read from the grouped table.
enum GroupKey {
    Column(usize),
    /// A column of a table related to the (stored) base table.
    Related(String, String),
}

/// `GROUPBY(table, col…, "name", expr…)`: one row per combination of the
/// group-by columns (columns of the table or of related one-side tables);
/// each expression is evaluated with `CURRENTGROUP()` bound to the group's
/// rows.
fn groupby(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("GROUPBY", args, 1, usize::MAX)?;
    let table = i.table(env, arg("GROUPBY", args, 0)?)?;
    let mut k = 1;
    let mut keys = Vec::new();
    let mut columns = Vec::new();
    while let Some(a) = args.get(k) {
        let ExprKind::ColumnRef { table: t, column } = &a.unparen().kind else {
            break;
        };
        if let Some(ix) = table.find_column(t.as_deref(), column) {
            columns.push(
                table
                    .columns()
                    .get(ix)
                    .cloned()
                    .unwrap_or_else(|| VColumn::new(column.clone())),
            );
            keys.push(GroupKey::Column(ix));
        } else {
            let (rt, rc) = i.column_arg(env, a, "GROUPBY")?;
            let reachable = table
                .base_table()
                .is_some_and(|b| i.snapshot.graph().expanded_path(b, &rt).is_some());
            if !reachable {
                return Err(DaxError::argument(
                    "GROUPBY",
                    format!(
                        "the column {} is not in the table or a related table",
                        crate::eval::interp::snippet(a)
                    ),
                ));
            }
            let dt = i
                .snapshot
                .table(&rt)
                .ok()
                .and_then(|d| d.column_type(&rc).ok().cloned());
            columns.push(VColumn::model(&rt, &rc, dt));
            keys.push(GroupKey::Related(rt, rc));
        }
        k += 1;
    }
    let pairs = name_expr_pairs("GROUPBY", args, k)?;
    let base = table.base_table().map(str::to_owned);
    let mut index: HashMap<Vec<ValueKey>, usize> = HashMap::new();
    let mut groups: Vec<(Vec<Value>, Vec<RowPos>)> = Vec::new();
    for p in table.positions() {
        i.check_cancel()?;
        let mut values = Vec::with_capacity(keys.len());
        for key in &keys {
            values.push(match key {
                GroupKey::Column(ix) => table.value(p, *ix),
                GroupKey::Related(t, c) => match &base {
                    Some(b) if table.base_row(p) != crate::eval::table::BLANK_ROW => {
                        i.snapshot.related_value(b, table.base_row(p), t, c)?
                    }
                    _ => Value::Blank,
                },
            });
        }
        let key: Vec<ValueKey> = values.iter().map(ValueKey::from).collect();
        match index.get(&key) {
            Some(&g) => {
                if let Some(group) = groups.get_mut(g) {
                    group.1.push(p);
                }
            }
            None => {
                index.insert(key, groups.len());
                groups.push((values, vec![p]));
            }
        }
    }
    let group_table = Arc::new(VirtualTable::materialized(
        columns,
        groups.iter().map(|(v, _)| v.clone()).collect(),
    ));
    if pairs.is_empty() {
        i.set_scope_retained(group_table.memory_bytes())?;
        return Ok(Val::Table(group_table));
    }
    let mut ext_values = Vec::with_capacity(groups.len());
    for (gi, (_, positions)) in groups.iter().enumerate() {
        i.check_cancel()?;
        let current = Arc::new(table.subset(positions));
        let genv = env
            .with_var(CURRENTGROUP_VAR, VarValue::Table(current))
            .with_row(RowFrame::new(Arc::clone(&group_table), RowPos::Item(gi)));
        ext_values.push(
            pairs
                .iter()
                .map(|(_, e)| i.scalar(&genv, e))
                .collect::<Result<Vec<_>>>()?,
        );
    }
    let ext_columns = pairs.iter().map(|(n, _)| VColumn::new(n.clone())).collect();
    tbl(i, group_table.with_columns(ext_columns, ext_values))
}

fn currentgroup(_: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("CURRENTGROUP", args, 0, 0)?;
    match env.vars.get(CURRENTGROUP_VAR) {
        Some(VarValue::Table(t)) => Ok(Val::Table(Arc::clone(t))),
        _ => Err(DaxError::argument(
            "CURRENTGROUP",
            "can only be used in the expressions of GROUPBY",
        )),
    }
}

fn topn(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("TOPN", args, 2, usize::MAX)?;
    let n = ops::to_i64(&i.scalar(env, arg("TOPN", args, 0)?)?)?;
    let table = i.table(env, arg("TOPN", args, 1)?)?;
    let Some(n) = n else {
        return Ok(Val::Table(table));
    };
    let n = usize::try_from(n).unwrap_or(0);
    if n == 0 {
        return tbl(i, table.subset(&[]));
    }
    let specs = order_specs(i, env, args.get(2..).unwrap_or_default(), true)?;
    if specs.is_empty() {
        let keep: Vec<RowPos> = table.positions().into_iter().take(n).collect();
        return tbl(i, table.subset_ordered(&keep));
    }
    let desc: Vec<bool> = specs.iter().map(|(_, d)| *d).collect();
    let sorted = sort_positions(i, env, &table, &specs)?;
    let mut end = n.min(sorted.len());
    while end > 0 && end < sorted.len() {
        let (Some(prev), Some(next)) = (sorted.get(end - 1), sorted.get(end)) else {
            break;
        };
        if cmp_keys(&prev.0, &next.0, &desc) != std::cmp::Ordering::Equal {
            break;
        }
        end += 1;
    }
    let keep: Vec<RowPos> = sorted.iter().take(end).map(|(_, p)| *p).collect();
    tbl(i, table.subset_ordered(&keep))
}

fn same_width(f: &str, tables: &[Arc<VirtualTable>]) -> Result<usize> {
    let width = tables.first().map_or(0, |t| t.column_count());
    if tables.iter().any(|t| t.column_count() != width) {
        return Err(DaxError::argument(
            f,
            "all tables must have the same number of columns",
        ));
    }
    Ok(width)
}

fn union(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("UNION", args, 2, usize::MAX)?;
    let tables = args
        .iter()
        .map(|a| i.table(env, a))
        .collect::<Result<Vec<_>>>()?;
    let width = same_width("UNION", &tables)?;
    let Some(first) = tables.first() else {
        return tbl(i, VirtualTable::empty(Vec::new()));
    };
    let columns: Vec<VColumn> = (0..width)
        .map(|c| {
            let mut col = first
                .columns
                .get(c)
                .cloned()
                .unwrap_or_else(|| VColumn::new(""));
            let same = |f: &dyn Fn(&VColumn) -> bool| {
                tables.iter().all(|t| t.columns.get(c).is_some_and(f))
            };
            if let Some(lin) = col.lineage.clone()
                && !same(&|o| {
                    o.lineage
                        .as_ref()
                        .is_some_and(|l| l.matches(&lin.table, &lin.column))
                })
            {
                col.lineage = None;
                col.table = None;
            }
            if let Some(dt) = col.data_type.clone()
                && !same(&|o| o.data_type.as_ref() == Some(&dt))
            {
                col.data_type = None;
            }
            col
        })
        .collect();
    let rows = tables.iter().flat_map(|t| t.rows()).collect();
    tbl(i, VirtualTable::materialized(columns, rows))
}

fn set_op(i: &Interp<'_>, env: &Env, args: &[Expr], f: &str, keep_common: bool) -> R {
    arity(f, args, 2, 2)?;
    let left = i.table(env, arg(f, args, 0)?)?;
    let right = i.table(env, arg(f, args, 1)?)?;
    same_width(f, &[Arc::clone(&left), Arc::clone(&right)])?;
    let keys: HashSet<Vec<ValueKey>> = right
        .positions()
        .into_iter()
        .map(|p| right.row_key(p))
        .collect();
    let keep: Vec<RowPos> = left
        .positions()
        .into_iter()
        .filter(|p| keys.contains(&left.row_key(*p)) == keep_common)
        .collect();
    tbl(i, left.subset(&keep))
}

fn intersect(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    set_op(i, env, args, "INTERSECT", true)
}

fn except(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    set_op(i, env, args, "EXCEPT", false)
}

fn row(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("ROW", args, 2, usize::MAX)?;
    let pairs = name_expr_pairs("ROW", args, 0)?;
    let mut columns = Vec::with_capacity(pairs.len());
    let mut values = Vec::with_capacity(pairs.len());
    for (name, e) in pairs {
        columns.push(VColumn::new(name));
        values.push(i.scalar(env, e)?);
    }
    tbl(i, VirtualTable::materialized(columns, vec![values]))
}

#[derive(Clone, Copy)]
enum DtType {
    Integer,
    Double,
    String,
    Boolean,
    Currency,
    DateTime,
}

fn datatable_type(e: &Expr) -> Result<DtType> {
    let word = match &e.unparen().kind {
        ExprKind::Keyword(k) => k.to_ascii_uppercase(),
        ExprKind::TableRef { name } => name.to_ascii_uppercase(),
        _ => String::new(),
    };
    Ok(match word.as_str() {
        "INTEGER" => DtType::Integer,
        "DOUBLE" => DtType::Double,
        "STRING" => DtType::String,
        "BOOLEAN" => DtType::Boolean,
        "CURRENCY" => DtType::Currency,
        "DATETIME" => DtType::DateTime,
        _ => {
            return Err(DaxError::argument(
                "DATATABLE",
                "column types must be INTEGER, DOUBLE, STRING, BOOLEAN, CURRENCY or DATETIME",
            ));
        }
    })
}

fn datatable_value(t: DtType, v: &Value) -> Result<Value> {
    if v.is_blank() {
        return Ok(Value::Blank);
    }
    Ok(match t {
        DtType::Integer => ops::to_i64(v)?.map_or(Value::Blank, Value::Integer),
        DtType::Double => ops::to_f64(v)?.map_or(Value::Blank, Value::Double),
        DtType::String => Value::string(ops::to_text(v)),
        DtType::Boolean => ops::truth(v)?.map_or(Value::Blank, Value::Boolean),
        DtType::Currency => match ops::to_f64(v)?.and_then(Value::decimal_from_f64) {
            Some(d) => d,
            None => Value::Blank,
        },
        DtType::DateTime => ops::to_datetime(v)?.map_or(Value::Blank, Value::DateTime),
    })
}

fn arrow_of(t: DtType) -> ArrowType {
    match t {
        DtType::Integer => ArrowType::Int64,
        DtType::Double => ArrowType::Float64,
        DtType::String => ArrowType::Utf8,
        DtType::Boolean => ArrowType::Boolean,
        DtType::Currency => ArrowType::Decimal128(DECIMAL_PRECISION, DECIMAL_SCALE),
        DtType::DateTime => ArrowType::Timestamp(arrow::datatypes::TimeUnit::Microsecond, None),
    }
}

fn datatable(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("DATATABLE", args, 3, usize::MAX)?;
    let Some((data, defs)) = args.split_last() else {
        return Err(DaxError::argument("DATATABLE", "missing data"));
    };
    if defs.len() % 2 != 0 {
        return Err(DaxError::argument(
            "DATATABLE",
            "expects column name/type pairs followed by the data",
        ));
    }
    let mut columns = Vec::new();
    let mut types = Vec::new();
    let (defs, _) = defs.as_chunks::<2>();
    for [name, ty] in defs {
        let t = datatable_type(ty)?;
        let mut col = VColumn::new(name_arg("DATATABLE", name)?);
        col.data_type = Some(arrow_of(t));
        columns.push(col);
        types.push(t);
    }
    let ExprKind::TableConstructor { rows } = &data.unparen().kind else {
        return Err(DaxError::argument(
            "DATATABLE",
            "the data must be a table constructor such as {{\"a\", 1}, {\"b\", 2}}",
        ));
    };
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let cells: Vec<&Expr> = match row.as_slice() {
            [single] => match &single.unparen().kind {
                ExprKind::TableConstructor { rows: inner } => inner.iter().flatten().collect(),
                _ => vec![single],
            },
            many => many.iter().collect(),
        };
        if cells.len() != columns.len() {
            return Err(DaxError::argument(
                "DATATABLE",
                format!(
                    "each row must have {} values, found {}",
                    columns.len(),
                    cells.len()
                ),
            ));
        }
        let mut values = Vec::with_capacity(cells.len());
        for (cell, t) in cells.into_iter().zip(&types) {
            values.push(datatable_value(*t, &i.scalar(env, cell)?)?);
        }
        out.push(values);
    }
    tbl(i, VirtualTable::materialized(columns, out))
}

fn relatedtable(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("RELATEDTABLE", args, 1, 1)?;
    let a = arg("RELATEDTABLE", args, 0)?;
    let Some(name) = table_name(a) else {
        return Err(DaxError::argument(
            "RELATEDTABLE",
            "expects a table reference",
        ));
    };
    let filter = i.transition(env)?;
    Ok(Val::Table(i.table_ref(&env.with_filter(filter), name)?))
}

fn calculatetable(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("CALCULATETABLE", args, 1, usize::MAX)?;
    let filter = i.calculate_context(env, args.get(1..).unwrap_or_default(), "CALCULATETABLE")?;
    Ok(Val::Table(i.table(
        &env.with_filter(filter),
        arg("CALCULATETABLE", args, 0)?,
    )?))
}

fn crossjoin(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("CROSSJOIN", args, 2, usize::MAX)?;
    let mut columns: Vec<VColumn> = Vec::new();
    let mut rows: Vec<Vec<Value>> = vec![Vec::new()];
    for a in args {
        let t = i.table(env, a)?;
        let new_rows = rows.len().saturating_mul(t.row_count());
        if new_rows > MAX_GENERATED_ROWS {
            return Err(DaxError::evaluation("CROSSJOIN: the result is too large"));
        }
        columns.extend(t.columns.iter().cloned());
        let right = t.rows();
        let stride = rows
            .first()
            .map_or(0, |r| super::super::budget::estimate_row_bytes(0, r))
            .saturating_add(right.first().map_or(0, |r| {
                super::super::budget::estimate_row_bytes(columns.len(), r)
            }));
        i.charge_bytes(new_rows.saturating_mul(stride))?;
        let mut next = Vec::with_capacity(new_rows);
        for l in &rows {
            for r in &right {
                let mut row = l.clone();
                row.extend(r.iter().cloned());
                next.push(row);
            }
        }
        rows = next;
    }
    tbl(i, VirtualTable::materialized(columns, rows))
}

fn treatas(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("TREATAS", args, 2, usize::MAX)?;
    let table = i.table(env, arg("TREATAS", args, 0)?)?;
    let cols = args.get(1..).unwrap_or_default();
    if cols.len() != table.column_count() {
        return Err(DaxError::argument(
            "TREATAS",
            "the number of columns must match the table",
        ));
    }
    let columns = cols
        .iter()
        .map(|c| {
            let (t, c) = i.column_arg(env, c, "TREATAS")?;
            let dt = i
                .snapshot
                .table(&t)
                .ok()
                .and_then(|d| d.column_type(&c).ok().cloned());
            Ok(VColumn::model(&t, &c, dt))
        })
        .collect::<Result<Vec<_>>>()?;
    tbl(i, table.relabeled(columns))
}

/// `KEEPFILTERS` is only valid as a `CALCULATE`/`CALCULATETABLE` filter
/// argument ([`Interp::collect_filter_args`]) or as the table of an
/// iterator ([`Interp::iter_table`]); anywhere else it is an error, as in
/// Power BI.
fn keepfilters(_: &Interp<'_>, _: &Env, args: &[Expr]) -> R {
    arity("KEEPFILTERS", args, 1, 1)?;
    Err(DaxError::argument(
        "KEEPFILTERS",
        "it can only be used as a top level filter argument of CALCULATE and CALCULATETABLE or with a table argument of a function performing a table scan",
    ))
}

fn generateseries(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("GENERATESERIES", args, 2, 3)?;
    let start = ops::to_numeric(&i.scalar(env, arg("GENERATESERIES", args, 0)?)?)?;
    let end = ops::to_numeric(&i.scalar(env, arg("GENERATESERIES", args, 1)?)?)?;
    let step = match opt_arg(args, 2) {
        Some(e) => ops::to_numeric(&i.scalar(env, e)?)?,
        None => Value::Integer(1),
    };
    let (Some(s), Some(e), Some(st)) = (
        ops::to_f64(&start)?,
        ops::to_f64(&end)?,
        ops::to_f64(&step)?,
    ) else {
        return Err(DaxError::argument(
            "GENERATESERIES",
            "arguments cannot be blank",
        ));
    };
    if st <= 0.0 || !st.is_finite() {
        return Err(DaxError::argument(
            "GENERATESERIES",
            "the increment must be positive",
        ));
    }
    // A bound on the row count before allocating; the loop below stops at
    // the end itself.
    let bound = ((e - s) / st).floor() + 2.0;
    if bound > MAX_GENERATED_ROWS as f64 {
        return Err(DaxError::evaluation(
            "GENERATESERIES: the result is too large",
        ));
    }
    let bound = if bound.is_finite() && bound > 0.0 {
        bound as usize
    } else {
        0
    };
    i.charge_bytes(bound.saturating_mul(super::super::budget::estimate_row_bytes(1, &[])))?;
    // Whole numbers and fixed decimals add exactly. Doubles add the step
    // repeatedly, as Power BI does (ground truth `dax-functions`): the error
    // accumulates, so `GENERATESERIES(0, 0.3, 0.1)` stops at 0.2 and
    // `GENERATESERIES(0, 1, 0.05)` holds 0.15000000000000002, not 0.15.
    let exact = matches!(
        (&start, &step),
        (
            Value::Integer(_) | Value::Decimal(_),
            Value::Integer(_) | Value::Decimal(_)
        )
    );
    let mut rows = Vec::with_capacity(bound);
    let (mut current, mut double) = (start.clone(), s);
    while rows.len() < bound {
        if exact {
            match ops::to_f64(&current)? {
                Some(v) if v <= e => {}
                _ => break,
            }
            rows.push(vec![current.clone()]);
            current = ops::arith(crate::syntax::BinaryOp::Add, &current, &step)?;
        } else {
            if double > e {
                break;
            }
            rows.push(vec![Value::Double(double)]);
            double += st;
        }
    }
    tbl(
        i,
        VirtualTable::materialized(vec![VColumn::new("Value")], rows),
    )
}
