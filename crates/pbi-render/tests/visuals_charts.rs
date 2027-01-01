//! Charts on synthetic DataViews: nice ticks, pie/donut angles and labels,
//! bar clustering/stacking/100%, negative values, robustness (empty,
//! blank, NaN, a single category, 10k categories), legend positions, the
//! category scroll indicator, colors and deterministic SVG.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use pbi_engine::Value;
use pbi_model::Visual;
use pbi_render::dataview::{
    Categorical, CategoryColumn, CellValue, ColumnMeta, DataView, DataViewKind, FieldRef,
    FieldRefKind, ValueColumn,
};
use pbi_render::layout::{VisualFrame, VisualHeader};
use pbi_render::query::InteractionState;
use pbi_render::scene::{
    Color, Group, HitKind, Insets, Node, Paint, PathSeg, Rect, Scene, TextAnchor,
};
use pbi_render::svg::{SvgOptions, to_svg};
use pbi_render::text::FontBook;
use pbi_render::theme::ThemeResolver;
use pbi_render::visuals::VisualCtx;
use pbi_render::visuals::charts::{self, ChartData, legend::LegendPosition, pie, scale};
use serde_json::{Value as Json, json};

fn meta(name: &str, roles: &[&str], measure: bool) -> ColumnMeta {
    ColumnMeta {
        roles: roles.iter().map(|r| (*r).to_owned()).collect(),
        query_ref: format!("T.{name}"),
        display_name: name.to_owned(),
        source: FieldRef {
            kind: if measure {
                FieldRefKind::Measure
            } else {
                FieldRefKind::Column
            },
            entity: Some("T".to_owned()),
            property: Some(name.to_owned()),
            aggregation: None,
            hierarchy: None,
            source_name: format!("T[{name}]"),
        },
        is_measure: measure,
        format_string: measure.then(|| "0".to_owned()),
        data_type: None,
        expression: None,
        sort: None,
        sort_order: None,
        hidden: false,
    }
}

fn num(v: Option<f64>) -> CellValue {
    match v {
        Some(x) if x.is_finite() => CellValue::new(Value::Double(x), format!("{x}")),
        Some(x) => CellValue::new(Value::Double(x), "NaN"),
        None => CellValue::blank(),
    }
}

fn cat_cell(s: &str) -> CellValue {
    if s.is_empty() {
        CellValue::new(Value::Blank, "(Blank)")
    } else {
        CellValue::new(Value::String(s.into()), s)
    }
}

/// A categorical DataView: one category column, one value column per
/// measure (`Y` role, or `Y2` when the name starts with `2:`).
fn dataview(categories: &[&str], measures: &[(&str, Vec<Option<f64>>)]) -> DataView {
    let mut metadata = vec![meta("Cat", &["Category"], false)];
    let mut values = Vec::new();
    for (name, vals) in measures {
        let (name, role) = match name.strip_prefix("2:") {
            Some(n) => (n, "Y2"),
            None => (*name, "Y"),
        };
        metadata.push(meta(name, &[role], true));
        values.push(ValueColumn {
            meta_idx: metadata.len() - 1,
            series: None,
            outer_series: Vec::new(),
            rows: Vec::new(),
            values: vals.iter().map(|v| num(*v)).collect(),
            highlights: None,
        });
    }
    DataView {
        kind: DataViewKind::Categorical,
        metadata,
        categorical: Some(Categorical {
            categories: vec![CategoryColumn {
                meta_idx: 0,
                values: categories.iter().map(|c| cat_cell(c)).collect(),
            }],
            values,
            series_meta_idx: None,
            outer_series_metas: Vec::new(),
            hidden: Vec::new(),
            places: Vec::new(),
        }),
        ..DataView::default()
    }
}

/// A DataView with a series (legend) field: one value column per series.
fn series_dataview(categories: &[&str], series: &[(&str, Vec<Option<f64>>)]) -> DataView {
    let metadata = vec![
        meta("Cat", &["Category"], false),
        meta("Ser", &["Series"], false),
        meta("M", &["Y"], true),
    ];
    let values = series
        .iter()
        .map(|(s, vals)| ValueColumn {
            meta_idx: 2,
            series: Some(cat_cell(s)),
            outer_series: Vec::new(),
            rows: Vec::new(),
            values: vals.iter().map(|v| num(*v)).collect(),
            highlights: None,
        })
        .collect();
    DataView {
        kind: DataViewKind::Categorical,
        metadata,
        categorical: Some(Categorical {
            categories: vec![CategoryColumn {
                meta_idx: 0,
                values: categories.iter().map(|c| cat_cell(c)).collect(),
            }],
            values,
            series_meta_idx: Some(1),
            outer_series_metas: Vec::new(),
            hidden: Vec::new(),
            places: Vec::new(),
        }),
        ..DataView::default()
    }
}

fn frame(w: f64, h: f64) -> VisualFrame {
    let r = Rect::new(0.0, 0.0, w, h);
    VisualFrame {
        name: "v1".into(),
        visual_type: String::new(),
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

fn lit(raw: &str) -> Json {
    json!({"expr": {"Literal": {"Value": raw}}})
}

/// `{"<object>": [{"properties": {k: literal}}]}`.
fn objects(entries: &[(&str, &str, &str)]) -> Json {
    let mut out = serde_json::Map::new();
    for (object, prop, raw) in entries {
        let slot = out
            .entry((*object).to_owned())
            .or_insert_with(|| json!([{"properties": {}}]));
        slot[0]["properties"][*prop] = lit(raw);
    }
    Json::Object(out)
}

fn render_with(visual_type: &str, dv: &DataView, objs: Json, w: f64, h: f64) -> Group {
    let mut f = frame(w, h);
    f.visual_type = visual_type.into();
    let visual = Visual {
        name: "v1".into(),
        visual_type: visual_type.into(),
        objects: objs,
        ..Visual::default()
    };
    let theme = ThemeResolver::default();
    let data = Ok(dv.clone());
    let state = InteractionState::new();
    let ctx = VisualCtx {
        frame: &f,
        visual: &visual,
        theme: &theme,
        fonts: FontBook::shared(),
        data: Some(&data),
        state: &state,
        nav: &pbi_render::visuals::navigator::EMPTY,
    };
    charts::render(&ctx).unwrap_or_default()
}

fn render(visual_type: &str, dv: &DataView) -> Group {
    render_with(visual_type, dv, Json::Null, 400.0, 250.0)
}

/// Data-point groups: `(series, index, first child)`.
fn points(g: &Group) -> Vec<(usize, usize, Node)> {
    let mut out = Vec::new();
    walk(g, &mut |g| {
        if let Some(HitKind::DataPoint { series, index }) = g.id.as_ref().map(|i| &i.kind)
            && let Some(child) = g.children.first()
        {
            out.push((*series, *index, child.clone()));
        }
    });
    out
}

fn walk(g: &Group, f: &mut dyn FnMut(&Group)) {
    f(g);
    for c in &g.children {
        if let Node::Group(child) = c {
            walk(child, f);
        }
    }
}

fn texts(g: &Group) -> Vec<String> {
    let mut out = Vec::new();
    walk(g, &mut |g| {
        for c in &g.children {
            if let Node::Text(t) = c {
                out.push(t.text.clone());
            }
        }
    });
    out
}

fn bar_rects(g: &Group) -> Vec<(usize, usize, Rect, Color)> {
    points(g)
        .into_iter()
        .filter_map(|(s, i, n)| match n {
            Node::Rect(r) => Some((s, i, r.rect, r.fill.map_or(Color::BLACK, |p| p.color))),
            _ => None,
        })
        .collect()
}

fn class_group<'a>(g: &'a Group, class: &str) -> Option<&'a Group> {
    if g.class.as_deref() == Some(class) {
        return Some(g);
    }
    g.children.iter().find_map(|c| match c {
        Node::Group(child) => class_group(child, class),
        _ => None,
    })
}

fn svg_of(g: Group) -> String {
    let mut scene = Scene::new(400.0, 250.0);
    scene.root.push(g);
    to_svg(&scene, &SvgOptions::default())
}

#[test]
fn nice_ticks_match_the_service() {
    assert_eq!(scale::ticks(0.0, 7.0, 3), vec![0.0, 2.0, 4.0, 6.0]);
    assert_eq!(scale::ticks(0.0, 10.0, 3), vec![0.0, 5.0, 10.0]);
    assert_eq!(scale::ticks(0.0, 49.0, 3), vec![0.0, 20.0, 40.0]);
    assert_eq!(
        scale::ticks(0.0, 10.0, 4),
        vec![0.0, 2.0, 4.0, 6.0, 8.0, 10.0]
    );
    assert_eq!(
        scale::ticks(0.0, 1.0, 5),
        vec![0.0, 0.2, 0.4, 0.6, 0.8, 1.0]
    );
    assert_eq!(
        scale::ticks(-30.0, 80.0, 5),
        vec![-20.0, 0.0, 20.0, 40.0, 60.0, 80.0]
    );
    assert_eq!(scale::nice_step(1_234_567.0, 5), 200_000.0);
    assert!(scale::ticks(f64::NAN, 1.0, 3).is_empty());
    assert_eq!(scale::ticks(3.0, 3.0, 3), vec![3.0]);
    assert!(scale::ticks(0.0, 1e300, 1_000_000).len() <= scale::MAX_TICKS);
    assert_eq!(scale::tick_count(299.0, true), 3);
    assert_eq!(scale::tick_count(470.0, true), 5);
    assert_eq!(scale::tick_count(500.0, true), 8);
    assert_eq!(scale::value_domain([5.0, 7.0], true), (0.0, 7.0));
    assert_eq!(
        scale::value_domain([-3.0, f64::NAN, 7.0], true),
        (-3.0, 7.0)
    );
    assert_eq!(scale::value_domain([], true), (0.0, 1.0));
    use charts::format::{DisplayUnit, NumberStyle, tick_label};
    let plain = NumberStyle::default();
    assert_eq!(tick_label(2_500_000.0, 500_000.0, &plain, None), "2.5M");
    assert_eq!(tick_label(1_000.0, 500.0, &plain, None), "1000");
    let thousands = Some(DisplayUnit::auto(1_500.0));
    assert_eq!(tick_label(1_000.0, 500.0, &plain, thousands), "1.0K");
    assert_eq!(tick_label(6.0, 2.0, &plain, None), "6");
    let pct = NumberStyle::from_format(Some("0.0%"));
    assert_eq!(tick_label(0.25, 0.25, &pct, None), "25%");
    let none = Some(DisplayUnit::NONE);
    assert_eq!(tick_label(12_000.0, 4_000.0, &plain, none), "12,000");
}

#[test]
fn pie_slices_start_at_twelve_and_sum_to_360() {
    let angles = pie::slice_angles(&[300.0, 100.0]);
    assert_eq!(angles[0].0, 0.0);
    assert!((angles[0].1 - 270.0).abs() < 0.01, "{angles:?}");
    assert!((angles[1].1 - 360.0).abs() < 1e-9);
    let odd = pie::slice_angles(&[1.0, f64::NAN, -2.0, 0.0, 3.0]);
    assert_eq!(odd[1].0, odd[1].1);
    assert!((odd[4].1 - 360.0).abs() < 1e-9);
    let sum: f64 = pie::slice_angles(&[0.1, 0.2, 0.3, 0.4])
        .iter()
        .map(|(a, b)| b - a)
        .sum();
    assert!((sum - 360.0).abs() < 1e-9);

    let dv = dataview(
        &["Retail", "Online"],
        &[("Count", vec![Some(300.0), Some(100.0)])],
    );
    let g = render("pieChart", &dv);
    let pts = points(&g);
    assert_eq!(
        pts.iter().map(|(s, i, _)| (*s, *i)).collect::<Vec<_>>(),
        vec![(0, 0), (0, 1)]
    );
    // First slice starts at 12 o'clock: its outer arc begins straight above
    // the centre.
    let Node::Path(p) = &pts[0].2 else {
        panic!("slice is a path")
    };
    let (cx, cy) = match p.d.segs[0] {
        PathSeg::MoveTo(x, y) => (x, y),
        _ => panic!("{:?}", p.d.segs),
    };
    let PathSeg::LineTo(x1, y1) = p.d.segs[1] else {
        panic!("{:?}", p.d.segs)
    };
    assert!((x1 - cx).abs() < 1e-6 && y1 < cy);
    assert_eq!(p.fill.map(|f| f.color), Some(Color::rgb(0x11, 0x8D, 0xFF)));
    let t = texts(&g);
    assert!(t.iter().any(|s| s.contains("300")), "{t:?}");
    assert!(t.iter().any(|s| s.contains("(75%)")), "{t:?}");
    assert!(t.iter().any(|s| s.contains("100")), "{t:?}");
    // The legend (Top by default) lists the categories under the field name.
    assert!(t.contains(&"Cat".to_owned()) && t.contains(&"Online".to_owned()));
}

#[test]
fn pie_labels_follow_label_style_and_truncate() {
    let dv = dataview(&["A", "B"], &[("M", vec![Some(3.0), Some(1.0)])]);
    let objs = objects(&[
        ("labels", "labelStyle", "'Category'"),
        ("legend", "show", "false"),
    ]);
    let t = texts(&render_with("pieChart", &dv, objs, 400.0, 250.0));
    assert_eq!(t, vec!["A", "B"]);
    let objs = objects(&[
        ("labels", "labelStyle", "'Percent of total'"),
        ("legend", "show", "false"),
    ]);
    let t = texts(&render_with("pieChart", &dv, objs, 400.0, 250.0));
    assert_eq!(t, vec!["75%", "25%"]);
    let objs = objects(&[("labels", "show", "false"), ("legend", "show", "false")]);
    assert!(texts(&render_with("pieChart", &dv, objs, 400.0, 250.0)).is_empty());
    let objs = objects(&[("legend", "show", "false")]);
    let t = texts(&render_with("pieChart", &dv, objs, 90.0, 220.0));
    assert!(t.iter().any(|s| s.ends_with("…)")), "{t:?}");
}

#[test]
fn donut_has_a_hole_and_per_category_colors() {
    let dv = dataview(
        &["Pending", "Shipped", "Other"],
        &[("M", vec![Some(5.0), Some(3.0), Some(2.0)])],
    );
    let objs = json!({"dataPoint": [{
        "properties": {"fill": {"solid": {"color": lit("'#30A440'")}}},
        "selector": {"data": [{"scopeId": {"Comparison": {
            "ComparisonKind": 0,
            "Left": {"Column": {"Expression": {"SourceRef": {"Entity": "T"}}, "Property": "Cat"}},
            "Right": {"Literal": {"Value": "'Pending'"}}
        }}}]}
    }]});
    let g = render_with("donutChart", &dv, objs, 400.0, 250.0);
    let pts = points(&g);
    assert_eq!(pts.len(), 3);
    let colors: Vec<Color> = pts
        .iter()
        .filter_map(|(_, _, n)| match n {
            Node::Path(p) => p.fill.map(|f| f.color),
            _ => None,
        })
        .collect();
    // The pinned slice is green; the others start the palette at 0.
    assert_eq!(
        colors,
        vec![
            Color::rgb(0x30, 0xA4, 0x40),
            Color::rgb(0x11, 0x8D, 0xFF),
            Color::rgb(0x12, 0x23, 0x9E)
        ]
    );
    // Ring segments: outer arc, line in, inner arc back (no centre point).
    let Node::Path(p) = &pts[0].2 else { panic!() };
    let arcs =
        p.d.segs
            .iter()
            .filter(|s| matches!(s, PathSeg::ArcTo { .. }))
            .count();
    assert_eq!(arcs, 2, "{:?}", p.d.segs);
}

#[test]
fn clustered_stacked_and_percent_bars() {
    let dv = dataview(
        &["A", "B"],
        &[
            ("M1", vec![Some(4.0), Some(2.0)]),
            ("M2", vec![Some(1.0), Some(2.0)]),
        ],
    );
    // Clustered: two thinner bars per band, side by side, from the same base.
    let bars = bar_rects(&render("clusteredBarChart", &dv));
    assert_eq!(bars.len(), 4);
    let a1 = bars.iter().find(|b| (b.0, b.1) == (0, 0)).unwrap().2;
    let a2 = bars.iter().find(|b| (b.0, b.1) == (1, 0)).unwrap().2;
    assert!((a1.x - a2.x).abs() < 1e-6 && (a1.bottom() - a2.y).abs() < 1e-6);
    assert!((a1.width / a2.width - 4.0).abs() < 1e-6);
    assert_ne!(bars[0].3, bars[1].3, "series get palette colors");
    // Stacked: segments continue each other; A (5) is the longest stack.
    let bars = bar_rects(&render("barChart", &dv));
    let a1 = bars.iter().find(|b| (b.0, b.1) == (0, 0)).unwrap().2;
    let a2 = bars.iter().find(|b| (b.0, b.1) == (1, 0)).unwrap().2;
    assert!((a1.right() - a2.x).abs() < 1e-6 && (a1.y - a2.y).abs() < 1e-6);
    // 100%: every stack has the same length.
    let bars = bar_rects(&render("hundredPercentStackedColumnChart", &dv));
    let total = |i: usize| -> f64 { bars.iter().filter(|b| b.1 == i).map(|b| b.2.height).sum() };
    assert!((total(0) - total(1)).abs() < 1e-6 && total(0) > 10.0);
    let t = texts(&render("hundredPercentStackedColumnChart", &dv));
    assert!(t.contains(&"100%".to_owned()), "{t:?}");
}

#[test]
fn labelled_stacks_leave_room_above_the_longest_bar() {
    let dv = dataview(
        &["A", "B"],
        &[
            ("M1", vec![Some(200.0), Some(244.0)]),
            ("M2", vec![None, None]),
        ],
    );
    let longest = |labels: &str| {
        let g = render_with(
            "barChart",
            &dv,
            objects(&[("labels", "show", labels)]),
            400.0,
            250.0,
        );
        bar_rects(&g).iter().map(|b| b.2.width).fold(0.0, f64::max)
    };
    let (plain, labelled) = (longest("false"), longest("true"));
    assert!(
        (plain / labelled - 300.0 / 250.0).abs() < 0.01,
        "{plain} {labelled}"
    );
}

#[test]
fn the_smallest_clustered_bars_stay_a_pixel_long() {
    let dv = dataview(
        &["A", "B", "C"],
        &[("M1", vec![Some(9000.0), Some(1.0), Some(0.0)])],
    );
    let length = |kind: &str, index: usize| {
        bar_rects(&render(kind, &dv))
            .iter()
            .find(|b| b.1 == index)
            .map_or(0.0, |b| b.2.width)
    };
    assert_eq!(length("clusteredBarChart", 1), 1.0);
    assert_eq!(length("clusteredBarChart", 2), 0.0);
    assert_eq!(length("barChart", 1), 1.0);
    let two = dataview(
        &["A", "B"],
        &[
            ("M1", vec![Some(9000.0), Some(1.0)]),
            ("M2", vec![None, None]),
        ],
    );
    let stacked = bar_rects(&render("barChart", &two));
    let small = stacked.iter().find(|b| (b.0, b.1) == (0, 1)).unwrap();
    assert!(small.2.width < 0.5, "{small:?}");
}

