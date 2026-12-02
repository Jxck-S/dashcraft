//! Clean-room TrueType font subsetting for PDF `Type0`/`CIDFontType2` embedding.
//!
//! Keeps `.notdef` (glyph `0`), every referenced glyph ID, and transitive
//! component glyphs of compound (`glyf` `numberOfContours < 0`) glyphs at their
//! original glyph IDs so `hmtx`, `hhea`, `maxp`, `OS/2`, and compound
//! component references stay valid unchanged. Unused glyph slots are emptied in
//! `glyf` and collapsed in a long-format `loca` table; `head.indexToLocFormat`
//! and SFNT table/file checksums are updated per the OpenType specification.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use read_fonts::tables::hmtx::Hmtx;
use read_fonts::types::{GlyphId, NameId, Tag};
use read_fonts::{FontRef, TableProvider};

/// A subsetted TrueType font and PDF descriptor metrics.
#[derive(Debug, Clone)]
pub(crate) struct FontSubset {
    /// PostScript name prefixed with a deterministic 6-letter subset tag.
    pub base_font: String,
    /// Complete SFNT TrueType font bytes.
    pub bytes: Vec<u8>,
    pub ascent_1000: i32,
    pub descent_1000: i32,
    pub cap_height_1000: i32,
    pub bbox_1000: [i32; 4],
    pub italic_angle: f32,
    pub flags: u32,
    /// Horizontal advance widths in 1000-unit EM space, keyed by glyph ID.
    pub widths_1000: BTreeMap<u16, u16>,
}

/// Metrics needed from a bundled face during content-stream emission.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FaceMetrics {
    pub underline_pos_em: f64,
    pub underline_thickness_em: f64,
}

/// Extracts layout-independent metrics from raw TTF bytes.
pub(crate) fn face_metrics(data: &[u8]) -> Option<FaceMetrics> {
    let font = FontRef::new(data).ok()?;
    let upem = font.head().ok()?.units_per_em().max(1);
    let (underline_pos_em, underline_thickness_em) = font
        .post()
        .ok()
        .map(|p| {
            (
                f64::from(p.underline_position().to_i16()) / f64::from(upem),
                f64::from(p.underline_thickness().to_i16().max(1)) / f64::from(upem),
            )
        })
        .unwrap_or((-0.12, 0.06));
    Some(FaceMetrics {
        underline_pos_em,
        underline_thickness_em,
    })
}

/// Returns glyph advance width scaled and rounded into 1000-unit PDF space.
pub(crate) fn glyph_width_1000(hmtx: &Hmtx<'_>, upem: u16, gid: u16) -> u16 {
    let upem = f64::from(upem.max(1));
    let adv = f64::from(hmtx.advance(GlyphId::from(gid)).unwrap_or(0));
    let scaled = (adv * 1000.0 / upem).round();
    if scaled.is_finite() && scaled >= 0.0 {
        scaled.min(f64::from(u16::MAX)) as u16
    } else {
        0
    }
}

