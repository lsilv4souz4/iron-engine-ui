use super::*;
use crate::core::widget::EventResponse;
use crate::js::events::set_scroll_gesture_active;

const FRAME: f32 = 1.0 / 60.0;

/// Ticks until the controller settles; returns the number of frames.
fn settle(c: &mut ScrollController, snap: &dyn SnapSource) -> usize {
    let mut frames = 0;
    while c.tick(FRAME, snap) {
        frames += 1;
        assert!(frames < 600, "settles within ten seconds");
    }
    frames
}

fn spring_view() -> ScrollController {
    let mut c = ScrollController::new().with_overscroll(OverscrollEffect::Spring);
    c.set_extents((100.0, 400.0), (100.0, 2000.0));
    c
}

#[test]
fn offsets_clamp_to_content_and_state_follows() {
    let state = ScrollState::new();
    let mut c = ScrollController::new().with_state(state.clone());
    c.set_extents((100.0, 100.0), (100.0, 400.0));
    assert!(c.scroll_by(0.0, 1000.0));
    assert_eq!(c.offset(), (0.0, 300.0));
    assert_eq!(state.offset(), 300.0);
    assert!(!c.scroll_by(50.0, 0.0), "horizontal is off");
    assert!(c.set_extents((100.0, 100.0), (100.0, 200.0)));
    assert_eq!(c.offset_y(), 100.0);
    assert!(!c.scroll_to(f32::NAN, f32::INFINITY));
}

#[test]
fn a_state_request_is_applied_on_the_next_measure() {
    let state = ScrollState::new();
    let mut c = ScrollController::new().with_state(state.clone());
    c.set_extents((100.0, 100.0), (100.0, 400.0));
    c.scroll_by(0.0, 250.0);
    state.request_scroll_to(0.0, 0.0);
    assert_eq!(state.offset(), 250.0, "the request waits for a measure");
    assert!(c.set_extents((100.0, 100.0), (100.0, 400.0)));
    assert_eq!(c.offset_y(), 0.0);
    assert_eq!(state.offset(), 0.0);
    assert!(state.take_scroll_request().is_none());
}

#[test]
fn keys_wheel_reveal_and_thumb() {
    let mut c = ScrollController::new().with_horizontal(true);
    c.set_extents((100.0, 100.0), (300.0, 500.0));
    assert!(c.handle_key(KeyCode::PageDown));
    assert_eq!(c.offset_y(), 80.0);
    assert!(c.handle_key(KeyCode::End));
    assert_eq!(c.offset_y(), 400.0);
    assert!(c.handle_key(KeyCode::ArrowRight));
    assert_eq!(c.offset_x(), 40.0);
    assert!(
        c.handle_wheel(0.0, -60.0, true),
        "Shift+wheel scrolls sideways"
    );
    assert_eq!(c.offset(), (100.0, 400.0));
    assert!(c.reveal(LayoutRect::new(0.0, 10.0, 50.0, 20.0)));
    assert_eq!(c.offset(), (0.0, 10.0));
    let t = c.thumb(
        ScrollAxis::Vertical,
        LayoutRect::new(0.0, 0.0, 100.0, 100.0),
    );
    assert_eq!(t.map(|r| r.x), Some(94.0));
    assert!(c
        .thumb(
            ScrollAxis::Horizontal,
            LayoutRect::new(0.0, 0.0, 100.0, 100.0)
        )
        .is_some());
    assert_eq!(c.paint_offset(), (-0.0, -10.0));
}

#[test]
fn a_plain_controller_never_stretches_and_never_needs_frames() {
    let mut c = ScrollController::new();
    c.set_extents((100.0, 400.0), (100.0, 2000.0));
    assert!(
        !c.handle_wheel(0.0, 120.0, false),
        "at the top: nothing to do"
    );
    assert_eq!(c.overscroll(), (0.0, 0.0));
    assert!(!c.tick(FRAME, &NoSnap));
}

