//! Chart legends: position, title, circle markers, overflow arrow.
//!
//! Vertical legends (`Left`/`Right`, `…Center` centred vertically) list one
//! item per row under a bold title, and take at most 40% of the width; horizontal
//! legends (`Top`/`Bottom`, `…Center` centred horizontally) put the title
//! and items on one row. Items that do not fit are replaced by a small
//! arrow (the service pages them).

use crate::scene::{
    Color, Group, Paint, PathBuilder, PathData, PathNode, Rect, Stroke, TextAnchor,
};
use crate::text::{FontBook, TextStyle};
use crate::theme::VisualProps;

use super::axis::{SHORT_CHART, SMALL_CHART, SMALL_LABEL_PT};
use super::labels::{baseline_centered, line_height, tailor, width};
use super::scatter::MarkerShape;

/// Diameter of a marker.
const MARKER: f64 = 10.0;
/// Width left for a last item that is cut, at the default font size.
const CUT_LABEL: f64 = 60.0;
/// Default font size in pixels.
const LABEL_PX: f64 = 40.0 / 3.0;

/// Legend placement (`legend.position`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LegendPosition {
    Top,
    Bottom,
    Left,
    Right,
    TopCenter,
    BottomCenter,
    LeftCenter,
    RightCenter,
    TopRight,
    BottomRight,
}

impl LegendPosition {
    /// Parses a `legend.position` value (case-insensitive); unknown → `Top`.
    pub fn parse(text: &str) -> Self {
        match text.trim().to_ascii_lowercase().as_str() {
            "bottom" => Self::Bottom,
            "left" => Self::Left,
            "right" => Self::Right,
            "topcenter" => Self::TopCenter,
            "bottomcenter" => Self::BottomCenter,
            "leftcenter" => Self::LeftCenter,
            "rightcenter" => Self::RightCenter,
            "topright" => Self::TopRight,
            "bottomright" => Self::BottomRight,
            _ => Self::Top,
        }
    }

    pub fn is_vertical(self) -> bool {
        matches!(
            self,
            Self::Left | Self::Right | Self::LeftCenter | Self::RightCenter
        )
    }

    /// Under the plot.
    pub(super) fn is_bottom(self) -> bool {
        matches!(self, Self::Bottom | Self::BottomCenter | Self::BottomRight)
    }

    /// Centred along its side.
    pub(super) fn is_centered(self) -> bool {
        matches!(
            self,
            Self::TopCenter | Self::BottomCenter | Self::LeftCenter | Self::RightCenter
        )
    }
}

/// One legend entry.
#[derive(Debug, Clone, PartialEq)]
pub struct LegendItem {
    pub label: String,
    pub color: Color,
    /// How the marker looks in charts with shapes for points; else a disc.
    pub mark: Option<Mark>,
    /// A line through the marker (`legendMarkerRendering`).
    pub line: Option<LegendLine>,
}

/// The line of a legend item.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LegendLine {
    pub marker: bool,
}

/// The look of a point: a shape, with an outline in the same color if it
/// is `outlined`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mark {
    pub shape: MarkerShape,
    pub opacity: f64,
    pub outlined: bool,
}

/// Width of outlined markers and of the lines through them.
const MARK_OUTLINE: f64 = 2.0;
/// Half the length of the line through a marker.
const LINE_HALF: f64 = 15.4;
/// Extra width of an item whose marker has a line.
const LINE_ROOM: f64 = 20.5;
/// Vertical legends with lines start this much lower.
const LINE_DROP: f64 = 3.7;
/// And have this much more between their rows.
const LINE_PITCH: f64 = 0.8;
/// And this much more side margin.
const LINE_SIDE: f64 = 3.5;

impl LegendItem {
    /// Extra width for the line through the marker.
    fn line_room(&self) -> f64 {
        self.line.map_or(0.0, |_| LINE_ROOM)
    }
}

/// A resolved legend.
#[derive(Debug, Clone, PartialEq)]
pub struct Legend {
    pub position: LegendPosition,
    pub title: Option<String>,
    pub text_style: TextStyle,
    pub title_style: TextStyle,
    pub items: Vec<LegendItem>,
}

/// Where a drawn legend went and what is left for the plot.
#[derive(Debug, Clone, PartialEq)]
pub struct LegendLayout {
    /// The legend box.
    pub rect: Rect,
    /// The remaining plot area.
    pub plot: Rect,
    /// Items drawn (the rest did not fit).
    pub shown: usize,
}

