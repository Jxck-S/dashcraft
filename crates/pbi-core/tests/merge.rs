// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! Three-way merges by object of the Acme Outfitters example's files, as git
//! branches would change them: every clean merge is written into a copy of
//! the project and read back with the project readers.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};

use pbi_core::{MergeKind, OpenOptions, merge_file, open_path};
use pbi_model::Document;
use serde_json::{Value, json};

const RETURNS: &str = "AcmeOutfitters.SemanticModel/definition/tables/Returns.tmdl";
const PAGES: &str = "Acme Outfitters - Overview.Report/definition/pages";
const PAGE: &str = "59126dbf5023ae95f4dc";
const VISUAL: &str = "020da48b0ec95bb9aa1c";

fn example() -> PathBuf {
    std::env::var_os("DASHCRAFT_REFERENCE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference"))
        .join("examples/acme-outfitters")
}

/// A copy of the example project in a fresh folder under the target dir.
fn project() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::Builder::new()
        .prefix("pbi-core-merge-")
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

fn open(root: &Path) -> Document {
    open_path(&root.join("AcmeOutfitters.pbip"), &OpenOptions::default())
        .unwrap()
        .document
}

fn read(file: &str) -> String {
    std::fs::read_to_string(example().join(file)).unwrap()
}

/// `text` with `from` replaced once (which must be there).
fn replaced(text: &str, from: &str, to: &str) -> String {
    assert!(text.contains(from), "no {from:?}");
    text.replacen(from, to, 1)
}

fn edited(text: &str, edit: impl FnOnce(&mut Value)) -> String {
    let mut v: Value = serde_json::from_str(text).unwrap();
    edit(&mut v);
    let mut s = serde_json::to_string_pretty(&v).unwrap();
    s.push('\n');
    s
}

#[test]
fn a_measure_added_on_each_side_of_a_table_merges_clean_and_reads_back() {
    let base = read(RETURNS);
    let ours = replaced(
        &base,
        "\tcolumn 'Return ID'",
        "\tmeasure 'Returned Units' = SUM(Returns[Quantity Returned])\n\t\tformatString: #,0\n\t\tlineageTag: 0d7d1a52-3b0e-4c55-9d43-6f0f5d0b1a01\n\n\tcolumn 'Return ID'",
    );
    let theirs = replaced(
        &base,
        "\tmeasure 'Return Rate'",
        "\tmeasure 'Average Refund' = AVERAGE(Returns[Refund Amount])\n\t\tlineageTag: 0d7d1a52-3b0e-4c55-9d43-6f0f5d0b1a02\n\n\tmeasure 'Return Rate'",
    );
    let m = merge_file(RETURNS, &base, &ours, &theirs).unwrap();
    assert_eq!(m.kind, MergeKind::Tmdl);
    assert!(m.is_clean(), "{:?}", m.conflicts);
    assert!(!m.equals_ours);

    let (_dir, root) = project();
    std::fs::write(root.join(RETURNS), &m.text).unwrap();
    let doc = open(&root);
    let returns = doc
        .model
        .as_ref()
        .unwrap()
        .tables
        .iter()
        .find(|t| t.name == "Returns")
        .unwrap();
    let names: Vec<&str> = returns.measures.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Returns Count",
            "Refunds",
            "Average Refund",
            "Return Rate",
            "Returned Units"
        ]
    );
    // Nothing else moved: ours' lines are all there, in order.
    let mut rest = m.text.lines();
    assert!(ours.lines().all(|l| rest.any(|m| m == l)));
}

#[test]
fn a_measure_changed_on_both_sides_is_a_conflict_with_markers() {
    let base = read(RETURNS);
    let ours = replaced(
        &base,
        "measure Refunds = SUM(Returns[Refund Amount])",
        "measure Refunds = SUM(Returns[Refund Amount]) * 1",
    );
    let theirs = replaced(
        &base,
        "measure Refunds = SUM(Returns[Refund Amount])",
        "measure Refunds = SUMX(Returns, Returns[Refund Amount])",
    );
    let theirs = replaced(&theirs, "formatString: 0.0%", "formatString: 0.00%");
    let m = merge_file(RETURNS, &base, &ours, &theirs).unwrap();
    let [c] = m.conflicts.as_slice() else {
        panic!("{:?}", m.conflicts);
    };
    assert_eq!(c.path, "table Returns / measure Refunds");
    assert_eq!(c.property, "expression");
    assert_eq!(
        c.theirs,
        Some(json!("SUMX(Returns, Returns[Refund Amount])"))
    );
    assert!(m.text.contains("<<<<<<< ours\n\tmeasure Refunds = SUM(Returns[Refund Amount]) * 1\n=======\n\tmeasure Refunds = SUMX(Returns, Returns[Refund Amount])\n>>>>>>> theirs\n"), "{}", m.text);
    // Theirs' change elsewhere is in.
    assert!(m.text.contains("\t\tformatString: 0.00%\n"));
}

