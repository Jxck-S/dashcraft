//! Calling a function of a row (`each [Qty] > 1`) for every row of a table.
//!
//! The record that the function gets only holds the fields that it reads, and a condition of plain
//! comparisons is decided on the cells of a window of rows, without a record or a call. Both give
//! what calling the function with whole rows gives, and leave a packed table packed.

use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::Arc;

use super::args::catch;
use crate::ast::{BinaryOp, Intrinsic};
use crate::eval::interp::Interp;
use crate::eval::ir::{ListItemIr, NodeKind, NodeRef};
use crate::merror::MError;
use crate::value::column::WINDOW_ROWS;
use crate::value::{FunctionKind, FunctionValue, Keys, Lazy, RecordValue, TableValue, Value, ops};

/// Calls `f` for every row of `t` and gives the results to `each`, in order.
pub(super) fn for_each_row(
    it: &Interp,
    t: &TableValue,
    f: &FunctionValue,
    mut each: impl FnMut(Result<Value, MError>) -> Result<(), MError>,
) -> Result<(), MError> {
    let (keys, columns) = record_shape(t, f)?;
    for row in t.rows_of(keys, columns) {
        it.tick()?;
        each(it.call(f, &[Value::Record(row)]))?;
    }
    Ok(())
}

/// The rows of `t` for which `f` holds, ascending.
pub(super) fn matching_rows(
    it: &Interp,
    t: &TableValue,
    f: &FunctionValue,
) -> Result<Vec<usize>, MError> {
    let (keys, columns) = record_shape(t, f)?;
    let condition = condition_of(it, &keys, f);
    let mut windows: Vec<Vec<Lazy>> = columns.iter().map(|_| Vec::new()).collect();
    let mut keep = Vec::new();
    for rows in windows_of(t.row_count()) {
        for (&c, w) in columns.iter().zip(&mut windows) {
            if let Some(c) = t.columns().get(c) {
                c.window(rows.clone(), w);
            }
        }
        for (at, row) in rows.enumerate() {
            it.tick()?;
            let known = condition.as_ref().and_then(|c| c.holds(it, &windows, at));
            let holds = match known {
                Some(holds) => holds,
                None => {
                    let values = windows
                        .iter()
                        .map(|w| w.get(at).cloned().unwrap_or(Lazy::Value(Value::Null)))
                        .collect();
                    let record = Value::Record(RecordValue::new(keys.clone(), values));
                    super::table::condition_holds(it, f, record)?
                }
            };
            if holds {
                keep.push(row);
            }
        }
    }
    Ok(keep)
}

/// `0..rows` in ranges of at most [`WINDOW_ROWS`].
pub(super) fn windows_of(rows: usize) -> impl Iterator<Item = Range<usize>> {
    (0..rows)
        .step_by(WINDOW_ROWS)
        .map(move |start| start..start.saturating_add(WINDOW_ROWS).min(rows))
}

/// The fields of the records to call `f` with, and the columns they come from: the fields that `f`
/// reads, or all when that is not known.
fn record_shape(t: &TableValue, f: &FunctionValue) -> Result<(Arc<Keys>, Vec<usize>), MError> {
    let Some(read) = fields_read(f) else {
        return Ok((t.keys().clone(), (0..t.column_count()).collect()));
    };
    let columns: Vec<usize> = read.iter().filter_map(|n| t.column_index(n)).collect();
    let names = columns
        .iter()
        .filter_map(|&c| t.column_names().get(c).cloned())
        .collect();
    Ok((Arc::new(Keys::try_new(names)?), columns))
}

/// The fields that `f` reads from its argument; `None` when it may use the whole record.
fn fields_read(f: &FunctionValue) -> Option<BTreeSet<Arc<str>>> {
    let FunctionKind::Closure { def, .. } = &*f.0 else {
        return None;
    };
    let [param] = def.params.as_slice() else {
        return None;
    };
    let mut fields = BTreeSet::new();
    collect_fields(&def.body, &param.name, &mut fields).then_some(fields)
}

/// Whether a field is taken from the row (`[a]` or `r[a]` in a function of `r`).
fn is_row(target: Option<&NodeRef>, param: &str) -> bool {
    match target.map(|n| &n.kind) {
        None => param == "_",
        Some(NodeKind::Ident { name, .. }) => &**name == param,
        Some(_) => false,
    }
}

/// Adds the fields that `node` reads from `param` to `out`; false when it uses `param` in another
/// way, or in a kind of expression that is not looked into.
fn collect_fields(node: &NodeRef, param: &str, out: &mut BTreeSet<Arc<str>>) -> bool {
    match &node.kind {
        NodeKind::Const(_) => true,
        NodeKind::Ident { name, .. } => &**name != param,
        NodeKind::Field { target, field, .. } => {
            if is_row(target.as_ref(), param) {
                out.insert(field.clone());
                return true;
            }
            target
                .as_ref()
                .is_none_or(|t| collect_fields(t, param, out))
        }
        NodeKind::If(a, b, c) => [a, b, c].into_iter().all(|n| collect_fields(n, param, out)),
        NodeKind::Binary(_, a, b) => [a, b].into_iter().all(|n| collect_fields(n, param, out)),
        NodeKind::Unary(_, a) | NodeKind::As(a, _) | NodeKind::Is(a, _) => {
            collect_fields(a, param, out)
        }
        NodeKind::Invoke(f, args) => {
            collect_fields(f, param, out) && args.iter().all(|n| collect_fields(n, param, out))
        }
        NodeKind::List(items) => items.iter().all(|i| match i {
            ListItemIr::Single(n) => collect_fields(n, param, out),
            ListItemIr::Range(a, b) => {
                collect_fields(a, param, out) && collect_fields(b, param, out)
            }
        }),
        _ => false,
    }
}

