// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! The loader rules Power BI Desktop applies to a package (plus the OPC and encoding rules they
//! imply), as a validator usable on any package.

use std::collections::HashSet;

use serde_json::Value;

use crate::{Package, Part, content_types, part};

/// Single parts Desktop stores as UTF-16LE text without BOM and refuses in another encoding.
const UTF16_PARTS: [&str; 6] = [
    part::VERSION,
    part::DATA_MODEL_SCHEMA,
    part::DIAGRAM_LAYOUT,
    part::SETTINGS,
    part::METADATA,
    part::LEGACY_LAYOUT,
];

/// Highest `Version` minor Desktop accepts (`1.36`).
pub(crate) const MAX_MINOR: u32 = 36;
const MAX_CUSTOM_PROPERTIES: usize = 2 * 1024 * 1024;
/// Highest inner `Version` of `Settings` and `Metadata` Desktop reads.
pub(crate) const MAX_SETTINGS_VERSION: i64 = 4;
pub(crate) const MAX_METADATA_VERSION: i64 = 5;

/// Lists every loader-rule violation in `pkg` (empty when Desktop should accept it as far as the
/// packaging layer goes). Messages name the part and the rule; they never quote part content.
pub fn check_package(pkg: &Package) -> Vec<String> {
    let mut out = Vec::new();
    let has = |name: &str| pkg.parts.iter().any(|p| p.name.eq_ignore_ascii_case(name));
    let get = |name: &str| pkg.parts.iter().find(|p| p.name.eq_ignore_ascii_case(name));

    // OPC: unique names (case-insensitive), well-formed names, a content type for every part.
    let mut seen = HashSet::new();
    for p in &pkg.parts {
        if !seen.insert(p.name.to_ascii_lowercase()) {
            out.push(format!(
                "`{}`: duplicate part name (OPC names ignore case)",
                p.name
            ));
        }
        if p.name != part::CONTENT_TYPES
            && let Err(m) = crate::names::check_relative_path(&p.name)
        {
            out.push(format!("`{}`: invalid part name ({m})", p.name));
        }
    }
    match get(part::CONTENT_TYPES) {
        None => out.push("`[Content_Types].xml` is missing".into()),
        Some(ct) => match content_types::parse(&ct.data) {
            Err(e) => out.push(format!("`[Content_Types].xml` is malformed: {e}")),
            Ok(types) => {
                out.extend(content_types::strict_issues(&ct.data));
                // A part no content type covers is hidden by the packaging layer: Desktop never
                // sees it.
                for p in &pkg.parts {
                    if p.name != part::CONTENT_TYPES && types.lookup(&p.name).is_none() {
                        out.push(format!(
                            "`{}`: no content type in `[Content_Types].xml` (Desktop would not see the part)",
                            p.name
                        ));
                    }
                }
            }
        },
    }

    // No `Version.txt` (Desktop refuses the package; an unrelated `foo.txt` opens).
    if has("Version.txt") {
        out.push("`Version.txt` exists: Desktop refuses a package with this part".into());
    }

    // `Version` exists and holds an accepted value.
    match get(part::VERSION) {
        None => out.push("`Version` is missing (the only required part)".into()),
        Some(v) => match utf16_text(&v.data) {
            Err(e) => out.push(format!("`Version`: {e}")),
            Ok(text) => {
                if accepted_version(&text).is_none() {
                    out.push(
                        "`Version` is not one of the accepted values (`1.<minor>` up to `1.36`)"
                            .into(),
                    );
                }
            }
        },
    }

    if has(part::DATA_MODEL) && has(part::DATA_MODEL_SCHEMA) {
        out.push("`DataModel` and `DataModelSchema` must not both exist".into());
    }

    // PBIR documents.
    let pbir: Vec<&Part> = pkg
        .parts
        .iter()
        .filter(|p| {
            p.name
                .get(..part::PBIR_PREFIX.len())
                .is_some_and(|s| s.eq_ignore_ascii_case(part::PBIR_PREFIX))
        })
        .collect();
    if !pbir.is_empty() {
        if has(part::LEGACY_LAYOUT) {
            out.push(
                "`Report/Layout` must not coexist with a non-empty `Report/definition/`".into(),
            );
        }
        // No minimum `Version` for PBIR: Desktop opens a PBIR package marked 1.28. The writers
        // still emit 1.32, as Desktop does.
        for p in &pbir {
            if let Err(e) = utf8_no_bom(&p.data) {
                out.push(format!("`{}`: {e}", p.name));
            } else if p.name.to_ascii_lowercase().ends_with(".json")
                && serde_json::from_slice::<Value>(&p.data).is_err()
            {
                out.push(format!("`{}`: invalid JSON", p.name));
            }
        }
        let docs: Vec<&str> = pbir
            .iter()
            .map(|p| p.name.get(part::PBIR_PREFIX.len()..).unwrap_or_default())
            .collect();
        for required in ["version.json", "report.json"] {
            if !docs.contains(&required) {
                out.push(format!("`Report/definition/{required}` is missing"));
            }
        }
        let is_page = |d: &&str| {
            d.starts_with("pages/") && d.ends_with("/page.json") && d.matches('/').count() == 2
        };
        if !docs.iter().any(is_page) {
            out.push("`Report/definition/` has no page (`pages/<page>/page.json`)".into());
        }
    }

    if let Some(p) = get("docProps/custom.xml")
        && p.data.len() > MAX_CUSTOM_PROPERTIES
    {
        out.push("`docProps/custom.xml` is larger than 2 MiB".into());
    }

    // MS-QDEFF: the leading version is 0; Desktop refuses both parts together.
    if has("DataMashup") && has("UnappliedChanges") {
        out.push("`DataMashup` and `UnappliedChanges` must not both exist".into());
    }
    if let Some(p) = get("DataMashup")
        && p.data.get(..4) != Some(&[0, 0, 0, 0][..])
    {
        out.push("`DataMashup` must start with the 32-bit version 0".into());
    }

    // Encodings of the UTF-16LE parts.
    for name in UTF16_PARTS {
        if name == part::VERSION {
            continue; // checked above
        }
        if let Some(p) = get(name)
            && let Err(e) = utf16_text(&p.data)
        {
            out.push(format!("`{name}`: {e}"));
        }
    }

    // `DataModelSchema` and `DiagramLayout` must be UTF-16LE JSON: Desktop refuses either part in
    // UTF-8. UTF-8 bytes of even length decode as (wrong) UTF-16LE, so the JSON parse is what
    // catches them.
    for name in [part::DATA_MODEL_SCHEMA, part::DIAGRAM_LAYOUT] {
        if let Some(p) = get(name)
            && let Ok(t) = utf16_text(&p.data)
            && serde_json::from_str::<Value>(&t).is_err()
        {
            out.push(format!("`{name}`: not JSON in UTF-16LE"));
        }
    }

    // JSON parts and their inner versions.
    if let Some(p) = get(part::SETTINGS) {
        out.extend(settings_issues(&p.data));
    }
    if let Some(p) = get(part::METADATA) {
        out.extend(inner_version(&p.data, part::METADATA, MAX_METADATA_VERSION));
    }
    out
}

