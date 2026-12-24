// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! Spatial values: `Geography.FromWellKnownText`, `Geography.ToWellKnownText`,
//! `GeographyPoint.From` and their `Geometry` twins.
//!
//! A spatial value is a record, as the Power Query M reference describes: `Kind` (the shape's name
//! in capitals), then for a point its coordinates (`Longitude` and `Latitude` for geography, `X`
//! and `Y` for geometry, then `Z` and `M` when it has them), for a line string `Points` (a list of
//! points), for a polygon `Rings` (a list of line strings), and for the multi shapes and
//! collections `Components` (a list of shapes); `SRID` when the spatial reference is not the
//! flavour's default (4326 for geography, 0 for geometry). An empty point has `NaN` coordinates.
//!
//! The text is OGC Well-Known Text with an optional `SRID=n;` prefix, read the way Power BI
//! Desktop reads it: a point has two to four numbers (`NULL` skips `Z`), dimension tags (`Z`,
//! `M`, `ZM`) are refused, tokens are read only as far as the shape needs them (text after a
//! complete shape is ignored), and errors carry Desktop's messages. Output has no space before a
//! shape's parenthesis and numbers in .NET's default 15-digit form (`POINT(1 2 null 3)`).

use super::Builder;
use super::args::{arg, num_arg, req_num, text_arg};
use crate::eval::interp::{Interp, convert_error};
use crate::merror::{LimitKind, MError};
use crate::value::{RecordValue, Value};

pub(super) fn register(b: &mut Builder) {
    b.func(
        "Geography.FromWellKnownText",
        &["input"],
        geography_from_text,
    );
    b.func(
        "Geography.ToWellKnownText",
        &["input", "?omitSRID"],
        geography_to_text,
    );
    b.func(
        "GeographyPoint.From",
        &["longitude", "latitude", "?z", "?m", "?srid"],
        geography_point,
    );
    b.func("Geometry.FromWellKnownText", &["input"], geometry_from_text);
    b.func(
        "Geometry.ToWellKnownText",
        &["input", "?omitSRID"],
        geometry_to_text,
    );
    b.func(
        "GeometryPoint.From",
        &["x", "y", "?z", "?m", "?srid"],
        geometry_point,
    );
}

/// How deeply geometry collections may nest, in text or in records.
const MAX_DEPTH: usize = 64;

/// Geography or geometry: the coordinate names and the default spatial reference.
#[derive(Clone, Copy)]
struct Flavour {
    x: &'static str,
    y: &'static str,
    default_srid: i32,
    geographic: bool,
}

const GEOGRAPHY: Flavour = Flavour {
    x: "Longitude",
    y: "Latitude",
    default_srid: 4326,
    geographic: true,
};
const GEOMETRY: Flavour = Flavour {
    x: "X",
    y: "Y",
    default_srid: 0,
    geographic: false,
};

const KINDS: [&str; 7] = [
    "POINT",
    "LINESTRING",
    "POLYGON",
    "MULTIPOINT",
    "MULTILINESTRING",
    "MULTIPOLYGON",
    "GEOMETRYCOLLECTION",
];

/// The whole sphere, a geography-only shape without coordinates.
const FULLGLOBE: &str = "FULLGLOBE";

fn record(fields: Vec<(&str, Value)>) -> Result<Value, MError> {
    Ok(Value::Record(RecordValue::from_pairs(fields)?))
}

