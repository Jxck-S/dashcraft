//! Writers for opened documents: a PBIP project ([`save_as_pbip`]), a
//! PBIT template ([`export_pbit`]) and a PBIX ([`export_pbix`]).
//!
//! # PBIP
//!
//! ```text
//! <out>/<Project>.pbip
//! <out>/.gitignore
//! <out>/<Model>.SemanticModel/{definition.pbism, .platform, diagramLayout.json, definition/**/*.tmdl}
//! <out>/<Report>.Report/{definition.pbir, .platform, definition/**, StaticResources/**}
//! ```
//!
//! - The model is written as TMDL: with
//!   [`pbi_tmdl::write_model_preserving`] when it was read from TMDL (unedited
//!   files stay byte-identical), canonically otherwise (TMSL, VertiPaq
//!   metadata; `vertipaq.*` storage facts are dropped).
//! - PBIR reports are written with [`pbi_pbir::write_pbir`] (unedited files
//!   byte-identical). Legacy layouts (PBIX `Report/Layout`, PBIR-Legacy) are
//!   written as a PBIR-Legacy `report.json`; conversion to PBIR is not
//!   implemented.
//! - Folder names, `.pbip`, `.platform` and `definition.pbism` are kept
//!   from a PBIP source; otherwise they are generated (`definition.pbir`
//!   binds reports to the model `byPath`, or `byConnection` from the PBIX
//!   `Connections` of a live report). `diagramLayout.json` (the Model view
//!   layouts, `Document::diagram_layout`) is kept byte-identical while
//!   unchanged, rewritten in the original's JSON style when edited, and
//!   written in Power BI Desktop's style when new (e.g. from a PBIX).
//! - Data caches (`.pbi/cache.abf`) and local settings are not written.
//!
//! # PBIT and PBIX
//!
//! Single-file packages are assembled by [`pbi_pbix`] (part layout,
//! encodings, `[Content_Types].xml`, `Version`, Desktop-accepted
//! `Settings`/`Metadata` defaults; every package is checked against the
//! loader rules before it is returned). They hold the first report: PBIR
//! `Report/definition/**` + `StaticResources`, or a legacy `Report/Layout` +
//! `StaticResources` and `CustomVisuals`; a package source's other report
//! parts (`Report/LinguisticSchema`, …) are carried over.
//!
//! - **PBIT** ([`export_pbit`]): `DataModelSchema` (TMSL, UTF-16LE),
//!   `DiagramLayout` (the source's while unchanged, else the edited layouts
//!   as compact JSON), and a package source's `Version`, `Settings` and
//!   `Metadata` when Desktop accepts them.
//! - **PBIX** ([`export_pbix`], [`PbixMode`]): a thin report live-connected
//!   to a model published in a Power BI workspace, or a PBIX repacked with
//!   its original `DataModel` (bytes unchanged; refused after model edits,
//!   since writing a `DataModel` is not supported yet) or `Connections`, and
//!   its other parts. `SecurityBindings` is never written.

use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path};
use std::sync::Arc;

use pbi_model::{DatasetReference, DiagramLayout, Document, Model, SourceFormat};
use serde_json::{Value, json};

use crate::container::Container;
use crate::error::CoreError;
use crate::reader::{
    ModelSource, OpenedDocument, ReportSource, file_name, file_stem, item_name, join,
};

/// Options for [`save_as_pbip`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SaveOptions {
    /// Write into a folder that is not empty (files with the same paths are
    /// replaced, others are left alone). Default `false`.
    pub overwrite: bool,
}

const DEFAULT_PBISM: &str = "{\n  \"version\": \"4.2\",\n  \"settings\": {}\n}";
const PLATFORM_SCHEMA: &str = "https://developer.microsoft.com/json-schemas/fabric/gitIntegration/platformProperties/2.0.0/schema.json";
const PBIR_SCHEMA: &str = "https://developer.microsoft.com/json-schemas/fabric/item/report/definitionProperties/2.0.0/schema.json";
const GITIGNORE: &str = "**/.pbi/localSettings.json\n**/.pbi/cache.abf\n";

/// Writes `doc` as a PBIP project into `out_dir` (created if missing).
///
/// # Errors
/// [`CoreError::Save`] if `out_dir` is not empty (without
/// [`SaveOptions::overwrite`]) or the document cannot be represented (e.g.
/// a report with no model to bind to), and [`CoreError::Io`] on write
/// failures.
pub fn save_as_pbip(
    doc: &OpenedDocument,
    out_dir: &Path,
    opts: &SaveOptions,
) -> Result<(), CoreError> {
    let files = pbip_files(doc)?;
    if out_dir.exists() {
        let mut entries = fs::read_dir(out_dir).map_err(|e| CoreError::io(out_dir, e))?;
        if !opts.overwrite && entries.next().is_some() {
            return Err(CoreError::Save(format!(
                "{} is not empty (set SaveOptions::overwrite to write into it)",
                out_dir.display()
            )));
        }
    }
    fs::create_dir_all(out_dir).map_err(|e| CoreError::io(out_dir, e))?;
    for (rel, bytes) in files {
        let rel_path = Path::new(&rel);
        if rel.is_empty()
            || !rel_path
                .components()
                .all(|c| matches!(c, Component::Normal(_)))
        {
            return Err(CoreError::Save(format!(
                "refusing to write unsafe path {rel:?}"
            )));
        }
        let path = out_dir.join(rel_path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| CoreError::io(parent, e))?;
        }
        fs::write(&path, bytes).map_err(|e| CoreError::io(&path, e))?;
    }
    Ok(())
}

