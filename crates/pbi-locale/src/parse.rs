use crate::{Culture, DateOrder};

fn is_group_char(culture: &Culture, c: char) -> bool {
    if c == culture.group {
        return true;
    }
    // Space-grouped cultures frequently receive ASCII spaces or narrow NBSP in user inputs.
    matches!(culture.group, ' ' | '\u{a0}' | '\u{202f}') && matches!(c, ' ' | '\u{a0}' | '\u{202f}')
}

fn strip_currency<'a>(culture: &Culture, s: &'a str) -> &'a str {
    let sym = culture.currency.symbol;
    let mut cur = s.trim();
    for _ in 0..2 {
        let before = cur;
        for candidate in [sym, "\u{a4}"] {
            if let Some(rest) = cur.strip_prefix(candidate) {
                cur = rest.trim();
            } else if let Some(rest) = cur.strip_suffix(candidate) {
                cur = rest.trim();
            }
        }
        if cur == before {
            break;
        }
    }
    cur
}

fn valid_groups(groups: &[usize], indian_grouping: bool) -> bool {
    let Some((&first, rest)) = groups.split_first() else {
        return true;
    };
    if rest.is_empty() {
        return true;
    }
    let Some((&last, middle)) = rest.split_last() else {
        return true;
    };
    if last != 3 || first == 0 {
        return false;
    }
    if indian_grouping {
        first <= 3 && (middle.iter().all(|&len| len == 2) || middle.iter().all(|&len| len == 3))
    } else {
        first <= 3 && middle.iter().all(|&len| len == 3)
    }
}

/// Parses a formatted numeric string using `culture` rules (`allow_nonfinite` permits `NaN`/`Infinity`).
pub(crate) fn parse_number(culture: &Culture, text: &str, allow_nonfinite: bool) -> Option<f64> {
    let mut s = text.trim();
    if s.is_empty() {
        return None;
    }
    if s.eq_ignore_ascii_case("nan")
        || s.eq_ignore_ascii_case("infinity")
        || s.eq_ignore_ascii_case("+infinity")
        || s.eq_ignore_ascii_case("-infinity")
    {
        if !allow_nonfinite {
            return None;
        }
        return if s.eq_ignore_ascii_case("nan") {
            Some(f64::NAN)
        } else if s.starts_with('-') {
            Some(f64::NEG_INFINITY)
        } else {
            Some(f64::INFINITY)
        };
    }

    let mut negative = false;
    if let Some(inner) = s.strip_prefix('(').and_then(|r| r.strip_suffix(')')) {
        negative = true;
        s = inner.trim();
    }
    let (s_pct, is_percent) = if let Some(rest) = s.strip_suffix('%') {
        (rest.trim(), true)
    } else if let Some(rest) = s.strip_prefix('%') {
        (rest.trim(), true)
    } else {
        (s, false)
    };

    let mut clean = strip_currency(culture, s_pct);
    if let Some(rest) = clean.strip_prefix('-') {
        negative = !negative;
        clean = strip_currency(culture, rest);
    } else if let Some(rest) = clean.strip_prefix('+') {
        clean = strip_currency(culture, rest);
    } else if let Some(rest) = clean.strip_suffix('-') {
        negative = !negative;
        clean = strip_currency(culture, rest);
    }

    if clean.is_empty() {
        return None;
    }

    // Parse mantissa + optional scientific exponent (`e`/`E`).
    let (mantissa_raw, exp_part) = match clean.find(['e', 'E']) {
        Some(idx) => (&clean[..idx], Some(&clean[idx..])),
        None => (clean, None),
    };
    if !mantissa_raw.starts_with(|c: char| c.is_ascii_digit() || c == culture.decimal) {
        return None;
    }

    let mut out = String::with_capacity(clean.len() + 2);
    let mut seen_decimal = false;
    let mut seen_digit = false;
    let mut last_was_group = false;
    let mut int_groups = [0usize; 32];
    let mut group_count = 1usize;

    for ch in mantissa_raw.chars() {
        if ch.is_ascii_digit() {
            seen_digit = true;
            last_was_group = false;
            if !seen_decimal {
                int_groups[group_count - 1] += 1;
            }
            out.push(ch);
        } else if ch == culture.decimal {
            if seen_decimal || last_was_group {
                return None;
            }
            seen_decimal = true;
            out.push('.');
        } else if is_group_char(culture, ch) {
            if seen_decimal || !seen_digit || last_was_group || group_count == int_groups.len() {
                return None;
            }
            last_was_group = true;
            group_count += 1;
        } else {
            return None;
        }
    }

    if !seen_digit
        || last_was_group
        || !valid_groups(&int_groups[..group_count], culture.indian_grouping)
    {
        return None;
    }
    if let Some(exp) = exp_part {
        out.push_str(exp);
    }

    let mut val: f64 = out.parse().ok()?;
    if !allow_nonfinite && !val.is_finite() {
        return None;
    }
    if negative {
        val = -val;
    }
    if is_percent {
        val /= 100.0;
    }
    Some(val)
}

