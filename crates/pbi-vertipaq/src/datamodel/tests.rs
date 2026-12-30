// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
// Source: crates/pbix/tests/fresh.rs, crates/pbix/tests/structural_synthetic.rs
//! The builder and editor end to end on synthetic models: values → VertiPaq encoder → `H$`/`R$`/
//! `U$` system tables → storage rows → ABF → XPress9, then read back by this crate's own reader.
#![allow(clippy::indexing_slicing, clippy::panic)]

use arrow::array::{Array, BooleanArray, Float64Array, Int64Array, StringArray};
use serde_json::{Value, json};

use super::*;
use crate::metadata::write::{MetaValue, read_tables};
use crate::xpress9::Limits;
use crate::{DecodeLimits, open_pbix_data, open_pbix_datamodel};

const NOW: i64 = 134_364_379_681_883_581;

fn column(name: &str, data_type: &str) -> Value {
    json!({ "name": name, "dataType": data_type, "sourceColumn": name })
}

fn m_table(name: &str, columns: Vec<Value>, m: &str) -> Value {
    json!({
        "name": name,
        "columns": columns,
        "partitions": [{ "name": name, "mode": "import", "source": { "type": "m", "expression": m } }]
    })
}

fn model() -> Value {
    let mut product = m_table(
        "Product",
        vec![column("Key", "int64"), column("Name", "string")],
        "let Source = #table(type table [Key = Int64.Type, Name = text], {{1, \"a\"}, {2, \"b\"}}) in Source",
    );
    product["measures"] = json!([{ "name": "Products", "expression": "COUNTROWS(Product)" }]);
    let sales = m_table(
        "Sales",
        vec![
            column("Key", "int64"),
            column("Amount", "double"),
            column("When", "dateTime"),
            column("Ok", "boolean"),
        ],
        "let Source = #table(type table [Key = Int64.Type, Amount = number, When = datetime, Ok = logical], {}) in Source",
    );
    json!({
        "name": "Fresh",
        "compatibilityLevel": 1606,
        "model": {
            "culture": "en-US",
            "defaultPowerBIDataSourceVersion": "powerBI_V3",
            "sourceQueryCulture": "en-US",
            "tables": [product, sales],
            "relationships": [{
                "name": "8f0c7a4e-2b1d-4c3e-9a5f-6d7e8f9a0b1c",
                "fromTable": "Sales", "fromColumn": "Key",
                "toTable": "Product", "toColumn": "Key"
            }],
            "roles": [{
                "name": "Only a",
                "modelPermission": "read",
                "tablePermissions": [{ "name": "Product", "filterExpression": "[Name] = \"a\"" }]
            }]
        }
    })
}

fn data() -> StructuralData {
    use CellValue::*;
    StructuralData {
        tables: vec![
            TableValues {
                name: "Product".into(),
                columns: vec![
                    ColumnValues::new("Key", vec![Int(1), Int(2)]),
                    ColumnValues::new("Name", vec![Text("a".into()), Text("b".into())]),
                ],
            },
            TableValues {
                name: "Sales".into(),
                columns: vec![
                    ColumnValues::new("Key", vec![Int(1), Int(2), Int(2), Null]),
                    ColumnValues::new("Amount", vec![Real(1.5), Real(-2.0), Null, Real(10.25)]),
                    ColumnValues::new(
                        "When",
                        vec![DateTime(45000.5), Null, DateTime(45001.0), DateTime(1.0)],
                    ),
                    ColumnValues::new("Ok", vec![Bool(true), Bool(false), Null, Bool(true)]),
                ],
            },
        ],
        columns: Vec::new(),
    }
}

fn editor(part: &[u8]) -> DataModelEditor {
    DataModelEditor::open(part, &Limits::DEFAULT).unwrap()
}

fn names(v: &Value, key: &str) -> Vec<String> {
    v[key]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x["name"].as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

fn table<'v>(model: &'v Value, name: &str) -> &'v Value {
    model["tables"]
        .as_array()
        .and_then(|a| a.iter().find(|t| t["name"] == name))
        .unwrap()
}

