//! Theme export (theme editor): the same scheme as Rust code,
//! CSS variables or JSON. Pure functions, no state.

use md3_design::color::{Argb, ContrastLevel, DynamicScheme, Variant};

/// Configuration edited in the theme editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemeSpec {
    /// Seed color.
    pub seed: Argb,
    /// Dynamic scheme variant.
    pub variant: Variant,
    /// Contrast level.
    pub contrast: ContrastLevel,
    /// Dark theme.
    pub dark: bool,
}

impl ThemeSpec {
    /// Resolved scheme for this configuration.
    pub fn scheme(&self) -> DynamicScheme {
        DynamicScheme::from_seed_variant(self.seed, self.variant, self.dark, self.contrast)
    }
}

/// Scheme color roles, with the name in snake_case, in M3 order.
pub fn scheme_roles(s: &DynamicScheme) -> Vec<(&'static str, Argb)> {
    vec![
        ("primary", s.primary),
        ("on_primary", s.on_primary),
        ("primary_container", s.primary_container),
        ("on_primary_container", s.on_primary_container),
        ("secondary", s.secondary),
        ("on_secondary", s.on_secondary),
        ("secondary_container", s.secondary_container),
        ("on_secondary_container", s.on_secondary_container),
        ("tertiary", s.tertiary),
        ("on_tertiary", s.on_tertiary),
        ("tertiary_container", s.tertiary_container),
        ("on_tertiary_container", s.on_tertiary_container),
        ("error", s.error),
        ("on_error", s.on_error),
        ("error_container", s.error_container),
        ("on_error_container", s.on_error_container),
        ("surface", s.surface),
        ("on_surface", s.on_surface),
        ("surface_variant", s.surface_variant),
        ("on_surface_variant", s.on_surface_variant),
        ("surface_container_lowest", s.surface_container_lowest),
        ("surface_container_low", s.surface_container_low),
        ("surface_container", s.surface_container),
        ("surface_container_high", s.surface_container_high),
        ("surface_container_highest", s.surface_container_highest),
        ("inverse_surface", s.inverse_surface),
        ("inverse_on_surface", s.inverse_on_surface),
        ("inverse_primary", s.inverse_primary),
        ("outline", s.outline),
        ("outline_variant", s.outline_variant),
        ("shadow", s.shadow),
        ("scrim", s.scrim),
    ]
}

/// Rust code that reproduces the configuration.
pub fn export_rust(spec: &ThemeSpec) -> String {
    format!(
        "// md3_design::color is also iron_engine_ui::design::color.\nuse md3_design::color::{{Argb, ContrastLevel, Variant}};\n\n\
         // Apply: theme.set_seed_variant(SEED, VARIANT) and the contrast in the settings.\n\
         pub const SEED: Argb = Argb(0x{:08X});\n\
         pub const VARIANT: Variant = Variant::{:?};\n\
         pub const CONTRAST: ContrastLevel = ContrastLevel::{:?};\n\
         pub const DARK: bool = {};\n",
        spec.seed.0, spec.variant, spec.contrast, spec.dark
    )
}

/// CSS variables (`--md-sys-color-*`) of the scheme, in a `:root` block.
pub fn export_css(spec: &ThemeSpec) -> String {
    let mut out = String::from(":root {\n");
    for (name, color) in scheme_roles(&spec.scheme()) {
        out.push_str(&format!(
            "  --md-sys-color-{}: {};\n",
            name.replace('_', "-"),
            color.to_hex()
        ));
    }
    out.push_str("}\n");
    out
}

/// JSON with the configuration and the color roles.
pub fn export_json(spec: &ThemeSpec) -> String {
    let roles: Vec<String> = scheme_roles(&spec.scheme())
        .into_iter()
        .map(|(name, color)| format!("    \"{name}\": \"{}\"", color.to_hex()))
        .collect();
    format!(
        "{{\n  \"seed\": \"{}\",\n  \"variant\": \"{:?}\",\n  \"contrast\": \"{:?}\",\n  \"dark\": {},\n  \"colors\": {{\n{}\n  }}\n}}\n",
        spec.seed.to_hex(),
        spec.variant,
        spec.contrast,
        spec.dark,
        roles.join(",\n")
    )
}
