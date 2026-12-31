//! Slicers that show their values as tiles: the button slicer
//! (`advancedSlicerVisual`) and the horizontal list (`general.orientation`).
//!
//! # Button slicer
//!
//! - A grid of `layout.columnCount` (3) columns and `layout.rowCount`
//!   (as many as needed) rows that fills the content, `layout.cellPadding`
//!   apart; `layout.style = 'Table'` draws them edge to edge with grid
//!   lines. `layout.autoGrid` off keeps the places without a value empty.
//!   `layout.orientation = 1` puts them below each other.
//! - `fillCustom`, `outline` and `value` have an entry per state
//!   (`selector.id` `default` and `selection:selected`); a tile without own
//!   colors is white, and filled with the text color when selected.
//! - Rows that do not fit scroll with a scrollbar, or page with arrows
//!   above and below them when `overFlow.overFlowStyle` is `0`.
//!
//! # Horizontal list
//!
//! As many tiles as fit, at least as wide as the widest label, in columns
//! filled from top to bottom. An arrow on each side that has more tiles
//! pages through them.
//!
//! The arrows are hit regions [`PREVIOUS_TILES_INDEX`] and
//! [`NEXT_TILES_INDEX`].

use crate::scene::{
    Clip, Color, Group, HitId, Paint, PathNode, Rect, RectNode, Stroke, TextAnchor,
};
use crate::text::TextStyle;
use crate::theme::PropLookup;

use super::super::VisualCtx;
use super::super::table::grid::{ellipsize, line_metrics, text_line};
use super::icons::{pager_arrow, strip_arrow};
use super::{
    BOX_TEXT_INSET, NEXT_TILES_INDEX, PREVIOUS_TILES_INDEX, SCROLLBAR, SCROLLBAR_COLOR, Slicer,
    THUMB_MIN, TILE_GAP, clamp_scroll,
};

/// Space around a tile's text, and with own padding a side that is not set.
const BUTTON_INSET: f64 = 13.0;
const BUTTON_OWN_INSET: f64 = 5.0;
/// Width the tiles give up for the scrollbar.
const BUTTON_SCROLL_ROOM: f64 = 13.0;
/// Columns without `layout.columnCount`.
const BUTTON_COLUMNS: usize = 3;
/// Height of the band with a paging arrow.
const BUTTON_PAGER: f64 = 20.0;
/// Outline of a tile and the lines of a table without own colors.
const TABLE_LINES: Color = Color::rgb(0xB3, 0xB0, 0xAD);
/// Space left and right of a horizontal list, for its arrows.
const STRIP_LEFT: f64 = 21.0;
const STRIP_RIGHT: f64 = 18.8;
/// Centre of an arrow from the tiles.
const STRIP_ARROW: f64 = 13.2;
const STRIP_MARGIN_Y: f64 = 2.0;
/// Horizontal and vertical gap between the tiles of a horizontal list.
const STRIP_GAPS: (f64, f64) = (2.0, 4.0);
const STRIP_TILE_WIDTH: f64 = 43.0;
/// Least room beside and above plus below the text of a tile.
const STRIP_TILE_ROOM: (f64, f64) = (22.0, 23.1);
const STRIP_SELECTED: Color = Color::rgb(0x33, 0x33, 0x33);

/// Corner radius of a tile. `rectangleRoundedCurve` is a percentage of the
/// tile's shorter side.
#[derive(Debug, Clone, Copy)]
enum Rounding {
    Px(f64),
    Share(f64),
}

impl Rounding {
    fn on(self, tile: Rect) -> f64 {
        match self {
            Self::Px(px) => px,
            Self::Share(share) => share * tile.width.min(tile.height),
        }
    }
}

