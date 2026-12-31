//! Static types: the data type a DAX expression returns, from the model
//! alone, without data. Power BI Desktop types a new calculated column or
//! calculated table from its formula; [`static_scalar_type`] and
//! [`static_table_columns`] do the same where the values cannot decide
//! (no rows loaded, or every value blank).
//!
//! The rules follow the evaluator and Analysis Services:
//!
//! - Literals: `1` is an integer, `1.5` a double, `"a"` text, `TRUE` a
//!   boolean, `dt"…"` a date. Columns have their model data type (an
//!   `automatic` calculated column is typed from its own formula),
//!   measures the type of their expression, variables the type of their
//!   value.
//! - `+` and `-`: integer with integer is an integer, with currency
//!   (decimal) a currency, with a double a double; a date stays a date
//!   (a number minus a date is a double). `*`: integer × integer is an
//!   integer, currency × integer or double a currency, currency × currency
//!   a double. `/` and `^` return a double, except a currency divided by a
//!   number, which stays a currency (`1 / CURRENCY(3)` is 0.333…). A boolean
//!   operand counts as an integer, BLANK as zero.
//! - `&` returns text; comparisons, `&&`, `||`, `NOT` and `IN` a boolean.
//! - Functions return their catalog type ([`crate::service::catalog`]),
//!   except where it depends on the arguments: `IF`, `SWITCH`, `COALESCE`,
//!   `IFERROR` and `DIVIDE` return the common type of their results (an
//!   integer with a currency is a currency, a number with a double a
//!   double; another mix has no type); `SUM`, `SUMX`, `MIN`, `MAX`, `MINX`,
//!   `MAXX`, `CALCULATE`, `RELATED`, `LOOKUPVALUE`, `SELECTEDVALUE` and the
//!   time-intelligence totals return their argument's type; `ROUND`,
//!   `ROUNDUP`, `ROUNDDOWN`, `TRUNC`, `MROUND` and `FLOOR` return a double
//!   (a currency for a currency); `AVERAGE` and `AVERAGEX` a double
//!   (a currency for a currency); `INT` an integer; `CONVERT` the type it names.
//! - Tables: the columns of a table reference, `FILTER`, `VALUES`,
//!   `DISTINCT`, `ALL`, `ADDCOLUMNS`, `SELECTCOLUMNS`, `SUMMARIZE`,
//!   `SUMMARIZECOLUMNS`, `GROUPBY`, `ROW`, `UNION`, `CROSSJOIN`,
//!   `GENERATE`, `CALENDAR`, `GENERATESERIES`, `DATATABLE`, table
//!   constructors and the date-table functions, in order.
//!
//! Anything else (an unknown name or function, a user-defined function,
//! a mix of types, a circular reference) has no static type: `None`, never
//! a guess.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use pbi_model::names::names_eq;
use pbi_model::{ColumnKind, DataType, Model, TableKind};

use crate::eval::on_eval_thread;
use crate::eval::returns_table;
use crate::service::catalog::{self, ReturnType};
use crate::syntax::{BinaryOp, Expr, ExprKind, Number, UnaryOp, parse_expression};

/// Nesting limit of the inference (expressions, measures, columns and
/// tables it follows): deeper is untyped.
const MAX_DEPTH: usize = 512;

/// A column of a calculated table, typed from the table's expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaticColumn {
    /// The model table the column comes from (`Products` for
    /// `VALUES(Products[Category])`); `None` for a column the expression
    /// adds by name.
    pub table: Option<String>,
    pub name: String,
    /// `None` when the column's type cannot be inferred.
    pub data_type: Option<DataType>,
}

/// The data type DAX `expression` returns, from the model alone. With
/// `table`, the expression is a calculated column of that table (its row
/// context); without, a measure-like expression. `None` when the
/// expression does not parse or its type cannot be inferred (see the
/// module documentation).
#[must_use]
pub fn static_scalar_type(
    model: &Model,
    table: Option<&str>,
    expression: &str,
) -> Option<DataType> {
    let expr = parse_expression(expression).ok()?;
    on_eval_thread(|| {
        let mut checker = Checker::new(model);
        let mut scope = Scope::default();
        if let Some(t) = table.and_then(|t| model.table(t)) {
            scope.home = Some(t.name.clone());
            if let Some(frame) = checker.model_shape(&t.name) {
                scope.frames.push(frame);
            }
        }
        Ok(checker.scalar(&expr, &mut scope).and_then(Ty::data_type))
    })
    .ok()
    .flatten()
}

/// The columns, in order, of the table DAX `expression` returns, typed from
/// the model alone. `None` when the expression does not parse or does not
/// return a table whose columns are known (see the module documentation).
#[must_use]
pub fn static_table_columns(model: &Model, expression: &str) -> Option<Vec<StaticColumn>> {
    let expr = parse_expression(expression).ok()?;
    on_eval_thread(|| {
        let mut checker = Checker::new(model);
        let Some(shape) = checker.table(&expr, &mut Scope::default()) else {
            return Ok(None);
        };
        let columns = shape
            .iter()
            .map(|c| StaticColumn {
                table: c.table.clone(),
                name: c.name.clone(),
                data_type: checker.col_type(c).and_then(Ty::data_type),
            })
            .collect();
        Ok(Some(columns))
    })
    .ok()
    .flatten()
}

