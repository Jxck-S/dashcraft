//! Number formatting for axes and data labels: display units (`Auto`, K,
//! M, bn, T), tick precision from the tick step, the measure's format
//! string (percent, currency prefix) through [`pbi_dax::format_value`].

use pbi_engine::Value;
use pbi_locale::Culture;

/// A display unit (`labelDisplayUnits`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisplayUnit {
    pub divisor: f64,
    pub suffix: &'static str,
    /// Picked from the values, not set in the report.
    pub automatic: bool,
    /// The step of the value axis that the unit belongs to.
    pub step: Option<f64>,
}

impl DisplayUnit {
    pub const NONE: DisplayUnit = DisplayUnit {
        divisor: 1.0,
        suffix: "",
        automatic: false,
        step: None,
    };

    /// The unit Power BI's `Auto` picks for values up to `max_abs`.
    pub fn auto(max_abs: f64) -> Self {
        let m = if max_abs.is_finite() {
            max_abs.abs()
        } else {
            0.0
        };
        let (divisor, suffix) = if m >= 1e12 {
            (1e12, "T")
        } else if m >= 1e9 {
            (1e9, "bn")
        } else if m >= 1e6 {
            (1e6, "M")
        } else if m >= 1e3 {
            (1e3, "K")
        } else {
            (1.0, "")
        };
        Self {
            divisor,
            suffix,
            automatic: true,
            step: None,
        }
    }

    /// From a `labelDisplayUnits` value: `0` (or missing) is `Auto`
    /// (`None` here), `1` none, `1000` K, `1000000` M, … .
    pub fn from_setting(v: Option<f64>) -> Option<Self> {
        let v = v.filter(|v| v.is_finite() && *v > 0.0)?;
        let unit = |divisor, suffix| {
            Some(Self {
                divisor,
                suffix,
                automatic: false,
                step: None,
            })
        };
        if v >= 1e12 {
            unit(1e12, "T")
        } else if v >= 1e9 {
            unit(1e9, "bn")
        } else if v >= 1e6 {
            unit(1e6, "M")
        } else if v >= 1e3 {
            unit(1e3, "K")
        } else {
            Some(Self::NONE)
        }
    }

    /// Localized unit suffix for `culture` (`K`/`M`/`bn`/`T`, `Tsd.`/`Mio.`, …).
    pub fn suffix_in(self, culture: &Culture) -> &'static str {
        if self.divisor >= 1e12 {
            culture.units[3]
        } else if self.divisor >= 1e9 {
            culture.units[2]
        } else if self.divisor >= 1e6 {
            culture.units[1]
        } else if self.divisor >= 1e3 {
            culture.units[0]
        } else {
            ""
        }
    }

    pub fn is_none(&self) -> bool {
        self.divisor == 1.0
    }
}

/// What a format string implies for axis/label numbers.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NumberStyle {
    /// Values are fractions shown as percentages.
    pub percent: bool,
    /// Literal prefix (currency symbol).
    pub prefix: String,
    /// Literal suffix (trailing currency symbol in locales such as `de-DE`).
    pub suffix: String,
    /// The format asks for thousands separators.
    pub grouped: bool,
    /// The format shows decimals.
    pub fractional: bool,
    /// How many decimals the format shows.
    pub decimals: usize,
    /// There is no format: charts then show as few decimals as a value needs.
    pub missing: bool,
    /// The format scales the value itself (`#,0.0,\K`): display units are left out.
    pub own_scale: bool,
}

impl NumberStyle {
    /// Reads the first section of a Power BI format string under `en-US`.
    pub fn from_format(format: Option<&str>) -> Self {
        Self::from_format_in(format, Culture::en_us())
    }

