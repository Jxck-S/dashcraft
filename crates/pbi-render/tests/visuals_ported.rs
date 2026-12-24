// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! The decomposition tree, key influencers and Gantt end to end: queried
//! from an in-memory miniature store model plus a synthetic project plan
//! (no fixture files), rendered, and summarised as one line per drawn node
//! (insta snapshots). The Microsoft samples holding these visuals (Corporate
//! Spend: a decomposition tree; Regional Sales: key influencers and a
//! decomposition tree) render through them without errors.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod acme_support;
mod query_support;

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;

use arrow::array::{ArrayRef, Float64Array, Int64Array, StringArray, TimestampMicrosecondArray};
use arrow::record_batch::RecordBatch;
use pbi_engine::Value;
use pbi_model::{
    AggregationFunction, Column, DataType, FieldExpr, Page, PropValue, Report, Table, Visual,
};
use pbi_render::dataview::DataView;
use pbi_render::layout::{VisualFrame, VisualHeader};
use pbi_render::png::{PngOptions, render_png};
use pbi_render::query::{InteractionState, QueryEnv, QueryLimits};
use pbi_render::scene::{Color, Group, Insets, Node, Paint, Rect, Scene, Stroke};
use pbi_render::svg::{SvgOptions, to_svg};
use pbi_render::text::FontBook;
use pbi_render::theme::ThemeResolver;
use pbi_render::visuals::{VisualCtx, render_visual};
use query_support::{col, env_with, measure, model, projection};
use serde_json::{Value as Json, json};

// ---------------------------------------------------------------------------
// The synthetic plan: Build (Design, Code) and Launch (Review, Ship)
// ---------------------------------------------------------------------------

fn micros(y: i64, m: u32, d: u32) -> Option<i64> {
    match Value::date(y, m, d) {
        Some(Value::DateTime(us)) => Some(us),
        _ => None,
    }
}

/// The miniature store model plus `Plan` (Phase, Task, Start, End, Done,
/// Days, Owner).
fn env() -> QueryEnv {
    let mut m = model();
    let mut plan = Table::new("Plan");
    for (c, dt) in [
        ("Phase", DataType::String),
        ("Task", DataType::String),
        ("Start", DataType::DateTime),
        ("End", DataType::DateTime),
        ("Done", DataType::Double),
        ("Days", DataType::Int64),
        ("Owner", DataType::String),
    ] {
        plan.columns.push(Column::data(c, dt));
    }
    m.tables.push(plan);
    let strings = |v: &[&str]| -> ArrayRef { Arc::new(StringArray::from(v.to_vec())) };
    let batch = RecordBatch::try_from_iter([
        ("Phase", strings(&["Build", "Build", "Launch", "Launch"])),
        ("Task", strings(&["Design", "Code", "Review", "Ship"])),
        (
            "Start",
            Arc::new(TimestampMicrosecondArray::from(vec![
                micros(2025, 1, 6),
                micros(2025, 2, 3),
                micros(2025, 4, 1),
                micros(2025, 4, 7),
            ])) as ArrayRef,
        ),
        (
            "End",
            Arc::new(TimestampMicrosecondArray::from(vec![
                micros(2025, 1, 31),
                micros(2025, 3, 28),
                None,
                micros(2025, 4, 30),
            ])) as ArrayRef,
        ),
        (
            "Done",
            Arc::new(Float64Array::from(vec![1.0, 0.4, 0.0, 0.0])) as ArrayRef,
        ),
        (
            "Days",
            Arc::new(Int64Array::from(vec![25, 53, 0, 23])) as ArrayRef,
        ),
        ("Owner", strings(&["Ann", "Bob", "Ann", "Cy"])),
    ])
    .unwrap();
    env_with(m, vec![("Plan".to_owned(), batch)])
}

fn visual(visual_type: &str, projections: Vec<pbi_model::Projection>, objects: Json) -> Visual {
    Visual {
        name: "v1".into(),
        visual_type: visual_type.into(),
        projections,
        objects,
        ..Visual::default()
    }
}

