// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! `Uri.*` and `Guid.From`: building, escaping, combining and splitting URIs as text. Nothing is
//! ever requested.

use std::fmt::Write as _;
use std::sync::Arc;

use super::Builder;
use super::args::{arg, items, req_record, req_text, text_arg};
use crate::eval::interp::{Interp, convert_error};
use crate::merror::MError;
use crate::value::{RecordValue, Value};

pub(super) fn register(b: &mut Builder) {
    b.func("Uri.BuildQueryString", &["query"], build_query_string);
    b.func("Uri.Combine", &["baseUri", "relativeUri"], combine);
    b.func("Uri.EscapeDataString", &["data"], escape_data_string);
    b.func("Uri.Parts", &["absoluteUri"], parts);
    b.func("Guid.From", &["value"], guid_from);
}

/// Percent-encodes everything except the RFC 3986 unreserved characters, as UTF-8.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// Decodes `%XX` escapes (invalid escapes and invalid UTF-8 are kept as they are).
fn unescape(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        let hex = |j: usize| bytes.get(j).and_then(|c| char::from(*c).to_digit(16));
        match (b, hex(i + 1), hex(i + 2)) {
            (b'%', Some(h), Some(l)) => {
                out.push(u8::try_from(h * 16 + l).unwrap_or(b'?'));
                i += 3;
            }
            _ => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_owned())
}

fn escape_data_string(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    Ok(match text_arg(args, 0, "")? {
        Some(t) => Value::text(escape(t)),
        None => Value::Null,
    })
}

fn build_query_string(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    let query = req_record(args, 0)?;
    let mut pairs = Vec::new();
    for (name, slot) in query.iter() {
        it.tick()?;
        let values = match slot.force(it)?.into_plain() {
            Value::List(l) => items(it, &l)?,
            v => vec![v],
        };
        for v in values {
            let Value::Text(t) = &v else {
                return Err(convert_error(&v, "Text"));
            };
            pairs.push(format!("{}={}", escape(name), escape(t)));
        }
    }
    let out = pairs.join("&");
    it.check_bytes(out.len())?;
    Ok(Value::text(out))
}

/// The components of a URI reference (RFC 3986, appendix B).
#[derive(Default)]
struct UriRef<'a> {
    scheme: Option<&'a str>,
    authority: Option<&'a str>,
    path: &'a str,
    query: Option<&'a str>,
    fragment: Option<&'a str>,
}

fn split_uri(s: &str) -> UriRef<'_> {
    let mut r = UriRef::default();
    let (rest, fragment) = match s.split_once('#') {
        Some((a, f)) => (a, Some(f)),
        None => (s, None),
    };
    r.fragment = fragment;
    let (rest, query) = match rest.split_once('?') {
        Some((a, q)) => (a, Some(q)),
        None => (rest, None),
    };
    r.query = query;
    let mut rest = rest;
    if let Some(colon) = rest.find(':') {
        let scheme = &rest[..colon];
        let valid = scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
        if valid && !rest[..colon].contains('/') {
            r.scheme = Some(scheme);
            rest = &rest[colon + 1..];
        }
    }
    if let Some(after) = rest.strip_prefix("//") {
        let end = after.find('/').unwrap_or(after.len());
        r.authority = Some(&after[..end]);
        rest = &after[end..];
    }
    r.path = rest;
    r
}

/// Removes `.` and `..` segments (RFC 3986, 5.2.4).
fn remove_dot_segments(path: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let absolute = path.starts_with('/');
    let segments: Vec<&str> = path.split('/').collect();
    let last = segments.len().saturating_sub(1);
    for (i, seg) in segments.iter().enumerate() {
        if i == 0 && absolute {
            continue;
        }
        match *seg {
            "." => {
                if i == last {
                    out.push("");
                }
            }
            ".." => {
                out.pop();
                if i == last {
                    out.push("");
                }
            }
            s => out.push(s),
        }
    }
    let joined = out.join("/");
    if absolute {
        format!("/{joined}")
    } else {
        joined
    }
}

