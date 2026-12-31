//! Slicer: dropdown (collapsed header) and list/tile styles, selection
//! state, search box placeholder; hit ids SlicerItem. (owner:
//! visuals-grids)
//!
//! # Modes
//!
//! [`SlicerMode`] comes from `objects.data.mode`: `Dropdown`; `Basic`
//! (vertical list, or tiles when `general.orientation` is horizontal);
//! `Between`/`Before`/`After`/`Single` (range: value boxes + slider) and
//! `Relative`/`RelativeTime`/`RelativeDatePicker` ([`dates`]). Without
//! a mode, numeric and date fields default to a range and other fields to
//! a list; `advancedSlicerVisual` (button slicer) renders tiles ([`tiles`]).
//!
//! # Layout (page units, measured on the service renders)
//!
//! - Header (`objects.header`: `show`, `text` — default the names of the
//!   fields —, `fontColor`, `fontSize`, `fontFamily`, `bold`, `italic`,
//!   `underline`, `background`, `outline`): the `header` text class, one
//!   line starting 8px inside the content box, ellipsized with `…` before a
//!   26px reserve for the eraser icon. Without an own size it is three
//!   quarters as large on ranges and tiles lower than 150px. The controls
//!   start 2px below it. A button slicer has the visual's title instead.
//! - Dropdown: a box 5px below that, inset 5px left and right,
//!   `line height + 10` tall, `#EAEAEA` border; the summary ("All", the
//!   single selected value, the values and fields of a single selected pair,
//!   or "Multiple selections") in the `items` style (default `#605E5C`) 6px
//!   inside, and a chevron 12.75px from the right edge. A visual too low for
//!   the box cuts it off at the visual's edge.
//! - List: optional search box (`general.selfFilterEnabled`), an optional
//!   "Select all" row (`selection.selectAllCheckboxEnabled`, multi-select
//!   only), then one row per value with a checkbox, or a radio button with
//!   `selection.strictSingleSelect`, as large as the text. Rows are
//!   `line height + 2 × items.padding` tall and scroll with a scrollbar.
//!   Several fields make a tree ([`tree`]).
//!
//! # Selection state
//!
//! From the DataView's [`SlicerData`]: with nothing filtered the dropdown
//! shows "All"; list rows are all checked when the slicer is in inverted
//! ("select all") mode (`isInvertedSelectionMode` or an inverted
//! selection) and unchecked otherwise. Range bounds come from the
//! selection's condition in the [`crate::query::InteractionState`]
//! (`Between` or `>=`/`<=` comparisons), else the data's min and max.
//!
//! # Interactive canvas
//!
//! - List rows, popup rows and tiles are groups with
//!   `HitId::slicer_item(visual, row)` (`row` = category row of the
//!   DataView, or index in [`SlicerLayout::tree_rows`] with several fields);
//!   the "Select all" row uses [`SELECT_ALL_INDEX`]. The arrow of a tree row
//!   is a `pbi-expander` group.
//! - The collapsed dropdown box and the button of a relative date picker
//!   carry `HitId::button(visual)` (toggle the popup). Render the open state
//!   with [`SlicerOptions::dropdown_open`] and draw
//!   [`render_dropdown_popup`] on top of the page (it is not clipped to the
//!   visual); [`layout`] gives the rectangles (dropdown box, popup, search
//!   box, list viewport) and the scroll range.
//! - [`SlicerOptions::search`] filters rows (case-insensitive substring)
//!   and [`SlicerOptions::scroll`] scrolls the list, popup or tiles.

mod dates;
mod icons;
mod tiles;
mod tree;

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::dataview::{BLANK_LABEL, Categorical, CellValue, ColumnMeta, DataView, SlicerData};
use crate::query::relative::{RelativeAnchor, RelativePeriod};
use crate::scene::{
    Clip, Color, Group, HitId, Paint, PathBuilder, PathNode, Rect, RectNode, Stroke, TextAnchor,
};
use crate::text::TextStyle;
use crate::theme::{PropLookup, as_bool, as_number, as_text};

use super::VisualCtx;
use super::table::grid::{ellipsize, line_metrics, text_line, thumb};
use dates::{DateStyles, RangeSpec, RelativeView, range_spec};
use icons::{CHEVRON_HALF_W, checkbox, chevron, radio, tree_arrow};
use tiles::Buttons;

pub use tree::{SlicerRowRef, query_drill};

/// Hit index of the "Select all" row (`u32::MAX`, safe in JSON).
pub const SELECT_ALL_INDEX: usize = 4_294_967_295;
/// Hit index of the arrow to the previous tiles.
pub const PREVIOUS_TILES_INDEX: usize = SELECT_ALL_INDEX - 1;
/// Hit index of the arrow to the next tiles.
pub const NEXT_TILES_INDEX: usize = SELECT_ALL_INDEX - 2;
/// Dropdown summary with nothing filtered.
pub const ALL_LABEL: &str = "All";
/// Dropdown summary with several values selected.
pub const MULTIPLE_LABEL: &str = "Multiple selections";
/// Label of the "Select all" row.
pub const SELECT_ALL_LABEL: &str = "Select all";
/// Search box placeholder.
pub const SEARCH_PLACEHOLDER: &str = "Search";

