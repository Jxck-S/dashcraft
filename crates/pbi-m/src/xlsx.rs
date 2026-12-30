//! Hardened streaming OOXML (`.xlsx`) workbook reader.
//!
//! Decodes unencrypted `.xlsx` ZIP packages in pure Rust with:
//! - upfront OLE encryption magic detection before opening the ZIP directory,
//! - ZIP/relationship path confinement within `xl/`,
//! - single shared memory budget across decompressed XML streams and shared strings,
//! - per-event `quick-xml` byte bounds and `<sst uniqueCount>` pre-checks,
//! - strict monotonicity and Excel bound validation on rows, columns, and tables, and
//! - per-cell `DataFormat.Error` preservation for formula error cells (`t="e"`).

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::io::{self, BufReader, Cursor, Read};
use std::rc::Rc;
use std::sync::Arc;

use chrono::{Duration, NaiveDate, NaiveTime};
use quick_xml::Reader;
use quick_xml::events::{BytesRef, BytesStart, Event};
use zip::ZipArchive;

use crate::ast::PrimitiveType;
use crate::merror::{LimitKind, MError, error_chain};
use crate::value::{Facet, Lazy, TableValue, TypeValue, Value};

pub const MAX_EXCEL_ROWS: u32 = 1_048_576;
pub const MAX_EXCEL_COLS: u32 = 16_384;
pub const DEFAULT_MAX_BYTES: usize = 64 * 1024 * 1024;
pub const DEFAULT_MAX_EVENT_BYTES: usize = 4 * 1024 * 1024;
pub const DEFAULT_MAX_SHARED_STRINGS: usize = 2_000_000;

/// Package caps (the ratio as in `pbi-core`'s container limits); the decompressed bytes
/// actually read are metered separately by [`XlsxLimits::max_bytes`].
const MAX_ZIP_ENTRIES: usize = 10_000;
const MAX_COMPRESSION_RATIO: u64 = 1000;
const RATIO_CHECK_MIN_SIZE: u64 = 1024 * 1024;
const OLE_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
const REL_WORKSHEET_SUFFIX: &str = "/worksheet";
const REL_SHARED_STRINGS_SUFFIX: &str = "/sharedStrings";
const REL_STYLES_SUFFIX: &str = "/styles";
const REL_TABLE_SUFFIX: &str = "/table";

/// Resource limits enforced while decoding an `.xlsx` workbook.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XlsxLimits {
    /// Total decompressed bytes and shared-string storage allowed across one read.
    pub max_bytes: usize,
    /// Maximum byte length of any single `quick-xml` event buffer.
    pub max_event_bytes: usize,
    /// Maximum `uniqueCount` or entry count allowed in `xl/sharedStrings.xml`.
    pub max_shared_strings: usize,
    /// Maximum row span allowed in a sheet or table (`<= MAX_EXCEL_ROWS`).
    pub max_rows: usize,
}

impl Default for XlsxLimits {
    fn default() -> Self {
        Self {
            max_bytes: DEFAULT_MAX_BYTES,
            max_event_bytes: DEFAULT_MAX_EVENT_BYTES,
            max_shared_strings: DEFAULT_MAX_SHARED_STRINGS,
            max_rows: MAX_EXCEL_ROWS as usize,
        }
    }
}

/// Kind of workbook navigation entry returned by `Excel.Workbook`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkbookItemKind {
    Sheet,
    Table,
}

impl WorkbookItemKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sheet => "Sheet",
            Self::Table => "Table",
        }
    }
}

/// Metadata summary for a worksheet or named Excel table inside an `.xlsx` workbook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkbookItemInfo {
    pub name: String,
    pub item: String,
    pub kind: WorkbookItemKind,
    pub hidden: bool,
    pub column_names: Vec<String>,
    pub row_count_hint: Option<usize>,
}

/// Inspects workbook structure (sheets, Excel tables, column names, row hints) while
/// enforcing all hardening limits on container metadata, shared strings, styles, and tables.
pub fn inspect_workbook(
    bytes: &[u8],
    limits: &XlsxLimits,
) -> Result<Vec<WorkbookItemInfo>, MError> {
    let mut pkg = WorkbookPackage::open(bytes, limits)?;
    let mut items = Vec::with_capacity(pkg.sheets.len() + pkg.tables.len());
    for i in 0..pkg.sheets.len() {
        let name = pkg.sheets[i].name.clone();
        let path = pkg.sheets[i].path.clone();
        let hidden = pkg.sheets[i].hidden;
        let row_hint = pkg.sheet_row_hint(&path)?;
        items.push(WorkbookItemInfo {
            name: name.clone(),
            item: name,
            kind: WorkbookItemKind::Sheet,
            hidden,
            column_names: Vec::new(),
            row_count_hint: row_hint,
        });
    }
    for table in &pkg.tables {
        let data_rows = table.data_row_count() as usize;
        items.push(WorkbookItemInfo {
            name: table.name.clone(),
            item: table.name.clone(),
            kind: WorkbookItemKind::Table,
            hidden: false,
            column_names: table.column_names.clone(),
            row_count_hint: Some(data_rows),
        });
    }
    Ok(items)
}

/// Reads all worksheets and tables into Power Query's `[Name, Data, Item, Kind, Hidden]`
/// navigation table.
pub fn read_workbook(
    bytes: &[u8],
    use_headers: bool,
    delay_types: bool,
    limits: &XlsxLimits,
) -> Result<TableValue, MError> {
    let mut pkg = WorkbookPackage::open(bytes, limits)?;
    let total = pkg.sheets.len() + pkg.tables.len();
    let mut nav_rows: Vec<Vec<Lazy>> = Vec::with_capacity(total);

    // Cache decoded sparse grids by worksheet path so a Sheet and any Tables on the same
    // worksheet share a single streaming XML parse.
    let mut grid_cache: HashMap<String, SparseSheet> = HashMap::new();

    for i in 0..pkg.sheets.len() {
        let sheet = pkg.sheets[i].clone();
        let grid = match grid_cache.get(&sheet.path) {
            Some(cached) => cached,
            None => {
                let parsed = pkg.read_sheet(&sheet.path)?;
                grid_cache.entry(sheet.path.clone()).or_insert(parsed)
            }
        };
        let table = grid.to_sheet_table(use_headers, delay_types, &pkg.budget, limits.max_rows)?;
        nav_rows.push(vec![
            Lazy::Value(Value::Text(Arc::from(sheet.name.as_str()))),
            Lazy::Value(Value::Table(table)),
            Lazy::Value(Value::Text(Arc::from(sheet.name.as_str()))),
            Lazy::Value(Value::Text(Arc::from(WorkbookItemKind::Sheet.as_str()))),
            Lazy::Value(Value::Logical(sheet.hidden)),
        ]);
    }

    for i in 0..pkg.tables.len() {
        let tbl = pkg.tables[i].clone();
        let grid = match grid_cache.get(&tbl.sheet_path) {
            Some(cached) => cached,
            None => {
                let parsed = pkg.read_sheet(&tbl.sheet_path)?;
                grid_cache.entry(tbl.sheet_path.clone()).or_insert(parsed)
            }
        };
        let table = grid.slice_defined_table(&tbl, delay_types, &pkg.budget, limits.max_rows)?;
        nav_rows.push(vec![
            Lazy::Value(Value::Text(Arc::from(tbl.name.as_str()))),
            Lazy::Value(Value::Table(table)),
            Lazy::Value(Value::Text(Arc::from(tbl.name.as_str()))),
            Lazy::Value(Value::Text(Arc::from(WorkbookItemKind::Table.as_str()))),
            Lazy::Value(Value::Logical(false)),
        ]);
    }

    let names: Vec<Arc<str>> = vec![
        Arc::from("Name"),
        Arc::from("Data"),
        Arc::from("Item"),
        Arc::from("Kind"),
        Arc::from("Hidden"),
    ];
    let types = vec![
        TypeValue::text(),
        TypeValue::primitive(PrimitiveType::Table),
        TypeValue::text(),
        TypeValue::text(),
        TypeValue::primitive(PrimitiveType::Logical),
    ];
    build_table_from_rows_with_types(names, types, nav_rows)
}

