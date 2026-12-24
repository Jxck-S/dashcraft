// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
// Source: crates/vertipaq/tests/encode.rs (synthetic cases), adapted to this crate's reader.

//! Encoder tests on synthetic data: every encoded column decodes back to its input through the
//! reader (`decode_idf`, `parse_dictionary`, the reader's Arrow conversion).

use std::sync::Arc;

use arrow::array::{
    ArrayRef, BinaryArray, BooleanArray, Decimal128Array, Float64Array, Int64Array, StringArray,
    TimestampMicrosecondArray,
};
use pbi_model::DataType;

use super::*;
use crate::vertipaq::convert::{DECIMAL_PRECISION, Source, convert};
use crate::vertipaq::idfmeta::{HYBRID_RLE_CLASS, SegmentEncoding, XM123_CLASS};
use crate::vertipaq::{Dictionary, decode_idf, parse_dictionary, parse_idfmeta};

/// Decodes an encoded column with the reader's pipeline into an Arrow array.
fn decode_array(e: &EncodedColumn, logical: &DataType) -> ArrayRef {
    let meta = parse_idfmeta(&e.idfmeta).unwrap();
    let mut ids = Vec::new();
    decode_idf(&e.idf, &meta, u64::MAX, &mut ids).unwrap();
    assert_eq!(ids.len() as u64, e.stats.rows);
    let dictionary = e
        .dictionary
        .as_ref()
        .map(|d| parse_dictionary(d, &DecodeLimits::DEFAULT).unwrap());
    let source = match (e.stats.kind, &dictionary) {
        (DictionaryEncoding::Value, _) => Source::Value {
            base_id: e.stats.base_id,
            magnitude: e.stats.magnitude,
        },
        (_, Some(d)) => Source::Dictionary(d),
        (_, None) => Source::Blank,
    };
    let converted = convert(&ids, &source, logical, u64::MAX).unwrap();
    assert_eq!(converted.invalid.count, 0, "{:?}", converted.invalid.first);
    converted.array
}

fn decode(e: &EncodedColumn, logical: &DataType) -> Vec<CellValue> {
    cells_from_arrow(decode_array(e, logical).as_ref()).unwrap()
}

/// Encodes, decodes, checks equality and determinism, and returns the encoded column.
fn round_trip(values: &[CellValue], logical: DataType, options: &EncodeOptions) -> EncodedColumn {
    let e = encode_column(values, &logical, options).unwrap();
    let back = decode(&e, &logical);
    if back != values {
        let k = back
            .iter()
            .zip(values)
            .position(|(a, b)| a != b)
            .unwrap_or(back.len().min(values.len()));
        panic!(
            "{logical:?} round trip differs at row {k} of {}/{}: {:?} vs {:?}",
            back.len(),
            values.len(),
            back.get(k),
            values.get(k)
        );
    }
    assert_eq!(e.stats.rows, values.len() as u64);
    assert_eq!(encode_column(values, &logical, options).unwrap(), e);
    e
}

/// Arrow array → cells → encoder → reader → the same Arrow array.
fn arrow_round_trip(array: &ArrayRef, logical: DataType, options: &EncodeOptions) {
    let cells = cells_from_arrow(array.as_ref()).unwrap();
    let e = encode_column(&cells, &logical, options).unwrap();
    assert_eq!(
        decode_array(&e, &logical).as_ref(),
        array.as_ref(),
        "{logical:?}"
    );
}

fn opts() -> EncodeOptions {
    EncodeOptions::default()
}

fn hash() -> EncodeOptions {
    EncodeOptions {
        encoding: EncodingRequest::Hash,
        ..opts()
    }
}

fn value() -> EncodeOptions {
    EncodeOptions {
        encoding: EncodingRequest::Value { params: None },
        ..opts()
    }
}

fn strings_of(d: Dictionary) -> Vec<String> {
    match d {
        Dictionary::String(v) => v,
        other => panic!("{other:?}"),
    }
}

/// `(compressed, contains_empty)` of each page of a string `.dictionary`.
fn pages(bytes: &[u8]) -> Vec<(bool, u8)> {
    let u32_at = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let u64_at = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap()) as usize;
    let count = u64_at(45);
    let mut at = 53;
    let mut out = Vec::new();
    for _ in 0..count {
        let contains_empty = bytes[at + 8];
        let compressed = bytes[at + 25] == 1;
        at += 30;
        if compressed {
            let single = u32_at(at + 4) == crate::vertipaq::dictionary::HUFFMAN_SINGLE_CHARSET;
            at += 16 + usize::from(single) + 4 + 128;
            at += 8 + u64_at(at);
        } else {
            at += 24 + u64_at(at + 16);
        }
        assert_eq!(bytes[at..at + 4], [0xCD, 0xAB, 0xCD, 0xAB]);
        at += 4;
        out.push((compressed, contains_empty));
    }
    out
}

/// A small deterministic generator.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

