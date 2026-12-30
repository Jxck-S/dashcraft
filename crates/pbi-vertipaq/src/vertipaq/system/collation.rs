// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
// Source: crates/vertipaq/src/system/collation.rs (TextStorage, TextEquivalence).

//! Text order and text identity for the system tables: the [`Collation`] that orders
//! attribute-hierarchy members, and the [`TextStorage`] that says which texts the engine
//! stores as one value (what relationship keys match on).
//!
//! [`Collation`] approximates the linguistic order Power BI Desktop uses: the engine's
//! case-insensitive, accent-sensitive "word sort", as observed on its engine
//! (`word_sort.rs`): blanks, symbols, digits, then letters; accents of one letter after
//! it (`e` < `é` < `f`); apostrophes and hyphens only break ties. Per-culture tailorings
//! and French backward accents are not modelled (`FORMAT-NOTES.md` §7.9).

use std::borrow::Cow;
use std::cmp::Ordering;

use crate::vertipaq::encode::CellValue;

/// How strings are compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Collation {
    /// UTF-16 code-unit order, case-sensitive; two strings are equal only when identical.
    Ordinal,
    /// Case-insensitive order, the engine's "word sort" as observed: primary letters,
    /// digits and symbols, then accents, then apostrophes and hyphens, then lowercase
    /// before uppercase, then the UTF-16 code units. Two strings are equivalent when their
    /// lowercase forms and their UTF-16 lengths are equal (`"A"` = `"a"`, `"Ω"` = `"ω"`,
    /// but `"é"` ≠ `"e\u{301}"`).
    #[default]
    IgnoreCase,
}

impl Collation {
    /// The collation used for a model whose `Model.Culture` is `culture`. Every culture
    /// currently gets [`Collation::IgnoreCase`]; per-culture linguistic orders are not
    /// implemented.
    pub fn for_culture(culture: &str) -> Collation {
        let _ = culture;
        Collation::IgnoreCase
    }

    /// Total order of two strings; equivalent strings are ordered by their UTF-16 code
    /// units, so the order is deterministic.
    pub fn compare(&self, a: &str, b: &str) -> Ordering {
        let (mut ka, mut kb) = (Vec::new(), Vec::new());
        self.sort_key(a, &mut ka);
        self.sort_key(b, &mut kb);
        ka.cmp(&kb)
            .then_with(|| a.encode_utf16().cmp(b.encode_utf16()))
    }

    /// True when `a` and `b` are the same value under this collation.
    pub fn equivalent(&self, a: &str, b: &str) -> bool {
        self.equivalence_key(a) == self.equivalence_key(b)
    }

    /// A key equal for two strings exactly when [`Collation::equivalent`] holds; usable in
    /// hash maps.
    pub fn equivalence_key(&self, s: &str) -> EquivalenceKey {
        match self {
            Collation::Ordinal => EquivalenceKey {
                units: s.encode_utf16().collect(),
                len: s.encode_utf16().count(),
            },
            Collation::IgnoreCase => EquivalenceKey {
                units: lowercase_units(s).collect(),
                len: s.encode_utf16().count(),
            },
        }
    }

    /// Appends to `out` the weights that order `s`: comparing the weights of two texts,
    /// then their UTF-16 code units, is [`Collation::compare`]. Each text's key is made
    /// once when many are sorted.
    pub(crate) fn sort_key(&self, s: &str, out: &mut Vec<u32>) {
        match self {
            Collation::Ordinal => out.extend(s.encode_utf16().map(u32::from)),
            Collation::IgnoreCase => super::word_sort::sort_key(s, out),
        }
    }
}

fn lowercase_units(s: &str) -> impl Iterator<Item = u16> + '_ {
    s.chars().flat_map(char::to_lowercase).flat_map(|c| {
        let mut buf = [0u16; 2];
        let len = c.encode_utf16(&mut buf).len();
        buf.into_iter().take(len)
    })
}

/// A hashable key of a string's identity under a [`Collation`] or a [`TextStorage`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EquivalenceKey {
    units: Vec<u16>,
    len: usize,
}

/// Which strings count as the same value, as a hashable key: a [`Collation`] or a
/// [`TextStorage`] (the engine's stored-text identity, which relationship keys follow).
pub trait TextEquivalence {
    /// A key equal for two strings exactly when they are the same value.
    fn text_key(&self, s: &str) -> EquivalenceKey;
}

impl TextEquivalence for Collation {
    fn text_key(&self, s: &str) -> EquivalenceKey {
        self.equivalence_key(s)
    }
}

