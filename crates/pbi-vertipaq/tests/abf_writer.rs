// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
// Source: crates/abf/src/tests_writer.rs, crates/abf/tests/real_abf.rs (cases adapted to this crate's API and reader).

//! `AbfWriter` and `new_backup`: every output reads back with this crate's ABF reader, with
//! the same files, backup log and virtual directory. Uses the committed MIT-licensed
//! Microsoft sample `DataModel`s (SKIP when missing) and synthetic data only.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::BTreeMap;

use pbi_model::DataType;
use pbi_vertipaq::abf::{
    AbfArchive, AbfWriteError, DEFAULT_SERVER_ROOT, LOG_STORAGE_NAME, NewBackup, PAGE_SIZE,
    database_key, new_backup,
};
use pbi_vertipaq::vertipaq::idfmeta::{FIRST_DATA_ID, NULL_DATA_ID};
use pbi_vertipaq::vertipaq::{
    CellValue, Dictionary, EncodeOptions, EncodedColumn, EncodingRequest, decode_idf,
    encode_column, parse_dictionary, parse_idfmeta,
};
use pbi_vertipaq::xpress9::{FramingPlan, compress_datamodel};
use pbi_vertipaq::{DecodeLimits, Limits, decompress_datamodel, open_pbix_datamodel};

const DATABASE_ID: &str = "5d1c7e2a-9b4f-4e8d-a6c3-0f2b8e7d1a94";

/// The decompressed backups of the committed samples that are present.
fn sample_backups() -> Vec<(&'static str, Vec<u8>)> {
    common::SAMPLES
        .iter()
        .filter_map(|&s| {
            let datamodel = common::datamodel(s)?;
            Some((
                s.id,
                decompress_datamodel(&datamodel, &Limits::default()).unwrap(),
            ))
        })
        .collect()
}

/// Every stored file: logical path (backup-log files) or storage name (the others) →
/// content. The backup log itself is left out: the writer regenerates it (see log_info).
fn contents(abf: &AbfArchive) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    for file in abf.files() {
        out.insert(file.logical_path.clone(), abf.read(file).unwrap().to_vec());
    }
    for entry in abf.directory() {
        if entry.storage_path != LOG_STORAGE_NAME
            && !abf
                .files()
                .iter()
                .any(|f| f.storage_path == entry.storage_path)
        {
            out.insert(
                entry.storage_path.clone(),
                abf.read_storage(&entry.storage_path).unwrap().to_vec(),
            );
        }
    }
    out
}

/// Files back to back from the first data page, the virtual directory page-aligned after
/// them, the header counting every entry.
fn check_layout(abf: &AbfArchive) {
    let header = abf.header();
    assert_eq!(header.data_offset, Some(PAGE_SIZE as u64));
    assert_eq!(header.file_count, Some(abf.directory().len() as u64));
    assert_eq!(header.directory_offset % PAGE_SIZE as u64, 0);
    assert_eq!(abf.size() % PAGE_SIZE as u64, 0);
    let mut pos = PAGE_SIZE as u64;
    for entry in abf.directory() {
        assert_eq!(entry.offset, pos, "{}", entry.storage_path);
        pos += entry.size;
    }
    assert!(pos <= header.directory_offset);
    let logged: usize = abf
        .log_info()
        .file_groups
        .iter()
        .map(|g| g.file_count)
        .sum();
    assert_eq!(logged, abf.files().len());
}

fn new_database(crypt_key: Option<&[u8]>) -> NewBackup<'_> {
    NewBackup {
        database_id: DATABASE_ID,
        server_root: DEFAULT_SERVER_ROOT,
        database_xml:
            b"<Load xmlns=\"http://schemas.microsoft.com/analysisservices/2003/engine\"/>",
        object_version: 1,
        object_id: "3F8A2C61-7D4E-4B9A-8E05-C1D2B3A49F70",
        crypt_key,
        metadata_sqlitedb: b"SQLite format 3\0synthetic metadata",
        language: 1033,
        file_time: 134_000_000_000_000_000,
        backup_id: "9C4E1B7A-2F6D-4A83-B5E0-7D19C3F2A6B8",
        encrypted_passwords: true,
    }
}