#[test]
fn every_arrow_type_round_trips() {
    let strings: ArrayRef = Arc::new(StringArray::from(vec![
        Some("Acme"),
        None,
        Some(""),
        Some("Outfitters"),
        Some("Acme"),
        Some("Ünïcödé ✓ 𝄞"),
    ]));
    let ints: ArrayRef = Arc::new(Int64Array::from(vec![
        Some(5),
        Some(-7),
        None,
        Some(i64::MAX),
        Some(i64::MIN),
        Some(5),
    ]));
    let doubles: ArrayRef = Arc::new(Float64Array::from(vec![
        Some(1.5),
        Some(-0.25),
        None,
        Some(1e300),
        Some(f64::INFINITY),
        Some(1.0 / 3.0),
    ]));
    let decimals: ArrayRef = Arc::new(
        Decimal128Array::from(vec![Some(12_3400), Some(-5), None, Some(0), Some(12_3400)])
            .with_precision_and_scale(DECIMAL_PRECISION, DECIMAL_SCALE)
            .unwrap(),
    );
    let dates: ArrayRef = Arc::new(TimestampMicrosecondArray::from(vec![
        Some(0),
        None,
        Some(1_700_000_000_123_456),
        Some(-2_208_988_800_000_000), // 1900-01-01
        Some(946_684_800_000_000),
    ]));
    let bools: ArrayRef = Arc::new(BooleanArray::from(vec![
        Some(true),
        None,
        Some(false),
        Some(true),
    ]));
    let binary: ArrayRef = Arc::new(BinaryArray::from_opt_vec(vec![
        Some(b"\x00\x01\xFF".as_slice()),
        None,
        Some(b"".as_slice()),
        Some(b"Acme".as_slice()),
    ]));
    let small_segments = EncodeOptions {
        segment_rows: 2,
        rle_min_run: 1,
        ..hash()
    };
    let compressed = EncodeOptions {
        string_compression: StringCompression::Always,
        wide_long_dictionary: true,
        ..hash()
    };
    for options in [opts(), small_segments, compressed] {
        arrow_round_trip(&strings, DataType::String, &options);
        arrow_round_trip(&ints, DataType::Int64, &options);
        arrow_round_trip(&doubles, DataType::Double, &options);
        arrow_round_trip(&decimals, DataType::Decimal, &options);
        arrow_round_trip(&dates, DataType::DateTime, &options);
        arrow_round_trip(&bools, DataType::Boolean, &options);
        arrow_round_trip(&binary, DataType::Binary, &options);
    }
}

#[test]
fn int64_hash_and_value() {
    let values: Vec<CellValue> = (0..500)
        .map(|i| CellValue::Int((i * 7919) % 103 - 50))
        .collect();
    let e = round_trip(&values, DataType::Int64, &hash());
    assert_eq!(e.stats.kind, DictionaryEncoding::Hash);
    assert_eq!(e.stats.kind_code(), 1);
    assert!(e.stats.is_operating_on_32);
    assert_eq!(e.stats.dictionary_len, 103);
    assert_eq!(e.stats.last_id, 105);
    assert_eq!(e.stats.distinct_values, 103);
    // 103 values: past 72 the engine's hash table has 32 bins (engine: 2 732 bytes)
    assert_eq!(e.stats.dictionary_size, Some(2732));
    let e = round_trip(&values, DataType::Int64, &value());
    assert_eq!(e.stats.kind, DictionaryEncoding::Value);
    assert_eq!(e.stats.kind_code(), 2);
    assert_eq!((e.stats.base_id, e.stats.magnitude), (-53, 1.0));
    assert_eq!((e.stats.min_data_id, e.stats.max_data_id), (3, 105));
    assert!(e.hidx.is_some() && e.dictionary.is_none());
    // 64-bit dictionary values.
    let wide = vec![
        CellValue::Int(i64::MIN),
        CellValue::Int(i64::MAX),
        CellValue::Int(0),
        CellValue::Null,
    ];
    let e = round_trip(&wide, DataType::Int64, &opts());
    assert!(!e.stats.is_operating_on_32);
    assert_eq!(e.dictionary.as_ref().unwrap()[36..40], 8u32.to_le_bytes());
    // Value encoding cannot hold this range.
    assert!(matches!(
        encode_column(&wide, &DataType::Int64, &value()),
        Err(VertipaqError::LimitExceeded { .. })
    ));
}

#[test]
fn double_and_datetime() {
    let mut values: Vec<CellValue> = (0..300)
        .map(|i| CellValue::Real(f64::from(i % 37) * 0.25 - 3.0))
        .collect();
    values.extend([
        CellValue::Real(f64::MAX),
        CellValue::Real(f64::MIN_POSITIVE),
        CellValue::Real(f64::INFINITY),
        CellValue::Null,
        CellValue::Real(-0.0),
        CellValue::Real(0.0),
    ]);
    let e = round_trip(&values, DataType::Double, &opts());
    assert_eq!(e.stats.storage_type, StorageType::Real);
    assert_eq!(e.stats.storage_type.code(), 8);
    assert_eq!(e.stats.xm_type, 1);
    assert!(e.stats.has_nulls);
    let dates: Vec<CellValue> = (0..1000)
        .map(|i| CellValue::DateTime(45_000.0 + f64::from(i / 3) + 0.5))
        .collect();
    let e = round_trip(&dates, DataType::DateTime, &opts());
    assert_eq!(e.stats.db_type, 7);
    assert_eq!(e.stats.distinct_values, 334);
}

