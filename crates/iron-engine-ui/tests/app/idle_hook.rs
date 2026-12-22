//! `on_idle` fires once after the configured time without input or
//! animation, `on_wake` on the next input; no hook costs no deadline.
use iron_engine_ui::prelude::*;
use iron_engine_ui::window::HostInstant as Instant;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

#[test]
fn on_idle_fires_once_after_the_quiet_time_and_on_wake_on_the_next_input() {
    let idle = Rc::new(Cell::new(0));
    let woke = Rc::new(Cell::new(0));
    let (i, w) = (idle.clone(), woke.clone());
    let mut app = WinitApp::new("idle hook", 320, 240)
        .with_root(FlexContainer::col())
        .with_on_idle(Duration::from_secs(10), move |quiet| {
            assert!(quiet >= Duration::from_secs(10));
            i.set(i.get() + 1);
        })
        .with_on_wake(move || w.set(w.get() + 1));
    let t0 = Instant::now();
    // Not yet: the loop is told when to look again.
    let due = app.poll_idle(t0 + Duration::from_secs(4), false);
    assert!(due.is_some_and(|d| d > t0 + Duration::from_secs(4)));
    assert_eq!(idle.get(), 0);
    // An animating iteration restarts the count.
    assert_eq!(app.poll_idle(t0 + Duration::from_secs(9), true), None);
    assert!(app.poll_idle(t0 + Duration::from_secs(15), false).is_some());
    assert_eq!(idle.get(), 0);
    // Due: fires once, then asks for nothing more.
    assert_eq!(app.poll_idle(t0 + Duration::from_secs(20), false), None);
    assert_eq!(idle.get(), 1);
    assert!(app.is_idle());
    assert_eq!(app.poll_idle(t0 + Duration::from_secs(60), false), None);
    assert_eq!(idle.get(), 1, "once per quiet period");
    // Input wakes it, once.
    app.pointer_moved(LogicalPoint::new(5.0, 5.0));
    app.pointer_moved(LogicalPoint::new(6.0, 5.0));
    assert_eq!(woke.get(), 1);
    assert!(!app.is_idle());
}

#[test]
fn without_a_hook_idleness_sets_no_deadline() {
    let mut app = WinitApp::new("idle hook", 320, 240).with_root(FlexContainer::col());
    let t0 = Instant::now();
    assert_eq!(app.poll_idle(t0, false), None);
    assert_eq!(app.poll_idle(t0 + Duration::from_secs(3600), false), None);
    assert!(!app.is_idle());
}

/// Review: `on_wake` alone has no idle time, so it never makes the app idle
/// (with a zero wait it used to fire on every quiet iteration).
#[test]
fn on_wake_alone_never_goes_idle() {
    let woke = Rc::new(Cell::new(0));
    let w = woke.clone();
    let mut app = WinitApp::new("idle hook", 320, 240)
        .with_root(FlexContainer::col())
        .with_on_wake(move || w.set(w.get() + 1));
    let t0 = Instant::now();
    assert_eq!(app.poll_idle(t0, false), None);
    assert_eq!(app.poll_idle(t0 + Duration::from_secs(3600), false), None);
    assert!(!app.is_idle());
    app.pointer_moved(LogicalPoint::new(5.0, 5.0));
    assert_eq!(woke.get(), 0);
}

#[test]
fn memory_report_lists_each_category() {
    use iron_engine_ui::render::GpuMemoryTracker;
    // Headless: no surface, no device yet; every category is there and zero.
    let app = WinitApp::new("idle hook", 320, 240)
        .with_root(FlexContainer::col())
        .with_gpu_memory_tracker(GpuMemoryTracker::new());
    let report = app.memory_report();
    assert!(report.tracking_enabled);
    assert_eq!(report.swapchain_estimate, 0, "no surface");
    assert_eq!(report.msaa_depth, 0, "the UI draws without MSAA or depth");
    assert_eq!(report.flat_damage_frame, 0);
    assert_eq!(report.effect_scratch, 0);
    assert_eq!(report.process_gpu, None, "no adapter yet");
}

/// Widgets that left work for the idle moment are told once the app has no
/// animation, no frame scheduled and a short time without input.
#[test]
fn widgets_waiting_for_idle_are_told_after_a_quiet_moment() {
    use iron_engine_ui::core::idle;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let mut app = WinitApp::new("idle signal", 320, 240).with_root(FlexContainer::col());
    let t0 = Instant::now();
    let ms = Duration::from_millis;
    assert_eq!(app.poll_idle_signal(t0, false, false), None, "nobody waits");
    assert!(
        idle::is_reported(),
        "the host says it tells its idle moments"
    );

    let woken = Arc::new(AtomicUsize::new(0));
    let count = woken.clone();
    idle::wake_when_idle(Arc::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
    }));
    // An animating iteration is not idle.
    assert_eq!(app.poll_idle_signal(t0, true, false), None);
    assert_eq!(woken.load(Ordering::SeqCst), 0);
    // Right after it: the loop is told when to look again.
    let due = app.poll_idle_signal(t0 + ms(10), false, false);
    assert!(due.is_some_and(|d| d > t0 + ms(10) && d <= t0 + ms(200)));
    assert_eq!(woken.load(Ordering::SeqCst), 0);
    // Quiet, but a frame is scheduled.
    assert_eq!(app.poll_idle_signal(t0 + ms(300), false, true), None);
    assert_eq!(woken.load(Ordering::SeqCst), 0);
    // Idle: told once.
    let before = idle::idle_count();
    assert_eq!(app.poll_idle_signal(t0 + ms(300), false, false), None);
    assert_eq!(woken.load(Ordering::SeqCst), 1);
    assert_eq!(idle::idle_count(), before + 1);
    assert_eq!(app.poll_idle_signal(t0 + ms(400), false, false), None);
    assert_eq!(idle::idle_count(), before + 1, "nobody waits any more");
}
