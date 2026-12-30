//! `model.analyze`: the Best Practice Analyzer through `Registry::execute`, on the synthetic
//! Acme Outfitters example.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::fs;
use std::path::Path;

use common::{PBIP, Runner, fixture, tmp_dir};
use pbi_ops::{CallerKind, Ctx, OpErrorCode, PathPolicy, Registry, Workspace};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

/// `objectType: object` of the findings of rule `id`.
fn found(out: &Value, id: &str) -> Vec<String> {
    out["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["ruleId"] == id)
        .map(|f| {
            format!(
                "{}: {}",
                f["objectType"].as_str().unwrap(),
                f["object"].as_str().unwrap()
            )
        })
        .collect()
}

fn rule<'a>(out: &'a Value, id: &str) -> &'a Value {
    out["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["ruleId"] == id)
        .unwrap_or_else(|| panic!("no rule {id} in {}", out["rules"]))
}

/// Team rules: one overriding a built-in rule, one new, one the interpreter cannot evaluate,
/// and an entry without an id.
const TEAM_RULES: &str = r#"[
  {"ID": "UNNECESSARY_MEASURES", "Name": "Hidden measures", "Category": "Team", "Severity": 1,
   "Scope": "Measure", "Expression": "IsHidden"},
  {"ID": "TEAM_TABLE_NAMES", "Name": "Table names without spaces", "Category": "Team",
   "Severity": 2, "Scope": "Table, CalculatedTable", "Expression": "Name.Contains(\" \")"},
  {"ID": "TEAM_UNSUPPORTED", "Name": "Unknown method", "Category": "Team", "Severity": 3,
   "Scope": "Measure", "Expression": "Name.Frobnicate()"},
  {"Name": "No id", "Scope": "Measure", "Expression": "true"}
]"#;