#[test]
fn decimal_value_encoding_picks_magnitude() {
    // Multiples of 0.001 currency units (raw × 10 000 → multiples of 10).
    let values: Vec<CellValue> = (0..50)
        .map(|i| CellValue::Decimal(437_020 + i * 1_250))
        .collect();
    let e = round_trip(&values, DataType::Decimal, &opts());
    assert_eq!(e.stats.kind, DictionaryEncoding::Value);
    assert_eq!(e.stats.magnitude, 0.1);
    assert_eq!(e.stats.base_id, 43_702 - 3);
    assert_eq!(e.stats.db_type, 6);
    assert_eq!(
        parse_idfmeta(&e.idfmeta).unwrap().segments[0]
            .stats
            .original_min_segment_data_id,
        3
    );
    // Whole currency units → Magnitude 10^-4.
    let whole: Vec<CellValue> = [9, 12, 399, 9]
        .iter()
        .map(|n| CellValue::Decimal(n * 10_000))
        .collect();
    let e = round_trip(&whole, DataType::Decimal, &opts());
    assert_eq!((e.stats.base_id, e.stats.magnitude), (6, 0.0001));
    assert_eq!(
        e.stats.distinct_states, e.stats.distinct_values,
        "a .hidx was written"
    );
    let no_hidx = EncodeOptions {
        build_hidx: false,
        ..opts()
    };
    let e = round_trip(&whole, DataType::Decimal, &no_hidx);
    assert!(e.hidx.is_none());
    assert_eq!(e.stats.distinct_states, 391, "id range without a .hidx");
    // Forced parameters, and forced hash.
    let forced = EncodeOptions {
        encoding: EncodingRequest::Value {
            params: Some(ValueParams {
                base_id: 0,
                magnitude: 0.01,
            }),
        },
        ..opts()
    };
    let e = round_trip(&whole, DataType::Decimal, &forced);
    assert_eq!(e.stats.base_id, 0);
    round_trip(&whole, DataType::Decimal, &hash());
    // Huge spreads fall back to hash encoding.
    let wide = vec![
        CellValue::Decimal(1),
        CellValue::Decimal(i64::MAX),
        CellValue::Null,
    ];
    let e = round_trip(&wide, DataType::Decimal, &opts());
    assert_eq!(e.stats.kind, DictionaryEncoding::Hash);
}

#[test]
fn doubles_scaled_by_a_power_of_ten_are_value_encoded() {
    let doubles: Vec<CellValue> = (1..=300)
        .map(|i| CellValue::Real(f64::from(i) / 2.5))
        .collect();
    let e = round_trip(&doubles, DataType::Double, &value());
    assert_eq!((e.stats.base_id, e.stats.magnitude), (1, 10.0));
}

#[test]
fn strings_with_unicode_and_empties() {
    let words = [
        "",
        "a",
        "Zürich",
        "東京",
        "emoji 😀 pair",
        "naïve café",
        "tab\tnew\nline",
        "ÿ",
        "ĀĂ",
    ];
    let mut values: Vec<CellValue> = (0..400)
        .map(|i| CellValue::Text(words[i % words.len()].into()))
        .collect();
    values.insert(7, CellValue::Null);
    let e = round_trip(&values, DataType::String, &opts());
    assert_eq!(e.stats.dictionary_flags, 3);
    assert_eq!(e.stats.db_type, 130);
    assert_eq!(
        e.stats.longest_string,
        "emoji 😀 pair".encode_utf16().count() as u64
    );
    assert!(!e.stats.is_unique);
    let bytes = e.dictionary.as_deref().unwrap();
    assert_eq!(pages(bytes), [(false, 1)]);
    // First-occurrence order.
    let d = strings_of(parse_dictionary(bytes, &DecodeLimits::DEFAULT).unwrap());
    assert_eq!(d[..3], ["", "a", "Zürich"]);
}

#[test]
fn binary_is_stored_as_base64_text() {
    let values = vec![
        CellValue::Binary(b"\x00\x01\xFF".to_vec()),
        CellValue::Null,
        CellValue::Binary(Vec::new()),
        CellValue::Binary(b"\x00\x01\xFF".to_vec()),
    ];
    let e = round_trip(&values, DataType::Binary, &opts());
    assert_eq!(e.stats.storage_type, StorageType::String);
    assert_eq!(e.stats.db_type, 128);
    let d = parse_dictionary(e.dictionary.as_deref().unwrap(), &DecodeLimits::DEFAULT).unwrap();
    assert_eq!(strings_of(d), ["AAH/", ""]);
}

#[test]
fn boolean_column() {
    let values: Vec<CellValue> = (0..200).map(|i| CellValue::Bool(i % 3 == 0)).collect();
    let e = round_trip(&values, DataType::Boolean, &opts());
    assert_eq!(e.stats.db_type, 11);
    assert!(e.stats.is_operating_on_32);
    // Ints 0/1 are accepted for booleans; other ints are not.
    let ints = vec![CellValue::Int(1), CellValue::Int(0)];
    let e = encode_column(&ints, &DataType::Boolean, &opts()).unwrap();
    assert_eq!(
        decode(&e, &DataType::Boolean),
        vec![CellValue::Bool(true), CellValue::Bool(false)]
    );
    assert!(encode_column(&[CellValue::Int(2)], &DataType::Boolean, &opts()).is_err());
}

