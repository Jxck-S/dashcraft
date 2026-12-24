// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
// Source: crates/pbix/src/structural.rs (encoding)
//! Encoding of the new storage a structural write needs: columns (dictionary, segments,
//! `.hidx`, `H$`), row numbers, relationship indexes (`R$`) and user hierarchies (`U$`).

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use super::DataModelError as Error;
use super::store::{ColumnEncoding, Store, binary_text, decode_limits, ids_to_values};
use super::{
    Changes, MAX_ROWS, PartitionRows, StructuralData, TableValues, eq, find, structural, to_i64,
};
use crate::metadata::DictionaryEncoding;
use crate::metadata::write::model::{Column, DataType, Relationship, SemanticModel, Table};
use crate::metadata::write::structural::user_hierarchies;
use crate::metadata::write::{
    AttributeHierarchyData, ColumnStatistics, ColumnStorageData, DictionaryData, EncodedData,
    EncodedHierarchy, EncodedNewColumn, EncodedPartition, EncodedRelationship, EncodedTable,
    PartitionSegments, SegmentMap, SystemColumnData, SystemTableData, UserHierarchyDef,
    column_available_in_mdx,
};
use crate::vertipaq::encode::{ColumnStats, EncodedColumn};
use crate::vertipaq::system::{
    self, AttributeHierarchy, AttributeHierarchyOptions, Collation, EquivalenceKey, TextStorage,
    UserHierarchyLevel, build_attribute_hierarchy_with, build_relationship_index,
    build_user_hierarchy,
};
use crate::vertipaq::{
    CellValue, EncodeOptions, EncodingRequest, ValueParams, decode_idf, encode_column_with_ids,
    encode_row_number, encode_row_number_from, parse_dictionary, parse_idfmeta,
};

/// A column encoded for a structural write, with what relationships and sort-by columns need.
#[derive(Clone)]
pub(super) struct Encoded {
    storage: ColumnStorageData,
    /// Every distinct data id with its value (blank: id 2, `Null`).
    entries: Vec<(u32, CellValue)>,
    /// The data id of each row.
    ids: Vec<u32>,
    /// Attribute-hierarchy members in sort order (`None` without a hierarchy).
    members: Option<Vec<u32>>,
}

/// Keys (from data ids or values) of one relationship end.
struct End<'e> {
    /// Distinct (data id, value) of the column.
    entries: Vec<(u32, CellValue)>,
    /// Value of each row.
    rows: Cow<'e, [CellValue]>,
}

pub(super) struct Encoder<'e> {
    pub model: &'e SemanticModel,
    pub data: &'e StructuralData,
    pub partitions: &'e [PartitionRows],
    pub collation: Collation,
    /// Relationship key equality: the stored-text identity of the model's culture, applied to
    /// stored values (en-US: `a` = `A` but `à` ≠ `À`).
    pub keys: TextStorage,
    /// Encoded new columns by lower-cased (table, column), shared between stages.
    pub cache: HashMap<(String, String), Encoded>,
    /// Rows per segment.
    pub segment_rows: u64,
}

/// The key of a column in [`Encoder::cache`].
fn cache_key(table: &str, c: &Column) -> (String, String) {
    (table.to_lowercase(), c.name.to_lowercase())
}

/// The encoder's data type of a model data type (`None`: cannot be stored).
pub(super) fn logical_type(t: DataType) -> Option<pbi_model::DataType> {
    Some(match t {
        DataType::String => pbi_model::DataType::String,
        DataType::Int64 => pbi_model::DataType::Int64,
        DataType::Double => pbi_model::DataType::Double,
        DataType::Decimal => pbi_model::DataType::Decimal,
        DataType::DateTime => pbi_model::DataType::DateTime,
        DataType::Boolean => pbi_model::DataType::Boolean,
        DataType::Binary => pbi_model::DataType::Binary,
        _ => return None,
    })
}

fn table_values<'d>(data: &'d StructuralData, table: &str) -> Option<&'d TableValues> {
    find(&data.tables, table, |t| &t.name)
}

fn is_hash(s: &ColumnStats) -> bool {
    matches!(s.kind, DictionaryEncoding::Hash)
}

fn cardinalities(r: &Relationship) -> (String, String) {
    let card = |c: &Option<String>, d: &str| c.as_deref().unwrap_or(d).to_ascii_lowercase();
    (
        card(&r.from_cardinality, "many"),
        card(&r.to_cardinality, "one"),
    )
}

