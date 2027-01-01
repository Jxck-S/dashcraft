use crate::scene::{Color, Group, Paint, PathData, PathNode, Stroke, TextAnchor};
use crate::text::FontBook;
use crate::theme::PropLookup;

use super::axis::AxisSettings;
use super::labels::{axis_baseline, baseline_centered, line_height, width};

/// Room for a slider.
const ROOM: f64 = 20.0;
/// Extra room for its labels beside the plot.
const LABEL_ROOM: f64 = 50.0;
/// Gap between a slider and the axis title.
const PAST_TITLE: f64 = 3.6;
/// Radius of a handle.
const HANDLE: f64 = 7.0;
/// Outline of a handle.
const HANDLE_STROKE: f64 = 2.0;
/// Width of the line between the handles.
const RAIL: f64 = 4.0;
/// Gap between a slider and its labels.
const LABEL_GAP: f64 = 11.6;
/// Color of a slider.
const INK: Color = Color::rgb(0x47, 0x47, 0x47);
/// How far a slider reaches outside the area of its chart.
pub const OUTSIDE: f64 = HANDLE + HANDLE_STROKE;
/// How far a title moves outwards beside a slider.
pub const TITLE_SHIFT: f64 = 3.7;

/// The zoom slider of an axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zoom {
    labels: bool,
}

impl Zoom {
    /// Reads `zoom`; `None` unless the slider is shown.
    pub fn read(o: &PropLookup<'_>) -> Option<Self> {
        (o.bool("zoom", "show") == Some(true)).then(|| Self {
            labels: o.bool("zoom", "showLabels") == Some(true),
        })
    }

    /// Space the slider takes between the title and the labels of its axis.
    pub fn room(self) -> f64 {
        ROOM + if self.labels { LABEL_ROOM } else { 0.0 }
    }

    /// Space the slider takes under an axis with labels `line` high.
    pub fn room_under(self, line: f64) -> f64 {
        ROOM + if self.labels { line } else { 0.0 }
    }

    /// The slider left of a value axis; `ticks` are the places and texts of its labels.
    pub fn draw_beside(
        self,
        g: &mut Group,
        axis: &AxisSettings,
        left: f64,
        (top, bottom): (f64, f64),
        ticks: impl Iterator<Item = (f64, String)>,
    ) {
        let title = axis.title_room() - self.room();
        let past = self.room() - ROOM;
        let x = left + (title + PAST_TITLE).max(HANDLE + 1.0) + past;
        slider(g, (x, top), (x, bottom));
        if !self.labels {
            return;
        }
        let style = &axis.label_style;
        for (y, text) in ticks {
            let baseline = axis_baseline(style, y);
            g.text(
                x - LABEL_GAP,
                baseline,
                text,
                style.clone(),
                TextAnchor::End,
            );
        }
    }

    /// The slider under a value axis along the bottom, with `ticks` as in
    /// [`draw_beside`](Self::draw_beside).
    pub fn draw_under(
        self,
        g: &mut Group,
        axis: &AxisSettings,
        bottom: f64,
        (left, right): (f64, f64),
        fonts: &FontBook,
        ticks: impl Iterator<Item = (f64, String)>,
    ) {
        let style = &axis.label_style;
        let line = line_height(style);
        let past = self.room_under(line) - ROOM;
        let title = axis.title_room_under() - ROOM - past;
        let y = bottom - (title + PAST_TITLE).max(HANDLE + 1.0) - past;
        slider(g, (left, y), (right, y));
        if !self.labels {
            return;
        }
        let baseline = baseline_centered(style, y + OUTSIDE + line / 2.0);
        let mut last_right = f64::NEG_INFINITY;
        for (x, text) in ticks {
            let half = width(fonts, &text, style) / 2.0;
            if x - half < last_right + 2.0 {
                continue;
            }
            last_right = x + half;
            g.text(x, baseline, text, style.clone(), TextAnchor::Middle);
        }
    }
}

/// Draws a slider between two points.
fn slider(g: &mut Group, from: (f64, f64), to: (f64, f64)) {
    let mut out = Group::new().with_class("pbi-zoom");
    out.line(from.0, from.1, to.0, to.1, Stroke::new(INK, RAIL));
    for (x, y) in [from, to] {
        let handle = PathNode::new(PathData::pie_slice(x, y, HANDLE, 0.0, 0.0, 360.0));
        out.push(
            handle
                .fill(Paint::solid(Color::WHITE))
                .stroke(Stroke::new(INK, HANDLE_STROKE)),
        );
    }
    g.push(out);
}