#[test]
fn blanks_in_every_encoding() {
    let ints: Vec<CellValue> = (0..300)
        .map(|i| {
            if i % 4 == 0 {
                CellValue::Null
            } else {
                CellValue::Int(i % 9 + 100)
            }
        })
        .collect();
    for o in [hash(), value()] {
        let e = round_trip(&ints, DataType::Int64, &o);
        assert!(e.stats.has_nulls && e.stats.is_nullable);
        let seg = &parse_idfmeta(&e.idfmeta).unwrap().segments[0];
        assert!(seg.stats.has_nulls);
        assert_eq!(seg.stats.min_data_id, 3, "the null id is not the minimum");
    }
    let all_null = vec![CellValue::Null; 100];
    for logical in [
        DataType::String,
        DataType::Int64,
        DataType::Decimal,
        DataType::Double,
    ] {
        let e = round_trip(&all_null, logical, &opts());
        assert_eq!(e.stats.distinct_values, 0);
        assert_eq!(e.stats.id_range, 0);
    }
    // Hash-encoded columns of blanks are written like the engine's (calculated columns of
    // every type that are always blank): no `.dictionary`, `LastId` 2, one distinct state,
    // original minimum id 0x8000_0000, and the observed `DictionaryStorage.Size`.
    for (logical, size) in [
        (DataType::Int64, 1296),
        (DataType::String, 16904),
        (DataType::Double, 2280),
        (DataType::DateTime, 2280),
    ] {
        let e = round_trip(&all_null, logical.clone(), &hash());
        assert!(e.dictionary.is_none(), "{logical:?}");
        let s = &e.stats;
        assert_eq!(
            (s.last_id, s.distinct_states, s.dictionary_size),
            (2, 1, Some(size))
        );
        assert_eq!(s.original_min_segment_data_id, 0x8000_0000);
        assert_eq!(s.is_operating_on_32, logical == DataType::Int64);
        assert_eq!((s.min_data_id, s.max_data_id, s.rle_runs()), (2, 2, 1));
        let seg = &parse_idfmeta(&e.idfmeta).unwrap().segments[0];
        assert_eq!(seg.stats.original_min_segment_data_id, 0x8000_0000);
    }
}

#[test]
fn all_equal_and_long_runs_use_rle() {
    let same = vec![CellValue::Text("same".into()); 10_000];
    let e = round_trip(&same, DataType::String, &opts());
    let seg = &parse_idfmeta(&e.idfmeta).unwrap().segments[0];
    assert_eq!((seg.stats.rle_runs, seg.stats.others_rle_runs), (1, 0));
    assert_eq!(seg.subsegment.unwrap().records, 0);
    assert!(matches!(seg.encoding(), SegmentEncoding::HybridRle { .. }));
    // Mixed: long runs and short noise between them.
    let mut rng = Rng(7);
    let mut values = Vec::new();
    for block in 0..40 {
        if block % 2 == 0 {
            let id = rng.below(5) as i64;
            values.extend(std::iter::repeat_n(
                CellValue::Int(id),
                64 + rng.below(500) as usize,
            ));
        } else {
            values.extend((0..rng.below(70)).map(|_| CellValue::Int(rng.below(20) as i64)));
        }
    }
    let e = round_trip(&values, DataType::Int64, &opts());
    let s = e.stats.segments[0];
    assert!(s.rle_runs >= 20 && s.others_rle_runs >= 10, "{s:?}");
    assert_eq!(e.stats.rle_runs(), s.rle_runs);
    assert_eq!(e.stats.others_rle_runs(), s.others_rle_runs);
    // Below the threshold everything is bit-packed.
    let short: Vec<CellValue> = (0..2000).map(|i| CellValue::Int(i / 63)).collect();
    let e = round_trip(&short, DataType::Int64, &opts());
    assert_eq!(
        (
            e.stats.segments[0].rle_runs,
            e.stats.segments[0].others_rle_runs
        ),
        (0, 1)
    );
    let o = EncodeOptions {
        rle_min_run: 10,
        ..opts()
    };
    let e = round_trip(&short, DataType::Int64, &o);
    assert!(e.stats.segments[0].rle_runs > 30);
}

#[test]
fn many_distinct_values() {
    let values: Vec<CellValue> = (0..100_000)
        .map(|i| CellValue::Text(format!("value-{}", (i * 7) % 99_991)))
        .collect();
    let e = round_trip(&values, DataType::String, &opts());
    assert_eq!(e.stats.distinct_values, 99_991);
    assert_eq!(e.stats.segments[0].bit_width, 21);
    let ints: Vec<CellValue> = (0..100_000i64)
        .map(|i| CellValue::Int(i * 1_000_003))
        .collect();
    let e = round_trip(&ints, DataType::Int64, &opts());
    assert_eq!(e.stats.dictionary_len, 100_000);
    // all distinct, but 8-byte values: the engine writes IsUnique 0 for those
    assert!(!e.stats.is_unique);
    let small: Vec<CellValue> = (0..1000i64).map(|i| CellValue::Int(i * 7)).collect();
    assert!(round_trip(&small, DataType::Int64, &hash()).stats.is_unique);
}

