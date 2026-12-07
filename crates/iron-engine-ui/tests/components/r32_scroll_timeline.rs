//! Animation tied to scrolling. Progress follows the scroll position,
//! a pinned widget leaves its neighbors alone, and a resting page does no work.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;

const W: f32 = 600.0;
const H: f32 = 400.0;

struct Host {
    app: WinitApp,
    now: Instant,
}

impl Host {
    fn new(root: impl Widget + 'static) -> Self {
        let app = WinitApp::new("scroll", W as u32, H as u32).with_root(root);
        let mut host = Self {
            app,
            now: Instant::now(),
        };
        host.frame();
        host.settle();
        host
    }
    fn frame(&mut self) {
        assert!(self.app.build_main_scene(W as u32, H as u32));
    }
    fn step(&mut self, ms: u64) -> bool {
        self.now += Duration::from_millis(ms);
        let active = self.app.step_frame_with_now(self.now).1;
        self.frame();
        active
    }
    fn settle(&mut self) {
        for _ in 0..400 {
            if !self.step(16) {
                break;
            }
        }
        self.frame();
    }
    /// Scrolls instantly, as a wheel or drag would, and shows the frame.
    fn scroll_to(&mut self, state: &ScrollState, y: f32) {
        state.request_scroll_to(0.0, y);
        self.frame();
    }
}

fn full() -> FlexDivStyle {
    FlexDivStyle::col()
        .with_width(CssValue::Percent(100.0))
        .with_height(CssValue::Percent(100.0))
}

fn block(height: f32) -> FlexContainer {
    let mut block = FlexContainer::col();
    block.style = FlexDivStyle::col()
        .with_width(CssValue::Percent(100.0))
        .with_height(CssValue::Dp(height))
        .with_flex_shrink(0.0);
    block
}

fn scroller(state: &ScrollState, content: FlexContainer) -> Md3ScrollView {
    let mut view = Md3ScrollView::new(content).with_state(state.clone());
    view.style = full();
    view
}

/// A 2 000 dp page in a 400 dp viewport: the scroll range is 1 600 dp.
fn page(state: &ScrollState) -> Md3ScrollView {
    scroller(state, FlexContainer::col().with_child(block(2000.0)))
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.5
}

fn recording_tween(values: &Rc<RefCell<Vec<f32>>>) -> Tween<f32> {
    let values = values.clone();
    Tween::from_to(0.0f32, 100.0)
        .with_duration(2.0)
        .with_ease(Ease::linear())
        .with_target(move |v: &f32| values.borrow_mut().push(*v))
}

#[test]
fn direct_scrub_follows_the_scroll_position() {
    let state = ScrollState::new();
    let values = Rc::new(RefCell::new(Vec::new()));
    let timeline = ScrollTimeline::new(&state)
        .with_range(ScrollEdge::Offset(200.0), ScrollEdge::Offset(1000.0))
        .with_animation(recording_tween(&values));
    let scope = MotionScope::new();
    scope.drive(&timeline);
    let mut host = Host::new(scope.view(page(&state)).with_layout_style(full()));
    assert_eq!(timeline.progress(), 0.0);

    for (offset, expected) in [(200.0, 0.0), (600.0, 0.5), (1000.0, 1.0), (400.0, 0.25)] {
        host.scroll_to(&state, offset);
        assert!(
            (timeline.progress() - expected).abs() < 1e-3,
            "at {offset}: {}",
            timeline.progress()
        );
        let shown = *values.borrow().last().unwrap();
        assert!(close(shown, expected * 100.0), "at {offset}: {shown}");
    }
}

#[test]
fn percent_edges_use_the_measured_range() {
    let state = ScrollState::new();
    let timeline =
        ScrollTimeline::new(&state).with_range(ScrollEdge::Percent(0.0), ScrollEdge::FromEnd(0.0));
    let mut host = Host::new(page(&state));
    timeline.refresh();
    host.scroll_to(&state, 800.0);
    assert!((timeline.progress() - 0.5).abs() < 1e-3);
    assert_eq!(timeline.bounds(), Some((0.0, 1600.0)));
}

