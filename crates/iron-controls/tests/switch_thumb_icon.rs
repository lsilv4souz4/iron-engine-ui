//! Thumb icons of `Md3Switch`: a 16 dp icon in a 24 dp thumb in both
//! states, coloured from the state, with the accessibility node unchanged.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use iron_controls::selection::Md3Switch;
use iron_controls::widget_kit::expressive_support::with_opacity;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{TextDrawCommand, Widget};
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::testing::render;
use md3_design::color::Argb;
use md3_icons::Md3IconPaths;

/// Primitives and text of a settled switch, and its box.
fn painted(
    switch: Md3Switch,
) -> (
    Vec<GpuPrimitiveInstance>,
    Vec<TextDrawCommand>,
    LayoutRect,
    Box<dyn Widget>,
) {
    let theme = ThemeManager::default();
    let id = switch.id();
    let mut root: Box<dyn Widget> = Box::new(switch);
    let frame = render(&mut root, &theme);
    let rect = *frame.boxes.get(&id).expect("laid out");
    let mut text = Vec::new();
    root.render_text(rect, rect, &theme, &mut text);
    (frame.primitives, text, rect, root)
}

/// The square, round primitive of the thumb.
fn thumb(primitives: &[GpuPrimitiveInstance]) -> [f32; 4] {
    primitives
        .iter()
        .map(|p| p.bounds)
        .find(|b| b[2] == b[3] && (b[2] == 16.0 || b[2] == 24.0))
        .expect("the thumb")
}

fn icon(text: &[TextDrawCommand]) -> Option<&TextDrawCommand> {
    text.iter().find(|c| c.icon_path.is_some())
}

fn color(argb: Argb) -> [f32; 4] {
    argb.to_linear_f32_rgba()
}

#[test]
fn a_selected_icon_draws_in_a_24_dp_thumb() {
    let s = *ThemeManager::default().scheme();
    let (primitives, text, _, _) =
        painted(Md3Switch::new(true).with_selected_thumb_icon(Md3IconPaths::CHECK));
    let t = thumb(&primitives);
    assert_eq!((t[2], t[3]), (24.0, 24.0));
    let icon = icon(&text).expect("the thumb icon");
    assert_eq!(icon.icon_path, Some(Md3IconPaths::CHECK));
    assert_eq!(icon.size_pt, 16);
    assert_eq!(
        (icon.x, icon.baseline_y),
        (t[0] + 4.0, t[1] + 4.0),
        "centred"
    );
    assert_eq!(icon.color, color(s.on_primary_container));
}

#[test]
fn the_unselected_icon_and_thumb() {
    let s = *ThemeManager::default().scheme();
    let switch = Md3Switch::new(false)
        .with_selected_thumb_icon(Md3IconPaths::CHECK)
        .with_thumb_icon(Md3IconPaths::CLOSE);
    let (primitives, text, _, _) = painted(switch);
    let t = thumb(&primitives);
    assert_eq!(t[2], 24.0, "24 dp also when not selected");
    let icon = icon(&text).expect("the thumb icon");
    assert_eq!(icon.icon_path, Some(Md3IconPaths::CLOSE));
    assert_eq!(icon.color, color(s.surface_container_highest));
}

#[test]
fn only_a_selected_icon_keeps_the_24_dp_thumb_and_draws_no_icon_when_off() {
    let (primitives, text, _, _) =
        painted(Md3Switch::new(false).with_selected_thumb_icon(Md3IconPaths::CHECK));
    assert_eq!(thumb(&primitives)[2], 24.0);
    assert!(icon(&text).is_none());
}

/// `with_thumb_icon` alone is the icon of both states, like `with_icon` on
/// the other controls; `with_selected_thumb_icon` replaces it while
/// selected.
#[test]
fn the_thumb_icon_alone_draws_in_both_states() {
    for selected in [false, true] {
        let (_, text, _, _) =
            painted(Md3Switch::new(selected).with_thumb_icon(Md3IconPaths::CLOSE));
        let icon = icon(&text).expect("the thumb icon");
        assert_eq!(icon.icon_path, Some(Md3IconPaths::CLOSE), "{selected}");
    }
    let both = Md3Switch::new(true)
        .with_thumb_icon(Md3IconPaths::CLOSE)
        .with_selected_thumb_icon(Md3IconPaths::CHECK);
    assert_eq!(both.thumb_icon_for(true), Some(Md3IconPaths::CHECK));
    assert_eq!(both.thumb_icon_for(false), Some(Md3IconPaths::CLOSE));
}

#[test]
fn without_icons_the_thumb_is_16_dp_off_and_24_dp_on() {
    let (off, text, _, _) = painted(Md3Switch::new(false));
    assert_eq!(thumb(&off)[2], 16.0);
    assert!(icon(&text).is_none());
    let (on, _, _, _) = painted(Md3Switch::new(true));
    assert_eq!(thumb(&on)[2], 24.0);
}

#[test]
fn disabled_icons_fade() {
    let s = *ThemeManager::default().scheme();
    let on = Md3Switch::new(true)
        .with_disabled(true)
        .with_selected_thumb_icon(Md3IconPaths::CHECK);
    assert_eq!(on.thumb_icon_color(&s), with_opacity(s.on_surface, 0.38));
    let off = Md3Switch::new(false)
        .with_disabled(true)
        .with_thumb_icon(Md3IconPaths::CLOSE);
    assert_eq!(
        off.thumb_icon_color(&s),
        with_opacity(s.surface_container_highest, 0.38)
    );
}

#[test]
fn the_accessibility_node_ignores_the_icons() {
    let rect = LayoutRect::new(0.0, 0.0, 52.0, 32.0);
    let plain = Md3Switch::new(true).with_label("Wi-Fi");
    let iconed = plain
        .clone()
        .with_selected_thumb_icon(Md3IconPaths::CHECK)
        .with_thumb_icon(Md3IconPaths::CLOSE);
    let a = plain.accessibility_node(rect).expect("node");
    let b = iconed.accessibility_node(rect).expect("node");
    assert_eq!(format!("{a:?}"), format!("{b:?}"));
}
