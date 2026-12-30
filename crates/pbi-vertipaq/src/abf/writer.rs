// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
// Source: crates/abf/src/writer.rs, crates/abf/src/text.rs

//! The ABF writer: re-packs a parsed backup with files replaced, removed or added
//! (`FORMAT-NOTES.md` §4.5).
//!
//! The three XML documents (header `BackupLog`, files-section `BackupLog`,
//! `VirtualDirectory`) are not re-serialized from a model: the writer patches the text of
//! the few numeric elements that change (sizes, offsets, counts), cuts out the entries of
//! removed files, inserts entries for added ones and leaves every other byte as it was. An
//! unchanged document is copied verbatim, so re-packing a canonical Power BI backup
//! without changes reproduces it byte for byte.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use roxmltree::{Document, Node, ParsingOptions};
use thiserror::Error;

use super::xml::{self, MAX_XML_NODES};
use super::{
    AbfArchive, AbfError, Backing, CRC_MARKER_LEN, LOG_STORAGE_NAME, METADATA_FILE_NAME, PAGE_SIZE,
    slice,
};
use crate::xpress9::STREAM_STORAGE_SIGNATURE_LEN;

/// Errors of [`AbfWriter`] and [`new_backup`](super::new_backup).
///
/// Messages never include the absolute server paths stored in the backup log.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum AbfWriteError {
    /// The input backup (or the self-check of the output) does not parse.
    #[error(transparent)]
    Abf(#[from] AbfError),
    /// The edit is not supported for this backup (CRC end markers, `ApplyCompression`,
    /// the backup log itself, an invalid path or identifier, ...).
    #[error("unsupported backup edit: {0}")]
    Unsupported(String),
    /// The output cannot be laid out (size overflow, header page overflow) or does not
    /// read back as written.
    #[error("cannot write the backup: {0}")]
    Write(String),
    /// No file of the backup has this path or storage name.
    #[error("file not found in backup: {0:?}")]
    FileNotFound(String),
    /// A file already exists at the path given to [`AbfWriter::add`].
    #[error("a file already exists at {0:?}")]
    PathExists(String),
    /// The path matches several files.
    #[error("the path matches {0} files")]
    AmbiguousPath(usize),
    /// An XML document of the input does not have the shape the writer patches.
    #[error("malformed {part}: {reason}")]
    Malformed {
        /// The document (`backup header`, `virtual directory`, `backup log`).
        part: &'static str,
        /// What is wrong (no content).
        reason: String,
    },
}

const HEADER: &str = "backup header";
const DIRECTORY: &str = "virtual directory";
const LOG: &str = "backup log";

/// Largest XML part the writer decodes (bytes).
const MAX_XML_BYTES: usize = 512 * 1024 * 1024;

/// How an XML part is encoded. A patched document is re-encoded the same way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextEncoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16LeBom,
    Utf16BeBom,
}

/// Detection by BOM, then by the shape of the first code unit (as the reader does).
fn detect_encoding(bytes: &[u8]) -> TextEncoding {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        TextEncoding::Utf16LeBom
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        TextEncoding::Utf16BeBom
    } else if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        TextEncoding::Utf8Bom
    } else if matches!(bytes, [lo, 0, ..] if *lo != 0) {
        TextEncoding::Utf16Le
    } else {
        TextEncoding::Utf8
    }
}

/// Encodes `text` with `enc`, BOM included when `enc` has one.
fn encode(text: &str, enc: TextEncoding) -> Vec<u8> {
    match enc {
        TextEncoding::Utf8 => text.as_bytes().to_vec(),
        TextEncoding::Utf8Bom => [&[0xEF, 0xBB, 0xBF][..], text.as_bytes()].concat(),
        TextEncoding::Utf16Le => text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        TextEncoding::Utf16LeBom => [0xFF, 0xFE]
            .into_iter()
            .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
            .collect(),
        TextEncoding::Utf16BeBom => [0xFE, 0xFF]
            .into_iter()
            .chain(text.encode_utf16().flat_map(u16::to_be_bytes))
            .collect(),
    }
}

/// Decodes UTF-16, ignoring a trailing odd byte and replacing unpaired surrogates.
fn utf16_lossy(bytes: &[u8], big_endian: bool) -> String {
    let units = bytes.as_chunks::<2>().0.iter().map(|&pair| {
        if big_endian {
            u16::from_be_bytes(pair)
        } else {
            u16::from_le_bytes(pair)
        }
    });
    char::decode_utf16(units)
        .map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// Lossy decoding: a document that does not re-encode to its bytes is still copied when
/// unchanged, but never patched (see [`XmlDoc::render`]).
fn decode_lossy(bytes: &[u8], enc: TextEncoding) -> String {
    match enc {
        TextEncoding::Utf16LeBom => utf16_lossy(bytes.get(2..).unwrap_or_default(), false),
        TextEncoding::Utf16BeBom => utf16_lossy(bytes.get(2..).unwrap_or_default(), true),
        TextEncoding::Utf8Bom => {
            String::from_utf8_lossy(bytes.get(3..).unwrap_or_default()).into_owned()
        }
        TextEncoding::Utf16Le => utf16_lossy(bytes, false),
        TextEncoding::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// Length of the prefix of `bytes` before the first UTF-16 NUL code unit (even offsets).
fn utf16_len_before_nul(bytes: &[u8]) -> usize {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .position(|p| *p == [0, 0])
        .map_or(bytes.len() & !1, |units| units * 2)
}

/// A number stored as the text of an element, with the byte range of that text.
#[derive(Debug, Clone)]
struct NumField {
    span: Range<usize>,
    value: u64,
}

/// Replacement text for a byte range of a document.
type Patch = (Range<usize>, String);

/// An XML document of the original stream, kept for patching.
#[derive(Clone)]
struct XmlDoc<'a> {
    original: &'a [u8],
    text: String,
    encoding: TextEncoding,
    /// Re-encoding the decoded text gives back `original`: patching changes nothing else.
    faithful: bool,
}

impl fmt::Debug for XmlDoc<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The text holds absolute server paths: never print it.
        f.debug_struct("XmlDoc")
            .field("bytes", &self.original.len())
            .field("encoding", &self.encoding)
            .field("faithful", &self.faithful)
            .finish_non_exhaustive()
    }
}

/// A parsed [`XmlDoc`]: `src` is the slice of `XmlDoc::text` that was parsed, starting at
/// byte `base` of the text.
struct Tree<'t> {
    doc: Document<'t>,
    src: &'t str,
    base: usize,
    part: &'static str,
}

impl<'a> XmlDoc<'a> {
    fn new(original: &'a [u8], part: &'static str) -> Result<Self, AbfWriteError> {
        if original.len() > MAX_XML_BYTES {
            return Err(malformed(
                part,
                &format!("{} bytes exceeds the XML size limit", original.len()),
            ));
        }
        let encoding = detect_encoding(original);
        let text = decode_lossy(original, encoding);
        let faithful = encode(&text, encoding) == original;
        Ok(Self {
            original,
            text,
            encoding,
            faithful,
        })
    }

