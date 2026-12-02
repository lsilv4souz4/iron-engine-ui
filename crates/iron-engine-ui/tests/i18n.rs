//! Integration tests: i18n. One module per former test file.
//! Modules whose former target had `required-features` are gated by `#[cfg]`.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod support;

#[path = "i18n/locale.rs"]
mod locale;
#[path = "i18n/rtl_groups.rs"]
mod rtl_groups;
#[cfg(feature = "components-media")]
#[path = "i18n/rtl_ranges.rs"]
mod rtl_ranges;
// Rows the app builds mirror in RTL.
#[path = "i18n/rtl_rows.rs"]
mod rtl_rows;
#[cfg(feature = "components-media")]
#[path = "i18n/rtl_smoke.rs"]
mod rtl_smoke;
#[cfg(feature = "components-data")]
#[path = "i18n/strings_grid.rs"]
mod strings_grid;
#[path = "i18n/strings_inputs.rs"]
mod strings_inputs;
#[path = "i18n/strings_leftovers.rs"]
mod strings_leftovers;
#[path = "i18n/strings_misc.rs"]
mod strings_misc;
