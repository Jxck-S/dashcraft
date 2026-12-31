//! Slicers, tables and matrices rendered from synthetic DataViews (no
//! fixture files): dropdown / list / tiles / search / ellipsis, table
//! auto-size, wrapping, totals, bands, overflow + scrollbars, alignment,
//! hit ids, and the stepped matrix with subtotals.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use pbi_engine::Value;
use pbi_model::{DataType, FieldExpr, Projection, PropValue, SortDirection, SortItem, Visual};
use pbi_render::dataview::{
    Categorical, CategoryColumn, CellValue, ColumnMeta, DataView, DataViewKind, FieldRef,
    FieldRefKind, Matrix, MatrixColumn, MatrixNode, SlicerData, TableData,
};
use pbi_render::layout::{VisualFrame, VisualHeader};
use pbi_render::query::{InteractionState, VisualQueryError};
use pbi_render::scene::{
    Color, Group, HitKind, Insets, Node, Paint, Rect, Scene, TextAnchor, TextNode,
};
use pbi_render::text::FontBook;
use pbi_render::theme::{Theme, ThemeResolver};
use pbi_render::visuals::slicer::{self, SELECT_ALL_INDEX, SlicerMode, SlicerOptions};
use pbi_render::visuals::table::{self, GridScroll, TableOptions};
use pbi_render::visuals::{VisualCtx, matrix, render_visual};
use serde_json::{Value as Json, json};

fn lit(raw: &str) -> Json {
    json!({"expr": {"Literal": {"Value": raw}}})
}

fn meta(name: &str, data_type: DataType, is_measure: bool) -> ColumnMeta {
    ColumnMeta {
        roles: vec!["Values".into()],
        query_ref: format!("T.{name}"),
        display_name: name.into(),
        source: FieldRef {
            kind: if is_measure {
                FieldRefKind::Measure
            } else {
                FieldRefKind::Column
            },
            entity: Some("T".into()),
            property: Some(name.into()),
            aggregation: None,
            hierarchy: None,
            source_name: format!("T[{name}]"),
        },
        is_measure,
        format_string: None,
        data_type: Some(data_type),
        expression: None,
        sort: None,
        sort_order: None,
        hidden: false,
    }
}

fn text(s: &str) -> CellValue {
    CellValue::new(Value::string(s), s)
}

fn int(n: i64) -> CellValue {
    CellValue::new(Value::Integer(n), n.to_string())
}

fn visual(name: &str, visual_type: &str, objects: Json) -> Visual {
    Visual {
        name: name.into(),
        visual_type: visual_type.into(),
        objects,
        ..Visual::default()
    }
}

fn frame(v: &Visual, content: Rect) -> VisualFrame {
    VisualFrame {
        name: v.name.clone(),
        visual_type: v.visual_type.clone(),
        is_group: false,
        parent_group: None,
        z: 0.0,
        tab_order: None,
        outer: content,
        inner: content,
        content,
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

/// Everything a `VisualCtx` borrows.
struct Fixture {
    visual: Visual,
    frame: VisualFrame,
    theme: ThemeResolver,
    data: Option<Result<DataView, VisualQueryError>>,
    state: InteractionState,
}

impl Fixture {
    fn new(visual: Visual, content: Rect, dv: DataView) -> Self {
        Self {
            frame: frame(&visual, content),
            visual,
            theme: ThemeResolver::default(),
            data: Some(Ok(dv)),
            state: InteractionState::new(),
        }
    }

    fn ctx(&self) -> VisualCtx<'_> {
        VisualCtx {
            frame: &self.frame,
            visual: &self.visual,
            theme: &self.theme,
            fonts: FontBook::shared(),
            data: self.data.as_ref(),
            state: &self.state,
            nav: &pbi_render::visuals::navigator::EMPTY,
        }
    }
}

fn walk<'a>(g: &'a Group, out: &mut Vec<&'a Node>) {
    for n in &g.children {
        out.push(n);
        if let Node::Group(child) = n {
            walk(child, out);
        }
    }
}

fn nodes(g: &Group) -> Vec<&Node> {
    let mut out = Vec::new();
    walk(g, &mut out);
    out
}

fn text_nodes(g: &Group) -> Vec<&TextNode> {
    nodes(g)
        .into_iter()
        .filter_map(|n| match n {
            Node::Text(t) => Some(t),
            _ => None,
        })
        .collect()
}

fn texts(g: &Group) -> Vec<String> {
    text_nodes(g).iter().map(|t| t.text.clone()).collect()
}

fn hit_kinds(g: &Group) -> Vec<HitKind> {
    let mut scene = Scene::new(2000.0, 2000.0);
    scene.root.push(g.clone());
    scene.hit_regions().into_iter().map(|h| h.id.kind).collect()
}

fn groups_with_class<'a>(g: &'a Group, class: &str) -> Vec<&'a Group> {
    nodes(g)
        .into_iter()
        .filter_map(|n| match n {
            Node::Group(c) if c.class.as_deref() == Some(class) => Some(c),
            _ => None,
        })
        .collect()
}

fn has_fill(g: &Group, color: Color) -> bool {
    nodes(g).iter().any(|n| match n {
        Node::Rect(r) => r.fill == Some(Paint::solid(color)),
        _ => false,
    })
}

// ---------------------------------------------------------------- slicers

fn slicer_view(values: &[&str], selection: SlicerData) -> DataView {
    DataView {
        kind: DataViewKind::Categorical,
        metadata: vec![meta("Loyalty Tier", DataType::String, false)],
        categorical: Some(Categorical {
            categories: vec![CategoryColumn {
                meta_idx: 0,
                values: values.iter().map(|v| text(v)).collect(),
            }],
            values: Vec::new(),
            series_meta_idx: None,
            hidden: Vec::new(),
        }),
        slicer: Some(selection),
        ..DataView::default()
    }
}

fn all_selected() -> SlicerData {
    SlicerData {
        all_selected: true,
        ..SlicerData::default()
    }
}

fn dropdown_objects() -> Json {
    json!({
        "data": [{"properties": {"mode": lit("'Dropdown'")}}],
        "header": [{"properties": {"bold": lit("true")}}]
    })
}

fn drawn(visual_type: &str, objects: Json, content: Rect, dv: DataView) -> Group {
    let f = Fixture::new(visual("s", visual_type, objects), content, dv);
    render_visual(&f.ctx()).unwrap()
}

fn tiles(g: &Group) -> Vec<Rect> {
    let of = |n: &Node| match n {
        Node::Group(t) => t.id.as_ref().and(t.children.first()).cloned(),
        _ => None,
    };
    nodes(g)
        .into_iter()
        .filter_map(of)
        .filter_map(|n| match n {
            Node::Rect(r) => Some(r.rect),
            _ => None,
        })
        .collect()
}

fn buttons(layout: Json, content: Rect, names: &[&str]) -> Group {
    let objects = json!({"layout": [{"properties": layout}]});
    drawn(
        "advancedSlicerVisual",
        objects,
        content,
        slicer_view(names, all_selected()),
    )
}

fn picker(objects: Json, period: Vec<CellValue>, content: Rect) -> Group {
    let mut objects = objects;
    objects["data"] = json!([{"properties": {"mode": lit("'RelativeDatePicker'")}}]);
    let mut dv = slicer_view(&[], all_selected());
    dv.metadata[0] = meta("Day", DataType::DateTime, false);
    dv.slicer = Some(SlicerData {
        all_selected: period.is_empty(),
        period,
        ..SlicerData::default()
    });
    drawn("slicer", objects, content, dv)
}

/// A field that a slicer shows.
fn shown_field(name: &str) -> Projection {
    Projection {
        role: "Values".into(),
        display_name: Some(name.into()),
        active: Some(true),
        ..Projection::default()
    }
}

fn two_levels(selected: Vec<usize>) -> DataView {
    let mut dv = slicer_view(
        &["Coffee", "Coffee", "Tea"],
        SlicerData {
            all_selected: selected.is_empty(),
            selected,
            ..SlicerData::default()
        },
    );
    dv.metadata.push(meta("Product", DataType::String, false));
    dv.categorical
        .as_mut()
        .unwrap()
        .categories
        .push(CategoryColumn {
            meta_idx: 1,
            values: ["Latte", "Mocha", "Green"].map(text).to_vec(),
        });
    dv
}

/// A 216×72 slicer (1px border + 5px padding → 204×60 content).
fn slicer_fixture(objects: Json, dv: DataView) -> Fixture {
    Fixture::new(
        visual("s1", "slicer", objects),
        Rect::new(28.0, 152.0, 204.0, 60.0),
        dv,
    )
}

#[test]
fn dropdown_slicer_shows_bold_header_all_and_chevron() {
    let f = slicer_fixture(
        dropdown_objects(),
        slicer_view(&["Bronze", "Gold"], all_selected()),
    );
    let g = render_visual(&f.ctx()).unwrap();
    assert_eq!(texts(&g), ["Loyalty Tier", "All"]);
    let t = text_nodes(&g);
    assert_eq!(t[0].style.weight, 700);
    assert_eq!(
        (t[0].style.family.as_str(), t[0].style.size_pt),
        ("Segoe UI Semibold", 12.0)
    );
    // Header 8px inside the content box, baseline 13px below its top.
    assert_eq!((t[0].x, t[0].y), (36.0, 169.0));
    // "All" in the secondary text color, inside the box.
    assert_eq!(t[1].style.color, Color::rgb(0x60, 0x5E, 0x5C));
    let layout = slicer::layout(&f.ctx(), &SlicerOptions::default());
    assert_eq!(layout.mode, SlicerMode::Dropdown);
    assert_eq!(layout.dropdown, Some(Rect::new(33.0, 180.0, 194.0, 27.0)));
    assert_eq!((t[1].x, t[1].y), (39.0, 200.0));
    // The box toggles the popup; no item hit ids while collapsed.
    assert_eq!(hit_kinds(&g), [HitKind::Button]);
    let chevron = nodes(&g)
        .into_iter()
        .any(|n| matches!(n, Node::Path(p) if p.stroke.is_some() && p.fill.is_none()));
    assert!(chevron);
}

#[test]
fn dropdown_summary_follows_the_selection() {
    let one = SlicerData {
        selected: vec![1],
        values: vec![vec![text("Gold")]],
        ..SlicerData::default()
    };
    let f = slicer_fixture(dropdown_objects(), slicer_view(&["A", "Gold"], one));
    assert_eq!(texts(&render_visual(&f.ctx()).unwrap())[1], "Gold");

    let two = SlicerData {
        selected: vec![0, 1],
        values: vec![vec![text("A")], vec![text("Gold")]],
        ..SlicerData::default()
    };
    let f = slicer_fixture(dropdown_objects(), slicer_view(&["A", "Gold"], two));
    assert_eq!(
        texts(&render_visual(&f.ctx()).unwrap())[1],
        "Multiple selections"
    );

    let inverted = SlicerData {
        selected: vec![0],
        values: vec![vec![text("A")]],
        inverted: true,
        ..SlicerData::default()
    };
    let f = slicer_fixture(dropdown_objects(), slicer_view(&["A", "B"], inverted));
    assert_eq!(
        texts(&render_visual(&f.ctx()).unwrap())[1],
        "Multiple selections"
    );
}

