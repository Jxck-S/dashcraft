//! Cards: `cardVisual` (new card), legacy `card`, `multiRowCard` and a
//! basic `kpi`. (owner: visuals-basics)
//!
//! Values are the DataView's formatted text ([`CellValue::formatted`]);
//! BLANK shows `(Blank)`, on the new card `--`. The display unit (`labels.labelDisplayUnits`
//! on the legacy card, `value.labelDisplayUnits` on the new card; `None`, K,
//! M, bn, T) scales numbers as data labels do, with `labelPrecision`
//! decimals; `Auto` takes the unit that fits the value (`2.02K` for 2024). A
//! format that scales by itself keeps its text. Query errors never reach
//! these renderers (see [`super::common::error_content`]).
//!
//! # `cardVisual` (new card)
//!
//! Each value field is a *tile*, `layout.cellPadding` apart, in one row, one
//! column or a grid (`layout.orientation`, [`TileLayout`]). Tiles share the
//! visual evenly; those past `columnCount` or `rowCount` scroll. A measure
//! can have its own display unit and decimals. Measured against Power BI
//! renders (a 153×100 card: value baseline 51px and label baseline 76px
//! below the top):
//!
//! - tiles sit inside `layout.paddingUniform` (theme 12) of the content box;
//!   text sits inside the tile's `padding.paddingUniform` (theme 12, often
//!   set to 6);
//! - value (`value.*` over the `callout` text class; theme: Segoe UI
//!   Semibold) and label (`label.*` over `label`; theme color
//!   `foregroundNeutralSecondary`, `position` `belowValue`/`aboveValue`)
//!   form a block `spacing.verticalSpacing` (theme 2) apart, using the
//!   families' own line boxes (Calibri 1.22em), centred vertically and
//!   aligned per `layout.alignment` (default left);
//! - **font sizes are honoured** (`value.fontSize`, e.g. 24 or 16);
//! - **clipping**: a block taller than the tile stays centred and is cut off
//!   at both ends; a text wider than the tile ends in an ellipsis;
//! - **inner tile border**: the tile has its own border, drawn when
//!   `border.show` (color `border.color`, default foreground) or
//!   `outline.show` (default **on**, color `outline.lineColor`, grey) — reports often turn both off and use the container
//!   border instead (`visualContainerObjects.border`, padding 0); tile shape
//!   `shapeCustomRectangle.tileShape` (`rectangleRoundedByPixel` →
//!   `rectangleRoundedCurve` px corners);
//! - tile fill `fillCustom` (when shown), else `cardCalloutArea`
//!   `backgroundFillColor` (when shown); accent bar `accentBar` (when
//!   shown);
//! - reference labels (fields in a `*reference*` role) list below the
//!   callout as `title  value` lines after an optional `divider`.
//!
//! # Legacy `card`
//!
//! Value (`labels.*` over `callout`) centred, ending in an ellipsis when too wide,
//! with the category label (`categoryLabels.*` over `largeLightLabel`: 12pt
//! `#605E5C`) below when `categoryLabels.show` (default true). A card too low
//! for them keeps them centred and cuts both ends off.
//!
//! # `multiRowCard`
//!
//! One block per row: the only text column as the card title
//! (`cardTitle.*` over `largeLabel`), then each field as value
//! (`dataLabels.*` over `largeLabel`) over its name (`categoryLabels.*` over
//! `largeLightLabel`), in equal columns; a bar (`card.barShow`, `barWeight`,
//! `barColor`), a background and `card.cardPadding` between the cards.
//!
//! # `kpi`
//!
//! The last non-blank `Indicator` value (`indicator.*` over `callout`),
//! colored by `Goal` (`status.direction`: high is good → theme `good` /
//! `bad`), `Goal: … (±x%)` below, and the trend (`TrendLine` axis) as a
//! translucent area across the bottom.

use pbi_engine::Value;
use pbi_model::{AggregationFunction, DataType};
use serde::{Deserialize, Serialize};

use crate::dataview::{BLANK_LABEL, CellValue, ColumnMeta, DataView, DataViewKind};
use crate::layout::TextAlign;
use crate::scene::{
    Clip, Color, Group, Insets, Paint, PathBuilder, PathData, PathNode, Rect, RectNode, Stroke,
    TextAnchor,
};
use crate::text::TextStyle;
use crate::theme::{PropLookup, as_number};

use pbi_locale::Culture;

use super::VisualCtx;
use super::charts::format::{DisplayUnit, NumberStyle, data_label_in};
use super::common::{data_view, display_value, ellipsize, family_metrics, text_node, text_width};
use super::table::grid::{GridScroll, column_property, line_metrics};

/// Interactive state of a card.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CardOptions {
    /// Scroll offset of the tiles or the cards of a multi-row card (page
    /// units; clamped).
    pub scroll: GridScroll,
}

/// Where a card's tiles or rows scroll ([`scroll_area`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CardScroll {
    /// The offsets, clamped.
    pub scroll: GridScroll,
    pub max_x: f64,
    pub max_y: f64,
    pub viewport: Rect,
}

/// Tiles shown at most (untrusted-input guard).
const MAX_TILES: usize = 200;
/// BLANK on a new card.
const NO_VALUE: &str = "--";
/// Columns and rows of a grid of tiles without `columnCount` / `rowCount`.
const GRID_COLUMNS: usize = 5;
const GRID_ROWS: usize = 3;
/// Default size of a new card's label.
const LABEL_PT: f64 = 12.0;
/// Scrollbar width, and the room it takes from the tiles.
const SCROLLBAR: f64 = 8.0;
const SCROLLBAR_ROOM: f64 = 13.0;
const SCROLLBAR_ACROSS: Color = Color::rgb(0xD9, 0xD9, 0xD9);
const SCROLLBAR_DOWN: Color = Color::rgb(0x8A, 0x8A, 0x8A);
/// Height that tiles in a column that scrolls give up together.
const SCROLLED_COLUMN_ROOM: f64 = 4.0;
/// Legacy card: the label's baseline below the value's, on top of the
/// label's height, and how far the value stands above the middle.
const CARD_LABEL_GAP: f64 = 8.0;
const CALLOUT_UP: f64 = 4.0;
/// Multi-row card rows shown at most.
const MAX_ROWS: usize = 500;
/// Multi-row card: least width of a field, the space between two fields, two
/// lines of fields, the title and the fields, and two cards.
const FIELD_MIN_WIDTH: f64 = 114.0;
const FIELD_GAP: f64 = 20.0;
const FIELD_ROW_GAP: f64 = 7.0;
const CARD_TITLE_GAP: f64 = 5.0;
const CARD_GAP: f64 = 20.0;
/// Shortest thumb of a multi-row card's scrollbar, and the length it always
/// leaves free.
const THUMB_MIN: f64 = 20.0;
const THUMB_TRAVEL: f64 = 12.0;

