#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::{Cursor, Write};
use std::sync::Arc;

use chrono::NaiveDate;
use indexmap::IndexMap;
use pbi_m::eval::{EvalOptions, Limits};
use pbi_m::value::{Lazy, Value};
use pbi_m::xlsx::{
    WorkbookItemKind, XlsxLimits, inspect_workbook, read_workbook, read_workbook_item,
};
use pbi_m::{Engine, MError, ResolverErrorKind};
use zip::CompressionMethod;
use zip::write::{SimpleFileOptions, ZipWriter};

fn build_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut buf = Cursor::new(Vec::new());
    {
        let mut w = ZipWriter::new(&mut buf);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for (path, data) in entries {
            w.start_file(path, opts).expect("start file");
            w.write_all(data).expect("write data");
        }
        w.finish().expect("finish zip");
    }
    buf.into_inner()
}

fn minimal_workbook_files<'a>(
    sheets: &[(&'a str, &'a str, bool)],
    sheet_xmls: &'a [(&'a str, &'a str)],
    extra: &'a [(&'a str, &'a str)],
) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut sheet_elems = String::new();
    let mut rel_elems = String::new();
    for (idx, (name, target, hidden)) in sheets.iter().enumerate() {
        let rid = format!("rId{}", idx + 1);
        let state = if *hidden { r#" state="hidden""# } else { "" };
        sheet_elems.push_str(&format!(
            r#"<sheet name="{name}" sheetId="{}" r:id="{rid}"{state}/>"#,
            idx + 1
        ));
        rel_elems.push_str(&format!(
            r#"<Relationship Id="{rid}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="{target}"/>"#
        ));
    }
    let rels_id_offset = sheets.len() + 1;
    rel_elems.push_str(&format!(
        r#"<Relationship Id="rId{rels_id_offset}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#
    ));

    let wb = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets>{sheet_elems}</sheets>
</workbook>"#
    );
    let wb_rels = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rel_elems}</Relationships>"#
    );
    let styles = r#"<?xml version="1.0" encoding="UTF-8"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <cellXfs count="2">
    <xf numFmtId="0"/>
    <xf numFmtId="14"/>
  </cellXfs>
</styleSheet>"#;

    files.push(("xl/workbook.xml".into(), wb.into_bytes()));
    files.push(("xl/_rels/workbook.xml.rels".into(), wb_rels.into_bytes()));
    files.push(("xl/styles.xml".into(), styles.as_bytes().to_vec()));
    for (p, xml) in sheet_xmls {
        files.push(((*p).into(), xml.as_bytes().to_vec()));
    }
    for (p, xml) in extra {
        files.push(((*p).into(), xml.as_bytes().to_vec()));
    }
    files
}

fn zip_owned(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let refs: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(p, d)| (p.as_str(), d.as_slice()))
        .collect();
    build_zip(&refs)
}