    /// Parses the document (no DTD, bounded node count). Trailing NUL padding and a
    /// leading U+FEFF are skipped, as the reader does; ranges stay relative to `text`.
    fn tree(&self, part: &'static str) -> Result<Tree<'_>, AbfWriteError> {
        let body = self.text.trim_end_matches('\0');
        let trimmed = body.trim_start_matches('\u{feff}');
        let base = body.len() - trimmed.len();
        let options = ParsingOptions {
            allow_dtd: false,
            nodes_limit: MAX_XML_NODES,
            ..ParsingOptions::default()
        };
        let doc = Document::parse_with_options(trimmed, options)
            .map_err(|err| malformed(part, &err.to_string()))?;
        Ok(Tree {
            doc,
            src: trimmed,
            base,
            part,
        })
    }

    /// The document with `patches` applied: the original bytes when there are none.
    fn render(
        &self,
        mut patches: Vec<Patch>,
        part: &'static str,
    ) -> Result<Cow<'a, [u8]>, AbfWriteError> {
        if patches.is_empty() {
            return Ok(Cow::Borrowed(self.original));
        }
        if !self.faithful {
            return Err(AbfWriteError::Unsupported(format!(
                "the {part} does not re-encode byte for byte, so it cannot be patched"
            )));
        }
        // Insertions (empty ranges) go before a replacement starting at the same place.
        patches.sort_by_key(|(r, _)| (r.start, r.end));
        let bad =
            || AbfWriteError::Write(format!("overlapping or out-of-range patches in the {part}"));
        let extra: usize = patches.iter().map(|(_, v)| v.len()).sum();
        let mut out = String::with_capacity(self.text.len().saturating_add(extra));
        let mut pos = 0usize;
        for (range, value) in &patches {
            if range.start < pos {
                return Err(bad());
            }
            out.push_str(self.text.get(pos..range.start).ok_or_else(bad)?);
            out.push_str(value);
            pos = range.end;
        }
        out.push_str(self.text.get(pos..).ok_or_else(bad)?);
        Ok(Cow::Owned(encode(&out, self.encoding)))
    }
}

impl<'t> Tree<'t> {
    fn root(&self, name: &'static str) -> Result<Node<'_, 't>, AbfWriteError> {
        let root = self.doc.root_element();
        if root.tag_name().name() == name {
            Ok(root)
        } else {
            Err(malformed(
                self.part,
                &format!("expected root element <{name}>"),
            ))
        }
    }

    /// Byte range of a node in `XmlDoc::text`.
    fn span(&self, node: Node<'_, 't>) -> Range<usize> {
        let r = node.range();
        self.base.saturating_add(r.start)..self.base.saturating_add(r.end)
    }

    /// Where the content of an element ends (the start of its end tag); `None` for an
    /// empty-element tag (`<a/>`).
    fn content_end(&self, node: Node<'_, 't>) -> Option<usize> {
        let r = node.range();
        let s = self.src.get(r.clone())?;
        if s.ends_with("/>") {
            return None;
        }
        Some(
            self.base
                .saturating_add(r.start)
                .saturating_add(s.rfind("</")?),
        )
    }

    /// Reads a numeric child element and the range of its content. `None` when absent.
    fn num_child(
        &self,
        e: Node<'_, 't>,
        name: &'static str,
    ) -> Result<Option<NumField>, AbfWriteError> {
        let Some(child) = xml::child(e, name) else {
            return Ok(None);
        };
        let bad = |reason: &str| malformed(self.part, &format!("{name} {reason}"));
        let (Some(first), Some(last)) = (child.first_child(), child.last_child()) else {
            return Err(bad("has no text"));
        };
        let start = self.span(first).start;
        let end = self.span(last).end;
        let value = xml::child_text(e, name)
            .unwrap_or_default()
            .parse()
            .map_err(|_| bad("is not a number"))?;
        Ok(Some(NumField {
            span: start..end,
            value,
        }))
    }

    fn required_num(&self, e: Node<'_, 't>, name: &'static str) -> Result<NumField, AbfWriteError> {
        self.num_child(e, name)?
            .ok_or_else(|| malformed(self.part, &format!("no {name}")))
    }

    /// The range after `m_cbOffsetHeader` inside a directory `BackupFile` element, when the
    /// element starts with `Path`, `Size`, `m_cbOffsetHeader` (the Power BI shape).
    fn dir_tail(&self, e: Node<'_, 't>) -> Option<Range<usize>> {
        let mut elements = e.children().filter(Node::is_element);
        let names = [elements.next()?, elements.next()?, elements.next()?];
        if names.map(|n| n.tag_name().name()) != ["Path", "Size", "m_cbOffsetHeader"] {
            return None;
        }
        let start = self.span(names[2]).end;
        let end = self.content_end(e)?;
        (start <= end).then_some(start..end)
    }
}

/// Queues a patch when the stored value differs from `value`.
fn set(patches: &mut Vec<Patch>, field: &NumField, value: u64) {
    if field.value != value {
        patches.push((field.span.clone(), value.to_string()));
    }
}

/// The numeric fields of the header `BackupLog` that depend on the layout.
#[derive(Debug, Clone)]
struct HeaderFields {
    directory_offset: NumField,
    directory_size: NumField,
    file_count: Option<NumField>,
    data_offset: Option<NumField>,
}

/// The virtual-directory entry of an original file.
#[derive(Debug, Clone)]
struct DirEntry {
    size: NumField,
    offset: NumField,
    /// The whole `<BackupFile>` element.
    span: Range<usize>,
    /// Everything after `m_cbOffsetHeader` inside the element (`Delete`, timestamps), when
    /// the element starts with `Path`, `Size`, `m_cbOffsetHeader`. Copied into added entries.
    tail: Option<Range<usize>>,
}

/// One `BackupFile` record of the files-section backup log naming an original file.
#[derive(Debug, Clone)]
struct LogRecord {
    size: Option<NumField>,
    /// The whole `<BackupFile>` element.
    span: Range<usize>,
    /// Index into [`AbfWriter::groups`].
    group: usize,
}

/// A `FileGroup` of the files-section backup log.
#[derive(Clone)]
struct LogGroup {
    /// `PersistLocationPath`, unescaped: the absolute folder of the database files.
    persist_root: Option<String>,
    /// Where the content of its (last) `FileList` ends: records appended to the group go here.
    list_end: Option<usize>,
    /// The largest `LastWriteTime` of its records.
    max_write_time: Option<u64>,
}

#[derive(Debug, Clone)]
struct WriterFile<'a> {
    /// Logical path (from the backup log), else the storage name.
    path: String,
    storage_path: String,
    is_log: bool,
    is_metadata: bool,
    /// The bytes stored in the files section (with any CRC end marker, when not replaced).
    data: Cow<'a, [u8]>,
    replaced: bool,
    removed: bool,
    dir: DirEntry,
    /// Every backup-log record that names this file.
    log: Vec<LogRecord>,
}

/// A file added by [`AbfWriter::add`].
#[derive(Debug, Clone)]
struct AddedFile<'a> {
    path: String,
    storage_path: String,
    data: Cow<'a, [u8]>,
}