/// Reads a single named worksheet or Excel table from `.xlsx` bytes directly as a [`TableValue`].
pub fn read_workbook_item(
    bytes: &[u8],
    item: &str,
    kind: Option<WorkbookItemKind>,
    use_headers: bool,
    limits: &XlsxLimits,
) -> Result<TableValue, MError> {
    let mut pkg = WorkbookPackage::open(bytes, limits)?;
    if matches!(kind, None | Some(WorkbookItemKind::Table))
        && let Some(tbl) = pkg
            .tables
            .iter()
            .find(|t| t.name == item || t.display_name == item)
            .cloned()
    {
        let grid = pkg.read_sheet(&tbl.sheet_path)?;
        return grid.slice_defined_table(&tbl, false, &pkg.budget, limits.max_rows);
    }
    if matches!(kind, None | Some(WorkbookItemKind::Sheet))
        && let Some(sheet) = pkg.sheets.iter().find(|s| s.name == item).cloned()
    {
        let grid = pkg.read_sheet(&sheet.path)?;
        return grid.to_sheet_table(use_headers, false, &pkg.budget, limits.max_rows);
    }
    Err(MError::expression(format!(
        "Workbook item `{item}` was not found."
    )))
}

// ---------------------------------------------------------------------------
// Memory budget and metered streaming XML reader
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct Budget {
    remaining: Rc<Cell<usize>>,
    limit: usize,
}

impl Budget {
    fn new(limit: usize) -> Self {
        Self {
            remaining: Rc::new(Cell::new(limit)),
            limit,
        }
    }

    fn charge(&self, bytes: usize) -> Result<(), MError> {
        let cur = self.remaining.get();
        let next = cur
            .checked_sub(bytes)
            .ok_or_else(|| MError::limit(LimitKind::Bytes, self.limit as u64))?;
        self.remaining.set(next);
        Ok(())
    }

    fn remaining(&self) -> usize {
        self.remaining.get()
    }
}

struct MeteredStream<R> {
    inner: R,
    budget: Budget,
}

impl<R: Read> Read for MeteredStream<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let avail = self.budget.remaining();
        if avail == 0 && !buf.is_empty() {
            return Err(io::Error::other(format!(
                "xlsx byte budget of {} bytes exceeded",
                self.budget.limit
            )));
        }
        let max_chunk = buf.len().min(avail.max(1));
        let n = self.inner.read(&mut buf[..max_chunk])?;
        if n > 0 {
            self.budget
                .charge(n)
                .map_err(|e| io::Error::other(e.to_string()))?;
        }
        Ok(n)
    }
}

struct XmlStream<R: Read> {
    reader: Reader<BufReader<MeteredStream<R>>>,
    buf: Vec<u8>,
    max_event_bytes: usize,
    budget_limit: usize,
}

impl<R: Read> XmlStream<R> {
    fn new(reader: R, budget: &Budget, max_event_bytes: usize) -> Self {
        let buf_cap = max_event_bytes.clamp(1, 8192);
        let metered = MeteredStream {
            inner: reader,
            budget: budget.clone(),
        };
        let mut xml = Reader::from_reader(BufReader::with_capacity(buf_cap, metered));
        xml.config_mut().trim_text(false);
        Self {
            reader: xml,
            buf: Vec::with_capacity(1024),
            max_event_bytes,
            budget_limit: budget.limit,
        }
    }

    fn next_event(&mut self) -> Result<Event<'_>, MError> {
        let start_pos = self.reader.buffer_position();
        self.buf.clear();
        let ev = self.reader.read_event_into(&mut self.buf).map_err(|e| {
            if let quick_xml::Error::Io(ref io_err) = e
                && io_err.to_string().contains("byte budget")
            {
                return MError::limit(LimitKind::Bytes, self.budget_limit as u64);
            }
            MError::data_format(format!("invalid XLSX XML: {}", error_chain(&e)))
        })?;
        let consumed = self.reader.buffer_position().saturating_sub(start_pos);
        if consumed > self.max_event_bytes as u64 {
            return Err(MError::limit(LimitKind::Bytes, self.max_event_bytes as u64));
        }
        Ok(ev)
    }
}

fn decode_attr(elem: &BytesStart<'_>, target: &str) -> Result<Option<String>, MError> {
    for attr in elem.attributes() {
        let attr = attr.map_err(|e| MError::data_format(format!("malformed XML attr: {e}")))?;
        let key = attr.key.as_ref();
        if key == target || xml_local_name(key) == target {
            let s = attr
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .map_err(|e| MError::data_format(format!("invalid XML attr value: {e}")))?;
            return Ok(Some(s.into_owned()));
        }
    }
    Ok(None)
}

/// Appends the text of an `&name;` or `&#n;` reference. quick-xml reports references as
/// separate events, never inside `Event::Text`; only XML's predefined entities exist here
/// because DTDs (and with them custom entities) are never expanded.
fn push_general_ref(out: &mut String, reference: &BytesRef<'_>) -> Result<(), MError> {
    let resolved = reference
        .resolve_char_ref()
        .map_err(|e| MError::data_format(format!("invalid XML character reference: {e}")))?;
    if let Some(ch) = resolved {
        out.push(ch);
        return Ok(());
    }
    let name: &str = reference;
    let text = quick_xml::escape::resolve_predefined_entity(name).ok_or_else(|| {
        MError::data_format(format!("unsupported XML entity reference `&{name};`"))
    })?;
    out.push_str(text);
    Ok(())
}

fn xml_local_name(name: &str) -> &str {
    match name.rsplit_once(':') {
        Some((_, local)) => local,
        None => name,
    }
}

// ---------------------------------------------------------------------------
// Package metadata, relationships, styles, shared strings, tables
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct SheetMeta {
    name: String,
    path: String,
    hidden: bool,
}

#[derive(Debug, Clone)]
struct DefinedTable {
    name: String,
    display_name: String,
    sheet_path: String,
    range: CellRange,
    header_rows: u32,
    totals_rows: u32,
    column_names: Vec<String>,
}