    /// Reads the first section of a Power BI format string under `culture`.
    pub fn from_format_in(format: Option<&str>, culture: &Culture) -> Self {
        let Some(fmt) = format.map(str::trim).filter(|f| !f.is_empty()) else {
            return Self {
                missing: true,
                ..Self::default()
            };
        };
        let lower = fmt.to_ascii_lowercase();
        if lower == "percent" {
            return Self {
                percent: true,
                ..Self::default()
            };
        }
        if lower == "currency" {
            return Self {
                percent: false,
                prefix: culture.currency.positive.prefix.to_owned(),
                suffix: culture.currency.positive.suffix.to_owned(),
                grouped: true,
                fractional: true,
                decimals: 2,
                ..Self::default()
            };
        }
        let section = first_section(fmt);
        let mut percent = false;
        let mut prefix = String::new();
        let mut suffix = String::new();
        let mut seen_digit = false;
        let mut pending_space = false;
        let mut chars = section.chars().peekable();
        let mut in_quotes = false;
        let mut grouped = false;
        let mut fractional = false;
        let mut decimals = 0;
        let mut own_scale = false;
        while let Some(c) = chars.next() {
            match c {
                '"' => in_quotes = !in_quotes,
                _ if in_quotes => {
                    if !seen_digit {
                        prefix.push(c);
                    } else if !percent {
                        if pending_space && suffix.is_empty() {
                            suffix.push(' ');
                        }
                        pending_space = false;
                        suffix.push(c);
                    }
                }
                '\\' => {
                    if let Some(n) = chars.next() {
                        if !seen_digit {
                            prefix.push(n);
                        } else if !percent {
                            if pending_space && suffix.is_empty() {
                                suffix.push(' ');
                            }
                            pending_space = false;
                            suffix.push(n);
                        }
                    }
                }
                '%' => percent = true,
                ',' => {
                    let mut rest = chars.clone().skip_while(|c| *c == ',');
                    if seen_digit && !matches!(rest.next(), Some('0' | '#')) {
                        own_scale = true;
                    } else {
                        grouped = true;
                    }
                }
                '.' => fractional = true,
                '0' | '#' => {
                    if pending_space && !seen_digit && !prefix.is_empty() {
                        prefix.push(' ');
                    }
                    seen_digit = true;
                    pending_space = false;
                    decimals += usize::from(fractional);
                }
                '$' | '€' | '£' | '¥' | '₹' | '₩' => {
                    if !seen_digit {
                        prefix.push(c);
                    } else if !percent {
                        if pending_space && suffix.is_empty() {
                            suffix.push(' ');
                        }
                        pending_space = false;
                        suffix.push(c);
                    }
                }
                ' ' if !percent => pending_space = true,
                _ => pending_space = false,
            }
        }
        let prefix = if prefix.chars().count() <= 4 {
            prefix.trim_start().to_owned()
        } else {
            String::new()
        };
        let suffix = if suffix.chars().count() <= 6 {
            suffix.trim_end().to_owned()
        } else {
            String::new()
        };
        Self {
            percent,
            prefix,
            suffix,
            grouped,
            fractional,
            decimals,
            missing: false,
            own_scale,
        }
    }
}

/// First `;` section of a format string (quotes and escapes respected).
fn first_section(fmt: &str) -> &str {
    let mut in_quotes = false;
    let mut escaped = false;
    for (i, c) in fmt.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' => escaped = true,
            '"' => in_quotes = !in_quotes,
            ';' if !in_quotes => return fmt.get(..i).unwrap_or(fmt),
            _ => {}
        }
    }
    fmt
}

/// Smallest number of decimals that shows `step` exactly (capped at 6).
pub fn decimals_for_step(step: f64) -> usize {
    if !step.is_finite() || step <= 0.0 {
        return 0;
    }
    for d in 0..=6 {
        let scaled = step * 10f64.powi(d);
        if (scaled - scaled.round()).abs() < 1e-6 * scaled.abs().max(1.0) {
            return d as usize;
        }
    }
    6
}

/// `v` with `decimals` decimals and `en-US` thousands separators (`-` sign).
pub fn group_number(v: f64, decimals: usize) -> String {
    group_number_in(v, decimals, Culture::en_us())
}

/// `v` with `decimals` decimals formatted under `culture`.
pub fn group_number_in(v: f64, decimals: usize, culture: &Culture) -> String {
    if !v.is_finite() {
        return String::new();
    }
    let v = round_half_up(v, decimals);
    let fmt = if decimals == 0 {
        "#,0".to_owned()
    } else {
        format!("#,0.{}", "0".repeat(decimals.min(10)))
    };
    let tag = if culture.tag.is_empty() {
        "iv"
    } else {
        culture.tag
    };
    pbi_dax::format_value(&Value::Double(v), Some(&fmt), tag)
}

/// Rounds halves away from zero, also where the binary value is just under the half.
fn round_half_up(v: f64, decimals: usize) -> f64 {
    let scale = 10f64.powi(decimals.min(10) as i32);
    let scaled = v * scale;
    if scaled.abs() < 1e15 {
        (scaled + scaled.signum() * scaled.abs() * 1e-12).round() / scale
    } else {
        v
    }
}

