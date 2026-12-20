//! The "Theme editor" page. Edits the seed color, the scheme variant,
//! the contrast and the dark mode, shows the color roles of the resulting
//! scheme and exports it as Rust code, CSS variables or JSON.
//!
//! Only the public API of `iron_engine_ui::design` and `iron_engine_ui::design::color` is used,
//! so the page works in the default build (the `devtools` feature is not
//! needed). "Apply to the gallery" applies seed, variant, contrast and dark mode
//! to the running app through `MainContext`, the same path the preset
//! selector of the settings uses.

use crate::catalog::GallerySection;
use crate::demos::common::{page, wrap_row};
use crate::i18n::tr;
use crate::page::Page;
use crate::presentation::Label;
use crate::template::section;
use iron_engine_ui::core::conductor::current_main_handle;
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::design::color::{Argb, ContrastLevel, DynamicScheme, Variant};
use iron_engine_ui::design::presets::ThemePreset;
use iron_engine_ui::prelude::{untrack, Owner, Signal, TypeRole};
use iron_engine_ui::widgets::{
    ButtonVariant, DynamicView, Md3Button, Md3SegmentedButton, Md3Select, Md3Slider, Md3Switch,
    Md3TextField, SegmentedButtonMode, SegmentedButtonSegment, StateObserver,
};

/// Seed of the Material theme (`0x6750A4`), without alpha.
const DEFAULT_SEED: u32 = 0x0067_50A4;

/// Scheme variants in selector order, with their display names.
pub const VARIANTS: [(Variant, &str); 9] = [
    (Variant::TonalSpot, "Tonal spot"),
    (Variant::Neutral, "Neutral"),
    (Variant::Vibrant, "Vibrant"),
    (Variant::Expressive, "Expressive"),
    (Variant::Fidelity, "Fidelity"),
    (Variant::Content, "Content"),
    (Variant::Rainbow, "Rainbow"),
    (Variant::FruitSalad, "Fruit salad"),
    (Variant::Monochrome, "Monochrome"),
];

/// Contrast levels in selector order.
pub const CONTRASTS: [(ContrastLevel, &str); 4] = [
    (ContrastLevel::Reduced, "Reduced"),
    (ContrastLevel::Standard, "Standard"),
    (ContrastLevel::Medium, "Medium"),
    (ContrastLevel::High, "High"),
];

/// Export formats, in segment order.
pub const FORMATS: [&str; 3] = ["Rust", "CSS", "JSON"];

/// One theme configuration, as the editor holds it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemeSpec {
    /// Seed color (opaque).
    pub seed: Argb,
    /// Dynamic scheme variant.
    pub variant: Variant,
    /// Contrast level.
    pub contrast: ContrastLevel,
    /// Dark scheme.
    pub dark: bool,
}

impl ThemeSpec {
    /// The resolved color scheme of this configuration.
    pub fn scheme(&self) -> DynamicScheme {
        DynamicScheme::from_seed_variant(self.seed, self.variant, self.dark, self.contrast)
    }
}

/// Color roles of a scheme, in snake_case and Material order.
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
        "use iron_engine_ui::design::color::{{Argb, ContrastLevel, Variant}};\n\n\
         // Apply: theme.set_seed_variant(SEED, VARIANT), and the contrast in the settings.\n\
         pub const SEED: Argb = Argb(0x{:08X});\n\
         pub const VARIANT: Variant = Variant::{:?};\n\
         pub const CONTRAST: ContrastLevel = ContrastLevel::{:?};\n\
         pub const DARK: bool = {};\n",
        spec.seed.0, spec.variant, spec.contrast, spec.dark
    )
}

/// CSS custom properties (`--md-sys-color-*`) of the scheme, in a `:root` block.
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

/// The export of `format` (an index into [`FORMATS`]; unknown indices give Rust).
pub fn export_for(format: usize, spec: &ThemeSpec) -> String {
    match format {
        1 => export_css(spec),
        2 => export_json(spec),
        _ => export_rust(spec),
    }
}

/// Parses `#RRGGBB` or `RRGGBB` (case-insensitive) into an opaque color.
pub fn parse_seed(text: &str) -> Option<Argb> {
    // Only the six-digit form: `Argb::from_hex` also takes `#abc` and
    // `#AARRGGBB`, which a seed field does not offer.
    let digits = text.trim().trim_start_matches('#');
    if digits.len() != 6 {
        return None;
    }
    Argb::from_hex(digits)
}