/// Builds a minimal SFNT subset containing `.notdef` + `used_gids` + transitive components.
pub(crate) fn subset_ttf(
    data: &[u8],
    fallback_name: &str,
    used_gids: &BTreeSet<u16>,
) -> Option<FontSubset> {
    let font = FontRef::new(data).ok()?;
    if !embedding_allowed(&font) {
        return None;
    }

    let head_table = font.head().ok()?;
    let hhea_table = font.hhea().ok()?;
    let maxp_table = font.maxp().ok()?;
    let hmtx_table = font.hmtx().ok()?;
    let raw_table = |tag: &[u8; 4]| font.data_for_tag(Tag::new(tag)).map(|d| d.as_bytes());
    let head = raw_table(b"head")?;
    let hhea = raw_table(b"hhea")?;
    let maxp = raw_table(b"maxp")?;
    let hmtx = raw_table(b"hmtx")?;
    let glyf = raw_table(b"glyf")?;
    let loca = raw_table(b"loca")?;
    if head.len() < 54 || maxp.len() < 6 {
        return None;
    }

    let upem = head_table.units_per_em().max(1);
    let num_glyphs = maxp_table.num_glyphs();
    let long_loca = head_table.index_to_loc_format() != 0;

    let kept = glyph_closure(glyf, loca, long_loca, num_glyphs, used_gids)?;
    let (new_glyf, new_loca) = rebuild_glyf_loca(glyf, loca, long_loca, num_glyphs, &kept)?;

    let mut new_head = head.to_vec();
    // Clear `checkSumAdjustment` before final SFNT assembly; set long `loca` format.
    new_head.get_mut(8..12)?.copy_from_slice(&[0; 4]);
    new_head
        .get_mut(50..52)?
        .copy_from_slice(&1i16.to_be_bytes());

    let new_post = minimal_post_v3(raw_table(b"post"));

    let mut tables: BTreeMap<[u8; 4], Vec<u8>> = BTreeMap::new();
    tables.insert(*b"glyf", new_glyf);
    tables.insert(*b"head", new_head);
    tables.insert(*b"hhea", hhea.to_vec());
    tables.insert(*b"hmtx", hmtx.to_vec());
    tables.insert(*b"loca", new_loca);
    tables.insert(*b"maxp", maxp.to_vec());
    tables.insert(*b"post", new_post);
    for tag in [b"OS/2", b"cvt ", b"fpgm", b"gasp", b"name", b"prep"] {
        if let Some(bytes) = raw_table(tag) {
            tables.insert(*tag, bytes.to_vec());
        }
    }

    let sfnt = assemble_sfnt(&tables)?;
    let ps_name = postscript_name(&font).unwrap_or_else(|| pdf_safe_name(fallback_name));
    let tag = subset_tag(&ps_name, &kept);
    let base_font = format!("{tag}+{ps_name}");

    let to_1000 = |v: i16| -> i32 { (f64::from(v) * 1000.0 / f64::from(upem)).round() as i32 };
    let ascent_1000 = to_1000(hhea_table.ascender().to_i16());
    let descent_1000 = to_1000(hhea_table.descender().to_i16());
    let cap_height_1000 = font
        .os2()
        .ok()
        .and_then(|o| o.s_cap_height())
        .map_or(ascent_1000, to_1000);
    let italic_angle = font.post().ok().map_or(0.0, |p| p.italic_angle().to_f32());
    let mut flags = 32u32; // Nonsymbolic
    if italic_angle != 0.0 {
        flags |= 64; // Italic
    }

    let mut widths_1000 = BTreeMap::new();
    for &gid in &kept {
        widths_1000.insert(gid, glyph_width_1000(&hmtx_table, upem, gid));
    }

    Some(FontSubset {
        base_font,
        bytes: sfnt,
        ascent_1000,
        descent_1000,
        cap_height_1000,
        bbox_1000: [
            to_1000(head_table.x_min()),
            to_1000(head_table.y_min()),
            to_1000(head_table.x_max()),
            to_1000(head_table.y_max()),
        ],
        italic_angle,
        flags,
        widths_1000,
    })
}

fn embedding_allowed(font: &FontRef<'_>) -> bool {
    if let Ok(os2) = font.os2() {
        let fs_type = os2.fs_type();
        // OpenType OS/2 `fsType`: Restricted (bit 1 without bits 2/3), no subsetting (0x0100), bitmap-only (0x0200).
        if (fs_type & 0x000F == 0x0002) || (fs_type & 0x0300 != 0) {
            return false;
        }
    }
    true
}

fn postscript_name(font: &FontRef<'_>) -> Option<String> {
    let name = font.name().ok()?;
    let strings = name.string_data();
    for id in [NameId::POSTSCRIPT_NAME, NameId::FAMILY_NAME] {
        for rec in name.name_record() {
            if rec.name_id() == id
                && rec.is_unicode()
                && let Ok(text) = rec.string(strings)
            {
                let clean = pdf_safe_name(&text.chars().collect::<String>());
                if !clean.is_empty() {
                    return Some(clean);
                }
            }
        }
    }
    None
}

fn pdf_safe_name(raw: &str) -> String {
    let s: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(48)
        .collect();
    if s.is_empty() { "Font".to_owned() } else { s }
}

fn subset_tag(ps_name: &str, gids: &BTreeSet<u16>) -> String {
    // Deterministic 64-bit FNV-1a hashed into 6 uppercase ASCII letters.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    };
    mix(ps_name.as_bytes());
    for &g in gids {
        mix(&g.to_be_bytes());
    }
    let mut out = String::with_capacity(6);
    for _ in 0..6 {
        let letter = b'A' + (hash % 26) as u8;
        out.push(char::from(letter));
        hash = hash.rotate_right(9) ^ 0x9e37_79b9_7f4a_7c15;
    }
    out
}