#[test]
fn a_column_chart_with_one_blank_value_shows_its_picture() {
    let dv = dataview(&[""], &[("M1", vec![None])]);
    let g = render("clusteredColumnChart", &dv);
    assert!(class_group(&g, "pbi-chart-blank").is_some());
    let with_value = dataview(&[""], &[("M1", vec![Some(1.0)])]);
    let g = render("clusteredColumnChart", &with_value);
    assert!(class_group(&g, "pbi-chart-blank").is_none());
}

#[test]
fn negative_values_extend_below_the_axis() {
    let dv = dataview(&["Up", "Down"], &[("M", vec![Some(10.0), Some(-5.0)])]);
    let cols = bar_rects(&render("clusteredColumnChart", &dv));
    let up = cols.iter().find(|b| b.1 == 0).unwrap().2;
    let down = cols.iter().find(|b| b.1 == 1).unwrap().2;
    // Both start at the zero line: the positive one ends there, the
    // negative one begins there.
    assert!((up.bottom() - down.y).abs() < 1e-6, "{up:?} {down:?}");
    assert!((up.height / down.height - 2.0).abs() < 1e-6);
    let bars = bar_rects(&render("clusteredBarChart", &dv));
    let up = bars.iter().find(|b| b.1 == 0).unwrap().2;
    let down = bars.iter().find(|b| b.1 == 1).unwrap().2;
    assert!((up.x - down.right()).abs() < 1e-6, "{up:?} {down:?}");
    // Pies size slices by magnitude.
    let pts = points(&render("pieChart", &dv));
    assert_eq!(pts.len(), 2);
}

#[test]
fn robust_against_empty_blank_nan_and_huge_inputs() {
    let kinds = [
        "pieChart",
        "donutChart",
        "clusteredBarChart",
        "barChart",
        "hundredPercentStackedBarChart",
        "clusteredColumnChart",
        "columnChart",
        "hundredPercentStackedColumnChart",
        "lineChart",
        "areaChart",
        "stackedAreaChart",
        "lineClusteredColumnComboChart",
        "lineStackedColumnComboChart",
    ];
    let many: Vec<String> = (0..10_000).map(|i| format!("Category {i}")).collect();
    let many_refs: Vec<&str> = many.iter().map(String::as_str).collect();
    let many_vals: Vec<Option<f64>> = (0..10_000).map(|i| Some(f64::from(10_000 - i))).collect();
    let cases = vec![
        DataView::default(),
        dataview(&[], &[("M", vec![])]),
        dataview(&["", "B"], &[("M", vec![None, None])]),
        dataview(&["A"], &[("M", vec![Some(f64::NAN)])]),
        dataview(
            &["A", "B"],
            &[("M", vec![Some(f64::INFINITY), Some(f64::NEG_INFINITY)])],
        ),
        dataview(&["Only"], &[("M", vec![Some(0.0)])]),
        dataview(
            &["Only"],
            &[("M", vec![Some(42.0)]), ("2:L", vec![Some(-1.0)])],
        ),
        dataview(&["A", "B"], &[("M", vec![Some(-1.0), Some(-2.0)])]),
        dataview(
            &["", "B", "C"],
            &[("M", vec![Some(0.0), Some(1e300), Some(-1e300)])],
        ),
        dataview(&many_refs, &[("M", many_vals.clone()), ("2:L", many_vals)]),
    ];
    for dv in &cases {
        for k in kinds {
            for (w, h) in [(400.0, 250.0), (30.0, 20.0), (3.0, 3.0)] {
                let g = render_with(k, dv, Json::Null, w, h);
                let svg = svg_of(g);
                assert!(!svg.contains("NaN") && !svg.contains("inf"), "{k}");
            }
        }
    }
    // Numeric categories with extreme values on a continuous axis.
    let mut extreme = dataview(
        &["a", "b", "c"],
        &[("M", vec![Some(1.0), Some(2.0), Some(3.0)])],
    );
    if let Some(cat) = extreme.categorical.as_mut() {
        cat.categories[0].values = [1e300, -1e300, 5.0]
            .iter()
            .map(|v| CellValue::new(Value::Double(*v), "x"))
            .collect();
    }
    for dt in [pbi_model::DataType::Double, pbi_model::DataType::DateTime] {
        extreme.metadata[0].data_type = Some(dt);
        for k in ["lineChart", "areaChart", "stackedAreaChart"] {
            let svg = svg_of(render(k, &extreme));
            assert!(!svg.contains("NaN"), "{k}");
        }
    }
    // Blank categories show as (Blank).
    let dv = dataview(&["", "B"], &[("M", vec![Some(2.0), Some(1.0)])]);
    assert!(texts(&render("clusteredBarChart", &dv)).contains(&"(Blank)".to_owned()));
    let data = ChartData::from_dataview(&dv);
    assert_eq!(data.categories, vec!["(Blank)", "B"]);
}

#[test]
fn overflowing_categories_scroll() {
    let names: Vec<String> = (0..50).map(|i| format!("App{i}")).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let vals: Vec<Option<f64>> = (0..50).map(|i| Some(f64::from(50 - i))).collect();
    let dv = dataview(&refs, &[("M", vals)]);
    let g = render_with("clusteredBarChart", &dv, Json::Null, 600.0, 176.0);
    let bars = bar_rects(&g);
    assert!(bars.len() >= 3 && bars.len() < 10, "{}", bars.len());
    // Only the first categories, top to bottom, longest first.
    assert!(bars.iter().enumerate().all(|(k, b)| b.1 == k));
    assert!(
        bars.windows(2)
            .all(|w| w[0].2.width > w[1].2.width && w[0].2.y < w[1].2.y)
    );
    let sb = class_group(&g, "pbi-scrollbar").expect("scrollbar");
    let Node::Rect(track) = &sb.children[0] else {
        panic!()
    };
    assert!(track.rect.height > track.rect.width, "vertical track");
    // Few categories: no scrollbar.
    let few = dataview(&["A", "B"], &[("M", vec![Some(2.0), Some(1.0)])]);
    assert!(class_group(&render("clusteredBarChart", &few), "pbi-scrollbar").is_none());
    // Columns scroll horizontally.
    let g = render_with("clusteredColumnChart", &dv, Json::Null, 300.0, 200.0);
    assert!(bar_rects(&g).len() < 50);
    let sb = class_group(&g, "pbi-scrollbar").expect("column scrollbar");
    let Node::Rect(track) = &sb.children[0] else {
        panic!()
    };
    assert!(track.rect.width > track.rect.height, "horizontal track");
}

#[test]
fn legend_positions_shrink_the_plot() {
    let dv = series_dataview(
        &["A", "B"],
        &[
            ("North", vec![Some(1.0), Some(2.0)]),
            ("South", vec![Some(3.0), Some(1.0)]),
        ],
    );
    let legend_rect = |pos: &str| {
        let objs = objects(&[("legend", "position", &format!("'{pos}'"))]);
        let g = render_with("clusteredColumnChart", &dv, objs, 400.0, 250.0);
        let lg = class_group(&g, "pbi-legend").expect("legend");
        let t = texts(lg);
        assert_eq!(t, vec!["Ser", "North", "South"], "{pos}");
        let bars = bar_rects(&g);
        let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
        for b in &bars {
            x0 = x0.min(b.2.x);
            x1 = x1.max(b.2.right());
            y0 = y0.min(b.2.y);
            y1 = y1.max(b.2.bottom());
        }
        let mut marker_x = f64::MAX;
        let mut marker_y = f64::MAX;
        walk(lg, &mut |g| {
            for c in &g.children {
                if let Node::Path(p) = c
                    && let Some(b) = p.d.bounds()
                {
                    marker_x = marker_x.min(b.x);
                    marker_y = marker_y.min(b.y);
                }
            }
        });
        (marker_x, marker_y, Rect::new(x0, y0, x1 - x0, y1 - y0))
    };
    let (_, top_y, top_bars) = legend_rect("Top");
    assert!(top_y < top_bars.y);
    let (_, bottom_y, bottom_bars) = legend_rect("Bottom");
    assert!(bottom_y > bottom_bars.bottom());
    let (right_x, _, right_bars) = legend_rect("Right");
    assert!(right_x > right_bars.right());
    let (left_x, _, left_bars) = legend_rect("LeftCenter");
    assert!(left_x < left_bars.x);
    let (center_x, _, _) = legend_rect("TopCenter");
    let (plain_x, _, _) = legend_rect("Top");
    assert!(center_x > plain_x);
    assert_eq!(
        LegendPosition::parse("rightcenter"),
        LegendPosition::RightCenter
    );
    // Single series without a series field: no legend.
    let single = dataview(&["A"], &[("M", vec![Some(1.0)])]);
    assert!(class_group(&render("clusteredColumnChart", &single), "pbi-legend").is_none());
}

#[test]
fn axes_titles_gridlines_and_labels_follow_objects() {
    let dv = dataview(&["A", "B"], &[("Order Count", vec![Some(7.0), Some(3.0)])]);
    let t = texts(&render("clusteredBarChart", &dv));
    assert!(
        t.contains(&"Cat".to_owned()) && t.contains(&"Order Count".to_owned()),
        "{t:?}"
    );
    assert!(
        t.contains(&"0".to_owned()) && t.contains(&"6".to_owned()),
        "{t:?}"
    );
    let t = texts(&render_with(
        "clusteredBarChart",
        &dv,
        Json::Null,
        604.0,
        176.0,
    ));
    assert!(
        t.contains(&"6".to_owned()) && t.contains(&"4".to_owned()),
        "{t:?}"
    );
    let objs = objects(&[
        ("categoryAxis", "showAxisTitle", "false"),
        ("valueAxis", "titleText", "'Feeds'"),
        ("valueAxis", "gridlineShow", "false"),
        ("labels", "show", "true"),
    ]);
    let g = render_with("clusteredBarChart", &dv, objs, 400.0, 250.0);
    let t = texts(&g);
    assert!(
        !t.contains(&"Cat".to_owned()) && t.contains(&"Feeds".to_owned()),
        "{t:?}"
    );
    assert!(
        t.contains(&"7".to_owned()) && t.contains(&"3".to_owned()),
        "data labels {t:?}"
    );
    let axes = class_group(&g, "pbi-axes").unwrap();
    assert!(!axes.children.iter().any(|c| matches!(c, Node::Line(_))));
    let g = render("clusteredBarChart", &dv);
    let axes = class_group(&g, "pbi-axes").unwrap();
    let dotted = axes.children.iter().any(|c| match c {
        Node::Line(l) => !l.stroke.dash.is_empty(),
        _ => false,
    });
    assert!(dotted, "dotted value gridlines by default");
    // Default bar color: dataColors[0]; dataPoint.defaultColor overrides.
    assert_eq!(bar_rects(&g)[0].3, Color::rgb(0x11, 0x8D, 0xFF));
    let objs = json!({"dataPoint": [{"properties": {"defaultColor": {"solid": {"color": lit("'#C00000'")}}}}]});
    let g = render_with("clusteredBarChart", &dv, objs, 400.0, 250.0);
    assert_eq!(bar_rects(&g)[0].3, Color::rgb(0xC0, 0, 0));
}

#[test]
fn lines_areas_and_combos() {
    let dv = dataview(
        &["Jan", "Feb", "Mar", "Apr"],
        &[("Sales", vec![Some(5.0), None, Some(7.0), Some(9.0)])],
    );
    let g = render("lineChart", &dv);
    let lines = class_group(&g, "pbi-lines").unwrap();
    // The gap after Jan breaks the line: a dot for Jan, a polyline for Mar–Apr.
    assert_eq!(lines.children.len(), 2);
    let pts = points(&g);
    assert_eq!(
        pts.iter().map(|p| p.1).collect::<Vec<_>>(),
        vec![0, 2, 3],
        "hit circles for the non-blank points"
    );
    let area = render("areaChart", &dv);
    let fills = class_group(&area, "pbi-areas").unwrap();
    assert_eq!(fills.children.len(), 1);
    let combo = dataview(
        &["A", "B", "C"],
        &[
            ("Count", vec![Some(5.0), Some(3.0), Some(1.0)]),
            ("2:Rate", vec![Some(0.5), Some(0.25), Some(0.75)]),
        ],
    );
    let g = render("lineClusteredColumnComboChart", &combo);
    assert_eq!(bar_rects(&g).len(), 3);
    assert!(class_group(&g, "pbi-lines").is_some_and(|l| !l.children.is_empty()));
    let t = texts(&g);
    assert!(t.contains(&"Rate".to_owned()), "secondary axis title {t:?}");
    let stacked = dataview(
        &["A", "B"],
        &[
            ("M1", vec![Some(1.0), Some(2.0)]),
            ("M2", vec![Some(3.0), Some(4.0)]),
        ],
    );
    let g = render("stackedAreaChart", &stacked);
    assert_eq!(class_group(&g, "pbi-areas").unwrap().children.len(), 2);
}

#[test]
fn continuous_date_axis() {
    let mut dv = dataview(
        &["a", "b", "c"],
        &[("M", vec![Some(1.0), Some(3.0), Some(2.0)])],
    );
    let dates = [46_023.0, 46_054.0, 46_235.0];
    if let Some(cat) = dv.categorical.as_mut() {
        cat.categories[0].values = dates
            .iter()
            .map(|d| CellValue::new(Value::from_oadate(*d).unwrap(), "date"))
            .collect();
    }
    dv.metadata[0].data_type = Some(pbi_model::DataType::DateTime);
    let g = render("lineChart", &dv);
    let t = texts(&g);
    assert!(t.iter().any(|s| s.contains("2026")), "{t:?}");
    // Points are spaced by date, not evenly.
    let xs: Vec<f64> = points(&g)
        .iter()
        .filter_map(|(_, _, n)| match n {
            Node::Path(p) => p.d.bounds().map(|b| b.center().0),
            _ => None,
        })
        .collect();
    assert_eq!(xs.len(), 3);
    assert!((xs[2] - xs[1]) > 3.0 * (xs[1] - xs[0]), "{xs:?}");
}

#[test]
fn selection_dims_other_points() {
    use pbi_render::query::PointSelection;
    let dv = dataview(&["A", "B"], &[("M", vec![Some(2.0), Some(1.0)])]);
    let mut f = frame(400.0, 250.0);
    f.visual_type = "clusteredColumnChart".into();
    let visual = Visual {
        name: "v1".into(),
        visual_type: "clusteredColumnChart".into(),
        ..Visual::default()
    };
    let theme = ThemeResolver::default();
    let data = Ok(dv);
    let mut state = InteractionState::new();
    state.selected_points = Some(PointSelection::point(
        "v1",
        vec![(
            pbi_model::FieldExpr::Column {
                entity: "T".into(),
                property: "Cat".into(),
            },
            Value::String("B".into()),
        )],
    ));
    let ctx = VisualCtx {
        frame: &f,
        visual: &visual,
        theme: &theme,
        fonts: FontBook::shared(),
        data: Some(&data),
        state: &state,
        nav: &pbi_render::visuals::navigator::EMPTY,
    };
    let g = charts::render(&ctx).unwrap();
    let mut opacities = Vec::new();
    walk(&g, &mut |g| {
        if matches!(
            g.id.as_ref().map(|i| &i.kind),
            Some(HitKind::DataPoint { .. })
        ) {
            opacities.push(g.opacity);
        }
    });
    assert_eq!(opacities, vec![charts::DIMMED_OPACITY, 1.0]);
}

/// Per data point: the dimmed full bar and the solid highlighted part.
fn highlighted_bars(g: &Group) -> Vec<(Rect, Option<Rect>)> {
    let mut out = Vec::new();
    walk(g, &mut |g| {
        if !matches!(
            g.id.as_ref().map(|i| &i.kind),
            Some(HitKind::DataPoint { .. })
        ) {
            return;
        }
        let full = match g.children.first() {
            Some(Node::Group(d)) if d.opacity == charts::DIMMED_OPACITY => match d.children.first()
            {
                Some(Node::Rect(r)) => r.rect,
                _ => panic!("dimmed group without a bar: {d:?}"),
            },
            other => panic!("bar not dimmed: {other:?}"),
        };
        let part = match g.children.get(1) {
            Some(Node::Rect(r)) => Some(r.rect),
            _ => None,
        };
        out.push((full, part));
    });
    out
}

#[test]
fn highlighted_columns_draw_the_highlighted_part_over_the_dimmed_bar() {
    let mut dv = dataview(&["A", "B"], &[("M", vec![Some(4.0), Some(2.0)])]);
    dv.categorical.as_mut().unwrap().values[0].highlights = Some(vec![num(Some(1.0)), num(None)]);
    let bars = highlighted_bars(&render("clusteredColumnChart", &dv));
    assert_eq!(bars.len(), 2);
    let (full, part) = bars[0];
    let part = part.unwrap();
    assert!(
        (part.height - full.height / 4.0).abs() < 0.01,
        "{full:?} {part:?}"
    );
    assert!((part.bottom() - full.bottom()).abs() < 0.01);
    assert_eq!((part.x, part.width), (full.x, full.width));
    assert_eq!(bars[1].1, None);

    // Stacked: each highlighted part starts at its segment's base.
    let mut dv = series_dataview(&["A"], &[("s1", vec![Some(2.0)]), ("s2", vec![Some(2.0)])]);
    let cat = dv.categorical.as_mut().unwrap();
    cat.values[0].highlights = Some(vec![num(Some(1.0))]);
    cat.values[1].highlights = Some(vec![num(Some(5.0))]);
    let bars = highlighted_bars(&render("stackedColumnChart", &dv));
    let [(s1, Some(p1)), (s2, Some(p2))] = bars[..] else {
        panic!("{bars:?}");
    };
    assert!((p1.bottom() - s1.bottom()).abs() < 0.01);
    assert!((p1.height - s1.height / 2.0).abs() < 0.01);
    // A highlight above the segment's value stays inside the segment.
    assert_eq!(p2, s2);

    // Without highlights the bars are not dimmed.
    let dv = dataview(&["A"], &[("M", vec![Some(1.0)])]);
    let g = render("clusteredColumnChart", &dv);
    assert!(matches!(points(&g)[0].2, Node::Rect(_)));
}

/// Per data point: the bounds of the dimmed full shape and of the solid
/// highlighted part (rectangles or paths).
fn highlighted_shapes(g: &Group) -> Vec<(Rect, Option<Rect>)> {
    let bounds = |n: &Node| match n {
        Node::Rect(r) => r.fill.map(|_| r.rect),
        Node::Path(p) => p.d.bounds(),
        _ => None,
    };
    let mut out = Vec::new();
    walk(g, &mut |g| {
        if !matches!(
            g.id.as_ref().map(|i| &i.kind),
            Some(HitKind::DataPoint { .. })
        ) {
            return;
        }
        let full = match g.children.first() {
            Some(Node::Group(d)) if d.opacity == charts::DIMMED_OPACITY => {
                d.children.first().and_then(bounds)
            }
            other => panic!("shape not dimmed: {other:?}"),
        };
        out.push((full.unwrap(), g.children.get(1).and_then(bounds)));
    });
    out
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.01
}

