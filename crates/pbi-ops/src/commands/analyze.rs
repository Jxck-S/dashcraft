//! `model.analyze`: the Best Practice Analyzer (`pbi_core::lint::bpa`).

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use pbi_core::lint::bpa::{self, Analysis, InvalidRule, MAX_RULE_FILE_BYTES, Options, RuleSet};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::lint::SeverityParam;
use super::{BASE, SINCE_0_8_0, bounded, doc};
use crate::command::{Category, Command, CommandMeta};
use crate::ctx::Ctx;
use crate::error::OpError;
use crate::inspect_model::SCHEMA_VERSION;
use crate::resolve;
use crate::workspace::Workspace;

/// Most rule files one call reads.
const MAX_RULE_FILES: usize = 32;
/// Most findings one call returns.
const MAX_FINDINGS: usize = 100_000;

/// `model.analyze`.
#[derive(Debug)]
pub struct ModelAnalyze;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelAnalyzeParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// Rule files (Best Practice Analyzer JSON) to run, read under the path policy. A rule
    /// replaces an earlier one (built-in or from an earlier file) with the same id.
    #[serde(default)]
    pub rules: Vec<PathBuf>,
    /// Run the 71 built-in rules (default `true`).
    #[serde(default)]
    pub include_built_in: Option<bool>,
    /// Run only rules of at least this severity (default `info`: all; rule severities 1, 2 and
    /// 3 and above are `info`, `warning` and `error`).
    #[serde(default)]
    pub min_severity: Option<SeverityParam>,
    /// Run only rules of these categories (case-insensitive), e.g. `["Performance"]`.
    #[serde(default)]
    pub categories: Vec<String>,
    /// Run only these rule ids (case-insensitive).
    #[serde(default)]
    pub rule_ids: Vec<String>,
    /// Most findings returned (default 10000, at most 100000); the rest are counted in
    /// `findingsOmitted`.
    #[serde(default)]
    pub max_findings: Option<usize>,
    /// `ok` is `false` for findings at or above this severity (default `error`), as
    /// `dashcraft analyze --fail-on`.
    #[serde(default)]
    pub fail_on: Option<SeverityParam>,
}

/// Counts of the analysis.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AnalyzeSummaryOut {
    /// Rules run (after the filters).
    pub rules: usize,
    /// Rules evaluated on every object in their scope.
    pub evaluated: usize,
    /// Rules evaluated on some objects only (see `reason`).
    pub partial: usize,
    /// Rules not evaluated: an unsupported construct, property or scope (see `reason`).
    pub unsupported: usize,
    /// Rules not run: the model's compatibility level is below the rule's.
    pub skipped: usize,
    /// Findings, including those left out by `maxFindings`.
    pub findings: usize,
    pub errors: usize,
    pub warnings: usize,
    pub infos: usize,
}

/// One rule violation.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BpaFindingOut {
    /// The rule id, e.g. `AVOID_FLOATING_POINT_DATA_TYPES`.
    pub rule_id: String,
    pub rule_name: String,
    pub category: String,
    /// `error`, `warning` or `info`.
    pub severity: String,
    /// The rule's severity as in the rule file (1-5).
    pub severity_level: u8,
    /// The rule's description (what is wrong and how to fix it).
    pub description: String,
    /// The object's kind (`Measure`, `Data Column`, `Relationship`, …).
    pub object_type: String,
    /// The object, in DAX syntax where there is one (`'Sales'[Amount]`, `[Total]`).
    pub object: String,
    /// The object's own name.
    pub name: String,
    /// The table the object belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<String>,
}

/// How one rule went.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RuleOutcomeOut {
    pub rule_id: String,
    pub rule_name: String,
    pub category: String,
    /// `error`, `warning` or `info`.
    pub severity: String,
    pub severity_level: u8,
    /// `built-in` or the rule file it came from.
    pub source: String,
    /// `evaluated`, `partial`, `unsupported` or `skipped`.
    pub status: String,
    /// Objects the rule was evaluated on.
    pub objects: usize,
    pub findings: usize,
    /// Why the rule is `partial`, `unsupported` or `skipped`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The rule's expression, when it is `partial` or `unsupported`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expression: Option<String>,
    /// The rule's `FixExpression`, reported as is (never applied).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix_expression: Option<String>,
}

