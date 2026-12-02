//! Integration tests: inputs. One module per former test file (B9).
//! Modules whose former target had `required-features` are gated by `#[cfg]`.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod support;

#[path = "inputs/autocomplete.rs"]
mod autocomplete;
#[path = "inputs/autocomplete_a11y.rs"]
mod autocomplete_a11y;
#[path = "inputs/bezier_editor.rs"]
mod bezier_editor;
#[path = "inputs/chips_field.rs"]
mod chips_field;
#[path = "inputs/color_picker.rs"]
mod color_picker;
#[path = "inputs/color_picker_controls.rs"]
mod color_picker_controls;
#[path = "inputs/contract.rs"]
mod contract;
#[path = "inputs/cursor.rs"]
mod cursor;
#[path = "inputs/date_picker.rs"]
mod date_picker;
#[path = "inputs/date_picker_keys.rs"]
mod date_picker_keys;
#[path = "inputs/date_range_picker.rs"]
mod date_range_picker;
#[path = "inputs/disabled.rs"]
mod disabled;
#[path = "inputs/host_keys.rs"]
mod host_keys;
#[path = "inputs/switch_row.rs"]
mod switch_row;
// Reads the workspace sources from disk: native only.
#[cfg(not(target_arch = "wasm32"))]
#[path = "inputs/key_sweep.rs"]
mod key_sweep;
#[path = "inputs/keyboard_core.rs"]
mod keyboard_core;
#[path = "inputs/mac_keymap.rs"]
mod mac_keymap;
#[path = "inputs/marking_binds.rs"]
mod marking_binds;
#[path = "inputs/mask.rs"]
mod mask;
#[path = "inputs/mask_backspace.rs"]
mod mask_backspace;
#[path = "inputs/number_field.rs"]
mod number_field;
#[path = "inputs/number_plus.rs"]
mod number_plus;
#[path = "inputs/otp.rs"]
mod otp;
#[path = "inputs/password.rs"]
mod password;
#[cfg(feature = "docking")]
#[path = "inputs/picker_binding.rs"]
mod picker_binding;
#[path = "inputs/r52_rtl.rs"]
mod r52_rtl;
#[path = "inputs/radio.rs"]
mod radio;
#[path = "inputs/range_slider.rs"]
mod range_slider;
#[path = "inputs/rating.rs"]
mod rating;
#[path = "inputs/search_bar.rs"]
mod search_bar;
#[path = "inputs/search_edit.rs"]
mod search_edit;
#[path = "inputs/select.rs"]
mod select;
#[path = "inputs/shortcut_routing.rs"]
mod shortcut_routing;
#[path = "inputs/slider.rs"]
mod slider;
#[path = "inputs/spatial_navigation.rs"]
mod spatial_navigation;
#[path = "inputs/text_area.rs"]
mod text_area;
#[path = "inputs/text_area_dedicated.rs"]
mod text_area_dedicated;
#[path = "inputs/text_area_r81.rs"]
mod text_area_r81;
#[path = "inputs/text_field.rs"]
mod text_field;
#[path = "inputs/text_field_keys.rs"]
mod text_field_keys;
#[path = "inputs/time_picker.rs"]
mod time_picker;
#[path = "inputs/time_picker_complete.rs"]
mod time_picker_complete;