/// The files [`save_as_pbip`] writes, as `(relative path, bytes)` pairs.
///
/// # Errors
/// As [`save_as_pbip`], without the I/O errors.
pub fn pbip_files(doc: &OpenedDocument) -> Result<Vec<(String, Vec<u8>)>, CoreError> {
    Ok(pbip_output(doc)?.files)
}

/// The output of [`pbip_files`] with the item folders it chose.
pub(crate) struct PbipOutput {
    pub files: Vec<(String, Vec<u8>)>,
    /// `(source folder, output folder)` of every model and report written
    /// from a source (the primary model first, then extra models, then
    /// reports).
    pub folders: Vec<(String, String)>,
}

pub(crate) fn pbip_output(doc: &OpenedDocument) -> Result<PbipOutput, CoreError> {
    let mut out = Files::default();
    let mut folders = Vec::new();
    let project = project_name(doc);
    let pbip_source = doc.document.source.format == SourceFormat::Pbip;

    // Semantic models.
    let mut model_folder = None;
    if let (Some(model), Some(source)) = (&doc.document.model, &doc.model_source) {
        let folder = out.unique(model_folder_name(source, &project));
        write_model_folder(
            &mut out,
            &folder,
            model,
            source,
            doc.document.diagram_layout.as_ref(),
        )?;
        folders.push((source.folder().to_owned(), folder.clone()));
        model_folder = Some(folder);
    } else if let Some(model) = &doc.document.model {
        let folder = out.unique(format!("{}.SemanticModel", safe_name(&project)));
        write_model_tmdl(&mut out, &folder, model, None);
        out.put(
            join(&folder, "definition.pbism"),
            DEFAULT_PBISM.as_bytes().to_vec(),
        );
        out.put(
            join(&folder, ".platform"),
            platform("SemanticModel", &project),
        );
        if let Some(layout) = &doc.document.diagram_layout {
            out.put(
                join(&folder, "diagramLayout.json"),
                layout_bytes(layout, None)?,
            );
        }
        model_folder = Some(folder);
    }
    let mut model_folders: Vec<String> = model_folder.iter().cloned().collect();
    for extra in &doc.extra_models {
        let folder = out.unique(model_folder_name(&extra.source, &project));
        write_model_folder(&mut out, &folder, &extra.model, &extra.source, None)?;
        folders.push((extra.source.folder().to_owned(), folder.clone()));
        model_folders.push(folder);
    }

    // Reports.
    let mut report_folders = Vec::new();
    for (i, source) in doc.report_sources.iter().enumerate() {
        let report = doc.document.reports.get(i);
        let name = report.map_or_else(|| project.clone(), |r| r.name.clone());
        let folder = out.unique(report_folder_name(doc, source, &name));
        let binding = || {
            definition_pbir(
                doc,
                report.map(|r| &r.dataset_reference),
                model_folder.as_deref(),
            )
        };
        match source {
            ReportSource::Pbir { report: pbir, .. } => {
                let rebound = rebind(pbir, &model_folders, model_folder.as_deref());
                let pbir = rebound.as_ref().unwrap_or(pbir);
                let mut has_definition = false;
                let mut has_platform = false;
                for (path, bytes) in pbi_pbir::write_pbir(pbir) {
                    if matches!(path.as_str(), "LinguisticSchema" | "Layout")
                        || path.starts_with(".pbi/")
                    {
                        continue;
                    }
                    has_definition |= path == "definition.pbir";
                    has_platform |= path == ".platform";
                    out.put(join(&folder, &path), bytes);
                }
                if !has_definition {
                    out.put(join(&folder, "definition.pbir"), binding()?);
                }
                if !has_platform {
                    out.put(join(&folder, ".platform"), platform("Report", &name));
                }
            }
            ReportSource::Legacy {
                folder: src_folder,
                report: legacy,
                ..
            } => {
                let layout = serde_json::to_vec(&legacy.layout)
                    .map_err(|e| CoreError::Save(format!("report `{name}`: {e}")))?;
                out.put(join(&folder, "report.json"), layout);
                let original = |rel: &str| doc.container.read(&join(src_folder, rel)).ok();
                let definition = match original("definition.pbir") {
                    Some(bytes) => bytes,
                    None => binding()?,
                };
                out.put(join(&folder, "definition.pbir"), definition);
                let platform_bytes =
                    original(".platform").unwrap_or_else(|| platform("Report", &name));
                out.put(join(&folder, ".platform"), platform_bytes);
                copy_tree(
                    &mut out,
                    doc.container.as_ref(),
                    &join(src_folder, "StaticResources"),
                    &join(&folder, "StaticResources"),
                );
            }
        }
        folders.push((source.folder().to_owned(), folder.clone()));
        report_folders.push(folder);
    }

    // Project files.
    let pbip_name = format!("{}.pbip", safe_name(&project));
    let original_pbip = doc
        .detection
        .parts
        .pbip_file
        .as_deref()
        .filter(|_| pbip_source)
        .and_then(|p| doc.container.read(p).ok());
    let pbip = match original_pbip {
        Some(bytes) => bytes,
        None => {
            let artifacts: Vec<Value> = report_folders
                .first()
                .map(|f| json!({ "report": { "path": f } }))
                .into_iter()
                .collect();
            pretty(&json!({
                "version": "1.0",
                "artifacts": artifacts,
                "settings": { "enableAutoRecovery": true }
            }))
        }
    };
    out.put(pbip_name, pbip);
    let gitignore = if pbip_source {
        doc.container.read(".gitignore").ok()
    } else {
        None
    };
    out.put(
        ".gitignore".to_owned(),
        gitignore.unwrap_or_else(|| GITIGNORE.as_bytes().to_vec()),
    );
    Ok(PbipOutput {
        files: out.files,
        folders,
    })
}