fn table_mut<'v>(model: &'v mut Value, name: &str) -> &'v mut Value {
    model["tables"]
        .as_array_mut()
        .and_then(|a| a.iter_mut().find(|t| t["name"] == name))
        .unwrap()
}

#[test]
fn a_model_built_from_scratch_reads_back() {
    let m = model();
    let part = build_data_model_at(&m, &data(), NOW).unwrap();
    let ed = editor(&part);
    assert!(ed.is_compressed());
    let back = ed.base();
    assert_eq!(names(&back, "tables"), ["Product", "Sales"]);
    assert_eq!(names(&back, "relationships").len(), 1);
    assert_eq!(
        back["roles"][0]["tablePermissions"][0]["filterExpression"],
        "[Name] = \"a\""
    );
    assert_eq!(
        table(&back, "Product")["measures"][0]["expression"],
        "COUNTROWS(Product)"
    );
    assert_eq!(
        table(&back, "Sales")["partitions"][0]["source"]["expression"],
        m["model"]["tables"][1]["partitions"][0]["source"]["expression"]
    );
    assert_eq!(back["defaultPowerBIDataSourceVersion"], "powerBI_V3");
    // Only the engine's row-number columns differ (the stored model has them, ours does not).
    let ch = ed.changes(&m).unwrap();
    assert!(
        ch.added_tables.is_empty()
            && ch.added_columns.is_empty()
            && ch.added_relationships.is_empty(),
        "{ch:?}"
    );
    assert!(
        ch.removed_columns
            .iter()
            .all(|(_, c)| c.starts_with("RowNumber-")),
        "{ch:?}"
    );
    for t in &data().tables {
        assert_eq!(ed.row_count(&t.name).unwrap(), Some(t.rows() as u64));
        for c in &t.columns {
            assert_eq!(
                ed.column_values(&t.name, &c.name).unwrap(),
                c.values,
                "{}[{}]",
                t.name,
                c.name
            );
        }
    }

    // The crate's reader decodes the same values.
    let (model, tables, diagnostics) = open_pbix_data(&part, &DecodeLimits::default()).unwrap();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(model.tables.len(), 2);
    let sales = &tables.iter().find(|(n, _)| n == "Sales").unwrap().1;
    assert_eq!(sales.num_rows(), 4);
    let amount = sales
        .column_by_name("Amount")
        .unwrap()
        .as_any()
        .downcast_ref::<Float64Array>()
        .unwrap();
    assert_eq!(amount.value(3), 10.25);
    assert!(amount.is_null(2));
    let ok = sales
        .column_by_name("Ok")
        .unwrap()
        .as_any()
        .downcast_ref::<BooleanArray>()
        .unwrap();
    assert!(ok.value(0) && !ok.value(1) && ok.is_null(2));
    let product = &tables.iter().find(|(n, _)| n == "Product").unwrap().1;
    let name = product
        .column_by_name("Name")
        .unwrap()
        .as_any()
        .downcast_ref::<StringArray>()
        .unwrap();
    assert_eq!((name.value(0), name.value(1)), ("a", "b"));

    // A later metadata edit works like on any PBIX.
    let mut edited = back.clone();
    table_mut(&mut edited, "Sales")["measures"] =
        json!([{ "name": "Total", "expression": "SUM(Sales[Amount])" }]);
    assert!(ed.changes(&edited).unwrap().is_empty());
    let again = ed
        .write_at(&edited, &StructuralData::default(), NOW + 1)
        .unwrap();
    let reread = editor(&again).base();
    assert_eq!(names(table(&reread, "Sales"), "measures"), ["Total"]);
    // Data files are untouched by a metadata-only edit.
    let before = open_pbix_datamodel(&part, &Limits::DEFAULT).unwrap();
    let after = open_pbix_datamodel(&again, &Limits::DEFAULT).unwrap();
    for f in before
        .files()
        .iter()
        .filter(|f| f.logical_path.ends_with(".idf"))
    {
        assert_eq!(
            before.read_file(f).unwrap(),
            after.read_file(f.logical_path.as_str()).unwrap()
        );
    }
}

