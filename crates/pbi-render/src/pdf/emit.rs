//! Scene graph -> PDF 1.7 content-stream emission.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::scene::{
    ArcCenter, Color, Group, ImageFit, ImageNode, LineNode, Node, Paint, PathData, PathNode,
    PathSeg, Rect, RectNode, Scene, Stroke, TextAnchor, TextNode, Transform, format_number,
};
use crate::text::{BundledFace, FontBook};

use super::PdfError;
use super::ttf_subset::{FaceMetrics, face_metrics};

/// Points per CSS pixel (`72 / 96`).
pub const PT_PER_PX: f64 = 0.75;

/// Maximum `Group` nesting depth before refusing a hostile scene.
pub const MAX_GROUP_DEPTH: usize = 64;

/// Maximum SVG arc-to-cubic subdivisions per `ArcTo` segment (`ceil(2π / (π/2))`).
const MAX_ARC_SEGMENTS: usize = 4;

/// Resources referenced by one content stream (page or form XObject).
#[derive(Debug, Default)]
pub(crate) struct StreamResources {
    pub fonts: BTreeSet<BundledFace>,
    pub gstates: BTreeSet<(u16, u16)>,
    pub images: BTreeSet<String>,
    pub forms: BTreeSet<String>,
}

/// Callback interface to allocate shared PDF resources during stream emission.
pub(crate) trait ResourceHost {
    fn font_book(&self) -> &FontBook;
    fn register_font_run(
        &mut self,
        face: BundledFace,
        gids_and_text: &[(u16, Option<&str>)],
    ) -> Result<(String, Vec<u16>), PdfError>;
    fn register_gstate(&mut self, fill_alpha: f64, stroke_alpha: f64) -> String;
    fn register_image(&mut self, href: &str) -> Option<(String, u32, u32)>;
    fn register_form(
        &mut self,
        bbox: [f64; 4],
        bytes: Vec<u8>,
        resources: StreamResources,
    ) -> String;
}

pub(crate) struct StreamEmitter<'a, H: ResourceHost> {
    pub host: &'a mut H,
    pub out: String,
    pub used: StreamResources,
    page_w: f64,
    page_h: f64,
}

impl<'a, H: ResourceHost> StreamEmitter<'a, H> {
    pub fn new(host: &'a mut H, page_w: f64, page_h: f64) -> Self {
        Self {
            host,
            out: String::with_capacity(4096),
            used: StreamResources::default(),
            page_w,
            page_h,
        }
    }

    pub fn emit_page_root(
        &mut self,
        scene: &Scene,
        background: Option<Color>,
    ) -> Result<(), PdfError> {
        let w_pt = fmt_num(self.page_w * PT_PER_PX);
        let h_pt = fmt_num(self.page_h * PT_PER_PX);
        let scale = fmt_num(PT_PER_PX);
        if let Some(bg) = background {
            let _ = writeln!(
                self.out,
                "{} {} {} rg\n0 0 {w_pt} {h_pt} re f",
                fmt_num(f64::from(bg.r) / 255.0),
                fmt_num(f64::from(bg.g) / 255.0),
                fmt_num(f64::from(bg.b) / 255.0)
            );
        }
        // Flip Y from PDF bottom-up points into top-down scene CSS pixels.
        let _ = writeln!(self.out, "{scale} 0 0 -{scale} 0 {h_pt} cm");
        self.emit_group_children(&scene.root, 0)
    }

    fn emit_group_children(&mut self, group: &Group, depth: usize) -> Result<(), PdfError> {
        if depth > MAX_GROUP_DEPTH {
            return Err(PdfError::NestingTooDeep);
        }
        for child in &group.children {
            self.emit_node(child, depth + 1)?;
        }
        Ok(())
    }

    fn emit_node(&mut self, node: &Node, depth: usize) -> Result<(), PdfError> {
        match node {
            Node::Group(g) => self.emit_group(g, depth),
            Node::Rect(r) => {
                self.emit_rect(r);
                Ok(())
            }
            Node::Path(p) => {
                self.emit_path(p);
                Ok(())
            }
            Node::Line(l) => {
                self.emit_line(l);
                Ok(())
            }
            Node::Text(t) => self.emit_text(t),
            Node::Image(i) => {
                self.emit_image(i);
                Ok(())
            }
        }
    }

