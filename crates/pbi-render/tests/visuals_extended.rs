// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! DashCraft's own visual types (`dashcraft…`) end to end: queried from an
//! in-memory synthetic model (no fixture files), rendered, and summarised as
//! one line per drawn node (insta snapshots); then each type on hostile
//! data (no rows, BLANKs, huge and negative values) and formatting.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod extended_support;
mod query_support;

use std::fmt::Write as _;
use std::path::PathBuf;

use extended_support::{DAYS, PRODUCTS, REGIONS, c, env, m, objects, query, visual};
use pbi_model::{FieldExpr, Visual};
use pbi_render::dataview::DataView;
use pbi_render::layout::{VisualFrame, VisualHeader};
use pbi_render::png::{PngOptions, render_png};
use pbi_render::query::InteractionState;
use pbi_render::scene::{Color, Group, Insets, Node, Paint, Rect, Scene, Stroke};
use pbi_render::svg::{SvgOptions, to_svg};
use pbi_render::text::FontBook;
use pbi_render::theme::ThemeResolver;
use pbi_render::visuals::{VisualCtx, render_visual};
use serde_json::Value as Json;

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

/// Writes a PNG preview under `target/tmp/visuals-extended/` for reviewing
/// snapshot changes by eye (scratch output, never committed).
fn preview(name: &str, g: &Group, w: f64, h: f64) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp/visuals-extended");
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