#[test]
fn samples_repack_byte_identically() {
    for (id, bytes) in sample_backups() {
        let abf = AbfArchive::parse(bytes.clone()).unwrap();
        assert!(
            !abf.header().error_code && !abf.header().apply_compression,
            "{id}"
        );
        let writer = abf.to_writer().unwrap();
        assert_eq!(writer.len(), abf.directory().len(), "{id}");
        assert!(
            writer.finish().unwrap() == bytes,
            "{id}: identity repack differs"
        );

        let metadata = abf.read(abf.metadata_file().unwrap()).unwrap().to_vec();
        let mut writer = abf.to_writer().unwrap();
        writer.replace_metadata_sqlitedb(metadata).unwrap();
        assert!(
            writer.finish().unwrap() == bytes,
            "{id}: same-bytes replacement differs"
        );
    }
}

#[test]
fn sample_edits_keep_every_other_file() {
    for (id, bytes) in sample_backups() {
        let abf = AbfArchive::parse(bytes.clone()).unwrap();
        let before = contents(&abf);
        let metadata_path = abf.metadata_file().unwrap().logical_path.clone();
        let removed = abf
            .files()
            .iter()
            .find(|f| f.logical_path.ends_with(".idf"))
            .unwrap()
            .logical_path
            .clone();
        let mut metadata = before[&metadata_path].clone();
        metadata.extend(std::iter::repeat_n(0x5A, 3 * PAGE_SIZE + 17));
        let added = [
            (
                "Synthetic (900).tbl/901.prt/1.Synthetic (900).A (902).0.idf",
                vec![1u8; 1000],
            ),
            (
                "Synthetic (900).tbl/901.prt/1.Synthetic (900).A (902).0.idfmeta",
                Vec::new(),
            ),
            (
                "Synthetic (900).tbl/0.Synthetic (900).A (902).dictionary",
                b"dictionary & <bytes>".to_vec(),
            ),
        ];

        let mut writer = abf.to_writer().unwrap();
        writer.replace_metadata_sqlitedb(metadata.clone()).unwrap();
        writer.remove(&removed).unwrap();
        for (path, data) in &added {
            writer.add(path, data.clone()).unwrap();
        }
        assert_eq!(writer.len(), abf.directory().len() - 1 + added.len());
        let out = writer.finish().unwrap();

        let back = AbfArchive::parse(out.clone()).unwrap();
        check_layout(&back);
        let mut expected = before.clone();
        expected.remove(&removed);
        expected.insert(metadata_path.clone(), metadata);
        for (path, data) in &added {
            expected.insert((*path).to_string(), data.clone());
        }
        assert!(contents(&back) == expected, "{id}: contents differ");
        // The new files sit just before metadata.sqlitedb, in its file group.
        let names: Vec<&str> = back
            .files()
            .iter()
            .map(|f| f.logical_path.as_str())
            .collect();
        let at = names.iter().position(|n| *n == metadata_path).unwrap();
        assert_eq!(
            names[at - added.len()..at],
            added.iter().map(|(p, _)| *p).collect::<Vec<_>>()[..],
            "{id}"
        );
        let group = back.metadata_file().unwrap().file_group;
        for (path, _) in &added {
            assert_eq!(back.find(path).unwrap().file_group, group);
        }
        assert_eq!(
            back.log_info().file_groups.len(),
            abf.log_info().file_groups.len()
        );
        assert_eq!(back.log_info().object_id, abf.log_info().object_id);

        // Re-packing the output is stable.
        assert!(back.to_writer().unwrap().finish().unwrap() == out, "{id}");
    }
}

#[test]
fn replacing_back_the_original_restores_the_sample() {
    for (id, bytes) in sample_backups() {
        let abf = AbfArchive::parse(bytes.clone()).unwrap();
        let file = abf
            .files()
            .iter()
            .filter(|f| f.logical_path.ends_with(".idf"))
            .max_by_key(|f| f.size)
            .unwrap();
        let original = abf.read(file).unwrap().to_vec();
        let mut writer = abf.to_writer().unwrap();
        writer
            .replace(&file.logical_path, vec![0xA5; original.len() * 3 + 10_001])
            .unwrap();
        let grown = writer.finish().unwrap();
        assert!(grown.len() > bytes.len());

        let grown = AbfArchive::parse(grown).unwrap();
        let mut writer = grown.to_writer().unwrap();
        writer.replace(&file.logical_path, original).unwrap();
        assert!(
            writer.finish().unwrap() == bytes,
            "{id}: replacing back is not the original"
        );
    }
}

