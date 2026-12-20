//! Model → canonical TMDL.
//!
//! Layout and property order follow what Power BI Desktop writes (tabs,
//! `///` descriptions, child objects separated by blank lines, `ref` lines
//! for collection order). Typed properties are written first in canonical
//! order, then `extra` properties, then child objects, then annotations.
//! Everything the reader puts in `extra` is written back, so
//! `load(write(model)) == model` (ignoring origins).

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use pbi_model::{
    Annotation, CalculationGroup, CalculationGroupExpression, CalculationItem, Cardinality, Column,
    ColumnKind, CrossFilter, Culture, Database, ExpressionKind, Function, Hierarchy, Level,
    Measure, Model, NamedExpression, Partition, PartitionMode, PartitionSource, Perspective,
    PropValue, PropertyBag, QueryGroup, RawObject, Relationship, Role, SecurityFilteringBehavior,
    TMDL_EXTENDED_PROPERTY, TMSL_EXTENDED_PROPERTIES, Table, TableKind, TablePermission, Variation,
};

use crate::cst::{MAX_DEPTH, Node, TmdlFile, parse_file};
use crate::expr::{EncodedExpr, encode_expression, quote_name, quote_text};
use crate::lexer::{IndentStyle, Line, LineEnding, is_keyword};
use crate::load::{COLON_VALUE_KEY, Fragment, fragment};

const JOIN_ON_DATE: &str = "joinOnDateBehavior";
const SHOW_AS_VARIATIONS_ONLY: &str = "showAsVariationsOnly";
const FORMAT_STRING_DEFINITION: &str = "formatStringDefinition";
const DETAIL_ROWS_DEFINITION: &str = "detailRowsDefinition";
const DEFAULT_DETAIL_ROWS_DEFINITION: &str = "defaultDetailRowsDefinition";
const KPI: &str = "kpi";
/// A measure's definition objects in the order Desktop writes them, each
/// after a blank line.
const MEASURE_DEFINITIONS: [&str; 3] = [KPI, DETAIL_ROWS_DEFINITION, FORMAT_STRING_DEFINITION];
/// A KPI's properties in the order Desktop writes them.
const KPI_PROPERTIES: [&str; 9] = [
    "targetDescription",
    "targetExpression",
    "targetFormatString",
    "statusGraphic",
    "statusDescription",
    "statusExpression",
    "trendGraphic",
    "trendDescription",
    "trendExpression",
];

/// Writer options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WriteOptions {
    /// Line terminator; [`LineEnding::None`] is treated as LF.
    pub line_ending: LineEnding,
}

/// Writes `model` as canonical TMDL files (LF line endings). Paths are
/// relative to the `definition/` folder: `database.tmdl`, `model.tmdl`,
/// `expressions.tmdl`, `relationships.tmdl`, `dataSources.tmdl`,
/// `functions.tmdl`, `tables/<table>.tmdl`, `roles/<role>.tmdl`,
/// `cultures/<culture>.tmdl`, `perspectives/<perspective>.tmdl`.
/// `database` overrides `model.database`.
pub fn write_model(model: &Model, database: Option<&Database>) -> Vec<(String, String)> {
    write_model_with(model, database, &WriteOptions::default())
}

/// [`write_model`] with options.
pub fn write_model_with(
    model: &Model,
    database: Option<&Database>,
    options: &WriteOptions,
) -> Vec<(String, String)> {
    write_files(
        model,
        database,
        options,
        &RefKinds::default(),
        FileNames::default(),
    )
}

/// `ref` groups written even for a single object (the canonical output
/// lists only collections of two or more).
#[derive(Debug, Default)]
struct RefKinds(HashSet<&'static str>);

impl RefKinds {
    /// The kinds that `previous` lists with `ref` lines (top level or under
    /// `model`), so a preserving write keeps them.
    fn of(previous: &[TmdlFile]) -> Self {
        let mut kinds = HashSet::new();
        let mut add = |node: &crate::cst::Node| {
            if !node.is_ref() || !node.children.is_empty() {
                return;
            }
            match node.keyword().to_ascii_lowercase().as_str() {
                "table" => kinds.insert("table"),
                "role" => kinds.insert("role"),
                "culture" | "cultureinfo" => kinds.insert("cultureInfo"),
                "perspective" => kinds.insert("perspective"),
                _ => false,
            };
        };
        for file in previous {
            for node in &file.nodes {
                add(node);
                if node.keyword().eq_ignore_ascii_case("model") && !node.is_ref() {
                    node.children.iter().for_each(&mut add);
                }
            }
        }
        RefKinds(kinds)
    }
}

fn write_files(
    model: &Model,
    database: Option<&Database>,
    options: &WriteOptions,
    ref_kinds: &RefKinds,
    mut names: FileNames,
) -> Vec<(String, String)> {
    let nl = match options.line_ending {
        LineEnding::CrLf => "\r\n",
        _ => "\n",
    };
    let new = || Out::new(nl);
    let mut files = Vec::new();
    if let Some(db) = database.or(model.database.as_ref()) {
        let mut out = new();
        out.database(db);
        files.push(("database.tmdl".to_owned(), out.s));
    }
    let extras = ModelExtras::split(&model.extra);
    let mut out = new();
    out.model_file(model, &extras, ref_kinds);
    files.push(("model.tmdl".to_owned(), out.s));
    if !model.expressions.is_empty() {
        let mut out = new();
        for (i, e) in model.expressions.iter().enumerate() {
            if i > 0 {
                out.blank();
            }
            out.named_expression(e);
        }
        files.push(("expressions.tmdl".to_owned(), out.s));
    }
    if !model.relationships.is_empty() {
        let mut out = new();
        for (i, r) in model.relationships.iter().enumerate() {
            if i > 0 {
                out.blank();
            }
            out.relationship(r);
        }
        files.push(("relationships.tmdl".to_owned(), out.s));
    }
    for (path, items) in [
        ("dataSources.tmdl", &extras.data_sources),
        ("functions.tmdl", &extras.functions),
    ] {
        let typed: &[Function] = if path == "functions.tmdl" {
            &model.functions
        } else {
            &[]
        };
        if items.is_empty() && typed.is_empty() {
            continue;
        }
        let mut out = new();
        for (i, f) in typed.iter().enumerate() {
            if i > 0 {
                out.blank();
            }
            out.function(f);
        }
        for (i, (k, v)) in items.iter().enumerate() {
            if i > 0 || !typed.is_empty() {
                out.blank();
            }
            out.prop(0, k, v, 0);
        }
        files.push((path.to_owned(), out.s));
    }
    for t in &model.tables {
        let mut out = new();
        out.table(t);
        files.push((names.path("tables", &t.name), out.s));
    }
    for r in &model.roles {
        let mut out = new();
        out.role(r);
        files.push((names.path("roles", &r.name), out.s));
    }
    for c in &model.cultures {
        let mut out = new();
        out.culture(c);
        files.push((names.path("cultures", &c.name), out.s));
    }
    for p in &model.perspectives {
        let mut out = new();
        out.perspective(p);
        files.push((names.path("perspectives", &p.name), out.s));
    }
    files
}

/// Like [`write_model`], but files whose content is semantically unchanged
/// compared with `previous` (the CSTs from [`crate::LoadedModel::files`])
/// are emitted verbatim, so unedited files stay byte-identical (comments,
/// quoting and ordering included). In an edited file, every object or
/// property whose meaning is unchanged (a relationship, a measure of an
/// edited table, a property of an edited measure, …) keeps its previous text
/// too, and only what was edited is written canonically. An edited file keeps
/// its line endings, BOM and trailing blank lines; a new file takes the style
/// most previous files share (Power BI Desktop writes CRLF and ends each file
/// with a blank line), and canonical LF without a trailing blank line when
/// there are no previous files. Previous files are matched by their path
/// relative to the `definition/` folder (`\` and `/` are equivalent,
/// case-insensitive). Previous files with no counterpart (deleted objects)
/// are not returned. A table, role, culture or perspective keeps the file name of
/// the previous file that declares it, even when [`write_model`] would name it
/// differently (a name escaped by another convention, or by an earlier version).
pub fn write_model_preserving(
    model: &Model,
    database: Option<&Database>,
    previous: &[TmdlFile],
) -> Vec<(String, String)> {
    let project = FileStyle::dominant(previous);
    write_files(
        model,
        database,
        &WriteOptions::default(),
        &RefKinds::of(previous),
        FileNames::keeping(previous, model),
    )
    .into_iter()
    .map(|(path, text)| {
        let prev = previous
            .iter()
            .find(|f| definition_relative(&f.path).eq_ignore_ascii_case(&path));
        let Some(prev) = prev else {
            return (path, project.apply(&text));
        };
        let Ok(cst) = parse_file(&path, &text) else {
            return (path, text);
        };
        let written = fragment(&cst);
        if written == fragment(prev) {
            return (path, prev.to_string());
        }
        let text = [Some(MAX_DEPTH), Some(0), None]
            .into_iter()
            .find_map(|depth| preserve(&path, &text, prev, &written, depth))
            .unwrap_or(text);
        (path, text)
    })
    .collect()
}

/// Line ending and trailing blank line of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct FileStyle {
    crlf: bool,
    blank_last: bool,
}

impl FileStyle {
    fn of(file: &TmdlFile) -> Self {
        let text = file.to_string();
        FileStyle {
            crlf: text
                .find('\n')
                .is_some_and(|i| i > 0 && text.as_bytes().get(i - 1) == Some(&b'\r')),
            blank_last: !file.nodes.is_empty()
                && !file.trailing.is_empty()
                && file.trailing.iter().all(Line::is_blank),
        }
    }

