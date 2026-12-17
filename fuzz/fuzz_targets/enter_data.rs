//! Power BI Desktop's Enter-data query (`pbi_core::enter_data`): the M of a
//! table made with the Create Table dialog, recognized and decoded.
//!
//! Input: M text (a partition expression).
//!
//! Invariants: never panics; a recognized table whose shape is valid writes
//! back to M (`to_m`, `table`) that is recognized as the same content.
#![no_main]

use libfuzzer_sys::fuzz_target;
use pbi_core::enter_data::EnterData;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let Some(parsed) = EnterData::parse(text) else {
        return;
    };
    let _ = parsed.check_values();
    if parsed.validate().is_err() {
        return;
    }
    let m = match parsed.to_m() {
        Ok(m) => m,
        Err(e) => panic!("a valid table does not write: {e}"),
    };
    assert_eq!(
        EnterData::parse(&m).as_ref(),
        Some(&parsed),
        "the written query reads back differently:\n{m}"
    );
    if let Err(e) = parsed.table("Table", "Table-p".to_owned(), || None) {
        panic!("a valid table does not build: {e}");
    }
});
