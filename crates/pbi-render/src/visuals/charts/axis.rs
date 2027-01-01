//! Axis settings (`categoryAxis`, `valueAxis`, `y2Axis`) and drawing
//! helpers: tick labels, titles, gridlines, scrollbars.
//!
//! Defaults follow the service renders: axis labels in the
//! `smallLightLabel` class (9pt `#605E5C`), titles in the `title` class,
//! smaller in low charts, dotted `#C8C6C4` value
//! gridlines, no category gridlines.

use crate::scene::{Color, Group, Paint, Rect, RectNode, Stroke};
use crate::text::TextStyle;
use crate::theme::{ThemeResolver, VisualProps};

use super::format::DisplayUnit;
use super::labels::line_height;
use super::scale;
use super::zoom::Zoom;

/// Gridline color when the theme and the visual set none.
pub const GRIDLINE_COLOR: Color = Color::rgb(0xC8, 0xC6, 0xC4);
/// Scrollbar track color.
pub const SCROLL_TRACK: Color = Color::rgb(0xF5, 0xF5, 0xF5);
/// Scrollbar thumb color.
pub const SCROLL_THUMB: Color = Color::rgb(0xC4, 0xC4, 0xC4);
/// Charts with a side shorter than this have texts of at most [`SMALL_LABEL_PT`].
pub const SMALL_CHART: f64 = 240.0;
/// Charts lower than this have no legend and no labels along the bottom.
pub const SHORT_CHART: f64 = 75.0;
/// Size of axis labels in a small chart.
pub const SMALL_LABEL_PT: f64 = 9.0;
/// Charts lower (or narrower) than this have no axis labels.
const LEAST_FOR_LABELS: f64 = 100.0;
/// Charts lower than this have no title under the category axis.
const LEAST_HEIGHT_FOR_TITLE: f64 = 145.0;
/// Charts narrower than this have no title beside the value axis.
const LEAST_WIDTH_FOR_TITLE: f64 = 210.0;
/// `(side, points)`: the largest text of a chart whose shorter side is under `side`.
const LARGEST_TEXTS: [(f64, f64); 4] = [
    (SMALL_CHART, SMALL_LABEL_PT),
    (320.0, 12.0),
    (460.0, 16.0),
    (540.0, 24.0),
];

/// The largest size in points of the labels and axis titles of a chart whose shorter side is `side`.
pub fn largest_text(side: f64) -> f64 {
    let fits = LARGEST_TEXTS.iter().find(|(under, _)| side < *under);
    fits.map_or(f64::INFINITY, |(_, size)| *size)
}

/// Gap between an axis title and the labels.
pub const TITLE_GAP: f64 = 5.0;
/// Scrollbar thickness.
pub const SCROLLBAR_SIZE: f64 = 8.0;
/// Part of a category that the scrollbar counts as hidden.
const THUMB_LESS: f64 = 0.11;

/// The axis settings are read for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AxisKind {
    Category,
    Value,
    /// The second value axis: `valueAxis` of a combo and `y2Axis` of a line chart, with its
    /// properties named `secShow`, `secStart` and so on.
    Second,
}

impl AxisKind {
    /// The formatting object of the axis.
    fn object(self, visual_type: &str) -> &'static str {
        match self {
            AxisKind::Category => "categoryAxis",
            AxisKind::Second if !visual_type.ends_with("ComboChart") => "y2Axis",
            AxisKind::Value | AxisKind::Second => "valueAxis",
        }
    }

    /// The name of a property; the second axis of a combo has its own (`secStart` for `start`).
    fn property(self, name: &str) -> String {
        match self {
            AxisKind::Second => {
                let (first, rest) = name.split_at(name.len().min(1));
                format!("sec{}{rest}", first.to_ascii_uppercase())
            }
            _ => name.to_owned(),
        }
    }
}

/// Resolved settings of one axis object.
#[derive(Debug, Clone, PartialEq)]
pub struct AxisSettings {
    pub show: bool,
    pub label_style: TextStyle,
    /// Title text when shown (`showAxisTitle`).
    pub title: Option<String>,
    pub title_style: TextStyle,
    /// Gridline stroke when shown.
    pub gridlines: Option<Stroke>,
    /// The gridlines of a category axis with a continuous scale, which has
    /// them unless they are turned off.
    pub continuous_gridlines: Option<Stroke>,
    /// Whether the axis ends at a round number (`roundRange`).
    pub round_range: bool,
    /// `start` / `end` overrides.
    pub start: Option<f64>,
    pub end: Option<f64>,
    /// `labelDisplayUnits` (`None`: Auto).
    pub unit: Option<DisplayUnit>,
    pub precision: Option<usize>,
    /// `axisType` is `Categorical`.
    pub categorical: bool,
    /// Gap between bands as a fraction of the band (`innerPadding`, %).
    pub inner_padding: f64,
    /// Minimum band width/height (`preferredCategoryWidth`).
    pub min_category: Option<f64>,
    /// Largest share of the visual the labels may take (`maxMarginFactor`).
    pub max_margin: f64,
    /// The axis sets `maxMarginFactor` itself.
    pub own_margin: bool,
    /// The zoom slider of a value axis.
    pub zoom: Option<Zoom>,
}

