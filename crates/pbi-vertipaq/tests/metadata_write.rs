// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
// Source: crates/metadata/tests/structural.rs (synthetic encoded-data helpers)
//! The `metadata.sqlitedb` writer through its public JSON API (`pbi_vertipaq::metadata::write`):
//! a fresh database built from a synthetic TMSL model and read back with the crate's reader,
//! metadata-only edits, refusals and determinism. Every name and value is invented.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;

use pbi_model::{DataType, PropValue};
use pbi_vertipaq::metadata::write::{
    self, AttributeHierarchyData, ColumnStatistics, ColumnStorageData, DictionaryData, EncodedData,
    EncodedHierarchy, EncodedRelationship, EncodedTable, MetaValue, MetadataWriteError, SegmentMap,
    SystemColumnData, SystemTableData,
};
use pbi_vertipaq::metadata::{MetadataDb, ModelOptions};
use serde_json::{Value, json};

/// 2026-01-01T00:00:00Z as FILETIME ticks.
const NOW: i64 = 134_116_992_000_000_000;
const LATER: i64 = NOW + 10_000_000;

const ROWS: i64 = 4;

// --- synthetic encoded data ------------------------------------------------------------------

fn stats(rows: i64, distinct: i64, db_type: i64) -> ColumnStatistics {
    ColumnStatistics {
        distinct_states: distinct,
        min_data_id: 3,
        max_data_id: 2 + distinct,
        original_min_segment_data_id: 2,
        rle_sort_order: -1,
        row_count: rows,
        has_nulls: false,
        rle_runs: 0,
        others_rle_runs: 1,
        db_type,
        xm_type: if db_type == 130 { 2 } else { 0 },
        compression_type: 0,
        compression_param: 0,
    }
}

fn system_table(kind: i64, distinct: i64, columns: &[&str], tag: &str) -> SystemTableData {
    SystemTableData {
        segment_map: SegmentMap {
            kind,
            record_count: distinct + 3,
            segment_count: 1,
            records_per_segment: distinct + 3,
        },
        columns: columns
            .iter()
            .map(|n| SystemColumnData {
                name: (*n).to_string(),
                idf: format!("{tag}-{n}-idf").into_bytes(),
                idfmeta: format!("{tag}-{n}-meta").into_bytes(),
                segment_count: 1,
                settings: None,
            })
            .collect(),
    }
}

/// A hash-encoded string column: `.dictionary`, `H$` with `POS_TO_ID` and `ID_TO_POS`.
fn hash_column(tag: &str, distinct: i64) -> ColumnStorageData {
    ColumnStorageData {
        idf: format!("{tag}-idf").into_bytes(),
        idfmeta: format!("{tag}-idfmeta").into_bytes(),
        segment_count: 1,
        dictionary: DictionaryData {
            file: Some(format!("{tag}-dictionary").into_bytes()),
            kind: 1,
            data_type: 2,
            base_id: 2,
            magnitude: 0.0,
            last_id: 2 + distinct,
            is_nullable: false,
            is_unique: false,
            is_operating_on_32: false,
            flags: 3,
            size: 17_000,
        },
        statistics: stats(ROWS, distinct, 130),
        hierarchy: Some(AttributeHierarchyData {
            materialization_type: 0,
            distinct_data_count: distinct,
            min_value: Some("a".into()),
            max_value: Some("z".into()),
            string_value_max_length: 5,
            hidx: None,
            system_table: Some(system_table(2, distinct, &["POS_TO_ID", "ID_TO_POS"], tag)),
        }),
    }
}

