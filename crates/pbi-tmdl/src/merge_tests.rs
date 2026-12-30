// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! Tests of the three-way TMDL merge: every clean merge is read back as a
//! model.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;
use crate::load_model;

/// A file from its lines, LF line endings and a final newline.
fn doc(lines: &[&str]) -> String {
    let mut s = lines.join("\n");
    s.push('\n');
    s
}

fn base_table() -> String {
    doc(&[
        "table Sales",
        "\tlineageTag: t-sales",
        "",
        "\tmeasure Total = SUM(Sales[Amount])",
        "\t\tformatString: 0",
        "\t\tlineageTag: m-total",
        "",
        "\tmeasure Count = COUNTROWS(Sales)",
        "\t\tlineageTag: m-count",
        "",
        "\tcolumn Amount",
        "\t\tdataType: int64",
        "\t\tlineageTag: c-amount",
        "\t\tsummarizeBy: sum",
        "\t\tsourceColumn: Amount",
        "",
        "\tcolumn Qty",
        "\t\tdataType: int64",
        "\t\tlineageTag: c-qty",
        "\t\tsummarizeBy: sum",
        "\t\tsourceColumn: Qty",
        "",
        "\tpartition Sales = m",
        "\t\tmode: import",
        "\t\tsource =",
        "\t\t\t\tlet",
        "\t\t\t\t\tSource = 1",
        "\t\t\t\tin",
        "\t\t\t\t\tSource",
        "",
    ])
}

/// Inserts `lines` after the first line equal to `after`.
fn insert_after(text: &str, after: &str, lines: &[&str]) -> String {
    let mut out: Vec<&str> = Vec::new();
    let mut done = false;
    for l in text.lines() {
        out.push(l);
        if !done && l == after {
            out.extend_from_slice(lines);
            done = true;
        }
    }
    assert!(done, "no line `{after}`");
    doc(&out)
}

fn read_back(text: &str) -> crate::LoadedModel {
    load_model(&[("tables/Sales.tmdl".into(), text.to_owned())]).unwrap()
}

fn merged(base: &str, ours: &str, theirs: &str) -> Merged {
    let m = merge("tables/Sales.tmdl", base, ours, theirs).unwrap();
    if m.conflicts.is_empty() {
        read_back(&m.text);
    }
    m
}

fn measures(text: &str) -> Vec<(String, String)> {
    let model = read_back(text).model;
    let mut out = Vec::new();
    for t in &model.tables {
        for m in &t.measures {
            out.push((m.name.clone(), m.expression.clone()));
        }
    }
    out
}

fn has(text: &str, line: &str) -> bool {
    text.lines().any(|l| l == line)
}

/// Whether every line of `a` appears in `b`, in order.
fn subsequence(a: &str, b: &str) -> bool {
    let mut rest = b.lines();
    a.lines().all(|l| rest.any(|m| m == l))
}

#[test]
fn measures_added_on_both_sides_merge_clean() {
    let base = base_table();
    let ours = insert_after(
        &base,
        "\t\tlineageTag: m-count",
        &["", "\tmeasure Margin = 1", "\t\tlineageTag: m-margin"],
    );
    let theirs = insert_after(
        &base,
        "\t\tlineageTag: m-count",
        &["", "\tmeasure Profit = 2", "\t\tlineageTag: m-profit"],
    );
    let m = merged(&base, &ours, &theirs);
    assert!(m.conflicts.is_empty(), "{:?}", m.conflicts);
    let names: Vec<String> = measures(&m.text).into_iter().map(|(n, _)| n).collect();
    for want in ["Total", "Count", "Margin", "Profit"] {
        assert!(
            names.iter().any(|n| n == want),
            "{want} missing in {names:?}"
        );
    }
    // Ours' text is untouched: the result only adds theirs' lines.
    assert!(subsequence(&ours, &m.text), "{}", m.text);
}

