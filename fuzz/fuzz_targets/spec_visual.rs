//! Spec chart (`pbi_render::fuzz_spec_visual`): untrusted spec text from a `dashcraftSpec`
//! visual parsed and laid out (or its refusal drawn) over synthetic rows at hostile and ordinary
//! sizes.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    pbi_render::fuzz_spec_visual(data);
});