#[test]
fn wheeling_past_the_top_stretches_with_resistance_and_springs_back() {
    let mut c = spring_view();
    assert!(
        c.handle_wheel(0.0, 40.0, false),
        "the stretch counts as a scroll"
    );
    let first = -c.overscroll().1;
    assert!((first - rubber_band(40.0, 400.0)).abs() < 0.01, "{first}");
    assert_eq!(c.offset_y(), 0.0, "the offset stays in range");
    assert_eq!(c.paint_offset().1, first, "the content is drawn lower");
    assert!(c.handle_wheel(0.0, 40.0, false));
    let second = -c.overscroll().1 - first;
    assert!(
        second < first,
        "each notch stretches less: {second} < {first}"
    );
    // Held while the wheel keeps coming, then released and settled.
    assert!(c.tick(FRAME, &NoSnap));
    let held = c.overscroll().1;
    assert_eq!(held, -(first + second), "held for the wheel idle time");
    let frames = settle(&mut c, &NoSnap);
    assert!(frames > 10, "springs back over several frames: {frames}");
    assert_eq!(c.overscroll(), (0.0, 0.0));
    assert!(!c.tick(FRAME, &NoSnap), "zero work at rest");
}

#[test]
fn scrolling_back_undoes_the_stretch_first() {
    let mut c = spring_view();
    c.handle_wheel(0.0, 80.0, false);
    let stretch = c.overscroll().1;
    assert!(stretch < 0.0);
    // The same input back returns exactly to the edge.
    assert!(c.handle_wheel(0.0, -80.0, false));
    assert!(c.overscroll().1.abs() < 0.01, "{:?}", c.overscroll());
    assert!(c.offset_y() < 0.5);
    // More than that scrolls the content.
    c.handle_wheel(0.0, 40.0, false);
    assert!(c.handle_wheel(0.0, -140.0, false));
    assert_eq!(c.overscroll().1, 0.0);
    assert!(c.offset_y() > 50.0, "{}", c.offset_y());
}

#[test]
fn reduced_motion_or_nothing_to_scroll_means_no_stretch() {
    let mut c = spring_view();
    c.set_reduced_motion(true);
    assert!(!c.handle_wheel(0.0, 40.0, false));
    assert_eq!(c.overscroll(), (0.0, 0.0));
    let mut short = ScrollController::new().with_overscroll(OverscrollEffect::Spring);
    short.set_extents((100.0, 400.0), (100.0, 300.0));
    assert!(
        !short.handle_wheel(0.0, 40.0, false),
        "content that fits does not bounce (iOS alwaysBounceVertical off)"
    );
}

#[test]
fn a_touch_gesture_holds_the_stretch_until_the_finger_lifts() {
    let mut c = spring_view();
    set_scroll_gesture_active(true);
    c.handle_wheel(0.0, 60.0, false);
    let stretch = c.overscroll().1;
    for _ in 0..30 {
        assert!(c.tick(FRAME, &NoSnap));
    }
    assert_eq!(c.overscroll().1, stretch, "held under the finger");
    set_scroll_gesture_active(false);
    assert!(c.end_gesture(0.0, 0.0, &NoSnap));
    assert!(c.tick(FRAME, &NoSnap));
    assert!(c.overscroll().1 > stretch, "springing back");
    settle(&mut c, &NoSnap);
    assert_eq!(c.overscroll(), (0.0, 0.0));
}

#[test]
fn a_gesture_that_ends_elsewhere_still_releases_the_stretch() {
    let mut c = spring_view();
    set_scroll_gesture_active(true);
    c.handle_wheel(0.0, 60.0, false);
    set_scroll_gesture_active(false);
    // No ScrollEnd reached this view: the tick sees the gesture is over.
    settle(&mut c, &NoSnap);
    assert_eq!(c.overscroll(), (0.0, 0.0));
}

#[test]
fn a_release_with_speed_flings_and_a_fling_into_the_edge_bounces() {
    let mut c = spring_view();
    set_scroll_gesture_active(true);
    c.handle_wheel(0.0, -10.0, false);
    set_scroll_gesture_active(false);
    // Finger moving up at 1500 dp/s: the content keeps going down the page.
    assert!(c.end_gesture(0.0, -1500.0, &NoSnap));
    c.tick(FRAME, &NoSnap);
    let early = c.offset_y();
    c.tick(FRAME, &NoSnap);
    assert!(c.offset_y() > early, "momentum");
    settle(&mut c, &NoSnap);
    let rest = c.offset_y();
    // iOS deceleration: about v / k = 750 dp.
    assert!((700.0..800.0).contains(&rest), "{rest}");

    // A fast fling toward the end hits it and stretches past it.
    let mut c = spring_view();
    c.scroll_to(0.0, 1500.0);
    set_scroll_gesture_active(true);
    c.handle_wheel(0.0, -10.0, false);
    set_scroll_gesture_active(false);
    c.end_gesture(0.0, -4000.0, &NoSnap);
    let mut peak: f32 = 0.0;
    while c.tick(FRAME, &NoSnap) {
        peak = peak.max(c.overscroll().1);
    }
    assert!(
        peak > 5.0,
        "the fling's speed went into the stretch: {peak}"
    );
    assert_eq!(c.offset_y(), 1600.0);
    assert_eq!(c.overscroll(), (0.0, 0.0));
}