/// Without a hint, int64 columns are value-encoded when they have at most 20 rows per distinct
/// value and the ids stay below 2^31 (engine sweep: 15 and 20 rows per value value-encoded, 22
/// to 100 hashed, a 4·10^9-wide range hashed).
#[test]
fn int64_auto_choice_follows_rows_per_value() {
    let column = |rows: i64, distinct: i64| -> Vec<CellValue> {
        (1..=rows)
            .map(|v| CellValue::Int((v * 7) % distinct))
            .collect()
    };
    for (rows, distinct, kind) in [
        (1000, 50, DictionaryEncoding::Value),
        (30_000, 2000, DictionaryEncoding::Value),
        (5000, 300, DictionaryEncoding::Value),
        (30_000, 1364, DictionaryEncoding::Hash),
        (30_000, 1000, DictionaryEncoding::Hash),
        (1000, 30, DictionaryEncoding::Hash),
        (5000, 2, DictionaryEncoding::Hash),
    ] {
        let e = round_trip(&column(rows, distinct), DataType::Int64, &opts());
        assert_eq!(e.stats.kind, kind, "{rows} rows, {distinct} values");
    }
    let sparse: Vec<CellValue> = (1..=4000i64)
        .map(|v| CellValue::Int(v * 1_000_003))
        .collect();
    assert_eq!(
        round_trip(&sparse, DataType::Int64, &opts()).stats.kind,
        DictionaryEncoding::Hash
    );
    let blanks = vec![CellValue::Null; 10];
    assert_eq!(
        round_trip(&blanks, DataType::Int64, &opts()).stats.kind,
        DictionaryEncoding::Hash
    );
}

#[test]
fn multiple_segments() {
    let mut rng = Rng(99);
    let values: Vec<CellValue> = (0..10_500)
        .map(|i| match i % 11 {
            0 => CellValue::Null,
            _ if i > 5000 && i < 6000 => CellValue::Int(42),
            _ => CellValue::Int(rng.below(3000) as i64),
        })
        .collect();
    for encoding in [
        EncodingRequest::Hash,
        EncodingRequest::Value { params: None },
    ] {
        let o = EncodeOptions {
            encoding,
            segment_rows: 1000,
            ..opts()
        };
        let e = round_trip(&values, DataType::Int64, &o);
        assert_eq!(e.stats.segment_count(), 11);
        assert_eq!(e.stats.records_per_segment, 1000);
        assert_eq!(e.stats.segments.last().unwrap().records, 500);
        let meta = parse_idfmeta(&e.idfmeta).unwrap();
        assert_eq!(meta.segments.len(), 11);
    }
    // The default segment size (2^20 rows) splits larger columns.
    let big: Vec<CellValue> = (0..(1u32 << 20) + 5)
        .map(|i| CellValue::Int(i64::from(i % 1000)))
        .collect();
    let e = round_trip(&big, DataType::Int64, &opts());
    assert_eq!(e.stats.segment_count(), 2);
    assert_eq!(e.stats.segments[1].records, 5);
}

/// RowNumber segments are XM123 (`first_run_value`, `first_run_value + 1`, …), which the reader
/// does not decode (it reports them as unsupported); decode them here.
fn row_number_ids(e: &EncodedColumn) -> Vec<i64> {
    let meta = parse_idfmeta(&e.idfmeta).unwrap();
    let mut out = Vec::new();
    for seg in &meta.segments {
        assert_eq!(
            seg.encoding(),
            SegmentEncoding::Unsupported {
                class: HYBRID_RLE_CLASS,
                sub_class: XM123_CLASS
            }
        );
        let first = i64::from(seg.first_run_value);
        out.extend((0..seg.records as i64).map(|k| first + k + e.stats.base_id));
    }
    out
}

#[test]
fn row_numbers() {
    for rows in [0u64, 1, 24, 9503] {
        let e = encode_row_number(rows, &opts()).unwrap();
        assert_eq!(row_number_ids(&e), (0..rows as i64).collect::<Vec<_>>());
        assert_eq!(e.stats.distinct_states, rows);
        assert_eq!((e.stats.base_id, e.stats.magnitude), (-3, 1.0));
        // one entry: the XM123 marker and the row count
        assert_eq!(e.idf[8..12], u32::MAX.to_le_bytes());
        assert_eq!(e.idf[12..16], (rows as u32).to_le_bytes());
    }
    let o = EncodeOptions {
        segment_rows: 100,
        ..opts()
    };
    let e = encode_row_number(1050, &o).unwrap();
    assert_eq!(e.stats.segment_count(), 11);
    assert_eq!(row_number_ids(&e), (0..1050).collect::<Vec<_>>());
    // A later partition continues the table's row numbers.
    let e = encode_row_number_from(1050, 10, &o).unwrap();
    assert_eq!(row_number_ids(&e), (1050..1060).collect::<Vec<_>>());
    assert_eq!((e.stats.min_data_id, e.stats.max_data_id), (1053, 1062));
}

