//! `export.table`, `export.visualData`, `export.model`, `convert.pbip`,
//! `convert.pbit`, `convert.pbix`.

use std::path::{Component, Path, PathBuf};

use pbi_core::{
    CoreError, ModelData, OpenedDocument, PbixMode, TableValues, pbip_files, pbit_bytes,
    pbix_output_with_data, pbix_tables_needing_data,
};
use pbi_model::{Model, names_eq};
use pbi_render::query::VisualTable;
use pbi_session::{
    CsvExportOptions, MarkdownOptions, ModelDocOptions, ParquetCompression, ParquetExportOptions,
    RefreshReport, TableStatus, model_doc, model_to_markdown, value_to_json,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{BASE, doc, loaded_doc};
use crate::canvas::{self, Target};
use crate::command::{Category, Command, CommandMeta};
use crate::ctx::Ctx;
use crate::error::OpError;
use crate::files::{OutDirTarget, check_out_dir_target, check_output};
use crate::resolve;
use crate::workspace::Workspace;

/// Largest inline model documentation (bytes); pass `path` beyond.
pub const MAX_INLINE_DOC_BYTES: usize = 16 * 1024 * 1024;

/// The output folder of a project write, after the path policy: a folder
/// (created later if missing) that must be empty unless `overwrite`.
pub(crate) fn check_out_dir(
    ws: &Workspace,
    out_dir: &Path,
    overwrite: bool,
) -> Result<OutDirTarget, OpError> {
    check_out_dir_target(ws.policy(), out_dir, overwrite)
}

/// Table export format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum TableFormat {
    Csv,
    Parquet,
}

/// Parquet compression.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum CompressionParam {
    #[default]
    Zstd,
    Snappy,
    None,
}

/// `export.table`.
#[derive(Debug)]
pub struct ExportTable;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExportTableParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// Table name (case-insensitive).
    pub table: String,
    pub format: TableFormat,
    /// The output file.
    pub path: PathBuf,
    /// CSV: values formatted with each column's format string (as Power BI
    /// shows them) instead of raw values.
    #[serde(default)]
    pub formatted: bool,
    /// CSV: prefix text cells starting with `=`, `+`, `-`, `@`, TAB or CR
    /// with `'` (spreadsheet formula-injection guard).
    #[serde(default)]
    pub excel_safe: bool,
    /// CSV: start with a UTF-8 BOM.
    #[serde(default)]
    pub bom: bool,
    /// CSV: field delimiter (default `,`).
    #[serde(default)]
    pub delimiter: Option<char>,
    /// Parquet: compression (default `zstd`).
    #[serde(default)]
    pub compression: CompressionParam,
    /// Replace an existing file.
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExportTableOut {
    /// Table name (model spelling).
    pub table: String,
    pub format: TableFormat,
    pub path: String,
    /// Data rows (without a CSV header).
    pub rows: usize,
    pub columns: usize,
    /// File size.
    pub bytes: u64,
}

