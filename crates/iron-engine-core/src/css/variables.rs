//! # CSS Custom Properties & Design Tokens Registry
//!
//! Hierarchical registry of CSS variables (`--md-sys-color-*`, `--md-sys-typescale-*`, etc.).
//! The registry is generated from IronDesign's `DesignTokens`
//! ([`CssVarRegistry::from_design_tokens`]), not the other way around.

use md3_design::color::DynamicScheme;
use md3_design::DesignTokens;
use std::collections::HashMap;

/// Registry of custom CSS variables (`--name`).
#[derive(Debug, Clone, PartialEq)]
pub struct CssVarRegistry {
    variables: HashMap<String, String>,
}

impl Default for CssVarRegistry {
    /// Variables of the Material 3 baseline tokens (`DesignTokens::default()`).
    fn default() -> Self {
        Self::from_design_tokens(&DesignTokens::default())
    }
}

impl CssVarRegistry {
    /// Creates an empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registry holding every variable of [`DesignTokens::to_css_vars`].
    pub fn from_design_tokens(tokens: &DesignTokens) -> Self {
        let mut reg = Self {
            variables: HashMap::new(),
        };
        reg.sync_design_tokens(tokens);
        reg
    }

    /// Overwrites the design variables with `tokens`; custom variables stay.
    /// The `--app-*` variables belong to the application tokens of the theme
    /// (`ThemeManager::set_token`): the ones `tokens` no longer has are
    /// removed.
    pub fn sync_design_tokens(&mut self, tokens: &DesignTokens) {
        self.variables.retain(|name, _| !name.starts_with("--app-"));
        self.variables.extend(tokens.to_css_vars());
    }

    /// Sets or replaces variable `key` (with or without `--`) with value `val`.
    pub fn set(&mut self, key: impl Into<String>, val: impl Into<String>) {
        self.variables.insert(key.into(), val.into());
    }

    /// Returns the raw value of variable `key`, if it exists.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.variables.get(key).map(|s| s.as_str())
    }

    /// Resolves `var(name, fallback)` and returns the variable's value or the fallback.
    pub fn resolve_var<'a>(
        &'a self,
        var_expr: &'a str,
        fallback: Option<&'a str>,
    ) -> Option<&'a str> {
        let clean = var_expr
            .trim()
            .trim_start_matches("var(")
            .trim_end_matches(')');
        let mut parts = clean.splitn(2, ',');
        let key = parts.next()?.trim();
        let expr_fallback = parts.next().map(|s| s.trim());

        if let Some(val) = self.get(key) {
            Some(val)
        } else if let Some(fb) = expr_fallback {
            Some(fb)
        } else {
            fallback
        }
    }

    /// Syncs the Material Design 3 color roles into the CSS registry, along with
    /// the baseline elevation and shape tokens. Prefer
    /// [`Self::sync_design_tokens`], which covers all of the theme's tokens.
    pub fn sync_md3_scheme(&mut self, s: &DynamicScheme) {
        for (name, color) in md3_design::scheme_color_roles(s) {
            self.set(format!("--md-sys-color-{name}"), color.to_hex());
        }

        // Elevation tokens
        self.set("--md-sys-elevation-level0", "0dp");
        self.set("--md-sys-elevation-level1", "1dp");
        self.set("--md-sys-elevation-level2", "3dp");
        self.set("--md-sys-elevation-level3", "6dp");
        self.set("--md-sys-elevation-level4", "8dp");
        self.set("--md-sys-elevation-level5", "12dp");

        // Tokens de Formas (Shapes)
        self.set("--md-sys-shape-corner-none", "0dp");
        self.set("--md-sys-shape-corner-extra-small", "4dp");
        self.set("--md-sys-shape-corner-small", "8dp");
        self.set("--md-sys-shape-corner-medium", "12dp");
        self.set("--md-sys-shape-corner-large", "16dp");
        self.set("--md-sys-shape-corner-extra-large", "28dp");
        self.set("--md-sys-shape-corner-full", "9999px");
    }
}
