//! `export.pdf`: deterministic multi-page vector PDF export of report pages.

use std::path::PathBuf;
use std::time::Instant;

use base64::Engine as _;
use pbi_render::pdf::{PdfOptions, render_pdf};
use pbi_render::query::{InteractionState, QueryEnv, QueryLimits};
use pbi_render::scene::Color;
use pbi_render::visuals::{PageRenderOptions, render_report_page};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::render::{
    MAX_INLINE_BYTES, RenderedPageInfo, SlicerOut, SlicerParam, VisualCounts, VisualStatusOut,
    apply_slicer_param, interaction_state, slicer_out_list, visuals_out,
};
use super::{BASE, SINCE_0_4_0, loaded_doc, millis};
use crate::command::{Category, Command, CommandMeta};
use crate::ctx::Ctx;
use crate::dto::RefreshCounts;
use crate::error::{OpError, OpErrorCode};
use crate::files::check_output;
use crate::resolve;
use crate::workspace::Workspace;

/// Parameters for `export.pdf`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExportPdfParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// Report: name (exact, case-insensitive, unique part) or 1-based index. Default: the first report.
    #[serde(default)]
    pub report: Option<String>,
    /// Pages to export (internal name, display name, 1-based index, or unique part of display name).
    /// Default: the active page (unless `allPages` is true).
    #[serde(default)]
    pub pages: Vec<String>,
    /// Export every page of the report in order (cannot be combined with `pages`).
    #[serde(default)]
    pub all_pages: bool,
    /// Slicer selections replacing the saved ones on each matching page.
    #[serde(default)]
    pub slicers: Vec<SlicerParam>,
    /// Write the PDF to this file instead of returning it inline as base64.
    #[serde(default)]
    pub output_path: Option<PathBuf>,
    /// Replace an existing `outputPath`.
    #[serde(default)]
    pub overwrite: bool,
}

/// Per-page summary in [`ExportPdfOut`].
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExportPdfPageOut {
    pub page: RenderedPageInfo,
    pub summary: VisualCounts,
    pub visuals: Vec<VisualStatusOut>,
    pub slicers: Vec<SlicerOut>,
    pub duration_ms: u64,
}

/// Result of `export.pdf`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExportPdfOut {
    /// No visual failed and local data loaded cleanly.
    pub ok: bool,
    pub report: String,
    pub page_count: usize,
    pub pages: Vec<ExportPdfPageOut>,
    /// The PDF document, base64-encoded (inline exports without `outputPath`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdf_base64: Option<String>,
    /// The written file (when `outputPath` is given).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_path: Option<String>,
    /// Size of the PDF document in bytes.
    pub bytes: usize,
    /// Data refresh counts for the document's semantic model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<RefreshCounts>,
    /// Total query, render, and PDF encoding wall time.
    pub duration_ms: u64,
}

/// `export.pdf`.
#[derive(Debug)]
pub struct ExportPdf;

