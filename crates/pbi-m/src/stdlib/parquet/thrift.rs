//! Bounded Apache Thrift Compact Protocol reader for Parquet metadata pre-validation.
//!
//! Operates strictly over an in-memory byte slice without allocating containers from
//! untrusted counts: every varint, nested structure, list/map element count, and binary
//! payload is bounds-checked against remaining slice length before advancing.

use std::fmt;

/// Maximum struct/collection nesting allowed when scanning untrusted Thrift headers.
pub const MAX_THRIFT_DEPTH: usize = 32;
/// Maximum elements accepted in any single Thrift list, set, or map.
pub const MAX_CONTAINER_LEN: usize = 100_000;
/// Maximum byte length accepted for a single Thrift string or binary field.
pub const MAX_BINARY_FIELD: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThriftError {
    UnexpectedEof,
    VarintOverflow,
    DepthExceeded,
    InvalidType(u8),
    NegativeLength,
    LengthExceeded(usize),
    InvalidUtf8,
}

impl fmt::Display for ThriftError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedEof => f.write_str("unexpected end of Thrift buffer"),
            Self::VarintOverflow => f.write_str("Thrift varint overflow"),
            Self::DepthExceeded => f.write_str("Thrift nesting exceeds limit"),
            Self::InvalidType(t) => write!(f, "invalid Thrift compact type id {t}"),
            Self::NegativeLength => f.write_str("negative Thrift length or size"),
            Self::LengthExceeded(n) => write!(f, "Thrift field or container too large ({n})"),
            Self::InvalidUtf8 => f.write_str("invalid UTF-8 in Thrift string field"),
        }
    }
}

impl std::error::Error for ThriftError {}

/// Apache Thrift Compact Protocol field type identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FieldType {
    Stop = 0,
    BoolTrue = 1,
    BoolFalse = 2,
    Byte = 3,
    I16 = 4,
    I32 = 5,
    I64 = 6,
    Double = 7,
    Binary = 8,
    List = 9,
    Set = 10,
    Map = 11,
    Struct = 12,
}

impl FieldType {
    pub fn from_u8(id: u8) -> Result<Self, ThriftError> {
        match id {
            0 => Ok(Self::Stop),
            1 => Ok(Self::BoolTrue),
            2 => Ok(Self::BoolFalse),
            3 => Ok(Self::Byte),
            4 => Ok(Self::I16),
            5 => Ok(Self::I32),
            6 => Ok(Self::I64),
            7 => Ok(Self::Double),
            8 => Ok(Self::Binary),
            9 => Ok(Self::List),
            10 => Ok(Self::Set),
            11 => Ok(Self::Map),
            12 => Ok(Self::Struct),
            other => Err(ThriftError::InvalidType(other)),
        }
    }
}