#[test]
fn only_the_last_controller_to_move_flings() {
    let mut inner = spring_view();
    let mut outer = spring_view();
    set_scroll_gesture_active(true);
    inner.handle_wheel(0.0, -20.0, false);
    outer.handle_wheel(0.0, -20.0, false);
    set_scroll_gesture_active(false);
    assert!(inner.end_gesture(0.0, -2000.0, &NoSnap));
    assert!(outer.end_gesture(0.0, -2000.0, &NoSnap));
    assert!(!inner.tick(FRAME, &NoSnap), "the inner one did not fling");
    assert!(
        outer.tick(FRAME, &NoSnap),
        "the outer one moved last: it flings"
    );
}

#[test]
fn nested_wheel_scrolls_the_inner_view_then_the_outer_then_stretches_the_inner() {
    let mut inner = spring_view();
    let mut outer = spring_view();
    // Both at the top; a wheel down (content toward the end).
    let offer = |inner: &mut ScrollController, outer: &mut ScrollController, dy: f32| {
        chain_wheel(|| {
            if inner.handle_wheel(0.0, dy, false) || outer.handle_wheel(0.0, dy, false) {
                EventResponse::Consumed
            } else {
                EventResponse::Ignored
            }
        })
    };
    assert_eq!(
        offer(&mut inner, &mut outer, -100.0),
        EventResponse::Consumed
    );
    assert_eq!(
        (inner.offset_y(), outer.offset_y()),
        (100.0, 0.0),
        "inner first"
    );
    inner.scroll_to(0.0, 1600.0);
    assert_eq!(
        offer(&mut inner, &mut outer, -100.0),
        EventResponse::Consumed
    );
    assert_eq!(
        outer.offset_y(),
        100.0,
        "the inner one is at its end: the outer scrolls"
    );
    assert_eq!(
        inner.overscroll().1,
        0.0,
        "and the inner one does not stretch"
    );
    outer.scroll_to(0.0, 1600.0);
    assert_eq!(
        offer(&mut inner, &mut outer, -100.0),
        EventResponse::Consumed
    );
    assert!(
        inner.overscroll().1 > 0.0,
        "nobody can scroll: the innermost stretches"
    );
    assert_eq!(outer.overscroll().1, 0.0);
}

fn every_100() -> SnapList {
    let mut list = SnapList::new();
    for i in 0..=20 {
        list.push(ScrollAxis::Vertical, i as f32 * 100.0);
    }
    list.finish();
    list
}

#[test]
fn mandatory_snap_after_a_fling_rests_on_a_snap_point_ahead() {
    let snaps = every_100();
    let mut c = spring_view();
    c.set_snap_type(SnapType::Mandatory(SnapAxis::Y));
    set_scroll_gesture_active(true);
    c.handle_wheel(0.0, -30.0, false);
    set_scroll_gesture_active(false);
    c.end_gesture(0.0, -600.0, &snaps);
    settle(&mut c, &snaps);
    let rest = c.offset_y();
    assert_eq!(rest % 100.0, 0.0, "{rest}");
    assert!(
        rest >= 300.0,
        "near the fling's natural end (about 330): {rest}"
    );

    // A slow release snaps to the nearest point.
    c.scroll_to(0.0, 140.0);
    set_scroll_gesture_active(true);
    c.handle_wheel(0.0, -1.0, false);
    set_scroll_gesture_active(false);
    c.end_gesture(0.0, 0.0, &snaps);
    settle(&mut c, &snaps);
    assert_eq!(c.offset_y(), 100.0);
}

#[test]
fn a_wheel_run_snaps_in_its_direction_once_it_stops() {
    let snaps = every_100();
    let mut c = spring_view();
    c.set_snap_type(SnapType::Mandatory(SnapAxis::Y));
    c.handle_wheel(0.0, -40.0, false);
    assert_eq!(c.offset_y(), 40.0);
    settle(&mut c, &snaps);
    assert_eq!(
        c.offset_y(),
        100.0,
        "one notch moves to the next point, not back to 0"
    );
}