/// A number as .NET writes a double by default: 15 significant digits, in exponent form
/// (`1E+20`, `1.5E-07`) below 1E-05 and from 1E+15.
fn g15(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    if x == 0.0 {
        return "0".into();
    }
    let sci = format!("{:.14e}", x.abs());
    let (mantissa, exponent) = sci.split_once('e').unwrap_or((sci.as_str(), "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_end_matches('0');
    let sign = if x < 0.0 { "-" } else { "" };
    if !(-5 < exponent && exponent < 15) {
        let first = digits.get(..1).unwrap_or("0");
        let rest = digits.get(1..).unwrap_or_default();
        let dot = if rest.is_empty() { "" } else { "." };
        let exp_sign = if exponent < 0 { '-' } else { '+' };
        return format!(
            "{sign}{first}{dot}{rest}E{exp_sign}{:02}",
            exponent.unsigned_abs()
        );
    }
    let exponent = usize::try_from(exponent);
    match exponent {
        // 0.000ddd
        Err(_) => {
            let zeros = usize::try_from(-sci_exponent(&sci) - 1).unwrap_or(0);
            format!("{sign}0.{}{digits}", "0".repeat(zeros))
        }
        Ok(e) => {
            let int_len = e + 1;
            match (digits.get(..int_len), digits.get(int_len..)) {
                (Some(int), Some(frac)) if !frac.is_empty() => format!("{sign}{int}.{frac}"),
                _ => format!(
                    "{sign}{digits}{}",
                    "0".repeat(int_len.saturating_sub(digits.len()))
                ),
            }
        }
    }
}

fn sci_exponent(sci: &str) -> i32 {
    sci.split_once('e')
        .and_then(|(_, e)| e.parse().ok())
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------------------------
// Points
// ---------------------------------------------------------------------------------------------

fn geography_point(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    point_from(args, GEOGRAPHY)
}

fn geometry_point(_: &Interp, args: &[Value]) -> Result<Value, MError> {
    point_from(args, GEOMETRY)
}

/// A whole number within the 32-bit range.
fn int32(x: f64) -> Result<i32, MError> {
    if x.fract() == 0.0 && (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&x) {
        Ok(x as i32)
    } else {
        Err(MError::expression(
            "The number is out of range of a 32 bit integer value.",
        ))
    }
}

/// `GeographyPoint.From(longitude, latitude, z, m, srid)`: `Z` and `M` are fields only when
/// given, `SRID` only when it is not the flavour's default.
fn point_from(args: &[Value], f: Flavour) -> Result<Value, MError> {
    let mut fields = vec![
        ("Kind", Value::text("POINT")),
        (f.x, Value::Number(req_num(args, 0)?)),
        (f.y, Value::Number(req_num(args, 1)?)),
    ];
    for (name, i) in [("Z", 2), ("M", 3)] {
        if let Some(v) = num_arg(args, i)? {
            fields.push((name, Value::Number(v)));
        }
    }
    if let Some(srid) = num_arg(args, 4)? {
        let srid = int32(srid)?;
        if srid != f.default_srid {
            fields.push(("SRID", Value::Number(f64::from(srid))));
        }
    }
    record(fields)
}

// ---------------------------------------------------------------------------------------------
// Reading Well-Known Text
// ---------------------------------------------------------------------------------------------

fn geography_from_text(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    match text_arg(args, 0, "")? {
        Some(t) => read(it, t, GEOGRAPHY),
        None => Ok(Value::Null),
    }
}

fn geometry_from_text(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    match text_arg(args, 0, "")? {
        Some(t) => read(it, t, GEOMETRY),
        None => Ok(Value::Null),
    }
}

/// Desktop's error for text it cannot read, with the reason in the middle.
fn parse_failed(detail: impl std::fmt::Display) -> MError {
    MError::data_format(format!(
        "Spatial text parsing failed. Either the input '{detail}' is not valid Well Known Text input or it uses features that are not supported."
    ))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TokenType {
    Text,
    Equals,
    Number,
    Semicolon,
    LeftParen,
    RightParen,
    Period,
    Comma,
}

impl TokenType {
    fn name(self) -> &'static str {
        match self {
            TokenType::Text => "Text",
            TokenType::Equals => "Equals",
            TokenType::Number => "Number",
            TokenType::Semicolon => "Semicolon",
            TokenType::LeftParen => "LeftParen",
            TokenType::RightParen => "RightParen",
            TokenType::Period => "Period",
            TokenType::Comma => "Comma",
        }
    }

    /// The number Desktop's messages show for the type.
    fn code(self) -> u8 {
        match self {
            TokenType::Text => 0,
            TokenType::Equals => 1,
            TokenType::Number => 2,
            TokenType::Semicolon => 3,
            TokenType::LeftParen => 4,
            TokenType::RightParen => 5,
            TokenType::Period => 6,
            TokenType::Comma => 7,
        }
    }
}

#[derive(Clone, Copy)]
struct Token<'a> {
    ty: TokenType,
    text: &'a str,
}

/// Splits the text into tokens on demand: letters, digits with an optional sign and exponent
/// (a fraction is a number, a period and a number), and the punctuation `=;(),.`.
struct Lexer<'a> {
    src: &'a str,
    pos: usize,
    /// The last token read; it stays when the text runs out.
    current: Option<Token<'a>>,
    peeked: Option<Token<'a>>,
}

impl<'a> Lexer<'a> {
    fn lex(&mut self) -> Result<Option<Token<'a>>, MError> {
        let rest = self.src.get(self.pos..).unwrap_or_default();
        let trimmed = rest.trim_start();
        let start = self.pos + (rest.len() - trimmed.len());
        let Some(c) = trimmed.chars().next() else {
            self.pos = self.src.len();
            return Ok(None);
        };
        let (ty, len) = match c {
            '=' => (TokenType::Equals, 1),
            ';' => (TokenType::Semicolon, 1),
            '(' => (TokenType::LeftParen, 1),
            ')' => (TokenType::RightParen, 1),
            '.' => (TokenType::Period, 1),
            ',' => (TokenType::Comma, 1),
            c if c.is_ascii_alphabetic() => (
                TokenType::Text,
                trimmed
                    .find(|c: char| !c.is_ascii_alphabetic())
                    .unwrap_or(trimmed.len()),
            ),
            c if c.is_ascii_digit() || c == '+' || c == '-' => {
                (TokenType::Number, number_len(trimmed.as_bytes()))
            }
            other => {
                return Err(parse_failed(format_args!(
                    "Unexpected character '{other}' found in text."
                )));
            }
        };
        self.pos = start + len;
        Ok(Some(Token {
            ty,
            text: trimmed.get(..len).unwrap_or_default(),
        }))
    }

    fn peek(&mut self) -> Result<Option<Token<'a>>, MError> {
        if self.peeked.is_none() {
            self.peeked = self.lex()?;
        }
        Ok(self.peeked)
    }

    /// Reads the next token into `current`; false at the end of the text.
    fn next(&mut self) -> Result<bool, MError> {
        let token = match self.peeked.take() {
            Some(t) => Some(t),
            None => self.lex()?,
        };
        Ok(match token {
            Some(t) => {
                self.current = Some(t);
                true
            }
            None => false,
        })
    }
}

