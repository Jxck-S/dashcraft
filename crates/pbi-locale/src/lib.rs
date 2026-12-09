//! Clean-room culture definitions and locale-aware formatting/parsing primitives
//! shared across Power BI formatting (`pbi-dax`), Power Query (`pbi-m`), and visuals (`pbi-render`).
//!
//! The tables are hand-written facts checked against Power BI Desktop's output, not generated
//! from CLDR, ICU or .NET sources; the operating system's locale is never read
//! (`docs/adr/0017-cultures-and-regional-settings.md`).

pub mod case;
mod data;
pub mod number;
pub mod parse;

/// Text placed before and after a formatted numeric value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Affix {
    pub prefix: &'static str,
    pub suffix: &'static str,
}

/// Numeric component ordering for short dates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateOrder {
    /// Month, Day, Year (`en-US`, invariant).
    Mdy,
    /// Day, Month, Year (`en-GB`, `fr-FR`, `de-DE`, `es-ES`, ...).
    Dmy,
    /// Year, Month, Day (`ja-JP`, `zh-CN`, `ko-KR`, `sv-SE`, `en-CA`).
    Ymd,
}

/// Currency layout for DAX (`FORMAT`) and Power Query (`Number.ToText(..., "C")`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CurrencyFormat {
    pub symbol: &'static str,
    pub positive: Affix,
    pub negative: Affix,
    pub pq_positive: Affix,
    pub pq_negative: Affix,
    pub digits: u8,
}

/// Date/time formatting patterns and localized names for one culture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateLocale {
    pub sep: &'static str,
    pub time_sep: &'static str,
    pub order: DateOrder,
    pub short_date: &'static str,
    pub long_date: &'static str,
    pub medium_date: &'static str,
    /// .NET short time (M's `"t"` and `"g"`); DAX `Short Time` is always 24-hour.
    pub short_time: &'static str,
    pub medium_time: &'static str,
    pub long_time: &'static str,
    pub month_day: &'static str,
    pub year_month: &'static str,
    pub am: &'static str,
    pub pm: &'static str,
    /// First day of the week (`0` = Sunday, `1` = Monday, `6` = Saturday).
    pub first_day: u8,
    /// True for East Asian locales whose VB `FORMAT` custom tokens (`mmm`, `dddd`) print English names.
    pub vb_english_custom_names: bool,
    pub months: &'static [&'static str; 12],
    pub months_abbr: &'static [&'static str; 12],
    pub months_genitive: Option<&'static [&'static str; 12]>,
    pub days: &'static [&'static str; 7],
    pub days_abbr: &'static [&'static str; 7],
}

/// One Power BI / .NET culture specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Culture {
    pub tag: &'static str,
    pub language: &'static str,
    pub decimal: char,
    pub group: char,
    /// South Asian grouping (`3` digits then groups of `2`, e.g. `12,34,567`).
    pub indian_grouping: bool,
    /// Minimum integer digits before visual grouping begins (`1` or `2`).
    pub min_grouping: u8,
    pub currency: CurrencyFormat,
    pub percent: Affix,
    /// Visual display unit suffixes for `[1e3, 1e6, 1e9, 1e12]`.
    pub units: &'static [&'static str; 4],
    pub date: DateLocale,
}