#[test]
fn pies_funnels_treemaps_and_combos_draw_highlights() {
    let highlighted = |a: Option<f64>| {
        let mut dv = dataview(&["A", "B"], &[("M", vec![Some(4.0), Some(2.0)])]);
        dv.categorical.as_mut().unwrap().values[0].highlights = Some(vec![num(a), num(None)]);
        dv
    };

    // Pie: the highlighted share is a slice of the same angle whose radius
    // is in proportion to it.
    let shapes = highlighted_shapes(&render("pieChart", &highlighted(Some(2.0))));
    let [(full, Some(part)), (_, None)] = shapes[..] else {
        panic!("{shapes:?}");
    };
    assert!(close(part.width, full.width / 2.0), "{full:?} {part:?}");
    assert!(close(part.height, full.height / 2.0), "{full:?} {part:?}");
    let shapes = highlighted_shapes(&render("donutChart", &highlighted(Some(4.0))));
    assert_eq!(shapes[0].1, Some(shapes[0].0), "{shapes:?}");

    // Funnel: a centred bar on the same scale.
    let shapes = highlighted_shapes(&render("funnel", &highlighted(Some(1.0))));
    let [(full, Some(part)), (_, None)] = shapes[..] else {
        panic!("{shapes:?}");
    };
    assert!(close(part.width, full.width / 4.0), "{full:?} {part:?}");
    assert!(close(part.center().0, full.center().0));
    assert_eq!((part.y, part.height), (full.y, full.height));

    // Treemap: the tile's bottom part, its height in proportion.
    let shapes = highlighted_shapes(&render("treemap", &highlighted(Some(1.0))));
    let [(full, Some(part)), (_, None)] = shapes[..] else {
        panic!("{shapes:?}");
    };
    assert!(close(part.height, full.height / 4.0), "{full:?} {part:?}");
    assert!(close(part.bottom(), full.bottom()));
    assert_eq!((part.x, part.width), (full.x, full.width));

    // Combo: the columns are dimmed, with their highlighted parts.
    let mut dv = dataview(
        &["A", "B"],
        &[
            ("M", vec![Some(4.0), Some(2.0)]),
            ("2:L", vec![Some(1.0), Some(3.0)]),
        ],
    );
    dv.categorical.as_mut().unwrap().values[0].highlights = Some(vec![num(Some(2.0)), num(None)]);
    let g = render("lineClusteredColumnComboChart", &dv);
    let dimmed = points(&g)
        .into_iter()
        .filter(|(_, _, n)| matches!(n, Node::Group(d) if d.opacity == charts::DIMMED_OPACITY))
        .count();
    assert_eq!(dimmed, 2);
}

#[test]
fn data_labels_of_highlighted_charts_show_the_highlighted_values() {
    let labels = |visual_type: &str, highlights: bool| {
        let mut dv = dataview(&["A", "B"], &[("M", vec![Some(4.0), Some(2.0)])]);
        if highlights {
            dv.categorical.as_mut().unwrap().values[0].highlights =
                Some(vec![num(Some(1.0)), num(None)]);
        }
        let objs = objects(&[
            ("labels", "show", "true"),
            ("labels", "labelStyle", "'Data'"),
            ("legend", "show", "false"),
        ]);
        let g = render_with(visual_type, &dv, objs, 400.0, 300.0);
        // Treemap labels also name the category.
        let all = class_group(&g, "pbi-data-labels")
            .map(texts)
            .unwrap_or_default();
        all.into_iter()
            .filter(|t| t != "A" && t != "B")
            .collect::<Vec<_>>()
    };
    for t in [
        "clusteredColumnChart",
        "clusteredBarChart",
        "funnel",
        "treemap",
        "pieChart",
    ] {
        assert_eq!(labels(t, false), ["4", "2"], "{t}");
        // A blank highlighted value has no label.
        assert_eq!(labels(t, true), ["1"], "{t}");
    }
}

#[test]
fn svg_output_is_deterministic() {
    let dv = series_dataview(
        &["A", "B", "C"],
        &[
            ("North", vec![Some(1.0), Some(2.0), Some(4.0)]),
            ("South", vec![Some(3.0), None, Some(1.0)]),
        ],
    );
    for k in [
        "pieChart",
        "clusteredBarChart",
        "columnChart",
        "lineChart",
        "lineStackedColumnComboChart",
    ] {
        let a = svg_of(render(k, &dv));
        let b = svg_of(render(k, &dv));
        assert_eq!(a, b, "{k}");
        assert!(a.contains("data-hit=\"v1|dataPoint|"), "{k}");
    }
    // Untyped paint stays opaque.
    assert_eq!(Paint::solid(Color::BLACK).opacity, 1.0);
}

fn combo() -> DataView {
    dataview(
        &["1", "2", "3"],
        &[
            ("Count", vec![Some(10.0), Some(5.0), Some(4.0)]),
            ("2:Limit", vec![Some(100.0), Some(80.0), Some(60.0)]),
        ],
    )
}

fn combo_with(objs: Json) -> Group {
    render_with(
        "lineClusteredColumnComboChart",
        &combo(),
        objs,
        400.0,
        250.0,
    )
}

fn tallest(g: &Group) -> f64 {
    let bars = bar_rects(g).into_iter();
    bars.map(|(.., r, _)| r.height).fold(0.0, f64::max)
}

#[test]
fn lines_share_the_axis_of_the_columns_when_the_second_axis_is_off() {
    let own = combo_with(objects(&[("valueAxis", "secShow", "true")]));
    let shared = combo_with(objects(&[("valueAxis", "secShow", "false")]));

    assert!(tallest(&own) > 100.0, "{}", tallest(&own));
    assert!(tallest(&shared) < 30.0, "{}", tallest(&shared));
}

#[test]
fn columns_of_a_combo_stay_inside_the_plot_of_a_number_axis() {
    let mut dv = combo();
    dv.metadata[0].data_type = Some(pbi_model::DataType::Int64);
    if let Some(c) = dv.categorical.as_mut() {
        c.categories[0].values = [1, 2, 6]
            .map(|n| CellValue::new(Value::Integer(n), n.to_string()))
            .to_vec();
    }

    let g = render("lineClusteredColumnComboChart", &dv);

    let bars: Vec<Rect> = bar_rects(&g).into_iter().map(|b| b.2).collect();
    let steps = (bars[1].x - bars[0].x, bars[2].x - bars[1].x);
    assert!((steps.1 - 4.0 * steps.0).abs() < 0.5, "{steps:?}");
    assert!(bars[0].x >= 0.0 && bars[2].right() <= 400.0, "{bars:?}");
}

#[test]
fn panels_share_a_scrollbar_that_knows_of_one_more_row() {
    let teams = ["Red", "Green", "Blue", "Gold", "Grey"];
    let mut dv = dataview(
        &["Jan"; 5],
        &[("Hours", (1..=5).map(|v| Some(f64::from(v))).collect())],
    );
    dv.metadata.push(meta("Team", &["Rows"], false));
    let place = dv.metadata.len() - 1;
    if let Some(c) = dv.categorical.as_mut() {
        c.categories.push(CategoryColumn {
            meta_idx: place,
            values: teams.iter().map(|t| cat_cell(t)).collect(),
        });
    }
    let objs = objects(&[
        ("smallMultiplesLayout", "rowCount", "1L"),
        ("smallMultiplesLayout", "columnCount", "1L"),
    ]);

    let g = render_with("clusteredColumnChart", &dv, objs, 400.0, 250.0);
    let shown = texts(&g);
    let bar = g.children.iter().rev().find_map(|c| match c {
        Node::Rect(r) => Some(r.rect),
        _ => None,
    });

    assert!(shown.contains(&"Red".to_owned()) && !shown.contains(&"Green".to_owned()));
    let bar = bar.expect("a scrollbar");
    assert!((bar.height - 125.0).abs() < 15.0, "{bar:?}");
}

#[test]
fn long_names_are_cut_at_the_same_place_in_clustered_and_stacked_bars() {
    let dv = dataview(
        &["Northern Mountain Outfitters and Partners", "South"],
        &[("M1", vec![Some(5.0), Some(3.0)])],
    );
    let cut = |kind: &str, width: f64| {
        texts(&render_with(kind, &dv, objects(&[]), width, 250.0))
            .into_iter()
            .find(|t| t.starts_with("North"))
            .unwrap()
    };

    for width in [360.0, 420.0, 480.0, 540.0] {
        let clustered = cut("clusteredBarChart", width);
        assert!(clustered.ends_with('…'), "{clustered}");
        assert_eq!(clustered, cut("barChart", width));
    }
}

#[test]
fn a_low_chart_keeps_every_value_of_its_axis() {
    let dv = dataview(
        &["Northern Mountains", "Southern Lakes"],
        &[("M1", vec![Some(100.0), Some(80.0)])],
    );

    let labels = |height: f64| {
        texts(&render_with(
            "clusteredColumnChart",
            &dv,
            objects(&[]),
            160.0,
            height,
        ))
        .into_iter()
        .filter(|t| t.parse::<f64>().is_ok())
        .collect::<Vec<_>>()
    };

    let tall = labels(250.0);
    assert!(tall.len() > 2, "{tall:?}");
    for height in (76..120).map(f64::from) {
        assert_eq!(labels(height), tall, "{height}");
    }
}

#[test]
fn an_upright_axis_title_stands_by_its_size_whatever_its_font() {
    let dv = dataview(&["A", "B"], &[("M1", vec![Some(100.0), Some(80.0)])]);

    let line = |kind: &str, axis: &str, font: &str, size: &str| {
        let g = render_with(
            kind,
            &dv,
            objects(&[
                (axis, "showAxisTitle", "true"),
                (axis, "titleText", "'Upright'"),
                (axis, "titleFontFamily", font),
                (axis, "titleFontSize", size),
            ]),
            600.0,
            500.0,
        );
        let mut at = None;
        walk(&g, &mut |g| {
            for c in &g.children {
                if let (Some(m), Node::Text(t)) = (&g.transform, c)
                    && t.text == "Upright"
                {
                    at = Some(m.a * t.x + m.c * t.y + m.e);
                }
            }
        });
        at.unwrap()
    };

    for (kind, axis) in [
        ("clusteredColumnChart", "valueAxis"),
        ("clusteredBarChart", "categoryAxis"),
    ] {
        let small = line(kind, axis, "'Segoe UI'", "9D");
        assert!((line(kind, axis, "'Verdana'", "9D") - small).abs() < 1e-6);
        assert!((line(kind, axis, "'Segoe UI'", "18D") - small - 12.0).abs() < 1e-6);
    }
}

#[test]
fn a_group_name_keeps_four_units_free_under_the_categories() {
    let mut dv = dataview(
        &["1", "2", "3"],
        &[("M1", vec![Some(1.0), Some(2.0), Some(3.0)])],
    );
    dv.metadata.push(meta("Month", &["Category"], false));
    let outer = CategoryColumn {
        meta_idx: dv.metadata.len() - 1,
        values: ["April", "September", "May"].map(cat_cell).to_vec(),
    };
    dv.categorical.as_mut().unwrap().categories.insert(0, outer);

    let mut narrowest = f64::MAX;
    let mut name = 0.0;
    for step in 0..1200 {
        let g = render_with(
            "clusteredColumnChart",
            &dv,
            objects(&[("categoryAxis", "concatenateLabels", "false")]),
            200.0 + f64::from(step) / 8.0,
            250.0,
        );
        let mut at = Vec::new();
        walk(&g, &mut |g| {
            for c in &g.children {
                if let Node::Text(t) = c {
                    if ["1", "2", "3"].contains(&t.text.as_str()) && t.anchor == TextAnchor::Middle
                    {
                        at.push(t.x);
                    }
                    if t.text == "September" {
                        name = FontBook::shared().measure(&t.text, &t.style, None).width;
                    }
                }
            }
        });
        if texts(&g).contains(&"September".to_owned()) {
            narrowest = narrowest.min(at[1] - at[0]);
        }
    }

    assert!((narrowest - name - 4.0).abs() < 0.1, "{narrowest} {name}");
}

#[test]
fn an_axis_title_under_slanted_labels_takes_its_line_and_a_little_less_room() {
    let dv = dataview(
        &["Northernmost", "Southernmost", "Easternmost", "Westernmost"],
        &[("M1", vec![Some(1.0), Some(2.0), Some(3.0), Some(4.0)])],
    );
    let zero = |title: &str| {
        let g = render_with(
            "clusteredColumnChart",
            &dv,
            objects(&[
                ("categoryAxis", "showAxisTitle", title),
                ("categoryAxis", "titleFontSize", "12D"),
            ]),
            300.0,
            400.0,
        );
        let mut y = 0.0;
        walk(&g, &mut |g| {
            for c in &g.children {
                if let Node::Text(t) = c
                    && t.text == "0"
                {
                    y = t.y;
                }
            }
        });
        y
    };

    let room = zero("false") - zero("true");
    assert!((room - 21.4).abs() < 1e-6, "{room}");
}

fn two_scales(line: [f64; 4], second: Json) -> Vec<String> {
    let bars = [6.0, 12.0, 18.0, 24.0].map(Some).to_vec();
    let dv = dataview(
        &["a", "b", "c", "d"],
        &[("Count", bars), ("2:Rate", line.map(Some).to_vec())],
    );
    let kind = "lineClusteredColumnComboChart";
    let shown = texts(&render_with(kind, &dv, second, 302.0, 213.0));
    shown
        .into_iter()
        .filter(|t| t.parse::<f64>().is_ok())
        .collect()
}

#[test]
fn both_axes_of_a_combo_are_drawn_again_with_the_ticks_of_the_fullest() {
    let rates = [0.2, 0.43, 0.67, 0.9];

    let automatic = two_scales(rates, Json::Null);
    let own = two_scales(rates, objects(&[("valueAxis", "secShow", "true")]));

    assert_eq!(automatic, ["0", "20", "40", "0", "1"]);
    assert_eq!(own, ["0", "20", "0.5", "1.0"]);
}

#[test]
fn an_axis_with_all_its_ticks_leaves_the_other_axis_alone() {
    let shown = two_scales([18.4, 18.9, 19.3, 19.7], Json::Null);

    assert_eq!(shown, ["0", "20", "18", "19", "20"]);
}

#[test]
fn an_axis_with_fixed_ends_keeps_its_ticks_when_fewer_would_leave_one() {
    let ends = objects(&[
        ("valueAxis", "start", "5.1D"),
        ("valueAxis", "end", "19.5D"),
    ]);

    let shown = two_scales([0.2, 0.43, 0.67, 0.9], ends);

    assert_eq!(shown[..2], ["10", "15"], "{shown:?}");
}

#[test]
fn an_axis_keeps_two_ticks_and_widens_until_its_step_stays_the_same() {
    assert_eq!(scale::axis_ticks(0.0, 60.0, 3), vec![0.0, 50.0]);
    assert_eq!(
        scale::axis_ticks(0.02, 0.08, 3),
        vec![0.02, 0.04, 0.06, 0.08]
    );
    assert_eq!(scale::nice_domain(1500.0, 1900.0, 3), (1500.0, 1900.0));
    assert_eq!(scale::nice_domain(18.33, 19.67, 5), (18.0, 20.0));
}

#[test]
fn small_charts_leave_out_the_titles_and_labels_there_is_no_room_for() {
    let dv = dataview(&["a", "b"], &[("Count", vec![Some(52.0), Some(34.0)])]);
    let shown = |kind: &str, w: f64, h: f64| {
        let t = texts(&render_with(kind, &dv, objects(&[]), w, h));
        ["Cat", "a", "Count", "0"].map(|s| t.contains(&s.to_owned()))
    };
    let column = |w, h| shown("clusteredColumnChart", w, h);

    assert_eq!(column(210.0, 145.0), [true, true, true, true]);
    assert_eq!(column(209.0, 144.0), [false, true, false, true]);
    assert_eq!(column(100.0, 100.0), [false, true, false, true]);
    assert_eq!(column(99.0, 99.0), [false, false, false, false]);
    assert_eq!(
        shown("clusteredBarChart", 200.0, 160.0),
        [false, true, true, true]
    );
}

#[test]
fn a_small_chart_caps_the_size_of_its_axis_titles() {
    let dv = dataview(&["a", "b"], &[("Count", vec![Some(52.0), Some(34.0)])]);
    let size = |h: f64| {
        let asked = objects(&[("categoryAxis", "titleFontSize", "16D")]);
        let g = render_with("clusteredColumnChart", &dv, asked, 300.0, h);
        let mut found = None;
        walk(&g, &mut |g| {
            for c in &g.children {
                if let Node::Text(t) = c
                    && t.text == "Cat"
                {
                    found = Some(t.style.size_pt);
                }
            }
        });
        found
    };

    assert_eq!(size(239.0), Some(9.0));
    assert_eq!(size(240.0), Some(12.0));
}

#[test]
fn months_as_numbers_get_an_axis_that_starts_and_ends_on_a_tick() {
    let mut dv = dataview(
        &["x"; 12],
        &[
            ("Count", vec![Some(5.0); 12]),
            ("2:Limit", vec![Some(100.0); 12]),
        ],
    );
    dv.metadata[0].data_type = Some(pbi_model::DataType::Int64);
    if let Some(c) = dv.categorical.as_mut() {
        c.categories[0].values = (1..=12)
            .map(|n| CellValue::new(Value::Integer(n), n.to_string()))
            .collect();
    }
    let hidden = objects(&[("valueAxis", "show", "false"), ("legend", "show", "false")]);

    let g = render_with("lineClusteredColumnComboChart", &dv, hidden, 302.0, 220.0);

    let shown: Vec<String> = texts(&g)
        .into_iter()
        .filter(|t| t.parse::<f64>().is_ok())
        .collect();
    assert!(
        shown.ends_with(&["0".to_owned(), "10".to_owned()]),
        "{shown:?}"
    );
}

#[test]
fn a_pie_is_as_large_as_in_the_service() {
    let sales = [52.0, 46.0, 40.0, 34.0].map(Some).to_vec();
    let dv = dataview(&["1", "2", "3", "4"], &[("Sales", sales)]);
    let hidden = objects(&[("legend", "show", "false")]);

    let g = render_with("pieChart", &dv, hidden, 390.0, 195.0);

    let slices = points(&g)
        .into_iter()
        .filter_map(|(.., n)| match n {
            Node::Path(p) => p.d.bounds(),
            _ => None,
        })
        .reduce(|a, b| a.union(&b));
    let width = slices.map_or(0.0, |r| r.width);
    assert!((width - 150.3).abs() < 0.2, "{width}");
}

