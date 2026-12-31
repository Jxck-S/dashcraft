//! `Parquet.Document` decoding and hostile-Parquet pre-validation tests.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use arrow::array::{
    ArrayRef, BooleanArray, Date32Array, DurationMillisecondArray, DurationSecondArray,
    Float64Array, Int64Array, StringArray, Time64MicrosecondArray, TimestampMicrosecondArray,
};
use arrow::datatypes::{DataType, Field, Schema, TimeUnit};
use arrow::record_batch::RecordBatch;
use chrono::{NaiveDate, NaiveTime, TimeDelta};
use indexmap::IndexMap;
use parquet::arrow::ArrowWriter;
use parquet::basic::{Compression, ZstdLevel};
use parquet::file::properties::WriterProperties;
use pbi_m::{
    BinarySource, BinaryValue, BlobEntry, BlobResolver, Engine, EvalOptions, Lazy, LimitKind,
    Limits, MError, ResolverError, TableValue, Value,
};

#[derive(Debug)]
struct MemoryResolver(Vec<u8>);

impl BlobResolver for MemoryResolver {
    fn list(&self, _container_url: &str) -> Result<Vec<BlobEntry>, ResolverError> {
        Ok(vec![BlobEntry {
            name: "data.parquet".to_owned(),
            size: Some(self.0.len() as u64),
            modified: None,
        }])
    }

    fn open(&self, _container_url: &str, _name: &str) -> Result<Vec<u8>, ResolverError> {
        Ok(self.0.clone())
    }
}

fn cell_val(table: &TableValue, row: usize, col: usize) -> &Value {
    match table.cell(row, col).unwrap() {
        Lazy::Value(v) => v,
        Lazy::Error(e) => panic!("unexpected error cell at ({row}, {col}): {e}"),
        Lazy::Thunk(_) => panic!("expected resolved cell at ({row}, {col})"),
    }
}

fn sample_parquet_bytes(compression: Compression) -> Vec<u8> {
    let schema = Arc::new(Schema::new(vec![
        Field::new("Id", DataType::Int64, false),
        Field::new("Amount", DataType::Float64, true),
        Field::new("Name", DataType::Utf8, true),
        Field::new("Active", DataType::Boolean, true),
        Field::new("Day", DataType::Date32, true),
        Field::new(
            "Created",
            DataType::Timestamp(TimeUnit::Microsecond, None),
            true,
        ),
    ]));
    let batch = RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(Int64Array::from(vec![10, 20, 30])),
            Arc::new(Float64Array::from(vec![Some(1.5), None, Some(-4.25)])),
            Arc::new(StringArray::from(vec![Some("alpha"), Some("beta"), None])),
            Arc::new(BooleanArray::from(vec![Some(true), Some(false), None])),
            Arc::new(Date32Array::from(vec![Some(19_723), None, Some(19_724)])),
            Arc::new(TimestampMicrosecondArray::from(vec![
                Some(1_704_067_200_000_000),
                None,
                Some(1_704_153_600_000_000),
            ])),
        ],
    )
    .unwrap();
    let props = WriterProperties::builder()
        .set_compression(compression)
        .build();
    let mut buf = Vec::new();
    let mut writer = ArrowWriter::try_new(&mut buf, schema, Some(props)).unwrap();
    writer.write(&batch).unwrap();
    writer.close().unwrap();
    buf
}

fn eval_parquet(bytes: Vec<u8>, max_table_rows: usize) -> Result<Value, MError> {
    let limits = Limits {
        max_table_rows,
        ..Limits::default()
    };
    eval_steps(bytes, limits, "Doc")
}

fn eval_steps(bytes: Vec<u8>, limits: Limits, steps: &str) -> Result<Value, MError> {
    let engine = Engine::new(EvalOptions {
        resolver: Arc::new(MemoryResolver(bytes)),
        limits,
        ..EvalOptions::default()
    });
    let query = format!(
        r#"let B = AzureStorage.Blobs("https://example.invalid"), Doc = Parquet.Document(B{{[Name="data.parquet"]}}[Content]) in {steps}"#
    );
    engine.evaluate_query(&query, &IndexMap::new())
}

