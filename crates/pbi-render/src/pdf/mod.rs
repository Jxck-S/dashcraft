//! Vector PDF export (`Scene` slice -> deterministic ISO 32000-1 PDF 1.7).
//!
//! - Graphics primitives (`RectNode`, `PathNode`, `LineNode`) and clipping paths
//!   are emitted as PDF vector operators (`1 px = 0.75 pt`).
//! - Transparency (`Paint::opacity`, `Stroke::opacity`) uses `ExtGState` `/ca` and
//!   `/CA`; `Group::opacity < 1` wraps children in an isolated Transparency Form
//!   XObject (`/Type /Group /S /Transparency /I true`).
//! - Text uses the bundled Selawik and Carlito fonts shaped by [`FontBook`], embedded
//!   as `Type0`/`CIDFontType2` TrueType subsets with `Identity-H` encoding and a
//!   `ToUnicode` CMap so text remains selectable and searchable.
//! - Data-URI images (`png`, `jpeg`, `gif`, `bmp`, `svg+xml`) are validated with the
//!   image caps in [`crate::images`] and embedded as Flate-compressed RGB XObjects
//!   with an optional `/SMask` for alpha.
//! - Output is deterministic: no clocks, no random IDs, fixed object ordering.

mod emit;
mod ttf_subset;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::{Cursor, Write as _};

use base64::Engine as _;
use flate2::Compression;
use flate2::write::ZlibEncoder;
use read_fonts::tables::hmtx::Hmtx;
use read_fonts::{FontRef, TableProvider};

use crate::images::{
    MAX_IMAGE_BYTES, MAX_IMAGE_PIXELS, MAX_IMAGE_SIDE, limits_for, looks_like_svg,
};
use crate::png::{MAX_PIXELS, MAX_SIDE, usvg_options};
use crate::scene::{Color, Scene};
use crate::text::{BundledFace, FontBook};

use emit::{PT_PER_PX, ResourceHost, StreamEmitter, StreamResources, alpha_key, fmt_num};
use ttf_subset::{FaceMetrics, FontSubset, face_metrics, glyph_width_1000, subset_ttf};

/// Options for [`render_pdf`] and [`render_page_pdf`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PdfOptions {
    /// Opaque page background under each scene (`None`: leave transparent).
    pub background: Option<Color>,
    /// Raster scale when embedding `data:image/svg+xml` image nodes (default `2.0`).
    pub image_scale: f32,
}

impl Default for PdfOptions {
    fn default() -> Self {
        Self {
            background: None,
            image_scale: 2.0,
        }
    }
}

/// Errors returned by PDF generation.
#[derive(Debug, thiserror::Error)]
pub enum PdfError {
    #[error("cannot export PDF with no pages")]
    NoPages,
    #[error("invalid PDF page size {width}x{height}")]
    InvalidSize { width: f64, height: f64 },
    #[error("scene group nesting exceeds {} levels", emit::MAX_GROUP_DEPTH)]
    NestingTooDeep,
    #[error("cannot encode bundled font {0}")]
    Font(String),
    #[error("PDF compression failed: {0}")]
    Compress(String),
}

/// Renders one or more scenes into a single deterministic PDF document.
pub fn render_pdf(scenes: &[&Scene], opts: &PdfOptions) -> Result<Vec<u8>, PdfError> {
    if scenes.is_empty() {
        return Err(PdfError::NoPages);
    }
    let fonts = FontBook::shared();
    let mut doc = PdfDoc::new(fonts, opts.image_scale);
    let mut pages = Vec::with_capacity(scenes.len());

    for &scene in scenes {
        if !(scene.width.is_finite()
            && scene.height.is_finite()
            && scene.width > 0.0
            && scene.height > 0.0)
        {
            return Err(PdfError::InvalidSize {
                width: scene.width,
                height: scene.height,
            });
        }
        let mut emitter = StreamEmitter::new(&mut doc, scene.width, scene.height);
        emitter.emit_page_root(scene, opts.background)?;
        pages.push(PageStream {
            width_pt: scene.width * PT_PER_PX,
            height_pt: scene.height * PT_PER_PX,
            bytes: emitter.out.into_bytes(),
            resources: emitter.used,
        });
    }

    doc.finish(pages)
}

