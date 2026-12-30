#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Refresh robustness: offline M sources, "Load CSV manually…",
//! cancellation, unsupported M / DAX, failed dependencies, and the query
//! API on small in-memory models. Uses only committed fixtures.

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Poll;
use std::time::{Duration, Instant};

use arrow::array::AsArray;
use arrow::datatypes::Int64Type;
use chrono::TimeZone;
use pbi_model::{
    DataType, DeleteColumn, DeleteFunction, DeleteTable, ObjectId, SetColumnProperties,
    SetFunction, SetMeasureExpression,
};
use pbi_session::{
    CancellationToken, ColumnFilterSpec, CsvExportOptions, CsvOptions, DateTableIssue,
    DerivedColumn, DerivedKind, FilterSpec, FixedClock, ModelDocOptions, OFFLINE_HINT, PageRequest,
    RefreshEvent, RefreshKind, RefreshOptions, RefreshSource, Session, SessionError,
    SessionOptions, TableStatus, Value, is_derived, model_doc,
};

fn reference_root() -> PathBuf {
    std::env::var_os("DASHCRAFT_REFERENCE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference"))
}

fn options() -> SessionOptions {
    SessionOptions {
        clock: Some(Arc::new(FixedClock::utc(
            chrono::Utc
                .with_ymd_and_hms(2026, 10, 21, 14, 5, 0)
                .single()
                .unwrap(),
        ))),
        ..SessionOptions::default()
    }
}

/// The example PBIP without a blob map: its CSVs cannot be reached.
fn offline_pbip() -> Option<Session> {
    let path = reference_root().join("examples/acme-outfitters/AcmeOutfitters.pbip");
    if !path.exists() {
        println!("SKIP: {} missing", path.display());
        return None;
    }
    Some(Session::open(&path, options()).unwrap())
}

/// A session over an in-memory `model.bim` with the given tables JSON.
fn bim_session(tables: &str) -> Session {
    bim_session_with_roles(tables, "[]")
}

/// [`bim_session`] with roles.
fn bim_session_with_roles(tables: &str, roles: &str) -> Session {
    bim_session_in("en-US", tables, roles)
}

/// [`bim_session_with_roles`] with the model's culture.
fn bim_session_in(culture: &str, tables: &str, roles: &str) -> Session {
    let bim = format!(
        r#"{{"compatibilityLevel": 1567, "model": {{"culture": "{culture}", "tables": {tables}, "roles": {roles}}}}}"#
    );
    let opened = pbi_core::open_bytes(
        "model.bim",
        bim.into_bytes(),
        &pbi_core::OpenOptions::default(),
    )
    .unwrap();
    assert!(
        opened.document.model.is_some(),
        "{:?}",
        opened.document.diagnostics
    );
    Session::from_opened(opened, options()).unwrap()
}

#[tokio::test]
async fn document_edits_publish_to_session_and_support_undo_redo() {
    let session =
        bim_session(r#"[{"name":"Sales","measures":[{"name":"Total","expression":"1"}]}]"#);
    let measure_id = session
        .document()
        .model
        .as_ref()
        .unwrap()
        .measure("Sales", "Total")
        .unwrap()
        .id;

    let applied = session
        .execute_document_command(SetMeasureExpression {
            measure: measure_id,
            expression: "2".to_owned(),
        })
        .await
        .unwrap();
    assert!(applied.changed);
    assert_eq!(applied.revision, 1);
    assert!(session.is_document_dirty());
    assert_eq!(
        session
            .base_model()
            .measure("Sales", "Total")
            .unwrap()
            .expression,
        "2"
    );

    let undone = session.undo_document_command().await.unwrap();
    assert_eq!(undone.revision, 2);
    assert!(!session.is_document_dirty());
    assert_eq!(
        session
            .document()
            .model
            .as_ref()
            .unwrap()
            .measure("Sales", "Total")
            .unwrap()
            .expression,
        "1"
    );

    let redone = session.redo_document_command().await.unwrap();
    assert_eq!(redone.revision, 3);
    assert!(session.is_document_dirty());
    assert_eq!(
        session
            .model()
            .measure("Sales", "Total")
            .unwrap()
            .expression,
        "2"
    );
}

const SALES: &str = r##"{
  "name": "Sales",
  "columns": [
    {"name": "Id", "dataType": "int64", "sourceColumn": "id"},
    {"name": "Product", "dataType": "string", "sourceColumn": "product"},
    {"name": "Amount", "dataType": "decimal", "sourceColumn": "amount"},
    {"type": "calculated", "name": "Double", "dataType": "decimal", "expression": "Sales[Amount] * 2"},
    {"type": "calculated", "name": "Bad", "dataType": "dateTime", "expression": "UNSUPPORTED_TEST_FUNCTION()"},
    {"type": "calculated", "name": "After Bad", "dataType": "string", "expression": "FORMAT(Sales[Bad], \"yyyy\")"}
  ],
  "partitions": [{"name": "Sales", "mode": "import", "source": {"type": "m",
    "expression": "#table(type table [id = Int64.Type, product = text, amount = number, unused = text], {{1, \"a\", 1.5, \"x\"}, {2, \"b\", 2.25, \"y\"}, {3, \"a\", 3, \"z\"}})"}}],
  "measures": [
    {"name": "Total", "expression": "SUM(Sales[Amount])", "formatString": "\\$#,0.00"},
    {"name": "Rows", "expression": "COUNTROWS(Sales)", "formatString": "#,0"},
    {"name": "Ranked", "expression": "APPROXIMATEDISTINCTCOUNT(Sales[Amount])"},
    {"name": "Broken", "expression": "1 +"}
  ]
}"##;

const PRODUCTS: &str = r##"{
  "name": "Products",
  "columns": [{"type": "calculatedTableColumn", "name": "Year", "dataType": "string", "sourceColumn": "[Year]"}],
  "partitions": [{"name": "Products", "source": {"type": "calculated",
    "expression": "DISTINCT(SELECTCOLUMNS(Sales, \"Year\", Sales[After Bad]))"}}]
}"##;

const DB: &str = r##"{
  "name": "Db",
  "columns": [{"name": "x", "dataType": "string", "sourceColumn": "x"}],
  "partitions": [{"name": "Db", "mode": "import", "source": {"type": "m", "expression": "Sql.Database(\"server\", \"db\")"}}]
}"##;

const SLOW: &str = r##"{
  "name": "Slow",
  "columns": [{"name": "n", "dataType": "int64", "sourceColumn": "n"}],
  "partitions": [{"name": "Slow", "mode": "import", "source": {"type": "m",
    "expression": "#table({\"n\"}, {{List.Count(List.Generate(() => 0, each _ < 9000000, each _ + 1))}})"}}]
}"##;

/// Account managers as Python-style lists, like the example's customers.
const ACCOUNTS: &str = r##"{
  "name": "Accounts",
  "columns": [
    {"name": "Id", "dataType": "int64", "sourceColumn": "id"},
    {"name": "Managers", "dataType": "string", "sourceColumn": "managers"}
  ],
  "partitions": [{"name": "Accounts", "mode": "import", "source": {"type": "m",
    "expression": "#table(type table [id = Int64.Type, managers = text], {{1, \"['Ana Ruiz']\"}, {2, \"['Lena Ford', \"\"O'Neil Park\"\"]\"}, {3, \"Jo Kim\"}, {4, \"[]\"}})"}}],
  "measures": [
    {"name": "Parsed Managers", "expression": "COUNTROWS(FILTER(Accounts, NOT ISBLANK(Accounts[Managers (parsed)])))"},
    {"name": "Taken", "expression": "1"}
  ]
}"##;

async fn kpis(session: &Session, filter: &FilterSpec) -> BTreeMap<String, String> {
    session
        .measures(filter, CancellationToken::new())
        .await
        .unwrap()
        .into_iter()
        .map(|m| (m.name.clone(), m.display()))
        .collect()
}

fn object_id(session: &Session, find: impl Fn(&pbi_model::Model) -> Option<ObjectId>) -> ObjectId {
    find(session.document().model.as_ref().unwrap()).unwrap()
}

async fn count(session: &Session, sql: &str) -> i64 {
    let batches = session.sql(sql, CancellationToken::new()).await.unwrap();
    batches[0].column(0).as_primitive::<Int64Type>().value(0)
}

