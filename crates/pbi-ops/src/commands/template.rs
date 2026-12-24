// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! `template.list`, `template.apply`: the built-in report templates.
//!
//! Thirteen ready-made PBIP projects (TMDL model with synthetic data entered
//! in M, PBIR report, theme), ported from BIcraft's templates into
//! `reference/templates/<id>/` and embedded in the binary by `build.rs`;
//! `reference/templates/README.md` says where they come from and how they
//! are regenerated. `template.apply` writes one into a folder (and can open
//! it), giving each `.platform` a fresh `logicalId`; nothing is read from
//! the repository at run time.

use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::workspace::{DocOpen, DocOpenParams, DocSummary};
use super::{BASE, SINCE_0_8_0};
use crate::command::{Category, Command, CommandMeta};
use crate::ctx::Ctx;
use crate::error::OpError;
use crate::workspace::Workspace;

use super::export::check_out_dir;

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/templates.rs"));
}

/// `.platform` contents with a fresh `config.logicalId` (the rest byte for
/// byte), so two projects written from one template never share ids.
fn with_new_logical_id(data: &[u8]) -> Option<Vec<u8>> {
    let value: serde_json::Value = serde_json::from_slice(data).ok()?;
    let old = format!("\"{}\"", value.get("config")?.get("logicalId")?.as_str()?);
    let text = std::str::from_utf8(data).ok()?;
    if text.matches(&old).count() != 1 {
        return None;
    }
    let new = format!("\"{}\"", pbi_core::save::new_logical_id());
    Some(text.replacen(&old, &new, 1).into_bytes())
}

/// Where the templates come from.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TemplateSource {
    /// The project they were ported from.
    pub project: String,
    /// Its commit.
    pub commit: String,
}

/// A built-in report template.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TemplateInfo {
    /// The id to pass to `template.apply` (`retail`, `finance-pnl`, …).
    pub id: String,
    /// Category id: `sales`, `finance`, `operations`, `people` or `public`.
    pub category: String,
    /// Category, for people (`Sales and marketing`, …).
    pub category_name: String,
    /// Template name, for people.
    pub name: String,
    /// What the report shows, in a sentence or two.
    pub description: String,
    /// Page names, in order.
    pub pages: Vec<String>,
    /// The day the synthetic data runs to (ISO date).
    pub as_of: String,
    /// The project's `.pbip` file, relative to the output folder.
    pub pbip: String,
}

#[derive(Debug, Deserialize)]
struct Manifest {
    source: TemplateSource,
    templates: Vec<TemplateInfo>,
}

fn manifest() -> Result<&'static Manifest, OpError> {
    static MANIFEST: OnceLock<Result<Manifest, String>> = OnceLock::new();
    MANIFEST
        .get_or_init(|| serde_json::from_str(embedded::MANIFEST).map_err(|e| e.to_string()))
        .as_ref()
        .map_err(|e| OpError::internal(format!("the template manifest is invalid: {e}")))
}

fn template(id: &str) -> Result<&'static TemplateInfo, OpError> {
    let manifest = manifest()?;
    manifest
        .templates
        .iter()
        .find(|t| t.id.eq_ignore_ascii_case(id.trim()))
        .ok_or_else(|| {
            let ids: Vec<&str> = manifest.templates.iter().map(|t| t.id.as_str()).collect();
            OpError::not_found(format!(
                "no template '{id}'; the templates are {}",
                ids.join(", ")
            ))
        })
}

// ---------------------------------------------------------------------------

/// `template.list`.
#[derive(Debug)]
pub struct TemplateList;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TemplateListParams {
    /// Only this category (`sales`, `finance`, `operations`, `people`,
    /// `public`; case-insensitive).
    #[serde(default)]
    pub category: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TemplateListOut {
    pub source: TemplateSource,
    /// Templates in gallery order.
    pub templates: Vec<TemplateInfo>,
}

impl Command for TemplateList {
    type Params = TemplateListParams;
    type Output = TemplateListOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "template.list",
            title: "List report templates",
            summary: "Lists the built-in report templates (ready-made PBIP projects on synthetic data) with their category, description and pages.",
            category: Category::Workspace,
            since: SINCE_0_8_0,
            examples: &[
                ("Every template", "{}"),
                ("One category", r#"{"category": "finance"}"#),
            ],
            ..BASE
        }
    }

