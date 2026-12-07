//! Applied-steps inspection and bounded evaluation preview for Power Query M.
//!
//! Extracts ordered `let` bindings of any length from parsed M queries and evaluates
//! any step prefix `0..=k` under the evaluator's stack, resource limits, and shared
//! query environment while capturing per-cell errors cleanly inside the table preview.

use indexmap::IndexMap;

use crate::ast::{Binding, Document, Expr, ExprKind};
use crate::eval::interp::Interp;
use crate::eval::{Engine, EvalOptions, eval_doc, syntax_error};
use crate::merror::MError;
use crate::printer::{print_document, print_expr};
use crate::value::format::render;
use crate::value::{Facet, TableValue, TypeValue, Value};

pub const DEFAULT_PREVIEW_ROWS: usize = 100;
pub const MAX_PREVIEW_ROWS: usize = 1_000;

/// One step extracted from a Power Query M `let` chain (or single expression).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryStepInfo {
    pub index: usize,
    pub name: String,
    pub formula: String,
}

/// Per-cell evaluation error recorded without failing the enclosing preview table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewCellError {
    pub row: usize,
    pub column: String,
    pub reason: String,
    pub message: String,
}

/// Typed cell value normalized for UI/JSON preview transport.
#[derive(Debug, Clone, PartialEq)]
pub enum PreviewCellValue {
    Null,
    Bool(bool),
    Int(i64),
    Number(f64),
    Text(String),
    Date(String),
    Time(String),
    DateTime(String),
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewColumn {
    pub name: String,
    pub m_type: String,
}

/// Bounded tabular result for a previewed M step.
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewTable {
    pub columns: Vec<PreviewColumn>,
    pub rows: Vec<Vec<PreviewCellValue>>,
    pub total_rows: Option<usize>,
    pub truncated: bool,
    pub cell_errors: Vec<PreviewCellError>,
}

/// Value shapes a previewed M step can evaluate to.
#[derive(Debug, Clone, PartialEq)]
pub enum PreviewContent {
    Table(PreviewTable),
    Scalar(PreviewCellValue),
    Record(Vec<(String, String)>),
    List { items: Vec<String>, truncated: bool },
    Function { name: Option<String> },
    Binary { byte_len: Option<usize> },
    Other { summary: String },
}

/// Complete step list plus evaluated preview payload for one selected step.
#[derive(Debug, Clone, PartialEq)]
pub struct StepPreview {
    pub step_index: usize,
    pub step_name: String,
    pub formula: String,
    pub steps: Vec<QueryStepInfo>,
    pub content: PreviewContent,
}

#[derive(Debug, Clone)]
pub struct PreviewOptions {
    pub max_rows: usize,
    pub eval_options: EvalOptions,
}

impl Default for PreviewOptions {
    fn default() -> Self {
        Self {
            max_rows: DEFAULT_PREVIEW_ROWS,
            eval_options: EvalOptions::default(),
        }
    }
}

struct StepPlan<'a> {
    infos: Vec<QueryStepInfo>,
    let_ctx: Option<(&'a [Binding], &'a Expr)>,
    full_doc: &'a Document,
}

/// Parses an M query/document into its ordered evaluation steps without evaluating it.
pub fn parse_steps(source: &str) -> Result<Vec<QueryStepInfo>, MError> {
    let doc = crate::parse_document(source).map_err(|e| syntax_error(None, source, &e))?;
    Ok(extract_plan(&doc).infos)
}

/// Evaluates step `step_index` (or the final step when `None`) of an M query/document
/// against `shared` queries and returns a bounded preview.
pub fn preview_step(
    source: &str,
    step_index: Option<usize>,
    shared: &IndexMap<String, String>,
    options: &PreviewOptions,
) -> Result<StepPreview, MError> {
    let max_rows = options.max_rows.clamp(1, MAX_PREVIEW_ROWS);
    let doc = crate::parse_document(source).map_err(|e| syntax_error(None, source, &e))?;
    let plan = extract_plan(&doc);
    let target_idx = step_index.unwrap_or_else(|| plan.infos.len().saturating_sub(1));
    let selected = plan.infos.get(target_idx).cloned().ok_or_else(|| {
        MError::expression(format!(
            "Step index {target_idx} is out of bounds for query with {} step(s).",
            plan.infos.len()
        ))
    })?;

    let target_doc = slice_document_for_step(&plan, target_idx);
    let owned_src = source.to_owned();
    let owned_shared = shared.clone();

    let engine = Engine::new(options.eval_options.clone());
    let content = engine.run(move |it| {
        let val = eval_doc(it, &owned_src, &target_doc, &owned_shared)?;
        extract_preview_content(it, val, max_rows)
    })?;

    Ok(StepPreview {
        step_index: target_idx,
        step_name: selected.name,
        formula: selected.formula,
        steps: plan.infos,
        content,
    })
}