#[tokio::test(flavor = "multi_thread")]
async fn renames_rewrite_dax_and_keep_the_loaded_data() {
    let roles = r#"[{"name": "A only", "modelPermission": "read",
      "tablePermissions": [{"name": "Sales", "filterExpression": "Sales[Product] = \"a\""}]}]"#;
    let session = bim_session_with_roles(&format!("[{SALES}]"), roles);
    session.refresh(RefreshOptions::all()).await.unwrap();
    session
        .set_effective_roles(&["A only"], None)
        .await
        .unwrap();
    let original = session.document();
    let before = kpis(&session, &FilterSpec::new()).await;
    assert_eq!(before["Rows"], "2", "{before:?}");

    // A column: the DAX follows and the data stays loaded (no refresh).
    let amount = object_id(&session, |m| m.column("Sales", "Amount").map(|c| c.id));
    let (result, preview) = session.rename_object(amount, "Net Amount").await.unwrap();
    assert!(result.changed);
    let locations: Vec<_> = preview
        .rewrites
        .iter()
        .map(|r| r.location.as_str())
        .collect();
    assert_eq!(
        locations,
        [
            "measure 'Sales'[Total]",
            "measure 'Sales'[Ranked]",
            "column 'Sales'[Double]"
        ]
    );
    assert_eq!(kpis(&session, &FilterSpec::new()).await, before);
    let filtered = "SELECT COUNT(*) FROM \"Sales\" WHERE \"Net Amount\" > 2 AND \"Double\" > 4";
    assert_eq!(count(&session, filtered).await, 1);

    // A table (the role filter follows; "View as" is rebuilt) and a measure.
    let product = object_id(&session, |m| m.column("Sales", "Product").map(|c| c.id));
    session.rename_object(product, "Item").await.unwrap();
    let sales = object_id(&session, |m| m.table("Sales").map(|t| t.id));
    let (_, preview) = session.rename_object(sales, "Orders").await.unwrap();
    assert!(
        preview
            .rewrites
            .iter()
            .any(|r| r.property == "filterExpression" && r.after == "Orders[Item] = \"a\""),
        "{preview:#?}"
    );
    let total = object_id(&session, |m| m.measure("Orders", "Total").map(|x| x.id));
    session.rename_object(total, "Revenue").await.unwrap();
    let after = kpis(&session, &FilterSpec::new()).await;
    assert_eq!(after["Revenue"], before["Total"]);
    assert_eq!(after["Rows"], "2");
    assert_eq!(session.tables()[0].name, "Orders");
    assert_eq!(session.tables()[0].rows, 2);
    assert!(session.table_status("Orders").is_some() && session.table_status("Sales").is_none());
    assert_eq!(
        count(
            &session,
            "SELECT COUNT(*) FROM \"Orders\" WHERE \"Item\" = 'a'"
        )
        .await,
        2
    );
    assert_eq!(
        session.document_history().undo_label.as_deref(),
        Some("Rename to 'Revenue'")
    );

    // Undo restores the document and the queries on the original names.
    for _ in 0..4 {
        session.undo_document_command().await.unwrap();
    }
    assert_eq!(*session.document(), *original);
    assert!(!session.is_document_dirty());
    assert_eq!(kpis(&session, &FilterSpec::new()).await, before);
    assert_eq!(
        count(
            &session,
            "SELECT COUNT(*) FROM \"Sales\" WHERE \"Amount\" > 2"
        )
        .await,
        1
    );
    session.redo_document_command().await.unwrap();
    assert!(session.model().column("Sales", "Net Amount").is_some());
    assert_eq!(kpis(&session, &FilterSpec::new()).await, before);
}