impl Command for ExportPdf {
    type Params = ExportPdfParams;
    type Output = ExportPdfOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "export.pdf",
            title: "Export pages to PDF",
            summary: "Exports one, selected, or all report pages to a deterministic vector PDF (inline base64 or to outputPath); loads data on first use.",
            category: Category::Export,
            long_running: true,
            writes_files: true,
            examples: &[
                ("Active page inline", r#"{"docId": "d1"}"#),
                (
                    "All pages to a file",
                    r#"{"docId": "d1", "report": "Overview", "allPages": true, "outputPath": "target/tmp/overview.pdf", "overwrite": true}"#,
                ),
            ],
            since: SINCE_0_4_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        if p.all_pages && !p.pages.is_empty() {
            return Err(OpError::invalid_params(
                "cannot pass both pages and allPages",
            ));
        }
        let output = p
            .output_path
            .as_deref()
            .map(|path| check_output(ws.policy(), path, p.overwrite))
            .transpose()?;
        let entry = loaded_doc(ws, &p.doc_id, ctx).await?;
        let session = entry.session().clone();
        let ri = resolve::report_index(&session, p.report.as_deref())?;
        let report_snap = resolve::report_at(&session, ri)?;

        let page_indices = resolve_page_indices(&report_snap, &p.pages, p.all_pages)?;
        let states = resolve_page_states(&report_snap, &page_indices, &p.slicers)?;
        let data = session
            .has_model()
            .then(|| RefreshCounts::of_session(&session));
        let cancel = ctx.cancel_token().child_token();
        let started = Instant::now();

        let (pdf_bytes, pages_out, report_name) = tokio::task::spawn_blocking(move || {
            let revision = session.revision_snapshot();
            let report = resolve::report_in(&revision.document, ri)?;
            let theme = resolve::theme(&session, ri);
            let env = QueryEnv::from_revision(&revision).for_report(&report, None);
            let opts = PageRenderOptions {
                limits: QueryLimits {
                    cancel: cancel.clone(),
                    ..QueryLimits::default()
                },
                ..PageRenderOptions::default()
            };

            let mut scenes = Vec::with_capacity(page_indices.len());
            let mut page_infos = Vec::with_capacity(page_indices.len());
            for (&pi, (state, slicers)) in page_indices.iter().zip(states) {
                if cancel.is_cancelled() {
                    return Err(OpError::cancelled());
                }
                let page = report
                    .pages
                    .get(pi)
                    .ok_or_else(|| OpError::not_found("no such page"))?;
                let page = &*resolve::culture_page(&session, &revision.document, page);
                let page_start = Instant::now();
                let rendered = render_report_page(&env, &report, page, &theme, &state, &opts);
                if cancel.is_cancelled() {
                    return Err(OpError::cancelled());
                }
                let (visuals, summary) = visuals_out(&rendered, None);
                scenes.push(rendered.scene);
                page_infos.push(ExportPdfPageOut {
                    page: RenderedPageInfo {
                        index: pi + 1,
                        name: page.name.clone(),
                        display_name: page.display_name.clone(),
                        width: page.width,
                        height: page.height,
                    },
                    summary,
                    visuals,
                    slicers,
                    duration_ms: millis(page_start),
                });
            }

            let refs: Vec<&_> = scenes.iter().collect();
            let pdf_bytes = render_pdf(
                &refs,
                &PdfOptions {
                    background: Some(Color::WHITE),
                    ..PdfOptions::default()
                },
            )
            .map_err(|e| OpError::internal(format!("cannot build PDF: {e}")))?;
            Ok::<_, OpError>((pdf_bytes, page_infos, report.name))
        })
        .await??;

        let ok =
            pages_out.iter().all(|pg| pg.summary.errors == 0) && data.is_none_or(|d| d.failed == 0);
        let bytes = pdf_bytes.len();
        let mut out = ExportPdfOut {
            ok,
            report: report_name,
            page_count: pages_out.len(),
            pages: pages_out,
            pdf_base64: None,
            output_path: None,
            bytes,
            data,
            duration_ms: 0,
        };

        match output {
            Some(target) => {
                let overwrite = p.overwrite;
                let shown = target.path().to_string_lossy().into_owned();
                tokio::task::spawn_blocking(move || target.write_bytes(overwrite, &pdf_bytes))
                    .await??;
                out.output_path = Some(shown);
            }
            None if bytes > MAX_INLINE_BYTES => {
                return Err(OpError::invalid_params(format!(
                    "the PDF is {bytes} bytes, more than the inline limit of {MAX_INLINE_BYTES}; pass outputPath or fewer pages"
                )));
            }
            None => {
                out.pdf_base64 = Some(base64::engine::general_purpose::STANDARD.encode(&pdf_bytes));
            }
        }
        out.duration_ms = millis(started);
        Ok(out)
    }
}

fn resolve_page_indices(
    report: &pbi_model::Report,
    pages: &[String],
    all_pages: bool,
) -> Result<Vec<usize>, OpError> {
    if all_pages {
        if report.pages.is_empty() {
            return Err(OpError::no_document(format!(
                "report '{}' has no pages",
                report.name
            )));
        }
        return Ok((0..report.pages.len()).collect());
    }
    if pages.is_empty() {
        return Ok(vec![resolve::page_index(report, None)?]);
    }
    pages
        .iter()
        .map(|spec| resolve::page_index(report, Some(spec)))
        .collect()
}

fn resolve_page_states(
    report: &pbi_model::Report,
    indices: &[usize],
    slicers: &[SlicerParam],
) -> Result<Vec<(InteractionState, Vec<SlicerOut>)>, OpError> {
    if indices.len() == 1 {
        let page = report
            .pages
            .get(indices[0])
            .ok_or_else(|| OpError::not_found("no such page"))?;
        return Ok(vec![interaction_state(page, slicers)?]);
    }
    let mut matched = vec![false; slicers.len()];
    let mut out = Vec::with_capacity(indices.len());
    for &idx in indices {
        let page = report
            .pages
            .get(idx)
            .ok_or_else(|| OpError::not_found("no such page"))?;
        let (mut state, _problems) = InteractionState::from_page(page);
        let mut from_params = Vec::new();
        for (s, seen) in slicers.iter().zip(matched.iter_mut()) {
            match resolve::slicer(page, s.visual.as_deref(), s.field.as_deref()) {
                Ok(v) => {
                    *seen = true;
                    apply_slicer_param(&mut state, &v.name, s)?;
                    from_params.push(v.name.clone());
                }
                Err(e) if e.code == OpErrorCode::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        let slicers_out = slicer_out_list(&state, &from_params);
        out.push((state, slicers_out));
    }
    if let Some(missing) = slicers
        .iter()
        .zip(&matched)
        .find(|(_, ok)| !**ok)
        .map(|(s, _)| s)
    {
        let label = missing
            .visual
            .as_deref()
            .or(missing.field.as_deref())
            .unwrap_or("?");
        return Err(OpError::not_found(format!(
            "no slicer '{label}' on any exported page of report '{}'",
            report.name
        )));
    }
    Ok(out)
}