/// A condition of comparisons between fields and fixed values, which is decided on the cells
/// without calling the function.
enum Condition {
    Both(Box<Condition>, Box<Condition>),
    Either(Box<Condition>, Box<Condition>),
    Compare(BinaryOp, Side, Side),
}

/// One side of a comparison.
enum Side {
    Field(usize),
    Fixed(Value),
}

impl Condition {
    /// Whether the condition holds for the row at `at`; `None` when the function has to decide
    /// (a cell that is an error, values that do not compare).
    fn holds(&self, it: &Interp, cells: &[Vec<Lazy>], at: usize) -> Option<bool> {
        match self {
            Condition::Both(a, b) => Some(a.holds(it, cells, at)? && b.holds(it, cells, at)?),
            Condition::Either(a, b) => Some(a.holds(it, cells, at)? || b.holds(it, cells, at)?),
            Condition::Compare(op, a, b) => {
                let (a, b) = (a.value(cells, at)?, b.value(cells, at)?);
                match op {
                    BinaryOp::Equal => ops::equals(it, a, b, 0).ok(),
                    BinaryOp::NotEqual => ops::equals(it, a, b, 0).ok().map(|same| !same),
                    _ => ops::relational(*op, a, b).ok()?.as_logical(),
                }
            }
        }
    }
}

impl Side {
    fn value<'a>(&'a self, cells: &'a [Vec<Lazy>], at: usize) -> Option<&'a Value> {
        match self {
            Side::Fixed(v) => Some(v),
            Side::Field(i) => match cells.get(*i)?.get(at)? {
                Lazy::Value(v) => Some(v),
                _ => None,
            },
        }
    }
}

/// The condition that `f` consists of, if it is a plain one.
fn condition_of(it: &Interp, keys: &Keys, f: &FunctionValue) -> Option<Condition> {
    let FunctionKind::Closure { def, .. } = &*f.0 else {
        return None;
    };
    let [param] = def.params.as_slice() else {
        return None;
    };
    if def.ret.is_some() || param.ty.is_some() {
        return None;
    }
    condition_node(it, keys, f, &def.body, &param.name)
}

/// [`condition_of`] of a part of the body.
fn condition_node(
    it: &Interp,
    keys: &Keys,
    f: &FunctionValue,
    node: &NodeRef,
    param: &str,
) -> Option<Condition> {
    let NodeKind::Binary(op, a, b) = &node.kind else {
        return None;
    };
    let inner = |n| condition_node(it, keys, f, n, param).map(Box::new);
    let side = |n| side_of(it, keys, f, n, param);
    Some(match op {
        BinaryOp::And => Condition::Both(inner(a)?, inner(b)?),
        BinaryOp::Or => Condition::Either(inner(a)?, inner(b)?),
        BinaryOp::Equal
        | BinaryOp::NotEqual
        | BinaryOp::LessThan
        | BinaryOp::LessThanOrEqual
        | BinaryOp::GreaterThan
        | BinaryOp::GreaterThanOrEqual => Condition::Compare(*op, side(a)?, side(b)?),
        _ => return None,
    })
}

/// A field of the row, or a value that is the same for every row.
fn side_of(
    it: &Interp,
    keys: &Keys,
    f: &FunctionValue,
    node: &NodeRef,
    param: &str,
) -> Option<Side> {
    if let NodeKind::Field { target, field, .. } = &node.kind
        && is_row(target.as_ref(), param)
    {
        return keys.position(field).map(Side::Field);
    }
    let FunctionKind::Closure { env, .. } = &*f.0 else {
        return None;
    };
    if !is_fixed(node, param) {
        return None;
    }
    match catch(it.eval(node, env)) {
        Ok(Lazy::Value(v)) => Some(Side::Fixed(v)),
        _ => None,
    }
}

/// Whether `node` gives the same value for every row, without side effects or a function call that
/// could fail or depend on time.
fn is_fixed(node: &NodeRef, param: &str) -> bool {
    match &node.kind {
        NodeKind::Const(_) => true,
        NodeKind::Ident { name, .. } => &**name != param,
        NodeKind::Unary(_, a) => is_fixed(a, param),
        NodeKind::Binary(_, a, b) => is_fixed(a, param) && is_fixed(b, param),
        NodeKind::Invoke(f, args) => {
            matches!(
                f.kind,
                NodeKind::Intrinsic(
                    Intrinsic::Date
                        | Intrinsic::DateTime
                        | Intrinsic::DateTimeZone
                        | Intrinsic::Duration
                        | Intrinsic::Time
                )
            ) && args.iter().all(|a| is_fixed(a, param))
        }
        _ => false,
    }
}