/// Formatting of a button slicer.
#[derive(Debug, Clone)]
pub(super) struct Buttons {
    /// Tiles below each other.
    upright: bool,
    /// Tiles that do not fit scroll; otherwise they page.
    scrolls: bool,
    /// The grid has no more places than values.
    fits: bool,
    align: TextAnchor,
    /// Top, right, bottom and left.
    padding: [f64; 4],
    gap: f64,
    table: bool,
    columns: Option<usize>,
    rows: Option<usize>,
    /// Grid lines of a table.
    lines: Option<Color>,
    rounded: Rounding,
    plain: ButtonLook,
    selected: ButtonLook,
}

/// A tile in one state.
#[derive(Debug, Clone)]
struct ButtonLook {
    fill: Option<Paint>,
    outline: Option<Paint>,
    text: TextStyle,
}

/// Places of the tiles of a button slicer.
#[derive(Debug, Clone, Copy)]
struct ButtonGrid {
    /// The tiles with their scrollbar or arrows.
    whole: Rect,
    area: Rect,
    cols: usize,
    /// Rows that show, and rows that hold all values.
    rows: usize,
    needed: usize,
    gap: f64,
    /// Width of the first line of a table.
    edge: f64,
    width: f64,
    height: f64,
    /// Distance between two rows.
    step: f64,
    max_scroll: f64,
    offset: f64,
}

/// Places of the tiles of a horizontal list.
#[derive(Debug, Clone, Copy)]
struct StripGrid {
    area: Rect,
    cols: usize,
    rows: usize,
    width: f64,
    height: f64,
    /// Distance between two columns.
    step: f64,
    max_scroll: f64,
    /// First column that shows.
    first: usize,
}

/// Where tiles are and how they scroll ([`Slicer::tile_area`]).
#[derive(Debug, Clone, Copy)]
pub(super) struct TileArea {
    pub(super) area: Rect,
    /// Distance between two rows (columns of a horizontal list).
    pub(super) step: f64,
    /// Length of all tiles in the scroll direction.
    pub(super) extent: f64,
    /// How far an arrow scrolls.
    pub(super) page: f64,
    pub(super) max_scroll: f64,
}

impl Slicer {
    /// Draws the tiles of a button slicer or a horizontal list.
    pub(super) fn draw_tiles(
        &self,
        ctx: &VisualCtx<'_>,
        g: &mut Group,
        control_top: f64,
        scroll: f64,
    ) {
        match &self.buttons {
            Some(buttons) => self.draw_buttons(ctx, g, control_top, (buttons, scroll)),
            None => self.draw_strip(ctx, g, control_top, scroll),
        }
    }

    /// Places of the tiles of a horizontal list (`None` without values or
    /// room).
    fn strip_grid(&self, ctx: &VisualCtx<'_>, control_top: f64, scroll: f64) -> Option<StripGrid> {
        let c = self.content;
        let area = Rect::new(
            c.x + STRIP_LEFT,
            control_top + STRIP_MARGIN_Y,
            (c.width - STRIP_LEFT - STRIP_RIGHT).max(0.0),
            (c.bottom() - control_top - 2.0 * STRIP_MARGIN_Y).max(0.0),
        );
        let n = self.items.len();
        if n == 0 || area.width <= 1.0 || area.height <= 1.0 {
            return None;
        }
        let line = line_metrics(&self.items_style).0;
        let widest = self
            .items
            .iter()
            .map(|i| ctx.fonts.text_width(&i.label, &self.items_style))
            .fold(0.0, f64::max);
        let least = (widest + STRIP_TILE_ROOM.0).max(STRIP_TILE_WIDTH);
        let (gap_x, gap_y) = STRIP_GAPS;
        let fit = |room: f64, tile: f64, gap: f64| ((room + gap) / (tile + gap)).floor().max(1.0);
        let square = (n as f64).sqrt().ceil() as usize;
        let rows = (fit(area.height, line + STRIP_TILE_ROOM.1, gap_y) as usize).min(square);
        let needed = n.div_ceil(rows);
        let cols = (fit(area.width, least, gap_x) as usize).min(needed);
        let width = (area.width - gap_x * (cols as f64 - 1.0)) / cols as f64;
        let height = (area.height - gap_y * (rows as f64 - 1.0)) / rows as f64;
        let step = width + gap_x;
        let max_scroll = (needed - cols) as f64 * step;
        Some(StripGrid {
            area,
            cols,
            rows,
            width,
            height,
            step,
            max_scroll,
            first: (clamp_scroll(scroll, max_scroll) / step).round() as usize,
        })
    }