impl DefinedTable {
    fn data_row_count(&self) -> u32 {
        let span = self.range.end_row - self.range.start_row + 1;
        span.saturating_sub(self.header_rows + self.totals_rows)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CellRange {
    start_col: u32,
    start_row: u32,
    end_col: u32,
    end_row: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NumFormatKind {
    General,
    Date,
    Time,
    DateTime,
}

struct WorkbookPackage<'a> {
    archive: ZipArchive<Cursor<&'a [u8]>>,
    budget: Budget,
    max_event_bytes: usize,
    date1904: bool,
    sheets: Vec<SheetMeta>,
    tables: Vec<DefinedTable>,
    shared_strings: Vec<Arc<str>>,
    xf_formats: Vec<NumFormatKind>,
}

impl<'a> WorkbookPackage<'a> {
    fn open(bytes: &'a [u8], limits: &XlsxLimits) -> Result<Self, MError> {
        if bytes.starts_with(&OLE_MAGIC) {
            return Err(MError::data_format(
                "encrypted or legacy .xls (OLE) workbooks are not supported; save as unencrypted .xlsx",
            ));
        }
        let archive = ZipArchive::new(Cursor::new(bytes))
            .map_err(|e| MError::data_format(format!("invalid .xlsx archive: {e}")))?;
        if archive.len() > MAX_ZIP_ENTRIES {
            return Err(MError::data_format(format!(
                "the .xlsx archive has {} entries, more than the {MAX_ZIP_ENTRIES} allowed",
                archive.len()
            )));
        }

        let budget = Budget::new(limits.max_bytes);
        let mut pkg = Self {
            archive,
            budget,
            max_event_bytes: limits.max_event_bytes,
            date1904: false,
            sheets: Vec::new(),
            tables: Vec::new(),
            shared_strings: Vec::new(),
            xf_formats: Vec::new(),
        };

        let wb_rels = pkg.read_relationships("xl/_rels/workbook.xml.rels", "xl")?;
        let raw_sheets = pkg.parse_workbook(&wb_rels)?;
        if raw_sheets.is_empty() {
            return Err(MError::data_format(
                "workbook does not contain any worksheets",
            ));
        }

        // Load shared strings if referenced (or standard path if omitted from rels).
        if let Some(sst_path) = find_rel_by_suffix(&wb_rels, REL_SHARED_STRINGS_SUFFIX)
            .cloned()
            .or_else(|| {
                pkg.has_entry("xl/sharedStrings.xml")
                    .then(|| "xl/sharedStrings.xml".to_owned())
            })
        {
            pkg.parse_shared_strings(&sst_path, limits.max_shared_strings)?;
        }

        if let Some(styles_path) = find_rel_by_suffix(&wb_rels, REL_STYLES_SUFFIX)
            .cloned()
            .or_else(|| {
                pkg.has_entry("xl/styles.xml")
                    .then(|| "xl/styles.xml".to_owned())
            })
        {
            pkg.parse_styles(&styles_path)?;
        }

        pkg.sheets = raw_sheets;

        // Discover tables declared on each sheet's <tableParts>.
        for i in 0..pkg.sheets.len() {
            let sheet_path = pkg.sheets[i].path.clone();
            let table_rids = pkg.read_sheet_table_rids(&sheet_path)?;
            if table_rids.is_empty() {
                continue;
            }
            let rels_path = sheet_rels_path(&sheet_path);
            let base_dir = parent_dir(&sheet_path);
            let sheet_rels = pkg.read_relationships(&rels_path, &base_dir)?;
            for rid in table_rids {
                let target = sheet_rels.get(&rid).ok_or_else(|| {
                    MError::data_format(format!(
                        "missing worksheet relationship `{rid}` for table part"
                    ))
                })?;
                if !target.type_uri.ends_with(REL_TABLE_SUFFIX) {
                    return Err(MError::data_format(format!(
                        "relationship `{rid}` has unexpected type `{}`",
                        target.type_uri
                    )));
                }
                let def = pkg.parse_table_definition(&target.target_path, &sheet_path)?;
                pkg.tables.push(def);
            }
        }

        Ok(pkg)
    }

    fn has_entry(&mut self, name: &str) -> bool {
        self.archive.by_name(name).is_ok()
    }

    fn read_relationships(
        &mut self,
        rels_path: &str,
        base_dir: &str,
    ) -> Result<HashMap<String, RelTarget>, MError> {
        let mut rels = HashMap::new();
        let budget = self.budget.clone();
        let Some(mut xml) =
            open_zip_xml(&mut self.archive, &budget, self.max_event_bytes, rels_path)?
        else {
            return Ok(rels);
        };
        loop {
            match xml.next_event()? {
                Event::Start(ref e) | Event::Empty(ref e)
                    if xml_local_name(e.name().as_ref()) == "Relationship" =>
                {
                    let external = decode_attr(e, "TargetMode")?
                        .is_some_and(|m| m.eq_ignore_ascii_case("External"));
                    if external {
                        continue;
                    }
                    let id = decode_attr(e, "Id")?.unwrap_or_default();
                    let type_uri = decode_attr(e, "Type")?.unwrap_or_default();
                    let target = decode_attr(e, "Target")?.unwrap_or_default();
                    if id.is_empty() || target.is_empty() {
                        continue;
                    }
                    let target_path = resolve_ooxml_target(base_dir, &target)?;
                    budget.charge(id.len() + target_path.len())?;
                    rels.insert(
                        id,
                        RelTarget {
                            type_uri,
                            target_path,
                        },
                    );
                }
                Event::Eof => break,
                _ => {}
            }
        }
        Ok(rels)
    }

    fn parse_workbook(
        &mut self,
        wb_rels: &HashMap<String, RelTarget>,
    ) -> Result<Vec<SheetMeta>, MError> {
        let mut sheets = Vec::new();
        let mut date1904 = false;
        {
            let mut xml = require_zip_xml(
                &mut self.archive,
                &self.budget,
                self.max_event_bytes,
                "xl/workbook.xml",
            )?;
            loop {
                match xml.next_event()? {
                    Event::Start(ref e) | Event::Empty(ref e) => {
                        match xml_local_name(e.name().as_ref()) {
                            "workbookPr" => {
                                if let Some(val) = decode_attr(e, "date1904")? {
                                    date1904 = parse_xml_bool(&val);
                                }
                            }
                            "sheet" => {
                                let name = decode_attr(e, "name")?.ok_or_else(|| {
                                    MError::data_format("workbook <sheet> is missing `name`")
                                })?;
                                let rid = decode_attr(e, "id")?.ok_or_else(|| {
                                    MError::data_format(format!("sheet `{name}` is missing `r:id`"))
                                })?;
                                let state = decode_attr(e, "state")?;
                                let hidden = state.as_deref().is_some_and(|s| s != "visible");
                                let rel = wb_rels.get(&rid).ok_or_else(|| {
                                    MError::data_format(format!(
                                        "sheet `{name}` references missing relationship `{rid}`"
                                    ))
                                })?;
                                if !rel.type_uri.ends_with(REL_WORKSHEET_SUFFIX) {
                                    continue;
                                }
                                sheets.push(SheetMeta {
                                    name,
                                    path: rel.target_path.clone(),
                                    hidden,
                                });
                            }
                            _ => {}
                        }
                    }
                    Event::Eof => break,
                    _ => {}
                }
            }
        }
        self.date1904 = date1904;
        Ok(sheets)
    }

    fn parse_shared_strings(&mut self, path: &str, max_shared: usize) -> Result<(), MError> {
        let budget = self.budget.clone();
        let mut strings: Vec<Arc<str>> = Vec::new();
        {
            let Some(mut xml) =
                open_zip_xml(&mut self.archive, &budget, self.max_event_bytes, path)?
            else {
                return Ok(());
            };
            let mut current = String::new();
            let mut in_si = false;
            let mut in_t = false;
            let mut rph_depth: usize = 0;

            loop {
                match xml.next_event()? {
                    Event::Start(ref e) => match xml_local_name(e.name().as_ref()) {
                        "sst" => {
                            if let Some(uc) = decode_attr(e, "uniqueCount")? {
                                let count: usize = uc.trim().parse().map_err(|_| {
                                    MError::data_format(format!(
                                        "invalid sharedStrings uniqueCount `{uc}`"
                                    ))
                                })?;
                                if count > max_shared {
                                    return Err(MError::limit(LimitKind::Bytes, max_shared as u64));
                                }
                                strings.reserve(count.min(16_384));
                            }
                        }
                        "si" => {
                            in_si = true;
                            current.clear();
                        }
                        "rPh" if in_si => {
                            rph_depth += 1;
                        }
                        "t" if in_si && rph_depth == 0 => {
                            in_t = true;
                        }
                        _ => {}
                    },
                    Event::Empty(ref e) => match xml_local_name(e.name().as_ref()) {
                        "sst" => {
                            if let Some(uc) = decode_attr(e, "uniqueCount")? {
                                let count: usize = uc.trim().parse().map_err(|_| {
                                    MError::data_format(format!(
                                        "invalid sharedStrings uniqueCount `{uc}`"
                                    ))
                                })?;
                                if count > max_shared {
                                    return Err(MError::limit(LimitKind::Bytes, max_shared as u64));
                                }
                            }
                        }
                        "si" => {
                            if strings.len() >= max_shared {
                                return Err(MError::limit(LimitKind::Bytes, max_shared as u64));
                            }
                            strings.push(Arc::from(""));
                        }
                        _ => {}
                    },
                    Event::End(ref e) => match xml_local_name(e.name().as_ref()) {
                        "si" if in_si => {
                            in_si = false;
                            in_t = false;
                            rph_depth = 0;
                            if strings.len() >= max_shared {
                                return Err(MError::limit(LimitKind::Bytes, max_shared as u64));
                            }
                            budget.charge(current.len())?;
                            strings.push(Arc::from(current.as_str()));
                            current.clear();
                        }
                        "rPh" => {
                            rph_depth = rph_depth.saturating_sub(1);
                        }
                        "t" => {
                            in_t = false;
                        }
                        _ => {}
                    },
                    Event::Text(e) if in_si && in_t && rph_depth == 0 => {
                        current.push_str(&e.xml10_content());
                    }
                    Event::GeneralRef(e) if in_si && in_t && rph_depth == 0 => {
                        push_general_ref(&mut current, &e)?;
                    }
                    Event::CData(e) if in_si && in_t && rph_depth == 0 => {
                        current.push_str(&e.xml10_content());
                    }
                    Event::Eof => break,
                    _ => {}
                }
            }
        }
        self.shared_strings = strings;
        Ok(())
    }

    fn parse_styles(&mut self, path: &str) -> Result<(), MError> {
        let mut custom_fmts: HashMap<u32, String> = HashMap::new();
        let mut xf_num_ids: Vec<u32> = Vec::new();
        {
            let Some(mut xml) =
                open_zip_xml(&mut self.archive, &self.budget, self.max_event_bytes, path)?
            else {
                return Ok(());
            };
            let mut in_cell_xfs = false;

            loop {
                match xml.next_event()? {
                    Event::Start(ref e) => match xml_local_name(e.name().as_ref()) {
                        "cellXfs" => in_cell_xfs = true,
                        "numFmt" => record_custom_num_fmt(e, &mut custom_fmts)?,
                        "xf" if in_cell_xfs => record_cell_xf(e, &mut xf_num_ids)?,
                        _ => {}
                    },
                    Event::Empty(ref e) => match xml_local_name(e.name().as_ref()) {
                        "numFmt" => record_custom_num_fmt(e, &mut custom_fmts)?,
                        "xf" if in_cell_xfs => record_cell_xf(e, &mut xf_num_ids)?,
                        _ => {}
                    },
                    Event::End(ref e) if xml_local_name(e.name().as_ref()) == "cellXfs" => {
                        in_cell_xfs = false;
                    }
                    Event::Eof => break,
                    _ => {}
                }
            }
        }

        self.xf_formats = xf_num_ids
            .into_iter()
            .map(|id| classify_num_format(id, custom_fmts.get(&id).map(String::as_str)))
            .collect();
        Ok(())
    }

    fn read_sheet_table_rids(&mut self, sheet_path: &str) -> Result<Vec<String>, MError> {
        let mut rids = Vec::new();
        let mut xml = require_zip_xml(
            &mut self.archive,
            &self.budget,
            self.max_event_bytes,
            sheet_path,
        )?;
        let mut in_table_parts = false;
        loop {
            match xml.next_event()? {
                Event::Start(ref e) => match xml_local_name(e.name().as_ref()) {
                    "tableParts" => in_table_parts = true,
                    "tablePart" if in_table_parts => {
                        if let Some(rid) = decode_attr(e, "id")? {
                            rids.push(rid);
                        }
                    }
                    _ => {}
                },
                Event::Empty(ref e)
                    if in_table_parts && xml_local_name(e.name().as_ref()) == "tablePart" =>
                {
                    if let Some(rid) = decode_attr(e, "id")? {
                        rids.push(rid);
                    }
                }
                Event::End(ref e) if xml_local_name(e.name().as_ref()) == "tableParts" => {
                    in_table_parts = false;
                }
                Event::Eof => break,
                _ => {}
            }
        }
        Ok(rids)
    }

    fn parse_table_definition(
        &mut self,
        table_path: &str,
        sheet_path: &str,
    ) -> Result<DefinedTable, MError> {
        let mut xml = require_zip_xml(
            &mut self.archive,
            &self.budget,
            self.max_event_bytes,
            table_path,
        )?;
        let mut name: Option<String> = None;
        let mut display_name: Option<String> = None;
        let mut range: Option<CellRange> = None;
        let mut header_rows: u32 = 1;
        let mut totals_rows: u32 = 0;
        let mut column_names = Vec::new();

        loop {
            match xml.next_event()? {
                Event::Start(ref e) | Event::Empty(ref e) => {
                    match xml_local_name(e.name().as_ref()) {
                        "table" => {
                            name = decode_attr(e, "name")?;
                            display_name = decode_attr(e, "displayName")?;
                            let ref_str = decode_attr(e, "ref")?.ok_or_else(|| {
                                MError::data_format(format!(
                                    "table `{table_path}` is missing `ref` attribute"
                                ))
                            })?;
                            range = Some(parse_range_ref(&ref_str)?);
                            if let Some(h) = decode_attr(e, "headerRowCount")? {
                                let v: u32 = h.trim().parse().map_err(|_| {
                                    MError::data_format(format!("invalid headerRowCount `{h}`"))
                                })?;
                                if v > 1 {
                                    return Err(MError::data_format(format!(
                                        "invalid table headerRowCount `{v}` (expected 0 or 1)"
                                    )));
                                }
                                header_rows = v;
                            }
                            if let Some(t) = decode_attr(e, "totalsRowCount")? {
                                let v: u32 = t.trim().parse().map_err(|_| {
                                    MError::data_format(format!("invalid totalsRowCount `{t}`"))
                                })?;
                                if v > 1 {
                                    return Err(MError::data_format(format!(
                                        "invalid table totalsRowCount `{v}` (expected 0 or 1)"
                                    )));
                                }
                                totals_rows = v;
                            }
                        }
                        "tableColumn" => {
                            let col = decode_attr(e, "name")?.unwrap_or_default();
                            column_names.push(col);
                        }
                        _ => {}
                    }
                }
                Event::Eof => break,
                _ => {}
            }
        }

        let range = range.ok_or_else(|| {
            MError::data_format(format!("table `{table_path}` missing root <table> element"))
        })?;
        let total_span_rows = range.end_row - range.start_row + 1;
        if header_rows + totals_rows > total_span_rows {
            return Err(MError::data_format(format!(
                "table `{table_path}` header/totals count exceeds range row span"
            )));
        }
        let table_name = name
            .or_else(|| display_name.clone())
            .ok_or_else(|| MError::data_format(format!("table `{table_path}` missing name")))?;
        let disp = display_name.unwrap_or_else(|| table_name.clone());
        Ok(DefinedTable {
            name: table_name,
            display_name: disp,
            sheet_path: sheet_path.to_owned(),
            range,
            header_rows,
            totals_rows,
            column_names,
        })
    }

    fn sheet_row_hint(&mut self, sheet_path: &str) -> Result<Option<usize>, MError> {
        let mut xml = require_zip_xml(
            &mut self.archive,
            &self.budget,
            self.max_event_bytes,
            sheet_path,
        )?;
        let mut max_row: u32 = 0;
        loop {
            match xml.next_event()? {
                Event::Start(ref e) | Event::Empty(ref e) => {
                    match xml_local_name(e.name().as_ref()) {
                        "dimension" => {
                            if let Some(r) = decode_attr(e, "ref")?
                                && let Ok(parsed) = parse_range_ref(&r)
                            {
                                return Ok(Some(parsed.end_row as usize));
                            }
                        }
                        "row" => {
                            if let Some(r) = decode_attr(e, "r")?
                                && let Ok(n) = r.trim().parse::<u32>()
                            {
                                max_row = max_row.max(n);
                            } else {
                                max_row += 1;
                            }
                        }
                        _ => {}
                    }
                }
                Event::Eof => break,
                _ => {}
            }
        }
        Ok((max_row > 0).then_some(max_row as usize))
    }

    fn read_sheet(&mut self, sheet_path: &str) -> Result<SparseSheet, MError> {
        let shared = &self.shared_strings;
        let xfs = &self.xf_formats;
        let date1904 = self.date1904;
        let budget = self.budget.clone();
        let mut xml =
            require_zip_xml(&mut self.archive, &budget, self.max_event_bytes, sheet_path)?;
        parse_worksheet_xml(&mut xml, shared, xfs, date1904, &budget)
    }
}

type ZipXmlStream<'b, 'a> = XmlStream<zip::read::ZipFile<'b, Cursor<&'a [u8]>>>;

fn open_zip_xml<'b, 'a: 'b>(
    archive: &'b mut ZipArchive<Cursor<&'a [u8]>>,
    budget: &Budget,
    max_event_bytes: usize,
    entry_name: &str,
) -> Result<Option<ZipXmlStream<'b, 'a>>, MError> {
    let budget_remaining = budget.remaining();
    let file = match archive.by_name(entry_name) {
        Ok(f) => f,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(e) => {
            return Err(MError::data_format(format!(
                "invalid zip entry `{entry_name}`: {e}"
            )));
        }
    };
    if file.size() > budget_remaining as u64 {
        return Err(MError::limit(LimitKind::Bytes, budget.limit as u64));
    }
    if file.size() > RATIO_CHECK_MIN_SIZE
        && file.size() > file.compressed_size().saturating_mul(MAX_COMPRESSION_RATIO)
    {
        return Err(MError::data_format(format!(
            "zip entry `{entry_name}` expands more than {MAX_COMPRESSION_RATIO}:1"
        )));
    }
    Ok(Some(XmlStream::new(file, budget, max_event_bytes)))
}

fn require_zip_xml<'b, 'a: 'b>(
    archive: &'b mut ZipArchive<Cursor<&'a [u8]>>,
    budget: &Budget,
    max_event_bytes: usize,
    entry_name: &str,
) -> Result<ZipXmlStream<'b, 'a>, MError> {
    open_zip_xml(archive, budget, max_event_bytes, entry_name)?.ok_or_else(|| {
        MError::data_format(format!("required OOXML part `{entry_name}` is missing"))
    })
}

