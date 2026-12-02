//! Dragging a widget, throwing it, moving it from the keyboard, and one
//! observer for wheel, touch and mouse.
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

use iron_engine_ui::core::keyboard::KeyCode;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;

const W: f32 = 800.0;
const H: f32 = 600.0;

struct Host {
    app: WinitApp,
    now: Instant,
}

impl Host {
    fn new(root: impl Widget + 'static) -> Self {
        let app = WinitApp::new("gesture", W as u32, H as u32).with_root(root);
        let mut host = Self {
            app,
            now: Instant::now(),
        };
        host.frame();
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
        for _ in 0..1000 {
            if !self.step(16) {
                break;
            }
        }
        self.frame();
    }
    fn press(&mut self, x: f32, y: f32) {
        self.app.pointer_moved(LogicalPoint::new(x, y));
        self.app.pointer_button(true, 0);
    }
    fn move_to(&mut self, x: f32, y: f32) {
        self.app.pointer_moved(LogicalPoint::new(x, y));
        self.step(16);
    }
    fn release(&mut self) {
        self.app.pointer_button(false, 0);
        self.step(16);
    }
}

fn card() -> FlexContainer {
    let mut card = FlexContainer::col();
    card.style = FlexDivStyle::col()
        .with_width(CssValue::Dp(100.0))
        .with_height(CssValue::Dp(100.0));
    card
}

fn key(code: KeyCode) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: code.vk(),
        shift: false,
        ctrl: false,
        alt: false,
    })
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

const RECT: LayoutRect = LayoutRect {
    x: 0.0,
    y: 0.0,
    width: 100.0,
    height: 100.0,
};

#[test]
fn dragging_moves_the_widget_with_the_pointer() {
    let props = MotionProps::new();
    let drag = Draggable::new(&props).with_inertia(false);
    let mut host = Host::new(drag.view(card()));
    host.press(50.0, 50.0);
    host.move_to(60.0, 50.0);
    host.move_to(80.0, 70.0);
    assert!(close(props.x.get(), 30.0), "{}", props.x.get());
    assert!(close(props.y.get(), 20.0), "{}", props.y.get());
    assert!(drag.is_dragging());
    host.release();
    assert!(!drag.is_dragging());
    assert!(!host.step(16));
}

#[test]
fn a_moved_widget_is_grabbed_where_it_is_drawn() {
    let props = MotionProps::new();
    props.x.set(300.0);
    let drag = Draggable::new(&props).with_inertia(false);
    let mut host = Host::new(drag.view(card()));
    host.step(16);
    host.press(350.0, 50.0);
    host.move_to(360.0, 50.0);
    assert!(close(props.x.get(), 310.0), "{}", props.x.get());
    host.release();
}

#[test]
fn the_axis_and_the_bounds_limit_the_drag() {
    let props = MotionProps::new();
    let drag = Draggable::new(&props)
        .with_axis(DragAxis::X)
        .with_bounds(InertiaBounds::new([0.0, 0.0], [50.0, 50.0]))
        .with_inertia(false);
    let mut host = Host::new(drag.view(card()));
    host.press(50.0, 50.0);
    host.move_to(70.0, 90.0);
    host.move_to(300.0, 90.0);
    assert!(close(props.x.get(), 50.0), "{}", props.x.get());
    assert!(close(props.y.get(), 0.0), "{}", props.y.get());
    host.release();
}

#[test]
fn locked_axis_keeps_the_first_direction() {
    let props = MotionProps::new();
    let drag = Draggable::new(&props)
        .with_axis(DragAxis::Locked)
        .with_inertia(false);
    let mut host = Host::new(drag.view(card()));
    host.press(50.0, 50.0);
    host.move_to(50.0, 70.0);
    host.move_to(200.0, 90.0);
    assert!(close(props.x.get(), 0.0), "{}", props.x.get());
    assert!(close(props.y.get(), 40.0), "{}", props.y.get());
    host.release();
}

