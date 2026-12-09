//! Cross-platform OS-safe filename escaping and bounded truncation.
//!
//! Guards written PBIP/TMDL paths against Windows reserved DOS device names
//! (including superscript `COM¹..³` / `LPT¹..³` forms and extension prefixes),
//! invalid/control characters, leading/trailing dots and spaces, and
//! path-component length limits while preserving collision-free determinism.

use sha2::{Digest, Sha256};

/// Maximum UTF-8 byte length for a `.tmdl` file stem (`<stem>~<n>.tmdl` stays well below 255).
pub const MAX_TMDL_STEM_BYTES: usize = 160;
/// Maximum UTF-8 byte length of a sanitized folder or `.pbip` stem, leaving room for an item
/// suffix such as `.SemanticModel` within the 255-byte component limit.
pub const MAX_COMPONENT_BYTES: usize = 240;

/// Returns whether the pre-extension stem is a Windows reserved DOS device name
/// (`CON`, `PRN`, `AUX`, `NUL`, `COM0`–`COM9`, `LPT0`–`LPT9`, or superscript `¹`/`²`/`³`).
#[must_use]
pub fn is_windows_reserved_name(name: &str) -> bool {
    let base = name.split('.').next().unwrap_or(name).trim_end_matches(' ');
    if matches!(
        base.to_ascii_uppercase().as_str(),
        "CON" | "PRN" | "AUX" | "NUL"
    ) {
        return true;
    }
    let Some((prefix, rest)) = base.as_bytes().split_at_checked(3) else {
        return false;
    };
    if !prefix.eq_ignore_ascii_case(b"COM") && !prefix.eq_ignore_ascii_case(b"LPT") {
        return false;
    }
    let Ok(suffix) = std::str::from_utf8(rest) else {
        return false;
    };
    matches!(
        suffix,
        "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
    )
}

/// First 10 lowercase hex characters of `Sha256(raw)` for collision-resistant truncation.
#[must_use]
pub fn short_name_hash(raw: &str) -> String {
    let digest = Sha256::digest(raw.as_bytes());
    format!(
        "{:02x}{:02x}{:02x}{:02x}{:02x}",
        digest[0], digest[1], digest[2], digest[3], digest[4]
    )
}

/// Truncates `escaped` cleanly at `<= max_bytes` on a UTF-8 char boundary, never splitting
/// a `%XX` escape sequence, and appends a deterministic `~<hash>` suffix from `raw`.
#[must_use]
pub fn bound_with_hash(escaped: &str, raw: &str, max_bytes: usize) -> String {
    if escaped.len() <= max_bytes {
        return escaped.to_owned();
    }
    let hash = short_name_hash(raw);
    let suffix_len = 1 + hash.len();
    let budget = max_bytes.saturating_sub(suffix_len);
    let mut cut = budget.min(escaped.len());
    while cut > 0 && !escaped.is_char_boundary(cut) {
        cut -= 1;
    }
    // Avoid leaving an incomplete `%XX` percent-escape sequence at the cut boundary.
    if cut >= 1 && escaped.as_bytes()[cut - 1] == b'%' {
        cut -= 1;
    } else if cut >= 2
        && escaped.as_bytes()[cut - 2] == b'%'
        && escaped.as_bytes()[cut - 1].is_ascii_hexdigit()
    {
        cut -= 2;
    }
    let prefix = escaped[..cut].trim_end_matches(['.', ' ']);
    if prefix.is_empty() {
        format!("_{hash}")
    } else {
        format!("{prefix}~{hash}")
    }
}

