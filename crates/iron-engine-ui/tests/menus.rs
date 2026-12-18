//! Integration tests: menus. One module per former test file (B9).
//! Modules whose former target had `required-features` are gated by `#[cfg]`.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod support;

#[path = "menus/cascade_scroll.rs"]
mod cascade_scroll;
#[path = "menus/command_palette.rs"]
mod command_palette;
#[path = "menus/context_menu_a11y.rs"]
mod context_menu_a11y;
#[path = "menus/context_menu_separators.rs"]
mod context_menu_separators;
#[path = "menus/fab_menu_reuse.rs"]
mod fab_menu_reuse;
#[path = "menus/md3_geometry.rs"]
mod md3_geometry;
#[path = "menus/menu_core.rs"]
mod menu_core;
#[path = "menus/menu_progress.rs"]
mod menu_progress;
#[path = "menus/menu_style.rs"]
mod menu_style;
#[path = "menus/menubar.rs"]
mod menubar;
#[path = "menus/native_menu.rs"]
mod native_menu;
#[path = "menus/os_popup_windows.rs"]
mod os_popup_windows;
#[path = "menus/popup_a11y.rs"]
mod popup_a11y;
#[path = "menus/r82_popup_surface.rs"]
mod r82_popup_surface;
#[path = "menus/rich_tooltip_actions.rs"]
mod rich_tooltip_actions;
#[path = "menus/rtl.rs"]
mod rtl;
#[path = "menus/scroll_thumb_and_reveal.rs"]
mod scroll_thumb_and_reveal;
#[path = "menus/tiered_menus.rs"]
mod tiered_menus;
#[path = "menus/tooltips_menus.rs"]
mod tooltips_menus;
