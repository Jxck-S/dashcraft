// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! Three-way merge of one `.tmdl` file by object, for git branches.
//!
//! The three versions (base, ours, theirs) are parsed into lossless CSTs
//! ([`crate::parse_file`]). Objects are matched among their siblings by
//! `ref`, keyword and name, then by `lineageTag` (a rename on one side
//! follows the object), and merged one value at a time. The merged file is
//! assembled from the versions' own lines, so an object nobody changed comes
//! out byte for byte as ours wrote it and a change of theirs as theirs wrote
//! it.
//!
//! - A value (expression, property, description, name) changed on one side
//!   takes that side's; changed on both to different values is a
//!   [`Conflict`]. The file keeps ours' value, except for an expression or a
//!   description, whose two versions are wrapped in git's conflict markers
//!   around that object's own lines only.
//! - An object added on one side is kept; added on both under the same name,
//!   the two are merged without a base. Deleted on one side and unchanged on
//!   the other, it is deleted; deleted on one side and changed on the other,
//!   it is a conflict and ours' choice stands.
//! - Order changes alone are not changes: objects come in ours' order, and
//!   an object theirs added follows the object it follows in theirs.
//! - When the merge equals ours, ours' bytes come back unchanged; otherwise
//!   the lines are joined with ours' line ending, final newline and BOM.

use std::collections::{HashMap, HashSet};

use thiserror::Error;

use crate::cst::{Node, TmdlFile, parse_file};
use crate::error::TmdlError;
use crate::lexer::{Line, Operator};

/// The first line of git's conflict markers, before ours' version.
pub const MARKER_OURS: &str = "<<<<<<< ours";
/// The line between ours' and theirs' versions.
pub const MARKER_SPLIT: &str = "=======";
/// The last line of git's conflict markers, after theirs' version.
pub const MARKER_THEIRS: &str = ">>>>>>> theirs";

/// Annotations Power BI Desktop rewrites on every save: changed on both
/// sides, ours' value is kept and no conflict is reported.
const NOISE_ANNOTATIONS: &[&str] = &["PBIDesktopVersion", "PBI_ProTooling"];

/// Why a file could not be merged by object (merge it line by line
/// instead).
#[derive(Debug, Error)]
pub enum MergeError {
    /// A version is larger than [`crate::MAX_FILE_BYTES`].
    #[error("{file}: the {side} version is larger than {limit} bytes")]
    TooLarge {
        file: String,
        side: &'static str,
        limit: u64,
    },
    /// A version does not parse.
    #[error("{side}: {source}")]
    Parse {
        side: &'static str,
        #[source]
        source: TmdlError,
    },
    /// Ours and theirs indent differently, so theirs' lines cannot be
    /// copied into ours.
    #[error("{file}: ours and theirs are indented differently")]
    Indentation { file: String },
    /// The merged text would not parse back.
    #[error("{file}: the merged file would not read back ({source})")]
    ReadBack {
        file: String,
        #[source]
        source: TmdlError,
    },
}

/// One value both sides changed in different ways.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    /// The object, e.g. `table Sales / measure Total`; empty at the top
    /// level.
    pub path: String,
    /// `expression`, `value`, `description`, `name`, `object` (deleted on
    /// one side, changed on the other), or a property keyword such as
    /// `formatString`.
    pub property: String,
    pub base: Option<String>,
    pub ours: Option<String>,
    pub theirs: Option<String>,
}

/// A merged file and the conflicts left in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Merged {
    pub text: String,
    pub conflicts: Vec<Conflict>,
}