    /// The style of most `files` (canonical on a tie or without files).
    fn dominant(files: &[TmdlFile]) -> Self {
        let styles: Vec<FileStyle> = files.iter().map(FileStyle::of).collect();
        let most =
            |f: fn(&FileStyle) -> bool| styles.iter().filter(|s| f(s)).count() * 2 > styles.len();
        FileStyle {
            crlf: most(|s| s.crlf),
            blank_last: most(|s| s.blank_last),
        }
    }

    fn ending(self) -> LineEnding {
        if self.crlf {
            LineEnding::CrLf
        } else {
            LineEnding::Lf
        }
    }

    /// Canonical (LF) text in this style.
    fn apply(self, canonical: &str) -> String {
        let mut text = if self.crlf {
            canonical.replace('\n', "\r\n")
        } else {
            canonical.to_owned()
        };
        if self.blank_last && !text.is_empty() {
            text.push_str(self.ending().as_str());
        }
        text
    }
}

/// `canonical` (a file whose meaning `written` differs from `prev`) in the
/// style of `prev`, with every node whose meaning is unchanged replaced by
/// its text in `prev`. With `depth` `Some(d)`, the children of changed nodes
/// are matched too, `d` levels down (`Some(0)`: top-level nodes only); with
/// `None`, only the style is kept. Nodes are kept only from a tab-indented
/// `prev`. `None` when the result would not mean `written`.
fn preserve(
    path: &str,
    canonical: &str,
    prev: &TmdlFile,
    written: &Fragment,
    depth: Option<usize>,
) -> Option<String> {
    let style = FileStyle::of(prev);
    let mut cst = parse_file(path, &style.apply(canonical)).ok()?;
    cst.bom = prev.bom;
    if let Some(depth) = depth {
        if prev.indent != IndentStyle::Tabs {
            return None;
        }
        let merge = Merge {
            prev,
            ending: style.ending(),
        };
        merge.nodes(&mut cst.nodes, &prev.nodes, &mut Vec::new(), depth);
    }
    if style.blank_last {
        cst.trailing.clone_from(&prev.trailing);
    }
    if cst.trailing.is_empty()
        && let Some(last) = cst.nodes.last_mut()
    {
        let last = last_line(last);
        if last.ending == LineEnding::None {
            last.ending = style.ending();
        }
    }
    let text = cst.to_string();
    let reparsed = parse_file(path, &text).ok()?;
    (fragment(&reparsed) == *written).then_some(text)
}

/// Keeps the text of unchanged nodes of a previous file.
struct Merge<'a> {
    prev: &'a TmdlFile,
    /// Line ending for kept lines that had none (the last line of a file).
    ending: LineEnding,
}

impl Merge<'_> {
    /// Replaces each of `new` (under the header-only `chain`) whose
    /// counterpart in `old` means the same with that counterpart, and
    /// recurses into the others.
    fn nodes(&self, new: &mut [Node], old: &[Node], chain: &mut Vec<Node>, depth: usize) {
        let mut used = vec![false; old.len()];
        for node in new.iter_mut() {
            let Some(i) = (0..old.len()).find(|&i| {
                let o = &old[i];
                !used[i]
                    && o.is_ref() == node.is_ref()
                    && o.keyword().eq_ignore_ascii_case(node.keyword())
                    && o.name() == node.name()
            }) else {
                continue;
            };
            used[i] = true;
            let Some(o) = old.get(i) else {
                continue;
            };
            if self.alone(chain, o) == self.alone(chain, node) {
                let mut kept = o.clone();
                kept.leading = kept_leading(&node.leading, &o.leading);
                self.end_line(last_line(&mut kept));
                *node = kept;
                continue;
            }
            if depth == 0 || node.children.is_empty() || o.children.is_empty() {
                continue;
            }
            let head = header_only(node);
            let same_head = self.alone(chain, &header_only(o)) == self.alone(chain, &head);
            chain.push(head);
            self.nodes(&mut node.children, &o.children, chain, depth - 1);
            chain.pop();
            if same_head {
                node.leading = kept_leading(&node.leading, &o.leading);
                node.line = o.line.clone();
                node.header = o.header.clone();
                node.block = o.block.clone();
                let last = match node.block.as_mut().and_then(|b| b.lines.last_mut()) {
                    Some(line) => line,
                    None => &mut node.line,
                };
                self.end_line(last);
            }
        }
    }

    /// What `node` means on its own, inside the objects of `chain`.
    fn alone(&self, chain: &[Node], node: &Node) -> Fragment {
        let mut nested = node.clone();
        for parent in chain.iter().rev() {
            let mut p = parent.clone();
            p.children = vec![nested];
            nested = p;
        }
        fragment(&TmdlFile {
            path: self.prev.path.clone(),
            bom: false,
            indent: IndentStyle::Tabs,
            nodes: vec![nested],
            trailing: Vec::new(),
            diagnostics: Vec::new(),
        })
    }

    fn end_line(&self, line: &mut Line) {
        if line.ending == LineEnding::None {
            line.ending = self.ending;
        }
    }
}

/// `node` without its children.
fn header_only(node: &Node) -> Node {
    Node {
        leading: node.leading.clone(),
        line: node.line.clone(),
        header: node.header.clone(),
        block: node.block.clone(),
        children: Vec::new(),
    }
}

/// The separating blank lines as written now; comments and descriptions as
/// they were.
fn kept_leading(now: &[Line], before: &[Line]) -> Vec<Line> {
    now.iter()
        .take_while(|l| l.is_blank())
        .cloned()
        .chain(before.iter().skip_while(|l| l.is_blank()).cloned())
        .collect()
}

/// The last physical line of `node`.
fn last_line(node: &mut Node) -> &mut Line {
    match node.children.last_mut() {
        Some(child) => last_line(child),
        None => match node.block.as_mut().and_then(|b| b.lines.last_mut()) {
            Some(line) => line,
            None => &mut node.line,
        },
    }
}

/// `a\b/definition/tables/X.tmdl` → `tables/X.tmdl`.
fn definition_relative(path: &str) -> String {
    let p = path.replace('\\', "/");
    if let Some(i) = p.rfind("/definition/") {
        return p
            .get(i + "/definition/".len()..)
            .unwrap_or_default()
            .to_owned();
    }
    p.strip_prefix("definition/").unwrap_or(&p).to_owned()
}

/// Unique, file-system-safe file names per folder.
#[derive(Default)]
struct FileNames {
    /// Lowercased `folder/stem` already taken, including every kept path.
    used: HashSet<String>,
    /// `(folder, object name)` → `folder/stem` of the previous file declaring it.
    kept: HashMap<(&'static str, String), String>,
}

impl FileNames {
    /// The paths of `previous` object files (`tables/`, `roles/`, `cultures/`,
    /// `perspectives/`) whose object still exists in `model`, so a save keeps the
    /// file names on disk (written by Power BI Desktop or an earlier version)
    /// even where today's escaping would name the file differently.
    fn keeping(previous: &[TmdlFile], model: &Model) -> Self {
        let mut names = FileNames::default();
        for file in previous {
            let rel = definition_relative(&file.path);
            let Some((folder, file_name)) = rel.split_once('/') else {
                continue;
            };
            let Some(stem) = file_name.strip_suffix(".tmdl") else {
                continue;
            };
            if stem.is_empty() || stem.contains(['/', '\\']) {
                continue;
            }
            let Some((folder, keywords)) = object_folder(folder) else {
                continue;
            };
            let Some(name) = file
                .nodes
                .iter()
                .find(|n| {
                    !n.is_ref() && keywords.iter().any(|k| n.keyword().eq_ignore_ascii_case(k))
                })
                .and_then(Node::name)
            else {
                continue;
            };
            if !has_object(model, folder, &name) {
                continue;
            }
            let path = format!("{folder}/{stem}");
            if names.used.insert(path.to_lowercase()) {
                names.kept.entry((folder, name)).or_insert(path);
            }
        }
        names
    }

