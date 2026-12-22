//! The visual profiles on the selection, text entry and picker components:
//! each paints in the four factory profiles, takes its sizes from the theme
//! and paints the first picture again when the built-in profile comes back.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

#[path = "../../iron-controls/tests/support/state_contract.rs"]
mod state_contract;

use iron_components::widgets::segmented_button::{
    Md3SegmentedButton, SegmentedButtonMode, SegmentedButtonSegment,
};
use iron_components::widgets::stepper::{Md3Stepper, Step};
use iron_components::widgets::{Md3ChipsField, Md3PasswordField, Md3Rating, Md3SpectrumPicker};
use iron_controls::autocomplete::Md3Autocomplete;
use iron_controls::inputs::Md3Select;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::Widget;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_design::color::Argb;
use md3_design::{DesignConfig, ProfileKind};
use state_contract::Stage;

fn theme_of(kind: ProfileKind) -> ThemeManager {
    let profile = kind.profile().expect("a factory profile");
    ThemeManager::from_config(DesignConfig::default().with_profile(&profile)).expect("valid")
}

fn sized(prims: &[GpuPrimitiveInstance], w: f32, h: f32) -> usize {
    prims
        .iter()
        .filter(|p| (p.bounds[2] - w).abs() < 0.01 && (p.bounds[3] - h).abs() < 0.01)
        .count()
}

fn stepper() -> Md3Stepper {
    Md3Stepper::new(
        "Order",
        vec![Step::new("Cart"), Step::new("Address"), Step::new("Pay")],
    )
}

fn segmented() -> Md3SegmentedButton {
    Md3SegmentedButton::new(
        "View",
        vec![
            SegmentedButtonSegment::new("Day"),
            SegmentedButtonSegment::new("Week"),
            SegmentedButtonSegment::new("Month"),
        ],
        SegmentedButtonMode::Single,
    )
    .expect("three segments")
}

type Make = fn() -> Box<dyn Widget>;

const ALL: [(&str, Make); 8] = [
    ("segmented", || Box::new(segmented())),
    ("rating", || Box::new(Md3Rating::new("Stars", 3.0))),
    ("chips field", || Box::new(Md3ChipsField::new("Tags"))),
    ("password", || Box::new(Md3PasswordField::new("Password"))),
    ("stepper", || Box::new(stepper())),
    ("select", || {
        Box::new(Md3Select::new("Size", ["S", "M", "L"]))
    }),
    ("autocomplete", || Box::new(Md3Autocomplete::new("City"))),
    ("spectrum", || {
        Box::new(Md3SpectrumPicker::new(Argb::from_rgb(10, 120, 200)))
    }),
];

#[test]
fn every_component_paints_in_every_profile_and_comes_back() {
    let first = theme_of(ProfileKind::Md3Default);
    for (name, make) in ALL {
        let stage = Stage::boxed(make(), &first);
        let (rect, picture) = (stage.rect, stage.paint_all(&first));
        // The built-in profile is the theme with no profile chosen.
        let plain = ThemeManager::default();
        let untouched = Stage::boxed(make(), &plain);
        assert_eq!(untouched.rect, rect, "{name}");
        let mut root = stage.root;
        for kind in [
            ProfileKind::Md3Glass,
            ProfileKind::Md3Crisp,
            ProfileKind::Md3Minimal,
        ] {
            let theme = theme_of(kind);
            let stage = Stage::boxed(root, &theme);
            let prims = stage.paint_all(&theme);
            // As an instance born with the profile: nothing sized at mount
            // time is kept.
            let born = Stage::boxed(make(), &theme);
            assert_eq!(stage.rect, born.rect, "{name} in {kind:?}");
            let born = born.paint_all(&theme);
            assert_eq!(prims.len(), born.len(), "{name} in {kind:?}");
            for (a, b) in prims.iter().zip(&born) {
                assert_eq!(a.bounds, b.bounds, "{name} in {kind:?}");
            }
            assert!(
                stage.rect.width > 0.0 && stage.rect.height > 0.0,
                "{name} in {kind:?}"
            );
            for p in &prims {
                assert!(
                    p.bounds.iter().all(|v| v.is_finite()) && p.bounds[2] >= 0.0,
                    "{name} in {kind:?}: {:?}",
                    p.bounds
                );
            }
            root = stage.root;
        }
        let back = Stage::boxed(root, &first);
        assert_eq!(back.rect, rect, "{name}");
        assert_eq!(back.paint_all(&first), picture, "{name}");
    }
}

#[test]
fn the_step_circles_follow_the_profile() {
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let m = theme.component_metrics().stepper;
        let stage = Stage::new(stepper(), &theme);
        let prims = stage.paint_all(&theme);
        assert_eq!(sized(&prims, m.circle, m.circle), 3, "{kind:?}");
    }
}

#[test]
fn the_spectrum_picker_takes_its_height_from_the_profile() {
    let height = |kind: ProfileKind| {
        let theme = theme_of(kind);
        let m = theme.component_metrics().spectrum;
        let stage = Stage::new(Md3SpectrumPicker::new(Argb::from_rgb(10, 120, 200)), &theme);
        (stage.rect.height, m.square_height)
    };
    let (built_in, square) = height(ProfileKind::Md3Default);
    for kind in [ProfileKind::Md3Glass, ProfileKind::Md3Crisp] {
        let (h, sq) = height(kind);
        assert_eq!(
            (h > built_in),
            (sq > square),
            "{kind:?}: {h} against {built_in}"
        );
        assert_ne!(h, built_in, "{kind:?}");
    }
}

#[test]
fn a_compact_profile_makes_the_segments_narrower() {
    let wide = Stage::new(segmented(), &theme_of(ProfileKind::Md3Default));
    let crisp_theme = theme_of(ProfileKind::Md3Crisp);
    let crisp = Stage::new(segmented(), &crisp_theme);
    assert!(crisp.rect.height < wide.rect.height);
}
