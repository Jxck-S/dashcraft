#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::fs;
use std::path::PathBuf;

use common::{MINI_TOTAL, Runner, mini_pbip, tmp_dir};
use pbi_ops::{OpErrorCode, PathPolicy, Registry, Workspace};
use serde_json::json;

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
        out.extend_from_slice(&0u16.to_le_bytes());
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

fn write_sales_xlsx(path: &PathBuf) {
    let wb = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets><sheet name="Q1" sheetId="1" r:id="rId1"/></sheets>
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
      <c r="A1" t="inlineStr"><is><t>Item</t></is></c>
      <c r="B1" t="inlineStr"><is><t>Region</t></is></c>
      <c r="C1" t="inlineStr"><is><t>Amount</t></is></c>
    </row>
    <row r="2">
      <c r="A2" t="inlineStr"><is><t>Hat</t></is></c>
      <c r="B2" t="inlineStr"><is><t>East</t></is></c>
      <c r="C2"><v>25</v></c>
    </row>
    <row r="3">
      <c r="A3" t="inlineStr"><is><t>Boot</t></is></c>
      <c r="B3" t="inlineStr"><is><t>West</t></is></c>
      <c r="C3"><v>75</v></c>
    </row>
  </sheetData>
</worksheet>"#;
    let bytes = build_stored_zip(&[
        ("xl/workbook.xml", wb.as_bytes()),
        ("xl/_rels/workbook.xml.rels", rels.as_bytes()),
        ("xl/styles.xml", styles.as_bytes()),
        ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
    ]);
    fs::write(path, bytes).unwrap();
}

#[tokio::test]
async fn data_inspect_and_load_xlsx_commands_work() {
    let dir = tmp_dir("ops_xlsx");
    let pbip = mini_pbip(dir.path());
    let xlsx_path = dir.path().join("sales.xlsx");
    write_sales_xlsx(&xlsx_path);

    let r = Runner::new();
    let d = r.open(json!({"path": pbip})).await;

    // Baseline after initial refresh
    r.run("data.refresh", json!({"docId": d})).await;
    let before = r
        .run(
            "dax.evaluateMeasure",
            json!({"docId": d, "measure": "Total"}),
        )
        .await;
    assert_eq!(before["measure"]["value"], MINI_TOTAL);

    let insp = r.run("data.inspectXlsx", json!({"path": xlsx_path})).await;
    assert_eq!(insp["items"].as_array().unwrap().len(), 1);
    assert_eq!(insp["items"][0]["name"], "Q1");
    assert_eq!(insp["items"][0]["kind"], "sheet");

    let loaded = r
        .run(
            "data.loadXlsx",
            json!({
                "docId": d,
                "table": "Sales",
                "path": xlsx_path,
                "options": {"item": "Q1", "useHeaders": true}
            }),
        )
        .await;
    assert_eq!(loaded["tables"][0]["rows"], 2);

    let after = r
        .run(
            "dax.evaluateMeasure",
            json!({"docId": d, "measure": "Total"}),
        )
        .await;
    assert_eq!(after["measure"]["value"], 100);

    // Confined PathPolicy rejects outside paths on data.inspectXlsx & data.loadXlsx
    let outside = tmp_dir("ops_xlsx_outside");
    let outside_xlsx = outside.path().join("outside.xlsx");
    write_sales_xlsx(&outside_xlsx);
    let restricted = Runner::with(
        Registry::default_catalog(),
        Workspace::with_policy(
            PathPolicy::restricted([dir.path()], Vec::<&std::path::Path>::new()).unwrap(),
        ),
    );
    let d2 = restricted.open(json!({"path": pbip})).await;
    let denied = restricted
        .try_run("data.inspectXlsx", json!({"path": outside_xlsx}))
        .await
        .unwrap_err();
    assert_eq!(denied.code, OpErrorCode::PathDenied);
    let denied_load = restricted
        .try_run(
            "data.loadXlsx",
            json!({"docId": d2, "table": "Sales", "path": outside_xlsx}),
        )
        .await
        .unwrap_err();
    assert_eq!(denied_load.code, OpErrorCode::PathDenied);

    // data.page observes the 2 replaced XLSX rows
    let page = r
        .run(
            "data.page",
            json!({"docId": d, "table": "Sales", "limit": 10}),
        )
        .await;
    assert_eq!(page["totalRows"], 2);
    assert_eq!(page["rows"][0][0], "Hat");

    // m.preview also works with docId shared M model definitions
    let doc_prev = r
        .run(
            "m.preview",
            json!({
                "docId": d,
                "text": "let S = Sales in Table.RowCount(S)",
                "stepIndex": 1
            }),
        )
        .await;
    assert_eq!(doc_prev["resultKind"], "scalar");
    assert_eq!(doc_prev["scalar"], 60.0);
}

#[tokio::test]
async fn m_preview_command_handles_steps_cell_errors_and_infinity() {
    let r = Runner::new();
    let text = r#"
let
    Source = #table({"A", "B", "C"}, {{1, Number.FromText("bad"), 1 / 0}, {2, 20, -1 / 0}}),
    Renamed = Table.RenameColumns(Source, {{"A", "Key"}})
in
    Renamed
"#;
    let out = r
        .run(
            "m.preview",
            json!({
                "text": text,
                "stepIndex": 1,
                "maxRows": 10
            }),
        )
        .await;
    assert_eq!(out["stepIndex"], 1);
    assert_eq!(out["stepName"], "Renamed");
    assert_eq!(out["steps"].as_array().unwrap().len(), 2);
    assert_eq!(out["resultKind"], "table");
    assert_eq!(out["rows"][0][1], serde_json::Value::Null);
    assert_eq!(out["rows"][0][2], "#infinity");
    assert_eq!(out["rows"][1][2], "-#infinity");
    assert_eq!(out["cellErrors"].as_array().unwrap().len(), 1);
    assert_eq!(out["cellErrors"][0]["column"], "B");

    let bad = r
        .try_run("m.preview", json!({"text": "1", "maxRows": 0}))
        .await
        .unwrap_err();
    assert_eq!(bad.code, OpErrorCode::InvalidParams);
}