    fn emit_group(&mut self, g: &Group, depth: usize) -> Result<(), PdfError> {
        if g.children.is_empty() {
            return Ok(());
        }
        if g.opacity <= 0.0 || !g.opacity.is_finite() {
            return Ok(());
        }
        if let Some(clip) = &g.clip
            && clip.rect.is_empty()
        {
            return Ok(());
        }

        let needs_isolated_form = g.opacity < 1.0 - 1e-6;
        let has_state = g.transform.is_some_and(|t| !t.is_identity()) || g.clip.is_some();

        if has_state || needs_isolated_form {
            self.out.push_str("q\n");
        }
        if let Some(t) = g.transform.filter(|t| !t.is_identity())
            && t.is_finite()
        {
            let _ = writeln!(
                self.out,
                "{} {} {} {} {} {} cm",
                fmt_num(t.a),
                fmt_num(t.b),
                fmt_num(t.c),
                fmt_num(t.d),
                fmt_num(t.e),
                fmt_num(t.f),
            );
        }
        if let Some(clip) = &g.clip {
            self.emit_clip_rect(&clip.rect, clip.radius);
        }

        if needs_isolated_form {
            let mut inner = StreamEmitter::new(self.host, self.page_w, self.page_h);
            inner.emit_group_children(g, depth)?;
            let form_bytes = inner.out.into_bytes();
            let form_res = inner.used;
            // Generous bbox in local group coords when no explicit clip bounds children.
            let bbox = match g.clip {
                Some(c) => [c.rect.x, c.rect.y, c.rect.right(), c.rect.bottom()],
                None => [
                    -10_000.0,
                    -10_000.0,
                    self.page_w + 10_000.0,
                    self.page_h + 10_000.0,
                ],
            };
            let form_name = self.host.register_form(bbox, form_bytes, form_res);
            let gs = self.host.register_gstate(g.opacity, g.opacity);
            let _ = self.used.gstates.insert(alpha_key(g.opacity, g.opacity));
            self.used.forms.insert(form_name.clone());
            let _ = writeln!(self.out, "/{gs} gs\n/{form_name} Do");
        } else {
            self.emit_group_children(g, depth)?;
        }

        if has_state || needs_isolated_form {
            self.out.push_str("Q\n");
        }
        Ok(())
    }

    fn emit_clip_rect(&mut self, rect: &Rect, radius: f64) {
        if rect.is_empty() {
            return;
        }
        let r = clamped_radius(rect, radius);
        if r <= 0.0 {
            let _ = writeln!(
                self.out,
                "{} {} {} {} re W n",
                fmt_num(rect.x),
                fmt_num(rect.y),
                fmt_num(rect.width),
                fmt_num(rect.height),
            );
        } else {
            self.trace_rounded_rect(rect, r);
            self.out.push_str("W n\n");
        }
    }

    fn emit_rect(&mut self, r: &RectNode) {
        if r.rect.is_empty() {
            return;
        }
        let Some((fill, stroke)) = visible_paint_and_stroke(r.fill.as_ref(), r.stroke.as_ref())
        else {
            return;
        };
        let needs_q = self.begin_paint_state(fill, stroke);
        let radius = clamped_radius(&r.rect, r.radius);
        if radius <= 0.0 {
            let _ = writeln!(
                self.out,
                "{} {} {} {} re",
                fmt_num(r.rect.x),
                fmt_num(r.rect.y),
                fmt_num(r.rect.width),
                fmt_num(r.rect.height),
            );
        } else {
            self.trace_rounded_rect(&r.rect, radius);
        }
        self.finish_paint(fill.is_some(), stroke.is_some(), needs_q);
    }

