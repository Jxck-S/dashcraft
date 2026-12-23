// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! `merge.file`: the three-way merge by object of one PBIP project file, as
//! git's merge driver calls it (`dashcraft merge-driver %O %A %B %P`).
//!
//! The format comes from the file's name (`path`, else `ours`'): git hands
//! its driver temporary copies, so the caller passes the real name. A
//! `.tmdl` file merges on its syntax tree, `model.bim` and PBIR JSON files
//! as JSON ([`pbi_core::merge`]). Nothing is written without `out` or
//! `report`.

use std::io::Read as _;
use std::path::{Path, PathBuf};

use pbi_core::{FileMerge, MergeConflict, MergeKind, merge_file};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{BASE, SINCE_0_8_0};
use crate::command::{Category, Command, CommandMeta};
use crate::ctx::Ctx;
use crate::error::OpError;
use crate::files::{OutputTarget, check_output};
use crate::path_policy::PathPolicy;
use crate::workspace::Workspace;

/// Largest version read (each of the three).
const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// `merge.file`.
#[derive(Debug)]
pub struct MergeFile;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MergeFileParams {
    /// The common ancestor's version (git's `%O`).
    pub base: PathBuf,
    /// Our version (git's `%A`): the result keeps its order and layout.
    pub ours: PathBuf,
    /// Their version (git's `%B`).
    pub theirs: PathBuf,
    /// The file's name in the project (git's `%P`), which picks the format:
    /// `*.tmdl`, `*.bim`, PBIR `report.json`, `pages.json`, `page.json`,
    /// `visual.json`, `bookmarks.json`, `*.bookmark.json`. Default: `ours`.
    #[serde(default)]
    pub path: Option<String>,
    /// Write the merged file here (conflicts included); without it the
    /// merged text is returned in `text`.
    #[serde(default)]
    pub out: Option<PathBuf>,
    /// Write a JSON report of the merge and its conflicts here.
    #[serde(default)]
    pub report: Option<PathBuf>,
    /// Replace an existing `out` or `report` file (a merge driver writes
    /// over `ours`).
    #[serde(default)]
    pub overwrite: bool,
}

/// How the file was merged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum MergeFileKind {
    /// A `.tmdl` file, merged on its syntax tree.
    Tmdl,
    /// `model.bim`, merged as JSON.
    Tmsl,
    /// A PBIR JSON file.
    Pbir,
}

impl From<MergeKind> for MergeFileKind {
    fn from(k: MergeKind) -> Self {
        match k {
            MergeKind::Tmdl => MergeFileKind::Tmdl,
            MergeKind::Tmsl => MergeFileKind::Tmsl,
            MergeKind::Pbir => MergeFileKind::Pbir,
        }
    }
}

/// One value both sides changed in different ways.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MergeConflictOut {
    /// The object: `table Sales / measure Total` (TMDL),
    /// `model.tables[Sales].measures[Total]` (JSON); empty at the top.
    pub path: String,
    /// The property, e.g. `expression`; `object` when one side deleted the
    /// object and the other changed it.
    pub property: String,
    /// The three values (JSON values in JSON files, text in TMDL; long ones
    /// summarized); `null` where a side has none.
    pub base: Option<Value>,
    pub ours: Option<Value>,
    pub theirs: Option<Value>,
}

