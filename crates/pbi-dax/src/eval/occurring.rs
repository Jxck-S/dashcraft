//! Which value combinations `SUMMARIZECOLUMNS` can leave out before it evaluates
//! anything: those for which every counted expression is provably BLANK.
//!
//! The general path evaluates every expression for the cross product of the
//! group tables' values. Most measures are BLANK for a combination that has no
//! rows in the fact table they read, so [`Occurring::plan`] looks for those fact
//! tables ("drivers"): a set of tables such that an expression is BLANK whenever
//! none of them has a visible row. Only the combinations that occur in a driver
//! are evaluated then; the others would be dropped as empty rows.
//!
//! Filters on other columns may be widened, so the drivers' combinations are
//! collected over all of their rows.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use pbi_engine::{FilterContext, Value, ValueKey};
use pbi_model::ColumnRef;
use pbi_model::names::{name_key, names_eq};

use super::budget::{key_heap_bytes, value_heap_bytes};
use super::compared::OF_COLUMN;
use super::context::Env;
use super::error::Result;
use super::functions;
use super::interp::Interp;
use crate::syntax::{BinaryOp, Expr, ExprKind, UnaryOp};

/// Deepest expression (measures included) that is examined.
const MAX_DEPTH: usize = 48;

/// Time intelligence functions whose first argument is the filtered date column.
const DATES_OF: &[&str] = &[
    "DATEADD",
    "DATESBETWEEN",
    "DATESINPERIOD",
    "DATESMTD",
    "DATESQTD",
    "DATESWTD",
    "DATESYTD",
    "ENDOFMONTH",
    "ENDOFQUARTER",
    "ENDOFWEEK",
    "ENDOFYEAR",
    "FIRSTDATE",
    "LASTDATE",
    "NEXTDAY",
    "NEXTMONTH",
    "NEXTQUARTER",
    "NEXTWEEK",
    "NEXTYEAR",
    "PARALLELPERIOD",
    "PREVIOUSDAY",
    "PREVIOUSMONTH",
    "PREVIOUSQUARTER",
    "PREVIOUSWEEK",
    "PREVIOUSYEAR",
    "SAMEPERIODLASTYEAR",
    "STARTOFMONTH",
    "STARTOFQUARTER",
    "STARTOFWEEK",
    "STARTOFYEAR",
];

/// Tables whose lack of visible rows makes an expression BLANK, each with the positions of the
/// group columns that a `CALCULATE` around it stops filtering. An empty list: always BLANK.
type Drivers = Vec<(String, Vec<usize>)>;

/// The combinations of the group columns that occur in the driver tables.
pub(crate) struct Occurring {
    parts: Vec<Part>,
}

/// Per key the positions of the shown value rows that have it.
type Ranks = HashMap<Vec<ValueKey>, Vec<usize>>;

/// The combinations of some of the group columns.
struct Part {
    /// Positions of those columns, ascending.
    of: Vec<usize>,
    combos: HashSet<Vec<ValueKey>>,
}

impl Occurring {
    /// The drivers of all of `counted`; `None`: one of them can have a value without rows.
    fn drivers(
        i: &Interp<'_>,
        env: &Env,
        fctx: &FilterContext,
        group: &[(String, String)],
        counted: &[&Expr],
    ) -> Option<Drivers> {
        if !i.fast_paths
            || counted.is_empty()
            || group.is_empty()
            || !env.rows.is_empty()
            || fctx.has_relationship_overrides()
            || i.calc_groups_may_apply(fctx, group.iter().map(|(t, _)| t.as_str()))
            || counted.iter().any(|e| i.names_calc_group(e))
        {
            return None;
        }
        let proof = Proof {
            i,
            env,
            group,
            overrides: FilterContext::default(),
            free: Vec::new(),
            checked: Checked::default(),
        };
        let mut drivers = Drivers::new();
        for e in counted {
            let more = proof.blank_without(e, &mut Vec::new(), None, false, 0)?;
            add(&mut drivers, more);
        }
        Some(drivers)
    }

