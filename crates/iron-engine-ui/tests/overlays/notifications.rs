//! Notification queue. `NotificationController` (queue, limit,
//! position, key-based deduplication with a counter, pause on hover), error that
//! never closes by itself (NN/g), deadlines as conductor timers under
//! `TestRuntime` (zero frames between deadlines), `Md3ToastHost` stacked by
//! spring, `Polite`/`Assertive` announcements, F6 without stealing focus and the matrix.

use crate::support;
use support::*;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use iron_engine_ui::core::accessibility::{take_announcements, AccessibilityRole, AccessibleLive};
use iron_engine_ui::core::conductor::{HeadlessHost, TestRuntime};
use iron_engine_ui::core::interaction::{take_focus_request, WidgetHitBox};
use iron_engine_ui::core::widget::FlexContainer;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::LayoutRect;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    Md3ToastHost, Notification, NotificationController, NotificationDuration, NotificationId,
    NotificationResult, Severity, SnackbarController, SnackbarMessage, ToastPosition,
};

const AREA: LayoutRect = LayoutRect {
    x: 0.0,
    y: 0.0,
    width: 800.0,
    height: 600.0,
};

type Log = Arc<Mutex<Vec<(NotificationId, String, NotificationResult)>>>;

fn logged(controller: &NotificationController) -> Log {
    let log: Log = Arc::default();
    let sink = log.clone();
    controller.set_on_result(move |a, r| {
        if let Ok(mut l) = sink.lock() {
            l.push((a.id, a.notification.message.clone(), r));
        }
    });
    log
}

fn results(log: &Log) -> Vec<(String, NotificationResult)> {
    log.lock()
        .map(|l| l.iter().map(|(_, m, r)| (m.clone(), *r)).collect())
        .unwrap_or_default()
}

fn host(controller: &NotificationController) -> Md3ToastHost {
    Md3ToastHost::new(controller.clone(), FlexContainer::col())
}

/// A host "frame" in the fixed area: layout, painting and hit boxes.
fn frame(h: &mut Md3ToastHost) -> Vec<WidgetHitBox> {
    let _ = std_layout(h, AREA.width);
    let (mut prims, mut text) = (Vec::new(), Vec::new());
    h.render(AREA, AREA, &ThemeManager::default(), &mut prims);
    h.render_overlay(AREA, AREA, &ThemeManager::default(), &mut prims);
    h.render_overlay_text(AREA, AREA, &ThemeManager::default(), &mut text);
    let mut hits = Vec::new();
    let mut boxes = std::collections::HashMap::new();
    h.collect_overlay_hit_boxes(AREA, AREA, &mut hits, &mut boxes);
    hits
}

fn overlay_text(h: &Md3ToastHost) -> Vec<String> {
    let mut text = Vec::new();
    h.render_overlay_text(AREA, AREA, &ThemeManager::default(), &mut text);
    text.iter().map(|t| t.text.to_string()).collect()
}

fn pointer(kind: DomEventKind, r: LayoutRect) -> DomEvent {
    let mut e = DomEvent::new(kind);
    let (x, y) = center(r);
    e.client_x = x;
    e.client_y = y;
    e
}

#[test]
fn five_equal_toasts_become_one_with_a_counter() -> Result<(), String> {
    let _rt = TestRuntime::new();
    let mut hh = HeadlessHost::new();
    let c = NotificationController::new();
    let log = logged(&c);
    let mut h = host(&c);
    let ids: Vec<_> = (0..5)
        .map(|_| c.show(Notification::info("New message").with_key("inbox")))
        .collect();
    assert!(ids.windows(2).all(|w| w[0] == w[1]), "same id for one key");
    assert_eq!(c.visible().len(), 1);
    assert_eq!(c.queued(), 0);
    assert_eq!(c.count(ids[0]), Some(5));
    h.tick(FRAME);
    frame(&mut h);
    assert_eq!(h.painted(), 1);
    assert!(
        overlay_text(&h).iter().any(|t| t.contains("×5")),
        "counter badge ×5: {:?}",
        overlay_text(&h)
    );
    // A different key stacks.
    c.show(Notification::info("Another").with_key("other"));
    assert_eq!(c.visible().len(), 2);
    let _ = hh.drain();
    assert!(results(&log).is_empty());
    Ok(())
}