impl<'e> Encoder<'e> {
    fn model_table(&self, name: &str) -> Option<&'e Table> {
        let model: &'e SemanticModel = self.model;
        find(&model.tables, name, |t| &t.name)
    }

    /// Rows of each partition of a new or replaced table: empty for one partition; for
    /// several, the caller's [`PartitionRows`], which must cover every row.
    fn partition_counts(&self, t: &Table, rows: usize) -> Result<Vec<u64>, Error> {
        if t.partitions.len() <= 1 {
            return Ok(Vec::new());
        }
        let object = format!("table '{}'", t.name);
        let counts = self
            .partitions
            .iter()
            .find(|p| eq(&p.table, &t.name))
            .map(|p| p.rows.clone())
            .ok_or_else(|| {
                structural(format!(
                    "{object}: {} partitions, but the rows of each were not given",
                    t.partitions.len()
                ))
            })?;
        let total = counts.iter().fold(0u64, |a, &n| a.saturating_add(n));
        if counts.len() != t.partitions.len() || total != rows as u64 {
            return Err(structural(format!(
                "{object}: {} partition row counts adding up to {total}, for {} partitions and {rows} rows",
                counts.len(),
                t.partitions.len()
            )));
        }
        Ok(counts)
    }

    /// Every table and column that needs data has it, with consistent row counts.
    pub(super) fn check_data(&self, ch: &Changes) -> Result<(), Error> {
        let mut problems = Vec::new();
        for name in ch.tables_needing_data() {
            let Some(t) = self.model_table(name) else {
                continue;
            };
            let Some(v) = table_values(self.data, name) else {
                problems.push(format!("table '{name}': no data was supplied"));
                continue;
            };
            let rows = v.rows();
            if rows > MAX_ROWS {
                problems.push(format!("table '{name}': more than {MAX_ROWS} rows"));
            }
            for c in t.columns.iter().filter(|c| !c.is_row_number()) {
                match find(&v.columns, &c.name, |x| &x.name) {
                    None => {
                        problems.push(format!("column '{name}'[{}]: no data was supplied", c.name))
                    }
                    Some(cv) if cv.values.len() != rows => problems.push(format!(
                        "column '{name}'[{}]: {} values, the table has {rows} rows",
                        c.name,
                        cv.values.len()
                    )),
                    Some(_) => {}
                }
                if logical_type(c.data_type).is_none() {
                    problems.push(format!(
                        "column '{name}'[{}]: data type {} cannot be stored",
                        c.name,
                        c.data_type.as_tmsl().unwrap_or("unknown")
                    ));
                }
            }
        }
        for (table, column) in &ch.added_columns {
            let has = self
                .data
                .columns
                .iter()
                .any(|c| eq(&c.table, table) && eq(&c.column, column));
            if !has {
                problems.push(format!("column '{table}'[{column}]: no data was supplied"));
            }
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(structural(problems.join("; ")))
        }
    }

    /// How the engine stores the text of column `c` of `table`: per the model's culture, trimmed
    /// when it comes from an import partition (not from DAX).
    fn text_storage(&self, table: &str, c: &Column) -> TextStorage {
        let calculated_table = self.model_table(table).is_some_and(|t| {
            t.partitions
                .iter()
                .any(|p| p.source_type.eq_ignore_ascii_case("calculated"))
        });
        let imported = c.expression.is_none() && !calculated_table;
        TextStorage::for_culture(self.model.culture.as_deref().unwrap_or("en-US"), imported)
    }

    /// Whether `(table, column)` is stored as a unique "one" end of a relationship of the edited
    /// model (hash-encoded): the to end of a many-to-one relationship, either end of a
    /// one-to-one one.
    fn is_to_end(&self, table: &str, column: &str) -> bool {
        self.model.relationships.iter().any(|r| {
            let (from_card, to_card) = cardinalities(r);
            let to = eq(&r.to_table, table) && eq(&r.to_column, column);
            let from = eq(&r.from_table, table) && eq(&r.from_column, column);
            (to_card == "one" && to) || (from_card == "one" && to_card == "one" && from)
        })
    }

    /// The values of a new or replaced table's column, or of a new column.
    fn values_of(&self, table: &str, column: &str) -> Option<&'e [CellValue]> {
        let data: &'e StructuralData = self.data;
        if let Some(t) = table_values(data, table) {
            return find(&t.columns, column, |c| &c.name).map(|c| c.values.as_slice());
        }
        data.columns
            .iter()
            .find(|c| eq(&c.table, table) && eq(&c.column, column))
            .map(|c| c.values.as_slice())
    }

    /// `values` as the engine stores them: text canonicalized per [`Self::text_storage`] (one
    /// spelling per equivalent value, the first one seen; imported values lose trailing blanks).
    /// `None`: `values` are already so.
    fn stored_text(&self, table: &str, c: &Column, values: &[CellValue]) -> Option<Vec<CellValue>> {
        if c.data_type != DataType::String {
            return None;
        }
        let canonical = self.text_storage(table, c).canonicalize(values);
        (canonical.as_slice() != values).then_some(canonical)
    }

    /// A new column of a table of several partitions: the segments of each partition (`counts`
    /// rows each, storage order), encoded with the whole column's dictionary order or value
    /// parameters so that every partition shares `e`'s dictionary, `.hidx` and `H$`. The
    /// `ColumnStorage` RLE statistics become the sums over every partition's segments, as the
    /// engine stores them.
    fn split_partitions(
        &self,
        table: &str,
        c: &Column,
        values: &[CellValue],
        counts: &[u64],
        e: &Encoded,
    ) -> Result<(ColumnStorageData, Vec<PartitionSegments>), Error> {
        let object = format!("column '{table}'[{}]", c.name);
        let fail = |e: &dyn std::fmt::Display| structural(format!("{object}: {e}"));
        let logical =
            logical_type(c.data_type).ok_or_else(|| fail(&"data type cannot be stored"))?;
        let total = counts.iter().fold(0u64, |a, &n| a.saturating_add(n));
        if total != values.len() as u64 {
            return Err(fail(&format!(
                "{} values, the partitions store {total} rows",
                values.len()
            )));
        }
        let canonical = self.stored_text(table, c, values);
        let values = canonical.as_deref().unwrap_or(values);
        let d = &e.storage.dictionary;
        let encoding = if d.kind == 1 {
            EncodingRequest::Hash
        } else {
            EncodingRequest::Value {
                params: Some(ValueParams {
                    base_id: d.base_id,
                    magnitude: d.magnitude,
                }),
            }
        };
        let seed: Vec<CellValue> = if d.kind == 1 {
            let mut entries: Vec<&(u32, CellValue)> =
                e.entries.iter().filter(|(id, _)| *id != 2).collect();
            entries.sort_by_key(|(id, _)| *id);
            entries.into_iter().map(|(_, v)| v.clone()).collect()
        } else {
            Vec::new()
        };
        let options = EncodeOptions {
            encoding,
            dictionary_seed: seed,
            segment_base_id: if c.expression.is_some() { 0 } else { 1 },
            max_rows: MAX_ROWS as u64,
            build_hidx: false,
            segment_rows: self.segment_rows,
            ..EncodeOptions::default()
        };
        let mut parts = Vec::with_capacity(counts.len());
        let (mut rle, mut others) = (0u64, 0u64);
        let mut at = 0usize;
        for &n in counts {
            let n = usize::try_from(n).map_err(|_| fail(&"partition too large"))?;
            let end = at
                .checked_add(n)
                .ok_or_else(|| fail(&"partition too large"))?;
            let slice = values
                .get(at..end)
                .ok_or_else(|| fail(&"partition rows out of range"))?;
            at = end;
            let (p, _) = encode_column_with_ids(slice, &logical, &options).map_err(|e| fail(&e))?;
            // The seed holds every value: a partition with values sees the whole dictionary.
            if d.kind == 1 && p.stats.distinct_values > 0 && i64::from(p.stats.last_id) != d.last_id
            {
                return Err(fail(
                    &"internal check failed: a partition's dictionary differs",
                ));
            }
            rle = rle.saturating_add(p.stats.rle_runs());
            others = others.saturating_add(p.stats.others_rle_runs());
            parts.push(PartitionSegments {
                segment_count: to_i64(p.stats.segment_count()),
                idf: p.idf,
                idfmeta: p.idfmeta,
                rows: to_i64(n as u64),
            });
        }
        let mut data = e.storage.clone();
        data.statistics.rle_runs = to_i64(rle);
        data.statistics.others_rle_runs = to_i64(others);
        if let Some(first) = parts.first() {
            data.idf = first.idf.clone();
            data.idfmeta = first.idfmeta.clone();
            data.segment_count = first.segment_count;
        }
        Ok((data, parts))
    }

    fn encode(
        &mut self,
        table: &str,
        c: &Column,
        values: &[CellValue],
        store: &Store<'_>,
    ) -> Result<Encoded, Error> {
        let key = cache_key(table, c);
        if let Some(e) = self.cache.get(&key) {
            return Ok(e.clone());
        }
        let out = self.encoded(table, c, values, store)?;
        self.cache.insert(key, out.clone());
        Ok(out)
    }

    /// The column encoded: [`Self::encode`] without the cache.
    fn encoded(
        &self,
        table: &str,
        c: &Column,
        values: &[CellValue],
        store: &Store<'_>,
    ) -> Result<Encoded, Error> {
        let object = format!("column '{table}'[{}]", c.name);
        let fail = |e: &dyn std::fmt::Display| structural(format!("{object}: {e}"));
        let logical =
            logical_type(c.data_type).ok_or_else(|| fail(&"data type cannot be stored"))?;
        let options = EncodeOptions {
            encoding: if self.is_to_end(table, &c.name) {
                EncodingRequest::Hash
            } else {
                EncodingRequest::Auto
            },
            segment_base_id: if c.expression.is_some() { 0 } else { 1 },
            max_rows: MAX_ROWS as u64,
            segment_rows: self.segment_rows,
            ..EncodeOptions::default()
        };
        // Text as the engine stores it: one dictionary entry per equivalent string (the first one
        // seen), so "a" after "A" reads back as "A"; imported values lose trailing blanks.
        let canonical = self.stored_text(table, c, values);
        let values = canonical.as_deref().unwrap_or(values);
        let (enc, _) = encode_column_with_ids(values, &logical, &options).map_err(|e| fail(&e))?;
        let s = &enc.stats;
        // Read the written column back: the data ids every row got.
        let meta = parse_idfmeta(&enc.idfmeta).map_err(|e| fail(&e))?;
        let mut ids = Vec::new();
        decode_idf(&enc.idf, &meta, MAX_ROWS as u64, &mut ids).map_err(|e| fail(&e))?;
        let dictionary = match &enc.dictionary {
            Some(d) => Some(parse_dictionary(d, &decode_limits()).map_err(|e| fail(&e))?),
            None => None,
        };
        let encoding = if is_hash(s) {
            ColumnEncoding::hash(Some(c.data_type))
        } else {
            ColumnEncoding::value(s.base_id, s.magnitude, Some(c.data_type))
        };
        // Round trip: the stored values must be the given ones.
        let entries = read_back(&ids, dictionary.as_ref(), encoding, values)
            .map_err(|e| fail(&e))?
            .ok_or_else(|| {
                fail(&"internal check failed: the encoded column does not decode to its values")
            })?;

        let in_mdx = column_available_in_mdx(&c.extra);
        let mut members = None;
        let hierarchy = if in_mdx && values.is_empty() {
            // A column without rows: no dictionary file, no `H$` table, nothing materialized,
            // as the engine stores an empty table.
            members = Some(Vec::new());
            Some(AttributeHierarchyData {
                materialization_type: 2,
                distinct_data_count: 0,
                min_value: None,
                max_value: None,
                string_value_max_length: 0,
                hidx: None,
                system_table: None,
            })
        } else if in_mdx {
            let sort_keys = match c.sort_by_column.as_deref() {
                Some(by) => Some(self.sort_keys(table, by, &ids, store)?),
                None => None,
            };
            let h = build_attribute_hierarchy_with(
                &entries,
                &self.collation,
                &AttributeHierarchyOptions {
                    sort_by: sort_keys.as_deref(),
                    id_to_pos: is_hash(s),
                },
            )
            .map_err(|e| fail(&e))?;
            let hierarchy = AttributeHierarchyData {
                materialization_type: h.materialization_type,
                distinct_data_count: to_i64(h.distinct_data_count),
                min_value: h.min_value.as_ref().map(value_text),
                max_value: h.max_value.as_ref().map(value_text),
                string_value_max_length: to_i64(h.string_value_max_length),
                hidx: if is_hash(s) { None } else { enc.hidx.clone() },
                system_table: Some(system_table(&h.table).map_err(|e| fail(&e))?),
            };
            members = Some(h.members);
            Some(hierarchy)
        } else {
            None
        };
        let mut dictionary = dictionary_data(&enc);
        if values.is_empty() {
            dictionary.file = None;
        }
        let storage = ColumnStorageData {
            idf: enc.idf.clone(),
            idfmeta: enc.idfmeta.clone(),
            segment_count: to_i64(s.segment_count()),
            dictionary,
            statistics: statistics(s),
            hierarchy,
        };
        Ok(Encoded {
            storage,
            entries,
            ids,
            members,
        })
    }

    /// Sort key of each data id: the sort-by column's value on the first row carrying it.
    fn sort_keys(
        &self,
        table: &str,
        by: &str,
        ids: &[u32],
        store: &Store<'_>,
    ) -> Result<Vec<(u32, CellValue)>, Error> {
        let stored;
        let values = match self.values_of(table, by) {
            Some(v) => v,
            None => {
                let s = store.column(table, by).map_err(structural)?;
                stored = s
                    .values()
                    .map_err(|e| structural(format!("'{table}'[{by}]: {e}")))?;
                stored.as_slice()
            }
        };
        if values.len() != ids.len() {
            return Err(structural(format!(
                "column '{table}'[{by}] (sort-by column) has {} rows, not {}",
                values.len(),
                ids.len()
            )));
        }
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for (id, v) in ids.iter().zip(values) {
            if seen.insert(*id) {
                out.push((*id, v.clone()));
            }
        }
        Ok(out)
    }

    /// The keys of a relationship end, as stored: new values when the column is being written
    /// (text deduplicated and trimmed as the engine stores it), else decoded from the backup.
    fn end(&mut self, table: &str, column: &str, store: &Store<'_>) -> Result<End<'e>, Error> {
        if let Some(values) = self.values_of(table, column) {
            let c = self
                .model_table(table)
                .and_then(|t| find(&t.columns, column, |x| &x.name))
                .ok_or_else(|| structural(format!("column '{table}'[{column}] not found")))?;
            let e = self.encode(table, c, values, store)?;
            let rows = self
                .stored_text(table, c, values)
                .map_or(Cow::Borrowed(values), Cow::Owned);
            return Ok(End {
                entries: e.entries,
                rows,
            });
        }
        let s = store.column(table, column).map_err(structural)?;
        let fail = |e: String| structural(format!("'{table}'[{column}]: {e}"));
        let rows = s.values().map_err(fail)?;
        let entries = match (&s.dictionary, s.encoding.hash) {
            (Some(d), true) => {
                let n = u32::try_from(d.len()).map_err(|_| structural("dictionary too large"))?;
                let mut ids: Vec<u32> = (0..n).filter_map(|i| i.checked_add(3)).collect();
                if s.ids.contains(&2) {
                    ids.insert(0, 2);
                }
                let values = s.values_for(&ids).map_err(fail)?;
                ids.into_iter().zip(values).collect()
            }
            _ => s.distinct_entries().map_err(fail)?,
        };
        Ok(End {
            entries,
            rows: Cow::Owned(rows),
        })
    }

    /// Options of a table's row-number column.
    fn row_number_options(&self) -> EncodeOptions {
        EncodeOptions {
            max_rows: MAX_ROWS as u64,
            segment_rows: self.segment_rows,
            ..EncodeOptions::default()
        }
    }

    /// The encoded data of one stage.
    pub(super) fn encode_stage(
        &mut self,
        ch: &Changes,
        stage: &SemanticModel,
        store: &Store<'_>,
    ) -> Result<EncodedData, Error> {
        let mut out = EncodedData::default();
        for name in &ch.added_tables {
            let Some(t) = find(&stage.tables, name, |x| &x.name) else {
                continue;
            };
            let Some(v) = table_values(self.data, name) else {
                return Err(structural(format!("table '{name}': no data was supplied")));
            };
            let rows = v.rows();
            let counts = self.partition_counts(t, rows)?;
            let rn_options = self.row_number_options();
            let rn = encode_row_number(rows as u64, &rn_options)
                .map_err(|e| structural(format!("table '{name}': {e}")))?;
            let mut segment_map = SegmentMap::partition(
                to_i64(rows as u64),
                to_i64(rn.stats.segment_count()),
                to_i64(rn.stats.records_per_segment),
            );
            let mut row_number = row_number_data(&rn, rows);
            // Several partitions: row numbers continue across them (engine-observed).
            let mut parts: Vec<EncodedPartition> = Vec::with_capacity(counts.len());
            let (mut first, mut segments, mut rle) = (0u64, 0u64, 0u64);
            for &n in &counts {
                let p = encode_row_number_from(first, n, &rn_options)
                    .map_err(|e| structural(format!("table '{name}': {e}")))?;
                first = first.saturating_add(n);
                segments = segments.saturating_add(p.stats.segment_count());
                rle = rle.saturating_add(p.stats.rle_runs());
                parts.push(EncodedPartition {
                    segment_map: SegmentMap::partition(
                        to_i64(n),
                        to_i64(p.stats.segment_count()),
                        to_i64(p.stats.records_per_segment),
                    ),
                    row_number: PartitionSegments {
                        segment_count: to_i64(p.stats.segment_count()),
                        idf: p.idf,
                        idfmeta: p.idfmeta,
                        rows: to_i64(n),
                    },
                    columns: Vec::new(),
                });
            }
            if !parts.is_empty() {
                segment_map = SegmentMap::partition(
                    segment_map.record_count,
                    to_i64(segments),
                    segment_map.records_per_segment,
                );
                row_number.segment_count = to_i64(segments);
                row_number.statistics.rle_runs = to_i64(rle);
            }
            let mut columns = Vec::new();
            for c in t.columns.iter().filter(|c| !c.is_row_number()) {
                let values = find(&v.columns, &c.name, |x| &x.name)
                    .map(|x| x.values.as_slice())
                    .ok_or_else(|| {
                        structural(format!("column '{name}'[{}]: no data was supplied", c.name))
                    })?;
                let e = self.encode(&t.name, c, values, store)?;
                if parts.is_empty() {
                    columns.push((c.name.clone(), e.storage));
                    continue;
                }
                let (data, segs) = self.split_partitions(&t.name, c, values, &counts, &e)?;
                for (p, seg) in parts.iter_mut().zip(segs) {
                    p.columns.push((c.name.clone(), seg));
                }
                columns.push((c.name.clone(), data));
            }
            out.tables.push(EncodedTable {
                name: t.name.clone(),
                segment_map,
                row_number,
                columns,
                partitions: parts,
            });
        }
        for (table, column) in &ch.added_columns {
            let Some(c) = find(&stage.tables, table, |x| &x.name)
                .and_then(|t| find(&t.columns, column, |x| &x.name))
            else {
                continue;
            };
            let values = self.values_of(table, column).ok_or_else(|| {
                structural(format!("column '{table}'[{column}]: no data was supplied"))
            })?;
            if let Some(stored) = store.table_rows(table)
                && stored != values.len() as u64
            {
                return Err(structural(format!(
                    "column '{table}'[{column}]: {} values, the table stores {stored} rows",
                    values.len()
                )));
            }
            let e = self.encode(table, c, values, store)?;
            let counts = store.partition_rows(table).unwrap_or_default();
            let (data, partitions) = if counts.len() > 1 {
                self.split_partitions(table, c, values, &counts, &e)?
            } else {
                (e.storage, Vec::new())
            };
            out.columns.push(EncodedNewColumn {
                table: table.clone(),
                column: column.clone(),
                data,
                partitions,
            });
        }
        for name in &ch.added_relationships {
            let Some(r) = stage.relationships.iter().find(|r| &r.name == name) else {
                continue;
            };
            if let Some(e) = self.relationship(r, store)? {
                out.relationships.push(e);
            }
        }
        for (table, name) in &ch.added_hierarchies {
            let Some(t) = find(&stage.tables, table, |x| &x.name) else {
                continue;
            };
            let Some(def) = find(&user_hierarchies(t), name, |h| &h.name).cloned() else {
                continue;
            };
            out.hierarchies.push(self.hierarchy(t, &def, store)?);
        }
        Ok(out)
    }

    /// The `U$` node table of a new user hierarchy: each level's data ids (new values, else the
    /// stored column) and attribute-hierarchy order (the encoder's, else the stored `H$`).
    fn hierarchy(
        &mut self,
        t: &Table,
        def: &UserHierarchyDef,
        store: &Store<'_>,
    ) -> Result<EncodedHierarchy, Error> {
        let object = format!("hierarchy '{}'[{}]", t.name, def.name);
        let fail = |e: &dyn std::fmt::Display| structural(format!("{object}: {e}"));
        let mut levels = Vec::with_capacity(def.levels.len());
        for (level, column) in &def.levels {
            let c = find(&t.columns, column, |x| &x.name)
                .ok_or_else(|| fail(&format!("level `{level}`: no column `{column}`")))?;
            let (ids, members) = match self.values_of(&t.name, &c.name) {
                Some(values) => {
                    let e = self.encode(&t.name, c, values, store)?;
                    let members = e.members.ok_or_else(|| {
                        fail(&format!(
                            "level `{level}`: column `{column}` has no attribute hierarchy"
                        ))
                    })?;
                    (e.ids, members)
                }
                None => {
                    let s = store.column(&t.name, &c.name).map_err(structural)?;
                    (
                        s.ids,
                        store
                            .hierarchy_members(&t.name, &c.name)
                            .map_err(structural)?,
                    )
                }
            };
            levels.push((
                ids,
                AttributeHierarchy::from_members(members).map_err(|e| fail(&e))?,
            ));
        }
        let refs: Vec<UserHierarchyLevel<'_>> = levels
            .iter()
            .map(|(ids, h)| UserHierarchyLevel {
                data_ids: ids,
                hierarchy: h,
            })
            .collect();
        let u = build_user_hierarchy(&refs).map_err(|e| fail(&e))?;
        Ok(EncodedHierarchy {
            table: t.name.clone(),
            name: def.name.clone(),
            nodes: system_table(&u.table).map_err(|e| fail(&e))?,
            level_starts: u.level_starts,
        })
    }

    /// The stored index(es) of a new relationship: `None` for many-to-many (the engine stores
    /// none), one index for many-to-one, two for one-to-one.
    fn relationship(
        &mut self,
        r: &Relationship,
        store: &Store<'_>,
    ) -> Result<Option<EncodedRelationship>, Error> {
        let object = format!(
            "relationship '{}'[{}] → '{}'[{}]",
            r.from_table, r.from_column, r.to_table, r.to_column
        );
        let (from_card, to_card) = cardinalities(r);
        let one_to_one = match (from_card.as_str(), to_card.as_str()) {
            ("many", "one") => false,
            ("one", "one") => true,
            ("many", "many") => {
                // Resolved at query time: both columns must exist, blanks and duplicates are fine.
                for (t, c) in [(&r.from_table, &r.from_column), (&r.to_table, &r.to_column)] {
                    let found = self
                        .model_table(t)
                        .is_some_and(|x| find(&x.columns, c, |y| &y.name).is_some());
                    if !found {
                        return Err(structural(format!("{object}: column '{t}'[{c}] not found")));
                    }
                }
                return Ok(None);
            }
            _ => {
                return Err(structural(format!(
                    "{object}: {from_card}-to-{to_card} relationships cannot be written (use \
                     many-to-one, one-to-one or many-to-many)"
                )));
            }
        };
        let from = self.end(&r.from_table, &r.from_column, store)?;
        let to = self.end(&r.to_table, &r.to_column, store)?;
        let keys = &self.keys;
        let unique = |rows: &[CellValue], t: &str, c: &str, side: &str| {
            check_unique(rows.iter(), keys)
                .map_err(|e| structural(format!("{object}: the {side} side '{t}'[{c}] {e}")))
        };
        unique(&to.rows, &r.to_table, &r.to_column, "\"one\"")?;
        let index = |a: &End<'_>, b: &[CellValue]| {
            let index = build_relationship_index(&a.entries, b, keys)
                .map_err(|e| structural(format!("{object}: {e}")))?;
            let table =
                system_table(&index.table).map_err(|e| structural(format!("{object}: {e}")))?;
            // A blank from value has no match either: Desktop then shows the blank row too.
            let unmatched =
                index.unmatched > 0 || a.entries.iter().any(|(_, v)| matches!(v, CellValue::Null));
            Ok::<_, Error>((table, unmatched))
        };
        if one_to_one {
            unique(
                &from.rows,
                &r.from_table,
                &r.from_column,
                "from (one-to-one)",
            )?;
        }
        let (forward, unmatched) = index(&from, &to.rows)?;
        let mut out = EncodedRelationship::new(r.name.clone(), forward, unmatched);
        if one_to_one {
            out.reverse = Some(index(&to, &from.rows)?);
        }
        Ok(Some(out))
    }
}

