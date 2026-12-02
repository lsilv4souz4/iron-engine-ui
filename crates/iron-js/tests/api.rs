//! The JavaScript bindings' functions, on the desktop. Every answer must
//! be valid JSON (the page and Node read it with `JSON.parse`), and carry
//! the summary or the errors the TypeScript declarations promise.
#![allow(clippy::indexing_slicing)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_js::{declarative_schema_version, theme_colors, theme_presets, validate_screen};
use serde_json::Value;

type Check = Result<(), String>;

fn parse(text: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|e| format!("not JSON ({e}): {text}"))
}

const SCREEN: &str = r#"{
  "version": 1,
  "title": "Sign-up \"new\"",
  "state": { "nome": "Ana", "ativo": false, "volume": 40 },
  "pages": [
    { "id": "home", "root": { "type": "text", "text": "Hello, {nome}!" } },
    { "id": "fim", "root": { "type": "column", "children": [] } }
  ]
}"#;

#[test]
fn a_valid_json_screen_is_summarized() -> Check {
    let v = parse(&validate_screen(SCREEN, "json"))?;
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["title"], "Sign-up \"new\"");
    assert_eq!(v["pages"], serde_json::json!(["home", "fim"]));
    assert_eq!(v["state"]["nome"], "text");
    assert_eq!(v["state"]["ativo"], "bool");
    assert_eq!(v["state"]["volume"], "number");
    Ok(())
}

#[test]
fn a_toml_screen_gives_the_same_summary() -> Check {
    let toml = r#"
version = 1
title = "Hello"
[[pages]]
id = "home"
[pages.root]
type = "text"
text = "a"
"#;
    let v = parse(&validate_screen(toml, "toml"))?;
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["title"], "Hello");
    assert_eq!(v["pages"], serde_json::json!(["home"]));
    Ok(())
}

#[test]
fn syntax_schema_and_format_errors_have_a_path_and_a_message() -> Check {
    let syntax = parse(&validate_screen("{\"version\": 1,", "json"))?;
    assert_eq!(syntax["ok"], false);
    assert_eq!(syntax["errors"][0]["path"], "$");
    let message = syntax["errors"][0]["message"].as_str().unwrap_or_default();
    assert!(message.starts_with("line "), "{message}");

    let schema = parse(&validate_screen(
        r#"{"version":1,"root":{"type":"no_such_widget"}}"#,
        "json",
    ))?;
    assert_eq!(schema["ok"], false, "{schema}");
    let errors = schema["errors"].as_array().cloned().unwrap_or_default();
    assert!(!errors.is_empty());
    assert!(errors
        .iter()
        .all(|e| e["path"].is_string() && e["message"].is_string()));

    let format = parse(&validate_screen(SCREEN, "yaml"))?;
    assert_eq!(format["ok"], false);
    assert!(format["errors"][0]["message"]
        .as_str()
        .unwrap_or_default()
        .contains("yaml"));
    Ok(())
}

#[test]
fn control_characters_in_messages_stay_valid_json() -> Check {
    // A title with a tab, a newline and a control character comes back
    // escaped, not as raw bytes that break JSON.parse.
    let screen = "{\"version\":1,\"title\":\"a\\tb\\nc\\u0001\",\"root\":{\"type\":\"text\",\"text\":\"x\"}}";
    let v = parse(&validate_screen(screen, "json"))?;
    assert_eq!(v["title"], "a\tb\nc\u{1}");
    Ok(())
}

/// Quotes, backslashes, U+2028/U+2029 (line separators that are valid
/// in JSON but break a `<script>` literal in old engines) and DEL survive the
/// hand-written JSON, in a value and in a path/message.
#[test]
fn quotes_backslashes_and_line_separators_round_trip() -> Check {
    let title = "a\"b\\c\u{2028}d\u{2029}e\u{7f}f";
    let screen = serde_json::json!({
        "version": 1,
        "title": title,
        "root": { "type": "text", "text": "x" }
    })
    .to_string();
    let v = parse(&validate_screen(&screen, "json"))?;
    assert_eq!(v["title"], title, "title must round-trip unchanged");

    // An unknown key with those characters: the error report stays valid
    // JSON and the key comes back unchanged in a path or a message.
    let key = "k\"\\\u{2028}";
    let screen = serde_json::json!({
        "version": 1,
        "root": { "type": "text", "text": "x", key: 1 }
    })
    .to_string();
    let v = parse(&validate_screen(&screen, "json"))?;
    assert_eq!(v["ok"], false, "{v}");
    let echoed = v["errors"].as_array().is_some_and(|errors| {
        errors.iter().any(|e| {
            e["path"].as_str().is_some_and(|s| s.contains(key))
                || e["message"].as_str().is_some_and(|s| s.contains(key))
        })
    });
    assert!(echoed, "the key must be echoed unchanged: {v}");

    // An unknown theme variant with those characters is echoed in the error.
    let v = parse(&theme_colors("#6750A4", title, false))?;
    assert!(v["error"].is_string(), "{v}");
    Ok(())
}

#[test]
fn theme_colors_come_from_the_seed_and_change_with_dark() -> Check {
    let light = parse(&theme_colors("#6750A4", "", false))?;
    let dark = parse(&theme_colors("#6750A4", "vibrant", true))?;
    for key in [
        "primary",
        "on_primary",
        "primary_container",
        "secondary",
        "tertiary",
        "surface",
        "on_surface",
        "background",
        "error",
        "outline",
    ] {
        let color = light[key].as_str().unwrap_or_default();
        assert!(
            color.len() == 7 && color.starts_with('#'),
            "{key}: {color:?}"
        );
    }
    assert_ne!(light["surface"], dark["surface"]);
    Ok(())
}

#[test]
fn bad_theme_input_is_an_error_object() -> Check {
    let seed = parse(&theme_colors("roxo", "", false))?;
    assert!(seed["error"].as_str().unwrap_or_default().contains("roxo"));
    let variant = parse(&theme_colors("#6750A4", "no_such_variant", false))?;
    assert!(variant["error"]
        .as_str()
        .unwrap_or_default()
        .contains("no_such_variant"));
    Ok(())
}

#[test]
fn presets_are_listed_with_id_name_and_seed() -> Check {
    let v = parse(&theme_presets())?;
    let presets = v.as_array().cloned().unwrap_or_default();
    assert!(presets.len() >= 30, "{} presets", presets.len());
    for preset in presets {
        assert!(preset["id"].is_string() && preset["name"].is_string());
        assert!(preset["seed"].as_str().unwrap_or_default().starts_with('#'));
    }
    assert_eq!(declarative_schema_version(), 1);
    Ok(())
}
