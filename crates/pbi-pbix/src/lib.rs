// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! Writes Power BI single-file packages: PBIT templates (model schema + report, no data), thin
//! PBIX reports (report only, live-connected to a published or Analysis Services semantic model)
//! and PBIX files around a caller-supplied `DataModel` (passed through unchanged).
//!
//! The layout follows the packaging rules Power BI Desktop applies when it opens a file:
//!
//! - every part is Deflate-compressed except `DataModel` (stored); text parts are UTF-16LE
//!   without BOM, except `Connections` and the PBIR documents under `Report/definition/`, which
//!   are UTF-8 without BOM;
//! - part names are percent-encoded part URIs (`My Logo.png` is stored as `My%20Logo.png`);
//! - `[Content_Types].xml` is generated the way System.IO.Packaging writes it (UTF-8 with BOM,
//!   one empty `Default` per extension, then an `Override` per extension-less part or part with a
//!   content type of its own);
//! - `Version` is the lowest value that covers the features written (`1.28` for a legacy layout,
//!   `1.29` with a live connection, `1.32` once PBIR is present), raised to the source's value;
//! - `Settings`, `Metadata` and `DiagramLayout` get Desktop-accepted defaults when the source
//!   has none (or has one Desktop would refuse);
//! - `SecurityBindings` is never written (optional, and only Desktop can produce a valid one).
//!
//! Every package is checked with [`check_package`] before it is returned.

mod check;
mod content_types;
mod names;
mod package;

use std::collections::HashSet;

pub use check::check_package;
pub use names::{check_relative_path, decode_part_name, encode_part_name, stable_guid};
pub use package::{Package, Part, ReadLimits};

/// Errors of the package writer.
#[derive(Debug, thiserror::Error)]
pub enum PbixError {
    /// The input cannot be written as a package.
    #[error("{0}")]
    Unsupported(String),
    /// A report document or carried part has an unusable path or encoding.
    #[error("package part `{path}`: {message}")]
    Document { path: String, message: String },
    /// The assembled package breaks a loader rule (see [`check_package`]).
    #[error("the package would not open in Power BI Desktop: {}", .0.join("; "))]
    Invalid(Vec<String>),
    /// The ZIP layer failed (writing, or reading a package back).
    #[error("package archive: {0}")]
    Archive(String),
}

/// How a thin report reaches its semantic model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteModel {
    /// The server: a workspace connection (`powerbi://api.powerbi.com/v1.0/myorg/<Workspace>`),
    /// an Azure Analysis Services server (`asazure://…`) or a server name (`host:port`).
    pub connection: String,
    /// Semantic model (database) name or id.
    pub model: String,
}

/// Part names (package paths without the leading `/`).
pub mod part {
    pub const VERSION: &str = "Version";
    pub const VERSION_TXT: &str = "Version.txt";
    pub const CONTENT_TYPES: &str = "[Content_Types].xml";
    pub const DATA_MODEL: &str = "DataModel";
    pub const DATA_MODEL_SCHEMA: &str = "DataModelSchema";
    pub const DIAGRAM_LAYOUT: &str = "DiagramLayout";
    pub const SETTINGS: &str = "Settings";
    pub const METADATA: &str = "Metadata";
    pub const CONNECTIONS: &str = "Connections";
    pub const SECURITY_BINDINGS: &str = "SecurityBindings";
    pub const CUSTOM_PROPERTIES: &str = "docProps/custom.xml";
    pub const LEGACY_LAYOUT: &str = "Report/Layout";
    pub const REPORT_PREFIX: &str = "Report/";
    pub const PBIR_PREFIX: &str = "Report/definition/";
    pub const STATIC_RESOURCES_PREFIX: &str = "Report/StaticResources/";
    pub const CUSTOM_VISUALS_PREFIX: &str = "Report/CustomVisuals/";
    pub const RELATIONSHIPS_PREFIX: &str = "_rels/";
}

/// Content type of the JSON parts Desktop tags explicitly.
const JSON_CONTENT_TYPE: &str = "application/json";
/// Content type of `docProps/custom.xml` in Desktop-saved files.
const CUSTOM_PROPERTIES_CONTENT_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.custom-properties+xml";