/// A static type; `Option<Ty>` is `None` when unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ty {
    /// `BLANK()`: no type of its own, joins any other.
    Blank,
    Bool,
    Int,
    /// Currency (fixed decimal).
    Dec,
    Real,
    Date,
    Str,
}

type T = Option<Ty>;

impl Ty {
    fn of(data_type: &DataType) -> T {
        match data_type {
            DataType::String => Some(Ty::Str),
            DataType::Int64 => Some(Ty::Int),
            DataType::Double => Some(Ty::Real),
            DataType::Decimal => Some(Ty::Dec),
            DataType::DateTime => Some(Ty::Date),
            DataType::Boolean => Some(Ty::Bool),
            _ => None,
        }
    }

    fn data_type(self) -> Option<DataType> {
        Some(match self {
            Ty::Blank => return None,
            Ty::Bool => DataType::Boolean,
            Ty::Int => DataType::Int64,
            Ty::Dec => DataType::Decimal,
            Ty::Real => DataType::Double,
            Ty::Date => DataType::DateTime,
            Ty::Str => DataType::String,
        })
    }
}

/// The common type of two results (`IF` branches, `UNION` columns).
fn common(a: T, b: T) -> T {
    use Ty::{Blank, Dec, Int, Real};
    match (a?, b?) {
        (Blank, x) | (x, Blank) => Some(x),
        (x, y) if x == y => Some(x),
        (Int, Dec) | (Dec, Int) => Some(Dec),
        (Int | Dec, Real) | (Real, Int | Dec) => Some(Real),
        _ => None,
    }
}

/// An arithmetic operand: a boolean counts as an integer; text is
/// converted at run time, so its result has no static type.
fn operand(t: Ty) -> T {
    match t {
        Ty::Bool => Some(Ty::Int),
        Ty::Str => None,
        other => Some(other),
    }
}

/// The BLANK of `+`/`-` counts as a zero of the other side's type.
fn zero_like(t: Ty) -> Ty {
    match t {
        Ty::Dec | Ty::Real => t,
        _ => Ty::Int,
    }
}

fn arithmetic(op: BinaryOp, l: Ty, r: Ty) -> T {
    use Ty::{Blank, Date, Dec, Int, Real};
    let (l, r) = (operand(l)?, operand(r)?);
    Some(match op {
        BinaryOp::Add | BinaryOp::Sub => {
            let (l, r) = match (l, r) {
                (Blank, Blank) => return Some(Blank),
                (Blank, x) => (zero_like(x), x),
                (x, Blank) => (x, zero_like(x)),
                pair => pair,
            };
            match (l, r) {
                (Date, _) => Date,
                (_, Date) if op == BinaryOp::Add => Date,
                (_, Date) => Real,
                (Real, _) | (_, Real) => Real,
                (Dec, _) | (_, Dec) => Dec,
                _ => Int,
            }
        }
        BinaryOp::Mul => match (l, r) {
            (Blank, _) | (_, Blank) => Blank,
            (Int, Int) => Int,
            (Int | Real, Dec) | (Dec, Int | Real) => Dec,
            _ => Real,
        },
        BinaryOp::Div => match (l, r) {
            (Blank, _) => Blank,
            (Dec, Int | Real) => Dec,
            _ => Real,
        },
        BinaryOp::Pow => match (l, r) {
            (Blank, Blank) => Blank,
            _ => Real,
        },
        _ => return None,
    })
}

/// Where a column's type comes from.
#[derive(Debug, Clone)]
enum ColTy {
    Known(T),
    /// The model column `table[name]` of the [`Col`], looked up when needed
    /// (it may be a calculated column typed from its own formula).
    Model,
}

/// A column of a table expression's result.
#[derive(Debug, Clone)]
struct Col {
    table: Option<String>,
    name: String,
    ty: ColTy,
}

impl Col {
    fn known(name: impl Into<String>, ty: T) -> Self {
        Self {
            table: None,
            name: name.into(),
            ty: ColTy::Known(ty),
        }
    }
}

type Shape = Rc<Vec<Col>>;

/// What an expression or variable is.
#[derive(Debug, Clone)]
enum Bound {
    Scalar(T),
    Table(Option<Shape>),
}

/// Names in scope at an expression.
#[derive(Debug, Default)]
struct Scope {
    /// The table of the calculated column or measure being typed.
    home: Option<String>,
    vars: Vec<(String, Bound)>,
    /// Row contexts, innermost last.
    frames: Vec<Shape>,
    /// The table `CURRENTGROUP()` returns inside `GROUPBY`.
    group: Option<Shape>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Key {
    Measure(String, String),
    Column(String, String),
    Table(String),
}

struct Checker<'m> {
    model: &'m Model,
    depth: usize,
    types: HashMap<Key, T>,
    shapes: HashMap<Key, Option<Shape>>,
    visiting: HashSet<Key>,
}