/// Writes `doc` as a PBIT template to `out_path`.
///
/// # Errors
/// [`CoreError::Save`] if the document has no local model or no report, and
/// [`CoreError::Io`] on write failures.
pub fn export_pbit(doc: &OpenedDocument, out_path: &Path) -> Result<(), CoreError> {
    let bytes = pbit_bytes(doc)?;
    fs::write(out_path, bytes).map_err(|e| CoreError::io(out_path, e))
}

/// The PBIT archive [`export_pbit`] writes.
///
/// # Errors
/// As [`export_pbit`], without the I/O errors.
pub fn pbit_bytes(doc: &OpenedDocument) -> Result<Vec<u8>, CoreError> {
    let model = doc
        .document
        .model
        .as_ref()
        .ok_or_else(|| CoreError::Save("a PBIT needs a local semantic model".into()))?;
    let source = doc
        .report_sources
        .first()
        .ok_or_else(|| CoreError::Save("a PBIT needs a report".into()))?;
    let originals = Originals::of(doc);
    let report = package_report(doc, source, originals.package)?;
    let schema = model_schema(doc, model);
    let layout = diagram_layout_text(doc, originals.diagram_layout.as_deref())?;
    let extras = originals.extras(layout.as_deref(), &report.carried);
    pbi_pbix::write_pbit(&schema, report.parts(), &extras)
        .and_then(|p| p.to_bytes())
        .map_err(pbix_error)
}

/// What [`pbix_bytes`] writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PbixMode {
    /// A thin report: the report only, live-connected to a semantic model
    /// published in a Power BI workspace.
    Thin {
        /// The workspace connection (`powerbi://api.powerbi.com/v1.0/myorg/<workspace>`).
        connection: String,
        /// The published semantic model (name or id).
        model: String,
    },
    /// The source PBIX repacked: the report as it is now, the original
    /// `DataModel` (or the live connection of a thin PBIX) and the other
    /// parts unchanged.
    Repack,
}

/// Writes `doc` as a PBIX to `out_path` ([`pbix_bytes`]).
///
/// # Errors
/// As [`pbix_bytes`], and [`CoreError::Io`] on write failures.
pub fn export_pbix(
    doc: &OpenedDocument,
    mode: &PbixMode,
    out_path: &Path,
) -> Result<(), CoreError> {
    let bytes = pbix_bytes(doc, mode)?;
    fs::write(out_path, bytes).map_err(|e| CoreError::io(out_path, e))
}

