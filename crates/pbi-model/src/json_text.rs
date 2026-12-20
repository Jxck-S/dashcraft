//! Formatting-preserving edits of JSON text (a culture's linguistic
//! metadata, M11.8). A bounded parser records where every value, member
//! key and the whitespace between them sit; [`JsonText::rewrite`] writes a
//! new value back reusing the original text of every unchanged value and
//! member, so an edit of one entity leaves the rest of the text byte for
//! byte, and an edit undone by a later one gives the original text again.
//! New values are written in the text's own style (indent unit, newline,
//! colon spacing; compact when the text is on one line).

use std::collections::{HashMap, VecDeque};
use std::hash::{BuildHasher, Hash, Hasher, RandomState};

use serde_json::Value;

/// Largest text parsed (bytes).
pub(crate) const MAX_TEXT: usize = 32 << 20;
/// Deepest nesting parsed (serde_json's own limit is 128).
const MAX_DEPTH: usize = 127;
/// Most values parsed.
const MAX_NODES: usize = 4_000_000;

/// A byte range of the text.
#[derive(Debug, Clone, Copy)]
struct Span {
    start: usize,
    end: usize,
}

#[derive(Debug)]
enum Node {
    Object { span: Span, members: Vec<Member> },
    Array { span: Span, items: Vec<Item> },
    Scalar { span: Span },
}

impl Node {
    fn span(&self) -> Span {
        match self {
            Node::Object { span, .. } | Node::Array { span, .. } | Node::Scalar { span } => *span,
        }
    }
}

/// An object member: the whitespace before its key (`lead`), the key, the
/// colon with its whitespace, the value and the whitespace after it
/// (`tail`, up to the comma or the closing brace).
#[derive(Debug)]
struct Member {
    lead: Span,
    key: String,
    key_span: Span,
    colon: Span,
    value: Node,
    tail: Span,
}

/// An array item, with the whitespace around it as for [`Member`].
#[derive(Debug)]
struct Item {
    lead: Span,
    value: Node,
    tail: Span,
}

/// Parsed JSON text with the position of its values.
#[derive(Debug)]
pub(crate) struct JsonText<'a> {
    text: &'a str,
    root: Node,
    value: Value,
    style: Style,
}

/// How the text writes new values.
#[derive(Debug, Clone)]
struct Style {
    newline: &'static str,
    unit: String,
    colon: String,
    compact: bool,
}

impl Style {
    /// Two-space indented JSON with `\n` newlines (Power BI Desktop's).
    fn pretty() -> Self {
        Self {
            newline: "\n",
            unit: "  ".to_owned(),
            colon: ": ".to_owned(),
            compact: false,
        }
    }
}

impl<'a> JsonText<'a> {
    /// Parses `text` (one JSON value with optional whitespace around it);
    /// `None` when it is not JSON or exceeds the size, depth or value caps.
    pub(crate) fn parse(text: &'a str) -> Option<Self> {
        if text.len() > MAX_TEXT {
            return None;
        }
        let mut p = Parser {
            s: text.as_bytes(),
            text,
            pos: 0,
            nodes: 0,
        };
        p.ws();
        let root = p.value(0)?;
        p.ws();
        if p.pos != text.len() {
            return None;
        }
        let value: Value = serde_json::from_str(text).ok()?;
        let style = detect_style(text, &root);
        Some(Self {
            text,
            root,
            value,
            style,
        })
    }

    /// The parsed value.
    pub(crate) fn value(&self) -> &Value {
        &self.value
    }

    /// `new` as text: the original text of every value and member `new`
    /// keeps unchanged, new ones in the text's style.
    pub(crate) fn rewrite(&self, new: &Value) -> String {
        let span = self.root.span();
        let mut out = String::with_capacity(self.text.len() + 256);
        out.push_str(self.slice(Span {
            start: 0,
            end: span.start,
        }));
        let rendered = self.render(&self.root, &self.value, new, &mut out);
        out.push_str(self.slice(Span {
            start: span.end,
            end: self.text.len(),
        }));
        let valid = rendered.is_some()
            && serde_json::from_str::<Value>(&out).is_ok_and(|parsed| parsed == *new);
        if valid {
            out
        } else {
            to_text(new, &self.style)
        }
    }

    fn slice(&self, span: Span) -> &str {
        self.text.get(span.start..span.end).unwrap_or_default()
    }

    /// Indentation of the line `pos` is on.
    fn line_indent(&self, pos: usize) -> &str {
        let before = self.text.get(..pos).unwrap_or_default();
        let start = before.rfind('\n').map_or(0, |i| i + 1);
        let line = self.text.get(start..).unwrap_or_default();
        let len = line.len() - line.trim_start_matches([' ', '\t']).len();
        line.get(..len).unwrap_or_default()
    }

