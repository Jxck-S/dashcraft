#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use indexmap::IndexMap;
use pbi_m::preview::{PreviewCellValue, PreviewContent, PreviewOptions, parse_steps, preview_step};

#[test]
fn parses_and_previews_arbitrary_many_let_steps() {
    let src = r#"
let
    Source = #table(type table [Name = text, N = Int64.Type], {
        {"a", 1}, {"b", 2}, {"c", 3}, {"d", 4}, {"e", 5},
        {"f", 6}, {"g", 7}, {"h", 8}, {"i", 9}, {"j", 10}
    }),
    Step2 = Table.AddColumn(Source, "Double", each [N] * 2),
    Step3 = Table.AddColumn(Step2, "Triple", each [N] * 3),
    Step4 = Table.SelectRows(Step3, each [N] >= 2),
    Step5 = Table.SelectRows(Step4, each [N] <= 9),
    Step6 = Table.RenameColumns(Step5, {{"Name", "Label"}}),
    Step7 = Table.RemoveColumns(Step6, {"Triple"}),
    Step8 = Table.AddColumn(Step7, "Tag", each [Label] & "!"),
    Step9 = Table.SelectColumns(Step8, {"Label", "Double", "Tag"}),
    #"Final Step" = Table.FirstN(Step9, 6)
in
    #"Final Step"
"#;

    let steps = parse_steps(src).expect("parse steps");
    assert_eq!(steps.len(), 10);
    assert_eq!(steps[0].name, "Source");
    assert_eq!(steps[9].name, "Final Step");

    let opts = PreviewOptions {
        max_rows: 3,
        ..PreviewOptions::default()
    };
    let shared = IndexMap::new();

    // Preview step 0 (before later columns exist): Int64.Type renders as Int
    let p0 = preview_step(src, Some(0), &shared, &opts).expect("preview step 0");
    assert_eq!(p0.step_index, 0);
    assert_eq!(p0.step_name, "Source");
    let PreviewContent::Table(t0) = p0.content else {
        panic!("expected table");
    };
    assert_eq!(t0.columns.len(), 2);
    assert_eq!(t0.rows.len(), 3);
    assert_eq!(t0.rows[0][1], PreviewCellValue::Int(1));
    assert!(t0.truncated);
    assert_eq!(t0.total_rows, Some(10));

    // Preview step 9 (beyond 7 steps) via default None
    let p9 = preview_step(src, None, &shared, &opts).expect("preview final");
    assert_eq!(p9.step_index, 9);
    assert_eq!(p9.step_name, "Final Step");
    let PreviewContent::Table(t9) = p9.content else {
        panic!("expected table");
    };
    let col_names: Vec<&str> = t9.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(col_names, vec!["Label", "Double", "Tag"]);
    assert_eq!(t9.rows.len(), 3);
    assert_eq!(t9.total_rows, Some(6));
    assert_eq!(
        t9.rows[0],
        vec![
            PreviewCellValue::Text("b".into()),
            PreviewCellValue::Number(4.0),
            PreviewCellValue::Text("b!".into()),
        ]
    );
}

#[test]
fn early_steps_succeed_when_later_step_fails_and_cell_errors_stay_per_cell() {
    let src = r#"
let
    Source = #table({"A", "B"}, {{1, Number.FromText("bad")}, {2, 20}}),
    Selected = Table.SelectColumns(Source, {"B", "A"}),
    Broken = Unknown.MissingFunction(Selected)
in
    Broken
"#;
    let shared = IndexMap::new();
    let opts = PreviewOptions::default();

    let p0 = preview_step(src, Some(0), &shared, &opts).expect("step 0");
    let PreviewContent::Table(t0) = p0.content else {
        panic!("table")
    };
    assert_eq!(t0.rows.len(), 2);
    assert_eq!(t0.rows[0][0], PreviewCellValue::Number(1.0));
    assert_eq!(t0.rows[0][1], PreviewCellValue::Error);
    assert_eq!(t0.rows[1][1], PreviewCellValue::Number(20.0));
    assert_eq!(t0.cell_errors.len(), 1);
    assert_eq!(t0.cell_errors[0].row, 0);
    assert_eq!(t0.cell_errors[0].column, "B");

    let p1 = preview_step(src, Some(1), &shared, &opts).expect("step 1");
    let PreviewContent::Table(t1) = p1.content else {
        panic!("table")
    };
    assert_eq!(t1.cell_errors.len(), 1);
    assert_eq!(t1.cell_errors[0].column, "B");

    // Step 2 fails cleanly
    assert!(preview_step(src, Some(2), &shared, &opts).is_err());
    // Out of bounds index fails cleanly
    assert!(preview_step(src, Some(99), &shared, &opts).is_err());
}

#[test]
fn supports_scalar_record_list_shared_and_trailing_body() {
    let mut shared = IndexMap::new();
    shared.insert("BaseRate".into(), "1.5".into());

    let src = r#"
let
    x = 10,
    rec = [rate = BaseRate, doubled = x * 2],
    items = {1, 2, 3, 4, 5}
in
    rec[doubled] + BaseRate
"#;
    let steps = parse_steps(src).expect("steps");
    assert_eq!(steps.len(), 4);
    assert_eq!(steps[3].name, "Result");

    let opts = PreviewOptions {
        max_rows: 3,
        ..PreviewOptions::default()
    };
    let p_rec = preview_step(src, Some(1), &shared, &opts).expect("rec");
    assert!(matches!(p_rec.content, PreviewContent::Record(_)));

    let p_list = preview_step(src, Some(2), &shared, &opts).expect("list");
    match p_list.content {
        PreviewContent::List { items, truncated } => {
            assert_eq!(items.len(), 3);
            assert!(truncated);
        }
        other => panic!("expected list, got {other:?}"),
    }

    let p_final = preview_step(src, None, &shared, &opts).expect("final");
    assert_eq!(
        p_final.content,
        PreviewContent::Scalar(PreviewCellValue::Number(21.5))
    );
}
