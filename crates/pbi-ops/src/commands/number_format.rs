//! Number and date formats of measures and columns as Power BI Desktop's
//! Formatting group (Measure tools, Column tools) and the Format section of
//! its Properties pane set them: a preset (General, Whole number, Decimal
//! number, Currency, Percentage, Scientific, a date/time format), the
//! currency, the thousands separator and the decimal places.
//!
//! [`build`] turns a [`FormatSpec`] into the format string Desktop writes and
//! the `PBI_FormatHint` annotation it records with it; [`describe`] reads a
//! format string (and hint) back into those controls, `custom` when it is
//! none of them. Format strings use the invariant separators (`,` thousands,
//! `.` decimal) whatever the culture; a currency's symbol and layout are the
//! culture's (the hint's `currencyCulture`), as in `pbi-locale`, with the
//! symbol escaped character by character as Desktop escapes `$` (`\$`).

use pbi_model::{Annotation, DataType};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{BASE, SINCE_0_6_0};
use crate::command::{Category, Command, CommandMeta};
use crate::ctx::Ctx;
use crate::error::OpError;
use crate::workspace::Workspace;

/// The annotation Desktop records a format's preset in.
pub const FORMAT_HINT: &str = "PBI_FormatHint";

/// The most decimal places a format takes.
pub const MAX_DECIMALS: u8 = 15;

/// A preset of Desktop's Format dropdown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum FormatKind {
    /// No format string (`PBI_FormatHint {"isGeneralNumber":true}`).
    General,
    /// `0`, `#,0`.
    WholeNumber,
    /// `0.00`, `#,0.00`.
    DecimalNumber,
    /// `\$#,0.00;(\$#,0.00);\$#,0.00` and the like, per currency culture.
    Currency,
    /// `0.00%`, `#,0.00%`.
    Percentage,
    /// `0.00E+000`.
    Scientific,
    /// A date or time format (`Long Date`, `yyyy-mm-dd`, …).
    DateTime,
    /// Any other format string.
    Custom,
}

impl FormatKind {
    fn label(self) -> &'static str {
        match self {
            FormatKind::General => "General",
            FormatKind::WholeNumber => "Whole number",
            FormatKind::DecimalNumber => "Decimal number",
            FormatKind::Currency => "Currency",
            FormatKind::Percentage => "Percentage",
            FormatKind::Scientific => "Scientific",
            FormatKind::DateTime => "Date/time",
            FormatKind::Custom => "Custom",
        }
    }

    fn is_numeric(self) -> bool {
        matches!(
            self,
            FormatKind::WholeNumber
                | FormatKind::DecimalNumber
                | FormatKind::Currency
                | FormatKind::Percentage
                | FormatKind::Scientific
        )
    }
}

const KINDS: [FormatKind; 8] = [
    FormatKind::General,
    FormatKind::WholeNumber,
    FormatKind::DecimalNumber,
    FormatKind::Currency,
    FormatKind::Percentage,
    FormatKind::Scientific,
    FormatKind::DateTime,
    FormatKind::Custom,
];

/// A format chosen with Desktop's Formatting controls.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FormatSpec {
    pub kind: FormatKind,
    /// Decimal places (0–15) of `decimalNumber`, `currency`, `percentage`
    /// and `scientific`; 2 when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u8>,
    /// The thousands separator of `wholeNumber`, `decimalNumber`, `currency`
    /// and `percentage`; on for `currency` and off otherwise when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thousands: Option<bool>,
    /// The currency's culture (`en-US`, `de-DE`, …; `model.format.catalog`
    /// lists them); `en-US` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    /// The format string of `dateTime` and `custom`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format_string: Option<String>,
}

/// A format string and the `PBI_FormatHint` that go together; `None` clears
/// (removes) either.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltFormat {
    pub format_string: Option<String>,
    pub hint: Option<String>,
}

/// A format read back into Desktop's controls.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FormatDescription {
    pub kind: FormatKind,
    /// Decimal places of a number format; absent for `general`, `dateTime`
    /// and `custom`, and for a currency with Desktop's automatic decimals
    /// (`#,0.###############`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u8>,
    /// Whether a number format has the thousands separator.
    pub thousands: bool,
    /// The culture of a currency format.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    /// The format string (absent for no format string).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format_string: Option<String>,
    /// The `PBI_FormatHint` annotation's JSON.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format_hint: Option<String>,
}