#[test]
fn a_pie_label_moves_to_two_lines_when_one_is_too_long() {
    let dv = dataview(&["a", "b"], &[("Sales", vec![Some(1000.0), Some(2000.0)])]);
    let shown = |w: f64| {
        let hidden = objects(&[("legend", "show", "false")]);
        texts(&render_with("pieChart", &dv, hidden, w, 230.0))
    };

    let wide = shown(500.0);
    let narrow = shown(240.0);

    assert_eq!(wide.len(), 2, "{wide:?}");
    assert!(wide.iter().all(|t| t.contains(" (")), "{wide:?}");
    assert!(narrow.contains(&"(33.33%)".to_owned()), "{narrow:?}");
}

#[test]
fn a_pie_shows_category_and_value_for_both() {
    let dv = dataview(&["A", "B"], &[("M", vec![Some(3.0), Some(1.0)])]);
    let both = objects(&[
        ("labels", "labelStyle", "'Both'"),
        ("legend", "show", "false"),
    ]);

    let shown = texts(&render_with("pieChart", &dv, both, 400.0, 250.0));

    assert_eq!(shown, ["A 3", "B 1"]);
}

fn by_number(numbers: &[i64], values: &[f64]) -> DataView {
    let shown = vec!["x"; numbers.len()];
    let values = values.iter().map(|v| Some(*v)).collect();
    let mut dv = dataview(&shown, &[("Count", values)]);
    dv.metadata[0].data_type = Some(pbi_model::DataType::Int64);
    if let Some(c) = dv.categorical.as_mut() {
        c.categories[0].values = numbers
            .iter()
            .map(|n| CellValue::new(Value::Integer(*n), n.to_string()))
            .collect();
    }
    dv
}

fn months() -> DataView {
    let values = [
        18.0, 10.0, 24.0, 16.0, 8.0, 21.0, 14.0, 6.0, 20.0, 12.0, 4.0, 18.0,
    ];
    by_number(&(1..=12).collect::<Vec<_>>(), &values)
}

fn text_places(g: &Group) -> Vec<(String, f64, f64)> {
    let mut out = Vec::new();
    walk(g, &mut |g| {
        for c in &g.children {
            if let Node::Text(t) = c {
                out.push((t.text.clone(), t.x, t.y));
            }
        }
    });
    out
}

fn label_texts(g: &Group) -> Vec<String> {
    class_group(g, "pbi-data-labels").map_or_else(Vec::new, texts)
}

#[test]
fn horizontal_bars_of_numbers_stand_at_their_number_with_the_lowest_below() {
    let dv = by_number(&[1, 2, 6], &[5.0, 9.0, 7.0]);

    let g = render_with("clusteredBarChart", &dv, objects(&[]), 400.0, 250.0);

    let bars: Vec<Rect> = bar_rects(&g).into_iter().map(|b| b.2).collect();
    let steps = (bars[0].y - bars[1].y, bars[1].y - bars[2].y);
    assert!(steps.0 > 0.0, "{bars:?}");
    assert!((steps.1 - 4.0 * steps.0).abs() < 0.5, "{steps:?}");
}

#[test]
fn horizontal_bars_of_numbers_all_fit_unless_the_axis_is_categorical() {
    let shown = |objs: Json| {
        let g = render_with("clusteredBarChart", &months(), objs, 400.0, 200.0);
        (
            bar_rects(&g).len(),
            class_group(&g, "pbi-scrollbar").is_some(),
        )
    };

    let continuous = shown(objects(&[]));
    let categorical = shown(objects(&[("categoryAxis", "axisType", "'Categorical'")]));

    assert_eq!(continuous, (12, false));
    assert!(categorical.0 < 12 && categorical.1, "{categorical:?}");
}

#[test]
fn a_reversed_category_axis_of_numbers_runs_the_other_way() {
    let first_and_last = |kind: &str, reversed: &str| {
        let objs = objects(&[("categoryAxis", "invertAxis", reversed)]);
        let bars = bar_rects(&render_with(kind, &months(), objs, 400.0, 250.0));
        (bars[0].2, bars[11].2)
    };

    let (first, last) = first_and_last("clusteredColumnChart", "true");
    assert!(first.x > last.x);
    let (first, last) = first_and_last("clusteredColumnChart", "false");
    assert!(first.x < last.x);
    let (first, last) = first_and_last("clusteredBarChart", "true");
    assert!(first.y < last.y);
}

#[test]
fn a_reversed_category_axis_keeps_its_labels() {
    let objs = objects(&[("categoryAxis", "invertAxis", "true")]);

    let g = render_with("clusteredColumnChart", &months(), objs, 400.0, 250.0);

    let place = |text: &str| {
        let all = text_places(&g);
        all.iter()
            .filter(|t| t.0 == text)
            .map(|t| t.1)
            .fold(0.0, f64::max)
    };
    assert!(place("10") > 0.0 && place("10") < place("5"));
}

#[test]
fn a_start_and_end_of_the_category_axis_leave_out_the_other_numbers() {
    let range = objects(&[
        ("categoryAxis", "start", "3D"),
        ("categoryAxis", "end", "9D"),
        ("labels", "show", "true"),
    ]);

    for kind in ["clusteredColumnChart", "clusteredBarChart"] {
        let g = render_with(kind, &months(), range.clone(), 400.0, 250.0);
        let shown: Vec<usize> = bar_rects(&g).into_iter().map(|b| b.1).collect();
        assert_eq!(shown, (2..=8).collect::<Vec<_>>(), "{kind}");
    }
    let line = render_with("lineChart", &months(), range, 400.0, 250.0);
    let drawn = class_group(&line, "pbi-lines").expect("lines");
    assert!(drawn.clip.is_some());
    assert!(!label_texts(&line).contains(&"4".to_owned()));
}

#[test]
fn an_axis_from_the_last_number_shows_only_that_one() {
    for (limit, value, left) in [("start", "12D", 11), ("end", "1D", 0)] {
        for kind in ["clusteredColumnChart", "clusteredBarChart"] {
            let range = objects(&[("categoryAxis", limit, value)]);
            let g = render_with(kind, &months(), range, 400.0, 250.0);
            let shown: Vec<usize> = bar_rects(&g).into_iter().map(|b| b.1).collect();
            assert_eq!(shown, [left], "{kind} {limit}");
        }
    }
}

#[test]
fn dates_limit_an_axis_of_dates() {
    let mut dv = months();
    dv.metadata[0].data_type = Some(pbi_model::DataType::DateTime);
    for (i, value) in dv.categorical.as_mut().expect("data").categories[0]
        .values
        .iter_mut()
        .enumerate()
    {
        let day = Value::from_oadate(46_023.0 + i as f64).expect("date");
        *value = CellValue::new(day, format!("day {i}"));
    }
    let range = objects(&[
        ("categoryAxis", "start", "datetime'2026-01-03T00:00:00'"),
        ("categoryAxis", "end", "datetime'2026-01-06T00:00:00'"),
    ]);

    for kind in ["clusteredColumnChart", "clusteredBarChart"] {
        let g = render_with(kind, &dv, range.clone(), 400.0, 250.0);
        let shown: Vec<usize> = bar_rects(&g).into_iter().map(|b| b.1).collect();
        assert_eq!(shown, [2, 3, 4, 5], "{kind}");
    }
    let line = render_with("lineChart", &dv, range, 400.0, 250.0);
    let shown: Vec<usize> = points(&line).iter().map(|p| p.1).collect();
    assert_eq!(shown, [2, 3, 4, 5]);
    let lines = class_group(&line, "pbi-lines").expect("lines");
    let wide = lines.children.iter().filter_map(|n| match n {
        Node::Path(p) => p.d.bounds(),
        _ => None,
    });
    assert!(wide.fold(0.0, |w: f64, b| w.max(b.width)) < 420.0);
}

#[test]
fn labels_go_to_the_ends_of_a_shortened_axis() {
    let range = objects(&[
        ("categoryAxis", "start", "4D"),
        ("categoryAxis", "end", "8D"),
        ("labels", "show", "true"),
    ]);

    for kind in ["clusteredBarChart", "clusteredColumnChart"] {
        let g = render_with(kind, &months(), range.clone(), 200.0, 420.0);
        let mut shown = label_texts(&g);
        shown.sort();
        assert_eq!(shown, ["16", "21", "6", "8"], "{kind}");
    }
}

#[test]
fn a_hidden_category_axis_has_no_lines() {
    let dv = dataview(&["a", "b"], &[("Count", vec![Some(52.0), Some(34.0)])]);
    let lines = |show: &str| {
        let objs = objects(&[
            ("categoryAxis", "show", show),
            ("categoryAxis", "gridlineShow", "true"),
            ("valueAxis", "gridlineShow", "false"),
        ]);
        let g = render_with("clusteredColumnChart", &dv, objs, 400.0, 250.0);
        let axes = class_group(&g, "pbi-axes").expect("axes");
        let line = |c: &&Node| matches!(c, Node::Line(_));
        axes.children.iter().filter(line).count()
    };

    assert_eq!((lines("true"), lines("false")), (2, 0));
}

#[test]
fn a_line_over_numbers_starts_at_a_round_number() {
    let g = render_with("lineChart", &months(), objects(&[]), 400.0, 250.0);

    let all = text_places(&g);
    let bottom = all
        .iter()
        .filter(|t| t.0 == "10")
        .map(|t| t.2)
        .fold(0.0, f64::max);
    assert!(all.iter().any(|t| t.0 == "0" && t.2 == bottom), "{all:?}");
}

#[test]
fn bars_on_a_number_axis_label_the_ends_the_extremes_and_the_sharpest_turn() {
    let labels = objects(&[("labels", "show", "true")]);

    for kind in ["clusteredBarChart", "clusteredColumnChart"] {
        let g = render_with(kind, &months(), labels.clone(), 320.0, 420.0);
        let mut shown = label_texts(&g);
        shown.sort();
        assert_eq!(shown, ["10", "18", "18", "24", "4"], "{kind}");
    }
}

#[test]
fn an_axis_that_is_off_keeps_its_title() {
    let dv = dataview(&["a", "b"], &[("Count", vec![Some(52.0), Some(34.0)])]);
    let off = objects(&[
        ("categoryAxis", "show", "false"),
        ("valueAxis", "show", "false"),
    ]);

    for kind in ["clusteredColumnChart", "clusteredBarChart", "lineChart"] {
        let mut shown = texts(&render_with(kind, &dv, off.clone(), 400.0, 250.0));
        shown.sort();
        assert_eq!(shown, ["Cat", "Count"], "{kind}");
    }
}

#[test]
fn columns_fill_a_chart_without_axes_and_titles() {
    let dv = dataview(&["a", "b", "c"], &[("Count", vec![Some(6.0); 3])]);
    let bars = |value_axis: &str| {
        let objs = objects(&[
            ("categoryAxis", "show", "false"),
            ("categoryAxis", "showAxisTitle", "false"),
            ("valueAxis", "show", value_axis),
            ("valueAxis", "showAxisTitle", "false"),
        ]);
        let g = render_with("clusteredColumnChart", &dv, objs, 400.0, 250.0);
        let bars: Vec<Rect> = bar_rects(&g).into_iter().map(|b| b.2).collect();
        (bars[0].x, bars[2].right(), bars[0].bottom())
    };

    let (left, right, bottom) = bars("false");
    assert!(left < 1.0 && right > 390.0 && bottom > 248.0);
    let (_, right, bottom) = bars("true");
    assert!(right < 370.0 && bottom < 243.0);
}

fn text_nodes(g: &Group) -> Vec<pbi_render::scene::TextNode> {
    let mut out = Vec::new();
    walk(g, &mut |g| {
        for c in &g.children {
            if let Node::Text(t) = c {
                out.push(t.clone());
            }
        }
    });
    out
}

fn line_nodes(g: &Group) -> Vec<Rect> {
    let lines = g.children.iter().filter_map(|c| match c {
        Node::Line(l) => Some(Rect::new(
            l.x1.min(l.x2),
            l.y1.min(l.y2),
            (l.x2 - l.x1).abs(),
            (l.y2 - l.y1).abs(),
        )),
        _ => None,
    });
    lines.collect()
}

fn lines_in(g: &Group, class: &str) -> Vec<Rect> {
    let mut out = Vec::new();
    walk(g, &mut |g| {
        if g.class.as_deref() == Some(class) {
            out.extend(line_nodes(g));
        }
    });
    out
}

fn some(values: &[f64]) -> Vec<Option<f64>> {
    values.iter().map(|v| Some(*v)).collect()
}

const MONTHS: [&str; 6] = [
    "January",
    "February",
    "September",
    "October",
    "November",
    "December",
];

#[test]
fn an_analytics_line_without_a_value_stands_at_zero() {
    let dv = dataview(&["A", "B"], &[("M", some(&[-10.0, 20.0]))]);
    let lines = |kind: &str, object: &str| {
        let shown = objects(&[(object, "show", "true")]);
        lines_in(
            &render_with(kind, &dv, shown, 400.0, 250.0),
            "pbi-analytics",
        )
    };

    let column = lines("clusteredColumnChart", "y1AxisReferenceLine");
    let bar = lines("clusteredBarChart", "y1AxisReferenceLine");
    let constant = lines("clusteredColumnChart", "referenceLine");

    assert_eq!((column.len(), bar.len(), constant.len()), (1, 1, 0));
    assert!(column[0].width > 300.0 && column[0].height < 0.01);
    assert!(bar[0].height > 150.0 && bar[0].width < 0.01);
}

#[test]
fn a_constant_line_makes_the_value_axis_of_bars_longer() {
    let dv = dataview(&["A", "B"], &[("M", some(&[10.0, 20.0]))]);
    for kind in [
        "clusteredBarChart",
        "clusteredColumnChart",
        "stackedColumnChart",
    ] {
        let line = objects(&[
            ("y1AxisReferenceLine", "show", "true"),
            ("y1AxisReferenceLine", "value", "40D"),
        ]);

        let g = render_with(kind, &dv, line, 400.0, 250.0);

        assert!(texts(&g).contains(&"40".to_owned()), "{:?}", texts(&g));
        assert_eq!(lines_in(&g, "pbi-analytics").len(), 1, "{kind}");
    }
}

#[test]
fn a_scatter_chart_has_lines_at_values_of_both_axes() {
    let mut dv = dataview(
        &["A", "B"],
        &[("Across", some(&[1.0, 9.0])), ("Up", some(&[2.0, 8.0]))],
    );
    dv.metadata[1].roles = vec!["X".into()];
    let both = objects(&[
        ("xAxisReferenceLine", "show", "true"),
        ("xAxisReferenceLine", "value", "5D"),
        ("y1AxisReferenceLine", "show", "true"),
        ("y1AxisReferenceLine", "value", "4D"),
    ]);

    let g = render_with("scatterChart", &dv, both, 400.0, 250.0);

    let lines = lines_in(&g, "pbi-analytics");
    assert_eq!(lines.len(), 2);
    assert!(lines[0].width > 200.0 && lines[1].height > 100.0);
}

#[test]
fn a_trend_line_stays_within_a_shortened_axis() {
    let mut dv = dataview(
        &["1", "2", "3", "100"],
        &[("M", some(&[1.0, 2.0, 3.0, 4.0]))],
    );
    let numbers = [1.0, 2.0, 3.0, 100.0].map(|v| num(Some(v)));
    dv.categorical.as_mut().unwrap().categories[0].values = numbers.to_vec();
    let end = objects(&[("trend", "show", "true"), ("categoryAxis", "end", "3D")]);

    let g = render_with("lineChart", &dv, end, 400.0, 250.0);

    let trend = lines_in(&g, "pbi-analytics");
    assert_eq!(trend.len(), 1);
    assert!(
        trend[0].width > 200.0 && trend[0].right() <= 400.0,
        "{trend:?}"
    );
}

#[test]
fn the_names_of_lines_stand_after_their_last_points() {
    let dv = dataview(
        &["A", "B"],
        &[("Low", some(&[1.0, 2.0])), ("High", some(&[8.0, 9.0]))],
    );
    let named = objects(&[("seriesLabels", "show", "true")]);

    let plain = render("lineChart", &dv);
    let g = render_with("lineChart", &dv, named.clone(), 400.0, 250.0);

    let names = text_nodes(class_group(&g, "pbi-series-labels").unwrap());
    let shown: Vec<&str> = names.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(shown, ["Low", "High"]);
    let last = |g: &Group| {
        let all = points(g).into_iter().filter(|p| p.1 == 1);
        all.map(|p| match p.2 {
            Node::Path(p) => p.d.bounds().unwrap().center().0,
            _ => 0.0,
        })
        .fold(0.0, f64::max)
    };
    assert!(names[0].x > last(&g) && last(&g) < last(&plain));
    assert!(names[1].y < names[0].y);

    let combo = dataview(
        &["A", "B"],
        &[("Bars", some(&[1.0, 2.0])), ("2:Line", some(&[8.0, 9.0]))],
    );
    let g = render_with(
        "lineClusteredColumnComboChart",
        &combo,
        named.clone(),
        400.0,
        250.0,
    );
    assert_eq!(
        texts(class_group(&g, "pbi-series-labels").unwrap()),
        ["Line"]
    );

    let close = dataview(
        &["A", "B"],
        &[("One", some(&[1.0, 9.0])), ("Two", some(&[8.0, 9.0]))],
    );
    let g = render_with("lineChart", &close, named.clone(), 400.0, 250.0);
    assert_eq!(
        texts(class_group(&g, "pbi-series-labels").unwrap()),
        ["One"]
    );
    let g = render_with("stackedAreaChart", &close, named, 400.0, 250.0);
    assert_eq!(
        texts(class_group(&g, "pbi-series-labels").unwrap()),
        ["One", "Two"]
    );
}

#[test]
fn names_of_stacked_areas_stand_at_their_running_total() {
    let dv = dataview(
        &["A", "B"],
        &[
            ("Up", some(&[10.0, 10.0])),
            ("Down", some(&[-10.0, -10.0])),
            ("Top", some(&[16.0, 16.0])),
        ],
    );
    let named = objects(&[("seriesLabels", "show", "true")]);

    let g = render_with("stackedAreaChart", &dv, named, 400.0, 250.0);

    let names = text_nodes(class_group(&g, "pbi-series-labels").unwrap());
    let y = |name: &str| names.iter().find(|t| t.text == name).unwrap().y;
    let unit = (y("Up") - y("Top")) / 6.0;
    assert!(unit > 1.0);
    assert!((y("Down") - y("Up") - 10.0 * unit).abs() < 0.01);
}

#[test]
fn names_of_lines_on_both_axes_do_not_cover_each_other() {
    let dv = dataview(
        &["A", "B"],
        &[
            ("Left", some(&[0.0, 10.0])),
            ("2:Right", some(&[0.0, 10.0])),
        ],
    );
    let named = objects(&[("seriesLabels", "show", "true")]);

    let g = render_with("lineChart", &dv, named, 400.0, 250.0);

    assert_eq!(
        texts(class_group(&g, "pbi-series-labels").unwrap()),
        ["Left"]
    );
}

