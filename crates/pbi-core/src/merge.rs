// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! Three-way merge of one PBIP project file by object, for git branches.
//!
//! [`merge_file`] picks the format from the file's name ([`merge_kind`]):
//! a `.tmdl` file merges in [`pbi_tmdl::merge`]; `model.bim` (TMSL) and
//! PBIR's `report.json`, `pages.json`, `page.json`, `visual.json`,
//! `bookmarks.json` and `*.bookmark.json` merge as JSON ([`merge_json`]).
//!
//! The JSON merge:
//!
//! - Objects merge key by key. A value changed on one side takes that
//!   side's; changed on both to different values is a [`MergeConflict`],
//!   and ours' value stays (JSON cannot hold conflict markers, so the
//!   conflict list is where it shows). Keys Power BI Desktop rewrites on
//!   every save ([`NOISE`]) keep ours' value without a conflict.
//! - Arrays whose items all have a distinct identity merge item by item: a
//!   `name` (tables, columns, measures, relationships, roles, annotations,
//!   filters, bookmarks, …), a projection's `queryRef` or a formatting
//!   entry's `selector`. Items match by identity and then by `lineageTag` (a
//!   rename on one side follows the item). `pageOrder` merges as a set of
//!   names. Any other array is one value. A rename on one side to a name the
//!   other side added keeps one object and reports a `name` conflict.
//! - Order changes alone are not changes: keys and items come in ours'
//!   order, and what theirs added follows what it follows in theirs.
//! - When the merge equals ours, ours' bytes come back unchanged; otherwise
//!   the file is written pretty-printed with ours' indentation, line endings,
//!   final newline and BOM.
//!
//! Bounded: each version is at most [`MAX_BYTES`], and below [`MAX_DEPTH`]
//! levels values are compared whole.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use serde_json::{Map, Value, json};
use thiserror::Error;

/// Largest version merged (each of the three).
pub const MAX_BYTES: usize = 64 * 1024 * 1024;
/// Deepest JSON level merged key by key; deeper values are compared whole.
pub const MAX_DEPTH: usize = 64;
/// Longest value a conflict copies; a longer one is summarized.
pub const MAX_VALUE_BYTES: usize = 4096;

/// JSON keys Power BI Desktop rewrites on every save: changed on both sides,
/// ours' value stays and no conflict is reported.
pub const NOISE: &[&str] = &[
    "$schema",
    "modifiedTime",
    "structureModifiedTime",
    "refreshedTime",
    "lastUpdate",
    "lastSchemaUpdate",
    "lastProcessed",
    "createdTimestamp",
    "reportVersionAtImport",
];

/// PBIR files merged by object, by exact name (`*.bookmark.json` too).
const PBIR_FILES: &[&str] = &[
    "report.json",
    "pages.json",
    "page.json",
    "visual.json",
    "bookmarks.json",
];

/// How a file merges by object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MergeKind {
    /// A `.tmdl` file, merged on its lossless syntax tree.
    Tmdl,
    /// `model.bim` (TMSL JSON).
    Tmsl,
    /// A PBIR JSON file.
    Pbir,
}

impl MergeKind {
    /// `tmdl`, `tmsl` or `pbir`.
    pub fn as_str(self) -> &'static str {
        match self {
            MergeKind::Tmdl => "tmdl",
            MergeKind::Tmsl => "tmsl",
            MergeKind::Pbir => "pbir",
        }
    }
}

