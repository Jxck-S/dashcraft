//! Basic visuals on synthetic visuals and DataViews (no fixture files):
//! textbox paragraphs, lists and alignment; shapes; buttons and their
//! actions; page and bookmark navigators; bookmark visibility; cards (single, multi, blank, error, label clipping); the
//! placeholder; images (image visual, page background); page orchestration;
//! SVG output.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod query_support;

use pbi_engine::Value;
use pbi_model::{Bookmark, Page, Position, Report, Visual, VisualKind};
use pbi_render::dataview::{
    CellValue, ColumnMeta, DataView, DataViewKind, FieldRef, FieldRefKind, TableData,
};
use pbi_render::images::{ImageResource, ImageSource, decode_image};
use pbi_render::layout::{FrameOptions, PageLayout, render_page_with};
use pbi_render::query::{
    FOCUS_MARGIN, FocusState, InteractionState, VisualQueryError, apply_bookmark, data_table_name,
};
use pbi_render::scene::{
    Color, Group, HitId, HitKind, Node, PathNode, Rect, Scene, TextAnchor, TextNode,
};
use pbi_render::svg::{SvgOptions, to_svg};
use pbi_render::text::{BundledFace, FontBook};
use pbi_render::theme::ThemeResolver;
use pbi_render::visuals::button::{self, ButtonAction};
use pbi_render::visuals::navigator::{self, Navigation};
use pbi_render::visuals::{
    PageRenderOptions, VisualCtx, render_report_page, render_visual, textbox,
};
use query_support::{env, measure, projection};
use serde_json::{Value as Json, json};

fn lit(raw: &str) -> Json {
    json!({"expr": {"Literal": {"Value": raw}}})
}

fn color(hex: &str) -> Json {
    json!({"solid": {"color": lit(&format!("'{hex}'"))}})
}

fn visual(name: &str, visual_type: &str, rect: (f64, f64, f64, f64)) -> Visual {
    Visual {
        name: name.into(),
        visual_type: visual_type.into(),
        position: Position {
            x: rect.0,
            y: rect.1,
            width: rect.2,
            height: rect.3,
            ..Position::default()
        },
        ..Visual::default()
    }
}

fn page_of(visuals: Vec<Visual>) -> Page {
    Page {
        name: "p".into(),
        width: 1280.0,
        height: 720.0,
        visuals,
        ..Page::default()
    }
}

/// Renders one visual's content with an optional query result.
fn render_one(v: &Visual, data: Option<&Result<DataView, VisualQueryError>>) -> (Group, Rect) {
    let page = page_of(vec![v.clone()]);
    let theme = ThemeResolver::default();
    let layout = PageLayout::compute(&page, None);
    let frame = layout.frame(&v.name).unwrap();
    let state = InteractionState::default();
    let ctx = VisualCtx {
        frame,
        visual: v,
        theme: &theme,
        fonts: FontBook::shared(),
        data,
        state: &state,
        nav: &pbi_render::visuals::navigator::EMPTY,
    };
    (render_visual(&ctx).unwrap_or_default(), frame.content)
}

/// A scene with the visuals' frames and contents.
fn scene_of(visuals: Vec<Visual>, data: &[(&str, DataView)]) -> Scene {
    let page = page_of(visuals);
    let report = Report::default();
    let theme = ThemeResolver::default();
    let state = InteractionState::default();
    let results: Vec<(String, Result<DataView, VisualQueryError>)> = data
        .iter()
        .map(|(n, d)| ((*n).to_owned(), Ok(d.clone())))
        .collect();
    render_page_with(
        &report,
        &page,
        &theme,
        &FrameOptions::default(),
        |frame, visual| {
            let ctx = VisualCtx {
                frame,
                visual,
                theme: &theme,
                fonts: FontBook::shared(),
                data: results
                    .iter()
                    .find(|(n, _)| *n == visual.name)
                    .map(|(_, r)| r),
                state: &state,
                nav: &pbi_render::visuals::navigator::EMPTY,
            };
            render_visual(&ctx)
        },
    )
}