struct RelTarget {
    type_uri: String,
    target_path: String,
}

fn find_rel_by_suffix<'a>(
    rels: &'a HashMap<String, RelTarget>,
    suffix: &str,
) -> Option<&'a String> {
    rels.values()
        .find(|r| r.type_uri.ends_with(suffix))
        .map(|r| &r.target_path)
}

fn record_custom_num_fmt(
    elem: &BytesStart<'_>,
    out: &mut HashMap<u32, String>,
) -> Result<(), MError> {
    if let (Some(id_str), Some(code)) = (
        decode_attr(elem, "numFmtId")?,
        decode_attr(elem, "formatCode")?,
    ) && let Ok(id) = id_str.trim().parse::<u32>()
    {
        out.insert(id, code);
    }
    Ok(())
}

fn record_cell_xf(elem: &BytesStart<'_>, out: &mut Vec<u32>) -> Result<(), MError> {
    let id = decode_attr(elem, "numFmtId")?
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(0);
    out.push(id);
    Ok(())
}

// ---------------------------------------------------------------------------
// Streaming worksheet XML parsing -> sparse representation
// ---------------------------------------------------------------------------

struct SparseSheet {
    /// `(1-based row, sorted vec of (1-based col, Lazy cell))`
    rows: Vec<(u32, Vec<(u32, Lazy)>)>,
    max_col: u32,
    max_row: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RawCellType {
    Number,
    SharedString,
    Bool,
    Error,
    FormulaStr,
    InlineStr,
    IsoDate,
}

fn parse_worksheet_xml<R: Read>(
    xml: &mut XmlStream<R>,
    shared: &[Arc<str>],
    xfs: &[NumFormatKind],
    date1904: bool,
    budget: &Budget,
) -> Result<SparseSheet, MError> {
    let mut rows: Vec<(u32, Vec<(u32, Lazy)>)> = Vec::new();
    let mut max_col: u32 = 0;
    let mut max_row: u32 = 0;
    let mut last_row: u32 = 0;

    let mut cur_row_num: Option<u32> = None;
    let mut cur_row_cells: Vec<(u32, Lazy)> = Vec::new();
    let mut last_col_in_row: u32 = 0;

    let mut in_cell = false;
    let mut cell_col: u32 = 0;
    let mut cell_type = RawCellType::Number;
    let mut cell_style: usize = 0;
    let mut in_v = false;
    let mut in_is = false;
    let mut in_t = false;
    let mut rph_depth: usize = 0;
    let mut cell_text = String::new();

    loop {
        match xml.next_event()? {
            Event::Start(ref e) => match xml_local_name(e.name().as_ref()) {
                "row" => {
                    let row_num = match decode_attr(e, "r")? {
                        Some(r) => parse_row_num(&r)?,
                        None => last_row
                            .checked_add(1)
                            .filter(|&n| n <= MAX_EXCEL_ROWS)
                            .ok_or_else(|| {
                                MError::data_format("worksheet row exceeds Excel limit")
                            })?,
                    };
                    if row_num <= last_row {
                        return Err(MError::data_format(format!(
                            "worksheet rows out of order: row {row_num} after {last_row}"
                        )));
                    }
                    last_row = row_num;
                    cur_row_num = Some(row_num);
                    cur_row_cells.clear();
                    last_col_in_row = 0;
                }
                "c" if cur_row_num.is_some() => {
                    let expected_row = cur_row_num.unwrap_or(0);
                    let col_num = match decode_attr(e, "r")? {
                        Some(r) => {
                            let (c, row_in_ref) = parse_cell_ref(&r)?;
                            if row_in_ref != expected_row {
                                return Err(MError::data_format(format!(
                                    "cell reference `{r}` does not match row {expected_row}"
                                )));
                            }
                            c
                        }
                        None => last_col_in_row
                            .checked_add(1)
                            .filter(|&c| c <= MAX_EXCEL_COLS)
                            .ok_or_else(|| {
                                MError::data_format("worksheet column exceeds Excel limit")
                            })?,
                    };
                    if col_num <= last_col_in_row {
                        return Err(MError::data_format(format!(
                            "worksheet cells out of order at row {expected_row}: col {col_num} after {last_col_in_row}"
                        )));
                    }
                    last_col_in_row = col_num;
                    cell_col = col_num;
                    cell_type = parse_cell_type(decode_attr(e, "t")?.as_deref())?;
                    cell_style = decode_attr(e, "s")?
                        .and_then(|s| s.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    in_cell = true;
                    in_v = false;
                    in_is = false;
                    in_t = false;
                    rph_depth = 0;
                    cell_text.clear();
                }
                "v" if in_cell => in_v = true,
                "is" if in_cell => in_is = true,
                "rPh" if in_cell => rph_depth += 1,
                "t" if in_cell && in_is && rph_depth == 0 => in_t = true,
                _ => {}
            },
            Event::Empty(ref e) => match xml_local_name(e.name().as_ref()) {
                "row" => {
                    let row_num = match decode_attr(e, "r")? {
                        Some(r) => parse_row_num(&r)?,
                        None => last_row
                            .checked_add(1)
                            .filter(|&n| n <= MAX_EXCEL_ROWS)
                            .ok_or_else(|| {
                                MError::data_format("worksheet row exceeds Excel limit")
                            })?,
                    };
                    if row_num <= last_row {
                        return Err(MError::data_format(format!(
                            "worksheet rows out of order: row {row_num} after {last_row}"
                        )));
                    }
                    last_row = row_num;
                }
                "c" if cur_row_num.is_some() => {
                    // Self-closing <c/> has no payload, only validate order if ref present.
                    let expected_row = cur_row_num.unwrap_or(0);
                    let col_num = match decode_attr(e, "r")? {
                        Some(r) => {
                            let (c, row_in_ref) = parse_cell_ref(&r)?;
                            if row_in_ref != expected_row {
                                return Err(MError::data_format(format!(
                                    "cell reference `{r}` does not match row {expected_row}"
                                )));
                            }
                            c
                        }
                        None => last_col_in_row
                            .checked_add(1)
                            .filter(|&c| c <= MAX_EXCEL_COLS)
                            .ok_or_else(|| {
                                MError::data_format("worksheet column exceeds Excel limit")
                            })?,
                    };
                    if col_num <= last_col_in_row {
                        return Err(MError::data_format(format!(
                            "worksheet cells out of order at row {expected_row}"
                        )));
                    }
                    last_col_in_row = col_num;
                }
                _ => {}
            },
            Event::End(ref e) => match xml_local_name(e.name().as_ref()) {
                "row" => {
                    if let Some(rnum) = cur_row_num.take()
                        && !cur_row_cells.is_empty()
                    {
                        max_row = max_row.max(rnum);
                        budget.charge(cur_row_cells.len() * std::mem::size_of::<(u32, Lazy)>())?;
                        rows.push((rnum, std::mem::take(&mut cur_row_cells)));
                    }
                }
                "c" if in_cell => {
                    in_cell = false;
                    in_v = false;
                    in_is = false;
                    in_t = false;
                    rph_depth = 0;
                    if let Some(lazy) =
                        decode_cell(cell_type, &cell_text, cell_style, shared, xfs, date1904)?
                    {
                        max_col = max_col.max(cell_col);
                        cur_row_cells.push((cell_col, lazy));
                    }
                    cell_text.clear();
                }
                "v" => in_v = false,
                "is" => in_is = false,
                "t" => in_t = false,
                "rPh" => rph_depth = rph_depth.saturating_sub(1),
                _ => {}
            },
            Event::Text(e)
                if in_cell
                    && ((in_v && cell_type != RawCellType::InlineStr)
                        || (in_is && in_t && rph_depth == 0)) =>
            {
                cell_text.push_str(&e.xml10_content());
            }
            Event::GeneralRef(e)
                if in_cell
                    && ((in_v && cell_type != RawCellType::InlineStr)
                        || (in_is && in_t && rph_depth == 0)) =>
            {
                push_general_ref(&mut cell_text, &e)?;
            }
            Event::CData(e)
                if in_cell
                    && ((in_v && cell_type != RawCellType::InlineStr)
                        || (in_is && in_t && rph_depth == 0)) =>
            {
                cell_text.push_str(&e.xml10_content());
            }
            Event::Eof => break,
            _ => {}
        }
    }

    Ok(SparseSheet {
        rows,
        max_col,
        max_row,
    })
}

fn parse_cell_type(raw: Option<&str>) -> Result<RawCellType, MError> {
    match raw {
        None | Some("n") => Ok(RawCellType::Number),
        Some("s") => Ok(RawCellType::SharedString),
        Some("b") => Ok(RawCellType::Bool),
        Some("e") => Ok(RawCellType::Error),
        Some("str") => Ok(RawCellType::FormulaStr),
        Some("inlineStr") => Ok(RawCellType::InlineStr),
        Some("d") => Ok(RawCellType::IsoDate),
        Some(other) => Err(MError::data_format(format!(
            "unsupported XLSX cell type `{other}`"
        ))),
    }
}

fn decode_cell(
    kind: RawCellType,
    raw: &str,
    xf_idx: usize,
    shared: &[Arc<str>],
    xfs: &[NumFormatKind],
    date1904: bool,
) -> Result<Option<Lazy>, MError> {
    match kind {
        RawCellType::SharedString => {
            if raw.trim().is_empty() {
                return Ok(None);
            }
            let idx: usize = raw
                .trim()
                .parse()
                .map_err(|_| MError::data_format(format!("invalid shared string index `{raw}`")))?;
            let text = shared.get(idx).cloned().ok_or_else(|| {
                MError::data_format(format!("shared string index {idx} out of bounds"))
            })?;
            Ok(Some(Lazy::Value(Value::Text(text))))
        }
        RawCellType::InlineStr | RawCellType::FormulaStr => {
            Ok(Some(Lazy::Value(Value::Text(Arc::from(raw)))))
        }
        RawCellType::Bool => {
            let b = match raw.trim() {
                "1" | "true" | "TRUE" => true,
                "0" | "false" | "FALSE" => false,
                "" => return Ok(None),
                other => {
                    return Err(MError::data_format(format!(
                        "invalid XLSX boolean cell `{other}`"
                    )));
                }
            };
            Ok(Some(Lazy::Value(Value::Logical(b))))
        }
        RawCellType::Error => Ok(Some(Lazy::Error(Arc::new(MError::data_format(format!(
            "Invalid cell value '{raw}'."
        )))))),
        RawCellType::IsoDate => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            Ok(Some(Lazy::Value(parse_iso_cell(trimmed)?)))
        }
        RawCellType::Number => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            let num: f64 = trimmed.parse().map_err(|_| {
                MError::data_format(format!("invalid XLSX numeric cell `{trimmed}`"))
            })?;
            let fmt = xfs.get(xf_idx).copied().unwrap_or(NumFormatKind::General);
            let val = match fmt {
                NumFormatKind::General => Value::Number(num),
                NumFormatKind::Date | NumFormatKind::Time | NumFormatKind::DateTime => {
                    excel_serial_to_value(num, date1904)
                }
            };
            Ok(Some(Lazy::Value(val)))
        }
    }
}