impl Command for ExportTable {
    type Params = ExportTableParams;
    type Output = ExportTableOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "export.table",
            title: "Export a table",
            summary: "Writes one table's data as CSV or Parquet (with model metadata); loads the data on first use.",
            category: Category::Export,
            long_running: true,
            writes_files: true,
            examples: &[
                (
                    "CSV for Excel",
                    r#"{"docId": "d1", "table": "Orders", "format": "csv", "path": "target/tmp/orders.csv", "formatted": true, "excelSafe": true, "bom": true}"#,
                ),
                (
                    "Parquet",
                    r#"{"docId": "d1", "table": "Returns", "format": "parquet", "path": "target/tmp/returns.parquet", "overwrite": true}"#,
                ),
            ],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let target = check_output(ws.policy(), &p.path, p.overwrite)?;
        let entry = loaded_doc(ws, &p.doc_id, ctx).await?;
        resolve::require_model(&entry)?;
        let session = entry.session().clone();
        let table = resolve::table_name(&session.model(), &p.table)?;
        if let Some(TableStatus::Error { message, .. }) =
            session.table_status(&table).map(|t| t.status)
        {
            return Err(OpError::query(format!(
                "table '{table}' failed to load, nothing was written: {message}"
            )));
        }
        let format = p.format;
        let path = target.path().to_string_lossy().into_owned();
        let t = table.clone();
        let (summary, bytes) = tokio::task::spawn_blocking(move || {
            target.write_atomic(p.overwrite, |w| match format {
                TableFormat::Csv => {
                    let options = CsvExportOptions {
                        delimiter: p.delimiter.unwrap_or(','),
                        formatted: p.formatted,
                        bom: p.bom,
                        escape_formulas: p.excel_safe,
                        ..CsvExportOptions::default()
                    };
                    Ok(session.export_csv(&t, w, &options)?)
                }
                TableFormat::Parquet => {
                    let options = ParquetExportOptions {
                        compression: match p.compression {
                            CompressionParam::Zstd => ParquetCompression::Zstd,
                            CompressionParam::Snappy => ParquetCompression::Snappy,
                            CompressionParam::None => ParquetCompression::None,
                        },
                    };
                    Ok(session.export_parquet(&t, w, &options)?)
                }
            })
        })
        .await??;
        Ok(ExportTableOut {
            table,
            format,
            path,
            rows: summary.rows,
            columns: summary.columns,
            bytes,
        })
    }
}

// ---------------------------------------------------------------------------

/// What `export.visualData` exports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum VisualDataMode {
    /// The data as the visual shows it (its fields, grouped and
    /// aggregated).
    #[default]
    Summarized,
    /// The rows behind it: the visual's columns plus the columns of its
    /// table.
    Underlying,
}

/// `export.visualData`.
#[derive(Debug)]
pub struct ExportVisualData;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExportVisualDataParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report.
    #[serde(default)]
    pub report: Option<String>,
    /// Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page.
    #[serde(default)]
    pub page: Option<String>,
    /// The visual's name.
    pub visual: String,
    #[serde(default)]
    pub mode: VisualDataMode,
    /// The CSV file to write; absent: the CSV is returned inline.
    #[serde(default)]
    pub path: Option<PathBuf>,
    /// Values formatted as the visual shows them instead of raw values.
    #[serde(default)]
    pub formatted: bool,
    /// Prefix text cells starting with `=`, `+`, `-`, `@`, TAB or CR with
    /// `'` (spreadsheet formula-injection guard).
    #[serde(default)]
    pub excel_safe: bool,
    /// Replace an existing file.
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExportVisualDataOut {
    pub mode: VisualDataMode,
    /// Column headers.
    pub columns: Vec<String>,
    /// Data rows (without the header).
    pub rows: usize,
    /// The rows were cut at the row limit (30 000).
    pub truncated: bool,
    /// Filters not applied, columns left out.
    pub warnings: Vec<String>,
    /// The written file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The CSV, when no `path` was given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub csv: Option<String>,
}

