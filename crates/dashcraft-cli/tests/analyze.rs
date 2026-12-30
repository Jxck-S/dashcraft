//! End-to-end tests of `dashcraft analyze` (the Best Practice Analyzer) over the synthetic
//! Acme Outfitters example.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use common::{PBIP, fixture_root};
use serde_json::Value;

fn dashcraft_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dashcraft"))
        .args(args)
        .current_dir(dir)
        .env_remove("RUST_LOG")
        .output()
        .expect("run dashcraft")
}

fn dashcraft(args: &[&str]) -> Output {
    dashcraft_in(&fixture_root(), args)
}

fn stdout(o: &Output) -> String {
    String::from_utf8(o.stdout.clone()).expect("UTF-8 stdout")
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn assert_exit(o: &Output, code: i32) {
    assert_eq!(
        o.status.code(),
        Some(code),
        "stdout:\n{}\nstderr:\n{}",
        stdout(o),
        stderr(o)
    );
}

fn json(o: &Output) -> Value {
    serde_json::from_str(&stdout(o)).expect("valid JSON")
}

fn have_example() -> bool {
    let ok = fixture_root().join(PBIP).exists();
    if !ok {
        eprintln!("SKIP: {PBIP} missing");
    }
    ok
}

fn tmp_dir() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("dashcraft-cli-analyze-")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .unwrap()
}

#[test]
fn analyze_text_lists_findings_and_fails_on_errors() {
    if !have_example() {
        return;
    }
    let o = dashcraft(&["analyze", PBIP]);
    assert_exit(&o, 2);
    let text = stdout(&o);
    assert!(
        text.contains(
            "warning UNNECESSARY_MEASURES [Maintenance] Remove unnecessary measures\n  Measure: [Target Stretch]\n"
        ),
        "{text}"
    );
    assert!(
        text.contains("  Data Column: 'Orders'[Unit Price]\n"),
        "{text}"
    );
    assert!(!text.contains("rules not fully evaluated"), "{text}");
    let last = text.lines().last().unwrap();
    assert!(
        last.starts_with(&format!(
            "{PBIP}: 71 rules (71 evaluated, 0 partial, 0 unsupported, 0 skipped); "
        )),
        "{last}"
    );
    // Errors come first.
    assert!(text.starts_with("error "), "{text}");

    assert_exit(&dashcraft(&["analyze", PBIP, "--fail-on", "none"]), 0);
    assert_exit(
        &dashcraft(&[
            "analyze",
            PBIP,
            "--min-severity",
            "warning",
            "--fail-on",
            "warning",
        ]),
        2,
    );
}

#[test]
fn analyze_json_and_filters() {
    if !have_example() {
        return;
    }
    let o = dashcraft(&[
        "analyze",
        PBIP,
        "--json",
        "--rule",
        "AVOID_FLOATING_POINT_DATA_TYPES",
        "--rule",
        "UNNECESSARY_MEASURES",
    ]);
    // Warning and info findings only: the default `--fail-on error` passes.
    assert_exit(&o, 0);
    let v = json(&o);
    assert_eq!(v["schemaVersion"], 1);
    assert_eq!(v["ok"], true);
    assert_eq!(v["path"], PBIP);
    assert_eq!(v["summary"]["rules"], 2);
    assert_eq!(v["summary"]["findings"], 6);
    let objects: Vec<_> = v["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["object"].as_str().unwrap())
        .collect();
    assert!(objects.contains(&"[Target Stretch]"), "{objects:?}");
    assert!(
        objects.contains(&"'Customers'[Lifetime Sales]"),
        "{objects:?}"
    );

    let o = dashcraft(&["analyze", PBIP, "--json", "--category", "Formatting"]);
    let v = json(&o);
    assert_eq!(v["summary"]["rules"], 15);
}

#[test]
fn analyze_runs_rule_files() {
    if !have_example() {
        return;
    }
    let dir = tmp_dir();
    let rules = dir.path().join("team.json");
    fs::write(
        &rules,
        r#"[{"ID": "TEAM_SPACES", "Name": "Table names without spaces", "Category": "Team",
             "Severity": 3, "Scope": "Table", "Expression": "Name.Contains(\" \")"},
            {"ID": "TEAM_ODD", "Name": "Odd", "Severity": 1, "Scope": "Measure",
             "Expression": "Name.Frobnicate()"},
            {"Name": "no id"}]"#,
    )
    .unwrap();
    let pbip = fixture_root().join(PBIP);
    let args = [
        "analyze",
        pbip.to_str().unwrap(),
        "--rules",
        "team.json",
        "--no-built-in",
    ];
    let o = dashcraft_in(dir.path(), &args);
    assert_exit(&o, 2);
    let text = stdout(&o);
    assert!(
        text.contains("error TEAM_SPACES [Team] Table names without spaces\n  Table: 'Web Sessions'\n  Table: 'Last Refreshed'\n"),
        "{text}"
    );
    assert!(
        text.contains("rules not fully evaluated:\n  unsupported TEAM_ODD: "),
        "{text}"
    );
    assert!(
        text.lines()
            .last()
            .unwrap()
            .ends_with(": 2 rules (1 evaluated, 0 partial, 1 unsupported, 0 skipped); 2 errors, 0 warnings, 0 infos"),
        "{text}"
    );
    assert!(
        stderr(&o).contains("team.json: rule #2 skipped"),
        "{}",
        stderr(&o)
    );

    let o = dashcraft_in(dir.path(), &[&args[..], &["--json"]].concat());
    let v = json(&o);
    assert_eq!(v["rules"][1]["status"], "unsupported");
    assert_eq!(v["rules"][1]["expression"], "Name.Frobnicate()");
    assert_eq!(v["invalidRules"][0]["index"], 2);

    fs::write(&rules, "not json").unwrap();
    let o = dashcraft_in(dir.path(), &args);
    assert_exit(&o, 1);
    assert!(stderr(&o).contains("team.json"), "{}", stderr(&o));
}
