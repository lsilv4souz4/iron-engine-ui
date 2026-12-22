//! Handles that turn into a clear lens while they are held: only where the
//! profile asks for it, only while held, and at rest afterwards.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

#[path = "../../iron-controls/tests/support/state_contract.rs"]
mod state_contract;

use iron_components::widgets::navigation_bar::Md3NavigationBar;
use iron_components::widgets::range_slider::Md3RangeSlider;
use iron_components::widgets::slider::Md3Slider;
use iron_components::widgets::NavDestination;
use iron_controls::selection::Md3Switch;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::Widget;
use iron_engine_core::js::events::DomEvent;
use iron_engine_core::scene::PaintCommand;
use md3_design::{DesignConfig, ProfileKind};
use state_contract::Stage;

fn theme_of(kind: ProfileKind) -> ThemeManager {
    let profile = kind.profile().expect("a factory profile");
    ThemeManager::from_config(DesignConfig::default().with_profile(&profile)).expect("valid")
}

/// The clear lenses painted (glass of a bar has blur; a lens has none).
fn lenses(stage: &Stage, theme: &ThemeManager) -> usize {
    if !stage.root.requires_ordered_paint() {
        return 0;
    }
    let mut shapes = Vec::new();
    stage
        .root
        .render(stage.rect, stage.rect, theme, &mut shapes);
    let mut out = Vec::new();
    stage
        .root
        .ordered_paint(stage.rect, stage.rect, theme, &shapes, &[], false, &mut out);
    out.iter()
        .filter(|c| matches!(c, PaintCommand::Material { style, .. } if style.radius == 0.0))
        .count()
}

fn pointer(stage: &mut Stage, down: bool, at: (f32, f32)) {
    let (x, y) = at;
    stage.send(if down {
        DomEvent::pointer_down(x, y, 0)
    } else {
        DomEvent::pointer_up(x, y, 0)
    });
}

fn run(stage: &mut Stage, frames: usize) -> bool {
    (0..frames).fold(true, |_, _| stage.step())
}

fn held(make: impl Fn() -> Box<dyn Widget>) {
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let mut stage = Stage::boxed(make(), &theme);
        let r = stage.rect;
        let at = (r.x + r.width * 0.5, r.y + r.height * 0.5);
        assert_eq!(lenses(&stage, &theme), 0, "{kind:?} at rest");
        pointer(&mut stage, true, at);
        run(&mut stage, 20);
        let expected = usize::from(kind == ProfileKind::Md3Glass);
        assert_eq!(lenses(&stage, &theme), expected, "{kind:?} held");
        pointer(&mut stage, false, at);
        assert!(!run(&mut stage, 240), "{kind:?} comes to rest");
        assert_eq!(lenses(&stage, &theme), 0, "{kind:?} let go");
    }
}

#[test]
fn the_slider_handle_lifts_while_held() {
    held(|| Box::new(Md3Slider::new("Volume", 0.0, 1.0, 0.5)));
}

#[test]
fn the_range_thumb_lifts_while_held() {
    held(|| Box::new(Md3RangeSlider::new("Price", 0.0, 1.0, (0.45, 0.9))));
}

#[test]
fn the_switch_thumb_lifts_while_pressed() {
    held(|| Box::new(Md3Switch::new(false)));
}

#[test]
fn the_navigation_indicator_travels_as_a_lens() {
    let bar = || {
        Md3NavigationBar::new(
            "Main",
            ["Home", "Search", "Profile"]
                .map(|label| NavDestination::new(label, "M4 4h16v16H4z"))
                .into(),
        )
    };
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let mut stage = Stage::new(bar(), &theme);
        run(&mut stage, 5);
        assert_eq!(lenses(&stage, &theme), 0);
        let r = stage.rect;
        let at = (r.x + r.width * 0.9, r.y + r.height * 0.5);
        pointer(&mut stage, true, at);
        pointer(&mut stage, false, at);
        stage.send(DomEvent::click(at.0, at.1));
        run(&mut stage, 6);
        let expected = usize::from(kind == ProfileKind::Md3Glass);
        assert_eq!(lenses(&stage, &theme), expected, "{kind:?}");
        assert!(!run(&mut stage, 300), "{kind:?} comes to rest");
        assert_eq!(lenses(&stage, &theme), 0, "{kind:?}");
    }
}
