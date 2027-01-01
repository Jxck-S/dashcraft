//! Data-label settings (`labels` object) and text helpers shared by the
//! charts: Power BI-style truncation with `…`, vertical centring, rotated
//! text.

use crate::scene::{Color, Group, Paint, Rect, RectNode, TextAnchor, TextNode, Transform};
use crate::text::{FontBook, TextStyle, is_din};
use crate::theme::VisualProps;
use crate::visuals::common::family_metrics;

use super::axis::largest_text;
use super::format::DisplayUnit;

/// The ellipsis Power BI appends to truncated chart text.
pub const DOTS: &str = "…";

/// Advance width of `text`.
pub fn width(fonts: &FontBook, text: &str, style: &TextStyle) -> f64 {
    fonts.text_width(text, style)
}

/// `text` if it fits in `max_width`, else its longest prefix that fits
/// followed by `…` (empty if not even `…` fits).
pub fn tailor(fonts: &FontBook, text: &str, style: &TextStyle, max_width: f64) -> String {
    if !max_width.is_finite() || max_width <= 0.0 {
        return String::new();
    }
    if width(fonts, text, style) <= max_width + 0.01 {
        return text.to_owned();
    }
    let bounds: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    let candidate = |k: usize| -> String {
        let end = bounds.get(k).copied().unwrap_or(text.len());
        format!("{}{DOTS}", text.get(..end).unwrap_or(""))
    };
    let fits = |k: usize| width(fonts, &candidate(k), style) <= max_width + 0.01;
    if !fits(0) {
        return String::new();
    }
    let (mut lo, mut hi) = (0usize, bounds.len().saturating_sub(1));
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        if fits(mid) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    candidate(lo)
}

/// The style category axes measure their labels in: the service reserves
/// (and cuts at) the width the label would have in bold.
pub fn measuring_style(style: &TextStyle) -> TextStyle {
    TextStyle {
        weight: style.weight.max(700),
        ..style.clone()
    }
}

/// From the middle of a data label to its baseline.
pub const LABEL_DROP_EM: f64 = 0.35;

/// Ascent and descent of `style` in whole pixels, as browsers lay out
/// `line-height: normal`. DIN's are those of the web font of the service, whose lines are lower
/// than those of Selawik, which draws it.
fn line_metrics(style: &TextStyle) -> (f64, f64) {
    let (ascent, descent) = if is_din(&style.family) {
        (0.8, 0.035)
    } else {
        let family = family_metrics(style);
        (family.ascent, family.descent)
    };
    let px = style.size_px();
    ((px * ascent).round(), (px * descent).round())
}

/// Height of a text line.
pub fn line_height(style: &TextStyle) -> f64 {
    let (ascent, descent) = line_metrics(style);
    ascent + descent
}

/// Baseline offset from the top of a text line.
pub fn ascent(style: &TextStyle) -> f64 {
    line_metrics(style).0
}

/// Baseline that vertically centres one line of `style` on `center_y`.
pub fn baseline_centered(style: &TextStyle, center_y: f64) -> f64 {
    center_y - line_height(style) / 2.0 + ascent(style)
}

/// Baseline of an axis label beside its tick at `y`.
pub fn axis_baseline(style: &TextStyle, y: f64) -> f64 {
    y + 0.32 * style.size_px()
}

/// An upright axis title stands this much nearer to the edge than its font size.
const TITLE_SHIFT: f64 = 3.0;

/// From the edge of a chart to the middle of an upright axis title.
pub fn upright_middle(style: &TextStyle) -> f64 {
    style.size_px() - TITLE_SHIFT + line_height(style) / 2.0 - ascent(style)
}

/// A text line centred on `(cx, cy)` and rotated by `degrees` (clockwise;
/// `-90` reads bottom-to-top) about that point.
pub fn rotated_text(text: &str, style: &TextStyle, cx: f64, cy: f64, degrees: f64) -> Group {
    let mut g = Group::new().with_transform(Transform::rotate_about(degrees, cx, cy));
    g.push(
        TextNode::new(cx, baseline_centered(style, cy), text, style.clone())
            .anchor(TextAnchor::Middle),
    );
    g
}

/// A text line rotated by `degrees` about its anchor point `(x, y)`, where
/// `(x, y)` is the end of the text (`anchor` End) on its vertical centre
/// line: used for slanted category labels hanging below an axis.
pub fn slanted_text(text: &str, style: &TextStyle, x: f64, y: f64, degrees: f64) -> Group {
    let mut g = Group::new().with_transform(Transform::rotate_about(degrees, x, y));
    g.push(
        TextNode::new(x, baseline_centered(style, y), text, style.clone()).anchor(TextAnchor::End),
    );
    g
}

