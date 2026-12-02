//! Integration tests: charts. One module per former test file (B9).
//! Modules whose former target had `required-features` are gated by `#[cfg]`.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(all(target_arch = "wasm32", feature = "charts"))]
#[macro_use]
extern crate iron_wasm_test;

mod support;

#[cfg(feature = "charts")]
#[path = "charts/entry_styles.rs"]
mod entry_styles;
#[cfg(feature = "charts")]
#[path = "charts/line_area_bar.rs"]
mod line_area_bar;
#[path = "charts/perf_chart.rs"]
mod perf_chart;
#[cfg(feature = "charts")]
#[path = "charts/perf_r75.rs"]
mod perf_r75;
#[cfg(feature = "charts")]
#[path = "charts/perf_r75_kinds.rs"]
mod perf_r75_kinds;
#[cfg(feature = "charts")]
#[path = "charts/pie_scatter_zoom.rs"]
mod pie_scatter_zoom;
#[cfg(feature = "charts")]
#[path = "charts/plot_candlestick_funnel.rs"]
mod plot_candlestick_funnel;
#[cfg(feature = "charts")]
#[path = "charts/plot_histogram_box.rs"]
mod plot_histogram_box;
#[cfg(feature = "charts")]
#[path = "charts/plot_sankey_gantt.rs"]
mod plot_sankey_gantt;
#[cfg(feature = "charts")]
#[path = "charts/sparkline_grid_cell.rs"]
mod sparkline_grid_cell;
#[cfg(feature = "charts")]
#[path = "charts/variations.rs"]
mod variations;
