// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! `BinaryFormat.*`: readers of values from the start of a binary value. A binary format is a
//! function; the combinators build readers of lists, records, length-limited parts, choices,
//! groups and transformed values from the number, text and binary readers. Numbers are
//! big-endian unless `BinaryFormat.ByteOrder` says otherwise. Every read is bounded by the data,
//! the nesting depth and the evaluation limits.

use std::sync::Arc;

use super::Builder;
use super::args::{arg, items};
use super::csv::decode_bytes;
use crate::eval::interp::{Interp, convert_error};
use crate::merror::MError;
use crate::value::ops::equals;
use crate::value::{BinaryValue, FunctionValue, NativeImpl, RecordValue, Value};

/// How deep formats may nest, and how deep reading may go (a choice can pick a format that
/// chooses again).
const MAX_DEPTH: usize = 200;

pub(super) fn register(b: &mut Builder) {
    for (name, p) in [
        ("BinaryFormat.Byte", Prim::Byte),
        ("BinaryFormat.SignedInteger16", Prim::I16),
        ("BinaryFormat.SignedInteger32", Prim::I32),
        ("BinaryFormat.SignedInteger64", Prim::I64),
        ("BinaryFormat.UnsignedInteger16", Prim::U16),
        ("BinaryFormat.UnsignedInteger32", Prim::U32),
        ("BinaryFormat.UnsignedInteger64", Prim::U64),
        ("BinaryFormat.Single", Prim::Single),
        ("BinaryFormat.Double", Prim::Double),
        ("BinaryFormat.Decimal", Prim::Decimal),
        ("BinaryFormat.Null", Prim::Null),
        (
            "BinaryFormat.7BitEncodedSignedInteger",
            Prim::Seven { signed: true },
        ),
        (
            "BinaryFormat.7BitEncodedUnsignedInteger",
            Prim::Seven { signed: false },
        ),
    ] {
        b.value(
            name,
            format_value(
                name,
                Arc::new(Fmt {
                    node: Node::Prim(p),
                    depth: 1,
                }),
            ),
        );
    }
    b.func("BinaryFormat.Binary", &["?length"], make_binary);
    b.func("BinaryFormat.Text", &["length", "?encoding"], make_text);
    b.func(
        "BinaryFormat.List",
        &["binaryFormat", "?countOrCondition"],
        make_list,
    );
    b.func("BinaryFormat.Record", &["record"], make_record);
    b.func(
        "BinaryFormat.Choice",
        &[
            "binaryFormat",
            "chooseFunction",
            "?type",
            "?combineFunction",
        ],
        make_choice,
    );
    b.func(
        "BinaryFormat.Length",
        &["binaryFormat", "length"],
        make_length,
    );
    b.func(
        "BinaryFormat.Transform",
        &["binaryFormat", "function"],
        make_transform,
    );
    b.func(
        "BinaryFormat.ByteOrder",
        &["binaryFormat", "byteOrder"],
        make_byte_order,
    );
    b.func(
        "BinaryFormat.Group",
        &["binaryFormat", "group", "?extra", "?lastKey"],
        make_group,
    );
}

/// The readers of single values.
#[derive(Debug, Clone, Copy)]
enum Prim {
    Byte,
    I16,
    I32,
    I64,
    U16,
    U32,
    U64,
    Single,
    Double,
    Decimal,
    Null,
    Seven { signed: bool },
}

/// A length or count: fixed, or read from the data by a format.
enum Len {
    Fixed(usize),
    Read(Arc<Fmt>),
}

/// Where a list ends.
enum End {
    /// At the end of the data.
    Rest,
    /// After a number of items.
    Count(Len),
    /// After the first item the condition is false for (that item kept).
    While(FunctionValue),
}

enum Node {
    Prim(Prim),
    Binary(Option<Len>),
    Text(Len, Option<u32>),
    List(Arc<Fmt>, End),
    Record(Vec<(Arc<str>, Arc<Fmt>)>),
    Choice(Arc<Fmt>, FunctionValue),
    Length(Arc<Fmt>, Len),
    Transform(Arc<Fmt>, FunctionValue),
    /// Little-endian (true) or big-endian (false) numbers inside.
    Order(Arc<Fmt>, bool),
    Group(Group),
}