#[test]
fn one_expression_changed_on_both_sides_is_a_conflict_inside_that_measure() {
    let base = base_table();
    let ours = base.replace(
        "measure Total = SUM(Sales[Amount])",
        "measure Total = SUM(Sales[Amount]) * 2",
    );
    let theirs = base
        .replace(
            "measure Total = SUM(Sales[Amount])",
            "measure Total = SUM(Sales[Amount]) + 1",
        )
        .replace(
            "measure Count = COUNTROWS(Sales)",
            "measure Count = COUNTROWS(Sales) + 0",
        );
    let m = merged(&base, &ours, &theirs);
    let [c] = m.conflicts.as_slice() else {
        panic!("{:?}", m.conflicts);
    };
    assert_eq!(c.path, "table Sales / measure Total");
    assert_eq!(c.property, "expression");
    assert_eq!(c.base.as_deref(), Some("SUM(Sales[Amount])"));
    assert_eq!(c.ours.as_deref(), Some("SUM(Sales[Amount]) * 2"));
    assert_eq!(c.theirs.as_deref(), Some("SUM(Sales[Amount]) + 1"));
    // The markers wrap that measure's own lines only, and theirs' other
    // change is in.
    let lines: Vec<&str> = m.text.lines().collect();
    let open = lines.iter().position(|l| *l == MARKER_OURS).unwrap();
    assert_eq!(
        lines.get(open + 1),
        Some(&"\tmeasure Total = SUM(Sales[Amount]) * 2")
    );
    assert_eq!(lines.get(open + 2), Some(&MARKER_SPLIT));
    assert_eq!(
        lines.get(open + 3),
        Some(&"\tmeasure Total = SUM(Sales[Amount]) + 1")
    );
    assert_eq!(lines.get(open + 4), Some(&MARKER_THEIRS));
    assert_eq!(lines.get(open + 5), Some(&"\t\tformatString: 0"));
    assert!(has(&m.text, "\tmeasure Count = COUNTROWS(Sales) + 0"));
}

#[test]
fn a_reorder_on_one_side_and_an_edit_on_the_other_merge_clean_in_ours_order() {
    let base = base_table();
    let block = |text: &str, from: &str, to: &str| -> String {
        let a = text.find(from).unwrap();
        let b = text.find(to).unwrap();
        text[a..b].to_string()
    };
    // Ours: columns before measures, Qty before Amount.
    let measures_block = block(&base, "\tmeasure Total", "\tcolumn Amount");
    let amount = block(&base, "\tcolumn Amount", "\tcolumn Qty");
    let qty = block(&base, "\tcolumn Qty", "\tpartition");
    let head = block(&base, "table Sales", "\tmeasure Total");
    let tail = &base[base.find("\tpartition").unwrap()..];
    let ours = format!("{head}{qty}{amount}{measures_block}{tail}");
    let theirs = base.replace("\t\tformatString: 0\n", "\t\tformatString: #,0\n");
    for (o, t, changed_on) in [(&ours, &theirs, "theirs"), (&theirs, &ours, "ours")] {
        let m = merged(&base, o, t);
        assert!(m.conflicts.is_empty(), "{:?}", m.conflicts);
        assert!(
            has(&m.text, "\t\tformatString: #,0"),
            "{changed_on}: {}",
            m.text
        );
        let pos = |s: &str| m.text.find(s).unwrap();
        if changed_on == "theirs" {
            assert!(pos("\tcolumn Qty") < pos("\tcolumn Amount"));
            assert!(pos("\tcolumn Amount") < pos("\tmeasure Total"));
        } else {
            assert!(pos("\tmeasure Total") < pos("\tcolumn Amount"));
            assert!(pos("\tcolumn Amount") < pos("\tcolumn Qty"));
        }
    }
    // A reorder alone against an unchanged side is ours, byte for byte.
    let m = merged(&base, &ours, &base);
    assert_eq!(m.text, ours);
}