fn extract_plan(doc: &Document) -> StepPlan<'_> {
    match doc {
        Document::Expression(expr) => {
            let inner = expr.unparenthesized();
            if let ExprKind::Let { bindings, body } = &inner.kind
                && !bindings.is_empty()
            {
                let mut infos: Vec<QueryStepInfo> = bindings
                    .iter()
                    .enumerate()
                    .map(|(index, b)| QueryStepInfo {
                        index,
                        name: b.name.text.clone(),
                        formula: print_expr(&b.value),
                    })
                    .collect();

                let body_returns_last = matches!(
                    &body.unparenthesized().kind,
                    ExprKind::Identifier { name, inclusive: false }
                        if bindings.last().is_some_and(|last| last.name.text == name.text)
                );
                if !body_returns_last {
                    infos.push(QueryStepInfo {
                        index: infos.len(),
                        name: "Result".into(),
                        formula: print_expr(body),
                    });
                }
                return StepPlan {
                    infos,
                    let_ctx: Some((bindings.as_slice(), inner)),
                    full_doc: doc,
                };
            }
            StepPlan {
                infos: vec![QueryStepInfo {
                    index: 0,
                    name: "Result".into(),
                    formula: print_expr(expr),
                }],
                let_ctx: None,
                full_doc: doc,
            }
        }
        Document::Section(section) => StepPlan {
            infos: vec![QueryStepInfo {
                index: 0,
                name: section.name.text.clone(),
                formula: print_document(doc),
            }],
            let_ctx: None,
            full_doc: doc,
        },
    }
}

fn slice_document_for_step(plan: &StepPlan<'_>, target_idx: usize) -> Document {
    if let Some((bindings, let_expr)) = plan.let_ctx
        && target_idx < bindings.len()
    {
        let binding = &bindings[target_idx];
        let body = Box::new(Expr::new(
            ExprKind::Identifier {
                name: binding.name.clone(),
                inclusive: false,
            },
            binding.name.span,
        ));
        return Document::Expression(Expr::new(
            ExprKind::Let {
                bindings: bindings[..=target_idx].to_vec(),
                body,
            },
            let_expr.span,
        ));
    }
    plan.full_doc.clone()
}

fn extract_preview_content(
    it: &Interp,
    val: Value,
    max_rows: usize,
) -> Result<PreviewContent, MError> {
    let val = unwrap_meta(val);
    match val {
        Value::Table(t) => extract_table(it, &t, max_rows).map(PreviewContent::Table),
        Value::Record(r) => {
            let mut fields = Vec::new();
            for (i, (name, lazy)) in r.iter().enumerate() {
                if i >= max_rows {
                    break;
                }
                it.tick()?;
                let summary = match lazy.force(it) {
                    Ok(v) => render(&unwrap_meta(v), 2, 8),
                    Err(e) if is_fatal_eval_error(&e) => return Err(e),
                    Err(e) => format!("<Error: {e}>"),
                };
                fields.push((name.to_string(), summary));
            }
            Ok(PreviewContent::Record(fields))
        }
        Value::List(l) => {
            let total = l.len();
            let mut items = Vec::with_capacity(total.min(max_rows));
            for lazy in l.items().iter().take(max_rows) {
                it.tick()?;
                let summary = match lazy.force(it) {
                    Ok(v) => render(&unwrap_meta(v), 2, 8),
                    Err(e) if is_fatal_eval_error(&e) => return Err(e),
                    Err(e) => format!("<Error: {e}>"),
                };
                items.push(summary);
            }
            Ok(PreviewContent::List {
                items,
                truncated: total > max_rows,
            })
        }
        Value::Function(f) => Ok(PreviewContent::Function {
            name: f.name().map(str::to_owned),
        }),
        Value::Binary(b) => {
            let len = match b.size_hint() {
                Some(n) => usize::try_from(n).ok(),
                None => b
                    .bytes(it.opts.limits.max_binary_bytes)
                    .map(|slice| slice.len())
                    .ok(),
            };
            Ok(PreviewContent::Binary { byte_len: len })
        }
        scalar @ (Value::Null
        | Value::Logical(_)
        | Value::Number(_)
        | Value::Text(_)
        | Value::Date(_)
        | Value::Time(_)
        | Value::DateTime(_)) => Ok(PreviewContent::Scalar(scalar_to_cell(&scalar, None))),
        other => Ok(PreviewContent::Other {
            summary: render(&other, 2, 16),
        }),
    }
}