/// `BinaryFormat.Group`: items each introduced by a key.
struct Group {
    key: Arc<Fmt>,
    items: Vec<GroupItem>,
    /// The format for the value after an unexpected key, from the key; `None`: an error.
    extra: Option<FunctionValue>,
    /// The key that ends the group.
    last: Option<Value>,
}

struct GroupItem {
    key: Value,
    fmt: Arc<Fmt>,
    occurrence: Occurrence,
    default: Value,
    transform: Option<FunctionValue>,
}

/// `BinaryOccurrence.Optional` (0), `Required` (1), `Repeating` (2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Occurrence {
    Optional,
    Required,
    Repeating,
}

/// A binary format: what it reads, and how deeply it nests.
struct Fmt {
    node: Node,
    depth: usize,
}

/// A format as an M function of one binary.
fn format_value(name: &str, fmt: Arc<Fmt>) -> Value {
    let reader = fmt.clone();
    let imp = NativeImpl::Dyn(Arc::new(move |it: &Interp, a: &[Value]| {
        read_binary(it, &reader, arg(a, 0))
    }));
    Value::Function(FunctionValue::native_with(
        name,
        &[("binary", false)],
        imp,
        None,
        Some(fmt),
    ))
}

/// The binary format a value is, if it is one.
fn as_fmt(v: &Value) -> Option<Arc<Fmt>> {
    let Value::Function(f) = v.plain() else {
        return None;
    };
    f.payload()?.clone().downcast::<Fmt>().ok()
}

fn fmt_arg(v: &Value) -> Result<Arc<Fmt>, MError> {
    match as_fmt(v) {
        Some(f) => Ok(f),
        None if matches!(v.plain(), Value::Function(_)) => {
            Err(MError::expression("The function is not a binary format."))
        }
        None => Err(convert_error(v, "Function")),
    }
}

fn func_of(v: &Value) -> Result<FunctionValue, MError> {
    match v.plain() {
        Value::Function(f) => Ok(f.clone()),
        other => Err(convert_error(other, "Function")),
    }
}

fn count_of(n: f64) -> Result<usize, MError> {
    if n.fract() != 0.0 || !(0.0..=9.007_199_254_740_992e15).contains(&n) {
        return Err(MError::expression(format!(
            "The length {n} must be a non-negative whole number."
        )));
    }
    Ok(usize::try_from(n as u64).unwrap_or(usize::MAX))
}

fn len_arg(v: &Value) -> Result<Len, MError> {
    match v.plain() {
        Value::Number(n) => Ok(Len::Fixed(count_of(*n)?)),
        _ => Ok(Len::Read(fmt_arg(v)?)),
    }
}

fn len_depth(l: &Len) -> usize {
    match l {
        Len::Fixed(_) => 0,
        Len::Read(f) => f.depth,
    }
}

/// A new format over its parts, refused when it nests too deeply.
fn build(name: &str, node: Node, inner: usize) -> Result<Value, MError> {
    let depth = inner.saturating_add(1);
    if depth > MAX_DEPTH {
        return Err(MError::expression(format!(
            "Binary formats cannot nest more than {MAX_DEPTH} deep."
        )));
    }
    Ok(format_value(name, Arc::new(Fmt { node, depth })))
}

fn make_binary(_: &Interp, a: &[Value]) -> Result<Value, MError> {
    let len = match arg(a, 0) {
        Value::Null => None,
        v => Some(len_arg(v)?),
    };
    let d = len.as_ref().map_or(0, len_depth);
    build("BinaryFormat.Binary", Node::Binary(len), d)
}

fn make_text(_: &Interp, a: &[Value]) -> Result<Value, MError> {
    let len = len_arg(arg(a, 0))?;
    let encoding = match arg(a, 1) {
        Value::Null => None,
        Value::Number(n) if n.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(n) => {
            Some(*n as u32)
        }
        other => return Err(convert_error(other, "Number")),
    };
    let d = len_depth(&len);
    build("BinaryFormat.Text", Node::Text(len, encoding), d)
}

