// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
//! Best Practice Analyzer: model checks written as rules.
//!
//! Rules come in the Best Practice Analyzer JSON format: an array of rules whose `Expression`
//! is a Dynamic LINQ predicate over Tabular-Object-Model-like objects (tables, columns,
//! measures, relationships, …). [`linq`] parses the predicate and [`eval`] interprets it against
//! a view of the [`Model`] ([`objects`]); DAX references, tokens and types come from `pbi-dax`.
//!
//! The built-in rule set is Microsoft's `BPARules.json` (MIT, unmodified under `rules/`, see
//! `rules/SOURCE.txt`). Callers add their own rule files in the same format.
//!
//! A construct or property the interpreter does not know makes the rule `unsupported` (or
//! `partial` when only some objects fail) with the reason and the expression, never a silent
//! "no violation". Everything is bounded: rule-file size, rule count, expression length, parse
//! depth, regular-expression size and steps, evaluation steps and materialized bytes per object
//! and per rule, string and list sizes. An analysis runs on its own thread with an
//! [`ANALYSIS_STACK`] stack, so the deepest expression accepted fits whatever thread calls it.
//! See `../RULES.md` ("Best Practice Analyzer").

mod eval;
mod linq;
mod objects;
mod regex;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_constructs;
#[cfg(test)]
mod tests_default;
mod tokens;

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use pbi_model::Model;
use serde::Serialize;
use serde_json::Value;

/// Microsoft's best-practice rules (`BestPracticeRules/BPARules.json` of
/// microsoft/Analysis-Services, MIT), unmodified.
pub const BUILT_IN_RULES_JSON: &str = include_str!("rules/BPARules.json");

/// The source name of [`built_in_rules`].
pub const BUILT_IN_SOURCE: &str = "built-in";

/// Largest rule file read, in bytes.
pub const MAX_RULE_FILE_BYTES: usize = 16 * 1024 * 1024;
/// Most rules read from one rule file.
pub const MAX_RULES: usize = 10_000;
/// Longest rule expression accepted, in bytes.
pub const MAX_EXPRESSION_BYTES: usize = 64 * 1024;
/// Default cap on the findings returned by one analysis.
pub const DEFAULT_MAX_FINDINGS: usize = 10_000;

/// Why a rule file could not be read at all.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RuleFileError {
    #[error("the rule file has {size} bytes; at most {MAX_RULE_FILE_BYTES} are read")]
    TooLarge { size: usize },
    #[error("the rule file is not JSON: {0}")]
    Json(String),
    #[error("a rule file is a JSON array of rules (or an object with a `rules` array)")]
    NotRuleList,
    #[error("the rule file has {count} rules; at most {MAX_RULES} are read")]
    TooManyRules { count: usize },
}

/// One rule of a rule file.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub id: String,
    pub name: String,
    pub category: String,
    pub description: String,
    /// 1 (information) to 5, as in the rule file (most files use 1-3).
    pub severity: u8,
    /// Comma-separated object kinds (`Measure, CalculatedColumn`).
    pub scope: String,
    pub expression: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix_expression: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compatibility_level: Option<u32>,
    /// Where the rule comes from: [`BUILT_IN_SOURCE`] or the rule file's path.
    pub source: String,
}

/// An entry of a rule file that is not a usable rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InvalidRule {
    /// The rule file (as given to [`parse_rules`]).
    pub source: String,
    /// 0-based position in the file's rule list.
    pub index: usize,
    pub reason: String,
}

/// A rule file as read: the usable rules and the entries that could not be read.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct RuleSet {
    pub rules: Vec<Rule>,
    pub invalid: Vec<InvalidRule>,
}

/// The built-in rule set ([`BUILT_IN_RULES_JSON`]).
#[must_use]
pub fn built_in_rules() -> RuleSet {
    parse_rules(BUILT_IN_RULES_JSON, BUILT_IN_SOURCE).unwrap_or_default()
}

