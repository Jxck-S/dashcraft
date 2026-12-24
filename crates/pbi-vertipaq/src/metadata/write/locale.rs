// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
// Source: crates/locale/src/lcid.rs, crates/locale/src/calendar.rs

//! Small locale helpers the writer needs: the LCID of a culture name (`ColumnStorage.Locale`)
//! and the civil date of a day number (OLE dates in nested JSON).

/// Culture names and their LCID, from the public table of [MS-LCID] (Windows Language Code
/// Identifier Reference). The first culture of a language is the one its other regions fall
/// back to.
const LCIDS: &[(&str, u32)] = &[
    ("en-US", 1033),
    ("en-GB", 2057),
    ("en-AU", 3081),
    ("en-CA", 4105),
    ("en-NZ", 5129),
    ("en-IE", 6153),
    ("en-ZA", 7177),
    ("en-IN", 16393),
    ("en-SG", 18441),
    ("fr-FR", 1036),
    ("fr-BE", 2060),
    ("fr-CA", 3084),
    ("fr-CH", 4108),
    ("fr-LU", 5132),
    ("de-DE", 1031),
    ("de-CH", 2055),
    ("de-AT", 3079),
    ("de-LU", 4103),
    ("es-ES", 3082),
    ("es-MX", 2058),
    ("es-CO", 9226),
    ("es-AR", 11274),
    ("it-IT", 1040),
    ("it-CH", 2064),
    ("nl-NL", 1043),
    ("nl-BE", 2067),
    ("pt-BR", 1046),
    ("pt-PT", 2070),
    ("sv-SE", 1053),
    ("da-DK", 1030),
    ("nb-NO", 1044),
    ("nn-NO", 2068),
    ("fi-FI", 1035),
    ("is-IS", 1039),
    ("pl-PL", 1045),
    ("cs-CZ", 1029),
    ("sk-SK", 1051),
    ("hu-HU", 1038),
    ("ro-RO", 1048),
    ("bg-BG", 1026),
    ("hr-HR", 1050),
    ("sl-SI", 1060),
    ("sr-Latn-RS", 9242),
    ("lt-LT", 1063),
    ("lv-LV", 1062),
    ("et-EE", 1061),
    ("ru-RU", 1049),
    ("uk-UA", 1058),
    ("el-GR", 1032),
    ("tr-TR", 1055),
    ("az-Latn-AZ", 1068),
    ("ca-ES", 1027),
    ("ja-JP", 1041),
    ("ko-KR", 1042),
    ("zh-CN", 2052),
    ("zh-TW", 1028),
    ("id-ID", 1057),
    ("ms-MY", 1086),
    ("vi-VN", 1066),
    ("hi-IN", 1081),
    ("eu-ES", 1069),
    ("gl-ES", 1110),
    ("kk-KZ", 1087),
    ("sr-Cyrl-RS", 10266),
    ("th-TH", 1054),
];

/// The LCID of a culture name (`fr-FR`, any case), else of the first listed culture of its
/// language and script (`fr-MC` as `fr-FR`, `sr-Cyrl-ME` as `sr-Cyrl-RS`); `None` for a
/// language not listed.
pub(crate) fn lcid(culture: &str) -> Option<u32> {
    let name = culture.trim().replace('_', "-");
    let language = |s: &str| s.split('-').next().unwrap_or("").to_ascii_lowercase();
    let mine = language(&name);
    LCIDS
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(&name))
        .or_else(|| LCIDS.iter().find(|(n, _)| same_script(n, &name)))
        .or_else(|| LCIDS.iter().find(|(n, _)| language(n) == mine))
        .map(|&(_, l)| l)
}

fn same_script(a: &str, b: &str) -> bool {
    let script = |s: &str| {
        let mut parts = s.split('-');
        let language = parts.next().unwrap_or("").to_ascii_lowercase();
        parts
            .next()
            .filter(|p| p.len() == 4)
            .map(|p| (language, p.to_ascii_lowercase()))
    };
    script(a).is_some_and(|x| script(b) == Some(x))
}

/// (year, month 1–12, day 1–31) of a Unix day number (proleptic Gregorian calendar; the
/// public-domain days-to-civil algorithm). Saturates far outside any representable date.
pub(crate) fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z.clamp(-(1 << 40), 1 << 40) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lcids_and_dates() {
        assert_eq!(lcid("en-US"), Some(1033));
        assert_eq!(lcid("FR_mc"), Some(1036));
        assert_eq!(lcid("sr-Cyrl-ME"), Some(10266));
        assert_eq!(lcid("xx-YY"), None);
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19_723), (2024, 1, 1));
        assert_eq!(civil_from_days(-25_569), (1899, 12, 30));
        assert_eq!(civil_from_days(i64::MIN).1, civil_from_days(-(1 << 40)).1);
    }
}