/// `Version` minors (`1.<n>`) for the features this writer can emit.
const BASELINE_MINOR: u32 = 28;
const EXTERNAL_DATASET_MINOR: u32 = 29;
const PBIR_MINOR: u32 = 32;
const VERIFIED_ANSWERS_MINOR: u32 = 34;
const COPILOT_MINOR: u32 = 36;

/// The Mashup package version written in `Settings` (see [`SETTINGS_JSON`]).
pub const MASHUP_PACKAGE_VERSION: &str = "2.130.0.0";
/// `Settings`: inner version 4 (the latest Desktop reads); defaults omitted, as Desktop's
/// serializer does. The two query flags are Desktop's defaults for a new file.
///
/// `QueriesSettings.Version` is **required**: Desktop validates it as the Power Query (Mashup)
/// package version when it opens the file, and a missing value makes it reject the whole file as
/// "damaged or created by an unrecognized version". It must parse, be at least `1.0.3207.0` and
/// not be newer (by major.minor) than the opening Desktop's engine, so the writer uses
/// [`MASHUP_PACKAGE_VERSION`], older than any Desktop that reads PBIR in a PBIX.
pub const SETTINGS_JSON: &str = r#"{"Version":4,"ReportSettings":{},"QueriesSettings":{"TypeDetectionEnabled":true,"RelationshipImportEnabled":true,"Version":"2.130.0.0"}}"#;
/// `Metadata`: inner version 5, no auto-created relationships.
pub const METADATA_JSON: &str = r#"{"Version":5,"AutoCreatedRelationships":[]}"#;
/// `DiagramLayout`: one empty model diagram (Desktop lays the tables out itself).
pub const DIAGRAM_LAYOUT_JSON: &str = r#"{"version":"1.1.0","diagrams":[{"ordinal":0,"scrollPosition":{"x":0,"y":0},"nodes":[],"name":"All tables","zoomValue":100,"pinKeyFieldsToTop":false,"showExtraHeaderInfo":false,"hideKeyFieldsWhenCollapsed":false,"tablesLocked":false}],"selectedDiagram":"All tables","defaultDiagram":"All tables"}"#;

/// The report of a package being built, already serialized. Paths are part paths relative to
/// the report root (`definition/…`, `StaticResources/…`, `CustomVisuals/…`), not percent-encoded,
/// as they sit in a PBIP `<Name>.Report/` folder.
#[derive(Debug, Clone, Copy)]
pub enum ReportParts<'a> {
    /// PBIR documents (UTF-8 without BOM) plus resources.
    Pbir(&'a [(String, Vec<u8>)]),
    /// A legacy report: the layout JSON (written as the UTF-16LE `Report/Layout`) and the raw
    /// files under `StaticResources/` and `CustomVisuals/`.
    Legacy {
        layout: &'a str,
        resources: &'a [(String, Vec<u8>)],
    },
}

/// Optional parts carried over from the file being converted.
#[derive(Debug, Clone, Copy, Default)]
pub struct Extras<'a> {
    /// `DiagramLayout` JSON; an empty model diagram when `None` (thin packages: no part).
    pub diagram_layout: Option<&'a str>,
    /// `Settings` JSON of the source; used when it passes the loader rules, else the default.
    pub settings: Option<&'a str>,
    /// `Metadata` JSON of the source; used when it passes the loader rules, else the default.
    pub metadata: Option<&'a str>,
    /// `Version` of the source: the written `Version` is raised to it when it is accepted.
    pub version: Option<&'a str>,
    /// Other parts, as `(part path, bytes as stored in a package)`. Paths are not
    /// percent-encoded. Parts the writer generates, `SecurityBindings` and `_rels/` are refused.
    /// `Copilot/` and `VerifiedAnswers/` parts raise `Version` to 1.36 and 1.34.
    pub carried: &'a [(String, Vec<u8>)],
}