fn query(env: &QueryEnv, v: &Visual) -> DataView {
    let page = Page {
        name: "p1".into(),
        display_name: "Page 1".into(),
        visuals: vec![v.clone()],
        ..Page::default()
    };
    let report = Report {
        name: "r".into(),
        pages: vec![page],
        ..Report::default()
    };
    let page = &report.pages[0];
    env.query_visual(
        &report,
        page,
        &page.visuals[0],
        &InteractionState::new(),
        &QueryLimits::default(),
    )
    .unwrap_or_else(|e| panic!("{}: {e:?}", v.visual_type))
}

fn lit(raw: &str) -> Json {
    json!({"expr": {"Literal": {"Value": raw}}})
}

fn agg(table: &str, column: &str, f: AggregationFunction) -> FieldExpr {
    FieldExpr::aggregation(col(table, column), f)
}

// ---------------------------------------------------------------------------
// Rendering and the node summary
// ---------------------------------------------------------------------------

fn frame(visual_type: &str, w: f64, h: f64) -> VisualFrame {
    let r = Rect::new(0.0, 0.0, w, h);
    VisualFrame {
        name: "v1".into(),
        visual_type: visual_type.into(),
        is_group: false,
        parent_group: None,
        z: 0.0,
        tab_order: None,
        outer: r,
        inner: r,
        content: r,
        padding: Insets::ZERO,
        radius: 0.0,
        title: None,
        subtitle: None,
        background: None,
        border: None,
        drop_shadow: None,
        header: VisualHeader::default(),
        hidden: false,
    }
}

fn render(v: &Visual, dv: &DataView, w: f64, h: f64) -> Group {
    let f = frame(&v.visual_type, w, h);
    let theme = ThemeResolver::default();
    let state = InteractionState::new();
    let data = Ok(dv.clone());
    let ctx = VisualCtx {
        frame: &f,
        visual: v,
        theme: &theme,
        fonts: FontBook::shared(),
        data: Some(&data),
        state: &state,
        nav: &pbi_render::visuals::navigator::EMPTY,
    };
    render_visual(&ctx).unwrap_or_default()
}

fn scene_of(g: &Group, w: f64, h: f64) -> Scene {
    let mut scene = Scene::new(w, h);
    scene.root.push(g.clone());
    scene
}

/// Writes a PNG preview under `target/tmp/visuals-ported/` for reviewing
/// snapshot changes by eye (scratch output, never committed).
fn preview(name: &str, g: &Group, w: f64, h: f64) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp/visuals-ported");
    let opts = PngOptions {
        scale: 2.0,
        background: Some(Color::WHITE),
    };
    if std::fs::create_dir_all(&dir).is_ok()
        && let Ok(png) = render_png(&scene_of(g, w, h), &opts)
    {
        let _ = std::fs::write(dir.join(format!("{name}.png")), png);
    }
}

fn n(v: f64) -> String {
    let r = (v * 10.0).round() / 10.0;
    if r == 0.0 {
        "0".to_owned()
    } else {
        format!("{r}")
    }
}

fn rect(r: &Rect) -> String {
    format!("{},{} {}x{}", n(r.x), n(r.y), n(r.width), n(r.height))
}

fn paint(p: &Option<Paint>) -> String {
    match p {
        Some(p) if p.opacity < 1.0 => format!(" fill {} @{}", p.color.to_hex(), n(p.opacity)),
        Some(p) => format!(" fill {}", p.color.to_hex()),
        None => String::new(),
    }
}

fn stroke(s: &Option<Stroke>) -> String {
    match s {
        Some(s) => {
            let mut out = format!(" stroke {} {}", s.color.to_hex(), n(s.width));
            if s.opacity < 1.0 {
                write!(out, " @{}", n(s.opacity)).unwrap();
            }
            if !s.dash.is_empty() {
                let dash: Vec<String> = s.dash.iter().map(|d| n(*d)).collect();
                write!(out, " dash {}", dash.join(",")).unwrap();
            }
            out
        }
        None => String::new(),
    }
}