impl<'m> Checker<'m> {
    fn new(model: &'m Model) -> Self {
        Self {
            model,
            depth: 0,
            types: HashMap::new(),
            shapes: HashMap::new(),
            visiting: HashSet::new(),
        }
    }

    // ---- expressions -------------------------------------------------------

    fn value(&mut self, e: &Expr, s: &mut Scope) -> Bound {
        if self.depth >= MAX_DEPTH {
            return Bound::Scalar(None);
        }
        self.depth += 1;
        let bound = self.value_inner(e, s);
        self.depth -= 1;
        bound
    }

    fn value_inner(&mut self, e: &Expr, s: &mut Scope) -> Bound {
        let scalar = Bound::Scalar;
        match &e.kind {
            ExprKind::Paren(inner) => self.value(inner, s),
            ExprKind::Number(Number::Integer(_)) => scalar(Some(Ty::Int)),
            ExprKind::Number(Number::Decimal(_)) => scalar(Some(Ty::Real)),
            ExprKind::String(_) => scalar(Some(Ty::Str)),
            ExprKind::DateTime(_) => scalar(Some(Ty::Date)),
            ExprKind::Boolean(_) => scalar(Some(Ty::Bool)),
            ExprKind::TableRef { name } => Bound::Table(self.model_shape(name)),
            ExprKind::ColumnRef { table, column } => {
                scalar(self.column_ref(table.as_deref(), column, s))
            }
            ExprKind::VarRef(name) => s
                .vars
                .iter()
                .rev()
                .find(|(n, _)| names_eq(n, name))
                .map_or(Bound::Scalar(None), |(_, b)| b.clone()),
            ExprKind::Var { bindings, body } => {
                let mark = s.vars.len();
                for b in bindings {
                    let bound = self.value(&b.expr, s);
                    s.vars.push((b.name.clone(), bound));
                }
                let out = self.value(body, s);
                s.vars.truncate(mark);
                out
            }
            ExprKind::Unary { op, expr } => scalar(match op {
                UnaryOp::Not => Some(Ty::Bool),
                UnaryOp::Plus | UnaryOp::Minus => self.scalar(expr, s).and_then(operand),
            }),
            ExprKind::Binary { op, lhs, rhs } => scalar(match op {
                BinaryOp::Concat => Some(Ty::Str),
                BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Pow => {
                    let l = self.scalar(lhs, s);
                    let r = self.scalar(rhs, s);
                    l.zip(r).and_then(|(l, r)| arithmetic(*op, l, r))
                }
                _ => Some(Ty::Bool),
            }),
            ExprKind::TableConstructor { rows } => Bound::Table(self.constructor(rows, s)),
            ExprKind::Call { name, args, .. } => self.call(name, args, s),
            ExprKind::Parameter(_)
            | ExprKind::Keyword(_)
            | ExprKind::Tuple(_)
            | ExprKind::Omitted => scalar(None),
        }
    }

    /// The scalar type of `e`; a one-column table counts as its value.
    fn scalar(&mut self, e: &Expr, s: &mut Scope) -> T {
        match self.value(e, s) {
            Bound::Scalar(t) => t,
            Bound::Table(Some(shape)) if shape.len() == 1 => {
                let col = shape.first()?.clone();
                self.col_type(&col)
            }
            Bound::Table(_) => None,
        }
    }

    fn table(&mut self, e: &Expr, s: &mut Scope) -> Option<Shape> {
        match self.value(e, s) {
            Bound::Table(shape) => shape,
            Bound::Scalar(_) => None,
        }
    }

    fn arg(&mut self, args: &[Expr], i: usize, s: &mut Scope) -> T {
        let e = args.get(i)?;
        self.scalar(e, s)
    }

    /// `args[i]`, or BLANK when it is absent.
    fn arg_or_blank(&mut self, args: &[Expr], i: usize, s: &mut Scope) -> T {
        match args.get(i) {
            Some(e) => self.scalar(e, s),
            None => Some(Ty::Blank),
        }
    }

    fn with_frame<R>(
        &mut self,
        s: &mut Scope,
        frame: Shape,
        f: impl FnOnce(&mut Self, &mut Scope) -> R,
    ) -> R {
        s.frames.push(frame);
        let out = f(self, s);
        s.frames.pop();
        out
    }

    /// The type of `expression` (`args[1]`) in the row context of the table
    /// `args[0]`, as an iterator (`SUMX`, `MAXX`) evaluates it.
    fn iterated(&mut self, args: &[Expr], s: &mut Scope) -> T {
        let frame = self.table(args.first()?, s)?;
        let e = args.get(1)?;
        self.with_frame(s, frame, |c, s| c.scalar(e, s))
    }

    // ---- names -------------------------------------------------------------

