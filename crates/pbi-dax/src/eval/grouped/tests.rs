//! How the one-pass evaluation counts its memory: it stops before the limit, so that the general
//! path can do the work, and gives everything back.

use std::collections::BTreeMap;
use std::sync::Arc;

use arrow::array::{ArrayRef, Int64Array, StringArray};
use arrow::record_batch::RecordBatch;
use pbi_engine::{Engine, EngineSnapshot, FilterContext, Value};
use pbi_model::{Column, ColumnRef, DataType, Model, Relationship, Table};

use super::Grouped;
use crate::eval::EvalOptions;
use crate::eval::context::Env;
use crate::eval::error::DaxError;
use crate::eval::interp::{Interp, parse};
use crate::eval::occurring::Occurring;

/// Rows of `Items`, whose names are long texts.
const ITEMS: i64 = 500;
const LENGTH: usize = 200;
/// A memory limit that nothing here reaches.
const PLENTY: usize = 64 << 20;

fn name(id: i64) -> String {
    format!("{id:0width$}", width = LENGTH)
}

fn load(engine: &mut Engine, table: &str, columns: Vec<(&str, ArrayRef)>) {
    let batch = RecordBatch::try_from_iter(columns).unwrap();
    engine.load_table(table, batch).unwrap();
}

fn model() -> (Model, Arc<EngineSnapshot>) {
    let mut items = Table::new("Items");
    items.columns = vec![
        Column::data("Id", DataType::Int64),
        Column::data("Name", DataType::String),
    ];
    let fact = |name: &str| {
        let mut fact = Table::new(name);
        fact.columns = vec![
            Column::data("Item", DataType::Int64),
            Column::data("Amount", DataType::Int64),
        ];
        fact
    };
    let to_items = |from: &str| {
        Relationship::new(
            from,
            ColumnRef::new(from, "Item"),
            ColumnRef::new("Items", "Id"),
        )
    };
    let model = Model {
        tables: vec![items, fact("Sales"), fact("Stock")],
        relationships: vec![to_items("Sales"), to_items("Stock")],
        ..Model::default()
    };
    let numbers = |of: &dyn Fn(i64) -> i64, n: i64| -> ArrayRef {
        Arc::new(Int64Array::from_iter_values((0..n).map(of)))
    };
    let mut engine = Engine::new(&model);
    let names: ArrayRef = Arc::new(StringArray::from_iter_values((0..ITEMS).map(name)));
    load(
        &mut engine,
        "Items",
        vec![("Id", numbers(&|n| n, ITEMS)), ("Name", names)],
    );
    for (table, rows) in [("Sales", 2 * ITEMS), ("Stock", 40 * ITEMS)] {
        let columns = vec![
            ("Item", numbers(&|n| n % ITEMS, rows)),
            ("Amount", numbers(&|n| n, rows)),
        ];
        load(&mut engine, table, columns);
    }
    let snapshot = engine.snapshot();
    (model, snapshot)
}

fn with_cap(cap: usize) -> EvalOptions {
    EvalOptions {
        memory_cap: Some(cap),
        ..EvalOptions::default()
    }
}

fn is_free(i: &Interp<'_>, cap: usize) -> bool {
    let _scope = i.memory_scope();
    i.charge_bytes(cap).is_ok()
}

#[test]
fn a_plan_that_does_not_fit_gives_its_memory_back() {
    let (model, snapshot) = model();
    let group = [
        ("Items".to_owned(), "Id".to_owned()),
        ("Items".to_owned(), "Name".to_owned()),
    ];
    let env = Env::new(FilterContext::new());
    let counted = parse("SUM(Sales[Amount]) + SUM(Stock[Amount])").unwrap();
    let mut planned = BTreeMap::new();
    for cap in (1..=40).map(|n| n * 50_000) {
        let i = Interp::with_options(&snapshot, &model, &with_cap(cap));
        let plan = Occurring::plan(&i, &env, &env.filter, &group, &[&counted]).unwrap();
        assert_eq!(plan.is_none(), is_free(&i, cap), "{cap}");
        planned.insert(cap, plan.is_some());
    }

    assert_eq!(
        planned.first_key_value().map(|(_, fits)| *fits),
        Some(false)
    );
    assert_eq!(planned.last_key_value().map(|(_, fits)| *fits), Some(true));
}

#[test]
fn many_combinations_with_few_groups_keep_their_values_under_a_small_limit() {
    let (model, snapshot) = model();
    let group = [("Items".to_owned(), "Id".to_owned())];
    let combos: Vec<Vec<Value>> = (0..50 * ITEMS)
        .map(|n| vec![Value::Integer(n % ITEMS)])
        .collect();
    let env = Env::new(FilterContext::new());
    let e = parse("SUM(Sales[Amount]) + SUM(Stock[Amount])").unwrap();
    let expected: Vec<Value> = (0..50 * ITEMS)
        .map(|n| n % ITEMS)
        .map(|id| Value::Integer(42 * id + (1 + 780) * ITEMS))
        .collect();
    let mut outcomes = Vec::new();
    for cap in [300_000, 4_000_000, PLENTY] {
        let i = Interp::with_options(&snapshot, &model, &with_cap(cap));
        let scope = i.memory_scope();
        let values = Grouped::new(&i, &group, &[0], &combos)
            .map_or(Ok(None), |grouped| grouped.evaluate(&i, &env, &e));
        drop(scope);
        assert!(is_free(&i, cap));
        outcomes.push(values.unwrap());
    }

    assert_eq!(outcomes, [None, Some(expected.clone()), Some(expected)]);
}