#[test]
fn huffman_pages() {
    let mut rng = Rng(3);
    let ascii: Vec<CellValue> = (0..3000)
        .map(|i| {
            let len = rng.below(30) as usize;
            let s: String = (0..len)
                .map(|_| (b'a' + rng.below(6) as u8) as char)
                .collect();
            CellValue::Text(format!("{s}{}", i % 500))
        })
        .collect();
    let mixed: Vec<CellValue> = (0..800)
        .map(|i| CellValue::Text(format!("{}-é東😀-{}", i % 97, "ab".repeat(i % 5))))
        .collect();
    let empties = vec![
        CellValue::Text(String::new()),
        CellValue::Text("x".into()),
        CellValue::Text(String::new()),
    ];
    for mode in [StringCompression::Always, StringCompression::WhenSmaller] {
        for (values, max_page_chars) in [(&ascii, 4096u64), (&mixed, 1 << 20), (&empties, 1 << 20)]
        {
            let o = EncodeOptions {
                string_compression: mode,
                max_page_chars,
                ..opts()
            };
            let e = round_trip(values, DataType::String, &o);
            let pages = pages(e.dictionary.as_deref().unwrap());
            if mode == StringCompression::Always {
                assert!(pages.iter().all(|p| p.0));
            }
            if max_page_chars == 4096 {
                assert!(pages.len() > 5, "pages split");
            }
        }
    }
    // Default: pages of 8 192 units or more are compressed (single and multiple character sets).
    let ascii: Vec<CellValue> = (0..2000)
        .map(|i| CellValue::Text(format!("Product {i:05}")))
        .collect();
    let mixed: Vec<CellValue> = (0..2000)
        .map(|i| CellValue::Text(format!("Größe Ω {i}")))
        .collect();
    for values in [ascii, mixed] {
        let e = round_trip(&values, DataType::String, &opts());
        assert_eq!(pages(e.dictionary.as_deref().unwrap()), [(true, 0)]);
        let never = EncodeOptions {
            string_compression: StringCompression::Never,
            ..opts()
        };
        let e = round_trip(&values, DataType::String, &never);
        assert_eq!(pages(e.dictionary.as_deref().unwrap()), [(false, 0)]);
    }
    // One repeated symbol stays plain.
    let one: Vec<CellValue> = vec![CellValue::Text("a".repeat(9000))];
    let e = round_trip(&one, DataType::String, &opts());
    assert_eq!(pages(e.dictionary.as_deref().unwrap()), [(false, 0)]);
}

#[test]
fn uncompressed_pages_split() {
    let values: Vec<CellValue> = (0..1000)
        .map(|i| CellValue::Text(format!("s{i}")))
        .collect();
    let o = EncodeOptions {
        max_page_chars: 100,
        ..opts()
    };
    let e = round_trip(&values, DataType::String, &o);
    assert!(pages(e.dictionary.as_deref().unwrap()).len() > 40);
    // the page split does not change the size: 17 072 + 8 × 1 000 + 2 × 4 890 units
    assert_eq!(e.stats.dictionary_size, Some(34_852));
}

#[test]
fn dictionary_seed_keeps_ids() {
    let text = |s: &[&str]| -> Vec<CellValue> {
        s.iter().map(|s| CellValue::Text(s.to_string())).collect()
    };
    let o = EncodeOptions {
        dictionary_seed: text(&["c", "b", "a", "unused", "b"]),
        ..opts()
    };
    let e = round_trip(&text(&["a", "b", "c", "d", "a"]), DataType::String, &o);
    let d = parse_dictionary(e.dictionary.as_deref().unwrap(), &DecodeLimits::DEFAULT).unwrap();
    assert_eq!(strings_of(d), ["c", "b", "a", "unused", "d"]);
    assert_eq!(e.stats.distinct_values, 4);
    assert_eq!(e.stats.last_id, 7);
}

#[test]
fn hidx_for_value_encoding() {
    let values: Vec<CellValue> = (0..731).map(|i| CellValue::Int(i % 52 + 1)).collect();
    let e = round_trip(&values, DataType::Int64, &value());
    let h = hidx::tests::parse(e.hidx.as_deref().unwrap());
    assert_eq!(h.records, 52);
    assert_eq!(h.bins, 16);
    assert!(h.overflow.is_empty());
    assert_eq!(e.hidx.as_ref().unwrap().len(), 1133);
}

#[test]
fn empty_column() {
    for logical in [DataType::String, DataType::Int64, DataType::Decimal] {
        let e = round_trip(&[], logical, &opts());
        assert_eq!(e.stats.segment_count(), 1);
        assert_eq!(e.stats.rows, 0);
    }
}

