// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! `Xml.Document` and `Xml.Tables`. quick-xml reads the text without a DTD: a document that
//! declares one is refused, so only the five predefined entities and character references are
//! expanded and nothing external is read. Parsing is capped in nodes and nesting depth, and the
//! values are built under the interpreter's step and depth limits. The table shapes follow
//! Power BI Desktop's results (reference/groundtruth, suite m-functions).

use std::collections::HashMap;
use std::sync::Arc;

use quick_xml::XmlVersion;
use quick_xml::events::{BytesRef, Event};
use quick_xml::name::ResolveResult;
use quick_xml::reader::NsReader;

use super::Builder;
use super::args::{arg, int_arg};
use super::csv::decode_bytes;
use crate::ast::PrimitiveType;
use crate::eval::interp::{Interp, convert_error};
use crate::merror::{LimitKind, MError, error_chain};
use crate::value::{Lazy, TableValue, TypeValue, Value};

/// How deeply elements may nest.
const MAX_DEPTH: usize = 256;

/// How many elements, attributes and text nodes one document may hold.
const MAX_NODES: usize = 1 << 20;

/// The column of an element's own text in `Xml.Tables`.
const TEXT_COLUMN: &str = "Element:Text";

/// The prefix of attribute columns in `Xml.Tables`.
const ATTRIBUTE_PREFIX: &str = "Attribute:";

/// Desktop's message for a document it cannot read; the parser's own detail follows it.
const XML_FAILED: &str =
    "Xml processing failed. Either the input is invalid or it isn't supported.";

pub(super) fn register(b: &mut Builder) {
    b.func(
        "Xml.Tables",
        &["contents", "?options", "?encoding"],
        xml_tables,
    );
    b.func("Xml.Document", &["contents", "?encoding"], xml_document);
}

struct Element {
    /// The local name.
    name: String,
    /// The name as written, with its prefix.
    qname: String,
    namespace: String,
    /// The attributes, without namespace declarations.
    attributes: Vec<Attribute>,
    /// Every attribute as written (name with prefix, value), declarations included.
    written: Vec<(String, String)>,
    /// Written as `<a/>` rather than `<a></a>`.
    self_closing: bool,
    children: Vec<Node>,
}

struct Attribute {
    name: String,
    namespace: String,
    value: String,
}

enum Node {
    Element(Element),
    Text(String),
    CData(String),
}

fn is_xml_space(text: &str) -> bool {
    text.chars().all(|c| matches!(c, ' ' | '\t' | '\r' | '\n'))
}

impl Element {
    fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|c| match c {
            Node::Element(e) => Some(e),
            Node::Text(_) | Node::CData(_) => None,
        })
    }

    fn has_elements(&self) -> bool {
        self.elements().next().is_some()
    }

    /// The element's direct text (text and CDATA children joined).
    fn own_text(&self) -> String {
        self.children
            .iter()
            .filter_map(|c| match c {
                Node::Text(t) | Node::CData(t) => Some(t.as_str()),
                Node::Element(_) => None,
            })
            .collect()
    }

    /// Whether the element has text or CDATA beyond whitespace.
    fn has_text(&self) -> bool {
        self.children.iter().any(|c| match c {
            Node::Text(t) => !is_xml_space(t),
            Node::CData(_) => true,
            Node::Element(_) => false,
        })
    }

    /// An element with neither attributes nor child elements.
    fn is_simple(&self) -> bool {
        self.attributes.is_empty() && !self.has_elements()
    }
}

/// Desktop's `DataFormat.Error` for a document it cannot read, with the document as the detail.
fn xml_error(input: &str, detail: impl std::fmt::Display) -> MError {
    MError::Evaluation {
        reason: "DataFormat.Error".into(),
        message: format!("{XML_FAILED} (Internal error: {detail})"),
        detail: Some(Box::new(Value::text(input))),
        location: None,
        fields: None,
    }
}

/// The document's text: text as is, binary decoded with the encoding (byte order mark sniffing
/// and UTF-8 by default).
fn contents_text(it: &Interp, args: &[Value], encoding: usize) -> Result<String, MError> {
    let codepage = int_arg(args, encoding)?.and_then(|n| u32::try_from(n).ok());
    let text = match arg(args, 0) {
        Value::Text(t) => t.to_string(),
        Value::Binary(b) => decode_bytes(&b.bytes(it.opts.limits.max_binary_bytes)?, codepage)?,
        other => return Err(convert_error(other, "Text")),
    };
    Ok(match text.strip_prefix('\u{feff}') {
        Some(rest) => rest.to_string(),
        None => text,
    })
}