/// Convenience helper for rendering a single scene to PDF bytes.
pub fn render_page_pdf(scene: &Scene, opts: &PdfOptions) -> Result<Vec<u8>, PdfError> {
    render_pdf(&[scene], opts)
}

struct PageStream {
    width_pt: f64,
    height_pt: f64,
    bytes: Vec<u8>,
    resources: StreamResources,
}

struct FaceState {
    res_name: String,
    hmtx: Hmtx<'static>,
    upem: u16,
    metrics: FaceMetrics,
    gids: BTreeSet<u16>,
    unicode: BTreeMap<u16, String>,
}

struct FormEntry {
    bbox: [f64; 4],
    bytes: Vec<u8>,
    resources: StreamResources,
}

struct DecodedImage {
    width: u32,
    height: u32,
    rgb: Vec<u8>,
    alpha: Option<Vec<u8>>,
}

struct ImageEntry {
    name: String,
    data: DecodedImage,
}

struct PdfDoc<'a> {
    font_book: &'a FontBook,
    image_scale: f32,
    faces: BTreeMap<BundledFace, FaceState>,
    gstates: BTreeMap<(u16, u16), String>,
    images_by_href: BTreeMap<String, Option<String>>,
    images: BTreeMap<String, ImageEntry>,
    forms: BTreeMap<String, FormEntry>,
    next_form: usize,
}

impl<'a> PdfDoc<'a> {
    fn new(font_book: &'a FontBook, image_scale: f32) -> Self {
        let scale = if image_scale.is_finite() && image_scale > 0.0 {
            image_scale.min(8.0)
        } else {
            2.0
        };
        Self {
            font_book,
            image_scale: scale,
            faces: BTreeMap::new(),
            gstates: BTreeMap::new(),
            images_by_href: BTreeMap::new(),
            images: BTreeMap::new(),
            forms: BTreeMap::new(),
            next_form: 0,
        }
    }

    fn finish(self, pages: Vec<PageStream>) -> Result<Vec<u8>, PdfError> {
        let mut w = Writer::default();
        let catalog_id = w.alloc();
        let pages_id = w.alloc();

        // Pre-allocate font, ExtGState, image XObject, and form XObject IDs cleanly.
        let mut font_refs: BTreeMap<BundledFace, (String, u32)> = BTreeMap::new();
        for (&face, state) in &self.faces {
            let subset = subset_ttf(face.data(), &face.full_name(), &state.gids)
                .ok_or_else(|| PdfError::Font(face.full_name()))?;
            let id = write_font_objects(&mut w, &subset, &state.unicode)?;
            font_refs.insert(face, (state.res_name.clone(), id));
        }

        let mut gs_refs: BTreeMap<(u16, u16), (String, u32)> = BTreeMap::new();
        for (&key, name) in &self.gstates {
            let id = w.alloc();
            let ca_fill = fmt_num(f64::from(key.0) / 1000.0);
            let ca_stroke = fmt_num(f64::from(key.1) / 1000.0);
            w.set(
                id,
                format!("<< /Type /ExtGState /ca {ca_fill} /CA {ca_stroke} >>").into_bytes(),
            );
            gs_refs.insert(key, (name.clone(), id));
        }

        let mut img_refs: BTreeMap<String, u32> = BTreeMap::new();
        for (name, img) in &self.images {
            let id = write_image_xobject(&mut w, img)?;
            img_refs.insert(name.clone(), id);
        }

        // Form XObjects form a strict tree DAG (inner child forms are registered before parents).
        let mut form_refs: BTreeMap<String, u32> = BTreeMap::new();
        // Pre-allocate all form IDs so lookups stay O(log N) in strict creation order.
        for name in self.forms.keys() {
            form_refs.insert(name.clone(), w.alloc());
        }
        for (name, form) in &self.forms {
            let res_dict =
                build_resource_dict(&form.resources, &font_refs, &gs_refs, &img_refs, &form_refs);
            let extra = format!(
                "/Type /XObject /Subtype /Form /BBox [{} {} {} {}] /Group << /Type /Group /S /Transparency /I true >> /Resources {res_dict}",
                fmt_num(form.bbox[0]),
                fmt_num(form.bbox[1]),
                fmt_num(form.bbox[2]),
                fmt_num(form.bbox[3]),
            );
            if let Some(&id) = form_refs.get(name) {
                w.set_compressed_stream(id, &extra, &form.bytes)?;
            }
        }

        let mut page_ids = Vec::with_capacity(pages.len());
        for page in pages {
            let page_id = w.alloc();
            let stream_id = w.alloc();
            w.set_compressed_stream(stream_id, "", &page.bytes)?;
            let res_dict =
                build_resource_dict(&page.resources, &font_refs, &gs_refs, &img_refs, &form_refs);
            let body = format!(
                "<< /Type /Page /Parent {pages_id} 0 R /MediaBox [0 0 {} {}] /Resources {res_dict} /Contents {stream_id} 0 R >>",
                fmt_num(page.width_pt),
                fmt_num(page.height_pt),
            );
            w.set(page_id, body.into_bytes());
            page_ids.push(page_id);
        }

        let kids: String = page_ids
            .iter()
            .map(|id| format!("{id} 0 R"))
            .collect::<Vec<_>>()
            .join(" ");
        w.set(
            pages_id,
            format!(
                "<< /Type /Pages /Count {} /Kids [{kids}] >>",
                page_ids.len()
            )
            .into_bytes(),
        );
        w.set(
            catalog_id,
            format!("<< /Type /Catalog /Pages {pages_id} 0 R >>").into_bytes(),
        );

        Ok(w.serialize(catalog_id))
    }
}