/// A rule file entry that is not a usable rule.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct InvalidRuleOut {
    /// The rule file.
    pub source: String,
    /// 0-based position in the file's rule list.
    pub index: usize,
    pub reason: String,
}

/// The `analyze --json` report (`schemaVersion` 1) plus `ok`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ModelAnalyzeOut {
    pub schema_version: u32,
    /// The document path as given.
    pub path: String,
    /// No finding at or above `failOn`.
    pub ok: bool,
    pub summary: AnalyzeSummaryOut,
    /// Findings in rule order, then object order.
    pub findings: Vec<BpaFindingOut>,
    /// Findings left out by `maxFindings`.
    pub findings_omitted: usize,
    /// Every rule run, with its status.
    pub rules: Vec<RuleOutcomeOut>,
    /// Rule file entries that could not be read (no ID, too long, not an object).
    pub invalid_rules: Vec<InvalidRuleOut>,
}

/// The BPA severity level of a severity parameter.
fn level(s: SeverityParam) -> u8 {
    match s {
        SeverityParam::Info => 1,
        SeverityParam::Warning => 2,
        SeverityParam::Error => 3,
    }
}

/// Reads a rule file under the path policy, at most [`MAX_RULE_FILE_BYTES`].
fn read_rule_file(ws: &Workspace, path: &Path) -> Result<RuleSet, OpError> {
    let resolved = ws.policy().resolve_read(path)?;
    let io_error = |e: std::io::Error| {
        let message = format!("cannot read rule file {}: {e}", path.display());
        match e.kind() {
            std::io::ErrorKind::NotFound => OpError::not_found(message),
            std::io::ErrorKind::PermissionDenied => OpError::path_denied(message),
            _ => OpError::io(message),
        }
    };
    let limit = u64::try_from(MAX_RULE_FILE_BYTES)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    let mut bytes = Vec::new();
    match &resolved.confined {
        Some(c) => c
            .root
            .open(&c.rel)
            .and_then(|f| f.take(limit).read_to_end(&mut bytes))
            .map_err(io_error)?,
        None => std::fs::File::open(&resolved.path)
            .and_then(|f| f.take(limit).read_to_end(&mut bytes))
            .map_err(io_error)?,
    };
    if bytes.len() > MAX_RULE_FILE_BYTES {
        return Err(OpError::invalid_params(format!(
            "rule file {} is larger than {MAX_RULE_FILE_BYTES} bytes",
            path.display()
        )));
    }
    let text = String::from_utf8(bytes).map_err(|_| {
        OpError::invalid_params(format!("rule file {} is not UTF-8", path.display()))
    })?;
    bpa::parse_rules(&text, &path.display().to_string())
        .map_err(|e| OpError::invalid_params(format!("rule file {}: {e}", path.display())))
}

