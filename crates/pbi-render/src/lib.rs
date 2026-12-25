//! Theme, layout, semantic query to DataView, visuals to SVG and PNG.
//!
//! Pipeline: report AST + session data → [`query`] builds a [`dataview`] per visual →
//! [`visuals`] draw into a [`scene`] laid out by [`layout`] with [`theme`] and [`text`] →
//! [`svg`] serializes, [`png`] rasterizes. [`conditional`] reads and evaluates the
//! conditional formatting of tables, matrices and charts. [`images`] validates and
//! embeds report images (image visuals, page backgrounds, wallpapers, buttons).

pub mod conditional;
pub mod dataview;
pub(crate) mod fingerprint;
pub mod formatting;
pub mod golden;
pub mod images;
pub mod layout;
pub mod pdf;
pub mod png;
pub mod query;
pub mod scene;
pub mod svg;
pub mod text;
pub mod theme;
pub mod visuals;

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// Fuzz entry of the spec chart (`dashcraftSpec`): parses `data` as spec
/// text and lays it out (or its refusal) over synthetic rows at hostile
/// and ordinary sizes. Never panics.
pub fn fuzz_spec_visual(data: &[u8]) {
    visuals::extended::spec::fuzz(data);
}

/// Runs `work` behind `catch_unwind`, mapping any panic payload via `on_panic`.
///
/// Used around untrusted image, SVG and rasterizer boundaries so malformed assets
/// yield typed errors rather than unwinding across host threads.
pub(crate) fn catch_panic<T, E>(
    work: impl FnOnce() -> Result<T, E>,
    on_panic: impl FnOnce(String) -> E,
) -> Result<T, E> {
    match catch_unwind(AssertUnwindSafe(work)) {
        Ok(res) => res,
        Err(payload) => Err(on_panic(panic_message(payload.as_ref()))),
    }
}

fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(msg) = payload.downcast_ref::<&str>() {
        (*msg).to_owned()
    } else if let Some(msg) = payload.downcast_ref::<String>() {
        msg.clone()
    } else {
        "unknown panic".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::catch_panic;

    #[test]
    fn catch_panic_maps_str_string_and_opaque_payloads() {
        let s: Result<(), String> = catch_panic(|| std::panic::panic_any("boom"), |m| m);
        assert_eq!(s, Err("boom".to_owned()));

        let owned: Result<(), String> =
            catch_panic(|| std::panic::panic_any("owned".to_owned()), |m| m);
        assert_eq!(owned, Err("owned".to_owned()));

        let opaque: Result<(), String> = catch_panic(|| std::panic::panic_any(42usize), |m| m);
        assert_eq!(opaque, Err("unknown panic".to_owned()));
    }
}
