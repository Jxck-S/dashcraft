//! The small drawings of a slicer: arrows, checkboxes, radio buttons and
//! the icons of its date controls, traced from the service renders.

use crate::scene::{Color, Group, Paint, PathBuilder, PathData, PathNode, Rect, RectNode, Stroke};

/// Chevron half width / half height.
pub(super) const CHEVRON_HALF_W: f64 = 6.0;
const CHEVRON_HALF_H: f64 = 3.0;
/// Border of an unchecked checkbox or radio button.
const CHECK_BORDER: Color = Color::rgb(0x75, 0x75, 0x75);
/// Diameter of the info icon.
pub(super) const INFO_SIZE: f64 = 8.0;

/// A thin `›` centred at `(cx, cy)`; `‹` when `left`.
pub(super) fn strip_arrow(cx: f64, cy: f64, left: bool, color: Color) -> PathNode {
    let (w, h) = (if left { -4.5 } else { 4.5 }, 9.0);
    let mut p = PathBuilder::new();
    p.move_to(cx - w, cy - h)
        .line_to(cx + w, cy)
        .line_to(cx - w, cy + h);
    PathNode::new(p.build()).stroke(Stroke::new(color, 1.0))
}

/// The arrow of a button slicer that pages: `∧` to the previous tiles, `∨` to
/// the next ones.
pub(super) fn pager_arrow(cx: f64, cy: f64, up: bool, color: Color) -> PathNode {
    let tip = if up { -3.75 } else { 3.75 };
    let mut p = PathBuilder::new();
    p.move_to(cx - 7.5, cy - tip)
        .line_to(cx, cy + tip)
        .line_to(cx + 7.5, cy - tip);
    PathNode::new(p.build()).stroke(Stroke::new(color, 1.0))
}

/// The expand (`›`) or collapse (`∨`) arrow of a tree row.
pub(super) fn tree_arrow(cx: f64, cy: f64, open: bool, color: Color) -> PathNode {
    let mut p = PathBuilder::new();
    if open {
        p.move_to(cx - 5.0, cy - 2.75)
            .line_to(cx, cy + 2.75)
            .line_to(cx + 5.0, cy - 2.75);
    } else {
        p.move_to(cx - 2.75, cy - 5.0)
            .line_to(cx + 2.75, cy)
            .line_to(cx - 2.75, cy + 5.0);
    }
    PathNode::new(p.build()).stroke(Stroke::new(color, 1.0))
}

/// The dropdown chevron centred at `(cx, cy)` (`∨`, or `∧` when open).
pub(super) fn chevron(cx: f64, cy: f64, open: bool, color: Color) -> PathNode {
    let (w, h) = (
        CHEVRON_HALF_W,
        if open {
            -CHEVRON_HALF_H
        } else {
            CHEVRON_HALF_H
        },
    );
    let mut p = PathBuilder::new();
    p.move_to(cx - w, cy - h)
        .line_to(cx, cy + h)
        .line_to(cx + w, cy - h);
    PathNode::new(p.build()).stroke(Stroke::new(color, 1.0))
}

/// A circle around `(cx, cy)`.
pub(super) fn circle(cx: f64, cy: f64, r: f64) -> PathData {
    let mut p = PathBuilder::new();
    p.move_to(cx + r, cy)
        .arc_to(r, r, 0.0, true, true, cx - r, cy)
        .arc_to(r, r, 0.0, true, true, cx + r, cy)
        .close();
    p.build()
}

/// A checkbox of `size` with its top-left at `(x, y)`.
pub(super) fn checkbox(x: f64, y: f64, size: f64, checked: bool, color: Color) -> Group {
    let mut g = Group::new().with_class("pbi-checkbox");
    let r = Rect::new(x + 0.5, y + 0.5, size - 1.0, size - 1.0);
    let (fill, border) = if checked {
        (color, color)
    } else {
        (Color::WHITE, CHECK_BORDER)
    };
    g.push(
        RectNode::new(r)
            .fill(Paint::solid(fill))
            .stroke(Stroke::new(border, 1.0)),
    );
    if checked {
        let at = |px: f64, py: f64| (x + px * size / 12.0, y + py * size / 12.0);
        let (a, b, c) = (at(2.5, 6.0), at(5.0, 8.5), at(9.5, 3.5));
        let mut p = PathBuilder::new();
        p.move_to(a.0, a.1).line_to(b.0, b.1).line_to(c.0, c.1);
        g.push(PathNode::new(p.build()).stroke(Stroke::new(Color::WHITE, 1.5)));
    }
    g
}

/// A radio button of `size` with its top-left at `(x, y)`.
pub(super) fn radio(x: f64, y: f64, size: f64, checked: bool, color: Color) -> Group {
    let mut g = Group::new().with_class("pbi-radio");
    let (cx, cy, r) = (x + size / 2.0, y + size / 2.0, size * 5.0 / 12.0);
    let border = if checked { color } else { CHECK_BORDER };
    g.push(
        PathNode::new(circle(cx, cy, r - 0.3))
            .fill(Paint::solid(Color::WHITE))
            .stroke(Stroke::new(border, 0.6)),
    );
    if checked {
        g.push(PathNode::new(circle(cx, cy, r * 0.6)).fill(Paint::solid(color)));
    }
    g
}