    /// `table[column]`, or a bare `[column]`, as the evaluator resolves it:
    /// a bare name is a measure first, then a column of a row context, of
    /// the home table, or of the one table that has it.
    fn column_ref(&mut self, table: Option<&str>, column: &str, s: &Scope) -> T {
        let model = self.model;
        match table {
            Some(table) => {
                let in_frame = s.frames.iter().rev().find_map(|f| {
                    f.iter().find(|c| {
                        c.table.as_deref().is_some_and(|t| names_eq(t, table))
                            && names_eq(&c.name, column)
                    })
                });
                if let Some(col) = in_frame.cloned() {
                    return self.col_type(&col);
                }
                let t = model.table(table)?;
                if let Some(c) = t.column(column) {
                    return self.model_column_type(&t.name, &c.name);
                }
                let m = t.measure(column)?;
                self.measure_type(&t.name, &m.name)
            }
            None => {
                if let Some((t, m)) = model.find_measure(column) {
                    return self.measure_type(&t.name, &m.name);
                }
                let in_frame = s
                    .frames
                    .iter()
                    .rev()
                    .find_map(|f| f.iter().find(|c| names_eq(&c.name, column)));
                if let Some(col) = in_frame.cloned() {
                    return self.col_type(&col);
                }
                if let Some(t) = s.home.as_deref().and_then(|h| model.table(h))
                    && let Some(c) = t.column(column)
                {
                    return self.model_column_type(&t.name, &c.name);
                }
                let mut owners = model.tables.iter().filter(|t| t.column(column).is_some());
                let t = owners.next()?;
                if owners.next().is_some() {
                    return None;
                }
                let c = t.column(column)?;
                self.model_column_type(&t.name, &c.name)
            }
        }
    }

    fn col_type(&mut self, col: &Col) -> T {
        match &col.ty {
            ColTy::Known(t) => *t,
            ColTy::Model => {
                let table = col.table.as_deref()?;
                self.model_column_type(table, &col.name)
            }
        }
    }

    /// The type of a model column: its data type, or for an `automatic`
    /// calculated column, from its formula.
    fn model_column_type(&mut self, table: &str, column: &str) -> T {
        let model = self.model;
        let t = model.table(table)?;
        let c = t.column(column)?;
        if let Some(ty) = Ty::of(&c.data_type) {
            return Some(ty);
        }
        if c.data_type != DataType::Automatic {
            return None;
        }
        let key = Key::Column(t.name.clone(), c.name.clone());
        match &c.kind {
            ColumnKind::Calculated { expression } => self.guarded(key, |this| {
                let expr = parse_expression(expression).ok()?;
                let mut scope = Scope {
                    home: Some(t.name.clone()),
                    ..Scope::default()
                };
                if let Some(frame) = this.model_shape(&t.name) {
                    scope.frames.push(frame);
                }
                this.scalar(&expr, &mut scope)
            }),
            ColumnKind::CalculatedTableColumn { .. } if t.kind() == TableKind::CalculatedTable => {
                self.guarded(key, |this| {
                    let shape = this.calculated_table_shape(&t.name)?;
                    let col = shape.iter().find(|x| names_eq(&x.name, &c.name))?.clone();
                    this.col_type(&col)
                })
            }
            _ => None,
        }
    }

    fn measure_type(&mut self, table: &str, name: &str) -> T {
        let model = self.model;
        let m = model.measure(table, name)?;
        self.guarded(Key::Measure(table.to_owned(), m.name.clone()), |this| {
            let expr = parse_expression(&m.expression).ok()?;
            let mut scope = Scope {
                home: Some(table.to_owned()),
                ..Scope::default()
            };
            this.scalar(&expr, &mut scope)
        })
    }

    /// Runs `f` once per `key` (memoised); `None` for a key already being
    /// typed (a circular reference) or past the nesting limit.
    fn guarded(&mut self, key: Key, f: impl FnOnce(&mut Self) -> T) -> T {
        if let Some(t) = self.types.get(&key) {
            return *t;
        }
        if self.depth >= MAX_DEPTH || !self.visiting.insert(key.clone()) {
            return None;
        }
        self.depth += 1;
        let t = f(self);
        self.depth -= 1;
        self.visiting.remove(&key);
        self.types.insert(key, t);
        t
    }

    // ---- tables ------------------------------------------------------------

    /// The columns of model table `name` (its row-number column excluded).
    fn model_shape(&mut self, name: &str) -> Option<Shape> {
        let t = self.model.table(name)?;
        if t.kind() == TableKind::CalculatedTable
            && t.columns
                .iter()
                .all(|c| matches!(c.kind, ColumnKind::RowNumber))
        {
            return self.calculated_table_shape(&t.name);
        }
        Some(Rc::new(
            t.columns
                .iter()
                .filter(|c| !matches!(c.kind, ColumnKind::RowNumber))
                .map(|c| Col {
                    table: Some(t.name.clone()),
                    name: c.name.clone(),
                    ty: ColTy::Model,
                })
                .collect(),
        ))
    }