/// One value of a card.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CardTile {
    pub value: String,
    pub label: String,
    /// Small-multiple header (category values), if any.
    pub header: Option<String>,
    /// Reference labels: `(title, value)`.
    pub references: Vec<(String, String)>,
}

/// Renders a card (dispatching on `visualType`).
pub fn render(ctx: &VisualCtx<'_>) -> Option<Group> {
    render_with(ctx, &CardOptions::default())
}

/// [`render`] with a scroll offset.
pub fn render_with(ctx: &VisualCtx<'_>, opts: &CardOptions) -> Option<Group> {
    match ctx.visual.visual_type.as_str() {
        "card" => legacy_card(ctx),
        "multiRowCard" => multi_row_card(ctx, opts),
        "kpi" => kpi(ctx),
        _ => new_card(ctx, opts),
    }
}

/// How far the visual scrolls (`None` when everything fits).
pub fn scroll_area(ctx: &VisualCtx<'_>, opts: &CardOptions) -> Option<CardScroll> {
    let dv = data_view(ctx)?;
    let o = ctx.theme.visual(ctx.visual).objects();
    let area = match ctx.visual.visual_type.as_str() {
        "cardVisual" => {
            let tiles = card_tiles(dv).len();
            (tiles > 0).then(|| TileLayout::new(&o, ctx.frame.content, tiles).scroll_area(opts))
        }
        "multiRowCard" => RowCards::new(ctx, dv, &o).map(|cards| cards.scroll_area(opts)),
        _ => None,
    };
    area.filter(|a| a.max_x > 0.0 || a.max_y > 0.0)
}

/// An offset between 0 and `max`.
fn clamp_scroll(scroll: f64, max: f64) -> f64 {
    if scroll.is_finite() {
        scroll.clamp(0.0, max)
    } else {
        0.0
    }
}

fn is_reference_role(role: &str) -> bool {
    role.to_ascii_lowercase().contains("reference")
}

fn label_of(dv: &DataView, idx: usize) -> String {
    dv.meta(idx)
        .map(|m| m.display_name.clone())
        .unwrap_or_default()
}

/// Display unit and decimals of a card's values (`labelDisplayUnits`,
/// `labelPrecision`); `unit` is `None` for `Auto`: the unit that fits.
#[derive(Debug, Clone, Copy)]
struct ValueUnits {
    unit: Option<DisplayUnit>,
    precision: Option<usize>,
}

impl ValueUnits {
    fn from_objects(o: &PropLookup<'_>, object: &str) -> Self {
        Self {
            unit: DisplayUnit::from_setting(o.number(object, "labelDisplayUnits")),
            precision: o.number(object, "labelPrecision").and_then(decimals),
        }
    }

    /// These units with the ones set for the measure `meta` alone.
    fn of_measure(self, ctx: &VisualCtx<'_>, meta: Option<&ColumnMeta>) -> Self {
        let own = |property: &str| {
            let query_ref = &meta?.query_ref;
            as_number(column_property(
                &ctx.visual.objects,
                "value",
                property,
                query_ref,
            )?)
        };
        let unit = own("labelDisplayUnits");
        Self {
            unit: unit.map_or(self.unit, |u| DisplayUnit::from_setting(Some(u))),
            precision: own("labelPrecision").and_then(decimals).or(self.precision),
        }
    }
}

/// A `labelPrecision` as a number of decimals.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn decimals(precision: f64) -> Option<usize> {
    (precision.is_finite()).then(|| precision.clamp(0.0, 10.0) as usize)
}

/// A value's formatted text; BLANK shows `(Blank)`.
fn shown(cell: &CellValue) -> String {
    if cell.formatted.is_empty() && cell.is_blank() {
        BLANK_LABEL.to_owned()
    } else {
        display_value(cell)
    }
}

/// A value's text: the formatted text, or the number scaled to `units`.
fn value_text(dv: &DataView, meta: usize, cell: &CellValue, units: Option<ValueUnits>) -> String {
    let Some(u) = units else {
        return shown(cell);
    };
    let Some(v) = cell
        .raw
        .is_numeric()
        .then(|| cell.raw.as_f64())
        .flatten()
        .filter(|v| v.is_finite())
    else {
        return shown(cell);
    };
    let culture = Culture::for_dax(dv.culture());
    let unit = u.unit.unwrap_or_else(|| DisplayUnit::auto(v));
    let format = cell
        .format
        .as_deref()
        .or_else(|| {
            let meta = dv.meta(meta)?;
            let counted = matches!(
                meta.source.aggregation,
                Some(AggregationFunction::CountNonNull | AggregationFunction::DistinctCount)
            );
            (meta.format_string.as_deref()).filter(|_| !counted || unit.is_none())
        })
        .or_else(|| matches!(cell.raw, Value::Double(_) | Value::Decimal(_)).then_some("#,0.00"));
    let style = NumberStyle::from_format_in(format, culture);
    let precision = u.precision.or_else(|| {
        (!unit.is_none() && !style.percent).then(|| {
            format.map_or(2, |_| {
                super::charts::gauge::format_decimals(format).unwrap_or(0)
            })
        })
    });
    data_label_in(
        v,
        &cell.formatted,
        v.abs(),
        &style,
        Some(unit),
        precision,
        culture,
    )
}

/// The tiles of a card's DataView (single value, one-row table, table with
/// category columns, or categorical data).
pub fn card_tiles(dv: &DataView) -> Vec<CardTile> {
    card_tiles_in(dv, &|_| None)
}

