//! Theme guide: seed color with `DesignConfig`, presets (`ThemePreset`) and `ThemeManager`.
//!
//! cargo run -p iron-engine-ui --example guide_theme
use iron_engine_ui::design::ThemePreset;
use iron_engine_ui::prelude::*;
use md3_design::color::Argb;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Custom seed color: the whole tonal scheme is derived from it.
    let config = DesignConfig::material3().with_seed(Argb::from_rgb(0x00, 0x66, 0x88));
    let mut theme = ThemeManager::from_config(config)?;

    // Preset by identifier; `apply` sets the seed, variant and contrast.
    if let Some(preset) = ThemePreset::all().first() {
        preset.apply(&mut theme);
    }

    // Lists the available presets.
    let names: Vec<String> = ThemePreset::all()
        .iter()
        .map(|p| format!("{} ({})", p.name, p.id))
        .collect();

    let page = FlexContainer::col()
        .with_child(Md3Text::new("Theme with a custom seed color"))
        .with_child(Md3Button::new("Primary action", ButtonVariant::Filled))
        .with_child(Md3Select::new("Presets", names));

    WinitApp::new("Guide: theme", 800, 600)
        .with_theme(theme)
        .with_root(Md3ScrollView::new(page))
        .run()
}