fn glyph_range(loca: &[u8], long_loca: bool, glyf_len: usize, gid: u16) -> Option<(usize, usize)> {
    let idx = usize::from(gid);
    let read_off = |i: usize| -> Option<usize> {
        if long_loca {
            read_u32(loca, i.checked_mul(4)?).map(|v| v as usize)
        } else {
            read_u16(loca, i.checked_mul(2)?).map(|v| usize::from(v) * 2)
        }
    };
    let start = read_off(idx)?;
    let end = read_off(idx.checked_add(1)?)?;
    (start <= end && end <= glyf_len).then_some((start, end))
}

fn glyph_closure(
    glyf: &[u8],
    loca: &[u8],
    long_loca: bool,
    num_glyphs: u16,
    used_gids: &BTreeSet<u16>,
) -> Option<BTreeSet<u16>> {
    let mut kept = BTreeSet::new();
    let mut queue = VecDeque::new();
    for gid in std::iter::once(0).chain(used_gids.iter().copied()) {
        if gid < num_glyphs && kept.insert(gid) {
            queue.push_back(gid);
        }
    }
    while let Some(gid) = queue.pop_front() {
        let (start, end) = glyph_range(loca, long_loca, glyf.len(), gid)?;
        if start == end || end - start < 10 {
            continue;
        }
        let glyph_bytes = glyf.get(start..end)?;
        let contours = read_i16(glyph_bytes, 0)?;
        if contours >= 0 {
            continue;
        }
        // Composite glyph records follow the 10-byte glyph header.
        let mut pos = 10usize;
        while let (Some(flags), Some(comp_gid)) =
            (read_u16(glyph_bytes, pos), read_u16(glyph_bytes, pos + 2))
        {
            if comp_gid < num_glyphs && kept.insert(comp_gid) {
                queue.push_back(comp_gid);
            }
            pos = pos.checked_add(4)?;
            pos = pos.checked_add(if flags & 0x0001 != 0 { 4 } else { 2 })?;
            if flags & 0x0008 != 0 {
                pos = pos.checked_add(2)?;
            } else if flags & 0x0040 != 0 {
                pos = pos.checked_add(4)?;
            } else if flags & 0x0080 != 0 {
                pos = pos.checked_add(8)?;
            }
            if flags & 0x0020 == 0 {
                break;
            }
        }
    }
    Some(kept)
}

fn rebuild_glyf_loca(
    glyf: &[u8],
    loca: &[u8],
    long_loca: bool,
    num_glyphs: u16,
    kept: &BTreeSet<u16>,
) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut new_glyf = Vec::new();
    let mut new_loca = Vec::with_capacity((usize::from(num_glyphs) + 1) * 4);
    for gid in 0..num_glyphs {
        let offset = u32::try_from(new_glyf.len()).ok()?;
        new_loca.extend_from_slice(&offset.to_be_bytes());
        if kept.contains(&gid) {
            let (start, end) = glyph_range(loca, long_loca, glyf.len(), gid)?;
            let slice = glyf.get(start..end)?;
            new_glyf.extend_from_slice(slice);
            while !new_glyf.len().is_multiple_of(4) {
                new_glyf.push(0);
            }
        }
    }
    let end_offset = u32::try_from(new_glyf.len()).ok()?;
    new_loca.extend_from_slice(&end_offset.to_be_bytes());
    Some((new_glyf, new_loca))
}

fn minimal_post_v3(orig_post: Option<&[u8]>) -> Vec<u8> {
    let mut out = vec![0u8; 32];
    out[0..4].copy_from_slice(&0x0003_0000u32.to_be_bytes());
    if let Some(orig) = orig_post
        && let Some(tail) = orig.get(4..32)
    {
        out[4..32].copy_from_slice(tail);
    }
    out
}

