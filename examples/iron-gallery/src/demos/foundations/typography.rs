//! "Typography" page: type scale in the theme's family (built-in Geist or
//! Roboto), switches for the family and optical sizing, and a ramp of sizes
//! 10→57 px with the tracking and weight applied to each one.
//!
//! The switches change the host theme (`MainContext::set_font_settings`):
//! the whole gallery uses the chosen family. Nothing runs at rest.

use crate::catalog::GallerySection;
use crate::demos::common::wrap_row;
use crate::i18n::{is_pt, tr};
use crate::page::Page;
use crate::template::{section, Playground};
use iron_engine_ui::design::tokens::TypographyScale;
use iron_engine_ui::prelude::*;

/// Sizes of the ramp, in logical px.
pub const RAMP: [u32; 15] = [10, 11, 12, 13, 14, 16, 17, 20, 22, 24, 28, 32, 36, 45, 57];

fn no_host() -> String {
    tr("No host: run the gallery as an app or in the browser.").to_owned()
}

fn describe(settings: &FontSettings) -> String {
    let family = match &settings.family {
        FontFamily::Geist => "Geist".to_owned(),
        FontFamily::Roboto => "Roboto".to_owned(),
        FontFamily::Named(name) => name.clone(),
    };
    if is_pt() {
        format!(
            "Família: {family} · peso base {} · dimensionamento óptico {}",
            settings.weight,
            if settings.optical.enabled {
                "ligado"
            } else {
                "desligado"
            }
        )
    } else {
        format!(
            "Family: {family} · base weight {} · optical sizing {}",
            settings.weight,
            if settings.optical.enabled {
                "on"
            } else {
                "off"
            }
        )
    }
}

/// Applies `change` to the host theme's font settings and reports the result.
fn change_fonts(status: Signal<String>, change: fn(&mut FontSettings)) {
    let Some(main) = current_main_handle() else {
        status.set(no_host());
        return;
    };
    let _ = main.post(move |ctx: &mut dyn MainContext| {
        let mut settings = ctx.theme().font_settings().clone();
        change(&mut settings);
        ctx.set_font_settings(settings.clone());
        status.set(describe(&settings));
    });
}

fn ramp_line(size: u32) -> String {
    let optical = OpticalSizing::default();
    let px = size as f32;
    if is_pt() {
        format!(
            "{size} px · tracking {:+.4} em · peso {:+.0}",
            optical.tracking_em(px),
            optical.weight_delta(px)
        )
    } else {
        format!(
            "{size} px · tracking {:+.4} em · weight {:+.0}",
            optical.tracking_em(px),
            optical.weight_delta(px)
        )
    }
}