/// The length of a number token: a sign, digits, and an exponent when digits follow it.
fn number_len(s: &[u8]) -> usize {
    let digits_from = |mut i: usize| {
        while s.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        i
    };
    let start = usize::from(matches!(s.first(), Some(b'+' | b'-')));
    let end = digits_from(start);
    if matches!(s.get(end), Some(b'e' | b'E')) {
        let sign = end + 1 + usize::from(matches!(s.get(end + 1), Some(b'+' | b'-')));
        if s.get(sign).is_some_and(u8::is_ascii_digit) {
            return digits_from(sign);
        }
    }
    end
}

struct Point {
    x: f64,
    y: f64,
    z: Option<f64>,
    m: Option<f64>,
}

struct Reader<'a, 'i> {
    lex: Lexer<'a>,
    f: Flavour,
    it: &'i Interp,
}

/// Reads the text; a `DataFormat.Error` carries the text as its detail.
fn read(it: &Interp, input: &str, f: Flavour) -> Result<Value, MError> {
    let mut r = Reader {
        lex: Lexer {
            src: input,
            pos: 0,
            current: None,
            peeked: None,
        },
        f,
        it,
    };
    let shape = (|| {
        let srid = r.srid()?;
        let shape = r.tagged(0)?;
        Ok::<_, MError>((srid, shape))
    })();
    let (srid, shape) = shape.map_err(|e| with_input(e, input))?;
    match (srid, shape) {
        (Some(n), Value::Record(rec)) if n != f.default_srid => {
            let mut fields = Vec::with_capacity(rec.len() + 1);
            for (name, slot) in rec.iter() {
                fields.push((name.clone(), slot.force(it)?));
            }
            fields.push(("SRID".into(), Value::Number(f64::from(n))));
            Ok(Value::Record(RecordValue::from_pairs(fields)?))
        }
        (_, shape) => Ok(shape),
    }
}

