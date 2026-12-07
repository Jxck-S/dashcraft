//! `Excel.Workbook` M standard library function.

use super::Builder;
use super::args::{arg, bool_arg, option};
use super::binary::req_binary;
use crate::eval::interp::{Interp, convert_error};
use crate::merror::MError;
use crate::value::Value;
use crate::xlsx::{DEFAULT_MAX_BYTES, XlsxLimits, read_workbook};

pub(super) fn register(b: &mut Builder) {
    b.func(
        "Excel.Workbook",
        &["workbook", "?useHeaders", "?delayTypes"],
        excel_workbook,
    );
}

fn parse_use_headers(it: &Interp, args: &[Value]) -> Result<bool, MError> {
    match arg(args, 1) {
        Value::Null => Ok(false),
        Value::Logical(b) => Ok(*b),
        Value::Record(r) => {
            let val = match option(it, Some(r), "UseHeaders")? {
                Some(v) => Some(v),
                None => option(it, Some(r), "PromoteAllScalars")?,
            };
            match val {
                None | Some(Value::Null) => Ok(false),
                Some(Value::Logical(b)) => Ok(b),
                Some(ref other) => Err(convert_error(other, "Logical")),
            }
        }
        other => Err(convert_error(other, "Logical")),
    }
}

fn excel_workbook(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    let bytes = req_binary(it, args, 0)?;
    let use_headers = parse_use_headers(it, args)?;
    let delay_types = bool_arg(args, 2)?.unwrap_or(false);

    let max_bytes = usize::try_from(it.opts.limits.max_binary_bytes)
        .unwrap_or(usize::MAX)
        .min(DEFAULT_MAX_BYTES)
        .max(bytes.len());
    let mut limits = XlsxLimits {
        max_bytes,
        max_rows: it
            .opts
            .limits
            .max_rows
            .min(crate::xlsx::MAX_EXCEL_ROWS as usize),
        ..XlsxLimits::default()
    };
    limits.max_event_bytes = limits.max_event_bytes.min(limits.max_bytes);

    let nav = read_workbook(&bytes, use_headers, delay_types, &limits)?;
    Ok(Value::Table(nav))
}