    async fn run(_ws: &Workspace, p: Self::Params, _ctx: &Ctx) -> Result<Self::Output, OpError> {
        let manifest = manifest()?;
        let category = p.category.as_deref().map(str::trim);
        if let Some(c) = category
            && !manifest
                .templates
                .iter()
                .any(|t| t.category.eq_ignore_ascii_case(c))
        {
            let mut known: Vec<&str> = manifest
                .templates
                .iter()
                .map(|t| t.category.as_str())
                .collect();
            known.dedup();
            return Err(OpError::invalid_params(format!(
                "no template category '{c}'; the categories are {}",
                known.join(", ")
            )));
        }
        Ok(TemplateListOut {
            source: manifest.source.clone(),
            templates: manifest
                .templates
                .iter()
                .filter(|t| category.is_none_or(|c| t.category.eq_ignore_ascii_case(c)))
                .cloned()
                .collect(),
        })
    }
}

// ---------------------------------------------------------------------------

/// `template.apply`.
#[derive(Debug)]
pub struct TemplateApply;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TemplateApplyParams {
    /// The template id from `template.list` (case-insensitive).
    pub id: String,
    /// Output folder (created if missing; must be empty unless
    /// `overwrite`).
    pub out_dir: PathBuf,
    /// Write into a non-empty folder (files with the same paths are
    /// replaced).
    #[serde(default)]
    pub overwrite: bool,
    /// Open the written project (as `doc.open` with its defaults) and
    /// return its summary in `document`.
    #[serde(default)]
    pub open: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TemplateApplyOut {
    /// The template written.
    pub id: String,
    /// The output folder.
    pub out_dir: String,
    /// The project's `.pbip` file, relative to `outDir`.
    pub pbip: String,
    /// Files written, relative to `outDir`.
    pub files: Vec<String>,
    /// Bytes written.
    pub bytes: u64,
    /// The opened document, with `open`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document: Option<DocSummary>,
}

impl Command for TemplateApply {
    type Params = TemplateApplyParams;
    type Output = TemplateApplyOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "template.apply",
            title: "New report from a template",
            summary: "Writes a built-in report template as a PBIP project (TMDL model with synthetic data, PBIR report, theme) into a folder, and optionally opens it.",
            category: Category::Workspace,
            writes_files: true,
            since: SINCE_0_8_0,
            examples: &[
                (
                    "To a new folder",
                    r#"{"id": "retail", "outDir": "target/tmp/retail"}"#,
                ),
                (
                    "Write and open",
                    r#"{"id": "finance-pnl", "outDir": "target/tmp/finance", "open": true}"#,
                ),
            ],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let info = template(&p.id)?;
        let files: Vec<(&'static str, &'static [u8])> = embedded::FILES
            .iter()
            .filter(|(id, _, _)| *id == info.id)
            .map(|(_, rel, data)| (*rel, *data))
            .collect();
        if !files.iter().any(|(rel, _)| *rel == info.pbip) {
            return Err(OpError::internal(format!(
                "template '{}' has no {} embedded",
                info.id, info.pbip
            )));
        }
        let out_dir = check_out_dir(ws, &p.out_dir, p.overwrite)?;
        let shown = out_dir.path().to_string_lossy().into_owned();
        let overwrite = p.overwrite;
        let (written, bytes) = tokio::task::spawn_blocking(move || {
            let mut written = Vec::with_capacity(files.len());
            let mut bytes = 0u64;
            for (rel, data) in files {
                let rel_path = Path::new(rel);
                if rel.is_empty()
                    || !rel_path
                        .components()
                        .all(|c| matches!(c, Component::Normal(_)))
                {
                    return Err(OpError::internal(format!(
                        "refusing to write unsafe template path {rel:?}"
                    )));
                }
                let fresh;
                let data = if rel_path.file_name().is_some_and(|n| n == ".platform") {
                    fresh = with_new_logical_id(data).ok_or_else(|| {
                        OpError::internal(format!("template file {rel} has no single logicalId"))
                    })?;
                    fresh.as_slice()
                } else {
                    data
                };
                out_dir.child(rel_path).write_bytes(overwrite, data)?;
                bytes += data.len() as u64;
                written.push(rel.to_owned());
            }
            Ok::<_, OpError>((written, bytes))
        })
        .await??;
        let document = if p.open {
            let params = DocOpenParams {
                path: p.out_dir.join(&info.pbip),
                blob_map: None,
                source: None,
                load_pbix_schema: None,
                include_system_tables: false,
                auto_refresh: None,
                now: None,
            };
            Some(
                DocOpen::run(ws, params, ctx)
                    .await
                    .map_err(|e| e.context(format!("template '{}' was written", info.id)))?,
            )
        } else {
            None
        };
        Ok(TemplateApplyOut {
            id: info.id.clone(),
            out_dir: shown,
            pbip: info.pbip.clone(),
            files: written,
            bytes,
            document,
        })
    }
}