/// Re-packs a parsed [`AbfArchive`], with files replaced, removed or added.
///
/// ```
/// # use pbi_vertipaq::abf::{AbfArchive, AbfWriteError, NewBackup, new_backup};
/// # fn demo() -> Result<(), AbfWriteError> {
/// # let backup = new_backup(&NewBackup {
/// #     database_id: "db", server_root: pbi_vertipaq::abf::DEFAULT_SERVER_ROOT,
/// #     database_xml: b"<Load/>", object_version: 1, object_id: "OBJ", crypt_key: None,
/// #     metadata_sqlitedb: b"sqlite", language: 1033, file_time: 0, backup_id: "B",
/// #     encrypted_passwords: true,
/// # })?;
/// let archive = AbfArchive::parse(backup)?;
/// let mut writer = archive.to_writer()?;
/// writer.replace_metadata_sqlitedb(b"new metadata".to_vec())?;
/// writer.add("Sales (12).tbl/13.prt/1.Sales (12).Amount (14).0.idf", vec![0u8; 16])?;
/// let bytes = writer.finish()?;
/// let back = AbfArchive::parse(bytes)?;
/// assert_eq!(back.read("metadata.sqlitedb")?, b"new metadata");
/// # Ok(())
/// # }
/// # demo().unwrap();
/// ```
///
/// Adding or removing a file only changes the container (directory entry, backup-log
/// record, layout). The `StorageFolder`/`StorageFile` rows of `metadata.sqlitedb` that name
/// the file are the caller's job.
#[derive(Clone)]
pub struct AbfWriter<'a> {
    /// The original header page (BOM, signature, XML, padding), possibly short.
    header_page: &'a [u8],
    header: XmlDoc<'a>,
    header_fields: HeaderFields,
    directory: XmlDoc<'a>,
    log: XmlDoc<'a>,
    log_index: usize,
    crc_markers: bool,
    compressed: bool,
    files: Vec<WriterFile<'a>>,
    groups: Vec<LogGroup>,
    added: Vec<AddedFile<'a>>,
}

impl fmt::Debug for AbfWriter<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AbfWriter")
            .field("files", &self.len())
            .field("added", &self.added.len())
            .field("removed", &self.files.iter().filter(|f| f.removed).count())
            .field(
                "replaced",
                &self.files.iter().filter(|f| f.replaced).count(),
            )
            .finish_non_exhaustive()
    }
}

impl AbfArchive {
    /// A writer holding every file of this backup, ready to [`AbfWriter::replace`],
    /// [`AbfWriter::remove`] or [`AbfWriter::add`] files and [`AbfWriter::finish`].
    pub fn to_writer(&self) -> Result<AbfWriter<'_>, AbfWriteError> {
        AbfWriter::new(self)
    }
}

impl<'a> AbfWriter<'a> {
    /// Same as [`AbfArchive::to_writer`].
    pub fn new(archive: &'a AbfArchive) -> Result<Self, AbfWriteError> {
        let bytes = archive.as_bytes();
        let header_page = bytes.get(..bytes.len().min(PAGE_SIZE)).unwrap_or_default();
        let xml_area = header_page
            .get(STREAM_STORAGE_SIGNATURE_LEN..)
            .unwrap_or_default();
        let header_xml = xml_area
            .get(..utf16_len_before_nul(xml_area))
            .unwrap_or_default();
        let header = XmlDoc::new(header_xml, HEADER)?;
        let header_fields = {
            let tree = header.tree(HEADER)?;
            let root = tree.root("BackupLog")?;
            HeaderFields {
                directory_offset: tree.required_num(root, "m_cbOffsetHeader")?,
                directory_size: tree.required_num(root, "DataSize")?,
                file_count: tree.num_child(root, "Files")?,
                data_offset: tree.num_child(root, "m_cbOffsetData")?,
            }
        };

        let h = archive.header();
        let dir_bytes = slice(bytes, h.directory_offset, h.directory_size, DIRECTORY)?;
        let directory = XmlDoc::new(dir_bytes, DIRECTORY)?;
        let entries = archive.directory();
        let log_index = entries
            .iter()
            .position(|e| e.storage_path == LOG_STORAGE_NAME)
            .or_else(|| entries.len().checked_sub(1))
            .ok_or_else(|| malformed(DIRECTORY, "no backup log entry"))?;
        let logged: HashMap<&str, &super::AbfFile> = archive
            .files()
            .iter()
            .map(|f| (f.storage_path.as_str(), f))
            .collect();

        let mut files = Vec::with_capacity(entries.len());
        {
            let tree = directory.tree(DIRECTORY)?;
            let root = tree.root("VirtualDirectory")?;
            let nodes: Vec<Node<'_, '_>> = xml::children(root, "BackupFile").collect();
            if nodes.len() != entries.len() {
                return Err(malformed(DIRECTORY, "entry count differs from the parse"));
            }
            for (index, (entry, node)) in entries.iter().zip(&nodes).enumerate() {
                if xml::opt_text(*node, "Path").as_deref() != Some(entry.storage_path.as_str()) {
                    return Err(malformed(DIRECTORY, "entry order differs from the parse"));
                }
                let data = slice(bytes, entry.offset, entry.size, "stored file")?;
                let logged = logged.get(entry.storage_path.as_str());
                files.push(WriterFile {
                    path: logged
                        .map_or_else(|| entry.storage_path.clone(), |f| f.logical_path.clone()),
                    storage_path: entry.storage_path.clone(),
                    is_log: index == log_index,
                    is_metadata: logged
                        .is_some_and(|f| f.file_name().eq_ignore_ascii_case(METADATA_FILE_NAME)),
                    data: Cow::Borrowed(data),
                    replaced: false,
                    removed: false,
                    dir: DirEntry {
                        size: tree.required_num(*node, "Size")?,
                        offset: tree.required_num(*node, "m_cbOffsetHeader")?,
                        span: tree.span(*node),
                        tail: tree.dir_tail(*node),
                    },
                    log: Vec::new(),
                });
            }
        }

        let log_entry = entries
            .get(log_index)
            .ok_or_else(|| malformed(LOG, "missing"))?;
        let log_size = if h.error_code {
            log_entry
                .size
                .checked_sub(CRC_MARKER_LEN)
                .ok_or_else(|| malformed(LOG, "shorter than its CRC marker"))?
        } else {
            log_entry.size
        };
        let log = XmlDoc::new(slice(bytes, log_entry.offset, log_size, LOG)?, LOG)?;
        let by_storage: HashMap<String, usize> = files
            .iter()
            .enumerate()
            .map(|(i, f)| (f.storage_path.to_ascii_uppercase(), i))
            .collect();
        let mut groups = Vec::new();
        {
            let tree = log.tree(LOG)?;
            let root = tree.root("BackupLog")?;
            for list_of_groups in xml::children(root, "FileGroups") {
                for group in xml::children(list_of_groups, "FileGroup") {
                    let gi = groups.len();
                    let mut info = LogGroup {
                        persist_root: xml::opt_text(group, "PersistLocationPath"),
                        list_end: None,
                        max_write_time: None,
                    };
                    for list in xml::children(group, "FileList") {
                        info.list_end = tree.content_end(list);
                        for rec in xml::children(list, "BackupFile") {
                            if let Ok(Some(t)) = tree.num_child(rec, "LastWriteTime") {
                                info.max_write_time =
                                    Some(info.max_write_time.map_or(t.value, |m| m.max(t.value)));
                            }
                            let Some(storage) = xml::opt_text(rec, "StoragePath") else {
                                continue;
                            };
                            if let Some(file) = by_storage
                                .get(&storage.to_ascii_uppercase())
                                .and_then(|&i| files.get_mut(i))
                            {
                                file.log.push(LogRecord {
                                    size: tree.num_child(rec, "Size")?,
                                    span: tree.span(rec),
                                    group: gi,
                                });
                            }
                        }
                    }
                    groups.push(info);
                }
            }
        }

        Ok(Self {
            header_page,
            header,
            header_fields,
            directory,
            log,
            log_index,
            crc_markers: h.error_code,
            compressed: h.apply_compression,
            files,
            groups,
            added: Vec::new(),
        })
    }

