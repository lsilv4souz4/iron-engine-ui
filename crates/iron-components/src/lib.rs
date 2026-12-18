//! # iron-components
//!
//! **Depends on:** `iron-thread-store` (per-thread values), `md3-design` (color science, tokens, motion and the design configuration), `iron-engine-runtime` (conductors, telemetry, guardian, shared helpers), `iron-controls` (basic controls and the widget kit),
//! `iron-components-data` (data, docking UI and virtual widgets),
//! `iron-components-document` (document, code, rich-text and chat widgets),
//! `iron-text` (rich text and syntax highlighting re-exports)
//! (shared helpers), `iron-engine-core` (widget trait, layout, scene, events, docking
//! model), `iron-platform` (platform contracts), `iron-platform-detect`
//! (current platform services) and
//! `md3-icons` (colors, tokens, springs, symbols), `iron-security` (security
//! policies, optional: feature `security`).
//!
//! Material Design 3 components of Iron Engine UI, the platform services
//! they use (clipboard, dialogs, open URL) and, behind the
//! `docking` feature, the docking interface over the pure model of
//! `iron_engine_core::docking`.
//!
//! This crate does **not** depend on `wgpu`, `winit`, `accesskit` or the host:
//! a widget only describes geometry, neutral painting (`iron_engine_core::scene`),
//! semantics and events. `iron-gpu-wgpu` does the drawing; `iron-host-winit`
//! creates the window; `iron-engine-ui` ties everything together for the application.
//!
//! | Module | Contents | Feature |
//! |---|---|---|
//! | [`widgets`] | buttons, fields, selection, menus, navigation, sheets, pickers… | always |
//! | [`services`] | `ClipboardService`, `FileDialogService`, `OpenUrlService` | always |
//! | `docking` | `DockWorkspaceView`, `DockTabGroup`, `PanelRegistry`, native drag | `docking` |
//! | `docking::persistence` | `WorkspaceStorage`, `DockPersistenceController` (serde snapshot of `iron_engine_core::docking`) | `docking` |
//! | `docking::FileWorkspaceStorage` | file storage (`std::fs`) | `persistence-fs` |
#![warn(missing_docs)]
#![forbid(unsafe_code)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` of the crate
// runs as a `#[wasm_bindgen_test]`. Test builds only.
#[cfg(all(test, target_arch = "wasm32"))]
#[macro_use]
extern crate iron_wasm_test;

// The builder macros (`with_id_builder!`, `with_disabled_builder!`, …) live in
// `iron_controls::widget_kit`; `#[macro_use]` keeps them in scope everywhere.
#[macro_use]
extern crate iron_controls;

#[cfg(feature = "devtools")]
pub mod devtools;
/// Docking UI (`iron_components_data::docking_ui`).
#[cfg(feature = "docking")]
pub use iron_components_data::docking_ui as docking;
/// Layout pieces of a mobile shell.
pub mod mobile_layout;
pub(crate) mod prelude;
// The widget families folded into this crate (pickers and navigation);
// `widgets` re-exports them at the public paths.
mod navigation_family;
mod pickers_family;
#[cfg(feature = "security")]
pub mod security;
pub use iron_controls::widget_kit::services;
pub mod widgets;
