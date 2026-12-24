// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
// Source: crates/vertipaq/src/system/attribute.rs.

//! `H$` attribute hierarchies: the sort order of a column's distinct values.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use super::{
    BLANK_DATA_ID, Collation, SystemColumn, SystemTableData, SystemTableError, SystemTableKind,
    check_rows,
};
use crate::vertipaq::encode::{CellValue, base64_encode};

/// Options of [`build_attribute_hierarchy_with`].
#[derive(Debug, Clone, Copy)]
pub struct AttributeHierarchyOptions<'a> {
    /// Sort-by column (`Column.SortByColumnID`): the sort value of each data id of the
    /// column (the value the sort-by column holds on the rows carrying that id). Members
    /// without an entry sort as blank. `None` sorts by the column's own values.
    pub sort_by: Option<&'a [(u32, CellValue)]>,
    /// Emit `ID_TO_POS` (hash-encoded columns, `MaterializationType` 0). Value-encoded
    /// columns only get `POS_TO_ID` (`MaterializationType` 1, plus the `.hidx` that
    /// [`encode_column`](crate::vertipaq::encode_column) writes).
    pub id_to_pos: bool,
}

impl Default for AttributeHierarchyOptions<'_> {
    fn default() -> Self {
        AttributeHierarchyOptions {
            sort_by: None,
            id_to_pos: true,
        }
    }
}

/// A built attribute hierarchy (`H$` system table plus the `AttributeHierarchyStorage`
/// facts).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct AttributeHierarchy {
    /// Member data ids in sort order: `members[p]` is the data id at position `p`. The
    /// blank member (data id 2) is included when the column has blanks.
    pub members: Vec<u32>,
    /// The `H$` table: `POS_TO_ID` and, if requested, `ID_TO_POS`.
    pub table: SystemTableData,
    /// `AttributeHierarchyStorage.MaterializationType`: 0 with `ID_TO_POS`, 1 without.
    pub materialization_type: i64,
    /// `AttributeHierarchyStorage.DistinctDataCount`: the number of members (blank
    /// included).
    pub distinct_data_count: u64,
    /// `MinValue`: the first non-blank member in sort order (`None` if there is none).
    pub min_value: Option<CellValue>,
    /// `MaxValue`: the last non-blank member in sort order.
    pub max_value: Option<CellValue>,
    /// `StringValueMaxLength`: longest string member in UTF-16 units (0 for other types).
    pub string_value_max_length: u64,
    positions: HashMap<u32, u32>,
}

impl AttributeHierarchy {
    /// Sort position of a data id (`None` if it is not a member).
    pub fn position_of(&self, data_id: u32) -> Option<u32> {
        self.positions.get(&data_id).copied()
    }

    /// The member order of a stored attribute hierarchy: the first `DistinctDataCount`
    /// values of its `H$` table's `POS_TO_ID` column (what
    /// [`build_user_hierarchy`](super::build_user_hierarchy) needs for a level). The `H$`
    /// table is rebuilt from `members` as written; the statistics (`min_value`, …) are left
    /// empty.
    pub fn from_members(members: Vec<u32>) -> Result<Self, SystemTableError> {
        check_rows(members.len())?;
        let mut positions = HashMap::with_capacity(members.len());
        for (p, id) in members.iter().enumerate() {
            if positions
                .insert(*id, u32::try_from(p).unwrap_or(u32::MAX))
                .is_some()
            {
                return Err(SystemTableError::DuplicateDataId(*id));
            }
        }
        Ok(AttributeHierarchy {
            table: SystemTableData {
                kind: SystemTableKind::AttributeHierarchy,
                columns: vec![SystemColumn::new("POS_TO_ID", members.clone(), 0, 32, 7)],
                records_per_segment: (members.len() as u64).max(1),
            },
            materialization_type: 0,
            distinct_data_count: members.len() as u64,
            members,
            min_value: None,
            max_value: None,
            string_value_max_length: 0,
            positions,
        })
    }
}