    /// Collects the combinations that occur; `None`: every combination has to be evaluated.
    pub(crate) fn plan(
        i: &Interp<'_>,
        env: &Env,
        fctx: &FilterContext,
        group: &[(String, String)],
        counted: &[&Expr],
    ) -> Result<Option<Self>> {
        let Some(drivers) = Self::drivers(i, env, fctx, group, counted) else {
            return Ok(None);
        };
        let planning = i.memory_scope();
        let mut kept = 0usize;
        let mut parts: Vec<Part> = Vec::new();
        for (table, free) in &drivers {
            i.check_cancel()?;
            let _index = i.memory_scope();
            let of: Vec<usize> = (0..group.len()).filter(|p| !free.contains(p)).collect();
            let refs: Vec<ColumnRef> = of
                .iter()
                .filter_map(|p| group.get(*p))
                .map(|(t, c)| ColumnRef::new(t.as_str(), c.as_str()))
                .collect();
            if refs.is_empty() {
                return Ok(None);
            }
            let Ok(visible) = i.snapshot.visible_shared(&FilterContext::default(), table) else {
                return Ok(None);
            };
            let Ok((rows, _)) = i.group_index(table, &refs, &visible.rows) else {
                return Ok(None);
            };
            let text: usize = rows.values().iter().flatten().map(value_heap_bytes).sum();
            let of_combo = size_of::<Vec<ValueKey>>() + refs.len() * size_of::<ValueKey>();
            let bytes = text.saturating_add(rows.len().saturating_mul(of_combo));
            if i.charge_bytes(bytes).is_err() {
                return Ok(None);
            }
            let at = parts.iter().position(|p| p.of == of).unwrap_or_else(|| {
                let combos = HashSet::new();
                parts.push(Part { of, combos });
                parts.len() - 1
            });
            let mut added = 0usize;
            for combo in rows.values() {
                let combo: Vec<ValueKey> = combo.iter().map(ValueKey::from).collect();
                let text: usize = combo.iter().map(key_heap_bytes).sum();
                if parts.get_mut(at).is_some_and(|p| p.combos.insert(combo)) {
                    added = added.saturating_add(of_combo).saturating_add(text);
                }
            }
            if i.set_scope_retained(added).is_err() {
                return Ok(None);
            }
            kept = kept.saturating_add(added);
        }
        i.set_scope_retained(kept)?;
        drop(planning);
        Ok(Some(Self { parts }))
    }