/// A value-encoded column: no dictionary file, `.hidx`, `H$` with `POS_TO_ID` only.
fn value_column(tag: &str, distinct: i64, db_type: i64) -> ColumnStorageData {
    ColumnStorageData {
        idf: format!("{tag}-idf").into_bytes(),
        idfmeta: format!("{tag}-idfmeta").into_bytes(),
        segment_count: 1,
        dictionary: DictionaryData {
            file: None,
            kind: 2,
            data_type: 6,
            base_id: -2,
            magnitude: 1.0,
            last_id: 2,
            is_nullable: true,
            is_unique: false,
            is_operating_on_32: false,
            flags: 0,
            size: 144,
        },
        statistics: stats(ROWS, distinct, db_type),
        hierarchy: Some(AttributeHierarchyData {
            materialization_type: 1,
            distinct_data_count: distinct,
            min_value: Some("1".into()),
            max_value: Some("9".into()),
            string_value_max_length: 0,
            hidx: Some(format!("{tag}-hidx").into_bytes()),
            system_table: Some(system_table(2, distinct, &["POS_TO_ID"], tag)),
        }),
    }
}

fn row_number(tag: &str, rows: i64) -> ColumnStorageData {
    let mut c = value_column(tag, rows, 20);
    c.dictionary.base_id = -3;
    c.hierarchy = Some(AttributeHierarchyData {
        materialization_type: 3,
        distinct_data_count: rows,
        min_value: Some("0".into()),
        max_value: Some((rows - 1).to_string()),
        string_value_max_length: 0,
        hidx: None,
        system_table: None,
    });
    c
}

fn table(name: &str, columns: Vec<(&str, ColumnStorageData)>) -> EncodedTable {
    EncodedTable {
        name: name.into(),
        segment_map: SegmentMap::single(ROWS),
        row_number: row_number(&format!("{name}-rn"), ROWS),
        columns: columns
            .into_iter()
            .map(|(n, c)| (n.to_string(), c))
            .collect(),
        partitions: Vec::new(),
    }
}

// --- the synthetic model -----------------------------------------------------------------------

const RELATIONSHIP: &str = "6a1f3c52-0d6e-4c1b-9a51-2f6c0e8d7b10";

fn m_partition(name: &str) -> Value {
    json!({
        "name": name,
        "mode": "import",
        "source": {"type": "m", "expression": ["let", "    Source = 1", "in", "    Source"]}
    })
}

fn data_column(name: &str, data_type: &str) -> Value {
    json!({"name": name, "dataType": data_type, "sourceColumn": name, "summarizeBy": "none"})
}