/// A currency of the Currency dropdown: its culture's symbol and layout.
struct Currency {
    tag: &'static str,
    language: &'static str,
    symbol: &'static str,
    positive: (&'static str, &'static str),
    negative: (&'static str, &'static str),
}

const fn currency(
    tag: &'static str,
    language: &'static str,
    symbol: &'static str,
    positive: (&'static str, &'static str),
    negative: (&'static str, &'static str),
) -> Currency {
    Currency {
        tag,
        language,
        symbol,
        positive,
        negative,
    }
}

/// The cultures `pbi-locale` has, with its currency layouts. A format
/// string matching several (`\$#,0.00`) is described as the first one's.
const CURRENCIES: &[Currency] = &[
    currency(
        "en-US",
        "English (United States)",
        "$",
        ("$", ""),
        ("($", ")"),
    ),
    currency(
        "en-GB",
        "English (United Kingdom)",
        "£",
        ("£", ""),
        ("-£", ""),
    ),
    currency("en-AU", "English (Australia)", "$", ("$", ""), ("-$", "")),
    currency("en-CA", "English (Canada)", "$", ("$", ""), ("-$", "")),
    currency("en-NZ", "English (New Zealand)", "$", ("$", ""), ("-$", "")),
    currency("en-SG", "English (Singapore)", "$", ("$", ""), ("($", ")")),
    currency("en-IN", "English (India)", "₹", ("₹ ", ""), ("₹ -", "")),
    currency("en-IE", "English (Ireland)", "€", ("€", ""), ("-€", "")),
    currency(
        "en-ZA",
        "English (South Africa)",
        "R",
        ("R", ""),
        ("R-", ""),
    ),
    currency("de-DE", "German (Germany)", "€", ("", " €"), ("-", " €")),
    currency("de-AT", "German (Austria)", "€", ("€ ", ""), ("-€ ", "")),
    currency(
        "de-CH",
        "German (Switzerland)",
        "CHF",
        ("CHF ", ""),
        ("CHF-", ""),
    ),
    currency("fr-FR", "French (France)", "€", ("", " €"), ("-", " €")),
    currency("fr-BE", "French (Belgium)", "€", ("", " €"), ("-", " €")),
    currency("fr-CA", "French (Canada)", "$", ("", " $"), ("-", " $")),
    currency(
        "fr-CH",
        "French (Switzerland)",
        "CHF",
        ("CHF ", ""),
        ("CHF-", ""),
    ),
    currency("es-ES", "Spanish (Spain)", "€", ("", " €"), ("-", " €")),
    currency("es-MX", "Spanish (Mexico)", "$", ("$", ""), ("-$", "")),
    currency("es-AR", "Spanish (Argentina)", "$", ("$ ", ""), ("-$ ", "")),
    currency("es-CO", "Spanish (Colombia)", "$", ("$ ", ""), ("-$ ", "")),
    currency("es-CL", "Spanish (Chile)", "$", ("$", ""), ("-$", "")),
    currency("it-IT", "Italian (Italy)", "€", ("€ ", ""), ("-€ ", "")),
    currency(
        "it-CH",
        "Italian (Switzerland)",
        "CHF",
        ("CHF ", ""),
        ("CHF-", ""),
    ),
    currency("nl-NL", "Dutch (Netherlands)", "€", ("€ ", ""), ("€ -", "")),
    currency("nl-BE", "Dutch (Belgium)", "€", ("€ ", ""), ("-€ ", "")),
    currency(
        "pt-BR",
        "Portuguese (Brazil)",
        "R$",
        ("R$ ", ""),
        ("-R$ ", ""),
    ),
    currency(
        "pt-PT",
        "Portuguese (Portugal)",
        "€",
        ("", " €"),
        ("-", " €"),
    ),
    currency("sv-SE", "Swedish (Sweden)", "kr", ("", " kr"), ("-", " kr")),
    currency(
        "da-DK",
        "Danish (Denmark)",
        "kr.",
        ("", " kr."),
        ("-", " kr."),
    ),
    currency(
        "nb-NO",
        "Norwegian Bokmål (Norway)",
        "kr",
        ("kr ", ""),
        ("kr -", ""),
    ),
    currency("fi-FI", "Finnish (Finland)", "€", ("", " €"), ("-", " €")),
    currency("pl-PL", "Polish (Poland)", "zł", ("", " zł"), ("-", " zł")),
    currency("ru-RU", "Russian (Russia)", "₽", ("", " ₽"), ("-", " ₽")),
    currency("cs-CZ", "Czech (Czechia)", "Kč", ("", " Kč"), ("-", " Kč")),
    currency("ja-JP", "Japanese (Japan)", "¥", ("¥", ""), ("-¥", "")),
    currency("zh-CN", "Chinese (China)", "¥", ("¥", ""), ("¥-", "")),
    currency(
        "zh-TW",
        "Chinese (Taiwan)",
        "NT$",
        ("NT$", ""),
        ("-NT$", ""),
    ),
    currency("ko-KR", "Korean (Korea)", "₩", ("₩", ""), ("-₩", "")),
    currency("tr-TR", "Turkish (Türkiye)", "₺", ("₺", ""), ("-₺", "")),
];

