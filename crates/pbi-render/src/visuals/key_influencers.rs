// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! The key influencers visual (`keyDriversVisual`). Power BI computes it
//! with its own statistical models, which DashCraft does not reproduce, so
//! the visual is drawn as a frame laid out like Desktop's: the "Key
//! influencers" / "Top segments" tabs (both grey, the saved one underlined),
//! the question naming the target and the goal in a dropdown box, and the
//! grey analysis panel. The panel lists the analysed fields (Analyze, Explain
//! by, Expand by, Target) and its white card says the result is computed by
//! Power BI. No influencer, segment or number is ever shown.
//!
//! What it reads: the `Target`, `ExplainBy` and `Details` projections and
//! `objects.keyDrivers`: `selectedAnalysis` (`topProfiles`: the Top segments
//! tab), `numericTargetSelectedKind` (1: Decrease, else Increase),
//! `selectedNumericAnalysis` (`Categorical`) and `targetValue` (the class of
//! a categorical target). The target counts as categorical when
//! `selectedNumericAnalysis` is `Categorical` or a `targetValue` is saved
//! (the model's column type is not available to the renderer).
//!
//! Layout in pixels inside the content box: tabs at 20 (14.5 px text, the
//! active one underlined 2 px at 34), the question at 64 (13 px, a dropdown
//! at least 150 px wide), a #F3F3F3 panel from 92; in it the field lines
//! (13 px, from 19) and a white card from 54.6 % of the width, 11 px from
//! the panel's top and 12 px from its bottom.

use pbi_model::Visual;

use crate::scene::{Clip, Color, Group, Paint, Rect, RectNode, Stroke, TextAnchor, Transform};
use crate::text::{PX_PER_PT, TextStyle};

use super::VisualCtx;
use super::common::{ellipsize, text_node, text_width, wrap};
use super::decomp::{central, polyline};

const PANEL: Color = Color::rgb(0xF3, 0xF3, 0xF3);
const INK: Color = Color::rgb(0x25, 0x24, 0x23);
const SOFT_INK: Color = Color::rgb(0x60, 0x5E, 0x5C);
const MUTED: Color = Color::rgb(0x8A, 0x88, 0x86);
const FAINT: Color = Color::rgb(0xC8, 0xC6, 0xC4);
const DROPDOWN_BORDER: Color = Color::rgb(0xC8, 0xC6, 0xC4);
const SHADOW: Color = Color::rgb(0xD0, 0xD0, 0xD0);
const WHITE: Color = Color::rgb(0xFF, 0xFF, 0xFF);

/// Top of the grey panel under the tabs and the question.
const PANEL_TOP: f64 = 92.0;
/// Longest field label or class shown, in characters.
const MAX_LABEL: usize = 120;

/// The note in the card.
pub const NOTE: &str = "Computed by Power BI. DashCraft does not reproduce this analysis.";
/// The smaller line under the note.
pub const HINT: &str = "Open the report in Power BI Desktop to see the influencers and segments.";

/// What the visual analyses, as saved.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Spec {
    /// The analysed field's label (empty: none bound).
    pub target: String,
    pub explain_by: Vec<String>,
    pub details: Vec<String>,
    pub goal: Goal,
    /// The Top segments tab is the saved one.
    pub top_segments: bool,
}

/// What the analysis looks for.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Goal {
    #[default]
    Increase,
    Decrease,
    /// A categorical target's class (`None`: not saved, the first value).
    Class(Option<String>),
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_owned()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn labels(visual: &Visual, role: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in visual.projections_for(role) {
        let l = clip(p.label(), MAX_LABEL);
        if !l.is_empty() && !out.contains(&l) {
            out.push(l);
        }
    }
    out
}

impl Spec {
    /// The spec of `ctx`'s visual.
    pub fn of(ctx: &VisualCtx<'_>) -> Spec {
        let o = ctx.theme.visual(ctx.visual).objects();
        let option = |prop: &str| {
            o.text("keyDrivers", prop)
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
        };
        let class = option("targetValue");
        let categorical = class.is_some()
            || option("selectedNumericAnalysis")
                .is_some_and(|s| s.eq_ignore_ascii_case("Categorical"));
        let decrease = o
            .number("keyDrivers", "numericTargetSelectedKind")
            .is_some_and(|k| (k - 1.0).abs() < 1e-9)
            || option("numericTargetSelectedKind").as_deref() == Some("1");
        let goal = if categorical {
            Goal::Class(class.map(|c| clip(&c, 60)))
        } else if decrease {
            Goal::Decrease
        } else {
            Goal::Increase
        };
        Spec {
            target: labels(ctx.visual, "Target")
                .into_iter()
                .next()
                .unwrap_or_default(),
            explain_by: labels(ctx.visual, "ExplainBy"),
            details: labels(ctx.visual, "Details"),
            goal,
            top_segments: option("selectedAnalysis")
                .is_some_and(|s| s.eq_ignore_ascii_case("topProfiles")),
        }
    }