/// Merges `ours` and `theirs`, two versions of one `.tmdl` file derived
/// from `base`. `file` names the file in errors.
///
/// # Errors
/// A version that is too large or does not parse, ours and theirs indented
/// differently, or a merge without conflict markers that would not parse
/// back: see [`MergeError`].
pub fn merge(file: &str, base: &str, ours: &str, theirs: &str) -> Result<Merged, MergeError> {
    for (side, text) in [("base", base), ("ours", ours), ("theirs", theirs)] {
        if u64::try_from(text.len()).map_or(true, |n| n > crate::MAX_FILE_BYTES) {
            return Err(MergeError::TooLarge {
                file: file.to_owned(),
                side,
                limit: crate::MAX_FILE_BYTES,
            });
        }
    }
    // git's own shortcuts: a side equal to base takes the other whole.
    if ours == theirs || base == theirs {
        return Ok(clean(ours));
    }
    if base == ours {
        return Ok(clean(theirs));
    }
    let read = |side: &'static str, text: &str| {
        parse_file(file, text).map_err(|source| MergeError::Parse { side, source })
    };
    let (b, o, t) = (
        read("base", base)?,
        read("ours", ours)?,
        read("theirs", theirs)?,
    );
    let mut out = Out::default();
    merge_list(&mut out, "", &b.nodes, &o.nodes, &t.nodes);
    out.lines.extend(o.trailing.iter().map(|l| l.text.clone()));
    if out.theirs_indented && o.indent != t.indent {
        return Err(MergeError::Indentation {
            file: file.to_owned(),
        });
    }
    if out.lines.iter().map(String::as_str).eq(file_lines(&o)) {
        return Ok(Merged {
            text: ours.to_owned(),
            conflicts: out.conflicts,
        });
    }
    let eol = if ours.contains("\r\n") { "\r\n" } else { "\n" };
    let mut text = String::new();
    if o.bom {
        text.push('\u{feff}');
    }
    text.push_str(&out.lines.join(eol));
    if ours.ends_with('\n') && !out.lines.is_empty() {
        text.push_str(eol);
    }
    if !out.markers {
        parse_file(file, &text).map_err(|source| MergeError::ReadBack {
            file: file.to_owned(),
            source,
        })?;
    }
    Ok(Merged {
        text,
        conflicts: out.conflicts,
    })
}

fn clean(text: &str) -> Merged {
    Merged {
        text: text.to_owned(),
        conflicts: Vec::new(),
    }
}

/// Every line of a file, in order, without terminators.
fn file_lines(f: &TmdlFile) -> impl Iterator<Item = &str> {
    let mut lines = Vec::new();
    for n in &f.nodes {
        subtree(n, &mut lines);
    }
    lines.extend(&f.trailing);
    lines.into_iter().map(|l| l.text.as_str())
}

/// A node's lines: leading trivia, header, expression and children.
fn subtree<'a>(n: &'a Node, out: &mut Vec<&'a Line>) {
    out.extend(&n.leading);
    out.push(&n.line);
    if let Some(block) = &n.block {
        out.extend(&block.lines);
    }
    for c in &n.children {
        subtree(c, out);
    }
}

/// Number of `///` description lines at the end of a node's leading trivia.
fn description_len(n: &Node) -> usize {
    n.leading
        .iter()
        .rev()
        .take_while(|l| l.is_description())
        .count()
}

/// A node's leading trivia split into the lines before its description and
/// the description lines.
fn split_leading(n: &Node) -> (&[Line], &[Line]) {
    let at = n.leading.len().saturating_sub(description_len(n));
    n.leading.split_at(at)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Who {
    Ours,
    Theirs,
}

#[derive(Default)]
struct Out {
    lines: Vec<String>,
    conflicts: Vec<Conflict>,
    /// Conflict markers were written.
    markers: bool,
    /// An indented line of theirs was copied.
    theirs_indented: bool,
}

impl Out {
    fn push<'a>(&mut self, who: Who, lines: impl IntoIterator<Item = &'a Line>) {
        self.extend(who, lines.into_iter().map(|l| l.text.clone()));
    }

    fn extend(&mut self, who: Who, lines: impl IntoIterator<Item = String>) {
        for l in lines {
            if who == Who::Theirs && l.starts_with([' ', '\t']) {
                self.theirs_indented = true;
            }
            self.lines.push(l);
        }
    }

    fn push_subtree(&mut self, who: Who, n: &Node) {
        let mut lines = Vec::new();
        subtree(n, &mut lines);
        self.push(who, lines);
    }

    fn markers(&mut self, ours: Vec<String>, theirs: Vec<String>) {
        self.markers = true;
        self.lines.push(MARKER_OURS.to_owned());
        self.lines.extend(ours);
        self.lines.push(MARKER_SPLIT.to_owned());
        self.extend(Who::Theirs, theirs);
        self.lines.push(MARKER_THEIRS.to_owned());
    }
}