#[test]
fn smooth_scrub_catches_up_and_then_stops() {
    let state = ScrollState::new();
    let values = Rc::new(RefCell::new(Vec::new()));
    let timeline = ScrollTimeline::new(&state)
        .with_range(ScrollEdge::Offset(0.0), ScrollEdge::Offset(1000.0))
        .with_scrub(ScrollScrub::Smooth(0.5))
        .with_animation(recording_tween(&values));
    let scope = MotionScope::new();
    scope.drive(&timeline);
    let mut host = Host::new(scope.view(page(&state)).with_layout_style(full()));
    host.scroll_to(&state, 1000.0);
    assert_eq!(timeline.progress(), 1.0, "the raw progress is immediate");
    assert!(timeline.scrubbed() < 0.1, "the shown one lags");
    assert!(host.step(16));
    let midway = timeline.scrubbed();
    assert!(midway > 0.0 && midway < 1.0, "{midway}");
    host.settle();
    assert_eq!(timeline.scrubbed(), 1.0);
    assert!(close(*values.borrow().last().unwrap(), 100.0));
    assert!(!host.step(16));
}

#[test]
fn callbacks_fire_once_per_crossing_in_both_directions() {
    let state = ScrollState::new();
    let log = Rc::new(RefCell::new(Vec::new()));
    let push = |name: &'static str| {
        let log = log.clone();
        move || log.borrow_mut().push(name)
    };
    let timeline = ScrollTimeline::new(&state)
        .with_range(ScrollEdge::Offset(100.0), ScrollEdge::Offset(300.0))
        .with_on_enter(push("enter"))
        .with_on_leave(push("leave"))
        .with_on_enter_back(push("enter_back"))
        .with_on_leave_back(push("leave_back"));
    let mut host = Host::new(page(&state));
    timeline.refresh();
    assert!(log.borrow().is_empty(), "before the start nothing fires");
    for y in [150.0, 200.0, 400.0, 500.0, 200.0, 50.0] {
        host.scroll_to(&state, y);
    }
    assert_eq!(
        *log.borrow(),
        vec!["enter", "leave", "enter_back", "leave_back"]
    );
}

#[test]
fn actions_on_enter_and_leave_play_the_animation() {
    let state = ScrollState::new();
    let values = Rc::new(RefCell::new(Vec::new()));
    let timeline = ScrollTimeline::new(&state)
        .with_range(ScrollEdge::Offset(100.0), ScrollEdge::Offset(300.0))
        .with_actions(ScrollActions {
            on_enter: ScrollAction::Play,
            on_leave_back: ScrollAction::Reverse,
            ..ScrollActions::default()
        })
        .with_animation(recording_tween(&values));
    let scope = MotionScope::new();
    scope.drive(&timeline);
    let mut host = Host::new(scope.view(page(&state)).with_layout_style(full()));
    let idle_len = values.borrow().len();
    host.scroll_to(&state, 150.0);
    assert!(host.step(100), "play needs frames");
    assert!(values.borrow().len() > idle_len);
    host.settle();
    assert!(close(*values.borrow().last().unwrap(), 100.0));
    host.scroll_to(&state, 0.0);
    host.settle();
    assert!(close(*values.borrow().last().unwrap(), 0.0));
}

#[test]
fn snapping_settles_on_the_nearest_value_after_the_scroll_stops() {
    let state = ScrollState::new();
    let timeline = ScrollTimeline::new(&state)
        .with_range(ScrollEdge::Offset(0.0), ScrollEdge::Offset(1000.0))
        .with_snap(ScrollSnap::Values(vec![0.0, 0.5, 1.0]));
    let scope = MotionScope::new();
    scope.drive(&timeline);
    let mut host = Host::new(scope.view(page(&state)).with_layout_style(full()));
    host.scroll_to(&state, 420.0);
    host.settle();
    assert!(close(state.offset(), 500.0), "{}", state.offset());
    assert!(!host.step(16), "it rests after the snap");
}

#[test]
fn snapping_to_labels_uses_their_place_on_the_timeline() {
    let state = ScrollState::new();
    let mut sequence = Timeline::new();
    sequence.label("a", 0.0).label("b", 1.0).label("c", 4.0);
    sequence.add(Tween::from_to(0.0f32, 1.0).with_duration(4.0), 0.0);
    let timeline = ScrollTimeline::new(&state)
        .with_range(ScrollEdge::Offset(0.0), ScrollEdge::Offset(1000.0))
        .with_snap_to_labels(&sequence);
    let scope = MotionScope::new();
    scope.drive(&timeline);
    let mut host = Host::new(scope.view(page(&state)).with_layout_style(full()));
    host.scroll_to(&state, 300.0);
    host.settle();
    assert!(close(state.offset(), 250.0), "{}", state.offset());
}

fn view_page(state: &ScrollState, target: impl Widget + 'static) -> Md3ScrollView {
    scroller(
        state,
        FlexContainer::col()
            .with_child(block(800.0))
            .with_child(target)
            .with_child(block(1200.0)),
    )
}