fn with_input(e: MError, input: &str) -> MError {
    match e {
        MError::Evaluation {
            reason,
            message,
            detail: None,
            location,
            fields,
        } if reason == "DataFormat.Error" => MError::Evaluation {
            reason,
            message,
            detail: Some(Box::new(Value::text(input))),
            location,
            fields,
        },
        other => other,
    }
}

impl<'a> Reader<'a, '_> {
    fn expecting(&self, ty: TokenType) -> MError {
        let found = match self.lex.current {
            Some(t) => format!("Type:[{}] Text:[{}]", t.ty.code(), t.text),
            None => String::new(),
        };
        parse_failed(format_args!(
            "Expecting token type \"{}\" with text \"\" but found \"{found}\".",
            ty.name()
        ))
    }

    /// Reads a token of the type and returns its text.
    fn read_token(&mut self, ty: TokenType) -> Result<&'a str, MError> {
        if self.lex.next()?
            && let Some(t) = self.lex.current
            && t.ty == ty
        {
            return Ok(t.text);
        }
        Err(self.expecting(ty))
    }

    fn peek_is(&mut self, ty: TokenType) -> Result<bool, MError> {
        Ok(matches!(self.lex.peek()?, Some(t) if t.ty == ty))
    }

    fn peek_word(&mut self, word: &str) -> Result<bool, MError> {
        Ok(
            matches!(self.lex.peek()?, Some(t) if t.ty == TokenType::Text && t.text.eq_ignore_ascii_case(word)),
        )
    }

    /// Skips `EMPTY` when it comes next.
    fn empty(&mut self) -> Result<bool, MError> {
        let empty = self.peek_word("EMPTY")?;
        if empty {
            self.lex.next()?;
        }
        Ok(empty)
    }

    /// `SRID = n ;` before the shape.
    fn srid(&mut self) -> Result<Option<i32>, MError> {
        if !self.peek_word("SRID")? {
            return Ok(None);
        }
        self.lex.next()?;
        self.read_token(TokenType::Equals)?;
        let text = self.read_token(TokenType::Number)?;
        let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(parse_failed("Input string was not in a correct format."));
        }
        let n = text
            .parse::<i32>()
            .map_err(|_| parse_failed("Value was either too large or too small for an Int32."))?;
        self.read_token(TokenType::Semicolon)?;
        Ok(Some(n))
    }

    /// A shape: its tag, then its text.
    fn tagged(&mut self, depth: usize) -> Result<Value, MError> {
        if depth > MAX_DEPTH {
            return Err(MError::limit(LimitKind::Depth, MAX_DEPTH as u64));
        }
        self.it.tick()?;
        let tag = if self.lex.next()? {
            self.lex.current.map(|t| t.text).unwrap_or_default()
        } else {
            ""
        };
        let kind = KINDS
            .iter()
            .copied()
            .chain(self.f.geographic.then_some(FULLGLOBE))
            .find(|k| k.eq_ignore_ascii_case(tag))
            .ok_or_else(|| parse_failed(format_args!("Unknown Tagged Text \"{tag}\".")))?;
        let components = |items: Vec<Value>| {
            record(vec![
                ("Kind", Value::text(kind)),
                ("Components", Value::list(items)),
            ])
        };
        match kind {
            "POINT" => {
                let p = self.point_text()?;
                self.point_value(p)
            }
            "LINESTRING" => {
                let points = self.line_text()?;
                self.line_value(points)
            }
            "POLYGON" => {
                let rings = self.polygon_text()?;
                self.polygon_value(rings)
            }
            "MULTIPOINT" => {
                let items = self.multi(|r| {
                    let p = r.point_text()?;
                    r.point_value(p)
                })?;
                components(items)
            }
            "MULTILINESTRING" => {
                let items = self.multi(|r| {
                    let points = r.line_text()?;
                    r.line_value(points)
                })?;
                components(items)
            }
            "MULTIPOLYGON" => {
                let items = self.multi(|r| {
                    let rings = r.polygon_text()?;
                    r.polygon_value(rings)
                })?;
                components(items)
            }
            "GEOMETRYCOLLECTION" => {
                let items = self.multi(|r| r.tagged(depth + 1))?;
                components(items)
            }
            _ => record(vec![("Kind", Value::text(kind))]),
        }
    }

    /// `EMPTY` or `( item, item, … )`.
    fn multi(
        &mut self,
        item: impl FnMut(&mut Self) -> Result<Value, MError>,
    ) -> Result<Vec<Value>, MError> {
        if self.empty()? {
            return Ok(Vec::new());
        }
        self.list(item)
    }

    /// `( item, item, … )`.
    fn list<T>(
        &mut self,
        mut item: impl FnMut(&mut Self) -> Result<T, MError>,
    ) -> Result<Vec<T>, MError> {
        self.read_token(TokenType::LeftParen)?;
        let mut out = Vec::new();
        loop {
            self.it.tick()?;
            out.push(item(self)?);
            self.it.check_rows(out.len())?;
            if self.peek_is(TokenType::Comma)? {
                self.lex.next()?;
            } else {
                self.read_token(TokenType::RightParen)?;
                return Ok(out);
            }
        }
    }

    /// `EMPTY` (a point with `NaN` coordinates) or `( point )`.
    fn point_text(&mut self) -> Result<Point, MError> {
        if self.empty()? {
            return Ok(Point {
                x: f64::NAN,
                y: f64::NAN,
                z: None,
                m: None,
            });
        }
        self.read_token(TokenType::LeftParen)?;
        let p = self.point()?;
        self.read_token(TokenType::RightParen)?;
        Ok(p)
    }

    /// `EMPTY` or `( point, point, … )` with at least two points.
    fn line_text(&mut self) -> Result<Vec<Point>, MError> {
        if self.empty()? {
            return Ok(Vec::new());
        }
        let points = self.list(Self::point)?;
        if points.len() < 2 {
            return Err(parse_failed(
                "Invalid spatial data: the spatial type \"LineString\" must contain at least two points.",
            ));
        }
        Ok(points)
    }

    /// `EMPTY` or `( ring, ring, … )`, a ring `EMPTY` (left out) or `( point, … )` of at least
    /// four points that ends where it starts.
    fn polygon_text(&mut self) -> Result<Vec<Vec<Point>>, MError> {
        if self.empty()? {
            return Ok(Vec::new());
        }
        let rings = self.list(|r| {
            if r.empty()? {
                return Ok(None);
            }
            let points = r.list(Self::point)?;
            let closed = match (points.first(), points.last()) {
                (Some(a), Some(b)) => a.x == b.x && a.y == b.y,
                _ => false,
            };
            if points.len() < 4 || !closed {
                return Err(parse_failed(
                    "Invalid spatial data: A polygon ring must contain at least four points, and the last point must be equal to the first point.",
                ));
            }
            Ok(Some(points))
        })?;
        Ok(rings.into_iter().flatten().collect())
    }

    /// `x y [z | NULL [m]]`.
    fn point(&mut self) -> Result<Point, MError> {
        let x = self.double()?;
        let y = self.double()?;
        let mut p = Point {
            x,
            y,
            z: None,
            m: None,
        };
        if let Some(z) = self.optional_coordinate()? {
            p.z = z;
            if let Some(m) = self.optional_coordinate()? {
                p.m = m;
            }
        }
        if self.f.geographic && y.abs() > 90.0 {
            return Err(parse_failed(format_args!(
                "Invalid latitude coordinate {}. A latitude coordinate must be a value between -90.0 and +90.0 degrees.",
                g15(y)
            )));
        }
        Ok(p)
    }

    /// A number (`Some(Some)`), `NULL` (`Some(None)`) or neither.
    fn optional_coordinate(&mut self) -> Result<Option<Option<f64>>, MError> {
        if self.peek_is(TokenType::Number)? {
            return Ok(Some(Some(self.double()?)));
        }
        if self.peek_word("NULL")? {
            self.lex.next()?;
            return Ok(Some(None));
        }
        Ok(None)
    }

    /// A number, with its fraction after a period.
    fn double(&mut self) -> Result<f64, MError> {
        let mut text = self.read_token(TokenType::Number)?.to_string();
        if self.peek_is(TokenType::Period)? {
            self.lex.next()?;
            let fraction = self.read_token(TokenType::Number)?;
            text.push('.');
            text.push_str(fraction);
        }
        match text.parse::<f64>() {
            Ok(n) if n.is_finite() => Ok(n),
            Ok(_) => Err(parse_failed(
                "Value was either too large or too small for a Double.",
            )),
            Err(_) => Err(parse_failed("Input string was not in a correct format.")),
        }
    }

    fn point_value(&self, p: Point) -> Result<Value, MError> {
        let mut fields = vec![
            ("Kind", Value::text("POINT")),
            (self.f.x, Value::Number(p.x)),
            (self.f.y, Value::Number(p.y)),
        ];
        if let Some(z) = p.z {
            fields.push(("Z", Value::Number(z)));
        }
        if let Some(m) = p.m {
            fields.push(("M", Value::Number(m)));
        }
        record(fields)
    }

    fn line_value(&self, points: Vec<Point>) -> Result<Value, MError> {
        let points = points
            .into_iter()
            .map(|p| self.point_value(p))
            .collect::<Result<Vec<_>, _>>()?;
        record(vec![
            ("Kind", Value::text("LINESTRING")),
            ("Points", Value::list(points)),
        ])
    }

    fn polygon_value(&self, rings: Vec<Vec<Point>>) -> Result<Value, MError> {
        let rings = rings
            .into_iter()
            .map(|ring| self.line_value(ring))
            .collect::<Result<Vec<_>, _>>()?;
        record(vec![
            ("Kind", Value::text("POLYGON")),
            ("Rings", Value::list(rings)),
        ])
    }
}