/// Pie/donut detail label contents (`labels.labelStyle`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LabelParts {
    pub category: bool,
    pub value: bool,
    pub percent: bool,
}

impl LabelParts {
    /// Parses Power BI's `labelStyle`; a style it does not know shows the category.
    pub fn parse(text: Option<&str>) -> Self {
        let style = text.unwrap_or("Data value, percent of total");
        let (category, value, percent) = match style.to_ascii_lowercase().as_str() {
            "data" => (false, true, false),
            "both" => (true, true, false),
            "percent of total" => (false, false, true),
            "category, percent of total" => (true, false, true),
            "data value, percent of total" => (false, true, true),
            "category, data value, percent of total" => (true, true, true),
            // Power BI itself shows only the category for names such as `Data value`.
            _ => (true, false, false),
        };
        Self {
            category,
            value,
            percent,
        }
    }
}

/// `labels` object settings.
#[derive(Debug, Clone, PartialEq)]
pub struct DataLabels {
    pub show: bool,
    pub style: TextStyle,
    /// Display unit; `None` is `Auto`.
    pub unit: Option<DisplayUnit>,
    /// Decimals; `None` is `Auto`.
    pub precision: Option<usize>,
    /// `labelPosition`, lower case (`outside`, `insideend`, …; empty when
    /// unset).
    pub position: String,
    /// Pie/donut label contents.
    pub parts: LabelParts,
    /// Decimals of percentages (`percentageLabelPrecision`); without it at
    /// most two, and no zeros at the end.
    pub percent_decimals: Option<usize>,
    /// The visual or its theme sets the label color (`color` /
    /// `labelColor`): labels inside bars keep it instead of the automatic
    /// contrasting color.
    pub explicit_color: bool,
    /// Distance between a line's point and its label (`minimumOffset`).
    pub offset: f64,
    /// Color and opacity of the box behind each label.
    pub background: Option<(Color, f64)>,
}

/// Padding of a label's background that other labels keep off.
pub const BOX_PAD: f64 = 8.0;
/// Padding of the background as drawn.
const BOX_SPARE: f64 = 4.0;
/// Default opacity of the background.
const BOX_OPACITY: f64 = 0.1;
/// The same in a combo.
const COMBO_BOX_OPACITY: f64 = 0.7;

impl DataLabels {
    /// Whether the labels of clustered bars go after the bar.
    pub fn after_bar(&self) -> bool {
        self.show && !self.position.starts_with("inside")
    }

    /// The same labels in a chart whose shorter side is `side`, no larger than its other texts.
    pub fn in_chart(mut self, side: f64) -> Self {
        self.style.size_pt = self.style.size_pt.min(largest_text(side));
        self
    }

    /// Reads `labels` (`default_show` when `labels.show` is unset). The
    /// text uses the `smallLightLabel` class (9pt `#605E5C`).
    pub fn read(props: &VisualProps<'_>, default_show: bool) -> Self {
        Self::read_from(props, "labels", "smallLightLabel", default_show, false)
    }

    /// Reads the labels of a funnel, on by default and in the `lightLabel`
    /// class (10pt).
    pub fn read_funnel(props: &VisualProps<'_>) -> Self {
        Self::read_from(props, "labels", "lightLabel", true, false)
    }

    /// Reads the labels of a combo chart, which have a box behind them
    /// unless `enableBackground` turns it off.
    pub fn read_combo(props: &VisualProps<'_>) -> Self {
        Self::read_from(props, "labels", "smallLightLabel", false, true)
    }

    /// Reads the `totals` above (or after) stacked bars.
    pub fn read_totals(props: &VisualProps<'_>, combo: bool) -> Self {
        Self::read_from(props, "totals", "smallLightLabel", false, combo)
    }

