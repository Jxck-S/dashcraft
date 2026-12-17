//! In-place save of a PBIP project (`save_in_place`) over a copy of the
//! committed Acme Outfitters example.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use pbi_core::{
    ChangeKind, CoreError, FileChange, OpenOptions, OpenedDocument, ProjectFingerprint, open_path,
    save_as_project, save_in_place,
};
use pbi_model::{
    AddPage, AddVisual, AddVisualField, ChangeVisualType, Command, Condition, DeletePage,
    DeleteVisual, DiagramLayout, DiagramNode, Document, FieldExpr, Literal, Page, Position,
    RemoveVisualField, Rename, RenamePage, SourceFormat, Visual,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const MODEL: &str = "AcmeOutfitters.SemanticModel";
const ONLINE: &str = "Acme Outfitters - Online.Report";
const ORDERS_TMDL: &str = "AcmeOutfitters.SemanticModel/definition/tables/Orders.tmdl";
const TARGETS_TMDL: &str = "AcmeOutfitters.SemanticModel/definition/tables/Targets.tmdl";
/// A card of the Online report showing `'Web Sessions'[Sessions]`.
const SESSIONS_CARD: &str = "Acme Outfitters - Online.Report/definition/pages/a60af4d6244c3a6206a5/visuals/f251dbc74c2b67f5305d/visual.json";

fn example() -> PathBuf {
    std::env::var_os("DASHCRAFT_REFERENCE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference"))
        .join("examples/acme-outfitters")
}

/// A copy of the example project in a fresh folder under the target dir.
fn project() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::Builder::new()
        .prefix("pbi-core-save-")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .unwrap();
    let root = dir.path().join("acme");
    let source = example();
    for entry in walkdir::WalkDir::new(&source) {
        let entry = entry.unwrap();
        let rel = entry.path().strip_prefix(&source).unwrap();
        let to = root.join(rel);
        if entry.file_type().is_dir() {
            std::fs::create_dir_all(&to).unwrap();
        } else {
            std::fs::copy(entry.path(), &to).unwrap();
        }
    }
    (dir, root)
}

fn open(path: &Path) -> OpenedDocument {
    open_path(path, &OpenOptions::default()).unwrap()
}

/// Every project file (without `.pbi/`), by `/`-separated path.
fn files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    walkdir::WalkDir::new(root)
        .into_iter()
        .filter_entry(|e| e.file_name() != ".pbi")
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .map(|e| {
            let rel = e.path().strip_prefix(root).unwrap();
            let rel = rel.to_string_lossy().replace('\\', "/");
            (rel, std::fs::read(e.path()).unwrap())
        })
        .collect()
}