#[test]
fn long_slicer_headers_end_in_an_ellipsis() {
    let mut dv = slicer_view(&["Retail"], all_selected());
    dv.metadata[0].display_name = "Customer Segment Group".into();
    let header = |width: f64| {
        let f = Fixture::new(
            visual("s", "slicer", dropdown_objects()),
            Rect::new(0.0, 0.0, width - 12.0, 60.0),
            dv.clone(),
        );
        texts(&render_visual(&f.ctx()).unwrap())[0].clone()
    };
    assert_eq!(header(246.0), "Customer Segment Group");
    let short = header(205.0);
    assert!(short.ends_with('…'), "{short}");
    assert!(header(150.0).len() < short.len());
}

#[test]
fn list_slicer_draws_checkboxes_select_all_and_item_hits() {
    let objects = json!({
        "data": [{"properties": {"mode": lit("'Basic'")}}],
        "selection": [{"properties": {
            "singleSelect": lit("false"),
            "selectAllCheckboxEnabled": lit("true")
        }}]
    });
    let sel = SlicerData {
        selected: vec![0, 2],
        values: vec![vec![text("A")], vec![text("C")]],
        ..SlicerData::default()
    };
    let f = Fixture::new(
        visual("s", "slicer", objects),
        Rect::new(0.0, 0.0, 200.0, 200.0),
        slicer_view(&["A", "B", "C"], sel),
    );
    let g = render_visual(&f.ctx()).unwrap();
    assert_eq!(texts(&g), ["Loyalty Tier", "Select all", "A", "B", "C"]);
    let boxes = groups_with_class(&g, "pbi-checkbox");
    let checked: Vec<bool> = boxes.iter().map(|b| b.children.len() == 2).collect();
    assert_eq!(checked, [false, true, false, true]);
    assert_eq!(
        hit_kinds(&g),
        [
            HitKind::SlicerItem {
                index: SELECT_ALL_INDEX
            },
            HitKind::SlicerItem { index: 0 },
            HitKind::SlicerItem { index: 1 },
            HitKind::SlicerItem { index: 2 },
        ]
    );
    // Rows are evenly spaced below the header.
    let t = text_nodes(&g);
    let pitch = t[2].y - t[1].y;
    assert!(pitch > 17.0 && (t[3].y - t[2].y - pitch).abs() < 1e-9);
}

#[test]
fn inverted_mode_checks_everything_and_single_select_uses_radios() {
    let objects = json!({
        "data": [{"properties": {"mode": lit("'Basic'"), "isInvertedSelectionMode": lit("true")}}],
        "selection": [{"properties": {"singleSelect": lit("false")}}]
    });
    let f = Fixture::new(
        visual("s", "slicer", objects),
        Rect::new(0.0, 0.0, 200.0, 200.0),
        slicer_view(&["A", "B"], all_selected()),
    );
    let g = render_visual(&f.ctx()).unwrap();
    let boxes = groups_with_class(&g, "pbi-checkbox");
    assert!(boxes.len() == 2 && boxes.iter().all(|b| b.children.len() == 2));

    let objects = json!({
        "data": [{"properties": {"mode": lit("'Basic'")}}],
        "selection": [{"properties": {"strictSingleSelect": lit("true")}}]
    });
    let sel = SlicerData {
        selected: vec![1],
        values: vec![vec![text("B")]],
        ..SlicerData::default()
    };
    let f = Fixture::new(
        visual("s", "slicer", objects),
        Rect::new(0.0, 0.0, 200.0, 200.0),
        slicer_view(&["A", "B"], sel),
    );
    let g = render_visual(&f.ctx()).unwrap();
    let radios = groups_with_class(&g, "pbi-radio");
    let on: Vec<bool> = radios.iter().map(|r| r.children.len() == 2).collect();
    assert_eq!(on, [false, true]);
    assert!(groups_with_class(&g, "pbi-checkbox").is_empty());
}

#[test]
fn search_box_placeholder_and_filtering() {
    let objects = json!({
        "data": [{"properties": {"mode": lit("'Basic'")}}],
        "general": [{"properties": {"selfFilterEnabled": lit("true")}}],
        "header": [{"properties": {"show": lit("false")}}]
    });
    let f = Fixture::new(
        visual("s", "slicer", objects),
        Rect::new(0.0, 0.0, 200.0, 200.0),
        slicer_view(&["Basecamp", "Juniper", "Timber"], all_selected()),
    );
    let g = render_visual(&f.ctx()).unwrap();
    assert_eq!(texts(&g), ["Search", "Basecamp", "Juniper", "Timber"]);
    let opts = SlicerOptions {
        search: "er".into(),
        ..SlicerOptions::default()
    };
    let g = slicer::render_with(&f.ctx(), &opts).unwrap();
    assert_eq!(texts(&g), ["er", "Juniper", "Timber"]);
    assert_eq!(
        hit_kinds(&g),
        [
            HitKind::SlicerItem { index: 1 },
            HitKind::SlicerItem { index: 2 }
        ]
    );
    let layout = slicer::layout(&f.ctx(), &opts);
    assert!(layout.search.is_some() && layout.header.is_none());
}

#[test]
fn long_lists_scroll_with_a_scrollbar() {
    let values: Vec<String> = (0..40).map(|i| format!("Item {i:02}")).collect();
    let refs: Vec<&str> = values.iter().map(String::as_str).collect();
    let objects = json!({"data": [{"properties": {"mode": lit("'Basic'")}}]});
    let f = Fixture::new(
        visual("s", "slicer", objects),
        Rect::new(0.0, 0.0, 200.0, 150.0),
        slicer_view(&refs, all_selected()),
    );
    let layout = slicer::layout(&f.ctx(), &SlicerOptions::default());
    assert!(layout.max_scroll > 0.0);
    let g = render_visual(&f.ctx()).unwrap();
    assert!(has_fill(&g, Color::rgb(0x8A, 0x8A, 0x8A)));
    let shown = texts(&g);
    assert!(shown.contains(&"Item 00".to_owned()) && !shown.contains(&"Item 39".to_owned()));
    let end = SlicerOptions {
        scroll: 1e9,
        ..SlicerOptions::default()
    };
    let shown = texts(&slicer::render_with(&f.ctx(), &end).unwrap());
    assert!(shown.contains(&"Item 39".to_owned()) && !shown.contains(&"Item 00".to_owned()));
}

#[test]
fn dropdown_popup_lists_items_below_the_box() {
    let mut objects = dropdown_objects();
    objects["selection"] = json!([{"properties": {
        "singleSelect": lit("false"),
        "selectAllCheckboxEnabled": lit("true")
    }}]);
    let f = slicer_fixture(objects, slicer_view(&["Bronze", "Gold"], all_selected()));
    let opts = SlicerOptions {
        dropdown_open: true,
        ..SlicerOptions::default()
    };
    let layout = slicer::layout(&f.ctx(), &opts);
    let (dropdown, popup) = (layout.dropdown.unwrap(), layout.popup.unwrap());
    assert!(popup.y >= dropdown.bottom() && popup.x == dropdown.x);
    let g = slicer::render_dropdown_popup(&f.ctx(), &opts);
    assert_eq!(texts(&g), ["Select all", "Bronze", "Gold"]);
    assert_eq!(hit_kinds(&g).len(), 3);
    assert!(text_nodes(&g).iter().all(|t| t.y > dropdown.bottom()));
    // The open box flips its chevron.
    let closed = render_visual(&f.ctx()).unwrap();
    let open = slicer::render_with(&f.ctx(), &opts).unwrap();
    assert_ne!(closed, open);
}

#[test]
fn tiles_and_ranges() {
    let objects = json!({"general": [{"properties": {"orientation": lit("1D")}}],
        "data": [{"properties": {"mode": lit("'Basic'")}}]});
    let sel = SlicerData {
        selected: vec![0],
        values: vec![vec![text("Camping")]],
        ..SlicerData::default()
    };
    let f = Fixture::new(
        visual("s", "slicer", objects),
        Rect::new(0.0, 0.0, 300.0, 60.0),
        slicer_view(&["Camping", "Hiking"], sel),
    );
    assert_eq!(
        slicer::layout(&f.ctx(), &SlicerOptions::default()).mode,
        SlicerMode::Tile
    );
    let g = render_visual(&f.ctx()).unwrap();
    let tiles: Vec<&TextNode> = text_nodes(&g)
        .into_iter()
        .filter(|t| t.anchor == TextAnchor::Middle)
        .collect();
    assert_eq!(tiles.len(), 2);
    assert_eq!(tiles[0].style.color, Color::WHITE);
    assert_eq!(hit_kinds(&g).len(), 2);

    let mut dv = slicer_view(&[], all_selected());
    dv.metadata[0] = meta("Score", DataType::Int64, false);
    dv.categorical.as_mut().unwrap().categories[0].values = vec![int(5), int(10), int(40)];
    let f = Fixture::new(
        visual("s", "slicer", json!({})),
        Rect::new(0.0, 0.0, 200.0, 80.0),
        dv,
    );
    assert_eq!(
        slicer::layout(&f.ctx(), &SlicerOptions::default()).mode,
        SlicerMode::Range
    );
    assert_eq!(
        texts(&render_visual(&f.ctx()).unwrap()),
        ["Score", "5", "40"]
    );
}

// ----------------------------------------------------------------- tables

fn table_view(columns: Vec<ColumnMeta>, rows: Vec<Vec<CellValue>>) -> DataView {
    DataView {
        kind: DataViewKind::Table,
        table: Some(TableData {
            columns: (0..columns.len()).collect(),
            rows,
            totals: None,
            hidden: Vec::new(),
        }),
        metadata: columns,
        ..DataView::default()
    }
}

fn products_table() -> DataView {
    table_view(
        vec![
            meta("Product Code", DataType::String, false),
            meta("Product Description", DataType::String, false),
            meta("Return Count", DataType::Int64, true),
        ],
        vec![
            vec![text("JNP-HYD"), text("Juniper Hydration"), int(0)],
            vec![text("TRL-TNT"), text("Trail Tent"), int(1)],
            vec![
                text("ALP-BTS"),
                text("Alpine Waterproof Insulated Hiking Boots"),
                int(0),
            ],
        ],
    )
}

fn table_fixture(objects: Json, dv: DataView, content: Rect) -> Fixture {
    Fixture::new(visual("t1", "tableEx", objects), content, dv)
}

fn width(objects: &mut Json, query_ref: &str, w: f64) {
    let entry = json!({"properties": {"value": lit(&format!("{w}D"))},
        "selector": {"metadata": query_ref}});
    match objects.get_mut("columnWidth").and_then(Json::as_array_mut) {
        Some(list) => list.push(entry),
        None => objects["columnWidth"] = json!([entry]),
    }
}

#[test]
fn columns_auto_size_to_content_unless_a_width_is_set() {
    let f = table_fixture(
        json!({}),
        products_table(),
        Rect::new(0.0, 0.0, 1000.0, 400.0),
    );
    let m = table::metrics(&f.ctx(), &TableOptions::default()).unwrap();
    let fonts = FontBook::shared();
    let style = pbi_render::text::TextStyle::default();
    let natural = fonts.text_width("Alpine Waterproof Insulated Hiking Boots", &style);
    assert_eq!(m.column_widths[1], natural.round() + 11.0);
    let header = fonts.text_width("Return Count", &style);
    assert_eq!(m.column_widths[2], header.round() + 11.0);
    // Narrower than the visual: no stretching, no scrollbars.
    assert!(m.content_width < 1000.0);
    assert!(!m.vertical_scrollbar && !m.horizontal_scrollbar);

    let mut objects = json!({});
    width(&mut objects, "T.Product Description", 103.9);
    let f = table_fixture(
        objects,
        products_table(),
        Rect::new(0.0, 0.0, 1000.0, 400.0),
    );
    let m = table::metrics(&f.ctx(), &TableOptions::default()).unwrap();
    assert_eq!(m.column_widths[1], 103.9);
}