#[test]
fn throwing_stops_on_a_snap_inside_the_bounds() {
    let props = MotionProps::new();
    let finished = Rc::new(Cell::new(0));
    let drag = {
        let finished = finished.clone();
        Draggable::new(&props)
            .with_bounds(InertiaBounds::new([0.0, 0.0], [400.0, 0.0]))
            .with_axis(DragAxis::X)
            .with_snap(InertiaSnap::Grid([100.0, 100.0]))
            .with_on_throw_complete(move || finished.set(finished.get() + 1))
    };
    let mut host = Host::new(drag.view(card()));
    host.press(50.0, 50.0);
    for i in 1..=8 {
        host.move_to(50.0 + i as f32 * 15.0, 50.0);
    }
    let at_release = props.x.get();
    host.release();
    assert!(drag.is_throwing(), "a fast release keeps going");
    assert!(host.step(16), "the throw needs frames");
    host.step(16);
    assert!(props.x.get() > at_release, "it continues past the release");
    host.settle();
    let x = props.x.get();
    assert!((0.0..=400.0).contains(&x), "out of bounds: {x}");
    assert!(close(x % 100.0, 0.0), "not on the grid: {x}");
    assert!(x > at_release);
    assert_eq!(finished.get(), 1);
    assert!(!host.step(16), "it rests after landing");
}

#[test]
fn a_two_dimensional_snap_only_captures_within_its_radius() {
    let props = MotionProps::new();
    let drag = Draggable::new(&props)
        .with_snap(InertiaSnap::Points {
            points: vec![[100.0, 100.0]],
            radius: Some(30.0),
        })
        .with_inertia(false);
    let mut host = Host::new(drag.view(card()));
    host.press(50.0, 50.0);
    host.move_to(60.0, 60.0);
    host.move_to(135.0, 135.0);
    host.step(200);
    host.release();
    host.settle();
    assert!(close(props.x.get(), 100.0), "{}", props.x.get());
    assert!(close(props.y.get(), 100.0), "{}", props.y.get());

    host.press(150.0, 150.0);
    host.move_to(160.0, 150.0);
    host.move_to(350.0, 150.0);
    host.step(200);
    host.release();
    host.settle();
    assert!(close(props.x.get(), 300.0), "{}", props.x.get());
}

#[test]
fn the_keyboard_also_moves_the_item() {
    let props = MotionProps::new();
    let drag = Draggable::new(&props)
        .with_bounds(InertiaBounds::new([0.0, 0.0], [20.0, 100.0]))
        .with_keyboard_step(16.0);
    let mut view = drag.view(card());
    let id = view.id();
    assert!(view.is_focusable());

    let press = |view: &mut Md3Animated, code| view.dispatch_event_to_target(id, &key(code), RECT);
    assert_eq!(
        press(&mut view, KeyCode::ArrowRight),
        EventResponse::Consumed
    );
    assert!(close(props.x.get(), 16.0));
    assert_eq!(
        press(&mut view, KeyCode::ArrowDown),
        EventResponse::Consumed
    );
    assert!(close(props.y.get(), 16.0));
    assert_eq!(
        press(&mut view, KeyCode::ArrowRight),
        EventResponse::Consumed
    );
    assert!(close(props.x.get(), 20.0), "stopped by the bounds");
    assert_eq!(
        press(&mut view, KeyCode::ArrowLeft),
        EventResponse::Consumed
    );
    assert!(close(props.x.get(), 4.0));
    assert_eq!(press(&mut view, KeyCode::Enter), EventResponse::Ignored);
    assert!(view.accessibility_node(RECT).is_some());
}