/// Why a file could not be merged by object (merge it line by line
/// instead).
#[derive(Debug, Error)]
pub enum MergeError {
    /// The file's name is not one of the formats merged by object.
    #[error(
        "{name} is not merged by object: only .tmdl files, model.bim and PBIR report.json, \
         pages.json, page.json, visual.json and bookmarks are (merge it line by line instead)"
    )]
    NotMergeable { name: String },
    /// A version is larger than [`MAX_BYTES`].
    #[error("the {side} version is larger than {limit} bytes")]
    TooLarge { side: &'static str, limit: usize },
    /// A version is not JSON.
    #[error("{side}: {message}")]
    Json { side: &'static str, message: String },
    /// The merged JSON could not be written.
    #[error("cannot write the merged JSON: {0}")]
    Write(String),
    /// The TMDL merge failed.
    #[error(transparent)]
    Tmdl(#[from] pbi_tmdl::merge::MergeError),
}

/// One value both sides changed in different ways.
#[derive(Debug, Clone, PartialEq)]
pub struct MergeConflict {
    /// The object: `model.tables[Sales].measures[Total]` in JSON,
    /// `table Sales / measure Total` in TMDL; empty at the top level.
    pub path: String,
    /// The key or property, e.g. `expression`; `object` for an object
    /// deleted on one side and changed on the other.
    pub property: String,
    /// The values (JSON values in JSON files, strings in TMDL), long ones
    /// summarized; `None` where the side has no value.
    pub base: Option<Value>,
    pub ours: Option<Value>,
    pub theirs: Option<Value>,
}

/// A merged JSON file and the conflicts left in it (ours' values).
#[derive(Debug, Clone, PartialEq)]
pub struct JsonMerged {
    pub text: String,
    pub conflicts: Vec<MergeConflict>,
}

/// A merged project file.
#[derive(Debug, Clone, PartialEq)]
pub struct FileMerge {
    pub kind: MergeKind,
    /// The merged text (with conflict markers around TMDL expressions and
    /// descriptions both sides changed).
    pub text: String,
    pub conflicts: Vec<MergeConflict>,
    /// The merged text is ours' byte for byte.
    pub equals_ours: bool,
}

impl FileMerge {
    /// No conflicts.
    pub fn is_clean(&self) -> bool {
        self.conflicts.is_empty()
    }
}

/// What a file merges as, from its name (`None`: not merged by object).
pub fn merge_kind(path: &str) -> Option<MergeKind> {
    let name = Path::new(path).file_name()?.to_str()?.to_ascii_lowercase();
    if name.ends_with(".tmdl") {
        Some(MergeKind::Tmdl)
    } else if name.ends_with(".bim") {
        Some(MergeKind::Tmsl)
    } else if PBIR_FILES.contains(&name.as_str()) || name.ends_with(".bookmark.json") {
        Some(MergeKind::Pbir)
    } else {
        None
    }
}

/// Merges `ours` and `theirs`, two versions of the project file `name`
/// derived from `base`, by object.
///
/// # Errors
/// A name not merged by object, a version too large or not readable in its
/// format: see [`MergeError`].
pub fn merge_file(
    name: &str,
    base: &str,
    ours: &str,
    theirs: &str,
) -> Result<FileMerge, MergeError> {
    let kind = merge_kind(name).ok_or_else(|| MergeError::NotMergeable {
        name: name.to_owned(),
    })?;
    let (text, conflicts) = match kind {
        MergeKind::Tmdl => {
            let m = pbi_tmdl::merge::merge(name, base, ours, theirs)?;
            let text = |v: Option<String>| v.map(Value::String);
            let conflicts = m
                .conflicts
                .into_iter()
                .map(|c| MergeConflict {
                    path: c.path,
                    property: c.property,
                    base: text(c.base),
                    ours: text(c.ours),
                    theirs: text(c.theirs),
                })
                .collect();
            (m.text, conflicts)
        }
        MergeKind::Tmsl | MergeKind::Pbir => {
            let m = merge_json(base, ours, theirs)?;
            (m.text, m.conflicts)
        }
    };
    let equals_ours = text == ours;
    Ok(FileMerge {
        kind,
        text,
        conflicts,
        equals_ours,
    })
}

/// Merges `ours` and `theirs`, two versions of one JSON file derived from
/// `base`.
///
/// # Errors
/// A version larger than [`MAX_BYTES`] or not JSON.
pub fn merge_json(base: &str, ours: &str, theirs: &str) -> Result<JsonMerged, MergeError> {
    for (side, text) in [("base", base), ("ours", ours), ("theirs", theirs)] {
        if text.len() > MAX_BYTES {
            return Err(MergeError::TooLarge {
                side,
                limit: MAX_BYTES,
            });
        }
    }
    if ours == theirs || base == theirs {
        return Ok(clean(ours));
    }
    if base == ours {
        return Ok(clean(theirs));
    }
    let read = |side: &'static str, text: &str| -> Result<Value, MergeError> {
        serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(text)).map_err(|e| {
            MergeError::Json {
                side,
                message: e.to_string(),
            }
        })
    };
    let (b, o, t) = (
        read("base", base)?,
        read("ours", ours)?,
        read("theirs", theirs)?,
    );
    let mut conflicts = Vec::new();
    let merged =
        merge_value(&mut conflicts, "", "", Some(&b), Some(&o), Some(&t), 0).unwrap_or(Value::Null);
    if merged == o {
        return Ok(JsonMerged {
            text: ours.to_owned(),
            conflicts,
        });
    }
    Ok(JsonMerged {
        text: write_like(&merged, ours)?,
        conflicts,
    })
}