/// One line per node, indented by group depth.
fn dump(g: &Group) -> String {
    fn walk(g: &Group, depth: usize, out: &mut String) {
        let pad = "  ".repeat(depth);
        let mut head = format!("{pad}group");
        if let Some(c) = &g.class {
            write!(head, " .{c}").unwrap();
        }
        if let Some(t) = &g.transform {
            write!(head, " translate {},{}", n(t.e), n(t.f)).unwrap();
        }
        if let Some(c) = &g.clip {
            write!(head, " clip {}", rect(&c.rect)).unwrap();
        }
        if g.opacity < 1.0 {
            write!(head, " @{}", n(g.opacity)).unwrap();
        }
        writeln!(out, "{head}").unwrap();
        for c in &g.children {
            match c {
                Node::Group(child) => walk(child, depth + 1, out),
                Node::Rect(r) => {
                    let radius = if r.radius > 0.0 {
                        format!(" r{}", n(r.radius))
                    } else {
                        String::new()
                    };
                    writeln!(
                        out,
                        "{pad}  rect {}{radius}{}{}",
                        rect(&r.rect),
                        paint(&r.fill),
                        stroke(&r.stroke)
                    )
                    .unwrap();
                }
                Node::Line(l) => writeln!(
                    out,
                    "{pad}  line {},{} {},{}{}",
                    n(l.x1),
                    n(l.y1),
                    n(l.x2),
                    n(l.y2),
                    stroke(&Some(l.stroke.clone()))
                )
                .unwrap(),
                Node::Path(p) => writeln!(
                    out,
                    "{pad}  path {}{}{}",
                    p.d.bounds().map(|b| rect(&b)).unwrap_or_default(),
                    paint(&p.fill),
                    stroke(&p.stroke)
                )
                .unwrap(),
                Node::Text(t) => writeln!(
                    out,
                    "{pad}  text {:?} {},{} {:?} {}pt {}{}{}",
                    t.text,
                    n(t.x),
                    n(t.y),
                    t.anchor,
                    n(t.style.size_pt),
                    t.style.color.to_hex(),
                    if t.style.weight >= 600 { " bold" } else { "" },
                    if t.style.italic { " italic" } else { "" },
                )
                .unwrap(),
                Node::Image(_) => writeln!(out, "{pad}  image").unwrap(),
            }
        }
    }
    let mut out = String::new();
    walk(g, 0, &mut out);
    out
}