/// Horizontal inset of controls inside the content box.
const INSET: f64 = 5.0;
/// Horizontal inset of checkboxes, range boxes and a picker's button.
const CONTROL_INSET: f64 = 8.0;
/// Space above a box.
const BOX_TOP: f64 = 5.0;
/// Visuals lower than this have a smaller header on ranges and tiles.
const LOW: f64 = 150.0;
/// Header text inset from the content box's left edge.
const HEADER_TEXT_INSET: f64 = 8.0;
/// Gap between the header line and the controls.
const HEADER_GAP: f64 = 2.0;
/// Space kept free right of the header text (eraser icon).
const ERASER_RESERVE: f64 = 26.0;
/// Vertical padding inside a box (dropdown, search, relative controls).
const BOX_PAD_Y: f64 = 5.0;
/// How far a box's text and chevron stand below its middle.
const BOX_TEXT_DOWN: f64 = 1.0;
/// Text inset inside a box (border included).
const BOX_TEXT_INSET: f64 = 6.0;
/// Chevron centre from the box's right edge.
const CHEVRON_RIGHT: f64 = 12.75;
/// Dropdown / search box border.
const BOX_BORDER: Color = Color::rgb(0xEA, 0xEA, 0xEA);
/// Popup border.
const POPUP_BORDER: Color = Color::rgb(0xC8, 0xC6, 0xC4);
/// Placeholder text color.
const PLACEHOLDER_COLOR: Color = Color::rgb(0xA1, 0x9F, 0x9D);
/// Gap between the checkbox and the label.
const CHECK_GAP: f64 = 8.0;
/// Rows shown in the dropdown popup before it scrolls.
const POPUP_MAX_ROWS: usize = 10;
/// Padding above and below the rows of the popup.
const POPUP_PADDING: f64 = 4.0;
/// Gap between tiles.
const TILE_GAP: f64 = 8.0;
/// Scrollbar of a list or of tiles, and the shortest thumb.
const SCROLLBAR: f64 = 8.0;
const SCROLLBAR_COLOR: Color = Color::rgb(0x8A, 0x8A, 0x8A);
const THUMB_MIN: f64 = 20.0;
/// Centre of a tree row's arrow, the space the arrow takes before the
/// checkbox, and the indentation per level.
const TREE_ARROW: f64 = 15.4;
const TREE_ROOM: f64 = 24.0;
const TREE_INDENT: f64 = 20.0;
const TREE_ARROW_COLOR: Color = Color::rgb(0x60, 0x5E, 0x5C);

/// How the slicer presents its values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SlicerMode {
    /// Collapsed box + popup list.
    Dropdown,
    /// Vertical list with checkboxes / radio buttons.
    List,
    /// Horizontal tiles (buttons).
    Tile,
    /// Numeric / date range: value boxes and a slider.
    Range,
    /// Relative date or time: `[Last ▾] [3] [Months ▾]`.
    Relative,
}

/// Interactive state of a slicer.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SlicerOptions {
    /// The dropdown popup is open (chevron points up; draw the popup with
    /// [`render_dropdown_popup`]).
    pub dropdown_open: bool,
    /// Search text (filters rows; shown in the search box).
    pub search: String,
    /// Scroll offset of the list / popup rows or the button tiles (page units; clamped).
    pub scroll: f64,
    /// Rows of a slicer over several fields ([`SlicerRowRef::key`]) that are
    /// open where the saved state has them closed, or the other way around.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub toggled: Vec<Vec<String>>,
}

/// Rectangles of a slicer (page units) for the interactive canvas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlicerLayout {
    pub mode: SlicerMode,
    /// Header band, when shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<Rect>,
    /// The dropdown box (dropdown mode) or the button of a relative date
    /// picker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dropdown: Option<Rect>,
    /// The popup of a dropdown, or of an open relative date picker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub popup: Option<Rect>,
    /// Search box (list or popup), when search is enabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<Rect>,
    /// Scrolling viewport (list, popup or tiles).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<Rect>,
    pub row_height: f64,
    /// Length of all rows (including "Select all") or tiles in the scroll
    /// direction.
    pub rows_height: f64,
    pub max_scroll: f64,
    /// How far a paging arrow of the tiles scrolls (`0` without tiles).
    #[serde(default)]
    pub page: f64,
    /// Visible rows of a slicer over several fields, before scrolling (hit
    /// `index` → row).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tree_rows: Vec<SlicerRowRef>,
    pub single_select: bool,
    /// Range mode: value boxes, slider and bounds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<RangeLayout>,
    /// Relative mode: the three controls and the current setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relative: Option<RelativeLayout>,
}

