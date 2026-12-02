//! The keys the host emits. Every virtual key the host sends has a
//! `KeyCode` and a name, and the name the MCP recorder writes is the official
//! name of that key (the key table).
//!
//! The list below is a copy of the codes the host's `key_code` can emit (the
//! host crate tests the real function: `window_input_tests`):
//! - `key_code` in `iron-host-winit/src/app/window_input.rs`;
//! - `chord` in `iron-mcp/src/tester.rs` (tested there: `chord_tests`).

use iron_engine_ui::core::keyboard::KeyCode;

/// Virtual keys that the host's `key_code` can emit: named keys, letters,
/// digits and the punctuation of the US layout (186 to 222).
fn keys_the_host_emits() -> Vec<u32> {
    let named: [u32; 20] = [
        8, 9, 13, 18, 27, 32, 33, 34, 35, 36, 37, 38, 39, 40, 46, 115, 117, 120, 121, 122,
    ];
    let punctuation: [u32; 11] = [186, 187, 188, 189, 190, 191, 192, 219, 220, 221, 222];
    let mut keys: Vec<u32> = named.into_iter().chain(punctuation).collect();
    keys.extend(48..=57);
    keys.extend(65..=90);
    keys
}

#[test]
fn every_key_the_host_emits_has_a_keycode_and_a_name() {
    let missing: Vec<String> = keys_the_host_emits()
        .into_iter()
        .filter(|&vk| !KeyCode::from_vk(vk).is_some_and(|code| !code.name().is_empty()))
        .map(|vk| vk.to_string())
        .collect();
    assert!(
        missing.is_empty(),
        "virtual keys the host emits without a KeyCode or a name: {}",
        missing.join(", ")
    );
}

/// The MCP recorder writes `KeyCode::name()` for every key a script may press
/// (`KeyCode::is_scriptable`, checked in `iron-mcp`'s `tester::chord_tests`);
/// every such name parses back to its key, and the names the recorder wrote
/// before the table (`ArrowLeft`...) still do.
#[test]
fn the_name_the_mcp_records_for_a_key_is_the_official_name() {
    for key in KeyCode::ALL.iter().copied().filter(|k| k.is_scriptable()) {
        assert_eq!(KeyCode::from_name(key.name()), Some(key), "{key:?}");
    }
    for (old, official) in [
        ("ArrowLeft", "Left"),
        ("ArrowUp", "Up"),
        ("ArrowRight", "Right"),
        ("ArrowDown", "Down"),
    ] {
        assert_eq!(KeyCode::from_name(old).map(KeyCode::name), Some(official));
    }
}