fn recompose(
    scheme: &str,
    authority: Option<&str>,
    path: &str,
    query: Option<&str>,
    fragment: Option<&str>,
) -> String {
    let mut out = format!("{}:", scheme.to_ascii_lowercase());
    if let Some(a) = authority {
        out.push_str("//");
        out.push_str(&a.to_ascii_lowercase());
        if path.is_empty() {
            out.push('/');
        }
    }
    out.push_str(path);
    if let Some(q) = query {
        out.push('?');
        out.push_str(q);
    }
    if let Some(f) = fragment {
        out.push('#');
        out.push_str(f);
    }
    out
}

/// Whether the authority's host (without credentials and port) is a host name, an IPv4 address
/// or a bracketed IPv6 address.
fn valid_host(authority: &str) -> bool {
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    if let Some(v6) = host_port.strip_prefix('[') {
        return v6.split_once(']').is_some_and(|(addr, _)| {
            !addr.is_empty()
                && addr
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.')
        });
    }
    let host = host_port.split_once(':').map_or(host_port, |(h, _)| h);
    !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'~' | b'%'))
}

fn bad_hostname() -> MError {
    MError::data_format("Invalid URI: The hostname could not be parsed.")
}

/// `Uri.Combine`: resolves `relativeUri` against `baseUri` (RFC 3986, 5.2.2); a base without a
/// scheme is an `http` address.
fn combine(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let base_text = req_text(args, 0)?;
    let rel_text = req_text(args, 1)?;
    let with_scheme;
    let base_text = if split_uri(base_text).scheme.is_some() {
        base_text
    } else {
        with_scheme = format!("http://{}", base_text.trim());
        &with_scheme
    };
    let base = split_uri(base_text);
    let Some(scheme) = base.scheme else {
        return Err(bad_hostname());
    };
    if base.authority.is_some_and(|a| !valid_host(a)) {
        return Err(bad_hostname());
    }
    let rel = split_uri(rel_text);
    let out = if let Some(s) = rel.scheme {
        recompose(
            s,
            rel.authority,
            &remove_dot_segments(rel.path),
            rel.query,
            rel.fragment,
        )
    } else if rel.authority.is_some() {
        recompose(
            scheme,
            rel.authority,
            &remove_dot_segments(rel.path),
            rel.query,
            rel.fragment,
        )
    } else if rel.path.is_empty() {
        recompose(
            scheme,
            base.authority,
            base.path,
            rel.query.or(base.query),
            rel.fragment,
        )
    } else {
        let merged = if rel.path.starts_with('/') {
            rel.path.to_owned()
        } else if base.authority.is_some() && base.path.is_empty() {
            format!("/{}", rel.path)
        } else {
            let dir = base.path.rfind('/').map_or("", |i| &base.path[..=i]);
            format!("{dir}{}", rel.path)
        };
        recompose(
            scheme,
            base.authority,
            &remove_dot_segments(&merged),
            rel.query,
            rel.fragment,
        )
    };
    Ok(Value::text(out))
}

fn default_port(scheme: &str) -> f64 {
    match scheme {
        "http" | "ws" => 80.0,
        "https" | "wss" => 443.0,
        "ftp" => 21.0,
        _ => -1.0,
    }
}

/// The query of a URI as a record; a name given more than once gets the list of its values.
fn query_record(query: &str) -> Result<Value, MError> {
    let mut fields: Vec<(Arc<str>, Vec<Value>)> = Vec::new();
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let name: Arc<str> = unescape(name).into();
        let value = Value::text(unescape(value));
        match fields.iter_mut().find(|(n, _)| *n == name) {
            Some((_, values)) => values.push(value),
            None => fields.push((name, vec![value])),
        }
    }
    Ok(Value::Record(RecordValue::from_pairs(
        fields.into_iter().map(|(n, mut values)| {
            let v = if values.len() == 1 {
                values.pop().unwrap_or(Value::Null)
            } else {
                Value::list(values)
            };
            (n, v)
        }),
    )?))
}