    /// Number of files the output will hold (virtual-directory entries, the backup log
    /// included): the original ones minus the removed ones plus the added ones.
    pub fn len(&self) -> usize {
        self.files
            .iter()
            .filter(|f| !f.removed)
            .count()
            .saturating_add(self.added.len())
    }

    /// `true` when the output would hold no file (never for a parsed backup, which has a
    /// backup log).
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Replaces the content of one file. `path` is a logical path (exact, then ASCII
    /// case-insensitive with `\` as `/`) or a storage name; a path matching several files is
    /// [`AbfWriteError::AmbiguousPath`]. A file added by [`add`](Self::add) can be replaced
    /// by its path too.
    ///
    /// The backup log cannot be replaced (the writer generates it), and nothing can be
    /// replaced in a backup with CRC end markers or `ApplyCompression`. Timestamps
    /// (`LastWriteTime`, `CreatedTimestamp`, `Access`) keep their original values, so the
    /// output depends only on the input and the edits.
    pub fn replace(
        &mut self,
        path: &str,
        data: impl Into<Cow<'a, [u8]>>,
    ) -> Result<(), AbfWriteError> {
        let data = data.into();
        match self.resolve(path)? {
            Target::Original(index) => self.replace_at(index, data),
            Target::Added(index) => {
                let added = self
                    .added
                    .get_mut(index)
                    .ok_or_else(|| AbfWriteError::FileNotFound(path.to_owned()))?;
                added.data = data;
                Ok(())
            }
        }
    }

    /// Replaces `metadata.sqlitedb` (found by file name, case-insensitive).
    pub fn replace_metadata_sqlitedb(
        &mut self,
        data: impl Into<Cow<'a, [u8]>>,
    ) -> Result<(), AbfWriteError> {
        let index = unique(
            self.files
                .iter()
                .enumerate()
                .filter(|(_, f)| !f.removed && f.is_metadata)
                .map(|(i, _)| i),
        )
        .unwrap_or_else(|| Err(AbfWriteError::FileNotFound(METADATA_FILE_NAME.to_owned())))?;
        self.replace_at(index, data.into())
    }

    /// Removes one file: its data, its virtual-directory entry and every backup-log record
    /// naming it. `path` is resolved as in [`replace`](Self::replace); removing a file added
    /// by [`add`](Self::add) cancels the addition.
    ///
    /// The backup log cannot be removed, nor anything in a backup with CRC end markers or
    /// `ApplyCompression`.
    pub fn remove(&mut self, path: &str) -> Result<(), AbfWriteError> {
        self.check_editable("removing files")?;
        match self.resolve(path)? {
            Target::Original(index) => {
                let file = self
                    .files
                    .get_mut(index)
                    .ok_or_else(|| AbfWriteError::FileNotFound(path.to_owned()))?;
                if file.is_log {
                    return Err(AbfWriteError::Unsupported(
                        "removing the backup log: the writer generates it".into(),
                    ));
                }
                file.removed = true;
            }
            Target::Added(index) => {
                if index < self.added.len() {
                    self.added.remove(index);
                }
            }
        }
        Ok(())
    }

    /// Adds a file at logical `path` (relative to the database folder, `/` or `\`
    /// separated, e.g. `Sales (12).tbl/13.prt/1.Sales (12).Amount (14).0.idf`).
    ///
    /// The file gets a fresh storage name (20 upper-case hex digits shaped like the start
    /// of a version-4 GUID, as Power BI's are; derived from the path, so the output is
    /// deterministic), a virtual-directory entry and a backup-log record in the file group
    /// that holds `metadata.sqlitedb` (else the last group), with the absolute path built
    /// from the group's `PersistLocationPath`. New files are stored just before
    /// `metadata.sqlitedb` (else just before the backup log), in the order they were added.
    /// Timestamps are copied: the directory ones from that neighbour's entry; the log
    /// `LastWriteTime` is the group's latest.
    ///
    /// Errors: [`AbfWriteError::PathExists`] when a file (not removed) already has the path
    /// (ASCII case-insensitive); [`AbfWriteError::Unsupported`] for an empty, absolute or
    /// `..` path, for a backup with CRC end markers or `ApplyCompression`, or without a
    /// backup-log file group.
    pub fn add(&mut self, path: &str, data: impl Into<Cow<'a, [u8]>>) -> Result<(), AbfWriteError> {
        self.check_editable("adding files")?;
        let path = normalize_new_path(path)?;
        let taken = self
            .files
            .iter()
            .filter(|f| !f.removed)
            .map(|f| f.path.as_str())
            .chain(self.added.iter().map(|a| a.path.as_str()))
            .any(|p| p.eq_ignore_ascii_case(&path));
        if taken {
            return Err(AbfWriteError::PathExists(path));
        }
        if self.groups.is_empty() {
            return Err(AbfWriteError::Unsupported(
                "adding a file to a backup whose backup log has no file group".into(),
            ));
        }
        let storage_path = self.fresh_storage_name(&path);
        self.added.push(AddedFile {
            path,
            storage_path,
            data: data.into(),
        });
        Ok(())
    }

    fn check_editable(&self, what: &str) -> Result<(), AbfWriteError> {
        if self.crc_markers {
            return Err(AbfWriteError::Unsupported(format!(
                "{what} in a backup with CRC end markers"
            )));
        }
        if self.compressed {
            return Err(AbfWriteError::Unsupported(format!(
                "{what} in a backup that stores its files compressed (ApplyCompression)"
            )));
        }
        Ok(())
    }

    fn fresh_storage_name(&self, path: &str) -> String {
        let used = |name: &str| {
            self.files
                .iter()
                .map(|f| f.storage_path.as_str())
                .chain(self.added.iter().map(|a| a.storage_path.as_str()))
                .chain([LOG_STORAGE_NAME])
                .any(|s| s.eq_ignore_ascii_case(name))
        };
        let mut attempt = 0u64;
        loop {
            let name = storage_name(path, attempt);
            if !used(&name) {
                return name;
            }
            attempt = attempt.wrapping_add(1);
        }
    }

    fn replace_at(&mut self, index: usize, data: Cow<'a, [u8]>) -> Result<(), AbfWriteError> {
        self.check_editable("replacing files")?;
        let file = self
            .files
            .get_mut(index)
            .ok_or_else(|| AbfWriteError::FileNotFound(index.to_string()))?;
        if file.is_log {
            return Err(AbfWriteError::Unsupported(
                "replacing the backup log: the writer generates it".into(),
            ));
        }
        file.data = data;
        file.replaced = true;
        Ok(())
    }

    fn resolve(&self, path: &str) -> Result<Target, AbfWriteError> {
        let wanted = path.replace('\\', "/");
        let pick = |pred: &dyn Fn(&str, &str) -> bool| -> Option<Result<Target, AbfWriteError>> {
            let originals = self
                .files
                .iter()
                .enumerate()
                .filter(|(_, f)| !f.removed && pred(&f.path, &f.storage_path))
                .map(|(i, _)| Target::Original(i));
            let added = self
                .added
                .iter()
                .enumerate()
                .filter(|(_, a)| pred(&a.path, &a.storage_path))
                .map(|(i, _)| Target::Added(i));
            let mut all = originals.chain(added);
            let first = all.next()?;
            let more = all.count();
            Some(if more == 0 {
                Ok(first)
            } else {
                Err(AbfWriteError::AmbiguousPath(more.saturating_add(1)))
            })
        };
        pick(&|p, _| p == wanted)
            .or_else(|| pick(&|p, _| p.eq_ignore_ascii_case(&wanted)))
            .or_else(|| pick(&|_, s| s.eq_ignore_ascii_case(path)))
            .unwrap_or_else(|| Err(AbfWriteError::FileNotFound(path.to_owned())))
    }

    /// Where added files go: before the last `metadata.sqlitedb` that is kept, else before
    /// the backup log. Returns the index in `files`.
    fn anchor(&self) -> usize {
        self.files
            .iter()
            .enumerate()
            .rev()
            .find(|(_, f)| !f.removed && f.is_metadata)
            .map_or(self.log_index, |(i, _)| i)
    }

    /// Writes the backup: the header page, files back to back from offset 4096 (the
    /// original ones in their order, minus the removed ones, with the added ones before the
    /// anchor), zero padding to the next page, the virtual directory, zero padding to the
    /// next page. Every size, offset and count is updated; the output is parsed back with
    /// [`AbfArchive`] before it is returned.
    pub fn finish(&self) -> Result<Vec<u8>, AbfWriteError> {
        let anchor = self.anchor();
        let anchor_file = self
            .files
            .get(anchor)
            .ok_or_else(|| AbfWriteError::Write("no anchor for added files".into()))?;

        // 1. The backup log: sizes of replaced files, records of removed and added files.
        let mut log_patches = Vec::new();
        for f in &self.files {
            for rec in &f.log {
                if f.removed {
                    log_patches.push((rec.span.clone(), String::new()));
                } else if f.replaced
                    && let Some(size) = &rec.size
                {
                    set(&mut log_patches, size, f.data.len() as u64);
                }
            }
        }
        if !self.added.is_empty() {
            let (group, at) = self.log_insertion(anchor_file)?;
            let root = group.persist_root.as_deref().unwrap_or_default();
            let mut records = String::new();
            for a in &self.added {
                records.push_str("<BackupFile><Path>");
                records.push_str(&escape(&absolute_path(root, &a.path)));
                records.push_str("</Path><StoragePath>");
                records.push_str(&a.storage_path);
                records.push_str("</StoragePath>");
                if let Some(t) = group.max_write_time {
                    records.push_str(&format!("<LastWriteTime>{t}</LastWriteTime>"));
                }
                records.push_str(&format!("<Size>{}</Size></BackupFile>", a.data.len()));
            }
            log_patches.push((at..at, records));
        }
        let log_file = self
            .files
            .get(self.log_index)
            .ok_or_else(|| malformed(LOG, "missing"))?;
        // Unchanged, the stored bytes (CRC marker included) are copied as they are.
        let log: Cow<'_, [u8]> = if log_patches.is_empty() {
            Cow::Borrowed(log_file.data.as_ref())
        } else {
            self.log.render(log_patches, LOG)?
        };

        // 2. Layout of the files section, in output order.
        let order = self.output_order(anchor);
        let sizes: Vec<u64> = order
            .iter()
            .map(|item| match item {
                Item::Original(i) if *i == self.log_index => log.len() as u64,
                Item::Original(i) => self.files.get(*i).map_or(0, |f| f.data.len() as u64),
                Item::Added(i) => self.added.get(*i).map_or(0, |a| a.data.len() as u64),
            })
            .collect();
        let (offsets, files_end) = file_offsets(&sizes)?;

        // 3. The virtual directory.
        let mut dir_patches = Vec::new();
        let mut inserted = String::new();
        let tail = anchor_file
            .dir
            .tail
            .clone()
            .and_then(|r| self.directory.text.get(r))
            .unwrap_or("<Delete>false</Delete>");
        for ((item, &offset), &size) in order.iter().zip(&offsets).zip(&sizes) {
            match item {
                Item::Original(i) => {
                    if let Some(f) = self.files.get(*i) {
                        set(&mut dir_patches, &f.dir.size, size);
                        set(&mut dir_patches, &f.dir.offset, offset);
                    }
                }
                Item::Added(i) => {
                    if let Some(a) = self.added.get(*i) {
                        inserted.push_str(&format!(
                            "<BackupFile><Path>{}</Path><Size>{size}</Size>\
                             <m_cbOffsetHeader>{offset}</m_cbOffsetHeader>{tail}</BackupFile>",
                            a.storage_path
                        ));
                    }
                }
            }
        }
        for f in self.files.iter().filter(|f| f.removed) {
            dir_patches.push((f.dir.span.clone(), String::new()));
        }
        if !inserted.is_empty() {
            let at = anchor_file.dir.span.start;
            dir_patches.push((at..at, inserted));
        }
        let directory = self.directory.render(dir_patches, DIRECTORY)?;
        let dir_offset = align_page(files_end)?;
        let end = dir_offset
            .checked_add(directory.len() as u64)
            .ok_or_else(too_large)
            .and_then(align_page)?;

        // 4. The header.
        let hf = &self.header_fields;
        let mut header_patches = Vec::new();
        set(&mut header_patches, &hf.directory_offset, dir_offset);
        set(
            &mut header_patches,
            &hf.directory_size,
            directory.len() as u64,
        );
        if let Some(n) = &hf.file_count {
            set(&mut header_patches, n, order.len() as u64);
        }
        if let Some(n) = &hf.data_offset {
            set(&mut header_patches, n, PAGE_SIZE as u64);
        }
        let header_unchanged = header_patches.is_empty();
        let header_xml = self.header.render(header_patches, HEADER)?;

        // 5. Assemble.
        let total = usize::try_from(end).map_err(|_| too_large())?;
        let mut out = Vec::new();
        out.try_reserve_exact(total).map_err(|_| too_large())?;
        if header_unchanged {
            out.extend_from_slice(self.header_page);
        } else {
            out.extend_from_slice(
                self.header_page
                    .get(..STREAM_STORAGE_SIGNATURE_LEN)
                    .unwrap_or_default(),
            );
            out.extend_from_slice(&header_xml);
        }
        if out.len() > PAGE_SIZE {
            return Err(AbfWriteError::Write(
                "the header XML does not fit in the header page".into(),
            ));
        }
        out.resize(PAGE_SIZE, 0);
        for item in &order {
            match item {
                Item::Original(i) if *i == self.log_index => out.extend_from_slice(&log),
                Item::Original(i) => {
                    if let Some(f) = self.files.get(*i) {
                        out.extend_from_slice(&f.data);
                    }
                }
                Item::Added(i) => {
                    if let Some(a) = self.added.get(*i) {
                        out.extend_from_slice(&a.data);
                    }
                }
            }
        }
        let dir_start = usize::try_from(dir_offset).map_err(|_| too_large())?;
        out.resize(dir_start, 0);
        out.extend_from_slice(&directory);
        out.resize(total, 0);

        // 6. Self-check.
        let expected = order.len();
        verify(out, |back| {
            if back.directory().len() != expected {
                return Err(AbfWriteError::Write("the output lost files".into()));
            }
            for a in &self.added {
                let found = back
                    .files()
                    .iter()
                    .find(|f| f.storage_path == a.storage_path)
                    .is_some_and(|f| f.logical_path == a.path && f.size == a.data.len() as u64);
                if !found {
                    return Err(AbfWriteError::Write(
                        "an added file does not read back at its path".into(),
                    ));
                }
            }
            Ok(())
        })
    }

