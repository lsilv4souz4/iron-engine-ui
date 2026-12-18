//! # iron-components-document
//!
//! Material Design 3 document components of Iron Engine UI, moved out of
//! `iron-components`: the document editor and its model, the code
//! editor, the diff view, the rich-text and Markdown widgets (the model and
//! the Markdown parser live in `iron-text`) and the multiline text area.
//!
//! `iron-components` re-exports every module at its old path
//! (`iron_components::widgets::document`, `iron_components::widgets::editor`,
//! `iron_components::widgets::rich_text`, …) and every item
//! (`iron_components::widgets::Md3CodeEditor`, …), so applications keep using
//! those.
//!
//! **Depends on:** `iron-thread-store` (per-thread values), `md3-design` (color science, tokens, motion and the design configuration), `iron-engine-runtime` (conductors, telemetry, guardian, shared helpers), `iron-controls` (buttons, icon and copy
//! buttons, text fields and caret memory, menus, virtual list, text, images),
//! `iron-text` (highlighting and the rich-text model,
//! Markdown), `iron-engine-core` (widget trait, layout, scene, events, text editing,
//! diff, locale)
//! and `md3-icons` (colors, springs and symbols).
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

/// Chat widgets: message list, bubbles, markers, attachments.
pub mod chat;
pub mod diff_view;
pub mod document;
pub mod editor;
pub mod rich_text;
pub mod text_area;

#[cfg(test)]
mod content_policy_tests;
