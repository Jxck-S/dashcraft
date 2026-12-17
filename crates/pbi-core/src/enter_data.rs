//! "Enter data" tables: static tables whose rows are stored in their M
//! partition, written the way Power BI Desktop's Create Table dialog writes
//! them:
//!
//! ```text
//! let
//!     Source = Table.FromRows(Json.Document(Binary.Decompress(Binary.FromText("<base64>", BinaryEncoding.Base64), Compression.Deflate)), let _t = ((type nullable text) meta [Serialized.Text = true]) in type table [A = _t, #"B C" = _t]),
//!     #"Changed Type" = Table.TransformColumnTypes(Source,{{"A", type text}, {"B C", Int64.Type}})
//! in
//!     #"Changed Type"
//! ```
//!
//! The payload is raw DEFLATE (no zlib header) of compact JSON rows of text
//! or `null` (`[["a","1"],["b",null]]`), base64-encoded. DashCraft's DEFLATE
//! output is not byte-identical to .NET's `DeflateStream`; the contract
//! (ADR-0014) is that it decodes to the same rows and that everything else
//! has Desktop's shape.

use std::io::{Read as _, Write as _};

use base64::Engine as _;
use pbi_m::{Expr, ExprKind, TypeKind};
use pbi_model::{
    Annotation, Column, DataType, Partition, PartitionMode, PartitionSource, SummarizeBy, Table,
};

/// Largest decompressed payload [`EnterData::parse`] reads (64 MiB).
pub const MAX_PAYLOAD_BYTES: u64 = 64 * 1024 * 1024;

/// Most cells (rows × columns) an Enter-data table can hold.
pub const MAX_CELLS: usize = 1_000_000;

/// The type of an Enter-data column: the `Changed Type` step's M type and
/// the model column Desktop creates for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EnterDataType {
    /// `type text` (string).
    Text,
    /// `Int64.Type` (int64).
    WholeNumber,
    /// `type number` (double).
    DecimalNumber,
    /// `Currency.Type` (decimal).
    FixedDecimalNumber,
    /// `Percentage.Type` (double).
    Percentage,
    /// `type datetime` (dateTime).
    DateTime,
    /// `type date` (dateTime, `Long Date`).
    Date,
    /// `type time` (dateTime, `Long Time`).
    Time,
    /// `type logical` (boolean).
    TrueFalse,
}

impl EnterDataType {
    pub const ALL: [EnterDataType; 9] = [
        EnterDataType::Text,
        EnterDataType::WholeNumber,
        EnterDataType::DecimalNumber,
        EnterDataType::FixedDecimalNumber,
        EnterDataType::Percentage,
        EnterDataType::DateTime,
        EnterDataType::Date,
        EnterDataType::Time,
        EnterDataType::TrueFalse,
    ];