/// Combines rule sets in order: a rule replaces an earlier one with the same id
/// (case-insensitive), so a rule file can override a built-in rule.
#[must_use]
pub fn merge_rules(sets: impl IntoIterator<Item = RuleSet>) -> RuleSet {
    let mut out = RuleSet::default();
    let mut index: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for set in sets {
        for rule in set.rules {
            let key = rule.id.to_ascii_lowercase();
            match index.get(&key).and_then(|&i| out.rules.get_mut(i)) {
                Some(slot) => *slot = rule,
                None => {
                    index.insert(key, out.rules.len());
                    out.rules.push(rule);
                }
            }
        }
        out.invalid.extend(set.invalid);
    }
    out
}

/// Reads a rule file: a JSON array of rule objects (`{"rules": [...]}` is accepted too).
/// Property names are matched case-insensitively. `source` names the file in the results.
pub fn parse_rules(text: &str, source: &str) -> Result<RuleSet, RuleFileError> {
    if text.len() > MAX_RULE_FILE_BYTES {
        return Err(RuleFileError::TooLarge { size: text.len() });
    }
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let v: Value = serde_json::from_str(text).map_err(|e| RuleFileError::Json(e.to_string()))?;
    parse_rules_value(&v, source)
}

/// [`parse_rules`] on parsed JSON.
pub fn parse_rules_value(v: &Value, source: &str) -> Result<RuleSet, RuleFileError> {
    let list = match v {
        Value::Array(a) => a,
        Value::Object(o) => match o.iter().find(|(k, _)| k.eq_ignore_ascii_case("rules")) {
            Some((_, Value::Array(a))) => a,
            _ => return Err(RuleFileError::NotRuleList),
        },
        _ => return Err(RuleFileError::NotRuleList),
    };
    if list.len() > MAX_RULES {
        return Err(RuleFileError::TooManyRules { count: list.len() });
    }
    let mut set = RuleSet::default();
    for (index, item) in list.iter().enumerate() {
        match read_rule(item, source) {
            Ok(r) => set.rules.push(r),
            Err(reason) => set.invalid.push(InvalidRule {
                source: source.to_owned(),
                index,
                reason,
            }),
        }
    }
    Ok(set)
}

fn field<'a>(o: &'a serde_json::Map<String, Value>, key: &str) -> Option<&'a Value> {
    o.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v)
}