    /// The occurring combinations of what each table shows (positions of its columns among the
    /// `width` group columns, and their values), in the order of the cross product.
    pub(crate) fn among(
        &self,
        i: &Interp<'_>,
        width: usize,
        kept: &[usize],
        tables: &[(Vec<usize>, Vec<Vec<Value>>)],
        limit: usize,
    ) -> Result<Option<Vec<Vec<Value>>>> {
        if tables.iter().any(|(_, shown)| shown.is_empty()) {
            return Ok(Some(Vec::new()));
        }
        if kept.len() < width {
            let _scope = i.memory_scope();
            let mut left_over = Vec::with_capacity(tables.len());
            for (positions, shown) in tables {
                let (at, left): (Vec<usize>, Vec<usize>) = positions
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| kept.contains(p))
                    .unzip();
                if left.is_empty() {
                    continue;
                }
                let of_row = 2 * size_of::<Vec<Value>>()
                    + at.len() * (size_of::<Value>() + size_of::<ValueKey>());
                let of_left = size_of::<Vec<Value>>() + at.len() * size_of::<Value>();
                let _table = i.memory_scope();
                let mut seen = HashSet::new();
                let mut distinct = Vec::new();
                for v in shown {
                    let key = key_at(v, &at);
                    let text: usize = key.iter().map(key_heap_bytes).sum();
                    if seen.insert(key) {
                        i.charge_bytes(of_row + text)?;
                        distinct.push(at.iter().filter_map(|a| v.get(*a).cloned()).collect());
                    }
                }
                i.set_scope_retained(distinct.len().saturating_mul(of_left))?;
                left_over.push((left, distinct));
            }
            let rows = self.combine(i, width, kept, &left_over, limit)?;
            let made = rows.as_ref().map_or(0, Vec::len);
            i.set_scope_retained(made.saturating_mul(bytes_of_row(width)))?;
            return Ok(rows);
        }
        self.combine(i, width, kept, tables, limit)
    }

    /// [`Self::among`] for columns that are all kept. `None`: more than `limit` combinations.
    fn combine(
        &self,
        i: &Interp<'_>,
        width: usize,
        kept: &[usize],
        tables: &[(Vec<usize>, Vec<Vec<Value>>)],
        limit: usize,
    ) -> Result<Option<Vec<Vec<Value>>>> {
        let _scope = i.memory_scope();
        let of_row = 2 * size_of::<Vec<usize>>() + 2 * tables.len() * size_of::<usize>();
        for (positions, shown) in tables {
            let of_key = size_of::<(Vec<ValueKey>, Vec<usize>, usize)>()
                + positions.len() * size_of::<ValueKey>();
            let text: usize = shown.iter().flatten().map(value_heap_bytes).sum();
            i.charge_bytes(shown.len().saturating_mul(of_key).saturating_add(text))?;
        }
        let mut found: HashSet<Vec<usize>> = HashSet::new();
        for part in &self.parts {
            let ranks: Vec<(Vec<usize>, Ranks)> = tables
                .iter()
                .map(|(positions, shown)| {
                    let (own, at): (Vec<usize>, Vec<usize>) = positions
                        .iter()
                        .enumerate()
                        .filter_map(|(own, p)| Some((own, part.of.iter().position(|x| x == p)?)))
                        .unzip();
                    let mut ranks = Ranks::new();
                    for (rank, v) in shown.iter().enumerate() {
                        ranks.entry(key_at(v, &own)).or_default().push(rank);
                    }
                    (at, ranks)
                })
                .collect();
            let of: Vec<usize> = (0..part.of.len())
                .filter(|at| part.of.get(*at).is_some_and(|p| kept.contains(p)))
                .collect();
            let of_seen = size_of::<Vec<&ValueKey>>() + of.len() * size_of::<&ValueKey>();
            let _part = i.memory_scope();
            let known = found.len();
            let mut seen = HashSet::new();
            for combo in &part.combos {
                if of.len() < part.of.len() {
                    let own: Vec<_> = of.iter().filter_map(|at| combo.get(*at)).collect();
                    if !seen.insert(own) {
                        continue;
                    }
                    i.charge_bytes(of_seen)?;
                }
                let matching: Option<Vec<&Vec<usize>>> = ranks
                    .iter()
                    .map(|(at, ranks)| {
                        let key: Vec<ValueKey> =
                            at.iter().filter_map(|a| combo.get(*a).cloned()).collect();
                        ranks.get(&key)
                    })
                    .collect();
                let Some(matching) = matching else {
                    continue;
                };
                let expanded = matching
                    .iter()
                    .fold(1usize, |n, ranks| n.saturating_mul(ranks.len()));
                if expanded > limit {
                    return Ok(None);
                }
                let before = found.len();
                let expansion = i.memory_scope();
                i.charge_bytes(expanded.saturating_mul(of_row))?;
                let mut rows: Vec<Vec<usize>> = vec![Vec::with_capacity(tables.len())];
                for ranks in matching {
                    rows = rows
                        .iter()
                        .flat_map(|row| {
                            ranks.iter().map(|rank| {
                                let mut row = row.clone();
                                row.push(*rank);
                                row
                            })
                        })
                        .collect();
                }
                found.extend(rows);
                drop(expansion);
                i.charge_bytes((found.len() - before).saturating_mul(of_row))?;
                if found.len() > limit {
                    return Ok(None);
                }
            }
            i.set_scope_retained((found.len() - known).saturating_mul(of_row))?;
        }
        let mut found: Vec<Vec<usize>> = found.into_iter().collect();
        found.sort_unstable();
        let of_out = found.len().saturating_mul(bytes_of_row(width));
        i.charge_bytes(of_out)?;
        let rows = found
            .into_iter()
            .map(|at| {
                let mut row = vec![Value::Blank; width];
                for ((positions, shown), rank) in tables.iter().zip(at) {
                    for (p, v) in positions.iter().zip(shown.get(rank).into_iter().flatten()) {
                        if let Some(slot) = row.get_mut(*p) {
                            *slot = v.clone();
                        }
                    }
                }
                row
            })
            .collect();
        i.set_scope_retained(of_out)?;
        Ok(Some(rows))
    }
}

/// Bytes of one combination of `width` columns, without its text.
fn bytes_of_row(width: usize) -> usize {
    size_of::<Vec<Value>>() + width * size_of::<Value>()
}

