//! One pass over the data for all the value combinations of `SUMMARIZECOLUMNS`.
//!
//! The general path evaluates an expression once per combination, in a filter context that
//! holds the combination's values, so a table with thousands of rows filters the model
//! thousands of times. [`Grouped::evaluate`] walks the expression once and keeps a value per
//! combination ([`Values`]) instead. An aggregation over a stored table scans its visible rows
//! once and groups them by the combinations' columns; arithmetic and functions of values are
//! applied to the values with the interpreter itself, so they mean the same.
//!
//! A `CALCULATE` changes the context of all combinations in the same way when its filters
//! don't depend on the combination ([`Walk::is_fixed_filter`]). Which group columns still
//! filter afterwards is read off the result: every group column gets a filter on a value that
//! can't occur, and the ones that are gone after applying the filters don't matter any more.
//!
//! Filters that read a variable that does differ ([`Walk::per_variables`]) get a walk per value,
//! and an expression that only depends on some of the group columns ([`Walk::per_context`]) is
//! evaluated per value of those.
//!
//! Anything else gives `None`, and the general path evaluates the expression per combination:
//! a column that filters the aggregated table along another way than its many → one path,
//! most iterators with context transition, calculation groups, time intelligence on a grouped
//! table, and every evaluation error, so that errors are reported as before.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;

use pbi_engine::{Agg, ColumnFilter, Filter, FilterContext, GroupIndex, RowSet, Value, ValueKey};
use pbi_engine::{RelationshipGraph, scan};
use pbi_model::ColumnRef;
use pbi_model::names::{name_key, names_eq};

use super::axes::{Axis, Finder, Tuples};
use super::context::{Env, VarScope, VarValue};
use super::error::{DaxError, Result};
use super::fast::{self, Columnar, SimpleAgg};
use super::interp::Interp;
use super::ops::NumAcc;
use super::rowwise;
use super::table::VirtualTable;
use crate::syntax::{BinaryOp, Expr, ExprKind};

/// Deepest expression (measures included) that is walked.
const MAX_DEPTH: usize = 64;

/// Most different sets of variable values for which one `CALCULATE` is walked.
const MAX_CONTEXTS: usize = 64;

/// Functions that make [`Walk::per_context`] unsafe: they change which filters reach a table.
const NOT_PER_CONTEXT: &[&str] = &["CROSSFILTER", "USERELATIONSHIP"];

/// Functions of plain values: the result depends on nothing but the arguments.
const OF_VALUES: &[&str] = &[
    "ABS",
    "AND",
    "BLANK",
    "CEILING",
    "COALESCE",
    "CONCATENATE",
    "CONTAINSSTRING",
    "DATE",
    "DAY",
    "DIVIDE",
    "EDATE",
    "EOMONTH",
    "FALSE",
    "FLOOR",
    "FORMAT",
    "IF",
    "INT",
    "ISBLANK",
    "LEFT",
    "LEN",
    "LOWER",
    "MOD",
    "MONTH",
    "NOT",
    "NOW",
    "OR",
    "RIGHT",
    "ROUND",
    "ROUNDDOWN",
    "ROUNDUP",
    "SWITCH",
    "TODAY",
    "TRIM",
    "TRUE",
    "UPPER",
    "WEEKDAY",
    "WEEKNUM",
    "YEAR",
];

/// The value of an expression per combination.
#[derive(Debug, Clone)]
enum Values {
    /// The same for every combination.
    One(Value),
    Each(Arc<Vec<Value>>),
}

/// The filters all combinations share, and the group columns that also filter to the
/// combination's own value (positions, ascending).
#[derive(Clone)]
struct Shared {
    filter: Arc<FilterContext>,
    active: Vec<usize>,
}

/// Variables in scope, innermost last. `None`: a table, or a value that can't be walked.
type Vars = Vec<(String, Option<Values>)>;

/// A walk that gave up.
enum Stop {
    /// The general path decides.
    General,
    Error(DaxError),
}

type Walked<T> = std::result::Result<T, Stop>;

impl From<DaxError> for Stop {
    fn from(e: DaxError) -> Self {
        match e {
            DaxError::Cancelled => Stop::Error(e),
            _ => Stop::General,
        }
    }
}

impl From<pbi_engine::EngineError> for Stop {
    fn from(_: pbi_engine::EngineError) -> Self {
        Stop::General
    }
}

/// Grouped rows per context, table and columns: measures on one visual often share them.
type Indexes = Vec<(Arc<FilterContext>, String, Vec<usize>, Arc<Lookup>)>;

/// The value combinations to evaluate for.
pub(crate) struct Grouped<'a> {
    /// The group columns that filter; a rolled-up column isn't one.
    group: Vec<(&'a str, &'a str)>,
    axes: Vec<Arc<Axis>>,
    ids: Vec<Arc<Vec<u32>>>,
    len: usize,
    indexes: RefCell<Indexes>,
    /// Bytes of `indexes`, which stay in memory between evaluations.
    indexed: Cell<usize>,
}