fn extract_table(it: &Interp, table: &TableValue, max_rows: usize) -> Result<PreviewTable, MError> {
    let col_count = table.column_count();
    let total_rows = table.row_count();
    let limit = total_rows.min(max_rows);

    let mut columns = Vec::with_capacity(col_count);
    let mut col_types = Vec::with_capacity(col_count);
    for col_idx in 0..col_count {
        let name = table
            .column_names()
            .get(col_idx)
            .map(|s| s.to_string())
            .unwrap_or_default();
        let ty = table
            .column_type(col_idx)
            .cloned()
            .unwrap_or_else(TypeValue::any);
        columns.push(PreviewColumn {
            name,
            m_type: ty.to_string(),
        });
        col_types.push(ty);
    }

    let mut rows = Vec::with_capacity(limit);
    let mut cell_errors = Vec::new();
    for row_idx in 0..limit {
        it.tick()?;
        let mut row_vals = Vec::with_capacity(col_count);
        for (col_idx, col_ty) in col_types.iter().enumerate() {
            let cell = match table.cell(row_idx, col_idx) {
                Some(lazy) => match lazy.force(it) {
                    Ok(v) => scalar_to_cell(&unwrap_meta(v), Some(col_ty)),
                    Err(e) if is_fatal_eval_error(&e) => return Err(e),
                    Err(e) => {
                        let (reason, message) = error_reason_and_message(&e);
                        cell_errors.push(PreviewCellError {
                            row: row_idx,
                            column: columns[col_idx].name.clone(),
                            reason,
                            message,
                        });
                        PreviewCellValue::Error
                    }
                },
                None => PreviewCellValue::Null,
            };
            row_vals.push(cell);
        }
        rows.push(row_vals);
    }

    Ok(PreviewTable {
        columns,
        rows,
        total_rows: Some(total_rows),
        truncated: total_rows > max_rows,
        cell_errors,
    })
}

fn scalar_to_cell(val: &Value, col_type: Option<&TypeValue>) -> PreviewCellValue {
    match val {
        Value::Null => PreviewCellValue::Null,
        Value::Logical(b) => PreviewCellValue::Bool(*b),
        Value::Number(n) => {
            let is_int_facet = col_type.is_some_and(|t| {
                matches!(
                    t.facet_kind(),
                    Some(Facet::Int64 | Facet::Int32 | Facet::Int16 | Facet::Int8)
                )
            });
            if is_int_facet
                && n.is_finite()
                && n.fract() == 0.0
                && *n >= (i64::MIN as f64)
                && *n <= 9_007_199_254_740_991.0
            {
                PreviewCellValue::Int(*n as i64)
            } else {
                PreviewCellValue::Number(*n)
            }
        }
        Value::Text(s) => PreviewCellValue::Text(s.to_string()),
        Value::Date(d) => PreviewCellValue::Date(d.to_string()),
        Value::Time(t) => PreviewCellValue::Time(t.format("%H:%M:%S%.3f").to_string()),
        Value::DateTime(dt) => {
            PreviewCellValue::DateTime(dt.format("%Y-%m-%dT%H:%M:%S%.3f").to_string())
        }
        other => PreviewCellValue::Text(render(other, 1, 8)),
    }
}

fn unwrap_meta(mut val: Value) -> Value {
    while let Value::Meta(m) = val {
        val = m.value.clone();
    }
    val
}

fn is_fatal_eval_error(err: &MError) -> bool {
    matches!(
        err,
        MError::Cancelled | MError::LimitExceeded { .. } | MError::Internal(_)
    )
}

fn error_reason_and_message(err: &MError) -> (String, String) {
    match err {
        MError::Evaluation {
            reason, message, ..
        } => (reason.clone(), message.clone()),
        MError::Unsupported { function, .. } => (
            "Expression.Error".into(),
            format!("Unsupported M function `{function}`"),
        ),
        other => ("Expression.Error".into(), other.to_string()),
    }
}