/// Reads a document into the tree of its root element.
struct Parser<'a> {
    input: &'a str,
    stack: Vec<Element>,
    root: Option<Element>,
    nodes: usize,
}

impl Parser<'_> {
    fn error(&self, detail: impl std::fmt::Display) -> MError {
        xml_error(self.input, detail)
    }

    fn count(&mut self) -> Result<(), MError> {
        self.nodes = self.nodes.saturating_add(1);
        if self.nodes > MAX_NODES {
            return Err(MError::limit(LimitKind::Rows, MAX_NODES as u64));
        }
        Ok(())
    }

    fn namespace_of(&self, resolved: ResolveResult<'_>) -> Result<String, MError> {
        match resolved {
            ResolveResult::Bound(ns) => Ok(ns.0.to_string()),
            ResolveResult::Unbound => Ok(String::new()),
            ResolveResult::Unknown(prefix) => {
                Err(self.error(format!("the namespace prefix `{prefix}` is not declared")))
            }
        }
    }

    /// Appends text to the open element, merging it with the text just before it.
    fn push_text(&mut self, text: &str) -> Result<(), MError> {
        let Some(open) = self.stack.last_mut() else {
            if is_xml_space(text) {
                return Ok(());
            }
            return Err(self.error("there is text outside the root element"));
        };
        match open.children.last_mut() {
            Some(Node::Text(t)) => t.push_str(text),
            _ => open.children.push(Node::Text(text.to_string())),
        }
        Ok(())
    }

    fn push_cdata(&mut self, text: &str) -> Result<(), MError> {
        let Some(open) = self.stack.last_mut() else {
            return Err(self.error("there is a CDATA section outside the root element"));
        };
        open.children.push(Node::CData(text.to_string()));
        Ok(())
    }

    fn general_ref(&self, reference: &BytesRef<'_>) -> Result<String, MError> {
        if let Some(ch) = reference
            .resolve_char_ref()
            .map_err(|e| self.error(error_chain(&e)))?
        {
            return Ok(ch.to_string());
        }
        let name: &str = reference;
        quick_xml::escape::resolve_predefined_entity(name)
            .map(str::to_string)
            .ok_or_else(|| self.error(format!("the entity `&{name};` is not defined")))
    }

    /// Attaches a finished element to its parent, or makes it the root.
    fn close(&mut self, done: Element) -> Result<(), MError> {
        match self.stack.last_mut() {
            Some(parent) => parent.children.push(Node::Element(done)),
            None if self.root.is_some() => {
                return Err(self.error("the document has more than one root element"));
            }
            None => self.root = Some(done),
        }
        Ok(())
    }

    fn parse(mut self, it: &Interp) -> Result<Element, MError> {
        let mut reader = NsReader::from_str(self.input);
        reader.config_mut().trim_text(false);
        loop {
            let event = reader
                .read_event()
                .map_err(|e| self.error(error_chain(&e)))?;
            self.count()?;
            it.tick()?;
            let (start, empty) = match event {
                Event::Start(e) => (e, false),
                Event::Empty(e) => (e, true),
                Event::End(_) => {
                    let Some(done) = self.stack.pop() else {
                        return Err(self.error("an end tag has no start tag"));
                    };
                    self.close(done)?;
                    continue;
                }
                Event::Text(t) => {
                    self.push_text(&t.xml10_content())?;
                    continue;
                }
                Event::CData(t) => {
                    self.push_cdata(&t.xml10_content())?;
                    continue;
                }
                Event::GeneralRef(r) => {
                    let text = self.general_ref(&r)?;
                    self.push_text(&text)?;
                    continue;
                }
                Event::DocType(_) => {
                    return Err(self.error("documents that declare a DTD are not supported"));
                }
                Event::Comment(_) | Event::Decl(_) | Event::PI(_) => continue,
                Event::Eof => break,
            };
            if self.root.is_some() {
                return Err(self.error("the document has more than one root element"));
            }
            if self.stack.len() >= MAX_DEPTH {
                return Err(MError::limit(LimitKind::Depth, MAX_DEPTH as u64));
            }
            let (resolved, local) = reader.resolver().resolve_element(start.name());
            let mut element = Element {
                name: local.as_ref().to_string(),
                qname: start.name().0.to_string(),
                namespace: self.namespace_of(resolved)?,
                attributes: Vec::new(),
                written: Vec::new(),
                self_closing: empty,
                children: Vec::new(),
            };
            for attr in start.attributes() {
                let attr = attr.map_err(|e| self.error(error_chain(&e)))?;
                self.count()?;
                let key: &str = attr.key.as_ref();
                let value = attr
                    .normalized_value(XmlVersion::Implicit1_0)
                    .map_err(|e| self.error(error_chain(&e)))?
                    .into_owned();
                element.written.push((key.to_string(), value.clone()));
                if key == "xmlns" || key.starts_with("xmlns:") {
                    continue;
                }
                let (resolved, local) = reader.resolver().resolve_attribute(attr.key);
                element.attributes.push(Attribute {
                    name: local.as_ref().to_string(),
                    namespace: self.namespace_of(resolved)?,
                    value,
                });
            }
            if empty {
                self.close(element)?;
            } else {
                self.stack.push(element);
            }
        }
        if !self.stack.is_empty() {
            return Err(self.error("the document ended before its elements were closed"));
        }
        match self.root.take() {
            Some(root) => Ok(root),
            None => Err(self.error("the document has no root element")),
        }
    }
}