/// Paths whose bytes differ between two snapshots (added, removed or
/// modified).
fn changed(a: &BTreeMap<String, Vec<u8>>, b: &BTreeMap<String, Vec<u8>>) -> Vec<String> {
    let mut out: Vec<String> = a
        .iter()
        .filter(|(p, bytes)| b.get(*p) != Some(*bytes))
        .map(|(p, _)| p.clone())
        .chain(b.keys().filter(|p| !a.contains_key(*p)).cloned())
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Lines of `after` not in `before` (a cheap line diff).
fn new_lines(before: &[u8], after: &[u8]) -> Vec<String> {
    let before = String::from_utf8_lossy(before);
    let old: Vec<&str> = before.lines().collect();
    String::from_utf8_lossy(after)
        .lines()
        .filter(|l| !old.contains(l))
        .map(str::to_owned)
        .collect()
}

/// JSON of a value without `id` and `origin` keys.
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

fn edit_measure(doc: &mut Document, table: &str, measure: &str, expression: &str) {
    let m = doc
        .model
        .as_mut()
        .unwrap()
        .table_mut(table)
        .unwrap()
        .measure_mut(measure)
        .unwrap();
    expression.clone_into(&mut m.expression);
}

/// Applies a rename to the model names and every report reference, as the
/// session's rename does (without DAX).
fn rename(doc: &mut Document, rename: &Rename) {
    let model = doc.model.as_mut().unwrap();
    match rename {
        Rename::Table { old, new } => new.clone_into(&mut model.table_mut(old).unwrap().name),
        Rename::Measure { table, old, new } => new.clone_into(
            &mut model
                .table_mut(table)
                .unwrap()
                .measure_mut(old)
                .unwrap()
                .name,
        ),
        Rename::Column { .. } | Rename::MeasureTable { .. } => unreachable!("not used"),
        Rename::Hierarchy { table, old, new } => {
            let table = model.table_mut(table).unwrap();
            let h = table.hierarchies.iter_mut().find(|h| &h.name == old);
            new.clone_into(&mut h.unwrap().name);
        }
        Rename::Level {
            table,
            hierarchy,
            old,
            new,
        } => {
            let table = model.table_mut(table).unwrap();
            let h = table.hierarchies.iter_mut().find(|h| &h.name == hierarchy);
            let level = h.unwrap().levels.iter_mut().find(|l| &l.name == old);
            new.clone_into(&mut level.unwrap().name);
        }
    }
    for relationship in &mut model.relationships {
        rename.apply_to_relationship(relationship);
    }
    for report in &mut doc.reports {
        rename.apply_to_report_measures(&mut report.measures);
        rename.apply_to_filters(&mut report.filters);
        for page in &mut report.pages {
            rename.apply_to_filters(&mut page.filters);
            for visual in &mut page.visuals {
                rename.apply_to_visual(visual);
            }
        }
    }
}

#[test]
fn saving_an_unchanged_project_writes_nothing() {
    let (_dir, root) = project();
    let before = files(&root);
    let opened = open(&root);
    let mut fingerprint = ProjectFingerprint::scan(&opened).unwrap();
    assert!(fingerprint.len() > 50, "{}", fingerprint.len());
    let outcome = save_in_place(&opened, &mut fingerprint, &opened.document, false).unwrap();
    assert!(outcome.written.is_empty(), "{:?}", outcome.written);
    assert!(outcome.deleted.is_empty(), "{:?}", outcome.deleted);
    assert!(outcome.overwritten.is_empty());
    assert_eq!(changed(&before, &files(&root)), Vec::<String>::new());
}

#[test]
fn measure_edit_writes_only_its_lines_and_undo_restores_the_bytes() {
    let (_dir, root) = project();
    let original = files(&root);
    let opened = open(&root);
    let mut fingerprint = ProjectFingerprint::scan(&opened).unwrap();
    let mut edited = opened.document.clone();
    edit_measure(
        &mut edited,
        "Orders",
        "Total Cost",
        "SUM(Orders[Line Cost]) * 1",
    );

    let outcome = save_in_place(&opened, &mut fingerprint, &edited, false).unwrap();
    assert_eq!(outcome.written, [ORDERS_TMDL]);
    assert!(outcome.deleted.is_empty());
    let saved = files(&root);
    assert_eq!(changed(&original, &saved), [ORDERS_TMDL]);
    assert_eq!(
        new_lines(&original[ORDERS_TMDL], &saved[ORDERS_TMDL]),
        ["\tmeasure 'Total Cost' = SUM(Orders[Line Cost]) * 1"]
    );
    let reopened = open(&root);
    assert_eq!(
        reopened
            .document
            .model
            .as_ref()
            .unwrap()
            .measure("Orders", "Total Cost")
            .unwrap()
            .expression,
        "SUM(Orders[Line Cost]) * 1"
    );

    // Undo, then save again: the original bytes.
    let outcome = save_in_place(&outcome.saved, &mut fingerprint, &opened.document, false).unwrap();
    assert_eq!(outcome.written, [ORDERS_TMDL]);
    assert_eq!(changed(&original, &files(&root)), Vec::<String>::new());
}

#[test]
fn external_changes_are_conflicts_until_overwritten() {
    let (_dir, root) = project();
    let opened = open(&root);
    let mut fingerprint = ProjectFingerprint::scan(&opened).unwrap();
    let original = files(&root);

    // Another program edits one file and adds another.
    let targets = root.join(TARGETS_TMDL);
    let mut text = std::fs::read(&targets).unwrap();
    text.extend_from_slice(b"\n");
    std::fs::write(&targets, &text).unwrap();
    let notes = format!("{MODEL}/notes.txt");
    std::fs::write(root.join(&notes), "external").unwrap();

    let mut edited = opened.document.clone();
    edit_measure(
        &mut edited,
        "Orders",
        "Total Cost",
        "SUM(Orders[Line Cost]) * 2",
    );
    let err = save_in_place(&opened, &mut fingerprint, &edited, false).unwrap_err();
    let CoreError::Conflict { changes } = &err else {
        panic!("{err}");
    };
    let expected = vec![
        FileChange {
            path: TARGETS_TMDL.into(),
            change: ChangeKind::Modified,
        },
        FileChange {
            path: notes.clone(),
            change: ChangeKind::Added,
        },
    ];
    assert_eq!(*changes, expected);
    assert_eq!(err.to_string().split(' ').next(), Some("2"));
    // Nothing was written.
    assert_eq!(files(&root)[ORDERS_TMDL], original[ORDERS_TMDL]);

    // Overwrite: the edit is saved, the known file gets the document's
    // version back, the unknown file is kept.
    let outcome = save_in_place(&opened, &mut fingerprint, &edited, true).unwrap();
    assert_eq!(outcome.overwritten, expected);
    assert_eq!(outcome.written, [ORDERS_TMDL, TARGETS_TMDL]);
    let now = files(&root);
    assert_eq!(now[TARGETS_TMDL], original[TARGETS_TMDL]);
    assert_eq!(now[&notes], b"external");

    // The fingerprint follows the save: no conflict next time.
    let again = save_in_place(&outcome.saved, &mut fingerprint, &edited, false).unwrap();
    assert!(again.written.is_empty());
    assert!(again.overwritten.is_empty());

    // A deleted file is a conflict too.
    std::fs::remove_file(root.join(&notes)).unwrap();
    let err = save_in_place(&outcome.saved, &mut fingerprint, &edited, false).unwrap_err();
    assert!(
        matches!(&err, CoreError::Conflict { changes } if changes == &[FileChange { path: notes.clone(), change: ChangeKind::Removed }]),
        "{err:?}"
    );
}

#[test]
fn renames_move_the_table_file_and_follow_into_the_report() {
    let (_dir, root) = project();
    let original = files(&root);
    let opened = open(&root);
    let mut fingerprint = ProjectFingerprint::scan(&opened).unwrap();
    let mut edited = opened.document.clone();
    rename(
        &mut edited,
        &Rename::Measure {
            table: "Web Sessions".into(),
            old: "Sessions".into(),
            new: "Visits".into(),
        },
    );
    rename(
        &mut edited,
        &Rename::Table {
            old: "Web Sessions".into(),
            new: "Site Sessions".into(),
        },
    );

    let outcome = save_in_place(&opened, &mut fingerprint, &edited, false).unwrap();
    let old_file = format!("{MODEL}/definition/tables/Web Sessions.tmdl");
    let new_file = format!("{MODEL}/definition/tables/Site Sessions.tmdl");
    assert_eq!(outcome.deleted, std::slice::from_ref(&old_file));
    assert!(outcome.written.contains(&new_file), "{:?}", outcome.written);
    let saved = files(&root);
    assert!(!saved.contains_key(&old_file));
    let model_tmdl =
        String::from_utf8(saved[&format!("{MODEL}/definition/model.tmdl")].clone()).unwrap();
    assert!(
        model_tmdl.contains("ref table 'Site Sessions'\n")
            && !model_tmdl.contains("ref table 'Web Sessions'"),
        "{model_tmdl}"
    );

    // Only the model and the visuals using the table changed; every
    // visual of the table did.
    let using: Vec<String> = original
        .iter()
        .filter(|(p, b)| {
            p.starts_with(ONLINE)
                && p.ends_with(".json")
                && String::from_utf8_lossy(b).contains("\"Entity\": \"Web Sessions\"")
        })
        .map(|(p, _)| p.clone())
        .collect();
    assert!(
        using.contains(&format!("{ONLINE}/definition/report.json")),
        "{using:?}"
    );
    assert!(using.len() >= 4, "{using:?}");
    let report_changes: Vec<String> = changed(&original, &saved)
        .into_iter()
        .filter(|p| !p.starts_with(MODEL))
        .collect();
    assert_eq!(report_changes, using);
    let card = String::from_utf8(saved[SESSIONS_CARD].clone()).unwrap();
    assert!(card.contains("\"Entity\": \"Site Sessions\""), "{card}");
    assert!(card.contains("\"Property\": \"Visits\""), "{card}");
    assert!(
        card.contains("\"queryRef\": \"Site Sessions.Visits\""),
        "{card}"
    );
    assert!(card.contains("\"nativeQueryRef\": \"Visits\""), "{card}");
    assert!(!card.contains("Web Sessions"), "{card}");

    // Re-opened, the project reads as the edited document.
    let reopened = open(&root);
    let model = reopened.document.model.as_ref().unwrap();
    assert!(model.table("Web Sessions").is_none());
    assert!(model.measure("Site Sessions", "Visits").is_some());
    assert_eq!(
        normalized(&reopened.document.reports),
        normalized(&edited.reports)
    );

    // Renaming back restores the original files.
    let outcome = save_in_place(&outcome.saved, &mut fingerprint, &opened.document, false).unwrap();
    assert_eq!(outcome.deleted, [new_file]);
    assert_eq!(changed(&original, &files(&root)), Vec::<String>::new());
}

#[test]
fn hierarchy_and_level_renames_follow_into_the_report() {
    const MATRIX: &str = "Acme Outfitters - Overview.Report/definition/pages/59126dbf5023ae95f4dc/visuals/919615d40ce0dca8a7ba/visual.json";
    const PRODUCTS_TMDL: &str = "AcmeOutfitters.SemanticModel/definition/tables/Products.tmdl";
    let (_dir, root) = project();
    let original = files(&root);
    let opened = open(&root);
    let mut fingerprint = ProjectFingerprint::scan(&opened).unwrap();
    let mut edited = opened.document.clone();
    rename(
        &mut edited,
        &Rename::Level {
            table: "Products".into(),
            hierarchy: "Product Hierarchy".into(),
            old: "Category".into(),
            new: "Group".into(),
        },
    );
    rename(
        &mut edited,
        &Rename::Hierarchy {
            table: "Products".into(),
            old: "Product Hierarchy".into(),
            new: "Catalog".into(),
        },
    );

    let outcome = save_in_place(&opened, &mut fingerprint, &edited, false).unwrap();
    let saved = files(&root);
    let matrix = String::from_utf8(saved[MATRIX].clone()).unwrap();
    assert!(matrix.contains("\"Hierarchy\": \"Catalog\""), "{matrix}");
    assert!(matrix.contains("\"Level\": \"Group\""), "{matrix}");
    assert!(
        matrix.contains("\"queryRef\": \"Products.Catalog.Group\""),
        "{matrix}"
    );
    assert!(matrix.contains("\"nativeQueryRef\": \"Group\""), "{matrix}");
    assert!(!matrix.contains("Product Hierarchy"), "{matrix}");
    let products = String::from_utf8(saved[PRODUCTS_TMDL].clone()).unwrap();
    assert!(products.contains("hierarchy Catalog"), "{products}");
    assert!(products.contains("level Group"), "{products}");

    let reopened = open(&root);
    let table = reopened
        .document
        .model
        .as_ref()
        .unwrap()
        .table("Products")
        .unwrap();
    assert!(
        table
            .hierarchies
            .iter()
            .any(|h| h.name == "Catalog" && h.levels.first().is_some_and(|l| l.name == "Group"))
    );
    assert_eq!(
        normalized(&reopened.document.reports),
        normalized(&edited.reports)
    );

    // Renaming back restores the original files.
    save_in_place(&outcome.saved, &mut fingerprint, &opened.document, false).unwrap();
    assert_eq!(changed(&original, &files(&root)), Vec::<String>::new());
}

#[test]
fn renamed_then_deleted_objects_keep_their_new_names_in_the_report() {
    // A rename rewrites the report and a delete leaves it pointing at the
    // new name, as in Power BI Desktop: the save writes those references.
    for delete_table in [false, true] {
        let (_dir, root) = project();
        let opened = open(&root);
        let mut fingerprint = ProjectFingerprint::scan(&opened).unwrap();
        let mut edited = opened.document.clone();
        rename(
            &mut edited,
            &Rename::Measure {
                table: "Web Sessions".into(),
                old: "Sessions".into(),
                new: "Visits".into(),
            },
        );
        let entity = if delete_table {
            rename(
                &mut edited,
                &Rename::Table {
                    old: "Web Sessions".into(),
                    new: "Site Sessions".into(),
                },
            );
            let model = edited.model.as_mut().unwrap();
            model.tables.retain(|t| t.name != "Site Sessions");
            "Site Sessions"
        } else {
            let model = edited.model.as_mut().unwrap();
            let table = model.table_mut("Web Sessions").unwrap();
            table.measures.retain(|m| m.name != "Visits");
            "Web Sessions"
        };

        save_in_place(&opened, &mut fingerprint, &edited, false).unwrap();
        let card = std::fs::read_to_string(root.join(SESSIONS_CARD)).unwrap();
        assert!(
            card.contains(&format!("\"Entity\": \"{entity}\"")),
            "{card}"
        );
        assert!(card.contains("\"Property\": \"Visits\""), "{card}");
        assert!(
            card.contains(&format!("\"queryRef\": \"{entity}.Visits\"")),
            "{card}"
        );
        let reopened = open(&root);
        let model = reopened.document.model.as_ref().unwrap();
        assert!(model.measure(entity, "Visits").is_none());
        assert_eq!(model.table("Web Sessions").is_none(), delete_table);
        assert_eq!(
            normalized(&reopened.document.reports),
            normalized(&edited.reports)
        );
    }
}

#[test]
fn renames_follow_into_report_level_measures() {
    let (_dir, root) = project();
    let ext_path = format!("{ONLINE}/definition/reportExtensions.json");
    let ext = serde_json::json!({
        "$schema": "https://developer.microsoft.com/json-schemas/fabric/item/report/definition/reportExtension/1.0.0/schema.json",
        "name": "extension",
        "entities": [
            {
                "name": "Web Sessions",
                "measures": [{
                    "name": "Double Sessions",
                    "dataType": "Integer",
                    "expression": "[Sessions] * 2",
                    "dataCategory": "Uncategorized",
                    "references": {"measures": [{"entity": "Web Sessions", "name": "Sessions"}]}
                }]
            },
            {
                "name": "Orders",
                "measures": [{
                    "name": "Sessions per Order",
                    "dataType": "Double",
                    "expression": "DIVIDE([Double Sessions], COUNTROWS(Orders))",
                    "references": {"measures": [
                        {"schema": "extension", "entity": "Web Sessions", "name": "Double Sessions"}
                    ]}
                }]
            }
        ]
    });
    let ext_bytes = serde_json::to_vec_pretty(&ext).unwrap();
    std::fs::write(root.join(&ext_path), &ext_bytes).unwrap();
    let original = files(&root);
    let opened = open(&root);
    let mut fingerprint = ProjectFingerprint::scan(&opened).unwrap();
    let online = opened
        .document
        .reports
        .iter()
        .position(|r| r.measure("Double Sessions").is_some())
        .unwrap();
    assert_eq!(opened.document.reports[online].measures.len(), 2);
    let outcome = save_in_place(&opened, &mut fingerprint, &opened.document, false).unwrap();
    assert!(outcome.written.is_empty(), "{:?}", outcome.written);

    let mut edited = opened.document.clone();
    rename(
        &mut edited,
        &Rename::Measure {
            table: "Web Sessions".into(),
            old: "Sessions".into(),
            new: "Visits".into(),
        },
    );
    rename(
        &mut edited,
        &Rename::Table {
            old: "Web Sessions".into(),
            new: "Site Sessions".into(),
        },
    );
    // The DAX, as the session's rename rewrites it.
    "[Visits] * 2".clone_into(&mut edited.reports[online].measures[0].expression);
    let outcome = save_in_place(&outcome.saved, &mut fingerprint, &edited, false).unwrap();
    assert!(outcome.written.contains(&ext_path), "{:?}", outcome.written);
    let saved = files(&root);
    let mut expected = ext.clone();
    expected["entities"][0]["name"] = "Site Sessions".into();
    let first = &mut expected["entities"][0]["measures"][0];
    first["expression"] = "[Visits] * 2".into();
    first["references"]["measures"][0] =
        serde_json::json!({"entity": "Site Sessions", "name": "Visits"});
    expected["entities"][1]["measures"][0]["references"]["measures"][0]["entity"] =
        "Site Sessions".into();
    assert_eq!(
        String::from_utf8(saved[&ext_path].clone()).unwrap(),
        String::from_utf8(serde_json::to_vec_pretty(&expected).unwrap()).unwrap()
    );
    let reopened = open(&root);
    assert_eq!(
        normalized(&reopened.document.reports),
        normalized(&edited.reports)
    );

    // Undo: the original bytes.
    let outcome = save_in_place(&outcome.saved, &mut fingerprint, &opened.document, false).unwrap();
    assert!(outcome.written.contains(&ext_path), "{:?}", outcome.written);
    assert_eq!(changed(&original, &files(&root)), Vec::<String>::new());

    // Other changes to them cannot be written yet: refused, not dropped.
    let mut edited = opened.document.clone();
    edited.reports[online].measures[1].hidden = true;
    let err = save_in_place(&outcome.saved, &mut fingerprint, &edited, false).unwrap_err();
    assert!(
        err.to_string()
            .contains("the report-level measures of report"),
        "{err}"
    );
    assert_eq!(changed(&original, &files(&root)), Vec::<String>::new());
}

#[test]
fn case_only_table_rename_renames_the_file() {
    let (_dir, root) = project();
    let opened = open(&root);
    let mut fingerprint = ProjectFingerprint::scan(&opened).unwrap();
    let mut edited = opened.document.clone();
    rename(
        &mut edited,
        &Rename::Table {
            old: "Web Sessions".into(),
            new: "web sessions".into(),
        },
    );
    save_in_place(&opened, &mut fingerprint, &edited, false).unwrap();
    let tables: Vec<String> = std::fs::read_dir(root.join(MODEL).join("definition/tables"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.to_lowercase().contains("sessions"))
        .collect();
    assert_eq!(tables, ["web sessions.tmdl"]);
    let reopened = open(&root);
    let model = reopened.document.model.as_ref().unwrap();
    assert!(model.tables.iter().any(|t| t.name == "web sessions"));
    let card = std::fs::read_to_string(root.join(SESSIONS_CARD)).unwrap();
    assert!(card.contains("\"Entity\": \"web sessions\""), "{card}");
}

#[test]
fn moving_a_visual_patches_only_its_position() {
    let (_dir, root) = project();
    let original = files(&root);
    let opened = open(&root);
    let mut fingerprint = ProjectFingerprint::scan(&opened).unwrap();
    let mut edited = opened.document.clone();
    let visual = edited
        .reports
        .iter_mut()
        .flat_map(|r| &mut r.pages)
        .flat_map(|p| &mut p.visuals)
        .find(|v| v.name == "f251dbc74c2b67f5305d")
        .unwrap();
    visual.position.x = 300.5;
    visual.position.width = 260.0;

    let outcome = save_in_place(&opened, &mut fingerprint, &edited, false).unwrap();
    assert_eq!(outcome.written, [SESSIONS_CARD]);
    let saved = files(&root);
    assert_eq!(changed(&original, &saved), [SESSIONS_CARD]);
    assert_eq!(
        new_lines(&original[SESSIONS_CARD], &saved[SESSIONS_CARD]),
        ["    \"x\": 300.5,", "    \"width\": 260,"]
    );
    let reopened = open(&root);
    assert_eq!(
        normalized(&reopened.document.reports),
        normalized(&edited.reports)
    );
}

#[test]
fn model_view_layouts_are_created_edited_in_place_and_removed_on_undo() {
    const LAYOUT: &str = "AcmeOutfitters.SemanticModel/diagramLayout.json";
    let (_dir, root) = project();
    let original = files(&root);
    let opened = open(&root);
    assert!(opened.document.diagram_layout.is_none());
    let mut fingerprint = ProjectFingerprint::scan(&opened).unwrap();

    // A new layout file, in Power BI Desktop's style.
    let mut edited = opened.document.clone();
    let orders = edited.model.as_ref().unwrap().table("Orders").unwrap();
    let mut layout = DiagramLayout::new();
    layout.diagrams_mut()[0]
        .nodes_mut()
        .push(DiagramNode::new(orders, 10.0, 20.5));
    edited.diagram_layout = Some(layout.clone());
    let outcome = save_in_place(&opened, &mut fingerprint, &edited, false).unwrap();
    assert_eq!(outcome.written, [LAYOUT]);
    let saved = files(&root);
    assert_eq!(changed(&original, &saved), [LAYOUT]);
    let text = String::from_utf8(saved[LAYOUT].clone()).unwrap();
    assert!(text.starts_with("{\r\n  \"version\": \"1.1.0\",\r\n  \"diagrams\": [\r\n"));
    assert!(text.contains("\"nodeIndex\": \"Orders\",\r\n"), "{text}");
    assert!(
        text.ends_with("\"defaultDiagram\": \"All tables\"\r\n}"),
        "{text}"
    );
    let reopened = open(&root);
    assert_eq!(reopened.document.diagram_layout.as_ref(), Some(&layout));
    let mut again = ProjectFingerprint::scan(&reopened).unwrap();
    let outcome2 = save_in_place(&reopened, &mut again, &reopened.document, false).unwrap();
    assert!(outcome2.written.is_empty(), "{:?}", outcome2.written);

    // Undo: the file the edit created is removed again.
    let outcome = save_in_place(&outcome.saved, &mut fingerprint, &opened.document, false).unwrap();
    assert_eq!(outcome.deleted, [LAYOUT]);
    assert_eq!(changed(&original, &files(&root)), Vec::<String>::new());
}

#[test]
fn moving_a_table_card_rewrites_only_its_location() {
    const LAYOUT: &str = "AcmeOutfitters.SemanticModel/diagramLayout.json";
    // Synthetic layout in the shape Power BI Desktop writes, with LF line
    // breaks, a final line break and a property DashCraft does not model.
    let source = concat!(
        "{\n  \"version\": \"1.1.0\",\n  \"diagrams\": [\n    {\n      \"ordinal\": 0,\n",
        "      \"scrollPosition\": {\n        \"x\": 0,\n        \"y\": 0\n      },\n",
        "      \"nodes\": [\n        {\n          \"location\": {\n",
        "            \"x\": 751.67378180665571,\n            \"y\": 0\n          },\n",
        "          \"nodeIndex\": \"Orders\",\n          \"size\": {\n",
        "            \"height\": 300,\n            \"width\": 234\n          },\n",
        "          \"zIndex\": 0,\n          \"future\": 1.50\n        },\n",
        "        {\n          \"location\": {\n            \"x\": 1050.5,\n            \"y\": 0\n          },\n",
        "          \"nodeIndex\": \"Stores\",\n          \"size\": {\n",
        "            \"height\": 200,\n            \"width\": 234\n          },\n",
        "          \"zIndex\": 0\n        }\n      ],\n",
        "      \"name\": \"All tables\",\n      \"zoomValue\": 72.888888888888886,\n",
        "      \"pinKeyFieldsToTop\": false,\n      \"showExtraHeaderInfo\": false,\n",
        "      \"hideKeyFieldsWhenCollapsed\": false,\n      \"tablesLocked\": false\n    }\n  ],\n",
        "  \"selectedDiagram\": \"All tables\",\n  \"defaultDiagram\": \"All tables\"\n}\n"
    );
    let (_dir, root) = project();
    std::fs::write(root.join(LAYOUT), source).unwrap();
    let original = files(&root);
    let opened = open(&root);
    let mut fingerprint = ProjectFingerprint::scan(&opened).unwrap();
    let outcome = save_in_place(&opened, &mut fingerprint, &opened.document, false).unwrap();
    assert!(outcome.written.is_empty(), "{:?}", outcome.written);

    let mut edited = opened.document.clone();
    let layout = edited.diagram_layout.as_mut().unwrap();
    layout.diagrams_mut()[0].nodes_mut()[0].set_location(751.673_781_806_655_7, 96.0);
    let outcome = save_in_place(&opened, &mut fingerprint, &edited, false).unwrap();
    assert_eq!(outcome.written, [LAYOUT]);
    let saved = files(&root);
    assert_eq!(changed(&original, &saved), [LAYOUT]);
    assert_eq!(
        String::from_utf8(saved[LAYOUT].clone()).unwrap(),
        source.replacen(
            "\"y\": 0\n          },\n          \"nodeIndex\": \"Orders\"",
            "\"y\": 96\n          },\n          \"nodeIndex\": \"Orders\"",
            1
        )
    );
    assert_eq!(open(&root).document.diagram_layout, edited.diagram_layout);
}

#[test]
fn slicer_state_and_filter_definitions_are_written() {
    let (_dir, root) = project();
    let original = files(&root);
    let opened = open(&root);
    let mut fingerprint = ProjectFingerprint::scan(&opened).unwrap();
    let mut edited = opened.document.clone();
    let slicer = edited
        .reports
        .iter_mut()
        .flat_map(|r| &mut r.pages)
        .flat_map(|p| &mut p.visuals)
        .find(|v| v.visual_type == "slicer")
        .unwrap();
    let mut objects = match &slicer.objects {
        Value::Object(m) => m.clone(),
        _ => serde_json::Map::new(),
    };
    objects.insert("dashcraftTest".into(), json!([{"properties": {}}]));
    slicer.objects = Value::Object(objects);
    let slicer_name = slicer.name.clone();
    let filter = edited
        .reports
        .iter_mut()
        .flat_map(|r| &mut r.pages)
        .flat_map(|p| &mut p.filters)
        .find(|f| matches!(f.field, Some(FieldExpr::Column { .. })))
        .expect("a page filter on a column");
    let Some(FieldExpr::Column { entity, property }) = filter.field.clone() else {
        unreachable!()
    };
    let definition = json!({
        "Version": 2,
        "From": [{"Name": "t", "Entity": entity, "Type": 0}],
        "Where": [{"Condition": {"In": {
            "Expressions": [{"Column": {"Expression": {"SourceRef": {"Source": "t"}}, "Property": property}}],
            "Values": [[{"Literal": {"Value": "'Persisted'"}}]]
        }}}]
    });
    filter.condition = Some(Condition::In {
        exprs: vec![FieldExpr::column(entity, property)],
        values: vec![vec![Literal::text("Persisted")]],
    });
    filter.raw["filter"] = definition;

    let outcome = save_in_place(&opened, &mut fingerprint, &edited, false).unwrap();
    let mut written = outcome.written.clone();
    written.sort();
    assert_eq!(written.len(), 2, "{written:?}");
    assert!(
        written.iter().any(|p| p.ends_with("/page.json")),
        "{written:?}"
    );
    assert!(
        written
            .iter()
            .any(|p| p.contains(&format!("/visuals/{slicer_name}/"))),
        "{written:?}"
    );
    assert_eq!(changed(&original, &files(&root)), written);
    let reopened = open(&root);
    assert_eq!(
        normalized(&reopened.document.reports),
        normalized(&edited.reports)
    );
}

#[test]
fn report_changes_it_cannot_write_are_refused() {
    let (_dir, root) = project();
    let original = files(&root);
    let opened = open(&root);
    let mut fingerprint = ProjectFingerprint::scan(&opened).unwrap();
    let mut edited = opened.document.clone();
    edit_measure(&mut edited, "Orders", "Total Cost", "0");
    let report = edited
        .reports
        .iter_mut()
        .find(|r| r.name.contains("Online"))
        .unwrap();
    report.pages[0].width = 999.0;
    let err = save_in_place(&opened, &mut fingerprint, &edited, false).unwrap_err();
    assert!(
        matches!(&err, CoreError::Save(m) if m.contains("cannot write yet")),
        "{err}"
    );
    assert_eq!(changed(&original, &files(&root)), Vec::<String>::new());
    assert!(root.join(ONLINE).is_dir());
}

#[test]
fn only_pbip_projects_save_in_place() {
    let (_dir, root) = project();
    let model_only = open(&root.join(MODEL));
    let err = ProjectFingerprint::scan(&model_only).unwrap_err();
    assert!(
        matches!(&err, CoreError::Save(m) if m.contains("PBIP")),
        "{err}"
    );
    let mut fingerprint = ProjectFingerprint::default();
    let err =
        save_in_place(&model_only, &mut fingerprint, &model_only.document, false).unwrap_err();
    assert!(matches!(&err, CoreError::Save(_)), "{err}");
}

#[test]
fn save_as_writes_the_edited_project_and_later_saves_go_there() {
    let (dir, root) = project();
    let original = files(&root);
    let opened = open(&root);
    let mut edited = opened.document.clone();
    edit_measure(
        &mut edited,
        "Orders",
        "Total Cost",
        "SUMX(Orders, Orders[Line Cost])",
    );
    rename(
        &mut edited,
        &Rename::Table {
            old: "Web Sessions".into(),
            new: "Site Sessions".into(),
        },
    );
    let visual = edited
        .reports
        .iter_mut()
        .flat_map(|r| &mut r.pages)
        .flat_map(|p| &mut p.visuals)
        .find(|v| v.name == "f251dbc74c2b67f5305d")
        .unwrap();
    visual.position.x = 300.5;

    let out = dir.path().join("saved-as");
    let outcome = save_as_project(&opened, &edited, &out, false, &OpenOptions::default()).unwrap();
    assert_eq!(outcome.pbip_file, "AcmeOutfitters.pbip");
    let written = files(&out);
    let mut listed = outcome.written.clone();
    listed.sort();
    assert_eq!(listed, written.keys().cloned().collect::<Vec<_>>());
    assert_eq!(
        outcome.bytes,
        written.values().map(|b| b.len() as u64).sum::<u64>()
    );
    // The source project is untouched; the new one holds the edits.
    assert_eq!(changed(&original, &files(&root)), Vec::<String>::new());
    let card = String::from_utf8(written[SESSIONS_CARD].clone()).unwrap();
    assert!(card.contains("\"Entity\": \"Site Sessions\""), "{card}");
    assert!(card.contains("\"x\": 300.5"), "{card}");
    let reopened = open(&out.join("AcmeOutfitters.pbip"));
    assert_eq!(
        normalized(&reopened.document.model),
        normalized(&edited.model)
    );
    assert_eq!(
        normalized(&reopened.document.reports),
        normalized(&edited.reports)
    );

    // The new baseline carries the document itself (ids included) with the
    // new project as its source.
    let saved = &outcome.saved;
    assert_eq!(saved.document.model, edited.model);
    assert_eq!(saved.document.reports, edited.reports);
    assert_eq!(saved.document.source.format, SourceFormat::Pbip);
    assert_eq!(
        saved.container.root_dir().map(Path::to_path_buf),
        Some(std::fs::canonicalize(&out).unwrap())
    );

    // A no-op save of the new project writes nothing; the next edit writes
    // only its file, there.
    let mut fingerprint = outcome.fingerprint;
    let noop = save_in_place(saved, &mut fingerprint, &saved.document, false).unwrap();
    assert!(noop.written.is_empty(), "{:?}", noop.written);
    assert!(noop.deleted.is_empty(), "{:?}", noop.deleted);
    let mut next = saved.document.clone();
    edit_measure(&mut next, "Orders", "Total Cost", "0");
    let again = save_in_place(saved, &mut fingerprint, &next, false).unwrap();
    assert_eq!(again.written, [ORDERS_TMDL]);
    assert_eq!(changed(&original, &files(&root)), Vec::<String>::new());

    // A non-empty folder needs overwrite.
    let err = save_as_project(&opened, &edited, &out, false, &OpenOptions::default()).unwrap_err();
    assert!(
        matches!(&err, CoreError::Save(m) if m.contains("not empty")),
        "{err}"
    );
    save_as_project(&opened, &edited, &out, true, &OpenOptions::default()).unwrap();
}

/// The committed Microsoft samples (three PBIX, one PBIT).
fn microsoft_samples() -> Vec<PathBuf> {
    let dir = example().join("../../samples/microsoft");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("SKIP: {} missing", dir.display());
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = entries
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("pbix") || e.eq_ignore_ascii_case("pbit"))
        })
        .collect();
    out.sort();
    out
}

