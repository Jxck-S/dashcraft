//! Vector PDF output: structural PDF 1.7 validity (xref offsets, Catalog/Pages,
//! decompressed content streams, ToUnicode CMaps, FontFile2 subsets, SMask
//! images, Transparency Form XObjects), multi-page Acme determinism, and hostile
//! input guards.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod layout_fixtures;

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read as _};

use base64::Engine as _;
use flate2::read::ZlibDecoder;
use layout_fixtures::{EXECUTIVE_SUMMARY, STORE_PERFORMANCE, overview_report, stores_report};
use pbi_render::layout::{FrameOptions, render_page_frames};
use pbi_render::pdf::{PdfError, PdfOptions, render_page_pdf, render_pdf};
use pbi_render::scene::{
    Clip, Color, Group, HitId, ImageFit, ImageNode, Paint, PathBuilder, PathData, PathNode, Rect,
    RectNode, Scene, Stroke, TextAnchor, TextNode, Transform,
};
use pbi_render::text::TextStyle;
use read_fonts::{FontRef, TableProvider};

struct ParsedPdf {
    objects: BTreeMap<u32, Vec<u8>>,
    streams: BTreeMap<u32, Vec<u8>>,
    root_id: u32,
}

fn rfind_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).rposition(|w| w == needle)
}

fn inspect_pdf(bytes: &[u8]) -> ParsedPdf {
    assert!(bytes.starts_with(b"%PDF-1.7\n"), "missing PDF 1.7 header");
    let eof_pos = rfind_bytes(bytes, b"%%EOF").expect("%%EOF trailer");
    let before_eof = &bytes[..eof_pos];
    let startxref_pos = rfind_bytes(before_eof, b"startxref\n").expect("startxref");
    let xref_offset: usize =
        std::str::from_utf8(&before_eof[startxref_pos + b"startxref\n".len()..])
            .expect("utf8 startxref")
            .trim()
            .parse()
            .expect("numeric startxref offset");
    assert_eq!(
        &bytes[xref_offset..xref_offset + 5],
        b"xref\n",
        "startxref must point directly to xref"
    );

    let trailer_pos = rfind_bytes(before_eof, b"trailer\n").expect("trailer");
    let trailer =
        std::str::from_utf8(&before_eof[trailer_pos..startxref_pos]).expect("utf8 trailer");
    let root_id = parse_obj_ref(trailer, "/Root ").expect("trailer /Root");

    // Parse xref lines directly from ASCII xref bytes and validate every byte offset.
    let xref_section = std::str::from_utf8(&bytes[xref_offset..trailer_pos]).expect("utf8 xref");
    let mut lines = xref_section.lines();
    assert_eq!(lines.next(), Some("xref"));
    let header: Vec<&str> = lines
        .next()
        .expect("xref header")
        .split_whitespace()
        .collect();
    assert_eq!(header[0], "0");
    let count: usize = header[1].parse().expect("xref entry count");
    let entries: Vec<&str> = lines.collect();
    assert_eq!(entries.len(), count);
    assert!(entries[0].starts_with("0000000000 65535 f"));

    let mut offsets = Vec::with_capacity(count - 1);
    for (idx, line) in entries.iter().enumerate().skip(1) {
        assert_eq!(line.len(), 19, "xref entry {idx} line len (excluding \\n)");
        let off: usize = line[..10].parse().expect("10-digit xref offset");
        let expected_hdr = format!("{idx} 0 obj\n");
        assert!(
            bytes[off..].starts_with(expected_hdr.as_bytes()),
            "xref entry {idx} offset {off} does not start with {expected_hdr:?}"
        );
        offsets.push((idx as u32, off));
    }

    let mut objects = BTreeMap::new();
    let mut streams = BTreeMap::new();
    for (i, &(id, start)) in offsets.iter().enumerate() {
        let end = offsets.get(i + 1).map_or(xref_offset, |&(_, o)| o);
        let obj_slice = &bytes[start..end];
        let hdr_len = format!("{id} 0 obj\n").len();
        let tail_pos = obj_slice
            .windows(b"\nendobj".len())
            .rposition(|w| w == b"\nendobj")
            .expect("endobj");
        let body = &obj_slice[hdr_len..tail_pos];
        if let Some(stm_kw) = body
            .windows(b"\nstream\n".len())
            .position(|w| w == b"\nstream\n")
        {
            let dict = &body[..stm_kw];
            let data_start = stm_kw + b"\nstream\n".len();
            let end_stm = body[data_start..]
                .windows(b"\nendstream".len())
                .rposition(|w| w == b"\nendstream")
                .expect("endstream");
            let compressed = &body[data_start..data_start + end_stm];
            let dict_str = String::from_utf8_lossy(dict);
            if dict_str.contains("/Filter /FlateDecode") {
                let mut dec = ZlibDecoder::new(compressed);
                let mut raw = Vec::new();
                dec.read_to_end(&mut raw).expect("valid zlib stream");
                streams.insert(id, raw);
            } else {
                streams.insert(id, compressed.to_vec());
            }
            objects.insert(id, dict.to_vec());
        } else {
            objects.insert(id, body.to_vec());
        }
    }

    ParsedPdf {
        objects,
        streams,
        root_id,
    }
}

