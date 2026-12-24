//! `Number.*`, `Int64.From` & co., and `Logical.*` functions.

use pbi_locale::Culture;

use super::Builder;
use super::args::{arg, culture_arg, int_arg, num_arg, req_num, text_arg};
use super::convert::{apply_facet, parse_number_in, to_logical, to_number_in};
use crate::eval::interp::{Interp, convert_error};
use crate::merror::MError;
use crate::value::digits::{Digits, Rounding, general_number, round_number};
use crate::value::format::number_to_text_in;
use crate::value::{Facet, Value};

pub(super) fn register(b: &mut Builder) {
    b.func("Number.From", &["value", "?culture"], from);
    b.func("Number.FromText", &["text", "?culture"], from_text);
    b.func("Number.ToText", &["number", "?format", "?culture"], to_text);
    b.func(
        "Number.Round",
        &["number", "?digits", "?roundingMode"],
        round,
    );
    b.func("Number.RoundUp", &["number", "?digits"], round_up);
    b.func("Number.RoundDown", &["number", "?digits"], round_down);
    b.func(
        "Number.RoundTowardZero",
        &["number", "?digits"],
        round_toward_zero,
    );
    b.func(
        "Number.RoundAwayFromZero",
        &["number", "?digits"],
        round_away_from_zero,
    );
    b.func("Number.Abs", &["number"], abs);
    b.func("Number.BitwiseAnd", &["number1", "number2"], |_, a| {
        bitwise(a, |x, y| x & y)
    });
    b.func("Number.BitwiseOr", &["number1", "number2"], |_, a| {
        bitwise(a, |x, y| x | y)
    });
    b.func("Number.BitwiseXor", &["number1", "number2"], |_, a| {
        bitwise(a, |x, y| x ^ y)
    });
    b.func(
        "Number.BitwiseShiftLeft",
        &["number1", "number2"],
        |_, a| bitwise(a, |x, y| x.wrapping_shl((y & 63) as u32)),
    );
    b.func(
        "Number.BitwiseShiftRight",
        &["number1", "number2"],
        |_, a| bitwise(a, |x, y| x.wrapping_shr((y & 63) as u32)),
    );
    b.func("Number.BitwiseNot", &["number"], |_, a| {
        match num_arg(a, 0)? {
            None => Ok(Value::Null),
            Some(n) => Ok(Value::Number(!to_int64(n)? as f64)),
        }
    });
    b.func("Number.Sign", &["number"], sign);
    b.func("Number.Mod", &["number", "divisor", "?precision"], modulo);
    b.func(
        "Number.IntegerDivide",
        &["number1", "number2", "?precision"],
        integer_divide,
    );
    b.func("Number.Power", &["number", "power"], power);
    b.func("Number.Sqrt", &["number"], sqrt);
    b.func("Number.Exp", &["number"], exp);
    b.func("Number.Ln", &["number"], ln);
    b.func("Number.Log10", &["number"], log10);
    b.func("Number.IsNaN", &["number"], is_nan);
    b.func("Number.IsEven", &["number"], is_even);
    b.func("Number.IsOdd", &["number"], is_odd);
    b.func("Number.Log", &["number", "?base"], log);
    b.func("Number.Sin", &["number"], |_, a| unary(a, f64::sin));
    b.func("Number.Cos", &["number"], |_, a| unary(a, f64::cos));
    b.func("Number.Tan", &["number"], |_, a| unary(a, f64::tan));
    b.func("Number.Asin", &["number"], |_, a| unary(a, f64::asin));
    b.func("Number.Acos", &["number"], |_, a| unary(a, f64::acos));
    b.func("Number.Atan", &["number"], |_, a| unary(a, f64::atan));
    b.func("Number.Atan2", &["y", "x"], |_, a| binary(a, f64::atan2));
    b.func("Number.Sinh", &["number"], |_, a| unary(a, f64::sinh));
    b.func("Number.Cosh", &["number"], |_, a| unary(a, f64::cosh));
    b.func("Number.Tanh", &["number"], |_, a| unary(a, f64::tanh));
    b.func("Number.Factorial", &["number"], factorial);
    b.func(
        "Number.Combinations",
        &["setSize", "combinationSize"],
        combinations,
    );
    b.func(
        "Number.Permutations",
        &["setSize", "permutationSize"],
        permutations,
    );
    b.func("Number.Random", &[], random);
    b.func("Number.RandomBetween", &["bottom", "top"], random_between);
    b.func("List.Random", &["count", "?seed"], list_random);
    b.value("Number.PI", Value::Number(std::f64::consts::PI));
    b.value("Number.E", Value::Number(std::f64::consts::E));
    b.value("Number.Epsilon", Value::Number(f64::from_bits(1)));
    b.value("Number.PositiveInfinity", Value::Number(f64::INFINITY));
    b.value("Number.NegativeInfinity", Value::Number(f64::NEG_INFINITY));
    b.value("Number.NaN", Value::Number(f64::NAN));
    b.func(
        "Int64.From",
        &["value", "?culture", "?roundingMode"],
        int64_from,
    );
    b.func(
        "Int32.From",
        &["value", "?culture", "?roundingMode"],
        int32_from,
    );
    b.func(
        "Int16.From",
        &["value", "?culture", "?roundingMode"],
        int16_from,
    );
    b.func(
        "Int8.From",
        &["value", "?culture", "?roundingMode"],
        int8_from,
    );
    b.func(
        "Byte.From",
        &["value", "?culture", "?roundingMode"],
        byte_from,
    );
    b.func("Decimal.From", &["value", "?culture"], from);
    b.func("Double.From", &["value", "?culture"], from);
    b.func("Single.From", &["value", "?culture"], from);
    b.func(
        "Currency.From",
        &["value", "?culture", "?roundingMode"],
        currency_from,
    );
    b.func("Percentage.From", &["value", "?culture"], from);
    b.func("Logical.From", &["value"], logical_from);
    b.func("Logical.FromText", &["text"], logical_from_text);
    b.func("Logical.ToText", &["logicalValue"], logical_to_text);
    b.consts(&[
        ("RoundingMode.Up", 0.0),
        ("RoundingMode.Down", 1.0),
        ("RoundingMode.AwayFromZero", 2.0),
        ("RoundingMode.TowardZero", 3.0),
        ("RoundingMode.ToEven", 4.0),
    ]);
}