/// The distinct entries (first-seen order) of the data ids `ids` (one per row) a column was
/// given, or `None` when they do not decode to its `values`: one id per distinct value, and
/// that id's value the same as stored ([`same_cell`]) as the given value.
pub(super) fn read_back(
    ids: &[u32],
    dictionary: Option<&crate::vertipaq::Dictionary>,
    encoding: ColumnEncoding,
    values: &[CellValue],
) -> Result<Option<Vec<(u32, CellValue)>>, String> {
    if ids.len() != values.len() {
        return Ok(None);
    }
    let exact = TextStorage::exact();
    // index into `entries` of each id met
    let mut slot: HashMap<u32, usize> = HashMap::new();
    // the id of each stored value met: values stored alike (0 and -0) have one id
    let mut id_of: HashMap<Option<KeyOf>, u32> = HashMap::new();
    let mut entries: Vec<(u32, CellValue)> = Vec::new();
    for (&id, v) in ids.iter().zip(values) {
        let b = match slot.get(&id) {
            Some(&i) => entries.get(i).map(|(_, b)| b),
            None => {
                let b = ids_to_values(&[id], dictionary, encoding, u64::MAX)?
                    .pop()
                    .unwrap_or(CellValue::Null);
                if !same_cell(&b, v) || *id_of.entry(key_of(&b, &exact)).or_insert(id) != id {
                    return Ok(None);
                }
                slot.insert(id, entries.len());
                entries.push((id, b));
                continue;
            }
        };
        if !b.is_some_and(|b| same_cell(b, v)) {
            return Ok(None);
        }
    }
    Ok(Some(entries))
}