/// Builds the attribute hierarchy of a hash-encoded column sorted by its own values.
///
/// `entries` holds every distinct data id of the column with its value: blank is data id 2
/// with [`CellValue::Null`]. Shorthand for [`build_attribute_hierarchy_with`] with default
/// options.
pub fn build_attribute_hierarchy(
    entries: &[(u32, CellValue)],
    collation: &Collation,
) -> Result<AttributeHierarchy, SystemTableError> {
    build_attribute_hierarchy_with(entries, collation, &AttributeHierarchyOptions::default())
}

/// Builds an attribute hierarchy (see [`AttributeHierarchyOptions`]).
pub fn build_attribute_hierarchy_with(
    entries: &[(u32, CellValue)],
    collation: &Collation,
    options: &AttributeHierarchyOptions<'_>,
) -> Result<AttributeHierarchy, SystemTableError> {
    check_rows(entries.len())?;
    let mut seen = HashSet::with_capacity(entries.len());
    let mut max_id = BLANK_DATA_ID;
    let mut has_blank = false;
    for (id, value) in entries {
        if *id < BLANK_DATA_ID {
            return Err(SystemTableError::ReservedDataId(*id));
        }
        if (*id == BLANK_DATA_ID) != matches!(value, CellValue::Null) {
            return Err(SystemTableError::BlankMismatch(*id));
        }
        if !seen.insert(*id) {
            return Err(SystemTableError::DuplicateDataId(*id));
        }
        has_blank |= *id == BLANK_DATA_ID;
        max_id = max_id.max(*id);
    }
    let order = match options.sort_by {
        None => number_order(entries),
        Some(_) => None,
    };
    let order = order.unwrap_or_else(|| sorted_order(entries, collation, options));
    let order: Vec<&(u32, CellValue)> = order.iter().filter_map(|&i| entries.get(i)).collect();
    let members: Vec<u32> = order.iter().map(|(id, _)| *id).collect();

    // The engine stores the non-blank members plus three slots.
    let non_blank = members.len() - usize::from(has_blank);
    let stored_len = non_blank + 3;
    let mut pos_to_id = members.clone();
    pos_to_id.resize(stored_len.max(members.len()), 0);

    let mut positions = HashMap::with_capacity(members.len());
    for (p, id) in members.iter().enumerate() {
        positions.insert(*id, u32::try_from(p).unwrap_or(u32::MAX));
    }
    let member_count = u32::try_from(members.len()).unwrap_or(u32::MAX);

    let mut columns = vec![SystemColumn::new("POS_TO_ID", pos_to_id, 0, 32, 7)];
    if options.id_to_pos {
        let len = usize::try_from(max_id)
            .ok()
            .and_then(|m| m.checked_add(1))
            .ok_or(SystemTableError::TooManyRows(usize::MAX))?;
        check_rows(len)?;
        let mut id_to_pos = vec![0u32; len];
        if let Some(slot) = id_to_pos.get_mut(1) {
            *slot = member_count;
        }
        for (id, p) in &positions {
            if let Some(slot) = id_to_pos.get_mut(*id as usize) {
                *slot = *p;
            }
        }
        columns.push(SystemColumn::new("ID_TO_POS", id_to_pos, 0, 32, 5));
    }

    let mut non_blank_members = order.iter().filter(|(id, _)| *id != BLANK_DATA_ID);
    let min_value = non_blank_members.clone().next().map(|(_, v)| v.clone());
    let max_value = non_blank_members.next_back().map(|(_, v)| v.clone());
    let string_value_max_length = entries
        .iter()
        .filter_map(|(_, v)| text_of(v).map(|t| t.encode_utf16().count() as u64))
        .max()
        .unwrap_or(0);

    Ok(AttributeHierarchy {
        table: SystemTableData {
            kind: SystemTableKind::AttributeHierarchy,
            columns,
            records_per_segment: (members.len() as u64).max(1),
        },
        materialization_type: if options.id_to_pos { 0 } else { 1 },
        distinct_data_count: members.len() as u64,
        members,
        min_value,
        max_value,
        string_value_max_length,
        positions,
    })
}

