//! What a true/false filter of `CALCULATE` compares.
//!
//! `CALCULATE([Sales], Product[Price] < MAX(Limits[Price]))` filters the columns of which it
//! tests each value, here `Product[Price]`. An aggregation is worked out once, in the filter
//! context around the call, so it may read any table, and the columns it reads are not
//! filtered. This is what Power BI does; which functions it takes there was asked with the
//! filters of `tests/filter_answers.rs`.

use super::context::Env;
use super::error::Result;
use super::functions;
use super::interp::{Interp, Val};
use crate::syntax::{BinaryOp, Expr, ExprKind};

/// Stored columns as `(table, column)`.
pub(super) type Columns = Vec<(String, String)>;

/// Aggregations of a column, which Power BI takes in a true/false filter.
pub(super) const OF_COLUMN: &[&str] = &[
    "AVERAGE",
    "AVERAGEA",
    "COUNT",
    "COUNTA",
    "COUNTBLANK",
    "DISTINCTCOUNT",
    "DISTINCTCOUNTNOBLANK",
    "GEOMEAN",
    "HASONEFILTER",
    "HASONEVALUE",
    "ISCROSSFILTERED",
    "ISFILTERED",
    "MAX",
    "MAXA",
    "MEDIAN",
    "MIN",
    "MINA",
    "PERCENTILE.EXC",
    "PERCENTILE.INC",
    "PRODUCT",
    "SELECTEDVALUE",
    "STDEV.P",
    "STDEV.S",
    "SUM",
    "VAR.P",
    "VAR.S",
];

/// Iterators, which Power BI takes there over any table.
const OF_ROWS: &[&str] = &[
    "AVERAGEX",
    "CONCATENATEX",
    "COUNTAX",
    "COUNTX",
    "GEOMEANX",
    "MAXX",
    "MEDIANX",
    "MINX",
    "PERCENTILEX.EXC",
    "PERCENTILEX.INC",
    "PRODUCTX",
    "RANKX",
    "STDEVX.P",
    "STDEVX.S",
    "SUMX",
    "VARX.P",
    "VARX.S",
];

/// The parts of a condition.
pub(super) struct Compared<'e> {
    /// The columns it tests, which are the ones it filters.
    pub columns: Columns,
    /// Columns that already have a value, in the row of an iterator around the filter.
    pub of_outer_row: Columns,
    /// The parts that are the same for every row it tests.
    pub totals: Vec<Total<'e>>,
}

/// A part of a condition that is worked out once.
pub(super) struct Total<'e> {
    e: &'e Expr,
    is_table: bool,
}

impl Total<'_> {
    /// Whether `e` is this part (the same node, not one like it).
    pub(super) fn is(&self, e: &Expr) -> bool {
        std::ptr::eq(self.e, e)
    }

    /// Its value in `env`, the environment around the filter.
    pub(super) fn result(&self, i: &Interp<'_>, env: &Env) -> Result<Val> {
        if self.is_table {
            i.table(env, self.e).map(Val::Table)
        } else {
            i.scalar(env, self.e).map(Val::Scalar)
        }
    }
}

/// The parts of `condition`; `None` if it has one that Power BI refuses in a true/false filter,
/// or that is unknown.
pub(super) fn compared<'e>(i: &Interp<'_>, env: &Env, condition: &'e Expr) -> Option<Compared<'e>> {
    let mut walk = Walk {
        i,
        env,
        read: Compared {
            columns: Columns::new(),
            of_outer_row: Columns::new(),
            totals: Vec::new(),
        },
    };
    walk.value(condition)?;
    Some(walk.read)
}

/// Goes through a condition; each step gives `None` at a part that isn't allowed.
struct Walk<'a, 'e> {
    i: &'a Interp<'a>,
    env: &'a Env,
    read: Compared<'e>,
}

impl<'e> Walk<'_, 'e> {
    fn value(&mut self, e: &'e Expr) -> Option<()> {
        match &e.kind {
            ExprKind::Paren(inner) => self.value(inner),
            ExprKind::Unary { expr, .. } => self.value(expr),
            ExprKind::Binary { op, lhs, rhs } => {
                self.value(lhs)?;
                if *op == BinaryOp::In && self.is_listed(rhs) {
                    self.total(rhs, true)
                } else {
                    self.value(rhs)
                }
            }
            ExprKind::Tuple(parts) => self.values(parts),
            ExprKind::TableConstructor { rows } => rows.iter().try_for_each(|r| self.values(r)),
            ExprKind::ColumnRef { table, column } => self.column(table.as_deref(), column),
            ExprKind::Call { name, args, .. } => self.call(e, name, args),
            ExprKind::Var { .. } | ExprKind::TableRef { .. } => None,
            ExprKind::Number(_)
            | ExprKind::String(_)
            | ExprKind::DateTime(_)
            | ExprKind::Boolean(_)
            | ExprKind::VarRef(_)
            | ExprKind::Parameter(_)
            | ExprKind::Keyword(_)
            | ExprKind::Omitted => Some(()),
        }
    }

    fn values(&mut self, parts: &'e [Expr]) -> Option<()> {
        parts.iter().try_for_each(|e| self.value(e))
    }

    fn total(&mut self, e: &'e Expr, is_table: bool) -> Option<()> {
        self.read.totals.push(Total { e, is_table });
        Some(())
    }

    fn column(&mut self, table: Option<&str>, column: &str) -> Option<()> {
        let stored = table.and_then(|t| self.i.snapshot.table(t).ok());
        if !stored.is_some_and(|t| t.has_column(column))
            && !matches!(self.i.find_measure(table, column), Ok(None))
        {
            return None;
        }
        let resolved = self.i.resolve_column(self.env, table, column).ok();
        let columns = if self.i.frame_value(self.env, table, column).is_some() {
            &mut self.read.of_outer_row
        } else {
            resolved.as_ref()?;
            &mut self.read.columns
        };
        columns.extend(resolved.filter(|c| !columns.contains(c)));
        Some(())
    }

    fn call(&mut self, e: &'e Expr, name: &str, args: &'e [Expr]) -> Option<()> {
        if self.i.is_udf(name) {
            return None;
        }
        match (name, args) {
            ("MIN" | "MAX", [_, _]) => self.values(args),
            ("COUNTROWS" | "ISEMPTY", [table]) => {
                (self.is_listed(table)).then(|| self.total(e, false))?
            }
            ("CONTAINSROW", [table, values @ ..]) if self.is_listed(table) => {
                self.total(table, true)?;
                self.values(values)
            }
            (name, _) if OF_COLUMN.contains(&name) || OF_ROWS.contains(&name) => {
                self.total(e, false)
            }
            (name, args) if functions::takes_values(name) => self.values(args),
            _ => (self.is_listed(e)).then(|| self.total(e, false))?,
        }
    }

    /// Whether `e` is a table that Power BI takes outside an iterator.
    fn is_listed(&self, e: &Expr) -> bool {
        match &e.unparen().kind {
            ExprKind::TableRef { .. } => true,
            ExprKind::Call { name, .. } if self.i.is_udf(name) => false,
            ExprKind::Call { name, args, .. } => match name.as_str() {
                "ALL" | "ALLNOBLANKROW" | "ALLSELECTED" | "DISTINCT" | "VALUES" => args
                    .iter()
                    .all(|a| matches!(a.kind, ExprKind::ColumnRef { .. }) || self.is_listed(a)),
                "UNION" => args.iter().all(|a| self.is_listed(a)),
                "CALCULATETABLE" | "GENERATESERIES" | "TREATAS" => true,
                _ => false,
            },
            _ => false,
        }
    }
}
