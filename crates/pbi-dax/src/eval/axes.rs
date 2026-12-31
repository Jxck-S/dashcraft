//! Numbers for the values of the group columns, so that rows and combinations are matched by
//! comparing integers.
//!
//! An [`Axis`] numbers the distinct values of one column twice: an id per value as it is
//! written, and a key per [`ValueKey`], which "Red" and "red" or 1 and 1.0 share. [`Tuples`]
//! numbers the combinations of several columns' keys, and a [`Finder`] gives the key of a value
//! from elsewhere.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use pbi_engine::{Value, ValueKey};

use super::budget::{key_heap_bytes, value_heap_bytes};
use super::error::Result;

/// Bytes that are charged to the memory budget at a time.
const CHARGED_AT_ONCE: usize = 4 << 10;

/// No number.
const NONE: u32 = u32::MAX;

/// A fast hasher for numbers that no input chooses.
#[derive(Default, Clone, Copy)]
struct Mix(u64);

impl Hasher for Mix {
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.write_u64(u64::from(*b));
        }
    }

    fn write_u32(&mut self, n: u32) {
        self.write_u64(u64::from(n));
    }

    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }

    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(26) ^ n).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }

    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }
}

type Quick<K, V> = HashMap<K, V, BuildHasherDefault<Mix>>;

/// Address and length of a text: values of one column share their texts, so a known address
/// needs no comparison.
fn text_at(v: &Value) -> Option<(usize, usize)> {
    match v {
        Value::String(s) => Some((s.as_ptr().addr(), s.len())),
        _ => None,
    }
}

/// Whether two values are written the same, unlike values that only share a key.
fn is_same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Double(a), Value::Double(b)) => a.to_bits() == b.to_bits(),
        _ => a == b,
    }
}

fn number(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(NONE)
}

/// Bytes of a key, without its text.
const OF_KEY: usize = size_of::<(ValueKey, u32)>() + size_of::<u32>();

/// Bytes of a value, without its text.
const OF_VALUE: usize = size_of::<Value>() + 2 * size_of::<u32>();

/// The distinct values of one group column.
#[derive(Default)]
pub(super) struct Axis {
    values: Vec<Value>,
    /// Key of every value.
    key_of: Vec<u32>,
    keys: HashMap<ValueKey, u32>,
}

impl Axis {
    /// Numbers `values`: the axis and the id of each of them. `charge` counts the memory.
    pub(super) fn of<'v>(
        values: impl Iterator<Item = &'v Value>,
        charge: impl Fn(usize) -> Result<()>,
    ) -> Result<(Self, Vec<u32>)> {
        let mut bytes = 0;
        let mut add = |more: usize| {
            bytes += more;
            if bytes < CHARGED_AT_ONCE {
                return Ok(());
            }
            charge(std::mem::take(&mut bytes))
        };
        let mut axis = Self::default();
        let mut texts: Quick<(usize, usize), u32> = Quick::default();
        // The ids with one key form a list: its newest id, and per id the next older one.
        let mut newest: Vec<u32> = Vec::new();
        let mut older: Vec<u32> = Vec::new();
        let count = values.size_hint().0;
        charge(count.saturating_mul(size_of::<u32>()))?;
        let mut ids = Vec::with_capacity(count);
        for v in values {
            let text = text_at(v);
            if let Some(id) = text.and_then(|t| texts.get(&t)) {
                ids.push(*id);
                continue;
            }
            let next = number(axis.keys.len());
            let key = ValueKey::from(v);
            let of_key = key_heap_bytes(&key);
            let key = *axis.keys.entry(key).or_insert(next);
            if key == next {
                newest.push(NONE);
                add(OF_KEY + of_key)?;
            }
            let first = newest.get(key as usize).copied().unwrap_or(NONE);
            let mut id = first;
            while let Some(known) = axis.values.get(id as usize) {
                if is_same(known, v) {
                    break;
                }
                id = older.get(id as usize).copied().unwrap_or(NONE);
            }
            if id == NONE {
                id = number(axis.values.len());
                add(OF_VALUE + value_heap_bytes(v))?;
                axis.values.push(v.clone());
                axis.key_of.push(key);
                older.push(first);
                if let Some(newest) = newest.get_mut(key as usize) {
                    *newest = id;
                }
            }
            if let Some(text) = text {
                add(size_of::<((usize, usize), u32)>())?;
                texts.insert(text, id);
            }
            ids.push(id);
        }
        charge(bytes)?;
        Ok((axis, ids))
    }

    pub(super) fn value(&self, id: u32) -> &Value {
        self.values.get(id as usize).unwrap_or(&Value::Blank)
    }

    pub(super) fn key(&self, id: u32) -> u32 {
        self.key_of.get(id as usize).copied().unwrap_or(NONE)
    }
}