#[test]
fn keyboard_lines_go_to_the_next_snap_point_and_proximity_lets_go_far_away() {
    let snaps = every_100();
    let mut c = spring_view();
    c.set_snap_type(SnapType::Mandatory(SnapAxis::Y));
    assert!(c.handle_key_with(KeyCode::ArrowDown, &snaps));
    assert_eq!(c.offset_y(), 100.0);
    assert!(c.handle_key_with(KeyCode::ArrowUp, &snaps));
    assert_eq!(c.offset_y(), 0.0);

    let mut far = SnapList::new();
    far.push(ScrollAxis::Vertical, 0.0);
    far.push(ScrollAxis::Vertical, 1000.0);
    far.finish();
    let mut c = spring_view();
    c.set_snap_type(SnapType::Proximity(SnapAxis::Y));
    c.handle_key_with(KeyCode::PageDown, &far);
    assert_eq!(c.offset_y(), 320.0, "no point within 30% of the viewport");
}

#[test]
fn smooth_scroll_uses_the_motion_scheme_and_never_overshoots() {
    let mut standard = spring_view();
    assert!(standard.scroll_to_with(0.0, 1000.0, ScrollBehavior::Smooth, &NoSnap));
    assert_eq!(standard.offset_y(), 0.0, "starts from where it is");
    let mut max: f32 = 0.0;
    let mut frames = 0;
    while standard.tick(FRAME, &NoSnap) {
        max = max.max(standard.offset_y());
        frames += 1;
    }
    assert!(max <= 1000.0, "{max}");
    assert_eq!(standard.offset_y(), 1000.0);
    let mut expressive = spring_view();
    expressive.set_motion_scheme(MotionScheme::Expressive);
    expressive.scroll_to_with(0.0, 1000.0, ScrollBehavior::Smooth, &NoSnap);
    let slower = settle(&mut expressive, &NoSnap);
    assert!(
        slower > frames,
        "Expressive's softer spring: {slower} > {frames}"
    );

    let mut reduced = spring_view();
    reduced.set_reduced_motion(true);
    reduced.scroll_to_with(0.0, 1000.0, ScrollBehavior::Smooth, &NoSnap);
    assert_eq!(reduced.offset_y(), 1000.0, "reduced motion: instant");
    assert!(!reduced.tick(FRAME, &NoSnap));
}

#[test]
fn scroll_into_view_places_the_rect_like_cssom() {
    let rect = LayoutRect::new(0.0, 1000.0, 100.0, 100.0);
    let mut c = spring_view();
    let place = |c: &mut ScrollController, block| {
        c.scroll_to(0.0, 0.0);
        c.scroll_into_view(
            rect,
            ScrollAlign::Nearest,
            block,
            ScrollBehavior::Instant,
            &NoSnap,
        );
        c.offset_y()
    };
    assert_eq!(place(&mut c, ScrollAlign::Start), 1000.0);
    assert_eq!(place(&mut c, ScrollAlign::Center), 850.0);
    assert_eq!(place(&mut c, ScrollAlign::End), 700.0);
    assert_eq!(place(&mut c, ScrollAlign::Nearest), 700.0);
}

#[test]
fn state_requests_can_be_smooth_or_ask_for_a_widget() {
    let state = ScrollState::new();
    let mut c = ScrollController::new()
        .with_overscroll(OverscrollEffect::Spring)
        .with_state(state.clone());
    c.set_extents((100.0, 400.0), (100.0, 2000.0));
    state.request_scroll_to_with(0.0, 500.0, ScrollBehavior::Smooth);
    c.set_extents((100.0, 400.0), (100.0, 2000.0));
    assert!(c.offset_y() < 500.0, "animating, not jumped");
    settle(&mut c, &NoSnap);
    assert_eq!(state.offset(), 500.0);
    state.request_scroll_into_view(
        WidgetId(7),
        ScrollAlign::Nearest,
        ScrollAlign::Start,
        ScrollBehavior::Instant,
    );
    c.set_extents((100.0, 400.0), (100.0, 2000.0));
    assert!(matches!(
        c.take_into_view(),
        Some(ScrollRequest::IntoView {
            target: WidgetId(7),
            ..
        })
    ));
}

#[test]
fn a_key_jump_past_the_edge_bounces() {
    let mut c = spring_view();
    c.scroll_to(0.0, 1590.0);
    assert!(c.handle_key(KeyCode::PageDown));
    assert_eq!(c.offset_y(), 1600.0);
    let mut peak: f32 = 0.0;
    while c.tick(FRAME, &NoSnap) {
        peak = peak.max(c.overscroll().1);
    }
    assert!(peak > 5.0 && peak < 40.0, "a small bounce: {peak}");
    assert!(
        c.handle_key(KeyCode::ArrowDown),
        "at the edge an arrow still answers with a bounce"
    );
    assert_eq!(c.offset_y(), 1600.0);
    settle(&mut c, &NoSnap);
    assert_eq!(c.overscroll(), (0.0, 0.0));
}