#[test]
fn wrapped_cells_make_rows_taller_and_headers_wrap() {
    let mut objects = json!({});
    width(&mut objects, "T.Product Description", 104.0);
    width(&mut objects, "T.Return Count", 70.0);
    let f = table_fixture(
        objects,
        products_table(),
        Rect::new(0.0, 0.0, 1000.0, 400.0),
    );
    let g = render_visual(&f.ctx()).unwrap();
    let all = texts(&g);
    for line in [
        "Juniper",
        "Hydration",
        "Alpine",
        "Waterproof",
        "Hiking Boots",
    ] {
        assert!(all.contains(&line.to_owned()), "{line}: {all:?}");
    }
    // "Product Description" and "Return Count" wrap in their headers.
    assert!(all.contains(&"Product".to_owned()) && all.contains(&"Description".to_owned()));
    let y = |s: &str| text_nodes(&g).iter().find(|t| t.text == s).unwrap().y;
    // Header: 2 lines + sort strip + paddings + outline; rows: 17px lines
    // + 2px padding + 1px grid line.
    let m = table::metrics(&f.ctx(), &TableOptions::default()).unwrap();
    assert_eq!(m.header_height, 1.0 + 34.0 + 8.0 + 1.0 + 1.0);
    let row1 = y("JNP-HYD");
    assert_eq!(row1, m.header_height + 1.0 + 14.0);
    assert_eq!(y("TRL-TNT"), row1 + 36.0 + 1.0);
    assert_eq!(y("ALP-BTS"), row1 + 37.0 + 19.0 + 1.0);
    assert_eq!(y("Hiking Boots") - y("Alpine"), 3.0 * 17.0);
}

#[test]
fn numbers_align_right_and_totals_are_bold() {
    let mut dv = products_table();
    dv.table.as_mut().unwrap().totals = Some(vec![CellValue::blank(), CellValue::blank(), int(1)]);
    let f = table_fixture(json!({}), dv, Rect::new(0.0, 0.0, 1000.0, 400.0));
    let g = render_visual(&f.ctx()).unwrap();
    let m = table::metrics(&f.ctx(), &TableOptions::default()).unwrap();
    let t = text_nodes(&g);
    let zero = t.iter().find(|t| t.text == "0").unwrap();
    assert_eq!(zero.anchor, TextAnchor::End);
    let right = m.column_widths.iter().sum::<f64>() - 5.0 + 1.0;
    assert_eq!(zero.x, right);
    let total = t.iter().find(|t| t.text == "Total").unwrap();
    assert_eq!(total.style.weight, 700);
    let one: Vec<_> = t.iter().filter(|t| t.text == "1").collect();
    assert!(one.iter().any(|t| t.style.weight == 700));
    // Header text stays left-aligned for numeric columns.
    let header = t.iter().find(|t| t.text == "Return Count").unwrap();
    assert_eq!(header.anchor, TextAnchor::Start);
}

#[test]
fn rows_alternate_and_headers_use_column_header_formatting() {
    let objects = json!({"columnHeaders": [{"properties": {
        "backColor": {"solid": {"color": lit("'#A0D1FF'")}},
        "bold": lit("true")
    }}]});
    let f = table_fixture(
        objects,
        products_table(),
        Rect::new(0.0, 0.0, 1000.0, 400.0),
    );
    let g = render_visual(&f.ctx()).unwrap();
    assert!(has_fill(&g, Color::rgb(0xEE, 0xED, 0xED)));
    assert!(has_fill(&g, Color::rgb(0xA0, 0xD1, 0xFF)));
    assert!(has_fill(&g, Color::rgb(0xE5, 0xE5, 0xE5)));
    assert!(has_fill(&g, Color::rgb(0x11, 0x8D, 0xFF)));
    let header = text_nodes(&g)
        .into_iter()
        .find(|t| t.text == "Product Code")
        .unwrap();
    assert_eq!(header.style.weight, 700);

    let none = json!({"stylePreset": [{"properties": {"name": lit("'None'")}}]});
    let f = table_fixture(none, products_table(), Rect::new(0.0, 0.0, 1000.0, 400.0));
    let g = render_visual(&f.ctx()).unwrap();
    assert!(!has_fill(&g, Color::rgb(0xEE, 0xED, 0xED)));
}

#[test]
fn overflow_clips_rows_and_shows_both_scrollbars() {
    let rows: Vec<Vec<CellValue>> = (0..60)
        .map(|i| vec![text(&format!("SKU {i:02}")), text("Name"), int(i)])
        .collect();
    let dv = table_view(products_table().metadata, rows);
    let mut objects = json!({});
    width(&mut objects, "T.Product Code", 300.0);
    width(&mut objects, "T.Product Description", 300.0);
    let f = table_fixture(objects, dv, Rect::new(10.0, 10.0, 400.0, 200.0));
    let m = table::metrics(&f.ctx(), &TableOptions::default()).unwrap();
    assert!(m.vertical_scrollbar && m.horizontal_scrollbar);
    assert_eq!(m.body.width, 400.0 - 10.0);
    assert!(m.body.bottom() <= 210.0 - 9.0 + 1e-9);
    let g = render_visual(&f.ctx()).unwrap();
    let thumbs = nodes(&g)
        .into_iter()
        .filter(|n| matches!(n, Node::Rect(r) if r.fill == Some(Paint::solid(Color::rgb(0xAE, 0xAD, 0xAC)))))
        .count();
    assert_eq!(thumbs, 2);
    // Only the visible rows are drawn, inside a clipped body.
    let shown = texts(&g);
    assert!(shown.contains(&"SKU 00".to_owned()) && !shown.contains(&"SKU 59".to_owned()));
    let (first, last) = m.visible_rows;
    assert!(first == 0 && last < 60);

    let scrolled = TableOptions {
        scroll: GridScroll { x: 50.0, y: 1e9 },
    };
    let ms = table::metrics(&f.ctx(), &scrolled).unwrap();
    assert_eq!(ms.scroll.y, ms.max_scroll_y);
    assert_eq!(ms.scroll.x, 50.0);
    let g = table::render_with(&f.ctx(), &scrolled).unwrap();
    let shown = texts(&g);
    assert!(shown.contains(&"SKU 59".to_owned()) && !shown.contains(&"SKU 00".to_owned()));
    let header = text_nodes(&g)
        .into_iter()
        .find(|t| t.text == "Product Code")
        .unwrap();
    assert_eq!(header.x, 10.0 - 50.0 + 6.0);
}

#[test]
fn sort_arrow_and_cell_hit_ids() {
    let mut dv = products_table();
    dv.metadata[0].sort = Some(SortDirection::Ascending);
    dv.metadata[0].sort_order = Some(0);
    let mut f = table_fixture(json!({}), dv.clone(), Rect::new(0.0, 0.0, 1000.0, 400.0));
    let arrows = |g: &Group| {
        nodes(g)
            .into_iter()
            .filter(|n| matches!(n, Node::Path(p) if p.fill.is_some()))
            .count()
    };
    // Default sort (no sortDefinition): no arrow.
    assert_eq!(arrows(&render_visual(&f.ctx()).unwrap()), 0);
    f.visual.sort = vec![SortItem {
        field: FieldExpr::column("T", "Product Code"),
        direction: SortDirection::Ascending,
    }];
    let g = render_visual(&f.ctx()).unwrap();
    assert_eq!(arrows(&g), 1);
    let hits = hit_kinds(&g);
    assert_eq!(hits.len(), 9);
    assert!(hits.contains(&HitKind::DataPoint {
        series: 2,
        index: 1
    }));
}

#[test]
fn tables_without_data_fall_back_to_the_placeholder() {
    let mut f = table_fixture(
        json!({}),
        DataView::empty(),
        Rect::new(0.0, 0.0, 300.0, 100.0),
    );
    assert_eq!(texts(&render_visual(&f.ctx()).unwrap()), ["tableEx"]);
    f.data = None;
    assert!(table::metrics(&f.ctx(), &TableOptions::default()).is_none());
}

// --------------------------------------------------------------- matrices

fn node(level: usize, value: &str, cells: &[i64], children: Vec<MatrixNode>) -> MatrixNode {
    MatrixNode {
        level: Some(level),
        value: Some(text(value)),
        cells: cells.iter().map(|&n| int(n)).collect(),
        children,
        hidden: Vec::new(),
    }
}

fn matrix_view() -> DataView {
    let rows = MatrixNode {
        level: None,
        value: None,
        cells: vec![int(3), int(2), int(5)],
        children: vec![
            node(
                0,
                "Camping",
                &[2, 1, 3],
                vec![
                    node(1, "Tent", &[2, 0, 2], vec![]),
                    node(1, "Stove", &[0, 1, 1], vec![]),
                ],
            ),
            node(
                0,
                "Hiking",
                &[1, 1, 2],
                vec![node(1, "Boots", &[1, 1, 2], vec![])],
            ),
        ],
        hidden: Vec::new(),
    };
    DataView {
        kind: DataViewKind::Matrix,
        metadata: vec![
            meta("Category", DataType::String, false),
            meta("Product", DataType::String, false),
            meta("Channel", DataType::String, false),
            meta("Orders", DataType::Int64, true),
        ],
        matrix: Some(Matrix {
            row_levels: vec![0, 1],
            column_levels: vec![2],
            values: vec![3],
            columns: vec![
                MatrixColumn {
                    path: vec![text("Online")],
                    is_total: false,
                },
                MatrixColumn {
                    path: vec![text("Retail")],
                    is_total: false,
                },
                MatrixColumn {
                    path: vec![],
                    is_total: true,
                },
            ],
            rows,
            row_subtotals: true,
            row_total: true,
            column_subtotals: true,
            hidden: Vec::new(),
        }),
        ..DataView::default()
    }
}

fn matrix_fixture(objects: Json) -> Fixture {
    let mut matrix = visual("m1", "pivotTable", objects);
    matrix.projections = ["Category", "Product"]
        .map(|name| pbi_model::Projection {
            role: "Rows".into(),
            field: FieldExpr::column("T", name),
            query_ref: format!("T.{name}"),
            ..pbi_model::Projection::default()
        })
        .to_vec();
    Fixture::new(matrix, Rect::new(0.0, 0.0, 600.0, 400.0), matrix_view())
}

#[test]
fn matrix_shows_the_first_level_until_expanded() {
    let mut f = matrix_fixture(json!({}));
    let closed = json!([{"roles": ["Rows"], "levels": [{"isCollapsed": true}]}]);
    f.visual
        .extra
        .insert("expansionStates".into(), PropValue::Json(closed));
    let g = render_visual(&f.ctx()).unwrap();
    let mut shown = texts(&g);
    shown.sort();
    let mut want = [
        "Camping", "2", "1", "3", "Hiking", "1", "1", "2", "Total", "3", "2", "5", "Category",
        "Online", "Retail", "Total",
    ]
    .map(String::from)
    .to_vec();
    want.sort();
    assert_eq!(shown, want);
    let camping = text_nodes(&g)
        .into_iter()
        .find(|t| t.text == "Camping")
        .unwrap();
    assert_eq!(camping.style.weight, 700);
}

