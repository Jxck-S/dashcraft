// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! `dashcraft merge` and `dashcraft merge-driver`: the three-way merge by
//! object of one project file (`merge.file`), and its git merge-driver form.
//!
//! ```text
//! dashcraft merge BASE OURS THEIRS [-o OUT] [--report FILE] [--path NAME] [--force]
//! dashcraft merge-driver %O %A %B [%P]      # merge.dashcraft.driver: the result goes into %A
//! ```
//!
//! Unlike the other subcommands, both follow git's merge-driver contract:
//! exit 0 when the merge is clean, 1 when conflicts are left (listed on
//! stderr), 2 on errors and usage errors. A file the driver cannot merge by
//! object (another kind of file, or a version that does not read) is merged
//! line by line with `git merge-file`, so git still gets a result in `%A`
//! with its usual conflict markers.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use pbi_ops::commands::merge::MergeFile;
use pbi_ops::{CallerKind, Ctx, OpError, Registry, Workspace};
use serde_json::{Value, json};

use crate::common::{Context, prog, with_stdout};
use crate::ops::path_param;

/// Exit code of a clean merge.
const EXIT_CLEAN: u8 = 0;
/// Exit code when conflicts are left, as git expects from a merge driver.
const EXIT_CONFLICTS: u8 = 1;
/// Exit code of errors and usage errors.
pub const EXIT_ERROR: u8 = 2;

#[derive(Debug, clap::Args)]
pub struct MergeArgs {
    /// The common ancestor's version.
    pub base: PathBuf,
    /// Our version: the result keeps its order and layout.
    pub ours: PathBuf,
    /// Their version.
    pub theirs: PathBuf,
    /// Write the merged file here (conflicts included) instead of stdout.
    #[arg(short, long, value_name = "OUT")]
    pub out: Option<PathBuf>,
    /// Write a JSON report of the merge and its conflicts here.
    #[arg(long, value_name = "FILE")]
    pub report: Option<PathBuf>,
    /// The file's name in the project, which picks the format (`*.tmdl`,
    /// `*.bim`, PBIR `report.json`, `pages.json`, `page.json`,
    /// `visual.json`, `bookmarks.json`, `*.bookmark.json`); default: OURS.
    #[arg(long, value_name = "NAME")]
    pub path: Option<String>,
    /// Replace existing OUT and report files.
    #[arg(long)]
    pub force: bool,
}

#[derive(Debug, clap::Args)]
pub struct MergeDriverArgs {
    /// git's %O: the common ancestor's version.
    pub base: PathBuf,
    /// git's %A: our version, replaced by the result.
    pub ours: PathBuf,
    /// git's %B: their version.
    pub theirs: PathBuf,
    /// git's %P: the file's name in the project, which picks the format
    /// (default: %A).
    pub path: Option<String>,
}

/// `dashcraft merge`.
pub fn merge(args: &MergeArgs, _ctx: &Context) -> ExitCode {
    finish(try_merge(args))
}

fn try_merge(args: &MergeArgs) -> anyhow::Result<u8> {
    let mut params = json!({
        "base": path_param(&args.base)?,
        "ours": path_param(&args.ours)?,
        "theirs": path_param(&args.theirs)?,
        "overwrite": args.force,
    });
    if let Some(out) = &args.out {
        params["out"] = json!(path_param(out)?);
    }
    if let Some(report) = &args.report {
        params["report"] = json!(path_param(report)?);
    }
    if let Some(path) = &args.path {
        params["path"] = json!(path);
    }
    let name = shown_name(args.path.as_deref(), &args.ours);
    let v = execute(params).map_err(|e| anyhow::anyhow!(e.message))?;
    if let Some(text) = v.get("text").and_then(Value::as_str) {
        with_stdout(|out| out.write_all(text.as_bytes()))?;
    }
    Ok(exit_of(&name, &v))
}

/// `dashcraft merge-driver %O %A %B [%P]`.
pub fn merge_driver(args: &MergeDriverArgs, _ctx: &Context) -> ExitCode {
    finish(try_merge_driver(args))
}

fn try_merge_driver(args: &MergeDriverArgs) -> anyhow::Result<u8> {
    let name = shown_name(args.path.as_deref(), &args.ours);
    let ours = path_param(&args.ours)?;
    let params = json!({
        "base": path_param(&args.base)?,
        "ours": ours,
        "theirs": path_param(&args.theirs)?,
        "path": args.path.as_deref().unwrap_or(ours),
        "out": ours,
        "overwrite": true,
    });
    match execute(params) {
        Ok(v) => Ok(exit_of(&name, &v)),
        Err(e) => {
            eprintln!("{}: {name}: {}; merging it line by line", prog(), e.message);
            line_merge(&args.base, &args.ours, &args.theirs)
        }
    }
}

/// Whether the process arguments name `merge` or `merge-driver` as the
/// subcommand, for the exit code of a usage error.
pub fn invoked() -> bool {
    std::env::args_os()
        .skip(1)
        .find(|a| !a.to_string_lossy().starts_with('-'))
        .is_some_and(|a| a == "merge" || a == "merge-driver")
}

fn shown_name(path: Option<&str>, ours: &Path) -> String {
    path.map_or_else(|| ours.display().to_string(), str::to_owned)
}

/// Runs `merge.file` on a one-command registry.
fn execute(params: Value) -> Result<Value, OpError> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| OpError::internal(format!("cannot start the async runtime: {e}")))?;
    let registry = Registry::new().with::<MergeFile>();
    let ws = Workspace::new();
    let ctx = Ctx::new(CallerKind::Cli);
    rt.block_on(registry.execute(&ws, "merge.file", params, &ctx))
}

/// Lists the conflicts of a `merge.file` result on stderr; the exit code.
fn exit_of(name: &str, v: &Value) -> u8 {
    let list = v
        .get("conflicts")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    for c in list {
        let field = |k: &str| c.get(k).and_then(Value::as_str).unwrap_or_default();
        let at = match (field("path"), field("property")) {
            ("", property) => property.to_owned(),
            (path, property) => format!("{path}: {property}"),
        };
        eprintln!("{}: CONFLICT (by object) in {name}: {at}", prog());
    }
    if list.is_empty() {
        EXIT_CLEAN
    } else {
        EXIT_CONFLICTS
    }
}

/// `git merge-file`: a line merge into `ours`, with git's conflict markers.
fn line_merge(base: &Path, ours: &Path, theirs: &Path) -> anyhow::Result<u8> {
    let status = Command::new("git")
        .args([
            "merge-file",
            "-L",
            "ours",
            "-L",
            "base",
            "-L",
            "theirs",
            "--",
        ])
        .args([ours, base, theirs])
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .status()
        .map_err(|e| anyhow::anyhow!("cannot run git merge-file: {e}"))?;
    // The number of conflicts (at most 127), negative on errors.
    match status.code() {
        Some(0) => Ok(EXIT_CLEAN),
        Some(1..=127) => Ok(EXIT_CONFLICTS),
        _ => anyhow::bail!("git merge-file failed ({status})"),
    }
}

fn finish(result: anyhow::Result<u8>) -> ExitCode {
    match result {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("{}: error: {e:#}", prog());
            ExitCode::from(EXIT_ERROR)
        }
    }
}
