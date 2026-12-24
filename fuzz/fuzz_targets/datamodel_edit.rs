//! `DataModel` builder and editor (`pbi_vertipaq::fuzz_datamodel_edit`): an untrusted `DataModel`
//! part or ABF backup opened, its stored columns decoded, and written back unchanged and without
//! its first table.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    pbi_vertipaq::fuzz_datamodel_edit(data);
});