    fn render(&self, node: &Node, old: &Value, new: &Value, out: &mut String) -> Option<()> {
        if old == new {
            out.push_str(self.slice(node.span()));
            return Some(());
        }
        match (node, old, new) {
            (Node::Object { span, members }, Value::Object(om), Value::Object(nm)) => {
                if members.len() != om.len() {
                    // Duplicate keys: the value kept only one of them.
                    return None;
                }
                if nm.is_empty() {
                    out.push_str("{}");
                    return Some(());
                }
                let indent = self.line_indent(span.start).to_owned();
                let shape = self.shape(
                    &indent,
                    members.first().map(|m| m.lead),
                    members.last().map(|m| (m.lead, m.tail)),
                );
                let colon = members
                    .first()
                    .map_or(self.style.colon.as_str(), |m| self.slice(m.colon));
                // Keys are unique here (checked above): index them once.
                let index: HashMap<&str, usize> = members
                    .iter()
                    .enumerate()
                    .map(|(i, m)| (m.key.as_str(), i))
                    .collect();
                out.push('{');
                let last = nm.len() - 1;
                for (i, (key, value)) in nm.iter().enumerate() {
                    match index.get(key.as_str()).copied() {
                        Some(at) => {
                            let m = members.get(at)?;
                            out.push_str(self.slice(m.lead));
                            out.push_str(self.slice(m.key_span));
                            out.push_str(self.slice(m.colon));
                            self.render(&m.value, om.get(key)?, value, out)?;
                            if i < last {
                                if at + 1 < members.len() {
                                    out.push_str(self.slice(m.tail));
                                }
                                out.push(',');
                            }
                        }
                        None => {
                            out.push_str(&shape.lead);
                            out.push_str(&serde_json::to_string(key).ok()?);
                            out.push_str(colon);
                            write_value(value, &shape.indent, &self.style, out);
                            if i < last {
                                out.push(',');
                            }
                        }
                    }
                }
                out.push_str(&shape.close);
                out.push('}');
                Some(())
            }
            (Node::Array { span, items }, Value::Array(oa), Value::Array(na)) => {
                if items.len() != oa.len() {
                    return None;
                }
                if na.is_empty() {
                    out.push_str("[]");
                    return Some(());
                }
                let assigned = match_items(oa, na);
                let indent = self.line_indent(span.start).to_owned();
                let shape = self.shape(
                    &indent,
                    items.first().map(|m| m.lead),
                    items.last().map(|m| (m.lead, m.tail)),
                );
                out.push('[');
                let last = na.len() - 1;
                for (j, value) in na.iter().enumerate() {
                    match assigned.get(j).copied().flatten() {
                        Some(at) => {
                            let item = items.get(at)?;
                            out.push_str(self.slice(item.lead));
                            self.render(&item.value, oa.get(at)?, value, out)?;
                            if j < last {
                                if at + 1 < items.len() {
                                    out.push_str(self.slice(item.tail));
                                }
                                out.push(',');
                            }
                        }
                        None => {
                            out.push_str(&shape.lead);
                            write_value(value, &shape.indent, &self.style, out);
                            if j < last {
                                out.push(',');
                            }
                        }
                    }
                }
                out.push_str(&shape.close);
                out.push(']');
                Some(())
            }
            (node, _, _) => {
                let indent = self.line_indent(node.span().start).to_owned();
                write_value(new, &indent, &self.style, out);
                Some(())
            }
        }
    }

    /// The whitespace a new member or item of a container on a line
    /// indented `indent` takes (`lead`, with the `indent` of its line) and
    /// the one before the closing bracket: the container's own when it has
    /// members (`first` lead, `last` lead and tail), else the text's style.
    fn shape(&self, indent: &str, first: Option<Span>, last: Option<(Span, Span)>) -> Shape {
        match (first, last) {
            (Some(_), Some((lead, tail))) => {
                let lead = self.slice(lead).to_owned();
                let indent = lead
                    .rfind('\n')
                    .map_or_else(|| indent.to_owned(), |i| lead[i + 1..].to_owned());
                Shape {
                    lead,
                    indent,
                    close: self.slice(tail).to_owned(),
                }
            }
            _ if self.style.compact => Shape {
                lead: String::new(),
                indent: indent.to_owned(),
                close: String::new(),
            },
            _ => {
                let inner = format!("{indent}{}", self.style.unit);
                Shape {
                    lead: format!("{}{inner}", self.style.newline),
                    indent: inner,
                    close: format!("{}{indent}", self.style.newline),
                }
            }
        }
    }
}