/// An object's identity among its siblings: `ref`, keyword (lowercase),
/// name, the value of an unnamed object whose keyword repeats
/// (`changedProperty = Name`), and its rank among siblings with the same
/// four.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Key {
    is_ref: bool,
    kind: String,
    name: Option<String>,
    value: Option<String>,
    nth: usize,
}

/// The `(ref, keyword)` of unnamed objects that occur more than once among
/// the siblings of any of `lists`.
fn repeated(lists: &[&[Node]]) -> HashSet<(bool, String)> {
    let mut res = HashSet::new();
    for list in lists {
        let mut seen = HashSet::new();
        for n in list.iter().filter(|n| n.name().is_none()) {
            let kind = (n.is_ref(), n.keyword().to_ascii_lowercase());
            if !seen.insert(kind.clone()) {
                res.insert(kind);
            }
        }
    }
    res
}

fn keys(nodes: &[Node], repeated: &HashSet<(bool, String)>) -> Vec<Key> {
    let mut seen: HashMap<(bool, String, Option<String>, Option<String>), usize> = HashMap::new();
    nodes
        .iter()
        .map(|n| {
            let (is_ref, kind, name) = (n.is_ref(), n.keyword().to_ascii_lowercase(), n.name());
            let value = if name.is_none() && repeated.contains(&(is_ref, kind.clone())) {
                value(n)
            } else {
                None
            };
            let count = seen
                .entry((is_ref, kind.clone(), name.clone(), value.clone()))
                .or_insert(0);
            let nth = *count;
            *count = count.saturating_add(1);
            Key {
                is_ref,
                kind,
                name,
                value,
                nth,
            }
        })
        .collect()
}

/// What two objects of one kind may not share among siblings: `ref`,
/// keyword and name, ignoring case like the model does.
type NameKey = (bool, String, String);

fn name_key(n: &Node, name: Option<String>) -> Option<NameKey> {
    name.map(|name| {
        (
            n.is_ref(),
            n.keyword().to_ascii_lowercase(),
            name.to_lowercase(),
        )
    })
}

/// The `lineageTag` of an object, if it has one.
fn lineage(n: &Node) -> Option<String> {
    n.child("lineageTag").and_then(Node::text_value)
}

/// The unpaired objects of `nodes` by `(ref, kind, lineageTag)`; `None`
/// when several carry the same tag.
fn tags(
    nodes: &[Node],
    keys: &[Key],
    skip: impl Fn(usize) -> bool,
) -> HashMap<(bool, String, String), Option<usize>> {
    let mut m: HashMap<(bool, String, String), Option<usize>> = HashMap::new();
    for (i, (n, k)) in nodes.iter().zip(keys).enumerate() {
        if skip(i) {
            continue;
        }
        if let Some(tag) = lineage(n) {
            m.entry((k.is_ref, k.kind.clone(), tag))
                .and_modify(|v| *v = None)
                .or_insert(Some(i));
        }
    }
    m
}

/// Pairs each object of `a` with one of `b`: the same key first, then the
/// same `lineageTag` when it is unique among the unpaired objects of that
/// kind on both sides (a rename).
fn pair(a: &[Node], ak: &[Key], b: &[Node], bk: &[Key]) -> Vec<Option<usize>> {
    let by_key: HashMap<&Key, usize> = bk.iter().enumerate().map(|(i, k)| (k, i)).collect();
    let mut res: Vec<Option<usize>> = ak.iter().map(|k| by_key.get(k).copied()).collect();
    let mut used = vec![false; b.len()];
    for j in res.iter().flatten() {
        if let Some(u) = used.get_mut(*j) {
            *u = true;
        }
    }
    let unpaired: Vec<bool> = res.iter().map(Option::is_none).collect();
    let ta = tags(a, ak, |i| !unpaired.get(i).copied().unwrap_or(false));
    let tb = tags(b, bk, |j| used.get(j).copied().unwrap_or(true));
    for (tag, i) in ta {
        if let (Some(i), Some(Some(j))) = (i, tb.get(&tag))
            && let Some(slot) = res.get_mut(i)
        {
            *slot = Some(*j);
        }
    }
    res
}