/// The keys of the values at `positions`.
fn key_at(combo: &[Value], positions: &[usize]) -> Vec<ValueKey> {
    positions
        .iter()
        .filter_map(|p| combo.get(*p).map(ValueKey::from))
        .collect()
}

/// Adds the drivers that `to` lacks.
fn add(to: &mut Drivers, more: Drivers) {
    for (t, free) in more {
        if !to.iter().any(|(x, f)| names_eq(x, &t) && *f == free) {
            to.push((t, free));
        }
    }
}

/// BLANK when both are.
fn both(a: Option<Drivers>, b: Option<Drivers>) -> Option<Drivers> {
    let mut all = a?;
    add(&mut all, b?);
    Some(all)
}

/// BLANK when one of them is: the one that fewer group columns stop filtering.
fn either(a: Option<Drivers>, b: Option<Drivers>) -> Option<Drivers> {
    let free = |d: &Drivers| d.iter().map(|(_, free)| free.len()).max();
    match (a, b) {
        (Some(a), Some(b)) => Some(if free(&b) < free(&a) { b } else { a }),
        (a, b) => a.or(b),
    }
}

/// Variables in scope, innermost last; `None`: not provably BLANK.
type Vars = Vec<(String, Option<Drivers>)>;

/// A measure (home table, name, query-defined), whether a row context surrounds it, and the
/// free group columns.
type Examined = (String, String, bool, bool, Vec<usize>);

/// The measures examined so far; `None` also while one is being examined.
type Checked = Rc<RefCell<HashMap<Examined, Option<Drivers>>>>;

/// Looks for the drivers of an expression.
struct Proof<'a, 'i> {
    i: &'a Interp<'i>,
    env: &'a Env,
    group: &'a [(String, String)],
    /// Only the relationship overrides count.
    overrides: FilterContext,
    /// Group columns that a surrounding `CALCULATE` stops filtering, ascending.
    free: Vec<usize>,
    checked: Checked,
}

impl Proof<'_, '_> {
    /// `table` as the driver, when every other group column filters it along the model's own
    /// relationships.
    fn driver(&self, table: &str) -> Option<Drivers> {
        let name = self.i.snapshot.table(table).ok()?.name().to_owned();
        let base = self.i.snapshot.graph();
        let graph = self.i.snapshot.graph_for(&self.overrides);
        self.group
            .iter()
            .enumerate()
            .filter(|(p, _)| !self.free.contains(p))
            .all(|(_, (t, _))| {
                graph.filters_follow_expanded_path(&name, t)
                    && graph.expanded_path(&name, t) == base.expanded_path(&name, t)
            })
            .then(|| vec![(name, self.free.clone())])
    }