/// Equal as stored: numbers by value (an integer stored in a double column reads back as a
/// double), text exactly.
pub(super) fn same_cell(a: &CellValue, b: &CellValue) -> bool {
    match (a, b) {
        (CellValue::Null, CellValue::Null) => true,
        (CellValue::Text(x), CellValue::Text(y)) => x == y,
        (CellValue::Binary(x), CellValue::Binary(y)) => x == y,
        (CellValue::Real(x), CellValue::Real(y)) if x.is_nan() && y.is_nan() => true,
        _ => match (
            key_of(a, &TextStorage::exact()),
            key_of(b, &TextStorage::exact()),
        ) {
            (Some(x), Some(y)) => x == y,
            _ => false,
        },
    }
}

/// Hashable key of a relationship value, text compared under `keys`.
#[derive(Hash, PartialEq, Eq)]
enum KeyOf {
    Num(u64),
    Text(EquivalenceKey),
    Bool(bool),
}

fn key_of(v: &CellValue, keys: &TextStorage) -> Option<KeyOf> {
    let num = |x: f64| KeyOf::Num(if x == 0.0 { 0 } else { x.to_bits() });
    Some(match v {
        CellValue::Null => return None,
        CellValue::Int(i) => num(*i as f64),
        CellValue::Real(x) | CellValue::DateTime(x) => num(*x),
        CellValue::Decimal(d) => num(*d as f64 / 10_000.0),
        CellValue::Bool(b) => KeyOf::Bool(*b),
        CellValue::Text(s) => KeyOf::Text(keys.equivalence_key(s)),
        CellValue::Binary(b) => KeyOf::Text(keys.equivalence_key(&binary_text(b))),
    })
}

