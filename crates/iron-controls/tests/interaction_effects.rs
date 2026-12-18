//! The ripple and the motion of the theme on the controls: a pressable
//! control shows the press wave, a theme, a scope or the instance turns it
//! off or recolours it, and the kit primitives take the springs of the theme.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use iron_controls::actions::{ButtonVariant, Md3Button, Md3Fab};
use iron_controls::icon_button::Md3IconButton;
use iron_controls::list::{ListItem, Md3List};
use iron_controls::selection::{CheckState, Md3Checkbox, Md3Chip, Md3Switch};
use iron_controls::widget_kit::expressive_support::{sync_spring, ExpressiveSpring};
use iron_controls::widget_kit::loading::Loading;
use iron_controls::widget_kit::state_fade::StateFade;
use iron_controls::widget_kit::state_layer::{activated_opacity, StateLayer};
use iron_engine_core::core::animation::{InteractiveTransition, SpringTrack};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::Widget;
use iron_engine_core::css::values::CssContext;
use iron_engine_core::scene::GpuPrimitiveInstance;
use md3_design::app_style::{StateColor, StyleOverride};
use md3_design::motion::{SpringPreset, SpringSolver};
use md3_design::tokens::{RipplePatch, RippleStyle, StateLayerOpacity};
use md3_design::{ColorRole, ThemeOverride};

mod support {
    pub mod state_contract;
}
use support::state_contract::{linear, Stage};

type Make = fn(StyleOverride) -> Box<dyn Widget>;

/// Every control of this crate that paints its own container and shows the
/// Material 3 press wave.
const PRESSABLE: [(&str, Make); 8] = [
    ("button", |s| {
        Box::new(Md3Button::new("Save", ButtonVariant::Filled).with_style(s))
    }),
    ("text button", |s| {
        Box::new(Md3Button::new("Save", ButtonVariant::Text).with_style(s))
    }),
    ("icon button", |s| {
        Box::new(Md3IconButton::new("M0 0h24v24H0z", "Add").with_style(s))
    }),
    ("fab", |s| {
        Box::new(Md3Fab::regular("M0 0h24v24H0z", "Add").with_style(s))
    }),
    ("chip", |s| Box::new(Md3Chip::assist("Tag").with_style(s))),
    ("switch", |s| Box::new(Md3Switch::new(false).with_style(s))),
    ("checkbox", |s| {
        Box::new(Md3Checkbox::new(CheckState::Unchecked).with_style(s))
    }),
    ("list", |s| {
        Box::new(
            Md3List::new(
                "Folders",
                vec![ListItem::new("Inbox"), ListItem::new("Sent")],
            )
            .with_style(s),
        )
    }),
];

fn waves(painted: &[GpuPrimitiveInstance]) -> Vec<&GpuPrimitiveInstance> {
    painted
        .iter()
        .filter(|p| p.ripple_data != [0.0; 4])
        .collect()
}

/// The control pressed, one frame later.
fn pressed(make: Make, local: StyleOverride, theme: &ThemeManager) -> Stage {
    let mut stage = Stage::boxed(make(local), theme);
    stage.press();
    stage.step();
    stage
}

#[test]
fn every_pressable_control_shows_the_wave_in_the_colour_of_its_content() {
    let theme = ThemeManager::default();
    for (name, make) in PRESSABLE {
        let stage = pressed(make, StyleOverride::NONE, &theme);
        let painted = stage.paint_all(&theme);
        let waves = waves(&painted);
        assert_eq!(waves.len(), 1, "{name}: one wave");
        let wave = waves[0];
        assert!(wave.ripple_tinted(), "{name}: the wave has its own colour");
        assert!(wave.ripple_data[2] > 0.0, "{name}: the wave has a radius");
        assert!(
            wave.ripple_data[3] > 0.0 && wave.ripple_data[3] <= RippleStyle::OPACITY + 1e-6,
            "{name}: the strength is the opacity of the theme, {}",
            wave.ripple_data[3]
        );
    }
}

