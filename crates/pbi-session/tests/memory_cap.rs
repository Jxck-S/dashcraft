//! Memory cap enforcement and oldest-undo shedding tests for `Session`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use arrow::array::AsArray;
use pbi_core::{OpenOptions, open_bytes};
use pbi_model::{DataType, DeleteTable, ObjectId, RenameTable, SetColumnProperties};
use pbi_session::{CsvOptions, CsvSource, Session, SessionError, SessionLimits, SessionOptions};

fn open_three_table_session(max_memory_bytes: usize) -> (Session, ObjectId, ObjectId, ObjectId) {
    let bim = serde_json::json!({
        "name": "SemanticModel",
        "compatibilityLevel": 1567,
        "model": {
            "tables": [
                {
                    "name": "A",
                    "columns": [
                        { "name": "Id", "dataType": "int64" },
                        { "name": "Val", "dataType": "int64" }
                    ],
                    "partitions": [{ "name": "A", "mode": "import", "source": { "type": "m", "expression": "#table({\"Id\", \"Val\"}, {})" } }]
                },
                {
                    "name": "B",
                    "columns": [
                        { "name": "Id", "dataType": "int64" },
                        { "name": "Val", "dataType": "int64" }
                    ],
                    "partitions": [{ "name": "B", "mode": "import", "source": { "type": "m", "expression": "#table({\"Id\", \"Val\"}, {})" } }]
                },
                {
                    "name": "C",
                    "columns": [
                        { "name": "Id", "dataType": "int64" },
                        { "name": "Val", "dataType": "int64" }
                    ],
                    "partitions": [{ "name": "C", "mode": "import", "source": { "type": "m", "expression": "#table({\"Id\", \"Val\"}, {})" } }]
                }
            ]
        }
    });
    let opened = open_bytes(
        "mem.bim",
        serde_json::to_vec(&bim).unwrap(),
        &OpenOptions::default(),
    )
    .unwrap();
    let opts = SessionOptions {
        limits: SessionLimits {
            max_memory_bytes,
            ..SessionLimits::default()
        },
        ..SessionOptions::default()
    };
    let session = Session::from_opened(opened, opts).unwrap();
    let model = session.base_model();
    let a_id = model.tables[0].id;
    let b_id = model.tables[1].id;
    let c_id = model.tables[2].id;
    (session, a_id, b_id, c_id)
}

fn big_csv(rows: usize) -> String {
    let mut out = String::from("Id,Val\n");
    for i in 0..rows {
        out.push_str(&format!("{i},{i}\n"));
    }
    out
}

#[tokio::test]
async fn oldest_undo_data_evicted_before_hitting_memory_cap() {
    // Each 2_000-row table holds ~32 KiB of Int64 arrays; allow ~80 KiB total.
    let (session, a_id, b_id, _c_id) = open_three_table_session(80 * 1024);

    // Load A and B (~32 KiB each), then delete A (kept in RemovedData) and B (kept in RemovedData).
    session
        .load_csv(
            "A",
            CsvSource::Bytes(big_csv(2_000).into_bytes()),
            CsvOptions::default(),
        )
        .await
        .unwrap();
    session
        .load_csv(
            "B",
            CsvSource::Bytes(big_csv(2_000).into_bytes()),
            CsvOptions::default(),
        )
        .await
        .unwrap();

    session
        .execute_document_command(DeleteTable { table: a_id })
        .await
        .unwrap();
    session
        .execute_document_command(RenameTable {
            table: b_id,
            new_name: "B2".into(),
        })
        .await
        .unwrap();
    session
        .execute_document_command(DeleteTable { table: b_id })
        .await
        .unwrap();

    // Now load C with ~48 KiB (3_000 rows). Total with A + B kept in undo (>96 KiB) exceeds 80 KiB,
    // so oldest undo steps (Delete A) must be shed to fit C + Delete B!
    let revision = session.document_revision();
    let report = session
        .load_csv(
            "C",
            CsvSource::Bytes(big_csv(3_000).into_bytes()),
            CsvOptions::default(),
        )
        .await
        .unwrap();
    assert!(
        report.undo_dropped >= 1,
        "expected oldest undo step(s) shed: {report:?}"
    );
    assert!(session.document_revision() >= revision);

    // Newer undo (Delete B) is still intact and restores B2 with its data!
    session.undo_document_command().await.unwrap();
    assert!(
        session
            .document()
            .model
            .as_ref()
            .unwrap()
            .table("B2")
            .is_some()
    );
    assert_eq!(
        session
            .row_count("B2", None, Default::default())
            .await
            .unwrap(),
        2_000
    );
    // Undoing the rename is the last step left: Delete A was shed, so A stays deleted.
    session.undo_document_command().await.unwrap();
    assert!(!session.can_undo_document_command());
    assert!(
        session
            .document()
            .model
            .as_ref()
            .unwrap()
            .table("A")
            .is_none()
    );
}