    /// The file group and text position where backup-log records of added files go: before
    /// the anchor's record (`metadata.sqlitedb`), else at the end of the last group's file
    /// list.
    fn log_insertion(&self, anchor: &WriterFile<'a>) -> Result<(&LogGroup, usize), AbfWriteError> {
        if !anchor.is_log
            && let Some(rec) = anchor.log.first()
            && let Some(group) = self.groups.get(rec.group)
        {
            return Ok((group, rec.span.start));
        }
        self.groups
            .iter()
            .rev()
            .find_map(|g| g.list_end.map(|end| (g, end)))
            .ok_or_else(|| {
                AbfWriteError::Unsupported(
                    "adding a file to a backup whose backup log has no file list".into(),
                )
            })
    }

    /// The files of the output, in stream order.
    fn output_order(&self, anchor: usize) -> Vec<Item> {
        let mut order = Vec::with_capacity(self.len());
        for (i, f) in self.files.iter().enumerate() {
            if i == anchor {
                order.extend((0..self.added.len()).map(Item::Added));
            }
            if !f.removed {
                order.push(Item::Original(i));
            }
        }
        order
    }
}

/// Parses `out` back with [`AbfArchive`] (without copying it), runs `check` and returns
/// `out`.
pub(super) fn verify(
    out: Vec<u8>,
    check: impl FnOnce(&AbfArchive) -> Result<(), AbfWriteError>,
) -> Result<Vec<u8>, AbfWriteError> {
    let shared = Arc::new(out);
    let backing: Backing = shared.clone();
    let back = AbfArchive::from_backing(backing)
        .map_err(|e| AbfWriteError::Write(format!("the output does not parse: {e}")))?;
    check(&back)?;
    drop(back);
    Ok(Arc::try_unwrap(shared).unwrap_or_else(|arc| (*arc).clone()))
}