/// Index of `variant` in [`VARIANTS`] (0 when absent).
fn variant_index(variant: Variant) -> usize {
    VARIANTS
        .iter()
        .position(|(v, _)| *v == variant)
        .unwrap_or(0)
}

/// Index of `contrast` in [`CONTRASTS`] (1, Standard, when absent).
fn contrast_index(contrast: ContrastLevel) -> usize {
    CONTRASTS
        .iter()
        .position(|(c, _)| *c == contrast)
        .unwrap_or(1)
}

/// What the preview and the export depend on: seed, variant, contrast, dark
/// mode and export format.
type Key = (u32, usize, usize, bool, usize);

/// The editor state as graph signals. Copy handles, owned by the page.
#[derive(Debug, Clone, Copy)]
struct Editor {
    /// Seed as `0xRRGGBB`.
    seed: Signal<u32>,
    /// Index into [`VARIANTS`].
    variant: Signal<usize>,
    /// Index into [`CONTRASTS`].
    contrast: Signal<usize>,
    dark: Signal<bool>,
    /// 0 keeps the values as edited; `n` is `ThemePreset::all()[n - 1]`.
    preset: Signal<usize>,
    /// Index into [`FORMATS`].
    format: Signal<usize>,
    /// Bumped when a preset changes the values, so the controls are rebuilt
    /// with the new selection. Manual edits do not bump it (no focus loss).
    rev: Signal<u32>,
}

impl Editor {
    fn new() -> Self {
        Self {
            seed: Signal::new(DEFAULT_SEED),
            variant: Signal::new(0),
            contrast: Signal::new(1),
            dark: Signal::new(false),
            preset: Signal::new(0),
            format: Signal::new(0),
            rev: Signal::new(0),
        }
    }

    fn key(self) -> Key {
        (
            self.seed.try_get().unwrap_or(DEFAULT_SEED),
            self.variant.try_get().unwrap_or(0),
            self.contrast.try_get().unwrap_or(1),
            self.dark.try_get().unwrap_or(false),
            self.format.try_get().unwrap_or(0),
        )
    }

    fn spec(self) -> ThemeSpec {
        spec_of_key(self.key())
    }
}

fn spec_of_key(key: Key) -> ThemeSpec {
    let (seed, variant, contrast, dark, _) = key;
    ThemeSpec {
        seed: Argb(0xFF00_0000 | seed),
        variant: VARIANTS.get(variant).map_or(Variant::TonalSpot, |v| v.0),
        contrast: CONTRASTS
            .get(contrast)
            .map_or(ContrastLevel::Standard, |c| c.0),
        dark,
    }
}

/// Descriptor of the "Theme editor" page in the gallery registry.
pub const PAGE: Page = Page::new("theme-editor",build_theme_editor_page,GallerySection::Foundations,"Color and theme","Theme editor","Seed, variant, contrast and dark mode, with color roles and export to Rust, CSS or JSON.","let spec = ThemeSpec { seed, variant, contrast, dark };\nlet css = export_css(&spec); // --md-sys-color-*\nlet rust = export_rust(&spec); // Variant::*");

