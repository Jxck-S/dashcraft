//! Strict TDD coverage for `pbi-model` report wells and reversible authoring commands.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use pbi_model::{
    AddPage, AddVisual, AddVisualField, ChangeVisualType, Column, CommandError, DeletePage,
    DeleteVisual, Document, FieldExpr, History, InteractionKind, Measure, Model, MoveVisualField,
    Page, Position, RemoveVisualField, RenamePage, Report, SortDirection, SortItem, Table, Visual,
    VisualInteraction, is_valid_pbir_name, wells_for_visual_type,
};

fn fixture_doc() -> Document {
    let mut doc = Document {
        model: Some(Model {
            tables: vec![Table {
                name: "Sales".into(),
                columns: vec![
                    Column {
                        name: "Region".into(),
                        ..Column::default()
                    },
                    Column {
                        name: "Category".into(),
                        ..Column::default()
                    },
                    Column {
                        name: "Segment".into(),
                        ..Column::default()
                    },
                ],
                measures: vec![
                    Measure {
                        name: "Revenue".into(),
                        expression: "SUM(Sales[Amount])".into(),
                        ..Measure::default()
                    },
                    Measure {
                        name: "Cost".into(),
                        expression: "SUM(Sales[Cost])".into(),
                        ..Measure::default()
                    },
                ],
                ..Table::default()
            }],
            ..Model::default()
        }),
        reports: vec![Report {
            name: "Main".into(),
            active_page: Some("page1".into()),
            pages: vec![Page {
                name: "page1".into(),
                display_name: "Overview".into(),
                visuals: vec![
                    Visual {
                        name: "v1".into(),
                        visual_type: "clusteredColumnChart".into(),
                        position: Position {
                            x: 10.0,
                            y: 20.0,
                            width: 400.0,
                            height: 300.0,
                            ..Position::default()
                        },
                        ..Visual::default()
                    },
                    Visual {
                        name: "v2".into(),
                        visual_type: "card".into(),
                        ..Visual::default()
                    },
                ],
                visual_interactions: vec![VisualInteraction {
                    source: "v1".into(),
                    target: "v2".into(),
                    kind: InteractionKind::DataFilter,
                }],
                ..Page::default()
            }],
            ..Report::default()
        }],
        ..Document::default()
    };
    doc.assign_ids();
    doc
}

fn col(table: &str, name: &str) -> FieldExpr {
    FieldExpr::column(table, name)
}

fn measure(table: &str, name: &str) -> FieldExpr {
    FieldExpr::measure(table, name)
}

#[test]
fn well_catalog_covers_core_and_non_data_visuals() {
    let chart = wells_for_visual_type("clusteredColumnChart");
    assert_eq!(
        chart.iter().map(|w| w.role).collect::<Vec<_>>(),
        vec!["Category", "Series", "Y"]
    );
    assert!(wells_for_visual_type("textbox").is_empty());
    assert!(wells_for_visual_type("group").is_empty());
    assert_eq!(wells_for_visual_type("card")[0].max_fields, 1);
    assert!(!wells_for_visual_type("slicer")[0].accepts_measures);
}

#[test]
fn chart_series_and_multi_y_are_mutually_exclusive_with_undo() {
    let mut doc = fixture_doc();
    let mut history = History::new();
    let visual = doc.reports[0].pages[0].visuals[0].id;

    // Add 2 measures to Y; first succeeds cleanly, second coexists in Y.
    history
        .execute(
            &mut doc,
            AddVisualField {
                visual,
                role: "Y".into(),
                field: measure("Sales", "Revenue"),
                index: None,
            },
        )
        .unwrap();
    history
        .execute(
            &mut doc,
            AddVisualField {
                visual,
                role: "Y".into(),
                field: measure("Sales", "Cost"),
                index: None,
            },
        )
        .unwrap();
    assert_eq!(doc.reports[0].pages[0].visuals[0].projections.len(), 2);

    // Adding Series truncates Y to its first field.
    history
        .execute(
            &mut doc,
            AddVisualField {
                visual,
                role: "Series".into(),
                field: col("Sales", "Region"),
                index: None,
            },
        )
        .unwrap();
    let v = &doc.reports[0].pages[0].visuals[0];
    assert_eq!(v.projections_for("Y").count(), 1);
    assert_eq!(v.projections_for("Series").count(), 1);

    // Adding a second Y removes Series.
    let before_second_y = doc.clone();
    history
        .execute(
            &mut doc,
            AddVisualField {
                visual,
                role: "Y".into(),
                field: measure("Sales", "Cost"),
                index: None,
            },
        )
        .unwrap();
    let v = &doc.reports[0].pages[0].visuals[0];
    assert_eq!(v.projections_for("Y").count(), 2);
    assert_eq!(v.projections_for("Series").count(), 0);

    // Undo restores Series + single Y identically.
    history.undo(&mut doc).unwrap();
    assert_eq!(doc, before_second_y);
    history.redo(&mut doc).unwrap();
    assert_eq!(
        doc.reports[0].pages[0].visuals[0]
            .projections_for("Series")
            .count(),
        0
    );
}