#[test]
fn stepped_matrix_indents_levels_with_bold_subtotals_and_grand_total() {
    let f = matrix_fixture(json!({"rowHeaders": [{"properties": {
        "showExpandCollapseButtons": lit("true")
    }}]}));
    let opts = matrix::MatrixOptions {
        expand_depth: Some(usize::MAX),
        ..matrix::MatrixOptions::default()
    };
    let g = matrix::render_with(&f.ctx(), &opts).unwrap();
    let t = text_nodes(&g);
    let find = |s: &str| *t.iter().find(|n| n.text == s).unwrap();
    let (camping, tent, hiking) = (find("Camping"), find("Tent"), find("Hiking"));
    // Children are indented below their parent; parents carry expanders.
    assert_eq!(tent.x - camping.x, 10.0);
    assert!(tent.y > camping.y && hiking.y > tent.y);
    assert_eq!(groups_with_class(&g, "pbi-expander").len(), 2);
    // Parent rows show bold subtotals; leaf rows are regular.
    assert_eq!(camping.style.weight, 700);
    assert_eq!(tent.style.weight, 400);
    let on_row = |row: &TextNode| -> Vec<String> {
        t.iter()
            .filter(|n| n.y == row.y && n.anchor == TextAnchor::End)
            .map(|n| n.text.clone())
            .collect()
    };
    assert_eq!(on_row(camping), ["2", "1", "3"]);
    assert_eq!(on_row(tent), ["2", "0", "2"]);
    let total = t
        .iter()
        .filter(|n| n.text == "Total")
        .max_by(|a, b| a.y.total_cmp(&b.y))
        .unwrap();
    assert_eq!(total.style.weight, 700);
    // Header: the column level plus the grand-total column.
    for h in ["Category", "Online", "Retail"] {
        assert!(t.iter().any(|n| n.text == h), "{h}");
    }
    let refs = matrix::visible_rows(&f.ctx(), &opts);
    assert_eq!(refs.len(), 5);
    assert!(refs[0].subtotal && refs[0].level == Some(0));
    assert_eq!(refs[1].path.len(), 2);
    let hits = hit_kinds(&g);
    assert!(hits.contains(&HitKind::DataPoint {
        series: 3,
        index: 4
    }));

    // Toggling one group expands only that group.
    let one = matrix::MatrixOptions {
        expand_depth: Some(0),
        toggled: vec![vec!["Hiking".into()]],
        ..matrix::MatrixOptions::default()
    };
    let shown = texts(&matrix::render_with(&f.ctx(), &one).unwrap());
    assert!(shown.contains(&"Boots".to_owned()) && !shown.contains(&"Tent".to_owned()));
}

#[test]
fn saved_matrix_levels_are_expanded_unless_marked_collapsed() {
    let shown = |second: Json| {
        let mut f = matrix_fixture(json!({}));
        f.visual.extra.insert(
            "expansionStates".into(),
            PropValue::from(json!([{
                "roles": ["Rows"],
                "levels": [second, {"queryRefs": ["T.Product"], "isCollapsed": true}]
            }])),
        );
        texts(&render_visual(&f.ctx()).unwrap())
    };

    let open = shown(json!({"queryRefs": ["T.Category"]}));
    for product in ["Tent", "Stove", "Boots"] {
        assert!(open.iter().any(|t| t == product), "{product}: {open:?}");
    }

    let closed = shown(json!({"queryRefs": ["T.Category"], "isCollapsed": true}));
    assert!(!closed.iter().any(|t| t == "Tent"), "{closed:?}");
}

#[test]
fn a_matrix_without_its_grand_total_keeps_the_subtotals() {
    let mut dv = matrix_view();
    dv.matrix.as_mut().unwrap().row_total = false;
    let f = Fixture::new(
        visual("m1", "pivotTable", json!({})),
        Rect::new(0.0, 0.0, 600.0, 400.0),
        dv,
    );
    let opts = matrix::MatrixOptions {
        expand_depth: Some(usize::MAX),
        ..matrix::MatrixOptions::default()
    };

    let g = matrix::render_with(&f.ctx(), &opts).unwrap();

    // The one that stays is the header of the total column.
    let shown = texts(&g);
    assert_eq!(shown.iter().filter(|t| *t == "Total").count(), 1);
    assert!(!shown.iter().any(|t| t == "5"), "{shown:?}");
    assert_eq!(on_row(&g, "Camping"), ["2", "1", "3"]);
}

/// Orders and returns per category, without column levels.
fn two_values_view(row_levels: Vec<usize>, children: Vec<MatrixNode>) -> DataView {
    DataView {
        kind: DataViewKind::Matrix,
        metadata: vec![
            meta("Category", DataType::String, false),
            meta("Orders", DataType::Int64, true),
            meta("Returns", DataType::Int64, true),
        ],
        matrix: Some(Matrix {
            row_levels,
            column_levels: Vec::new(),
            values: vec![1, 2],
            columns: vec![MatrixColumn {
                path: vec![],
                is_total: false,
            }],
            rows: MatrixNode {
                level: None,
                value: None,
                cells: vec![int(50), int(9)],
                children,
                hidden: Vec::new(),
            },
            row_subtotals: true,
            row_total: true,
            column_subtotals: true,
            hidden: Vec::new(),
        }),
        ..DataView::default()
    }
}

/// The right-aligned texts next to the label `label`, left to right.
fn on_row(g: &Group, label: &str) -> Vec<String> {
    let t = text_nodes(g);
    let y = t.iter().find(|n| n.text == label).unwrap().y;
    let mut cells: Vec<_> = t
        .iter()
        .filter(|n| n.y == y && n.anchor == TextAnchor::End)
        .collect();
    cells.sort_by(|a, b| a.x.total_cmp(&b.x));
    cells.iter().map(|n| n.text.clone()).collect()
}

#[test]
fn a_blank_matrix_row_stays_one_empty_row_with_the_values_on_rows() {
    for layout in ["'Outline'", "'Tabular'"] {
        let count = |blank: &str| {
            let mut objects = layout_of(layout, blank);
            objects["values"] = json!([{"properties": {"valuesOnRow": lit("true")}}]);
            let f = matrix_fixture(objects);
            let rows = matrix::visible_rows(&f.ctx(), &matrix::MatrixOptions::default());
            let names = text_nodes(&render_visual(&f.ctx()).unwrap()).len();
            (rows.len(), names)
        };
        let groups = if layout == "'Outline'" { 3 } else { 2 };

        let (without, with) = (count("false"), count("true"));

        assert_eq!(with, (without.0 + groups, without.1), "{layout}");
    }
}

#[test]
fn values_on_rows_get_a_row_each_below_their_group() {
    let objects = json!({"values": [{"properties": {"valuesOnRow": lit("true")}}]});
    let dv = two_values_view(
        vec![0],
        vec![
            node(0, "Camping", &[30, 4], vec![]),
            node(0, "Hiking", &[20, 5], vec![]),
        ],
    );
    let f = Fixture::new(
        visual("m1", "pivotTable", objects),
        Rect::new(0.0, 0.0, 600.0, 400.0),
        dv,
    );

    let g = render_visual(&f.ctx()).unwrap();

    let mut rows: Vec<_> = text_nodes(&g)
        .into_iter()
        .filter(|t| t.anchor == TextAnchor::Start && t.text != "Category")
        .collect();
    rows.sort_by(|a, b| a.y.total_cmp(&b.y));
    let labels: Vec<&str> = rows.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(
        labels,
        [
            "Camping", "Orders", "Returns", "Hiking", "Orders", "Returns", "Total", "Orders",
            "Returns"
        ]
    );
    assert!(rows[1].x > rows[0].x, "a value is indented below its group");
    let numbers: Vec<String> = rows
        .iter()
        .map(|row| {
            text_nodes(&g)
                .into_iter()
                .filter(|t| t.y == row.y && t.anchor == TextAnchor::End)
                .map(|t| t.text.clone())
                .collect()
        })
        .collect();
    assert_eq!(numbers, ["", "30", "4", "", "20", "5", "", "50", "9"]);
}

#[test]
fn a_matrix_without_row_fields_shows_its_values() {
    let f = Fixture::new(
        visual("m1", "pivotTable", json!({})),
        Rect::new(0.0, 0.0, 600.0, 400.0),
        two_values_view(Vec::new(), Vec::new()),
    );

    let shown = texts(&render_visual(&f.ctx()).unwrap());

    assert!(shown.iter().any(|t| t == "50"), "{shown:?}");
    assert!(shown.iter().any(|t| t == "9"), "{shown:?}");
}

#[test]
fn a_cell_with_a_picture_draws_it_instead_of_its_address() {
    let svg = |height: u32| {
        format!(
            "data:image/svg+xml;utf8,<svg xmlns='http://www.w3.org/2000/svg' width='40' height='{height}'/>"
        )
    };
    let picture = |height: u32| {
        let dv = table_view(
            vec![
                meta("Product", DataType::String, false),
                meta("Trend", DataType::String, true),
            ],
            vec![vec![text("Tent"), text(&svg(height))]],
        );
        let f = table_fixture(json!({}), dv, Rect::new(0.0, 0.0, 600.0, 400.0));
        let g = render_visual(&f.ctx()).unwrap();
        assert!(!texts(&g).iter().any(|t| t.contains("data:")));
        let images: Vec<Rect> = nodes(&g)
            .into_iter()
            .filter_map(|n| match n {
                Node::Image(i) => Some(i.rect),
                _ => None,
            })
            .collect();
        let metrics = table::metrics(&f.ctx(), &TableOptions::default()).unwrap();
        (images, metrics.rows_height)
    };

    let (images, row) = picture(60);
    assert_eq!(images.len(), 1);
    assert_eq!((images[0].width, images[0].height), (40.0, 60.0));
    assert!(row >= 60.0, "the row is as high as the picture: {row}");

    let (images, _) = picture(150);
    assert_eq!((images[0].width, images[0].height), (20.0, 75.0));
}

#[test]
fn the_height_set_for_pictures_applies_to_every_row_of_a_table_that_has_them() {
    let svg =
        "data:image/svg+xml;utf8,<svg xmlns='http://www.w3.org/2000/svg' width='40' height='60'/>";
    let dv = table_view(
        vec![meta("Trend", DataType::String, true)],
        vec![vec![text(svg)], vec![text("no picture")]],
    );
    let objects = json!({"grid": [{"properties": {"imageHeight": lit("30L")}}]});
    let f = table_fixture(objects, dv, Rect::new(0.0, 0.0, 600.0, 400.0));

    let g = render_visual(&f.ctx()).unwrap();
    let metrics = table::metrics(&f.ctx(), &TableOptions::default()).unwrap();

    let picture = nodes(&g).into_iter().find_map(|n| match n {
        Node::Image(i) => Some(i.rect),
        _ => None,
    });
    assert_eq!(picture.map(|r| (r.width, r.height)), Some((20.0, 30.0)));
    assert!(metrics.rows_height >= 60.0, "{}", metrics.rows_height);
}

#[test]
fn grid_text_has_the_foreground_color_of_the_theme_not_that_of_labels() {
    let theme = json!({
        "foreground": "#102030",
        "textClasses": {"label": {"color": "#C00000"}}
    });
    let color_of = |objects: Json| {
        let mut f = table_fixture(
            objects,
            products_table(),
            Rect::new(0.0, 0.0, 1000.0, 400.0),
        );
        f.theme = ThemeResolver::new(Theme::from_values(None, Some(&theme)));
        let g = render_visual(&f.ctx()).unwrap();
        let cell = text_nodes(&g).into_iter().find(|t| t.text == "JNP-HYD");
        cell.unwrap().style.color
    };

    assert_eq!(color_of(json!({})), Color::rgb(0x10, 0x20, 0x30));

    let own = json!({"solid": {"color": lit("'#00AA00'")}});
    let objects = json!({"values": [{"properties": {
        "fontColorPrimary": own, "fontColorSecondary": own, "fontColor": own
    }}]});
    assert_eq!(color_of(objects), Color::rgb(0x00, 0xAA, 0x00));
}