impl Legend {
    /// Reads the `legend` object. `None` when the legend is off or there
    /// is nothing to list. Text uses the `lightLabel` class (10pt
    /// `#605E5C`) with `labelColor`/`fontSize`/`fontFamily`; the title is
    /// the bold variant.
    pub fn read(
        props: &VisualProps<'_>,
        default_show: bool,
        default_title: Option<String>,
        items: Vec<LegendItem>,
        height: f64,
    ) -> Option<Self> {
        let o = props.objects();
        if !o.bool("legend", "show").unwrap_or(default_show)
            || items.is_empty()
            || height < SHORT_CHART
        {
            return None;
        }
        let position = o
            .text("legend", "position")
            .map_or(LegendPosition::Top, |p| LegendPosition::parse(&p));
        let mut text_style = o.text_style("legend", "lightLabel");
        if let Some(c) = o.color("legend", "labelColor") {
            text_style.color = c;
        }
        if height < SMALL_CHART && o.number("legend", "fontSize").is_none() {
            text_style.size_pt = text_style.size_pt.min(SMALL_LABEL_PT);
        }
        let title_style = text_style.clone().bold();
        let title = if o.bool("legend", "showTitle").unwrap_or(true) {
            o.text("legend", "titleText")
                .filter(|t| !t.trim().is_empty())
                .or(default_title)
        } else {
            None
        };
        Some(Self {
            position,
            title,
            text_style,
            title_style,
            items,
        })
    }

    /// The legend of a chart without axes, whose texts don't get smaller
    /// with the chart.
    pub fn read_plain(
        props: &VisualProps<'_>,
        default_show: bool,
        default_title: Option<String>,
        items: Vec<LegendItem>,
        height: f64,
    ) -> Option<Self> {
        let height = if height < SHORT_CHART {
            height
        } else {
            SMALL_CHART
        };
        Self::read(props, default_show, default_title, items, height)
    }

    fn marker_diameter(&self) -> f64 {
        MARKER
    }

    /// Lays out the legend in `area`, draws it into `g` and returns the
    /// layout (`plot` is `area` minus the legend).
    pub fn draw(&self, g: &mut Group, area: Rect, fonts: &FontBook) -> LegendLayout {
        let mut layout = if self.position.is_vertical() {
            self.draw_vertical(g, area, fonts)
        } else {
            self.draw_horizontal(g, area, fonts)
        };
        layout.plot.y = layout.plot.y.round();
        layout
    }