/// `Uri.Parts`: the scheme, host, port, path, query, fragment and credentials of a URI (an
/// address without a scheme is read as `http`).
fn parts(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let text = req_text(args, 0)?.trim();
    let with_scheme;
    let source = if text.contains("://") {
        text
    } else {
        with_scheme = format!("http://{text}");
        &with_scheme
    };
    let u = split_uri(source);
    let (Some(scheme), Some(authority)) = (u.scheme, u.authority) else {
        return Err(MError::eval(
            "Expression.Error",
            "The value isn't an absolute URI.",
        ));
    };
    let scheme = scheme.to_ascii_lowercase();
    let (user_info, host_port) = match authority.rsplit_once('@') {
        Some((u, h)) => (u, h),
        None => ("", authority),
    };
    let (user, password) = user_info.split_once(':').unwrap_or((user_info, ""));
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) if !p.contains(']') => {
            let port = if p.is_empty() {
                default_port(&scheme)
            } else {
                p.parse::<u16>().map(f64::from).map_err(|_| {
                    MError::eval("Expression.Error", "The port of the URI is invalid.")
                })?
            };
            (h, port)
        }
        _ => (host_port, default_port(&scheme)),
    };
    if host.is_empty() {
        return Err(MError::eval(
            "Expression.Error",
            "The value isn't an absolute URI.",
        ));
    }
    let path = if u.path.is_empty() { "/" } else { u.path };
    Ok(Value::Record(RecordValue::from_pairs([
        ("Scheme", Value::text(scheme.as_str())),
        ("Host", Value::text(host.to_ascii_lowercase())),
        ("Port", Value::Number(port)),
        ("Path", Value::text(remove_dot_segments(path))),
        ("Query", query_record(u.query.unwrap_or(""))?),
        ("Fragment", Value::text(u.fragment.unwrap_or(""))),
        ("UserName", Value::text(unescape(user))),
        ("Password", Value::text(unescape(password))),
    ])?))
}

/// `Guid.From`: a GUID written as 32 hexadecimal digits, optionally with hyphens and in braces
/// or parentheses, or in .NET's `X` form (`{0x…,0x…,0x…,{0x…,…}}`), in the lower-case hyphenated
/// form; the empty text is `null`.
fn guid_from(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let t = match arg(args, 0) {
        Value::Null => return Ok(Value::Null),
        Value::Text(t) => t.clone(),
        other => return Err(convert_error(other, "Text")),
    };
    if t.is_empty() {
        return Ok(Value::Null);
    }
    let s = t.trim();
    let digits = guid_digits(s)
        .or_else(|| guid_x_digits(s))
        .ok_or_else(|| MError::data_format("We couldn't convert to a guid."))?;
    let d = digits.to_ascii_lowercase();
    Ok(Value::text(format!(
        "{}-{}-{}-{}-{}",
        &d[..8],
        &d[8..12],
        &d[12..16],
        &d[16..20],
        &d[20..]
    )))
}

/// The 32 digits of `N`, `D`, `B` and `P` forms.
fn guid_digits(s: &str) -> Option<String> {
    let inner = s
        .strip_prefix('{')
        .and_then(|x| x.strip_suffix('}'))
        .or_else(|| s.strip_prefix('(').and_then(|x| x.strip_suffix(')')))
        .unwrap_or(s);
    let digits: String = if inner.len() == 36 {
        let groups: Vec<&str> = inner.split('-').collect();
        let lengths: Vec<usize> = groups.iter().map(|g| g.len()).collect();
        if lengths != [8, 4, 4, 4, 12] {
            return None;
        }
        groups.concat()
    } else if inner.len() == 32 && inner.len() == s.len() {
        inner.to_owned()
    } else {
        return None;
    };
    digits
        .bytes()
        .all(|b| b.is_ascii_hexdigit())
        .then_some(digits)
}

/// The 32 digits of the `X` form: three hexadecimal numbers of up to 8, 4 and 4 digits, then
/// eight of up to 2 digits in braces, each with `0x`; white space is ignored.
fn guid_x_digits(s: &str) -> Option<String> {
    let compact: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    let inner = compact.strip_prefix('{')?.strip_suffix("}}")?;
    let (head, bytes) = inner.split_once(",{")?;
    let hex = |part: &str, width: usize| {
        let digits = part
            .strip_prefix("0x")
            .or_else(|| part.strip_prefix("0X"))?;
        (!digits.is_empty()
            && digits.len() <= width
            && digits.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| format!("{digits:0>width$}"))
    };
    let head: Vec<&str> = head.split(',').collect();
    let bytes: Vec<&str> = bytes.split(',').collect();
    let ([a, b, c], 8) = (head.as_slice(), bytes.len()) else {
        return None;
    };
    let mut out = format!("{}{}{}", hex(a, 8)?, hex(b, 4)?, hex(c, 4)?);
    for byte in bytes {
        out.push_str(&hex(byte, 2)?);
    }
    Some(out)
}