#[test]
fn an_error_stays_for_a_minute_and_leaves_only_when_closed() {
    let rt = TestRuntime::new();
    let mut hh = HeadlessHost::new();
    let c = NotificationController::new();
    let log = logged(&c);
    // Even an explicit duration is ignored for errors (NN/g).
    let id = c.show(
        Notification::error("Failed to save")
            .with_duration(NotificationDuration::After(Duration::from_secs(1))),
    );
    assert_eq!(hh.time_until_next_timer(), None, "no timer for an error");
    for _ in 0..60 {
        rt.advance(Duration::from_secs(1));
        let _ = hh.drain();
    }
    assert_eq!(c.visible().len(), 1, "error still shown after 60 s");
    assert!(results(&log).is_empty());
    assert!(c.dismiss(id));
    assert_eq!(
        results(&log),
        vec![("Failed to save".to_owned(), NotificationResult::Dismissed)]
    );
    // Info/success/warning defaults are 4–6 s.
    assert_eq!(
        Severity::Success.default_duration(),
        Some(Duration::from_secs(4))
    );
    assert_eq!(
        Severity::Info.default_duration(),
        Some(Duration::from_secs(5))
    );
    assert_eq!(
        Severity::Warning.default_duration(),
        Some(Duration::from_secs(6))
    );
    assert_eq!(Severity::Error.default_duration(), None);
}

#[test]
fn hover_pauses_the_timers_and_leaving_resumes_with_what_was_left() -> Result<(), String> {
    let rt = TestRuntime::new();
    let mut hh = HeadlessHost::new();
    let c = NotificationController::new();
    let log = logged(&c);
    let mut h = host(&c);
    let id = c.show(Notification::info("Pausable")); // 5 s
    h.tick(FRAME);
    let hits = frame(&mut h);
    let toast = hits.first().ok_or("toast hit box")?.clone();
    assert!(toast.is_focusable);
    rt.advance(Duration::from_secs(3));
    let _ = hh.drain();
    h.dispatch_event_to_target(
        toast.id,
        &pointer(DomEventKind::PointerEnter, toast.rect),
        toast.rect,
    );
    assert!(c.is_paused());
    assert_eq!(hh.time_until_next_timer(), None, "paused: no timer armed");
    rt.advance(Duration::from_secs(30));
    let _ = hh.drain();
    assert_eq!(c.visible().len(), 1, "paused toast survives");
    assert_eq!(c.remaining(id), Some(Duration::from_secs(2)));
    h.dispatch_event_to_target(
        toast.id,
        &pointer(DomEventKind::PointerLeave, toast.rect),
        toast.rect,
    );
    assert!(!c.is_paused());
    rt.advance(Duration::from_millis(1_900));
    let _ = hh.drain();
    assert!(results(&log).is_empty(), "resumed with 2 s left");
    rt.advance(Duration::from_millis(100));
    let _ = hh.drain();
    assert_eq!(
        results(&log),
        vec![("Pausable".to_owned(), NotificationResult::TimedOut)]
    );
    // Focus inside the stack pauses too.
    let id = c.show(Notification::info("Focus"));
    h.tick(FRAME);
    let hits = frame(&mut h);
    let toast = hits.last().ok_or("toast")?.clone();
    h.dispatch_event_to_target(toast.id, &DomEvent::new(DomEventKind::Focus), toast.rect);
    assert!(c.is_paused());
    h.dispatch_event_to_target(toast.id, &DomEvent::new(DomEventKind::Blur), toast.rect);
    assert!(!c.is_paused());
    assert!(c.dismiss(id));
    Ok(())
}