fn find_currency(tag: &str) -> Option<&'static Currency> {
    CURRENCIES.iter().find(|c| c.tag.eq_ignore_ascii_case(tag))
}

/// A date/time format of the Format dropdown and how it shows 14 March
/// 2001 13:30:55.
struct DateTimeFormat {
    format_string: &'static str,
    sample: &'static str,
    date: bool,
    time: bool,
}

const fn date_time(
    format_string: &'static str,
    sample: &'static str,
    date: bool,
    time: bool,
) -> DateTimeFormat {
    DateTimeFormat {
        format_string,
        sample,
        date,
        time,
    }
}

const DATE_TIME_FORMATS: &[DateTimeFormat] = &[
    date_time("General Date", "3/14/2001 1:30:55 PM", true, true),
    date_time("Long Date", "Wednesday, March 14, 2001", true, false),
    date_time("Short Date", "3/14/2001", true, false),
    date_time("m/d/yyyy", "3/14/2001", true, false),
    date_time("m/d/yy", "3/14/01", true, false),
    date_time("mm/dd/yy", "03/14/01", true, false),
    date_time("mm/dd/yyyy", "03/14/2001", true, false),
    date_time("yy/mm/dd", "01/03/14", true, false),
    date_time("yyyy-mm-dd", "2001-03-14", true, false),
    date_time("dd-mmm-yy", "14-Mar-01", true, false),
    date_time(
        "dddd, mmmm d, yyyy",
        "Wednesday, March 14, 2001",
        true,
        false,
    ),
    date_time("mmmm d, yyyy", "March 14, 2001", true, false),
    date_time("d mmmm yyyy", "14 March 2001", true, false),
    date_time("mmmm yyyy", "March 2001", true, false),
    date_time("m/d/yyyy h:nn AM/PM", "3/14/2001 1:30 PM", true, true),
    date_time("yyyy-mm-dd hh:nn:ss", "2001-03-14 13:30:55", true, true),
    date_time("Long Time", "1:30:55 PM", false, true),
    date_time("h:nn AM/PM", "1:30 PM", false, true),
    date_time("hh:nn:ss", "13:30:55", false, true),
    date_time("hh:nn", "13:30", false, true),
];

fn is_date_time_format(format_string: &str) -> bool {
    DATE_TIME_FORMATS
        .iter()
        .any(|f| f.format_string.eq_ignore_ascii_case(format_string))
}

/// `#,0.00` / `0.00`; `None` decimals is Desktop's automatic
/// `#,0.###############`.
fn number_core(thousands: bool, decimals: Option<u8>) -> String {
    let mut core = if thousands { "#,0" } else { "0" }.to_owned();
    match decimals {
        Some(0) => {}
        Some(d) => {
            core.push('.');
            core.extend(std::iter::repeat_n('0', usize::from(d)));
        }
        None => {
            core.push('.');
            core.extend(std::iter::repeat_n('#', usize::from(MAX_DECIMALS)));
        }
    }
    core
}