fn card_tiles_in(dv: &DataView, units: &dyn Fn(usize) -> Option<ValueUnits>) -> Vec<CardTile> {
    let mut out = Vec::new();
    match dv.kind {
        DataViewKind::Single => {
            let idx = dv.metadata.iter().position(|m| m.is_measure).unwrap_or(0);
            let value = dv.single.as_ref().map_or_else(
                || BLANK_LABEL.to_owned(),
                |c| value_text(dv, idx, c, units(idx)),
            );
            out.push(CardTile {
                value,
                label: label_of(dv, idx),
                ..CardTile::default()
            });
        }
        DataViewKind::Table => {
            let Some(t) = dv.table.as_ref() else {
                return out;
            };
            let is_ref = |m: usize| {
                dv.meta(m)
                    .is_some_and(|c| c.roles.iter().any(|r| is_reference_role(r)))
            };
            let is_cat = |m: usize| dv.meta(m).is_some_and(|c| !c.is_measure) && !is_ref(m);
            let cols: Vec<(usize, usize)> = t.columns.iter().copied().enumerate().collect();
            let cats: Vec<usize> = cols
                .iter()
                .filter(|(_, m)| is_cat(*m))
                .map(|c| c.0)
                .collect();
            let refs: Vec<(usize, usize)> =
                cols.iter().copied().filter(|(_, m)| is_ref(*m)).collect();
            let mut vals: Vec<(usize, usize)> = cols
                .iter()
                .copied()
                .filter(|(_, m)| !is_cat(*m) && !is_ref(*m))
                .collect();
            if vals.is_empty() && cats.is_empty() {
                vals = refs.clone();
            }
            let rows: Vec<&Vec<CellValue>> = if t.rows.is_empty() && cats.is_empty() {
                Vec::new()
            } else {
                t.rows.iter().collect()
            };
            if rows.is_empty() && cats.is_empty() {
                for (_, m) in &vals {
                    out.push(CardTile {
                        value: BLANK_LABEL.to_owned(),
                        label: label_of(dv, *m),
                        ..CardTile::default()
                    });
                }
                return out;
            }
            for row in rows {
                let header = (!cats.is_empty()).then(|| {
                    cats.iter()
                        .filter_map(|i| row.get(*i).map(shown))
                        .collect::<Vec<_>>()
                        .join(", ")
                });
                let references: Vec<(String, String)> = refs
                    .iter()
                    .filter_map(|(i, m)| row.get(*i).map(|c| (label_of(dv, *m), shown(c))))
                    .collect();
                let fields = if vals.is_empty() { &cats } else { &Vec::new() };
                for i in fields {
                    if let Some(c) = row.get(*i) {
                        out.push(CardTile {
                            value: shown(c),
                            label: t
                                .columns
                                .get(*i)
                                .map(|m| label_of(dv, *m))
                                .unwrap_or_default(),
                            header: None,
                            references: references.clone(),
                        });
                    }
                }
                for (i, m) in &vals {
                    if let Some(c) = row.get(*i) {
                        out.push(CardTile {
                            value: value_text(dv, *m, c, units(*m)),
                            label: label_of(dv, *m),
                            header: header.clone(),
                            references: references.clone(),
                        });
                    }
                }
                if out.len() >= MAX_TILES {
                    break;
                }
            }
        }
        DataViewKind::Categorical => {
            let Some(cat) = dv.categorical.as_ref() else {
                return out;
            };
            for row in 0..cat.len().min(MAX_TILES) {
                let header = (!cat.categories.is_empty()).then(|| {
                    cat.categories
                        .iter()
                        .filter_map(|c| c.values.get(row).map(shown))
                        .collect::<Vec<_>>()
                        .join(", ")
                });
                for v in &cat.values {
                    if let Some(c) = v.values.get(row) {
                        out.push(CardTile {
                            value: value_text(dv, v.meta_idx, c, units(v.meta_idx)),
                            label: label_of(dv, v.meta_idx),
                            header: header.clone(),
                            references: Vec::new(),
                        });
                    }
                }
            }
        }
        DataViewKind::Empty | DataViewKind::Matrix => {}
    }
    out.truncate(MAX_TILES);
    out
}

/// Number of an object, trying several property names.
fn num(o: &PropLookup<'_>, object: &str, props: &[&str]) -> Option<f64> {
    props.iter().find_map(|p| o.number(object, p))
}

/// `paddingUniform`, or the individual sides when `paddingIndividual`.
fn padding(o: &PropLookup<'_>, object: &str, default: f64) -> Insets {
    let uniform = o
        .number(object, "paddingUniform")
        .unwrap_or(default)
        .max(0.0);
    if o.bool(object, "paddingIndividual").unwrap_or(false) {
        let side = |names: &[&str]| num(o, object, names).unwrap_or(uniform).max(0.0);
        Insets {
            top: side(&["topMargin", "paddingTop", "top"]),
            right: side(&["rightMargin", "paddingRight", "right"]),
            bottom: side(&["bottomMargin", "paddingBottom", "bottom"]),
            left: side(&["leftMargin", "paddingLeft", "left"]),
        }
    } else {
        Insets::uniform(uniform)
    }
}

fn align_of(o: &PropLookup<'_>, candidates: &[(&str, &str)], default: TextAlign) -> TextAlign {
    candidates
        .iter()
        .find_map(|(obj, p)| o.text(obj, p))
        .map_or(default, |a| TextAlign::parse(&a))
}

/// A one-line text at `top` (line top), aligned in the horizontal span
/// `(x, width)`, clipped to `clip`.
fn line_at(
    g: &mut Group,
    text: &str,
    style: &TextStyle,
    (x, w): (f64, f64),
    top: f64,
    align: TextAlign,
    clip: Rect,
) {
    if text.is_empty() {
        return;
    }
    let ascent = family_metrics(style).ascent_px(style);
    let (ax, anchor) = match align {
        TextAlign::Left => (x, TextAnchor::Start),
        TextAlign::Center => (x + w / 2.0, TextAnchor::Middle),
        TextAlign::Right => (x + w, TextAnchor::End),
    };
    g.push(text_node(ax, top + ascent, text, style, anchor, Some(clip)));
}