/// Counts the drawn shapes (rects, lines, paths).
fn shapes(g: &Group) -> usize {
    g.children
        .iter()
        .map(|c| match c {
            Node::Group(child) => shapes(child),
            Node::Rect(_) | Node::Line(_) | Node::Path(_) => 1,
            _ => 0,
        })
        .sum()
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

/// The class of the outer group (`pbi-dashcraft-…`, or the no-data note's).
fn class(g: &Group) -> String {
    g.class.clone().unwrap_or_default()
}

// ---------------------------------------------------------------------------
// The visuals on the synthetic data
// ---------------------------------------------------------------------------

#[test]
fn histogram_counts_amounts_in_bins() {
    let env = env();
    let v = visual(
        "dashcraftHistogram",
        vec![
            ("values", c("Sales", "Amount")),
            ("frequency", m("Row Count")),
        ],
        objects(&[
            ("bins", "count", "12D"),
            ("bins", "curve", "true"),
            ("labels", "show", "true"),
            ("axis", "title", "true"),
        ]),
    );
    let dv = query(&env, &v);
    let g = check("histogram", &v, &dv, 480.0, 280.0);
    assert_eq!(class(&g), "pbi-dashcraft-histogram");
    // the labels add up to every row
    let total: f64 = texts(&g)
        .iter()
        .filter_map(|t| t.parse::<f64>().ok())
        .filter(|v| v.fract() == 0.0 && *v < 200.0)
        .sum();
    assert!(total >= DAYS as f64, "{:?}", texts(&g));
    assert!(texts(&g).contains(&"Amount".to_owned()));
}

#[test]
fn bullet_chart_shows_value_target_and_bands() {
    let env = env();
    let v = visual(
        "dashcraftBulletChart",
        vec![
            ("category", c("Sales", "Region")),
            ("value", m("Total Amount")),
            ("target", m("Total Target")),
        ],
        objects(&[("labels", "show", "true")]),
    );
    let dv = query(&env, &v);
    let g = check("bullet", &v, &dv, 480.0, 240.0);
    for r in REGIONS {
        assert!(texts(&g).contains(&r.to_owned()), "{r}");
    }
    let v = visual(
        "dashcraftBulletChart",
        vec![
            ("category", c("Sales", "Product")),
            ("value", m("Total Amount")),
            ("target", m("Total Target")),
            ("bands", m("Total Cost")),
        ],
        objects(&[
            ("style", "vertical", "true"),
            ("bands", "color", "'#808080'"),
        ]),
    );
    let dv = query(&env, &v);
    check("bullet_vertical", &v, &dv, 420.0, 260.0);
}

#[test]
fn box_plot_summarises_days_per_region() {
    let env = env();
    let v = visual(
        "dashcraftBoxPlot",
        vec![
            ("category", c("Sales", "Region")),
            ("sample", c("Sales", "Day")),
            ("value", m("Total Amount")),
        ],
        objects(&[("axis", "title", "true")]),
    );
    let dv = query(&env, &v);
    let g = check("box_plot", &v, &dv, 480.0, 280.0);
    assert_eq!(class(&g), "pbi-dashcraft-boxplot");
    for r in REGIONS {
        assert!(texts(&g).contains(&r.to_owned()), "{r}");
    }
    let v = visual(
        "dashcraftBoxPlot",
        vec![
            ("category", c("Sales", "Product")),
            ("sample", c("Sales", "Day")),
            ("value", m("Total Amount")),
        ],
        objects(&[
            ("box", "violin", "true"),
            ("box", "horizontal", "true"),
            ("box", "notch", "true"),
        ]),
    );
    let dv = query(&env, &v);
    check("box_plot_violin", &v, &dv, 480.0, 300.0);
}

#[test]
fn dumbbell_joins_cost_and_amount() {
    let env = env();
    let v = visual(
        "dashcraftDumbbellChart",
        vec![
            ("category", c("Sales", "Product")),
            ("start", m("Total Cost")),
            ("end", m("Total Amount")),
        ],
        Json::Null,
    );
    let dv = query(&env, &v);
    let g = check("dumbbell", &v, &dv, 480.0, 260.0);
    for p in PRODUCTS {
        assert!(texts(&g).contains(&p.to_owned()), "{p}");
    }
    let v = visual(
        "dashcraftDumbbellChart",
        vec![
            ("category", c("Sales", "Region")),
            ("start", m("Total Cost")),
            ("end", m("Total Amount")),
        ],
        objects(&[("style", "slope", "true")]),
    );
    let dv = query(&env, &v);
    check("dumbbell_slope", &v, &dv, 360.0, 300.0);
}

#[test]
fn org_chart_draws_the_tree() {
    let env = env();
    let v = visual(
        "dashcraftOrgChart",
        vec![
            ("id", c("Org", "Id")),
            ("parent", c("Org", "Parent")),
            ("label", c("Org", "Name")),
            ("value", c("Org", "Headcount")),
        ],
        Json::Null,
    );
    let dv = query(&env, &v);
    let g = check("org_chart", &v, &dv, 640.0, 320.0);
    assert!(texts(&g).iter().any(|t| t.contains("Avery")));
    assert!(texts(&g).iter().any(|t| t.contains("Indigo")));
    let v = visual(
        "dashcraftOrgChart",
        vec![
            ("id", c("Org", "Id")),
            ("parent", c("Org", "Parent")),
            ("label", c("Org", "Name")),
        ],
        objects(&[("tree", "leftToRight", "true"), ("tree", "levels", "3D")]),
    );
    let dv = query(&env, &v);
    let g = check("org_chart_left_to_right", &v, &dv, 640.0, 360.0);
    assert!(!texts(&g).iter().any(|t| t.contains("Indigo")));
}

#[test]
fn venn_diagram_counts_members_of_each_overlap() {
    let env = env();
    let v = visual(
        "dashcraftVennDiagram",
        vec![
            ("item", c("Members", "Item")),
            ("set", c("Members", "Group")),
        ],
        Json::Null,
    );
    let dv = query(&env, &v);
    let g = check("venn", &v, &dv, 480.0, 320.0);
    for s in ["Newsletter", "Loyalty", "App"] {
        assert!(texts(&g).iter().any(|t| t.contains(s)), "{s}");
    }
}

#[test]
fn marimekko_sizes_columns_by_region() {
    let env = env();
    let v = visual(
        "dashcraftMarimekkoChart",
        vec![
            ("category", c("Sales", "Region")),
            ("series", c("Sales", "Product")),
            ("value", m("Total Amount")),
        ],
        Json::Null,
    );
    let dv = query(&env, &v);
    let g = check("marimekko", &v, &dv, 520.0, 320.0);
    for r in REGIONS {
        assert!(texts(&g).iter().any(|t| t.contains(r)), "{r}");
    }
}

#[test]
fn calendar_heatmap_colours_each_day() {
    let env = env();
    let v = visual(
        "dashcraftCalendarHeatmap",
        vec![("date", c("Sales", "Day")), ("value", m("Total Amount"))],
        Json::Null,
    );
    let dv = query(&env, &v);
    let g = check("calendar", &v, &dv, 760.0, 220.0);
    assert!(shapes(&g) >= DAYS, "{}", shapes(&g));
}

#[test]
fn sankey_diagram_follows_the_flows() {
    let env = env();
    let v = visual(
        "dashcraftSankeyDiagram",
        vec![
            ("source", c("Flows", "Source")),
            ("destination", c("Flows", "Destination")),
            ("weight", c("Flows", "Weight")),
        ],
        Json::Null,
    );
    let dv = query(&env, &v);
    let g = check("sankey", &v, &dv, 560.0, 320.0);
    for s in ["Web", "Cart", "Checkout", "Paid"] {
        assert!(texts(&g).iter().any(|t| t.contains(s)), "{s}");
    }
    let v = visual(
        "dashcraftSankeyDiagram",
        vec![
            ("source", c("Flows", "Source")),
            ("destination", c("Flows", "Destination")),
            ("weight", c("Flows", "Weight")),
        ],
        objects(&[
            ("links", "colorBy", "'destination'"),
            ("labels", "show", "false"),
        ]),
    );
    let dv = query(&env, &v);
    let g = check("sankey_by_destination", &v, &dv, 400.0, 240.0);
    // only the note on the link that closes the cycle (Paid → Web)
    assert_eq!(texts(&g), vec!["1 link in a cycle not drawn".to_owned()]);
}

#[test]
fn waterfall_steps_through_variances() {
    let env = env();
    let v = visual(
        "dashcraftWaterfallChart",
        vec![
            ("category", c("Sales", "Product")),
            ("values", m("Variance")),
        ],
        Json::Null,
    );
    let dv = query(&env, &v);
    let g = check("waterfall", &v, &dv, 520.0, 300.0);
    for p in PRODUCTS {
        assert!(texts(&g).contains(&p.to_owned()), "{p}");
    }
    let v = visual(
        "dashcraftWaterfallChart",
        vec![
            ("category", c("Sales", "Region")),
            ("group", c("Sales", "Product")),
            ("values", m("Variance")),
        ],
        objects(&[("waterfall", "orientation", "'horizontal'")]),
    );
    let dv = query(&env, &v);
    check("waterfall_grouped_horizontal", &v, &dv, 520.0, 420.0);
}

#[test]
fn gauge_and_kpi_compare_amount_with_target() {
    let env = env();
    let v = visual(
        "dashcraftGaugeKpi",
        vec![("value", m("Total Amount")), ("target", m("Total Target"))],
        objects(&[("gauge", "needle", "true"), ("gauge", "ticks", "true")]),
    );
    let dv = query(&env, &v);
    let g = check("gauge_arc", &v, &dv, 360.0, 260.0);
    assert!(
        texts(&g).iter().any(|t| t.contains("vs target")),
        "{:?}",
        texts(&g)
    );
    let v = visual(
        "dashcraftGaugeKpi",
        vec![
            ("trend", c("Sales", "Month")),
            ("value", m("Total Amount")),
            ("target", m("Total Target")),
        ],
        objects(&[("gauge", "style", "'kpi'")]),
    );
    let dv = query(&env, &v);
    check("gauge_kpi", &v, &dv, 360.0, 220.0);
    let v = visual(
        "dashcraftGaugeKpi",
        vec![
            ("value", m("Total Amount")),
            ("target", m("Total Target")),
            ("multiples", c("Sales", "Region")),
        ],
        objects(&[("gauge", "style", "'bullet'")]),
    );
    let dv = query(&env, &v);
    let g = check("gauge_multiples", &v, &dv, 560.0, 300.0);
    for r in REGIONS {
        assert!(texts(&g).contains(&r.to_owned()), "{r}");
    }
}

#[test]
fn scatter_chart_with_trend_and_quadrants() {
    let env = env();
    let v = visual(
        "dashcraftScatterChart",
        vec![
            ("details", c("Sales", "Day")),
            ("legend", c("Sales", "Region")),
            ("x", m("Total Amount")),
            ("y", m("Total Cost")),
            ("size", m("Total Units")),
        ],
        objects(&[
            ("trend", "show", "true"),
            ("quadrants", "show", "true"),
            ("labels", "show", "true"),
            ("labels", "count", "3D"),
        ]),
    );
    let dv = query(&env, &v);
    let g = check("scatter", &v, &dv, 560.0, 360.0);
    assert!(
        texts(&g).iter().any(|t| t.contains("R²")),
        "{:?}",
        texts(&g)
    );
    for r in REGIONS {
        assert!(texts(&g).contains(&r.to_owned()), "{r}");
    }
}

#[test]
fn line_and_area_chart_over_dates_and_months() {
    let env = env();
    let v = visual(
        "dashcraftLineAreaChart",
        vec![
            ("axis", c("Sales", "Day")),
            ("value", m("Total Amount")),
            ("value2", m("Total Target")),
        ],
        objects(&[
            ("threshold", "show", "true"),
            ("threshold", "value", "190D"),
            ("forecast", "from", "'2025-09-01'"),
            ("labels", "mode", "'minmax'"),
        ]),
    );
    let dv = query(&env, &v);
    let g = check("line_area", &v, &dv, 640.0, 300.0);
    assert!(texts(&g).iter().any(|t| t == "Forecast"), "{:?}", texts(&g));
    let v = visual(
        "dashcraftLineAreaChart",
        vec![
            ("axis", c("Sales", "Month")),
            ("series", c("Sales", "Region")),
            ("value", m("Total Amount")),
        ],
        objects(&[("area", "show", "true"), ("area", "stacked", "true")]),
    );
    let dv = query(&env, &v);
    let g = check("line_area_stacked", &v, &dv, 560.0, 300.0);
    for r in REGIONS {
        assert!(texts(&g).contains(&r.to_owned()), "{r}");
    }
}

#[test]
fn spec_chart_draws_its_marks() {
    let env = env();
    let spec = r##"{"x": {"sort": {"field": "value", "order": "descending"}},
        "y2": {"title": "Units"},
        "marks": [
            {"type": "bar", "y": "value", "name": "Amount", "label": "value"},
            {"type": "line", "y": {"field": "value.1", "axis": "right"}, "name": "Units"},
            {"type": "point", "y": {"field": "value.1", "axis": "right"}, "color": "#E66C37"}
        ]}"##;
    let v = visual(
        "dashcraftSpec",
        vec![
            ("category", c("Sales", "Region")),
            ("values", m("Total Amount")),
            ("values", m("Total Units")),
        ],
        objects(&[("spec", "json", format!("'{spec}'").as_str())]),
    );
    let dv = query(&env, &v);
    let g = check("spec_combo", &v, &dv, 520.0, 300.0);
    assert_eq!(class(&g), "pbi-dashcraft-spec");
    for t in REGIONS.iter().copied().chain(["Amount", "Units"]) {
        assert!(texts(&g).contains(&t.to_owned()), "{t}: {:?}", texts(&g));
    }

    // no spec: a bar per measure, the measures in the legend
    let v = visual(
        "dashcraftSpec",
        vec![
            ("category", c("Sales", "Product")),
            ("values", m("Total Amount")),
            ("values", m("Total Cost")),
        ],
        Json::Null,
    );
    let dv = query(&env, &v);
    let g = check("spec_default", &v, &dv, 520.0, 300.0);
    for t in ["Total Amount", "Total Cost"] {
        assert!(texts(&g).contains(&t.to_owned()), "{t}: {:?}", texts(&g));
    }

    // a time scale over the days, with a rule at a value
    let spec = r##"{"x": {"scale": "time"}, "legend": false, "marks": [
        {"type": "area", "y": "value"},
        {"type": "line", "y": "value", "color": "#118DFF"},
        {"type": "rule", "y": {"value": 150}, "color": "#E66C37", "size": 2}
    ]}"##;
    let v = visual(
        "dashcraftSpec",
        vec![
            ("category", c("Sales", "Day")),
            ("values", m("Total Amount")),
        ],
        objects(&[("spec", "json", format!("'{spec}'").as_str())]),
    );
    let dv = query(&env, &v);
    check("spec_time", &v, &dv, 560.0, 260.0);

    // a spec that does not parse says why
    let v = visual(
        "dashcraftSpec",
        vec![
            ("category", c("Sales", "Region")),
            ("values", m("Total Amount")),
        ],
        objects(&[("spec", "json", "'{\"marks\": [{\"type\": \"pie\"}]}'")]),
    );
    let dv = query(&env, &v);
    let g = render(&v, &dv, 400.0, 200.0);
    let t = texts(&g);
    assert!(t.contains(&"Can't display this spec".to_owned()), "{t:?}");
    assert!(t.iter().any(|l| l.contains("marks[0].type")), "{t:?}");
}