/// A currency symbol in a format string: each character escaped (Desktop's
/// `\$`), the layout's spaces, signs and parentheses as they are.
fn escape_affix(affix: &str) -> String {
    let mut out = String::new();
    for c in affix.chars() {
        if !matches!(c, ' ' | '-' | '(' | ')') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn currency_format(c: &Currency, thousands: bool, decimals: Option<u8>) -> String {
    let core = number_core(thousands, decimals);
    let section = |(prefix, suffix): (&str, &str)| {
        format!("{}{core}{}", escape_affix(prefix), escape_affix(suffix))
    };
    let positive = section(c.positive);
    format!("{positive};{};{positive}", section(c.negative))
}

fn hint_json(value: serde_json::Value) -> String {
    value.to_string()
}

fn check_decimals(decimals: Option<u8>) -> Result<u8, OpError> {
    let d = decimals.unwrap_or(2);
    if d > MAX_DECIMALS {
        return Err(OpError::invalid_params(format!(
            "decimals is {d}; a format has at most {MAX_DECIMALS} decimal places"
        )));
    }
    Ok(d)
}

/// The format string and hint of `spec`.
pub fn build(spec: &FormatSpec) -> Result<BuiltFormat, OpError> {
    let thousands = spec.thousands;
    if spec.format_string.is_some()
        && !matches!(spec.kind, FormatKind::DateTime | FormatKind::Custom)
    {
        return Err(OpError::invalid_params(
            "formatString applies to the dateTime and custom kinds only",
        ));
    }
    if spec.currency.is_some() && spec.kind != FormatKind::Currency {
        return Err(OpError::invalid_params(
            "currency applies to the currency kind only",
        ));
    }
    let number = |s: String| BuiltFormat {
        format_string: Some(s),
        hint: None,
    };
    Ok(match spec.kind {
        FormatKind::General => BuiltFormat {
            format_string: None,
            hint: Some(hint_json(serde_json::json!({"isGeneralNumber": true}))),
        },
        FormatKind::WholeNumber => {
            if spec.decimals.is_some_and(|d| d > 0) {
                return Err(OpError::invalid_params(
                    "a whole number has no decimal places; use decimalNumber",
                ));
            }
            number(number_core(thousands.unwrap_or(false), Some(0)))
        }
        FormatKind::DecimalNumber => {
            let d = check_decimals(spec.decimals)?;
            number(number_core(thousands.unwrap_or(false), Some(d)))
        }
        FormatKind::Percentage => {
            let d = check_decimals(spec.decimals)?;
            number(format!(
                "{}%",
                number_core(thousands.unwrap_or(false), Some(d))
            ))
        }
        FormatKind::Scientific => {
            if thousands == Some(true) {
                return Err(OpError::invalid_params(
                    "a scientific format has no thousands separator",
                ));
            }
            let d = check_decimals(spec.decimals)?;
            number(format!("{}E+000", number_core(false, Some(d))))
        }
        FormatKind::Currency => {
            let tag = spec.currency.as_deref().unwrap_or("en-US");
            let c = find_currency(tag).ok_or_else(|| {
                OpError::invalid_params(format!(
                    "no currency for culture '{tag}'; model.format.catalog lists them"
                ))
            })?;
            let d = check_decimals(spec.decimals)?;
            BuiltFormat {
                format_string: Some(currency_format(c, thousands.unwrap_or(true), Some(d))),
                hint: Some(hint_json(serde_json::json!({"currencyCulture": c.tag}))),
            }
        }
        FormatKind::DateTime | FormatKind::Custom => {
            if spec.decimals.is_some() || thousands.is_some() {
                return Err(OpError::invalid_params(
                    "decimals and thousands apply to number formats only",
                ));
            }
            let Some(s) = spec
                .format_string
                .as_deref()
                .filter(|s| !s.trim().is_empty())
            else {
                return Err(OpError::invalid_params(format!(
                    "the {} kind needs formatString",
                    if spec.kind == FormatKind::DateTime {
                        "dateTime"
                    } else {
                        "custom"
                    }
                )));
            };
            number(s.to_owned())
        }
    })
}

/// Whether `kind` fits a column of `data_type` (Desktop offers number
/// formats for numbers, date/time formats for dates).
pub fn check_kind_for(kind: FormatKind, data_type: &DataType) -> Result<(), OpError> {
    let numeric = data_type.is_numeric();
    let date = matches!(data_type, DataType::DateTime);
    let ok = match kind {
        FormatKind::General | FormatKind::Custom => true,
        FormatKind::DateTime => date,
        k if k.is_numeric() => numeric,
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err(OpError::invalid_params(format!(
            "a {} format does not apply to a column of type {}",
            kind.label(),
            data_type.as_str()
        )))
    }
}

/// `annotations` with the `PBI_FormatHint` set to `hint` (in place, else
/// last) or removed.
pub fn with_hint(annotations: &[Annotation], hint: Option<&str>) -> Vec<Annotation> {
    let mut out = annotations.to_vec();
    let at = out
        .iter()
        .position(|a| a.name.eq_ignore_ascii_case(FORMAT_HINT));
    match (at, hint) {
        (Some(i), Some(h)) => {
            if let Some(a) = out.get_mut(i) {
                h.clone_into(&mut a.value);
            }
        }
        (Some(i), None) => {
            out.remove(i);
        }
        (None, Some(h)) => out.push(Annotation::new(FORMAT_HINT, h)),
        (None, None) => {}
    }
    out
}

/// A format string without escapes and quotes: what it displays around the
/// number placeholders.
fn unescaped(format_string: &str) -> String {
    let mut out = String::new();
    let mut chars = format_string.chars();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        match c {
            '"' => quoted = !quoted,
            '\\' if !quoted => out.extend(chars.next()),
            c => out.push(c),
        }
    }
    out
}

/// `(thousands, decimals)` of a plain number core (`#,0.00`); `None`
/// decimals for `.###############`.
fn parse_core(core: &str) -> Option<(bool, Option<u8>)> {
    let (thousands, rest) = match core.strip_prefix("#,0") {
        Some(rest) => (true, rest),
        None => (false, core.strip_prefix('0')?),
    };
    if rest.is_empty() {
        return Some((thousands, Some(0)));
    }
    let fraction = rest.strip_prefix('.')?;
    let n = u8::try_from(fraction.len()).ok()?;
    if n == 0 || n > MAX_DECIMALS {
        return None;
    }
    if fraction.chars().all(|c| c == '0') {
        Some((thousands, Some(n)))
    } else if n == MAX_DECIMALS && fraction.chars().all(|c| c == '#') {
        Some((thousands, None))
    } else {
        None
    }
}

/// The number core of a currency format's first section: from the first
/// unescaped `#` or `0` to the last placeholder.
fn currency_core(format_string: &str) -> Option<(bool, Option<u8>)> {
    let first = format_string.split(';').next()?;
    let mut start = None;
    let mut escaped = false;
    for (i, c) in first.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == '#' || c == '0' {
            start = Some(i);
            break;
        }
    }
    let rest = first.get(start?..)?;
    let end = rest
        .find(|c: char| !matches!(c, '#' | '0' | ',' | '.'))
        .unwrap_or(rest.len());
    parse_core(rest.get(..end)?)
}

