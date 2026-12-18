//! # iron-semantics
//!
//! **Depends on:** `iron-thread-store` (per-thread values), `md3-design` (interpolation of rectangles and transforms).
//!
//! The semantic and scene types that the core produces and the platforms
//! consume: widget identity ([`id`]), the layout rectangle and the 2D affine
//! transform ([`geometry`]), caret affinity ([`caret`]), the accessibility tree
//! ([`accessibility`]) and the contract of a host that rasterizes text clusters
//! ([`text_raster`]). They live here, apart from `iron-engine-core`, so a platform backend such as
//! `iron-platform-web` reads the tree without depending on the core.
//! `iron-engine-core` re-exports every item at its old path, and adds what needs
//! the widget tree or the text shaper (`AccessibilityTreeBuild`,
//! `AccessibleTextLayout`).
#![forbid(unsafe_code)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` of this crate
// runs as a `#[wasm_bindgen_test]`. Test builds only.
#[cfg(all(test, target_arch = "wasm32"))]
#[macro_use]
extern crate iron_wasm_test;

pub mod accessibility;
pub mod caret;
pub mod geometry;
pub mod id;
pub mod text_raster;

/// Number of extended grapheme clusters in `s`.
pub(crate) fn grapheme_count(s: &str) -> usize {
    unicode_segmentation::UnicodeSegmentation::graphemes(s, true).count()
}
