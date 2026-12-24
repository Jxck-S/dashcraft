//! `dashcraft convert`: writes an input as a PBIP project (TMDL + PBIR), a
//! PBIT template or a PBIX (through the `convert.pbix` command).

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, anyhow, bail};
use pbi_core::{OpenedDocument, SaveOptions, export_pbit, save_as_pbip};
use pbi_model::{Diagnostic, Severity, names_eq};
use pbi_ops::commands::export::ConvertPbixOut;
use serde_json::json;

use crate::common::{Context, ReadArgs, Status, open_document};
use crate::ops::{Ops, path_param, typed};

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Target {
    /// PBIP project folder: `.pbip`, `*.SemanticModel` (TMDL) and
    /// `*.Report` (PBIR) folders.
    Pbip,
    /// PBIT template file: model schema and one report, no data.
    Pbit,
    /// PBIX file with one report: a PBIX input repacked around its
    /// unchanged data model, or a thin report with --thin-connection and
    /// --thin-model.
    Pbix,
}

#[derive(Debug, clap::Args)]
pub struct ConvertArgs {
    /// File or folder to convert.
    pub path: PathBuf,
    /// Output format.
    #[arg(long, value_enum)]
    pub to: Target,
    /// Output folder (--to pbip) or file (--to pbit, --to pbix).
    #[arg(long, short)]
    pub out: PathBuf,
    /// Write into a non-empty output folder (files with the same paths are
    /// replaced) or overwrite an existing output file.
    #[arg(long)]
    pub force: bool,
    /// --to pbit or pbix: name of the report to include (the file holds one
    /// report; default: the first).
    #[arg(long, value_name = "NAME")]
    pub report: Option<String>,
    /// --to pbix: write a thin report connected to the published semantic
    /// model in this workspace (`powerbi://…`); needs --thin-model.
    #[arg(long, value_name = "URL", requires = "thin_model")]
    pub thin_connection: Option<String>,
    /// --to pbix: the published semantic model's name; needs
    /// --thin-connection.
    #[arg(long, value_name = "NAME", requires = "thin_connection")]
    pub thin_model: Option<String>,
    #[command(flatten)]
    pub read: ReadArgs,
}

pub fn run(args: &ConvertArgs, ctx: &Context) -> anyhow::Result<Status> {
    if args.report.is_some() && args.to == Target::Pbip {
        bail!("--report only applies to --to pbit and --to pbix");
    }
    if args.thin_connection.is_some() && args.to != Target::Pbix {
        bail!("--thin-connection and --thin-model only apply to --to pbix");
    }
    check_output(&args.out, args.to, args.force)?;
    let pbit = match args.to {
        Target::Pbix => return pbix(args, ctx),
        Target::Pbit => true,
        Target::Pbip => false,
    };
    let mut opened = open_document(&args.path, &args.read.open_options())?;
    let out = &args.out;
    if pbit {
        select_report(&mut opened, args.report.as_deref(), ctx)?;
        if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)
                .with_context(|| format!("cannot create {}", parent.display()))?;
        }
        export_pbit(&opened, out)
            .map_err(|e| anyhow!(e).context(format!("cannot write {}", out.display())))?;
        ctx.note(format!("wrote PBIT to {}", out.display()));
    } else {
        save_as_pbip(
            &opened,
            out,
            &SaveOptions {
                overwrite: args.force,
            },
        )
        .map_err(|e| anyhow!(e).context(format!("cannot write {}", out.display())))?;
        ctx.note(format!("wrote PBIP project to {}", out.display()));
    }
    print_diagnostics(&opened.document.diagnostics, ctx);
    Ok(Status::of(&opened.document))
}