#[test]
fn a_trend_line_is_cut_at_the_ends_of_the_value_axis() {
    let dv = dataview(&["A", "B", "C"], &[("M", some(&[0.0, 50.0, 100.0]))]);
    let trend = |more: &[(&str, &str, &str)]| {
        let mut all = vec![("trend", "show", "true")];
        all.extend(more);
        let g = render_with("lineChart", &dv, objects(&all), 400.0, 250.0);
        lines_in(&g, "pbi-analytics")
    };

    let whole = trend(&[]);
    let part = trend(&[("valueAxis", "start", "0D"), ("valueAxis", "end", "50D")]);
    let above = trend(&[("valueAxis", "start", "200D"), ("valueAxis", "end", "300D")]);

    assert!((whole[0].height - part[0].height).abs() < 1.0);
    let half = part[0].width / whole[0].width;
    assert!((half - 0.5).abs() < 0.05, "{half}");
    assert!(above.is_empty());
}

#[test]
fn a_scatter_chart_keeps_every_legend_value_with_both_its_fields() {
    let names: Vec<String> = (0..6_000).map(|i| format!("S{i}")).collect();
    let mut dv = dataview(&["A"], &[("Across", some(&[1.0])), ("Up", some(&[2.0]))]);
    dv.metadata[1].roles = vec!["X".into()];
    dv.metadata.push(meta("Legend", &["Series"], false));
    let cat = dv.categorical.as_mut().unwrap();
    cat.series_meta_idx = Some(3);
    let pair = cat.values.clone();
    cat.values = names
        .iter()
        .flat_map(|name| {
            pair.iter().map(|v| ValueColumn {
                series: Some(cat_cell(name)),
                ..v.clone()
            })
        })
        .collect();

    let g = render("scatterChart", &dv);

    let last = points(&g).iter().map(|p| p.0).max();
    assert_eq!(last, Some(5_999));
}

#[test]
fn a_legend_can_show_its_lines_with_their_markers() {
    let dv = dataview(
        &["A", "B"],
        &[("Low", some(&[1.0, 2.0])), ("High", some(&[8.0, 9.0]))],
    );
    let marks = |position: &str, markers: &str| {
        let look = objects(&[
            ("legend", "legendMarkerRendering", "'lineAndMarker'"),
            ("legend", "position", position),
            ("lineStyles", "showMarker", markers),
        ]);
        let g = render_with("lineChart", &dv, look, 400.0, 250.0);
        let legend = class_group(&g, "pbi-legend").unwrap();
        let discs = legend
            .children
            .iter()
            .filter(|n| !matches!(n, Node::Line(_) | Node::Text(_)));
        let widths = line_nodes(legend)
            .iter()
            .map(|l| (l.width * 10.0).round() / 10.0)
            .collect::<Vec<_>>();
        (widths, discs.count(), text_nodes(legend)[0].x)
    };

    let (lines, bare, text) = marks("'Top'", "false");
    let (_, marked, _) = marks("'Top'", "true");
    let (side, _, beside) = marks("'Right'", "false");

    assert_eq!(lines, [30.8, 30.8]);
    assert_eq!((bare, marked), (0, 2));
    assert_eq!(side, [30.8, 30.8]);
    assert!(text > 30.8 && beside > 200.0);
}

#[test]
fn the_legend_of_a_combo_chart_has_a_line_only_for_its_lines() {
    let combo = dataview(
        &["A", "B"],
        &[("Bars", some(&[1.0, 2.0])), ("2:Line", some(&[8.0, 9.0]))],
    );
    let look = objects(&[("legend", "legendMarkerRendering", "'lineAndMarker'")]);

    let g = render_with("lineClusteredColumnComboChart", &combo, look, 400.0, 250.0);

    let legend = class_group(&g, "pbi-legend").unwrap();
    assert_eq!(texts(legend), ["Bars", "Line"]);
    let line = line_nodes(legend);
    assert_eq!(line.len(), 1);
    assert!(line[0].x > text_nodes(legend)[0].x, "{line:?}");
}

#[test]
fn a_zoom_slider_stands_between_the_title_and_the_labels() {
    let dv = dataview(&["A", "B"], &[("M", some(&[10.0, 20.0]))]);
    let zoom = |labels: &str| {
        objects(&[
            ("zoom", "show", "true"),
            ("zoom", "showLabels", labels),
            ("valueAxis", "showAxisTitle", "true"),
        ])
    };
    let left = |g: &Group| {
        let bars = bar_rects(g);
        bars.iter().map(|b| b.2.x).fold(f64::INFINITY, f64::min)
    };

    let plain = render("clusteredColumnChart", &dv);
    let column = render_with("clusteredColumnChart", &dv, zoom("false"), 400.0, 250.0);
    let labelled = render_with("clusteredColumnChart", &dv, zoom("true"), 400.0, 250.0);
    let bar = render_with("clusteredBarChart", &dv, zoom("false"), 400.0, 250.0);

    assert!(class_group(&plain, "pbi-zoom").is_none());
    assert!(left(&column) > left(&plain) + 10.0);
    assert!(left(&labelled) > left(&column) + 30.0);
    let twenties = |g: &Group| texts(g).iter().filter(|t| *t == "20").count();
    assert_eq!((twenties(&column), twenties(&labelled)), (1, 2));
    let upright = lines_in(&column, "pbi-zoom")[0];
    let flat = lines_in(&bar, "pbi-zoom")[0];
    assert!(upright.height > 100.0 && upright.width < 0.01);
    assert!(flat.width > 200.0 && flat.height < 0.01);
}

#[test]
fn a_scatter_chart_has_a_zoom_slider_for_each_axis() {
    let mut dv = dataview(
        &["A", "B"],
        &[("Across", some(&[1.0, 9.0])), ("Up", some(&[2.0, 8.0]))],
    );
    dv.metadata[1].roles = vec!["X".into()];
    let zoom = objects(&[("zoom", "show", "true")]);

    let g = render_with("scatterChart", &dv, zoom, 400.0, 250.0);

    assert_eq!(lines_in(&g, "pbi-zoom").len(), 2);
}

#[test]
fn a_color_set_for_the_only_measure_is_in_the_legend_and_not_on_the_bars() {
    let fill = |measure: &str| {
        json!({"dataPoint": [{
            "properties": {"fill": {"solid": {"color": lit("'#123456'")}}},
            "selector": {"metadata": measure}
        }]})
    };
    let one = dataview(&["A"], &[("M", some(&[10.0])), ("2:Line", some(&[5.0]))]);
    let two = dataview(&["A"], &[("M", some(&[10.0])), ("N", some(&[5.0]))]);
    let set = Color::rgb(0x12, 0x34, 0x56);

    let combo = render_with(
        "lineClusteredColumnComboChart",
        &one,
        fill("T.M"),
        400.0,
        250.0,
    );
    let bars = render_with("clusteredBarChart", &two, fill("T.M"), 400.0, 250.0);

    assert_ne!(bar_rects(&combo)[0].3, set);
    let legend = svg_of(class_group(&combo, "pbi-legend").unwrap().clone());
    assert!(legend.contains("#123456"), "{legend}");
    assert_eq!(bar_rects(&bars)[0].3, set);
}

#[test]
fn a_stack_of_one_measure_has_its_label_after_its_end() {
    let labels = |kind: &str, extra: &[(&str, &str, &str)]| {
        let dv = dataview(&["A", "B"], &[("M", some(&[10.0, 20.0]))]);
        let mut all = vec![("labels", "show", "true")];
        all.extend(extra);
        let g = render_with(kind, &dv, objects(&all), 400.0, 250.0);
        let bar = bar_rects(&g).into_iter().find(|b| b.1 == 0).unwrap().2;
        let label = text_nodes(class_group(&g, "pbi-data-labels").unwrap())
            .into_iter()
            .find(|t| t.text == "10")
            .unwrap();
        (bar, label)
    };

    let (bar, label) = labels("stackedBarChart", &[]);
    let (column, above) = labels("stackedColumnChart", &[]);

    assert!(label.x >= bar.right(), "{bar:?} {label:?}");
    assert!(above.y <= column.y, "{column:?} {above:?}");
}

#[test]
fn slanted_names_are_cut_at_a_quarter_of_the_chart_and_stay_whole_without_a_title() {
    let dv = dataview(&MONTHS, &[("M", some(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]))]);
    let names = |title: &str| {
        let look = objects(&[("categoryAxis", "showAxisTitle", title)]);
        texts(&render_with(
            "clusteredColumnChart",
            &dv,
            look,
            260.0,
            160.0,
        ))
    };

    let titled = names("true");
    let bare = names("false");

    assert!(titled.iter().any(|t| t.ends_with('…')), "{titled:?}");
    let cut = |all: &[String]| all.iter().filter(|t| t.ends_with('…')).count();
    assert!(cut(&bare) < cut(&titled), "{bare:?} {titled:?}");
}

#[test]
fn inner_names_that_do_not_fit_stand_upright_above_their_groups() {
    let mut dv = dataview(&MONTHS, &[("M", some(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]))]);
    dv.metadata.push(meta("Year", &["Category"], false));
    let years = ["2024", "2024", "2024", "2025", "2025", "2025"].map(cat_cell);
    let year = CategoryColumn {
        meta_idx: 2,
        values: years.to_vec(),
    };
    dv.categorical.as_mut().unwrap().categories.insert(0, year);
    let split = objects(&[("categoryAxis", "concatenateLabels", "false")]);
    let place = |w: f64| {
        let g = render_with("clusteredColumnChart", &dv, split.clone(), w, 300.0);
        let bottom = bar_rects(&g)
            .iter()
            .map(|b| b.2.bottom())
            .fold(0.0, f64::max);
        let year = text_nodes(&g).into_iter().find(|t| t.text == "2024");
        year.unwrap().y - bottom
    };

    let wide = place(900.0);
    let narrow = place(260.0);

    assert!(narrow > wide + 20.0, "{narrow} {wide}");
}

#[test]
fn two_lines_on_one_hidden_second_axis_share_whole_steps() {
    let combo = dataview(
        &["A", "B"],
        &[
            ("Bars", some(&[3.0, 43.0])),
            ("2:Line", some(&[70.0, 72.0])),
        ],
    );
    let hidden = objects(&[("valueAxis", "secShow", "false")]);

    let g = render_with(
        "lineClusteredColumnComboChart",
        &combo,
        hidden,
        400.0,
        250.0,
    );

    let shown = texts(&g);
    assert!(shown.contains(&"0".to_owned()), "{shown:?}");
}