fn text_field(o: &serde_json::Map<String, Value>, key: &str) -> Option<String> {
    match field(o, key)? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn read_rule(v: &Value, source: &str) -> Result<Rule, String> {
    let Value::Object(o) = v else {
        return Err("a rule is a JSON object".into());
    };
    let id = text_field(o, "ID")
        .filter(|s| !s.trim().is_empty())
        .ok_or("the rule has no ID")?;
    let expression = text_field(o, "Expression").unwrap_or_default();
    if expression.len() > MAX_EXPRESSION_BYTES {
        return Err(format!(
            "rule {id}: the expression is longer than {MAX_EXPRESSION_BYTES} bytes"
        ));
    }
    let severity = match field(o, "Severity") {
        Some(Value::Number(n)) => n
            .as_u64()
            .map_or(1, |x| u8::try_from(x.clamp(1, 5)).unwrap_or(1)),
        Some(Value::String(s)) => severity_from_text(s).unwrap_or(1),
        _ => 1,
    };
    let compatibility_level = match field(o, "CompatibilityLevel") {
        Some(Value::Number(n)) => n.as_u64().and_then(|x| u32::try_from(x).ok()),
        Some(Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    };
    Ok(Rule {
        name: text_field(o, "Name").unwrap_or_else(|| id.clone()),
        category: text_field(o, "Category").unwrap_or_default(),
        description: text_field(o, "Description").unwrap_or_default(),
        severity,
        scope: text_field(o, "Scope").unwrap_or_default(),
        expression,
        fix_expression: text_field(o, "FixExpression").filter(|s| !s.trim().is_empty()),
        compatibility_level,
        source: source.to_owned(),
        id,
    })
}

/// Parses a severity: a number 1-5, or `info`/`information`/`low` (1), `warning`/`medium` (2),
/// `error`/`high` (3).
#[must_use]
pub fn severity_from_text(s: &str) -> Option<u8> {
    let s = s.trim().to_ascii_lowercase();
    if let Ok(n) = s.parse::<u8>() {
        return (1..=5).contains(&n).then_some(n);
    }
    match s.as_str() {
        "info" | "information" | "low" => Some(1),
        "warning" | "medium" => Some(2),
        "error" | "high" => Some(3),
        _ => None,
    }
}

/// The name of a severity level: 1 `info`, 2 `warning`, 3 and above `error`.
#[must_use]
pub fn severity_name(level: u8) -> &'static str {
    match level {
        0 | 1 => "info",
        2 => "warning",
        _ => "error",
    }
}

/// What to run and how much to return.
#[derive(Debug, Clone)]
pub struct Options {
    /// Only these rule ids (case-insensitive); `None`: every rule.
    pub rule_ids: Option<Vec<String>>,
    /// Only rules of these categories (case-insensitive); `None`: every category.
    pub categories: Option<Vec<String>>,
    /// Lowest severity run and reported (1-5).
    pub severity_min: u8,
    /// Most findings returned; the rest are counted in [`Analysis::findings_omitted`].
    pub max_findings: usize,
    /// Set (from another thread) to stop the analysis: the rule running stops at its next
    /// evaluation step, the rules after it do not run, and [`Analysis::cancelled`] is set.
    pub cancel: Option<Arc<AtomicBool>>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            rule_ids: None,
            categories: None,
            severity_min: 1,
            max_findings: DEFAULT_MAX_FINDINGS,
            cancel: None,
        }
    }
}

/// One rule violation.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub rule_id: String,
    pub rule_name: String,
    pub category: String,
    /// `info`, `warning` or `error`.
    pub severity: &'static str,
    /// 1-5, as in the rule file.
    pub severity_level: u8,
    /// The rule's description (what is wrong and how to fix it).
    pub description: String,
    /// The object's kind (`Measure`, `Calculated Column`, `Relationship`, …).
    pub object_type: String,
    /// The object, in DAX syntax where there is one (`'Sales'[Amount]`, `[Total]`).
    pub object: String,
    /// The object's own name.
    pub name: String,
    /// The table the object belongs to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub table: Option<String>,
}

/// How far a rule could be evaluated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RuleStatus {
    /// Evaluated on every object in scope.
    Evaluated,
    /// Evaluated on some objects; the others hit something unsupported, so findings on them
    /// may be missing.
    Partial,
    /// Not evaluated: the expression or its scope uses something the interpreter does not
    /// support (or does not parse).
    Unsupported,
    /// Not run: the model's compatibility level is below the rule's.
    Skipped,
}

impl RuleStatus {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            RuleStatus::Evaluated => "evaluated",
            RuleStatus::Partial => "partial",
            RuleStatus::Unsupported => "unsupported",
            RuleStatus::Skipped => "skipped",
        }
    }
}

/// How one rule went.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleOutcome {
    pub rule_id: String,
    pub rule_name: String,
    pub category: String,
    pub severity: &'static str,
    pub severity_level: u8,
    /// [`BUILT_IN_SOURCE`] or the rule file it came from.
    pub source: String,
    pub status: RuleStatus,
    /// Objects the rule was evaluated on.
    pub objects: usize,
    pub findings: usize,
    /// Why the rule is `partial`, `unsupported` or `skipped`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The rule's expression, when it is `partial` or `unsupported`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expression: Option<String>,
    /// The rule's `FixExpression`, reported as is (never applied).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix_expression: Option<String>,
}

/// Counts of an [`Analysis`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisSummary {
    /// Rules run (after the filters).
    pub rules: usize,
    pub evaluated: usize,
    pub partial: usize,
    pub unsupported: usize,
    pub skipped: usize,
    /// Findings, including those left out by `max_findings`.
    pub findings: usize,
    pub errors: usize,
    pub warnings: usize,
    pub infos: usize,
}