#[test]
fn a_ripple_turned_off_leaves_no_wave_and_no_extra_primitive() {
    let plain = ThemeManager::default();
    let mut off = ThemeManager::default();
    off.set_ripple(RippleStyle::OFF);
    let scoped = plain.derive(&ThemeOverride::new().without_ripple());
    for (name, make) in PRESSABLE {
        let with_wave = pressed(make, StyleOverride::NONE, &plain)
            .paint_all(&plain)
            .len();
        for (case, theme, local) in [
            ("theme", &off, StyleOverride::NONE),
            ("scope", &scoped, StyleOverride::NONE),
            ("instance", &plain, StyleOverride::NONE.without_ripple()),
        ] {
            let mut stage = pressed(make, local, theme);
            let painted = stage.paint_all(theme);
            assert!(waves(&painted).is_empty(), "{name}, {case}: no wave");
            assert!(
                painted.iter().all(|p| !p.ripple_tinted()),
                "{name}, {case}: no flag"
            );
            assert!(
                painted.len() <= with_wave,
                "{name}, {case}: no primitive more than with the wave"
            );
            // The release starts no fade either: the control settles and
            // then asks for no frame.
            stage.send(iron_engine_core::js::DomEvent::pointer_up(
                stage.rect.x + 4.0,
                stage.rect.y + 4.0,
                0,
            ));
            stage.settle();
            assert!(!stage.step(), "{name}, {case}: idle after the release");
            assert!(waves(&stage.paint_all(theme)).is_empty());
        }
    }
}

#[test]
fn the_wave_ends_and_the_control_goes_back_to_asking_for_no_frame() {
    let theme = ThemeManager::default();
    for (name, make) in PRESSABLE {
        let mut stage = pressed(make, StyleOverride::NONE, &theme);
        stage.send(iron_engine_core::js::DomEvent::pointer_up(
            stage.rect.x + 4.0,
            stage.rect.y + 4.0,
            0,
        ));
        stage.settle();
        assert!(!stage.step(), "{name}: idle once the wave has faded");
        assert!(
            waves(&stage.paint_all(&theme)).is_empty(),
            "{name}: nothing of the wave is left in the paint"
        );
    }
}

#[test]
fn the_theme_the_scope_and_the_instance_recolour_the_wave() {
    let plain = ThemeManager::default();
    let role = StateColor::Role(ColorRole::Tertiary);
    let mut themed = ThemeManager::default();
    themed.set_ripple(RippleStyle::DEFAULT.with_color(role).with_opacity(0.3));
    let scoped =
        plain.derive(&ThemeOverride::new().with_ripple(RipplePatch::NONE.color(role).opacity(0.3)));
    let local = StyleOverride::NONE.ripple(RipplePatch::NONE.color(role).opacity(0.3));
    let expected = linear(plain.scheme().tertiary);
    for (name, make) in PRESSABLE {
        for (case, theme, local) in [
            ("theme", &themed, StyleOverride::NONE),
            ("scope", &scoped, StyleOverride::NONE),
            ("instance", &plain, local),
        ] {
            let stage = pressed(make, local, theme);
            let painted = stage.paint_all(theme);
            let waves = waves(&painted);
            assert_eq!(waves.len(), 1, "{name}, {case}: one wave");
            let wave = waves[0];
            assert!(wave.ripple_tinted(), "{name}, {case}");
            for (got, want) in wave.state_color.iter().zip(expected).take(3) {
                assert!(
                    (got - want).abs() < 1e-4,
                    "{name}, {case}: the colour of the role reaches the instance"
                );
            }
            assert!(
                wave.ripple_data[3] > RippleStyle::OPACITY,
                "{name}, {case}: the opacity reaches the instance, {}",
                wave.ripple_data[3]
            );
        }
    }
}

fn ctx_of(theme: &ThemeManager) -> CssContext {
    CssContext::new(800.0, 600.0)
        .with_effects(theme.interaction_effects())
        .with_motion(theme.motion())
}