fn new_card(ctx: &VisualCtx<'_>, opts: &CardOptions) -> Option<Group> {
    let dv = data_view(ctx)?;
    let o = ctx.theme.visual(ctx.visual).objects();
    let units = ValueUnits::from_objects(&o, "value");
    let mut tiles = card_tiles_in(dv, &|meta| Some(units.of_measure(ctx, dv.meta(meta))));
    for tile in tiles.iter_mut().filter(|t| t.value == BLANK_LABEL) {
        NO_VALUE.clone_into(&mut tile.value);
    }
    let area = ctx.frame.content;
    if tiles.is_empty() || area.width <= 0.0 || area.height <= 0.0 {
        return None;
    }
    let layout = TileLayout::new(&o, area, tiles.len());
    let style = TileStyle::new(ctx, &o);
    let at = layout.scroll_area(opts);
    let mut shown = Group::new();
    for (i, tile) in tiles.iter().enumerate() {
        let rect = layout.tile(i, at.scroll);
        if rect.intersect(&layout.view).is_some_and(|r| !r.is_empty()) {
            draw_tile(ctx, &mut shown, tile, rect, &style);
        }
    }
    let mut g = Group::new();
    if at.max_x > 0.0 || at.max_y > 0.0 {
        layout.draw_scrollbar(&mut g, &at);
        g.push(shown.with_clip(Clip::rect(layout.view)));
    } else {
        g.children = shown.children;
    }
    (!g.is_empty()).then_some(g)
}

/// Where the tiles of a new card are: next to each other, below each other
/// (`layout.orientation` 1) or in a grid (0). `columnCount` and `rowCount`
/// are how many show at once.
struct TileLayout {
    /// The card without its padding.
    area: Rect,
    /// The tiles, without the scrollbar.
    view: Rect,
    /// Columns and rows that show.
    cols: usize,
    rows: usize,
    /// Columns and rows of all tiles.
    all_cols: usize,
    all_rows: usize,
    /// Size of a tile and the space between two.
    width: f64,
    height: f64,
    gap: f64,
}

impl TileLayout {
    /// `tiles`: one or more.
    fn new(o: &PropLookup<'_>, content: Rect, tiles: usize) -> Self {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let count = |property: &str| {
            let n = o.number("layout", property).filter(|n| n.is_finite())?;
            Some(n.clamp(1.0, 100.0) as usize)
        };
        let kind = o.number("layout", "orientation").unwrap_or(2.0);
        let (all_cols, all_rows, cols) = if kind == 0.0 {
            let cols = count("columnCount").unwrap_or(GRID_COLUMNS).min(tiles);
            (cols, tiles.div_ceil(cols.max(1)), cols)
        } else if kind == 1.0 {
            (1, tiles, 1)
        } else {
            (tiles, 1, count("columnCount").unwrap_or(tiles))
        };
        let cols = cols.min(all_cols).max(1);
        let rows = count("rowCount").unwrap_or(GRID_ROWS).min(all_rows).max(1);
        let gap = o.number("layout", "cellPadding").unwrap_or(8.0).max(0.0);
        let area = content.inset(padding(o, "layout", 0.0));
        let (mut view, mut under) = (area, 0.0);
        if all_rows > rows {
            view.width = (area.width - SCROLLBAR_ROOM).max(0.0);
            under = SCROLLED_COLUMN_ROOM;
        } else if all_cols > cols {
            view.height = (area.height - SCROLLBAR_ROOM).max(0.0);
        }
        let side = |length: f64, count: usize| {
            let gaps = gap * (count - 1) as f64;
            ((length - gaps) / count as f64).floor().max(0.0)
        };
        Self {
            area,
            view,
            cols,
            rows,
            all_cols: all_cols.max(1),
            all_rows,
            width: side(view.width, cols),
            height: side(view.height - under, rows),
            gap,
        }
    }

    /// Tile `i`, scrolled.
    fn tile(&self, i: usize, scroll: GridScroll) -> Rect {
        let (row, col) = (i / self.all_cols, i % self.all_cols);
        Rect::new(
            self.view.x + col as f64 * (self.width + self.gap) - scroll.x,
            self.view.y + row as f64 * (self.height + self.gap) - scroll.y,
            self.width,
            self.height,
        )
    }

    fn scroll_area(&self, opts: &CardOptions) -> CardScroll {
        let max = |all: usize, shown: usize, tile: f64| (all - shown) as f64 * (tile + self.gap);
        let max_x = max(self.all_cols, self.cols, self.width);
        let max_y = max(self.all_rows, self.rows, self.height);
        CardScroll {
            scroll: GridScroll {
                x: clamp_scroll(opts.scroll.x, max_x),
                y: clamp_scroll(opts.scroll.y, max_y),
            },
            max_x,
            max_y,
            viewport: self.view,
        }
    }

    /// The scrollbar beside or below the tiles.
    fn draw_scrollbar(&self, g: &mut Group, at: &CardScroll) {
        let area = self.area;
        let thumb = |length: f64, shown: usize, all: usize| {
            let tile = (length - self.gap * (shown - 1) as f64) / shown as f64;
            length * length / (tile * all as f64 + self.gap * (all - 1) as f64)
        };
        let (bar, color) = if at.max_y > 0.0 {
            let length = thumb(area.height, self.rows, self.all_rows);
            let y = area.y + (area.height - length) * at.scroll.y / at.max_y;
            let x = area.right() - SCROLLBAR;
            (Rect::new(x, y, SCROLLBAR, length), SCROLLBAR_DOWN)
        } else {
            let length = thumb(area.width, self.cols, self.all_cols);
            let x = area.x + (area.width - length) * at.scroll.x / at.max_x;
            let y = self.view.bottom() + 3.0;
            (Rect::new(x, y, length, SCROLLBAR), SCROLLBAR_ACROSS)
        };
        g.push(RectNode::new(bar).fill(Paint::solid(color)));
    }
}

/// Resolved formatting shared by every tile of a new card.
struct TileStyle {
    value: TextStyle,
    label: TextStyle,
    show_label: bool,
    label_above: bool,
    spacing: f64,
    padding: Insets,
    align: TextAlign,
    valign: String,
    radius: f64,
    fill: Option<Paint>,
    border: Option<Stroke>,
    accent: Option<(Color, f64)>,
    ref_title: TextStyle,
    ref_value: TextStyle,
    divider: Option<Stroke>,
}

