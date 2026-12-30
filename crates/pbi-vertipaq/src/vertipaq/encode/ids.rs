// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
// Source: crates/vertipaq/src/encode/ids.rs.

//! Values → data ids: hash dictionaries and value-encoding parameters.

use std::borrow::Cow;
use std::collections::HashMap;

use pbi_model::DataType;

use super::{CellValue, EncodeOptions, EncodingRequest, StorageType, ValueParams, base64_encode};
use crate::metadata::DictionaryEncoding;
use crate::vertipaq::Dictionary;
use crate::vertipaq::VertipaqError;
use crate::vertipaq::idfmeta::{FIRST_DATA_ID, NULL_DATA_ID};

/// A column after id assignment.
#[derive(Debug)]
pub(super) struct Assigned {
    pub ids: Vec<u32>,
    pub kind: DictionaryEncoding,
    pub storage_type: StorageType,
    pub base_id: i64,
    pub magnitude: f64,
    /// Distinct non-blank values present in the rows.
    pub distinct: u64,
    /// Hash encoding: the dictionary in id order (index `i` = id `i + 3`).
    pub dictionary: Option<Dictionary>,
}

/// A value in its physical (storage) form.
enum Physical<'a> {
    Null,
    Long(i64),
    Real(f64),
    Text(Cow<'a, str>),
}

/// Largest dictionary: ids must stay below `u32::MAX`.
const MAX_DICTIONARY: usize = (u32::MAX - FIRST_DATA_ID) as usize;

fn unsupported(what: &'static str, detail: String) -> VertipaqError {
    VertipaqError::unsupported(what, detail)
}

fn ids_do_not_fit() -> VertipaqError {
    VertipaqError::LimitExceeded {
        what: "value-encoded data id",
        value: u64::from(u32::MAX),
        limit: u64::from(u32::MAX - 1),
    }
}

/// The physical storage of a logical type; `Variant`, `Automatic` and unknown types are refused.
pub(super) fn storage_of(logical: &DataType) -> Result<StorageType, VertipaqError> {
    Ok(match logical {
        DataType::String | DataType::Binary => StorageType::String,
        DataType::Double | DataType::DateTime => StorageType::Real,
        DataType::Int64 | DataType::Decimal | DataType::Boolean => StorageType::Long,
        other => {
            return Err(unsupported(
                "column data type",
                format!("cannot encode a {} column", other.as_str()),
            ));
        }
    })
}

fn variant_name(v: &CellValue) -> &'static str {
    match v {
        CellValue::Null => "Null",
        CellValue::Int(_) => "Int",
        CellValue::Real(_) => "Real",
        CellValue::Text(_) => "Text",
        CellValue::Bool(_) => "Bool",
        CellValue::DateTime(_) => "DateTime",
        CellValue::Decimal(_) => "Decimal",
        CellValue::Binary(_) => "Binary",
    }
}

fn physical<'a>(
    v: &'a CellValue,
    logical: &DataType,
    row: usize,
) -> Result<Physical<'a>, VertipaqError> {
    Ok(match (logical, v) {
        (_, CellValue::Null) => Physical::Null,
        (DataType::String, CellValue::Text(s)) if s.contains('\0') => {
            // Uncompressed pages terminate strings with U+0000, so it cannot be stored.
            return Err(unsupported(
                "string value",
                format!("U+0000 inside the string at row {row}"),
            ));
        }
        (DataType::String, CellValue::Text(s)) => Physical::Text(Cow::Borrowed(s)),
        (DataType::Binary, CellValue::Binary(b)) => Physical::Text(Cow::Owned(base64_encode(b))),
        (DataType::Int64, CellValue::Int(n)) => Physical::Long(*n),
        (DataType::Decimal, CellValue::Decimal(n)) => Physical::Long(*n),
        (DataType::Boolean, CellValue::Bool(b)) => Physical::Long(i64::from(*b)),
        (DataType::Boolean, CellValue::Int(n @ (0 | 1))) => Physical::Long(*n),
        (DataType::Double, CellValue::Real(r))
        | (DataType::DateTime, CellValue::DateTime(r))
        | (DataType::DateTime, CellValue::Real(r)) => Physical::Real(*r),
        (DataType::Double, CellValue::Int(n)) => Physical::Real(*n as f64),
        (l, v) => {
            return Err(unsupported(
                "cell value",
                format!(
                    "value {} at row {row} in a {} column",
                    variant_name(v),
                    l.as_str()
                ),
            ));
        }
    })
}

