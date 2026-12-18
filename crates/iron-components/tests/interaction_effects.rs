//! The press ripple on the pressable components of this crate: the toggle
//! button and each button of a segmented button, a button group and a split
//! button show it, and the theme or the instance turns it off.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

#[path = "../../iron-controls/tests/support/state_contract.rs"]
mod state_contract;

use iron_components::widgets::button_group::{
    ButtonGroupItem, ButtonGroupVariant, Md3ButtonGroup, Md3SplitButton,
};
use iron_components::widgets::segmented_button::{
    Md3SegmentedButton, SegmentedButtonMode, SegmentedButtonSegment,
};
use iron_components::widgets::toggle_button::{Md3ToggleButton, ToggleButtonVariant};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::Widget;
use iron_engine_core::js::events::DomEvent;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_design::app_style::StyleOverride;
use md3_design::tokens::RippleStyle;
use state_contract::Stage;

type Make = fn(StyleOverride) -> Box<dyn Widget>;

const PRESSABLE: [(&str, Make); 4] = [
    ("toggle button", |s| {
        Box::new(Md3ToggleButton::new("Bold", ToggleButtonVariant::default()).with_style(s))
    }),
    ("segmented button", |s| {
        Box::new(
            Md3SegmentedButton::new(
                "View",
                vec![
                    SegmentedButtonSegment::new("Day"),
                    SegmentedButtonSegment::new("Week"),
                ],
                SegmentedButtonMode::Single,
            )
            .expect("two segments")
            .with_style(s),
        )
    }),
    ("button group", |s| {
        Box::new(
            Md3ButtonGroup::new(
                "Align",
                vec![
                    ButtonGroupItem::text("Left"),
                    ButtonGroupItem::text("Right"),
                ],
                ButtonGroupVariant::Connected,
            )
            .with_style(s),
        )
    }),
    ("split button", |s| {
        Box::new(Md3SplitButton::new("Save", "More options").with_style(s))
    }),
];

fn waves(painted: &[GpuPrimitiveInstance]) -> usize {
    painted.iter().filter(|p| p.ripple_data != [0.0; 4]).count()
}

/// Presses the middle of the left half of the component: inside the first
/// button of every composite here.
fn press(stage: &mut Stage) -> (f32, f32) {
    let at = (
        stage.rect.x + stage.rect.width * 0.25,
        stage.rect.y + stage.rect.height * 0.5,
    );
    stage.send(DomEvent::pointer_down(at.0, at.1, 0));
    stage.step();
    at
}

#[test]
fn the_pressed_button_shows_one_wave_that_ends() {
    let theme = ThemeManager::default();
    for (name, make) in PRESSABLE {
        let mut stage = Stage::boxed(make(StyleOverride::NONE), &theme);
        assert_eq!(waves(&stage.paint_all(&theme)), 0, "{name}: none at rest");
        let at = press(&mut stage);
        let painted = stage.paint_all(&theme);
        assert_eq!(
            waves(&painted),
            1,
            "{name}: one wave, on the pressed button"
        );
        assert!(
            painted
                .iter()
                .filter(|p| p.ripple_data != [0.0; 4])
                .all(GpuPrimitiveInstance::ripple_tinted),
            "{name}: in the colour of the content"
        );
        stage.send(DomEvent::pointer_up(at.0, at.1, 0));
        stage.settle();
        assert!(!stage.step(), "{name}: idle once the wave has faded");
        assert_eq!(waves(&stage.paint_all(&theme)), 0, "{name}: nothing left");
    }
}

#[test]
fn the_theme_and_the_instance_turn_the_wave_off() {
    let plain = ThemeManager::default();
    let mut off = ThemeManager::default();
    off.set_ripple(RippleStyle::OFF);
    for (name, make) in PRESSABLE {
        let mut with_wave = Stage::boxed(make(StyleOverride::NONE), &plain);
        press(&mut with_wave);
        let count = with_wave.paint_all(&plain).len();
        for (case, theme, local) in [
            ("theme", &off, StyleOverride::NONE),
            ("instance", &plain, StyleOverride::NONE.without_ripple()),
        ] {
            let mut stage = Stage::boxed(make(local), theme);
            press(&mut stage);
            let painted = stage.paint_all(theme);
            assert_eq!(waves(&painted), 0, "{name}, {case}: no wave");
            assert!(painted.len() <= count, "{name}, {case}: no primitive more");
        }
    }
}