    fn trace_rounded_rect(&mut self, rect: &Rect, r: f64) {
        // Quarter-circle cubic Bézier constant: 4 * (sqrt(2) - 1) / 3.
        const K: f64 = 0.552_284_749_830_793_6;
        let k = r * K;
        let (x0, y0, x1, y1) = (rect.x, rect.y, rect.right(), rect.bottom());
        let _ = writeln!(
            self.out,
            "{} {} m\n\
             {} {} l\n\
             {} {} {} {} {} {} c\n\
             {} {} l\n\
             {} {} {} {} {} {} c\n\
             {} {} l\n\
             {} {} {} {} {} {} c\n\
             {} {} l\n\
             {} {} {} {} {} {} c\n\
             h",
            fmt_num(x0 + r),
            fmt_num(y0),
            fmt_num(x1 - r),
            fmt_num(y0),
            fmt_num(x1 - r + k),
            fmt_num(y0),
            fmt_num(x1),
            fmt_num(y0 + r - k),
            fmt_num(x1),
            fmt_num(y0 + r),
            fmt_num(x1),
            fmt_num(y1 - r),
            fmt_num(x1),
            fmt_num(y1 - r + k),
            fmt_num(x1 - r + k),
            fmt_num(y1),
            fmt_num(x1 - r),
            fmt_num(y1),
            fmt_num(x0 + r),
            fmt_num(y1),
            fmt_num(x0 + r - k),
            fmt_num(y1),
            fmt_num(x0),
            fmt_num(y1 - r + k),
            fmt_num(x0),
            fmt_num(y1 - r),
            fmt_num(x0),
            fmt_num(y0 + r),
            fmt_num(x0),
            fmt_num(y0 + r - k),
            fmt_num(x0 + r - k),
            fmt_num(y0),
            fmt_num(x0 + r),
            fmt_num(y0),
        );
    }

    fn emit_path(&mut self, p: &PathNode) {
        if p.d.is_empty() {
            return;
        }
        let Some((fill, stroke)) = visible_paint_and_stroke(p.fill.as_ref(), p.stroke.as_ref())
        else {
            return;
        };
        let mut path_buf = String::new();
        if !trace_path(&p.d, &mut path_buf) {
            return;
        }
        let needs_q = self.begin_paint_state(fill, stroke);
        self.out.push_str(&path_buf);
        self.finish_paint(fill.is_some(), stroke.is_some(), needs_q);
    }

    fn emit_line(&mut self, l: &LineNode) {
        if !l.stroke.is_visible()
            || !l.x1.is_finite()
            || !l.y1.is_finite()
            || !l.x2.is_finite()
            || !l.y2.is_finite()
        {
            return;
        }
        let needs_q = self.begin_paint_state(None, Some(&l.stroke));
        let _ = writeln!(
            self.out,
            "{} {} m\n{} {} l",
            fmt_num(l.x1),
            fmt_num(l.y1),
            fmt_num(l.x2),
            fmt_num(l.y2)
        );
        self.finish_paint(false, true, needs_q);
    }