#[test]
fn a_rename_by_lineage_tag_and_an_edit_on_the_other_side_both_apply() {
    let base = base_table();
    let renamed = base.replace("measure Total = ", "measure 'Total Sales' = ");
    let edited = base.replace("SUM(Sales[Amount])", "SUMX(Sales, Sales[Amount])");
    for (o, t) in [(&renamed, &edited), (&edited, &renamed)] {
        let m = merged(&base, o, t);
        assert!(m.conflicts.is_empty(), "{:?}", m.conflicts);
        let ms = measures(&m.text);
        assert!(
            ms.contains(&(
                "Total Sales".to_string(),
                "SUMX(Sales, Sales[Amount])".to_string()
            )),
            "{ms:?}"
        );
        assert!(!ms.iter().any(|(n, _)| n == "Total"), "{ms:?}");
        assert!(has(
            &m.text,
            "\tmeasure 'Total Sales' = SUMX(Sales, Sales[Amount])"
        ));
    }
    // Renamed differently on both sides: a conflict on the name, ours' name
    // stays.
    let other = base.replace("measure Total = ", "measure Revenue = ");
    let m = merged(&base, &renamed, &other);
    assert_eq!(m.conflicts.len(), 1, "{:?}", m.conflicts);
    assert_eq!(
        m.conflicts.first().map(|c| c.property.as_str()),
        Some("name")
    );
    assert!(has(&m.text, "\tmeasure 'Total Sales' = SUM(Sales[Amount])"));
}

#[test]
fn a_rename_and_an_addition_of_that_name_keep_one_object_and_conflict() {
    let base = base_table();
    let renamed = base.replace("measure Total = ", "measure Revenue = ");
    let added = insert_after(
        &base,
        "\t\tlineageTag: m-count",
        &["", "\tmeasure Revenue = 3", "\t\tlineageTag: m-revenue"],
    );
    let pairs = |p: &[(&str, &str)]| -> Vec<(String, String)> {
        p.iter().map(|(n, e)| ((*n).into(), (*e).into())).collect()
    };
    // Ours renamed: theirs' addition is dropped.
    let m = merged(&base, &renamed, &added);
    assert_eq!(m.conflicts.len(), 1, "{:?}", m.conflicts);
    assert_eq!(m.conflicts[0].property, "name");
    assert_eq!(
        measures(&m.text),
        pairs(&[
            ("Revenue", "SUM(Sales[Amount])"),
            ("Count", "COUNTROWS(Sales)")
        ])
    );
    // Theirs renamed: ours' measure keeps its name.
    let m = merged(&base, &added, &renamed);
    assert_eq!(m.conflicts.len(), 1, "{:?}", m.conflicts);
    assert_eq!(m.conflicts[0].property, "name");
    assert_eq!(
        measures(&m.text),
        pairs(&[
            ("Total", "SUM(Sales[Amount])"),
            ("Count", "COUNTROWS(Sales)"),
            ("Revenue", "3")
        ])
    );
}

#[test]
fn repeated_unnamed_properties_match_by_value() {
    let base = insert_after(
        &base_table(),
        "\t\tsourceColumn: Amount",
        &[
            "\t\tchangedProperty = Name",
            "\t\tchangedProperty = IsHidden",
        ],
    );
    let ours = base.replace("\t\tchangedProperty = Name\n", "");
    let theirs = base.replace("\t\tchangedProperty = IsHidden\n", "");
    let m = merged(&base, &ours, &theirs);
    assert!(m.conflicts.is_empty(), "{:?}", m.conflicts);
    assert!(!m.text.contains("changedProperty"), "{}", m.text);
    // Each side adds a different one: both kept.
    let ours = insert_after(
        &base,
        "\t\tchangedProperty = Name",
        &["\t\tchangedProperty = DataType"],
    );
    let theirs = insert_after(
        &base,
        "\t\tchangedProperty = Name",
        &["\t\tchangedProperty = FormatString"],
    );
    let m = merged(&base, &ours, &theirs);
    assert!(m.conflicts.is_empty(), "{:?}", m.conflicts);
    assert_eq!(m.text.matches("changedProperty").count(), 4, "{}", m.text);
}