struct Shape {
    lead: String,
    indent: String,
    close: String,
}

/// For each item of `new`, the item of `old` it keeps: the equal one at
/// the same position, else the first unused equal one (found by a
/// fingerprint, so the match is linear in the size of the arrays), else
/// the one at its position when both are objects or both arrays (edited
/// in place).
fn match_items(old: &[Value], new: &[Value]) -> Vec<Option<usize>> {
    let mut used = vec![false; old.len()];
    let mut assigned = vec![None; new.len()];
    for (j, value) in new.iter().enumerate() {
        if old.get(j).is_some_and(|o| o == value) {
            used[j] = true;
            assigned[j] = Some(j);
        }
    }
    if assigned.iter().any(Option::is_none) {
        let state = RandomState::new();
        let mut buckets: HashMap<u64, VecDeque<usize>> = HashMap::new();
        for (i, o) in old.iter().enumerate() {
            if !used[i] {
                buckets
                    .entry(fingerprint(&state, o))
                    .or_default()
                    .push_back(i);
            }
        }
        for (j, value) in new.iter().enumerate() {
            if assigned[j].is_some() {
                continue;
            }
            let Some(bucket) = buckets.get_mut(&fingerprint(&state, value)) else {
                continue;
            };
            // Equal values share a bucket; another value there is a rare
            // fingerprint collision.
            let Some(at) = bucket.iter().position(|&i| old.get(i) == Some(value)) else {
                continue;
            };
            if let Some(i) = bucket.remove(at) {
                used[i] = true;
                assigned[j] = Some(i);
            }
        }
    }
    for (j, value) in new.iter().enumerate() {
        if assigned[j].is_some() || used.get(j).is_none_or(|u| *u) {
            continue;
        }
        let both = matches!(
            (old.get(j), value),
            (Some(Value::Object(_)), Value::Object(_)) | (Some(Value::Array(_)), Value::Array(_))
        );
        if both {
            used[j] = true;
            assigned[j] = Some(j);
        }
    }
    assigned
}

/// A hash of alue consistent with its equality: equal values (objects
/// with the same members in any order) have the same fingerprint.
fn fingerprint(state: &RandomState, value: &Value) -> u64 {
    let mut h = state.build_hasher();
    match value {
        Value::Null => 0u8.hash(&mut h),
        Value::Bool(b) => (1u8, b).hash(&mut h),
        Value::Number(n) => (2u8, n).hash(&mut h),
        Value::String(s) => (3u8, s).hash(&mut h),
        Value::Array(items) => {
            4u8.hash(&mut h);
            for v in items {
                fingerprint(state, v).hash(&mut h);
            }
        }
        Value::Object(map) => {
            let members = map.iter().fold(0u64, |acc, (k, v)| {
                acc.wrapping_add(state.hash_one((k, fingerprint(state, v))))
            });
            (5u8, map.len(), members).hash(&mut h);
        }
    }
    h.finish()
}

/// The text's style: its newline, indent unit and colon, read from the
/// root container's first member or item.
fn detect_style(text: &str, root: &Node) -> Style {
    let mut style = Style::pretty();
    if text.contains("\r\n") {
        style.newline = "\r\n";
    }
    let (lead, colon) = match root {
        Node::Object { members, .. } => match members.first() {
            Some(m) => (m.lead, Some(m.colon)),
            None => return style,
        },
        Node::Array { items, .. } => match items.first() {
            Some(i) => (i.lead, None),
            None => return style,
        },
        Node::Scalar { .. } => return style,
    };
    let lead = text.get(lead.start..lead.end).unwrap_or_default();
    if let Some(colon) = colon.and_then(|c| text.get(c.start..c.end)) {
        style.colon = colon.to_owned();
    }
    match lead.rfind('\n') {
        Some(i) => {
            let unit = &lead[i + 1..];
            if !unit.is_empty() {
                style.unit = unit.to_owned();
            }
        }
        None => style.compact = true,
    }
    style
}

/// `value` as text in `style`, its first line at indentation `indent`.
fn to_text(value: &Value, style: &Style) -> String {
    let mut out = String::new();
    write_value(value, "", style, &mut out);
    out
}