fn parse_obj_ref(text: &str, prefix: &str) -> Option<u32> {
    let idx = text.find(prefix)?;
    let rest = text[idx + prefix.len()..].trim_start();
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

fn tiny_png_rgba_uri() -> String {
    let mut img = image::RgbaImage::new(2, 2);
    img.put_pixel(0, 0, image::Rgba([255, 0, 0, 255]));
    img.put_pixel(1, 0, image::Rgba([0, 255, 0, 128]));
    img.put_pixel(0, 1, image::Rgba([0, 0, 255, 255]));
    img.put_pixel(1, 1, image::Rgba([255, 255, 0, 0]));
    let mut buf = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut buf, image::ImageFormat::Png)
        .unwrap();
    format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(buf.into_inner())
    )
}

fn tiny_svg_uri() -> String {
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12"><circle cx="6" cy="6" r="5" fill="#118DFF"/></svg>"##;
    format!(
        "data:image/svg+xml;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(svg)
    )
}

fn sample_scene() -> Scene {
    let mut scene = Scene::new(200.5, 100.0);
    scene
        .root
        .push(RectNode::new(Rect::new(0.0, 0.0, 200.5, 100.0)).fill(Paint::solid(Color::WHITE)));

    let mut visual = Group::new()
        .with_transform(Transform::translate(10.0, 10.0))
        .with_clip(Clip::rounded(Rect::new(0.0, 0.0, 160.0, 80.0), 4.0))
        .with_id(HitId::visual("v1"));
    visual.push(
        RectNode::new(Rect::new(0.5, 0.5, 159.0, 79.0))
            .radius(4.0)
            .fill(Paint::new(Color::rgb(0xA0, 0xD1, 0xFF), 0.5))
            .stroke(Stroke::new(Color::BLACK, 1.0).with_dash(vec![3.0, 1.5])),
    );

    // Translucent sub-group (Transparency Form XObject) containing pie slice + quadratic curve.
    let mut translucent = Group::new().with_opacity(0.4);
    translucent.push(
        PathNode::new(PathData::pie_slice(40.0, 40.0, 25.0, 10.0, 0.0, 270.0))
            .fill(Paint::solid(Color::rgb(0x11, 0x8D, 0xFF))),
    );
    let mut quad = PathBuilder::new();
    quad.move_to(5.0, 5.0).quad_to(25.0, 0.0, 40.0, 20.0);
    translucent
        .push(PathNode::new(quad.build()).stroke(Stroke::new(Color::rgb(0xC0, 0x00, 0x00), 1.5)));
    visual.push(translucent);

    // Text anchors, italic Carlito, underlined Selawik Semibold, clipped text, UTF-16 Unicode.
    visual.push(
        TextNode::new(
            80.0,
            24.0,
            "Sales €1,234.50 — naïve",
            TextStyle::new("Segoe UI Semibold", 10.0, Color::rgb(0x25, 0x24, 0x23)),
        )
        .anchor(TextAnchor::Middle)
        .clip(Rect::new(10.0, 10.0, 140.0, 24.0)),
    );
    let mut italic = TextStyle::new("Calibri", 9.0, Color::rgb(0x11, 0x78, 0x65));
    italic.italic = true;
    italic.underline = true;
    visual.push(TextNode::new(145.0, 46.0, "Details & fi", italic).anchor(TextAnchor::End));

    // Ignored external href + corrupt data URI + valid RGBA PNG (with SMask) + valid SVG.
    visual.push(ImageNode {
        rect: Rect::new(0.0, 0.0, 10.0, 10.0),
        href: "file:///etc/passwd".into(),
        fit: ImageFit::Contain,
    });
    visual.push(ImageNode {
        rect: Rect::new(0.0, 0.0, 10.0, 10.0),
        href: "data:image/png;base64,AAAA".into(),
        fit: ImageFit::Contain,
    });
    visual.push(ImageNode {
        rect: Rect::new(5.0, 50.0, 20.0, 12.0),
        href: tiny_png_rgba_uri(),
        fit: ImageFit::Contain,
    });
    visual.push(ImageNode {
        rect: Rect::new(30.0, 50.0, 16.0, 16.0),
        href: tiny_svg_uri(),
        fit: ImageFit::Cover,
    });

    scene.root.push(visual);
    scene
}