#[tokio::test]
async fn over_cap_load_fails_without_dropping_undo_or_existing_data() {
    let (session, a_id, _b_id, _c_id) = open_three_table_session(40 * 1024);

    session
        .load_csv(
            "A",
            CsvSource::Bytes(big_csv(500).into_bytes()),
            CsvOptions::default(),
        )
        .await
        .unwrap();
    session
        .execute_document_command(DeleteTable { table: a_id })
        .await
        .unwrap();

    // 10_000 rows (~160 KiB) exceeds 40 KiB even if all undo data were shed.
    let err = session
        .load_csv(
            "C",
            CsvSource::Bytes(big_csv(10_000).into_bytes()),
            CsvOptions::default(),
        )
        .await
        .unwrap_err();
    assert!(
        matches!(err, SessionError::MemoryLimit { .. }),
        "got {err:?}"
    );

    // Undo history must remain intact when eviction wouldn't have made the load fit.
    assert!(session.can_undo_document_command());
    session.undo_document_command().await.unwrap();
    assert_eq!(
        session
            .row_count("A", None, Default::default())
            .await
            .unwrap(),
        500
    );
}

#[tokio::test]
async fn arrays_kept_to_undo_a_type_change_count_toward_the_cap() {
    // 4_000-row tables hold ~64 KiB each; the Int64 `Val` kept to undo the
    // conversion of A adds ~32 KiB: both tables fit in 144 KiB, not with it.
    let (session, _a_id, _b_id, _c_id) = open_three_table_session(144 * 1024);
    session
        .load_csv(
            "A",
            CsvSource::Bytes(big_csv(4_000).into_bytes()),
            CsvOptions::default(),
        )
        .await
        .unwrap();
    let val = session.base_model().column("A", "Val").unwrap().id;
    session
        .execute_document_command(SetColumnProperties {
            column: val,
            data_type: Some(DataType::Double),
            ..SetColumnProperties::default()
        })
        .await
        .unwrap();
    assert!(session.can_undo_document_command());

    let report = session
        .load_csv(
            "B",
            CsvSource::Bytes(big_csv(4_000).into_bytes()),
            CsvOptions::default(),
        )
        .await
        .unwrap();
    assert_eq!(report.undo_dropped, 1, "{report:?}");
    assert!(!session.can_undo_document_command());
    assert_eq!(
        session.base_model().column("A", "Val").unwrap().data_type,
        DataType::Double
    );
}