/// `v` with `decimals` decimals under `culture`, with thousands separators
/// only when `grouped`.
pub fn number_in(v: f64, decimals: usize, grouped: bool, culture: &Culture) -> String {
    if grouped {
        return group_number_in(v, decimals, culture);
    }
    let v = round_half_up(v, decimals);
    format!("{v:.decimals$}").replace('.', &culture.decimal.to_string())
}

/// A value-axis tick label under `en-US`.
pub fn tick_label(v: f64, step: f64, style: &NumberStyle, unit: Option<DisplayUnit>) -> String {
    tick_label_in(v, step, style, unit, Culture::en_us())
}

/// The unit an axis picks for ticks `step` apart: thousands from 1,000,
/// and each larger unit from a tenth of it, so ticks 100,000 apart read
/// `0.1M` and ticks 500 apart have no unit.
pub fn axis_unit(step: f64) -> DisplayUnit {
    let step = step.abs();
    let unit = DisplayUnit::auto(if step >= 1e4 { step * 10.0 } else { step });
    DisplayUnit {
        step: Some(step),
        ..unit
    }
}

/// A value-axis tick label formatted under `culture`.
pub fn tick_label_in(
    v: f64,
    step: f64,
    style: &NumberStyle,
    unit: Option<DisplayUnit>,
    culture: &Culture,
) -> String {
    if !v.is_finite() {
        return String::new();
    }
    if style.percent {
        let decimals = decimals_for_step(step * 100.0);
        return percent_text(v, decimals, style.grouped, culture);
    }
    let grouped = style.grouped || style.missing || unit.is_some();
    let unit = unit.unwrap_or_else(|| axis_unit(step));
    let decimals = decimals_for_step(step / unit.divisor);
    let body = number_in(
        v / unit.divisor,
        decimals,
        grouped || !unit.is_none(),
        culture,
    );
    with_affixes(style, &body, unit, culture)
}

fn unit_gap(culture: &Culture, unit_suffix: &str) -> &'static str {
    if unit_suffix.is_empty() || matches!(culture.language, "en" | "nl" | "ja" | "zh" | "ko") {
        ""
    } else {
        " "
    }
}

fn with_affixes(style: &NumberStyle, body: &str, unit: DisplayUnit, culture: &Culture) -> String {
    let unit_suffix = unit.suffix_in(culture);
    let gap = unit_gap(culture, unit_suffix);
    match body.strip_prefix('-') {
        Some(rest) if !style.prefix.is_empty() => {
            format!("-{}{rest}{gap}{unit_suffix}{}", style.prefix, style.suffix)
        }
        _ => format!("{}{body}{gap}{unit_suffix}{}", style.prefix, style.suffix),
    }
}

/// The value and text a data label shows: the highlighted ones while
/// another visual highlights the chart (`highlight_formatted` is `Some`;
/// nothing when the highlighted value is blank), else the value's.
pub fn shown_value<'a>(
    value: f64,
    formatted: &'a str,
    highlight: Option<f64>,
    highlight_formatted: Option<&'a str>,
) -> Option<(f64, &'a str)> {
    match highlight_formatted {
        Some(text) => highlight.map(|h| (h, text)),
        None => Some((value, formatted)),
    }
}

/// A data label under `en-US`.
pub fn data_label(
    v: f64,
    formatted: &str,
    max_abs: f64,
    style: &NumberStyle,
    unit: Option<DisplayUnit>,
    precision: Option<usize>,
) -> String {
    data_label_in(
        v,
        formatted,
        max_abs,
        style,
        unit,
        precision,
        Culture::en_us(),
    )
}