fn parse_iso_cell(s: &str) -> Result<Value, MError> {
    if let Ok(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return Ok(Value::Date(d));
    }
    if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f")
        .or_else(|_| chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S"))
    {
        return Ok(Value::DateTime(dt));
    }
    if let Ok(t) = NaiveTime::parse_from_str(s, "%H:%M:%S%.f")
        .or_else(|_| NaiveTime::parse_from_str(s, "%H:%M:%S"))
    {
        return Ok(Value::Time(t));
    }
    Ok(Value::Text(Arc::from(s)))
}

// ---------------------------------------------------------------------------
// Materializing SparseSheet -> TableValue (for Sheet or DefinedTable)
// ---------------------------------------------------------------------------

impl SparseSheet {
    fn to_sheet_table(
        &self,
        use_headers: bool,
        delay_types: bool,
        budget: &Budget,
        max_rows: usize,
    ) -> Result<TableValue, MError> {
        if self.max_row == 0 || self.max_col == 0 {
            return TableValue::empty(Vec::new());
        }
        let range = CellRange {
            start_col: 1,
            start_row: 1,
            end_col: self.max_col,
            end_row: self.max_row,
        };
        let header_row = if use_headers { Some(1) } else { None };
        self.materialize_range(range, header_row, 0, None, delay_types, budget, max_rows)
    }

    fn slice_defined_table(
        &self,
        tbl: &DefinedTable,
        delay_types: bool,
        budget: &Budget,
        max_rows: usize,
    ) -> Result<TableValue, MError> {
        let header_row = (tbl.header_rows > 0).then_some(tbl.range.start_row);
        let explicit = if tbl.column_names.is_empty() {
            None
        } else {
            Some(tbl.column_names.as_slice())
        };
        self.materialize_range(
            tbl.range,
            header_row,
            tbl.totals_rows,
            explicit,
            delay_types,
            budget,
            max_rows,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn materialize_range(
        &self,
        range: CellRange,
        header_row: Option<u32>,
        totals_rows: u32,
        explicit_headers: Option<&[String]>,
        delay_types: bool,
        budget: &Budget,
        max_rows: usize,
    ) -> Result<TableValue, MError> {
        let col_count = (range.end_col - range.start_col + 1) as usize;
        let data_start_row = match header_row {
            Some(hr) => hr + 1,
            None => range.start_row,
        };
        let data_end_row = range.end_row.saturating_sub(totals_rows);
        let data_rows = if data_end_row >= data_start_row {
            (data_end_row - data_start_row + 1) as usize
        } else {
            0
        };
        if data_rows > max_rows {
            return Err(MError::limit(LimitKind::Rows, max_rows as u64));
        }

        let cell_alloc = data_rows
            .checked_mul(col_count)
            .and_then(|n| n.checked_mul(std::mem::size_of::<Lazy>()))
            .ok_or_else(|| MError::limit(LimitKind::Bytes, budget.limit as u64))?;
        budget.charge(cell_alloc)?;

        // Map row numbers quickly into a small slice index.
        let mut row_map: HashMap<u32, &Vec<(u32, Lazy)>> = HashMap::with_capacity(self.rows.len());
        for (r, cells) in &self.rows {
            row_map.insert(*r, cells);
        }

        let col_names = derive_column_names(
            range.start_col,
            col_count,
            header_row.and_then(|hr| row_map.get(&hr).copied()),
            explicit_headers,
        );

        let mut cols: Vec<Vec<Lazy>> = (0..col_count)
            .map(|_| vec![Lazy::Value(Value::Null); data_rows])
            .collect();

        for (r_idx, r_num) in (data_start_row..=data_end_row).enumerate() {
            if let Some(cells) = row_map.get(&r_num) {
                for (c_num, lazy) in *cells {
                    if *c_num >= range.start_col && *c_num <= range.end_col {
                        let c_idx = (*c_num - range.start_col) as usize;
                        cols[c_idx][r_idx] = lazy.clone();
                    }
                }
            }
        }

        let types = if delay_types {
            vec![TypeValue::any(); col_count]
        } else {
            cols.iter().map(|c| infer_column_type(c)).collect()
        };
        let arc_cols = cols.into_iter().map(Arc::new).collect();
        TableValue::new(col_names, types, arc_cols)
    }
}

fn derive_column_names(
    start_col: u32,
    col_count: usize,
    header_cells: Option<&Vec<(u32, Lazy)>>,
    explicit_headers: Option<&[String]>,
) -> Vec<Arc<str>> {
    let mut raw: Vec<String> = Vec::with_capacity(col_count);
    for idx in 0..col_count {
        let candidate = explicit_headers
            .and_then(|h| h.get(idx))
            .filter(|s| !s.is_empty())
            .cloned()
            .or_else(|| {
                let target_col = start_col + idx as u32;
                header_cells
                    .and_then(|cells| cells.iter().find(|(c, _)| *c == target_col))
                    .and_then(|(_, lazy)| header_text_from_cell(lazy))
            });
        raw.push(candidate.unwrap_or_else(|| format!("Column{}", idx + 1)));
    }
    dedupe_headers(raw)
}

fn header_text_from_cell(cell: &Lazy) -> Option<String> {
    let Lazy::Value(val) = cell else {
        return None;
    };
    let s = match val {
        Value::Null => return None,
        Value::Text(t) => t.to_string(),
        Value::Number(n) => {
            if n.is_finite() && n.fract() == 0.0 {
                format!("{}", *n as i64)
            } else {
                n.to_string()
            }
        }
        Value::Logical(b) => {
            if *b {
                "TRUE".into()
            } else {
                "FALSE".into()
            }
        }
        Value::Date(d) => d.to_string(),
        Value::Time(t) => t.to_string(),
        Value::DateTime(dt) => dt.to_string(),
        _ => return None,
    };
    if s.is_empty() { None } else { Some(s) }
}

fn dedupe_headers(raw: Vec<String>) -> Vec<Arc<str>> {
    let mut used: HashSet<String> = HashSet::with_capacity(raw.len());
    let mut out = Vec::with_capacity(raw.len());
    for base in raw {
        let mut candidate = base.clone();
        let mut suffix = 1usize;
        while used.contains(&candidate) {
            candidate = format!("{base}_{suffix}");
            suffix += 1;
        }
        used.insert(candidate.clone());
        out.push(Arc::from(candidate.as_str()));
    }
    out
}

fn infer_column_type(cells: &[Lazy]) -> TypeValue {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Kind {
        Logical,
        Int64,
        Number,
        Date,
        Time,
        DateTime,
        Text,
        Mixed,
    }

    let mut seen: Option<Kind> = None;
    for cell in cells {
        let Lazy::Value(val) = cell else {
            continue;
        };
        let k = match val {
            Value::Null => continue,
            Value::Logical(_) => Kind::Logical,
            Value::Number(n) => {
                if n.is_finite()
                    && n.fract() == 0.0
                    && (-9_007_199_254_740_991.0..=9_007_199_254_740_991.0).contains(n)
                {
                    Kind::Int64
                } else {
                    Kind::Number
                }
            }
            Value::Date(_) => Kind::Date,
            Value::Time(_) => Kind::Time,
            Value::DateTime(_) => Kind::DateTime,
            Value::Text(_) => Kind::Text,
            _ => Kind::Mixed,
        };
        seen = Some(match (seen, k) {
            (None, k) => k,
            (Some(a), b) if a == b => a,
            (Some(Kind::Int64), Kind::Number) | (Some(Kind::Number), Kind::Int64) => Kind::Number,
            _ => {
                seen = Some(Kind::Mixed);
                break;
            }
        });
    }

    match seen {
        Some(Kind::Logical) => TypeValue::primitive(PrimitiveType::Logical).nullable(),
        Some(Kind::Int64) => TypeValue::facet(Facet::Int64).nullable(),
        Some(Kind::Number) => TypeValue::number().nullable(),
        Some(Kind::Date) => TypeValue::primitive(PrimitiveType::Date).nullable(),
        Some(Kind::Time) => TypeValue::primitive(PrimitiveType::Time).nullable(),
        Some(Kind::DateTime) => TypeValue::primitive(PrimitiveType::DateTime).nullable(),
        Some(Kind::Text) => TypeValue::text().nullable(),
        Some(Kind::Mixed) | None => TypeValue::any(),
    }
}

fn build_table_from_rows_with_types(
    names: Vec<Arc<str>>,
    types: Vec<TypeValue>,
    rows: Vec<Vec<Lazy>>,
) -> Result<TableValue, MError> {
    let width = names.len();
    let mut cols: Vec<Vec<Lazy>> = (0..width).map(|_| Vec::with_capacity(rows.len())).collect();
    for row in rows {
        for (col, cell) in cols.iter_mut().zip(row) {
            col.push(cell);
        }
    }
    let arc_cols = cols.into_iter().map(Arc::new).collect();
    TableValue::new(names, types, arc_cols)
}

// ---------------------------------------------------------------------------
// Coordinates, OOXML relationship confinement, styles, serial dates
// ---------------------------------------------------------------------------

fn resolve_ooxml_target(base_dir: &str, target: &str) -> Result<String, MError> {
    if target.is_empty() || target.contains('\0') || target.contains('\\') {
        return Err(MError::data_format(format!(
            "invalid OOXML relationship target `{target}`"
        )));
    }
    if target.contains(':') {
        return Err(MError::data_format(format!(
            "disallowed URI scheme in OOXML target `{target}`"
        )));
    }

    let mut stack: Vec<&str> = if target.starts_with('/') || base_dir.is_empty() {
        Vec::new()
    } else {
        base_dir.split('/').filter(|s| !s.is_empty()).collect()
    };

    for seg in target.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if stack.pop().is_none() {
                    return Err(MError::data_format(format!(
                        "OOXML target `{target}` escapes package root"
                    )));
                }
            }
            other => stack.push(other),
        }
    }

    let resolved = stack.join("/");
    if !resolved.starts_with("xl/") {
        return Err(MError::data_format(format!(
            "OOXML target `{target}` escapes `xl/` workbook root (resolved to `{resolved}`)"
        )));
    }
    Ok(resolved)
}