fn make_list(_: &Interp, a: &[Value]) -> Result<Value, MError> {
    let item = fmt_arg(arg(a, 0))?;
    let end = match arg(a, 1) {
        Value::Null => End::Rest,
        Value::Number(n) => End::Count(Len::Fixed(count_of(*n)?)),
        v => match as_fmt(v) {
            Some(f) => End::Count(Len::Read(f)),
            None => End::While(func_of(v)?),
        },
    };
    let d = match &end {
        End::Count(l) => len_depth(l),
        _ => 0,
    };
    let depth = d.max(item.depth);
    build("BinaryFormat.List", Node::List(item, end), depth)
}

fn make_record(it: &Interp, a: &[Value]) -> Result<Value, MError> {
    let r = match arg(a, 0) {
        Value::Record(r) => r,
        other => return Err(convert_error(other, "Record")),
    };
    let mut fields = Vec::with_capacity(r.len());
    let mut d = 0;
    for (name, slot) in r.iter() {
        it.tick()?;
        let f = fmt_arg(&slot.force(it)?)?;
        d = d.max(f.depth);
        fields.push((name.clone(), f));
    }
    build("BinaryFormat.Record", Node::Record(fields), d)
}

fn make_choice(_: &Interp, a: &[Value]) -> Result<Value, MError> {
    let f = fmt_arg(arg(a, 0))?;
    let choose = func_of(arg(a, 1))?;
    match arg(a, 2) {
        Value::Null | Value::Type(_) => {}
        other => return Err(convert_error(other, "Type")),
    }
    if !arg(a, 3).is_null() {
        return Err(MError::unsupported(
            "BinaryFormat.Choice",
            "a combineFunction is not supported",
        ));
    }
    let d = f.depth;
    build("BinaryFormat.Choice", Node::Choice(f, choose), d)
}

fn make_length(_: &Interp, a: &[Value]) -> Result<Value, MError> {
    let f = fmt_arg(arg(a, 0))?;
    let len = len_arg(arg(a, 1))?;
    let d = f.depth.max(len_depth(&len));
    build("BinaryFormat.Length", Node::Length(f, len), d)
}

fn make_transform(_: &Interp, a: &[Value]) -> Result<Value, MError> {
    let f = fmt_arg(arg(a, 0))?;
    let g = func_of(arg(a, 1))?;
    let d = f.depth;
    build("BinaryFormat.Transform", Node::Transform(f, g), d)
}

/// `BinaryFormat.Group(keyFormat, items, extra, lastKey)`: each item a list `{key, format,
/// occurrence, default, transform}` (the last two optional).
fn make_group(it: &Interp, a: &[Value]) -> Result<Value, MError> {
    let key = fmt_arg(arg(a, 0))?;
    let mut d = key.depth;
    let list = match arg(a, 1) {
        Value::List(l) => l,
        other => return Err(convert_error(other, "List")),
    };
    let mut group = Vec::new();
    for item in items(it, list)? {
        let parts = match &item {
            Value::List(l) => items(it, l)?,
            other => return Err(convert_error(other, "List")),
        };
        if !(3..=5).contains(&parts.len()) {
            return Err(MError::expression(
                "Each item of a binary group is a list of 3 to 5 values.",
            ));
        }
        let get = |i: usize| parts.get(i).cloned().unwrap_or(Value::Null);
        let fmt = fmt_arg(&get(1))?;
        d = d.max(fmt.depth);
        let occurrence = match get(2) {
            Value::Number(0.0) => Occurrence::Optional,
            Value::Number(1.0) => Occurrence::Required,
            Value::Number(2.0) => Occurrence::Repeating,
            _ => {
                return Err(MError::expression(
                    "The occurrence must be a BinaryOccurrence value.",
                ));
            }
        };
        let transform = match get(4) {
            Value::Null => None,
            v => Some(func_of(&v)?),
        };
        group.push(GroupItem {
            key: get(0),
            fmt,
            occurrence,
            default: get(3),
            transform,
        });
    }
    let extra = match arg(a, 2) {
        Value::Null => None,
        v => Some(func_of(v)?),
    };
    let last = match arg(a, 3) {
        Value::Null => None,
        v => Some(v.clone()),
    };
    build(
        "BinaryFormat.Group",
        Node::Group(Group {
            key,
            items: group,
            extra,
            last,
        }),
        d,
    )
}