#[test]
fn a_visual_moved_on_one_side_and_retitled_on_the_other_merges_clean() {
    let file = format!("{PAGES}/{PAGE}/visuals/{VISUAL}/visual.json");
    let base = read(&file);
    let ours = edited(&base, |v| {
        v["position"]["x"] = json!(48);
        v["position"]["y"] = json!(860);
    });
    let theirs = edited(&base, |v| {
        v["visual"]["visualContainerObjects"]["title"][0]["properties"]["text"]["expr"]["Literal"]
            ["Value"] = json!("'Units and sales by product'");
    });
    let m = merge_file(&file, &base, &ours, &theirs).unwrap();
    assert_eq!(m.kind, MergeKind::Pbir);
    assert!(m.is_clean(), "{:?}", m.conflicts);

    let (_dir, root) = project();
    std::fs::write(root.join(&file), &m.text).unwrap();
    let doc = open(&root);
    let visual = doc
        .reports
        .iter()
        .flat_map(|r| &r.pages)
        .filter(|p| p.name == PAGE)
        .flat_map(|p| &p.visuals)
        .find(|v| v.name == VISUAL)
        .unwrap();
    assert_eq!((visual.position.x, visual.position.y), (48.0, 860.0));
    assert_eq!(
        visual.container_objects["title"][0]["properties"]["text"]["expr"]["Literal"]["Value"],
        "'Units and sales by product'"
    );
}

#[test]
fn a_page_added_on_one_side_merges_clean_into_pages_json() {
    const NEW_PAGE: &str = "a1b2c3d4e5f6a7b8c9d0";
    let file = format!("{PAGES}/pages.json");
    let base = read(&file);
    // Ours makes the second page the active one; theirs adds a page after
    // the first.
    let ours = edited(&base, |v| v["activePageName"] = json!(PAGE));
    let theirs = edited(&base, |v| {
        v["pageOrder"]
            .as_array_mut()
            .unwrap()
            .insert(1, json!(NEW_PAGE));
    });
    let m = merge_file(&file, &base, &ours, &theirs).unwrap();
    assert!(m.is_clean(), "{:?}", m.conflicts);
    let merged: Value = serde_json::from_str(&m.text).unwrap();
    assert_eq!(merged["activePageName"], PAGE);
    assert_eq!(merged["pageOrder"][1], NEW_PAGE);
    assert_eq!(merged["pageOrder"].as_array().unwrap().len(), 4);

    // Theirs' branch also added the page's folder; the project reads back.
    let (_dir, root) = project();
    std::fs::write(root.join(&file), &m.text).unwrap();
    let new_dir = root.join(format!("{PAGES}/{NEW_PAGE}"));
    std::fs::create_dir_all(&new_dir).unwrap();
    let page = edited(&read(&format!("{PAGES}/{PAGE}/page.json")), |v| {
        v["name"] = json!(NEW_PAGE);
        v["displayName"] = json!("Merged Page");
    });
    std::fs::write(new_dir.join("page.json"), page).unwrap();
    let doc = open(&root);
    let report = doc
        .reports
        .iter()
        .find(|r| r.pages.iter().any(|p| p.name == NEW_PAGE))
        .unwrap();
    assert_eq!(report.pages.len(), 4);
    assert_eq!(report.pages[1].display_name, "Merged Page");
    assert_eq!(report.active_page.as_deref(), Some(PAGE));
}

#[test]
fn a_merge_equal_to_ours_returns_ours_bytes() {
    let file = format!("{PAGES}/{PAGE}/visuals/{VISUAL}/visual.json");
    let base = read(&file);
    // Ours moved the visual; theirs only rewrote the file compact.
    let ours = edited(&base, |v| v["position"]["x"] = json!(30));
    let theirs = serde_json::to_string(&serde_json::from_str::<Value>(&base).unwrap()).unwrap();
    let m = merge_file(&file, &base, &ours, &theirs).unwrap();
    assert!(m.is_clean() && m.equals_ours);
    assert_eq!(m.text, ours);

    // The same for TMDL: theirs only added a blank line at the end.
    let base = read(RETURNS);
    let ours = replaced(&base, "formatString: #,0", "formatString: #,0.0");
    let theirs = format!("{base}\n");
    let m = merge_file(RETURNS, &base, &ours, &theirs).unwrap();
    assert!(m.is_clean() && m.equals_ours, "{:?}", m.conflicts);
    assert_eq!(m.text, ours);
}