// ---------------------------------------------------------------------------
// Hostile input
// ---------------------------------------------------------------------------

/// Formatting no report would set: out-of-range numbers, every switch on,
/// unknown words.
fn odd_objects() -> Json {
    objects(&[
        ("bins", "count", "-5D"),
        ("bins", "size", "1E308D"),
        ("bins", "density", "true"),
        ("bins", "cumulative", "true"),
        ("bins", "curve", "true"),
        ("bands", "first", "-1E308D"),
        ("bands", "third", "1E308D"),
        ("bar", "thickness", "1E9D"),
        ("target", "width", "-3D"),
        ("style", "vertical", "true"),
        ("style", "slope", "true"),
        ("box", "violin", "true"),
        ("box", "notch", "true"),
        ("box", "horizontal", "true"),
        ("tree", "levels", "-3D"),
        ("tree", "compact", "false"),
        ("nodes", "padding", "1E9D"),
        ("nodes", "width", "-1D"),
        ("nodes", "fontSize", "1000D"),
        ("layout", "proportional", "true"),
        ("columns", "widthAxis", "true"),
        ("columns", "sort", "true"),
        ("range", "weeksOnly", "true"),
        ("range", "fiscalStart", "13D"),
        ("range", "max", "-1E300D"),
        ("range", "min", "1E300D"),
        ("range", "target", "NaND"),
        ("links", "colorBy", "'nonsense'"),
        ("gauge", "style", "'kpi'"),
        ("gauge", "compareTo", "'previous'"),
        ("gauge", "lowerIsBetter", "true"),
        ("waterfall", "subtotalEvery", "1E9D"),
        ("waterfall", "breakdown", "true"),
        ("waterfall", "orientation", "'horizontal'"),
        ("waterfall", "colorBy", "'category'"),
        ("quadrants", "show", "true"),
        ("quadrants", "at", "'value'"),
        ("quadrants", "x", "1E300D"),
        ("trend", "show", "true"),
        ("markers", "size", "1E9D"),
        ("area", "show", "true"),
        ("area", "stacked", "true"),
        ("area", "percent", "true"),
        ("threshold", "show", "true"),
        ("threshold", "value", "1E300D"),
        ("forecast", "from", "'9999-12-31'"),
        ("lines", "emphasize", "''"),
        ("lines", "markers", "true"),
        ("labels", "show", "true"),
        ("labels", "mode", "'all'"),
        ("labels", "count", "1E9D"),
        ("labels", "fontSize", "1000D"),
        ("valueAxis", "start", "1E300D"),
        ("valueAxis", "end", "-1E300D"),
        ("axis", "start", "5D"),
        ("axis", "end", "-5D"),
        ("legend", "show", "true"),
        (
            "spec",
            "json",
            r#"'{"x": {"scale": "linear", "min": 1e15}, "y": {"min": 1e15, "max": -1e15}, "padding": 64,
              "marks": [{"type": "rect", "x": "category", "x2": "value", "y": "value.1", "label": "value"},
              {"type": "point", "x": "value.15", "size": {"field": "value", "range": [0, 200]}},
              {"type": "text", "x": "value", "label": "category"}]}'"#,
        ),
    ])
}