/// The loader-rule violations of a `Settings` part.
pub(crate) fn settings_issues(data: &[u8]) -> Vec<String> {
    let mut out = inner_version(data, part::SETTINGS, MAX_SETTINGS_VERSION);
    mashup_version(&mut out, data);
    out
}

/// The loader-rule violations of a `Metadata` part.
pub(crate) fn metadata_issues(data: &[u8]) -> Vec<String> {
    inner_version(data, part::METADATA, MAX_METADATA_VERSION)
}

/// Oldest Mashup package version Desktop accepts in `Settings` `QueriesSettings.Version`.
const OLDEST_MASHUP_VERSION: [u32; 4] = [1, 0, 3207, 0];

/// `Settings` `QueriesSettings.Version` must be a 2-4 component version of at least
/// `1.0.3207.0`; without it Desktop refuses the file as created by an unrecognized version. (It
/// must also not be newer than the opening Desktop's engine, which a static check cannot know.)
fn mashup_version(out: &mut Vec<String>, data: &[u8]) {
    let Some(v) = utf16_text(data)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
    else {
        return; // reported by `inner_version`
    };
    let text = v
        .get("QueriesSettings")
        .and_then(|q| q.get("Version"))
        .and_then(Value::as_str);
    let parsed = text.and_then(|t| {
        let parts: Option<Vec<u32>> = t.split('.').map(|c| c.parse().ok()).collect();
        parts.filter(|p| (2..=4).contains(&p.len()))
    });
    match parsed {
        None => out.push(
            "`Settings`: `QueriesSettings.Version` (the Power Query package version) is missing or not a version; Desktop rejects the file".into(),
        ),
        Some(mut p) => {
            p.resize(4, 0);
            if p.as_slice() < &OLDEST_MASHUP_VERSION[..] {
                out.push("`Settings`: `QueriesSettings.Version` is older than 1.0.3207.0".into());
            }
        }
    }
}