#[test]
fn max_visible_and_queue_order() {
    let _rt = TestRuntime::new();
    let _hh = HeadlessHost::new();
    let c = NotificationController::new();
    assert_eq!(c.max_visible(), 3);
    let log = logged(&c);
    let ids: Vec<_> = (1..=5)
        .map(|i| c.show(Notification::error(format!("E{i}"))))
        .collect();
    let visible: Vec<_> = c.visible().iter().map(|a| a.id).collect();
    assert_eq!(visible, ids[..3].to_vec());
    assert_eq!(c.queued_ids(), ids[3..].to_vec());
    // Closing the middle one promotes the oldest queued, in order.
    assert!(c.dismiss(ids[1]));
    let visible: Vec<_> = c.visible().iter().map(|a| a.id).collect();
    assert_eq!(visible, vec![ids[0], ids[2], ids[3]]);
    assert_eq!(c.queued_ids(), vec![ids[4]]);
    // A queued one can be dismissed too; raising the limit promotes.
    c.set_max_visible(5);
    assert_eq!(c.visible().len(), 4);
    c.clear();
    assert!(c.visible().is_empty() && c.queued() == 0);
    let r = results(&log);
    assert_eq!(
        r.first(),
        Some(&("E2".to_owned(), NotificationResult::Dismissed))
    );
    assert_eq!(
        r.iter()
            .filter(|(_, x)| *x == NotificationResult::Cleared)
            .count(),
        4
    );
}

#[test]
fn zero_frames_and_no_wakes_between_timers() -> Result<(), String> {
    let rt = TestRuntime::new();
    let mut hh = HeadlessHost::new();
    let c = NotificationController::new();
    let log = logged(&c);
    let mut h = host(&c);
    let wakes = Arc::new(AtomicUsize::new(0));
    let w = wakes.clone();
    h.set_wakeup_notifier(Arc::new(move || {
        w.fetch_add(1, Ordering::SeqCst);
    }));
    c.show(Notification::success("Saved")); // 4 s
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "show wakes the host once");
    frame(&mut h);
    let enter = settle(&mut h).ok_or("enter never settles")?;
    assert!(enter > 1, "the enter spring ran ({enter} frames)");
    assert_eq!(hh.time_until_next_timer(), Some(Duration::from_secs(4)));
    // Resting: nothing ticks, nothing wakes, until the conductor timer.
    let before = wakes.load(Ordering::SeqCst);
    for _ in 0..39 {
        rt.advance(Duration::from_millis(100));
        let _ = hh.drain();
        assert!(!h.tick(FRAME), "ticking while the toast rests");
    }
    assert_eq!(wakes.load(Ordering::SeqCst), before, "no wake at rest");
    assert!(results(&log).is_empty());
    rt.advance(Duration::from_millis(100));
    let _ = hh.drain();
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        before + 1,
        "the deadline wakes once"
    );
    assert_eq!(
        results(&log),
        vec![("Saved".to_owned(), NotificationResult::TimedOut)]
    );
    assert!(h.tick(FRAME), "the exit animates");
    settle(&mut h).ok_or("exit never settles")?;
    assert_eq!(h.painted(), 0);
    assert_eq!(hh.time_until_next_timer(), None);
    assert_idle(&mut h, AREA)
}

