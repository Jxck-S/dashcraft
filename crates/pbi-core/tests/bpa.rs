//! Best Practice Analyzer over the committed Acme Outfitters example and the Microsoft samples.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};

use pbi_core::lint::bpa::{Analysis, Options, RuleStatus, analyze, built_in_rules};
use pbi_core::{OpenOptions, open_path};

fn reference_root() -> PathBuf {
    std::env::var_os("DASHCRAFT_REFERENCE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference"))
}

fn fixture(rel: &str) -> Option<PathBuf> {
    let p = reference_root().join(rel);
    if p.exists() {
        Some(p)
    } else {
        eprintln!("SKIP: {} missing", p.display());
        None
    }
}

fn run(path: &Path) -> Analysis {
    let doc = open_path(path, &OpenOptions::default())
        .unwrap_or_else(|e| panic!("open {}: {e}", path.display()));
    let model = doc
        .document
        .model
        .as_ref()
        .unwrap_or_else(|| panic!("{}: no model", path.display()));
    analyze(model, &built_in_rules().rules, &Options::default())
}

/// `object type: object` of the findings of rule `id`, in model order.
fn found(a: &Analysis, id: &str) -> Vec<String> {
    a.findings
        .iter()
        .filter(|f| f.rule_id == id)
        .map(|f| format!("{}: {}", f.object_type, f.object))
        .collect()
}

fn assert_fully_evaluated(rel: &str, a: &Analysis) {
    let s = a.summary();
    let not_evaluated: Vec<String> = a
        .rules
        .iter()
        .filter(|r| r.status != RuleStatus::Evaluated)
        .map(|r| format!("{} {:?}: {:?}", r.rule_id, r.status, r.reason))
        .collect();
    assert_eq!(s.rules, 71, "{rel}");
    assert_eq!(s.evaluated, 71, "{rel}: {not_evaluated:#?}");
    assert_eq!((s.partial, s.unsupported, s.skipped), (0, 0, 0), "{rel}");
    assert_eq!(s.findings, s.errors + s.warnings + s.infos, "{rel}");
    assert_eq!(a.findings_omitted, 0, "{rel}");
}

#[test]
fn acme_outfitters_built_in_findings() {
    let Some(p) = fixture("examples/acme-outfitters/AcmeOutfitters.pbip") else {
        return;
    };
    let a = run(&p);
    assert_fully_evaluated("Acme Outfitters", &a);
    assert_eq!(
        found(&a, "AVOID_FLOATING_POINT_DATA_TYPES"),
        [
            "Data Column: 'Orders'[Unit Price]",
            "Data Column: 'Orders'[Discount]",
            "Data Column: 'Orders'[Line Amount]",
            "Calculated Column: 'Orders'[Line Cost]",
            "Calculated Column: 'Customers'[Lifetime Sales]",
        ]
    );
    assert_eq!(
        found(&a, "ENSURE_TABLES_HAVE_RELATIONSHIPS"),
        [
            "Table: 'Web Sessions'",
            "Table: 'Last Refreshed'",
            "Calculated Table: 'Products Never Sold'",
        ]
    );
    assert_eq!(
        found(&a, "REDUCE_USAGE_OF_CALCULATED_TABLES"),
        [
            "Calculated Table: 'Date'",
            "Calculated Table: 'Products Never Sold'",
        ]
    );
    assert_eq!(
        found(&a, "REMOVE_ROLES_WITH_NO_MEMBERS"),
        [
            "Role: role Region West",
            "Role: role Store Manager",
            "Role: role Customer Privacy",
        ]
    );
    assert_eq!(
        found(&a, "UNNECESSARY_MEASURES"),
        ["Measure: [Target Stretch]"]
    );
    assert_eq!(
        found(
            &a,
            "MEASURES_SHOULD_NOT_BE_DIRECT_REFERENCES_OF_OTHER_MEASURES"
        ),
        ["Measure: [Sales (Scaled)]"]
    );
    assert_eq!(
        found(&a, "MONTH_(AS_A_STRING)_MUST_BE_SORTED"),
        ["Calculated Table Column: 'Date'[Year Month]"]
    );
    assert_eq!(
        found(&a, "CHECK_IF_DYNAMIC_ROW_LEVEL_SECURITY_(RLS)_IS_NECESSARY"),
        ["Table Permission: row filter of role Store Manager on 'Stores'"]
    );
    // Rules the example satisfies.
    for id in [
        "RELATIONSHIP_COLUMNS_SAME_DATA_TYPE",
        "DAX_COLUMNS_FULLY_QUALIFIED",
        "DAX_MEASURES_UNQUALIFIED",
        "PROVIDE_FORMAT_STRING_FOR_MEASURES",
        "MODEL_SHOULD_HAVE_A_DATE_TABLE",
    ] {
        assert_eq!(found(&a, id), Vec::<String>::new(), "{id}");
    }
}

#[test]
fn microsoft_samples_fully_evaluate() {
    for rel in [
        "samples/microsoft/Corporate Spend.pbix",
        "samples/microsoft/COVID-19 US Tracking Sample.pbit",
        "samples/microsoft/Regional Sales Sample.pbix",
        "samples/microsoft/Revenue Opportunities.pbix",
    ] {
        let Some(p) = fixture(rel) else { continue };
        let a = run(&p);
        assert_fully_evaluated(rel, &a);
        assert!(a.summary().findings > 0, "{rel}");
    }
}