#[test]
fn rejects_bad_input() {
    let text = vec![CellValue::Text("x".into())];
    assert!(matches!(
        encode_column(&text, &DataType::Int64, &opts()),
        Err(VertipaqError::Unsupported { .. })
    ));
    assert!(encode_column(&text, &DataType::String, &value()).is_err());
    // doubles are value-encoded only when a power of ten makes them integers (engine rule)
    assert!(encode_column(&[CellValue::Real(1.0 / 3.0)], &DataType::Double, &value()).is_err());
    let real = encode_column(
        &[CellValue::Real(0.4), CellValue::Real(2.5)],
        &DataType::Double,
        &value(),
    )
    .unwrap();
    assert_eq!((real.stats.base_id, real.stats.magnitude), (1, 10.0));
    assert!(encode_column(&[], &DataType::Variant, &opts()).is_err());
    let nul = vec![CellValue::Text("x\u{0}y".into())];
    assert!(matches!(
        encode_column(&nul, &DataType::String, &opts()),
        Err(VertipaqError::Unsupported { .. })
    ));
    let forced = |base_id: i64, magnitude: f64| EncodeOptions {
        encoding: EncodingRequest::Value {
            params: Some(ValueParams { base_id, magnitude }),
        },
        ..opts()
    };
    let ints = vec![CellValue::Int(5), CellValue::Int(15)];
    assert!(
        encode_column(&ints, &DataType::Int64, &forced(10, 1.0)).is_err(),
        "id below 3"
    );
    assert!(
        encode_column(&ints, &DataType::Int64, &forced(0, 0.1)).is_err(),
        "not a multiple of 10"
    );
    assert!(encode_column(&ints, &DataType::Int64, &forced(0, -1.0)).is_err());
    assert!(encode_column(&ints, &DataType::Int64, &forced(0, f64::NAN)).is_err());
    assert!(encode_column(&ints, &DataType::Int64, &forced(i64::MIN, 1.0)).is_err());
    let capped = EncodeOptions {
        max_rows: 1,
        ..opts()
    };
    assert!(matches!(
        encode_column(&ints, &DataType::Int64, &capped),
        Err(VertipaqError::LimitExceeded { .. })
    ));
    assert!(encode_row_number(2, &capped).is_err());
    for bad in [
        EncodeOptions {
            segment_rows: 0,
            ..opts()
        },
        EncodeOptions {
            segment_rows: 1 << 40,
            ..opts()
        },
        EncodeOptions {
            rle_min_run: 0,
            ..opts()
        },
    ] {
        assert!(encode_column(&ints, &DataType::Int64, &bad).is_err());
    }
}

#[test]
fn random_columns_round_trip() {
    let mut rng = Rng(0x5eed);
    for case in 0..60 {
        let rows = rng.below(3000) as usize;
        let distinct = 1 + rng.below(if case % 3 == 0 { 5 } else { 2000 });
        let null_rate = rng.below(4);
        let run = 1 + rng.below(150) as usize;
        let mut values = Vec::with_capacity(rows);
        while values.len() < rows {
            let v = if rng.below(10) < null_rate {
                CellValue::Null
            } else {
                CellValue::Int(rng.below(distinct) as i64 * 10 - 7)
            };
            let n = 1 + rng.below(run as u64) as usize;
            values.extend(std::iter::repeat_n(v, n.min(rows - values.len())));
        }
        let o = EncodeOptions {
            segment_rows: 1 + rng.below(4000),
            encoding: if case % 2 == 0 {
                EncodingRequest::Hash
            } else {
                EncodingRequest::Value { params: None }
            },
            ..opts()
        };
        round_trip(&values, DataType::Int64, &o);
        let texts: Vec<CellValue> = values
            .iter()
            .map(|v| match v {
                CellValue::Int(n) => CellValue::Text(format!("t{n}é")),
                _ => CellValue::Null,
            })
            .collect();
        let o = EncodeOptions {
            encoding: EncodingRequest::Auto,
            string_compression: if case % 2 == 0 {
                StringCompression::WhenSmaller
            } else {
                StringCompression::Never
            },
            ..o
        };
        round_trip(&texts, DataType::String, &o);
    }
}

/// Empty column partitions are written like the engine's (the empty DirectQuery partition of
/// a hybrid table). Hybrid segments: base id 0, bookmark bits 1, statistics on the blank id
/// with original minimum 2 (value encoding too). Row numbers: one RLE entry with a count of 0,
/// statistics on the blank id, first run value the next row.
#[test]
fn empty_partitions_match_the_engine() {
    let value = EncodeOptions {
        encoding: EncodingRequest::Value {
            params: Some(ValueParams {
                base_id: -2,
                magnitude: 1.0,
            }),
        },
        ..opts()
    };
    let hash = EncodeOptions {
        dictionary_seed: vec![CellValue::Int(7)],
        ..hash()
    };
    for o in [&value, &hash] {
        let e = encode_column(&[], &DataType::Int64, o).unwrap();
        let seg = &parse_idfmeta(&e.idfmeta).unwrap().segments[0];
        assert_eq!((seg.records, seg.base_id), (0, 0));
        assert_eq!(seg.rle.unwrap().bookmark_bits, 1);
        let st = &seg.stats;
        assert_eq!(
            (
                st.min_data_id,
                st.max_data_id,
                st.original_min_segment_data_id
            ),
            (2, 2, 2)
        );
    }
    let rn = encode_row_number_from(58_304, 0, &opts()).unwrap();
    let seg = &parse_idfmeta(&rn.idfmeta).unwrap().segments[0];
    assert_eq!(seg.rle.unwrap().storage_used_size, 2);
    assert_eq!((seg.stats.min_data_id, seg.stats.max_data_id), (2, 2));
    assert_eq!(seg.first_run_value, 58_307);
    assert_eq!(rn.idf[8..12], u32::MAX.to_le_bytes());
}