    /// The M type in the `Changed Type` step.
    pub fn m_type(self) -> &'static str {
        match self {
            EnterDataType::Text => "type text",
            EnterDataType::WholeNumber => "Int64.Type",
            EnterDataType::DecimalNumber => "type number",
            EnterDataType::FixedDecimalNumber => "Currency.Type",
            EnterDataType::Percentage => "Percentage.Type",
            EnterDataType::DateTime => "type datetime",
            EnterDataType::Date => "type date",
            EnterDataType::Time => "type time",
            EnterDataType::TrueFalse => "type logical",
        }
    }

    /// The type an M type text names (whitespace-insensitive).
    pub fn from_m_type(text: &str) -> Option<EnterDataType> {
        let normal: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
        Self::ALL.into_iter().find(|t| t.m_type() == normal)
    }

    /// The model column's data type.
    pub fn data_type(self) -> DataType {
        match self {
            EnterDataType::Text => DataType::String,
            EnterDataType::WholeNumber => DataType::Int64,
            EnterDataType::DecimalNumber | EnterDataType::Percentage => DataType::Double,
            EnterDataType::FixedDecimalNumber => DataType::Decimal,
            EnterDataType::DateTime | EnterDataType::Date | EnterDataType::Time => {
                DataType::DateTime
            }
            EnterDataType::TrueFalse => DataType::Boolean,
        }
    }

    /// The format string Desktop gives a new column of this type.
    pub fn format_string(self) -> Option<&'static str> {
        Some(match self {
            EnterDataType::Text | EnterDataType::DecimalNumber | EnterDataType::Percentage => {
                return None;
            }
            EnterDataType::WholeNumber => "0",
            EnterDataType::FixedDecimalNumber => {
                r"\$#,0.###############;(\$#,0.###############);\$#,0.###############"
            }
            EnterDataType::DateTime => "General Date",
            EnterDataType::Date => "Long Date",
            EnterDataType::Time => "Long Time",
            EnterDataType::TrueFalse => "\"TRUE\";\"TRUE\";\"FALSE\"",
        })
    }

    /// A new data column of this type with Desktop's defaults: format
    /// string, automatic summarization (sum for numbers) and annotations.
    pub fn column(self, name: &str) -> Column {
        let mut column = Column::data(name, self.data_type());
        column.format_string = self.format_string().map(str::to_owned);
        column.summarize_by = Some(if self.data_type().is_numeric() {
            SummarizeBy::Sum
        } else {
            SummarizeBy::None
        });
        column.annotations = self.annotations();
        column
    }

    /// Desktop's annotations of a new column of this type.
    pub fn annotations(self) -> Vec<Annotation> {
        let mut out = vec![Annotation::new("SummarizationSetBy", "Automatic")];
        match self {
            EnterDataType::DecimalNumber | EnterDataType::Percentage => out.push(Annotation::new(
                "PBI_FormatHint",
                "{\"isGeneralNumber\":true}",
            )),
            EnterDataType::Date => out.push(Annotation::new("UnderlyingDateTimeDataType", "Date")),
            EnterDataType::Time => out.push(Annotation::new("UnderlyingDateTimeDataType", "Time")),
            _ => {}
        }
        out
    }

    /// The type Desktop-style detection picks for a column's values
    /// (blank values are ignored; none left: text).
    pub fn infer<'a>(values: impl IntoIterator<Item = Option<&'a str>>) -> EnterDataType {
        let mut candidates = vec![
            EnterDataType::WholeNumber,
            EnterDataType::DecimalNumber,
            EnterDataType::Percentage,
            EnterDataType::TrueFalse,
            EnterDataType::Date,
            EnterDataType::DateTime,
        ];
        let mut any = false;
        for value in values.into_iter().flatten() {
            let value = value.trim();
            if value.is_empty() {
                continue;
            }
            any = true;
            candidates.retain(|t| looks_like(*t, value));
            if candidates.is_empty() {
                return EnterDataType::Text;
            }
        }
        match candidates.first() {
            Some(t) if any => *t,
            _ => EnterDataType::Text,
        }
    }
}

fn looks_like(t: EnterDataType, v: &str) -> bool {
    match t {
        EnterDataType::WholeNumber => {
            let digits = v.strip_prefix(['+', '-']).unwrap_or(v);
            !digits.is_empty()
                && digits.bytes().all(|b| b.is_ascii_digit())
                && v.parse::<i64>().is_ok()
        }
        EnterDataType::DecimalNumber => is_decimal(v),
        EnterDataType::Percentage => v
            .strip_suffix('%')
            .is_some_and(|n| is_decimal(n.trim_end())),
        EnterDataType::TrueFalse => {
            v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("false")
        }
        EnterDataType::Date => is_date(v),
        EnterDataType::DateTime => v
            .split_once([' ', 'T'])
            .is_some_and(|(d, t)| is_date(d) && is_time(t.trim())),
        EnterDataType::Text | EnterDataType::FixedDecimalNumber | EnterDataType::Time => false,
    }
}

fn is_decimal(v: &str) -> bool {
    let body = v.strip_prefix(['+', '-']).unwrap_or(v);
    let (mantissa, exponent) = match body.split_once(['e', 'E']) {
        Some((m, e)) => (m, Some(e)),
        None => (body, None),
    };
    let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let mantissa_ok = (!int.is_empty() || !frac.is_empty()) && digits(int) && digits(frac);
    let exponent_ok = exponent.is_none_or(|e| {
        let e = e.strip_prefix(['+', '-']).unwrap_or(e);
        !e.is_empty() && digits(e)
    });
    mantissa_ok && exponent_ok
}