/// Geometry and bounds of a range slicer. Values are numbers, or OADate
/// days (days since 1899-12-30) for dates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RangeLayout {
    /// The lower bound's box (not in "Before" mode).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub low_box: Option<Rect>,
    /// The upper bound's box (not in "After" mode).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub high_box: Option<Rect>,
    /// The slider track (handles centred on its vertical middle).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<Rect>,
    /// Smallest and largest value of the field (`None` without data).
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// The current lower and upper bound (the data range when unset).
    pub low: Option<f64>,
    pub high: Option<f64>,
    pub low_text: String,
    pub high_text: String,
    /// A date field (values are OADate days).
    pub is_date: bool,
    /// A whole-number field.
    pub integer: bool,
    /// Single value mode (`data.mode = 'Single'`, what-if parameters): one
    /// box and one handle; the selection is the value equal to `low`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub single: bool,
    /// A single value slider's step: the smallest gap between two of the
    /// field's values, when it has two or more numbers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
}

/// Geometry and setting of a relative date / time slicer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelativeLayout {
    /// The Last / Next / This box.
    pub anchor_box: Rect,
    /// The number box (not for "This").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_box: Option<Rect>,
    /// The period box.
    pub period_box: Rect,
    pub anchor: RelativeAnchor,
    /// The number of periods, when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<u32>,
    pub period: RelativePeriod,
    pub include_today: bool,
    /// Relative time (minutes and hours only).
    pub time: bool,
    /// A relative condition is applied.
    pub active: bool,
}

/// One value row.
#[derive(Debug, Clone, PartialEq)]
struct Item {
    /// Hit index (category row, tree row or [`SELECT_ALL_INDEX`]).
    index: usize,
    label: String,
    checked: bool,
    /// Open or closed, for a tree row with rows below it.
    parent: Option<bool>,
    /// Level in the tree.
    depth: usize,
    /// Some of the rows below it are selected.
    partial: bool,
}

/// Resolved slicer state.
#[derive(Debug, Clone)]
struct Slicer {
    content: Rect,
    visual: String,
    mode: SlicerMode,
    header: Option<HeaderSpec>,
    items_style: TextStyle,
    items_bg: Option<Color>,
    single_select: bool,
    /// Radio buttons instead of checkboxes.
    radio: bool,
    dates: DateStyles,
    /// The first and last day of a date selection ([`SlicerData::period`]).
    period: Vec<CellValue>,
    culture: &'static str,
    select_all: bool,
    search_enabled: bool,
    item_padding: f64,
    /// Formatting of a button slicer.
    buttons: Option<Buttons>,
    /// One per category row (tiles, and a list of one field), unfiltered.
    items: Vec<Item>,
    /// Rows of a list over several fields, with what they stand for.
    tree: Option<(Vec<Item>, Vec<SlicerRowRef>)>,
    all_checked: bool,
    summary: String,
    range: Option<RangeSpec>,
    relative: Option<RelativeView>,
}

#[derive(Debug, Clone)]
struct HeaderSpec {
    text: String,
    style: TextStyle,
    background: Option<Color>,
    /// Bottom line.
    outline: Option<(Color, f64)>,
}

/// Renders the visual content (see module docs).
pub fn render(ctx: &VisualCtx<'_>) -> Option<Group> {
    render_with(ctx, &SlicerOptions::default())
}

/// Renders the slicer with an interactive state.
pub fn render_with(ctx: &VisualCtx<'_>, opts: &SlicerOptions) -> Option<Group> {
    let c = ctx.frame.content;
    if c.width <= 1.0 || c.height <= 1.0 {
        return None;
    }
    let s = Slicer::resolve(ctx, opts);
    let mut g = Group::new().with_class("pbi-slicer");
    let control_top = s.draw_header(ctx, &mut g);
    match s.mode {
        SlicerMode::Dropdown => s.draw_dropdown(ctx, &mut g, control_top, opts.dropdown_open),
        SlicerMode::List => {
            g.push(s.list(ctx, s.below(control_top), opts));
        }
        SlicerMode::Tile => s.draw_tiles(ctx, &mut g, control_top, opts.scroll),
        SlicerMode::Range => s.draw_range(ctx, &mut g, control_top),
        SlicerMode::Relative => s.draw_relative(ctx, &mut g, control_top),
    }
    Some(g)
}

