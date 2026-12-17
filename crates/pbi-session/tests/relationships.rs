#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Relationship checks against the loaded data (Desktop's "The cardinality
//! you selected isn't valid for this relationship"), the cardinality Desktop
//! preselects from the data, and relationship autodetect, on small
//! in-memory models and the Acme Outfitters example.

use std::path::PathBuf;
use std::sync::Arc;

use chrono::TimeZone;
use pbi_model::{
    Cardinality, ColumnRef, CommandGroup, CreateRelationship, CrossFilter, DeleteRelationship,
    Relationship, SetRelationshipProperties,
};
use pbi_session::{FixedClock, RefreshOptions, Session, SessionOptions, SuggestedRelationship};

fn options() -> SessionOptions {
    SessionOptions {
        clock: Some(Arc::new(FixedClock::utc(
            chrono::Utc
                .with_ymd_and_hms(2026, 12, 17, 9, 0, 0)
                .single()
                .unwrap(),
        ))),
        ..SessionOptions::default()
    }
}

/// An import table from an M `#table`.
fn table(name: &str, columns: &[(&str, &str)], m_type: &str, rows: &str) -> String {
    let columns: Vec<String> = columns
        .iter()
        .enumerate()
        .map(|(i, (column, data_type))| {
            format!(r#"{{"name": "{column}", "dataType": "{data_type}", "sourceColumn": "c{i}"}}"#)
        })
        .collect();
    format!(
        r##"{{"name": "{name}", "columns": [{}], "partitions": [{{"name": "{name}", "mode": "import", "source": {{"type": "m", "expression": "#table(type table [{m_type}], {{{rows}}})"}}}}]}}"##,
        columns.join(", ")
    )
}

fn session(tables: &[String], relationships: &str) -> Session {
    let bim = format!(
        r#"{{"compatibilityLevel": 1567, "model": {{"culture": "en-US", "tables": [{}], "relationships": {relationships}}}}}"#,
        tables.join(", ")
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

/// Sales (many side), Stores (unique ids, a repeated region), Regions (a
/// blank key).
fn shop(relationships: &str) -> Session {
    session(
        &[
            table(
                "Sales",
                &[
                    ("Sale ID", "int64"),
                    ("Store ID", "int64"),
                    ("Region", "string"),
                ],
                r#"c0 = Int64.Type, c1 = Int64.Type, c2 = text"#,
                r#"{1, 1, \"West\"}, {2, 1, \"West\"}, {3, 2, \"East\"}, {4, 3, \"East\"}"#,
            ),
            table(
                "Stores",
                &[("Store ID", "int64"), ("Region", "string")],
                r#"c0 = Int64.Type, c1 = text"#,
                r#"{1, \"West\"}, {2, \"East\"}, {3, \"west\"}"#,
            ),
            table(
                "Regions",
                &[("Region", "string"), ("Manager", "string")],
                r#"c0 = text, c1 = text"#,
                r#"{\"West\", \"Ana\"}, {\"East\", \"Jo\"}, {null, \"Lee\"}"#,
            ),
        ],
        relationships,
    )
}

fn create(
    from: (&str, &str),
    to: (&str, &str),
    cardinality: (Cardinality, Cardinality),
) -> CreateRelationship {
    let mut r = Relationship::new(
        "new",
        ColumnRef::new(from.0, from.1),
        ColumnRef::new(to.0, to.1),
    );
    r.from_cardinality = cardinality.0;
    r.to_cardinality = cardinality.1;
    r.is_active = false;
    CreateRelationship {
        relationship: r,
        index: None,
    }
}

fn codes(issues: &[pbi_session::EditIssue]) -> Vec<&str> {
    issues.iter().map(|i| i.code).collect()
}

#[tokio::test]
async fn one_side_keys_are_checked_against_the_loaded_data() {
    let many_to_one = (Cardinality::Many, Cardinality::One);
    let s = shop("[]");

    // No data loaded: the keys cannot be checked, which is only a warning.
    let check = s.validate_relationship_edit(&create(
        ("Sales", "Region"),
        ("Stores", "Region"),
        many_to_one.clone(),
    ));
    assert!(check.is_valid(), "{check:?}");
    assert_eq!(codes(&check.warnings), ["REL003"]);
    assert!(check.warnings[0].message.contains("no data loaded"));

    s.refresh(RefreshOptions::all()).await.unwrap();

    // Duplicates on the one side (text keys compare case-insensitively).
    let check = s.validate_relationship_edit(&create(
        ("Sales", "Region"),
        ("Stores", "Region"),
        many_to_one.clone(),
    ));
    assert_eq!(codes(&check.errors), ["REL003"], "{check:?}");
    let message = &check.errors[0].message;
    assert!(
        message.starts_with("The cardinality you selected isn't valid for this relationship: Stores[Region] has 1 duplicate value(s) (for example 'West')"),
        "{message}"
    );
    assert!(check.warnings.is_empty());

    // A blank on the one side.
    let check = s.validate_relationship_edit(&create(
        ("Sales", "Region"),
        ("Regions", "Region"),
        many_to_one.clone(),
    ));
    assert_eq!(codes(&check.errors), ["REL004"], "{check:?}");
    assert!(
        check.errors[0]
            .message
            .contains("Regions[Region] has 1 blank value(s)")
    );

    // One-to-one needs both sides unique; one-to-many puts the one side on `from`.
    let one_to_one = s.validate_relationship_edit(&create(
        ("Stores", "Store ID"),
        ("Sales", "Store ID"),
        (Cardinality::One, Cardinality::One),
    ));
    assert_eq!(codes(&one_to_one.errors), ["REL003"]);
    assert!(
        one_to_one.errors[0]
            .message
            .contains("Sales[Store ID] has 1 duplicate")
    );
    let one_to_many = s.validate_relationship_edit(&create(
        ("Stores", "Store ID"),
        ("Sales", "Store ID"),
        (Cardinality::One, Cardinality::Many),
    ));
    assert_eq!(one_to_many, Default::default());

    // Many-to-many and valid keys pass.
    for (from, to, cardinality) in [
        (
            ("Sales", "Region"),
            ("Stores", "Region"),
            (Cardinality::Many, Cardinality::Many),
        ),
        (
            ("Sales", "Store ID"),
            ("Stores", "Store ID"),
            many_to_one.clone(),
        ),
    ] {
        let check = s.validate_relationship_edit(&create(from, to, cardinality));
        assert_eq!(check, Default::default());
    }
}

#[tokio::test]
async fn only_changed_keys_are_checked() {
    // An existing many-to-many relationship on duplicate keys.
    let s = shop(
        r#"[{"name": "r", "fromTable": "Sales", "fromColumn": "Region", "toTable": "Stores", "toColumn": "Region", "toCardinality": "many", "isActive": false}]"#,
    );
    s.refresh(RefreshOptions::all()).await.unwrap();
    let id = s.document().model.as_ref().unwrap().relationships[0].id;
    let activate = SetRelationshipProperties {
        relationship: id,
        is_active: Some(true),
        cross_filtering_behavior: Some(CrossFilter::BothDirections),
        ..SetRelationshipProperties::default()
    };
    assert!(s.validate_relationship_edit(&activate).is_valid());
    let to_one = SetRelationshipProperties {
        relationship: id,
        to_cardinality: Some(Cardinality::One),
        ..SetRelationshipProperties::default()
    };
    let check = s.validate_relationship_edit(&to_one);
    assert_eq!(codes(&check.errors), ["REL003"]);
    assert_eq!(check.errors[0].object, Some(id));
    // Deleting it checks nothing.
    assert!(
        s.validate_relationship_edit(&DeleteRelationship { relationship: id })
            .is_valid()
    );
}

#[tokio::test]
async fn the_suggested_cardinality_follows_the_data() {
    let s = shop("[]");
    let col = |t: &str, c: &str| ColumnRef::new(t, c);
    assert_eq!(
        s.suggest_relationship(&col("Sales", "Store ID"), &col("Stores", "Store ID"))
            .unwrap(),
        None,
        "nothing is suggested without data"
    );
    s.refresh(RefreshOptions::all()).await.unwrap();
    let suggest =
        |from: ColumnRef, to: ColumnRef| s.suggest_relationship(&from, &to).unwrap().unwrap();
    let pick = |from, to, cross| SuggestedRelationship {
        from_cardinality: from,
        to_cardinality: to,
        cross_filtering_behavior: cross,
    };
    use Cardinality::{Many, One};
    assert_eq!(
        suggest(col("Sales", "Store ID"), col("Stores", "Store ID")),
        pick(Many, One, CrossFilter::OneDirection)
    );
    assert_eq!(
        suggest(col("Stores", "Store ID"), col("Sales", "Store ID")),
        pick(One, Many, CrossFilter::OneDirection)
    );
    assert_eq!(
        suggest(col("Sales", "Sale ID"), col("Stores", "Store ID")),
        pick(One, One, CrossFilter::BothDirections)
    );
    // A blank keeps a column off the one side.
    assert_eq!(
        suggest(col("Stores", "Region"), col("Regions", "Region")),
        pick(Many, Many, CrossFilter::OneDirection)
    );
}

/// Sales, Stores and Products with keys named alike, and the pairs
/// autodetect must leave alone.
fn catalog() -> Session {
    session(
        &[
            table(
                "Sales",
                &[
                    ("Sale ID", "int64"),
                    ("Store ID", "int64"),
                    ("ProductCode", "string"),
                    ("City", "string"),
                ],
                r#"c0 = Int64.Type, c1 = Int64.Type, c2 = text, c3 = text"#,
                r#"{1, 1, \"a\", \"Paris\"}, {2, 1, \"b\", \"Rome\"}, {3, 2, \"A\", \"Paris\"}, {4, 3, \"c\", \"Oslo\"}"#,
            ),
            table(
                "Stores",
                &[("store id", "int64"), ("City", "string")],
                r#"c0 = Int64.Type, c1 = text"#,
                r#"{1, \"Paris\"}, {2, \"Rome\"}, {3, \"Paris\"}"#,
            ),
            table(
                "Products",
                &[("Product Code", "string"), ("Store ID", "int64")],
                r#"c0 = text, c1 = Int64.Type"#,
                r#"{\"a\", 1}, {\"b\", 1}, {\"c\", 2}"#,
            ),
            table(
                "Regions",
                &[("Store ID", "string")],
                r#"c0 = text"#,
                r#"{\"1\"}"#,
            ),
            table(
                "Archive",
                &[("Sale ID", "int64")],
                r#"c0 = Int64.Type"#,
                r#"{100}, {101}"#,
            ),
            table(
                "Notes",
                &[("Note Sale", "int64"), ("Sale ID", "int64")],
                r#"c0 = Int64.Type, c1 = Int64.Type"#,
                r#"{1, 1}, {2, 2}"#,
            ),
        ],
        r#"[{"name": "notes", "fromTable": "Notes", "fromColumn": "Note Sale", "toTable": "Sales", "toColumn": "Sale ID"}]"#,
    )
}

fn describe(r: &Relationship) -> String {
    format!(
        "{}[{}] {}:{} {}[{}] {}",
        r.from.table,
        r.from.column,
        r.from_cardinality.as_str(),
        r.to_cardinality.as_str(),
        r.to.table,
        r.to.column,
        r.cross_filtering_behavior.as_str()
    )
}

#[tokio::test]
async fn autodetect_joins_named_keys_with_a_unique_side() {
    let s = catalog();
    let before = s.detect_relationships(None).unwrap();
    assert!(before.relationships.is_empty());
    assert_eq!(
        before.unloaded,
        ["Sales", "Stores", "Products", "Regions", "Archive", "Notes"]
    );

    s.refresh(RefreshOptions::all()).await.unwrap();
    let found = s.detect_relationships(None).unwrap();
    assert!(found.unloaded.is_empty());
    let proposed: Vec<String> = found
        .relationships
        .iter()
        .map(|d| describe(&d.relationship))
        .collect();
    // Names match ignoring case and spaces; text keys case-insensitively.
    assert_eq!(
        proposed,
        [
            "Sales[Store ID] many:one Stores[store id] oneDirection",
            "Sales[ProductCode] many:one Products[Product Code] oneDirection",
        ]
    );
    let matched: Vec<(usize, usize)> = found
        .relationships
        .iter()
        .map(|d| (d.matched_values, d.from_values))
        .collect();
    assert_eq!(matched, [(3, 3), (3, 3)]);
    assert!(found.relationships.iter().all(|d| d.relationship.is_active));

    let skipped: Vec<String> = found
        .skipped
        .iter()
        .map(|p| {
            format!(
                "{}[{}] {}[{}]: {}",
                p.from.table, p.from.column, p.to.table, p.to.column, p.reason
            )
        })
        .collect();
    let has = |needle: &str| {
        assert!(
            skipped.iter().any(|s| s.contains(needle)),
            "{needle:?} not in {skipped:#?}"
        )
    };
    has("Sales[City] Stores[City]: neither column has unique, non-blank values");
    has("Sales[Store ID] Regions[Store ID]: their data types differ (int64 and string)");
    has("Archive[Sale ID] Sales[Sale ID]: only 0 of the 2 values");
    has("Notes[Sale ID] Sales[Sale ID]: 'Notes' and 'Sales' are already related");
    // Stores would filter Sales directly and through Products.
    has("Products[Store ID] Stores[store id]: ");
    has("along two active paths");
    assert_eq!(skipped.len(), 9, "{skipped:#?}");

    // Applied as they come, they keep the model valid.
    let mut group = CommandGroup::new("Autodetect relationships");
    for (i, d) in found.relationships.iter().enumerate() {
        let mut r = d.relationship.clone();
        r.name = format!("auto-{i}");
        group = group.with(CreateRelationship {
            relationship: r,
            index: None,
        });
    }
    assert!(s.validate_relationship_edit(&group).is_valid());
    s.execute_document_command(group).await.unwrap();
    let again = s.detect_relationships(None).unwrap();
    assert!(again.relationships.is_empty(), "{again:#?}");
}

#[tokio::test]
async fn autodetect_after_a_refresh_looks_at_the_tables_it_loaded() {
    let s = catalog();
    s.refresh(RefreshOptions::all()).await.unwrap();
    let found = s
        .detect_relationships(Some(&["products".to_owned()]))
        .unwrap();
    let proposed: Vec<String> = found
        .relationships
        .iter()
        .map(|d| describe(&d.relationship))
        .collect();
    assert_eq!(
        proposed,
        [
            "Sales[ProductCode] many:one Products[Product Code] oneDirection",
            "Products[Store ID] many:one Stores[store id] oneDirection",
        ]
    );
}

/// Autodetect reads (and so caches the encoding of) only the columns with a
/// same-named column of a comparable type in another table: not a fact
/// table's amounts, nor a name that is a number elsewhere.
#[tokio::test]
async fn autodetect_reads_only_same_named_columns() {
    let s = session(
        &[
            table(
                "Sales",
                &[("Store ID", "int64"), ("Amount", "double")],
                r#"c0 = Int64.Type, c1 = number"#,
                r#"{1, 2.5}, {2, 4.0}, {1, 8.25}"#,
            ),
            table(
                "Stores",
                &[("Store ID", "int64"), ("Name", "string")],
                r#"c0 = Int64.Type, c1 = text"#,
                r#"{1, \"North\"}, {2, \"South\"}"#,
            ),
            table(
                "Codes",
                &[("Name", "int64")],
                r#"c0 = Int64.Type"#,
                r#"{7}"#,
            ),
        ],
        "[]",
    );
    s.refresh(RefreshOptions::all()).await.unwrap();
    let found = s.detect_relationships(None).unwrap();
    let proposed: Vec<String> = found
        .relationships
        .iter()
        .map(|d| describe(&d.relationship))
        .collect();
    assert_eq!(
        proposed,
        ["Sales[Store ID] many:one Stores[Store ID] oneDirection"]
    );
    assert_eq!(found.skipped.len(), 1, "{:#?}", found.skipped);
    assert!(
        found.skipped[0]
            .reason
            .contains("their data types differ (string and int64)"),
        "{:#?}",
        found.skipped
    );

    // Encoding a column autodetect read adds nothing; one it did not read
    // adds its dictionary.
    let snapshot = s.snapshot();
    for (table, read, unread) in [
        ("Sales", "Store ID", "Amount"),
        ("Stores", "Store ID", "Name"),
    ] {
        let data = snapshot.table(table).unwrap();
        let before = data.memory_bytes();
        data.encoded(read).unwrap();
        assert_eq!(data.memory_bytes(), before, "{table}[{read}] was read");
        data.encoded(unread).unwrap();
        assert!(
            data.memory_bytes() > before,
            "{table}[{unread}] was read by autodetect"
        );
    }
}

fn reference_root() -> PathBuf {
    std::env::var_os("DASHCRAFT_REFERENCE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference"))
}

/// The example's relationships deleted, autodetect finds the ones joining
/// columns with the same name and a unique side again. Not found: the date
/// relationships (`Order Date`, `Ship Date` and `Month` against `Date`, a
/// calculated table, under other names) and `Targets[Region] → Stores[Region]`
/// (many-to-many). Desktop gives the customer relationship a single
/// direction; the example has it both ways, and also security filters both
/// ways on returns.
#[tokio::test]
async fn autodetect_finds_the_example_relationships_again() {
    let dir = reference_root().join("examples/acme-outfitters");
    let pbip = dir.join("AcmeOutfitters.pbip");
    if !pbip.exists() {
        println!("SKIP: {} missing", pbip.display());
        return;
    }
    let s = Session::open(
        &pbip,
        SessionOptions {
            blob_map: Some(dir.join("blob-map.json")),
            ..options()
        },
    )
    .unwrap();
    let report = s.refresh(RefreshOptions::all()).await.unwrap();
    assert!(report.is_ok(), "{report:#?}");
    let committed: Vec<Relationship> = s.document().model.as_ref().unwrap().relationships.clone();
    assert!(
        s.detect_relationships(None)
            .unwrap()
            .relationships
            .is_empty(),
        "nothing new while the example's relationships are there"
    );

    let mut delete = CommandGroup::new("Delete all relationships");
    for r in &committed {
        delete = delete.with(DeleteRelationship { relationship: r.id });
    }
    s.execute_document_command(delete).await.unwrap();
    let found = s.detect_relationships(None).unwrap();
    let mut proposed: Vec<String> = found
        .relationships
        .iter()
        .map(|d| describe(&d.relationship))
        .collect();
    proposed.sort();
    assert_eq!(
        proposed,
        [
            "Orders[Customer ID] many:one Customers[Customer ID] oneDirection",
            "Orders[Product ID] many:one Products[Product ID] oneDirection",
            "Orders[Store ID] many:one Stores[Store ID] oneDirection",
            "Returns[Order ID] one:one Orders[Order ID] bothDirections",
        ]
    );
    for d in &found.relationships {
        let r = &d.relationship;
        let same = committed
            .iter()
            .find(|c| c.from == r.from && c.to == r.to)
            .unwrap_or_else(|| panic!("{} is not in the example", describe(r)));
        assert_eq!(
            (&same.from_cardinality, &same.to_cardinality),
            (&r.from_cardinality, &r.to_cardinality)
        );
    }
    // Neither side unique: many-to-many is never detected.
    let mut skipped: Vec<String> = found
        .skipped
        .iter()
        .map(|p| {
            format!(
                "{}[{}] {}[{}]",
                p.from.table, p.from.column, p.to.table, p.to.column
            )
        })
        .collect();
    skipped.sort();
    assert_eq!(
        skipped,
        [
            "Customers[City] Stores[City]",
            "Customers[State] Stores[State]",
            "Stores[Region] Targets[Region]",
        ]
    );
}