#[test]
fn a_combination_that_one_table_does_not_show_never_reaches_the_limit() {
    let (model, snapshot) = model();
    let i = Interp::with_options(&snapshot, &model, &with_cap(PLENTY));
    let group = [
        ("Items".to_owned(), "Id".to_owned()),
        ("Items".to_owned(), "Name".to_owned()),
    ];
    let env = Env::new(FilterContext::new());
    let counted = parse("SUM(Sales[Amount])").unwrap();
    let plan = Occurring::plan(&i, &env, &env.filter, &group, &[&counted]).unwrap();
    let many = (vec![0], vec![vec![Value::Integer(1)]; 10]);
    let shown = |id: i64| (vec![1], vec![vec![Value::string(name(id))]]);
    let among = |id: i64| {
        let tables = [many.clone(), shown(id)];
        plan.as_ref()
            .unwrap()
            .among(&i, 2, &[0, 1], &tables, 5)
            .unwrap()
    };

    assert_eq!(among(2), Some(Vec::new()));
    assert_eq!(among(1), None);
}

#[test]
fn combinations_of_a_free_column_count_before_they_are_made() {
    let (model, snapshot) = model();
    let i = Interp::with_options(&snapshot, &model, &with_cap(1 << 20));
    let group = [
        ("Items".to_owned(), "Id".to_owned()),
        ("Items".to_owned(), "Name".to_owned()),
    ];
    let env = Env::new(FilterContext::new());
    let counted = parse("CALCULATE(SUM(Sales[Amount]), REMOVEFILTERS(Items[Name]))").unwrap();
    let plan = Occurring::plan(&i, &env, &env.filter, &group, &[&counted]).unwrap();
    let among = |names: i64| {
        let ids = (0..ITEMS).map(|id| vec![Value::Integer(id)]).collect();
        let names = (0..names).map(|n| vec![Value::Integer(n)]).collect();
        let _scope = i.memory_scope();
        let tables = [(vec![0], ids), (vec![1], names)];
        let made = plan
            .as_ref()
            .unwrap()
            .among(&i, 2, &[0, 1], &tables, 1 << 20);
        made.map(|made| made.map(|rows| rows.len()))
    };

    assert_eq!(among(2).unwrap(), Some(2 * ITEMS as usize));
    assert!(matches!(among(ITEMS), Err(DaxError::MemoryLimit { .. })));
}

fn least_cap(run: impl Fn(&Interp<'_>) -> bool) -> usize {
    let (model, snapshot) = model();
    let fits = |cap: usize| run(&Interp::with_options(&snapshot, &model, &with_cap(cap)));
    let (mut too_little, mut enough) = (0, PLENTY);
    assert!(fits(enough));
    while enough - too_little > 1 << 14 {
        let cap = usize::midpoint(too_little, enough);
        if fits(cap) {
            enough = cap;
        } else {
            too_little = cap;
        }
    }
    enough
}

fn least_cap_among(measures: &[&str], names: i64) -> usize {
    least_cap(|i| {
        let group = [
            ("Items".to_owned(), "Id".to_owned()),
            ("Items".to_owned(), "Name".to_owned()),
        ];
        let env = Env::new(FilterContext::new());
        let measures: Vec<_> = measures.iter().map(|m| parse(m).unwrap()).collect();
        let measures: Vec<_> = measures.iter().collect();
        let Ok(Some(plan)) = Occurring::plan(i, &env, &env.filter, &group, &measures) else {
            return false;
        };
        let ids = (0..ITEMS).map(|id| vec![Value::Integer(id)]).collect();
        let names = (0..names).map(|n| vec![Value::Integer(n)]).collect();
        let tables = [(vec![0], ids), (vec![1], names)];
        plan.among(i, 2, &[0, 1], &tables, 1 << 20).is_ok()
    })
}

#[test]
fn combinations_of_two_measures_count_once() {
    let sales = "CALCULATE(SUM(Sales[Amount]), REMOVEFILTERS(Items[Name]))";
    let stock = "CALCULATE(SUM(Stock[Amount]), REMOVEFILTERS(Items[Name]))";

    let one = least_cap_among(&[sales], 20);
    let both = least_cap_among(&[sales, stock], 20);

    assert!(both < one + one / 4, "{both} against {one}");
}

#[test]
fn the_made_combinations_count_together_with_what_they_are_made_from() {
    let sales = "CALCULATE(SUM(Sales[Amount]), REMOVEFILTERS(Items[Name]))";
    let found = size_of::<Vec<usize>>() + 2 * size_of::<usize>();
    let made = size_of::<Vec<Value>>() + 2 * size_of::<Value>();

    assert!(least_cap_among(&[sales], 20) >= 20 * ITEMS as usize * (found + made));
}