/// The 15 roles of the Material 3 type scale with their display names.
pub fn scale_lines() -> [(&'static str, TypeRole); 15] {
    let names = [
        "Display large",
        "Display medium",
        "Display small",
        "Headline large",
        "Headline medium",
        "Headline small",
        "Title large",
        "Title medium",
        "Title small",
        "Body large",
        "Body medium",
        "Body small",
        "Label large",
        "Label medium",
        "Label small",
    ];
    let mut lines = [("", TypeRole::BodyLarge); 15];
    for (i, line) in lines.iter_mut().enumerate() {
        *line = (names[i], TypeRole::ALL[i]);
    }
    lines
}

fn scale_label(name: &str, role: TypeRole) -> String {
    let token = role.token(&TypographyScale::default());
    if is_pt() {
        format!(
            "{name} · {} px · peso {}",
            token.font_size, token.font_weight
        )
    } else {
        format!(
            "{name} · {} px · weight {}",
            token.font_size, token.font_weight
        )
    }
}

pub const PAGE: Page = Page::new("typography",build_typography_demo,GallerySection::Foundations,"Typography and text","Typography","Built-in Geist and Roboto, variable weight and optical sizing, with a scale from 10 to 57 px.","let config = DesignConfig::default()\n    .with_font_family(FontFamily::Roboto)\n    .with_optical_sizing(OpticalSizing::disabled());\nlet theme = ThemeManager::from_config(config)?;\n// at run time, in a MainHandle job:\n// ctx.set_font_settings(settings);").with_playground(build_typography_playground);

/// Playground of the scale: the type role picked in the selector.
pub fn build_typography_playground() -> Box<dyn Widget> {
    let role = Signal::new(0usize);
    let key = move || role.try_get().unwrap_or(0);
    let names = scale_lines().map(|(name, _)| name);
    Playground::new(key, |&index| {
        let role = TypeRole::ALL.get(index).copied().unwrap_or(TypeRole::BodyLarge);
        Box::new(Md3Text::new(tr("Hamburgefonstiv 0123")).with_role(role))
    })
    .select(tr("Role"), &names, role)
    .code(move || {
        let index = key();
        let name = scale_lines().get(index).map_or("", |line| line.0);
        format!(
            "let text = Md3Text::new(\"Hamburgefonstiv 0123\").with_role(TypeRole::ALL[{index}]); // {name}"
        )
    })
    .build()
}

pub fn build_typography_demo() -> Box<dyn Widget> {
    let owner = Owner::new();
    let status = owner.run(|| Signal::new(describe(&FontSettings::default())));

    let mut root = FlexContainer::col();
    root.style.gap_row = CssValue::Dp(12.0);
    root.style.flex_shrink = 0.0;
    root.add_child(Md3Text::new(tr(
        "Geist Sans (default) and Roboto are built into the engine as variable fonts. The weight goes to the wght axis (no synthetic bold), and optical sizing, as in Apple's SF, opens the spacing at small sizes and tightens it at large ones, with a small weight adjustment.",
    )));

    let mut controls = wrap_row(8.0);
    controls.add_child(
        Md3Button::new("Geist", ButtonVariant::Tonal)
            .with_on_click(move || change_fonts(status, |s| s.family = FontFamily::Geist)),
    );
    controls.add_child(
        Md3Button::new("Roboto", ButtonVariant::Tonal)
            .with_on_click(move || change_fonts(status, |s| s.family = FontFamily::Roboto)),
    );
    controls.add_child(
        Md3Button::new(tr("Toggle optical sizing"), ButtonVariant::Outlined).with_on_click(
            move || change_fonts(status, |s| s.optical.enabled = !s.optical.enabled),
        ),
    );
    root.add_child(section(tr("Family and sizing"), "", controls));
    root.add_child(Md3Text::new(status));

    let mut scale = FlexContainer::col();
    scale.style.gap_row = CssValue::Dp(12.0);
    // Each line uses its role, so the weight of the type scale
    // (400 or 500) reaches the wght axis, shifted by the theme base weight.
    for (name, role) in scale_lines() {
        scale.add_child(Md3Text::new(scale_label(name, role)).with_role(role));
    }
    root.add_child(section(tr("Type scale (Material 3)"), "", scale));

    let mut ramp = FlexContainer::col();
    ramp.style.gap_row = CssValue::Dp(12.0);
    for size in RAMP {
        let optical = OpticalSizing::default();
        let line_height = (size as f32 * optical.line_height(size as f32)).ceil();
        ramp.add_child(Md3Text::new(ramp_line(size)).with_font_size(13, 18.0));
        ramp.add_child(Md3Text::new(tr("Hamburgefonstiv 0123")).with_font_size(size, line_height));
    }
    root.add_child(section(tr("Size ramp 10→57 px"), "", ramp));

    // The page keeps the owner (and its signal) alive; unmounting drops it.
    Box::new(StateObserver::new(root, move |_| {
        let _owned = &owner;
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typography_playground_builds_and_lays_out() {
        let mut root = build_typography_playground();
        let mut frame = crate::demos::common::test_frame::Frame::default();
        frame.draw(&mut root);
        assert!(frame.text.iter().any(|t| t.text == "Properties"));
    }

    /// The scale lines reach the renderer with their role's weight.
    #[test]
    fn scale_lines_draw_with_the_weight_of_each_role() {
        use iron_engine_ui::{core::widget::RenderOutput, layout::LayoutEngine};
        use std::collections::HashMap;
        let mut root = build_typography_demo();
        let mut engine = LayoutEngine::new();
        let (mut p, mut text, mut overlay, mut overlay_text, mut hits, mut boxes) = (
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            HashMap::new(),
        );
        render_widget_tree(
            &mut root,
            &mut engine,
            &CssContext::new(1600.0, 4000.0),
            &ThemeManager::default(),
            1600.0,
            4000.0,
            &mut RenderOutput::new(
                &mut p,
                &mut text,
                &mut overlay,
                &mut overlay_text,
                &mut hits,
                &mut boxes,
            ),
        );
        for (name, role) in scale_lines() {
            let label = scale_label(name, role);
            let token = role.token(&TypographyScale::default());
            let command = text.iter().find(|c| c.text == label.as_str());
            assert!(command.is_some(), "{label}");
            if let Some(command) = command {
                assert_eq!(command.size_pt, token.font_size as u32, "{label}");
                let expected = if token.font_weight == 400 {
                    0
                } else {
                    token.font_weight
                };
                assert_eq!(command.weight, expected, "{label}");
            }
        }
    }

    #[test]
    fn ramp_lines_show_looser_small_and_tighter_display_tracking() {
        assert!(ramp_line(10).contains("tracking +0.01"));
        assert!(ramp_line(57).contains("tracking -0.02"));
        assert!(describe(&FontSettings::default()).contains("Geist"));
        assert_eq!(
            scale_label("Title medium", TypeRole::TitleMedium),
            "Title medium · 16 px · weight 500"
        );
    }
}