/// `yyyy-mm-dd` or `m/d/yyyy` (en-US).
fn is_date(v: &str) -> bool {
    let number = |s: &str, min: usize, max: usize| {
        (min..=max).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
    };
    let parts: Vec<&str> = v.split(['-', '/']).collect();
    let [a, b, c] = parts.as_slice() else {
        return false;
    };
    let in_range =
        |s: &str, lo: u32, hi: u32| s.parse::<u32>().is_ok_and(|n| (lo..=hi).contains(&n));
    if v.contains('-') {
        number(a, 4, 4)
            && number(b, 1, 2)
            && number(c, 1, 2)
            && in_range(b, 1, 12)
            && in_range(c, 1, 31)
    } else {
        number(a, 1, 2)
            && number(b, 1, 2)
            && number(c, 4, 4)
            && in_range(a, 1, 12)
            && in_range(b, 1, 31)
    }
}

/// `h:mm`, `h:mm:ss`, optionally with a fraction and `AM`/`PM`.
fn is_time(v: &str) -> bool {
    let upper = v.to_ascii_uppercase();
    let clock = upper
        .strip_suffix("AM")
        .or_else(|| upper.strip_suffix("PM"))
        .map_or(upper.as_str(), str::trim_end);
    let parts: Vec<&str> = clock.split(':').collect();
    if !(2..=3).contains(&parts.len()) {
        return false;
    }
    parts.iter().enumerate().all(|(i, p)| {
        let p = if i == 2 {
            p.split('.').next().unwrap_or(p)
        } else {
            p
        };
        (1..=2).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit())
    })
}

/// A column of an Enter-data table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnterDataColumn {
    pub name: String,
    pub data_type: EnterDataType,
}

/// The content of an Enter-data table: its columns and rows of text
/// (`None`: null).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EnterData {
    pub columns: Vec<EnterDataColumn>,
    pub rows: Vec<Vec<Option<String>>>,
}

/// Why an Enter-data table cannot be built.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EnterDataError {
    #[error("the table needs at least one column")]
    NoColumns,
    #[error("column {index} has no name")]
    EmptyName { index: usize },
    #[error("column name '{name}' is used twice")]
    DuplicateName { name: String },
    #[error("row {row} has {len} values; the table has {expected} columns")]
    RaggedRow {
        row: usize,
        len: usize,
        expected: usize,
    },
    #[error("the table has {cells} cells; the maximum is {max}")]
    TooLarge { cells: usize, max: usize },
    #[error("row {row}, column '{column}': {message}")]
    Value {
        row: usize,
        column: String,
        message: String,
    },
    #[error("the M query cannot be evaluated: {0}")]
    Query(String),
}

impl EnterData {
    /// Checks the shape: at least one column, non-blank unique names
    /// (case-insensitive), every row as long as the columns, within
    /// [`MAX_CELLS`].
    ///
    /// # Errors
    /// The first problem found.
    pub fn validate(&self) -> Result<(), EnterDataError> {
        if self.columns.is_empty() {
            return Err(EnterDataError::NoColumns);
        }
        for (i, c) in self.columns.iter().enumerate() {
            if c.name.trim().is_empty() {
                return Err(EnterDataError::EmptyName { index: i + 1 });
            }
            if self
                .columns
                .iter()
                .take(i)
                .any(|e| pbi_model::names_eq(&e.name, &c.name))
            {
                return Err(EnterDataError::DuplicateName {
                    name: c.name.clone(),
                });
            }
        }
        let cells = self.rows.len().saturating_mul(self.columns.len());
        if cells > MAX_CELLS {
            return Err(EnterDataError::TooLarge {
                cells,
                max: MAX_CELLS,
            });
        }
        for (i, row) in self.rows.iter().enumerate() {
            if row.len() != self.columns.len() {
                return Err(EnterDataError::RaggedRow {
                    row: i + 1,
                    len: row.len(),
                    expected: self.columns.len(),
                });
            }
        }
        Ok(())
    }