#[test]
fn reproducible() {
    let a = build_data_model_at(&model(), &data(), NOW).unwrap();
    let b = build_data_model_at(&model(), &data(), NOW).unwrap();
    assert_eq!(a, b);
}

#[test]
fn text_given_as_lines_is_joined() {
    let mut m = model();
    let product = table_mut(&mut m["model"], "Product");
    product["description"] = json!(["Products", "we sell"]);
    product["measures"][0]["description"] = json!(["Counts", "products"]);
    product["measures"][0]["formatStringDefinition"] =
        json!({ "expression": ["IF(TRUE(),", "\"0\")"] });
    m["model"]["expressions"] = json!([{
        "name": "Folder",
        "kind": "m",
        "expression": ["\"C:\\\\data\"", "meta [IsParameterQuery=true, Type=\"Text\"]"],
        "description": ["Where the", "files are"]
    }]);
    let part = build_data_model_at(&m, &data(), NOW).unwrap();
    let ed = editor(&part);
    let back = ed.base();
    let product = table(&back, "Product");
    assert_eq!(product["description"], "Products\nwe sell");
    assert_eq!(product["measures"][0]["description"], "Counts\nproducts");
    assert_eq!(
        product["measures"][0]["formatStringDefinition"]["expression"],
        "IF(TRUE(),\n\"0\")"
    );
    assert_eq!(
        back["expressions"][0]["description"],
        "Where the\nfiles are"
    );

    // Written again with the same text given as lines, the metadata stays as it was.
    let mut lines = back.clone();
    let product = table_mut(&mut lines, "Product");
    product["description"] = json!(["Products", "we sell"]);
    product["measures"][0]["description"] = json!(["Counts", "products"]);
    product["measures"][0]["formatStringDefinition"]["expression"] =
        json!(["IF(TRUE(),", "\"0\")"]);
    lines["expressions"][0]["description"] = json!(["Where the", "files are"]);
    let again = ed
        .write_at(&lines, &StructuralData::default(), NOW + 1)
        .unwrap();
    let metadata = |part: &[u8]| {
        let archive = open_pbix_datamodel(part, &Limits::DEFAULT).unwrap();
        let file = archive.metadata_file().unwrap();
        archive.read_file(file).unwrap().into_owned()
    };
    assert_eq!(metadata(&part), metadata(&again));
}

#[test]
fn empty_model() {
    let part = build_data_model_at(&json!({}), &StructuralData::default(), NOW).unwrap();
    assert!(names(&editor(&part).base(), "tables").is_empty());
}

#[test]
fn table_values_from_arrow() {
    let batch = arrow::record_batch::RecordBatch::try_from_iter([
        (
            "Key",
            std::sync::Arc::new(Int64Array::from(vec![Some(1), None])) as _,
        ),
        (
            "Name",
            std::sync::Arc::new(StringArray::from(vec![Some("x"), Some("y")])) as _,
        ),
    ])
    .unwrap();
    let t = TableValues::from_batch("T", &batch).unwrap();
    assert_eq!(t.rows(), 2);
    assert_eq!(
        t.columns[0].values,
        vec![CellValue::Int(1), CellValue::Null]
    );
    assert_eq!(t.columns[1].name, "Name");
}

#[test]
fn missing_values_are_refused() {
    let err = build_data_model_at(&model(), &StructuralData::default(), NOW).unwrap_err();
    assert!(err.to_string().contains("Product"), "{err}");
    let mut wrong = data();
    wrong.tables[1].columns[1].values = vec![CellValue::Text("x".into()); 4];
    let err = build_data_model_at(&model(), &wrong, NOW)
        .unwrap_err()
        .to_string();
    assert!(err.contains("'Sales'[Amount]"), "{err}");
    let mut short = data();
    short.tables[1].columns[0].values.pop();
    assert!(build_data_model_at(&model(), &short, NOW).is_err());
}

