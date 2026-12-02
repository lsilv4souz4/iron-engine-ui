//! JavaScript bindings of Iron Engine UI through WebAssembly, for the
//! browser (`bindings/js`) and Node (`bindings/node`).
//!
//! **Depends on:** `iron-engine-ui` (the UI facade).
//!
//! Pure functions over strings: no DOM, no window and no JS closures, so the
//! same `.wasm` runs in a page and in Node without a native addon. Every
//! result is a JSON text built by hand (see `json_str`), read with
//! `JSON.parse`. On wasm32 each function is exported under its JavaScript
//! name (`validateScreen`, `themeColors`, `themePresets`,
//! `declarativeSchemaVersion`); on other targets they are plain Rust,
//! tested on the desktop. Moved here from `iron-host-web`, which
//! re-exports them.
#![deny(missing_docs)]

use iron_engine_ui::declarative::{
    color_from_text, load_str, theme_config, variant_from_name, Format, SchemaError, Screen,
    ScreenLoadError, ThemeSpec, SCHEMA_VERSION,
};
use iron_engine_ui::design::{DesignConfig, ThemeManager, ThemePreset};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

/// Schema version understood by `validateScreen` (the `version` key).
#[cfg_attr(target_arch = "wasm32", wasm_bindgen(js_name = declarativeSchemaVersion))]
pub fn declarative_schema_version() -> u32 {
    SCHEMA_VERSION
}

/// Validates a screen in `format` (`"json"` or `"toml"`).
///
/// Returns `{"ok":true,"title","pages":[ids],"state":{key:type}}` or
/// `{"ok":false,"errors":[{"path","message"}]}`.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen(js_name = validateScreen))]
pub fn validate_screen(text: &str, format: &str) -> String {
    let format = match format {
        "json" => Format::Json,
        "toml" => Format::Toml,
        other => {
            return errors_json(&[(
                "$".to_owned(),
                format!("unknown format `{other}` (use json or toml)"),
            )])
        }
    };
    match load_str(text, format) {
        Ok(screen) => screen_summary_json(&screen),
        Err(ScreenLoadError::Parse { line, message }) => {
            errors_json(&[("$".to_owned(), format!("line {line}: {message}"))])
        }
        Err(ScreenLoadError::Schema(errors)) => schema_errors_json(&errors),
        Err(other) => errors_json(&[("$".to_owned(), other.to_string())]),
    }
}

/// Main color roles of the scheme built from a seed.
///
/// `variant` is a name such as `tonal_spot` or `vibrant` (empty: default).
/// Returns a JSON object of `#RRGGBB` colors, or `{"error":".."}`.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen(js_name = themeColors))]
pub fn theme_colors(seed: &str, variant: &str, dark: bool) -> String {
    match build_theme_colors(seed, variant, dark) {
        Ok(json) => json,
        Err(message) => error_json(&message),
    }
}

/// The named theme presets: `[{"id","name","seed"}]`.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen(js_name = themePresets))]
pub fn theme_presets() -> String {
    let items: Vec<String> = ThemePreset::all()
        .iter()
        .map(|p| {
            object(&[
                ("id", json_str(p.id)),
                ("name", json_str(p.name)),
                ("seed", json_str(&p.seed.to_hex())),
            ])
        })
        .collect();
    format!("[{}]", items.join(","))
}

fn build_theme_colors(seed: &str, variant: &str, dark: bool) -> Result<String, String> {
    let seed = color_from_text(seed).ok_or_else(|| format!("invalid seed color: {seed}"))?;
    let variant = if variant.is_empty() {
        None
    } else {
        Some(variant_from_name(variant).ok_or_else(|| format!("unknown variant: {variant}"))?)
    };
    let spec = ThemeSpec {
        preset: None,
        seed: Some(seed),
        variant,
        dark: Some(dark),
        contrast: None,
    };
    let config: DesignConfig = theme_config(&spec, DesignConfig::default());
    let theme = ThemeManager::from_config(config).map_err(|e| e.to_owned())?;
    let s = theme.scheme();
    let roles = [
        ("primary", s.primary),
        ("on_primary", s.on_primary),
        ("primary_container", s.primary_container),
        ("secondary", s.secondary),
        ("tertiary", s.tertiary),
        ("surface", s.surface),
        ("on_surface", s.on_surface),
        ("background", s.background),
        ("error", s.error),
        ("outline", s.outline),
    ];
    let pairs: Vec<(&str, String)> = roles
        .iter()
        .map(|(name, color)| (*name, json_str(&color.to_hex())))
        .collect();
    Ok(object(&pairs))
}

fn screen_summary_json(screen: &Screen) -> String {
    let pages: Vec<String> = screen.pages.iter().map(|p| json_str(&p.id)).collect();
    let state: Vec<(&str, String)> = screen
        .state
        .iter()
        .map(|(key, value)| (key.as_str(), json_str(value.kind_name())))
        .collect();
    object(&[
        ("ok", "true".to_owned()),
        ("title", json_str(&screen.title)),
        ("pages", format!("[{}]", pages.join(","))),
        ("state", object(&state)),
    ])
}

fn schema_errors_json(errors: &[SchemaError]) -> String {
    let pairs: Vec<(String, String)> = errors
        .iter()
        .map(|e| (e.path.clone(), e.message.clone()))
        .collect();
    errors_json(&pairs)
}

fn errors_json(errors: &[(String, String)]) -> String {
    let items: Vec<String> = errors
        .iter()
        .map(|(path, message)| object(&[("path", json_str(path)), ("message", json_str(message))]))
        .collect();
    object(&[
        ("ok", "false".to_owned()),
        ("errors", format!("[{}]", items.join(","))),
    ])
}

fn error_json(message: &str) -> String {
    object(&[("error", json_str(message))])
}

/// `{"k":v,...}` from already-encoded values.
fn object<K: AsRef<str>>(pairs: &[(K, String)]) -> String {
    let body: Vec<String> = pairs
        .iter()
        .map(|(k, v)| format!("{}:{}", json_str(k.as_ref()), v))
        .collect();
    format!("{{{}}}", body.join(","))
}

/// A JSON string literal with the escapes JSON requires.
fn json_str(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