fn clean(text: &str) -> JsonMerged {
    JsonMerged {
        text: text.to_owned(),
        conflicts: Vec::new(),
    }
}

/// `v` pretty-printed the way `like` is: indentation, line endings, final
/// newline, BOM.
fn write_like(v: &Value, like: &str) -> Result<String, MergeError> {
    let body = like.strip_prefix('\u{feff}').unwrap_or(like);
    let indent: String = body
        .lines()
        .skip(1)
        .find(|l| !l.trim().is_empty())
        .map(|l| l.chars().take_while(|c| *c == ' ' || *c == '\t').collect())
        .filter(|s: &String| !s.is_empty())
        .unwrap_or_else(|| "  ".to_owned());
    let mut buf = Vec::new();
    let fmt = serde_json::ser::PrettyFormatter::with_indent(indent.as_bytes());
    let mut ser = serde_json::Serializer::with_formatter(&mut buf, fmt);
    serde::Serialize::serialize(v, &mut ser).map_err(|e| MergeError::Write(e.to_string()))?;
    let mut text = String::from_utf8(buf).map_err(|e| MergeError::Write(e.to_string()))?;
    let crlf = like.contains("\r\n");
    if crlf {
        text = text.replace('\n', "\r\n");
    }
    if body.ends_with('\n') {
        text.push_str(if crlf { "\r\n" } else { "\n" });
    }
    if like.starts_with('\u{feff}') {
        text.insert(0, '\u{feff}');
    }
    Ok(text)
}

/// A value small enough to copy into a conflict, or a summary of it.
fn clip(v: &Value) -> Value {
    match v {
        Value::String(s) if s.len() <= MAX_VALUE_BYTES => v.clone(),
        Value::String(s) => json!(format!("<{} characters>", s.chars().count())),
        Value::Null | Value::Bool(_) | Value::Number(_) => v.clone(),
        _ => {
            let n = serde_json::to_string(v).map_or(usize::MAX, |s| s.len());
            if n <= MAX_VALUE_BYTES {
                v.clone()
            } else {
                json!(format!("<{n} bytes of JSON>"))
            }
        }
    }
}

fn child(path: &str, prop: &str) -> String {
    match (path.is_empty(), prop.is_empty()) {
        (_, true) => path.to_owned(),
        (true, false) => prop.to_owned(),
        (false, false) => format!("{path}.{prop}"),
    }
}

/// The three-way merge of one value under `path`, key `prop`. `None`:
/// absent in the result.
fn merge_value(
    out: &mut Vec<MergeConflict>,
    path: &str,
    prop: &str,
    b: Option<&Value>,
    o: Option<&Value>,
    t: Option<&Value>,
    depth: usize,
) -> Option<Value> {
    if o == t || b == t {
        return o.cloned();
    }
    if b == o {
        return t.cloned();
    }
    if depth < MAX_DEPTH {
        let here = child(path, prop);
        let empty_map = Map::new();
        let empty_vec = Vec::new();
        match (b, o, t) {
            (None | Some(Value::Object(_)), Some(Value::Object(om)), Some(Value::Object(tm))) => {
                let bm = match b {
                    Some(Value::Object(m)) => m,
                    _ => &empty_map,
                };
                return Some(Value::Object(merge_object(out, &here, bm, om, tm, depth)));
            }
            (None | Some(Value::Array(_)), Some(Value::Array(oa)), Some(Value::Array(ta))) => {
                let ba = match b {
                    Some(Value::Array(a)) => a,
                    _ => &empty_vec,
                };
                if let Some(merged) = merge_array(out, &here, prop, ba, oa, ta, depth) {
                    return Some(Value::Array(merged));
                }
            }
            _ => {}
        }
    }
    if !NOISE.contains(&prop) {
        out.push(MergeConflict {
            path: path.to_owned(),
            property: prop.to_owned(),
            base: b.map(clip),
            ours: o.map(clip),
            theirs: t.map(clip),
        });
    }
    o.cloned()
}

