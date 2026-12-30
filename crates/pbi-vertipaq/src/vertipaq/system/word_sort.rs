//! The text order of the engine's case-insensitive collation (a "word sort"), as observed.
//!
//! Observed black-box from Power BI Desktop 2.161's engine (ADR-0011): `ORDER BY` over
//! `UNICHAR` values, and comparisons of short strings, for U+0009–U+017F, the combining
//! diacritical marks, the general punctuation and the currency signs (`FORMAT-NOTES.md`
//! §7.9). Texts compare level by level:
//!
//! 1. primary weights: blanks, then symbols, then digits, then letters, case and accents
//!    ignored (`ß` = `ss`, `æ` = `ae`); apostrophes, hyphens and dashes have none;
//! 2. accents, left to right (`e` < `é` < `è`; `é` = `e` + U+0301);
//! 3. apostrophes, hyphens and dashes, by position, then kind (`ab` < `a'b` < `a-b` <
//!    `ab-` < `ac`);
//! 4. case, lowercase first (the engine compares case-insensitively; this only orders
//!    texts that are otherwise equal).
//!
//! Characters outside the observed ranges keep their category (blank, symbol, digit,
//! letter) and are ordered by code point after the observed ones of that category.

use std::collections::HashMap;
use std::sync::OnceLock;

/// Primary classes of blank characters, in order; the characters of one string share a
/// primary weight and are ordered by their position in it.
const BLANKS: &[&str] = &[
    " \u{202F}",
    "\u{A0}",
    "\t",
    "\n",
    "\r",
    "\u{2028}",
    "\u{2029}",
];

/// Primary classes of symbols, in order (as [`BLANKS`]). U+0080–U+009F come after them.
const SYMBOLS: &[&str] = &[
    "\u{2055}\u{2056}\u{2058}\u{2059}\u{205A}\u{205B}",
    "!\u{203C}\u{2049}",
    "\"\u{204D}",
    "\u{204E}",
    "#\u{2057}",
    "\u{2054}",
    "$\u{2052}",
    "\u{2050}",
    "%\u{204F}",
    "\u{204C}",
    "&\u{204B}",
    "(",
    ")",
    "*\u{2051}",
    ",",
    ".\u{2024}",
    "/",
    ":",
    ";",
    "?\u{2047}\u{2048}",
    "@",
    "[\u{2045}",
    "\\",
    "]\u{2046}",
    "^",
    "_",
    "`",
    "{",
    "|",
    "}",
    "~",
    "\u{A1}",
    "\u{A6}",
    "\u{A8}",
    "\u{AF}",
    "\u{B4}",
    "\u{B8}",
    "\u{BF}",
    "\u{2016}",
    "\u{2017}",
    "\u{2018}",
    "\u{2019}",
    "\u{201A}",
    "\u{201B}",
    "\u{201C}",
    "\u{201D}",
    "\u{201E}",
    "\u{201F}",
    "\u{2032}\u{2033}\u{2036}\u{2034}\u{2037}",
    "\u{2035}",
    "\u{2038}\u{204A}",
    "\u{2039}\u{2053}",
    "\u{203A}",
    "\u{203D}",
    "\u{203E}",
    "\u{203F}",
    "\u{A2}",
    "\u{A3}",
    "\u{A4}",
    "\u{A5}",
    "\u{20B1}",
    "\u{20A0}",
    "\u{20A3}",
    "\u{20A4}",
    "\u{20A5}\u{20AD}",
    "\u{20A6}",
    "\u{20A7}",
    "\u{20A8}",
    "\u{20A9}",
    "\u{20AF}",
    "\u{20B0}",
    "\u{20AE}",
    "\u{20A2}",
    "\u{20AC}",
    "\u{20A1}",
    "\u{20B2}",
    "\u{20B3}",
    "\u{20B4}",
    "\u{20B5}",
    "\u{20AA}",
    "\u{20AB}",
    "+",
    "\u{2044}",
    "<",
    "=",
    ">",
    "\u{B1}",
    "\u{AB}",
    "\u{BB}",
    "\u{D7}",
    "\u{F7}",
    "\u{A7}",
    "\u{A9}",
    "\u{AC}",
    "\u{AE}",
    "\u{B0}",
    "\u{B5}",
    "\u{B6}",
    "\u{B7}",
    "\u{2025}",
    "\u{2026}",
    "\u{2020}",
    "\u{2021}",
    "\u{2022}",
    "\u{2023}",
    "\u{2030}\u{2031}",
    "\u{203B}",
    "\u{2040}",
    "\u{2041}",
    "\u{2042}",
    "\u{205C}",
    "\u{205D}",
    "\u{205E}",
];