fn write_rules(dir: &Path, name: &str, text: &str) -> String {
    let p = dir.join(name);
    fs::write(&p, text).unwrap();
    p.to_str().unwrap().to_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn built_in_rules_on_acme_outfitters() {
    let Some(pbip) = fixture(PBIP) else { return };
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let out = r.run("model.analyze", json!({"docId": doc})).await;

    let s = &out["summary"];
    assert_eq!(out["schemaVersion"], 1);
    assert_eq!(s["rules"], 71, "{s}");
    assert_eq!(s["evaluated"], 71, "{s}");
    assert_eq!(
        (&s["partial"], &s["unsupported"], &s["skipped"]),
        (&json!(0), &json!(0), &json!(0))
    );
    let total = s["findings"].as_u64().unwrap();
    assert_eq!(
        total,
        s["errors"].as_u64().unwrap()
            + s["warnings"].as_u64().unwrap()
            + s["infos"].as_u64().unwrap()
    );
    assert_eq!(out["findings"].as_array().unwrap().len() as u64, total);
    assert_eq!(out["findingsOmitted"], 0);
    assert_eq!(out["invalidRules"], json!([]));
    // Error-severity findings fail by default.
    assert!(s["errors"].as_u64().unwrap() > 0);
    assert_eq!(out["ok"], false);

    assert_eq!(
        found(&out, "AVOID_FLOATING_POINT_DATA_TYPES"),
        [
            "Data Column: 'Orders'[Unit Price]",
            "Data Column: 'Orders'[Discount]",
            "Data Column: 'Orders'[Line Amount]",
            "Calculated Column: 'Orders'[Line Cost]",
            "Calculated Column: 'Customers'[Lifetime Sales]",
        ]
    );
    assert_eq!(
        found(&out, "ENSURE_TABLES_HAVE_RELATIONSHIPS"),
        [
            "Table: 'Web Sessions'",
            "Table: 'Last Refreshed'",
            "Calculated Table: 'Products Never Sold'",
        ]
    );
    assert_eq!(
        found(&out, "UNNECESSARY_MEASURES"),
        ["Measure: [Target Stretch]"]
    );
    assert_eq!(
        found(&out, "REMOVE_ROLES_WITH_NO_MEMBERS"),
        [
            "Role: role Region West",
            "Role: role Store Manager",
            "Role: role Customer Privacy",
        ]
    );
    let f = out["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["ruleId"] == "UNNECESSARY_MEASURES")
        .unwrap();
    assert_eq!(f["name"], "Target Stretch");
    assert_eq!(f["table"], "Targets");
    assert_eq!(f["category"], "Maintenance");
    assert!(!f["description"].as_str().unwrap().is_empty());
    let r0 = rule(&out, "UNNECESSARY_MEASURES");
    assert_eq!(r0["status"], "evaluated");
    assert_eq!(r0["source"], "built-in");
    assert_eq!(r0["findings"], 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn filters_fail_on_and_max_findings() {
    let Some(pbip) = fixture(PBIP) else { return };
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;

    let errors = r
        .run(
            "model.analyze",
            json!({"docId": doc, "minSeverity": "error"}),
        )
        .await;
    let rules = errors["rules"].as_array().unwrap();
    assert_eq!(rules.len(), 13, "13 built-in rules have severity 3");
    assert!(rules.iter().all(|r| r["severity"] == "error"));
    assert_eq!(errors["summary"]["warnings"], 0);
    assert_eq!(errors["summary"]["infos"], 0);

    let formatting = r
        .run(
            "model.analyze",
            json!({"docId": doc, "categories": ["formatting"]}),
        )
        .await;
    let rules = formatting["rules"].as_array().unwrap();
    assert_eq!(rules.len(), 15);
    assert!(rules.iter().all(|r| r["category"] == "Formatting"));

    let one = r
        .run(
            "model.analyze",
            json!({"docId": doc, "ruleIds": ["avoid_floating_point_data_types"], "failOn": "info"}),
        )
        .await;
    assert_eq!(one["summary"]["rules"], 1);
    assert_eq!(one["summary"]["findings"], 5);
    assert_eq!(one["ok"], false);

    let capped = r
        .run(
            "model.analyze",
            json!({"docId": doc, "ruleIds": ["AVOID_FLOATING_POINT_DATA_TYPES"], "maxFindings": 2}),
        )
        .await;
    assert_eq!(capped["findings"].as_array().unwrap().len(), 2);
    assert_eq!(capped["findingsOmitted"], 3);
    assert_eq!(capped["summary"]["findings"], 5);
    // A warning-severity rule does not fail the default `failOn: error`.
    assert_eq!(capped["ok"], true);
}

#[tokio::test(flavor = "multi_thread")]
async fn rule_files_add_override_and_report_what_they_cannot_run() {
    let Some(pbip) = fixture(PBIP) else { return };
    let dir = tmp_dir("pbi-ops-analyze-");
    let team = write_rules(dir.path(), "team.json", TEAM_RULES);
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;

    // In addition to the built-in rules; the file's UNNECESSARY_MEASURES replaces the built-in one.
    let both = r
        .run("model.analyze", json!({"docId": doc, "rules": [team]}))
        .await;
    assert_eq!(both["summary"]["rules"], 73, "71 built-in + 2 new");
    let overridden = rule(&both, "UNNECESSARY_MEASURES");
    assert_eq!(overridden["source"], team.as_str());
    assert_eq!(overridden["category"], "Team");
    assert_eq!(
        found(&both, "UNNECESSARY_MEASURES"),
        ["Measure: [Sales All Stores]", "Measure: [Target Stretch]"]
    );

    // Instead of them.
    let own = r
        .run(
            "model.analyze",
            json!({"docId": doc, "rules": [team], "includeBuiltIn": false}),
        )
        .await;
    let s = &own["summary"];
    assert_eq!(s["rules"], 3);
    assert_eq!(s["evaluated"], 2);
    assert_eq!(s["unsupported"], 1);
    assert_eq!(
        found(&own, "TEAM_TABLE_NAMES"),
        [
            "Table: 'Web Sessions'",
            "Table: 'Last Refreshed'",
            "Calculated Table: 'Products Never Sold'",
        ]
    );
    let unsupported = rule(&own, "TEAM_UNSUPPORTED");
    assert_eq!(unsupported["status"], "unsupported");
    assert_eq!(unsupported["expression"], "Name.Frobnicate()");
    assert!(
        unsupported["reason"]
            .as_str()
            .unwrap()
            .contains("Frobnicate"),
        "{unsupported}"
    );
    assert_eq!(unsupported["findings"], 0);
    let invalid = own["invalidRules"].as_array().unwrap();
    assert_eq!(invalid.len(), 1);
    assert_eq!(invalid[0]["index"], 3);
    assert_eq!(invalid[0]["source"], team.as_str());
    // Info and warning findings only: `ok` under the default `failOn`, not under `warning`.
    assert_eq!(own["ok"], true);
    let strict = r
        .run(
            "model.analyze",
            json!({"docId": doc, "rules": [team], "includeBuiltIn": false, "failOn": "warning"}),
        )
        .await;
    assert_eq!(strict["ok"], false);
}

#[tokio::test(flavor = "multi_thread")]
async fn bad_rule_files_and_params_are_typed_errors() {
    let Some(pbip) = fixture(PBIP) else { return };
    let dir = tmp_dir("pbi-ops-analyze-bad-");
    let r = Runner::new();
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
    let code = |e: Result<Value, pbi_ops::OpError>| e.unwrap_err().code;

    let not_json = write_rules(dir.path(), "broken.json", "[{\"ID\": ");
    assert_eq!(
        code(
            r.try_run("model.analyze", json!({"docId": doc, "rules": [not_json]}))
                .await
        ),
        OpErrorCode::InvalidParams
    );
    let not_rules = write_rules(dir.path(), "object.json", "{\"ID\": \"X\"}");
    assert_eq!(
        code(
            r.try_run("model.analyze", json!({"docId": doc, "rules": [not_rules]}))
                .await
        ),
        OpErrorCode::InvalidParams
    );
    let missing = dir.path().join("missing.json");
    assert_eq!(
        code(
            r.try_run("model.analyze", json!({"docId": doc, "rules": [missing]}))
                .await
        ),
        OpErrorCode::NotFound
    );
    assert_eq!(
        code(
            r.try_run("model.analyze", json!({"docId": doc, "severity": "error"}))
                .await
        ),
        OpErrorCode::InvalidParams
    );
    assert_eq!(
        code(
            r.try_run(
                "model.analyze",
                json!({"docId": doc, "maxFindings": 100_001})
            )
            .await
        ),
        OpErrorCode::InvalidParams
    );
    assert_eq!(
        code(r.try_run("model.analyze", json!({"docId": "d404"})).await),
        OpErrorCode::NoDocument
    );
}

#[test]
fn cancelling_stops_the_analysis_thread() {
    let Some(pbip) = fixture(PBIP) else { return };
    let dir = tmp_dir("pbi-ops-analyze-cancel-");
    // Every rule spends its whole step budget (each column: nested walks over all columns),
    // so the file would run for minutes in a debug build.
    let heavy: Vec<String> = (0..40)
        .map(|i| {
            format!(
                r#"{{"ID": "HEAVY_{i}", "Severity": 1, "Scope": "DataColumn",
                    "Expression": "Model.AllColumns.Any(Model.AllColumns.Any(Model.AllColumns.Any(Name = \"none\")))"}}"#
            )
        })
        .collect();
    let rules = write_rules(dir.path(), "heavy.json", &format!("[{}]", heavy.join(",")));
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let start = std::time::Instant::now();
    let token = CancellationToken::new();
    let result = rt.block_on(async {
        let mut r = Runner::new();
        let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;
        r.ctx = Ctx::new(CallerKind::Cli).with_cancel(token.clone());
        let cancel = token.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            cancel.cancel();
        });
        r.try_run(
            "model.analyze",
            json!({"docId": doc, "rules": [rules], "includeBuiltIn": false}),
        )
        .await
    });
    assert_eq!(result.unwrap_err().code, OpErrorCode::Cancelled);
    // Dropping the runtime waits for its blocking threads: the analysis has stopped too.
    drop(rt);
    let elapsed = start.elapsed();
    assert!(
        elapsed < std::time::Duration::from_secs(20),
        "the analysis kept running after the cancellation: {elapsed:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn rule_files_obey_the_path_policy() {
    let Some(pbip) = fixture(PBIP) else { return };
    let dir = tmp_dir("pbi-ops-analyze-policy-");
    let allowed = dir.path().join("allowed");
    let outside = dir.path().join("outside");
    fs::create_dir_all(&allowed).unwrap();
    fs::create_dir_all(&outside).unwrap();
    let inside = write_rules(&allowed, "team.json", TEAM_RULES);
    let secret = write_rules(&outside, "team.json", TEAM_RULES);
    let acme = pbip.parent().unwrap().to_path_buf();
    let policy = PathPolicy::restricted([&acme, &allowed], Vec::<&Path>::new()).unwrap();
    let r = Runner::with(Registry::default_catalog(), Workspace::with_policy(policy));
    let doc = r.open(json!({"path": pbip, "autoRefresh": false})).await;

    let ok = r
        .run(
            "model.analyze",
            json!({"docId": doc, "rules": [inside], "includeBuiltIn": false}),
        )
        .await;
    assert_eq!(ok["summary"]["rules"], 3);
    let e = r
        .try_run(
            "model.analyze",
            json!({"docId": doc, "rules": [secret], "includeBuiltIn": false}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, OpErrorCode::PathDenied);
}
