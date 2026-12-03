//! UI timers in the host loop: a scheduled timer turns `Wait` into
//! `WaitUntil(deadline)`; once it fired, the idle host is back to `Wait`
//! and renders nothing. Virtual time, no real sleeping.
use super::*;
use iron_engine_core::core::conductor::{MailboxError, TestRuntime};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

#[test]
fn a_timer_makes_the_host_wait_until_its_deadline_then_idle_returns_to_wait(
) -> Result<(), MailboxError> {
    let rt = TestRuntime::new();
    let diagnostics = UiDiagnostics::new(64);
    let mut app = WinitApp::new("Timers", 800, 600).with_diagnostics(diagnostics.clone());
    let now = crate::HostInstant::now();
    app.step_frame_with_now(now);
    assert_eq!(app.timer_deadline(now), None, "no timer: ControlFlow::Wait");

    let fired = Arc::new(AtomicUsize::new(0));
    let count = fired.clone();
    let timer = app
        .main_handle()
        .run_after(Duration::from_millis(250), move |ctx| {
            count.fetch_add(1, Ordering::SeqCst);
            // A timer that changes nothing visible must not cost a frame;
            // this one checks the context is the host.
            let _ = ctx.window_ids();
        })?;
    assert_eq!(
        app.timer_deadline(now),
        Some(now + Duration::from_millis(250)),
        "ControlFlow::WaitUntil(now + 250 ms)"
    );
    let before = diagnostics.frame_counters();
    rt.advance(Duration::from_millis(249));
    app.step_frame_with_now(now);
    assert_eq!(fired.load(Ordering::SeqCst), 0, "not before the deadline");
    assert_eq!(
        app.timer_deadline(now),
        Some(now + Duration::from_millis(1))
    );
    rt.advance(Duration::from_millis(1));
    app.step_frame_with_now(now);
    assert_eq!(fired.load(Ordering::SeqCst), 1, "fired in the loop's drain");
    assert_eq!(app.timer_deadline(now), None, "idle again: Wait");
    for _ in 0..20 {
        rt.advance(Duration::from_secs(1));
        app.step_frame_with_now(now);
        assert_eq!(app.timer_deadline(now), None);
    }
    assert_eq!(fired.load(Ordering::SeqCst), 1);
    let idle = diagnostics.frame_counters().since(before);
    assert_eq!((idle.frames, idle.redraw_requests), (0, 0), "zero frames");
    drop(timer);
    Ok(())
}

#[test]
fn an_installed_timer_arm_replaces_wait_until() -> Result<(), MailboxError> {
    let rt = TestRuntime::new();
    let armed: Arc<std::sync::Mutex<Vec<Option<Duration>>>> = Arc::default();
    let log = armed.clone();
    let mut app = WinitApp::new("Timers web", 800, 600).with_timer_arm(Box::new(move |delay| {
        log.lock().unwrap_or_else(|e| e.into_inner()).push(delay)
    }));
    let now = crate::HostInstant::now();
    let ticker = app
        .main_handle()
        .interval(Duration::from_millis(100), |_| {})?;
    assert_eq!(app.timer_deadline(now), None, "the arm owns the wake-up");
    rt.advance(Duration::from_millis(100));
    app.step_frame_with_now(now);
    assert_eq!(app.timer_deadline(now), None);
    drop(ticker);
    assert_eq!(app.timer_deadline(now), None);
    let calls = armed.lock().unwrap_or_else(|e| e.into_inner()).clone();
    assert_eq!(
        calls,
        vec![
            Some(Duration::from_millis(100)),
            Some(Duration::from_millis(100)),
            None
        ],
        "armed for the first tick, re-armed for the next, cleared on drop"
    );
    Ok(())
}

#[test]
fn timer_fires_reach_the_run_telemetry_with_their_lateness_and_wake_source(
) -> Result<(), MailboxError> {
    use iron_engine_core::core::telemetry::TelemetryRecorder;
    let rt = TestRuntime::new();
    let telemetry = TelemetryRecorder::new("test", "0");
    let mut app = WinitApp::new("Timers", 800, 600).with_telemetry(telemetry.clone());
    let now = crate::HostInstant::now();
    let ticker = app
        .main_handle()
        .interval(Duration::from_millis(100), |_| {})?;
    // The loop woke 30 ms after the deadline.
    rt.advance(Duration::from_millis(130));
    app.step_frame_with_now(now);
    drop(ticker);
    let stats = telemetry.timer_stats();
    assert_eq!(stats.fires(), 1);
    let slot = stats.slot(
        iron_engine_core::core::conductor::timer::TimerKind::Interval,
        Duration::from_millis(100),
    );
    assert_eq!(
        slot.and_then(|s| s.lateness.max()),
        Some(Duration::from_millis(30))
    );
    assert!(telemetry
        .to_json()
        .contains("\"wake_source\": \"wait_until\""));
    // Installing the web arm afterwards switches the source.
    let app = app.with_timer_arm(Box::new(|_| {}));
    assert!(telemetry
        .to_json()
        .contains("\"wake_source\": \"set_timeout\""));
    drop(app);
    Ok(())
}

#[test]
fn a_timer_scheduled_inside_a_drained_job_reaches_wait_until_through_the_report() {
    let _rt = TestRuntime::new();
    let mut app = WinitApp::new("Timers", 800, 600);
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    app.set_main_wake_notifier(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    let now = crate::HostInstant::now();
    let _ = app.main_handle().post(|ctx| {
        // Drain contract: no wake-up for this timer; the host reads the
        // deadline from the drain report.
        if let Ok(timer) = ctx
            .main_handle()
            .run_after(Duration::from_millis(70), |_| {})
        {
            timer.detach();
        }
    });
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "the post wakes once");
    app.step_frame_with_now(now);
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "the timer did not wake");
    assert_eq!(
        app.timer_deadline(now),
        Some(now + Duration::from_millis(70)),
        "WaitUntil(now + 70 ms) from the report"
    );
}