    fn path(&mut self, folder: &'static str, name: &str) -> String {
        if let Some(kept) = self.kept.remove(&(folder, name.to_owned())) {
            return format!("{kept}.tmdl");
        }
        let stem = file_stem(name);
        let mut candidate = stem.clone();
        let mut n = 2;
        while !self
            .used
            .insert(format!("{folder}/{candidate}").to_lowercase())
        {
            candidate = format!("{stem}~{n}");
            n += 1;
        }
        format!("{folder}/{candidate}.tmdl")
    }
}

/// The object folder named `folder` (case-insensitive): its canonical name and the
/// keywords that declare its objects.
fn object_folder(folder: &str) -> Option<(&'static str, &'static [&'static str])> {
    Some(match folder.to_ascii_lowercase().as_str() {
        "tables" => ("tables", &["table"]),
        "roles" => ("roles", &["role"]),
        "cultures" => ("cultures", &["cultureInfo", "culture"]),
        "perspectives" => ("perspectives", &["perspective"]),
        _ => return None,
    })
}

/// Whether `model` has an object called `name` of the kind stored in `folder`.
fn has_object(model: &Model, folder: &str, name: &str) -> bool {
    match folder {
        "tables" => model.tables.iter().any(|t| t.name == name),
        "roles" => model.roles.iter().any(|r| r.name == name),
        "cultures" => model.cultures.iter().any(|c| c.name == name),
        "perspectives" => model.perspectives.iter().any(|p| p.name == name),
        _ => false,
    }
}

/// Object name → cross-platform safe file stem.
fn file_stem(name: &str) -> String {
    crate::filename::tmdl_file_stem(name)
}

/// A TMDL keyword for an `extra` key: valid keys pass through, `ref <type>`
/// keys are kept, anything else is mangled into an identifier.
fn tmdl_key(key: &str) -> Cow<'_, str> {
    if is_keyword(key) {
        return Cow::Borrowed(key);
    }
    if let Some(rest) = key.strip_prefix("ref ")
        && is_keyword(rest)
    {
        return Cow::Borrowed(key);
    }
    let mut out: String = key
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if !out
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
    {
        out.insert(0, '_');
    }
    Cow::Owned(out)
}

/// One `extra` entry flattened out of lists.
type Entry<'a> = (&'a str, &'a PropValue);

/// Whether an entry is written as a child object (after a blank line).
fn is_child_object(value: &PropValue) -> bool {
    match value {
        PropValue::Object(o) => o.name.is_some(),
        PropValue::List(items) => items.first().is_some_and(is_child_object),
        _ => false,
    }
}

/// Splits a bag into (scalar-like, child objects) keeping key order.
fn split_bag<'a>(bag: &'a PropertyBag, skip: &[&str]) -> (Vec<Entry<'a>>, Vec<Entry<'a>>) {
    let mut scalars = Vec::new();
    let mut objects = Vec::new();
    for (k, v) in bag {
        if skip.iter().any(|s| s == k) {
            continue;
        }
        if is_child_object(v) {
            objects.push((k.as_str(), v));
        } else {
            scalars.push((k.as_str(), v));
        }
    }
    (scalars, objects)
}

/// `model.extra` sorted into the places it is written to.
#[derive(Default)]
struct ModelExtras<'a> {
    /// Model properties (level 1 under `model`).
    props: Vec<Entry<'a>>,
    /// Other named top-level objects (level 0 in model.tmdl).
    objects: Vec<Entry<'a>>,
    data_sources: Vec<Entry<'a>>,
    functions: Vec<Entry<'a>>,
    refs: Vec<Entry<'a>>,
}

impl<'a> ModelExtras<'a> {
    fn split(bag: &'a PropertyBag) -> Self {
        let mut out = ModelExtras::default();
        for (k, v) in bag {
            let entry = (k.as_str(), v);
            if k.starts_with("ref ") {
                out.refs.push(entry);
            } else if !is_child_object(v) {
                out.props.push(entry);
            } else if k.eq_ignore_ascii_case("dataSource") {
                out.data_sources.push(entry);
            } else if k.eq_ignore_ascii_case("function") {
                out.functions.push(entry);
            } else {
                out.objects.push(entry);
            }
        }
        out
    }
}

/// Text builder.
struct Out {
    s: String,
    nl: &'static str,
}

impl Out {
    fn new(nl: &'static str) -> Self {
        Out {
            s: String::new(),
            nl,
        }
    }

    fn line(&mut self, level: usize, text: &str) {
        for _ in 0..level {
            self.s.push('\t');
        }
        self.s.push_str(text);
        self.s.push_str(self.nl);
    }

    fn blank(&mut self) {
        self.s.push_str(self.nl);
    }

    fn description(&mut self, level: usize, description: Option<&str>) {
        let Some(d) = description else { return };
        for l in d.split('\n') {
            let l = l.trim_end();
            if l.is_empty() {
                self.line(level, "///");
            } else {
                self.line(level, &format!("/// {l}"));
            }
        }
    }

    /// `head = expr` with single-line, indented-block or fenced form.
    fn expr(&mut self, level: usize, head: &str, expr: &str, empty_needs_block: bool) {
        self.expr_at(level, head, expr, empty_needs_block, level + 2);
    }

    /// [`Self::expr`] with the block lines at level `body`.
    fn expr_at(
        &mut self,
        level: usize,
        head: &str,
        expr: &str,
        empty_needs_block: bool,
        body: usize,
    ) {
        let block_line = |out: &mut Out, l: &str| {
            if l.is_empty() {
                out.blank();
            } else {
                out.line(body, l);
            }
        };
        match encode_expression(expr, empty_needs_block) {
            EncodedExpr::Inline(s) if s.is_empty() => self.line(level, &format!("{head} =")),
            EncodedExpr::Inline(s) => self.line(level, &format!("{head} = {s}")),
            EncodedExpr::Block(lines) => {
                self.line(level, &format!("{head} ="));
                for l in &lines {
                    block_line(self, l);
                }
            }
            EncodedExpr::Fenced(lines) => {
                self.line(level, &format!("{head} = ```"));
                for l in &lines {
                    block_line(self, l);
                }
                self.line(body, "```");
            }
        }
    }

    fn text(&mut self, level: usize, key: &str, value: Option<&str>) {
        if let Some(v) = value {
            self.raw_text(level, key, &quote_text(v));
        }
    }

    fn raw_text(&mut self, level: usize, key: &str, raw: &str) {
        if raw.is_empty() {
            self.line(level, &format!("{key}:"));
        } else {
            self.line(level, &format!("{key}: {raw}"));
        }
    }

    fn name_ref(&mut self, level: usize, key: &str, value: Option<&str>) {
        if let Some(v) = value {
            self.raw_text(level, key, &quote_name(v));
        }
    }

    fn flag(&mut self, level: usize, key: &str, value: bool) {
        if value {
            self.line(level, key);
        }
    }

    /// Writes one `extra` entry (lists are written item by item).
    fn prop(&mut self, level: usize, key: &str, value: &PropValue, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        let key = tmdl_key(key);
        let key = key.as_ref();
        match value {
            PropValue::Bool(true) => self.line(level, key),
            PropValue::Bool(false) => self.line(level, &format!("{key}: false")),
            PropValue::Text(t) => self.raw_text(level, key, t.replace('\n', " ").trim()),
            PropValue::Expression(e) => self.expr(level, key, e, false),
            PropValue::Json(v) => {
                if let Some(b) = v.as_bool() {
                    self.prop(level, key, &PropValue::Bool(b), depth + 1);
                } else if let Some(s) = v.as_str() {
                    self.raw_text(level, key, &quote_text(s));
                } else if v.is_number() || v.is_null() {
                    self.raw_text(level, key, &v.to_string());
                } else if let Some(map) = v.as_object() {
                    self.line(level, key);
                    for (k, child) in map {
                        self.prop(level + 1, k, &PropValue::Json(child.clone()), depth + 1);
                    }
                } else if let Some(text) = multiline_text(key, v) {
                    // TOM JSON's array of lines, never written as a JSON
                    // array: that would read back as different DAX or text.
                    if key.ends_with("Expression") || key == "expression" {
                        self.expr(level, key, &text, false);
                    } else {
                        self.raw_text(level, key, &quote_text(&text));
                    }
                } else {
                    self.expr(level, key, &v.to_string(), false);
                }
            }
            PropValue::Object(o) => self.raw_object(level, key, o, depth),
            PropValue::List(items) => {
                for (i, item) in items.iter().enumerate() {
                    if i > 0 && is_child_object(item) {
                        self.blank();
                    }
                    self.prop(level, key, item, depth + 1);
                }
            }
        }
    }

    fn raw_object(&mut self, level: usize, key: &str, o: &RawObject, depth: usize) {
        self.description(level, o.description.as_deref());
        let head = match &o.name {
            // `ref <name>` would read back as a `ref` line; a quoted name cannot.
            Some(n) if key == "ref" => {
                format!("{key} '{}'", n.replace('\n', " ").replace('\'', "''"))
            }
            Some(n) => format!("{key} {}", quote_name(n)),
            None => key.to_owned(),
        };
        let colon = match o.properties.get(COLON_VALUE_KEY) {
            Some(PropValue::Text(t)) => Some(t.as_str()),
            _ => None,
        };
        let has_children = o.properties.keys().any(|k| k != COLON_VALUE_KEY);
        match (&o.expression, colon) {
            (Some(e), _) => self.expr(level, &head, e, o.name.is_none() && has_children),
            (None, Some(raw)) if o.name.is_none() => {
                self.raw_text(level, &head, raw.replace('\n', " ").trim());
            }
            (None, Some(raw)) => self.expr(level, &head, raw, false),
            (None, None) => self.line(level, &head),
        }
        self.bag_in_order(level + 1, &o.properties, depth + 1);
    }

    /// A KPI: its properties in Desktop's order, then any others; Desktop
    /// indents a multi-line expression one level below its property.
    fn kpi(&mut self, level: usize, o: &RawObject) {
        self.description(level, o.description.as_deref());
        self.line(level, KPI);
        let known = KPI_PROPERTIES
            .iter()
            .filter_map(|k| o.properties.get_key_value(*k));
        let rest = o.properties.iter().filter(|(k, _)| {
            k.as_str() != COLON_VALUE_KEY && !KPI_PROPERTIES.contains(&k.as_str())
        });
        for (k, v) in known.chain(rest) {
            match v {
                PropValue::Expression(e) => {
                    self.expr_at(level + 1, &tmdl_key(k), e, false, level + 2);
                }
                _ => {
                    if is_child_object(v) {
                        self.blank();
                    }
                    self.prop(level + 1, k, v, 1);
                }
            }
        }
    }

    /// Writes a bag in insertion order (used inside raw objects).
    fn bag_in_order(&mut self, level: usize, bag: &PropertyBag, depth: usize) {
        for (k, v) in bag {
            if k == COLON_VALUE_KEY {
                continue;
            }
            if is_child_object(v) {
                self.blank();
            }
            self.prop(level, k, v, depth);
        }
    }

