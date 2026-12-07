//! Hardened `.xlsx` workbook inspection and manual table loading.

use std::sync::Arc;
use std::time::Instant;

use arrow::record_batch::RecordBatch;
use pbi_m::value::{Lazy, TableValue, TypeValue};
use pbi_m::xlsx::{
    DEFAULT_MAX_BYTES, DEFAULT_MAX_EVENT_BYTES, MAX_EXCEL_ROWS, WorkbookItemInfo, XlsxLimits,
    inspect_workbook, read_workbook_item,
};
use pbi_model::names_eq;

use crate::csv_load::{check_manual_table, commit_manual_batch, read_bounded_bytes};
use crate::error::SessionError;
use crate::options::{SessionLimits, XlsxOptions, XlsxSource};
use crate::refresh::mquery::{ColumnSpec, data_columns, to_model_batch};
use crate::refresh::runtime;
use crate::report::RefreshReport;
use crate::session::Session;

fn xlsx_limits(limits: &SessionLimits) -> XlsxLimits {
    let cap = usize::try_from(limits.m.max_binary_bytes)
        .unwrap_or(usize::MAX)
        .min(DEFAULT_MAX_BYTES);
    XlsxLimits {
        max_bytes: cap,
        max_event_bytes: DEFAULT_MAX_EVENT_BYTES.min(cap),
        max_rows: limits.m.max_rows.min(MAX_EXCEL_ROWS as usize),
        ..XlsxLimits::default()
    }
}

fn read_xlsx_bytes(
    source: XlsxSource,
    max_file_bytes: u64,
    item_label: Option<&str>,
) -> Result<Vec<u8>, SessionError> {
    let err = |reason: String| SessionError::Xlsx {
        item: item_label.map(str::to_owned),
        reason,
    };
    match source {
        XlsxSource::Bytes(bytes) => {
            if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > max_file_bytes {
                return Err(err(format!(
                    "the XLSX is larger than {max_file_bytes} bytes"
                )));
            }
            Ok(bytes)
        }
        XlsxSource::Path(path) => match read_bounded_bytes(&path, max_file_bytes, "XLSX")? {
            Ok(bytes) => Ok(bytes),
            Err(msg) => Err(err(msg)),
        },
    }
}

/// Aligns workbook columns case-insensitively to `columns` (matching `source`, then `name`)
/// before delegating Arrow projection and casting to [`to_model_batch`].
fn table_to_model_batch(table: &TableValue, columns: &[ColumnSpec]) -> Result<RecordBatch, String> {
    let names = table.column_names();
    let mut mapped_names: Vec<Arc<str>> = Vec::with_capacity(columns.len());
    let mut mapped_types: Vec<TypeValue> = Vec::with_capacity(columns.len());
    let mut mapped_cols: Vec<Arc<Vec<Lazy>>> = Vec::with_capacity(columns.len());
    let mut seen: Vec<String> = Vec::new();

    for spec in columns {
        if seen.iter().any(|s| s == &spec.source) {
            continue;
        }
        let idx = names
            .iter()
            .position(|n| n.as_ref() == spec.source)
            .or_else(|| {
                names
                    .iter()
                    .position(|n| names_eq(n.as_ref(), &spec.source))
            })
            .or_else(|| names.iter().position(|n| names_eq(n.as_ref(), &spec.name)));
        let Some(idx) = idx else {
            return Err(format!(
                "column '{}' (source '{}') was not found in workbook item",
                spec.name, spec.source
            ));
        };
        let col = table
            .column(idx)
            .ok_or_else(|| format!("missing workbook column index {idx}"))?;
        let ty = table
            .column_type(idx)
            .cloned()
            .unwrap_or_else(TypeValue::any);
        seen.push(spec.source.clone());
        mapped_names.push(Arc::from(spec.source.as_str()));
        mapped_types.push(ty);
        mapped_cols.push(Arc::new(col.to_vec()));
    }

    let aligned =
        TableValue::new(mapped_names, mapped_types, mapped_cols).map_err(|e| e.to_string())?;
    to_model_batch(&aligned, columns).map_err(|e| e.to_string())
}

/// Inspects worksheets and defined tables in an `.xlsx` source without opening a document.
pub async fn inspect_xlsx(
    source: impl Into<XlsxSource>,
    limits: SessionLimits,
) -> Result<Vec<WorkbookItemInfo>, SessionError> {
    let handle = runtime()?;
    let source = source.into();
    let x_limits = xlsx_limits(&limits);
    let max_file = limits.max_csv_bytes.max(DEFAULT_MAX_BYTES as u64);
    handle
        .spawn_blocking(move || {
            let bytes = read_xlsx_bytes(source, max_file, None)?;
            inspect_workbook(&bytes, &x_limits).map_err(|e| SessionError::Xlsx {
                item: None,
                reason: e.to_string(),
            })
        })
        .await?
}

impl Session {
    /// Inspects sheets and Excel tables of an `.xlsx` source under session limits.
    pub async fn inspect_xlsx(
        &self,
        source: impl Into<XlsxSource>,
    ) -> Result<Vec<WorkbookItemInfo>, SessionError> {
        inspect_xlsx(source, self.limits()).await
    }

    /// Replaces a model table's data from a worksheet or Excel table in an `.xlsx`
    /// workbook and recomputes dependent calculated columns, tables, and derived columns.
    pub async fn load_xlsx(
        &self,
        table: &str,
        source: impl Into<XlsxSource>,
        options: XlsxOptions,
    ) -> Result<RefreshReport, SessionError> {
        let handle = runtime()?;
        let start = Instant::now();
        let (index, target) = check_manual_table(self, table, |reason| SessionError::Xlsx {
            item: Some(table.to_owned()),
            reason,
        })?;
        let target_name = target.name.clone();
        let limits = self.limits();
        let x_limits = xlsx_limits(&limits);
        let max_file = limits.max_csv_bytes.max(DEFAULT_MAX_BYTES as u64);
        let source = source.into();

        let batch = handle
            .spawn_blocking(move || -> Result<RecordBatch, SessionError> {
                let bytes = read_xlsx_bytes(source, max_file, Some(&target_name))?;
                let chosen = match options.item {
                    Some(name) => name,
                    None => {
                        let items = inspect_workbook(&bytes, &x_limits).map_err(|e| {
                            SessionError::Xlsx {
                                item: Some(target_name.clone()),
                                reason: e.to_string(),
                            }
                        })?;
                        items
                            .iter()
                            .find(|i| !i.hidden)
                            .or_else(|| items.first())
                            .map(|i| i.item.clone())
                            .ok_or_else(|| SessionError::Xlsx {
                                item: Some(target_name.clone()),
                                reason: "workbook contains no readable sheets or tables".into(),
                            })?
                    }
                };
                let tv = read_workbook_item(&bytes, &chosen, None, options.use_headers, &x_limits)
                    .map_err(|e| SessionError::Xlsx {
                        item: Some(chosen.clone()),
                        reason: e.to_string(),
                    })?;
                let cols = data_columns(&target);
                table_to_model_batch(&tv, &cols).map_err(|reason| SessionError::Xlsx {
                    item: Some(chosen),
                    reason,
                })
            })
            .await??;

        commit_manual_batch(self, index, batch, Vec::new(), start.elapsed()).await
    }
}