/// Positions of theirs' additions: for each ours index plus one, the theirs
/// items that follow it (index 0: before every ours item).
fn anchors(
    theirs_len: usize,
    in_ours: impl Fn(usize) -> Option<usize>,
    added: impl Fn(usize) -> bool,
    ours_len: usize,
) -> Vec<Vec<usize>> {
    let mut after = vec![Vec::new(); ours_len.saturating_add(1)];
    let mut anchor = 0usize;
    for ti in 0..theirs_len {
        if let Some(oi) = in_ours(ti) {
            anchor = oi.saturating_add(1);
        } else if added(ti)
            && let Some(group) = after.get_mut(anchor)
        {
            group.push(ti);
        }
    }
    after
}

fn merge_object(
    out: &mut Vec<MergeConflict>,
    path: &str,
    b: &Map<String, Value>,
    o: &Map<String, Value>,
    t: &Map<String, Value>,
    depth: usize,
) -> Map<String, Value> {
    let okeys: Vec<&String> = o.keys().collect();
    let tkeys: Vec<&String> = t.keys().collect();
    let opos: HashMap<&str, usize> = okeys
        .iter()
        .enumerate()
        .map(|(i, k)| (k.as_str(), i))
        .collect();
    let after = anchors(
        tkeys.len(),
        |ti| tkeys.get(ti).and_then(|k| opos.get(k.as_str()).copied()),
        |_| true,
        okeys.len(),
    );
    let mut res = Map::new();
    let put = |res: &mut Map<String, Value>, out: &mut Vec<MergeConflict>, k: &String| {
        if let Some(v) = merge_value(
            out,
            path,
            k,
            b.get(k),
            o.get(k),
            t.get(k),
            depth.saturating_add(1),
        ) {
            res.insert(k.clone(), v);
        }
    };
    let theirs_group =
        |res: &mut Map<String, Value>, out: &mut Vec<MergeConflict>, group: Option<&Vec<usize>>| {
            for k in group.into_iter().flatten().filter_map(|&ti| tkeys.get(ti)) {
                put(res, out, k);
            }
        };
    theirs_group(&mut res, out, after.first());
    for (oi, k) in okeys.iter().enumerate() {
        put(&mut res, out, k);
        theirs_group(&mut res, out, after.get(oi.saturating_add(1)));
    }
    res
}

/// An array item's identity: its `name`.
fn name_of(v: &Value) -> Option<&str> {
    v.get("name").and_then(Value::as_str)
}

fn lineage_of(v: &Value) -> Option<&str> {
    v.get("lineageTag").and_then(Value::as_str)
}

/// An array item's identity: its `name`, a projection's `queryRef`, or a
/// formatting entry's `selector` (`*` without one).
fn identity(v: &Value) -> Option<String> {
    if let Some(name) = name_of(v) {
        return Some(name.to_owned());
    }
    let m = v.as_object()?;
    if let Some(q) = m.get("queryRef").and_then(Value::as_str) {
        return Some(format!("queryRef={q}"));
    }
    if m.contains_key("properties") {
        return Some(match m.get("selector") {
            Some(s) => format!("selector={}", canonical(s)),
            None => "*".to_owned(),
        });
    }
    None
}

/// JSON text with object keys sorted, so equal values compare equal.
fn canonical(v: &Value) -> String {
    match v {
        Value::Object(m) => {
            let mut entries: Vec<(&String, &Value)> = m.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            let parts: Vec<String> = entries
                .into_iter()
                .map(|(k, v)| format!("{}:{}", Value::String(k.clone()), canonical(v)))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        Value::Array(a) => format!(
            "[{}]",
            a.iter().map(canonical).collect::<Vec<_>>().join(",")
        ),
        _ => v.to_string(),
    }
}

fn item_identity(prop: &str, v: &Value) -> Option<String> {
    if prop == "pageOrder" {
        v.as_str().map(str::to_owned)
    } else {
        identity(v)
    }
}

/// The identities of an array's items, if every item has one and none
/// repeats.
fn identities(prop: &str, a: &[Value]) -> Option<Vec<String>> {
    let ids: Vec<String> = a
        .iter()
        .map(|v| item_identity(prop, v))
        .collect::<Option<_>>()?;
    let mut seen = HashSet::new();
    ids.iter().all(|id| seen.insert(id.as_str())).then_some(ids)
}

fn as_strs(v: &[String]) -> Vec<&str> {
    v.iter().map(String::as_str).collect()
}

/// The unpaired items of `items` by `lineageTag`; `None` when several carry
/// the same tag.
fn tags<'v>(items: &'v [Value], skip: &dyn Fn(usize) -> bool) -> HashMap<&'v str, Option<usize>> {
    let mut m: HashMap<&str, Option<usize>> = HashMap::new();
    for (i, v) in items.iter().enumerate() {
        if let (false, Some(tag)) = (skip(i), lineage_of(v)) {
            m.entry(tag).and_modify(|e| *e = None).or_insert(Some(i));
        }
    }
    m
}