    /// Scalar extras, child-object extras, annotations, in that order;
    /// `skip` lists keys written elsewhere.
    fn extras_scalars(&mut self, level: usize, bag: &PropertyBag, skip: &[&str]) {
        let (scalars, _) = split_bag(bag, skip);
        for (k, v) in scalars {
            self.prop(level, k, v, 0);
        }
    }

    fn extras_objects(&mut self, level: usize, bag: &PropertyBag, skip: &[&str]) {
        let (_, objects) = split_bag(bag, skip);
        for (k, v) in objects {
            self.blank();
            self.prop(level, k, v, 0);
        }
    }

    fn annotations(&mut self, level: usize, annotations: &[Annotation]) {
        for a in annotations {
            self.blank();
            self.expr(
                level,
                &format!("annotation {}", quote_name(&a.name)),
                &a.value,
                false,
            );
        }
    }

    fn database(&mut self, db: &Database) {
        self.description(0, db.description.as_deref());
        match &db.name {
            Some(n) => self.line(0, &format!("database {}", quote_name(n))),
            None => self.line(0, "database"),
        }
        if let Some(level) = db.compatibility_level {
            self.raw_text(1, "compatibilityLevel", &level.to_string());
        }
        self.text(1, "compatibilityMode", db.compatibility_mode.as_deref());
        self.extras_scalars(1, &db.extra, &[]);
        self.extras_objects(1, &db.extra, &[]);
        self.annotations(1, &db.annotations);
    }

    fn model_file(&mut self, m: &Model, extras: &ModelExtras<'_>, ref_kinds: &RefKinds) {
        self.description(0, m.description.as_deref());
        self.line(0, &format!("model {}", quote_name(&m.name)));
        self.text(1, "culture", m.culture.as_deref());
        self.text(
            1,
            "defaultPowerBIDataSourceVersion",
            m.default_power_bi_data_source_version.as_deref(),
        );
        self.flag(
            1,
            "discourageImplicitMeasures",
            m.discourage_implicit_measures,
        );
        self.text(1, "sourceQueryCulture", m.source_query_culture.as_deref());
        for (k, v) in &extras.props {
            self.prop(1, k, v, 0);
        }
        for g in &m.query_groups {
            self.blank();
            self.query_group(g);
        }
        for (k, v) in &extras.objects {
            self.blank();
            self.prop(0, k, v, 0);
        }
        for a in &m.annotations {
            self.blank();
            self.expr(
                0,
                &format!("annotation {}", quote_name(&a.name)),
                &a.value,
                false,
            );
        }
        let groups: [(&str, Vec<&str>); 4] = [
            ("table", m.tables.iter().map(|t| t.name.as_str()).collect()),
            ("role", m.roles.iter().map(|r| r.name.as_str()).collect()),
            (
                "cultureInfo",
                m.cultures.iter().map(|c| c.name.as_str()).collect(),
            ),
            (
                "perspective",
                m.perspectives.iter().map(|p| p.name.as_str()).collect(),
            ),
        ];
        for (kind, names) in groups {
            if names.is_empty() || (names.len() < 2 && !ref_kinds.0.contains(kind)) {
                continue;
            }
            self.blank();
            for n in names {
                self.line(0, &format!("ref {kind} {}", quote_name(n)));
            }
        }
        if !extras.refs.is_empty() {
            self.blank();
            for (k, v) in &extras.refs {
                self.prop(0, k, v, 0);
            }
        }
    }

    fn query_group(&mut self, g: &QueryGroup) {
        self.description(0, g.description.as_deref());
        self.line(0, &format!("queryGroup {}", quote_name(&g.folder)));
        self.extras_scalars(1, &g.extra, &[]);
        self.extras_objects(1, &g.extra, &[]);
        self.annotations(1, &g.annotations);
    }

    fn named_expression(&mut self, e: &NamedExpression) {
        self.description(0, e.description.as_deref());
        let head = format!("expression {}", quote_name(&e.name));
        self.expr(0, &head, &e.full_expression(), false);
        if e.kind != ExpressionKind::M {
            self.raw_text(1, "kind", &quote_text(e.kind.as_str()));
        }
        self.text(1, "lineageTag", e.lineage_tag.as_deref());
        self.name_ref(1, "queryGroup", e.query_group.as_deref());
        self.extras_scalars(1, &e.extra, &[]);
        self.extras_objects(1, &e.extra, &[]);
        self.annotations(1, &e.annotations);
    }

    fn relationship(&mut self, r: &Relationship) {
        self.line(0, &format!("relationship {}", quote_name(&r.name)));
        if !r.is_active {
            self.line(1, "isActive: false");
        }
        if r.cross_filtering_behavior != CrossFilter::OneDirection {
            self.raw_text(
                1,
                "crossFilteringBehavior",
                &quote_text(r.cross_filtering_behavior.as_str()),
            );
        }
        let join_on_date = r.extra.get(JOIN_ON_DATE).filter(|v| !is_child_object(v));
        if let Some(v) = join_on_date {
            self.prop(1, JOIN_ON_DATE, v, 0);
        }
        self.flag(
            1,
            "relyOnReferentialIntegrity",
            r.rely_on_referential_integrity,
        );
        if r.security_filtering_behavior != SecurityFilteringBehavior::OneDirection {
            self.raw_text(
                1,
                "securityFilteringBehavior",
                &quote_text(r.security_filtering_behavior.as_str()),
            );
        }
        if r.from_cardinality != Cardinality::Many {
            self.raw_text(
                1,
                "fromCardinality",
                &quote_text(r.from_cardinality.as_str()),
            );
        }
        if r.to_cardinality != Cardinality::One {
            self.raw_text(1, "toCardinality", &quote_text(r.to_cardinality.as_str()));
        }
        let skip: &[&str] = if join_on_date.is_some() {
            &[JOIN_ON_DATE]
        } else {
            &[]
        };
        self.extras_scalars(1, &r.extra, skip);
        for (key, col) in [("fromColumn", &r.from), ("toColumn", &r.to)] {
            if !col.table.is_empty() || !col.column.is_empty() {
                let text = format!("{}.{}", quote_name(&col.table), quote_name(&col.column));
                self.raw_text(1, key, &text);
            }
        }
        self.extras_objects(1, &r.extra, &[]);
        self.annotations(1, &r.annotations);
    }