fn write_value(value: &Value, indent: &str, style: &Style, out: &mut String) {
    match value {
        Value::Object(map) if !map.is_empty() => {
            let inner = format!("{indent}{}", style.unit);
            out.push('{');
            for (i, (key, v)) in map.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if !style.compact {
                    out.push_str(style.newline);
                    out.push_str(&inner);
                }
                out.push_str(&serde_json::to_string(key).unwrap_or_default());
                out.push_str(&style.colon);
                write_value(v, &inner, style, out);
            }
            if !style.compact {
                out.push_str(style.newline);
                out.push_str(indent);
            }
            out.push('}');
        }
        Value::Array(items) if !items.is_empty() => {
            let inner = format!("{indent}{}", style.unit);
            out.push('[');
            for (i, v) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if !style.compact {
                    out.push_str(style.newline);
                    out.push_str(&inner);
                }
                write_value(v, &inner, style, out);
            }
            if !style.compact {
                out.push_str(style.newline);
                out.push_str(indent);
            }
            out.push(']');
        }
        other => out.push_str(&serde_json::to_string(other).unwrap_or_default()),
    }
}

/// `value` as two-space indented JSON text (Power BI Desktop's style).
pub(crate) fn pretty_text(value: &Value) -> String {
    to_text(value, &Style::pretty())
}

