//! Integration tests: perf. One module per former test file.
//! Modules whose former target had `required-features` are gated by `#[cfg]`.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod support;

#[path = "perf/a11y_rest_r50.rs"]
mod a11y_rest_r50;
#[path = "perf/benchmarks.rs"]
mod benchmarks;
#[path = "perf/component_cost_r52.rs"]
mod component_cost_r52;
#[path = "perf/component_cost_r53.rs"]
mod component_cost_r53;
#[path = "perf/components_r52.rs"]
mod components_r52;
#[path = "perf/controls_r52.rs"]
mod controls_r52;
#[path = "perf/date_range.rs"]
mod date_range;
#[cfg(feature = "components-data")]
#[path = "perf/grid.rs"]
mod grid;
#[path = "perf/host_cost_r50.rs"]
mod host_cost_r50;
#[path = "perf/host_telemetry.rs"]
mod host_telemetry;
#[cfg(feature = "components-data")]
#[path = "perf/idle_work.rs"]
mod idle_work;
#[path = "perf/inputs_idle.rs"]
mod inputs_idle;
#[cfg(feature = "components-data")]
#[path = "perf/leaks.rs"]
mod leaks;
#[path = "perf/list_signal.rs"]
mod list_signal;
#[path = "perf/markdown_rest_r70.rs"]
mod markdown_rest_r70;
#[path = "perf/moved_rows.rs"]
mod moved_rows;
#[path = "perf/progress.rs"]
mod progress;
#[path = "perf/repaint_reasons.rs"]
mod repaint_reasons;
#[path = "perf/retained_containers.rs"]
mod retained_containers;
#[path = "perf/retained_layout.rs"]
mod retained_layout;
#[path = "perf/retained_paint.rs"]
mod retained_paint;
#[path = "perf/scroll_view_retained_r50.rs"]
mod scroll_view_retained_r50;
#[path = "perf/static_screen.rs"]
mod static_screen;
#[cfg(feature = "components-data")]
#[path = "perf/subtree_paint.rs"]
mod subtree_paint;
#[path = "perf/tick_idle_r50.rs"]
mod tick_idle_r50;
#[path = "perf/tick_paint.rs"]
mod tick_paint;
#[cfg(feature = "components-data")]
#[path = "perf/tree.rs"]
mod tree;
#[cfg(feature = "components-data")]
#[path = "perf/virtual_list.rs"]
mod virtual_list;
#[cfg(feature = "components-data")]
#[path = "perf/wasted_frames.rs"]
mod wasted_frames;
#[path = "perf/wasted_frames_2.rs"]
mod wasted_frames_2;
// Informative bytes-per-node measure (needs the `mcp` feature for tree_json).
#[cfg(all(
    feature = "mcp",
    feature = "components-data",
    not(target_arch = "wasm32")
))]
#[path = "perf/tree_bytes_b1.rs"]
mod tree_bytes_b1;
// 10 million rows: more memory than wasm32 has; release-only measures.
#[cfg(all(feature = "components-data", not(target_arch = "wasm32")))]
#[path = "perf/variable_10m_r71.rs"]
mod variable_10m_r71;
// 10 million rows: more memory than wasm32 has; release-only measures.
#[cfg(all(feature = "components-data", not(target_arch = "wasm32")))]
#[path = "perf/tree_10m_r71.rs"]
mod tree_10m_r71;