#[test]
fn reads_workbook_sheets_tables_types_sparse_and_errors() {
    let sheet1 = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheetData>
    <row r="1">
      <c r="A1" t="s"><v>0</v></c>
      <c r="B1" t="s"><v>1</v></c>
      <c r="C1" t="inlineStr"><is><t>Active</t></is></c>
      <c r="D1" t="str"><v>When</v></c>
    </row>
    <row r="2">
      <c r="A2" t="s"><v>2</v></c>
      <c r="B2" t="n"><v>42.5</v></c>
      <c r="C2" t="b"><v>1</v></c>
      <c r="D2" s="1"><v>44927</v></c>
    </row>
    <row r="4">
      <c r="A4" t="s"><v>3</v></c>
      <c r="B4" t="e"><v>#DIV/0!</v></c>
      <c r="D4" s="1"><v>61</v></c>
    </row>
  </sheetData>
  <tableParts count="1"><tablePart r:id="rId1"/></tableParts>
</worksheet>"#;

    let sheet2 = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1"><c r="A1" t="inlineStr"><is><t>Secret</t></is></c></row>
  </sheetData>
</worksheet>"#;

    let sst = r#"<?xml version="1.0" encoding="UTF-8"?>
<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="4" uniqueCount="4">
  <si><t>Product</t></si>
  <si><r><t>Amount</t></r><rPh sb="0" eb="6"><t>ignored</t></rPh></si>
  <si><t>Widget</t></si>
  <si><r><t xml:space="preserve">Rich </t></r><r><t>Gadget</t></r></si>
</sst>"#;

    let sheet1_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../tables/table1.xml"/>
</Relationships>"#;

    let table1 = r#"<?xml version="1.0" encoding="UTF-8"?>
<table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="1" name="SalesTbl" displayName="SalesTbl" ref="A1:D4" headerRowCount="1" totalsRowCount="0">
  <tableColumns count="4">
    <tableColumn id="1" name="Product"/>
    <tableColumn id="2" name="Amount"/>
    <tableColumn id="3" name="Active"/>
    <tableColumn id="4" name="When"/>
  </tableColumns>
</table>"#;

    let mut files = minimal_workbook_files(
        &[
            ("Sales", "worksheets/sheet1.xml", false),
            ("Hidden", "worksheets/sheet2.xml", true),
        ],
        &[
            ("xl/worksheets/sheet1.xml", sheet1),
            ("xl/worksheets/sheet2.xml", sheet2),
        ],
        &[
            ("xl/sharedStrings.xml", sst),
            ("xl/worksheets/_rels/sheet1.xml.rels", sheet1_rels),
            ("xl/tables/table1.xml", table1),
        ],
    );
    // Add sharedStrings rel to workbook rels.
    let rels_idx = files
        .iter()
        .position(|(p, _)| p == "xl/_rels/workbook.xml.rels")
        .expect("rels");
    let rels_str = String::from_utf8(files[rels_idx].1.clone()).expect("utf8");
    files[rels_idx].1 = rels_str
        .replace(
            "</Relationships>",
            r#"<Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/></Relationships>"#,
        )
        .into_bytes();

    let xlsx = zip_owned(&files);
    let limits = XlsxLimits::default();
    let info = inspect_workbook(&xlsx, &limits).expect("inspect");
    assert_eq!(info.len(), 3);
    assert_eq!(info[0].name, "Sales");
    assert_eq!(info[0].kind, WorkbookItemKind::Sheet);
    assert!(!info[0].hidden);
    assert_eq!(info[1].name, "Hidden");
    assert!(info[1].hidden);
    assert_eq!(info[2].name, "SalesTbl");
    assert_eq!(info[2].kind, WorkbookItemKind::Table);
    assert_eq!(
        info[2].column_names,
        vec!["Product", "Amount", "Active", "When"]
    );

    let sales = read_workbook_item(&xlsx, "Sales", Some(WorkbookItemKind::Sheet), true, &limits)
        .expect("read Sales");
    assert_eq!(
        sales
            .column_names()
            .iter()
            .map(|s| s.as_ref())
            .collect::<Vec<_>>(),
        vec!["Product", "Amount", "Active", "When"]
    );
    assert_eq!(sales.row_count(), 3); // row 2, sparse blank row 3, row 4

    // Row 2 -> index 0
    assert_eq!(
        sales.cell(0, 0).expect("A2").resolved().ok(),
        Some(Value::Text(Arc::from("Widget")))
    );
    assert_eq!(
        sales.cell(0, 1).expect("B2").resolved().ok(),
        Some(Value::Number(42.5))
    );
    assert_eq!(
        sales.cell(0, 2).expect("C2").resolved().ok(),
        Some(Value::Logical(true))
    );
    assert_eq!(
        sales.cell(0, 3).expect("D2").resolved().ok(),
        Some(Value::DateTime(
            NaiveDate::from_ymd_opt(2023, 1, 1)
                .expect("date")
                .and_hms_opt(0, 0, 0)
                .expect("t")
        ))
    );

    // Sparse omitted row 3 -> index 1
    assert_eq!(
        sales.cell(1, 0).expect("A3").resolved().ok(),
        Some(Value::Null)
    );

    // Row 4 -> index 2: rich string concatenated (with phonetic skipped), #DIV/0! error preserved per cell, Excel serial 61 = 1900-03-01
    assert_eq!(
        sales.cell(2, 0).expect("A4").resolved().ok(),
        Some(Value::Text(Arc::from("Rich Gadget")))
    );
    match sales.cell(2, 1).expect("B4") {
        Lazy::Error(e) => assert!(e.to_string().contains("#DIV/0!"), "got {e}"),
        other => panic!("expected cell error, got {other:?}"),
    }
    assert_eq!(
        sales.cell(2, 3).expect("D4").resolved().ok(),
        Some(Value::DateTime(
            NaiveDate::from_ymd_opt(1900, 3, 1)
                .expect("date")
                .and_hms_opt(0, 0, 0)
                .expect("t")
        ))
    );

    // Table item reads identically
    let tbl = read_workbook_item(
        &xlsx,
        "SalesTbl",
        Some(WorkbookItemKind::Table),
        true,
        &limits,
    )
    .expect("read table");
    assert_eq!(tbl.row_count(), 3);
}