#[test]
fn edited_samples_survive_xpress9() {
    let Some(datamodel) = common::datamodel(common::REVENUE_OPPORTUNITIES) else {
        return;
    };
    let bytes = decompress_datamodel(&datamodel, &Limits::default()).unwrap();
    let abf = AbfArchive::parse(bytes).unwrap();
    let mut writer = abf.to_writer().unwrap();
    writer
        .add(
            "Synthetic (900).tbl/901.prt/1.Synthetic (900).A (902).0.idf",
            vec![7u8; 4096],
        )
        .unwrap();
    let out = writer.finish().unwrap();
    let expected = contents(&AbfArchive::parse(out.clone()).unwrap());

    let compressed = compress_datamodel(&out, &FramingPlan::default()).unwrap();
    let reopened = open_pbix_datamodel(&compressed, &Limits::default()).unwrap();
    assert!(reopened.as_bytes() == &out[..]);
    assert!(contents(&reopened) == expected);
}

#[test]
fn new_backup_round_trips_files_log_and_directory() {
    let key = database_key(42);
    let spec = new_database(Some(&key));
    let bytes = new_backup(&spec).unwrap();
    assert_eq!(new_backup(&spec).unwrap(), bytes, "deterministic");

    let abf = AbfArchive::parse(bytes.clone()).unwrap();
    check_layout(&abf);
    let header = abf.header();
    assert_eq!(header.backup_restore_sync_version, Some(140));
    assert_eq!(header.object_id.as_deref(), Some(spec.backup_id));
    assert!(!header.error_code && !header.apply_compression && !header.encryption_flag);

    let storage: Vec<&str> = abf
        .directory()
        .iter()
        .map(|e| e.storage_path.as_str())
        .collect();
    assert_eq!(storage.len(), 6);
    assert_eq!(storage[..2], ["ADDITIONAL_LOG", "PARTITIONS"]);
    assert_eq!(storage[5], "LOG");
    for entry in abf.directory() {
        assert!(!entry.delete);
        assert_eq!(entry.created_timestamp, Some(spec.file_time as i64));
        assert_eq!(entry.access, Some(spec.file_time as i64));
        assert_eq!(entry.last_write_time, Some(spec.file_time as i64));
    }

    let log = abf.log_info();
    assert_eq!(log.sync_version.as_deref(), Some("11.53"));
    assert_eq!(log.object_name.as_deref(), Some(DATABASE_ID));
    assert_eq!(log.object_id.as_deref(), Some(DATABASE_ID));
    assert_eq!(log.is_tabular, Some(true));
    assert!(!log.compression_flag && !log.encryption_flag);
    assert_eq!(log.languages, [1033]);
    let classes: Vec<Option<i64>> = log.file_groups.iter().map(|g| g.class).collect();
    assert_eq!(classes, [Some(100_002), Some(100_069)]);
    let counts: Vec<usize> = log.file_groups.iter().map(|g| g.file_count).collect();
    assert_eq!(counts, [2, 1]);
    let db_folder = format!("{DATABASE_ID}.0.db");
    for group in &log.file_groups {
        assert_eq!(
            group.persist_location_name.as_deref(),
            Some(db_folder.as_str())
        );
        assert_eq!(group.id.as_deref(), Some(DATABASE_ID));
    }
    assert_eq!(log.file_groups[0].object_version, Some(1));
    assert_eq!(log.file_groups[1].object_version, Some(-1));

    let files: Vec<(&str, usize)> = abf
        .files()
        .iter()
        .map(|f| (f.logical_path.as_str(), f.file_group))
        .collect();
    let db_xml = format!("{DATABASE_ID}.1.db.xml");
    assert_eq!(
        files,
        [
            (db_xml.as_str(), 0),
            ("0.CryptKey.bin", 0),
            ("metadata.sqlitedb", 1)
        ]
    );
    for file in abf.files() {
        assert_eq!(file.last_write_time, Some(spec.file_time as i64));
        assert_eq!(file.log_size, Some(file.size));
    }
    assert_eq!(abf.read(db_xml.as_str()).unwrap(), spec.database_xml);
    assert_eq!(abf.read("0.CryptKey.bin").unwrap(), &key[..]);
    assert_eq!(
        abf.read("metadata.sqlitedb").unwrap(),
        spec.metadata_sqlitedb
    );
    let utf16 = |s: &str| -> Vec<u8> {
        [0xFF, 0xFE]
            .into_iter()
            .chain(s.encode_utf16().flat_map(u16::to_le_bytes))
            .collect()
    };
    assert_eq!(
        abf.read_storage("ADDITIONAL_LOG").unwrap(),
        utf16("<Property><ProductName>Default</ProductName></Property>")
    );
    assert_eq!(
        abf.read_storage("PARTITIONS").unwrap(),
        utf16("<Partitions/>")
    );

    // A PBIX `DataModel`: compressed and reopened, the same backup.
    let compressed = compress_datamodel(&bytes, &FramingPlan::default()).unwrap();
    let reopened = open_pbix_datamodel(&compressed, &Limits::default()).unwrap();
    assert!(reopened.as_bytes() == &bytes[..]);
}