fn assemble_sfnt(tables: &BTreeMap<[u8; 4], Vec<u8>>) -> Option<Vec<u8>> {
    let num_tables = u16::try_from(tables.len()).ok()?;
    let (mut pow2, mut selector) = (1u16, 0u16);
    while pow2.saturating_mul(2) <= num_tables {
        pow2 *= 2;
        selector += 1;
    }
    let search_range = pow2 * 16;
    let range_shift = num_tables * 16 - search_range;

    let dir_size = 12usize + usize::from(num_tables) * 16;
    let mut out = vec![0u8; dir_size];
    out[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    out[4..6].copy_from_slice(&num_tables.to_be_bytes());
    out[6..8].copy_from_slice(&search_range.to_be_bytes());
    out[8..10].copy_from_slice(&selector.to_be_bytes());
    out[10..12].copy_from_slice(&range_shift.to_be_bytes());

    let mut head_offset = None;
    let mut dir_pos = 12usize;
    for (&tag, data) in tables {
        let offset = u32::try_from(out.len()).ok()?;
        let length = u32::try_from(data.len()).ok()?;
        if tag == *b"head" {
            head_offset = Some(out.len());
        }
        out.extend_from_slice(data);
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
        let checksum = sfnt_checksum(data);
        let rec = out.get_mut(dir_pos..dir_pos + 16)?;
        rec[0..4].copy_from_slice(&tag);
        rec[4..8].copy_from_slice(&checksum.to_be_bytes());
        rec[8..12].copy_from_slice(&offset.to_be_bytes());
        rec[12..16].copy_from_slice(&length.to_be_bytes());
        dir_pos += 16;
    }

    if let Some(hoff) = head_offset {
        let whole = sfnt_checksum(&out);
        let adj = 0xB1B0_AFBAu32.wrapping_sub(whole);
        out.get_mut(hoff + 8..hoff + 12)?
            .copy_from_slice(&adj.to_be_bytes());
    }
    Some(out)
}

fn sfnt_checksum(data: &[u8]) -> u32 {
    let mut sum = 0u32;
    let (chunks, rem) = data.as_chunks::<4>();
    for chunk in chunks {
        sum = sum.wrapping_add(u32::from_be_bytes(*chunk));
    }
    if !rem.is_empty() {
        let mut tail = [0u8; 4];
        tail[..rem.len()].copy_from_slice(rem);
        sum = sum.wrapping_add(u32::from_be_bytes(tail));
    }
    sum
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    let slice = bytes.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_be_bytes([slice[0], slice[1]]))
}

fn read_i16(bytes: &[u8], offset: usize) -> Option<i16> {
    let slice = bytes.get(offset..offset.checked_add(2)?)?;
    Some(i16::from_be_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice = bytes.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::BundledFace;

    #[test]
    fn subsets_all_bundled_faces_and_reparses() {
        for face in BundledFace::ALL {
            let orig = FontRef::new(face.data()).expect("valid bundled font");
            let orig_cmap = orig.cmap().expect("cmap");
            let mut gids = BTreeSet::new();
            for ch in ['A', 'g', 'é', '0', '9', '%'] {
                if let Some(gid) = orig_cmap.map_codepoint(ch) {
                    gids.insert(gid.to_u32() as u16);
                }
            }
            let subset = subset_ttf(face.data(), &face.full_name(), &gids)
                .unwrap_or_else(|| panic!("{} should subset cleanly", face.file_name()));
            assert!(
                subset.bytes.len() < face.data().len(),
                "{} subset {} >= original {}",
                face.file_name(),
                subset.bytes.len(),
                face.data().len()
            );
            let reparsed = FontRef::new(&subset.bytes).expect("reparse subset");
            assert_eq!(
                reparsed.head().unwrap().units_per_em(),
                orig.head().unwrap().units_per_em()
            );
            let loca = reparsed.loca(None).expect("loca");
            let glyf = reparsed.glyf().expect("glyf");
            for ch in ['A', 'g', 'é', '0', '9'] {
                if let Some(gid) = orig_cmap.map_codepoint(ch)
                    && gid.to_u32() != 0
                {
                    assert!(
                        loca.get_glyf(gid, &glyf).expect("glyf").is_some(),
                        "{} missing glyph outline for {ch:?}",
                        face.file_name()
                    );
                }
            }
            // Identical inputs yield identical subset bytes and tag.
            let again = subset_ttf(face.data(), &face.full_name(), &gids).unwrap();
            assert_eq!(subset.base_font, again.base_font);
            assert_eq!(subset.bytes, again.bytes);
        }
    }
}