#[test]
fn view_timeline_measures_the_widget_and_refreshes_with_the_layout() {
    let state = ScrollState::new();
    let target = block(200.0);
    let id = target.id();
    let refreshed = Rc::new(Cell::new(0));
    let timeline = {
        let refreshed = refreshed.clone();
        ViewTimeline::new(&state)
            .with_target(id)
            .with_view_range(ViewRange::Cover)
            .with_on_refresh(move || refreshed.set(refreshed.get() + 1))
    };
    let spacer = MotionProps::new();
    let root = scroller(
        &state,
        FlexContainer::col()
            .with_child(
                Md3Animated::new(spacer.clone(), block(800.0)).with_layout_style(
                    FlexDivStyle::col()
                        .with_width(CssValue::Percent(100.0))
                        .with_flex_shrink(0.0),
                ),
            )
            .with_child(target)
            .with_child(block(1200.0)),
    );
    let mut host = Host::new(root);
    // Enters when its top meets the viewport bottom: 800 - 400; leaves when
    // its bottom meets the viewport top: 800 + 200.
    assert_eq!(timeline.bounds(), Some((400.0, 1000.0)));
    assert!(refreshed.get() >= 1);
    host.scroll_to(&state, 700.0);
    assert!((timeline.progress() - 0.5).abs() < 1e-3);

    // The widget moves down 100 dp: the range follows with no help.
    spacer.height.set(900.0);
    host.settle();
    assert_eq!(timeline.bounds(), Some((500.0, 1100.0)));
}

#[test]
fn view_ranges_match_the_css_definitions() {
    let state = ScrollState::new();
    let target = block(200.0);
    let id = target.id();
    state.track_target(id);
    let mut host = Host::new(view_page(&state, target));
    for (range, expected) in [
        (ViewRange::Cover, (400.0, 1000.0)),
        (ViewRange::Contain, (600.0, 800.0)),
        (ViewRange::Entry, (400.0, 600.0)),
        (ViewRange::Exit, (800.0, 1000.0)),
        (
            ViewRange::Between(ViewEdge::new(0.0, 0.5), ViewEdge::new(1.0, 0.5)),
            (600.0, 800.0),
        ),
    ] {
        let timeline = ViewTimeline::new(&state)
            .with_target(id)
            .with_view_range(range);
        timeline.refresh();
        assert_eq!(timeline.bounds(), Some(expected), "{range:?}");
    }
    host.settle();
}

#[test]
fn pinning_holds_the_widget_and_never_moves_its_neighbors() {
    let state = ScrollState::new();
    let before = block(300.0);
    let after = block(1500.0);
    let after_id = after.id();
    state.track_target(after_id);
    let timeline = ViewTimeline::new(&state).with_view_range(ViewRange::Between(
        ViewEdge::new(0.0, 0.0),
        ViewEdge::new(0.0, 0.0).with_offset(500.0),
    ));
    let pin = timeline.pin(block(100.0));
    let pin_id = pin.id();
    let root = scroller(
        &state,
        FlexContainer::col()
            .with_child(before)
            .with_child(pin)
            .with_child(after),
    );
    let mut host = Host::new(root);

    assert_eq!(timeline.bounds(), Some((300.0, 800.0)));
    // Reserved: 100 of content plus 500 of pin distance.
    let reserved = state.target_rect(pin_id).unwrap();
    assert!(close(reserved.height, 600.0), "{}", reserved.height);
    let neighbor = state.target_rect(after_id).unwrap();
    assert!(close(neighbor.y, 900.0), "{}", neighbor.y);

    for (offset, shift) in [
        (100.0, 0.0),
        (300.0, 0.0),
        (500.0, 200.0),
        (800.0, 500.0),
        (1200.0, 500.0),
    ] {
        host.scroll_to(&state, offset);
        host.settle();
        assert!(
            close(timeline.pin_shift(), shift),
            "at {offset}: {}",
            timeline.pin_shift()
        );
        let now = state.target_rect(after_id).unwrap();
        assert!(
            close(now.y, 900.0),
            "neighbor moved to {} at {offset}",
            now.y
        );
    }
}

#[test]
fn a_resting_page_does_no_work() {
    let state = ScrollState::new();
    let updates = Rc::new(Cell::new(0));
    let timeline = {
        let updates = updates.clone();
        ScrollTimeline::new(&state)
            .with_range(ScrollEdge::Offset(0.0), ScrollEdge::Offset(1000.0))
            .with_on_update(move |_| updates.set(updates.get() + 1))
    };
    let scope = MotionScope::new();
    scope.drive(&timeline);
    let mut host = Host::new(scope.view(page(&state)).with_layout_style(full()));
    host.scroll_to(&state, 500.0);
    host.settle();
    let seen = updates.get();
    assert!(!scope.is_busy());
    for _ in 0..30 {
        assert!(!host.step(16), "a stopped scroll asks for no frames");
    }
    assert_eq!(updates.get(), seen, "nothing ran while stopped");
}