/// `--to pbix`: `doc.open` then `convert.pbix` through the registry.
fn pbix(args: &ConvertArgs, ctx: &Context) -> anyhow::Result<Status> {
    let out = &args.out;
    let ops = Ops::convert()?;
    let summary = ops.open(&args.path, &args.read)?;
    if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    let mut params = json!({
        "docId": summary.doc_id,
        "outPath": path_param(out)?,
        "overwrite": args.force,
    });
    if let Some(report) = &args.report {
        params["report"] = json!(report);
    }
    if let (Some(connection), Some(model)) = (&args.thin_connection, &args.thin_model) {
        params["mode"] = json!("thin");
        params["connection"] = json!(connection);
        params["model"] = json!(model);
    }
    let written: ConvertPbixOut = typed(
        &ops.execute("convert.pbix", params)
            .map_err(|e| e.context(format!("cannot write {}", out.display())))?,
    )?;
    if args.report.is_none() && !written.omitted_reports.is_empty() {
        let names = std::iter::once(&written.report)
            .chain(&written.omitted_reports)
            .map(|n| format!("'{n}'"))
            .collect::<Vec<_>>()
            .join(", ");
        ctx.warn(format!(
            "a PBIX holds one report; writing '{}' (choose with --report; reports: {names})",
            written.report
        ));
    }
    ctx.note(format!("wrote PBIX to {}", out.display()));
    let document = ops.document(&summary.doc_id)?;
    print_diagnostics(&document.diagnostics, ctx);
    Ok(Status::of(&document))
}

/// Prints error and warning diagnostics of the input.
fn print_diagnostics(diagnostics: &[Diagnostic], ctx: &Context) {
    for d in diagnostics {
        let origin = d
            .origin
            .as_ref()
            .map(|o| format!(" ({o})"))
            .unwrap_or_default();
        match d.severity {
            Severity::Error => ctx.note(format!("error: {} {}{origin}", d.code, d.message)),
            Severity::Warning => ctx.warn(format!("{} {}{origin}", d.code, d.message)),
            Severity::Info => {}
        }
    }
}

/// Refuses to replace existing, non-empty outputs unless `force`.
fn check_output(out: &Path, to: Target, force: bool) -> anyhow::Result<()> {
    let Ok(meta) = out.metadata() else {
        return Ok(());
    };
    match to {
        Target::Pbip => {
            if !meta.is_dir() {
                bail!("{} exists and is not a folder", out.display());
            }
            let mut entries =
                fs::read_dir(out).with_context(|| format!("cannot read {}", out.display()))?;
            if entries.next().is_some() && !force {
                bail!(
                    "{} is not empty; use --force to write into it",
                    out.display()
                );
            }
        }
        Target::Pbit | Target::Pbix => {
            if meta.is_dir() {
                let to = if to == Target::Pbit { "pbit" } else { "pbix" };
                bail!("{} is a folder; --to {to} writes a file", out.display());
            }
            if meta.len() > 0 && !force {
                bail!(
                    "{} already exists; use --force to overwrite it",
                    out.display()
                );
            }
        }
    }
    Ok(())
}

/// Moves the requested report first: a PBIT holds the first report only.
fn select_report(
    opened: &mut OpenedDocument,
    name: Option<&str>,
    ctx: &Context,
) -> anyhow::Result<()> {
    let reports = &opened.document.reports;
    if reports.len() != opened.report_sources.len() {
        bail!("internal error: reports and report sources are not aligned");
    }
    let names = || {
        reports
            .iter()
            .map(|r| format!("'{}'", r.name))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let index = match name {
        Some(name) => reports
            .iter()
            .position(|r| names_eq(&r.name, name))
            .ok_or_else(|| anyhow!("no report named '{name}'; reports: {}", names()))?,
        None => {
            if reports.len() > 1 {
                ctx.warn(format!(
                    "a PBIT holds one report; writing '{}' (choose with --report; reports: {})",
                    reports[0].name,
                    names()
                ));
            }
            0
        }
    };
    if index > 0 {
        let report = opened.document.reports.remove(index);
        opened.document.reports.insert(0, report);
        let source = opened.report_sources.remove(index);
        opened.report_sources.insert(0, source);
    }
    Ok(())
}