/// Looks up the keys of values that need not be on the axis.
pub(super) struct Finder<'a> {
    axis: &'a Axis,
    texts: Quick<(usize, usize), Option<u32>>,
}

impl<'a> Finder<'a> {
    pub(super) fn new(axis: &'a Axis) -> Self {
        Self {
            axis,
            texts: Quick::default(),
        }
    }

    pub(super) fn key(&mut self, v: &Value) -> Option<u32> {
        let find = || self.axis.keys.get(&ValueKey::from(v)).copied();
        match text_at(v) {
            Some(text) => *self.texts.entry(text).or_insert_with(find),
            None => find(),
        }
    }
}

/// The distinct combinations of several columns' keys.
pub(super) struct Tuples {
    /// Per column, from the number so far and the column's key to the next number.
    steps: Vec<Quick<(u32, u32), u32>>,
    count: usize,
}

impl Tuples {
    /// Numbers `rows` combinations: the tuples and the number of each row.
    pub(super) fn of<I: Iterator<Item = u32>>(
        rows: usize,
        columns: impl Iterator<Item = I>,
    ) -> (Self, Vec<u32>) {
        let mut ids = vec![0u32; rows];
        let mut out = Self {
            steps: Vec::new(),
            count: rows.min(1),
        };
        for column in columns {
            let mut step: Quick<(u32, u32), u32> = Quick::default();
            for (id, key) in ids.iter_mut().zip(column) {
                let next = number(step.len());
                *id = *step.entry((*id, key)).or_insert(next);
            }
            out.count = step.len();
            out.steps.push(step);
        }
        (out, ids)
    }

    pub(super) fn count(&self) -> usize {
        self.count
    }

    /// The number of a combination of keys.
    pub(super) fn find(&self, mut keys: impl Iterator<Item = Option<u32>>) -> Option<usize> {
        let mut id = 0u32;
        for step in &self.steps {
            id = *step.get(&(id, keys.next()??))?;
        }
        ((id as usize) < self.count).then_some(id as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::super::error::DaxError;
    use super::*;

    #[test]
    fn an_axis_stops_at_the_memory_limit_while_it_grows() {
        let read = std::cell::Cell::new(0);
        let values: Vec<Value> = (0..100_000).map(Value::Integer).collect();
        let seen = values.iter().inspect(|_| read.set(read.get() + 1));
        let left = std::cell::Cell::new(500_000usize);

        let axis = Axis::of(seen, |bytes| {
            let limit = DaxError::MemoryLimit { limit: 500_000 };
            left.set(left.get().checked_sub(bytes).ok_or(limit)?);
            Ok(())
        });

        assert!(matches!(axis, Err(DaxError::MemoryLimit { .. })));
        assert!(read.get() < 5_000);
    }

    #[test]
    fn values_that_look_alike_share_a_key_and_stay_apart() {
        let values = [
            Value::string("Red"),
            Value::string("red"),
            Value::Integer(1),
            Value::Double(1.0),
            Value::Double(0.0),
            Value::Double(-0.0),
            Value::string("Red"),
            Value::Blank,
        ];

        let (axis, ids) = Axis::of(values.iter(), |_| Ok(())).unwrap();
        let keys: Vec<u32> = ids.iter().map(|id| axis.key(*id)).collect();

        assert_eq!(ids, [0, 1, 2, 3, 4, 5, 0, 6]);
        assert_eq!(keys, [0, 0, 1, 1, 2, 2, 0, 3]);
        assert!(
            values
                .iter()
                .zip(&ids)
                .all(|(v, id)| is_same(axis.value(*id), v))
        );
        assert_eq!(Finder::new(&axis).key(&Value::string("RED")), Some(0));
        assert_eq!(Finder::new(&axis).key(&Value::string("blue")), None);
    }

    #[test]
    fn rows_with_the_same_numbers_get_the_same_tuple() {
        let columns = [[3, 3, 4, 3], [7, 8, 7, 7]];

        let (tuples, ids) = Tuples::of(4, columns.iter().map(|c| c.iter().copied()));

        assert_eq!(ids, [0, 1, 2, 0]);
        assert_eq!(tuples.count(), 3);
        assert_eq!(tuples.find([Some(4), Some(7)].into_iter()), Some(2));
        assert_eq!(tuples.find([Some(4), Some(8)].into_iter()), None);
        assert_eq!(tuples.find([None, Some(7)].into_iter()), None);
    }
}