impl Command for ExportVisualData {
    type Params = ExportVisualDataParams;
    type Output = ExportVisualDataOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "export.visualData",
            title: "Export a visual's data",
            summary: "Exports a visual's summarized data or its underlying rows as CSV, with the page's filters, slicers and selections applied.",
            category: Category::Export,
            long_running: true,
            writes_files: true,
            examples: &[
                (
                    "Summarized data, inline",
                    r#"{"docId": "d1", "visual": "9a5c3f0e1b"}"#,
                ),
                (
                    "Underlying rows to a file",
                    r#"{"docId": "d1", "visual": "9a5c3f0e1b", "mode": "underlying", "path": "target/tmp/rows.csv", "excelSafe": true}"#,
                ),
            ],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let target = p
            .path
            .as_deref()
            .map(|path| check_output(ws.policy(), path, p.overwrite))
            .transpose()?;
        let entry = loaded_doc(ws, &p.doc_id, ctx).await?;
        resolve::require_model(&entry)?;
        let target_page = Target::resolve(entry, p.report.as_deref(), p.page.as_deref())?;
        let underlying = p.mode == VisualDataMode::Underlying;
        let table = canvas::visual_data(
            &target_page,
            &p.visual,
            underlying,
            ctx.cancel_token().clone(),
        )
        .await?;
        let csv = visual_csv(&table, p.formatted, p.excel_safe);
        let mut out = ExportVisualDataOut {
            mode: p.mode,
            columns: table.headers,
            rows: table.rows.len(),
            truncated: table.truncated,
            warnings: table.warnings,
            path: None,
            csv: None,
        };
        match target {
            Some(target) => {
                let shown = target.path().to_string_lossy().into_owned();
                let overwrite = p.overwrite;
                tokio::task::spawn_blocking(move || target.write_bytes(overwrite, csv.as_bytes()))
                    .await??;
                out.path = Some(shown);
            }
            None => out.csv = Some(csv),
        }
        Ok(out)
    }
}

/// `table` as RFC 4180 CSV (CRLF line ends).
fn visual_csv(table: &VisualTable, formatted: bool, excel_safe: bool) -> String {
    let field = |text: &str, is_text: bool| {
        let mut text = text.to_owned();
        if excel_safe && is_text && text.starts_with(['=', '+', '-', '@', '\t', '\r']) {
            text.insert(0, '\'');
        }
        if text.contains([',', '"', '\n', '\r']) {
            format!("\"{}\"", text.replace('"', "\"\""))
        } else {
            text
        }
    };
    let mut out = String::new();
    let header: Vec<String> = table.headers.iter().map(|h| field(h, true)).collect();
    out.push_str(&header.join(","));
    out.push_str("\r\n");
    for row in &table.rows {
        let cells: Vec<String> = row
            .iter()
            .map(|c| {
                let json = value_to_json(&c.raw);
                let text = if formatted {
                    c.formatted.clone()
                } else {
                    match &json {
                        Value::Null => String::new(),
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    }
                };
                field(&text, json.is_string())
            })
            .collect();
        out.push_str(&cells.join(","));
        out.push_str("\r\n");
    }
    out
}

/// `export.model`.
#[derive(Debug)]
pub struct ExportModel;

/// Model documentation format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum ModelFormat {
    /// The model doc JSON (`schemaVersion` 1).
    Json,
    /// A Markdown data dictionary.
    #[serde(alias = "md")]
    Markdown,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExportModelParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    pub format: ModelFormat,
    /// Write to this file; without it the documentation is returned inline.
    #[serde(default)]
    pub path: Option<PathBuf>,
    /// Include DAX and M (default `true`).
    #[serde(default)]
    pub include_expressions: Option<bool>,
    /// Include hidden objects (default `true`).
    #[serde(default)]
    pub include_hidden: Option<bool>,
    /// Markdown title (default: the file or project name).
    #[serde(default)]
    pub title: Option<String>,
    /// Replace an existing file.
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExportModelOut {
    pub format: ModelFormat,
    /// The written file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Size of the documentation.
    pub bytes: usize,
    /// The model doc (inline JSON; shape in docs/CLI.md, `export --model`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub json: Option<Value>,
    /// The data dictionary (inline Markdown).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markdown: Option<String>,
}

/// The file or project name, else the model name.
fn default_title(path: &Path, model: &Model) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| {
            !s.is_empty()
                && !s.starts_with('.')
                && !["model", "definition", "datamodelschema"]
                    .iter()
                    .any(|generic| s.eq_ignore_ascii_case(generic))
        })
        .map_or_else(|| model.name.clone(), str::to_owned)
}