/// A file resolved by path: an original one (index into `files`) or an added one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    Original(usize),
    Added(usize),
}

/// A file of the output, in stream order.
#[derive(Debug, Clone, Copy)]
enum Item {
    Original(usize),
    Added(usize),
}

/// Checks and normalizes the logical path of a file to add: `/` separators, relative, no
/// empty, `.` or `..` segment, no control character.
fn normalize_new_path(path: &str) -> Result<String, AbfWriteError> {
    let p = path.replace('\\', "/");
    let bad = |why: &str| {
        Err(AbfWriteError::Unsupported(format!(
            "cannot add a file at this path: {why}"
        )))
    };
    if p.is_empty() {
        return bad("empty path");
    }
    if p.chars().any(char::is_control) {
        return bad("control character");
    }
    if p.contains(':') {
        return bad("drive or stream separator");
    }
    if p.split('/')
        .any(|seg| seg.is_empty() || seg == "." || seg == "..")
    {
        return bad("absolute path or empty, `.` or `..` segment");
    }
    if p.eq_ignore_ascii_case(LOG_STORAGE_NAME) {
        return bad("reserved name");
    }
    Ok(p)
}

/// `root\rel` with `\` separators (the absolute server path of a backup-log record).
pub(super) fn absolute_path(root: &str, rel: &str) -> String {
    let rel = rel.replace('/', "\\");
    if root.is_empty() {
        rel
    } else if root.ends_with('\\') {
        format!("{root}{rel}")
    } else {
        format!("{root}\\{rel}")
    }
}

/// Escapes text for an XML element.
pub(super) fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// A storage name for an added file: 20 upper-case hex digits, digit 13 = `4` and digit 17
/// in `8`–`B`, like the first 80 bits of a version-4 GUID (the shape of every Power BI
/// storage name observed). Deterministic in `path` (ASCII case-insensitive) and `attempt`,
/// a counter bumped when a name is already taken. A non-cryptographic hash (FNV-1a, SplitMix).
pub(super) fn storage_name(path: &str, attempt: u64) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ attempt.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    for b in path.to_ascii_uppercase().bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    let a = splitmix(h);
    let b = splitmix(a);
    let variant = ['8', '9', 'A', 'B'];
    let mut digits: Vec<char> = format!("{a:016X}{:04X}", b & 0xffff).chars().collect();
    if let Some(d) = digits.get_mut(12) {
        *d = '4';
    }
    if let (Some(d), Some(&v)) = (digits.get_mut(16), variant.get(((b >> 16) & 3) as usize)) {
        *d = v;
    }
    digits.into_iter().collect()
}