/// Object name -> cross-platform safe `.tmdl` file stem.
///
/// Percent-encodes (`%XX` per UTF-8 byte) invalid characters, control characters, `%`
/// itself, a leading or trailing `.`/` `, and the first character of a Windows reserved
/// device name, so distinct names give distinct stems and decoding the `%XX` sequences
/// gives the name back; names over [`MAX_TMDL_STEM_BYTES`] are cut with a deterministic
/// SHA-256 suffix instead.
#[must_use]
pub fn tmdl_file_stem(name: &str) -> String {
    let reserved = is_windows_reserved_name(name);
    let mut out = String::new();
    let count = name.chars().count();
    for (i, c) in name.chars().enumerate() {
        let edge = i == 0 || i + 1 == count;
        if matches!(
            c,
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '%'
        ) || c.is_control()
            || (edge && matches!(c, '.' | ' '))
            || (i == 0 && reserved)
        {
            let mut buf = [0u8; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        } else {
            out.push(c);
        }
    }
    if out.is_empty() {
        out.push('_');
    }
    bound_with_hash(&out, name, MAX_TMDL_STEM_BYTES)
}

/// Arbitrary name -> OS-safe single path component (folder or `.pbip` stem).
///
/// Replaces invalid path characters with `_`, trims leading `.` and outer spaces/dots,
/// prefixes Windows reserved names with `_`, and, when the result is longer than
/// `max_chars` characters or [`MAX_COMPONENT_BYTES`] bytes, cuts it with a deterministic
/// hash suffix. A name already within both limits is kept as is, so folders named by
/// earlier versions (cut at `max_chars` characters) keep their names.
#[must_use]
pub fn sanitize_os_component(name: &str, fallback: &str, max_chars: usize) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let mut safe = cleaned
        .trim()
        .trim_end_matches(['.', ' '])
        .trim_start_matches('.')
        .trim_start()
        .to_owned();
    if safe.is_empty() {
        return fallback.to_owned();
    }
    if is_windows_reserved_name(&safe) {
        safe.insert(0, '_');
    }
    let char_limit = safe
        .char_indices()
        .nth(max_chars)
        .map_or(safe.len(), |(i, _)| i);
    bound_with_hash(&safe, name, char_limit.min(MAX_COMPONENT_BYTES))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_reserved_detection_covers_extensions_spaces_and_superscripts() {
        for name in [
            "CON",
            "con",
            "Prn",
            "aUx",
            "nul",
            "COM0",
            "com9",
            "lpt0",
            "LPT9",
            "COM¹",
            "LPT²",
            "com³",
            "CON.tmdl",
            "nul   .SemanticModel",
        ] {
            assert!(is_windows_reserved_name(name), "{name} should be reserved");
        }
        for name in ["Sales", "COM10", "CONNER", "_CON", "LPT"] {
            assert!(
                !is_windows_reserved_name(name),
                "{name} should not be reserved"
            );
        }
    }

    #[test]
    fn truncation_preserves_utf8_and_percent_escapes() {
        // 55 '*' characters -> 165 bytes of "%2A"; cut near 149 must not leave trailing '%' or '%2'.
        let stars = "*".repeat(55);
        let stem = tmdl_file_stem(&stars);
        assert!(stem.len() <= MAX_TMDL_STEM_BYTES);
        let (prefix, hash) = stem.rsplit_once('~').expect("hash suffix");
        assert_eq!(hash.len(), 10);
        assert!(prefix.len() % 3 == 0 && prefix.chars().all(|c| c == '%' || c == '2' || c == 'A'));

        // Multi-byte UTF-8 (CJK 3 bytes each): 100 chars = 300 bytes -> bounded cleanly.
        let cjk = "表".repeat(100);
        let safe = sanitize_os_component(&cjk, "Untitled", 120);
        assert!(safe.len() <= MAX_COMPONENT_BYTES);
        assert!(safe.ends_with(&format!("~{}", short_name_hash(&cjk))));
        assert_eq!(safe, sanitize_os_component(&cjk, "Untitled", 120));

        // Names within both limits (as earlier versions cut them) are kept.
        for kept in ["é".repeat(120), "x".repeat(120), "表".repeat(60)] {
            assert_eq!(sanitize_os_component(&kept, "Untitled", 120), kept);
        }
        let long = sanitize_os_component(&"x".repeat(121), "Untitled", 120);
        assert!(long.chars().count() <= 120 && long.contains('~'), "{long}");
    }

    /// Decodes the `%XX` sequences of a stem.
    fn unescape(stem: &str) -> String {
        let mut bytes = Vec::new();
        let mut rest = stem.as_bytes();
        while let Some((&b, tail)) = rest.split_first() {
            if b == b'%'
                && let Some(hex) = tail.get(..2)
                && let Ok(v) = u8::from_str_radix(std::str::from_utf8(hex).unwrap(), 16)
            {
                bytes.push(v);
                rest = &tail[2..];
            } else {
                bytes.push(b);
                rest = tail;
            }
        }
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn tmdl_stems_decode_to_the_name_and_never_collide() {
        let names = [
            "CON",
            "%43ON",
            "_CON",
            "con.backup",
            "nul   .bak",
            "LPT²",
            "COM¹",
            ".",
            "..",
            ".hidden",
            " lead",
            "trail ",
            "a/b:c*?",
            "100%",
            "tab\there",
            "Sales",
        ];
        let mut seen = std::collections::HashSet::new();
        for name in names {
            let stem = tmdl_file_stem(name);
            assert_eq!(unescape(&stem), name, "{stem}");
            assert!(!is_windows_reserved_name(&stem), "{stem}");
            assert!(
                !stem.starts_with(['.', ' ']) && !stem.ends_with(['.', ' ']),
                "{stem}"
            );
            assert!(seen.insert(stem.to_lowercase()), "collision on {stem}");
        }
        assert_eq!(tmdl_file_stem("CON"), "%43ON");
        assert_eq!(tmdl_file_stem("LPT²"), "%4CPT²");
    }
}