fn parent_dir(path: &str) -> String {
    match path.rsplit_once('/') {
        Some((dir, _)) => dir.to_owned(),
        None => String::new(),
    }
}

fn sheet_rels_path(sheet_path: &str) -> String {
    match sheet_path.rsplit_once('/') {
        Some((dir, file)) => format!("{dir}/_rels/{file}.rels"),
        None => format!("_rels/{sheet_path}.rels"),
    }
}

fn parse_xml_bool(s: &str) -> bool {
    matches!(s.trim(), "1" | "true" | "TRUE")
}

fn parse_row_num(s: &str) -> Result<u32, MError> {
    let n: u32 = s
        .trim()
        .parse()
        .map_err(|_| MError::data_format(format!("invalid Excel row index `{s}`")))?;
    if n == 0 || n > MAX_EXCEL_ROWS {
        return Err(MError::data_format(format!(
            "Excel row index {n} out of range 1..={MAX_EXCEL_ROWS}"
        )));
    }
    Ok(n)
}

fn parse_cell_ref(s: &str) -> Result<(u32, u32), MError> {
    let s = s.trim();
    let after_col_anchor = s.strip_prefix('$').unwrap_or(s);
    let col_letters_len = after_col_anchor
        .bytes()
        .take_while(|b| b.is_ascii_alphabetic())
        .count();
    if col_letters_len == 0 || col_letters_len > 3 {
        return Err(MError::data_format(format!(
            "invalid Excel cell reference `{s}`"
        )));
    }
    let (col_str, rest) = after_col_anchor.split_at(col_letters_len);
    let mut col: u32 = 0;
    for b in col_str.bytes() {
        let digit = (b.to_ascii_uppercase() - b'A') as u32 + 1;
        col = col * 26 + digit;
    }
    if col == 0 || col > MAX_EXCEL_COLS {
        return Err(MError::data_format(format!(
            "Excel column in `{s}` exceeds {MAX_EXCEL_COLS}"
        )));
    }
    let row_str = rest.strip_prefix('$').unwrap_or(rest);
    let row = parse_row_num(row_str)?;
    Ok((col, row))
}