#[test]
fn new_backups_refuse_unsafe_names() {
    let mut spec = new_database(None);
    for bad in ["", "a b", "a\\b", "a/b", "a<b", "x.y"] {
        spec.database_id = bad;
        assert!(
            matches!(new_backup(&spec), Err(AbfWriteError::Unsupported(_))),
            "{bad:?}"
        );
    }
    let mut spec = new_database(None);
    spec.object_id = "{GUID}";
    assert!(new_backup(&spec).is_err());
    let mut spec = new_database(None);
    spec.server_root = "C:\\Data\n";
    assert!(new_backup(&spec).is_err());
}

#[test]
fn removing_every_file_then_adding_appends_to_the_last_group() {
    let key = database_key(1);
    let abf = AbfArchive::parse(new_backup(&new_database(Some(&key))).unwrap()).unwrap();
    let paths: Vec<String> = abf.files().iter().map(|f| f.logical_path.clone()).collect();
    let mut writer = abf.to_writer().unwrap();
    for path in &paths {
        writer.remove(path).unwrap();
    }
    let empty = AbfArchive::parse(writer.finish().unwrap()).unwrap();
    check_layout(&empty);
    assert!(empty.files().is_empty());
    assert!(empty.metadata_file().is_none());
    let storage: Vec<&str> = empty
        .directory()
        .iter()
        .map(|e| e.storage_path.as_str())
        .collect();
    assert_eq!(storage, ["ADDITIONAL_LOG", "PARTITIONS", "LOG"]);
    assert_eq!(empty.log_info().file_groups.len(), 2);

    let mut writer = empty.to_writer().unwrap();
    writer.add("T (1).tbl/x.idf", b"x".to_vec()).unwrap();
    writer.add("metadata.sqlitedb", b"m".to_vec()).unwrap();
    let back = AbfArchive::parse(writer.finish().unwrap()).unwrap();
    check_layout(&back);
    let names: Vec<(&str, usize)> = back
        .files()
        .iter()
        .map(|f| (f.logical_path.as_str(), f.file_group))
        .collect();
    assert_eq!(names, [("T (1).tbl/x.idf", 1), ("metadata.sqlitedb", 1)]);
    assert_eq!(back.directory().last().unwrap().storage_path, "LOG");
    assert_eq!(back.read("metadata.sqlitedb").unwrap(), b"m");
}

/// One encoded column's values read back from a backup with the reader's pieces.
fn read_column(
    abf: &AbfArchive,
    stem: &str,
    dictionary: Option<&str>,
    e: &EncodedColumn,
) -> Vec<CellValue> {
    let meta = parse_idfmeta(abf.read(format!("{stem}.idfmeta").as_str()).unwrap()).unwrap();
    let mut ids = Vec::new();
    decode_idf(
        abf.read(format!("{stem}.idf").as_str()).unwrap(),
        &meta,
        u64::MAX,
        &mut ids,
    )
    .unwrap();
    let dictionary = dictionary
        .map(|path| parse_dictionary(abf.read(path).unwrap(), &DecodeLimits::DEFAULT).unwrap());
    ids.into_iter()
        .map(|id| {
            if id == NULL_DATA_ID {
                return CellValue::Null;
            }
            let index = (id - FIRST_DATA_ID) as usize;
            match &dictionary {
                None => {
                    assert_eq!(e.stats.magnitude, 1.0);
                    CellValue::Int(e.stats.base_id + i64::from(id))
                }
                Some(Dictionary::Long(v)) => CellValue::Int(v[index]),
                Some(Dictionary::Real(v)) => CellValue::Real(v[index]),
                Some(Dictionary::String(v)) => CellValue::Text(v[index].clone()),
                Some(other) => panic!("unexpected dictionary {other:?}"),
            }
        })
        .collect()
}