    fn emit_text(&mut self, t: &TextNode) -> Result<(), PdfError> {
        let px = t.style.size_px();
        if t.text.is_empty() || px <= 0.0 || !t.x.is_finite() || !t.y.is_finite() {
            return Ok(());
        }
        if let Some(clip) = &t.clip
            && clip.is_empty()
        {
            return Ok(());
        }

        let shaped = self.host.font_book().shape_pdf_run(&t.text, &t.style);
        if shaped.glyphs.is_empty() {
            return Ok(());
        }
        // Register each face the shaped glyphs come from (the style's face and
        // any bundled fallback face), in first-use order.
        let mut fonts: Vec<String> = Vec::new();
        let mut glyph_font = vec![0usize; shaped.glyphs.len()];
        let mut widths_1000 = vec![0u16; shaped.glyphs.len()];
        let mut faces: Vec<BundledFace> = Vec::new();
        for g in &shaped.glyphs {
            if !faces.contains(&g.face) {
                faces.push(g.face);
            }
        }
        for face in faces {
            let indices: Vec<usize> = (0..shaped.glyphs.len())
                .filter(|&i| shaped.glyphs.get(i).is_some_and(|g| g.face == face))
                .collect();
            let pairs: Vec<(u16, Option<&str>)> = indices
                .iter()
                .filter_map(|&i| shaped.glyphs.get(i))
                .map(|g| (g.gid, g.text.as_deref()))
                .collect();
            let (font_name, widths) = self.host.register_font_run(face, &pairs)?;
            self.used.fonts.insert(face);
            for (k, &i) in indices.iter().enumerate() {
                if let Some(slot) = widths_1000.get_mut(i) {
                    *slot = widths.get(k).copied().unwrap_or(0);
                }
                if let Some(slot) = glyph_font.get_mut(i) {
                    *slot = fonts.len();
                }
            }
            fonts.push(font_name);
        }
        let font_names: Vec<&str> = fonts.iter().map(String::as_str).collect();

        let start_x = match t.anchor {
            TextAnchor::Start => t.x,
            TextAnchor::Middle => t.x - shaped.width_px / 2.0,
            TextAnchor::End => t.x - shaped.width_px,
        };

        if t.clip.is_some() {
            self.out.push_str("q\n");
            if let Some(clip) = &t.clip {
                self.emit_clip_rect(clip, 0.0);
            }
        }

        let c = t.style.color;
        if c.a < 255 {
            let alpha = c.opacity();
            let gs = self.host.register_gstate(alpha, alpha);
            self.used.gstates.insert(alpha_key(alpha, alpha));
            let _ = writeln!(self.out, "q\n/{gs} gs");
        }
        let _ = writeln!(
            self.out,
            "{} {} {} rg\nBT",
            fmt_num(f64::from(c.r) / 255.0),
            fmt_num(f64::from(c.g) / 255.0),
            fmt_num(f64::from(c.b) / 255.0),
        );

        emit_glyph_run(
            &mut self.out,
            &shaped.glyphs,
            &GlyphFonts {
                names: &font_names,
                per_glyph: &glyph_font,
                widths_1000: &widths_1000,
            },
            start_x,
            t.y,
            px,
        );
        self.out.push_str("ET\n");

        if t.style.underline && shaped.width_px > 0.0 {
            let metrics = face_metrics(t.style.face().data()).unwrap_or(FaceMetrics {
                underline_pos_em: -0.12,
                underline_thickness_em: 0.06,
            });
            let line_y = t.y - metrics.underline_pos_em * px;
            let thick = (metrics.underline_thickness_em * px).max(0.5);
            let _ = writeln!(
                self.out,
                "q\n{} {} {} RG\n{} w\n{} {} m\n{} {} l\nS\nQ",
                fmt_num(f64::from(c.r) / 255.0),
                fmt_num(f64::from(c.g) / 255.0),
                fmt_num(f64::from(c.b) / 255.0),
                fmt_num(thick),
                fmt_num(start_x),
                fmt_num(line_y),
                fmt_num(start_x + shaped.width_px),
                fmt_num(line_y),
            );
        }

        if c.a < 255 {
            self.out.push_str("Q\n");
        }
        if t.clip.is_some() {
            self.out.push_str("Q\n");
        }
        Ok(())
    }

    fn emit_image(&mut self, img: &ImageNode) {
        if img.rect.is_empty() {
            return;
        }
        let Some((name, iw, ih)) = self.host.register_image(&img.href) else {
            return;
        };
        if iw == 0 || ih == 0 {
            return;
        }
        self.used.images.insert(name.clone());
        let (dx, dy, dw, dh) = image_box(img.rect, f64::from(iw), f64::from(ih), img.fit);
        // Clip to the target rect, then map the unit PDF image square upright in flipped-Y coords.
        let _ = writeln!(
            self.out,
            "q\n{} {} {} {} re W n\n{} 0 0 {} {} {} cm\n/{name} Do\nQ",
            fmt_num(img.rect.x),
            fmt_num(img.rect.y),
            fmt_num(img.rect.width),
            fmt_num(img.rect.height),
            fmt_num(dw),
            fmt_num(-dh),
            fmt_num(dx),
            fmt_num(dy + dh),
        );
    }