    /// The columns of the calculated table `name`, from its expression.
    fn calculated_table_shape(&mut self, name: &str) -> Option<Shape> {
        let model = self.model;
        let t = model.table(name)?;
        let key = Key::Table(t.name.clone());
        if let Some(shape) = self.shapes.get(&key) {
            return shape.clone();
        }
        if self.depth >= MAX_DEPTH || !self.visiting.insert(key.clone()) {
            return None;
        }
        let shape = parse_expression(t.calculated_expression()?)
            .ok()
            .and_then(|expr| self.table(&expr, &mut Scope::default()));
        self.visiting.remove(&key);
        self.shapes.insert(key, shape.clone());
        shape
    }

    /// The model column `T[c]` (or a row-context column) `e` refers to.
    fn column_of(&mut self, e: &Expr, s: &Scope) -> Option<Col> {
        let ExprKind::ColumnRef { table, column } = &e.unparen().kind else {
            return None;
        };
        if let Some(t) = table.as_deref().and_then(|t| self.model.table(t))
            && let Some(c) = t.column(column)
        {
            return Some(Col {
                table: Some(t.name.clone()),
                name: c.name.clone(),
                ty: ColTy::Model,
            });
        }
        s.frames.iter().rev().find_map(|f| {
            f.iter()
                .find(|c| {
                    names_eq(&c.name, column)
                        && table
                            .as_deref()
                            .is_none_or(|t| c.table.as_deref().is_some_and(|ct| names_eq(ct, t)))
                })
                .cloned()
        })
    }

    /// `VALUES(T)`, `VALUES(T[c])`, `ALL(T[a], T[b])`: a table, or columns.
    fn table_or_columns(&mut self, args: &[Expr], s: &mut Scope) -> Option<Shape> {
        let first = args.first()?;
        if args.len() == 1 && !matches!(first.unparen().kind, ExprKind::ColumnRef { .. }) {
            return self.table(first, s);
        }
        let cols = args
            .iter()
            .map(|a| self.column_of(a, s))
            .collect::<Option<Vec<_>>>()?;
        Some(Rc::new(cols))
    }

    fn constructor(&mut self, rows: &[Vec<Expr>], s: &mut Scope) -> Option<Shape> {
        let width = rows.first()?.len();
        if width == 0 || rows.iter().any(|r| r.len() != width) {
            return None;
        }
        let mut types: Vec<T> = vec![Some(Ty::Blank); width];
        for row in rows {
            for (slot, e) in types.iter_mut().zip(row) {
                let t = self.scalar(e, s);
                *slot = common(*slot, t);
            }
        }
        let names: Vec<String> = if width == 1 {
            vec!["Value".to_owned()]
        } else {
            (1..=width).map(|i| format!("Value{i}")).collect()
        };
        Some(Rc::new(
            names
                .into_iter()
                .zip(types)
                .map(|(n, t)| Col::known(n, t))
                .collect(),
        ))
    }

    /// `name, expression` pairs from `args[start..]` (`ADDCOLUMNS`, `ROW`),
    /// typed in `frame` when given.
    fn named_pairs(
        &mut self,
        args: &[Expr],
        start: usize,
        frame: Option<Shape>,
        s: &mut Scope,
    ) -> Option<Vec<Col>> {
        let rest = args.get(start..)?;
        if rest.len() % 2 != 0 {
            return None;
        }
        let mut out = Vec::with_capacity(rest.len() / 2);
        for pair in rest.chunks(2) {
            let [name, e] = pair else { return None };
            let ExprKind::String(name) = &name.unparen().kind else {
                return None;
            };
            let t = match &frame {
                Some(f) => self.with_frame(s, Rc::clone(f), |c, s| c.scalar(e, s)),
                None => self.scalar(e, s),
            };
            out.push(Col::known(name.clone(), t));
        }
        Some(out)
    }

    /// `SUMMARIZE(table, groupBy…, name, expression…)` and `GROUPBY`:
    /// the group-by columns, then the named expressions.
    fn grouped(&mut self, args: &[Expr], group_by: bool, s: &mut Scope) -> Option<Shape> {
        let base = self.table(args.first()?, s)?;
        let mut out = Vec::new();
        let mut i = 1;
        while let Some(e) = args.get(i) {
            if matches!(e.unparen().kind, ExprKind::String(_)) {
                break;
            }
            // `SUMMARIZE(…, ROLLUP(col | ROLLUPGROUP(col, …), …), …)`.
            let cols: Vec<&Expr> = match e.unparen().as_call() {
                Some(("ROLLUP", inner)) if !group_by => inner
                    .iter()
                    .flat_map(|x| match x.unparen().as_call() {
                        Some(("ROLLUPGROUP", g)) => g.iter().collect(),
                        _ => vec![x],
                    })
                    .collect(),
                _ => vec![e],
            };
            for e in cols {
                let col = self.with_frame(s, Rc::clone(&base), |c, s| c.column_of(e, s))?;
                out.push(col);
            }
            i += 1;
        }
        let saved = s.group.take();
        if group_by {
            s.group = Some(Rc::clone(&base));
        }
        let frame = (!group_by).then(|| Rc::clone(&base));
        let named = self.named_pairs(args, i, frame, s);
        s.group = saved;
        out.extend(named?);
        Some(Rc::new(out))
    }