/// `ByteOrder.LittleEndian` is 0, `ByteOrder.BigEndian` 1 (the default of every format).
fn make_byte_order(_: &Interp, a: &[Value]) -> Result<Value, MError> {
    let f = fmt_arg(arg(a, 0))?;
    let little = match arg(a, 1) {
        Value::Number(n) if *n == 0.0 => true,
        Value::Number(n) if *n == 1.0 => false,
        _ => {
            return Err(MError::expression(
                "The byte order must be ByteOrder.LittleEndian or ByteOrder.BigEndian.",
            ));
        }
    };
    let d = f.depth;
    build("BinaryFormat.ByteOrder", Node::Order(f, little), d)
}

// ---------------------------------------------------------------------------------------------
// Reading
// ---------------------------------------------------------------------------------------------

struct Cur {
    data: Arc<[u8]>,
    pos: usize,
    end: usize,
    little: bool,
    depth: usize,
}

/// Desktop's error for a value cut short; `position` is the length of the input.
fn ended(position: usize) -> MError {
    MError::eval(
        "DataFormat.Error",
        format!(
            "There was a problem reading the binary format at position {position}.  The end of the input was reached before the value could be read."
        ),
    )
}

impl Cur {
    fn take(&mut self, n: usize) -> Result<&[u8], MError> {
        let length = self.data.len();
        let stop = match self.pos.checked_add(n) {
            Some(s) if s <= self.end => s,
            _ => return Err(ended(length)),
        };
        let start = self.pos;
        self.pos = stop;
        self.data.get(start..stop).ok_or_else(|| ended(length))
    }

    /// `N` bytes as a big-endian array (reversed when the order is little-endian).
    fn bytes<const N: usize>(&mut self) -> Result<[u8; N], MError> {
        let little = self.little;
        let mut out = [0u8; N];
        out.copy_from_slice(self.take(N)?);
        if little {
            out.reverse();
        }
        Ok(out)
    }
}

/// Reads with a format from the start of a binary value (a format called as a function).
fn read_binary(it: &Interp, fmt: &Fmt, v: &Value) -> Result<Value, MError> {
    let data = match v {
        Value::Binary(b) => b.bytes(it.opts.limits.max_binary_bytes)?,
        other => return Err(convert_error(other, "Binary")),
    };
    let end = data.len();
    let mut cur = Cur {
        data,
        pos: 0,
        end,
        little: false,
        depth: 0,
    };
    read(it, fmt, &mut cur)
}

fn int(i: i128) -> Value {
    Value::Number(i as f64)
}

fn read_prim(cur: &mut Cur, p: Prim) -> Result<Value, MError> {
    Ok(match p {
        Prim::Byte => int(i128::from(u8::from_be_bytes(cur.bytes()?))),
        Prim::I16 => int(i128::from(i16::from_be_bytes(cur.bytes()?))),
        Prim::I32 => int(i128::from(i32::from_be_bytes(cur.bytes()?))),
        Prim::I64 => int(i128::from(i64::from_be_bytes(cur.bytes()?))),
        Prim::U16 => int(i128::from(u16::from_be_bytes(cur.bytes()?))),
        Prim::U32 => int(i128::from(u32::from_be_bytes(cur.bytes()?))),
        Prim::U64 => int(i128::from(u64::from_be_bytes(cur.bytes()?))),
        Prim::Single => Value::Number(f64::from(f32::from_be_bytes(cur.bytes()?))),
        Prim::Double => Value::Number(f64::from_be_bytes(cur.bytes()?)),
        Prim::Decimal => read_dotnet_decimal(cur)?,
        Prim::Null => Value::Null,
        Prim::Seven { signed } => {
            // seven bits a byte, lowest first; a set high bit means another byte follows
            let mut v: u64 = 0;
            let mut shift = 0u32;
            loop {
                let [byte] = cur.bytes::<1>()?;
                if shift >= 64 {
                    return Err(MError::eval(
                        "DataFormat.Error",
                        "The 7-bit encoded integer is too long.",
                    ));
                }
                v |= u64::from(byte & 0x7F) << shift;
                shift += 7;
                if byte & 0x80 == 0 {
                    break;
                }
            }
            if signed {
                // zigzag: 0, -1, 1, -2, … are 0, 1, 2, 3, …
                let magnitude = i128::from(v >> 1);
                int(if v & 1 == 0 {
                    magnitude
                } else {
                    -magnitude - 1
                })
            } else {
                int(i128::from(v))
            }
        }
    })
}