#[test]
fn the_keyboard_follows_the_snap_and_the_axis() {
    let props = MotionProps::new();
    let drag = Draggable::new(&props)
        .with_axis(DragAxis::X)
        .with_snap(InertiaSnap::Grid([50.0, 50.0]));
    let mut view = drag.view(card());
    let id = view.id();
    view.dispatch_event_to_target(id, &key(KeyCode::ArrowRight), RECT);
    assert!(close(props.x.get(), 50.0), "{}", props.x.get());
    assert_eq!(
        view.dispatch_event_to_target(id, &key(KeyCode::ArrowDown), RECT),
        EventResponse::Ignored,
        "the other axis stays free for scrolling"
    );

    let points = MotionProps::new();
    let drag = Draggable::new(&points).with_snap(InertiaSnap::Points {
        points: vec![[0.0, 0.0], [30.0, 0.0], [200.0, 0.0]],
        radius: None,
    });
    let mut view = drag.view(card());
    let id = view.id();
    view.dispatch_event_to_target(id, &key(KeyCode::ArrowRight), RECT);
    assert!(close(points.x.get(), 30.0), "{}", points.x.get());
    view.dispatch_event_to_target(id, &key(KeyCode::ArrowRight), RECT);
    assert!(close(points.x.get(), 200.0), "{}", points.x.get());
}

#[test]
fn escape_puts_it_back() {
    let props = MotionProps::new();
    let drag = Draggable::new(&props).with_inertia(false);
    let mut host = Host::new(drag.view(card()));
    host.press(50.0, 50.0);
    host.move_to(120.0, 50.0);
    assert!(props.x.get() > 0.0);
    drag.cancel();
    assert!(close(props.x.get(), 0.0));
    assert!(!drag.is_dragging());
}

#[test]
fn a_press_without_movement_is_not_a_drag() {
    let props = MotionProps::new();
    let log = Rc::new(RefCell::new(Vec::new()));
    let push = |name: &'static str| {
        let log = log.clone();
        move || log.borrow_mut().push(name)
    };
    let drag = Draggable::new(&props)
        .with_on_press(push("press"))
        .with_on_drag_start(push("start"))
        .with_on_release(push("release"));
    let mut host = Host::new(drag.view(card()));
    host.press(50.0, 50.0);
    host.move_to(51.0, 50.0);
    host.release();
    assert!(close(props.x.get(), 0.0));
    assert_eq!(*log.borrow(), vec!["press", "release"]);
}

#[test]
fn reduced_motion_lands_without_travelling() {
    let props = MotionProps::new();
    let drag = Draggable::new(&props).with_snap(InertiaSnap::Grid([100.0, 100.0]));
    let mut view = drag.view(card());
    view.set_reduced_motion(true);
    drag.throw_from([40.0, 0.0], [900.0, 0.0]);
    assert!(!drag.is_throwing());
    assert!(close(props.x.get() % 100.0, 0.0), "{}", props.x.get());
}

fn wheel(dx: f32, dy: f32) -> DomEvent {
    DomEvent::new(DomEventKind::Wheel {
        delta_x: dx,
        delta_y: dy,
    })
}

#[test]
fn one_observer_reads_wheel_and_mouse_the_same_way() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let push = |name: &'static str| {
        let log = log.clone();
        move |_: &GestureInfo| log.borrow_mut().push(name)
    };
    let observer = GestureObserver::new()
        .with_tolerance(10.0)
        .with_on_up(push("up"))
        .with_on_down(push("down"))
        .with_on_left(push("left"))
        .with_on_right(push("right"));

    observer.handle_event(&wheel(0.0, 4.0));
    assert!(log.borrow().is_empty(), "below the tolerance");
    observer.handle_event(&wheel(0.0, 8.0));
    assert_eq!(*log.borrow(), vec!["down"]);
    observer.handle_event(&wheel(-12.0, 0.0));
    assert_eq!(*log.borrow(), vec!["down", "left"]);

    log.borrow_mut().clear();
    observer.handle_event(&DomEvent::pointer_down(100.0, 100.0, 0));
    observer.handle_event(&DomEvent::pointer_move(100.0, 80.0));
    observer.handle_event(&DomEvent::pointer_move(130.0, 80.0));
    observer.handle_event(&DomEvent::pointer_up(130.0, 80.0, 0));
    assert_eq!(*log.borrow(), vec!["up", "right"]);
}