fn parse(it: &Interp, input: &str) -> Result<Element, MError> {
    Parser {
        input,
        stack: Vec::new(),
        root: None,
        nodes: 0,
    }
    .parse(it)
}

fn text_type() -> TypeValue {
    TypeValue::primitive(PrimitiveType::Text)
}

fn make_table(
    names: Vec<Arc<str>>,
    types: Vec<TypeValue>,
    rows: Vec<Vec<Value>>,
) -> Result<Value, MError> {
    let rows = rows
        .into_iter()
        .map(|r| r.into_iter().map(Lazy::Value).collect())
        .collect();
    Ok(Value::Table(
        TableValue::from_rows(names, rows)?.with_types(types),
    ))
}

// ---------------------------------------------------------------------------------------------
// Xml.Tables
// ---------------------------------------------------------------------------------------------

/// `Xml.Tables(contents, options, encoding)`: the root element as [`present`] shows it. The
/// options record is accepted; none of its fields changes the result.
fn xml_tables(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    match arg(args, 1) {
        Value::Null | Value::Record(_) => {}
        other => return Err(convert_error(other, "Record")),
    }
    let text = contents_text(it, args, 2)?;
    let root = parse(it, &text)?;
    present(it, &[&root], &mut 0)
}

/// The kinds of `Xml.Tables` columns, in the order they appear.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Column {
    /// Child elements of one local name.
    Children,
    /// The element's text (only when it has no child elements).
    Text,
    /// An attribute without a namespace: `Attribute:name`.
    Attribute,
    /// The attributes of one namespace, named by the namespace.
    Namespace,
}

enum Cell<'a> {
    Text(&'a str),
    OwnText(String),
    Children(Vec<&'a Element>),
    Attributes(Vec<&'a Attribute>),
}

impl Cell<'_> {
    /// Whether the cell's value is a table: every cell but text, attribute values and a single
    /// child element without attributes or children (shown as its text).
    fn is_table(&self) -> bool {
        match self {
            Cell::Text(_) | Cell::OwnText(_) => false,
            Cell::Children(els) => !matches!(els.as_slice(), [one] if one.is_simple()),
            Cell::Attributes(_) => true,
        }
    }
}

type Row<'a> = Vec<(Column, String, Cell<'a>)>;

/// An element as a row: a column per child element name (in the order the names first appear),
/// `Element:Text` when it has text and no child elements, `Attribute:name` per attribute, and a
/// column per attribute namespace.
fn row_of<'a>(it: &Interp, e: &'a Element) -> Result<Row<'a>, MError> {
    let mut row: Row<'a> = Vec::new();
    let mut children: HashMap<&'a str, usize> = HashMap::new();
    for c in e.elements() {
        it.tick()?;
        match children.get(c.name.as_str()).and_then(|&i| row.get_mut(i)) {
            Some((_, _, Cell::Children(els))) => els.push(c),
            _ => {
                children.insert(&c.name, row.len());
                row.push((Column::Children, c.name.clone(), Cell::Children(vec![c])));
            }
        }
    }
    if !e.has_elements() && e.has_text() {
        row.push((
            Column::Text,
            TEXT_COLUMN.into(),
            Cell::OwnText(e.own_text()),
        ));
    }
    for at in e.attributes.iter().filter(|at| at.namespace.is_empty()) {
        it.tick()?;
        row.push((
            Column::Attribute,
            format!("{ATTRIBUTE_PREFIX}{}", at.name),
            Cell::Text(&at.value),
        ));
    }
    let mut namespaces: HashMap<&'a str, usize> = HashMap::new();
    for at in e.attributes.iter().filter(|at| !at.namespace.is_empty()) {
        it.tick()?;
        match namespaces
            .get(at.namespace.as_str())
            .and_then(|&i| row.get_mut(i))
        {
            Some((_, _, Cell::Attributes(ats))) => ats.push(at),
            _ => {
                namespaces.insert(&at.namespace, row.len());
                row.push((
                    Column::Namespace,
                    at.namespace.clone(),
                    Cell::Attributes(vec![at]),
                ));
            }
        }
    }
    Ok(row)
}

