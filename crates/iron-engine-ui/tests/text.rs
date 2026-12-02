//! Integration tests: text. One module per former test file (B9).
//! Modules whose former target had `required-features` are gated by `#[cfg]`.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod support;

#[path = "text/clipboard.rs"]
mod clipboard;
#[path = "text/code_editor_html.rs"]
mod code_editor_html;
#[path = "text/custo_r62.rs"]
mod custo_r62;
#[path = "text/document_editor.rs"]
mod document_editor;
#[path = "text/edit_core.rs"]
mod edit_core;
#[path = "text/editor_pointer.rs"]
mod editor_pointer;
#[path = "text/fonts.rs"]
mod fonts;
#[path = "text/icon_symbols.rs"]
mod icon_symbols;
#[path = "text/markdown_commonmark.rs"]
mod markdown_commonmark;
#[path = "text/markdown_widgets.rs"]
mod markdown_widgets;
#[path = "text/type_roles.rs"]
mod type_roles;
#[path = "text/with_symbol.rs"]
mod with_symbol;
#[path = "text/wrapping_atlas.rs"]
mod wrapping_atlas;