/// The rows of a table by the combination's columns.
struct Lookup {
    index: GroupIndex,
    /// Group of every combination.
    of_combo: Vec<Option<u32>>,
}

impl<'a> Grouped<'a> {
    /// `kept`: the positions of `group` that aren't rolled up.
    /// Its memory counts in the caller's scope. `None`: it doesn't fit.
    pub(crate) fn new(
        i: &Interp<'_>,
        group: &'a [(String, String)],
        kept: &[usize],
        combos: &[Vec<Value>],
    ) -> Option<Self> {
        let mut axes = Vec::with_capacity(kept.len());
        let mut ids = Vec::with_capacity(kept.len());
        for p in kept {
            let values = combos.iter().map(|c| c.get(*p).unwrap_or(&Value::Blank));
            let (axis, own) = Axis::of(values, |bytes| i.charge_bytes(bytes)).ok()?;
            axes.push(Arc::new(axis));
            ids.push(Arc::new(own));
        }
        Some(Self {
            group: kept
                .iter()
                .filter_map(|p| group.get(*p))
                .map(|(t, c)| (t.as_str(), c.as_str()))
                .collect(),
            axes,
            ids,
            len: combos.len(),
            indexes: RefCell::default(),
            indexed: Cell::new(0),
        })
    }

    fn value(&self, at: usize, combo: usize) -> &Value {
        let id = self.ids.get(at).and_then(|ids| ids.get(combo));
        match (self.axes.get(at), id) {
            (Some(axis), Some(id)) => axis.value(*id),
            _ => &Value::Blank,
        }
    }

    /// The distinct combinations of the columns `by`, and which one each combination has.
    fn tuples(&self, by: &[usize]) -> (Tuples, Vec<u32>) {
        let columns = by
            .iter()
            .filter_map(|b| self.axes.get(*b).zip(self.ids.get(*b)))
            .map(|(axis, ids)| ids.iter().map(|id| axis.key(*id)));
        Tuples::of(self.len, columns)
    }

    fn finders(&self, by: &[usize]) -> Vec<Finder<'_>> {
        let axes = by.iter().filter_map(|b| self.axes.get(*b));
        axes.map(|a| Finder::new(a)).collect()
    }

    /// The value of `e` for every combination, or `None` when the general path has to do it.
    /// `env` is the context of the combinations without their own filters.
    pub(crate) fn evaluate(
        &self,
        i: &Interp<'_>,
        env: &Env,
        e: &Expr,
    ) -> Result<Option<Vec<Value>>> {
        if !i.fast_paths
            || self.len < 2
            || self.group.is_empty()
            || !env.rows.is_empty()
            || i.calc_groups_may_apply(&env.filter, self.group.iter().map(|(t, _)| *t))
            // Every combination draws its own number.
            || i.draws(e)
        {
            return Ok(None);
        }
        let mut filter = (*env.filter).clone();
        for (t, c) in &self.group {
            filter.remove_column(t, c);
        }
        let shared = Shared {
            filter: Arc::new(filter),
            active: (0..self.group.len()).collect(),
        };
        let walk = Walk { i, on: self };
        let _scope = i.memory_scope();
        let indexed = self.indexed.get();
        let values = walk.values(env, &shared, e, &mut Vec::new(), 0);
        let indexed = self.indexed.get() - indexed;
        i.set_scope_retained(indexed)?;
        match values {
            Ok(values) => {
                let bytes = self.len.saturating_mul(size_of::<Value>());
                if i.retain_bytes(bytes).is_err() {
                    return Ok(None);
                }
                i.one_pass_hits.set(i.one_pass_hits.get() + 1);
                Ok(Some(match values {
                    Values::One(v) => vec![v; self.len],
                    Values::Each(v) => Arc::unwrap_or_clone(v),
                }))
            }
            Err(Stop::General) => Ok(None),
            Err(Stop::Error(e)) => Err(e),
        }
    }
}

struct Walk<'w, 'i, 'g> {
    i: &'w Interp<'i>,
    on: &'w Grouped<'g>,
}