impl TileStyle {
    fn new(ctx: &VisualCtx<'_>, o: &PropLookup<'_>) -> Self {
        let theme = ctx.theme;
        // Fallbacks for themes without `visualStyles.cardVisual` (the
        // service's defaults: Segoe UI Semibold callout, secondary label).
        let mut value = o.text_style("value", "callout");
        if o.color("value", "fontColor").is_none() && o.color("value", "color").is_none() {
            value.color = theme.foreground();
        }
        if o.text("value", "fontFamily").is_none() && value.family == "DIN" {
            value.family = "Segoe UI Semibold".to_owned();
        }
        let mut label = o.text_style("label", "label");
        if o.number("label", "fontSize").is_none() {
            label.size_pt = LABEL_PT;
        }
        if o.color("label", "fontColor").is_none() && o.color("label", "color").is_none() {
            label.color = theme
                .named_color("foregroundNeutralSecondary")
                .unwrap_or(Color::rgb(0x60, 0x5E, 0x5C));
        }
        let tile_shape = o
            .text("shapeCustomRectangle", "tileShape")
            .unwrap_or_default()
            .to_ascii_lowercase();
        let radius = if tile_shape.contains("round") {
            o.number("shapeCustomRectangle", "rectangleRoundedCurve")
                .unwrap_or(4.0)
                .max(0.0)
        } else {
            0.0
        };
        let fill = if o.bool("fillCustom", "show") == Some(true) {
            let color = o
                .color("fillCustom", "fillColor")
                .or_else(|| o.color("fillCustom", "color"))
                .unwrap_or_else(|| theme.background());
            let t = o
                .number("fillCustom", "transparency")
                .unwrap_or(0.0)
                .clamp(0.0, 100.0);
            Some(Paint::with_transparency(color, t))
        } else if o.bool("cardCalloutArea", "show") == Some(true) {
            o.color("cardCalloutArea", "backgroundFillColor")
                .map(Paint::solid)
        } else {
            None
        }
        .filter(Paint::is_visible);
        let own_border = o
            .get("border", "show")
            .is_some_and(|p| p.source == crate::theme::PropSource::Visual);
        let border = if own_border && o.bool("border", "show") == Some(true) {
            let color = o
                .color("border", "color")
                .or_else(|| o.color("border", "lineColor"))
                .unwrap_or_else(|| theme.foreground());
            let w = num(o, "border", &["width", "weight"]).unwrap_or(1.0);
            Some(Stroke::new(color, w))
        } else if o.bool("outline", "show").unwrap_or(true) {
            let color = o
                .color("outline", "lineColor")
                .unwrap_or(Color::rgb(0xB3, 0xB0, 0xAD));
            let w = num(o, "outline", &["weight", "width"]).unwrap_or(1.0);
            let t = o
                .number("outline", "transparency")
                .unwrap_or(0.0)
                .clamp(0.0, 100.0);
            Some(Stroke::new(color, w).with_opacity(1.0 - t / 100.0))
        } else {
            None
        }
        .filter(Stroke::is_visible);
        let accent = (o.bool("accentBar", "show") == Some(true)).then(|| {
            (
                o.color("accentBar", "color")
                    .unwrap_or_else(|| theme.data_color(0)),
                num(o, "accentBar", &["width", "weight"])
                    .unwrap_or(6.0)
                    .max(0.0),
            )
        });
        let mut ref_title = o.text_style("referenceLabelTitle", "label");
        if let Some(c) = o.color("referenceLabelTitle", "titleFontColor") {
            ref_title.color = c;
        }
        let mut ref_value = o.text_style("referenceLabelValue", "label");
        if let Some(f) = o.text("referenceLabelValue", "valueFontFamily") {
            ref_value.family = f;
        }
        if let Some(c) = o.color("referenceLabelValue", "valueFontColor") {
            ref_value.color = c;
        }
        let divider = (o.bool("divider", "show").unwrap_or(true)).then(|| {
            Stroke::new(
                o.color("divider", "dividerColor")
                    .or_else(|| theme.named_color("backgroundLight"))
                    .unwrap_or(Color::rgb(0xF3, 0xF2, 0xF1)),
                num(o, "divider", &["dividerWeight", "weight"]).unwrap_or(1.0),
            )
        });
        let position = o.text("label", "position").unwrap_or_default();
        Self {
            value,
            label,
            show_label: o.bool("label", "show").unwrap_or(true),
            label_above: !position.eq_ignore_ascii_case("belowValue"),
            spacing: o
                .number("spacing", "verticalSpacing")
                .unwrap_or(8.0)
                .clamp(0.0, 1_000.0),
            padding: padding(o, "padding", 12.0),
            align: align_of(
                o,
                &[
                    ("layout", "alignment"),
                    ("layout", "horizontalAlignment"),
                    ("value", "horizontalAlignment"),
                    ("cardCalloutArea", "horizontalAlignment"),
                ],
                TextAlign::Left,
            ),
            valign: o
                .text("layout", "verticalAlignment")
                .unwrap_or_default()
                .to_ascii_lowercase(),
            radius,
            fill,
            border,
            accent,
            ref_title,
            ref_value,
            divider,
        }
    }
}

fn draw_tile(ctx: &VisualCtx<'_>, g: &mut Group, tile: &CardTile, rect: Rect, s: &TileStyle) {
    if rect.width <= 0.0 || rect.height <= 0.0 {
        return;
    }
    if let Some(fill) = s.fill {
        g.push(RectNode::new(rect).radius(s.radius).fill(fill));
    }
    let mut body = rect;
    if let Some((color, w)) = s.accent {
        let w = w.min(rect.width);
        g.rect(
            Rect::new(rect.x, rect.y, w, rect.height),
            Some(Paint::solid(color)),
            None,
        );
        body = Rect::new(rect.x + w, rect.y, rect.width - w, rect.height);
    }
    let line = s.border.as_ref().map_or(0.0, |stroke| stroke.width);
    // Below zero, the text stays centred.
    let inner = Rect::new(
        body.x + s.padding.left + line,
        body.y + s.padding.top,
        body.width - s.padding.left - s.padding.right - line,
        body.height - s.padding.top - s.padding.bottom,
    );
    if inner.width > 0.0 {
        let mut text = Group::new().with_clip(Clip::rect(body));
        tile_text(ctx, &mut text, tile, inner, body, s);
        if !text.is_empty() {
            g.push(text);
        }
    }
    if let Some(stroke) = &s.border {
        let r = rect.inset_uniform(stroke.width / 2.0);
        g.push(
            RectNode::new(r)
                .radius((s.radius - stroke.width / 2.0).max(0.0))
                .stroke(stroke.clone()),
        );
    }
}

