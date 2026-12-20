//! The focus ring slides from one component to the next.

use super::focus_ring_frame::Frame;
use iron_engine_ui::core::interaction::InteractionManager;
use iron_engine_ui::prelude::*;

const TAB: u32 = 9;
const FRAME: f32 = 1.0 / 60.0;

fn column() -> Box<dyn Widget> {
    let mut column = FlexContainer::new(FlexDivStyle::col().with_gap(16.0));
    for label in ["One", "Two", "Three"] {
        column.add_child(Md3Button::new(label, ButtonVariant::Filled));
    }
    Box::new(column)
}

/// Top of the ring, which is one whole piece.
fn top(
    frame: &mut Frame,
    root: &mut Box<dyn Widget>,
    m: &mut InteractionManager,
    keys: &[u32],
) -> f32 {
    let ring = frame.ring(root, m, keys);
    assert_eq!(ring.len(), 1, "always one ring on screen");
    let piece = ring.first().copied().unwrap_or_default();
    let ([_, _, _, alpha], [_, y, ..]) = (piece.border_color, piece.bounds);
    assert!(alpha > 0.4, "and never faint");
    y
}

#[test]
fn the_ring_travels_between_components_and_is_there_in_time() {
    let mut root = column();
    let mut frame = Frame::default();
    // Where the ring belongs.
    let mut still = InteractionManager::new();
    frame.draw(&mut root);
    let first = top(&mut frame, &mut root, &mut still, &[TAB]);
    let second = top(&mut frame, &mut root, &mut still, &[TAB]);
    assert!(second > first + 20.0);

    let mut root = column();
    let mut m = InteractionManager::new();
    m.set_focus_ring_motion(true);
    frame.draw(&mut root);
    let appears = top(&mut frame, &mut root, &mut m, &[TAB]);
    assert!(appears < first && appears > first - 8.0, "closes in");
    let mut time = 0.0;
    while m.tick_focus_ring(FRAME) {
        top(&mut frame, &mut root, &mut m, &[]);
        time += FRAME;
    }
    assert!(time <= 0.17, "{time}");
    assert_eq!(top(&mut frame, &mut root, &mut m, &[]), first);

    let start = top(&mut frame, &mut root, &mut m, &[TAB]);
    assert!((start - first).abs() < 0.5, "leaves from where it was");
    m.tick_focus_ring(FRAME * 2.0);
    let middle = top(&mut frame, &mut root, &mut m, &[]);
    assert!(middle > first + 4.0 && middle < second - 4.0, "{middle}");
    while m.tick_focus_ring(FRAME) {}
    assert_eq!(top(&mut frame, &mut root, &mut m, &[]), second);
    assert!(!m.tick_focus_ring(FRAME), "nothing at rest");
}

#[test]
fn a_ring_is_in_place_at_once_without_motion() {
    let mut root = column();
    let mut frame = Frame::default();
    let mut m = InteractionManager::new();
    frame.draw(&mut root);
    top(&mut frame, &mut root, &mut m, &[TAB]);
    assert!(!m.tick_focus_ring(FRAME));
}