impl Command for ExportModel {
    type Params = ExportModelParams;
    type Output = ExportModelOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "export.model",
            title: "Document the model",
            summary: "The model documentation as JSON (model doc) or a Markdown data dictionary, inline or to a file; no data needed.",
            category: Category::Export,
            writes_files: true,
            examples: &[
                (
                    "Inline Markdown",
                    r#"{"docId": "d1", "format": "markdown"}"#,
                ),
                (
                    "JSON to a file, no DAX/M",
                    r#"{"docId": "d1", "format": "json", "path": "target/tmp/model.json", "includeExpressions": false, "overwrite": true}"#,
                ),
            ],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, _ctx: &Ctx) -> Result<Self::Output, OpError> {
        let target = p
            .path
            .as_deref()
            .map(|path| check_output(ws.policy(), path, p.overwrite))
            .transpose()?;
        let entry = doc(ws, &p.doc_id)?;
        resolve::require_model(&entry)?;
        let model = entry.session().base_model();
        let include_expressions = p.include_expressions.unwrap_or(true);
        let include_hidden = p.include_hidden.unwrap_or(true);
        let (text, json, markdown) = match p.format {
            ModelFormat::Json => {
                let doc = model_doc(
                    &model,
                    &ModelDocOptions {
                        include_expressions,
                        include_hidden,
                    },
                );
                let value = serde_json::to_value(&doc).map_err(|e| {
                    OpError::internal(format!("cannot serialize the model doc: {e}"))
                })?;
                let mut text = serde_json::to_string_pretty(&value).map_err(|e| {
                    OpError::internal(format!("cannot serialize the model doc: {e}"))
                })?;
                text.push('\n');
                (text, Some(value), None)
            }
            ModelFormat::Markdown => {
                let title = p
                    .title
                    .clone()
                    .unwrap_or_else(|| default_title(&entry.path(), &model));
                let text = model_to_markdown(
                    &model,
                    &MarkdownOptions {
                        include_expressions,
                        include_hidden,
                        title: Some(title),
                    },
                );
                (text.clone(), None, Some(text))
            }
        };
        let bytes = text.len();
        match target {
            Some(target) => {
                let overwrite = p.overwrite;
                let shown = target.path().to_string_lossy().into_owned();
                tokio::task::spawn_blocking(move || target.write_bytes(overwrite, text.as_bytes()))
                    .await??;
                Ok(ExportModelOut {
                    format: p.format,
                    path: Some(shown),
                    bytes,
                    json: None,
                    markdown: None,
                })
            }
            None if bytes > MAX_INLINE_DOC_BYTES => Err(OpError::invalid_params(format!(
                "the documentation is {bytes} bytes; pass path to write it to a file"
            ))),
            None => Ok(ExportModelOut {
                format: p.format,
                path: None,
                bytes,
                json,
                markdown,
            }),
        }
    }
}

// ---------------------------------------------------------------------------

/// `convert.pbip`.
#[derive(Debug)]
pub struct ConvertPbip;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConvertPbipParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// Output folder (created if missing; must be empty unless
    /// `overwrite`).
    pub out_dir: PathBuf,
    /// Write into a non-empty folder (files with the same paths are
    /// replaced).
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConvertPbipOut {
    pub out_dir: String,
    /// Files written, relative to `outDir`.
    pub files: Vec<String>,
    pub bytes: u64,
}

impl Command for ConvertPbip {
    type Params = ConvertPbipParams;
    type Output = ConvertPbipOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "convert.pbip",
            title: "Save as PBIP",
            summary: "Writes the document, unsaved edits included, as a PBIP project (TMDL + PBIR) into a folder; the open document keeps its source (doc.saveAs moves it).",
            category: Category::Convert,
            long_running: true,
            writes_files: true,
            examples: &[(
                "To a new folder",
                r#"{"docId": "d1", "outDir": "target/tmp/project"}"#,
            )],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, _ctx: &Ctx) -> Result<Self::Output, OpError> {
        let out_dir = check_out_dir(ws, &p.out_dir, p.overwrite)?;
        let shown = out_dir.path().to_string_lossy().into_owned();
        let entry = doc(ws, &p.doc_id)?;
        let opened = entry.session().edited_opened()?;
        let dir = out_dir;
        let (files, bytes) = tokio::task::spawn_blocking(move || {
            let files = pbip_files(&opened)?;
            let mut written = Vec::with_capacity(files.len());
            let mut bytes = 0u64;
            for (rel, data) in files {
                let rel_path = Path::new(&rel);
                if rel.is_empty()
                    || !rel_path
                        .components()
                        .all(|c| matches!(c, Component::Normal(_)))
                {
                    return Err(OpError::unsupported(format!(
                        "refusing to write unsafe path {rel:?}"
                    )));
                }
                dir.child(rel_path).write_bytes(p.overwrite, &data)?;
                bytes += data.len() as u64;
                written.push(rel);
            }
            Ok::<_, OpError>((written, bytes))
        })
        .await??;
        Ok(ConvertPbipOut {
            out_dir: shown,
            files,
            bytes,
        })
    }
}