fn splitmix(x: u64) -> u64 {
    let mut z = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// `Some(Ok(i))` for exactly one index, `Some(Err)` for several, `None` for none.
fn unique(mut indices: impl Iterator<Item = usize>) -> Option<Result<usize, AbfWriteError>> {
    let first = indices.next()?;
    let more = indices.count();
    Some(if more == 0 {
        Ok(first)
    } else {
        Err(AbfWriteError::AmbiguousPath(more.saturating_add(1)))
    })
}

fn malformed(part: &'static str, reason: &str) -> AbfWriteError {
    AbfWriteError::Malformed {
        part,
        reason: reason.to_owned(),
    }
}

fn too_large() -> AbfWriteError {
    AbfWriteError::Write("the backup would exceed the addressable size".into())
}

/// Offsets of files stored back to back from the end of the header page, and the end of
/// the last one.
fn file_offsets(sizes: &[u64]) -> Result<(Vec<u64>, u64), AbfWriteError> {
    let mut offsets = Vec::with_capacity(sizes.len());
    let mut pos = PAGE_SIZE as u64;
    for &size in sizes {
        offsets.push(pos);
        pos = pos.checked_add(size).ok_or_else(too_large)?;
    }
    Ok((offsets, pos))
}

/// Rounds up to a multiple of the page size.
pub(super) fn align_page(n: u64) -> Result<u64, AbfWriteError> {
    n.checked_next_multiple_of(PAGE_SIZE as u64)
        .ok_or_else(too_large)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::super::test_support::{AbfBuilder, DB_FOLDER, SERVER_ROOT};
    use super::*;

    fn utf16(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    fn num(doc: &XmlDoc<'_>, name: &'static str) -> Result<Option<NumField>, AbfWriteError> {
        let tree = doc.tree("t")?;
        let root = tree.doc.root_element();
        tree.num_child(root, name)
    }

    #[test]
    fn patches_only_the_given_ranges() {
        let bytes = utf16("<a><n> 7 </n><m>x</m></a>");
        let doc = XmlDoc::new(&bytes, "t").unwrap();
        assert!(doc.faithful);
        let n = num(&doc, "n").unwrap().unwrap();
        assert_eq!(n.value, 7);
        let mut patches = Vec::new();
        set(&mut patches, &n, 7);
        assert!(patches.is_empty(), "an unchanged value is not rewritten");
        assert!(matches!(
            doc.render(patches, "t").unwrap(),
            Cow::Borrowed(_)
        ));
        let mut patches = Vec::new();
        set(&mut patches, &n, 1234);
        assert_eq!(
            doc.render(patches, "t").unwrap().into_owned(),
            utf16("<a><n>1234</n><m>x</m></a>")
        );
        assert!(num(&doc, "m").is_err());
        assert!(num(&doc, "z").unwrap().is_none());
        let selfclosing = utf16("<a><n/></a>");
        let doc = XmlDoc::new(&selfclosing, "t").unwrap();
        assert!(num(&doc, "n").is_err());
    }

    #[test]
    fn unfaithful_documents_are_copied_but_not_patched() {
        // An unpaired surrogate decodes lossily, so re-encoding would change it.
        let mut bytes = utf16("<a><n>1</n><x>");
        bytes.extend_from_slice(&[0x00, 0xD8]);
        bytes.extend(utf16("</x></a>"));
        let doc = XmlDoc::new(&bytes, "t").unwrap();
        assert!(!doc.faithful);
        assert_eq!(doc.render(Vec::new(), "t").unwrap(), &bytes[..]);
        let n = num(&doc, "n").unwrap().unwrap();
        let mut patches = Vec::new();
        set(&mut patches, &n, 2);
        assert!(matches!(
            doc.render(patches, "t"),
            Err(AbfWriteError::Unsupported(_))
        ));
    }

    #[test]
    fn overlapping_patches_are_rejected() {
        let doc = XmlDoc::new(b"<a>12345</a>", "t").unwrap();
        let patches = vec![(3..6, "x".to_string()), (4..7, "y".to_string())];
        assert!(matches!(
            doc.render(patches, "t"),
            Err(AbfWriteError::Write(_))
        ));
        let out_of_range = vec![(3..99, "x".to_string())];
        assert!(doc.render(out_of_range, "t").is_err());
    }

    #[test]
    fn encodings_round_trip() {
        let mut be = vec![0xFE, 0xFF];
        be.extend("<a/>".encode_utf16().flat_map(u16::to_be_bytes));
        for bytes in [
            &b"\xFF\xFE<\0a\0/\0>\0"[..],
            b"<\0a\0/\0>\0",
            b"\xEF\xBB\xBF<a/>",
            b"<a/>",
            &be,
        ] {
            let doc = XmlDoc::new(bytes, "t").unwrap();
            assert!(doc.faithful);
            assert_eq!(
                doc.tree("t").unwrap().doc.root_element().tag_name().name(),
                "a"
            );
            assert_eq!(encode(&doc.text, doc.encoding), bytes);
        }
        assert_eq!(utf16_len_before_nul(b"a\0b\0\0\0c\0"), 4);
        assert_eq!(utf16_len_before_nul(b"a\0b"), 2);
    }

    #[test]
    fn storage_names_look_like_power_bi_ones() {
        let name = storage_name("T (1).tbl/2.prt/x.idf", 0);
        assert_eq!(name.len(), 20);
        assert!(
            name.chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_lowercase())
        );
        assert_eq!(name.as_bytes()[12], b'4');
        assert!(matches!(name.as_bytes()[16], b'8' | b'9' | b'A' | b'B'));
        assert_eq!(name, storage_name("t (1).TBL/2.prt/X.IDF", 0));
        assert_ne!(name, storage_name("T (1).tbl/2.prt/x.idf", 1));
    }

    fn sample() -> Vec<u8> {
        AbfBuilder::new()
            .file("testdb.1.db.xml", b"<Database/>".to_vec())
            .file(
                r"Sales (1).tbl\2.prt\1.Sales (1).Amount (3).0.idf",
                vec![7u8; 40],
            )
            .file(r"R&D <x> (4).tbl\5.prt\Ünïcode (6).0.idf", vec![9u8; 3])
            .file("metadata.sqlitedb", b"SQLite format 3\0synthetic".to_vec())
            .build()
    }

    #[test]
    fn identity_is_byte_identical() {
        let bytes = sample();
        let archive = AbfArchive::parse(bytes.clone()).unwrap();
        let writer = archive.to_writer().unwrap();
        assert_eq!(writer.len(), archive.directory().len());
        assert_eq!(writer.finish().unwrap(), bytes);
        // A replacement with the same bytes changes nothing either.
        let mut writer = archive.to_writer().unwrap();
        writer
            .replace_metadata_sqlitedb(b"SQLite format 3\0synthetic".to_vec())
            .unwrap();
        assert_eq!(writer.finish().unwrap(), bytes);
    }

    #[test]
    fn edits_read_back() {
        let archive = AbfArchive::parse(sample()).unwrap();
        let mut writer = archive.to_writer().unwrap();
        writer.replace_metadata_sqlitedb(vec![1u8; 5000]).unwrap();
        writer
            .remove(r"sales (1).TBL\2.prt\1.Sales (1).Amount (3).0.idf")
            .unwrap();
        writer
            .add("New (7).tbl/8.prt/a & b.idf", b"abc".to_vec())
            .unwrap();
        writer
            .add(r"New (7).tbl\8.prt\c.dictionary", Vec::new())
            .unwrap();
        writer
            .replace("New (7).tbl/8.prt/c.dictionary", b"dict".to_vec())
            .unwrap();
        writer.add("gone.bin", b"x".to_vec()).unwrap();
        writer.remove("GONE.BIN").unwrap();
        assert!(matches!(
            writer.add("new (7).TBL/8.prt/A & B.idf", Vec::new()),
            Err(AbfWriteError::PathExists(_))
        ));
        let out = writer.finish().unwrap();
        assert_eq!(out.len() % PAGE_SIZE, 0);

        let back = AbfArchive::parse(out).unwrap();
        let names: Vec<&str> = back
            .files()
            .iter()
            .map(|f| f.logical_path.as_str())
            .collect();
        assert_eq!(
            names,
            [
                "testdb.1.db.xml",
                "R&D <x> (4).tbl/5.prt/Ünïcode (6).0.idf",
                "New (7).tbl/8.prt/a & b.idf",
                "New (7).tbl/8.prt/c.dictionary",
                "metadata.sqlitedb",
            ]
        );
        assert_eq!(back.read("metadata.sqlitedb").unwrap(), &[1u8; 5000][..]);
        assert_eq!(back.read("New (7).tbl/8.prt/a & b.idf").unwrap(), b"abc");
        assert_eq!(
            back.read("New (7).tbl/8.prt/c.dictionary").unwrap(),
            b"dict"
        );
        assert_eq!(
            back.read("R&D <x> (4).tbl/5.prt/Ünïcode (6).0.idf")
                .unwrap(),
            &[9u8; 3][..]
        );
        let header = back.header();
        assert_eq!(header.file_count, Some(back.directory().len() as u64));
        assert_eq!(header.data_offset, Some(PAGE_SIZE as u64));
        assert_eq!(header.directory_offset % PAGE_SIZE as u64, 0);
        // Files back to back from 4096, the backup log last.
        let mut pos = PAGE_SIZE as u64;
        for entry in back.directory() {
            assert_eq!(entry.offset, pos);
            pos += entry.size;
        }
        assert_eq!(back.directory().last().unwrap().storage_path, "LOG");
        // Added files sit in the metadata file group, with the group's latest time and the
        // copied directory timestamps.
        let added = back.find("New (7).tbl/8.prt/a & b.idf").unwrap();
        let metadata = back.metadata_file().unwrap();
        assert_eq!(added.file_group, metadata.file_group);
        assert_eq!(added.last_write_time, Some(1));
        let entry = back
            .directory()
            .iter()
            .find(|e| e.storage_path == added.storage_path)
            .unwrap();
        assert_eq!(entry.created_timestamp, Some(1));
        assert!(!entry.delete);
        let log = String::from_utf16(
            &back.read_storage("LOG").unwrap()[2..]
                .chunks(2)
                .map(|p| u16::from_le_bytes([p[0], p[1]]))
                .collect::<Vec<_>>(),
        )
        .unwrap();
        assert!(log.contains(&format!(
            r"<Path>{}\{DB_FOLDER}\New (7).tbl\8.prt\a &amp; b.idf</Path>",
            esc_root()
        )));
        assert!(!log.contains("Amount (3)"));
    }

    fn esc_root() -> String {
        super::super::test_support::esc(SERVER_ROOT)
    }

    #[test]
    fn output_is_deterministic() {
        let archive = AbfArchive::parse(sample()).unwrap();
        let run = || {
            let mut w = archive.to_writer().unwrap();
            w.add("A (1).tbl/x.idf", b"1".to_vec()).unwrap();
            w.add("A (1).tbl/y.idf", b"22".to_vec()).unwrap();
            w.finish().unwrap()
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn invalid_edits_are_refused() {
        let archive = AbfArchive::parse(sample()).unwrap();
        let mut w = archive.to_writer().unwrap();
        for bad in [
            "",
            "/abs.idf",
            r"C:\x.idf",
            "a/../b",
            "a/./b",
            "a//b",
            "a\u{1}b",
            "LOG",
        ] {
            assert!(
                matches!(w.add(bad, Vec::new()), Err(AbfWriteError::Unsupported(_))),
                "{bad:?}"
            );
        }
        assert!(matches!(
            w.remove("LOG"),
            Err(AbfWriteError::Unsupported(_))
        ));
        assert!(matches!(
            w.replace("LOG", Vec::new()),
            Err(AbfWriteError::Unsupported(_))
        ));
        assert!(matches!(
            w.replace("missing.idf", Vec::new()),
            Err(AbfWriteError::FileNotFound(_))
        ));
        // ADDITIONAL_LOG and PARTITIONS are replaced by storage name.
        w.replace("PARTITIONS", b"<Partitions/>".to_vec()).unwrap();
        let back = AbfArchive::parse(w.finish().unwrap()).unwrap();
        assert_eq!(back.read_storage("PARTITIONS").unwrap(), b"<Partitions/>");
    }

    #[test]
    fn ambiguous_paths_are_refused() {
        let bytes = AbfBuilder::new()
            .file("a.idf", b"1".to_vec())
            .file("A.IDF", b"2".to_vec())
            .file("metadata.sqlitedb", b"m".to_vec())
            .build();
        let archive = AbfArchive::parse(bytes).unwrap();
        let mut w = archive.to_writer().unwrap();
        assert!(matches!(
            w.replace("a.Idf", Vec::new()),
            Err(AbfWriteError::AmbiguousPath(2))
        ));
        w.replace("a.idf", b"one".to_vec()).unwrap();
        let back = AbfArchive::parse(w.finish().unwrap()).unwrap();
        assert_eq!(back.read_storage(&format!("{:020X}", 1)).unwrap(), b"one");
    }

    #[test]
    fn crc_and_compressed_backups_copy_but_refuse_edits() {
        for bytes in [
            AbfBuilder::new()
                .file("metadata.sqlitedb", b"m".to_vec())
                .crc_markers()
                .build(),
            AbfBuilder::new()
                .file("metadata.sqlitedb", vec![3u8; 64])
                .apply_compression()
                .build(),
        ] {
            let archive = AbfArchive::parse(bytes.clone()).unwrap();
            let mut w = archive.to_writer().unwrap();
            assert_eq!(w.finish().unwrap(), bytes);
            assert!(matches!(
                w.replace_metadata_sqlitedb(Vec::new()),
                Err(AbfWriteError::Unsupported(_))
            ));
            assert!(matches!(
                w.add("x.idf", Vec::new()),
                Err(AbfWriteError::Unsupported(_))
            ));
            assert!(matches!(
                w.remove("metadata.sqlitedb"),
                Err(AbfWriteError::Unsupported(_))
            ));
        }
    }

    #[test]
    fn utf16_directory_is_patched_in_its_encoding() {
        let plain = sample();
        let archive = AbfArchive::parse(plain).unwrap();
        let dir = archive
            .as_bytes()
            .get(
                archive.header().directory_offset as usize
                    ..(archive.header().directory_offset + archive.header().directory_size)
                        as usize,
            )
            .unwrap()
            .to_vec();
        let mut utf16_dir = vec![0xFF, 0xFE];
        utf16_dir.extend(utf16(std::str::from_utf8(&dir).unwrap()));
        let bytes = AbfBuilder::new()
            .file("testdb.1.db.xml", b"<Database/>".to_vec())
            .file(
                r"Sales (1).tbl\2.prt\1.Sales (1).Amount (3).0.idf",
                vec![7u8; 40],
            )
            .file(r"R&D <x> (4).tbl\5.prt\Ünïcode (6).0.idf", vec![9u8; 3])
            .file("metadata.sqlitedb", b"SQLite format 3\0synthetic".to_vec())
            .directory_bytes(utf16_dir)
            .build();
        let archive = AbfArchive::parse(bytes.clone()).unwrap();
        assert_eq!(archive.to_writer().unwrap().finish().unwrap(), bytes);
        let mut w = archive.to_writer().unwrap();
        w.replace_metadata_sqlitedb(vec![5u8; 9]).unwrap();
        w.add("z.idf", b"zz".to_vec()).unwrap();
        let out = w.finish().unwrap();
        let back = AbfArchive::parse(out.clone()).unwrap();
        let start = back.header().directory_offset as usize;
        assert_eq!(&out[start..start + 2], &[0xFF, 0xFE]);
        assert_eq!(back.read("metadata.sqlitedb").unwrap(), &[5u8; 9][..]);
        assert_eq!(back.read("z.idf").unwrap(), b"zz");
    }
}