fn decode_tounicode_chars(cmap: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut in_bfchar = false;
    for line in cmap.lines() {
        let trimmed = line.trim();
        if trimmed.ends_with("beginbfchar") {
            in_bfchar = true;
            continue;
        }
        if trimmed == "endbfchar" {
            in_bfchar = false;
            continue;
        }
        if in_bfchar && let Some((_, rhs)) = trimmed.split_once("> <") {
            let hex = rhs.trim_end_matches('>');
            let (chunks, _) = hex.as_bytes().as_chunks::<4>();
            let units: Vec<u16> = chunks
                .iter()
                .filter_map(|c| std::str::from_utf8(c).ok())
                .filter_map(|s| u16::from_str_radix(s, 16).ok())
                .collect();
            if let Ok(s) = String::from_utf16(&units) {
                out.insert(s);
            }
        }
    }
    out
}

#[test]
fn deterministic_structural_pdf_with_fonts_images_and_transparency() {
    let scene = sample_scene();
    let pdf_a = render_page_pdf(&scene, &PdfOptions::default()).expect("render pdf");
    let pdf_b = render_page_pdf(&scene, &PdfOptions::default()).expect("render again");
    assert_eq!(
        pdf_a, pdf_b,
        "identical scene must yield identical PDF bytes"
    );

    let parsed = inspect_pdf(&pdf_a);
    let catalog = String::from_utf8_lossy(&parsed.objects[&parsed.root_id]);
    assert!(catalog.contains("/Type /Catalog"));
    let pages_id = parse_obj_ref(&catalog, "/Pages ").unwrap();
    let pages = String::from_utf8_lossy(&parsed.objects[&pages_id]);
    assert!(pages.contains("/Count 1"));

    // Verify page MediaBox (`200.5 * 0.75 = 150.375`, `100 * 0.75 = 75`).
    let page_dict = parsed
        .objects
        .values()
        .map(|v| String::from_utf8_lossy(v).into_owned())
        .find(|s| s.contains("/Type /Page ") && !s.contains("/Pages"))
        .expect("page object");
    assert!(
        page_dict.contains("/MediaBox [0 0 150.375 75]"),
        "{page_dict}"
    );

    // Verify Transparency Form XObject and SMask image XObject exist.
    let all_dicts: String = parsed
        .objects
        .values()
        .map(|v| String::from_utf8_lossy(v).into_owned())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(all_dicts.contains("/Subtype /Form"), "missing form XObject");
    assert!(all_dicts.contains("/S /Transparency /I true"));
    assert!(all_dicts.contains("/Subtype /Image"));
    assert!(all_dicts.contains("/SMask "), "PNG alpha must emit /SMask");
    assert!(all_dicts.contains("/Type /ExtGState"));
    assert!(all_dicts.contains("/CIDToGIDMap /Identity"));

    // Verify embedded FontFile2 subsets re-parse cleanly with read-fonts.
    let mut font_files = 0usize;
    let mut mapped_strings = BTreeSet::new();
    for (id, dict_bytes) in &parsed.objects {
        let d = String::from_utf8_lossy(dict_bytes);
        if d.contains("/Length1 ") {
            let font_bytes = &parsed.streams[id];
            let reparsed = FontRef::new(font_bytes).expect("embedded FontFile2 must parse cleanly");
            assert!(reparsed.head().is_ok());
            font_files += 1;
        }
        if let Some(stm) = parsed.streams.get(id) {
            let text = String::from_utf8_lossy(stm);
            assert!(!text.contains("passwd"), "file:// URL must never appear");
            if text.contains("begincmap") {
                mapped_strings.extend(decode_tounicode_chars(&text));
            }
        }
    }
    assert_eq!(font_files, 2, "Selawik Semibold + Carlito Italic");
    for ch in ['€', '—', 'ï', 'S', 'D', '&'] {
        let needle = ch.to_string();
        assert!(
            mapped_strings.iter().any(|s| s.contains(&needle)),
            "ToUnicode missing {ch:?}; got {mapped_strings:?}"
        );
    }

    // Verify vector operators appear across decompressed content streams.
    let contents: String = parsed
        .streams
        .values()
        .map(|v| String::from_utf8_lossy(v).into_owned())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(contents.contains("0.75 0 0 -0.75 0 75 cm"));
    assert!(contents.contains("W n"));
    assert!(contents.contains("[3 1.5] 0 d"));
    assert!(contents.contains("] TJ"));
}