    fn table(&mut self, t: &Table) {
        self.description(0, t.description.as_deref());
        self.line(0, &format!("table {}", quote_name(&t.name)));
        self.flag(1, "isHidden", t.is_hidden);
        self.flag(1, "isPrivate", t.is_private);
        // Desktop writes `showAsVariationsOnly` before the lineage tag.
        let variations_only = t
            .extra
            .get_key_value(SHOW_AS_VARIATIONS_ONLY)
            .filter(|(_, v)| !is_child_object(v));
        if let Some((k, v)) = variations_only {
            self.prop(1, k, v, 0);
        }
        self.text(1, "lineageTag", t.lineage_tag.as_deref());
        self.text(1, "sourceLineageTag", t.source_lineage_tag.as_deref());
        self.text(1, "dataCategory", t.data_category.as_deref());
        let extra = tmdl_definitions(&t.extra, &[DEFAULT_DETAIL_ROWS_DEFINITION]);
        let detail_rows = definition(&extra, DEFAULT_DETAIL_ROWS_DEFINITION);
        // Keywords are case-insensitive: every spelling of `calculationGroup`
        // left in `extra` goes after the typed group, which the reader takes
        // from the first one.
        let groups: Vec<Entry<'_>> = extra
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case("calculationGroup"))
            .map(|(k, v)| (k.as_str(), v))
            .collect();
        let mut skip: Vec<&str> = groups.iter().map(|(k, _)| *k).collect();
        if detail_rows.is_some() {
            skip.push(DEFAULT_DETAIL_ROWS_DEFINITION);
        }
        if variations_only.is_some() {
            skip.push(SHOW_AS_VARIATIONS_ONLY);
        }
        self.extras_scalars(1, &extra, &skip);
        // Desktop writes the default detail rows as a child object, after a
        // blank line.
        if let Some(v) = detail_rows {
            self.blank();
            self.prop(1, DEFAULT_DETAIL_ROWS_DEFINITION, v, 0);
        }
        if let Some(group) = &t.calculation_group {
            self.blank();
            self.calculation_group(group);
        }
        for (key, group) in &groups {
            self.blank();
            self.prop(1, key, group, 0);
        }
        let calculated = t.kind() == TableKind::CalculatedTable;
        for m in &t.measures {
            self.blank();
            self.measure(m);
        }
        for c in &t.columns {
            self.blank();
            self.column(c, calculated);
        }
        for h in &t.hierarchies {
            self.blank();
            self.hierarchy(h);
        }
        for p in &t.partitions {
            self.blank();
            self.partition(p);
        }
        self.extras_objects(1, &extra, &skip);
        self.annotations(1, &t.annotations);
    }

    fn calculation_group(&mut self, g: &CalculationGroup) {
        self.description(1, g.description.as_deref());
        self.line(1, "calculationGroup");
        if g.precedence != 0 {
            self.raw_text(2, "precedence", &g.precedence.to_string());
        }
        for (key, selection) in [
            (
                "multipleOrEmptySelectionExpression",
                &g.multiple_or_empty_selection_expression,
            ),
            ("noSelectionExpression", &g.no_selection_expression),
        ] {
            if let Some(e) = selection {
                self.selection_expression(key, e);
            }
        }
        self.extras_scalars(2, &g.extra, &[]);
        for item in &g.calculation_items {
            self.blank();
            self.calculation_item(item);
        }
        self.extras_objects(2, &g.extra, &[]);
        self.annotations(2, &g.annotations);
    }

    fn selection_expression(&mut self, key: &str, e: &CalculationGroupExpression) {
        self.description(2, e.description.as_deref());
        let has_children = e.format_string_definition.is_some()
            || !e.extra.is_empty()
            || !e.annotations.is_empty();
        self.expr(2, key, &e.expression, has_children);
        if let Some(f) = &e.format_string_definition {
            self.expr(3, "formatStringDefinition", f, false);
        }
        self.extras_scalars(3, &e.extra, &[]);
        self.extras_objects(3, &e.extra, &[]);
        self.annotations(3, &e.annotations);
    }

    fn calculation_item(&mut self, i: &CalculationItem) {
        self.description(2, i.description.as_deref());
        let head = format!("calculationItem {}", quote_name(&i.name));
        self.expr(2, &head, &i.expression, false);
        if let Some(o) = i.ordinal {
            self.raw_text(3, "ordinal", &o.to_string());
        }
        if let Some(f) = &i.format_string_definition {
            self.blank();
            self.expr(3, "formatStringDefinition", f, false);
        }
        self.extras_scalars(3, &i.extra, &[]);
        self.extras_objects(3, &i.extra, &[]);
        self.annotations(3, &i.annotations);
    }

    fn measure(&mut self, m: &Measure) {
        self.description(1, m.description.as_deref());
        let head = format!("measure {}", quote_name(&m.name));
        self.expr(1, &head, &m.expression, false);
        self.text(2, "formatString", m.format_string.as_deref());
        self.flag(2, "isHidden", m.is_hidden);
        self.text(2, "displayFolder", m.display_folder.as_deref());
        self.text(2, "lineageTag", m.lineage_tag.as_deref());
        self.text(2, "dataCategory", m.data_category.as_deref());
        let extra = tmdl_definitions(&m.extra, &MEASURE_DEFINITIONS);
        let definitions: Vec<(&str, &PropValue)> = MEASURE_DEFINITIONS
            .iter()
            .filter_map(|k| definition(&extra, k).map(|v| (*k, v)))
            .collect();
        let skip: Vec<&str> = definitions.iter().map(|(k, _)| *k).collect();
        self.extras_scalars(2, &extra, &skip);
        // Desktop writes the KPI, detail rows and dynamic format string as
        // child objects, after a blank line.
        for (key, value) in definitions {
            self.blank();
            match value {
                PropValue::Object(o)
                    if key == KPI
                        && o.expression.is_none()
                        && !o.properties.contains_key(COLON_VALUE_KEY) =>
                {
                    self.kpi(2, o)
                }
                _ => self.prop(2, key, value, 0),
            }
        }
        self.extras_objects(2, &extra, &skip);
        self.annotations(2, &m.annotations);
    }

    fn column(&mut self, c: &Column, in_calculated_table: bool) {
        self.description(1, c.description.as_deref());
        let head = format!("column {}", quote_name(&c.name));
        match &c.kind {
            ColumnKind::Calculated { expression } => self.expr(1, &head, expression, false),
            _ => self.line(1, &head),
        }
        if c.data_type != pbi_model::DataType::Automatic {
            self.raw_text(2, "dataType", &quote_text(c.data_type.as_str()));
        }
        self.flag(2, "isHidden", c.is_hidden);
        self.flag(2, "isKey", c.is_key);
        self.text(2, "formatString", c.format_string.as_deref());
        self.text(2, "displayFolder", c.display_folder.as_deref());
        self.text(2, "lineageTag", c.lineage_tag.as_deref());
        self.text(2, "sourceLineageTag", c.source_lineage_tag.as_deref());
        self.text(2, "dataCategory", c.data_category.as_deref());
        if let Some(s) = &c.summarize_by {
            self.raw_text(2, "summarizeBy", &quote_text(s.as_str()));
        }
        self.flag(2, "isNameInferred", c.is_name_inferred);
        self.flag(2, "isDataTypeInferred", c.is_data_type_inferred);
        match &c.kind {
            ColumnKind::Data { source_column }
            | ColumnKind::CalculatedTableColumn { source_column }
                if !source_column.is_empty() =>
            {
                self.text(2, "sourceColumn", Some(source_column));
            }
            _ => {}
        }
        self.name_ref(2, "sortByColumn", c.sort_by_column.as_deref());
        let explicit_type = match &c.kind {
            ColumnKind::RowNumber => Some("rowNumber"),
            ColumnKind::Data { .. } if in_calculated_table => Some("data"),
            ColumnKind::CalculatedTableColumn { .. } if !in_calculated_table => {
                Some("calculatedTableColumn")
            }
            _ => None,
        };
        if let Some(t) = explicit_type {
            self.raw_text(2, "type", t);
        }
        let extra = tmdl_variations(tmdl_extended_properties(tmdl_related_column_details(c)));
        // TOM writes `relatedColumnDetails` as a child block after a blank line.
        let details: Vec<&str> = extra
            .iter()
            .filter(|(k, v)| {
                k.eq_ignore_ascii_case("relatedColumnDetails")
                    && matches!(v, PropValue::Object(o) if o.name.is_none())
            })
            .map(|(k, _)| k.as_str())
            .collect();
        self.extras_scalars(2, &extra, &details);
        for key in &details {
            if let Some(value) = extra.get(*key) {
                self.blank();
                self.prop(2, key, value, 0);
            }
        }
        self.extras_objects(2, &extra, &details);
        self.annotations(2, &c.annotations);
    }

    fn hierarchy(&mut self, h: &Hierarchy) {
        self.description(1, h.description.as_deref());
        self.line(1, &format!("hierarchy {}", quote_name(&h.name)));
        self.flag(2, "isHidden", h.is_hidden);
        self.text(2, "displayFolder", h.display_folder.as_deref());
        self.text(2, "lineageTag", h.lineage_tag.as_deref());
        self.extras_scalars(2, &h.extra, &[]);
        for l in &h.levels {
            self.blank();
            self.level(l);
        }
        self.extras_objects(2, &h.extra, &[]);
        self.annotations(2, &h.annotations);
    }

    fn level(&mut self, l: &Level) {
        self.description(2, l.description.as_deref());
        self.line(2, &format!("level {}", quote_name(&l.name)));
        if let Some(o) = l.ordinal {
            self.raw_text(3, "ordinal", &o.to_string());
        }
        self.text(3, "lineageTag", l.lineage_tag.as_deref());
        if !l.column.is_empty() {
            self.name_ref(3, "column", Some(&l.column));
        }
        self.extras_scalars(3, &l.extra, &[]);
        self.extras_objects(3, &l.extra, &[]);
        self.annotations(3, &l.annotations);
    }

    fn partition(&mut self, p: &Partition) {
        self.description(1, p.description.as_deref());
        let head = format!("partition {}", quote_name(&p.name));
        let kind = p.source.kind_name();
        if kind.is_empty() {
            self.line(1, &head);
        } else {
            self.expr(1, &head, kind, false);
        }
        if p.mode != PartitionMode::Default {
            self.raw_text(2, "mode", &quote_text(p.mode.as_str()));
        }
        self.name_ref(2, "queryGroup", p.query_group.as_deref());
        let companion = match p.extra.get("source") {
            Some(PropValue::Object(o)) if o.name.is_none() && o.expression.is_none() => {
                Some(o.as_ref())
            }
            _ => None,
        };
        let skip: &[&str] = if companion.is_some() {
            &["source"]
        } else {
            &[]
        };
        self.partition_source(&p.source, companion);
        self.extras_scalars(2, &p.extra, skip);
        self.extras_objects(2, &p.extra, skip);
        self.annotations(2, &p.annotations);
    }

    fn partition_source(&mut self, source: &PartitionSource, companion: Option<&RawObject>) {
        let empty = PropertyBag::new();
        let extra_props = companion.map_or(&empty, |c| &c.properties);
        self.description(2, companion.and_then(|c| c.description.as_deref()));
        match source {
            PartitionSource::M { expression } | PartitionSource::Calculated { expression } => {
                self.expr(2, "source", expression, !extra_props.is_empty());
                self.bag_in_order(3, extra_props, 1);
            }
            PartitionSource::Entity {
                entity_name,
                expression_source,
                schema_name,
            } => {
                match companion.and_then(|c| c.expression.as_deref()) {
                    Some(e) => self.expr(2, "source", e, true),
                    None => self.line(2, "source"),
                }
                self.text(3, "entityName", Some(entity_name));
                self.name_ref(3, "expressionSource", expression_source.as_deref());
                self.text(3, "schemaName", schema_name.as_deref());
                self.bag_in_order(3, extra_props, 1);
            }
            PartitionSource::Query { query, data_source } => {
                self.line(2, "source");
                self.expr(3, "query", query, false);
                self.name_ref(3, "dataSource", data_source.as_deref());
                self.bag_in_order(3, extra_props, 1);
            }
            PartitionSource::Unknown { props, .. } => {
                self.bag_in_order(2, props, 1);
                self.bag_in_order(2, extra_props, 1);
            }
        }
    }

    fn role(&mut self, r: &Role) {
        self.description(0, r.description.as_deref());
        self.line(0, &format!("role {}", quote_name(&r.name)));
        self.text(1, "modelPermission", r.model_permission.as_deref());
        self.extras_scalars(1, &r.extra, &[]);
        for tp in &r.table_permissions {
            self.blank();
            self.table_permission(tp);
        }
        self.extras_objects(1, &r.extra, &[]);
        self.annotations(1, &r.annotations);
    }

    fn table_permission(&mut self, tp: &TablePermission) {
        let head = format!("tablePermission {}", quote_name(&tp.table));
        match &tp.filter_expression {
            Some(f) => self.expr(1, &head, f, false),
            None => self.line(1, &head),
        }
        self.extras_scalars(2, &tp.extra, &[]);
        self.extras_objects(2, &tp.extra, &[]);
        self.annotations(2, &tp.annotations);
    }

    fn culture(&mut self, c: &Culture) {
        self.line(0, &format!("cultureInfo {}", quote_name(&c.name)));
        let companion = match c.extra.get("linguisticMetadata") {
            Some(PropValue::Object(o)) if o.name.is_none() && o.expression.is_none() => {
                Some(o.as_ref())
            }
            _ => None,
        };
        let skip: &[&str] = if companion.is_some() && c.linguistic_metadata.is_some() {
            &["linguisticMetadata"]
        } else {
            &[]
        };
        // The reader takes the first `linguisticMetadata` as the typed one.
        if let Some(lm) = &c.linguistic_metadata {
            let empty = PropertyBag::new();
            let props = companion.map_or(&empty, |o| &o.properties);
            self.blank();
            self.description(1, companion.and_then(|o| o.description.as_deref()));
            self.expr(1, "linguisticMetadata", lm, !props.is_empty());
            self.bag_in_order(2, props, 1);
        }
        self.extras_scalars(1, &c.extra, skip);
        self.extras_objects(1, &c.extra, skip);
        self.annotations(1, &c.annotations);
    }

    /// A user-defined function. Power BI Desktop's exact property order is
    /// not verified (GT-4); this follows the measure's: description,
    /// definition, `isHidden`, `lineageTag`, other properties, annotations.
    fn function(&mut self, f: &Function) {
        self.description(0, f.description.as_deref());
        let head = format!("function {}", quote_name(&f.name));
        self.expr(0, &head, &f.expression, false);
        self.flag(1, "isHidden", f.is_hidden);
        self.text(1, "lineageTag", f.lineage_tag.as_deref());
        self.extras_scalars(1, &f.extra, &[]);
        self.extras_objects(1, &f.extra, &[]);
        self.annotations(1, &f.annotations);
    }

    fn perspective(&mut self, p: &Perspective) {
        self.description(0, p.description.as_deref());
        self.line(0, &format!("perspective {}", quote_name(&p.name)));
        self.extras_scalars(1, &p.extra, &[]);
        self.extras_objects(1, &p.extra, &[]);
        self.annotations(1, &p.annotations);
    }
}