#[test]
fn a11y_live_regions_roles_and_focus_is_never_stolen() -> Result<(), String> {
    let _rt = TestRuntime::new();
    let _hh = HeadlessHost::new();
    let c = NotificationController::new();
    let mut h = host(&c);
    let _ = take_announcements();
    c.show(Notification::info("Info"));
    c.show(Notification::success("Ok"));
    c.show(
        Notification::error("Error")
            .with_title("Failure")
            .with_action_label("Retry"),
    );
    h.tick(FRAME);
    let said = take_announcements();
    let live = |text: &str| said.iter().find(|a| a.text.contains(text)).map(|a| a.live);
    assert_eq!(live("Info"), Some(AccessibleLive::Polite));
    assert_eq!(live("Ok"), Some(AccessibleLive::Polite));
    assert_eq!(live("Failure. Error"), Some(AccessibleLive::Assertive));
    // Showing never requests focus.
    assert_eq!(take_focus_request(), None);
    frame(&mut h);
    let nodes = h.virtual_accessibility_nodes(AREA);
    let roles: Vec<_> = nodes
        .iter()
        .filter(|n| n.role != AccessibilityRole::Button)
        .map(|n| n.role)
        .collect();
    assert_eq!(
        roles,
        vec![
            AccessibilityRole::Status,
            AccessibilityRole::Status,
            AccessibilityRole::Alert
        ]
    );
    assert!(
        nodes.iter().all(|n| n.live.is_none()),
        "read once, by announce()"
    );
    assert!(nodes.iter().any(|n| n.label.as_deref() == Some("Retry")));
    assert_eq!(
        nodes
            .iter()
            .filter(|n| n.label.as_deref() == Some("Close"))
            .count(),
        3
    );
    // Dedupe re-announces with the counter.
    c.show(Notification::warning("Quota").with_key("q"));
    c.show(Notification::warning("Quota").with_key("q"));
    c.set_max_visible(5);
    h.tick(FRAME);
    let said = take_announcements();
    assert!(said
        .iter()
        .any(|a| a.text.contains("×2") && a.live == AccessibleLive::Assertive));
    // F6 (global, unmodified) moves focus into the stack: the newest toast.
    let newest = h.toast_ids().last().map(|t| t.1).ok_or("toast")?;
    let boxes = std::collections::HashMap::new();
    assert_eq!(
        h.handle_global_shortcut(&key(117), &boxes),
        EventResponse::Consumed
    );
    assert_eq!(take_focus_request(), Some(newest));
    // Escape inside a toast closes it; Enter performs the action.
    let ids = h.toast_ids();
    let (error_id, ..) = ids.get(2).copied().ok_or("error toast")?;
    assert_eq!(
        h.dispatch_to_toast(error_id, &key(ENTER), AREA),
        EventResponse::Consumed
    );
    assert!(c.visible().iter().all(|a| a.id != error_id));
    let (info_id, ..) = ids.first().copied().ok_or("info toast")?;
    h.dispatch_to_toast(info_id, &key(ESCAPE), AREA);
    assert!(c.visible().iter().all(|a| a.id != info_id));
    Ok(())
}