    /// The partition's M, as Desktop writes it.
    ///
    /// # Errors
    /// See [`EnterData::validate`].
    pub fn to_m(&self) -> Result<String, EnterDataError> {
        self.validate()?;
        let json =
            serde_json::to_string(&self.rows).map_err(|e| EnterDataError::Query(e.to_string()))?;
        let mut encoder =
            flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
        encoder
            .write_all(json.as_bytes())
            .map_err(|e| EnterDataError::Query(e.to_string()))?;
        let deflated = encoder
            .finish()
            .map_err(|e| EnterDataError::Query(e.to_string()))?;
        let payload = base64::engine::general_purpose::STANDARD.encode(deflated);
        let fields = self
            .columns
            .iter()
            .map(|c| format!("{} = _t", pbi_m::refs::identifier(&c.name)))
            .collect::<Vec<_>>()
            .join(", ");
        let types = self
            .columns
            .iter()
            .map(|c| format!("{{{}, {}}}", text_literal(&c.name), c.data_type.m_type()))
            .collect::<Vec<_>>()
            .join(", ");
        Ok(format!(
            "let\n    Source = Table.FromRows(Json.Document(Binary.Decompress(Binary.FromText(\"{payload}\", BinaryEncoding.Base64), Compression.Deflate)), let _t = ((type nullable text) meta [Serialized.Text = true]) in type table [{fields}]),\n    #\"Changed Type\" = Table.TransformColumnTypes(Source,{{{types}}})\nin\n    #\"Changed Type\""
        ))
    }

    /// Recognizes an Enter-data partition: `Table.FromRows` of the
    /// decompressed JSON with a `type table [...]` of text columns,
    /// optionally followed by one `Table.TransformColumnTypes` step with
    /// the types above (columns it leaves out stay text). Anything else
    /// (more steps, other sources, a payload that does not decode to rows
    /// of text as wide as the columns) is `None`.
    pub fn parse(m: &str) -> Option<EnterData> {
        let expr = pbi_m::parse_expression(m).ok()?;
        let ExprKind::Let { bindings, body } = &expr.unparenthesized().kind else {
            return None;
        };
        let (source, changed) = match bindings.as_slice() {
            [source] => (source, None),
            [source, changed] => (source, Some(changed)),
            _ => return None,
        };
        let last = changed.unwrap_or(source);
        if identifier(body)? != last.name.text {
            return None;
        }
        let [rows_arg, type_arg] = invoke(&source.value, "Table.FromRows")? else {
            return None;
        };
        let [decompressed] = invoke(rows_arg, "Json.Document")? else {
            return None;
        };
        let [binary, compression] = invoke(decompressed, "Binary.Decompress")? else {
            return None;
        };
        if identifier(compression)? != "Compression.Deflate" {
            return None;
        }
        let payload = match invoke(binary, "Binary.FromText")? {
            [text] => text_value(text)?,
            [text, encoding] if identifier(encoding)? == "BinaryEncoding.Base64" => {
                text_value(text)?
            }
            _ => return None,
        };
        let names = row_type_names(type_arg)?;
        let rows = decode_rows(payload, names.len())?;
        let mut columns: Vec<EnterDataColumn> = names
            .into_iter()
            .map(|name| EnterDataColumn {
                name,
                data_type: EnterDataType::Text,
            })
            .collect();
        if let Some(changed) = changed {
            let [table, list] = invoke(&changed.value, "Table.TransformColumnTypes")? else {
                return None;
            };
            if identifier(table)? != source.name.text {
                return None;
            }
            let ExprKind::List(items) = &list.unparenthesized().kind else {
                return None;
            };
            for item in items {
                let pbi_m::ast::ListItem::Single(pair) = item else {
                    return None;
                };
                let ExprKind::List(pair) = &pair.unparenthesized().kind else {
                    return None;
                };
                let [
                    pbi_m::ast::ListItem::Single(name),
                    pbi_m::ast::ListItem::Single(ty),
                ] = pair.as_slice()
                else {
                    return None;
                };
                let name = text_value(name)?;
                let ty = EnterDataType::from_m_type(&pbi_m::print_expr(ty))?;
                let column = columns.iter_mut().find(|c| c.name == name)?;
                column.data_type = ty;
            }
        }
        Some(EnterData { columns, rows })
    }