fn parse_range_ref(s: &str) -> Result<CellRange, MError> {
    let trimmed = s.trim();
    let (start_s, end_s) = match trimmed.split_once(':') {
        Some((a, b)) => (a, b),
        None => (trimmed, trimmed),
    };
    let (start_col, start_row) = parse_cell_ref(start_s)?;
    let (end_col, end_row) = parse_cell_ref(end_s)?;
    if start_col > end_col || start_row > end_row {
        return Err(MError::data_format(format!(
            "inverted Excel range reference `{s}`"
        )));
    }
    Ok(CellRange {
        start_col,
        start_row,
        end_col,
        end_row,
    })
}

fn classify_num_format(num_fmt_id: u32, custom_code: Option<&str>) -> NumFormatKind {
    if let Some(code) = custom_code {
        let detected = classify_format_code(code);
        if detected != NumFormatKind::General {
            return detected;
        }
    }
    match num_fmt_id {
        14..=17 | 27..=31 | 34..=36 | 50..=58 => NumFormatKind::Date,
        18..=21 | 45..=47 => NumFormatKind::Time,
        22 => NumFormatKind::DateTime,
        _ => NumFormatKind::General,
    }
}

fn classify_format_code(code: &str) -> NumFormatKind {
    // Analyze first positive section before `;`.
    let section = code.split(';').next().unwrap_or(code);
    if section.eq_ignore_ascii_case("GENERAL") || section == "@" {
        return NumFormatKind::General;
    }

    let bytes = section.as_bytes();
    let mut i = 0;
    let mut has_y_or_d = false;
    let mut has_h_or_s = false;
    let mut has_m = false;
    let mut has_num_placeholder = false;

    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += 1;
                }
                i += 1;
            }
            b'\\' => {
                i += 2;
            }
            b'[' => {
                let start = i + 1;
                while i < bytes.len() && bytes[i] != b']' {
                    i += 1;
                }
                let inner = &bytes[start..i.min(bytes.len())];
                if !inner.is_empty()
                    && inner
                        .iter()
                        .all(|c| matches!(c.to_ascii_lowercase(), b'h' | b'm' | b's'))
                {
                    has_h_or_s = true;
                }
                i += 1;
            }
            b'y' | b'Y' | b'd' | b'D' => {
                has_y_or_d = true;
                i += 1;
            }
            b'h' | b'H' | b's' | b'S' => {
                has_h_or_s = true;
                i += 1;
            }
            b'm' | b'M' => {
                has_m = true;
                i += 1;
            }
            b'0' | b'#' | b'?' => {
                // Decimal precision after `ss.0` shouldn't suppress time detection.
                if !has_h_or_s && !has_y_or_d {
                    has_num_placeholder = true;
                }
                i += 1;
            }
            _ => i += 1,
        }
    }

    if has_num_placeholder && !has_y_or_d && !has_h_or_s {
        return NumFormatKind::General;
    }
    match (has_y_or_d, has_h_or_s, has_m) {
        (true, true, _) => NumFormatKind::DateTime,
        (true, false, _) => NumFormatKind::Date,
        (false, true, _) => NumFormatKind::Time,
        (false, false, true) => NumFormatKind::Date,
        (false, false, false) => NumFormatKind::General,
    }
}

