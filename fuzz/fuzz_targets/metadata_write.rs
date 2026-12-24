//! `metadata.sqlitedb` writer (`pbi_vertipaq::fuzz_metadata_write`): an untrusted base database
//! read back and rewritten, or a TMSL model written as a fresh database.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    pbi_vertipaq::fuzz_metadata_write(data);
});