/// The minor of an accepted `Version` string (`1.<n>`), or `None`.
pub(crate) fn accepted_version(text: &str) -> Option<u32> {
    let minor = text.strip_prefix("1.")?;
    // Exact membership: no sign, no leading zero, no extra component or whitespace.
    let canonical = minor
        .parse::<u32>()
        .ok()
        .filter(|m| m.to_string() == minor)?;
    (canonical <= MAX_MINOR).then_some(canonical)
}

/// UTF-16LE text without BOM.
pub(crate) fn utf16_text(data: &[u8]) -> Result<String, String> {
    if data.starts_with(&[0xFF, 0xFE]) {
        return Err("UTF-16LE text must not start with a BOM".into());
    }
    if !data.len().is_multiple_of(2) {
        return Err("odd byte count for UTF-16LE text".into());
    }
    let units: Vec<u16> = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_le_bytes(c))
        .collect();
    String::from_utf16(&units).map_err(|_| "invalid UTF-16LE text".to_string())
}

fn utf8_no_bom(data: &[u8]) -> Result<(), String> {
    if data.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Err("UTF-8 text must not start with a BOM".into());
    }
    std::str::from_utf8(data)
        .map(|_| ())
        .map_err(|_| "invalid UTF-8 text".to_string())
}

fn inner_version(data: &[u8], name: &str, max: i64) -> Vec<String> {
    let parsed = utf16_text(data).and_then(|t| {
        serde_json::from_str::<Value>(&t).map_err(|_| "invalid JSON (UTF-16LE expected)".into())
    });
    match parsed {
        Err(e) => vec![format!("`{name}`: {e}")],
        Ok(v) => match v.get("Version").and_then(Value::as_i64) {
            Some(n) if (0..=max).contains(&n) => Vec::new(),
            _ => vec![format!(
                "`{name}`: `Version` must be an integer of at most {max}"
            )],
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepted_versions_are_exact_strings() {
        assert_eq!(accepted_version("1.28"), Some(28));
        assert_eq!(accepted_version("1.36"), Some(36));
        for bad in [
            "1.37", "1.028", "1.28.0", " 1.28", "1.-1", "2.0", "1.", "", "0.1",
        ] {
            assert_eq!(accepted_version(bad), None, "{bad}");
        }
    }

    #[test]
    fn utf16_checks() {
        assert!(utf16_text(&[0xFF, 0xFE, 0x31, 0]).is_err());
        assert!(utf16_text(&[0x31]).is_err());
        assert_eq!(utf16_text(&[0x31, 0]).unwrap(), "1");
    }
}