impl TextEquivalence for TextStorage {
    fn text_key(&self, s: &str) -> EquivalenceKey {
        self.equivalence_key(s)
    }
}

/// Characters the engine drops from the end of an imported text value (after removing the
/// characters of [`removed_on_import`]): space, tab, line feed and carriage return. Other
/// blanks (U+00A0, U+2003, U+3000, U+0085, U+200B) are kept.
const TRAILING_BLANKS: &[char] = &[' ', '\t', '\n', '\r'];

/// Characters the engine removes from imported text wherever they are: those XML 1.0 does
/// not allow (U+0000–U+0008, U+000B, U+000C, U+000E–U+001F, U+FFFE, U+FFFF). Tab, line
/// feed and carriage return inside a value are kept; U+007F and U+0085 too.
fn removed_on_import(c: char) -> bool {
    matches!(c, '\u{0}'..='\u{8}' | '\u{B}' | '\u{C}' | '\u{E}'..='\u{1F}' | '\u{FFFE}' | '\u{FFFF}')
}

/// Which text values of a column the engine stores as one dictionary entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Identity {
    /// Only identical strings.
    Exact,
    /// Strings equal up to the case of ASCII letters (en-US).
    AsciiCase,
    /// Strings equivalent under a collation.
    Collation(Collation),
}

/// How the engine stores the text values of one column (observed on Power BI Desktop
/// 2.158):
///
/// - values the engine considers equal are one dictionary entry, spelled as the first one
///   loaded: in en-US, strings equal up to ASCII case (`apple` = `APPLE`, but `à` ≠ `À`);
///   in other cultures (observed: fr-FR), strings equal up to case (`à` = `À`, `Ω` = `ω`;
///   accent, width and kana variants stay apart), approximated here by
///   [`Collation::IgnoreCase`];
/// - imported values (an import partition, e.g. Power Query) lose the control characters
///   XML does not allow, then their trailing spaces, tabs and line breaks, before that
///   comparison (`"y "` then `"Y"` are both stored `"y"`, `"a\u{1}b"` is stored `"ab"`);
///   values computed by DAX (calculated tables and columns) keep their trailing blanks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextStorage {
    identity: Identity,
    imported: bool,
}

impl TextStorage {
    /// The storage of a column of a model whose culture is `culture` (e.g. `en-US`,
    /// `fr-FR`); `imported`: the column's values come from an import partition (not DAX).
    pub fn for_culture(culture: &str, imported: bool) -> TextStorage {
        let identity = if culture.trim().eq_ignore_ascii_case("en-US") {
            Identity::AsciiCase
        } else {
            Identity::Collation(Collation::for_culture(culture))
        };
        TextStorage { identity, imported }
    }

    /// Every distinct string is its own value, stored as given.
    pub fn exact() -> TextStorage {
        TextStorage {
            identity: Identity::Exact,
            imported: false,
        }
    }

