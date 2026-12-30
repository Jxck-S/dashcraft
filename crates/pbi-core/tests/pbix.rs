//! PBIX writing (`pbix_bytes`): thin reports from the Acme Outfitters
//! example and repacks of the committed Microsoft sample PBIX files.
//!
//! The samples are found through `$DASHCRAFT_REFERENCE`, falling back to the
//! repository's `reference/` folder; a missing sample prints `SKIP:`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::path::PathBuf;

use pbi_core::{
    CoreError, ModelData, OpenOptions, OpenedDocument, PbixMode, TableValues, diff_documents,
    edited_document, open_bytes, open_path, pbit_bytes, pbix_bytes, pbix_bytes_with_data,
    pbix_output_with_data, pbix_tables_needing_data,
};
use pbi_model::{
    DatasetReference, Document, ModelStatus, PartitionSource, SourceFormat, TableKind,
};
use pretty_assertions::assert_eq;
use serde_json::Value;

fn reference_root() -> PathBuf {
    std::env::var_os("DASHCRAFT_REFERENCE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference"))
}

fn acme() -> OpenedDocument {
    let path = reference_root().join("examples/acme-outfitters");
    open_path(&path, &OpenOptions::default()).unwrap()
}

/// A committed Microsoft sample, opened; `None` (with SKIP) when missing.
fn sample(file: &str) -> Option<OpenedDocument> {
    let path = reference_root().join("samples/microsoft").join(file);
    if !path.is_file() {
        eprintln!("SKIP: {} missing", path.display());
        return None;
    }
    Some(open_path(&path, &OpenOptions::default()).unwrap())
}

/// The entries of a ZIP package by (raw) name, in archive order.
fn entries(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut out = Vec::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).unwrap();
        let mut data = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut data).unwrap();
        out.push((entry.name().unwrap().to_string(), data));
    }
    out
}

fn entry_map(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    entries(bytes).into_iter().collect()
}

/// Asserts that a written package passes the loader rules.
fn assert_clean(bytes: &[u8]) {
    let issues = pbi_pbix::check_bytes(bytes).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
}

/// Asserts that two models are equal (object ids and origins aside).
fn assert_same_model(a: &Document, b: &Document) {
    let only_model = |d: &Document| Document {
        model: d.model.clone(),
        ..Document::default()
    };
    let diff = diff_documents(&only_model(a), &only_model(b));
    let changes: Vec<String> = diff
        .objects
        .iter()
        .map(|o| {
            let props: Vec<String> = o
                .properties
                .iter()
                .map(|p| {
                    let short = |v: &Option<Value>| {
                        let s = v.as_ref().map(Value::to_string).unwrap_or_default();
                        s.chars().take(300).collect::<String>()
                    };
                    format!("{}: {} -> {}", p.name, short(&p.before), short(&p.after))
                })
                .collect();
            format!("{:?} {} {:?} {props:?}", o.kind, o.path, o.change)
        })
        .collect();
    assert!(diff.is_empty(), "{changes:#?}");
}

fn normalized<T: serde::Serialize>(value: &T) -> Value {
    fn strip(v: &mut Value) {
        match v {
            Value::Object(map) => {
                map.remove("id");
                map.remove("origin");
                map.values_mut().for_each(strip);
            }
            Value::Array(items) => items.iter_mut().for_each(strip),
            _ => {}
        }
    }
    let mut v = serde_json::to_value(value).unwrap();
    strip(&mut v);
    v
}

fn thin_mode() -> PbixMode {
    PbixMode::Thin {
        connection: "powerbi://api.powerbi.com/v1.0/myorg/Acme Analytics".into(),
        model: "AcmeOutfitters".into(),
    }
}