    /// A new import table `name` of this content, as Desktop's Create Table
    /// dialog makes it: lineage tags (from `lineage_tag`) on the table and
    /// its columns, each column's format, summarization and annotations by
    /// type, one import partition `partition` with the query of
    /// [`EnterData::to_m`], and the `PBI_ResultType` annotation.
    ///
    /// # Errors
    /// See [`EnterData::validate`].
    pub fn table(
        &self,
        name: &str,
        partition: String,
        mut lineage_tag: impl FnMut() -> Option<String>,
    ) -> Result<Table, EnterDataError> {
        let expression = self.to_m()?;
        let mut table = Table::new(name);
        table.lineage_tag = lineage_tag();
        for c in &self.columns {
            let mut column = c.data_type.column(&c.name);
            column.lineage_tag = lineage_tag();
            table.columns.push(column);
        }
        table.partitions.push(Partition {
            name: partition,
            mode: PartitionMode::Import,
            source: PartitionSource::M { expression },
            ..Partition::default()
        });
        table
            .annotations
            .push(Annotation::new("PBI_ResultType", "Table"));
        Ok(table)
    }

    /// Evaluates the M (the same conversions as a refresh) and reports the
    /// first value its column's type cannot convert.
    ///
    /// # Errors
    /// [`EnterDataError::Value`] for a value that does not convert; the
    /// shape errors of [`EnterData::validate`].
    pub fn check_values(&self) -> Result<(), EnterDataError> {
        let m = self.to_m()?;
        let engine = pbi_m::Engine::default();
        let value = engine
            .evaluate(&m)
            .map_err(|e| EnterDataError::Query(e.to_string()))?;
        let Some(table) = value.as_table() else {
            return Err(EnterDataError::Query("the query is not a table".to_owned()));
        };
        for (c, column) in self.columns.iter().enumerate() {
            let Some(cells) = table.column(c) else {
                continue;
            };
            for (r, cell) in cells.iter().enumerate() {
                if let Err(e) = cell.resolved() {
                    let shown = self
                        .rows
                        .get(r)
                        .and_then(|row| row.get(c))
                        .and_then(Option::as_deref)
                        .unwrap_or_default();
                    return Err(EnterDataError::Value {
                        row: r + 1,
                        column: column.name.clone(),
                        message: format!(
                            "'{shown}' is not a valid {}: {}",
                            type_label(column.data_type),
                            e
                        ),
                    });
                }
            }
        }
        Ok(())
    }
}

fn type_label(t: EnterDataType) -> &'static str {
    match t {
        EnterDataType::Text => "text",
        EnterDataType::WholeNumber => "whole number",
        EnterDataType::DecimalNumber => "decimal number",
        EnterDataType::FixedDecimalNumber => "fixed decimal number",
        EnterDataType::Percentage => "percentage",
        EnterDataType::DateTime => "date/time",
        EnterDataType::Date => "date",
        EnterDataType::Time => "time",
        EnterDataType::TrueFalse => "true/false value",
    }
}

fn text_literal(text: &str) -> String {
    pbi_m::print_expr(&Expr::new(
        ExprKind::Literal(pbi_m::ast::Literal::Text(text.to_owned())),
        pbi_m::Span::default(),
    ))
}

fn identifier(e: &Expr) -> Option<&str> {
    match &e.unparenthesized().kind {
        ExprKind::Identifier {
            name,
            inclusive: false,
        } => Some(&name.text),
        _ => None,
    }
}

fn text_value(e: &Expr) -> Option<&str> {
    match &e.unparenthesized().kind {
        ExprKind::Literal(pbi_m::ast::Literal::Text(t)) => Some(t),
        _ => None,
    }
}