    /// Reads the label settings of `object`.
    fn read_from(
        props: &VisualProps<'_>,
        object: &str,
        class: &str,
        default_show: bool,
        combo: bool,
    ) -> Self {
        let o = props.objects();
        let mut style = o.text_style(object, class);
        let label_color = o.color(object, "labelColor");
        if let Some(c) = label_color {
            style.color = c;
        }
        let explicit_color = label_color.is_some() || o.color(object, "color").is_some();
        let enabled = o.bool(object, "enableBackground");
        let precision = o
            .number(object, "labelPrecision")
            .filter(|p| *p >= 0.0)
            .map(|p| p.min(10.0) as usize);
        Self {
            show: o.bool(object, "show").unwrap_or(default_show)
                && o.bool(object, "showSeries") != Some(false)
                && o.bool(object, "enableValueDataLabel") != Some(false),
            style,
            unit: DisplayUnit::from_setting(o.number(object, "labelDisplayUnits")),
            precision,
            position: o
                .text(object, "labelPosition")
                .unwrap_or_default()
                .to_ascii_lowercase(),
            parts: LabelParts::parse(o.text(object, "labelStyle").as_deref()),
            percent_decimals: o
                .number(object, "percentageLabelPrecision")
                .filter(|p| *p >= 0.0)
                .map(|p| p.min(10.0) as usize),
            explicit_color,
            offset: o
                .number(object, "minimumOffset")
                .filter(|v| (0.0..=100.0).contains(v))
                .unwrap_or(8.0),
            background: enabled.unwrap_or(combo).then(|| {
                let own = match enabled {
                    Some(_) => Color::BLACK,
                    None => Color::WHITE,
                };
                let usual = if combo {
                    COMBO_BOX_OPACITY
                } else {
                    BOX_OPACITY
                };
                let transparency = o.number(object, "backgroundTransparency");
                (
                    o.color(object, "backgroundColor").unwrap_or(own),
                    transparency.map_or(usual, |t| 1.0 - t.clamp(0.0, 100.0) / 100.0),
                )
            }),
        }
    }

    /// Width of a label whose text is `text` wide, with its box if any.
    pub fn box_width(&self, text: f64) -> f64 {
        text + if self.background.is_some() {
            2.0 * BOX_PAD
        } else {
            0.0
        }
    }

    /// Width that a label whose text is `text` wide keeps free of other labels.
    pub fn own_width(&self, text: f64) -> f64 {
        text + self.background.map_or(0.0, |_| 2.0 * BOX_SPARE)
    }

    /// Height of a label's box, or `plain` for a label without one.
    pub fn box_height(&self, plain: f64) -> f64 {
        if self.background.is_some() {
            self.style.size_px() * 1.05 + 5.9
        } else {
            plain
        }
    }

    /// Room that a label above the highest column needs.
    pub fn room_above(&self) -> f64 {
        self.offset + self.box_height(line_height(&self.style))
    }

    /// Draws the box of a label whose text is `text` wide, if it has one.
    pub fn draw_box(&self, g: &mut Group, (cx, cy): (f64, f64), text: f64) {
        if let Some((color, opacity)) = self.background {
            let (w, h) = (self.box_width(text), self.box_height(0.0));
            g.push(
                RectNode::new(Rect::new(cx - w / 2.0, cy - h / 2.0, w, h))
                    .radius(4.0)
                    .fill(Paint::new(color, opacity)),
            );
        }
    }

    /// Draws one label centred on `(cx, cy)`, on its box when it has one.
    pub fn draw(
        &self,
        g: &mut Group,
        fonts: &FontBook,
        (cx, cy): (f64, f64),
        text: String,
        style: TextStyle,
    ) {
        self.draw_box(g, (cx, cy), width(fonts, &text, &style));
        g.text(
            cx,
            cy + LABEL_DROP_EM * style.size_px(),
            text,
            style,
            TextAnchor::Middle,
        );
    }
}

/// `true` if the service writes white on `bg`: on all but light colours.
pub fn prefers_white_text(bg: Color) -> bool {
    let l = 0.299 * f64::from(bg.r) + 0.587 * f64::from(bg.g) + 0.114 * f64::from(bg.b);
    l < 186.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_parts() {
        let p = LabelParts::parse(Some("Data value, percent of total"));
        assert!(p.value && p.percent && !p.category);
        assert!(LabelParts::parse(Some("All detail labels")).category);
        let c = LabelParts::parse(Some("Category"));
        assert!(c.category && !c.value && !c.percent);
        let unknown = LabelParts::parse(Some("???"));
        assert!(unknown.category && !unknown.value);
    }

    #[test]
    fn tailoring() {
        let fonts = FontBook::shared();
        let style = TextStyle::default().with_size_pt(9.0);
        let full = "100 (25.04%)";
        let w = width(fonts, full, &style);
        assert_eq!(tailor(fonts, full, &style, w + 1.0), full);
        let cut = tailor(fonts, full, &style, w - 5.0);
        assert!(cut.ends_with(DOTS) && cut.len() < full.len() + 3, "{cut}");
        assert!(width(fonts, &cut, &style) <= w - 5.0 + 0.01);
        assert_eq!(tailor(fonts, full, &style, 1.0), "");
        assert_eq!(tailor(fonts, full, &style, f64::NAN), "");
    }
}