impl ResourceHost for PdfDoc<'_> {
    fn font_book(&self) -> &FontBook {
        self.font_book
    }

    fn register_font_run(
        &mut self,
        face: BundledFace,
        gids_and_text: &[(u16, Option<&str>)],
    ) -> Result<(String, FaceMetrics, Vec<u16>), PdfError> {
        let next_idx = self.faces.len();
        let state = match self.faces.entry(face) {
            std::collections::btree_map::Entry::Vacant(slot) => {
                let parsed =
                    FontRef::new(face.data()).map_err(|_| PdfError::Font(face.full_name()))?;
                let hmtx = parsed
                    .hmtx()
                    .map_err(|_| PdfError::Font(face.full_name()))?;
                let upem = parsed
                    .head()
                    .map_err(|_| PdfError::Font(face.full_name()))?
                    .units_per_em()
                    .max(1);
                let metrics =
                    face_metrics(face.data()).ok_or_else(|| PdfError::Font(face.full_name()))?;
                slot.insert(FaceState {
                    res_name: format!("F{next_idx}"),
                    hmtx,
                    upem,
                    metrics,
                    gids: BTreeSet::from([0]),
                    unicode: BTreeMap::new(),
                })
            }
            std::collections::btree_map::Entry::Occupied(slot) => slot.into_mut(),
        };
        let mut widths = Vec::with_capacity(gids_and_text.len());
        for &(gid, text) in gids_and_text {
            state.gids.insert(gid);
            if let Some(t) = text
                && !t.is_empty()
            {
                state.unicode.entry(gid).or_insert_with(|| t.to_owned());
            }
            widths.push(glyph_width_1000(&state.hmtx, state.upem, gid));
        }
        Ok((state.res_name.clone(), state.metrics, widths))
    }

    fn register_gstate(&mut self, fill_alpha: f64, stroke_alpha: f64) -> String {
        let key = alpha_key(fill_alpha, stroke_alpha);
        if let Some(existing) = self.gstates.get(&key) {
            return existing.clone();
        }
        let name = format!("GS{}", self.gstates.len());
        self.gstates.insert(key, name.clone());
        name
    }

    fn register_image(&mut self, href: &str) -> Option<(String, u32, u32)> {
        if let Some(cached) = self.images_by_href.get(href) {
            let name = cached.as_ref()?;
            let entry = self.images.get(name)?;
            return Some((entry.name.clone(), entry.data.width, entry.data.height));
        }
        let data = decode_image_for_pdf(href, self.image_scale)?;
        let (width, height) = (data.width, data.height);
        let name = format!("Im{}", self.images.len());
        self.images.insert(
            name.clone(),
            ImageEntry {
                name: name.clone(),
                data,
            },
        );
        self.images_by_href
            .insert(href.to_owned(), Some(name.clone()));
        Some((name, width, height))
    }

    fn register_form(
        &mut self,
        bbox: [f64; 4],
        bytes: Vec<u8>,
        resources: StreamResources,
    ) -> String {
        let name = format!("Fm{:06}", self.next_form);
        self.next_form += 1;
        self.forms.insert(
            name.clone(),
            FormEntry {
                bbox,
                bytes,
                resources,
            },
        );
        name
    }
}