/// Builds a PBIT: `DataModelSchema` (TMSL text, written as UTF-16LE with CRLF line ends and no
/// trailing newline), the report, `Version` and the other parts Desktop requires.
///
/// # Errors
/// [`PbixError::Unsupported`] when the schema is not a JSON object, [`PbixError::Document`] for an
/// unusable report document or carried part, [`PbixError::Invalid`] when the result breaks a
/// loader rule.
pub fn write_pbit(
    schema: &str,
    report: ReportParts<'_>,
    extras: &Extras<'_>,
) -> Result<Package, PbixError> {
    let schema = data_model_schema(schema)?;
    let (report, pbir) = package_report(report)?;
    let (carried, minor) = carried_parts(extras.carried, false)?;
    let mut parts = vec![
        text_part(part::DATA_MODEL_SCHEMA, &schema),
        text_part(
            part::DIAGRAM_LAYOUT,
            diagram_layout(extras)?.unwrap_or(DIAGRAM_LAYOUT_JSON),
        ),
        text_part(part::SETTINGS, settings(extras)),
        text_part(part::METADATA, metadata(extras)),
    ];
    parts.extend(report);
    parts.extend(carried);
    finish(version(false, pbir).max(minor), extras, parts)
}

/// Builds a PBIX with data: `data_model` is the `DataModel` part (an XPress9-framed ABF backup),
/// stored uncompressed as Desktop writes it and never inspected, plus the report, the carried
/// parts (e.g. `Connections`, `DiagramState`, `DataMashup`) and the parts Desktop requires.
///
/// # Errors
/// As [`write_pbit`]; [`PbixError::Unsupported`] for an empty `data_model`.
pub fn write_pbix(
    data_model: Vec<u8>,
    report: ReportParts<'_>,
    extras: &Extras<'_>,
) -> Result<Package, PbixError> {
    if data_model.is_empty() {
        return Err(PbixError::Unsupported("the DataModel part is empty".into()));
    }
    let (report, pbir) = package_report(report)?;
    let (carried, minor) = carried_parts(extras.carried, false)?;
    let mut parts = vec![
        Part::new(part::DATA_MODEL, data_model, true),
        text_part(
            part::DIAGRAM_LAYOUT,
            diagram_layout(extras)?.unwrap_or(DIAGRAM_LAYOUT_JSON),
        ),
        text_part(part::SETTINGS, settings(extras)),
        text_part(part::METADATA, metadata(extras)),
    ];
    parts.extend(report);
    parts.extend(carried);
    finish(version(false, pbir).max(minor), extras, parts)
}

/// Builds a thin PBIX: the report plus a live connection to a published semantic model.
///
/// # Errors
/// As [`write_live_pbix`], and [`PbixError::Unsupported`] for an unusable `remote`.
pub fn write_thin_pbix(
    report: ReportParts<'_>,
    remote: &RemoteModel,
    extras: &Extras<'_>,
) -> Result<Package, PbixError> {
    write_live_pbix(report, connections_json(remote)?.as_bytes(), extras)
}

/// [`write_thin_pbix`] with a ready `Connections` part (UTF-8 JSON, e.g. the one of a thin PBIX
/// being repacked), written unchanged.
///
/// # Errors
/// [`PbixError::Unsupported`] when `connections` is not a JSON object with a `Connections` entry;
/// otherwise as [`write_pbit`].
pub fn write_live_pbix(
    report: ReportParts<'_>,
    connections: &[u8],
    extras: &Extras<'_>,
) -> Result<Package, PbixError> {
    let json = std::str::from_utf8(connections).ok().and_then(|t| {
        serde_json::from_str::<serde_json::Value>(t.trim_start_matches('\u{feff}')).ok()
    });
    if !json.is_some_and(|v| {
        v.get("Connections")
            .is_some_and(serde_json::Value::is_array)
    }) {
        return Err(PbixError::Unsupported(
            "the `Connections` part is not UTF-8 JSON with a `Connections` list".into(),
        ));
    }
    let (report, pbir) = package_report(report)?;
    let (carried, minor) = carried_parts(extras.carried, true)?;
    let mut parts = vec![
        Part::new(part::CONNECTIONS, connections.to_vec(), false),
        text_part(part::SETTINGS, settings(extras)),
        text_part(part::METADATA, metadata(extras)),
    ];
    if let Some(layout) = diagram_layout(extras)? {
        parts.push(text_part(part::DIAGRAM_LAYOUT, layout));
    }
    parts.extend(report);
    parts.extend(carried);
    finish(version(true, pbir).max(minor), extras, parts)
}