/// The decoded value after `:` or `=`.
fn value(n: &Node) -> Option<String> {
    match n.operator() {
        Some(Operator::Colon) => n.text_value(),
        Some(Operator::Equals) => n.expression(),
        None => None,
    }
}

/// What an object holds apart from its name, description and children.
type OwnValue = (bool, String, Option<Operator>, Option<String>);

fn own_value(n: &Node) -> OwnValue {
    (
        n.is_ref(),
        n.keyword().to_ascii_lowercase(),
        n.operator(),
        value(n),
    )
}

/// Whether two objects hold the same thing, children compared by key
/// whatever their order and layout.
fn same_tree(a: &Node, b: &Node) -> bool {
    if own_value(a) != own_value(b)
        || a.name() != b.name()
        || a.description() != b.description()
        || a.children.len() != b.children.len()
    {
        return false;
    }
    let rep = repeated(&[&a.children, &b.children]);
    let by_key: HashMap<Key, &Node> = keys(&b.children, &rep)
        .into_iter()
        .zip(&b.children)
        .collect();
    keys(&a.children, &rep)
        .iter()
        .zip(&a.children)
        .all(|(k, ca)| by_key.get(k).is_some_and(|cb| same_tree(ca, cb)))
}

/// `measure 'Sales Amount'`, `column Qty`, `formatString`.
fn label(n: &Node) -> String {
    match n.name() {
        Some(name) if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') => {
            format!("{} {name}", n.keyword())
        }
        Some(name) => format!("{} '{}'", n.keyword(), name.replace('\'', "''")),
        None => n.keyword().to_owned(),
    }
}

fn join(path: &str, part: &str) -> String {
    if path.is_empty() {
        part.to_owned()
    } else {
        format!("{path} / {part}")
    }
}

/// Where a conflict on `n` is reported: a named object on its own path, a
/// property on its parent's path under its keyword.
fn locate(path: &str, n: &Node, property: &str) -> (String, String) {
    if n.name().is_some() {
        (join(path, &label(n)), property.to_owned())
    } else {
        (path.to_owned(), n.keyword().to_owned())
    }
}

/// An object's value as a conflict reports it.
fn shown(n: &Node) -> Option<String> {
    match value(n) {
        None if n.name().is_none() => Some("true".to_owned()),
        None => Some(label(n)),
        v => v,
    }
}

/// The three-way choice for one value: ours, theirs, or a conflict.
fn pick<T: PartialEq>(base: Option<T>, ours: T, theirs: T) -> Option<Who> {
    if ours == theirs {
        Some(Who::Ours)
    } else if base.as_ref() == Some(&ours) {
        Some(Who::Theirs)
    } else if base.as_ref() == Some(&theirs) {
        Some(Who::Ours)
    } else {
        None
    }
}

fn invert(map: &[Option<usize>], len: usize) -> Vec<Option<usize>> {
    let mut inv = vec![None; len];
    for (i, x) in map.iter().enumerate() {
        if let Some(slot) = x.and_then(|x| inv.get_mut(x)) {
            *slot = Some(i);
        }
    }
    inv
}