/// Every DashCraft type on hostile rows and on no rows, with the default
/// and with odd formatting, at sizes from nothing to a sliver: renders
/// without panicking, the same way twice.
#[test]
fn every_type_survives_hostile_input() {
    use pbi_model::AggregationFunction;
    use pbi_render::visuals::extended::TYPES;
    let env = env();
    let mut drawn = 0;
    for (vt, _) in TYPES {
        for source in ["Weird", "Nothing"] {
            for turn in 0..3 {
                let cols = ["Key", "Other", "When"];
                let mut next = turn;
                let mut wells = Vec::new();
                for w in pbi_model::report_wells::wells_for_visual_type(vt) {
                    for i in 0..w.max_fields.min(2) {
                        let f = if w.accepts_measures {
                            match i {
                                0 => c(source, "Num"),
                                _ => FieldExpr::aggregation(
                                    c(source, "Num"),
                                    AggregationFunction::Min,
                                ),
                            }
                        } else {
                            next += 1;
                            c(source, cols[next % 3])
                        };
                        wells.push((w.role, f));
                    }
                }
                for objects in [Json::Null, odd_objects()] {
                    let v = visual(vt, wells.clone(), objects);
                    let dv = query(&env, &v);
                    for (w, h) in [
                        (0.0, 0.0),
                        (1.0, 1.0),
                        (30.0, 20.0),
                        (400.0, 300.0),
                        (2000.0, 40.0),
                    ] {
                        let g = render(&v, &dv, w, h);
                        let again = render(&v, &dv, w, h);
                        let svg = to_svg(&scene_of(&g, w, h), &SvgOptions::default());
                        assert!(
                            svg == to_svg(&scene_of(&again, w, h), &SvgOptions::default()),
                            "{vt} on {source}: non-deterministic"
                        );
                        assert!(
                            !svg.contains("NaN") && !svg.contains("inf"),
                            "{vt} on {source} {w}x{h}: {svg}"
                        );
                        drawn += 1;
                    }
                }
            }
        }
    }
    assert_eq!(drawn, TYPES.len() * 2 * 3 * 2 * 5);
}
