//! # iron-components-data
//!
//! Material Design 3 data components of Iron Engine UI, moved out of
//! `iron-components`: the data grid and its model (column state,
//! filters, codec, aggregates), the treegrid, the tree view, the paginator,
//! the virtual list and grid, the keyed list, and the containers (cards, the
//! deprecated data table and the internal MDI windows).
//!
//! `iron-components` re-exports every module at its old path
//! (`iron_components::widgets::data_grid`,
//! `iron_components::widgets::data_grid_model`, …) and every item
//! (`iron_components::widgets::Md3DataGrid`, …), so applications keep using
//! those.
//!
//! The `components-data` feature (default on) builds the grid, its model, the
//! paginator, the tree view, the treegrid and the virtual list/grid; the
//! containers and the keyed list are always built.
//!
//! **Depends on:** `iron-thread-store` (per-thread values), `md3-design` (color science, tokens, motion and the design configuration), `iron-engine-runtime` (conductors, telemetry, guardian, shared helpers), `iron-controls` (buttons, inputs, number field,
//! menus, popover, checkboxes, lists, virtual list, text, skeleton, empty
//! state), `iron-engine-core` (widget trait, layout, scene, events, locale) and `md3-icons` (colors, springs and symbols), `iron-platform`
//! (storage contracts of the docking UI, optional: feature `docking-ui`) and
//! `iron-platform-detect` (user-data directory, optional: feature
//! `persistence-fs`).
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

pub mod containers;
#[cfg(feature = "components-data")]
pub mod data_grid;
#[cfg(feature = "components-data")]
pub mod data_grid_model;
/// Docking UI over `iron_engine_core::docking` (feature `docking-ui`; formerly
/// the crate `iron-docking-ui`): workspace view, tab groups, split view,
/// panel registry, native drag and workspace persistence.
#[cfg(feature = "docking-ui")]
pub mod docking_ui;
#[cfg(feature = "components-data")]
pub(crate) mod grid_common;
pub mod keyed_list;
#[cfg(feature = "components-data")]
pub mod paginator;
#[cfg(feature = "components-data")]
pub mod tree_grid;
#[cfg(feature = "components-data")]
pub mod tree_view;
#[cfg(feature = "components-data")]
pub mod virtual_widgets;