#[test]
fn the_thumb_shortens_against_the_edge_while_stretched() {
    let track = LayoutRect::new(0.0, 0.0, 100.0, 400.0);
    let mut c = spring_view();
    let rest = c.thumb(ScrollAxis::Vertical, track);
    assert_eq!(
        rest,
        c.thumb_styled(ScrollAxis::Vertical, track, &ScrollbarStyle::default())
    );
    c.handle_wheel(0.0, 100.0, false);
    let squeezed = c.thumb(ScrollAxis::Vertical, track);
    assert!(squeezed.map(|r| r.height) < rest.map(|r| r.height));
    assert_eq!(squeezed.map(|r| r.y), Some(0.0));
    let wide = ScrollbarStyle {
        thickness: 10.0,
        margin: 0.0,
        ..ScrollbarStyle::default()
    };
    c.scroll_to(0.0, 0.0);
    settle(&mut c, &NoSnap);
    assert_eq!(
        c.thumb_styled(ScrollAxis::Vertical, track, &wide)
            .map(|r| (r.x, r.width)),
        Some((90.0, 10.0))
    );
}

#[test]
fn shift_by_moves_a_running_fling_with_the_offset() {
    let mut c = spring_view();
    c.scroll_to_with(0.0, 1000.0, ScrollBehavior::Smooth, &NoSnap);
    c.tick(FRAME, &NoSnap);
    c.shift_by(0.0, 100.0);
    assert!(c.is_animating(), "an anchor correction does not stop it");
    settle(&mut c, &NoSnap);
    assert_eq!(c.offset_y(), 1100.0);
}

/// A scroll asked through the state far down a very long content
/// (here the hot-state restore of a saved place) reaches the view to the
/// dp: the request carries `f64`, not an `f32` 32 dp apart at 520 million dp.
#[test]
#[cfg(debug_assertions)]
fn a_restored_long_offset_reaches_the_view_exactly() {
    use crate::core::hot_state::{capture_state, clear_slots, restore_state, StateSnapshot};
    clear_slots();
    let state = ScrollState::named("t/long");
    let mut c = ScrollController::new().with_state(state.clone());
    c.set_extents_precise((100.0, 400.0), (100.0, 52.0 * 10_000_000.0));
    let mut snap = StateSnapshot::default();
    snap.insert("@scroll/t/long".to_string(), "0,519999549".to_string());
    assert_eq!(restore_state(&snap).restored, 1);
    c.set_extents_precise((100.0, 400.0), (100.0, 52.0 * 10_000_000.0));
    assert_eq!(c.offset_precise().1, 519_999_549.0, "the view went there");
    assert_eq!(state.offset_precise().1, 519_999_549.0);
    // The saved place is exact as well.
    assert_eq!(capture_state().get("@scroll/t/long"), Some("0,519999549"));
    clear_slots();
}

/// `request_scroll_to_precise` lands to the dp far down; the `f32`
/// request still works and rounds as before.
#[test]
fn a_precise_state_request_lands_exactly_and_the_f32_one_still_works() {
    let state = ScrollState::new();
    let mut c = ScrollController::new().with_state(state.clone());
    let content = (100.0, 52.0 * 10_000_000.0);
    c.set_extents_precise((100.0, 400.0), content);
    state.request_scroll_to_precise(0.0, 519_999_549.0, ScrollBehavior::Instant);
    c.set_extents_precise((100.0, 400.0), content);
    assert_eq!(c.offset_precise().1, 519_999_549.0);
    state.request_scroll_to_precise(f64::NAN, 400_000_001.0, ScrollBehavior::Smooth);
    c.set_extents_precise((100.0, 400.0), content);
    settle(&mut c, &NoSnap);
    assert_eq!(c.offset_precise(), (0.0, 400_000_001.0), "smooth, exact");
    state.request_scroll_to(0.0, 1_000.0);
    c.set_extents_precise((100.0, 400.0), content);
    assert_eq!(c.offset_precise().1, 1_000.0, "the f32 request still works");
}

