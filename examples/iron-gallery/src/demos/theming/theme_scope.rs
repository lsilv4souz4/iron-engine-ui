//! "Theme scope" page: `ThemeScope` gives one part of the screen
//! its own theme (dark mode, seed color, density) while the rest of the page
//! keeps the gallery theme.
//!
//! Only public API. The scoped theme is derived once per theme revision, so
//! the page does no work at rest.

use crate::catalog::GallerySection;
use crate::demos::common::{page, wrap_row};
use crate::i18n::{is_pt, tr};
use crate::page::Page;
use crate::presentation::Label;
use crate::template::{column, muted, section, Playground, GAP_SECTION};
use iron_engine_ui::core::prop::Prop;
use iron_engine_ui::design::color::Argb;
use iron_engine_ui::layout::AlignItems;
use iron_engine_ui::prelude::gpu::{
    register_press_effect, GpuPrimitiveInstance, PressEffect, PressEffectFrame, PressEffectId,
};
use iron_engine_ui::prelude::*;

pub const PAGE: Page = Page::new(
    "theme_scope",
    build_theme_scope_demo,
    GallerySection::Foundations,
    "Color and theme",
    "Theme scope",
    "ThemeScope gives a part of the screen another seed, dark mode or density, with the local theme.",
    "let panel = ThemeScope::new(\n    ThemeOverride::dark()\n        .with_seed(Argb::from_rgb(0x00, 0x6A, 0x60))\n        .with_density(UiDensity::Compact),\n    content,\n);\n// Reactive: only the scope is rebuilt when the signal changes.\nlet live = ThemeScope::new(\n    Prop::derived(move || ThemeOverride::default().with_dark(dark.get())),\n    content,\n);",
)
.with_playground(build_theme_scope_playground);

/// Seeds offered by the playground: label, color and its Rust literal.
const SEEDS: [(&str, Argb, &str); 4] = [
    ("Inherited", Argb::from_rgb(0, 0, 0), ""),
    (
        "Teal",
        Argb::from_rgb(0x00, 0x6A, 0x60),
        "Argb::from_rgb(0x00, 0x6A, 0x60)",
    ),
    (
        "Orange",
        Argb::from_rgb(0xC2, 0x5E, 0x00),
        "Argb::from_rgb(0xC2, 0x5E, 0x00)",
    ),
    (
        "Magenta",
        Argb::from_rgb(0xA0, 0x2C, 0x7A),
        "Argb::from_rgb(0xA0, 0x2C, 0x7A)",
    ),
];
const SEED_NAMES: [&str; 4] = ["Inherited", "Teal", "Orange", "Magenta"];
const DARK_MODES: [&str; 3] = ["Inherited mode", "Light", "Dark"];
const DENSITIES: [&str; 3] = ["Inherited", "Compact", "Comfortable"];

/// The override for the playground choices.
fn override_of(seed: usize, dark: usize, density: usize) -> ThemeOverride {
    let mut changes = ThemeOverride::new();
    if let Some((_, color, _)) = SEEDS.get(seed).filter(|_| seed > 0) {
        changes = changes.with_seed(*color);
    }
    match dark {
        1 => changes = changes.with_dark(false),
        2 => changes = changes.with_dark(true),
        _ => {}
    }
    match density {
        1 => changes = changes.with_density(UiDensity::Compact),
        2 => changes = changes.with_density(UiDensity::Comfortable),
        _ => {}
    }
    changes
}