fn build_resource_dict(
    used: &StreamResources,
    font_refs: &BTreeMap<BundledFace, (String, u32)>,
    gs_refs: &BTreeMap<(u16, u16), (String, u32)>,
    img_refs: &BTreeMap<String, u32>,
    form_refs: &BTreeMap<String, u32>,
) -> String {
    let mut parts = Vec::new();
    if !used.fonts.is_empty() {
        let entries: Vec<String> = used
            .fonts
            .iter()
            .filter_map(|f| font_refs.get(f).map(|(n, id)| format!("/{n} {id} 0 R")))
            .collect();
        if !entries.is_empty() {
            parts.push(format!("/Font << {} >>", entries.join(" ")));
        }
    }
    if !used.gstates.is_empty() {
        let entries: Vec<String> = used
            .gstates
            .iter()
            .filter_map(|k| gs_refs.get(k).map(|(n, id)| format!("/{n} {id} 0 R")))
            .collect();
        if !entries.is_empty() {
            parts.push(format!("/ExtGState << {} >>", entries.join(" ")));
        }
    }
    if !used.images.is_empty() || !used.forms.is_empty() {
        let mut xobjs = Vec::new();
        for name in &used.images {
            if let Some(&id) = img_refs.get(name) {
                xobjs.push(format!("/{name} {id} 0 R"));
            }
        }
        for name in &used.forms {
            if let Some(&id) = form_refs.get(name) {
                xobjs.push(format!("/{name} {id} 0 R"));
            }
        }
        if !xobjs.is_empty() {
            parts.push(format!("/XObject << {} >>", xobjs.join(" ")));
        }
    }
    format!("<< {} >>", parts.join(" "))
}

fn write_font_objects(
    w: &mut Writer,
    subset: &FontSubset,
    unicode: &BTreeMap<u16, String>,
) -> Result<u32, PdfError> {
    let type0_id = w.alloc();
    let cid_id = w.alloc();
    let desc_id = w.alloc();
    let file_id = w.alloc();
    let tounicode_id = w.alloc();

    w.set_compressed_stream(
        file_id,
        &format!("/Length1 {}", subset.bytes.len()),
        &subset.bytes,
    )?;

    let [xmin, ymin, xmax, ymax] = subset.bbox_1000;
    let desc = format!(
        "<< /Type /FontDescriptor /FontName /{} /Flags {} /FontBBox [{xmin} {ymin} {xmax} {ymax}] /ItalicAngle {} /Ascent {} /Descent {} /CapHeight {} /StemV 80 /FontFile2 {file_id} 0 R >>",
        subset.base_font,
        subset.flags,
        fmt_num(f64::from(subset.italic_angle)),
        subset.ascent_1000,
        subset.descent_1000,
        subset.cap_height_1000,
    );
    w.set(desc_id, desc.into_bytes());

    let widths = format_cid_widths(&subset.widths_1000);
    let cid = format!(
        "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {desc_id} 0 R /DW 1000 /W [{widths}] /CIDToGIDMap /Identity >>",
        subset.base_font
    );
    w.set(cid_id, cid.into_bytes());

    let cmap = build_tounicode_cmap(unicode);
    w.set_compressed_stream(tounicode_id, "", cmap.as_bytes())?;

    let type0 = format!(
        "<< /Type /Font /Subtype /Type0 /BaseFont /{} /Encoding /Identity-H /DescendantFonts [{cid_id} 0 R] /ToUnicode {tounicode_id} 0 R >>",
        subset.base_font
    );
    w.set(type0_id, type0.into_bytes());

    Ok(type0_id)
}

