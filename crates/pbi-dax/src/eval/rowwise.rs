//! Iterators whose row expression starts a new filter context for every row, such as
//! `SUMX(Sales, CALCULATE(SUM(Sales[Amount]), Sales[Kind] = "x"))` or `SUMX(Sales, [Total])`.
//!
//! The general path filters the whole model to each row in turn, so its work grows with
//! the square of the rows. Inside such a context the iterated table shows exactly the
//! current row, minus what the `CALCULATE` conditions on its own columns hide, so an
//! aggregation of a column of that table is the row's own value. [`rewrite`] turns the
//! expression into one that reads the row, which the columnar scan can evaluate:
//! `SUMX(CALCULATETABLE(Sales, KEEPFILTERS(Sales[Kind] = "x")), Sales[Amount])`.
//!
//! It gives up (`None`) on anything else: another table, an outer row context, filters
//! that are not conditions on columns of the iterated table, calculation groups.

use pbi_model::DataType;
use pbi_model::names::{name_key, names_eq};

use super::context::Env;
use super::interp::Interp;
use crate::syntax::{BinaryOp, Expr, ExprKind, Number, Span, UnaryOp};

/// Deepest expression (measures included) that is rewritten.
const MAX_DEPTH: usize = 32;

/// The table and row expression to iterate instead, with the same result.
pub(crate) fn rewrite(
    i: &Interp<'_>,
    env: &Env,
    table: &Expr,
    body: &Expr,
) -> Option<(Expr, Expr)> {
    if !i.fast_paths || !env.rows.is_empty() || env.filter.has_relationship_overrides() {
        return None;
    }
    let ExprKind::TableRef { name } = &table.unparen().kind else {
        return None;
    };
    if i.query_tables.contains_key(&name_key(name)) || i.calc_groups_may_apply(&env.filter, []) {
        return None;
    }
    let data = i.snapshot.table(name).ok()?;
    if i.snapshot.graph().has_blank_row(data.name()) {
        return None;
    }
    let row = Row {
        i,
        table: data.name(),
        span: body.span,
    };
    let mut starts_context = false;
    let value = row.of_row(body, &mut starts_context, 0)?;
    if !starts_context {
        return None;
    }
    // Conditions around the whole expression filter the table once, by its columns' values.
    if let ExprKind::Call { name, args, .. } = &value.kind
        && name == "IF"
        && let [condition, inner] = args.as_slice()
        && row.is_condition(condition)
    {
        let keep = row.call("KEEPFILTERS", vec![condition.clone()]);
        return Some((
            row.call("CALCULATETABLE", vec![table.clone(), keep]),
            inner.clone(),
        ));
    }
    Some((table.clone(), value))
}

/// The current row of the iterated table.
struct Row<'a, 'i> {
    i: &'a Interp<'i>,
    table: &'a str,
    span: Span,
}

impl Row<'_, '_> {
    fn expr(&self, kind: ExprKind) -> Expr {
        Expr::new(kind, self.span)
    }

    fn call(&self, name: &str, args: Vec<Expr>) -> Expr {
        self.expr(ExprKind::Call {
            name: name.to_owned(),
            raw_name: name.to_owned(),
            args,
        })
    }

    fn own_column(&self, e: &Expr) -> Option<&pbi_model::Column> {
        let ExprKind::ColumnRef {
            table: Some(table),
            column,
        } = &e.unparen().kind
        else {
            return None;
        };
        if !names_eq(table, self.table) {
            return None;
        }
        self.i.model.column(self.table, column)
    }

    /// `e` in the row context of the iterated table.
    fn of_row(&self, e: &Expr, starts_context: &mut bool, depth: usize) -> Option<Expr> {
        if depth > MAX_DEPTH {
            return None;
        }
        let e = e.unparen();
        match &e.kind {
            ExprKind::Number(_) => Some(e.clone()),
            ExprKind::ColumnRef { table, column } => {
                if self.own_column(e).is_some() {
                    return Some(e.clone());
                }
                if table.is_none() && self.names_a_column(column) {
                    return None;
                }
                *starts_context = true;
                self.of_context(e, false, depth + 1)
            }
            ExprKind::Call { name, .. } if name == "CALCULATE" => {
                *starts_context = true;
                self.of_context(e, false, depth + 1)
            }
            ExprKind::Unary { op, expr } if *op != UnaryOp::Not => {
                let expr = self.of_row(expr, starts_context, depth + 1)?;
                Some(self.expr(ExprKind::Unary {
                    op: *op,
                    expr: Box::new(expr),
                }))
            }
            ExprKind::Binary { op, lhs, rhs } if is_arithmetic(*op) => {
                let lhs = self.of_row(lhs, starts_context, depth + 1)?;
                let rhs = self.of_row(rhs, starts_context, depth + 1)?;
                Some(self.binary(*op, lhs, rhs))
            }
            _ => None,
        }
    }

    fn binary(&self, op: BinaryOp, lhs: Expr, rhs: Expr) -> Expr {
        self.expr(ExprKind::Binary {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        })
    }

    fn names_a_column(&self, name: &str) -> bool {
        self.i
            .model
            .tables
            .iter()
            .any(|t| t.columns.iter().any(|c| names_eq(&c.name, name)))
    }