/// The popup of a dropdown or a relative date picker (page units, below the
/// dropdown box or button; not clipped to the visual). Empty for other modes.
pub fn render_dropdown_popup(ctx: &VisualCtx<'_>, opts: &SlicerOptions) -> Group {
    let s = Slicer::resolve(ctx, opts);
    let mut g = Group::new().with_class("pbi-slicer-popup");
    let control_top = s.control_top();
    let panel = s.is_picker().then(|| s.picker_panel(control_top));
    let popup = match &panel {
        Some(panel) => panel.whole,
        None if s.mode == SlicerMode::Dropdown => s.popup_rect(control_top, opts),
        None => return g,
    };
    g.push(RectNode::new(popup.translate(1.0, 2.0)).fill(Paint::new(Color::BLACK, 0.08)));
    g.push(
        RectNode::new(popup)
            .fill(Paint::solid(s.items_bg.unwrap_or(Color::WHITE)))
            .stroke(Stroke::new(POPUP_BORDER, 1.0)),
    );
    if let Some(panel) = &panel {
        s.draw_panel(ctx, &mut g, panel);
    } else {
        g.push(s.list(ctx, popup.inset_uniform(1.0), opts));
    }
    g
}

/// Rectangles and scroll range of the slicer (see module docs).
pub fn layout(ctx: &VisualCtx<'_>, opts: &SlicerOptions) -> SlicerLayout {
    let s = Slicer::resolve(ctx, opts);
    let control_top = s.control_top();
    let header = s.header.as_ref().map(|_| s.header_rect());
    let (dropdown, popup, list_area) = match s.mode {
        SlicerMode::Dropdown => {
            let popup = s.popup_rect(control_top, opts);
            (
                Some(s.box_rect(control_top)),
                Some(popup),
                Some(popup.inset_uniform(1.0)),
            )
        }
        SlicerMode::Relative if s.is_picker() => {
            let popup = opts
                .dropdown_open
                .then(|| s.picker_panel(control_top).whole);
            (Some(s.picker_button(control_top)), popup, None)
        }
        SlicerMode::List => (None, None, Some(s.below(control_top))),
        SlicerMode::Tile | SlicerMode::Range | SlicerMode::Relative => (None, None, None),
    };
    let list = list_area.map(|a| s.list_geometry(a, opts));
    let tiles = (s.mode == SlicerMode::Tile)
        .then(|| s.tile_area(ctx, control_top, opts.scroll))
        .flatten();
    let range = s.range_layout(ctx, control_top, opts.dropdown_open);
    let relative = s.relative_layout(control_top, opts.dropdown_open);
    SlicerLayout {
        mode: s.mode,
        header,
        dropdown,
        popup,
        search: list.as_ref().and_then(|g| g.search),
        rows: list.as_ref().map(|g| g.rows).or(tiles.map(|t| t.area)),
        row_height: tiles.map_or_else(|| s.row_height(), |t| t.step),
        rows_height: list
            .as_ref()
            .map(|g| g.rows_height)
            .or(tiles.map(|t| t.extent))
            .unwrap_or(0.0),
        max_scroll: list
            .as_ref()
            .map(|g| g.max_scroll)
            .or(tiles.map(|t| t.max_scroll))
            .unwrap_or(0.0),
        page: tiles.map_or(0.0, |t| t.page),
        single_select: s.single_select,
        tree_rows: s.tree.map(|(_, refs)| refs).unwrap_or_default(),
        range,
        relative,
    }
}

/// A scroll offset between 0 and `max`.
fn clamp_scroll(scroll: f64, max: f64) -> f64 {
    if scroll.is_finite() {
        scroll.clamp(0.0, max.max(0.0))
    } else {
        0.0
    }
}

/// Geometry of a list (in an area).
#[derive(Debug, Clone)]
struct ListGeometry {
    search: Option<Rect>,
    rows: Rect,
    rows_height: f64,
    max_scroll: f64,
    scroll: f64,
    scrollbar: bool,
    items: Vec<Item>,
}

fn dataview<'a>(ctx: &VisualCtx<'a>) -> Option<&'a DataView> {
    match ctx.data {
        Some(Ok(dv)) => Some(dv),
        _ => None,
    }
}

/// Literal / theme value of `objects.<object>.<prop>` that is either a
/// number or text (e.g. `orientation`).
fn number_or_text(o: &PropLookup<'_>, object: &str, prop: &str) -> Option<String> {
    let v = o.value(object, prop)?;
    as_number(&v)
        .map(|n| n.to_string())
        .or_else(|| as_text(&v))
        .or_else(|| as_bool(&v).map(|b| b.to_string()))
}

/// Whether `visual` is a single value slider (`objects.data.mode =
/// 'Single'`, the slicer a what-if parameter adds): a selection on it is a
/// value, not a range.
pub fn is_single_value(theme: &crate::theme::ThemeResolver, visual: &pbi_model::Visual) -> bool {
    theme
        .visual(visual)
        .objects()
        .text("data", "mode")
        .is_some_and(|m| m.eq_ignore_ascii_case("single"))
}