// ---------------------------------------------------------------------------------------------
// Writing Well-Known Text
// ---------------------------------------------------------------------------------------------

fn geography_to_text(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    write(it, args, GEOGRAPHY)
}

fn geometry_to_text(it: &Interp, args: &[Value]) -> Result<Value, MError> {
    write(it, args, GEOMETRY)
}

/// Desktop's error for a record that is not a spatial value of the flavour.
fn not_spatial() -> MError {
    MError::data_format(
        "The given record does not appear to conform to what is expected for spatial values. Verify that the record and all nested records have Kind fields, that points have either Longitude and Latitude or X and Y coordinates, and that collection values have a Components field with valid records.",
    )
}

/// `Geography.ToWellKnownText(input, omitSRID)`: the record as Well-Known Text, prefixed by
/// `SRID=n;` when it has an `SRID` field and `omitSRID` is not true.
fn write(it: &Interp, args: &[Value], f: Flavour) -> Result<Value, MError> {
    let r = match arg(args, 0) {
        Value::Null => return Ok(Value::Null),
        Value::Record(r) => r.clone(),
        other => return Err(convert_error(other, "Record")),
    };
    let omit = match arg(args, 1) {
        Value::Null => false,
        Value::Logical(b) => *b,
        other => return Err(convert_error(other, "Logical")),
    };
    let mut w = Writer {
        it,
        f,
        out: String::new(),
    };
    if !omit && let Some(srid) = w.number(&r, "SRID")? {
        w.push("SRID=")?;
        w.push(&g15(srid))?;
        w.push(";")?;
    }
    w.tagged(&r, 0)?;
    Ok(Value::text(w.out))
}