impl AxisSettings {
    /// Reads the settings of `kind`.
    pub fn read(
        props: &VisualProps<'_>,
        resolver: &ThemeResolver,
        kind: AxisKind,
        default_title: Option<String>,
        side: f64,
    ) -> Self {
        let o = props.objects();
        let object = kind.object(props.visual_type());
        let number = |p: &str| o.number(object, &kind.property(p));
        let flag = |p: &str| o.bool(object, &kind.property(p));
        let string = |p: &str| o.text(object, &kind.property(p));
        let color = |p: &str| o.color(object, &kind.property(p));
        let mut label_style = if kind == AxisKind::Second {
            let mut st = resolver.text_class("smallLightLabel");
            if let Some(f) = string("fontFamily").filter(|f| !f.trim().is_empty()) {
                st.family = f;
            }
            if let Some(size) = number("fontSize").filter(|v| *v > 0.0) {
                st.size_pt = size;
            }
            st
        } else {
            o.text_style(object, "smallLightLabel")
        };
        if let Some(c) = color("labelColor") {
            label_style.color = c;
        }
        label_style.size_pt = label_style.size_pt.min(largest_text(side));
        let title_class = resolver.text_class("title");
        let mut title_style = TextStyle {
            size_pt: title_class.size_pt.min(largest_text(side)),
            ..title_class
        };
        if let Some(c) = color("titleColor") {
            title_style.color = c;
        }
        if let Some(s) = number("titleFontSize").filter(|s| *s > 0.0) {
            title_style.size_pt = s.min(largest_text(side));
        }
        if let Some(f) = string("titleFontFamily").filter(|f| !f.trim().is_empty()) {
            title_style.family = f;
        }
        if flag("titleBold") == Some(true) {
            title_style.weight = 700;
        }
        let titled = flag("showAxisTitle").or_else(|| match kind {
            AxisKind::Second => o.bool("valueAxis", "showAxisTitle"),
            _ => None,
        });
        let title = if titled.unwrap_or(true) {
            string("titleText").or(default_title)
        } else {
            None
        };
        let grid = flag("gridlineShow");
        let grid_stroke = {
            let ink = color("gridlineColor")
                .or_else(|| resolver.named_color("backgroundNeutral"))
                .unwrap_or(GRIDLINE_COLOR);
            let w = number("gridlineThickness")
                .filter(|w| *w > 0.0)
                .unwrap_or(1.0)
                .min(20.0);
            let style = string("gridlineStyle")
                .unwrap_or_else(|| "dotted".to_owned())
                .to_ascii_lowercase();
            let dash = match style.as_str() {
                "solid" => Vec::new(),
                "dashed" => vec![4.0 * w, 3.0 * w],
                _ => vec![0.0, 5.0 * w],
            };
            Stroke::new(ink, w).with_dash(dash)
        };
        let shown = grid
            .unwrap_or(kind == AxisKind::Value || props.visual_type() == "scatterChart")
            && (kind == AxisKind::Category || flag("show") != Some(false));
        let gridlines = shown.then(|| grid_stroke.clone());
        let pct = |p: &str, default: f64| {
            number(p)
                .filter(|v| v.is_finite())
                .map_or(default, |v| (v / 100.0).clamp(0.0, 0.9))
        };
        Self {
            show: match object {
                "y2Axis" => o.bool(object, "show"),
                _ => flag("show"),
            }
            .unwrap_or(true),
            label_style,
            title,
            title_style,
            gridlines,
            continuous_gridlines: (grid != Some(false)).then_some(grid_stroke),
            round_range: flag("roundRange").unwrap_or(true),
            start: number("start"),
            end: number("end"),
            unit: DisplayUnit::from_setting(number("labelDisplayUnits")),
            precision: number("labelPrecision")
                .filter(|p| *p >= 0.0)
                .map(|p| p.min(10.0) as usize),
            categorical: string("axisType").is_some_and(|t| t.eq_ignore_ascii_case("categorical")),
            inner_padding: pct(
                "innerPadding",
                if props.visual_type() == "ribbonChart" {
                    scale::RIBBON_PADDING
                } else {
                    scale::INNER_PADDING
                },
            ),
            min_category: number("preferredCategoryWidth")
                .filter(|v| *v >= scale::LEAST_CATEGORY)
                .map(|v| v.min(500.0)),
            max_margin: pct("maxMarginFactor", 0.25).max(0.05),
            own_margin: number("maxMarginFactor").is_some(),
            zoom: Zoom::read(&o).filter(|_| {
                kind == AxisKind::Value
                    || (kind == AxisKind::Category && props.visual_type() == "scatterChart")
            }),
        }
    }

