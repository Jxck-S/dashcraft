//! PBIX/PBIT package checks (`pbi_pbix::fuzz_check`): the loader rules
//! over a hostile package, the `[Content_Types].xml` parser and the
//! part-name decoder.
//!
//! Inputs starting with `PK` are read as raw archives. Anything else is
//! decoded with `arbitrary` into entries with package-shaped names
//! (`Version`, `[Content_Types].xml`, `Report/Layout`, percent-encoded and
//! escaping names) and UTF-8 or UTF-16LE bodies, written with the `zip`
//! crate first, so the checks see well-formed archives too.
//!
//! Invariant: never panics.
#![no_main]

use std::io::{Cursor, Write};

use arbitrary::{Arbitrary, Unstructured};
use libfuzzer_sys::fuzz_target;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const MAX_ENTRIES: usize = 24;
const MAX_ENTRY_BYTES: usize = 64 * 1024;

const KNOWN: &[&str] = &[
    "Version",
    "[Content_Types].xml",
    "DataModelSchema",
    "DataModel",
    "DiagramLayout",
    "Settings",
    "Metadata",
    "Connections",
    "SecurityBindings",
    "Report/Layout",
    "Report/definition/report.json",
    "Report/definition/version.json",
    "Report/definition/pages/pages.json",
    "Report/StaticResources/SharedResources/BaseThemes/theme.json",
    "Report/CustomVisuals/v/package.json",
    "Report/DAXQueries/Query%201.dax",
    "_rels/.rels",
    "docProps/custom.xml",
    "../evil",
    "C:/evil",
    "a%2F..%2Fb",
];

#[derive(Debug, Arbitrary)]
enum Name {
    Known(u8),
    Raw(String),
}

#[derive(Debug, Arbitrary)]
enum Body {
    Utf8(String),
    Utf16(String),
    Bytes(Vec<u8>),
}

#[derive(Debug, Arbitrary)]
struct Entry {
    name: Name,
    body: Body,
    deflate: bool,
}

fn build_zip(u: &mut Unstructured<'_>) -> Option<Vec<u8>> {
    let entries: Vec<Entry> = u.arbitrary().ok()?;
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for entry in entries.iter().take(MAX_ENTRIES) {
        let name = match &entry.name {
            Name::Known(i) => KNOWN[usize::from(*i) % KNOWN.len()].to_owned(),
            Name::Raw(s) => s.clone(),
        };
        let mut data = match &entry.body {
            Body::Utf8(s) => s.as_bytes().to_vec(),
            Body::Utf16(s) => {
                let mut out = vec![0xff, 0xfe];
                out.extend(s.encode_utf16().flat_map(u16::to_le_bytes));
                out
            }
            Body::Bytes(b) => b.clone(),
        };
        data.truncate(MAX_ENTRY_BYTES);
        let method = if entry.deflate {
            CompressionMethod::Deflated
        } else {
            CompressionMethod::Stored
        };
        let options = SimpleFileOptions::default().compression_method(method);
        let result = zip
            .start_file(name.as_str(), options)
            .and_then(|()| zip.write_all(&data).map_err(Into::into));
        if result.is_err() {
            // e.g. a duplicate name: the writer refuses it; keep going.
            let _ = zip.abort_file();
        }
    }
    zip.finish().ok().map(Cursor::into_inner)
}

fuzz_target!(|data: &[u8]| {
    pbi_pbix::fuzz_check(data);
    if !data.starts_with(b"PK") {
        if let Some(bytes) = build_zip(&mut Unstructured::new(data)) {
            pbi_pbix::fuzz_check(&bytes);
        }
    }
});