#[test]
fn waterfall_labels_wider_than_their_bars_are_shown_until_they_overlap() {
    let names: Vec<String> = (0..12).map(|i| format!("C{i}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let dv = dataview(&names, &[("M", vec![Some(1_234_567.0); 12])]);
    let shown = |w: f64| {
        let look = objects(&[
            ("labels", "show", "true"),
            ("labels", "labelDisplayUnits", "1D"),
        ]);
        let g = render_with("waterfallChart", &dv, look, w, 400.0);
        texts(class_group(&g, "pbi-data-labels").unwrap()).len()
    };

    let (narrow, wide) = (shown(420.0), shown(1400.0));

    assert_eq!(wide, 13);
    assert!(narrow > 3 && narrow < 13, "{narrow}");
}

#[test]
fn a_reference_line_outside_the_points_makes_both_axes_of_a_scatter_chart_longer() {
    let mut dv = dataview(
        &["A", "B"],
        &[("Across", some(&[1.0, 9.0])), ("Up", some(&[2.0, 8.0]))],
    );
    dv.metadata[1].roles = vec!["X".into()];
    let both = objects(&[
        ("xAxisReferenceLine", "show", "true"),
        ("xAxisReferenceLine", "value", "30D"),
        ("y1AxisReferenceLine", "show", "true"),
        ("y1AxisReferenceLine", "value", "-20D"),
    ]);

    let g = render_with("scatterChart", &dv, both, 400.0, 250.0);

    assert_eq!(lines_in(&g, "pbi-analytics").len(), 2);
}

#[test]
fn a_flat_zoom_slider_shows_the_labels_of_its_axis_under_it() {
    let dv = dataview(&["A", "B"], &[("M", some(&[10.0, 20.0]))]);
    let drawn = |labels: &str| {
        let zoom = objects(&[("zoom", "show", "true"), ("zoom", "showLabels", labels)]);
        let g = render_with("clusteredBarChart", &dv, zoom, 400.0, 250.0);
        let slider = lines_in(&g, "pbi-zoom")[0].y;
        let nodes = text_nodes(&g);
        let twenties: Vec<f64> = nodes
            .iter()
            .filter(|t| t.text == "20")
            .map(|t| t.y)
            .collect();
        (slider, twenties)
    };

    let (bare, one) = drawn("false");
    let (raised, two) = drawn("true");

    assert_eq!((one.len(), two.len()), (1, 2));
    assert!((10.0..20.0).contains(&(bare - raised)), "{bare} {raised}");
    assert!(two[0] < raised && two[1] > raised);
}

fn drawn_paths(g: &Group, class: &str) -> Vec<Vec<(f64, f64)>> {
    let group = class_group(g, class).unwrap();
    let paths = group.children.iter().filter_map(|c| match c {
        Node::Path(p) => Some(p),
        _ => None,
    });
    paths
        .map(|p| {
            let ends = p.d.segs.iter().filter_map(|s| match *s {
                PathSeg::MoveTo(x, y) | PathSeg::LineTo(x, y) => Some((x, y)),
                _ => None,
            });
            ends.collect()
        })
        .collect()
}

fn line_of_type(kind: &str, line_type: &str, more: &[(&str, &str, &str)]) -> Group {
    let dv = dataview(
        &["A", "B", "C", "D"],
        &[("M", some(&[10.0, 30.0, 30.0, 20.0]))],
    );
    let mut settings = vec![("lineStyles", "lineChartType", line_type)];
    settings.extend(more);
    render_with(kind, &dv, objects(&settings), 400.0, 250.0)
}

#[test]
fn a_smooth_line_curves_through_its_points_without_going_past_them() {
    let straight = drawn_paths(&line_of_type("lineChart", "'linear'", &[]), "pbi-lines").remove(0);

    let smooth = drawn_paths(&line_of_type("lineChart", "'smooth'", &[]), "pbi-lines").remove(0);

    assert_eq!(straight.len(), 4);
    assert!(smooth.len() > 12, "{}", smooth.len());
    assert!(straight.iter().all(|p| smooth.contains(p)), "{smooth:?}");
    let top = straight[1].1;
    assert!(smooth.iter().all(|p| p.1 >= top - 1e-9), "{smooth:?}");
    let between = |a: usize| {
        let (from, to) = (straight[a], straight[a + 1]);
        let inner = smooth.iter().filter(move |p| p.0 > from.0 && p.0 < to.0);
        inner.map(move |p| {
            let t = (p.0 - from.0) / (to.0 - from.0);
            from.1 + (to.1 - from.1) * t - p.1
        })
    };
    assert!(between(0).all(|above| above > 0.0));
    assert!(between(2).all(|above| above > 0.0));
    assert!(smooth.windows(2).all(|p| p[0].0 < p[1].0));
}

#[test]
fn a_stepped_line_changes_halfway_two_points() {
    let straight = drawn_paths(&line_of_type("lineChart", "'linear'", &[]), "pbi-lines").remove(0);

    let step = drawn_paths(&line_of_type("lineChart", "'step'", &[]), "pbi-lines").remove(0);

    let half = (straight[0].0 + straight[1].0) / 2.0;
    assert_eq!(
        step[..4],
        [
            straight[0],
            (half, straight[0].1),
            (half, straight[1].1),
            straight[1]
        ]
    );
    assert_eq!(step.len(), 10);
}

#[test]
fn an_area_follows_the_curve_of_its_line() {
    let line = drawn_paths(&line_of_type("areaChart", "'smooth'", &[]), "pbi-lines").remove(0);
    let area = drawn_paths(&line_of_type("areaChart", "'smooth'", &[]), "pbi-areas").remove(0);
    assert_eq!(area[..line.len()], line);
}

#[test]
fn a_smooth_line_between_two_points_is_straight() {
    let two = dataview(&["A", "B"], &[("M", some(&[10.0, 30.0]))]);
    let smooth = objects(&[("lineStyles", "lineChartType", "'smooth'")]);

    let g = render_with("lineChart", &two, smooth, 400.0, 250.0);

    assert_eq!(drawn_paths(&g, "pbi-lines")[0].len(), 2);
}

fn labels_of(measure: &str, position: &str, all: Json) -> Json {
    json!({"labels": [
        {"properties": all},
        {
            "properties": {"showSeries": lit("true"), "labelPosition": lit(position)},
            "selector": {"metadata": format!("T.{measure}")}
        }
    ]})
}

fn columns_with_a_line(kind: &str, position: &str, background: &str, width: f64) -> Group {
    let bars = vec![Some(2_770_000.0); 6];
    let line = some(&[3.061e6, 3.063e6, 3.064e6, 3.066e6, 3.0685e6, 3.073e6]);
    let dv = dataview(&MONTHS, &[("Bars", bars), ("2:Line", line)]);
    let all = json!({
        "show": lit("true"),
        "labelDisplayUnits": lit("0D"),
        "enableBackground": lit(background)
    });
    render_with(kind, &dv, labels_of("Bars", position, all), width, 350.0)
}

const COMBO: &str = "lineClusteredColumnComboChart";

fn column_labels(g: &Group) -> Vec<String> {
    let mut found = Vec::new();
    walk(g, &mut |g| {
        if g.class.as_deref() == Some("pbi-data-labels") {
            found.extend(texts(g));
        }
    });
    found.retain(|t| !t.ends_with('K'));
    found
}

#[test]
fn a_label_inside_a_narrow_column_is_cut_and_left_out_when_its_box_is_too_wide() {
    let base = |background: &str, width: f64| {
        column_labels(&columns_with_a_line(
            COMBO,
            "'InsideBase'",
            background,
            width,
        ))
    };

    let (wide, cut, bare) = (
        base("true", 480.0),
        base("true", 370.0),
        base("false", 370.0),
    );
    let stacked = columns_with_a_line("lineStackedColumnComboChart", "'InsideBase'", "true", 480.0);

    assert_eq!(wide, vec!["2.8M"; 6]);
    assert!(cut.iter().all(|t| t.ends_with('…')), "{cut:?}");
    assert!(
        bare.iter().all(|t| t.ends_with('…')) && bare.len() == 6,
        "{bare:?}"
    );
    assert_eq!(column_labels(&stacked), vec!["2.8M"; 6]);
    let widths = (300..480).map(|w| base("true", f64::from(w)).len());
    assert!(widths.min() == Some(0));
}

#[test]
fn a_label_at_the_base_of_a_column_stands_at_its_foot_in_its_own_color() {
    let place = |position: &str, background: &str| {
        let g = columns_with_a_line(COMBO, position, background, 700.0);
        let bar = bar_rects(&g)[0].2;
        let label = text_nodes(&g)
            .into_iter()
            .find(|t| t.text == "2.8M")
            .unwrap();
        (bar, label)
    };

    let (bar, base) = place("'InsideBase'", "true");
    let (_, bare) = place("'InsideBase'", "false");
    let (_, end) = place("'InsideEnd'", "true");
    let (_, center) = place("'InsideCenter'", "true");

    assert!(bar.bottom() - base.y < 20.0 && base.y < bar.bottom());
    assert!(base.y < bare.y);
    assert!(end.y - bar.y < 25.0 && end.y > bar.y);
    assert!((center.y - bar.y - bar.height / 2.0).abs() < 8.0);
    assert_eq!(bare.style.color, base.style.color);
}

#[test]
fn boxed_labels_above_narrow_columns_are_left_out_where_their_boxes_touch() {
    let shown = |width: f64| {
        column_labels(&columns_with_a_line(COMBO, "'OutsideEnd'", "true", width)).len()
    };

    assert_eq!(shown(700.0), 6);
    assert!(shown(290.0) < 6);
}

#[test]
fn a_combo_chart_keeps_room_for_a_label_above_its_columns_wherever_the_label_is() {
    let top = |labels: Json| {
        let dv = dataview(&["A"], &[("Bars", some(&[2.9])), ("2:Line", some(&[50.0]))]);
        bar_rects(&render_with(COMBO, &dv, labels, 400.0, 250.0))[0]
            .2
            .y
    };
    let shown = json!({"show": lit("true")});

    let with = top(labels_of("Bars", "'InsideBase'", shown));

    assert!(with > top(Json::Null) + 10.0);
}

#[test]
fn labels_in_the_thousands_of_the_second_axis_keep_the_decimals_of_millions() {
    let shown = label_texts(&columns_with_a_line(COMBO, "'InsideBase'", "true", 700.0));

    assert!(shown.contains(&"3,068.5K".to_owned()), "{shown:?}");
}

#[test]
fn a_line_with_one_value_is_a_dot_of_its_own_size() {
    let dv = dataview(&["A", "B", "C"], &[("M", vec![None, Some(5.0), None])]);
    let size = |width: &str| {
        let look = objects(&[("lineStyles", "strokeWidth", width)]);
        let g = render_with("lineChart", &dv, look, 400.0, 250.0);
        let group = class_group(&g, "pbi-lines").unwrap().clone();
        let dot = group.children.iter().find_map(|c| match c {
            Node::Path(p) => p.d.bounds(),
            _ => None,
        });
        dot.unwrap().width
    };

    let (thin, thick) = (size("1.5D"), size("6D"));

    assert!(
        (thin - 9.0).abs() < 0.1 && close(thin, thick),
        "{thin} {thick}"
    );
}

#[test]
fn an_axis_of_one_value_goes_a_fifth_to_both_sides() {
    assert_eq!(scale::around(0.0), (-1.0, 1.0));
    assert_eq!(scale::around(3.0), (2.0, 4.0));
    assert_eq!(scale::around(-52.0), (-62.0, -42.0));
    assert!(close(scale::around(0.5).1, 0.6));
    assert_eq!(scale::count_around(8, (0.4, 0.6)), 8);
    assert_eq!(scale::count_around(8, (2.0, 4.0)), 3);
    assert_eq!(scale::count_around(8, (10.0, 16.0)), 6);
}

#[test]
fn a_line_and_a_scatter_chart_of_one_value_have_ticks_around_it() {
    let line = render(
        "lineChart",
        &dataview(&["A", "B"], &[("M", some(&[3.0, 3.0]))]),
    );
    let mut dv = dataview(&["A"], &[("Across", some(&[40.0])), ("Up", some(&[3.0]))]);
    dv.metadata[1].roles = vec!["X".into()];
    let scatter = render("scatterChart", &dv);

    for shown in [texts(&line), texts(&scatter)] {
        let ticks = ["2", "3", "4"].map(|t| shown.contains(&t.to_owned()));
        assert_eq!(ticks, [true; 3], "{shown:?}");
    }
    assert!(texts(&scatter).contains(&"40".to_owned()));
}

fn names_of(names: &[&str], width: f64, size: &str) -> Group {
    let dv = dataview(names, &[("M", vec![Some(5.0); names.len()])]);
    let look = objects(&[
        ("categoryAxis", "fontSize", size),
        ("categoryAxis", "showAxisTitle", "false"),
        ("valueAxis", "show", "false"),
        ("valueAxis", "showAxisTitle", "false"),
    ]);
    render_with("clusteredColumnChart", &dv, look, width, 300.0)
}

#[test]
fn names_wrap_and_a_word_that_does_not_fit_turns_them() {
    let names = [
        "North and south",
        "East and west",
        "Up and down",
        "Left and right",
    ];
    let one_space = ["Internationalization", "Beta two", "Gamma", "Delta"];

    let wrapped = texts(&names_of(&names, 260.0, "9D"));
    let long_word = texts(&names_of(&one_space, 260.0, "9D"));

    assert!(wrapped.contains(&"North".to_owned()) || wrapped.contains(&"North and".to_owned()));
    assert!(long_word.contains(&"Beta two".to_owned()), "{long_word:?}");
}

#[test]
fn a_turned_first_name_moves_the_columns_to_the_right() {
    let first = |name: &str, size: &str| {
        let names = [name, "Internationalization", "Up", "Down", "Left"];
        bar_rects(&names_of(&names, 260.0, size))[0].2.x
    };

    assert!(first("Internationalization", "9D") > first("Up", "9D") + 10.0);
    assert!(first("Internationalization", "8D") > first("Up", "8D"));
}

#[test]
fn names_wrap_when_most_show_as_many_letters_as_when_they_turn() {
    let one_long = ["Internationalization services", "Beta two", "Up", "Down"];
    let all_long = [
        "Internationalization up",
        "Responsibilities on",
        "Telecommunications in",
        "Characteristics of",
        "Representatives by",
        "Recommendations at",
    ];

    let wrapped = texts(&names_of(&one_long, 260.0, "8D"));
    let turned = texts(&names_of(&all_long, 390.0, "8D"));

    let cut = |t: &String| t.starts_with("Inter") && t.ends_with('…') && !t.contains(' ');
    assert!(wrapped.iter().any(cut), "{wrapped:?}");
    assert!(wrapped.contains(&"Beta two".to_owned()), "{wrapped:?}");
    assert!(
        turned.contains(&"Responsibilities on".to_owned()),
        "{turned:?}"
    );
}

#[test]
fn two_of_five_names_are_enough_to_wrap() {
    let names = [
        "Up and down it goes",
        "Internationalization up",
        "Responsibilities on",
        "Telecommunications in",
        "Now and then it is",
    ];

    let shown = texts(&names_of(&names, 325.0, "8D"));

    assert!(shown.contains(&"on".to_owned()), "{shown:?}");
}

fn stacks(kind: &str, first: &[f64], second: &[f64], more: &[(&str, &str, &str)]) -> Group {
    let mut look = vec![("totals", "show", "true")];
    look.extend(more);
    let dv = series_dataview(&["A", "B"], &[("M", some(first)), ("N", some(second))]);
    render_with(kind, &dv, objects(&look), 400.0, 250.0)
}

fn totals_of(g: &Group) -> Vec<pbi_render::scene::TextNode> {
    text_nodes(class_group(g, "pbi-totals").unwrap())
}

#[test]
fn the_total_of_a_column_below_zero_stands_under_it() {
    let negative = stacks("columnChart", &[-10.0, -20.0], &[-5.0, -7.0], &[]);
    let mixed = stacks("columnChart", &[-10.0, 20.0], &[5.0, 7.0], &[]);

    for g in [&negative, &mixed] {
        let lowest = |category: usize| {
            let bars = bar_rects(g).into_iter().filter(|b| b.1 == category);
            bars.map(|b| b.2.bottom()).fold(0.0, f64::max)
        };
        let totals = totals_of(g);
        assert!(totals[0].text.starts_with('-'), "{totals:?}");
        assert!(totals[0].y > lowest(0) + 5.0, "{totals:?}");
        assert!(totals.iter().all(|t| t.y < 240.0), "{totals:?}");
    }
    let above = &totals_of(&mixed)[1];
    let top = bar_rects(&mixed).into_iter().filter(|b| b.1 == 1);
    let top = top.map(|b| b.2.y).fold(f64::MAX, f64::min);
    assert!(above.y < top, "{above:?}");
}

#[test]
fn totals_stay_inside_an_axis_with_fixed_ends() {
    let end = [("valueAxis", "end", "20D")];
    let start = [("valueAxis", "start", "-20D")];

    let right = stacks("barChart", &[10.0, 20.0], &[5.0, 7.0], &end);
    let left = stacks("barChart", &[-10.0, -20.0], &[-5.0, -7.0], &start);
    let free = stacks("barChart", &[10.0, 20.0], &[5.0, 7.0], &[]);
    let column = stacks("columnChart", &[10.0, 20.0], &[5.0, 7.0], &end);

    let reach = |g: &Group| {
        bar_rects(g)
            .into_iter()
            .map(|b| b.2.right())
            .fold(0.0, f64::max)
    };
    let start_of = |g: &Group| {
        bar_rects(g)
            .into_iter()
            .map(|b| b.2.x)
            .fold(f64::MAX, f64::min)
    };
    let (long, below) = (&totals_of(&right)[1], &totals_of(&left)[1]);
    assert!(texts(&right).contains(&"20".to_owned()));
    assert!(reach(&right) > reach(&free) + 10.0);
    assert_eq!(long.text, "27");
    assert!(long.x < reach(&right) - 5.0, "{long:?}");
    assert_eq!(below.anchor, TextAnchor::End);
    assert!(below.x > start_of(&left) + 5.0, "{below:?}");
    let top = bar_rects(&column)
        .into_iter()
        .map(|b| b.2.y)
        .fold(f64::MAX, f64::min);
    assert!(totals_of(&column)[1].y > top, "{:?}", totals_of(&column));
}

#[test]
fn the_total_of_horizontal_stacks_stands_after_their_ends() {
    let totals = |sign: f64| {
        let look = objects(&[("labels", "show", "true"), ("totals", "show", "true")]);
        let values = [
            some(&[10.0 * sign, 20.0 * sign]),
            some(&[5.0 * sign, 7.0 * sign]),
        ];
        let [m, n] = values;
        let dv = series_dataview(&["A", "B"], &[("M", m), ("N", n)]);
        let g = render_with("stackedBarChart", &dv, look, 400.0, 250.0);
        let ends = bar_rects(&g).into_iter().filter(|b| b.1 == 1).map(|b| b.2);
        let ends: Vec<Rect> = ends.collect();
        let total = text_nodes(class_group(&g, "pbi-totals").unwrap());
        (
            ends,
            total.into_iter().find(|t| t.text.ends_with("27")).unwrap(),
        )
    };

    let (bars, after) = totals(1.0);
    let (negative, before) = totals(-1.0);

    assert!(bars.iter().all(|b| b.right() <= after.x), "{after:?}");
    assert!(after.x < 390.0);
    assert!(negative.iter().all(|b| b.x >= before.x), "{before:?}");
    assert_eq!(before.anchor, TextAnchor::End);
}

#[test]
fn columns_below_zero_keep_room_for_their_labels() {
    let labels = objects(&[("labels", "show", "true")]);
    let dv = dataview(&["A", "B"], &[("M", some(&[-99.0, 50.0]))]);
    let draw = |look: Json| render_with("clusteredColumnChart", &dv, look, 400.0, 250.0);

    let (plain, labelled) = (draw(Json::Null), draw(labels));

    assert!(label_texts(&labelled).contains(&"-99".to_owned()));
    let height = |g: &Group| bar_rects(g)[0].2.height;
    assert!(height(&labelled) < height(&plain));
}

#[test]
fn the_second_axis_of_a_line_chart_has_its_own_object() {
    let dv = dataview(
        &["A", "B"],
        &[("M", some(&[1.0, 2.0])), ("2:Share", some(&[500.0, 900.0]))],
    );
    let draw = |entries: &[(&str, &str, &str)]| {
        let g = render_with("lineChart", &dv, objects(entries), 500.0, 300.0);
        texts(&g)
    };

    let titled = draw(&[("y2Axis", "secTitleText", "'Part'")]);
    let off = draw(&[("y2Axis", "show", "false")]);
    let ignored = draw(&[("valueAxis", "secShow", "false")]);

    assert!(titled.contains(&"Part".to_owned()), "{titled:?}");
    assert!(!off.contains(&"600".to_owned()), "{off:?}");
    assert!(ignored.contains(&"600".to_owned()), "{ignored:?}");
}

#[test]
fn lines_and_areas_have_a_second_axis_whatever_its_range_and_setting() {
    let dv = dataview(
        &["A", "B", "C"],
        &[
            ("M", some(&[18.0, 10.0, 24.0])),
            ("2:Part", some(&[8.0, 6.0, 4.0])),
        ],
    );
    let draw = |kind: &str, entries: &[(&str, &str, &str)]| {
        render_with(kind, &dv, objects(entries), 500.0, 300.0)
    };

    for (kind, filled) in [("lineChart", 0), ("areaChart", 2)] {
        let automatic = draw(kind, &[]);
        let mut fills = 0;
        walk(&automatic, &mut |g| {
            if g.class.as_deref() == Some("pbi-areas") {
                fills += g.children.len();
            }
        });
        assert_eq!(fills, filled, "{kind}");
        assert!(texts(&automatic).contains(&"Part".to_owned()), "{kind}");
        assert!(!texts(&automatic).contains(&"0".to_owned()), "{kind}");
        for object in ["valueAxis", "y2Axis"] {
            for value in ["true", "false"] {
                let set = draw(kind, &[(object, "secShow", value)]);
                assert_eq!(svg_of(set), svg_of(automatic.clone()), "{kind} {object}");
            }
        }
    }
}

#[test]
fn a_chart_with_only_a_second_axis_has_no_first_one() {
    let dv = dataview(
        &["A", "B", "C"],
        &[("2:Part", some(&[180.0, 100.0, 240.0]))],
    );

    for kind in ["lineChart", "areaChart"] {
        let g = render_with(kind, &dv, objects(&[]), 500.0, 300.0);

        let number = |t: &&pbi_render::scene::TextNode| t.text.parse::<f64>().is_ok();
        let nodes = text_nodes(&g);
        let ticks: Vec<_> = nodes.iter().filter(number).collect();
        assert!(ticks.len() > 2, "{kind} {ticks:?}");
        assert!(ticks.iter().all(|t| t.x > 400.0), "{kind} {ticks:?}");
        let titles = nodes.iter().filter(|t| t.text == "Part").count();
        assert_eq!(titles, 1, "{kind}");
    }
}

#[test]
fn a_stacked_area_adds_negative_values_to_the_series_below() {
    let dv = dataview(
        &["A", "B", "C"],
        &[
            ("M", some(&[-18.0, -10.0, -24.0])),
            ("N", some(&[1.0, 6.0, 0.0])),
        ],
    );
    let g = render("stackedAreaChart", &dv);

    let ticks = axis_numbers(&g);
    let highest = ticks.iter().map(|t| t.0).fold(f64::MIN, f64::max);
    assert!(highest.abs() < 0.01, "{ticks:?}");
    let zero = ticks.iter().map(|t| t.1).fold(f64::MAX, f64::min);
    let edges = area_edges(&g);
    assert!(edges[1].0 > zero + 10.0, "{edges:?} {zero}");
}

#[test]
fn a_stacked_area_of_one_series_starts_at_its_lowest_tick() {
    let one = dataview(&["A", "B", "C"], &[("M", some(&[18.0, 10.0, 24.0]))]);

    let ticks = axis_numbers(&render("stackedAreaChart", &one));

    assert!(ticks.iter().all(|t| t.0 > 0.0), "{ticks:?}");
    assert_eq!(ticks, axis_numbers(&render("areaChart", &one)));
}

fn axis_numbers(g: &Group) -> Vec<(f64, f64)> {
    let texts = text_nodes(g).into_iter();
    texts
        .filter_map(|t| Some((t.text.parse().ok()?, t.y)))
        .collect()
}

fn area_edges(g: &Group) -> Vec<(f64, f64)> {
    let mut found = Vec::new();
    walk(g, &mut |g| {
        if g.class.as_deref() != Some("pbi-areas") {
            return;
        }
        for node in &g.children {
            if let Node::Path(p) = node {
                let ys = p.d.segs.iter().copied().filter_map(|s| match s {
                    PathSeg::MoveTo(_, y) | PathSeg::LineTo(_, y) => Some(y),
                    _ => None,
                });
                found.push(ys.fold((f64::MAX, f64::MIN), |(lo, hi), y| (lo.min(y), hi.max(y))));
            }
        }
    });
    found
}

#[test]
fn an_area_fills_to_zero_or_to_the_edge_nearest_to_it() {
    let draw = |kind: &str, values: &[f64]| {
        let look = objects(&[("lineStyles", "areaShow", "true")]);
        let dv = dataview(&["A", "B", "C"], &[("M", some(values))]);
        let g = render_with(kind, &dv, look, 500.0, 300.0);
        let ticks = axis_numbers(&g);
        (area_edges(&g)[0], ticks)
    };

    for kind in ["areaChart", "lineChart"] {
        let (negative, ticks) = draw(kind, &[-18.0, -10.0, -24.0]);
        let top = ticks.iter().map(|t| t.1).fold(f64::MAX, f64::min);
        assert!(negative.0 < top + 3.0, "{kind} {negative:?} {ticks:?}");

        let (mixed, ticks) = draw(kind, &[2.0, 4.0, -1.0]);
        let zero = ticks.iter().find(|t| t.0 == 0.0).unwrap().1;
        assert!(
            mixed.0 < zero - 20.0 && mixed.1 > zero + 5.0,
            "{kind} {mixed:?} {zero}"
        );

        let (positive, ticks) = draw(kind, &[18.0, 10.0, 24.0]);
        let bottom = ticks.iter().map(|t| t.1).fold(f64::MIN, f64::max);
        assert!(
            (positive.1 - bottom).abs() < 12.0,
            "{kind} {positive:?} {ticks:?}"
        );
    }
}

#[test]
fn the_areas_of_both_axes_lie_under_all_lines() {
    let dv = dataview(
        &["A", "B"],
        &[("M", some(&[18.0, 10.0])), ("2:Part", some(&[8.0, 6.0]))],
    );
    let g = render("areaChart", &dv);

    let mut order = Vec::new();
    walk(&g, &mut |g| {
        if let Some(class @ ("pbi-areas" | "pbi-lines")) = g.class.as_deref() {
            order.push(class.to_owned());
        }
    });

    assert_eq!(order, ["pbi-areas", "pbi-areas", "pbi-lines", "pbi-lines"]);
}

#[test]
fn a_stacked_area_is_cut_at_a_fixed_start_above_zero() {
    let dv = dataview(
        &["A", "B"],
        &[("M", some(&[18.0, 10.0])), ("N", some(&[8.0, 6.0]))],
    );
    let look = objects(&[("valueAxis", "start", "5D")]);

    let g = render_with("stackedAreaChart", &dv, look, 500.0, 300.0);

    assert!(class_group(&g, "pbi-areas").unwrap().clip.is_some());
}

#[test]
fn a_stacked_area_chart_leaves_out_the_second_axis() {
    let first = ("M", some(&[18.0, 10.0]));
    let both = dataview(&["A", "B"], &[first.clone(), ("2:Part", some(&[8.0, 6.0]))]);
    let one = dataview(&["A", "B"], &[first]);

    let draw = |dv: &DataView| svg_of(render("stackedAreaChart", dv));

    assert_eq!(draw(&both), draw(&one));
}

#[test]
fn a_fixed_end_keeps_the_axes_of_a_combo_chart_apart() {
    let dv = dataview(
        &["A", "B"],
        &[("M", some(&[18.0, 24.0])), ("2:Part", some(&[8.0, 14.0]))],
    );
    let second = |entries: &[(&str, &str, &str)]| {
        let look = objects(entries);
        let g = render_with("lineClusteredColumnComboChart", &dv, look, 500.0, 300.0);
        let nodes = text_nodes(&g);
        let right = nodes.iter().filter(|t| t.x > 400.0);
        right.filter(|t| t.text.parse::<f64>().is_ok()).count()
    };

    assert_eq!(second(&[]), 0);
    for (name, value) in [
        ("start", "0D"),
        ("end", "40D"),
        ("secStart", "0D"),
        ("secEnd", "20D"),
    ] {
        assert!(second(&[("valueAxis", name, value)]) > 1, "{name}");
    }
}

#[test]
fn a_fixed_second_end_leaves_the_first_axis_of_a_combo_chart_as_it_is() {
    let ticks = |look: &[(&str, &str, &str)], line: [f64; 2]| {
        let dv = dataview(
            &["A", "B"],
            &[("M", some(&[18.0, 24.0])), ("2:Part", some(&line))],
        );
        let g = render_with(
            "lineClusteredColumnComboChart",
            &dv,
            objects(look),
            500.0,
            228.0,
        );
        let left = text_nodes(&g).into_iter().filter(|t| t.x < 60.0);
        let mut left: Vec<String> = left.map(|t| t.text).collect();
        left.retain(|t| t.parse::<f64>().is_ok());
        left
    };

    let merged = ticks(&[], [18.0, 24.0]);
    let fixed = ticks(&[("valueAxis", "secStart", "0D")], [4.0, 9.0]);

    assert_eq!(fixed, merged);
}

#[test]
fn a_line_that_ends_outside_its_axis_has_no_name() {
    let dv = dataview(
        &["A", "B"],
        &[
            ("Over", some(&[10.0, 90.0])),
            ("Under", some(&[12.0, 15.0])),
        ],
    );
    let look = objects(&[
        ("seriesLabels", "show", "true"),
        ("valueAxis", "end", "20D"),
    ]);

    let g = render_with("lineChart", &dv, look, 500.0, 300.0);

    let names = texts(class_group(&g, "pbi-series-labels").unwrap());
    assert_eq!(names, ["Under"]);
}

fn boxes_of(g: &Group, class: &str) -> Vec<(Rect, Paint)> {
    let mut found = Vec::new();
    walk(class_group(g, class).unwrap(), &mut |g| {
        for node in &g.children {
            if let Node::Rect(r) = node {
                found.push((r.rect, r.fill.unwrap()));
            }
        }
    });
    found
}

#[test]
fn a_box_behind_labels_is_faint_and_darker_in_a_combo_chart() {
    let dv = dataview(
        &["A", "B"],
        &[("M", some(&[18.0, 24.0])), ("2:Part", some(&[8.0, 14.0]))],
    );
    let on = [
        ("labels", "show", "true"),
        ("labels", "enableBackground", "true"),
    ];
    let paint = |kind: &str, look: &[(&str, &str, &str)]| {
        let g = render_with(kind, &dv, objects(look), 500.0, 300.0);
        boxes_of(&g, "pbi-data-labels")[0].1
    };
    let combo = "lineClusteredColumnComboChart";

    let faint = paint("clusteredColumnChart", &on);
    let dark = paint(combo, &on);
    let usual = paint(combo, &on[..1]);
    let own = [on[0], on[1], ("labels", "backgroundTransparency", "40D")];
    let set = paint("clusteredBarChart", &own);

    assert!(faint.color == Color::BLACK && close(faint.opacity, 0.1));
    assert!(dark.color == Color::BLACK && close(dark.opacity, 0.7));
    assert!(usual.color == Color::WHITE && close(usual.opacity, 0.7));
    assert!(set.color == Color::BLACK && close(set.opacity, 0.6));
}

#[test]
fn the_first_number_under_bars_has_room_beside_short_names() {
    let draw = |values: &[f64], look: &[(&str, &str, &str)]| {
        let dv = dataview(&["A", "B"], &[("M", some(values))]);
        let g = render_with("barChart", &dv, objects(look), 400.0, 250.0);
        let left = bar_rects(&g).iter().map(|b| b.2.x).fold(f64::MAX, f64::min);
        (left, texts(&g))
    };
    let start = [
        ("valueAxis", "start", "1200D"),
        ("valueAxis", "end", "1500D"),
    ];
    let hidden = [start[0], start[1], ("categoryAxis", "show", "false")];

    let (usual, _) = draw(&[12.0, 15.0], &[]);
    let (wide, shown) = draw(&[1260.0, 1500.0], &start);
    let (bare, _) = draw(&[1260.0, 1500.0], &hidden);

    assert!(shown.contains(&"1200".to_owned()), "{shown:?}");
    assert!((3.0..12.0).contains(&(wide - usual)), "{usual} {wide}");
    assert!(bare < usual, "{bare} {usual}");
}

#[test]
fn whole_numbers_below_10_000_stay_bare_across_a_scatter_chart() {
    let across = |format: Option<&str>, kind: pbi_model::DataType, high: f64| {
        let xs = [0.0, high / 2.0, high];
        let ys = [1.0, 2.0, 3.0];
        let mut dv = dataview(&["A", "B", "C"], &[("X", some(&xs)), ("Y", some(&ys))]);
        dv.metadata[1].roles = vec!["X".into()];
        dv.metadata[1].data_type = Some(kind);
        dv.metadata[1].format_string = format.map(str::to_owned);
        texts(&render_with(
            "scatterChart",
            &dv,
            objects(&[]),
            400.0,
            250.0,
        ))
    };
    let shows = |shown: &[String], label: &str| shown.iter().any(|t| t == label);
    let whole = || pbi_model::DataType::Int64;

    for format in [None, Some("0")] {
        let shown = across(format, whole(), 8000.0);
        assert!(shows(&shown, "8000"), "{format:?} {shown:?}");
    }
    assert!(shows(&across(None, whole(), 20_000.0), "20K"));
    assert!(shows(&across(Some("#,0"), whole(), 8000.0), "8K"));
    assert!(shows(
        &across(None, pbi_model::DataType::Double, 8000.0),
        "8K"
    ));
}

#[test]
fn the_box_of_a_total_passes_a_fixed_end_by_half_its_padding() {
    let draw = |side: f64, end: &str, value: &str| {
        let look = [
            ("valueAxis", end, value),
            ("totals", "enableBackground", "true"),
        ];
        let values = [[10.0, 20.0], [5.0, 7.0]].map(|v| v.map(|v| v * side));
        let g = stacks("barChart", &values[0], &values[1], &look);
        let bars: Vec<Rect> = bar_rects(&g).into_iter().map(|b| b.2).collect();
        (boxes_of(&g, "pbi-totals")[1].0, bars)
    };

    let (right, bars) = draw(1.0, "end", "20D");
    let edge = bars.iter().map(|b| b.right()).fold(f64::MIN, f64::max);
    assert!(close(right.right(), edge + 4.0), "{right:?} {edge}");

    let (left, bars) = draw(-1.0, "start", "-20D");
    let edge = bars.iter().map(|b| b.x).fold(f64::MAX, f64::min);
    assert!(close(left.x, edge - 4.0), "{left:?} {edge}");
}

#[test]
fn labels_and_totals_of_bars_stand_in_their_box_after_the_bar() {
    let dv = series_dataview(&["A", "B"], &[("M", some(&[18.0, 24.0]))]);
    for (kind, object, class) in [
        ("clusteredBarChart", "labels", "pbi-data-labels"),
        ("barChart", "totals", "pbi-totals"),
    ] {
        let look = objects(&[
            (object, "show", "true"),
            (object, "enableBackground", "true"),
        ]);

        let g = render_with(kind, &dv, look, 400.0, 250.0);

        let bars = bar_rects(&g);
        let boxes = boxes_of(&g, class);
        let labels = text_nodes(class_group(&g, class).unwrap());
        assert_eq!(boxes.len(), 2, "{kind}");
        for ((area, _), label) in boxes.iter().zip(&labels) {
            assert!(
                bars.iter().any(|b| close(b.2.right() + 4.0, area.x)),
                "{kind} {area:?} {bars:?}"
            );
            assert!(close(label.x, area.x + 8.0), "{kind}");
            assert!(area.right() <= 402.0, "{kind} {area:?}");
        }
    }
}

#[test]
fn a_label_in_a_bar_that_is_lower_than_its_box_is_left_out() {
    let dv = series_dataview(&["A", "B", "C"], &[("M", some(&[18.0, 24.0, 30.0]))]);
    let draw = |entries: &[(&str, &str, &str)]| {
        let g = render_with("barChart", &dv, objects(entries), 400.0, 130.0);
        class_group(&g, "pbi-data-labels").map_or(0, |g| text_nodes(g).len())
    };
    let on = [
        ("labels", "show", "true"),
        ("labels", "enableBackground", "true"),
    ];

    assert_eq!((draw(&on[..1]) > 0, draw(&on)), (true, 0));
}

#[test]
fn a_small_slice_has_its_label_when_there_is_room_for_it() {
    let look = objects(&[
        ("labels", "show", "true"),
        ("labels", "labelStyle", "'Percent of total'"),
    ]);
    let dv = dataview(
        &["A", "B", "C", "D", "E"],
        &[("M", some(&[61.0, 24.0, 7.5, 0.6, 6.9]))],
    );

    let shown = texts(&render_with("donutChart", &dv, look, 520.0, 330.0));

    assert!(shown.contains(&"0.6%".to_owned()), "{shown:?}");
}

#[test]
fn labels_in_a_low_chart_are_no_larger_than_its_axis_labels() {
    let size = |height: f64| {
        let look = objects(&[("labels", "show", "true"), ("labels", "fontSize", "14D")]);
        let g = render_with(
            "clusteredColumnChart",
            &dataview(&["A"], &[("M", some(&[7.0]))]),
            look,
            400.0,
            height,
        );
        let label = text_nodes(class_group(&g, "pbi-data-labels").unwrap()).remove(0);
        label.style.size_pt
    };

    assert!(close(size(180.0), 9.0) && close(size(400.0), 14.0));
}

#[test]
fn a_waterfall_label_without_room_above_stands_in_the_end_of_its_bar() {
    let look = objects(&[("labels", "show", "true"), ("valueAxis", "end", "100D")]);
    let dv = dataview(&["A", "B"], &[("M", some(&[100.0, -60.0]))]);
    let g = render_with("waterfallChart", &dv, look.clone(), 400.0, 300.0);
    let narrow = render_with("waterfallChart", &dv, look, 90.0, 300.0);
    let label = |g: &Group, text: &str| {
        let labels = text_nodes(class_group(g, "pbi-data-labels").unwrap());
        labels.into_iter().find(|t| t.text == text)
    };
    let bars = bar_rects(&g);

    let (up, down) = (label(&g, "100").unwrap(), label(&g, "-60").unwrap());

    let top = bars[0].2.y;
    assert!(up.y > top && up.y < top + 30.0, "{up:?}");
    assert!(down.y > bars[1].2.bottom());
    assert!(label(&narrow, "100").is_some_and(|t| t.y < up.y));
}

#[test]
fn the_only_number_on_an_axis_has_two_decimals_when_it_is_no_whole_number() {
    let mut half = by_number(&[2], &[5.0]);
    let category = &mut half.categorical.as_mut().unwrap().categories[0];
    category.values[0] = CellValue::new(Value::Double(7.5), "7.5");

    let g = render("clusteredColumnChart", &half);

    assert!(texts(&g).contains(&"7.50".to_owned()), "{:?}", texts(&g));

    let range = objects(&[
        ("categoryAxis", "start", "7D"),
        ("categoryAxis", "end", "8D"),
    ]);
    let g = render_with("clusteredColumnChart", &half, range, 400.0, 250.0);

    let shown = texts(&g);
    for tick in ["7.0", "7.5", "8.0"] {
        assert!(shown.contains(&tick.to_owned()), "{shown:?}");
    }
}

fn by_date(serials: &[f64]) -> DataView {
    let mut dv = by_number(&vec![0; serials.len()], &vec![5.0; serials.len()]);
    dv.metadata[0].data_type = Some(pbi_model::DataType::DateTime);
    dv.categorical.as_mut().unwrap().categories[0].values = serials
        .iter()
        .map(|s| CellValue::new(Value::from_oadate(*s).unwrap(), s.to_string()))
        .collect();
    dv
}

fn label_place(serials: &[f64], label: &str) -> f64 {
    let g = render_with("lineChart", &by_date(serials), objects(&[]), 420.0, 250.0);
    let places = text_places(&g);
    let found = places.iter().find(|(text, ..)| text == label);
    found.unwrap_or_else(|| panic!("{label} in {places:?}")).1
}

#[test]
fn the_first_and_last_label_of_a_date_axis_stay_inside_the_chart() {
    let tenth = 46_091.0;
    let days = [tenth, tenth + 4.0];
    let hours = [tenth, tenth + 1.0];

    assert!(label_place(&hours, "Mar 10 12 AM") > label_place(&days, "Mar 10") + 2.0);
    assert!(label_place(&hours, "Mar 11 12 AM") < label_place(&days, "Mar 14") - 5.0);
}

#[test]
fn one_date_stands_in_the_middle_however_long_its_label_is() {
    let year = label_place(&[46_023.0], "2026");

    assert!(close(label_place(&[46_091.625], "Mar 10 3 PM"), year));
}

#[test]
fn an_axis_with_one_date_follows_fixed_ends_unless_one_of_them_hides_it() {
    let tenth_of_march = 46_091.0;
    let one = by_date(&[tenth_of_march]);
    let draw = |ends: &[(&str, &str, &str)]| {
        let g = render_with("clusteredColumnChart", &one, objects(ends), 400.0, 250.0);
        let days = texts(&g).into_iter().filter(|t| t.starts_with("Mar"));
        (days.collect::<Vec<_>>(), bar_rects(&g)[0].2)
    };
    let start = |day| ("categoryAxis", "start", day);
    let end = |day| ("categoryAxis", "end", day);

    let (days, plain) = draw(&[]);
    assert_eq!(days, ["Mar 10"]);
    assert_eq!(
        draw(&[start("datetime'2026-04-01T00:00:00'")]),
        (days, plain)
    );

    let first = start("datetime'2026-03-01T00:00:00'");
    let (days, bar) = draw(&[first, end("datetime'2026-03-20T00:00:00'")]);
    assert_eq!(days, ["Mar 01", "Mar 08", "Mar 15"]);
    assert!(close(bar.width, plain.width) && bar.x < plain.x);

    let (days, bar) = draw(&[first]);
    assert_eq!(days, ["Mar 01", "Mar 03", "Mar 05", "Mar 07", "Mar 09"]);
    assert!(close(bar.width, plain.width) && bar.x > plain.x + 50.0);
}

#[test]
fn an_axis_with_one_number_follows_fixed_ends_unless_one_of_them_hides_it() {
    let one = by_number(&[2026], &[5.0]);
    let draw = |ends: &[(&str, &str, &str)]| {
        let g = render_with("clusteredColumnChart", &one, objects(ends), 400.0, 250.0);
        let years = texts(&g).into_iter().filter(|t| t.starts_with("20"));
        let bar = bar_rects(&g).first().map(|b| b.2);
        (years.collect::<Vec<_>>(), bar)
    };
    let start = |year| ("categoryAxis", "start", year);
    let end = |year| ("categoryAxis", "end", year);

    let (years, plain) = draw(&[]);
    let plain = plain.unwrap();
    assert_eq!(years, ["2026"]);
    for hiding in [start("2030D"), end("2020D")] {
        let (years, bar) = draw(&[hiding]);
        assert_eq!(
            (years.as_slice(), bar),
            (&["2026".to_owned()][..], Some(plain))
        );
    }

    let (years, bar) = draw(&[start("2020D"), end("2030D")]);
    assert!(
        years.len() > 2 && years.contains(&"2025".to_owned()),
        "{years:?}"
    );
    assert!(close(bar.unwrap().width, plain.width));

    let (years, bar) = draw(&[start("2020D")]);
    assert!(years.contains(&"2022".to_owned()), "{years:?}");
    assert!(bar.unwrap().x > plain.x + 50.0);
    let (_, bar) = draw(&[end("2030D")]);
    assert!(bar.unwrap().x < plain.x - 50.0);

    let (years, bar) = draw(&[start("2010D"), end("2020D")]);
    assert!(years.contains(&"2015".to_owned()) && !years.contains(&"2026".to_owned()));
    assert!(bar.is_none());
}

#[test]
fn a_date_axis_with_one_value_shows_a_bar_among_empty_places() {
    let g = render_with(
        "clusteredColumnChart",
        &by_number(&[2026], &[5.0]),
        Json::Null,
        400.0,
        250.0,
    );

    assert!(bar_rects(&g)[0].2.width < 120.0);
    assert!(texts(&g).contains(&"2026".to_owned()));
}

fn split_levels(kind: &str, outer: &[&str], inner: &[&str]) -> Group {
    let mut dv = dataview(inner, &[("M", vec![Some(5.0); inner.len()])]);
    dv.metadata.push(meta("Month", &["Category"], false));
    dv.categorical.as_mut().unwrap().categories.insert(
        0,
        CategoryColumn {
            meta_idx: 2,
            values: outer.iter().map(|c| cat_cell(c)).collect(),
        },
    );
    let look = objects(&[
        ("categoryAxis", "concatenateLabels", "false"),
        ("categoryAxis", "showAxisTitle", "true"),
    ]);
    render_with(kind, &dv, look, 500.0, 300.0)
}

#[test]
fn the_separators_beside_one_category_stand_at_the_ends_of_the_plot() {
    let g = split_levels("clusteredColumnChart", &["2026"], &["May"]);

    let axes = lines_in(&g, "pbi-axes");
    let plot = axes.iter().find(|l| l.width > 300.0).unwrap();
    let sides: Vec<f64> = axes
        .iter()
        .filter(|l| l.width == 0.0 && l.y >= plot.y)
        .map(|l| l.x)
        .collect();

    assert_eq!(sides.len(), 2, "{axes:?}");
    assert!((sides[1] - sides[0] - plot.width).abs() < 2.0, "{sides:?}");
}

#[test]
fn outer_levels_of_horizontal_bars_stand_turned_beside_their_group() {
    let years = ["2025", "2025", "2026", "2026"];
    let g = split_levels("clusteredBarChart", &years, &["Nov", "Dec", "Jan", "Feb"]);

    let mut turned = Vec::new();
    walk(&g, &mut |g| {
        for c in &g.children {
            if let (Some(m), Node::Text(t)) = (&g.transform, c) {
                turned.push((t.text.clone(), m.b * t.x + m.d * t.y + m.f));
            }
        }
    });
    let flat = text_places(&g);
    let row = |name: &str| flat.iter().find(|t| t.0 == name).unwrap().2;
    let middle = |name: &str| turned.iter().find(|t| t.0 == name).unwrap().1;

    assert!(row("Nov") < row("Dec") && row("Dec") < row("Jan"));
    assert!(
        (row("Nov")..row("Dec")).contains(&middle("2025")),
        "{turned:?}"
    );
    assert!(
        (row("Jan")..row("Feb")).contains(&middle("2026")),
        "{turned:?}"
    );
    assert!(turned.iter().any(|t| t.0 == "Cat"), "{turned:?}");
}

fn step_and_thickness(width: Option<&str>, places: f64) -> (f64, f64, usize) {
    let names: Vec<String> = (0..30).map(|i| format!("P{i}")).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let dv = dataview(&refs, &[("M", vec![Some(5.0); 30])]);
    let mut look = vec![
        ("categoryAxis", "showAxisTitle", "false"),
        ("valueAxis", "show", "false"),
        ("valueAxis", "showAxisTitle", "false"),
    ];
    look.extend(width.map(|w| ("categoryAxis", "preferredCategoryWidth", w)));
    let g = render_with("clusteredColumnChart", &dv, objects(&look), places, 300.0);
    let bars = bar_rects(&g);
    (bars[1].2.x - bars[0].2.x, bars[0].2.width, bars.len())
}

#[test]
fn a_chosen_width_of_the_categories_fills_a_scrolling_axis_exactly() {
    let (step, thick, _) = step_and_thickness(Some("45D"), 400.0);

    assert!((thick / step - 0.8).abs() < 0.03, "{thick} {step}");
    assert!((45.0..48.0).contains(&step), "{step}");
}

#[test]
fn a_chosen_width_under_twenty_is_ignored() {
    assert_eq!(
        step_and_thickness(Some("10D"), 400.0),
        step_and_thickness(None, 400.0)
    );
}

#[test]
fn labels_have_a_decimal_while_the_axis_has_steps_under_ten_of_its_unit() {
    let dv = dataview(&["A", "B"], &[("M", some(&[6_100_000.0, 24_400_000.0]))]);
    let look = objects(&[("labels", "show", "true")]);
    let shown = |height: f64| {
        let g = render_with("clusteredColumnChart", &dv, look.clone(), 400.0, height);
        label_texts(&g)
    };

    assert_eq!(shown(220.0), ["6M", "24M"]);
    assert_eq!(shown(700.0), ["6.1M", "24.4M"]);
}

#[test]
fn a_pie_that_shows_its_data_leaves_out_the_shares() {
    let dv = dataview(&["A", "B"], &[("M", some(&[30.0, 70.0]))]);
    let look = objects(&[
        ("labels", "show", "true"),
        ("labels", "labelStyle", "'Data'"),
    ]);

    let shown = texts(&render_with("pieChart", &dv, look, 400.0, 300.0));

    assert!(shown.contains(&"70".to_owned()), "{shown:?}");
    assert!(!shown.iter().any(|t| t.contains('%')), "{shown:?}");
}

#[test]
fn bars_keep_room_for_the_labels_of_bars_that_are_scrolled_out_of_view() {
    let names: Vec<String> = (0..12).map(|i| format!("P{i}")).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let values: Vec<f64> = (1..=12).map(|i| f64::from(i) * 2.5).collect();
    let dv = dataview(&refs, &[("M", some(&values))]);
    let first = |show: &str| {
        let look = objects(&[("labels", "show", show)]);
        bar_rects(&render_with("clusteredBarChart", &dv, look, 260.0, 200.0))[0]
            .2
            .width
    };

    assert!(first("true") < first("false"));
}

fn on_fixed_axis(values: &[f64], ends: &[(&str, &str, &str)]) -> Group {
    let names: Vec<String> = (0..values.len()).map(|i| format!("P{i}")).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let dv = dataview(&refs, &[("M", some(values))]);
    let mut look = vec![
        ("lineStyles", "showMarker", "true"),
        ("labels", "show", "true"),
    ];
    look.extend(ends);
    render_with("lineChart", &dv, objects(&look), 500.0, 300.0)
}

#[test]
fn markers_and_lines_are_cut_one_unit_outside_a_fixed_axis() {
    let g = on_fixed_axis(&[10.0, 20.0], &[("valueAxis", "end", "20D")]);

    let clip = |class: &str| class_group(&g, class).unwrap().clip.unwrap().rect;
    let lines = lines_in(&g, "pbi-axes");
    let top = lines.iter().map(|l| l.y).fold(f64::MAX, f64::min);

    assert_eq!(clip("pbi-points").y, clip("pbi-lines").y);
    assert!((top - clip("pbi-points").y - 1.0).abs() < 1.0, "{top}");
}

#[test]
fn a_point_just_outside_a_fixed_axis_keeps_its_label_and_one_far_out_does_not() {
    let g = on_fixed_axis(&[20.0, 10.0, 4.9, 4.2], &[("valueAxis", "start", "5D")]);
    let shown = label_texts(&g);

    assert!(shown.contains(&"4.9".to_owned()), "{shown:?}");
    assert!(!shown.contains(&"4.2".to_owned()), "{shown:?}");
}

#[test]
fn the_title_under_named_lines_stands_in_the_middle_with_their_names() {
    let dv = dataview(&["A", "B"], &[("Long name", some(&[1.0, 2.0]))]);
    let title = |named: &str| {
        let look = objects(&[
            ("seriesLabels", "show", named),
            ("categoryAxis", "showAxisTitle", "true"),
        ]);
        let g = render_with("lineChart", &dv, look, 500.0, 300.0);
        text_nodes(&g)
            .into_iter()
            .find(|t| t.text == "Cat")
            .unwrap()
            .x
    };

    assert!((title("true") - title("false")).abs() < 1.0);
}

#[test]
fn a_second_axis_has_the_room_of_the_font_of_the_first() {
    let dv = dataview(
        &["A", "B"],
        &[
            ("Bars", some(&[1.0, 2.0])),
            ("2:Line", some(&[800.0, 900.0])),
        ],
    );
    let right = |second: &str, first: &str| {
        let look = objects(&[
            ("valueAxis", "secFontSize", second),
            ("valueAxis", "fontSize", first),
        ]);
        let g = render_with("lineClusteredColumnComboChart", &dv, look, 500.0, 300.0);
        bar_rects(&g).last().unwrap().2.right()
    };

    assert_eq!(right("9D", "9D"), right("18D", "9D"));
    assert!(right("9D", "18D") < right("9D", "9D"));
}

fn has_turned(g: &Group, name: &str) -> bool {
    let mut turned = false;
    walk(g, &mut |g| {
        let slanted = g.transform.is_some_and(|m| m.b != 0.0);
        let named = |c: &Node| matches!(c, Node::Text(t) if t.text.starts_with(name));
        turned |= slanted && g.children.iter().any(named);
    });
    turned
}

#[test]
fn names_turn_sooner_the_larger_their_font() {
    let names = [
        "2026-01", "2026-02", "2026-03", "2026-04", "2026-05", "2026-06",
    ];
    let turned = |size: &str| has_turned(&names_of(&names, 360.0, size), "2026");

    assert!(!turned("8D"));
    assert!(turned("12D"));
}

#[test]
fn wide_numbers_beside_a_narrow_chart_are_cut_at_a_quarter_of_it() {
    let dv = dataview(&["A"], &[("M", some(&[123_456_789_012.0]))]);
    let look = objects(&[("valueAxis", "labelDisplayUnits", "1D")]);
    let cut = |w: f64| {
        let g = render_with("clusteredColumnChart", &dv, look.clone(), w, 300.0);
        texts(&g).iter().any(|t| t.ends_with('…'))
    };

    assert!(cut(200.0));
    assert!(!cut(600.0));
}

#[test]
fn texts_in_a_narrow_chart_are_as_small_as_in_a_low_one() {
    let dv = dataview(&["A"], &[("M", some(&[7.0]))]);
    let look = objects(&[("labels", "show", "true"), ("labels", "fontSize", "12D")]);
    let size = |w: f64| {
        let g = render_with("lineChart", &dv, look.clone(), w, 400.0);
        let labels = text_nodes(class_group(&g, "pbi-data-labels").unwrap());
        labels[0].style.size_pt
    };

    assert!(close(size(220.0), 9.0) && close(size(400.0), 12.0));
}

#[test]
fn boxes_behind_labels_keep_other_labels_further_away() {
    let names: Vec<String> = (0..13).map(|i| format!("P{i}")).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let dv = dataview(&refs, &[("M", vec![Some(12_345.0); 13])]);
    let count = |boxed: &str, width: f64| {
        let look = objects(&[
            ("labels", "show", "true"),
            ("labels", "labelDisplayUnits", "1D"),
            ("labels", "labelPosition", "'Above'"),
            ("labels", "enableBackground", boxed),
        ]);
        label_texts(&render_with("lineChart", &dv, look, width, 300.0)).len()
    };
    let shown: Vec<_> = [300.0, 380.0, 420.0, 460.0, 500.0]
        .map(|w| (count("true", w), count("false", w)))
        .to_vec();

    assert!(shown.iter().all(|(boxed, bare)| boxed <= bare), "{shown:?}");
    assert!(shown.iter().any(|(boxed, bare)| boxed < bare), "{shown:?}");
}

#[test]
fn the_order_of_the_bars_does_not_change_the_room_for_their_labels() {
    let longest = |values: &[f64]| {
        let names: Vec<String> = (0..values.len()).map(|i| format!("P{i}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let dv = dataview(&refs, &[("M", some(values))]);
        let look = objects(&[("labels", "show", "true"), ("valueAxis", "show", "false")]);
        let g = render_with("clusteredBarChart", &dv, look, 413.0, 345.0);
        let bars = bar_rects(&g);
        let bar = bars
            .iter()
            .map(|b| b.2)
            .max_by(|a, b| a.width.total_cmp(&b.width));
        let labels = text_nodes(class_group(&g, "pbi-data-labels").unwrap());
        let label = labels.iter().find(|t| t.text == "68").unwrap().x;
        (label - bar.unwrap().right(), bar.unwrap().width)
    };

    let first = longest(&[68.0, 41.0, -30.0]);
    let last = longest(&[41.0, 68.0, -30.0]);

    assert!(first.0 > 0.0 && last.0 > 0.0, "{first:?} {last:?}");
    assert!((first.1 - last.1).abs() < 0.5, "{first:?} {last:?}");
}

#[test]
fn the_first_number_under_bars_without_names_keeps_its_left_half() {
    let start = |size: &str| {
        let dv = dataview(&["A"], &[("M", some(&[900_000.0]))]);
        let look = objects(&[
            ("categoryAxis", "show", "false"),
            ("categoryAxis", "showAxisTitle", "false"),
            ("valueAxis", "fontSize", size),
        ]);
        let g = render_with("hundredPercentStackedBarChart", &dv, look, 600.0, 500.0);
        bar_rects(&g)[0].2.x
    };

    assert!(
        start("24D") > start("8D") + 5.0,
        "{} {}",
        start("24D"),
        start("8D")
    );
}

#[test]
fn the_shorter_side_of_a_chart_limits_the_size_of_its_texts() {
    let dv = dataview(&["A"], &[("M", some(&[7.0]))]);
    let look = objects(&[
        ("labels", "show", "true"),
        ("labels", "fontSize", "30D"),
        ("valueAxis", "fontSize", "30D"),
    ]);
    let sizes = |w: f64, h: f64| {
        let g = render_with("clusteredColumnChart", &dv, look.clone(), w, h);
        let label = text_nodes(class_group(&g, "pbi-data-labels").unwrap())[0]
            .style
            .size_pt;
        let axis = text_nodes(class_group(&g, "pbi-axes").unwrap());
        let number = axis.iter().find(|t| t.text == "0").unwrap().style.size_pt;
        (label, number)
    };

    for (side, size) in [
        (239.0, 9.0),
        (240.0, 12.0),
        (319.0, 12.0),
        (320.0, 16.0),
        (459.0, 16.0),
        (460.0, 24.0),
        (539.0, 24.0),
        (540.0, 30.0),
    ] {
        assert_eq!(sizes(side, 700.0), (size, size), "{side} wide");
        assert_eq!(sizes(700.0, side), (size, size), "{side} high");
    }
}

#[test]
fn the_numbers_of_a_second_axis_have_the_size_that_fits_a_low_chart() {
    let dv = dataview(
        &["A", "B"],
        &[("M", some(&[5.0, 7.0])), ("2:N", some(&[500.0, 700.0]))],
    );
    let size = |h: f64| {
        let look = objects(&[
            ("valueAxis", "secShow", "true"),
            ("valueAxis", "secFontSize", "24D"),
        ]);
        let g = render_with("lineClusteredColumnComboChart", &dv, look, 413.0, h);
        let axis = text_nodes(class_group(&g, "pbi-axes").unwrap());
        let sizes = axis.iter().map(|t| t.style.size_pt);
        sizes.fold(0.0, f64::max)
    };

    assert_eq!((size(315.0), size(325.0)), (12.0, 16.0));
}

#[test]
fn labels_on_both_sides_that_leave_no_room_for_bars_are_left_out() {
    let dv = dataview(&["A", "B"], &[("M", some(&[68_000.0, -66_000.0]))]);
    let look = objects(&[
        ("labels", "show", "true"),
        ("labels", "labelDisplayUnits", "1D"),
        ("valueAxis", "show", "false"),
    ]);
    let drawn = |w: f64| {
        let g = render_with("clusteredBarChart", &dv, look.clone(), w, 200.0);
        let widths: Vec<f64> = bar_rects(&g).iter().map(|b| b.2.width).collect();
        (widths, label_texts(&g).len())
    };

    let (wide, both) = drawn(220.0);
    let (narrow, none) = drawn(100.0);

    assert_eq!((both, none), (2, 0));
    assert!(wide.iter().all(|w| *w > 20.0), "{wide:?}");
    assert!(narrow.iter().all(|w| *w > 20.0), "{narrow:?}");
}

#[test]
fn the_longest_bar_of_a_narrow_chart_has_its_label_inside_unless_asked_otherwise() {
    let dv = dataview(&["A", "B"], &[("M", some(&[3_400.0, 6_800.0]))]);
    let past_the_bar = |w: f64, position: &str| {
        let look = objects(&[
            ("labels", "show", "true"),
            ("labels", "labelDisplayUnits", "1D"),
            ("labels", "labelPosition", position),
            ("valueAxis", "show", "false"),
        ]);
        let g = render_with("clusteredBarChart", &dv, look, w, 200.0);
        let labels = text_nodes(class_group(&g, "pbi-data-labels").unwrap());
        bar_rects(&g)
            .iter()
            .zip(&labels)
            .map(|(bar, label)| label.x > bar.2.right())
            .collect::<Vec<_>>()
    };

    assert_eq!(past_the_bar(150.0, "'Auto'"), [true, false]);
    assert_eq!(past_the_bar(150.0, "'OutsideEnd'"), [true, true]);
    assert_eq!(past_the_bar(400.0, "'Auto'"), [true, true]);
}

#[test]
fn a_label_that_just_fits_in_its_bar_stands_in_the_middle_of_it() {
    let dv = dataview(&["A", "B"], &[("M", some(&[34_000.0, 68_000.0]))]);
    let look = objects(&[
        ("labels", "show", "true"),
        ("labels", "labelDisplayUnits", "1D"),
        ("labels", "labelPosition", "'InsideEnd'"),
    ]);
    let mut tight = 0;

    for w in 60..200 {
        let g = render_with("clusteredBarChart", &dv, look.clone(), f64::from(w), 200.0);
        let bar = bar_rects(&g)[1].2;
        for label in text_nodes(class_group(&g, "pbi-data-labels").unwrap()) {
            let long = FontBook::shared()
                .measure(&label.text, &label.style, None)
                .width;
            if label.text != "68000" || bar.width > long + 16.0 {
                continue;
            }
            tight += 1;
            let (before, after) = (label.x - long - bar.x, bar.right() - label.x);
            assert!((before - after).abs() < 0.01, "{w}: {before} {after}");
        }
    }

    assert!(tight > 0);
}

#[test]
fn labels_beside_bars_have_the_decimals_of_the_axis_that_is_drawn() {
    let dv = dataview(&["A", "B"], &[("M", some(&[1_170_000.0, 1_400_000.0]))]);
    let look = objects(&[("labels", "show", "true")]);
    let decimals = |t: &str| {
        t.trim_end_matches('M')
            .split('.')
            .nth(1)
            .map_or(0, str::len)
    };
    let mut seen = std::collections::BTreeSet::new();

    for w in (260..420).step_by(2) {
        let g = render_with("clusteredBarChart", &dv, look.clone(), f64::from(w), 220.0);
        let axis = decimals(&texts(class_group(&g, "pbi-axes").unwrap())[0]);
        let labels = label_texts(&g);
        seen.insert(axis);
        assert!(
            labels.iter().all(|t| decimals(t) == axis + 1),
            "{w} {labels:?}"
        );
    }

    assert_eq!(seen.into_iter().collect::<Vec<_>>(), [0, 1]);
}

#[test]
fn a_pie_with_a_label_style_that_power_bi_does_not_know_shows_the_category() {
    let dv = dataview(&["A", "B"], &[("M", some(&[30.0, 70.0]))]);
    for style in [
        "'Data value'",
        "'Category, data value'",
        "'All detail labels'",
    ] {
        let look = objects(&[("legend", "show", "false"), ("labels", "labelStyle", style)]);

        let shown = texts(&render_with("pieChart", &dv, look, 400.0, 300.0));

        assert_eq!(shown, ["A", "B"], "{style}");
    }
}

#[test]
fn labels_of_a_narrow_pie_keep_their_size() {
    let dv = dataview(&["A", "B"], &[("M", some(&[30.0, 70.0]))]);
    let look = objects(&[("legend", "show", "false"), ("labels", "fontSize", "12D")]);

    let g = render_with("pieChart", &dv, look, 200.0, 300.0);

    let sizes: Vec<f64> = text_nodes(&g).iter().map(|t| t.style.size_pt).collect();
    assert!(
        !sizes.is_empty() && sizes.iter().all(|s| *s == 12.0),
        "{sizes:?}"
    );
}