    fn begin_paint_state(&mut self, fill: Option<&Paint>, stroke: Option<&Stroke>) -> bool {
        let fill_alpha = fill.map_or(1.0, Paint::drawn_opacity);
        let stroke_alpha = stroke.map_or(1.0, Stroke::drawn_opacity);
        let has_alpha = fill_alpha < 1.0 - 1e-6 || stroke_alpha < 1.0 - 1e-6;
        let has_dash = stroke.is_some_and(|s| has_visible_dash(&s.dash));
        let round = stroke.is_some_and(|s| s.round || s.dash.first() == Some(&0.0));
        let needs_q = has_alpha || has_dash || round;
        if needs_q {
            self.out.push_str("q\n");
        }
        if has_alpha {
            let gs = self.host.register_gstate(fill_alpha, stroke_alpha);
            self.used
                .gstates
                .insert(alpha_key(fill_alpha, stroke_alpha));
            let _ = writeln!(self.out, "/{gs} gs");
        }
        if let Some(f) = fill {
            let _ = writeln!(
                self.out,
                "{} {} {} rg",
                fmt_num(f64::from(f.color.r) / 255.0),
                fmt_num(f64::from(f.color.g) / 255.0),
                fmt_num(f64::from(f.color.b) / 255.0),
            );
        }
        if let Some(s) = stroke {
            let _ = writeln!(
                self.out,
                "{} {} {} RG\n{} w",
                fmt_num(f64::from(s.color.r) / 255.0),
                fmt_num(f64::from(s.color.g) / 255.0),
                fmt_num(f64::from(s.color.b) / 255.0),
                fmt_num(s.width),
            );
            if round {
                self.out.push_str("1 J\n1 j\n");
            }
            if has_dash {
                let dash: Vec<String> = s
                    .dash
                    .iter()
                    .take(64)
                    .filter(|d| d.is_finite() && **d >= 0.0)
                    .map(|d| fmt_num(*d))
                    .collect();
                let _ = writeln!(self.out, "[{}] 0 d", dash.join(" "));
            }
        }
        needs_q
    }

    fn finish_paint(&mut self, has_fill: bool, has_stroke: bool, needs_q: bool) {
        let op = match (has_fill, has_stroke) {
            (true, true) => "B",
            (true, false) => "f",
            (false, true) => "S",
            (false, false) => "n",
        };
        self.out.push_str(op);
        self.out.push('\n');
        if needs_q {
            self.out.push_str("Q\n");
        }
    }
}

trait TransformFinite {
    fn is_finite(&self) -> bool;
}

impl TransformFinite for Transform {
    fn is_finite(&self) -> bool {
        self.a.is_finite()
            && self.b.is_finite()
            && self.c.is_finite()
            && self.d.is_finite()
            && self.e.is_finite()
            && self.f.is_finite()
    }
}

pub(crate) fn alpha_key(fill_alpha: f64, stroke_alpha: f64) -> (u16, u16) {
    let q = |a: f64| -> u16 {
        let v = if a.is_finite() {
            a.clamp(0.0, 1.0)
        } else {
            1.0
        };
        (v * 1000.0).round() as u16
    };
    (q(fill_alpha), q(stroke_alpha))
}

/// The font resource of each glyph of a run and its advance width.
struct GlyphFonts<'a> {
    /// Font resource names (`F0`, …).
    names: &'a [&'a str],
    /// Index into `names` per glyph.
    per_glyph: &'a [usize],
    /// Advance width per glyph, in 1000-unit text space.
    widths_1000: &'a [u16],
}