/// A small screen fragment: title, text, buttons, chips and a switch on a
/// themed card, so every color role shows the scope's theme.
fn sample(title: &str) -> Md3Card {
    let mut style = FlexDivStyle::col()
        .with_padding_all(16.0)
        // 20 dp between the rows of controls, so each keeps its 48 dp touch
        // area in the compact scope too (32 dp buttons over 24 dp chips).
        .with_gap(20.0)
        .with_width(CssValue::Dp(300.0));
    style.max_width = CssValue::Percent(100.0);
    let mut card = Md3Card::new(CardVariant::Filled)
        .with_color_role(iron_engine_ui::design::ColorRole::SurfaceContainer)
        .with_style(
            iron_engine_ui::design::app_style::StyleOverride::NONE
                .radii(iron_engine_ui::design::tokens::CornerRadius4::all(16.0)),
        )
        .with_hover_lift(false)
        .with_layout_style(style);
    card.add_child(Label::new(title).with_role(TypeRole::TitleMedium));
    card.add_child(
        Label::new(tr(
            "The color roles come from the theme in effect in this scope.",
        ))
        .with_role(TypeRole::BodyMedium)
        .with_color_role(iron_engine_ui::design::ColorRole::OnSurfaceVariant),
    );
    let mut buttons = wrap_row(8.0);
    // The same fragment shows under several themes: each name says which.
    buttons.add_child(
        Md3Button::new(tr("Save"), ButtonVariant::Filled).with_accessible_label(if is_pt() {
            format!("Salvar em {title}")
        } else {
            format!("Save in {title}")
        }),
    );
    buttons.add_child(
        Md3Button::new(tr("Discard"), ButtonVariant::Outlined).with_accessible_label(if is_pt() {
            format!("Descartar em {title}")
        } else {
            format!("Discard in {title}")
        }),
    );
    card.add_child(buttons);
    let mut chips = wrap_row(8.0);
    chips.add_child(
        Md3Chip::assist(tr("Assist")).with_accessible_label(if is_pt() {
            format!("Assistente em {title}")
        } else {
            format!("Assist in {title}")
        }),
    );
    chips.add_child(
        Md3Chip::filter(tr("Filter"))
            .selected()
            .with_accessible_label(if is_pt() {
                format!("Filtro em {title}")
            } else {
                format!("Filter in {title}")
            }),
    );
    card.add_child(chips);
    // The library's switch row (text and switch, one 56 dp target).
    card.add_child(
        Md3Switch::new(Signal::new(true))
            .with_label(if is_pt() {
                format!("Ativo em {title}")
            } else {
                format!("On in {title}")
            })
            .as_row(),
    );
    card
}

/// Playground: seed, scheme and density of one scoped fragment.
pub fn build_theme_scope_playground() -> Box<dyn Widget> {
    let seed = Signal::new(1usize);
    let dark = Signal::new(2usize);
    let density = Signal::new(0usize);
    let key = move || {
        (
            seed.try_get().unwrap_or(0),
            dark.try_get().unwrap_or(0),
            density.try_get().unwrap_or(0),
        )
    };
    Playground::new(key, |&(seed, dark, density)| {
        Box::new(ThemeScope::new(
            override_of(seed, dark, density),
            sample(tr("Themed scope")),
        ))
    })
    .select(tr("Seed"), &SEED_NAMES.map(tr), seed)
    .select(tr("Scheme"), &DARK_MODES.map(tr), dark)
    .select(tr("Density"), &DENSITIES.map(tr), density)
    .code(move || {
        let (seed, dark, density) = key();
        let mut code = String::from("let changes = ThemeOverride::new()");
        if let Some((_, _, literal)) = SEEDS.get(seed).filter(|_| seed > 0) {
            code.push_str(&format!("\n    .with_seed({literal})"));
        }
        match dark {
            1 => code.push_str("\n    .with_dark(false)"),
            2 => code.push_str("\n    .with_dark(true)"),
            _ => {}
        }
        match density {
            1 => code.push_str("\n    .with_density(UiDensity::Compact)"),
            2 => code.push_str("\n    .with_density(UiDensity::Comfortable)"),
            _ => {}
        }
        code.push_str(";\nlet panel = ThemeScope::new(changes, content);");
        code
    })
    .build()
}

fn side_by_side_section() -> FlexContainer {
    let mut row = wrap_row(16.0);
    row.style.align_items = Some(AlignItems::FlexStart);
    row.add_child(sample(tr("Gallery theme")));
    row.add_child(crate::demos::common::within_line(ThemeScope::new(
        ThemeOverride::dark().with_seed(Argb::from_rgb(0x00, 0x6A, 0x60)),
        sample(tr("Dark, teal")),
    )));
    row.add_child(crate::demos::common::within_line(ThemeScope::new(
        ThemeOverride::new()
            .with_seed(Argb::from_rgb(0xC2, 0x5E, 0x00))
            .with_density(UiDensity::Compact),
        sample(tr("Orange, compact")),
    )));
    section(
        tr("Three themes on the same screen"),
        tr("The first card follows the gallery; the other two are each inside a ThemeScope."),
        row,
    )
}

