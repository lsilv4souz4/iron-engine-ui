//! # MD3-Icons: Vector Catalog of Material Design 3 Icons Embedded in the Binary
//!
//! **Depends on:** `md3-icons-outlined`, `md3-icons-rounded` and
//! `md3-icons-sharp` (the full font of each style, embedded only by its
//! `symbols-*` feature).
//!
//! Provides:
//!
//! - the Material Symbols catalog (`MATERIAL_SYMBOLS`, `find_symbol`): names and codepoints,
//!   always compiled in, no font data;
//! - the Material Symbols variable fonts (Outlined, Rounded, Sharp), embedded only when the
//!   matching `symbols-*` feature is on (about 34.8 MB together; none by default), plus
//!   `MaterialSymbolStyle::register_font` to replace the embedded font of a style with an app subset;
//! - a TrueType subsetter (`subset`, feature `subsetter`) that builds that app subset;
//! - normalized SVG paths (24x24 viewport, `Md3IconPaths`) and the path parser, for vector
//!   rendering in the native engine.
//!
//! No dependency on other crates; no image files.

#![forbid(unsafe_code)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` of the crate
// runs as a `#[wasm_bindgen_test]`. Test builds only.
#[cfg(all(test, target_arch = "wasm32"))]
#[macro_use]
extern crate iron_wasm_test;

pub mod parser;
pub mod paths;

pub use parser::{PathSegment, SvgPathParser};
pub use paths::Md3IconPaths;

pub mod symbols;
pub use symbols::{find_symbol, MaterialSymbol, MaterialSymbolStyle, MATERIAL_SYMBOLS};
pub use symbols::{RegisterFontError, ENGINE_SYMBOLS};

#[cfg(feature = "subsetter")]
pub mod subset;