fn format_cid_widths(widths: &BTreeMap<u16, u16>) -> String {
    let mut out = String::new();
    let items: Vec<(u16, u16)> = widths.iter().map(|(&g, &w)| (g, w)).collect();
    let mut i = 0usize;
    while i < items.len() {
        let start = items[i].0;
        let mut end = i;
        while end + 1 < items.len() && items[end + 1].0 == items[end].0 + 1 {
            end += 1;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        let _ = write!(out, "{start} [");
        for (j, (_, w)) in items[i..=end].iter().enumerate() {
            if j > 0 {
                out.push(' ');
            }
            let _ = write!(out, "{w}");
        }
        out.push(']');
        i = end + 1;
    }
    out
}

fn build_tounicode_cmap(unicode: &BTreeMap<u16, String>) -> String {
    let mut out = String::from(
        "/CIDInit /ProcSet findresource begin\n\
         12 dict begin\n\
         begincmap\n\
         /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
         /CMapName /Adobe-Identity-UCS def\n\
         /CMapType 2 def\n\
         1 begincodespacerange\n\
         <0000> <FFFF>\n\
         endcodespacerange\n",
    );
    let entries: Vec<(u16, String)> = unicode
        .iter()
        .filter(|(_, text)| !text.is_empty())
        .map(|(&gid, text)| {
            let hex: String = text
                .encode_utf16()
                .take(16)
                .map(|u| format!("{u:04X}"))
                .collect();
            (gid, hex)
        })
        .filter(|(_, hex)| !hex.is_empty())
        .collect();
    // PDF CMap spec limits each `beginbfchar` section to at most 100 entries.
    for chunk in entries.chunks(100) {
        let _ = writeln!(out, "{} beginbfchar", chunk.len());
        for (gid, hex) in chunk {
            let _ = writeln!(out, "<{gid:04X}> <{hex}>");
        }
        out.push_str("endbfchar\n");
    }
    out.push_str(
        "endcmap\n\
         CMapName currentdict /CMap defineresource pop\n\
         end\n\
         end\n",
    );
    out
}

fn write_image_xobject(w: &mut Writer, img: &ImageEntry) -> Result<u32, PdfError> {
    let img_id = w.alloc();
    let (width, height) = (img.data.width, img.data.height);
    let smask = if let Some(alpha) = &img.data.alpha {
        let smask_id = w.alloc();
        w.set_compressed_stream(
            smask_id,
            &format!(
                "/Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceGray /BitsPerComponent 8"
            ),
            alpha,
        )?;
        format!(" /SMask {smask_id} 0 R")
    } else {
        String::new()
    };
    w.set_compressed_stream(
        img_id,
        &format!(
            "/Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceRGB /BitsPerComponent 8{smask}"
        ),
        &img.data.rgb,
    )?;
    Ok(img_id)
}

fn decode_image_for_pdf(href: &str, svg_scale: f32) -> Option<DecodedImage> {
    let rest = href.trim().strip_prefix("data:")?;
    let (meta, payload) = rest.split_once(',')?;
    if !meta.to_ascii_lowercase().starts_with("image/") || !meta.ends_with(";base64") {
        return None;
    }
    if payload.len() > MAX_IMAGE_BYTES / 3 * 4 + 4 {
        return None;
    }
    let clean_b64: String = payload.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(clean_b64)
        .ok()?;
    if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
        return None;
    }
    crate::catch_panic(
        || Ok::<_, PdfError>(decode_bytes_to_rgb_alpha(&bytes, svg_scale)),
        PdfError::Compress,
    )
    .ok()
    .flatten()
}

fn decode_bytes_to_rgb_alpha(bytes: &[u8], svg_scale: f32) -> Option<DecodedImage> {
    if looks_like_svg(bytes) {
        return rasterize_svg_rgb_alpha(bytes, svg_scale);
    }
    let format = image::guess_format(bytes).ok()?;
    if !matches!(
        format,
        image::ImageFormat::Png
            | image::ImageFormat::Jpeg
            | image::ImageFormat::Gif
            | image::ImageFormat::Bmp
    ) {
        return None;
    }
    let mut dim_reader = image::ImageReader::with_format(Cursor::new(bytes), format);
    dim_reader.limits(limits_for(MAX_IMAGE_SIDE, MAX_IMAGE_SIDE));
    let (w, h) = dim_reader.into_dimensions().ok()?;
    if w == 0 || h == 0 || w > MAX_IMAGE_SIDE || h > MAX_IMAGE_SIDE {
        return None;
    }
    if u64::from(w) * u64::from(h) > MAX_IMAGE_PIXELS {
        return None;
    }
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits_for(w, h));
    let rgba = reader.decode().ok()?.into_rgba8();
    let pixels = usize::try_from(u64::from(w) * u64::from(h)).ok()?;
    let mut rgb = Vec::with_capacity(pixels * 3);
    let mut alpha = Vec::with_capacity(pixels);
    let mut has_alpha = false;
    for p in rgba.pixels() {
        rgb.extend_from_slice(&[p.0[0], p.0[1], p.0[2]]);
        alpha.push(p.0[3]);
        if p.0[3] < 255 {
            has_alpha = true;
        }
    }
    Some(DecodedImage {
        width: w,
        height: h,
        rgb,
        alpha: has_alpha.then_some(alpha),
    })
}