/// The PBIX archive [`export_pbix`] writes: the first report, plus
///
/// - [`PbixMode::Thin`]: a live connection to the published model;
/// - [`PbixMode::Repack`] (a PBIX source only): the source's `DataModel`
///   bytes unchanged (or its `Connections` for a thin PBIX) and its other
///   parts, except `SecurityBindings`.
///
/// # Errors
/// [`CoreError::Save`] if the document has no report, the connection or
/// model of a thin PBIX is unusable, the source of a repack is not a PBIX
/// with a `DataModel` or a live connection, or the model was edited since
/// the PBIX was opened (its `DataModel` would no longer match; writing one
/// is not supported yet).
pub fn pbix_bytes(doc: &OpenedDocument, mode: &PbixMode) -> Result<Vec<u8>, CoreError> {
    let source = doc
        .report_sources
        .first()
        .ok_or_else(|| CoreError::Save("a PBIX needs a report".into()))?;
    let originals = Originals::of(doc);
    let report = package_report(doc, source, originals.package)?;
    let package = match mode {
        PbixMode::Thin { connection, model } => {
            let remote = pbi_pbix::RemoteModel {
                connection: connection.clone(),
                model: model.clone(),
            };
            let extras = pbi_pbix::Extras {
                version: originals.version.as_deref(),
                ..pbi_pbix::Extras::default()
            };
            pbi_pbix::write_thin_pbix(report.parts(), &remote, &extras)
        }
        PbixMode::Repack => {
            if doc.document.source.format != SourceFormat::Pbix {
                return Err(CoreError::Save(
                    "only a PBIX can be repacked (export a PBIT, or write a thin PBIX)".into(),
                ));
            }
            let container = &doc.container;
            if container.is_file(pbi_pbix::part::DATA_MODEL) {
                ensure_model_unedited(doc)?;
                let data_model = container.read(pbi_pbix::part::DATA_MODEL)?;
                let carried = carried_parts(doc, false, &report.carried)?;
                let layout = diagram_layout_text(doc, originals.diagram_layout.as_deref())?;
                let extras = originals.extras(layout.as_deref(), &carried);
                pbi_pbix::write_pbix(data_model, report.parts(), &extras)
            } else if container.is_file(pbi_pbix::part::CONNECTIONS) {
                let connections = container.read(pbi_pbix::part::CONNECTIONS)?;
                let carried = carried_parts(doc, true, &report.carried)?;
                let extras = originals.extras(originals.diagram_layout.as_deref(), &carried);
                pbi_pbix::write_live_pbix(report.parts(), &connections, &extras)
            } else {
                return Err(CoreError::Save(
                    "the PBIX has neither a DataModel nor a live connection to repack (export a PBIT instead)"
                        .into(),
                ));
            }
        }
    };
    package.and_then(|p| p.to_bytes()).map_err(pbix_error)
}

fn pbix_error(e: pbi_pbix::PbixError) -> CoreError {
    CoreError::Save(e.to_string())
}

/// Text parts of the source package (PBIX/PBIT sources only), decoded.
struct Originals {
    package: bool,
    version: Option<String>,
    settings: Option<String>,
    metadata: Option<String>,
    diagram_layout: Option<String>,
}

impl Originals {
    fn of(doc: &OpenedDocument) -> Self {
        let package = matches!(
            doc.document.source.format,
            SourceFormat::Pbix | SourceFormat::Pbit
        );
        let text = |name: &str| {
            package
                .then(|| doc.container.read(name).ok())
                .flatten()
                .map(|bytes| crate::container::decode_text(&bytes).text)
        };
        Self {
            package,
            version: text(pbi_pbix::part::VERSION),
            settings: text(pbi_pbix::part::SETTINGS),
            metadata: text(pbi_pbix::part::METADATA),
            diagram_layout: text(pbi_pbix::part::DIAGRAM_LAYOUT),
        }
    }

    fn extras<'a>(
        &'a self,
        diagram_layout: Option<&'a str>,
        carried: &'a [(String, Vec<u8>)],
    ) -> pbi_pbix::Extras<'a> {
        pbi_pbix::Extras {
            diagram_layout,
            settings: self.settings.as_deref(),
            metadata: self.metadata.as_deref(),
            version: self.version.as_deref(),
            carried,
        }
    }
}

/// `DataModelSchema` text: the model as TMSL in the source's layout (a
/// `model.bim` or PBIT schema) or Desktop's. A model without a database
/// name gets a stable GUID-shaped one, as Desktop always names it.
fn model_schema(doc: &OpenedDocument, model: &Model) -> String {
    let format = match &doc.model_source {
        Some(ModelSource::Tmsl { write_options, .. }) => write_options.format.clone(),
        _ => pbi_tmsl::TmslFormat::data_model_schema(),
    };
    let model = with_level_ordinals(with_member_shape(
        crate::reader::model_for_writing(model),
        pbi_model::MemberShape::Tmsl,
    ));
    let mut options = pbi_tmsl::WriteOptions {
        format,
        ..pbi_tmsl::WriteOptions::default()
    };
    let text = pbi_tmsl::write_text(&model, &options);
    let named = pbi_tmsl::to_json(&model, &options)
        .get("name")
        .and_then(Value::as_str)
        .is_some_and(|n| !n.trim().is_empty());
    if named {
        return text;
    }
    options.database_name = Some(pbi_pbix::stable_guid(&text));
    pbi_tmsl::write_text(&model, &options)
}