fn eval_literal_parquet(bytes: &[u8]) -> Result<Value, MError> {
    let items: String = bytes
        .iter()
        .map(u8::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    let query = format!("Parquet.Document(#binary({{{items}}}))");
    Engine::default().evaluate(&query)
}

#[test]
fn parquet_document_decodes_codecs_and_types() {
    for compression in [
        Compression::UNCOMPRESSED,
        Compression::SNAPPY,
        Compression::ZSTD(ZstdLevel::default()),
    ] {
        let bytes = sample_parquet_bytes(compression);
        let value = eval_parquet(bytes, 1_000).unwrap();
        let Value::Table(table) = value else {
            panic!("expected table, got {value:?}");
        };
        let cols: Vec<&str> = table.column_names().iter().map(AsRef::as_ref).collect();
        assert_eq!(cols, ["Id", "Amount", "Name", "Active", "Day", "Created"]);
        assert_eq!(table.row_count(), 3);
        assert_eq!(cell_val(&table, 0, 0), &Value::Number(10.0));
        assert_eq!(cell_val(&table, 0, 1), &Value::Number(1.5));
        assert_eq!(cell_val(&table, 0, 2), &Value::Text(Arc::from("alpha")));
        assert_eq!(cell_val(&table, 0, 3), &Value::Logical(true));
        assert_eq!(
            cell_val(&table, 0, 4),
            &Value::Date(NaiveDate::from_ymd_opt(2024, 1, 1).unwrap())
        );
        assert_eq!(
            cell_val(&table, 0, 5),
            &Value::DateTime(
                NaiveDate::from_ymd_opt(2024, 1, 1)
                    .unwrap()
                    .and_time(NaiveTime::MIN)
            )
        );
        assert_eq!(cell_val(&table, 1, 1), &Value::Null);
        assert_eq!(cell_val(&table, 1, 3), &Value::Logical(false));
        assert_eq!(cell_val(&table, 2, 3), &Value::Null);
    }
}

#[test]
fn rejects_dictionary_without_dict_page_and_v2_level_bomb() {
    // Minimal header + ColumnMetaData using RLE_DICTIONARY (8) without any DICTIONARY_PAGE.
    let mut no_dict = Vec::from(b"PAR1".as_slice());
    no_dict.extend_from_slice(&[0x15, 0x00]); // type = DATA_PAGE (0)
    no_dict.extend_from_slice(&[0x15, 0x08]); // uncompressed = 4
    no_dict.extend_from_slice(&[0x15, 0x08]); // compressed = 4
    no_dict.extend_from_slice(&[0x2c, 0x15, 0x02, 0x15, 0x10, 0x00]); // data_page_header(num=1, enc=RLE_DICTIONARY(8->zz16))
    no_dict.push(0x00); // stop PageHeader
    let page_end = no_dict.len();
    no_dict.extend_from_slice(&[0u8; 4]);

    let mut fm = vec![0x15, 0x02];
    fm.extend_from_slice(&[0x19, 0x2c]);
    fm.extend_from_slice(&[0x48, 0x04, b'r', b'o', b'o', b't', 0x15, 0x02, 0x00]);
    fm.extend_from_slice(&[0x15, 0x04, 0x38, 0x01, b'a', 0x00]);
    fm.extend_from_slice(&[0x16, 0x02]);
    fm.extend_from_slice(&[0x19, 0x1c]);
    fm.extend_from_slice(&[0x19, 0x1c]);
    fm.extend_from_slice(&[0x26, 0x08, 0x1c]);
    fm.extend_from_slice(&[0x15, 0x04]);
    fm.extend_from_slice(&[0x19, 0x15, 0x10]);
    fm.extend_from_slice(&[0x19, 0x18, 0x01, b'a']);
    fm.extend_from_slice(&[0x15, 0x00]); // UNCOMPRESSED
    fm.extend_from_slice(&[0x16, 0x02]);
    fm.extend_from_slice(&[0x16, 0x08]);
    let chunk_total = ((page_end + 4 - 4) as u64) << 1;
    fm.push(0x16);
    push_varint(&mut fm, chunk_total);
    fm.extend_from_slice(&[0x26, 0x08]); // data_page_offset = 4, no dict offset
    fm.extend_from_slice(&[0x00, 0x00, 0x16, 0x08, 0x16, 0x02, 0x00, 0x00]);

    let flen = fm.len() as u32;
    no_dict.extend_from_slice(&fm);
    no_dict.extend_from_slice(&flen.to_le_bytes());
    no_dict.extend_from_slice(b"PAR1");
    let err = eval_parquet(no_dict, 100).unwrap_err();
    assert!(
        matches!(err, MError::Evaluation { .. }) && err.to_string().contains("no dictionary page"),
        "{err:?}"
    );

    // DataPageV2 whose definition_levels_byte_length exceeds compressed_page_size.
    let mut v2_bomb = Vec::from(b"PAR1".as_slice());
    v2_bomb.extend_from_slice(&[0x15, 0x06]); // type = DATA_PAGE_V2 (3 -> zz 6)
    v2_bomb.extend_from_slice(&[0x15, 0x08]); // uncompressed = 4
    v2_bomb.extend_from_slice(&[0x15, 0x08]); // compressed = 4
    v2_bomb.extend_from_slice(&[
        0x5c, 0x15, 0x02, 0x15, 0x00, 0x15, 0x02, 0x15, 0x00, 0x15, 0x20, 0x00,
    ]); // def_len = 16 > 4
    v2_bomb.push(0x00);
    let p_end = v2_bomb.len();
    v2_bomb.extend_from_slice(&[0u8; 4]);

    let mut fm2 = vec![0x15, 0x02, 0x19, 0x2c];
    fm2.extend_from_slice(&[0x48, 0x04, b'r', b'o', b'o', b't', 0x15, 0x02, 0x00]);
    fm2.extend_from_slice(&[0x15, 0x04, 0x38, 0x01, b'a', 0x00]);
    fm2.extend_from_slice(&[
        0x16, 0x02, 0x19, 0x1c, 0x19, 0x1c, 0x26, 0x08, 0x1c, 0x15, 0x04,
    ]);
    fm2.extend_from_slice(&[
        0x19, 0x15, 0x00, 0x19, 0x18, 0x01, b'a', 0x15, 0x00, 0x16, 0x02, 0x16, 0x08,
    ]);
    let ctot = ((p_end + 4 - 4) as u64) << 1;
    fm2.push(0x16);
    push_varint(&mut fm2, ctot);
    fm2.extend_from_slice(&[0x26, 0x08, 0x00, 0x00, 0x16, 0x08, 0x16, 0x02, 0x00, 0x00]);
    let fl2 = fm2.len() as u32;
    v2_bomb.extend_from_slice(&fm2);
    v2_bomb.extend_from_slice(&fl2.to_le_bytes());
    v2_bomb.extend_from_slice(b"PAR1");
    let err2 = eval_parquet(v2_bomb, 100).unwrap_err();
    assert!(
        matches!(err2, MError::Evaluation { .. })
            && err2.to_string().contains("level byte lengths exceed"),
        "{err2:?}"
    );
}

#[test]
fn parquet_document_respects_row_limit() {
    let bytes = sample_parquet_bytes(Compression::SNAPPY);
    let err = eval_parquet(bytes, 2).unwrap_err();
    assert!(
        matches!(err, MError::LimitExceeded { .. }),
        "expected limit error, got {err}"
    );
}

fn push_varint(buf: &mut Vec<u8>, mut v: u64) {
    loop {
        if (v & !0x7f) == 0 {
            buf.push(v as u8);
            break;
        }
        buf.push(((v & 0x7f) as u8) | 0x80);
        v >>= 7;
    }
}

fn wrap_footer(footer: &[u8], declared_len: u32) -> Vec<u8> {
    let mut out = Vec::from(b"PAR1".as_slice());
    out.extend_from_slice(footer);
    out.extend_from_slice(&declared_len.to_le_bytes());
    out.extend_from_slice(b"PAR1");
    out
}

#[test]
fn rejects_corrupt_and_hostile_parquet_shapes() {
    // Too short, wrong magic, zero footer len, footer longer than file.
    for bad in [
        vec![],
        b"PAR1".to_vec(),
        b"NOPE0000PAR1".to_vec(),
        b"PAR1\x00\x00\x00\x00NOPE".to_vec(),
        wrap_footer(&[], 0),
        wrap_footer(&[0u8; 4], 999),
        wrap_footer(&[0u8; 4], u32::MAX),
    ] {
        let err = eval_literal_parquet(&bad).unwrap_err();
        assert!(
            !matches!(err, MError::Unsupported { .. } | MError::Internal(_)),
            "unexpected {err:?}"
        );
    }

    // Deeply nested Thrift struct exceeding MAX_DEPTH.
    let mut deep_struct = vec![0x1c; 40]; // 40 nested structs (field delta +1, type Struct=12)
    deep_struct.push(0x00);
    let deep = wrap_footer(&deep_struct, deep_struct.len() as u32);
    let err = eval_parquet(deep, 100).unwrap_err();
    assert!(
        matches!(err, MError::Evaluation { .. }),
        "deep Thrift must fail as Evaluation error: {err:?}"
    );

    // Oversized Thrift list header bomb (claims 10_000_000 elements in 4 bytes).
    let mut list_bomb = vec![0x29, 0xfc]; // delta +2 list, size=15 + Struct elem
    push_varint(&mut list_bomb, 10_000_000);
    list_bomb.push(0x00);
    let bomb = wrap_footer(&list_bomb, list_bomb.len() as u32);
    let err = eval_parquet(bomb, 100).unwrap_err();
    assert!(
        matches!(err, MError::Evaluation { .. }),
        "list bomb must be rejected: {err:?}"
    );

    // Construct a minimal Parquet with a fake ColumnChunk metadata pointing to a crafted PageHeader at offset 4.
    let mut bad_page = Vec::from(b"PAR1".as_slice());
    bad_page.extend_from_slice(&[0x15, 0x00]); // type = DATA_PAGE (0)
    bad_page.push(0x15);
    push_varint(&mut bad_page, (600_000_000u64) << 1); // uncompressed_page_size = 600 MiB
    bad_page.extend_from_slice(&[0x15, 0x08]); // compressed_page_size = 4
    bad_page.push(0x00); // stop PageHeader
    let page_end = bad_page.len();
    bad_page.extend_from_slice(&[0u8; 4]);
    let footer_start = bad_page.len();

    let mut fm = vec![0x15, 0x02]; // version = 1
    fm.extend_from_slice(&[0x19, 0x2c]); // schema list of 2 structs
    fm.extend_from_slice(&[0x48, 0x04, b'r', b'o', b'o', b't', 0x15, 0x02, 0x00]);
    fm.extend_from_slice(&[0x15, 0x04, 0x38, 0x01, b'a', 0x00]);
    fm.extend_from_slice(&[0x16, 0x02]); // num_rows = 1
    fm.extend_from_slice(&[0x19, 0x1c]); // row_groups list of 1
    fm.extend_from_slice(&[0x19, 0x1c]); // columns list of 1
    fm.extend_from_slice(&[0x26, 0x08, 0x1c]); // file_offset=4, meta_data struct
    fm.extend_from_slice(&[0x15, 0x04]); // INT64
    fm.extend_from_slice(&[0x19, 0x15, 0x00]); // encodings=[PLAIN]
    fm.extend_from_slice(&[0x19, 0x18, 0x01, b'a']); // path_in_schema=["a"]
    fm.extend_from_slice(&[0x15, 0x00]); // codec=UNCOMPRESSED
    fm.extend_from_slice(&[0x16, 0x02]); // num_values=1
    fm.extend_from_slice(&[0x16, 0x08]); // total_uncompressed_size=4
    let chunk_total = ((page_end + 4 - 4) as u64) << 1;
    fm.push(0x16);
    push_varint(&mut fm, chunk_total);
    fm.extend_from_slice(&[0x26, 0x08]); // data_page_offset = 4
    fm.push(0x00); // end ColumnMetaData
    fm.push(0x00); // end ColumnChunk
    fm.extend_from_slice(&[0x16, 0x08, 0x16, 0x02, 0x00]); // RowGroup total_byte_size & num_rows
    fm.push(0x00); // end FileMetaData

    let footer_len = fm.len() as u32;
    bad_page.extend_from_slice(&fm);
    bad_page.extend_from_slice(&footer_len.to_le_bytes());
    bad_page.extend_from_slice(b"PAR1");
    assert_eq!(footer_start, page_end + 4);
    let err = eval_parquet(bad_page, 100).unwrap_err();
    assert!(
        matches!(err, MError::Evaluation { .. })
            && err.to_string().contains("oversized uncompressed buffer"),
        "absurd uncompressed page size must fail pre-validation: {err:?}"
    );
}

#[test]
fn out_of_range_durations_and_times_become_null() {
    let columns: Vec<(&str, ArrayRef)> = vec![
        (
            "Secs",
            Arc::new(DurationSecondArray::from(vec![60, i64::MAX, i64::MIN])),
        ),
        (
            "Millis",
            Arc::new(DurationMillisecondArray::from(vec![1_500, i64::MIN, 0])),
        ),
        (
            "Clock",
            Arc::new(Time64MicrosecondArray::from(vec![
                3_600_000_000,
                i64::MAX,
                i64::MIN,
            ])),
        ),
    ];
    let schema = Arc::new(Schema::new(
        columns
            .iter()
            .map(|(name, a)| Field::new(*name, a.data_type().clone(), false))
            .collect::<Vec<_>>(),
    ));
    let batch = RecordBatch::try_new(
        schema.clone(),
        columns.into_iter().map(|(_, a)| a).collect(),
    )
    .unwrap();
    let mut buf = Vec::new();
    let mut writer = ArrowWriter::try_new(&mut buf, schema, None).unwrap();
    writer.write(&batch).unwrap();
    writer.close().unwrap();

    let Value::Table(table) = eval_parquet(buf, 100).unwrap() else {
        panic!("expected table");
    };
    assert_eq!(
        cell_val(&table, 0, 0),
        &Value::Duration(TimeDelta::seconds(60))
    );
    assert_eq!(
        cell_val(&table, 0, 1),
        &Value::Duration(TimeDelta::milliseconds(1_500))
    );
    assert_eq!(
        cell_val(&table, 0, 2),
        &Value::Time(NaiveTime::from_hms_opt(1, 0, 0).unwrap())
    );
    for row in 1..3 {
        for col in 0..3 {
            if (row, col) != (2, 1) {
                assert_eq!(cell_val(&table, row, col), &Value::Null, "({row}, {col})");
            }
        }
    }
}

#[test]
fn zero_dictionary_page_offset_means_no_dictionary() {
    let mut file = Vec::from(b"PAR1".as_slice());
    file.extend_from_slice(&[0x15, 0x00, 0x15, 0x08, 0x15, 0x08, 0x00]); // DATA_PAGE, 4/4 bytes
    let page_end = file.len();
    file.extend_from_slice(&[0u8; 4]);

    let mut fm = vec![0x15, 0x02, 0x19, 0x2c];
    fm.extend_from_slice(&[0x48, 0x04, b'r', b'o', b'o', b't', 0x15, 0x02, 0x00]);
    fm.extend_from_slice(&[0x15, 0x04, 0x38, 0x01, b'a', 0x00]);
    fm.extend_from_slice(&[0x16, 0x02, 0x19, 0x1c, 0x19, 0x1c, 0x26, 0x08, 0x1c]);
    fm.extend_from_slice(&[0x15, 0x04, 0x19, 0x15, 0x00, 0x19, 0x18, 0x01, b'a']);
    fm.extend_from_slice(&[0x15, 0x00, 0x16, 0x02, 0x16, 0x08]);
    fm.push(0x16);
    push_varint(&mut fm, (page_end as u64) << 1); // total_compressed_size
    fm.extend_from_slice(&[0x26, 0x08]); // data_page_offset = 4
    fm.extend_from_slice(&[0x26, 0x00]); // dictionary_page_offset = 0
    fm.extend_from_slice(&[0x00, 0x00, 0x16, 0x08, 0x16, 0x02, 0x00, 0x00]);
    let footer_len = fm.len() as u32;
    file.extend_from_slice(&fm);
    file.extend_from_slice(&footer_len.to_le_bytes());
    file.extend_from_slice(b"PAR1");
    if let Err(e) = pbi_m::validate_parquet(&file, None) {
        panic!("{e:?}");
    }
}

/// pyarrow writes a row group without rows as an empty dictionary and no data page.
#[test]
fn a_table_without_rows_keeps_its_columns() {
    let bytes = include_bytes!("parquet_data/no_rows_pyarrow.parquet");
    let Value::Table(table) = eval_parquet(bytes.to_vec(), 100).unwrap() else {
        panic!("a table");
    };
    assert_eq!(table.row_count(), 0);
    let columns: Vec<&str> = table.column_names().iter().map(AsRef::as_ref).collect();
    assert_eq!(columns, ["title", "n"]);
}

const MANY_ROWS: usize = 70_000;

fn many_rows() -> Vec<u8> {
    let every = |n: usize, i: usize| !i.is_multiple_of(n);
    let batch = RecordBatch::try_from_iter_with_nullable([
        (
            "Id",
            Arc::new(
                (0..MANY_ROWS)
                    .map(|i| every(11, i).then_some(i as i64))
                    .collect::<Int64Array>(),
            ) as ArrayRef,
            true,
        ),
        (
            "Day",
            Arc::new(
                (0..MANY_ROWS)
                    .map(|i| every(7, i).then_some(19_000 + (i % 900) as i32))
                    .collect::<Date32Array>(),
            ),
            true,
        ),
        (
            "Kind",
            Arc::new(
                (0..MANY_ROWS)
                    .map(|i| every(5, i).then_some(["a", "b", "12"][i % 3]))
                    .collect::<StringArray>(),
            ),
            true,
        ),
        (
            "Amount",
            Arc::new(
                (0..MANY_ROWS)
                    .map(|i| every(13, i).then_some(i as f64 / 8.0))
                    .collect::<Float64Array>(),
            ),
            true,
        ),
    ])
    .unwrap();
    let mut bytes = Vec::new();
    let mut writer = ArrowWriter::try_new(&mut bytes, batch.schema(), None).unwrap();
    writer.write(&batch).unwrap();
    writer.close().unwrap();
    bytes
}

const STEPS: &[&str] = &[
    "Table.SelectRows(T, each [Day] <> null and [Day] >= #date(2022, 6, 1) and [Day] < #date(2023, 2, 1))",
    r#"Table.SelectRows(T, each [Kind] = "a" or [Amount] <> null and [Amount] > 5000)"#,
    r#"Table.SelectRows(T, each [Day] <> null and Date.Year([Day]) = 2022 and [Id] <> null and Text.Length(Text.From([Id])) > 3)"#,
    "Table.SelectRows(T, (r) => Record.FieldCount(r) = 4 and r[Id] <> null)",
    "Table.TransformColumnTypes(T, {{\"Id\", Int64.Type}, {\"Day\", type datetime}, {\"Kind\", type number}, {\"Amount\", type text}})",
    r#"Table.AddColumn(T, "Label", each if [Kind] = null then "none" else [Kind] & "-" & Text.From([Id]), type text)"#,
    r#"Table.AddColumn(T, "Mixed", each if [Id] = null then "x" else [Amount])"#,
    r#"Table.AddColumn(T, "Whole", each _)"#,
    r#"Table.AddIndexColumn(T, "Row", 1, 2)"#,
    r#"Table.ReplaceValue(T, null, each [Id], Replacer.ReplaceValue, {"Kind", "Amount"})"#,
    r#"Table.TransformColumns(T, {{"Kind", Text.Upper, type text}})"#,
    r#"Table.RenameColumns(Table.RemoveColumns(T, {"Day"}), {{"Id", "Key"}})"#,
    "Table.Range(T, 65000, 1000)",
    "Table.Skip(Table.FirstN(T, 66000), 3)",
    "Table.FirstN(T, each [Id] = null or [Id] < 66000)",
    "Table.LastN(T, 5000)",
    "#table({\"First\"}, {{Table.FirstValue(T, 1)}})",
    r#"Table.Combine({T, Table.SelectColumns(T, {"Kind", "Id"}), #table({"Id", "Extra"}, {{1, "e"}})})"#,
    r#"T & #table({"Id"}, {{1}})"#,
    r#"T[[Kind], [Id]]"#,
];

#[test]
fn steps_on_a_parquet_table_give_what_they_give_on_its_records() {
    let bytes = many_rows();
    let loose = "Table.FromRecords(Table.ToRecords(Doc), Value.Type(Doc))";

    for step in STEPS {
        let query = format!(
            "let Of = (T) => {step}, X = Of(Doc), Y = Of({loose}) in \
             {{Table.RowCount(X), Table.ColumnNames(X) = Table.ColumnNames(Y), \
             Table.RowCount(Table.SelectRowsWithErrors(X)) = Table.RowCount(Table.SelectRowsWithErrors(Y)), \
             Table.RemoveRowsWithErrors(X) = Table.RemoveRowsWithErrors(Y)}}"
        );
        let checked = match eval_steps(bytes.clone(), Limits::default(), &query) {
            Ok(Value::List(l)) => l,
            other => panic!("{step}: {other:?}"),
        };
        let got: Vec<Value> = checked
            .items()
            .iter()
            .map(|c| c.resolved().unwrap())
            .collect();

        assert!(
            matches!(got[0], Value::Number(n) if n > 0.0),
            "{step}: {got:?}"
        );
        assert_eq!(got[1], Value::Logical(true), "{step}: names");
        assert_eq!(got[2], Value::Logical(true), "{step}: errors");
        assert_eq!(got[3], Value::Logical(true), "{step}: values");
    }
}

#[test]
fn a_table_over_the_row_limit_loads_with_the_usual_steps() {
    let limits = Limits {
        max_rows: 1_000,
        ..Limits::default()
    };
    let bytes = many_rows();

    for step in STEPS {
        let query = format!("Table.RowCount(let T = Doc in {step})");

        let rows = eval_steps(bytes.clone(), limits, &query);

        assert!(
            matches!(rows, Ok(Value::Number(n)) if n > 0.0),
            "{step}: {rows:?}"
        );
    }
}

#[test]
fn a_step_that_needs_every_cell_still_stops_at_the_row_limit() {
    let limits = Limits {
        max_rows: 1_000,
        ..Limits::default()
    };
    let bytes = many_rows();

    for step in [
        r#"Table.Sort(Doc, "Id")"#,
        r#"Table.Group(Doc, "Kind", {{"n", Table.RowCount}})"#,
        "Table.ToRecords(Doc)",
        "Doc[Id]",
        "Doc{[Id = 3]}",
        r#"Table.FromPartitions("Part", {{1, Doc}})"#,
    ] {
        let result = eval_steps(bytes.clone(), limits, step);

        assert!(
            matches!(
                result,
                Err(MError::LimitExceeded {
                    kind: LimitKind::Rows,
                    limit: 1_000,
                })
            ),
            "{step}: {result:?}"
        );
    }
}

#[test]
fn a_table_that_does_not_fit_in_memory_is_not_read() {
    let limits = Limits {
        max_table_bytes: 1_000_000,
        ..Limits::default()
    };

    let result = eval_steps(many_rows(), limits, "Doc");

    assert!(
        matches!(
            result,
            Err(MError::LimitExceeded {
                kind: LimitKind::TableBytes,
                ..
            })
        ),
        "{result:?}"
    );
}

fn kept_rows(condition: &str) -> Result<Vec<usize>, MError> {
    let query = format!(
        r#"let Least = 60000, T = Table.AddIndexColumn(Doc, "Row") in
        Table.Column(Table.SelectRows(T, {condition}), "Row")"#
    );
    let Value::List(rows) = eval_steps(many_rows(), Limits::default(), &query)? else {
        panic!("a list");
    };
    Ok(rows
        .items()
        .iter()
        .map(|r| match r.resolved().unwrap() {
            Value::Number(n) => n as usize,
            other => panic!("{other:?}"),
        })
        .collect())
}

#[test]
fn a_filter_keeps_exactly_the_rows_that_match() {
    let id = |i: usize| !i.is_multiple_of(11);
    let day = |i: usize| (!i.is_multiple_of(7)).then_some(19_000 + i % 900);
    let kind = |i: usize| (!i.is_multiple_of(5)).then_some(["a", "b", "12"][i % 3]);
    let amount = |i: usize| (!i.is_multiple_of(13)).then_some(i as f64 / 8.0);
    type Case<'a> = (&'a str, &'a dyn Fn(usize) -> bool);
    let cases: [Case<'_>; 8] = [
        (
            "each [Day] <> null and [Day] >= #date(2022, 6, 1) and [Day] < #date(2023, 2, 1)",
            &|i| day(i).is_some_and(|d| (19_144..19_389).contains(&d)),
        ),
        (
            r#"each [Kind] = "a" or [Amount] <> null and [Amount] > 5000"#,
            &|i| kind(i) == Some("a") || amount(i).is_some_and(|a| a > 5000.0),
        ),
        (r#"each [Kind] <> "a""#, &|i| kind(i) != Some("a")),
        ("each [Id] <> null and Least + 5 <= [Id]", &|i| {
            id(i) && i >= 60_005
        }),
        ("each [Id] = [Row]", &|i| id(i)),
        ("each [Kind] <> null and Text.Length([Kind]) = 2", &|i| {
            kind(i) == Some("12")
        }),
        ("each not ([Id] = null)", &|i| id(i)),
        ("(r) => r[Id] = null and Record.FieldCount(r) = 5", &|i| {
            !id(i)
        }),
    ];

    for (condition, matches) in cases {
        let kept = kept_rows(condition).unwrap();

        let expected: Vec<usize> = (0..MANY_ROWS).filter(|&i| matches(i)).collect();
        assert!(!expected.is_empty(), "{condition}");
        assert!(kept == expected, "{condition}: {} rows", kept.len());
    }
}

#[test]
fn a_filter_that_compares_with_null_is_an_error() {
    assert!(matches!(
        kept_rows("each [Id] > 5"),
        Err(MError::Evaluation { .. })
    ));
}

#[test]
fn a_value_that_changes_is_worked_out_for_every_row() {
    let kept = kept_rows("each Number.Random() < 0.5").unwrap();

    assert!((1..MANY_ROWS).contains(&kept.len()), "{}", kept.len());
}

#[test]
fn a_failing_value_to_replace_stops_the_step() {
    for table in ["Doc", "Table.FromRecords(Table.ToRecords(Doc))"] {
        for (old, new) in [(r#"each error "no""#, "1"), ("1", r#"each error "no""#)] {
            let step = format!(
                r#"Table.ReplaceValue({table}, {old}, {new}, Replacer.ReplaceValue, {{"Id"}})"#
            );

            let result = eval_steps(
                sample_parquet_bytes(Compression::SNAPPY),
                Limits::default(),
                &format!("Table.RowCount({step})"),
            );

            assert!(
                matches!(result, Err(MError::Evaluation { .. })),
                "{step}: {result:?}"
            );
        }
    }
}

fn over_table_bytes(result: &Result<Value, MError>) -> bool {
    matches!(
        result,
        Err(MError::LimitExceeded {
            kind: LimitKind::TableBytes,
            ..
        })
    )
}

#[test]
fn a_short_column_of_long_texts_stops_at_the_memory_limit() {
    let limits = Limits {
        max_table_bytes: 1_000_000,
        ..Limits::default()
    };
    let bytes = sample_parquet_bytes(Compression::SNAPPY);
    let step =
        |length: usize| format!(r#"Table.AddColumn(Doc, "Long", each Text.Repeat("x", {length}))"#);

    let fits = eval_steps(bytes.clone(), limits, &step(1_000));
    let too_long = eval_steps(bytes, limits, &step(600_000));

    assert!(fits.is_ok(), "{fits:?}");
    assert!(over_table_bytes(&too_long), "{too_long:?}");

    let mixed = r#"Table.AddColumn(Doc, "Long", each if [Id] = 10 then error "no" else Text.Repeat("x", 600000))"#;
    let with_an_error = eval_steps(sample_parquet_bytes(Compression::SNAPPY), limits, mixed);
    assert!(over_table_bytes(&with_an_error), "{with_an_error:?}");
}

#[test]
fn parts_that_only_fit_apart_stop_at_the_memory_limit() {
    let limits = Limits {
        max_table_bytes: 4_000_000,
        ..Limits::default()
    };
    let bytes = many_rows();

    let one = eval_steps(bytes.clone(), limits, "Doc");
    assert!(one.is_ok(), "{one:?}");

    for step in [
        "Doc & Doc",
        "Table.Combine({Doc, Doc})",
        r#"Table.AddColumn(Doc, "Text", each Text.Repeat("x", 40))"#,
    ] {
        let both = eval_steps(bytes.clone(), limits, step);

        assert!(over_table_bytes(&both), "{step}: {both:?}");
    }
}

#[derive(Debug)]
struct Unsized(usize);

impl BinarySource for Unsized {
    fn load(&self, _max_bytes: u64) -> Result<Vec<u8>, MError> {
        Ok(vec![0; self.0])
    }
}

#[test]
fn every_read_of_a_binary_has_its_own_size_limit() {
    let binary = BinaryValue::lazy(Arc::new(Unsized(50)));

    let sizes = [10, 100, 10].map(|limit| binary.bytes(limit).map(|b| b.len()).ok());

    assert_eq!(sizes, [None, Some(50), None]);
}

#[derive(Debug, Default)]
struct ReadMeanwhile {
    binary: OnceLock<BinaryValue>,
    started: AtomicBool,
}

impl BinarySource for ReadMeanwhile {
    fn load(&self, max_bytes: u64) -> Result<Vec<u8>, MError> {
        if max_bytes < 50 && !self.started.swap(true, Ordering::SeqCst) {
            let other = self.binary.get().unwrap().clone();
            std::thread::spawn(move || other.bytes(100).unwrap())
                .join()
                .unwrap();
        }
        Ok(vec![0; if max_bytes < 50 { 5 } else { 50 }])
    }
}

#[test]
fn a_binary_that_another_reader_loads_meanwhile_keeps_the_size_limit() {
    let source = Arc::new(ReadMeanwhile::default());
    let binary = BinaryValue::lazy(source.clone());
    source.binary.set(binary.clone()).unwrap();

    let read = binary.bytes(10);

    assert!(source.started.load(Ordering::SeqCst));
    assert!(
        matches!(
            read,
            Err(MError::LimitExceeded {
                kind: LimitKind::Bytes,
                limit: 10
            })
        ),
        "{read:?}"
    );
}