/// Catalog factory of the "Theme editor" page.
pub fn build_theme_editor_page() -> Box<dyn Widget> {
    let owner = Owner::new();
    let editor = owner.run(Editor::new);
    let mut page = page();
    page.add_child(
        Label::new(tr(
            "Pick the seed, the variant, the contrast and the mode. The preview and the code change as you edit.",
        ))
        .with_role(TypeRole::BodyMedium),
    );
    // Controls: rebuilt only when a preset changes the values (`rev`).
    page.add_child(section(
        tr("Controls"),
        "",
        DynamicView::new(
            move || editor.rev.try_get().unwrap_or(0),
            move |_: &u32| vec![controls(editor)],
        ),
    ));
    page.add_child(section(tr("Apply"), "", apply_button(editor)));
    page.add_child(section(
        tr("Glass intensity"),
        tr("Blur, lens, light and transparency of every glass surface of the gallery at once. At zero the surfaces are opaque."),
        Md3Slider::new(tr("Glass intensity"), 0.0, 1.0, 1.0).with_on_change(|intensity| {
            if let Some(handle) = current_main_handle() {
                let _ = handle.post(move |ctx| {
                    ctx.set_glass_intensity(intensity);
                });
            }
        }),
    ));
    page.add_child(section(
        tr("Scroll edges"),
        tr("Every list and scrolling area of the gallery blurs and fades its content at an edge with more beyond it. At zero, none does."),
        Md3Slider::new(tr("Scroll edges"), 0.0, 64.0, 0.0).with_on_change(|depth| {
            if let Some(handle) = current_main_handle() {
                let _ = handle.post(move |ctx| {
                    ctx.set_scroll_edges(depth);
                });
            }
        }),
    ));
    if let Ok(group) = Md3SegmentedButton::new(
        tr("Export format"),
        FORMATS
            .iter()
            .map(|label| SegmentedButtonSegment::new(*label))
            .collect(),
        SegmentedButtonMode::Single,
    ) {
        page.add_child(section(
            tr("Export"),
            "",
            group
                .with_selected_indices(vec![0])
                .with_on_change(move |indices| {
                    if let Some(index) = indices.first() {
                        editor.format.set(*index);
                    }
                }),
        ));
    }
    // Preview and export: rebuilt whenever a value they show changes.
    page.add_child(section(
        tr("Preview and code"),
        "",
        DynamicView::new(
            move || editor.key(),
            move |key: &Key| {
                let spec = spec_of_key(*key);
                vec![
                    Box::new(preview(&spec)) as Box<dyn Widget>,
                    Box::new(export_block(&spec, key.4)) as Box<dyn Widget>,
                ]
            },
        ),
    ));
    // The page keeps the owner (and so the signals) alive; unmounting drops both.
    Box::new(StateObserver::new(page, move |_| {
        let _owned = &owner;
    }))
}

/// The controls: hex seed, variant, contrast, dark mode and preset selector.
fn controls(e: Editor) -> Box<dyn Widget> {
    let seed = untrack(|| e.seed.try_get()).unwrap_or(DEFAULT_SEED);
    let variant = untrack(|| e.variant.try_get()).unwrap_or(0);
    let contrast = untrack(|| e.contrast.try_get()).unwrap_or(1);
    let preset = untrack(|| e.preset.try_get()).unwrap_or(0);

    let mut col = FlexContainer::col();
    col.style = col.style.with_gap(12.0);

    // Preset selector: picking one sets seed, variant and contrast.
    let presets = std::iter::once(tr("Custom"))
        .chain(ThemePreset::all().iter().map(|p| p.name))
        .collect::<Vec<_>>();
    let mut preset_select = Md3Select::new(tr("Predefined theme"), presets);
    let _ = preset_select.set_selected_index(Some(preset));
    col.add_child(preset_select.with_on_change(move |selected| {
        let Some(&index) = selected.first() else {
            return;
        };
        e.preset.set(index);
        if let Some(p) = index.checked_sub(1).and_then(|k| ThemePreset::all().get(k)) {
            e.seed.set(p.seed.0 & 0x00FF_FFFF);
            e.variant.set(variant_index(p.variant));
            e.contrast.set(contrast_index(p.contrast));
            e.rev.update(|r| *r = r.wrapping_add(1));
        }
    }));

    // Seed as hex text: a valid value updates the preview at once.
    col.add_child(
        Md3TextField::new(tr("Seed color (hex)"))
            .with_value(format!("#{seed:06X}"))
            .with_on_change(move |text| {
                if let Some(color) = parse_seed(text) {
                    e.seed.set(color.0 & 0x00FF_FFFF);
                }
            }),
    );

    let variant_labels = VARIANTS
        .iter()
        .map(|(_, label)| tr(label))
        .collect::<Vec<_>>();
    let mut variant_select = Md3Select::new(tr("Variant"), variant_labels);
    let _ = variant_select.set_selected_index(Some(variant));
    col.add_child(variant_select.with_on_change(move |selected| {
        if let Some(&index) = selected.first() {
            e.variant.set(index);
        }
    }));

    if let Ok(group) = Md3SegmentedButton::new(
        tr("Contrast"),
        CONTRASTS
            .iter()
            .map(|(_, label)| SegmentedButtonSegment::new(tr(label)))
            .collect(),
        SegmentedButtonMode::Single,
    ) {
        col.add_child(
            group
                .with_selected_indices(vec![contrast])
                .with_on_change(move |indices| {
                    if let Some(index) = indices.first() {
                        e.contrast.set(*index);
                    }
                }),
        );
    }

    let mut row = FlexContainer::row();
    row.style = row
        .style
        .with_gap(12.0)
        .with_align_items(iron_engine_ui::layout::AlignItems::Center);
    row.add_child(Label::new(tr("Dark theme")).with_role(TypeRole::BodyLarge));
    // The switch writes the dark signal itself (a writable signal receives the toggles).
    row.add_child(Md3Switch::new(e.dark).with_label(tr("Dark theme")));
    col.add_child(row);

    Box::new(col)
}