/// A data label: the DataView's formatted text unless a display unit
/// applies (`unit`, or `Auto` from `max_abs` ≥ 1000), then the scaled value
/// with `precision` decimals under `culture`. Without `precision` a value
/// scaled by an automatic unit has two decimals while the step of the axis,
/// or the largest value in a chart without one, is under one unit, one under
/// ten units and none above. Values under 10,000 asked for without decimals
/// keep all their digits instead of a unit.
pub fn data_label_in(
    v: f64,
    formatted: &str,
    max_abs: f64,
    style: &NumberStyle,
    unit: Option<DisplayUnit>,
    precision: Option<usize>,
    culture: &Culture,
) -> String {
    if !v.is_finite() || (style.own_scale && !formatted.is_empty()) {
        return formatted.to_owned();
    }
    let unit = unit.unwrap_or_else(|| {
        if precision == Some(0) && max_abs < 1e4 {
            DisplayUnit::NONE
        } else {
            DisplayUnit::auto(max_abs)
        }
    });
    if precision.is_none()
        && (unit.is_none() || style.percent)
        && !formatted.is_empty()
        && !style.missing
    {
        return formatted.to_owned();
    }
    if style.percent {
        return percent_in(v, precision.unwrap_or(0), culture);
    }
    let scaled = v / unit.divisor;
    let (decimals, trim) = match precision {
        Some(p) => (p.min(10), false),
        None if !unit.is_none() && unit.automatic => {
            let own = || max_abs / DisplayUnit::auto(max_abs).divisor.max(unit.divisor);
            let largest = unit.step.map_or_else(own, |step| step / unit.divisor);
            let decimals = usize::from(largest < 9.95) + usize::from(largest < 0.995);
            (decimals, false)
        }
        None if !unit.is_none() && !style.missing => (style.decimals.min(10), false),
        None if !unit.is_none() => (2, true),
        None => (significant_decimals(scaled, unit), true),
    };
    let grouped = style.grouped || (!unit.is_none() && (precision.is_some() || !style.missing));
    let body = number_in(scaled, decimals, grouped, culture);
    let body = if trim {
        without_zeros(&body, culture)
    } else {
        &body
    };
    with_affixes(style, body, unit, culture)
}

/// A data label of DashCraft's own visuals: three digits of a scaled value, so that close values
/// stay apart (`8.28K` and `8.34K`), where Power BI's follow the axis ([`data_label_in`]).
pub fn compact_label_in(
    v: f64,
    max_abs: f64,
    style: &NumberStyle,
    precision: Option<usize>,
    culture: &Culture,
) -> String {
    if precision.is_some() || style.percent || !v.is_finite() {
        return data_label_in(v, "", max_abs, style, None, precision, culture);
    }
    let unit = DisplayUnit::auto(max_abs);
    let scaled = v / unit.divisor;
    let body = group_number_in(scaled, significant_decimals(scaled, unit), culture);
    with_affixes(style, without_zeros(&body, culture), unit, culture)
}

/// Decimals that show about three digits; none for a whole number without a unit.
fn significant_decimals(scaled: f64, unit: DisplayUnit) -> usize {
    let a = scaled.abs();
    if (unit.is_none() && a.fract() == 0.0) || a >= 100.0 {
        0
    } else if a >= 10.0 {
        1
    } else {
        2
    }
}

/// `number` without zeros at the end of its decimals.
fn without_zeros<'a>(number: &'a str, culture: &Culture) -> &'a str {
    if number.contains(culture.decimal) {
        number
            .trim_end_matches('0')
            .trim_end_matches(culture.decimal)
    } else {
        number
    }
}

/// `share` (0–1) as a percentage with `decimals` decimals (`75.20%`) under `en-US`.
pub fn percent(share: f64, decimals: usize) -> String {
    percent_in(share, decimals, Culture::en_us())
}

/// `share` (0–1) as a percentage with `decimals` decimals formatted under `culture`.
pub fn percent_in(share: f64, decimals: usize, culture: &Culture) -> String {
    if !share.is_finite() {
        return String::new();
    }
    percent_text(share, decimals, true, culture)
}

/// `share` (0–1) as a percentage.
fn percent_text(share: f64, decimals: usize, grouped: bool, culture: &Culture) -> String {
    culture.format_percent(&number_in(share * 100.0, decimals, grouped, culture))
}