/// A model with every kind the writer covers: an M table of every data type with a calculated
/// column, measures (one with a KPI, one with a format string expression), a dimension with a
/// user hierarchy, a calculated table, a calculation group, a relationship, a role with RLS, a
/// perspective, a culture with translations, shared expressions and annotations.
fn synthetic_model() -> Value {
    json!({
        "culture": "en-US",
        "defaultPowerBIDataSourceVersion": "powerBI_V3",
        "discourageImplicitMeasures": true,
        "tables": [
            {
                "name": "Product",
                "lineageTag": "0f6b1a2c-1111-4a00-8000-000000000001",
                "columns": [
                    data_column("Product", "string"),
                    data_column("Category", "string")
                ],
                "hierarchies": [{
                    "name": "Catalog",
                    "levels": [
                        {"name": "Category", "ordinal": 0, "column": "Category"},
                        {"name": "Product", "ordinal": 1, "column": "Product"}
                    ]
                }],
                "partitions": [m_partition("Product")],
                "annotations": [{"name": "Origin", "value": "synthetic"}]
            },
            {
                "name": "Sales",
                "description": "Synthetic order lines",
                "columns": [
                    data_column("Order", "int64"),
                    data_column("Product", "string"),
                    {"name": "Quantity", "dataType": "int64", "sourceColumn": "Quantity",
                     "summarizeBy": "sum", "formatString": "0"},
                    data_column("Price", "double"),
                    data_column("Discount", "decimal"),
                    data_column("Ordered", "dateTime"),
                    data_column("Shipped", "boolean"),
                    {"type": "calculated", "name": "Revenue", "dataType": "double",
                     "expression": "Sales[Quantity] * Sales[Price]", "isDataTypeInferred": true,
                     "summarizeBy": "sum", "displayFolder": "Amounts"}
                ],
                "measures": [
                    {
                        "name": "Total Revenue",
                        "expression": "SUM(Sales[Revenue])",
                        "formatString": "#,0.00",
                        "description": "Sum of revenue",
                        "kpi": {
                            "targetExpression": "1000",
                            "statusGraphic": "Traffic Light - Single",
                            "statusExpression": "IF([Total Revenue] >= 1000, 1, -1)"
                        },
                        "annotations": [{"name": "Format", "value": "<Format Format=\"Number\" />"}]
                    },
                    {
                        "name": "Orders",
                        "expression": "COUNTROWS(Sales)",
                        "formatStringDefinition": {"expression": "\"0\""}
                    }
                ],
                "partitions": [m_partition("Sales")]
            },
            {
                "name": "Calendar",
                "columns": [{
                    "type": "calculatedTableColumn",
                    "name": "Date",
                    "dataType": "dateTime",
                    "sourceColumn": "[Date]",
                    "isNameInferred": true,
                    "isDataTypeInferred": true
                }],
                "partitions": [{
                    "name": "Calendar",
                    "mode": "import",
                    "source": {"type": "calculated", "expression": "CALENDAR(DATE(2025, 1, 1), DATE(2025, 1, 4))"}
                }]
            },
            {
                "name": "Time Calculation",
                "calculationGroup": {
                    "precedence": 1,
                    "calculationItems": [
                        {"name": "Current", "expression": "SELECTEDMEASURE()", "ordinal": 0},
                        {"name": "Year to date",
                         "expression": "TOTALYTD(SELECTEDMEASURE(), 'Calendar'[Date])",
                         "ordinal": 1}
                    ]
                },
                "columns": [
                    {"name": "Time Calculation", "dataType": "string", "sourceColumn": "Name",
                     "sortByColumn": "Ordinal", "summarizeBy": "none"},
                    {"name": "Ordinal", "dataType": "int64", "sourceColumn": "Ordinal",
                     "isHidden": true, "summarizeBy": "sum"}
                ],
                "partitions": [{
                    "name": "Partition",
                    "mode": "import",
                    "source": {"type": "calculationGroup"}
                }]
            }
        ],
        "relationships": [{
            "name": RELATIONSHIP,
            "fromTable": "Sales",
            "fromColumn": "Product",
            "toTable": "Product",
            "toColumn": "Product"
        }],
        "roles": [{
            "name": "Outdoor buyers",
            "modelPermission": "read",
            "tablePermissions": [{"name": "Product", "filterExpression": "[Category] = \"Outdoor\""}]
        }],
        "perspectives": [{
            "name": "Sales overview",
            "tables": [{
                "name": "Sales",
                "columns": [{"name": "Quantity"}],
                "measures": [{"name": "Total Revenue"}]
            }]
        }],
        "cultures": [{
            "name": "fr-FR",
            "translations": {
                "model": {
                    "name": "Model",
                    "tables": [{
                        "name": "Sales",
                        "translatedCaption": "Ventes",
                        "measures": [{"name": "Total Revenue", "translatedCaption": "Chiffre d'affaires"}]
                    }]
                }
            }
        }],
        "expressions": [{
            "name": "Region",
            "kind": "m",
            "expression": "\"West\" meta [IsParameterQuery=true, Type=\"Text\", IsParameterQueryRequired=true]"
        }],
        "annotations": [
            {"name": "PBI_QueryOrder", "value": "[\"Product\",\"Sales\"]"},
            {"name": "__PBI_TimeIntelligenceEnabled", "value": "0"}
        ]
    })
}