#[test]
fn tabular_matrix_adds_total_rows_per_group() {
    let f = matrix_fixture(json!({"rowHeaders": [{"properties": {"stepped": lit("false")}}]}));
    let opts = matrix::MatrixOptions {
        expand_depth: Some(1),
        ..matrix::MatrixOptions::default()
    };
    let refs = matrix::visible_rows(&f.ctx(), &opts);
    assert_eq!(refs.len(), 6);
    assert!(refs[2].subtotal && refs[2].level.is_none());
    assert!(refs[5].subtotal && refs[5].path.is_empty());
    let m = matrix::metrics(&f.ctx(), &opts).unwrap();
    assert_eq!(m.column_widths.len(), 2 + 3);
}

#[test]
fn interactive_page_overlays_open_dropdowns_and_scrolls_tables() {
    use pbi_model::{Page, Position, Report};
    use pbi_render::visuals::{
        PageData, PageRenderOptions, PageViewState, render_interactive_page,
    };
    let placed = |mut v: Visual, x: f64, y: f64, width: f64, height: f64| {
        v.position = Position {
            x,
            y,
            width,
            height,
            ..Position::default()
        };
        v
    };
    let slicer_objects = json!({
        "data": [{"properties": {"mode": lit("'Dropdown'")}}],
        "selection": [{"properties": {"singleSelect": lit("false"), "selectAllCheckboxEnabled": lit("true")}}]
    });
    let rows: Vec<Vec<CellValue>> = (0..60)
        .map(|i| vec![text(&format!("SKU {i:02}")), text("Name"), int(i)])
        .collect();
    let page = Page {
        name: "p".into(),
        width: 1280.0,
        height: 720.0,
        visuals: vec![
            placed(
                visual("s1", "slicer", slicer_objects),
                10.0,
                10.0,
                200.0,
                60.0,
            ),
            placed(
                visual("t1", "tableEx", json!({})),
                300.0,
                10.0,
                400.0,
                200.0,
            ),
        ],
        ..Page::default()
    };
    let data = PageData {
        data: vec![
            (
                "s1".into(),
                Ok(slicer_view(&["Bronze", "Gold"], all_selected())),
            ),
            ("t1".into(), Ok(table_view(products_table().metadata, rows))),
        ],
        ..PageData::default()
    };
    let (report, theme, state) = (
        Report::default(),
        ThemeResolver::default(),
        InteractionState::new(),
    );
    let opts = PageRenderOptions::default();
    let render = |view: &PageViewState| {
        render_interactive_page(&report, &page, &theme, &state, &opts, view, &data)
    };
    let first_row = |scene: &Scene| {
        scene
            .hit_regions()
            .iter()
            .filter(|r| r.id.visual == "t1")
            .filter_map(|r| match r.id.kind {
                HitKind::DataPoint { index, .. } => Some(index),
                _ => None,
            })
            .min()
    };

    // Nothing open: no overlay; the table starts at its first row.
    let closed = render(&PageViewState::new());
    assert!(closed.overlay.is_none());
    let table = closed.interaction("t1").unwrap().scroll.unwrap();
    assert!(table.max_y > 0.0 && table.y == 0.0);
    assert_eq!(first_row(&closed.page.scene), Some(0));
    let dropdown = closed.interaction("s1").unwrap().slicer.clone().unwrap();
    assert_eq!(dropdown.mode, SlicerMode::Dropdown);

    // An open dropdown: the popup items are hit regions of the overlay only.
    let mut view = PageViewState::new();
    view.visual_mut("s1").slicer.dropdown_open = true;
    view.visual_mut("t1").table.scroll.y = 1e9;
    let open = render(&view);
    let overlay = open.overlay.as_ref().unwrap();
    assert_eq!(
        (overlay.width, overlay.height),
        (open.page.scene.width, open.page.scene.height)
    );
    let items: Vec<HitKind> = overlay
        .hit_regions()
        .into_iter()
        .map(|r| r.id.kind)
        .collect();
    assert_eq!(
        items,
        [
            HitKind::SlicerItem {
                index: SELECT_ALL_INDEX
            },
            HitKind::SlicerItem { index: 0 },
            HitKind::SlicerItem { index: 1 }
        ]
    );
    assert!(
        !open
            .page
            .scene
            .hit_regions()
            .iter()
            .any(|r| matches!(r.id.kind, HitKind::SlicerItem { .. }))
    );
    // The scrolled table is clamped to its range and starts further down.
    let scrolled = open.interaction("t1").unwrap().scroll.unwrap();
    assert_eq!(scrolled.y, scrolled.max_y);
    assert!(first_row(&open.page.scene).unwrap() > 0);
    assert!(view.close_dropdowns() && !view.close_dropdowns());
}

#[test]
fn visual_cache_rerenders_only_changed_visuals_and_matches_uncached_output() {
    use pbi_model::{Page, Position, Report};
    use pbi_render::query::{PointField, PointSelection, SlicerSelection};
    use pbi_render::svg::{SvgOptions, to_svg};
    use pbi_render::theme::Theme;
    use pbi_render::visuals::{
        InteractivePage, PageData, PageRenderOptions, PageViewState, VisualCache,
        render_interactive_page_cached,
    };
    let placed = |mut v: Visual, x: f64, y: f64, width: f64, height: f64| {
        v.position = Position {
            x,
            y,
            width,
            height,
            ..Position::default()
        };
        v
    };
    let page = Page {
        name: "p".into(),
        width: 1280.0,
        height: 720.0,
        visuals: vec![
            placed(visual("s1", "slicer", json!({})), 10.0, 10.0, 200.0, 200.0),
            placed(
                visual("t1", "tableEx", json!({})),
                300.0,
                10.0,
                400.0,
                200.0,
            ),
            placed(
                visual(
                    "x1",
                    "textbox",
                    json!({"general": [{"properties": {"paragraphs": [
                        {"textRuns": [{"value": "Directions", "textStyle": {"fontFamily": "Calibri"}}]}
                    ]}}]}),
                ),
                10.0,
                300.0,
                300.0,
                40.0,
            ),
            placed(
                visual("m1", "pivotTable", json!({})),
                400.0,
                300.0,
                300.0,
                60.0,
            ),
        ],
        ..Page::default()
    };
    let rows = |renamed: Option<&str>| -> Vec<Vec<CellValue>> {
        (0..60)
            .map(|i| {
                let name = match (i, renamed) {
                    (0, Some(r)) => r.to_owned(),
                    _ => format!("SKU {i:02}"),
                };
                vec![text(&name), text("Name"), int(i)]
            })
            .collect()
    };
    let data_with = |rows: Vec<Vec<CellValue>>| PageData {
        data: vec![
            (
                "s1".into(),
                Ok(slicer_view(&["Bronze", "Gold"], all_selected())),
            ),
            ("t1".into(), Ok(table_view(products_table().metadata, rows))),
            ("m1".into(), Ok(matrix_view())),
        ],
        ..PageData::default()
    };
    let report = Report::default();
    let opts = PageRenderOptions::default();
    let cache = VisualCache::new();
    let svgs = |p: &InteractivePage| {
        (
            to_svg(&p.page.scene, &SvgOptions::default()),
            p.overlay
                .as_ref()
                .map(|o| to_svg(o, &SvgOptions::default())),
        )
    };
    // Renders through the cache and without it: identical bytes and
    // geometry. Returns the visuals that were reused (not re-rendered).
    let render = |theme: &ThemeResolver,
                  state: &InteractionState,
                  view: &PageViewState,
                  data: &PageData|
     -> Vec<String> {
        let cached = render_interactive_page_cached(
            &report,
            &page,
            theme,
            state,
            &opts,
            view,
            data,
            Some(&cache),
        );
        let fresh =
            render_interactive_page_cached(&report, &page, theme, state, &opts, view, data, None);
        assert!(fresh.reused.is_empty());
        assert_eq!(svgs(&cached), svgs(&fresh));
        assert_eq!(cached.interactions, fresh.interactions);
        cached.reused
    };
    let theme = ThemeResolver::default();
    let state = InteractionState::new();
    let data = data_with(rows(None));
    let mut view = PageViewState::new();
    let all = ["s1", "t1", "x1", "m1"];
    let but = |skip: &str| -> Vec<&str> { all.into_iter().filter(|n| *n != skip).collect() };

    assert!(render(&theme, &state, &view, &data).is_empty(), "cold");
    assert_eq!(render(&theme, &state, &view, &data), all, "warm");

    // Scrolling the table re-renders the table only (drawn from its
    // prepared grid); scrolling back is a hit (keys are content hashes, not
    // revisions).
    let grids = cache.stats();
    view.visual_mut("t1").table.scroll.y = 40.0;
    assert_eq!(render(&theme, &state, &view, &data), but("t1"));
    view.visual_mut("t1").table.scroll.y = 80.0;
    assert_eq!(render(&theme, &state, &view, &data), but("t1"));
    assert_eq!(cache.stats().grid_hits, grids.grid_hits + 2);
    view.visual_mut("t1").table.scroll.y = 0.0;
    assert_eq!(render(&theme, &state, &view, &data), all);

    // The matrix: scrolling and expanding re-render it only.
    view.visual_mut("m1").matrix.scroll.y = 20.0;
    assert_eq!(render(&theme, &state, &view, &data), but("m1"));
    view.visual_mut("m1").matrix.expand_depth = Some(1);
    assert_eq!(render(&theme, &state, &view, &data), but("m1"));
    view.visual_mut("m1").matrix.toggled = vec![vec!["Camping".into()]];
    assert_eq!(render(&theme, &state, &view, &data), but("m1"));
    view.visual_mut("m1").matrix = Default::default();

    // New data for the table (one cell): the table only.
    let renamed = data_with(rows(Some("Renamed")));
    assert_eq!(render(&theme, &state, &view, &renamed), but("t1"));

    // Query-result identity: the data hash is remembered per id, and a
    // result replaced in place under the same id is still detected.
    let mut identified = data_with(rows(None));
    identified.id = PageData::next_id();
    assert_eq!(render(&theme, &state, &view, &identified), all);
    assert_eq!(render(&theme, &state, &view, &identified), all);
    identified.data[1].1 = Ok(table_view(
        products_table().metadata,
        rows(Some("Replaced")),
    ));
    assert_eq!(render(&theme, &state, &view, &identified), but("t1"));

    // The slicer's own selection and its search box: the slicer only.
    let mut selected = InteractionState::new();
    selected.select("s1", SlicerSelection::values(["Gold"]));
    assert_eq!(render(&theme, &selected, &view, &data), but("s1"));
    view.visual_mut("s1").slicer.search = "On".into();
    assert_eq!(render(&theme, &state, &view, &data), but("s1"));
    view.visual_mut("s1").slicer.search.clear();

    // A cross-filter selection changes the source's styling only (the
    // other visuals see it through their re-queried data).
    let mut crossed = InteractionState::new();
    crossed.selected_points = Some(PointSelection {
        source: "t1".into(),
        points: vec![vec![PointField {
            field: FieldExpr::column("T", "Product Code"),
            value: Value::string("SKU 01"),
        }]],
    });
    assert_eq!(render(&theme, &crossed, &view, &data), but("t1"));

    // Another theme re-renders everything.
    let red = ThemeResolver::new(Theme::from_values(
        Some(&json!({"name": "Red", "dataColors": ["#FF0000"]})),
        None,
    ));
    assert!(render(&red, &state, &view, &data).is_empty());
    assert_eq!(render(&red, &state, &view, &data), all);

    let stats = cache.stats();
    assert!(stats.hits >= 10 && stats.misses >= 10, "{stats:?}");
    assert_eq!(stats.uncacheable, 0);
}

