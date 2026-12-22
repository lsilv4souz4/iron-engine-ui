//! The visual profiles on the content and feedback components (description
//! list, timeline, progress, meter group, key cap, dictation button, bezier
//! editor, tooltip and HUD): each takes its sizes from the theme, follows a
//! change of profile on a mounted instance and paints the first picture again
//! when the built-in profile comes back. The wavy progress indicators are only
//! checked for their size: every frame moves their wave.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

#[path = "../../iron-controls/tests/support/state_contract.rs"]
mod state_contract;

use iron_components::widgets::{
    KbdSize, Md3BezierEditor, Md3CircularProgressIndicator, Md3DescriptionList, Md3DictationButton,
    Md3Kbd, Md3LinearProgressIndicator, Md3MeterGroup, Md3Timeline, Md3TooltipBox, Meter,
    ObserveHud, TimelineEvent, TooltipContent,
};
use iron_controls::text::Md3Text;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::Widget;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_runtime::observe::{ObserveConfig, Observer};
use md3_design::motion::CubicBezier;
use md3_design::{DesignConfig, ProfileKind};
use state_contract::Stage;

fn theme_of(kind: ProfileKind) -> ThemeManager {
    let profile = kind.profile().expect("a factory profile");
    ThemeManager::from_config(DesignConfig::default().with_profile(&profile)).expect("valid")
}

type Make = fn() -> Box<dyn Widget>;

const ALL: [(&str, Make); 9] = [
    ("description list", || {
        Box::new(
            Md3DescriptionList::new()
                .with_entry("Name", "report.pdf")
                .with_entry("Size", "1.2 MB")
                .with_columns(2),
        )
    }),
    ("timeline", || {
        Box::new(Md3Timeline::new(vec![
            TimelineEvent::new("Created")
                .with_subtitle("By the author")
                .with_time("9:00"),
            TimelineEvent::new("Reviewed").with_content(Md3Text::new("Looks good")),
            TimelineEvent::new("Published"),
        ]))
    }),
    ("linear progress", || {
        Box::new(Md3LinearProgressIndicator::determinate("Upload", 0.4).with_width(240.0))
    }),
    ("circular progress", || {
        Box::new(Md3CircularProgressIndicator::determinate("Upload", 0.6))
    }),
    ("meter group", || {
        Box::new(Md3MeterGroup::new(vec![
            Meter::new("Used", 40.0),
            Meter::new("Cache", 20.0),
        ]))
    }),
    ("kbd", || {
        Box::new(
            Md3Kbd::parse("Ctrl+K")
                .expect("a chord")
                .with_size(KbdSize::Medium),
        )
    }),
    ("dictation button", || Box::new(Md3DictationButton::new())),
    ("bezier editor", || {
        Box::new(Md3BezierEditor::new("Easing").with_presets(vec![
            ("Ease".to_owned(), CubicBezier::new(0.25, 0.1, 0.25, 1.0)),
            ("Linear".to_owned(), CubicBezier::new(0.0, 0.0, 1.0, 1.0)),
        ]))
    }),
    ("tooltip", || {
        let mut tip = Md3TooltipBox::new(Md3Text::new("Anchor"), TooltipContent::plain("Saved"));
        tip.show();
        Box::new(tip)
    }),
];

fn hud() -> Box<dyn Widget> {
    let hud = ObserveHud::new(Observer::new(ObserveConfig::default()));
    hud.handle().set_open(true);
    Box::new(hud)
}

/// The tooltip fades in over a few frames; the others hold still (a wave or a
/// pulse would move the picture with every frame).
fn stage_of(root: Box<dyn Widget>, theme: &ThemeManager, settle: bool) -> Stage {
    let mut stage = Stage::boxed(root, theme);
    if settle {
        stage.settle();
    }
    stage
}

/// Box and primitives of `make()` laid out for the first time with `theme`.
fn fresh(
    make: Make,
    theme: &ThemeManager,
    settle: bool,
) -> (LayoutRect, Vec<GpuPrimitiveInstance>) {
    let stage = stage_of(make(), theme, settle);
    (stage.rect, stage.paint_all(theme))
}