fn synthetic_data() -> EncodedData {
    EncodedData {
        tables: vec![
            table(
                "Product",
                vec![
                    ("Product", hash_column("product-product", 4)),
                    ("Category", hash_column("product-category", 2)),
                ],
            ),
            table(
                "Sales",
                vec![
                    ("Order", value_column("sales-order", 4, 20)),
                    ("Product", hash_column("sales-product", 3)),
                    ("Quantity", value_column("sales-quantity", 3, 20)),
                    ("Price", hash_column("sales-price", 3)),
                    ("Discount", value_column("sales-discount", 2, 6)),
                    ("Ordered", value_column("sales-ordered", 4, 7)),
                    ("Shipped", value_column("sales-shipped", 2, 11)),
                    ("Revenue", hash_column("sales-revenue", 4)),
                ],
            ),
            table(
                "Calendar",
                vec![("Date", value_column("calendar-date", 4, 7))],
            ),
            table(
                "Time Calculation",
                vec![
                    ("Time Calculation", hash_column("tc-name", 2)),
                    ("Ordinal", value_column("tc-ordinal", 2, 20)),
                ],
            ),
        ],
        columns: Vec::new(),
        relationships: vec![EncodedRelationship::new(
            RELATIONSHIP,
            system_table(3, 3, &["INDEX"], "rel"),
            false,
        )],
        hierarchies: vec![EncodedHierarchy {
            table: "Product".into(),
            name: "Catalog".into(),
            nodes: system_table(3, 6, &["NODE"], "catalog"),
            level_starts: vec![0, 2],
        }],
    }
}

fn build() -> write::StructuralWrite {
    let model = synthetic_model();
    let out = write::fresh_with_data_at(&model, &synthetic_data(), NOW).unwrap();
    let base = write::fresh_at(&model, NOW).unwrap();
    assert_eq!(
        write::structural_at(&base, &model, &synthetic_data(), NOW).unwrap(),
        out
    );
    out
}

fn property<'a>(extra: &'a pbi_model::PropertyBag, key: &str) -> Option<&'a PropValue> {
    extra.get(key)
}

// --- tests -------------------------------------------------------------------------------------

#[test]
fn a_fresh_model_reads_back_with_the_metadata_reader() {
    let out = build();
    let db = MetadataDb::open(&out.sqlitedb).unwrap();
    let loaded = db.load(&ModelOptions::default()).unwrap();
    let m = &loaded.model;

    assert_eq!(m.culture.as_deref(), Some("en-US"));
    assert!(m.discourage_implicit_measures);
    let names: Vec<&str> = m.tables.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Product", "Sales", "Calendar", "Time Calculation"]);

    let sales = m.table("Sales").unwrap();
    assert_eq!(sales.description.as_deref(), Some("Synthetic order lines"));
    let types: Vec<(&str, DataType)> = sales
        .columns
        .iter()
        .map(|c| (c.name.as_str(), c.data_type.clone()))
        .collect();
    assert_eq!(
        types,
        [
            ("Order", DataType::Int64),
            ("Product", DataType::String),
            ("Quantity", DataType::Int64),
            ("Price", DataType::Double),
            ("Discount", DataType::Decimal),
            ("Ordered", DataType::DateTime),
            ("Shipped", DataType::Boolean),
            ("Revenue", DataType::Double),
        ]
    );
    let revenue = sales.column("Revenue").unwrap();
    assert!(
        revenue
            .expression()
            .is_some_and(|e| e.contains("Sales[Price]"))
    );
    assert_eq!(revenue.display_folder.as_deref(), Some("Amounts"));
    assert_eq!(
        sales.column("Quantity").unwrap().format_string.as_deref(),
        Some("0")
    );

    let total = sales.measure("Total Revenue").unwrap();
    assert_eq!(total.expression, "SUM(Sales[Revenue])");
    assert_eq!(total.format_string.as_deref(), Some("#,0.00"));
    assert_eq!(total.description.as_deref(), Some("Sum of revenue"));
    assert!(
        property(&total.extra, "kpi").is_some(),
        "KPI: {:?}",
        total.extra
    );
    assert_eq!(total.annotations.len(), 1);
    let orders = sales.measure("Orders").unwrap();
    assert_eq!(orders.format_string_definition().as_deref(), Some("\"0\""));

    let product = m.table("Product").unwrap();
    let catalog = &product.hierarchies[0];
    assert_eq!(catalog.name, "Catalog");
    let levels: Vec<(&str, &str)> = catalog
        .levels
        .iter()
        .map(|l| (l.name.as_str(), l.column.as_str()))
        .collect();
    assert_eq!(levels, [("Category", "Category"), ("Product", "Product")]);
    assert_eq!(product.annotations.len(), 1);

    let calendar = m.table("Calendar").unwrap();
    assert_eq!(calendar.columns[0].data_type, DataType::DateTime);

    // The metadata reader keeps the calculation group as a raw object in the table's bag.
    let time = m.table("Time Calculation").unwrap();
    let Some(PropValue::Object(group)) = property(&time.extra, "calculationGroup") else {
        panic!("calculation group: {:?}", time.extra);
    };
    assert_eq!(
        group.properties.get("precedence"),
        Some(&PropValue::Json(json!(1)))
    );
    let Some(PropValue::List(items)) = group.properties.get("calculationItem") else {
        panic!("calculation items: {:?}", group.properties);
    };
    let items: Vec<&str> = items
        .iter()
        .filter_map(|i| match i {
            PropValue::Object(o) => o.name.as_deref(),
            _ => None,
        })
        .collect();
    assert_eq!(items, ["Current", "Year to date"]);

    let r = &m.relationships[0];
    assert_eq!(r.name, RELATIONSHIP);
    assert_eq!(
        (r.from.table.as_str(), r.from.column.as_str()),
        ("Sales", "Product")
    );
    assert_eq!(
        (r.to.table.as_str(), r.to.column.as_str()),
        ("Product", "Product")
    );
    assert!(r.is_active);

    let role = &m.roles[0];
    assert_eq!(role.name, "Outdoor buyers");
    assert_eq!(
        role.table_permissions[0].filter_expression.as_deref(),
        Some("[Category] = \"Outdoor\"")
    );
    assert_eq!(m.perspectives[0].name, "Sales overview");
    assert_eq!(m.cultures[0].name, "fr-FR");
    assert_eq!(m.expressions[0].name, "Region");
    assert!(
        m.expressions[0]
            .full_expression()
            .contains("IsParameterQuery=true")
    );
    assert_eq!(m.annotations.len(), 2);
}