/// Distinct non-blank ids among `ids`.
fn count_distinct(ids: &[u32]) -> u64 {
    let mut sorted: Vec<u32> = ids.iter().copied().filter(|&i| i != NULL_DATA_ID).collect();
    sorted.sort_unstable();
    sorted.dedup();
    sorted.len() as u64
}

/// Most rows per distinct value for which an int64 column without a hint is value-encoded.
const INT64_VALUE_ROWS_PER_VALUE: u64 = 20;

/// Assigns data ids according to the options.
pub(super) fn assign(
    values: &[CellValue],
    logical: &DataType,
    options: &EncodeOptions,
) -> Result<Assigned, VertipaqError> {
    let storage = storage_of(logical)?;
    let numeric_long = matches!(logical, DataType::Int64 | DataType::Decimal);
    match options.encoding {
        EncodingRequest::Hash => hash(values, logical, storage, options),
        EncodingRequest::Value { params } => {
            let assigned = if *logical == DataType::Double {
                value_real(values, logical, params)?
            } else if numeric_long {
                value(values, logical, params)?
            } else {
                return Err(unsupported(
                    "value encoding",
                    format!("value encoding of a {} column", logical.as_str()),
                ));
            };
            assigned.ok_or_else(ids_do_not_fit)
        }
        EncodingRequest::Auto => {
            if *logical == DataType::Decimal
                && let Some(a) = value(values, logical, None)?
            {
                return Ok(a);
            }
            // Int64 without a hint (observed on engine- and Desktop-written columns of 28 to
            // 1 000 000 rows): value encoding when there are at most 20 rows per distinct value
            // (15 and 20 value-encoded, 22 and more hashed) and the ids stay below 2^31 (a
            // range of 4·10^9 was hashed, one of 6.4·10^5 value-encoded).
            if *logical == DataType::Int64
                && let Some(a) = value(values, logical, None)?
                && a.distinct > 0
                && (values.len() as u64) <= a.distinct.saturating_mul(INT64_VALUE_ROWS_PER_VALUE)
                && a.ids.iter().all(|&id| id < 1 << 31)
            {
                return Ok(a);
            }
            hash(values, logical, storage, options)
        }
    }
}

/// Hash key of a value: exact bits for reals (−0 folded into +0, one NaN).
#[derive(Hash, PartialEq, Eq)]
enum Key<'a> {
    Long(i64),
    Real(u64),
    Text(Cow<'a, str>),
}

fn real_key(r: f64) -> u64 {
    if r == 0.0 {
        0
    } else if r.is_nan() {
        f64::NAN.to_bits()
    } else {
        r.to_bits()
    }
}

/// Hash dictionary under construction.
struct HashBuilder<'a> {
    map: HashMap<Key<'a>, u32>,
    longs: Vec<i64>,
    reals: Vec<f64>,
    texts: Vec<String>,
}

impl<'a> HashBuilder<'a> {
    fn add(&mut self, p: Physical<'a>) -> Result<u32, VertipaqError> {
        let key = match p {
            Physical::Null => return Ok(NULL_DATA_ID),
            Physical::Long(n) => Key::Long(n),
            Physical::Real(r) => Key::Real(real_key(r)),
            Physical::Text(s) => Key::Text(s),
        };
        if let Some(&id) = self.map.get(&key) {
            return Ok(id);
        }
        let len = self.map.len();
        if len >= MAX_DICTIONARY {
            return Err(VertipaqError::LimitExceeded {
                what: "distinct values in a dictionary",
                value: len as u64 + 1,
                limit: MAX_DICTIONARY as u64,
            });
        }
        // `len` < MAX_DICTIONARY, so the id fits in u32.
        let id = FIRST_DATA_ID + len as u32;
        match &key {
            Key::Long(n) => self.longs.push(*n),
            Key::Real(bits) => self.reals.push(f64::from_bits(*bits)),
            Key::Text(s) => self.texts.push(s.to_string()),
        }
        self.map.insert(key, id);
        Ok(id)
    }
}