// ---------------------------------------------------------------------------

/// `convert.pbit`.
#[derive(Debug)]
pub struct ConvertPbit;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConvertPbitParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// Output `.pbit` file.
    pub out_path: PathBuf,
    /// The report to include (a PBIT holds one; exact name, default the
    /// first).
    #[serde(default)]
    pub report: Option<String>,
    /// Replace an existing file.
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConvertPbitOut {
    pub out_path: String,
    /// The report written.
    pub report: String,
    /// Reports left out (a PBIT holds one).
    pub omitted_reports: Vec<String>,
    pub bytes: u64,
}

impl Command for ConvertPbit {
    type Params = ConvertPbitParams;
    type Output = ConvertPbitOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "convert.pbit",
            title: "Export a PBIT template",
            summary: "Writes a PBIT template (model schema and one report, no data), unsaved edits included.",
            category: Category::Convert,
            long_running: true,
            writes_files: true,
            examples: &[(
                "One report",
                r#"{"docId": "d1", "outPath": "target/tmp/stores.pbit", "report": "Acme Outfitters - Stores", "overwrite": true}"#,
            )],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, _ctx: &Ctx) -> Result<Self::Output, OpError> {
        let out = check_output(ws.policy(), &p.out_path, p.overwrite)?;
        let entry = doc(ws, &p.doc_id)?;
        let mut opened = entry.session().edited_opened()?;
        let (names, index) = front_report(&mut opened, p.report.as_deref())?;
        let overwrite = p.overwrite;
        let shown = out.path().to_string_lossy().into_owned();
        let bytes = tokio::task::spawn_blocking(move || {
            let bytes = pbit_bytes(&opened)?;
            out.write_bytes(overwrite, &bytes)?;
            Ok::<_, OpError>(bytes.len() as u64)
        })
        .await??;
        let report = names.get(index).cloned().unwrap_or_default();
        Ok(ConvertPbitOut {
            out_path: shown,
            omitted_reports: names.into_iter().filter(|n| *n != report).collect(),
            report,
            bytes,
        })
    }
}

/// Moves the report named `name` (default the first) to the front, since a
/// single-file package holds one report; returns all report names and the
/// chosen index.
fn front_report(
    opened: &mut OpenedDocument,
    name: Option<&str>,
) -> Result<(Vec<String>, usize), OpError> {
    let names: Vec<String> = opened
        .document
        .reports
        .iter()
        .map(|r| r.name.clone())
        .collect();
    if names.is_empty() {
        return Err(OpError::no_document("the document has no report to export"));
    }
    if opened.document.reports.len() != opened.report_sources.len() {
        return Err(OpError::internal(
            "reports and report sources are not aligned",
        ));
    }
    let index = match name {
        Some(name) => names
            .iter()
            .position(|r| names_eq(r, name))
            .ok_or_else(|| {
                OpError::not_found(format!("no report named '{name}'"))
                    .with_data(serde_json::json!({ "reports": names }))
            })?,
        None => 0,
    };
    if index > 0 {
        let report = opened.document.reports.remove(index);
        opened.document.reports.insert(0, report);
        let source = opened.report_sources.remove(index);
        opened.report_sources.insert(0, source);
    }
    Ok((names, index))
}