/// Pairs items of `a` with items of `b`: same identity, then the same
/// unique `lineageTag`.
fn pair(a: &[Value], aid: &[&str], b: &[Value], bid: &[&str]) -> Vec<Option<usize>> {
    let by_id: HashMap<&str, usize> = bid.iter().enumerate().map(|(i, k)| (*k, i)).collect();
    let mut res: Vec<Option<usize>> = aid.iter().map(|k| by_id.get(k).copied()).collect();
    let mut used = vec![false; b.len()];
    for j in res.iter().flatten() {
        if let Some(u) = used.get_mut(*j) {
            *u = true;
        }
    }
    let unpaired: Vec<bool> = res.iter().map(Option::is_none).collect();
    let ta = tags(a, &|i| !unpaired.get(i).copied().unwrap_or(false));
    let tb = tags(b, &|j| used.get(j).copied().unwrap_or(true));
    for (tag, i) in ta {
        if let (Some(i), Some(Some(j))) = (i, tb.get(tag))
            && let Some(slot) = res.get_mut(i)
        {
            *slot = Some(*j);
        }
    }
    res
}

fn invert(m: &[Option<usize>], len: usize) -> Vec<Option<usize>> {
    let mut inv: Vec<Option<usize>> = vec![None; len];
    for (i, x) in m.iter().enumerate() {
        if let Some(slot) = x.and_then(|x| inv.get_mut(x)) {
            *slot = Some(i);
        }
    }
    inv
}

/// Merges arrays whose items all have an identity (a name, `queryRef`,
/// selector, or a `pageOrder` entry). `None`: the arrays are compared whole.
fn merge_array(
    out: &mut Vec<MergeConflict>,
    path: &str,
    prop: &str,
    b: &[Value],
    o: &[Value],
    t: &[Value],
    depth: usize,
) -> Option<Vec<Value>> {
    let (bids, oids, tids) = (
        identities(prop, b)?,
        identities(prop, o)?,
        identities(prop, t)?,
    );
    let (bid, oid, tid) = (as_strs(&bids), as_strs(&oids), as_strs(&tids));
    let b2o = pair(b, &bid, o, &oid);
    let b2t = pair(b, &bid, t, &tid);
    let (o2b, t2b) = (invert(&b2o, o.len()), invert(&b2t, t.len()));
    // Items both sides added under the same identity are the same item.
    let added_theirs: HashMap<&str, usize> = tid
        .iter()
        .enumerate()
        .filter(|(ti, _)| t2b.get(*ti).is_some_and(Option::is_none))
        .map(|(ti, k)| (*k, ti))
        .collect();
    let o2t: Vec<Option<usize>> = oid
        .iter()
        .enumerate()
        .map(|(oi, k)| match o2b.get(oi).copied().flatten() {
            Some(bi) => b2t.get(bi).copied().flatten(),
            None => added_theirs.get(k).copied(),
        })
        .collect();
    let t2o = invert(&o2t, t.len());
    let after = anchors(
        t.len(),
        |ti| t2o.get(ti).copied().flatten(),
        |ti| t2b.get(ti).is_some_and(Option::is_none),
        o.len(),
    );
    let item_path = |id: &str| format!("{path}[{id}]");
    // Each merged item with the ours index it comes from (`None`: theirs').
    let mut res: Vec<(Value, Option<usize>)> = Vec::new();
    let add_theirs = |res: &mut Vec<(Value, Option<usize>)>, group: Option<&Vec<usize>>| {
        res.extend(
            group
                .into_iter()
                .flatten()
                .filter_map(|&ti| t.get(ti).cloned())
                .map(|v| (v, None)),
        );
    };
    add_theirs(&mut res, after.first());
    for (oi, ov) in o.iter().enumerate() {
        let bi = o2b.get(oi).copied().flatten();
        let ti = o2t.get(oi).copied().flatten();
        let id = oid.get(oi).copied().unwrap_or_default();
        let (bv, tv) = (bi.and_then(|i| b.get(i)), ti.and_then(|i| t.get(i)));
        let merged = match (bv, tv) {
            (None, None) => Some(ov.clone()),
            (Some(bv), None) if bv == ov => None,
            (Some(bv), None) => {
                item_conflict(out, path, id, Some(bv), Some(ov), None);
                Some(ov.clone())
            }
            (bv, Some(tv)) => merge_value(
                out,
                &item_path(id),
                "",
                bv,
                Some(ov),
                Some(tv),
                depth.saturating_add(1),
            ),
        };
        res.extend(merged.map(|v| (v, Some(oi))));
        add_theirs(&mut res, after.get(oi.saturating_add(1)));
    }
    // Deleted on ours, changed on theirs.
    for (ti, tv) in t.iter().enumerate() {
        if t2o.get(ti).copied().flatten().is_none()
            && let Some(bv) = t2b.get(ti).copied().flatten().and_then(|bi| b.get(bi))
            && bv != tv
        {
            let id = tid.get(ti).copied().unwrap_or_default();
            item_conflict(out, path, id, Some(bv), None, Some(tv));
        }
    }
    Some(unclash(out, path, prop, o, &oid, res))
}