fn number_or_null(
    args: &[Value],
    f: impl FnOnce(f64) -> Result<Value, MError>,
) -> Result<Value, MError> {
    match num_arg(args, 0)? {
        None => Ok(Value::Null),
        Some(n) => f(n),
    }
}

fn from(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    to_number_in(arg(args, 0), culture_arg(args, 1)?)
}

fn from_text(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let culture = culture_arg(args, 1)?;
    match text_arg(args, 0, "Number.FromText")? {
        None => Ok(Value::Null),
        Some(t) => parse_number_in(t, culture)
            .map(Value::Number)
            .ok_or_else(|| MError::Evaluation {
                reason: "DataFormat.Error".into(),
                message: "We couldn't convert to Number.".into(),
                detail: Some(Box::new(Value::text(t))),
                location: None,
                fields: None,
            }),
    }
}

/// `F`/`N`/`P`/`C`-style text: the 15-digit buffer rounded half away from zero to `decimals`; a
/// negative number that rounds to zero loses its sign (.NET Framework).
fn fixed_parts_in(
    mut d: Digits,
    decimals: usize,
    grouping: bool,
    culture: &Culture,
) -> (bool, String) {
    d.round(
        i32::try_from(decimals).unwrap_or(i32::MAX),
        Rounding::HalfAwayFromZero,
    );
    let (int, frac) = d.fixed_parts(decimals);
    let negative = d.negative && !d.is_zero();
    let int = if grouping {
        culture.group_digits(&int, false)
    } else {
        int
    };
    let mag = if decimals == 0 {
        int
    } else {
        format!("{int}{}{frac}", culture.decimal)
    };
    (negative, mag)
}

fn fixed_text_in(d: Digits, decimals: usize, grouping: bool, culture: &Culture) -> String {
    let (neg, mag) = fixed_parts_in(d, decimals, grouping, culture);
    if neg { format!("-{mag}") } else { mag }
}

fn fixed(n: f64, decimals: usize, grouping: bool, culture: &Culture) -> String {
    match Digits::of(n, 15) {
        Some(d) => fixed_text_in(d, decimals, grouping, culture),
        None => number_to_text_in(n, culture),
    }
}

/// `E`-style text: `d.ddd` + `E` + sign + at least three exponent digits.
fn exponential(n: f64, decimals: usize, e: char, culture: &Culture) -> String {
    let Some(mut d) = Digits::of(n, 15) else {
        return number_to_text_in(n, culture);
    };
    if !d.is_zero() {
        let keep = i64::try_from(decimals).unwrap_or(0) + 1 - i64::from(d.exponent()) - 1;
        d.round(
            i32::try_from(keep).unwrap_or(i32::MAX),
            Rounding::HalfAwayFromZero,
        );
    }
    let s = d.scientific(Some(decimals), e, 3);
    if culture.decimal == '.' {
        s
    } else {
        s.replace('.', &culture.decimal.to_string())
    }
}

