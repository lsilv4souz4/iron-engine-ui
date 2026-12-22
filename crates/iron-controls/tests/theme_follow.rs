//! A mounted status bar and inline alert follow a change of the visual
//! profile: laid out again under another theme they come out as a fresh
//! instance laid out directly with it, and back under the first theme they
//! come out as the first picture.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use iron_controls::actions::{ButtonVariant, Md3Button};
use iron_controls::inline_alert::{Md3InlineAlert, Severity};
use iron_controls::status_bar::{Md3StatusBar, StatusItem};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::Widget;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::testing::render;
use md3_design::{DesignConfig, VisualProfile};

/// Primitives and boxes of one frame (the boxes without the widget ids, in
/// a stable order).
fn picture(
    root: &mut Box<dyn Widget>,
    theme: &ThemeManager,
) -> (Vec<GpuPrimitiveInstance>, Vec<[f32; 4]>) {
    let rendered = render(root, theme);
    let mut boxes: Vec<[f32; 4]> = rendered
        .boxes
        .values()
        .map(|r| [r.x, r.y, r.width, r.height])
        .collect();
    boxes.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    (rendered.primitives, boxes)
}

fn follows_the_theme(make: &dyn Fn() -> Box<dyn Widget>) {
    let default = ThemeManager::default();
    let crisp = ThemeManager::from_config(
        DesignConfig::default().with_profile(&VisualProfile::md3_crisp()),
    )
    .expect("valid");

    let mut mounted = make();
    let first = picture(&mut mounted, &default);
    let to_crisp = picture(&mut mounted, &crisp);
    let fresh_crisp = picture(&mut make(), &crisp);
    assert_eq!(to_crisp.1, fresh_crisp.1, "boxes under the crisp theme");
    assert_eq!(
        to_crisp.0, fresh_crisp.0,
        "primitives under the crisp theme"
    );
    assert_ne!(first.1, to_crisp.1, "the profiles differ in size");
    let back = picture(&mut mounted, &default);
    assert_eq!(back.1, first.1, "boxes back under the default theme");
    assert_eq!(back.0, first.0, "primitives back under the default theme");
}

#[test]
fn the_status_bar_follows_a_change_of_profile() {
    follows_the_theme(&|| {
        Box::new(
            Md3StatusBar::new()
                .with_leading(StatusItem::icon_with_text("info", "Ready"))
                .with_leading(StatusItem::icon("info"))
                .with_center(StatusItem::progress(0.4))
                .with_trailing(StatusItem::button("UTF-8", || {}))
                .with_trailing(StatusItem::text("Ln 1"))
                .with_separators(true),
        )
    });
}

#[test]
fn the_inline_alert_follows_a_change_of_profile() {
    follows_the_theme(&|| {
        Box::new(
            Md3InlineAlert::new(Severity::Warning, "Check the input before saving.")
                .with_title("Heads up")
                .with_closable(true)
                .with_actions(vec![
                    Box::new(Md3Button::new("Fix", ButtonVariant::Text)),
                    Box::new(Md3Button::new("Ignore", ButtonVariant::Text)),
                ]),
        )
    });
}