#[test]
#[cfg(debug_assertions)]
fn named_scroll_state_round_trips_and_pending_applies_at_creation() {
    use crate::core::hot_state::{capture_state, clear_slots, restore_state};
    clear_slots();
    let first = ScrollState::named("t/list");
    first.store(3.0, 40.0);
    let snap = capture_state();
    assert_eq!(snap.get("@scroll/t/list"), Some("3,40"));
    drop(first);

    // The old view is gone: restoring now waits for the next creation.
    clear_slots();
    let report = restore_state(&snap);
    assert_eq!(report.pending, 1);
    assert_eq!(report.restored, 0);

    let second = ScrollState::named("t/list");
    assert_eq!((second.offset_x(), second.offset()), (3.0, 40.0));
    assert_eq!(
        second.take_scroll_request(),
        Some(ScrollRequest::ToPrecise {
            x: 3.0,
            y: 40.0,
            behavior: ScrollBehavior::Instant
        }),
        "the restore also asks the view to scroll there (exactly)"
    );

    // A live state restores directly.
    second.store(0.0, 0.0);
    let report = restore_state(&snap);
    assert_eq!(report.restored, 1);
    assert_eq!((second.offset_x(), second.offset()), (3.0, 40.0));
    clear_slots();
}

/// A content of 10 million rows of 52 dp (520 million dp, where an
/// `f32` is 32 dp apart) scrolls to the exact dp.
fn long_view() -> ScrollController {
    let mut c = ScrollController::new().with_overscroll(OverscrollEffect::Spring);
    c.set_extents_precise((100.0, 400.0), (100.0, 52.0 * 10_000_000.0));
    c
}

#[test]
fn a_long_content_keeps_exact_offsets() {
    let mut c = long_view();
    let max = 52.0 * 10_000_000.0 - 400.0;
    assert_eq!(c.max_offset_precise().1, max);
    assert!(c.handle_key(KeyCode::End));
    assert_eq!(c.offset_precise().1, max);
    // A wheel step of 10 dp is 10 dp, not 0 or 32.
    assert!(c.handle_wheel(0.0, 10.0, false));
    assert_eq!(c.offset_precise().1, max - 10.0);
    assert!(c.scroll_by(0.0, -3.0));
    assert_eq!(c.offset_precise().1, max - 13.0);
    // Row 9 999 001 at the top, exactly.
    let row = 52.0 * 9_999_001.0;
    assert!(c.scroll_span_into_view(
        row,
        52.0,
        ScrollAlign::Start,
        ScrollBehavior::Instant,
        &NoSnap
    ));
    assert_eq!(c.offset_precise().1, row);
    assert_eq!(c.visual_offset_precise().1, row);
    // The rounded accessor is the nearest `f32`.
    assert_eq!(c.offset_y(), row as f32);
}

#[test]
fn a_smooth_scroll_and_a_fling_far_down_stay_exact() {
    let mut c = long_view();
    let target = 52.0 * 7_654_321.0 + 7.0;
    assert!(c.scroll_to_with_precise(0.0, target, ScrollBehavior::Smooth, &NoSnap));
    settle(&mut c, &NoSnap);
    assert_eq!(c.offset_precise().1, target, "the spring lands exactly");
    // A one-dp drag far down moves one dp.
    set_scroll_gesture_active(true);
    assert!(c.handle_wheel(0.0, -1.0, false));
    set_scroll_gesture_active(false);
    let start = c.offset_precise().1;
    assert_eq!(start, target + 1.0);
    // A fling from there moves smoothly: every frame advances, by less
    // than an `f32` step at this offset (32 dp) once it slows down.
    assert!(c.end_gesture(0.0, -2_000.0, &NoSnap));
    let mut last = start;
    let mut small_steps = 0;
    while c.tick(FRAME, &NoSnap) {
        let now = c.offset_precise().1;
        assert!(now >= last, "the fling goes one way");
        if now > last && now - last < 32.0 {
            small_steps += 1;
        }
        last = now;
    }
    assert!(last - start > 100.0, "the fling travels");
    assert!(small_steps > 10, "{small_steps} steps finer than 32 dp");
}

#[test]
fn a_state_keeps_a_long_offset_exactly() {
    let state = ScrollState::new();
    let mut c = ScrollController::new().with_state(state.clone());
    c.set_extents_precise((100.0, 400.0), (100.0, 52.0 * 50_000_000.0));
    let row = 52.0 * 49_999_990.0;
    assert!(c.scroll_to_precise(0.0, row));
    assert_eq!(state.offset_precise().1, row);
    let again = ScrollController::new().with_state(state.clone());
    assert_eq!(again.offset_precise().1, row);
}