#[test]
fn well_constraints_refuse_invalid_binds_and_replace_single_slots() {
    let mut doc = fixture_doc();
    let mut history = History::new();
    let chart = doc.reports[0].pages[0].visuals[0].id;
    let card = doc.reports[0].pages[0].visuals[1].id;

    // Measures refused on column-only wells.
    let before = doc.clone();
    let err = history
        .execute(
            &mut doc,
            AddVisualField {
                visual: chart,
                role: "Category".into(),
                field: measure("Sales", "Revenue"),
                index: None,
            },
        )
        .unwrap_err();
    assert!(matches!(err, CommandError::Rejected(_)));
    assert_eq!(doc, before);

    // Duplicate column refused in Category.
    history
        .execute(
            &mut doc,
            AddVisualField {
                visual: chart,
                role: "Category".into(),
                field: col("Sales", "region"),
                index: None,
            },
        )
        .unwrap();
    // Case-insensitive resolution stored canonical casing from model.
    assert_eq!(
        doc.reports[0].pages[0].visuals[0].projections[0].field,
        col("Sales", "Region")
    );
    let err = history
        .execute(
            &mut doc,
            AddVisualField {
                visual: chart,
                role: "Category".into(),
                field: col("Sales", "Region"),
                index: None,
            },
        )
        .unwrap_err();
    assert!(matches!(err, CommandError::Rejected(_)));

    // Single-slot well (card Values) replaces existing field.
    history
        .execute(
            &mut doc,
            AddVisualField {
                visual: card,
                role: "Values".into(),
                field: measure("Sales", "Revenue"),
                index: None,
            },
        )
        .unwrap();
    history
        .execute(
            &mut doc,
            AddVisualField {
                visual: card,
                role: "Values".into(),
                field: measure("Sales", "Cost"),
                index: None,
            },
        )
        .unwrap();
    assert_eq!(doc.reports[0].pages[0].visuals[1].projections.len(), 1);
    assert_eq!(
        doc.reports[0].pages[0].visuals[1].projections[0].field,
        measure("Sales", "Cost")
    );
}

#[test]
fn move_remove_change_type_manage_wells_and_sort_with_exact_undo() {
    let mut doc = fixture_doc();
    let mut history = History::new();
    let chart = doc.reports[0].pages[0].visuals[0].id;

    history
        .execute(
            &mut doc,
            AddVisualField {
                visual: chart,
                role: "Category".into(),
                field: col("Sales", "Region"),
                index: None,
            },
        )
        .unwrap();
    history
        .execute(
            &mut doc,
            AddVisualField {
                visual: chart,
                role: "Y".into(),
                field: measure("Sales", "Revenue"),
                index: None,
            },
        )
        .unwrap();
    history
        .execute(
            &mut doc,
            AddVisualField {
                visual: chart,
                role: "Y".into(),
                field: measure("Sales", "Cost"),
                index: None,
            },
        )
        .unwrap();
    doc.reports[0].pages[0].visuals[0].sort = vec![SortItem {
        field: measure("Sales", "Revenue"),
        direction: SortDirection::Descending,
    }];

    // Move within Y preserves sort on Revenue.
    history
        .execute(
            &mut doc,
            MoveVisualField {
                visual: chart,
                role: "Y".into(),
                index: 0,
                to_role: None,
                to_index: Some(1),
            },
        )
        .unwrap();
    assert_eq!(
        doc.reports[0].pages[0].visuals[0]
            .projections_for("Y")
            .map(|p| p.field.property().unwrap())
            .collect::<Vec<_>>(),
        vec!["Cost", "Revenue"]
    );
    assert_eq!(doc.reports[0].pages[0].visuals[0].sort.len(), 1);

    // Removing Revenue prunes its sort entry.
    history
        .execute(
            &mut doc,
            RemoveVisualField {
                visual: chart,
                role: "Y".into(),
                index: 1,
            },
        )
        .unwrap();
    assert!(doc.reports[0].pages[0].visuals[0].sort.is_empty());

    // Changing chart to card keeps no incompatible roles (Category/Y dropped).
    let before_change = doc.clone();
    history
        .execute(
            &mut doc,
            ChangeVisualType {
                visual: chart,
                visual_type: "textbox".into(),
            },
        )
        .unwrap();
    assert!(doc.reports[0].pages[0].visuals[0].projections.is_empty());
    history.undo(&mut doc).unwrap();
    assert_eq!(doc, before_change);
}