impl HeaderSpec {
    /// The header of a slicer in `mode`, headed `fields` without a text of its
    /// own.
    fn read(ctx: &VisualCtx<'_>, o: &PropLookup<'_>, mode: SlicerMode, fields: String) -> Self {
        let mut style = o.text_style("header", "header");
        let sized = ["fontSize", "textSize"]
            .iter()
            .any(|prop| o.number("header", prop).is_some());
        let shrinks = matches!(mode, SlicerMode::Range | SlicerMode::Tile);
        if shrinks && !sized && ctx.visual.position.height < LOW {
            style.size_pt *= 0.75;
        }
        let outline_on = o
            .text("header", "outline")
            .map(|s| !s.eq_ignore_ascii_case("none"))
            .or_else(|| o.number("header", "outlineStyle").map(|n| n != 0.0))
            .unwrap_or(false);
        let outline = outline_on.then(|| {
            (
                o.color("header", "outlineColor")
                    .or_else(|| o.color("general", "outlineColor"))
                    .unwrap_or(Color::rgb(0xB3, 0xB0, 0xAD)),
                o.number("general", "outlineWeight")
                    .filter(|w| *w > 0.0)
                    .unwrap_or(1.0)
                    .min(10.0),
            )
        });
        Self {
            text: o
                .text("header", "text")
                .filter(|t| !t.is_empty())
                .unwrap_or(fields),
            style,
            background: o.color("header", "background"),
            outline,
        }
    }
}

impl Slicer {
    fn resolve(ctx: &VisualCtx<'_>, opts: &SlicerOptions) -> Self {
        let props = ctx.theme.visual(ctx.visual);
        let o = props.objects();
        let dv = dataview(ctx);
        let categorical = dv.and_then(|d| d.categorical.as_ref());
        let fields: Vec<&ColumnMeta> = categorical
            .into_iter()
            .flat_map(|c| &c.categories)
            .filter_map(|col| dv.and_then(|d| d.meta(col.meta_idx)))
            .collect();
        // The queried fields by the name in the model, then the ones that are
        // not queried yet.
        let mut names: Vec<String> = fields.iter().map(|m| m.display_name.clone()).collect();
        let labels = ctx.visual.projections_for("Values").map(|p| p.label());
        names.extend(labels.skip(names.len()).map(str::to_owned));
        let field_type = fields.first().and_then(|m| m.data_type.as_ref());
        let range_type =
            field_type.is_some_and(|t| t.is_numeric() || *t == pbi_model::DataType::DateTime);
        let is_button = ctx.visual.visual_type == "advancedSlicerVisual";
        let horizontal = number_or_text(&o, "general", "orientation")
            .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("horizontal"));
        let mode_text = o.text("data", "mode").map(|m| m.to_ascii_lowercase());
        let mode = match mode_text.as_deref() {
            Some("dropdown") => SlicerMode::Dropdown,
            Some("relative" | "relativetime" | "relativedatepicker") => SlicerMode::Relative,
            Some("between" | "before" | "after" | "single") => SlicerMode::Range,
            Some(_) if horizontal => SlicerMode::Tile,
            Some(_) => SlicerMode::List,
            None if is_button || horizontal => SlicerMode::Tile,
            None if range_type => SlicerMode::Range,
            None => SlicerMode::List,
        };
        let mode_text = mode_text.as_deref().unwrap_or_default();

        let header = (o.bool("header", "show").unwrap_or(true) && !is_button)
            .then(|| HeaderSpec::read(ctx, &o, mode, names.join(", ")));
        let secondary = ctx
            .theme
            .named_color("foregroundNeutralSecondary")
            .unwrap_or(Color::rgb(0x60, 0x5E, 0x5C));
        let in_list = mode == SlicerMode::List;
        let mut items_style = o.text_style("items", if in_list { "largeLabel" } else { "label" });
        if !in_list && o.color("items", "fontColor").is_none() {
            items_style.color = secondary;
        }