fn expand_two_digit_year(y: i32) -> i32 {
    if y <= 29 { 2000 + y } else { 1900 + y }
}

fn is_valid_ymd(y: i32, m: u32, d: u32) -> bool {
    if !(1..=9999).contains(&y) || !(1..=12).contains(&m) || d == 0 {
        return false;
    }
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let max_d = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    d <= max_d
}

fn month_from_name(culture: &Culture, token: &str) -> Option<u32> {
    let clean = token.trim().trim_end_matches('.');
    if clean.is_empty() {
        return None;
    }
    let search = |list: &[&str; 12]| {
        list.iter().position(|m| {
            let m_clean = m.trim_end_matches('.');
            m_clean.eq_ignore_ascii_case(clean)
                || culture.to_lowercase(m_clean) == culture.to_lowercase(clean)
        })
    };
    if let Some(idx) = search(culture.date.months)
        .or_else(|| search(culture.date.months_abbr))
        .or_else(|| culture.date.months_genitive.and_then(search))
    {
        return Some((idx + 1) as u32);
    }
    // Always allow English month names as secondary fallback (ISO/Power BI standard).
    let en = Culture::en_us();
    search(en.date.months)
        .or_else(|| search(en.date.months_abbr))
        .map(|idx| (idx + 1) as u32)
}

fn parse_cjk_date(s: &str) -> Option<(i32, u32, u32)> {
    let (y_str, rest) = s.split_once('年').or_else(|| s.split_once('년'))?;
    let (m_str, d_tail) = rest.split_once('月').or_else(|| rest.split_once('월'))?;
    let d_str = d_tail.split(['日', '일']).next()?.trim();
    let y: i32 = y_str.trim().parse().ok()?;
    let m: u32 = m_str.trim().parse().ok()?;
    let d: u32 = d_str.trim().parse().ok()?;
    is_valid_ymd(y, m, d).then_some((y, m, d))
}

fn strip_weekday_prefix<'a>(culture: &Culture, s: &'a str) -> &'a str {
    let Some((first, rest)) = s.split_once(',') else {
        return s;
    };
    let first_t = first.trim();
    let is_day = culture
        .date
        .days
        .iter()
        .chain(culture.date.days_abbr.iter())
        .chain(Culture::en_us().date.days.iter())
        .chain(Culture::en_us().date.days_abbr.iter())
        .any(|d| d.eq_ignore_ascii_case(first_t));
    if is_day { rest.trim() } else { s }
}

fn parse_ascii_u32(bytes: &[u8]) -> Option<u32> {
    if bytes.is_empty() || !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let mut acc = 0u32;
    for &b in bytes {
        acc = acc.checked_mul(10)?.checked_add(u32::from(b - b'0'))?;
    }
    Some(acc)
}

fn split_three_date_parts(s: &str) -> Option<[&str; 3]> {
    let mut parts = s.split(['/', '-', '.']).map(str::trim);
    let a = parts.next()?;
    let b = parts.next()?;
    let c = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    Some([a, b, c])
}