impl From<MergeConflict> for MergeConflictOut {
    fn from(c: MergeConflict) -> Self {
        Self {
            path: c.path,
            property: c.property,
            base: c.base,
            ours: c.ours,
            theirs: c.theirs,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MergeFileOut {
    pub kind: MergeFileKind,
    /// No conflicts: the merged file is final.
    pub clean: bool,
    /// The values both sides changed differently. The merged file keeps
    /// ours' value, with git's conflict markers around a TMDL expression or
    /// description.
    pub conflicts: Vec<MergeConflictOut>,
    /// The merged file is ours' byte for byte.
    pub equals_ours: bool,
    /// The merged text, when no `out` was given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The written merged file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub out: Option<String>,
    /// The written report.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<String>,
}

impl Command for MergeFile {
    type Params = MergeFileParams;
    type Output = MergeFileOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "merge.file",
            title: "Merge a project file by object",
            summary: "Three-way merge of one PBIP file (.tmdl, model.bim, PBIR JSON) by object, as a git merge driver; lists the conflicts.",
            category: Category::Workspace,
            writes_files: true,
            since: SINCE_0_8_0,
            examples: &[
                (
                    "Merged text and conflicts, inline",
                    r#"{"base": "target/tmp/merge/base.tmdl", "ours": "target/tmp/merge/ours.tmdl", "theirs": "target/tmp/merge/theirs.tmdl", "path": "AcmeOutfitters.SemanticModel/definition/tables/Orders.tmdl"}"#,
                ),
                (
                    "As git's merge driver: over ours, with a report",
                    r#"{"base": "target/tmp/merge/base.json", "ours": "target/tmp/merge/ours.json", "theirs": "target/tmp/merge/theirs.json", "path": "Acme Outfitters - Overview.Report/definition/pages/pages.json", "out": "target/tmp/merge/ours.json", "report": "target/tmp/merge/report.json", "overwrite": true}"#,
                ),
            ],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, _ctx: &Ctx) -> Result<Self::Output, OpError> {
        if p.out.as_ref().is_some_and(|o| o.as_os_str().is_empty()) {
            return Err(OpError::invalid_params(
                "`out` is empty: give the file to write, or leave it out",
            ));
        }
        let name = p
            .path
            .clone()
            .unwrap_or_else(|| p.ours.to_string_lossy().into_owned());
        if pbi_core::merge_kind(&name).is_none() {
            return Err(merge_error(
                &name,
                &pbi_core::MergeError::NotMergeable { name: name.clone() },
            ));
        }
        let policy = ws.policy().clone();
        let out = p
            .out
            .as_deref()
            .map(|path| check_output(&policy, path, p.overwrite))
            .transpose()?;
        let report = p
            .report
            .as_deref()
            .map(|path| check_output(&policy, path, p.overwrite))
            .transpose()?;
        tokio::task::spawn_blocking(move || run_merge(&policy, &p, &name, out, report)).await?
    }
}

fn run_merge(
    policy: &PathPolicy,
    p: &MergeFileParams,
    name: &str,
    out: Option<OutputTarget>,
    report: Option<OutputTarget>,
) -> Result<MergeFileOut, OpError> {
    let base = read_version(policy, "base", &p.base)?;
    let ours = read_version(policy, "ours", &p.ours)?;
    let theirs = read_version(policy, "theirs", &p.theirs)?;
    let FileMerge {
        kind,
        text,
        conflicts,
        equals_ours,
    } = merge_file(name, &base, &ours, &theirs).map_err(|e| merge_error(name, &e))?;
    let kind = MergeFileKind::from(kind);
    let conflicts: Vec<MergeConflictOut> = conflicts.into_iter().map(Into::into).collect();
    let clean = conflicts.is_empty();
    let mut result = MergeFileOut {
        kind,
        clean,
        conflicts,
        equals_ours,
        text: None,
        out: None,
        report: None,
    };
    if let Some(target) = report {
        let doc = json!({
            "path": name,
            "base": p.base.display().to_string(),
            "ours": p.ours.display().to_string(),
            "theirs": p.theirs.display().to_string(),
            "kind": kind,
            "clean": clean,
            "conflicts": result.conflicts,
        });
        let mut bytes = serde_json::to_vec_pretty(&doc)
            .map_err(|e| OpError::internal(format!("cannot write the merge report: {e}")))?;
        bytes.push(b'\n');
        target.write_bytes(p.overwrite, &bytes)?;
        result.report = Some(target.path().to_string_lossy().into_owned());
    }
    match out {
        Some(target) => {
            target.write_bytes(p.overwrite, text.as_bytes())?;
            result.out = Some(target.path().to_string_lossy().into_owned());
        }
        None => result.text = Some(text),
    }
    Ok(result)
}

fn merge_error(name: &str, e: &pbi_core::MergeError) -> OpError {
    match e {
        pbi_core::MergeError::NotMergeable { .. } => OpError::unsupported(e.to_string()),
        _ => OpError::unsupported(format!("cannot merge {name} by object: {e}")),
    }
}

/// One version's text: through the path policy, at most [`MAX_BYTES`],
/// UTF-8.
fn read_version(policy: &PathPolicy, side: &str, path: &Path) -> Result<String, OpError> {
    let resolved = policy.resolve_read(path)?;
    let fail = |e: std::io::Error| OpError::io(format!("{side} {}: {e}", path.display()));
    let reader: Box<dyn std::io::Read> = match &resolved.confined {
        Some(c) => Box::new(c.root.open(&c.rel).map_err(fail)?),
        None => Box::new(std::fs::File::open(&resolved.path).map_err(fail)?),
    };
    let mut bytes = Vec::new();
    reader
        .take(MAX_BYTES.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(fail)?;
    if u64::try_from(bytes.len()).map_or(true, |n| n > MAX_BYTES) {
        return Err(OpError::invalid_params(format!(
            "{side} {} is larger than {MAX_BYTES} bytes",
            path.display()
        )));
    }
    String::from_utf8(bytes)
        .map_err(|_| OpError::invalid_params(format!("{side} {}: not UTF-8 text", path.display())))
}