        let inverted_mode = o
            .bool("data", "isInvertedSelectionMode")
            .or_else(|| o.bool("general", "isInvertedSelectionMode"))
            .unwrap_or(false);
        let slicer = dv.and_then(|d| d.slicer.clone()).unwrap_or(SlicerData {
            all_selected: true,
            ..SlicerData::default()
        });
        let all_checked = slicer.all_selected && (inverted_mode || slicer.inverted);
        let selected: HashSet<usize> = slicer.selected.iter().copied().collect();
        let items: Vec<Item> = (0..categorical.map_or(0, Categorical::len))
            .map(|i| Item {
                index: i,
                label: categorical.map(|c| row_label(c, i)).unwrap_or_default(),
                checked: if slicer.all_selected {
                    all_checked
                } else {
                    selected.contains(&i) != slicer.inverted
                },
                parent: None,
                depth: 0,
                partial: false,
            })
            .collect();
        let is_list = matches!(mode, SlicerMode::List | SlicerMode::Dropdown);
        let tree = categorical
            .filter(|_| is_list && names.len() > 1)
            .map(|c| tree::rows(ctx, c, &items, names.len(), opts));
        let summary = if slicer.all_selected {
            ALL_LABEL.to_owned()
        } else {
            match slicer.values.as_slice() {
                [only] if !slicer.inverted => summary_label(only, &names),
                _ => MULTIPLE_LABEL.to_owned(),
            }
        };
        let condition = ctx
            .state
            .shown_selection(&ctx.visual.name)
            .and_then(|s| s.condition.as_ref());
        let relative =
            (mode == SlicerMode::Relative).then(|| RelativeView::read(&o, mode_text, condition));
        let is_picker = relative.as_ref().is_some_and(RelativeView::is_picker);
        let range = (mode == SlicerMode::Range || (is_picker && range_type))
            .then(|| range_spec(ctx, dv, mode_text, field_type, &slicer.period));
        Self {
            content: ctx.frame.content,
            visual: ctx.visual.name.clone(),
            mode,
            header,
            items_bg: o.color("items", "background"),
            items_style,
            single_select: o.bool("selection", "singleSelect").unwrap_or(true),
            radio: o.bool("selection", "strictSingleSelect").unwrap_or(false),
            dates: DateStyles::read(&o, secondary),
            period: slicer.period,
            culture: pbi_locale::Culture::for_dax(dv.map_or("en-US", DataView::culture)).tag,
            select_all: o
                .bool("selection", "selectAllCheckboxEnabled")
                .unwrap_or(false),
            search_enabled: o.bool("general", "selfFilterEnabled").unwrap_or(false),
            item_padding: o
                .number("items", "padding")
                .filter(|p| *p >= 0.0)
                .unwrap_or(4.0)
                .min(40.0),
            buttons: is_button.then(|| Buttons::read(&o)),
            items,
            tree,
            all_checked,
            summary,
            range,
            relative,
        }
    }

    /// The content below `control_top`.
    fn below(&self, control_top: f64) -> Rect {
        let c = self.content;
        Rect::new(
            c.x,
            control_top,
            c.width,
            (c.bottom() - control_top).max(0.0),
        )
    }

    fn header_line_height(&self) -> f64 {
        self.header
            .as_ref()
            .map_or(0.0, |h| line_metrics(&h.style).0)
    }

    fn header_rect(&self) -> Rect {
        let c = self.content;
        Rect::new(
            c.x,
            c.y,
            c.width,
            (self.header_line_height() + 4.0).min(c.height),
        )
    }

    /// Top of the controls below the header.
    fn control_top(&self) -> f64 {
        match &self.header {
            Some(_) => self.content.y + self.header_line_height() + HEADER_GAP,
            None => self.content.y,
        }
    }

    fn box_height(&self) -> f64 {
        line_metrics(&self.items_style).0 + 2.0 * BOX_PAD_Y
    }

    /// Height of a list row; the text's line or the checkbox with the space
    /// around it, whichever is higher.
    fn row_height(&self) -> f64 {
        let check = (self.check_size() * 1.275).round();
        line_metrics(&self.items_style).0.max(check) + 2.0 * self.item_padding
    }

    /// Side of a checkbox: the text's size.
    fn check_size(&self) -> f64 {
        self.items_style.size_px()
    }

    fn box_rect(&self, control_top: f64) -> Rect {
        let c = self.content;
        Rect::new(
            c.x + INSET,
            control_top + BOX_TOP,
            (c.width - 2.0 * INSET).max(0.0),
            self.box_height(),
        )
    }

    /// Draws the header and returns the top of the controls.
    fn draw_header(&self, ctx: &VisualCtx<'_>, g: &mut Group) -> f64 {
        let Some(h) = &self.header else {
            return self.content.y;
        };
        let c = self.content;
        let rect = self.header_rect();
        if let Some(bg) = h.background {
            g.push(RectNode::new(rect).fill(Paint::solid(bg)));
        }
        if let Some((color, w)) = h.outline {
            g.push(
                RectNode::new(Rect::new(rect.x, rect.bottom() - w, rect.width, w))
                    .fill(Paint::solid(color)),
            );
        }
        let (_, ascent) = line_metrics(&h.style);
        let max_w = (c.width - HEADER_TEXT_INSET - ERASER_RESERVE).max(0.0);
        let text = ellipsize(ctx.fonts, &h.text, &h.style, max_w);
        if !text.is_empty() {
            g.push(text_line(
                c.x + HEADER_TEXT_INSET,
                c.y + ascent,
                text,
                &h.style,
                TextAnchor::Start,
            ));
        }
        self.control_top()
    }

    fn draw_dropdown(&self, ctx: &VisualCtx<'_>, g: &mut Group, control_top: f64, open: bool) {
        let b = self.box_rect(control_top);
        if b.width <= 0.0 {
            return;
        }
        let mut bg = Group::new()
            .with_id(HitId::button(&self.visual))
            .with_class("pbi-slicer-dropdown");
        bg.push(
            RectNode::new(b.inset_uniform(0.5))
                .fill(Paint::solid(self.items_bg.unwrap_or(Color::WHITE)))
                .stroke(Stroke::new(BOX_BORDER, 1.0)),
        );
        let (lh, ascent) = line_metrics(&self.items_style);
        let text_w = (b.width - 2.0 * BOX_TEXT_INSET - CHEVRON_RIGHT - CHEVRON_HALF_W).max(0.0);
        let text = ellipsize(ctx.fonts, &self.summary, &self.items_style, text_w);
        if !text.is_empty() {
            bg.push(text_line(
                b.x + BOX_TEXT_INSET,
                b.y + (b.height - lh) / 2.0 + ascent + BOX_TEXT_DOWN,
                text,
                &self.items_style,
                TextAnchor::Start,
            ));
        }
        bg.push(chevron(
            b.right() - CHEVRON_RIGHT,
            b.y + b.height / 2.0 + BOX_TEXT_DOWN,
            open,
            self.items_style.color,
        ));
        // A visual that is too low cuts the box off at its own edge, below the
        // content.
        let c = self.content;
        g.clip = Some(Clip::rect(Rect::new(
            c.x,
            c.y,
            c.width,
            ctx.frame.inner.bottom() - c.y,
        )));
        g.push(bg);
    }

    fn popup_rect(&self, control_top: f64, opts: &SlicerOptions) -> Rect {
        let b = self.box_rect(control_top);
        let rows = self.visible_items(opts).count() + usize::from(self.shows_select_all(opts));
        let rows_h = self.row_height() * rows.clamp(1, POPUP_MAX_ROWS) as f64;
        let search_h = if self.search_enabled {
            self.box_height() + 4.0
        } else {
            0.0
        };
        Rect::new(
            b.x,
            b.bottom() + 2.0,
            b.width,
            rows_h + search_h + 2.0 + 2.0 * POPUP_PADDING,
        )
    }

    fn shows_select_all(&self, opts: &SlicerOptions) -> bool {
        self.select_all && !self.single_select && opts.search.trim().is_empty()
    }

    /// Rows matching the search text (a tree is searched while it is built).
    fn visible_items(&self, opts: &SlicerOptions) -> impl Iterator<Item = &Item> {
        let needle = opts.search.trim().to_lowercase();
        let (items, needle) = match &self.tree {
            Some((rows, _)) => (rows, String::new()),
            None => (&self.items, needle),
        };
        items
            .iter()
            .filter(move |i| needle.is_empty() || i.label.to_lowercase().contains(&needle))
    }

    fn list_geometry(&self, area: Rect, opts: &SlicerOptions) -> ListGeometry {
        let padding = if self.mode == SlicerMode::Dropdown {
            POPUP_PADDING
        } else {
            0.0
        };
        let mut top = area.y + padding;
        let search = self.search_enabled.then(|| {
            let r = Rect::new(
                area.x + 4.0,
                top,
                (area.width - 8.0).max(0.0),
                self.box_height(),
            );
            top += r.height + 4.0;
            r
        });
        let mut items = Vec::new();
        if self.shows_select_all(opts) {
            items.push(Item {
                index: SELECT_ALL_INDEX,
                label: SELECT_ALL_LABEL.to_owned(),
                checked: self.all_checked,
                parent: None,
                depth: 0,
                partial: false,
            });
        }
        items.extend(self.visible_items(opts).cloned());
        let rows = Rect::new(
            area.x,
            top,
            area.width,
            (area.bottom() - top - padding).max(0.0),
        );
        let rows_height = items.len() as f64 * self.row_height();
        let max_scroll = (rows_height - rows.height).max(0.0);
        ListGeometry {
            search,
            rows,
            rows_height,
            max_scroll,
            scroll: clamp_scroll(opts.scroll, max_scroll),
            scrollbar: max_scroll > 0.0,
            items,
        }
    }

    /// A list of checkbox / radio rows in `area` (list mode and popup).
    fn list(&self, ctx: &VisualCtx<'_>, area: Rect, opts: &SlicerOptions) -> Group {
        let geo = self.list_geometry(area, opts);
        let mut g = Group::new().with_class("pbi-slicer-list");
        if let Some(sr) = geo.search {
            g.push(self.search_box(ctx, sr, &opts.search));
        }
        let row_h = self.row_height();
        let size = self.check_size();
        let (_, ascent) = line_metrics(&self.items_style);
        let mut rows = Group::new().with_clip(Clip::rect(geo.rows));
        let text_right = geo.rows.right() - if geo.scrollbar { SCROLLBAR } else { 0.0 };
        let first = (geo.scroll / row_h).floor().max(0.0) as usize;
        for (k, item) in geo.items.iter().enumerate().skip(first) {
            let y = geo.rows.y + k as f64 * row_h - geo.scroll;
            if y > geo.rows.bottom() {
                break;
            }
            let mut ig = Group::new().with_id(HitId::slicer_item(&self.visual, item.index));
            let row_rect = Rect::new(geo.rows.x, y, (text_right - geo.rows.x).max(0.0), row_h);
            ig.push(RectNode::new(row_rect).fill(Paint::new(Color::WHITE, 0.0)));
            let indent = item.depth as f64 * TREE_INDENT;
            let mut cx = geo.rows.x + CONTROL_INSET + indent;
            let cy = y + (row_h - size) / 2.0;
            let color = self.items_style.color;
            if let Some(open) = item.parent {
                let x = geo.rows.x + TREE_ARROW + indent;
                let area = Rect::new(cx, y, TREE_ROOM, row_h);
                let mut arrow = Group::new().with_class("pbi-expander");
                arrow.push(RectNode::new(area).fill(Paint::new(Color::WHITE, 0.0)));
                arrow.push(tree_arrow(x, y + row_h / 2.0 - 1.0, open, TREE_ARROW_COLOR));
                ig.push(arrow);
            }
            let select_all = item.index == SELECT_ALL_INDEX;
            if self.tree.is_some() && !select_all {
                cx += TREE_ROOM;
            }
            if self.radio && !select_all {
                ig.push(radio(cx, cy, size, item.checked, color));
            } else {
                ig.push(checkbox(cx, cy, size, item.checked, color));
            }
            if item.partial {
                let inner = Rect::new(cx, cy, size, size).inset_uniform(size * 0.25);
                ig.push(RectNode::new(inner).fill(Paint::solid(color)));
            }
            let tx = cx + size + CHECK_GAP;
            let text = ellipsize(
                ctx.fonts,
                &item.label,
                &self.items_style,
                (text_right - tx - 2.0).max(0.0),
            );
            if !text.is_empty() {
                ig.push(text_line(
                    tx,
                    y + self.item_padding + ascent,
                    text,
                    &self.items_style,
                    TextAnchor::Start,
                ));
            }
            rows.push(ig);
        }
        g.push(rows);
        if geo.scrollbar {
            let track = geo.rows.height;
            let ratio = (track / geo.rows_height).max(THUMB_MIN / track.max(1.0));
            let (pos, len) = thumb(track, ratio, geo.scroll, geo.max_scroll);
            let bar = Rect::new(
                geo.rows.right() - SCROLLBAR,
                geo.rows.y + pos,
                SCROLLBAR,
                len,
            );
            g.push(RectNode::new(bar).fill(Paint::solid(SCROLLBAR_COLOR)));
        }
        g
    }

    fn search_box(&self, ctx: &VisualCtx<'_>, r: Rect, search: &str) -> Group {
        let mut g = Group::new().with_class("pbi-slicer-search");
        g.push(
            RectNode::new(r.inset_uniform(0.5))
                .fill(Paint::solid(Color::WHITE))
                .stroke(Stroke::new(BOX_BORDER, 1.0)),
        );
        // Magnifier: a circle and a handle.
        let (cx, cy) = (r.x + BOX_TEXT_INSET + 4.0, r.y + r.height / 2.0 - 1.0);
        let stroke = Stroke::new(self.items_style.color, 1.0);
        let mut p = PathBuilder::new();
        p.move_to(cx + 4.0, cy)
            .arc_to(4.0, 4.0, 0.0, true, true, cx - 4.0, cy)
            .arc_to(4.0, 4.0, 0.0, true, true, cx + 4.0, cy)
            .close();
        g.push(PathNode::new(p.build()).stroke(stroke.clone()));
        g.line(cx + 2.9, cy + 2.9, cx + 6.0, cy + 6.0, stroke);
        let (lh, ascent) = line_metrics(&self.items_style);
        let (text, color) = if search.is_empty() {
            (SEARCH_PLACEHOLDER, PLACEHOLDER_COLOR)
        } else {
            (search, self.items_style.color)
        };
        let tx = cx + 12.0;
        let shown = ellipsize(
            ctx.fonts,
            text,
            &self.items_style,
            (r.right() - tx - BOX_TEXT_INSET).max(0.0),
        );
        if !shown.is_empty() {
            g.push(text_line(
                tx,
                r.y + (r.height - lh) / 2.0 + ascent,
                shown,
                &self.items_style.clone().with_color(color),
                TextAnchor::Start,
            ));
        }
        g
    }
}

/// Label of category row `i` (several fields joined with ` / `).
fn row_label(c: &Categorical, i: usize) -> String {
    let parts: Vec<String> = c
        .categories
        .iter()
        .filter_map(|col| col.values.get(i))
        .map(cell_label)
        .collect();
    parts.join(" / ")
}

fn cell_label(cell: &CellValue) -> String {
    if cell.formatted.is_empty() && cell.is_blank() {
        BLANK_LABEL.to_owned()
    } else {
        cell.formatted.clone()
    }
}

/// The dropdown's text for one selected tuple: the value, or with several
/// fields each value with its field, `Tea (Category) + Green (Product)`.
fn summary_label(chosen: &[CellValue], fields: &[String]) -> String {
    if let [only] = chosen {
        return cell_label(only);
    }
    let parts = chosen
        .iter()
        .zip(fields)
        .map(|(cell, field)| format!("{} ({field})", cell_label(cell)));
    parts.collect::<Vec<_>>().join(" + ")
}
