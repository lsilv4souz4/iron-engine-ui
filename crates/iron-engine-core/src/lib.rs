//! # IronCore
//!
//! **Depends on:** `iron-thread-store` (per-thread values), `md3-design` (color science, tokens, motion and the design configuration), `iron-engine-runtime` (conductors, telemetry, guardian, shared helpers)
//! (color math and schemes)
//! (springs and easing curves), `md3-icons` (Material Symbols catalog),
//! `md3-fonts` (embedded text fonts), `iron-layout` (flexbox and grid layout),
//! `iron-semantics` (widget identity, geometry and the accessibility tree, re-exported).
//!
//! Everything in Iron Engine UI that needs neither a GPU, a window nor a native
//! accessibility adapter: reactivity ([`core::reactive`], [`core::graph`]),
//! coordinates, the [`core::widget::Widget`] tree, interaction, the semantic
//! accessibility tree, layout and CSS, CPU text shaping, a neutral
//! [`scene`], window lifecycle/pacing/recovery state machines and a portable
//! clock ([`time`]).
//!
//! [`svg`] parses a safe static SVG subset (shapes, paths, transforms,
//! `viewBox`, gradients, `use`/`symbol`, `clipPath`, inherited presentation
//! attributes) into a [`scene::VectorScene`], so SVG artwork renders through
//! the same vector pipeline as the canvas, with typed limits against hostile
//! input (no scripts, no external references, no entity expansion).
//!
//! The crate compiles for `wasm32-unknown-unknown` and must never depend on
//! `wgpu`, `winit`, `accesskit` or `cfg(target_os)` code (guarded by a test and
//! by the CI wasm job). `iron-engine-ui` re-exports it at the historical paths.
#![forbid(unsafe_code)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` of the crate
// runs as a `#[wasm_bindgen_test]`. Test builds only.
#[cfg(all(test, target_arch = "wasm32"))]
#[macro_use]
extern crate iron_wasm_test;

/// CRC-32 and a stored ZIP writer (XLSX export and packages).
pub mod archive;
pub mod core;
pub mod css;
/// Pure docking model: split trees, tab groups, atomic commands, history and
/// (feature `docking-persistence`) the serde snapshot.
pub mod docking;
pub mod gestures;
pub mod html5;
pub mod image;
// Tree snapshots, audit and idle reports for tools (moved from
// `iron-host-winit`, so the MCP server needs no window host). No outer
// doc here: rustdoc would resolve the module's own links from the crate root.
#[cfg(feature = "inspector")]
pub mod inspector;
pub mod js;
pub mod layout;
pub mod lifecycle;
pub mod locale;
pub mod pacing;
pub mod recovery;
pub mod scene;
pub mod svg;
/// Paint helpers for tests of the crates that draw widgets (feature `testing`).
#[cfg(feature = "testing")]
pub mod testing;
pub mod text;
pub mod time;

/// Compiles and runs the Rust blocks of the crate README as doctests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
