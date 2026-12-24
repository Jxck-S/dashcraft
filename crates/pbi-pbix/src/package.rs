// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! In-memory packages: an ordered list of parts, written as a ZIP with fixed timestamps and read
//! back with caps on entry count, sizes and compression ratio.

use std::io::{Cursor, Read, Write};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter};

use crate::PbixError;

/// One package part: its zip entry name (percent-encoded part path, no leading `/`), its bytes
/// and whether it is stored uncompressed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub name: String,
    pub data: Vec<u8>,
    pub stored: bool,
}

impl Part {
    pub fn new(name: impl Into<String>, data: Vec<u8>, stored: bool) -> Part {
        Part {
            name: name.into(),
            data,
            stored,
        }
    }
}

/// A package: parts in zip order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Package {
    pub parts: Vec<Part>,
}

/// Caps for [`Package::read_bytes_with`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadLimits {
    /// Most entries in the archive.
    pub max_entries: usize,
    /// Largest uncompressed entry.
    pub max_entry_size: u64,
    /// Largest uncompressed total.
    pub max_total_size: u64,
    /// Largest uncompressed / compressed ratio of an entry above 1 MiB.
    pub max_compression_ratio: u64,
}

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

impl Default for ReadLimits {
    fn default() -> Self {
        ReadLimits {
            max_entries: 100_000,
            max_entry_size: 2 * GIB,
            max_total_size: 8 * GIB,
            max_compression_ratio: 1000,
        }
    }
}

impl ReadLimits {
    /// Small caps for untrusted input in tests and fuzzing.
    pub fn strict() -> Self {
        ReadLimits {
            max_entries: 1_000,
            max_entry_size: 16 * MIB,
            max_total_size: 64 * MIB,
            max_compression_ratio: 100,
        }
    }
}

impl Package {
    /// The part named `name` (exact match first, then ignoring ASCII case as OPC does).
    pub fn get(&self, name: &str) -> Option<&Part> {
        self.parts.iter().find(|p| p.name == name).or_else(|| {
            self.parts
                .iter()
                .find(|p| p.name.eq_ignore_ascii_case(name))
        })
    }

    /// Replaces the part named `name` (exact match), or appends it.
    pub fn put(&mut self, name: &str, data: Vec<u8>, stored: bool) {
        if let Some(p) = self.parts.iter_mut().find(|p| p.name == name) {
            p.data = data;
            p.stored = stored;
        } else {
            self.parts.push(Part::new(name, data, stored));
        }
    }

    /// The package as ZIP bytes: parts in order, Deflate unless stored, every timestamp
    /// 1980-01-01 00:00:00, so the same parts always give the same bytes.
    ///
    /// # Errors
    /// [`PbixError::Archive`] when the ZIP writer refuses a part (e.g. a duplicate name).
    pub fn to_bytes(&self) -> Result<Vec<u8>, PbixError> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for p in &self.parts {
            let method = if p.stored {
                CompressionMethod::Stored
            } else {
                CompressionMethod::Deflated
            };
            let large = u64::try_from(p.data.len()).map_or(true, |n| n >= u64::from(u32::MAX));
            let options = SimpleFileOptions::default()
                .compression_method(method)
                .last_modified_time(DateTime::default())
                .large_file(large);
            zip.start_file(p.name.as_str(), options)
                .map_err(|e| PbixError::Archive(format!("`{}`: {e}", p.name)))?;
            zip.write_all(&p.data)
                .map_err(|e| PbixError::Archive(format!("`{}`: {e}", p.name)))?;
        }
        let cursor = zip
            .finish()
            .map_err(|e| PbixError::Archive(e.to_string()))?;
        Ok(cursor.into_inner())
    }

    /// Reads a package with the default [`ReadLimits`].
    ///
    /// # Errors
    /// As [`Package::read_bytes_with`].
    pub fn read_bytes(bytes: &[u8]) -> Result<Package, PbixError> {
        Package::read_bytes_with(bytes, &ReadLimits::default())
    }

    /// Reads every file entry of a ZIP (directories are skipped; names are kept as stored, so
    /// [`crate::check_package`] can judge them).
    ///
    /// # Errors
    /// [`PbixError::Archive`] for a broken archive, a name with NUL or invalid UTF-8, or an entry
    /// over a limit.
    pub fn read_bytes_with(bytes: &[u8], limits: &ReadLimits) -> Result<Package, PbixError> {
        let archive_err = |e: zip::result::ZipError| PbixError::Archive(e.to_string());
        let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(archive_err)?;
        if archive.len() > limits.max_entries {
            return Err(PbixError::Archive(format!(
                "{} entries (max {})",
                archive.len(),
                limits.max_entries
            )));
        }
        let mut parts = Vec::with_capacity(archive.len());
        let mut total: u64 = 0;
        for i in 0..archive.len() {
            let file = archive.by_index(i).map_err(archive_err)?;
            if file.name_raw().contains(&0) {
                return Err(PbixError::Archive("entry name with NUL".into()));
            }
            let name = file
                .name()
                .map_err(|_| PbixError::Archive("entry name is not UTF-8".into()))?
                .into_owned();
            if name.ends_with('/') || file.is_dir() {
                continue;
            }
            let size = file.size();
            if size > limits.max_entry_size {
                return Err(PbixError::Archive(format!(
                    "`{name}` declares {size} bytes (max {})",
                    limits.max_entry_size
                )));
            }
            if size > MIB
                && size
                    > file
                        .compressed_size()
                        .saturating_mul(limits.max_compression_ratio)
            {
                return Err(PbixError::Archive(format!(
                    "`{name}` exceeds the compression ratio limit ({})",
                    limits.max_compression_ratio
                )));
            }
            let stored = file.compression() == CompressionMethod::Stored;
            let capacity = usize::try_from(size.min(16 * MIB)).unwrap_or(0);
            let mut data = Vec::with_capacity(capacity);
            file.take(limits.max_entry_size.saturating_add(1))
                .read_to_end(&mut data)
                .map_err(|e| PbixError::Archive(format!("`{name}`: {e}")))?;
            let len = u64::try_from(data.len()).unwrap_or(u64::MAX);
            if len > limits.max_entry_size {
                return Err(PbixError::Archive(format!(
                    "`{name}` is larger than {} bytes",
                    limits.max_entry_size
                )));
            }
            total = total.saturating_add(len);
            if total > limits.max_total_size {
                return Err(PbixError::Archive(format!(
                    "the package is larger than {} bytes",
                    limits.max_total_size
                )));
            }
            parts.push(Part::new(name, data, stored));
        }
        Ok(Package { parts })
    }
}