#[test]
fn a_fresh_model_reads_back_as_written() {
    let model = synthetic_model();
    let out = build();
    let back = write::read_tmsl(&out.sqlitedb).unwrap();
    assert_eq!(back, out.model);
    // The model as written is the input plus what the writer generated.
    let tables = back["tables"].as_array().unwrap();
    for (got, want) in tables.iter().zip(model["tables"].as_array().unwrap()) {
        assert_eq!(got["name"], want["name"]);
        assert!(got["lineageTag"].is_string(), "{}", got["name"]);
        let columns: Vec<&str> = got["columns"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["type"] != "rowNumber")
            .map(|c| c["name"].as_str().unwrap())
            .collect();
        let wanted: Vec<&str> = want["columns"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].as_str().unwrap())
            .collect();
        assert_eq!(columns, wanted);
    }
    for key in ["roles", "perspectives", "cultures", "relationships"] {
        assert_eq!(
            back[key].as_array().map(Vec::len),
            model[key].as_array().map(Vec::len),
            "{key}"
        );
    }
    assert_eq!(
        back["cultures"][0]["translations"]["model"]["tables"][0]["translatedCaption"],
        "Ventes"
    );
    // Writing the model as written changes nothing.
    assert_eq!(
        write::apply_at(&out.sqlitedb, &out.model, LATER).unwrap(),
        out.sqlitedb
    );
}