/// Primary classes of digits, in order (as [`BLANKS`]).
const DIGITS: &[&str] = &[
    "0",
    "\u{BC}\u{BD}",
    "1\u{B9}",
    "2\u{B2}",
    "3\u{B3}\u{BE}",
    "4",
    "5",
    "6",
    "7",
    "8",
    "9",
];

/// Letters with a primary weight of their own, in order (lowercase).
const LETTERS: &str = "abcdefghijklmn\u{2116}\u{14B}opqrs\u{17F}t\u{2122}\u{167}uvwxyz";

/// Accented letters (lowercase): the base letter, the accented letters, and the combining
/// mark each one decomposes to (Unicode canonical decomposition), in the same order.
const ACCENTED: &[(char, &str, &str)] = &[
    (
        'a',
        "áàâäăāãåą",
        "\u{301}\u{300}\u{302}\u{308}\u{306}\u{304}\u{303}\u{30A}\u{328}",
    ),
    ('c', "ćċĉčç", "\u{301}\u{307}\u{302}\u{30C}\u{327}"),
    ('d', "ď", "\u{30C}"),
    (
        'e',
        "éèėêëěĕēę",
        "\u{301}\u{300}\u{307}\u{302}\u{308}\u{30C}\u{306}\u{304}\u{328}",
    ),
    ('g', "ġĝğģ", "\u{307}\u{302}\u{306}\u{327}"),
    ('h', "ĥ", "\u{302}"),
    (
        'i',
        "íìîïĭīĩį",
        "\u{301}\u{300}\u{302}\u{308}\u{306}\u{304}\u{303}\u{328}",
    ),
    ('j', "ĵ", "\u{302}"),
    ('k', "ķ", "\u{327}"),
    ('l', "ĺľļ", "\u{301}\u{30C}\u{327}"),
    ('n', "ńňñņ", "\u{301}\u{30C}\u{303}\u{327}"),
    (
        'o',
        "óòôöŏōõő",
        "\u{301}\u{300}\u{302}\u{308}\u{306}\u{304}\u{303}\u{30B}",
    ),
    ('r', "ŕřŗ", "\u{301}\u{30C}\u{327}"),
    ('s', "śŝšş", "\u{301}\u{302}\u{30C}\u{327}"),
    ('t', "ťţ", "\u{30C}\u{327}"),
    (
        'u',
        "úùûüŭūũůųű",
        "\u{301}\u{300}\u{302}\u{308}\u{306}\u{304}\u{303}\u{30A}\u{328}\u{30B}",
    ),
    ('w', "ŵ", "\u{302}"),
    ('y', "ýŷÿ", "\u{301}\u{302}\u{308}"),
    ('z', "źżž", "\u{301}\u{307}\u{30C}"),
];

/// Other forms of a letter without a canonical decomposition: the form, the letter, and
/// its accent weight, below every combining mark's.
const LETTER_FORMS: &[(char, char, u32)] = &[
    ('ª', 'a', 1),
    ('\u{363}', 'a', 2),
    ('\u{368}', 'c', 2),
    ('\u{369}', 'd', 2),
    ('\u{364}', 'e', 2),
    ('\u{212E}', 'e', 3),
    ('\u{36A}', 'h', 2),
    ('ı', 'i', 1),
    ('\u{365}', 'i', 2),
    ('ĸ', 'k', 1),
    ('\u{2113}', 'l', 1),
    ('\u{36B}', 'm', 2),
    ('º', 'o', 1),
    ('\u{366}', 'o', 2),
    ('\u{36C}', 'r', 2),
    ('\u{36D}', 't', 2),
    ('\u{367}', 'u', 2),
    ('\u{36E}', 'v', 2),
    ('\u{36F}', 'x', 2),
];

/// Letters with a stroke or a similar mark: the form, the letter, and the combining mark
/// whose accent weight places it where the engine does.
const MARKED_FORMS: &[(char, char, char)] = &[
    ('đ', 'd', '\u{335}'),
    ('ð', 'd', '\u{338}'),
    ('ħ', 'h', '\u{335}'),
    ('ŀ', 'l', '\u{307}'),
    ('ł', 'l', '\u{335}'),
    ('ŉ', 'n', '\u{335}'),
    ('ø', 'o', '\u{338}'),
];

/// Letters that sort as two letters.
const EXPANSIONS: &[(char, [char; 2])] = &[
    ('æ', ['a', 'e']),
    ('ĳ', ['i', 'j']),
    ('œ', ['o', 'e']),
    ('ß', ['s', 's']),
    ('þ', ['t', 'h']),
];