#[test]
fn the_observer_reports_drags_presses_and_sources() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let presses = Rc::new(Cell::new(0));
    let observer = {
        let seen = seen.clone();
        let presses = presses.clone();
        GestureObserver::new()
            .with_on_press(move |_| presses.set(presses.get() + 1))
            .with_on_change(move |info: &GestureInfo| {
                seen.borrow_mut().push((info.source, info.delta));
            })
    };
    observer.handle_event(&DomEvent::pointer_move(50.0, 50.0));
    assert!(seen.borrow().is_empty(), "hover is not a change");
    observer.handle_event(&DomEvent::pointer_down(50.0, 50.0, 0));
    observer.handle_event(&DomEvent::pointer_move(60.0, 55.0));
    observer.handle_event(&wheel(3.0, 4.0));
    assert_eq!(presses.get(), 1);
    assert_eq!(
        *seen.borrow(),
        vec![
            (GestureSource::Pointer, [10.0, 5.0]),
            (GestureSource::Wheel, [3.0, 4.0]),
        ]
    );
}

#[test]
fn the_observer_follows_a_scroll_state() {
    let state = ScrollState::new();
    let log = Rc::new(RefCell::new(Vec::new()));
    let observer = {
        let log = log.clone();
        GestureObserver::new()
            .with_tolerance(1.0)
            .with_scroll_state(&state)
            .with_on_change(move |info: &GestureInfo| {
                log.borrow_mut().push((info.source, info.delta))
            })
    };
    state.store(0.0, 30.0);
    assert_eq!(*log.borrow(), vec![(GestureSource::Scroll, [0.0, -30.0])]);
    drop(observer);
    state.store(0.0, 60.0);
    assert_eq!(log.borrow().len(), 1, "gone with its last handle");
}

#[test]
fn the_observer_says_when_things_stopped_and_then_sleeps() {
    let stopped = Rc::new(Cell::new(0));
    let observer = {
        let stopped = stopped.clone();
        GestureObserver::new()
            .with_stop_delay(0.1)
            .with_on_stop(move || stopped.set(stopped.get() + 1))
    };
    let mut host = Host::new(observer.view(card()));
    host.settle();
    observer.handle_event(&wheel(0.0, 40.0));
    assert!(host.step(16));
    assert_eq!(stopped.get(), 0);
    host.settle();
    assert_eq!(stopped.get(), 1);
    assert!(!host.step(16));
}

#[test]
fn the_area_forwards_wheel_to_its_content() {
    let log = Rc::new(Cell::new(0));
    let observer = {
        let log = log.clone();
        GestureObserver::new().with_on_change(move |_| log.set(log.get() + 1))
    };
    let mut area = observer.view(card());
    let id = area.id();
    area.dispatch_event_to_target(id, &wheel(0.0, 5.0), RECT);
    assert_eq!(log.get(), 1);
}

/// A label bound to a signal reaches the node in the next frame: the
/// view stops being idle, its tick applies the label and marks itself.
#[test]
fn a_new_label_wakes_the_view_and_reaches_its_node() {
    let props = MotionProps::new();
    let label = Signal::new("Card".to_string());
    let drag = Draggable::new(&props).with_label(label);
    let mut host = Host::new(drag.view(card()));
    host.settle();
    let idle = |host: &Host| host.app.root_widget().map(|r| r.tick_idle());
    assert_eq!(idle(&host), Some(true), "settled");
    label.set("Card moved".to_string());
    assert_eq!(
        idle(&host),
        Some(false),
        "a pending label must ask for a tick"
    );
    host.step(16);
    let node = host
        .app
        .root_widget()
        .and_then(|r| r.accessibility_node(RECT))
        .expect("node");
    assert_eq!(node.label.as_deref(), Some("Card moved"));
    host.settle();
    assert_eq!(idle(&host), Some(true), "idle again");
}