#[tokio::test(flavor = "multi_thread")]
async fn deletes_take_the_data_out_and_undo_puts_it_back() {
    let session = bim_session(&format!("[{SALES}, {PRODUCTS}]"));
    session.refresh(RefreshOptions::all()).await.unwrap();
    let tables = |s: &Session| {
        s.tables()
            .into_iter()
            .map(|t| (t.name, t.rows, t.columns, t.last_refresh))
            .collect::<Vec<_>>()
    };
    let before = tables(&session);
    let doubled = "SELECT SUM(\"Double\") FROM \"Sales\"";
    assert!(session.sql(doubled, CancellationToken::new()).await.is_ok());

    let double = object_id(&session, |m| m.column("Sales", "Double").map(|c| c.id));
    session
        .execute_document_command(DeleteColumn { column: double })
        .await
        .unwrap();
    assert!(
        session
            .sql(doubled, CancellationToken::new())
            .await
            .is_err()
    );
    let sales = session.table_status("Sales").unwrap();
    assert!(sales.column("Double").is_none() && sales.column("Bad").is_some());
    assert_eq!(session.tables()[0].columns + 1, before[0].2);

    let products = object_id(&session, |m| m.table("Products").map(|t| t.id));
    session
        .execute_document_command(DeleteTable { table: products })
        .await
        .unwrap();
    assert!(session.table_status("Products").is_none());
    assert_eq!(session.tables().len(), 1);
    assert!(
        session
            .sql("SELECT * FROM \"Products\"", CancellationToken::new())
            .await
            .is_err()
    );

    session.undo_document_command().await.unwrap();
    session.undo_document_command().await.unwrap();
    assert_eq!(tables(&session), before);
    assert!(session.sql(doubled, CancellationToken::new()).await.is_ok());
    session.redo_document_command().await.unwrap();
    assert!(
        session
            .sql(doubled, CancellationToken::new())
            .await
            .is_err()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn renames_carry_derived_columns_and_refuse_their_names() {
    let session = bim_session(&format!("[{ACCOUNTS}]"));
    session.refresh(RefreshOptions::all()).await.unwrap();
    let people = DerivedColumn::People {
        source_column: "Managers".into(),
    };
    session
        .add_derived_column("Accounts", "Managers (parsed)", people)
        .await
        .unwrap();
    let twice = DerivedColumn::Expression {
        dax: "Accounts[Id] * 2".into(),
    };
    session
        .add_derived_column("Accounts", "Id Twice", twice)
        .await
        .unwrap();
    let managers = object_id(&session, |m| m.column("Accounts", "Managers").map(|c| c.id));
    let id = object_id(&session, |m| m.column("Accounts", "Id").map(|c| c.id));
    let table = object_id(&session, |m| m.table("Accounts").map(|t| t.id));
    let taken = object_id(&session, |m| m.measure("Accounts", "Taken").map(|x| x.id));

    // Onto the name of a derived column: refused, nothing changes.
    for (object, name) in [(id, "id twice"), (taken, "Managers (parsed)")] {
        let err = session.rename_object(object, name).await.unwrap_err();
        assert!(
            matches!(err, pbi_model::CommandError::Rejected(_)),
            "{name}: {err}"
        );
    }
    assert_eq!(session.document_revision(), 0);

    session.rename_object(managers, "Owners").await.unwrap();
    session.rename_object(id, "Key").await.unwrap();
    session.rename_object(table, "Clients").await.unwrap();
    let derived = session.derived_columns();
    assert_eq!(derived[0].table, "Clients");
    assert_eq!(derived[0].source_column.as_deref(), Some("Owners"));
    assert_eq!(derived[1].dax.as_deref(), Some("Clients[Key] * 2"));
    assert!(session.model().column("Clients", "Id Twice").is_some());
    assert_eq!(
        kpis(&session, &FilterSpec::new()).await["Parsed Managers"],
        "3"
    );

    // A refresh re-applies them under the new names.
    let report = session.refresh(RefreshOptions::all()).await.unwrap();
    assert!(report.is_ok(), "{report:#?}");
    assert_eq!(
        texts(&session, "Clients", "Id Twice"),
        ["2", "4", "6", "8"].map(|s| Some(s.to_owned()))
    );
    assert_eq!(
        texts(&session, "Clients", "Managers (parsed)")[1].as_deref(),
        Some("Lena Ford; O'Neil Park")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn offline_refresh_fails_m_tables_and_skips_dependants() {
    let Some(session) = offline_pbip() else {
        return;
    };
    assert!(!session.has_blob_map());
    let report = session.refresh(RefreshOptions::all()).await.unwrap();
    for name in [
        "Orders",
        "Customers",
        "Products",
        "Stores",
        "Targets",
        "Returns",
        "Web Sessions",
    ] {
        let t = report.table(name).unwrap();
        assert_eq!(t.kind, RefreshKind::M);
        match &t.status {
            TableStatus::Error {
                message,
                hint,
                csv_fallback,
                unsupported,
            } => {
                assert!(message.contains("offline"), "{message}");
                assert_eq!(hint.as_deref(), Some(OFFLINE_HINT));
                assert!(*csv_fallback);
                assert!(!*unsupported);
            }
            other => panic!("{name}: {other:?}"),
        }
        assert_eq!(t.rows, 0);
    }
    let orders = report.table("Orders").unwrap();
    assert_eq!(orders.columns.len(), 4);
    assert!(orders.columns.iter().all(|c| c.status.is_skipped()));
    let never_sold = report.table("Products Never Sold").unwrap();
    assert_eq!(never_sold.kind, RefreshKind::Skipped);
    let reason = never_sold.status.message().unwrap_or_default();
    assert!(
        reason.starts_with("depends on ") && reason.ends_with("which failed to refresh"),
        "{reason}"
    );
    // What does not read the CSVs still loads: the M #table, the DAX
    // calendar and its calculated column, the calculation group.
    let last = report.table("Last Refreshed").unwrap();
    assert!(last.status.is_ok());
    assert_eq!(last.rows, 1);
    let date = report.table("Date").unwrap();
    assert_eq!((date.kind, date.rows), (RefreshKind::Calculated, 731));
    assert!(date.is_ok(), "{date:?}");
    assert!(
        report
            .table("Time Calc")
            .is_some_and(|t| t.is_ok() && t.rows == 4)
    );
    assert!(!report.is_ok());

    // Measures still evaluate (over empty tables) without errors or panics.
    let values = kpis(&session, &FilterSpec::new()).await;
    assert_eq!(
        values.get("Products Never Sold Count").map(String::as_str),
        Some("0")
    );
    assert_eq!(
        values.get("Unknown Product Orders").map(String::as_str),
        Some("0")
    );
    assert_eq!(values.get("Total Sales").map(String::as_str), Some(""));
    let stamp = session
        .dax_query(
            "EVALUATE ROW(\"t\", FORMAT(MAX('Last Refreshed'[Last Refreshed (UTC)]), \"yyyy-mm-dd hh:nn\"))",
            &FilterSpec::new(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(
        stamp[0].column(0).as_string::<i32>().value(0),
        "2026-10-21 14:05"
    );
    let status = session.table_status("orders").unwrap();
    assert!(status.status.is_error());
    let info = session.tables();
    assert!(
        info.iter()
            .any(|t| t.name == "Last Refreshed" && t.loaded && t.rows == 1)
    );
    assert!(info.iter().any(|t| t.name == "Orders" && !t.loaded));

    assert!(matches!(
        session.refresh(RefreshOptions::tables(["Nope"])).await,
        Err(SessionError::UnknownTable(_))
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn load_csv_fallback_recomputes_dependants() {
    let Some(session) = offline_pbip() else {
        return;
    };
    session.refresh(RefreshOptions::all()).await.unwrap();

    let stores = "Store ID,Store Name,Region,Channel\n\
                  S1,Seattle Flagship,West,Retail\n\
                  S2,Boston Back Bay,East,Retail\n\
                  S3,Web Store,West,Online\n";
    let report = session
        .load_csv("stores", stores, CsvOptions::default())
        .await
        .unwrap();
    let t = report.table("Stores").unwrap();
    assert_eq!(t.kind, RefreshKind::Manual);
    assert_eq!(t.rows, 3);
    assert!(t.is_ok(), "{t:?}");
    assert!(t.column("Store Label").is_some_and(|c| c.status.is_ok()));
    assert_eq!(
        report
            .diagnostics
            .iter()
            .filter(|d| d.code == pbi_session::refresh::codes::CSV_MISSING_COLUMN)
            .count(),
        7
    );
    let products = "Product ID,Product Name,Category,List Price,Unit Cost\n\
                    P1,Juniper Tent,Camping,200,120\n\
                    P2,Alder Pack,Hiking,100,50\n\
                    P3,Cedar Stove,Camping,40,25\n\
                    P4,Birch Poles,Hiking,30,12\n";
    session
        .load_csv("Products", products, CsvOptions::default())
        .await
        .unwrap();

    let orders = b"order id;order date;customer id;store id;product id;quantity;unit price;discount;status;line amount\n\
                   O1;2025-01-10;C1;S1;P1;2;200;0;Completed;400\n\
                   O2;2025-02-05;C2;S2;P2;1;100;0;Completed;100\n\
                   O3;2025-03-15;C1;S3;P3;3;40;0;Cancelled;120\n\
                   O4;2025-04-01;C3;S1;P9;1;50;0;Pending;50\n";
    let report = session
        .load_csv(
            "Orders",
            orders.as_slice(),
            CsvOptions {
                delimiter: ';',
                ..CsvOptions::default()
            },
        )
        .await
        .unwrap();
    let t = report.table("Orders").unwrap();
    assert_eq!((t.kind, t.rows), (RefreshKind::Manual, 4));
    assert!(t.column("Line Cost").is_some_and(|c| c.status.is_ok()));
    let products = report.table("Products").unwrap();
    assert_eq!(products.kind, RefreshKind::Calculated);
    assert!(
        products
            .column("Units Sold (All Time)")
            .is_some_and(|c| c.status.is_ok())
    );
    assert_eq!(report.table("Products Never Sold").map(|t| t.rows), Some(1));

    let main = kpis(&session, &FilterSpec::new()).await;
    for (name, want) in [
        ("Total Sales", "$670.00"),
        ("Order Count", "4"),
        ("Total Cost", "$365.00"),
        ("Margin %", "45.5%"),
        ("Unknown Product Orders", "1"),
        ("Products Never Sold Count", "1"),
        ("Completed Sales", "$500.00"),
    ] {
        assert_eq!(main.get(name).map(String::as_str), Some(want), "{name}");
    }
    let west = FilterSpec::new().with(ColumnFilterSpec::include("Stores", "Region", ["west"]));
    let west = kpis(&session, &west).await;
    for (name, want) in [
        ("Total Sales", "$570.00"),
        ("Order Count", "3"),
        ("Unknown Product Orders", "1"),
        ("Products Never Sold Count", "1"),
    ] {
        assert_eq!(west.get(name).map(String::as_str), Some(want), "{name}");
    }

    let calc = session
        .load_csv(
            "Products Never Sold",
            "Product ID\nx\n",
            CsvOptions::default(),
        )
        .await;
    assert!(matches!(calc, Err(SessionError::Csv { .. })), "{calc:?}");
    let unmatched = session
        .load_csv("Orders", "nothing,matches\n1,2\n", CsvOptions::default())
        .await;
    assert!(
        matches!(unmatched, Err(SessionError::Csv { .. })),
        "{unmatched:?}"
    );
    assert_eq!(session.table_batch("Orders").unwrap().num_rows(), 4);

    // A refresh that fails (offline) keeps the loaded data and the
    // calculated columns computed on it.
    let report = session.refresh(RefreshOptions::all()).await.unwrap();
    let t = report.table("Orders").unwrap();
    assert!(!t.is_ok() && t.column("Line Cost").is_some_and(|c| c.status.is_skipped()));
    let batch = session.table_batch("Orders").unwrap();
    assert_eq!(batch.num_rows(), 4);
    assert!(batch.schema().column_with_name("Line Cost").is_some());
    assert_eq!(
        kpis(&session, &FilterSpec::new()).await["Total Cost"],
        "$365.00"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn unsupported_m_and_dax_are_reported_not_fatal() {
    let session = bim_session(&format!("[{SALES}, {PRODUCTS}, {DB}]"));
    let report = session.refresh(RefreshOptions::all()).await.unwrap();

    let sales = report.table("Sales").unwrap();
    assert!(sales.status.is_ok());
    assert_eq!(sales.rows, 3);
    assert!(sales.column("Double").unwrap().status.is_ok());
    match &sales.column("Bad").unwrap().status {
        TableStatus::Error {
            message,
            unsupported,
            csv_fallback,
            ..
        } => {
            assert!(message.contains("UNSUPPORTED_TEST_FUNCTION"), "{message}");
            assert!(*unsupported);
            assert!(!*csv_fallback);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        sales.column("After Bad").unwrap().status,
        TableStatus::Skipped {
            reason: "depends on Sales[Bad], which failed to refresh".into()
        }
    );
    let products = report.table("Products").unwrap();
    assert_eq!(products.kind, RefreshKind::Skipped);
    // SELECTCOLUMNS(Sales, …) reads the whole table, so every calculated
    // column of Sales is a dependency; the first failed one is named.
    assert_eq!(
        products.status.message(),
        Some("depends on Sales[Bad], which failed to refresh")
    );
    match &report.table("Db").unwrap().status {
        TableStatus::Error {
            message,
            unsupported,
            csv_fallback,
            hint,
        } => {
            assert!(message.contains("Sql.Database"), "{message}");
            assert!(*unsupported && *csv_fallback && hint.is_some());
        }
        other => panic!("{other:?}"),
    }

    // Extra query columns are ignored; the stored table follows the model.
    let batch = session.table_batch("Sales").unwrap();
    let names: Vec<String> = batch
        .schema()
        .fields()
        .iter()
        .map(|f| f.name().clone())
        .collect();
    assert_eq!(names, ["Id", "Product", "Amount", "Double"]);

    let measures = session
        .measures(&FilterSpec::new(), CancellationToken::new())
        .await
        .unwrap();
    let get = |n: &str| measures.iter().find(|m| m.name == n).unwrap();
    assert_eq!(get("Total").formatted.as_deref(), Some("$6.75"));
    assert_eq!(get("Total").value, Some(Value::Decimal(67_500)));
    assert_eq!(get("Rows").display(), "3");
    let ranked = get("Ranked");
    assert!(ranked.unsupported && ranked.value.is_none());
    assert_eq!(ranked.dax, "APPROXIMATEDISTINCTCOUNT(Sales[Amount])");
    assert!(ranked.display().starts_with("⚠ "), "{}", ranked.display());
    let broken = get("Broken");
    assert!(broken.is_error() && !broken.unsupported);
    assert_eq!(broken.dax, "1 +");

    let filtered = session
        .evaluate_measure(
            "Sales[Rows]",
            &FilterSpec::new().with(ColumnFilterSpec::exclude("Sales", "Product", ["A"])),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(filtered.value, Some(Value::Integer(1)));
    assert!(matches!(
        session
            .evaluate_measure("Nope", &FilterSpec::new(), CancellationToken::new())
            .await,
        Err(SessionError::UnknownMeasure(_))
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn grid_sql_and_dax_queries() {
    let session = bim_session(&format!("[{SALES}]"));
    session.refresh(RefreshOptions::all()).await.unwrap();
    let cancel = CancellationToken::new;

    let page = session
        .page(
            &PageRequest::new("sales", 0, 2).sort_by("Amount", false),
            cancel(),
        )
        .await
        .unwrap();
    assert_eq!(page.num_rows(), 2);
    assert_eq!(page.column(0).as_primitive::<Int64Type>().value(0), 3);
    assert_eq!(
        session
            .row_count("Sales", Some("\"Product\" = 'a'"), cancel())
            .await
            .unwrap(),
        2
    );
    let stats = session.column_stats("Sales", "Product").await.unwrap();
    assert_eq!((stats.rows, stats.distinct), (3, 2));
    let sql = session
        .sql(
            "SELECT COUNT(*) FROM \"Sales\" WHERE \"Double\" > 4",
            cancel(),
        )
        .await
        .unwrap();
    assert_eq!(sql[0].column(0).as_primitive::<Int64Type>().value(0), 2);
    let dax = session
        .dax_query(
            "EVALUATE ROW(\"n\", COUNTROWS(Sales), \"f\", FORMAT(SUM(Sales[Amount]), \"0.0\"))",
            &FilterSpec::new(),
            cancel(),
        )
        .await
        .unwrap();
    assert_eq!(dax[0].num_rows(), 1);
    assert_eq!(dax[0].column(1).as_string::<i32>().value(0), "6.8");
    assert!(matches!(
        session
            .page(&PageRequest::new("Nope", 0, 1), cancel())
            .await,
        Err(SessionError::Engine(_))
    ));
    assert!(matches!(
        session.table_batch("Nope"),
        Err(SessionError::UnknownTable(_))
    ));
    assert_eq!(session.format_value(&Value::Double(0.5), Some("0%")), "50%");
}

#[tokio::test(flavor = "multi_thread")]
async fn cancellation_keeps_the_previous_data() {
    let session = bim_session(&format!("[{SALES}, {SLOW}]"));
    // Load the fast table first.
    session
        .refresh(RefreshOptions::tables(["Sales"]))
        .await
        .unwrap();
    assert_eq!(session.table_batch("Sales").unwrap().num_rows(), 3);

    // Already cancelled: nothing runs.
    let token = CancellationToken::new();
    token.cancel();
    assert!(matches!(
        session
            .refresh(RefreshOptions::all().with_cancel(token))
            .await,
        Err(SessionError::Cancelled)
    ));

    // Cancelled while the slow M query runs.
    let token = CancellationToken::new();
    let trigger = token.clone();
    let start = Instant::now();
    let result = session
        .refresh(
            RefreshOptions::all()
                .with_cancel(token)
                .with_progress(move |e| {
                    if matches!(&e, RefreshEvent::TableStarted { name, .. } if name == "Slow") {
                        let t = trigger.clone();
                        tokio::spawn(async move {
                            tokio::time::sleep(Duration::from_millis(200)).await;
                            t.cancel();
                        });
                    }
                }),
        )
        .await;
    assert!(matches!(result, Err(SessionError::Cancelled)), "{result:?}");
    assert!(start.elapsed() < Duration::from_secs(60));
    assert_eq!(session.table_batch("Sales").unwrap().num_rows(), 3);
    assert!(
        session
            .tables()
            .iter()
            .any(|t| t.name == "Slow" && !t.loaded)
    );

    // Cancelled measures.
    let token = CancellationToken::new();
    token.cancel();
    assert!(matches!(
        session.measures(&FilterSpec::new(), token).await,
        Err(SessionError::Cancelled)
    ));
}

#[test]
fn session_futures_are_send() {
    fn assert_send<T: Send>(_: &T) {}
    let session = bim_session(&format!("[{SALES}]"));
    let filter = FilterSpec::new();
    let refresh = session.refresh(RefreshOptions::all());
    assert_send(&refresh);
    let measures = session.measures(&filter, CancellationToken::new());
    assert_send(&measures);
    let csv = session.load_csv("Sales", "Id\n1\n", CsvOptions::default());
    assert_send(&csv);
    let request = PageRequest::new("Sales", 0, 1);
    let page = session.page(&request, CancellationToken::new());
    assert_send(&page);
    let sql = session.sql("SELECT 1", CancellationToken::new());
    assert_send(&sql);
    let stats = session.column_stats("Sales", "Id");
    assert_send(&stats);
    let derived =
        session.add_derived_column("Sales", "X", DerivedColumn::Expression { dax: "1".into() });
    assert_send(&derived);
    let removed = session.remove_derived_column("Sales", "X");
    assert_send(&removed);
    let cached = session.load_cached_data();
    assert_send(&cached);
    let save = session.save(false);
    assert_send(&save);
    let save_as = session.save_as("unused", false);
    assert_send(&save_as);
}

/// Strings of `table[column]`.
fn texts(session: &Session, table: &str, column: &str) -> Vec<Option<String>> {
    let batch = session.table_batch(table).unwrap();
    let array = batch.column_by_name(column).unwrap();
    let array = arrow::compute::cast(array, &arrow::datatypes::DataType::Utf8).unwrap();
    array
        .as_string::<i32>()
        .iter()
        .map(|v| v.map(str::to_owned))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn derived_columns_are_visible_everywhere_and_survive_refreshes() {
    let session = bim_session(&format!("[{ACCOUNTS}]"));
    let report = session.refresh(RefreshOptions::all()).await.unwrap();
    assert!(report.is_ok(), "{report:#?}");
    assert!(report.derived.is_empty());
    let parsed = DerivedColumn::People {
        source_column: "managers".into(),
    };

    // Before: the measure cannot see the column.
    let before = kpis(&session, &FilterSpec::new()).await;
    assert!(before["Parsed Managers"].starts_with('⚠'), "{before:?}");

    let info = session
        .add_derived_column("accounts", "Managers (parsed)", parsed.clone())
        .await
        .unwrap();
    assert_eq!(info.table, "Accounts");
    assert_eq!(info.kind, DerivedKind::People);
    assert!(info.active && info.status.is_ok());
    assert_eq!(
        texts(&session, "Accounts", "Managers (parsed)"),
        [
            Some("Ana Ruiz".to_owned()),
            Some("Lena Ford; O'Neil Park".to_owned()),
            Some("Jo Kim".to_owned()),
            None
        ]
    );

    // DAX measures, DAX queries, SQL, statistics and exports see it.
    let after = kpis(&session, &FilterSpec::new()).await;
    assert_eq!(after["Parsed Managers"], "3");
    let cancel = CancellationToken::new;
    let sql = session
        .sql(
            "SELECT COUNT(*) FROM \"Accounts\" WHERE \"Managers (parsed)\" LIKE '%Park'",
            cancel(),
        )
        .await
        .unwrap();
    assert_eq!(sql[0].column(0).as_primitive::<Int64Type>().value(0), 1);
    let stats = session
        .column_stats("Accounts", "Managers (parsed)")
        .await
        .unwrap();
    assert_eq!((stats.rows, stats.blanks, stats.distinct), (4, 1, 3));
    let mut csv = Vec::new();
    session
        .export_csv("Accounts", &mut csv, &CsvExportOptions::default())
        .unwrap();
    let csv = String::from_utf8(csv).unwrap();
    assert!(csv.starts_with("Id,Managers,Managers (parsed)\n"), "{csv}");
    assert!(csv.contains(",Ana Ruiz\n"), "{csv}");
    let exported = session.export_batch("Accounts").unwrap();
    assert_eq!(
        exported
            .schema()
            .field_with_name("Managers (parsed)")
            .unwrap()
            .metadata()
            .get(pbi_session::export::meta::DERIVED)
            .map(String::as_str),
        Some("true")
    );

    // The session model has a marked synthetic column; the document model
    // and model exports do not.
    let model = session.model();
    let column = model.column("Accounts", "Managers (parsed)").unwrap();
    assert!(is_derived(column) && column.is_calculated());
    assert!(
        session
            .base_model()
            .column("Accounts", "Managers (parsed)")
            .is_none()
    );
    let doc = model_doc(&model, &ModelDocOptions::default());
    assert_eq!(doc.tables[0].columns.len(), 2);
    assert_eq!(doc.summary.calculated_columns, 0);

    // A DAX expression (using the derived column) and an array.
    let len = session
        .add_derived_column(
            "Accounts",
            "Name Length",
            DerivedColumn::Expression {
                dax: "LEN(Accounts[Managers (parsed)]) + Accounts[Id] * 0".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(len.data_type, pbi_model::DataType::Int64);
    assert_eq!(
        texts(&session, "Accounts", "Name Length"),
        [
            Some("8".to_owned()),
            Some("22".to_owned()),
            Some("6".to_owned()),
            Some("0".to_owned())
        ]
    );
    let flags: arrow::array::ArrayRef = Arc::new(arrow::array::BooleanArray::from(vec![
        true, false, true, false,
    ]));
    session
        .add_derived_column("Accounts", "Flag", DerivedColumn::Array(flags))
        .await
        .unwrap();
    let dax = session
        .dax_query(
            "EVALUATE ROW(\"n\", CALCULATE(COUNTROWS(Accounts), Accounts[Flag] = TRUE()))",
            &FilterSpec::new(),
            cancel(),
        )
        .await
        .unwrap();
    assert_eq!(dax[0].column(0).as_primitive::<Int64Type>().value(0), 2);

    // Errors: name collisions, a bad source, bad DAX, a short array.
    for (name, column) in [
        ("MANAGERS", parsed.clone()),
        ("Taken", parsed.clone()),
        ("flag", parsed.clone()),
        (" ", parsed.clone()),
        (
            "From Id",
            DerivedColumn::People {
                source_column: "Id".into(),
            },
        ),
        (
            "Nope",
            DerivedColumn::People {
                source_column: "Nope".into(),
            },
        ),
        (
            "Bad DAX",
            DerivedColumn::Expression {
                dax: "Accounts[Nope] +".into(),
            },
        ),
        (
            "Short",
            DerivedColumn::Array(Arc::new(arrow::array::Int64Array::from(vec![1]))),
        ),
    ] {
        let result = session.add_derived_column("Accounts", name, column).await;
        assert!(
            matches!(result, Err(SessionError::Derived { .. })),
            "{name}: {result:?}"
        );
    }
    assert!(matches!(
        session
            .add_derived_column("Nope", "X", parsed.clone())
            .await,
        Err(SessionError::UnknownTable(_))
    ));
    assert_eq!(session.derived_columns().len(), 3);

    // A refresh re-applies them in order.
    let report = session.refresh(RefreshOptions::all()).await.unwrap();
    assert_eq!(report.derived.len(), 3);
    assert!(report.derived.iter().all(|d| d.active && d.status.is_ok()));
    assert_eq!(
        session
            .table_batch("Accounts")
            .unwrap()
            .schema()
            .fields()
            .iter()
            .map(|f| f.name().as_str())
            .collect::<Vec<_>>(),
        ["Id", "Managers", "Managers (parsed)", "Name Length", "Flag"]
    );

    // A CSV load with another row count: the array no longer fits; the
    // other columns are recomputed.
    let report = session
        .load_csv(
            "Accounts",
            "id,managers\n7,['Mia Chen']\n",
            CsvOptions::default(),
        )
        .await
        .unwrap();
    let flag = report.derived.iter().find(|d| d.name == "Flag").unwrap();
    assert!(!flag.active);
    assert!(
        matches!(&flag.status, TableStatus::Error { message, .. } if message.contains("4 values"))
    );
    assert_eq!(
        texts(&session, "Accounts", "Managers (parsed)"),
        [Some("Mia Chen".to_owned())]
    );
    assert!(
        session
            .table_batch("Accounts")
            .unwrap()
            .column_by_name("Flag")
            .is_none()
    );
    assert!(session.model().column("Accounts", "Flag").is_none());
    assert_eq!(session.derived_columns().len(), 3);

    // Removing a source: the dependant expression fails on the next run and
    // is taken out of the table.
    let removed = session
        .remove_derived_column("accounts", "managers (PARSED)")
        .await
        .unwrap();
    assert_eq!(removed.name, "Managers (parsed)");
    assert!(
        session
            .model()
            .column("Accounts", "Managers (parsed)")
            .is_none()
    );
    assert!(
        session
            .table_batch("Accounts")
            .unwrap()
            .column_by_name("Managers (parsed)")
            .is_none()
    );
    assert!(matches!(
        session
            .remove_derived_column("Accounts", "Managers (parsed)")
            .await,
        Err(SessionError::Derived { .. })
    ));
    assert!(matches!(
        session.remove_derived_column("Accounts", "Managers").await,
        Err(SessionError::Derived { .. })
    ));
    let report = session.refresh(RefreshOptions::all()).await.unwrap();
    let length = report
        .derived
        .iter()
        .find(|d| d.name == "Name Length")
        .unwrap();
    assert!(!length.active && length.status.is_error(), "{length:?}");
    let flag = report.derived.iter().find(|d| d.name == "Flag").unwrap();
    assert!(flag.active, "the array fits again after the refresh");
}

#[tokio::test(flavor = "multi_thread")]
async fn derived_columns_on_tables_not_loaded_yet() {
    let session = bim_session(&format!("[{ACCOUNTS}]"));
    let parsed = DerivedColumn::People {
        source_column: "Managers".into(),
    };
    let info = session
        .add_derived_column("Accounts", "Managers (parsed)", parsed)
        .await
        .unwrap();
    assert!(info.active);
    assert!(!session.tables()[0].loaded);
    let report = session.refresh(RefreshOptions::all()).await.unwrap();
    assert!(report.derived[0].active);
    assert_eq!(texts(&session, "Accounts", "Managers (parsed)").len(), 4);

    let other = bim_session(&format!("[{ACCOUNTS}]"));
    let parsed = DerivedColumn::People {
        source_column: "Managers".into(),
    };
    other
        .add_derived_column("Accounts", "P", parsed)
        .await
        .unwrap();
    other.remove_derived_column("Accounts", "P").await.unwrap();
    let info = &other.tables()[0];
    assert!(!info.loaded);
    assert_eq!(info.columns, 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn documents_without_a_cache() {
    let session = bim_session(&format!("[{SALES}]"));
    assert!(!session.has_cached_data());
    assert!(session.cache_info().is_none());
    assert!(matches!(
        session.load_cached_data().await,
        Err(SessionError::NoCache)
    ));
    let report = session
        .refresh(RefreshOptions::all().with_source(RefreshSource::Auto))
        .await
        .unwrap();
    assert_eq!(report.table("Sales").map(|t| t.kind), Some(RefreshKind::M));
}

// ---------------------------------------------------------------------------
// Revisions and concurrency (M6 acceptance 8)
// ---------------------------------------------------------------------------

/// Rows `1..=REV_ROWS` of `Sales[N]`; every third row is in the East role.
const REV_ROWS: i64 = 30_000;

/// `Sales[Scaled] = Sales[N] * k` and `Total = SUM(Sales[Scaled]) * m`:
/// each revision's `(k, m)` decides every value a query may return.
fn revision_session() -> Session {
    let tables = format!(
        r#"[{{"name": "Sales",
  "columns": [
    {{"name": "N", "dataType": "int64", "sourceColumn": "N"}},
    {{"name": "Region", "dataType": "string", "sourceColumn": "Region"}},
    {{"type": "calculated", "name": "Scaled", "dataType": "int64", "expression": "Sales[N] * 1"}}],
  "partitions": [{{"name": "Sales", "mode": "import", "source": {{"type": "m",
    "expression": "let N = {{1..{REV_ROWS}}} in Table.FromColumns({{N, List.Transform(N, each if Number.Mod(_, 3) = 0 then \"East\" else \"West\")}}, type table [N = Int64.Type, Region = text])"}}}}],
  "measures": [{{"name": "Total", "expression": "SUM(Sales[Scaled]) * 1"}}]}}]"#
    );
    let roles = r#"[{"name": "East", "modelPermission": "read",
  "tablePermissions": [{"name": "Sales", "filterExpression": "Sales[Region] = \"East\""}]}]"#;
    bim_session_with_roles(&tables, roles)
}

fn column_text(k: i64) -> String {
    format!("Sales[N] * {k}")
}

fn measure_text(m: i64) -> String {
    format!("SUM(Sales[Scaled]) * {m}")
}

fn expected_total(east: bool, (k, m): (i64, i64)) -> i64 {
    (1..=REV_ROWS).filter(|n| !east || n % 3 == 0).sum::<i64>() * k * m
}

fn integer(value: &pbi_session::MeasureValue) -> i64 {
    match value.value {
        Some(Value::Integer(i)) => i,
        Some(Value::Double(d)) if d.fract() == 0.0 => d as i64,
        Some(Value::Decimal(d)) if d % 10_000 == 0 => (d / 10_000) as i64,
        ref other => panic!("Total is {other:?} ({:?})", value.error),
    }
}

/// xorshift64*: deterministic and dependency-free.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) % n.max(1)
    }
}

/// The document state per revision, and the edits that produce it.
struct Revisions {
    session: Arc<Session>,
    measure: ObjectId,
    column: ObjectId,
    current: (i64, i64),
    undo: Vec<(i64, i64)>,
    redo: Vec<(i64, i64)>,
    states: HashMap<u64, (i64, i64)>,
}

impl Revisions {
    async fn new(east: bool) -> Self {
        let session = revision_session();
        let report = session.refresh(RefreshOptions::all()).await.unwrap();
        for t in &report.tables {
            assert_eq!(t.status, TableStatus::Ok, "{}: {:?}", t.name, t.status);
        }
        if east {
            session.set_effective_roles(&["East"], None).await.unwrap();
        }
        let model = session.base_model();
        let measure = model.measure("Sales", "Total").unwrap().id;
        let column = model.column("Sales", "Scaled").unwrap().id;
        let revision = session.document_revision();
        Self {
            session: Arc::new(session),
            measure,
            column,
            current: (1, 1),
            undo: Vec::new(),
            redo: Vec::new(),
            states: HashMap::from([(revision, (1, 1))]),
        }
    }

    /// One random step: a column or measure edit (a no-op when the factor
    /// is unchanged), an undo or a redo.
    async fn step(&mut self, rng: &mut Rng) {
        let factor = 1 + rng.below(4) as i64;
        let (k, m) = self.current;
        let (result, next) = match rng.below(4) {
            0 => {
                let result = self
                    .session
                    .execute_document_command(SetColumnProperties {
                        column: self.column,
                        expression: Some(column_text(factor)),
                        ..SetColumnProperties::default()
                    })
                    .await
                    .unwrap();
                (result, Some((factor, m)))
            }
            1 => {
                let result = self
                    .session
                    .execute_document_command(SetMeasureExpression {
                        measure: self.measure,
                        expression: measure_text(factor),
                    })
                    .await
                    .unwrap();
                (result, Some((k, factor)))
            }
            2 => {
                let Some(previous) = self.undo.pop() else {
                    return;
                };
                self.redo.push(self.current);
                self.current = previous;
                (self.session.undo_document_command().await.unwrap(), None)
            }
            _ => {
                let Some(next) = self.redo.pop() else {
                    return;
                };
                self.undo.push(self.current);
                self.current = next;
                (self.session.redo_document_command().await.unwrap(), None)
            }
        };
        if let Some(next) = next {
            assert_eq!(result.changed, next != self.current, "{result:?}");
            if !result.changed {
                return;
            }
            self.undo.push(self.current);
            self.redo.clear();
            self.current = next;
        }
        assert!(
            self.states.insert(result.revision, self.current).is_none(),
            "revision {} reused",
            result.revision
        );
    }
}

/// A seeded schedule interleaves edits, undo and redo with queries that
/// start (capture their revision) before some steps commit and finish after
/// them: every query reports the revision current when it started and
/// returns that revision's value, with and without "View as".
#[tokio::test(flavor = "multi_thread")]
async fn queries_return_the_revision_they_started_at() {
    type Query<'a> = Pin<
        Box<
            dyn Future<Output = Result<(u64, pbi_session::MeasureValue), SessionError>> + Send + 'a,
        >,
    >;
    for east in [false, true] {
        let mut revisions = Revisions::new(east).await;
        let session = Arc::clone(&revisions.session);
        let filter = FilterSpec::new();
        let mut rng = Rng(0x0005_eed0_8000_0001 ^ u64::from(east));
        let mut checked = 0;
        let mut overlapped = 0;
        for _ in 0..40 {
            // (revision at the start, an edit committed meanwhile, query)
            let mut pending: Vec<(u64, bool, Query<'_>)> = Vec::new();
            let mut done = Vec::new();
            for _ in 0..12 {
                if rng.below(2) == 0 {
                    let started = session.document_revision();
                    let mut query: Query<'_> = Box::pin(session.evaluate_measure_with_revision(
                        "Total",
                        &filter,
                        CancellationToken::new(),
                    ));
                    // The first poll captures the revision.
                    match std::future::poll_fn(|cx| Poll::Ready(query.as_mut().poll(cx))).await {
                        Poll::Ready(result) => done.push((started, result, false)),
                        Poll::Pending => pending.push((started, false, query)),
                    }
                } else {
                    let before = revisions.states.len();
                    revisions.step(&mut rng).await;
                    if revisions.states.len() > before {
                        for (_, overlapped, _) in &mut pending {
                            *overlapped = true;
                        }
                    }
                    if rng.below(3) == 0 {
                        for (started, overlapped, query) in pending.drain(..) {
                            done.push((started, query.await, overlapped));
                        }
                    }
                }
            }
            for (started, overlapped, query) in pending {
                done.push((started, query.await, overlapped));
            }
            for (started, result, overlapped_an_edit) in done {
                let (revision, value) = result.unwrap();
                assert_eq!(revision, started);
                let state = revisions.states[&revision];
                assert_eq!(integer(&value), expected_total(east, state), "{state:?}");
                checked += 1;
                overlapped += usize::from(overlapped_an_edit);
            }
        }
        assert!(revisions.states.len() > 20, "{}", revisions.states.len());
        assert!(overlapped > 0 && checked > 100, "{overlapped} of {checked}");
    }
}

/// Queries and revision snapshots on other threads while edits, undo and
/// redo commit: every result belongs to one revision (value, document,
/// session model and engine data alike), with and without "View as".
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_queries_never_mix_revisions() {
    for east in [false, true] {
        let mut revisions = Revisions::new(east).await;
        let stop = Arc::new(AtomicBool::new(false));
        let readers: Vec<_> = (0..3)
            .map(|reader| {
                let session = Arc::clone(&revisions.session);
                let stop = Arc::clone(&stop);
                tokio::spawn(async move {
                    let mut values = Vec::new();
                    let mut snapshots = Vec::new();
                    while !stop.load(Ordering::Relaxed) {
                        if reader == 0 {
                            let snap = session.revision_snapshot();
                            let doc_model = snap.document.model.as_ref().unwrap();
                            let column = |model: &pbi_model::Model| {
                                model
                                    .column("Sales", "Scaled")
                                    .and_then(|c| c.expression())
                                    .unwrap()
                                    .to_owned()
                            };
                            let measure = |model: &pbi_model::Model| {
                                model.measure("Sales", "Total").unwrap().expression.clone()
                            };
                            let n = snap.snapshot.column("Sales", "N").unwrap();
                            let scaled = snap.snapshot.column("Sales", "Scaled").unwrap();
                            let n = n.as_primitive::<Int64Type>().value(0);
                            let scaled = scaled.as_primitive::<Int64Type>().value(0);
                            snapshots.push((
                                snap.revision,
                                [column(doc_model), measure(doc_model)],
                                [column(&snap.model), measure(&snap.model)],
                                scaled / n,
                            ));
                            tokio::task::yield_now().await;
                        } else {
                            let (revision, value) = session
                                .evaluate_measure_with_revision(
                                    "Total",
                                    &FilterSpec::new(),
                                    CancellationToken::new(),
                                )
                                .await
                                .unwrap();
                            values.push((revision, integer(&value)));
                        }
                    }
                    (values, snapshots)
                })
            })
            .collect();
        let mut rng = Rng(0x0005_eed0_8000_0002 ^ u64::from(east));
        for _ in 0..60 {
            revisions.step(&mut rng).await;
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        stop.store(true, Ordering::Relaxed);
        let mut seen = std::collections::HashSet::new();
        for reader in readers {
            let (values, snapshots) = reader.await.unwrap();
            for (revision, value) in values {
                let state = revisions.states[&revision];
                assert_eq!(
                    value,
                    expected_total(east, state),
                    "east {east}, revision {revision}: {state:?}"
                );
                seen.insert(revision);
            }
            for (revision, document, model, factor) in snapshots {
                let (k, m) = revisions.states[&revision];
                let texts = [column_text(k), measure_text(m)];
                assert_eq!(document, texts, "east {east}, revision {revision}");
                assert_eq!(model, texts, "east {east}, revision {revision}");
                assert_eq!(factor, k, "east {east}, revision {revision}");
                seen.insert(revision);
            }
        }
        assert!(seen.len() > 5, "{} revisions observed", seen.len());
    }
}

#[tokio::test]
async fn model_culture_flows_through_session_measures_and_dax_queries() {
    let bim = r##"{
        "compatibilityLevel": 1567,
        "model": {
            "culture": "de-DE",
            "tables": [{
                "name": "Sales",
                "measures": [
                    {"name": "Formatted", "expression": "FORMAT(1234.5, \"#,0.00\")"},
                    {"name": "Parsed", "expression": "VALUE(\"1.234,50\")"},
                    {"name": "Tag", "expression": "USERCULTURE()"}
                ]
            }]
        }
    }"##;
    let opened = pbi_core::open_bytes(
        "model.bim",
        bim.as_bytes().to_vec(),
        &pbi_core::OpenOptions::default(),
    )
    .unwrap();
    let session = Session::from_opened(opened, options()).unwrap();
    let cancel = CancellationToken::new();
    let f = FilterSpec::new();

    let formatted = session
        .evaluate_measure("Formatted", &f, cancel.clone())
        .await
        .unwrap();
    assert_eq!(
        formatted.value.as_ref().and_then(|v| v.as_str()),
        Some("1.234,50")
    );
    let parsed = session
        .evaluate_measure("Parsed", &f, cancel.clone())
        .await
        .unwrap();
    assert_eq!(parsed.value.as_ref().and_then(|v| v.as_f64()), Some(1234.5));
    let tag = session
        .evaluate_measure("Tag", &f, cancel.clone())
        .await
        .unwrap();
    assert_eq!(tag.value.as_ref().and_then(|v| v.as_str()), Some("de-DE"));

    let tables = session
        .dax_query_tables(
            "EVALUATE ROW(\"u\", USERCULTURE(), \"f\", FIXED(1234.5, 1))",
            &f,
            cancel,
        )
        .await
        .unwrap();
    assert_eq!(tables[0].rows()[0][0], Value::string("de-DE"));
    assert_eq!(tables[0].rows()[0][1], Value::string("1.234,5"));
}

/// Dates of a date table: every column but `Date` and `Noon` fails one of
/// Desktop's checks.
const DAYS: &str = r##"{
  "name": "Days",
  "columns": [
    {"name": "Date", "dataType": "dateTime", "sourceColumn": "date"},
    {"name": "Dup", "dataType": "dateTime", "sourceColumn": "dup"},
    {"name": "Blank", "dataType": "dateTime", "sourceColumn": "blank"},
    {"name": "Gap", "dataType": "dateTime", "sourceColumn": "gap"},
    {"name": "Timed", "dataType": "dateTime", "sourceColumn": "timed"},
    {"name": "Noon", "dataType": "dateTime", "sourceColumn": "noon"},
    {"name": "Name", "dataType": "string", "sourceColumn": "name"}
  ],
  "partitions": [{"name": "Days", "mode": "import", "source": {"type": "m",
    "expression": "#table(type table [date = date, dup = date, blank = date, gap = date, timed = datetime, noon = datetime, name = text], {{#date(2024, 1, 1), #date(2024, 1, 1), #date(2024, 1, 1), #date(2024, 1, 1), #datetime(2024, 1, 1, 0, 0, 0), #datetime(2024, 1, 1, 12, 0, 0), \"a\"}, {#date(2024, 1, 2), #date(2024, 1, 2), null, #date(2024, 1, 2), #datetime(2024, 1, 2, 0, 0, 0), #datetime(2024, 1, 2, 12, 0, 0), \"b\"}, {#date(2024, 1, 3), #date(2024, 1, 2), #date(2024, 1, 3), #date(2024, 1, 5), #datetime(2024, 1, 3, 6, 30, 0), #datetime(2024, 1, 3, 12, 0, 0), \"c\"}, {#date(2024, 1, 4), #date(2024, 1, 3), #date(2024, 1, 4), #date(2024, 1, 6), #datetime(2024, 1, 4, 0, 0, 0), #datetime(2024, 1, 4, 12, 0, 0), \"d\"}})"}}]
}"##;

#[tokio::test(flavor = "multi_thread")]
async fn date_table_checks_follow_desktop() {
    let session = bim_session(&format!("[{DAYS}]"));
    let issue = |s: &Session, column: &str| s.validate_date_table("Days", column).unwrap().issue;
    assert_eq!(issue(&session, "Date"), Some(DateTableIssue::NotLoaded));
    assert_eq!(
        issue(&session, "Name"),
        Some(DateTableIssue::NotDate {
            data_type: "string".into()
        })
    );
    assert!(matches!(
        session.validate_date_table("Days", "Missing"),
        Err(SessionError::UnknownColumn { .. })
    ));
    assert!(matches!(
        session.validate_date_table("Nope", "Date"),
        Err(SessionError::UnknownTable(_))
    ));

    session.refresh(RefreshOptions::all()).await.unwrap();
    let check = session.validate_date_table("days", "date").unwrap();
    assert!(check.is_valid(), "{check:?}");
    assert_eq!(
        (check.rows, check.first.as_deref(), check.last.as_deref()),
        (4, Some("2024-01-01"), Some("2024-01-04"))
    );
    let noon = session.validate_date_table("Days", "Noon").unwrap();
    assert!(noon.is_valid(), "one time of day for all dates: {noon:?}");
    assert_eq!(noon.first.as_deref(), Some("2024-01-01"));

    let dup = issue(&session, "Dup").unwrap();
    assert_eq!(
        dup,
        DateTableIssue::Duplicates {
            count: 1,
            example: "2024-01-02".into()
        }
    );
    assert_eq!(
        dup.message("Days", "Dup"),
        "Days[Dup] has duplicate values: 2024-01-02 is on more than one row (1 repeated row in all); a date table needs one row per date"
    );
    assert_eq!(dup.code(), "duplicates");
    assert_eq!(
        issue(&session, "Blank"),
        Some(DateTableIssue::Blanks { count: 1 })
    );
    let gap = issue(&session, "Gap").unwrap();
    assert_eq!(
        gap,
        DateTableIssue::Gap {
            after: "2024-01-02".into(),
            missing: "2024-01-03".into(),
            missing_days: 2
        }
    );
    assert!(
        gap.message("Days", "Gap")
            .contains("2024-01-03 is missing (after 2024-01-02; 2 missing days in all)"),
        "{}",
        gap.message("Days", "Gap")
    );
    assert_eq!(
        issue(&session, "Timed"),
        Some(DateTableIssue::MixedTimes {
            first: "2024-01-01 00:00:00".into(),
            other: "2024-01-03 06:30:00".into()
        })
    );
}

#[test]
fn date_tables_must_be_imported_tables() {
    let session = bim_session(
        r#"[{"name": "Remote", "columns": [{"name": "Date", "dataType": "dateTime", "sourceColumn": "Date"}],
  "partitions": [{"name": "Remote", "mode": "directQuery", "source": {"type": "m", "expression": "Sql.Database(\"s\", \"d\")"}}]},
 {"name": "Group", "calculationGroup": {"calculationItems": [{"name": "Current", "expression": "SELECTEDMEASURE()"}]},
  "columns": [{"name": "Name", "dataType": "string", "sourceColumn": "Name"}, {"name": "Day", "dataType": "dateTime", "sourceColumn": "Day"}],
  "partitions": [{"name": "Group", "source": {"type": "calculationGroup"}}]}]"#,
    );
    let issue = |table: &str, column: &str| {
        session
            .validate_date_table(table, column)
            .unwrap()
            .issue
            .unwrap()
    };
    assert_eq!(issue("Remote", "Date"), DateTableIssue::Remote);
    assert_eq!(issue("Remote", "Date").code(), "remoteTable");
    assert_eq!(issue("Group", "Day"), DateTableIssue::CalculationGroup);
}

/// An en-GB model whose `T` holds numbers ending in .5 and US-style date
/// texts, and an unrelated `U`.
async fn conversion_session() -> Session {
    const T: &str = r##"{
  "name": "T",
  "columns": [
    {"name": "Id", "dataType": "int64", "sourceColumn": "Id"},
    {"name": "Num", "dataType": "double", "sourceColumn": "Num"},
    {"name": "When", "dataType": "string", "sourceColumn": "When"}
  ],
  "partitions": [{"name": "T", "mode": "import", "source": {"type": "m",
    "expression": "#table(type table [Id = Int64.Type, Num = number, When = text], {{1, 2.5, \"03/04/2024\"}, {2, -2.5, \"12/31/2024\"}, {3, 3.5, \"01/02/2024 10:30\"}})"}}]
}"##;
    const U: &str = r##"{
  "name": "U",
  "columns": [{"name": "Id", "dataType": "int64", "sourceColumn": "Id"}],
  "partitions": [{"name": "U", "mode": "import", "source": {"type": "m",
    "expression": "#table(type table [Id = Int64.Type], {{1}, {2}})"}}]
}"##;
    let session = bim_session_in("en-GB", &format!("[{T}, {U}]"), "[]");
    let report = session.refresh(RefreshOptions::all()).await.unwrap();
    assert!(report.is_ok(), "{report:#?}");
    session
}

async fn set_type(session: &Session, column: &str, to: DataType) {
    let column = session.base_model().column("T", column).unwrap().id;
    session
        .execute_document_command(SetColumnProperties {
            column,
            data_type: Some(to),
            ..SetColumnProperties::default()
        })
        .await
        .unwrap();
}

fn loaded(session: &Session, column: &str) -> arrow::array::ArrayRef {
    session
        .table_batch("T")
        .unwrap()
        .column_by_name(column)
        .unwrap()
        .clone()
}

fn doubles(session: &Session, column: &str) -> Vec<Option<f64>> {
    loaded(session, column)
        .as_primitive::<arrow::datatypes::Float64Type>()
        .iter()
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn type_changes_convert_as_the_next_refresh_does() {
    let session = conversion_session().await;
    set_type(&session, "Num", DataType::Int64).await;
    set_type(&session, "When", DataType::DateTime).await;
    let num = loaded(&session, "Num");
    let when = loaded(&session, "When");
    // Half to even, and the texts read as en-US whatever the model culture.
    assert_eq!(
        num.as_primitive::<Int64Type>().values().to_vec(),
        [2, -2, 4]
    );
    let day = |y, m, d, h, mi| {
        chrono::NaiveDate::from_ymd_opt(y, m, d)
            .and_then(|date| date.and_hms_opt(h, mi, 0))
            .unwrap()
            .and_utc()
            .timestamp_micros()
    };
    let instants: Vec<i64> = match when.data_type() {
        arrow::datatypes::DataType::Timestamp(arrow::datatypes::TimeUnit::Microsecond, _) => when
            .as_primitive::<arrow::datatypes::TimestampMicrosecondType>()
            .values()
            .to_vec(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        instants,
        [
            day(2024, 3, 4, 0, 0),
            day(2024, 12, 31, 0, 0),
            day(2024, 1, 2, 10, 30)
        ]
    );

    let report = session
        .refresh(RefreshOptions::tables(["T"]))
        .await
        .unwrap();
    assert!(report.is_ok(), "{report:#?}");
    assert_eq!(loaded(&session, "Num").as_ref(), num.as_ref());
    assert_eq!(loaded(&session, "When").as_ref(), when.as_ref());
}

#[tokio::test(flavor = "multi_thread")]
async fn undoing_lossy_conversions_restores_the_exact_values() {
    let session = conversion_session().await;
    let original = vec![Some(2.5), Some(-2.5), Some(3.5)];
    let rounded = vec![Some(2.0), Some(-2.0), Some(4.0)];
    let whole = |session: &Session| {
        loaded(session, "Num")
            .as_primitive::<Int64Type>()
            .values()
            .to_vec()
    };
    set_type(&session, "Num", DataType::Int64).await;
    set_type(&session, "Num", DataType::Double).await;
    assert_eq!(doubles(&session, "Num"), rounded);

    for _ in 0..2 {
        session.undo_document_command().await.unwrap();
        assert_eq!(whole(&session), [2, -2, 4]);
        session.undo_document_command().await.unwrap();
        assert_eq!(doubles(&session, "Num"), original);
        session.redo_document_command().await.unwrap();
        assert_eq!(whole(&session), [2, -2, 4]);
        session.redo_document_command().await.unwrap();
        assert_eq!(doubles(&session, "Num"), rounded);
    }

    // Refreshing another table keeps what the undo of `T` needs.
    session.undo_document_command().await.unwrap();
    let report = session
        .refresh(RefreshOptions::tables(["U"]))
        .await
        .unwrap();
    assert!(report.is_ok(), "{report:#?}");
    session.undo_document_command().await.unwrap();
    assert_eq!(doubles(&session, "Num"), original);
}

/// The `Scaled` column of `T`.
fn scaled(session: &Session) -> Vec<Option<i64>> {
    session
        .table_batch("T")
        .unwrap()
        .column_by_name("Scaled")
        .map(|c| c.as_primitive::<Int64Type>().iter().collect())
        .unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread")]
async fn calculated_columns_follow_the_model_functions_they_call() {
    const BIM: &str = r##"{"compatibilityLevel": 1702, "model": {
  "functions": [{"name": "Scale", "expression": "(x) => x * 10"}],
  "tables": [{
    "name": "T",
    "columns": [
      {"name": "Id", "dataType": "int64", "sourceColumn": "Id"},
      {"name": "Scaled", "dataType": "int64", "type": "calculated", "expression": "Scale(T[Id])"}
    ],
    "partitions": [{"name": "T", "mode": "import", "source": {"type": "m",
      "expression": "#table(type table [Id = Int64.Type], {{1}, {2}, {3}})"}}]
  }]
}}"##;
    let opened = pbi_core::open_bytes(
        "model.bim",
        BIM.as_bytes().to_vec(),
        &pbi_core::OpenOptions::default(),
    )
    .unwrap();
    let session = Session::from_opened(opened, options()).unwrap();
    let report = session.refresh(RefreshOptions::all()).await.unwrap();
    assert!(report.is_ok(), "{report:#?}");
    assert_eq!(scaled(&session), [Some(10), Some(20), Some(30)]);

    let mut function = session.base_model().function("scale").unwrap().clone();
    function.expression = "(x) => x * 100".into();
    session
        .execute_document_command(SetFunction {
            function: function.clone(),
            label: "Edit function".into(),
        })
        .await
        .unwrap();
    assert_eq!(scaled(&session), [Some(100), Some(200), Some(300)]);
    session.undo_document_command().await.unwrap();
    assert_eq!(scaled(&session), [Some(10), Some(20), Some(30)]);

    // Deleted, the call no longer resolves: the column cannot be calculated.
    let applied = session
        .execute_document_command(DeleteFunction {
            function: function.id,
        })
        .await
        .unwrap();
    let recalculated = session.recalculated(applied.revision);
    assert!(
        recalculated
            .iter()
            .any(|r| r.column.as_deref() == Some("Scaled") && !r.status.is_ok()),
        "{recalculated:#?}"
    );
    session.undo_document_command().await.unwrap();
    assert_eq!(scaled(&session), [Some(10), Some(20), Some(30)]);
}