fn apply_decimal(s: String, culture: &Culture) -> String {
    if culture.decimal == '.' {
        s
    } else {
        s.replace('.', &culture.decimal.to_string())
    }
}

/// .NET-style numeric formats: `G[n]`, `R`, `C[n]`, `D[n]`, `E[n]`, `F[n]`, `N[n]`, `P[n]`, `X[n]`, and
/// simple custom patterns (`0.00`, `#,##0.##`, `000`).
pub(crate) fn format_number_in(n: f64, fmt: &str, culture: &Culture) -> Result<String, MError> {
    let precision = |rest: &str, default: usize| -> Result<usize, MError> {
        if rest.is_empty() {
            Ok(default)
        } else {
            rest.parse::<usize>()
                .ok()
                .filter(|p| *p <= 99)
                .ok_or_else(|| MError::expression(format!("The format '{fmt}' is not supported.")))
        }
    };
    let mut chars = fmt.chars();
    let letter = chars.next();
    let first = letter.map(|c| c.to_ascii_uppercase());
    let rest = chars.as_str();
    let standard = rest.chars().all(|c| c.is_ascii_digit());
    let e = if letter.is_some_and(|c| c.is_ascii_lowercase()) {
        'e'
    } else {
        'E'
    };
    match first {
        None => Ok(number_to_text_in(n, culture)),
        Some('R') if standard => Ok(number_to_text_in(n, culture)),
        Some('G') if standard => {
            let p = precision(rest, 0)?;
            Ok(match Digits::of(n, if p == 0 { 15 } else { p }) {
                Some(d) if p == 0 => apply_decimal(general_number(n, &d, 15, e), culture),
                Some(d) => apply_decimal(d.general(p, e), culture),
                None => number_to_text_in(n, culture),
            })
        }
        Some('C') if standard => {
            let decimals = precision(rest, usize::from(culture.currency.digits))?;
            Ok(match Digits::of(n, 15) {
                Some(d) => {
                    let (neg, mag) = fixed_parts_in(d, decimals, true, culture);
                    culture.format_currency(&mag, neg, true)
                }
                None => number_to_text_in(n, culture),
            })
        }
        Some('D') if standard => {
            if n.fract() != 0.0 {
                return Err(MError::expression("We expected an integer value."));
            }
            let width = precision(rest, 0)?;
            let i = n as i64;
            Ok(if i < 0 {
                format!("-{:0width$}", i.unsigned_abs())
            } else {
                format!("{i:0width$}")
            })
        }
        Some('E') if standard => Ok(exponential(n, precision(rest, 6)?, e, culture)),
        Some('F') if standard => Ok(fixed(n, precision(rest, 2)?, false, culture)),
        Some('N') if standard => Ok(fixed(n, precision(rest, 2)?, true, culture)),
        Some('P') if standard => {
            let decimals = precision(rest, 2)?;
            Ok(match Digits::of(n, 15) {
                Some(mut d) => {
                    d.shift(2);
                    let signed = fixed_text_in(d, decimals, true, culture);
                    culture.format_percent(&signed)
                }
                None => number_to_text_in(n, culture),
            })
        }
        Some('X') if standard && n.fract() == 0.0 && n >= 0.0 => {
            let width = precision(rest, 0)?;
            let s = format!("{:0width$X}", n as u64);
            Ok(if fmt.starts_with('x') {
                s.to_lowercase()
            } else {
                s
            })
        }
        _ => custom_format(n, fmt, culture),
    }
}