struct Writer<'a> {
    it: &'a Interp,
    f: Flavour,
    out: String,
}

impl Writer<'_> {
    /// A field's value; a missing or null field is `None`.
    fn field(&self, r: &RecordValue, name: &str) -> Result<Option<Value>, MError> {
        match r.get(name) {
            Some(slot) => {
                let v = slot.force(self.it)?.into_plain();
                Ok(if v.is_null() { None } else { Some(v) })
            }
            None => Ok(None),
        }
    }

    fn number(&self, r: &RecordValue, name: &str) -> Result<Option<f64>, MError> {
        match self.field(r, name)? {
            None => Ok(None),
            Some(Value::Number(n)) => Ok(Some(n)),
            Some(_) => Err(not_spatial()),
        }
    }

    /// The records of a list field: a missing field and a value that is not a list are errors.
    fn list(&self, r: &RecordValue, name: &str) -> Result<Vec<RecordValue>, MError> {
        let Some(slot) = r.get(name) else {
            return Err(MError::expression(format!(
                "The field '{name}' of the record wasn't found."
            )));
        };
        let l = match slot.force(self.it)?.into_plain() {
            Value::List(l) => l,
            other => return Err(convert_error(&other, "List")),
        };
        let mut out = Vec::with_capacity(l.len());
        for item in l.items() {
            self.it.tick()?;
            match item.force(self.it)?.into_plain() {
                Value::Record(r) => out.push(r),
                _ => return Err(not_spatial()),
            }
        }
        Ok(out)
    }

    /// The records of a list field that must all be points.
    fn points(&self, r: &RecordValue, name: &str) -> Result<Vec<RecordValue>, MError> {
        let points = self.list(r, name)?;
        for p in &points {
            if self.kind(p)? != "POINT" {
                return Err(not_spatial());
            }
        }
        Ok(points)
    }

    fn kind(&self, r: &RecordValue) -> Result<&'static str, MError> {
        let Some(Value::Text(t)) = self.field(r, "Kind")? else {
            return Err(not_spatial());
        };
        KINDS
            .iter()
            .copied()
            .chain(self.f.geographic.then_some(FULLGLOBE))
            .find(|k| k.eq_ignore_ascii_case(&t))
            .ok_or_else(|| {
                MError::data_format(format!(
                    "Token '{t}' is not a valid spatial kind. Valid kinds are: POINT, LINESTRING, POLYGON, MULTIPOINT, MULTILINESTRING, MULTIPOLYGON, GEOMETRYCOLLECTION, and for geographic data only, FULLGLOBE."
                ))
            })
    }

    fn push(&mut self, s: &str) -> Result<(), MError> {
        self.out.push_str(s);
        self.it.check_bytes(self.out.len())
    }

    /// The point's two coordinates; both `NaN` is the empty point.
    fn xy(&self, r: &RecordValue) -> Result<(f64, f64), MError> {
        match (self.number(r, self.f.x)?, self.number(r, self.f.y)?) {
            (Some(x), Some(y)) => Ok((x, y)),
            _ => Err(not_spatial()),
        }
    }

    fn is_empty_point(&self, r: &RecordValue) -> Result<bool, MError> {
        let (x, y) = self.xy(r)?;
        Ok(x.is_nan() && y.is_nan())
    }

    /// A shape with its tag: `KIND(…)` or `KIND EMPTY`.
    fn tagged(&mut self, r: &RecordValue, depth: usize) -> Result<(), MError> {
        if depth > MAX_DEPTH {
            return Err(MError::limit(LimitKind::Depth, MAX_DEPTH as u64));
        }
        self.it.tick()?;
        let kind = self.kind(r)?;
        self.push(kind)?;
        let empty = match kind {
            "POINT" => self.is_empty_point(r)?,
            "LINESTRING" => self.list(r, "Points")?.is_empty(),
            "POLYGON" => self.list(r, "Rings")?.is_empty(),
            FULLGLOBE => return Ok(()),
            _ => self.list(r, "Components")?.is_empty(),
        };
        if empty {
            return self.push(" EMPTY");
        }
        match kind {
            "POINT" => self.point(r),
            "LINESTRING" => self.line(r),
            "POLYGON" => self.polygon(r),
            "MULTIPOINT" => self.members(r, |w, p| {
                if w.kind(p)? != "POINT" {
                    return Err(not_spatial());
                }
                w.point(p)
            }),
            "MULTILINESTRING" => self.members(r, Self::line),
            "MULTIPOLYGON" => self.members(r, Self::polygon),
            _ => self.members(r, |w, s| w.tagged(s, depth + 1)),
        }
    }

    /// `(a, b, …)` of the record's `Components`.
    fn members(
        &mut self,
        r: &RecordValue,
        mut member: impl FnMut(&mut Self, &RecordValue) -> Result<(), MError>,
    ) -> Result<(), MError> {
        let parts = self.list(r, "Components")?;
        self.push("(")?;
        for (i, p) in parts.iter().enumerate() {
            if i > 0 {
                self.push(", ")?;
            }
            member(self, p)?;
        }
        self.push(")")
    }

    /// `(x y [z] [m])`.
    fn point(&mut self, r: &RecordValue) -> Result<(), MError> {
        self.push("(")?;
        self.coordinates(r)?;
        self.push(")")
    }

    /// `(x y, x y, …)` of the record's `Points`; `()` when it has none.
    fn line(&mut self, r: &RecordValue) -> Result<(), MError> {
        let points = self.points(r, "Points")?;
        self.push("(")?;
        for (i, p) in points.iter().enumerate() {
            if i > 0 {
                self.push(", ")?;
            }
            self.coordinates(p)?;
        }
        self.push(")")
    }

    /// `((x y, …), (x y, …))` of the record's `Rings`; `()` when it has none.
    fn polygon(&mut self, r: &RecordValue) -> Result<(), MError> {
        let rings = self.list(r, "Rings")?;
        self.push("(")?;
        for (i, ring) in rings.iter().enumerate() {
            if i > 0 {
                self.push(", ")?;
            }
            self.line(ring)?;
        }
        self.push(")")
    }

    /// `x y`, then `z`, then `m` (after `null` when there is no `z`).
    fn coordinates(&mut self, r: &RecordValue) -> Result<(), MError> {
        self.it.tick()?;
        let (x, y) = self.xy(r)?;
        let z = self.number(r, "Z")?;
        let m = self.number(r, "M")?;
        self.push(&g15(x))?;
        self.push(" ")?;
        self.push(&g15(y))?;
        if let Some(z) = z {
            self.push(" ")?;
            self.push(&g15(z))?;
        }
        if let Some(m) = m {
            self.push(if z.is_some() { " " } else { " null " })?;
            self.push(&g15(m))?;
        }
        Ok(())
    }
}