#[test]
fn page_and_visual_lifecycle_commands_undo_and_redo_losslessly() {
    let mut doc = fixture_doc();
    let orig = doc.clone();
    let mut history = History::new();
    let report = doc.reports[0].id;
    let p1 = doc.reports[0].pages[0].id;
    let v1 = doc.reports[0].pages[0].visuals[0].id;

    // Cannot delete the last remaining page.
    assert!(matches!(
        history.execute(&mut doc, DeletePage { page: p1 }),
        Err(CommandError::Rejected(_))
    ));
    assert_eq!(doc, orig);

    // Add page 2, rename page 1, delete visual 1 (cleaning interaction), add visual 3.
    history
        .execute(
            &mut doc,
            AddPage {
                report,
                page: Page {
                    name: "page2".into(),
                    display_name: "Details".into(),
                    ..Page::default()
                },
                index: None,
            },
        )
        .unwrap();
    history
        .execute(
            &mut doc,
            RenamePage {
                page: p1,
                display_name: "Executive Summary".into(),
            },
        )
        .unwrap();
    history
        .execute(&mut doc, DeleteVisual { visual: v1 })
        .unwrap();
    assert!(doc.reports[0].pages[0].visual_interactions.is_empty());

    history
        .execute(
            &mut doc,
            AddVisual {
                page: p1,
                visual: Visual {
                    name: "v3".into(),
                    visual_type: "tableEx".into(),
                    ..Visual::default()
                },
                index: None,
            },
        )
        .unwrap();
    let p2 = doc.reports[0].pages[1].id;
    history.execute(&mut doc, DeletePage { page: p1 }).unwrap();
    assert_eq!(doc.reports[0].pages.len(), 1);
    assert_eq!(doc.reports[0].pages[0].id, p2);
    let after_edits = doc.clone();

    // Undo everything back to the original content (ids stay monotonic).
    for _ in 0..5 {
        history.undo(&mut doc).unwrap();
    }
    assert_eq!(doc.model, orig.model);
    assert_eq!(doc.reports, orig.reports);
    assert!(!history.is_dirty());

    // Redo restores exact IDs and structure.
    for _ in 0..5 {
        history.redo(&mut doc).unwrap();
    }
    assert_eq!(doc, after_edits);
}

#[test]
fn added_pages_and_visuals_get_fresh_distinct_ids_and_safe_names() {
    let mut doc = fixture_doc();
    let mut history = History::new();
    let report = doc.reports[0].id;
    let p1 = doc.reports[0].pages[0].id;
    // A copied page still carries the IDs of the objects it was copied from.
    let mut copy = doc.reports[0].pages[0].clone();
    copy.name = "copy".into();
    copy.display_name = "Copy".into();
    copy.filters.push(pbi_model::Filter::default());
    history
        .execute(
            &mut doc,
            AddPage {
                report,
                page: copy,
                index: None,
            },
        )
        .unwrap();
    let mut ids = Vec::new();
    for page in &doc.reports[0].pages {
        ids.push(page.id);
        ids.extend(page.filters.iter().map(|f| f.id));
        for v in &page.visuals {
            ids.push(v.id);
            ids.extend(v.filters.iter().map(|f| f.id));
        }
    }
    let unique: std::collections::HashSet<_> = ids.iter().collect();
    assert_eq!(unique.len(), ids.len(), "duplicate object IDs: {ids:?}");
    assert!(ids.iter().all(|id| id.is_assigned()));

    for bad in [
        "",
        "../x",
        "a/b",
        "a b",
        "CON",
        "lpt1",
        "é",
        &"x".repeat(51),
    ] {
        assert!(!is_valid_pbir_name(bad), "{bad:?} accepted");
        let added = history.execute(
            &mut doc,
            AddVisual {
                page: p1,
                visual: Visual {
                    name: bad.to_owned(),
                    visual_type: "card".into(),
                    ..Visual::default()
                },
                index: None,
            },
        );
        assert!(
            matches!(added, Err(CommandError::InvalidName(_))),
            "{bad:?}"
        );
    }
    assert!(is_valid_pbir_name("ReportSection_1-a"));
    assert!(is_valid_pbir_name("f7a9c9413fef68532313"));
}