#[test]
fn identical_sides_give_ours_byte_for_byte() {
    let base = base_table();
    let ours = base
        .replace('\n', "\r\n")
        .replace("formatString: 0", "formatString: 0.0");
    let m = merged(&base, &ours, &ours);
    assert_eq!(m.text, ours);
    assert!(m.conflicts.is_empty());
    // Theirs equal to ours in content but written differently: still ours.
    let theirs = ours.replace("\r\n", "\n");
    let m = merged(&base, &ours, &theirs);
    assert_eq!(m.text, ours);
    // With a BOM too.
    let bom = format!("\u{feff}{ours}");
    let m = merged(&base, &bom, &theirs);
    assert_eq!(m.text, bom);
}

#[test]
fn a_changed_merge_keeps_ours_line_endings_and_bom() {
    let base = base_table();
    let ours = format!(
        "\u{feff}{}",
        base.replace("formatString: 0", "formatString: 0.0")
            .replace('\n', "\r\n")
    );
    let theirs = base.replace("COUNTROWS(Sales)", "COUNTROWS(Sales) + 0");
    let m = merged(&base, &ours, &theirs);
    assert!(m.conflicts.is_empty(), "{:?}", m.conflicts);
    assert!(m.text.starts_with('\u{feff}'));
    assert!(m.text.ends_with("\r\n"));
    assert!(!m.text.replace("\r\n", "").contains('\n'), "{:?}", m.text);
    assert!(has(&m.text, "\t\tformatString: 0.0"));
    assert!(has(&m.text, "\tmeasure Count = COUNTROWS(Sales) + 0"));
}

#[test]
fn deletions_and_descriptions() {
    let base = base_table();
    let no_count = base.replace(
        "\tmeasure Count = COUNTROWS(Sales)\n\t\tlineageTag: m-count\n\n",
        "",
    );
    // Deleted on one side, unchanged on the other: deleted.
    for (o, t) in [(&no_count, &base), (&base, &no_count)] {
        let m = merged(&base, o, t);
        assert!(m.conflicts.is_empty(), "{:?}", m.conflicts);
        assert!(!m.text.contains("measure Count"));
    }
    // Deleted on one side, changed on the other: a conflict, ours' choice
    // stands.
    let changed = base.replace("COUNTROWS(Sales)", "COUNTROWS(Sales) * 1");
    let m = merged(&base, &no_count, &changed);
    assert_eq!(
        m.conflicts
            .first()
            .map(|c| (c.path.as_str(), c.property.as_str())),
        Some(("table Sales / measure Count", "object"))
    );
    assert!(!m.text.contains("measure Count"));
    let m = merged(&base, &changed, &no_count);
    assert_eq!(m.conflicts.len(), 1);
    assert!(m.text.contains("COUNTROWS(Sales) * 1"));
    // Descriptions changed on both sides: markers around the description
    // lines.
    let d = |text: &str| {
        base.replace(
            "\tmeasure Total =",
            &format!("\t/// {text}\n\tmeasure Total ="),
        )
    };
    let m = merged(&base, &d("ours"), &d("theirs"));
    assert_eq!(
        m.conflicts.first().map(|c| c.property.as_str()),
        Some("description")
    );
    let lines: Vec<&str> = m.text.lines().collect();
    let open = lines.iter().position(|l| *l == MARKER_OURS).unwrap();
    assert_eq!(
        &lines[open..open + 5],
        &[
            MARKER_OURS,
            "\t/// ours",
            MARKER_SPLIT,
            "\t/// theirs",
            MARKER_THEIRS
        ]
    );
    assert_eq!(
        lines.get(open + 5),
        Some(&"\tmeasure Total = SUM(Sales[Amount])")
    );
    // A description added on one side only merges clean.
    let m = merged(&base, &d("ours"), &base.replace("COUNTROWS", "COUNTX"));
    assert!(m.conflicts.is_empty(), "{:?}", m.conflicts);
    assert!(has(&m.text, "\t/// ours"));
}