/// The model's structure: tables with their columns, measures and
/// partitions, relationships and roles (extras keep a format-specific
/// shape, so they are left out).
fn structure(model: Option<&pbi_model::Model>) -> Value {
    let Some(model) = model else {
        return Value::Null;
    };
    let tables: Vec<Value> = model
        .tables
        .iter()
        .map(|t| {
            serde_json::json!({
                "name": t.name,
                "columns": t.columns.iter().map(|c| (c.name.clone(), normalized(&c.kind))).collect::<Vec<_>>(),
                "measures": t.measures.iter().map(|m| (m.name.clone(), m.expression.clone())).collect::<Vec<_>>(),
                "partitions": t.partitions.len(),
            })
        })
        .collect();
    serde_json::json!({
        "tables": tables,
        "relationships": model.relationships.iter().map(|r| normalized(&(&r.from, &r.to, r.is_active))).collect::<Vec<_>>(),
        "roles": model.roles.iter().map(|r| r.name.clone()).collect::<Vec<_>>(),
    })
}

#[test]
fn samples_save_as_pbip_with_an_equal_structure() {
    let samples = microsoft_samples();
    let dir = tempfile::Builder::new()
        .prefix("pbi-core-save-as-")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .unwrap();
    for (i, sample) in samples.iter().enumerate() {
        let name = sample.display().to_string();
        let opened = open(sample);
        let out = dir.path().join(format!("s{i}"));
        let outcome = save_as_project(
            &opened,
            &opened.document,
            &out,
            false,
            &OpenOptions::default(),
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        let reopened = open(&out.join(&outcome.pbip_file));
        assert_eq!(
            reopened.document.source.format,
            SourceFormat::Pbip,
            "{name}"
        );
        assert_eq!(
            structure(reopened.document.model.as_ref()),
            structure(opened.document.model.as_ref()),
            "{name}"
        );
        assert_eq!(
            reopened.document.reports.len(),
            opened.document.reports.len(),
            "{name}"
        );
        for (a, b) in reopened
            .document
            .reports
            .iter()
            .zip(&opened.document.reports)
        {
            assert_eq!(normalized(&a.pages), normalized(&b.pages), "{name}");
            assert_eq!(normalized(&a.filters), normalized(&b.filters), "{name}");
            assert_eq!(normalized(&a.theme), normalized(&b.theme), "{name}");
        }
        // Saving the new project without edits writes nothing.
        let saved = &outcome.saved;
        let mut fingerprint = outcome.fingerprint;
        let before = files(&out);
        let noop = save_in_place(saved, &mut fingerprint, &saved.document, false)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(noop.written.is_empty(), "{name}: {:?}", noop.written);
        assert_eq!(
            changed(&before, &files(&out)),
            Vec::<String>::new(),
            "{name}"
        );
    }
    if example().join("../../samples/microsoft").is_dir() {
        assert_eq!(samples.len(), 4);
    }
}

#[test]
fn legacy_layout_report_changes_are_refused() {
    let Some(pbix) = microsoft_samples()
        .into_iter()
        .find(|p| p.to_string_lossy().contains("Regional Sales"))
    else {
        return;
    };
    let opened = open(&pbix);
    let mut edited = opened.document.clone();
    let visual = edited
        .reports
        .iter_mut()
        .flat_map(|r| &mut r.pages)
        .flat_map(|p| &mut p.visuals)
        .next()
        .unwrap();
    visual.position.x += 10.0;
    let dir = tempfile::Builder::new()
        .prefix("pbi-core-save-as-")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .unwrap();
    let out = dir.path().join("legacy");
    let err = save_as_project(&opened, &edited, &out, false, &OpenOptions::default()).unwrap_err();
    assert!(
        matches!(&err, CoreError::Save(m) if m.contains("legacy layout")),
        "{err}"
    );
    assert!(!out.exists());
}

#[test]
fn edited_objects_keep_file_names_that_differ_from_the_escaping() {
    let (_dir, root) = project();
    let tables = root.join(MODEL).join("definition/tables");
    for (file, name) in [(".Notes.tmdl", ".Notes"), (" Lead.tmdl", " Lead")] {
        std::fs::write(
            tables.join(file),
            format!(
                "table '{name}'\n\n\tcolumn Item\n\t\tdataType: string\n\t\tsourceColumn: Item\n"
            ),
        )
        .unwrap();
    }
    let opened = open(&root);
    let mut fingerprint = ProjectFingerprint::scan(&opened).unwrap();
    let mut edited = opened.document.clone();
    for t in &mut edited.model.as_mut().unwrap().tables {
        if t.name == ".Notes" || t.name == " Lead" {
            t.description = Some("Edited".into());
        }
    }
    let outcome = save_in_place(&opened, &mut fingerprint, &edited, false).unwrap();
    let mut written = outcome.written.clone();
    written.sort();
    assert_eq!(
        written,
        [
            format!("{MODEL}/definition/tables/ Lead.tmdl"),
            format!("{MODEL}/definition/tables/.Notes.tmdl"),
        ]
    );
    assert!(outcome.deleted.is_empty(), "{:?}", outcome.deleted);
    let reopened = open(&root);
    let model = reopened.document.model.as_ref().unwrap();
    for name in [".Notes", " Lead"] {
        let found: Vec<_> = model.tables.iter().filter(|t| t.name == name).collect();
        assert_eq!(found.len(), 1, "{name}");
        assert_eq!(found[0].description.as_deref(), Some("Edited"));
    }
}

#[test]
fn save_handles_reserved_leading_dot_and_overlong_names() {
    let (_dir, root) = project();
    let mut baseline = open(&root.join("AcmeOutfitters.pbip"));
    let mut fp = ProjectFingerprint::scan(&baseline).unwrap();

    // Rename existing tables via `rename(...)` and add reserved/leading-dot/overlong tables.
    let mut edited = baseline.document.clone();
    let long_name = "Sales_Metric_Long_".repeat(14);
    let long_b = format!("{long_name}beta");
    let first_name = edited.model.as_ref().unwrap().tables[0].name.clone();
    let second_name = edited.model.as_ref().unwrap().tables[1].name.clone();
    rename(
        &mut edited,
        &Rename::Table {
            old: first_name,
            new: "CON".into(),
        },
    );
    rename(
        &mut edited,
        &Rename::Table {
            old: second_name,
            new: "..".into(),
        },
    );
    {
        let model = edited.model.as_mut().unwrap();
        for extra_name in ["_CON", "LPT²", long_name.as_str(), long_b.as_str()] {
            let mut extra = pbi_model::Table::new(extra_name);
            extra
                .columns
                .push(pbi_model::Column::data("Value", pbi_model::DataType::Int64));
            model.tables.push(extra);
        }
    }

    let outcome = save_in_place(&baseline, &mut fp, &edited, false).unwrap();
    let model_dir = root.join(MODEL).join("definition/tables");
    assert!(
        model_dir.join("%43ON.tmdl").is_file(),
        "reserved table CON must write %43ON.tmdl"
    );
    assert!(
        model_dir.join("_CON.tmdl").is_file(),
        "table _CON keeps its own name"
    );
    assert!(
        model_dir.join("%4CPT².tmdl").is_file(),
        "reserved table LPT² must escape"
    );
    assert!(
        model_dir.join("%2E%2E.tmdl").is_file(),
        "table '..' must escape leading dot"
    );
    for entry in std::fs::read_dir(&model_dir).unwrap() {
        let name = entry.unwrap().file_name();
        let s = name.to_string_lossy();
        assert!(s.len() <= 200, "file component too long: {s}");
        assert!(!s.starts_with('.'), "unexpected leading dot file: {s}");
    }

    let reopened = open(&root.join("AcmeOutfitters.pbip"));
    let table_names: Vec<&str> = reopened
        .document
        .model
        .as_ref()
        .unwrap()
        .tables
        .iter()
        .map(|t| t.name.as_str())
        .collect();
    assert!(table_names.contains(&"CON"));
    assert!(table_names.contains(&"_CON"));
    assert!(table_names.contains(&"LPT²"));
    assert!(table_names.contains(&".."));
    assert!(table_names.contains(&long_name.as_str()));
    assert!(table_names.contains(&long_b.as_str()));

    // No-op re-save stays clean and preserves `_CON.tmdl`.
    baseline = outcome.saved;
    let noop = save_in_place(&baseline, &mut fp, &baseline.document, false).unwrap();
    assert!(noop.written.is_empty());

    // `save_as_project` also escapes reserved report/project folder names like `CON`.
    let out_dir = tempfile::Builder::new()
        .prefix("pbi-core-reserved-saveas-")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .unwrap();
    let mut reserved_doc = baseline.document.clone();
    reserved_doc.source = pbi_model::SourceInfo {
        format: SourceFormat::Bim,
        path: "CON.bim".into(),
        entries: Vec::new(),
    };
    if let Some(r) = reserved_doc.reports.first_mut() {
        r.name = "LPT²".into();
    }
    let save_as_out = out_dir.path().join("proj");
    let mut synthetic_opened = baseline.clone();
    synthetic_opened.document = reserved_doc.clone();
    synthetic_opened.detection.parts.pbip_file = None;
    synthetic_opened.model_source = None;
    let as_res = save_as_project(
        &synthetic_opened,
        &reserved_doc,
        &save_as_out,
        false,
        &OpenOptions::default(),
    )
    .unwrap();
    assert!(
        as_res.pbip_file.starts_with('_'),
        "reserved project name should escape: {}",
        as_res.pbip_file
    );
    let reopened_as = open(&save_as_out.join(&as_res.pbip_file));
    assert!(reopened_as.document.model.is_some());
}

#[test]
fn report_authoring_edits_save_in_place_and_reopen() {
    let (_dir, root) = project();
    let opened = open(&root);
    let mut fingerprint = ProjectFingerprint::scan(&opened).unwrap();
    let mut edited = opened.document.clone();
    let online_idx = edited
        .reports
        .iter()
        .position(|r| r.name.contains("Online"))
        .unwrap();
    let report_id = edited.reports[online_idx].id;
    let first_page_id = edited.reports[online_idx].pages[0].id;
    let deleted_visual_name = edited.reports[online_idx].pages[0].visuals[0].name.clone();
    let deleted_visual_id = edited.reports[online_idx].pages[0].visuals[0].id;

    RenamePage {
        page: first_page_id,
        display_name: "Online Summary".into(),
    }
    .apply(&mut edited)
    .unwrap();
    DeleteVisual {
        visual: deleted_visual_id,
    }
    .apply(&mut edited)
    .unwrap();
    AddVisual {
        page: first_page_id,
        visual: Visual {
            name: "addedchart01".into(),
            visual_type: "clusteredColumnChart".into(),
            position: Position {
                x: 40.0,
                y: 50.0,
                z: 9999.0,
                width: 480.0,
                height: 320.0,
                ..Position::default()
            },
            ..Visual::default()
        },
        index: None,
    }
    .apply(&mut edited)
    .unwrap();
    let added_visual_id = edited.reports[online_idx].pages[0]
        .visual("addedchart01")
        .unwrap()
        .id;
    AddVisualField {
        visual: added_visual_id,
        role: "Category".into(),
        field: FieldExpr::column("Stores", "Region"),
        index: None,
    }
    .apply(&mut edited)
    .unwrap();
    AddVisualField {
        visual: added_visual_id,
        role: "Y".into(),
        field: FieldExpr::measure("Orders", "Total Cost"),
        index: None,
    }
    .apply(&mut edited)
    .unwrap();
    AddVisualField {
        visual: added_visual_id,
        role: "Series".into(),
        field: FieldExpr::column("Stores", "Channel"),
        index: None,
    }
    .apply(&mut edited)
    .unwrap();
    ChangeVisualType {
        visual: added_visual_id,
        visual_type: "pieChart".into(),
    }
    .apply(&mut edited)
    .unwrap();
    RemoveVisualField {
        visual: added_visual_id,
        role: "Category".into(),
        index: 0,
    }
    .apply(&mut edited)
    .unwrap();
    AddPage {
        report: report_id,
        page: Page {
            name: "addedpage01".into(),
            display_name: "New Tab".into(),
            ..Page::default()
        },
        index: None,
    }
    .apply(&mut edited)
    .unwrap();

    let first = save_in_place(&opened, &mut fingerprint, &edited, false).unwrap();
    assert!(
        first
            .written
            .iter()
            .any(|p| p.ends_with("/addedchart01/visual.json")),
        "{:?}",
        first.written
    );
    assert!(
        first
            .written
            .iter()
            .any(|p| p.ends_with("/addedpage01/page.json")),
        "{:?}",
        first.written
    );
    assert!(
        first
            .deleted
            .iter()
            .any(|p| p.contains(&format!("/visuals/{deleted_visual_name}/"))),
        "{:?}",
        first.deleted
    );

    // Second save with no further changes must be a byte-identical no-op.
    let second = save_in_place(&first.saved, &mut fingerprint, &edited, false).unwrap();
    assert!(second.written.is_empty(), "{:?}", second.written);
    assert!(second.deleted.is_empty(), "{:?}", second.deleted);

    let mut expected_report = edited.reports[online_idx].clone();
    for p in &mut expected_report.pages {
        p.visuals.sort_by(|a, b| a.name.cmp(&b.name));
    }
    let reopened = open(&root);
    let mut reopened_report = reopened.document.reports[online_idx].clone();
    for p in &mut reopened_report.pages {
        p.visuals.sort_by(|a, b| a.name.cmp(&b.name));
    }
    assert_eq!(normalized(&reopened_report), normalized(&expected_report));
}

#[test]
fn saves_without_page_changes_keep_pages_json_as_it_is() {
    let (_dir, root) = project();
    let pages_json = root.join("Acme Outfitters - Online.Report/definition/pages/pages.json");
    let original = r#"{
  "activePageName": "a60af4d6244c3a6206a5"
}
"#;
    std::fs::write(&pages_json, original).unwrap();
    let opened = open(&root);
    let mut fingerprint = ProjectFingerprint::scan(&opened).unwrap();
    let mut edited = opened.document.clone();
    let online = edited
        .reports
        .iter_mut()
        .find(|r| r.name.contains("Online"))
        .unwrap();
    let page = online.pages[0].id;
    RenamePage {
        page,
        display_name: "Online Summary".into(),
    }
    .apply(&mut edited)
    .unwrap();
    let outcome = save_in_place(&opened, &mut fingerprint, &edited, false).unwrap();
    assert!(
        !outcome
            .written
            .iter()
            .any(|p| p.ends_with("pages/pages.json")),
        "{:?}",
        outcome.written
    );
    assert_eq!(std::fs::read_to_string(&pages_json).unwrap(), original);
}