#[test]
fn a_scope_changes_the_springs_of_the_kit_in_its_subtree_only() {
    let plain = ThemeManager::default();
    let scoped = plain.derive(
        &ThemeOverride::new()
            .with_spring(SpringPreset::FastEffects, 90.0, 0.5)
            .with_spring(SpringPreset::FastSpatial, 70.0, 0.4)
            .with_duration_scale(2.0),
    );
    let (outside, inside) = (ctx_of(&plain), ctx_of(&scoped));

    // State layer and state fade: the fast-effects spring.
    let mut layers = (StateLayer::default(), StateLayer::default());
    let before = layers.0.spring();
    layers.0.sync_effects(&outside, &StyleOverride::NONE);
    layers.1.sync_effects(&inside, &StyleOverride::NONE);
    assert_eq!(
        layers.0.spring(),
        before,
        "the default theme changes nothing"
    );
    assert_eq!(layers.1.spring(), (90.0, 0.5));

    let mut fades = (StateFade::default(), StateFade::default());
    let before = fades.0.spring();
    fades.0.set_motion(&outside.motion);
    fades.1.set_motion(&inside.motion);
    assert_eq!(fades.0.spring(), before);
    assert_eq!(fades.1.spring(), (90.0, 0.5));

    // The spring of a component, and a preset the scope did not tune.
    let make = |preset| ExpressiveSpring::new(0.0, preset, 0.001);
    let mut springs = (
        make(SpringPreset::FastSpatial),
        make(SpringPreset::FastSpatial),
    );
    let before = springs.0.spring();
    springs.0.set_motion(&outside.motion);
    springs.1.set_motion(&inside.motion);
    assert_eq!(springs.0.spring(), before);
    assert_eq!(springs.1.spring(), (70.0, 0.4));
    let mut other = make(SpringPreset::DefaultSpatial);
    let before = other.spring();
    assert!(!other.set_motion(&inside.motion));
    assert_eq!(other.spring(), before);

    // A raw solver, as the switch and the wheel hold.
    let mut solver = SpringSolver::new(0.0, SpringPreset::FastSpatial);
    let before = (solver.stiffness, solver.damping_ratio);
    assert!(!sync_spring(
        &mut solver,
        SpringPreset::FastSpatial,
        &outside.motion
    ));
    assert_eq!((solver.stiffness, solver.damping_ratio), before);
    assert!(sync_spring(
        &mut solver,
        SpringPreset::FastSpatial,
        &inside.motion
    ));
    assert_eq!((solver.stiffness, solver.damping_ratio), (70.0, 0.4));

    // The spinner cycle follows the duration scale.
    let mut spinners = (Loading::default(), Loading::default());
    spinners.0.set(true);
    spinners.1.set(true);
    spinners.0.set_motion(&outside.motion);
    spinners.1.set_motion(&inside.motion);
    spinners.0.tick(0.3, false);
    spinners.1.tick(0.3, false);
    assert!((spinners.0.phase() - 0.25).abs() < 1e-5, "1.2 s a turn");
    assert!((spinners.1.phase() - 0.125).abs() < 1e-5, "2.4 s a turn");
}

#[test]
fn the_default_theme_keeps_every_spring_as_it_was_created() {
    let motion = ThemeManager::default().motion();
    for preset in SpringPreset::ALL {
        let mut expressive = ExpressiveSpring::new(0.0, preset, 0.001);
        let before = expressive.spring();
        assert!(!expressive.set_motion(&motion), "{preset:?}");
        assert_eq!(expressive.spring(), before);

        let mut track = SpringTrack::new(0.0, preset);
        let before = track.spring();
        assert!(!track.set_motion(&motion), "{preset:?}");
        assert_eq!(track.spring(), before);

        let mut transition = InteractiveTransition::new(0.0, preset);
        let before = (transition.spring(), transition.reduced_fade());
        assert!(!transition.set_motion(&motion), "{preset:?}");
        assert_eq!((transition.spring(), transition.reduced_fade()), before);

        let mut solver = SpringSolver::new(0.0, preset);
        assert!(!sync_spring(&mut solver, preset, &motion), "{preset:?}");
    }
}

#[test]
fn an_open_item_takes_twelve_percent_from_the_press_opacity_of_the_theme() {
    assert_eq!(activated_opacity(&StateLayerOpacity::DEFAULT), 0.12);
    let mut theme = ThemeManager::default();
    theme.set_state_layers(StateLayerOpacity {
        press: 0.2,
        ..StateLayerOpacity::DEFAULT
    });
    assert_eq!(activated_opacity(&theme.state_layers()), 0.24);
    theme.set_state_layer(false);
    assert_eq!(activated_opacity(&theme.state_layers()), 0.0);
}

#[test]
fn the_state_layer_switch_leaves_a_pressed_control_with_no_layer() {
    let mut theme = ThemeManager::default();
    theme.set_state_layer(false);
    theme.set_ripple(RippleStyle::OFF);
    for (name, make) in PRESSABLE {
        let mut stage = Stage::boxed(make(StyleOverride::NONE), &theme);
        let rest = stage.paint_all(&theme);
        stage.hover();
        stage.press();
        stage.settle();
        for p in stage.paint_all(&theme) {
            assert_eq!(p.state_color[3], 0.0, "{name}: no state layer");
        }
        assert!(
            stage.paint_all(&theme).len() <= rest.len().max(1),
            "{name}: nothing is painted for the layer"
        );
    }
}