fn rasterize_svg_rgb_alpha(bytes: &[u8], scale: f32) -> Option<DecodedImage> {
    let tree = usvg::Tree::from_data(bytes, &usvg_options()).ok()?;
    let size = tree.size();
    let px = |v: f32| -> Option<u32> {
        let p = (v * scale).ceil();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        (p.is_finite() && p >= 1.0 && p <= MAX_SIDE as f32).then_some(p as u32)
    };
    let (w, h) = (px(size.width())?, px(size.height())?);
    if u64::from(w) * u64::from(h) > MAX_PIXELS {
        return None;
    }
    let mut pixmap = tiny_skia::Pixmap::new(w, h)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let pixels = pixmap.pixels().len();
    let mut rgb = Vec::with_capacity(pixels * 3);
    let mut alpha = Vec::with_capacity(pixels);
    let mut has_alpha = false;
    for p in pixmap.pixels() {
        let d = p.demultiply();
        rgb.extend_from_slice(&[d.red(), d.green(), d.blue()]);
        alpha.push(d.alpha());
        if d.alpha() < 255 {
            has_alpha = true;
        }
    }
    Some(DecodedImage {
        width: w,
        height: h,
        rgb,
        alpha: has_alpha.then_some(alpha),
    })
}

#[derive(Default)]
struct Writer {
    objs: Vec<Option<Vec<u8>>>,
}

impl Writer {
    fn alloc(&mut self) -> u32 {
        let id = u32::try_from(self.objs.len() + 1).unwrap_or(u32::MAX);
        self.objs.push(None);
        id
    }

    fn set(&mut self, id: u32, body: Vec<u8>) {
        if let Some(slot) = self.objs.get_mut(id.saturating_sub(1) as usize) {
            *slot = Some(body);
        }
    }

    fn set_compressed_stream(
        &mut self,
        id: u32,
        extra_dict_entries: &str,
        raw: &[u8],
    ) -> Result<(), PdfError> {
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(raw)
            .map_err(|e| PdfError::Compress(e.to_string()))?;
        let compressed = enc
            .finish()
            .map_err(|e| PdfError::Compress(e.to_string()))?;
        let space = if extra_dict_entries.is_empty() {
            ""
        } else {
            " "
        };
        let header = format!(
            "<< /Length {} /Filter /FlateDecode{space}{extra_dict_entries} >>\nstream\n",
            compressed.len()
        );
        let mut body = Vec::with_capacity(header.len() + compressed.len() + 12);
        body.extend_from_slice(header.as_bytes());
        body.extend_from_slice(&compressed);
        body.extend_from_slice(b"\nendstream");
        self.set(id, body);
        Ok(())
    }

    fn serialize(&self, catalog_id: u32) -> Vec<u8> {
        let mut out = Vec::with_capacity(8192);
        out.extend_from_slice(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n");
        let mut offsets = Vec::with_capacity(self.objs.len());
        for (idx, obj) in self.objs.iter().enumerate() {
            offsets.push(out.len());
            let _ = writeln!(&mut out, "{} 0 obj", idx + 1);
            if let Some(body) = obj {
                out.extend_from_slice(body);
            } else {
                out.extend_from_slice(b"null");
            }
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref_pos = out.len();
        let _ = writeln!(&mut out, "xref\n0 {}", self.objs.len() + 1);
        out.extend_from_slice(b"0000000000 65535 f \n");
        for off in offsets {
            let _ = writeln!(&mut out, "{off:010} 00000 n ");
        }
        let _ = writeln!(
            &mut out,
            "trailer\n<< /Size {} /Root {catalog_id} 0 R >>\nstartxref\n{xref_pos}\n%%EOF",
            self.objs.len() + 1
        );
        out
    }
}