    /// The axis along the bottom of a visual of `height`, without the title
    /// or the labels a low visual leaves out.
    pub fn along_bottom(mut self, height: f64) -> Self {
        self.show &= height >= LEAST_FOR_LABELS;
        self.title = self.title.filter(|_| height >= LEAST_HEIGHT_FOR_TITLE);
        self
    }

    /// The axis on the side of a visual of `width`, without the title or the
    /// labels a narrow visual leaves out.
    pub fn along_side(mut self, width: f64) -> Self {
        self.show &= width >= LEAST_FOR_LABELS;
        self.title = self.title.filter(|_| width >= LEAST_WIDTH_FOR_TITLE);
        self
    }

    /// Room for the title and the zoom slider beside the labels.
    pub fn title_room(&self) -> f64 {
        self.zoom.map_or(0.0, Zoom::room) + self.title_line()
    }

    /// [`title_room`](Self::title_room) for a value axis along the bottom.
    pub fn title_room_under(&self) -> f64 {
        let line = line_height(&self.label_style);
        self.zoom.map_or(0.0, |z| z.room_under(line)) + self.title_line()
    }

    /// Height of the axis title with the gap to the labels; 0 without a title.
    fn title_line(&self) -> f64 {
        if self.title.is_some() {
            line_height(&self.title_style) + TITLE_GAP
        } else {
            0.0
        }
    }

    /// How far a zoom slider moves the title outwards.
    pub fn title_shift(&self) -> f64 {
        self.zoom.map_or(0.0, |_| super::zoom::TITLE_SHIFT)
    }

    /// Space before the first and after the last band of a category axis: none when neither it
    /// nor the value axis `other` is shown.
    pub fn ends(&self, other: &Self) -> f64 {
        if self.show || other.show {
            scale::OUTER_PADDING
        } else {
            0.0
        }
    }

    /// The domain of a value axis with room for `count` ticks: `start`/`end`
    /// where set, else the data's, rounded outwards (`roundRange`).
    pub fn domain(&self, data: (f64, f64), count: usize) -> (f64, f64) {
        let (lo, hi) = if self.round_range && self.start.is_none() && self.end.is_none() {
            scale::nice_domain(data.0, data.1, count)
        } else {
            data
        };
        self.apply_range((lo, hi))
    }

    /// Applies `start`/`end` to a data domain (keeping it non-degenerate).
    pub fn apply_range(&self, (lo, hi): (f64, f64)) -> (f64, f64) {
        let lo2 = self.start.filter(|v| v.is_finite()).unwrap_or(lo);
        let hi2 = self.end.filter(|v| v.is_finite()).unwrap_or(hi);
        if hi2 > lo2 { (lo2, hi2) } else { (lo, hi) }
    }
}

/// The share of `all` categories that a scrollbar shows for the `shown` ones.
pub fn shown_share(shown: usize, all: usize) -> f64 {
    (shown as f64 - THUMB_LESS) / (all as f64 - THUMB_LESS).max(THUMB_LESS)
}

/// A scrollbar: light track along `track` with a thumb at `offset`
/// (fraction of items before the first visible one) sized by `visible`
/// (fraction of items shown).
pub fn scrollbar(g: &mut Group, track: Rect, visible: f64, offset: f64, vertical: bool) {
    if track.is_empty() {
        return;
    }
    let mut sb = Group::new().with_class("pbi-scrollbar");
    sb.push(RectNode::new(track).fill(Paint::solid(SCROLL_TRACK)));
    let visible = if visible.is_finite() {
        visible.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let offset = if offset.is_finite() {
        offset.clamp(0.0, 1.0 - visible)
    } else {
        0.0
    };
    let thumb = if vertical {
        let len = (track.height * visible).max(2.0).min(track.height);
        Rect::new(track.x, track.y + track.height * offset, track.width, len)
    } else {
        let len = (track.width * visible).max(2.0).min(track.width);
        Rect::new(track.x + track.width * offset, track.y, len, track.height)
    };
    sb.push(RectNode::new(thumb).fill(Paint::solid(SCROLL_THUMB)));
    g.push(sb);
}