#[test]
fn date1904_and_duplicate_header_promotion_work() {
    let wb = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <workbookPr date1904="1"/>
  <sheets><sheet name="Dates" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#;
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
</Relationships>"#;
    let styles = r#"<?xml version="1.0" encoding="UTF-8"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <numFmts count="1"><numFmt numFmtId="164" formatCode="yyyy-mm-dd hh:mm:ss"/></numFmts>
  <cellXfs count="2">
    <xf numFmtId="0"/>
    <xf numFmtId="164"/>
  </cellXfs>
</styleSheet>"#;
    let sheet = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1">
      <c r="A1" t="inlineStr"><is><t>Col</t></is></c>
      <c r="B1" t="inlineStr"><is><t>Col</t></is></c>
      <c r="D1" t="inlineStr"><is><t>TimeOnly</t></is></c>
    </row>
    <row r="2">
      <c r="A2" s="1"><v>1.5</v></c>
      <c r="B2" t="d"><v>2024-06-15</v></c>
      <c r="D2" s="1"><v>0.5</v></c>
    </row>
  </sheetData>
</worksheet>"#;
    let xlsx = build_zip(&[
        ("xl/workbook.xml", wb.as_bytes()),
        ("xl/_rels/workbook.xml.rels", rels.as_bytes()),
        ("xl/styles.xml", styles.as_bytes()),
        ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
    ]);
    let nav = read_workbook(&xlsx, true, false, &XlsxLimits::default()).expect("read");
    assert_eq!(nav.row_count(), 1);
    let data = nav.cell(0, 1).expect("Data").resolved().expect("table");
    let Value::Table(t) = data else {
        panic!("expected table")
    };
    let names: Vec<&str> = t.column_names().iter().map(|s| s.as_ref()).collect();
    assert_eq!(names, vec!["Col", "Col_1", "Column3", "TimeOnly"]);
    // date1904 = 1: day 1.5 -> 1904-01-02 12:00:00
    assert_eq!(
        t.cell(0, 0).expect("A2").resolved().ok(),
        Some(Value::DateTime(
            NaiveDate::from_ymd_opt(1904, 1, 2)
                .expect("d")
                .and_hms_opt(12, 0, 0)
                .expect("t")
        ))
    );
    assert_eq!(
        t.cell(0, 3).expect("D2").resolved().ok(),
        Some(Value::DateTime(
            NaiveDate::from_ymd_opt(1904, 1, 1)
                .expect("d")
                .and_hms_opt(12, 0, 0)
                .expect("t")
        ))
    );
}

