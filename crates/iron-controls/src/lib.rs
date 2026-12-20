//! # iron-controls
//!
//! Basic Material Design 3 controls of Iron Engine UI, moved out of
//! `iron-components`: buttons and FABs, icon buttons, copy button,
//! text fields, select, number field, autocomplete, checkboxes, switches and
//! chips, lists and the virtual list, the menu family, popups and popovers,
//! text, images, avatars, badges, inline alerts, empty states, the failure
//! boundary, the status bar, skeletons, accordions and loading indicators.
//!
//! `iron-components` re-exports every module at its old path
//! (`iron_components::widgets::actions`, `iron_components::widgets::menus`,
//! …) and every item (`iron_components::widgets::Md3Button`, …), so
//! applications keep using those.
//!
//! **Depends on:** `iron-thread-store` (per-thread values), `md3-design` (color science, tokens, motion and the design configuration), `iron-engine-runtime` (conductors, telemetry, guardian, shared helpers), `iron-engine-core` (widget trait, layout,
//! scene, events, locale) and `md3-icons` (colors, state opacities,
//! springs and symbols), `iron-platform`
//! and `iron-platform-detect` (native menus and the platform services)
//! (popup rebuild faults).
#![warn(missing_docs)]
#![forbid(unsafe_code)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` of the crate
// runs as a `#[wasm_bindgen_test]`. Test builds only.
#[cfg(all(test, target_arch = "wasm32"))]
#[macro_use]
extern crate iron_wasm_test;

/// Building blocks shared by every widget crate: state layers, overlay core,
/// primitives, scroll view, pagination, builder macros and the platform
/// services. Declared first:
/// the builder macros (`with_id_builder!`, …) are in scope from here on.
#[macro_use]
pub mod widget_kit;

mod prelude;

pub mod accordion;
pub mod actions;
pub mod animate;
pub mod autocomplete;
pub mod avatar;
pub mod badge;
pub mod copy_button;
pub mod drag_drop;
pub mod empty_state;
pub mod extras;
pub mod failure_boundary;
pub mod gesture;
pub mod icon_button;
pub mod icon_motion;
pub mod image;
pub mod inline_alert;
pub mod inputs;
pub mod interaction;
pub mod list;
pub mod loading_indicator;
pub mod menus;
pub mod number_field;
pub mod number_motion;
pub mod observer;
pub mod phase_motion;
pub mod popover;
pub mod popup_host;
pub mod pull_to_refresh;
pub mod scroll_timeline;
pub(crate) mod search_highlight;
pub mod selection;
pub mod skeleton;
pub mod status_bar;
pub mod text;
pub mod text_motion;
pub mod virtual_list;
