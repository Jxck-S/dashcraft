//! Culture-aware parsers and text helpers (`pbi_locale`). The first byte picks
//! the culture, the rest is the text.
//!
//! Invariants: never panics; parsed dates and times are valid; numbers are
//! finite unless non-finite values are allowed; comparing a text with itself
//! is `Equal` and comparisons are antisymmetric.
#![no_main]

use std::cmp::Ordering;

use libfuzzer_sys::fuzz_target;
use pbi_locale::Culture;

fuzz_target!(|data: &[u8]| {
    let Some((&pick, rest)) = data.split_first() else {
        return;
    };
    let Ok(text) = std::str::from_utf8(rest) else {
        return;
    };
    let all = Culture::all();
    let Some(culture) = all.get(usize::from(pick) % all.len().max(1)).copied() else {
        return;
    };

    if let Some(v) = culture.parse_number(text, false) {
        assert!(
            v.is_finite(),
            "non-finite {v} from {text:?} in {}",
            culture.tag
        );
    }
    let _ = culture.parse_number(text, true);
    if let Some((y, m, d)) = culture.parse_date(text) {
        assert!(
            (1..=9999).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d),
            "invalid date {y}-{m}-{d} from {text:?} in {}",
            culture.tag
        );
    }
    if let Some((h, m, s, n)) = culture.parse_time(text) {
        assert!(
            h < 24 && m < 60 && s < 60 && n < 1_000_000_000,
            "invalid time {h}:{m}:{s}.{n} from {text:?} in {}",
            culture.tag
        );
    }

    let _ = culture.to_uppercase(text);
    let _ = culture.to_lowercase(text);
    let _ = culture.to_proper(text);
    let mid = text
        .char_indices()
        .map(|(i, _)| i)
        .nth(text.chars().count() / 2)
        .unwrap_or(text.len());
    let (a, b) = text.split_at(mid);
    for ignore_case in [false, true] {
        assert_eq!(
            culture.compare_str(text, text, ignore_case),
            Ordering::Equal
        );
        assert_eq!(
            culture.compare_str(a, b, ignore_case),
            culture.compare_str(b, a, ignore_case).reverse(),
            "asymmetric comparison of {a:?} and {b:?} in {}",
            culture.tag
        );
    }

    let digits: String = text.chars().filter(char::is_ascii_digit).take(64).collect();
    let _ = culture.group_digits(&digits, false);
    let _ = culture.group_digits(&digits, true);
    let _ = culture.format_currency(&digits, false, false);
    let _ = culture.format_currency(&digits, true, true);
    let _ = culture.format_percent(&digits);
});