fn hash<'a>(
    values: &'a [CellValue],
    logical: &DataType,
    storage: StorageType,
    options: &'a EncodeOptions,
) -> Result<Assigned, VertipaqError> {
    let mut b = HashBuilder {
        map: HashMap::new(),
        longs: Vec::new(),
        reals: Vec::new(),
        texts: Vec::new(),
    };
    for (row, v) in options.dictionary_seed.iter().enumerate() {
        b.add(physical(v, logical, row)?)?;
    }
    let mut ids = Vec::with_capacity(values.len());
    for (row, v) in values.iter().enumerate() {
        ids.push(b.add(physical(v, logical, row)?)?);
    }
    // Values used by the rows (seeded values need not occur).
    let mut used = vec![false; b.map.len()];
    let mut distinct = 0u64;
    for &id in &ids {
        if let Some(slot) = id
            .checked_sub(FIRST_DATA_ID)
            .and_then(|i| used.get_mut(i as usize))
            && !*slot
        {
            *slot = true;
            distinct += 1;
        }
    }
    let dictionary = match storage {
        StorageType::String => Dictionary::String(b.texts),
        StorageType::Real => Dictionary::Real(b.reals),
        StorageType::Long => Dictionary::Long(b.longs),
    };
    Ok(Assigned {
        ids,
        kind: DictionaryEncoding::Hash,
        storage_type: storage,
        base_id: 2,
        magnitude: 0.0,
        distinct,
        dictionary: Some(dictionary),
    })
}

/// Value encoding of an integer or decimal column; `Ok(None)` when the ids would not fit in
/// 32 bits (without `params`).
fn value(
    values: &[CellValue],
    logical: &DataType,
    params: Option<ValueParams>,
) -> Result<Option<Assigned>, VertipaqError> {
    let mut longs: Vec<Option<i64>> = Vec::with_capacity(values.len());
    for (row, v) in values.iter().enumerate() {
        longs.push(match physical(v, logical, row)? {
            Physical::Long(n) => Some(n),
            _ => None,
        });
    }
    let (divisor, base_id, magnitude) = match params {
        Some(p) => {
            let divisor = divisor_of(p.magnitude)?;
            if let Some(n) = longs.iter().flatten().find(|&&n| n % divisor != 0) {
                return Err(unsupported(
                    "value encoding",
                    format!("{n} is not a multiple of 1/Magnitude ({divisor})"),
                ));
            }
            (divisor, p.base_id, p.magnitude)
        }
        None => {
            let divisor = common_power_of_ten(longs.iter().flatten().copied());
            let min = longs
                .iter()
                .flatten()
                .map(|n| n / divisor)
                .min()
                .unwrap_or(0);
            let Some(base) = min.checked_sub(i64::from(FIRST_DATA_ID)) else {
                return Ok(None);
            };
            (divisor, base, 1.0 / divisor as f64)
        }
    };
    let mut ids = Vec::with_capacity(longs.len());
    for n in &longs {
        let id = match n {
            None => NULL_DATA_ID,
            Some(n) => {
                let id = (n / divisor)
                    .checked_sub(base_id)
                    .and_then(|i| u32::try_from(i).ok());
                match id {
                    Some(id) if (FIRST_DATA_ID..u32::MAX).contains(&id) => id,
                    _ if params.is_none() => return Ok(None),
                    _ => return Err(ids_do_not_fit()),
                }
            }
        };
        ids.push(id);
    }
    let distinct = count_distinct(&ids);
    Ok(Some(Assigned {
        ids,
        kind: DictionaryEncoding::Value,
        storage_type: StorageType::Long,
        base_id,
        magnitude,
        distinct,
        dictionary: None,
    }))
}

/// Largest power of ten tried for a value-encoded double (`Magnitude` 10^k).
const MAX_REAL_DIGITS: u32 = 15;