impl Walk<'_, '_, '_> {
    /// `env` holds what doesn't differ per combination: variables with one value, the home
    /// table, the shadow context. `shared` replaces its filter.
    fn values(
        &self,
        env: &Env,
        shared: &Shared,
        e: &Expr,
        vars: &mut Vars,
        depth: usize,
    ) -> Walked<Values> {
        if depth > MAX_DEPTH {
            return Err(Stop::General);
        }
        self.i.check_cancel()?;
        match self.walk(env, shared, e, vars, depth + 1) {
            Err(Stop::General) => self.per_context(env, shared, e, vars),
            done => done,
        }
    }

    /// [`Self::values`] without the evaluation per context.
    fn walk(
        &self,
        env: &Env,
        shared: &Shared,
        e: &Expr,
        vars: &mut Vars,
        next: usize,
    ) -> Walked<Values> {
        let e = e.unparen();
        if self.is_fixed(e, false, env, vars)
            || (shared.active.is_empty() && !self.reads_varying(e, vars))
        {
            return self.once(env, shared, e);
        }
        match &e.kind {
            ExprKind::VarRef(name) => vars
                .iter()
                .rev()
                .find(|(n, _)| names_eq(n, name))
                .and_then(|(_, v)| v.clone())
                .ok_or(Stop::General),
            ExprKind::Var { bindings, body } => {
                let outer = vars.len();
                let mut env = env.clone();
                for b in bindings {
                    let value = match self.values(&env, shared, &b.expr, vars, next) {
                        Ok(v) => Some(v),
                        Err(Stop::General) => None,
                        Err(stop) => return Err(stop),
                    };
                    if let Some(Values::One(v)) = &value {
                        env = env.with_var(&b.name, VarValue::Scalar(v.clone()));
                    }
                    vars.push((b.name.clone(), value));
                }
                let out = self.values(&env, shared, body, vars, next);
                vars.truncate(outer);
                out
            }
            ExprKind::Unary { op, expr } => {
                let v = self.values(env, shared, expr, vars, next)?;
                self.apply(env, vec![v], |mut a| ExprKind::Unary {
                    op: *op,
                    expr: Box::new(a.remove(0)),
                })
            }
            ExprKind::Binary {
                op: BinaryOp::In,
                lhs,
                rhs,
            } => {
                if !self.is_fixed(rhs, false, env, vars) {
                    return Err(Stop::General);
                }
                let v = self.values(env, shared, lhs, vars, next)?;
                self.apply(env, vec![v], |mut a| ExprKind::Binary {
                    op: BinaryOp::In,
                    lhs: Box::new(a.remove(0)),
                    rhs: rhs.clone(),
                })
            }
            ExprKind::Binary { op, lhs, rhs } => {
                let l = self.values(env, shared, lhs, vars, next)?;
                let r = self.values(env, shared, rhs, vars, next)?;
                self.apply(env, vec![l, r], |mut a| {
                    let rhs = Box::new(a.remove(1));
                    ExprKind::Binary {
                        op: *op,
                        lhs: Box::new(a.remove(0)),
                        rhs,
                    }
                })
            }
            ExprKind::ColumnRef { table, column } => {
                let Some(m) = self.i.find_measure(table.as_deref(), column)? else {
                    return Err(Stop::General);
                };
                let groups = shared.active.iter().filter_map(|a| self.on.group.get(*a));
                if self.i.measure_on_stack(&m.name)
                    || self
                        .i
                        .calc_groups_may_apply(&shared.filter, groups.map(|(t, _)| *t))
                {
                    return Err(Stop::General);
                }
                let mut env = env.clone();
                env.vars = if m.query {
                    self.i.query_vars.clone()
                } else {
                    VarScope::new()
                };
                env.home = Some(Arc::from(m.table.as_str()));
                self.values(&env, shared, &m.expr, &mut Vec::new(), next)
            }
            ExprKind::Call { name, args, .. } if !self.i.is_udf(name) => {
                self.call(env, shared, e, (name, args), vars, next)
            }
            _ => Err(Stop::General),
        }
    }

    /// [`Self::walk`] for a function call.
    fn call(
        &self,
        env: &Env,
        shared: &Shared,
        e: &Expr,
        (name, args): (&str, &[Expr]),
        vars: &mut Vars,
        depth: usize,
    ) -> Walked<Values> {
        match (name, args) {
            ("CALCULATE", [value, filters @ ..]) => {
                let varying = varying(filters, vars)?;
                if varying.is_empty() {
                    let inner = self.calculate(env, shared, filters, vars)?;
                    return self.values(env, &inner, value, vars, depth);
                }
                self.per_variables(&varying, |values| {
                    let mut env = env.clone();
                    let mut vars = vars.clone();
                    for ((name, _), v) in varying.iter().zip(values) {
                        env = env.with_var(name, VarValue::Scalar(v.clone()));
                        vars.push((name.clone(), Some(Values::One(v))));
                    }
                    let inner = self.calculate(&env, shared, filters, &vars)?;
                    self.values(&env, &inner, value, &mut vars, depth)
                })
            }
            ("SUMX" | "AVERAGEX", [table, body]) => {
                self.iterate(env, shared, name == "SUMX", (table, body), vars)
            }
            ("IF", [condition, results @ ..]) if results.len() <= 2 => {
                match self.values(env, shared, condition, vars, depth)? {
                    Values::One(v) => match results.get(usize::from(!super::ops::is_true(&v)?)) {
                        Some(result) => self.values(env, shared, result, vars, depth),
                        None => Ok(Values::One(Value::Blank)),
                    },
                    Values::Each(_) => self.of_values(env, shared, name, args, vars, depth),
                }
            }
            ("MIN" | "MAX", [_, _]) => self.of_values(env, shared, name, args, vars, depth),
            _ if OF_VALUES.contains(&name) => self.of_values(env, shared, name, args, vars, depth),
            _ => {
                let mut env = env.clone();
                env.filter = Arc::clone(&shared.filter);
                match fast::simple_agg(self.i, &env, e) {
                    Some(agg) => self.aggregate(&env, shared, e, &agg),
                    None => Err(Stop::General),
                }
            }
        }
    }

    /// The value of an expression that is the same for every combination.
    fn once(&self, env: &Env, shared: &Shared, e: &Expr) -> Walked<Values> {
        let mut env = env.clone();
        env.filter = Arc::clone(&shared.filter);
        Ok(Values::One(self.i.scalar(&env, e)?))
    }

    /// A function of plain values, applied to the values of its arguments.
    fn of_values(
        &self,
        env: &Env,
        shared: &Shared,
        name: &str,
        args: &[Expr],
        vars: &mut Vars,
        depth: usize,
    ) -> Walked<Values> {
        let mut values = Vec::with_capacity(args.len());
        for a in args {
            if matches!(a.kind, ExprKind::Omitted) {
                return Err(Stop::General);
            }
            values.push(self.values(env, shared, a, vars, depth)?);
        }
        self.apply(env, values, |args| ExprKind::Call {
            name: name.to_owned(),
            raw_name: name.to_owned(),
            args,
        })
    }

    /// Evaluates `of` with its arguments replaced by the values of each combination.
    fn apply(
        &self,
        env: &Env,
        args: Vec<Values>,
        of: impl FnOnce(Vec<Expr>) -> ExprKind,
    ) -> Walked<Values> {
        let span = crate::syntax::Span::default();
        let names: Vec<String> = (0..args.len()).map(|n| format!("\u{1}{n}")).collect();
        let e = Expr::new(
            of(names
                .iter()
                .map(|n| Expr::new(ExprKind::VarRef(n.clone()), span))
                .collect()),
            span,
        );
        let mut env = env.clone();
        env.vars = VarScope::new();
        let mut each = Vec::new();
        for (name, v) in names.iter().zip(args) {
            match v {
                Values::One(v) => env = env.with_var(name, VarValue::Scalar(v)),
                Values::Each(v) => each.push((name, v)),
            }
        }
        if each.is_empty() {
            return Ok(Values::One(self.i.scalar(&env, &e)?));
        }
        let mut out: Vec<Value> = Vec::with_capacity(self.on.len);
        // Most combinations of a sparse table have the same few values.
        let mut last: Option<Vec<&Value>> = None;
        for n in 0..self.on.len {
            let now: Vec<&Value> = each
                .iter()
                .map(|(_, v)| v.get(n).unwrap_or(&Value::Blank))
                .collect();
            if let (Some(before), Some(v)) = (&last, out.last())
                && before.iter().chain(&now).all(|v| v.is_blank())
            {
                let v = v.clone();
                out.push(v);
                continue;
            }
            let mut env = env.clone();
            for ((name, _), v) in each.iter().zip(&now) {
                env = env.with_var(name, VarValue::Scalar((*v).clone()));
            }
            out.push(self.i.scalar(&env, &e)?);
            last = Some(now);
        }
        Ok(Values::Each(Arc::new(out)))
    }

    /// Walks an expression once for every set of values that `varying` has, and takes the
    /// value of each combination from the walk with its own set.
    fn per_variables(
        &self,
        varying: &[(String, Arc<Vec<Value>>)],
        walk: impl Fn(Vec<Value>) -> Walked<Values>,
    ) -> Walked<Values> {
        let mut found: HashMap<Vec<ValueKey>, Values> = HashMap::new();
        let mut out = Vec::with_capacity(self.on.len);
        for n in 0..self.on.len {
            let own: Vec<Value> = varying
                .iter()
                .map(|(_, v)| v.get(n).cloned().unwrap_or_default())
                .collect();
            let key: Vec<ValueKey> = own.iter().map(ValueKey::from).collect();
            if !found.contains_key(&key) {
                if found.len() == MAX_CONTEXTS {
                    return Err(Stop::General);
                }
                let values = walk(own)?;
                if let Values::Each(v) = &values {
                    self.i.charge_bytes(v.len() * size_of::<Value>())?;
                }
                found.insert(key.clone(), values);
            }
            out.push(match found.get(&key) {
                Some(Values::One(v)) => v.clone(),
                Some(Values::Each(v)) => v.get(n).cloned().unwrap_or_default(),
                None => return Err(Stop::General),
            });
        }
        Ok(Values::Each(Arc::new(out)))
    }

    /// Evaluates `e` as the general path does, but once for the combinations that only differ
    /// in columns that can't filter a table it reads: `MAX(Dates[Year])` per year and customer
    /// needs one evaluation per year.
    fn per_context(&self, env: &Env, shared: &Shared, e: &Expr, vars: &Vars) -> Walked<Values> {
        if self.reads_varying(e, vars) {
            return Err(Stop::General);
        }
        let mut tables = Vec::new();
        if !self.tables_read(e, env.home.as_deref(), &mut tables, &mut HashMap::new()) {
            return Err(Stop::General);
        }
        // A calculation item can read anything.
        let on_group = shared.active.iter().filter_map(|a| self.on.group.get(*a));
        let named = on_group
            .map(|(t, _)| *t)
            .chain(tables.iter().map(String::as_str));
        if self.i.calc_groups_may_apply(&shared.filter, named) {
            return Err(Stop::General);
        }
        let graph = self.i.snapshot.graph_for(&shared.filter);
        let by: Vec<usize> = shared
            .active
            .iter()
            .copied()
            .filter(|a| {
                self.on
                    .group
                    .get(*a)
                    .is_none_or(|(g, _)| tables.iter().any(|t| reaches(&graph, t, g)))
            })
            .collect();
        if by.is_empty() {
            return self.once(env, shared, e);
        }
        let _scope = self.i.memory_scope();
        self.i
            .charge_bytes(self.on.len.saturating_mul(3 * size_of::<u32>()))?;
        let (contexts, of_combo) = self.on.tuples(&by);
        let mut first: Vec<Option<usize>> = vec![None; contexts.count()];
        for (n, id) in of_combo.iter().enumerate() {
            if let Some(first) = first.get_mut(*id as usize) {
                first.get_or_insert(n);
            }
        }
        if first.len().saturating_mul(2) > self.on.len {
            return Err(Stop::General);
        }
        let mut found = Vec::with_capacity(first.len());
        for n in first.into_iter().flatten() {
            self.i.check_cancel()?;
            let mut filter = (*shared.filter).clone();
            for b in &by {
                if let Some((t, c)) = self.on.group.get(*b) {
                    let own = self.on.value(*b, n).clone();
                    filter.add(ColumnFilter::in_values(*t, *c, [own]));
                }
            }
            let mut env = env.clone();
            env.filter = Arc::new(filter);
            found.push(self.i.scalar(&env, e)?);
        }
        Ok(Values::Each(Arc::new(
            of_combo
                .iter()
                .map(|n| found.get(*n as usize).cloned().unwrap_or_default())
                .collect(),
        )))
    }

    /// Collects the stored tables that `e` reads, measures included. `false`: can't tell.
    fn tables_read(
        &self,
        e: &Expr,
        home: Option<&str>,
        tables: &mut Vec<String>,
        done: &mut HashMap<String, bool>,
    ) -> bool {
        if done.len() > MAX_DEPTH {
            return false;
        }
        let i = self.i;
        let mut known = true;
        crate::syntax::for_each_expr(e, |x| match &x.kind {
            ExprKind::TableRef { name } => match i.snapshot.table(name) {
                Ok(t) if !i.query_tables.contains_key(&name_key(name)) => {
                    tables.push(t.name().to_owned());
                }
                _ => known = false,
            },
            ExprKind::ColumnRef { table, column } => {
                match i.find_measure(table.as_deref(), column) {
                    Ok(Some(m)) => {
                        // A column can have the name of a measure, also in that measure.
                        tables.extend(
                            i.model
                                .tables
                                .iter()
                                .filter(|t| table.as_ref().is_none_or(|of| names_eq(of, &t.name)))
                                .filter(|t| t.columns.iter().any(|c| names_eq(&c.name, column)))
                                .map(|t| t.name.clone()),
                        );
                        let key = name_key(&m.name);
                        known &= match done.get(&key) {
                            Some(done) => *done,
                            None => {
                                done.insert(key.clone(), false);
                                let all = !m.query
                                    && !i.measure_on_stack(&m.name)
                                    && self.tables_read(&m.expr, Some(&m.table), tables, done);
                                done.insert(key, all);
                                all
                            }
                        };
                    }
                    Ok(None) => match table {
                        Some(t) if i.query_tables.contains_key(&name_key(t)) => known = false,
                        Some(t) => tables.push(t.clone()),
                        None => tables.extend(
                            i.model
                                .tables
                                .iter()
                                .filter(|t| t.columns.iter().any(|c| names_eq(&c.name, column)))
                                .map(|t| t.name.clone()),
                        ),
                    },
                    Err(_) => known = false,
                }
            }
            ExprKind::Call { name, args, .. } => {
                known &= !i.is_udf(name)
                    && !name.starts_with("SELECTEDMEASURE")
                    && !NOT_PER_CONTEXT.contains(&name.as_str());
                if name == "COUNTROWS" && args.is_empty() {
                    match home {
                        Some(home) => tables.push(home.to_owned()),
                        None => known = false,
                    }
                }
            }
            _ => {}
        });
        known
    }

    // ---- contexts ----------------------------------------------------------

    /// The context inside `CALCULATE(…, filters)`.
    fn calculate(
        &self,
        env: &Env,
        shared: &Shared,
        filters: &[Expr],
        vars: &Vars,
    ) -> Walked<Shared> {
        if !filters.iter().all(|f| self.is_fixed_filter(f, env, vars)) {
            return Err(Stop::General);
        }
        let mut env = env.clone();
        env.filter = Arc::clone(&shared.filter);
        let evaluated = self.i.collect_filter_args(&env, filters, "CALCULATE")?;
        let mut marked = (*shared.filter).clone();
        let marks: Vec<(usize, Filter)> = shared
            .active
            .iter()
            .filter_map(|a| self.on.group.get(*a).map(|(t, c)| (*a, mark(t, c))))
            .collect();
        for (_, m) in &marks {
            marked.add(m.clone());
        }
        let applied = self.i.apply_filter_args(&marked, evaluated);
        let mut filter = applied.clone();
        filter.clear();
        for f in applied.filters() {
            if !marks.iter().any(|(_, m)| m == f) {
                filter.add(f.clone());
            }
        }
        Ok(Shared {
            filter: Arc::new(filter),
            active: marks
                .iter()
                .filter(|(_, m)| applied.filters().contains(m))
                .map(|(a, _)| *a)
                .collect(),
        })
    }

    /// Whether a `CALCULATE` filter is the same for every combination.
    fn is_fixed_filter(&self, e: &Expr, env: &Env, vars: &Vars) -> bool {
        let is_reference = |a: &Expr| {
            matches!(
                a.unparen().kind,
                ExprKind::ColumnRef { .. } | ExprKind::TableRef { .. } | ExprKind::Keyword(_)
            )
        };
        match e.as_call() {
            Some((name, _)) if self.i.is_udf(name) => false,
            Some(("KEEPFILTERS", [inner])) => self.is_fixed_filter(inner, env, vars),
            Some((
                "ALL" | "REMOVEFILTERS" | "ALLNOBLANKROW" | "ALLEXCEPT" | "ALLSELECTED"
                | "USERELATIONSHIP" | "CROSSFILTER",
                args,
            )) => args.iter().all(is_reference),
            Some(("FILTER", [table, condition])) => {
                matches!(table.as_call(), Some(("ALL", args)) if args.iter().all(is_reference))
                    && self.is_fixed(condition, true, env, vars)
            }
            _ => self.is_fixed(e, true, env, vars),
        }
    }

    /// Whether `e` depends on nothing but constants, variables with one value and, with
    /// `columns`, the row it is evaluated for.
    fn is_fixed(&self, e: &Expr, columns: bool, env: &Env, vars: &Vars) -> bool {
        let again = |x: &Expr| self.is_fixed(x, columns, env, vars);
        match &e.unparen().kind {
            ExprKind::Number(_)
            | ExprKind::String(_)
            | ExprKind::DateTime(_)
            | ExprKind::Boolean(_) => true,
            ExprKind::VarRef(name) => match vars.iter().rev().find(|(n, _)| names_eq(n, name)) {
                Some((_, v)) => matches!(v, Some(Values::One(_))),
                None => matches!(env.vars.get(name), Some(VarValue::Scalar(_))),
            },
            ExprKind::ColumnRef {
                table: Some(table),
                column,
            } => {
                columns
                    && self
                        .i
                        .find_measure(Some(table), column)
                        .is_ok_and(|m| m.is_none())
            }
            ExprKind::Unary { expr, .. } => again(expr),
            ExprKind::Binary { lhs, rhs, .. } => again(lhs) && again(rhs),
            ExprKind::TableConstructor { rows } => rows.iter().flatten().all(again),
            ExprKind::Var { bindings, body } => {
                let mut vars = vars.clone();
                bindings.iter().all(|b| {
                    let fixed = self.is_fixed(&b.expr, columns, env, &vars);
                    vars.push((b.name.clone(), Some(Values::One(Value::Blank))));
                    fixed
                }) && self.is_fixed(body, columns, env, &vars)
            }
            ExprKind::Call { name, args, .. } if !self.i.is_udf(name) => match name.as_str() {
                "RELATED" => columns && args.len() == 1 && args.iter().all(again),
                "MIN" | "MAX" => args.len() == 2 && args.iter().all(again),
                name => OF_VALUES.contains(&name) && args.iter().all(again),
            },
            _ => false,
        }
    }

    /// Whether `e` can read a variable that differs per combination.
    fn reads_varying(&self, e: &Expr, vars: &Vars) -> bool {
        let mut found = false;
        crate::syntax::for_each_expr(e, |x| {
            if let ExprKind::VarRef(name) = &x.kind {
                found |= vars
                    .iter()
                    .any(|(n, v)| names_eq(n, name) && !matches!(v, Some(Values::One(_))));
            }
        });
        found
    }

    // ---- scans ---------------------------------------------------------------

    /// The group columns that decide which rows of `table` a combination shows.
    fn deciding(&self, shared: &Shared, table: &str) -> Walked<Vec<usize>> {
        let base = self.i.snapshot.graph();
        let graph = self.i.snapshot.graph_for(&shared.filter);
        let mut out = Vec::new();
        for a in &shared.active {
            let Some((t, _)) = self.on.group.get(*a) else {
                return Err(Stop::General);
            };
            // The rows are grouped along the model's own relationships.
            if graph.filters_follow_expanded_path(table, t)
                && base.expanded_path(table, t) == graph.expanded_path(table, t)
            {
                out.push(*a);
            } else if reaches(&graph, table, t) {
                return Err(Stop::General);
            }
        }
        Ok(out)
    }

    /// The rows of `table` that `shared` shows (`rows`: of those), per combination.
    fn lookup(
        &self,
        shared: &Shared,
        table: &str,
        by: &[usize],
        rows: Option<&RowSet>,
    ) -> Walked<Arc<Lookup>> {
        if rows.is_none()
            && let Some((.., hit)) = self
                .on
                .indexes
                .borrow()
                .iter()
                .find(|(f, t, b, ..)| t == table && b == by && *f == shared.filter)
        {
            return Ok(Arc::clone(hit));
        }
        let i = self.i;
        let (shown, refs) = self.shown(shared, table, by, rows)?;
        let building = i.memory_scope();
        let (index, bytes) = i.group_index(table, &refs, &shown)?;
        let of_combos = self.on.len.saturating_mul(size_of::<Option<u32>>());
        let of_tuples = self.on.len.saturating_mul(3 * size_of::<u32>() * by.len());
        i.charge_bytes(of_combos.saturating_add(of_tuples))?;
        let (tuples, of) = self.on.tuples(by);
        let mut finders = self.on.finders(by);
        let mut group_of: Vec<Option<u32>> = vec![None; tuples.count()];
        for (g, values) in index.values().iter().enumerate() {
            let keys = values.iter().zip(&mut finders).map(|(v, f)| f.key(v));
            if let Some(slot) = tuples.find(keys).and_then(|t| group_of.get_mut(t)) {
                *slot = u32::try_from(g).ok();
            }
        }
        let of_combo = of
            .iter()
            .map(|t| group_of.get(*t as usize).copied().flatten())
            .collect();
        drop(tuples);
        drop(building);
        let out = Arc::new(Lookup { index, of_combo });
        let bytes = bytes.saturating_add(of_combos);
        i.charge_bytes(bytes)?;
        if rows.is_none() {
            self.on.indexed.set(self.on.indexed.get() + bytes);
            self.on.indexes.borrow_mut().push((
                Arc::clone(&shared.filter),
                table.to_owned(),
                by.to_vec(),
                Arc::clone(&out),
            ));
        }
        Ok(out)
    }

    /// The rows [`Self::lookup`] groups, and the columns it groups them by. Rows that relate to
    /// no row of a group table belong to no combination.
    fn shown(
        &self,
        shared: &Shared,
        table: &str,
        by: &[usize],
        rows: Option<&RowSet>,
    ) -> Walked<(RowSet, Vec<ColumnRef>)> {
        let snapshot = self.i.snapshot;
        let graph = snapshot.graph_for(&shared.filter);
        let visible = snapshot.visible_shared(&shared.filter, table)?;
        let mut shown = rows.unwrap_or(&visible.rows).clone();
        let mut refs = Vec::with_capacity(by.len() + 1);
        let mut done: Vec<&str> = vec![table];
        for (t, c) in by.iter().filter_map(|b| self.on.group.get(*b)) {
            if !done.iter().any(|d| names_eq(d, t)) {
                shown = graph.rows_reachable_from(table, t, &shown);
                done.push(t);
            }
            refs.push(ColumnRef::new(*t, *c));
        }
        Ok((shown, refs))
    }

    /// `per_group` for every combination; BLANK without rows, as every aggregation here.
    fn spread(&self, lookup: &Lookup, per_group: &[Value]) -> Walked<Values> {
        self.i
            .charge_bytes(self.on.len.saturating_mul(size_of::<Value>()))?;
        Ok(Values::Each(Arc::new(
            lookup
                .of_combo
                .iter()
                .map(|g| {
                    g.and_then(|g| per_group.get(g as usize).cloned())
                        .unwrap_or_default()
                })
                .collect(),
        )))
    }

    /// An aggregation of a column: one scan, grouped by the combinations.
    fn aggregate(&self, env: &Env, shared: &Shared, e: &Expr, a: &SimpleAgg) -> Walked<Values> {
        let by = self.deciding(shared, &a.table)?;
        if by.is_empty() {
            return self.once(env, shared, e);
        }
        if matches!(a.agg, Agg::CountBlank | Agg::DistinctCount)
            && self
                .i
                .snapshot
                .graph_for(&shared.filter)
                .has_blank_row(&a.table)
        {
            return Err(Stop::General);
        }
        let lookup = self.lookup(shared, &a.table, &by, None)?;
        let values = self
            .i
            .snapshot
            .aggregate_groups(&lookup.index, &a.column, a.agg)?;
        self.spread(&lookup, &values)
    }

    /// `SUMX`/`AVERAGEX` of an expression of the row itself.
    fn iterate(
        &self,
        env: &Env,
        shared: &Shared,
        sum: bool,
        (table, body): (&Expr, &Expr),
        vars: &Vars,
    ) -> Walked<Values> {
        let i = self.i;
        let mut inner = env.clone();
        inner.filter = Arc::clone(&shared.filter);
        let own = rowwise::rewrite(i, &inner, table, body);
        let (table, body) = own.as_ref().map_or((table, body), |(t, b)| (t, b));
        if !self.is_fixed(body, true, env, vars) {
            return Err(Stop::General);
        }
        let shared = match table.as_call() {
            Some(("CALCULATETABLE", [_, filters @ ..])) => {
                self.calculate(env, shared, filters, vars)?
            }
            _ => shared.clone(),
        };
        let table = match table.as_call() {
            Some(("CALCULATETABLE", [table, ..])) => table,
            _ => table,
        };
        inner.filter = Arc::clone(&shared.filter);
        let of = self.rows_of(table, env, vars).ok_or(Stop::General)?;
        let by = self.deciding(&shared, &of)?;
        let rows: Arc<VirtualTable> = i.table(&inner, table)?;
        let Some((set, false)) = rows.base_rowset() else {
            return Err(Stop::General);
        };
        let lookup = self.lookup(&shared, &of, &by, Some(&set))?;
        let mut totals = vec![PerMorsel::default(); lookup.index.len()];
        let mut at = set.iter();
        let mut wrong = false;
        let columnar = Columnar::compile(i, &rows, body);
        // The scan of the general path adds up per morsel; the same order gives the same bits.
        let mut add = |row: Option<usize>, v: &Value, morsels: bool| {
            let Some(row) = row else {
                wrong = true;
                return;
            };
            if let Some(t) = lookup.index.group_of(row).and_then(|g| totals.get_mut(g)) {
                let morsel = if morsels { row / scan::MORSEL } else { 0 };
                wrong |= !t.add(morsel, v);
            }
        };
        if let Some(columnar) = &columnar {
            columnar.for_each(i, |v| {
                add(at.next(), &v, true);
                Ok(())
            })?;
        } else {
            i.iterate(&inner, &rows, |row_env, _| {
                add(at.next(), &i.scalar(row_env, body)?, false);
                Ok(true)
            })?;
        }
        if wrong {
            return Err(Stop::General);
        }
        let values = totals
            .into_iter()
            .map(|t| t.done(sum).ok_or(Stop::General))
            .collect::<Walked<Vec<Value>>>()?;
        if by.is_empty() {
            return Ok(Values::One(values.into_iter().next().unwrap_or_default()));
        }
        self.spread(&lookup, &values)
    }

    /// The stored table whose rows a table expression filters by their own values.
    fn rows_of(&self, e: &Expr, env: &Env, vars: &Vars) -> Option<String> {
        match (&e.unparen().kind, e.as_call()) {
            (ExprKind::TableRef { name }, _)
                if !self.i.query_tables.contains_key(&name_key(name)) =>
            {
                Some(self.i.snapshot.table(name).ok()?.name().to_owned())
            }
            (_, Some(("FILTER", [table, condition]))) => self
                .is_fixed(condition, true, env, vars)
                .then(|| self.rows_of(table, env, vars))?,
            _ => None,
        }
    }
}