/// The funnel Power BI shows instead of a range slicer that is too low for
/// its boxes.
pub(super) fn filter_icon(cx: f64, cy: f64) -> Group {
    let (x, y) = (cx - 6.4, cy - 5.7);
    let outline = PathBuilder::new()
        .move_to(x + 0.4, y + 0.4)
        .line_to(x + 12.4, y + 0.4)
        .line_to(x + 12.4, y + 1.0)
        .line_to(x + 7.6, y + 5.8)
        .line_to(x + 7.6, y + 10.9)
        .line_to(x + 5.1, y + 10.9)
        .line_to(x + 5.1, y + 5.8)
        .line_to(x + 0.4, y + 1.0)
        .close()
        .build();
    let mut g = Group::new().with_class("pbi-slicer-small");
    g.push(PathNode::new(outline).stroke(Stroke::new(Color::rgb(0x33, 0x33, 0x33), 0.8)));
    g
}

/// The calendar at the end of a date box, centred at `(cx, cy)`.
pub(super) fn calendar_icon(cx: f64, cy: f64, color: Color) -> Group {
    let mut g = Group::new().with_class("pbi-calendar");
    let stroke = Stroke::new(color, 0.8);
    g.push(
        RectNode::new(Rect::new(cx - 4.2, cy - 4.2, 8.4, 8.4))
            .radius(1.4)
            .stroke(stroke.clone()),
    );
    g.line(cx - 4.2, cy - 1.8, cx + 4.2, cy - 1.8, stroke);
    for (dx, dy) in [(-2.0, 0.3), (0.0, 0.3), (2.0, 0.3), (-2.0, 2.2), (0.0, 2.2)] {
        g.rect(
            Rect::new(cx + dx - 0.5, cy + dy - 0.5, 1.0, 1.0),
            Some(Paint::solid(color)),
            None,
        );
    }
    g
}

/// The info icon after the days of a relative date picker.
pub(super) fn info_icon(g: &mut Group, cx: f64, cy: f64, color: Color) {
    let ink = Stroke::new(color, 0.5).with_opacity(0.8);
    let circle = Rect::new(cx, cy, 0.0, 0.0).inset_uniform(-(INFO_SIZE - 0.5) / 2.0);
    g.push(
        RectNode::new(circle)
            .radius(INFO_SIZE / 2.0)
            .stroke(ink.clone()),
    );
    g.line(cx, cy - 0.5, cx, cy + 2.0, ink.clone());
    g.line(cx, cy - 2.0, cx, cy - 1.3, ink);
}

/// The button of a date picker without a relative period: a calendar.
pub(super) fn period_icon(cx: f64, cy: f64, scale: f64, color: Color) -> Group {
    let mut g = Group::new().with_class("pbi-calendar");
    let stroke = Stroke::new(color, 1.25 * scale);
    let half = 6.9 * scale;
    g.push(
        RectNode::new(Rect::new(cx - half, cy - half, 2.0 * half, 2.0 * half))
            .radius(2.2 * scale)
            .stroke(stroke.clone()),
    );
    let line = cy - 3.1 * scale;
    g.line(cx - half, line, cx + half, line, stroke);
    for (dx, dy) in [(-3.1, 0.6), (0.0, 0.6), (3.1, 0.6), (-3.1, 3.4), (0.0, 3.4)] {
        let size = 1.7 * scale;
        let (x, y) = (cx + dx * scale, cy + dy * scale);
        g.push(
            RectNode::new(Rect::new(x - size / 2.0, y - size / 2.0, size, size))
                .radius(size / 2.0)
                .fill(Paint::solid(color)),
        );
    }
    g
}

/// The button of a date picker with a relative period: a calendar with
/// arrows. `(x, y)` is the top-left of its 24px square.
pub(super) fn relative_icon(x: f64, y: f64) -> Group {
    let mut g = Group::new().with_class("pbi-relative-date");
    let stroke = Stroke::new(Color::rgb(0x60, 0x5E, 0x5C), 1.0);
    let mut path = |points: &dyn Fn(&mut PathBuilder)| {
        let mut p = PathBuilder::new();
        points(&mut p);
        g.push(PathNode::new(p.build()).stroke(stroke.clone()));
    };
    path(&|p| {
        p.move_to(x + 19.0, y + 11.3)
            .line_to(x + 19.0, y + 7.2)
            .arc_to(2.2, 2.2, 0.0, false, false, x + 16.8, y + 5.0)
            .line_to(x + 7.2, y + 5.0)
            .arc_to(2.2, 2.2, 0.0, false, false, x + 5.0, y + 7.2)
            .line_to(x + 5.0, y + 16.8)
            .arc_to(2.2, 2.2, 0.0, false, false, x + 7.2, y + 19.0)
            .line_to(x + 9.8, y + 19.0);
    });
    path(&|p| {
        p.move_to(x + 5.0, y + 9.0).line_to(x + 14.5, y + 9.0);
    });
    path(&|p| {
        p.move_to(x + 10.8, y + 17.7)
            .arc_to(3.4, 3.4, 0.0, false, true, x + 12.8, y + 12.5)
            .line_to(x + 18.0, y + 12.5);
    });
    path(&|p| {
        p.move_to(x + 15.6, y + 10.2)
            .line_to(x + 17.9, y + 12.5)
            .line_to(x + 15.6, y + 14.8);
    });
    path(&|p| {
        p.move_to(x + 19.6, y + 13.6)
            .arc_to(3.4, 3.4, 0.0, false, true, x + 17.4, y + 18.7)
            .line_to(x + 12.5, y + 18.7);
    });
    path(&|p| {
        p.move_to(x + 14.7, y + 16.5)
            .line_to(x + 12.5, y + 18.7)
            .line_to(x + 14.7, y + 21.0);
    });
    g
}