/// The places of `entries` in the order of the sort-by column's values, of their own, then
/// of their ids.
fn sorted_order(
    entries: &[(u32, CellValue)],
    collation: &Collation,
    options: &AttributeHierarchyOptions<'_>,
) -> Vec<usize> {
    let sort_keys: Option<HashMap<u32, &CellValue>> = options
        .sort_by
        .map(|keys| keys.iter().map(|(id, v)| (*id, v)).collect());

    // Each text's key is made once, not at every comparison.
    let own = Ranked::of(entries.iter().map(|(_, v)| v), collation);
    let by = sort_keys.as_ref().map(|keys| {
        let key = |(id, _): &(u32, CellValue)| keys.get(id).copied().unwrap_or(&CellValue::Null);
        Ranked::of(entries.iter().map(key), collation)
    });
    let mut order: Vec<usize> = (0..entries.len()).collect();
    order.sort_by(|&a, &b| {
        let id = |i: usize| entries.get(i).map(|e| e.0);
        by.as_ref()
            .map_or(Ordering::Equal, |by| by.compare(a, b))
            .then_with(|| own.compare(a, b))
            .then_with(|| id(a).cmp(&id(b)))
    });
    order
}

/// [`sorted_order`] by their own values when they are blanks and numbers of one kind,
/// whose bits give the order [`compare_values`] does; `None` for others.
fn number_order(entries: &[(u32, CellValue)]) -> Option<Vec<usize>> {
    let kind = |v: &CellValue| std::mem::discriminant(v);
    let first = entries
        .iter()
        .map(|(_, v)| v)
        .find(|v| !matches!(v, CellValue::Null))?;
    let mut keys = Vec::with_capacity(entries.len());
    for (i, (id, v)) in entries.iter().enumerate() {
        let key = match v {
            CellValue::Null => None,
            v if kind(v) != kind(first) => return None,
            CellValue::Int(n) | CellValue::Decimal(n) => Some(*n),
            CellValue::Real(_) | CellValue::DateTime(_) => {
                // As `f64::total_cmp` orders them.
                let bits = number(v)?.to_bits() as i64;
                Some(bits ^ (((bits >> 63) as u64) >> 1) as i64)
            }
            CellValue::Text(_) | CellValue::Bool(_) | CellValue::Binary(_) => return None,
        };
        keys.push((key, *id, u32::try_from(i).ok()?));
    }
    keys.sort_unstable();
    Some(keys.into_iter().map(|(_, _, i)| i as usize).collect())
}

/// Values to sort, each text with the weights that order it ([`Collation::sort_key`]).
struct Ranked<'a> {
    values: Vec<&'a CellValue>,
    texts: Vec<Option<Cow<'a, str>>>,
    /// The weights of value `i`: `keys[ends[i - 1]..ends[i]]`; none for a value that is no
    /// text.
    keys: Vec<u32>,
    ends: Vec<usize>,
}

impl<'a> Ranked<'a> {
    fn of(values: impl Iterator<Item = &'a CellValue>, collation: &Collation) -> Self {
        let values: Vec<&CellValue> = values.collect();
        let texts: Vec<Option<Cow<'a, str>>> = values.iter().map(|v| text_of(v)).collect();
        let mut keys = Vec::new();
        let mut ends = Vec::with_capacity(values.len());
        for t in &texts {
            if let Some(t) = t {
                collation.sort_key(t, &mut keys);
            }
            ends.push(keys.len());
        }
        Ranked {
            values,
            texts,
            keys,
            ends,
        }
    }

    fn key(&self, i: usize) -> &[u32] {
        let from = i.checked_sub(1).and_then(|p| self.ends.get(p)).copied();
        let to = self.ends.get(i).copied().unwrap_or(0);
        self.keys.get(from.unwrap_or(0)..to).unwrap_or_default()
    }

    /// The order [`compare_values`] gives values `a` and `b`.
    fn compare(&self, a: usize, b: usize) -> Ordering {
        match (self.texts.get(a), self.texts.get(b)) {
            (Some(Some(x)), Some(Some(y))) => self
                .key(a)
                .cmp(self.key(b))
                .then_with(|| x.encode_utf16().cmp(y.encode_utf16())),
            // A text beside another value: the kind decides.
            _ => match (self.values.get(a), self.values.get(b)) {
                (Some(x), Some(y)) => compare_values(x, y, &Collation::Ordinal),
                _ => Ordering::Equal,
            },
        }
    }
}