    /// `e` in the filter context that holds only the current row, as an expression of that row.
    /// `filtered`: conditions apply already.
    fn of_context(&self, e: &Expr, filtered: bool, depth: usize) -> Option<Expr> {
        if depth > MAX_DEPTH {
            return None;
        }
        let e = e.unparen();
        let next = depth + 1;
        match &e.kind {
            ExprKind::Number(_) => Some(e.clone()),
            ExprKind::ColumnRef { table, column } => {
                let m = self.i.find_measure(table.as_deref(), column).ok()??;
                if self.i.measure_on_stack(&m.name) {
                    return None;
                }
                self.of_context(&m.expr, filtered, next)
            }
            ExprKind::Unary { op, expr } if *op != UnaryOp::Not => {
                let expr = self.of_context(expr, filtered, next)?;
                Some(self.expr(ExprKind::Unary {
                    op: *op,
                    expr: Box::new(expr),
                }))
            }
            ExprKind::Binary { op, lhs, rhs } if is_arithmetic(*op) => {
                let lhs = self.of_context(lhs, filtered, next)?;
                let rhs = self.of_context(rhs, filtered, next)?;
                Some(self.binary(*op, lhs, rhs))
            }
            ExprKind::Call { name, args, .. } if !self.i.is_udf(name) => {
                match (name.as_str(), args.as_slice()) {
                    ("SUM", [column]) => {
                        let c = self.own_column(column)?;
                        matches!(
                            c.data_type,
                            DataType::Int64 | DataType::Double | DataType::Decimal
                        )
                        .then(|| column.unparen().clone())
                    }
                    ("COUNTROWS", [table]) => match &table.unparen().kind {
                        ExprKind::TableRef { name } if names_eq(name, self.table) => {
                            Some(self.expr(ExprKind::Number(Number::Integer(1))))
                        }
                        _ => None,
                    },
                    ("CALCULATE", [value]) => self.of_context(value, filtered, next),
                    // A second condition on the same column would replace the first.
                    ("CALCULATE", [value, conditions @ ..])
                        if !filtered && self.blank_without_row(value, next) =>
                    {
                        let value = self.of_context(value, true, next)?;
                        let mut all: Option<Expr> = None;
                        for c in conditions {
                            let c = match c.unparen().as_call() {
                                Some(("KEEPFILTERS", [inner])) => inner,
                                _ => c,
                            };
                            if !self.is_condition(c) {
                                return None;
                            }
                            all = Some(match all {
                                Some(before) => self.binary(BinaryOp::And, before, c.clone()),
                                None => c.clone(),
                            });
                        }
                        Some(self.call("IF", vec![all?, value]))
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Whether `e` is BLANK when the conditions hide the current row, as the rewritten
    /// expression then gives BLANK: `CALCULATE(1, Fact[Kind] = "x")` is 1 for every row.
    fn blank_without_row(&self, e: &Expr, depth: usize) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        let blank = |e: &Expr| self.blank_without_row(e, depth + 1);
        match &e.unparen().kind {
            ExprKind::ColumnRef { table, column } => {
                matches!(self.i.find_measure(table.as_deref(), column), Ok(Some(m)) if blank(&m.expr))
            }
            ExprKind::Unary { op, expr } => *op != UnaryOp::Not && blank(expr),
            ExprKind::Binary { op, lhs, rhs } => match op {
                BinaryOp::Mul => blank(lhs) || blank(rhs),
                BinaryOp::Div => blank(lhs),
                BinaryOp::Add | BinaryOp::Sub => blank(lhs) && blank(rhs),
                _ => false,
            },
            ExprKind::Call { name, args, .. } if !self.i.is_udf(name) => {
                match (name.as_str(), args.as_slice()) {
                    ("SUM" | "COUNTROWS", [_]) => true,
                    ("CALCULATE", [value, ..]) => blank(value),
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// A true/false expression of columns of the iterated table and constants.
    fn is_condition(&self, e: &Expr) -> bool {
        let e = e.unparen();
        match &e.kind {
            ExprKind::Binary { op, lhs, rhs } => match op {
                BinaryOp::And | BinaryOp::Or => self.is_condition(lhs) && self.is_condition(rhs),
                op if op.is_comparison() => self.is_operand(lhs) && self.is_operand(rhs),
                _ => false,
            },
            ExprKind::Unary {
                op: UnaryOp::Not,
                expr,
            } => self.is_condition(expr),
            ExprKind::Call { name, args, .. } if name == "NOT" && !self.i.is_udf(name) => {
                args.len() == 1 && args.iter().all(|a| self.is_condition(a))
            }
            _ => false,
        }
    }

    fn is_operand(&self, e: &Expr) -> bool {
        match &e.unparen().kind {
            ExprKind::Number(_)
            | ExprKind::String(_)
            | ExprKind::DateTime(_)
            | ExprKind::Boolean(_) => true,
            ExprKind::TableConstructor { rows } => {
                rows.iter().flatten().all(|c| self.is_operand(c))
            }
            _ => self.own_column(e).is_some(),
        }
    }
}

fn is_arithmetic(op: BinaryOp) -> bool {
    matches!(
        op,
        BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div
    )
}