#[test]
fn encoded_columns_read_back_from_a_new_datamodel() {
    let rows = 5000usize;
    let names = ["Alpha", "Bravo", "Charlie", "Delta", "Écho", "Foxtrot"];
    let text: Vec<CellValue> = (0..rows)
        .map(|i| {
            if i % 11 == 0 {
                CellValue::Null
            } else {
                CellValue::Text(names[(i / 70) % names.len()].to_string())
            }
        })
        .collect();
    let ints: Vec<CellValue> = (0..rows)
        .map(|i| CellValue::Int(1000 + (i as i64 * 7) % 500))
        .collect();
    let reals: Vec<CellValue> = (0..rows)
        .map(|i| {
            if i % 13 == 0 {
                CellValue::Null
            } else {
                CellValue::Real((i % 40) as f64 * 0.25 - 3.5)
            }
        })
        .collect();
    let hash = EncodeOptions {
        segment_rows: 2048,
        encoding: EncodingRequest::Hash,
        ..EncodeOptions::default()
    };
    let value = EncodeOptions {
        encoding: EncodingRequest::Value { params: None },
        ..hash.clone()
    };
    let columns = [
        ("Name", &text, DataType::String, &hash),
        ("Quantity", &ints, DataType::Int64, &value),
        ("Price", &reals, DataType::Double, &hash),
    ];

    let key = database_key(7);
    let fresh = AbfArchive::parse(new_backup(&new_database(Some(&key))).unwrap()).unwrap();
    let mut writer = fresh.to_writer().unwrap();
    let mut encoded = Vec::new();
    for (i, (name, values, logical, options)) in columns.iter().enumerate() {
        let e = encode_column(values, logical, options).unwrap();
        assert_eq!(e.stats.rows, rows as u64);
        assert_eq!(e.stats.segment_count(), 3, "{name}");
        let stem = format!("Sales (10).tbl/11.prt/1.Sales (10).{name} ({}).0", 20 + i);
        writer.add(&format!("{stem}.idf"), e.idf.clone()).unwrap();
        writer
            .add(&format!("{stem}.idfmeta"), e.idfmeta.clone())
            .unwrap();
        let dictionary = e.dictionary.as_ref().map(|d| {
            let path = format!("Sales (10).tbl/0.Sales (10).{name} ({}).dictionary", 20 + i);
            writer.add(&path, d.clone()).unwrap();
            path
        });
        if let Some(hidx) = &e.hidx {
            writer
                .add(
                    &format!("Sales (10).tbl/0.Sales (10).{name} ({}).0.hidx", 20 + i),
                    hidx.clone(),
                )
                .unwrap();
        }
        encoded.push((stem, dictionary, e));
    }
    assert!(
        encoded[1].2.dictionary.is_none(),
        "Quantity is value-encoded"
    );
    let out = writer.finish().unwrap();

    let compressed = compress_datamodel(&out, &FramingPlan::default()).unwrap();
    let back = open_pbix_datamodel(&compressed, &Limits::default()).unwrap();
    check_layout(&back);
    assert_eq!(
        back.files().last().unwrap().logical_path,
        "metadata.sqlitedb"
    );
    for ((name, values, _, _), (stem, dictionary, e)) in columns.iter().zip(&encoded) {
        let read = read_column(&back, stem, dictionary.as_deref(), e);
        assert!(read == **values, "{name} does not read back");
    }
}

#[test]
fn writer_never_panics_on_mutated_backups() {
    let key = database_key(3);
    let base = {
        let abf = AbfArchive::parse(new_backup(&new_database(Some(&key))).unwrap()).unwrap();
        let mut writer = abf.to_writer().unwrap();
        writer.add("T (1).tbl/a.idf", vec![1u8; 300]).unwrap();
        writer.add("T (1).tbl/b.idf", vec![2u8; 30]).unwrap();
        writer.finish().unwrap()
    };
    let positions: Vec<usize> = base
        .iter()
        .enumerate()
        .filter(|(_, b)| **b != 0)
        .map(|(i, _)| i)
        .collect();
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let mut parsed = 0;
    for _ in 0..400 {
        let mut bytes = base.clone();
        for _ in 0..=(next() % 3) {
            let at = positions[(next() % positions.len() as u64) as usize];
            bytes[at] = match next() % 4 {
                0 => b'9',
                1 => b'<',
                2 => 0,
                _ => next() as u8,
            };
        }
        let Ok(abf) = AbfArchive::parse(bytes) else {
            continue;
        };
        parsed += 1;
        let Ok(writer) = abf.to_writer() else {
            continue;
        };
        let _ = writer.finish();
        let mut writer = writer;
        let _ = writer.replace_metadata_sqlitedb(vec![5u8; 77]);
        let _ = writer.remove("T (1).tbl/a.idf");
        let _ = writer.add("T (1).tbl/c.idf", vec![3u8; 5]);
        if let Ok(out) = writer.finish() {
            AbfArchive::parse(out).unwrap();
        }
    }
    assert!(parsed > 0);
}