fn texts(g: &Group) -> Vec<String> {
    fn walk(g: &Group, out: &mut Vec<String>) {
        for c in &g.children {
            match c {
                Node::Text(t) => out.push(t.text.clone()),
                Node::Group(child) => walk(child, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(g, &mut out);
    out
}

/// Renders twice (same SVG), writes the preview and returns the summary.
fn check(name: &str, v: &Visual, dv: &DataView, w: f64, h: f64) -> Group {
    let g = render(v, dv, w, h);
    let a = to_svg(&scene_of(&g, w, h), &SvgOptions::default());
    let b = to_svg(
        &scene_of(&render(v, dv, w, h), w, h),
        &SvgOptions::default(),
    );
    assert!(a == b, "{name}: non-deterministic SVG");
    preview(name, &g, w, h);
    insta::assert_snapshot!(name, dump(&g));
    g
}

// ---------------------------------------------------------------------------
// Decomposition tree
// ---------------------------------------------------------------------------

/// Staff by Region (Central selected), then by Format (Outlet selected
/// with `deeper`), then `third`.
fn decomp_visual(deeper: bool, third: Option<Json>) -> Visual {
    let mut v = visual(
        "decompositionTreeVisual",
        vec![
            projection("Analyze", measure("Staff Sum")),
            projection("ExplainBy", col("Stores", "Region")),
            projection("ExplainBy", col("Stores", "Format")),
            projection("ExplainBy", col("Stores", "Size")),
        ],
        Json::Null,
    );
    let mut levels = vec![
        json!({"queryRefs": ["Stores.Region"], "isPinned": true}),
        json!({"queryRefs": ["Stores.Format"], "isPinned": true}),
    ];
    levels.extend(third);
    let toggled = |value: &str, children: Vec<Json>| {
        json!({
            "identityValues": [{"Literal": {"Value": value}}],
            "isToggled": true,
            "children": children
        })
    };
    let central = if deeper {
        toggled("'Central'", vec![toggled("'Outlet'", Vec::new())])
    } else {
        toggled("'Central'", Vec::new())
    };
    let state = json!([{
        "roles": ["ExplainBy"],
        "levels": levels,
        "root": {"children": [central]}
    }]);
    v.extra
        .insert("expansionStates".into(), PropValue::from(state));
    v
}

#[test]
fn decomposition_tree_follows_the_saved_path() {
    let env = env();
    let v = decomp_visual(false, None);
    let dv = query(&env, &v);
    assert!(dv.decomp.is_some(), "{dv:?}");
    let tree = dv.decomp.as_ref().unwrap();
    assert_eq!(tree.root.formatted, "100");
    assert_eq!(tree.levels.len(), 2);
    let members = |i: usize| -> Vec<(String, String)> {
        tree.levels[i]
            .nodes
            .iter()
            .map(|n| (n.member.formatted.clone(), n.value.formatted.clone()))
            .collect()
    };
    let pairs = |v: &[(&str, &str)]| -> Vec<(String, String)> {
        v.iter()
            .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
            .collect()
    };
    assert_eq!(
        members(0),
        pairs(&[("Central", "60"), ("West", "30"), ("East", "10")])
    );
    assert_eq!(tree.levels[0].selected, Some(0));
    // Central's stores by format; S5 has no format and no staff, and a
    // member whose value is BLANK is not shown
    assert_eq!(members(1), pairs(&[("Outlet", "40"), ("Flagship", "20")]));
    assert_eq!(tree.levels[1].selected, None);
    assert_eq!(tree.unused, 1);

    let g = check("decomposition_tree", &v, &dv, 900.0, 420.0);
    let t = texts(&g);
    for want in [
        "Staff Sum",
        "100",
        "Region",
        "Central",
        "60",
        "Format",
        "Outlet",
        "40",
    ] {
        assert!(t.iter().any(|x| x == want), "{want}: {t:?}");
    }
}

#[test]
fn decomposition_tree_ai_split_is_labelled_and_warned() {
    let env = env();
    let v = decomp_visual(
        true,
        Some(json!({
            "isPinned": true,
            "AIInformation": {"method": "MaxSplit"}
        })),
    );
    let dv = query(&env, &v);
    let tree = dv.decomp.as_ref().unwrap();
    assert_eq!(tree.levels.len(), 3);
    assert_eq!(tree.levels[1].selected, Some(0));
    // the AI level splits Central / Outlet by the one field left and, with
    // no saved member, selects its highest
    let ai = &tree.levels[2];
    assert!(ai.ai.is_some());
    assert_eq!(ai.nodes.len(), 1);
    assert_eq!(ai.nodes[0].member.formatted, "Large");
    assert_eq!((ai.selected, ai.auto), (Some(0), true));
    assert_eq!(tree.unused, 0);
    assert!(!dv.warnings.is_empty(), "the AI split is DashCraft's own");
    let g = check("decomposition_tree_ai", &v, &dv, 900.0, 420.0);
    let t = texts(&g);
    assert!(t.iter().any(|x| x == "Size"), "{t:?}");
}

// ---------------------------------------------------------------------------
// Key influencers
// ---------------------------------------------------------------------------

#[test]
fn key_influencers_draw_the_frame_without_statistics() {
    let env = env();
    let v = visual(
        "keyDriversVisual",
        vec![
            projection("Target", measure("Staff Sum")),
            projection("ExplainBy", col("Stores", "Region")),
            projection("ExplainBy", col("Stores", "Format")),
        ],
        json!({"keyDrivers": [{"properties": {"numericTargetSelectedKind": lit("1D")}}]}),
    );
    let dv = query(&env, &v);
    let g = check("key_influencers", &v, &dv, 700.0, 420.0);
    let t = texts(&g);
    for want in [
        "Key influencers",
        "Top segments",
        "Decrease",
        "Region, Format",
    ] {
        assert!(t.iter().any(|x| x == want), "{want}: {t:?}");
    }
    assert!(
        t.iter().any(|x| x.starts_with("What drives Staff Sum to")),
        "{t:?}"
    );
    // no invented numbers: only the fields and the fixed texts
    assert!(
        !t.iter().any(|x| x.chars().any(|c| c.is_ascii_digit())),
        "{t:?}"
    );
}

// ---------------------------------------------------------------------------
// Gantt
// ---------------------------------------------------------------------------

#[test]
fn gantt_draws_categories_bars_progress_and_a_milestone() {
    let env = env();
    let v = visual(
        "ganttChart",
        vec![
            projection("Category", col("Plan", "Phase")),
            projection("Task", col("Plan", "Task")),
            projection("StartDate", col("Plan", "Start")),
            projection("EndDate", col("Plan", "End")),
            projection("Progress", agg("Plan", "Done", AggregationFunction::Sum)),
            projection("Columns", col("Plan", "Owner")),
        ],
        Json::Null,
    );
    let dv = query(&env, &v);
    let table = dv.table.as_ref().unwrap();
    assert_eq!(table.rows.len(), 4);
    let g = check("gantt", &v, &dv, 900.0, 260.0);
    let t = texts(&g);
    for want in [
        "Task", "Owner", "Build", "Launch", "Design", "Code", "Review", "Ship", "Ann", "Jan", "Apr",
    ] {
        assert!(t.iter().any(|x| x == want), "{want}: {t:?}");
    }
}

#[test]
fn mit_gantt_reads_its_own_roles_and_formatting() {
    let env = env();
    let v = visual(
        "Gantt1448688115699",
        vec![
            projection("Parent", col("Plan", "Phase")),
            projection("Task", col("Plan", "Task")),
            projection("StartDate", col("Plan", "Start")),
            projection("Duration", agg("Plan", "Days", AggregationFunction::Sum)),
            projection("Completion", agg("Plan", "Done", AggregationFunction::Sum)),
        ],
        json!({
            "general": [{"properties": {"durationUnit": lit("'day'")}}],
            "taskConfig": [{"properties": {"fill": {"solid": {"color": lit("'#E66C37'")}}}}],
            "taskLabels": [{"properties": {"width": lit("160D")}}]
        }),
    );
    let dv = query(&env, &v);
    let g = check("gantt_mit", &v, &dv, 800.0, 220.0);
    let t = texts(&g);
    for want in ["Build", "Design", "Review", "Ship"] {
        assert!(t.iter().any(|x| x == want), "{want}: {t:?}");
    }
    let svg = to_svg(&scene_of(&g, 800.0, 220.0), &SvgOptions::default());
    assert!(svg.contains("#E66C37"), "taskConfig.fill colours the bars");
}

// ---------------------------------------------------------------------------
// Microsoft samples (committed; SKIP when missing)
// ---------------------------------------------------------------------------

fn class_count(g: &Group, class: &str) -> usize {
    let own = usize::from(g.class.as_deref() == Some(class));
    own + g
        .children
        .iter()
        .map(|c| match c {
            Node::Group(child) => class_count(child, class),
            _ => 0,
        })
        .sum::<usize>()
}

/// Renders every page of the sample and counts the groups of `classes`
/// and the visuals of `types` drawn with an error.
fn sample_counts(file: &str, types: &[&str], classes: &[&str]) -> Option<(Vec<usize>, usize)> {
    let session = acme_support::open_sample(file)?;
    let report = &session.document().reports[0];
    let mut counts = vec![0; classes.len()];
    let mut errors = 0;
    for page in &report.pages {
        let rendered = acme_support::render(&session, 0, page);
        for (k, class) in classes.iter().enumerate() {
            counts[k] += class_count(&rendered.scene.root, class);
        }
        errors += rendered
            .visuals
            .iter()
            .filter(|v| types.contains(&v.visual_type.as_str()) && v.error.is_some())
            .count();
    }
    Some((counts, errors))
}

#[test]
fn corporate_spend_draws_its_decomposition_tree() {
    let Some((counts, errors)) = sample_counts(
        "samples/microsoft/Corporate Spend.pbix",
        &["decompositionTreeVisual"],
        &["pbi-decomposition-tree"],
    ) else {
        return;
    };
    assert_eq!(counts, [1]);
    assert_eq!(errors, 0);
}

#[test]
fn regional_sales_draws_key_influencers_and_a_decomposition_tree() {
    let Some((counts, errors)) = sample_counts(
        "samples/microsoft/Regional Sales Sample.pbix",
        &["decompositionTreeVisual", "keyDriversVisual"],
        &["pbi-decomposition-tree", "pbi-key-influencers"],
    ) else {
        return;
    };
    assert_eq!(counts, [1, 3]);
    assert_eq!(errors, 0);
}