#[test]
fn memoized_grid_layout_is_identical_and_never_stale() {
    let rect = Rect::new(0.0, 0.0, 240.0, 60.0);
    let f = table_fixture(json!({}), products_table(), rect);
    let first = table::render_with(&f.ctx(), &TableOptions::default()).unwrap();
    let again = table::render_with(&f.ctx(), &TableOptions::default()).unwrap();
    assert_eq!(
        first, again,
        "a cached layout renders exactly like a fresh one"
    );

    // Scrolling reuses the layout: same column widths, other visible rows.
    let m0 = table::metrics(&f.ctx(), &TableOptions::default()).unwrap();
    let scrolled = TableOptions {
        scroll: GridScroll { x: 0.0, y: 30.0 },
    };
    let m1 = table::metrics(&f.ctx(), &scrolled).unwrap();
    assert_eq!(m0.column_widths, m1.column_widths);
    assert_eq!(m0.rows_height, m1.rows_height);
    assert!(m1.scroll.y > 0.0);

    // Different text → different layout (the memo is keyed by content).
    let mut longer = products_table();
    if let Some(t) = longer.table.as_mut() {
        t.rows[0][1] = text("A much longer product description that has to wrap onto more lines");
    }
    let g = table_fixture(json!({}), longer, rect);
    let m2 = table::metrics(&g.ctx(), &TableOptions::default()).unwrap();
    // The capped column keeps its width; the longer text wraps onto more lines.
    assert!(
        m2.rows_height > m0.rows_height,
        "{} vs {}",
        m2.rows_height,
        m0.rows_height
    );

    // A different width → a different layout too.
    let h = table_fixture(
        json!({}),
        products_table(),
        Rect::new(0.0, 0.0, 120.0, 60.0),
    );
    let m3 = table::metrics(&h.ctx(), &TableOptions::default()).unwrap();
    assert!(m3.rows_height >= m0.rows_height);
    assert_eq!(m3.viewport.width, 119.0);
}

fn matrix_rows(objects: Json) -> Vec<(String, f64, f64)> {
    let f = matrix_fixture(objects);
    let g = render_visual(&f.ctx()).unwrap();
    let names = ["Camping", "Tent", "Stove", "Hiking", "Boots", "Total"];
    let all = text_nodes(&g);
    let header = all.iter().find(|t| t.text == "Category").unwrap().y;
    all.into_iter()
        .filter(|t| names.contains(&t.text.as_str()) && t.x < 200.0 && t.y > header)
        .map(|t| (t.text.clone(), t.x, t.y))
        .collect()
}

fn layout_of(name: &str, blank_rows: &str) -> Json {
    json!({
        "general": [{"properties": {"layout": lit(name)}}],
        "blankRows": [{"properties": {"showBlankRows": lit(blank_rows)}}]
    })
}

#[test]
fn a_matrix_without_a_saved_state_has_its_levels_open() {
    let rows = matrix_rows(json!({}));

    let names: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
    assert_eq!(
        names,
        ["Camping", "Tent", "Stove", "Hiking", "Boots", "Total"]
    );
}

#[test]
fn an_outline_matrix_starts_with_the_grand_total_and_a_tabular_one_ends_with_it() {
    let outline = matrix_rows(layout_of("'Outline'", "false"));
    let tabular = matrix_rows(layout_of("'Tabular'", "false"));

    let names = |rows: &[(String, f64, f64)]| rows.iter().map(|r| r.0.clone()).collect::<Vec<_>>();
    assert_eq!(names(&outline)[..3], ["Total", "Camping", "Total"]);
    assert_eq!(outline[1].2, outline[2].2);
    assert_eq!(names(&tabular)[..2], ["Camping", "Tent"]);
    assert_eq!(names(&tabular)[7], "Total");
    assert!(tabular[7].2 > tabular[6].2);
}

#[test]
fn blank_rows_follow_every_group_and_the_first_total() {
    let steps = |layout: &str, blank: &str| {
        let mut rows = matrix_rows(layout_of(layout, blank));
        rows.dedup_by(|a, b| a.2 == b.2);
        rows.windows(2).map(|w| w[1].2 - w[0].2).collect::<Vec<_>>()
    };

    let height = steps("'Outline'", "false")[0];
    let gaps = |layout: &str| {
        let of = |step: f64| (step / height).round() as usize;
        steps(layout, "true")
            .into_iter()
            .map(of)
            .collect::<Vec<_>>()
    };

    assert_eq!(gaps("'Outline'"), [2, 1, 1, 2, 1]);
    assert_eq!(gaps("'Tabular'"), [1, 1, 2, 1, 2]);
}

/// Row `label`'s ref among the `visible_rows` of `f` (every level open).
fn row_ref(f: &Fixture, label: &str) -> matrix::MatrixRowRef {
    let opts = matrix::MatrixOptions {
        expand_depth: Some(usize::MAX),
        ..matrix::MatrixOptions::default()
    };
    matrix::visible_rows(&f.ctx(), &opts)
        .into_iter()
        .find(|r| r.path.last().is_some_and(|v| v.formatted == label))
        .unwrap_or_else(|| panic!("no row {label}"))
}

fn cell_at(cell: usize, value: usize, column: usize) -> Option<matrix::MatrixCellRef> {
    Some(matrix::MatrixCellRef {
        cell,
        value,
        column,
    })
}

#[test]
fn matrix_rows_map_their_grid_columns_to_the_cells_of_their_group() {
    // Compact: one row-header column; outline and tabular: one per level.
    for (objects, headers) in [
        (json!({}), 1),
        (layout_of("'Outline'", "false"), 2),
        (layout_of("'Tabular'", "false"), 2),
    ] {
        let f = matrix_fixture(objects.clone());
        let tent = row_ref(&f, "Tent");
        assert_eq!(tent.cell(headers - 1), None, "{objects}");
        assert_eq!(tent.cell(headers), cell_at(0, 0, 0), "{objects}");
        assert_eq!(tent.cell(headers + 2), cell_at(2, 0, 2), "{objects}");
        assert_eq!(tent.cell(headers + 3), None, "{objects}");
        let drawn = hit_kinds(&render_visual(&f.ctx()).unwrap());
        let last = drawn.iter().filter_map(|h| match h {
            HitKind::DataPoint { series, .. } => Some(*series),
            _ => None,
        });
        assert_eq!(last.max(), Some(headers + 2), "{objects}");
    }
}

#[test]
fn values_on_rows_map_each_column_to_the_value_of_their_row() {
    let mut dv = two_values_view(
        vec![0],
        vec![
            node(0, "Camping", &[30, 4, 31, 5], vec![]),
            node(0, "Hiking", &[20, 5, 21, 6], vec![]),
        ],
    );
    dv.metadata.push(meta("Channel", DataType::String, false));
    let m = dv.matrix.as_mut().unwrap();
    m.column_levels = vec![3];
    m.columns = vec![
        MatrixColumn {
            path: vec![text("Online")],
            is_total: false,
        },
        MatrixColumn {
            path: vec![],
            is_total: true,
        },
    ];
    m.rows.cells = vec![int(50), int(9), int(52), int(11)];
    let objects = json!({"values": [{"properties": {"valuesOnRow": lit("true")}}]});
    let f = Fixture::new(
        visual("m1", "pivotTable", objects),
        Rect::new(0.0, 0.0, 600.0, 400.0),
        dv,
    );

    let refs = matrix::visible_rows(&f.ctx(), &matrix::MatrixOptions::default());

    let camping: Vec<_> = refs
        .iter()
        .filter(|r| r.path.first().is_some_and(|v| v.formatted == "Camping"))
        .collect();
    assert_eq!(camping.len(), 3, "the group's row, then one per value");
    assert_eq!(camping[0].cell(1), None);
    assert_eq!(camping[1].cell(1), cell_at(0, 0, 0));
    assert_eq!(camping[2].cell(1), cell_at(1, 1, 0));
    assert_eq!(camping[2].cell(2), cell_at(3, 1, 1));
    assert_eq!(camping[2].cell(3), None);
    // The Returns row of Camping draws its own value under each column.
    let g = render_visual(&f.ctx()).unwrap();
    let returns = text_nodes(&g)
        .into_iter()
        .filter(|t| t.text == "Returns")
        .min_by(|a, b| a.y.total_cmp(&b.y))
        .unwrap()
        .y;
    let mut cells: Vec<_> = text_nodes(&g)
        .into_iter()
        .filter(|t| t.y == returns && t.anchor == TextAnchor::End)
        .collect();
    cells.sort_by(|a, b| a.x.total_cmp(&b.x));
    let cells: Vec<&str> = cells.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(cells, ["4", "5"]);
}

#[test]
fn blank_matrix_rows_have_no_cells_and_no_hit_regions() {
    for values_on_row in [false, true] {
        for layout in ["'Outline'", "'Tabular'"] {
            let mut objects = layout_of(layout, "true");
            if values_on_row {
                objects["values"] = json!([{"properties": {"valuesOnRow": lit("true")}}]);
            }
            let f = matrix_fixture(objects);
            let refs = matrix::visible_rows(&f.ctx(), &matrix::MatrixOptions::default());
            let blank: Vec<usize> = (0..refs.len()).filter(|&i| refs[i].blank).collect();
            assert!(!blank.is_empty(), "{layout} {values_on_row}");
            for &i in &blank {
                assert!(refs[i].path.is_empty() && (0..8).all(|s| refs[i].cell(s).is_none()));
            }
            let hits = hit_kinds(&render_visual(&f.ctx()).unwrap());
            assert!(!hits.is_empty());
            for h in hits {
                if let HitKind::DataPoint { index, .. } = h {
                    assert!(!blank.contains(&index), "{layout} {values_on_row}: {index}");
                }
            }
        }
    }
}

#[test]
fn a_matrix_queries_the_level_below_the_rows_its_reader_expands() {
    use pbi_model::Page;
    use pbi_render::visuals::PageViewState;
    use std::borrow::Cow;
    // No active level and no saved expansion: only the first level is
    // queried.
    let f = matrix_fixture(json!({}));
    let camping = matrix::MatrixOptions {
        toggled: vec![vec!["Camping".into()]],
        ..matrix::MatrixOptions::default()
    };
    let page = Page {
        visuals: vec![f.visual.clone()],
        ..Page::default()
    };
    let mut view = PageViewState::new();
    assert!(matches!(
        view.query_state(&page, &f.state),
        Cow::Borrowed(_)
    ));

    view.visual_mut("m1").matrix = camping.clone();
    let query = view.query_state(&page, &f.state);

    let drill = query.drill.get("m1").unwrap();
    assert_eq!((drill.first, drill.last), (0, 1));
    assert!(matrix::query_drill(&f.visual, &query, &camping).is_none());
    // Drawn from that data with the saved range: only Camping is open.
    let shown = texts(&matrix::render_with(&f.ctx(), &camping).unwrap());
    assert!(shown.contains(&"Tent".to_owned()), "{shown:?}");
    assert!(!shown.contains(&"Boots".to_owned()), "{shown:?}");
    let all = matrix::MatrixOptions {
        expand_depth: Some(1),
        ..matrix::MatrixOptions::default()
    };
    let shown = texts(&matrix::render_with(&f.ctx(), &all).unwrap());
    assert!(shown.contains(&"Boots".to_owned()), "{shown:?}");
}