/// A .NET decimal as it is stored in 16 bytes: the 96-bit mantissa as three 32-bit parts, lowest
/// first, then a 32-bit word holding the scale (bits 16 to 23) and the sign (bit 31), every part
/// little-endian whatever the format's byte order. Other bits set, or a scale above 28, is a
/// `DataFormat.Error`.
fn read_dotnet_decimal(cur: &mut Cur) -> Result<Value, MError> {
    let b = cur.take(16)?;
    let word = |i: usize| -> u32 {
        let mut w = [0u8; 4];
        if let Some(s) = b.get(i * 4..i * 4 + 4) {
            w.copy_from_slice(s);
        }
        u32::from_le_bytes(w)
    };
    let mant = u128::from(word(0)) | (u128::from(word(1)) << 32) | (u128::from(word(2)) << 64);
    let flags = word(3);
    let scale = (flags >> 16) & 0xFF;
    if flags & 0x7F00_FFFF != 0 || scale > 28 {
        return Err(MError::eval(
            "DataFormat.Error",
            "The bytes are not a valid decimal value.",
        ));
    }
    let magnitude = format!("{mant}e-{scale}").parse::<f64>().unwrap_or(0.0);
    Ok(Value::Number(if flags & 0x8000_0000 != 0 {
        -magnitude
    } else {
        magnitude
    }))
}

fn read_len(it: &Interp, l: &Len, cur: &mut Cur) -> Result<usize, MError> {
    match l {
        Len::Fixed(n) => Ok(*n),
        Len::Read(f) => match read(it, f, cur)? {
            Value::Number(n) => count_of(n),
            other => Err(convert_error(&other, "Number")),
        },
    }
}

fn read(it: &Interp, fmt: &Fmt, cur: &mut Cur) -> Result<Value, MError> {
    cur.depth += 1;
    if cur.depth > MAX_DEPTH {
        return Err(MError::expression(format!(
            "Binary formats cannot read more than {MAX_DEPTH} levels deep."
        )));
    }
    let r = read_inner(it, fmt, cur);
    cur.depth = cur.depth.saturating_sub(1);
    r
}

