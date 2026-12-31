//! The cells of a table column, one by one or packed in Arrow arrays.
//!
//! A cell on its own takes 40 bytes or more, so a table of tens of millions of rows does not fit in
//! memory that way. The columns of a Parquet file stay in the arrays they are read in
//! ([`Column::is_packed`]), and the steps that go through a table row by row unpack
//! [`WINDOW_ROWS`] rows at a time ([`Column::window`]) and pack what they compute
//! ([`ColumnBuilder`]). Anything else sees plain cells: a packed column dereferences to a slice,
//! which unpacks it once as a whole.

use std::fmt;
use std::ops::{Deref, Range};
use std::sync::{Arc, OnceLock};

use arrow::array::{
    Array, ArrayRef, BooleanArray, Date32Array, Float64Array, NullArray, StringArray,
    TimestampMicrosecondArray, UInt32Array,
};
use arrow::compute::take;
use arrow::datatypes::{DataType as ArrowType, TimeUnit};

use crate::merror::MError;
use crate::value::unpack::{append_cells, unpacked_same};
use crate::value::{Lazy, Value};

/// Rows that a loop over a packed column unpacks at a time.
pub(crate) const WINDOW_ROWS: usize = 8192;

/// Rows per chunk of a column that is built cell by cell.
const CHUNK_ROWS: usize = 65_536;

/// The cells of one table column. Sharing one is cheap.
#[derive(Clone)]
pub struct Column(Repr);

/// How the cells are held: one by one, or packed.
#[derive(Clone)]
enum Repr {
    Cells(Arc<Vec<Lazy>>),
    Packed(Arc<Packed>),
}

/// A part of a packed column: an Arrow array, or the cells themselves where they do not fit in
/// one (mixed kinds, errors, cells that are not evaluated yet).
#[derive(Clone)]
pub(crate) enum Chunk {
    Arrow(ArrayRef),
    Cells(Arc<Vec<Lazy>>),
}

impl Chunk {
    fn len(&self) -> usize {
        match self {
            Chunk::Arrow(a) => a.len(),
            Chunk::Cells(c) => c.len(),
        }
    }

    fn bytes(&self) -> usize {
        match self {
            Chunk::Arrow(a) => a.get_array_memory_size(),
            Chunk::Cells(c) => loose_bytes(c),
        }
    }

    /// Appends the cells of the rows in `range` of this chunk.
    fn append_to(&self, range: Range<usize>, out: &mut Vec<Lazy>) {
        match self {
            Chunk::Arrow(a) => append_cells(&a.slice(range.start, range.len()), out),
            Chunk::Cells(c) => out.extend_from_slice(c.get(range).unwrap_or_default()),
        }
    }
}

/// The chunks of a packed column.
struct Packed {
    chunks: Vec<Chunk>,
    starts: Vec<usize>,
    cells: OnceLock<Arc<Vec<Lazy>>>,
    bytes: OnceLock<usize>,
}

impl Packed {
    fn rows(&self) -> usize {
        self.starts.last().copied().unwrap_or(0)
    }
}

/// Memory of `cells`, counting the texts they point to.
fn loose_bytes(cells: &[Lazy]) -> usize {
    cells.iter().fold(size_of_val(cells), |sum, c| {
        sum.saturating_add(text_bytes(c))
    })
}

/// Memory of the text in a cell.
fn text_bytes(cell: &Lazy) -> usize {
    match cell {
        Lazy::Value(v) => match v.plain() {
            Value::Text(t) => t.len(),
            _ => 0,
        },
        _ => 0,
    }
}

impl Column {
    /// A packed column of these chunks.
    pub(crate) fn packed(chunks: Vec<Chunk>) -> Self {
        let mut starts = Vec::with_capacity(chunks.len() + 1);
        let mut rows = 0;
        starts.push(0);
        for c in &chunks {
            rows += c.len();
            starts.push(rows);
        }
        Self(Repr::Packed(Arc::new(Packed {
            chunks,
            starts,
            cells: OnceLock::new(),
            bytes: OnceLock::new(),
        })))
    }

    /// A packed column of `rows` nulls.
    pub(crate) fn nulls(rows: usize) -> Self {
        Self::packed(vec![Chunk::Arrow(Arc::new(NullArray::new(rows)))])
    }

