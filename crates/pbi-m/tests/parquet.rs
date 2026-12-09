//! `Parquet.Document` decoding and hostile-Parquet pre-validation tests.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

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
    BlobEntry, BlobResolver, Engine, EvalOptions, Lazy, Limits, MError, ResolverError, TableValue,
    Value,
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

fn eval_parquet(bytes: Vec<u8>, max_rows: usize) -> Result<Value, MError> {
    let engine = Engine::new(EvalOptions {
        resolver: Arc::new(MemoryResolver(bytes)),
        limits: Limits {
            max_rows,
            ..Limits::default()
        },
        ..EvalOptions::default()
    });
    let query = r#"let B = AzureStorage.Blobs("https://example.invalid") in Parquet.Document(B{[Name="data.parquet"]}[Content])"#;
    engine.evaluate_query(query, &IndexMap::new())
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