    /// The name of a stored table that `e` refers to.
    fn stored<'e>(&self, e: &'e Expr) -> Option<&'e str> {
        match &e.unparen().kind {
            ExprKind::TableRef { name }
                if !self.i.query_tables.contains_key(&name_key(name))
                    && self.i.snapshot.table(name).is_ok() =>
            {
                Some(name)
            }
            _ => None,
        }
    }

    /// Tables whose lack of visible rows makes `e` BLANK. `home` is the table of the measure
    /// being read, `in_row` whether an iterator surrounds `e`.
    fn blank_without(
        &self,
        e: &Expr,
        vars: &mut Vars,
        home: Option<&str>,
        in_row: bool,
        depth: usize,
    ) -> Option<Drivers> {
        if depth > MAX_DEPTH {
            return None;
        }
        let next = depth + 1;
        match &e.unparen().kind {
            ExprKind::VarRef(name) => vars
                .iter()
                .rev()
                .find(|(n, _)| names_eq(n, name))
                .and_then(|(_, d)| d.clone()),
            ExprKind::Var { bindings, body } => {
                let outer = vars.len();
                for b in bindings {
                    let d = self.blank_without(&b.expr, vars, home, in_row, next);
                    vars.push((b.name.clone(), d));
                }
                let out = self.blank_without(body, vars, home, in_row, next);
                vars.truncate(outer);
                out
            }
            ExprKind::Unary { op, expr } if *op != UnaryOp::Not => {
                self.blank_without(expr, vars, home, in_row, next)
            }
            ExprKind::Binary { op, lhs, rhs } => {
                let left = self.blank_without(lhs, vars, home, in_row, next);
                match op {
                    BinaryOp::Mul => {
                        either(left, self.blank_without(rhs, vars, home, in_row, next))
                    }
                    BinaryOp::Div => left,
                    BinaryOp::Add | BinaryOp::Sub => {
                        both(left, self.blank_without(rhs, vars, home, in_row, next))
                    }
                    _ => None,
                }
            }
            ExprKind::ColumnRef { table, column } => {
                if in_row && table.is_none() && self.names_a_column(column) {
                    return None;
                }
                let m = self.i.find_measure(table.as_deref(), column).ok()??;
                if self.i.measure_on_stack(&m.name) || self.i.names_calc_group(&m.expr) {
                    return None;
                }
                let of = (
                    name_key(&m.table),
                    name_key(&m.name),
                    m.query,
                    in_row,
                    self.free.clone(),
                );
                if let Some(known) = self.checked.borrow().get(&of) {
                    return known.clone();
                }
                self.checked.borrow_mut().insert(of.clone(), None);
                let out =
                    self.blank_without(&m.expr, &mut Vec::new(), Some(&m.table), in_row, next);
                self.checked.borrow_mut().insert(of, out.clone());
                out
            }
            ExprKind::Call { name, args, .. } if !self.i.is_udf(name) => {
                self.call(name, args, vars, home, in_row, next)
            }
            _ => None,
        }
    }

    fn names_a_column(&self, name: &str) -> bool {
        self.i
            .model
            .tables
            .iter()
            .any(|t| t.columns.iter().any(|c| names_eq(&c.name, name)))
    }

    fn call(
        &self,
        name: &str,
        args: &[Expr],
        vars: &mut Vars,
        home: Option<&str>,
        in_row: bool,
        depth: usize,
    ) -> Option<Drivers> {
        match (name, args) {
            ("BLANK", []) => Some(Drivers::new()),
            (
                "SUM"
                | "MIN"
                | "MAX"
                | "AVERAGE"
                | "COUNT"
                | "COUNTA"
                | "DISTINCTCOUNT"
                | "DISTINCTCOUNTNOBLANK",
                [column],
            ) => {
                let ExprKind::ColumnRef {
                    table: Some(table),
                    column,
                } = &column.unparen().kind
                else {
                    return None;
                };
                let (table, _) = self.i.resolve_column(self.env, Some(table), column).ok()?;
                self.driver(&table)
            }
            ("COUNTROWS", []) => self.driver(home?),
            ("COUNTROWS", [table]) => self.rows_of(table),
            ("SUMX" | "AVERAGEX" | "MINX" | "MAXX" | "COUNTX", [table, body]) => {
                self.rows_of(table).or_else(|| {
                    self.keeps_to_visible(table)
                        .then(|| self.blank_without(body, vars, home, true, depth))?
                })
            }
            // Without rows the denominator is BLANK too, and that gives the alternate result.
            ("DIVIDE", [lhs, _, alternate]) => both(
                self.blank_without(lhs, vars, home, in_row, depth),
                self.blank_without(alternate, vars, home, in_row, depth),
            ),
            ("DIVIDE", [lhs, _]) | ("ROUND" | "ROUNDUP" | "ROUNDDOWN", [lhs, _]) => {
                self.blank_without(lhs, vars, home, in_row, depth)
            }
            ("ABS" | "INT", [value]) => self.blank_without(value, vars, home, in_row, depth),
            ("DATEDIFF", [from, to, _]) => either(
                self.blank_without(from, vars, home, in_row, depth),
                self.blank_without(to, vars, home, in_row, depth),
            ),
            ("IF", [_, results @ ..]) if !results.is_empty() => {
                self.all_blank(results.iter(), vars, home, in_row, depth)
            }
            ("SWITCH", [_, rest @ ..]) if rest.len() > 1 => {
                let otherwise = (rest.len() % 2 == 1).then(|| rest.last()).flatten();
                let results = rest.as_chunks().0.iter().map(|[_, result]| result);
                self.all_blank(results.chain(otherwise), vars, home, in_row, depth)
            }
            ("COALESCE", [_, ..]) => self.all_blank(args.iter(), vars, home, in_row, depth),
            ("CALCULATE", [value, filters @ ..]) => {
                let (overrides, filters): (Vec<&Expr>, Vec<&Expr>) =
                    filters.iter().partition(|f| {
                        matches!(f.as_call(), Some(("CROSSFILTER" | "USERELATIONSHIP", _)))
                    });
                let mut free = self.free.clone();
                if !filters.iter().all(|f| self.replaced(f, &mut free)) {
                    return None;
                }
                free.sort_unstable();
                free.dedup();
                if overrides.is_empty() {
                    return Proof {
                        overrides: self.overrides.clone(),
                        free,
                        checked: Rc::clone(&self.checked),
                        ..*self
                    }
                    .blank_without(value, vars, home, in_row, depth);
                }
                let overrides: Vec<Expr> = overrides.into_iter().cloned().collect();
                let set = self
                    .i
                    .collect_filter_args(self.env, &overrides, "CALCULATE")
                    .ok()?;
                Proof {
                    overrides: self.i.apply_filter_args(&self.overrides, set),
                    free,
                    checked: Checked::default(),
                    ..*self
                }
                .blank_without(value, vars, home, in_row, depth)
            }
            _ => None,
        }
    }

    /// The drivers of all of `results`.
    fn all_blank<'e>(
        &self,
        results: impl Iterator<Item = &'e Expr>,
        vars: &mut Vars,
        home: Option<&str>,
        in_row: bool,
        depth: usize,
    ) -> Option<Drivers> {
        let mut all = Drivers::new();
        for e in results {
            add(&mut all, self.blank_without(e, vars, home, in_row, depth)?);
        }
        Some(all)
    }

    /// The driver of a table expression that is empty when a stored table shows no rows.
    fn rows_of(&self, e: &Expr) -> Option<Drivers> {
        if let Some(name) = self.stored(e) {
            return self.driver(name);
        }
        match e.as_call()? {
            ("FILTER", [table, _]) => self.rows_of(table),
            // `VALUES` can also list the blank row, which no row of the table stands for.
            ("VALUES", [table])
                if (self.stored(table))
                    .is_some_and(|t| self.i.snapshot.graph().has_blank_row(t)) =>
            {
                None
            }
            ("VALUES" | "DISTINCT", [table]) => self.rows_of(table),
            _ => None,
        }
    }

    /// Whether a table expression lists only rows and values that the filter context shows.
    fn keeps_to_visible(&self, e: &Expr) -> bool {
        if self.stored(e).is_some() {
            return true;
        }
        match e.as_call() {
            Some(("FILTER", [table, _])) => self.keeps_to_visible(table),
            Some(("VALUES" | "DISTINCT", [of])) => {
                self.stored(of).is_some()
                    || matches!(
                        &of.unparen().kind,
                        ExprKind::ColumnRef { table: Some(_), .. }
                    )
            }
            Some(("SUMMARIZE", [table, columns @ ..])) => {
                self.stored(table).is_some()
                    && columns.iter().all(|c| {
                        matches!(
                            &c.unparen().kind,
                            ExprKind::ColumnRef { table: Some(_), .. }
                        )
                    })
            }
            _ => false,
        }
    }

    /// Whether a `CALCULATE` filter only stops the filters on known group columns, which are
    /// added to `free`; a superset is safe.
    fn replaced(&self, e: &Expr, free: &mut Vec<usize>) -> bool {
        match e.as_call() {
            Some((name, _)) if self.i.is_udf(name) => false,
            // It only adds to the filters there are.
            Some(("KEEPFILTERS", [_])) => true,
            Some(("ALL" | "REMOVEFILTERS" | "ALLNOBLANKROW" | "ALLSELECTED", of))
                if !of.is_empty() =>
            {
                of.iter()
                    .all(|c| self.replaced_table(c, free) || self.replaced_column(c, free))
            }
            Some((name, [table, ..])) if self.replaced_by_rows(name, table, e, free) => true,
            _ if matches!(e.unparen().kind, ExprKind::VarRef(_)) => false,
            _ => self.replaced_by_condition(e, free),
        }
    }

    fn replaced_table(&self, e: &Expr, free: &mut Vec<usize>) -> bool {
        let Some(table) = self.stored(e) else {
            return false;
        };
        let graph = self.i.snapshot.graph();
        let reached = |t: &str| names_eq(t, table) || graph.expanded_path(table, t).is_some();
        free.extend(self.positions(|t, _| reached(t)));
        true
    }

    fn replaced_column(&self, e: &Expr, free: &mut Vec<usize>) -> bool {
        let ExprKind::ColumnRef {
            table: Some(table),
            column,
        } = &e.unparen().kind
        else {
            return false;
        };
        self.replaced_by_column(table, column, free)
    }

    fn replaced_by_column(&self, table: &str, column: &str, free: &mut Vec<usize>) -> bool {
        if self.i.query_tables.contains_key(&name_key(table))
            || !self
                .i
                .find_measure(Some(table), column)
                .is_ok_and(|m| m.is_none())
        {
            return false;
        }
        let whole = self.i.is_date_key(table, column);
        free.extend(self.positions(|t, c| names_eq(t, table) && (whole || names_eq(c, column))));
        true
    }

    fn positions(&self, of: impl Fn(&str, &str) -> bool) -> Vec<usize> {
        let group = self.group.iter().enumerate();
        group
            .filter(|(_, (t, c))| of(t, c))
            .map(|(p, _)| p)
            .collect()
    }

    /// [`Self::replaced`] for a function that gives a table.
    fn replaced_by_rows(&self, name: &str, first: &Expr, e: &Expr, free: &mut Vec<usize>) -> bool {
        let Some((_, args)) = e.unparen().as_call().filter(|_| !self.i.is_udf(name)) else {
            return false;
        };
        match name {
            "VALUES" | "DISTINCT" | "ALL" | "ALLSELECTED" if !args.is_empty() => args
                .iter()
                .all(|c| self.replaced_table(c, free) || self.replaced_column(c, free)),
            "TREATAS" => {
                args.len() > 1 && args.iter().skip(1).all(|c| self.replaced_column(c, free))
            }
            "FILTER" => {
                self.replaced_table(first, free)
                    || matches!(first.unparen().as_call(), Some((name, [table, ..]))
                        if self.replaced_by_rows(name, table, first, free))
            }
            _ if DATES_OF.contains(&name) => {
                if let ExprKind::ColumnRef {
                    table: Some(of), ..
                } = &first.unparen().kind
                {
                    free.extend(self.positions(|t, _| names_eq(t, of)));
                }
                self.replaced_column(first, free)
            }
            _ => false,
        }
    }

    /// Whether `e` is a true/false condition on columns of one table (another one is an error,
    /// which has to be reported). It filters the columns it compares, and not those that an
    /// aggregation in it reads.
    fn replaced_by_condition(&self, e: &Expr, free: &mut Vec<usize>) -> bool {
        let mut compared = Vec::new();
        self.compares(e, &mut compared)
            && compared
                .first()
                .is_some_and(|(of, _)| compared.iter().all(|(table, _)| names_eq(of, table)))
            && compared
                .into_iter()
                .all(|(table, column)| self.replaced_by_column(table, column, free))
    }

    /// Whether `e` only has functions of values, columns (which go to `compared`) and
    /// aggregations of a column or of the rows of a table.
    fn compares<'e>(&self, e: &'e Expr, compared: &mut Vec<(&'e str, &'e str)>) -> bool {
        match &e.kind {
            ExprKind::ColumnRef {
                table: Some(table),
                column,
            } => {
                compared.push((table, column));
                return true;
            }
            ExprKind::ColumnRef { table: None, .. }
            | ExprKind::TableRef { .. }
            | ExprKind::Var { .. } => return false,
            ExprKind::Call { name, .. } if self.i.is_udf(name) => return false,
            ExprKind::Call { name, args, .. } => match (name.as_str(), args.as_slice()) {
                ("COUNTROWS", [of]) => {
                    return matches!(of.unparen().kind, ExprKind::TableRef { .. });
                }
                (name, [of]) if OF_COLUMN.contains(&name) => {
                    return matches!(
                        of.unparen().kind,
                        ExprKind::ColumnRef { table: Some(_), .. }
                    );
                }
                (name, _) if !functions::takes_values(name) => return false,
                _ => {}
            },
            _ => {}
        }
        e.children().into_iter().all(|e| self.compares(e, compared))
    }
}
