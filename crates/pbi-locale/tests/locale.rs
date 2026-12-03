use std::collections::HashSet;

use pbi_locale::{Culture, DateOrder};

#[test]
fn resolves_exact_aliases_and_fallbacks() {
    assert_eq!(Culture::get("").tag, "");
    assert_eq!(Culture::get("iv").tag, "");
    assert_eq!(Culture::for_dax("").tag, "en-US");
    assert_eq!(Culture::get("FR_fr").tag, "fr-FR");
    assert_eq!(Culture::get("de").tag, "de-DE");
    assert_eq!(Culture::get("no").tag, "nb-NO");
    assert_eq!(Culture::get("zh-Hans").tag, "zh-CN");
    assert_eq!(Culture::get("zh-Hant").tag, "zh-TW");
    // Region unknown for a supported language falls back to language default.
    assert_eq!(Culture::get("de-LI").tag, "de-DE");
    // Unknown language falls back to en-US.
    assert_eq!(Culture::get("xx-YY").tag, "en-US");
    assert!(Culture::find("xx-YY").is_none());
}

#[test]
fn bundled_cultures_are_internally_consistent() {
    let mut tags = HashSet::new();
    for c in Culture::all() {
        assert!(!c.tag.is_empty());
        assert!(!c.language.is_empty());
        assert!(tags.insert(c.tag), "duplicate tag {}", c.tag);
        assert_ne!(c.decimal, c.group, "{}", c.tag);
        assert!(c.date.months.iter().all(|m| !m.is_empty()));
        assert!(c.date.months_abbr.iter().all(|m| !m.is_empty()));
        assert!(c.date.days.iter().all(|d| !d.is_empty()));
        assert!(c.date.days_abbr.iter().all(|d| !d.is_empty()));
        assert!(c.units.iter().all(|u| !u.is_empty()));
    }
    assert!(Culture::all().len() >= 30);
}

#[test]
fn formats_grouping_including_indian_and_display_min_grouping() {
    assert_eq!(
        Culture::get("en-US").group_digits("1234567", false),
        "1,234,567"
    );
    assert_eq!(
        Culture::get("de-DE").group_digits("1234567", false),
        "1.234.567"
    );
    assert_eq!(
        Culture::get("de-CH").group_digits("1234567", false),
        "1'234'567"
    );
    assert_eq!(
        Culture::get("en-IN").group_digits("1234567", false),
        "12,34,567"
    );
    assert_eq!(
        Culture::get("en-IN").group_digits("123456", false),
        "1,23,456"
    );
    assert_eq!(Culture::get("en-IN").group_digits("123", false), "123");
    // Spanish does not group 4-digit numbers in display mode (`min_grouping = 2`).
    assert_eq!(Culture::get("es-ES").group_digits("1234", true), "1234");
    assert_eq!(Culture::get("es-ES").group_digits("1234", false), "1.234");
    assert_eq!(Culture::get("es-ES").group_digits("12345", true), "12.345");
}

#[test]
fn parses_localized_numbers_and_rejects_malformed_inputs() {
    let de = Culture::get("de-DE");
    assert_eq!(de.parse_number("1.234,56", false), Some(1234.56));
    assert_eq!(de.parse_number("1.234,50 €", false), Some(1234.5));
    assert_eq!(de.parse_number("-12,5 %", false), Some(-0.125));
    assert_eq!(de.parse_number("(1.234,50 €)", false), Some(-1234.5));
    assert_eq!(de.parse_number("NaN", false), None);
    assert!(de.parse_number("NaN", true).is_some_and(f64::is_nan));

    let fr = Culture::get("fr-FR");
    assert_eq!(fr.parse_number("1 234,5", false), Some(1234.5));
    assert_eq!(fr.parse_number("1\u{a0}234,5", false), Some(1234.5));
    assert_eq!(fr.parse_number("1\u{202f}234,5", false), Some(1234.5));

    let us = Culture::get("en-US");
    assert_eq!(us.parse_number("$1,234.50", false), Some(1234.5));
    assert_eq!(us.parse_number("($42.25)", false), Some(-42.25));
    assert_eq!(us.parse_number("1,2.3", false), None);
    assert_eq!(de.parse_number("1,234.56", false), None);
    assert_eq!(de.parse_number("1.5", false), None);
    assert_eq!(us.parse_number("", false), None);

    let ind = Culture::get("en-IN");
    assert_eq!(
        ind.parse_number("₹ 12,34,567.89", false),
        Some(1_234_567.89)
    );
    assert_eq!(ind.parse_number("100,000.5", false), Some(100_000.5));
}

#[test]
fn parses_localized_dates_and_times() {
    let us = Culture::get("en-US");
    let gb = Culture::get("en-GB");
    let de = Culture::get("de-DE");
    let fr = Culture::get("fr-FR");
    let ru = Culture::get("ru-RU");
    let ja = Culture::get("ja-JP");

    assert_eq!(us.date.order, DateOrder::Mdy);
    assert_eq!(gb.date.order, DateOrder::Dmy);
    assert_eq!(ja.date.order, DateOrder::Ymd);

    // ISO always wins regardless of culture.
    assert_eq!(fr.parse_date("2024-03-15"), Some((2024, 3, 15)));
    assert_eq!(us.parse_date("3/15/2024"), Some((2024, 3, 15)));
    assert_eq!(gb.parse_date("15/03/2024"), Some((2024, 3, 15)));
    assert_eq!(de.parse_date("15.03.2024"), Some((2024, 3, 15)));
    assert_eq!(fr.parse_date("15 mars 2024"), Some((2024, 3, 15)));
    assert_eq!(de.parse_date("15. Mai 2024"), Some((2024, 5, 15)));
    assert_eq!(ru.parse_date("15 мая 2024"), Some((2024, 5, 15)));
    assert_eq!(ja.parse_date("2024年3月15日"), Some((2024, 3, 15)));
    assert_eq!(us.parse_date("Mar 15, 2024"), Some((2024, 3, 15)));

    assert_eq!(us.parse_time("1:45:30 PM"), Some((13, 45, 30, 0)));
    assert_eq!(de.parse_time("13:45:30"), Some((13, 45, 30, 0)));
}

#[test]
fn turkish_casing_and_culture_comparison() {
    let tr = Culture::get("tr-TR");
    assert_eq!(tr.to_uppercase("izmir"), "İZMİR");
    assert_eq!(tr.to_uppercase("ısparta"), "ISPARTA");
    assert_eq!(tr.to_lowercase("İZMİR"), "izmir");
    assert_eq!(tr.to_lowercase("ISPARTA"), "ısparta");
    assert_eq!(tr.to_proper("istanbul ısparta"), "İstanbul Isparta");
    assert_eq!(
        tr.compare_str("İZMİR", "izmir", true),
        std::cmp::Ordering::Equal
    );

    let us = Culture::get("en-US");
    assert_eq!(us.to_uppercase("istanbul"), "ISTANBUL");
    assert_eq!(us.to_lowercase("ISTANBUL"), "istanbul");
    assert_eq!(us.to_proper("hello world"), "Hello World");
}