/// The "one" side of a relationship (stored values, one per row): no blank, no duplicate under
/// `keys`.
pub(super) fn check_unique<'v>(
    rows: impl Iterator<Item = &'v CellValue>,
    keys: &TextStorage,
) -> Result<(), String> {
    let mut seen = HashSet::with_capacity(rows.size_hint().0);
    for (i, v) in rows.enumerate() {
        let Some(k) = key_of(v, keys) else {
            return Err(format!("has a blank value (row {})", i.saturating_add(1)));
        };
        if !seen.insert(k) {
            return Err(format!(
                "has duplicate values (row {}: {}); the \"one\" side must be unique",
                i.saturating_add(1),
                value_text(v)
            ));
        }
    }
    Ok(())
}

fn dictionary_data(enc: &EncodedColumn) -> DictionaryData {
    let s = &enc.stats;
    let file_len = enc.dictionary.as_ref().map_or(0, |d| d.len() as u64);
    DictionaryData {
        file: enc.dictionary.clone(),
        kind: if is_hash(s) { 1 } else { 2 },
        data_type: s.storage_type.code(),
        base_id: s.base_id,
        magnitude: s.magnitude,
        last_id: i64::from(s.last_id),
        is_nullable: s.is_nullable,
        is_unique: s.is_unique,
        is_operating_on_32: s.is_operating_on_32,
        flags: s.dictionary_flags,
        size: to_i64(s.dictionary_size.unwrap_or(file_len)),
    }
}