#[test]
fn acme_thin_pbix_reopens_live_connected() {
    let opened = acme();
    let bytes = pbix_bytes(&opened, &thin_mode()).unwrap();
    assert_clean(&bytes);
    let parts = entry_map(&bytes);
    assert!(!parts.contains_key("DataModel"));
    assert!(!parts.contains_key("DataModelSchema"));
    assert!(!parts.contains_key("SecurityBindings"));
    let connections: Value = serde_json::from_slice(&parts["Connections"]).unwrap();
    assert_eq!(
        connections["Connections"][0]["ConnectionString"],
        "Data Source=powerbi://api.powerbi.com/v1.0/myorg/Acme Analytics;Initial Catalog=AcmeOutfitters"
    );

    let thin = open_bytes("Thin.pbix", bytes, &OpenOptions::default()).unwrap();
    let doc = &thin.document;
    assert_eq!(doc.source.format, SourceFormat::Pbix);
    assert!(doc.model.is_none());
    assert!(matches!(doc.model_status, ModelStatus::Remote { .. }));
    match &doc.reports[0].dataset_reference {
        DatasetReference::ByConnection {
            connection_type, ..
        } => assert_eq!(
            connection_type.as_deref(),
            Some("analysisServicesDatabaseLive")
        ),
        other => panic!("unexpected dataset reference {other:?}"),
    }
    let (a, b) = (&doc.reports[0], &opened.document.reports[0]);
    assert_eq!(normalized(&a.pages), normalized(&b.pages));
    assert_eq!(normalized(&a.filters), normalized(&b.filters));
    assert_eq!(normalized(&a.theme), normalized(&b.theme));

    // A thin PBIX repacks around its live connection.
    let again = pbix_bytes(&thin, &PbixMode::Repack).unwrap();
    assert_clean(&again);
    let again_parts = entry_map(&again);
    assert_eq!(again_parts["Connections"], parts["Connections"]);
    let reopened = open_bytes("Again.pbix", again, &OpenOptions::default()).unwrap();
    assert!(reopened.document.reports[0].dataset_reference.is_remote());
    assert_eq!(
        normalized(&reopened.document.reports[0].pages),
        normalized(&b.pages)
    );
}

#[test]
fn acme_pbit_passes_the_loader_rules() {
    let bytes = pbit_bytes(&acme()).unwrap();
    assert_clean(&bytes);
    let names: Vec<String> = entries(&bytes).into_iter().map(|(n, _)| n).collect();
    assert_eq!(names[..2], ["Version", "[Content_Types].xml"]);
}

#[test]
fn thin_pbix_refuses_an_unusable_connection() {
    let mode = PbixMode::Thin {
        connection: "https://example.invalid/acme".into(),
        model: "AcmeOutfitters".into(),
    };
    let err = pbix_bytes(&acme(), &mode).unwrap_err();
    assert!(
        matches!(&err, CoreError::Save(m) if m.contains("powerbi://")),
        "{err}"
    );
}

#[test]
fn only_a_pbix_repacks() {
    let err = pbix_bytes(&acme(), &PbixMode::Repack).unwrap_err();
    assert!(
        matches!(&err, CoreError::Save(m) if m.contains("only a PBIX")),
        "{err}"
    );
}

/// Package parts a repack regenerates or leaves out.
fn regenerated(name: &str) -> bool {
    matches!(
        name,
        "Version"
            | "[Content_Types].xml"
            | "DiagramLayout"
            | "Settings"
            | "Metadata"
            | "SecurityBindings"
    ) || name.starts_with("_rels/")
        || name.starts_with("Report/")
}

#[test]
fn sample_pbix_files_repack_with_their_data_model_and_parts() {
    for file in [
        "Revenue Opportunities.pbix",
        "Corporate Spend.pbix",
        "Regional Sales Sample.pbix",
    ] {
        let Some(opened) = sample(file) else {
            continue;
        };
        let source = std::fs::read(reference_root().join("samples/microsoft").join(file)).unwrap();
        let bytes =
            pbix_bytes(&opened, &PbixMode::Repack).unwrap_or_else(|e| panic!("{file}: {e}"));
        assert_clean(&bytes);
        let before = entry_map(&source);
        let after = entry_map(&bytes);
        // Every part but the regenerated ones is carried over byte for byte;
        // `SecurityBindings` and package relationships are left out.
        for (name, data) in &before {
            if regenerated(name) {
                continue;
            }
            assert_eq!(after.get(name), Some(data), "{file}: {name}");
        }
        assert!(!after.contains_key("SecurityBindings"), "{file}");
        assert!(!after.keys().any(|n| n.starts_with("_rels/")), "{file}");
        for (name, data) in &before {
            if name.starts_with("Report/")
                && !name.starts_with("Report/definition/")
                && name != "Report/Layout"
            {
                assert_eq!(after.get(name), Some(data), "{file}: {name}");
            }
        }

        let reopened = open_bytes(file, bytes, &OpenOptions::default()).unwrap();
        assert_same_model(&reopened.document, &opened.document);
        assert_eq!(reopened.document.reports.len(), 1, "{file}");
        assert_eq!(
            normalized(&reopened.document.reports[0].pages),
            normalized(&opened.document.reports[0].pages),
            "{file}"
        );
        assert_eq!(
            reopened.document.diagram_layout, opened.document.diagram_layout,
            "{file}"
        );
    }
}

