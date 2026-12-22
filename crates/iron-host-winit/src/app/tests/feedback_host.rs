//! The host hands feedback requests to the platform once per frame, as the
//! app's settings allow, and keeps what became of each.

use super::feedback::platform_feedback_kind;
use super::*;
use iron_components::widgets::{ButtonVariant, Md3Button};
use iron_engine_core::core::feedback::{
    pending_feedback_requests, request_feedback, take_feedback_requests, FeedbackKind,
    FeedbackOutcome, FeedbackSettings,
};
use iron_platform::mock::{FeedbackCall, FeedbackChannel, MockPlatform};

fn app() -> WinitApp {
    // Tests share a thread on wasm32: what another one asked for is not ours.
    let _ = take_feedback_requests();
    let mut app =
        WinitApp::new("Feedback", 320, 240).with_root(Md3Button::new("Go", ButtonVariant::Filled));
    app.scale_factor = 1.0;
    app
}

fn haptic(kind: iron_platform::FeedbackKind) -> FeedbackCall {
    FeedbackCall {
        channel: FeedbackChannel::Haptic,
        kind,
    }
}

fn sound(kind: iron_platform::FeedbackKind) -> FeedbackCall {
    FeedbackCall {
        channel: FeedbackChannel::Sound,
        kind,
    }
}

#[test]
fn every_kind_has_its_platform_counterpart() {
    assert_eq!(
        FeedbackKind::ALL.len(),
        iron_platform::FeedbackKind::ALL.len()
    );
    for kind in FeedbackKind::ALL {
        assert_eq!(platform_feedback_kind(kind).name(), kind.name());
    }
}

#[test]
fn requests_reach_the_platform_in_order_and_are_logged() {
    let (services, mock) = MockPlatform::services();
    mock.set_feedback_supported(true, true);
    let mut app = app().with_feedback(FeedbackSettings::all());
    request_feedback(FeedbackKind::Tap);
    request_feedback(FeedbackKind::Success);
    app.drain_feedback_with(services.feedback.as_ref());
    use iron_platform::FeedbackKind as Native;
    assert_eq!(
        mock.feedback_calls(),
        vec![
            haptic(Native::Tap),
            sound(Native::Tap),
            haptic(Native::Success),
            sound(Native::Success),
        ]
    );
    let log: Vec<_> = app.feedback_log().records().copied().collect();
    assert_eq!(log.len(), 2);
    assert_eq!(
        log.iter().map(|r| (r.seq, r.kind)).collect::<Vec<_>>(),
        vec![(1, FeedbackKind::Tap), (2, FeedbackKind::Success)]
    );
    assert!(log
        .iter()
        .all(|r| r.haptic == FeedbackOutcome::Performed && r.sound == FeedbackOutcome::Performed));
    // Drained: a second pass plays nothing.
    app.drain_feedback_with(services.feedback.as_ref());
    assert_eq!(mock.feedback_calls().len(), 4);
    assert_eq!(app.feedback_log().total(), 2);
}

#[test]
fn the_default_settings_play_haptics_and_no_sounds() {
    let (services, mock) = MockPlatform::services();
    mock.set_feedback_supported(true, true);
    let mut app = app();
    // The settings belong to the thread, which wasm32 shares between tests.
    app.set_feedback_settings(FeedbackSettings::new());
    assert_eq!(app.feedback_settings(), FeedbackSettings::new());
    request_feedback(FeedbackKind::Error);
    app.drain_feedback_with(services.feedback.as_ref());
    assert_eq!(
        mock.feedback_calls(),
        vec![haptic(iron_platform::FeedbackKind::Error)]
    );
    let last = app.feedback_log().last().copied();
    assert_eq!(last.map(|r| r.haptic), Some(FeedbackOutcome::Performed));
    assert_eq!(last.map(|r| r.sound), Some(FeedbackOutcome::Disabled));
}