fn tile_text(
    ctx: &VisualCtx<'_>,
    g: &mut Group,
    tile: &CardTile,
    inner: Rect,
    clip: Rect,
    s: &TileStyle,
) {
    let vm = family_metrics(&s.value);
    let lm = family_metrics(&s.label);
    let value_h = vm.line_height_px(&s.value);
    let label_h = if s.show_label && !tile.label.is_empty() {
        lm.line_height_px(&s.label)
    } else {
        0.0
    };
    let header_style = s.label.clone();
    let header_h = tile
        .header
        .as_ref()
        .map_or(0.0, |_| lm.line_height_px(&header_style) + s.spacing);
    let rm = family_metrics(&s.ref_title);
    let ref_line = rm
        .line_height_px(&s.ref_title)
        .max(family_metrics(&s.ref_value).line_height_px(&s.ref_value));
    let refs_h = if tile.references.is_empty() {
        0.0
    } else {
        8.0 + ref_line * tile.references.len() as f64
    };
    let block = header_h
        + value_h
        + if label_h > 0.0 {
            s.spacing + label_h
        } else {
            0.0
        }
        + refs_h;
    let line = s.border.as_ref().map_or(0.0, |stroke| stroke.width);
    let top = if block > inner.height {
        inner.y + (inner.height - block) / 2.0
    } else {
        match s.valign.as_str() {
            "top" => inner.y,
            "bottom" => inner.bottom() - block,
            _ => inner.y + (inner.height - block) / 2.0,
        }
    };
    let mut top = if line > 0.0 {
        (top + line + 0.5).floor()
    } else {
        top.round()
    };
    let (x, w) = (inner.x, inner.width);
    if let Some(h) = &tile.header {
        let t = ellipsize(ctx.fonts, h, &header_style, w);
        line_at(g, &t, &header_style, (x, w), top, s.align, clip);
        top += header_h;
    }
    let shortened = |text: &str, style: &TextStyle| {
        let short = ellipsize(ctx.fonts, text, style, w);
        match text.chars().next() {
            Some(first) if short != text && short.chars().count() < 2 => format!("{first}\u{2026}"),
            _ => short,
        }
    };
    let clip = Rect::new(x, clip.y, w, clip.height);
    let draw_label = |g: &mut Group, top: f64| {
        let label = shortened(&tile.label, &s.label);
        line_at(g, &label, &s.label, (x, w), top, s.align, clip);
    };
    let value = shortened(&tile.value, &s.value);
    if label_h > 0.0 && s.label_above {
        draw_label(g, top);
        top += label_h + s.spacing;
        line_at(g, &value, &s.value, (x, w), top, s.align, clip);
        top += value_h;
    } else {
        line_at(g, &value, &s.value, (x, w), top, s.align, clip);
        top += value_h;
        if label_h > 0.0 {
            top += s.spacing;
            draw_label(g, top);
            top += label_h;
        }
    }
    if !tile.references.is_empty() {
        top += 4.0;
        if let Some(d) = &s.divider {
            g.line(x, top, x + w, top, d.clone());
        }
        top += 4.0;
        for (title, value) in &tile.references {
            let tm = family_metrics(&s.ref_title);
            let vm = family_metrics(&s.ref_value);
            let baseline = top + tm.ascent_px(&s.ref_title).max(vm.ascent_px(&s.ref_value));
            let title_w = text_width(ctx.fonts, title, &s.ref_title);
            g.push(text_node(
                x,
                baseline,
                title.clone(),
                &s.ref_title,
                TextAnchor::Start,
                Some(clip),
            ));
            let value_x = x + title_w + 8.0;
            if value_x < x + w {
                g.push(text_node(
                    x + w,
                    baseline,
                    ellipsize(ctx.fonts, value, &s.ref_value, x + w - value_x),
                    &s.ref_value,
                    TextAnchor::End,
                    Some(clip),
                ));
            }
            top += ref_line;
        }
    }
}

fn legacy_card(ctx: &VisualCtx<'_>) -> Option<Group> {
    let dv = data_view(ctx)?;
    let o = ctx.theme.visual(ctx.visual).objects();
    let tile = card_tiles_in(dv, &|_| Some(ValueUnits::from_objects(&o, "labels")))
        .into_iter()
        .next()?;
    let c = ctx.frame.content;
    if c.width <= 0.0 || c.height <= 0.0 {
        return None;
    }
    let value = o.text_style("labels", "callout");
    let label = o.text_style("categoryLabels", "largeLightLabel");
    let show_label = o.bool("categoryLabels", "show").unwrap_or(true) && !tile.label.is_empty();
    let fonts = ctx.fonts;
    let label_h = if show_label {
        line_metrics(&label).0
    } else {
        0.0
    };
    let baseline = c.y + (c.height + value.size_px() - label_h) / 2.0 - CALLOUT_UP;
    let top = |baseline: f64, style: &TextStyle| baseline - family_metrics(style).ascent_px(style);
    let mut g = Group::new();
    let v = ellipsize(fonts, &tile.value, &value, c.width);
    line_at(
        &mut g,
        &v,
        &value,
        (c.x, c.width),
        top(baseline, &value),
        TextAlign::Center,
        c,
    );
    if show_label {
        let l = ellipsize(fonts, &tile.label, &label, c.width);
        line_at(
            &mut g,
            &l,
            &label,
            (c.x, c.width),
            top(baseline + label_h + CARD_LABEL_GAP, &label),
            TextAlign::Center,
            c,
        );
    }
    (!g.is_empty()).then_some(g)
}

/// Formatting and places of the cards of a multi-row card.
struct RowCards<'a> {
    content: Rect,
    rows: &'a [Vec<CellValue>],
    /// Column of the title: the only text field.
    title: Option<usize>,
    /// The other fields: column and metadata index.
    fields: Vec<(usize, usize)>,
    /// Fields next to each other, and the distance between two.
    columns: usize,
    pitch: f64,
    title_style: TextStyle,
    value_style: TextStyle,
    label_style: TextStyle,
    show_labels: bool,
    /// Color and width of the bar left of each card.
    bar: Option<(Color, f64)>,
    background: Option<Color>,
    /// Left of the texts.
    text_x: f64,
    value_height: f64,
    /// Height of a value with its label.
    field_height: f64,
    /// Top of the first line of fields in a card.
    first_field: f64,
    height: f64,
    /// Space between two cards.
    gap: f64,
}