#[test]
fn one_side_keys_must_be_unique_and_not_blank() {
    let mut dup = data();
    dup.tables[0].columns[0].values = vec![CellValue::Int(1), CellValue::Int(1)];
    let e = build_data_model_at(&model(), &dup, NOW)
        .unwrap_err()
        .to_string();
    assert!(e.contains("duplicate"), "{e}");
    let mut blank = data();
    blank.tables[0].columns[0].values = vec![CellValue::Int(1), CellValue::Null];
    let e = build_data_model_at(&model(), &blank, NOW)
        .unwrap_err()
        .to_string();
    assert!(e.contains("blank"), "{e}");
}

/// Edits of a built part: rename a table and a column, replace a table's data (its relationship
/// is rebuilt), add a column to a kept table, then remove a table with every file it had.
#[test]
fn structural_edits_round_trip() {
    let part = build_data_model_at(&model(), &data(), NOW).unwrap();
    let ed = editor(&part);
    let mut m = ed.base();
    let product = table_mut(&mut m, "Product");
    product["name"] = json!("Item");
    product["columns"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|c| c["name"] == "Name")
        .unwrap()["name"] = json!("Label");
    m["relationships"][0]["toTable"] = json!("Item");
    m["roles"][0]["tablePermissions"][0] =
        json!({ "name": "Item", "filterExpression": "[Label] = \"a\"" });
    let sales = table_mut(&mut m, "Sales");
    sales["partitions"][0]["source"]["expression"] = json!("let Source = 2 in Source");
    let ch = ed.changes(&m).unwrap();
    assert_eq!(ch.renamed_tables, [("Product".into(), "Item".into())]);
    assert_eq!(ch.replaced_tables, ["Sales"]);
    let sales2 = TableValues {
        name: "Sales".into(),
        columns: vec![
            ColumnValues::new("Key", vec![CellValue::Int(2)]),
            ColumnValues::new("Amount", vec![CellValue::Real(7.0)]),
            ColumnValues::new("When", vec![CellValue::Null]),
            ColumnValues::new("Ok", vec![CellValue::Bool(false)]),
        ],
    };
    let p2 = ed
        .write_at(
            &m,
            &StructuralData {
                tables: vec![sales2],
                columns: vec![],
            },
            NOW + 10,
        )
        .unwrap();
    let e2 = editor(&p2);
    let back = e2.base();
    assert_eq!(names(&back, "tables"), ["Item", "Sales"]);
    assert_eq!(back["relationships"][0]["toTable"], "Item");
    assert_eq!(
        e2.column_values("Sales", "Amount").unwrap(),
        [CellValue::Real(7.0)]
    );
    assert_eq!(
        e2.column_values("Item", "Label").unwrap(),
        [CellValue::Text("a".into()), CellValue::Text("b".into())]
    );
    let (_, tables, diagnostics) = open_pbix_data(&p2, &DecodeLimits::default()).unwrap();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(
        tables
            .iter()
            .find(|(n, _)| n == "Sales")
            .unwrap()
            .1
            .num_rows(),
        1
    );

    // A new column of a kept table.
    let mut m3 = back.clone();
    table_mut(&mut m3, "Item")["columns"]
        .as_array_mut()
        .unwrap()
        .push(column("Weight", "double"));
    let p3 = e2
        .write_at(
            &m3,
            &StructuralData {
                tables: vec![],
                columns: vec![NewColumnValues {
                    table: "Item".into(),
                    column: "Weight".into(),
                    values: vec![CellValue::Real(0.5), CellValue::Null],
                }],
            },
            NOW + 20,
        )
        .unwrap();
    assert_eq!(
        editor(&p3).column_values("Item", "Weight").unwrap(),
        [CellValue::Real(0.5), CellValue::Null]
    );

    // Removals: every file of Sales goes with it.
    let mut m4 = editor(&p3).base();
    m4.as_object_mut().unwrap().remove("relationships");
    m4["tables"]
        .as_array_mut()
        .unwrap()
        .retain(|t| t["name"] != "Sales");
    let p4 = editor(&p3)
        .write_at(&m4, &StructuralData::default(), NOW + 30)
        .unwrap();
    assert_eq!(names(&editor(&p4).base(), "tables"), ["Item"]);
    let sales_storage = storage_prefix(&p3, "Sales");
    let archive = open_pbix_datamodel(&p4, &Limits::DEFAULT).unwrap();
    assert!(
        archive
            .files()
            .iter()
            .all(|f| !f.logical_path.starts_with(&sales_storage)),
        "{sales_storage}"
    );
    assert!(
        archive
            .files()
            .iter()
            .any(|f| f.logical_path.contains(".tbl/"))
    );
}

