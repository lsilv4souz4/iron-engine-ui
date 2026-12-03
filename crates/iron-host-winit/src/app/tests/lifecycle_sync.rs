//! A `Suspended` (iOS `willResignActive`, on the picker's
//! return) with no `Resumed` after it. The host resumes itself only when the
//! system says the app and its scene are active again.
use super::*;
use iron_platform::{ActivityState, AppActivity};
use std::cell::RefCell;
use std::rc::Rc;

fn activity(application: ActivityState, scene: Option<ActivityState>) -> Option<AppActivity> {
    Some(AppActivity { application, scene })
}

#[test]
fn a_suspend_without_resumed_recovers_once_the_app_and_scene_are_active() {
    let phases = Rc::new(RefCell::new(Vec::new()));
    let seen = phases.clone();
    let mut app = WinitApp::new("Picker", 390, 844)
        .with_lifecycle_observer(Box::new(move |phase| seen.borrow_mut().push(phase)));

    // Active and not suspended: nothing to do.
    assert!(!app.resync_lifecycle(activity(ActivityState::ForegroundActive, None)));

    // winit Suspended, as in the device trail; no Resumed follows.
    app.suspend_native_windows();
    app.note_phase(iron_engine_runtime::guardian::AppPhase::Suspending);
    app.redraw_invalidated = false;

    // Not enough to resume: no native data, a banner (runningForeground for
    // XCTest, but inactive), the scene still inactive, the background.
    for still_away in [
        None,
        activity(
            ActivityState::ForegroundInactive,
            Some(ActivityState::ForegroundInactive),
        ),
        activity(
            ActivityState::ForegroundActive,
            Some(ActivityState::ForegroundInactive),
        ),
        activity(ActivityState::Background, Some(ActivityState::Background)),
    ] {
        assert!(!app.resync_lifecycle(still_away), "{still_away:?}");
        assert!(app.native_lifecycle().is_suspended());
    }

    // The app and its scene are active again: the host resumes as on Resumed.
    assert!(app.resync_lifecycle(activity(
        ActivityState::ForegroundActive,
        Some(ActivityState::ForegroundActive),
    )));
    assert!(!app.native_lifecycle().is_suspended());
    assert_eq!(
        app.lifecycle_phase,
        Some(iron_engine_runtime::guardian::AppPhase::Foreground)
    );
    assert!(
        app.redraw_invalidated,
        "the next frame rebuilds hit boxes and the tree"
    );
    assert_eq!(
        *phases.borrow(),
        vec![
            iron_engine_runtime::guardian::AppPhase::Suspending,
            iron_engine_runtime::guardian::AppPhase::Foreground
        ],
        "the app's lifecycle observer hears the return once"
    );

    // A late winit Resumed or another check changes nothing.
    assert!(!app.resync_lifecycle(activity(ActivityState::ForegroundActive, None)));
    assert_eq!(phases.borrow().len(), 2);
}