/// The `DiagramLayout` text: the source's while it holds the document's
/// layouts, the edited layouts as compact JSON, or none (the writer's
/// default) when the document has none and the source's is not JSON.
fn diagram_layout_text(
    doc: &OpenedDocument,
    original: Option<&str>,
) -> Result<Option<String>, CoreError> {
    match &doc.document.diagram_layout {
        Some(layout) => match original {
            Some(text) if DiagramLayout::parse(text).is_ok_and(|o| o == *layout) => {
                Ok(Some(text.to_owned()))
            }
            _ => serde_json::to_string(layout)
                .map(Some)
                .map_err(|e| CoreError::Save(format!("diagram layout: {e}"))),
        },
        None => Ok(original
            .filter(|t| serde_json::from_str::<Value>(t).is_ok_and(|v| v.is_object()))
            .map(str::to_owned)),
    }
}

/// The first report of a document, serialized for a package.
struct PackageReport {
    /// PBIR `definition/` documents and resources, or a legacy layout's
    /// resources (`StaticResources/…`, `CustomVisuals/…`).
    files: Vec<(String, Vec<u8>)>,
    /// The legacy layout JSON.
    legacy_layout: Option<String>,
    /// Other files of a package's report folder (`Report/LinguisticSchema`,
    /// `Report/MobileState`, …), as package parts.
    carried: Vec<(String, Vec<u8>)>,
}

impl PackageReport {
    fn parts(&self) -> pbi_pbix::ReportParts<'_> {
        match &self.legacy_layout {
            Some(layout) => pbi_pbix::ReportParts::Legacy {
                layout,
                resources: &self.files,
            },
            None => pbi_pbix::ReportParts::Pbir(&self.files),
        }
    }
}

/// A package part path from a container path: package entry names are
/// percent-encoded part names.
fn part_path(path: &str, package: bool) -> String {
    if package {
        pbi_pbix::decode_part_name(path).unwrap_or_else(|| path.to_owned())
    } else {
        path.to_owned()
    }
}

fn is_report_resource(path: &str) -> bool {
    path.starts_with("StaticResources/") || path.starts_with("CustomVisuals/")
}

/// Serializes the report of `source` for a package. Files a PBIP report
/// folder has besides the definition and resources (`definition.pbir`,
/// `.platform`, `.pbi/`) are left out; a package source's other report
/// parts are carried over.
fn package_report(
    doc: &OpenedDocument,
    source: &ReportSource,
    package: bool,
) -> Result<PackageReport, CoreError> {
    let mut out = PackageReport {
        files: Vec::new(),
        legacy_layout: None,
        carried: Vec::new(),
    };
    match source {
        ReportSource::Pbir { report, .. } => {
            for (path, bytes) in pbi_pbir::write_pbir(report) {
                if matches!(path.as_str(), "definition.pbir" | ".platform")
                    || path.starts_with(".pbi/")
                {
                    continue;
                }
                let path = part_path(&path, package);
                if path.starts_with("definition/") {
                    let bytes = match bytes.strip_prefix(b"\xEF\xBB\xBF") {
                        Some(rest) => rest.to_vec(),
                        None => bytes,
                    };
                    out.files.push((path, bytes));
                } else if is_report_resource(&path) {
                    out.files.push((path, bytes));
                } else if package {
                    out.carried.push((format!("Report/{path}"), bytes));
                }
            }
        }
        ReportSource::Legacy {
            folder,
            entry,
            report: legacy,
        } => {
            out.legacy_layout = Some(
                serde_json::to_string(&legacy.layout)
                    .map_err(|e| CoreError::Save(format!("report layout: {e}")))?,
            );
            let cut = if folder.is_empty() {
                0
            } else {
                folder.len() + 1
            };
            for e in doc.container.list_prefix(folder) {
                if e.is_dir || e.path == *entry {
                    continue;
                }
                let Some(rel) = e.path.get(cut..) else {
                    continue;
                };
                let rel = part_path(rel, package);
                if !is_report_resource(&rel) && !package {
                    continue;
                }
                let bytes = doc.container.read(&e.path)?;
                if is_report_resource(&rel) {
                    out.files.push((rel, bytes));
                } else {
                    out.carried.push((format!("Report/{rel}"), bytes));
                }
            }
        }
    }
    Ok(out)
}