/// JSON with every number as an `f64` (a page written again may spell
/// numbers differently).
fn numbers_as_f64(v: &Value) -> Value {
    match v {
        Value::Number(n) => json!(n.as_f64().unwrap()),
        Value::Array(a) => Value::Array(a.iter().map(numbers_as_f64).collect()),
        Value::Object(m) => Value::Object(
            m.iter()
                .map(|(k, v)| (k.clone(), numbers_as_f64(v)))
                .collect(),
        ),
        other => other.clone(),
    }
}

#[test]
fn a_deleted_page_restored_after_a_save_keeps_its_filters_and_properties() {
    let (_dir, root) = project();
    let page_dir =
        root.join("Acme Outfitters - Overview.Report/definition/pages/de11804d145ce7e78111");
    let files: Vec<PathBuf> = walkdir::WalkDir::new(&page_dir)
        .into_iter()
        .map(|e| e.unwrap().into_path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    let read = |p: &Path| -> Value { serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap() };
    let before: Vec<Value> = files.iter().map(|p| read(p)).collect();
    assert!(files.len() > 2);

    let opened = open(&root);
    let mut fingerprint = ProjectFingerprint::scan(&opened).unwrap();
    let mut edited = opened.document.clone();
    let page = edited
        .reports
        .iter()
        .flat_map(|r| &r.pages)
        .find(|p| p.name == "de11804d145ce7e78111")
        .unwrap()
        .id;
    DeletePage { page }.apply(&mut edited).unwrap();
    let deleted = save_in_place(&opened, &mut fingerprint, &edited, false).unwrap();
    assert!(files.iter().all(|p| !p.exists()));

    // Undo: the document as opened, saved over the project without the page.
    save_in_place(&deleted.saved, &mut fingerprint, &opened.document, false).unwrap();
    for (path, was) in files.iter().zip(&before) {
        assert_eq!(
            numbers_as_f64(&read(path)),
            numbers_as_f64(was),
            "{}",
            path.display()
        );
    }
}
