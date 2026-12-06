//! Tests for DAX evaluation memory budget enforcement (`EvalContext::with_memory_cap`).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use arrow::array::{ArrayRef, Int64Array, StringArray};
use arrow::record_batch::RecordBatch;
use pbi_dax::{DaxError, EvalContext};
use pbi_engine::{Engine, Value};
use pbi_model::{Column, DataType, Measure, Model, Table};

fn sample_engine() -> (Model, Engine) {
    let mut t = Table::new("Items");
    t.columns = vec![
        Column::data("Id", DataType::Int64),
        Column::data("Name", DataType::String),
        Column::data("Val", DataType::Int64),
    ];
    t.measures = vec![Measure::new("Total", "SUM(Items[Val])")];
    let model = Model {
        tables: vec![t],
        ..Model::default()
    };
    let n = 400i64;
    let ids: Vec<i64> = (1..=n).collect();
    let names: Vec<String> = (1..=n).map(|i| format!("item_{i:04}")).collect();
    let vals: Vec<i64> = (1..=n).map(|i| i % 10).collect();
    let batch = RecordBatch::try_from_iter([
        ("Id", Arc::new(Int64Array::from(ids)) as ArrayRef),
        ("Name", Arc::new(StringArray::from(names)) as ArrayRef),
        ("Val", Arc::new(Int64Array::from(vals)) as ArrayRef),
    ])
    .unwrap();
    let mut engine = Engine::new(&model);
    engine.load_table("Items", batch).unwrap();
    (model, engine)
}

#[test]
fn memory_cap_stops_runaway_crossjoin_and_iferror_cannot_hide_it() {
    let (model, engine) = sample_engine();
    let snap = engine.snapshot();
    // 400 x 400 = 160_000 rows x 6 cols exceeds a 256 KiB intermediate budget.
    let ctx = EvalContext::new(snap, Arc::new(model)).with_memory_cap(256 * 1024);

    let err = ctx
        .evaluate_table("CROSSJOIN(SELECTCOLUMNS(Items, \"A\", Items[Name]), SELECTCOLUMNS(Items, \"B\", Items[Id]))")
        .unwrap_err();
    assert!(
        matches!(err, DaxError::MemoryLimit { .. }),
        "expected MemoryLimit, got {err:?}"
    );

    // IFERROR must not swallow a fatal memory cap failure.
    let err_if = ctx
        .evaluate_scalar("IFERROR(COUNTROWS(CROSSJOIN(SELECTCOLUMNS(Items, \"A\", Items[Name]), SELECTCOLUMNS(Items, \"B\", Items[Id]))), -1)")
        .unwrap_err();
    assert!(
        matches!(err_if, DaxError::MemoryLimit { .. }),
        "IFERROR must not hide MemoryLimit, got {err_if:?}"
    );
}

#[test]
fn memory_cap_refunds_temporaries_across_iterator_rows() {
    let (model, engine) = sample_engine();
    let snap = engine.snapshot();
    // Iterating 400 rows where each step creates a temporary string fits in 64 KiB if refunded.
    let ctx = EvalContext::new(snap, Arc::new(model)).with_memory_cap(64 * 1024);
    let val = ctx
        .evaluate_scalar("SUMX(Items, LEN(REPT(Items[Name], 20)))")
        .unwrap();
    assert_eq!(val, Value::Integer(400 * 9 * 20));

    // Accumulating the strings via CONCATENATEX (~72 KiB) must still hit the 64 KiB cap.
    let err_cat = ctx
        .evaluate_scalar("CONCATENATEX(Items, REPT(Items[Name], 20))")
        .unwrap_err();
    assert!(matches!(err_cat, DaxError::MemoryLimit { .. }));

    // try_to_record_batch rejects materialization over a small cap before allocating.
    let vt = ctx.evaluate_table("Items").unwrap();
    assert!(matches!(
        pbi_dax::try_to_record_batch(&vt, 64),
        Err(DaxError::MemoryLimit { .. })
    ));
}