/// The currency culture `format_string` is a currency format of, the
/// hint's culture first.
fn currency_of(
    format_string: &str,
    hinted: Option<&str>,
) -> Option<(&'static Currency, bool, Option<u8>)> {
    let (thousands, decimals) = currency_core(format_string)?;
    let target = unescaped(format_string);
    let matches = |c: &Currency| {
        let built = currency_format(c, thousands, decimals);
        let positive = built.split(';').next().unwrap_or_default();
        unescaped(&built) == target || unescaped(positive) == target
    };
    let hinted = hinted.and_then(find_currency);
    hinted
        .into_iter()
        .chain(CURRENCIES.iter())
        .find(|c| matches(c))
        .map(|c| (c, thousands, decimals))
}

/// The controls of a format string and its `PBI_FormatHint`.
#[must_use]
pub fn describe_annotated(
    format_string: Option<&str>,
    annotations: &[Annotation],
) -> FormatDescription {
    let hint = annotations
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(FORMAT_HINT))
        .map(|a| a.value.as_str());
    describe(format_string, hint)
}

/// The controls of a format string and its `PBI_FormatHint`.
#[must_use]
pub fn describe(format_string: Option<&str>, hint: Option<&str>) -> FormatDescription {
    let format_string = format_string.filter(|s| !s.trim().is_empty());
    let mut out = FormatDescription {
        kind: FormatKind::General,
        decimals: None,
        thousands: false,
        currency: None,
        format_string: format_string.map(str::to_owned),
        format_hint: hint.map(str::to_owned),
    };
    let Some(s) = format_string else {
        return out;
    };
    if is_date_time_format(s) {
        out.kind = FormatKind::DateTime;
        return out;
    }
    let plain = if let Some(core) = s.strip_suffix('%') {
        parse_core(core).map(|p| (FormatKind::Percentage, p))
    } else if let Some(core) = s.strip_suffix("E+000") {
        parse_core(core)
            .filter(|(thousands, _)| !thousands)
            .map(|p| (FormatKind::Scientific, p))
    } else {
        parse_core(s).map(|(t, d)| {
            let kind = if d == Some(0) {
                FormatKind::WholeNumber
            } else {
                FormatKind::DecimalNumber
            };
            (kind, (t, d))
        })
    };
    if let Some((kind, (thousands, decimals @ Some(_)))) = plain {
        out.kind = kind;
        out.thousands = thousands;
        out.decimals = decimals;
        return out;
    }
    let hinted = hint
        .and_then(|h| serde_json::from_str::<serde_json::Value>(h).ok())
        .and_then(|v| v.get("currencyCulture")?.as_str().map(str::to_owned));
    if let Some((c, thousands, decimals)) = currency_of(s, hinted.as_deref()) {
        out.kind = FormatKind::Currency;
        out.thousands = thousands;
        out.decimals = decimals;
        out.currency = Some(c.tag.to_owned());
        return out;
    }
    out.kind = FormatKind::Custom;
    out
}