/// Cursor over a Thrift Compact Protocol message.
#[derive(Debug)]
pub struct CompactReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> CompactReader<'a> {
    #[must_use]
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    #[must_use]
    pub fn position(&self) -> usize {
        self.pos
    }

    #[must_use]
    pub fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    pub fn read_u8(&mut self) -> Result<u8, ThriftError> {
        let b = *self.buf.get(self.pos).ok_or(ThriftError::UnexpectedEof)?;
        self.pos += 1;
        Ok(b)
    }

    pub fn skip_exact(&mut self, n: usize) -> Result<&'a [u8], ThriftError> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or(ThriftError::LengthExceeded(n))?;
        let slice = self
            .buf
            .get(self.pos..end)
            .ok_or(ThriftError::UnexpectedEof)?;
        self.pos = end;
        Ok(slice)
    }

    pub fn read_varint(&mut self) -> Result<u64, ThriftError> {
        let mut out = 0u64;
        let mut shift = 0u32;
        for _ in 0..10 {
            let b = self.read_u8()?;
            let low = u64::from(b & 0x7f);
            if shift == 63 && low > 1 {
                return Err(ThriftError::VarintOverflow);
            }
            out |= low << shift;
            if (b & 0x80) == 0 {
                return Ok(out);
            }
            shift += 7;
        }
        Err(ThriftError::VarintOverflow)
    }

    pub fn read_zigzag32(&mut self) -> Result<i32, ThriftError> {
        let raw = self.read_varint()?;
        let v = u32::try_from(raw).map_err(|_| ThriftError::VarintOverflow)?;
        Ok(((v >> 1) as i32) ^ (-((v & 1) as i32)))
    }

    pub fn read_zigzag64(&mut self) -> Result<i64, ThriftError> {
        let v = self.read_varint()?;
        Ok(((v >> 1) as i64) ^ (-((v & 1) as i64)))
    }

    pub fn read_zigzag16(&mut self) -> Result<i16, ThriftError> {
        let v = self.read_zigzag32()?;
        i16::try_from(v).map_err(|_| ThriftError::VarintOverflow)
    }

    pub fn read_bytes(&mut self) -> Result<&'a [u8], ThriftError> {
        let len_i32 = self.read_varint()?;
        let len = usize::try_from(len_i32).map_err(|_| ThriftError::LengthExceeded(usize::MAX))?;
        if len > MAX_BINARY_FIELD || len > self.remaining() {
            return Err(ThriftError::LengthExceeded(len));
        }
        self.skip_exact(len)
    }

    pub fn read_str(&mut self) -> Result<&'a str, ThriftError> {
        let bytes = self.read_bytes()?;
        std::str::from_utf8(bytes).map_err(|_| ThriftError::InvalidUtf8)
    }

    /// Reads a struct field header, returning `None` at STOP (`0x00`).
    pub fn read_field_header(
        &mut self,
        last_field_id: &mut i16,
    ) -> Result<Option<(i16, FieldType)>, ThriftError> {
        let header = self.read_u8()?;
        if header == 0 {
            return Ok(None);
        }
        let type_id = FieldType::from_u8(header & 0x0f)?;
        if type_id == FieldType::Stop {
            return Err(ThriftError::InvalidType(0));
        }
        let delta = i16::from(header >> 4);
        let field_id = if delta == 0 {
            self.read_zigzag16()?
        } else {
            last_field_id
                .checked_add(delta)
                .ok_or(ThriftError::VarintOverflow)?
        };
        *last_field_id = field_id;
        Ok(Some((field_id, type_id)))
    }

    /// Reads a LIST or SET collection header `(elem_type, count)`, validating that `count`
    /// cannot exceed remaining bytes or `MAX_CONTAINER_LEN`.
    pub fn read_list_header(&mut self) -> Result<(FieldType, usize), ThriftError> {
        let header = self.read_u8()?;
        let elem_type = FieldType::from_u8(header & 0x0f)?;
        if elem_type == FieldType::Stop {
            return Err(ThriftError::InvalidType(0));
        }
        let short_len = header >> 4;
        let len = if short_len == 0x0f {
            let raw = self.read_varint()?;
            usize::try_from(raw).map_err(|_| ThriftError::LengthExceeded(usize::MAX))?
        } else {
            usize::from(short_len)
        };
        if len > MAX_CONTAINER_LEN || len > self.remaining() {
            return Err(ThriftError::LengthExceeded(len));
        }
        Ok((elem_type, len))
    }

    /// Reads a MAP header `(key_type, val_type, count)` (`count == 0` reads no type byte).
    pub fn read_map_header(
        &mut self,
    ) -> Result<Option<(FieldType, FieldType, usize)>, ThriftError> {
        let raw = self.read_varint()?;
        let len = usize::try_from(raw).map_err(|_| ThriftError::LengthExceeded(usize::MAX))?;
        if len == 0 {
            return Ok(None);
        }
        if len > MAX_CONTAINER_LEN || len > self.remaining() {
            return Err(ThriftError::LengthExceeded(len));
        }
        let types = self.read_u8()?;
        let key_type = FieldType::from_u8(types >> 4)?;
        let val_type = FieldType::from_u8(types & 0x0f)?;
        if key_type == FieldType::Stop || val_type == FieldType::Stop {
            return Err(ThriftError::InvalidType(0));
        }
        Ok(Some((key_type, val_type, len)))
    }

    pub fn skip_struct(&mut self, depth: usize) -> Result<(), ThriftError> {
        if depth >= MAX_THRIFT_DEPTH {
            return Err(ThriftError::DepthExceeded);
        }
        let mut last_id = 0i16;
        while let Some((_, ty)) = self.read_field_header(&mut last_id)? {
            self.skip_field(ty, depth + 1)?;
        }
        Ok(())
    }

    /// Skips a struct field of `ty` (`BoolTrue`/`BoolFalse` consume zero payload bytes).
    pub fn skip_field(&mut self, ty: FieldType, depth: usize) -> Result<(), ThriftError> {
        if depth > MAX_THRIFT_DEPTH {
            return Err(ThriftError::DepthExceeded);
        }
        match ty {
            FieldType::BoolTrue | FieldType::BoolFalse => Ok(()),
            FieldType::Byte => {
                self.read_u8()?;
                Ok(())
            }
            FieldType::I16 | FieldType::I32 | FieldType::I64 => {
                self.read_varint()?;
                Ok(())
            }
            FieldType::Double => {
                self.skip_exact(8)?;
                Ok(())
            }
            FieldType::Binary => {
                self.read_bytes()?;
                Ok(())
            }
            FieldType::List | FieldType::Set => {
                let (elem, len) = self.read_list_header()?;
                for _ in 0..len {
                    self.skip_collection_elem(elem, depth + 1)?;
                }
                Ok(())
            }
            FieldType::Map => {
                if let Some((k, v, len)) = self.read_map_header()? {
                    for _ in 0..len {
                        self.skip_collection_elem(k, depth + 1)?;
                        self.skip_collection_elem(v, depth + 1)?;
                    }
                }
                Ok(())
            }
            FieldType::Struct => self.skip_struct(depth),
            FieldType::Stop => Err(ThriftError::InvalidType(0)),
        }
    }

    /// Skips a collection element (`Bool` occupies 1 byte inside LIST/SET/MAP per Compact spec).
    fn skip_collection_elem(&mut self, ty: FieldType, depth: usize) -> Result<(), ThriftError> {
        if depth > MAX_THRIFT_DEPTH {
            return Err(ThriftError::DepthExceeded);
        }
        match ty {
            FieldType::BoolTrue | FieldType::BoolFalse => {
                self.read_u8()?;
                Ok(())
            }
            other => self.skip_field(other, depth),
        }
    }
}