/// The rows of elements.
fn rows_of<'a>(it: &Interp, els: &[&'a Element]) -> Result<Vec<Row<'a>>, MError> {
    els.iter().map(|e| row_of(it, e)).collect()
}

/// Charges a grid of `rows` × `columns` values to the call's byte budget (`used`, against the
/// value-size limit): the columns are the union over all rows, so a sparse table could otherwise
/// grow quadratically in the document's size.
fn charge_grid(it: &Interp, used: &mut usize, rows: usize, columns: usize) -> Result<(), MError> {
    let total = rows
        .checked_mul(columns)
        .and_then(|n| n.checked_mul(std::mem::size_of::<Value>()))
        .and_then(|n| n.checked_add(*used))
        .ok_or_else(|| MError::limit(LimitKind::Bytes, it.opts.limits.max_binary_bytes))?;
    it.check_bytes(total)?;
    *used = total;
    Ok(())
}

/// Elements as a table: when there is one element and every cell of its row is a table, a
/// `Name`, `Table` table of its columns, each presented the same way; else a table of their rows.
/// `used` is the bytes of cells built so far ([`charge_grid`]).
fn present(it: &Interp, els: &[&Element], used: &mut usize) -> Result<Value, MError> {
    let _guard = it.enter()?;
    let rows = rows_of(it, els)?;
    if let [row] = rows.as_slice()
        && row.iter().all(|(_, _, c)| c.is_table())
    {
        let mut out = Vec::with_capacity(row.len());
        for (_, name, cell) in row {
            it.tick()?;
            let table = match cell {
                Cell::Children(children) => present(it, children, used)?,
                other => cell_value(it, other, used)?,
            };
            out.push(vec![Value::text(name.as_str()), table]);
            it.check_rows(out.len())?;
        }
        return make_table(
            vec!["Name".into(), "Table".into()],
            vec![text_type(), TypeValue::primitive(PrimitiveType::Table)],
            out,
        );
    }
    rows_table(it, rows, used)
}

/// A cell's value: text, the text of a single simple child element, or a table.
fn cell_value(it: &Interp, cell: &Cell<'_>, used: &mut usize) -> Result<Value, MError> {
    match cell {
        Cell::Text(t) => Ok(Value::text(*t)),
        Cell::OwnText(t) => Ok(Value::text(t.as_str())),
        Cell::Children(els) => match els.as_slice() {
            [one] if one.is_simple() => Ok(Value::text(one.own_text())),
            _ => rows_table(it, rows_of(it, els)?, used),
        },
        Cell::Attributes(ats) => {
            charge_grid(it, used, 1, ats.len())?;
            let names = ats
                .iter()
                .map(|at| Arc::from(format!("{ATTRIBUTE_PREFIX}{}", at.name)))
                .collect();
            let types = vec![text_type(); ats.len()];
            let row = ats
                .iter()
                .map(|at| Value::text(at.value.as_str()))
                .collect();
            make_table(names, types, vec![row])
        }
    }
}

/// Rows as a table: the columns of every row (by kind, then in the order they first appear), a
/// missing cell null. A column is typed text or table when all its values are.
fn rows_table(it: &Interp, rows: Vec<Row<'_>>, used: &mut usize) -> Result<Value, MError> {
    let _guard = it.enter()?;
    let mut columns: Vec<(Column, &str)> = Vec::new();
    let mut seen: HashMap<(Column, &str), usize> = HashMap::new();
    let mut kinds: Vec<Column> = rows.iter().flatten().map(|(k, _, _)| *k).collect();
    kinds.sort();
    kinds.dedup();
    for kind in kinds {
        for (k, name, _) in rows.iter().flatten() {
            if *k == kind && !seen.contains_key(&(kind, name.as_str())) {
                seen.insert((kind, name.as_str()), columns.len());
                columns.push((kind, name));
            }
        }
    }
    charge_grid(it, used, rows.len(), columns.len())?;
    let mut values: Vec<Vec<Value>> = Vec::with_capacity(rows.len());
    for row in &rows {
        it.tick()?;
        let mut out = vec![Value::Null; columns.len()];
        for (kind, name, cell) in row {
            if let Some(slot) = seen
                .get(&(*kind, name.as_str()))
                .and_then(|i| out.get_mut(*i))
            {
                *slot = cell_value(it, cell, used)?;
            }
        }
        values.push(out);
        it.check_rows(values.len())?;
    }
    let types = (0..columns.len())
        .map(|i| {
            let cells = values.iter().filter_map(|r| r.get(i));
            let mut nullable = false;
            let mut kind: Option<PrimitiveType> = None;
            for v in cells {
                let this = match v {
                    Value::Null => {
                        nullable = true;
                        continue;
                    }
                    Value::Table(_) => PrimitiveType::Table,
                    _ => PrimitiveType::Text,
                };
                match kind {
                    None => kind = Some(this),
                    Some(k) if k == this => {}
                    Some(_) => return TypeValue::any(),
                }
            }
            match kind {
                None => TypeValue::any(),
                Some(k) if nullable => TypeValue::primitive(k).nullable(),
                Some(k) => TypeValue::primitive(k),
            }
        })
        .collect();
    let names = columns.iter().map(|(_, n)| Arc::from(*n)).collect();
    make_table(names, types, values)
}