impl<'a> RowCards<'a> {
    /// `None` without data or room.
    fn new(ctx: &VisualCtx<'_>, dv: &'a DataView, o: &PropLookup<'_>) -> Option<Self> {
        let t = dv.table.as_ref()?;
        let content = ctx.frame.content;
        if content.width <= 0.0 || content.height <= 0.0 {
            return None;
        }
        let value_style = o.text_style("dataLabels", "largeLabel");
        let label_style = o.text_style("categoryLabels", "largeLightLabel");
        let mut title_style = o.text_style("cardTitle", "largeLabel");
        if o.bool("cardTitle", "bold").is_none() && o.text("cardTitle", "fontFamily").is_none() {
            title_style.weight = title_style.weight.max(600);
        }
        let show_labels = o.bool("categoryLabels", "show").unwrap_or(true);
        let bar = o.bool("card", "barShow").unwrap_or(true).then(|| {
            (
                o.color("card", "barColor")
                    .unwrap_or(Color::rgb(0xB3, 0xB0, 0xAD)),
                o.number("card", "barWeight")
                    .unwrap_or(2.0)
                    .clamp(0.0, 50.0),
            )
        });
        let is_text = |m: &usize| {
            dv.meta(*m)
                .is_some_and(|c| !c.is_measure && c.data_type == Some(DataType::String))
        };
        let title = (t.columns.iter().position(is_text))
            .filter(|_| t.columns.iter().filter(|m| is_text(m)).count() == 1);
        let fields: Vec<(usize, usize)> = (t.columns.iter().copied().enumerate())
            .filter(|(column, _)| Some(*column) != title)
            .collect();
        let line = |style: &TextStyle| family_metrics(style).line_height_px(style).ceil();
        let value_height = line(&value_style);
        let label_height = if show_labels { line(&label_style) } else { 0.0 };
        let field_height = value_height + label_height;
        let bar_width = bar.map_or(0.0, |b| b.1);
        let text_x = content.x + bar_width + if bar_width > 0.0 { 10.0 } else { 0.0 };
        let room = (content.right() - text_x).max(0.0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let columns = ((room / FIELD_MIN_WIDTH).floor() as usize).clamp(1, fields.len().max(1));
        let title_height = title.map_or(0.0, |_| line(&title_style));
        let lines = fields.len().div_ceil(columns);
        let fields_height =
            (lines as f64 * (field_height + FIELD_ROW_GAP) - FIELD_ROW_GAP).max(0.0);
        let first_field = if title.is_some() && lines > 0 {
            title_height + CARD_TITLE_GAP
        } else {
            title_height
        };
        Some(Self {
            content,
            rows: t.rows.get(..t.rows.len().min(MAX_ROWS))?,
            title,
            columns,
            pitch: room / columns as f64,
            fields,
            title_style,
            value_style,
            label_style,
            show_labels,
            bar: bar.filter(|b| b.1 > 0.0),
            background: o.color("card", "cardBackground"),
            text_x,
            value_height,
            field_height,
            first_field,
            height: first_field + fields_height,
            gap: (o.number("card", "cardPadding"))
                .unwrap_or(CARD_GAP)
                .max(0.0),
        })
    }

    /// Height of all cards. The gap below the last of several counts, so the
    /// cards scroll past their end.
    fn total_height(&self) -> f64 {
        match self.rows.len() {
            1 => self.height,
            n => n as f64 * (self.height + self.gap),
        }
    }

    fn scroll_area(&self, opts: &CardOptions) -> CardScroll {
        let over = self.total_height() - self.content.height;
        let max_y = if over > 1.0 { over } else { 0.0 };
        CardScroll {
            scroll: GridScroll {
                x: 0.0,
                y: clamp_scroll(opts.scroll.y, max_y),
            },
            max_x: 0.0,
            max_y,
            viewport: self.content,
        }
    }

    /// The card of `row` with its top at `y`.
    fn draw(&self, ctx: &VisualCtx<'_>, g: &mut Group, dv: &DataView, row: &[CellValue], y: f64) {
        let c = self.content;
        let mut fill = |color: Color, width: f64| {
            let area = Rect::new(c.x, y, width, self.height);
            if let Some(area) = area.intersect(&c) {
                g.rect(area, Some(Paint::solid(color)), None);
            }
        };
        if let Some(color) = self.background {
            fill(color, c.width);
        }
        if let Some((color, width)) = self.bar {
            fill(color, width);
        }
        let mut line = |text: &str, style: &TextStyle, x: f64, width: f64, top: f64| {
            let text = ellipsize(ctx.fonts, text, style, width.max(1.0));
            let baseline = top + family_metrics(style).ascent_px(style);
            g.push(text_node(
                x,
                baseline,
                text,
                style,
                TextAnchor::Start,
                Some(c),
            ));
        };
        if let Some(cell) = self.title.and_then(|column| row.get(column)) {
            let room = self.pitch * self.columns as f64;
            line(&shown(cell), &self.title_style, self.text_x, room, y);
        }
        for (k, &(column, meta)) in self.fields.iter().enumerate() {
            let Some(cell) = row.get(column) else {
                continue;
            };
            let x = self.text_x + (k % self.columns) as f64 * self.pitch;
            let is_last = k % self.columns + 1 == self.columns;
            let width = self.pitch - if is_last { 0.0 } else { FIELD_GAP };
            let above = (k / self.columns) as f64 * (self.field_height + FIELD_ROW_GAP);
            let top = y + self.first_field + above;
            line(&shown(cell), &self.value_style, x, width, top);
            if self.show_labels {
                let top = top + self.value_height;
                line(&label_of(dv, meta), &self.label_style, x, width, top);
            }
        }
    }
}

fn multi_row_card(ctx: &VisualCtx<'_>, opts: &CardOptions) -> Option<Group> {
    let dv = data_view(ctx)?;
    let o = ctx.theme.visual(ctx.visual).objects();
    let cards = RowCards::new(ctx, dv, &o)?;
    let at = cards.scroll_area(opts);
    let c = cards.content;
    let mut g = Group::new();
    for (i, row) in cards.rows.iter().enumerate() {
        let y = c.y + i as f64 * (cards.height + cards.gap) - at.scroll.y;
        if y >= c.bottom() {
            break;
        }
        if y + cards.height > c.y {
            cards.draw(ctx, &mut g, dv, row, y);
        }
    }
    if at.max_y > 0.0 {
        let length = (c.height * c.height / cards.total_height()).floor();
        let length = length
            .min(c.height - THUMB_TRAVEL)
            .max(THUMB_MIN)
            .min(c.height);
        let y = c.y + (c.height - length) * at.scroll.y / at.max_y;
        let bar = Rect::new(c.right() - SCROLLBAR, y, SCROLLBAR, length);
        g.rect(bar, Some(Paint::solid(SCROLLBAR_DOWN)), None);
    }
    (!g.is_empty()).then_some(g)
}

fn kpi(ctx: &VisualCtx<'_>) -> Option<Group> {
    let dv = data_view(ctx)?;
    let cat = dv.categorical.as_ref()?;
    let c = ctx.frame.content;
    if c.width <= 0.0 || c.height <= 0.0 {
        return None;
    }
    let role_col = |role: &str| {
        cat.values.iter().find(|v| {
            dv.meta(v.meta_idx)
                .is_some_and(|m| m.roles.iter().any(|r| r.eq_ignore_ascii_case(role)))
        })
    };
    let indicator = role_col("Indicator").or(cat.values.first())?;
    let goal = role_col("Goal").or_else(|| role_col("TargetValue"));
    let last = indicator.values.iter().rposition(|v| !v.is_blank());
    let value_cell = last.and_then(|i| indicator.values.get(i));
    let goal_cell = last.and_then(|i| goal.and_then(|g| g.values.get(i)));
    let o = ctx.theme.visual(ctx.visual).objects();
    let theme = ctx.theme;
    let as_f64 = |cell: Option<&CellValue>| -> Option<f64> {
        match &cell?.raw {
            Value::Integer(n) => Some(*n as f64),
            Value::Double(d) if d.is_finite() => Some(*d),
            other => other.as_f64().filter(|v| v.is_finite()),
        }
    };
    let (v, gl) = (as_f64(value_cell), as_f64(goal_cell));
    let high_is_good = !o
        .text("status", "direction")
        .unwrap_or_default()
        .to_ascii_lowercase()
        .contains("low");
    let status = match (v, gl) {
        (Some(v), Some(goal)) => {
            let good = if high_is_good { v >= goal } else { v <= goal };
            Some(if good {
                o.color("status", "goodColor")
                    .or_else(|| theme.named_color("good"))
                    .unwrap_or(Color::rgb(0x1A, 0xAB, 0x40))
            } else {
                o.color("status", "badColor")
                    .or_else(|| theme.named_color("bad"))
                    .unwrap_or(Color::rgb(0xD6, 0x45, 0x54))
            })
        }
        _ => None,
    };
    let mut g = Group::new();
    let trend_color = status.unwrap_or_else(|| theme.data_color(0));
    let trend_h = c.height * 0.4;
    let points: Vec<f64> = indicator
        .values
        .iter()
        .map(|cell| as_f64(Some(cell)).unwrap_or(f64::NAN))
        .collect();
    if o.bool("trendline", "show").unwrap_or(true)
        && let Some(d) = trend_area(
            &points,
            Rect::new(c.x, c.bottom() - trend_h, c.width, trend_h),
        )
    {
        let t = o
            .number("trendline", "transparency")
            .unwrap_or(20.0)
            .clamp(0.0, 100.0);
        // A light area so the indicator stays readable over it.
        g.push(PathNode::new(d).fill(Paint::new(trend_color, (1.0 - t / 100.0) * 0.3)));
    }
    let mut value_style = o.text_style("indicator", "callout");
    if let Some(color) = status {
        value_style.color = color;
    }
    let fonts = ctx.fonts;
    let value_text = value_cell.map_or_else(|| BLANK_LABEL.to_owned(), shown);
    while value_style.size_pt > 8.0 && text_width(fonts, &value_text, &value_style) > c.width {
        value_style.size_pt = (value_style.size_pt * 0.9).max(8.0);
    }
    let vm = family_metrics(&value_style);
    let goal_style = o.text_style("goals", "lightLabel");
    let gm = family_metrics(&goal_style);
    let top_area = c.height - trend_h;
    let block = vm.line_height_px(&value_style) + gm.line_height_px(&goal_style);
    let top = c.y + ((top_area - block) / 2.0).max(0.0);
    line_at(
        &mut g,
        &ellipsize(fonts, &value_text, &value_style, c.width),
        &value_style,
        (c.x, c.width),
        top,
        TextAlign::Center,
        c,
    );
    if let Some(goal_cell) = goal_cell {
        let mut text = format!("Goal: {}", shown(goal_cell));
        if let (Some(v), Some(goal)) = (v, gl)
            && goal != 0.0
        {
            let delta = (v - goal) / goal.abs();
            let culture = pbi_locale::Culture::for_dax(dv.culture());
            text.push_str(&format!(
                " ({}{})",
                if delta >= 0.0 { "+" } else { "" },
                super::charts::format::percent_in(delta, 2, culture)
            ));
        }
        line_at(
            &mut g,
            &ellipsize(fonts, &text, &goal_style, c.width),
            &goal_style,
            (c.x, c.width),
            top + vm.line_height_px(&value_style),
            TextAlign::Center,
            c,
        );
    }
    (!g.is_empty()).then_some(g)
}

/// A closed area under `values` (NaN = gap, drawn at the baseline) spanning
/// `r`; `None` with fewer than two finite values.
fn trend_area(values: &[f64], r: Rect) -> Option<PathData> {
    let finite: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
    if finite.len() < 2 || r.is_empty() {
        return None;
    }
    let min = finite
        .iter()
        .copied()
        .fold(f64::INFINITY, f64::min)
        .min(0.0);
    let max = finite.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let span = if max - min > 0.0 { max - min } else { 1.0 };
    let n = values.len();
    let step = r.width / (n - 1).max(1) as f64;
    let mut b = PathBuilder::new();
    b.move_to(r.x, r.bottom());
    for (i, v) in values.iter().enumerate() {
        let y = if v.is_finite() {
            r.bottom() - (v - min) / span * r.height
        } else {
            r.bottom()
        };
        b.line_to(r.x + i as f64 * step, y);
    }
    b.line_to(r.x + (n - 1) as f64 * step, r.bottom()).close();
    Some(b.build())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trend_area_needs_two_points() {
        let r = Rect::new(0.0, 0.0, 100.0, 10.0);
        assert!(trend_area(&[1.0], r).is_none());
        assert!(trend_area(&[f64::NAN, 1.0], r).is_none());
        let d = trend_area(&[1.0, f64::NAN, 3.0], r).unwrap();
        let b = d.bounds().unwrap();
        assert!(r.contains_rect(&b, 1e-6));
    }
}