/// "Apply to the gallery": applies the configuration to the running app.
fn apply_button(e: Editor) -> Md3Button {
    Md3Button::new(tr("Apply to the gallery"), ButtonVariant::Filled).with_on_click(move || {
        let spec = e.spec();
        if let Some(handle) = current_main_handle() {
            let _ = handle.post(move |ctx| {
                ctx.set_seed_variant(spec.seed, spec.variant);
                ctx.set_contrast(spec.contrast);
                ctx.set_dark_mode(spec.dark);
            });
        }
    })
}

/// The color roles of the scheme: a swatch and the name and hex of each.
fn preview(spec: &ThemeSpec) -> FlexContainer {
    let mut grid = wrap_row(12.0);
    for (name, color) in scheme_roles(&spec.scheme()) {
        let mut cell = FlexContainer::row();
        cell.style = cell
            .style
            .with_gap(8.0)
            .with_align_items(iron_engine_ui::layout::AlignItems::Center);
        cell.style.width = CssValue::Dp(300.0);
        cell.add_child(
            Label::new("■■■■")
                .with_color(color)
                .with_role(TypeRole::BodyLarge),
        );
        cell.add_child(
            Label::new(format!("{name} {}", color.to_hex())).with_role(TypeRole::BodyMedium),
        );
        grid.add_child(cell);
    }
    grid
}

/// The export of the configuration in the chosen format, one line per row.
fn export_block(spec: &ThemeSpec, format: usize) -> FlexContainer {
    let mut col = FlexContainer::col();
    col.style = col.style.with_gap(2.0);
    for line in export_for(format, spec).lines() {
        col.add_child(Label::new(line.to_owned()).with_role(TypeRole::BodyMedium));
    }
    col
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> ThemeSpec {
        ThemeSpec {
            seed: Argb(0xFF67_50A4),
            variant: Variant::TonalSpot,
            contrast: ContrastLevel::Standard,
            dark: false,
        }
    }

    #[test]
    fn exports_name_the_css_variables_and_the_rust_variant() {
        assert!(export_css(&spec()).contains("--md-sys-color-primary"));
        assert!(export_rust(&spec()).contains("Variant::"));
        assert!(export_json(&spec()).contains("\"primary\""));
        assert_eq!(export_for(0, &spec()), export_rust(&spec()));
        assert_eq!(export_for(1, &spec()), export_css(&spec()));
        assert_eq!(export_for(2, &spec()), export_json(&spec()));
    }

    #[test]
    fn hex_seed_accepts_both_forms_and_rejects_the_rest() {
        assert_eq!(parse_seed("#6750a4"), Some(Argb(0xFF67_50A4)));
        assert_eq!(parse_seed(" 1565C0 "), Some(Argb(0xFF15_65C0)));
        assert_eq!(parse_seed("#6750"), None);
        assert_eq!(parse_seed("#6750zz"), None);
        assert_eq!(parse_seed(""), None);
        assert_eq!(parse_seed("#abc"), None);
        assert_eq!(parse_seed("#FF6750A4"), None);
        assert_eq!(parse_seed("+12345"), None);
    }

    #[test]
    fn every_preset_resolves_to_a_scheme_and_indices_round_trip() {
        for preset in ThemePreset::all() {
            let spec = ThemeSpec {
                seed: preset.seed,
                variant: preset.variant,
                contrast: preset.contrast,
                dark: true,
            };
            assert_eq!(scheme_roles(&spec.scheme()).len(), 32);
        }
        for (i, (v, _)) in VARIANTS.iter().enumerate() {
            assert_eq!(variant_index(*v), i);
        }
        for (i, (c, _)) in CONTRASTS.iter().enumerate() {
            assert_eq!(contrast_index(*c), i);
        }
    }

    #[test]
    fn theme_editor_page_builds_and_exports_from_the_signals() {
        let page = build_theme_editor_page();
        assert!(!page.children().is_empty());
        let owner = Owner::new();
        let e = owner.run(Editor::new);
        assert_eq!(e.spec().seed, Argb(0xFF67_50A4));
        assert!(export_rust(&e.spec()).contains("Variant::"));
    }
}
