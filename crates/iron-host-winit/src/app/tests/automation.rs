//! Keys with every modifier, touches through the real touch path,
//! the animating flag and the input recorder.

use super::*;
use iron_components::widgets::{ButtonVariant, Md3Button};
use iron_engine_core::js::events::GesturePhase as P;
use std::{cell::Cell, cell::RefCell, rc::Rc};

fn app_with_button() -> (WinitApp, Rc<Cell<u32>>) {
    let count = Rc::new(Cell::new(0));
    let c = count.clone();
    let button =
        Md3Button::new("Action", ButtonVariant::Filled).with_on_click(move || c.set(c.get() + 1));
    let id = button.id();
    let mut app = WinitApp::new("Automation", 640, 480).with_root(button);
    app.box_map.insert(id, LayoutRect::new(0., 0., 120., 40.));
    app.hit_boxes.push(WidgetHitBox {
        geometry: None,
        id,
        rect: app.box_map[&id],
        clip: app.box_map[&id],
        z_layer: 0,
        is_focusable: true,
    });
    (app, count)
}

#[test]
fn an_injected_touch_taps_through_the_touch_path() {
    let (mut app, count) = app_with_button();
    app.scale_factor = 2.;
    // Logical point: the host scales it to the physical touch location.
    assert!(app.inject_touch(1, P::Started, LogicalPoint::new(20., 20.)));
    app.inject_touch(1, P::Ended, LogicalPoint::new(20., 20.));
    assert_eq!(count.get(), 1);
    // A touch outside the button does not click it.
    app.inject_touch(1, P::Started, LogicalPoint::new(400., 400.));
    app.inject_touch(1, P::Ended, LogicalPoint::new(400., 400.));
    assert_eq!(count.get(), 1);
    assert!(!app.touch_router.is_active());
}

#[test]
fn keys_with_shift_and_alt_reach_the_widgets() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let s = seen.clone();
    let root = Md3Button::new("Idle", ButtonVariant::Filled);
    let mut app = WinitApp::new("Keys", 640, 480)
        .with_root(root)
        .with_on_unhandled_key(move |_, key| {
            s.borrow_mut()
                .push((key.key_code, key.shift, key.ctrl, key.alt));
            true
        });
    assert!(app.inject_key_with(115, true, false, true));
    assert!(app.inject_key_with(90, true, true, false));
    assert_eq!(
        *seen.borrow(),
        vec![(115, true, false, true), (90, true, true, false)]
    );
}

#[test]
fn the_recorder_gets_reported_input_and_can_be_removed() {
    let (mut app, _) = app_with_button();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let s = seen.clone();
    app.report_user_input(UserInput::Text("lost".into()));
    app.set_input_recorder(Some(Box::new(move |i: &UserInput| {
        s.borrow_mut().push(i.clone())
    })));
    app.report_user_input(UserInput::Key {
        key_code: 9,
        shift: true,
        ctrl: false,
        alt: false,
    });
    app.set_input_recorder(None);
    app.report_user_input(UserInput::Text("after".into()));
    assert_eq!(
        *seen.borrow(),
        vec![UserInput::Key {
            key_code: 9,
            shift: true,
            ctrl: false,
            alt: false
        }]
    );
}

#[test]
fn a_fresh_app_is_not_animating() {
    let (app, _) = app_with_button();
    assert!(!app.is_animating());
}

/// A wait that gave up only said that the host owed a frame.
#[test]
fn an_animating_app_names_who_asks_for_frames() {
    let loading = iron_components::widgets::Md3LoadingIndicator::new("Loading");
    let mut app = WinitApp::new("Holds", 640, 480).with_root(loading);
    assert!(
        app.animating_by().is_empty(),
        "the first call starts the notes"
    );
    app.step_frame_with_now(crate::HostInstant::now());
    assert!(app.is_animating());
    let by = app.animating_by();
    assert!(
        by.iter().any(|name| name.contains("Md3LoadingIndicator")),
        "{by:?}"
    );
    iron_engine_core::core::dirty::set_tick_owner_tracking(false);
}

#[test]
fn the_stress_rebuild_runs_every_step_only_while_on() {
    let calls = Rc::new(Cell::new(0));
    let c = calls.clone();
    let mut app = WinitApp::new("Stress", 640, 480);
    assert!(!app.set_stress_rebuild(true), "no hook: nothing to turn on");
    let mut app = app.with_on_stress_rebuild(move |_| c.set(c.get() + 1));
    let now = crate::HostInstant::now();
    app.step_frame_with_now(now);
    assert_eq!(calls.get(), 0, "off by default");
    assert!(app.set_stress_rebuild(true));
    app.step_frame_with_now(now);
    app.step_frame_with_now(now);
    assert_eq!(calls.get(), 2);
    app.set_stress_rebuild(false);
    app.step_frame_with_now(now);
    assert_eq!(calls.get(), 2);
}

/// In the background on Android the audio kept
/// playing, because nothing told the app. The lifecycle observer hears each
/// change of phase once.
#[test]
fn the_lifecycle_observer_hears_each_change_once() {
    use iron_engine_runtime::guardian::AppPhase;
    let heard = Rc::new(RefCell::new(Vec::new()));
    let log = heard.clone();
    let mut app = WinitApp::new("Lifecycle", 640, 480)
        .with_lifecycle_observer(Box::new(move |phase| log.borrow_mut().push(phase)));
    for phase in [
        AppPhase::Foreground,
        AppPhase::Foreground,
        AppPhase::Background,
        AppPhase::Suspending,
        AppPhase::Suspending,
        AppPhase::Foreground,
    ] {
        app.note_phase(phase);
    }
    assert_eq!(
        heard.borrow().as_slice(),
        &[
            AppPhase::Foreground,
            AppPhase::Background,
            AppPhase::Suspending,
            AppPhase::Foreground
        ]
    );
}