    /// The tiles of a horizontal list: columns filled from top to bottom,
    /// with an arrow on a side that has more of them.
    fn draw_strip(&self, ctx: &VisualCtx<'_>, g: &mut Group, control_top: f64, scroll: f64) {
        let Some(grid) = self.strip_grid(ctx, control_top, scroll) else {
            return;
        };
        let area = grid.area;
        let (line, ascent) = line_metrics(&self.items_style);
        let border = self.items_style.color;
        let shown = self
            .items
            .iter()
            .skip(grid.first * grid.rows)
            .take(grid.cols * grid.rows);
        for (k, item) in shown.enumerate() {
            let rect = Rect::new(
                area.x + (k / grid.rows) as f64 * grid.step,
                area.y + (k % grid.rows) as f64 * (grid.height + STRIP_GAPS.1),
                grid.width,
                grid.height,
            );
            let (fill, color) = if item.checked {
                (STRIP_SELECTED, Color::WHITE)
            } else {
                (self.items_bg.unwrap_or(Color::WHITE), border)
            };
            let mut tile = Group::new().with_id(HitId::slicer_item(&self.visual, item.index));
            tile.push(
                RectNode::new(rect.inset_uniform(0.5))
                    .fill(Paint::solid(fill))
                    .stroke(Stroke::new(border, 1.0)),
            );
            let room = (rect.width - BOX_TEXT_INSET).max(0.0);
            let text = ellipsize(ctx.fonts, &item.label, &self.items_style, room);
            if !text.is_empty() {
                tile.push(text_line(
                    rect.x + rect.width / 2.0,
                    rect.y + (rect.height - line) / 2.0 + ascent - 0.75,
                    text,
                    &self.items_style.clone().with_color(color),
                    TextAnchor::Middle,
                ));
            }
            g.push(tile);
        }
        let more = (self.items.len()).div_ceil(grid.rows) > grid.first + grid.cols;
        let c = self.content;
        for (shown, left, x) in [
            (grid.first > 0, true, area.x - STRIP_ARROW),
            (more, false, area.right() + STRIP_ARROW),
        ] {
            if !shown {
                continue;
            }
            let side = if left {
                Rect::new(c.x, area.y, STRIP_LEFT, area.height)
            } else {
                Rect::new(area.right(), area.y, STRIP_RIGHT, area.height)
            };
            let y = area.y + area.height / 2.0;
            g.push(self.pager(left, side, strip_arrow(x, y, left, border)));
        }
    }

    /// An arrow that shows the previous or the next tiles when clicked
    /// anywhere in `area`.
    fn pager(&self, previous: bool, area: Rect, arrow: PathNode) -> Group {
        let index = if previous {
            PREVIOUS_TILES_INDEX
        } else {
            NEXT_TILES_INDEX
        };
        let mut g = Group::new().with_id(HitId::slicer_item(&self.visual, index));
        g.push(RectNode::new(area).fill(Paint::new(Color::WHITE, 0.0)));
        g.push(arrow);
        g
    }

    /// Where the tiles are and how far they scroll (`None` without values or
    /// room).
    pub(super) fn tile_area(
        &self,
        ctx: &VisualCtx<'_>,
        control_top: f64,
        scroll: f64,
    ) -> Option<TileArea> {
        match &self.buttons {
            Some(buttons) => {
                let grid = self.button_grid(control_top, buttons, scroll)?;
                Some(TileArea {
                    area: grid.area,
                    step: grid.step,
                    extent: grid.needed as f64 * grid.step - grid.gap,
                    page: grid.rows as f64 * grid.step,
                    max_scroll: grid.max_scroll,
                })
            }
            None => {
                let grid = self.strip_grid(ctx, control_top, scroll)?;
                Some(TileArea {
                    area: grid.area,
                    step: grid.step,
                    extent: grid.area.width + grid.max_scroll,
                    page: grid.cols as f64 * grid.step,
                    max_scroll: grid.max_scroll,
                })
            }
        }
    }