/// A table `A` with 4,000 rows: `Id` and `Val` (`0.5`, `1.5`, …), whose
/// loaded data holds 64,000 bytes; returns the id of `Val`.
async fn halves_session(max_memory_bytes: usize) -> (Session, ObjectId) {
    let bim = serde_json::json!({
        "compatibilityLevel": 1567,
        "model": {
            "tables": [{
                "name": "A",
                "columns": [
                    { "name": "Id", "dataType": "int64" },
                    { "name": "Val", "dataType": "double" }
                ],
                "partitions": [{ "name": "A", "mode": "import", "source": { "type": "m", "expression": "#table({\"Id\", \"Val\"}, {})" } }]
            }]
        }
    });
    let opened = open_bytes(
        "mem.bim",
        serde_json::to_vec(&bim).unwrap(),
        &OpenOptions::default(),
    )
    .unwrap();
    let opts = SessionOptions {
        limits: SessionLimits {
            max_memory_bytes,
            ..SessionLimits::default()
        },
        ..SessionOptions::default()
    };
    let session = Session::from_opened(opened, opts).unwrap();
    let mut csv = String::from("Id,Val\n");
    for i in 0..4_000 {
        csv.push_str(&format!("{i},{i}.5\n"));
    }
    session
        .load_csv(
            "A",
            CsvSource::Bytes(csv.into_bytes()),
            CsvOptions::default(),
        )
        .await
        .unwrap();
    let val = session.base_model().column("A", "Val").unwrap().id;
    (session, val)
}

#[tokio::test]
async fn type_changes_drop_the_oldest_undo_steps_past_the_cap() {
    // Each kept `Val` holds 32,000 bytes: the cap leaves room for three
    // besides `Id`, not four.
    let (session, val) = halves_session(150_000).await;
    let set_type = |to: DataType| SetColumnProperties {
        column: val,
        data_type: Some(to),
        ..SetColumnProperties::default()
    };
    let column = || session.table_batch("A").unwrap().column(1).clone();
    let halves: Vec<f64> = (0..4_000).map(|i| f64::from(i) + 0.5).collect();
    // Half to even.
    let whole: Vec<i64> = (0..4_000_i64).map(|i| i + i % 2).collect();
    let whole_doubles: Vec<f64> = whole.iter().map(|&i| i as f64).collect();
    let doubles = |a: &arrow::array::ArrayRef| {
        a.as_primitive::<arrow::datatypes::Float64Type>()
            .values()
            .to_vec()
    };
    let ints = |a: &arrow::array::ArrayRef| {
        a.as_primitive::<arrow::datatypes::Int64Type>()
            .values()
            .to_vec()
    };

    // Two conversions fit: undo restores the halves exactly.
    session
        .execute_document_command(set_type(DataType::Int64))
        .await
        .unwrap();
    session
        .execute_document_command(set_type(DataType::Double))
        .await
        .unwrap();
    session.undo_document_command().await.unwrap();
    session.undo_document_command().await.unwrap();
    assert_eq!(doubles(&column()), halves);
    session.redo_document_command().await.unwrap();
    session.redo_document_command().await.unwrap();
    assert_eq!(doubles(&column()), whole_doubles);

    // A third would keep four: the oldest undo step (and the halves) goes;
    // the steps kept still undo exactly.
    session
        .execute_document_command(set_type(DataType::Int64))
        .await
        .unwrap();
    assert_eq!(ints(&column()), whole);
    session.undo_document_command().await.unwrap();
    assert_eq!(doubles(&column()), whole_doubles);
    session.undo_document_command().await.unwrap();
    assert_eq!(ints(&column()), whole);
    assert!(!session.can_undo_document_command());
}

#[tokio::test]
async fn type_changes_whose_data_exceeds_the_cap_are_refused() {
    // As text, `Val` takes more than the 32,000 bytes of its numbers.
    let (session, val) = halves_session(65_000).await;
    let err = session
        .execute_document_command(SetColumnProperties {
            column: val,
            data_type: Some(DataType::String),
            ..SetColumnProperties::default()
        })
        .await
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("converting 'A'[Val] exceeds the memory budget"),
        "{err}"
    );
    assert!(!session.can_undo_document_command());
    assert_eq!(
        session.base_model().column("A", "Val").unwrap().data_type,
        DataType::Double
    );
}