/// TOM JSON (TMSL) keeps a column's group-by columns as
/// `relatedColumnDetails: {"groupByColumns": [{"groupingColumn": …}]}`; TMDL
/// writes `relatedColumnDetails` with one `groupByColumn: Name` per column.
fn tmdl_related_column_details(c: &Column) -> Cow<'_, PropertyBag> {
    let Some((key, PropValue::Json(_))) = c
        .extra
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("relatedColumnDetails"))
    else {
        return Cow::Borrowed(&c.extra);
    };
    let names = c.group_by_columns();
    if names.is_empty() {
        return Cow::Borrowed(&c.extra);
    }
    let mut values: Vec<PropValue> = names
        .iter()
        .map(|n| PropValue::Text(quote_name(n)))
        .collect();
    let value = if values.len() == 1 {
        values.remove(0)
    } else {
        PropValue::List(values)
    };
    let mut details = RawObject::default();
    details.properties.insert("groupByColumn".into(), value);
    let mut bag = c.extra.clone();
    bag.insert(key.clone(), PropValue::Object(Box::new(details)));
    Cow::Owned(bag)
}

/// TOM JSON (TMSL) keeps JSON extended properties as
/// `"extendedProperties": [{"type": "json", "name": …, "value": …}]`; TMDL
/// writes one `extendedProperty Name = <compact json>` per property. Left as
/// it was unless every entry is a named JSON property.
fn tmdl_extended_properties(extra: Cow<'_, PropertyBag>) -> Cow<'_, PropertyBag> {
    if extra.contains_key(TMDL_EXTENDED_PROPERTY) {
        return extra;
    }
    let converted: Option<Vec<PropValue>> = match extra.get(TMSL_EXTENDED_PROPERTIES) {
        Some(PropValue::Json(serde_json::Value::Array(items))) if !items.is_empty() => items
            .iter()
            .map(|item| {
                if item.get("type").and_then(serde_json::Value::as_str) != Some("json") {
                    return None;
                }
                let name = item.get("name")?.as_str()?;
                let value = serde_json::to_string(item.get("value")?).ok()?;
                Some(PropValue::Object(Box::new(RawObject {
                    name: Some(name.to_owned()),
                    expression: Some(value),
                    ..RawObject::default()
                })))
            })
            .collect(),
        _ => return extra,
    };
    let Some(mut items) = converted else {
        return extra;
    };
    let value = if items.len() == 1 {
        items.remove(0)
    } else {
        PropValue::List(items)
    };
    let mut bag = extra.into_owned();
    if let Some((index, _, _)) = bag.shift_remove_full(TMSL_EXTENDED_PROPERTIES) {
        bag.shift_insert(index, TMDL_EXTENDED_PROPERTY.to_owned(), value);
    }
    Cow::Owned(bag)
}

/// TOM JSON (TMSL) keeps a column's variations as a `variations` array; TMDL
/// writes one `variation <name>` object per item. Items with members TMDL
/// objects don't model are written as they were.
fn tmdl_variations(extra: Cow<'_, PropertyBag>) -> Cow<'_, PropertyBag> {
    const KNOWN: [&str; 5] = [
        "name",
        "relationship",
        "defaultHierarchy",
        "defaultColumn",
        "isDefault",
    ];
    let Some((key, PropValue::Json(serde_json::Value::Array(items)))) = extra
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("variations"))
    else {
        return extra;
    };
    let converted: Option<Vec<PropValue>> = items
        .iter()
        .map(|item| {
            let known = item
                .as_object()
                .is_some_and(|o| o.keys().all(|k| KNOWN.contains(&k.as_str())));
            known
                .then(|| Variation::from_tmsl_json(item))
                .flatten()
                .map(|v| PropValue::Object(Box::new(v.to_tmdl_object())))
        })
        .collect();
    let Some(mut objects) = converted.filter(|o| !o.is_empty()) else {
        return extra;
    };
    let value = if objects.len() == 1 {
        objects.remove(0)
    } else {
        PropValue::List(objects)
    };
    let key = key.clone();
    let bag: PropertyBag = extra
        .iter()
        .map(|(k, v)| {
            if *k == key {
                ("variation".to_owned(), value.clone())
            } else {
                (k.clone(), v.clone())
            }
        })
        .collect();
    Cow::Owned(bag)
}

/// The definition object `key` of a bag, written after a blank line: an
/// expression or an unnamed object.
fn definition<'a>(bag: &'a PropertyBag, key: &str) -> Option<&'a PropValue> {
    bag.get(key).filter(|v| match v {
        PropValue::Expression(_) => true,
        PropValue::Object(o) => o.name.is_none(),
        _ => false,
    })
}

/// TOM JSON (TMSL) keeps a dynamic format string or detail rows as
/// `{"expression": …}` and a KPI as an object of strings; TMDL writes them
/// as `key = …` and a `kpi` object with `targetExpression = …` and the
/// like. Other JSON is written as it was.
fn tmdl_definitions<'a>(extra: &'a PropertyBag, keys: &[&str]) -> Cow<'a, PropertyBag> {
    let mut out = Cow::Borrowed(extra);
    for key in keys {
        let Some(PropValue::Json(value)) = extra.get(*key) else {
            continue;
        };
        let Some(map) = value.as_object() else {
            continue;
        };
        let converted = if *key == KPI {
            Some(PropValue::Object(Box::new(kpi_from_json(map))))
        } else if map.len() == 1 {
            map.get("expression")
                .and_then(json_text)
                .map(PropValue::Expression)
        } else {
            None
        };
        if let Some(v) = converted {
            out.to_mut().insert((*key).to_owned(), v);
        }
    }
    out
}

/// A TMSL KPI as the object the TMDL reader makes of a `kpi` block. Text
/// members may be a string or TOM's array of lines; members that are not
/// text stay JSON.
fn kpi_from_json(map: &serde_json::Map<String, serde_json::Value>) -> RawObject {
    let mut o = RawObject::default();
    for (k, v) in map {
        let text = match v {
            serde_json::Value::Array(lines) if lines.is_empty() => None,
            _ => json_text(v),
        };
        match text {
            Some(text) if k == "description" => o.description = Some(text),
            Some(text) if k.ends_with("Expression") => {
                o.properties.insert(k.clone(), PropValue::Expression(text));
            }
            Some(text) => {
                o.properties
                    .insert(k.clone(), PropValue::Text(quote_text(&text)));
            }
            None => {
                o.properties.insert(k.clone(), PropValue::Json(v.clone()));
            }
        }
    }
    o
}

/// A TMSL string, or a list of lines joined with line feeds.
fn json_text(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Array(lines) => lines
            .iter()
            .map(serde_json::Value::as_str)
            .collect::<Option<Vec<_>>>()
            .map(|l| l.join("\n")),
        _ => None,
    }
}