    fn draw_vertical(&self, g: &mut Group, area: Rect, fonts: &FontBook) -> LegendLayout {
        /// Left margin of the markers.
        const MARKER_X: f64 = 1.07;
        /// Markers stand this much under the middle of their text.
        const MARKER_DROP: f64 = 0.52;
        /// Left margin of the names.
        const LABEL_X: f64 = 13.13;
        /// Width of the legend beside its names.
        const SIDES: f64 = 19.5;
        /// Height for the arrow under a list that does not fit.
        const ARROW_ROOM: f64 = 15.0;
        /// The same without a title.
        const PLAIN_ARROW_ROOM: f64 = 22.0;
        /// Extra width of such a list, in font sizes.
        const OVERFLOW_SIDE_EM: f64 = 0.17;
        /// Such a list without a title starts this much lower.
        const OVERFLOW_DROP: f64 = 4.7;
        /// Distance from the bottom edge to the middle of the arrow.
        const ARROW_MIDDLE: f64 = 7.5;
        let dm = self.marker_diameter();
        let size = self.text_style.size_px();
        let lh = line_height(&self.text_style);
        let gap = size * 0.3125;
        let lines = self.items.iter().any(|i| i.line.is_some());
        let of_lines = |v: f64| if lines { v } else { 0.0 };
        let sides = SIDES + of_lines(LINE_ROOM + LINE_SIDE);
        let label_x = LABEL_X + of_lines(LINE_ROOM);
        let pitch = 1.05 * size + 11.4 + of_lines(LINE_PITCH);
        let title_h = self
            .title
            .as_ref()
            .map_or(0.0, |_| line_height(&self.title_style) + gap);
        let title_w = self
            .title
            .as_ref()
            .map_or(0.0, |t| width(fonts, t, &self.title_style));
        let item_w = self
            .items
            .iter()
            .take(500)
            .map(|i| width(fonts, &i.label, &self.text_style))
            .fold(0.0, f64::max);
        let plain = self.title.is_none();
        let arrow_room = if plain { PLAIN_ARROW_ROOM } else { ARROW_ROOM };
        let rows = |h: f64| ((h - title_h + gap) / pitch).floor().max(0.0) as usize;
        let overflow = self.items.len() > rows(area.height);
        let item_w = item_w
            + if overflow {
                OVERFLOW_SIDE_EM * size
            } else {
                0.0
            };
        let w = (title_w.max(item_w) + sides).min(area.width * 0.4).max(0.0);
        let shown = if overflow {
            rows(area.height - arrow_room)
        } else {
            self.items.len()
        };
        let block_h = if overflow {
            area.height
        } else {
            title_h + pitch * shown as f64 - gap
        };
        let x = match self.position {
            LegendPosition::Left | LegendPosition::LeftCenter => area.x,
            _ => area.right() - w,
        };
        let y0 = if self.position.is_centered() {
            area.y + ((area.height - block_h) / 2.0).max(0.0)
        } else {
            area.y
        };
        let drop = if overflow && plain {
            OVERFLOW_DROP
        } else {
            0.0
        };
        let rect = Rect::new(x, y0, w, block_h.min(area.height));
        let mut lg = Group::new().with_class("pbi-legend");
        let max_text = (w - sides).max(0.0) + label_x;
        if let Some(title) = &self.title {
            let t = tailor(fonts, title, &self.title_style, max_text);
            let cy = y0 + line_height(&self.title_style) / 2.0;
            lg.text(
                x,
                baseline_centered(&self.title_style, cy),
                t,
                self.title_style.clone(),
                TextAnchor::Start,
            );
        }
        for (k, item) in self.items.iter().take(shown).enumerate() {
            let cy = y0 + drop + of_lines(LINE_DROP) + title_h + pitch * k as f64 + lh / 2.0;
            push_marker(&mut lg, x + MARKER_X + dm / 2.0, cy + MARKER_DROP, dm, item);
            let label = tailor(fonts, &item.label, &self.text_style, max_text - label_x);
            lg.text(
                x + label_x,
                baseline_centered(&self.text_style, cy),
                label,
                self.text_style.clone(),
                TextAnchor::Start,
            );
        }
        if overflow {
            push_arrow(
                &mut lg,
                x + w / 2.0,
                area.bottom() - ARROW_MIDDLE,
                dm,
                ARROW_COLOR,
                true,
            );
        }
        g.push(lg);
        let plot = match self.position {
            LegendPosition::Left | LegendPosition::LeftCenter => {
                Rect::new(area.x + w, area.y, (area.width - w).max(0.0), area.height)
            }
            _ => Rect::new(area.x, area.y, (area.width - w).max(0.0), area.height),
        };
        LegendLayout { rect, plot, shown }
    }

    fn draw_horizontal(&self, g: &mut Group, area: Rect, fonts: &FontBook) -> LegendLayout {
        /// Gap between the title and the first item.
        const TITLE_GAP: f64 = 7.5;
        let label_start = self.text_style.size_px() * 0.4 + 7.8;
        let item_gap = self.text_style.size_px() * 0.195 + 2.445;
        let dm = self.marker_diameter();
        let row_h = self.text_style.size_px() + 16.0;
        let arrow_w = ARROW_WIDTH;
        let mut pieces: Vec<(f64, Option<&LegendItem>, String)> = Vec::new();
        let mut used = 0.0;
        if let Some(title) = &self.title {
            let t = tailor(fonts, title, &self.title_style, area.width * 0.5);
            let tw = width(fonts, &t, &self.title_style);
            pieces.push((tw, None, t));
            used += tw + TITLE_GAP;
        }
        let mut shown = 0;
        let whole: f64 = self
            .items
            .iter()
            .take(200)
            .map(|i| {
                let mark = label_start + i.line_room();
                mark + width(fonts, &i.label, &self.text_style) + item_gap
            })
            .sum();
        let cut = used + whole - item_gap > area.width;
        for (k, item) in self.items.iter().enumerate() {
            let label = if cut {
                let room = CUT_LABEL + (LABEL_PX - self.text_style.size_px()) * 0.5;
                tailor(fonts, &item.label, &self.text_style, room)
            } else {
                item.label.clone()
            };
            let w = label_start + item.line_room() + width(fonts, &label, &self.text_style);
            let rest_needs_arrow = k + 1 < self.items.len();
            let budget = area.width - if rest_needs_arrow { arrow_w } else { 0.0 };
            if used + w > budget {
                break;
            }
            pieces.push((w, Some(item), label));
            used += w + item_gap;
            shown += 1;
        }
        let overflow = shown < self.items.len();
        let total = used - if pieces.is_empty() { 0.0 } else { item_gap }
            + if overflow { arrow_w } else { 0.0 };
        let x0 = if self.position.is_centered() {
            area.x + ((area.width - total) / 2.0).max(0.0)
        } else if matches!(
            self.position,
            LegendPosition::TopRight | LegendPosition::BottomRight
        ) {
            area.x + (area.width - total - item_gap).max(0.0)
        } else {
            area.x
        };
        let y0 = if self.position.is_bottom() {
            area.bottom() - row_h
        } else {
            area.y
        };
        let cy = y0 + row_h / 2.0;
        let mut lg = Group::new().with_class("pbi-legend");
        let mut x = x0;
        for (w, item, text) in &pieces {
            match item {
                None => {
                    lg.text(
                        x,
                        baseline_centered(&self.title_style, cy).round(),
                        text.clone(),
                        self.title_style.clone(),
                        TextAnchor::Start,
                    );
                    x += w + TITLE_GAP;
                }
                Some(item) => {
                    let cx = x + dm / 2.0 + self.text_style.size_px() * 0.2 - 1.6;
                    push_marker(&mut lg, cx, cy + 0.57, dm, item);
                    lg.text(
                        x + label_start + item.line_room(),
                        baseline_centered(&self.text_style, cy).round(),
                        text.clone(),
                        self.text_style.clone(),
                        TextAnchor::Start,
                    );
                    x += w + item_gap;
                }
            }
        }
        if overflow {
            push_arrow(
                &mut lg,
                area.right() - ARROW_INSET,
                cy,
                dm,
                ARROW_COLOR,
                false,
            );
        }
        g.push(lg);
        let rect = Rect::new(area.x, y0, area.width, row_h.min(area.height));
        let plot_h = (area.height - row_h).max(0.0);
        let plot = if self.position.is_bottom() {
            Rect::new(area.x, area.y, area.width, plot_h)
        } else {
            Rect::new(area.x, area.bottom() - plot_h, area.width, plot_h)
        };
        LegendLayout { rect, plot, shown }
    }
}