    /// The text the engine keeps of `s`: for imported values, without the characters XML
    /// does not allow and without trailing blanks.
    pub fn stored<'a>(&self, s: &'a str) -> Cow<'a, str> {
        if !self.imported {
            return Cow::Borrowed(s);
        }
        if s.chars().any(removed_on_import) {
            let kept: String = s.chars().filter(|c| !removed_on_import(*c)).collect();
            Cow::Owned(kept.trim_end_matches(TRAILING_BLANKS).to_string())
        } else {
            Cow::Borrowed(s.trim_end_matches(TRAILING_BLANKS))
        }
    }

    /// A key equal for two strings exactly when the engine stores them as one value.
    pub fn equivalence_key(&self, s: &str) -> EquivalenceKey {
        let stored = self.stored(s);
        let s: &str = &stored;
        match self.identity {
            Identity::Exact => Collation::Ordinal.equivalence_key(s),
            Identity::AsciiCase => EquivalenceKey {
                units: s
                    .encode_utf16()
                    .map(|u| match u8::try_from(u) {
                        Ok(b) if b.is_ascii_uppercase() => u16::from(b.to_ascii_lowercase()),
                        _ => u,
                    })
                    .collect(),
                len: s.encode_utf16().count(),
            },
            Identity::Collation(c) => c.equivalence_key(s),
        }
    }

    /// True when the engine stores `a` and `b` as one value.
    pub fn equivalent(&self, a: &str, b: &str) -> bool {
        self.equivalence_key(a) == self.equivalence_key(b)
    }

    /// The values as the engine stores them: every text replaced by the stored form of the
    /// first equivalent text of the column. Other values are unchanged.
    pub fn canonicalize(&self, values: &[CellValue]) -> Vec<CellValue> {
        use std::collections::HashMap;
        let mut first: HashMap<EquivalenceKey, String> = HashMap::new();
        // Exact text → stored text, so repeated values are keyed once.
        let mut seen: HashMap<&str, String> = HashMap::new();
        values
            .iter()
            .map(|v| match v {
                CellValue::Text(s) => {
                    if let Some(c) = seen.get(s.as_str()) {
                        return CellValue::Text(c.clone());
                    }
                    let c = first
                        .entry(self.equivalence_key(s))
                        .or_insert_with(|| self.stored(s).into_owned())
                        .clone();
                    seen.insert(s.as_str(), c.clone());
                    CellValue::Text(c)
                }
                other => other.clone(),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(values: &[Option<&str>]) -> Vec<CellValue> {
        values
            .iter()
            .map(|v| v.map_or(CellValue::Null, |s| CellValue::Text(s.into())))
            .collect()
    }

    /// The stored values Power BI Desktop 2.158 returned for synthetic probe strings, loaded
    /// through Power Query (import) and as a calculated table.
    #[test]
    fn stored_text_follows_the_engine() {
        let input = texts(&[
            Some("y "),
            Some("Y"),
            Some("apple"),
            Some("APPLE "),
            Some("x\t"),
            Some("x\u{A0}"),
            Some("àb"),
            Some("Àb"),
            Some("Ω"),
            Some("ω"),
            Some("Ａb"),
            Some("Ab"),
            Some("   "),
            Some(""),
            None,
            Some("c\r\n\u{B}\u{C}"),
            Some("c\u{85}"),
            Some("z\u{3000}"),
            Some(" apple"),
            Some("é"),
            Some("e\u{301}"),
            Some("a\tb"),
            Some("a\u{B}b"),
            Some("c\u{1}x"),
            Some("\u{1}"),
            Some("a\u{FFFF}b\u{0}"),
            Some("c\u{7F}"),
            Some("k\t \r\n"),
        ]);
        let fr = TextStorage::for_culture("fr-FR", true);
        assert_eq!(
            fr.canonicalize(&input),
            texts(&[
                Some("y"),
                Some("y"),
                Some("apple"),
                Some("apple"),
                Some("x"),
                Some("x\u{A0}"),
                Some("àb"),
                Some("àb"),
                Some("Ω"),
                Some("Ω"),
                Some("Ａb"),
                Some("Ab"),
                Some(""),
                Some(""),
                None,
                Some("c"),
                Some("c\u{85}"),
                Some("z\u{3000}"),
                Some(" apple"),
                Some("é"),
                Some("e\u{301}"),
                Some("a\tb"),
                Some("Ab"),
                Some("cx"),
                Some(""),
                Some("Ab"),
                Some("c\u{7F}"),
                Some("k"),
            ])
        );
        // en-US: only ASCII case variants are one value.
        let us = TextStorage::for_culture("en-US", true);
        let out = us.canonicalize(&input);
        assert_eq!(out.get(7), Some(&CellValue::Text("Àb".into())));
        assert_eq!(out.get(9), Some(&CellValue::Text("ω".into())));
        assert_eq!(out.get(1), Some(&CellValue::Text("y".into())));
        // Calculated (DAX) values keep their trailing blanks.
        let calc = TextStorage::for_culture("fr-FR", false);
        let out = calc.canonicalize(&input);
        assert_eq!(out.first(), Some(&CellValue::Text("y ".into())));
        assert_eq!(out.get(1), Some(&CellValue::Text("Y".into())));
        assert_eq!(out.get(4), Some(&CellValue::Text("x\t".into())));
        assert!(TextStorage::exact().canonicalize(&input) == input);
        assert!(us.equivalent("ABC ", "abc"));
        assert!(!TextStorage::for_culture("en-US", false).equivalent("ABC ", "abc"));
    }

    #[test]
    fn ignore_case_order_and_equivalence() {
        let c = Collation::IgnoreCase;
        let mut words = vec![
            "b", "B", "ab", "Ab", "a", "A", "", "é", "e", "f", "Ω", "ω", "z",
        ];
        words.sort_by(|a, b| c.compare(a, b));
        assert_eq!(
            words,
            [
                "", "a", "A", "ab", "Ab", "b", "B", "e", "é", "f", "z", "ω", "Ω"
            ]
        );
        assert!(c.equivalent("RÉSUMÉ", "résumé"));
        assert!(c.equivalent("Ω", "ω"));
        assert!(!c.equivalent("resume", "résumé"));
        assert!(!c.equivalent("a", "ａ"));
        assert!(!c.equivalent("é", "e\u{301}"));
        assert!(!c.equivalent("", " "));
        let o = Collation::Ordinal;
        assert!(!o.equivalent("A", "a"));
        assert!(o.compare("B", "a").is_lt());
        // Keys made once order as `compare` does.
        let key = |s: &str| {
            let mut k = Vec::new();
            c.sort_key(s, &mut k);
            k
        };
        for (a, b) in [("ab", "abc"), ("a", "A"), ("Z", "a"), ("", "\u{0}")] {
            assert_eq!(
                key(a)
                    .cmp(&key(b))
                    .then_with(|| a.encode_utf16().cmp(b.encode_utf16())),
                c.compare(a, b),
                "{a:?} {b:?}"
            );
        }
    }

    /// Orders observed on Power BI Desktop 2.161's engine (`ORDER BY` and `<` over
    /// synthetic strings).
    #[test]
    fn ignore_case_order_follows_the_engine() {
        let c = Collation::IgnoreCase;
        let mut ascii: Vec<String> = (0x20u8..=0x7F)
            .filter(|b| !b.is_ascii_uppercase())
            .map(|b| char::from(b).to_string())
            .collect();
        ascii.sort_by(|a, b| c.compare(a, b));
        assert_eq!(
            ascii.concat(),
            "\u{7F}'- !\"#$%&()*,./:;?@[\\]^_`{|}~+<=>0123456789abcdefghijklmnopqrstuvwxyz"
        );
        let mut latin = vec![
            "b", "ą", "æ", "à", "á", "â", "a", "ª", "ä", "ae", "ã", "å", "ă", "ā",
        ];
        latin.sort_by(|a, b| c.compare(a, b));
        assert_eq!(
            latin,
            [
                "a", "ª", "á", "à", "â", "ä", "ă", "ā", "ã", "å", "ą", "ae", "æ", "b"
            ]
        );
        let ascending = [
            ("ab", "a-b"),
            ("a-b", "ac"),
            ("coop", "co-op"),
            ("co-op", "cop"),
            ("ab", "a'b"),
            ("a'b", "a-b"),
            ("a-bc", "ab-c"),
            ("a'-b", "a-'b"),
            ("a-b", "ab-"),
            ("a", "a-"),
            ("a b", "ab"),
            ("a_b", "ab"),
            ("a b", "a_b"),
            ("a!", "a1"),
            ("a1", "a10"),
            ("a10", "a2"),
            ("a b", "a\tb"),
            ("a b", "a\u{A0}b"),
            ("a\u{2003}b", "a!b"),
            ("!", "\u{2192}"),
            ("\u{2192}", "0"),
            ("e", "é"),
            ("é", "f"),
            ("a", "á"),
            ("á", "à"),
            ("aá", "áa"),
            ("áa", "ab"),
            ("n", "ñ"),
            ("ñ", "o"),
            ("o", "ø"),
            ("ø", "p"),
            ("l", "ł"),
            ("ł", "m"),
            ("i", "ı"),
            ("sz", "ſ"),
            ("ſ", "t"),
            ("nz", "ŋ"),
            ("ŋ", "o"),
            ("tz", "ŧ"),
            ("z", "ω"),
            ("½", "1"),
            ("²", "3"),
            ("$", "€"),
            ("$", "£"),
            ("£", "¥"),
            ("±", "0"),
            ("ben.chen33@trailpost.example", "ben.chen339@inbox.example"),
        ];
        for (a, b) in ascending {
            assert!(c.compare(a, b).is_lt(), "{a:?} < {b:?}");
        }
        // Equal for the engine (only the case level and the code units tell them apart).
        let levels = |s: &str| {
            let mut k = Vec::new();
            c.sort_key(s, &mut k);
            let ends: Vec<usize> = k
                .iter()
                .enumerate()
                .filter(|(_, w)| **w == 0)
                .map(|(i, _)| i)
                .collect();
            k.truncate(ends.get(2).copied().unwrap_or(k.len()));
            k
        };
        for (a, b) in [
            ("e\u{301}", "é"),
            ("ß", "ss"),
            ("æ", "ae"),
            ("Œ", "oe"),
            ("Ａ", "a"),
            ("a\u{AD}b", "ab"),
            ("Àb", "àb"),
        ] {
            assert_eq!(levels(a), levels(b), "{a:?} = {b:?}");
        }
    }
}