fn emit_glyph_run(
    out: &mut String,
    glyphs: &[crate::text::PdfGlyph],
    fonts: &GlyphFonts<'_>,
    start_x: f64,
    baseline_y: f64,
    px: f64,
) {
    let font_of = |i: usize| fonts.per_glyph.get(i).copied().unwrap_or(0);
    let mut current_font: Option<usize> = None;
    let mut i = 0;
    while let Some(first) = glyphs.get(i) {
        let base_y = first.y_offset_px;
        let font = font_of(i);
        if current_font != Some(font) {
            let name = fonts.names.get(font).copied().unwrap_or("F0");
            let _ = writeln!(out, "/{name} {} Tf", fmt_num(px));
            current_font = Some(font);
        }
        let run_start_x = start_x + first.x_px;
        // Under flipped page CTM, `1 0 0 -1 x y Tm` flips Y back upright for glyph space.
        let _ = writeln!(
            out,
            "1 0 0 -1 {} {} Tm",
            fmt_num(run_start_x),
            fmt_num(baseline_y - base_y),
        );
        let mut cursor_px = first.x_px;
        out.push('[');
        while let Some(g) = glyphs.get(i)
            && (g.y_offset_px - base_y).abs() < 1e-4
            && font_of(i) == font
        {
            let delta_px = g.x_px - cursor_px;
            let adj_1000 = -delta_px / px * 1000.0;
            if adj_1000.abs() >= 0.5 && adj_1000.is_finite() {
                let adj_rounded = (adj_1000 * 10.0).round() / 10.0;
                let _ = write!(out, "{} ", fmt_num(adj_rounded));
                cursor_px -= (adj_rounded / 1000.0) * px;
            }
            let _ = write!(out, "<{:04X}>", g.gid);
            let w_1000 = fonts.widths_1000.get(i).copied().unwrap_or(0);
            cursor_px += (f64::from(w_1000) / 1000.0) * px;
            i += 1;
        }
        out.push_str("] TJ\n");
    }
}

fn image_box(rect: Rect, img_w: f64, img_h: f64, fit: ImageFit) -> (f64, f64, f64, f64) {
    match fit {
        ImageFit::Fill => (rect.x, rect.y, rect.width, rect.height),
        ImageFit::Contain => {
            let s = (rect.width / img_w).min(rect.height / img_h);
            let dw = img_w * s;
            let dh = img_h * s;
            (
                rect.x + (rect.width - dw) / 2.0,
                rect.y + (rect.height - dh) / 2.0,
                dw,
                dh,
            )
        }
        ImageFit::Cover => {
            let s = (rect.width / img_w).max(rect.height / img_h);
            let dw = img_w * s;
            let dh = img_h * s;
            (
                rect.x + (rect.width - dw) / 2.0,
                rect.y + (rect.height - dh) / 2.0,
                dw,
                dh,
            )
        }
    }
}

fn visible_paint_and_stroke<'a>(
    fill: Option<&'a Paint>,
    stroke: Option<&'a Stroke>,
) -> Option<(Option<&'a Paint>, Option<&'a Stroke>)> {
    let fill = fill.filter(|p| p.is_visible());
    let stroke = stroke.filter(|s| s.is_visible());
    (fill.is_some() || stroke.is_some()).then_some((fill, stroke))
}

fn has_visible_dash(dash: &[f64]) -> bool {
    !dash.is_empty() && dash.iter().any(|d| d.is_finite() && *d > 0.0)
}

fn clamped_radius(rect: &Rect, radius: f64) -> f64 {
    if !radius.is_finite() || radius <= 0.0 {
        0.0
    } else {
        radius.min(rect.width / 2.0).min(rect.height / 2.0)
    }
}