/// Sort order of two cell values in an attribute hierarchy: blank first, then numbers (and
/// dates) by value, strings by `collation` (binary values by their base64 text, as stored),
/// booleans `false` < `true`.
pub fn compare_values(a: &CellValue, b: &CellValue, collation: &Collation) -> Ordering {
    fn rank(v: &CellValue) -> u8 {
        match v {
            CellValue::Null => 0,
            CellValue::Int(_)
            | CellValue::Real(_)
            | CellValue::DateTime(_)
            | CellValue::Decimal(_) => 1,
            CellValue::Text(_) | CellValue::Binary(_) => 2,
            CellValue::Bool(_) => 3,
        }
    }
    match (a, b) {
        (CellValue::Int(x), CellValue::Int(y)) | (CellValue::Decimal(x), CellValue::Decimal(y)) => {
            x.cmp(y)
        }
        (CellValue::Bool(x), CellValue::Bool(y)) => x.cmp(y),
        _ => match (number(a), number(b)) {
            (Some(x), Some(y)) => x.total_cmp(&y),
            _ => match (text_of(a), text_of(b)) {
                (Some(x), Some(y)) => collation.compare(&x, &y),
                _ => rank(a).cmp(&rank(b)),
            },
        },
    }
}

fn number(v: &CellValue) -> Option<f64> {
    match v {
        CellValue::Int(n) => Some(*n as f64),
        CellValue::Real(r) | CellValue::DateTime(r) => Some(if *r == 0.0 { 0.0 } else { *r }),
        CellValue::Decimal(d) => Some(*d as f64 / 10_000.0),
        _ => None,
    }
}