/// `ColumnStorage` statistics; the RLE run counts are sums over all segments, as the engine
/// stores them.
pub(super) fn statistics(s: &ColumnStats) -> ColumnStatistics {
    ColumnStatistics {
        distinct_states: to_i64(s.distinct_states),
        min_data_id: i64::from(s.min_data_id),
        max_data_id: i64::from(s.max_data_id),
        // a signed 32-bit value in the metadata (0x8000_0000: −2^31, a column of blanks)
        original_min_segment_data_id: i64::from(i32::from_le_bytes(
            s.original_min_segment_data_id.to_le_bytes(),
        )),
        rle_sort_order: -1,
        row_count: to_i64(s.rows),
        has_nulls: s.has_nulls,
        rle_runs: to_i64(s.rle_runs()),
        others_rle_runs: to_i64(s.others_rle_runs()),
        db_type: s.db_type,
        xm_type: s.xm_type,
        compression_type: 0,
        compression_param: 0,
    }
}

fn row_number_data(rn: &EncodedColumn, rows: usize) -> ColumnStorageData {
    ColumnStorageData {
        idf: rn.idf.clone(),
        idfmeta: rn.idfmeta.clone(),
        segment_count: to_i64(rn.stats.segment_count()),
        dictionary: dictionary_data(rn),
        statistics: statistics(&rn.stats),
        hierarchy: Some(AttributeHierarchyData {
            // A table without rows: nothing materialized.
            materialization_type: if rows == 0 { 2 } else { 3 },
            distinct_data_count: to_i64(rows as u64),
            min_value: (rows > 0).then(|| "0".to_string()),
            max_value: rows.checked_sub(1).map(|m| m.to_string()),
            string_value_max_length: 0,
            hidx: None,
            system_table: None,
        }),
    }
}