impl Culture {
    /// Returns the invariant culture (`""`).
    #[must_use]
    pub fn invariant() -> &'static Culture {
        &data::INVARIANT
    }

    /// Returns the `en-US` default culture.
    #[must_use]
    pub fn en_us() -> &'static Culture {
        &data::EN_US
    }

    /// Looks up a culture by tag (`_`/`-` normalized, case-insensitive) with region-to-language fallback.
    #[must_use]
    pub fn find(tag: &str) -> Option<&'static Culture> {
        data::find(tag)
    }

    /// Resolves `tag`: `""` / `"iv"` / `"invariant"` returns [`Self::invariant`], unknown tags fall back to [`Self::en_us`].
    #[must_use]
    pub fn get(tag: &str) -> &'static Culture {
        Self::find(tag).unwrap_or_else(Self::en_us)
    }

    /// Resolves a culture tag for DAX / model formatting where blank means `en-US`.
    #[must_use]
    pub fn for_dax(tag: &str) -> &'static Culture {
        let trimmed = tag.trim();
        if trimmed.is_empty() {
            Self::en_us()
        } else {
            Self::get(trimmed)
        }
    }

    /// All bundled non-invariant cultures.
    #[must_use]
    pub fn all() -> &'static [&'static Culture] {
        data::ALL
    }

    /// Localized month name (`month` is `1..=12`, clamped safely).
    #[must_use]
    pub fn month_name(&self, month: u32, genitive: bool) -> &'static str {
        let idx = month.saturating_sub(1).min(11) as usize;
        if genitive && let Some(g) = self.date.months_genitive {
            return g[idx];
        }
        self.date.months[idx]
    }

    /// Abbreviated month name (`month` is `1..=12`).
    #[must_use]
    pub fn month_abbr(&self, month: u32) -> &'static str {
        self.date.months_abbr[month.saturating_sub(1).min(11) as usize]
    }

    /// Localized weekday name (`sunday0` is `0..=6` with Sunday = 0).
    #[must_use]
    pub fn day_name(&self, sunday0: u32) -> &'static str {
        self.date.days[(sunday0 % 7) as usize]
    }

    /// Abbreviated weekday name (`sunday0` is `0..=6`).
    #[must_use]
    pub fn day_abbr(&self, sunday0: u32) -> &'static str {
        self.date.days_abbr[(sunday0 % 7) as usize]
    }

    /// Formats an integer digit string with this culture's grouping separator (`for_display` respects `min_grouping`).
    #[must_use]
    pub fn group_digits(&self, digits: &str, for_display: bool) -> String {
        number::group_digits(self, digits, for_display)
    }

    /// Wraps a currency magnitude in this culture's positive/negative layout (`for_pq` uses Power Query's .NET negative layout).
    #[must_use]
    pub fn format_currency(&self, digits: &str, negative: bool, for_pq: bool) -> String {
        number::format_currency(self, digits, negative, for_pq)
    }

    /// Wraps a percent magnitude in this culture's percent layout (e.g. `"25.0 %"` vs `"25.0%"`).
    #[must_use]
    pub fn format_percent(&self, signed_digits: &str) -> String {
        number::format_percent(self, signed_digits)
    }

    /// Parses a formatted numeric string using this culture's decimal/group/currency conventions.
    #[must_use]
    pub fn parse_number(&self, text: &str, allow_nonfinite: bool) -> Option<f64> {
        parse::parse_number(self, text, allow_nonfinite)
    }

    /// Parses a calendar date `(year, month, day)` using ISO-8601 first and then culture conventions.
    #[must_use]
    pub fn parse_date(&self, text: &str) -> Option<(i32, u32, u32)> {
        parse::parse_date(self, text)
    }

    /// Parses a time of day `(hour, minute, second, nanos)` respecting localized AM/PM designators.
    #[must_use]
    pub fn parse_time(&self, text: &str) -> Option<(u32, u32, u32, u32)> {
        parse::parse_time(self, text)
    }

    #[must_use]
    pub fn to_uppercase(&self, text: &str) -> String {
        case::to_uppercase(self, text)
    }

    #[must_use]
    pub fn to_lowercase(&self, text: &str) -> String {
        case::to_lowercase(self, text)
    }

    #[must_use]
    pub fn to_proper(&self, text: &str) -> String {
        case::to_proper(self, text)
    }

    #[must_use]
    pub fn compare_str(&self, a: &str, b: &str, ignore_case: bool) -> std::cmp::Ordering {
        case::compare_str(self, a, b, ignore_case)
    }
}