fn custom_format(n: f64, fmt: &str, culture: &Culture) -> Result<String, MError> {
    let start = fmt
        .find(['0', '#'])
        .ok_or_else(|| MError::expression(format!("The format '{fmt}' is not supported.")))?;
    let end = fmt.rfind(['0', '#']).map_or(start, |e| e + 1);
    let (prefix, pattern, suffix) = (&fmt[..start], &fmt[start..end], &fmt[end..]);
    if pattern.chars().any(|c| !matches!(c, '0' | '#' | ',' | '.')) {
        return Err(MError::expression(format!(
            "The format '{fmt}' is not supported."
        )));
    }
    let percent = suffix.contains('%') || prefix.contains('%');
    let Some(mut d) = Digits::of(n, 15) else {
        return Ok(number_to_text_in(n, culture));
    };
    if percent {
        d.shift(2);
    }
    let (int_pat, frac_pat) = pattern.split_once('.').unwrap_or((pattern, ""));
    let min_dec = frac_pat.chars().filter(|&c| c == '0').count();
    let max_dec = frac_pat.chars().filter(|&c| c == '0' || c == '#').count();
    let int_min = int_pat.chars().filter(|&c| c == '0').count();
    let grouping = int_pat.contains(',');
    d.round(
        i32::try_from(max_dec).unwrap_or(i32::MAX),
        Rounding::HalfAwayFromZero,
    );
    let (int_part, mut frac) = d.fixed_parts(max_dec);
    while frac.len() > min_dec && frac.ends_with('0') {
        frac.pop();
    }
    let sign = if d.negative && !d.is_zero() { "-" } else { "" };
    let digits = int_part.trim_start_matches('0');
    let mut int_digits = format!("{digits:0>int_min$}");
    if grouping {
        int_digits = culture.group_digits(&int_digits, false);
    }
    let mut out = format!("{prefix}{sign}{int_digits}");
    if !frac.is_empty() {
        out.push(culture.decimal);
        out.push_str(&frac);
    }
    out.push_str(suffix);
    Ok(out)
}

fn to_text(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let fmt = text_arg(args, 1, "Number.ToText")?.unwrap_or("");
    let culture = culture_arg(args, 2)?;
    number_or_null(args, |n| {
        Ok(Value::text(format_number_in(n, fmt, culture)?))
    })
}

/// Rounds to `digits` decimals breaking ties with an M `RoundingMode` (default `ToEven`).
pub(crate) fn round_with_mode(n: f64, digits: i32, mode: Option<f64>) -> Result<f64, MError> {
    let rounding = match mode {
        None => Rounding::HalfEven,
        Some(m) => Rounding::from_mode(m as i64)
            .filter(|_| m.fract() == 0.0)
            .ok_or_else(|| MError::expression(format!("{m} is not a valid RoundingMode value.")))?,
    };
    Ok(round_number(n, digits, rounding))
}

fn digits_arg(args: &[Value]) -> Result<i32, MError> {
    Ok(int_arg(args, 1)?.map_or(0, |d| d.clamp(-308, 308) as i32))
}

fn round(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let digits = digits_arg(args)?;
    let mode = num_arg(args, 2)?;
    number_or_null(args, |n| {
        Ok(Value::Number(round_with_mode(n, digits, mode)?))
    })
}

fn round_directed(args: &[Value], rounding: Rounding) -> Result<Value, MError> {
    let digits = digits_arg(args)?;
    number_or_null(args, |n| {
        Ok(Value::Number(round_number(n, digits, rounding)))
    })
}

fn round_up(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    round_directed(args, Rounding::Ceiling)
}

fn round_down(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    round_directed(args, Rounding::Floor)
}

fn round_away_from_zero(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    round_directed(args, Rounding::AwayFromZero)
}

fn round_toward_zero(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    round_directed(args, Rounding::TowardZero)
}

fn unary(args: &[Value], f: impl FnOnce(f64) -> f64) -> Result<Value, MError> {
    number_or_null(args, |n| Ok(Value::Number(f(n))))
}

fn abs(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    unary(args, f64::abs)
}

fn sign(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    unary(args, |n| {
        if n > 0.0 {
            1.0
        } else if n < 0.0 {
            -1.0
        } else {
            0.0
        }
    })
}

fn binary(args: &[Value], f: impl FnOnce(f64, f64) -> f64) -> Result<Value, MError> {
    match (num_arg(args, 0)?, num_arg(args, 1)?) {
        (Some(a), Some(b)) => Ok(Value::Number(f(a, b))),
        _ => Ok(Value::Null),
    }
}

fn modulo(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    binary(args, |a, b| a % b)
}

/// 2^63, the first `f64` outside the `i64` range.
const TWO_POW_63: f64 = 9_223_372_036_854_775_808.0;

/// A number as a 64-bit integer for the bitwise functions.
fn to_int64(n: f64) -> Result<i64, MError> {
    if n.fract() == 0.0 && (-TWO_POW_63..TWO_POW_63).contains(&n) {
        Ok(n as i64)
    } else {
        Err(MError::expression(
            "The number is out of range of a 64 bit integer value.",
        ))
    }
}