fn system_table(t: &system::SystemTableData) -> Result<SystemTableData, system::SystemTableError> {
    let mut columns = Vec::with_capacity(t.columns.len());
    for (i, c) in t.columns.iter().enumerate() {
        let e = t.encode(i)?;
        columns.push(SystemColumnData {
            name: c.name.to_string(),
            idf: e.idf,
            idfmeta: e.idfmeta,
            segment_count: to_i64(e.segment_count),
            settings: Some(c.storage_settings),
        });
    }
    Ok(SystemTableData {
        segment_map: SegmentMap {
            kind: t.kind.segment_map_type(),
            record_count: to_i64(t.record_count()),
            segment_count: to_i64(t.segment_count()),
            records_per_segment: to_i64(t.records_per_segment),
        },
        columns,
    })
}

/// `AttributeHierarchyStorage.MinValue`/`MaxValue` text: integers plain, decimals as the
/// decimal value, doubles in round-trip form, dates `M/D/YYYY`, booleans `TRUE`/`FALSE`,
/// strings verbatim, binary as base64.
pub(super) fn value_text(v: &CellValue) -> String {
    match v {
        CellValue::Null => String::new(),
        CellValue::Int(i) => i.to_string(),
        CellValue::Real(x) => real_text(*x),
        CellValue::Decimal(d) => decimal_text(*d),
        CellValue::Bool(b) => if *b { "TRUE" } else { "FALSE" }.to_string(),
        CellValue::Text(s) => s.clone(),
        CellValue::DateTime(x) => date_text(*x),
        CellValue::Binary(b) => binary_text(b),
    }
}

fn real_text(x: f64) -> String {
    if !x.is_finite() {
        return x.to_string();
    }
    let a = x.abs();
    if a != 0.0 && !(1e-5..1e15).contains(&a) {
        // .NET round-trip form: 1E+300, 1.5E-07.
        let s = format!("{x:E}");
        return match s.split_once('E') {
            Some((m, e)) => {
                let (sign, digits) = match e.strip_prefix('-') {
                    Some(d) => ('-', d),
                    None => ('+', e),
                };
                let digits = if digits.len() < 2 {
                    format!("0{digits}")
                } else {
                    digits.to_string()
                };
                format!("{m}E{sign}{digits}")
            }
            None => s,
        };
    }
    format!("{x}")
}

fn decimal_text(d: i64) -> String {
    let neg = d < 0;
    let a = d.unsigned_abs();
    let (int, frac) = (a / 10_000, a % 10_000);
    let mut s = int.to_string();
    if frac != 0 {
        let f = format!("{frac:04}");
        s.push('.');
        s.push_str(f.trim_end_matches('0'));
    }
    if neg { format!("-{s}") } else { s }
}

/// OLE Automation date → `M/D/YYYY` (with `h:mm:ss AM` when it has a time).
fn date_text(x: f64) -> String {
    if !x.is_finite() || x.abs() > 3.0e6 {
        return x.to_string();
    }
    let days = x.floor() as i64;
    let secs = ((x - x.floor()) * 86_400.0).round() as i64;
    let (y, m, d) = crate::metadata::write::locale::civil_from_days(days.saturating_sub(25_569));
    let date = format!("{m}/{d}/{y}");
    if secs == 0 || secs >= 86_400 {
        return date;
    }
    let (h, mi, s) = (secs / 3600, (secs / 60) % 60, secs % 60);
    let (h12, ampm) = match h {
        0 => (12, "AM"),
        1..=11 => (h, "AM"),
        12 => (12, "PM"),
        _ => (h - 12, "PM"),
    };
    format!("{date} {h12}:{mi:02}:{s:02} {ampm}")
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::panic)]
mod tests {
    use super::*;
    use crate::datamodel::store::distinct_entries;
    use crate::vertipaq::encode_column;