/// The `Connections` document for a live connection to an Analysis Services model: a model
/// published in a Power BI workspace (through its XMLA endpoint), an Azure Analysis Services
/// server or a server name (connection type `analysisServicesDatabaseLive`, `Connections`
/// version 4).
///
/// The type is the one Power BI Desktop's Analysis Services connector uses for "Connect live",
/// which also takes a workspace's `powerbi://` XMLA endpoint. Desktop 2.161 opens such a file,
/// asks for credentials (including a Microsoft account) and connects; signed out, it refuses a
/// file whose connection is `pbiServiceXmlaStyleLive` as "encrypted or corrupted".
///
/// # Errors
/// [`PbixError::Unsupported`] when the connection is neither a `powerbi://` nor an `asazure://`
/// URL nor a plain server name (`host`, `host:port`, `host\instance`), the model name is empty,
/// or either contains control characters.
pub fn connections_json(remote: &RemoteModel) -> Result<String, PbixError> {
    let ws = remote.connection.trim();
    let scheme = LIVE_SCHEMES.iter().find(|scheme| {
        ws.get(..scheme.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(scheme))
    });
    let usable = match scheme {
        Some(scheme) => ws.len() > scheme.len(),
        None => {
            !ws.is_empty()
                && !ws.contains("://")
                && !ws.contains(|c: char| c.is_whitespace() || matches!(c, ';' | '=' | '"' | '\''))
        }
    };
    if !usable {
        return Err(PbixError::Unsupported(format!(
            "the connection must be a `powerbi://` workspace, an `asazure://` server or an Analysis Services server name (got `{ws}`)"
        )));
    }
    let model = remote.model.trim();
    if model.is_empty() {
        return Err(PbixError::Unsupported(
            "the semantic model name is empty".into(),
        ));
    }
    if [ws, model].iter().any(|s| s.chars().any(char::is_control)) {
        return Err(PbixError::Unsupported(
            "the connection contains control characters".into(),
        ));
    }
    let connection_string = format!(
        "Data Source={};Initial Catalog={}",
        quote_conn_value(ws),
        quote_conn_value(model)
    );
    let doc = serde_json::json!({
        "Version": 4,
        "Connections": [{
            "Name": "EntityDataSource",
            "ConnectionString": connection_string,
            "ConnectionType": "analysisServicesDatabaseLive",
        }],
    });
    Ok(doc.to_string())
}

/// URL schemes of the live-connection servers: a Power BI workspace's XMLA endpoint and Azure
/// Analysis Services.
const LIVE_SCHEMES: [&str; 2] = ["powerbi://", "asazure://"];

/// OLE DB connection-string quoting: a value containing `;`, quotes or edge whitespace is wrapped
/// in double quotes, inner double quotes doubled.
fn quote_conn_value(v: &str) -> String {
    let needs = v.contains([';', '"', '\''])
        || v.starts_with(char::is_whitespace)
        || v.ends_with(char::is_whitespace);
    if needs {
        format!("\"{}\"", v.replace('"', "\"\""))
    } else {
        v.to_string()
    }
}

/// Reads `bytes` as a package (default [`ReadLimits`]) and lists its loader-rule violations.
///
/// # Errors
/// [`PbixError::Archive`] when the bytes are not a readable ZIP within the limits.
pub fn check_bytes(bytes: &[u8]) -> Result<Vec<String>, PbixError> {
    Ok(check_package(&Package::read_bytes(bytes)?))
}

