//! Integration tests: docking. One module per former test file (B9).
//! Modules whose former target had `required-features` are gated by `#[cfg]`.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod support;

#[cfg(feature = "docking")]
#[path = "docking/close_notices.rs"]
mod close_notices;
#[cfg(feature = "docking")]
#[path = "docking/drag_cost_r62.rs"]
mod drag_cost_r62;
#[cfg(feature = "docking")]
#[path = "docking/engine.rs"]
mod engine;
#[cfg(feature = "docking")]
#[path = "docking/integrity.rs"]
mod integrity;
#[cfg(feature = "docking")]
#[path = "docking/layout_history.rs"]
mod layout_history;
#[cfg(feature = "docking")]
#[path = "docking/native_drag.rs"]
mod native_drag;
#[cfg(feature = "docking")]
#[path = "docking/native_mdi.rs"]
mod native_mdi;
#[cfg(feature = "docking")]
#[path = "docking/persistence_recovery_r36.rs"]
mod persistence_recovery_r36;
#[cfg(feature = "docking")]
#[path = "docking/snapshots_tab_groups.rs"]
mod snapshots_tab_groups;
#[cfg(feature = "docking")]
#[path = "docking/split_clicks.rs"]
mod split_clicks;
#[cfg(feature = "docking")]
#[path = "docking/split_keyboard.rs"]
mod split_keyboard;
#[cfg(feature = "docking")]
#[path = "docking/split_ratio.rs"]
mod split_ratio;
#[cfg(feature = "docking")]
#[path = "docking/suspend_focus.rs"]
mod suspend_focus;
#[cfg(feature = "docking")]
#[path = "docking/widget_independence.rs"]
mod widget_independence;
#[cfg(feature = "docking")]
#[path = "docking/workspace_probes_r2.rs"]
mod workspace_probes_r2;
#[cfg(feature = "docking")]
#[path = "docking/workspace_probes_r3.rs"]
mod workspace_probes_r3;
#[cfg(feature = "docking")]
#[path = "docking/workspace_probes_r4.rs"]
mod workspace_probes_r4;
#[cfg(feature = "docking")]
#[path = "docking/workspace_probes_r5.rs"]
mod workspace_probes_r5;
#[cfg(feature = "docking")]
#[path = "docking/zone_layout.rs"]
mod zone_layout;

#[cfg(feature = "docking")]
#[path = "docking/panel_drag_session.rs"]
mod panel_drag_session;
#[cfg(feature = "docking")]
#[path = "docking/workspace_pending_undock.rs"]
mod workspace_pending_undock;