#[test]
fn dropping_every_handle_stops_it() {
    let state = ScrollState::new();
    let count = Rc::new(Cell::new(0));
    {
        let seen = count.clone();
        let timeline = ScrollTimeline::new(&state)
            .with_range(ScrollEdge::Offset(0.0), ScrollEdge::Offset(1000.0))
            .with_on_update(move |_| seen.set(seen.get() + 1));
        state.store(0.0, 10.0);
        assert_eq!(count.get(), 1);
        drop(timeline);
    }
    state.store(0.0, 20.0);
    assert_eq!(count.get(), 1);
}

#[test]
fn revert_restores_the_animation_and_stops_listening() {
    let state = ScrollState::new();
    let values = Rc::new(RefCell::new(Vec::new()));
    let timeline = ScrollTimeline::new(&state)
        .with_range(ScrollEdge::Offset(0.0), ScrollEdge::Offset(1000.0))
        .with_animation(recording_tween(&values));
    state.store(0.0, 500.0);
    assert!((timeline.progress() - 0.5).abs() < 1e-3);
    timeline.revert();
    state.store(0.0, 900.0);
    assert!(
        (timeline.progress() - 0.5).abs() < 1e-3,
        "it no longer follows"
    );
}

#[test]
fn batch_groups_what_enters_together() {
    let state = ScrollState::new();
    let items: Vec<FlexContainer> = (0..6).map(|_| block(100.0)).collect();
    let ids: Vec<_> = items.iter().map(Widget::id).collect();
    let mut col = FlexContainer::col();
    for item in items {
        col = col.with_child(item);
    }
    col = col.with_child(block(2000.0));
    let root = scroller(&state, col);

    let groups = Rc::new(RefCell::new(Vec::<Vec<usize>>::new()));
    let batch = {
        let groups = groups.clone();
        ScrollBatch::new(&state)
            .with_interval(0.1)
            .with_max(2)
            .with_view_range(ViewRange::Between(
                ViewEdge::new(0.0, 1.0),
                ViewEdge::new(1.0, 0.0),
            ))
            .with_on_enter(move |g: &[usize]| groups.borrow_mut().push(g.to_vec()))
    };
    for id in &ids {
        batch.add(*id);
    }
    let scope = MotionScope::new();
    scope.drive(&batch);
    let mut host = Host::new(scope.view(root).with_layout_style(full()));
    host.settle();
    // In a 400 dp viewport the first five (top <= 400) have entered, two per group.
    assert_eq!(*groups.borrow(), vec![vec![0, 1], vec![2, 3], vec![4]]);
    assert!(!host.step(16));
}

#[test]
fn markers_show_where_the_range_is() {
    let state = ScrollState::new();
    let timeline = ScrollTimeline::new(&state)
        .with_range(ScrollEdge::Offset(100.0), ScrollEdge::Offset(300.0));
    state.store(0.0, 40.0);
    timeline.refresh();
    let markers = timeline.markers();
    assert_eq!(markers.len(), 2);
    assert_eq!(markers[0].position, 60.0);
    assert_eq!(markers[1].position, 260.0);

    let view = Md3ScrollMarkers::new(&timeline);
    let rect = LayoutRect::new(0.0, 10.0, 200.0, 400.0);
    let mut out = Vec::new();
    view.render(rect, rect, &ThemeManager::default(), &mut out);
    assert_eq!(out.len(), 2);
    assert!(close(out[0].bounds[1], 70.0), "{}", out[0].bounds[1]);
    assert!(close(out[1].bounds[1], 270.0), "{}", out[1].bounds[1]);
}

#[test]
fn reduced_motion_makes_a_smooth_scrub_direct() {
    let state = ScrollState::new();
    let timeline = ScrollTimeline::new(&state)
        .with_range(ScrollEdge::Offset(0.0), ScrollEdge::Offset(1000.0))
        .with_scrub(ScrollScrub::Smooth(1.0));
    let mut playable = timeline.clone();
    Playable::apply_reduced_motion(&mut playable, true);
    state.store(0.0, 500.0);
    assert!((timeline.scrubbed() - 0.5).abs() < 1e-3);
}