fn read_inner(it: &Interp, fmt: &Fmt, cur: &mut Cur) -> Result<Value, MError> {
    it.tick()?;
    match &fmt.node {
        Node::Prim(p) => read_prim(cur, *p),
        Node::Binary(len) => {
            let n = match len {
                Some(l) => read_len(it, l, cur)?,
                None => cur.end.saturating_sub(cur.pos),
            };
            let bytes = cur.take(n)?.to_vec();
            it.check_bytes(bytes.len())?;
            Ok(Value::Binary(BinaryValue::from_bytes(bytes)))
        }
        Node::Text(len, encoding) => {
            let n = read_len(it, len, cur)?;
            it.check_bytes(n)?;
            Ok(Value::text(decode_bytes(cur.take(n)?, *encoding)?))
        }
        Node::List(item, end) => {
            let mut out = Vec::new();
            match end {
                End::Rest => {
                    while cur.pos < cur.end {
                        let before = cur.pos;
                        out.push(read(it, item, cur)?);
                        it.check_rows(out.len())?;
                        if cur.pos == before {
                            // an item that reads no byte would repeat forever
                            break;
                        }
                    }
                }
                End::Count(l) => {
                    let n = read_len(it, l, cur)?;
                    it.check_rows(n)?;
                    for _ in 0..n {
                        out.push(read(it, item, cur)?);
                    }
                }
                End::While(cond) => {
                    while cur.pos < cur.end {
                        let v = read(it, item, cur)?;
                        let go = it.call(cond, std::slice::from_ref(&v))?;
                        out.push(v);
                        it.check_rows(out.len())?;
                        match go {
                            Value::Logical(true) => {}
                            Value::Logical(false) => break,
                            other => return Err(convert_error(&other, "Logical")),
                        }
                    }
                }
            }
            Ok(Value::list(out))
        }
        Node::Record(fields) => {
            let mut out = Vec::with_capacity(fields.len());
            for (n, f) in fields {
                out.push((n.clone(), read(it, f, cur)?));
            }
            Ok(Value::Record(RecordValue::from_pairs(out)?))
        }
        Node::Choice(f, choose) => {
            let v = read(it, f, cur)?;
            let chosen = it.call(choose, &[v])?;
            let g = fmt_arg(&chosen)?;
            read(it, &g, cur)
        }
        Node::Length(f, len) => {
            // a length past the end of the data stops at the end
            let n = read_len(it, len, cur)?;
            let stop = cur.pos.saturating_add(n).min(cur.end);
            let outer = cur.end;
            cur.end = stop;
            let r = read(it, f, cur);
            cur.end = outer;
            cur.pos = stop;
            r
        }
        Node::Transform(f, g) => {
            let v = read(it, f, cur)?;
            it.call(g, &[v])
        }
        Node::Order(f, little) => {
            let outer = cur.little;
            cur.little = *little;
            let r = read(it, f, cur);
            cur.little = outer;
            r
        }
        Node::Group(g) => read_group(it, g, cur),
    }
}

/// Reads keys and their items to the end of the data (or to the last key): an item read twice
/// that does not repeat, or a key the group does not list, has its value read with the format
/// `extra` gives for the key and dropped (without `extra`, an error). Then one value per item,
/// in the group's order: a repeating item the list of its values, a missing one its default
/// (`{}` for a repeating item, null otherwise), a missing required item an error; an item's
/// transform applies only to values that were read.
fn read_group(it: &Interp, g: &Group, cur: &mut Cur) -> Result<Value, MError> {
    let mut found: Vec<Vec<Value>> = g.items.iter().map(|_| Vec::new()).collect();
    while cur.pos < cur.end {
        let before = cur.pos;
        let key = read(it, &g.key, cur)?;
        if let Some(last) = &g.last
            && equals(it, &key, last, 0)?
        {
            break;
        }
        let mut slot = None;
        for (i, item) in g.items.iter().enumerate() {
            if equals(it, &item.key, &key, 0)? {
                let open = item.occurrence == Occurrence::Repeating
                    || found.get(i).is_some_and(Vec::is_empty);
                if open {
                    slot = Some(i);
                }
                break;
            }
        }
        match slot.and_then(|i| Some((i, g.items.get(i)?))) {
            Some((i, item)) => {
                let v = read(it, &item.fmt, cur)?;
                if let Some(values) = found.get_mut(i) {
                    values.push(v);
                    it.check_rows(values.len())?;
                }
            }
            None => {
                let Some(extra) = &g.extra else {
                    return Err(MError::eval(
                        "DataFormat.Error",
                        "An unknown item was encountered in the input.",
                    ));
                };
                let f = fmt_arg(&it.call(extra, &[key])?)?;
                read(it, &f, cur)?;
            }
        }
        if cur.pos == before {
            // a key and value that read no byte would repeat forever
            break;
        }
    }
    let mut out = Vec::with_capacity(g.items.len());
    for (item, values) in g.items.iter().zip(found) {
        if values.is_empty() {
            out.push(match item.occurrence {
                Occurrence::Required => {
                    return Err(MError::eval(
                        "DataFormat.Error",
                        "An item was expected but didn't appear in the input.",
                    ));
                }
                Occurrence::Repeating if item.default.is_null() => Value::list(Vec::new()),
                _ => item.default.clone(),
            });
            continue;
        }
        let v = match item.occurrence {
            Occurrence::Repeating => Value::list(values),
            _ => values.into_iter().next().unwrap_or(Value::Null),
        };
        out.push(match &item.transform {
            Some(f) => it.call(f, &[v])?,
            None => v,
        });
    }
    Ok(Value::list(out))
}