/// The parts of the source PBIX a repack carries over unchanged: all but
/// those the writer generates, the report, `SecurityBindings` and package
/// relationships (plus `Connections` for a live report, which the writer
/// takes separately), followed by `report_parts`.
fn carried_parts(
    doc: &OpenedDocument,
    live: bool,
    report_parts: &[(String, Vec<u8>)],
) -> Result<Vec<(String, Vec<u8>)>, CoreError> {
    use pbi_pbix::part;
    const SKIPPED: [&str; 10] = [
        part::CONTENT_TYPES,
        part::VERSION,
        part::VERSION_TXT,
        part::SECURITY_BINDINGS,
        part::DATA_MODEL,
        part::DATA_MODEL_SCHEMA,
        part::DIAGRAM_LAYOUT,
        part::SETTINGS,
        part::METADATA,
        part::CONNECTIONS,
    ];
    let starts_with = |path: &str, prefix: &str| {
        path.get(..prefix.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
    };
    let mut out = Vec::new();
    for e in doc.container.entries() {
        if e.is_dir {
            continue;
        }
        let path = part_path(&e.path, true);
        let skipped = SKIPPED
            .iter()
            .any(|s| s.eq_ignore_ascii_case(&path) && (live || *s != part::CONNECTIONS));
        if skipped
            || starts_with(&path, part::REPORT_PREFIX)
            || starts_with(&path, part::RELATIONSHIPS_PREFIX)
        {
            continue;
        }
        let bytes = doc.container.read(&e.path)?;
        out.push((path, bytes));
    }
    out.extend(report_parts.iter().cloned());
    Ok(out)
}

/// Refuses a repack whose model differs from the source's `DataModel`
/// schema: the data would no longer match the model.
fn ensure_model_unedited(doc: &OpenedDocument) -> Result<(), CoreError> {
    let Some(current) = &doc.document.model else {
        return Ok(());
    };
    let Some(ModelSource::Abf { archive, entry, .. }) = &doc.model_source else {
        return Err(CoreError::Save(
            "the model of this PBIX was not read from its DataModel, so the DataModel cannot be carried over"
                .into(),
        ));
    };
    let internal = current
        .tables
        .iter()
        .any(|t| t.extra.contains_key("vertipaq.internalTable"));
    let options = pbi_vertipaq::ModelOptions::default()
        .with_system_tables(internal)
        .with_origin_path(Some(entry.clone()));
    let original = pbi_vertipaq::load_model(archive, &options)
        .map_err(|e| CoreError::Save(format!("cannot re-read the DataModel schema: {e}")))?
        .model;
    let before = Document {
        model: Some(original),
        ..Document::default()
    };
    let after = Document {
        model: Some(current.clone()),
        ..Document::default()
    };
    if crate::diff::diff_documents(&before, &after).is_empty() {
        Ok(())
    } else {
        Err(CoreError::Save(
            "the model was edited since the PBIX was opened; writing a PBIX with data after model edits needs the DataModel writer, which is not supported yet (export a PBIT or save as PBIP instead)"
                .into(),
        ))
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Output files with unique folder names.
#[derive(Default)]
struct Files {
    files: Vec<(String, Vec<u8>)>,
    folders: HashSet<String>,
}

impl Files {
    fn put(&mut self, path: String, bytes: Vec<u8>) {
        if let Some(slot) = self.files.iter_mut().find(|(p, _)| *p == path) {
            slot.1 = bytes;
        } else {
            self.files.push((path, bytes));
        }
    }

    /// `name`, or `name` with a ` (n)` suffix before the item extension
    /// when it is taken (case-insensitive).
    fn unique(&mut self, name: String) -> String {
        let (stem, ext) = match name.rsplit_once('.') {
            Some((s, e)) if !s.is_empty() => (s.to_owned(), format!(".{e}")),
            _ => (name.clone(), String::new()),
        };
        let mut candidate = name;
        let mut n = 2;
        while !self.folders.insert(candidate.to_lowercase()) {
            candidate = format!("{stem} ({n}){ext}");
            n += 1;
        }
        candidate
    }
}

fn pretty(value: &Value) -> Vec<u8> {
    serde_json::to_vec_pretty(value).unwrap_or_default()
}

/// A file-system-safe single path component.
fn safe_name(name: &str) -> String {
    pbi_tmdl::filename::sanitize_os_component(name, "Untitled", 120)
}

fn suffixed_folder_name(
    candidate: &str,
    suffixes: &[&str],
    fallback_stem: &str,
    canonical_suffix: &str,
) -> String {
    let lower = candidate.to_ascii_lowercase();
    if let Some(suffix) = suffixes
        .iter()
        .find(|s| lower.ends_with(&s.to_ascii_lowercase()) && candidate.len() > s.len())
    {
        let (stem, ext) = candidate.split_at(candidate.len() - suffix.len());
        format!("{}{ext}", safe_name(stem))
    } else {
        format!("{}{canonical_suffix}", safe_name(fallback_stem))
    }
}

/// Last component of the root of `container` (folder name on disk).
fn root_name(container: &dyn Container) -> String {
    let label = container.root_label().replace('\\', "/");
    file_name(label.trim_end_matches('/')).to_owned()
}

fn project_name(doc: &OpenedDocument) -> String {
    if let Some(pbip) = &doc.detection.parts.pbip_file {
        return file_stem(file_name(pbip)).to_owned();
    }
    let source = doc.document.source.path.replace('\\', "/");
    let name = file_name(source.trim_end_matches('/'));
    let name = if doc.container.kind() == crate::container::ContainerKind::Directory {
        name
    } else {
        file_stem(name)
    };
    let name = item_name(name);
    if name.is_empty() || name == "." {
        doc.document
            .reports
            .first()
            .map(|r| r.name.clone())
            .unwrap_or_else(|| "Project".into())
    } else {
        name
    }
}

fn model_folder_name(source: &ModelSource, project: &str) -> String {
    let folder = source.folder();
    let candidate = if folder.is_empty() {
        root_name(source.container().as_ref())
    } else {
        file_name(folder).to_owned()
    };
    suffixed_folder_name(
        &candidate,
        &[".SemanticModel", ".Dataset"],
        project,
        ".SemanticModel",
    )
}

fn report_folder_name(doc: &OpenedDocument, source: &ReportSource, name: &str) -> String {
    let folder = source.folder();
    let candidate = if folder.is_empty() {
        root_name(doc.container.as_ref())
    } else {
        file_name(folder).to_owned()
    };
    suffixed_folder_name(&candidate, &[".Report"], name, ".Report")
}

fn platform(item_type: &str, display_name: &str) -> Vec<u8> {
    pretty(&json!({
        "$schema": PLATFORM_SCHEMA,
        "metadata": { "type": item_type, "displayName": display_name },
        "config": { "version": "2.0", "logicalId": pseudo_uuid(item_type, display_name) },
    }))
}

/// A fresh `config.logicalId` for a `.platform` file, as Desktop gives a new
/// project (a random-looking v4-style UUID, different on every call).
pub fn new_logical_id() -> String {
    pseudo_uuid("logicalId", "")
}

/// A random-looking v4-style UUID (not cryptographic; `logicalId`s only
/// need to be unique per workspace).
fn pseudo_uuid(a: &str, b: &str) -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    let state = RandomState::new();
    let mut words = [0u64; 2];
    for (i, w) in words.iter_mut().enumerate() {
        let mut h = state.build_hasher();
        h.write(a.as_bytes());
        h.write(b.as_bytes());
        h.write_usize(i);
        if let Ok(t) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
            h.write_u128(t.as_nanos());
        }
        *w = h.finish();
    }
    let hi = words[0];
    let lo = words[1];
    format!(
        "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
        hi >> 32,
        (hi >> 16) & 0xffff,
        hi & 0x0fff,
        ((lo >> 48) & 0x3fff) | 0x8000,
        lo & 0xffff_ffff_ffff
    )
}

/// A copy of `pbir` whose `byPath` points at `primary` when it names none
/// of the saved model folders (e.g. a model folder renamed on save).
fn rebind(
    pbir: &pbi_pbir::PbirReport,
    saved: &[String],
    primary: Option<&str>,
) -> Option<pbi_pbir::PbirReport> {
    let primary = primary?;
    let path = pbir.definition_pbir.as_ref()?.by_path()?;
    let target = file_name(path.replace('\\', "/").trim_end_matches('/')).to_owned();
    if saved.iter().any(|f| f.eq_ignore_ascii_case(&target)) {
        return None;
    }
    let mut copy = pbir.clone();
    let by_path = copy
        .definition_pbir
        .as_mut()?
        .dataset_reference
        .as_mut()?
        .by_path
        .as_mut()?;
    by_path.path = Some(format!("../{primary}"));
    Some(copy)
}

/// `definition.pbir` for a report that has none (PBIX/PBIT sources).
fn definition_pbir(
    doc: &OpenedDocument,
    reference: Option<&DatasetReference>,
    model_folder: Option<&str>,
) -> Result<Vec<u8>, CoreError> {
    let dataset = if let Some(folder) = model_folder {
        json!({ "byPath": { "path": format!("../{folder}") } })
    } else if let Some(DatasetReference::ByConnection { .. }) = reference {
        let conn = live_connection_raw(doc).ok_or_else(|| {
            CoreError::Save("the live connection of the report is not available".into())
        })?;
        json!({ "byConnection": conn })
    } else {
        return Err(CoreError::Save(
            "the report has no local model and no live connection to bind to".into(),
        ));
    };
    Ok(pretty(&json!({
        "$schema": PBIR_SCHEMA,
        "version": "4.0",
        "datasetReference": dataset,
    })))
}

/// `byConnection` from the original (unredacted) PBIX `Connections` part,
/// in `definition.pbir` key style.
fn live_connection_raw(doc: &OpenedDocument) -> Option<Value> {
    let bytes = doc.container.read("Connections").ok()?;
    let text = crate::container::decode_text(&bytes).text;
    let json: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let conn = json.get("Connections")?.as_array()?.first()?;
    let mut out = serde_json::Map::new();
    for (from, to) in [
        ("ConnectionString", "connectionString"),
        ("PbiServiceModelId", "pbiServiceModelId"),
        ("PbiModelVirtualServerName", "pbiModelVirtualServerName"),
        ("PbiModelDatabaseName", "pbiModelDatabaseName"),
        ("Name", "name"),
        ("ConnectionType", "connectionType"),
    ] {
        if let Some(v) = conn.get(from) {
            out.insert(to.to_owned(), v.clone());
        }
    }
    Some(Value::Object(out))
}

fn write_model_folder(
    out: &mut Files,
    folder: &str,
    model: &Model,
    source: &ModelSource,
    layout: Option<&DiagramLayout>,
) -> Result<(), CoreError> {
    let src: &Arc<dyn Container> = source.container();
    let src_folder = source.folder();
    let original = |rel: &str| src.read(&join(src_folder, rel)).ok();
    let previous = match source {
        ModelSource::Tmdl { files, .. } => Some(files.as_slice()),
        _ => None,
    };
    if matches!(source, ModelSource::Tmsl { .. }) {
        let mut model = model.clone();
        crate::reader::strip_tmsl_shadows(&mut model);
        write_model_tmdl(out, folder, &model, previous);
    } else {
        write_model_tmdl(out, folder, model, previous);
    }
    let from_folder = !matches!(source, ModelSource::Abf { .. });
    // A TMSL-era `definition.pbism` (version 1.x) does not allow TMDL.
    let pbism = match (previous.is_some(), original("definition.pbism")) {
        (true, Some(bytes)) => bytes,
        _ => DEFAULT_PBISM.as_bytes().to_vec(),
    };
    out.put(join(folder, "definition.pbism"), pbism);
    let platform_bytes = original(".platform")
        .filter(|_| from_folder)
        .unwrap_or_else(|| platform("SemanticModel", &item_name(folder)));
    out.put(join(folder, ".platform"), platform_bytes);
    if from_folder && let Some(diagram) = original("diagramLayout.json") {
        let bytes = match layout {
            Some(layout) => layout_bytes(layout, Some(&diagram))?,
            None => diagram,
        };
        out.put(join(folder, "diagramLayout.json"), bytes);
    } else if let Some(layout) = layout {
        out.put(
            join(folder, "diagramLayout.json"),
            layout_bytes(layout, None)?,
        );
    }
    Ok(())
}

/// The bytes of a `diagramLayout.json`: `original` when it holds the same
/// layout, else the layout in the original's JSON style, else (a new file)
/// in Power BI Desktop's (2-space indent, CRLF, no final line break).
fn layout_bytes(layout: &DiagramLayout, original: Option<&[u8]>) -> Result<Vec<u8>, CoreError> {
    let style = match original {
        Some(bytes) => {
            let text = crate::container::decode_text(bytes).text;
            if DiagramLayout::parse(&text).is_ok_and(|o| o == *layout) {
                return Ok(bytes.to_vec());
            }
            pbi_pbir::JsonStyle::detect(bytes)
        }
        None => pbi_pbir::JsonStyle {
            crlf: true,
            ..pbi_pbir::JsonStyle::default()
        },
    };
    style
        .to_vec(layout)
        .map_err(|e| CoreError::Save(format!("diagram layout: {e}")))
}

fn write_model_tmdl(
    out: &mut Files,
    folder: &str,
    model: &Model,
    previous: Option<&[pbi_tmdl::TmdlFile]>,
) {
    let model = with_member_shape(
        crate::reader::model_for_writing(model),
        pbi_model::MemberShape::Tmdl,
    );
    let files = match previous {
        Some(prev) => pbi_tmdl::write_model_preserving(&model, None, prev),
        None => pbi_tmdl::write_model(&model, None),
    };
    for (path, text) in files {
        out.put(
            join(folder, &format!("definition/{path}")),
            text.into_bytes(),
        );
    }
}

/// `model` with its roles' members, object-level security, perspective
/// membership and culture translations listed as the target format does
/// (TMDL `member` objects, `columnPermission`, `perspectiveTable` and
/// `translations` children, or TMSL `members`, `columnPermissions`,
/// perspective `tables` and culture `translations`): a model read from one
/// format and written in the other.
fn with_member_shape(mut model: Model, shape: pbi_model::MemberShape) -> Model {
    for role in &mut model.roles {
        role.convert_members(shape);
        for permission in &mut role.table_permissions {
            permission.convert_object_security(shape);
        }
    }
    for perspective in &mut model.perspectives {
        perspective.convert_shape(shape);
    }
    for culture in &mut model.cultures {
        culture.convert_shape(shape);
    }
    model
}

/// Copies every file under `from` in `container` to `to`.
fn copy_tree(out: &mut Files, container: &dyn Container, from: &str, to: &str) {
    let cut = if from.is_empty() { 0 } else { from.len() + 1 };
    for e in container.list_prefix(from) {
        if e.is_dir {
            continue;
        }
        if let (Some(rel), Ok(bytes)) = (e.path.get(cut..), container.read(&e.path)) {
            out.put(join(to, rel), bytes);
        }
    }
}

/// Numbers hierarchy levels without an `ordinal` by position. TMDL leaves
/// the ordinal implicit, but Desktop rejects TMSL levels without one
/// ("invalid index '-1'").
fn with_level_ordinals(mut model: Model) -> Model {
    for t in &mut model.tables {
        for h in &mut t.hierarchies {
            for (i, level) in h.levels.iter_mut().enumerate() {
                if level.ordinal.is_none() {
                    level.ordinal = i64::try_from(i).ok();
                }
            }
        }
    }
    model
}