/// The storage folder (`<TableStorage.Name>.tbl/`) of a table.
fn storage_prefix(part: &[u8], table: &str) -> String {
    let archive = open_pbix_datamodel(part, &Limits::DEFAULT).unwrap();
    let t = read_tables(&archive.read_file(archive.metadata_file().unwrap()).unwrap()).unwrap();
    let id = t
        .rows("Table")
        .iter()
        .find(|r| r.get("Name") == Some(&MetaValue::Text(table.into())))
        .and_then(|r| r.get("TableStorageID").cloned())
        .unwrap();
    let name = t
        .rows("TableStorage")
        .iter()
        .find(|r| r.get("ID") == Some(&id))
        .and_then(|r| match r.get("Name") {
            Some(MetaValue::Text(n)) => Some(n.clone()),
            _ => None,
        })
        .unwrap();
    format!("{name}.tbl/")
}

/// A user hierarchy is written with its `U$` table; the reader finds its levels.
#[test]
fn user_hierarchies_are_written() {
    let mut m = model();
    m["model"]["tables"][0]["hierarchies"] = json!([{
        "name": "By name",
        "levels": [
            { "name": "Name", "ordinal": 0, "column": "Name" },
            { "name": "Key", "ordinal": 1, "column": "Key" }
        ]
    }]);
    let part = build_data_model_at(&m, &data(), NOW).unwrap();
    let back = editor(&part).base();
    let h = &table(&back, "Product")["hierarchies"][0];
    assert_eq!(h["name"], "By name");
    assert_eq!(h["levels"].as_array().map(Vec::len), Some(2));
    let archive = open_pbix_datamodel(&part, &Limits::DEFAULT).unwrap();
    assert!(
        archive
            .files()
            .iter()
            .any(|f| f.logical_path.contains("U$")),
        "no U$ table"
    );
    let (model, _, diagnostics) = open_pbix_data(&part, &DecodeLimits::default()).unwrap();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let product = model.tables.iter().find(|t| t.name == "Product").unwrap();
    assert_eq!(product.hierarchies.len(), 1);
}