/// `model.format.catalog`.
#[derive(Debug)]
pub struct ModelFormatCatalog;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NumberFormatCatalogParams {}

/// A preset of the Format dropdown.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FormatKindOut {
    pub kind: FormatKind,
    /// Desktop's name (`Whole number`).
    pub label: String,
    /// The column data types it applies to (measures take every kind).
    pub data_types: Vec<String>,
}

/// A currency of the Currency dropdown.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CurrencyOut {
    /// The culture (`de-DE`), the `currency` of a format.
    pub tag: String,
    /// `€ German (Germany)`.
    pub label: String,
    pub symbol: String,
    /// How 123 shows (`123 €`).
    pub example: String,
    /// The format string with 2 decimal places and the thousands separator.
    pub format_string: String,
}

/// A date/time format of the Format dropdown.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DateTimeFormatOut {
    pub format_string: String,
    /// How 14 March 2001 13:30:55 shows (en-US).
    pub sample: String,
    /// Whether it shows the date.
    pub date: bool,
    /// Whether it shows the time.
    pub time: bool,
}

/// Result of `model.format.catalog`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct NumberFormatCatalogOut {
    pub kinds: Vec<FormatKindOut>,
    pub currencies: Vec<CurrencyOut>,
    pub date_time_formats: Vec<DateTimeFormatOut>,
    /// The most decimal places a format takes.
    pub max_decimals: u8,
}

impl Command for ModelFormatCatalog {
    type Params = NumberFormatCatalogParams;
    type Output = NumberFormatCatalogOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.format.catalog",
            title: "List format presets",
            summary: "Lists the presets, currencies and date/time formats of Desktop's Format controls for measures and columns.",
            category: Category::Inspect,
            since: SINCE_0_6_0,
            examples: &[("All presets", r#"{}"#)],
            ..BASE
        }
    }

    async fn run(_: &Workspace, _: Self::Params, _: &Ctx) -> Result<Self::Output, OpError> {
        let numbers = ["int64", "double", "decimal"];
        let kinds = KINDS
            .iter()
            .map(|&kind| FormatKindOut {
                kind,
                label: kind.label().to_owned(),
                data_types: match kind {
                    FormatKind::General | FormatKind::Custom => [
                        "string", "int64", "double", "decimal", "dateTime", "boolean",
                    ]
                    .to_vec(),
                    FormatKind::DateTime => vec!["dateTime"],
                    _ => numbers.to_vec(),
                }
                .into_iter()
                .map(str::to_owned)
                .collect(),
            })
            .collect();
        let currencies = CURRENCIES
            .iter()
            .map(|c| CurrencyOut {
                tag: c.tag.to_owned(),
                label: format!("{} {}", c.symbol, c.language),
                symbol: c.symbol.to_owned(),
                example: format!("{}123{}", c.positive.0, c.positive.1),
                format_string: currency_format(c, true, Some(2)),
            })
            .collect();
        let date_time_formats = DATE_TIME_FORMATS
            .iter()
            .map(|f| DateTimeFormatOut {
                format_string: f.format_string.to_owned(),
                sample: f.sample.to_owned(),
                date: f.date,
                time: f.time,
            })
            .collect();
        Ok(NumberFormatCatalogOut {
            kinds,
            currencies,
            date_time_formats,
            max_decimals: MAX_DECIMALS,
        })
    }
}