/// `n` with `n / scale == r` exactly, if any. A scale below 1 is 1 / an integer power of ten
/// (`down`): `n = r / down`, read back as `n × down`.
fn scaled(r: f64, scale: f64) -> Option<i64> {
    if scale < 1.0 {
        let down = (1.0 / scale).round();
        if !(r.fract() == 0.0 && r.abs() < 9.0e18 && (1.0..1e18).contains(&down)) {
            return None;
        }
        let (whole, down) = (r as i64, down as i64);
        let n = whole.checked_div(down)?;
        let back = n.checked_mul(down)?;
        return (back == whole && back as f64 == r).then_some(n);
    }
    let n = (r * scale).round();
    (n.abs() < 9.0e15 && n / scale == r).then_some(n as i64)
}

/// Value encoding of a double column: `Magnitude` = 10^k (k ≥ 0) such that every value times
/// 10^k is an integer `n` with `n / 10^k` giving back exactly the same double; data id =
/// `n − BaseId`. `Ok(None)` when no such k ≤ 15 exists (without `params`) or the ids would not
/// fit in 32 bits. Observed on engine-written columns: `Value/2.5` stored with Magnitude 10,
/// `Value/62.5` with Magnitude 1000, `Value/10000` with Magnitude 10^4,
/// `DictionaryStorage.DataType` 8. Given `params`, k may also be negative (down to −15): the
/// engine stored the multiples of 10^15 of `Value * 1E+15` with Magnitude 10^−12; without
/// `params` the encoder never picks k < 0.
fn value_real(
    values: &[CellValue],
    logical: &DataType,
    params: Option<ValueParams>,
) -> Result<Option<Assigned>, VertipaqError> {
    let mut reals: Vec<Option<f64>> = Vec::with_capacity(values.len());
    for (row, v) in values.iter().enumerate() {
        reals.push(match physical(v, logical, row)? {
            Physical::Real(r) => Some(r),
            _ => None,
        });
    }
    let mut distinct_reals: Vec<f64> = reals.iter().flatten().copied().collect();
    distinct_reals.sort_unstable_by_key(|r| r.to_bits());
    distinct_reals.dedup_by_key(|r| r.to_bits());
    let (scale, base_id, magnitude) = match params {
        Some(p) => {
            let m = p.magnitude;
            let k = m.log10().round();
            let digits = f64::from(MAX_REAL_DIGITS);
            if !m.is_finite() || !(-digits..=digits).contains(&k) || 10f64.powi(k as i32) != m {
                return Err(unsupported(
                    "value encoding",
                    format!("Magnitude {m} for a double column"),
                ));
            }
            if let Some(r) = distinct_reals.iter().find(|&&r| scaled(r, m).is_none()) {
                return Err(unsupported(
                    "value encoding",
                    format!("{r} is not a multiple of 1/Magnitude ({m})"),
                ));
            }
            (m, p.base_id, m)
        }
        None => {
            let Some(scale) = (0..=MAX_REAL_DIGITS)
                .map(|k| 10f64.powi(k as i32))
                .find(|&m| distinct_reals.iter().all(|&r| scaled(r, m).is_some()))
            else {
                return Ok(None);
            };
            let min = distinct_reals
                .iter()
                .filter_map(|&r| scaled(r, scale))
                .min()
                .unwrap_or(0);
            let Some(base) = min.checked_sub(i64::from(FIRST_DATA_ID)) else {
                return Ok(None);
            };
            (scale, base, scale)
        }
    };
    let mut ids = Vec::with_capacity(reals.len());
    for r in &reals {
        let id = match r {
            None => NULL_DATA_ID,
            Some(r) => {
                let id = scaled(*r, scale)
                    .and_then(|n| n.checked_sub(base_id))
                    .and_then(|i| u32::try_from(i).ok());
                match id {
                    Some(id) if (FIRST_DATA_ID..u32::MAX).contains(&id) => id,
                    _ if params.is_none() => return Ok(None),
                    _ => return Err(ids_do_not_fit()),
                }
            }
        };
        ids.push(id);
    }
    let distinct = count_distinct(&ids);
    Ok(Some(Assigned {
        ids,
        kind: DictionaryEncoding::Value,
        storage_type: StorageType::Real,
        base_id,
        magnitude,
        distinct,
        dictionary: None,
    }))
}