/// A binary bitwise operation on two 64-bit integers; `null` gives `null`.
fn bitwise(args: &[Value], op: impl Fn(i64, i64) -> i64) -> Result<Value, MError> {
    match (num_arg(args, 0)?, num_arg(args, 1)?) {
        (Some(x), Some(y)) => Ok(Value::Number(op(to_int64(x)?, to_int64(y)?) as f64)),
        _ => Ok(Value::Null),
    }
}

fn integer_divide(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    if num_arg(args, 1)? == Some(0.0) && num_arg(args, 0)?.is_some() {
        return Err(MError::expression("Attempted to divide by zero."));
    }
    binary(args, |a, b| (a / b).trunc())
}

fn power(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    binary(args, f64::powf)
}

fn sqrt(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    unary(args, f64::sqrt)
}

fn exp(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    unary(args, f64::exp)
}

fn ln(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    unary(args, f64::ln)
}

fn log10(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    unary(args, f64::log10)
}

fn is_nan(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    Ok(Value::Logical(req_num(args, 0)?.is_nan()))
}

fn is_even(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    Ok(Value::Logical(req_num(args, 0)? % 2.0 == 0.0))
}

fn is_odd(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    Ok(Value::Logical(req_num(args, 0)?.abs() % 2.0 == 1.0))
}

fn log(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let base = num_arg(args, 1)?;
    number_or_null(args, |n| {
        Ok(Value::Number(match base {
            None => n.ln(),
            Some(b) => n.log(b),
        }))
    })
}

/// A whole number at least 0 for the counting functions: a 64-bit integer, then unsigned.
fn whole(n: f64) -> Result<f64, MError> {
    let i = to_int64(n)?;
    if i < 0 {
        return Err(MError::expression(format!(
            "This function operates only on Unsigned values, but value {i} doesn't match the Unsigned pattern."
        )));
    }
    Ok(n)
}

/// `low · (low + 1) · … · high` in doubles; stops at infinity (171! overflows), so the loop is
/// bounded whatever the arguments.
fn product(low: f64, high: f64) -> f64 {
    let mut p = 1.0f64;
    let mut k = low.max(1.0);
    while k <= high && p.is_finite() {
        p *= k;
        k += 1.0;
    }
    p
}

fn factorial(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    number_or_null(args, |n| Ok(Value::Number(product(2.0, whole(n)?))))
}

/// `n` and `k` of `Number.Combinations` and `Number.Permutations`; `None` when either is null.
fn set_and_size(args: &[Value]) -> Result<Option<(f64, f64)>, MError> {
    let (Some(n), Some(k)) = (num_arg(args, 0)?, num_arg(args, 1)?) else {
        return Ok(None);
    };
    Ok(Some((whole(n)?, whole(k)?)))
}

/// `Number.Combinations(n, k)`: 0 when `k` is greater than `n`.
fn combinations(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let Some((n, k)) = set_and_size(args)? else {
        return Ok(Value::Null);
    };
    if k > n {
        return Ok(Value::Number(0.0));
    }
    // C(n, k) = C(n, n - k); each step keeps an integer: c · (n - k + i) / i. C(2m, m) passes the
    // double range before m = 600, so the loop stops early at infinity.
    let k = k.min(n - k);
    let mut c = 1.0f64;
    let mut i = 1.0f64;
    while i <= k && c.is_finite() {
        c = c * (n - k + i) / i;
        i += 1.0;
    }
    Ok(Value::Number(c.round()))
}

/// `Number.Permutations(n, k)`: 0 when `k` is greater than `n`.
fn permutations(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    let Some((n, k)) = set_and_size(args)? else {
        return Ok(Value::Null);
    };
    if k > n {
        return Ok(Value::Number(0.0));
    }
    Ok(Value::Number(product(n - k + 1.0, n)))
}

/// A uniformly distributed double in `[0, 1)` from 64 random bits.
fn unit(bits: u64) -> f64 {
    (bits >> 11) as f64 / (1u64 << 53) as f64
}

fn random(it: &Interp, _: &[Value]) -> Result<Value, MError> {
    Ok(Value::Number(unit(it.next_random())))
}

fn random_between(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    let (bottom, top) = (req_num(args, 0)?, req_num(args, 1)?);
    Ok(Value::Number(
        bottom + unit(it.next_random()) * (top - bottom),
    ))
}