/// Fuzzing entry point: reads `data` as a package with strict limits and checks it, and runs the
/// content-types and part-name parsers on the raw bytes. Never panics.
pub fn fuzz_check(data: &[u8]) {
    if let Ok(pkg) = Package::read_bytes_with(data, &ReadLimits::strict()) {
        let _ = check_package(&pkg);
    }
    let _ = content_types::parse(data);
    let _ = content_types::strict_issues(data);
    let _ = check::utf16_text(data);
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = decode_part_name(text);
        let _ = check_relative_path(text);
        let _ = check::accepted_version(text);
    }
}

// ---------------------------------------------------------------------------
// Assembly
// ---------------------------------------------------------------------------

/// The `DiagramLayout` text: the carried-over one when it is a JSON object.
fn diagram_layout<'a>(extras: &Extras<'a>) -> Result<Option<&'a str>, PbixError> {
    match extras.diagram_layout {
        None => Ok(None),
        Some(text) => match serde_json::from_str::<serde_json::Value>(text) {
            Ok(serde_json::Value::Object(_)) => Ok(Some(text)),
            _ => Err(PbixError::Unsupported(
                "the diagram layout is not a JSON object".into(),
            )),
        },
    }
}

fn settings<'a>(extras: &Extras<'a>) -> &'a str {
    extras
        .settings
        .filter(|t| check::settings_issues(&encode_utf16le(t)).is_empty())
        .unwrap_or(SETTINGS_JSON)
}

fn metadata<'a>(extras: &Extras<'a>) -> &'a str {
    extras
        .metadata
        .filter(|t| check::metadata_issues(&encode_utf16le(t)).is_empty())
        .unwrap_or(METADATA_JSON)
}

/// TMSL as Desktop stores it in a PBIT: CRLF line endings, no trailing newline. JSON escapes
/// line breaks inside strings, so every raw line break is layout whitespace.
fn data_model_schema(text: &str) -> Result<String, PbixError> {
    match serde_json::from_str::<serde_json::Value>(text) {
        Ok(serde_json::Value::Object(_)) => {}
        _ => {
            return Err(PbixError::Unsupported(
                "the model schema is not a JSON object".into(),
            ));
        }
    }
    Ok(text
        .replace("\r\n", "\n")
        .trim_end_matches('\n')
        .replace('\n', "\r\n"))
}

/// Report parts for [`ReportParts`], and whether they are PBIR.
fn package_report(report: ReportParts<'_>) -> Result<(Vec<Part>, bool), PbixError> {
    match report {
        ReportParts::Pbir(docs) => Ok((report_parts(docs)?, true)),
        ReportParts::Legacy { layout, resources } => {
            match serde_json::from_str::<serde_json::Value>(layout) {
                Ok(serde_json::Value::Object(_)) => {}
                _ => {
                    return Err(PbixError::Document {
                        path: part::LEGACY_LAYOUT.into(),
                        message: "the legacy layout is not a JSON object".into(),
                    });
                }
            }
            let mut parts = resource_parts(resources)?;
            parts.push(text_part(part::LEGACY_LAYOUT, layout));
            Ok((parts, false))
        }
    }
}

fn bad(path: &str, message: &str) -> PbixError {
    PbixError::Document {
        path: path.to_string(),
        message: message.to_string(),
    }
}

/// Raw report files (`StaticResources/…`, `CustomVisuals/…`) as package parts.
fn resource_parts(docs: &[(String, Vec<u8>)]) -> Result<Vec<Part>, PbixError> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(docs.len());
    for (path, data) in docs {
        check_relative_path(path).map_err(|m| bad(path, &m))?;
        if !seen.insert(path.to_ascii_lowercase()) {
            return Err(bad(path, "duplicate path (package part names ignore case)"));
        }
        if !is_resource(path) {
            return Err(bad(
                path,
                "only `StaticResources/` and `CustomVisuals/` files go next to a legacy layout",
            ));
        }
        out.push(deflated(
            &encode_part_name(&format!("{}{path}", part::REPORT_PREFIX)),
            data.clone(),
        ));
    }
    Ok(out)
}

fn is_resource(path: &str) -> bool {
    path.starts_with("StaticResources/") || path.starts_with("CustomVisuals/")
}