/// Why a PBIX with data cannot be written: the tables whose data is not
/// loaded, with the first refresh failure among them.
fn unloaded_message(unloaded: &[&String], refreshed: Option<&RefreshReport>) -> String {
    let names = unloaded
        .iter()
        .map(|n| format!("'{n}'"))
        .collect::<Vec<_>>()
        .join(", ");
    let failure = unloaded.iter().find_map(|name| {
        match refreshed.and_then(|r| r.table(name)).map(|t| &t.status) {
            Some(TableStatus::Error { message, hint, .. }) => Some(match hint {
                Some(hint) => format!(" ('{name}': {message}; {hint})"),
                None => format!(" ('{name}': {message})"),
            }),
            _ => None,
        }
    });
    let what = if unloaded.len() == 1 {
        "table"
    } else {
        "tables"
    };
    format!(
        "the data of {what} {names} is not loaded{}; load it with data.refresh before writing a PBIX with data",
        failure.unwrap_or_default()
    )
}

/// `convert.pbix`.
#[derive(Debug)]
pub struct ConvertPbix;

/// How `convert.pbix` gets its model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum PbixModeParam {
    /// Repack an opened PBIX: the report as it is now, the original
    /// `DataModel` (or live connection) and other parts. Model edits are
    /// written into the `DataModel`; new or changed tables and columns take
    /// the data loaded in the session (loaded first when it is not).
    #[default]
    Repack,
    /// A thin report live-connected to a semantic model (`connection` and
    /// `model`); no model or data in the file.
    Thin,
    /// A PBIX with the semantic model and its loaded data, built from
    /// scratch (any document with a local model: PBIP, PBIT, PBIX, …). The
    /// data is loaded (refreshed) first when it is not.
    Full,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConvertPbixParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// Output `.pbix` file.
    pub out_path: PathBuf,
    /// `repack` (default; the document must be a PBIX), `full` or `thin`.
    #[serde(default)]
    pub mode: PbixModeParam,
    /// Thin mode: the server, as Power BI Desktop's Analysis Services
    /// connector takes it: a workspace connection (`powerbi://…`), an
    /// `asazure://` server or a server name (`host:port`).
    #[serde(default)]
    pub connection: Option<String>,
    /// Thin mode: the semantic model's name.
    #[serde(default)]
    pub model: Option<String>,
    /// The report to include (a PBIX holds one; exact name, default the
    /// first).
    #[serde(default)]
    pub report: Option<String>,
    /// Replace an existing file.
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConvertPbixOut {
    pub out_path: String,
    pub mode: PbixModeParam,
    /// The report written.
    pub report: String,
    /// Reports left out (a PBIX holds one).
    pub omitted_reports: Vec<String>,
    /// Tables whose loaded data was encoded into the `DataModel` (`full`:
    /// every table; `repack`: tables new or changed since opening, and those
    /// whose calculated values an edit changed).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub data_tables: Vec<String>,
    pub bytes: u64,
}