#[test]
fn report_edits_repack_around_the_unchanged_data_model() {
    let Some(opened) = sample("Revenue Opportunities.pbix") else {
        return;
    };
    let mut current = opened.document.clone();
    let page = &mut current.reports[0].pages[0];
    page.display_name = "Pipeline overview".into();
    let visual = &mut page.visuals[0];
    visual.position.x += 25.0;
    let (visual_name, x) = (visual.name.clone(), visual.position.x);
    let edited = edited_document(&opened, &current).unwrap();
    assert!(
        pbix_tables_needing_data(&edited, &PbixMode::Repack)
            .unwrap()
            .is_empty()
    );
    let bytes = pbix_bytes(&edited, &PbixMode::Repack).unwrap();
    assert_clean(&bytes);

    let source =
        std::fs::read(reference_root().join("samples/microsoft/Revenue Opportunities.pbix"))
            .unwrap();
    assert_eq!(
        entry_map(&bytes)["DataModel"],
        entry_map(&source)["DataModel"]
    );
    let reopened =
        open_bytes("Revenue Opportunities.pbix", bytes, &OpenOptions::default()).unwrap();
    assert_same_model(&reopened.document, &opened.document);
    let page = &reopened.document.reports[0].pages[0];
    assert_eq!(page.display_name, "Pipeline overview");
    let moved = page.visuals.iter().find(|v| v.name == visual_name).unwrap();
    assert!((moved.position.x - x).abs() < 1e-9);
}

#[test]
fn metadata_edits_repack_with_the_stored_data() {
    let Some(opened) = sample("Revenue Opportunities.pbix") else {
        return;
    };
    let mut current = opened.document.clone();
    let model = current.model.as_mut().unwrap();
    model.tables[0].description = Some("Edited after opening".into());
    let measure = model
        .tables
        .iter_mut()
        .flat_map(|t| t.measures.iter_mut())
        .next()
        .unwrap();
    measure.format_string = Some("#,0.00".into());
    let measure_name = measure.name.clone();
    let edited = edited_document(&opened, &current).unwrap();
    assert!(
        pbix_tables_needing_data(&edited, &PbixMode::Repack)
            .unwrap()
            .is_empty()
    );
    let bytes = pbix_bytes(&edited, &PbixMode::Repack).unwrap();
    assert_clean(&bytes);

    let reopened =
        open_bytes("Revenue Opportunities.pbix", bytes, &OpenOptions::default()).unwrap();
    assert_same_model(&reopened.document, &edited.document);
    let model = reopened.document.model.as_ref().unwrap();
    assert_eq!(
        model.tables[0].description.as_deref(),
        Some("Edited after opening")
    );
    let measure = model
        .tables
        .iter()
        .flat_map(|t| &t.measures)
        .find(|m| m.name == measure_name)
        .unwrap();
    assert_eq!(measure.format_string.as_deref(), Some("#,0.00"));
    // The stored data is carried over.
    assert_eq!(table_rows(&reopened), table_rows(&opened));
    // A thin PBIX does not carry the model, so it is written as before.
    pbix_bytes(&edited, &thin_mode()).unwrap();
}

/// The `DataModel` part of a PBIX document.
fn data_model_part(doc: &OpenedDocument) -> Vec<u8> {
    doc.container.read("DataModel").unwrap()
}

/// Every table's data in the `DataModel` of a PBIX document.
fn decoded(doc: &OpenedDocument) -> pbi_vertipaq::PbixData {
    let part = data_model_part(doc);
    pbi_vertipaq::open_pbix_data(&part, &pbi_vertipaq::DecodeLimits::default()).unwrap()
}

/// Rows per table in the `DataModel` of a PBIX document.
fn table_rows(doc: &OpenedDocument) -> BTreeMap<String, usize> {
    decoded(doc)
        .1
        .into_iter()
        .map(|(name, batch)| (name, batch.num_rows()))
        .collect()
}

/// The data of `doc` as [`TableValues`] by table.
fn values_of(doc: &OpenedDocument) -> BTreeMap<String, TableValues> {
    decoded(doc)
        .1
        .into_iter()
        .map(|(name, batch)| {
            let values = TableValues::from_batch(name.clone(), &batch).unwrap();
            (name, values)
        })
        .collect()
}