fn output(
    path: String,
    analysis: &Analysis,
    invalid: Vec<InvalidRule>,
    fail_on: u8,
) -> ModelAnalyzeOut {
    let s = analysis.summary();
    ModelAnalyzeOut {
        schema_version: SCHEMA_VERSION,
        path,
        ok: !analysis.fails(fail_on),
        summary: AnalyzeSummaryOut {
            rules: s.rules,
            evaluated: s.evaluated,
            partial: s.partial,
            unsupported: s.unsupported,
            skipped: s.skipped,
            findings: s.findings,
            errors: s.errors,
            warnings: s.warnings,
            infos: s.infos,
        },
        findings: analysis
            .findings
            .iter()
            .map(|f| BpaFindingOut {
                rule_id: f.rule_id.clone(),
                rule_name: f.rule_name.clone(),
                category: f.category.clone(),
                severity: f.severity.to_owned(),
                severity_level: f.severity_level,
                description: f.description.clone(),
                object_type: f.object_type.clone(),
                object: f.object.clone(),
                name: f.name.clone(),
                table: f.table.clone(),
            })
            .collect(),
        findings_omitted: analysis.findings_omitted,
        rules: analysis
            .rules
            .iter()
            .map(|r| RuleOutcomeOut {
                rule_id: r.rule_id.clone(),
                rule_name: r.rule_name.clone(),
                category: r.category.clone(),
                severity: r.severity.to_owned(),
                severity_level: r.severity_level,
                source: r.source.clone(),
                status: r.status.as_str().to_owned(),
                objects: r.objects,
                findings: r.findings,
                reason: r.reason.clone(),
                expression: r.expression.clone(),
                fix_expression: r.fix_expression.clone(),
            })
            .collect(),
        invalid_rules: invalid
            .into_iter()
            .map(|i| InvalidRuleOut {
                source: i.source,
                index: i.index,
                reason: i.reason,
            })
            .collect(),
    }
}

impl Command for ModelAnalyze {
    type Params = ModelAnalyzeParams;
    type Output = ModelAnalyzeOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.analyze",
            title: "Best Practice Analyzer",
            summary: "Runs Best Practice Analyzer rules (the 71 built-in rules and rule files) on the model as edited; rules the interpreter cannot evaluate are reported, not skipped.",
            category: Category::Lint,
            since: SINCE_0_8_0,
            examples: &[
                ("Built-in rules", r#"{"docId": "d1"}"#),
                (
                    "Warnings and worse, performance rules only",
                    r#"{"docId": "d1", "minSeverity": "warning", "categories": ["Performance"]}"#,
                ),
                (
                    "Own rules instead of the built-in ones",
                    r#"{"docId": "d1", "rules": ["rules/team-rules.json"], "includeBuiltIn": false, "failOn": "warning"}"#,
                ),
            ],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &p.doc_id)?;
        resolve::require_model(&entry)?;
        bounded("rules", p.rules.len(), MAX_RULE_FILES)?;
        let max_findings = bounded(
            "maxFindings",
            p.max_findings.unwrap_or(bpa::DEFAULT_MAX_FINDINGS),
            MAX_FINDINGS,
        )?;
        let mut sets = Vec::new();
        if p.include_built_in.unwrap_or(true) {
            sets.push(bpa::built_in_rules());
        }
        for path in &p.rules {
            sets.push(read_rule_file(ws, path)?);
        }
        let RuleSet { rules, invalid } = bpa::merge_rules(sets);
        // Set when the call is cancelled, or when this future is dropped (the registry drops
        // it on cancellation): the analysis thread then stops at its next step.
        let stop = StopOnDrop(Arc::new(AtomicBool::new(false)));
        let opts = Options {
            rule_ids: (!p.rule_ids.is_empty()).then(|| p.rule_ids.clone()),
            categories: (!p.categories.is_empty()).then(|| p.categories.clone()),
            severity_min: p.min_severity.map_or(1, level),
            max_findings,
            cancel: Some(stop.0.clone()),
        };
        // The document as edited so far (not the file on disk).
        let document = entry.session().document();
        let task = tokio::task::spawn_blocking(move || {
            document
                .model
                .as_ref()
                .map(|model| bpa::analyze(model, &rules, &opts))
                .unwrap_or_default()
        });
        let analysis = tokio::select! {
            biased;
            () = ctx.cancel_token().cancelled() => return Err(OpError::cancelled()),
            r = task => r?,
        };
        if analysis.cancelled {
            return Err(OpError::cancelled());
        }
        let fail_on = level(p.fail_on.unwrap_or(SeverityParam::Error));
        Ok(output(entry.shown_path(), &analysis, invalid, fail_on))
    }
}

/// Sets its flag when dropped.
struct StopOnDrop(Arc<AtomicBool>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}