/// The text of a non-empty array of lines under an expression or
/// description key, where TOM JSON writes multi-line text that way.
fn multiline_text(key: &str, v: &serde_json::Value) -> Option<String> {
    let text_key = key == "expression"
        || key.ends_with("Expression")
        || key == "description"
        || key.ends_with("Description");
    match v {
        serde_json::Value::Array(lines) if text_key && !lines.is_empty() => json_text(v),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_stems_are_safe_and_unique() {
        assert_eq!(file_stem("Web Sessions"), "Web Sessions");
        assert_eq!(file_stem("a/b:c"), "a%2Fb%3Ac");
        assert_eq!(file_stem("x."), "x%2E");
        assert_eq!(file_stem(""), "_");
        let mut names = FileNames::default();
        assert_eq!(names.path("tables", "Sales"), "tables/Sales.tmdl");
        assert_eq!(names.path("tables", "SALES"), "tables/SALES~2.tmdl");
        assert_eq!(names.path("roles", "Sales"), "roles/Sales.tmdl");
    }

    #[test]
    fn file_stems_escape_reserved_leading_dots_and_bound_length() {
        for reserved in [
            "CON",
            "con",
            "PRN",
            "AUX",
            "nul",
            "COM0",
            "COM9",
            "LPT0",
            "LPT9",
            "COM¹",
            "LPT²",
            "CON.backup",
            "nul   .bak",
        ] {
            let escaped = file_stem(reserved);
            assert!(
                escaped.starts_with('%'),
                "{reserved:?} should be escaped to avoid Windows device names, got {escaped:?}"
            );
        }
        assert_eq!(file_stem("CON"), "%43ON");
        assert_eq!(file_stem("_CON"), "_CON");
        assert_eq!(file_stem("."), "%2E");
        assert_eq!(file_stem(".."), "%2E%2E");
        assert_eq!(file_stem(" .foo"), "%20.foo");

        let long_a = format!("{}alpha", "x".repeat(220));
        let long_b = format!("{}beta", "x".repeat(220));
        let stem_a = file_stem(&long_a);
        let stem_b = file_stem(&long_b);
        assert!(stem_a.len() <= 160, "stem_a too long: {}", stem_a.len());
        assert!(stem_b.len() <= 160, "stem_b too long: {}", stem_b.len());
        assert_ne!(
            stem_a, stem_b,
            "truncated stems sharing a long prefix must not collide"
        );
    }

    #[test]
    fn keys_are_valid_keywords() {
        assert_eq!(tmdl_key("isAvailableInMdx"), "isAvailableInMdx");
        assert_eq!(tmdl_key("ref expression"), "ref expression");
        assert_eq!(tmdl_key("@odata.type"), "_odata_type");
        assert_eq!(tmdl_key("1x"), "_1x");
        assert_eq!(tmdl_key(""), "_");
    }

    #[test]
    fn definition_relative_paths() {
        assert_eq!(
            definition_relative("X.SemanticModel\\definition\\tables\\A.tmdl"),
            "tables/A.tmdl"
        );
        assert_eq!(definition_relative("definition/model.tmdl"), "model.tmdl");
        assert_eq!(definition_relative("model.tmdl"), "model.tmdl");
    }

    #[test]
    fn preserving_write_keeps_previous_object_file_names() {
        let table = |name: &str| {
            format!(
                "table '{name}'\n\n\tcolumn Item\n\t\tdataType: string\n\t\tsourceColumn: Item\n"
            )
        };
        let files = [
            (
                "definition/model.tmdl".to_owned(),
                "model Model\n".to_owned(),
            ),
            ("definition/tables/CON.tmdl".to_owned(), table("CON")),
            (
                "definition/tables/.hidden.tmdl".to_owned(),
                table(".hidden"),
            ),
            ("definition/tables/ Lead.tmdl".to_owned(), table(" Lead")),
            ("definition/tables/Gone.tmdl".to_owned(), table("Gone")),
        ];
        let loaded = crate::load_model(&files).unwrap_or_else(|e| panic!("{e}"));
        let paths = |model: &Model| {
            let mut paths: Vec<String> = write_model_preserving(model, None, &loaded.files)
                .into_iter()
                .map(|(p, _)| p)
                .filter(|p| p.starts_with("tables/"))
                .collect();
            paths.sort();
            paths
        };
        assert_eq!(
            paths(&loaded.model),
            [
                "tables/ Lead.tmdl",
                "tables/.hidden.tmdl",
                "tables/CON.tmdl",
                "tables/Gone.tmdl"
            ]
        );

        // An edit keeps the names, a table renamed to a deleted one's name takes its file,
        // and a new table gets an escaped name.
        let mut edited = loaded.model.clone();
        edited.tables.retain(|t| t.name != "Gone");
        if let Some(t) = edited.tables.iter_mut().find(|t| t.name == "CON") {
            t.description = Some("Edited".into());
        }
        let mut renamed = edited
            .tables
            .iter()
            .find(|t| t.name == " Lead")
            .cloned()
            .unwrap_or_else(|| panic!("Lead table"));
        renamed.name = "Gone".into();
        edited.tables.push(renamed);
        let mut con = edited
            .tables
            .iter()
            .find(|t| t.name == "CON")
            .cloned()
            .unwrap_or_else(|| panic!("CON table"));
        con.name = "AUX".into();
        edited.tables.push(con);
        assert_eq!(
            paths(&edited),
            [
                "tables/ Lead.tmdl",
                "tables/%41UX.tmdl",
                "tables/.hidden.tmdl",
                "tables/CON.tmdl",
                "tables/Gone.tmdl"
            ]
        );
    }

    #[test]
    fn a_single_ref_line_is_kept_and_follows_a_rename() {
        let files = [
            (
                "definition/model.tmdl",
                "model Model\n\tculture: en-US\n\nref table Sales\n",
            ),
            (
                "definition/tables/Sales.tmdl",
                "table Sales\n\n\tcolumn Item\n\t\tdataType: string\n\t\tsourceColumn: Item\n",
            ),
        ]
        .map(|(p, t)| (p.to_owned(), t.to_owned()));
        let loaded = crate::load_model(&files).unwrap_or_else(|e| panic!("{e}"));
        let model_tmdl = |model: &Model| {
            write_model_preserving(model, None, &loaded.files)
                .into_iter()
                .find(|(p, _)| p == "model.tmdl")
                .map(|(_, t)| t)
                .unwrap_or_default()
        };
        assert_eq!(model_tmdl(&loaded.model), files[0].1);
        let mut renamed = loaded.model.clone();
        if let Some(t) = renamed.tables.first_mut() {
            t.name = "Sales Data".into();
        }
        assert_eq!(
            model_tmdl(&renamed),
            "model Model\n\tculture: en-US\n\nref table 'Sales Data'\n"
        );
        // The canonical writer lists only collections of two or more.
        let canonical = write_model(&renamed, None);
        assert!(!canonical.iter().any(|(_, t)| t.contains("ref table")));
    }

    #[test]
    fn unchanged_objects_of_an_edited_file_keep_their_text() {
        const KEPT: &str = "// Keys first\nrelationship a\n\tfromCardinality: one\n\ttoCardinality: one\n\tfromColumn: Sales.Id\n\ttoColumn: Items.Id\n";
        let relationships = |nl: &str| {
            format!(
                "{KEPT}\nrelationship 'b'\n\tisActive: false\n\tfromColumn: Sales.Item\n\ttoColumn: Items.Id\n\nrelationship c\n\tfromColumn: Sales.Day\n\ttoColumn: Days.Day"
            )
            .replace('\n', nl)
        };
        let edited = |nl: &str| {
            let files = [
                (
                    "definition/model.tmdl".to_owned(),
                    "model Model\n".to_owned(),
                ),
                (
                    "definition/relationships.tmdl".to_owned(),
                    relationships(nl),
                ),
            ];
            let loaded = crate::load_model(&files).unwrap_or_else(|e| panic!("{e}"));
            let mut model = loaded.model.clone();
            model.relationships.remove(1);
            if let Some(c) = model.relationships.get_mut(1) {
                c.is_active = false;
            }
            write_model_preserving(&model, None, &loaded.files)
                .into_iter()
                .find(|(p, _)| p == "relationships.tmdl")
                .map(|(_, t)| t)
                .unwrap_or_default()
        };
        // `a` keeps its comment and spelled-out default; `c` is rewritten.
        let expected = format!(
            "{KEPT}\nrelationship c\n\tisActive: false\n\tfromColumn: Sales.Day\n\ttoColumn: Days.Day\n"
        );
        assert_eq!(edited("\n"), expected);
        // A CRLF file stays CRLF, written lines included.
        assert_eq!(edited("\r\n"), expected.replace('\n', "\r\n"));
    }

    #[test]
    fn kpi_and_detail_rows_are_written_in_desktop_form() {
        // As Power BI Desktop saves them: after a blank line, KPI properties
        // in TOM order, a KPI expression's block one level below it.
        const DESKTOP: &str = "table Sales\n\tlineageTag: t\n\n\tdefaultDetailRowsDefinition = SELECTCOLUMNS(Sales, \"Amount\", Sales[Amount])\n\n\tmeasure Total = SUM(Sales[Amount])\n\t\tlineageTag: m\n\n\t\tdetailRowsDefinition = SELECTCOLUMNS(Sales, \"Amount\", Sales[Amount])\n\n\t\tformatStringDefinition = \"0.00\"\n\n\tmeasure Goal = [Total]\n\t\tlineageTag: g\n\n\t\tkpi\n\t\t\ttargetExpression = [Total] * 1.1\n\t\t\tstatusGraphic: Traffic Light - Single\n\t\t\tstatusExpression =\n\t\t\t\tIF([Goal] >= [Total] * 1.1, 1,\n\t\t\t\t    IF([Total] > 0, 0, -1))\n\t\t\ttrendGraphic: Standard Arrow\n\t\t\ttrendExpression = SIGN([Total])\n\n\t\tannotation Note = x\n\n\tcolumn Amount\n\t\tdataType: double\n\t\tlineageTag: c\n\t\tsummarizeBy: sum\n\t\tsourceColumn: Amount\n";
        let scrambled = DESKTOP
            .replace("\tlineageTag: t\n\n\tdefault", "\tlineageTag: t\n\tdefault")
            .replace(
                "\t\tlineageTag: m\n\n\t\tdetailRowsDefinition = SELECTCOLUMNS(Sales, \"Amount\", Sales[Amount])\n\n\t\tformatStringDefinition = \"0.00\"\n",
                "\t\tformatStringDefinition = \"0.00\"\n\t\tdetailRowsDefinition = SELECTCOLUMNS(Sales, \"Amount\", Sales[Amount])\n\t\tlineageTag: m\n",
            )
            .replace(
                "\t\tlineageTag: g\n\n\t\tkpi\n\t\t\ttargetExpression = [Total] * 1.1\n\t\t\tstatusGraphic: Traffic Light - Single\n\t\t\tstatusExpression =\n\t\t\t\tIF([Goal] >= [Total] * 1.1, 1,\n\t\t\t\t    IF([Total] > 0, 0, -1))\n\t\t\ttrendGraphic: Standard Arrow\n\t\t\ttrendExpression = SIGN([Total])\n",
                "\t\tkpi\n\t\t\ttrendExpression = SIGN([Total])\n\t\t\ttrendGraphic: Standard Arrow\n\t\t\tstatusExpression =\n\t\t\t\t\tIF([Goal] >= [Total] * 1.1, 1,\n\t\t\t\t\t    IF([Total] > 0, 0, -1))\n\t\t\tstatusGraphic: Traffic Light - Single\n\t\t\ttargetExpression = [Total] * 1.1\n\t\tlineageTag: g\n",
            );
        assert_ne!(scrambled, DESKTOP);
        let written = |table: &str| {
            let files = [
                ("definition/model.tmdl", "model Model\n"),
                ("definition/tables/Sales.tmdl", table),
            ]
            .map(|(p, t)| (p.to_owned(), t.to_owned()));
            let loaded = crate::load_model(&files).unwrap_or_else(|e| panic!("{e}"));
            let text = |model: &Model| {
                write_model(model, None)
                    .into_iter()
                    .find(|(p, _)| p == "tables/Sales.tmdl")
                    .map(|(_, t)| t)
                    .unwrap_or_default()
            };
            (text(&loaded.model), loaded.model, text)
        };
        let (desktop, model, text) = written(DESKTOP);
        pretty_assertions::assert_eq!(desktop, DESKTOP);
        pretty_assertions::assert_eq!(written(&scrambled).0, DESKTOP);
        // TOM JSON (TMSL) keeps them as objects of strings and line lists.
        let mut tmsl = model;
        let Some(sales) = tmsl.tables.first_mut() else {
            panic!("no table");
        };
        let detail_rows = serde_json::json!({
            "expression": "SELECTCOLUMNS(Sales, \"Amount\", Sales[Amount])"
        });
        sales.extra.insert(
            DEFAULT_DETAIL_ROWS_DEFINITION.into(),
            PropValue::Json(detail_rows.clone()),
        );
        sales.measures[0]
            .extra
            .insert(DETAIL_ROWS_DEFINITION.into(), PropValue::Json(detail_rows));
        sales.measures[1].extra.insert(
            KPI.into(),
            PropValue::Json(serde_json::json!({
                "trendExpression": "SIGN([Total])",
                "statusExpression": [
                    "IF([Goal] >= [Total] * 1.1, 1,",
                    "    IF([Total] > 0, 0, -1))"
                ],
                "trendGraphic": "Standard Arrow",
                "statusGraphic": "Traffic Light - Single",
                "targetExpression": "[Total] * 1.1"
            })),
        );
        pretty_assertions::assert_eq!(text(&tmsl), DESKTOP);
    }

    #[test]
    fn json_lines_are_never_written_as_json_arrays() {
        let mut model = Model::default();
        let mut sales = pbi_model::Table {
            name: "Sales".into(),
            ..Default::default()
        };
        let mut goal = Measure {
            name: "Goal".into(),
            expression: "1".into(),
            ..Default::default()
        };
        // TOM JSON lines in descriptions, and a member that is not text.
        goal.extra.insert(
            KPI.into(),
            PropValue::Json(serde_json::json!({
                "statusDescription": ["Red", "or green"],
                "statusExpression": ["VAR x = 1", "RETURN x"],
                "statusGraphic": 3
            })),
        );
        goal.extra.insert(
            "custom".into(),
            PropValue::Json(serde_json::json!({"sourceExpression": ["1 +", "2"]})),
        );
        sales.measures.push(goal);
        model.tables.push(sales);
        let text = write_model(&model, None)
            .into_iter()
            .find(|(p, _)| p == "tables/Sales.tmdl")
            .map(|(_, t)| t)
            .unwrap_or_default();
        pretty_assertions::assert_eq!(
            text,
            "table Sales\n\n\tmeasure Goal = 1\n\t\tcustom\n\t\t\tsourceExpression =\n\t\t\t\t\t1 +\n\t\t\t\t\t2\n\n\t\tkpi\n\t\t\tstatusGraphic: 3\n\t\t\tstatusDescription: Red or green\n\t\t\tstatusExpression =\n\t\t\t\tVAR x = 1\n\t\t\t\tRETURN x\n"
        );
        let files = [
            (
                "definition/model.tmdl".to_owned(),
                "model Model\n".to_owned(),
            ),
            ("definition/tables/Sales.tmdl".to_owned(), text),
        ];
        let loaded = crate::load_model(&files).unwrap_or_else(|e| panic!("{e}"));
        let extra = &loaded.model.tables[0].measures[0].extra;
        let kpi = extra.get(KPI).and_then(pbi_model::Kpi::from_prop);
        assert_eq!(
            kpi.as_ref().map(|k| (
                k.status_description.as_deref(),
                k.status_expression.as_deref()
            )),
            Some((Some("Red or green"), Some("VAR x = 1\nRETURN x")))
        );
        let Some(PropValue::Object(custom)) = extra.get("custom") else {
            panic!("custom is an object: {extra:?}");
        };
        assert_eq!(
            custom.properties.get("sourceExpression"),
            Some(&PropValue::Expression("1 +\n2".into()))
        );
    }

    #[test]
    fn an_edited_desktop_file_keeps_its_style_and_unchanged_children() {
        let table = "table Sales\r\n\tlineageTag: t\r\n\r\n\tmeasure Total = SUM(Sales[Amount])\r\n\t\tformatString: \"0.00\"\r\n\t\tlineageTag: m\r\n\r\n\tcolumn Amount\r\n\t\tdataType: double\r\n\t\tlineageTag: c\r\n\t\tsummarizeBy: sum\r\n\t\tsourceColumn: \"Amount\"\r\n\r\n\t\tannotation SummarizationSetBy = Automatic\r\n\r\n";
        let files = [
            ("definition/model.tmdl", "model Model\r\n\r\n"),
            ("definition/tables/Sales.tmdl", table),
        ]
        .map(|(p, t)| (p.to_owned(), t.to_owned()));
        let loaded = crate::load_model(&files).unwrap_or_else(|e| panic!("{e}"));
        let mut model = loaded.model.clone();
        let Some(sales) = model.tables.first_mut() else {
            panic!("no table");
        };
        let mut added = sales.measures[0].clone();
        added.name = "Double".into();
        added.expression = "[Total] * 2".into();
        added.format_string = None;
        added.lineage_tag = Some("n".into());
        sales.measures.push(added);
        sales.columns[0].is_hidden = true;
        let mut extra = sales.clone();
        extra.name = "Extra".into();
        model.tables.push(extra);
        let out = write_model_preserving(&model, None, &loaded.files);
        let file = |name: &str| {
            out.iter()
                .find(|(p, _)| p == name)
                .map(|(_, t)| t.clone())
                .unwrap_or_default()
        };
        // The unchanged measure and the column's unchanged lines keep their
        // quotes; CRLF and the blank last line stay.
        assert_eq!(
            file("tables/Sales.tmdl"),
            table.replace(
                "\t\tlineageTag: m\r\n\r\n\tcolumn Amount\r\n\t\tdataType: double\r\n",
                "\t\tlineageTag: m\r\n\r\n\tmeasure Double = [Total] * 2\r\n\t\tlineageTag: n\r\n\r\n\tcolumn Amount\r\n\t\tdataType: double\r\n\t\tisHidden\r\n",
            )
        );
        // A new file takes the style of the project.
        let new = file("tables/Extra.tmdl");
        assert!(new.starts_with("table Extra\r\n"), "{new:?}");
        assert!(new.ends_with("Automatic\r\n\r\n"), "{new:?}");
        assert!(!new.replace("\r\n", "").contains('\n'), "{new:?}");
    }
}