#[test]
fn the_switches_suppress_the_platform_calls_but_not_the_log() {
    let (services, mock) = MockPlatform::services();
    mock.set_feedback_supported(true, true);
    let mut app = app().with_feedback(FeedbackSettings::all().with_enabled(false));
    request_feedback(FeedbackKind::Tap);
    app.drain_feedback_with(services.feedback.as_ref());
    assert!(mock.feedback_calls().is_empty(), "master switch off");
    let last = app.feedback_log().last().copied();
    assert_eq!(last.map(|r| r.kind), Some(FeedbackKind::Tap));
    assert_eq!(last.map(|r| r.haptic), Some(FeedbackOutcome::Disabled));
    assert_eq!(last.map(|r| r.sound), Some(FeedbackOutcome::Disabled));

    // At run time: sounds only.
    assert!(app.set_feedback_settings(FeedbackSettings::all().with_haptics(false)));
    request_feedback(FeedbackKind::Warning);
    app.drain_feedback_with(services.feedback.as_ref());
    assert_eq!(
        mock.feedback_calls(),
        vec![sound(iron_platform::FeedbackKind::Warning)]
    );
    assert!(!app.set_feedback_settings(FeedbackSettings::all().with_haptics(false)));
}

#[test]
fn a_platform_with_no_actuator_is_logged_as_unsupported() {
    let (services, mock) = MockPlatform::services();
    let mut app = app().with_feedback(FeedbackSettings::all());
    request_feedback(FeedbackKind::Toggle);
    app.drain_feedback_with(services.feedback.as_ref());
    assert!(mock.feedback_calls().is_empty());
    let last = app.feedback_log().last().copied();
    assert_eq!(last.map(|r| r.haptic), Some(FeedbackOutcome::Unsupported));
    assert_eq!(last.map(|r| r.sound), Some(FeedbackOutcome::Unsupported));
}

#[test]
fn a_burst_of_one_kind_in_a_frame_is_rendered_once() {
    let (services, mock) = MockPlatform::services();
    mock.set_feedback_supported(true, false);
    let mut app = app();
    for _ in 0..4 {
        request_feedback(FeedbackKind::Selection);
    }
    request_feedback(FeedbackKind::Limit);
    request_feedback(FeedbackKind::Selection);
    app.drain_feedback_with(services.feedback.as_ref());
    use iron_platform::FeedbackKind as Native;
    assert_eq!(
        mock.feedback_calls(),
        vec![haptic(Native::Selection), haptic(Native::Limit)]
    );
    assert_eq!(app.feedback_log().total(), 2);
}

#[test]
fn a_frame_drains_the_queue_once_and_idle_frames_do_nothing() {
    let mut app = app();
    let mut now = crate::HostInstant::now();
    let mut frame = |app: &mut WinitApp| {
        now += std::time::Duration::from_millis(16);
        app.step_frame_with_now(now);
        assert!(app.build_main_scene(320, 240));
    };
    frame(&mut app);
    assert_eq!(app.feedback_log().total(), 0, "nobody asked");
    // The default settings keep sounds off, so the real platform of the test
    // machine plays nothing audible here.
    request_feedback(FeedbackKind::Tap);
    assert_eq!(pending_feedback_requests(), 1);
    frame(&mut app);
    assert_eq!(pending_feedback_requests(), 0, "the frame took it");
    assert_eq!(app.feedback_log().total(), 1);
    assert_eq!(
        app.feedback_log().last().map(|r| r.kind),
        Some(FeedbackKind::Tap)
    );
    frame(&mut app);
    frame(&mut app);
    assert_eq!(app.feedback_log().total(), 1, "handled once");
    app.clear_feedback_log();
    assert_eq!(app.feedback_log().records().len(), 0);
}

#[test]
fn handled_requests_reach_the_telemetry_by_kind() {
    use iron_engine_core::core::telemetry::{InputKind, TelemetryRecorder};
    let (services, _mock) = MockPlatform::services();
    let recorder = TelemetryRecorder::new("test", "0");
    let mut app = app().with_telemetry(recorder.clone());
    request_feedback(FeedbackKind::LongPress);
    app.drain_feedback_with(services.feedback.as_ref());
    assert!(recorder.events().iter().any(|e| e.kind
        == InputKind::Feedback {
            kind: FeedbackKind::LongPress
        }));
}
