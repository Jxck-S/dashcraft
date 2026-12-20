//! Dependency extraction for the refresh planner.

use std::collections::HashSet;

use pbi_model::Model;
use pbi_model::names::name_key;

use super::error::Result;
use super::interp::parse;
use crate::syntax::{Expr, Reference, parse_function_definition, reference_sites};

/// A model object an expression depends on.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Dependency {
    /// A whole table (`'Web Sessions'`, `RELATEDTABLE(Orders)`).
    Table(String),
    /// A column (`Orders[Store ID]`, or a bare `[Store ID]` resolved to a
    /// column).
    Column { table: String, column: String },
    /// A measure (`[Total Sales]`, `Orders[Total Sales]`).
    Measure(String),
    /// A user-defined function of the model (`Sales.Net(…)`).
    Function(String),
}

impl Dependency {
    fn key(&self) -> (u8, String, String) {
        match self {
            Dependency::Table(t) => (0, name_key(t), String::new()),
            Dependency::Column { table, column } => (1, name_key(table), name_key(column)),
            Dependency::Measure(m) => (2, name_key(m), String::new()),
            Dependency::Function(f) => (3, name_key(f), String::new()),
        }
    }

    /// The table this dependency belongs to (`None` for measures and
    /// functions).
    pub fn table(&self) -> Option<&str> {
        match self {
            Dependency::Table(t) | Dependency::Column { table: t, .. } => Some(t),
            Dependency::Measure(_) | Dependency::Function(_) => None,
        }
    }
}

/// Direct dependencies of a DAX expression, with model spelling. Bare
/// `[Name]` references resolve to a measure, else to the columns of that
/// name (all tables that have one, auto date/time's hidden tables aside).
/// Unknown references are kept as written.
pub fn dependencies(model: &Model, expr_src: &str) -> Result<Vec<Dependency>> {
    dependencies_in(model, None, expr_src)
}

/// Like [`dependencies`], resolving bare `[Column]` references against
/// `home_table` (the table of a calculated column or measure) first.
pub fn dependencies_in(
    model: &Model,
    home_table: Option<&str>,
    expr_src: &str,
) -> Result<Vec<Dependency>> {
    let expr = parse(expr_src)?;
    Ok(collect(model, home_table, &expr))
}

/// Dependencies including those of every measure and model function
/// reached (transitively, cycle-safe). Measures and functions whose
/// expression does not parse are skipped.
pub fn transitive_dependencies(
    model: &Model,
    home_table: Option<&str>,
    expr_src: &str,
) -> Result<Vec<Dependency>> {
    let mut out = dependencies_in(model, home_table, expr_src)?;
    let mut seen: HashSet<(u8, String, String)> = out.iter().map(Dependency::key).collect();
    let mut i = 0;
    while let Some(dep) = out.get(i).cloned() {
        i += 1;
        let reached = match dep {
            Dependency::Measure(name) => {
                let Some((table, measure)) = model.find_measure(&name) else {
                    continue;
                };
                let Ok(expr) = parse(&measure.expression) else {
                    continue;
                };
                collect(model, Some(&table.name), &expr)
            }
            Dependency::Function(name) => function_dependencies(model, &name),
            Dependency::Table(_) | Dependency::Column { .. } => continue,
        };
        for d in reached {
            if seen.insert(d.key()) {
                out.push(d);
            }
        }
    }
    Ok(out)
}

/// The direct dependencies of the body of model function `name`, without
/// its parameters (empty when it does not parse).
fn function_dependencies(model: &Model, name: &str) -> Vec<Dependency> {
    let Some(f) = model.function(name) else {
        return Vec::new();
    };
    let Ok(def) = parse_function_definition(&f.expression) else {
        return Vec::new();
    };
    let params: HashSet<String> = def.params.iter().map(|p| name_key(&p.name)).collect();
    collect(model, None, &def.body)
        .into_iter()
        .filter(|d| !matches!(d, Dependency::Table(t) if params.contains(&name_key(t))))
        .collect()
}

/// Whether DAX `expr_src` names `table` (`'T'`, `T[Column]`,
/// `T[Measure]`), directly or in a measure it reaches (transitively). Bare
/// `[Name]` references in `expr_src` do not count: in a calculated table's
/// expression they name the columns of the tables it iterates
/// (`ADDCOLUMNS(CALENDAR(…), "Year", YEAR([Date]))`).
pub fn refers_to_table(model: &Model, table: &str, expr_src: &str) -> Result<bool> {
    let expr = parse(expr_src)?;
    let key = name_key(table);
    let named = |t: &str| name_key(t) == key;
    let direct = reference_sites(&expr).into_iter().any(|(r, _)| match r {
        Reference::Table(t) | Reference::Column { table: t, .. } => named(&t),
        Reference::Measure(_) | Reference::Function(_) => false,
    });
    if direct {
        return Ok(true);
    }
    for dep in transitive_dependencies(model, None, expr_src)? {
        let reached = match dep {
            Dependency::Measure(name) => {
                let Some((home, measure)) = model.find_measure(&name) else {
                    continue;
                };
                let Ok(expr) = parse(&measure.expression) else {
                    continue;
                };
                collect(model, Some(&home.name), &expr)
            }
            Dependency::Function(name) => function_dependencies(model, &name),
            Dependency::Table(_) | Dependency::Column { .. } => continue,
        };
        if reached.iter().any(|d| d.table().is_some_and(named)) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn collect(model: &Model, home: Option<&str>, expr: &Expr) -> Vec<Dependency> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut push = |d: Dependency| {
        if seen.insert(d.key()) {
            out.push(d);
        }
    };
    for (r, _) in reference_sites(expr) {
        match r {
            Reference::Table(t) => {
                push(Dependency::Table(
                    model.table(&t).map_or(t, |mt| mt.name.clone()),
                ));
            }
            Reference::Column { table, column } => match model.table(&table) {
                Some(mt) => {
                    if let Some(c) = mt.column(&column) {
                        push(Dependency::Column {
                            table: mt.name.clone(),
                            column: c.name.clone(),
                        });
                    } else if let Some(m) = mt.measure(&column) {
                        push(Dependency::Measure(m.name.clone()));
                    } else {
                        push(Dependency::Column {
                            table: mt.name.clone(),
                            column,
                        });
                    }
                }
                None => push(Dependency::Column { table, column }),
            },
            Reference::Measure(name) => {
                if let Some((_, m)) = model.find_measure(&name) {
                    push(Dependency::Measure(m.name.clone()));
                    continue;
                }
                if let Some(h) = home
                    && let Some(mt) = model.table(h)
                    && let Some(c) = mt.column(&name)
                {
                    push(Dependency::Column {
                        table: mt.name.clone(),
                        column: c.name.clone(),
                    });
                    continue;
                }
                // Not auto date/time's hidden tables: iterating one names it,
                // which already is a dependency, and every local date table
                // has a `Date` column (`SELECTCOLUMNS(CALENDAR(…), "Day",
                // [Date])` would otherwise depend on them all, a cycle once
                // its table has one).
                for mt in model
                    .tables
                    .iter()
                    .filter(|t| !model.is_genuine_auto_date_table(t))
                {
                    if let Some(c) = mt.column(&name) {
                        push(Dependency::Column {
                            table: mt.name.clone(),
                            column: c.name.clone(),
                        });
                    }
                }
            }
            Reference::Function(name) => {
                if let Some(f) = model.function(&name) {
                    push(Dependency::Function(f.name.clone()));
                }
            }
        }
    }
    out
}