#[test]
fn excel_workbook_stdlib_evaluates_in_m_query() {
    let sheet = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1"><c r="A1" t="inlineStr"><is><t>Item</t></is></c><c r="B1" t="inlineStr"><is><t>Qty</t></is></c></row>
    <row r="2"><c r="A2" t="inlineStr"><is><t>Pen</t></is></c><c r="B2"><v>5</v></c></row>
    <row r="3"><c r="A3" t="inlineStr"><is><t>Book</t></is></c><c r="B3"><v>10</v></c></row>
  </sheetData>
</worksheet>"#;
    let files = minimal_workbook_files(
        &[("Orders", "worksheets/sheet1.xml", false)],
        &[("xl/worksheets/sheet1.xml", sheet)],
        &[],
    );
    let xlsx = zip_owned(&files);

    let resolver = Arc::new(DummyBlob(xlsx));
    let engine = Engine::new(EvalOptions {
        resolver,
        limits: Limits::default(),
        ..EvalOptions::default()
    });
    let query = r#"
let
    Source = Excel.Workbook(AzureStorage.Blobs("https://acct.blob.core.windows.net/c"){[Name = "data.xlsx"]}[Content], true, false),
    Orders = Source{[Item = "Orders", Kind = "Sheet"]}[Data],
    Big = Table.SelectRows(Orders, each [Qty] > 6)
in
    Big
"#;
    let Value::Table(res) = engine
        .evaluate_query(query, &IndexMap::new())
        .expect("eval")
    else {
        panic!("expected table");
    };
    assert_eq!(res.row_count(), 1);
    assert_eq!(
        res.cell(0, 0).expect("Item").resolved().ok(),
        Some(Value::Text(Arc::from("Book")))
    );
    assert_eq!(
        res.cell(0, 1).expect("Qty").resolved().ok(),
        Some(Value::Number(10.0))
    );
}

