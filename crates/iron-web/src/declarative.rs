//! Browser exports of the declarative screens (feature `declarative`).
//!
//! They live in `iron-js`, which builds the same functions into a
//! `.wasm` of their own for the browser and Node (`bindings/js`,
//! `bindings/node`); they are re-exported here, so a page
//! built with this crate keeps `validateScreen`, `themeColors`, `themePresets`
//! and `declarativeSchemaVersion`.

pub use iron_js::{declarative_schema_version, theme_colors, theme_presets, validate_screen};
