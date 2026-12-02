//! Integration tests: overlays. One module per former test file (B9).
//! Modules whose former target had `required-features` are gated by `#[cfg]`.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod support;

#[cfg(feature = "docking")]
#[path = "overlays/closing.rs"]
mod closing;
#[path = "overlays/confirm.rs"]
mod confirm;
#[path = "overlays/file_dialogs.rs"]
mod file_dialogs;
#[path = "overlays/fullscreen_view.rs"]
mod fullscreen_view;
#[path = "overlays/inline_alert.rs"]
mod inline_alert;
#[path = "overlays/notifications.rs"]
mod notifications;
#[path = "overlays/overlay_core.rs"]
mod overlay_core;
#[path = "overlays/popover.rs"]
mod popover;
#[path = "overlays/popup_host.rs"]
mod popup_host;
#[path = "overlays/retained_layout.rs"]
mod retained_layout;
#[path = "overlays/sheets.rs"]
mod sheets;
#[path = "overlays/skeleton.rs"]
mod skeleton;
