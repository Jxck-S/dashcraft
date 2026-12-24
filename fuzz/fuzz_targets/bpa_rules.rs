//! Best Practice Analyzer rule files and Dynamic LINQ expressions
//! (`pbi_core::lint::bpa`).
//!
//! The first byte picks the mode: even, the rest is a rule file (JSON); odd,
//! the rest is one rule expression (UTF-8, lossy), run in a scope picked by
//! the second byte. Both run over a small model with a measure, columns, a
//! relationship, a role, a perspective and a calculation group.
//!
//! Invariants:
//! - never panics (no stack overflow on deep expressions, bounded steps);
//! - every rule read yields exactly one outcome; findings never exceed
//!   `max_findings`, and the counts add up.
#![no_main]

use libfuzzer_sys::fuzz_target;
use pbi_core::lint::bpa::{Options, Rule, RuleStatus, analyze, parse_rules};

const MODEL: &str = r#"{
  "name": "Fuzz",
  "compatibilityLevel": 1567,
  "model": {
    "culture": "en-US",
    "tables": [
      {
        "name": "Sales",
        "columns": [
          {"name": "Amount", "dataType": "double", "sourceColumn": "Amount", "summarizeBy": "sum"},
          {"name": "CustomerKey", "dataType": "int64", "sourceColumn": "CustomerKey", "isHidden": true},
          {"type": "calculated", "name": "Double", "dataType": "double", "expression": "Sales[Amount] * 2"}
        ],
        "measures": [
          {"name": "Total", "expression": "SUM(Sales[Amount])", "formatString": "0.00"},
          {"name": "Ratio", "expression": "DIVIDE([Total], CALCULATE([Total], ALL(Sales)))"}
        ],
        "partitions": [{"name": "Sales", "mode": "import", "source": {"type": "m", "expression": "let Source = 1 in Source"}}]
      },
      {
        "name": "Customer",
        "columns": [
          {"name": "CustomerKey", "dataType": "int64", "sourceColumn": "CustomerKey", "isKey": true},
          {"name": "Name", "dataType": "string", "sourceColumn": "Name"}
        ],
        "hierarchies": [{"name": "Geo", "levels": [{"name": "Name", "ordinal": 0, "column": "Name"}]}],
        "partitions": [{"name": "Customer", "source": {"type": "m", "expression": "let Source = 1 in Source"}}]
      },
      {
        "name": "Time Intelligence",
        "calculationGroup": {"calculationItems": [{"name": "YTD", "expression": "CALCULATE(SELECTEDMEASURE())"}]},
        "columns": [{"name": "Name", "dataType": "string", "sourceColumn": "Name"}],
        "partitions": [{"name": "TI", "source": {"type": "calculationGroup"}}]
      }
    ],
    "relationships": [
      {"name": "r1", "fromTable": "Sales", "fromColumn": "CustomerKey", "toTable": "Customer", "toColumn": "CustomerKey"}
    ],
    "roles": [{"name": "Reader", "modelPermission": "read", "tablePermissions": [{"name": "Customer", "filterExpression": "TRUE()"}]}],
    "perspectives": [{"name": "Sales", "tables": [{"name": "Sales", "measures": [{"name": "Total"}]}]}],
    "annotations": [{"name": "Note", "value": "x"}]
  }
}"#;

const SCOPES: [&str; 12] = [
    "Measure",
    "DataColumn",
    "CalculatedColumn",
    "Table",
    "Relationship",
    "Hierarchy",
    "Partition",
    "ModelRole",
    "Perspective",
    "CalculationItem",
    "Model",
    "Measure, DataColumn, CalculatedColumn, Table, TablePermission, Level",
];

fuzz_target!(|data: &[u8]| {
    let Some((&mode, rest)) = data.split_first() else {
        return;
    };
    let Ok(loaded) = pbi_tmsl::read_bim(MODEL) else {
        return;
    };
    let rules = if mode % 2 == 0 {
        let Ok(text) = std::str::from_utf8(rest) else {
            return;
        };
        match parse_rules(text, "fuzz") {
            Ok(set) => set.rules,
            Err(_) => return,
        }
    } else {
        let Some((&scope, expr)) = rest.split_first() else {
            return;
        };
        vec![Rule {
            id: "FUZZ".into(),
            name: "Fuzz".into(),
            category: "Fuzz".into(),
            description: String::new(),
            severity: 2,
            scope: SCOPES[usize::from(scope) % SCOPES.len()].into(),
            expression: String::from_utf8_lossy(expr).into_owned(),
            fix_expression: None,
            compatibility_level: None,
            source: "fuzz".into(),
        }]
    };
    let opts = Options {
        max_findings: 50,
        ..Options::default()
    };
    let analysis = analyze(&loaded.model, &rules, &opts);
    assert_eq!(analysis.rules.len(), rules.len(), "one outcome per rule");
    assert!(analysis.findings.len() <= opts.max_findings);
    let total: usize = analysis.rules.iter().map(|r| r.findings).sum();
    assert_eq!(
        total,
        analysis.findings.len() + analysis.findings_omitted,
        "finding counts add up"
    );
    for r in &analysis.rules {
        if matches!(r.status, RuleStatus::Partial | RuleStatus::Unsupported) {
            assert!(r.reason.is_some() && r.expression.is_some(), "{r:?}");
        }
    }
});