// `DictionaryStorage.Size` of hash-encoded long and real dictionaries follows the engine's
// in-memory hash table (64-byte bins, 6 local entries for 4-byte longs, 4 for 8-byte keys,
// grown past a 3/4 load). Expected sizes are the engine's, observed on synthetic models
// (FORMAT-NOTES.md §7.8), for dictionaries of the same length without hash collisions (8-byte
// keys: each collision adds 12 bytes the formula leaves out).
#[test]
fn numeric_dictionary_sizes_follow_the_engine_hash_table() {
    let size = |values: Vec<CellValue>, logical: DataType| {
        round_trip(&values, logical, &hash()).stats.dictionary_size
    };
    // 4-byte longs: (distinct values, engine size), around each growth of the table
    for (n, engine) in [
        (1u64, 1300u64),
        (69, 1572),
        (78, 2632),
        (139, 2876),
        (153, 4980),
        (287, 5516),
        (296, 9648),
        (564, 10720),
        (580, 18976),
        (1150, 21256),
        (1154, 37656),
        (2290, 42200),
        (2315, 75068),
        (20000, 604560),
    ] {
        let values = (0..n)
            .map(|i| CellValue::Int(i64::try_from(i).unwrap()))
            .collect();
        assert_eq!(
            size(values, DataType::Int64),
            Some(engine),
            "{n} 4-byte longs"
        );
    }
    // 8-byte longs (multiples of 1 000 003 past 2^31)
    for (n, engine) in [(4000u64, 163_344u64), (10_000, 342_416), (15_000, 644_560)] {
        let values = (1..=n)
            .map(|i| CellValue::Int(i64::try_from(i * 1_000_003).unwrap()))
            .collect();
        assert_eq!(
            size(values, DataType::Int64),
            Some(engine),
            "{n} 8-byte longs"
        );
    }
    // 8-byte longs (multiples of 10^10) and reals as the engine reports them after a load
    let wide = |n: i64| (0..n).map(|j| CellValue::Int(j * 10_000_000_000)).collect();
    assert_eq!(size(wide(10), DataType::Int64), Some(1376));
    assert_eq!(size(wide(96), DataType::Int64), Some(3088));
    assert_eq!(size(wide(97), DataType::Int64), Some(5144));
    let reals = |n: u32| {
        (0..n)
            .map(|j| CellValue::Real(f64::from(j) + 0.5))
            .collect()
    };
    for (n, engine) in [(1, 1264), (6, 1304), (20, 1416), (49, 2672), (97, 5104)] {
        assert_eq!(size(reals(n), DataType::Double), Some(engine), "{n} reals");
    }
    let dates = (0..6)
        .map(|j| CellValue::DateTime(36_526.0 + f64::from(j)))
        .collect();
    assert_eq!(size(dates, DataType::DateTime), Some(1304));
}

// String dictionaries, against the engine's figures after loading a model written with the same
// values (FORMAT-NOTES.md §7.8); strings past the 6 local entries of their hash bin add 8 bytes
// each in the engine, which the formula leaves out.
#[test]
fn string_dictionary_sizes_follow_the_engine() {
    let strings = |n: u32, prefix: &str| -> Vec<CellValue> {
        (0..n)
            .map(|j| CellValue::Text(format!("{prefix}{j}")))
            .collect()
    };
    let size = |values: Vec<CellValue>| {
        round_trip(&values, DataType::String, &opts())
            .stats
            .dictionary_size
            .unwrap()
    };
    // one plain page, no collision: the engine's 17 212 exactly
    assert_eq!(size(strings(10, "s")), 17_212);
    // one Huffman page (10 290 units): 17 072 + 800 + buffer 1 356 + 1 409; the engine has
    // 20 669 (4 collisions)
    let x = "x".repeat(100);
    assert_eq!(size(strings(100, &x)), 20_637);
    // the hash table doubles past 5.4 strings per bin: 256 bins for 1 382 strings, 512 for 1 383
    let units = |n: u32| -> u64 { (0..n).map(|j| format!("s{j}").len() as u64 + 1).sum() };
    assert_eq!(
        size(strings(1382, "s")),
        17_072 + 8 * 1382 + 2 * units(1382)
    );
    assert_eq!(
        size(strings(1383, "s")),
        17_072 + 16_384 + 8 * 1383 + 2 * units(1383)
    );
}

#[test]
fn base64_matches_the_reader() {
    for bytes in [&b""[..], b"f", b"fo", b"foo", b"foob", b"fooba", b"foobar"] {
        let text = base64_encode(bytes);
        assert_eq!(
            crate::vertipaq::convert::base64_decode(&text).as_deref(),
            Some(bytes)
        );
    }
    assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    assert_eq!(base64_encode(b"fo"), "Zm8=");
}

#[test]
fn arrow_conversions_refuse_what_they_cannot_hold() {
    let lossy: ArrayRef = Arc::new(
        Decimal128Array::from(vec![Some(123_456)])
            .with_precision_and_scale(10, 5)
            .unwrap(),
    );
    assert!(cells_from_arrow(lossy.as_ref()).is_err());
    let exact: ArrayRef = Arc::new(
        Decimal128Array::from(vec![Some(123_450)])
            .with_precision_and_scale(10, 5)
            .unwrap(),
    );
    assert_eq!(
        cells_from_arrow(exact.as_ref()).unwrap(),
        vec![CellValue::Decimal(12_345)]
    );
    let f32s: ArrayRef = Arc::new(arrow::array::Float32Array::from(vec![1.0f32]));
    assert!(cells_from_arrow(f32s.as_ref()).is_err());
}
