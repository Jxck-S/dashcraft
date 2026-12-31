//! Session and standalone wrappers for Power Query M applied-steps preview.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use indexmap::IndexMap;
use pbi_engine::CancellationToken;
use pbi_m::EvalOptions;
use pbi_m::preview::{PreviewOptions, QueryStepInfo, StepPreview, parse_steps, preview_step};

use crate::error::SessionError;
use crate::refresh::mquery::shared_queries;
use crate::refresh::{CancelBridge, runtime};
use crate::session::Session;

/// Previews a step of an M query asynchronously with cancellation support and explicit context.
pub async fn preview_m_query(
    text: String,
    step_index: Option<usize>,
    max_rows: Option<usize>,
    shared: IndexMap<String, String>,
    mut eval_options: EvalOptions,
    cancel: CancellationToken,
) -> Result<StepPreview, SessionError> {
    if cancel.is_cancelled() {
        return Err(SessionError::Cancelled);
    }
    let handle = runtime()?;
    let flag = Arc::new(AtomicBool::new(false));
    eval_options.cancel = Arc::clone(&flag);
    let _bridge = CancelBridge::new(&handle, &cancel, &flag);

    let mut preview_opts = PreviewOptions {
        eval_options,
        ..PreviewOptions::default()
    };
    if let Some(limit) = max_rows {
        preview_opts.max_rows = limit;
    }

    let res = handle
        .spawn_blocking(move || preview_step(&text, step_index, &shared, &preview_opts))
        .await?;

    match res {
        Ok(preview) => Ok(preview),
        Err(pbi_m::MError::Cancelled) => Err(SessionError::Cancelled),
        Err(e) => Err(SessionError::Query {
            reason: e.to_string(),
        }),
    }
}

/// Previews a standalone M query without an open session or shared model queries.
pub async fn preview_m_standalone(
    text: String,
    step_index: Option<usize>,
    max_rows: Option<usize>,
    cancel: CancellationToken,
) -> Result<StepPreview, SessionError> {
    preview_m_query(
        text,
        step_index,
        max_rows,
        IndexMap::new(),
        EvalOptions::default(),
        cancel,
    )
    .await
}

impl Session {
    /// Parses the ordered `let` steps of an M query without evaluating it.
    pub fn m_steps(&self, text: &str) -> Result<Vec<QueryStepInfo>, SessionError> {
        parse_steps(text).map_err(|e| SessionError::Query {
            reason: e.to_string(),
        })
    }

    /// Evaluates and returns a bounded preview of step `step_index` (or the final step)
    /// using this session's shared queries, parameters, resolver, clock, and limits.
    pub async fn preview_m_steps(
        &self,
        text: &str,
        step_index: Option<usize>,
        max_rows: Option<usize>,
        cancel: CancellationToken,
    ) -> Result<StepPreview, SessionError> {
        let model = self.base_model();
        let shared = shared_queries(&model);
        let eval_options = EvalOptions {
            resolver: self.resolver(),
            clock: self.clock(),
            limits: self.limits().query(),
            cancel: Arc::new(AtomicBool::new(false)),
        };
        preview_m_query(
            text.to_owned(),
            step_index,
            max_rows,
            shared,
            eval_options,
            cancel,
        )
        .await
    }
}
