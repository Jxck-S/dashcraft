//! Tests for storage buffer byte accounting and shared visibility mask memoization.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use arrow::array::{ArrayRef, Int64Array, StringArray};
use arrow::record_batch::RecordBatch;
use pbi_engine::{ColumnFilter, Engine, FilterContext, RowSet, TableFilter, Value};
use pbi_model::{Column, DataType, Model, Table};

fn sample_model() -> (Model, Engine) {
    let mut t = Table::new("Sales");
    t.columns = vec![
        Column::data("Region", DataType::String),
        Column::data("Amount", DataType::Int64),
    ];
    let model = Model {
        tables: vec![t],
        ..Model::default()
    };
    let batch = RecordBatch::try_from_iter([
        (
            "Region",
            Arc::new(StringArray::from(vec!["North", "South", "East", "West"])) as ArrayRef,
        ),
        (
            "Amount",
            Arc::new(Int64Array::from(vec![10, 20, 30, 40])) as ArrayRef,
        ),
    ])
    .unwrap();
    let mut engine = Engine::new(&model);
    engine.load_table("Sales", batch).unwrap();
    (model, engine)
}

#[test]
fn storage_and_detached_report_distinct_buffer_bytes() {
    let (mut model, mut engine) = sample_model();
    let snap = engine.snapshot();
    let bytes = snap.memory_bytes();
    assert!(bytes > 0, "loaded table must report non-zero buffer bytes");

    model.tables.clear();
    let detached = engine
        .sync_model_with_edits(
            &model,
            pbi_engine::StorageEdits {
                detach: vec![pbi_engine::StoredObject::Table("Sales".into())],
                ..Default::default()
            },
        )
        .unwrap();
    assert!(detached[0].as_ref().unwrap().memory_bytes() >= bytes);
}

#[test]
fn shared_visible_memo_reuses_arc_bitset_for_empty_and_filtered_contexts() {
    let (_model, engine) = sample_model();
    let snap = engine.snapshot();

    let empty = FilterContext::new();
    let a = snap.visible_shared(&empty, "Sales").unwrap();
    let b = snap.visible_shared(&empty, "Sales").unwrap();
    assert!(
        Arc::ptr_eq(&a, &b),
        "empty filter context must share the cached Arc<VisibleRows> across calls"
    );

    let filtered = FilterContext::new().with(ColumnFilter::equals(
        "Sales",
        "Region",
        Value::from("North"),
    ));
    let f1 = snap.visible_shared(&filtered, "Sales").unwrap();
    let f2 = snap.visible_shared(&filtered, "Sales").unwrap();
    assert!(
        Arc::ptr_eq(&f1, &f2),
        "repeated filtered contexts must share the cached Arc<VisibleRows>"
    );

    let shared_rows = RowSet::from_rows(4, [1, 3]);
    let tf = TableFilter::new("Sales", shared_rows);
    let c1 = FilterContext::new().with(tf.clone());
    let c2 = FilterContext::new().with(tf);
    let t1 = snap.visible_shared(&c1, "Sales").unwrap();
    let t2 = snap.visible_shared(&c2, "Sales").unwrap();
    assert!(Arc::ptr_eq(&t1, &t2));
}
