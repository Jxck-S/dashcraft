use crate::Culture;

/// Formats integer `digits` using `culture`'s group separator (`for_display` skips 4-digit numbers when `min_grouping >= 2`).
pub(crate) fn group_digits(culture: &Culture, digits: &str, for_display: bool) -> String {
    let (sign, body) = match digits.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", digits),
    };
    let min_digits = if for_display && culture.min_grouping >= 2 {
        5
    } else {
        4
    };
    if body.len() < min_digits {
        return digits.to_owned();
    }
    let len = body.len();
    let mut out = String::with_capacity(digits.len() + len / 3);
    out.push_str(sign);
    for (idx, ch) in body.chars().enumerate() {
        let rem = len - idx;
        if idx > 0 {
            let split = if culture.indian_grouping {
                rem == 3 || (rem > 3 && (rem - 3).is_multiple_of(2))
            } else {
                rem.is_multiple_of(3)
            };
            if split {
                out.push(culture.group);
            }
        }
        out.push(ch);
    }
    out
}

pub(crate) fn format_currency(
    culture: &Culture,
    magnitude: &str,
    negative: bool,
    for_pq: bool,
) -> String {
    let affix = match (negative, for_pq) {
        (false, false) => culture.currency.positive,
        (true, false) => culture.currency.negative,
        (false, true) => culture.currency.pq_positive,
        (true, true) => culture.currency.pq_negative,
    };
    format!("{}{}{}", affix.prefix, magnitude, affix.suffix)
}

pub(crate) fn format_percent(culture: &Culture, signed_digits: &str) -> String {
    format!(
        "{}{}{}",
        culture.percent.prefix, signed_digits, culture.percent.suffix
    )
}