    /// Places of the tiles of a button slicer (`None` without values or
    /// room).
    fn button_grid(&self, control_top: f64, buttons: &Buttons, scroll: f64) -> Option<ButtonGrid> {
        let c = self.content;
        let whole = Rect::new(
            c.x,
            control_top,
            c.width,
            (c.bottom() - control_top).max(0.0),
        );
        let n = self.items.len();
        if n == 0 || whole.width <= 1.0 || whole.height <= 1.0 {
            return None;
        }
        let gap = buttons.gap;
        let cols = if buttons.upright && !buttons.table {
            1
        } else {
            let cols = buttons.columns.unwrap_or(BUTTON_COLUMNS);
            if buttons.fits { cols.min(n) } else { cols }
        }
        .max(1);
        let needed = n.div_ceil(cols);
        let rows = match buttons.rows {
            Some(rows) if buttons.fits => rows.min(needed),
            rows => rows.unwrap_or(needed),
        }
        .max(1);
        let overflows = needed > rows;
        let mut area = whole;
        if overflows && buttons.scrolls {
            area.width = (area.width - BUTTON_SCROLL_ROOM).max(1.0);
        } else if overflows && !buttons.upright {
            area.y += BUTTON_PAGER;
            area.height -= 2.0 * BUTTON_PAGER;
        }
        let edge = if buttons.table && buttons.lines.is_some() {
            1.0
        } else {
            0.0
        };
        let width = ((area.width - edge - gap * (cols as f64 - 1.0)) / cols as f64).floor();
        let filled = (area.height - edge - gap * (rows as f64 - 1.0)) / rows as f64;
        let height = if buttons.table {
            filled.round().max(1.0)
        } else {
            filled.floor()
        };
        if height < 1.0 {
            return None;
        }
        let step = height + gap;
        let max_scroll = needed.saturating_sub(rows) as f64 * step;
        let mut offset = clamp_scroll(scroll, max_scroll);
        if !buttons.scrolls {
            offset = (offset / step).round() * step;
        }
        Some(ButtonGrid {
            whole,
            area,
            cols,
            rows,
            needed,
            gap,
            edge,
            width,
            height,
            step,
            max_scroll,
            offset,
        })
    }

    /// The scrollbar or the paging arrows of tiles that do not all fit.
    fn draw_overflow(&self, g: &mut Group, buttons: &Buttons, grid: &ButtonGrid) {
        if grid.max_scroll <= 0.0 {
            return;
        }
        let whole = grid.whole;
        if buttons.scrolls {
            let length = (whole.height * grid.rows as f64 * grid.step
                / (grid.needed as f64 * grid.step - grid.gap))
                .max(THUMB_MIN)
                .min(whole.height);
            let y = whole.y + (whole.height - length) * grid.offset / grid.max_scroll;
            g.push(
                RectNode::new(Rect::new(whole.right() - SCROLLBAR, y, SCROLLBAR, length))
                    .fill(Paint::solid(SCROLLBAR_COLOR)),
            );
        } else if !buttons.upright {
            let bottom = whole.bottom() - BUTTON_PAGER;
            for (shown, y, previous) in [
                (grid.offset > 0.0, whole.y, true),
                (grid.offset < grid.max_scroll, bottom, false),
            ] {
                if shown {
                    let strip = Rect::new(whole.x, y, whole.width, BUTTON_PAGER);
                    let (x, y) = strip.center();
                    let arrow = pager_arrow(x, y, previous, buttons.plain.text.color);
                    g.push(self.pager(previous, strip, arrow));
                }
            }
        }
    }