/// SplitMix64 step for `List.Random` with a seed: the same seed gives the same list.
fn split_mix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn list_random(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    let count = match arg(args, 0) {
        Value::Number(n) => {
            if n.fract() != 0.0 || !(f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(n) {
                return Err(MError::expression(
                    "The number is out of range of a 32 bit integer value.",
                ));
            }
            usize::try_from(*n as i64)
                .map_err(|_| MError::expression("The 'count' argument is out of range."))?
        }
        other => return Err(convert_error(other, "Number")),
    };
    it.check_rows(count)?;
    let mut seeded = int_arg(args, 1)?.map(|seed| seed as u64);
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        it.tick()?;
        let bits = match seeded.as_mut() {
            Some(state) => split_mix(state),
            None => it.next_random(),
        };
        out.push(Value::Number(unit(bits)));
    }
    Ok(Value::List(crate::value::ListValue::from_values(out)))
}

fn integer_from(args: &[Value], facet: Facet) -> Result<Value, MError> {
    match to_number_in(arg(args, 0), culture_arg(args, 1)?)? {
        Value::Number(n) => {
            let mode = num_arg(args, 2)?;
            let r = round_with_mode(n, 0, mode)?;
            Ok(Value::Number(apply_facet(r, Some(facet))?))
        }
        other => Ok(other),
    }
}

fn int64_from(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    integer_from(args, Facet::Int64)
}

fn int32_from(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    integer_from(args, Facet::Int32)
}

fn int16_from(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    integer_from(args, Facet::Int16)
}

fn int8_from(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    integer_from(args, Facet::Int8)
}

fn byte_from(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    integer_from(args, Facet::Byte)
}

fn currency_from(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    match to_number_in(arg(args, 0), culture_arg(args, 1)?)? {
        Value::Number(n) => Ok(Value::Number(round_with_mode(n, 4, num_arg(args, 2)?)?)),
        other => Ok(other),
    }
}

fn logical_from(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    to_logical(arg(args, 0))
}

fn logical_from_text(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    match arg(args, 0) {
        Value::Null => Ok(Value::Null),
        v @ Value::Text(_) => to_logical(v),
        other => Err(convert_error(other, "Text")),
    }
}

fn logical_to_text(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    match arg(args, 0) {
        Value::Null => Ok(Value::Null),
        Value::Logical(b) => Ok(Value::text(if *b { "true" } else { "false" })),
        other => Err(convert_error(other, "Logical")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_numbers() {
        let f = |n, s| format_number_in(n, s, Culture::en_us()).unwrap_or_else(|e| e.to_string());
        assert_eq!(f(1234.5, "N"), "1,234.50");
        assert_eq!(f(1234.5, "F1"), "1234.5");
        assert_eq!(f(0.256, "P1"), "25.6%");
        assert_eq!(f(42.0, "D5"), "00042");
        assert_eq!(f(255.0, "X"), "FF");
        assert_eq!(f(1234.567, "#,##0.00"), "1,234.57");
        assert_eq!(f(3.0, "000"), "003");
        assert_eq!(f(2.5, "0.##"), "2.5");
        assert_eq!(f(1.5, ""), "1.5");
        assert_eq!(f(0.1 + 0.2, "G"), "0.3");
        assert_eq!(f(0.1 + 0.2, "R"), "0.30000000000000004");
        assert_eq!(f(1e21, "G"), "1000000000000000000000");
        assert_eq!(f(1e21, "G17"), "1E+21");
        assert_eq!(f(123456.0, "G5"), "1.2346E+05");
        assert_eq!(f(0.000123, "E2"), "1.23E-004");
        assert_eq!(f(1234.5, "E"), "1.234500E+003");
        assert_eq!(f(1234.5, "e3"), "1.235e+003");
        assert_eq!(f(-0.5, "E0"), "-5E-001");
        assert_eq!(f(0.0, "E2"), "0.00E+000");
        assert_eq!(f(9.99, "E1"), "1.0E+001");
        assert_eq!(f(2.675, "F2"), "2.68");
        assert_eq!(f(1.005, "F2"), "1.01");
        assert_eq!(f(-0.001, "F2"), "0.00");
        assert_eq!(f(2.5, "F0"), "3");
        assert_eq!(f(0.1, "F20"), "0.10000000000000000000");
        assert_eq!(f(1e21, "N0"), "1,000,000,000,000,000,000,000");
        assert_eq!(f(1.5, "P"), "150.00%");
        assert_eq!(f(2.675, "0.00"), "2.68");
        assert_eq!(
            f(123.456, "D"),
            "Expression.Error: We expected an integer value."
        );
    }
}