    #[test]
    fn hierarchy_value_text() {
        assert_eq!(value_text(&CellValue::Int(-3)), "-3");
        assert_eq!(value_text(&CellValue::Decimal(-45_000)), "-4.5");
        assert_eq!(value_text(&CellValue::Decimal(120_000)), "12");
        assert_eq!(value_text(&CellValue::Real(1e300)), "1E+300");
        assert_eq!(value_text(&CellValue::Real(1.5)), "1.5");
        assert_eq!(value_text(&CellValue::Real(1.5e-7)), "1.5E-07");
        assert_eq!(value_text(&CellValue::Bool(true)), "TRUE");
        assert_eq!(value_text(&CellValue::DateTime(45_658.0)), "1/1/2025");
        assert_eq!(
            value_text(&CellValue::DateTime(45_658.5)),
            "1/1/2025 12:00:00 PM"
        );
        assert_eq!(value_text(&CellValue::DateTime(2.0)), "1/1/1900");
    }

    #[test]
    fn one_side_must_be_unique() {
        let c = TextStorage::for_culture("en-US", false);
        let t = |s: &str| CellValue::Text(s.into());
        let unique = |rows: &[CellValue], keys: &TextStorage| check_unique(rows.iter(), keys);
        assert!(unique(&[t("a"), t("b")], &c).is_ok());
        assert!(unique(&[t("a"), t("A")], &c).is_err());
        assert!(unique(&[CellValue::Int(1), CellValue::Null], &c).is_err());
        assert!(unique(&[CellValue::Int(1), CellValue::Real(1.0)], &c).is_err());
        // en-US keeps non-ASCII case variants apart; fr-FR merges them.
        assert!(unique(&[t("À"), t("à"), t("Ω"), t("ω")], &c).is_ok());
        let fr = TextStorage::for_culture("fr-FR", false);
        assert!(unique(&[t("À"), t("à")], &fr).is_err());
        assert!(unique(&[t("a"), t("à")], &fr).is_ok());
    }

    /// The entries read back are those the ids of the rows give; ids of other values are refused.
    #[test]
    fn entries_read_back_are_those_of_the_rows() {
        let t = |s: &str| CellValue::Text(s.into());
        let pools = [
            (
                DataType::Int64,
                vec![-5, 0, 7, 1 << 40]
                    .into_iter()
                    .map(CellValue::Int)
                    .collect::<Vec<_>>(),
            ),
            (DataType::Decimal, (0..30).map(CellValue::Decimal).collect()),
            (DataType::String, vec![t("a"), t("A"), t(""), t("é")]),
            (
                DataType::Double,
                vec![
                    CellValue::Real(0.0),
                    CellValue::Real(-0.0),
                    CellValue::Int(0),
                    CellValue::Int(1),
                    CellValue::Real(1.0),
                    CellValue::Real(1.5),
                    CellValue::Real(f64::NAN),
                ],
            ),
        ];
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let mut refused = 0;
        for round in 0..800 {
            let (logical, pool) = &pools[round % 4];
            let cell = |i: usize| pool.get(i).cloned().unwrap_or(CellValue::Null);
            let rows: Vec<CellValue> = (0..next(40)).map(|_| cell(next(pool.len() + 1))).collect();
            let enc = encode_column(
                &rows,
                &logical_type(*logical).unwrap(),
                &EncodeOptions::default(),
            )
            .unwrap();
            let meta = parse_idfmeta(&enc.idfmeta).unwrap();
            let mut ids = Vec::new();
            decode_idf(&enc.idf, &meta, 1 << 20, &mut ids).unwrap();
            let dictionary = enc
                .dictionary
                .as_ref()
                .map(|d| parse_dictionary(d, &decode_limits()).unwrap());
            let encoding = if is_hash(&enc.stats) {
                ColumnEncoding::hash(Some(*logical))
            } else {
                ColumnEncoding::value(enc.stats.base_id, enc.stats.magnitude, Some(*logical))
            };
            let back = |ids: &[u32]| read_back(ids, dictionary.as_ref(), encoding, &rows).unwrap();
            let want = distinct_entries(&ids, dictionary.as_ref(), encoding, u64::MAX).unwrap();
            assert_eq!(
                format!("{:?}", back(&ids)),
                format!("{:?}", Some(want)),
                "{rows:?}"
            );
            assert!(ids.is_empty() || back(&ids[1..]).is_none());
            // a row given the id of another value
            let mut other = ids.clone();
            if !ids.is_empty() {
                other[next(ids.len())] = ids[next(ids.len())];
            }
            if other != ids {
                assert!(back(&other).is_none(), "{ids:?} {other:?} {rows:?}");
                refused += 1;
            }
        }
        assert!(refused > 300, "{refused}");
    }

    #[test]
    fn rle_statistics_sum_all_segments() {
        // 3 segments of 4 rows; every segment is one run of a repeated value.
        let values: Vec<CellValue> = (0..12).map(|i| CellValue::Int(i / 4)).collect();
        let options = EncodeOptions {
            segment_rows: 4,
            ..EncodeOptions::default()
        };
        let enc = encode_column(&values, &pbi_model::DataType::Int64, &options).unwrap();
        let st = &enc.stats;
        assert_eq!(st.segment_count(), 3);
        let first = st.segments.first().unwrap();
        let s = statistics(st);
        let sum = |f: fn(&crate::vertipaq::SegmentStatsOut) -> u64| {
            st.segments.iter().map(f).sum::<u64>()
        };
        assert_eq!(s.rle_runs, sum(|g| g.rle_runs) as i64);
        assert_eq!(s.others_rle_runs, sum(|g| g.others_rle_runs) as i64);
        assert!(s.rle_runs + s.others_rle_runs > (first.rle_runs + first.others_rle_runs) as i64);
    }
}