/// `model.format.describe`.
#[derive(Debug)]
pub struct ModelFormatDescribe;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FormatDescribeParams {
    /// A format string to read back into the controls.
    #[serde(default)]
    pub format_string: Option<String>,
    /// Its `PBI_FormatHint` annotation (`{"currencyCulture":"de-DE"}`).
    #[serde(default)]
    pub format_hint: Option<String>,
    /// Controls to build the format string of (instead of `formatString`).
    #[serde(default)]
    pub format: Option<FormatSpec>,
}

impl Command for ModelFormatDescribe {
    type Params = FormatDescribeParams;
    type Output = FormatDescription;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.format.describe",
            title: "Describe a format string",
            summary: "Reads a format string into Desktop's Format controls (preset, currency, thousands separator, decimal places), or builds the format string and PBI_FormatHint of such controls.",
            category: Category::Inspect,
            since: SINCE_0_6_0,
            examples: &[
                (
                    "Read a format string",
                    r##"{"formatString": "\\$#,0.00;(\\$#,0.00);\\$#,0.00"}"##,
                ),
                (
                    "Build a euro format",
                    r#"{"format": {"kind": "currency", "currency": "de-DE", "decimals": 0}}"#,
                ),
            ],
            ..BASE
        }
    }

    async fn run(_: &Workspace, params: Self::Params, _: &Ctx) -> Result<Self::Output, OpError> {
        match params.format {
            Some(spec) => {
                if params.format_string.is_some() || params.format_hint.is_some() {
                    return Err(OpError::invalid_params(
                        "give formatString (and formatHint) or format, not both",
                    ));
                }
                let built = build(&spec)?;
                Ok(describe(
                    built.format_string.as_deref(),
                    built.hint.as_deref(),
                ))
            }
            None => Ok(describe(
                params.format_string.as_deref(),
                params.format_hint.as_deref(),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(kind: FormatKind) -> FormatSpec {
        FormatSpec {
            kind,
            decimals: None,
            thousands: None,
            currency: None,
            format_string: None,
        }
    }

    #[test]
    fn every_currency_reads_back_as_itself() {
        for c in CURRENCIES {
            for decimals in [0, 2, 5] {
                for thousands in [true, false] {
                    let built = build(&FormatSpec {
                        decimals: Some(decimals),
                        thousands: Some(thousands),
                        currency: Some(c.tag.to_owned()),
                        ..spec(FormatKind::Currency)
                    })
                    .unwrap();
                    let d = describe(built.format_string.as_deref(), built.hint.as_deref());
                    assert_eq!(d.kind, FormatKind::Currency, "{}", c.tag);
                    assert_eq!(d.currency.as_deref(), Some(c.tag));
                    assert_eq!(d.decimals, Some(decimals));
                    assert_eq!(d.thousands, thousands);
                }
            }
        }
    }

    #[test]
    fn unescaped_and_single_section_currencies_are_recognized() {
        let d = describe(Some("#,0.00 €;-#,0.00 €;#,0.00 €"), None);
        assert_eq!(
            (d.kind, d.currency.as_deref()),
            (FormatKind::Currency, Some("de-DE"))
        );
        let d = describe(Some("\\$#,0.00"), Some(r#"{"currencyCulture":"en-US"}"#));
        assert_eq!(
            (d.kind, d.currency.as_deref(), d.decimals),
            (FormatKind::Currency, Some("en-US"), Some(2))
        );
        let d = describe(
            Some("\\$#,0;(\\$#,0);\\$#,0"),
            Some(r#"{"currencyCulture":"en-AU"}"#),
        );
        assert_eq!(d.currency.as_deref(), Some("en-US"));
    }
}