/// Tables of several segments and of several partitions: row numbers continue, values read back.
#[test]
fn segments_and_partitions() {
    let rows = 25usize;
    let mut m = json!({ "model": { "culture": "en-US", "tables": [
        m_table("Big", vec![column("qty", "int64"), column("tag", "string")], "let Source = 1 in Source")
    ] } });
    let big = table_mut(&mut m["model"], "Big");
    big["partitions"].as_array_mut().unwrap().push(json!({
        "name": "Big 2", "mode": "import",
        "source": { "type": "m", "expression": "let Source = 2 in Source" }
    }));
    let qty: Vec<CellValue> = (0..rows as i64)
        .map(|i| CellValue::Int(1 + i % 9))
        .collect();
    let tag: Vec<CellValue> = (0..rows)
        .map(|i| CellValue::Text(format!("t{}", i % 4)))
        .collect();
    let data = StructuralData {
        tables: vec![TableValues {
            name: "Big".into(),
            columns: vec![
                ColumnValues::new("qty", qty.clone()),
                ColumnValues::new("tag", tag.clone()),
            ],
        }],
        columns: vec![],
    };
    let empty = empty_data_model_at(&m, NOW).unwrap();
    let ed = editor(&empty).with_segment_rows(8);
    let part = ed
        .write_partitioned(
            &m,
            &data,
            &[PartitionRows {
                table: "Big".into(),
                rows: vec![10, 15],
            }],
            NOW,
        )
        .unwrap();
    let back = editor(&part);
    assert_eq!(back.partition_rows("Big").unwrap(), Some(vec![10, 15]));
    assert_eq!(back.column_values("Big", "qty").unwrap(), qty);
    assert_eq!(back.column_values("Big", "tag").unwrap(), tag);
    // Reading a column back stays within the memory allowed for one column.
    let capped = editor(&part).with_decode_limits(DecodeLimits {
        max_column_bytes: 256,
        ..DecodeLimits::DEFAULT
    });
    let err = capped.column_values("Big", "tag").unwrap_err();
    assert!(err.to_string().contains("bytes in memory"), "{err}");
    let (_, tables, diagnostics) = open_pbix_data(&part, &DecodeLimits::default()).unwrap();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let batch = &tables[0].1;
    assert_eq!(batch.num_rows(), rows);
    let q = batch
        .column_by_name("qty")
        .unwrap()
        .as_any()
        .downcast_ref::<Int64Array>()
        .unwrap();
    assert_eq!(q.value(24), 1 + 24 % 9);
    // Partition rows that do not add up are refused.
    let err = ed
        .write_partitioned(
            &m,
            &data,
            &[PartitionRows {
                table: "Big".into(),
                rows: vec![10, 10],
            }],
            NOW,
        )
        .unwrap_err();
    assert!(err.to_string().contains("Big"), "{err}");
}

#[test]
fn partition_queries_are_set() {
    let part = build_data_model_at(&model(), &data(), NOW).unwrap();
    let out = set_partition_queries_at(
        &part,
        &[("sales".into(), "let Source = 3 in Source".into())],
        NOW + 1,
    )
    .unwrap();
    let back = editor(&out).base();
    assert_eq!(
        table(&back, "Sales")["partitions"][0]["source"]["expression"],
        "let Source = 3 in Source"
    );
    assert!(set_partition_queries_at(&part, &[("Nope".into(), String::new())], NOW).is_err());
    assert!(matches!(
        DataModelEditor::open(b"not a data model", &Limits::DEFAULT),
        Err(DataModelError::NotDataModel)
    ));
}

/// The fuzz entry point on the synthetic part, its backup and damaged copies: no panic.
/// `DASHCRAFT_BLESS=1` rewrites the fuzz seed `fuzz/seeds/datamodel_edit/synthetic.datamodel`.
#[test]
fn damaged_parts_are_refused_without_panicking() {
    let part = build_data_model_at(&model(), &data(), NOW).unwrap();
    let abf = crate::xpress9::decompress_datamodel(&part, &Limits::DEFAULT).unwrap();
    if std::env::var_os("DASHCRAFT_BLESS").is_some() {
        let dir = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fuzz/seeds/datamodel_edit"
        );
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(format!("{dir}/synthetic.datamodel"), &part).unwrap();
    }
    fuzz_datamodel_edit(&part);
    fuzz_datamodel_edit(&abf);
    for bytes in [&part, &abf] {
        for cut in [0, 64, bytes.len() / 2, bytes.len() - 1] {
            fuzz_datamodel_edit(&bytes[..cut]);
        }
        let step = (bytes.len() / 24).max(1);
        for at in (0..bytes.len()).step_by(step) {
            let mut damaged = bytes.clone();
            damaged[at] ^= 0x5A;
            fuzz_datamodel_edit(&damaged);
        }
    }
}
