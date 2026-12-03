use std::cmp::Ordering;

use crate::Culture;

fn is_turkic(culture: &Culture) -> bool {
    matches!(culture.language, "tr" | "az")
}

pub(crate) fn to_uppercase(culture: &Culture, text: &str) -> String {
    if !is_turkic(culture) {
        return text.to_uppercase();
    }
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            'i' => out.push('İ'),
            'ı' => out.push('I'),
            _ => out.extend(c.to_uppercase()),
        }
    }
    out
}

pub(crate) fn to_lowercase(culture: &Culture, text: &str) -> String {
    if !is_turkic(culture) {
        return text.to_lowercase();
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            'I' => {
                if chars.peek() == Some(&'\u{0307}') {
                    let _ = chars.next();
                    out.push('i');
                } else {
                    out.push('ı');
                }
            }
            'İ' => out.push('i'),
            _ => out.extend(c.to_lowercase()),
        }
    }
    out
}

pub(crate) fn to_proper(culture: &Culture, text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut prev_letter = false;
    for c in text.chars() {
        let mut buf = [0u8; 4];
        let s = c.encode_utf8(&mut buf);
        if prev_letter {
            out.push_str(&to_lowercase(culture, s));
        } else {
            out.push_str(&to_uppercase(culture, s));
        }
        prev_letter = c.is_alphabetic();
    }
    out
}

pub(crate) fn compare_str(culture: &Culture, a: &str, b: &str, ignore_case: bool) -> Ordering {
    if ignore_case {
        to_lowercase(culture, a).cmp(&to_lowercase(culture, b))
    } else {
        a.cmp(b)
    }
}