fn merge_list(out: &mut Out, path: &str, bl: &[Node], ol: &[Node], tl: &[Node]) {
    let rep = repeated(&[bl, ol, tl]);
    let (bk, ok, tk) = (keys(bl, &rep), keys(ol, &rep), keys(tl, &rep));
    let b2o = pair(bl, &bk, ol, &ok);
    let b2t = pair(bl, &bk, tl, &tk);
    let (o2b, t2b) = (invert(&b2o, ol.len()), invert(&b2t, tl.len()));
    // Objects both sides added under the same key are the same object.
    let added_theirs: HashMap<&Key, usize> = tk
        .iter()
        .enumerate()
        .filter(|(ti, _)| t2b.get(*ti).is_some_and(Option::is_none))
        .map(|(ti, k)| (k, ti))
        .collect();
    let o2t: Vec<Option<usize>> = ok
        .iter()
        .enumerate()
        .map(|(oi, k)| match o2b.get(oi).copied().flatten() {
            Some(bi) => b2t.get(bi).copied().flatten(),
            None => added_theirs.get(k).copied(),
        })
        .collect();
    let t2o = invert(&o2t, tl.len());
    let sides = |oi: usize| {
        (
            o2b.get(oi).copied().flatten().and_then(|bi| bl.get(bi)),
            o2t.get(oi).copied().flatten().and_then(|ti| tl.get(ti)),
        )
    };
    let (keep_name, taken) = names(ol, &sides);
    // Theirs' additions, grouped by the ours object they follow (0: first).
    let mut after: Vec<Vec<&Node>> = vec![Vec::new(); ol.len().saturating_add(1)];
    let mut anchor = 0usize;
    for (ti, t) in tl.iter().enumerate() {
        if let Some(oi) = t2o.get(ti).copied().flatten() {
            anchor = oi.saturating_add(1);
            continue;
        }
        match t2b.get(ti).copied().flatten().and_then(|bi| bl.get(bi)) {
            // Ours deleted it: gone, unless theirs changed it.
            Some(b) => {
                if !same_tree(b, t) {
                    deleted_conflict(out, path, b, None, Some(t));
                }
            }
            // An addition named like an object of ours: ours stays alone.
            None => match name_key(t, t.name()).and_then(|k| taken.get(&k)) {
                Some(&oi) => {
                    let (path, property) = locate(path, t, "name");
                    out.conflicts.push(Conflict {
                        path,
                        property,
                        base: None,
                        ours: ol.get(oi).and_then(shown),
                        theirs: shown(t),
                    });
                }
                None => {
                    if let Some(group) = after.get_mut(anchor) {
                        group.push(t);
                    }
                }
            },
        }
    }
    let copy_theirs = |out: &mut Out, group: Option<&Vec<&Node>>| {
        for t in group.into_iter().flatten() {
            out.push_subtree(Who::Theirs, t);
        }
    };
    copy_theirs(out, after.first());
    for (oi, o) in ol.iter().enumerate() {
        match sides(oi) {
            (None, None) => out.push_subtree(Who::Ours, o),
            (Some(b), None) => {
                // Theirs deleted it: gone, unless ours changed it.
                if !same_tree(b, o) {
                    deleted_conflict(out, path, b, Some(o), None);
                    out.push_subtree(Who::Ours, o);
                }
            }
            (Some(b), Some(t)) if same_tree(b, t) => out.push_subtree(Who::Ours, o),
            (b, Some(t)) => {
                let keep = keep_name.get(oi).copied().unwrap_or(false);
                merge_node(out, path, b, o, t, keep);
            }
        }
        copy_theirs(out, after.get(oi.saturating_add(1)));
    }
}

/// Which of ours' objects keep their name because theirs' rename of them
/// would clash with another object, and the names ours' objects end with.
fn names<'a>(
    ol: &[Node],
    sides: &dyn Fn(usize) -> (Option<&'a Node>, Option<&'a Node>),
) -> (Vec<bool>, HashMap<NameKey, usize>) {
    let renamed: Vec<Option<String>> = ol
        .iter()
        .enumerate()
        .map(|(oi, o)| match sides(oi) {
            (Some(b), Some(t)) if pick(Some(b.name()), o.name(), t.name()) == Some(Who::Theirs) => {
                t.name()
            }
            _ => None,
        })
        .collect();
    let mut keep = vec![false; ol.len()];
    loop {
        let finals: Vec<Option<NameKey>> = ol
            .iter()
            .zip(&renamed)
            .zip(&keep)
            .map(|((o, r), k)| {
                let theirs = if *k { None } else { r.clone() };
                name_key(o, theirs.or_else(|| o.name()))
            })
            .collect();
        let mut count: HashMap<&NameKey, usize> = HashMap::new();
        for k in finals.iter().flatten() {
            let c = count.entry(k).or_insert(0);
            *c = c.saturating_add(1);
        }
        let clashing: Vec<usize> = (0..ol.len())
            .filter(|&oi| {
                renamed.get(oi).is_some_and(Option::is_some)
                    && !keep.get(oi).copied().unwrap_or(true)
                    && finals
                        .get(oi)
                        .and_then(Option::as_ref)
                        .and_then(|k| count.get(k))
                        .is_some_and(|&c| c > 1)
            })
            .collect();
        if clashing.is_empty() {
            let mut taken = HashMap::new();
            for (oi, k) in finals.into_iter().enumerate() {
                if let Some(k) = k {
                    taken.entry(k).or_insert(oi);
                }
            }
            return (keep, taken);
        }
        for oi in clashing {
            if let Some(k) = keep.get_mut(oi) {
                *k = true;
            }
        }
    }
}