#[test]
fn multipage_acme_reports_are_deterministic_and_searchable() {
    let Some(fx1) = overview_report() else { return };
    let Some(fx2) = stores_report() else { return };

    let mut scenes = Vec::new();
    for page in &fx1.report.pages {
        scenes.push(render_page_frames(
            &fx1.report,
            page,
            &fx1.theme,
            &FrameOptions::default(),
        ));
    }
    if let Some(p) = fx2
        .report
        .pages
        .iter()
        .find(|p| p.display_name == STORE_PERFORMANCE)
        && let Some(ov) = fx1
            .report
            .pages
            .iter()
            .find(|p| p.display_name == EXECUTIVE_SUMMARY)
    {
        assert!(!ov.visuals.is_empty() && !p.visuals.is_empty());
    }
    let refs: Vec<&Scene> = scenes.iter().collect();
    let pdf_a = render_pdf(
        &refs,
        &PdfOptions {
            background: Some(Color::WHITE),
            ..PdfOptions::default()
        },
    )
    .expect("multipage acme PDF");
    let pdf_b = render_pdf(
        &refs,
        &PdfOptions {
            background: Some(Color::WHITE),
            ..PdfOptions::default()
        },
    )
    .expect("multipage acme PDF rerun");
    assert_eq!(pdf_a, pdf_b);

    let parsed = inspect_pdf(&pdf_a);
    let catalog = String::from_utf8_lossy(&parsed.objects[&parsed.root_id]);
    let pages_id = parse_obj_ref(&catalog, "/Pages ").unwrap();
    let pages = String::from_utf8_lossy(&parsed.objects[&pages_id]);
    assert!(
        pages.contains(&format!("/Count {}", scenes.len())),
        "{pages}"
    );
}

#[test]
fn fallback_glyphs_embed_the_face_they_were_shaped_with() {
    // Selawik lacks `→` and Cyrillic, so shaping falls back to Carlito for them;
    // those glyph ids must be shown with the Carlito font, not Selawik's.
    let mut scene = Scene::new(200.0, 40.0);
    scene.root.push(TextNode::new(
        4.0,
        20.0,
        "Up → Привет",
        TextStyle::new("Segoe UI", 10.0, Color::BLACK),
    ));
    let parsed = inspect_pdf(&render_page_pdf(&scene, &PdfOptions::default()).unwrap());
    let dicts: Vec<String> = parsed
        .objects
        .values()
        .map(|v| String::from_utf8_lossy(v).into_owned())
        .collect();
    let base_fonts: BTreeSet<&str> = dicts
        .iter()
        .filter(|d| d.contains("/Subtype /Type0"))
        .filter_map(|d| d.split("/BaseFont /").nth(1))
        .filter_map(|rest| rest.split_whitespace().next())
        .filter_map(|name| name.split('+').nth(1))
        .collect();
    assert_eq!(
        base_fonts,
        BTreeSet::from(["Carlito-Regular", "Selawik-Regular"]),
        "{dicts:?}"
    );
    let mut mapped = BTreeSet::new();
    let mut font_switches = 0usize;
    for stm in parsed.streams.values() {
        let text = String::from_utf8_lossy(stm);
        if text.contains("begincmap") {
            mapped.extend(decode_tounicode_chars(&text));
        }
        font_switches += text.lines().filter(|l| l.ends_with(" Tf")).count();
    }
    for s in ["U", "→", "П"] {
        assert!(
            mapped.contains(s),
            "ToUnicode missing {s:?}; got {mapped:?}"
        );
    }
    assert!(
        font_switches >= 3,
        "Selawik, Carlito, Selawik, Carlito runs"
    );
}

#[test]
fn rejects_empty_invalid_size_and_deep_nesting() {
    assert!(matches!(
        render_pdf(&[], &PdfOptions::default()),
        Err(PdfError::NoPages)
    ));
    assert!(matches!(
        render_page_pdf(&Scene::new(0.0, 100.0), &PdfOptions::default()),
        Err(PdfError::InvalidSize { .. })
    ));
    assert!(matches!(
        render_page_pdf(&Scene::new(100.0, f64::NAN), &PdfOptions::default()),
        Err(PdfError::InvalidSize { .. })
    ));

    let mut scene = Scene::new(100.0, 100.0);
    let mut deep = Group::new();
    deep.rect(
        Rect::new(0.0, 0.0, 10.0, 10.0),
        Some(Paint::solid(Color::BLACK)),
        None,
    );
    for _ in 0..70 {
        let mut outer = Group::new();
        outer.push(deep);
        deep = outer;
    }
    scene.root.push(deep);
    assert!(matches!(
        render_page_pdf(&scene, &PdfOptions::default()),
        Err(PdfError::NestingTooDeep)
    ));
}