#[test]
fn a_total_that_runs_on_over_empty_headers_does_not_widen_its_column() {
    let widths = |name: &'static str| {
        let mut dv = matrix_view();
        for child in &mut dv.matrix.as_mut().unwrap().rows.children {
            child.value = Some(text(name));
        }
        dv.metadata[0].display_name = "A".into();
        let mut f = matrix_fixture(layout_of("'Tabular'", "false"));
        f.data = Some(Ok(dv));
        matrix::metrics(&f.ctx(), &matrix::MatrixOptions::default())
            .unwrap()
            .column_widths
    };

    let (narrow, wide) = (widths("B"), widths("Bcdef"));

    assert!(narrow[0] < wide[0], "{narrow:?} {wide:?}");
}

#[test]
fn row_headers_keep_the_first_band_when_only_the_values_are_banded() {
    let band = Color::rgb(0xDD, 0xEE, 0xFF);
    let left = |banded: &str| {
        let f = matrix_fixture(json!({"values": [{"properties": {
            "backColorSecondary": {"solid": {"color": lit("'#DDEEFF'")}},
            "bandedRowHeaders": lit(banded)
        }}]}));
        let g = render_visual(&f.ctx()).unwrap();
        let bands = nodes(&g).into_iter().filter_map(|n| match n {
            Node::Rect(r) if r.fill.is_some_and(|p| p.color == band) => Some(r.rect.x),
            _ => None,
        });
        bands.fold(f64::MAX, f64::min)
    };

    assert_eq!(left("true"), 0.0);
    assert!(left("false") > 40.0);
}

#[test]
fn a_saved_width_of_a_matrix_column_applies_to_the_header_it_names() {
    let channel = |value: &str| {
        json!({"scopeId": {"Comparison": {
            "ComparisonKind": 0,
            "Left": {"Column": {"Expression": {"SourceRef": {"Entity": "T"}}, "Property": "Channel"}},
            "Right": {"Literal": {"Value": value}}
        }}})
    };
    let widths = |selector: Json| {
        let entry = json!({"properties": {"value": lit("150D")}, "selector": selector});
        let f = matrix_fixture(json!({"columnWidth": [entry]}));
        let m = matrix::metrics(&f.ctx(), &matrix::MatrixOptions::default()).unwrap();
        m.column_widths
            .iter()
            .map(|w| *w == 150.0)
            .collect::<Vec<_>>()
    };

    assert_eq!(
        widths(json!({"metadata": "T.Category"})),
        [true, false, false, false]
    );
    assert_eq!(
        widths(json!({"metadata": "T.Orders"})),
        [false, true, true, true]
    );
    assert_eq!(
        widths(json!({"metadata": "T.Orders", "data": [channel("'Retail'")]})),
        [false, false, true, false]
    );
    assert_eq!(widths(json!({"data": [channel("'Fax'")]})), [false; 4]);
}

#[test]
fn group_totals_can_stand_below_their_rows_or_be_switched_off() {
    let names = |sub_totals: Json| {
        let rows = matrix_rows(json!({"subTotals": sub_totals}));
        rows.into_iter().map(|r| r.0).collect::<Vec<_>>()
    };

    let below = json!([{"properties": {"rowSubtotalsPosition": lit("'Bottom'")}}]);
    assert_eq!(
        names(below),
        [
            "Camping", "Tent", "Stove", "Total", "Hiking", "Boots", "Total", "Total"
        ]
    );

    let off = json!([
        {"properties": {
            "rowSubtotalsPosition": lit("'Bottom'"), "perRowLevel": lit("true")
        }},
        {"properties": {"levelSubtotalEnabled": lit("false")},
         "selector": {"metadata": "T.Product"}}
    ]);
    assert_eq!(
        names(off),
        ["Camping", "Tent", "Stove", "Hiking", "Boots", "Total"]
    );
}

// ---------------------------------------------------------------------------
// Slicers: buttons, trees, ranges and date pickers
// ---------------------------------------------------------------------------

#[test]
fn a_button_slicer_has_three_columns_whatever_the_most_tiles_setting_says() {
    let names = ["A", "B", "C", "D"];
    let content = Rect::new(0.0, 0.0, 500.0, 130.0);

    let plain = tiles(&buttons(json!({}), content, &names));
    let most = tiles(&buttons(json!({"maxTiles": lit("5L")}), content, &names));

    assert_eq!(plain, most);
    assert_eq!((plain[0].y, plain[3].x), (plain[2].y, plain[0].x));
    assert!(plain[3].y > plain[0].bottom());
}

#[test]
fn a_button_slicer_with_a_grid_fills_its_content() {
    let grid = json!({"layout": [{"properties": {
        "style": lit("'Table'"), "columnCount": lit("2L"), "rowCount": lit("2L")
    }}]});
    let content = Rect::new(0.0, 0.0, 200.0, 100.0);

    let g = drawn(
        "advancedSlicerVisual",
        grid,
        content,
        slicer_view(&["A", "B", "C", "D"], all_selected()),
    );

    assert_eq!(texts(&g), ["A", "B", "C", "D"]);
    let t = tiles(&g);
    assert_eq!((t[0].y, t[2].x), (t[1].y, t[0].x));
    assert!(t[3].right() > 195.0 && t[3].bottom() > 95.0, "{t:?}");
}

#[test]
fn a_date_picker_with_a_fixed_period_names_its_days() {
    let content = Rect::new(0.0, 0.0, 400.0, 120.0);
    let days = || vec![text("1/1/2026"), text("7/1/2026")];

    let fixed = texts(&picker(json!({}), days(), content));
    let open = texts(&picker(json!({}), Vec::new(), content));
    let quiet = json!({"relativeText": [{"properties": {"show": lit("false")}}]});
    let quiet = texts(&picker(quiet, days(), content));

    assert_eq!(fixed[0], "Day");
    assert!(fixed[1].contains("1/1/2026") && fixed[1].contains("7/1/2026"));
    assert!(fixed[2].starts_with("Selected: "), "{fixed:?}");
    assert_eq!(open, ["Day", "No filters applied"]);
    assert_eq!(quiet, fixed[..2]);
}

#[test]
fn a_dropdown_names_the_fields_of_a_chosen_pair() {
    let pick = SlicerData {
        selected: vec![1],
        values: vec![vec![text("Coffee"), text("Mocha")]],
        ..SlicerData::default()
    };
    let mut dv = two_levels(vec![1]);
    dv.slicer = Some(pick);

    let g = drawn(
        "slicer",
        dropdown_objects(),
        Rect::new(0.0, 0.0, 500.0, 60.0),
        dv,
    );

    assert_eq!(texts(&g)[1], "Coffee (Loyalty Tier) + Mocha (Product)");
}

#[test]
fn a_horizontal_list_shows_the_tiles_that_fit_and_an_arrow_for_the_rest() {
    let across = json!({
        "data": [{"properties": {"mode": lit("'Basic'")}}],
        "general": [{"properties": {"orientation": lit("1D")}}]
    });
    let picked = SlicerData {
        selected: vec![1],
        values: vec![vec![text("Tuesday")]],
        ..SlicerData::default()
    };
    let days = slicer_view(&["Monday", "Tuesday", "Wednesday", "Thursday"], picked);
    let paths = |g: &Group| {
        let all = nodes(g).into_iter();
        all.filter(|n| matches!(n, Node::Path(_))).count()
    };

    let narrow = Rect::new(0.0, 0.0, 280.0, 60.0);
    let few = drawn("slicer", across.clone(), narrow, days.clone());
    let wide = Rect::new(0.0, 0.0, 900.0, 60.0);
    let all = drawn("slicer", across, wide, days);

    assert!(has_fill(&few, Color::rgb(0x33, 0x33, 0x33)));
    assert!(tiles(&few).len() < 4 && paths(&few) == 1);
    assert_eq!((tiles(&all).len(), paths(&all)), (4, 0));
}

#[test]
fn a_low_date_range_has_a_smaller_header_unless_its_size_is_set() {
    let mut dv = slicer_view(&[], all_selected());
    dv.metadata[0] = meta("Score", DataType::Int64, false);
    dv.categorical.as_mut().unwrap().categories[0].values = vec![int(5), int(40)];
    let size = |height: f64, objects: Json| {
        let mut v = visual("s", "slicer", objects);
        v.position.height = height;
        let f = Fixture::new(v, Rect::new(0.0, 0.0, 300.0, height), dv.clone());
        text_nodes(&render_visual(&f.ctx()).unwrap())[0]
            .style
            .size_pt
    };
    let set = json!({"header": [{"properties": {"fontSize": lit("20D")}}]});

    assert_eq!(size(100.0, json!({})), size(200.0, json!({})) * 0.75);
    assert_eq!(size(100.0, set), 20.0);
}

#[test]
fn a_low_dropdown_is_cut_off_at_the_edge_of_the_visual() {
    let mut f = Fixture::new(
        visual("s", "slicer", dropdown_objects()),
        Rect::new(5.0, 5.0, 190.0, 35.0),
        slicer_view(&["A"], all_selected()),
    );
    f.frame.inner = Rect::new(0.0, 0.0, 200.0, 45.0);

    let g = render_visual(&f.ctx()).unwrap();

    let clip = g.clip.as_ref().unwrap().rect;
    assert_eq!((clip.y, clip.bottom()), (5.0, 45.0));
}

#[test]
fn a_range_that_does_not_fit_shows_a_filter_icon() {
    let mut dv = slicer_view(&[], all_selected());
    dv.metadata[0] = meta("Score", DataType::Int64, false);
    dv.categorical.as_mut().unwrap().categories[0].values = vec![int(5), int(40)];
    let shown = |height: f64| {
        let f = Fixture::new(
            visual("s", "slicer", json!({})),
            Rect::new(0.0, 0.0, 200.0, height),
            dv.clone(),
        );
        render_visual(&f.ctx()).unwrap()
    };
    let small = shown(40.0);
    assert_eq!(texts(&small), ["Score"]);
    assert!(format!("{small:?}").contains("pbi-slicer-small"));
    assert_eq!(texts(&shown(54.0)), ["Score", "5", "40"]);
}

#[test]
fn a_slicer_with_two_fields_opens_as_a_collapsed_tree() {
    let list = json!({"data": [{"properties": {"mode": lit("'Basic'")}}]});
    let content = Rect::new(0.0, 0.0, 300.0, 200.0);

    let mut v = visual("s", "slicer", list);
    v.projections = ["Loyalty Tier", "Product"]
        .map(|name| Projection {
            role: "Values".into(),
            display_name: Some(name.into()),
            ..Projection::default()
        })
        .to_vec();
    let outer = slicer_view(&["Coffee", "Tea"], all_selected());

    let g = render_visual(&Fixture::new(v, content, outer).ctx()).unwrap();

    assert_eq!(texts(&g), ["Loyalty Tier, Product", "Coffee", "Tea"]);
}