    /// The question line, without the goal.
    pub fn question(&self) -> String {
        let class = matches!(self.goal, Goal::Class(_));
        let q = match (self.top_segments, class) {
            (true, true) => "Segments where {target} is most often",
            (true, false) => "Segments where {target} tends to",
            (false, true) => "What drives {target} to be",
            (false, false) => "What drives {target} to",
        };
        let target = if self.target.is_empty() {
            "…"
        } else {
            self.target.as_str()
        };
        q.replace("{target}", target)
    }

    /// The goal in the dropdown box.
    pub fn goal_text(&self) -> String {
        match &self.goal {
            Goal::Increase => "Increase".to_owned(),
            Goal::Decrease => "Decrease".to_owned(),
            Goal::Class(Some(c)) => c.clone(),
            Goal::Class(None) => "…".to_owned(),
        }
    }

    /// The goal in the panel's Target line.
    fn target_line(&self) -> String {
        match &self.goal {
            Goal::Class(None) => "(the first value)".to_owned(),
            _ => self.goal_text(),
        }
    }
}

/// Renders the key influencers frame (see the module docs).
pub fn render(ctx: &VisualCtx<'_>) -> Option<Group> {
    let c = ctx.frame.content;
    if c.width <= 1.0 || c.height <= 1.0 {
        return None;
    }
    let spec = Spec::of(ctx);
    let mut body = Group::new()
        .with_transform(Transform::translate(c.x, c.y))
        .with_clip(Clip::rect(Rect::new(0.0, 0.0, c.width, c.height)));
    draw(&mut body, ctx, &spec, c.width, c.height);
    let mut g = Group::new().with_class("pbi-key-influencers");
    g.push(body);
    Some(g)
}

fn style(ctx: &VisualCtx<'_>, px: f64, color: Color) -> TextStyle {
    TextStyle::new(ctx.theme.text_class("label").family, px / PX_PER_PT, color)
}

fn draw(g: &mut Group, ctx: &VisualCtx<'_>, spec: &Spec, w: f64, h: f64) {
    // the tabs, both grey: nothing is computed; the saved one underlined
    let mut x = 13.0;
    for (i, text) in ["Key influencers", "Top segments"].into_iter().enumerate() {
        let s = style(ctx, 14.5, MUTED);
        let tw = text_width(ctx.fonts, text, &s);
        central(g, x, 20.0, text.to_owned(), &s, TextAnchor::Start);
        if (i == 1) == spec.top_segments {
            g.rect(Rect::new(x, 34.0, tw, 2.0), Some(Paint::solid(FAINT)), None);
        }
        x += tw + 16.0;
        if x > w {
            break;
        }
    }

    // the question, with the goal in a dropdown box
    let qy = 64.0;
    let qs = style(ctx, 13.0, INK);
    let goal = spec.goal_text();
    let gw = (text_width(ctx.fonts, &goal, &qs) + 34.0).max(150.0);
    let q = ellipsize(ctx.fonts, &spec.question(), &qs, (w - gw - 30.0).max(10.0));
    let qw = text_width(ctx.fonts, &q, &qs);
    central(g, 13.0, qy, q, &qs, TextAnchor::Start);
    let gx = 13.0 + qw + 8.0;
    if gx + 30.0 < w {
        let bw = gw.min(w - gx - 2.0);
        g.push(
            RectNode::new(Rect::new(gx + 0.5, qy - 12.0, bw - 1.0, 24.0))
                .fill(Paint::solid(WHITE))
                .stroke(Stroke::new(DROPDOWN_BORDER, 1.0)),
        );
        let text = ellipsize(ctx.fonts, &goal, &qs, (bw - 30.0).max(0.0));
        central(g, gx + 5.0, qy, text, &qs, TextAnchor::Start);
        let (cx, r) = (gx + bw - 12.0, 3.0);
        polyline(
            g,
            &[
                (cx - r * 1.6, qy - r * 0.6),
                (cx, qy + r * 0.9),
                (cx + r * 1.6, qy - r * 0.6),
            ],
            Stroke::new(INK, 1.0),
        );
    }

    // the grey panel
    let ph = (h - PANEL_TOP).max(0.0);
    if ph < 20.0 {
        return;
    }
    let mut panel = Group::new()
        .with_class("pbi-key-influencers-panel")
        .with_transform(Transform::translate(0.0, PANEL_TOP))
        .with_clip(Clip::rect(Rect::new(0.0, 0.0, w, ph)));
    panel.rect(Rect::new(0.0, 0.0, w, ph), Some(Paint::solid(PANEL)), None);
    placeholder(&mut panel, ctx, spec, w, ph);
    g.push(panel);
}