    fn summarize_columns(&mut self, args: &[Expr], s: &mut Scope) -> Option<Shape> {
        let mut out = Vec::new();
        let mut i = 0;
        while let Some(e) = args.get(i) {
            match &e.unparen().kind {
                ExprKind::String(name) => {
                    let value = args.get(i + 1)?;
                    let value = match value.unparen().as_call() {
                        Some(("IGNORE", [inner])) => inner,
                        _ => value,
                    };
                    let t = self.scalar(value, s);
                    out.push(Col::known(name.clone(), t));
                    i += 2;
                }
                ExprKind::ColumnRef { .. } => {
                    out.push(self.column_of(e, s)?);
                    i += 1;
                }
                ExprKind::Call { name, .. } if name.starts_with("ROLLUP") => return None,
                // A filter table.
                _ => i += 1,
            }
        }
        Some(Rc::new(out))
    }

    fn select_columns(&mut self, args: &[Expr], s: &mut Scope) -> Option<Shape> {
        let base = self.table(args.first()?, s)?;
        let mut out = Vec::new();
        let mut i = 1;
        while let Some(e) = args.get(i) {
            let (name, value) = match &e.unparen().kind {
                ExprKind::String(name) => {
                    i += 1;
                    (name.clone(), args.get(i)?)
                }
                ExprKind::ColumnRef { column, .. } => (column.clone(), e),
                _ => return None,
            };
            let t = self.with_frame(s, Rc::clone(&base), |c, s| c.scalar(value, s));
            out.push(Col::known(name, t));
            i += 1;
        }
        Some(Rc::new(out))
    }

    fn table_call(&mut self, name: &str, args: &[Expr], s: &mut Scope) -> Option<Shape> {
        let first = args.first();
        match name {
            "FILTER" | "CALCULATETABLE" | "KEEPFILTERS" | "RELATEDTABLE" | "EXCEPT"
            | "INTERSECT" | "ALLEXCEPT" => self.table(first?, s),
            "TOPN" | "SAMPLE" | "INDEX" | "OFFSET" => self.table(args.get(1)?, s),
            "WINDOW" => self.table(args.get(4)?, s),
            "ALL" | "ALLNOBLANKROW" | "ALLSELECTED" | "DISTINCT" | "VALUES" | "FILTERS" => {
                self.table_or_columns(args, s)
            }
            "DATESYTD" | "DATESQTD" | "DATESMTD" | "SAMEPERIODLASTYEAR" | "DATEADD"
            | "PARALLELPERIOD" | "PREVIOUSDAY" | "PREVIOUSMONTH" | "PREVIOUSQUARTER"
            | "PREVIOUSYEAR" | "NEXTDAY" | "NEXTMONTH" | "NEXTQUARTER" | "NEXTYEAR"
            | "STARTOFMONTH" | "STARTOFQUARTER" | "STARTOFYEAR" | "ENDOFMONTH" | "ENDOFQUARTER"
            | "ENDOFYEAR" | "FIRSTDATE" | "LASTDATE" | "DATESBETWEEN" | "DATESINPERIOD"
            | "FIRSTNONBLANK" | "LASTNONBLANK" => {
                self.table_or_columns(std::slice::from_ref(first?), s)
            }
            "TREATAS" => {
                let cols = args
                    .get(1..)?
                    .iter()
                    .map(|a| self.column_of(a, s))
                    .collect::<Option<Vec<_>>>()?;
                Some(Rc::new(cols))
            }
            "UNION" => {
                let mut shapes = Vec::with_capacity(args.len());
                for a in args {
                    shapes.push(self.table(a, s)?);
                }
                let (head, rest) = shapes.split_first()?;
                let mut out = Vec::with_capacity(head.len());
                for (i, col) in head.iter().enumerate() {
                    let mut t = self.col_type(col);
                    for other in rest {
                        let other = other.get(i)?.clone();
                        let u = self.col_type(&other);
                        t = common(t, u);
                    }
                    out.push(Col {
                        table: col.table.clone(),
                        name: col.name.clone(),
                        ty: ColTy::Known(t),
                    });
                }
                if rest.iter().any(|r| r.len() != head.len()) {
                    return None;
                }
                Some(Rc::new(out))
            }
            "CROSSJOIN" => {
                let mut out = Vec::new();
                for a in args {
                    out.extend(self.table(a, s)?.iter().cloned());
                }
                Some(Rc::new(out))
            }
            "GENERATE" | "GENERATEALL" => {
                let left = self.table(first?, s)?;
                let e = args.get(1)?;
                let right = self.with_frame(s, Rc::clone(&left), |c, s| c.table(e, s))?;
                Some(Rc::new(left.iter().chain(right.iter()).cloned().collect()))
            }
            "NATURALINNERJOIN" | "NATURALLEFTOUTERJOIN" => {
                let left = self.table(first?, s)?;
                let right = self.table(args.get(1)?, s)?;
                let same = |a: &Col, b: &Col| {
                    names_eq(&a.name, &b.name)
                        && match (&a.table, &b.table) {
                            (Some(x), Some(y)) => names_eq(x, y),
                            (None, None) => true,
                            _ => false,
                        }
                };
                let extra = right.iter().filter(|r| !left.iter().any(|l| same(l, r)));
                Some(Rc::new(left.iter().chain(extra).cloned().collect()))
            }
            "ADDCOLUMNS" => {
                let base = self.table(first?, s)?;
                let added = self.named_pairs(args, 1, Some(Rc::clone(&base)), s)?;
                Some(Rc::new(base.iter().cloned().chain(added).collect()))
            }
            "SELECTCOLUMNS" => self.select_columns(args, s),
            "SUMMARIZE" => self.grouped(args, false, s),
            "GROUPBY" => self.grouped(args, true, s),
            "SUMMARIZECOLUMNS" => self.summarize_columns(args, s),
            "ROW" => Some(Rc::new(self.named_pairs(args, 0, None, s)?)),
            "CURRENTGROUP" => s.group.clone(),
            "CALENDAR" | "CALENDARAUTO" => Some(Rc::new(vec![Col::known("Date", Some(Ty::Date))])),
            "GENERATESERIES" => {
                let start = self.arg(args, 0, s)?;
                let step = match args.get(2) {
                    Some(e) => self.scalar(e, s)?,
                    None => Ty::Int,
                };
                let t = match (operand(start)?, operand(step)?) {
                    (Ty::Int, Ty::Int) => Ty::Int,
                    (Ty::Int | Ty::Dec | Ty::Real, Ty::Int | Ty::Dec | Ty::Real) => Ty::Real,
                    _ => return None,
                };
                Some(Rc::new(vec![Col::known("Value", Some(t))]))
            }
            "DATATABLE" => {
                let (_, pairs) = args.split_last()?;
                if pairs.is_empty() || pairs.len() % 2 != 0 {
                    return None;
                }
                let mut out = Vec::with_capacity(pairs.len() / 2);
                for pair in pairs.chunks(2) {
                    let [name, word] = pair else { return None };
                    let ExprKind::String(name) = &name.unparen().kind else {
                        return None;
                    };
                    out.push(Col::known(name.clone(), Some(type_word(word)?)));
                }
                Some(Rc::new(out))
            }
            _ => None,
        }
    }