// ---------------------------------------------------------------------------------------------
// Xml.Document
// ---------------------------------------------------------------------------------------------

/// `Xml.Document(contents, encoding)`: the root element as a one-row table of
/// [`document_table`]'s shape.
fn xml_document(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    let text = contents_text(it, args, 1)?;
    let root = parse(it, &text)?;
    document_table(it, &[&root])
}

/// Elements as rows `Name`, `Namespace`, `Value`, `Attributes` (a table `Name`, `Namespace`,
/// `Value`).
fn document_table(it: &Interp, els: &[&Element]) -> Result<Value, MError> {
    let _guard = it.enter()?;
    let mut rows = Vec::with_capacity(els.len());
    for e in els {
        it.tick()?;
        let attrs = e
            .attributes
            .iter()
            .map(|at| {
                vec![
                    Value::text(at.name.as_str()),
                    Value::text(at.namespace.as_str()),
                    Value::text(at.value.as_str()),
                ]
            })
            .collect();
        let attributes = make_table(
            vec!["Name".into(), "Namespace".into(), "Value".into()],
            vec![text_type(), text_type(), text_type()],
            attrs,
        )?;
        rows.push(vec![
            Value::text(e.name.as_str()),
            Value::text(e.namespace.as_str()),
            element_value(it, e)?,
            attributes,
        ]);
        it.check_rows(rows.len())?;
    }
    make_table(
        vec![
            "Name".into(),
            "Namespace".into(),
            "Value".into(),
            "Attributes".into(),
        ],
        vec![
            text_type(),
            text_type(),
            TypeValue::any(),
            TypeValue::primitive(PrimitiveType::Table),
        ],
        rows,
    )
}

/// An element's `Value`: a table of its child elements when it has no text beyond whitespace
/// (empty when it has no children either), the text of a lone CDATA section, else its content
/// as XML text (text escaped, child elements written out).
fn element_value(it: &Interp, e: &Element) -> Result<Value, MError> {
    if !e.has_text() {
        let children: Vec<&Element> = e.elements().collect();
        return document_table(it, &children);
    }
    if let [Node::CData(t)] = e.children.as_slice() {
        return Ok(Value::text(t.as_str()));
    }
    let mut out = String::new();
    write_nodes(it, &e.children, &mut out)?;
    Ok(Value::text(out))
}

fn write_nodes(it: &Interp, nodes: &[Node], out: &mut String) -> Result<(), MError> {
    let _guard = it.enter()?;
    for node in nodes {
        it.tick()?;
        match node {
            Node::Text(t) => escape_into(t, false, out),
            Node::CData(t) => {
                out.push_str("<![CDATA[");
                out.push_str(t);
                out.push_str("]]>");
            }
            Node::Element(e) => {
                out.push('<');
                out.push_str(&e.qname);
                for (name, value) in &e.written {
                    out.push(' ');
                    out.push_str(name);
                    out.push_str("=\"");
                    escape_into(value, true, out);
                    out.push('"');
                }
                if e.children.is_empty() && e.self_closing {
                    out.push_str(" />");
                } else {
                    out.push('>');
                    write_nodes(it, &e.children, out)?;
                    out.push_str("</");
                    out.push_str(&e.qname);
                    out.push('>');
                }
            }
        }
    }
    Ok(())
}

/// Escapes text for element content, or for a double-quoted attribute value.
fn escape_into(text: &str, attribute: bool, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            '\t' if attribute => out.push_str("&#x9;"),
            '\n' if attribute => out.push_str("&#xA;"),
            '\r' if attribute => out.push_str("&#xD;"),
            _ => out.push(c),
        }
    }
}