/// Validates report documents and turns them into package parts: resources first, then
/// `definition/` in Desktop's order (version, report, pages, bookmarks).
fn report_parts(docs: &[(String, Vec<u8>)]) -> Result<Vec<Part>, PbixError> {
    let mut resources = Vec::new();
    let mut definition = Vec::new();
    let mut seen = HashSet::new();
    for (path, data) in docs {
        check_relative_path(path).map_err(|m| bad(path, &m))?;
        if !seen.insert(path.to_ascii_lowercase()) {
            return Err(bad(path, "duplicate path (package part names ignore case)"));
        }
        if path.starts_with("definition/") {
            if data.starts_with(&[0xEF, 0xBB, 0xBF]) {
                return Err(bad(path, "PBIR documents must be UTF-8 without BOM"));
            }
            definition.push((path, data));
        } else if is_resource(path) {
            resources.push((path, data));
        } else {
            return Err(bad(
                path,
                "only `definition/`, `StaticResources/` and `CustomVisuals/` documents belong in a package",
            ));
        }
    }
    if definition.is_empty() {
        return Err(PbixError::Unsupported(
            "the report has no PBIR `definition/` documents".into(),
        ));
    }
    definition.sort_by_key(|(p, _)| definition_rank(p));
    Ok(resources
        .into_iter()
        .chain(definition)
        .map(|(path, data)| {
            deflated(
                &encode_part_name(&format!("{}{path}", part::REPORT_PREFIX)),
                data.clone(),
            )
        })
        .collect())
}

/// Stable sort key: Desktop writes `version.json`, `report.json`, `reportExtensions.json`,
/// `pages/pages.json`, then each page followed by its visuals, then bookmarks.
fn definition_rank(path: &str) -> u8 {
    match path {
        "definition/version.json" => 0,
        "definition/report.json" => 1,
        "definition/reportExtensions.json" => 2,
        "definition/pages/pages.json" => 3,
        p if p.starts_with("definition/pages/") => 4,
        p if p.starts_with("definition/bookmarks/") => 5,
        _ => 6,
    }
}

/// Parts the writers generate themselves (case-insensitive), so a carried copy would clash.
const GENERATED: [&str; 9] = [
    part::VERSION,
    part::VERSION_TXT,
    part::CONTENT_TYPES,
    part::DATA_MODEL,
    part::DATA_MODEL_SCHEMA,
    part::DIAGRAM_LAYOUT,
    part::SETTINGS,
    part::METADATA,
    part::LEGACY_LAYOUT,
];
const GENERATED_PREFIXES: [&str; 3] = [
    part::PBIR_PREFIX,
    part::STATIC_RESOURCES_PREFIX,
    part::CUSTOM_VISUALS_PREFIX,
];

/// Carried parts as package parts, and the `Version` minor they need (0: none).
fn carried_parts(files: &[(String, Vec<u8>)], live: bool) -> Result<(Vec<Part>, u32), PbixError> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(files.len());
    let mut minor = 0;
    let starts_with = |path: &str, prefix: &str| {
        path.get(..prefix.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
    };
    for (path, data) in files {
        check_relative_path(path).map_err(|m| bad(path, &m))?;
        if !seen.insert(path.to_ascii_lowercase()) {
            return Err(bad(path, "duplicate path (package part names ignore case)"));
        }
        if GENERATED.iter().any(|g| g.eq_ignore_ascii_case(path))
            || GENERATED_PREFIXES.iter().any(|p| starts_with(path, p))
            || (live && path.eq_ignore_ascii_case(part::CONNECTIONS))
        {
            return Err(bad(path, "the writer generates this part"));
        }
        if path.eq_ignore_ascii_case(part::SECURITY_BINDINGS) {
            return Err(bad(
                path,
                "`SecurityBindings` is never written (only Desktop can produce a valid one)",
            ));
        }
        if starts_with(path, part::RELATIONSHIPS_PREFIX) {
            return Err(bad(path, "package relationships are not written"));
        }
        if starts_with(path, "Copilot/") {
            minor = minor.max(COPILOT_MINOR);
        } else if starts_with(path, "VerifiedAnswers/") {
            minor = minor.max(VERIFIED_ANSWERS_MINOR);
        }
        out.push(deflated(&encode_part_name(path), data.clone()));
    }
    Ok((out, minor))
}

