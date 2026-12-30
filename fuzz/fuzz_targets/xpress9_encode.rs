//! XPress9 encoding (`pbi_vertipaq::xpress9`): parameters, session seed and input split come
//! from the first four bytes, the rest is the input.
//!
//! Invariants: never panics; the session (several calls), the one-shot `compress` and the
//! `DataModel` writer each decode back to the input under `Limits::SMALL`.
#![no_main]

use libfuzzer_sys::fuzz_target;
use pbi_vertipaq::xpress9::fuzz_compress;

fuzz_target!(|data: &[u8]| {
    if let Err(e) = fuzz_compress(data) {
        panic!("{e}");
    }
});