fn trace_path(d: &PathData, out: &mut String) -> bool {
    let mut has_move = false;
    let (mut cx, mut cy) = (0.0, 0.0);
    let (mut sx, mut sy) = (0.0, 0.0);
    for seg in &d.segs {
        match *seg {
            PathSeg::MoveTo(x, y) => {
                if !x.is_finite() || !y.is_finite() {
                    return false;
                }
                let _ = writeln!(out, "{} {} m", fmt_num(x), fmt_num(y));
                (cx, cy, sx, sy) = (x, y, x, y);
                has_move = true;
            }
            PathSeg::LineTo(x, y) => {
                if !has_move || !x.is_finite() || !y.is_finite() {
                    return false;
                }
                let _ = writeln!(out, "{} {} l", fmt_num(x), fmt_num(y));
                (cx, cy) = (x, y);
            }
            PathSeg::QuadTo(qx, qy, x, y) => {
                if !has_move
                    || !qx.is_finite()
                    || !qy.is_finite()
                    || !x.is_finite()
                    || !y.is_finite()
                {
                    return false;
                }
                let c1x = cx + (2.0 / 3.0) * (qx - cx);
                let c1y = cy + (2.0 / 3.0) * (qy - cy);
                let c2x = x + (2.0 / 3.0) * (qx - x);
                let c2y = y + (2.0 / 3.0) * (qy - y);
                let _ = writeln!(
                    out,
                    "{} {} {} {} {} {} c",
                    fmt_num(c1x),
                    fmt_num(c1y),
                    fmt_num(c2x),
                    fmt_num(c2y),
                    fmt_num(x),
                    fmt_num(y)
                );
                (cx, cy) = (x, y);
            }
            PathSeg::CubicTo(x1, y1, x2, y2, x, y) => {
                if !has_move
                    || !x1.is_finite()
                    || !y1.is_finite()
                    || !x2.is_finite()
                    || !y2.is_finite()
                    || !x.is_finite()
                    || !y.is_finite()
                {
                    return false;
                }
                let _ = writeln!(
                    out,
                    "{} {} {} {} {} {} c",
                    fmt_num(x1),
                    fmt_num(y1),
                    fmt_num(x2),
                    fmt_num(y2),
                    fmt_num(x),
                    fmt_num(y)
                );
                (cx, cy) = (x, y);
            }
            PathSeg::ArcTo {
                rx,
                ry,
                x_rotation,
                large_arc,
                sweep,
                x,
                y,
            } => {
                if !has_move || !x.is_finite() || !y.is_finite() {
                    return false;
                }
                for (c1, c2, end) in
                    arc_to_cubics((cx, cy), rx, ry, x_rotation, large_arc, sweep, (x, y))
                {
                    let _ = writeln!(
                        out,
                        "{} {} {} {} {} {} c",
                        fmt_num(c1.0),
                        fmt_num(c1.1),
                        fmt_num(c2.0),
                        fmt_num(c2.1),
                        fmt_num(end.0),
                        fmt_num(end.1)
                    );
                }
                (cx, cy) = (x, y);
            }
            PathSeg::Close => {
                if !has_move {
                    return false;
                }
                out.push_str("h\n");
                (cx, cy) = (sx, sy);
            }
        }
    }
    has_move
}

/// Converts an SVG elliptical arc (SVG 1.1 §F.6.5/6) into cubic Bézier segments `(c1, c2, end)`.
#[allow(clippy::type_complexity)]
fn arc_to_cubics(
    from: (f64, f64),
    rx: f64,
    ry: f64,
    x_rotation_deg: f64,
    large_arc: bool,
    sweep: bool,
    to: (f64, f64),
) -> Vec<((f64, f64), (f64, f64), (f64, f64))> {
    if from == to {
        return Vec::new();
    }
    let Some(arc) = ArcCenter::from_endpoint(from, rx, ry, x_rotation_deg, large_arc, sweep, to)
    else {
        return vec![(from, to, to)];
    };

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let segs = ((arc.delta.abs() / std::f64::consts::FRAC_PI_2).ceil() as usize)
        .clamp(1, MAX_ARC_SEGMENTS);
    let step = arc.delta / segs as f64;
    let alpha = (4.0 / 3.0) * (step / 4.0).tan();

    let mut out = Vec::with_capacity(segs);
    for i in 0..segs {
        let t0 = arc.theta1 + step * i as f64;
        let t1 = if i + 1 == segs {
            arc.theta1 + arc.delta
        } else {
            t0 + step
        };
        let (s0, c0) = t0.sin_cos();
        let (s1, c1) = t1.sin_cos();
        let cp1 = arc.point(c0 - alpha * s0, s0 + alpha * c0);
        let cp2 = arc.point(c1 + alpha * s1, s1 - alpha * c1);
        let end = if i + 1 == segs { to } else { arc.point(c1, s1) };
        out.push((cp1, cp2, end));
    }
    out
}

pub(crate) fn fmt_num(v: f64) -> String {
    format_number(v)
}