/// Combining marks (U+0300–U+0362) in accent order. A mark adds its weight to the accent of
/// the character before it.
const MARKS: &str = concat!(
    "\u{30D}\u{301}\u{300}\u{307}\u{302}\u{308}\u{30C}\u{306}\u{344}\u{35D}\u{304}\u{35E}",
    "\u{35F}\u{303}\u{360}\u{30A}\u{328}\u{327}\u{30B}\u{335}\u{336}\u{337}\u{338}\u{358}",
    "\u{359}\u{35A}\u{35B}\u{362}\u{35C}\u{305}\u{309}\u{30E}\u{30F}\u{310}\u{311}\u{361}",
    "\u{312}\u{313}\u{314}\u{315}\u{316}\u{317}\u{318}\u{319}\u{31A}\u{31B}\u{31C}\u{31D}",
    "\u{31E}\u{31F}\u{320}\u{321}\u{350}\u{322}\u{351}\u{323}\u{352}\u{324}\u{353}\u{325}",
    "\u{354}\u{326}\u{355}\u{329}\u{356}\u{32A}\u{357}\u{32B}\u{349}\u{32C}\u{34A}\u{32D}",
    "\u{34B}\u{32E}\u{34C}\u{32F}\u{34D}\u{330}\u{34E}\u{331}\u{332}\u{333}\u{334}\u{339}",
    "\u{33A}\u{33B}\u{33C}\u{33D}\u{33E}\u{33F}\u{340}\u{341}\u{346}\u{347}\u{348}\u{342}",
    "\u{343}\u{345}",
);

/// The accent weight of the first combining mark; [`LETTER_FORMS`] use the ones below.
const MARK_BASE: u32 = 8;

/// Characters without a primary weight that still order texts (level 3), in order.
const SPECIALS: &str = "\u{7F}'-\u{2010}\u{2011}\u{2027}\u{2043}\u{2012}\u{2013}\u{2014}\u{2015}";

/// Characters the engine ignores entirely (the control characters were not observable).
fn ignorable(c: char) -> bool {
    matches!(
        c,
        '\u{0}'..='\u{8}'
            | '\u{B}'
            | '\u{C}'
            | '\u{E}'..='\u{1F}'
            | '\u{AD}'
            | '\u{34F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{20B6}'..='\u{20C0}'
    )
}

/// Primary weight bands: the observed classes of a category, then the other characters of
/// that category by code point (below 2²¹).
const BAND_BLANK: u32 = 1 << 21;
const BAND_OTHER_BLANK: u32 = 2 << 21;
const BAND_SYMBOL: u32 = 3 << 21;
const BAND_OTHER_SYMBOL: u32 = 4 << 21;
const BAND_DIGIT: u32 = 5 << 21;
const BAND_OTHER_DIGIT: u32 = 6 << 21;
const BAND_LETTER: u32 = 7 << 21;
const BAND_OTHER_LETTER: u32 = 8 << 21;

#[derive(Debug, Clone, Copy)]
enum Weight {
    Ignorable,
    /// A level-3 weight.
    Special(u32),
    /// An accent added to the previous character.
    Mark(u32),
    Char {
        primary: u32,
        accent: u32,
    },
    Expansion([u32; 2]),
}

fn table() -> &'static HashMap<char, Weight> {
    static TABLE: OnceLock<HashMap<char, Weight>> = OnceLock::new();
    TABLE.get_or_init(build_table)
}

fn insert_classes(t: &mut HashMap<char, Weight>, band: u32, classes: &[&str]) {
    for (primary, class) in (band..).zip(classes) {
        for (accent, c) in (0..).zip(class.chars()) {
            t.insert(c, Weight::Char { primary, accent });
        }
    }
}