fn reactive_section() -> FlexContainer {
    let dark = Signal::new(true);
    let mut col = column(GAP_SECTION);
    let mut toggle = wrap_row(12.0);
    toggle.style.align_items = Some(AlignItems::Center);
    let mut switch = Md3Switch::new(dark);
    switch.label = Some(tr("Dark scope").to_owned());
    toggle.add_child(switch);
    toggle.add_child(Label::new(tr("Dark scope")));
    col.add_child(toggle);
    col.add_child(ThemeScope::new(
        Prop::derived(move || ThemeOverride::new().with_dark(dark.try_get().unwrap_or(true))),
        sample(tr("Bound to a signal")),
    ));
    col.add_child(muted(
        tr("The switch rebuilds the layout and paint of the scope only; the derived theme stays cached until the window theme changes."),
        TypeRole::BodySmall,
    ));
    section(
        tr("Reactive"),
        tr("ThemeScope accepts a Prop: a signal changes the scope's theme without rebuilding the page."),
        col,
    )
}

thread_local! {
    /// The demo's own press painter, registered once per UI thread (a
    /// registration lives as long as the thread, so a page rebuild must
    /// not register it again).
    static GLOW: PressEffectId = register_press_effect(
        std::rc::Rc::new(|frame: &PressEffectFrame<'_>, out: &mut Vec<GpuPrimitiveInstance>| {
            // A border-less glow that fills the component as the press grows.
            let mut color = frame.color;
            color[3] *= 0.35 + 0.65 * frame.progress;
            out.push(GpuPrimitiveInstance {
                bounds: frame.rect.to_array(),
                clip_bounds: frame.clip.to_array(),
                corner_radii: frame.radii,
                bg_color: color,
                ..Default::default()
            });
        }),
    );
}

/// The same buttons under each press effect, each in its own scope.
fn press_effect_section() -> FlexContainer {
    let glow = GLOW.with(|id| *id);
    let mut row = wrap_row(16.0);
    row.style.align_items = Some(AlignItems::Center);
    for (name, effect) in [
        (tr("Ripple"), PressEffect::Ripple),
        (tr("Highlight"), PressEffect::Highlight),
        (tr("None"), PressEffect::None),
        (tr("Custom painter"), PressEffect::Custom(glow)),
    ] {
        row.add_child(ThemeScope::new(
            ThemeOverride::new()
                .with_ripple(iron_engine_ui::design::tokens::RipplePatch::NONE.effect(effect)),
            Md3Button::new(name, ButtonVariant::Tonal),
        ));
    }
    section(
        tr("Press effect"),
        tr("PressEffect in the theme, a ThemeScope or one control: the Material wave, a flat highlight, nothing, or a painter registered by the app. Press each button."),
        row,
    )
}

/// Example tab of the page.
pub fn build_theme_scope_demo() -> Box<dyn Widget> {
    let mut col = page();
    col.add_child(side_by_side_section());
    col.add_child(reactive_section());
    col.add_child(press_effect_section());
    Box::new(col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn the_glow_painter_is_registered_once_and_resolves() {
        use iron_engine_ui::prelude::gpu::press_effect_painter;
        let first = GLOW.with(|id| *id);
        let _page = build_theme_scope_demo();
        assert_eq!(GLOW.with(|id| *id), first, "a rebuild keeps the same id");
        assert!(press_effect_painter(first).is_some());
    }

    #[test]
    fn scoped_samples_are_drawn_and_the_override_matches_the_choice() {
        let mut root = build_theme_scope_demo();
        let mut f = Frame::default();
        f.draw(&mut root);
        assert!(f.text.iter().any(|t| t.text == "Dark, teal"));
        assert!(f.text.iter().any(|t| t.text == "Bound to a signal"));
        let app = ThemeManager::default();
        let derived = app.derive(&override_of(1, 2, 1));
        assert!(derived.is_dark() && !app.is_dark());
        assert_eq!(derived.ui_metrics().density(), UiDensity::Compact);
        assert!(override_of(0, 0, 0).is_empty());
    }
}