/// Converts the serial number of a date- or time-formatted cell the way Power Query does:
/// a `datetime` by the OLE Automation rules of `DateTime.FromOADate`. Day 0 is 1899-12-30
/// (1904-01-01 in the 1904 date system), so serials before 61 come out one day earlier than
/// Excel displays them (Excel's fictitious 1900-02-29 is serial 60 = 1900-02-28), and a
/// negative serial counts its fraction forward from its whole day.
fn excel_serial_to_value(serial: f64, date1904: bool) -> Value {
    if !serial.is_finite() || serial <= -657_435.0 || serial >= 2_958_466.0 {
        return Value::Number(serial);
    }
    let whole = serial.trunc();
    let mut days = whole as i64;
    let mut millis = ((serial - whole).abs() * 86_400_000.0).round() as i64;
    if millis >= 86_400_000 {
        millis -= 86_400_000;
        days += if serial < 0.0 { -1 } else { 1 };
    }
    let secs = (millis / 1000) as u32;
    let nanos = ((millis % 1000) * 1_000_000) as u32;
    let epoch = if date1904 {
        NaiveDate::from_ymd_opt(1904, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(1899, 12, 30)
    };
    let date = epoch.and_then(|d| d.checked_add_signed(Duration::days(days)));
    let time = NaiveTime::from_num_seconds_from_midnight_opt(secs, nanos);
    match (date, time) {
        (Some(date), Some(time)) => Value::DateTime(date.and_time(time)),
        _ => Value::Number(serial),
    }
}