/// Draws the marker of an item, with its line.
fn push_marker(g: &mut Group, cx: f64, cy: f64, d: f64, item: &LegendItem) {
    let color = item.color;
    let cx = cx + item.line_room() / 2.0;
    if let Some(line) = item.line {
        let stroke = Stroke::new(color, MARK_OUTLINE).with_round_ends();
        g.line(cx - LINE_HALF, cy, cx + LINE_HALF, cy, stroke);
        if !line.marker {
            return;
        }
    }
    if let Some(mark) = item.mark {
        let node = if mark.outlined {
            PathNode::new(mark.shape.path(cx, cy, d / 2.0)).stroke(Stroke::new(color, MARK_OUTLINE))
        } else {
            PathNode::new(mark.shape.full_path(cx, cy, d / 2.0))
        };
        g.push(node.fill(Paint::new(color, mark.opacity)));
        return;
    }
    g.push(
        PathNode::new(PathData::pie_slice(cx, cy, d / 2.0, 0.0, 0.0, 360.0))
            .fill(Paint::solid(color)),
    );
}

/// A small paging triangle (down for vertical legends, right otherwise).
/// Middle of the arrow from the right side of the chart.
const ARROW_INSET: f64 = 14.5;
/// Width for the arrow after a row that does not fit.
const ARROW_WIDTH: f64 = 33.0;
/// Color of the arrow.
const ARROW_COLOR: Color = Color::rgb(0x33, 0x33, 0x33);

fn push_arrow(g: &mut Group, cx: f64, cy: f64, size: f64, color: Color, down: bool) {
    let h = size / 2.0;
    let mut b = PathBuilder::new();
    if down {
        b.move_to(cx - h, cy - h / 2.0)
            .line_to(cx + h, cy - h / 2.0)
            .line_to(cx, cy + h / 2.0)
            .close();
    } else {
        b.move_to(cx - h / 2.0, cy - h)
            .line_to(cx + h / 2.0, cy)
            .line_to(cx - h / 2.0, cy + h)
            .close();
    }
    g.push(PathNode::new(b.build()).fill(Paint::solid(color)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formatting::{EnumValue, ValueKind, find};
    use std::collections::HashSet;

    #[test]
    fn format_catalog_lists_every_legend_position() {
        let d = find("lineChart", "legend", "position").expect("legend.position");
        let ValueKind::Enum(options) = d.kind else {
            panic!("legend.position is not an enum");
        };
        let parsed: HashSet<LegendPosition> = options
            .iter()
            .map(|o| match o.value {
                EnumValue::Text(t) => LegendPosition::parse(t),
                EnumValue::Number(_) => panic!("numeric legend position"),
            })
            .collect();
        assert_eq!(parsed.len(), options.len(), "two options draw the same");
        assert_eq!(parsed.len(), 8, "the renderer draws 8 positions");
    }
}