    // ---- scalar functions --------------------------------------------------

    fn call(&mut self, name: &str, args: &[Expr], s: &mut Scope) -> Bound {
        if returns_table(name) {
            return Bound::Table(self.table_call(name, args, s));
        }
        let Some(info) = catalog::function(name) else {
            return Bound::Scalar(None);
        };
        if info.returns == ReturnType::Table {
            return Bound::Table(self.table_call(name, args, s));
        }
        if !info.accepts(args.len()) {
            return Bound::Scalar(None);
        }
        Bound::Scalar(self.scalar_call(name, info.returns, args, s))
    }

    fn scalar_call(&mut self, name: &str, returns: ReturnType, args: &[Expr], s: &mut Scope) -> T {
        use Ty::{Blank, Bool, Date, Dec, Int, Real, Str};
        let n = args.len();
        match name {
            "IF" | "IF.EAGER" => {
                let then = self.arg(args, 1, s);
                let otherwise = self.arg_or_blank(args, 2, s);
                common(then, otherwise)
            }
            "SWITCH" => {
                let mut t = Some(Blank);
                for i in (2..n).step_by(2) {
                    let r = self.arg(args, i, s);
                    t = common(t, r);
                }
                if n.is_multiple_of(2) {
                    let r = self.arg(args, n - 1, s);
                    t = common(t, r);
                }
                t
            }
            "COALESCE" => {
                let mut t = Some(Blank);
                for i in 0..n {
                    let r = self.arg(args, i, s);
                    t = common(t, r);
                }
                t
            }
            "IFERROR" => {
                let a = self.arg(args, 0, s);
                let b = self.arg(args, 1, s);
                common(a, b)
            }
            "BLANK" | "ERROR" => Some(Blank),
            "EVALUATEANDLOG"
            | "CALCULATE"
            | "RELATED"
            | "EARLIER"
            | "EARLIEST"
            | "TOTALYTD"
            | "TOTALQTD"
            | "TOTALMTD"
            | "OPENINGBALANCEMONTH"
            | "OPENINGBALANCEQUARTER"
            | "OPENINGBALANCEYEAR"
            | "CLOSINGBALANCEMONTH"
            | "CLOSINGBALANCEQUARTER"
            | "CLOSINGBALANCEYEAR" => self.arg(args, 0, s),
            "FIRSTNONBLANKVALUE" | "LASTNONBLANKVALUE" => self.arg(args, 1, s),
            "LOOKUPVALUE" => {
                let result = self.arg(args, 0, s);
                if n.is_multiple_of(2) {
                    let alternate = self.arg(args, n - 1, s);
                    common(result, alternate)
                } else {
                    result
                }
            }
            "SELECTEDVALUE" => {
                let value = self.arg(args, 0, s);
                let alternate = self.arg_or_blank(args, 1, s);
                common(value, alternate)
            }
            "CONVERT" => type_word(args.get(1)?),
            "MIN" | "MAX" if n == 2 => {
                let a = self.arg(args, 0, s);
                let b = self.arg(args, 1, s);
                common(a, b)
            }
            "MIN" | "MAX" => ordered(self.arg(args, 0, s)?),
            "MINX" | "MAXX" => ordered(self.iterated(args, s)?),
            "MINA" | "MAXA" => match self.arg(args, 0, s)? {
                Bool | Int => Some(Int),
                t @ (Dec | Real | Date) => Some(t),
                _ => None,
            },
            "SUM" => summed(self.arg(args, 0, s)?),
            "SUMX" => summed(self.iterated(args, s)?),
            "AVERAGE" => match self.arg(args, 0, s)? {
                Dec => Some(Dec),
                Int | Real => Some(Real),
                _ => None,
            },
            "AVERAGEX" => match self.iterated(args, s) {
                Some(Dec) => Some(Dec),
                _ => Some(Real),
            },
            "DIVIDE" => {
                let a = self.arg(args, 0, s);
                let b = self.arg(args, 1, s);
                let quotient = arithmetic(BinaryOp::Div, a?, b?);
                let alternate = self.arg_or_blank(args, 2, s);
                common(quotient, alternate)
            }
            "ABS" => match operand(self.arg(args, 0, s)?)? {
                Date => Some(Real),
                t => Some(t),
            },
            "ROUND" | "ROUNDUP" | "ROUNDDOWN" | "TRUNC" | "MROUND" | "FLOOR" => {
                match self.arg(args, 0, s)? {
                    Dec => Some(Dec),
                    _ => Some(Real),
                }
            }
            "CEILING" => {
                let number = operand(self.arg(args, 0, s)?)?;
                let significance = match args.get(1) {
                    Some(e) => operand(self.scalar(e, s)?)?,
                    None => Int,
                };
                Some(match (number, significance) {
                    (Dec, _) | (_, Dec) => Dec,
                    (_, Int) => Int,
                    _ => Real,
                })
            }
            "ISO.CEILING" => match operand(self.arg(args, 0, s)?)? {
                t @ (Int | Dec | Real) => Some(t),
                _ => Some(Real),
            },
            "MOD" => {
                let a = self.arg(args, 0, s);
                let b = self.arg(args, 1, s);
                match (operand(a?)?, operand(b?)?) {
                    (Int | Blank, Int | Blank) => Some(Int),
                    _ => Some(Real),
                }
            }
            "COMBIN" | "COMBINA" | "PERMUT" => Some(Int),
            "PATHITEM" | "PATHITEMREVERSE" => match args.get(2).map(|e| &e.unparen().kind) {
                None | Some(ExprKind::Number(Number::Integer(0))) => Some(Str),
                Some(ExprKind::Number(Number::Integer(1))) => Some(Int),
                _ => None,
            },
            "FIND" | "SEARCH" if n >= 4 => {
                let not_found = self.arg(args, 3, s);
                common(Some(Int), not_found)
            }
            _ => match returns {
                ReturnType::Boolean => Some(Bool),
                ReturnType::Currency => Some(Dec),
                ReturnType::DateTime => Some(Date),
                ReturnType::Integer => Some(Int),
                ReturnType::Number => Some(Real),
                ReturnType::Text => Some(Str),
                ReturnType::Any | ReturnType::Table => None,
            },
        }
    }
}

/// `MIN`/`MAX` of a column of this type.
fn ordered(t: Ty) -> T {
    match t {
        Ty::Bool => None,
        other => Some(other),
    }
}

/// `SUM`/`SUMX` of values of this type.
fn summed(t: Ty) -> T {
    match t {
        Ty::Int | Ty::Dec | Ty::Real | Ty::Blank => Some(t),
        _ => None,
    }
}

/// The type a `CONVERT` or `DATATABLE` type keyword names.
fn type_word(e: &Expr) -> T {
    let word = match &e.unparen().kind {
        ExprKind::Keyword(k) | ExprKind::TableRef { name: k } => k.to_ascii_uppercase(),
        _ => return None,
    };
    Some(match word.as_str() {
        "INTEGER" => Ty::Int,
        "DOUBLE" => Ty::Real,
        "STRING" => Ty::Str,
        "BOOLEAN" => Ty::Bool,
        "CURRENCY" => Ty::Dec,
        "DATETIME" => Ty::Date,
        _ => return None,
    })
}