/// Parses a date `(year, month, day)` supporting ISO-8601, numeric `order`, CJK, and named months.
pub(crate) fn parse_date(culture: &Culture, text: &str) -> Option<(i32, u32, u32)> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Zero-allocation fast path for canonical ISO dates (`YYYY-MM-DD`, `YYYY/MM/DD`).
    let b = trimmed.as_bytes();
    if b.len() == 10
        && matches!(b[4], b'-' | b'/')
        && b[7] == b[4]
        && let (Some(y), Some(m), Some(d)) = (
            parse_ascii_u32(&b[..4]),
            parse_ascii_u32(&b[5..7]),
            parse_ascii_u32(&b[8..10]),
        )
    {
        return is_valid_ymd(y as i32, m, d).then_some((y as i32, m, d));
    }

    let s = if trimmed.contains(',') {
        strip_weekday_prefix(culture, trimmed)
    } else {
        trimmed
    };
    if s.is_empty() {
        return None;
    }
    if s.contains('年') || s.contains('년') {
        return parse_cjk_date(s);
    }
    if s.len() == 8
        && let Some(v) = parse_ascii_u32(s.as_bytes())
    {
        let y = (v / 10_000) as i32;
        let m = (v / 100) % 100;
        let d = v % 100;
        return is_valid_ymd(y, m, d).then_some((y, m, d));
    }

    // Unambiguous ISO-style leading 4-digit year (`YYYY-MM-DD`, `YYYY/MM/DD`, `YYYY.MM.DD`).
    if let Some(numeric_parts) = split_three_date_parts(s)
        && numeric_parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    {
        let a: i32 = numeric_parts[0].parse().ok()?;
        let b: i32 = numeric_parts[1].parse().ok()?;
        let c: i32 = numeric_parts[2].parse().ok()?;
        let (y, m, d) = if numeric_parts[0].len() == 4 {
            (a, b as u32, c as u32)
        } else {
            let expand = |raw: &str, v: i32| {
                if raw.len() <= 2 {
                    expand_two_digit_year(v)
                } else {
                    v
                }
            };
            match culture.date.order {
                DateOrder::Mdy => (expand(numeric_parts[2], c), a as u32, b as u32),
                DateOrder::Dmy => (expand(numeric_parts[2], c), b as u32, a as u32),
                DateOrder::Ymd => (expand(numeric_parts[0], a), b as u32, c as u32),
            }
        };
        return is_valid_ymd(y, m, d).then_some((y, m, d));
    }

    // Text-month forms (`15 mars 2024`, `15. Mai 2024`, `Mar 15, 2024`, `15 de marzo de 2024`).
    let tokens: Vec<&str> = s
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '-'))
        .map(|t| t.trim_matches('.').trim())
        .filter(|t| !t.is_empty() && !matches!(t.to_ascii_lowercase().as_str(), "de" | "den" | "г"))
        .collect();
    if tokens.len() != 3 {
        return None;
    }
    let mut month = None;
    let mut nums = Vec::new();
    for tok in &tokens {
        if let Some(m) = month_from_name(culture, tok)
            && month.is_none()
        {
            month = Some(m);
            continue;
        }
        nums.push((*tok, tok.parse::<i32>().ok()?));
    }
    let (Some(m), [n0, n1]) = (month, nums.as_slice()) else {
        return None;
    };
    let (y, d) = if n0.0.len() == 4 {
        (n0.1, n1.1 as u32)
    } else if n1.0.len() == 4 {
        (n1.1, n0.1 as u32)
    } else {
        match culture.date.order {
            DateOrder::Ymd => (expand_two_digit_year(n0.1), n1.1 as u32),
            DateOrder::Mdy | DateOrder::Dmy => (expand_two_digit_year(n1.1), n0.1 as u32),
        }
    };
    is_valid_ymd(y, m, d).then_some((y, m, d))
}

/// Parses `(hour, minute, second, nanos)` supporting `AM`/`PM` and culture time designators.
pub(crate) fn parse_time(culture: &Culture, text: &str) -> Option<(u32, u32, u32, u32)> {
    let mut s = text.trim();
    if s.is_empty() {
        return None;
    }
    let mut am = false;
    let mut pm = false;
    let mut check_marker = |marker: &str, is_pm: bool| -> bool {
        if marker.is_empty() {
            return false;
        }
        if s.len() >= marker.len() {
            let split_end = s.len().saturating_sub(marker.len());
            if let Some(tail) = s.get(split_end..)
                && tail.eq_ignore_ascii_case(marker)
            {
                s = s[..split_end].trim();
                if is_pm {
                    pm = true;
                } else {
                    am = true;
                }
                return true;
            }
            if let Some(head) = s.get(..marker.len())
                && head.eq_ignore_ascii_case(marker)
            {
                s = s[marker.len()..].trim();
                if is_pm {
                    pm = true;
                } else {
                    am = true;
                }
                return true;
            }
        }
        false
    };
    let _ = check_marker(culture.date.pm, true)
        || check_marker(culture.date.am, false)
        || check_marker("PM", true)
        || check_marker("AM", false)
        || check_marker("P", true)
        || check_marker("A", false);

    let sep = if s.contains(':') {
        ':'
    } else if culture.date.time_sep == "." && s.contains('.') {
        '.'
    } else {
        return None;
    };
    let parts: Vec<&str> = s.split(sep).collect();
    if !(2..=3).contains(&parts.len()) {
        return None;
    }
    let mut hh: u32 = parts[0].trim().parse().ok()?;
    let mm: u32 = parts[1].trim().parse().ok()?;
    let (ss, nanos) = if let Some(sec_str) = parts.get(2) {
        let sec_str = sec_str.trim();
        let (int_s, frac_s) = sec_str
            .split_once(['.', culture.decimal])
            .unwrap_or((sec_str, ""));
        let ss: u32 = int_s.parse().ok()?;
        let mut frac = frac_s.chars().take(9).collect::<String>();
        while frac.len() < 9 {
            frac.push('0');
        }
        let nanos: u32 = if frac_s.is_empty() {
            0
        } else {
            frac.parse().ok()?
        };
        (ss, nanos)
    } else {
        (0, 0)
    };
    if pm && hh < 12 {
        hh += 12;
    } else if am && hh == 12 {
        hh = 0;
    }
    if hh >= 24 || mm >= 60 || ss >= 60 {
        return None;
    }
    Some((hh, mm, ss, nanos))
}