    /// The tiles of a button slicer.
    fn draw_buttons(
        &self,
        ctx: &VisualCtx<'_>,
        g: &mut Group,
        control_top: f64,
        (buttons, scroll): (&Buttons, f64),
    ) {
        let Some(grid) = self.button_grid(control_top, buttons, scroll) else {
            return;
        };
        let ButtonGrid {
            area,
            cols,
            rows,
            gap,
            edge,
            width,
            height,
            step,
            offset,
            ..
        } = grid;
        let [top, right, bottom, left] = buttons.padding;
        let mut tiles = Group::new().with_clip(Clip::rect(area));
        for (k, item) in self.items.iter().enumerate() {
            let rect = Rect::new(
                area.x + edge + (k % cols) as f64 * (width + gap),
                area.y + edge + (k / cols) as f64 * step - offset,
                (width - edge).max(0.0),
                (height - edge).max(0.0),
            );
            if rect.bottom() <= area.y || rect.y >= area.bottom() {
                continue;
            }
            let look = if item.checked {
                &buttons.selected
            } else {
                &buttons.plain
            };
            let radius = buttons.rounded.on(rect);
            let corner = radius * (1.0 - std::f64::consts::FRAC_1_SQRT_2);
            let (left, right) = (left + corner, right + corner);
            let mut tile = Group::new().with_id(HitId::slicer_item(&self.visual, item.index));
            let mut shape = RectNode::new(match look.outline {
                Some(_) => rect.inset_uniform(0.5),
                None => rect,
            })
            .radius(radius)
            .fill(look.fill.unwrap_or(Paint::new(Color::WHITE, 0.0)));
            if let Some(outline) = look.outline {
                let mut stroke = Stroke::new(outline.color, 1.0);
                stroke.opacity = outline.opacity;
                shape = shape.stroke(stroke);
            }
            tile.push(shape);
            let (line, ascent) = line_metrics(&look.text);
            let (x, room) = match buttons.align {
                TextAnchor::Start => (rect.x + left, rect.width - left - right),
                TextAnchor::Middle => (rect.x + rect.width / 2.0, rect.width - BOX_TEXT_INSET),
                TextAnchor::End => (rect.right() - right, rect.width - left - right),
            };
            let text = ellipsize(ctx.fonts, &item.label, &look.text, room.max(0.0));
            let inside = Rect::new(
                rect.x,
                rect.y + top,
                rect.width,
                (rect.height - top - bottom).max(0.0),
            );
            if !text.is_empty() && inside.height > 0.0 {
                let mut words = Group::new().with_clip(Clip::rect(inside));
                words.push(text_line(
                    x,
                    (inside.y + (inside.height - line).max(0.0) / 2.0 + ascent).round(),
                    text,
                    &look.text,
                    buttons.align,
                ));
                tile.push(words);
            }
            tiles.push(tile);
        }
        if let (true, Some(color)) = (buttons.table, buttons.lines) {
            let (w, h) = (cols as f64 * width + 1.0, rows as f64 * height + 1.0);
            for col in 0..=cols {
                let x = area.x + col as f64 * width;
                tiles.push(RectNode::new(Rect::new(x, area.y, 1.0, h)).fill(Paint::solid(color)));
            }
            for row in 0..=rows + usize::from(offset % step > 0.0) {
                let y = area.y + row as f64 * height - offset % step;
                tiles.push(RectNode::new(Rect::new(area.x, y, w, 1.0)).fill(Paint::solid(color)));
            }
        }
        g.push(tiles);
        self.draw_overflow(g, buttons, &grid);
    }
}