/// Resolves items the merge left with one identity (a rename on one side,
/// an addition under that name on the other): theirs' addition is dropped
/// and ours' item keeps ours' name (or becomes ours' item), each a `name`
/// conflict. Items with ours' identity are settled and never change; each
/// pass settles or drops every other clashing item, so it ends.
fn unclash(
    out: &mut Vec<MergeConflict>,
    path: &str,
    prop: &str,
    o: &[Value],
    oid: &[&str],
    mut res: Vec<(Value, Option<usize>)>,
) -> Vec<Value> {
    let settled = |v: &Value, src: Option<usize>| {
        src.is_some_and(|oi| item_identity(prop, v).as_deref() == oid.get(oi).copied())
    };
    loop {
        let ids: Vec<Option<String>> = res
            .iter()
            .map(|(v, _)| item_identity(prop, v).map(|id| id.to_lowercase()))
            .collect();
        let mut count: HashMap<&str, usize> = HashMap::new();
        let mut owner: HashMap<&str, &Value> = HashMap::new();
        for (id, (v, src)) in ids.iter().zip(&res) {
            if let Some(id) = id {
                let c = count.entry(id).or_insert(0);
                *c = c.saturating_add(1);
                if settled(v, *src) {
                    owner.entry(id).or_insert(v);
                }
            }
        }
        let mut changed = false;
        let mut kept = Vec::with_capacity(res.len());
        for (id, (v, src)) in ids.iter().zip(&res) {
            let clash = id
                .as_deref()
                .and_then(|id| count.get(id))
                .is_some_and(|&c| c > 1);
            if !clash || settled(v, *src) {
                kept.push((v.clone(), *src));
                continue;
            }
            changed = true;
            let ours = src.and_then(|oi| o.get(oi));
            let other = id.as_deref().and_then(|id| owner.get(id)).copied();
            out.push(MergeConflict {
                path: format!("{path}[{}]", item_identity(prop, v).unwrap_or_default()),
                property: "name".to_owned(),
                base: None,
                ours: ours.or(other).map(clip),
                theirs: Some(clip(v)),
            });
            if let (Some(oi), Some(ov)) = (*src, ours) {
                let fixed = keep_identity(v, ov);
                let fixed = if settled(&fixed, Some(oi)) {
                    fixed
                } else {
                    ov.clone()
                };
                kept.push((fixed, Some(oi)));
            }
        }
        if !changed {
            return kept.into_iter().map(|(v, _)| v).collect();
        }
        res = kept;
    }
}

/// `merged` with ours' identity back: ours' `name`, or ours' item when the
/// identity is not a name.
fn keep_identity(merged: &Value, ours: &Value) -> Value {
    let mut v = merged.clone();
    match (v.as_object_mut(), name_of(ours)) {
        (Some(m), Some(name)) => {
            m.insert("name".to_owned(), Value::String(name.to_owned()));
            v
        }
        _ => ours.clone(),
    }
}

fn item_conflict(
    out: &mut Vec<MergeConflict>,
    path: &str,
    id: &str,
    b: Option<&Value>,
    o: Option<&Value>,
    t: Option<&Value>,
) {
    out.push(MergeConflict {
        path: format!("{path}[{id}]"),
        property: "object".to_owned(),
        base: b.map(clip),
        ours: o.map(clip),
        theirs: t.map(clip),
    });
}

#[cfg(test)]
#[path = "merge_tests.rs"]
mod tests;
