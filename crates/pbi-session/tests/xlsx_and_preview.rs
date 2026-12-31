#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::Path;
use std::sync::Arc;

use arrow::array::{ArrayRef, Float64Array};
use arrow::record_batch::RecordBatch;
use parquet::arrow::ArrowWriter;
use pbi_m::{BlobEntry, BlobResolver, ResolverError};
use pbi_session::{
    CancellationToken, FilterSpec, PreviewCellValue, PreviewContent, Session, SessionError,
    SessionLimits, SessionOptions, WorkbookItemKind, XlsxOptions,
};

struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let base = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let path = base.join(format!("{prefix}_{}_{nanos}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn build_stored_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let offset = u32::try_from(out.len()).unwrap();
        let name_bytes = name.as_bytes();
        let crc = crc32(data);
        let size = u32::try_from(data.len()).unwrap();
        let nlen = u16::try_from(name_bytes.len()).unwrap();

        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // Stored
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&nlen.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);

        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&nlen.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }
    let cd_offset = u32::try_from(out.len()).unwrap();
    let cd_size = u32::try_from(central.len()).unwrap();
    let count = u16::try_from(entries.len()).unwrap();
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn sample_workbook_bytes() -> Vec<u8> {
    let wb = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets>
    <sheet name="OrdersSheet" sheetId="1" r:id="rId1"/>
  </sheets>
</workbook>"#;
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
</Relationships>"#;
    let styles = r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><cellXfs count="1"><xf numFmtId="0"/></cellXfs></styleSheet>"#;
    let sheet = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1">
      <c r="A1" t="inlineStr"><is><t>item</t></is></c>
      <c r="B1" t="inlineStr"><is><t>qty</t></is></c>
    </row>
    <row r="2">
      <c r="A2" t="inlineStr"><is><t>Alpha</t></is></c>
      <c r="B2"><v>12</v></c>
    </row>
    <row r="3">
      <c r="A3" t="inlineStr"><is><t>Beta</t></is></c>
      <c r="B3"><v>8</v></c>
    </row>
  </sheetData>
</worksheet>"#;
    build_stored_zip(&[
        ("xl/workbook.xml", wb.as_bytes()),
        ("xl/_rels/workbook.xml.rels", rels.as_bytes()),
        ("xl/styles.xml", styles.as_bytes()),
        ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
    ])
}

fn write_mini_model(dir: &Path) -> std::path::PathBuf {
    let pbip = dir.join("Test.pbip");
    fs::write(
        &pbip,
        r#"{"version":"1.0","artifacts":[{"report":{"path":"Test.Report"}}]}"#,
    )
    .unwrap();
    fs::create_dir_all(dir.join("Test.SemanticModel/definition/tables")).unwrap();
    fs::write(
        dir.join("Test.SemanticModel/definition.pbism"),
        r#"{"version":"4.2","settings":{}}"#,
    )
    .unwrap();
    fs::write(
        dir.join("Test.SemanticModel/definition/database.tmdl"),
        "database\n\tcompatibilityLevel: 1567\n",
    )
    .unwrap();
    fs::write(
        dir.join("Test.SemanticModel/definition/model.tmdl"),
        "model Model\n\tculture: en-US\n\nref table Orders\n\nexpression SharedMult = 3\n\tlineageTag: 00000000-0000-0000-0000-000000000001\n",
    )
    .unwrap();
    fs::write(
        dir.join("Test.SemanticModel/definition/tables/Orders.tmdl"),
        "table Orders\n\n\tmeasure TotalQty = SUM(Orders[Qty])\n\n\tcolumn Item\n\t\tdataType: string\n\t\tsourceColumn: Item\n\n\tcolumn Qty\n\t\tdataType: int64\n\t\tsourceColumn: Qty\n\n\tpartition Orders = m\n\t\tmode: import\n\t\tsource = #table({\"Item\", \"Qty\"}, {{\"Init\", 1}})\n",
    )
    .unwrap();
    fs::create_dir_all(dir.join("Test.Report/definition/pages/p1")).unwrap();
    fs::write(
        dir.join("Test.Report/definition.pbir"),
        r#"{"version":"4.0","datasetReference":{"byPath":{"path":"../Test.SemanticModel"}}}"#,
    )
    .unwrap();
    fs::write(
        dir.join("Test.Report/definition/report.json"),
        r#"{"$schema":"https://developer.microsoft.com/json-schemas/fabric/item/report/definition/report/3.0.0/schema.json","themeCollection":{"baseTheme":{"name":"CY24SU10","reportVersionAtImport":{"visual":"2.0.0","report":"3.0.0","page":"2.0.0"},"type":"SharedResources"}}}"#,
    )
    .unwrap();
    pbip
}

#[tokio::test]
async fn inspect_and_load_xlsx_updates_model_and_dax() {
    let dir = TempDir::new("xlsx_sess");
    let pbip = write_mini_model(dir.path());
    let session = Session::open(&pbip, SessionOptions::default()).unwrap();

    let xlsx_bytes = sample_workbook_bytes();
    let items = session.inspect_xlsx(xlsx_bytes.clone()).await.unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].name, "OrdersSheet");
    assert_eq!(items[0].kind, WorkbookItemKind::Sheet);

    let report = session
        .load_xlsx("Orders", xlsx_bytes, XlsxOptions::default())
        .await
        .unwrap();
    assert_eq!(report.tables[0].rows, 2);

    let v = session
        .evaluate_measure("TotalQty", &FilterSpec::default(), CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(v.value.unwrap().to_string(), "20");

    // Hostile encrypted OLE input surfaces cleanly as SessionError::Xlsx
    let ole = vec![0xD0u8, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, 0x00];
    let err = session.inspect_xlsx(ole).await.unwrap_err();
    assert!(matches!(err, SessionError::Xlsx { .. }), "got {err:?}");
}

