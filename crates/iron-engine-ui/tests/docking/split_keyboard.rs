//! The divider of a split takes keyboard
//! focus, exposes itself as a separator whose value is the proportion of the
//! first pane, and moves with the arrow keys of its own axis in fixed steps
//! that stop at `MIN_RATIO` and `MAX_RATIO`.
use iron_engine_core::core::accessibility::AccessibilityRole;
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::docking::SplitAxis;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::{
    docking::{
        split_view::{MAX_RATIO, MIN_RATIO},
        DockSplitView,
    },
    layout::LayoutRect,
    prelude::*,
};

fn split(axis: SplitAxis) -> DockSplitView {
    DockSplitView::new(
        axis,
        Box::new(Md3Text::new("a")),
        Box::new(Md3Text::new("b")),
    )
}

fn area() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, 400.0, 300.0)
}

fn send(view: &mut DockSplitView, kind: DomEventKind) {
    view.handle_event(&DomEvent::new(kind), area());
}

fn key(key_code: u32) -> DomEventKind {
    DomEventKind::KeyDown {
        key_code,
        ctrl: false,
        shift: false,
        alt: false,
    }
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-5
}

#[test]
fn the_focused_divider_is_a_separator_with_its_proportion_as_value() {
    let mut view = split(SplitAxis::Horizontal).with_ratio(0.5);
    send(&mut view, DomEventKind::Focus);
    let node = view.accessibility_node(area());
    assert!(node.is_some(), "the divider exposes no accessible node");
    if let Some(node) = node {
        assert_eq!(node.role, AccessibilityRole::Splitter);
        assert!(node.is_focusable, "the divider is not focusable");
        assert!(node.is_focused, "the divider does not report its focus");
        assert_eq!(node.value.as_deref(), Some("50%"));
    }
}

#[test]
fn blur_takes_the_focus_away_from_the_divider() {
    let mut view = split(SplitAxis::Horizontal);
    send(&mut view, DomEventKind::Focus);
    send(&mut view, DomEventKind::Blur);
    let node = view.accessibility_node(area());
    assert!(node.is_some(), "the divider exposes no accessible node");
    if let Some(node) = node {
        assert!(!node.is_focused, "a blurred divider still reports focus");
    }
}

#[test]
fn arrow_keys_move_a_horizontal_divider_in_fixed_steps_of_its_axis() {
    let mut view = split(SplitAxis::Horizontal).with_ratio(0.5);
    send(&mut view, DomEventKind::Focus);
    send(&mut view, key(vk::ArrowRight));
    assert!(near(view.ratio, 0.55), "right arrow gave {}", view.ratio);
    send(&mut view, key(vk::ArrowLeft));
    send(&mut view, key(vk::ArrowLeft));
    assert!(
        near(view.ratio, 0.45),
        "two left arrows gave {}",
        view.ratio
    );
    send(&mut view, key(vk::ArrowDown));
    assert!(
        near(view.ratio, 0.45),
        "a vertical arrow moved a horizontal divider to {}",
        view.ratio
    );
}

#[test]
fn arrow_keys_move_a_vertical_divider_up_and_down() {
    let mut view = split(SplitAxis::Vertical).with_ratio(0.5);
    send(&mut view, DomEventKind::Focus);
    send(&mut view, key(vk::ArrowRight));
    assert!(
        near(view.ratio, 0.5),
        "a horizontal arrow moved a vertical divider to {}",
        view.ratio
    );
    send(&mut view, key(vk::ArrowDown));
    assert!(near(view.ratio, 0.55), "down arrow gave {}", view.ratio);
    send(&mut view, key(vk::ArrowUp));
    send(&mut view, key(vk::ArrowUp));
    assert!(near(view.ratio, 0.45), "two up arrows gave {}", view.ratio);
}

#[test]
fn repeated_arrows_stop_at_the_limits_of_the_divider() {
    let mut view = split(SplitAxis::Horizontal).with_ratio(0.5);
    send(&mut view, DomEventKind::Focus);
    for _ in 0..100 {
        send(&mut view, key(vk::ArrowRight));
    }
    assert!(
        near(view.ratio, MAX_RATIO),
        "the proportion went past MAX_RATIO: {}",
        view.ratio
    );
    for _ in 0..100 {
        send(&mut view, key(vk::ArrowLeft));
    }
    assert!(
        near(view.ratio, MIN_RATIO),
        "the proportion went past MIN_RATIO: {}",
        view.ratio
    );
}

#[test]
fn arrow_keys_do_nothing_while_the_divider_is_not_focused() {
    let mut view = split(SplitAxis::Horizontal).with_ratio(0.5);
    send(&mut view, key(vk::ArrowRight));
    assert!(
        near(view.ratio, 0.5),
        "an unfocused divider moved to {}",
        view.ratio
    );
}