/// The result of [`analyze`].
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Analysis {
    pub rules: Vec<RuleOutcome>,
    pub findings: Vec<Finding>,
    /// Findings left out by `max_findings`.
    pub findings_omitted: usize,
    /// The analysis was cancelled ([`Options::cancel`]): the outcomes are incomplete.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cancelled: bool,
}

impl Analysis {
    fn push(&mut self, f: Finding, max: usize) {
        if self.findings.len() < max {
            self.findings.push(f);
        } else {
            self.findings_omitted = self.findings_omitted.saturating_add(1);
        }
    }

    /// Counts per rule status and per finding severity (including the findings left out by
    /// `max_findings`).
    #[must_use]
    pub fn summary(&self) -> AnalysisSummary {
        let mut s = AnalysisSummary {
            rules: self.rules.len(),
            findings: self.findings.len().saturating_add(self.findings_omitted),
            ..AnalysisSummary::default()
        };
        for r in &self.rules {
            match r.status {
                RuleStatus::Evaluated => s.evaluated += 1,
                RuleStatus::Partial => s.partial += 1,
                RuleStatus::Unsupported => s.unsupported += 1,
                RuleStatus::Skipped => s.skipped += 1,
            }
            let count = match r.severity {
                "error" => &mut s.errors,
                "warning" => &mut s.warnings,
                _ => &mut s.infos,
            };
            *count = count.saturating_add(r.findings);
        }
        s
    }

    /// Whether a finding (returned or left out) has at least severity level `level`.
    #[must_use]
    pub fn fails(&self, level: u8) -> bool {
        self.rules
            .iter()
            .any(|r| r.findings > 0 && r.severity_level >= level)
    }
}

/// Whether `opts` selects `rule`.
fn selected(rule: &Rule, opts: &Options) -> bool {
    let id_ok = opts
        .rule_ids
        .as_ref()
        .is_none_or(|ids| ids.iter().any(|x| x.trim().eq_ignore_ascii_case(&rule.id)));
    let category_ok = opts.categories.as_ref().is_none_or(|cats| {
        cats.iter()
            .any(|c| c.trim().eq_ignore_ascii_case(rule.category.trim()))
    });
    rule.severity >= opts.severity_min.clamp(1, 5) && id_ok && category_ok
}

/// Stack of the thread an analysis runs on. Parsing (at most 40 levels of nesting) and
/// evaluating (trees at most 256 levels tall) the deepest expression accepted take up to about
/// 2.2 MiB in a debug build, more than the 2 MiB of a `tokio` blocking thread; this leaves a wide
/// margin.
pub const ANALYSIS_STACK: usize = 16 << 20;

/// Runs `rules` over `model`, on a thread with an [`ANALYSIS_STACK`] stack (on the calling
/// thread when one cannot be started).
#[must_use]
pub fn analyze(model: &Model, rules: &[Rule], opts: &Options) -> Analysis {
    let run = || analyze_here(model, rules, opts);
    std::thread::scope(|scope| {
        match std::thread::Builder::new()
            .name("bpa-analysis".into())
            .stack_size(ANALYSIS_STACK)
            .spawn_scoped(scope, run)
        {
            Ok(handle) => handle
                .join()
                .unwrap_or_else(|payload| std::panic::resume_unwind(payload)),
            Err(_) => run(),
        }
    })
}

fn analyze_here(model: &Model, rules: &[Rule], opts: &Options) -> Analysis {
    let view = objects::ModelView::new(model);
    let mut out = Analysis::default();
    let mut interp = eval::Interp::new(&view).with_cancel(opts.cancel.clone());
    for rule in rules.iter().filter(|r| selected(r, opts)) {
        if interp.cancelled() {
            break;
        }
        eval::run_rule(&mut interp, rule, opts.max_findings, &mut out);
    }
    out.cancelled = interp.cancelled();
    out
}
