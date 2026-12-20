//! A window filled with a material of the system instead of a solid color.
//!
//! ```text
//! cargo run -p iron-engine-ui --example window_material -- blurred dark
//! ```
//!
//! Words: `solid`, `wallpaper` (the default), `strong` or `blurred`; `dark`;
//! `glass` adds a glass panel; `wgpu` draws with wgpu.
use iron_engine_ui::design::glass::GlassVariant;
use iron_engine_ui::platform::WindowMaterial;
use iron_engine_ui::prelude::*;
use iron_engine_ui::window::GraphicsApi;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let has = |word: &str| words.iter().any(|w| w == word);
    let material = if has("solid") {
        WindowMaterial::Solid
    } else if has("strong") {
        WindowMaterial::WallpaperStrong
    } else if has("blurred") {
        WindowMaterial::Blurred
    } else {
        WindowMaterial::Wallpaper
    };

    let mut root = FlexContainer::new(FlexDivStyle::col().with_gap(16.0).with_padding_all(24.0))
        .with_child(Md3Text::new("What is behind this window shows through it."))
        .with_child(Md3Button::new("Filled", ButtonVariant::Filled))
        .with_child(Md3Button::new("Outlined", ButtonVariant::Outlined))
        .with_child(
            Md3Card::new(CardVariant::Filled)
                .with_child(Md3Text::new("A card keeps its own surface")),
        );
    if has("glass") {
        root = root.with_child(Md3Material::glass(
            GlassVariant::Regular,
            Md3Text::new("Glass over the window"),
        ));
    }

    let mut app = WinitApp::new("Iron Engine UI · window material", 560, 400)
        .with_window_material(material)
        .with_theme(ThemeManager::from_config(
            DesignConfig::default().with_dark(has("dark")),
        )?)
        .with_root(root);
    if has("wgpu") {
        app = app.with_graphics_api(GraphicsApi::Wgpu);
    }
    app.run()
}