/// Text nodes with their absolute x (group transforms applied to x only:
/// translate + horizontal scale).
fn texts(g: &Group) -> Vec<(f64, TextNode)> {
    fn walk(g: &Group, a: f64, e: f64, out: &mut Vec<(f64, TextNode)>) {
        let (a, e) = match g.transform {
            Some(t) => (a * t.a, a * t.e + e),
            None => (a, e),
        };
        for c in &g.children {
            match c {
                Node::Text(t) => out.push((a * t.x + e, t.clone())),
                Node::Group(g) => walk(g, a, e, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(g, 1.0, 0.0, &mut out);
    out
}

fn text_of<'a>(all: &'a [(f64, TextNode)], s: &str) -> &'a (f64, TextNode) {
    all.iter().find(|(_, t)| t.text == s).unwrap_or_else(|| {
        panic!(
            "no text {s:?} in {:?}",
            all.iter().map(|t| &t.1.text).collect::<Vec<_>>()
        )
    })
}

/// Texts that are not clipped away by an ancestor group clip (groups with
/// clips here are untransformed).
fn visible_texts(g: &Group) -> Vec<String> {
    fn walk(g: &Group, clip: Option<Rect>, out: &mut Vec<String>) {
        let clip = match (g.clip.map(|c| c.rect), clip) {
            (Some(a), Some(b)) => Some(a.intersect(&b).unwrap_or(Rect::new(a.x, a.y, 0.0, 0.0))),
            (a, b) => a.or(b),
        };
        for c in &g.children {
            match c {
                Node::Text(t) => {
                    let top = t.y - t.style.size_px() * 0.7;
                    if clip.is_none_or(|c| top < c.bottom() && t.y > c.y) {
                        out.push(t.text.clone());
                    }
                }
                Node::Group(g) => walk(g, clip, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(g, None, &mut out);
    out
}

fn paths(g: &Group) -> Vec<PathNode> {
    let mut out = Vec::new();
    for c in &g.children {
        match c {
            Node::Path(p) => out.push(p.clone()),
            Node::Group(g) => out.extend(paths(g)),
            _ => {}
        }
    }
    out
}

fn find_group<'a>(g: &'a Group, id: &HitId) -> Option<&'a Group> {
    if g.id.as_ref() == Some(id) {
        return Some(g);
    }
    g.children.iter().find_map(|c| match c {
        Node::Group(g) => find_group(g, id),
        _ => None,
    })
}

fn meta(name: &str, role: &str, is_measure: bool) -> ColumnMeta {
    ColumnMeta {
        roles: vec![role.into()],
        query_ref: format!("Orders.{name}"),
        display_name: name.into(),
        source: FieldRef {
            kind: if is_measure {
                FieldRefKind::Measure
            } else {
                FieldRefKind::Column
            },
            entity: Some("Orders".into()),
            property: Some(name.into()),
            aggregation: None,
            hierarchy: None,
            source_name: format!("Orders[{name}]"),
        },
        is_measure,
        format_string: None,
        data_type: None,
        expression: None,
        sort: None,
        sort_order: None,
        hidden: false,
    }
}

fn single(name: &str, cell: CellValue) -> DataView {
    DataView {
        kind: DataViewKind::Single,
        metadata: vec![meta(name, "Data", true)],
        single: Some(cell),
        ..DataView::default()
    }
}

fn int(n: i64) -> CellValue {
    CellValue::new(Value::Integer(n), n.to_string())
}

// ---------------------------------------------------------------- textbox

fn textbox(name: &str, rect: (f64, f64, f64, f64), paragraphs: Json) -> Visual {
    let mut v = visual(name, "textbox", rect);
    v.objects = json!({"general": [{"properties": {"paragraphs": paragraphs}}]});
    v.container_objects = json!({"border": [{"properties": {"show": lit("true")}}]});
    v
}

#[test]
fn textbox_spacer_paragraph_and_centered_bold_title() {
    let v = textbox(
        "title",
        (40.0, 10.0, 452.0, 116.0),
        json!([
            {"textRuns": [{"value": " ", "textStyle": {"fontSize": "22pt"}}],
             "horizontalTextAlignment": "center"},
            {"textRuns": [{"value": "Acme Outfitters Sales Dashboard",
                           "textStyle": {"fontWeight": "bold", "fontFamily": "Calibri", "fontSize": "12pt"}}],
             "horizontalTextAlignment": "center"}
        ]),
    );
    let (g, content) = render_one(&v, None);
    let all = texts(&g);
    assert_eq!(all.len(), 1, "the spacer draws nothing");
    let (x, t) = text_of(&all, "Acme Outfitters Sales Dashboard");
    assert_eq!(t.style.weight, 700);
    assert_eq!(t.style.size_pt, 12.0, "Calibri is drawn at its size");
    assert_eq!(t.style.family, "Calibri");
    assert_eq!(t.style.face(), BundledFace::CarlitoBold);
    // As Power BI draws it: the baseline 60px below the top of a 116px
    // textbox at y=10 (22pt Segoe UI spacer line, then 12pt Calibri).
    assert!((t.y - 70.2).abs() < 0.5, "baseline {}", t.y);
    // Centred: the run starts half its width left of the centre.
    let width = pbi_render::visuals::common::text_width(FontBook::shared(), &t.text, &t.style);
    let center = content.x + content.width / 2.0;
    assert!(
        (x + width / 2.0 - center).abs() < 0.5,
        "{x} {width} {center}"
    );
}

#[test]
fn textbox_bullets_wrap_with_hanging_indent_and_scroll() {
    let run = |s: &str| json!({"textRuns": [{"value": s, "textStyle": {"fontFamily": "Calibri", "fontSize": "9pt"}}], "listType": "bullet"});
    let v = textbox(
        "bullets",
        (520.0, 60.0, 200.0, 84.0),
        json!([
            run("Pick a region or a year in the slicers on the left"),
            run("The cards and charts update with every selection you make"),
            run("Clear all slicers to see every store."),
        ]),
    );
    let (g, content) = render_one(&v, None);
    let all = texts(&g);
    let bullets: Vec<&(f64, TextNode)> = all.iter().filter(|(_, t)| t.text == "•").collect();
    assert_eq!(bullets.len(), 3);
    assert!(bullets.iter().all(|(_, t)| t.anchor == TextAnchor::End));
    // Text starts 1.5em (18px for 12px text) right of the content box,
    // the marker ends 0.3em before it.
    let lines: Vec<&(f64, TextNode)> = all.iter().filter(|(_, t)| t.text != "•").collect();
    assert!(lines.len() > 3, "long items wrap: {lines:?}");
    for (x, _) in &lines {
        assert!((x - (content.x + 18.0)).abs() < 1e-6, "hanging indent {x}");
    }
    assert!((bullets[0].0 - (content.x + 18.0 - 3.6)).abs() < 1e-6);
    // 9pt Calibri lines on the 12px Segoe UI strut: 16.17px pitch, first
    // baseline 12.95px below the top.
    assert!((lines[0].1.y - (content.y + 12.95)).abs() < 0.01);
    assert!((lines[1].1.y - lines[0].1.y - 16.17).abs() < 0.01);
    // Overflowing text shows the scrollbar thumb at the right edge.
    let thumb = g.children.iter().find_map(|c| match c {
        Node::Rect(r) if r.fill.is_some_and(|f| f.color == textbox::SCROLLBAR_COLOR) => {
            Some(r.rect)
        }
        _ => None,
    });
    let thumb = thumb.expect("scrollbar");
    assert!((thumb.right() - content.right()).abs() < 1e-6);
    assert_eq!(thumb.width, textbox::SCROLLBAR_WIDTH);
}

#[test]
fn textbox_ordered_lists_alignment_and_run_styles() {
    let v = textbox(
        "styled",
        (0.0, 0.0, 400.0, 200.0),
        json!([
            {"textRuns": [{"value": "first"}], "listType": "number"},
            {"textRuns": [{"value": "second"}], "listType": "number"},
            {"textRuns": [
                {"value": "red ", "textStyle": {"color": "#ff0000", "fontStyle": "italic"}},
                {"value": "link", "url": "https://example.com"},
                {"value": " gone", "textStyle": {"textDecoration": "line-through"}}
             ], "horizontalTextAlignment": "right"},
            {"textRuns": "garbage"},
            42,
            {"textRuns": [{"value": 7}, {"novalue": true}]}
        ]),
    );
    let (g, content) = render_one(&v, None);
    let all = texts(&g);
    text_of(&all, "1.");
    text_of(&all, "2.");
    let red = &text_of(&all, "red").1;
    assert_eq!(red.style.color, Color::rgb(255, 0, 0));
    assert!(red.style.italic);
    let link = &text_of(&all, "link").1;
    assert!(link.style.underline);
    assert_eq!(link.style.color, Color::rgb(0x00, 0x78, 0xD4));
    text_of(&all, "7");
    // Right-aligned: the last run ends at the content box's right edge.
    let (gx, gone) = text_of(&all, " gone");
    let w = pbi_render::visuals::common::text_width(FontBook::shared(), &gone.text, &gone.style);
    assert!((gx + w - content.right()).abs() < 0.5);
    // Strikethrough is a line under the run.
    assert!(g.children.iter().any(|c| matches!(c, Node::Line(_))));
}

#[test]
fn textbox_without_paragraphs_is_empty() {
    let mut v = visual("t", "textbox", (0.0, 0.0, 100.0, 50.0));
    v.objects = json!({"general": [{"properties": {"paragraphs": {"not": "a list"}}}]});
    assert!(render_one(&v, None).0.is_empty());
    // Huge text is cut to the measurement limit before layout.
    let long = "word ".repeat(10_000);
    let huge = textbox(
        "huge",
        (0.0, 0.0, 100.0, 50.0),
        json!([{"textRuns": [{"value": long}]}, {"textRuns": [{"value": long}]}]),
    );
    let paras = textbox::paragraphs(&ThemeResolver::default(), &huge);
    let chars: usize = paras
        .iter()
        .flat_map(|p| &p.runs)
        .map(|r| r.text.chars().count())
        .sum();
    assert_eq!(chars, pbi_render::text::MAX_TEXT_CHARS);
}

// ----------------------------------------------------------------- shapes

#[test]
fn header_shapes_fill_the_whole_container() {
    let mut v = visual("header", "shape", (0.0, 0.0, 1280.0, 64.0));
    v.objects = json!({
        "shape": [{"properties": {"tileShape": lit("'rectangle'")}}],
        "fill": [{"properties": {"fillColor": color("#2F6B4F"), "transparency": lit("0D")},
                  "selector": {"id": "default"}}],
        "outline": [{"properties": {"show": lit("false")}}]
    });
    v.container_objects = json!({"background": [{"properties": {"show": lit("false")}}]});
    let (g, _) = render_one(&v, None);
    let p = paths(&g);
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].fill.unwrap().color, Color::rgb(0x2F, 0x6B, 0x4F));
    assert!(p[0].stroke.is_none());
    assert_eq!(p[0].d.bounds().unwrap(), Rect::new(0.0, 0.0, 1280.0, 64.0));
    let svg = to_svg(&scene_of(vec![v], &[]), &SvgOptions::default());
    assert!(svg.contains(r##"fill="#2F6B4F""##), "{svg}");
}

#[test]
fn shapes_outline_rotation_line_and_text() {
    let mut oval = visual("oval", "shape", (100.0, 100.0, 80.0, 40.0));
    oval.objects = json!({
        "shape": [{"properties": {"tileShape": lit("'oval'")}}],
        "fill": [{"properties": {"show": lit("false")}}],
        "outline": [{"properties": {"lineColor": color("#8E4A6B"), "weight": lit("4D")}}],
        "rotation": [{"properties": {"shapeAngle": lit("90L")}}],
        "text": [{"properties": {"show": lit("true"), "text": lit("'Hi'")}}]
    });
    let (g, _) = render_one(&oval, None);
    let p = paths(&g);
    assert_eq!(p.len(), 1);
    assert!(p[0].fill.is_none());
    let s = p[0].stroke.as_ref().unwrap();
    assert_eq!((s.color, s.width), (Color::rgb(0x8E, 0x4A, 0x6B), 4.0));
    // Stroke inset by half its width.
    assert_eq!(
        p[0].d.bounds().unwrap(),
        Rect::new(102.0, 102.0, 76.0, 36.0)
    );
    let rotated = g
        .children
        .iter()
        .any(|c| matches!(c, Node::Group(g) if g.transform.is_some()));
    assert!(rotated);
    text_of(&texts(&g), "Hi");

    let mut line = visual("line", "basicShape", (0.0, 0.0, 100.0, 20.0));
    line.objects = json!({"general": [{"properties": {"shapeType": lit("'line'")}}],
                          "line": [{"properties": {"lineColor": color("#123456"), "weight": lit("3D")}}]});
    let (g, _) = render_one(&line, None);
    let has_line = |g: &Group| {
        fn any(g: &Group) -> bool {
            g.children.iter().any(|c| match c {
                Node::Line(l) => l.stroke.color == Color::rgb(0x12, 0x34, 0x56) && l.y1 == 10.0,
                Node::Group(g) => any(g),
                _ => false,
            })
        }
        any(g)
    };
    assert!(has_line(&g));

    let mut unknown = visual("u", "shape", (0.0, 0.0, 50.0, 50.0));
    unknown.objects = json!({"shape": [{"properties": {"tileShape": lit("'cloud'")}}],
                             "fill": [{"properties": {"transparency": lit("'abc'")}}]});
    let (g, _) = render_one(&unknown, None);
    assert_eq!(paths(&g).len(), 1, "unknown shapes draw a rectangle");
}

// ---------------------------------------------------------------- buttons

fn back_button() -> Visual {
    let mut v = visual("btn", "actionButton", (22.0, 60.0, 40.0, 40.0));
    v.objects = json!({"icon": [{"properties": {"shapeType": lit("'back'")}, "selector": {"id": "default"}}]});
    v.container_objects =
        json!({"visualLink": [{"properties": {"show": lit("true"), "type": lit("'Back'")}}]});
    v
}

#[test]
fn back_button_draws_a_circled_arrow_with_a_button_hit_region() {
    let v = back_button();
    let theme = ThemeResolver::default();
    assert_eq!(button::action(&v, &theme), Some(ButtonAction::Back));
    let (g, content) = render_one(&v, None);
    assert_eq!(g.id, Some(HitId::button("btn")));
    let p = paths(&g);
    assert_eq!(p.len(), 2, "circle + arrow");
    for path in &p {
        let s = path.stroke.as_ref().unwrap();
        assert_eq!(s.color, Color::rgb(0x60, 0x5E, 0x5C));
        assert!((s.width - 3.0).abs() < 1e-9);
    }
    // A 30px circle (stroke included) centred in the 40px button.
    let circle = p[0].d.bounds().unwrap();
    assert!((circle.width - 27.0).abs() < 1e-6);
    assert_eq!(circle.center(), content.center());

    let scene = scene_of(vec![v], &[]);
    let hits = scene.hit_regions();
    let hit = hits
        .iter()
        .rev()
        .find(|h| h.id.kind == HitKind::Button)
        .unwrap();
    assert_eq!(hit.rect, Rect::new(22.0, 60.0, 40.0, 40.0));
    let svg = to_svg(&scene, &SvgOptions::default());
    assert!(svg.contains(r#"data-hit="btn|button""#), "{svg}");
}

#[test]
fn button_actions_text_and_disabled_links() {
    let theme = ThemeResolver::default();
    let link = |props: Json| {
        let mut v = visual("b", "actionButton", (0.0, 0.0, 120.0, 32.0));
        v.container_objects = json!({"visualLink": [{"properties": props}]});
        v
    };
    let bm = link(json!({"type": lit("'Bookmark'"), "bookmark": lit("'Bookmark1'")}));
    assert_eq!(
        button::action(&bm, &theme),
        Some(ButtonAction::Bookmark {
            bookmark: "Bookmark1".into()
        })
    );
    let nav = link(
        json!({"type": lit("'PageNavigation'"), "navigationSection": lit("'abc'"),
                          "tooltip": lit("'Go'")}),
    );
    assert_eq!(
        button::action(&nav, &theme),
        Some(ButtonAction::PageNavigation { page: "abc".into() })
    );
    assert_eq!(button::tooltip(&nav, &theme).as_deref(), Some("Go"));
    let url = link(json!({"type": lit("'WebUrl'"), "webUrl": lit("'https://x'")}));
    assert_eq!(
        button::action(&url, &theme),
        Some(ButtonAction::WebUrl {
            url: "https://x".into()
        })
    );
    let off = link(json!({"show": lit("false"), "type": lit("'Back'")}));
    assert_eq!(button::action(&off, &theme), None);
    assert_eq!(
        button::action(&visual("x", "actionButton", (0.0, 0.0, 1.0, 1.0)), &theme),
        None
    );

    let mut text = nav.clone();
    text.objects = json!({
        "text": [{"properties": {"show": lit("true"), "text": lit("'Details'")}}],
        "fill": [{"properties": {"show": lit("true"), "fillColor": color("#EEEEEE")}}],
        "icon": [{"properties": {"shapeType": lit("'rightArrow'")}}]
    });
    let (g, _) = render_one(&text, None);
    text_of(&texts(&g), "Details");
    let p = paths(&g);
    assert!(p.iter().any(|p| {
        p.fill
            .is_some_and(|f| f.color == Color::rgb(0xEE, 0xEE, 0xEE))
    }));
    assert!(p.iter().any(|p| p.stroke.is_some()), "icon");
}

// ------------------------------------------------------------- navigators

fn nav_report() -> (Report, Page) {
    let page = |name: &str, display: &str, hidden: bool| Page {
        name: name.into(),
        display_name: display.into(),
        is_hidden: hidden,
        ..Page::default()
    };
    let mut tip = page("c", "Tip", true);
    tip.extra
        .insert("type".into(), pbi_model::PropValue::Json(json!("Tooltip")));
    let bookmark = |name: &str, display: &str| Bookmark {
        name: name.into(),
        display_name: display.into(),
        ..Bookmark::default()
    };
    let mut group = bookmark("g", "Views");
    group.children = vec![bookmark("b1", "North"), bookmark("b2", "South")];
    let report = Report {
        pages: vec![
            page("a", "Overview", false),
            page("b", "Detail", true),
            tip,
            page("d", "Trends", false),
        ],
        bookmarks: vec![group, bookmark("b3", "All")],
        ..Report::default()
    };
    let current = report.pages[3].clone();
    (report, current)
}

/// Renders `v` with `nav`; the content and the item groups' fills.
fn render_nav(v: &Visual, nav: &Navigation) -> (Group, Vec<(String, Option<Color>)>) {
    let page = page_of(vec![v.clone()]);
    let theme = ThemeResolver::default();
    let layout = PageLayout::compute(&page, None);
    let state = InteractionState::default();
    let ctx = VisualCtx {
        frame: layout.frame(&v.name).unwrap(),
        visual: v,
        theme: &theme,
        fonts: FontBook::shared(),
        data: None,
        state: &state,
        nav,
    };
    let g = render_visual(&ctx).unwrap();
    let items = (0..)
        .map_while(|i| find_group(&g, &HitId::nav_item(v.name.clone(), i)))
        .map(|item| {
            let label = texts(item).first().map(|t| t.1.text.clone()).unwrap();
            (
                label,
                paths(item).first().and_then(|p| p.fill).map(|f| f.color),
            )
        })
        .collect();
    (g, items)
}

#[test]
fn page_navigators_list_the_visible_pages_and_select_the_current_one() {
    let (report, current) = nav_report();
    let nav = Navigation::new(&report, &current, None);
    let theme = ThemeResolver::default();
    let v = visual("pn", "pageNavigator", (0.0, 0.0, 400.0, 40.0));
    let (g, items) = render_nav(&v, &nav);
    assert_eq!(g.id, None, "the frame is the visual's hit region");
    let light = Color::rgb(0xF3, 0xF2, 0xF1);
    assert_eq!(
        items,
        vec![
            ("Overview".into(), Some(light)),
            ("Trends".into(), Some(theme.foreground())),
        ]
    );
    let first = find_group(&g, &HitId::nav_item("pn", 0)).unwrap();
    let second = find_group(&g, &HitId::nav_item("pn", 1)).unwrap();
    let x = |g: &Group| paths(g)[0].d.bounds().unwrap();
    assert!(x(second).x > x(first).right(), "horizontal by default");
    assert_eq!(
        navigator::item_action(&v, &theme, &nav, 0),
        Some(ButtonAction::PageNavigation { page: "a".into() })
    );
    assert_eq!(navigator::item_action(&v, &theme, &nav, 2), None);

    let mut all = v.clone();
    all.objects = json!({
        "pages": [{"properties": {"showHiddenPages": lit("true"), "showTooltipPages": lit("true")}}],
        "layout": [{"properties": {"orientation": lit("1D")}}],
        "fill": [{"properties": {"fillColor": color("#00FF00")}, "selector": {"id": "selected"}}]
    });
    all.position.height = 200.0;
    let (g, items) = render_nav(&all, &nav);
    let labels: Vec<&str> = items.iter().map(|(l, _)| l.as_str()).collect();
    assert_eq!(labels, ["Overview", "Detail", "Tip", "Trends"]);
    assert_eq!(items[3].1, Some(Color::rgb(0, 0xFF, 0)), "selected fill");
    let y = |i| {
        paths(find_group(&g, &HitId::nav_item("pn", i)).unwrap())[0]
            .d
            .bounds()
            .unwrap()
    };
    assert!(y(1).y > y(0).bottom(), "vertical");
    let svg = to_svg(&scene_of(vec![v], &[]), &SvgOptions::default());
    assert!(!svg.contains("Page navigator"), "{svg}");
}

#[test]
fn bookmark_navigators_list_a_group_and_select_the_applied_bookmark() {
    let (report, current) = nav_report();
    let theme = ThemeResolver::default();
    let mut v = visual("bn", "bookmarkNavigator", (0.0, 0.0, 300.0, 40.0));
    let nav = Navigation::new(&report, &current, None);
    let (_, items) = render_nav(&v, &nav);
    let labels: Vec<&str> = items.iter().map(|(l, _)| l.as_str()).collect();
    assert_eq!(labels, ["North", "South", "All"]);

    v.objects = json!({"bookmarks": [{"properties": {
        "bookmarkGroup": lit("'Views'"),
        "allowDeselectionBookmark": lit("true"),
        "deselectionBookmark": lit("'b3'")
    }}]});
    let nav = Navigation::new(&report, &current, Some("b2"));
    let (_, items) = render_nav(&v, &nav);
    assert_eq!(
        items,
        vec![
            ("North".into(), Some(Color::rgb(0xF3, 0xF2, 0xF1))),
            ("South".into(), Some(theme.foreground())),
        ]
    );
    let bookmark = |b: &str| Some(ButtonAction::Bookmark { bookmark: b.into() });
    assert_eq!(navigator::item_action(&v, &theme, &nav, 0), bookmark("b1"));
    // Clicking the selected bookmark launches the deselection bookmark.
    assert_eq!(navigator::item_action(&v, &theme, &nav, 1), bookmark("b3"));
}

#[test]
fn bookmarks_show_and_hide_visuals_and_groups() {
    let env = env();
    let card = |name: &str, x: f64, hidden: bool| {
        let mut v = card_visual(name, 100.0);
        v.position.x = x;
        v.is_hidden = hidden;
        v.projections = vec![projection("Data", measure("Store Count"))];
        v
    };
    let mut group = visual("g", "", (600.0, 0.0, 300.0, 300.0));
    group.kind = VisualKind::Group;
    let mut child = card("c", 0.0, false);
    child.parent_group_name = Some("g".into());
    let page = page_of(vec![
        card("a", 0.0, false),
        card("b", 200.0, true),
        group,
        child,
    ]);
    let report = Report {
        pages: vec![page.clone()],
        ..Report::default()
    };
    let bookmark = |options: Json| Bookmark {
        name: "bm".into(),
        options,
        exploration_state: json!({"activeSection": "p", "sections": {"p": {
            "visualContainers": {
                "a": {"singleVisual": {"visualType": "card", "display": {"mode": "hidden"}}},
                "b": {"singleVisual": {"visualType": "card"}},
                "c": {"singleVisual": {"visualType": "card"}}
            },
            "visualContainerGroups": {"g": {"isHidden": true}}
        }}}),
        ..Bookmark::default()
    };
    let saved = |p: &Page| InteractionState::from_page(p).0;
    let visibility = |s: &InteractionState| -> Vec<(String, bool)> {
        s.visibility.iter().map(|(k, v)| (k.clone(), *v)).collect()
    };
    let all = apply_bookmark(&report, &bookmark(Json::Null), &saved);
    assert!(all.not_applied.is_empty(), "{:?}", all.not_applied);
    let state = all.states["p"].clone();
    assert_eq!(
        visibility(&state),
        [("a".into(), true), ("b".into(), false), ("g".into(), true)]
    );

    let render = |state: &InteractionState| {
        let r = render_report_page(
            &env,
            &report,
            &page,
            &ThemeResolver::default(),
            state,
            &PageRenderOptions::default(),
        );
        let hidden = ["a", "b", "c"].map(|n| r.visual(n).unwrap().hidden);
        let drawn = ["a", "b", "c"].map(|n| find_group(&r.scene.root, &HitId::visual(n)).is_some());
        let queried: Vec<String> = r
            .data
            .iter()
            .map(|(n, _)| n.clone())
            .filter(|n| n != "g")
            .collect();
        (hidden, drawn, queried)
    };
    assert_eq!(
        render(&saved(&page)),
        (
            [false, true, false],
            [true, false, true],
            vec!["a".into(), "c".into()]
        )
    );
    // `c` is hidden with its group.
    assert_eq!(
        render(&state),
        ([true, false, true], [false, true, false], vec!["b".into()])
    );

    // "Selected visuals": only `b` changes, from the current state.
    let only_b = json!({"applyOnlyToTargetVisuals": true, "targetVisualNames": ["b"]});
    let effect = apply_bookmark(&report, &bookmark(only_b), &saved);
    assert_eq!(visibility(&effect.states["p"]), [("b".into(), false)]);
    // "Display" unchecked: the current visibility stays.
    let effect = apply_bookmark(
        &report,
        &bookmark(json!({"suppressDisplay": true})),
        &|_| state.clone(),
    );
    assert_eq!(visibility(&effect.states["p"]), visibility(&state));
}

#[test]
fn spotlight_bookmarks_fade_the_other_visuals() {
    let env = env();
    let card = |name: &str, x: f64| {
        let mut v = card_visual(name, 100.0);
        v.position.x = x;
        v.projections = vec![projection("Data", measure("Store Count"))];
        v
    };
    let page = page_of(vec![card("a", 0.0), card("b", 200.0)]);
    let report = Report {
        pages: vec![page.clone()],
        ..Report::default()
    };
    let bookmark = |containers: Json| Bookmark {
        name: "bm".into(),
        exploration_state: json!({"activeSection": "p", "sections": {"p": {"visualContainers": containers}}}),
        ..Bookmark::default()
    };
    let saved = |p: &Page| InteractionState::from_page(p).0;
    let spot =
        json!({"a": {"singleVisual": {"visualType": "card", "display": {"mode": "spotlight"}}}});
    let effect = apply_bookmark(&report, &bookmark(spot), &saved);
    assert!(effect.not_applied.is_empty(), "{:?}", effect.not_applied);
    let state = effect.states["p"].clone();
    assert_eq!(state.spotlight.as_deref(), Some("a"));

    let opacity = |state: &InteractionState| {
        let r = render_report_page(
            &env,
            &report,
            &page,
            &ThemeResolver::default(),
            state,
            &PageRenderOptions::default(),
        );
        ["a", "b"].map(|n| {
            find_group(&r.scene.root, &HitId::visual(n))
                .unwrap()
                .opacity
        })
    };
    assert_eq!(
        opacity(&state),
        [1.0, pbi_render::visuals::page::SPOTLIGHT_FADE]
    );
    assert_eq!(opacity(&saved(&page)), [1.0, 1.0]);

    // An "All visuals" bookmark without a spotlight ends it.
    let plain = json!({"a": {"singleVisual": {"visualType": "card"}}});
    let effect = apply_bookmark(&report, &bookmark(plain), &|_| state.clone());
    assert_eq!(effect.states["p"].spotlight, None);
}

#[test]
fn maximize_bookmarks_and_focus_mode_fill_the_page() {
    let env = env();
    let card = |name: &str, x: f64| {
        let mut v = card_visual(name, 100.0);
        v.position.x = x;
        v.projections = vec![projection("Data", measure("Store Count"))];
        v
    };
    let page = page_of(vec![card("a", 0.0), card("b", 200.0)]);
    let report = Report {
        pages: vec![page.clone()],
        ..Report::default()
    };
    let bookmark = |containers: Json| Bookmark {
        name: "bm".into(),
        exploration_state: json!({"activeSection": "p", "sections": {"p": {"visualContainers": containers}}}),
        ..Bookmark::default()
    };
    let saved = |p: &Page| InteractionState::from_page(p).0;
    let max =
        json!({"b": {"singleVisual": {"visualType": "card", "display": {"mode": "maximize"}}}});
    let effect = apply_bookmark(&report, &bookmark(max), &saved);
    assert!(effect.not_applied.is_empty(), "{:?}", effect.not_applied);
    let mut state = effect.states["p"].clone();
    assert_eq!(
        state.focus,
        Some(FocusState {
            visual: "b".into(),
            show_as_table: false
        })
    );

    let focused = state.page_with_visibility(&page);
    let a = focused.visual("a").unwrap();
    let b = focused.visual("b").unwrap();
    assert!(a.is_hidden && !b.is_hidden);
    let m = FOCUS_MARGIN;
    assert_eq!(
        (
            b.position.x,
            b.position.y,
            b.position.width,
            b.position.height
        ),
        (m, m, 1280.0 - 2.0 * m, 720.0 - 2.0 * m)
    );
    let render = |state: &InteractionState| {
        render_report_page(
            &env,
            &report,
            &page,
            &ThemeResolver::default(),
            state,
            &PageRenderOptions::default(),
        )
    };
    let r = render(&state);
    assert!(find_group(&r.scene.root, &HitId::visual("a")).is_none());
    assert!(find_group(&r.scene.root, &HitId::visual("b")).is_some());

    // "Show as a table": the visual on top, its data as a table below.
    state.focus = Some(FocusState {
        visual: "b".into(),
        show_as_table: true,
    });
    let focused = state.page_with_visibility(&page);
    let b = focused.visual("b").unwrap();
    let table = focused.visual(&data_table_name("b")).unwrap();
    assert_eq!(table.visual_type, "tableEx");
    assert_eq!(table.projections.len(), 1);
    assert!(table.position.y >= b.position.y + b.position.height);
    let r = render(&state);
    assert!(find_group(&r.scene.root, &HitId::visual(data_table_name("b"))).is_some());
    let info = r.visuals.iter().find(|v| v.name == data_table_name("b"));
    assert_eq!(info.map(|v| v.error.clone()), Some(None));

    // An "All visuals" bookmark without a maximized visual ends focus mode.
    let plain = json!({"a": {"singleVisual": {"visualType": "card"}}});
    let effect = apply_bookmark(&report, &bookmark(plain), &|_| state.clone());
    assert_eq!(effect.states["p"].focus, None);
}

// ------------------------------------------------------------------ cards

fn card_visual(name: &str, height: f64) -> Visual {
    let mut v = visual(name, "cardVisual", (24.0, 152.0, 153.07, height));
    v.objects = json!({
        "value": [{"properties": {"fontSize": lit("24D"), "fontFamily": lit("'Calibri'"), "labelDisplayUnits": lit("1D")}, "selector": {"id": "default"}}],
        "label": [{"properties": {"fontSize": lit("10D"), "position": lit("'belowValue'")}, "selector": {"id": "default"}}],
        "layout": [{"properties": {"paddingUniform": lit("12L")}, "selector": {"id": "default"}}],
        "spacing": [{"properties": {"verticalSpacing": lit("2L")}, "selector": {"id": "default"}}],
        "padding": [{"properties": {"paddingUniform": lit("6L")}, "selector": {"id": "default"}}],
        "outline": [{"properties": {"show": lit("false")}, "selector": {"id": "default"}}],
        "border": [{"properties": {"show": lit("false")}, "selector": {"id": "default"}}]
    });
    v.container_objects = json!({
        "border": [{"properties": {"show": lit("true")}}],
        "padding": [{"properties": {"top": lit("0D"), "bottom": lit("0D"), "left": lit("0D"), "right": lit("0D")}}]
    });
    v
}

#[test]
fn card_value_and_label_match_the_power_bi_layout() {
    let v = card_visual("card", 100.0);
    let data = Ok(single("Order Count", int(2024)));
    let (g, _) = render_one(&v, Some(&data));
    let all = texts(&g);
    let (vx, value) = text_of(&all, "2024");
    let (lx, label) = text_of(&all, "Order Count");
    // As Power BI lays out a 153×100 card: value baseline 51px and label
    // baseline 76px below the top, text 18px inside the 1px container
    // border.
    assert!((value.y - 203.07).abs() < 0.5, "{}", value.y);
    assert!((label.y - 228.05).abs() < 0.5, "{}", label.y);
    assert!((vx - 43.0).abs() < 1e-6 && (lx - 43.0).abs() < 1e-6);
    assert_eq!(label.style.color, Color::rgb(0x60, 0x5E, 0x5C));
    assert_eq!(value.style.size_pt, 24.0);
    assert_eq!(value.style.face(), BundledFace::CarlitoRegular);
    // Inner tile border off: only the container border is drawn.
    assert!(paths(&g).is_empty());
    assert!(
        !g.children
            .iter()
            .any(|c| matches!(c, Node::Rect(r) if r.stroke.is_some()))
    );
}

#[test]
fn short_cards_clip_the_label_and_default_cards_draw_a_tile_border() {
    let data = Ok(single("Order Count", int(2024)));
    let (g, _) = render_one(&card_visual("tall", 100.0), Some(&data));
    assert_eq!(visible_texts(&g), ["2024", "Order Count"]);
    let (g, _) = render_one(&card_visual("short", 48.0), Some(&data));
    assert_eq!(visible_texts(&g), ["2024"]);

    let mut plain = visual("plain", "cardVisual", (0.0, 0.0, 200.0, 120.0));
    plain.objects =
        json!({"border": [{"properties": {"show": lit("true"), "color": color("#000000")}}]});
    let (g, _) = render_one(&plain, Some(&data));
    let tile = g.children.iter().find_map(|c| match c {
        Node::Rect(r) if r.stroke.is_some() => Some(r.clone()),
        _ => None,
    });
    let tile = tile.expect("inner tile border");
    assert_eq!(tile.stroke.unwrap().color, Color::BLACK);
    // Narrower than the container: inset by the layout padding.
    assert!(tile.rect.x > 5.0 && tile.rect.right() < 195.0);
}

#[test]
fn cards_with_several_values_blank_and_errors() {
    let blank = Ok(single("Avg Order Value", CellValue::blank()));
    let (g, _) = render_one(&card_visual("b", 100.0), Some(&blank));
    text_of(&texts(&g), "--");

    let table = DataView {
        kind: DataViewKind::Table,
        metadata: vec![
            meta("Online Orders", "Data", true),
            meta("Store Orders", "Data", true),
        ],
        table: Some(TableData {
            columns: vec![0, 1],
            rows: vec![vec![int(678), CellValue::blank()]],
            totals: None,
            hidden: Vec::new(),
        }),
        ..DataView::default()
    };
    let mut wide = card_visual("multi", 100.0);
    wide.position.width = 400.0;
    let (g, _) = render_one(&wide, Some(&Ok(table)));
    let all = texts(&g);
    let x678 = text_of(&all, "678").0;
    let xb = text_of(&all, "--").0;
    assert!(xb > x678 + 150.0, "tiles side by side: {x678} {xb}");
    text_of(&all, "Store Orders");

    // A failing measure renders a warning, never a panic; the page info
    // carries the message and DAX for the tooltip.
    let env = env();
    let mut broken = card_visual("broken", 100.0);
    broken.projections = vec![projection("Data", measure("Broken"))];
    let mut hidden = card_visual("hidden", 100.0);
    hidden.is_hidden = true;
    hidden.projections = vec![projection("Data", measure("Store Count"))];
    let mut ok = card_visual("ok", 100.0);
    ok.position.x = 500.0;
    ok.projections = vec![projection("Data", measure("Store Count"))];
    let page = page_of(vec![broken, hidden, ok, back_button()]);
    let report = Report {
        pages: vec![page.clone()],
        ..Report::default()
    };
    let rendered = render_report_page(
        &env,
        &report,
        &page,
        &ThemeResolver::default(),
        &InteractionState::default(),
        &PageRenderOptions::default(),
    );
    let info = rendered.visual("broken").unwrap();
    assert!(info.error.as_deref().unwrap().starts_with("⚠ Broken"));
    assert!(info.tooltip.as_deref().unwrap().contains("NOSUCHFUNCTION"));
    assert!(rendered.visual("hidden").unwrap().hidden);
    assert!(rendered.data.iter().all(|(n, _)| n != "hidden"));
    assert_eq!(
        rendered.visual("btn").unwrap().action,
        Some(ButtonAction::Back)
    );
    let broken = find_group(&rendered.scene.root, &HitId::visual("broken")).unwrap();
    let all = texts(broken);
    text_of(&all, "Can't display this visual");
    assert!(!paths(broken).is_empty(), "warning icon");
    let ok = find_group(&rendered.scene.root, &HitId::visual("ok")).unwrap();
    text_of(&texts(ok), "5");
    assert!(find_group(&rendered.scene.root, &HitId::visual("hidden")).is_none());
}

#[test]
fn legacy_card_multi_row_card_and_kpi() {
    let data = Ok(single("Sessions", int(678)));
    let (g, _) = render_one(
        &visual("legacy", "card", (0.0, 0.0, 200.0, 120.0)),
        Some(&data),
    );
    let all = texts(&g);
    assert_eq!(text_of(&all, "678").1.anchor, TextAnchor::Middle);
    text_of(&all, "Sessions");

    let table = DataView {
        kind: DataViewKind::Table,
        metadata: vec![
            meta("Store", "Values", false),
            meta("Orders", "Values", true),
        ],
        table: Some(TableData {
            columns: vec![0, 1],
            rows: vec![
                vec![CellValue::new(Value::string("A"), "A"), int(3)],
                vec![CellValue::new(Value::string("B"), "B"), int(4)],
            ],
            totals: None,
            hidden: Vec::new(),
        }),
        ..DataView::default()
    };
    let (g, _) = render_one(
        &visual("mrc", "multiRowCard", (0.0, 0.0, 300.0, 300.0)),
        Some(&Ok(table)),
    );
    let all = texts(&g);
    for t in ["A", "B", "3", "4", "Orders"] {
        text_of(&all, t);
    }

    let mut m_ind = meta("Value", "Indicator", true);
    m_ind.roles = vec!["Indicator".into()];
    let kpi = DataView {
        kind: DataViewKind::Categorical,
        metadata: vec![
            meta("Month", "TrendLine", false),
            m_ind,
            meta("Target", "Goal", true),
        ],
        categorical: Some(pbi_render::dataview::Categorical {
            categories: vec![pbi_render::dataview::CategoryColumn {
                meta_idx: 0,
                values: vec![int(1), int(2), int(3)],
            }],
            values: vec![
                pbi_render::dataview::ValueColumn {
                    meta_idx: 1,
                    series: None,
                    values: vec![int(5), int(8), int(12)],
                    highlights: None,
                },
                pbi_render::dataview::ValueColumn {
                    meta_idx: 2,
                    series: None,
                    values: vec![int(10), int(10), int(10)],
                    highlights: None,
                },
            ],
            series_meta_idx: None,
            hidden: Vec::new(),
        }),
        ..DataView::default()
    };
    let (g, _) = render_one(
        &visual("kpi", "kpi", (0.0, 0.0, 200.0, 120.0)),
        Some(&Ok(kpi)),
    );
    let all = texts(&g);
    assert_eq!(
        text_of(&all, "12").1.style.color,
        Color::rgb(0x1A, 0xAB, 0x40)
    );
    text_of(&all, "Goal: 10 (+20.00%)");
    assert!(!paths(&g).is_empty(), "trend area");
}

// ------------------------------------------------------------ placeholder

#[test]
fn placeholder_lists_type_and_bound_fields() {
    let mut v = visual("x", "qnaVisual", (0.0, 0.0, 300.0, 120.0));
    v.projections = vec![
        projection("Analyze", measure("Store Count")),
        projection("ExplainBy", measure("Order Count")),
    ];
    v.projections[1].display_name = Some("Orders".into());
    let (g, _) = render_one(&v, Some(&Ok(DataView::empty())));
    let all: Vec<String> = texts(&g).into_iter().map(|t| t.1.text).collect();
    assert_eq!(
        all,
        ["qnaVisual", "Analyze: Store Count", "ExplainBy: Orders"]
    );
    assert_eq!(g.class.as_deref(), Some("pbi-placeholder"));
}

#[test]
fn svg_of_basic_visuals_is_deterministic() {
    let visuals = vec![
        textbox(
            "t",
            (10.0, 10.0, 200.0, 40.0),
            json!([{"textRuns": [{"value": "Directions", "textStyle": {"fontWeight": "bold", "fontFamily": "Calibri"}}]}]),
        ),
        back_button(),
        card_visual("c", 100.0),
    ];
    let data = [("c", single("Order Count", int(2024)))];
    let a = to_svg(&scene_of(visuals.clone(), &data), &SvgOptions::default());
    let b = to_svg(&scene_of(visuals, &data), &SvgOptions::default());
    assert_eq!(a, b);
    assert!(a.contains(">Directions</text>"), "{a}");
    assert!(a.contains(">2024</text>"));
    assert!(a.contains(">Order Count</text>"));
    assert!(a.contains(r#"font-weight="700""#));
    assert!(
        a.contains(r#"font-family="Carlito, Calibri, sans-serif""#),
        "Calibri is drawn with Carlito"
    );
    assert!(!a.contains(" scale("), "no condensed text");
}

/// A 4×4 solid red PNG.
const RED_PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAIAAAAmkwkpAAAAEElEQVR4nGP4z8AARwzEcQCukw/x0F8jngAAAABJRU5ErkJggg==";

/// Serves `red.png` from `RegisteredResources`.
#[derive(Debug)]
struct RedImages;

impl ImageSource for RedImages {
    fn image(&self, package: &str, item: &str) -> Option<std::sync::Arc<ImageResource>> {
        use base64::Engine as _;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(RED_PNG)
            .ok()?;
        (package == "RegisteredResources" && item == "red.png")
            .then(|| decode_image(&bytes).ok().map(std::sync::Arc::new))
            .flatten()
    }
}

fn package_image(item: &str, scaling: Option<&str>) -> Json {
    let mut image = json!({
        "name": lit(&format!("'{item}'")),
        "url": {"expr": {"ResourcePackageItem": {
            "PackageName": "RegisteredResources", "PackageType": 1, "ItemName": item
        }}}
    });
    if let Some(scaling) = scaling {
        image["scaling"] = lit(&format!("'{scaling}'"));
    }
    json!({"image": image})
}

#[test]
fn image_visual_and_page_background_image_render_and_rasterize() {
    let mut picture = visual("pic", "image", (100.0, 100.0, 200.0, 100.0));
    picture.objects = json!({"general": [{"properties": {"imageUrl": {"expr": {"ResourcePackageItem": {
        "PackageName": "RegisteredResources", "PackageType": 1, "ItemName": "red.png"
    }}}}}]});
    let mut missing = visual("missing", "image", (900.0, 500.0, 200.0, 100.0));
    missing.objects =
        json!({"general": [{"properties": {"imageUrl": lit("'https://example.com/x.png'")}}]});
    let mut page = page_of(vec![picture, missing]);
    page.objects = json!({"background": [{"properties": {
        "image": package_image("red.png", Some("Normal")),
        "transparency": lit("0D")
    }}]});
    let report = Report::default();
    let theme = ThemeResolver::default().with_images(std::sync::Arc::new(RedImages));
    let state = InteractionState::default();
    let scene = render_page_with(
        &report,
        &page,
        &theme,
        &FrameOptions::default(),
        |frame, visual| {
            render_visual(&VisualCtx {
                frame,
                visual,
                theme: &theme,
                fonts: FontBook::shared(),
                data: None,
                state: &state,
                nav: &pbi_render::visuals::navigator::EMPTY,
            })
        },
    );
    let svg = to_svg(&scene, &SvgOptions::default());
    assert_eq!(svg.matches("data:image/png;base64,").count(), 2, "{svg}");
    assert!(!svg.contains("example.com"), "web images are never fetched");

    let png = pbi_render::png::render_png(&scene, &pbi_render::png::PngOptions::default()).unwrap();
    let img = image::load_from_memory(&png).unwrap().to_rgba8();
    let red = |x: u32, y: u32| {
        let p = img.get_pixel(x, y).0;
        p[0] > 240 && p[1] < 16 && p[2] < 16
    };
    // `Normal`: the 4×4 image at its natural size in the page centre.
    assert!(red(640, 360));
    assert!(!red(630, 360) && !red(5, 5));
    // The image visual fits (contains) the image in its content area.
    assert!(red(200, 150));
    // The unresolvable web image shows the placeholder, not red.
    assert!(!red(1000, 550));
}

// ---------------------------------------------------------------------------
// Cards
// ---------------------------------------------------------------------------

fn tiles_card(count: usize, size: (f64, f64), layout: Json) -> Visual {
    let mut v = visual("card", "cardVisual", (0.0, 0.0, size.0, size.1));
    v.projections = (1..=count)
        .map(|n| pbi_model::Projection {
            role: "Data".into(),
            query_ref: format!("T.V{n}"),
            ..pbi_model::Projection::default()
        })
        .collect();
    v.objects = json!({"layout": [{"properties": layout}],
        "value": [{"properties": {"fontSize": lit("12D")}, "selector": {"id": "default"}}]});
    v
}

fn tiles_data(count: usize) -> DataView {
    let metadata = (1..=count).map(|n| {
        let mut m = meta(&format!("V{n}"), "Data", true);
        m.query_ref = format!("T.V{n}");
        m
    });
    DataView {
        kind: DataViewKind::Table,
        metadata: metadata.collect(),
        table: Some(pbi_render::dataview::TableData {
            columns: (0..count).collect(),
            rows: vec![vec![int(1_234_567); count]],
            totals: None,
            hidden: Vec::new(),
        }),
        ..DataView::default()
    }
}

fn tiles_of(v: &Visual, count: usize) -> (Vec<Rect>, Option<Rect>) {
    let (g, _) = render_one(v, Some(&Ok(tiles_data(count))));
    // Tiles that scroll are in a clipped group.
    let rects = g
        .children
        .iter()
        .flat_map(|c| match c {
            Node::Group(shown) => shown.children.as_slice(),
            other => std::slice::from_ref(other),
        })
        .filter_map(|c| match c {
            Node::Rect(r) => Some(r),
            _ => None,
        });
    let (tiles, bars): (Vec<_>, Vec<_>) = rects.partition(|r| r.stroke.is_some());
    (
        tiles.iter().map(|r| r.rect).collect(),
        bars.first().map(|r| r.rect),
    )
}

fn grid(tiles: &[Rect]) -> (usize, usize) {
    let distinct = |values: Vec<f64>| {
        let mut values = values;
        values.sort_by(f64::total_cmp);
        values.dedup();
        values.len()
    };
    (
        distinct(tiles.iter().map(|r| r.x).collect()),
        distinct(tiles.iter().map(|r| r.y).collect()),
    )
}

#[test]
fn a_card_lays_its_tiles_out_by_orientation() {
    let shown = |layout: Json| {
        let (tiles, bar) = tiles_of(&tiles_card(7, (400.0, 300.0), layout), 7);
        (grid(&tiles), bar.is_some())
    };

    assert_eq!(shown(json!({})), ((7, 1), false));
    assert_eq!(shown(json!({"columnCount": lit("2L")})), ((2, 1), true));
    assert_eq!(shown(json!({"maxTiles": lit("2L")})), ((7, 1), false));
    assert_eq!(shown(json!({"orientation": lit("1D")})), ((1, 3), true));
    assert_eq!(shown(json!({"orientation": lit("0D")})), ((5, 2), false));
    let pairs = json!({"orientation": lit("0D"), "columnCount": lit("2L")});
    assert_eq!(shown(pairs), ((2, 3), true));
    let two_rows = json!({"orientation": lit("1D"), "rowCount": lit("2L")});
    assert_eq!(shown(two_rows), ((1, 2), true));
    let four_rows =
        json!({"orientation": lit("0D"), "columnCount": lit("2L"), "rowCount": lit("4L")});
    assert_eq!(shown(four_rows), ((2, 4), false));
}

#[test]
fn six_values_share_a_low_card_evenly() {
    let layout = json!({"orientation": lit("0D"), "columnCount": lit("2L")});
    let v = tiles_card(6, (300.0, 130.0), layout);

    let (tiles, bar) = tiles_of(&v, 6);

    assert_eq!(grid(&tiles), (2, 3));
    assert!(bar.is_none());
    assert!(tiles.iter().all(|t| t.bottom() <= 130.0));
}

#[test]
fn a_measure_of_a_card_has_its_own_display_unit() {
    let mut v = tiles_card(2, (600.0, 120.0), json!({}));
    v.objects["value"].as_array_mut().unwrap().push(json!({
        "properties": {"labelDisplayUnits": lit("1D")}, "selector": {"metadata": "T.V2"}}));

    let (g, _) = render_one(&v, Some(&Ok(tiles_data(2))));

    let shown = visible_texts(&g);
    assert!(shown.contains(&"1234567".to_owned()), "{shown:?}");
    assert!(shown.iter().any(|t| t.ends_with('M')), "{shown:?}");
}

#[test]
fn a_measure_of_a_card_has_its_own_number_of_decimals() {
    let mut v = tiles_card(2, (600.0, 120.0), json!({}));
    let own = |measure: &str, properties: Json| json!({"properties": properties, "selector": {"metadata": measure}});
    v.objects["value"].as_array_mut().unwrap().extend([
        own("T.V1", json!({"labelPrecision": lit("1L")})),
        own(
            "T.V2",
            json!({"labelPrecision": lit("3L"), "labelDisplayUnits": lit("1000D")}),
        ),
    ]);

    let (g, _) = render_one(&v, Some(&Ok(tiles_data(2))));

    let shown = visible_texts(&g);
    assert!(shown.contains(&"1.2M".to_owned()), "{shown:?}");
    assert!(shown.contains(&"1,234.567K".to_owned()), "{shown:?}");
}

#[test]
fn a_very_narrow_tile_keeps_the_first_character_of_its_value() {
    let v = tiles_card(7, (300.0, 160.0), json!({}));

    let (g, _) = render_one(&v, Some(&Ok(tiles_data(7))));

    let shown = visible_texts(&g);
    assert_eq!(shown.iter().filter(|t| t.starts_with('1')).count(), 7);
    assert_eq!(shown.iter().filter(|t| t.starts_with('V')).count(), 7);
}

#[test]
fn a_classic_card_too_low_for_its_value_keeps_it_centred() {
    let data = Ok(single("Order Count", int(2024)));
    let middle = |height: f64| {
        let mut v = visual("card", "card", (0.0, 0.0, 300.0, height));
        v.objects = json!({
            "categoryLabels": [{"properties": {"show": lit("false")}}],
            "labels": [{"properties": {"fontSize": lit("30D"), "labelDisplayUnits": lit("1D")}}]
        });
        let (g, content) = render_one(&v, Some(&data));
        text_of(&texts(&g), "2024").1.y - content.center().1
    };
    assert!((middle(40.0) - middle(200.0)).abs() < 1e-6);
}

#[test]
fn the_value_and_label_of_a_classic_card_stand_where_the_service_puts_them() {
    let data = Ok(single("Order Count", int(2024)));
    let baselines = |value: &str, label: &str| {
        let mut v = visual("card", "card", (0.0, 0.0, 300.0, 160.0));
        v.objects = json!({
            "labels": [{"properties": {"fontSize": lit(value), "labelDisplayUnits": lit("1D")}}],
            "categoryLabels": [{"properties": {"fontSize": lit(label)}}]
        });
        let (g, content) = render_one(&v, Some(&data));
        let all = texts(&g);
        let value = text_of(&all, "2024").1.y;
        (
            value - content.center().1,
            text_of(&all, "Order Count").1.y - value,
        )
    };

    for (value, label, measured) in [
        ("12D", "12D", (-6.5, 29.0)),
        ("20D", "12D", (-1.2, 29.0)),
        ("36D", "12D", (9.5, 29.0)),
        ("20D", "8D", (1.8, 23.0)),
        ("12D", "24D", (-17.5, 51.0)),
    ] {
        let (up, down) = baselines(value, label);
        assert!((up - measured.0).abs() < 0.05, "{value} {label}: {up}");
        assert!((down - measured.1).abs() < 0.05, "{value} {label}: {down}");
    }
}

#[test]
fn a_card_cuts_a_long_value_with_an_ellipsis_and_keeps_its_size() {
    let long = CellValue::new(
        Value::string("Saturday 31 December 2050"),
        "Saturday 31 December 2050",
    );
    let data = Ok(single("Latest Order", long));

    for kind in ["card", "cardVisual"] {
        let mut v = visual("card", kind, (0.0, 0.0, 200.0, 120.0));
        let size = json!([{"properties": {"fontSize": lit("20D")}}]);
        v.objects = json!({"labels": size, "value": size});
        let (g, _) = render_one(&v, Some(&data));
        let all = texts(&g);
        let value = all.iter().find(|t| t.1.text.starts_with("Satur")).unwrap();
        assert!(value.1.text.ends_with('…'), "{kind}: {}", value.1.text);
        assert_eq!(value.1.style.size_pt, 20.0);
    }
}

#[test]
fn a_shown_tile_outline_is_grey_and_pushes_the_text_in() {
    let data = Ok(single("Order Count", int(2024)));
    let drawn = |show: &str| {
        let mut v = visual("card", "cardVisual", (0.0, 0.0, 200.0, 120.0));
        v.objects = json!({"outline": [{"properties": {"show": lit(show)}}]});
        render_one(&v, Some(&data)).0
    };
    let (with, without) = (drawn("true"), drawn("false"));
    let x = |g: &Group| text_of(&texts(g), "Order Count").0;

    assert_eq!(x(&with) - x(&without), 1.0);
    let grey = |c: &Node| {
        matches!(c, Node::Rect(r) if r.stroke.as_ref()
            .is_some_and(|s| s.color == Color::rgb(0xB3, 0xB0, 0xAD)))
    };
    assert!(with.children.iter().any(grey));
}

#[test]
fn a_counted_card_shows_two_decimals_with_a_display_unit() {
    let count = |n: i64| {
        let mut dv = single("Count of Order", int(n));
        dv.metadata[0].source.aggregation = Some(pbi_model::AggregationFunction::CountNonNull);
        dv.metadata[0].format_string = Some("0".into());
        let v = visual("card", "card", (0.0, 0.0, 300.0, 120.0));
        visible_texts(&render_one(&v, Some(&Ok(dv))).0)[0].clone()
    };

    assert_eq!(count(16_801), "16.80K");
    assert_eq!(count(801), "801");
}

fn multi_row_card(size: (f64, f64), cards: usize, objects: Json) -> (Group, Rect) {
    multi_row_card_of(
        &["Store", "Orders", "Returns", "Visits"],
        size,
        cards,
        objects,
    )
}

fn multi_row_card_of(
    columns: &[&str],
    size: (f64, f64),
    cards: usize,
    objects: Json,
) -> (Group, Rect) {
    let mut v = visual("cards", "multiRowCard", (0.0, 0.0, size.0, size.1));
    v.objects = objects;
    let row = |n: usize| {
        let name = format!("Store {n}");
        let cells = [
            CellValue::new(Value::string(name.as_str()), name.as_str()),
            int(30),
            int(4),
            int(500),
        ];
        cells[..columns.len()].to_vec()
    };
    let mut metadata: Vec<_> = (columns.iter().enumerate())
        .map(|(i, name)| meta(name, "Values", i > 0))
        .collect();
    metadata[0].data_type = Some(pbi_model::DataType::String);
    let data = DataView {
        kind: DataViewKind::Table,
        metadata,
        table: Some(TableData {
            columns: (0..columns.len()).collect(),
            rows: (1..=cards).map(row).collect(),
            totals: None,
            hidden: Vec::new(),
        }),
        ..DataView::default()
    };
    render_one(&v, Some(&Ok(data)))
}

fn filled_rects(g: &Group) -> Vec<Rect> {
    let rects = g.children.iter().filter_map(|c| match c {
        Node::Rect(r) => Some(r.rect),
        _ => None,
    });
    rects.collect()
}

#[test]
fn a_multi_row_card_has_as_many_columns_as_fit() {
    let lines = |width: f64| {
        let inset = 400.0 - multi_row_card((400.0, 400.0), 1, json!({})).1.width;
        let (g, _) = multi_row_card((width + inset, 400.0), 1, json!({}));
        let all = texts(&g);
        let y = |text: &str| text_of(&all, text).1.y;
        [y("4") > y("30"), y("500") > y("4")]
    };

    assert_eq!(lines(12.0 + 3.0 * 114.0), [false, false]);
    assert_eq!(lines(12.0 + 3.0 * 114.0 - 1.0), [false, true]);
    assert_eq!(lines(12.0 + 2.0 * 114.0 - 1.0), [true, true]);
}

#[test]
fn the_cards_of_a_multi_row_card_stand_their_padding_apart() {
    let gap = |objects: Json| {
        let bars = filled_rects(&multi_row_card((400.0, 600.0), 2, objects).0);
        assert_eq!(bars.len(), 2);
        bars[1].y - bars[0].bottom()
    };

    assert_eq!(gap(json!({})), 20.0);
    let padding = json!({"card": [{"properties": {"cardPadding": lit("5D")}}]});
    assert_eq!(gap(padding), 5.0);
}

#[test]
fn a_multi_row_card_shows_a_scrollbar_only_for_cards_out_of_view() {
    let shown = |cards: usize| {
        let (g, content) = multi_row_card((400.0, 200.0), cards, json!({}));
        let rects = filled_rects(&g);
        let at_edge = rects.iter().filter(|r| r.right() == content.right());
        at_edge.count()
    };

    assert_eq!(shown(1), 0);
    assert_eq!(shown(6), 1);
}

#[test]
fn a_multi_row_card_also_scrolls_over_the_gap_below_its_last_card() {
    let drawn = |height: f64, cards: usize| {
        let (g, content) = multi_row_card((400.0, height), cards, json!({}));
        let rects = filled_rects(&g);
        let thumb = rects.iter().find(|r| r.right() == content.right());
        (rects[0].height, content.height, thumb.map(|r| r.height))
    };
    let (card, content, _) = drawn(600.0, 2);
    let inset = 600.0 - content;
    let gap = 20.0;

    let with_gap = drawn(2.0 * (card + gap) + inset, 2);
    let without_gap = drawn(2.0 * card + gap + inset, 2);
    let nearly = drawn(2.0 * (card + gap) + inset - 2.0, 2);
    let single = drawn(card + inset, 1);

    assert_eq!(with_gap.2, None);
    assert!(without_gap.2.is_some());
    assert_eq!(nearly.2, Some(nearly.1 - 12.0));
    assert_eq!(single.2, None);
}

#[test]
fn a_multi_row_card_of_one_text_column_shows_only_titles() {
    let (g, _) = multi_row_card_of(&["Store"], (400.0, 300.0), 2, json!({}));

    let all = texts(&g);
    let shown: Vec<_> = all.iter().map(|t| t.1.text.as_str()).collect();
    assert_eq!(shown, ["Store 1", "Store 2"]);
    assert!(all.iter().all(|t| t.1.style.weight == 600));
}

#[test]
fn a_multi_row_card_fills_each_card_with_its_background() {
    let background = json!({"card": [{"properties": {
        "cardBackground": {"solid": {"color": lit("'#DDEEFF'")}}, "barShow": lit("false")}}]});

    let (g, content) = multi_row_card((400.0, 600.0), 2, background);
    let rects = filled_rects(&g);

    assert_eq!(rects.len(), 2);
    assert!(
        rects
            .iter()
            .all(|r| r.x == content.x && r.width == content.width)
    );
}

#[test]
fn the_title_of_a_multi_row_card_is_semibold_unless_bold_is_off() {
    let weight = |objects: Json| {
        let (g, _) = multi_row_card((400.0, 300.0), 1, objects);
        text_of(&texts(&g), "Store 1").1.style.weight
    };

    assert_eq!(weight(json!({})), 600);
    let own = json!({"cardTitle": [{"properties": {"bold": lit("false")}}]});
    assert_eq!(weight(own), 400);
}