#[test]
fn the_storage_plan_holds_every_file_the_metadata_names() {
    let out = build();
    assert!(out.plan.remove.is_empty());
    let added: BTreeSet<&str> = out.plan.add.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(added.len(), out.plan.add.len(), "no file is added twice");
    let tables = write::read_tables(&out.sqlitedb).unwrap();
    let named: BTreeSet<String> = write::storage_file_paths(&tables).into_iter().collect();
    assert_eq!(
        named,
        added
            .iter()
            .map(|p| (*p).to_string())
            .collect::<BTreeSet<_>>()
    );
    assert!(write::dangling_references(&tables).is_empty());
    // The reader's storage map finds every column's files among them.
    let storage = MetadataDb::open(&out.sqlitedb)
        .unwrap()
        .storage_map()
        .unwrap();
    let sales = storage.table("Sales").unwrap();
    for column in ["Order", "Product", "Revenue"] {
        let c = sales.column(column).unwrap();
        for file in c.files() {
            assert!(
                added.contains(file.replace('\\', "/").as_str()),
                "{column}: {file}"
            );
        }
    }
    let hash_files = sales.column("Product").unwrap().files().count();
    assert!(hash_files >= 3, "idf, idfmeta and dictionary: {hash_files}");
    assert!(added.iter().any(|p| p.contains("H$Sales")));
    assert!(added.iter().any(|p| p.contains("R$Sales")));
    assert!(added.iter().any(|p| p.contains("U$Product")));
}

#[test]
fn a_model_without_a_name_keeps_the_databases_name() {
    // A `model.bim` model object often spells no name: a fresh database takes TOM's default.
    let model = synthetic_model();
    assert!(model.get("name").is_none());
    let fresh = write::fresh_at(&model, NOW).unwrap();
    assert_eq!(write::read_tmsl(&fresh).unwrap()["name"], "Model");

    // An edit without a name is no rename: the base keeps its own.
    let base = write::fresh_at(&json!({"name": "Acme model"}), NOW).unwrap();
    let mut edited = json!({"description": "Acme Outfitters sales"});
    let out = write::apply_at(&base, &edited, LATER).unwrap();
    let back = write::read_tmsl(&out).unwrap();
    assert_eq!(back["name"], "Acme model");
    assert_eq!(back["description"], "Acme Outfitters sales");
    // Naming it differently is still a refused rename.
    edited["name"] = json!("Other");
    assert!(write::apply_at(&base, &edited, LATER).is_err());
}

#[test]
fn output_is_deterministic() {
    let a = build();
    let b = build();
    assert_eq!(a, b);
    let model = synthetic_model();
    assert_eq!(
        write::fresh_at(&model, NOW).unwrap(),
        write::fresh_at(&model, NOW).unwrap()
    );
}

#[test]
fn the_fresh_database_has_the_engine_layout() {
    let bytes = write::fresh_at(&synthetic_model(), NOW).unwrap();
    assert!(bytes.starts_with(b"SQLite format 3\0"));
    // page size 4096, UTF-8 text, legacy (rollback-journal) file format: no WAL
    assert_eq!(bytes[16..18], [0x10, 0x00]);
    assert_eq!(bytes[18..20], [1, 1]);
    assert_eq!(bytes[56..60], [0, 0, 0, 1]);
    let tables = write::read_tables(&bytes).unwrap();
    let names: Vec<&str> = tables.table_names().collect();
    assert_eq!(names.len(), 69, "DBPROPERTIES and the 68 TMSCHEMA tables");
    assert!(names.contains(&"DBPROPERTIES") && names.contains(&"Model"));
    assert_eq!(tables.rows("Model").len(), 1);
    assert_eq!(tables.rows("Table").len(), 0);
    let maxid = tables
        .rows("DBPROPERTIES")
        .iter()
        .find(|r| r.get("NAME") == Some(&MetaValue::Text("MAXID".into())))
        .and_then(|r| r.get("VALUE"))
        .cloned();
    assert!(matches!(maxid, Some(MetaValue::Integer(n)) if n > 1));
}