/// The totals of one combination's rows.
#[derive(Clone, Default)]
struct PerMorsel {
    done: NumAcc,
    now: NumAcc,
    morsel: usize,
}

impl PerMorsel {
    /// `false`: not a number, or an overflow.
    fn add(&mut self, morsel: usize, v: &Value) -> bool {
        if morsel != self.morsel {
            let now = std::mem::take(&mut self.now);
            if !self.done.merge(&now) {
                return false;
            }
            self.morsel = morsel;
        }
        self.now.add("SUMX", v).is_ok()
    }

    fn done(mut self, sum: bool) -> Option<Value> {
        let now = std::mem::take(&mut self.now);
        self.done.merge(&now).then(|| {
            if sum {
                self.done.sum()
            } else {
                self.done.average()
            }
        })
    }
}

/// The variables that `filters` read and that differ per combination.
fn varying(filters: &[Expr], vars: &Vars) -> Walked<Vec<(String, Arc<Vec<Value>>)>> {
    let mut found: Vec<(String, Arc<Vec<Value>>)> = Vec::new();
    let mut known = true;
    for e in filters {
        crate::syntax::for_each_expr(e, |x| {
            let ExprKind::VarRef(name) = &x.kind else {
                return;
            };
            match vars.iter().rev().find(|(n, _)| names_eq(n, name)) {
                Some((n, Some(Values::Each(v)))) => {
                    if !found.iter().any(|(f, _)| f == n) {
                        found.push((n.clone(), Arc::clone(v)));
                    }
                }
                Some((_, None)) => known = false,
                _ => {}
            }
        });
    }
    if known { Ok(found) } else { Err(Stop::General) }
}

/// Whether filters on `from` can change the visible rows of `table`.
fn reaches(graph: &RelationshipGraph, table: &str, from: &str) -> bool {
    names_eq(table, from)
        || graph
            .tree(table)
            .is_some_and(|tree| tree.nodes.iter().any(|n| names_eq(&n.table, from)))
}

/// A filter on `table[column]` that no expression makes.
fn mark(table: &str, column: &str) -> Filter {
    ColumnFilter::in_values(table, column, [Value::string("\u{1}\u{2}combination")]).into()
}

#[cfg(test)]
mod tests;