fn build_table() -> HashMap<char, Weight> {
    let mut t = HashMap::new();
    insert_classes(&mut t, BAND_BLANK, BLANKS);
    insert_classes(&mut t, BAND_SYMBOL, SYMBOLS);
    let c1 = BAND_SYMBOL.saturating_add(u32::try_from(SYMBOLS.len()).unwrap_or(u32::MAX));
    for (accent, c) in (0..).zip('\u{80}'..='\u{9F}') {
        t.insert(
            c,
            Weight::Char {
                primary: c1,
                accent,
            },
        );
    }
    insert_classes(&mut t, BAND_DIGIT, DIGITS);
    for (primary, c) in (BAND_LETTER..).zip(LETTERS.chars()) {
        t.insert(c, Weight::Char { primary, accent: 0 });
    }
    let letter = |c: char| (BAND_LETTER..).zip(LETTERS.chars()).find(|(_, l)| *l == c);
    for (weight, m) in (MARK_BASE..).zip(MARKS.chars()) {
        t.insert(m, Weight::Mark(weight));
    }
    let mark = |m: char| (MARK_BASE..).zip(MARKS.chars()).find(|(_, c)| *c == m);
    for (base, forms, marks) in ACCENTED {
        if let Some((primary, _)) = letter(*base) {
            for (c, m) in forms.chars().zip(marks.chars()) {
                if let Some((accent, _)) = mark(m) {
                    t.insert(c, Weight::Char { primary, accent });
                }
            }
        }
    }
    for (c, base, accent) in LETTER_FORMS {
        if let Some((primary, _)) = letter(*base) {
            t.insert(
                *c,
                Weight::Char {
                    primary,
                    accent: *accent,
                },
            );
        }
    }
    for (c, base, m) in MARKED_FORMS {
        if let (Some((primary, _)), Some((accent, _))) = (letter(*base), mark(*m)) {
            t.insert(*c, Weight::Char { primary, accent });
        }
    }
    for (c, [a, b]) in EXPANSIONS {
        if let (Some((a, _)), Some((b, _))) = (letter(*a), letter(*b)) {
            t.insert(*c, Weight::Expansion([a, b]));
        }
    }
    for (weight, c) in (1..).zip(SPECIALS.chars()) {
        t.insert(c, Weight::Special(weight));
    }
    t
}

/// The weight of a character outside the table: its category's band, by code point.
fn other(c: char) -> Weight {
    let band = if c.is_whitespace() {
        BAND_OTHER_BLANK
    } else if c.is_alphabetic() {
        BAND_OTHER_LETTER
    } else if c.is_numeric() {
        BAND_OTHER_DIGIT
    } else {
        BAND_OTHER_SYMBOL
    };
    Weight::Char {
        primary: band | u32::from(c),
        accent: 0,
    }
}

/// Calls `f` with the weights of `c`: uppercase letters weigh as their lowercase (`İ` as
/// `i` and U+0307), fullwidth ASCII as ASCII.
fn weights(c: char, table: &HashMap<char, Weight>, f: &mut impl FnMut(Weight)) {
    let c = match u32::from(c) {
        u @ 0xFF01..=0xFF5E => char::from_u32(u - 0xFEE0).unwrap_or(c),
        _ => c,
    };
    if ignorable(c) {
        return f(Weight::Ignorable);
    }
    if let Some(w) = table.get(&c) {
        return f(*w);
    }
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.len()) {
        (Some(l), 0) if l != c => weights(l, table, f),
        (Some(l), _) if l != c => {
            for l in std::iter::once(l).chain(lower) {
                f(table.get(&l).copied().unwrap_or_else(|| other(l)));
            }
        }
        _ => f(other(c)),
    }
}

/// Appends the weights that order `s` (levels 1 to 4, each ended by 0) to `out`.
pub(super) fn sort_key(s: &str, out: &mut Vec<u32>) {
    let table = table();
    // (primary, accent, case) per primary element; (position, weight) per special.
    let mut elements: Vec<(u32, u32, u32)> = Vec::new();
    let mut specials: Vec<(u32, u32)> = Vec::new();
    let special_count = u32::try_from(SPECIALS.chars().count()).unwrap_or(u32::MAX);
    for c in s.chars() {
        // Case level: lowercase (and uncased) characters before uppercase ones.
        let case = if c.is_uppercase() { 2 } else { 1 };
        weights(c, table, &mut |w| {
            let position = u32::try_from(elements.len())
                .unwrap_or(u32::MAX)
                .saturating_add(1);
            match w {
                Weight::Ignorable => {}
                Weight::Special(weight) => specials.push((position, weight)),
                Weight::Mark(weight) => match elements.last_mut() {
                    Some((_, accent, _)) => *accent = accent.saturating_add(weight),
                    // A mark with nothing before it orders after every special character.
                    None => specials.push((position, special_count.saturating_add(weight))),
                },
                Weight::Char { primary, accent } => elements.push((primary, accent, case)),
                Weight::Expansion(primaries) => {
                    elements.extend(primaries.into_iter().map(|p| (p, 0, case)));
                }
            }
        });
    }
    out.extend(elements.iter().map(|(p, _, _)| *p));
    out.push(0);
    out.extend(elements.iter().map(|(_, a, _)| a.saturating_add(1)));
    out.push(0);
    out.extend(specials.iter().flat_map(|(p, w)| [*p, *w]));
    out.push(0);
    out.extend(elements.iter().map(|(_, _, case)| *case));
}