#[test]
fn metadata_edits_apply_and_read_back() {
    let out = build();
    let mut model = out.model.clone();
    let sales = model["tables"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|t| t["name"] == "Sales")
        .unwrap();
    let measures = sales["measures"].as_array_mut().unwrap();
    measures[0]["description"] = json!("Revenue after discounts");
    measures.push(json!({"name": "Average Price", "expression": "AVERAGE(Sales[Price])"}));
    sales["columns"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|c| c["name"] == "Quantity")
        .unwrap()["isHidden"] = json!(true);
    model["roles"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "Readers", "modelPermission": "read"}));

    let edited = write::apply_at(&out.sqlitedb, &model, LATER).unwrap();
    assert_ne!(edited, out.sqlitedb);
    let back = write::read_tmsl(&edited).unwrap();
    let sales = back["tables"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "Sales")
        .unwrap();
    assert_eq!(
        sales["measures"][0]["description"],
        "Revenue after discounts"
    );
    let average = sales["measures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "Average Price")
        .unwrap();
    assert_eq!(average["expression"], "AVERAGE(Sales[Price])");
    assert!(average["lineageTag"].is_string(), "a generated lineage tag");
    assert_eq!(back["roles"].as_array().unwrap().len(), 2);

    // The crate's reader sees the same edits.
    let m = MetadataDb::open(&edited)
        .unwrap()
        .read_model(&ModelOptions::default())
        .unwrap();
    let sales = m.table("Sales").unwrap();
    assert!(sales.column("Quantity").unwrap().is_hidden);
    assert!(sales.measure("Average Price").is_some());
    assert_eq!(m.roles.len(), 2);

    // Edits are deterministic, and the edited model writes back unchanged.
    assert_eq!(
        write::apply_at(&out.sqlitedb, &model, LATER).unwrap(),
        edited
    );
    assert_eq!(write::apply_at(&edited, &back, LATER).unwrap(), edited);
}