    pub fn len(&self) -> usize {
        match &self.0 {
            Repr::Cells(c) => c.len(),
            Repr::Packed(p) => p.rows(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Memory that the column takes, without the cells that were unpacked from it.
    pub(crate) fn bytes(&self) -> usize {
        match &self.0 {
            Repr::Cells(c) => loose_bytes(c),
            Repr::Packed(p) => *p.bytes.get_or_init(|| {
                p.chunks
                    .iter()
                    .fold(0, |sum, c| usize::saturating_add(sum, c.bytes()))
            }),
        }
    }

    pub(crate) fn is_packed(&self) -> bool {
        matches!(self.0, Repr::Packed(_))
    }

    /// The chunks of a packed column.
    pub(crate) fn chunks(&self) -> Option<&[Chunk]> {
        match &self.0 {
            Repr::Cells(_) => None,
            Repr::Packed(p) => Some(&p.chunks),
        }
    }

    /// The column as chunks: one of loose cells when it is not packed.
    pub(crate) fn to_chunks(&self) -> Vec<Chunk> {
        match &self.0 {
            Repr::Cells(c) => vec![Chunk::Cells(c.clone())],
            Repr::Packed(p) => p.chunks.clone(),
        }
    }

    /// All cells. Unpacks a packed column (once).
    pub fn cells(&self) -> &Arc<Vec<Lazy>> {
        match &self.0 {
            Repr::Cells(c) => c,
            Repr::Packed(p) => p.cells.get_or_init(|| {
                let mut out = Vec::with_capacity(p.rows());
                for c in &p.chunks {
                    c.append_to(0..c.len(), &mut out);
                }
                Arc::new(out)
            }),
        }
    }

    /// Puts the cells of `rows` in `out` (rows past the end are left out), without unpacking the
    /// rest of the column.
    pub(crate) fn window(&self, rows: Range<usize>, out: &mut Vec<Lazy>) {
        out.clear();
        let rows = rows.start.min(self.len())..rows.end.min(self.len());
        let p = match &self.0 {
            Repr::Cells(c) => return out.extend_from_slice(c.get(rows).unwrap_or_default()),
            Repr::Packed(p) => p,
        };
        if let Some(c) = p.cells.get() {
            return out.extend_from_slice(c.get(rows).unwrap_or_default());
        }
        let first = p.starts.partition_point(|&s| s <= rows.start).max(1) - 1;
        for (chunk, &start) in p.chunks.iter().zip(&p.starts).skip(first) {
            if start >= rows.end {
                break;
            }
            let from = rows.start.max(start) - start;
            let to = rows.end.min(start + chunk.len()) - start;
            if from < to {
                chunk.append_to(from..to, out);
            }
        }
    }

    /// The cell of one row, without unpacking the column.
    pub(crate) fn get_cell(&self, row: usize) -> Option<Lazy> {
        if let Repr::Cells(c) = &self.0 {
            return c.get(row).cloned();
        }
        let mut out = Vec::with_capacity(1);
        self.window(row..row.checked_add(1)?, &mut out);
        out.pop()
    }

    /// The cells of `rows`, which are ascending and unique. A packed column stays packed.
    pub(crate) fn take_ascending(&self, rows: &[usize]) -> Column {
        let p = match &self.0 {
            Repr::Cells(_) => return self.take(rows),
            Repr::Packed(p) => p,
        };
        if rows.len() == p.rows() {
            return self.clone();
        }
        let mut rest = rows;
        let mut chunks = Vec::new();
        for (chunk, &start) in p.chunks.iter().zip(&p.starts) {
            let end = start + chunk.len();
            let (here, after) = rest.split_at(rest.partition_point(|&r| r < end));
            rest = after;
            if here.is_empty() {
                continue;
            }
            if here.len() == chunk.len() {
                chunks.push(chunk.clone());
                continue;
            }
            chunks.push(match chunk {
                Chunk::Arrow(a) => {
                    let picked: UInt32Array = here
                        .iter()
                        .map(|&r| u32::try_from(r - start).ok())
                        .collect();
                    match take(a.as_ref(), &picked, None) {
                        Ok(a) => Chunk::Arrow(a),
                        Err(_) => {
                            let mut cells = Vec::with_capacity(chunk.len());
                            chunk.append_to(0..chunk.len(), &mut cells);
                            Chunk::Cells(Arc::new(pick(&cells, here, start)))
                        }
                    }
                }
                Chunk::Cells(c) => Chunk::Cells(Arc::new(pick(c, here, start))),
            });
        }
        Column::packed(chunks)
    }

    /// The cells of `rows`, in any order; unpacks the column.
    pub(crate) fn take(&self, rows: &[usize]) -> Column {
        Arc::new(pick(self.cells(), rows, 0)).into()
    }

    /// Replaces cells that are not in an Arrow array: `f` gets them per chunk and returns the new
    /// ones, or `None` when nothing changes. `None` when no chunk changes.
    pub(crate) fn map_loose(
        &self,
        mut f: impl FnMut(&[Lazy]) -> Result<Option<Vec<Lazy>>, MError>,
    ) -> Result<Option<Column>, MError> {
        let p = match &self.0 {
            Repr::Cells(c) => return Ok(f(c)?.map(|c| Arc::new(c).into())),
            Repr::Packed(p) => p,
        };
        let mut changed = false;
        let mut chunks = Vec::with_capacity(p.chunks.len());
        for c in &p.chunks {
            let new = match c {
                Chunk::Arrow(_) => None,
                Chunk::Cells(cells) => f(cells)?,
            };
            chunks.push(match new {
                Some(cells) => {
                    changed = true;
                    Chunk::Cells(Arc::new(cells))
                }
                None => c.clone(),
            });
        }
        Ok(changed.then(|| Column::packed(chunks)))
    }
}

/// The cells of `rows`, counted from `start`.
fn pick(cells: &[Lazy], rows: &[usize], start: usize) -> Vec<Lazy> {
    rows.iter()
        .map(|&r| {
            r.checked_sub(start)
                .and_then(|r| cells.get(r))
                .cloned()
                .unwrap_or(Lazy::Value(Value::Null))
        })
        .collect()
}

impl From<Arc<Vec<Lazy>>> for Column {
    fn from(cells: Arc<Vec<Lazy>>) -> Self {
        Self(Repr::Cells(cells))
    }
}

impl fmt::Debug for Column {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Column")
            .field("rows", &self.len())
            .field("packed", &self.is_packed())
            .finish()
    }
}

impl Deref for Column {
    type Target = [Lazy];

    fn deref(&self) -> &[Lazy] {
        self.cells()
    }
}

/// Builds a packed column cell by cell.
#[derive(Default)]
pub(crate) struct ColumnBuilder {
    chunks: Vec<Chunk>,
    pending: Vec<Lazy>,
    pending_text: usize,
    bytes: usize,
}

impl ColumnBuilder {
    /// Adds a cell, and packs the chunk when it is full.
    pub fn push(&mut self, cell: Lazy) {
        self.pending_text = self.pending_text.saturating_add(text_bytes(&cell));
        self.pending.push(cell);
        if self.pending.len() >= CHUNK_ROWS {
            self.flush();
        }
    }

    /// Memory of the chunks so far, and of the texts that are not in a chunk yet.
    pub fn bytes(&self) -> usize {
        self.bytes.saturating_add(self.pending_text)
    }

    /// Packs the cells that are not in a chunk yet.
    pub fn flush(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let cells = std::mem::take(&mut self.pending);
        self.pending_text = 0;
        let chunk = match pack(&cells) {
            Some(a) => Chunk::Arrow(a),
            None => Chunk::Cells(Arc::new(cells)),
        };
        self.bytes = self.bytes.saturating_add(chunk.bytes());
        self.chunks.push(chunk);
    }

    pub fn finish(mut self) -> Column {
        self.flush();
        Column::packed(self.chunks)
    }
}

/// The Arrow array with exactly these cells; `None` when they differ in kind, are not all plain
/// values, or would lose digits (nanoseconds).
fn pack(cells: &[Lazy]) -> Option<ArrayRef> {
    macro_rules! packed {
        ($arr:ty, |$v:ident| $conv:expr) => {{
            let mut out = Vec::with_capacity(cells.len());
            for c in cells {
                out.push(match c {
                    Lazy::Value(Value::Null) => None,
                    Lazy::Value($v) => Some($conv?),
                    _ => return None,
                });
            }
            Some(Arc::new(<$arr>::from(out)) as ArrayRef)
        }};
    }
    let first = cells.iter().find_map(|c| match c {
        Lazy::Value(Value::Null) => None,
        other => Some(other),
    });
    let array = match first {
        None => return Some(Arc::new(NullArray::new(cells.len()))),
        Some(Lazy::Value(Value::Number(_))) => packed!(Float64Array, |v| match v {
            Value::Number(n) => Some(*n),
            _ => None,
        }),
        Some(Lazy::Value(Value::Text(_))) => {
            let bytes = cells.iter().try_fold(0i32, |sum, c| match c {
                Lazy::Value(Value::Text(t)) => sum.checked_add(i32::try_from(t.len()).ok()?),
                _ => Some(sum),
            });
            bytes?;
            packed!(StringArray, |v| match v {
                Value::Text(t) => Some(&**t),
                _ => None,
            })
        }
        Some(Lazy::Value(Value::Logical(_))) => packed!(BooleanArray, |v| match v {
            Value::Logical(b) => Some(*b),
            _ => None,
        }),
        Some(Lazy::Value(Value::Date(_))) => packed!(Date32Array, |v| match v {
            Value::Date(d) => Some(crate::stdlib::convert::date_to_epoch_days(*d)),
            _ => None,
        }),
        Some(Lazy::Value(Value::DateTime(_))) => {
            packed!(TimestampMicrosecondArray, |v| match v {
                Value::DateTime(d) => Some(crate::stdlib::convert::datetime_to_epoch_micros(*d)),
                _ => None,
            })
        }
        _ => None,
    }?;
    let exact = match array.data_type() {
        ArrowType::Timestamp(TimeUnit::Microsecond, _) => unpacked_same(&array, cells),
        _ => true,
    };
    exact.then_some(array)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]

    use super::*;

    fn number(n: usize) -> Lazy {
        Lazy::Value(Value::Number(n as f64))
    }

    fn build(cells: impl IntoIterator<Item = Lazy>) -> Column {
        let mut b = ColumnBuilder::default();
        for c in cells {
            b.push(c);
        }
        b.finish()
    }

    fn values(cells: &[Lazy]) -> Vec<Value> {
        cells.iter().map(|c| c.resolved().unwrap()).collect()
    }

    #[test]
    fn a_window_over_chunks_is_the_same_as_the_cells() {
        let rows = CHUNK_ROWS * 2 + 10;
        let c = build((0..rows).map(number));
        let mut out = Vec::new();

        c.window(CHUNK_ROWS - 2..CHUNK_ROWS * 2 + 3, &mut out);

        assert_eq!(
            values(&out),
            values(&c.cells()[CHUNK_ROWS - 2..CHUNK_ROWS * 2 + 3])
        );
        c.window(rows - 1..rows + 5, &mut out);
        assert_eq!(values(&out), [Value::Number((rows - 1) as f64)]);
        c.window(rows + 1..rows + 5, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn taking_rows_keeps_a_column_packed() {
        let rows = CHUNK_ROWS + 10;
        let c = build((0..rows).map(number));
        let keep = [0, 7, CHUNK_ROWS - 1, CHUNK_ROWS, rows - 1];

        let taken = c.take_ascending(&keep);

        assert!(taken.is_packed());
        assert_eq!(
            values(&taken),
            keep.map(|r| Value::Number(r as f64)).to_vec()
        );
    }

    #[test]
    fn looking_at_one_cell_does_not_unpack_the_column() {
        let c = build((0..CHUNK_ROWS * 2).map(number));
        let t = crate::value::TableValue::new(vec!["n".into()], Vec::new(), vec![c]).unwrap();

        let cell = t.peek(CHUNK_ROWS + 3, 0);

        assert!(
            matches!(cell, Some(Lazy::Value(Value::Number(n))) if n == (CHUNK_ROWS + 3) as f64)
        );
        let Repr::Packed(p) = &t.columns()[0].0 else {
            panic!("a packed column");
        };
        assert!(p.cells.get().is_none());
    }

    #[test]
    fn long_texts_count_before_their_chunk_is_full() {
        let mut b = ColumnBuilder::default();

        for _ in 0..3 {
            b.push(Lazy::Value(Value::text("x".repeat(1_000))));
        }

        assert_eq!(b.bytes(), 3_000);
    }

    #[test]
    fn mixed_values_and_nanoseconds_stay_exact() {
        let fine = chrono::NaiveDate::from_ymd_opt(2024, 1, 2)
            .and_then(|d| d.and_hms_nano_opt(3, 4, 5, 123_456_789))
            .unwrap();
        let mixed = [
            number(1),
            Lazy::Value(Value::text("a")),
            Lazy::Value(Value::Null),
        ];
        let times = [Lazy::Value(Value::DateTime(fine)), Lazy::Value(Value::Null)];

        assert_eq!(values(&build(mixed.clone())), values(&mixed));
        assert_eq!(values(&build(times.clone())), values(&times));
    }
}