/// `1 / magnitude` as an integer divisor (magnitude must be `1/m`, `m` ≥ 1).
fn divisor_of(magnitude: f64) -> Result<i64, VertipaqError> {
    let bad = || {
        unsupported(
            "value encoding",
            format!("Magnitude {magnitude} (must be 1/m for an integer m ≥ 1)"),
        )
    };
    if !magnitude.is_finite() || magnitude <= 0.0 || magnitude > 1.0 {
        return Err(bad());
    }
    let inverse = 1.0 / magnitude;
    let m = inverse.round();
    if (inverse - m).abs() > 1e-9 * m || m > 1e18 {
        return Err(bad());
    }
    Ok(m as i64)
}

/// Largest `10^k` dividing every value (1 when all are zero or there are none).
fn common_power_of_ten(values: impl Iterator<Item = i64>) -> i64 {
    let mut k = 18u32;
    let mut any_nonzero = false;
    for n in values {
        if n == 0 {
            continue;
        }
        any_nonzero = true;
        while k > 0 && n % 10i64.pow(k) != 0 {
            k -= 1;
        }
        if k == 0 {
            break;
        }
    }
    if any_nonzero { 10i64.pow(k) } else { 1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn powers_of_ten() {
        assert_eq!(common_power_of_ten([90000, 3990000].into_iter()), 10000);
        assert_eq!(common_power_of_ten([437020, 0].into_iter()), 10);
        assert_eq!(common_power_of_ten([7, 70].into_iter()), 1);
        assert_eq!(common_power_of_ten([0, 0].into_iter()), 1);
        assert_eq!(common_power_of_ten([i64::MIN].into_iter()), 1);
        assert_eq!(divisor_of(0.0001).unwrap(), 10000);
        assert_eq!(divisor_of(1.0).unwrap(), 1);
        assert!(divisor_of(0.3).is_err());
        assert!(divisor_of(2.0).is_err());
        assert!(divisor_of(f64::NAN).is_err());
    }

    #[test]
    fn doubles_with_few_decimals_are_value_encoded() {
        let vals: Vec<CellValue> = (1..=100)
            .map(|i| CellValue::Real(f64::from(i) / 2.5))
            .collect();
        let a = value_real(&vals, &DataType::Double, None).unwrap().unwrap();
        assert_eq!(
            (a.magnitude, a.base_id, a.storage_type),
            (10.0, 1, StorageType::Real)
        );
        assert_eq!(a.ids.first(), Some(&3));
        let thirds: Vec<CellValue> = (1..=10)
            .map(|i| CellValue::Real(f64::from(i) / 3.0))
            .collect();
        assert!(
            value_real(&thirds, &DataType::Double, None)
                .unwrap()
                .is_none()
        );
        let p = ValueParams {
            base_id: 13,
            magnitude: 1000.0,
        };
        let sixteenths: Vec<CellValue> = (1..=10)
            .map(|i| CellValue::Real(f64::from(i) / 62.5))
            .collect();
        let a = value_real(&sixteenths, &DataType::Double, Some(p))
            .unwrap()
            .unwrap();
        assert_eq!(a.ids.first(), Some(&3));
        let bad = ValueParams {
            base_id: 0,
            magnitude: 3.0,
        };
        assert!(value_real(&sixteenths, &DataType::Double, Some(bad)).is_err());
    }

    /// Engine-written `Value * 1E+15`: Magnitude 10^-12 with the engine's BaseId re-encodes to
    /// the engine's ids; values that are not multiples are refused.
    #[test]
    fn doubles_scaled_down_by_a_negative_power_of_ten() {
        let vals: Vec<CellValue> = (1..=5000)
            .map(|i| CellValue::Real(f64::from(i) * 1e15))
            .collect();
        let p = ValueParams {
            base_id: 997,
            magnitude: 1e-12,
        };
        let a = value_real(&vals, &DataType::Double, Some(p))
            .unwrap()
            .unwrap();
        assert_eq!(a.ids.first(), Some(&3));
        assert_eq!(a.ids.last(), Some(&4_999_003));
        assert!(value_real(&[CellValue::Real(1.5e12)], &DataType::Double, Some(p)).is_err());
        assert!(value_real(&[CellValue::Real(0.5)], &DataType::Double, Some(p)).is_err());
        let p16 = ValueParams {
            base_id: 0,
            magnitude: 1e-16,
        };
        assert!(value_real(&vals, &DataType::Double, Some(p16)).is_err());
        // Without parameters the encoder does not pick a negative power: hash encoding.
        assert!(
            value_real(&vals, &DataType::Double, None)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn hash_ids_follow_the_seed_then_first_occurrence() {
        let options = EncodeOptions {
            encoding: EncodingRequest::Hash,
            dictionary_seed: vec![
                CellValue::Text("b".into()),
                CellValue::Null,
                CellValue::Text("z".into()),
            ],
            ..EncodeOptions::default()
        };
        let rows: Vec<CellValue> = ["a", "b", "a"]
            .into_iter()
            .map(|s| CellValue::Text(s.into()))
            .chain([CellValue::Null])
            .collect();
        let a = assign(&rows, &DataType::String, &options).unwrap();
        assert_eq!(a.ids, vec![5, 3, 5, 2]);
        assert_eq!(a.distinct, 2, "the seeded \"z\" is not used by any row");
        let Some(Dictionary::String(d)) = a.dictionary else {
            panic!("string dictionary")
        };
        assert_eq!(d, vec!["b", "z", "a"]);
    }

    #[test]
    fn reals_fold_signed_zero_and_nan() {
        let options = EncodeOptions {
            encoding: EncodingRequest::Hash,
            ..EncodeOptions::default()
        };
        let rows = [
            CellValue::Real(0.0),
            CellValue::Real(-0.0),
            CellValue::Real(f64::NAN),
            CellValue::Real(-f64::NAN),
        ];
        let a = assign(&rows, &DataType::Double, &options).unwrap();
        assert_eq!(a.ids, vec![3, 3, 4, 4]);
    }

    #[test]
    fn auto_rules() {
        let auto = EncodeOptions::default();
        // 20 rows per distinct value: value encoding; 21: hash
        let rows: Vec<CellValue> = (0..40).map(|i| CellValue::Int(i % 2 * 7)).collect();
        let a = assign(&rows, &DataType::Int64, &auto).unwrap();
        assert_eq!(a.kind, DictionaryEncoding::Value);
        let rows: Vec<CellValue> = (0..42).map(|i| CellValue::Int(i % 2 * 7)).collect();
        assert_eq!(
            assign(&rows, &DataType::Int64, &auto).unwrap().kind,
            DictionaryEncoding::Hash
        );
        // a huge range does not fit in 2^31 ids
        let rows = [CellValue::Int(1), CellValue::Int(1 << 40)];
        assert_eq!(
            assign(&rows, &DataType::Int64, &auto).unwrap().kind,
            DictionaryEncoding::Hash
        );
        let rows = [CellValue::Decimal(1_0000), CellValue::Decimal(25_0000)];
        let a = assign(&rows, &DataType::Decimal, &auto).unwrap();
        assert_eq!(
            (a.kind, a.base_id, a.magnitude),
            (DictionaryEncoding::Value, -2, 1e-4)
        );
        for t in [DataType::Double, DataType::DateTime, DataType::Boolean] {
            let rows = [CellValue::Null];
            assert_eq!(
                assign(&rows, &t, &auto).unwrap().kind,
                DictionaryEncoding::Hash
            );
        }
    }

    #[test]
    fn refuses_bad_input() {
        let auto = EncodeOptions::default();
        assert!(assign(&[CellValue::Text("a\0b".into())], &DataType::String, &auto).is_err());
        assert!(assign(&[CellValue::Real(1.0)], &DataType::Int64, &auto).is_err());
        assert!(assign(&[CellValue::Null], &DataType::Variant, &auto).is_err());
        assert!(assign(&[CellValue::Int(2)], &DataType::Boolean, &auto).is_err());
        let value = EncodeOptions {
            encoding: EncodingRequest::Value { params: None },
            ..EncodeOptions::default()
        };
        assert!(assign(&[CellValue::Text("a".into())], &DataType::String, &value).is_err());
        let p = EncodeOptions {
            encoding: EncodingRequest::Value {
                params: Some(ValueParams {
                    base_id: 0,
                    magnitude: 1.0,
                }),
            },
            ..EncodeOptions::default()
        };
        // id 0 is below the first data id
        assert!(assign(&[CellValue::Int(0)], &DataType::Int64, &p).is_err());
    }
}