/// The arguments of `e` when it calls the library function `function`.
fn invoke<'e>(e: &'e Expr, function: &str) -> Option<&'e [Expr]> {
    match &e.unparenthesized().kind {
        ExprKind::Invoke { function: f, args } if identifier(f)? == function => Some(args),
        _ => None,
    }
}

/// The column names of `let _t = … in type table [A = _t, …]` (or of a
/// bare `type table [...]`).
fn row_type_names(e: &Expr) -> Option<Vec<String>> {
    let mut e = e.unparenthesized();
    if let ExprKind::Let { body, .. } = &e.kind {
        e = body.unparenthesized();
    }
    let ExprKind::Type(ty) = &e.kind else {
        return None;
    };
    let TypeKind::Table(pbi_m::ast::TableRowType::Fields(record)) = &ty.kind else {
        return None;
    };
    let names: Vec<String> = record.fields.iter().map(|f| f.name.text.clone()).collect();
    (!names.is_empty()).then_some(names)
}

fn decode_rows(payload: &str, width: usize) -> Option<Vec<Vec<Option<String>>>> {
    let compact: String = payload.split_whitespace().collect();
    let deflated = base64::engine::general_purpose::STANDARD
        .decode(compact)
        .ok()?;
    let mut json = Vec::new();
    flate2::read::DeflateDecoder::new(deflated.as_slice())
        .take(MAX_PAYLOAD_BYTES.saturating_add(1))
        .read_to_end(&mut json)
        .ok()?;
    if u64::try_from(json.len()).ok()? > MAX_PAYLOAD_BYTES {
        return None;
    }
    let rows: Vec<Vec<Option<String>>> = serde_json::from_slice(&json).ok()?;
    if rows.iter().any(|r| r.len() != width) || rows.len().saturating_mul(width) > MAX_CELLS {
        return None;
    }
    Some(rows)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

    use super::*;

    fn column(name: &str, data_type: EnterDataType) -> EnterDataColumn {
        EnterDataColumn {
            name: name.to_owned(),
            data_type,
        }
    }

    fn row(values: &[Option<&str>]) -> Vec<Option<String>> {
        values.iter().map(|v| v.map(str::to_owned)).collect()
    }

    #[test]
    fn writes_desktops_shape_and_reads_it_back() {
        let data = EnterData {
            columns: vec![
                column("A", EnterDataType::Text),
                column("B C", EnterDataType::WholeNumber),
            ],
            rows: vec![row(&[Some("a"), Some("1")]), row(&[Some("b"), None])],
        };
        let m = data.to_m().unwrap();
        let (head, tail) = m.split_once("Binary.FromText(\"").unwrap();
        assert_eq!(
            head,
            "let\n    Source = Table.FromRows(Json.Document(Binary.Decompress("
        );
        let (_, tail) = tail.split_once('"').unwrap();
        assert_eq!(
            tail,
            ", BinaryEncoding.Base64), Compression.Deflate)), let _t = ((type nullable text) meta [Serialized.Text = true]) in type table [A = _t, #\"B C\" = _t]),\n    #\"Changed Type\" = Table.TransformColumnTypes(Source,{{\"A\", type text}, {\"B C\", Int64.Type}})\nin\n    #\"Changed Type\""
        );
        assert_eq!(EnterData::parse(&m), Some(data));
    }

    #[test]
    fn round_trips_unicode_quotes_nulls_and_empty_tables() {
        let data = EnterData {
            columns: vec![
                column("Näme \"quoted\"", EnterDataType::Text),
                column("let", EnterDataType::DecimalNumber),
                column("Tab\there", EnterDataType::Text),
            ],
            rows: vec![
                row(&[Some("Zoë 🙂 \"x\""), Some("1.5"), Some("")]),
                row(&[None, None, Some("line\nbreak\\")]),
            ],
        };
        let m = data.to_m().unwrap();
        assert_eq!(EnterData::parse(&m), Some(data.clone()));
        let empty = EnterData {
            rows: Vec::new(),
            ..data
        };
        assert_eq!(EnterData::parse(&empty.to_m().unwrap()), Some(empty));
    }

    #[test]
    fn evaluates_to_the_typed_rows() {
        let data = EnterData {
            columns: vec![
                column("Name", EnterDataType::Text),
                column("Qty", EnterDataType::WholeNumber),
                column("Share", EnterDataType::Percentage),
                column("Day", EnterDataType::Date),
                column("Ok", EnterDataType::TrueFalse),
            ],
            rows: vec![
                row(&[
                    Some("a"),
                    Some("1"),
                    Some("10%"),
                    Some("2024-03-05"),
                    Some("true"),
                ]),
                row(&[Some("b"), None, Some("0.5"), None, Some("FALSE")]),
            ],
        };
        data.check_values().unwrap();
        let value = pbi_m::Engine::default()
            .evaluate(&data.to_m().unwrap())
            .unwrap();
        let expected = pbi_m::Engine::default()
            .evaluate(
                r#"#table(type table [Name = text, Qty = Int64.Type, Share = Percentage.Type, Day = date, Ok = logical], {{"a", 1, 0.1, #date(2024, 3, 5), true}, {"b", null, 0.5, null, false}})"#,
            )
            .unwrap();
        assert!(value == expected, "{value}");
    }

    #[test]
    fn reports_values_the_type_cannot_convert() {
        let data = EnterData {
            columns: vec![column("Qty", EnterDataType::WholeNumber)],
            rows: vec![row(&[Some("1")]), row(&[Some("abc")])],
        };
        let Err(EnterDataError::Value { row, column, .. }) = data.check_values() else {
            panic!("expected a value error");
        };
        assert_eq!((row, column.as_str()), (2, "Qty"));
    }

    #[test]
    fn rejects_bad_shapes() {
        let mut data = EnterData {
            columns: vec![
                column("A", EnterDataType::Text),
                column("a", EnterDataType::Text),
            ],
            rows: Vec::new(),
        };
        assert_eq!(
            data.validate(),
            Err(EnterDataError::DuplicateName { name: "a".into() })
        );
        data.columns[1].name = " ".into();
        assert_eq!(data.validate(), Err(EnterDataError::EmptyName { index: 2 }));
        data.columns[1].name = "B".into();
        data.rows = vec![row(&[Some("x")])];
        assert_eq!(
            data.validate(),
            Err(EnterDataError::RaggedRow {
                row: 1,
                len: 1,
                expected: 2
            })
        );
        assert_eq!(
            EnterData::default().validate(),
            Err(EnterDataError::NoColumns)
        );
    }

    #[test]
    fn other_queries_are_not_enter_data() {
        for m in [
            "let Source = Csv.Document(\"a\") in Source",
            "1",
            "let\n    Source = Table.FromRows(Json.Document(Binary.Decompress(Binary.FromText(\"i45WSlTSUTJUitWJVkpS0skrzcmJjQUA\", BinaryEncoding.Base64), Compression.Deflate)), let _t = ((type nullable text) meta [Serialized.Text = true]) in type table [A = _t]),\n    #\"Changed Type\" = Table.TransformColumnTypes(Source,{{\"A\", type text}})\nin\n    #\"Changed Type\"",
            "let\n    Source = Table.FromRows(Json.Document(Binary.Decompress(Binary.FromText(\"not base64!\", BinaryEncoding.Base64), Compression.Deflate)), let _t = ((type nullable text) meta [Serialized.Text = true]) in type table [A = _t])\nin\n    Source",
        ] {
            assert_eq!(EnterData::parse(m), None, "{m}");
        }
    }

    #[test]
    fn reads_the_desktop_sample_payload() {
        let m = "let\n    Source = Table.FromRows(Json.Document(Binary.Decompress(Binary.FromText(\"i45WMjRQVdJR8klNTAFShkqxOtFKRmChwNLEnMy0SiDLCCxqAhYNzs8pLcnMzwMyjcHCZmDhgKL8gvzixBwg0wQsbAEWdsvMAxpSlQpkmirFxgIA\", BinaryEncoding.Base64), Compression.Deflate)), let _t = ((type nullable text) meta [Serialized.Text = true]) in type table [Probability = _t, #\"Sales Stage\" = _t, #\"Sales Stage ID\" = _t]),\n    #\"Changed Type\" = Table.TransformColumnTypes(Source,{{\"Probability\", Percentage.Type}, {\"Sales Stage\", type text}, {\"Sales Stage ID\", Int64.Type}})\nin\n    #\"Changed Type\"";
        let data = EnterData::parse(m).unwrap();
        assert_eq!(
            data.columns,
            vec![
                column("Probability", EnterDataType::Percentage),
                column("Sales Stage", EnterDataType::Text),
                column("Sales Stage ID", EnterDataType::WholeNumber),
            ]
        );
        assert_eq!(data.rows.len(), 5);
        assert_eq!(data.rows[0], row(&[Some("10%"), Some("Lead"), Some("1")]));
    }

    /// The TMSL of a new table has the shape of the `Table` table of the
    /// COVID-19 sample's `DataModelSchema` (made with Desktop's Create
    /// Table dialog), and reads back to the same content.
    #[test]
    fn new_tables_write_desktops_tmsl() {
        let data = EnterData {
            columns: vec![
                column("Metric", EnterDataType::Text),
                column("Order", EnterDataType::WholeNumber),
            ],
            rows: vec![row(&[Some("Cases"), Some("1")])],
        };
        let mut tags = (1..).map(|i| Some(format!("tag-{i}")));
        let table = data
            .table("Table", "Table-p1".into(), || tags.next().flatten())
            .unwrap();
        let model = pbi_model::Model {
            tables: vec![table],
            ..pbi_model::Model::default()
        };
        let bim = pbi_tmsl::write_bim(&model, None, None);
        let root: serde_json::Value = serde_json::from_str(&bim).unwrap();
        let m = data.to_m().unwrap();
        let expected = serde_json::json!({
            "name": "Table",
            "lineageTag": "tag-1",
            "columns": [
                {
                    "name": "Metric",
                    "dataType": "string",
                    "sourceColumn": "Metric",
                    "lineageTag": "tag-2",
                    "summarizeBy": "none",
                    "annotations": [{"name": "SummarizationSetBy", "value": "Automatic"}]
                },
                {
                    "name": "Order",
                    "dataType": "int64",
                    "sourceColumn": "Order",
                    "formatString": "0",
                    "lineageTag": "tag-3",
                    "summarizeBy": "sum",
                    "annotations": [{"name": "SummarizationSetBy", "value": "Automatic"}]
                }
            ],
            "partitions": [{
                "name": "Table-p1",
                "mode": "import",
                "source": {"type": "m", "expression": m.lines().collect::<Vec<_>>()}
            }],
            "annotations": [{"name": "PBI_ResultType", "value": "Table"}]
        });
        assert_eq!(
            serde_json::to_string_pretty(&root["model"]["tables"][0]).unwrap(),
            serde_json::to_string_pretty(&expected).unwrap()
        );
        let read = pbi_tmsl::read_bim(&bim).unwrap().model;
        let pbi_model::PartitionSource::M { expression } = &read.tables[0].partitions[0].source
        else {
            panic!("not an M partition");
        };
        assert_eq!(EnterData::parse(expression), Some(data));
    }

    #[test]
    fn infers_types_like_desktop() {
        let infer = |values: &[&str]| EnterDataType::infer(values.iter().map(|v| Some(*v)));
        assert_eq!(infer(&["1", "-2", ""]), EnterDataType::WholeNumber);
        assert_eq!(infer(&["1", "2.5"]), EnterDataType::DecimalNumber);
        assert_eq!(infer(&["10%", "5.5 %"]), EnterDataType::Percentage);
        assert_eq!(infer(&["TRUE", "false"]), EnterDataType::TrueFalse);
        assert_eq!(infer(&["2024-03-05", "3/6/2024"]), EnterDataType::Date);
        assert_eq!(
            infer(&["2024-03-05 10:30", "3/6/2024 1:05:00 PM"]),
            EnterDataType::DateTime
        );
        assert_eq!(infer(&["1", "x"]), EnterDataType::Text);
        assert_eq!(infer(&["", " "]), EnterDataType::Text);
        assert_eq!(EnterDataType::infer([None]), EnterDataType::Text);
    }
}