#[tokio::test]
async fn xlsx_load_counts_against_the_session_memory_cap() {
    let dir = TempDir::new("xlsx_mem");
    let pbip = write_mini_model(dir.path());
    let options = SessionOptions {
        limits: SessionLimits {
            max_memory_bytes: 40 * 1024,
            ..SessionLimits::default()
        },
        ..SessionOptions::default()
    };
    let session = Session::open(&pbip, options).unwrap();

    let mut rows = String::from(
        r#"<row r="1"><c r="A1" t="inlineStr"><is><t>Item</t></is></c><c r="B1" t="inlineStr"><is><t>Qty</t></is></c></row>"#,
    );
    for r in 2..=10_001 {
        rows.push_str(&format!(
            r#"<row r="{r}"><c r="A{r}" t="inlineStr"><is><t>Item {r}</t></is></c><c r="B{r}"><v>{r}</v></c></row>"#
        ));
    }
    let wb = r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Big" sheetId="1" r:id="rId1"/></sheets></workbook>"#;
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#;
    let sheet = format!(
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{rows}</sheetData></worksheet>"#
    );
    let bytes = build_stored_zip(&[
        ("xl/workbook.xml", wb.as_bytes()),
        ("xl/_rels/workbook.xml.rels", rels.as_bytes()),
        ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
    ]);

    let before = session
        .row_count("Orders", None, Default::default())
        .await
        .unwrap();
    let err = session
        .load_xlsx("Orders", bytes, XlsxOptions::default())
        .await
        .unwrap_err();
    assert!(
        matches!(err, SessionError::MemoryLimit { .. }),
        "got {err:?}"
    );
    assert_eq!(
        session
            .row_count("Orders", None, Default::default())
            .await
            .unwrap(),
        before,
        "the live data is untouched"
    );
}

#[tokio::test]
async fn session_preview_m_uses_shared_expressions_and_steps() {
    let dir = TempDir::new("m_prev_sess");
    let pbip = write_mini_model(dir.path());
    let session = Session::open(&pbip, SessionOptions::default()).unwrap();

    let m_query = r#"
let
    Base = #table(type table [Item = text, Qty = Int64.Type], {{"A", 2}, {"B", 5}}),
    Scaled = Table.AddColumn(Base, "Scaled", each [Qty] * SharedMult),
    Filtered = Table.SelectRows(Scaled, each [Scaled] > 10)
in
    Filtered
"#;
    let steps = session.m_steps(m_query).unwrap();
    assert_eq!(steps.len(), 3);

    let prev0 = session
        .preview_m_steps(m_query, Some(0), Some(10), CancellationToken::new())
        .await
        .unwrap();
    let PreviewContent::Table(t0) = prev0.content else {
        panic!("expected table");
    };
    assert_eq!(t0.rows.len(), 2);

    let prev2 = session
        .preview_m_steps(m_query, None, Some(10), CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(prev2.step_index, 2);
    let PreviewContent::Table(t2) = prev2.content else {
        panic!("expected table");
    };
    assert_eq!(t2.rows.len(), 1);
    assert_eq!(t2.rows[0][0], PreviewCellValue::Text("B".into()));
    assert_eq!(t2.rows[0][2], PreviewCellValue::Number(15.0));
}

#[derive(Debug)]
struct OneFile(Vec<u8>);

impl BlobResolver for OneFile {
    fn list(&self, _container_url: &str) -> Result<Vec<BlobEntry>, ResolverError> {
        Ok(vec![BlobEntry {
            name: "data.parquet".to_owned(),
            size: None,
            modified: None,
        }])
    }

    fn open(&self, _container_url: &str, _name: &str) -> Result<Vec<u8>, ResolverError> {
        Ok(self.0.clone())
    }
}

#[tokio::test]
async fn a_preview_stops_at_the_memory_limit_of_the_session() {
    let values: ArrayRef = Arc::new((0..20_000).map(f64::from).collect::<Float64Array>());
    let batch = RecordBatch::try_from_iter([("Amount", values)]).unwrap();
    let mut bytes = Vec::new();
    let mut writer = ArrowWriter::try_new(&mut bytes, batch.schema(), None).unwrap();
    writer.write(&batch).unwrap();
    writer.close().unwrap();
    let dir = TempDir::new("m_prev_memory");
    let pbip = write_mini_model(dir.path());
    let query = r#"let B = AzureStorage.Blobs("https://example.invalid") in Parquet.Document(B{[Name="data.parquet"]}[Content])"#;

    let mut rows = Vec::new();
    for max_memory_bytes in [100 * 1024, 10 * 1024 * 1024] {
        let options = SessionOptions {
            resolver: Some(Arc::new(OneFile(bytes.clone()))),
            limits: SessionLimits {
                max_memory_bytes,
                ..SessionLimits::default()
            },
            ..SessionOptions::default()
        };
        let session = Session::open(&pbip, options).unwrap();
        let preview = session
            .preview_m_steps(query, None, Some(10), CancellationToken::new())
            .await;
        rows.push(preview.ok().map(|p| match p.content {
            PreviewContent::Table(t) => t.total_rows,
            other => panic!("{other:?}"),
        }));
    }

    assert_eq!(rows, [None, Some(Some(20_000))]);
}