/// `share` as a percentage with at most `decimals` decimals, without zeros at
/// the end (`9.3%`, `50%`).
pub fn short_percent_in(share: f64, decimals: usize, culture: &Culture) -> String {
    if !share.is_finite() {
        return String::new();
    }
    let num = group_number_in(share * 100.0, decimals, culture);
    culture.format_percent(without_zeros(&num, culture))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_axis_without_a_format_has_thousands_separators_and_one_with_0_has_not() {
        let label = |format| tick_label(1500.0, 500.0, &NumberStyle::from_format(format), None);

        assert_eq!(label(None), "1,500");
        assert_eq!(label(Some("0")), "1500");
    }

    #[test]
    fn labels_of_own_visuals_keep_three_digits() {
        let style = NumberStyle::from_format(Some("#,0"));
        let label = |v: f64| compact_label_in(v, 12_000.0, &style, None, Culture::en_us());

        assert_eq!(label(8_280.0), "8.28K");
        assert_eq!(label(8_200.0), "8.2K");
        assert_eq!(label(11_640.0), "11.6K");
    }

    #[test]
    fn styles_from_format_strings() {
        assert!(NumberStyle::from_format(Some("0.0%;-0.0%;0.0%")).percent);
        assert!(!NumberStyle::from_format(Some("#,0")).percent);
        assert_eq!(NumberStyle::from_format(Some("\\$#,0.00")).prefix, "$");
        assert_eq!(NumberStyle::from_format(Some("$#,0")).prefix, "$");
        assert_eq!(NumberStyle::from_format(Some("Currency")).prefix, "$");
        assert_eq!(
            NumberStyle::from_format(None),
            NumberStyle {
                missing: true,
                ..NumberStyle::default()
            }
        );
        let grouped = NumberStyle::from_format(Some("#,0.0"));
        assert_eq!((grouped.grouped, grouped.own_scale), (true, false));
        for own in ["#,0.0,\\K", "0,,.0 \"M\"", "0,"] {
            assert!(NumberStyle::from_format(Some(own)).own_scale, "{own}");
        }
        assert!(!NumberStyle::from_format(Some("0,.0")).grouped);
    }

    #[test]
    fn data_labels() {
        let s = NumberStyle::default();
        assert_eq!(data_label(678.0, "678", 678.0, &s, None, None), "678");
        assert_eq!(data_label(1234.0, "1234", 5000.0, &s, None, None), "1.2K");
        assert_eq!(data_label(-25_000.0, "", 25_000.0, &s, None, None), "-25K");
        let usd = NumberStyle::from_format(Some("$#,0"));
        assert_eq!(data_label(-1500.0, "", 1500.0, &usd, None, None), "-$1.5K");
        assert_eq!(percent(0.752_04, 2), "75.20%");
        let own = NumberStyle::from_format(Some("#,0.0,\\K"));
        let unit = Some(DisplayUnit::auto(1830.0));
        assert_eq!(data_label(1830.0, "1.8K", 1830.0, &own, unit, None), "1.8K");
    }

    #[test]
    fn formats_across_cultures() {
        let de = pbi_locale::Culture::get("de-DE");
        let fr = pbi_locale::Culture::get("fr-FR");
        let gb = pbi_locale::Culture::get("en-GB");
        let ind = pbi_locale::Culture::get("en-IN");

        assert_eq!(group_number_in(1234.5, 1, de), "1.234,5");
        assert_eq!(group_number_in(1_234_567.0, 0, ind), "12,34,567");
        assert_eq!(group_number_in(1234.5, 1, fr), "1\u{a0}234,5");

        let de_cur = NumberStyle::from_format_in(Some("Currency"), de);
        let gb_cur = NumberStyle::from_format_in(Some("Currency"), gb);
        assert_eq!(de_cur.prefix, "");
        assert_eq!(de_cur.suffix, " €");
        assert_eq!(gb_cur.prefix, "£");
        assert_eq!(gb_cur.suffix, "");

        assert_eq!(
            data_label_in(
                1234.0,
                "1.234",
                1234.0,
                &NumberStyle::from_format_in(Some("#,0"), de),
                Some(DisplayUnit::NONE),
                Some(0),
                de
            ),
            "1.234"
        );
        assert_eq!(
            data_label_in(1_500_000.0, "", 1_500_000.0, &de_cur, None, None, de),
            "1,5 Mio. €"
        );
        assert_eq!(
            data_label_in(-1_500_000.0, "", 1_500_000.0, &de_cur, None, None, de),
            "-1,5 Mio. €"
        );
        assert_eq!(
            data_label_in(-1_500.0, "", 1_500.0, &gb_cur, None, None, gb),
            "-£1.5K"
        );
        assert_eq!(tick_label_in(1500.0, 500.0, &de_cur, None, de), "1.500 €");
        assert_eq!(
            tick_label_in(1500.0, 500.0, &de_cur, Some(DisplayUnit::auto(1500.0)), de),
            "1,5 Tsd. €"
        );
        assert_eq!(percent_in(0.752_04, 2, de), "75,20 %");
        assert_eq!(percent_in(0.752_04, 2, gb), "75.20%");
    }
}