#[test]
fn six_positions_and_stack_order() -> Result<(), String> {
    let _rt = TestRuntime::new();
    let _hh = HeadlessHost::new();
    let c = NotificationController::new();
    let mut h = host(&c);
    let a = c.show(Notification::error("A"));
    let b = c.show(Notification::error("B"));
    for position in ToastPosition::ALL {
        c.set_position(position);
        h.tick(FRAME);
        frame(&mut h);
        settle(&mut h).ok_or("settle")?;
        let rects = h.toast_rects(AREA);
        let ra = rects.iter().find(|r| r.0 == a).map(|r| r.1).ok_or("a")?;
        let rb = rects.iter().find(|r| r.0 == b).map(|r| r.1).ok_or("b")?;
        assert!(AREA.contains_point(ra.x, ra.y) && AREA.contains_point(rb.x + rb.width, rb.y));
        // Newest at the anchoring edge.
        if position.is_top() {
            assert!(rb.y < ra.y, "{position:?}");
            assert!((rb.y - 16.0).abs() < 0.5, "{position:?}");
        } else {
            assert!(rb.y > ra.y, "{position:?}");
            assert!((rb.y + rb.height - (AREA.height - 16.0)).abs() < 0.5);
        }
        let cx = rb.x + rb.width * 0.5;
        match position {
            ToastPosition::TopStart | ToastPosition::BottomStart => {
                assert!((rb.x - 16.0).abs() < 0.5)
            }
            ToastPosition::TopCenter | ToastPosition::BottomCenter => {
                assert!((cx - AREA.width * 0.5).abs() < 0.5)
            }
            _ => assert!((rb.x + rb.width - (AREA.width - 16.0)).abs() < 0.5),
        }
        assert!(
            ra.y + ra.height <= rb.y || rb.y + rb.height <= ra.y,
            "no overlap"
        );
    }
    Ok(())
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
fn reduced_motion_snaps_and_workers_can_show() -> Result<(), String> {
    let rt = TestRuntime::new();
    let mut hh = HeadlessHost::new();
    let c = NotificationController::new();
    let log = logged(&c);
    let mut h = host(&c);
    h.set_reduced_motion(true);
    // Shown from a worker thread: the timer is armed through the stored
    // MainHandle and the host is woken by the notifier.
    fn assert_send_sync<T: Send + Sync>(_: &T) {}
    assert_send_sync(&c);
    let worker = c.clone();
    std::thread::spawn(move || {
        worker.show(Notification::info("From worker"));
    })
    .join()
    .map_err(|_| "worker panicked")?;
    assert_eq!(c.visible().len(), 1);
    assert!(h.tick(FRAME) || h.painted() == 1);
    assert!(!h.tick(FRAME), "reduced motion: no animation frames");
    assert_eq!(h.painted(), 1);
    rt.advance(Duration::from_secs(5));
    let _ = hh.drain();
    assert_eq!(
        results(&log),
        vec![("From worker".to_owned(), NotificationResult::TimedOut)]
    );
    h.tick(FRAME);
    assert_eq!(h.painted(), 0, "reduced motion: leaves at once");
    Ok(())
}

#[test]
fn snackbar_is_a_facade_over_the_controller() {
    let _rt = TestRuntime::new();
    let _hh = HeadlessHost::new();
    let s = SnackbarController::new();
    let core = s.notifications();
    assert_eq!(core.max_visible(), 1);
    assert_eq!(core.position(), ToastPosition::BottomCenter);
    s.show(SnackbarMessage::new("One"));
    s.show(SnackbarMessage::new("Two"));
    assert_eq!(core.visible().len(), 1);
    assert_eq!(core.queued(), 1);
    assert_eq!(
        core.visible()
            .first()
            .map(|a| a.notification.message.clone()),
        Some("One".to_owned())
    );
}

#[test]
fn matrix_lays_out_toasts_and_rests() -> Result<(), String> {
    for case in matrix() {
        let _rt = TestRuntime::new();
        let _hh = HeadlessHost::new();
        let c = NotificationController::new();
        let mut h = host(&c);
        c.show(
            Notification::warning("A message long enough to wrap onto two lines")
                .with_title("Notice")
                .with_action_label("View"),
        );
        c.show(Notification::error("Error").with_key("e"));
        c.show(Notification::error("Error").with_key("e"));
        let _ = layout(&mut h, AREA.width, case.metrics)?;
        h.tick(FRAME);
        let (mut prims, mut text) = (Vec::new(), Vec::new());
        h.render(AREA, AREA, &ThemeManager::default(), &mut prims);
        h.render_overlay(AREA, AREA, &ThemeManager::default(), &mut prims);
        h.render_overlay_text(AREA, AREA, &ThemeManager::default(), &mut text);
        assert!(!prims.is_empty() && !text.is_empty(), "{case:?}");
        settle(&mut h).ok_or("settle")?;
        for (_, r) in h.toast_rects(AREA) {
            assert!(r.height >= 48.0, "{case:?}: {r:?}");
            assert!(r.width <= 360.0 && r.x >= 0.0 && r.x + r.width <= AREA.width);
        }
        let nodes = h.virtual_accessibility_nodes(AREA);
        assert!(nodes.iter().all(|n| n.label.is_some()), "{case:?}");
        assert_idle(&mut h, AREA)?;
    }
    Ok(())
}