impl Command for ConvertPbix {
    type Params = ConvertPbixParams;
    type Output = ConvertPbixOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "convert.pbix",
            title: "Export a PBIX",
            summary: "Writes a PBIX: an opened PBIX repacked with its edits, a PBIX built from scratch with the model and its loaded data (mode full), or a thin report live-connected to a model.",
            category: Category::Convert,
            long_running: true,
            writes_files: true,
            examples: &[
                (
                    "Repack a PBIX after report edits",
                    r#"{"docId": "d1", "outPath": "target/tmp/edited.pbix", "overwrite": true}"#,
                ),
                (
                    "A PBIX with data from a PBIP",
                    r#"{"docId": "d1", "outPath": "target/tmp/acme.pbix", "mode": "full", "overwrite": true}"#,
                ),
                (
                    "Thin report",
                    r#"{"docId": "d1", "outPath": "target/tmp/thin.pbix", "mode": "thin", "connection": "powerbi://api.powerbi.com/v1.0/myorg/Acme Analytics", "model": "Acme Outfitters", "overwrite": true}"#,
                ),
            ],
            since: super::SINCE_0_8_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let mode = match (p.mode, p.connection, p.model) {
            (PbixModeParam::Repack, None, None) => PbixMode::Repack,
            (PbixModeParam::Full, None, None) => PbixMode::Full,
            (PbixModeParam::Repack | PbixModeParam::Full, ..) => {
                return Err(OpError::invalid_params(
                    "`connection` and `model` apply only to mode `thin`",
                ));
            }
            (PbixModeParam::Thin, Some(connection), Some(model)) => {
                PbixMode::Thin { connection, model }
            }
            (PbixModeParam::Thin, ..) => {
                return Err(OpError::invalid_params(
                    "mode `thin` needs `connection` (a powerbi:// workspace, an asazure:// server or a server name) and `model` (the semantic model name)",
                ));
            }
        };
        let out = check_output(ws.policy(), &p.out_path, p.overwrite)?;
        let entry = doc(ws, &p.doc_id)?;
        let mut opened = entry.session().edited_opened()?;
        let (names, index) = front_report(&mut opened, p.report.as_deref())?;
        if mode == PbixMode::Full && opened.document.model.is_none() {
            return Err(OpError::unsupported(
                "mode `full` needs a document with a local semantic model (a live-connected report has none; write it with mode `repack` or `thin`)",
            ));
        }
        let (opened, mode, needed) = tokio::task::spawn_blocking(move || {
            let needed = pbix_tables_needing_data(&opened, &mode)?;
            Ok::<_, OpError>((opened, mode, needed))
        })
        .await??;
        let mut batches = Vec::with_capacity(needed.len());
        if !needed.is_empty() {
            let refreshed = entry.ensure_loaded(ctx).await?;
            let session = entry.session();
            if session.view_as().is_some() {
                return Err(OpError::unsupported(
                    "\"View as\" is active: a PBIX holds every row, so stop it first (security.viewAs with no roles)",
                ));
            }
            let tables = session.tables();
            let unloaded: Vec<&String> = needed
                .iter()
                .filter(|name| {
                    !tables
                        .iter()
                        .find(|t| names_eq(&t.name, name))
                        .is_some_and(|t| t.loaded)
                })
                .collect();
            if !unloaded.is_empty() {
                return Err(OpError::unsupported(unloaded_message(
                    &unloaded,
                    refreshed.as_ref(),
                )));
            }
            for name in &needed {
                batches.push((name.clone(), session.table_batch(name)?));
            }
        }
        let overwrite = p.overwrite;
        let shown = out.path().to_string_lossy().into_owned();
        let (bytes, data_tables) = tokio::task::spawn_blocking(move || {
            let table = |name: &str| -> Result<TableValues, CoreError> {
                let (name, batch) = batches
                    .iter()
                    .find(|(n, _)| n == name)
                    .or_else(|| batches.iter().find(|(n, _)| names_eq(n, name)))
                    .ok_or_else(|| CoreError::Save(format!("no loaded data for table '{name}'")))?;
                TableValues::from_batch(name.clone(), batch)
                    .map_err(|e| CoreError::Save(format!("table '{name}': {e}")))
            };
            let data = ModelData {
                table: &table,
                now: None,
            };
            let data = (!needed.is_empty()).then_some(&data);
            let written = pbix_output_with_data(&opened, &mode, data)?;
            out.write_bytes(overwrite, &written.bytes)?;
            Ok::<_, OpError>((written.bytes.len() as u64, written.data_tables))
        })
        .await??;
        let report = names.get(index).cloned().unwrap_or_default();
        Ok(ConvertPbixOut {
            out_path: shown,
            mode: p.mode,
            omitted_reports: names.into_iter().filter(|n| *n != report).collect(),
            report,
            data_tables,
            bytes,
        })
    }
}