fn follows_the_profile(name: &str, make: Make) {
    let settle = name == "tooltip";
    let first = theme_of(ProfileKind::Md3Default);
    let stage = stage_of(make(), &first, settle);
    let (rect, picture) = (stage.rect, stage.paint_all(&first));
    let mut root = stage.root;
    for kind in [
        ProfileKind::Md3Glass,
        ProfileKind::Md3Crisp,
        ProfileKind::Md3Minimal,
    ] {
        let theme = theme_of(kind);
        let stage = stage_of(root, &theme, settle);
        let (new_rect, born) = fresh(make, &theme, settle);
        assert_eq!(stage.rect, new_rect, "{name} in {kind:?}");
        let prims = stage.paint_all(&theme);
        assert_eq!(prims.len(), born.len(), "{name} in {kind:?}");
        for (a, b) in prims.iter().zip(&born) {
            assert_eq!(a.bounds, b.bounds, "{name} in {kind:?}");
        }
        root = stage.root;
    }
    let back = stage_of(root, &first, settle);
    assert_eq!(back.rect, rect, "{name}");
    assert_eq!(back.paint_all(&first), picture, "{name}");
}

#[test]
fn a_mounted_component_follows_the_profile_and_comes_back() {
    for (name, make) in ALL {
        follows_the_profile(name, make);
    }
}

#[test]
fn the_hud_follows_the_profile_and_comes_back() {
    follows_the_profile("hud", hud);
}

#[test]
fn the_progress_indicators_take_their_size_from_the_profile() {
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let p = theme.component_metrics().progress;
        let linear = Stage::new(Md3LinearProgressIndicator::determinate("a", 0.5), &theme);
        assert_eq!(linear.rect.height, p.thickness, "{kind:?}");
        let wavy = Stage::new(
            Md3LinearProgressIndicator::determinate("a", 0.5).with_wavy(true),
            &theme,
        );
        assert_eq!(
            wavy.rect.height,
            p.wavy_height.max(p.thickness + 2.0 * p.wave_amplitude),
            "{kind:?}"
        );
        let circular = Stage::new(Md3CircularProgressIndicator::determinate("a", 0.5), &theme);
        assert_eq!(circular.rect.width, p.circular, "{kind:?}");
        let wavy = Stage::new(
            Md3CircularProgressIndicator::determinate("a", 0.5).with_wavy(true),
            &theme,
        );
        assert_eq!(wavy.rect.width, p.circular_wavy, "{kind:?}");
    }
}

#[test]
fn a_zero_track_gap_and_a_zero_stop_paint_a_continuous_track_and_no_stop() {
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let p = theme.component_metrics().progress;
        let stage = Stage::new(
            Md3LinearProgressIndicator::determinate("a", 0.5).with_width(200.0),
            &theme,
        );
        let bar = stage
            .root
            .as_any()
            .downcast_ref::<Md3LinearProgressIndicator>()
            .expect("a linear indicator");
        let geometry = bar.geometry(stage.rect);
        let (Some(active), Some(track)) = (geometry.active.last(), geometry.track.first()) else {
            panic!("{kind:?}: an active segment and a track");
        };
        assert!(
            (track.0 - active.1 - p.track_gap).abs() < 0.01,
            "{kind:?}: gap {} vs {}",
            track.0 - active.1,
            p.track_gap
        );
        assert_eq!(geometry.stop.is_some(), p.stop > 0.0, "{kind:?}");
        // Nothing is painted for a zero stop: no zero-size primitive.
        assert!(
            stage
                .paint_all(&theme)
                .iter()
                .all(|i| i.bounds[2] > 0.0 && i.bounds[3] > 0.0),
            "{kind:?}"
        );
    }
}

#[test]
fn the_timeline_takes_its_header_height_from_the_profile() {
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let t = theme.component_metrics().timeline;
        let stage = Stage::new(
            Md3Timeline::new(vec![TimelineEvent::new("A"), TimelineEvent::new("B")]),
            &theme,
        );
        assert_eq!(stage.rect.height, 2.0 * t.header, "{kind:?}");
    }
}

#[test]
fn the_bezier_editor_takes_its_side_from_the_profile() {
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let b = theme.component_metrics().bezier_editor;
        let stage = Stage::new(Md3BezierEditor::new("Easing"), &theme);
        assert!(stage.rect.width > b.size, "{kind:?}");
        let sized = Stage::new(Md3BezierEditor::new("Easing").with_size(150.0), &theme);
        assert!(
            sized.rect.width > 150.0 && sized.rect.width < stage.rect.width.max(151.0 + 100.0),
            "{kind:?}: an explicit size wins"
        );
    }
}

#[test]
fn the_bezier_editor_with_a_preview_track_follows_the_profile_in_size() {
    let make = || Md3BezierEditor::new("Easing").with_preview(true);
    let mut root: Box<dyn Widget> = Box::new(make());
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let stage = Stage::boxed(root, &theme);
        let born = Stage::new(make(), &theme);
        assert_eq!(stage.rect, born.rect, "{kind:?}");
        root = stage.root;
    }
}