/// The white card on the right of the panel: `(x, y, w, h)`.
fn card(g: &mut Group, w: f64, h: f64) -> Option<Rect> {
    let x = (w * 0.546).round();
    let r = Rect::new(x, 11.0, w - x - 16.0, h - 23.0);
    if r.width < 60.0 || r.height < 30.0 {
        return None;
    }
    g.rect(
        Rect::new(r.x + 1.0, r.y + 1.0, r.width, r.height),
        Some(Paint::solid(SHADOW)),
        None,
    );
    g.rect(r, Some(Paint::solid(WHITE)), None);
    Some(r)
}

/// The analysed fields on the left of the panel, the note in the card.
fn placeholder(g: &mut Group, ctx: &VisualCtx<'_>, spec: &Spec, w: f64, h: f64) {
    let pad = 12.0;
    let right = card(g, w, h);
    let lw = right.map_or(w, |r| r.x) - 30.0;
    let head = style(ctx, 13.0, SOFT_INK).with_weight(600);
    let value = style(ctx, 13.0, MUTED);
    let mut y = 19.0;
    let mut line = |g: &mut Group, title: &str, text: &str| {
        if y > h - pad {
            return;
        }
        let s = ellipsize(ctx.fonts, title, &head, lw);
        g.push(text_node(13.0, y, s, &head, TextAnchor::Start, None));
        y += 18.0;
        if y > h - pad {
            return;
        }
        let s = ellipsize(ctx.fonts, text, &value, lw);
        g.push(text_node(13.0, y, s, &value, TextAnchor::Start, None));
        y += 26.0;
    };
    let none = "(none)";
    line(
        g,
        "Analyze",
        if spec.target.is_empty() {
            none
        } else {
            &spec.target
        },
    );
    let explain = if spec.explain_by.is_empty() {
        none.to_owned()
    } else {
        spec.explain_by.join(", ")
    };
    line(g, "Explain by", &explain);
    if !spec.details.is_empty() {
        line(g, "Expand by", &spec.details.join(", "));
    }
    line(g, "Target", &spec.target_line());

    // the note, centred in the card (or the panel when there is no room for one)
    let r = right.unwrap_or(Rect::new(0.0, 0.0, w, h));
    let rx = r.x + r.width / 2.0;
    let rw = (r.width - 24.0).max(1.0);
    let f = style(ctx, 13.0, SOFT_INK).with_weight(600);
    let lines = wrap(ctx.fonts, NOTE, &f, rw, Some(4));
    let f2 = style(ctx, 11.0, MUTED);
    let more = wrap(ctx.fonts, HINT, &f2, rw, Some(4));
    let total = lines.len() as f64 * 18.0 + more.len() as f64 * 15.0 + 8.0;
    let mut y = r.y + ((r.height - total) / 2.0).max(8.0) + 9.0;
    for l in lines {
        g.push(text_node(rx, y, l, &f, TextAnchor::Middle, None));
        y += 18.0;
    }
    y += 8.0;
    for l in more {
        if y > r.y + r.height - 6.0 {
            break;
        }
        g.push(text_node(rx, y, l, &f2, TextAnchor::Middle, None));
        y += 15.0;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use pbi_model::{Projection, Visual};
    use serde_json::json;

    use super::*;
    use crate::layout::{VisualFrame, VisualHeader};
    use crate::query::InteractionState;
    use crate::scene::{Insets, Node};
    use crate::text::FontBook;
    use crate::theme::ThemeResolver;

    fn proj(role: &str, name: &str) -> Projection {
        Projection {
            role: role.to_owned(),
            query_ref: format!("T.{name}"),
            display_name: Some(name.to_owned()),
            ..Projection::default()
        }
    }

    fn visual(options: &[(&str, &str)], details: bool) -> Visual {
        let mut props = serde_json::Map::new();
        for (k, v) in options {
            props.insert((*k).to_owned(), json!({"expr": {"Literal": {"Value": v}}}));
        }
        let mut projections = vec![
            proj("Target", "Score"),
            proj("ExplainBy", "Region"),
            proj("ExplainBy", "Age"),
        ];
        if details {
            projections.push(proj("Details", "Customer"));
        }
        Visual {
            name: "ki".into(),
            visual_type: "keyDriversVisual".into(),
            projections,
            objects: json!({"keyDrivers": [{"properties": props}]}),
            ..Visual::default()
        }
    }

    fn frame(w: f64, h: f64) -> VisualFrame {
        let r = Rect::new(0.0, 0.0, w, h);
        VisualFrame {
            name: "ki".into(),
            visual_type: "keyDriversVisual".into(),
            is_group: false,
            parent_group: None,
            z: 0.0,
            tab_order: None,
            outer: r,
            inner: r,
            content: r,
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

    fn texts(g: &Group, out: &mut Vec<String>) {
        for c in &g.children {
            match c {
                Node::Text(t) => out.push(t.text.clone()),
                Node::Group(child) => texts(child, out),
                _ => {}
            }
        }
    }

    fn run(v: &Visual, w: f64, h: f64) -> (Option<Group>, Vec<String>) {
        let f = frame(w, h);
        let theme = ThemeResolver::default();
        let state = InteractionState::new();
        let ctx = VisualCtx {
            frame: &f,
            visual: v,
            theme: &theme,
            fonts: FontBook::shared(),
            data: None,
            state: &state,
            nav: &crate::visuals::navigator::EMPTY,
        };
        let g = render(&ctx);
        let mut out = Vec::new();
        if let Some(g) = &g {
            texts(g, &mut out);
        }
        (g, out)
    }

    #[test]
    fn frame_names_the_fields_and_says_power_bi_computes_it() {
        let (_, t) = run(&visual(&[], true), 900.0, 500.0);
        for want in ["Key influencers", "Top segments", "Increase", "Score"] {
            assert!(t.iter().any(|x| x == want), "{want} in {t:?}");
        }
        assert!(
            t.iter().any(|x| x.starts_with("What drives Score to")),
            "{t:?}"
        );
        assert!(t.iter().any(|x| x == "Region, Age"), "{t:?}");
        assert!(t.iter().any(|x| x == "Customer"), "{t:?}");
        assert!(
            t.iter().any(|x| x.contains("Computed by Power BI")),
            "{t:?}"
        );
        // never a number: nothing is estimated
        assert!(
            !t.iter().any(|x| x.chars().any(|c| c.is_ascii_digit())),
            "{t:?}"
        );
    }

    #[test]
    fn goal_and_analysis_follow_the_saved_options() {
        let (_, t) = run(&visual(&[("targetValue", "'Yes'")], false), 900.0, 500.0);
        assert!(t.iter().any(|x| x == "What drives Score to be"), "{t:?}");
        assert!(t.iter().any(|x| x == "Yes"), "{t:?}");
        assert!(!t.iter().any(|x| x == "Expand by"), "{t:?}");
        let (_, t) = run(
            &visual(&[("numericTargetSelectedKind", "1L")], false),
            900.0,
            500.0,
        );
        assert!(t.iter().any(|x| x == "Decrease"), "{t:?}");
        let (_, t) = run(
            &visual(&[("selectedAnalysis", "'topProfiles'")], false),
            900.0,
            500.0,
        );
        assert!(
            t.iter().any(|x| x == "Segments where Score tends to"),
            "{t:?}"
        );
        let (_, t) = run(
            &visual(
                &[
                    ("selectedAnalysis", "'topProfiles'"),
                    ("selectedNumericAnalysis", "'Categorical'"),
                ],
                false,
            ),
            900.0,
            500.0,
        );
        assert!(
            t.iter().any(|x| x == "Segments where Score is most often"),
            "{t:?}"
        );
        assert!(t.iter().any(|x| x == "(the first value)"), "{t:?}");
    }

    #[test]
    fn hostile_sizes_render_without_panicking() {
        for (w, h) in [(900.0, 500.0), (40.0, 30.0), (3.0, 3.0), (2000.0, 60.0)] {
            let (g, _) = run(&visual(&[], true), w, h);
            assert!(g.is_some(), "{w}x{h}");
        }
        let (g, _) = run(&visual(&[], true), 1.0, 1.0);
        assert!(g.is_none());
        let empty = Visual {
            visual_type: "keyDriversVisual".into(),
            ..Visual::default()
        };
        let (_, t) = run(&empty, 900.0, 500.0);
        assert!(t.iter().any(|x| x == "(none)"), "{t:?}");
    }
}