/// The stored text of a text or binary value.
fn text_of(v: &CellValue) -> Option<Cow<'_, str>> {
    match v {
        CellValue::Text(t) => Some(Cow::Borrowed(t)),
        CellValue::Binary(b) => Some(Cow::Owned(base64_encode(b))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> CellValue {
        CellValue::Text(s.to_string())
    }

    #[test]
    fn layout_without_blank() {
        let entries = [
            (3, CellValue::Int(30)),
            (4, CellValue::Int(10)),
            (5, CellValue::Int(20)),
        ];
        let h = build_attribute_hierarchy(&entries, &Collation::default()).unwrap();
        assert_eq!(h.members, [4, 5, 3]);
        assert_eq!(h.table.columns[0].values, [4, 5, 3, 0, 0, 0]);
        assert_eq!(h.table.columns[1].values, [0, 3, 0, 2, 0, 1]);
        assert_eq!(h.table.records_per_segment, 3);
        assert_eq!(h.min_value, Some(CellValue::Int(10)));
        assert_eq!(h.max_value, Some(CellValue::Int(30)));
    }

    /// The members are in the order [`compare_values`] gives, for values of every kind, by
    /// their own values and by another column's.
    #[test]
    fn members_are_in_the_order_of_compare_values() {
        let words = [
            "b", "B", "a-b", "ab", "'ab", "é", "e", "ß", "ss", "", "z", "10", "9", "Ω", "ω", "å",
            "aa",
        ];
        let mut entries = vec![(2, CellValue::Null)];
        for (i, w) in words.iter().enumerate() {
            entries.push((3 + 4 * i as u32, text(w)));
            entries.push((4 + 4 * i as u32, CellValue::Int((i as i64 * 7) % 5)));
            entries.push((5 + 4 * i as u32, CellValue::Bool(i % 2 == 0)));
            entries.push((6 + 4 * i as u32, CellValue::Binary(w.as_bytes().to_vec())));
        }
        let sort_by: Vec<(u32, CellValue)> = entries
            .iter()
            .map(|(id, _)| (*id, text(words[*id as usize % 4])))
            .collect();
        for c in [Collation::IgnoreCase, Collation::Ordinal] {
            for by in [None, Some(sort_by.as_slice())] {
                let options = AttributeHierarchyOptions {
                    sort_by: by,
                    id_to_pos: true,
                };
                let h = build_attribute_hierarchy_with(&entries, &c, &options).unwrap();
                let value = |id: u32| &entries.iter().find(|e| e.0 == id).unwrap().1;
                let key = |id: u32| by.map(|b| &b.iter().find(|e| e.0 == id).unwrap().1);
                for w in h.members.windows(2) {
                    let first = match (key(w[0]), key(w[1])) {
                        (Some(a), Some(b)) => compare_values(a, b, &c),
                        _ => Ordering::Equal,
                    };
                    let o = first.then_with(|| compare_values(value(w[0]), value(w[1]), &c));
                    assert!(o.then(w[0].cmp(&w[1])).is_lt(), "{c:?} {w:?}");
                }
            }
        }
    }

    /// Numbers of one kind sorted by their bits are in the order of [`compare_values`],
    /// blanks, both zeros, infinities and values that are no number included; numbers of two
    /// kinds are left to it.
    #[test]
    fn numbers_sorted_by_their_bits_are_in_the_same_order() {
        let c = Collation::default();
        let general =
            |e: &[(u32, CellValue)]| sorted_order(e, &c, &AttributeHierarchyOptions::default());
        let ints = [5, -5, 0, i64::MAX, i64::MIN, -1, 1 << 53, (1 << 53) + 1];
        let reals = [
            1.5,
            -1.5,
            0.0,
            -0.0,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
            -f64::NAN,
            5e-324,
            -5e-324,
        ];
        let columns: [Vec<CellValue>; 4] = [
            ints.map(CellValue::Int).to_vec(),
            ints.map(CellValue::Decimal).to_vec(),
            reals.map(CellValue::Real).to_vec(),
            reals.map(CellValue::DateTime).to_vec(),
        ];
        for (i, values) in columns.iter().enumerate() {
            // Ids in the order of the rows, then against it, a blank between them.
            for turned in [false, true] {
                let mut entries: Vec<(u32, CellValue)> =
                    (3..).zip(values.iter().cloned()).collect();
                entries.insert(4, (2, CellValue::Null));
                if turned {
                    entries.reverse();
                }
                assert_eq!(
                    number_order(&entries),
                    Some(general(&entries)),
                    "{entries:?}"
                );
                let mixed = columns[(i + 1) % 4].first().cloned().unwrap();
                entries.push((90, mixed));
                assert_eq!(number_order(&entries), None);
            }
        }
        assert_eq!(number_order(&[(3, text("a"))]), None);
        assert_eq!(number_order(&[(3, CellValue::Binary(vec![1]))]), None);
    }

    #[test]
    fn blank_sorts_first_and_takes_a_reserved_slot() {
        let entries = [(3, text("b")), (2, CellValue::Null), (4, text("a"))];
        let h = build_attribute_hierarchy(&entries, &Collation::default()).unwrap();
        assert_eq!(h.members, [2, 4, 3]);
        assert_eq!(h.table.columns[0].values, [2, 4, 3, 0, 0]);
        assert_eq!(h.table.columns[1].values, [0, 3, 0, 2, 1]);
        assert_eq!(h.distinct_data_count, 3);
        assert_eq!(h.string_value_max_length, 1);
    }

    #[test]
    fn binary_members_sort_by_their_stored_text() {
        // base64: "AA==" (0x00), "/w==" (0xFF), "QQ==" (b"A").
        let entries = [
            (3, CellValue::Binary(vec![0])),
            (4, CellValue::Binary(vec![0xFF])),
            (5, CellValue::Binary(b"A".to_vec())),
        ];
        let h = build_attribute_hierarchy(&entries, &Collation::Ordinal).unwrap();
        assert_eq!(h.members, [4, 3, 5]);
        assert_eq!(h.string_value_max_length, 4);
    }

    #[test]
    fn rejects_bad_ids() {
        let c = Collation::default();
        assert_eq!(
            build_attribute_hierarchy(&[(1, CellValue::Int(1))], &c),
            Err(SystemTableError::ReservedDataId(1))
        );
        assert_eq!(
            build_attribute_hierarchy(&[(3, CellValue::Int(1)), (3, CellValue::Int(2))], &c),
            Err(SystemTableError::DuplicateDataId(3))
        );
        assert_eq!(
            build_attribute_hierarchy(&[(2, CellValue::Int(1))], &c),
            Err(SystemTableError::BlankMismatch(2))
        );
        assert_eq!(
            AttributeHierarchy::from_members(vec![3, 4, 3]),
            Err(SystemTableError::DuplicateDataId(3))
        );
    }
}
