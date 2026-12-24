//! `dashcraft analyze`: the Best Practice Analyzer (rules in
//! `crates/pbi-core/src/lint/RULES.md`); the `doc.open` and `model.analyze`
//! commands.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;

use pbi_ops::commands::analyze::{BpaFindingOut, ModelAnalyzeOut};
use serde_json::json;

use crate::common::{Context, ReadArgs, Status, print_json, with_stdout};
use crate::ops::{Ops, path_param, typed};

/// A finding severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Level {
    Error,
    Warning,
    Info,
}

impl Level {
    /// The `model.analyze` severity parameter.
    fn param(self) -> &'static str {
        match self {
            Level::Error => "error",
            Level::Warning => "warning",
            Level::Info => "info",
        }
    }
}

/// Lowest severity that makes `analyze` exit with code 2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, clap::ValueEnum)]
pub enum FailOn {
    #[default]
    Error,
    Warning,
    Info,
    /// Never: exit 0 whatever the findings.
    None,
}

#[derive(Debug, clap::Args)]
pub struct AnalyzeArgs {
    /// File or folder to analyze (PBIP, model folder, PBIX, PBIT, model.bim, …).
    pub path: PathBuf,
    /// A rule file (Best Practice Analyzer JSON) to run as well (repeatable); its rules
    /// replace built-in rules with the same ID.
    #[arg(long = "rules", value_name = "JSON")]
    pub rules: Vec<PathBuf>,
    /// Do not run the 71 built-in rules (only the --rules files).
    #[arg(long)]
    pub no_built_in: bool,
    /// Run only rules of this severity or worse.
    #[arg(long, value_enum, value_name = "SEVERITY")]
    pub min_severity: Option<Level>,
    /// Run only rules of this category (repeatable), e.g. `--category Performance`.
    #[arg(long = "category", value_name = "NAME")]
    pub categories: Vec<String>,
    /// Run only this rule (repeatable), e.g. `--rule AVOID_FLOATING_POINT_DATA_TYPES`.
    #[arg(long = "rule", value_name = "ID")]
    pub rule_ids: Vec<String>,
    /// Exit with code 2 on findings of this severity or worse (`none`: never).
    #[arg(long, value_enum, default_value_t = FailOn::Error)]
    pub fail_on: FailOn,
    /// Print JSON (`schemaVersion` 1) instead of text.
    #[arg(long)]
    pub json: bool,
    /// Pretty-print the JSON (implies --json).
    #[arg(long)]
    pub pretty: bool,
    #[command(flatten)]
    pub read: ReadArgs,
}

pub fn run(args: &AnalyzeArgs, ctx: &Context) -> anyhow::Result<Status> {
    let ops = Ops::new()?;
    let doc = ops.open(&args.path, &args.read)?;
    let rules = args
        .rules
        .iter()
        .map(|p| path_param(p))
        .collect::<anyhow::Result<Vec<_>>>()?;
    let mut params = json!({
        "docId": doc.doc_id,
        "rules": rules,
        "includeBuiltIn": !args.no_built_in,
        "categories": args.categories,
        "ruleIds": args.rule_ids,
        "failOn": match args.fail_on {
            FailOn::Warning => "warning",
            FailOn::Info => "info",
            FailOn::Error | FailOn::None => "error",
        },
    });
    if let Some(min) = args.min_severity {
        params["minSeverity"] = json!(min.param());
    }
    let value = ops.execute("model.analyze", params)?;
    let out: ModelAnalyzeOut = typed(&value)?;
    if args.json || args.pretty {
        print_json(&value, args.pretty)?;
    } else {
        with_stdout(|w| write_text(w, &out))?;
    }
    for invalid in &out.invalid_rules {
        ctx.warn(format!(
            "{}: rule #{} skipped: {}",
            invalid.source, invalid.index, invalid.reason
        ));
    }
    Ok(if out.ok || args.fail_on == FailOn::None {
        Status::Ok
    } else {
        Status::ErrorDiagnostics
    })
}

fn plural(n: usize, one: &str) -> String {
    if n == 1 {
        format!("{n} {one}")
    } else {
        format!("{n} {one}s")
    }
}

fn write_text(w: &mut dyn Write, out: &ModelAnalyzeOut) -> std::io::Result<()> {
    // Findings grouped by rule, worst severity first, in rule order.
    let mut by_rule: BTreeMap<(Reverse<u8>, usize, &str), Vec<&BpaFindingOut>> = BTreeMap::new();
    let order: BTreeMap<&str, usize> = out
        .rules
        .iter()
        .enumerate()
        .map(|(i, r)| (r.rule_id.as_str(), i))
        .collect();
    for f in &out.findings {
        let i = order.get(f.rule_id.as_str()).copied().unwrap_or(usize::MAX);
        by_rule
            .entry((Reverse(f.severity_level), i, f.rule_id.as_str()))
            .or_default()
            .push(f);
    }
    for ((_, _, rule_id), findings) in &by_rule {
        let Some(first) = findings.first() else {
            continue;
        };
        // Microsoft's rule names already start with `[Category]`.
        let name = &first.rule_name;
        if first.category.is_empty() || name.starts_with('[') {
            writeln!(w, "{} {rule_id} {name}", first.severity)?;
        } else {
            writeln!(
                w,
                "{} {rule_id} [{}] {name}",
                first.severity, first.category
            )?;
        }
        for f in findings {
            writeln!(w, "  {}: {}", f.object_type, f.object)?;
        }
    }
    if out.findings_omitted > 0 {
        writeln!(w, "({} more findings not shown)", out.findings_omitted)?;
    }
    let not_run: Vec<_> = out
        .rules
        .iter()
        .filter(|r| r.status != "evaluated")
        .collect();
    if !not_run.is_empty() {
        writeln!(w, "rules not fully evaluated:")?;
        for r in not_run {
            writeln!(
                w,
                "  {} {}: {}",
                r.status,
                r.rule_id,
                r.reason.as_deref().unwrap_or("")
            )?;
        }
    }
    let s = &out.summary;
    writeln!(
        w,
        "{}: {} ({} evaluated, {} partial, {} unsupported, {} skipped); {}, {}, {}",
        out.path,
        plural(s.rules, "rule"),
        s.evaluated,
        s.partial,
        s.unsupported,
        s.skipped,
        plural(s.errors, "error"),
        plural(s.warnings, "warning"),
        plural(s.infos, "info")
    )
}