impl Buttons {
    /// The settings of a button slicer (`layout`, `value`, `fillCustom`,
    /// `outline`, `padding`, `overFlow`).
    pub(super) fn read(o: &PropLookup<'_>) -> Self {
        let items = o.text_style("value", "title");
        let clear = |object: &str, prop: &str| o.number(object, prop) == Some(100.0);
        let none = |prop: &str| o.number("layout", prop) == Some(0.0);
        let customized = o.bool("layout", "customizeLines") == Some(true);
        let hidden = customized
            && (none("gridlineWidth")
                || none("lineWidth")
                || clear("layout", "gridlineTransparency")
                || clear("layout", "lineTransparency"));
        let paint = |object: &str, prop: &str, state: &str| {
            let color = o.state_color(object, prop, state)?;
            let clear = o.state_number(object, "transparency", state).unwrap_or(0.0);
            Some(Paint::new(color, 1.0 - (clear / 100.0).clamp(0.0, 1.0)))
        };
        let table = (o.text("layout", "style")).is_some_and(|s| s.eq_ignore_ascii_case("table"));
        let look = |state: &str, fill: Color, color: Color| {
            let filled = o.bool("fillCustom", "show") != Some(false);
            let lined = o.bool("outline", "show") != Some(false)
                && o.state_bool("outline", "show", state) != Some(false);
            let mut text = items.clone();
            text.color = o.state_color("value", "fontColor", state).unwrap_or(color);
            if let Some(bold) = o.state_bool("value", "bold", state) {
                text.weight = if bold { 700 } else { 400 };
            }
            if let Some(size) = o.state_number("value", "fontSize", state) {
                text.size_pt = size;
            }
            let outline = paint("outline", "lineColor", state);
            let own_line = outline.or((!table).then_some(Paint::solid(TABLE_LINES)));
            ButtonLook {
                fill: filled
                    .then(|| paint("fillCustom", "fillColor", state).unwrap_or(Paint::solid(fill))),
                outline: own_line.filter(|_| lined),
                text,
            }
        };
        let own = o
            .state_text("padding", "paddingSelection", "default")
            .is_some_and(|choice| choice.eq_ignore_ascii_case("custom"));
        let padding = ["topMargin", "rightMargin", "bottomMargin", "leftMargin"].map(|side| {
            if !own {
                return BUTTON_INSET;
            }
            o.state_number("padding", side, "default")
                .filter(|room| room.is_finite())
                .map_or(BUTTON_OWN_INSET, |room| room.clamp(0.0, 200.0))
        });
        let background = o.color("items", "background").unwrap_or(Color::WHITE);
        let round = o
            .text("shapeCustomRectangle", "tileShape")
            .is_some_and(|shape| shape.to_ascii_lowercase().contains("rounded"));
        let align = o
            .state_text("value", "horizontalAlignment", "default")
            .unwrap_or_default();
        Self {
            upright: o.number("layout", "orientation") == Some(1.0),
            scrolls: o.number("overFlow", "overFlowStyle") != Some(0.0),
            fits: o.bool("layout", "autoGrid") != Some(false),
            align: match align.to_ascii_lowercase().as_str() {
                "center" | "middle" => TextAnchor::Middle,
                "right" => TextAnchor::End,
                _ => TextAnchor::Start,
            },
            padding,
            gap: if table {
                0.0
            } else {
                (o.number("layout", "cellPadding"))
                    .filter(|gap| *gap >= 0.0)
                    .map_or(TILE_GAP, |gap| gap.min(200.0))
            },
            table,
            columns: (o.number("layout", "columnCount"))
                .filter(|n| *n >= 1.0)
                .map(|n| n.min(100.0) as usize),
            rounded: (o.number("shapeCustomRectangle", "rectangleRoundedCurve"))
                .filter(|r| *r >= 0.0)
                .map_or(Rounding::Px(if round { 8.0 } else { 0.0 }), |r| {
                    Rounding::Share(r.min(50.0) / 100.0)
                }),
            rows: (o.number("layout", "rowCount"))
                .filter(|n| *n >= 1.0)
                .map(|n| n.min(100.0) as usize),
            lines: (!hidden).then(|| {
                let own = o.color("layout", "gridlineColor").filter(|_| customized);
                own.unwrap_or(TABLE_LINES)
            }),
            plain: look("default", background, items.color),
            selected: look("selection:selected", items.color, Color::WHITE),
        }
    }
}