struct Parser<'a> {
    s: &'a [u8],
    text: &'a str,
    pos: usize,
    nodes: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.pos).copied()
    }

    fn ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn value(&mut self, depth: usize) -> Option<Node> {
        self.nodes += 1;
        if self.nodes > MAX_NODES || depth > MAX_DEPTH {
            return None;
        }
        match self.peek()? {
            b'{' => self.object(depth),
            b'[' => self.array(depth),
            b'"' => {
                let span = self.string()?;
                Some(Node::Scalar { span })
            }
            b't' | b'f' | b'n' | b'-' | b'0'..=b'9' => {
                let start = self.pos;
                while matches!(
                    self.peek(),
                    Some(b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'+' | b'-' | b'.')
                ) {
                    self.pos += 1;
                }
                Some(Node::Scalar {
                    span: Span {
                        start,
                        end: self.pos,
                    },
                })
            }
            _ => None,
        }
    }

    /// A string token (its quotes included).
    fn string(&mut self) -> Option<Span> {
        let start = self.pos;
        self.pos += 1;
        loop {
            match self.peek()? {
                b'"' => {
                    self.pos += 1;
                    return Some(Span {
                        start,
                        end: self.pos,
                    });
                }
                b'\\' => self.pos += 2,
                _ => self.pos += 1,
            }
        }
    }

    fn object(&mut self, depth: usize) -> Option<Node> {
        let start = self.pos;
        self.pos += 1;
        let mut members = Vec::new();
        let mut lead_start = self.pos;
        self.ws();
        if self.peek()? == b'}' {
            self.pos += 1;
            return Some(Node::Object {
                span: Span {
                    start,
                    end: self.pos,
                },
                members,
            });
        }
        loop {
            self.ws();
            let lead = Span {
                start: lead_start,
                end: self.pos,
            };
            if self.peek()? != b'"' {
                return None;
            }
            let key_span = self.string()?;
            let key: String =
                serde_json::from_str(self.text.get(key_span.start..key_span.end)?).ok()?;
            self.ws();
            if self.peek()? != b':' {
                return None;
            }
            self.pos += 1;
            self.ws();
            let colon = Span {
                start: key_span.end,
                end: self.pos,
            };
            let value = self.value(depth + 1)?;
            let tail_start = value.span().end;
            self.ws();
            let tail = Span {
                start: tail_start,
                end: self.pos,
            };
            members.push(Member {
                lead,
                key,
                key_span,
                colon,
                value,
                tail,
            });
            match self.peek()? {
                b',' => {
                    self.pos += 1;
                    lead_start = self.pos;
                }
                b'}' => {
                    self.pos += 1;
                    return Some(Node::Object {
                        span: Span {
                            start,
                            end: self.pos,
                        },
                        members,
                    });
                }
                _ => return None,
            }
        }
    }

    fn array(&mut self, depth: usize) -> Option<Node> {
        let start = self.pos;
        self.pos += 1;
        let mut items = Vec::new();
        let mut lead_start = self.pos;
        self.ws();
        if self.peek()? == b']' {
            self.pos += 1;
            return Some(Node::Array {
                span: Span {
                    start,
                    end: self.pos,
                },
                items,
            });
        }
        loop {
            self.ws();
            let lead = Span {
                start: lead_start,
                end: self.pos,
            };
            let value = self.value(depth + 1)?;
            let tail_start = value.span().end;
            self.ws();
            let tail = Span {
                start: tail_start,
                end: self.pos,
            };
            items.push(Item { lead, value, tail });
            match self.peek()? {
                b',' => {
                    self.pos += 1;
                    lead_start = self.pos;
                }
                b']' => {
                    self.pos += 1;
                    return Some(Node::Array {
                        span: Span {
                            start,
                            end: self.pos,
                        },
                        items,
                    });
                }
                _ => return None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use serde_json::json;

    fn edit(text: &str, f: impl FnOnce(&mut Value)) -> String {
        let parsed = JsonText::parse(text).unwrap();
        let mut value = parsed.value().clone();
        f(&mut value);
        parsed.rewrite(&value)
    }

    const TEXT: &str = "{\n  \"Version\": \"1.0.0\",\n  \"Weight\": 0.90,\n  \"Entities\": {\n    \"a\": {\n      \"Terms\": [\n        {\n          \"x\": {}\n        }\n      ]\n    }\n  }\n}";

    #[test]
    fn unchanged_text_is_kept_byte_for_byte() {
        let odd = "  {\"a\" :1 ,  \"b\":[ 1,2 ] }\n";
        assert_eq!(edit(odd, |_| {}), odd);
        assert_eq!(edit(TEXT, |_| {}), TEXT);
    }

    #[test]
    fn new_members_and_items_take_the_text_style_and_removal_restores_it() {
        let added = edit(TEXT, |v| {
            v["Entities"]["a"]["Terms"]
                .as_array_mut()
                .unwrap()
                .push(json!({"y": {"State": "Authored"}}));
            v["Entities"]["b"] = json!({"Terms": []});
        });
        assert_eq!(
            added,
            "{\n  \"Version\": \"1.0.0\",\n  \"Weight\": 0.90,\n  \"Entities\": {\n    \"a\": {\n      \"Terms\": [\n        {\n          \"x\": {}\n        },\n        {\n          \"y\": {\n            \"State\": \"Authored\"\n          }\n        }\n      ]\n    },\n    \"b\": {\n      \"Terms\": []\n    }\n  }\n}"
        );
        let removed = edit(&added, |v| {
            v["Entities"]["a"]["Terms"].as_array_mut().unwrap().pop();
            v["Entities"].as_object_mut().unwrap().shift_remove("b");
        });
        assert_eq!(removed, TEXT);
    }

    #[test]
    fn compact_text_stays_compact_and_crlf_is_kept() {
        let out = edit("{\"a\":{}}", |v| v["a"]["b"] = json!([1, {"c": true}]));
        assert_eq!(out, "{\"a\":{\"b\":[1,{\"c\":true}]}}");
        let crlf = "{\r\n  \"a\": 1\r\n}";
        assert_eq!(
            edit(crlf, |v| v["b"] = json!({"c": 2})),
            "{\r\n  \"a\": 1,\r\n  \"b\": {\r\n    \"c\": 2\r\n  }\r\n}"
        );
    }

    #[test]
    fn removing_the_middle_item_keeps_the_others() {
        let text = "[\n  1,\n  2,\n  3\n]";
        assert_eq!(
            edit(text, |v| {
                v.as_array_mut().unwrap().remove(1);
            }),
            "[\n  1,\n  3\n]"
        );
        assert_eq!(edit(text, |v| *v = json!([])), "[]", "an emptied array");
    }

    #[test]
    fn bad_or_oversized_text_is_refused_without_panicking() {
        for bad in [
            "",
            "{",
            "{\"a\" 1}",
            "[1,]",
            "{\"a\":1}x",
            "\"\\",
            "{\"a\":\"\\u12\"}",
            "nul",
        ] {
            assert!(JsonText::parse(bad).is_none(), "{bad:?}");
        }
        let deep = format!("{}{}", "[".repeat(200), "]".repeat(200));
        assert!(JsonText::parse(&deep).is_none());
        // Duplicate keys parse; a rewrite falls back to the value's text.
        let dup = JsonText::parse("{\"a\": 1, \"a\": 2}").unwrap();
        assert_eq!(dup.rewrite(&json!({"a": 3})), "{\"a\": 3}");
    }

    #[test]
    fn large_reordered_arrays_keep_every_item_text() {
        const ITEMS: usize = 30_000;
        let items: Vec<String> = (0..ITEMS)
            .map(|i| format!("{{\"n\": {i}, \"w\": 0.50}}"))
            .collect();
        let text = format!("[{}]", items.join(", "));
        let started = std::time::Instant::now();
        let parsed = JsonText::parse(&text).unwrap();
        let mut value = parsed.value().clone();
        let array = value.as_array_mut().unwrap();
        array.reverse();
        array.remove(ITEMS / 2);
        let out = parsed.rewrite(&value);
        assert!(started.elapsed().as_secs() < 30, "{:?}", started.elapsed());
        assert_eq!(out.matches("0.50").count(), ITEMS - 1);
        assert_eq!(JsonText::parse(&out).unwrap().value(), &value);
    }
}