#[test]
fn properties_and_noise_annotations() {
    let base = base_table();
    // A plain property changed on both sides: a conflict, ours kept, no
    // markers.
    let o = base.replace("\t\tformatString: 0\n", "\t\tformatString: 0.0\n");
    let t = base.replace("\t\tformatString: 0\n", "\t\tformatString: 0.00\n");
    let m = merged(&base, &o, &t);
    let c = m.conflicts.first().unwrap();
    assert_eq!(
        (c.path.as_str(), c.property.as_str()),
        ("table Sales / measure Total", "formatString")
    );
    assert_eq!(c.ours.as_deref(), Some("0.0"));
    assert_eq!(c.theirs.as_deref(), Some("0.00"));
    assert!(has(&m.text, "\t\tformatString: 0.0") && !m.text.contains(MARKER_OURS));
    // The Desktop version annotation changed on both sides: ours, no
    // conflict.
    let ann = |v: &str| {
        let mut s = base.clone();
        s.push_str(&format!("\tannotation PBIDesktopVersion = {v}\n\n"));
        s.push_str("\tannotation X = 1\n");
        s
    };
    let b = ann("1");
    let o = ann("2").replace("annotation X = 1", "annotation X = 2");
    let t = ann("3");
    let m = merged(&b, &o, &t);
    assert!(m.conflicts.is_empty(), "{:?}", m.conflicts);
    assert!(has(&m.text, "\tannotation PBIDesktopVersion = 2"));
    assert!(has(&m.text, "\tannotation X = 2"));
}

#[test]
fn ours_and_theirs_indented_differently_is_an_error() {
    let base = base_table();
    let ours = base.replace("formatString: 0", "formatString: 0.0");
    let theirs = insert_after(
        &base.replace('\t', "    "),
        "        lineageTag: m-count",
        &["", "    measure Profit = 2", "        lineageTag: m-profit"],
    );
    assert!(matches!(
        merge("t.tmdl", &base, &ours, &theirs),
        Err(MergeError::Indentation { .. })
    ));
}

#[test]
fn hostile_input_is_an_error_never_a_panic() {
    let base = base_table();
    assert!(merge("x.tmdl", &base, "table 'unterminated\n", "table B\n").is_err());
    let deep: String = (0..80)
        .map(|i| format!("{}table T{i}\n", "\t".repeat(i)))
        .collect();
    assert!(merge("x.tmdl", &base, &deep, "table B\n").is_err());
    let huge = " ".repeat(usize::try_from(crate::MAX_FILE_BYTES).unwrap() + 1);
    assert!(matches!(
        merge("x.tmdl", &base, &huge, &base),
        Err(MergeError::TooLarge { side: "ours", .. })
    ));
}

#[test]
fn truncated_and_scrambled_versions_never_panic() {
    let base = base_table();
    let ours = base.replace("formatString: 0", "formatString: 0.0");
    let theirs = insert_after(
        &base,
        "\t\tlineageTag: m-count",
        &["", "\tmeasure Profit = 2", "\t\tlineageTag: m-profit"],
    );
    for cut in (0..theirs.len()).filter(|i| theirs.is_char_boundary(*i)) {
        let t = &theirs[..cut];
        let _ = merge("x.tmdl", &base, &ours, t);
        let _ = merge("x.tmdl", t, &ours, &theirs);
        let _ = merge("x.tmdl", &base, t, &theirs);
    }
    // Lines of theirs dropped one at a time, with a cheap deterministic
    // shuffle of the rest.
    let lines: Vec<&str> = theirs.lines().collect();
    for skip in 0..lines.len() {
        let mut kept: Vec<&str> = lines
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != skip)
            .map(|(_, l)| *l)
            .collect();
        if kept.len() > 2 {
            let n = kept.len();
            kept.swap(skip % n, (skip * 7 + 3) % n);
        }
        let _ = merge("x.tmdl", &base, &ours, &doc(&kept));
    }
}