fn deleted_conflict(out: &mut Out, path: &str, b: &Node, o: Option<&Node>, t: Option<&Node>) {
    let (path, property) = locate(path, b, "object");
    out.conflicts.push(Conflict {
        path,
        property,
        base: shown(b),
        ours: o.and_then(shown),
        theirs: t.and_then(shown),
    });
}

/// An object's header and expression lines, its name spelled as in
/// `name_from` when that is another node.
fn own_lines(n: &Node, name_from: &Node) -> Vec<String> {
    let mut lines = vec![n.line.text.clone()];
    if let Some(block) = &n.block {
        lines.extend(block.lines.iter().map(|l| l.text.clone()));
    }
    if !std::ptr::eq(n, name_from)
        && let (Some(span), Some(name)) = (n.header.name, name_from.name_raw())
        && let (Some(head), Some(tail)) =
            (n.line.text.get(..span.start), n.line.text.get(span.end..))
        && let Some(first) = lines.first_mut()
    {
        *first = format!("{head}{name}{tail}");
    }
    lines
}

fn texts(lines: &[Line]) -> Vec<String> {
    lines.iter().map(|l| l.text.clone()).collect()
}

/// Merges `o` and `t`, the same object; `keep_name`: ours' name stays
/// because theirs' would clash with another object.
fn merge_node(out: &mut Out, path: &str, b: Option<&Node>, o: &Node, t: &Node, keep_name: bool) {
    let conflict = |out: &mut Out,
                    property: &str,
                    base: Option<String>,
                    ours: Option<String>,
                    theirs: Option<String>| {
        let (path, property) = locate(path, o, property);
        out.conflicts.push(Conflict {
            path,
            property,
            base,
            ours,
            theirs,
        });
    };
    let name_from = match pick(b.map(Node::name), o.name(), t.name()) {
        Some(Who::Theirs) if !keep_name => t,
        Some(Who::Ours) => o,
        _ => {
            conflict(out, "name", b.and_then(Node::name), o.name(), t.name());
            o
        }
    };
    // Ours' trivia before the description, then the description.
    let (gap, ours_desc) = split_leading(o);
    let (_, theirs_desc) = split_leading(t);
    out.push(Who::Ours, gap);
    match pick(b.map(Node::description), o.description(), t.description()) {
        Some(Who::Ours) => out.push(Who::Ours, ours_desc),
        Some(Who::Theirs) => out.push(Who::Theirs, theirs_desc),
        None => {
            conflict(
                out,
                "description",
                b.and_then(Node::description),
                o.description(),
                t.description(),
            );
            out.markers(texts(ours_desc), texts(theirs_desc));
        }
    }
    // The header and expression.
    match pick(b.map(own_value), own_value(o), own_value(t)) {
        Some(Who::Ours) => out.extend(Who::Ours, own_lines(o, name_from)),
        Some(Who::Theirs) => out.extend(Who::Theirs, own_lines(t, name_from)),
        None => {
            let noise = o.keyword().eq_ignore_ascii_case("annotation")
                && o.name()
                    .is_some_and(|n| NOISE_ANNOTATIONS.contains(&n.as_str()));
            let expression = [o.operator(), t.operator()].contains(&Some(Operator::Equals));
            if !noise {
                let property = if expression { "expression" } else { "value" };
                conflict(out, property, b.and_then(shown), shown(o), shown(t));
            }
            let mine = own_lines(o, name_from);
            if expression && !noise {
                out.markers(mine, own_lines(t, name_from));
            } else {
                out.extend(Who::Ours, mine);
            }
        }
    }
    let node_path = join(path, &label(o));
    let none: &[Node] = &[];
    let bc = b.map_or(none, |n| n.children.as_slice());
    merge_list(out, &node_path, bc, &o.children, &t.children);
}

#[cfg(test)]
#[path = "merge_tests.rs"]
mod tests;