#[test]
fn removing_and_renaming_are_structural() {
    let out = build();
    let mut model = out.model.clone();
    let tables = model["tables"].as_array_mut().unwrap();
    tables.retain(|t| t["name"] != "Calendar");
    // The calculation item that names the calendar stops using it (removing an item would change
    // the calculation group table's data, which the writer refuses).
    for t in tables
        .iter_mut()
        .filter(|t| t["name"] == "Time Calculation")
    {
        for item in t["calculationGroup"]["calculationItems"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
        {
            item["expression"] = json!("SELECTEDMEASURE()");
        }
    }
    let removed =
        write::structural_at(&out.sqlitedb, &model, &EncodedData::default(), LATER).unwrap();
    assert!(removed.plan.add.is_empty());
    assert!(!removed.plan.remove.is_empty());
    assert!(
        removed
            .plan
            .remove
            .iter()
            .all(|p| p.to_ascii_lowercase().contains("calendar")),
        "{:?}",
        removed.plan.remove
    );
    let back = write::read_tmsl(&removed.sqlitedb).unwrap();
    assert_eq!(back, removed.model);
    assert!(
        back["tables"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["name"] != "Calendar")
    );
    let tables = write::read_tables(&removed.sqlitedb).unwrap();
    assert!(write::dangling_references(&tables).is_empty());

    // A renamed table keeps its storage: no file moves.
    let mut renames = write::Renames::default();
    renames.tables.push(("Product".into(), "Item".into()));
    let mut model = out.model.clone();
    rename_table(&mut model, "Product", "Item");
    let renamed = write::structural_renamed_at(
        &out.sqlitedb,
        &renames,
        &model,
        &EncodedData::default(),
        LATER,
    )
    .unwrap();
    assert!(renamed.plan.is_empty());
    let m = MetadataDb::open(&renamed.sqlitedb)
        .unwrap()
        .read_model(&ModelOptions::default())
        .unwrap();
    assert!(m.table("Item").is_some() && m.table("Product").is_none());
    assert_eq!(m.relationships[0].to.table, "Item");
}

fn rename_table(model: &mut Value, from: &str, to: &str) {
    for t in model["tables"].as_array_mut().unwrap() {
        if t["name"] == from {
            t["name"] = json!(to);
        }
    }
    for r in model["relationships"].as_array_mut().unwrap() {
        for key in ["fromTable", "toTable"] {
            if r[key] == from {
                r[key] = json!(to);
            }
        }
    }
    for role in model["roles"].as_array_mut().unwrap() {
        for p in role["tablePermissions"]
            .as_array_mut()
            .into_iter()
            .flatten()
        {
            if p["name"] == from {
                p["name"] = json!(to);
            }
        }
    }
}

#[test]
fn changes_that_need_data_are_refused_whole() {
    let out = build();
    let mut model = out.model.clone();
    let sales = model["tables"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|t| t["name"] == "Sales")
        .unwrap();
    sales["measures"][0]["description"] = json!("changed");
    sales["columns"]
        .as_array_mut()
        .unwrap()
        .push(data_column("Region", "string"));
    // A metadata-only write refuses the new column (and writes nothing else either).
    match write::apply_at(&out.sqlitedb, &model, LATER) {
        Err(MetadataWriteError::UnsupportedChange(changes)) => {
            assert!(
                changes
                    .iter()
                    .any(|c| c.object.contains("Region") && c.what.contains("added")),
                "{changes:?}"
            );
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    // So does a structural write without the column's data.
    assert!(matches!(
        write::structural_at(&out.sqlitedb, &model, &EncodedData::default(), LATER),
        Err(MetadataWriteError::UnsupportedChange(_))
    ));
}

#[test]
fn bad_input_is_an_error() {
    let model = synthetic_model();
    assert!(matches!(
        write::apply_at(b"not a database", &model, NOW),
        Err(MetadataWriteError::NotSqlite)
    ));
    assert!(write::read_tmsl(b"SQLite format 3\0").is_err());
    assert!(write::fresh_at(&json!("not a model"), NOW).is_err());
    let base = write::fresh_at(&model, NOW).unwrap();
    assert!(write::read_tmsl(&base[..base.len() / 2]).is_err());
}

// --- engine-written fixtures through the public API ---------------------------------------------

fn fixture(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("data")
        .join("metadata_engine")
        .join(name)
}

fn bim(name: &str) -> Value {
    let doc: Value =
        serde_json::from_str(&std::fs::read_to_string(fixture(name)).unwrap()).unwrap();
    doc["model"].clone()
}

const FIXED_TIME: i64 = 134_000_000_000_000_000;

#[test]
fn engine_fixtures_read_and_write_through_the_json_api() {
    for (case, edits) in [
        ("objects", &["add_and_change", "remove", "calendars"][..]),
        ("sources", &["sources"]),
        ("properties", &["aggregations"]),
        ("variations", &["variation_props", "variation_rename"]),
        ("preview", &["preview_change", "preview_remove"]),
    ] {
        let bytes = std::fs::read(fixture(&format!("{case}.sqlitedb"))).unwrap();
        assert_eq!(
            write::read_tmsl(&bytes).unwrap(),
            bim(&format!("{case}.model.bim")),
            "{case}"
        );
        assert_eq!(
            write::apply_at(&bytes, &bim(&format!("{case}.model.bim")), FIXED_TIME).unwrap(),
            bytes,
            "{case}"
        );
        for edit in edits {
            let written = write::apply_at(
                &bytes,
                &bim(&format!("{case}.{edit}.request.bim")),
                FIXED_TIME,
            )
            .unwrap();
            assert_eq!(
                write::read_tmsl(&written).unwrap(),
                bim(&format!("{case}.{edit}.expected.bim")),
                "{case}.{edit}"
            );
        }
        // The engine's file also opens with the crate's reader.
        MetadataDb::open(&bytes)
            .unwrap()
            .load(&ModelOptions::default())
            .unwrap();
    }
}

#[test]
fn damaged_databases_are_refused_without_panicking() {
    let bytes = std::fs::read(fixture("synthetic.sqlitedb")).unwrap();
    pbi_vertipaq::fuzz_metadata_write(&bytes);
    for cut in [0, 100, 4096, bytes.len() / 2, bytes.len() - 1] {
        pbi_vertipaq::fuzz_metadata_write(&bytes[..cut]);
    }
    for at in (0..bytes.len()).step_by(4093) {
        let mut damaged = bytes.clone();
        damaged[at] ^= 0x5A;
        pbi_vertipaq::fuzz_metadata_write(&damaged);
    }
    pbi_vertipaq::fuzz_metadata_write(br#"{"tables":[{"name":"T","columns":[{"name":"A"}]}]}"#);
}
