//! Integration tests: grid. One module per former test file (B9).
//! Modules whose former target had `required-features` are gated by `#[cfg]`.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod support;

#[cfg(feature = "components-data")]
#[path = "grid/drag_drop_r34.rs"]
mod drag_drop_r34;
#[cfg(feature = "components-data")]
#[path = "grid/edges_r62_x8.rs"]
mod edges_r62_x8;
#[cfg(feature = "components-data")]
#[path = "grid/edit_identity_r62.rs"]
mod edit_identity_r62;
#[cfg(feature = "components-data")]
#[path = "grid/export_xlsx_r34.rs"]
mod export_xlsx_r34;
#[cfg(feature = "components-data")]
#[path = "grid/fixed_height_in_column_r36.rs"]
mod fixed_height_in_column_r36;
#[cfg(feature = "components-data")]
#[path = "grid/idle_pages.rs"]
mod idle_pages;
#[cfg(feature = "components-data")]
#[path = "grid/keyboard_filter.rs"]
mod keyboard_filter;
#[cfg(feature = "components-data")]
#[path = "grid/keyboard_selection_r62_x16.rs"]
mod keyboard_selection_r62_x16;
#[cfg(feature = "components-data")]
#[path = "grid/large_offsets_r70.rs"]
mod large_offsets_r70;
#[cfg(feature = "components-data")]
#[path = "grid/level1_basics.rs"]
mod level1_basics;
#[cfg(feature = "components-data")]
#[path = "grid/level2_resize.rs"]
mod level2_resize;
#[cfg(feature = "components-data")]
#[path = "grid/level3_editing.rs"]
mod level3_editing;
#[cfg(feature = "components-data")]
#[path = "grid/level4_grouping.rs"]
mod level4_grouping;
#[cfg(feature = "components-data")]
#[path = "grid/list_rows.rs"]
mod list_rows;
#[cfg(feature = "components-data")]
#[path = "grid/numbers_r62_x14.rs"]
mod numbers_r62_x14;
#[cfg(feature = "components-data")]
#[path = "grid/retained_data.rs"]
mod retained_data;
#[cfg(feature = "components-data")]
#[path = "grid/row_height.rs"]
mod row_height;
#[cfg(feature = "components-data")]
#[path = "grid/row_identity_r62.rs"]
mod row_identity_r62;
#[cfg(feature = "components-data")]
#[path = "grid/runtime_columns.rs"]
mod runtime_columns;
#[cfg(feature = "components-data")]
#[path = "grid/scrolled_page_r47.rs"]
mod scrolled_page_r47;
#[cfg(feature = "components-data")]
#[path = "grid/selection_r62_x17.rs"]
mod selection_r62_x17;
#[cfg(feature = "components-data")]
#[path = "grid/tree_view.rs"]
mod tree_view;
#[cfg(feature = "components-data")]
#[path = "grid/treegrid.rs"]
mod treegrid;
#[cfg(feature = "components-data")]
#[path = "grid/treegrid_columns.rs"]
mod treegrid_columns;
#[cfg(feature = "components-data")]
#[path = "grid/treegrid_r34.rs"]
mod treegrid_r34;
#[cfg(feature = "components-data")]
#[path = "grid/treegrid_sort_cache.rs"]
mod treegrid_sort_cache;
#[cfg(feature = "components-data")]
#[path = "grid/treegrid_type_ahead.rs"]
mod treegrid_type_ahead;
#[cfg(feature = "components-data")]
#[path = "grid/virtual_columns.rs"]
mod virtual_columns;
#[path = "grid/virtual_scroll.rs"]
mod virtual_scroll;
#[cfg(feature = "components-data")]
#[path = "grid/virtual_widgets.rs"]
mod virtual_widgets;

// Times are taken with `std::time::Instant`, which wasm32 does not have.
#[cfg(all(feature = "components-data", not(target_arch = "wasm32")))]
#[path = "grid/r62_x25_cost.rs"]
mod r62_x25_cost;
#[cfg(all(feature = "components-data", not(target_arch = "wasm32")))]
#[path = "grid/r82_tree_in_wrapper.rs"]
mod r82_tree_in_wrapper;