#[test]
fn a_slicer_with_two_fields_shows_the_values_that_were_saved_open() {
    let list = json!({"data": [{"properties": {"mode": lit("'Basic'")}}]});
    let content = Rect::new(0.0, 0.0, 300.0, 200.0);
    let level = |collapsed: bool, opened: Json| {
        let mut v = visual("s", "slicer", list.clone());
        let state = json!([{
            "roles": ["Values"],
            "levels": [
                {"queryRefs": ["T.Loyalty Tier"], "isCollapsed": collapsed},
                {"queryRefs": ["T.Product"], "isCollapsed": true}
            ],
            "root": opened
        }]);
        v.extra
            .insert("expansionStates".into(), PropValue::Json(state));
        v.projections = vec![shown_field("Loyalty Tier"), shown_field("Product")];
        render_visual(&Fixture::new(v, content, two_levels(vec![1])).ctx()).unwrap()
    };

    let all = level(false, json!({}));
    let tea = json!({"children": [
        {"identityValues": [{"Literal": {"Value": "'Tea'"}}], "isToggled": true}
    ]});
    let one = level(true, tea);

    assert_eq!(
        texts(&all)[1..],
        ["Coffee", "Latte", "Mocha", "Tea", "Green"]
    );
    assert_eq!(texts(&one)[1..], ["Coffee", "Tea", "Green"]);
    let left = |name: &str| text_nodes(&all).iter().find(|t| t.text == name).unwrap().x;
    assert!(left("Latte") > left("Coffee"));
}

#[test]
fn buttons_that_do_not_fit_scroll_or_page() {
    let content = Rect::new(0.0, 0.0, 400.0, 90.0);
    let view = || slicer_view(&["A", "B", "C", "D"], all_selected());
    let with = |style: Option<&str>| {
        let mut objects = json!({"layout": [{"properties": {"rowCount": lit("1L")}}]});
        if let Some(style) = style {
            objects["overFlow"] = json!([{"properties": {"overFlowStyle": lit(style)}}]);
        }
        drawn("advancedSlicerVisual", objects, content, view())
    };
    let thumb = |g: &Group| has_fill(g, Color::rgb(0x8A, 0x8A, 0x8A));

    let (plain, pages) = (with(None), with(Some("0D")));

    assert!(thumb(&plain) && !thumb(&pages));
    assert!(nodes(&pages).iter().any(|n| matches!(n, Node::Path(_))));
    assert_eq!((tiles(&pages)[0].y, tiles(&plain)[0].y), (20.5, 0.5));
}

#[test]
fn cards_of_a_button_slicer_stand_as_far_apart_as_set() {
    let content = Rect::new(0.0, 0.0, 500.0, 60.0);
    let apart = |style: &str, space: Option<&str>| {
        let mut layout = json!({"style": lit(style), "rowCount": lit("1L")});
        if let Some(space) = space {
            layout["cellPadding"] = lit(space);
        }
        let t = tiles(&buttons(layout, content, &["A", "B", "C"]));
        t[1].x - t[0].right()
    };

    let set = apart("'Cards'", Some("20D"));
    let unset = apart("'Cards'", None);
    let table = apart("'Table'", Some("20D"));

    assert!((set - unset - 12.0).abs() < 1.5, "{set} {unset}");
    assert!(table < 2.0, "{table}");
}

#[test]
fn empty_button_places_are_kept_only_when_fit_to_space_is_off() {
    let content = Rect::new(0.0, 0.0, 500.0, 60.0);
    let right = |fits: &str| {
        let grid = json!({"columnCount": lit("5L"), "rowCount": lit("1L"), "autoGrid": lit(fits)});
        tiles(&buttons(grid, content, &["A", "B"]))[1].right()
    };

    assert!(right("true") > 490.0);
    assert!(right("false") < 200.0);
}

#[test]
fn every_button_of_an_overflowing_slicer_can_be_scrolled_into_view() {
    let content = Rect::new(0.0, 0.0, 400.0, 90.0);
    let seen = |style: &str, scroll: f64| {
        let objects = json!({
            "layout": [{"properties": {"rowCount": lit("1L")}}],
            "overFlow": [{"properties": {"overFlowStyle": lit(style)}}]
        });
        let view = slicer_view(&["A", "B", "C", "D"], all_selected());
        let f = Fixture::new(visual("s", "advancedSlicerVisual", objects), content, view);
        let opts = SlicerOptions {
            scroll,
            ..SlicerOptions::default()
        };
        let g = slicer::render_with(&f.ctx(), &opts).unwrap();
        let shown: Vec<String> = text_nodes(&g).iter().map(|t| t.text.clone()).collect();
        (shown, slicer::layout(&f.ctx(), &opts).max_scroll)
    };

    for style in ["0D", "1D"] {
        let (first, max_scroll) = seen(style, 0.0);
        let (last, _) = seen(style, max_scroll);

        assert!(max_scroll > 0.0);
        assert_eq!(
            (first, last),
            (
                vec!["A".into(), "B".into(), "C".into()],
                vec!["D".to_string()]
            )
        );
    }
}

#[test]
fn the_button_of_a_date_picker_follows_its_settings() {
    let content = Rect::new(0.0, 0.0, 400.0, 120.0);
    let first = |settings: Json| {
        let button = json!({"calendarButton": [{"properties": settings}]});
        let g = picker(button, vec![text("1"), text("2")], content);
        let boxes = nodes(&g)
            .into_iter()
            .filter(|n| matches!(n, Node::Rect(r) if r.stroke.is_some()))
            .count();
        (boxes, text_nodes(&g)[1].x)
    };

    let (boxed, near) = first(json!({}));
    let (bare, _) = first(json!({"strokeShow": lit("false")}));
    let (_, far) = first(json!({"iconSize": lit("40D")}));

    assert!(boxed > bare);
    assert!((far - near - 20.0).abs() < 0.01, "{near} {far}");
}

#[test]
fn the_corners_of_a_button_are_a_share_of_its_height_and_move_its_text() {
    let shown = |height: f64| {
        let objects = json!({
            "layout": [{"properties": {"rowCount": lit("1L")}}],
            "shapeCustomRectangle": [{"properties": {
                "tileShape": lit("'rectangleRounded'"),
                "rectangleRoundedCurve": lit("50L")
            }}]
        });
        let content = Rect::new(0.0, 0.0, 600.0, height);
        let view = slicer_view(&["A"], all_selected());
        let g = drawn("advancedSlicerVisual", objects, content, view);
        let (tile, radius) = nodes(&g)
            .into_iter()
            .find_map(|n| match n {
                Node::Rect(r) if r.radius > 0.0 => Some((r.rect, r.radius)),
                _ => None,
            })
            .unwrap();
        let text = nodes(&g)
            .into_iter()
            .find_map(|n| match n {
                Node::Text(t) => Some(t.x),
                _ => None,
            })
            .unwrap();
        (radius / tile.height, text)
    };

    let (low, high) = (shown(50.0), shown(100.0));

    assert!((low.0 - 0.5).abs() < 0.02, "{low:?}");
    assert!((high.0 - 0.5).abs() < 0.02, "{high:?}");
    assert!(high.1 > low.1 + 5.0, "{low:?} {high:?}");
}

#[test]
fn the_days_of_a_narrow_date_picker_go_on_a_second_line() {
    let days = || vec![text("Thursday 1 January"), text("Wednesday 1 July")];

    let wide = texts(&picker(
        json!({}),
        days(),
        Rect::new(0.0, 0.0, 600.0, 120.0),
    ));
    let narrow = texts(&picker(
        json!({}),
        days(),
        Rect::new(0.0, 0.0, 200.0, 160.0),
    ));

    assert_eq!(wide.len(), 3);
    assert!(narrow.len() > 3, "{narrow:?}");
}

#[test]
fn the_end_a_date_range_leaves_open_is_locked() {
    let mut dv = slicer_view(&[], all_selected());
    dv.metadata[0] = meta("Score", DataType::Int64, false);
    dv.categorical.as_mut().unwrap().categories[0].values = vec![int(5), int(40)];
    let shown = |mode: &str| {
        let list = json!({"data": [{"properties": {"mode": lit(mode)}}]});
        let f = Fixture::new(
            visual("s", "slicer", list),
            Rect::new(0.0, 0.0, 300.0, 100.0),
            dv.clone(),
        );
        let layout = slicer::layout(&f.ctx(), &SlicerOptions::default());
        let range = layout.range.unwrap();
        let g = render_visual(&f.ctx()).unwrap();
        let ink: Vec<Color> = text_nodes(&g)[1..].iter().map(|t| t.style.color).collect();
        (
            texts(&g),
            ink,
            range.low_box.is_some(),
            range.high_box.is_some(),
        )
    };

    let (words, both, ..) = shown("'Between'");
    let (before, locked, low, high) = shown("'Before'");

    assert_eq!(words, ["Score", "5", "40"]);
    assert_eq!(before, words);
    assert_eq!(both[0], both[1]);
    assert_ne!(locked[0], locked[1]);
    assert_eq!((low, high), (false, true));
}

#[test]
fn the_tiles_of_a_horizontal_slicer_have_room_around_their_text() {
    let years: Vec<String> = (2025..2037).map(|y| y.to_string()).collect();
    let years: Vec<&str> = years.iter().map(String::as_str).collect();
    let shown = |blank: Option<CellValue>, width: f64, height: f64| {
        let mut view = slicer_view(&years, all_selected());
        view.categorical.as_mut().unwrap().categories[0]
            .values
            .extend(blank);
        let objects = json!({
            "data": [{"properties": {"mode": lit("'Basic'")}}],
            "general": [{"properties": {"orientation": lit("1D")}}],
            "items": [{"properties": {"textSize": lit("9D")}}]
        });
        let content = Rect::new(0.0, 0.0, width, height);
        let g = drawn("slicer", objects, content, view);
        let first = text_nodes(&g)[1].x;
        let tiles = text_nodes(&g).len() - 1;
        let rows = text_nodes(&g)[1..].iter().filter(|t| t.x == first).count();
        (tiles / rows, rows)
    };
    let blank = CellValue::new(Value::Blank, "(Blank)");

    let plain = shown(None, 444.0, 60.0);
    let with_blank = shown(Some(blank), 444.0, 60.0);
    let (low, high) = (shown(None, 300.0, 146.0), shown(None, 300.0, 152.0));

    assert_eq!((plain, with_blank), ((8, 1), (6, 1)));
    assert_eq!((low.1, high.1), (2, 3));
}

#[test]
fn tiles_fill_the_columns_of_a_high_slicer_from_top_to_bottom() {
    let across = json!({
        "data": [{"properties": {"mode": lit("'Basic'")}}],
        "general": [{"properties": {"orientation": lit("1D")}}]
    });
    let names: Vec<String> = (1..=12).map(|i| i.to_string()).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let place = |content: Rect| {
        let g = drawn(
            "slicer",
            across.clone(),
            content,
            slicer_view(&names, all_selected()),
        );
        let all: Vec<(String, f64, f64)> = text_nodes(&g)[1..]
            .iter()
            .map(|t| (t.text.clone(), t.x, t.y))
            .collect();
        let columns = all.iter().filter(|t| (t.2 - all[0].2).abs() < 0.01).count();
        let second = (all[1].1 - all[0].1).abs() < 0.01;
        (all.len(), columns, second)
    };

    assert_eq!(place(Rect::new(0.0, 0.0, 330.0, 220.0)), (12, 3, true));
    assert_eq!(place(Rect::new(0.0, 0.0, 200.0, 140.0)), (6, 3, true));
    assert_eq!(place(Rect::new(0.0, 0.0, 900.0, 60.0)), (12, 12, false));
}
