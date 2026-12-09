//! Hostile `.xlsx` workbooks (`pbi_m::xlsx`, behind `Excel.Workbook`) under tight limits.
//!
//! Inputs starting with `PK` (or the OLE magic) are read as raw packages. Anything else is
//! split on NUL into the XML parts of a workbook (sheet, shared strings, styles, table,
//! workbook) that are zipped with fixed relationships, so the XML parsers are explored
//! structurally rather than only through ZIP byte mutations.
//!
//! Invariants: never panics and never produces `MError::Internal`; tables stay within the
//! row limit; no cell holds an internal error.
#![no_main]

use std::io::{Cursor, Write};

use libfuzzer_sys::fuzz_target;
use pbi_m::MError;
use pbi_m::value::{Lazy, TableValue, Value};
use pbi_m::xlsx::{XlsxLimits, inspect_workbook, read_workbook, read_workbook_item};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const LIMITS: XlsxLimits = XlsxLimits {
    max_bytes: 256 * 1024,
    max_event_bytes: 16 * 1024,
    max_shared_strings: 4096,
    max_rows: 1024,
};

const WORKBOOK: &str = r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="S" sheetId="1" r:id="rId1"/></sheets></workbook>"#;
const WORKBOOK_RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#;
const SHEET_RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../tables/table1.xml"/></Relationships>"#;

fn structured(data: &[u8]) -> Option<Vec<u8>> {
    let mut parts = data.split(|b| *b == 0);
    let sheet = parts.next().unwrap_or_default();
    let shared = parts.next();
    let styles = parts.next();
    let table = parts.next();
    let workbook = parts.next().unwrap_or(WORKBOOK.as_bytes());

    let mut out = Cursor::new(Vec::new());
    let mut zip = ZipWriter::new(&mut out);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut entries: Vec<(&str, &[u8])> = vec![
        ("xl/workbook.xml", workbook),
        ("xl/_rels/workbook.xml.rels", WORKBOOK_RELS.as_bytes()),
        ("xl/worksheets/sheet1.xml", sheet),
        ("xl/worksheets/_rels/sheet1.xml.rels", SHEET_RELS.as_bytes()),
    ];
    entries.extend(shared.map(|s| ("xl/sharedStrings.xml", s)));
    entries.extend(styles.map(|s| ("xl/styles.xml", s)));
    entries.extend(table.map(|t| ("xl/tables/table1.xml", t)));
    for (name, bytes) in entries {
        zip.start_file(name, opts).ok()?;
        zip.write_all(bytes).ok()?;
    }
    zip.finish().ok()?;
    Some(out.into_inner())
}

fn check(result: Result<TableValue, MError>, depth: u8) {
    let table = match result {
        Ok(table) => table,
        Err(MError::Internal(message)) => panic!("internal error on XLSX fuzz input: {message}"),
        Err(_) => return,
    };
    assert!(table.row_count() <= LIMITS.max_rows, "row limit exceeded");
    let columns = table.column_names().len();
    for row in 0..table.row_count() {
        for col in 0..columns {
            let Some(cell) = table.cell(row, col) else {
                continue;
            };
            match cell {
                Lazy::Value(Value::Table(inner)) if depth == 0 => check(Ok(inner.clone()), 1),
                Lazy::Error(error) => {
                    if let MError::Internal(message) = error.as_ref() {
                        panic!("internal cell error: {message}");
                    }
                }
                _ => {}
            }
        }
    }
}

fuzz_target!(|data: &[u8]| {
    let bytes = if data.starts_with(b"PK") || data.starts_with(&[0xD0, 0xCF]) {
        data.to_vec()
    } else {
        match structured(data) {
            Some(bytes) => bytes,
            None => return,
        }
    };
    match inspect_workbook(&bytes, &LIMITS) {
        Err(MError::Internal(message)) => panic!("internal error on XLSX fuzz input: {message}"),
        Ok(items) => {
            for item in items.iter().take(4) {
                check(
                    read_workbook_item(&bytes, &item.item, Some(item.kind), true, &LIMITS),
                    1,
                );
            }
        }
        Err(_) => {}
    }
    check(read_workbook(&bytes, false, false, &LIMITS), 0);
});