#[test]
fn entity_and_character_references_are_kept_in_text() {
    let sheet = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1">
      <c r="A1" t="s"><v>0</v></c>
      <c r="B1" t="inlineStr"><is><t>Q&amp;A &lt;tag&gt; &quot;x&quot; &apos;y&apos;</t></is></c>
      <c r="C1" t="str"><v>caf&#233;&#x2603;</v></c>
    </row>
  </sheetData>
</worksheet>"#;
    let sst = r#"<?xml version="1.0" encoding="UTF-8"?>
<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="1" uniqueCount="1">
  <si><t>A &amp; B&#10;C</t></si>
</sst>"#;
    let mut files = minimal_workbook_files(
        &[("S", "worksheets/sheet1.xml", false)],
        &[("xl/worksheets/sheet1.xml", sheet)],
        &[("xl/sharedStrings.xml", sst)],
    );
    let idx = files
        .iter()
        .position(|(p, _)| p == "xl/_rels/workbook.xml.rels")
        .expect("rels");
    files[idx].1 = String::from_utf8_lossy(&files[idx].1)
        .replace("</Relationships>", r#"<Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/></Relationships>"#)
        .into_bytes();
    let xlsx = zip_owned(&files);
    let limits = XlsxLimits::default();
    let t = read_workbook_item(&xlsx, "S", Some(WorkbookItemKind::Sheet), false, &limits)
        .expect("read");
    let text = |col| match t.cell(0, col).expect("cell").resolved().expect("value") {
        Value::Text(s) => s.to_string(),
        other => panic!("expected text, got {other:?}"),
    };
    assert_eq!(text(0), "A & B\nC");
    assert_eq!(text(1), "Q&A <tag> \"x\" 'y'");
    assert_eq!(text(2), "caf\u{e9}\u{2603}");

    let custom = sheet
        .replace(r#"<c r="A1" t="s"><v>0</v></c>"#, "")
        .replace("&amp;", "&custom;");
    let custom_files = minimal_workbook_files(
        &[("S", "worksheets/sheet1.xml", false)],
        &[("xl/worksheets/sheet1.xml", &custom)],
        &[],
    );
    let err = read_workbook(&zip_owned(&custom_files), false, false, &limits)
        .expect_err("undeclared entity");
    assert!(err.to_string().contains("&custom;"), "got {err}");
}

#[test]
fn date_cells_are_datetimes_by_power_query_serial_rules() {
    let cells: String = [1.0, 59.0, 60.0, 61.0, 45_000.75, 0.25, -1.5]
        .iter()
        .enumerate()
        .map(|(i, v)| {
            format!(
                r#"<c r="{}1" s="1"><v>{v}</v></c>"#,
                (b'A' + i as u8) as char
            )
        })
        .collect();
    let sheet = format!(
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1">{cells}</row></sheetData></worksheet>"#
    );
    let files = minimal_workbook_files(
        &[("S", "worksheets/sheet1.xml", false)],
        &[("xl/worksheets/sheet1.xml", &sheet)],
        &[],
    );
    let t = read_workbook_item(
        &zip_owned(&files),
        "S",
        Some(WorkbookItemKind::Sheet),
        false,
        &XlsxLimits::default(),
    )
    .expect("read");
    let dt = |y, m, d, h, min| {
        Value::DateTime(
            NaiveDate::from_ymd_opt(y, m, d)
                .expect("d")
                .and_hms_opt(h, min, 0)
                .expect("t"),
        )
    };
    let expected = [
        dt(1899, 12, 31, 0, 0),
        dt(1900, 2, 27, 0, 0),
        dt(1900, 2, 28, 0, 0),
        dt(1900, 3, 1, 0, 0),
        dt(2023, 3, 15, 18, 0),
        dt(1899, 12, 30, 6, 0),
        dt(1899, 12, 29, 12, 0),
    ];
    for (col, want) in expected.into_iter().enumerate() {
        assert_eq!(
            t.cell(0, col).expect("cell").resolved().ok(),
            Some(want),
            "column {col}"
        );
    }
}

#[derive(Debug)]
struct DummyBlob(Vec<u8>);

impl pbi_m::BlobResolver for DummyBlob {
    fn list(&self, _container_url: &str) -> Result<Vec<pbi_m::BlobEntry>, pbi_m::ResolverError> {
        Ok(vec![pbi_m::BlobEntry {
            name: "data.xlsx".into(),
            size: Some(self.0.len() as u64),
            modified: None,
        }])
    }

    fn open(&self, _container_url: &str, name: &str) -> Result<Vec<u8>, pbi_m::ResolverError> {
        if name == "data.xlsx" {
            Ok(self.0.clone())
        } else {
            Err(pbi_m::ResolverError::new(
                ResolverErrorKind::NotFound,
                format!("blob {name} not found"),
            ))
        }
    }
}

#[test]
fn hostile_workbooks_are_rejected_safely() {
    let limits = XlsxLimits {
        max_bytes: 128 * 1024,
        max_event_bytes: 4096,
        max_shared_strings: 1000,
        max_rows: 10_000,
    };

    // 1. Encrypted / OLE compound file magic
    let ole = [0xD0u8, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, 0x00, 0x00];
    let err = inspect_workbook(&ole, &limits).expect_err("OLE must fail");
    assert!(matches!(err, MError::Evaluation { .. }), "got {err:?}");
    assert!(
        err.to_string().to_lowercase().contains("encrypt"),
        "got {err}"
    );

    // 2. sharedStrings uniqueCount bomb
    let bomb_sst = r#"<?xml version="1.0" encoding="UTF-8"?>
<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" uniqueCount="999999999"></sst>"#;
    let mut files = minimal_workbook_files(
        &[("S", "worksheets/sheet1.xml", false)],
        &[(
            "xl/worksheets/sheet1.xml",
            r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData/></worksheet>"#,
        )],
        &[("xl/sharedStrings.xml", bomb_sst)],
    );
    let idx = files
        .iter()
        .position(|(p, _)| p == "xl/_rels/workbook.xml.rels")
        .expect("r");
    files[idx].1 = String::from_utf8_lossy(&files[idx].1)
        .replace("</Relationships>", r#"<Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/></Relationships>"#)
        .into_bytes();
    assert!(matches!(
        inspect_workbook(&zip_owned(&files), &limits),
        Err(MError::LimitExceeded {
            kind: pbi_m::LimitKind::Bytes,
            ..
        })
    ));

    // 3. Single XML element > max_event_bytes
    let huge_text = "A".repeat(16_384);
    let bomb_sheet = format!(
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>{huge_text}</t></is></c></row></sheetData></worksheet>"#
    );
    let bomb_files = minimal_workbook_files(
        &[("S", "worksheets/sheet1.xml", false)],
        &[("xl/worksheets/sheet1.xml", &bomb_sheet)],
        &[],
    );
    assert!(matches!(
        read_workbook(&zip_owned(&bomb_files), false, false, &limits),
        Err(MError::LimitExceeded {
            kind: pbi_m::LimitKind::Bytes,
            ..
        })
    ));

    // 4. Inverted / out-of-bounds tableN.xml ref
    let bad_table = r#"<table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="1" name="Bad" ref="D5:B2"/>"#;
    let tbl_rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../tables/table1.xml"/></Relationships>"#;
    let bad_tbl_files = minimal_workbook_files(
        &[("S", "worksheets/sheet1.xml", false)],
        &[(
            "xl/worksheets/sheet1.xml",
            r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheetData/><tableParts count="1"><tablePart r:id="rId1"/></tableParts></worksheet>"#,
        )],
        &[
            ("xl/worksheets/_rels/sheet1.xml.rels", tbl_rels),
            ("xl/tables/table1.xml", bad_table),
        ],
    );
    let inv_err = inspect_workbook(&zip_owned(&bad_tbl_files), &limits).expect_err("inverted");
    assert!(inv_err.to_string().contains("inverted"), "got {inv_err}");

    // 5. Relationship path traversal outside xl/
    let trav_rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../../etc/passwd"/></Relationships>"#;
    let trav_files = minimal_workbook_files(
        &[("S", "worksheets/sheet1.xml", false)],
        &[(
            "xl/worksheets/sheet1.xml",
            r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheetData/><tableParts count="1"><tablePart r:id="rId1"/></tableParts></worksheet>"#,
        )],
        &[("xl/worksheets/_rels/sheet1.xml.rels", trav_rels)],
    );
    let trav_err = inspect_workbook(&zip_owned(&trav_files), &limits).expect_err("traversal");
    assert!(trav_err.to_string().contains("escapes"), "got {trav_err}");

    // 6. Out-of-order rows
    let ooo_sheet = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="5"><c r="A5"><v>1</v></c></row><row r="2"><c r="A2"><v>2</v></c></row></sheetData></worksheet>"#;
    let ooo_files = minimal_workbook_files(
        &[("S", "worksheets/sheet1.xml", false)],
        &[("xl/worksheets/sheet1.xml", ooo_sheet)],
        &[],
    );
    let ooo_err = read_workbook(&zip_owned(&ooo_files), false, false, &limits).expect_err("ooo");
    assert!(
        ooo_err.to_string().contains("out of order"),
        "got {ooo_err}"
    );

    // 7. Decompression bomb exceeding shared workbook byte budget
    let filler = "x".repeat(256 * 1024);
    let bloat_sheet = format!(
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>{filler}</t></is></c></row></sheetData></worksheet>"#
    );
    let bloat_files = minimal_workbook_files(
        &[("S", "worksheets/sheet1.xml", false)],
        &[("xl/worksheets/sheet1.xml", &bloat_sheet)],
        &[],
    );
    assert!(matches!(
        read_workbook(&zip_owned(&bloat_files), false, false, &limits),
        Err(MError::LimitExceeded {
            kind: pbi_m::LimitKind::Bytes,
            ..
        })
    ));

    // 7. Truncated garbage bytes
    assert!(inspect_workbook(b"PK\x03\x04truncated", &limits).is_err());
}

#[test]
fn zip_entry_count_and_compression_ratio_are_capped() {
    let limits = XlsxLimits::default();
    let sheet = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData/></worksheet>"#;

    let mut many = minimal_workbook_files(
        &[("S", "worksheets/sheet1.xml", false)],
        &[("xl/worksheets/sheet1.xml", sheet)],
        &[],
    );
    many.extend((0..10_000).map(|i| (format!("xl/media/pad{i}.bin"), Vec::new())));
    let err = inspect_workbook(&zip_owned(&many), &limits).expect_err("too many entries");
    assert!(err.to_string().contains("entries"), "got {err}");

    let bomb = format!(
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData/>{}</worksheet>"#,
        " ".repeat(8 * 1024 * 1024)
    );
    let bomb_files = minimal_workbook_files(
        &[("S", "worksheets/sheet1.xml", false)],
        &[("xl/worksheets/sheet1.xml", &bomb)],
        &[],
    );
    let err = read_workbook(&zip_owned(&bomb_files), false, false, &limits).expect_err("ratio");
    assert!(err.to_string().contains("expands more than"), "got {err}");
}
