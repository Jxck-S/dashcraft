//! Distinct heap-buffer accounting and platform memory cap defaults.

use std::collections::HashSet;
use std::sync::Arc;

use arrow::array::{Array, ArrayData};
use arrow::buffer::Buffer;
use arrow::record_batch::RecordBatch;

use crate::storage::{Detached, EncodedColumn, Storage, TableData};

/// Default memory cap for engine storage and retained undo history: half of
/// host RAM on Linux (from `/proc/meminfo` `MemTotal`). Where host RAM is
/// unknown (other platforms, unreadable `/proc/meminfo`) there is no cap
/// (`usize::MAX`), so loads are never refused against a guessed budget.
#[must_use]
pub fn default_memory_cap() -> usize {
    #[cfg(target_os = "linux")]
    let meminfo = std::fs::read_to_string("/proc/meminfo").ok();
    #[cfg(not(target_os = "linux"))]
    let meminfo: Option<String> = None;
    cap_from_meminfo(meminfo.as_deref())
}

fn cap_from_meminfo(meminfo: Option<&str>) -> usize {
    meminfo
        .and_then(parse_meminfo_half_bytes)
        .unwrap_or(usize::MAX)
}

fn parse_meminfo_half_bytes(contents: &str) -> Option<usize> {
    for line in contents.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            let kb: usize = rest.split_whitespace().next()?.parse().ok()?;
            let total = kb.checked_mul(1024)?;
            let half = total / 2;
            return (half > 0).then_some(half);
        }
    }
    None
}

/// Accumulates distinct Arrow buffers, column dictionaries, and shared strings
/// so shared tables, detached undo snapshots, and renames are counted once.
#[derive(Debug, Default)]
pub struct HeldBuffers {
    buffers: HashSet<usize>,
    encoded: HashSet<usize>,
    strings: HashSet<usize>,
    total: usize,
}

impl HeldBuffers {
    /// Creates an empty byte accumulator.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Total distinct heap bytes recorded so far.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.total
    }

    /// Records `buf` if its backing pointer has not been counted yet.
    pub fn add_buffer(&mut self, buf: &Buffer) {
        let len = buf.len();
        if len > 0 && self.buffers.insert(buf.as_ptr() as usize) {
            self.total = self.total.saturating_add(len);
        }
    }

    /// Recursively records every distinct buffer in `data`, including null
    /// bitmaps and nested child arrays.
    pub fn add_array_data(&mut self, data: &ArrayData) {
        for buf in data.buffers() {
            self.add_buffer(buf);
        }
        if let Some(nulls) = data.nulls() {
            self.add_buffer(nulls.buffer());
        }
        for child in data.child_data() {
            self.add_array_data(child);
        }
    }

    /// Records every column array held by `batch`.
    pub fn add_record_batch(&mut self, batch: &RecordBatch) {
        for col in batch.columns() {
            self.add_array_data(&col.to_data());
        }
    }

    /// Records `s` if its heap allocation has not been counted yet.
    pub fn add_arc_str(&mut self, s: &Arc<str>) {
        if !s.is_empty() && self.strings.insert(Arc::as_ptr(s).cast::<u8>() as usize) {
            self.total = self.total.saturating_add(s.len());
        }
    }

    pub(crate) fn add_encoded(&mut self, enc: &Arc<EncodedColumn>) {
        if self.encoded.insert(Arc::as_ptr(enc) as usize) {
            let bytes = enc.heap_bytes(self);
            self.total = self.total.saturating_add(bytes);
        }
    }

    /// Records distinct buffers and dictionaries held by `table`.
    pub fn add_table(&mut self, table: &TableData) {
        table.add_to_held(self);
    }

    /// Records distinct buffers and dictionaries held by `storage`.
    pub fn add_storage(&mut self, storage: &Storage) {
        storage.add_to_held(self);
    }

    /// Records distinct buffers and dictionaries held by `detached`.
    pub fn add_detached(&mut self, detached: &Detached) {
        detached.add_to_held(self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meminfo_parser_computes_half_ram_and_handles_missing_fields() {
        let sample = "MemTotal:       16384000 kB\nMemFree:         4096000 kB\n";
        assert_eq!(
            parse_meminfo_half_bytes(sample),
            Some(16_384_000 * 1024 / 2)
        );
        assert_eq!(parse_meminfo_half_bytes("MemFree: 1000 kB\n"), None);
        assert_eq!(parse_meminfo_half_bytes("MemTotal: bogus kB\n"), None);
        assert_eq!(parse_meminfo_half_bytes("MemTotal: 0 kB\n"), None);
    }

    #[test]
    fn unknown_host_ram_means_no_cap() {
        assert_eq!(cap_from_meminfo(None), usize::MAX);
        assert_eq!(cap_from_meminfo(Some("MemFree: 1000 kB\n")), usize::MAX);
        assert_eq!(cap_from_meminfo(Some("MemTotal: 2048 kB\n")), 1024 * 1024);
    }
}