#[test]
fn structural_edits_repack_with_the_data_supplied() {
    let Some(opened) = sample("Revenue Opportunities.pbix") else {
        return;
    };
    let values = values_of(&opened);
    let mut current = opened.document.clone();
    let model = current.model.as_mut().unwrap();
    let related = |name: &str| {
        model
            .relationships
            .iter()
            .any(|r| r.from.table == name || r.to.table == name)
    };
    // A table without relationships is removed: the stored data of the others is enough.
    let removed = model
        .tables
        .iter()
        .position(|t| !related(&t.name) && values.contains_key(&t.name))
        .unwrap();
    let removed_name = model.tables.remove(removed).name;
    // A table whose query changed gets new data.
    let requeried = model
        .tables
        .iter_mut()
        .find(|t| {
            t.partitions
                .iter()
                .any(|p| matches!(p.source, PartitionSource::M { .. }))
        })
        .unwrap();
    for p in &mut requeried.partitions {
        if let PartitionSource::M { expression } = &mut p.source {
            expression.push_str("\n// edited");
        }
    }
    let requeried_name = requeried.name.clone();
    // The tables whose calculated values the edits may change are rechecked.
    let rechecked: Vec<String> = model
        .tables
        .iter()
        .filter(|t| {
            t.name != requeried_name
                && (t.kind() == TableKind::CalculatedTable
                    || t.columns.iter().any(|c| c.is_calculated()))
        })
        .map(|t| t.name.clone())
        .collect();
    let edited = edited_document(&opened, &current).unwrap();

    let mut needing = pbix_tables_needing_data(&edited, &PbixMode::Repack).unwrap();
    needing.sort();
    let mut expected_needing = rechecked;
    expected_needing.push(requeried_name.clone());
    expected_needing.sort();
    assert_eq!(needing, expected_needing);
    // Without data the edit is refused, with the changes listed.
    let err = pbix_bytes(&edited, &PbixMode::Repack).unwrap_err();
    assert!(
        matches!(&err, CoreError::Save(m) if m.contains("edited structurally") && m.contains(&requeried_name)),
        "{err}"
    );

    let table = |name: &str| -> Result<TableValues, CoreError> {
        values
            .get(name)
            .cloned()
            .ok_or_else(|| CoreError::Save(format!("no data for {name}")))
    };
    let data = ModelData {
        table: &table,
        now: Some(133_000_000_000_000_000),
    };
    let written = pbix_output_with_data(&edited, &PbixMode::Repack, Some(&data)).unwrap();
    // The stored calculated values match the data supplied: only the
    // requeried table is encoded again.
    assert_eq!(written.data_tables, vec![requeried_name.clone()]);
    let bytes = written.bytes;
    assert_clean(&bytes);
    let reopened =
        open_bytes("Revenue Opportunities.pbix", bytes, &OpenOptions::default()).unwrap();
    assert_same_model(&reopened.document, &edited.document);
    let mut expected = table_rows(&opened);
    expected.remove(&removed_name);
    assert_eq!(table_rows(&reopened), expected);
}
#[test]
fn sample_pbix_files_rebuild_from_scratch_with_their_data() {
    for file in [
        "Revenue Opportunities.pbix",
        "Corporate Spend.pbix",
        "Regional Sales Sample.pbix",
    ] {
        let Some(opened) = sample(file) else {
            continue;
        };
        let values = values_of(&opened);
        let table = |name: &str| -> Result<TableValues, CoreError> {
            values
                .get(name)
                .cloned()
                .ok_or_else(|| CoreError::Save(format!("no data for {name}")))
        };
        let data = ModelData {
            table: &table,
            now: Some(133_000_000_000_000_000),
        };
        let bytes = pbix_bytes_with_data(&opened, &PbixMode::Full, Some(&data))
            .unwrap_or_else(|e| panic!("{file}: {e}"));
        assert_clean(&bytes);
        // A fixed clock gives the same DataModel.
        let again = pbix_bytes_with_data(&opened, &PbixMode::Full, Some(&data)).unwrap();
        assert_eq!(
            entry_map(&bytes)["DataModel"],
            entry_map(&again)["DataModel"]
        );

        let reopened = open_bytes(file, bytes, &OpenOptions::default()).unwrap();
        assert_same_model(&reopened.document, &opened.document);
        let before = decoded(&opened).1;
        let after: BTreeMap<_, _> = decoded(&reopened).1.into_iter().collect();
        for (name, batch) in &before {
            let back = after
                .get(name)
                .unwrap_or_else(|| panic!("{file}: {name} missing"));
            assert_eq!(back.num_rows(), batch.num_rows(), "{file}: {name}");
            for field in batch.schema().fields() {
                let a = batch.column_by_name(field.name()).unwrap();
                let b = back
                    .column_by_name(field.name())
                    .unwrap_or_else(|| panic!("{file}: {name}[{}] missing", field.name()));
                assert_eq!(a.as_ref(), b.as_ref(), "{file}: {name}[{}]", field.name());
            }
        }
    }
}

#[test]
fn a_full_pbix_needs_data_and_a_model() {
    let err = pbix_bytes(&acme(), &PbixMode::Full).unwrap_err();
    assert!(
        matches!(&err, CoreError::Save(m) if m.contains("needs the model's data")),
        "{err}"
    );
    let failing = |name: &str| -> Result<TableValues, CoreError> {
        Err(CoreError::Save(format!("'{name}' is not loaded")))
    };
    let data = ModelData {
        table: &failing,
        now: None,
    };
    let err = pbix_bytes_with_data(&acme(), &PbixMode::Full, Some(&data)).unwrap_err();
    assert!(
        matches!(&err, CoreError::Save(m) if m.contains("is not loaded")),
        "{err}"
    );
}