/// `Version` minor for the highest feature written.
fn version(external_dataset: bool, pbir: bool) -> u32 {
    let mut minor = BASELINE_MINOR;
    if external_dataset {
        minor = minor.max(EXTERNAL_DATASET_MINOR);
    }
    if pbir {
        minor = minor.max(PBIR_MINOR);
    }
    minor
}

/// Puts `Version` first and `[Content_Types].xml` second (System.IO.Packaging's order), then
/// checks the loader rules.
fn finish(minor: u32, extras: &Extras<'_>, rest: Vec<Part>) -> Result<Package, PbixError> {
    let source = extras
        .version
        .and_then(|v| check::accepted_version(v.trim()))
        .unwrap_or(0);
    let version = format!("1.{}", minor.max(source));
    let mut parts = Vec::with_capacity(rest.len().saturating_add(2));
    parts.push(text_part(part::VERSION, &version));
    parts.extend(rest);
    let xml = content_types::build(&parts);
    parts.insert(1, deflated(part::CONTENT_TYPES, xml));
    let pkg = Package { parts };
    let violations = check_package(&pkg);
    if violations.is_empty() {
        Ok(pkg)
    } else {
        Err(PbixError::Invalid(violations))
    }
}

/// Content type Desktop gives a part (all `""` except a few JSON parts and the custom
/// properties).
pub(crate) fn content_type_of(name: &str) -> &'static str {
    const JSON_PARTS: [&str; 3] = [part::SETTINGS, part::METADATA, "UnappliedChanges"];
    if JSON_PARTS.iter().any(|p| p.eq_ignore_ascii_case(name)) {
        JSON_CONTENT_TYPE
    } else if name.eq_ignore_ascii_case(part::CUSTOM_PROPERTIES) {
        CUSTOM_PROPERTIES_CONTENT_TYPE
    } else {
        ""
    }
}

/// UTF-16LE without BOM.
pub fn encode_utf16le(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn text_part(name: &str, text: &str) -> Part {
    deflated(name, encode_utf16le(text))
}

fn deflated(name: &str, data: Vec<u8>) -> Part {
    Part::new(name, data, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_carry_the_mashup_package_version() {
        let v: serde_json::Value = serde_json::from_str(SETTINGS_JSON).unwrap();
        assert_eq!(v["QueriesSettings"]["Version"], MASHUP_PACKAGE_VERSION);
        assert!(check::settings_issues(&encode_utf16le(SETTINGS_JSON)).is_empty());
        assert!(check::metadata_issues(&encode_utf16le(METADATA_JSON)).is_empty());
    }

    #[test]
    fn version_is_the_lowest_covering_value() {
        assert_eq!(version(false, false), 28);
        assert_eq!(version(true, false), 29);
        assert_eq!(version(false, true), 32);
        assert_eq!(version(true, true), 32);
    }

    #[test]
    fn connection_values_are_quoted_only_when_needed() {
        assert_eq!(quote_conn_value("Sales"), "Sales");
        assert_eq!(quote_conn_value("a;b"), "\"a;b\"");
        assert_eq!(quote_conn_value("say \"hi\""), "\"say \"\"hi\"\"\"");
    }

    #[test]
    fn schema_line_ends_become_crlf() {
        assert_eq!(
            data_model_schema("{\n  \"a\": 1\r\n}\n\n").unwrap(),
            "{\r\n  \"a\": 1\r\n}"
        );
        assert!(data_model_schema("[1]").is_err());
    }

    #[test]
    fn fuzz_entry_point_survives_garbage() {
        for data in [
            &b""[..],
            b"PK\x03\x04garbage",
            b"\xff\xfe<Types",
            b"%%%",
            b"<Types xmlns='x'><Default Extension=\"\" ContentType=\"\" /></Types>",
        ] {
            fuzz_check(data);
        }
    }
}
